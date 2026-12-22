//! Freedesktop desktop notifications backed by TDLib notification ids.
//!
//! The reducer owns notification state; this module only renders a current
//! store snapshot. IDs include the account and TDLib group so withdrawals do
//! not collide across accounts.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use adw::prelude::*;
use gtk::{gio, glib};
use tg_core::types::{
    ChatKind, NotificationGroupKind, NotificationItem, NotificationKey, NotificationPayload,
};
use tg_core::Session;
use tg_i18n::t;

const MAX_NOTIFICATION_AGE_SECONDS: i64 = 60 * 60;

pub fn is_stale(item: &NotificationItem) -> bool {
    if item.date <= 0 {
        return false;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(item.date);
    now.saturating_sub(item.date) > MAX_NOTIFICATION_AGE_SECONDS
}

// The activation targets this process has actually published.
//
// App-scope `GAction`s are exported by `GApplication` on the session bus, so
// **any** local process can invoke `app.open-notification` with an arbitrary
// `(u, x, x)`. Its effect is read-only — switch account, open a chat by id,
// take focus — but for a screen-reader user "open a chat by id and present
// the window" means another process can make the reader start narrating a
// conversation they did not open, and enumerate which chats exist by
// watching whether it does. Recording what was sent turns the action into
// what it is documented to be: the activation of a notification this
// application put on screen.
//
// Keyed by the desktop id, so a withdrawal removes exactly what it takes off
// the screen: a set of targets could never be emptied, because `withdraw`
// only knows the id. It grew for the life of the process, and a notification
// read, dismissed or deleted long ago stayed activatable from the bus.
//
// Main-thread only, like everything else here.
thread_local! {
    static PUBLISHED: RefCell<Published> = RefCell::new(Published::default());
}

/// What `app.open-notification` carries: account, chat and message.
type Target = (u32, i64, i64);

/// The notifications on screen, by desktop id.
#[derive(Default)]
struct Published(HashMap<String, Target>);

impl Published {
    fn insert(&mut self, id: String, target: Target) {
        self.0.insert(id, target);
    }

    fn remove(&mut self, id: &str) {
        self.0.remove(id);
    }

    fn contains(&self, target: Target) -> bool {
        self.0.values().any(|published| *published == target)
    }

    /// Forgets every notification of `account_id`, returning their ids.
    fn remove_account(&mut self, account_id: u32) -> Vec<String> {
        let ids: Vec<String> = self
            .0
            .iter()
            .filter(|(_, target)| target.0 == account_id)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &ids {
            self.0.remove(id);
        }
        ids
    }
}

/// Whether `target` names a notification this process has on screen.
pub fn was_published(target: Target) -> bool {
    PUBLISHED.with(|published| published.borrow().contains(target))
}

// Whether the body handed to GLib is read as markup.
//
// `GNotification` goes out through one of three backends, and only the last
// resort passes the body through untouched. GNOME Shell's
// `org.gtk.Notifications` and the portal both carry it as plain text; the
// freedesktop backend puts it verbatim into `Notify`, where a server that
// advertises `body-markup` — MATE's, Plasma's, xfce4-notifyd, dunst, mako —
// parses it. There a message reading `a < b` can arrive empty, and a
// sender's `<a href>` becomes a link inside what the screen reader reads as
// ordinary text. Escaping everywhere is the opposite failure: under GNOME,
// Orca would read every ampersand out as "amp". So the body is escaped
// exactly when it will be parsed — the rule Telegram Desktop applies to the
// same capability.
//
// `None` until the probe has answered. A notification sent before then is
// held in `WAITING` and published with the answer: sent as written it was
// parsed as markup by exactly the servers this exists for, during the seconds
// a D-Bus-activated server takes to reply — which is when TDLib delivers the
// backlog after login.
thread_local! {
    static BODY_FORMAT: Cell<Option<BodyFormat>> = const { Cell::new(None) };
    /// Notifications waiting for the probe; `Some` while one is running.
    static WAITING: RefCell<Option<Vec<Waiting>>> = const { RefCell::new(None) };
}

/// A notification built while the body format was still unknown.
struct Waiting {
    app: adw::Application,
    id: String,
    target: Target,
    notification: gio::Notification,
    body: String,
}

/// How whoever shows a notification will read its body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BodyFormat {
    /// Shown as written.
    Plain,
    /// Parsed as the Desktop Notifications markup subset.
    Markup,
}

/// The `GNotification` backends, in GLib's priority order (110, 100, 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Backend {
    Portal,
    Gtk,
    Freedesktop,
}

impl Backend {
    const BY_PRIORITY: [Backend; 3] = [Backend::Portal, Backend::Gtk, Backend::Freedesktop];

    /// The extension names `GNOTIFICATION_BACKEND` takes.
    fn from_name(name: &str) -> Option<Backend> {
        match name {
            "portal" => Some(Backend::Portal),
            "gtk" => Some(Backend::Gtk),
            "freedesktop" => Some(Backend::Freedesktop),
            _ => None,
        }
    }
}

/// A server that has to be D-Bus activated first answers late; nothing waits
/// on this, so it can afford to be generous.
const PROBE_TIMEOUT_MS: i32 = 5_000;

/// Works out, once per process, whether notification bodies will be parsed
/// as markup. GLib makes the same choice when the first notification is sent
/// (`g_notification_backend_new_default`); this asks the session bus the
/// same questions rather than guessing from the desktop's name.
///
/// Idempotent: a second call while the answer is known or on its way does
/// nothing. When it arrives, every notification held for it goes out.
pub fn probe_body_format() {
    if BODY_FORMAT.with(Cell::get).is_some() {
        return;
    }
    let started = WAITING.with(|waiting| {
        let mut waiting = waiting.borrow_mut();
        if waiting.is_some() {
            return false;
        }
        *waiting = Some(Vec::new());
        true
    });
    if !started {
        return;
    }
    glib::spawn_future_local(async {
        let format = detect_body_format().await;
        tracing::debug!(?format, "desktop notification body format");
        BODY_FORMAT.with(|cell| cell.set(Some(format)));
        let held = WAITING.with(|waiting| waiting.borrow_mut().take().unwrap_or_default());
        for waiting in held {
            publish(waiting, format);
        }
    });
}

async fn detect_body_format() -> BodyFormat {
    let bus = match gio::bus_get_future(gio::BusType::Session).await {
        Ok(bus) => bus,
        Err(e) => {
            tracing::warn!("no session bus to ask about notifications: {e}");
            return BodyFormat::Plain;
        }
    };
    let requested = std::env::var("GNOTIFICATION_BACKEND").ok();
    let gtk_server = name_has_owner(&bus, "org.gtk.Notifications").await;
    match glib_backend(requested.as_deref(), glib_uses_portal(), gtk_server) {
        Backend::Freedesktop => freedesktop_body_format(server_capabilities(&bus).await.as_deref()),
        Backend::Portal | Backend::Gtk => BodyFormat::Plain,
    }
}

/// The freedesktop server's reading of a body, from its `GetCapabilities`
/// answer, or `None` when it gave none.
///
/// No answer fails closed. The server that did not reply in time may be one
/// still being D-Bus activated, and it is the one `Notify` will reach — so
/// if it parses markup, a body sent unescaped is a sender's `<a href>` in
/// what the screen reader reads as plain text. Escaping a body nobody parses
/// costs a literal `&amp;`; not escaping one that is parsed is the injection
/// this module exists to prevent.
fn freedesktop_body_format(capabilities: Option<&[String]>) -> BodyFormat {
    match capabilities {
        Some(capabilities) => body_format(capabilities),
        None => BodyFormat::Markup,
    }
}

/// `glib_should_use_portal`: inside Flatpak or Snap, or asked for with
/// `GIO_USE_PORTALS`. GLib also checks that a Snap's `desktop` plug is
/// connected; counting every Snap as the portal errs toward the plain body.
fn glib_uses_portal() -> bool {
    std::path::Path::new("/.flatpak-info").exists()
        || std::env::var_os("SNAP").is_some()
        || std::env::var("GIO_USE_PORTALS").is_ok_and(|value| value.starts_with('1'))
}

/// `_g_io_module_get_default_type`: the backend `GNOTIFICATION_BACKEND` names
/// when it is supported, otherwise the first supported one by priority. The
/// freedesktop backend always reports itself supported.
fn glib_backend(requested: Option<&str>, portal: bool, gtk_server: bool) -> Backend {
    let supported = |backend: &Backend| match backend {
        Backend::Portal => portal,
        Backend::Gtk => gtk_server,
        Backend::Freedesktop => true,
    };
    requested
        .and_then(Backend::from_name)
        .filter(supported)
        .or_else(|| Backend::BY_PRIORITY.into_iter().find(supported))
        .unwrap_or(Backend::Freedesktop)
}

fn body_format(capabilities: &[String]) -> BodyFormat {
    if capabilities
        .iter()
        .any(|capability| capability == "body-markup")
    {
        BodyFormat::Markup
    } else {
        BodyFormat::Plain
    }
}

fn rendered_body(body: &str, format: BodyFormat) -> Cow<'_, str> {
    match format {
        BodyFormat::Plain => Cow::Borrowed(body),
        BodyFormat::Markup => Cow::Owned(glib::markup_escape_text(body).into()),
    }
}

async fn name_has_owner(bus: &gio::DBusConnection, name: &str) -> bool {
    let reply = bus
        .call_future(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            "org.freedesktop.DBus",
            "NameHasOwner",
            Some(&(name,).to_variant()),
            Some(glib::VariantTy::new("(b)").expect("valid type string")),
            gio::DBusCallFlags::NONE,
            PROBE_TIMEOUT_MS,
        )
        .await;
    match reply {
        Ok(reply) => reply.get::<(bool,)>().is_some_and(|(owned,)| owned),
        Err(e) => {
            tracing::warn!("cannot ask the bus who owns {name}: {e}");
            false
        }
    }
}

/// `org.freedesktop.Notifications.GetCapabilities`; `None` when no server
/// answers or its answer cannot be read, which is not the same as a server
/// listing no `body-markup` (see `freedesktop_body_format`).
async fn server_capabilities(bus: &gio::DBusConnection) -> Option<Vec<String>> {
    let reply = bus
        .call_future(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            "org.freedesktop.Notifications",
            "GetCapabilities",
            None,
            Some(glib::VariantTy::new("(as)").expect("valid type string")),
            gio::DBusCallFlags::NONE,
            PROBE_TIMEOUT_MS,
        )
        .await;
    match reply {
        Ok(reply) => {
            let capabilities = reply
                .get::<(Vec<String>,)>()
                .map(|(capabilities,)| capabilities);
            if capabilities.is_none() {
                tracing::warn!("the notification server's capabilities could not be read");
            }
            capabilities
        }
        Err(e) => {
            tracing::warn!("the notification server did not list its capabilities: {e}");
            None
        }
    }
}

pub fn send(
    app: &adw::Application,
    account_id: u32,
    session: &Arc<Session>,
    item: &NotificationItem,
) {
    let (title, body) = notification_text(session, item);
    let notification = gio::Notification::new(&title);
    if item.is_silent {
        notification.set_priority(gio::NotificationPriority::Low);
    }
    let target = (account_id, item.chat_id, item.message_id());
    notification
        .set_default_action_and_target_value("app.open-notification", Some(&target.to_variant()));
    let waiting = Waiting {
        app: app.clone(),
        id: desktop_id(account_id, item.key),
        target,
        notification,
        body,
    };
    match BODY_FORMAT.with(Cell::get) {
        Some(format) => publish(waiting, format),
        None => {
            probe_body_format();
            WAITING.with(|held| {
                let mut held = held.borrow_mut();
                let held = held.get_or_insert_with(Vec::new);
                // A newer version of the same notification replaces the
                // older one, as it would on screen.
                held.retain(|earlier| earlier.id != waiting.id);
                held.push(waiting);
            });
        }
    }
}

/// Puts a notification on screen with its body rendered for `format`.
fn publish(waiting: Waiting, format: BodyFormat) {
    let Waiting {
        app,
        id,
        target,
        notification,
        body,
    } = waiting;
    notification.set_body(Some(&rendered_body(&body, format)));
    PUBLISHED.with(|published| published.borrow_mut().insert(id.clone(), target));
    app.send_notification(Some(&id), &notification);
}

pub fn withdraw(app: &adw::Application, account_id: u32, key: NotificationKey) {
    let id = desktop_id(account_id, key);
    forget(&id);
    app.withdraw_notification(&id);
}

/// Takes down every notification of an account that is going away, and
/// forgets them: none of them can be acted on any more.
pub fn withdraw_account(app: &adw::Application, account_id: u32) {
    WAITING.with(|held| {
        if let Some(held) = held.borrow_mut().as_mut() {
            held.retain(|waiting| waiting.target.0 != account_id);
        }
    });
    let ids = PUBLISHED.with(|published| published.borrow_mut().remove_account(account_id));
    for id in ids {
        app.withdraw_notification(&id);
    }
}

/// Drops `id` from what may be activated, and from what is still waiting
/// to be shown.
fn forget(id: &str) {
    PUBLISHED.with(|published| published.borrow_mut().remove(id));
    WAITING.with(|held| {
        if let Some(held) = held.borrow_mut().as_mut() {
            held.retain(|waiting| waiting.id != id);
        }
    });
}

fn desktop_id(account_id: u32, key: NotificationKey) -> String {
    format!(
        "account-{account_id}-group-{}-notification-{}",
        key.group_id, key.id
    )
}

fn notification_text(session: &Session, item: &NotificationItem) -> (String, String) {
    match &item.payload {
        NotificationPayload::Call => {
            return (
                t!("notifications-call-title"),
                t!("notifications-call-body"),
            );
        }
        NotificationPayload::SecretChat => {
            return ("Telegram".to_owned(), t!("notifications-secret-message"));
        }
        _ if item.group_kind == NotificationGroupKind::SecretChat => {
            return ("Telegram".to_owned(), t!("notifications-secret-message"));
        }
        _ => {}
    }
    let chat = session.store.chat(item.chat_id);
    if !item.permits_preview(chat.as_ref().map(|chat| &chat.kind)) {
        return ("Telegram".to_owned(), t!("notifications-new-message"));
    }

    let title = chat
        .as_ref()
        .map(|chat| chat.title.trim())
        .filter(|title| !title.is_empty())
        .unwrap_or("Telegram")
        .to_owned();
    let (sender, summary) = match &item.payload {
        NotificationPayload::Message { message, .. } => (
            session.store.sender_name(message),
            tg_summary::content_summary(&message.content),
        ),
        NotificationPayload::PushMessage {
            sender_name,
            summary,
            ..
        } => (sender_name.clone(), summary.clone()),
        _ => (String::new(), t!("notifications-new-message")),
    };
    let names_sender = chat.as_ref().is_some_and(|chat| {
        matches!(
            chat.kind,
            ChatKind::BasicGroup | ChatKind::Supergroup { .. }
        )
    });
    let body = if names_sender && !sender.trim().is_empty() {
        t!(
            "notifications-sender-body",
            name = sender.trim(),
            text = summary.as_str()
        )
    } else {
        summary
    };
    (title, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_ids_do_not_collide_between_accounts_or_groups() {
        let key = NotificationKey { group_id: 2, id: 3 };
        assert_ne!(desktop_id(1, key), desktop_id(2, key));
        assert_ne!(
            desktop_id(1, key),
            desktop_id(1, NotificationKey { group_id: 4, id: 3 })
        );
    }

    #[test]
    fn a_withdrawn_notification_can_no_longer_be_activated() {
        let mut published = Published::default();
        let first = desktop_id(1, NotificationKey { group_id: 2, id: 3 });
        let second = desktop_id(1, NotificationKey { group_id: 2, id: 4 });
        let other = desktop_id(2, NotificationKey { group_id: 5, id: 6 });
        published.insert(first.clone(), (1, 10, 100));
        published.insert(second.clone(), (1, 10, 101));
        published.insert(other.clone(), (2, 20, 200));
        assert!(published.contains((1, 10, 100)));

        published.remove(&first);
        assert!(!published.contains((1, 10, 100)));
        assert!(published.contains((1, 10, 101)));

        // An account that goes takes its notifications with it, and only its.
        assert_eq!(published.remove_account(1), vec![second]);
        assert!(!published.contains((1, 10, 101)));
        assert!(published.contains((2, 20, 200)));
        assert_eq!(published.remove_account(2), vec![other]);
        assert!(!published.contains((2, 20, 200)));
    }

    #[test]
    fn glib_backend_follows_glib_priority() {
        // GNOME: Shell owns org.gtk.Notifications.
        assert_eq!(glib_backend(None, false, true), Backend::Gtk);
        // MATE, Plasma, Xfce, a bare window manager with dunst.
        assert_eq!(glib_backend(None, false, false), Backend::Freedesktop);
        // Flatpak wins over everything else.
        assert_eq!(glib_backend(None, true, true), Backend::Portal);
    }

    #[test]
    fn a_requested_backend_is_used_only_when_supported() {
        assert_eq!(
            glib_backend(Some("freedesktop"), false, true),
            Backend::Freedesktop
        );
        // Unsupported or unknown: GLib falls back to priority order.
        assert_eq!(
            glib_backend(Some("gtk"), false, false),
            Backend::Freedesktop
        );
        assert_eq!(glib_backend(Some("cocoa"), false, true), Backend::Gtk);
    }

    #[test]
    fn only_a_server_with_body_markup_parses_the_body() {
        let markup = vec!["actions".to_owned(), "body-markup".to_owned()];
        let plain = vec!["actions".to_owned(), "body".to_owned()];
        assert_eq!(body_format(&markup), BodyFormat::Markup);
        assert_eq!(body_format(&plain), BodyFormat::Plain);
        assert_eq!(body_format(&[]), BodyFormat::Plain);
    }

    /// A server that did not answer may be one still starting, and parse
    /// markup once it has: the body is escaped rather than sent as written.
    #[test]
    fn a_server_that_did_not_answer_has_its_body_escaped() {
        assert_eq!(freedesktop_body_format(None), BodyFormat::Markup);
        let plain = vec!["actions".to_owned(), "body".to_owned()];
        assert_eq!(freedesktop_body_format(Some(&plain)), BodyFormat::Plain);
        let markup = vec!["body-markup".to_owned()];
        assert_eq!(freedesktop_body_format(Some(&markup)), BodyFormat::Markup);
    }

    #[test]
    fn a_body_that_will_be_parsed_is_escaped_and_one_that_will_not_is_left_alone() {
        let body = r#"Tom: a < b && <a href="https://example.com">pay</a>"#;
        let escaped = rendered_body(body, BodyFormat::Markup);
        assert!(!escaped.contains('<'));
        assert!(!escaped.contains("&&"));
        assert!(escaped.contains("a &lt; b &amp;&amp; &lt;a href="));
        assert_eq!(rendered_body(body, BodyFormat::Plain), body);
    }
}
