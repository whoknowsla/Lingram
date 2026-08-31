//! Bots: commands, mentionable members, callback answers, links and the
//! invoice checkout round trips.

use super::*;

impl Session {
    /// The commands the bots in this chat advertise, for the composer's `/`
    /// completion.
    ///
    /// A private chat has one bot and its commands need no `@bot` qualifier.
    /// A group can have several, and TDLib groups the lists by bot, so each
    /// command is tagged with the username that disambiguates it — which is
    /// also what has to be typed for the right bot to receive it.
    pub async fn bot_commands(&self, chat_id: ChatId) -> TdResult<Vec<BotCommand>> {
        let Some(chat) = self.store.chat(chat_id) else {
            return Ok(Vec::new());
        };
        match chat.kind {
            ChatKind::Private { user_id } | ChatKind::Secret { user_id, .. } => {
                if self.store.user(user_id).map(|u| u.kind) != Some(UserKind::Bot) {
                    return Ok(Vec::new());
                }
                let full = self
                    .handle
                    .send_raw(json!({"@type": "getUserFullInfo", "user_id": user_id}))
                    .await?;
                Ok(parse_bot_commands(&full["bot_info"]["commands"], ""))
            }
            ChatKind::BasicGroup => {
                let full = self
                    .handle
                    .send_raw(json!({
                        "@type": "getBasicGroupFullInfo",
                        "basic_group_id": chat.basic_group_id,
                    }))
                    .await?;
                self.group_bot_commands(&full["bot_commands"]).await
            }
            ChatKind::Supergroup { .. } => {
                let full = self
                    .handle
                    .send_raw(json!({
                        "@type": "getSupergroupFullInfo",
                        "supergroup_id": chat.supergroup_id,
                    }))
                    .await?;
                self.group_bot_commands(&full["bot_commands"]).await
            }
        }
    }

    /// Users offered by Unigram's `@` completion.
    ///
    /// Mentionable members are searched only in basic groups and ordinary
    /// supergroups. Private chats and broadcast channels can still offer the
    /// account's recently used guest bots; secret chats offer neither.
    pub async fn mention_candidates(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        query: &str,
    ) -> TdResult<Vec<MentionCandidate>> {
        let Some(chat) = self.store.chat(chat_id) else {
            return Ok(Vec::new());
        };
        let mut users = Vec::new();
        let mut seen = std::collections::HashSet::new();

        if !matches!(chat.kind, ChatKind::Secret { .. }) {
            let top = self
                .handle
                .send_raw(json!({
                    "@type": "getTopChats",
                    "category": {"@type": "topChatCategoryGuestBots"},
                    "limit": 10,
                }))
                .await;
            if let Ok(top) = top {
                if let Some(chat_ids) = top["chat_ids"].as_array() {
                    for id in chat_ids.iter().filter_map(Value::as_i64) {
                        let guest_chat = match self.store.chat(id) {
                            Some(chat) => chat,
                            None => match self.get_chat(id).await {
                                Ok(chat) => chat,
                                Err(_) => continue,
                            },
                        };
                        let user_id = match guest_chat.kind {
                            ChatKind::Private { user_id } => user_id,
                            _ => continue,
                        };
                        let Some(candidate) = self.mention_candidate(user_id).await else {
                            continue;
                        };
                        if candidate.is_bot
                            && candidate.matches_query(query)
                            && seen.insert(candidate.user_id)
                        {
                            users.push(candidate);
                        }
                    }
                }
            }
        }

        if matches!(
            chat.kind,
            ChatKind::BasicGroup | ChatKind::Supergroup { is_channel: false }
        ) {
            let response = self
                .handle
                .send_raw(json!({
                    "@type": "searchChatMembers",
                    "chat_id": chat_id,
                    "query": query,
                    "limit": 20,
                    "filter": {
                        "@type": "chatMembersFilterMention",
                        "topic_id": topic.map(MessageTopic::to_json),
                    },
                }))
                .await?;
            if let Some(members) = response["members"].as_array() {
                let my_id = self.store.my_id();
                for member in members {
                    let sender = &member["member_id"];
                    if sender["@type"] != "messageSenderUser" {
                        continue;
                    }
                    let user_id = sender["user_id"].as_i64().unwrap_or(0);
                    if user_id == 0 || user_id == my_id || !seen.insert(user_id) {
                        continue;
                    }
                    if let Some(candidate) = self.mention_candidate(user_id).await {
                        users.push(candidate);
                    }
                }
            }
        }
        Ok(users)
    }

    async fn mention_candidate(&self, user_id: UserId) -> Option<MentionCandidate> {
        let user = match self.store.user(user_id) {
            Some(user) => user,
            None => self
                .handle
                .send_raw(json!({"@type": "getUser", "user_id": user_id}))
                .await
                .ok()
                .map(|raw| User::parse(&raw))?,
        };
        Some(MentionCandidate::from(&user))
    }

    /// Flattens TDLib's per-bot command lists, resolving each bot's username
    /// so `/kick@moderator` can be typed for the right one.
    async fn group_bot_commands(&self, lists: &Value) -> TdResult<Vec<BotCommand>> {
        let Some(lists) = lists.as_array() else {
            return Ok(Vec::new());
        };
        let mut commands = Vec::new();
        for entry in lists {
            let bot_user_id = entry["bot_user_id"].as_i64().unwrap_or(0);
            if bot_user_id == 0 {
                continue;
            }
            // A bot without a resolvable username still gets its commands
            // listed; the completion simply omits the qualifier, which is
            // correct whenever it is the only bot offering that name.
            let username = self
                .handle
                .send_raw(json!({"@type": "getUser", "user_id": bot_user_id}))
                .await
                .ok()
                .and_then(|user| {
                    user["usernames"]["editable_username"]
                        .as_str()
                        .map(str::to_owned)
                })
                .unwrap_or_default();
            commands.extend(parse_bot_commands(&entry["commands"], &username));
        }
        Ok(commands)
    }

    /// Presses an inline-keyboard callback button and returns whatever the
    /// bot answers with. TDLib delivers the bot's reply as the response to
    /// this request, so the shell has something to announce even when the
    /// bot sends no message at all.
    pub async fn press_callback_button(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        data: &str,
    ) -> TdResult<CallbackAnswer> {
        let answer = self
            .handle
            .send_raw(json!({
                "@type": "getCallbackQueryAnswer",
                "chat_id": chat_id,
                "message_id": message_id,
                "payload": {"@type": "callbackQueryPayloadData", "data": data},
            }))
            .await?;
        Ok(CallbackAnswer {
            text: answer["text"].as_str().unwrap_or("").to_owned(),
            url: answer["url"].as_str().unwrap_or("").to_owned(),
        })
    }

    /// Loads the checkout behind an invoice message. TDLib requires the
    /// message identity rather than data from the buy button itself.
    pub async fn payment_form(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> TdResult<payment::PaymentForm> {
        let response = self
            .handle
            .send_raw(payment_form_request(chat_id, message_id))
            .await?;
        payment::PaymentForm::parse(&response).map_err(|error| TdError::Decode(error.to_string()))
    }

    /// Validates the buyer details and returns Telegram's temporary order id
    /// plus any delivery methods the bot offers.
    pub async fn validate_order_info(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        order_info: &payment::OrderInfo,
        allow_save: bool,
    ) -> TdResult<payment::ValidatedOrderInfo> {
        let response = self
            .handle
            .send_raw(validate_order_info_request(
                chat_id, message_id, order_info, allow_save,
            ))
            .await?;
        Ok(payment::ValidatedOrderInfo::parse(&response))
    }

    /// Sends the final reviewed form. A Stars form deliberately supplies no
    /// credentials; a card form supplies only the provider token, never the
    /// card number or security code.
    #[allow(clippy::too_many_arguments)]
    pub async fn send_payment_form(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        payment_form_id: i64,
        order_info_id: &str,
        shipping_option_id: &str,
        credentials: Option<&payment::PaymentCredentials>,
        tip_amount: i64,
    ) -> TdResult<payment::PaymentResult> {
        let response = self
            .handle
            .send_raw(send_payment_form_request(
                chat_id,
                message_id,
                payment_form_id,
                order_info_id,
                shipping_option_id,
                credentials,
                tip_amount,
            ))
            .await?;
        Ok(payment::PaymentResult::parse(&response))
    }

    pub async fn edit_text(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        text: &str,
    ) -> TdResult<()> {
        self.edit_formatted_text(chat_id, message_id, &FormattedText::plain(text))
            .await
    }

    pub async fn edit_formatted_text(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        text: &FormattedText,
    ) -> TdResult<()> {
        let formatted = parse_markdown(text);
        self.handle
            .send_raw(json!({
                "@type": "editMessageText",
                "chat_id": chat_id,
                "message_id": message_id,
                "input_message_content": {
                    "@type": "inputMessageText",
                    "text": formatted.to_json(),
                    "clear_draft": false,
                },
            }))
            .await
            .map(drop)
    }

    pub async fn delete_messages(
        &self,
        chat_id: ChatId,
        message_ids: Vec<MessageId>,
        revoke: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "deleteMessages",
                "chat_id": chat_id,
                "message_ids": message_ids,
                "revoke": revoke,
            }))
            .await
            .map(drop)
    }

    /// Failed-send recovery (`resendMessages`).
    pub async fn resend_message(&self, chat_id: ChatId, message_id: MessageId) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "resendMessages",
                "chat_id": chat_id,
                "message_ids": [message_id],
            }))
            .await
            .map(drop)
    }

    /// Forwards messages to another chat. TDLib preserves album grouping and
    /// re-orders by id itself, so the caller only sorts for determinism
    /// (`subsystem-message-operations.md`).
    pub async fn forward_messages(
        &self,
        to_chat_id: ChatId,
        from_chat_id: ChatId,
        mut message_ids: Vec<MessageId>,
        send_copy: bool,
        remove_caption: bool,
    ) -> TdResult<()> {
        message_ids.sort_unstable();
        self.handle
            .send_raw(json!({
                "@type": "forwardMessages",
                "chat_id": to_chat_id,
                "from_chat_id": from_chat_id,
                "message_ids": message_ids,
                "send_copy": send_copy,
                "remove_caption": remove_caption,
            }))
            .await
            .map(drop)
    }

    /// Public `t.me` link for a message, available only where
    /// `messageProperties.can_get_link` says so.
    pub async fn message_link(&self, chat_id: ChatId, message_id: MessageId) -> TdResult<String> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getMessageLink",
                "chat_id": chat_id,
                "message_id": message_id,
                "media_timestamp": 0,
                "for_album": false,
                "in_message_thread": false,
            }))
            .await?;
        Ok(v["link"].as_str().unwrap_or("").to_owned())
    }

    pub async fn pin_message(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        only_for_self: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "pinChatMessage",
                "chat_id": chat_id,
                "message_id": message_id,
                "disable_notification": false,
                "only_for_self": only_for_self,
            }))
            .await
            .map(drop)
    }

    pub async fn unpin_message(&self, chat_id: ChatId, message_id: MessageId) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "unpinChatMessage",
                "chat_id": chat_id,
                "message_id": message_id,
            }))
            .await
            .map(drop)
    }
}
