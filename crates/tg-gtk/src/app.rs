//! Application window: the account shell, and one full chat surface per
//! account (auth stack ↔ main split view, connection status announcements,
//! online-state mirroring, shutdown draft flush).
//!
//! **Why the window holds a stack of surfaces.** Every widget below this level
//! is built against one `Arc<Session>`, so an account is a whole UI, not a
//! parameter. Every surface stays parented in one `gtk::Stack` and switching
//! accounts only changes its visible child. Only that child is mapped, which
//! is what keeps the accessibility tree honest: an account that is not on
//! screen exposes no chat list, history or composer in AT-SPI. A surface is
//! never removed and parented again, because GTK would assign its accessible
//! roles a second time (`docs/developer/user-interface.md`, "One surface per
//! account"). Surfaces are built on first visit and
//! then kept, so switching back returns to the conversation the user left
//! rather than a reloaded chat list.
//!
//! **Why nothing per-account is bound to the window.** Key controllers and
//! actions belong to the surface (`nav.*` action group, Escape, the tab keys,
//! Ctrl+F) because a window-level controller from a hidden account would keep
//! firing. Only what is genuinely global — the account switcher, Add Account,
//! close, activation and the private-call keys, which ask every account — is
//! on the window.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::gio;
use tg_core::accounts::{AccountRecord, MAX_ACCOUNTS};
use tg_core::call::{call_shortcut, CallMedia, CallShortcut, RunningCall};
use tg_core::interaction::{ConversationHost, EscapeAction, ShellTab};
use tg_core::shortcuts::{Chord, Command};
use tg_core::types::{AuthState, ChatId, ChatListKey, ConnectionState, NotificationItem};
use tg_core::Session;
use tg_i18n::t;

use crate::accounts::AccountManager;
use crate::announcer::{Announcer, Class};
use crate::prefs::Prefs;
use crate::{
    auth, calls, chat_list, chat_view, contacts, focus, group_calls, menu, notifications, search,
    settings,
};

/// One account's entire user interface.
struct SessionUi {
    root: gtk::Widget,
    /// The one strong reference to the conversation: every closure of the
    /// surface that reaches it holds it weakly (invariant 183).
    chat_view: Rc<chat_view::ChatView>,
    /// The conversation's inline host, emptied when the surface goes, so
    /// nothing else of the surface still reaches the conversation's widgets.
    conversation_page: adw::NavigationPage,
    call_coordinator: Rc<calls::Coordinator>,
    group_call_coordinator: Rc<group_calls::Coordinator>,
    chats_list: gtk::ListBox,
    /// The navigation menu model, refilled whenever the account list changes.
    navigation_menu: gio::Menu,
    open_chat: Rc<dyn Fn(tg_core::types::ChatId)>,
    /// Focuses the sign-in page's input, for a switch to an account that is
    /// not signed in: its own watcher moves focus only while it is on screen.
    focus_auth: Rc<dyn Fn()>,
    /// Split view's conversation window. Owned here because it is a second
    /// toplevel: a surface that is discarded or an application that is
    /// stopping has to take it with it, or it outlives its own widgets.
    conversation_window: adw::Window,
    /// Set when the conversation window is put away with a chat still open
    /// in it, to be shown again when the user is next on this surface's
    /// Chats tab.
    reveal_pending: Rc<Cell<bool>>,
    /// The split-view preference's listener, which moves this surface's
    /// conversation between hosts. Disconnected when the surface is
    /// discarded: the preferences outlive every surface, and a discarded one
    /// must not be reparented into its destroyed window or reopen a chat on
    /// its closed session.
    host_listener: crate::prefs::ListenerId,
}

impl SessionUi {
    fn shutdown(&self) {
        // The draft written and the open chat released, and the view let go
        // of by everything that outlives the surface.
        self.chat_view.shutdown();
        self.call_coordinator.shutdown();
        self.group_call_coordinator.shutdown();
        // Out of both hosts: the window's content goes when it is destroyed.
        self.conversation_page.set_child(None::<&gtk::Widget>);
        self.close_conversation_window();
    }

    /// Hides split view's window along with the shell window, to come back
    /// with it: the chat in it stays open.
    fn put_away_conversation_window(&self) {
        if self.conversation_window.is_visible() {
            self.conversation_window.set_visible(false);
            self.reveal_pending.set(true);
        }
    }

    /// Destroys the split-view window. `hide_on_close` keeps an ordinary
    /// close from destroying it, which is what makes it reusable — so the end
    /// of the surface has to be explicit.
    fn close_conversation_window(&self) {
        self.conversation_window.set_visible(false);
        self.conversation_window.destroy();
    }
}

/// The account shell: owns the window and decides which account's surface is
/// parented into it.
struct Shell {
    app: adw::Application,
    window: adw::ApplicationWindow,
    announcer: Announcer,
    prefs: Prefs,
    /// The application-wide microphone and speaker, shared by every surface:
    /// the device the user picks is the app's, not one account's.
    audio: crate::audio::Audio,
    accounts: Rc<AccountManager>,
    /// Keeps every cached account surface parented so GTK never has to root
    /// the same realized accessibility tree twice. Only the visible child is
    /// mapped and exposed as the active account.
    content: gtk::Stack,
    /// Shared with the shutdown listener, which has to stop every surface's
    /// calls and flush its draft even when the shell died with its window.
    views: Rc<RefCell<HashMap<u32, Rc<SessionUi>>>>,
    showing: Cell<Option<u32>>,
    notification_tasks: RefCell<HashMap<u32, glib::JoinHandle<()>>>,
}

pub fn build_window(app: &adw::Application, accounts: &Rc<AccountManager>, prefs: &Prefs) {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Lingram")
        .default_width(1000)
        .default_height(700)
        .build();

    let announcer = Announcer::new(&window);
    announcer.follow(prefs);
    apply_appearance(prefs);
    let audio = crate::audio::Audio::new(prefs);

    let content = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::None)
        .build();
    window.set_content(Some(&content));

    let shell = Rc::new(Shell {
        app: app.clone(),
        window: window.clone(),
        announcer,
        prefs: prefs.clone(),
        audio,
        accounts: Rc::clone(accounts),
        content,
        views: Rc::new(RefCell::new(HashMap::new())),
        showing: Cell::new(None),
        notification_tasks: RefCell::new(HashMap::new()),
    });

    install_account_actions(&shell);
    install_notification_action(&shell);
    install_call_keys(&shell, &window);
    notifications::probe_body_format();
    shell.sync_notification_watchers();

    // A replaced session (the sign-out of a single-account install starts a
    // fresh TDLib client) leaves every widget of that account holding a dead
    // `Arc<Session>`; the surface has to go and be built again.
    {
        let shell = Rc::downgrade(&shell);
        accounts.connect_session_replaced(move |id| {
            let Some(shell) = shell.upgrade() else {
                return;
            };
            shell.discard_view(id);
            shell.restart_notification_watcher(id);
            if shell.showing.get() == Some(id) {
                shell.showing.set(None);
                shell.show(id);
            }
        });
    }
    // A forgotten account's surface is built on a closed `Arc<Session>` over
    // a database that has just been retired. Rebuilding the menus around it
    // is not enough: without this the chat list, open conversation, history
    // and composer of an account that no longer exists stayed on screen and
    // visible, with the account radio pointing somewhere else — which is the
    // exact state "sign out" exists to prevent.
    {
        let shell = Rc::downgrade(&shell);
        accounts.connect_account_removed(move |id| {
            let Some(shell) = shell.upgrade() else {
                return;
            };
            shell.discard_view(id);
            shell.stop_notification_watcher(id);
            if shell.showing.get() == Some(id) {
                // `showing` deliberately still names the removed account:
                // that is what makes `show` treat this as a switch and say
                // where the user has landed. It is stale, and `show` knows
                // a `showing` with no view is stale.
                shell.show(shell.accounts.active());
            }
        });
    }
    // A session revoked from another device is a security-relevant event
    // with no other perceivable signal here.
    {
        let shell = Rc::downgrade(&shell);
        accounts.connect_signed_out(move |record| {
            if let Some(shell) = shell.upgrade() {
                shell.announcer.announce(
                    Class::Urgent,
                    &tg_summary::account_signed_out_announcement(&record),
                );
            }
        });
    }
    {
        let shell = Rc::downgrade(&shell);
        accounts.connect_files_kept(move |record| {
            if let Some(shell) = shell.upgrade() {
                shell.announcer.announce(
                    Class::Urgent,
                    &tg_summary::account_files_kept_announcement(&record),
                );
            }
        });
    }
    {
        let shell = Rc::downgrade(&shell);
        accounts.connect_list_changed(move || {
            if let Some(shell) = shell.upgrade() {
                shell.refresh_menus();
                shell.sync_notification_watchers();
            }
        });
    }

    // -- Shutdown: flush drafts, go offline -------------------------------
    {
        // The one strong reference to the shell outside this function: every
        // other closure holds it weakly, so the window is what keeps the shell
        // alive, and the shell dies with the window. Do not weaken this one.
        let shell = Rc::clone(&shell);
        window.connect_close_request(move |window| {
            let views: Vec<Rc<SessionUi>> = shell.views.borrow().values().cloned().collect();
            // A call window is an application window of its own, so closing
            // this one during a call does not quit Lingram. Torn down, the
            // shell would take every account's notifications with it, and
            // the call window's way back would present a disposed window,
            // leaving messaging unreachable until the call ended. So while a
            // call window is open the shell is only hidden: the call goes on
            // (a call is a window, not a mode), the way back and a second
            // launch show this window again, and once the last call window
            // has gone it is closed for real (below).
            if other_window_open(&shell.app, window.upcast_ref()) {
                for view in &views {
                    view.chat_view.flush();
                    view.put_away_conversation_window();
                }
                window.set_visible(false);
                return glib::Propagation::Stop;
            }
            // Every account's draft, not only the one on screen: a surface in
            // the background keeps the conversation it was left on, composer
            // text included.
            for view in &views {
                view.chat_view.flush();
            }
            // A split-view conversation window is transient for this one but
            // outlives it on its own; closing the shell has to take it too, or
            // a conversation is left on screen with nothing behind it.
            for view in &views {
                view.close_conversation_window();
            }
            shell.accounts.set_online(false);
            glib::Propagation::Proceed
        });
    }
    {
        // The shell window was hidden behind a call: when the call windows
        // are gone, the close the user asked for is carried out.
        let window = window.downgrade();
        app.connect_window_removed(move |app, _| {
            let app = app.clone();
            let window = window.clone();
            // After the removal has settled, and outside GTK's own handler.
            glib::idle_add_local_once(move || {
                let Some(window) = window.upgrade() else {
                    return;
                };
                if !window.is_visible() && !other_window_open(&app, window.upcast_ref()) {
                    window.close();
                }
            });
        });
    }
    SHELL_WINDOW.with(|shell_window| *shell_window.borrow_mut() = window.downgrade());
    {
        let shell = Rc::downgrade(&shell);
        window.connect_is_active_notify(move |_| {
            if let Some(shell) = shell.upgrade() {
                shell.sync_online();
            }
        });
    }

    // Native media must stop before TDLib, and TDLib must stop before its
    // process-wide C++ destructors. Register the complete order here, where
    // the shell and every per-account call coordinator are both available.
    //
    // The surfaces are held here strongly, the shell only weakly. The shell
    // dies with its window, which is closed before the application stops —
    // and a surface's call and draft still have to be stopped and written
    // then, so they cannot be reached through the shell.
    {
        let views = Rc::clone(&shell.views);
        let shell = Rc::downgrade(&shell);
        accounts.connect_shutdown(move || {
            let surfaces: Vec<Rc<SessionUi>> = views.borrow().values().cloned().collect();
            for view in surfaces {
                view.shutdown();
            }
            if let Some(shell) = shell.upgrade() {
                for (_, task) in shell.notification_tasks.borrow_mut().drain() {
                    task.abort();
                }
            }
        });
    }

    shell.show(accounts.active());
    warn_once_if_storage_is_unprotected(&shell);
    window.present();
}

thread_local! {
    /// The shell window, for a second launch to raise: `windows()` puts the
    /// most recently focused window first, which may be a call window while
    /// the shell is hidden behind it.
    static SHELL_WINDOW: RefCell<glib::WeakRef<adw::ApplicationWindow>> =
        RefCell::new(glib::WeakRef::new());
}

/// Raises the shell window if it exists, hidden or not; false when there is
/// none yet.
pub fn present_shell() -> bool {
    match SHELL_WINDOW.with(|shell_window| shell_window.borrow().upgrade()) {
        Some(window) => {
            window.present();
            true
        }
        None => false,
    }
}

/// Whether an application window other than `shell` is on screen. Every
/// such window is a call window (`calls.rs`, `group_calls.rs`).
fn other_window_open(app: &adw::Application, shell: &gtk::Window) -> bool {
    app.windows()
        .iter()
        .any(|window| window != shell && window.is_visible())
}

/// Says once, at start-up, when the message database could not be encrypted.
///
/// The answer is settled asynchronously — the key comes from the platform
/// secret store, which may need unlocking — so this waits for it rather than
/// reading a value that is still `Unknown`. Once per process and only for the
/// account on screen: four accounts on a machine with no password store have
/// one problem, not four, and a background account must not speak.
fn warn_once_if_storage_is_unprotected(shell: &Rc<Shell>) {
    thread_local! {
        static SAID: Cell<bool> = const { Cell::new(false) };
    }
    let Some(session) = shell.accounts.session(shell.accounts.active()) else {
        return;
    };
    let announcer = shell.announcer.clone();
    glib::spawn_future_local(async move {
        let mut protection = session.storage_protection();
        loop {
            let state = protection.borrow_and_update().clone();
            match state {
                tg_core::types::StorageProtection::Unknown => {}
                tg_core::types::StorageProtection::Encrypted => return,
                tg_core::types::StorageProtection::Unencrypted(reason) => {
                    if !SAID.with(|said| said.replace(true)) {
                        announcer.announce(
                            Class::Urgent,
                            &tg_summary::storage_unprotected_announcement(&reason),
                        );
                    }
                    return;
                }
            }
            if protection.changed().await.is_err() {
                return;
            }
        }
    });
}

/// The two genuinely global actions. They live on the window because there is
/// one account manager, and every surface's navigation menu points at them.
fn install_account_actions(shell: &Rc<Shell>) {
    let switch = gio::SimpleAction::new_stateful(
        "switch-account",
        Some(glib::VariantTy::UINT32),
        &shell.accounts.active().to_variant(),
    );
    switch.connect_activate({
        let shell = Rc::downgrade(shell);
        move |_, parameter| {
            let Some(id) = parameter.and_then(|p| p.get::<u32>()) else {
                return;
            };
            if let Some(shell) = shell.upgrade() {
                shell.switch(id);
            }
        }
    });
    shell.window.add_action(&switch);

    let add = gio::SimpleAction::new("add-account", None);
    add.set_enabled(shell.accounts.can_add());
    add.connect_activate({
        let shell = Rc::downgrade(shell);
        move |_, _| {
            if let Some(shell) = shell.upgrade() {
                shell.add_account();
            }
        }
    });
    shell.window.add_action(&add);
}

/// The call keys — answer, decline, mute, back to the call — in one of
/// Lingram's own windows: a private call's all four, a video chat's mute and
/// back to the call.
///
/// Asked of every account's coordinators, not only the one on screen: a call
/// rings on the account it was made to, and the user answers it from
/// wherever they are. Captured at the window, so a ringing call's
/// Ctrl+Shift+A is seen before the conversation's Attach below it.
fn install_call_keys(shell: &Rc<Shell>, window: &impl IsA<gtk::Widget>) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let shell = Rc::downgrade(shell);
    keys.connect_key_pressed(move |controller, key, _, state| {
        let Some(shell) = shell.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let Some(chord) = crate::keymap::chord_of(controller, key, state) else {
            return glib::Propagation::Proceed;
        };
        // Collected first, so nothing a call does runs with the surfaces
        // borrowed; in account order, so two accounts in calls at once
        // resolve the same way every time.
        let mut coordinators: Vec<(u32, Rc<calls::Coordinator>, Rc<group_calls::Coordinator>)> =
            shell
                .views
                .borrow()
                .iter()
                .map(|(id, view)| {
                    (
                        *id,
                        Rc::clone(&view.call_coordinator),
                        Rc::clone(&view.group_call_coordinator),
                    )
                })
                .collect();
        coordinators.sort_by_key(|(id, ..)| *id);
        if coordinators.iter().any(|(_, private, group)| {
            private.handle_shell_key(&chord) || group.handle_shell_key(&chord)
        }) {
            glib::Propagation::Stop
        } else {
            glib::Propagation::Proceed
        }
    });
    window.as_ref().add_controller(keys);
}

/// Activation target carried by every desktop notification. It includes the
/// account because background accounts have no GTK surface until visited.
fn install_notification_action(shell: &Rc<Shell>) {
    let parameter_type = glib::VariantTy::new("(uxx)").expect("notification target type");
    let action = gio::SimpleAction::new("open-notification", Some(parameter_type));
    action.connect_activate({
        let shell = Rc::downgrade(shell);
        move |_, parameter| {
            let Some((account_id, chat_id, _message_id)) =
                parameter.and_then(|value| value.get::<(u32, i64, i64)>())
            else {
                return;
            };
            let Some(shell) = shell.upgrade() else {
                return;
            };
            // This action is exported on the session bus, so the parameter is
            // not necessarily one of ours: it is only an activation if it
            // names a notification this process actually published.
            if !notifications::was_published((account_id, chat_id, _message_id)) {
                tracing::warn!(
                    account = account_id,
                    "ignoring an open-notification activation this application did not send"
                );
                return;
            }
            shell.switch(account_id);
            if let Some(view) = shell.view(account_id) {
                // The main window first: in split view opening the chat
                // presents the conversation window, and the window presented
                // last is the one that gets the keyboard.
                shell.window.present();
                (view.open_chat)(chat_id);
            }
        }
    });
    shell.app.add_action(&action);
}

impl Shell {
    fn view(&self, id: u32) -> Option<Rc<SessionUi>> {
        self.views.borrow().get(&id).map(Rc::clone)
    }

    fn discard_view(&self, id: u32) {
        // Out of the map before anything is done to it: closing its window
        // can run handlers that read the surfaces back.
        let view = self.views.borrow_mut().remove(&id);
        if let Some(view) = view {
            self.prefs.disconnect(view.host_listener);
            // The same teardown as the application's own shutdown, so the two
            // cannot drift apart: the draft written, a running call's native
            // media stopped and its window closed — nothing else owns them
            // once the surface is gone — and the conversation window
            // destroyed.
            view.shutdown();
            self.content.remove(&view.root);
        }
    }

    /// Whether the user is in this application's shell or in a split-view
    /// conversation window — either is "here". A closed conversation's
    /// window is only hidden, and may still say it is active.
    fn any_window_active(&self) -> bool {
        focus::user_is_in(self.window.upcast_ref())
            || self
                .views
                .borrow()
                .values()
                .any(|view| focus::user_is_in(view.conversation_window.upcast_ref()))
    }

    /// Mirrors window activation onto TDLib's `online`. Asked of every window
    /// at once: moving from the shell into the conversation window (or back)
    /// deactivates one before or after it activates the other, and either
    /// order must leave the account online.
    fn sync_online(&self) {
        self.accounts.set_online(self.any_window_active());
    }

    /// Parents an account's surface into the window, building it on first
    /// visit. Focus and the switch announcement follow, because a change of
    /// account with no spoken confirmation is invisible to this app's user.
    fn show(self: &Rc<Self>, id: u32) {
        let previous = self.showing.get();
        // `showing` names the account whose surface is parented and visible.
        // When that surface has been discarded the name outlives the thing,
        // and returning early here leaves the stack showing whatever child
        // happens to be left — or, once an id is reused, silently re-presents
        // a removed account's cached surface as the new empty slot.
        let showing_is_live = previous.is_some_and(|id| self.views.borrow().contains_key(&id));
        if previous == Some(id) && showing_is_live {
            return;
        }
        let Some(session) = self.accounts.session(id) else {
            return;
        };
        let view = match self.view(id) {
            Some(view) => view,
            None => {
                let view = Rc::new(build_session_ui(self, id, &session));
                self.content
                    .add_named(&view.root, Some(&format!("account-{id}")));
                self.views.borrow_mut().insert(id, Rc::clone(&view));
                view
            }
        };

        self.content.set_visible_child(&view.root);
        self.showing.set(Some(id));
        if previous != Some(id) {
            // A connection change held back for the account just left is no
            // longer this user's business (`Class::Connection`), and neither
            // are its messages still held for their window: a background
            // account never speaks, and they stay unread there.
            self.announcer.withdraw(Class::Connection);
            self.announcer.withdraw(Class::Incoming);
        }
        self.sync_online();
        self.refresh_menus();

        // Returning to a surface that is already signed in has no state
        // change to move focus for; claim it here instead. A surface showing
        // the sign-in screen focuses its own entry when its state watcher
        // next runs.
        if previous.is_some() && *session.auth_state().borrow() == AuthState::Ready {
            focus::focus_list(&view.chats_list);
            if let Some(record) = self.accounts.record(id) {
                self.announcer.announce(
                    Class::Urgent,
                    &tg_summary::account_switch_announcement(&record, self.accounts.position(id)),
                );
            }
        } else if previous.is_some() {
            // A surface showing the sign-in screen moved no focus while it was
            // in the background, so it is placed here, on the page's input.
            (view.focus_auth)();
        }
    }

    fn switch(self: &Rc<Self>, id: u32) {
        if self.accounts.set_active(id) {
            self.show(id);
        }
    }

    fn add_account(self: &Rc<Self>) {
        use tg_core::accounts::AddError;
        let refusal = match self.accounts.add() {
            Ok(id) => {
                self.switch(id);
                return;
            }
            Err(AddError::Full) => tg_summary::accounts_full_message(MAX_ACCOUNTS),
            Err(AddError::NumbersUsedUp) => t!(
                "accounts-not-added",
                reason = t!("accounts-numbers-used-up")
            ),
            Err(AddError::Directory(error)) => {
                t!("accounts-not-added", reason = error.to_string())
            }
        };
        self.announcer.announce(Class::Urgent, &refusal);
    }

    /// Abandons an account being added and returns to `fallback` — the
    /// account its Cancel button names — or, when that one has gone since
    /// the button was built, to whichever account is left.
    fn cancel_account(self: &Rc<Self>, id: u32, fallback: u32) {
        let shell = Rc::clone(self);
        glib::spawn_future_local(async move {
            // `showing` deliberately still names the cancelled account: it is
            // what makes `show` treat the return as a switch and say where the
            // user landed.
            shell.discard_view(id);
            // Made active before the removal, so the removal's own handler
            // (`connect_account_removed`) lands on it and nothing switches
            // twice.
            let destination = shell
                .accounts
                .ids()
                .into_iter()
                .filter(|other| *other != id)
                .find(|other| *other == fallback)
                .or_else(|| shell.accounts.ids().into_iter().find(|other| *other != id));
            if let Some(destination) = destination {
                shell.accounts.set_active(destination);
            }
            let next = Rc::clone(&shell.accounts)
                .remove(id)
                .await
                .unwrap_or_else(|| destination.unwrap_or(id));
            // A slot that could not be let go of is still registered, and a
            // destination removed meanwhile is not: show only what is there.
            if shell.accounts.set_active(next) {
                shell.show(next);
            }
        });
    }

    /// Rewrites every surface's navigation menu and re-checks the radio item
    /// of the active account.
    fn refresh_menus(&self) {
        let records = self.accounts.records();
        let can_add = self.accounts.can_add();
        for view in self.views.borrow().values() {
            fill_navigation_menu(&view.navigation_menu, &records, can_add);
        }
        if let Some(action) = self.window.lookup_action("switch-account") {
            action.change_state(&self.accounts.active().to_variant());
        }
        if let Some(action) = self.window.lookup_action("add-account") {
            if let Ok(action) = action.downcast::<gio::SimpleAction>() {
                action.set_enabled(self.accounts.can_add());
            }
        }
    }

    fn sync_notification_watchers(self: &Rc<Self>) {
        let ids = self.accounts.ids();
        // Listed first and stopped after, so nothing outside the map runs
        // while it is borrowed.
        let stale: Vec<u32> = self
            .notification_tasks
            .borrow()
            .keys()
            .copied()
            .filter(|id| !ids.contains(id))
            .collect();
        for id in stale {
            self.stop_notification_watcher(id);
        }
        for id in ids {
            if !self.notification_tasks.borrow().contains_key(&id) {
                self.start_notification_watcher(id);
            }
        }
    }

    /// Stops one account's notification watcher. Its `Arc<Session>` is dead
    /// and its database gone, so the task can only ever fail from here.
    fn stop_notification_watcher(&self, id: u32) {
        if let Some(task) = self.notification_tasks.borrow_mut().remove(&id) {
            task.abort();
        }
        // Nothing will withdraw them now, and none of them can be opened.
        notifications::withdraw_account(&self.app, id);
    }

    fn restart_notification_watcher(self: &Rc<Self>, id: u32) {
        if let Some(task) = self.notification_tasks.borrow_mut().remove(&id) {
            task.abort();
        }
        self.start_notification_watcher(id);
    }

    fn start_notification_watcher(self: &Rc<Self>, id: u32) {
        let Some(session) = self.accounts.session(id) else {
            return;
        };
        // Subscribe before taking the snapshot so an update cannot fall into
        // a gap. Snapshot keys are deliberately considered already handled:
        // TDLib replays them on startup and reconnect.
        let mut events = session.subscribe(tg_core::events::EventFilter::Notifications);
        let mut seen: std::collections::HashSet<_> = session
            .store
            .notifications()
            .into_iter()
            .map(|item| item.key)
            .collect();
        let mut synchronized = session.store.notifications_synchronized();
        let weak = Rc::downgrade(self);
        let task = glib::spawn_future_local(async move {
            while let Some(event) = events.recv().await {
                let Some(shell) = weak.upgrade() else {
                    break;
                };
                let (key, removed) = match event {
                    tg_core::events::SemanticEvent::NotificationChanged { key, removed } => {
                        (key, removed)
                    }
                    tg_core::events::SemanticEvent::NotificationsSynchronized {
                        removed,
                        active,
                    } => {
                        for key in removed {
                            notifications::withdraw(&shell.app, id, key);
                        }
                        // Exactly the snapshot TDLib replayed, not the store
                        // as it reads now: a notification added since is in
                        // the store already, its own event queued behind this
                        // one, and taking it as seen would drop it unshown.
                        seen = active.into_iter().collect();
                        synchronized = true;
                        continue;
                    }
                    _ => continue,
                };
                if !synchronized {
                    if removed {
                        seen.remove(&key);
                    } else {
                        seen.insert(key);
                    }
                    continue;
                }
                if removed {
                    seen.remove(&key);
                    notifications::withdraw(&shell.app, id, key);
                    continue;
                }
                if !seen.insert(key) {
                    continue;
                }
                let Some(item) = session.store.notification(key) else {
                    continue;
                };
                if notifications::is_stale(&item) {
                    session.remove_notification(key);
                    continue;
                }
                if shell.suppress_notification(id, &item, &session) {
                    continue;
                }
                notifications::send(&shell.app, id, &session, &item);
            }
        });
        self.notification_tasks.borrow_mut().insert(id, task);
    }

    fn suppress_notification(
        &self,
        account_id: u32,
        item: &NotificationItem,
        session: &Session,
    ) -> bool {
        if *session.connection_state().borrow() != ConnectionState::Ready {
            return true;
        }
        // In split view the chat being read is in its own window, and the
        // shell window is not the active one while the user types there. A
        // hidden window can keep `is_active` until its focus-out arrives, so
        // each is asked whether the user is in it.
        self.showing.get() == Some(account_id)
            && self.view(account_id).is_some_and(|view| {
                (focus::user_is_in(self.window.upcast_ref())
                    || focus::user_is_in(view.conversation_window.upcast_ref()))
                    && view.chat_view.current_chat_id() == item.chat_id
            })
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        for (_, task) in self.notification_tasks.get_mut().drain() {
            task.abort();
        }
    }
}

/// Fills the navigation menu: places, then one radio item per account, then
/// Add Account while the cap allows it.
///
/// The account items are a stateful radio group, so a screen reader announces
/// which account is current from the item's own state — the labels must not
/// repeat it (`tg_summary::account_menu_label`).
pub(crate) fn fill_navigation_menu(menu: &gio::Menu, accounts: &[AccountRecord], can_add: bool) {
    menu.remove_all();

    let places = gio::Menu::new();
    places.append(Some(&t!("app-menu-chats")), Some("nav.chat-list"));
    places.append(
        Some(&t!("app-menu-archived-chats")),
        Some("nav.archived-chats"),
    );
    places.append(
        Some(&t!("app-menu-saved-messages")),
        Some("nav.saved-messages"),
    );
    places.append(Some(&t!("app-menu-read-all")), Some("nav.read-all"));
    menu.append_section(None, &places);

    // Creating a chat is where Telegram Desktop puts it: in the menu behind
    // the hamburger, above the account switcher.
    let create = gio::Menu::new();
    create.append(Some(&t!("app-menu-new-group")), Some("nav.new-group"));
    create.append(Some(&t!("app-menu-new-channel")), Some("nav.new-channel"));
    menu.append_section(None, &create);

    let premium = gio::Menu::new();
    premium.append(Some(&t!("app-menu-premium")), Some("nav.premium"));
    menu.append_section(None, &premium);

    let switcher = gio::Menu::new();
    for (position, record) in accounts.iter().enumerate() {
        let item = gio::MenuItem::new(
            Some(&tg_summary::account_menu_label(record, position)),
            None,
        );
        item.set_action_and_target_value(Some("win.switch-account"), Some(&record.id.to_variant()));
        switcher.append_item(&item);
    }
    menu.append_section(Some(&t!("app-menu-accounts")), &switcher);

    if can_add {
        let add = gio::Menu::new();
        add.append(Some(&t!("app-menu-add-account")), Some("win.add-account"));
        menu.append_section(None, &add);
    }
}

/// Builds one account's whole surface: sign-in screen, chat list, search,
/// conversation, settings and the focus order that binds them.
fn build_session_ui(shell: &Rc<Shell>, id: u32, session: &Arc<Session>) -> SessionUi {
    let announcer = shell.announcer.clone();
    let prefs = &shell.prefs;
    let window = &shell.window;

    // -- Main (post-auth) layout ------------------------------------------
    let gtk_window: gtk::Window = window.clone().upcast();
    let call_coordinator = calls::Coordinator::new(
        &shell.app,
        &gtk_window,
        session,
        &announcer,
        prefs,
        &shell.audio,
    );
    let chat_view = Rc::new(chat_view::build(
        session,
        &announcer,
        &gtk_window,
        prefs,
        &shell.audio,
    ));
    let group_call_coordinator = group_calls::Coordinator::new(
        &shell.app,
        &gtk_window,
        session,
        &announcer,
        prefs,
        &shell.audio,
    );

    // Every way of starting a call — the conversation header, the chat
    // list's Call submenu and the two start-call keys — comes through here,
    // the one place that sees both coordinators: one call at a time, of
    // either kind, and a second one brings the running call's window up
    // (`tg_core::call::call_shortcut`). The chat is resolved when it acts,
    // so a menu opened before a video chat ended cannot join a call that is
    // gone.
    let start_call: Rc<dyn Fn(CallMedia, Option<ChatId>)> = {
        let session = Arc::clone(session);
        let announcer = announcer.clone();
        let prefs = prefs.clone();
        let call_coordinator = Rc::clone(&call_coordinator);
        let group_call_coordinator = Rc::clone(&group_call_coordinator);
        Rc::new(move |media, chat_id| {
            let offer = chat_id
                .and_then(|chat_id| session.store.chat(chat_id))
                .map(|chat| calls::call_offer(&session, &chat));
            let running = if call_coordinator.is_busy() {
                Some(RunningCall::Private)
            } else {
                group_call_coordinator
                    .active_call_id()
                    .map(|group_call_id| RunningCall::VideoChat { group_call_id })
            };
            match (call_shortcut(media, offer.as_ref(), running), chat_id) {
                (CallShortcut::Person { user_id, video }, _) => {
                    call_coordinator.start_outgoing(user_id, video);
                }
                (CallShortcut::VideoChat(entry), Some(chat_id)) => {
                    group_call_coordinator.activate(chat_id, entry);
                }
                (CallShortcut::VideoChat(_), None) => {}
                (CallShortcut::Refuse(refusal), _) => announcer.announce(
                    Class::Urgent,
                    &tg_summary::call_refusal(refusal, &prefs.keymap()),
                ),
                (CallShortcut::Busy(running), _) => {
                    announcer.announce(Class::Urgent, &tg_summary::call_already_running());
                    match running {
                        RunningCall::Private => call_coordinator.present_window(),
                        RunningCall::VideoChat { .. } => group_call_coordinator.present_window(),
                    }
                }
            }
        })
    };
    chat_view.connect_call({
        let start_call = Rc::clone(&start_call);
        let chat_view = Rc::downgrade(&chat_view);
        move |_, video| {
            if let Some(chat_view) = chat_view.upgrade() {
                let media = if video {
                    CallMedia::Video
                } else {
                    CallMedia::Voice
                };
                start_call(media, Some(chat_view.current_chat_id()));
            }
        }
    });
    chat_view.connect_video_chat({
        let start_call = Rc::clone(&start_call);
        move |chat_id, _| start_call(CallMedia::Voice, Some(chat_id))
    });

    let chats = Rc::new(chat_list::build(session, &announcer, &gtk_window, prefs));

    // One call at a time, of either kind: while either coordinator holds a
    // call, neither the conversation header nor the chat list's Call submenu
    // offers a way to start another. The two are combined here because "in
    // a call" is a fact about the application, not about one coordinator
    // (`tg_core::call::call_controls`).
    {
        let private = Rc::downgrade(&call_coordinator);
        let group = Rc::downgrade(&group_call_coordinator);
        let apply: Rc<dyn Fn()> = Rc::new({
            let chat_view = Rc::downgrade(&chat_view);
            let chats = Rc::downgrade(&chats);
            move || {
                let running = if private.upgrade().is_some_and(|c| c.is_busy()) {
                    Some(RunningCall::Private)
                } else {
                    group
                        .upgrade()
                        .and_then(|c| c.active_call_id())
                        .map(|group_call_id| RunningCall::VideoChat { group_call_id })
                };
                if let Some(chat_view) = chat_view.upgrade() {
                    chat_view.set_call_in_progress(running.is_some());
                }
                if let Some(chats) = chats.upgrade() {
                    chats.set_running_call(running);
                }
            }
        });
        call_coordinator.connect_busy_changed({
            let apply = Rc::clone(&apply);
            move |_| apply()
        });
        group_call_coordinator.connect_busy_changed({
            let apply = Rc::clone(&apply);
            move |_| apply()
        });
    }
    chats.connect_call({
        let start_call = Rc::clone(&start_call);
        move |media, chat_id| start_call(media, Some(chat_id))
    });

    let connection_label = gtk::Label::builder()
        .label("")
        .xalign(0.0)
        .css_classes(["dim-label", "caption", "connection-status"])
        .build();
    // A status region's accessible name must stay its live text — giving it a
    // fixed label would make Orca read "Connection status" instead of the
    // state that just changed.
    connection_label.set_accessible_role(gtk::AccessibleRole::Status);

    // -- Search ------------------------------------------------------------
    let search = Rc::new(search::build(session, &announcer, prefs));

    // The results replace the chat list while a query is active, so the
    // sidebar never presents two lists of chats at once.
    let sidebar_stack = gtk::Stack::new();
    sidebar_stack.add_named(&chats.root, Some("chats"));
    sidebar_stack.add_named(&search.results, Some("results"));
    {
        let sidebar_stack = sidebar_stack.clone();
        search.connect_active(move |active| {
            sidebar_stack.set_visible_child_name(if active { "results" } else { "chats" });
        });
    }

    // The Chats tab's list in view: the search results while a search has
    // replaced the chat list, the chat list otherwise. Opening a result does
    // not end the search, so whatever returns from a chat opened there has to
    // ask: the chat list is then a hidden stack child.
    let focus_chats_tab: Rc<dyn Fn()> = {
        let sidebar_stack = sidebar_stack.clone();
        let chats_list = chats.list.clone();
        let results_list = search.list.clone();
        Rc::new(move || {
            if sidebar_stack.visible_child_name().as_deref() == Some("results") {
                focus::focus_list(&results_list);
            } else {
                focus::focus_list(&chats_list);
            }
        })
    };

    // NOTE: never give a container the Presentation role — GTK drops the
    // whole subtree from the accessibility tree, not just the node.
    let navigation_menu = gio::Menu::new();
    fill_navigation_menu(
        &navigation_menu,
        &shell.accounts.records(),
        shell.accounts.can_add(),
    );
    let navigation_button = navigation_button(&navigation_menu);

    // The places actions are this surface's own: a hidden account's copy must
    // not answer for the one on screen, so they hang off the surface root
    // rather than the window.
    let navigation_actions = gio::SimpleActionGroup::new();
    let chat_list_action = gio::SimpleAction::new("chat-list", None);
    chat_list_action.connect_activate({
        let chats = Rc::clone(&chats);
        let search = Rc::clone(&search);
        move |_, _| {
            search.reset();
            chats.show_list(ChatListKey::Main);
        }
    });
    navigation_actions.add_action(&chat_list_action);
    let archived_chats = gio::SimpleAction::new("archived-chats", None);
    archived_chats.connect_activate({
        let chats = Rc::clone(&chats);
        let search = Rc::clone(&search);
        move |_, _| {
            search.reset();
            chats.show_list(ChatListKey::Archive);
        }
    });
    navigation_actions.add_action(&archived_chats);

    // The header row: the menu, then the app's name as paint — the window
    // title already says it, so it is not said again.
    let sidebar_header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    sidebar_header.add_css_class("sidebar-header");
    sidebar_header.append(&navigation_button);
    sidebar_header.append(&crate::style::visual_label("Lingram", &["app-title"]));

    let sidebar_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sidebar_box.append(&sidebar_header);
    sidebar_box.append(&connection_label);
    sidebar_box.append(&search.entry);
    sidebar_box.append(&sidebar_stack);

    /// Opens a chat, optionally scoped to one of its forum topics.
    type OpenScoped = Rc<dyn Fn(tg_core::types::ChatId, Option<tg_core::types::ForumTopic>)>;

    let conversation_page = adw::NavigationPage::new(&chat_view.root, &t!("app-conversation"));
    // A forum supergroup has no single history, so opening one opens its
    // topic list instead of a conversation. It is a page of its own in the
    // same content slot: the split view already attaches and detaches one
    // page there, and a forum simply has one more rung on the way in.
    let topics = crate::topics::build(session, &announcer, window.upcast_ref::<gtk::Window>());
    let topics_page = adw::NavigationPage::new(&topics.root, &t!("app-topics"));
    let split = adw::NavigationSplitView::builder()
        .sidebar(&adw::NavigationPage::new(&sidebar_box, &t!("app-sidebar")))
        .build();
    split.set_show_content(false);

    // -- Split view: the conversation in a window of its own ---------------
    //
    // The same conversation widget, hosted somewhere else. A separate window
    // is a keyboard decision rather than a visual one: it is the only
    // container GTK offers that Tab cannot walk out of, so the conversation's
    // own controls are all focus can reach until Escape closes it. Which host
    // is in use is `tg_core::interaction::ConversationHost`; the widget is
    // moved only when that changes, never per chat, because reparenting a
    // realized subtree makes GTK assign its accessibility roles again.
    // Deliberately **not** an `ApplicationWindow`: a window added to the
    // application keeps it alive until it is destroyed, and this one is only
    // ever hidden. Closing Lingram would then quit nothing.
    let conversation_window = adw::Window::builder()
        .transient_for(window)
        .hide_on_close(true)
        .title(t!("app-conversation"))
        .default_width(760)
        .default_height(700)
        .build();
    // Deliberately not modal: a modal conversation would also block the call
    // window, and a call is the one thing that must stay reachable.
    //
    // Announcements have to be able to come from it too, or everything the
    // conversation says would be emitted in the window the user just left.
    announcer.add_root(&conversation_window);
    // A call can ring while the user is in here, and a controller on the
    // shell window never sees a key pressed in another window.
    install_call_keys(shell, &conversation_window);
    let host = Rc::new(Cell::new(ConversationHost::Inline));
    // A chat that was open when split view moved the conversation into its
    // own window, waiting to be shown there until the user is next on this
    // surface's Chats tab (see the preference's listener below).
    let reveal_pending = Rc::new(Cell::new(false));

    // Every closure below that reaches the conversation holds it, its page
    // and its widgets weakly. They are kept by the chat list, the search, the
    // topic list, the tab stops on the conversation's own widgets and the
    // controllers on its root, so a strong one kept a discarded surface's
    // conversation alive: the view itself through a cycle, its widgets
    // through whatever else of the surface was still held (invariant 183).
    // `SessionUi::chat_view` is the one strong reference.
    let place_conversation: Rc<dyn Fn(ConversationHost)> = Rc::new({
        let page = conversation_page.downgrade();
        let conversation_window = conversation_window.clone();
        let root = chat_view.root.downgrade();
        let split = split.downgrade();
        move |host| {
            let (Some(page), Some(root), Some(split)) =
                (page.upgrade(), root.upgrade(), split.upgrade())
            else {
                return;
            };
            match host {
                ConversationHost::SeparateWindow => {
                    split.set_show_content(false);
                    split.set_content(None::<&adw::NavigationPage>);
                    page.set_child(None::<&gtk::Widget>);
                    conversation_window.set_content(Some(&root));
                }
                ConversationHost::Inline => {
                    conversation_window.set_visible(false);
                    conversation_window.set_content(None::<&gtk::Widget>);
                    page.set_child(Some(&root));
                }
            }
        }
    });

    // The conversation page is not attached at all until a chat is chosen.
    // This keeps its history, composer and recorder out of both the visual
    // layout and the AT-SPI tree while the user is on the chat list. The
    // separate window is hidden for the same reason.
    let split_weak = split.downgrade();
    // Opening a topic's conversation, from the topic list. Split out from
    // `open_conversation` because it must not consult `shows_topics` again —
    // that is what it just came from.
    let open_scoped: OpenScoped = Rc::new({
        let conversation_page = conversation_page.downgrade();
        let conversation_window = conversation_window.clone();
        let chat_view = Rc::downgrade(&chat_view);
        let host = Rc::clone(&host);
        let split_weak = split_weak.clone();
        let reveal_pending = Rc::clone(&reveal_pending);
        move |chat_id, topic| {
            let (Some(split), Some(chat_view), Some(conversation_page)) = (
                split_weak.upgrade(),
                chat_view.upgrade(),
                conversation_page.upgrade(),
            ) else {
                return;
            };
            reveal_pending.set(false);
            let plan = tg_core::interaction::open_conversation(host.get());
            if plan.attach_inline_page {
                split.set_content(Some(&conversation_page));
                split.set_show_content(true);
            }
            if plan.present_window {
                conversation_window.present();
            }
            match topic {
                Some(topic) => chat_view.open_topic(chat_id, &topic),
                None => chat_view.open(chat_id),
            }
        }
    });

    let open_conversation: Rc<dyn Fn(tg_core::types::ChatId)> = Rc::new({
        let topics_page = topics_page.clone();
        let topics = Rc::clone(&topics);
        let session = Arc::clone(session);
        let open_scoped = Rc::clone(&open_scoped);
        let split_weak = split_weak.clone();
        let closing_view = Rc::downgrade(&chat_view);
        move |chat_id| {
            // A forum shows its topics, whichever host the conversation
            // itself uses: the list is a step *before* the conversation, not
            // a different place to put it.
            if session.shows_topics(chat_id) {
                let (Some(split), Some(closing_view)) =
                    (split_weak.upgrade(), closing_view.upgrade())
                else {
                    return;
                };
                // Close whatever conversation is open first. Swapping the
                // page alone leaves `ChatView` holding the old chat and
                // TDLib's `openChat` for it, so its notifications go on being
                // suppressed as if it were still on screen — and in split
                // view its window would still be showing it.
                if closing_view.is_open() {
                    closing_view.close();
                }
                split.set_content(Some(&topics_page));
                split.set_show_content(true);
                topics.open(chat_id);
                return;
            }
            open_scoped(chat_id, None);
        }
    });
    {
        let open_scoped = Rc::clone(&open_scoped);
        topics.connect_open(move |chat_id, topic| {
            open_scoped(chat_id, Some(topic));
        });
    }
    {
        // Escape at the topic list is the rung above the conversation's: it
        // detaches the page and returns to the chat list, exactly as closing
        // a conversation does.
        let focus_chats_tab = Rc::clone(&focus_chats_tab);
        let split_weak = split_weak.clone();
        // Weak: the list keeps this callback, so a strong one is a cycle.
        let topics_for_close = Rc::downgrade(&topics);
        topics.connect_close(move || {
            if let Some(topics) = topics_for_close.upgrade() {
                topics.close();
            }
            if let Some(split) = split_weak.upgrade() {
                split.set_show_content(false);
                split.set_content(None::<&adw::NavigationPage>);
            }
            focus_chats_tab();
        });
    }
    {
        let open = Rc::clone(&open_conversation);
        chats.connect_open(move |chat_id| open(chat_id));
    }
    {
        let chat_view = Rc::downgrade(&chat_view);
        chats.connect_deleted(move |chat_id| {
            if let Some(chat_view) = chat_view.upgrade() {
                if chat_view.current_chat_id() == chat_id {
                    chat_view.close();
                }
            }
        });
    }
    {
        // Escape is resolved once for this surface, from the conversation's
        // context. A chat-row confirmation is presented into the same window,
        // so it has to hold that context while it is up or Escape would close
        // the conversation behind the dialog.
        let chat_view = Rc::downgrade(&chat_view);
        chats.connect_modal(move |open| {
            if let Some(chat_view) = chat_view.upgrade() {
                chat_view.set_dialog_open(open);
            }
        });
    }
    {
        let open = Rc::clone(&open_conversation);
        search.connect_open(move |chat_id| open(chat_id));
    }

    // TDLib models Saved Messages as the ordinary private chat with the
    // signed-in user. The action resolves that chat lazily so it also works
    // when it has never appeared in the main chat list.
    let saved_messages = gio::SimpleAction::new("saved-messages", None);
    saved_messages.connect_activate({
        let session = Arc::clone(session);
        let open = Rc::clone(&open_conversation);
        let announcer = announcer.clone();
        move |action, _| {
            action.set_enabled(false);
            let action = action.clone();
            let session = Arc::clone(&session);
            let open = Rc::clone(&open);
            let announcer = announcer.clone();
            glib::spawn_future_local(async move {
                announcer.announce(Class::Info, &t!("app-opening-saved-messages"));
                match session.saved_messages_chat_id().await {
                    Ok(chat_id) => open(chat_id),
                    Err(error) => announcer.announce(
                        Class::Urgent,
                        &t!("app-saved-messages-failed", error = error.to_string()),
                    ),
                }
                action.set_enabled(true);
            });
        }
    });
    navigation_actions.add_action(&saved_messages);

    // -- New Group / New Channel -------------------------------------------
    //
    // Per surface, like the other places actions: a hidden account's copy
    // must not create a chat in the account on screen.
    for (name, kind) in [
        ("new-group", tg_core::chat_admin::NewChatKind::Group),
        ("new-channel", tg_core::chat_admin::NewChatKind::Channel),
    ] {
        let action = gio::SimpleAction::new(name, None);
        action.connect_activate({
            let session = Arc::clone(session);
            let announcer = announcer.clone();
            // Weak: this action group hangs off the account surface, which
            // is inside the window it would otherwise keep alive.
            let window = gtk_window.downgrade();
            let open = Rc::clone(&open_conversation);
            move |_, _| {
                let Some(window) = window.upgrade() else {
                    return;
                };
                let open_created = Rc::clone(&open);
                // A new channel opens straight into its own settings, where
                // its type and public link are chosen: a channel nobody can
                // find is not finished being created.
                let session_for_edit = Arc::clone(&session);
                let announcer_for_edit = announcer.clone();
                let window_for_edit = window.clone();
                let open_upgraded = Rc::clone(&open);
                crate::chat_create::present(&session, &announcer, &window, kind, move |chat_id| {
                    open_created(chat_id);
                    if kind == tg_core::chat_admin::NewChatKind::Channel {
                        let open_upgraded = Rc::clone(&open_upgraded);
                        crate::chat_edit::present(
                            &session_for_edit,
                            &announcer_for_edit,
                            &window_for_edit,
                            chat_id,
                            move |new_chat_id| open_upgraded(new_chat_id),
                            || {},
                        );
                    }
                });
            }
        });
        navigation_actions.add_action(&action);
    }

    // -- Mark all as read -----------------------------------------------------
    //
    // Acts on the list on screen, after a question: every unread chat in it
    // changes at once, and nothing undoes that.
    let read_all = gio::SimpleAction::new("read-all", None);
    read_all.connect_activate({
        let session = Arc::clone(session);
        let announcer = announcer.clone();
        let window = gtk_window.downgrade();
        let chats_selection = chats.selection_handle();
        move |_, _| {
            let Some(window) = window.upgrade() else {
                return;
            };
            let list = chats_selection
                .current_list()
                .unwrap_or(tg_core::types::ChatListKey::Main);
            let session = Arc::clone(&session);
            let announcer = announcer.clone();
            glib::spawn_future_local(async move {
                let dialog = adw::AlertDialog::new(
                    Some(&if list == tg_core::types::ChatListKey::Archive {
                        t!("app-read-all-archive-heading")
                    } else {
                        t!("app-read-all-heading")
                    }),
                    Some(&t!("app-read-all-body")),
                );
                dialog.add_response("cancel", &t!("common-cancel"));
                dialog.add_response("read", &t!("app-read-all-confirm"));
                dialog.set_default_response(Some("cancel"));
                dialog.set_close_response("cancel");
                if dialog.choose_future(Some(&window)).await != "read" {
                    return;
                }
                match session.read_chat_list(list).await {
                    Ok(()) => announcer.announce(Class::Info, &t!("app-read-all-done")),
                    Err(error) => announcer.announce(
                        Class::Urgent,
                        &t!("app-read-all-failed", error = error.to_string()),
                    ),
                }
            });
        }
    });
    navigation_actions.add_action(&read_all);

    // -- Telegram Premium ----------------------------------------------------
    //
    // Per surface: the page is the account's own, and its payment link opens
    // in this account's conversation.
    let premium = gio::SimpleAction::new("premium", None);
    premium.connect_activate({
        let session = Arc::clone(session);
        let announcer = announcer.clone();
        let window = gtk_window.downgrade();
        let chat_view = Rc::downgrade(&chat_view);
        move |_, _| {
            let Some(window) = window.upgrade() else {
                return;
            };
            let chat_view = chat_view.clone();
            crate::premium::present(
                &window,
                &session,
                &announcer,
                Rc::new(move |link| {
                    if let Some(chat_view) = chat_view.upgrade() {
                        chat_view.follow_link(link);
                    }
                }),
            );
        }
    });
    navigation_actions.add_action(&premium);

    // -- Tabs: Chats | Contacts | Settings --------------------------------
    // `adw::ViewStack` + `ViewSwitcher` give a real tab list to assistive
    // technology (roles `tab list`/`tab`), and Next tab / Previous tab
    // (Ctrl+Tab, Ctrl+Shift+Tab) walk them without hunting for the switcher.
    let call_media = call_coordinator.native();
    let settings_view = Rc::new(settings::build(
        session,
        &announcer,
        prefs,
        &shell.audio,
        &gtk_window,
        call_media.as_ref(),
    ));
    let contacts_view = Rc::new(contacts::build(session, &announcer, prefs, &gtk_window));
    let tabs = adw::ViewStack::new();
    tabs.add_titled(
        &split,
        Some(ShellTab::Chats.id()),
        &shell_tab_label(ShellTab::Chats),
    );
    tabs.add_titled(
        &contacts_view.root,
        Some(ShellTab::Contacts.id()),
        &shell_tab_label(ShellTab::Contacts),
    );
    tabs.add_titled(
        &settings_view.root,
        Some(ShellTab::Settings.id()),
        &shell_tab_label(ShellTab::Settings),
    );
    tabs.set_visible_child_name(ShellTab::Chats.id());

    let switcher = adw::ViewSwitcher::builder()
        .stack(&tabs)
        .policy(adw::ViewSwitcherPolicy::Wide)
        .build();
    switcher.set_halign(gtk::Align::Center);
    switcher.set_hexpand(true);
    let switcher_bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    switcher_bar.add_css_class("top-bar");
    switcher_bar.append(&switcher);

    // A contact's conversation opens on the Chats tab, where the
    // conversation is: the user asked for that chat, not for the tab they
    // were on.
    contacts_view.connect_open({
        let open = Rc::clone(&open_conversation);
        let tabs = tabs.clone();
        move |chat_id| {
            tabs.set_visible_child_name(ShellTab::Chats.id());
            open(chat_id);
        }
    });
    contacts_view.connect_call({
        let start_call = Rc::clone(&start_call);
        move |media, chat_id| start_call(media, Some(chat_id))
    });
    // A row's "last seen" is redrawn whenever the tab comes into view, by
    // whatever means: the tab keys or the tab list itself.
    tabs.connect_visible_child_name_notify({
        let contacts = Rc::downgrade(&contacts_view);
        move |tabs| {
            if tabs.visible_child_name().as_deref() == Some(ShellTab::Contacts.id()) {
                if let Some(contacts) = contacts.upgrade() {
                    contacts.refresh();
                }
            }
        }
    });

    let tabbed = gtk::Box::new(gtk::Orientation::Vertical, 0);
    tabbed.append(&switcher_bar);
    tabbed.append(&tabs);
    tabs.set_vexpand(true);

    // -- Auth ↔ main routing ----------------------------------------------
    // Only an account that is being added offers a way out of the sign-in
    // screen; the first account has nowhere to go back to. The way out
    // removes the slot and deletes its directory, so an account anybody has
    // signed in to never offers it: the sign-in screen also shows while such
    // an account connects, and one Escape there deleted it
    // (`tg_core::accounts::sign_in_may_be_abandoned`).
    let ever_signed_in = shell
        .accounts
        .record(id)
        .is_some_and(|record| record.is_authorized());
    let cancel = (shell.accounts.count() > 1 && !ever_signed_in).then(|| {
        let fallback = shell
            .accounts
            .ids()
            .into_iter()
            .find(|other| *other != id)
            .unwrap_or(id);
        let label = shell
            .accounts
            .record(fallback)
            .map(|record| {
                tg_summary::cancel_new_account_label(&record, shell.accounts.position(fallback))
            })
            .unwrap_or_else(|| t!("app-cancel-new-account"));
        auth::Cancel {
            label,
            run: Rc::new({
                let shell = Rc::downgrade(shell);
                move || {
                    let Some(shell) = shell.upgrade() else {
                        return;
                    };
                    // Decided again at the moment of the press: the slot may
                    // have been signed in to since this surface was built.
                    let ever_signed_in = shell
                        .accounts
                        .record(id)
                        .is_some_and(|record| record.is_authorized());
                    let state = shell
                        .accounts
                        .session(id)
                        .map(|session| session.auth_state().borrow().clone());
                    if state.is_some_and(|state| {
                        tg_core::accounts::sign_in_may_be_abandoned(ever_signed_in, &state)
                    }) {
                        shell.cancel_account(id, fallback);
                    }
                }
            }),
        }
    });
    // The way out of a database that will not open. The surface is rebuilt
    // around the fresh client (`connect_session_replaced`), so the outcome
    // is said by the shell, which outlives it.
    let set_aside: Rc<dyn Fn()> = Rc::new({
        let shell = Rc::downgrade(shell);
        move || {
            let Some(shell) = shell.upgrade() else {
                return;
            };
            glib::spawn_future_local(async move {
                let outcome = Rc::clone(&shell.accounts).set_aside_database(id).await;
                let sentence = match outcome {
                    Ok(kept) => tg_summary::database_set_aside_done(&kept.to_string_lossy()),
                    Err(error) => tg_summary::database_set_aside_failed(&error.reason()),
                };
                shell.announcer.announce(Class::Urgent, &sentence);
            });
        }
    });
    // The QR page's way back to the phone number. The surface is rebuilt
    // around the fresh client the same way; only a refusal comes back, to
    // the page, which stays and says it. The manager outlives every surface,
    // so it is held here rather than reached through the shell.
    let restart_sign_in: auth::RestartSignIn = Rc::new({
        let accounts = Rc::clone(&shell.accounts);
        move || {
            let accounts = Rc::clone(&accounts);
            Box::pin(async move {
                accounts
                    .restart_sign_in(id)
                    .await
                    .map_err(|error| error.reason())
            })
        }
    });
    let auth_view = auth::build(session, &announcer, cancel, set_aside, restart_sign_in);
    let outer = gtk::Stack::new();
    outer.add_named(&auth_view.root, Some("auth"));
    outer.add_named(&tabbed, Some("main"));
    outer.insert_action_group("nav", Some(&navigation_actions));
    // The tabs exist only behind the sign-in screen until it is done: the
    // tab keys, and the tabs' Escape rungs, belong to the screen that shows.
    // Weak: the controllers asking are on `outer` itself.
    let showing_tabs = {
        let outer = outer.downgrade();
        move || {
            outer
                .upgrade()
                .is_some_and(|outer| outer.visible_child_name().as_deref() == Some("main"))
        }
    };
    // Bound on both hosts, like Search below: in split view the conversation
    // is a window of its own, and the tabs it reaches are in the shell window.
    // On the conversation widget rather than that window, so a call key
    // sharing the chord is still taken first (`install_call_keys`).
    {
        let conversation_root = chat_view.root.clone();
        let tabs = tabs.clone();
        let announcer_for_tabs = announcer.clone();
        let settings_for_tabs = Rc::clone(&settings_view);
        let focus_chats_tab = Rc::clone(&focus_chats_tab);
        let showing_tabs = showing_tabs.clone();
        let contacts_for_tabs = Rc::clone(&contacts_view);
        let main_window = window.clone();
        let prefs = prefs.clone();
        let handle: Rc<dyn Fn(&Chord) -> glib::Propagation> = Rc::new(move |chord| {
            if !showing_tabs() {
                return glib::Propagation::Proceed;
            }
            let tabs_keys = [Command::NextTab, Command::PreviousTab];
            let forward = match prefs.keymap().command_among(chord, &tabs_keys) {
                Some(Command::NextTab) => true,
                Some(Command::PreviousTab) => false,
                _ => return glib::Propagation::Proceed,
            };
            // Counted from the tab on screen in the main window, which is
            // where the key takes the user even from the conversation window.
            let current = tabs
                .visible_child_name()
                .and_then(|name| ShellTab::from_id(&name))
                .unwrap_or(ShellTab::Chats);
            let tab = current.step(forward);
            main_window.present();
            tabs.set_visible_child_name(tab.id());
            announcer_for_tabs.announce(Class::Urgent, &shell_tab_label(tab));
            // A tab is only useful once focus is inside it; a list needs a
            // *row* focused, not the box (see `focus::focus_list`).
            match tab {
                ShellTab::Chats => focus_chats_tab(),
                ShellTab::Contacts => contacts_for_tabs.focus(),
                ShellTab::Settings => settings_for_tabs.focus(),
            }
            glib::Propagation::Stop
        });
        for widget in [outer.clone().upcast::<gtk::Widget>(), conversation_root] {
            let controller = gtk::EventControllerKey::new();
            controller.set_propagation_phase(gtk::PropagationPhase::Capture);
            let handle = Rc::clone(&handle);
            controller.connect_key_pressed(move |controller, key, _, state| {
                match crate::keymap::chord_of(controller, key, state) {
                    Some(chord) => handle(&chord),
                    None => glib::Propagation::Proceed,
                }
            });
            widget.add_controller(controller);
        }
    }

    // -- Focus order -------------------------------------------------------
    // Each list is one tab stop; Tab cycles search → chat list → profile
    // picture → chat name → optional call actions → message search →
    // history → composer. Without this, Tab walks every chat row one at a
    // time.
    let visible_sidebar_list = {
        let sidebar_stack = sidebar_stack.clone();
        let chats_list = chats.list.clone();
        let results_list = search.list.clone();
        move || -> gtk::Widget {
            if sidebar_stack.visible_child_name().as_deref() == Some("results") {
                focus::list_focus_widget(&results_list)
            } else {
                focus::list_focus_widget(&chats_list)
            }
        }
    };

    // Where Tab goes when it runs out of conversation.
    //
    // Inline that is the chat list, the next region of the same window. In
    // split view the conversation is a window of its own and the chat list is
    // in another one, where `grab_focus` would move a focus the user cannot
    // see — so nothing outside is declared a neighbour and GTK cycles within
    // the conversation window instead. That containment is the whole point of
    // the preference.
    let leave_conversation: Rc<dyn Fn() -> Option<gtk::Widget>> = Rc::new({
        let host = Rc::clone(&host);
        let visible = visible_sidebar_list.clone();
        move || (!host.get().is_separate_window()).then(&visible)
    });

    focus::ignore_horizontal_arrows(&chats.list);

    // The settings categories are a list, so they are one tab stop like every
    // other list here: arrows move between categories, Tab leaves for the tab
    // switcher rather than walking nine rows.
    {
        let switcher_for_settings = switcher.clone();
        let switcher_back = switcher.clone();
        focus::make_single_tab_stop(
            &settings_view.list(),
            move || Some(switcher_for_settings.clone().upcast()),
            move || Some(switcher_back.clone().upcast()),
        );
    }

    // The contact list is one stop too: Tab from it goes back round to the
    // tab list, and Shift+Tab to Add contact, the last control above it.
    {
        let switcher_next = switcher.clone();
        let contacts = Rc::downgrade(&contacts_view);
        focus::make_single_tab_stop(
            &contacts_view.list(),
            move || Some(switcher_next.clone().upcast()),
            move || contacts.upgrade().map(|contacts| contacts.last_control()),
        );
    }

    // The menu is a real stop before search: Enter/Space opens it, arrows
    // move among its entries, and Tab continues into the chat surface.
    focus::make_single_tab_stop(
        &navigation_button,
        {
            let entry = search.entry.clone();
            move || Some(entry.clone().upcast())
        },
        {
            let switcher = switcher.clone();
            move || Some(switcher.clone().upcast())
        },
    );

    // Shift+Tab out of search reaches the navigation menu; from there one
    // more Shift+Tab reaches the real tab list.
    focus::make_single_tab_stop(
        &search.entry,
        {
            let visible = visible_sidebar_list.clone();
            move || Some(visible())
        },
        {
            let navigation_button = navigation_button.clone();
            move || Some(navigation_button.clone().upcast())
        },
    );

    for list in [&chats.list, &search.list] {
        focus::make_single_tab_stop(
            list,
            {
                let chat_view = Rc::downgrade(&chat_view);
                let entry = search.entry.clone();
                let host = Rc::clone(&host);
                // Split view keeps the two windows' focus cycles apart: the
                // conversation is entered by opening a chat, not by tabbing
                // into another window.
                move || {
                    Some(
                        match chat_view.upgrade().filter(|chat_view| {
                            chat_view.is_open() && !host.get().is_separate_window()
                        }) {
                            Some(chat_view) => chat_view.first_header_widget(),
                            None => entry.clone().upcast(),
                        },
                    )
                }
            },
            {
                let entry = search.entry.clone();
                move || Some(entry.clone().upcast())
            },
        );
    }

    // The conversation's own tab stops. The closures live as long as the
    // widgets they are attached to, which the view owns, so each holds the
    // view weakly (invariant 139) and has no neighbour once it is gone.
    focus::make_single_tab_stop(
        &chat_view.history_widget(),
        {
            let chat_view = Rc::downgrade(&chat_view);
            let leave = Rc::clone(&leave_conversation);
            move || {
                let chat_view = chat_view.upgrade()?;
                chat_view
                    .reactions_focus_widget()
                    .or_else(|| chat_view.bot_focus_widget())
                    .or_else(|| chat_view.attach_button_widget())
                    .or_else(|| chat_view.emoji_button_widget())
                    .or_else(|| chat_view.composer_widget())
                    .or_else(|| chat_view.restriction_widget())
                    .or_else(|| leave())
            }
        },
        {
            let chat_view = Rc::downgrade(&chat_view);
            move || {
                let chat_view = chat_view.upgrade()?;
                chat_view
                    .action_bar_last_widget()
                    .or_else(|| Some(chat_view.search_button_widget()))
            }
        },
    );

    focus::make_single_tab_stop(
        &chat_view.voice_call_button_widget(),
        {
            let chat_view = Rc::downgrade(&chat_view);
            move || Some(chat_view.upgrade()?.video_call_button_widget())
        },
        {
            let chat_view = Rc::downgrade(&chat_view);
            move || Some(chat_view.upgrade()?.title_button_widget())
        },
    );
    focus::make_single_tab_stop(
        &chat_view.video_call_button_widget(),
        {
            let chat_view = Rc::downgrade(&chat_view);
            move || Some(chat_view.upgrade()?.search_button_widget())
        },
        {
            let chat_view = Rc::downgrade(&chat_view);
            move || Some(chat_view.upgrade()?.voice_call_button_widget())
        },
    );
    // A group's video-chat control sits where the one-to-one call buttons sit
    // in a private chat; the two never appear together, so the hop back skips
    // whichever pair is hidden rather than stopping on an unfocusable widget.
    focus::make_single_tab_stop(
        &chat_view.video_chat_button_widget(),
        {
            let chat_view = Rc::downgrade(&chat_view);
            move || Some(chat_view.upgrade()?.search_button_widget())
        },
        {
            let chat_view = Rc::downgrade(&chat_view);
            move || {
                let chat_view = chat_view.upgrade()?;
                Some(if chat_view.video_call_button_widget().is_visible() {
                    chat_view.video_call_button_widget()
                } else {
                    chat_view.title_button_widget()
                })
            }
        },
    );
    focus::make_single_tab_stop(
        &chat_view.profile_button_widget(),
        {
            let chat_view = Rc::downgrade(&chat_view);
            move || Some(chat_view.upgrade()?.title_button_widget())
        },
        {
            let leave = Rc::clone(&leave_conversation);
            move || leave()
        },
    );
    focus::make_single_tab_stop(
        &chat_view.title_button_widget(),
        {
            let chat_view = Rc::downgrade(&chat_view);
            move || {
                let chat_view = chat_view.upgrade()?;
                Some(if chat_view.voice_call_button_widget().is_visible() {
                    chat_view.voice_call_button_widget()
                } else if chat_view.video_chat_button_widget().is_visible() {
                    chat_view.video_chat_button_widget()
                } else {
                    chat_view.search_button_widget()
                })
            }
        },
        {
            let chat_view = Rc::downgrade(&chat_view);
            move || Some(chat_view.upgrade()?.profile_button_widget())
        },
    );
    focus::make_single_tab_stop(
        &chat_view.search_button_widget(),
        {
            let chat_view = Rc::downgrade(&chat_view);
            move || {
                let chat_view = chat_view.upgrade()?;
                chat_view
                    .action_bar_first_widget()
                    .or_else(|| Some(chat_view.history_focus_widget()))
            }
        },
        {
            let chat_view = Rc::downgrade(&chat_view);
            move || {
                let chat_view = chat_view.upgrade()?;
                Some(if chat_view.video_chat_button_widget().is_visible() {
                    chat_view.video_chat_button_widget()
                } else if chat_view.video_call_button_widget().is_visible() {
                    chat_view.video_call_button_widget()
                } else {
                    chat_view.title_button_widget()
                })
            }
        },
    );

    // The bot menu and links list: forward to the composer surface, back to
    // the message it belongs to. Like reactions it is a forward-only detail
    // stop, so Shift+Tab returns to the history rather than to reactions.
    focus::make_single_tab_stop(
        &chat_view.bot_list_widget(),
        {
            let chat_view = Rc::downgrade(&chat_view);
            let leave = Rc::clone(&leave_conversation);
            move || {
                let chat_view = chat_view.upgrade()?;
                chat_view
                    .attach_button_widget()
                    .or_else(|| chat_view.emoji_button_widget())
                    .or_else(|| chat_view.composer_widget())
                    .or_else(|| chat_view.restriction_widget())
                    .or_else(|| leave())
            }
        },
        {
            // Not `history_focus_widget`: that answers "where was the
            // cursor", which a bot's edit of its own message invalidates.
            let chat_view = Rc::downgrade(&chat_view);
            move || Some(chat_view.upgrade()?.bot_owner_widget())
        },
    );

    focus::make_single_tab_stop(
        &chat_view.reactions_list_widget(),
        {
            let chat_view = Rc::downgrade(&chat_view);
            let leave = Rc::clone(&leave_conversation);
            move || {
                let chat_view = chat_view.upgrade()?;
                chat_view
                    .bot_focus_widget()
                    .or_else(|| chat_view.attach_button_widget())
                    .or_else(|| chat_view.emoji_button_widget())
                    .or_else(|| chat_view.composer_widget())
                    .or_else(|| chat_view.restriction_widget())
                    .or_else(|| leave())
            }
        },
        {
            let chat_view = Rc::downgrade(&chat_view);
            move || Some(chat_view.upgrade()?.history_focus_widget())
        },
    );

    // The read-only field where the message box would be: the last stop of a
    // conversation that cannot be written in, as the box and its buttons are
    // of one that can.
    focus::make_single_tab_stop(
        &chat_view.restriction_field_widget(),
        {
            let leave = Rc::clone(&leave_conversation);
            move || leave()
        },
        {
            let chat_view = Rc::downgrade(&chat_view);
            move || Some(chat_view.upgrade()?.history_focus_widget())
        },
    );

    // The chat list fills in asynchronously, so the focus that follows
    // sign-in lands on an empty list — on the ListBox itself, which leaves
    // its cursor row unset and makes Up/Down walk straight back out. Move to
    // the first row as soon as there is one, and only while focus is still
    // sitting on the list: if the user has already typed into the search box
    // or opened a chat, leave them alone.
    //
    // GTK's own initial focus goes to the first focusable widget — now the
    // navigation menu, previously the search box — so "nothing has really
    // been chosen yet" covers either that button or an empty search box.
    {
        let chats_list = chats.list.clone();
        let entry = search.entry.clone();
        let navigation_button = navigation_button.clone();
        let window_for_focus: gtk::Window = window.clone().upcast();
        let announcer_for_focus = announcer.clone();
        let outer_for_focus = outer.clone();
        chats.connect_populated(move || {
            // A background account's list also fills in; it must never pull
            // focus out of the account the user is looking at.
            if !outer_for_focus.is_mapped() {
                return;
            }
            let focused = gtk::prelude::GtkWindowExt::focus(&window_for_focus);
            let claimable = match &focused {
                None => true,
                Some(widget) => {
                    widget == chats_list.upcast_ref::<gtk::Widget>()
                        || widget == navigation_button.upcast_ref::<gtk::Widget>()
                        || (widget == entry.upcast_ref::<gtk::Widget>() && entry.text().is_empty())
                }
            };
            if claimable && focus::focus_list(&chats_list) {
                // Say where focus went: at start-up the screen reader may
                // still have been building its view of the window when the
                // focus moved, and this is the event that settles it.
                announcer_for_focus.announce(Class::Info, &t!("app-chat-list"));
            }
        });
    }

    // The start-call keys act on the chat the user is on: the focused chat
    // row, or else the conversation on screen.
    //
    // Bound on the account surface and on the conversation itself — below
    // the window in both hosts, never on a window. The call keys capture at
    // the window (`install_call_keys`), so a call's own command on a shared
    // chord, Mute or Answer, is taken before this handler is reached. On one
    // widget the order controllers were added in would decide instead: GTK
    // runs the newest first and stops at the first that handles a key
    // (`gtk_widget_run_controllers`). Inline, the surface's handler is an
    // ancestor of the conversation's and stops the key first. In split view
    // only the conversation's sees it, and it means only that conversation:
    // the main window keeps a focused row of its own while another window
    // has the keyboard.
    for (widget, in_conversation) in [
        (outer.clone().upcast::<gtk::Widget>(), false),
        (chat_view.root.clone(), true),
    ] {
        let chats = Rc::clone(&chats);
        let chat_view = Rc::downgrade(&chat_view);
        let prefs = prefs.clone();
        let start_call = Rc::clone(&start_call);
        let controller = gtk::EventControllerKey::new();
        controller.set_propagation_phase(gtk::PropagationPhase::Capture);
        controller.connect_key_pressed(move |controller, key, _, state| {
            let Some(chord) = crate::keymap::chord_of(controller, key, state) else {
                return glib::Propagation::Proceed;
            };
            let keys = [Command::VoiceCall, Command::VideoCall];
            let media = match prefs.keymap().command_among(&chord, &keys) {
                Some(Command::VoiceCall) => CallMedia::Voice,
                Some(Command::VideoCall) => CallMedia::Video,
                _ => return glib::Propagation::Proceed,
            };
            let row = (!in_conversation)
                .then(|| chats.chat_with_focus())
                .flatten();
            let conversation = chat_view
                .upgrade()
                .filter(|chat_view| chat_view.is_open() && chat_view.root.is_mapped())
                .map(|chat_view| chat_view.current_chat_id());
            start_call(media, row.or(conversation));
            glib::Propagation::Stop
        });
        widget.add_controller(controller);
    }

    // Search this conversation (Ctrl+F): when a conversation is open it
    // searches that conversation. Search chats (Ctrl+K) always reaches the
    // chat-list/global search box; with no conversation open the
    // conversation's key remains its familiar alias.
    //
    // Bound on both hosts: in split view the conversation is a window of its
    // own, and a controller on the shell surface never sees a key pressed
    // there. On the conversation widget rather than that window, so a call
    // key sharing the chord is still taken first (`install_call_keys`).
    {
        let conversation_root = chat_view.root.clone();
        let entry = search.entry.clone();
        let chat_view = Rc::downgrade(&chat_view);
        let main_window = window.clone();
        let prefs = prefs.clone();
        let tabs = tabs.clone();
        let announcer = announcer.clone();
        let host = Rc::clone(&host);
        let showing_tabs = showing_tabs.clone();
        let handle: Rc<dyn Fn(&Chord) -> glib::Propagation> = Rc::new(move |chord| {
            // Both searches are on the Chats tab, behind the sign-in screen
            // until it is done; that screen keeps its keys.
            if !showing_tabs() {
                return glib::Propagation::Proceed;
            }
            let Some(chat_view) = chat_view.upgrade() else {
                return glib::Propagation::Proceed;
            };
            // From another tab the search is hidden, and `grab_focus` does not
            // check mapping: focus would move into an entry nobody can see.
            // The key takes the user to the tab first, said as the tab keys
            // say it.
            let show_chats_tab = || {
                if tabs.visible_child_name().as_deref() != Some(ShellTab::Chats.id()) {
                    tabs.set_visible_child_name(ShellTab::Chats.id());
                    announcer.announce(Class::Urgent, &shell_tab_label(ShellTab::Chats));
                }
            };
            let keymap = prefs.keymap();
            let in_conversation = keymap.matches(Command::SearchConversation, chord);
            if in_conversation && chat_view.is_open() {
                // Inline, the conversation is on the Chats tab too.
                if !host.get().is_separate_window() {
                    show_chats_tab();
                }
                chat_view.open_message_search();
                return glib::Propagation::Stop;
            }
            if in_conversation || keymap.matches(Command::SearchChats, chord) {
                // The search box lives in the shell window, so reaching it
                // from the conversation window is a move between windows.
                main_window.present();
                show_chats_tab();
                entry.grab_focus();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        for widget in [outer.clone().upcast::<gtk::Widget>(), conversation_root] {
            let controller = gtk::EventControllerKey::new();
            controller.set_propagation_phase(gtk::PropagationPhase::Capture);
            let handle = Rc::clone(&handle);
            controller.connect_key_pressed(move |controller, key, _, state| {
                match crate::keymap::chord_of(controller, key, state) {
                    Some(chord) => handle(&chord),
                    None => glib::Propagation::Proceed,
                }
            });
            widget.add_controller(controller);
        }
    }

    // -- Escape ------------------------------------------------------------
    // Bound once, on this account's surface, in the capture phase: a
    // per-widget handler only fires when focus happens to sit on that widget.
    // The ladder itself is `tg_core::interaction::resolve_escape`; the shell
    // supplies the search state because Escape spans both surfaces.
    //
    // Bound on both hosts for the same reason Ctrl+F is: split view puts the
    // conversation in a window this surface's controllers never see.
    //
    // The shell's own state — the Settings tab, the search — is asked only
    // about a key pressed in the shell window. GTK keeps each window's focus
    // widget and visible tab while the user is in another window, so in
    // split view the shell window can still "have focus" in a search, or
    // show an open Settings page, that the user left for the conversation
    // window. Read for a key pressed in there, that remembered state cleared
    // a search in a window the user was not in, or swallowed Escape
    // entirely, instead of cancelling a reply or closing the chat (O200).
    {
        let chat_view = Rc::downgrade(&chat_view);
        let search = Rc::clone(&search);
        let shell_window: gtk::Window = window.clone().upcast();
        let chats_list = chats.list.clone();
        let chats_selection = chats.selection_handle();
        let announcer = announcer.clone();
        let settings_for_escape = Rc::clone(&settings_view);
        let contacts_for_escape = Rc::clone(&contacts_view);
        let tabs_for_escape = tabs.clone();
        let focus_chats_tab = Rc::clone(&focus_chats_tab);
        let showing_tabs = showing_tabs.clone();
        let handle = Rc::new(move |key: gtk::gdk::Key, in_conversation_window: bool| {
            if key != gtk::gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            // The tab rungs are asked only while the tabs are on screen: the
            // sign-in screen in front of them has its own Escape.
            let tab_in_view = !in_conversation_window && showing_tabs();
            // The Contacts tab owns Escape: it clears a search, and with none
            // it goes back to the Chats tab. It never reaches past the tab to
            // close a conversation waiting on the other one. A question it
            // has open over the window answers the key itself.
            if tab_in_view
                && tabs_for_escape.visible_child_name().as_deref() == Some(ShellTab::Contacts.id())
            {
                // A question, the Sort by list or a contact's menu answers
                // the key itself.
                if contacts_for_escape.dialog_open()
                    || focus::focus_is_inside_popover(&shell_window)
                {
                    return glib::Propagation::Proceed;
                }
                if !contacts_for_escape.escape() {
                    tabs_for_escape.set_visible_child_name(ShellTab::Chats.id());
                    focus_chats_tab();
                    announcer.announce(Class::Urgent, &shell_tab_label(ShellTab::Chats));
                }
                return glib::Propagation::Stop;
            }
            // The Settings tab owns Escape: with a category page open it means
            // "back to the category list", and on the list it goes back to
            // the Chats tab, as on Contacts. It never reaches past the tab:
            // the conversation ladder would cancel a reply or close a chat
            // waiting on the hidden Chats tab, and put focus there. A
            // drop-down's list or a menu on the page answers the key itself
            // (invariant 62): popping the page under it would close both.
            if tab_in_view
                && tabs_for_escape.visible_child_name().as_deref() == Some(ShellTab::Settings.id())
            {
                if focus::focus_is_inside_popover(&shell_window) {
                    return glib::Propagation::Proceed;
                }
                if !settings_for_escape.go_back() {
                    tabs_for_escape.set_visible_child_name(ShellTab::Chats.id());
                    focus_chats_tab();
                    announcer.announce(Class::Urgent, &shell_tab_label(ShellTab::Chats));
                }
                return glib::Propagation::Stop;
            }
            let Some(chat_view) = chat_view.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let mut context = chat_view.escape_context();
            context.focus_in_search = !in_conversation_window
                && focus::is_within(
                    &shell_window,
                    &[search.entry.clone().upcast(), search.list.clone().upcast()],
                );
            context.search_active = search.has_query();
            context.chat_list_selecting = !in_conversation_window
                && chats_selection.is_active()
                && chats_selection.has_focus_within();

            match tg_core::interaction::resolve_escape(context) {
                EscapeAction::Propagate => glib::Propagation::Proceed,
                EscapeAction::ClearChatListSelection => {
                    chats_selection.leave();
                    glib::Propagation::Stop
                }
                EscapeAction::ClearSearch => {
                    search.reset();
                    focus::focus_list(&chats_list);
                    announcer.announce(Class::Chatter, &t!("app-search-cleared"));
                    glib::Propagation::Stop
                }
                action => {
                    chat_view.perform_escape(action);
                    glib::Propagation::Stop
                }
            }
        });
        // Each controller knows which window it hears: the surface is in the
        // shell window in both hosts (inline, the conversation is inside it),
        // and the conversation window hears keys only in split view.
        for (widget, in_conversation_window) in [
            (outer.clone().upcast::<gtk::Widget>(), false),
            (conversation_window.clone().upcast(), true),
        ] {
            let controller = gtk::EventControllerKey::new();
            controller.set_propagation_phase(gtk::PropagationPhase::Capture);
            let handle = Rc::clone(&handle);
            controller.connect_key_pressed(move |_, key, _, _| handle(key, in_conversation_window));
            widget.add_controller(controller);
        }
    }

    // Escape at the composer closes the conversation and returns the user to
    // the chat list, where focus lands on the row they came from. In split
    // view that also means leaving the conversation window, so the main
    // window is presented first — a hidden window must never be left holding
    // the keyboard.
    {
        let focus_chats_tab = Rc::clone(&focus_chats_tab);
        let split = split.downgrade();
        let conversation_window = conversation_window.clone();
        let main_window = window.clone();
        let host = Rc::clone(&host);
        // Weak, both: the conversation keeps this callback, and the topic
        // list leads back to the conversation through its open callback.
        let topics_for_return = Rc::downgrade(&topics);
        let topics_page_for_return = topics_page.clone();
        let returning_to_topics = Rc::downgrade(&chat_view);
        let reveal_pending = Rc::clone(&reveal_pending);
        chat_view.connect_close(move || {
            reveal_pending.set(false);
            // A conversation opened from a topic list unwinds to that list,
            // not to the chat list: one Escape, one rung.
            let in_topic = returning_to_topics
                .upgrade()
                .is_some_and(|chat_view| chat_view.current_forum_topic_id().is_some());
            let topics = topics_for_return
                .upgrade()
                .filter(|topics| in_topic && topics.current_chat_id() != 0);
            if let Some(topics_for_return) = topics {
                if let Some(split) = split.upgrade() {
                    split.set_content(Some(&topics_page_for_return));
                    split.set_show_content(true);
                }
                conversation_window.set_visible(false);
                if matches!(
                    host.get(),
                    tg_core::interaction::ConversationHost::SeparateWindow
                ) {
                    main_window.present();
                }
                focus::focus_list(&topics_for_return.list);
                return;
            }
            let plan = tg_core::interaction::close_conversation(host.get());
            if plan.detach_inline_page {
                if let Some(split) = split.upgrade() {
                    split.set_show_content(false);
                    split.set_content(None::<&adw::NavigationPage>);
                }
            }
            if plan.hide_window {
                conversation_window.set_visible(false);
                main_window.present();
            }
            // The list on screen: a chat opened from the search results
            // returns to the results, which still cover the chat list.
            if plan.focus_chat_list {
                focus_chats_tab();
            }
        });
    }

    // Closing the conversation window with the window manager means the same
    // thing Escape does: close the conversation. `hide_on_close` keeps the
    // window (and the widgets in it) alive to be shown again.
    {
        let chat_view = Rc::downgrade(&chat_view);
        conversation_window.connect_close_request(move |_| {
            if let Some(chat_view) = chat_view.upgrade().filter(|chat_view| chat_view.is_open()) {
                chat_view.close();
            }
            glib::Propagation::Proceed
        });
    }

    // The window names the conversation in it: its title is what a screen
    // reader reads when the window takes focus.
    {
        let conversation_window = conversation_window.clone();
        chat_view.connect_title_changed(move |title| {
            if title.is_empty() {
                conversation_window.set_title(Some(&t!("app-conversation")));
            } else {
                conversation_window.set_title(Some(title));
            }
        });
    }

    // Presence and read receipts follow whichever of the two windows the user
    // is in; the shell window going inactive because they moved into the
    // conversation is not the user going away.
    {
        let chat_view = Rc::downgrade(&chat_view);
        let shell = Rc::downgrade(shell);
        let sync = Rc::new(move || {
            if let Some(chat_view) = chat_view.upgrade() {
                chat_view.window_activity_changed();
            }
            // Leaving Lingram from here deactivates no other window, so this
            // is the only signal that the user has gone.
            if let Some(shell) = shell.upgrade() {
                shell.sync_online();
            }
        });
        let on_active = Rc::clone(&sync);
        conversation_window.connect_is_active_notify(move |_| on_active());
        // Closing the conversation hides this window, which may go on saying
        // it is active until a focus-out that need never come.
        conversation_window.connect_visible_notify(move |_| sync());
    }

    // The preference itself. `connect_changed` runs once immediately, which
    // is what puts the conversation in its window at start-up: the widgets
    // are built inline, so `host` starts there and the first run relocates
    // them if the preference says so.
    //
    // The open chat is never opened again to show it in its new host. That
    // would drop its scope (a channel post's comments became the whole
    // discussion group, a forum topic gave way to the topic list), and it
    // presented the window and moved focus for every account, the hidden
    // ones included, while the user was on the Settings tab where the switch
    // is. The widget keeps its state through the move, so only the host is
    // re-attached: inline, the page goes back beside the chat list without
    // taking focus; in split view, the window is shown when the user is next
    // on this surface's Chats tab (`reveal`).
    let reveal: Rc<dyn Fn()> = Rc::new({
        let pending = Rc::clone(&reveal_pending);
        let outer = outer.downgrade();
        let tabs = tabs.downgrade();
        let chat_view = Rc::downgrade(&chat_view);
        let conversation_window = conversation_window.downgrade();
        let host = Rc::clone(&host);
        move || {
            let (Some(outer), Some(tabs), Some(chat_view), Some(window)) = (
                outer.upgrade(),
                tabs.upgrade(),
                chat_view.upgrade(),
                conversation_window.upgrade(),
            ) else {
                return;
            };
            let on_chats_tab = outer.is_mapped()
                && outer.visible_child_name().as_deref() == Some("main")
                && tabs.visible_child_name().as_deref() == Some(ShellTab::Chats.id());
            if !pending.get() || !on_chats_tab {
                return;
            }
            pending.set(false);
            if !chat_view.is_open() || !host.get().is_separate_window() {
                return;
            }
            window.present();
            // Where opening the chat would have put focus: the message box,
            // or the history when the chat has none.
            match chat_view.composer_widget() {
                Some(composer) => composer.grab_focus(),
                None => chat_view.history_focus_widget().grab_focus(),
            };
        }
    });
    // After the key or switch that brought the user here has done its own
    // focusing, so the conversation window is where they end up.
    let reveal_later = {
        let reveal = Rc::clone(&reveal);
        move || {
            let reveal = Rc::clone(&reveal);
            glib::idle_add_local_once(move || reveal());
        }
    };
    {
        let reveal_later = reveal_later.clone();
        tabs.connect_visible_child_name_notify(move |_| reveal_later());
    }
    outer.connect_map(move |_| reveal_later());
    let host_listener = {
        let host = Rc::clone(&host);
        let place = Rc::clone(&place_conversation);
        let chat_view = Rc::downgrade(&chat_view);
        let announcer = announcer.clone();
        let split_weak = split_weak.clone();
        let conversation_page = conversation_page.downgrade();
        let reveal_pending = Rc::clone(&reveal_pending);
        let reveal = Rc::clone(&reveal);
        // The first run is the initial placement, not a change the user made.
        let announce_change = Cell::new(false);
        prefs.connect_changed_until(move |settings| {
            let announce = announce_change.replace(true);
            let wanted = ConversationHost::from_preference(settings.split_view);
            let Some(chat_view) = chat_view.upgrade() else {
                return;
            };
            let Some(relocation) = tg_core::interaction::relocate_conversation(
                host.get(),
                wanted,
                chat_view.is_open(),
            ) else {
                return;
            };
            host.set(relocation.host);
            place(relocation.host);
            reveal_pending.set(false);
            if relocation.reopen {
                match relocation.host {
                    ConversationHost::Inline => {
                        if let (Some(split), Some(conversation_page)) =
                            (split_weak.upgrade(), conversation_page.upgrade())
                        {
                            split.set_content(Some(&conversation_page));
                            split.set_show_content(true);
                        }
                    }
                    ConversationHost::SeparateWindow => {
                        reveal_pending.set(true);
                        reveal();
                    }
                }
            }
            if !announce {
                return;
            }
            announcer.announce(
                Class::Info,
                &if relocation.host.is_separate_window() {
                    t!("app-split-view-on")
                } else {
                    t!("app-split-view-off")
                },
            );
        })
    };

    let mut auth_rx = session.auth_state();
    let announcer_for_auth = announcer.clone();
    let outer_for_auth = outer.clone();
    let chats_list = chats.list.clone();
    let tabs_for_auth = tabs.clone();
    glib::spawn_future_local(async move {
        let mut was_ready = false;
        loop {
            let ready = *auth_rx.borrow_and_update() == AuthState::Ready;
            if ready != was_ready {
                was_ready = ready;
                if ready {
                    tabs_for_auth.set_visible_child_name(ShellTab::Chats.id());
                    outer_for_auth.set_visible_child_name("main");
                    // Signing in on a background account must not speak or
                    // steal focus from the account being read.
                    if outer_for_auth.is_mapped() {
                        announcer_for_auth.announce(Class::Info, &t!("app-signed-in"));
                        focus::focus_list(&chats_list);
                    }
                } else {
                    outer_for_auth.set_visible_child_name("auth");
                }
            }
            if auth_rx.changed().await.is_err() {
                break;
            }
        }
    });

    // -- Connection state: label + announced transitions (10 s hysteresis
    // handled by the Announcer's Connection class) ------------------------
    let mut connection_rx = session.connection_state();
    let announcer_for_conn = announcer.clone();
    let outer_for_conn = outer.clone();
    glib::spawn_future_local(async move {
        let mut previous = ConnectionState::Ready;
        loop {
            let state = *connection_rx.borrow_and_update();
            let text = match state {
                ConnectionState::WaitingForNetwork => t!("app-connection-waiting"),
                ConnectionState::Connecting | ConnectionState::ConnectingToProxy => {
                    t!("app-connection-connecting")
                }
                ConnectionState::Updating => t!("app-connection-updating"),
                ConnectionState::Ready => t!("app-connection-ready"),
            };
            connection_label.set_label(if state == ConnectionState::Ready {
                ""
            } else {
                &text
            });
            if state != previous {
                // Announce transitions into and out of degraded states once,
                // and only for the account on screen — a background account
                // reconnecting is not this user's business.
                let announce =
                    state != ConnectionState::Ready || previous != ConnectionState::Ready;
                if announce && outer_for_conn.is_mapped() {
                    announcer_for_conn.announce(Class::Connection, &text);
                }
                previous = state;
            }
            if connection_rx.changed().await.is_err() {
                break;
            }
        }
    });

    SessionUi {
        root: outer.upcast(),
        chat_view,
        conversation_page,
        call_coordinator,
        group_call_coordinator,
        chats_list: chats.list.clone(),
        navigation_menu,
        // A notification's conversation opens on the Chats tab, where the
        // conversation is, whichever tab was on screen.
        open_chat: {
            let tabs = tabs.clone();
            Rc::new(move |chat_id| {
                tabs.set_visible_child_name(ShellTab::Chats.id());
                open_conversation(chat_id);
            })
        },
        focus_auth: Rc::clone(&auth_view.focus),
        conversation_window,
        reveal_pending,
        host_listener,
    }
}

/// The sidebar's navigation menu button.
///
/// It shows a menu icon when the theme has one, and its words otherwise; its
/// name and description are set explicitly either way, so the picture changes
/// nothing a screen reader hears. The accessibility fixture builds the same
/// button through here.
pub(crate) fn navigation_button(menu_model: &gio::Menu) -> gtk::MenuButton {
    let button = gtk::MenuButton::builder()
        .menu_model(menu_model)
        .halign(gtk::Align::Start)
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    match crate::style::icon_name(&["open-menu-symbolic"]) {
        Some(icon) => button.set_icon_name(icon),
        None => button.set_label(&t!("app-navigation-menu")),
    }
    crate::style::Tooltip::attach(&button, &t!("app-navigation-menu-tooltip"));
    menu::keep_focus_in_button_menu(&button);
    button.update_property(&[
        gtk::accessible::Property::Label(&t!("app-navigation-menu")),
        gtk::accessible::Property::Description(&t!("app-navigation-menu-description")),
    ]);
    button
}

/// Applies the theme and text-size preferences, and keeps applying them as
/// they change. The font scale is a CSS provider rather than a widget
/// property so it reaches every message row, including ones built later.
///
/// The rule names the message history and the chat lists — what the
/// preference, "Message text size", promises — by their style classes. It
/// once read `listbox row`, but GTK 4 names a list box's node `list`, so it
/// matched nothing and the text size never changed.
fn apply_appearance(prefs: &Prefs) {
    crate::style::install();
    let provider = gtk::CssProvider::new();
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(
            &display,
            &provider,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
    prefs.connect_changed(move |settings| {
        adw::StyleManager::default().set_color_scheme(match settings.color_scheme {
            tg_core::settings::ColorScheme::System => adw::ColorScheme::Default,
            tg_core::settings::ColorScheme::Light => adw::ColorScheme::ForceLight,
            tg_core::settings::ColorScheme::Dark => adw::ColorScheme::ForceDark,
        });
        provider.load_from_string(&format!(
            "list.history > row, list.chat-list > row, list.inline-list > row \
             {{ font-size: {}%; }}",
            (settings.font_scale * 100.0).round() as i64
        ));
    });
}

/// A tab's name, on the tab and as it is said when the tab keys reach it.
fn shell_tab_label(tab: ShellTab) -> String {
    match tab {
        ShellTab::Chats => t!("app-tab-chats"),
        ShellTab::Contacts => t!("app-tab-contacts"),
        ShellTab::Settings => t!("app-tab-settings"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `GMenu` is a plain data model, so the navigation menu can be asserted
    /// without a display — which is the only part of this file that can be
    /// tested at all. Everything else needs a real widget tree and a person
    /// with a screen reader.
    fn labels(menu: &gio::Menu) -> Vec<Vec<String>> {
        use gtk::prelude::*;
        (0..menu.n_items())
            .filter_map(|section| {
                let link = menu.item_link(section, gio::MENU_LINK_SECTION)?;
                Some(
                    (0..link.n_items())
                        .map(|i| {
                            link.item_attribute_value(i, gio::MENU_ATTRIBUTE_LABEL, None)
                                .and_then(|v| v.get::<String>())
                                .unwrap_or_default()
                        })
                        .collect(),
                )
            })
            .collect()
    }

    fn account(id: u32, name: &str) -> AccountRecord {
        AccountRecord {
            id,
            user_id: id as i64 + 1,
            name: name.into(),
            phone: String::new(),
        }
    }

    #[test]
    fn every_account_gets_one_item_and_add_account_comes_last() {
        let menu = gio::Menu::new();
        fill_navigation_menu(&menu, &[account(0, "Ada"), account(3, "Grace")], true);
        let sections = labels(&menu);
        assert_eq!(
            sections,
            vec![
                vec![
                    "Chats",
                    "Archived Chats",
                    "Saved Messages",
                    "Mark All as Read"
                ],
                vec!["New Group", "New Channel"],
                vec!["Telegram Premium"],
                vec!["Ada", "Grace"],
                vec!["Add Account"],
            ]
        );
    }

    /// At the cap the entry disappears rather than staying and failing, so
    /// there is nothing to find that cannot work.
    #[test]
    fn add_account_is_absent_when_none_can_be_added() {
        let menu = gio::Menu::new();
        let full: Vec<AccountRecord> = (0..MAX_ACCOUNTS as u32)
            .map(|id| account(id, &format!("Account {id}")))
            .collect();
        fill_navigation_menu(&menu, &full, false);
        let sections = labels(&menu);
        assert_eq!(sections.len(), 4);
        assert_eq!(sections[3].len(), MAX_ACCOUNTS);
    }

    /// The menu's own words follow the language; the account names are data
    /// and do not.
    #[test]
    fn the_navigation_menu_reads_in_turkish() {
        let menu = gio::Menu::new();
        tg_i18n::with_language("tr", || {
            fill_navigation_menu(&menu, &[account(0, "Ada")], true);
        });
        assert_eq!(
            labels(&menu),
            vec![
                vec![
                    "Sohbetler",
                    "Arşivlenmiş sohbetler",
                    "Kayıtlı Mesajlar",
                    "Tümünü okundu say"
                ],
                vec!["Yeni grup", "Yeni kanal"],
                vec!["Telegram Premium"],
                vec!["Ada"],
                vec!["Hesap ekle"],
            ]
        );
    }

    /// A switch item must carry the account id as its action target,
    /// otherwise the radio group cannot tell which one is checked.
    #[test]
    fn switch_items_target_their_account_id() {
        use gtk::prelude::*;
        let menu = gio::Menu::new();
        fill_navigation_menu(&menu, &[account(0, "Ada"), account(3, "Grace")], true);
        // Section 0 is the places, section 1 the two create entries,
        // section 2 Telegram Premium.
        let accounts = menu
            .item_link(3, gio::MENU_LINK_SECTION)
            .expect("accounts section");
        let targets: Vec<u32> = (0..accounts.n_items())
            .filter_map(|i| {
                accounts
                    .item_attribute_value(i, gio::MENU_ATTRIBUTE_TARGET, None)?
                    .get::<u32>()
            })
            .collect();
        assert_eq!(targets, vec![0, 3]);
    }

    /// A surface discarded on sign-out or account removal frees its
    /// conversation, built and discarded through the real
    /// `build_session_ui` and `Shell::discard_view`. Every closure of the
    /// surface that reaches the conversation used to hold it strongly, and
    /// those on the conversation's own widgets made a cycle, so the view, its
    /// widget tree, its player and its closed session stayed alive until
    /// Lingram quit (invariant 183).
    #[test]
    #[ignore = "requires a display"]
    fn a_discarded_surface_frees_its_conversation() {
        crate::process_globals::with_gtk(|| {
            // As in the conversation's own teardown test: a database
            // directory that cannot be made, so TDLib is never given
            // parameters and nothing signs in or reaches the network.
            tg_core::td_disable_logging();
            let scratch = tg_core::private_files::Scratch::new("surface-teardown");
            let taken = scratch.join("taken");
            tg_core::private_files::create_new_file(&taken).expect("a file in the scratch");
            let credentials = tg_core::config::ApiCredentials {
                api_id: 1,
                api_hash: String::new(),
            };
            let session = Session::start(&credentials, taken.join("database"));

            // The shell `build_window` makes, without its listeners: a
            // registered application, its window, and the stack the
            // surfaces are parented in.
            let app = adw::Application::builder()
                .application_id("dev.lingram.Lingram.SurfaceTeardownTest")
                .flags(gio::ApplicationFlags::NON_UNIQUE)
                .build();
            app.register(None::<&gio::Cancellable>)
                .expect("the test application registers");
            let prefs = Prefs::in_memory();
            let window = adw::ApplicationWindow::new(&app);
            let content = gtk::Stack::new();
            window.set_content(Some(&content));
            let shell = Rc::new(Shell {
                app: app.clone(),
                window: window.clone(),
                announcer: Announcer::new(&window),
                audio: crate::audio::Audio::new(&prefs),
                prefs,
                accounts: AccountManager::new(credentials, scratch.join("accounts")),
                content,
                views: Rc::new(RefCell::new(HashMap::new())),
                showing: Cell::new(None),
                notification_tasks: RefCell::new(HashMap::new()),
            });
            // What `Shell::show` does for an account that has no surface yet.
            let surface = Rc::new(build_session_ui(&shell, 0, &session));
            shell.content.add_named(&surface.root, Some("account-0"));
            shell.views.borrow_mut().insert(0, Rc::clone(&surface));
            let context = glib::MainContext::default();
            while context.iteration(false) {}

            let view = Rc::downgrade(&surface.chat_view);
            let state = surface.chat_view.downgrade_state();
            let widgets = surface.chat_view.root.downgrade();
            drop(surface);
            shell.discard_view(0);
            while context.iteration(false) {}
            let views_held = view.strong_count();
            let state_held = state.strong_count();
            let widgets_alive = widgets.upgrade().is_some();

            // Closed before asserting, so a failure does not leave a TDLib
            // client running into the process's exit.
            window.destroy();
            context.block_on(session.close());

            assert_eq!(
                views_held, 0,
                "the discarded surface's conversation is still held"
            );
            assert_eq!(
                state_held, 0,
                "the discarded surface's conversation state is still held"
            );
            assert!(
                !widgets_alive,
                "the discarded surface's conversation widgets are still alive"
            );
        });
    }
}
