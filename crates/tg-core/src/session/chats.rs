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
                    secret_chat,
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
                    secret_chat: None,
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
                    secret_chat: None,
                })
            }
        }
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
        let request = chat_message_search_request(chat_id, topic, query, secret, next, limit);
        let response = self.handle.send_raw(request).await?;
        Ok(parse_chat_message_search_page(&response, secret))
    }
}
