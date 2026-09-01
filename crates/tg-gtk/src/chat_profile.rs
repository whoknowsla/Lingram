//! Conversation profile/details surface opened from the chat title.

use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use tg_core::types::{ChatId, ChatKind, ChatProfile};
use tg_core::Session;

use crate::announcer::{Announcer, Class};
use crate::focus;

/// Opens the chat information window.
///
/// `on_chat_replaced` is forwarded from the group/channel editor: upgrading a
/// basic group deactivates it and hands back a different chat, and this
/// window's own `chat_id` dies with it, so the caller has to move the
/// conversation across.
pub fn present(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    chat_id: ChatId,
    title: &str,
    on_chat_replaced: impl Fn(ChatId) + 'static,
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
    // Secret-chat controls, revealed only once the profile says it is one.
    // A hidden widget must never be a tab stop, so they start invisible and
    // `make_single_tab_stop` below is given the visible one at press time.
    let actions = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    actions.set_halign(gtk::Align::End);
    actions.set_visible(false);
    let timer_button = gtk::Button::builder()
        .label("Self-destruct timer\u{2026}")
        .visible(false)
        .build();
    timer_button.update_property(&[gtk::accessible::Property::Description(
        "Chooses how long after sending a message disappears from both devices",
    )]);
    let key_button = gtk::Button::builder()
        .label("Encryption key\u{2026}")
        .visible(false)
        .build();
    key_button.update_property(&[gtk::accessible::Property::Description(
        "Shows the key fingerprint to compare with the other person's device",
    )]);
    // Where Unigram puts it too: editing a group or channel is reached from
    // its profile, not from the chat list (`ProfilePage` -> `SupergroupEditPage`).
    // Absent unless this account may change something.
    let edit_button = gtk::Button::builder()
        .label("Edit\u{2026}")
        .visible(false)
        .build();
    actions.append(&edit_button);
    actions.append(&timer_button);
    actions.append(&key_button);
    root.append(&actions);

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
            // Never aim a tab stop at a hidden widget: the secret-chat
            // buttons only exist once the profile turns out to be one.
            let close = close.clone();
            let edit_button = edit_button.clone();
            let timer_button = timer_button.clone();
            let key_button = key_button.clone();
            move || {
                Some(if edit_button.is_visible() {
                    edit_button.clone().upcast()
                } else if timer_button.is_visible() {
                    timer_button.clone().upcast()
                } else if key_button.is_visible() {
                    key_button.clone().upcast()
                } else {
                    close.clone().upcast()
                })
            }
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
    let on_chat_replaced = Rc::new(on_chat_replaced);
    glib::spawn_future_local(async move {
        match session.chat_profile(chat_id).await {
            Ok(profile) => {
                render(&list, &status, &profile);
                // The encryption key exists only in a secret chat; the timer
                // exists in any chat this account may set one in, and turning
                // an existing one off is the "Off" entry in the same list.
                if let Some(secret) = profile.secret_chat.clone() {
                    key_button.set_visible(true);
                    let name = profile.title.clone();
                    let announcer_key = announcer.clone();
                    let window_key = window.clone();
                    key_button.connect_clicked(move |_| {
                        crate::secret::present_encryption_key(
                            &announcer_key,
                            &window_key,
                            &name,
                            &secret,
                            || {},
                        );
                    });
                }
                if profile.can_set_auto_delete {
                    timer_button.set_visible(true);
                    if profile.secret_chat.is_none() {
                        timer_button.set_label("Auto-delete messages\u{2026}");
                        timer_button.update_property(&[gtk::accessible::Property::Description(
                            "Chooses how long after sending a message is deleted for everyone, \
                             or turns an existing timer off",
                        )]);
                    }
                    let session_timer = Arc::clone(&session);
                    let announcer_timer = announcer.clone();
                    let window_timer = window.clone();
                    let kind = profile.kind;
                    let seconds = profile.message_auto_delete_time;
                    timer_button.connect_clicked(move |_| {
                        crate::secret::present_self_destruct_timer(
                            &session_timer,
                            &announcer_timer,
                            &window_timer,
                            chat_id,
                            kind,
                            seconds,
                            || {},
                        );
                    });
                }
                if profile.can_edit {
                    let is_channel =
                        matches!(profile.kind, ChatKind::Supergroup { is_channel: true });
                    let label = tg_summary::chat_edit_title(is_channel);
                    edit_button.set_label(label);
                    edit_button.update_property(&[
                        gtk::accessible::Property::Label(label),
                        gtk::accessible::Property::Description(
                            "Opens the name, description, type, permissions and history \
                             settings of this chat",
                        ),
                    ]);
                    edit_button.set_visible(true);
                    let session_edit = Arc::clone(&session);
                    let announcer_edit = announcer.clone();
                    let window_edit = window.clone();
                    let replaced = Rc::clone(&on_chat_replaced);
                    edit_button.connect_clicked(move |_| {
                        let window_edit = window_edit.clone();
                        let replaced = Rc::clone(&replaced);
                        crate::chat_edit::present(
                            &session_edit,
                            &announcer_edit,
                            &window_edit.clone(),
                            chat_id,
                            move |new_chat_id| {
                                // This window is about a chat that no longer
                                // exists; closing it is the only honest
                                // outcome, and the caller reopens the new one.
                                window_edit.close();
                                replaced(new_chat_id);
                            },
                            || {},
                        );
                    });
                }
                actions.set_visible(
                    edit_button.is_visible()
                        || timer_button.is_visible()
                        || key_button.is_visible(),
                );
            }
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
