//! Secret-chat surfaces: the encryption key and the self-destruct timer.
//!
//! Both are opened from the conversation information dialog. Neither is a
//! chat-list concern, and neither belongs in the composer.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use tg_core::types::{ChatId, ChatKind, SecretChat};
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::focus::wire_escape;

/// The key fingerprint, read-only and selectable.
///
/// Only the hex is built, with no identicon drawn from the same bytes: an
/// image cannot be compared without sight, and it carries no information the
/// text does not.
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
        .title(t!("secret-key-title"))
        .default_width(460)
        .build();
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.set_margin_end(12);

    let heading = gtk::Label::builder()
        .label(t!("secret-key-title"))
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
    // A pending secret chat has no key yet. Saying so is the whole answer;
    // an empty box would read as a broken dialog.
    if key_text.is_empty() {
        view.buffer().set_text(&t!("secret-key-pending"));
    } else {
        view.buffer().set_text(&key_text);
    }
    // The view renames itself from its own contents, so the name is set
    // explicitly and the description carries what it is for.
    view.update_property(&[
        gtk::accessible::Property::Label(&t!("secret-key-title")),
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
    // Absent, not merely disabled, while there is no key: the placeholder is
    // not something to paste or compare, and "key copied" for it would be
    // false. An insensitive button would still cost a stop.
    let copy = gtk::Button::builder()
        .label(t!("secret-copy-key"))
        .visible(!key_text.is_empty())
        .build();
    let close = gtk::Button::with_label(&t!("common-close"));
    buttons.append(&copy);
    buttons.append(&close);
    root.append(&buttons);
    window.set_child(Some(&root));

    let announcer_copy = announcer.clone();
    copy.connect_clicked(move |button| {
        if key_text.is_empty() {
            return;
        }
        button.clipboard().set_text(&key_text);
        // `Info`, not `Chatter`: a clipboard write is otherwise imperceptible,
        // and `Chatter` is silent at the default verbosity (the rule every
        // other copy confirmation here follows).
        announcer_copy.announce(Class::Info, &t!("secret-key-copied"));
    });
    crate::widgets::close_on_click(&close, &window);
    wire_escape(&window);
    window.connect_close_request(move |_| {
        on_close();
        glib::Propagation::Proceed
    });
    // The copy confirmation is said while the user is in this window
    // (invariant 61).
    announcer.add_root(&window);
    window.present();
    view.grab_focus();
}

/// The self-destruct timer. A drop-down rather than a list of rows because a
/// `GtkDropDown` keeps combobox semantics on the keyboard, which
/// `AdwComboRow` does not (`docs/developer/accessibility-rules.md`).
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
            t!("secret-self-destruct-title")
        } else {
            t!("secret-auto-delete-title")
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
            t!("secret-self-destruct-title")
        } else {
            t!("secret-auto-delete-title")
        })
        .xalign(0.0)
        .wrap(true)
        .css_classes(["title-3"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    root.append(&heading);
    let explanation = gtk::Label::builder()
        .label(if secret {
            t!("secret-self-destruct-explain")
        } else {
            t!("secret-auto-delete-explain")
        })
        .xalign(0.0)
        .wrap(true)
        .build();
    root.append(&explanation);

    // A drop-down renames itself after its selection, so a Label property
    // would not survive; the relation to a real label widget does.
    let choice_label = gtk::Label::builder()
        .label(t!("secret-timer"))
        .xalign(0.0)
        .build();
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
    let cancel = gtk::Button::with_label(&t!("common-cancel"));
    let apply = gtk::Button::with_label(&t!("secret-set-timer"));
    buttons.append(&cancel);
    buttons.append(&apply);
    root.append(&buttons);
    window.set_child(Some(&root));

    crate::widgets::close_on_click(&cancel, &window);
    // A refusal is said while this window stays open (invariant 61).
    announcer.add_root(&window);
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let chosen = drop_down.clone();
    // One write at a time. A flag rather than an insensitive Apply: the
    // keyboard is on Apply when it is pressed, an insensitive button drops
    // that focus, and after a refusal it would be nowhere (invariant 65).
    let busy = Rc::new(Cell::new(false));
    apply.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[weak]
        status,
        move |_| {
            if busy.get() {
                return;
            }
            let Some(seconds) = options.get(chosen.selected() as usize).copied() else {
                return;
            };
            if seconds == current_seconds {
                window.close();
                return;
            }
            busy.set(true);
            status.set_label(&t!("secret-setting-timer"));
            let session = Arc::clone(&session);
            let announcer = announcer.clone();
            let busy = Rc::clone(&busy);
            glib::spawn_future_local(async move {
                // Every write reports its outcome: a silent failure would
                // leave the drop-down claiming a timer the server never set.
                match session.set_message_auto_delete_time(chat_id, seconds).await {
                    Ok(()) => {
                        // Closed before it is said, so it is heard from the
                        // window the user is back in, not this one.
                        window.close();
                        announcer.announce(
                            Class::Info,
                            &t!(
                                "secret-timer-set",
                                duration = tg_summary::self_destruct_timer_label(seconds)
                            ),
                        );
                    }
                    Err(error) => {
                        let message = t!("secret-timer-failed", error = error.to_string());
                        status.set_label(&message);
                        announcer.announce(Class::Urgent, &message);
                        busy.set(false);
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
