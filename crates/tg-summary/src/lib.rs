//! tg-summary: the single source of user-facing summary/narration text
//! (design lesson: one text function per purpose family prevents
//! visual/spoken divergence — `Common/Automation.cs`).
//!
//! Pure functions over `tg-core` types; no GTK, no I/O.

use tg_core::types::{Chat, ChatKind, Draft, Message, MessageContent, SendingState, UserKind};

/// Facts a chat row needs beyond the `Chat` object itself, resolved from the
/// store by the caller (keeps this crate pure).
#[derive(Debug, Clone, Default)]
pub struct ChatRowFacts {
    /// Interlocutor is a bot (private chats).
    pub is_bot: bool,
    /// Interlocutor online (private, non-self).
    pub is_online: bool,
    /// This chat is the user's own Saved Messages chat.
    pub is_saved_messages: bool,
    /// Display name of the last message's sender ("" when not informative).
    pub last_sender_name: String,
    /// Last message was sent by the current user.
    pub last_is_own: bool,
    /// Name to use when `chat.title` is empty — TDLib leaves it blank for
    /// deleted accounts and for some not-yet-resolved private chats. Resolved
    /// by the caller from the interlocutor.
    pub fallback_title: String,
}

/// The name to show and speak for a chat. Never empty: a row with no name is
/// unusable with a screen reader.
pub fn chat_display_title(chat: &Chat, facts: &ChatRowFacts) -> String {
    if facts.is_saved_messages {
        return "Saved Messages".to_owned();
    }
    for candidate in [chat.title.trim(), facts.fallback_title.trim()] {
        if !candidate.is_empty() {
            return candidate.to_owned();
        }
    }
    match chat.kind {
        ChatKind::Private { .. } | ChatKind::Secret { .. } => "Deleted account".to_owned(),
        _ => "Unnamed chat".to_owned(),
    }
}

/// Content summary, mirroring `Automation.GetSummary(details: false)`: the
/// type label plus the caption. Used for chat-list previews and anywhere a
/// short line is wanted.
pub fn content_summary(content: &MessageContent) -> String {
    compose_summary(content, false)
}

/// Narration form of the summary — `Automation.GetSummary(details: true)`.
/// Adds duration, unplayed state and (only while the file is not downloaded)
/// the size, exactly the extra segments Unigram speaks and does not show.
pub fn content_details(content: &MessageContent) -> String {
    compose_summary(content, true)
}

fn compose_summary(content: &MessageContent, details: bool) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(4);
    match content {
        MessageContent::Text(t) => return t.text.clone(),
        MessageContent::Service(text) => return text.clone(),
        MessageContent::Unsupported => {
            return "Unsupported attachment, update the app".to_owned();
        }
        MessageContent::Photo { caption, file } => {
            parts.push("Photo".into());
            push_caption(&mut parts, caption);
            push_size(&mut parts, details, file);
        }
        MessageContent::Video {
            caption,
            file,
            duration,
            file_name,
        } => {
            parts.push("Video".into());
            push_caption(&mut parts, caption);
            if details {
                if !file_name.is_empty() && caption.is_empty() {
                    parts.push(file_name.clone());
                }
                push_duration(&mut parts, *duration);
                push_size(&mut parts, details, file);
            }
        }
        MessageContent::Animation {
            caption,
            file,
            duration,
        } => {
            parts.push("GIF".into());
            push_caption(&mut parts, caption);
            if details {
                push_duration(&mut parts, *duration);
                push_size(&mut parts, details, file);
            }
        }
        MessageContent::Audio {
            caption,
            file,
            duration,
            title,
            performer,
        } => {
            parts.push("Music".into());
            if !title.is_empty() {
                parts.push(title.clone());
            }
            if details && !performer.is_empty() {
                parts.push(performer.clone());
            }
            push_caption(&mut parts, caption);
            if details {
                push_duration(&mut parts, *duration);
                push_size(&mut parts, details, file);
            }
        }
        MessageContent::VoiceNote {
            caption,
            file,
            duration,
            is_listened,
        } => {
            parts.push("Voice message".into());
            push_caption(&mut parts, caption);
            if details {
                if !is_listened {
                    parts.push("Not played".into());
                }
                push_duration(&mut parts, *duration);
                push_size(&mut parts, details, file);
            }
        }
        MessageContent::VideoNote {
            file,
            duration,
            is_listened,
        } => {
            parts.push("Round message".into());
            if details {
                if !is_listened {
                    parts.push("Not played".into());
                }
                push_duration(&mut parts, *duration);
                push_size(&mut parts, details, file);
            }
        }
        MessageContent::Document {
            caption,
            file,
            file_name,
        } => {
            parts.push(if file_name.is_empty() {
                "Document".to_owned()
            } else {
                file_name.clone()
            });
            push_caption(&mut parts, caption);
            push_size(&mut parts, details, file);
        }
        MessageContent::Sticker { emoji } => {
            parts.push(if emoji.is_empty() {
                "Sticker".to_owned()
            } else {
                format!("{emoji} Sticker")
            });
        }
        MessageContent::Other { kind, caption } => {
            parts.push(kind.clone());
            push_caption(&mut parts, caption);
        }
    }
    parts.retain(|p| !p.is_empty());
    parts.join(", ")
}

fn push_caption(parts: &mut Vec<String>, caption: &str) {
    if !caption.is_empty() {
        parts.push(caption.to_owned());
    }
}

fn push_duration(parts: &mut Vec<String>, duration: i64) {
    if duration > 0 {
        parts.push(format_duration(duration));
    }
}

/// Size is spoken only while the file is still remote — once it is on disk
/// the number is noise (`accessibility-observations.md §2`).
fn push_size(parts: &mut Vec<String>, details: bool, file: &tg_core::types::FileRef) {
    if details && !file.is_downloading_completed {
        let size = file.best_size();
        if size > 0 {
            parts.push(format_size(size));
        }
    }
}

/// "0:07", "1:20", "1:02:03".
pub fn format_duration(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let (h, m, s) = (seconds / 3600, (seconds % 3600) / 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Human byte size with one decimal above the kilobyte.
pub fn format_size(bytes: i64) -> String {
    const UNITS: [(&str, f64); 4] = [
        ("GB", 1_073_741_824.0),
        ("MB", 1_048_576.0),
        ("KB", 1024.0),
        ("bytes", 1.0),
    ];
    let value = bytes.max(0) as f64;
    for (unit, scale) in UNITS {
        if value >= scale {
            let scaled = value / scale;
            return if scale == 1.0 {
                format!("{bytes} bytes")
            } else {
                format!("{scaled:.1} {unit}")
            };
        }
    }
    "0 bytes".to_owned()
}

/// Chat-list row narration, spoken order per
/// `accessibility-observations.md §3`, including the documented Linux fix:
/// drafts are spoken ("Draft: …") when they exist, matching the visual cell.
pub fn chat_row_label(chat: &Chat, facts: &ChatRowFacts, now_unix: i64) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(10);

    // Identity block.
    if matches!(chat.kind, ChatKind::Secret { .. }) {
        parts.push("Secret chat".into());
    }
    let title = chat_display_title(chat, facts);
    if facts.is_saved_messages {
        parts.push(title);
    } else {
        match &chat.kind {
            ChatKind::Private { .. } | ChatKind::Secret { .. } => {
                if facts.is_bot {
                    parts.push(format!("Bot, {title}"));
                } else {
                    parts.push(title);
                }
            }
            ChatKind::BasicGroup => parts.push(format!("Group, {title}")),
            ChatKind::Supergroup { is_channel: true } => {
                parts.push(format!("Channel, {title}"));
            }
            ChatKind::Supergroup { is_channel: false } => {
                parts.push(format!("Group, {title}"));
            }
        }
    }
    if facts.is_online {
        parts.push("Online".into());
    }

    // Badges.
    if chat.unread_count > 0 {
        parts.push(if chat.unread_count == 1 {
            "1 new message".into()
        } else {
            format!("{} new messages", chat.unread_count)
        });
    } else if chat.is_marked_as_unread {
        parts.push("Marked unread".into());
    }
    if chat.unread_mention_count > 0 {
        parts.push(if chat.unread_mention_count == 1 {
            "1 mention".into()
        } else {
            format!("{} mentions", chat.unread_mention_count)
        });
    }
    if chat.unread_reaction_count > 0 {
        parts.push("New reactions".into());
    }
    if chat.is_muted {
        parts.push("Notifications muted".into());
    }

    // Preview: draft wins over last message (Linux fix for Unigram's
    // visual/spoken divergence); secret chats never speak content.
    if matches!(chat.kind, ChatKind::Secret { .. }) {
        // No content for secret chats.
    } else if let Some(draft) = &chat.draft {
        parts.push(format!("Draft: {}", trim_preview(&draft.text.text, 80)));
    } else if let Some(last) = &chat.last_message {
        let summary = trim_preview(&content_summary(&last.content), 80);
        if facts.last_is_own {
            parts.push(format!("From you: {summary}"));
        } else if facts.last_sender_name.is_empty() {
            parts.push(summary);
        } else {
            parts.push(format!("From {}: {summary}", facts.last_sender_name));
        }
    }

    // Date.
    if let Some(last) = &chat.last_message {
        parts.push(relative_time(last.date, now_unix));
    }

    parts.retain(|p| !p.is_empty());
    parts.join(", ")
}

/// Facts a message row needs beyond the `Message`, resolved by the caller.
#[derive(Debug, Clone, Default)]
pub struct MessageRowFacts {
    /// Sender display name; empty when not informative (outgoing, 1:1).
    pub sender_name: String,
    /// "Replying to {name}" target name (empty = no reply or unresolved).
    pub reply_sender: String,
    /// Trimmed reply-target preview (a11y improvement §8.3).
    pub reply_preview: String,
    /// Own message already read by the recipient
    /// (`id <= chat.last_read_outbox_message_id`).
    pub is_read_by_recipient: bool,
}

/// Message row narration, composed in Unigram's exact order
/// (`MessageBubble.GetAutomationName`, `accessibility-observations.md §1`):
/// sender → unread → reply → forward → content → edited → sending state /
/// date → read.
pub fn message_row_label(msg: &Message, facts: &MessageRowFacts, now_unix: i64) -> String {
    let mut parts: Vec<String> = Vec::with_capacity(8);

    if !facts.sender_name.is_empty() {
        parts.push(facts.sender_name.clone());
    }
    if msg.reply_to.is_some() {
        let target = if facts.reply_sender.is_empty() {
            "Replying to message".to_owned()
        } else {
            format!("Replying to {}", facts.reply_sender)
        };
        if facts.reply_preview.is_empty() {
            parts.push(target);
        } else {
            parts.push(format!(
                "{target}: {}",
                trim_preview(&facts.reply_preview, 60)
            ));
        }
    }
    if let Some(origin) = &msg.forward_origin {
        if origin.is_empty() {
            parts.push("Forwarded".into());
        } else {
            parts.push(format!("Forwarded from {origin}"));
        }
    }

    parts.push(content_details(&msg.content));

    if msg.is_pinned {
        parts.push("Pinned".into());
    }
    if msg.edit_date > 0 {
        parts.push("Edited".into());
    }

    match &msg.sending_state {
        SendingState::Pending => parts.push("Sending…".into()),
        SendingState::Failed { error, .. } => {
            if error.is_empty() {
                parts.push("Not sent, retry available".into());
            } else {
                parts.push(format!("Not sent: {error}, retry available"));
            }
        }
        SendingState::Sent => {
            let verb = if msg.is_outgoing { "sent" } else { "received" };
            parts.push(format!("{verb} {}", relative_time(msg.date, now_unix)));
            // Delivery state comes last, after the text and the time.
            // Unigram instead announces "Unread" up front, before the
            // message itself (`MessageBubble.xaml.cs:402`), which puts
            // bookkeeping ahead of content on every unacknowledged message.
            if msg.is_outgoing && !msg.is_channel_post {
                parts.push(if facts.is_read_by_recipient {
                    "Seen".into()
                } else {
                    "Not seen".into()
                });
            }
        }
    }

    parts.retain(|p| !p.is_empty());
    parts.join(", ")
}

/// Draft-restored announcement (`accessibility-observations.md §6`).
pub fn draft_restored_announcement(draft: &Draft) -> String {
    format!("Draft: {}", trim_preview(&draft.text.text, 40))
}

/// Human date separator text ("Today", "Yesterday", "12 March 2026").
pub fn date_separator_label(day: i64, now_unix: i64) -> String {
    let today = tg_core::history::local_day(now_unix);
    match today - day {
        0 => "Today".to_owned(),
        1 => "Yesterday".to_owned(),
        _ => format_day(day),
    }
}

/// Human short time for a same-day timestamp, or a date otherwise.
pub fn relative_time(unix: i64, now_unix: i64) -> String {
    if unix <= 0 {
        return String::new();
    }
    let day = tg_core::history::local_day(unix);
    let today = tg_core::history::local_day(now_unix);
    match today - day {
        0 => format!("at {}", format_clock(unix)),
        1 => format!("yesterday at {}", format_clock(unix)),
        _ => format_day(day),
    }
}

fn format_clock(unix: i64) -> String {
    let (h, m) = local_hm(unix);
    format!("{h:02}:{m:02}")
}

fn local_hm(unix: i64) -> (i64, i64) {
    let t = unix as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm).is_null() } {
        return (0, 0);
    }
    (i64::from(tm.tm_hour), i64::from(tm.tm_min))
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

fn format_day(day: i64) -> String {
    // Reconstruct the calendar date from the local day ordinal via libc.
    let midday = day * 86400 + 12 * 3600;
    let t = midday as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    if unsafe { libc::localtime_r(&t, &mut tm).is_null() } {
        return String::new();
    }
    let month = MONTHS.get(tm.tm_mon as usize).copied().unwrap_or("");
    format!("{} {} {}", tm.tm_mday, month, 1900 + tm.tm_year)
}

fn trim_preview(text: &str, max_chars: usize) -> String {
    let flat: String = text
        .chars()
        .map(|c| if c == '\n' { ' ' } else { c })
        .collect();
    if flat.chars().count() <= max_chars {
        flat
    } else {
        let cut: String = flat.chars().take(max_chars).collect();
        format!("{cut}…")
    }
}

/// True for private chats whose interlocutor kind means "Bot" in narration.
pub fn is_bot_kind(kind: UserKind) -> bool {
    kind == UserKind::Bot
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_core::types::{ChatPosition, FormattedText, ReplyTo};

    fn text_message(id: i64, text: &str, outgoing: bool) -> Message {
        Message {
            id,
            chat_id: 1,
            sender_user_id: Some(5),
            sender_chat_id: None,
            date: 1_700_000_000,
            edit_date: 0,
            is_outgoing: outgoing,
            is_channel_post: false,
            is_pinned: false,
            reply_to: None,
            sending_state: SendingState::Sent,
            content: MessageContent::Text(FormattedText::plain(text)),
            is_service: false,
            content_type: "messageText".into(),
            forward_origin: None,
        }
    }

    fn chat(title: &str) -> Chat {
        Chat {
            id: 1,
            kind: ChatKind::Private { user_id: 5 },
            title: title.into(),
            positions: Vec::<ChatPosition>::new(),
            last_message: Some(text_message(9, "hello there", false)),
            draft: None,
            unread_count: 0,
            unread_mention_count: 0,
            unread_reaction_count: 0,
            last_read_inbox_message_id: 0,
            last_read_outbox_message_id: 0,
            is_marked_as_unread: false,
            is_muted: false,
        }
    }

    const NOW: i64 = 1_700_000_000;

    #[test]
    fn chat_row_basic_order() {
        let mut c = chat("Alice");
        c.unread_count = 5;
        c.is_muted = true;
        let label = chat_row_label(&c, &ChatRowFacts::default(), NOW);
        let name_pos = label.find("Alice").unwrap();
        let unread_pos = label.find("5 new messages").unwrap();
        let muted_pos = label.find("Notifications muted").unwrap();
        let content_pos = label.find("hello there").unwrap();
        assert!(name_pos < unread_pos && unread_pos < muted_pos && muted_pos < content_pos);
    }

    #[test]
    fn chat_row_draft_wins_over_last_message() {
        let mut c = chat("Alice");
        c.draft = Some(Draft {
            reply_to_message_id: None,
            text: FormattedText::plain("unfinished thought"),
        });
        let label = chat_row_label(&c, &ChatRowFacts::default(), NOW);
        assert!(label.contains("Draft: unfinished thought"));
        assert!(!label.contains("hello there"));
    }

    #[test]
    fn empty_title_falls_back_to_user_then_placeholder() {
        let mut c = chat("");
        let facts = ChatRowFacts {
            fallback_title: "Ada Lovelace".into(),
            ..Default::default()
        };
        assert_eq!(chat_display_title(&c, &facts), "Ada Lovelace");
        assert!(chat_row_label(&c, &facts, NOW).starts_with("Ada Lovelace"));

        // Nothing known at all: never speak an unnamed row.
        let bare = ChatRowFacts::default();
        assert_eq!(chat_display_title(&c, &bare), "Deleted account");
        c.kind = ChatKind::Supergroup { is_channel: true };
        assert_eq!(chat_display_title(&c, &bare), "Unnamed chat");
        assert!(chat_row_label(&c, &bare, NOW).starts_with("Channel, Unnamed chat"));
    }

    #[test]
    fn present_title_wins_over_fallback() {
        let c = chat("Alice");
        let facts = ChatRowFacts {
            fallback_title: "stale".into(),
            ..Default::default()
        };
        assert_eq!(chat_display_title(&c, &facts), "Alice");
    }

    #[test]
    fn service_content_is_spoken_as_human_text() {
        let content = MessageContent::Service("joined Telegram".into());
        assert_eq!(content_summary(&content), "joined Telegram");
    }

    #[test]
    fn secret_chat_speaks_no_content() {
        let mut c = chat("Bob");
        c.kind = ChatKind::Secret { user_id: 5 };
        let label = chat_row_label(&c, &ChatRowFacts::default(), NOW);
        assert!(label.starts_with("Secret chat"));
        assert!(!label.contains("hello there"));
    }

    #[test]
    fn message_row_reply_and_read_order() {
        let mut m = text_message(10, "the answer", true);
        m.reply_to = Some(ReplyTo {
            chat_id: 1,
            message_id: 5,
            quote_text: String::new(),
        });
        let facts = MessageRowFacts {
            sender_name: String::new(),
            reply_sender: "Alice".into(),
            reply_preview: "the question".into(),
            is_read_by_recipient: true,
        };
        let label = message_row_label(&m, &facts, NOW);
        let reply_pos = label.find("Replying to Alice: the question").unwrap();
        let content_pos = label.find("the answer").unwrap();
        assert!(reply_pos < content_pos);
        assert!(label.ends_with("Seen"));
    }

    /// Delivery state must never precede the message text.
    #[test]
    fn delivery_state_comes_after_content_and_time() {
        let m = text_message(10, "sent this", true);
        let label = message_row_label(&m, &MessageRowFacts::default(), NOW);
        let content = label.find("sent this").unwrap();
        let time = label.find("sent at").unwrap();
        let state = label.find("Not seen").unwrap();
        assert!(content < time && time < state, "{label}");
        assert!(label.ends_with("Not seen"));

        let facts = MessageRowFacts {
            is_read_by_recipient: true,
            ..Default::default()
        };
        let label = message_row_label(&m, &facts, NOW);
        assert!(label.ends_with("Seen"));
        assert!(!label.contains("Not seen"));
    }

    /// Incoming messages and channel posts have no delivery state to report.
    #[test]
    fn incoming_and_channel_posts_have_no_delivery_state() {
        let incoming = text_message(10, "hi", false);
        let label = message_row_label(&incoming, &MessageRowFacts::default(), NOW);
        assert!(!label.contains("Seen"));

        let mut post = text_message(11, "announcement", true);
        post.is_channel_post = true;
        let label = message_row_label(&post, &MessageRowFacts::default(), NOW);
        assert!(!label.contains("Seen"));
    }

    #[test]
    fn message_row_failed_state() {
        let mut m = text_message(10, "oops", true);
        m.sending_state = SendingState::Failed {
            error: "Network unavailable".into(),
            can_retry: true,
        };
        let label = message_row_label(&m, &MessageRowFacts::default(), NOW);
        assert!(label.contains("Not sent: Network unavailable, retry available"));
    }

    #[test]
    fn pending_and_failed_states_replace_the_delivery_state() {
        let mut m = text_message(10, "sent this", true);
        m.sending_state = SendingState::Pending;
        let label = message_row_label(&m, &MessageRowFacts::default(), NOW);
        assert!(label.ends_with("Sending…"));
        assert!(!label.contains("seen"));
    }

    #[test]
    fn voice_note_speaks_unplayed_state_and_duration() {
        let content = MessageContent::VoiceNote {
            caption: String::new(),
            file: tg_core::types::FileRef {
                expected_size: 12_800,
                ..Default::default()
            },
            duration: 7,
            is_listened: false,
        };
        // Preview stays short; narration carries the details.
        assert_eq!(content_summary(&content), "Voice message");
        assert_eq!(
            content_details(&content),
            "Voice message, Not played, 0:07, 12.5 KB"
        );

        let played = MessageContent::VoiceNote {
            caption: String::new(),
            file: tg_core::types::FileRef {
                size: 12_800,
                is_downloading_completed: true,
                local_path: "/cache/a.oga".into(),
                ..Default::default()
            },
            duration: 65,
            is_listened: true,
        };
        // Downloaded: no size. Played: no "Not played".
        assert_eq!(content_details(&played), "Voice message, 1:05");
    }

    #[test]
    fn media_captions_are_spoken_in_previews_and_narration() {
        let content = MessageContent::Photo {
            caption: "at the beach".into(),
            file: tg_core::types::FileRef {
                is_downloading_completed: true,
                ..Default::default()
            },
        };
        assert_eq!(content_summary(&content), "Photo, at the beach");
        assert_eq!(content_details(&content), "Photo, at the beach");
    }

    #[test]
    fn documents_lead_with_their_file_name() {
        let content = MessageContent::Document {
            caption: String::new(),
            file: tg_core::types::FileRef {
                size: 2_202_009,
                ..Default::default()
            },
            file_name: "report.pdf".into(),
        };
        assert_eq!(content_summary(&content), "report.pdf");
        assert_eq!(content_details(&content), "report.pdf, 2.1 MB");
    }

    #[test]
    fn duration_and_size_formatting() {
        assert_eq!(format_duration(0), "0:00");
        assert_eq!(format_duration(9), "0:09");
        assert_eq!(format_duration(3723), "1:02:03");
        assert_eq!(format_size(512), "512 bytes");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(5_242_880), "5.0 MB");
    }

    #[test]
    fn pinned_state_is_narrated_after_the_content() {
        let mut m = text_message(10, "important", false);
        m.is_pinned = true;
        let label = message_row_label(&m, &MessageRowFacts::default(), NOW);
        let content = label.find("important").unwrap();
        let pinned = label.find("Pinned").unwrap();
        assert!(content < pinned, "{label}");
    }

    #[test]
    fn date_labels() {
        let today = tg_core::history::local_day(NOW);
        assert_eq!(date_separator_label(today, NOW), "Today");
        assert_eq!(date_separator_label(today - 1, NOW), "Yesterday");
        assert!(date_separator_label(today - 40, NOW).contains("20"));
    }
}
