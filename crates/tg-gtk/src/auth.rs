//! Authentication screens: a `gtk::Stack` that is a pure function of the
//! TDLib authorization state. Screens submit
//! input and never predict transitions — the next
//! `updateAuthorizationState` drives navigation. Each step has exactly one
//! primary input; TDLib errors are shown inline and announced assertively
//! without moving focus.

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::{AlertDialogExt as _, AlertDialogExtManual as _};
use glib::clone;
use gtk::prelude::*;
use qrcode::{Color, QrCode};
use tg_core::types::{AuthState, DatabaseState};
use tg_core::{describe_auth_error, Session, TdError};
use tg_i18n::t;
use zeroize::Zeroizing;

use crate::announcer::{Announcer, Class};

/// The way out of an account that is being added. Without it the sign-in
/// screen is a dead end: it replaces the whole shell, so the navigation menu
/// that would switch back to the other account is not on screen.
pub struct Cancel {
    /// Names the account this returns to (`tg_summary::cancel_new_account_label`).
    pub label: String,
    pub run: Rc<dyn Fn()>,
}

/// Starts this account's sign-in over at the phone number
/// (`AccountManager::restart_sign_in`): the way back from the QR step. A
/// success is followed by the surface being rebuilt around the fresh client,
/// so it carries nothing; a refusal carries the reason that completes
/// `auth-restart-failed`, and the page stays where it was.
pub type RestartSignIn = Rc<dyn Fn() -> Pin<Box<dyn Future<Output = Result<(), String>>>>>;

pub struct AuthView {
    pub root: gtk::Widget,
    /// Puts focus on the visible page's input. The state watcher does that
    /// itself only while this surface is on screen; a background account
    /// must not move focus (it would land in a hidden surface), so the shell
    /// calls this when the account is switched to.
    pub focus: Rc<dyn Fn()>,
}

struct Page {
    root: gtk::Box,
    heading: gtk::Label,
    error: gtk::Label,
}

/// Whether an answer that has just arrived still belongs where it was asked:
/// TDLib still at the password step, and the user still on `page`.
fn still_on(session: &Session, stack: &gtk::Stack, page: &str) -> bool {
    matches!(
        *session.auth_state().borrow(),
        AuthState::WaitPassword { .. }
    ) && stack.visible_child_name().as_deref() == Some(page)
}

/// Whether focus may go back into `page` once an answer has arrived: the
/// user is still looking at it. By then TDLib may have moved the stack to its
/// next step, or the user may have switched to another account, whose surface
/// this is not — and `grab_focus` would move focus there all the same, onto a
/// widget nobody can see.
fn on_screen(stack: &gtk::Stack, page: &str) -> bool {
    stack.is_mapped() && stack.visible_child_name().as_deref() == Some(page)
}

fn page(title: &str, entry: &impl IsA<gtk::Widget>, submit_label: &str) -> (Page, gtk::Button) {
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Center)
        .css_classes(["auth-card"])
        .build();
    let heading = gtk::Label::builder()
        .label(title)
        .css_classes(["title-2"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    let error = gtk::Label::builder()
        .label("")
        .css_classes(["error"])
        .wrap(true)
        .build();
    // Orca tracks status roles even without announcements (ADR-4 fallback).
    error.set_accessible_role(gtk::AccessibleRole::Status);
    let button = gtk::Button::builder()
        .label(submit_label)
        .css_classes(["suggested-action"])
        .build();
    root.append(&heading);
    root.append(entry.upcast_ref::<gtk::Widget>());
    root.append(&error);
    root.append(&button);
    (
        Page {
            root,
            heading,
            error,
        },
        button,
    )
}

/// The recovery-code page's heading, naming the address the code went to
/// when TDLib gives it.
fn recovery_heading_text(pattern: &str) -> String {
    if pattern.is_empty() {
        t!("auth-recovery-code-heading")
    } else {
        t!("auth-recovery-code-heading-pattern", pattern = pattern)
    }
}

/// Reports a sign-in failure: the sentence is shown inline on the page and
/// spoken urgently, because an error that only appears visually is an error
/// this client's user never learns about.
fn report_error(error: &TdError, error_label: &gtk::Label, announcer: &Announcer) {
    let text = describe_auth_error(error);
    error_label.set_label(&text);
    announcer.announce(Class::Urgent, &text);
}

/// Asks before a recovery with no new password, which TDLib takes as turning
/// two-step verification off (`recoverAuthenticationPassword`, "may be empty
/// to remove the password"). The field says so, but an Enter in the hint
/// field is one key away from it; Cancel is the default.
async fn confirm_password_removal(parent: &impl IsA<gtk::Widget>) -> bool {
    let dialog = adw::AlertDialog::new(
        Some(&t!("auth-remove-password-question")),
        Some(&t!("auth-remove-password-body")),
    );
    dialog.add_responses(&[
        ("cancel", t!("common-cancel").as_str()),
        ("remove", t!("auth-remove-password").as_str()),
    ]);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
    dialog.choose_future(Some(parent)).await == "remove"
}

/// `set_aside` starts this account over with an empty database, keeping the
/// old one: the way out when the message database cannot be opened.
/// `restart_sign_in` is the QR page's way back to the phone number.
pub fn build(
    session: &Arc<Session>,
    announcer: &Announcer,
    cancel: Option<Cancel>,
    set_aside: Rc<dyn Fn()>,
    restart_sign_in: RestartSignIn,
) -> AuthView {
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    // Not homogeneous: each page is a card of its own size, and the column
    // around it stays centred under the mark.
    let stack = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .hhomogeneous(false)
        .vhomogeneous(false)
        .interpolate_size(true)
        .build();

    // -- Phone ------------------------------------------------------------
    let phone_entry = gtk::Entry::builder()
        .input_purpose(gtk::InputPurpose::Phone)
        .placeholder_text(t!("auth-phone-placeholder"))
        .activates_default(false)
        .width_chars(24)
        .build();
    phone_entry.update_property(&[gtk::accessible::Property::Label(&t!("auth-phone-label"))]);
    let (phone_page, phone_button) =
        page(&t!("auth-phone-heading"), &phone_entry, &t!("common-next"));
    let qr_choice_button = gtk::Button::with_label(&t!("auth-qr-choice"));
    qr_choice_button.update_property(&[
        gtk::accessible::Property::Label(&t!("auth-qr-choice")),
        gtk::accessible::Property::Description(&t!("auth-qr-choice-description")),
    ]);
    phone_page.root.append(&qr_choice_button);

    // -- QR code ----------------------------------------------------------
    let qr_code = Rc::new(RefCell::new(None::<QrCode>));
    let qr_area = gtk::DrawingArea::builder()
        .content_width(280)
        .content_height(280)
        .accessible_role(gtk::AccessibleRole::Img)
        .build();
    qr_area.update_property(&[
        gtk::accessible::Property::Label(&t!("auth-qr-image")),
        gtk::accessible::Property::Description(&t!("auth-qr-image-description")),
    ]);
    qr_area.set_draw_func({
        let qr_code = Rc::clone(&qr_code);
        move |_, context, width, height| {
            context.set_source_rgb(1.0, 1.0, 1.0);
            let _ = context.paint();
            let qr_code = qr_code.borrow();
            let Some(code) = qr_code.as_ref() else {
                return;
            };
            let quiet_zone = 4_usize;
            let size = code.width() + quiet_zone * 2;
            let scale = f64::from(width.min(height)) / size as f64;
            let left = (f64::from(width) - scale * size as f64) / 2.0;
            let top = (f64::from(height) - scale * size as f64) / 2.0;
            context.set_source_rgb(0.0, 0.0, 0.0);
            for y in 0..code.width() {
                for x in 0..code.width() {
                    if code[(x, y)] == Color::Dark {
                        context.rectangle(
                            left + (x + quiet_zone) as f64 * scale,
                            top + (y + quiet_zone) as f64 * scale,
                            scale.ceil(),
                            scale.ceil(),
                        );
                    }
                }
            }
            let _ = context.fill();
        }
    });
    let qr_link = gtk::Entry::builder()
        .editable(false)
        .width_chars(36)
        .build();
    qr_link.update_property(&[gtk::accessible::Property::Label(&t!("auth-qr-link"))]);
    let qr_group = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .build();
    qr_group.append(&qr_area);
    qr_group.append(&qr_link);
    let (qr_page, qr_copy_button) = page(&t!("auth-qr-heading"), &qr_group, &t!("auth-qr-copy"));
    qr_copy_button.update_property(&[gtk::accessible::Property::Description(&t!(
        "auth-qr-copy-description"
    ))]);
    // The QR step's way back to the phone number. The other steps' "Change
    // phone number" only shows the phone page, because TDLib takes a new
    // number there; it takes none here, so this one starts the sign-in over
    // and the phone page comes from the fresh client. A button like theirs,
    // and like theirs on no key: Escape is Cancel while an account is being
    // added, and leaving the QR code cannot be undone.
    let qr_use_phone_button = gtk::Button::with_label(&t!("auth-qr-use-phone"));
    qr_use_phone_button.update_property(&[gtk::accessible::Property::Description(&t!(
        "auth-qr-use-phone-description"
    ))]);
    qr_page.root.append(&qr_use_phone_button);
    // Set while a restart is under way, so the wait page its log-out passes
    // through says what is happening rather than "Connecting".
    let restarting = Rc::new(Cell::new(false));

    // -- Code -------------------------------------------------------------
    let code_entry = gtk::Entry::builder()
        .input_purpose(gtk::InputPurpose::Digits)
        .width_chars(12)
        .build();
    let (code_page, code_button) = page(&t!("auth-code-heading"), &code_entry, &t!("auth-sign-in"));
    let code_resend_button = gtk::Button::with_label(&t!("auth-code-resend"));
    code_page.root.append(&code_resend_button);

    // -- Email ------------------------------------------------------------
    let email_entry = gtk::Entry::builder()
        .input_purpose(gtk::InputPurpose::Email)
        .placeholder_text(t!("auth-email-placeholder"))
        .width_chars(32)
        .build();
    email_entry.update_property(&[gtk::accessible::Property::Label(&t!("auth-email-label"))]);
    let (email_page, email_button) =
        page(&t!("auth-email-heading"), &email_entry, &t!("common-next"));

    let email_code_entry = gtk::Entry::builder()
        .input_purpose(gtk::InputPurpose::Digits)
        .width_chars(12)
        .build();
    let (email_code_page, email_code_button) = page(
        &t!("auth-email-code-heading"),
        &email_code_entry,
        &t!("auth-sign-in"),
    );
    let email_resend_button = gtk::Button::with_label(&t!("auth-email-code-resend"));
    email_code_page.root.append(&email_resend_button);

    // -- Password ---------------------------------------------------------
    let password_entry = gtk::PasswordEntry::builder().show_peek_icon(true).build();
    password_entry.update_property(&[gtk::accessible::Property::Label(&t!("auth-password-label"))]);
    let (password_page, password_button) = page(
        &t!("auth-password-heading"),
        &password_entry,
        &t!("auth-sign-in"),
    );
    let forgot_password_button = gtk::Button::with_label(&t!("auth-password-forgot"));
    password_page.root.append(&forgot_password_button);

    // -- Password recovery ------------------------------------------------
    let recovery_step = Rc::new(Cell::new(0_u8));
    let recovery_code = Rc::new(RefCell::new(Zeroizing::new(String::new())));
    let recovery_code_entry = gtk::Entry::builder()
        .input_purpose(gtk::InputPurpose::Digits)
        .width_chars(12)
        .build();
    recovery_code_entry.update_property(&[gtk::accessible::Property::Label(&t!(
        "auth-recovery-code-label"
    ))]);
    let (recovery_code_page, recovery_code_button) = page(
        &t!("auth-recovery-code-heading"),
        &recovery_code_entry,
        &t!("common-next"),
    );
    let recovery_code_back = gtk::Button::with_label(&t!("auth-back-to-password"));
    recovery_code_page.root.append(&recovery_code_back);

    let reset_group = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .accessible_role(gtk::AccessibleRole::Group)
        .build();
    reset_group.update_property(&[gtk::accessible::Property::Label(&t!(
        "auth-new-password-group"
    ))]);
    let new_password_entry = gtk::PasswordEntry::builder().show_peek_icon(true).build();
    new_password_entry.update_property(&[gtk::accessible::Property::Label(&t!(
        "auth-new-password-label"
    ))]);
    let new_hint_entry = gtk::Entry::builder()
        .placeholder_text(t!("auth-new-password-hint"))
        .build();
    new_hint_entry.update_property(&[gtk::accessible::Property::Label(&t!(
        "auth-new-password-hint"
    ))]);
    reset_group.append(&new_password_entry);
    reset_group.append(&new_hint_entry);
    let (reset_page, reset_button) = page(
        &t!("auth-new-password-heading"),
        &reset_group,
        &t!("auth-recover-account"),
    );
    let reset_back = gtk::Button::with_label(&t!("auth-back-to-password"));
    reset_page.root.append(&reset_back);

    // -- Registration -----------------------------------------------------
    let reg_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .accessible_role(gtk::AccessibleRole::Group)
        .build();
    reg_box.update_property(&[gtk::accessible::Property::Label(&t!("auth-register-group"))]);
    let first_entry = gtk::Entry::builder()
        .placeholder_text(t!("auth-first-name"))
        .build();
    first_entry.update_property(&[gtk::accessible::Property::Label(&t!("auth-first-name"))]);
    let last_entry = gtk::Entry::builder()
        .placeholder_text(t!("auth-last-name"))
        .build();
    last_entry.update_property(&[gtk::accessible::Property::Label(&t!("auth-last-name"))]);
    reg_box.append(&first_entry);
    reg_box.append(&last_entry);
    let (reg_page, reg_button) = page(&t!("auth-register-heading"), &reg_box, &t!("auth-register"));

    // -- A wrong number -----------------------------------------------------
    // Every step after the phone number can go back to it: TDLib takes a new
    // number from any of them (`AuthState::can_change_phone_number`). Going
    // back only shows the phone page again — TDLib stays at the step it was
    // on until the new number is sent — so it can be undone.
    let editing_number = Rc::new(Cell::new(false));
    // How many states the stack has been routed to, so an answer that comes
    // back late can tell whether a newer step has been shown since it was
    // asked for.
    let routed = Rc::new(Cell::new(0_u64));
    let change_number_buttons: Vec<gtk::Button> = [
        &code_page.root,
        &email_page.root,
        &email_code_page.root,
        &password_page.root,
        &reg_page.root,
    ]
    .into_iter()
    .map(|page_root| {
        let button = gtk::Button::with_label(&t!("auth-change-phone"));
        page_root.append(&button);
        button
    })
    .collect();
    let keep_number_button = gtk::Button::builder()
        .label(t!("auth-keep-phone"))
        .visible(false)
        .build();
    phone_page.root.append(&keep_number_button);

    // -- Progress / terminal states ---------------------------------------
    let wait_label = gtk::Label::builder()
        .label(t!("auth-connecting"))
        .css_classes(["title-2"])
        .build();
    wait_label.set_accessible_role(gtk::AccessibleRole::Status);
    let wait_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Center)
        .spacing(12)
        .css_classes(["auth-card"])
        .build();
    // The spinner conveys nothing a screen reader can use; the status label
    // beside it carries the message.
    let spinner = gtk::Spinner::builder()
        .spinning(true)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    wait_box.append(&spinner);
    wait_box.append(&wait_label);

    // -- A database that will not open -----------------------------------
    // TDLib waits at `authorizationStateWaitTdlibParameters` until the
    // database opens, so this page stands in for "Connecting to Telegram…"
    // whenever it cannot. The reason rides on Try again as its description:
    // focus lands there, so the reason is what is read.
    let database_label = gtk::Label::builder()
        .wrap(true)
        .max_width_chars(60)
        .justify(gtk::Justification::Center)
        .build();
    let retry_button = gtk::Button::builder()
        .label(t!("common-try-again"))
        .css_classes(["suggested-action"])
        .halign(gtk::Align::Center)
        .build();
    let set_aside_button = gtk::Button::builder()
        .label(t!("auth-set-aside"))
        .halign(gtk::Align::Center)
        .build();
    set_aside_button.update_property(&[gtk::accessible::Property::Description(
        &tg_summary::database_set_aside_description(),
    )]);
    let database_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Center)
        .spacing(12)
        .css_classes(["auth-card"])
        .build();
    database_box.append(&database_label);
    database_box.append(&retry_button);
    database_box.append(&set_aside_button);
    retry_button.connect_clicked({
        let session = Arc::clone(&session);
        move |_| session.retry_database_open()
    });
    set_aside_button.connect_clicked(move |_| set_aside());

    stack.add_named(&wait_box, Some("wait"));
    stack.add_named(&database_box, Some("database"));
    stack.add_named(&phone_page.root, Some("phone"));
    stack.add_named(&qr_page.root, Some("qr"));
    stack.add_named(&code_page.root, Some("code"));
    stack.add_named(&email_page.root, Some("email"));
    stack.add_named(&email_code_page.root, Some("email-code"));
    stack.add_named(&password_page.root, Some("password"));
    stack.add_named(&recovery_code_page.root, Some("recovery-code"));
    stack.add_named(&reset_page.root, Some("reset-password"));
    stack.add_named(&reg_page.root, Some("register"));

    // -- Submit wiring ----------------------------------------------------
    // Each submit disables the input, sends, and either re-enables with an
    // inline+announced error (focus preserved) or lets the next auth state
    // switch the page. A disabled input is a request in flight: the page's
    // button stays pressable, and pressing it again must not send the same
    // request twice.
    qr_choice_button.connect_clicked(clone!(
        #[strong]
        session,
        #[strong]
        announcer,
        #[strong(rename_to = error_label)]
        phone_page.error,
        #[strong]
        stack,
        move |button| {
            button.set_sensitive(false);
            let button = button.clone();
            let session = session.clone();
            let announcer = announcer.clone();
            let error_label = error_label.clone();
            let stack = stack.clone();
            glib::spawn_future_local(async move {
                match session.request_qr_authentication(&[]).await {
                    Ok(()) => error_label.set_label(""),
                    Err(error) => {
                        report_error(&error, &error_label, &announcer);
                        button.set_sensitive(true);
                        if on_screen(&stack, "phone") {
                            button.grab_focus();
                        }
                    }
                }
            });
        }
    ));
    qr_copy_button.connect_clicked(clone!(
        #[strong]
        qr_link,
        #[strong]
        announcer,
        move |_| {
            let link = qr_link.text();
            if !link.is_empty() {
                qr_link.clipboard().set_text(&link);
                announcer.announce(Class::Info, &t!("auth-qr-copied"));
            }
        }
    ));
    qr_use_phone_button.connect_clicked(clone!(
        #[strong]
        announcer,
        #[strong(rename_to = error_label)]
        qr_page.error,
        #[strong]
        stack,
        #[strong]
        restarting,
        move |button| {
            if restarting.replace(true) {
                return;
            }
            button.set_sensitive(false);
            let button = button.clone();
            let announcer = announcer.clone();
            let error_label = error_label.clone();
            let stack = stack.clone();
            let restarting = Rc::clone(&restarting);
            let restart = restart_sign_in();
            glib::spawn_future_local(async move {
                match restart.await {
                    // The log-out is under way; the page it passes through
                    // and the fresh client's phone page follow from TDLib.
                    // Said because the wait in between has nothing to focus.
                    Ok(()) => {
                        error_label.set_label("");
                        announcer.announce(Class::Info, &t!("auth-restarting"));
                    }
                    // Nothing was logged out: the page stays usable, and the
                    // reason is shown and said.
                    Err(reason) => {
                        restarting.set(false);
                        let text = t!("auth-restart-failed", reason = reason);
                        error_label.set_label(&text);
                        announcer.announce(Class::Urgent, &text);
                        button.set_sensitive(true);
                        if on_screen(&stack, "qr") {
                            button.grab_focus();
                        }
                    }
                }
            });
        }
    ));

    let submit_phone = clone!(
        #[strong]
        session,
        #[strong]
        phone_entry,
        #[strong]
        announcer,
        #[strong(rename_to = phone_error_label)]
        phone_page.error,
        #[strong]
        editing_number,
        #[strong]
        routed,
        #[strong]
        stack,
        move || {
            if !phone_entry.is_sensitive() {
                return;
            }
            let text = phone_entry.text().trim().to_owned();
            if text.is_empty() {
                return;
            }
            let session = session.clone();
            let entry = phone_entry.clone();
            let error_label = phone_error_label.clone();
            let announcer = announcer.clone();
            let stack = stack.clone();
            // Cleared before the request, because TDLib's next step can
            // arrive before its answer, and has to be shown when it does.
            let was_editing = editing_number.replace(false);
            let editing_number = Rc::clone(&editing_number);
            let routed = Rc::clone(&routed);
            let routed_before = routed.get();
            entry.set_sensitive(false);
            glib::spawn_future_local(async move {
                let result = session.submit_phone(&text).await;
                entry.set_sensitive(true);
                match result {
                    Ok(()) => error_label.set_label(""),
                    Err(e) => {
                        // Still on the phone page, still correcting — unless
                        // a newer state has been shown meanwhile, or Keep
                        // was pressed. Correcting again then would hide
                        // every later step behind a page the user has left,
                        // since the watcher skips routing while it is set.
                        if routed.get() == routed_before {
                            editing_number.set(was_editing);
                        }
                        report_error(&e, &error_label, &announcer);
                        if on_screen(&stack, "phone") {
                            entry.grab_focus();
                        }
                    }
                }
            });
        }
    );
    phone_entry.connect_activate(clone!(
        #[strong]
        submit_phone,
        move |_| submit_phone()
    ));
    phone_button.connect_clicked(clone!(
        #[strong]
        submit_phone,
        move |_| submit_phone()
    ));

    let submit_code = clone!(
        #[strong]
        session,
        #[strong]
        code_entry,
        #[strong]
        announcer,
        #[strong(rename_to = code_error)]
        code_page.error,
        #[strong]
        stack,
        move || {
            if !code_entry.is_sensitive() {
                return;
            }
            let text = Zeroizing::new(code_entry.text().trim().to_owned());
            if text.is_empty() {
                return;
            }
            let session = session.clone();
            let entry = code_entry.clone();
            let error_label = code_error.clone();
            let announcer = announcer.clone();
            let stack = stack.clone();
            entry.set_sensitive(false);
            glib::spawn_future_local(async move {
                let result = session.submit_code(text).await;
                entry.set_sensitive(true);
                match result {
                    Ok(()) => {
                        error_label.set_label("");
                        // Spent: it is not left in the field, where a later
                        // visit to this page — another number — would find it.
                        entry.set_text("");
                    }
                    Err(e) => {
                        report_error(&e, &error_label, &announcer);
                        if on_screen(&stack, "code") {
                            entry.grab_focus();
                        }
                    }
                }
            });
        }
    );
    code_entry.connect_activate(clone!(
        #[strong]
        submit_code,
        move |_| submit_code()
    ));
    code_button.connect_clicked(clone!(
        #[strong]
        submit_code,
        move |_| submit_code()
    ));

    // One resend at a time, shared by the code and email-code pages, which
    // send the same request. A flag rather than an insensitive button: the
    // button has just been pressed, so it has focus, and an insensitive
    // widget drops it and leaves the page with nothing focused.
    let resending = Rc::new(Cell::new(false));
    let resend_code = clone!(
        #[strong]
        session,
        #[strong]
        announcer,
        #[strong(rename_to = error_label)]
        code_page.error,
        #[strong]
        resending,
        move |_: &gtk::Button| {
            if resending.replace(true) {
                return;
            }
            let session = session.clone();
            let announcer = announcer.clone();
            let error_label = error_label.clone();
            let resending = Rc::clone(&resending);
            glib::spawn_future_local(async move {
                let result = session.resend_authentication_code().await;
                resending.set(false);
                match result {
                    Ok(()) => announcer.announce(Class::Info, &t!("auth-code-resent")),
                    Err(error) => {
                        report_error(&error, &error_label, &announcer);
                    }
                }
            });
        }
    );
    code_resend_button.connect_clicked(move |button| resend_code(button));

    let submit_email = clone!(
        #[strong]
        session,
        #[strong]
        email_entry,
        #[strong]
        announcer,
        #[strong(rename_to = error_label)]
        email_page.error,
        #[strong]
        stack,
        move || {
            if !email_entry.is_sensitive() {
                return;
            }
            let text = email_entry.text().trim().to_owned();
            if text.is_empty() {
                return;
            }
            email_entry.set_sensitive(false);
            let entry = email_entry.clone();
            let session = session.clone();
            let announcer = announcer.clone();
            let error_label = error_label.clone();
            let stack = stack.clone();
            glib::spawn_future_local(async move {
                let result = session.submit_email_address(&text).await;
                entry.set_sensitive(true);
                if let Err(error) = result {
                    report_error(&error, &error_label, &announcer);
                    if on_screen(&stack, "email") {
                        entry.grab_focus();
                    }
                } else {
                    error_label.set_label("");
                }
            });
        }
    );
    email_entry.connect_activate(clone!(
        #[strong]
        submit_email,
        move |_| submit_email()
    ));
    email_button.connect_clicked(clone!(
        #[strong]
        submit_email,
        move |_| submit_email()
    ));

    let submit_email_code = clone!(
        #[strong]
        session,
        #[strong]
        email_code_entry,
        #[strong]
        announcer,
        #[strong(rename_to = error_label)]
        email_code_page.error,
        #[strong]
        stack,
        move || {
            if !email_code_entry.is_sensitive() {
                return;
            }
            let text = Zeroizing::new(email_code_entry.text().trim().to_owned());
            if text.is_empty() {
                return;
            }
            email_code_entry.set_sensitive(false);
            let entry = email_code_entry.clone();
            let session = session.clone();
            let announcer = announcer.clone();
            let error_label = error_label.clone();
            let stack = stack.clone();
            glib::spawn_future_local(async move {
                let result = session.submit_email_code(text).await;
                entry.set_sensitive(true);
                if let Err(error) = result {
                    report_error(&error, &error_label, &announcer);
                    if on_screen(&stack, "email-code") {
                        entry.grab_focus();
                    }
                } else {
                    error_label.set_label("");
                    // Spent, like the login code.
                    entry.set_text("");
                }
            });
        }
    );
    email_code_entry.connect_activate(clone!(
        #[strong]
        submit_email_code,
        move |_| submit_email_code()
    ));
    email_code_button.connect_clicked(clone!(
        #[strong]
        submit_email_code,
        move |_| submit_email_code()
    ));
    email_resend_button.connect_clicked(clone!(
        #[strong]
        session,
        #[strong]
        announcer,
        #[strong(rename_to = error_label)]
        email_code_page.error,
        #[strong]
        resending,
        move |_| {
            if resending.replace(true) {
                return;
            }
            let session = session.clone();
            let announcer = announcer.clone();
            let error_label = error_label.clone();
            let resending = Rc::clone(&resending);
            glib::spawn_future_local(async move {
                let result = session.resend_authentication_code().await;
                resending.set(false);
                match result {
                    Ok(()) => announcer.announce(Class::Info, &t!("auth-email-code-resent")),
                    Err(error) => {
                        report_error(&error, &error_label, &announcer);
                    }
                }
            });
        }
    ));

    let submit_password = clone!(
        #[strong]
        session,
        #[strong]
        password_entry,
        #[strong]
        announcer,
        #[strong(rename_to = password_error)]
        password_page.error,
        #[strong]
        stack,
        move || {
            if !password_entry.is_sensitive() {
                return;
            }
            let text = Zeroizing::new(password_entry.text().to_string());
            if text.is_empty() {
                return;
            }
            let session = session.clone();
            let entry = password_entry.clone();
            let error_label = password_error.clone();
            let announcer = announcer.clone();
            let stack = stack.clone();
            entry.set_sensitive(false);
            glib::spawn_future_local(async move {
                let result = session.submit_password(text).await;
                entry.set_sensitive(true);
                match result {
                    Ok(()) => {
                        error_label.set_label("");
                        entry.set_text("");
                    }
                    Err(e) => {
                        report_error(&e, &error_label, &announcer);
                        if on_screen(&stack, "password") {
                            entry.grab_focus();
                        }
                    }
                }
            });
        }
    );
    password_entry.connect_activate(clone!(
        #[strong]
        submit_password,
        move |_| submit_password()
    ));
    password_button.connect_clicked(clone!(
        #[strong]
        submit_password,
        move |_| submit_password()
    ));

    forgot_password_button.connect_clicked(clone!(
        #[strong]
        session,
        #[strong]
        announcer,
        #[strong]
        stack,
        #[strong]
        recovery_step,
        #[strong]
        recovery_code_entry,
        #[strong(rename_to = error_label)]
        password_page.error,
        #[strong(rename_to = heading)]
        recovery_code_page.heading,
        move |button| {
            // A flag, not an insensitive button, for the same reason as the
            // resend buttons: the pressed button keeps its focus.
            if recovery_step.get() == 1 {
                return;
            }
            let button = button.clone();
            let session = session.clone();
            let announcer = announcer.clone();
            let stack = stack.clone();
            let recovery_step = Rc::clone(&recovery_step);
            let entry = recovery_code_entry.clone();
            let error_label = error_label.clone();
            let heading = heading.clone();
            // Set before the request, not after it: TDLib reports the new
            // password state, which carries the address the code went to,
            // before it answers the request (`AuthManager`,
            // `on_request_password_recovery_result`). Routed with the step
            // still 0, that state put focus back on the password field and
            // never set the heading that names the address.
            recovery_step.set(1);
            glib::spawn_future_local(async move {
                let result = session.request_password_recovery().await;
                match result {
                    Ok(()) => {
                        error_label.set_label("");
                        // The answer can come after the user has moved on —
                        // to the phone page to change the number — or TDLib
                        // has; the recovery page is only for the password
                        // step it was asked from. Where the state was routed
                        // first, the recovery page is already showing.
                        if !still_on(&session, &stack, "password") {
                            return;
                        }
                        // The state may not have been routed at all (it
                        // repeats an earlier recovery's), so the heading is
                        // taken from it here too.
                        if let AuthState::WaitPassword {
                            recovery_pattern, ..
                        } = &*session.auth_state().borrow()
                        {
                            heading.set_label(&recovery_heading_text(recovery_pattern));
                        }
                        stack.set_visible_child_name("recovery-code");
                        if stack.is_mapped() {
                            entry.grab_focus();
                        }
                    }
                    Err(error) => {
                        // Nothing was sent, so there is no recovery to show
                        // when the password step is next routed.
                        recovery_step.set(0);
                        report_error(&error, &error_label, &announcer);
                        if on_screen(&stack, "password") {
                            button.grab_focus();
                        }
                    }
                }
            });
        }
    ));

    let submit_recovery_code = clone!(
        #[strong]
        session,
        #[strong]
        announcer,
        #[strong]
        stack,
        #[strong]
        recovery_step,
        #[strong]
        recovery_code,
        #[strong]
        recovery_code_entry,
        #[strong]
        new_password_entry,
        #[strong(rename_to = error_label)]
        recovery_code_page.error,
        move || {
            if !recovery_code_entry.is_sensitive() {
                return;
            }
            let code = Zeroizing::new(recovery_code_entry.text().trim().to_owned());
            if code.is_empty() {
                return;
            }
            recovery_code_entry.set_sensitive(false);
            let retained = Zeroizing::new(code.to_string());
            let entry = recovery_code_entry.clone();
            let session = session.clone();
            let announcer = announcer.clone();
            let stack = stack.clone();
            let recovery_step = Rc::clone(&recovery_step);
            let recovery_code = Rc::clone(&recovery_code);
            let new_password_entry = new_password_entry.clone();
            let error_label = error_label.clone();
            glib::spawn_future_local(async move {
                let result = session.check_password_recovery_code(code).await;
                entry.set_sensitive(true);
                match result {
                    Ok(()) => {
                        error_label.set_label("");
                        entry.set_text("");
                        if !still_on(&session, &stack, "recovery-code") {
                            return;
                        }
                        *recovery_code.borrow_mut() = retained;
                        recovery_step.set(2);
                        stack.set_visible_child_name("reset-password");
                        if stack.is_mapped() {
                            new_password_entry.grab_focus();
                        }
                    }
                    Err(error) => {
                        report_error(&error, &error_label, &announcer);
                        if on_screen(&stack, "recovery-code") {
                            entry.grab_focus();
                        }
                    }
                }
            });
        }
    );
    recovery_code_entry.connect_activate(clone!(
        #[strong]
        submit_recovery_code,
        move |_| submit_recovery_code()
    ));
    recovery_code_button.connect_clicked(clone!(
        #[strong]
        submit_recovery_code,
        move |_| submit_recovery_code()
    ));

    let back_to_password = clone!(
        #[strong]
        stack,
        #[strong]
        recovery_step,
        #[strong]
        recovery_code,
        #[strong]
        recovery_code_entry,
        #[strong]
        password_entry,
        move || {
            recovery_step.set(0);
            recovery_code_entry.set_text("");
            *recovery_code.borrow_mut() = Zeroizing::new(String::new());
            stack.set_visible_child_name("password");
            password_entry.grab_focus();
        }
    );
    recovery_code_back.connect_clicked(clone!(
        #[strong]
        back_to_password,
        move |_| back_to_password()
    ));
    reset_back.connect_clicked(clone!(
        #[strong]
        back_to_password,
        move |_| back_to_password()
    ));

    let submit_reset = clone!(
        #[strong]
        session,
        #[strong]
        announcer,
        #[strong]
        recovery_code,
        #[strong]
        new_password_entry,
        #[strong]
        new_hint_entry,
        #[strong(rename_to = error_label)]
        reset_page.error,
        #[strong]
        stack,
        move || {
            if !new_password_entry.is_sensitive() {
                return;
            }
            let code = Zeroizing::new(recovery_code.borrow().to_string());
            if code.is_empty() {
                return;
            }
            let password = Zeroizing::new(new_password_entry.text().to_string());
            let hint = new_hint_entry.text().trim().to_owned();
            new_password_entry.set_sensitive(false);
            new_hint_entry.set_sensitive(false);
            let session = session.clone();
            let announcer = announcer.clone();
            let password_entry = new_password_entry.clone();
            let hint_entry = new_hint_entry.clone();
            let error_label = error_label.clone();
            let stack = stack.clone();
            glib::spawn_future_local(async move {
                if password.is_empty() && !confirm_password_removal(&password_entry).await {
                    password_entry.set_sensitive(true);
                    hint_entry.set_sensitive(true);
                    if on_screen(&stack, "reset-password") {
                        password_entry.grab_focus();
                    }
                    return;
                }
                let result = session.recover_password(code, password, &hint).await;
                password_entry.set_sensitive(true);
                hint_entry.set_sensitive(true);
                match result {
                    Ok(()) => {
                        error_label.set_label("");
                        password_entry.set_text("");
                        hint_entry.set_text("");
                    }
                    Err(error) => {
                        report_error(&error, &error_label, &announcer);
                        if on_screen(&stack, "reset-password") {
                            password_entry.grab_focus();
                        }
                    }
                }
            });
        }
    );
    reset_button.connect_clicked(clone!(
        #[strong]
        submit_reset,
        move |_| submit_reset()
    ));
    new_hint_entry.connect_activate(clone!(
        #[strong]
        submit_reset,
        move |_| submit_reset()
    ));

    let submit_register = clone!(
        #[strong]
        session,
        #[strong]
        first_entry,
        #[strong]
        last_entry,
        #[strong]
        announcer,
        #[strong(rename_to = reg_error)]
        reg_page.error,
        #[strong]
        stack,
        move || {
            if !first_entry.is_sensitive() {
                return;
            }
            let first = first_entry.text().trim().to_owned();
            let last = last_entry.text().trim().to_owned();
            if first.is_empty() {
                first_entry.grab_focus();
                return;
            }
            first_entry.set_sensitive(false);
            last_entry.set_sensitive(false);
            let session = session.clone();
            let error_label = reg_error.clone();
            let announcer = announcer.clone();
            let first_entry = first_entry.clone();
            let last_entry = last_entry.clone();
            let stack = stack.clone();
            glib::spawn_future_local(async move {
                let result = session.register(&first, &last).await;
                first_entry.set_sensitive(true);
                last_entry.set_sensitive(true);
                if let Err(e) = result {
                    report_error(&e, &error_label, &announcer);
                    if on_screen(&stack, "register") {
                        first_entry.grab_focus();
                    }
                }
            });
        }
    );
    reg_button.connect_clicked(clone!(
        #[strong]
        submit_register,
        move |_| submit_register()
    ));
    last_entry.connect_activate(clone!(
        #[strong]
        submit_register,
        move |_| submit_register()
    ));
    first_entry.connect_activate(clone!(
        #[strong]
        last_entry,
        move |_| {
            last_entry.grab_focus();
        }
    ));

    // Each page's one input, by stack child name. Focus goes there only while
    // the surface is on screen: a background account's sign-in screen must
    // not take focus from the account the user is reading.
    let focus_page: Rc<dyn Fn()> = Rc::new({
        let stack = stack.clone();
        let targets: Vec<(&'static str, gtk::Widget)> = vec![
            ("database", retry_button.clone().upcast()),
            ("phone", phone_entry.clone().upcast()),
            ("qr", qr_copy_button.clone().upcast()),
            ("code", code_entry.clone().upcast()),
            ("email", email_entry.clone().upcast()),
            ("email-code", email_code_entry.clone().upcast()),
            ("password", password_entry.clone().upcast()),
            ("recovery-code", recovery_code_entry.clone().upcast()),
            ("reset-password", new_password_entry.clone().upcast()),
            ("register", first_entry.clone().upcast()),
        ];
        move || {
            if !stack.is_mapped() {
                return;
            }
            let visible = stack.visible_child_name();
            if let Some((_, widget)) = targets
                .iter()
                .find(|(name, _)| visible.as_deref() == Some(*name))
            {
                widget.grab_focus();
            }
        }
    });

    // -- State routing -----------------------------------------------------
    // The stack renders whatever TDLib says; focus lands on the page's
    // single input so Orca reads its label immediately.
    let mut auth_rx = session.auth_state();
    let stack_for_watch = stack.clone();
    let code_heading = code_page.heading.clone();
    let email_code_heading = email_code_page.heading.clone();
    let password_heading = password_page.heading.clone();
    let recovery_heading = recovery_code_page.heading.clone();
    let wait_label_watch = wait_label.clone();
    let database_for_watch = session.database_state();
    let focus_watch = Rc::clone(&focus_page);
    let change_buttons_for_route = change_number_buttons.clone();
    let keep_button_for_route = keep_number_button.clone();
    let phone_entry_for_route = phone_entry.clone();
    let routed_for_route = Rc::clone(&routed);
    let restarting_for_route = Rc::clone(&restarting);
    let route: Rc<dyn Fn(&AuthState)> = Rc::new(move |state| {
        routed_for_route.set(routed_for_route.get().wrapping_add(1));
        keep_button_for_route.set_visible(false);
        // Password recovery belongs to the password step it was started
        // from. Anything else — signed in, or back at the phone number for
        // another account — ends it, or the next password step would open on
        // a recovery code page for a recovery nobody asked for.
        if !matches!(state, AuthState::WaitPassword { .. }) {
            recovery_step.set(0);
            *recovery_code.borrow_mut() = Zeroizing::new(String::new());
        }
        if state.can_change_phone_number() {
            // The number this sign-in is for, so a typo is heard before the
            // code is waited for: TDLib's copy where it gives one, otherwise
            // what was typed.
            let number = match state {
                AuthState::WaitCode(info) if !info.phone_number.is_empty() => {
                    info.phone_number.clone()
                }
                _ => phone_entry_for_route.text().trim().to_owned(),
            };
            let description = tg_summary::change_phone_number_description(&number);
            for button in &change_buttons_for_route {
                button.update_property(&[gtk::accessible::Property::Description(&description)]);
            }
        }
        match state {
            AuthState::WaitPhoneNumber => {
                qr_choice_button.set_sensitive(true);
                stack_for_watch.set_visible_child_name("phone");
                focus_watch();
            }
            AuthState::WaitCode(info) => {
                let via = &info.via;
                let text = if info.length > 0 {
                    t!(
                        "auth-code-heading-length",
                        length = info.length,
                        via = via.as_str()
                    )
                } else {
                    t!("auth-code-heading-via", via = via.as_str())
                };
                code_heading.set_label(&text);
                code_entry.update_property(&[gtk::accessible::Property::Label(&text)]);
                stack_for_watch.set_visible_child_name("code");
                focus_watch();
            }
            AuthState::WaitPassword {
                hint,
                has_recovery_email_address,
                recovery_pattern,
            } => {
                if hint.is_empty() {
                    password_heading.set_label(&t!("auth-password-heading"));
                } else {
                    password_heading
                        .set_label(&t!("auth-password-heading-hint", hint = hint.as_str()));
                }
                forgot_password_button.set_visible(*has_recovery_email_address);
                if recovery_step.get() == 1 {
                    recovery_heading.set_label(&recovery_heading_text(recovery_pattern));
                    stack_for_watch.set_visible_child_name("recovery-code");
                    focus_watch();
                } else if recovery_step.get() == 2 {
                    stack_for_watch.set_visible_child_name("reset-password");
                    focus_watch();
                } else {
                    stack_for_watch.set_visible_child_name("password");
                    focus_watch();
                }
            }
            AuthState::WaitRegistration => {
                stack_for_watch.set_visible_child_name("register");
                focus_watch();
            }
            AuthState::WaitOtherDeviceConfirmation { link } => {
                qr_link.set_text(link);
                match QrCode::new(link.as_bytes()) {
                    Ok(code) => {
                        *qr_code.borrow_mut() = Some(code);
                        qr_page.error.set_label("");
                        qr_area.queue_draw();
                    }
                    Err(_) => {
                        *qr_code.borrow_mut() = None;
                        qr_page.error.set_label(&t!("auth-qr-not-drawn"));
                    }
                }
                let first_show = stack_for_watch.visible_child_name().as_deref() != Some("qr");
                stack_for_watch.set_visible_child_name("qr");
                if first_show {
                    focus_watch();
                }
            }
            AuthState::WaitEmailAddress { .. } => {
                stack_for_watch.set_visible_child_name("email");
                focus_watch();
            }
            AuthState::WaitEmailCode {
                pattern, length, ..
            } => {
                let text = match (*length > 0, pattern.is_empty()) {
                    (true, false) => t!(
                        "auth-email-code-heading-length-pattern",
                        length = *length,
                        pattern = pattern.as_str()
                    ),
                    (true, true) => t!("auth-email-code-heading-length", length = *length),
                    (false, false) => {
                        t!(
                            "auth-email-code-heading-pattern",
                            pattern = pattern.as_str()
                        )
                    }
                    (false, true) => t!("auth-email-code-heading"),
                };
                email_code_heading.set_label(&text);
                email_code_entry.update_property(&[gtk::accessible::Property::Label(&text)]);
                stack_for_watch.set_visible_child_name("email-code");
                focus_watch();
            }
            AuthState::Unknown(name) => {
                wait_label_watch.set_label(&t!("auth-unsupported-step", name = name.as_str()));
                stack_for_watch.set_visible_child_name("wait");
            }
            // A refused database keeps its own page: TDLib stays here
            // until it opens.
            AuthState::WaitTdlibParameters
                if matches!(*database_for_watch.borrow(), DatabaseState::Refused(_)) => {}
            AuthState::WaitTdlibParameters
            | AuthState::LoggingOut
            | AuthState::Closing
            | AuthState::Closed => {
                // A restart's log-out ends this client; the next one gets a
                // surface of its own.
                let text = if restarting_for_route.get() {
                    t!("auth-restarting")
                } else {
                    t!("auth-connecting")
                };
                wait_label_watch.set_label(&text);
                stack_for_watch.set_visible_child_name("wait");
            }
            AuthState::Ready => {}
        }
    });
    {
        let route = Rc::clone(&route);
        let editing_number = Rc::clone(&editing_number);
        glib::spawn_future_local(async move {
            loop {
                let state = auth_rx.borrow_and_update().clone();
                // While the number is being corrected, the step it left
                // stays behind the phone page until a new number is sent.
                if !(editing_number.get() && state.can_change_phone_number()) {
                    editing_number.set(false);
                    route(&state);
                }
                if auth_rx.changed().await.is_err() {
                    break;
                }
            }
        });
    }
    for button in &change_number_buttons {
        let stack = stack.clone();
        let editing_number = Rc::clone(&editing_number);
        let keep_number_button = keep_number_button.clone();
        let phone_error = phone_page.error.clone();
        let focus_page = Rc::clone(&focus_page);
        button.connect_clicked(move |_| {
            editing_number.set(true);
            phone_error.set_label("");
            keep_number_button.set_visible(true);
            stack.set_visible_child_name("phone");
            focus_page();
        });
    }
    keep_number_button.connect_clicked({
        let session = Arc::clone(&session);
        let editing_number = Rc::clone(&editing_number);
        move |_| {
            editing_number.set(false);
            // Copied out first, so the channel's read lock is not held across
            // everything routing does to the widgets.
            let state = session.auth_state().borrow().clone();
            route(&state);
        }
    });

    // -- Database state ----------------------------------------------------
    // A refusal is said once, by whichever is not already saying it: moving
    // focus onto Try again reads its description, and when focus is already
    // there — Try again was pressed and the database was refused again —
    // nothing would, so it is announced. A background account does neither.
    // While a retry runs the page stays put, so focus is never left on a
    // button that has been hidden.
    {
        let mut database = session.database_state();
        let stack = stack.clone();
        let announcer = announcer.clone();
        let focus_page = Rc::clone(&focus_page);
        glib::spawn_future_local(async move {
            loop {
                let state = database.borrow_and_update().clone();
                if let DatabaseState::Refused(refusal) = state {
                    let sentence = tg_summary::database_refusal(&refusal);
                    database_label.set_label(&sentence);
                    retry_button
                        .update_property(&[gtk::accessible::Property::Description(&sentence)]);
                    stack.set_visible_child_name("database");
                    if stack.is_mapped() {
                        if retry_button.has_focus() || set_aside_button.has_focus() {
                            announcer.announce(Class::Urgent, &sentence);
                        } else {
                            focus_page();
                        }
                    }
                }
                if database.changed().await.is_err() {
                    break;
                }
            }
        });
    }

    // -- Way out -----------------------------------------------------------
    // Only an account being *added* has one: the first account has nowhere to
    // go back to, and offering a Cancel that does nothing is worse than no
    // Cancel at all.
    // Lingram's mark and name above the card. Paint only: the container is
    // Presentation, so the whole brand is absent from the tree — the window
    // title already names the app, and each page's heading says what it is.
    let brand = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(6)
        .halign(gtk::Align::Center)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    brand.append(&crate::style::brand_mark(88));
    brand.append(&crate::style::visual_label("Lingram", &["brand-title"]));
    let column = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(24)
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Center)
        .vexpand(true)
        .margin_top(24)
        .margin_bottom(24)
        .margin_start(24)
        .margin_end(24)
        .build();
    column.append(&brand);
    column.append(&stack);

    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .css_classes(["auth"])
        .build();
    root.append(&column);

    let Some(cancel) = cancel else {
        return AuthView {
            root: root.upcast(),
            focus: focus_page,
        };
    };

    let button = gtk::Button::builder()
        .label(&cancel.label)
        .halign(gtk::Align::Center)
        .margin_bottom(24)
        .css_classes(["pill"])
        .build();
    button.update_property(&[
        gtk::accessible::Property::Label(&cancel.label),
        gtk::accessible::Property::Description(&t!("auth-cancel-description")),
    ]);
    button.connect_clicked({
        let run = Rc::clone(&cancel.run);
        move |_| run()
    });
    root.append(&button);
    // Offered only at the steps where the user is signing in. While the
    // client connects ("wait", the database page included) there is no
    // sign-in to abandon, and the way out deletes the slot.
    let offered = |page: Option<glib::GString>| {
        !matches!(page.as_deref(), None | Some("wait") | Some("database"))
    };
    button.set_visible(offered(stack.visible_child_name()));
    stack.connect_visible_child_name_notify({
        let button = button.clone();
        move |stack| button.set_visible(offered(stack.visible_child_name()))
    });

    // Escape is bound on this subtree rather than on the window: it must only
    // mean "abandon this sign-in" while the sign-in screen is what is showing,
    // and the window's Escape ladder belongs to the chat surface.
    let controller = gtk::EventControllerKey::new();
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    controller.connect_key_pressed({
        let run = Rc::clone(&cancel.run);
        let button = button.clone();
        move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape && button.is_visible() {
                run();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    });
    root.add_controller(controller);

    AuthView {
        root: root.upcast(),
        focus: focus_page,
    }
}
