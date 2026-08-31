//! Sending, editing, forwarding and deleting messages, and drafts.

use super::*;

impl Session {
    /// Parses markdown via TDLib `execute` (local, synchronous — the Unigram
    /// pattern), splits at `message_text_length_max`, and sends one
    /// `sendMessage` per part; the first part carries the reply header. No
    /// optimistic UI: TDLib emits the pending message via `updateNewMessage`.
    pub async fn send_text(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        text: &str,
    ) -> TdResult<()> {
        self.send_formatted_text(chat_id, topic, reply_to, &FormattedText::plain(text))
            .await
    }

    pub async fn send_formatted_text(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        text: &FormattedText,
    ) -> TdResult<()> {
        let formatted = parse_markdown(text);
        let limit = self.store.message_text_length_max();
        let parts = crate::composer::split_formatted_text(&formatted, limit);
        let mut first = true;
        for part in parts {
            let mut request = json!({
                "@type": "sendMessage",
                "chat_id": chat_id,
                "topic_id": topic.map(MessageTopic::to_json),
                "input_message_content": {
                    "@type": "inputMessageText",
                    "text": part.to_json(),
                    "clear_draft": first,
                },
            });
            if first {
                if let Some(id) = reply_to {
                    request["reply_to"] = json!({
                        "@type": "inputMessageReplyToMessage",
                        "message_id": id,
                    });
                }
            }
            self.handle.send_raw(request).await?;
            first = false;
        }
        Ok(())
    }

    /// Sends a recorded voice note from a local file. TDLib uploads from the
    /// path, so the file must outlive this call — the recorder keeps it in
    /// the cache directory rather than a temporary that could vanish first.
    pub async fn send_voice_note(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        path: &str,
        duration: i64,
        waveform: &[u8],
    ) -> TdResult<()> {
        self.handle
            .send_raw(voice_note_request(
                chat_id, topic, reply_to, path, duration, waveform,
            ))
            .await
            .map(drop)
    }

    /// Sends a local image as a Telegram photo (compressed, shown inline).
    ///
    /// Dimensions are left at 0: TDLib reads them from the file, and guessing
    /// them here would only be a way to get them wrong.
    pub async fn send_photo(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        path: &str,
        caption: &str,
    ) -> TdResult<()> {
        self.handle
            .send_raw(attachment_request(
                chat_id,
                topic,
                reply_to,
                json!({
                    "@type": "inputMessagePhoto",
                    "photo": {
                        "@type": "inputPhoto",
                        "photo": {"@type": "inputFileLocal", "path": path},
                        "added_sticker_file_ids": [],
                        "width": 0,
                        "height": 0,
                    },
                    "caption": parse_markdown(&FormattedText::plain(caption)).to_json(),
                    "show_caption_above_media": false,
                    "has_spoiler": false,
                }),
            ))
            .await
            .map(drop)
    }

    /// Sends a local file as a document — the uncompressed path, which is
    /// what "File" in the attach menu promises even for an image.
    pub async fn send_document(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        path: &str,
        caption: &str,
    ) -> TdResult<()> {
        self.handle
            .send_raw(attachment_request(
                chat_id,
                topic,
                reply_to,
                json!({
                    "@type": "inputMessageDocument",
                    "document": {
                        "@type": "inputDocument",
                        "document": {"@type": "inputFileLocal", "path": path},
                        "disable_content_type_detection": false,
                    },
                    "caption": parse_markdown(&FormattedText::plain(caption)).to_json(),
                }),
            ))
            .await
            .map(drop)
    }

    /// Sends a regular poll. The draft is normalized first, so the blank
    /// spare option the dialog always keeps never reaches TDLib.
    pub async fn send_poll(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        draft: &crate::poll::PollDraft,
    ) -> TdResult<()> {
        let draft = draft.normalized();
        let options: Vec<Value> = draft
            .options
            .iter()
            .map(|text| {
                json!({
                    "@type": "inputPollOption",
                    "text": FormattedText::plain(text.clone()).to_json(),
                })
            })
            .collect();
        self.handle
            .send_raw(attachment_request(
                chat_id,
                topic,
                reply_to,
                json!({
                    "@type": "inputMessagePoll",
                    "question": FormattedText::plain(draft.question).to_json(),
                    "options": options,
                    "is_anonymous": draft.anonymous,
                    "allows_multiple_answers": draft.multiple_answers,
                    // A regular poll whose answers the sender fixed: quizzes
                    // and user-added options are not offered by this client,
                    // so nothing here may claim they are.
                    "type": {"@type": "inputPollTypeRegular", "allow_adding_options": false},
                    "open_period": 0,
                    "close_date": 0,
                    "is_closed": false,
                }),
            ))
            .await
            .map(drop)
    }

    /// Drafts are entirely TDLib/server state (`subsystem-drafts.md`).
    pub fn set_draft(&self, chat_id: ChatId, topic: Option<MessageTopic>, draft: Option<Draft>) {
        let draft_json = match draft {
            Some(d) => d.to_json(),
            None => Value::Null,
        };
        self.spawn_send(json!({
            "@type": "setChatDraftMessage",
            "chat_id": chat_id,
            "topic_id": topic.map(MessageTopic::to_json),
            "draft_message": draft_json,
        }));
    }
}
