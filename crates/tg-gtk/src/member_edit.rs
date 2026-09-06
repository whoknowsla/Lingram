//! The two per-member editors: administrator rights, and restrictions.
//!
//! Both follow the same three rules the rest of this client's editors follow.
//!
//! **The member's status is re-read from the server before the window is
//! built**, never taken from the row on screen. `can_be_edited` and the
//! rights themselves decide what the page may offer, and a page built from a
//! stale row offers controls the server refuses — the same reason the delete
//! dialog re-fetches `can_be_deleted_for_all_users`.
//!
//! **A control that cannot change anything is absent, not disabled** —
//! `moderation::applicable_rights` answers with nothing at all for a basic
//! group, whose administrators hold every right by definition, so that editor
//! is a confirmation rather than a screenful of inert check boxes.
//!
//! **Every write reports its outcome.** A moderation write that failed
//! quietly is the worst kind here: the list would redraw with the status the
//! user chose while the server kept the old one.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use tg_core::moderation::{self, AdminRight, RestrictionDuration};
use tg_core::types::{ChatId, ChatKind, ChatMemberEntry, ChatMemberStatus, ChatPermissions};
use tg_core::Session;
use zeroize::Zeroizing;

use crate::announcer::{Announcer, Class};
use crate::chat_create::wire_escape;

/// The chat facts both editors need and neither can derive from a member.
#[derive(Clone)]
pub struct ChatFacts {
    pub chat_id: ChatId,
    pub kind: ChatKind,
    pub title: String,
    pub is_forum: bool,
    /// The chat's default permissions, which decide what "restricted" means
    /// and which administrator rights are moot.
    pub permissions: ChatPermissions,
    /// This account's own standing, which caps what it may grant.
    pub my_status: ChatMemberStatus,
}

impl ChatFacts {
    fn is_channel(&self) -> bool {
        matches!(self.kind, ChatKind::Supergroup { is_channel: true })
    }
}

const TAG_LIMIT: usize = 16;

/// The administrator editor: promote, change rights, dismiss, hand over.
pub fn present_admin(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    facts: ChatFacts,
    member: ChatMemberEntry,
    on_done: Rc<dyn Fn()>,
) {
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let parent = parent.clone();
    glib::spawn_future_local(async move {
        let status = match session.chat_member(facts.chat_id, member.member_id).await {
            Ok(status) => status,
            Err(error) => {
                announcer.announce(
                    Class::Urgent,
                    &format!("{}'s rights could not be read: {error}", member.name),
                );
                on_done();
                return;
            }
        };
        build_admin_editor(
            &session, &announcer, &parent, facts, member, status, on_done,
        );
    });
}

fn build_admin_editor(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    facts: ChatFacts,
    member: ChatMemberEntry,
    status: ChatMemberStatus,
    on_done: Rc<dyn Fn()>,
) {
    let editable = !matches!(
        status,
        ChatMemberStatus::Administrator {
            can_be_edited: false,
            ..
        }
    );
    let was_administrator = status.is_administrator();
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(if was_administrator {
            "Administrator rights"
        } else {
            "Promote to administrator"
        })
        .default_width(520)
        .default_height(560)
        .build();
    window.update_property(&[gtk::accessible::Property::Modal(true)]);

    let content = column();
    content.append(&heading(&member.name));
    let subtitle = gtk::Label::builder()
        .label(tg_summary::admin_rights_footer(editable))
        .wrap(true)
        .xalign(0.0)
        .build();
    content.append(&subtitle);

    let rights = moderation::applicable_rights(&facts.kind, facts.is_forum);
    // Capped by what this account itself holds: TDLib accepts only a subset
    // of the actor's own privileges and rejects the *whole* promotion
    // otherwise. Making a check box insensitive is not enough — a disabled
    // box that is still ticked is still sent.
    let draft = Rc::new(RefCell::new(moderation::initial_promotion_rights(
        &facts.kind,
        facts.is_forum,
        status,
        facts.my_status.rights(),
    )));
    // What this account itself holds caps what it may hand out; the server
    // enforces it either way, and a check box that cannot be ticked is worth
    // less than one that is not there.
    let mine = facts.my_status.rights();
    let mut checks: HashMap<usize, gtk::CheckButton> = HashMap::new();

    if rights.is_empty() {
        let note = gtk::Label::builder()
            .label(
                "An administrator of a basic group holds every right there is, \
                 so there is nothing to choose here.",
            )
            .wrap(true)
            .xalign(0.0)
            .build();
        content.append(&note);
    }
    for (index, right) in rights.iter().enumerate() {
        let label = tg_summary::admin_right_label(
            *right,
            facts.is_channel(),
            facts.permissions.can_invite_users,
        );
        let check = gtk::CheckButton::with_label(&label);
        check.set_active(right.get(&draft.borrow()));
        // Rights everybody already has by chat permission are not an
        // administrator's to grant, which is Unigram's rule for exactly
        // these three.
        let moot = match right {
            AdminRight::ChangeInfo => facts.permissions.can_change_info,
            AdminRight::PinMessages => facts.permissions.can_pin_messages,
            AdminRight::ManageTags => facts.permissions.can_edit_tag,
            _ => false,
        };
        check.set_sensitive(editable && right.get(&mine) && !moot);
        if !check.is_sensitive() {
            check.update_property(&[gtk::accessible::Property::Description(if moot {
                "Every member of this chat already has this"
            } else if editable {
                "This account does not hold this right, so it cannot grant it"
            } else {
                "This administrator was appointed by someone else"
            })]);
        }
        let right = *right;
        let draft_check = Rc::clone(&draft);
        check.connect_toggled(move |check| {
            right.set(&mut draft_check.borrow_mut(), check.is_active());
        });
        content.append(&check);
        checks.insert(index, check);
    }

    // The custom title. A channel has none — Unigram hides the field there
    // — and neither does a basic group, whose members carry no tag.
    let tag_entry = matches!(facts.kind, ChatKind::Supergroup { is_channel: false }).then(|| {
        let label = gtk::Label::builder()
            .label("Custom title")
            .xalign(0.0)
            .build();
        let entry = gtk::Entry::builder()
            .text(&member.tag)
            .max_length(TAG_LIMIT as i32)
            .sensitive(editable)
            .build();
        entry.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
        entry.update_property(&[gtk::accessible::Property::Description(
            "Shown instead of \"admin\" beside their messages, up to 16 characters",
        )]);
        content.append(&label);
        content.append(&entry);
        entry
    });

    let status_label = gtk::Label::builder()
        .label("")
        .wrap(true)
        .xalign(0.0)
        .build();
    status_label.set_accessible_role(gtk::AccessibleRole::Status);
    content.append(&status_label);

    let buttons = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .halign(gtk::Align::End)
        .build();
    let transfer = gtk::Button::builder()
        .label("Transfer ownership\u{2026}")
        .visible(moderation::can_transfer_ownership(
            &facts.kind,
            facts.is_forum,
            facts.my_status,
            status,
            !member.is_bot && member.user_id != 0,
        ))
        .build();
    let dismiss = gtk::Button::builder()
        .label("Dismiss")
        .css_classes(["destructive-action"])
        .visible(was_administrator && editable)
        .build();
    let cancel = gtk::Button::with_label("Cancel");
    let save = gtk::Button::builder()
        .label(if was_administrator { "Save" } else { "Promote" })
        .css_classes(["suggested-action"])
        .sensitive(editable)
        .build();
    buttons.append(&transfer);
    buttons.append(&dismiss);
    buttons.append(&cancel);
    buttons.append(&save);
    content.append(&buttons);

    let scroller = gtk::ScrolledWindow::builder()
        .child(&content)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    window.set_child(Some(&scroller));

    cancel.connect_clicked({
        let window = window.clone();
        move |_| window.close()
    });

    let apply = {
        let session = Arc::clone(session);
        let announcer = announcer.clone();
        let window = window.clone();
        let status_label = status_label.clone();
        let facts = facts.clone();
        let member = member.clone();
        let tag_entry = tag_entry.clone();
        Rc::new(
            move |new_status: ChatMemberStatus, also_tag: bool, busy: gtk::Button| {
                busy.set_sensitive(false);
                status_label.set_label("Saving\u{2026}");
                let session = Arc::clone(&session);
                let announcer = announcer.clone();
                let window = window.clone();
                let status_label = status_label.clone();
                let facts = facts.clone();
                let member = member.clone();
                let tag = also_tag
                    .then(|| tag_entry.as_ref().map(|entry| entry.text().to_string()))
                    .flatten();
                glib::spawn_future_local(async move {
                    let result = session
                        .set_chat_member_status(facts.chat_id, member.member_id, new_status)
                        .await;
                    if let Err(error) = result {
                        let message = format!("{}'s rights were not changed: {error}", member.name);
                        status_label.set_label(&message);
                        announcer.announce(Class::Urgent, &message);
                        busy.set_sensitive(true);
                        return;
                    }
                    // The tag is a second request, so it is reported
                    // separately: the rights really did change even if this
                    // one fails, and saying otherwise would be a lie about
                    // what the server now holds.
                    if let Some(tag) = tag {
                        if tag != member.tag && member.user_id != 0 {
                            if let Err(error) = session
                                .set_chat_member_tag(facts.chat_id, member.user_id, &tag)
                                .await
                            {
                                announcer.announce(
                                    Class::Urgent,
                                    &format!(
                                        "{}'s rights were changed, but the custom title was not: {error}",
                                        member.name
                                    ),
                                );
                                window.close();
                                return;
                            }
                        }
                    }
                    announcer.announce(
                        Class::Info,
                        &tg_summary::member_status_announcement(&member.name, &new_status),
                    );
                    window.close();
                });
            },
        )
    };

    save.connect_clicked({
        let apply = Rc::clone(&apply);
        let draft = Rc::clone(&draft);
        let facts = facts.clone();
        move |save| {
            let chosen = *draft.borrow();
            let new_status =
                moderation::promotion_status(&facts.kind, facts.is_forum, status, chosen);
            apply(new_status, true, save.clone());
        }
    });
    dismiss.connect_clicked({
        let apply = Rc::clone(&apply);
        move |dismiss| apply(ChatMemberStatus::Member, false, dismiss.clone())
    });
    transfer.connect_clicked({
        let session = Arc::clone(session);
        let announcer = announcer.clone();
        let window = window.clone();
        let facts = facts.clone();
        let member = member.clone();
        move |_| {
            transfer_ownership(&session, &announcer, &window, facts.clone(), member.clone());
        }
    });

    wire_escape(&window);
    window.connect_close_request(move |_| {
        on_done();
        glib::Propagation::Proceed
    });
    window.present();
    // Focus the first thing that can actually be changed, so the first Tab
    // is not spent on a row of inert check boxes.
    let first = checks
        .into_iter()
        .filter(|(_, check)| check.is_sensitive())
        .min_by_key(|(index, _)| *index)
        .map(|(_, check)| check.upcast::<gtk::Widget>())
        .or_else(|| tag_entry.map(|entry| entry.upcast()))
        .unwrap_or_else(|| save.clone().upcast());
    first.grab_focus();
}

/// The ownership hand-over: readiness, then the question, then the password.
///
/// The readiness check runs *first* because two of TDLib's three refusals are
/// "come back later" — asking for a password and then refusing on a timer the
/// user could have been told about is the wrong order.
fn transfer_ownership(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    facts: ChatFacts,
    member: ChatMemberEntry,
) {
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let parent = parent.clone();
    glib::spawn_future_local(async move {
        let readiness = match session.can_transfer_ownership().await {
            Ok(readiness) => readiness,
            Err(error) => {
                announcer.announce(
                    Class::Urgent,
                    &format!("Ownership could not be transferred: {error}"),
                );
                return;
            }
        };
        if readiness != tg_core::session::OwnershipTransferReadiness::Ready {
            let message = tg_summary::ownership_transfer_blocked(readiness);
            let dialog =
                adw::AlertDialog::new(Some("Cannot transfer ownership yet"), Some(&message));
            dialog.add_response("close", "Close");
            dialog.set_default_response(Some("close"));
            dialog.set_close_response("close");
            announcer.announce(Class::Urgent, &message);
            dialog.choose_future(Some(&parent)).await;
            return;
        }

        let dialog = adw::AlertDialog::new(
            Some(&format!("Make {} the owner?", member.name)),
            Some(&tg_summary::ownership_transfer_body(
                &member.name,
                &facts.title,
                facts.is_channel(),
            )),
        );
        dialog.add_response("cancel", "Cancel");
        dialog.add_response("transfer", "Transfer ownership");
        dialog.set_response_appearance("transfer", adw::ResponseAppearance::Destructive);
        // Cancel is the default: Enter must not hand a chat away.
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        if dialog.choose_future(Some(&parent)).await != "transfer" {
            return;
        }
        ask_password(&session, &announcer, &parent, facts, member);
    });
}

fn ask_password(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    facts: ChatFacts,
    member: ChatMemberEntry,
) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Confirm with your password")
        .default_width(420)
        .build();
    window.update_property(&[gtk::accessible::Property::Modal(true)]);
    let content = column();
    content.append(&heading("Confirm with your password"));
    let explain = gtk::Label::builder()
        .label(format!(
            "Enter your two-step verification password to make {} the owner of {}.",
            member.name, facts.title
        ))
        .wrap(true)
        .xalign(0.0)
        .build();
    content.append(&explain);

    let label = gtk::Label::builder().label("Password").xalign(0.0).build();
    let entry = gtk::PasswordEntry::builder().show_peek_icon(true).build();
    entry.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
    content.append(&label);
    content.append(&entry);

    let status = gtk::Label::builder()
        .label("")
        .wrap(true)
        .xalign(0.0)
        .build();
    status.set_accessible_role(gtk::AccessibleRole::Status);
    content.append(&status);

    let buttons = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .halign(gtk::Align::End)
        .build();
    let cancel = gtk::Button::with_label("Cancel");
    let confirm = gtk::Button::builder()
        .label("Transfer ownership")
        .css_classes(["destructive-action"])
        .sensitive(false)
        .build();
    buttons.append(&cancel);
    buttons.append(&confirm);
    content.append(&buttons);
    window.set_child(Some(&content));

    entry.connect_changed({
        let confirm = confirm.clone();
        move |entry| confirm.set_sensitive(!entry.text().is_empty())
    });
    cancel.connect_clicked({
        let window = window.clone();
        move |_| window.close()
    });
    confirm.connect_clicked({
        let session = Arc::clone(session);
        let announcer = announcer.clone();
        let window = window.clone();
        let entry = entry.clone();
        let status = status.clone();
        move |confirm| {
            // Zeroizing, and never logged: this is the account's own
            // password, held only as long as the request takes.
            let password = Zeroizing::new(entry.text().to_string());
            confirm.set_sensitive(false);
            status.set_label("Transferring\u{2026}");
            let session = Arc::clone(&session);
            let announcer = announcer.clone();
            let window = window.clone();
            let status = status.clone();
            let confirm = confirm.clone();
            let name = member.name.clone();
            let chat_id = facts.chat_id;
            let user_id = member.user_id;
            glib::spawn_future_local(async move {
                match session
                    .transfer_chat_ownership(chat_id, user_id, &password)
                    .await
                {
                    Ok(()) => {
                        announcer.announce(Class::Urgent, &format!("{name} is now the owner"));
                        window.close();
                    }
                    Err(error) => {
                        let message = format!("Ownership was not transferred: {error}");
                        status.set_label(&message);
                        announcer.announce(Class::Urgent, &message);
                        confirm.set_sensitive(true);
                    }
                }
            });
        }
    });
    wire_escape(&window);
    window.present();
    entry.grab_focus();
}

/// The restriction editor: which of the chat's own permissions this member
/// keeps, and for how long.
pub fn present_restriction(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    facts: ChatFacts,
    member: ChatMemberEntry,
    on_done: Rc<dyn Fn()>,
) {
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let parent = parent.clone();
    glib::spawn_future_local(async move {
        let status = match session.chat_member(facts.chat_id, member.member_id).await {
            Ok(status) => status,
            Err(error) => {
                announcer.announce(
                    Class::Urgent,
                    &format!("{}'s restrictions could not be read: {error}", member.name),
                );
                on_done();
                return;
            }
        };
        build_restriction_editor(
            &session, &announcer, &parent, facts, member, status, on_done,
        );
    });
}

fn build_restriction_editor(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    facts: ChatFacts,
    member: ChatMemberEntry,
    status: ChatMemberStatus,
    on_done: Rc<dyn Fn()>,
) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Restrictions")
        .default_width(520)
        .default_height(600)
        .build();
    window.update_property(&[gtk::accessible::Property::Modal(true)]);

    let content = column();
    content.append(&heading(&member.name));
    content.append(
        &gtk::Label::builder()
            .label(
                "A ticked box is something this member may still do. Unticking one \
                 takes it away from them only, not from the chat.",
            )
            .wrap(true)
            .xalign(0.0)
            .build(),
    );

    let draft = Rc::new(RefCell::new(moderation::initial_restriction(
        facts.permissions,
        status,
    )));
    // Only the permissions the chat itself grants can be taken away: a box
    // for something nobody may do would be inert.
    let flags: Vec<tg_core::chat_admin::PermissionFlag> = tg_core::chat_admin::PERMISSION_FLAGS
        .iter()
        .copied()
        .filter(|flag| flag.get(&facts.permissions))
        .collect();
    for flag in &flags {
        let check = gtk::CheckButton::with_label(tg_summary::permission_label(*flag));
        check.set_active(flag.get(&draft.borrow()));
        let flag = *flag;
        let draft_check = Rc::clone(&draft);
        check.connect_toggled(move |check| {
            flag.set(&mut draft_check.borrow_mut(), check.is_active());
        });
        content.append(&check);
    }

    // An existing expiry is offered as "leave unchanged" and preselected.
    // Without it, reopening the editor on a temporary restriction and
    // pressing Save would silently make it permanent: every other entry is a
    // fresh deadline measured from now.
    let existing_until = moderation::restriction_until(status);
    let durations = RestrictionDuration::options(existing_until);
    let duration_label = gtk::Label::builder().label("Until").xalign(0.0).build();
    let duration_names: Vec<&str> = durations
        .iter()
        .map(|duration| tg_summary::restriction_duration_label(*duration))
        .collect();
    let duration = gtk::DropDown::from_strings(&duration_names);
    duration.set_selected(if existing_until > 0 {
        0
    } else {
        durations.len() as u32 - 1
    });
    duration.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
        duration_label.upcast_ref()
    ])]);
    let duration_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    duration_row.append(&duration_label);
    duration_row.append(&duration);
    content.append(&duration_row);

    let status_label = gtk::Label::builder()
        .label("")
        .wrap(true)
        .xalign(0.0)
        .build();
    status_label.set_accessible_role(gtk::AccessibleRole::Status);
    content.append(&status_label);

    let buttons = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .halign(gtk::Align::End)
        .build();
    let cancel = gtk::Button::with_label("Cancel");
    let save = gtk::Button::builder()
        .label("Save")
        .css_classes(["suggested-action"])
        .build();
    buttons.append(&cancel);
    buttons.append(&save);
    content.append(&buttons);

    let scroller = gtk::ScrolledWindow::builder()
        .child(&content)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    window.set_child(Some(&scroller));

    cancel.connect_clicked({
        let window = window.clone();
        move |_| window.close()
    });
    save.connect_clicked({
        let session = Arc::clone(session);
        let announcer = announcer.clone();
        let window = window.clone();
        let status_label = status_label.clone();
        let draft = Rc::clone(&draft);
        let duration = duration.clone();
        let durations = durations.clone();
        let facts = facts.clone();
        let member = member.clone();
        move |save| {
            let chosen = *draft.borrow();
            let picked = durations
                .get(duration.selected() as usize)
                .copied()
                .unwrap_or(RestrictionDuration::Forever);
            let until = picked.until(now_unix(), existing_until);
            // Membership is read back from their current status, never
            // assumed: writing `true` for a restricted non-member would
            // silently add them to the group.
            let new_status = moderation::restriction_status(
                facts.permissions,
                chosen,
                until,
                moderation::restriction_is_member(status),
            );
            save.set_sensitive(false);
            status_label.set_label("Saving\u{2026}");
            let session = Arc::clone(&session);
            let announcer = announcer.clone();
            let window = window.clone();
            let status_label = status_label.clone();
            let save = save.clone();
            let name = member.name.clone();
            let chat_id = facts.chat_id;
            let member_id = member.member_id;
            glib::spawn_future_local(async move {
                match session
                    .set_chat_member_status(chat_id, member_id, new_status)
                    .await
                {
                    Ok(()) => {
                        announcer.announce(
                            Class::Info,
                            &tg_summary::member_status_announcement(&name, &new_status),
                        );
                        window.close();
                    }
                    Err(error) => {
                        let message = format!("{name} was not restricted: {error}");
                        status_label.set_label(&message);
                        announcer.announce(Class::Urgent, &message);
                        save.set_sensitive(true);
                    }
                }
            });
        }
    });

    wire_escape(&window);
    window.connect_close_request(move |_| {
        on_done();
        glib::Propagation::Proceed
    });
    window.present();
    if flags.is_empty() {
        duration.grab_focus();
    } else if let Some(first) = content.first_child() {
        // The first check box, which is the third child after the heading and
        // the explanation.
        let mut widget = Some(first);
        while let Some(current) = widget {
            if current.is::<gtk::CheckButton>() {
                current.grab_focus();
                break;
            }
            widget = current.next_sibling();
        }
    }
}

/// The confirmation before a removal, and the write behind it.
pub fn confirm_removal(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    facts: ChatFacts,
    member: ChatMemberEntry,
    on_done: Rc<dyn Fn()>,
) {
    let is_channel = facts.is_channel();
    let dialog = adw::AlertDialog::new(
        Some(&tg_summary::member_removal_heading(
            &member.name,
            is_channel,
        )),
        Some(&tg_summary::member_removal_body(&member.name, is_channel)),
    );
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("remove", "Remove");
    dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
    // Cancel is the default: Enter on a dialog the user did not mean to open
    // must not take somebody out of a chat.
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let parent = parent.clone();
    glib::spawn_future_local(async move {
        let answer = dialog.choose_future(Some(&parent)).await;
        if answer != "remove" {
            on_done();
            return;
        }
        let status = ChatMemberStatus::Banned {
            banned_until_date: 0,
        };
        match session
            .set_chat_member_status(facts.chat_id, member.member_id, status)
            .await
        {
            Ok(()) => announcer.announce(
                Class::Info,
                &tg_summary::member_status_announcement(&member.name, &status),
            ),
            Err(error) => announcer.announce(
                Class::Urgent,
                &format!("{} was not removed: {error}", member.name),
            ),
        }
        on_done();
    });
}

/// Putting somebody back after a removal or a restriction. No confirmation:
/// it takes nothing away, and the Removed list it is invoked from says what
/// the row is.
pub fn reinstate(
    session: &Arc<Session>,
    announcer: &Announcer,
    facts: ChatFacts,
    member: ChatMemberEntry,
    on_done: Rc<dyn Fn()>,
) {
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    glib::spawn_future_local(async move {
        // `Left`, not `Member`: TDLib will not simply add somebody back to a
        // chat they are not in, and lifting the ban is what the Removed list
        // is for. Adding them is a separate, explicit act.
        let status = ChatMemberStatus::Left;
        match session
            .set_chat_member_status(facts.chat_id, member.member_id, status)
            .await
        {
            Ok(()) => announcer.announce(Class::Info, &format!("{} may join again", member.name)),
            Err(error) => announcer.announce(
                Class::Urgent,
                &format!("{} was not added back: {error}", member.name),
            ),
        }
        on_done();
    });
}

fn column() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .margin_top(18)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build()
}

fn heading(text: &str) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .wrap(true)
        .xalign(0.0)
        .css_classes(["title-3"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build()
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
