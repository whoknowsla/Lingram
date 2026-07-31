//! Application window: auth stack ↔ main split view, connection status
//! announcements, online-state mirroring, shutdown draft flush.

use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use glib::clone;
use tg_core::types::{AuthState, ConnectionState};
use tg_core::Session;

use crate::announcer::{Announcer, Class};
use crate::{auth, chat_list, chat_view};

pub fn build_window(app: &adw::Application, session: &Arc<Session>) {
    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Lingram")
        .default_width(1000)
        .default_height(700)
        .build();

    let announcer = Announcer::new(&window);

    // -- Main (post-auth) layout ------------------------------------------
    let gtk_window: gtk::Window = window.clone().upcast();
    let chat_view = Rc::new(chat_view::build(session, &announcer, &gtk_window));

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

    // NOTE: never give a container the Presentation role — GTK drops the
    // whole subtree from the accessibility tree, not just the node.
    let sidebar_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
    sidebar_box.append(&connection_label);
    sidebar_box.append(&chats.root);

    let split = adw::NavigationSplitView::builder()
        .sidebar(&adw::NavigationPage::new(&sidebar_box, "Chats"))
        .content(&adw::NavigationPage::new(&chat_view.root, "Conversation"))
        .build();

    // Escape at the composer closes the conversation and returns the user to
    // the chat list, where focus lands on the row they came from.
    {
        let chats_list = chats.list.clone();
        let split = split.clone();
        chat_view.connect_close(move || {
            split.set_show_content(false);
            if let Some(row) = chats_list.selected_row() {
                row.grab_focus();
            } else {
                chats_list.grab_focus();
            }
        });
    }

    // -- Auth ↔ main routing ----------------------------------------------
    let auth_view = auth::build(session, &announcer);
    let outer = gtk::Stack::new();
    outer.add_named(&auth_view.root, Some("auth"));
    outer.add_named(&split, Some("main"));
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
                    chats_list.grab_focus();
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
