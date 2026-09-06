//! Chat list loading, and the chat/message searches that feed the
//! search surfaces.

use super::*;

impl Session {
    /// The `loadChats` contract (`shared-architecture.md §4`): ask TDLib to
    /// extend the ordered index when it is short; chats arrive as updates
    /// (the response is only a completion signal); error 404 = end of list.
    pub async fn ensure_chat_list(&self, list: ChatListKey, target_len: usize) {
        let (have, full) = self
            .store
            .with_chat_list(list, |idx| (idx.len(), idx.have_full));
        if full || have >= target_len {
            return;
        }
        let missing = (target_len - have).max(20) as i64;
        let result = self
            .handle
            .send_raw(json!({
                "@type": "loadChats",
                "chat_list": list.to_json(),
                "limit": missing,
            }))
            .await;
        match result {
            Ok(_) => {}
            Err(e) if e.is_not_found() => self.store.mark_list_full_readside(list),
            Err(e) => tracing::debug!(error = %e, "loadChats failed"),
        }
    }

    /// Waits until the reducer has caught up with a `loadChats`, or until it
    /// stops publishing.
    ///
    /// Settled means every list has as many chats as were asked for or is
    /// known to be complete. An account with fewer chats than `target` never
    /// reaches that, so a quiet period counts as settled too — otherwise a
    /// small account would stall for the whole deadline every time.
    ///
    /// The wait itself runs on the tg-core runtime, not wherever the caller
    /// happens to be: this needs a timer, the GTK main loop awaits session
    /// futures directly, and `tokio::time` panics off a Tokio runtime.
    /// `Session::close` is bounded the same way and for the same reason.
    async fn await_chat_lists(
        &self,
        mut events: tokio::sync::mpsc::UnboundedReceiver<SemanticEvent>,
        lists: Vec<ChatListKey>,
        target: usize,
    ) {
        use tokio::time::{timeout, Duration, Instant};
        const QUIET: Duration = Duration::from_millis(250);
        const DEADLINE: Duration = Duration::from_millis(2000);

        let store = Arc::clone(&self.store);
        let task = crate::session::runtime().spawn(async move {
            let settled = || {
                lists.iter().all(|list| {
                    store.with_chat_list(*list, |idx| idx.have_full || idx.len() >= target)
                })
            };
            let deadline = Instant::now() + DEADLINE;
            while !settled() {
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    break;
                }
                match timeout(remaining.min(QUIET), events.recv()).await {
                    // More may still be coming; re-check and keep draining.
                    Ok(Some(_)) => continue,
                    // The hub is gone, or nothing has arrived for `QUIET`: as
                    // caught up as this is going to get.
                    Ok(None) | Err(_) => break,
                }
            }
        });
        if let Err(error) = task.await {
            tracing::warn!(%error, "waiting for the chat lists failed");
        }
    }

    /// The people this account may add to a group.
    ///
    /// Contacts alone are not enough: an account that has never added one
    /// still has conversations, and those are the people it would actually
    /// invite. So this walks the loaded chat lists for private chats and
    /// merges them with the address book, exactly the source Unigram's
    /// `ChooseChatsPopup` picks from. Groups and channels are skipped —
    /// a chat cannot be a member of a chat. A secret chat contributes the
    /// person behind it: TDLib adds members by user id, so someone you only
    /// ever spoke to secretly is still a person you can invite, and the
    /// ordinary chat with them dedupes against it if there is one.
    ///
    /// A failing `getContacts` degrades to the conversation list rather than
    /// emptying the picker; the caller is told so it can say which happened.
    pub async fn member_candidates(
        &self,
    ) -> (Vec<crate::people::PersonCandidate>, Option<TdError>) {
        // Enough of each list to cover the people worth offering without
        // paging the entire account in.
        const SCAN: usize = 200;
        const LISTS: [ChatListKey; 2] = [ChatListKey::Main, ChatListKey::Archive];

        // Subscribe *before* loading, the rule the whole update pipeline
        // runs on: `loadChats` only signals completion, the chats themselves
        // arrive as updates, and the reducer applies those on its own task.
        // Scanning the store the moment the response resolves therefore races
        // the reducer and silently offers a short list.
        let events = self.subscribe(EventFilter::ChatList);
        tokio::join!(
            self.ensure_chat_list(ChatListKey::Main, SCAN),
            self.ensure_chat_list(ChatListKey::Archive, SCAN),
        );
        self.await_chat_lists(events, LISTS.to_vec(), SCAN).await;

        let mut recent_ids: Vec<UserId> = Vec::new();
        for list in [ChatListKey::Main, ChatListKey::Archive] {
            for chat_id in self.store.with_chat_list(list, |idx| idx.range(0, SCAN)) {
                let user_id = match self.store.with_chat(chat_id, |chat| chat.kind) {
                    Some(ChatKind::Private { user_id })
                    | Some(ChatKind::Secret { user_id, .. }) => user_id,
                    _ => continue,
                };
                if user_id != 0 && !recent_ids.contains(&user_id) {
                    recent_ids.push(user_id);
                }
            }
        }
        let mut recent = Vec::with_capacity(recent_ids.len());
        for user_id in recent_ids {
            if let Some(user) = self.store.user(user_id) {
                recent.push(user);
            } else if let Ok(v) = self
                .handle
                .send_raw(json!({"@type": "getUser", "user_id": user_id}))
                .await
            {
                recent.push(User::parse(&v));
            }
        }

        let (contacts, error) = match self.contacts().await {
            Ok(contacts) => (contacts, None),
            Err(error) => (Vec::new(), Some(error)),
        };
        (
            crate::people::member_candidates(&recent, &contacts, self.store.my_id()),
            error,
        )
    }

    // -- Search ----------------------------------------------------------

    /// Runs the three chat searches Unigram issues and returns them grouped
    /// (`SearchChatsViewModel.LoadChatsAndContacts*`, `LoadGlobalSearch`).
    /// Errors in one section never blank the others — a failed global lookup
    /// still leaves the local matches usable.
    pub async fn search_chats(&self, query: &str) -> crate::search::RawResults {
        let query = crate::search::normalize_query(query);
        if query.is_empty() {
            return crate::search::RawResults::default();
        }
        let (local, on_server, public) = tokio::join!(
            self.search_call(json!({
                "@type": "searchChats", "query": query, "limit": 50
            })),
            self.search_call(json!({
                "@type": "searchChatsOnServer", "query": query, "limit": 50
            })),
            self.search_call(json!({"@type": "searchPublicChats", "query": query})),
        );
        crate::search::RawResults {
            local,
            on_server,
            public,
        }
    }

    async fn search_call(&self, request: Value) -> Vec<Chat> {
        let name = request["@type"].as_str().unwrap_or("?").to_owned();
        match self.handle.send_raw(request).await {
            Ok(response) => self.resolve_chats(&response).await,
            Err(e) => {
                tracing::debug!(request = %name, error = %e, "chat search failed");
                Vec::new()
            }
        }
    }

    /// Turns a TDLib `chats` response into chat objects.
    ///
    /// The ids may name chats the reducer has not applied yet: TDLib sends
    /// `updateNewChat` before the response, but the update travels through
    /// the reducer's queue while the response resolves here, so a store miss
    /// is expected rather than exceptional — fall back to `getChat`.
    async fn resolve_chats(&self, response: &Value) -> Vec<Chat> {
        let ids: Vec<ChatId> = response["chat_ids"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        let mut chats = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(chat) = self.store.chat(id) {
                chats.push(chat);
            } else if let Ok(chat) = self.get_chat(id).await {
                chats.push(chat);
            }
        }
        chats
    }

    pub async fn get_chat(&self, chat_id: ChatId) -> TdResult<Chat> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getChat", "chat_id": chat_id}))
            .await?;
        Ok(Chat::parse(&v))
    }

    /// Resolves an exact `@username` to a chat, creating the private chat if
    /// needed so it can be opened and written to.
    pub async fn search_public_chat(&self, username: &str) -> TdResult<Chat> {
        let username = crate::search::normalize_query(username);
        // TDLib promises `updateNewChat` before returning the chat, but the
        // reducer consumes that update on another task. Subscribe first and
        // do not hand GTK an id until the Store can actually open it.
        let mut events = self.subscribe(EventFilter::ChatList);
        let v = self
            .handle
            .send_raw(json!({"@type": "searchPublicChat", "username": username}))
            .await?;
        let chat = Chat::parse(&v);
        self.wait_for_chat(chat.id, &mut events).await?;
        Ok(chat)
    }

    /// Resolves a Telegram application link through TDLib. The caller only
    /// receives the internal kinds Lingram implements; every other kind stays
    /// typed as unsupported instead of falling through to a web browser.
    pub async fn telegram_link(&self, link: &str) -> TdResult<TelegramLink> {
        let response = self.handle.send_raw(telegram_link_request(link)).await?;
        Ok(TelegramLink::parse(&response))
    }

    /// Loads the title, type, size and join policy behind a private invite.
    pub async fn check_chat_invite(&self, invite_link: &str) -> TdResult<ChatInvite> {
        let response = self
            .handle
            .send_raw(check_chat_invite_request(invite_link))
            .await?;
        Ok(ChatInvite::parse(&response))
    }

    /// Resolves a public/private message permalink and waits until its chat
    /// can be opened from the Store.
    pub async fn resolve_message_link(&self, url: &str) -> TdResult<MessageLinkTarget> {
        let mut events = self.subscribe(EventFilter::ChatList);
        let response = self.handle.send_raw(message_link_info_request(url)).await?;
        let target = MessageLinkTarget::parse(&response);
        self.wait_for_chat(target.chat_id, &mut events).await?;
        Ok(target)
    }

    /// Joins a public group or channel that has already been resolved by
    /// username.
    pub async fn join_chat(&self, chat_id: ChatId) -> TdResult<ChatJoin> {
        let mut events = self.subscribe(EventFilter::ChatList);
        let response = self.handle.send_raw(join_chat_request(chat_id)).await?;
        let result = ChatJoin::parse(&response);
        if let ChatJoin::Joined(joined_id) = result {
            self.wait_for_chat(joined_id, &mut events).await?;
            Ok(ChatJoin::Joined(joined_id))
        } else {
            Ok(result)
        }
    }

    /// Joins through the exact invite string TDLib returned from
    /// `getInternalLinkType`; reassembling its hash would lose subscription
    /// and join-request semantics.
    pub async fn join_chat_by_invite(&self, invite_link: &str) -> TdResult<ChatJoin> {
        let mut events = self.subscribe(EventFilter::ChatList);
        let response = self
            .handle
            .send_raw(join_chat_by_invite_request(invite_link))
            .await?;
        let result = ChatJoin::parse(&response);
        if let ChatJoin::Joined(chat_id) = result {
            self.wait_for_chat(chat_id, &mut events).await?;
            Ok(ChatJoin::Joined(chat_id))
        } else {
            Ok(result)
        }
    }

    /// Creates or retrieves the ordinary private chat for an id-based
    /// mention, waiting for the reducer before returning its id.
    pub async fn private_chat_id(&self, user_id: UserId) -> TdResult<ChatId> {
        if user_id == 0 {
            return Err(TdError::Decode(
                "cannot create a private chat without a user".into(),
            ));
        }
        let mut events = self.subscribe(EventFilter::ChatList);
        let response = self
            .handle
            .send_raw(create_private_chat_request(user_id))
            .await?;
        let chat_id = response["id"]
            .as_i64()
            .filter(|id| *id != 0)
            .ok_or_else(|| {
                TdError::Decode("createPrivateChat returned no chat identifier".into())
            })?;
        self.wait_for_chat(chat_id, &mut events).await?;
        Ok(chat_id)
    }

    pub(super) async fn wait_for_chat(
        &self,
        chat_id: ChatId,
        events: &mut tokio::sync::mpsc::UnboundedReceiver<SemanticEvent>,
    ) -> TdResult<()> {
        if chat_id == 0 {
            return Err(TdError::Decode("TDLib returned no chat identifier".into()));
        }
        while self.store.chat(chat_id).is_none() {
            match events.recv().await {
                Some(event) if event.chat_id() == Some(chat_id) => {}
                Some(_) => continue,
                None => return Err(TdError::ClientClosed),
            }
        }
        Ok(())
    }

    /// Loads the server-owned information behind the clickable conversation
    /// title. This mirrors Unigram's profile navigation while keeping raw
    /// TDLib objects below the GTK boundary.
    pub async fn chat_profile(&self, chat_id: ChatId) -> TdResult<ChatProfile> {
        let chat = match self.store.chat(chat_id) {
            Some(chat) => chat,
            None => self.get_chat(chat_id).await?,
        };
        let is_saved_messages = match chat.kind {
            ChatKind::Private { user_id } | ChatKind::Secret { user_id, .. } => {
                user_id != 0 && user_id == self.store.my_id()
            }
            _ => false,
        };
        // Needs the member status, which the profile itself does not carry.
        let can_set_auto_delete = crate::permissions::can_change_auto_delete(
            &chat.kind,
            self.store.member_status(&chat),
            is_saved_messages,
        );

        match chat.kind {
            ChatKind::Private { user_id } | ChatKind::Secret { user_id, .. } => {
                let (raw_user, full) = tokio::join!(
                    self.handle
                        .send_raw(json!({"@type": "getUser", "user_id": user_id})),
                    self.handle
                        .send_raw(json!({"@type": "getUserFullInfo", "user_id": user_id})),
                );
                let raw_user = raw_user?;
                let full = full?;
                let user = User::parse(&raw_user);
                // The store already carries this from `updateSecretChat`; ask
                // TDLib only if the profile is opened before that landed.
                let secret_chat = match chat.kind.secret_chat_id() {
                    Some(id) => match self.store.secret_chat(id) {
                        Some(secret) => Some(secret),
                        None => self
                            .handle
                            .send_raw(json!({"@type": "getSecretChat", "secret_chat_id": id}))
                            .await
                            .ok()
                            .map(|raw| SecretChat::parse(&raw)),
                    },
                    None => None,
                };
                Ok(ChatProfile {
                    title: if chat.title.trim().is_empty() {
                        user.full_name()
                    } else {
                        chat.title.clone()
                    },
                    kind: chat.kind,
                    user_kind: Some(user.kind),
                    is_saved_messages,
                    username: primary_username(&raw_user),
                    phone_number: user.phone_number,
                    about: full["bio"]["text"].as_str().unwrap_or("").to_owned(),
                    presence: Some(UserPresence::parse(&raw_user["status"])),
                    is_premium: user.is_premium,
                    member_count: None,
                    invite_link: String::new(),
                    message_auto_delete_time: chat.message_auto_delete_time,
                    can_set_auto_delete,
                    can_edit: false,
                    can_get_members: false,
                    secret_chat,
                    can_block: crate::block::can_block(&chat.kind, self.store.my_id()),
                    is_blocked: chat.is_blocked(),
                    can_report: crate::report::can_report_chat(
                        chat.can_be_reported,
                        is_saved_messages,
                    ),
                    // A one-to-one chat has no administrators and no log.
                    can_read_event_log: false,
                    supergroup_id: 0,
                })
            }
            ChatKind::BasicGroup => {
                let (group, full) = tokio::join!(
                    self.handle.send_raw(json!({
                        "@type": "getBasicGroup",
                        "basic_group_id": chat.basic_group_id,
                    })),
                    self.handle.send_raw(json!({
                        "@type": "getBasicGroupFullInfo",
                        "basic_group_id": chat.basic_group_id,
                    })),
                );
                let group = group?;
                let full = full?;
                Ok(ChatProfile {
                    title: chat.title,
                    kind: chat.kind,
                    user_kind: None,
                    is_saved_messages: false,
                    username: String::new(),
                    phone_number: String::new(),
                    about: full["description"].as_str().unwrap_or("").to_owned(),
                    presence: None,
                    is_premium: false,
                    member_count: group["member_count"].as_i64(),
                    invite_link: invite_link(&full),
                    message_auto_delete_time: chat.message_auto_delete_time,
                    can_set_auto_delete,
                    can_edit: offers_editing(chat.kind, chat.permissions, &group),
                    // A basic group's members come with its full info.
                    can_get_members: true,
                    secret_chat: None,
                    // A group has no single peer to block; blocking one of
                    // its senders is a different surface.
                    can_block: false,
                    is_blocked: false,
                    can_report: crate::report::can_report_chat(chat.can_be_reported, false),
                    // A basic group keeps no event log: TDLib's
                    // `getChatEventLog` is a supergroup request.
                    can_read_event_log: false,
                    supergroup_id: 0,
                })
            }
            ChatKind::Supergroup { .. } => {
                let (group, full) = tokio::join!(
                    self.handle.send_raw(json!({
                        "@type": "getSupergroup",
                        "supergroup_id": chat.supergroup_id,
                    })),
                    self.handle.send_raw(json!({
                        "@type": "getSupergroupFullInfo",
                        "supergroup_id": chat.supergroup_id,
                    })),
                );
                let group = group?;
                let full = full?;
                Ok(ChatProfile {
                    title: chat.title,
                    kind: chat.kind,
                    user_kind: None,
                    is_saved_messages: false,
                    username: primary_username(&group),
                    phone_number: String::new(),
                    about: full["description"].as_str().unwrap_or("").to_owned(),
                    presence: None,
                    is_premium: false,
                    member_count: full["member_count"]
                        .as_i64()
                        .or_else(|| group["member_count"].as_i64()),
                    invite_link: invite_link(&full),
                    message_auto_delete_time: chat.message_auto_delete_time,
                    can_set_auto_delete,
                    can_edit: offers_editing(chat.kind, chat.permissions, &group),
                    can_get_members: full["can_get_members"].as_bool().unwrap_or(false),
                    secret_chat: None,
                    can_block: false,
                    is_blocked: false,
                    can_report: crate::report::can_report_chat(chat.can_be_reported, false),
                    can_read_event_log: ChatMemberStatus::parse(&group["status"]).is_privileged(),
                    supergroup_id: chat.supergroup_id,
                })
            }
        }
    }

    /// Blocks or unblocks the person on the other side of a one-to-one chat.
    ///
    /// Telegram blocks a *sender*, so a secret chat blocks the user behind it
    /// rather than the secret chat — Unigram's `ToggleIsBlocked` resolves
    /// `ChatTypeSecret` to `secret.UserId` for exactly that reason. A group or
    /// channel has no such peer and is refused here rather than sent as a
    /// `messageSenderChat` the user never asked for.
    pub async fn set_chat_blocked(&self, chat: &Chat, blocked: bool) -> TdResult<()> {
        let Some(user_id) = chat.kind.peer_user_id().filter(|id| *id != 0) else {
            return Err(TdError::Decode(
                "only a private or secret chat has a person to block".into(),
            ));
        };
        self.set_sender_blocked(
            &crate::account::BlockedSender {
                user_id,
                chat_id: 0,
            },
            blocked,
        )
        .await
    }

    /// Searches one conversation with TDLib-owned pagination. Secret chats
    /// use their dedicated string-offset request; every other chat uses the
    /// `next_from_message_id` returned by `searchChatMessages`.
    pub async fn search_chat_messages(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        query: &str,
        next: Option<&ChatMessageSearchOffset>,
        limit: i64,
    ) -> TdResult<ChatMessageSearchPage> {
        let chat = match self.store.chat(chat_id) {
            Some(chat) => chat,
            None => self.get_chat(chat_id).await?,
        };
        let secret = matches!(chat.kind, ChatKind::Secret { .. });
        let request = chat_message_search_request(chat_id, topic, query, secret, next, limit, None);
        let response = self.handle.send_raw(request).await?;
        Ok(parse_chat_message_search_page(&response, secret))
    }

    /// One page of a chat's shared media of a given kind.
    ///
    /// This is `searchChatMessages` with an empty query and a
    /// `SearchMessagesFilter`, which is how Telegram's own clients build a
    /// profile's media tabs — there is no dedicated request. The pagination
    /// cursor is the same one in-chat search uses, so a secret chat's
    /// string offset keeps working here too.
    pub async fn chat_media(
        &self,
        chat_id: ChatId,
        filter: crate::profile::MediaFilter,
        next: Option<&ChatMessageSearchOffset>,
        limit: i64,
    ) -> TdResult<ChatMessageSearchPage> {
        // Deliberately `searchChatMessages` for *every* chat, secret ones
        // included — the opposite of what in-chat search does. The two TDLib
        // requests split on the query, not on the chat: `searchSecretMessages`
        // says "If empty, searchChatMessages must be used instead", and
        // `searchChatMessages` says it cannot be used in a secret chat only
        // "with a non-empty query". Shared media is an empty query, so this
        // is the request for it, and routing secret chats away from it is
        // what TDLib rejects.
        let request =
            chat_message_search_request(chat_id, None, "", false, next, limit, Some(filter));
        let response = self.handle.send_raw(request).await?;
        Ok(parse_chat_message_search_page(&response, false))
    }

    /// The members of a group or channel.
    ///
    /// A basic group hands its whole membership over inside
    /// `basicGroupFullInfo`, so `offset` and `limit` do not apply and the
    /// page is always complete. A supergroup or channel is paged through
    /// `getSupergroupMembers`, which TDLib refuses unless
    /// `supergroupFullInfo.can_get_members` — `profile::profile_tabs`
    /// consults the same flag so this is not reached where it would fail.
    pub async fn chat_members(
        &self,
        chat_id: ChatId,
        filter: crate::moderation::MemberFilter,
        query: &str,
        offset: i64,
        limit: i64,
    ) -> TdResult<ChatMemberPage> {
        let chat = match self.store.chat(chat_id) {
            Some(chat) => chat,
            None => self.get_chat(chat_id).await?,
        };
        let (raw_members, total_count, has_more) = match chat.kind {
            ChatKind::BasicGroup => {
                let full = self
                    .handle
                    .send_raw(json!({
                        "@type": "getBasicGroupFullInfo",
                        "basic_group_id": chat.basic_group_id,
                    }))
                    .await?;
                let members = full["members"].as_array().cloned().unwrap_or_default();
                let total = members.len() as i64;
                (members, total, false)
            }
            ChatKind::Supergroup { .. } => {
                let limit = limit.clamp(1, 200);
                let page = self
                    .handle
                    .send_raw(json!({
                        "@type": "getSupergroupMembers",
                        "supergroup_id": chat.supergroup_id,
                        "filter": if filter.takes_query() {
                            json!({"@type": filter.td_type(), "query": query})
                        } else {
                            json!({"@type": filter.td_type()})
                        },
                        "offset": offset,
                        "limit": limit,
                    }))
                    .await?;
                let members = page["members"].as_array().cloned().unwrap_or_default();
                let total = page["total_count"].as_i64().unwrap_or(members.len() as i64);
                // `chatMembers.total_count` is documented as *approximate*,
                // so it cannot decide when to stop: an under-report would
                // hide the rest of the membership behind a Load more that
                // was never offered. A full page is the only evidence that
                // there may be another one.
                let has_more = members.len() as i64 >= limit;
                (members, total, has_more)
            }
            // A private or secret chat has no membership to list. Returning
            // an empty page rather than an error keeps the caller simple;
            // the tab does not exist for these anyway.
            ChatKind::Private { .. } | ChatKind::Secret { .. } => (Vec::new(), 0, false),
        };

        let mut members = Vec::with_capacity(raw_members.len());
        for raw in &raw_members {
            let status = ChatMemberStatus::parse(&raw["status"]);
            let inviter_user_id = raw["inviter_user_id"].as_i64().unwrap_or(0);
            let tag = raw["tag"].as_str().unwrap_or("").to_owned();
            let entry = match MessageSender::parse(&raw["member_id"]) {
                Some(MessageSender::User(user_id)) => {
                    let user = match self.store.user(user_id) {
                        Some(user) => Some(user),
                        None => self
                            .handle
                            .send_raw(json!({"@type": "getUser", "user_id": user_id}))
                            .await
                            .ok()
                            .map(|v| User::parse(&v)),
                    };
                    match user {
                        Some(user) => {
                            let name = user.full_name();
                            ChatMemberEntry {
                                user_id,
                                member_id: MessageSender::User(user_id),
                                inviter_user_id,
                                tag: tag.clone(),
                                name: if name.trim().is_empty() {
                                    format!("User {user_id}")
                                } else {
                                    name
                                },
                                username: user
                                    .usernames
                                    .first()
                                    .map(|name| name.trim_start_matches('@').to_owned())
                                    .unwrap_or_default(),
                                status,
                                is_bot: user.kind == UserKind::Bot,
                            }
                        }
                        None => ChatMemberEntry {
                            user_id,
                            member_id: MessageSender::User(user_id),
                            inviter_user_id,
                            tag: tag.clone(),
                            name: format!("User {user_id}"),
                            username: String::new(),
                            status,
                            is_bot: false,
                        },
                    }
                }
                // A chat posting as itself: name it from the store if it is
                // known, and give it no user id so nothing tries to open a
                // private chat with a channel.
                Some(MessageSender::Chat(sender_chat_id)) => ChatMemberEntry {
                    user_id: 0,
                    member_id: MessageSender::Chat(sender_chat_id),
                    inviter_user_id,
                    tag: tag.clone(),
                    name: self
                        .store
                        .with_chat(sender_chat_id, |chat| chat.title.clone())
                        .filter(|title| !title.trim().is_empty())
                        .unwrap_or_else(|| format!("Chat {sender_chat_id}")),
                    username: String::new(),
                    status,
                    is_bot: false,
                },
                None => continue,
            };
            members.push(entry);
        }
        Ok(ChatMemberPage {
            total_count,
            members,
            has_more,
        })
    }
}
