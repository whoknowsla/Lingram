//! Secret-chat surfaces: the encryption key and the self-destruct timer.
//!
//! Both are opened from the conversation information dialog, which is where
//! Unigram puts them too (`ProfileHeader.UpdateSecretChat`). Neither is a
//! chat-list concern, and neither belongs in the composer.

use std::sync::Arc;

use gtk::prelude::*;
use tg_core::types::{ChatId, ChatKind, SecretChat};
use tg_core::Session;

use crate::announcer::{Announcer, Class};

/// The key fingerprint, read-only and selectable.
///
/// Unigram draws an identicon from the same bytes and prints the hex beside
/// it (`IdenticonPopup`). Only the hex is built here: an image cannot be
/// compared without sight, and it carries no information the text does not.
/// The text is in a `TextView` rather than a label so it can be selected and
/// copied — comparing it with the other person means reading it out or
/// pasting it somewhere.
pub fn present_encryption_key(
    announcer: &Announcer,
    parent: &gtk::Window,
    peer_name: &str,
    secret: &SecretChat,
    on_close: impl Fn() + 'static,
) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Encryption key")
        .default_width(460)
        .build();
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.set_margin_end(12);

    let heading = gtk::Label::builder()
        .label("Encryption key")
        .xalign(0.0)
        .wrap(true)
        .css_classes(["title-3"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    root.append(&heading);

    let description = tg_summary::encryption_key_description(peer_name);
    let description_label = gtk::Label::builder()
        .label(&description)
        .xalign(0.0)
        .wrap(true)
        .build();
    root.append(&description_label);

    let key_text = tg_summary::encryption_key_text(&secret.key_hash);
    let view = gtk::TextView::builder()
        .editable(false)
        .cursor_visible(true)
        .monospace(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        .build();
    let body = if key_text.is_empty() {
        // A pending secret chat has no key yet. Saying so is the whole
        // answer; an empty box would read as a broken dialog.
        "This secret chat has no encryption key yet. It appears once the \
         other person's device has accepted."
            .to_owned()
    } else {
        key_text
    };
    view.buffer().set_text(&body);
    // The view renames itself from its own contents, so the name is set
    // explicitly and the description carries what it is for.
    view.update_property(&[
        gtk::accessible::Property::Label("Encryption key"),
        gtk::accessible::Property::Description(&description),
    ]);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(120)
        .child(&view)
        .build();
    root.append(&scroller);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_halign(gtk::Align::End);
    let copy = gtk::Button::with_label("Copy key");
    let close = gtk::Button::with_label("Close");
    buttons.append(&copy);
    buttons.append(&close);
    root.append(&buttons);
    window.set_child(Some(&root));

    let copied = body.clone();
    let announcer_copy = announcer.clone();
    copy.connect_clicked(move |button| {
        button.clipboard().set_text(&copied);
        announcer_copy.announce(Class::Chatter, "Encryption key copied");
    });
    close.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| window.close()
    ));
    wire_escape(&window);
    window.connect_close_request(move |_| {
        on_close();
        glib::Propagation::Proceed
    });
    window.present();
    view.grab_focus();
}

/// The self-destruct timer. A drop-down rather than a list of rows because a
/// `GtkDropDown` keeps combobox semantics on the keyboard, which
/// `AdwComboRow` does not (`IMPLEMENTATION_STATUS.md`).
pub fn present_self_destruct_timer(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    chat_id: ChatId,
    kind: ChatKind,
    current_seconds: i64,
    on_close: impl Fn() + 'static,
) {
    let options: Vec<i64> = tg_core::secret::self_destruct_options_for(&kind, current_seconds);
    let labels: Vec<String> = options
        .iter()
        .map(|seconds| tg_summary::self_destruct_timer_label(*seconds))
        .collect();
    let secret = matches!(kind, ChatKind::Secret { .. });

    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(if secret {
            "Self-destruct timer"
        } else {
            "Auto-delete messages"
        })
        .default_width(420)
        .build();
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.set_margin_end(12);

    let heading = gtk::Label::builder()
        .label(if secret {
            "Self-destruct timer"
        } else {
            "Auto-delete messages"
        })
        .xalign(0.0)
        .wrap(true)
        .css_classes(["title-3"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    root.append(&heading);
    let explanation = gtk::Label::builder()
        .label(if secret {
            "Messages sent from now on disappear from both devices after the \
             time you choose. Messages already sent are not affected."
        } else {
            "Messages sent from now on are deleted for everyone after the time \
             you choose. Messages already sent are not affected."
        })
        .xalign(0.0)
        .wrap(true)
        .build();
    root.append(&explanation);

    // A drop-down renames itself after its selection, so a Label property
    // would not survive; the relation to a real label widget does.
    let choice_label = gtk::Label::builder().label("Timer").xalign(0.0).build();
    let model: Vec<&str> = labels.iter().map(String::as_str).collect();
    let drop_down = gtk::DropDown::from_strings(&model);
    if let Some(index) = tg_core::secret::self_destruct_index(&options, current_seconds) {
        drop_down.set_selected(index as u32);
    }
    drop_down.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
        choice_label.upcast_ref()
    ])]);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&choice_label);
    row.append(&drop_down);
    root.append(&row);

    let status = gtk::Label::builder()
        .label("")
        .xalign(0.0)
        .wrap(true)
        .build();
    status.set_accessible_role(gtk::AccessibleRole::Status);
    root.append(&status);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label("Cancel");
    let apply = gtk::Button::with_label("Set timer");
    buttons.append(&cancel);
    buttons.append(&apply);
    root.append(&buttons);
    window.set_child(Some(&root));

    cancel.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| window.close()
    ));
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let chosen = drop_down.clone();
    apply.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[weak]
        status,
        move |apply| {
            let Some(seconds) = options.get(chosen.selected() as usize).copied() else {
                return;
            };
            if seconds == current_seconds {
                window.close();
                return;
            }
            apply.set_sensitive(false);
            status.set_label("Setting the timer\u{2026}");
            let session = Arc::clone(&session);
            let announcer = announcer.clone();
            let apply = apply.clone();
            glib::spawn_future_local(async move {
                // Every write reports its outcome: a silent failure would
                // leave the drop-down claiming a timer the server never set.
                match session.set_message_auto_delete_time(chat_id, seconds).await {
                    Ok(()) => {
                        announcer.announce(
                            Class::Info,
                            &format!(
                                "Timer set to {}",
                                tg_summary::self_destruct_timer_label(seconds)
                            ),
                        );
                        window.close();
                    }
                    Err(error) => {
                        let message = format!("The timer could not be set: {error}");
                        status.set_label(&message);
                        announcer.announce(Class::Urgent, &message);
                        apply.set_sensitive(true);
                    }
                }
            });
        }
    ));
    wire_escape(&window);
    window.connect_close_request(move |_| {
        on_close();
        glib::Propagation::Proceed
    });
    window.present();
    drop_down.grab_focus();
}

fn wire_escape(window: &gtk::Window) {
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
}
