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
    ///
    /// Both the chat and its bot may be opened before their updates reach
    /// the store — a chat reached from a link is the common case — so each
    /// falls back to TDLib rather than reading a miss as "not a bot". A
    /// secret chat never has one: Telegram does not create secret chats with
    /// bots.
    pub async fn bot_commands(&self, chat_id: ChatId) -> TdResult<Vec<BotCommand>> {
        let chat = self.chat_or_fetch(chat_id).await?;
        match chat.kind {
            ChatKind::Secret { .. } => Ok(Vec::new()),
            ChatKind::Private { user_id } => {
                if self.fetch_user(user_id).await?.kind != UserKind::Bot {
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

        // A failed lookup leaves a suggestion out, never the whole list — but
        // it is logged, so a broken connection does not just look like nobody
        // to mention. The lookups run together: this answers a keystroke.
        if !matches!(chat.kind, ChatKind::Secret { .. }) {
            let top = self
                .handle
                .send_raw(json!({
                    "@type": "getTopChats",
                    "category": {"@type": "topChatCategoryGuestBots"},
                    "limit": 10,
                }))
                .await;
            match top {
                Ok(top) => {
                    let chat_ids: Vec<ChatId> = top["chat_ids"]
                        .as_array()
                        .map(|ids| ids.iter().filter_map(Value::as_i64).collect())
                        .unwrap_or_default();
                    let guest_chats =
                        join_all(chat_ids.into_iter().map(|id| self.chat_or_fetch(id))).await;
                    let mut bot_ids = Vec::new();
                    for guest_chat in guest_chats {
                        match guest_chat.map(|chat| chat.kind) {
                            Ok(ChatKind::Private { user_id }) => bot_ids.push(user_id),
                            Ok(_) => {}
                            Err(error) => {
                                tracing::warn!(%error, "a recent guest bot's chat could not be read");
                            }
                        }
                    }
                    for user in self.fetch_users(bot_ids, "guest bot").await {
                        let candidate = MentionCandidate::from(&user);
                        if candidate.is_bot
                            && candidate.can_be_mentioned()
                            && candidate.matches_query(query)
                            && seen.insert(candidate.user_id)
                        {
                            users.push(candidate);
                        }
                    }
                }
                Err(error) => tracing::warn!(%error, "recent guest bots could not be read"),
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
                let mut member_ids = Vec::new();
                for member in members {
                    let sender = &member["member_id"];
                    if sender["@type"] != "messageSenderUser" {
                        continue;
                    }
                    let user_id = sender["user_id"].as_i64().unwrap_or(0);
                    if user_id == 0 || user_id == my_id || !seen.insert(user_id) {
                        continue;
                    }
                    member_ids.push(user_id);
                }
                // Nobody without a name or a username to write the mention
                // with (a deleted account): a row accepting would refuse.
                users.extend(
                    self.fetch_users(member_ids, "mentionable member")
                        .await
                        .iter()
                        .map(MentionCandidate::from)
                        .filter(MentionCandidate::can_be_mentioned),
                );
            }
        }
        Ok(users)
    }

    /// Flattens TDLib's per-bot command lists, resolving each bot's username
    /// so `/kick@moderator` can be typed for the right one.
    ///
    /// The bots are looked up together, from the store first. The username is
    /// the bot's first active one, the name `primary_username` reads too, so
    /// a bot whose only name is a collectible one still gets its qualifier.
    async fn group_bot_commands(&self, lists: &Value) -> TdResult<Vec<BotCommand>> {
        let Some(lists) = lists.as_array() else {
            return Ok(Vec::new());
        };
        let entries: Vec<(UserId, &Value)> = lists
            .iter()
            .filter_map(|entry| {
                let bot_user_id = entry["bot_user_id"].as_i64().unwrap_or(0);
                (bot_user_id != 0).then_some((bot_user_id, &entry["commands"]))
            })
            .collect();
        let bots = join_all(entries.iter().map(|(id, _)| self.fetch_user(*id))).await;
        let mut commands = Vec::new();
        for ((_, list), bot) in entries.into_iter().zip(bots) {
            // A bot whose username cannot be resolved still gets its commands
            // listed, without the qualifier: correct whenever it is the only
            // bot offering that name, and logged because with several bots in
            // the group it may not be.
            let username = match bot {
                Ok(bot) => bot.first_username(),
                Err(error) => {
                    tracing::warn!(%error, "a bot's username could not be read; its commands are listed unqualified");
                    String::new()
                }
            };
            commands.extend(parse_bot_commands(list, &username));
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
    ///
    /// Returns how many were forwarded. TDLib answers a message it could not
    /// forward with `null` in its place rather than with an error, so the
    /// request succeeding says nothing about each message; the caller says
    /// what really happened.
    pub async fn forward_messages(
        &self,
        to_chat_id: ChatId,
        from_chat_id: ChatId,
        mut message_ids: Vec<MessageId>,
        send_copy: bool,
        remove_caption: bool,
    ) -> TdResult<usize> {
        message_ids.sort_unstable();
        let response = self
            .handle
            .send_raw(json!({
                "@type": "forwardMessages",
                "chat_id": to_chat_id,
                "from_chat_id": from_chat_id,
                "message_ids": message_ids,
                "send_copy": send_copy,
                "remove_caption": remove_caption,
            }))
            .await?;
        Ok(forwarded_count(&response))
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
        // Never an empty "link copied".
        required_text(&v, "link", "getMessageLink")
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

/// How many messages a `forwardMessages` answer holds: the ones TDLib could
/// not forward are `null`.
fn forwarded_count(response: &Value) -> usize {
    response["messages"].as_array().map_or(0, |messages| {
        messages.iter().filter(|m| m.is_object()).count()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_tdlib_could_not_forward_is_not_counted() {
        let answer = serde_json::json!({
            "@type": "messages",
            "total_count": 3,
            "messages": [{"@type": "message", "id": 1}, null, {"@type": "message", "id": 3}],
        });
        assert_eq!(forwarded_count(&answer), 2);
        assert_eq!(
            forwarded_count(&serde_json::json!({"@type": "messages"})),
            0
        );
    }
}
