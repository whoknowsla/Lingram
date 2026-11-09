//! Reporting a chat or its messages to Telegram's moderators.
//!
//! TDLib's `reportChat` is not one request but a *walk*: the first call
//! carries no option and the server answers with what it still needs — a
//! choice from a list it supplies, a written comment, or a selection of
//! messages — and the same request is repeated with that answer until it
//! comes back `reportChatResultOk`. Nothing about the tree is known to this
//! client: the categories, their wording and their depth are the server's,
//! which is why none of them are hardcoded here (the same rule the message
//! menu follows for `messageProperties`).
//!
//! Unigram walks it in `ReportChatPopup.xaml.cs`, and three of its decisions
//! are ported rather than invented:
//!
//! - **The entry point is `chat.can_be_reported`**, and a message entry point
//!   additionally needs `messageProperties.can_report_chat`. TDLib names both
//!   flags from the request itself; a menu entry that leads to a refusal is
//!   a tab stop that teaches the user something untrue.
//! - **Back is history, not a new request.** Every answered step is kept, so
//!   stepping back re-shows a page the server already sent instead of asking
//!   for it again — a second request would be a second report attempt.
//! - **`reportChatResultMessagesRequired` leaves the dialog.** It is the one
//!   answer that cannot be satisfied inside it: the user has to pick messages
//!   in the conversation, so the surface enters selection mode and comes back
//!   through [`ReportFlow::with_messages`] carrying what was chosen.
//!
//! The comment is capped at [`MAX_REPORT_TEXT`] because TDLib documents
//! `reportChat.text` as "0-1024 characters" and would otherwise reject the
//! whole walk at its last step.

use crate::types::{MessageId, MessageProperties};
use tg_i18n::t;

/// TDLib's documented limit for `reportChat.text`, in characters.
pub const MAX_REPORT_TEXT: usize = 1024;

/// One option the server offers on a choice page (`reportOption`).
///
/// The id is opaque bytes chosen by the server; this client never interprets
/// it, only hands it back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportOption {
    pub id: Vec<u8>,
    pub text: String,
}

impl ReportOption {
    /// `None` when the id is missing, malformed or empty: an empty id is what
    /// the *first* request carries, so choosing such an option would restart
    /// the walk instead of continuing it.
    pub fn parse(v: &serde_json::Value) -> Option<ReportOption> {
        Some(ReportOption {
            id: required_id(&v["id"])?,
            text: v["text"].as_str().unwrap_or("").to_owned(),
        })
    }
}

/// A server-chosen option id that must be present: base64 that decodes to at
/// least one byte.
fn required_id(v: &serde_json::Value) -> Option<Vec<u8>> {
    v.as_str()
        .and_then(crate::waveform::decode_base64)
        .filter(|id| !id.is_empty())
}

/// TDLib's `ReportChatResult`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportChatResult {
    Ok,
    OptionRequired {
        title: String,
        options: Vec<ReportOption>,
    },
    TextRequired {
        option_id: Vec<u8>,
        is_optional: bool,
    },
    MessagesRequired,
}

impl ReportChatResult {
    /// Returns `None` for a shape this client does not know, which the
    /// session layer turns into an error rather than a silent success — a
    /// report that quietly did nothing is the worst outcome here. A known
    /// shape whose required option id is missing or empty is just as unknown:
    /// sent back, it would look like a first request and send a report the
    /// user never chose. So is a choice page with nothing to choose: shown,
    /// it is a page the user cannot answer and the walk cannot leave.
    pub fn parse(v: &serde_json::Value) -> Option<ReportChatResult> {
        match v["@type"].as_str()? {
            "reportChatResultOk" => Some(ReportChatResult::Ok),
            "reportChatResultOptionRequired" => {
                let options = v["options"]
                    .as_array()?
                    .iter()
                    .map(ReportOption::parse)
                    .collect::<Option<Vec<_>>>()?;
                if options.is_empty() {
                    return None;
                }
                Some(ReportChatResult::OptionRequired {
                    title: v["title"].as_str().unwrap_or("").to_owned(),
                    options,
                })
            }
            "reportChatResultTextRequired" => Some(ReportChatResult::TextRequired {
                option_id: required_id(&v["option_id"])?,
                is_optional: v["is_optional"].as_bool().unwrap_or(false),
            }),
            "reportChatResultMessagesRequired" => Some(ReportChatResult::MessagesRequired),
            _ => None,
        }
    }
}

/// One `reportChat` request, exactly as TDLib takes it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReportRequest {
    /// Empty on the first request, as the schema requires.
    pub option_id: Vec<u8>,
    pub message_ids: Vec<MessageId>,
    pub text: String,
}

/// What the surface must put on screen after an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportPrompt {
    /// A list of options under the server's own subtitle.
    ChooseOption {
        subtitle: String,
        options: Vec<ReportOption>,
    },
    /// The comment page. `is_optional` decides whether Send starts enabled.
    EnterText {
        option_id: Vec<u8>,
        is_optional: bool,
    },
    /// The user must choose which messages to report; the dialog closes and
    /// the conversation enters selection mode.
    ChooseMessages,
    /// The report reached the moderators.
    Sent,
}

/// Whether this chat may be reported from a chat row or a profile.
///
/// Saved Messages is excluded here rather than left to the server: TDLib
/// clears `can_be_reported` on it, but a chat with oneself offering to report
/// oneself would be a nonsense entry even for the instant before the answer
/// came back.
pub fn can_report_chat(can_be_reported: bool, is_saved_messages: bool) -> bool {
    can_be_reported && !is_saved_messages
}

/// Whether this message may be named in a report. Both halves are required:
/// TDLib gates the request on the chat, and gates the `message_ids` on the
/// message.
pub fn can_report_message(chat_can_be_reported: bool, properties: &MessageProperties) -> bool {
    chat_can_be_reported && properties.can_report_chat
}

/// Whether a whole selection can be reported together.
///
/// Unigram requires every selected message to qualify
/// (`CanReportSelectedMessages`), and so does this: a bulk entry that
/// silently dropped the messages it could not carry would report something
/// other than what the user chose.
pub fn can_report_selection(chat_can_be_reported: bool, properties: &[MessageProperties]) -> bool {
    chat_can_be_reported
        && !properties.is_empty()
        && properties.iter().all(|props| props.can_report_chat)
}

/// Trims a comment to what TDLib will accept, counting characters rather than
/// bytes — the schema's limit is in characters, and a comment in a non-Latin
/// script would otherwise be cut a quarter of the way through.
///
/// A backstop for the request, not a way to fit a comment in: a cut can
/// fall inside a letter written with combining marks or an emoji sequence,
/// and leave half of it behind. A surface refuses a longer comment before it
/// gets here, as the report dialog does, so nothing the user wrote is ever
/// sent cut short.
pub fn clamp_report_text(text: &str) -> String {
    text.chars().take(MAX_REPORT_TEXT).collect()
}

/// One answered step of the walk.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    request: ReportRequest,
    heading: String,
    prompt: ReportPrompt,
}

/// The `reportChat` walk: what to send next, what the last answer means, and
/// how to step back through the pages the server has already sent.
#[derive(Debug, Clone)]
pub struct ReportFlow {
    pending: ReportRequest,
    pending_heading: String,
    current: Option<Step>,
    history: Vec<Step>,
    /// What the user has written in the comment box, whichever page is on
    /// screen. Unigram keeps one text box for the whole popup and only hides
    /// it between comment pages, so a comment survives Back and a return to
    /// the same page; this is that box's text, carried with the walk so it
    /// also survives the trip through selection mode.
    comment_draft: String,
}

impl ReportFlow {
    /// Starts a report of a whole chat (`message_ids` empty) or of specific
    /// messages. The first request carries no option and no text, which is
    /// what the schema asks for.
    pub fn new(message_ids: Vec<MessageId>) -> ReportFlow {
        ReportFlow {
            pending: ReportRequest {
                option_id: Vec::new(),
                message_ids,
                text: String::new(),
            },
            pending_heading: t!("core-report-heading"),
            current: None,
            history: Vec::new(),
            comment_draft: String::new(),
        }
    }

    /// The request the surface should send now.
    pub fn request(&self) -> &ReportRequest {
        &self.pending
    }

    /// The heading of the page on screen: the text of the option that reached
    /// it, or "Report" before anything has been chosen. Unigram titles its
    /// popup the same way.
    pub fn heading(&self) -> &str {
        match &self.current {
            Some(step) => &step.heading,
            None => &self.pending_heading,
        }
    }

    /// What is on screen, or `None` before the first answer.
    pub fn prompt(&self) -> Option<&ReportPrompt> {
        self.current.as_ref().map(|step| &step.prompt)
    }

    /// Records the server's answer to [`ReportFlow::request`] and returns the
    /// page to show.
    ///
    /// Once the report has been sent the walk is over, and a late or repeated
    /// answer changes nothing: taken in, it would put the finished step back
    /// into the history, make Back possible again, and let the surface send
    /// a second report.
    pub fn accept(&mut self, result: ReportChatResult) -> ReportPrompt {
        if self.is_sent() {
            return ReportPrompt::Sent;
        }
        let prompt = match result {
            ReportChatResult::Ok => ReportPrompt::Sent,
            ReportChatResult::OptionRequired { title, options } => ReportPrompt::ChooseOption {
                subtitle: title,
                options,
            },
            ReportChatResult::TextRequired {
                option_id,
                is_optional,
            } => ReportPrompt::EnterText {
                option_id,
                is_optional,
            },
            ReportChatResult::MessagesRequired => ReportPrompt::ChooseMessages,
        };
        // Sent is final: nothing before it can be gone back to, because
        // re-sending any earlier request would be a second report.
        let previous = self.current.take();
        if prompt == ReportPrompt::Sent {
            self.history.clear();
        } else if let Some(step) = previous {
            self.history.push(step);
        }
        self.current = Some(Step {
            request: self.pending.clone(),
            heading: std::mem::take(&mut self.pending_heading),
            prompt: prompt.clone(),
        });
        self.pending_heading = self.heading().to_owned();
        prompt
    }

    /// Whether the report has been sent, after which the flow does nothing.
    pub fn is_sent(&self) -> bool {
        self.prompt() == Some(&ReportPrompt::Sent)
    }

    /// The user picked an option. The message ids and any comment already
    /// entered travel with it, as they do in Unigram's `Continue`.
    ///
    /// Returns `false`, changing nothing, unless the page on screen is a
    /// choice page offering this very option — which also covers a report
    /// already sent. A stray choice would otherwise rewrite the next request
    /// with an option the server never offered on the page it last sent.
    pub fn choose(&mut self, option: &ReportOption) -> bool {
        let Some(ReportPrompt::ChooseOption { options, .. }) = self.prompt() else {
            return false;
        };
        if !options.contains(option) {
            return false;
        }
        let base = self.base_request();
        self.pending = ReportRequest {
            option_id: option.id.clone(),
            ..base
        };
        self.pending_heading = option.text.clone();
        true
    }

    /// The user submitted the comment. The option id comes from the answer
    /// that asked for the text, never from the option that led to it — the
    /// schema calls it "option identifier for the next reportChat request".
    ///
    /// Returns `false` when the page on screen is not the comment page, so a
    /// stray Send cannot send a differently-shaped request.
    pub fn comment(&mut self, text: &str) -> bool {
        let Some(ReportPrompt::EnterText { option_id, .. }) = self.prompt() else {
            return false;
        };
        let option_id = option_id.clone();
        let base = self.base_request();
        self.pending = ReportRequest {
            option_id,
            text: clamp_report_text(text),
            ..base
        };
        self.pending_heading = self.heading().to_owned();
        self.set_comment_draft(text);
        true
    }

    /// What the comment box should hold when a comment page is shown: what
    /// the user last wrote in it, on this page or an earlier visit to one.
    /// A page re-shown by Back, or reached again from the same option, must
    /// not come back empty — the words would be lost, and an optional
    /// comment page would offer to send nothing in their place.
    pub fn comment_draft(&self) -> &str {
        &self.comment_draft
    }

    /// Keeps what is in the comment box now, as the user types it.
    pub fn set_comment_draft(&mut self, text: &str) {
        if self.comment_draft != text {
            text.clone_into(&mut self.comment_draft);
        }
    }

    /// The user chose the messages the server asked for. The walk resumes
    /// from the same option and comment, which is why this is not a fresh
    /// flow.
    ///
    /// Returns `false`, changing nothing, unless the page on screen is the
    /// one that asked for messages: a stray call would otherwise rewrite the
    /// next request from whatever page happened to be current.
    pub fn with_messages(&mut self, message_ids: Vec<MessageId>) -> bool {
        if self.prompt() != Some(&ReportPrompt::ChooseMessages) {
            return false;
        }
        let base = self.base_request();
        self.pending = ReportRequest {
            message_ids,
            ..base
        };
        self.pending_heading = self.heading().to_owned();
        true
    }

    pub fn can_go_back(&self) -> bool {
        !self.history.is_empty()
    }

    /// Steps back to the previous page. The page is re-shown from history —
    /// no request is sent, because sending one again would be a second
    /// attempt at the same report.
    pub fn back(&mut self) -> Option<&ReportPrompt> {
        let previous = self.history.pop()?;
        self.pending = previous.request.clone();
        self.pending_heading = previous.heading.clone();
        self.current = Some(previous);
        self.prompt()
    }

    /// The request the next step builds on: the one that produced the page on
    /// screen, or the initial one before any answer.
    fn base_request(&self) -> ReportRequest {
        match &self.current {
            Some(step) => step.request.clone(),
            None => self.pending.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn properties(can_report: bool) -> MessageProperties {
        MessageProperties {
            can_report_chat: can_report,
            ..MessageProperties::default()
        }
    }

    #[test]
    fn a_chat_is_reportable_only_when_tdlib_says_so() {
        assert!(can_report_chat(true, false));
        assert!(!can_report_chat(false, false));
        // Saved Messages is oneself, whatever the flag says.
        assert!(!can_report_chat(true, true));
    }

    #[test]
    fn a_message_needs_both_flags() {
        assert!(can_report_message(true, &properties(true)));
        assert!(!can_report_message(false, &properties(true)));
        assert!(!can_report_message(true, &properties(false)));
    }

    #[test]
    fn a_selection_is_reportable_only_when_every_message_is() {
        assert!(can_report_selection(
            true,
            &[properties(true), properties(true)]
        ));
        assert!(!can_report_selection(
            true,
            &[properties(true), properties(false)]
        ));
        // An empty selection has nothing to report.
        assert!(!can_report_selection(true, &[]));
    }

    #[test]
    fn the_comment_is_clamped_by_characters_not_bytes() {
        let long: String = "é".repeat(MAX_REPORT_TEXT + 10);
        assert_eq!(clamp_report_text(&long).chars().count(), MAX_REPORT_TEXT);
        assert_eq!(clamp_report_text("hello"), "hello");
    }

    #[test]
    fn the_first_request_carries_no_option_and_no_text() {
        let flow = ReportFlow::new(vec![42]);
        assert_eq!(
            flow.request(),
            &ReportRequest {
                option_id: Vec::new(),
                message_ids: vec![42],
                text: String::new(),
            }
        );
        assert_eq!(flow.heading(), "Report");
        assert_eq!(flow.prompt(), None);
    }

    #[test]
    fn choosing_an_option_titles_the_next_page_with_it() {
        let mut flow = ReportFlow::new(Vec::new());
        flow.accept(ReportChatResult::OptionRequired {
            title: "What is wrong?".to_owned(),
            options: vec![ReportOption {
                id: vec![1],
                text: "Spam".to_owned(),
            }],
        });
        assert_eq!(flow.heading(), "Report");
        let ReportPrompt::ChooseOption { subtitle, options } = flow.prompt().unwrap().clone()
        else {
            panic!("expected an option page");
        };
        assert_eq!(subtitle, "What is wrong?");

        flow.choose(&options[0]);
        assert_eq!(flow.request().option_id, vec![1]);
        // The heading follows the *answer*, not the press: until the server
        // replies the page on screen is still the one the user chose from.
        assert_eq!(flow.heading(), "Report");
        flow.accept(ReportChatResult::TextRequired {
            option_id: vec![1],
            is_optional: true,
        });
        assert_eq!(flow.heading(), "Spam");
    }

    #[test]
    fn the_comment_uses_the_option_id_the_answer_supplied() {
        let mut flow = ReportFlow::new(vec![9]);
        flow.accept(ReportChatResult::OptionRequired {
            title: String::new(),
            options: vec![ReportOption {
                id: vec![1],
                text: "Spam".to_owned(),
            }],
        });
        let ReportPrompt::ChooseOption { options, .. } = flow.prompt().unwrap().clone() else {
            panic!("expected an option page");
        };
        flow.choose(&options[0]);
        flow.accept(ReportChatResult::TextRequired {
            // Deliberately different from the option that led here.
            option_id: vec![2],
            is_optional: false,
        });
        assert!(flow.comment("they keep messaging me"));
        assert_eq!(
            flow.request(),
            &ReportRequest {
                option_id: vec![2],
                message_ids: vec![9],
                text: "they keep messaging me".to_owned(),
            }
        );
        assert_eq!(flow.heading(), "Spam");
    }

    #[test]
    fn a_comment_off_the_comment_page_is_refused() {
        let mut flow = ReportFlow::new(Vec::new());
        flow.accept(ReportChatResult::OptionRequired {
            title: String::new(),
            options: Vec::new(),
        });
        assert!(!flow.comment("anything"));
    }

    #[test]
    fn chosen_messages_keep_the_option_and_comment() {
        let mut flow = ReportFlow::new(Vec::new());
        flow.accept(ReportChatResult::OptionRequired {
            title: String::new(),
            options: vec![ReportOption {
                id: vec![7],
                text: "Spam".to_owned(),
            }],
        });
        let ReportPrompt::ChooseOption { options, .. } = flow.prompt().unwrap().clone() else {
            panic!("expected an option page");
        };
        flow.choose(&options[0]);
        flow.accept(ReportChatResult::MessagesRequired);
        assert!(flow.with_messages(vec![3, 4]));
        assert_eq!(
            flow.request(),
            &ReportRequest {
                option_id: vec![7],
                message_ids: vec![3, 4],
                text: String::new(),
            }
        );
    }

    #[test]
    fn back_restores_the_previous_page_without_a_new_request() {
        let mut flow = ReportFlow::new(Vec::new());
        assert!(!flow.can_go_back());
        flow.accept(ReportChatResult::OptionRequired {
            title: "First".to_owned(),
            options: vec![ReportOption {
                id: vec![1],
                text: "Spam".to_owned(),
            }],
        });
        assert!(!flow.can_go_back());
        let ReportPrompt::ChooseOption { options, .. } = flow.prompt().unwrap().clone() else {
            panic!("expected an option page");
        };
        flow.choose(&options[0]);
        flow.accept(ReportChatResult::TextRequired {
            option_id: vec![2],
            is_optional: true,
        });
        assert!(flow.can_go_back());

        let restored = flow.back().cloned().unwrap();
        assert!(matches!(
            restored,
            ReportPrompt::ChooseOption { ref subtitle, .. } if subtitle == "First"
        ));
        assert_eq!(flow.heading(), "Report");
        // The pending request is the one that produced that page again, so a
        // second option can be chosen from it.
        assert!(flow.request().option_id.is_empty());
        assert!(!flow.can_go_back());
    }

    /// A comment page shown again — by Back, or reached again through the
    /// same option — holds what the user wrote there, sent or not.
    #[test]
    fn a_comment_page_shown_again_keeps_what_was_written() {
        let spam = ReportOption {
            id: vec![1],
            text: "Spam".to_owned(),
        };
        let mut flow = ReportFlow::new(Vec::new());
        assert_eq!(flow.comment_draft(), "");
        flow.accept(ReportChatResult::OptionRequired {
            title: String::new(),
            options: vec![spam.clone()],
        });
        flow.choose(&spam);
        flow.accept(ReportChatResult::TextRequired {
            option_id: vec![2],
            is_optional: true,
        });

        // Typed, then Back to the options and the same option again.
        flow.set_comment_draft("they keep messaging me");
        assert!(matches!(
            flow.back(),
            Some(ReportPrompt::ChooseOption { .. })
        ));
        flow.choose(&spam);
        flow.accept(ReportChatResult::TextRequired {
            option_id: vec![2],
            is_optional: true,
        });
        assert_eq!(flow.comment_draft(), "they keep messaging me");

        // Sent, answered with a further page, then Back to the comment.
        assert!(flow.comment("they keep messaging me, daily"));
        flow.accept(ReportChatResult::OptionRequired {
            title: "More".to_owned(),
            options: vec![spam.clone()],
        });
        assert!(matches!(flow.back(), Some(ReportPrompt::EnterText { .. })));
        assert_eq!(flow.comment_draft(), "they keep messaging me, daily");
    }

    #[test]
    fn results_parse_from_the_tdlib_shapes() {
        assert_eq!(
            ReportChatResult::parse(&json!({"@type": "reportChatResultOk"})),
            Some(ReportChatResult::Ok)
        );
        assert_eq!(
            ReportChatResult::parse(&json!({
                "@type": "reportChatResultOptionRequired",
                "title": "Report",
                "options": [{"id": "AQ==", "text": "Spam"}],
            })),
            Some(ReportChatResult::OptionRequired {
                title: "Report".to_owned(),
                options: vec![ReportOption {
                    id: vec![1],
                    text: "Spam".to_owned(),
                }],
            })
        );
        assert_eq!(
            ReportChatResult::parse(&json!({
                "@type": "reportChatResultTextRequired",
                "option_id": "Ag==",
                "is_optional": true,
            })),
            Some(ReportChatResult::TextRequired {
                option_id: vec![2],
                is_optional: true,
            })
        );
        assert_eq!(
            ReportChatResult::parse(&json!({"@type": "reportChatResultMessagesRequired"})),
            Some(ReportChatResult::MessagesRequired)
        );
        // An unknown shape is not silently a success.
        assert_eq!(
            ReportChatResult::parse(&json!({"@type": "reportChatResultSomethingNew"})),
            None
        );
    }

    /// A missing or empty option id would be sent back as a first request,
    /// restarting the walk or reporting something nobody chose.
    #[test]
    fn a_missing_option_id_is_an_unknown_answer() {
        for option_id in [json!(null), json!(""), json!("not base64!")] {
            assert_eq!(
                ReportChatResult::parse(&json!({
                    "@type": "reportChatResultTextRequired",
                    "option_id": option_id,
                    "is_optional": true,
                })),
                None
            );
            assert_eq!(
                ReportChatResult::parse(&json!({
                    "@type": "reportChatResultOptionRequired",
                    "title": "Report",
                    "options": [{"id": "AQ==", "text": "Spam"}, {"id": option_id, "text": "Other"}],
                })),
                None
            );
        }
    }

    /// Once sent, the walk is over: no Back to an earlier request, and no
    /// stray call reshapes one.
    #[test]
    fn a_sent_report_cannot_be_walked_again() {
        let mut flow = ReportFlow::new(Vec::new());
        flow.accept(ReportChatResult::OptionRequired {
            title: String::new(),
            options: vec![ReportOption {
                id: vec![1],
                text: "Spam".to_owned(),
            }],
        });
        flow.choose(&ReportOption {
            id: vec![1],
            text: "Spam".to_owned(),
        });
        assert_eq!(flow.accept(ReportChatResult::Ok), ReportPrompt::Sent);
        assert!(flow.is_sent());
        assert!(!flow.can_go_back());
        assert!(flow.back().is_none());
        let before = flow.request().clone();
        flow.choose(&ReportOption {
            id: vec![9],
            text: "Other".to_owned(),
        });
        assert!(!flow.comment("again"));
        assert!(!flow.with_messages(vec![5]));
        assert_eq!(flow.request(), &before);
    }

    /// A late or repeated answer after the report went through must not
    /// bring the finished walk back to life.
    #[test]
    fn an_answer_after_the_report_was_sent_changes_nothing() {
        let mut flow = ReportFlow::new(Vec::new());
        flow.accept(ReportChatResult::OptionRequired {
            title: String::new(),
            options: vec![ReportOption {
                id: vec![1],
                text: "Spam".to_owned(),
            }],
        });
        assert_eq!(flow.accept(ReportChatResult::Ok), ReportPrompt::Sent);

        assert_eq!(
            flow.accept(ReportChatResult::TextRequired {
                option_id: vec![2],
                is_optional: true,
            }),
            ReportPrompt::Sent
        );
        assert!(flow.is_sent());
        assert!(!flow.can_go_back());
        assert_eq!(flow.accept(ReportChatResult::Ok), ReportPrompt::Sent);
        assert!(!flow.can_go_back());
    }

    /// A choice counts only on the choice page that offered it.
    #[test]
    fn an_option_is_taken_only_from_the_page_that_offers_it() {
        let spam = ReportOption {
            id: vec![1],
            text: "Spam".to_owned(),
        };
        let mut flow = ReportFlow::new(Vec::new());
        // Before any page is on screen.
        assert!(!flow.choose(&spam));
        assert!(flow.request().option_id.is_empty());

        flow.accept(ReportChatResult::OptionRequired {
            title: String::new(),
            options: vec![spam.clone()],
        });
        // An option this page does not offer.
        let elsewhere = ReportOption {
            id: vec![9],
            text: "Other".to_owned(),
        };
        assert!(!flow.choose(&elsewhere));
        assert!(flow.request().option_id.is_empty());

        assert!(flow.choose(&spam));
        flow.accept(ReportChatResult::TextRequired {
            option_id: vec![2],
            is_optional: true,
        });
        // The comment page is on screen now: the earlier page's option no
        // longer reshapes the next request.
        let before = flow.request().clone();
        assert!(!flow.choose(&spam));
        assert_eq!(flow.request(), &before);
    }

    /// A choice page that offers nothing is a dead end, not a page.
    #[test]
    fn a_choice_page_without_options_is_an_unknown_answer() {
        for options in [json!(null), json!([]), json!("Spam")] {
            assert_eq!(
                ReportChatResult::parse(&json!({
                    "@type": "reportChatResultOptionRequired",
                    "title": "Report",
                    "options": options,
                })),
                None,
                "{options}"
            );
        }
    }

    #[test]
    fn messages_are_taken_only_on_the_page_that_asked_for_them() {
        let mut flow = ReportFlow::new(Vec::new());
        flow.accept(ReportChatResult::OptionRequired {
            title: String::new(),
            options: Vec::new(),
        });
        let before = flow.request().clone();
        assert!(!flow.with_messages(vec![3]));
        assert_eq!(flow.request(), &before);
    }
}
