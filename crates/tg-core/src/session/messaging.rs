//! Sending, editing, forwarding and deleting messages, and drafts.

use super::*;

/// A composed message TDLib refused, and what of it is not in the chat.
///
/// An error in its own right, with TDLib's refusal as its source, so it
/// composes with `?` and a log line like any other. Its text is for logs:
/// what the user hears is built from the fields (`chat-view-send-failed-*`).
#[derive(Debug)]
pub struct SendFailure {
    pub error: TdError,
    /// Parts already in the chat when the refusal came; 0 when nothing went.
    pub sent_parts: usize,
    /// How many parts the message was split into.
    pub parts: usize,
    /// What did not go, as the message box should hold it again: markdown
    /// in the text, named mentions as entities.
    pub unsent: FormattedText,
}

impl std::fmt::Display for SendFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.sent_parts == 0 {
            f.write_str("TDLib refused the message; none of it was sent")
        } else {
            write!(
                f,
                "TDLib refused part {} of {}; the parts before it were sent",
                self.sent_parts + 1,
                self.parts
            )
        }
    }
}

impl std::error::Error for SendFailure {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.error)
    }
}

impl Session {
    /// Sends text this user did not write — a bot's reply-keyboard label, a
    /// bot command — exactly as it is. Markdown is the *composer's* input
    /// convention: parsing a bot's label would let the bot put a hidden
    /// hyperlink into a message sent under this user's name.
    pub async fn send_text(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        text: &str,
    ) -> TdResult<()> {
        self.send_text_parts(chat_id, topic, reply_to, &FormattedText::plain(text))
            .await
            .map_err(|failure| failure.error)
    }

    /// Sends what the user composed: parses markdown via TDLib `execute`
    /// (local, synchronous — the Unigram pattern), splits at
    /// `message_text_length_max`, and sends one `sendMessage` per part; the
    /// first part carries the reply header. No optimistic UI: TDLib emits the
    /// pending message via `updateNewMessage`.
    ///
    /// **A long message can be sent in part.** The parts go out one after
    /// another and the first refusal stops the rest, so when a later part
    /// fails the earlier ones are already in the chat. The failure says so:
    /// [`SendFailure::unsent`] is what did not go, and only that is worth
    /// putting back in the message box — resending the whole text would
    /// repeat what was delivered. When nothing went, it is `text` exactly as
    /// composed, markdown and all; otherwise it is the rest written back as
    /// markdown, so sending it again formats it as the first attempt would
    /// have — the message box keeps only named mentions as entities.
    pub async fn send_formatted_text(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        text: &FormattedText,
    ) -> Result<(), SendFailure> {
        self.send_text_parts(chat_id, topic, reply_to, &parse_markdown(text))
            .await
            .map_err(|failure| {
                let unsent = if failure.sent_parts == 0 {
                    text.clone()
                } else {
                    markdown_text(&failure.unsent)
                };
                SendFailure { unsent, ..failure }
            })
    }

    async fn send_text_parts(
        &self,
        chat_id: ChatId,
        topic: Option<MessageTopic>,
        reply_to: Option<MessageId>,
        formatted: &FormattedText,
    ) -> Result<(), SendFailure> {
        let limit = self.store.message_text_length_max();
        let parts = crate::composer::split_formatted_text(formatted, limit);
        let mut sent_units = 0;
        for (sent, part) in parts.iter().enumerate() {
            let request = text_message_request(chat_id, topic, reply_to, part, sent == 0);
            if let Err(error) = self.handle.send_raw(request).await {
                if sent > 0 {
                    tracing::warn!(
                        sent,
                        parts = parts.len(),
                        %error,
                        "a long message was sent only in part"
                    );
                }
                return Err(SendFailure {
                    error,
                    sent_parts: sent,
                    parts: parts.len(),
                    unsent: crate::composer::formatted_text_from(formatted, sent_units),
                });
            }
            sent_units += part.text.encode_utf16().count();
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
    ///
    /// `caption` is parsed as markdown, so it must be what the user typed —
    /// the attach dialog's caption box, which starts empty — never text from
    /// anywhere else, such as the file's name or a bot: markdown is the
    /// composer's convention (see [`Session::send_text`]). Its length is the
    /// caller's to check against `message_caption_length_max` before this is
    /// called, as that dialog does while the caption is typed.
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
    /// what "File" in the attach menu promises even for an image. `caption`
    /// is the user's own, as for [`Session::send_photo`].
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
            .into_iter()
            .map(|text| {
                json!({
                    "@type": "inputPollOption",
                    "text": FormattedText::plain(text).to_json(),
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
    ///
    /// Fire-and-forget, and still in order: [`Session::spawn_send`] hands
    /// each request to TDLib before returning, so a cleared draft can never
    /// arrive ahead of the draft it replaces.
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error as _;

    #[test]
    fn a_send_failure_is_an_error_whose_source_is_the_refusal() {
        let refusal = TdError::Api {
            code: 400,
            message: "MESSAGE_TOO_LONG".to_owned(),
        };
        let failure = |sent_parts| SendFailure {
            error: refusal.clone(),
            sent_parts,
            parts: 3,
            unsent: FormattedText::plain("rest"),
        };
        let partial = failure(2);
        assert_eq!(
            partial.source().map(ToString::to_string),
            Some(refusal.to_string())
        );
        assert!(partial.to_string().contains("part 3 of 3"));
        assert!(failure(0).to_string().contains("none of it was sent"));
    }
}
