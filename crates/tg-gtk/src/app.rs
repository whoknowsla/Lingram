//! Application window: auth stack ↔ main split view, connection status
//! announcements, online-state mirroring, shutdown draft flush.

use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use glib::clone;
use tg_core::interaction::EscapeAction;
use tg_core::types::{AuthState, ConnectionState};
use tg_core::Session;

use crate::announcer::{Announcer, Class};
use crate::prefs::Prefs;
use crate::{auth, chat_list, chat_view, focus, search, settings};

pub fn build_window(app: &adw::Application, session: &Arc<Session>, prefs: &Prefs) {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Lingram")
        .default_width(1000)
        .default_height(700)
        .build();

    let announcer = Announcer::new(&window);
    announcer.follow(prefs);
    apply_appearance(prefs);

    // -- Main (post-auth) layout ------------------------------------------
    let gtk_window: gtk::Window = window.clone().upcast();
    let chat_view = Rc::new(chat_view::build(session, &announcer, &gtk_window, prefs));

    let chats = {
        let chat_view = Rc::clone(&chat_view);
        chat_list::build(session, move |chat_id| {
            chat_view.open(chat_id);
        })
    };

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
    {
        let chat_view = Rc::clone(&chat_view);
        search.connect_open(move |chat_id| chat_view.open(chat_id));
    }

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
    let sidebar_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sidebar_box.append(&connection_label);
    sidebar_box.append(&search.entry);
    sidebar_box.append(&sidebar_stack);

    let split = adw::NavigationSplitView::builder()
        .sidebar(&adw::NavigationPage::new(&sidebar_box, "Chats"))
        .content(&adw::NavigationPage::new(&chat_view.root, "Conversation"))
        .build();

    // -- Tabs: Chats | Settings -------------------------------------------
    // `adw::ViewStack` + `ViewSwitcher` give a real tab list to assistive
    // technology (roles `tab list`/`tab`), and Ctrl+1 / Ctrl+2 reach them
    // without hunting for the switcher.
    let settings_view = settings::build(session, &announcer, prefs, &gtk_window);
    let tabs = adw::ViewStack::new();
    tabs.add_titled(&split, Some("chats"), "Chats");
    tabs.add_titled(&settings_view.root, Some("settings"), "Settings");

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

    {
        let controller = gtk::EventControllerKey::new();
        controller.set_propagation_phase(gtk::PropagationPhase::Capture);
        let tabs = tabs.clone();
        let announcer_for_tabs = announcer.clone();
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
            glib::Propagation::Stop
        });
        window.add_controller(controller);
    }

    // -- Focus order -------------------------------------------------------
    // Each list is one tab stop; Tab cycles search → chat list → history →
    // composer. Without this, Tab walks every chat row one at a time.
    let visible_sidebar_list = {
        let sidebar_stack = sidebar_stack.clone();
        let chats_list = chats.list.clone();
        let results_list = search.list.clone();
        move || -> gtk::Widget {
            if sidebar_stack.visible_child_name().as_deref() == Some("results") {
                results_list.clone().upcast()
            } else {
                chats_list.clone().upcast()
            }
        }
    };

    focus::ignore_horizontal_arrows(&chats.list);

    focus::make_single_tab_stop(
        &search.entry,
        {
            let visible = visible_sidebar_list.clone();
            move || Some(visible())
        },
        {
            let chat_view = Rc::clone(&chat_view);
            let visible = visible_sidebar_list.clone();
            move || {
                Some(if chat_view.is_open() {
                    chat_view.composer_widget()
                } else {
                    visible()
                })
            }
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
                        chat_view.history_widget()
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
            move || Some(chat_view.composer_widget())
        },
        {
            let visible = visible_sidebar_list.clone();
            move || Some(visible())
        },
    );

    // The chat list fills in asynchronously, so the focus that follows
    // sign-in lands on an empty list — on the ListBox itself, which leaves
    // its cursor row unset and makes Up/Down walk straight back out. Move to
    // the first row as soon as there is one, and only while focus is still
    // sitting on the list: if the user has already typed into the search box
    // or opened a chat, leave them alone.
    //
    // GTK's own initial focus goes to the first focusable widget, which is
    // the search box, so "nothing has really been chosen yet" also covers an
    // empty search box — the reported symptom was landing in the search box
    // with no way to arrow into the chats.
    {
        let chats_list = chats.list.clone();
        let entry = search.entry.clone();
        let window_for_focus: gtk::Window = window.clone().upcast();
        let announcer_for_focus = announcer.clone();
        chats.connect_populated(move || {
            let focused = gtk::prelude::GtkWindowExt::focus(&window_for_focus);
            let claimable = match &focused {
                None => true,
                Some(widget) => {
                    widget == chats_list.upcast_ref::<gtk::Widget>()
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

    // Ctrl+F / Ctrl+K reach the search box from anywhere.
    {
        let controller = gtk::EventControllerKey::new();
        controller.set_propagation_phase(gtk::PropagationPhase::Capture);
        let entry = search.entry.clone();
        controller.connect_key_pressed(move |_, key, _, state| {
            let ctrl = state.contains(gtk::gdk::ModifierType::CONTROL_MASK);
            if ctrl && matches!(key, gtk::gdk::Key::f | gtk::gdk::Key::k) {
                entry.grab_focus();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
        window.add_controller(controller);
    }

    // -- Escape ------------------------------------------------------------
    // Bound once, on the window, in the capture phase: a per-widget handler
    // only fires when focus happens to sit on that widget. The ladder itself
    // is `tg_core::interaction::resolve_escape`; the shell supplies the
    // search state because Escape spans both surfaces.
    {
        let controller = gtk::EventControllerKey::new();
        controller.set_propagation_phase(gtk::PropagationPhase::Capture);
        let chat_view = Rc::clone(&chat_view);
        let search = Rc::clone(&search);
        let window_for_focus: gtk::Window = window.clone().upcast();
        let chats_list = chats.list.clone();
        let announcer = announcer.clone();
        controller.connect_key_pressed(move |_, key, _, _| {
            if key != gtk::gdk::Key::Escape {
                return glib::Propagation::Proceed;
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
        window.add_controller(controller);
    }

    // Escape at the composer closes the conversation and returns the user to
    // the chat list, where focus lands on the row they came from.
    {
        let chats_list = chats.list.clone();
        let split = split.clone();
        chat_view.connect_close(move || {
            split.set_show_content(false);
            focus::focus_list(&chats_list);
        });
    }

    // -- Auth ↔ main routing ----------------------------------------------
    let auth_view = auth::build(session, &announcer);
    let outer = gtk::Stack::new();
    outer.add_named(&auth_view.root, Some("auth"));
    outer.add_named(&tabbed, Some("main"));
    window.set_content(Some(&outer));

    let mut auth_rx = session.auth_state();
    let announcer_for_auth = announcer.clone();
    let outer_for_auth = outer.clone();
    let chats_list = chats.list.clone();
    glib::spawn_future_local(async move {
        let mut was_ready = false;
        loop {
            let ready = *auth_rx.borrow_and_update() == AuthState::Ready;
            if ready != was_ready {
                was_ready = ready;
                if ready {
                    outer_for_auth.set_visible_child_name("main");
                    announcer_for_auth.announce(Class::Info, "Signed in, chat list");
                    focus::focus_list(&chats_list);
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
                // Announce transitions into and out of degraded states once.
                let announce =
                    state != ConnectionState::Ready || previous != ConnectionState::Ready;
                if announce {
                    announcer_for_conn.announce(Class::Connection, text);
                }
                previous = state;
            }
            if connection_rx.changed().await.is_err() {
                break;
            }
        }
    });

    // -- Shutdown: flush drafts, go offline -------------------------------
    let session_for_close = Arc::clone(session);
    let chat_view_for_close = Rc::clone(&chat_view);
    window.connect_close_request(move |_| {
        chat_view_for_close.flush();
        session_for_close.set_online(false);
        glib::Propagation::Proceed
    });

    // Focus the sidebar list initially (auth screens grab their own focus).
    window.connect_is_active_notify(clone!(
        #[strong]
        session,
        move |w| {
            session.set_online(w.is_active());
        }
    ));

    window.present();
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
