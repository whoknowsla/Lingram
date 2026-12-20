//! Chat list loading and the chat-list row operations (pin, mute, archive,
//! mark read, delete, Saved Messages), the chat/message searches that feed
//! the search surfaces, profiles and member lists.

use super::*;

impl Session {
    /// The `loadChats` contract: ask TDLib to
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
    /// Unlike `close`, the wait belongs to its caller: a picker closed while
    /// it is still waiting cancels it.
    async fn await_chat_lists(
        &self,
        mut events: crate::events::Subscription,
        lists: Vec<ChatListKey>,
        target: usize,
    ) {
        use tokio::time::{timeout, Duration, Instant};
        const QUIET: Duration = Duration::from_millis(250);
        const DEADLINE: Duration = Duration::from_millis(2000);

        let store = Arc::clone(&self.store);
        let task = RuntimeTask::spawn(async move {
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
    /// merges them with the address book. Groups and channels are skipped —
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
        join_all(LISTS.map(|list| self.ensure_chat_list(list, SCAN))).await;
        self.await_chat_lists(events, LISTS.to_vec(), SCAN).await;

        let mut recent_ids: Vec<UserId> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for list in LISTS {
            for chat_id in self.store.with_chat_list(list, |idx| idx.range(0, SCAN)) {
                let user_id = match self.store.with_chat(chat_id, |chat| chat.kind) {
                    Some(ChatKind::Private { user_id })
                    | Some(ChatKind::Secret { user_id, .. }) => user_id,
                    _ => continue,
                };
                if user_id != 0 && seen.insert(user_id) {
                    recent_ids.push(user_id);
                }
            }
        }
        let recent = self.fetch_users(recent_ids, "member candidate").await;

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

    /// Runs the three chat searches (`searchChats`, `searchChatsOnServer`,
    /// `searchPublicChats`) and returns them grouped. Errors in one section
    /// never blank the others — a failed global lookup still leaves the local
    /// matches usable — but they are not hidden either:
    /// [`RawResults::incomplete`](crate::search::RawResults::incomplete)
    /// says one failed, so an empty answer is not reported as "no results".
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
            incomplete: local.is_none() || on_server.is_none() || public.is_none(),
            local: local.unwrap_or_default(),
            on_server: on_server.unwrap_or_default(),
            public: public.unwrap_or_default(),
        }
    }

    /// One of the searches; `None` when TDLib refused it (logged), which is
    /// not the same answer as no match.
    async fn search_call(&self, request: Value) -> Option<Vec<Chat>> {
        let name = request["@type"].as_str().unwrap_or("?").to_owned();
        match self.handle.send_raw(request).await {
            Ok(response) => Some(self.resolve_chats(&response).await),
            Err(e) => {
                tracing::debug!(request = %name, error = %e, "chat search failed");
                None
            }
        }
    }

    /// Turns a TDLib `chats` response into chat objects.
    ///
    /// The ids may name chats the reducer has not applied yet: TDLib sends
    /// `updateNewChat` before the response, but the update travels through
    /// the reducer's queue while the response resolves here, so a store miss
    /// is expected rather than exceptional — fall back to `getChat`.
    ///
    /// The misses are fetched together, in the order TDLib ranked them, so
    /// a page of fifty costs one round trip rather than fifty, and one that
    /// cannot be read is left out and logged, as `fetch_users` does.
    async fn resolve_chats(&self, response: &Value) -> Vec<Chat> {
        let ids: Vec<ChatId> = response["chat_ids"]
            .as_array()
            .map(|a| a.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        let resolved = join_all(ids.into_iter().map(|id| self.chat_or_fetch(id))).await;
        found_or_logged(resolved, "chat search result")
    }

    pub async fn get_chat(&self, chat_id: ChatId) -> TdResult<Chat> {
        let v = self
            .handle
            .send_raw(json!({"@type": "getChat", "chat_id": chat_id}))
            .await?;
        let mut chat = Chat::parse(&v);
        // A chat on its scope's default is as muted as the scope, which only
        // the store knows.
        chat.is_muted = self.store.resolve_mute(&chat.kind, chat.mute_setting);
        Ok(chat)
    }

    /// Resolves an exact `@username` to a chat, creating the private chat if
    /// needed so it can be opened and written to.
    pub async fn search_public_chat(&self, username: &str) -> TdResult<Chat> {
        let username = crate::search::normalize_query(username);
        // TDLib promises `updateNewChat` before returning the chat, but the
        // reducer consumes that update on another task. Subscribe first and
        // do not hand GTK an id until the Store can actually open it.
        let events = self.subscribe(EventFilter::ChatList);
        let v = self
            .handle
            .send_raw(json!({"@type": "searchPublicChat", "username": username}))
            .await?;
        let chat = Chat::parse(&v);
        self.wait_for_chat(chat.id, events).await?;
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
        let events = self.subscribe(EventFilter::ChatList);
        let response = self.handle.send_raw(message_link_info_request(url)).await?;
        let target = MessageLinkTarget::parse(&response);
        self.wait_for_chat(target.chat_id, events).await?;
        Ok(target)
    }

    /// Joins a public group or channel that has already been resolved by
    /// username.
    pub async fn join_chat(&self, chat_id: ChatId) -> TdResult<ChatJoin> {
        self.join_and_wait(join_chat_request(chat_id)).await
    }

    /// Joins through the exact invite string TDLib returned from
    /// `getInternalLinkType`; reassembling its hash would lose subscription
    /// and join-request semantics.
    pub async fn join_chat_by_invite(&self, invite_link: &str) -> TdResult<ChatJoin> {
        self.join_and_wait(join_chat_by_invite_request(invite_link))
            .await
    }

    /// Sends a join request and, when it joined, waits for the reducer to
    /// hold the chat before handing its id back.
    async fn join_and_wait(&self, request: Value) -> TdResult<ChatJoin> {
        let events = self.subscribe(EventFilter::ChatList);
        let response = self.handle.send_raw(request).await?;
        let result = ChatJoin::parse(&response);
        if let ChatJoin::Joined(chat_id) = result {
            self.wait_for_chat(chat_id, events).await?;
        }
        Ok(result)
    }

    /// Creates or retrieves the ordinary private chat for an id-based
    /// mention, waiting for the reducer before returning its id.
    pub async fn private_chat_id(&self, user_id: UserId) -> TdResult<ChatId> {
        let (chat_id, events) = self
            .request_user_chat(user_id, create_private_chat_request(user_id))
            .await?;
        self.wait_for_chat(chat_id, events).await?;
        Ok(chat_id)
    }

    /// Makes a chat named by id openable: one this account has heard of
    /// through another object — a channel's discussion group, the channel a
    /// group discusses — but whose `updateNewChat` the store may not have
    /// applied yet. `getChat` is asked, TDLib sends the chat before
    /// answering, and the id is handed back once the reducer holds it.
    pub async fn openable_chat(&self, chat_id: ChatId) -> TdResult<ChatId> {
        if self.store.with_chat(chat_id, |_| ()).is_some() {
            return Ok(chat_id);
        }
        let events = self.subscribe(EventFilter::ChatList);
        self.get_chat(chat_id).await?;
        self.wait_for_chat(chat_id, events).await?;
        Ok(chat_id)
    }

    /// Waits until the reducer holds `chat_id`, so the id can be opened.
    /// `events` is a [`EventFilter::ChatList`] subscription taken before the
    /// request that returned the id. Bounded like every such wait
    /// ([`Session::wait_for_store`]): a chat whose `updateNewChat` never
    /// reaches the store is an error, not a window that never opens.
    pub(super) async fn wait_for_chat(
        &self,
        chat_id: ChatId,
        events: crate::events::Subscription,
    ) -> TdResult<()> {
        if chat_id == 0 {
            return Err(TdError::Decode("TDLib returned no chat identifier".into()));
        }
        self.wait_for_store(events, &format!("chat {chat_id}"), move |store| {
            store.with_chat(chat_id, |_| ()).is_some()
        })
        .await
    }

    // -- Chat-list operations ------------------------------------------

    pub async fn move_chat_to_list(&self, chat_id: ChatId, list: ChatListKey) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "addChatToList",
                "chat_id": chat_id,
                "chat_list": list.to_json(),
            }))
            .await
            .map(drop)
    }

    pub async fn set_chat_pinned(
        &self,
        chat_id: ChatId,
        list: ChatListKey,
        pinned: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "toggleChatIsPinned",
                "chat_list": list.to_json(),
                "chat_id": chat_id,
                "is_pinned": pinned,
            }))
            .await
            .map(drop)
    }

    /// Sets every one of a chat's notification settings back to the
    /// account's default, keeping the chat's own values beside them. TDLib
    /// asks for this together with the `addChatToList` that brings an
    /// automatically archived chat back (`chatActionBar*.can_unarchive`):
    /// the automatic archiving muted it.
    pub async fn reset_chat_notification_settings(&self, chat_id: ChatId) -> TdResult<()> {
        let chat = self
            .handle
            .send_raw(json!({"@type": "getChat", "chat_id": chat_id}))
            .await?;
        let settings = notification_defaults(&chat["notification_settings"])
            .ok_or_else(|| TdError::Decode("getChat returned no notification settings".into()))?;
        self.handle
            .send_raw(json!({
                "@type": "setChatNotificationSettings",
                "chat_id": chat_id,
                "notification_settings": settings,
            }))
            .await
            .map(drop)
    }

    /// Preserves every per-chat notification flag while changing only the
    /// mute duration.
    ///
    /// `setChatNotificationSettings` replaces the whole object and TDLib has
    /// no request that changes one field, so this reads the current object
    /// and writes it back. A flag another device changes between the two
    /// requests is overwritten; the read is fresh from TDLib rather than the
    /// store's copy to keep that window as small as it can be.
    pub async fn set_chat_muted(&self, chat_id: ChatId, muted: bool) -> TdResult<()> {
        let chat = self
            .handle
            .send_raw(json!({"@type": "getChat", "chat_id": chat_id}))
            .await?;
        let settings = muted_chat_settings(&chat, muted)?;
        self.handle
            .send_raw(json!({
                "@type": "setChatNotificationSettings",
                "chat_id": chat_id,
                "notification_settings": settings,
            }))
            .await
            .map(drop)
    }

    /// The chat-list mark command: real unread counters are cleared with
    /// their dedicated requests; otherwise the manual unread flag is toggled.
    ///
    /// The counters are independent, so their requests go out together and
    /// one refusal does not leave the others uncleared; the first failure is
    /// what is reported.
    ///
    /// The unread counter is cleared by viewing the newest message, and
    /// `chat.last_message` "may be null if none or unknown". Then the newest
    /// message is asked for instead of sending nothing, so "marked as read"
    /// is never said over a counter nothing touched. When there is none to
    /// view, that is the failure reported.
    pub async fn toggle_chat_read(&self, chat: &Chat) -> TdResult<()> {
        let has_counters = chat.unread_count > 0
            || chat.unread_mention_count > 0
            || chat.unread_reaction_count > 0;
        if !has_counters {
            return self
                .handle
                .send_raw(json!({
                    "@type": "toggleChatIsMarkedAsUnread",
                    "chat_id": chat.id,
                    "is_marked_as_unread": !chat.is_marked_as_unread,
                }))
                .await
                .map(drop);
        }
        let (newest, lookup) = match (chat.unread_count > 0, &chat.last_message) {
            (false, _) => (None, Ok(())),
            (true, Some(last)) => (Some(last.id), Ok(())),
            (true, None) => match self.newest_message_id(chat.id).await {
                Ok(id) => (Some(id), Ok(())),
                Err(error) => (None, Err(error)),
            },
        };
        let sent = self.send_all(chat_read_requests(chat, newest)).await;
        lookup.and(sent)
    }

    /// The id of the newest message in a chat, read from TDLib.
    async fn newest_message_id(&self, chat_id: ChatId) -> TdResult<MessageId> {
        let newest = HistoryRequest {
            from_message_id: 0,
            offset: 0,
            limit: 1,
        };
        self.fetch_history(chat_id, None, &newest)
            .await?
            .first()
            .map(|message| message.id)
            .ok_or_else(|| TdError::Decode("getChatHistory returned no message to read".into()))
    }

    /// Delete/leave semantics: groups and channels are left; private chats
    /// remove their history; secret chats use TDLib's dedicated deletion.
    /// [`delete_chat_requests`] says which requests each shape takes.
    ///
    /// `revoke` is the "Also delete for {name}" choice and only reaches
    /// TDLib on a private chat — the only shape where
    /// `permissions::delete_offers_revoke` lets it be asked. Leaving a group
    /// is not a revoke, and `deleteChat` has no such flag.
    pub async fn delete_chat(&self, chat: &Chat, revoke: bool) -> TdResult<()> {
        let still_member = self.store.member_status(chat).is_none_or(holds_membership);
        // In order, stopping at the first refusal: a basic group's history is
        // only removed once leaving it has worked. Should that second step
        // fail, the group is no longer a member's, so a retry goes straight
        // to it.
        for request in delete_chat_requests(chat, still_member, revoke) {
            self.handle.send_raw(request).await?;
        }
        Ok(())
    }

    /// Marks every chat in a list as read (`readChatList`).
    pub async fn read_chat_list(&self, list: ChatListKey) -> TdResult<()> {
        self.handle
            .send_raw(json!({"@type": "readChatList", "chat_list": list.to_json()}))
            .await
            .map(drop)
    }

    /// Removes a chat's messages for this account and keeps the chat in the
    /// list (`deleteChatHistory` with `remove_from_chat_list` false). Nothing
    /// is revoked: the other side keeps its copy.
    pub async fn clear_chat_history(&self, chat_id: ChatId) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "deleteChatHistory",
                "chat_id": chat_id,
                "remove_from_chat_list": false,
                "revoke": false,
            }))
            .await
            .map(drop)
    }

    /// Returns the private chat with the signed-in user: Telegram's Saved
    /// Messages. Subscribe before requesting it because TDLib guarantees
    /// `updateNewChat` before the response, and the reducer must apply that
    /// update before GTK is allowed to open the returned identifier.
    pub async fn saved_messages_chat_id(&self) -> TdResult<ChatId> {
        let me = self.get_me().await?;
        if me.id == 0 {
            return Err(TdError::Decode("getMe returned no user identifier".into()));
        }
        self.private_chat_id(me.id).await
    }

    /// Loads the server-owned information behind the clickable conversation
    /// title, keeping raw TDLib objects below the GTK boundary.
    pub async fn chat_profile(&self, chat_id: ChatId) -> TdResult<ChatProfile> {
        let chat = self.chat_or_fetch(chat_id).await?;
        let is_saved_messages = is_saved_messages(chat.kind, self.store.my_id());
        // Needs the member status, the peer and the secret chat's state,
        // which the profile itself does not carry.
        let can_set_auto_delete = crate::permissions::can_change_auto_delete(
            &chat.kind,
            chat.permissions,
            self.store.member_status(&chat),
            self.store.one_to_one(&chat),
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
                // The bio is all the full info adds here. A person whose full
                // info cannot be read — deleted, or out of this account's
                // reach — still has the profile `getUser` describes, the way
                // a missing secret-chat state below still opens one.
                let full = full.unwrap_or_else(|error| {
                    tracing::warn!(%error, "getUserFullInfo failed; the profile opens without a bio");
                    Value::Null
                });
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
                            .inspect_err(|error| {
                                tracing::warn!(%error, "getSecretChat failed; the profile opens without its state");
                            })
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
                    // Somebody else's text, read aloud as a row of its own:
                    // stripped of the bidi controls and invisible characters
                    // that could make it say something other than it shows.
                    about: crate::text::sanitize_spoken(full["bio"]["text"].as_str().unwrap_or("")),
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
                    id: chat.id,
                    restriction_reason: restriction_reason(&raw_user),
                    has_sensitive_content: has_sensitive_content(&raw_user),
                    reads_all_group_messages: user.reads_all_group_messages,
                    // From the bio exactly as TDLib sent it: entity offsets
                    // count UTF-16 units of that text, not of the cleaned
                    // one above.
                    about_links: crate::links::profile_links(&FormattedText::parse(&full["bio"])),
                    linked_chat_id: 0,
                    // Nobody asks to join a one-to-one chat.
                    pending_join_requests: 0,
                    can_manage_join_requests: false,
                })
            }
            ChatKind::BasicGroup => {
                let (group, full) = self.basic_group_with_full_info(chat.basic_group_id).await?;
                let (can_manage_join_requests, pending_join_requests) =
                    self.join_request_facts(&chat, &group).await;
                Ok(ChatProfile {
                    title: chat.title,
                    kind: chat.kind,
                    user_kind: None,
                    is_saved_messages: false,
                    username: String::new(),
                    phone_number: String::new(),
                    about: crate::text::sanitize_spoken(full["description"].as_str().unwrap_or("")),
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
                    id: chat.id,
                    // `basicGroup` carries no restriction information.
                    restriction_reason: String::new(),
                    has_sensitive_content: false,
                    reads_all_group_messages: false,
                    // A description is plain text, and only a supergroup
                    // can be linked to a channel.
                    about_links: Vec::new(),
                    linked_chat_id: 0,
                    pending_join_requests,
                    can_manage_join_requests,
                })
            }
            ChatKind::Supergroup { .. } => {
                let (group, full) = self.supergroup_with_full_info(chat.supergroup_id).await?;
                let (can_manage_join_requests, pending_join_requests) =
                    self.join_request_facts(&chat, &group).await;
                Ok(ChatProfile {
                    title: chat.title,
                    kind: chat.kind,
                    user_kind: None,
                    is_saved_messages: false,
                    username: primary_username(&group),
                    phone_number: String::new(),
                    about: crate::text::sanitize_spoken(full["description"].as_str().unwrap_or("")),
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
                    id: chat.id,
                    restriction_reason: restriction_reason(&group),
                    has_sensitive_content: has_sensitive_content(&group),
                    reads_all_group_messages: false,
                    about_links: Vec::new(),
                    linked_chat_id: full["linked_chat_id"].as_i64().unwrap_or(0),
                    pending_join_requests,
                    can_manage_join_requests,
                })
            }
        }
    }

    /// Whether this account may answer the chat's join requests, and how
    /// many are waiting. The count is asked only of someone who may answer
    /// them; a read that fails leaves the entry closed rather than the
    /// profile unopened.
    async fn join_request_facts(&self, chat: &Chat, group: &Value) -> (bool, i64) {
        let status = ChatMemberStatus::parse(&group["status"]);
        if !crate::join_requests::can_manage(chat.kind, status) {
            return (false, 0);
        }
        match self.pending_join_requests(chat.id).await {
            Ok(pending) => (true, pending),
            Err(error) => {
                tracing::warn!(%error, "reading the pending join requests failed");
                (true, 0)
            }
        }
    }

    /// Blocks or unblocks the person on the other side of a one-to-one chat.
    ///
    /// Telegram blocks a *sender*, so a secret chat blocks the user behind it
    /// rather than the secret chat: `chatTypeSecret` resolves to its
    /// `user_id`. A group or channel has no such peer and is refused here
    /// rather than sent as a `messageSenderChat` the user never asked for.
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
    /// `narrowing` limits the search to one sender or to pinned messages;
    /// with it, an empty `query` lists all of them. A sender cannot be
    /// searched for in a secret chat, which TDLib does not support.
    pub async fn search_chat_messages(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        query: &str,
        next: Option<&ChatMessageSearchOffset>,
        limit: i64,
        narrowing: crate::types::SearchNarrowing,
    ) -> TdResult<ChatMessageSearchPage> {
        let chat = self.chat_or_fetch(chat_id).await?;
        let secret = secret_search(&chat.kind, query, &narrowing)?;
        let request = chat_message_search_request(
            chat_id, topic, query, secret, next, limit, None, narrowing,
        );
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
        let request = chat_message_search_request(
            chat_id,
            None,
            "",
            false,
            next,
            limit,
            Some(filter),
            Default::default(),
        );
        let response = self.handle.send_raw(request).await?;
        Ok(parse_chat_message_search_page(&response, false))
    }

    /// The members of a group or channel.
    ///
    /// A basic group hands its whole membership over inside
    /// `basicGroupFullInfo`, so its first page is always the complete one,
    /// whatever `limit` asked for; `filter` and `offset` are applied to it
    /// here ([`basic_group_page`]), since TDLib has no request that filters
    /// a basic group. A supergroup or channel is paged through
    /// `getSupergroupMembers`, which TDLib refuses unless
    /// `supergroupFullInfo.can_get_members` — `profile::profile_tabs`
    /// consults the same flag so this is not reached where it would fail —
    /// and which returns at most 200 a page, so a larger `limit` is cut to
    /// that.
    ///
    /// A page may therefore hold more or fewer members than `limit`: the next
    /// `offset` is this one plus `members.len()`, never plus `limit`.
    /// `total_count` is the size of the list `filter` selects, as TDLib's own
    /// `chatMembers.total_count` is — not of the whole membership.
    pub async fn chat_members(
        &self,
        chat_id: ChatId,
        filter: crate::moderation::MemberFilter,
        query: &str,
        offset: i64,
        limit: i64,
    ) -> TdResult<ChatMemberPage> {
        let chat = self.chat_or_fetch(chat_id).await?;
        let (raw_members, total_count, has_more) = match chat.kind {
            ChatKind::BasicGroup => {
                let full = self
                    .handle
                    .send_raw(json!({
                        "@type": "getBasicGroupFullInfo",
                        "basic_group_id": chat.basic_group_id,
                    }))
                    .await?;
                let (members, total) = basic_group_page(
                    full["members"].as_array().cloned().unwrap_or_default(),
                    filter,
                    offset,
                );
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

        // Every person on the page at once, rather than a round trip each.
        let user_ids: Vec<UserId> = raw_members
            .iter()
            .filter_map(|raw| match MessageSender::parse(&raw["member_id"]) {
                Some(MessageSender::User(user_id)) => Some(user_id),
                _ => None,
            })
            .collect();
        let mut users: std::collections::HashMap<UserId, User> = self
            .fetch_users(user_ids, "chat member")
            .await
            .into_iter()
            .map(|user| (user.id, user))
            .collect();

        let mut members = Vec::with_capacity(raw_members.len());
        for raw in &raw_members {
            let user = match MessageSender::parse(&raw["member_id"]) {
                Some(MessageSender::User(user_id)) => users.remove(&user_id),
                _ => None,
            };
            let entry = member_entry(raw, user, |chat_id| {
                self.store.with_chat(chat_id, |chat| chat.title.clone())
            });
            if let Some(entry) = entry {
                members.push(entry);
            }
        }
        Ok(ChatMemberPage {
            total_count,
            members,
            has_more,
        })
    }
}

/// Why Telegram restricts a user's or a supergroup's content, from its
/// `restriction_info` (null when there is none), cleaned for speech.
fn restriction_reason(object: &Value) -> String {
    crate::text::sanitize_spoken(
        object["restriction_info"]["restriction_reason"]
            .as_str()
            .unwrap_or("")
            .trim(),
    )
}

/// Whether the same `restriction_info` marks the content as sensitive.
fn has_sensitive_content(object: &Value) -> bool {
    object["restriction_info"]["has_sensitive_content"]
        .as_bool()
        .unwrap_or(false)
}

/// One `chatMember` as the Members tab and the moderation menus show it.
///
/// `user` is the person behind a user member, when TDLib could describe
/// them; `chat_title` names a chat that is a member, posting as itself. A
/// member TDLib sent no sender for is left out (`None`).
/// Whether a chat is the account's own Saved Messages: a one-to-one chat
/// with itself, once the account's own id is known.
fn is_saved_messages(kind: ChatKind, my_id: UserId) -> bool {
    match kind {
        ChatKind::Private { user_id } | ChatKind::Secret { user_id, .. } => {
            user_id != 0 && user_id == my_id
        }
        _ => false,
    }
}

pub(crate) fn member_entry(
    raw: &Value,
    user: Option<User>,
    chat_title: impl FnOnce(ChatId) -> Option<String>,
) -> Option<ChatMemberEntry> {
    let status = ChatMemberStatus::parse(&raw["status"]);
    let inviter_user_id = raw["inviter_user_id"].as_i64().unwrap_or(0);
    // An administrator's custom title is spoken in the member's row, so it
    // is a label like their name and is cleaned the same way.
    let tag = crate::text::sanitize_spoken(raw["tag"].as_str().unwrap_or(""));
    Some(match MessageSender::parse(&raw["member_id"])? {
        MessageSender::User(user_id) => ChatMemberEntry {
            user_id,
            member_id: MessageSender::User(user_id),
            inviter_user_id,
            tag,
            name: user
                .as_ref()
                .map(User::full_name)
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| t!("core-user-fallback-name", id = user_id.to_string())),
            username: user.as_ref().map(User::first_username).unwrap_or_default(),
            status,
            reads_all_group_messages: user
                .as_ref()
                .is_some_and(|user| user.reads_all_group_messages),
            is_bot: user.is_some_and(|user| user.kind == UserKind::Bot),
        },
        // A chat posting as itself: named from the store if it is known, and
        // given no user id so nothing tries to open a private chat with a
        // channel.
        MessageSender::Chat(sender_chat_id) => ChatMemberEntry {
            user_id: 0,
            member_id: MessageSender::Chat(sender_chat_id),
            inviter_user_id,
            tag,
            name: chat_title(sender_chat_id)
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| t!("core-chat-fallback-name", id = sender_chat_id.to_string())),
            username: String::new(),
            status,
            is_bot: false,
            reads_all_group_messages: false,
        },
    })
}

/// One page of a basic group's members, which TDLib hands over whole, and
/// the size of the list `filter` selects.
///
/// The membership arrives in one piece, so any page after the first is
/// empty — paging past it must not repeat it — while the count stays the
/// list's, on every page. The filters are answered from each member's
/// status: administrators are the owner and the admins, and the restricted
/// and removed lists are empty because a basic group's full info lists only
/// the people who are in it.
fn basic_group_page(
    members: Vec<Value>,
    filter: crate::moderation::MemberFilter,
    offset: i64,
) -> (Vec<Value>, i64) {
    use crate::moderation::MemberFilter;
    let selected: Vec<Value> = match filter {
        MemberFilter::Recent => members,
        MemberFilter::Administrators => members
            .into_iter()
            .filter(|member| {
                matches!(
                    ChatMemberStatus::parse(&member["status"]),
                    ChatMemberStatus::Creator { .. } | ChatMemberStatus::Administrator { .. }
                )
            })
            .collect(),
        MemberFilter::Restricted | MemberFilter::Banned => Vec::new(),
    };
    let total = selected.len() as i64;
    let page = if offset > 0 { Vec::new() } else { selected };
    (page, total)
}

/// The requests that clear a chat's real unread counters, one per counter
/// that is set. `newest` is the message whose viewing clears the unread
/// count — the chat's last message, or the one read from TDLib when the
/// chat did not carry it.
fn chat_read_requests(chat: &Chat, newest: Option<MessageId>) -> Vec<Value> {
    let mut requests = Vec::new();
    if chat.unread_count > 0 {
        if let Some(newest) = newest {
            requests.push(json!({
                "@type": "viewMessages",
                "chat_id": chat.id,
                "message_ids": [newest],
                "source": {"@type": "messageSourceChatList"},
                "force_read": true,
            }));
        }
    }
    if chat.unread_mention_count > 0 {
        requests.push(json!({"@type": "readAllChatMentions", "chat_id": chat.id}));
    }
    if chat.unread_reaction_count > 0 {
        requests.push(json!({"@type": "readAllChatReactions", "chat_id": chat.id}));
    }
    requests
}

/// Whether a group standing still holds a place in the group.
fn holds_membership(status: ChatMemberStatus) -> bool {
    match status {
        ChatMemberStatus::Left | ChatMemberStatus::Banned { .. } => false,
        ChatMemberStatus::Creator { is_member, .. }
        | ChatMemberStatus::Restricted { is_member, .. } => is_member,
        ChatMemberStatus::Administrator { .. } | ChatMemberStatus::Member => true,
    }
}

/// `settings` (a `chatNotificationSettings`) with every `use_default_*` flag
/// set, and every value beside them as it was: the whole object is written
/// back, and a field left out would not be "unchanged". `None` when it is
/// not an object.
fn notification_defaults(settings: &Value) -> Option<Value> {
    let mut settings = settings.clone();
    for (key, value) in settings.as_object_mut()? {
        if key.starts_with("use_default_") {
            *value = Value::Bool(true);
        }
    }
    Some(settings)
}

/// What deleting a chat from this account's list sends, in order.
///
/// - A **supergroup or channel** is left, and that is all. TDLib takes a
///   chat the user is not a member of out of every list by itself
///   (`DialogManager::is_dialog_removed_from_dialog_list`), and refuses
///   `deleteChatHistory` there once the user has left: deleting "for self"
///   needs a member of a private, non-forum supergroup
///   (`MessagesManager::can_delete_dialog`). Sending it anyway turned every
///   successful leave into "could not delete the chat".
/// - A **basic group** stays listed after leaving, so its history is removed
///   with it — and on its own when the user has already left, so a group
///   that is no longer theirs can still be cleared away.
/// - A **secret chat** has `deleteChat`; a **private chat** removes its
///   history, for both sides when `revoke` asks.
fn delete_chat_requests(chat: &Chat, still_member: bool, revoke: bool) -> Vec<Value> {
    let leave = json!({"@type": "leaveChat", "chat_id": chat.id});
    let remove_history = |revoke: bool| {
        json!({
            "@type": "deleteChatHistory",
            "chat_id": chat.id,
            "remove_from_chat_list": true,
            "revoke": revoke,
        })
    };
    match chat.kind {
        ChatKind::Supergroup { .. } => vec![leave],
        ChatKind::BasicGroup if still_member => vec![leave, remove_history(false)],
        ChatKind::BasicGroup => vec![remove_history(false)],
        ChatKind::Secret { .. } => vec![json!({"@type": "deleteChat", "chat_id": chat.id})],
        ChatKind::Private { .. } => vec![remove_history(revoke)],
    }
}

/// The chat's notification settings, whole, with only its own mute
/// changed: `setChatNotificationSettings` replaces every field, so the sound,
/// the preview and the mention settings are carried as `getChat` gave them.
fn muted_chat_settings(chat: &Value, muted: bool) -> TdResult<Value> {
    let mut settings = chat["notification_settings"].clone();
    if !settings.is_object() {
        return Err(TdError::Decode(
            "getChat returned no notification settings".into(),
        ));
    }
    settings["use_default_mute_for"] = Value::Bool(false);
    // A long-but-valid duration that stands for "mute indefinitely".
    settings["mute_for"] = Value::from(if muted { 632_053_052_i64 } else { 0 });
    Ok(settings)
}

/// Whether a search of a chat of `kind` is `searchSecretMessages` rather
/// than `searchChatMessages`, or an error for a search TDLib cannot make. An
/// empty query goes to `searchChatMessages` in every chat, as the shared
/// media lists do: that is the request TDLib names for it. A secret chat
/// cannot be searched by sender.
fn secret_search(
    kind: &ChatKind,
    query: &str,
    narrowing: &crate::types::SearchNarrowing,
) -> TdResult<bool> {
    let secret_chat = matches!(kind, ChatKind::Secret { .. });
    if secret_chat && narrowing.sender.is_some() {
        return Err(TdError::Decode(
            "a secret chat cannot be searched by sender".into(),
        ));
    }
    Ok(secret_chat && !query.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A whole-object write: what is not being changed goes back as it was.
    #[test]
    fn muting_a_chat_carries_its_other_notification_settings() {
        let chat = json!({"notification_settings": {
            "@type": "chatNotificationSettings",
            "use_default_mute_for": true, "mute_for": 0,
            "use_default_sound": false, "sound_id": "42",
            "use_default_show_preview": false, "show_preview": false,
            "disable_mention_notifications": true,
            "a_field_from_a_later_schema": 7,
        }});
        for (muted, mute_for) in [(true, 632_053_052), (false, 0)] {
            let settings = muted_chat_settings(&chat, muted).expect("settings");
            assert_eq!(settings["@type"], "chatNotificationSettings");
            assert_eq!(settings["use_default_mute_for"], false);
            assert_eq!(settings["mute_for"], mute_for);
            for field in [
                "use_default_sound",
                "sound_id",
                "use_default_show_preview",
                "show_preview",
                "disable_mention_notifications",
                "a_field_from_a_later_schema",
            ] {
                assert_eq!(
                    settings[field], chat["notification_settings"][field],
                    "{field}"
                );
            }
        }
        assert!(muted_chat_settings(&json!({}), true).is_err());
    }

    #[test]
    fn only_a_secret_chat_searched_for_words_uses_the_secret_search() {
        let secret = ChatKind::Secret {
            secret_chat_id: 9,
            user_id: 7,
        };
        let private = ChatKind::Private { user_id: 7 };
        let plain = crate::types::SearchNarrowing::default();
        assert_eq!(secret_search(&secret, "x", &plain).ok(), Some(true));
        assert_eq!(secret_search(&secret, "", &plain).ok(), Some(false));
        assert_eq!(secret_search(&secret, "   ", &plain).ok(), Some(false));
        assert_eq!(secret_search(&private, "x", &plain).ok(), Some(false));
        let by_sender = crate::types::SearchNarrowing {
            sender: Some(crate::types::MessageSender::User(7)),
            pinned: false,
        };
        assert!(secret_search(&secret, "x", &by_sender).is_err());
        assert!(secret_search(&secret, "", &by_sender).is_err());
        assert_eq!(secret_search(&private, "x", &by_sender).ok(), Some(false));
    }

    /// A custom title is spoken in the member's row, so a right-to-left
    /// override hidden in it must not reorder what the row says.
    #[test]
    fn a_member_tag_is_cleaned_before_it_is_spoken() {
        let raw = json!({
            "@type": "chatMember",
            "member_id": {"@type": "messageSenderUser", "user_id": 7},
            "tag": "boss\u{202e}nimda",
            "inviter_user_id": 0,
            "status": {"@type": "chatMemberStatusMember", "member_until_date": 0},
        });
        let entry = member_entry(&raw, None, |_| None).expect("a user member");
        assert_eq!(entry.tag, "bossnimda");
        assert_eq!(entry.member_id, MessageSender::User(7));
        // A chat posting as itself is named from the store and has no user.
        let channel = json!({
            "@type": "chatMember",
            "member_id": {"@type": "messageSenderChat", "chat_id": -100},
            "tag": "",
            "status": {"@type": "chatMemberStatusMember", "member_until_date": 0},
        });
        let entry = member_entry(&channel, None, |_| Some("News".into())).expect("a chat");
        assert_eq!((entry.user_id, entry.name.as_str()), (0, "News"));
        assert!(member_entry(&json!({"@type": "chatMember"}), None, |_| None).is_none());
    }

    /// A member whose name is blank is still called something.
    #[test]
    fn a_member_with_a_blank_name_is_named_by_id() {
        let raw = json!({
            "@type": "chatMember",
            "member_id": {"@type": "messageSenderUser", "user_id": 7},
            "status": {"@type": "chatMemberStatusMember", "member_until_date": 0},
        });
        let blank = crate::types::test_user(7, "  ", "");
        let entry = member_entry(&raw, Some(blank), |_| None).expect("a user member");
        assert_eq!(entry.name, t!("core-user-fallback-name", id = "7"));
        let named = crate::types::test_user(7, "Ada", "");
        let entry = member_entry(&raw, Some(named), |_| None).expect("a user member");
        assert_eq!(entry.name, "Ada");
    }

    #[test]
    fn only_a_chat_with_oneself_is_saved_messages() {
        assert!(is_saved_messages(ChatKind::Private { user_id: 5 }, 5));
        assert!(!is_saved_messages(ChatKind::Private { user_id: 6 }, 5));
        // Before the account's own id is known, nothing is.
        assert!(!is_saved_messages(ChatKind::Private { user_id: 0 }, 0));
        assert!(!is_saved_messages(ChatKind::BasicGroup, 5));
    }

    /// Who may answer join requests gets the entry even when counting them
    /// failed; anyone else gets no entry and no request is made.
    #[test]
    fn the_join_request_entry_is_open_only_to_those_who_may_answer() {
        let session = Session::refusing();
        let group = crate::types::Chat {
            kind: ChatKind::Supergroup { is_channel: false },
            ..crate::types::test_chat(-100, "Club")
        };
        let facts = |status: Value| {
            crate::test_support::block_on(
                session.join_request_facts(&group, &json!({"status": status})),
                std::time::Duration::from_secs(5),
            )
            .expect("a refusal answers at once")
        };
        assert_eq!(
            facts(json!({"@type": "chatMemberStatusMember", "member_until_date": 0})),
            (false, 0)
        );
        assert_eq!(
            facts(
                json!({"@type": "chatMemberStatusCreator", "is_anonymous": false, "is_member": true})
            ),
            (true, 0)
        );
    }

    /// A restriction is a remote sentence and is cleaned like one; a null
    /// `restriction_info`, TDLib's "none", restricts nothing.
    #[test]
    fn a_restriction_reason_is_read_and_cleaned() {
        let restricted = json!({
            "@type": "supergroup",
            "restriction_info": {
                "@type": "restrictionInfo",
                "restriction_reason": " Blocked here\u{200b} ",
                "has_sensitive_content": true,
            },
        });
        assert_eq!(restriction_reason(&restricted), "Blocked here");
        assert!(has_sensitive_content(&restricted));
        let open = json!({"@type": "user", "restriction_info": null});
        assert_eq!(restriction_reason(&open), "");
        assert!(!has_sensitive_content(&open));
    }

    /// The bot's privacy fact is read from its type, and only a bot has it.
    #[test]
    fn a_bot_that_reads_every_message_says_so() {
        let bot = |reads: bool| {
            User::parse(&json!({
                "@type": "user",
                "id": 9,
                "type": {"@type": "userTypeBot", "can_read_all_group_messages": reads},
            }))
        };
        assert!(bot(true).reads_all_group_messages);
        assert!(!bot(false).reads_all_group_messages);
        let person = User::parse(&json!({
            "@type": "user",
            "id": 3,
            "type": {"@type": "userTypeRegular", "can_read_all_group_messages": true},
        }));
        assert!(!person.reads_all_group_messages);
        let raw = json!({
            "member_id": {"@type": "messageSenderUser", "user_id": 9},
            "status": {"@type": "chatMemberStatusMember", "member_until_date": 0},
        });
        let entry = member_entry(&raw, Some(bot(true)), |_| None).expect("a member");
        assert!(entry.is_bot && entry.reads_all_group_messages);
    }

    /// Unarchiving from the action bar hands every setting back to the
    /// default, and writes the chat's own values back as they were.
    #[test]
    fn notification_defaults_set_every_use_default_flag_and_keep_the_values() {
        let muted = json!({
            "@type": "chatNotificationSettings",
            "use_default_mute_for": false,
            "mute_for": 632_053_052,
            "use_default_sound": false,
            "sound_id": "5",
            "use_default_show_preview": true,
            "show_preview": false,
            "use_default_disable_mention_notifications": false,
            "disable_mention_notifications": true,
        });
        let reset = notification_defaults(&muted).expect("an object");
        assert_eq!(reset["@type"], "chatNotificationSettings");
        for flag in [
            "use_default_mute_for",
            "use_default_sound",
            "use_default_show_preview",
            "use_default_disable_mention_notifications",
        ] {
            assert_eq!(reset[flag], true, "{flag}");
        }
        assert_eq!(reset["mute_for"], 632_053_052);
        assert_eq!(reset["sound_id"], "5");
        assert_eq!(reset["disable_mention_notifications"], true);
        assert!(notification_defaults(&Value::Null).is_none());
    }

    fn chat(fields: Value) -> Chat {
        let mut raw = json!({"@type": "chat", "id": 42});
        for (key, value) in fields.as_object().expect("fields") {
            raw[key] = value.clone();
        }
        Chat::parse(&raw)
    }

    fn types(requests: &[Value]) -> Vec<&str> {
        requests
            .iter()
            .map(|request| request["@type"].as_str().unwrap_or(""))
            .collect()
    }

    #[test]
    fn leaving_a_supergroup_or_channel_sends_no_history_removal() {
        for is_channel in [false, true] {
            let group = chat(json!({"type": {
                "@type": "chatTypeSupergroup", "supergroup_id": 7, "is_channel": is_channel,
            }}));
            let requests = delete_chat_requests(&group, true, false);
            assert_eq!(types(&requests), ["leaveChat"]);
        }
    }

    #[test]
    fn a_basic_group_is_left_then_cleared_and_only_cleared_once_left() {
        let group = chat(json!({"type": {"@type": "chatTypeBasicGroup", "basic_group_id": 7}}));
        let requests = delete_chat_requests(&group, true, true);
        assert_eq!(types(&requests), ["leaveChat", "deleteChatHistory"]);
        // Leaving a group is never a revoke.
        assert_eq!(requests[1]["revoke"], json!(false));
        assert_eq!(requests[1]["remove_from_chat_list"], json!(true));

        let requests = delete_chat_requests(&group, false, false);
        assert_eq!(types(&requests), ["deleteChatHistory"]);
    }

    #[test]
    fn one_to_one_chats_keep_their_own_deletion() {
        let private = chat(json!({"type": {"@type": "chatTypePrivate", "user_id": 5}}));
        let requests = delete_chat_requests(&private, true, true);
        assert_eq!(types(&requests), ["deleteChatHistory"]);
        assert_eq!(requests[0]["revoke"], json!(true));

        let secret = chat(json!({"type": {
            "@type": "chatTypeSecret", "secret_chat_id": 3, "user_id": 5,
        }}));
        assert_eq!(
            types(&delete_chat_requests(&secret, true, false)),
            ["deleteChat"]
        );
    }

    #[test]
    fn membership_follows_the_standing() {
        assert!(holds_membership(ChatMemberStatus::Member));
        assert!(holds_membership(ChatMemberStatus::OWNER));
        assert!(!holds_membership(ChatMemberStatus::Left));
        assert!(!holds_membership(ChatMemberStatus::Banned {
            banned_until_date: 0
        }));
        assert!(!holds_membership(ChatMemberStatus::Creator {
            is_anonymous: false,
            is_member: false,
        }));
    }

    #[test]
    fn a_basic_group_page_honours_the_filter_and_the_offset() {
        use crate::moderation::MemberFilter;
        let member = |user_id: i64, status: &str| {
            json!({
                "member_id": {"@type": "messageSenderUser", "user_id": user_id},
                "status": {"@type": status},
            })
        };
        let members = vec![
            member(1, "chatMemberStatusCreator"),
            member(2, "chatMemberStatusMember"),
            member(3, "chatMemberStatusAdministrator"),
        ];
        let ids = |(page, _): (Vec<Value>, i64)| -> Vec<i64> {
            page.iter()
                .map(|m| m["member_id"]["user_id"].as_i64().unwrap_or(0))
                .collect()
        };
        assert_eq!(
            ids(basic_group_page(members.clone(), MemberFilter::Recent, 0)),
            [1, 2, 3]
        );
        assert_eq!(
            ids(basic_group_page(
                members.clone(),
                MemberFilter::Administrators,
                0
            )),
            [1, 3]
        );
        assert!(ids(basic_group_page(members.clone(), MemberFilter::Banned, 0)).is_empty());
        assert!(ids(basic_group_page(
            members.clone(),
            MemberFilter::Restricted,
            0
        ))
        .is_empty());
        // The whole membership was the first page; a second repeats nothing.
        assert!(ids(basic_group_page(members, MemberFilter::Recent, 3)).is_empty());
    }

    /// The count is the selected list's, as `chatMembers.total_count` is
    /// for a supergroup — and it stays that list's on a page past the first,
    /// which is empty because the first held everyone.
    #[test]
    fn a_basic_group_counts_the_selected_list_on_every_page() {
        use crate::moderation::MemberFilter;
        let member = |user_id: i64, status: &str| {
            json!({
                "member_id": {"@type": "messageSenderUser", "user_id": user_id},
                "status": {"@type": status},
            })
        };
        let members = vec![
            member(1, "chatMemberStatusCreator"),
            member(2, "chatMemberStatusMember"),
            member(3, "chatMemberStatusAdministrator"),
        ];
        assert_eq!(
            basic_group_page(members.clone(), MemberFilter::Recent, 0).1,
            3
        );
        assert_eq!(
            basic_group_page(members.clone(), MemberFilter::Administrators, 0).1,
            2
        );
        let (later, total) = basic_group_page(members, MemberFilter::Recent, 3);
        assert!(later.is_empty());
        assert_eq!(total, 3);
    }

    #[test]
    fn every_set_counter_gets_its_own_read_request() {
        let busy = chat(json!({
            "type": {"@type": "chatTypePrivate", "user_id": 5},
            "unread_count": 3,
            "unread_mention_count": 1,
            "unread_reaction_count": 2,
            "last_message": {"@type": "message", "id": 900, "chat_id": 42},
        }));
        let requests = chat_read_requests(&busy, Some(900));
        assert_eq!(
            types(&requests),
            [
                "viewMessages",
                "readAllChatMentions",
                "readAllChatReactions"
            ]
        );
        assert_eq!(requests[0]["message_ids"], json!([900]));
        assert_eq!(requests[0]["force_read"], json!(true));

        let quiet = chat(json!({"type": {"@type": "chatTypePrivate", "user_id": 5}}));
        assert!(chat_read_requests(&quiet, None).is_empty());
    }

    /// A chat whose last message the snapshot does not carry is read up to
    /// the newest message TDLib names instead — the counter is never left
    /// standing behind an empty request list reported as success.
    #[test]
    fn the_unread_count_is_cleared_through_whichever_message_is_newest() {
        let unknown_last = chat(json!({
            "type": {"@type": "chatTypePrivate", "user_id": 5},
            "unread_count": 3,
        }));
        assert!(unknown_last.last_message.is_none());
        let requests = chat_read_requests(&unknown_last, Some(77));
        assert_eq!(types(&requests), ["viewMessages"]);
        assert_eq!(requests[0]["message_ids"], json!([77]));
        // Without one, nothing is sent: the caller reports the failed lookup.
        assert!(chat_read_requests(&unknown_last, None).is_empty());
    }
}
