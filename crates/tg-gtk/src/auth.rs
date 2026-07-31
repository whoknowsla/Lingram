//! Authentication screens: a `gtk::Stack` that is a pure function of the
//! TDLib authorization state (`subsystem-authentication.md`). Screens submit
//! input and never predict transitions — the next
//! `updateAuthorizationState` drives navigation. Each step has exactly one
//! primary input; TDLib errors are shown inline and announced assertively
//! without moving focus.

use std::sync::Arc;

use glib::clone;
use gtk::prelude::*;
use tg_core::types::AuthState;
use tg_core::{describe_auth_error, Session};
use zeroize::Zeroizing;

use crate::announcer::{Announcer, Class};

pub struct AuthView {
    pub root: gtk::Stack,
}

struct Page {
    root: gtk::Box,
    heading: gtk::Label,
    error: gtk::Label,
}

fn page(title: &str, entry: &impl IsA<gtk::Widget>, submit_label: &str) -> (Page, gtk::Button) {
    let root = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(12)
        .margin_top(48)
        .margin_bottom(48)
        .margin_start(48)
        .margin_end(48)
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Center)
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

pub fn build(session: &Arc<Session>, announcer: &Announcer) -> AuthView {
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let stack = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .build();

    // -- Phone ------------------------------------------------------------
    let phone_entry = gtk::Entry::builder()
        .input_purpose(gtk::InputPurpose::Phone)
        .placeholder_text("+1 555 123 4567")
        .activates_default(false)
        .width_chars(24)
        .build();
    phone_entry.update_property(&[gtk::accessible::Property::Label("Phone number")]);
    let (phone_page, phone_button) = page("Enter your phone number", &phone_entry, "Next");

    // -- Code -------------------------------------------------------------
    let code_entry = gtk::Entry::builder()
        .input_purpose(gtk::InputPurpose::Digits)
        .width_chars(12)
        .build();
    let (code_page, code_button) = page("Enter the code", &code_entry, "Sign in");

    // -- Password ---------------------------------------------------------
    let password_entry = gtk::PasswordEntry::builder().show_peek_icon(true).build();
    password_entry.update_property(&[gtk::accessible::Property::Label("Two-step password")]);
    let (password_page, password_button) = page(
        "Enter your two-step verification password",
        &password_entry,
        "Sign in",
    );

    // -- Registration -----------------------------------------------------
    let reg_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .accessible_role(gtk::AccessibleRole::Group)
        .build();
    reg_box.update_property(&[gtk::accessible::Property::Label("Your name")]);
    let first_entry = gtk::Entry::builder().placeholder_text("First name").build();
    first_entry.update_property(&[gtk::accessible::Property::Label("First name")]);
    let last_entry = gtk::Entry::builder().placeholder_text("Last name").build();
    last_entry.update_property(&[gtk::accessible::Property::Label("Last name")]);
    reg_box.append(&first_entry);
    reg_box.append(&last_entry);
    let (reg_page, reg_button) = page("Create your account", &reg_box, "Register");

    // -- Progress / terminal states ---------------------------------------
    let wait_label = gtk::Label::builder()
        .label("Connecting to Telegram…")
        .css_classes(["title-2"])
        .build();
    wait_label.set_accessible_role(gtk::AccessibleRole::Status);
    let wait_box = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .valign(gtk::Align::Center)
        .halign(gtk::Align::Center)
        .spacing(12)
        .build();
    // The spinner conveys nothing a screen reader can use; the status label
    // beside it carries the message.
    let spinner = gtk::Spinner::builder()
        .spinning(true)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    wait_box.append(&spinner);
    wait_box.append(&wait_label);

    stack.add_named(&wait_box, Some("wait"));
    stack.add_named(&phone_page.root, Some("phone"));
    stack.add_named(&code_page.root, Some("code"));
    stack.add_named(&password_page.root, Some("password"));
    stack.add_named(&reg_page.root, Some("register"));

    // -- Submit wiring ----------------------------------------------------
    // Each submit disables the input, sends, and either re-enables with an
    // inline+announced error (focus preserved) or lets the next auth state
    // switch the page.
    let submit_phone = clone!(
        #[strong]
        session,
        #[strong]
        phone_entry,
        #[strong]
        announcer,
        #[strong(rename_to = phone_error_label)]
        phone_page.error,
        move || {
            let text = phone_entry.text().trim().to_owned();
            if text.is_empty() {
                return;
            }
            let session = session.clone();
            let entry = phone_entry.clone();
            let error_label = phone_error_label.clone();
            let announcer = announcer.clone();
            entry.set_sensitive(false);
            glib::spawn_future_local(async move {
                let result = session.submit_phone(&text).await;
                entry.set_sensitive(true);
                match result {
                    Ok(()) => error_label.set_label(""),
                    Err(e) => {
                        let text = describe_auth_error(&e);
                        error_label.set_label(&text);
                        announcer.announce(Class::Urgent, &text);
                        entry.grab_focus();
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
        move || {
            let text = code_entry.text().trim().to_owned();
            if text.is_empty() {
                return;
            }
            let session = session.clone();
            let entry = code_entry.clone();
            let error_label = code_error.clone();
            let announcer = announcer.clone();
            entry.set_sensitive(false);
            glib::spawn_future_local(async move {
                let result = session.submit_code(&text).await;
                entry.set_sensitive(true);
                match result {
                    Ok(()) => error_label.set_label(""),
                    Err(e) => {
                        let text = describe_auth_error(&e);
                        error_label.set_label(&text);
                        announcer.announce(Class::Urgent, &text);
                        entry.grab_focus();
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

    let submit_password = clone!(
        #[strong]
        session,
        #[strong]
        password_entry,
        #[strong]
        announcer,
        #[strong(rename_to = password_error)]
        password_page.error,
        move || {
            let text = Zeroizing::new(password_entry.text().to_string());
            if text.is_empty() {
                return;
            }
            let session = session.clone();
            let entry = password_entry.clone();
            let error_label = password_error.clone();
            let announcer = announcer.clone();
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
                        let text = describe_auth_error(&e);
                        error_label.set_label(&text);
                        announcer.announce(Class::Urgent, &text);
                        entry.grab_focus();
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
        move || {
            let first = first_entry.text().trim().to_owned();
            let last = last_entry.text().trim().to_owned();
            if first.is_empty() {
                first_entry.grab_focus();
                return;
            }
            let session = session.clone();
            let error_label = reg_error.clone();
            let announcer = announcer.clone();
            glib::spawn_future_local(async move {
                if let Err(e) = session.register(&first, &last).await {
                    let text = describe_auth_error(&e);
                    error_label.set_label(&text);
                    announcer.announce(Class::Urgent, &text);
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

    // -- State routing -----------------------------------------------------
    // The stack renders whatever TDLib says; focus lands on the page's
    // single input so Orca reads its label immediately.
    let mut auth_rx = session.auth_state();
    let stack_for_watch = stack.clone();
    let code_heading = code_page.heading.clone();
    let password_heading = password_page.heading.clone();
    let wait_label_watch = wait_label.clone();
    glib::spawn_future_local(async move {
        loop {
            let state = auth_rx.borrow_and_update().clone();
            match &state {
                AuthState::WaitPhoneNumber => {
                    stack_for_watch.set_visible_child_name("phone");
                    phone_entry.grab_focus();
                }
                AuthState::WaitCode(info) => {
                    let via = info.via;
                    let text = if info.length > 0 {
                        format!("Enter the {}-digit code sent via {via}", info.length)
                    } else {
                        format!("Enter the code sent via {via}")
                    };
                    code_heading.set_label(&text);
                    code_entry.update_property(&[gtk::accessible::Property::Label(&text)]);
                    stack_for_watch.set_visible_child_name("code");
                    code_entry.grab_focus();
                }
                AuthState::WaitPassword { hint, .. } => {
                    if hint.is_empty() {
                        password_heading.set_label("Enter your two-step verification password");
                    } else {
                        password_heading.set_label(&format!("Enter your password (hint: {hint})"));
                    }
                    stack_for_watch.set_visible_child_name("password");
                    password_entry.grab_focus();
                }
                AuthState::WaitRegistration => {
                    stack_for_watch.set_visible_child_name("register");
                    first_entry.grab_focus();
                }
                AuthState::WaitOtherDeviceConfirmation { .. } => {
                    // QR login is post-milestone; phone entry always works.
                    stack_for_watch.set_visible_child_name("phone");
                }
                AuthState::WaitEmailAddress | AuthState::WaitEmailCode => {
                    wait_label_watch.set_label(
                        "Email sign-in is not supported yet; use another device to finish",
                    );
                    stack_for_watch.set_visible_child_name("wait");
                }
                AuthState::Unknown(name) => {
                    wait_label_watch.set_label(&format!("Unsupported authorization step: {name}"));
                    stack_for_watch.set_visible_child_name("wait");
                }
                AuthState::WaitTdlibParameters
                | AuthState::LoggingOut
                | AuthState::Closing
                | AuthState::Closed => {
                    wait_label_watch.set_label("Connecting to Telegram…");
                    stack_for_watch.set_visible_child_name("wait");
                }
                AuthState::Ready => {
                    // The app window swaps to the main view; nothing to do.
                }
            }
            if auth_rx.changed().await.is_err() {
                break;
            }
        }
    });

    AuthView { root: stack }
}
