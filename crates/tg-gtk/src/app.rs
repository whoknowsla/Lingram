//! Application window: the account shell, and one full chat surface per
//! account (auth stack ↔ main split view, connection status announcements,
//! online-state mirroring, shutdown draft flush).
//!
//! **Why the window holds a swappable child.** Every widget below this level
//! is built against one `Arc<Session>`, so an account is a whole UI, not a
//! parameter. Switching accounts unparents one surface and parents another —
//! which is also what keeps the accessibility tree honest: an account that is
//! not on screen has no chat list, history or composer in AT-SPI at all.
//! Surfaces are built on first visit and then kept, so switching back returns
//! to the conversation the user left rather than a reloaded chat list.
//!
//! **Why nothing per-account is bound to the window.** Key controllers and
//! actions belong to the surface (`nav.*` action group, Escape, Ctrl+1/2,
//! Ctrl+F) because a window-level controller from a hidden account would keep
//! firing. Only what is genuinely global — the account switcher, Add Account,
//! close and activation — is on the window.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::gio;
use tg_core::accounts::{AccountRecord, MAX_ACCOUNTS};
use tg_core::interaction::EscapeAction;
use tg_core::types::{AuthState, ChatListKey, ConnectionState, NotificationItem};
use tg_core::Session;

use crate::accounts::AccountManager;
use crate::announcer::{Announcer, Class};
use crate::prefs::Prefs;
use crate::{
    auth, calls, chat_list, chat_view, focus, group_calls, notifications, search, settings,
};

/// One account's entire user interface.
struct SessionUi {
    root: gtk::Widget,
    chat_view: Rc<chat_view::ChatView>,
    chats_list: gtk::ListBox,
    /// The navigation menu model, refilled whenever the account list changes.
    navigation_menu: gio::Menu,
    open_chat: Rc<dyn Fn(tg_core::types::ChatId)>,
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
    content: adw::Bin,
    views: RefCell<HashMap<u32, Rc<SessionUi>>>,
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

    let content = adw::Bin::new();
    window.set_content(Some(&content));

    let shell = Rc::new(Shell {
        app: app.clone(),
        window: window.clone(),
        announcer,
        prefs: prefs.clone(),
        audio,
        accounts: Rc::clone(accounts),
        content,
        views: RefCell::new(HashMap::new()),
        showing: Cell::new(None),
        notification_tasks: RefCell::new(HashMap::new()),
    });

    install_account_actions(&shell);
    install_notification_action(&shell);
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
        window.connect_close_request(move |_| {
            if let Some(view) = shell.showing.get().and_then(|id| shell.view(id)) {
                view.chat_view.flush();
            }
            shell.accounts.set_online(false);
            glib::Propagation::Proceed
        });
    }
    {
        let accounts = Rc::clone(accounts);
        window.connect_is_active_notify(move |w| accounts.set_online(w.is_active()));
    }

    shell.show(accounts.active());
    window.present();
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
            shell.switch(account_id);
            if let Some(view) = shell.view(account_id) {
                (view.open_chat)(chat_id);
                shell.window.present();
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
        if let Some(view) = self.views.borrow_mut().remove(&id) {
            if self.content.child().as_ref() == Some(&view.root) {
                self.content.set_child(None::<&gtk::Widget>);
            }
        }
    }

    /// Parents an account's surface into the window, building it on first
    /// visit. Focus and the switch announcement follow, because a change of
    /// account with no spoken confirmation is invisible to this app's user.
    fn show(self: &Rc<Self>, id: u32) {
        let previous = self.showing.get();
        if previous == Some(id) {
            return;
        }
        let Some(session) = self.accounts.session(id) else {
            return;
        };
        let view = match self.view(id) {
            Some(view) => view,
            None => {
                let view = Rc::new(build_session_ui(self, id, &session));
                self.views.borrow_mut().insert(id, Rc::clone(&view));
                view
            }
        };

        self.content.set_child(Some(&view.root));
        self.showing.set(Some(id));
        self.accounts.set_online(self.window.is_active());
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
        }
    }

    fn switch(self: &Rc<Self>, id: u32) {
        if self.accounts.set_active(id) {
            self.show(id);
        }
    }

    fn add_account(self: &Rc<Self>) {
        let Some(id) = self.accounts.add() else {
            self.announcer.announce(
                Class::Urgent,
                &tg_summary::accounts_full_message(MAX_ACCOUNTS),
            );
            return;
        };
        self.switch(id);
    }

    /// Abandons an account being added and returns to `fallback`.
    fn cancel_account(self: &Rc<Self>, id: u32, fallback: u32) {
        let shell = Rc::clone(self);
        glib::spawn_future_local(async move {
            // `showing` deliberately still names the cancelled account: it is
            // what makes `show` treat the return as a switch and say where the
            // user landed.
            shell.discard_view(id);
            let next = Rc::clone(&shell.accounts)
                .remove(id)
                .await
                .unwrap_or(fallback);
            shell.accounts.set_active(next);
            shell.show(next);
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
        self.notification_tasks.borrow_mut().retain(|id, task| {
            if ids.contains(id) {
                true
            } else {
                task.abort();
                false
            }
        });
        for id in ids {
            if !self.notification_tasks.borrow().contains_key(&id) {
                self.start_notification_watcher(id);
            }
        }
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
                    tg_core::events::SemanticEvent::NotificationsSynchronized { removed } => {
                        for key in removed {
                            notifications::withdraw(&shell.app, id, key);
                        }
                        seen = session
                            .store
                            .notifications()
                            .into_iter()
                            .map(|item| item.key)
                            .collect();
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
        self.window.is_active()
            && self.showing.get() == Some(account_id)
            && self
                .view(account_id)
                .is_some_and(|view| view.chat_view.current_chat_id() == item.chat_id)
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
fn fill_navigation_menu(menu: &gio::Menu, accounts: &[AccountRecord], can_add: bool) {
    menu.remove_all();

    let places = gio::Menu::new();
    places.append(Some("Chats"), Some("nav.chat-list"));
    places.append(Some("Archived Chats"), Some("nav.archived-chats"));
    places.append(Some("Saved Messages"), Some("nav.saved-messages"));
    menu.append_section(None, &places);

    let switcher = gio::Menu::new();
    for (position, record) in accounts.iter().enumerate() {
        let item = gio::MenuItem::new(
            Some(&tg_summary::account_menu_label(record, position)),
            None,
        );
        item.set_action_and_target_value(Some("win.switch-account"), Some(&record.id.to_variant()));
        switcher.append_item(&item);
    }
    menu.append_section(Some("Accounts"), &switcher);

    if can_add {
        let add = gio::Menu::new();
        add.append(Some("Add Account"), Some("win.add-account"));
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
    {
        let call_coordinator = Rc::clone(&call_coordinator);
        chat_view.connect_call(move |user_id, video| {
            call_coordinator.start_outgoing(user_id, video);
        });
    }
    let group_call_coordinator = group_calls::Coordinator::new(
        &shell.app,
        &gtk_window,
        session,
        &announcer,
        prefs,
        &shell.audio,
    );
    {
        let group_call_coordinator = Rc::clone(&group_call_coordinator);
        chat_view.connect_video_chat(move |chat_id, entry| {
            group_call_coordinator.activate(chat_id, entry);
        });
    }
    let chats = Rc::new(chat_list::build(session, &announcer, &gtk_window));

    let connection_label = gtk::Label::builder()
        .label("")
        .css_classes(["dim-label", "caption"])
        .build();
    // A status region's accessible name must stay its live text — giving it a
    // fixed label would make Orca read "Connection status" instead of the
    // state that just changed.
    connection_label.set_accessible_role(gtk::AccessibleRole::Status);

    // -- Search ------------------------------------------------------------
    let search = Rc::new(search::build(session, &announcer));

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

    // NOTE: never give a container the Presentation role — GTK drops the
    // whole subtree from the accessibility tree, not just the node.
    let navigation_menu = gio::Menu::new();
    fill_navigation_menu(
        &navigation_menu,
        &shell.accounts.records(),
        shell.accounts.can_add(),
    );
    let navigation_button = gtk::MenuButton::builder()
        .label("Navigation menu")
        .menu_model(&navigation_menu)
        .halign(gtk::Align::Start)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(6)
        .margin_end(6)
        .build();
    navigation_button.update_property(&[
        gtk::accessible::Property::Label("Navigation menu"),
        gtk::accessible::Property::Description(
            "Opens navigation options such as Saved Messages, switching account, and adding an account",
        ),
    ]);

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

    let sidebar_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sidebar_box.append(&navigation_button);
    sidebar_box.append(&connection_label);
    sidebar_box.append(&search.entry);
    sidebar_box.append(&sidebar_stack);

    let conversation_page = adw::NavigationPage::new(&chat_view.root, "Conversation");
    let split = adw::NavigationSplitView::builder()
        .sidebar(&adw::NavigationPage::new(&sidebar_box, "Chats"))
        .build();
    split.set_show_content(false);

    // The conversation page is not attached at all until a chat is chosen.
    // This keeps its history, composer and recorder out of both the visual
    // layout and the AT-SPI tree while the user is on the chat list.
    let split_weak = split.downgrade();
    let open_conversation: Rc<dyn Fn(tg_core::types::ChatId)> = Rc::new({
        let conversation_page = conversation_page.clone();
        let chat_view = Rc::clone(&chat_view);
        move |chat_id| {
            let Some(split) = split_weak.upgrade() else {
                return;
            };
            split.set_content(Some(&conversation_page));
            split.set_show_content(true);
            chat_view.open(chat_id);
        }
    });
    {
        let open = Rc::clone(&open_conversation);
        chats.connect_open(move |chat_id| open(chat_id));
    }
    {
        let chat_view = Rc::clone(&chat_view);
        chats.connect_deleted(move |chat_id| {
            if chat_view.current_chat_id() == chat_id {
                chat_view.close();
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
                announcer.announce(Class::Info, "Opening Saved Messages");
                match session.saved_messages_chat_id().await {
                    Ok(chat_id) => open(chat_id),
                    Err(error) => announcer.announce(
                        Class::Urgent,
                        &format!("Saved Messages could not be opened: {error}"),
                    ),
                }
                action.set_enabled(true);
            });
        }
    });
    navigation_actions.add_action(&saved_messages);

    // -- Tabs: Chats | Settings -------------------------------------------
    // `adw::ViewStack` + `ViewSwitcher` give a real tab list to assistive
    // technology (roles `tab list`/`tab`), and Ctrl+1 / Ctrl+2 reach them
    // without hunting for the switcher.
    let call_media = call_coordinator.native();
    let settings_view = Rc::new(settings::build(
        session,
        &announcer,
        prefs,
        &shell.audio,
        &gtk_window,
        call_media.as_ref(),
    ));
    let tabs = adw::ViewStack::new();
    tabs.add_titled(&split, Some("chats"), "Chats");
    tabs.add_titled(&settings_view.root, Some("settings"), "Settings");
    tabs.set_visible_child_name("chats");

    let switcher = adw::ViewSwitcher::builder()
        .stack(&tabs)
        .policy(adw::ViewSwitcherPolicy::Wide)
        .build();
    let switcher_bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    switcher_bar.set_halign(gtk::Align::Center);
    switcher_bar.set_margin_top(4);
    switcher_bar.set_margin_bottom(4);
    switcher_bar.append(&switcher);

    let tabbed = gtk::Box::new(gtk::Orientation::Vertical, 0);
    tabbed.append(&switcher_bar);
    tabbed.append(&tabs);
    tabs.set_vexpand(true);

    // -- Auth ↔ main routing ----------------------------------------------
    // Only an account that is being added offers a way out of the sign-in
    // screen; the first account has nowhere to go back to.
    let cancel = (shell.accounts.count() > 1).then(|| {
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
            .unwrap_or_else(|| "Cancel adding this account".to_owned());
        auth::Cancel {
            label,
            run: Rc::new({
                let shell = Rc::downgrade(shell);
                move || {
                    if let Some(shell) = shell.upgrade() {
                        shell.cancel_account(id, fallback);
                    }
                }
            }),
        }
    });
    let auth_view = auth::build(session, &announcer, cancel);
    let outer = gtk::Stack::new();
    outer.add_named(&auth_view.root, Some("auth"));
    outer.add_named(&tabbed, Some("main"));
    outer.insert_action_group("nav", Some(&navigation_actions));

    {
        let controller = gtk::EventControllerKey::new();
        controller.set_propagation_phase(gtk::PropagationPhase::Capture);
        let tabs = tabs.clone();
        let announcer_for_tabs = announcer.clone();
        let settings_list = settings_view.list();
        let chats_list = chats.list.clone();
        controller.connect_key_pressed(move |_, key, _, state| {
            if !state.contains(gtk::gdk::ModifierType::CONTROL_MASK) {
                return glib::Propagation::Proceed;
            }
            let (name, spoken) = match key {
                gtk::gdk::Key::_1 | gtk::gdk::Key::KP_1 => ("chats", "Chats"),
                gtk::gdk::Key::_2 | gtk::gdk::Key::KP_2 => ("settings", "Settings"),
                _ => return glib::Propagation::Proceed,
            };
            tabs.set_visible_child_name(name);
            announcer_for_tabs.announce(Class::Urgent, spoken);
            // A tab is only useful once focus is inside it; the settings list
            // needs a *row* focused, not the box (see `focus::focus_list`).
            if name == "settings" {
                focus::focus_list(&settings_list);
            } else {
                focus::focus_list(&chats_list);
            }
            glib::Propagation::Stop
        });
        outer.add_controller(controller);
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
                let chat_view = Rc::clone(&chat_view);
                let entry = search.entry.clone();
                move || {
                    Some(if chat_view.is_open() {
                        chat_view.first_header_widget()
                    } else {
                        entry.clone().upcast()
                    })
                }
            },
            {
                let entry = search.entry.clone();
                move || Some(entry.clone().upcast())
            },
        );
    }

    focus::make_single_tab_stop(
        &chat_view.history_widget(),
        {
            let chat_view = Rc::clone(&chat_view);
            let visible = visible_sidebar_list.clone();
            move || {
                chat_view
                    .reactions_focus_widget()
                    .or_else(|| chat_view.bot_focus_widget())
                    .or_else(|| chat_view.attach_button_widget())
                    .or_else(|| chat_view.composer_widget())
                    .or_else(|| Some(visible()))
            }
        },
        {
            let chat_view = Rc::clone(&chat_view);
            move || Some(chat_view.search_button_widget())
        },
    );

    focus::make_single_tab_stop(
        &chat_view.voice_call_button_widget(),
        {
            let chat_view = Rc::clone(&chat_view);
            move || Some(chat_view.video_call_button_widget())
        },
        {
            let chat_view = Rc::clone(&chat_view);
            move || Some(chat_view.title_button_widget())
        },
    );
    focus::make_single_tab_stop(
        &chat_view.video_call_button_widget(),
        {
            let chat_view = Rc::clone(&chat_view);
            move || Some(chat_view.search_button_widget())
        },
        {
            let chat_view = Rc::clone(&chat_view);
            move || Some(chat_view.voice_call_button_widget())
        },
    );
    // A group's video-chat control sits where the one-to-one call buttons sit
    // in a private chat; the two never appear together, so the hop back skips
    // whichever pair is hidden rather than stopping on an unfocusable widget.
    focus::make_single_tab_stop(
        &chat_view.video_chat_button_widget(),
        {
            let chat_view = Rc::clone(&chat_view);
            move || Some(chat_view.search_button_widget())
        },
        {
            let chat_view = Rc::clone(&chat_view);
            move || {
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
            let chat_view = Rc::clone(&chat_view);
            move || Some(chat_view.title_button_widget())
        },
        {
            let visible = visible_sidebar_list.clone();
            move || Some(visible())
        },
    );
    focus::make_single_tab_stop(
        &chat_view.title_button_widget(),
        {
            let chat_view = Rc::clone(&chat_view);
            move || {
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
            let chat_view = Rc::clone(&chat_view);
            move || Some(chat_view.profile_button_widget())
        },
    );
    focus::make_single_tab_stop(
        &chat_view.search_button_widget(),
        {
            let chat_view = Rc::clone(&chat_view);
            move || Some(chat_view.history_focus_widget())
        },
        {
            let chat_view = Rc::clone(&chat_view);
            move || {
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
            let chat_view = Rc::clone(&chat_view);
            let visible = visible_sidebar_list.clone();
            move || {
                chat_view
                    .attach_button_widget()
                    .or_else(|| chat_view.composer_widget())
                    .or_else(|| Some(visible()))
            }
        },
        {
            // Not `history_focus_widget`: that answers "where was the
            // cursor", which a bot's edit of its own message invalidates.
            let chat_view = Rc::clone(&chat_view);
            move || Some(chat_view.bot_owner_widget())
        },
    );

    focus::make_single_tab_stop(
        &chat_view.reactions_list_widget(),
        {
            let chat_view = Rc::clone(&chat_view);
            let visible = visible_sidebar_list.clone();
            move || {
                chat_view
                    .bot_focus_widget()
                    .or_else(|| chat_view.attach_button_widget())
                    .or_else(|| chat_view.composer_widget())
                    .or_else(|| Some(visible()))
            }
        },
        {
            let chat_view = Rc::clone(&chat_view);
            move || Some(chat_view.history_focus_widget())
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
            if outer_for_focus.root().is_none() {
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
                announcer_for_focus.announce(Class::Info, "Chat list");
            }
        });
    }

    // Ctrl+F follows Unigram: when a conversation is open it searches that
    // conversation. Ctrl+K always reaches the chat-list/global search box;
    // with no conversation open Ctrl+F remains its familiar alias.
    {
        let controller = gtk::EventControllerKey::new();
        controller.set_propagation_phase(gtk::PropagationPhase::Capture);
        let entry = search.entry.clone();
        let chat_view = Rc::clone(&chat_view);
        controller.connect_key_pressed(move |_, key, _, state| {
            let ctrl = state.contains(gtk::gdk::ModifierType::CONTROL_MASK);
            if ctrl && key == gtk::gdk::Key::f && chat_view.is_open() {
                chat_view.open_message_search();
                return glib::Propagation::Stop;
            }
            if ctrl && matches!(key, gtk::gdk::Key::f | gtk::gdk::Key::k) {
                entry.grab_focus();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        outer.add_controller(controller);
    }

    // -- Escape ------------------------------------------------------------
    // Bound once, on this account's surface, in the capture phase: a
    // per-widget handler only fires when focus happens to sit on that widget.
    // The ladder itself is `tg_core::interaction::resolve_escape`; the shell
    // supplies the search state because Escape spans both surfaces.
    {
        let controller = gtk::EventControllerKey::new();
        controller.set_propagation_phase(gtk::PropagationPhase::Capture);
        let chat_view = Rc::clone(&chat_view);
        let search = Rc::clone(&search);
        let window_for_focus: gtk::Window = window.clone().upcast();
        let chats_list = chats.list.clone();
        let announcer = announcer.clone();
        let settings_for_escape = Rc::clone(&settings_view);
        let tabs_for_escape = tabs.clone();
        controller.connect_key_pressed(move |_, key, _, _| {
            if key != gtk::gdk::Key::Escape {
                return glib::Propagation::Proceed;
            }
            // The Settings tab owns Escape while a category page is open: it
            // means "back to the category list", and must not reach past the
            // tab to close a conversation waiting on the other one.
            if tabs_for_escape.visible_child_name().as_deref() == Some("settings")
                && settings_for_escape.go_back()
            {
                return glib::Propagation::Stop;
            }
            let mut context = chat_view.escape_context();
            context.focus_in_search = focus::is_within(
                &window_for_focus,
                &[search.entry.clone().upcast(), search.list.clone().upcast()],
            );
            context.search_active = search.has_query();

            match tg_core::interaction::resolve_escape(context) {
                EscapeAction::Propagate => glib::Propagation::Proceed,
                EscapeAction::ClearSearch => {
                    search.reset();
                    focus::focus_list(&chats_list);
                    announcer.announce(Class::Chatter, "Search cleared");
                    glib::Propagation::Stop
                }
                action => {
                    chat_view.perform_escape(action);
                    glib::Propagation::Stop
                }
            }
        });
        outer.add_controller(controller);
    }

    // Escape at the composer closes the conversation and returns the user to
    // the chat list, where focus lands on the row they came from.
    {
        let chats_list = chats.list.clone();
        let split = split.downgrade();
        chat_view.connect_close(move || {
            if let Some(split) = split.upgrade() {
                split.set_show_content(false);
                split.set_content(None::<&adw::NavigationPage>);
            }
            focus::focus_list(&chats_list);
        });
    }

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
                    tabs_for_auth.set_visible_child_name("chats");
                    outer_for_auth.set_visible_child_name("main");
                    // Signing in on a background account must not speak or
                    // steal focus from the account being read.
                    if outer_for_auth.root().is_some() {
                        announcer_for_auth.announce(Class::Info, "Signed in, chat list");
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
                ConnectionState::WaitingForNetwork => "Waiting for network…",
                ConnectionState::Connecting | ConnectionState::ConnectingToProxy => "Connecting…",
                ConnectionState::Updating => "Updating…",
                ConnectionState::Ready => "Connected",
            };
            connection_label.set_label(if state == ConnectionState::Ready {
                ""
            } else {
                text
            });
            if state != previous {
                // Announce transitions into and out of degraded states once,
                // and only for the account on screen — a background account
                // reconnecting is not this user's business.
                let announce =
                    state != ConnectionState::Ready || previous != ConnectionState::Ready;
                if announce && outer_for_conn.root().is_some() {
                    announcer_for_conn.announce(Class::Connection, text);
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
        chats_list: chats.list.clone(),
        navigation_menu,
        open_chat: open_conversation,
    }
}

/// Applies the theme and text-size preferences, and keeps applying them as
/// they change. The font scale is a CSS provider rather than a widget
/// property so it reaches every message row, including ones built later.
fn apply_appearance(prefs: &Prefs) {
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
            "listbox row {{ font-size: {}%; }}",
            (settings.font_scale * 100.0).round() as i64
        ));
    });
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
                vec!["Chats", "Archived Chats", "Saved Messages"],
                vec!["Ada", "Grace"],
                vec!["Add Account"],
            ]
        );
    }

    /// At the cap the entry disappears rather than staying and failing, so
    /// there is nothing to find that cannot work.
    #[test]
    fn add_account_is_absent_at_the_cap() {
        let menu = gio::Menu::new();
        let full: Vec<AccountRecord> = (0..MAX_ACCOUNTS as u32)
            .map(|id| account(id, &format!("Account {id}")))
            .collect();
        fill_navigation_menu(&menu, &full, false);
        let sections = labels(&menu);
        assert_eq!(sections.len(), 2);
        assert_eq!(sections[1].len(), MAX_ACCOUNTS);
    }

    /// A switch item must carry the account id as its action target,
    /// otherwise the radio group cannot tell which one is checked.
    #[test]
    fn switch_items_target_their_account_id() {
        use gtk::prelude::*;
        let menu = gio::Menu::new();
        fill_navigation_menu(&menu, &[account(0, "Ada"), account(3, "Grace")], true);
        let accounts = menu
            .item_link(1, gio::MENU_LINK_SECTION)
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
}
