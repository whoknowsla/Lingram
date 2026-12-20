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

use crate::types::{FormattedText, Message, MessageContent};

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
    /// An invoice by name, paid through the ordinary checkout.
    Invoice {
        name: String,
    },
    /// A bot's named mini app (`t.me/bot/app`).
    WebApp {
        bot_username: String,
        short_name: String,
        start_parameter: String,
    },
    /// A bot's main mini app (`t.me/bot?startapp`).
    MainWebApp {
        bot_username: String,
        start_parameter: String,
    },
    /// A bot's chat, started with a parameter (`t.me/bot?start=…`).
    BotStart {
        bot_username: String,
        start_parameter: String,
        /// TDLib says the start may be sent without asking; otherwise the
        /// user is asked first, as a START button would.
        autostart: bool,
    },
    /// The Telegram Premium page.
    PremiumFeatures,
    /// An article's Instant View; `fallback_url` is opened if it has none.
    InstantView {
        url: String,
        fallback_url: String,
    },
    /// `tg://user?id=…`: a person named by their id. TDLib has no internal
    /// link type for it and answers `internalLinkTypeUnknownDeepLink`, so the
    /// id is read from the link that answer carries ([`link_user_id`]).
    User {
        user_id: i64,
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
            "internalLinkTypeInvoice" => match text(v, "invoice_name") {
                name if !name.is_empty() => TelegramLink::Invoice { name },
                _ => TelegramLink::Unsupported {
                    kind: kind.to_owned(),
                },
            },
            "internalLinkTypeWebApp" => {
                let bot_username = text(v, "bot_username");
                let short_name = text(v, "web_app_short_name");
                if bot_username.is_empty() || short_name.is_empty() {
                    TelegramLink::Unsupported {
                        kind: kind.to_owned(),
                    }
                } else {
                    TelegramLink::WebApp {
                        bot_username,
                        short_name,
                        start_parameter: text(v, "start_parameter"),
                    }
                }
            }
            "internalLinkTypeMainWebApp" => match text(v, "bot_username") {
                bot_username if !bot_username.is_empty() => TelegramLink::MainWebApp {
                    bot_username,
                    start_parameter: text(v, "start_parameter"),
                },
                _ => TelegramLink::Unsupported {
                    kind: kind.to_owned(),
                },
            },
            "internalLinkTypeBotStart" => match text(v, "bot_username") {
                bot_username if !bot_username.is_empty() => TelegramLink::BotStart {
                    bot_username,
                    start_parameter: text(v, "start_parameter"),
                    autostart: v["autostart"].as_bool().unwrap_or(false),
                },
                _ => TelegramLink::Unsupported {
                    kind: kind.to_owned(),
                },
            },
            "internalLinkTypePremiumFeaturesPage" => TelegramLink::PremiumFeatures,
            "internalLinkTypeInstantView" => match text(v, "url") {
                url if !url.is_empty() => TelegramLink::InstantView {
                    url,
                    fallback_url: text(v, "fallback_url"),
                },
                _ => TelegramLink::Unsupported {
                    kind: kind.to_owned(),
                },
            },
            "internalLinkTypeUnknownDeepLink" => {
                match link_user_id(v["link"].as_str().unwrap_or("")) {
                    Some(user_id) => TelegramLink::User { user_id },
                    None => TelegramLink::Unsupported {
                        kind: kind.to_owned(),
                    },
                }
            }
            _ => TelegramLink::Unsupported {
                kind: kind.to_owned(),
            },
        }
    }
}

fn text(v: &Value, key: &str) -> String {
    v[key].as_str().unwrap_or("").to_owned()
}

/// The person a `tg://user?id=…` link names, read the way TDLib reads one
/// when such a link becomes a mention (`LinkManager::get_link_user_id`):
/// the `tg:` scheme in any letter case, an optional `//`, the host `user`
/// followed by an optional `/` and the query, and the first `id` parameter
/// as a whole number. Anything else, and an id that is not positive, names
/// nobody.
pub fn link_user_id(url: &str) -> Option<i64> {
    let lower = url.trim().to_ascii_lowercase();
    let rest = lower.strip_prefix("tg:")?;
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    let rest = rest.strip_prefix("user")?;
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    let query = rest.strip_prefix('?')?;
    let query = query.split('#').next().unwrap_or_default();
    let id = query
        .split('&')
        .find_map(|parameter| {
            let (key, value) = parameter.split_once('=').unwrap_or((parameter, ""));
            (key == "id").then_some(value)
        })?
        .parse::<i64>()
        .ok()?;
    (id > 0).then_some(id)
}

/// Everything in a message that can be followed, in reading order: the
/// links in its text, and after them, for a place, **Open in map**.
///
/// The map is OpenStreetMap's page for the coordinates (`Place::map_url`),
/// an ordinary `https` link that the launch policy opens in the browser.
/// TDLib has no address for a bare location, and asking an outside service
/// for one would hand it where the sender is; the map is opened only when
/// the user asks.
pub fn message_activatables(message: &Message) -> Vec<MessageLink> {
    let mut links = message
        .formatted_text()
        .map(message_links)
        .unwrap_or_default();
    if let MessageContent::Place(place) = &message.content {
        if let Some(url) = place.map_url() {
            links.push(MessageLink {
                label: tg_i18n::t!("core-link-open-map"),
                action: LinkAction::Open(url),
            });
        }
    }
    links
}

/// The activatable entities of a person's bio, in reading order.
///
/// The same entities a message's links come from, less the bot commands: a
/// `/command` in a message sends it to that chat, and a bio has no chat to
/// send it to.
pub fn profile_links(text: &FormattedText) -> Vec<MessageLink> {
    message_links(text)
        .into_iter()
        .filter(|link| !matches!(link.action, LinkAction::Command(_)))
        .collect()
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
        // Checked, not cast: a value past `usize` (or past `i64` once added)
        // would otherwise wrap into a small index and slice another span.
        let (Ok(start), Ok(length)) = (usize::try_from(offset), usize::try_from(length)) else {
            continue;
        };
        let Some(end) = start.checked_add(length).filter(|end| *end <= units.len()) else {
            continue;
        };
        // A boundary inside a surrogate pair leaves half a character at the
        // edge of the span. As the text the user heard, a replacement
        // character there is harmless; as the address, mention or command
        // the link acts on, it names a different one, so a span whose own
        // text is the payload is dropped instead.
        let exact = String::from_utf16(&units[start..end]).ok();
        let label = exact
            .clone()
            .unwrap_or_else(|| String::from_utf16_lossy(&units[start..end]));
        let payload = |action: fn(String) -> LinkAction| exact.clone().map(action);
        let kind = entity["type"]["@type"].as_str().unwrap_or("");
        let action = match kind {
            "textEntityTypeUrl" => payload(LinkAction::Open),
            "textEntityTypeTextUrl" => match entity["type"]["url"].as_str() {
                Some(url) if !url.is_empty() => Some(LinkAction::Open(url.to_owned())),
                _ => None,
            },
            "textEntityTypeMention" => payload(LinkAction::Mention),
            "textEntityTypeMentionName" => match entity["type"]["user_id"].as_i64() {
                Some(user_id) if user_id != 0 => Some(LinkAction::MentionUser(user_id)),
                _ => None,
            },
            "textEntityTypeEmailAddress" => payload(LinkAction::Email),
            "textEntityTypePhoneNumber" => payload(LinkAction::Phone),
            "textEntityTypeBotCommand" => payload(LinkAction::Command),
            _ => None,
        };
        let Some(action) = action else {
            continue;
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
///
/// It is read the way the browser that will open it reads it (the WHATWG URL
/// parser), because a host that differs from the browser's is a spoof:
/// `https://evil.example\@bank.example/` opens `evil.example`, a backslash
/// ending the authority of a web address just as a slash does, and naming it
/// `bank.example` would hide the one fact the user needs. So for the web
/// schemes any run of slashes and backslashes after the colon is skipped, the
/// authority ends at `/`, `\`, `?` or `#`, the user information ends at its
/// last `@`, a port is not part of the host, and tabs and newlines, which a
/// browser drops wherever they are, are dropped first.
pub fn link_host(url: &str) -> String {
    let cleaned = as_browser_reads(url);
    let host = authority_host(cleaned.trim()).trim_end_matches('.');
    let host = match host.get(..4) {
        Some(www) if www.eq_ignore_ascii_case("www.") => &host[4..],
        _ => host,
    };
    if host.is_empty() {
        url.to_owned()
    } else {
        host.to_owned()
    }
}

/// `url` with the tabs and line breaks removed that a browser drops wherever
/// they appear, before it reads anything else. Every reading of a link's
/// host here starts from this, so no two of them disagree about one.
fn as_browser_reads(url: &str) -> String {
    url.chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect()
}

/// The schemes a browser parses with an authority however many slashes —
/// or backslashes — follow the colon (WHATWG's "special" schemes, less
/// `file`, which names no remote host).
fn is_web_scheme(scheme: &str) -> bool {
    ["http", "https", "ws", "wss", "ftp"]
        .iter()
        .any(|web| scheme.eq_ignore_ascii_case(web))
}

/// The host part of `url`'s authority, as [`link_host`] describes. A target
/// with no `scheme://` and no web scheme is read as a written-out host
/// (`t.me/name`), or, for `mailto:` and the like, as what follows its last
/// `@`; neither has a port to strip.
fn authority_host(url: &str) -> &str {
    let (rest, has_authority) = match url.split_once(':') {
        Some((scheme, rest)) if is_web_scheme(scheme) => {
            (rest.trim_start_matches(['/', '\\']), true)
        }
        _ => match url.split_once("://") {
            Some((_, rest)) => (rest, true),
            None => (url, false),
        },
    };
    let authority = rest.split(['/', '\\', '?', '#']).next().unwrap_or(rest);
    let host = authority.rsplit('@').next().unwrap_or(authority);
    if !has_authority {
        return host;
    }
    if host.starts_with('[') {
        // An IPv6 literal carries colons of its own.
        return host.find(']').map_or(host, |end| &host[..=end]);
    }
    match host.rsplit_once(':') {
        Some((name, port)) if port.bytes().all(|b| b.is_ascii_digit()) => name,
        _ => host,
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
/// mistaken for Telegram, and the authority ends where a browser ends it —
/// at a backslash too — so `https://evil.example\@t.me/x`, which a browser
/// opens at `evil.example`, is not taken for a Telegram link either. Tabs
/// and line breaks are dropped first, as [`link_host`] drops them: a browser
/// opens `https://t.me<tab>/x` at `t.me`.
pub fn is_telegram_link(target: &str) -> bool {
    let cleaned = as_browser_reads(target);
    let target = cleaned.trim();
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
        .split(['/', '\\', '?', '#'])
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
    let authority = authority
        .split(['/', '\\', '?', '#'])
        .next()
        .unwrap_or_default();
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
        .any(|telegram_host| {
            host.strip_suffix(telegram_host)
                .is_some_and(|prefix| prefix.is_empty() || prefix.ends_with('.'))
        })
}

/// Gives TDLib an absolute form even when Telegram marked a written-out
/// `t.me/name` entity without a scheme — the form [`is_telegram_link`]
/// judged, tabs and line breaks removed.
pub fn normalized_telegram_link(target: &str) -> Option<String> {
    if !is_telegram_link(target) {
        return None;
    }
    let cleaned = as_browser_reads(target);
    let target = cleaned.trim();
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

/// Builds a `FormattedText` from text and entities, for the tests of the
/// modules that read entities.
#[cfg(test)]
pub(crate) fn formatted(text: &str, entities: Vec<Value>) -> FormattedText {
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
        // The emoji is two UTF-16 units, so the link starts at 5, not 4.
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

    /// `offset + length` near `i64::MAX` used to overflow before any bounds
    /// check could see it.
    #[test]
    fn an_entity_whose_end_overflows_is_dropped() {
        let text = formatted(
            "short",
            vec![
                entity(i64::MAX, i64::MAX, json!({"@type": "textEntityTypeUrl"})),
                entity(1, i64::MAX, json!({"@type": "textEntityTypeUrl"})),
                entity(0, 5, json!({"@type": "textEntityTypeUrl"})),
            ],
        );
        let labels: Vec<String> = message_links(&text)
            .into_iter()
            .map(|link| link.label)
            .collect();
        assert_eq!(labels, vec!["short"]);
    }

    /// A span that starts or ends inside a surrogate pair would act on a
    /// replacement character: a different address, mention or command than
    /// the message holds. Those are dropped; a link whose target is its own
    /// field keeps the span only as the label it is read by.
    #[test]
    fn a_span_that_splits_a_character_never_becomes_a_payload() {
        // "😀" is units 0–1; each span below starts on its second half.
        let text = formatted(
            "😀x.example",
            vec![
                entity(1, 10, json!({"@type": "textEntityTypeUrl"})),
                entity(1, 2, json!({"@type": "textEntityTypeMention"})),
                entity(1, 2, json!({"@type": "textEntityTypeBotCommand"})),
                entity(
                    1,
                    10,
                    json!({"@type": "textEntityTypeTextUrl", "url": "https://x.example"}),
                ),
            ],
        );
        let links = message_links(&text);
        assert_eq!(links.len(), 1, "{links:?}");
        assert_eq!(
            links[0].action,
            LinkAction::Open("https://x.example".into())
        );
        assert!(links[0].label.ends_with("x.example"));
    }

    /// A browser drops tabs and line breaks wherever they are, so this link
    /// opens `t.me`, and is Telegram's — handed to TDLib without them.
    #[test]
    fn a_telegram_link_is_read_without_its_tabs_and_line_breaks() {
        for link in [
            "https://t.me\t/example",
            "t.m\ne/example",
            "https://t.me/ex\rample",
        ] {
            assert!(is_telegram_link(link), "{link:?}");
        }
        assert_eq!(
            normalized_telegram_link("https://t.me\t/example"),
            Some("https://t.me/example".into())
        );
        assert_eq!(
            normalized_telegram_link("t.m\ne/example"),
            Some("https://t.me/example".into())
        );
        // Removing them does not make a lookalike host Telegram's.
        assert!(!is_telegram_link("https://evil\t.example\\@t.me/x"));
        assert!(!is_telegram_link("https://not-t.me/x"));
    }

    /// The spoof the host exists to stop: a browser ends the authority of a
    /// web address at a backslash, so this opens `evil.example`, and a label
    /// reading `bank.example` must not be taken as saying where it goes.
    #[test]
    fn the_host_is_the_one_a_browser_opens() {
        let spoof = "https://evil.example\\@bank.example/";
        assert_eq!(link_host(spoof), "evil.example");
        assert!(!label_reveals_target("bank.example", spoof));
        assert!(!label_reveals_target("https://bank.example", spoof));
        // Any run of slashes and backslashes after a web scheme's colon.
        assert_eq!(link_host("https:/\\evil.example/x"), "evil.example");
        assert_eq!(link_host("HTTPS:\\\\evil.example"), "evil.example");
        assert!(!label_reveals_target(
            "https:/bank.example",
            "https:/\\evil.example"
        ));
        // A browser drops tabs and newlines before reading the address.
        assert_eq!(
            link_host("https://evil.exa\tmple\\@bank.example"),
            "evil.example"
        );
        // Ports, letter case and a trailing root dot do not change the host.
        assert_eq!(link_host("https://WWW.Bank.example:8443/x"), "Bank.example");
        assert_eq!(link_host("https://bank.example./x"), "bank.example");
        assert_eq!(link_host("http://[::1]:8080/x"), "[::1]");
        // What follows a colon is a port only when it is a number.
        assert_eq!(link_host("https://bank.example:x/"), "bank.example:x");
        assert!(label_reveals_target(
            "bank.example",
            "https://bank.example:443/"
        ));
        // Schemes with no authority keep what they had.
        assert_eq!(link_host("mailto:user@b.example"), "b.example");
        assert_eq!(link_host("tel:+15550100"), "tel:+15550100");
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
            // A browser opens these at evil.example.
            "https://evil.example\\@t.me/x",
            "evil.example\\@t.me/x",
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

    /// Each destination this client opens, read with the fields TDLib's
    /// schema gives it; one whose field naming the destination is empty
    /// opens nothing rather than an empty bot, invoice or page.
    #[test]
    fn every_supported_link_needs_the_field_that_names_its_destination() {
        let unsupported = |kind: &str| TelegramLink::Unsupported { kind: kind.into() };
        for (link, expected) in [
            (
                json!({"@type": "internalLinkTypeInvoice", "invoice_name": "shop"}),
                TelegramLink::Invoice {
                    name: "shop".into(),
                },
            ),
            (
                json!({"@type": "internalLinkTypeInvoice", "invoice_name": ""}),
                unsupported("internalLinkTypeInvoice"),
            ),
            (
                json!({
                    "@type": "internalLinkTypeWebApp",
                    "bot_username": "shopbot",
                    "web_app_short_name": "store",
                    "start_parameter": "ref1",
                }),
                TelegramLink::WebApp {
                    bot_username: "shopbot".into(),
                    short_name: "store".into(),
                    start_parameter: "ref1".into(),
                },
            ),
            (
                json!({"@type": "internalLinkTypeWebApp", "bot_username": "", "web_app_short_name": "store"}),
                unsupported("internalLinkTypeWebApp"),
            ),
            (
                json!({"@type": "internalLinkTypeWebApp", "bot_username": "shopbot", "web_app_short_name": ""}),
                unsupported("internalLinkTypeWebApp"),
            ),
            (
                json!({"@type": "internalLinkTypeMainWebApp", "bot_username": "shopbot", "start_parameter": "p"}),
                TelegramLink::MainWebApp {
                    bot_username: "shopbot".into(),
                    start_parameter: "p".into(),
                },
            ),
            (
                json!({"@type": "internalLinkTypeMainWebApp", "bot_username": ""}),
                unsupported("internalLinkTypeMainWebApp"),
            ),
            (
                json!({
                    "@type": "internalLinkTypeBotStart",
                    "bot_username": "helpbot",
                    "start_parameter": "go",
                    "autostart": true,
                }),
                TelegramLink::BotStart {
                    bot_username: "helpbot".into(),
                    start_parameter: "go".into(),
                    autostart: true,
                },
            ),
            (
                json!({"@type": "internalLinkTypeBotStart", "bot_username": "", "start_parameter": "go"}),
                unsupported("internalLinkTypeBotStart"),
            ),
            (
                json!({"@type": "internalLinkTypePremiumFeaturesPage", "referrer": ""}),
                TelegramLink::PremiumFeatures,
            ),
            (
                json!({
                    "@type": "internalLinkTypeInstantView",
                    "url": "https://t.me/iv?url=a",
                    "fallback_url": "https://a.example/",
                }),
                TelegramLink::InstantView {
                    url: "https://t.me/iv?url=a".into(),
                    fallback_url: "https://a.example/".into(),
                },
            ),
            (
                json!({"@type": "internalLinkTypeInstantView", "url": "", "fallback_url": "https://a.example/"}),
                unsupported("internalLinkTypeInstantView"),
            ),
        ] {
            assert_eq!(TelegramLink::parse(&link), expected, "{link}");
        }
    }

    /// Who decides on a join that was not granted at once, and whether an
    /// invite asks for a paid subscription the person does not already hold.
    #[test]
    fn a_join_that_waits_or_is_declined_is_said_as_such() {
        assert_eq!(
            ChatJoin::parse(&json!({
                "@type": "chatJoinResultGuardBotApprovalRequired",
                "bot_user_id": 5,
                "query_id": "7",
            })),
            ChatJoin::ApprovalRequired
        );
        assert_eq!(
            ChatJoin::parse(&json!({"@type": "chatJoinResultDeclined"})),
            ChatJoin::Declined
        );
        let subscribed = |can_reuse: bool| {
            ChatInvite::parse(&json!({
                "@type": "chatInviteLinkInfo",
                "type": {"@type": "inviteLinkChatTypeSupergroup"},
                "subscription_info": {
                    "@type": "chatInviteLinkSubscriptionInfo",
                    "can_reuse": can_reuse,
                    "form_id": "1",
                },
            }))
        };
        assert!(subscribed(false).requires_subscription);
        assert!(
            !subscribed(true).requires_subscription,
            "a subscription already paid for is reused, not asked for again"
        );
        assert_eq!(subscribed(true).kind, InviteChatKind::Group);
    }

    #[test]
    fn a_mention_by_id_names_a_person_and_an_entity_without_a_place_is_dropped() {
        let text = |entities: Value| FormattedText {
            text: "Ada and Bob".into(),
            entities,
        };
        let mention = |user_id: i64| {
            json!([{
                "offset": 0,
                "length": 3,
                "type": {"@type": "textEntityTypeMentionName", "user_id": user_id},
            }])
        };
        assert_eq!(
            message_links(&text(mention(42)))
                .into_iter()
                .map(|link| (link.label, link.action))
                .collect::<Vec<_>>(),
            [("Ada".to_owned(), LinkAction::MentionUser(42))]
        );
        assert!(message_links(&text(mention(0))).is_empty());
        // An entity TDLib gave no offset is nowhere, not at the start.
        assert!(message_links(&text(json!([{
            "length": 3,
            "type": {"@type": "textEntityTypeMention"},
        }])))
        .is_empty());
    }

    /// A Telegram link is opened as written when it carries its own scheme,
    /// and over HTTPS when it has none.
    #[test]
    fn a_telegram_link_keeps_its_scheme_or_gains_https() {
        for (written, opened) in [
            ("tg://resolve?domain=example", "tg://resolve?domain=example"),
            ("http://t.me/example", "http://t.me/example"),
            ("HTTPS://t.me/example", "HTTPS://t.me/example"),
            ("//t.me/example", "https://t.me/example"),
            ("t.me/example", "https://t.me/example"),
        ] {
            assert_eq!(
                normalized_telegram_link(written).as_deref(),
                Some(opened),
                "{written}"
            );
        }
        assert_eq!(normalized_telegram_link("https://example.com/"), None);
    }

    /// TDLib answers `tg://user?id=` as an unknown deep link; the person is
    /// read out of the link it hands back, and any other unknown link stays
    /// unsupported.
    #[test]
    fn a_user_link_names_the_person_tdlib_did_not_resolve() {
        assert_eq!(
            TelegramLink::parse(&json!({
                "@type": "internalLinkTypeUnknownDeepLink",
                "link": "tg://user?id=123456",
            })),
            TelegramLink::User { user_id: 123_456 }
        );
        assert!(matches!(
            TelegramLink::parse(&json!({
                "@type": "internalLinkTypeUnknownDeepLink",
                "link": "tg://something?id=5",
            })),
            TelegramLink::Unsupported { .. }
        ));
    }

    /// The shapes TDLib's own reading accepts, and the near misses it does
    /// not.
    #[test]
    fn a_user_link_is_read_as_tdlib_reads_it() {
        for (link, id) in [
            ("tg://user?id=42", 42),
            ("TG://USER?ID=42", 42),
            ("tg:user?id=42", 42),
            ("tg://user/?id=42", 42),
            ("tg://user?x=1&id=42&id=7", 42),
            ("tg://user?id=42#fragment", 42),
        ] {
            assert_eq!(link_user_id(link), Some(id), "{link}");
        }
        for link in [
            "tg://username?id=42",
            "tg://user",
            "tg://user#?id=42",
            "tg://user?id=",
            "tg://user?id=abc",
            "tg://user?id=-5",
            "tg://user?id=0",
            "https://t.me/user?id=42",
        ] {
            assert_eq!(link_user_id(link), None, "{link}");
        }
    }

    /// A place offers its map after whatever its text links to; a text
    /// message offers only its links; a place that is no point offers none.
    #[test]
    fn a_place_offers_its_map() {
        let message =
            |content: Value| Message::parse(&json!({"id": 5, "chat_id": 9, "content": content}));
        let venue = message(json!({
            "@type": "messageVenue",
            "venue": {
                "location": {"latitude": 51.5, "longitude": -0.125},
                "title": "Square",
                "address": "",
            },
        }));
        assert_eq!(
            message_activatables(&venue),
            vec![MessageLink {
                label: "Open in map".into(),
                action: LinkAction::Open(
                    "https://www.openstreetmap.org/?mlat=51.50000&mlon=-0.12500\
                     #map=17/51.50000/-0.12500"
                        .into()
                ),
            }]
        );
        let nowhere = message(json!({
            "@type": "messageLocation",
            "location": {"latitude": 123.0, "longitude": 0.0},
        }));
        assert!(message_activatables(&nowhere).is_empty());
        let text = message(json!({
            "@type": "messageText",
            "text": {
                "@type": "formattedText",
                "text": "see example.com",
                "entities": [entity(4, 11, json!({"@type": "textEntityTypeUrl"}))],
            },
        }));
        assert_eq!(message_activatables(&text).len(), 1);
    }

    /// A bio keeps its links, mentions, mail and phone numbers, but a
    /// command there has no chat to be sent to.
    #[test]
    fn a_bio_offers_its_links_but_not_its_commands() {
        let bio = formatted(
            "@news /start a@b.co",
            vec![
                entity(0, 5, json!({"@type": "textEntityTypeMention"})),
                entity(6, 6, json!({"@type": "textEntityTypeBotCommand"})),
                entity(13, 6, json!({"@type": "textEntityTypeEmailAddress"})),
            ],
        );
        let actions: Vec<LinkAction> = profile_links(&bio)
            .into_iter()
            .map(|link| link.action)
            .collect();
        assert_eq!(
            actions,
            vec![
                LinkAction::Mention("@news".into()),
                LinkAction::Email("a@b.co".into()),
            ]
        );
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
