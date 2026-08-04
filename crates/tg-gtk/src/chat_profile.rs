//! Conversation profile/details surface opened from the chat title.

use std::sync::Arc;

use gtk::prelude::*;
use tg_core::types::{ChatId, ChatProfile};
use tg_core::Session;

use crate::announcer::{Announcer, Class};
use crate::focus;

pub fn present(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    chat_id: ChatId,
    title: &str,
    on_close: impl Fn() + 'static,
) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(format!("{title} information"))
        .default_width(520)
        .default_height(480)
        .build();
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.set_margin_end(12);

    let heading = gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .wrap(true)
        .css_classes(["title-3"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    root.append(&heading);
    let status = gtk::Label::builder()
        .label("Loading chat information…")
        .xalign(0.0)
        .wrap(true)
        .build();
    status.set_accessible_role(gtk::AccessibleRole::Status);
    root.append(&status);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label("Chat information"),
        gtk::accessible::Property::Description("Use Up and Down to read each detail."),
    ]);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&list)
        .build();
    root.append(&scroller);
    let close = gtk::Button::builder()
        .label("Close")
        .halign(gtk::Align::End)
        .build();
    root.append(&close);
    window.set_child(Some(&root));

    close.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| window.close()
    ));
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                window.close();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    ));
    window.add_controller(keys);
    focus::ignore_horizontal_arrows(&list);
    focus::make_single_tab_stop(
        &list,
        {
            let close = close.clone();
            move || Some(close.clone().upcast())
        },
        || None,
    );
    window.connect_close_request(move |_| {
        on_close();
        glib::Propagation::Proceed
    });
    window.present();
    heading.grab_focus();

    let session = Arc::clone(session);
    let announcer = announcer.clone();
    glib::spawn_future_local(async move {
        match session.chat_profile(chat_id).await {
            Ok(profile) => render(&list, &status, &profile),
            Err(error) => {
                tracing::warn!(%error, "loading chat profile failed");
                status.set_label("Chat information could not be loaded");
                announcer.announce(
                    Class::Urgent,
                    &format!("Chat information could not be loaded: {error}"),
                );
                close.grab_focus();
            }
        }
    });
}

fn render(list: &gtk::ListBox, status: &gtk::Label, profile: &ChatProfile) {
    let rows = tg_summary::chat_profile_rows(profile, now_unix());
    for (name, value) in rows {
        let narration = format!("{name}, {value}");
        let visual = gtk::Label::builder()
            .label(format!("{name}: {value}"))
            .xalign(0.0)
            .wrap(true)
            .margin_top(8)
            .margin_bottom(8)
            .margin_start(12)
            .margin_end(12)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let row = gtk::ListBoxRow::builder().child(&visual).build();
        row.update_property(&[gtk::accessible::Property::Label(&narration)]);
        list.append(&row);
    }
    status.set_label("Chat information loaded");
    focus::focus_list(list);
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
