//! Bots' mini apps, inside Lingram.
//!
//! A mini app is a web page in Lingram's web window ([`WebWindow`]) that
//! talks to Lingram through the Telegram bridge. What it asks for is decided
//! by `tg_core::mini_app`; this module carries it out. The buttons an app
//! draws at its bottom — its main button, a second one, a settings button —
//! are real GTK buttons under the page, named by the app's own text, so they
//! are reached with Tab and read like any other button. Its back button is
//! the window's Back, `Alt+Left` and `Escape`.
//!
//! What can reach the user or someone else asks first: opening the app (once
//! per bot in a run of Lingram), letting the bot message the account,
//! sharing the phone number, paying an invoice, and leaving an app that asked
//! to be confirmed. Clipboard reading, location, sensors, biometry and
//! storage on this device are answered "no" ([`tg_core::mini_app`]).

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use serde_json::Value;
use tg_core::mini_app::{
    self, ButtonSetup, MiniAppLaunch, MiniAppRequest, MissingFeature, Popup, PopupButtonKind,
};
use tg_core::session::{PhoneShare, WebAppPage};
use tg_core::types::{ChatId, MessageTopic, UserId};
use tg_core::web::{parse_relay, receive_event_script, same_origin, WebPurpose};
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::web_window::{WebWindow, WebWindowConfig};

/// Where a mini app is opened from, and what Lingram needs to go on.
#[derive(Clone)]
pub(crate) struct MiniAppHost {
    pub parent: gtk::Window,
    pub session: Arc<Session>,
    pub announcer: Announcer,
    /// Follows a Telegram link the app sent the user to.
    pub open_telegram_link: Rc<dyn Fn(String)>,
    /// Tells the surface behind a modal window is up, for its Escape ladder.
    pub set_modal: Rc<dyn Fn(bool)>,
    /// Puts focus back where the app was opened from.
    pub restore_focus: Rc<dyn Fn()>,
}

/// How the app is to be opened.
pub(crate) enum MiniAppSource {
    /// An inline button's app in a chat (`openWebApp`).
    InlineButton {
        chat_id: ChatId,
        url: String,
        topic: Option<MessageTopic>,
    },
    /// A reply keyboard button's app (`getWebAppUrl`), which may answer with
    /// data sent as the button's message.
    KeyboardButton { url: String, button_text: String },
    /// An app already resolved, from a link. Its opener has asked for the
    /// user's consent before resolving it (`ensure_consent`), or Telegram
    /// said none was needed, so it is not asked again.
    Page(WebAppPage),
}

thread_local! {
    /// Bots whose app the user agreed to open in this run of Lingram.
    static CONSENTED: RefCell<HashSet<UserId>> = RefCell::new(HashSet::new());
}

fn bot_name(host: &MiniAppHost, bot_user_id: UserId) -> String {
    host.session
        .store
        .user(bot_user_id)
        .map(|user| tg_core::text::sanitize_spoken(&user.full_name()))
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| t!("web-app-unknown-bot"))
}

/// Asks whether to open the bot's mini app, the first time in this run, and
/// remembers a yes. Called before anything is asked of the server for the
/// app, so a refused app has not been launched.
pub(crate) async fn ensure_consent(host: &MiniAppHost, bot_user_id: UserId) -> bool {
    if CONSENTED.with(|set| set.borrow().contains(&bot_user_id)) {
        return true;
    }
    (host.set_modal)(true);
    let agreed = confirm_open(&host.parent, &bot_name(host, bot_user_id)).await;
    (host.set_modal)(false);
    if agreed {
        CONSENTED.with(|set| set.borrow_mut().insert(bot_user_id));
    } else {
        (host.restore_focus)();
    }
    agreed
}

/// Opens a bot's mini app, after asking the first time in this run.
pub(crate) fn open(host: MiniAppHost, bot_user_id: UserId, source: MiniAppSource) {
    glib::spawn_future_local(async move {
        let bot_name = bot_name(&host, bot_user_id);
        let resolved = matches!(source, MiniAppSource::Page(_));
        if !resolved && !ensure_consent(&host, bot_user_id).await {
            return;
        }
        let dark = adw::StyleManager::default().is_dark();
        let (page, launch) = match source {
            MiniAppSource::InlineButton {
                chat_id,
                url,
                topic,
            } => match host
                .session
                .open_web_app(chat_id, bot_user_id, &url, topic, dark)
                .await
            {
                Ok(page) => {
                    let launch = MiniAppLaunch::Session {
                        launch_id: page.launch_id,
                    };
                    (page, launch)
                }
                Err(error) => return failed(&host, &error.to_string()),
            },
            MiniAppSource::KeyboardButton { url, button_text } => {
                match host.session.web_app_url(bot_user_id, &url, dark).await {
                    Ok(page) => (page, MiniAppLaunch::KeyboardButton { button_text }),
                    Err(error) => return failed(&host, &error.to_string()),
                }
            }
            MiniAppSource::Page(page) => {
                let launch = MiniAppLaunch::Session {
                    launch_id: page.launch_id,
                };
                (page, launch)
            }
        };
        App::start(host, bot_user_id, bot_name, page, launch);
    });
}

fn failed(host: &MiniAppHost, error: &str) {
    host.announcer
        .announce(Class::Urgent, &t!("web-app-failed", error = error));
    (host.restore_focus)();
}

/// The data a mini app sees about this device, said before the first open.
async fn confirm_open(parent: &gtk::Window, bot: &str) -> bool {
    let dialog = adw::AlertDialog::new(
        Some(&t!("web-app-open-heading", bot = bot)),
        Some(&t!("web-app-open-body", bot = bot)),
    );
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("open", &t!("common-open"));
    dialog.set_response_appearance("open", adw::ResponseAppearance::Suggested);
    // The cautious answer is the default, as in every other consent here:
    // the Enter that pressed the bot's button must not also open the app.
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.choose_future(Some(parent)).await == "open"
}

struct App {
    host: MiniAppHost,
    window: WebWindow,
    bot_user_id: UserId,
    bot_name: String,
    launch: MiniAppLaunch,
    page_url: String,
    require_same_origin: bool,
    main_button: gtk::Button,
    secondary_button: gtk::Button,
    settings_button: gtk::Button,
    main_setup: RefCell<ButtonSetup>,
    secondary_setup: RefCell<ButtonSetup>,
    needs_close_confirmation: Cell<bool>,
    data_sent: Cell<bool>,
    /// A question to the user is open; a second one is answered no.
    asking: Cell<bool>,
    /// When the user last pressed one of the app's buttons under the page or
    /// answered one of its popups: an app that opens a link in answer acts
    /// for the user, though the page itself saw no click.
    last_press: Cell<Option<std::time::Instant>>,
    /// When the app last opened the browser, so it cannot open it again and
    /// again.
    last_outside_open: Cell<Option<std::time::Instant>>,
    link_refusal_said: Cell<bool>,
    /// A popup is on screen; one at a time.
    popup_open: Cell<bool>,
    /// Popups this app has shown, and whether the user stopped it showing
    /// more: every popup is modal, and an app that opens the next as soon
    /// as one is dismissed would hold the keyboard.
    popups_shown: Cell<u32>,
    popups_stopped: Cell<bool>,
}

/// Whether `at` is less than `within` seconds before `now`.
fn recent(now: std::time::Instant, at: Option<std::time::Instant>, within: u64) -> bool {
    at.is_some_and(|at| now.duration_since(at) < std::time::Duration::from_secs(within))
}

impl App {
    fn start(
        host: MiniAppHost,
        bot_user_id: UserId,
        bot_name: String,
        page: WebAppPage,
        launch: MiniAppLaunch,
    ) {
        let app_cell: Rc<RefCell<Option<std::rc::Weak<App>>>> = Rc::new(RefCell::new(None));
        let opened = WebWindow::open(
            &host.parent,
            &host.announcer,
            WebWindowConfig {
                purpose: WebPurpose::MiniApp,
                heading: t!("web-app-heading", bot = bot_name.as_str()),
                on_telegram_link: Rc::new({
                    let app_cell = Rc::clone(&app_cell);
                    move |link| {
                        if let Some(app) =
                            app_cell.borrow().as_ref().and_then(|weak| weak.upgrade())
                        {
                            app.follow_telegram_link(link);
                        }
                    }
                }),
                on_bridge: Some(Rc::new({
                    let app_cell = Rc::clone(&app_cell);
                    move |raw: String| {
                        if let Some(app) =
                            app_cell.borrow().as_ref().and_then(|weak| weak.upgrade())
                        {
                            App::on_bridge(&app, &raw);
                        }
                    }
                })),
            },
        );
        let window = match opened {
            Ok(window) => window,
            Err(error) => {
                // A link-opened app has no session (`launch_id` 0) to close.
                if let MiniAppLaunch::Session { launch_id } = launch {
                    if launch_id != 0 {
                        close_session(&host.session, launch_id);
                    }
                }
                return failed(&host, &error);
            }
        };
        (host.set_modal)(true);

        let button = |label: &str| {
            gtk::Button::builder()
                .label(label)
                .visible(false)
                .hexpand(true)
                .build()
        };
        let settings_button = button(&t!("web-app-settings"));
        let secondary_button = button("");
        let main_button = button("");
        main_button.add_css_class("suggested-action");
        let bar = window.bottom_bar();
        bar.append(&settings_button);
        bar.append(&secondary_button);
        bar.append(&main_button);

        let app = Rc::new(App {
            host,
            window: window.clone(),
            bot_user_id,
            bot_name,
            launch,
            page_url: page.url.clone(),
            require_same_origin: page.require_same_origin,
            main_button: main_button.clone(),
            secondary_button: secondary_button.clone(),
            settings_button: settings_button.clone(),
            main_setup: RefCell::new(ButtonSetup::default()),
            secondary_setup: RefCell::new(ButtonSetup::default()),
            needs_close_confirmation: Cell::new(false),
            data_sent: Cell::new(false),
            asking: Cell::new(false),
            last_press: Cell::new(None),
            last_outside_open: Cell::new(None),
            link_refusal_said: Cell::new(false),
            popup_open: Cell::new(false),
            popups_shown: Cell::new(0),
            popups_stopped: Cell::new(false),
        });
        *app_cell.borrow_mut() = Some(Rc::downgrade(&app));
        // A `target=_blank` link of the page goes to the browser by the same
        // rule as the bridge's openLink.
        window.set_open_outside(Some(Rc::new({
            let weak = Rc::downgrade(&app);
            move |uri: String, user_gesture: bool| {
                if let Some(app) = weak.upgrade() {
                    App::open_link(&app, &uri, Some(user_gesture));
                }
            }
        })));

        for (button, event, which) in [
            (&main_button, "main_button_pressed", Some(true)),
            (&secondary_button, "secondary_button_pressed", Some(false)),
            (&settings_button, "settings_button_pressed", None),
        ] {
            let weak = Rc::downgrade(&app);
            button.connect_clicked(move |_| {
                let Some(app) = weak.upgrade() else { return };
                // A busy button keeps its focus (see `apply_button`) but
                // does nothing until the app makes it pressable again.
                let pressable = match which {
                    Some(true) => app.main_setup.borrow().is_pressable(),
                    Some(false) => app.secondary_setup.borrow().is_pressable(),
                    None => true,
                };
                if pressable {
                    app.last_press.set(Some(std::time::Instant::now()));
                    app.send(event, &Value::Null);
                }
            });
        }
        window.set_close_guard(Some(Rc::new({
            let weak = Rc::downgrade(&app);
            move || match weak.upgrade() {
                Some(app) if app.needs_close_confirmation.get() => {
                    App::confirm_close(&app);
                    false
                }
                _ => true,
            }
        })));
        // The app lives exactly as long as its window.
        let keep = Rc::clone(&app);
        window.connect_closed(move || {
            if let MiniAppLaunch::Session { launch_id } = keep.launch {
                if launch_id != 0 {
                    close_session(&keep.host.session, launch_id);
                }
            }
            (keep.host.set_modal)(false);
            (keep.host.restore_focus)();
        });
        window.load_uri(&page.url);
    }

    /// Delivers an event to the page. An answer reaches whichever document
    /// is shown, so it goes only to one that could have asked.
    fn send(&self, name: &str, payload: &Value) {
        if !self.page_may_speak(&self.window.committed_uri()) {
            tracing::debug!(event = name, "mini app event for another document dropped");
            return;
        }
        self.window
            .view()
            .run_bridge_script(&receive_event_script(name, payload));
    }

    /// Whether `document` may talk to Lingram: it must be served over
    /// HTTPS, and from the app's own origin when Telegram says so. It is the
    /// document a message came from, as the relay saw it, never the view's
    /// address, which during a load is already the next page's.
    fn page_may_speak(&self, document: &str) -> bool {
        if !document.starts_with("https://") {
            return false;
        }
        !self.require_same_origin || same_origin(document, &self.page_url)
    }

    fn on_bridge(app: &Rc<App>, raw: &str) {
        let Some(relayed) = parse_relay(raw) else {
            return;
        };
        let message = relayed.message;
        if !app.page_may_speak(&relayed.document) {
            tracing::debug!(
                event = message.name.as_str(),
                "mini app message from another origin dropped"
            );
            return;
        }
        match mini_app::parse_request(&message) {
            MiniAppRequest::Close => app.window.close(),
            MiniAppRequest::SendData(data) => App::send_data(app, data),
            MiniAppRequest::MainButton(setup) => {
                app.apply_button(&app.main_button, &app.main_setup, setup)
            }
            MiniAppRequest::SecondaryButton(setup) => {
                app.apply_button(&app.secondary_button, &app.secondary_setup, setup)
            }
            MiniAppRequest::BackButton { visible } => {
                let handler: Option<Rc<dyn Fn()>> = visible.then(|| {
                    let weak = Rc::downgrade(app);
                    Rc::new(move || {
                        if let Some(app) = weak.upgrade() {
                            app.send("back_button_pressed", &Value::Null);
                        }
                    }) as Rc<dyn Fn()>
                });
                app.window.set_app_back(handler);
            }
            MiniAppRequest::SettingsButton { visible } => {
                let appeared = visible && !app.settings_button.is_visible();
                app.settings_button.set_visible(visible);
                app.sync_bar();
                // As for the app's other buttons: nothing else tells a
                // screen reader user it turned up.
                if appeared {
                    app.host.announcer.announce(
                        Class::Info,
                        &t!("web-app-button-shown", button = t!("web-app-settings")),
                    );
                }
            }
            MiniAppRequest::ClosingConfirmation { needed } => {
                app.needs_close_confirmation.set(needed)
            }
            MiniAppRequest::RequestTheme => app.send(
                "theme_changed",
                &tg_core::web::theme_changed_payload(adw::StyleManager::default().is_dark()),
            ),
            MiniAppRequest::RequestViewport => app.send(
                "viewport_changed",
                &mini_app::viewport_payload(app.window.view().widget.height()),
            ),
            MiniAppRequest::RequestSafeArea => {
                app.send("safe_area_changed", &mini_app::safe_area_payload())
            }
            MiniAppRequest::RequestContentSafeArea => {
                app.send("content_safe_area_changed", &mini_app::safe_area_payload())
            }
            MiniAppRequest::OpenLink(url) => App::open_link(app, &url, relayed.user_activation),
            // The same rule as a web link: a Telegram link closes the app and
            // opens a chat, a join question or a sticker set, which the
            // page must not do by itself (a navigation to one without a
            // click is refused too).
            MiniAppRequest::OpenTelegramLink(url) => {
                if app.user_asked(relayed.user_activation) {
                    app.follow_telegram_link(url);
                } else {
                    tracing::debug!("mini app Telegram link not followed");
                    app.say_link_refused();
                }
            }
            MiniAppRequest::OpenInvoice { slug } => App::open_invoice(app, slug),
            MiniAppRequest::OpenPopup(popup) => App::popup(app, popup),
            MiniAppRequest::RequestWriteAccess => App::write_access(app),
            MiniAppRequest::RequestPhone => App::share_phone(app),
            MiniAppRequest::CustomMethod {
                request_id,
                method,
                parameters,
            } => App::custom_method(app, request_id, method, parameters),
            MiniAppRequest::Refused { reply, missing } => {
                if let Some((name, payload)) = reply {
                    app.send(name, &payload);
                }
                if let Some(missing) = missing {
                    app.host
                        .announcer
                        .announce(Class::Info, &missing_sentence(missing));
                }
            }
            MiniAppRequest::Ignored => {}
        }
    }

    /// Shows, names or hides one of the app's buttons, and says so when it
    /// appears or its name changes: nothing else tells a screen reader user
    /// that a button turned up under the page.
    fn apply_button(
        &self,
        button: &gtk::Button,
        current: &RefCell<ButtonSetup>,
        setup: ButtonSetup,
    ) {
        let before = current.replace(setup.clone());
        button.set_visible(setup.is_shown());
        button.set_label(&setup.text);
        // GTK moves the focus off a button that turns insensitive, which
        // would drop a keyboard user somewhere else in the middle of what
        // they just pressed. A focused button stays where it is, and its
        // presses are ignored until the app makes it pressable again; the
        // description says why.
        let pressable = setup.is_pressable();
        button.set_sensitive(pressable || (setup.is_shown() && button.has_focus()));
        button.update_property(
            &[gtk::accessible::Property::Description(&if setup.progress {
                t!("web-app-button-working")
            } else if setup.is_shown() && !pressable {
                t!("web-app-button-unavailable")
            } else {
                String::new()
            })],
        );
        self.sync_bar();
        let appeared = setup.is_shown() && (!before.is_shown() || before.text != setup.text);
        if appeared {
            self.host.announcer.announce(
                Class::Info,
                &t!("web-app-button-shown", button = setup.text.as_str()),
            );
        }
    }

    /// Opens a link in the browser for the app, but only for the user: the
    /// page was just clicked (where the engine can say), or the user just
    /// pressed one of the app's buttons, and never twice within a couple of
    /// seconds, so a page cannot open window after window over Lingram.
    fn open_link(app: &Rc<App>, url: &str, user_activation: Option<bool>) {
        let now = std::time::Instant::now();
        let asked = app.user_asked(user_activation);
        if !asked || recent(now, app.last_outside_open.get(), 2) {
            tracing::debug!(asked, "mini app link not opened");
            app.say_link_refused();
            return;
        }
        app.last_outside_open.set(Some(now));
        crate::web_links::open_outside(&app.window.window(), &app.host.announcer, url);
    }

    /// Whether a link the app opens is the user's doing: the page was just
    /// clicked (where the engine can say), or the user pressed one of the
    /// app's buttons or answered its popup in the last five seconds.
    fn user_asked(&self, user_activation: Option<bool>) -> bool {
        user_activation != Some(false)
            || recent(std::time::Instant::now(), self.last_press.get(), 5)
    }

    /// Said once per app: a page that keeps trying is not read out each time.
    fn say_link_refused(&self) {
        if !self.link_refusal_said.replace(true) {
            self.host
                .announcer
                .announce(Class::Info, &t!("web-app-link-refused"));
        }
    }

    fn sync_bar(&self) {
        let any = self.main_button.is_visible()
            || self.secondary_button.is_visible()
            || self.settings_button.is_visible();
        self.window.bottom_bar().set_visible(any);
    }

    fn follow_telegram_link(&self, link: String) {
        // The app's window is over the conversation; it closes so the chat or
        // profile the link leads to can be reached.
        self.window.close();
        (self.host.open_telegram_link)(link);
    }

    fn send_data(app: &Rc<App>, data: String) {
        let MiniAppLaunch::KeyboardButton { button_text } = &app.launch else {
            return;
        };
        if app.data_sent.replace(true) {
            return;
        }
        let app = Rc::clone(app);
        let button_text = button_text.clone();
        glib::spawn_future_local(async move {
            match app
                .host
                .session
                .send_web_app_data(app.bot_user_id, &button_text, &data)
                .await
            {
                Ok(()) => app
                    .host
                    .announcer
                    .announce(Class::Info, &t!("web-app-data-sent")),
                Err(error) => app.host.announcer.announce(
                    Class::Urgent,
                    &t!("web-app-data-failed", error = error.to_string()),
                ),
            }
            app.window.close();
        });
    }

    fn open_invoice(app: &Rc<App>, slug: String) {
        let weak = Rc::downgrade(app);
        let focus_back = Rc::downgrade(app);
        crate::payment::start_invoice(
            &app.window.window(),
            &app.host.session,
            &app.host.announcer,
            tg_core::payment::InputInvoice::Name(slug.clone()),
            Rc::new(|_| {}),
            Rc::new(move || {
                if let Some(app) = focus_back.upgrade() {
                    app.window.view().widget.grab_focus();
                }
            }),
            Some(Rc::new(move |status| {
                if let Some(app) = weak.upgrade() {
                    app.send(
                        "invoice_closed",
                        &mini_app::invoice_closed_payload(&slug, status),
                    );
                }
            })),
        );
    }

    fn popup(app: &Rc<App>, popup: Popup) {
        // One at a time: the library itself refuses a second while one is
        // open, so only a page bypassing it asks, and it gets no answer that
        // would read as the first popup's. Once the user has stopped the
        // app's popups, the rest are answered closed unseen.
        if app.popup_open.get() {
            tracing::debug!("mini app popup refused: one is open");
            return;
        }
        if app.popups_stopped.get() {
            app.send("popup_closed", &mini_app::popup_closed_payload(None));
            return;
        }
        let offer_stop = app.popups_shown.get() > 0;
        app.popups_shown
            .set(app.popups_shown.get().saturating_add(1));
        app.popup_open.set(true);
        let heading = if popup.title.is_empty() {
            app.bot_name.clone()
        } else {
            popup.title.clone()
        };
        let dialog = adw::AlertDialog::new(Some(&heading), Some(&popup.message));
        for button in &popup.buttons {
            let label = match button.kind {
                PopupButtonKind::Ok => t!("web-ok"),
                PopupButtonKind::Close => t!("common-close"),
                PopupButtonKind::Cancel => t!("common-cancel"),
                PopupButtonKind::Default | PopupButtonKind::Destructive => button.text.clone(),
            };
            let id = format!("b-{}", button.id);
            // Two buttons with one id (the library's default id is empty)
            // cannot both be offered: libadwaita refuses the second, and
            // the app could not tell them apart either.
            if dialog.has_response(&id) {
                continue;
            }
            dialog.add_response(&id, &label);
            if button.kind == PopupButtonKind::Destructive {
                dialog.set_response_appearance(&id, adw::ResponseAppearance::Destructive);
            }
        }
        // Escape dismisses without a button of its own: the app's buttons
        // are all the popup shows.
        dialog.set_close_response("dismissed");
        // A destructive choice is never the default.
        let default = popup
            .buttons
            .iter()
            .find(|button| button.kind != PopupButtonKind::Destructive)
            .map(|button| format!("b-{}", button.id));
        dialog.set_default_response(default.as_deref());
        // From the second popup on, as for a page's own questions: an app
        // that opens popup after popup cannot hold the keyboard.
        if offer_stop {
            dialog.add_response("stop", &t!("web-app-popups-stop"));
        }
        let app = Rc::clone(app);
        glib::spawn_future_local(async move {
            let answer = dialog.choose_future(Some(&app.window.window())).await;
            app.popup_open.set(false);
            if answer == "stop" {
                app.popups_stopped.set(true);
                app.host
                    .announcer
                    .announce(Class::Info, &t!("web-app-popups-stopped"));
            }
            let chosen = answer.strip_prefix("b-");
            if chosen.is_some() {
                app.last_press.set(Some(std::time::Instant::now()));
            }
            app.send("popup_closed", &mini_app::popup_closed_payload(chosen));
        });
    }

    fn write_access(app: &Rc<App>) {
        if app.asking.replace(true) {
            app.send(
                "write_access_requested",
                &mini_app::consent_payload(false, "allowed"),
            );
            return;
        }
        let app = Rc::clone(app);
        glib::spawn_future_local(async move {
            let granted = if app
                .host
                .session
                .can_bot_send_messages(app.bot_user_id)
                .await
            {
                true
            } else {
                let dialog = adw::AlertDialog::new(
                    Some(&t!("web-app-write-heading")),
                    Some(&t!("web-app-write-body", bot = app.bot_name.as_str())),
                );
                dialog.add_response("deny", &t!("web-app-deny"));
                dialog.add_response("allow", &t!("web-app-allow"));
                dialog.set_default_response(Some("deny"));
                dialog.set_close_response("deny");
                if dialog.choose_future(Some(&app.window.window())).await == "allow" {
                    match app
                        .host
                        .session
                        .allow_bot_to_send_messages(app.bot_user_id)
                        .await
                    {
                        Ok(()) => true,
                        Err(error) => {
                            app.host.announcer.announce(
                                Class::Urgent,
                                &t!("web-app-consent-failed", error = error.to_string()),
                            );
                            false
                        }
                    }
                } else {
                    false
                }
            };
            app.asking.set(false);
            app.send(
                "write_access_requested",
                &mini_app::consent_payload(granted, "allowed"),
            );
        });
    }

    fn share_phone(app: &Rc<App>) {
        if app.asking.replace(true) {
            app.send("phone_requested", &mini_app::consent_payload(false, "sent"));
            return;
        }
        let app = Rc::clone(app);
        glib::spawn_future_local(async move {
            let dialog = adw::AlertDialog::new(
                Some(&t!("web-app-phone-heading")),
                Some(&t!("web-app-phone-body", bot = app.bot_name.as_str())),
            );
            dialog.add_response("cancel", &t!("common-cancel"));
            dialog.add_response("share", &t!("web-app-phone-share"));
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            let mut sent = false;
            if dialog.choose_future(Some(&app.window.window())).await == "share" {
                match app
                    .host
                    .session
                    .share_phone_number_with_bot(app.bot_user_id)
                    .await
                {
                    Ok(PhoneShare::Sent) => {
                        sent = true;
                        app.host
                            .announcer
                            .announce(Class::Info, &t!("web-app-phone-sent"));
                    }
                    // Queued: TDLib goes on sending it, so the app is told it
                    // was shared, and the user that it has not arrived yet.
                    Ok(PhoneShare::Pending) => {
                        sent = true;
                        app.host
                            .announcer
                            .announce(Class::Info, &t!("web-app-phone-pending"));
                    }
                    Ok(PhoneShare::BotBlocked) => app.host.announcer.announce(
                        Class::Urgent,
                        &t!("web-app-phone-bot-blocked", bot = app.bot_name.as_str()),
                    ),
                    Ok(PhoneShare::NoPhone) => app
                        .host
                        .announcer
                        .announce(Class::Urgent, &t!("web-app-phone-none")),
                    Ok(PhoneShare::Failed(error)) => app.host.announcer.announce(
                        Class::Urgent,
                        &t!("web-app-phone-failed", error = error.as_str()),
                    ),
                    Err(error) => app.host.announcer.announce(
                        Class::Urgent,
                        &t!("web-app-phone-failed", error = error.to_string()),
                    ),
                }
            }
            app.asking.set(false);
            app.send("phone_requested", &mini_app::consent_payload(sent, "sent"));
        });
    }

    fn custom_method(app: &Rc<App>, request_id: Value, method: String, parameters: String) {
        let app = Rc::clone(app);
        glib::spawn_future_local(async move {
            let result = app
                .host
                .session
                .web_app_custom_request(app.bot_user_id, &method, &parameters)
                .await;
            let payload = match &result {
                Ok(text) => mini_app::custom_method_payload(&request_id, Ok(text)),
                Err(error) => {
                    let error = error.to_string();
                    mini_app::custom_method_payload(&request_id, Err(&error))
                }
            };
            app.send("custom_method_invoked", &payload);
        });
    }

    fn confirm_close(app: &Rc<App>) {
        let dialog = adw::AlertDialog::new(
            Some(&t!("web-app-close-heading", bot = app.bot_name.as_str())),
            Some(&t!("web-app-close-body")),
        );
        dialog.add_response("cancel", &t!("common-cancel"));
        dialog.add_response("close", &t!("web-app-close-anyway"));
        dialog.set_response_appearance("close", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let app = Rc::clone(app);
        glib::spawn_future_local(async move {
            if dialog.choose_future(Some(&app.window.window())).await == "close" {
                app.window.close();
            }
        });
    }
}

fn close_session(session: &Arc<Session>, launch_id: i64) {
    let session = Arc::clone(session);
    glib::spawn_future_local(async move {
        if let Err(error) = session.close_web_app(launch_id).await {
            tracing::debug!(%error, "closeWebApp failed");
        }
    });
}

fn missing_sentence(missing: MissingFeature) -> String {
    match missing {
        MissingFeature::Location => t!("web-app-missing-location"),
        MissingFeature::QrScanner => t!("web-app-missing-qr"),
        MissingFeature::ShareToStory => t!("web-app-missing-story"),
        MissingFeature::InlineQuery => t!("web-app-missing-inline"),
        MissingFeature::FullScreen => t!("web-app-missing-fullscreen"),
        MissingFeature::EmojiStatus => t!("web-app-missing-emoji-status"),
        MissingFeature::PreparedMessage => t!("web-app-missing-prepared"),
        MissingFeature::ChooseChat => t!("web-app-missing-chat"),
        MissingFeature::Clipboard => t!("web-app-missing-clipboard"),
    }
}
