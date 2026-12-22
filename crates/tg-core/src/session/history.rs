//! History paging, message properties, reactions and read tracking.

use super::*;
use crate::permissions::discussion_opens;

impl Session {
    /// Resolves the discussion attached to a channel post. TDLib places a
    /// channel thread in the linked supergroup, so subscribe before the
    /// request and wait until the reducer has made that returned chat usable.
    async fn message_thread(
        &self,
        source_chat_id: ChatId,
        source_message_id: MessageId,
    ) -> TdResult<MessageThreadInfo> {
        let events = self.subscribe(EventFilter::ChatList);
        let response = self
            .handle
            .send_raw(json!({
                "@type": "getMessageThread",
                "chat_id": source_chat_id,
                "message_id": source_message_id,
            }))
            .await?;
        let info = MessageThreadInfo::parse(&response)
            .ok_or_else(|| TdError::Decode("getMessageThread returned no thread".into()))?;
        self.wait_for_chat(info.chat_id, events).await?;
        {
            let mut cache = self.messages.lock_unpoisoned();
            for message in &info.messages {
                cache.insert(message.clone());
            }
        }
        Ok(info)
    }

    /// The comments of a channel post, or `None` where opening them would
    /// show nothing the user can read and nowhere to write.
    ///
    /// Three questions, each asked only when the one before leaves it open.
    /// TDLib says whether the post has a thread it can show at all
    /// (`messageProperties.can_get_message_thread`). The thread names the
    /// discussion group, whose rules say whether the user can write there or
    /// join it. And where neither is possible, the thread is asked for a
    /// first page: comments that can be read are still worth opening
    /// (`permissions::discussion_opens`).
    pub async fn comments_to_open(
        &self,
        source_chat_id: ChatId,
        source_message_id: MessageId,
    ) -> TdResult<Option<MessageThreadInfo>> {
        let properties = self
            .get_message_properties(source_chat_id, source_message_id)
            .await?;
        if !properties.can_get_message_thread {
            return Ok(None);
        }
        let info = self
            .message_thread(source_chat_id, source_message_id)
            .await?;
        let rights = self.store.discussion_send_rights(info.chat_id);
        let join = self.store.discussion_join(info.chat_id);
        let opens = discussion_opens(rights, join, false)
            || discussion_opens(rights, join, self.thread_has_messages(&info).await?);
        Ok(opens.then_some(info))
    }

    /// Whether a message thread has anything in it to read. Asked the way
    /// opening it would ask, with the same loader: an empty first answer is
    /// not believed while the thread names a newest message, and the reply
    /// count is not trusted, since it can outlive the comments it counted.
    async fn thread_has_messages(&self, info: &MessageThreadInfo) -> TdResult<bool> {
        let topic = MessageTopic::Thread(info.message_thread_id);
        let newest = info
            .reply_info
            .as_ref()
            .map(|reply_info| reply_info.last_message_id)
            .filter(|id| *id != 0);
        let mut loader = HistoryLoader::new();
        let mut request = loader.begin_initial(0, newest);
        while let Some(asked) = request {
            let page = self
                .fetch_history(info.chat_id, Some(topic), &asked)
                .await?;
            if !page.is_empty() {
                return Ok(true);
            }
            request = loader.apply_initial(&asked, page);
        }
        Ok(false)
    }

    /// Executes one scoped `HistoryRequest` from the loader. Returns messages
    /// in TDLib order (newest first).
    pub async fn fetch_history(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        request: &HistoryRequest,
    ) -> TdResult<Vec<Message>> {
        let request = history_request(chat_id, topic, request);
        let response = self.handle.send_raw(request).await?;
        let messages = parse_messages(&response);
        {
            let mut cache = self.messages.lock_unpoisoned();
            for message in &messages {
                cache.insert(message.clone());
            }
        }
        Ok(messages)
    }

    pub async fn get_message(&self, chat_id: ChatId, message_id: MessageId) -> TdResult<Message> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getMessage",
                "chat_id": chat_id,
                "message_id": message_id,
            }))
            .await?;
        let message = message_answer(&v)?;
        self.messages.lock_unpoisoned().insert(message.clone());
        Ok(message)
    }

    pub async fn set_poll_answer(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        option_ids: &[i32],
    ) -> TdResult<()> {
        self.handle
            .send_raw(json!({
                "@type": "setPollAnswer",
                "chat_id": chat_id,
                "message_id": message_id,
                "option_ids": option_ids,
            }))
            .await
            .map(drop)
    }

    pub async fn get_message_properties(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> TdResult<MessageProperties> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getMessageProperties",
                "chat_id": chat_id,
                "message_id": message_id,
            }))
            .await?;
        Ok(MessageProperties::parse(&v))
    }

    /// Available reactions are message-specific and server-controlled, so
    /// they are asked of `getMessageAvailableReactions` instead of
    /// hardcoding Telegram's changing emoji set.
    pub async fn message_available_reactions(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
    ) -> TdResult<Vec<AvailableReaction>> {
        let v = self
            .handle
            .send_raw(json!({
                "@type": "getMessageAvailableReactions",
                "chat_id": chat_id,
                "message_id": message_id,
                "row_size": REACTION_ROW_SIZE,
            }))
            .await?;
        let mut reactions = parse_available_reactions(&v);

        // TDLib includes Premium-only entries so clients can advertise them.
        // Lingram has no promotional purchase surface, therefore this picker
        // shows only reactions the signed-in account can actually send.
        // When the account's own standing cannot be read, Premium-only
        // reactions stay out: offering one the account may not send ends in
        // a refusal, while leaving it out costs nothing that cannot be
        // retried. The log says why a Premium account saw a short list.
        if reactions.iter().any(|reaction| reaction.needs_premium) {
            let premium = match self.store.user(self.store.my_id()) {
                Some(me) => me.is_premium,
                None => match self.get_me().await {
                    Ok(me) => me.is_premium,
                    Err(error) => {
                        tracing::warn!(%error, "own Premium standing unknown; Premium reactions left out");
                        false
                    }
                },
            };
            if !premium {
                reactions.retain(|reaction| !reaction.needs_premium);
            }
        }

        let custom_ids: Vec<i64> = reactions
            .iter()
            .filter_map(|reaction| reaction.reaction_type.custom_emoji_id())
            .collect();
        if !custom_ids.is_empty() {
            // Without the stickers the reactions keep their generic fallback
            // label; logged, because those are reactions a reader cannot
            // tell apart.
            let labels = self
                .custom_emoji_labels(&custom_ids)
                .await
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, "custom reaction names could not be read");
                    std::collections::HashMap::new()
                });
            for reaction in &mut reactions {
                if let Some(id) = reaction.reaction_type.custom_emoji_id() {
                    if let Some(label) = labels.get(&id).filter(|label| !label.is_empty()) {
                        reaction.label.clone_from(label);
                    }
                }
            }
        }
        Ok(reactions)
    }

    /// Resolves custom reaction identifiers to the Unicode alternative text
    /// TDLib stores on their stickers.
    pub async fn custom_emoji_labels(
        &self,
        custom_emoji_ids: &[i64],
    ) -> TdResult<std::collections::HashMap<i64, String>> {
        if custom_emoji_ids.is_empty() {
            return Ok(std::collections::HashMap::new());
        }
        let response = self
            .handle
            .send_raw(json!({
                "@type": "getCustomEmojiStickers",
                "custom_emoji_ids": custom_emoji_ids,
            }))
            .await?;
        let labels = custom_emoji_labels_from(&response, custom_emoji_ids.len());
        // A reaction left without its name keeps the generic label, which a
        // reader cannot tell from the others; say so, as the caller does when
        // the whole request fails. Counts only: the names are remote text.
        let unnamed = custom_emoji_ids
            .iter()
            .filter(|id| labels.get(id).is_none_or(String::is_empty))
            .count();
        if unnamed > 0 {
            tracing::warn!(
                unnamed,
                requested = custom_emoji_ids.len(),
                "custom emoji came back without a usable name"
            );
        }
        Ok(labels)
    }

    pub async fn set_message_reaction(
        &self,
        chat_id: ChatId,
        message_id: MessageId,
        reaction_type: &ReactionType,
        remove: bool,
    ) -> TdResult<()> {
        self.handle
            .send_raw(message_reaction_request(
                chat_id,
                message_id,
                reaction_type,
                remove,
            ))
            .await
            .map(drop)
    }

    /// TDLib decides read state; the client only reports visibility.
    pub fn view_messages(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        message_ids: Vec<MessageId>,
    ) {
        if message_ids.is_empty() {
            return;
        }
        self.spawn_send(json!({
            "@type": "viewMessages",
            "chat_id": chat_id,
            "message_ids": message_ids,
            // A forum topic and a discussion thread are different sources,
            // and so is neither: getting this wrong does not fail, it marks
            // the wrong history read.
            "source": {"@type": MessageTopic::message_source(topic)},
            "force_read": false,
        }));
    }

    pub fn open_chat(&self, chat_id: ChatId) {
        self.spawn_send(json!({"@type": "openChat", "chat_id": chat_id}));
        // Whether the person accepts voice notes is on their full info, which
        // TDLib loads only when asked; loading it sends `updateUserFullInfo`,
        // and the reducer takes the recorder away if they refuse them.
        if let Some(ChatKind::Private { user_id }) = self.store.with_chat(chat_id, |chat| chat.kind)
        {
            if user_id != 0 {
                self.spawn_send(json!({"@type": "getUserFullInfo", "user_id": user_id}));
            }
        }
    }

    pub fn close_chat(&self, chat_id: ChatId) {
        self.spawn_send(json!({"@type": "closeChat", "chat_id": chat_id}));
    }
}

/// Reactions per row asked of `getMessageAvailableReactions`. TDLib keeps at
/// most two rows of top reactions (`ReactionManager.cpp`, `2 * row_size`) and
/// accepts 5–25; 8 is its own fallback. The picker here is a single arrow
/// list, so the width only decides how many top reactions lead it.
const REACTION_ROW_SIZE: i32 = 8;

/// `getMessage`'s answer as a message, or why it is not one.
///
/// [`Message::parse`] cannot fail — every missing field has a default — so
/// anything but a `message` would come back as a message with id 0 and be
/// cached and acted on as one. A made-up message is worse than an error.
fn message_answer(answer: &Value) -> TdResult<Message> {
    if answer["@type"].as_str() != Some("message") {
        return Err(TdError::Decode("getMessage returned no message".into()));
    }
    Ok(Message::parse(answer))
}

/// The names `getCustomEmojiStickers` gives, by custom emoji id. A sticker
/// without an id is not a custom emoji and is skipped; one without its
/// alternative text keeps the caller's generic label.
fn custom_emoji_labels_from(
    response: &Value,
    requested: usize,
) -> std::collections::HashMap<i64, String> {
    let mut labels = std::collections::HashMap::with_capacity(requested);
    for sticker in response["stickers"].as_array().into_iter().flatten() {
        let id = parse_int64(&sticker["full_type"]["custom_emoji_id"]);
        if id != 0 {
            // The uploader's text, spoken as the reaction's name.
            let emoji = sticker["emoji"].as_str().unwrap_or("");
            labels.insert(id, crate::text::sanitize_emoji(emoji));
        }
    }
    labels
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A discussion group as the store holds it, and what TDLib answers about
    /// the comments of one post in it.
    struct Comments {
        thread_available: bool,
        group_lets_members_write: bool,
        members_only: bool,
        reply_count: i64,
        history: Value,
    }

    impl Default for Comments {
        /// A public group nobody may write in, under a post with no comments.
        fn default() -> Self {
            Comments {
                thread_available: true,
                group_lets_members_write: false,
                members_only: false,
                reply_count: 0,
                history: json!({"@type": "messages", "messages": []}),
            }
        }
    }

    impl Comments {
        const GROUP: ChatId = -1009;

        /// Asks for the comments; the answer, and the requests it took.
        fn open(self) -> (TdResult<Option<MessageThreadInfo>>, Vec<String>) {
            let (store, writer) = StoreWriter::for_test();
            writer.upsert_chat(Chat::parse(&json!({
                "id": Self::GROUP,
                "title": "Discussion",
                "type": {"@type": "chatTypeSupergroup", "supergroup_id": 9, "is_channel": false},
                "permissions": {"can_send_basic_messages": self.group_lets_members_write},
            })));
            writer.upsert_supergroup(Supergroup::parse(&json!({
                "id": 9,
                "status": {"@type": "chatMemberStatusLeft"},
                "join_to_send_messages": self.members_only,
            })));
            let asked = Arc::new(Mutex::new(Vec::new()));
            let handle = TdHandle::scripted({
                let asked = Arc::clone(&asked);
                move |request| {
                    let kind = request["@type"].as_str().unwrap_or_default().to_owned();
                    asked.lock_unpoisoned().push(kind.clone());
                    match kind.as_str() {
                        "getMessageProperties" => json!({
                            "@type": "messageProperties",
                            "can_get_message_thread": self.thread_available,
                        }),
                        "getMessageThread" => json!({
                            "@type": "messageThreadInfo",
                            "chat_id": Self::GROUP,
                            "message_thread_id": 90,
                            "reply_info": {
                                "@type": "messageReplyInfo",
                                "reply_count": self.reply_count,
                                "last_message_id": if self.reply_count > 0 { 95 } else { 0 },
                            },
                            "messages": [],
                        }),
                        "getMessageThreadHistory" => self.history.clone(),
                        _ => json!({"@type": "error", "code": 400, "message": "unexpected"}),
                    }
                }
            });
            let session = Session::over(handle, store);
            let answer = runtime().block_on(session.comments_to_open(-1001, 5));
            let asked = asked.lock_unpoisoned().clone();
            (answer, asked)
        }
    }

    fn opened(comments: Comments) -> bool {
        comments.open().0.expect("an answer").is_some()
    }

    /// TDLib reports a thread for a post nobody has commented on, in a group
    /// that lets this user write nothing. Opened, it was an empty
    /// conversation with nothing in it to read and nowhere to write.
    #[test]
    fn comments_that_cannot_be_read_or_written_do_not_open() {
        assert!(!opened(Comments::default()));
        // The count can outlive the comments it counted.
        assert!(!opened(Comments {
            reply_count: 3,
            ..Comments::default()
        }));
        let (answer, asked) = Comments {
            thread_available: false,
            group_lets_members_write: true,
            ..Comments::default()
        }
        .open();
        assert!(answer.expect("an answer").is_none());
        assert_eq!(asked, ["getMessageProperties"]);
    }

    /// A history the server refuses is a failure to report, with nothing
    /// opened over it.
    #[test]
    fn comments_that_cannot_be_asked_for_are_a_failure() {
        let (answer, _) = Comments {
            reply_count: 3,
            history: json!({"@type": "error", "code": 400, "message": "Can't access the chat"}),
            ..Comments::default()
        }
        .open();
        assert!(answer.is_err());
    }

    #[test]
    fn comments_open_to_be_read_to_be_written_or_to_be_joined() {
        let comment = json!({"@type": "message", "id": 95, "chat_id": Comments::GROUP});
        assert!(opened(Comments {
            reply_count: 1,
            history: json!({"@type": "messages", "messages": [comment]}),
            ..Comments::default()
        }));
        assert!(opened(Comments {
            members_only: true,
            ..Comments::default()
        }));
        let (answer, asked) = Comments {
            group_lets_members_write: true,
            ..Comments::default()
        }
        .open();
        assert_eq!(
            answer.expect("an answer").map(|info| info.chat_id),
            Some(Comments::GROUP)
        );
        // Where the user can write, opening needs no look at the history.
        assert_eq!(asked, ["getMessageProperties", "getMessageThread"]);
    }

    #[test]
    fn only_a_message_is_taken_as_the_answer_to_get_message() {
        let message = message_answer(&json!({
            "@type": "message",
            "id": 1_048_576,
            "chat_id": 7,
        }))
        .expect("a message is a message");
        assert_eq!(message.id, 1_048_576);
        assert_eq!(message.chat_id, 7);

        // Anything else would have parsed as a message with id 0.
        for answer in [json!({"@type": "ok"}), json!({}), Value::Null] {
            assert!(matches!(message_answer(&answer), Err(TdError::Decode(_))));
        }
    }

    #[test]
    fn custom_emoji_names_are_read_by_their_own_id() {
        let response = json!({
            "@type": "stickers",
            "stickers": [
                {"emoji": "👍", "full_type": {"@type": "stickerFullTypeCustomEmoji", "custom_emoji_id": "5368324170671202286"}},
                {"emoji": "🙂", "full_type": {"@type": "stickerFullTypeRegular"}},
            ],
        });
        let labels = custom_emoji_labels_from(&response, 2);
        assert_eq!(labels.len(), 1);
        assert_eq!(labels[&5_368_324_170_671_202_286], "👍");
        assert!(custom_emoji_labels_from(&json!({}), 1).is_empty());
    }
}
