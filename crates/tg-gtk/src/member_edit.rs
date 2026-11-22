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

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use tg_core::actions::MenuEntry;
use tg_core::localtime::now_unix;
use tg_core::moderation::{self, AdminRight, MemberContext, RestrictionDuration};
use tg_core::types::{ChatId, ChatKind, ChatMemberEntry, ChatMemberStatus, ChatPermissions};
use tg_core::Session;
use tg_i18n::t;
use zeroize::Zeroizing;

use crate::announcer::{Announcer, Class};
use crate::focus::wire_escape;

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
        self.kind.is_channel()
    }

    /// What `moderation`'s decisions need about `member`, standing at
    /// `status`: the row's, or one just read from the server.
    pub(crate) fn member_context(
        &self,
        my_id: tg_core::types::UserId,
        member: &ChatMemberEntry,
        status: ChatMemberStatus,
    ) -> MemberContext {
        MemberContext {
            kind: self.kind,
            my_status: self.my_status,
            member_status: status,
            member_user_id: member.user_id,
            invited_by_me: member.inviter_user_id != 0 && member.inviter_user_id == my_id,
            my_id,
        }
    }
}

/// Says that a member's standing changed after their row was drawn, so the
/// action asked for was not carried out, and where they stand `now`.
fn announce_changed_meanwhile(announcer: &Announcer, now: &str) {
    announcer.announce(
        Class::Urgent,
        &t!("member-edit-changed-meanwhile", status = now),
    );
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
                    &t!(
                        "member-edit-rights-read-failed",
                        name = member.name.as_str(),
                        error = error.to_string()
                    ),
                );
                on_done();
                return;
            }
        };
        // The menu never offers this for the owner, so an owner here is one
        // the status read just now found — ownership changed hands since the
        // row was drawn. The owner's rights are not anybody's to edit (only
        // the owner's own anonymity is), and an editor offering Save would
        // only collect a refusal. Saying what changed is the answer; the
        // reload shows it.
        if status.is_creator() && member.user_id != session.store.my_id() {
            announce_changed_meanwhile(
                &announcer,
                &tg_summary::member_status_announcement(&member.name, &status),
            );
            on_done();
            return;
        }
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
            t!("member-edit-admin-title")
        } else {
            t!("member-edit-promote-title")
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
    // box that is still ticked is still sent. An administrator who cannot be
    // edited is shown as they stand instead, since nothing will be sent.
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
    // In the order they are drawn, which is the order focus looks in.
    let mut checks: Vec<gtk::CheckButton> = Vec::with_capacity(rights.len());

    if rights.is_empty() {
        let note = gtk::Label::builder()
            .label(t!("member-edit-basic-group-note"))
            .wrap(true)
            .xalign(0.0)
            .build();
        content.append(&note);
    }
    for right in &rights {
        let label = tg_summary::admin_right_label(
            *right,
            facts.is_channel(),
            facts.permissions.can_invite_users,
        );
        let check = gtk::CheckButton::with_label(&label);
        check.set_active(right.get(&draft.borrow()));
        // Rights everybody already has by chat permission are not an
        // administrator's to grant; the rule covers exactly these three.
        let moot = match right {
            AdminRight::ChangeInfo => facts.permissions.can_change_info,
            AdminRight::PinMessages => facts.permissions.can_pin_messages,
            AdminRight::ManageTags => facts.permissions.can_edit_tag,
            _ => false,
        };
        check.set_sensitive(editable && right.get(&mine) && !moot);
        if !check.is_sensitive() {
            check.update_property(&[gtk::accessible::Property::Description(&if moot {
                t!("member-edit-right-moot")
            } else if editable {
                t!("member-edit-right-not-held")
            } else {
                t!("member-edit-right-locked")
            })]);
        }
        let right = *right;
        let draft_check = Rc::clone(&draft);
        check.connect_toggled(move |check| {
            right.set(&mut draft_check.borrow_mut(), check.is_active());
        });
        content.append(&check);
        checks.push(check);
    }

    // The custom title. A channel has none, and neither does a basic group,
    // whose members carry no tag.
    let tag_entry = matches!(facts.kind, ChatKind::Supergroup { is_channel: false }).then(|| {
        let label = gtk::Label::builder()
            .label(t!("member-edit-custom-title"))
            .xalign(0.0)
            .build();
        let entry = gtk::Entry::builder()
            .text(&member.tag)
            .max_length(TAG_LIMIT as i32)
            .sensitive(editable)
            .build();
        entry.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
        entry.update_property(&[gtk::accessible::Property::Description(&t!(
            "member-edit-custom-title-help",
            max = TAG_LIMIT
        ))]);
        content.append(&label);
        content.append(&entry);
        entry
    });

    let status_label = crate::widgets::status_label("");
    content.append(&status_label);

    let buttons = crate::widgets::button_row();
    let transfer = gtk::Button::builder()
        .label(t!("member-edit-transfer-button"))
        .visible(moderation::can_transfer_ownership(
            &facts.kind,
            facts.is_forum,
            facts.my_status,
            status,
            !member.is_bot && member.user_id != 0,
        ))
        .build();
    let dismiss = gtk::Button::builder()
        .label(t!("member-edit-dismiss"))
        .css_classes(["destructive-action"])
        .visible(was_administrator && editable)
        .build();
    let cancel = gtk::Button::with_label(&t!("common-cancel"));
    let save = gtk::Button::builder()
        .label(if was_administrator {
            t!("common-save")
        } else {
            t!("member-edit-promote")
        })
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

    crate::widgets::close_on_click(&cancel, &window);

    // One write from this editor at a time. Save, Dismiss and Transfer each
    // start one, and two in flight would leave the server holding whichever
    // landed last — and announce both outcomes in either order. Held from
    // the press until the outcome is handled. A flag rather than insensitive
    // buttons, so the keyboard stays on the button that was pressed: an
    // insensitive button cannot hold focus, and "Saving…" in the status line
    // says why a second press does nothing.
    let busy = Rc::new(Cell::new(false));

    let apply = {
        let session = Arc::clone(session);
        let announcer = announcer.clone();
        // Weak, as every capture here is that the window's own buttons keep:
        // a strong one would be a cycle no close could break.
        let window = window.downgrade();
        let status_label = status_label.downgrade();
        let facts = facts.clone();
        let member = member.clone();
        let tag_entry = tag_entry.as_ref().map(|entry| entry.downgrade());
        let busy = Rc::clone(&busy);
        Rc::new(move |new_status: ChatMemberStatus, also_tag: bool| {
            if busy.replace(true) {
                return;
            }
            if let Some(label) = status_label.upgrade() {
                label.set_label(&t!("member-edit-saving"));
            }
            let session = Arc::clone(&session);
            let announcer = announcer.clone();
            let window = window.clone();
            let status_label = status_label.clone();
            let facts = facts.clone();
            let member = member.clone();
            let busy = Rc::clone(&busy);
            let tag = also_tag
                .then(|| {
                    tag_entry
                        .as_ref()
                        .and_then(|entry| entry.upgrade())
                        .map(|entry| entry.text().to_string())
                })
                .flatten();
            glib::spawn_future_local(async move {
                let result = session
                    .set_chat_member_status(facts.chat_id, member.member_id, new_status)
                    .await;
                if let Err(error) = result {
                    let message = t!(
                        "member-edit-rights-failed",
                        name = member.name.as_str(),
                        error = error.to_string()
                    );
                    if let Some(label) = status_label.upgrade() {
                        label.set_label(&message);
                    }
                    announcer.announce(Class::Urgent, &message);
                    busy.set(false);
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
                            // Closed before it is said, so the warning
                            // comes from the window the user is back in.
                            if let Some(window) = window.upgrade() {
                                window.close();
                            }
                            announcer.announce(
                                Class::Urgent,
                                &t!(
                                    "member-edit-title-failed",
                                    name = member.name.as_str(),
                                    error = error.to_string()
                                ),
                            );
                            return;
                        }
                    }
                }
                if let Some(window) = window.upgrade() {
                    window.close();
                }
                announcer.announce(
                    Class::Info,
                    &tg_summary::member_status_announcement(&member.name, &new_status),
                );
            });
        })
    };

    save.connect_clicked({
        let apply = Rc::clone(&apply);
        let draft = Rc::clone(&draft);
        let facts = facts.clone();
        move |_| {
            let chosen = *draft.borrow();
            let new_status = moderation::promotion_status(
                &facts.kind,
                facts.is_forum,
                status,
                chosen,
                facts.my_status.rights(),
            );
            apply(new_status, true);
        }
    });
    dismiss.connect_clicked({
        let apply = Rc::clone(&apply);
        move |_| apply(ChatMemberStatus::Member, false)
    });
    transfer.connect_clicked({
        let session = Arc::clone(session);
        let announcer = announcer.clone();
        let window = window.downgrade();
        let facts = facts.clone();
        let member = member.clone();
        let busy = Rc::clone(&busy);
        move |_| {
            let Some(window) = window.upgrade() else {
                return;
            };
            // The readiness check runs before any dialog appears, so without
            // this each press would start another hand-over.
            if busy.replace(true) {
                return;
            }
            transfer_ownership(
                &session,
                &announcer,
                &window,
                facts.clone(),
                member.clone(),
                Rc::clone(&busy),
            );
        }
    });

    wire_escape(&window);
    window.connect_close_request(move |_| {
        on_done();
        glib::Propagation::Proceed
    });
    // A refused write is said while the editor stays open (invariant 61).
    announcer.add_root(&window);
    window.present();
    // Focus the first thing that can actually be changed, so the first Tab
    // is not spent on a row of inert check boxes.
    let first = checks
        .into_iter()
        .find(|check| check.is_sensitive())
        .map(|check| check.upcast::<gtk::Widget>())
        .or_else(|| tag_entry.map(|entry| entry.upcast()))
        .unwrap_or_else(|| save.clone().upcast());
    first.grab_focus();
}

/// The ownership hand-over: readiness, then the question, then the password.
///
/// The readiness check runs *first* because two of TDLib's three refusals are
/// "come back later" — asking for a password and then refusing on a timer the
/// user could have been told about is the wrong order.
///
/// `parent` is the administrator editor and `busy` its one-write guard,
/// released on every way out but success. Success closes the editor too: it
/// was built from rights this account no longer holds, and its Save and
/// Dismiss would write from them.
fn transfer_ownership(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    facts: ChatFacts,
    member: ChatMemberEntry,
    busy: Rc<Cell<bool>>,
) {
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let parent = parent.clone();
    glib::spawn_future_local(async move {
        let readiness = match session.can_transfer_ownership().await {
            Ok(readiness) => readiness,
            Err(error) => {
                busy.set(false);
                announcer.announce(
                    Class::Urgent,
                    &t!(
                        "member-edit-transfer-check-failed",
                        error = error.to_string()
                    ),
                );
                return;
            }
        };
        if readiness != tg_core::session::OwnershipTransferReadiness::Ready {
            let message = tg_summary::ownership_transfer_blocked(readiness);
            let dialog =
                adw::AlertDialog::new(Some(&t!("member-edit-transfer-not-yet")), Some(&message));
            dialog.add_response("close", &t!("common-close"));
            dialog.set_default_response(Some("close"));
            dialog.set_close_response("close");
            announcer.announce(Class::Urgent, &message);
            dialog.choose_future(Some(&parent)).await;
            busy.set(false);
            return;
        }

        let dialog = adw::AlertDialog::new(
            Some(&t!(
                "member-edit-transfer-heading",
                name = member.name.as_str()
            )),
            Some(&tg_summary::ownership_transfer_body(
                &member.name,
                &facts.title,
                facts.is_channel(),
            )),
        );
        dialog.add_response("cancel", &t!("common-cancel"));
        dialog.add_response("transfer", &t!("member-edit-transfer"));
        dialog.set_response_appearance("transfer", adw::ResponseAppearance::Destructive);
        // Cancel is the default: Enter must not hand a chat away.
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        if dialog.choose_future(Some(&parent)).await != "transfer" {
            busy.set(false);
            return;
        }
        ask_password(&session, &announcer, &parent, facts, member, busy);
    });
}

/// Lends `read` the password entry's text where it lies, in the entry's own
/// buffer, without the `GString` copy `text()` makes — a copy freed
/// unwiped, once per call.
///
/// The slice points into the entry's buffer, so `read` is bound by a
/// contract the signature cannot state: it must not change the entry's text
/// (`set_text`, `delete_text`, …), must not run anything that could — no
/// main-loop iteration, no signal emission that reaches a `changed`
/// handler — and must not keep the bytes past its return, other than by
/// copying them into wiped memory. Every caller here only measures or copies.
fn with_password_bytes<R>(entry: &gtk::PasswordEntry, read: impl FnOnce(&[u8]) -> R) -> R {
    use glib::translate::ToGlibPtr;

    let editable: &gtk::Editable = entry.upcast_ref();
    // SAFETY: `gtk_editable_get_text` returns a NUL-terminated string owned
    // by the entry's buffer, valid until the text next changes. `editable`
    // is borrowed for the whole call, nothing here changes the text, and
    // `read` is required (above) not to either before it returns.
    unsafe {
        let text = gtk::ffi::gtk_editable_get_text(editable.to_glib_none().0);
        if text.is_null() {
            read(&[])
        } else {
            read(std::ffi::CStr::from_ptr(text).to_bytes())
        }
    }
}

/// Empties a password entry, overwriting the password where it lay first.
///
/// `GtkPasswordEntryBuffer` keeps the text in locked memory and wipes it only
/// when the buffer is freed; deleting text merely moves the terminator, and
/// the bytes behind it remain. Writing as many bytes over them first puts
/// `x`s where the password was: the replacement is no longer than the text,
/// so the buffer has room for it and writes it into the same block.
///
/// Best effort, and only for the text as it stands. Bytes an earlier, longer
/// text left behind the current terminator — typed, then deleted — are past
/// what this overwrites, and stay until the buffer is freed and wiped. The
/// `x`s themselves come from an ordinary heap string, which says how long
/// the password was and nothing else.
pub(crate) fn wipe_password(entry: &gtk::PasswordEntry) {
    let length = with_password_bytes(entry, <[u8]>::len);
    if length > 0 {
        entry.set_text(&"x".repeat(length));
    }
    entry.set_text("");
}

/// The password, copied once into a buffer that is wiped when dropped, and
/// the entry wiped behind it: the widget does not go on holding it for as
/// long as the window lives. A retry is typed again.
fn take_password(entry: &gtk::PasswordEntry) -> Zeroizing<String> {
    let password = with_password_bytes(entry, |bytes| {
        Zeroizing::new(String::from_utf8_lossy(bytes).into_owned())
    });
    wipe_password(entry);
    password
}

fn ask_password(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    facts: ChatFacts,
    member: ChatMemberEntry,
    busy: Rc<Cell<bool>>,
) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(t!("member-edit-password-title"))
        .default_width(420)
        .build();
    window.update_property(&[gtk::accessible::Property::Modal(true)]);
    let content = column();
    content.append(&heading(&t!("member-edit-password-title")));
    let explain = gtk::Label::builder()
        .label(t!(
            "member-edit-password-explain",
            name = member.name.as_str(),
            chat = facts.title.as_str()
        ))
        .wrap(true)
        .xalign(0.0)
        .build();
    content.append(&explain);

    let label = gtk::Label::builder()
        .label(t!("member-edit-password"))
        .xalign(0.0)
        .build();
    let entry = gtk::PasswordEntry::builder().show_peek_icon(true).build();
    entry.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
    content.append(&label);
    content.append(&entry);

    let status = crate::widgets::status_label("");
    content.append(&status);

    let buttons = crate::widgets::button_row();
    let cancel = gtk::Button::with_label(&t!("common-cancel"));
    let confirm = gtk::Button::builder()
        .label(t!("member-edit-transfer"))
        .css_classes(["destructive-action"])
        .sensitive(false)
        .build();
    buttons.append(&cancel);
    buttons.append(&confirm);
    content.append(&buttons);
    window.set_child(Some(&content));

    // Every capture between this window's widgets is weak: the entry and
    // the button would otherwise hold each other — and the window — alive,
    // and with them the buffer the password was typed into.
    entry.connect_changed(glib::clone!(
        #[weak]
        confirm,
        move |entry| confirm.set_sensitive(with_password_bytes(entry, |bytes| !bytes.is_empty()))
    ));
    crate::widgets::close_on_click(&cancel, &window);
    // Set once the hand-over has gone through; until then, closing this
    // window ends the flow and frees the editor behind it to write again.
    let transferred = Rc::new(Cell::new(false));
    // Set while `transferChatOwnership` is on its way. Closing this window
    // then — Escape during "Transferring…" — must not free the editor behind
    // it: a Save or Dismiss started there would race the hand-over. The
    // guard is released when the answer comes instead.
    let in_flight = Rc::new(Cell::new(false));
    // Set by closing, so an answer arriving afterwards knows nobody is left
    // in this window to retry from.
    let closed = Rc::new(Cell::new(false));
    confirm.connect_clicked({
        let session = Arc::clone(session);
        let announcer = announcer.clone();
        let window = window.downgrade();
        let parent = parent.downgrade();
        let entry = entry.downgrade();
        let status = status.downgrade();
        let transferred = Rc::clone(&transferred);
        let in_flight = Rc::clone(&in_flight);
        let closed = Rc::clone(&closed);
        let busy = Rc::clone(&busy);
        move |confirm| {
            let (Some(entry), Some(status)) = (entry.upgrade(), status.upgrade()) else {
                return;
            };
            // Zeroizing, and never logged: this is the account's own
            // password, held only as long as the request takes.
            let password = take_password(&entry);
            if password.is_empty() {
                return;
            }
            confirm.set_sensitive(false);
            status.set_label(&t!("member-edit-transferring"));
            in_flight.set(true);
            let session = Arc::clone(&session);
            let announcer = announcer.clone();
            let window = window.clone();
            let parent = parent.clone();
            let transferred = Rc::clone(&transferred);
            let in_flight = Rc::clone(&in_flight);
            let closed = Rc::clone(&closed);
            let busy = Rc::clone(&busy);
            let name = member.name.clone();
            let chat_id = facts.chat_id;
            let user_id = member.user_id;
            glib::spawn_future_local(async move {
                let result = session
                    .transfer_chat_ownership(chat_id, user_id, &password)
                    .await;
                in_flight.set(false);
                match result {
                    Ok(()) => {
                        transferred.set(true);
                        // The editor behind goes as well: it was built from
                        // rights this account no longer holds. Both are
                        // closed before the outcome is said, so it is heard
                        // from the window the user is returned to.
                        for window in [window.upgrade(), parent.upgrade()].into_iter().flatten() {
                            window.close();
                        }
                        announcer.announce(
                            Class::Urgent,
                            &t!("member-edit-now-owner", name = name.as_str()),
                        );
                    }
                    Err(error) => {
                        let message = t!("member-edit-transfer-failed", error = error.to_string());
                        if closed.get() {
                            // Closed while the request was out: the flow
                            // ended there, and the guard it kept for the
                            // request is the editor's again. Said all the
                            // same, from the editor the user is back in.
                            busy.set(false);
                            announcer.announce(Class::Urgent, &message);
                            return;
                        }
                        status.set_label(&message);
                        announcer.announce(Class::Urgent, &message);
                        // The entry was emptied when the password was read,
                        // so Confirm comes back with the next keystroke, and
                        // the keyboard goes where that keystroke belongs.
                        entry.grab_focus();
                    }
                }
            });
        }
    });
    window.connect_close_request({
        let entry = entry.downgrade();
        move |_| {
            if let Some(entry) = entry.upgrade() {
                wipe_password(&entry);
            }
            closed.set(true);
            // A hand-over still on its way keeps the editor's guard; its
            // answer releases it (on failure) or closes the editor (on
            // success).
            if !transferred.get() && !in_flight.get() {
                busy.set(false);
            }
            glib::Propagation::Proceed
        }
    });
    wire_escape(&window);
    // A wrong password is said while this window stays open (invariant 61).
    announcer.add_root(&window);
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
                    &t!(
                        "member-edit-restrictions-read-failed",
                        name = member.name.as_str(),
                        error = error.to_string()
                    ),
                );
                on_done();
                return;
            }
        };
        // The menu asked `can_restrict` about the row, which is history. A
        // member removed since then is `Banned` now, and a restriction is
        // written as `Restricted { is_member: false }` or `Left`, either of
        // which lifts that ban; an administrator appointed since is not this
        // account's to restrict. So the same question is asked again of the
        // status just read.
        let context = facts.member_context(session.store.my_id(), &member, status);
        if !moderation::can_restrict(&context) {
            announce_changed_meanwhile(
                &announcer,
                &tg_summary::member_status_announcement(&member.name, &status),
            );
            on_done();
            return;
        }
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
        .title(t!("member-edit-restrictions-title"))
        .default_width(520)
        .default_height(600)
        .build();
    window.update_property(&[gtk::accessible::Property::Modal(true)]);

    let content = column();
    content.append(&heading(&member.name));
    content.append(
        &gtk::Label::builder()
            .label(t!("member-edit-restrictions-intro"))
            .wrap(true)
            .xalign(0.0)
            .build(),
    );

    let draft = Rc::new(RefCell::new(moderation::initial_restriction(
        facts.permissions,
        status,
    )));
    // Only the permissions the chat itself grants can be taken away: a box
    // for something nobody may do would be inert — as is creating topics
    // outside a forum.
    let flags: Vec<tg_core::chat_admin::PermissionFlag> =
        tg_core::chat_admin::permission_flags(facts.is_forum)
            .into_iter()
            .filter(|flag| flag.get(&facts.permissions))
            .collect();
    for flag in &flags {
        let check = gtk::CheckButton::with_label(&tg_summary::permission_label(*flag));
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
    let durations = RestrictionDuration::options(existing_until, now_unix());
    let duration_label = gtk::Label::builder()
        .label(t!("member-edit-until"))
        .xalign(0.0)
        .build();
    let duration_names: Vec<String> = durations
        .iter()
        .map(|duration| tg_summary::restriction_duration_label(*duration))
        .collect();
    let duration = gtk::DropDown::from_strings(
        &duration_names
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
    );
    duration.set_selected(preselected_duration(&durations) as u32);
    duration.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
        duration_label.upcast_ref()
    ])]);
    let duration_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    duration_row.append(&duration_label);
    duration_row.append(&duration);
    content.append(&duration_row);

    let status_label = crate::widgets::status_label("");
    content.append(&status_label);

    let buttons = crate::widgets::button_row();
    let cancel = gtk::Button::with_label(&t!("common-cancel"));
    let save = gtk::Button::builder()
        .label(t!("common-save"))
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

    crate::widgets::close_on_click(&cancel, &window);
    // One write at a time, held from the press until its outcome. A flag
    // rather than an insensitive Save, as in the administrator editor: an
    // insensitive button drops the focus that is on it, and a refusal would
    // leave the keyboard nowhere in the editor (invariant 65).
    let busy = Rc::new(Cell::new(false));
    save.connect_clicked({
        let session = Arc::clone(session);
        let announcer = announcer.clone();
        // Weak: Save is inside this window, and a strong reference would be
        // a cycle that kept the window after it closed.
        let window = window.downgrade();
        let status_label = status_label.clone();
        let draft = Rc::clone(&draft);
        let duration = duration.clone();
        let durations = durations.clone();
        let facts = facts.clone();
        let member = member.clone();
        move |_| {
            if busy.replace(true) {
                return;
            }
            let chosen = *draft.borrow();
            let picked = picked_duration(&durations, duration.selected());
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
            status_label.set_label(&t!("member-edit-saving"));
            let session = Arc::clone(&session);
            let announcer = announcer.clone();
            let window = window.clone();
            let status_label = status_label.clone();
            let busy = Rc::clone(&busy);
            let name = member.name.clone();
            let chat_id = facts.chat_id;
            let member_id = member.member_id;
            glib::spawn_future_local(async move {
                match session
                    .set_chat_member_status(chat_id, member_id, new_status)
                    .await
                {
                    Ok(()) => {
                        // Closed before it is said, so it is heard from the
                        // window the user is back in, not this one.
                        if let Some(window) = window.upgrade() {
                            window.close();
                        }
                        announcer.announce(
                            Class::Info,
                            &tg_summary::member_status_announcement(&name, &new_status),
                        );
                    }
                    Err(error) => {
                        let message = t!(
                            "member-edit-restrict-failed",
                            name = name.as_str(),
                            error = error.to_string()
                        );
                        status_label.set_label(&message);
                        announcer.announce(Class::Urgent, &message);
                        busy.set(false);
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
    // A refused restriction is said while the editor stays open
    // (invariant 61).
    announcer.add_root(&window);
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

/// Where the duration chooser starts: on "leave unchanged" when the
/// restriction has an expiry worth keeping, otherwise on "forever".
///
/// Found by value, not by place. `RestrictionDuration::options` offers
/// "leave unchanged" only for an expiry still running, so "an expiry exists"
/// is not the same question: a restriction that had just run out started on
/// the first entry — an hour — and Save quietly gave it a new deadline.
fn preselected_duration(durations: &[RestrictionDuration]) -> usize {
    let at = |wanted: RestrictionDuration| durations.iter().position(|d| *d == wanted);
    at(RestrictionDuration::Unchanged)
        .or_else(|| at(RestrictionDuration::Forever))
        .unwrap_or(0)
}

/// The entry the chooser's `selected` position names. A position that names
/// none — `GTK_INVALID_LIST_POSITION`, with nothing selected — falls back to
/// the entry the chooser started on, never to the harshest one: Save must
/// not quietly turn a temporary restriction into a permanent one.
fn picked_duration(durations: &[RestrictionDuration], selected: u32) -> RestrictionDuration {
    usize::try_from(selected)
        .ok()
        .and_then(|index| durations.get(index))
        .or_else(|| durations.get(preselected_duration(durations)))
        .copied()
        // `options` always offers the five fresh deadlines, so this is a
        // list with nothing in it, which no chooser here is built from.
        .unwrap_or(RestrictionDuration::Forever)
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
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("remove", &t!("common-remove"));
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
                &t!(
                    "member-edit-remove-failed",
                    name = member.name.as_str(),
                    error = error.to_string()
                ),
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
        // The row is history, as it is for the editors. Writing `Left` for
        // somebody another administrator has let back in since would remove
        // them from the chat, so the ban is read first and lifted only while
        // it is still in place.
        let current = match session.chat_member(facts.chat_id, member.member_id).await {
            Ok(status) => status,
            Err(error) => {
                announcer.announce(
                    Class::Urgent,
                    &t!(
                        "member-edit-reinstate-failed",
                        name = member.name.as_str(),
                        error = error.to_string()
                    ),
                );
                on_done();
                return;
            }
        };
        let context = facts.member_context(session.store.my_id(), &member, current);
        let still_banned = MenuEntry::actions(&moderation::member_menu(&context))
            .contains(&moderation::MemberAction::Reinstate);
        if !still_banned {
            // Somebody who has already left may join again, which is what
            // was asked for; "removed" would say otherwise.
            let now = if matches!(current, ChatMemberStatus::Left) {
                t!("member-edit-reinstated", name = member.name.as_str())
            } else {
                tg_summary::member_status_announcement(&member.name, &current)
            };
            announce_changed_meanwhile(&announcer, &now);
            on_done();
            return;
        }
        // `Left`, not `Member`: TDLib will not simply add somebody back to a
        // chat they are not in, and lifting the ban is what the Removed list
        // is for. Adding them is a separate, explicit act.
        let status = ChatMemberStatus::Left;
        match session
            .set_chat_member_status(facts.chat_id, member.member_id, status)
            .await
        {
            Ok(()) => announcer.announce(
                Class::Info,
                &t!("member-edit-reinstated", name = member.name.as_str()),
            ),
            Err(error) => announcer.announce(
                Class::Urgent,
                &t!(
                    "member-edit-reinstate-failed",
                    name = member.name.as_str(),
                    error = error.to_string()
                ),
            ),
        }
        on_done();
    });
}

fn column() -> gtk::Box {
    crate::widgets::dialog_content(10)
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

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_800_000_000;

    #[test]
    fn a_running_restriction_starts_on_leave_unchanged() {
        let durations = RestrictionDuration::options(NOW + 3600, NOW);
        assert_eq!(
            durations[preselected_duration(&durations)],
            RestrictionDuration::Unchanged
        );
    }

    #[test]
    fn a_new_restriction_starts_on_forever() {
        let durations = RestrictionDuration::options(0, NOW);
        assert_eq!(
            durations[preselected_duration(&durations)],
            RestrictionDuration::Forever
        );
    }

    /// An expiry that has passed, or is inside TDLib's thirty-second window,
    /// has nothing to keep; it must not start on the first entry, an hour.
    #[test]
    fn a_restriction_that_has_run_out_starts_on_forever() {
        for until in [NOW - 60, NOW + 10] {
            let durations = RestrictionDuration::options(until, NOW);
            assert_eq!(
                durations[preselected_duration(&durations)],
                RestrictionDuration::Forever,
                "until {until}"
            );
        }
    }

    #[test]
    fn no_durations_is_no_panic() {
        assert_eq!(preselected_duration(&[]), 0);
    }

    #[test]
    fn the_selected_duration_is_the_one_saved() {
        let durations = RestrictionDuration::options(NOW + 3600, NOW);
        assert_eq!(picked_duration(&durations, 2), durations[2]);
    }

    /// Nothing selected must not read as "forever": a running restriction
    /// keeps its expiry, as the chooser started on.
    #[test]
    fn no_selection_keeps_the_entry_the_chooser_started_on() {
        let invalid = u32::MAX; // GTK_INVALID_LIST_POSITION
        let running = RestrictionDuration::options(NOW + 3600, NOW);
        assert_eq!(
            picked_duration(&running, invalid),
            RestrictionDuration::Unchanged
        );
        let fresh = RestrictionDuration::options(0, NOW);
        assert_eq!(
            picked_duration(&fresh, invalid),
            RestrictionDuration::Forever
        );
    }
}
