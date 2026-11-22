//! The two contact forms: a new contact by phone number, and the edit form
//! that adds someone already on Telegram or renames a contact.
//!
//! Both are windows of labelled fields whose save button stays disabled
//! until the form is valid, with a `Status` line naming the first problem —
//! the same contract the group and poll forms keep, so TDLib never refuses
//! a form only after the window has gone.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use tg_core::contacts::{self, ContactProblem};
use tg_core::session::ImportOutcome;
use tg_core::types::{User, UserId};
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::chat_create::labelled;
use crate::focus;
use crate::widgets::{button_row, close_on_click, dialog_content, status_label};

/// The parts every contact form has.
struct Form {
    window: gtk::Window,
    content: gtk::Box,
    status: gtk::Label,
    first_name: gtk::Entry,
    last_name: gtk::Entry,
    save: gtk::Button,
    cancel: gtk::Button,
}

fn form(parent: &gtk::Window, announcer: &Announcer, title: &str, save_label: &str) -> Form {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(title)
        .default_width(440)
        .build();
    // A refusal is said while the form is still open, from the form.
    announcer.add_root(&window);

    let content = dialog_content(10);
    let heading = gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .wrap(true)
        .css_classes(["title-3"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    content.append(&heading);
    let status = status_label("");
    content.append(&status);

    let first_name = gtk::Entry::new();
    content.append(&labelled(&t!("contacts-first-name"), &first_name, ""));
    let last_name = gtk::Entry::new();
    content.append(&labelled(
        &t!("contacts-last-name"),
        &last_name,
        &t!("contacts-last-name-description"),
    ));

    let cancel = gtk::Button::with_label(&t!("common-cancel"));
    let save = gtk::Button::with_label(save_label);
    save.add_css_class("suggested-action");
    save.set_sensitive(false);
    close_on_click(&cancel, &window);
    focus::wire_escape(&window);

    Form {
        window,
        content,
        status,
        first_name,
        last_name,
        save,
        cancel,
    }
}

impl Form {
    /// Puts the buttons last, shows the window, and starts in the first
    /// name. The form lives as long as its window: every handler holds it
    /// weakly, so this is the one strong hold, dropped when the window goes.
    fn present(self: &Rc<Self>) {
        // On `unrealize`, which every close passes: in GTK 4 `destroy` comes
        // only with the window's last reference, and this hold is one.
        let keep = RefCell::new(Some(Rc::clone(self)));
        self.window.connect_unrealize(move |_| {
            keep.borrow_mut().take();
        });
        let buttons = button_row();
        buttons.append(&self.cancel);
        buttons.append(&self.save);
        self.content.append(&buttons);
        self.window.set_child(Some(&self.content));
        // Enter in any field saves, once the form is valid.
        self.window.set_default_widget(Some(&self.save));
        for entry in [&self.first_name, &self.last_name] {
            entry.set_activates_default(true);
        }
        self.window.present();
        self.first_name.grab_focus();
    }

    /// After a refused save: the refusal stays on the status line, and Save
    /// comes back only if what the form holds now could be saved. An edit
    /// made while the request was out was not validated then.
    fn after_refusal(&self, problem: Option<ContactProblem>, said: &str) {
        match problem {
            Some(problem) => self.show_problem(Some(problem)),
            None => {
                self.status.set_label(said);
                self.save.set_sensitive(true);
            }
        }
    }

    /// Draws the form's answer to "can this be saved": the button and the
    /// line that says why not.
    fn show_problem(&self, problem: Option<ContactProblem>) {
        self.save.set_sensitive(problem.is_none());
        self.status.set_label(&match problem {
            Some(problem) => tg_summary::contact_problem_text(problem),
            None => t!("contacts-ready"),
        });
    }
}

/// What stops the new contact form from saving, as it reads now.
fn problem_now(form: &Form, phone: &gtk::Entry) -> Option<ContactProblem> {
    contacts::new_contact_problem(
        &form.first_name.text(),
        &form.last_name.text(),
        &phone.text(),
    )
}

/// Opens the new contact form. `on_added` receives the person once TDLib
/// has said who the number belongs to.
pub fn present_new(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    on_added: impl Fn(UserId) + 'static,
) {
    let form = Rc::new(form(
        parent,
        announcer,
        &t!("contacts-new-title"),
        &t!("contacts-create"),
    ));
    let phone = gtk::Entry::builder()
        .input_purpose(gtk::InputPurpose::Phone)
        .build();
    form.content.append(&labelled(
        &t!("contacts-phone"),
        &phone,
        &t!("contacts-phone-description"),
    ));
    phone.set_activates_default(true);

    // Set from the click on Add until TDLib answers: an edit meanwhile must
    // not turn Add back on, or a second click would import twice.
    let saving = Rc::new(Cell::new(false));
    let revalidate = {
        let form = Rc::downgrade(&form);
        let phone = phone.downgrade();
        let saving = Rc::clone(&saving);
        move || {
            let (Some(form), Some(phone)) = (form.upgrade(), phone.upgrade()) else {
                return;
            };
            if saving.get() {
                return;
            }
            form.show_problem(contacts::new_contact_problem(
                &form.first_name.text(),
                &form.last_name.text(),
                &phone.text(),
            ));
        }
    };
    for entry in [&form.first_name, &form.last_name, &phone] {
        let revalidate = revalidate.clone();
        entry.connect_changed(move |_| revalidate());
    }
    revalidate();

    // The number starts with the calling code of where TDLib places this
    // connection, unless the user has typed into it already.
    {
        let session = Arc::clone(session);
        let phone = phone.downgrade();
        glib::spawn_future_local(async move {
            let code = match session.local_calling_code().await {
                Ok(code) => code,
                Err(error) => {
                    tracing::debug!(%error, "calling code unknown; the number starts empty");
                    return;
                }
            };
            if let Some(phone) = phone.upgrade().filter(|phone| phone.text().is_empty()) {
                phone.set_text(&contacts::phone_prefill(&code));
                phone.set_position(-1);
            }
        });
    }

    let on_added = Rc::new(on_added);
    form.save.connect_clicked({
        let session = Arc::clone(session);
        let announcer = announcer.clone();
        let form = Rc::downgrade(&form);
        let phone = phone.downgrade();
        let saving = Rc::clone(&saving);
        move |_| {
            let (Some(form), Some(phone)) = (form.upgrade(), phone.upgrade()) else {
                return;
            };
            let first = form.first_name.text().trim().to_owned();
            let last = form.last_name.text().trim().to_owned();
            let number = phone.text().to_string();
            if contacts::new_contact_problem(&first, &last, &number).is_some()
                || saving.replace(true)
            {
                return;
            }
            let Some(digits) = contacts::phone_digits(&number) else {
                saving.set(false);
                return;
            };
            // Add stays sensitive while the request is out: `saving` already
            // refuses a second import, and an insensitive button would drop
            // the focus on it, leaving the keyboard nowhere when the form
            // stays open for a correction (invariant 65).
            form.status.set_label(&t!("contacts-saving"));
            let session = Arc::clone(&session);
            let announcer = announcer.clone();
            let on_added = Rc::clone(&on_added);
            let saving = Rc::clone(&saving);
            let form = Rc::clone(&form);
            glib::spawn_future_local(async move {
                let result = session.import_contact(&digits, &first, &last).await;
                saving.set(false);
                let name = if last.is_empty() {
                    first.clone()
                } else {
                    format!("{first} {last}")
                };
                match result {
                    Ok(ImportOutcome::Added(user_id)) => {
                        form.window.close();
                        announcer.announce(Class::Info, &t!("contacts-added", name = name));
                        on_added(user_id);
                    }
                    // Not a failure TDLib reports: the number is kept, and
                    // nobody is added. Said on the form, which stays open so
                    // a mistyped number can be corrected.
                    Ok(ImportOutcome::NotOnTelegram) => {
                        let said = t!("contacts-not-on-telegram", name = name);
                        form.after_refusal(problem_now(&form, &phone), &said);
                        announcer.announce(Class::Urgent, &said);
                    }
                    Err(error) => {
                        tracing::warn!(%error, "importing a contact failed");
                        let said = t!("contacts-save-failed", error = error.to_string());
                        form.after_refusal(problem_now(&form, &phone), &said);
                        announcer.announce(Class::Urgent, &said);
                    }
                }
            });
        }
    });
    form.present();
}

/// Opens the edit form for `user`: "Edit contact" for a contact, the same
/// form under "New contact" for someone who is not one yet. What the form
/// needs from the person's full information is read first, so it never
/// offers to share the number with someone who can already see it, or
/// shows a note that is not theirs.
pub fn present_edit(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    user: User,
    on_saved: impl Fn() + 'static,
) {
    // One form prepared at a time. Nothing is on screen while the details
    // load, so every press of the button meanwhile would start another read
    // and later stack another form, each saving over the others. Once a form
    // is up it is modal, and its parent takes no more presses.
    thread_local! {
        static PREPARING: Cell<bool> = const { Cell::new(false) };
    }
    if PREPARING.with(|preparing| preparing.replace(true)) {
        return;
    }
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let parent = parent.clone();
    glib::spawn_future_local(async move {
        let details = session.contact_details(user.id).await;
        PREPARING.with(|preparing| preparing.set(false));
        // The window it was asked from closed while the details loaded: no
        // form is opened over nothing, and nothing was written.
        if !parent.is_visible() {
            return;
        }
        let details = match details {
            Ok(details) => details,
            Err(error) => {
                tracing::warn!(%error, "contact details unreadable; the form stays closed");
                announcer.announce(
                    Class::Urgent,
                    &t!("contacts-details-failed", error = error.to_string()),
                );
                return;
            }
        };
        build_edit(&session, &announcer, &parent, user, details, on_saved);
    });
}

fn build_edit(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    user: User,
    details: tg_core::session::ContactDetails,
    on_saved: impl Fn() + 'static,
) {
    let adding = !user.is_contact;
    let (title, save_label) = if adding {
        (t!("contacts-new-title"), t!("contacts-create"))
    } else {
        (t!("contacts-edit-title"), t!("contacts-save"))
    };
    let form = Rc::new(form(parent, announcer, &title, &save_label));
    form.first_name.set_text(&user.first_name);
    form.last_name.set_text(&user.last_name);

    let note = gtk::Entry::new();
    note.set_text(&details.note);
    form.content.append(&labelled(
        &t!("contacts-note"),
        &note,
        &t!("contacts-note-description"),
    ));
    note.set_activates_default(true);

    let first = if user.first_name.trim().is_empty() {
        tg_summary::contact_name(&user)
    } else {
        user.first_name.clone()
    };
    // Asked only when TDLib says the person cannot see the number now
    // (`need_phone_number_privacy_exception`).
    let share = details.needs_phone_sharing.then(|| {
        let share =
            gtk::CheckButton::with_label(&t!("contacts-share-phone", name = first.as_str()));
        share.update_property(&[gtk::accessible::Property::Description(&t!(
            "contacts-share-phone-description",
            name = first.as_str()
        ))]);
        form.content.append(&share);
        share
    });

    let saving = Rc::new(Cell::new(false));
    let revalidate = {
        let form = Rc::downgrade(&form);
        let saving = Rc::clone(&saving);
        move || {
            let Some(form) = form.upgrade() else {
                return;
            };
            if !saving.get() {
                form.show_problem(contacts::edit_contact_problem(
                    &form.first_name.text(),
                    &form.last_name.text(),
                ));
            }
        }
    };
    for entry in [&form.first_name, &form.last_name] {
        let revalidate = revalidate.clone();
        entry.connect_changed(move |_| revalidate());
    }
    revalidate();

    let original_note = details.note;
    let on_saved = Rc::new(on_saved);
    form.save.connect_clicked({
        let session = Arc::clone(session);
        let announcer = announcer.clone();
        let form = Rc::downgrade(&form);
        let note = note.downgrade();
        let share = share.as_ref().map(|share| share.downgrade());
        let saving = Rc::clone(&saving);
        move |_| {
            let (Some(form), Some(note)) = (form.upgrade(), note.upgrade()) else {
                return;
            };
            let first = form.first_name.text().trim().to_owned();
            let last = form.last_name.text().trim().to_owned();
            if contacts::edit_contact_problem(&first, &last).is_some() || saving.replace(true) {
                return;
            }
            // The note is written only when it changed: an untouched field
            // leaves the note as the server has it, even one another device
            // changed while this form was open.
            let typed_note = note.text().trim().to_owned();
            let new_note = (typed_note != original_note.trim()).then_some(typed_note);
            let share_phone = share
                .as_ref()
                .and_then(|share| share.upgrade())
                .is_some_and(|share| share.is_active());
            // Sensitive throughout, as in the new contact form: `saving`
            // guards the write, and focus stays on the button pressed.
            form.status.set_label(&t!("contacts-saving"));
            let session = Arc::clone(&session);
            let announcer = announcer.clone();
            let on_saved = Rc::clone(&on_saved);
            let saving = Rc::clone(&saving);
            let form = Rc::clone(&form);
            let user = user.clone();
            glib::spawn_future_local(async move {
                let result = session
                    .save_contact(&user, &first, &last, new_note.as_deref(), share_phone)
                    .await;
                saving.set(false);
                let name = if last.is_empty() {
                    first.clone()
                } else {
                    format!("{first} {last}")
                };
                match result {
                    Ok(()) => {
                        form.window.close();
                        let said = if adding {
                            t!("contacts-added", name = name)
                        } else {
                            t!("contacts-saved", name = name)
                        };
                        announcer.announce(Class::Info, &said);
                        on_saved();
                    }
                    Err(error) => {
                        tracing::warn!(%error, "saving a contact failed");
                        let said = t!("contacts-save-failed", error = error.to_string());
                        form.after_refusal(
                            contacts::edit_contact_problem(
                                &form.first_name.text(),
                                &form.last_name.text(),
                            ),
                            &said,
                        );
                        announcer.announce(Class::Urgent, &said);
                    }
                }
            });
        }
    });
    form.present();
}

/// Asks before removing `user` from the contacts, then removes them and
/// says so. `on_done` is told whether they were removed, once the question
/// and the request are over.
pub fn confirm_delete(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    user: &User,
    on_done: impl Fn(bool) + 'static,
) {
    let name = tg_summary::contact_name(user);
    let dialog = adw::AlertDialog::new(
        Some(&t!("contacts-delete-question", name = name.as_str())),
        Some(&t!("contacts-delete-body")),
    );
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("delete", &t!("contacts-delete-confirm"));
    dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let parent = parent.clone();
    let user_id = user.id;
    glib::spawn_future_local(async move {
        if dialog.choose_future(Some(&parent)).await != "delete" {
            on_done(false);
            return;
        }
        match session.remove_contacts(&[user_id]).await {
            Ok(()) => {
                announcer.announce(Class::Info, &t!("contacts-deleted", name = name));
                on_done(true);
            }
            Err(error) => {
                tracing::warn!(%error, "removing a contact failed");
                announcer.announce(
                    Class::Urgent,
                    &t!("contacts-delete-failed", error = error.to_string()),
                );
                on_done(false);
            }
        }
    });
}
