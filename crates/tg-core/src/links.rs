//! The activatable things inside a message's text.
//!
//! Bots write "click here to join our channel" far more often than they write
//! the URL out, so a message whose text is read aloud verbatim can leave the
//! user with no way to reach where it points. TDLib already marks these as
//! entities; this turns them into a list the chat surface can expose as a
//! focus region, in reading order.
//!
//! Entity offsets are **UTF-16 code units**, TDLib's unit throughout, so the
//! slicing here converts rather than assuming bytes or characters.

use serde_json::Value;

use crate::types::FormattedText;

/// What activating one of these should do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkAction {
    /// An ordinary web address. Written-out URLs and "click here" links both
    /// end up here; only the label differs.
    Open(String),
    /// `@username` — resolved by the shell into a chat.
    Mention(String),
    /// A mention that names a user by id rather than by username.
    MentionUser(i64),
    Email(String),
    Phone(String),
    /// `/command` written inside a message, which sends it when activated.
    Command(String),
}

/// One activatable span. `label` is the text as it appears in the message,
/// which is the only thing the user heard while reading it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageLink {
    pub label: String,
    pub action: LinkAction,
}

/// The Telegram-internal destinations Lingram can act on today.
///
/// TDLib, rather than URL-shape guesses, decides which kind a `t.me`/`tg:`
/// link represents. Keeping the narrowed result here means GTK never needs to
/// inspect raw TDLib JSON and an unimplemented deep link stays in the app
/// instead of accidentally falling through to a browser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TelegramLink {
    PublicChat {
        username: String,
        draft_text: String,
        open_profile: bool,
    },
    ChatInvite {
        invite_link: String,
    },
    Message {
        url: String,
    },
    Unsupported {
        kind: String,
    },
}

impl TelegramLink {
    pub fn parse(v: &Value) -> TelegramLink {
        let kind = v["@type"].as_str().unwrap_or("");
        match kind {
            "internalLinkTypePublicChat" => {
                let username = v["chat_username"].as_str().unwrap_or("").to_owned();
                if username.is_empty() {
                    TelegramLink::Unsupported {
                        kind: kind.to_owned(),
                    }
                } else {
                    TelegramLink::PublicChat {
                        username,
                        draft_text: v["draft_text"].as_str().unwrap_or("").to_owned(),
                        open_profile: v["open_profile"].as_bool().unwrap_or(false),
                    }
                }
            }
            "internalLinkTypeChatInvite" => {
                let invite_link = v["invite_link"].as_str().unwrap_or("").to_owned();
                if invite_link.is_empty() {
                    TelegramLink::Unsupported {
                        kind: kind.to_owned(),
                    }
                } else {
                    TelegramLink::ChatInvite { invite_link }
                }
            }
            "internalLinkTypeMessage" => {
                let url = v["url"].as_str().unwrap_or("").to_owned();
                if url.is_empty() {
                    TelegramLink::Unsupported {
                        kind: kind.to_owned(),
                    }
                } else {
                    TelegramLink::Message { url }
                }
            }
            _ => TelegramLink::Unsupported {
                kind: kind.to_owned(),
            },
        }
    }
}

/// Destination returned by `getMessageLinkInfo`. A topic-only link can have
/// no message, so `message_id == 0` still carries a useful chat destination.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MessageLinkTarget {
    pub chat_id: i64,
    pub message_id: i64,
}

impl MessageLinkTarget {
    pub fn parse(v: &Value) -> MessageLinkTarget {
        MessageLinkTarget {
            chat_id: v["chat_id"].as_i64().unwrap_or(0),
            message_id: v["message"]["id"].as_i64().unwrap_or(0),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InviteChatKind {
    Group,
    Channel,
}

/// The useful, privacy-safe part of TDLib's `chatInviteLinkInfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatInvite {
    /// Non-zero when this account can already open the chat.
    pub chat_id: i64,
    pub kind: InviteChatKind,
    pub title: String,
    pub description: String,
    pub member_count: i64,
    pub creates_join_request: bool,
    /// Paid subscription links need a payment surface Lingram does not yet
    /// have. A previously paid subscription with `can_reuse` remains joinable.
    pub requires_subscription: bool,
}

impl ChatInvite {
    pub fn parse(v: &Value) -> ChatInvite {
        let subscription = &v["subscription_info"];
        ChatInvite {
            chat_id: v["chat_id"].as_i64().unwrap_or(0),
            kind: if v["type"]["@type"].as_str() == Some("inviteLinkChatTypeChannel") {
                InviteChatKind::Channel
            } else {
                InviteChatKind::Group
            },
            title: crate::text::sanitize_spoken(v["title"].as_str().unwrap_or("")),
            description: crate::text::sanitize_spoken(v["description"].as_str().unwrap_or("")),
            member_count: v["member_count"].as_i64().unwrap_or(0),
            creates_join_request: v["creates_join_request"].as_bool().unwrap_or(false),
            requires_subscription: subscription.is_object()
                && !subscription["can_reuse"].as_bool().unwrap_or(false),
        }
    }
}

/// Result variants Lingram can surface after `joinChat` or
/// `joinChatByInviteLink`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatJoin {
    Joined(i64),
    RequestSent,
    ApprovalRequired,
    Declined,
    Unsupported(String),
}

impl ChatJoin {
    pub fn parse(v: &Value) -> ChatJoin {
        let kind = v["@type"].as_str().unwrap_or("");
        match kind {
            "chatJoinResultSuccess" => v["chat_id"]
                .as_i64()
                .filter(|id| *id != 0)
                .map(ChatJoin::Joined)
                .unwrap_or_else(|| ChatJoin::Unsupported(kind.to_owned())),
            "chatJoinResultRequestSent" => ChatJoin::RequestSent,
            "chatJoinResultGuardBotApprovalRequired" => ChatJoin::ApprovalRequired,
            "chatJoinResultDeclined" => ChatJoin::Declined,
            _ => ChatJoin::Unsupported(kind.to_owned()),
        }
    }
}

/// Extracts the activatable entities from a message's text, in the order they
/// appear.
///
/// Entities TDLib reports that this client cannot act on (bold, code, a
/// spoiler) are skipped rather than listed: a focus region that offers
/// something inert is worse than one that is shorter.
pub fn message_links(text: &FormattedText) -> Vec<MessageLink> {
    let units: Vec<u16> = text.text.encode_utf16().collect();
    let Some(entities) = text.entities.as_array() else {
        return Vec::new();
    };
    let mut links: Vec<(i64, MessageLink)> = Vec::new();

    for entity in entities {
        let offset = entity["offset"].as_i64().unwrap_or(-1);
        let length = entity["length"].as_i64().unwrap_or(0);
        if offset < 0 || length <= 0 {
            continue;
        }
        let (start, end) = (offset as usize, (offset + length) as usize);
        if end > units.len() {
            continue;
        }
        let label = String::from_utf16_lossy(&units[start..end]);
        let kind = entity["type"]["@type"].as_str().unwrap_or("");
        let action = match kind {
            "textEntityTypeUrl" => LinkAction::Open(label.clone()),
            "textEntityTypeTextUrl" => match entity["type"]["url"].as_str() {
                Some(url) if !url.is_empty() => LinkAction::Open(url.to_owned()),
                _ => continue,
            },
            "textEntityTypeMention" => LinkAction::Mention(label.clone()),
            "textEntityTypeMentionName" => match entity["type"]["user_id"].as_i64() {
                Some(user_id) if user_id != 0 => LinkAction::MentionUser(user_id),
                _ => continue,
            },
            "textEntityTypeEmailAddress" => LinkAction::Email(label.clone()),
            "textEntityTypePhoneNumber" => LinkAction::Phone(label.clone()),
            "textEntityTypeBotCommand" => LinkAction::Command(label.clone()),
            _ => continue,
        };
        if label.trim().is_empty() {
            continue;
        }
        links.push((offset, MessageLink { label, action }));
    }

    // TDLib does not promise entity order, and reading order is the only one
    // that matches what the user just heard.
    links.sort_by_key(|(offset, _)| *offset);
    links.into_iter().map(|(_, link)| link).collect()
}

/// The host of a URL, for naming a link whose label does not say where it
/// goes. Falls back to the whole target when there is nothing better.
pub fn link_host(url: &str) -> String {
    let without_scheme = url.split_once("://").map(|(_, rest)| rest).unwrap_or(url);
    let host = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(without_scheme);
    let host = host.split('@').next_back().unwrap_or(host);
    let host = host.strip_prefix("www.").unwrap_or(host);
    if host.is_empty() {
        url.to_owned()
    } else {
        host.to_owned()
    }
}

/// True when a label already tells the user where the link goes, so repeating
/// the host after it would only be noise.
///
/// The label must *be* an address on the same host — read as one, not merely
/// contain the host somewhere. `https://bank.example/evil.example/login`
/// contains `evil.example`, and a substring test would voice the bank's name
/// for a link that opens the attacker's page.
pub fn label_reveals_target(label: &str, url: &str) -> bool {
    let host = link_host(url);
    host.is_empty() || link_host(label.trim()).eq_ignore_ascii_case(&host)
}

/// True for Telegram application links, matching the public hosts Telegram
/// uses for `t.me` links plus the native `tg:` scheme.
///
/// `telegram.org` and `telegra.ph` are ordinary web content and deliberately
/// stay external. Host boundaries are checked so `t.me.example.org` cannot be
/// mistaken for Telegram.
pub fn is_telegram_link(target: &str) -> bool {
    let target = target.trim();
    let lower = target.to_ascii_lowercase();
    if lower.starts_with("tg:") {
        return true;
    }

    let authority = if lower.starts_with("https://") {
        &target[8..]
    } else if lower.starts_with("http://") {
        &target[7..]
    } else if lower.starts_with("//") {
        &target[2..]
    } else if lower.contains("://") {
        return false;
    } else if lower
        .split(['/', '?', '#'])
        .next()
        .is_some_and(|authority| authority.contains(':'))
    {
        // A scheme other than `tg:` (for example `mailto:`), not a written
        // out Telegram host. Telegram's public application links do not need
        // an explicit port.
        return false;
    } else {
        target
    };
    let authority = authority.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority
        .rsplit('@')
        .next()
        .unwrap_or_default()
        .split(':')
        .next()
        .unwrap_or_default()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    ["t.me", "telegram.me", "telegram.dog"]
        .iter()
        .any(|telegram_host| host == *telegram_host || host.ends_with(&format!(".{telegram_host}")))
}

/// Gives TDLib an absolute form even when Telegram marked a written-out
/// `t.me/name` entity without a scheme.
pub fn normalized_telegram_link(target: &str) -> Option<String> {
    if !is_telegram_link(target) {
        return None;
    }
    let target = target.trim();
    let lower = target.to_ascii_lowercase();
    if lower.starts_with("tg:") || lower.starts_with("http://") || lower.starts_with("https://") {
        Some(target.to_owned())
    } else if let Some(rest) = target.strip_prefix("//") {
        Some(format!("https://{rest}"))
    } else {
        Some(format!("https://{target}"))
    }
}

#[cfg(test)]
fn entity(offset: i64, length: i64, kind: Value) -> Value {
    serde_json::json!({"offset": offset, "length": length, "type": kind})
}

/// Builds a `FormattedText` from text and entities; used by tests here and in
/// `tg-summary`.
#[doc(hidden)]
pub fn formatted(text: &str, entities: Vec<Value>) -> FormattedText {
    FormattedText {
        text: text.to_owned(),
        entities: Value::Array(entities),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The case that motivates the whole module: a bot writes "click here",
    /// and the address exists only in the entity.
    #[test]
    fn a_click_here_link_keeps_its_label_and_finds_its_target() {
        let text = formatted(
            "Click here to join our channel",
            vec![entity(
                0,
                10,
                json!({"@type": "textEntityTypeTextUrl", "url": "https://t.me/example"}),
            )],
        );
        assert_eq!(
            message_links(&text),
            vec![MessageLink {
                label: "Click here".into(),
                action: LinkAction::Open("https://t.me/example".into()),
            }]
        );
    }

    #[test]
    fn a_written_out_url_is_its_own_label() {
        let text = formatted(
            "see https://example.com now",
            vec![entity(4, 19, json!({"@type": "textEntityTypeUrl"}))],
        );
        assert_eq!(
            message_links(&text),
            vec![MessageLink {
                label: "https://example.com".into(),
                action: LinkAction::Open("https://example.com".into()),
            }]
        );
    }

    /// Offsets are UTF-16, so anything outside the basic plane shifts them.
    #[test]
    fn offsets_are_read_as_utf16_code_units() {
        // The emoji is two UTF-16 units, so the link starts at 3, not 2.
        let text = formatted(
            "a 😀 https://example.com",
            vec![entity(5, 19, json!({"@type": "textEntityTypeUrl"}))],
        );
        assert_eq!(message_links(&text)[0].label, "https://example.com");
    }

    #[test]
    fn mentions_commands_mail_and_phone_are_all_activatable() {
        let text = formatted(
            "@bot /start a@b.co +15550100",
            vec![
                entity(0, 4, json!({"@type": "textEntityTypeMention"})),
                entity(5, 6, json!({"@type": "textEntityTypeBotCommand"})),
                entity(12, 6, json!({"@type": "textEntityTypeEmailAddress"})),
                entity(19, 9, json!({"@type": "textEntityTypePhoneNumber"})),
            ],
        );
        let actions: Vec<LinkAction> = message_links(&text)
            .into_iter()
            .map(|link| link.action)
            .collect();
        assert_eq!(
            actions,
            vec![
                LinkAction::Mention("@bot".into()),
                LinkAction::Command("/start".into()),
                LinkAction::Email("a@b.co".into()),
                LinkAction::Phone("+15550100".into()),
            ]
        );
    }

    /// Formatting is not an action; listing it would pad the focus region
    /// with entries that do nothing.
    #[test]
    fn formatting_entities_are_not_listed() {
        let text = formatted(
            "bold and code",
            vec![
                entity(0, 4, json!({"@type": "textEntityTypeBold"})),
                entity(9, 4, json!({"@type": "textEntityTypeCode"})),
            ],
        );
        assert!(message_links(&text).is_empty());
    }

    #[test]
    fn links_are_returned_in_reading_order() {
        let text = formatted(
            "one two",
            vec![
                entity(4, 3, json!({"@type": "textEntityTypeUrl"})),
                entity(0, 3, json!({"@type": "textEntityTypeUrl"})),
            ],
        );
        let labels: Vec<String> = message_links(&text)
            .into_iter()
            .map(|link| link.label)
            .collect();
        assert_eq!(labels, vec!["one", "two"]);
    }

    /// Malformed entities must not panic or produce nonsense spans.
    #[test]
    fn out_of_range_and_empty_entities_are_dropped() {
        let text = formatted(
            "short",
            vec![
                entity(0, 99, json!({"@type": "textEntityTypeUrl"})),
                entity(-1, 3, json!({"@type": "textEntityTypeUrl"})),
                entity(0, 0, json!({"@type": "textEntityTypeUrl"})),
                entity(0, 5, json!({"@type": "textEntityTypeTextUrl", "url": ""})),
            ],
        );
        assert!(message_links(&text).is_empty());
        assert!(message_links(&FormattedText::plain("no entities")).is_empty());
    }

    #[test]
    fn a_host_is_extracted_for_naming_a_link() {
        assert_eq!(link_host("https://t.me/example"), "t.me");
        assert_eq!(link_host("https://www.example.com/a/b?c#d"), "example.com");
        assert_eq!(link_host("example.com"), "example.com");
        assert!(label_reveals_target("https://t.me/x", "https://t.me/x"));
        assert!(!label_reveals_target("Click here", "https://t.me/x"));
        assert!(label_reveals_target(
            "example.com",
            "https://www.Example.com/a"
        ));
        // The host appears in the label, but not as the label's host.
        assert!(!label_reveals_target(
            "https://bank.example/evil.example/login",
            "https://evil.example/login"
        ));
        assert!(!label_reveals_target(
            "evil.example.bank.example",
            "https://evil.example"
        ));
    }

    #[test]
    fn telegram_application_links_are_recognized_without_host_spoofing() {
        for link in [
            "https://t.me/example",
            "http://telegram.me/joinchat/example",
            "telegram.dog/example",
            "https://www.t.me/example",
            "tg://resolve?domain=example",
        ] {
            assert!(is_telegram_link(link), "{link}");
        }
        for link in [
            "https://t.me.example.org/example",
            "https://example.org/?next=t.me/example",
            "https://telegram.org/blog",
            "mailto:user@t.me",
        ] {
            assert!(!is_telegram_link(link), "{link}");
        }
        assert_eq!(
            normalized_telegram_link("t.me/example"),
            Some("https://t.me/example".into())
        );
    }

    #[test]
    fn tdlib_internal_links_are_narrowed_to_supported_destinations() {
        assert_eq!(
            TelegramLink::parse(&json!({
                "@type": "internalLinkTypePublicChat",
                "chat_username": "example",
                "draft_text": "hello",
                "open_profile": true,
            })),
            TelegramLink::PublicChat {
                username: "example".into(),
                draft_text: "hello".into(),
                open_profile: true,
            }
        );
        assert_eq!(
            TelegramLink::parse(&json!({
                "@type": "internalLinkTypeChatInvite",
                "invite_link": "https://t.me/+hash",
            })),
            TelegramLink::ChatInvite {
                invite_link: "https://t.me/+hash".into(),
            }
        );
        assert_eq!(
            TelegramLink::parse(&json!({
                "@type": "internalLinkTypeMessage",
                "url": "https://t.me/example/42",
            })),
            TelegramLink::Message {
                url: "https://t.me/example/42".into(),
            }
        );
        assert!(matches!(
            TelegramLink::parse(&json!({"@type": "internalLinkTypeStickerSet"})),
            TelegramLink::Unsupported { .. }
        ));
    }

    #[test]
    fn invite_information_and_join_results_keep_the_ui_decisions() {
        let invite = ChatInvite::parse(&json!({
            "@type": "chatInviteLinkInfo",
            "chat_id": 0,
            "type": {"@type": "inviteLinkChatTypeChannel"},
            "title": "News",
            "description": "Daily updates",
            "member_count": 42,
            "creates_join_request": true,
            "subscription_info": null,
        }));
        assert_eq!(invite.kind, InviteChatKind::Channel);
        assert_eq!(invite.title, "News");
        assert_eq!(invite.member_count, 42);
        assert!(invite.creates_join_request);
        assert!(!invite.requires_subscription);

        assert_eq!(
            ChatJoin::parse(&json!({"@type": "chatJoinResultSuccess", "chat_id": 7})),
            ChatJoin::Joined(7)
        );
        assert_eq!(
            ChatJoin::parse(&json!({"@type": "chatJoinResultRequestSent"})),
            ChatJoin::RequestSent
        );
        assert_eq!(
            MessageLinkTarget::parse(&json!({
                "@type": "messageLinkInfo",
                "chat_id": 5,
                "message": {"id": 9},
            })),
            MessageLinkTarget {
                chat_id: 5,
                message_id: 9,
            }
        );
    }
}
