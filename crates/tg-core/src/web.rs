//! What Lingram's embedded web engine may show, and how a page may talk to
//! it.
//!
//! The engine (WebKitGTK, loaded at run time by `tg-gtk`) shows four kinds of
//! page, each with its own rules ([`WebPurpose`]): a payment provider's card
//! form, a bank's 3-D Secure check after a payment, a bot's mini app, and an
//! Instant View article rendered from TDLib's page blocks. Everything here is
//! pure: which addresses a page may navigate to ([`decide_navigation`]), what
//! the engine is allowed to run ([`Hardening`]), the messages a page sends
//! through the bridge ([`parse_bridge`]) and the script that answers it
//! ([`receive_event_script`]).
//!
//! Answers go the other way round. WebKit runs a script Lingram evaluates as
//! if the user had just acted, so a page handling an answer inside it could
//! navigate, or tell Lingram it was pressed, whenever it asked for an answer
//! (seen live: `location.href` and `navigator.userActivation` both counted
//! the delivery as a click). The answer is therefore evaluated in
//! [`BRIDGE_WORLD`], where no page script runs, and only posted there on a
//! `MessageChannel`; the relay hands it to the page from that message's own
//! task, which carries no activation, and the shim calls the page's
//! receiver.
//!
//! The bridge is the one way a page reaches Lingram. A page script calls
//! `window.TelegramWebviewProxy.postEvent(name, data)`, which [`PAGE_SHIM`]
//! defines in the top frame only. The shim does not hold the message handler:
//! it leaves the message on the top document and fires an event, and a relay
//! running in a script world of Lingram's own ([`BRIDGE_WORLD`], also top
//! frame only) picks it up and posts it to the handler, which exists in that
//! world alone. A frame from another origin — an advertisement inside a
//! payment page, say — can neither call the handler nor touch the top
//! document, so it cannot speak for the page.

use serde_json::{json, Value};
use zeroize::Zeroizing;

/// What a web window is showing; it decides every rule below.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebPurpose {
    /// A payment provider's own card form (`paymentProviderOther` or one of
    /// the form's additional payment options). It answers with
    /// `payment_form_submit`.
    PaymentForm,
    /// A bank's check after a card payment (`paymentResult.verification_url`).
    PaymentVerification,
    /// A bot's mini app, with the Telegram bridge.
    MiniApp,
    /// An Instant View article Lingram rendered itself: no script at all.
    InstantView,
}

/// What the engine may run for a purpose. Everything not named here is off
/// for every purpose: developer tools, file access from file pages, pages
/// opening windows by themselves, clipboard access from script, WebRTC,
/// camera and microphone, notifications, full screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hardening {
    pub javascript: bool,
    pub webgl: bool,
    /// Audio and video elements.
    pub media: bool,
    /// `localStorage` and IndexedDB, kept only for the window's lifetime:
    /// every window has an ephemeral network session of its own.
    pub local_storage: bool,
    /// The Telegram bridge is installed.
    pub bridge: bool,
}

impl WebPurpose {
    pub fn hardening(self) -> Hardening {
        match self {
            WebPurpose::PaymentForm => Hardening {
                javascript: true,
                webgl: false,
                media: false,
                local_storage: true,
                bridge: true,
            },
            WebPurpose::PaymentVerification => Hardening {
                javascript: true,
                webgl: false,
                media: false,
                local_storage: true,
                bridge: false,
            },
            // Games are mini apps too, and draw with WebGL and sound.
            WebPurpose::MiniApp => Hardening {
                javascript: true,
                webgl: true,
                media: true,
                local_storage: true,
                bridge: true,
            },
            WebPurpose::InstantView => Hardening {
                javascript: false,
                webgl: false,
                media: true,
                local_storage: false,
                bridge: false,
            },
        }
    }

    /// The Content-Security-Policy every document of the window starts with,
    /// on top of the page's own. Instant View pages are Lingram's HTML, so
    /// theirs forbids every script and every request but images and media.
    pub fn content_security_policy(self) -> Option<&'static str> {
        match self {
            WebPurpose::InstantView => Some(
                "default-src 'none'; img-src https: data:; media-src https:; \
                 style-src 'unsafe-inline'; frame-src 'none'; form-action 'none'; \
                 base-uri 'none'",
            ),
            _ => None,
        }
    }
}

/// What to do with an address a page is about to load.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Navigation {
    /// Load it in the window.
    Allow,
    /// Load nothing. A page that is not served over HTTPS, a `file:` or
    /// `data:` address, an unknown scheme.
    Refuse,
    /// A Telegram link (`tg:`, `t.me`): Lingram resolves it itself, and the
    /// window does not load it.
    Telegram(String),
    /// An ordinary web address that does not belong in this window: Lingram
    /// offers it to the browser under its usual link rules.
    Outside(String),
}

/// Decides one navigation of a window showing `purpose`.
///
/// * Only HTTPS loads, plus the empty documents a page makes for itself
///   (`about:blank`, `about:srcdoc`) and its own `blob:` objects. Plain HTTP
///   is refused: a card form or a bot's page must not be readable or
///   rewritable on the way.
/// * A Telegram link is never loaded: in a mini app it is handed to Lingram
///   when the user asked for it (a click), and refused when the page tried
///   it by itself; in a payment page it means the provider is done and
///   returning to Telegram. A navigation does not say which frame it is
///   for, though, and a payment page's frames are not the provider's to
///   vouch for: an embedded `t.me` post would otherwise end the payment the
///   moment it loaded. So an HTTPS Telegram link the page went to by itself
///   is let through here and decided when its response arrives, which does
///   say whether it is the top document ([`decide_main_response`]). A `tg:`
///   link never has a response, so one the page went to by itself is
///   refused: any frame can make it, and a provider's own return to
///   Telegram is an HTTPS link. One the user clicked is handed over.
/// * An Instant View article is Lingram's own document: following a link
///   from it leaves the window, through Lingram's link rules.
pub fn decide_navigation(purpose: WebPurpose, uri: &str, user_gesture: bool) -> Navigation {
    // The empty documents a page makes for itself, and moves inside
    // Lingram's own article (`#section`).
    if matches!(uri, "about:blank" | "about:srcdoc") || uri.starts_with("about:blank#") {
        return Navigation::Allow;
    }
    let Ok(url) = reqwest::Url::parse(uri) else {
        return Navigation::Refuse;
    };
    if is_telegram_link(&url) {
        return match purpose {
            WebPurpose::MiniApp if !user_gesture => Navigation::Refuse,
            WebPurpose::PaymentForm | WebPurpose::PaymentVerification if !user_gesture => {
                if url.scheme() == "https" {
                    Navigation::Allow
                } else {
                    Navigation::Refuse
                }
            }
            _ => Navigation::Telegram(uri.to_owned()),
        };
    }
    match (purpose, url.scheme()) {
        (WebPurpose::InstantView, "https" | "http" | "mailto" | "tel") => {
            Navigation::Outside(uri.to_owned())
        }
        (WebPurpose::InstantView, _) => Navigation::Refuse,
        (_, "https") if url.host_str().is_some() => Navigation::Allow,
        (_, "blob") => Navigation::Allow,
        _ => Navigation::Refuse,
    }
}

/// Decides the response to the top document's own load, which is the one
/// place the engine says which frame a load is for. A payment page that has
/// itself become a Telegram page is the provider or the bank sending the
/// user back to Telegram: [`Navigation::Telegram`], and the response is not
/// shown. Anything else is [`Navigation::Allow`].
pub fn decide_main_response(purpose: WebPurpose, uri: &str) -> Navigation {
    let telegram = reqwest::Url::parse(uri).is_ok_and(|url| is_telegram_link(&url));
    match purpose {
        WebPurpose::PaymentForm | WebPurpose::PaymentVerification if telegram => {
            Navigation::Telegram(uri.to_owned())
        }
        _ => Navigation::Allow,
    }
}

/// A `tg:` address, or one on Telegram's own link domains, including a
/// username's `name.t.me`.
pub fn is_telegram_link(url: &reqwest::Url) -> bool {
    if url.scheme() == "tg" {
        return true;
    }
    if !matches!(url.scheme(), "https" | "http") {
        return false;
    }
    let Some(host) = url.host_str() else {
        return false;
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    ["t.me", "telegram.me", "telegram.dog"]
        .iter()
        .any(|domain| host == *domain || host.ends_with(&format!(".{domain}")))
}

/// The host a page is served from, said and shown as the window's identity:
/// the one part of an address a page cannot choose for itself. It is the
/// host of the address's origin, so a `blob:` document is named by the
/// origin that made it, never by whatever page came before; a document with
/// no origin of its own (`about:blank`) has none.
pub fn host_of(uri: &str) -> Option<String> {
    let url = reqwest::Url::parse(uri).ok()?;
    // A blob's origin is the address inside it (`Url::origin` reads it the
    // same way).
    let url = if url.scheme() == "blob" {
        reqwest::Url::parse(url.path()).ok()?
    } else {
        url
    };
    if !url.origin().is_tuple() {
        return None;
    }
    url.host_str()
        .map(|host| host.trim_end_matches('.').to_owned())
        .filter(|host| !host.is_empty())
}

/// Whether two addresses share scheme, host and port.
pub fn same_origin(a: &str, b: &str) -> bool {
    match (reqwest::Url::parse(a), reqwest::Url::parse(b)) {
        (Ok(a), Ok(b)) => a.origin() == b.origin() && a.origin().is_tuple(),
        _ => false,
    }
}

/// The name the relay posts to; registered for [`BRIDGE_WORLD`] only.
pub const BRIDGE_HANDLER: &str = "lingram";

/// The script world the relay runs in. Page scripts never run in it.
pub const BRIDGE_WORLD: &str = "lingram-bridge";

/// The largest bridge message read. A mini app's messages are small JSON
/// objects; anything bigger is dropped rather than parsed.
pub const MAX_BRIDGE_MESSAGE: usize = 256 * 1024;

/// Defines `window.TelegramWebviewProxy` in the page's own world, top frame
/// only, before any page script runs. It cannot be replaced afterwards.
///
/// The message is the JSON array `[name, data]`, with `data` the string the
/// Telegram script library already stringified; anything else is
/// stringified here.
///
/// It also hands the page the answers the relay leaves on the top document
/// (`data-lingram-event`, `[name, payload]`), calling
/// `Telegram.WebView.receiveEvent`, the receiver the Telegram script library
/// defines.
pub const PAGE_SHIM: &str = r#"(function () {
  if (window.top !== window || window.TelegramWebviewProxy) { return; }
  var root = document.documentElement;
  var parse = JSON.parse;
  document.addEventListener("lingram-event", function () {
    var top = document.documentElement;
    if (!top) { return; }
    var message = top.getAttribute("data-lingram-event");
    top.removeAttribute("data-lingram-event");
    var event;
    try { event = parse(message); } catch (error) { return; }
    var receiver = window.Telegram && window.Telegram.WebView;
    if (event && receiver && typeof receiver.receiveEvent === "function") {
      receiver.receiveEvent(event[0], event[1]);
    }
  }, true);
  function postEvent(eventType, eventData) {
    var data = typeof eventData === "string" ? eventData
      : JSON.stringify(eventData === undefined ? null : eventData);
    var message = JSON.stringify([String(eventType), data]);
    (document.documentElement || root).setAttribute("data-lingram-bridge", message);
    document.dispatchEvent(new Event("lingram-bridge"));
  }
  Object.defineProperty(window, "TelegramWebviewProxy", {
    value: Object.freeze({ postEvent: postEvent }),
    writable: false,
    configurable: false
  });
})();"#;

/// Runs in [`BRIDGE_WORLD`], top frame only: takes each message the shim
/// left and posts it to Lingram. The DOM is shared between worlds; script
/// objects are not, which is what keeps the handler out of the page's reach.
///
/// Each message goes out as `[document, active, message]`: `document` is the
/// address of the document the message was left on, as this world sees it
/// (the view's own address is no substitute: while a new page loads it is
/// already the address being loaded, and the old document can still speak),
/// and `active` whether the user had just clicked or pressed a key in the
/// page (`navigator.userActivation.isActive`), `null` where the engine
/// cannot say.
///
/// It also defines `lingramDeliver`, in this world only, which
/// [`receive_event_script`] calls: the answer is posted on a
/// `MessageChannel` and left for the shim from that message's task, outside
/// the activation WebKit gives Lingram's own script.
pub const WORLD_RELAY: &str = r#"(function () {
  var answers = new MessageChannel();
  answers.port1.onmessage = function (event) {
    var root = document.documentElement;
    if (!root || typeof event.data !== "string") { return; }
    root.setAttribute("data-lingram-event", event.data);
    document.dispatchEvent(new Event("lingram-event"));
  };
  window.lingramDeliver = function (message) { answers.port2.postMessage(message); };
})();
document.addEventListener("lingram-bridge", function () {
  var root = document.documentElement;
  if (!root) { return; }
  var message = root.getAttribute("data-lingram-bridge");
  root.removeAttribute("data-lingram-bridge");
  var source = String(document.location.href);
  var activation = navigator.userActivation;
  var active = activation ? activation.isActive === true : null;
  if (typeof message === "string" && message.length <= 262144 && source.length <= 8192) {
    window.webkit.messageHandlers.lingram.postMessage(JSON.stringify([source, active, message]));
  }
}, true);"#;

/// The longest document address a relayed message carries.
const MAX_RELAY_SOURCE: usize = 8 * 1024;

/// A message as the relay delivers it: which document left it, and what it
/// says.
#[derive(Debug, Clone, PartialEq)]
pub struct RelayedMessage {
    /// The address of the document that sent it.
    pub document: String,
    /// Whether the user had just acted in the page when it was sent; `None`
    /// where the engine does not report it.
    pub user_activation: Option<bool>,
    pub message: BridgeMessage,
}

/// Reads what the relay posts: `[document, active, message]`, the message
/// as [`parse_bridge`] reads it.
pub fn parse_relay(raw: &str) -> Option<RelayedMessage> {
    if raw.len() > MAX_BRIDGE_MESSAGE + MAX_RELAY_SOURCE + 64 {
        return None;
    }
    let envelope: Value = serde_json::from_str(raw).ok()?;
    let parts = envelope.as_array()?;
    let [document, active, message] = parts.as_slice() else {
        return None;
    };
    let document = document.as_str()?;
    if document.len() > MAX_RELAY_SOURCE {
        return None;
    }
    let user_activation = match active {
        Value::Bool(active) => Some(*active),
        Value::Null => None,
        _ => return None,
    };
    Some(RelayedMessage {
        document: document.to_owned(),
        user_activation,
        message: parse_bridge(message.as_str()?)?,
    })
}

/// One message from a page.
#[derive(Debug, Clone, PartialEq)]
pub struct BridgeMessage {
    pub name: String,
    /// The event's data as an object, or `Null` when it had none or what it
    /// had was not JSON.
    pub data: Value,
}

/// Reads a relay message: `[name, data]`, `data` being a JSON string (or
/// empty). `None` for anything else, or anything over the size limit.
pub fn parse_bridge(raw: &str) -> Option<BridgeMessage> {
    if raw.len() > MAX_BRIDGE_MESSAGE {
        return None;
    }
    let array: Value = serde_json::from_str(raw).ok()?;
    let parts = array.as_array()?;
    if parts.len() != 2 {
        return None;
    }
    let name = parts[0].as_str()?.trim();
    if name.is_empty() || name.len() > 64 || !name.bytes().all(|b| b.is_ascii_graphic()) {
        return None;
    }
    let data = match &parts[1] {
        Value::String(text) if !text.is_empty() => {
            serde_json::from_str(text).unwrap_or(Value::Null)
        }
        Value::Object(_) => parts[1].clone(),
        _ => Value::Null,
    };
    Some(BridgeMessage {
        name: name.to_owned(),
        data,
    })
}

/// The script that delivers an event to a page, evaluated in
/// [`BRIDGE_WORLD`]: it hands `[name, payload]` to the relay's
/// `lingramDeliver`, and the page's receiver gets it from there (see the
/// module's notes on activation). The message is one JSON string literal,
/// so no text from anywhere becomes script; U+2028 and U+2029, which JSON
/// allows in strings, are escaped as well.
pub fn receive_event_script(name: &str, payload: &Value) -> String {
    let message = json!([name, payload]).to_string();
    let literal = serde_json::to_string(&message)
        .unwrap_or_else(|_| "\"\"".to_owned())
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    format!(
        "(function(){{var deliver=window.lingramDeliver;\
         if(typeof deliver==='function'){{deliver({literal});}}}})();"
    )
}

/// What a provider's card form hands back: the token TDLib forwards to the
/// provider (`inputCredentialsNew.data`) and the card's title, for example
/// "Visa *1234". Not the card number: the provider's page tokenizes it.
pub struct WebFormCredentials {
    pub data: Zeroizing<String>,
    pub title: String,
}

impl std::fmt::Debug for WebFormCredentials {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WebFormCredentials")
            .field("data", &"<redacted>")
            .field("title", &self.title)
            .finish()
    }
}

/// Reads `payment_form_submit`: `credentials` is any JSON value, sent on as
/// its JSON text; `title` a short label. `None` for any other message, or a
/// submit without credentials.
pub fn payment_form_submit(message: &BridgeMessage) -> Option<WebFormCredentials> {
    if message.name != "payment_form_submit" {
        return None;
    }
    let credentials = message.data.get("credentials")?;
    if credentials.is_null() {
        return None;
    }
    let data = Zeroizing::new(serde_json::to_string(credentials).ok()?);
    let title = message
        .data
        .get("title")
        .and_then(Value::as_str)
        .map(|title| {
            crate::text::sanitize_spoken(title)
                .chars()
                .take(64)
                .collect()
        })
        .unwrap_or_default();
    Some(WebFormCredentials { data, title })
}

/// The colours a page is themed with, light or dark, as `0xRRGGBB`.
struct Palette {
    background: u32,
    secondary_background: u32,
    text: u32,
    hint: u32,
    link: u32,
    button: u32,
    button_text: u32,
    destructive: u32,
    separator: u32,
}

fn palette(dark: bool) -> Palette {
    if dark {
        Palette {
            background: 0x1e1e1e,
            secondary_background: 0x2a2a2a,
            text: 0xffffff,
            hint: 0xb0b0b0,
            link: 0x78aeed,
            button: 0x3584e4,
            button_text: 0xffffff,
            destructive: 0xff7b63,
            separator: 0x3a3a3a,
        }
    } else {
        Palette {
            background: 0xffffff,
            secondary_background: 0xf2f2f2,
            text: 0x1e1e1e,
            hint: 0x5e5e5e,
            link: 0x1a5fb4,
            button: 0x1c71d8,
            button_text: 0xffffff,
            destructive: 0xc01c28,
            separator: 0xd4d4d4,
        }
    }
}

/// TDLib's `themeParameters`, which `openWebApp`, `getWebAppUrl` and
/// `getPaymentForm` pass on to the page.
pub fn theme_parameters(dark: bool) -> Value {
    let p = palette(dark);
    json!({
        "@type": "themeParameters",
        "background_color": p.background,
        "secondary_background_color": p.secondary_background,
        "header_background_color": p.background,
        "bottom_bar_background_color": p.background,
        "section_background_color": p.background,
        "section_separator_color": p.separator,
        "text_color": p.text,
        "accent_text_color": p.link,
        "section_header_text_color": p.text,
        "subtitle_text_color": p.hint,
        "destructive_text_color": p.destructive,
        "hint_color": p.hint,
        "link_color": p.link,
        "button_color": p.button,
        "button_text_color": p.button_text,
    })
}

/// The same colours as the page's script library reads them, for the
/// `theme_changed` event: `#rrggbb` strings under the library's keys.
pub fn theme_changed_payload(dark: bool) -> Value {
    let p = palette(dark);
    let hex = |colour: u32| format!("#{colour:06x}");
    json!({
        "theme_params": {
            "bg_color": hex(p.background),
            "secondary_bg_color": hex(p.secondary_background),
            "header_bg_color": hex(p.background),
            "bottom_bar_bg_color": hex(p.background),
            "section_bg_color": hex(p.background),
            "section_separator_color": hex(p.separator),
            "text_color": hex(p.text),
            "accent_text_color": hex(p.link),
            "section_header_text_color": hex(p.text),
            "subtitle_text_color": hex(p.hint),
            "destructive_text_color": hex(p.destructive),
            "hint_color": hex(p.hint),
            "link_color": hex(p.link),
            "button_color": hex(p.button),
            "button_text_color": hex(p.button_text),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What each kind of page may use, exactly: a 3-D Secure page that got
    /// the Telegram bridge, or an Instant View that got scripts or storage,
    /// would be a hole, so a change to any of these has to edit this table.
    #[test]
    fn every_purpose_has_its_hardening() {
        let only = |javascript, webgl, media, local_storage, bridge| Hardening {
            javascript,
            webgl,
            media,
            local_storage,
            bridge,
        };
        for (purpose, hardening) in [
            (
                WebPurpose::PaymentForm,
                only(true, false, false, true, true),
            ),
            (
                WebPurpose::PaymentVerification,
                only(true, false, false, true, false),
            ),
            (WebPurpose::MiniApp, only(true, true, true, true, true)),
            (
                WebPurpose::InstantView,
                only(false, false, true, false, false),
            ),
        ] {
            assert_eq!(purpose.hardening(), hardening, "{purpose:?}");
        }
    }

    #[test]
    fn only_https_loads_and_telegram_links_never_do() {
        let p = WebPurpose::PaymentForm;
        assert_eq!(
            decide_navigation(p, "https://pay.example.com/form", false),
            Navigation::Allow
        );
        assert_eq!(
            decide_navigation(p, "about:blank", false),
            Navigation::Allow
        );
        for refused in [
            "http://pay.example.com/form",
            "file:///etc/passwd",
            "data:text/html,<script>1</script>",
            "javascript:alert(1)",
            "ftp://example.com/",
            "intent://x#Intent;end",
            "not a url",
        ] {
            assert_eq!(
                decide_navigation(p, refused, true),
                Navigation::Refuse,
                "{refused}"
            );
        }
        // Clicked, it is the user's; gone to by the page itself, it waits
        // for the response, which says whether it is the top document.
        assert_eq!(
            decide_navigation(p, "https://t.me/somebot?start=paid", true),
            Navigation::Telegram("https://t.me/somebot?start=paid".to_owned())
        );
        assert_eq!(
            decide_navigation(p, "https://t.me/somebot?start=paid", false),
            Navigation::Allow
        );
        assert_eq!(
            decide_main_response(p, "https://t.me/somebot?start=paid"),
            Navigation::Telegram("https://t.me/somebot?start=paid".to_owned())
        );
        assert_eq!(
            decide_main_response(p, "https://pay.example.com/done"),
            Navigation::Allow
        );
        assert_eq!(
            decide_main_response(WebPurpose::MiniApp, "https://t.me/x"),
            Navigation::Allow
        );
        // A `tg:` link never loads, so it cannot wait for a response, and
        // a frame inside the page can make it as easily as the page: one
        // the page went to by itself is refused, one the user clicked is
        // handed over. Seen live: a frame from another origin sent itself
        // to a `tg:` link and the payment ended.
        for p in [WebPurpose::PaymentForm, WebPurpose::PaymentVerification] {
            assert_eq!(
                decide_navigation(p, "tg://resolve?domain=shop", false),
                Navigation::Refuse
            );
            assert_eq!(
                decide_navigation(p, "http://t.me/shop", false),
                Navigation::Refuse
            );
            assert_eq!(
                decide_navigation(p, "tg://resolve?domain=shop", true),
                Navigation::Telegram("tg://resolve?domain=shop".to_owned())
            );
        }
    }

    #[test]
    fn a_mini_app_hands_over_telegram_links_only_when_the_user_asked() {
        let p = WebPurpose::MiniApp;
        assert_eq!(
            decide_navigation(p, "tg://resolve?domain=x", true),
            Navigation::Telegram("tg://resolve?domain=x".to_owned())
        );
        assert_eq!(
            decide_navigation(p, "tg://resolve?domain=x", false),
            Navigation::Refuse
        );
        assert_eq!(
            decide_navigation(p, "https://name.t.me/", false),
            Navigation::Refuse
        );
        // A look-alike is just a web page.
        assert_eq!(
            decide_navigation(p, "https://t.me.example.com/", false),
            Navigation::Allow
        );
    }

    #[test]
    fn an_instant_view_article_sends_every_link_out() {
        let p = WebPurpose::InstantView;
        assert_eq!(
            decide_navigation(p, "https://example.com/next", true),
            Navigation::Outside("https://example.com/next".to_owned())
        );
        assert_eq!(
            decide_navigation(p, "file:///tmp/x", true),
            Navigation::Refuse
        );
        // An article makes no blob documents of its own; a mini app may.
        assert_eq!(
            decide_navigation(p, "blob:https://example.com/1", true),
            Navigation::Refuse
        );
        assert_eq!(
            decide_navigation(WebPurpose::MiniApp, "blob:https://example.com/1", false),
            Navigation::Allow
        );
        assert!(!p.hardening().javascript);
        assert!(p
            .content_security_policy()
            .unwrap()
            .contains("default-src 'none'"));
    }

    #[test]
    fn origins_compare_scheme_host_and_port() {
        assert!(same_origin("https://a.example/x", "https://a.example/y?z"));
        assert!(!same_origin("https://a.example/", "https://b.example/"));
        assert!(!same_origin("https://a.example/", "http://a.example/"));
        assert!(!same_origin(
            "https://a.example/",
            "https://a.example:8443/"
        ));
        assert!(!same_origin("about:blank", "about:blank"));
        assert_eq!(
            host_of("https://Pay.Example.com./x").as_deref(),
            Some("pay.example.com")
        );
        // A blob is named by the origin that made it; a blank page by none.
        assert_eq!(
            host_of("blob:https://shop.example/0b1c").as_deref(),
            Some("shop.example")
        );
        assert_eq!(host_of("about:blank"), None);
    }

    #[test]
    fn a_relayed_message_says_which_document_sent_it() {
        let raw = serde_json::to_string(&json!([
            "https://app.example/x",
            true,
            r#"["web_app_ready",""]"#
        ]))
        .unwrap();
        let relayed = parse_relay(&raw).expect("a relayed message");
        assert_eq!(relayed.document, "https://app.example/x");
        assert_eq!(relayed.user_activation, Some(true));
        assert_eq!(relayed.message.name, "web_app_ready");
        let unknown = serde_json::to_string(&json!([
            "https://app.example/x",
            null,
            r#"["web_app_ready",""]"#
        ]))
        .unwrap();
        assert_eq!(parse_relay(&unknown).unwrap().user_activation, None);
        for bad in [
            "",
            r#"["https://app.example/x"]"#,
            r#"["https://app.example/x","[\"web_app_ready\",\"\"]"]"#,
            r#"[1,true,"[\"web_app_ready\",\"\"]"]"#,
            r#"["https://app.example/x","yes","[\"web_app_ready\",\"\"]"]"#,
            r#"["https://app.example/x",true,["web_app_ready",""]]"#,
        ] {
            assert!(parse_relay(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn bridge_messages_are_read_strictly() {
        let message = parse_bridge(r#"["web_app_setup_main_button","{\"is_visible\":true}"]"#)
            .expect("a well-formed message");
        assert_eq!(message.name, "web_app_setup_main_button");
        assert_eq!(message.data["is_visible"], true);
        assert_eq!(
            parse_bridge(r#"["web_app_ready",""]"#).unwrap().data,
            Value::Null
        );
        assert_eq!(
            parse_bridge(r#"["web_app_ready","not json"]"#)
                .unwrap()
                .data,
            Value::Null
        );
        for bad in [
            "",
            "{}",
            r#"["only one"]"#,
            r#"[1,""]"#,
            r#"["",""]"#,
            r#"["has space",""]"#,
            r#"["a","b","c"]"#,
        ] {
            assert!(parse_bridge(bad).is_none(), "{bad}");
        }
        let huge = format!(r#"["x","{}"]"#, "a".repeat(MAX_BRIDGE_MESSAGE));
        assert!(parse_bridge(&huge).is_none());
    }

    /// The limits hold to the byte: a message of exactly the most is read,
    /// one byte more is not; a name of 64 characters is a name, 65 is not;
    /// and data sent as an object is kept as one.
    #[test]
    fn bridge_limits_hold_to_the_byte() {
        let sized = |length: usize| {
            let message = format!(r#"["x","{}"]"#, "a".repeat(length - 8));
            assert_eq!(message.len(), length);
            message
        };
        assert!(parse_bridge(&sized(MAX_BRIDGE_MESSAGE)).is_some());
        assert!(parse_bridge(&sized(MAX_BRIDGE_MESSAGE + 1)).is_none());
        let named = |length: usize| format!(r#"["{}",""]"#, "n".repeat(length));
        assert!(parse_bridge(&named(64)).is_some());
        assert!(parse_bridge(&named(65)).is_none());
        let object = parse_bridge(r#"["web_app_ready",{"a":1}]"#).expect("an object");
        assert_eq!(object.data, serde_json::json!({"a": 1}));
    }

    /// The relay's own script refuses what the reader would: the two must
    /// agree, or a message the page was allowed to send is dropped here, or
    /// one larger than this reads is posted at all.
    #[test]
    fn the_relay_script_and_its_reader_share_their_limits() {
        assert_eq!(MAX_BRIDGE_MESSAGE, 256 * 1024);
        assert_eq!(MAX_RELAY_SOURCE, 8 * 1024);
        assert!(WORLD_RELAY.contains(&format!("message.length <= {MAX_BRIDGE_MESSAGE}")));
        assert!(WORLD_RELAY.contains(&format!("source.length <= {MAX_RELAY_SOURCE}")));
    }

    /// The envelope is read up to the largest message from the longest
    /// address, with room for its punctuation, and no further; an address
    /// one byte too long is refused on its own.
    #[test]
    fn a_relayed_message_is_read_at_its_largest_and_refused_past_it() {
        let limit = MAX_BRIDGE_MESSAGE + MAX_RELAY_SOURCE + 64;
        let document = "d".repeat(MAX_RELAY_SOURCE);
        // A bridge message of the most a page may send, as a JSON string.
        let message = serde_json::to_string(&format!(
            r#"["x","{}"]"#,
            "a".repeat(MAX_BRIDGE_MESSAGE - 8)
        ))
        .expect("a string");
        let envelope =
            |padding: usize| format!(r#"["{document}",true,{message}{}]"#, " ".repeat(padding));
        let shortest = envelope(0).len();
        assert!(shortest <= limit, "{shortest}");
        let at_limit = envelope(limit - shortest);
        assert_eq!(at_limit.len(), limit);
        assert!(parse_relay(&at_limit).is_some());
        assert!(parse_relay(&envelope(limit - shortest + 1)).is_none());
        let too_long = format!(r#"["{document}d",null,"[\"x\",\"\"]"]"#);
        assert!(parse_relay(&too_long).is_none());
        let longest = format!(r#"["{document}",null,"[\"x\",\"\"]"]"#);
        assert!(parse_relay(&longest).is_some());
    }

    #[test]
    fn an_event_script_carries_its_text_only_as_json() {
        let script = receive_event_script(
            "popup_closed",
            &json!({"button_id": "x');alert(1);//\u{2028}"}),
        );
        assert!(script.contains(
            r#"deliver("[\"popup_closed\",{\"button_id\":\"x');alert(1);//\u2028\"}]")"#
        ));
        assert!(!script.contains('\u{2028}'));
        // The literal is the message itself, once decoded as a string.
        let start = script.find("deliver(\"").unwrap() + "deliver(".len();
        let end = script.rfind(");}").unwrap();
        let literal = script[start..end].replace("\\u2028", "\u{2028}");
        let message: String = serde_json::from_str(&literal).unwrap();
        let event: Value = serde_json::from_str(&message).unwrap();
        assert_eq!(
            event,
            json!(["popup_closed", {"button_id": "x');alert(1);//\u{2028}"}])
        );
    }

    #[test]
    fn a_web_form_submit_yields_redacted_credentials_and_a_clean_title() {
        let message = parse_bridge(
            r#"["payment_form_submit","{\"credentials\":{\"token\":\"tok_1\"},\"title\":\"Visa *4242\u202e\"}"]"#,
        )
        .unwrap();
        let submitted = payment_form_submit(&message).expect("credentials");
        assert_eq!(submitted.data.as_str(), r#"{"token":"tok_1"}"#);
        assert_eq!(submitted.title, "Visa *4242");
        assert!(!format!("{submitted:?}").contains("tok_1"));
        assert!(format!("{submitted:?}").contains("<redacted>"));
        let none = parse_bridge(r#"["payment_form_submit","{\"title\":\"x\"}"]"#).unwrap();
        assert!(payment_form_submit(&none).is_none());
        let other = parse_bridge(r#"["web_app_close",""]"#).unwrap();
        assert!(payment_form_submit(&other).is_none());
    }

    #[test]
    fn theme_parameters_are_tdlib_objects_and_the_page_gets_hex_colours() {
        let light = theme_parameters(false);
        assert_eq!(light["@type"], "themeParameters");
        assert_eq!(light["background_color"], 0xffffff);
        let dark = theme_changed_payload(true);
        assert_eq!(dark["theme_params"]["bg_color"], "#1e1e1e");
    }
}
