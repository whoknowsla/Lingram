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
pub fn label_reveals_target(label: &str, url: &str) -> bool {
    let host = link_host(url);
    label.contains(&host) || host.is_empty()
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
    }
}
