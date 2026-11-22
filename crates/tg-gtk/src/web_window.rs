//! The window every embedded web page is shown in.
//!
//! Its own controls are ordinary GTK widgets around the page: a header with
//! **Back**, the page's title over the host it is served from, **Reload** and
//! **Close**; a status line that says what the page is doing; the page; and,
//! for a mini app, a bar of the buttons the app asked for. The host is the
//! window's identity — the one part of an address a page cannot choose — so
//! it is in the window's title, said when the page loads, and never taken
//! from the page.
//!
//! Keys: `Escape` goes back where the app has a back button, and otherwise
//! closes; `Ctrl+W` closes; `F5` reloads; `Alt+Left` goes back. A page's own
//! drop-down list answers `Escape` itself.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use tg_core::web::{decide_main_response, decide_navigation, host_of, Navigation, WebPurpose};
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::webkit::{
    Handlers, LoadEvent, NavigationRequest, ScriptDialog, ScriptDialogKind, WebView, WebViewError,
};

/// What the window hands back to whoever opened it.
pub(crate) struct WebWindowConfig {
    pub purpose: WebPurpose,
    /// What the page is for, said first: "Payment", "Mini app", the
    /// article's site.
    pub heading: String,
    /// A Telegram link the page went to. In a payment page it means the
    /// provider is done.
    pub on_telegram_link: Rc<dyn Fn(String)>,
    /// The page's own bridge messages, raw; `None` without a bridge.
    pub on_bridge: Option<Rc<dyn Fn(String)>>,
}

pub(crate) struct WebWindow {
    inner: Rc<Inner>,
}

/// Decides a link the page would open in the browser: its address, and
/// whether the user had just clicked in the page.
pub(crate) type OpenOutside = Rc<dyn Fn(String, bool)>;

struct Inner {
    window: gtk::Window,
    view: WebView,
    purpose: WebPurpose,
    heading: String,
    announcer: Announcer,
    title_label: gtk::Label,
    host_label: gtk::Label,
    status: gtk::Label,
    back: gtk::Button,
    bottom: gtk::Box,
    /// Set by a mini app's back button: Back and `Escape` press it instead
    /// of leaving the page's history.
    app_back: RefCell<Option<Rc<dyn Fn()>>>,
    /// Asked before the window closes; answers whether it may.
    close_guard: RefCell<Option<Rc<dyn Fn() -> bool>>>,
    /// Takes the links the page sends to the browser (address, and whether
    /// the user just clicked); `None` opens one only for a click.
    open_outside: RefCell<Option<OpenOutside>>,
    on_closed: RefCell<Vec<Box<dyn FnOnce()>>>,
    first_load_done: Cell<bool>,
    /// The load in progress failed or was refused, so its finish is not
    /// said as a page that loaded.
    load_failed: Cell<bool>,
    /// A refused navigation the user did not click has been said for this
    /// page; the next ones are not, so a page's frames cannot flood the
    /// status line.
    refusal_said: Cell<bool>,
    /// The address of the document now shown: the last one committed. The
    /// view's own address is already the next page's while it loads.
    committed: RefCell<String>,
    /// Questions (`alert`, `confirm`, `prompt`) the page has asked since it
    /// loaded, and whether the user stopped it asking more.
    dialogs_asked: Cell<u32>,
    dialogs_blocked: Cell<bool>,
    closing: Cell<bool>,
    /// The window's own hold on itself while it is open. Its handlers hold
    /// it weakly, so without this a caller that opened a window and let go
    /// of the handle — an article — would leave a window whose page could
    /// neither load nor be closed with the keyboard. Released when it closes.
    keep_alive: RefCell<Option<Rc<Inner>>>,
}

impl WebWindow {
    /// Opens the window over `parent` with an empty page; nothing loads
    /// until [`WebWindow::load_uri`] or [`WebWindow::load_html`]. Fails, with
    /// the reason, when no web engine can be loaded.
    pub fn open(
        parent: &gtk::Window,
        announcer: &Announcer,
        config: WebWindowConfig,
    ) -> Result<WebWindow, String> {
        let purpose = config.purpose;
        // What the loader said goes to the log; the user is told what to
        // install.
        let view = WebView::new(purpose.hardening(), purpose.content_security_policy()).map_err(
            |error| match error {
                WebViewError::Unavailable(detail) => {
                    tracing::warn!(detail, "the web engine is unavailable");
                    t!("web-unavailable")
                }
                WebViewError::Failed(detail) => {
                    tracing::warn!(detail, "the web view could not be set up");
                    t!("web-engine-failed")
                }
            },
        )?;

        let window = gtk::Window::builder()
            .transient_for(parent)
            .modal(true)
            .default_width(900)
            .default_height(720)
            .title(&config.heading)
            .build();
        announcer.add_root(&window);

        let title_label = gtk::Label::builder()
            .label(&config.heading)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["title"])
            .build();
        let host_label = gtk::Label::builder()
            .label("")
            .ellipsize(gtk::pango::EllipsizeMode::Middle)
            .css_classes(["subtitle"])
            .build();
        let titles = gtk::Box::new(gtk::Orientation::Vertical, 0);
        titles.append(&title_label);
        titles.append(&host_label);
        // The window's title says both; the labels are what the eye reads.
        titles.set_accessible_role(gtk::AccessibleRole::Presentation);

        let back = gtk::Button::from_icon_name("go-previous-symbolic");
        back.update_property(&[
            gtk::accessible::Property::Label(&t!("web-back")),
            gtk::accessible::Property::KeyShortcuts("Alt+Left"),
        ]);
        back.set_tooltip_text(Some(&t!("web-back")));
        back.set_sensitive(false);
        let reload = gtk::Button::from_icon_name("view-refresh-symbolic");
        reload.update_property(&[
            gtk::accessible::Property::Label(&t!("web-reload")),
            gtk::accessible::Property::KeyShortcuts("F5"),
        ]);
        reload.set_tooltip_text(Some(&t!("web-reload")));
        let close = gtk::Button::with_label(&t!("common-close"));
        close.update_property(&[gtk::accessible::Property::KeyShortcuts("Escape Control+W")]);

        let header = adw::HeaderBar::builder()
            .title_widget(&titles)
            .show_end_title_buttons(false)
            .show_start_title_buttons(false)
            .build();
        header.pack_start(&back);
        header.pack_start(&reload);
        header.pack_end(&close);

        let status = gtk::Label::builder()
            .label("")
            .xalign(0.0)
            .wrap(true)
            .margin_start(12)
            .margin_end(12)
            .accessible_role(gtk::AccessibleRole::Status)
            .build();

        let bottom = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(8)
            .halign(gtk::Align::Fill)
            .margin_start(12)
            .margin_end(12)
            .margin_top(6)
            .margin_bottom(6)
            .visible(false)
            .build();
        bottom.update_property(&[gtk::accessible::Property::Label(&t!("web-app-buttons"))]);
        bottom.set_accessible_role(gtk::AccessibleRole::Group);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&header);
        content.append(&status);
        content.append(&view.widget);
        content.append(&bottom);
        window.set_child(Some(&content));

        let inner = Rc::new(Inner {
            window: window.clone(),
            view: view.clone(),
            purpose,
            heading: config.heading.clone(),
            announcer: announcer.clone(),
            title_label,
            host_label,
            status,
            back: back.clone(),
            bottom,
            app_back: RefCell::new(None),
            close_guard: RefCell::new(None),
            open_outside: RefCell::new(None),
            on_closed: RefCell::new(Vec::new()),
            first_load_done: Cell::new(false),
            load_failed: Cell::new(false),
            refusal_said: Cell::new(false),
            committed: RefCell::new(String::new()),
            dialogs_asked: Cell::new(0),
            dialogs_blocked: Cell::new(false),
            closing: Cell::new(false),
            keep_alive: RefCell::new(None),
        });
        *inner.keep_alive.borrow_mut() = Some(Rc::clone(&inner));

        let weak = Rc::downgrade(&inner);
        back.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(inner) = weak.upgrade() {
                    inner.go_back();
                }
            }
        });
        reload.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(inner) = weak.upgrade() {
                    inner.view.reload();
                }
            }
        });
        close.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(inner) = weak.upgrade() {
                    Inner::request_close(&inner);
                }
            }
        });
        // A close Lingram did not start (the window manager's, Alt+F4) is
        // let through here once the guard allows it. Closing the window again
        // from inside this signal would do nothing, and would leave it open
        // and marked as closing, which no key could close after.
        window.connect_close_request({
            let weak = weak.clone();
            move |_| match weak.upgrade() {
                Some(inner) if !inner.closing.get() => {
                    if inner.guard_allows_close() {
                        inner.closing.set(true);
                        inner.view.stop();
                        glib::Propagation::Proceed
                    } else {
                        glib::Propagation::Stop
                    }
                }
                _ => glib::Propagation::Proceed,
            }
        });
        // In GTK 4 `destroy` comes only with the window's last reference,
        // and the window holds itself (`keep_alive`) until `finish`: closing
        // is seen where every close passes, `gtk_window_destroy` unrealizing
        // it. The handlers run after the signal, not inside it.
        window.connect_unrealize({
            let weak = weak.clone();
            move |_| {
                if let Some(inner) = weak.upgrade() {
                    glib::idle_add_local_once(move || inner.finish());
                }
            }
        });
        wire_keys(&inner);

        let on_telegram_link = Rc::clone(&config.on_telegram_link);
        view.set_handlers(Handlers {
            navigation: Some(Rc::new({
                let weak = weak.clone();
                let on_telegram_link = Rc::clone(&on_telegram_link);
                move |request: &NavigationRequest| {
                    weak.upgrade()
                        .is_some_and(|inner| inner.navigate(request, &on_telegram_link))
                }
            })),
            main_response: Some(Rc::new({
                let weak = weak.clone();
                move |uri: &str| {
                    let Some(inner) = weak.upgrade() else {
                        return false;
                    };
                    match decide_main_response(inner.purpose, uri) {
                        Navigation::Telegram(link) => {
                            inner.load_failed.set(true);
                            on_telegram_link(link);
                            false
                        }
                        _ => true,
                    }
                }
            })),
            uri_changed: Some(Rc::new({
                let weak = weak.clone();
                move || {
                    if let Some(inner) = weak.upgrade() {
                        inner.update_back();
                    }
                }
            })),
            load: Some(Rc::new({
                let weak = weak.clone();
                move |event| {
                    if let Some(inner) = weak.upgrade() {
                        Inner::on_load(&inner, event);
                    }
                }
            })),
            title: Some(Rc::new({
                let weak = weak.clone();
                move |title| {
                    if let Some(inner) = weak.upgrade() {
                        inner.set_page_title(&title);
                    }
                }
            })),
            bridge: config.on_bridge.clone(),
            script_dialog: Some(Rc::new({
                let weak = weak.clone();
                move |dialog| {
                    if let Some(inner) = weak.upgrade() {
                        Inner::script_dialog(&inner, dialog);
                    }
                }
            })),
            close: Some(Rc::new({
                let weak = weak.clone();
                move || {
                    if let Some(inner) = weak.upgrade() {
                        inner.close_now();
                    }
                }
            })),
        });

        window.present();
        Ok(WebWindow { inner })
    }

    pub fn window(&self) -> gtk::Window {
        self.inner.window.clone()
    }

    pub fn view(&self) -> WebView {
        self.inner.view.clone()
    }

    pub fn load_uri(&self, uri: &str) {
        let host = host_of(uri).unwrap_or_default();
        self.inner.set_host(&host);
        self.inner
            .say_status(&t!("web-loading", host = host.as_str()), Class::Info);
        self.inner.view.load_uri(uri);
    }

    pub fn load_html(&self, html: &str, base_uri: &str) {
        self.inner
            .say_status(&t!("web-loading-article"), Class::Info);
        self.inner.view.load_html(html, base_uri);
    }

    /// The bar under the page, for a mini app's buttons. Shown while it has
    /// any visible child.
    pub fn bottom_bar(&self) -> gtk::Box {
        self.inner.bottom.clone()
    }

    /// A mini app's back button: Back, `Alt+Left` and `Escape` press it.
    pub fn set_app_back(&self, handler: Option<Rc<dyn Fn()>>) {
        *self.inner.app_back.borrow_mut() = handler;
        self.inner.update_back();
    }

    /// The address of the document the window shows now. Answers to a page
    /// are checked against it, since they reach whichever document is
    /// current.
    pub fn committed_uri(&self) -> String {
        self.inner.committed.borrow().clone()
    }

    /// Asked before the window closes; returning false keeps it open (the
    /// guard is then expected to close it itself, after asking).
    pub fn set_close_guard(&self, guard: Option<Rc<dyn Fn() -> bool>>) {
        *self.inner.close_guard.borrow_mut() = guard;
    }

    /// Decides the links the page would open in the browser: a mini app
    /// applies the rule its bridge's links follow (a click, at most one every
    /// two seconds), so a `target=_blank` link cannot be used to bypass it.
    pub fn set_open_outside(&self, handler: Option<OpenOutside>) {
        *self.inner.open_outside.borrow_mut() = handler;
    }

    /// Runs once, when the window is gone.
    pub fn connect_closed(&self, handler: impl FnOnce() + 'static) {
        self.inner.on_closed.borrow_mut().push(Box::new(handler));
    }

    /// Closes without asking the guard.
    pub fn close(&self) {
        self.inner.close_now();
    }

    pub fn weak(&self) -> WeakWebWindow {
        WeakWebWindow(Rc::downgrade(&self.inner))
    }
}

impl Clone for WebWindow {
    fn clone(&self) -> Self {
        WebWindow {
            inner: Rc::clone(&self.inner),
        }
    }
}

/// A handle that does not keep the window alive.
#[derive(Clone)]
pub(crate) struct WeakWebWindow(std::rc::Weak<Inner>);

impl WeakWebWindow {
    pub fn upgrade(&self) -> Option<WebWindow> {
        self.0.upgrade().map(|inner| WebWindow { inner })
    }
}

impl Inner {
    fn set_host(&self, host: &str) {
        self.host_label.set_label(host);
        let title = if host.is_empty() {
            self.heading.clone()
        } else {
            t!(
                "web-window-title",
                heading = self.heading.as_str(),
                host = host
            )
        };
        self.window.set_title(Some(&title));
    }

    fn set_page_title(&self, title: &str) {
        let title = tg_core::text::sanitize_spoken(title);
        let shown = if title.trim().is_empty() {
            self.heading.clone()
        } else {
            title.trim().chars().take(120).collect()
        };
        self.title_label.set_label(&shown);
    }

    fn update_back(&self) {
        self.back
            .set_sensitive(self.app_back.borrow().is_some() || self.view.can_go_back());
    }

    fn guard_allows_close(&self) -> bool {
        let guard = self.close_guard.borrow().clone();
        guard.is_none_or(|guard| guard())
    }

    fn say_status(&self, text: &str, class: Class) {
        self.status.set_label(text);
        self.announcer.announce(class, text);
    }

    fn go_back(&self) {
        let handler = self.app_back.borrow().clone();
        match handler {
            Some(handler) => handler(),
            None if self.view.can_go_back() => self.view.go_back(),
            None => {}
        }
    }

    /// Sends a link to the browser: through the owner's rule when it set one,
    /// otherwise only for a click. A `target=_blank` anchor or form reaches
    /// here as a new-window navigation, which the engine reports whether or
    /// not anyone clicked.
    fn open_outside(&self, uri: &str, user_gesture: bool) {
        let handler = self.open_outside.borrow().clone();
        match handler {
            Some(handler) => handler(uri.to_owned(), user_gesture),
            None if user_gesture => {
                crate::web_links::open_outside(&self.window, &self.announcer, uri)
            }
            None => {}
        }
    }

    /// Decides a navigation; true lets the view load it.
    fn navigate(&self, request: &NavigationRequest, on_telegram_link: &Rc<dyn Fn(String)>) -> bool {
        match decide_navigation(self.purpose, &request.uri, request.user_gesture) {
            Navigation::Allow if request.new_window => {
                // No second window, ever. A mini app's link to elsewhere
                // goes to the browser, by the same rule as any other link it
                // opens there; a payment's stays in this window.
                if self.purpose == WebPurpose::MiniApp {
                    self.open_outside(&request.uri, request.user_gesture);
                } else {
                    self.view.load_uri(&request.uri);
                }
                false
            }
            Navigation::Allow => true,
            Navigation::Telegram(link) => {
                on_telegram_link(link);
                false
            }
            Navigation::Outside(uri) => {
                self.open_outside(&uri, request.user_gesture);
                false
            }
            Navigation::Refuse => {
                // A refusal the user clicked is always said; one the page
                // made by itself (a redirect, the first address itself) once
                // per page, or the window would sit on "loading" for ever.
                if request.user_gesture || !self.refusal_said.replace(true) {
                    let address: String = request.uri.chars().take(200).collect();
                    self.say_status(&t!("web-refused", address = address.as_str()), Class::Info);
                }
                false
            }
        }
    }

    fn on_load(inner: &Rc<Inner>, event: LoadEvent) {
        match event {
            LoadEvent::Started => inner.load_failed.set(false),
            LoadEvent::Committed(uri) => {
                // The host of whatever document is now shown, or none: never
                // the previous page's, which a document without a host of its
                // own would otherwise go on being named by.
                inner.set_host(&host_of(&uri).unwrap_or_default());
                *inner.committed.borrow_mut() = uri;
                inner.refusal_said.set(false);
                inner.dialogs_asked.set(0);
                inner.dialogs_blocked.set(false);
                inner.update_back();
            }
            // WebKit finishes every load, including one that failed: that
            // one has been said already, and nothing new is shown.
            LoadEvent::Finished if inner.load_failed.replace(false) => {}
            LoadEvent::Finished => {
                let title = inner.title_label.label().to_string();
                let host = inner.host_label.label().to_string();
                let text = if host.is_empty() {
                    t!("web-loaded-article", title = title.as_str())
                } else {
                    t!("web-loaded", title = title.as_str(), host = host.as_str())
                };
                inner.say_status(&text, Class::Info);
                if !inner.first_load_done.replace(true) {
                    inner.view.widget.grab_focus();
                }
            }
            LoadEvent::Failed { uri, message } => {
                inner.load_failed.set(true);
                let host = host_of(&uri).unwrap_or_default();
                inner.say_status(
                    &t!(
                        "web-load-failed",
                        host = host.as_str(),
                        error = message.as_str()
                    ),
                    Class::Urgent,
                );
            }
            LoadEvent::CertificateRefused { uri } => {
                inner.load_failed.set(true);
                let host = host_of(&uri).unwrap_or_default();
                inner.say_status(
                    &t!("web-certificate-refused", host = host.as_str()),
                    Class::Urgent,
                );
            }
            LoadEvent::DownloadRefused => {
                inner.load_failed.set(true);
                inner.say_status(&t!("web-download-refused"), Class::Info);
            }
            LoadEvent::DownloadCancelled => {
                inner.say_status(&t!("web-download-refused"), Class::Info);
            }
            LoadEvent::Crashed => {
                inner.say_status(&t!("web-crashed"), Class::Urgent);
            }
        }
    }

    fn script_dialog(inner: &Rc<Inner>, dialog: ScriptDialog) {
        // A page that asks question after question would hold the keyboard
        // for ever: every question is modal. Once the user has stopped it,
        // the rest are dismissed unseen until the page loads again. Leaving
        // the page is always asked.
        let asking = dialog.kind != ScriptDialogKind::LeavePage;
        if asking && inner.dialogs_blocked.get() {
            // Dismissed once the signal has returned, never inside it:
            // WebKit releases the question itself after asking, and one
            // closed while it is still being asked is released twice (seen
            // live: the engine crashed on the next question).
            glib::idle_add_local_once(move || drop(dialog));
            return;
        }
        let offer_block = asking && inner.dialogs_asked.get() > 0;
        if asking {
            inner
                .dialogs_asked
                .set(inner.dialogs_asked.get().saturating_add(1));
        }
        let host = inner.host_label.label().to_string();
        let message = tg_core::text::sanitize_spoken(&dialog.message);
        let heading = if host.is_empty() {
            inner.heading.clone()
        } else {
            t!("web-dialog-heading", host = host.as_str())
        };
        let alert = adw::AlertDialog::new(Some(&heading), Some(&message));
        let entry = (dialog.kind == ScriptDialogKind::Prompt).then(|| {
            let entry = gtk::Entry::builder()
                .text(dialog.default_text.as_str())
                .activates_default(true)
                .build();
            entry.update_property(&[gtk::accessible::Property::Label(&message)]);
            alert.set_extra_child(Some(&entry));
            entry
        });
        match dialog.kind {
            ScriptDialogKind::Alert => {
                alert.add_response("ok", &t!("web-ok"));
                alert.set_default_response(Some("ok"));
                alert.set_close_response("ok");
            }
            ScriptDialogKind::Confirm | ScriptDialogKind::Prompt => {
                alert.add_response("cancel", &t!("common-cancel"));
                alert.add_response("ok", &t!("web-ok"));
                alert.set_default_response(Some("ok"));
                alert.set_close_response("cancel");
            }
            ScriptDialogKind::LeavePage => {
                alert.set_body(&t!("web-leave-page"));
                alert.add_response("cancel", &t!("web-stay"));
                alert.add_response("ok", &t!("web-leave"));
                alert.set_default_response(Some("cancel"));
                alert.set_close_response("cancel");
            }
        }
        if offer_block {
            alert.add_response("block", &t!("web-dialog-block"));
        }
        let window = inner.window.clone();
        let weak = Rc::downgrade(inner);
        glib::spawn_future_local(async move {
            let answer = alert.choose_future(Some(&window)).await;
            if answer == "block" {
                if let Some(inner) = weak.upgrade() {
                    inner.dialogs_blocked.set(true);
                    inner.say_status(&t!("web-dialogs-blocked"), Class::Info);
                }
                drop(dialog);
                return;
            }
            let text = entry.map(|entry| entry.text().to_string());
            dialog.answer(answer == "ok", text.as_deref());
        });
    }

    fn request_close(inner: &Rc<Inner>) {
        if inner.closing.get() || !inner.guard_allows_close() {
            return;
        }
        inner.close_now();
    }

    fn close_now(&self) {
        if self.closing.replace(true) {
            return;
        }
        self.view.stop();
        self.window.close();
    }

    fn finish(&self) {
        self.closing.set(true);
        let handlers: Vec<_> = self.on_closed.borrow_mut().drain(..).collect();
        for handler in handlers {
            handler();
        }
        // Last: the handlers above may still reach the window.
        let keep_alive = self.keep_alive.borrow_mut().take();
        drop(keep_alive);
    }
}

fn wire_keys(inner: &Rc<Inner>) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(inner);
    keys.connect_key_pressed(move |_, key, _, state| {
        use gtk::gdk::{Key, ModifierType};
        let Some(inner) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let control = state.contains(ModifierType::CONTROL_MASK);
        let alt = state.contains(ModifierType::ALT_MASK);
        match key {
            Key::Escape if !control && !alt => {
                // A page's drop-down list, or a dialog over the page,
                // answers the key itself.
                if crate::focus::focus_is_inside_popover(&inner.window) {
                    return glib::Propagation::Proceed;
                }
                if inner.app_back.borrow().is_some() {
                    inner.go_back();
                } else {
                    Inner::request_close(&inner);
                }
                glib::Propagation::Stop
            }
            Key::w | Key::W if control && !alt => {
                Inner::request_close(&inner);
                glib::Propagation::Stop
            }
            Key::F5 if !control && !alt => {
                inner.view.reload();
                glib::Propagation::Stop
            }
            Key::Left | Key::KP_Left if alt && !control => {
                inner.go_back();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    });
    inner.window.add_controller(keys);
}

#[cfg(test)]
#[path = "web_window_live_tests.rs"]
mod live_tests;
