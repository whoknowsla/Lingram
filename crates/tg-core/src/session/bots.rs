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
    /// Every chat but a secret one offers the account's recently used guest
    /// bots; basic groups and ordinary supergroups add the members who can be
    /// mentioned. A secret chat offers neither.
    ///
    /// The chat may be opened before its update reaches the store, as for
    /// [`Session::bot_commands`], so a miss falls back to TDLib: read as "no
    /// chat", it was announced as nobody to mention.
    ///
    /// The two lookups run together: this answers a keystroke. They fail
    /// differently, on purpose. The guest bots are an extra: a failed lookup
    /// leaves them out, and is logged so a broken connection does not just
    /// look like no bots. The member search is the answer in a group: its
    /// failure is this request's, so the user hears that the lookup failed
    /// rather than a list without the group's members in it.
    pub async fn mention_candidates(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        query: &str,
    ) -> TdResult<Vec<MentionCandidate>> {
        let chat = self.chat_or_fetch(chat_id).await?;
        let offers_guest_bots = !matches!(chat.kind, ChatKind::Secret { .. });
        let searches_members = matches!(
            chat.kind,
            ChatKind::BasicGroup | ChatKind::Supergroup { is_channel: false }
        );

        let guest_bots = async {
            if offers_guest_bots {
                self.recent_guest_bots(query).await
            } else {
                Vec::new()
            }
        };
        let members = async {
            if searches_members {
                self.mentionable_members(chat_id, topic, query).await
            } else {
                Ok(Vec::new())
            }
        };
        let (guest_bots, members) = tokio::join!(guest_bots, members);
        // Guest bots first, as before; a bot that is also a member is listed
        // once, in that first place.
        let mut seen = std::collections::HashSet::new();
        Ok(guest_bots
            .into_iter()
            .chain(members?)
            .filter(|candidate| seen.insert(candidate.user_id))
            .collect())
    }

    /// The recently used guest bots matching `query`, for `@` completion. A
    /// failed lookup is logged and leaves them out: they are an extra.
    async fn recent_guest_bots(&self, query: &str) -> Vec<MentionCandidate> {
        let top = self
            .handle
            .send_raw(json!({
                "@type": "getTopChats",
                "category": {"@type": "topChatCategoryGuestBots"},
                "limit": 10,
            }))
            .await;
        let top = match top {
            Ok(top) => top,
            Err(error) => {
                tracing::warn!(%error, "recent guest bots could not be read");
                return Vec::new();
            }
        };
        let chat_ids: Vec<ChatId> = top["chat_ids"]
            .as_array()
            .map(|ids| ids.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        let guest_chats = join_all(chat_ids.into_iter().map(|id| self.chat_or_fetch(id))).await;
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
        self.fetch_users(bot_ids, "guest bot")
            .await
            .iter()
            .map(MentionCandidate::from)
            .filter(|candidate| {
                candidate.is_bot && candidate.can_be_mentioned() && candidate.matches_query(query)
            })
            .collect()
    }

    /// The members of a group who can be mentioned and match `query`, never
    /// this account itself.
    async fn mentionable_members(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        query: &str,
    ) -> TdResult<Vec<MentionCandidate>> {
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
        let Some(members) = response["members"].as_array() else {
            return Ok(Vec::new());
        };
        let my_id = self.store.my_id();
        let mut listed = std::collections::HashSet::new();
        let mut member_ids = Vec::new();
        for member in members {
            let sender = &member["member_id"];
            if sender["@type"] != "messageSenderUser" {
                continue;
            }
            let user_id = sender["user_id"].as_i64().unwrap_or(0);
            if user_id == 0 || user_id == my_id || !listed.insert(user_id) {
                continue;
            }
            member_ids.push(user_id);
        }
        // Nobody without a name or a username to write the mention with (a
        // deleted account): a row accepting would refuse.
        Ok(self
            .fetch_users(member_ids, "mentionable member")
            .await
            .iter()
            .map(MentionCandidate::from)
            .filter(MentionCandidate::can_be_mentioned)
            .collect())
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
        invoice: &payment::InputInvoice,
        theme: Option<Value>,
    ) -> TdResult<payment::PaymentForm> {
        let response = self
            .handle
            .send_raw(payment_form_request(invoice, theme))
            .await?;
        payment::PaymentForm::parse(&response).map_err(|error| TdError::Decode(error.to_string()))
    }

    /// Validates the buyer details and returns Telegram's temporary order id
    /// plus any delivery methods the bot offers.
    pub async fn validate_order_info(
        &self,
        invoice: &payment::InputInvoice,
        order_info: &payment::OrderInfo,
        allow_save: bool,
    ) -> TdResult<payment::ValidatedOrderInfo> {
        let response = self
            .handle
            .send_raw(validate_order_info_request(invoice, order_info, allow_save))
            .await?;
        // Read leniently, an answer of any other kind would come out as an
        // order with no id and no delivery methods: a seller's answer this
        // one never was.
        if response["@type"] != "validatedOrderInfo" {
            return Err(TdError::Decode(
                "validateOrderInfo returned no validated order".into(),
            ));
        }
        Ok(payment::ValidatedOrderInfo::parse(&response))
    }

    /// Sends the final reviewed form. A Stars form deliberately supplies no
    /// credentials; a card form supplies only the provider token, never the
    /// card number or security code.
    pub async fn send_payment_form(
        &self,
        invoice: &payment::InputInvoice,
        submission: &PaymentSubmission<'_>,
    ) -> TdResult<payment::PaymentResult> {
        let response = self
            .handle
            .send_raw(send_payment_form_request(invoice, submission))
            .await?;
        // Read leniently, an answer of any other kind would come out as
        // "not completed, nothing to verify" — a decline the server never
        // gave. Unreadable, it is reported as unreadable.
        if response["@type"] != "paymentResult" {
            return Err(TdError::Decode(
                "sendPaymentForm returned no payment result".into(),
            ));
        }
        Ok(payment::PaymentResult::parse(&response))
    }

    /// What an edit of a message with `text` starts from: what the message
    /// box is loaded with, and how the box becomes the edit ([`EditText`]).
    pub fn edit_text(&self, text: &FormattedText) -> EditText {
        edit_text(text)
    }

    /// The message's new text for what the box holds at the end of an edit,
    /// Markdown resolved; `None` when the box holds what it was loaded with,
    /// which is no edit to send.
    pub fn edited_text(&self, edit: &EditText, in_box: &FormattedText) -> Option<FormattedText> {
        edit.edited(in_box, parse_markdown)
    }

    /// Replaces a message's text with `text` exactly: Markdown is resolved
    /// before this, by [`Session::edited_text`], so the parts of a message an
    /// edit did not touch are never read as Markdown a second time.
    pub async fn edit_formatted_text(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        text: &FormattedText,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "editMessageText",
                "chat_id": chat_id,
                "message_id": message_id,
                "input_message_content": {
                    "@type": "inputMessageText",
                    "text": text.to_json(),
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
    /// `topic` is the thread or forum topic the messages go to in the target
    /// chat; `None` for the chat itself.
    pub async fn forward_messages(
        &self,
        to_chat_id: ChatId,
        topic: Option<MessageTopic>,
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
                "topic_id": topic.map(MessageTopic::to_json),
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
        notify: bool,
        only_for_self: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "pinChatMessage",
                "chat_id": chat_id,
                "message_id": message_id,
                "disable_notification": !notify,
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
