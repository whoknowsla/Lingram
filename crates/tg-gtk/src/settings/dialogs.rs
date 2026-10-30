//! Modal editors the settings categories open: picking people or chats,
//! setting the two-step password, adding a proxy.
//!
//! All three are keyboard-shaped: a list you arrow through, Space to tick,
//! Enter to accept, Escape to abandon.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use glib::clone;
use tg_core::account::ProxyKind;
use tg_core::types::{ChatId, ChatListKey, UserId};
use tg_i18n::t;
use zeroize::Zeroizing;

use super::Ctx;
use crate::focus;

/// Common modal shell: titled, Escape closes, content in a vertical box.
fn shell(ctx: &Rc<Ctx>, title: &str) -> (gtk::Window, gtk::Box) {
    let window = gtk::Window::builder()
        .transient_for(&ctx.window)
        .modal(true)
        .title(title)
        .default_width(460)
        .default_height(520)
        .build();
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    window.set_child(Some(&content));

    crate::focus::wire_escape(&window);
    (window, content)
}

/// A checkable list of names. Returns the ids that were ticked when the user
/// pressed Save; never fires on cancel.
fn pick(
    ctx: &Rc<Ctx>,
    title: &str,
    entries: Vec<(i64, String)>,
    selected: Vec<i64>,
    on_save: impl Fn(Vec<i64>) + 'static,
) {
    let (window, content) = shell(ctx, title);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["card-list"])
        .build();
    list.update_property(&[gtk::accessible::Property::Label(title)]);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .vexpand(true)
        .build();
    content.append(&scroller);

    // The check button is the row's whole content, so it is the one
    // accessible node and Space toggles it natively.
    let checks: Rc<RefCell<Vec<(i64, gtk::CheckButton)>>> = Rc::new(RefCell::new(Vec::new()));
    for (id, name) in entries {
        let check = gtk::CheckButton::builder()
            .label(&name)
            .active(selected.contains(&id))
            .build();
        let row = gtk::ListBoxRow::builder()
            .child(&check)
            .activatable(false)
            .build();
        list.append(&row);
        checks.borrow_mut().push((id, check));
    }
    if checks.borrow().is_empty() {
        content.append(&gtk::Label::new(Some(&t!("settings-pick-nothing"))));
    }

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label(&t!("common-cancel"));
    let save = gtk::Button::with_label(&t!("common-save"));
    save.add_css_class("suggested-action");
    buttons.append(&cancel);
    buttons.append(&save);
    content.append(&buttons);

    crate::widgets::close_on_click(&cancel, &window);
    save.connect_clicked(clone!(
        #[weak]
        window,
        #[strong]
        checks,
        move |_| {
            let chosen: Vec<i64> = checks
                .borrow()
                .iter()
                .filter(|(_, check)| check.is_active())
                .map(|(id, _)| *id)
                .collect();
            window.close();
            on_save(chosen);
        }
    ));

    focus::ignore_horizontal_arrows(&list);
    // A list is one tab stop. Each row's whole content is a focusable
    // `CheckButton`, so without this Tab walks every person or chat in the
    // list instead of leaving it for Cancel and Save — and on a long contact
    // list that is the only way out. Arrows still move within it, Space still
    // ticks a row.
    focus::make_single_tab_stop(
        &list,
        {
            let cancel = cancel.clone();
            move || Some(cancel.clone().upcast())
        },
        {
            let save = save.clone();
            move || Some(save.clone().upcast())
        },
    );
    window.present();
    if !focus::focus_list(&list) {
        save.grab_focus();
    }
}

/// Picks people for a privacy exception list: every contact, plus everyone
/// already on the list who is not one (`account::exception_candidates`).
/// `on_save` receives the list to write — the ticked people, plus anyone on
/// `selected` the picker could not offer — so nobody leaves the list except
/// by being unticked. A failed contact read opens nothing: an editor missing
/// people would write their removal.
pub(super) fn pick_users(
    ctx: &Rc<Ctx>,
    title: &str,
    selected: Vec<UserId>,
    on_save: impl Fn(Vec<UserId>) + 'static,
) {
    let ctx = Rc::clone(ctx);
    let title = title.to_owned();
    glib::spawn_future_local(async move {
        let contacts = match ctx.session.contacts().await {
            Ok(contacts) => contacts,
            Err(error) => {
                tracing::warn!(%error, "contacts read failed; exception editor not opened");
                ctx.announcer.announce(
                    crate::announcer::Class::Urgent,
                    &t!("settings-privacy-contacts-unreadable"),
                );
                return;
            }
        };
        let contact_ids: Vec<UserId> = contacts.iter().map(|user| user.id).collect();
        let offered = tg_core::account::exception_candidates(&contact_ids, &selected);
        let mut entries: Vec<(i64, String)> = Vec::with_capacity(offered.len());
        for &id in &offered {
            let user = match contacts.iter().find(|user| user.id == id) {
                Some(user) => Some(user.clone()),
                None => ctx.session.fetch_user(id).await.ok(),
            };
            let name = user.map(|user| user.full_name()).unwrap_or_default();
            let name = if name.trim().is_empty() {
                t!("settings-user-fallback-name", id = id.to_string())
            } else {
                name
            };
            entries.push((id, name));
        }
        let previous = selected.clone();
        pick(&ctx, &title, entries, selected, move |ticked| {
            on_save(tg_core::account::apply_exception_edit(
                &previous, &offered, &ticked,
            ));
        });
    });
}

/// Picks chats from the top of the main list.
pub(super) fn pick_chats(ctx: &Rc<Ctx>, title: &str, on_save: impl Fn(Vec<ChatId>) + 'static) {
    let ids = ctx
        .session
        .store
        .with_chat_list(ChatListKey::Main, |index| index.range(0, 100));
    let entries: Vec<(i64, String)> = ids
        .into_iter()
        .filter_map(|id| ctx.session.store.chat(id))
        .map(|chat| {
            let title = if chat.title.trim().is_empty() {
                t!("settings-chat-fallback-name", id = chat.id.to_string())
            } else {
                chat.title.clone()
            };
            (chat.id, title)
        })
        .collect();
    pick(ctx, title, entries, Vec::new(), on_save);
}

/// Sets, changes or removes two-step verification. Leaving the new password
/// empty removes it, which is how every Telegram client spells "turn it off".
pub(super) fn two_step(ctx: &Rc<Ctx>, has_password: bool, on_done: impl Fn() + 'static) {
    let (window, content) = shell(ctx, &t!("settings-two-step-title"));
    window.set_default_height(360);

    let explain = gtk::Label::builder()
        .label(if has_password {
            t!("settings-two-step-explain-change")
        } else {
            t!("settings-two-step-explain-new")
        })
        .wrap(true)
        .xalign(0.0)
        .build();
    content.append(&explain);

    let old = gtk::PasswordEntry::builder().show_peek_icon(true).build();
    old.update_property(&[gtk::accessible::Property::Label(&t!(
        "settings-two-step-current"
    ))]);
    let new = gtk::PasswordEntry::builder().show_peek_icon(true).build();
    new.update_property(&[gtk::accessible::Property::Label(&t!(
        "settings-two-step-new"
    ))]);
    let confirm = gtk::PasswordEntry::builder().show_peek_icon(true).build();
    confirm.update_property(&[gtk::accessible::Property::Label(&t!(
        "settings-two-step-repeat"
    ))]);
    let hint = gtk::Entry::new();
    hint.update_property(&[gtk::accessible::Property::Label(&t!(
        "settings-two-step-hint"
    ))]);
    let email = gtk::Entry::new();
    email.update_property(&[gtk::accessible::Property::Label(&t!(
        "settings-two-step-email-optional"
    ))]);

    let grid = gtk::Box::new(gtk::Orientation::Vertical, 6);
    if has_password {
        grid.append(&labelled(&t!("settings-two-step-current"), &old));
    }
    grid.append(&labelled(&t!("settings-two-step-new"), &new));
    grid.append(&labelled(&t!("settings-two-step-repeat"), &confirm));
    grid.append(&labelled(&t!("settings-two-step-hint"), &hint));
    grid.append(&labelled(&t!("settings-two-step-email"), &email));
    content.append(&grid);

    let status = gtk::Label::builder().wrap(true).xalign(0.0).build();
    status.set_accessible_role(gtk::AccessibleRole::Status);
    content.append(&status);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label(&t!("common-cancel"));
    let save = gtk::Button::with_label(&t!("common-save"));
    save.add_css_class("suggested-action");
    buttons.append(&cancel);
    buttons.append(&save);
    content.append(&buttons);

    crate::widgets::close_on_click(&cancel, &window);

    let on_done = Rc::new(on_done);
    save.connect_clicked(clone!(
        #[strong]
        ctx,
        #[weak]
        window,
        #[weak]
        old,
        #[weak]
        new,
        #[weak]
        confirm,
        #[weak]
        hint,
        #[weak]
        email,
        #[weak]
        status,
        #[strong]
        on_done,
        move |_| {
            let new_password = Zeroizing::new(new.text().to_string());
            let repeated = Zeroizing::new(confirm.text().to_string());
            if *new_password != *repeated {
                let mismatch = t!("settings-two-step-mismatch");
                status.set_label(&mismatch);
                ctx.announcer
                    .announce(crate::announcer::Class::Urgent, &mismatch);
                return;
            }
            let old_password = Zeroizing::new(old.text().to_string());
            let hint_text = hint.text().to_string();
            let email_text = email.text().trim().to_owned();
            let removing = new_password.is_empty();
            let ctx = Rc::clone(&ctx);
            let on_done = Rc::clone(&on_done);
            glib::spawn_future_local(async move {
                let result = ctx
                    .session
                    .set_password(
                        old_password,
                        new_password,
                        &hint_text,
                        (!email_text.is_empty()).then_some(email_text.as_str()),
                    )
                    .await;
                match result {
                    Ok(_) => {
                        ctx.announcer.announce(
                            crate::announcer::Class::Info,
                            &if removing {
                                t!("settings-two-step-turned-off")
                            } else {
                                t!("settings-two-step-updated")
                            },
                        );
                        window.close();
                        on_done();
                    }
                    Err(e) => {
                        let message = t!("common-error-detail", error = e.to_string());
                        status.set_label(&message);
                        ctx.announcer
                            .announce(crate::announcer::Class::Urgent, &message);
                    }
                }
            });
        }
    ));

    window.present();
    if has_password {
        old.grab_focus();
    } else {
        new.grab_focus();
    }
}

/// Adds a proxy.
pub(super) fn add_proxy(ctx: &Rc<Ctx>, on_done: impl Fn() + 'static) {
    let (window, content) = shell(ctx, &t!("settings-proxy-title"));
    window.set_default_height(380);

    let server = gtk::Entry::new();
    server.update_property(&[gtk::accessible::Property::Label(&t!(
        "settings-proxy-server"
    ))]);
    let port = gtk::Entry::new();
    port.update_property(&[gtk::accessible::Property::Label(&t!("settings-proxy-port"))]);
    let kinds = gtk::StringList::new(&["SOCKS5", "HTTP", "MTProto"]);
    let kind = gtk::DropDown::builder().model(&kinds).build();
    kind.update_property(&[gtk::accessible::Property::Label(&t!("settings-proxy-type"))]);
    let username = gtk::Entry::new();
    username.update_property(&[gtk::accessible::Property::Label(&t!(
        "settings-proxy-username-optional"
    ))]);
    let password = gtk::PasswordEntry::builder().show_peek_icon(true).build();
    password.update_property(&[gtk::accessible::Property::Label(&t!(
        "settings-proxy-password-optional"
    ))]);
    let secret = gtk::Entry::new();
    secret.update_property(&[gtk::accessible::Property::Label(&t!(
        "settings-proxy-secret"
    ))]);

    content.append(&labelled(&t!("settings-proxy-server"), &server));
    content.append(&labelled(&t!("settings-proxy-port"), &port));
    content.append(&labelled(&t!("settings-proxy-type"), &kind));
    content.append(&labelled(&t!("settings-proxy-username"), &username));
    content.append(&labelled(&t!("settings-proxy-password"), &password));
    content.append(&labelled(&t!("settings-proxy-secret"), &secret));

    let status = gtk::Label::builder().wrap(true).xalign(0.0).build();
    status.set_accessible_role(gtk::AccessibleRole::Status);
    content.append(&status);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label(&t!("common-cancel"));
    let save = gtk::Button::with_label(&t!("settings-proxy-add-and-use"));
    save.add_css_class("suggested-action");
    buttons.append(&cancel);
    buttons.append(&save);
    content.append(&buttons);

    crate::widgets::close_on_click(&cancel, &window);

    let on_done = Rc::new(on_done);
    save.connect_clicked(clone!(
        #[strong]
        ctx,
        #[weak]
        window,
        #[weak]
        server,
        #[weak]
        port,
        #[weak]
        kind,
        #[weak]
        username,
        #[weak]
        password,
        #[weak]
        secret,
        #[weak]
        status,
        #[strong]
        on_done,
        move |_| {
            let host = server.text().trim().to_owned();
            let Ok(port_number) = port.text().trim().parse::<i64>() else {
                status.set_label(&t!("settings-proxy-port-not-number"));
                return;
            };
            if host.is_empty() {
                status.set_label(&t!("settings-proxy-server-required"));
                return;
            }
            let proxy_kind = match kind.selected() {
                1 => ProxyKind::Http {
                    username: username.text().to_string(),
                    password: password.text().to_string(),
                    // This dialog does not offer the choice: a proxy that
                    // tunnels TCP through `CONNECT`, as before.
                    http_only: false,
                },
                2 => ProxyKind::Mtproto {
                    secret: secret.text().to_string(),
                },
                _ => ProxyKind::Socks5 {
                    username: username.text().to_string(),
                    password: password.text().to_string(),
                },
            };
            let ctx = Rc::clone(&ctx);
            let on_done = Rc::clone(&on_done);
            glib::spawn_future_local(async move {
                match ctx
                    .session
                    .add_proxy(&host, port_number, &proxy_kind, true)
                    .await
                {
                    Ok(()) => {
                        ctx.announcer
                            .announce(crate::announcer::Class::Info, &t!("settings-proxy-added"));
                        window.close();
                        on_done();
                    }
                    Err(e) => {
                        let message = t!("common-error-detail", error = e.to_string());
                        status.set_label(&message);
                        ctx.announcer
                            .announce(crate::announcer::Class::Urgent, &message);
                    }
                }
            });
        }
    ));

    window.present();
    server.grab_focus();
}

/// Creates a chat folder from a name and a set of chats.
pub(super) fn create_folder(ctx: &Rc<Ctx>, on_done: impl Fn() + 'static) {
    let (window, content) = shell(ctx, &t!("settings-folder-new-title"));
    window.set_default_height(220);

    let name = gtk::Entry::new();
    name.update_property(&[gtk::accessible::Property::Label(&t!(
        "settings-folder-name"
    ))]);
    content.append(&labelled(&t!("settings-folder-name"), &name));

    let status = gtk::Label::builder().wrap(true).xalign(0.0).build();
    status.set_accessible_role(gtk::AccessibleRole::Status);
    content.append(&status);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label(&t!("common-cancel"));
    let next = gtk::Button::with_label(&t!("settings-folder-choose-chats"));
    next.add_css_class("suggested-action");
    buttons.append(&cancel);
    buttons.append(&next);
    content.append(&buttons);

    crate::widgets::close_on_click(&cancel, &window);

    let on_done = Rc::new(on_done);
    next.connect_clicked(clone!(
        #[strong]
        ctx,
        #[weak]
        window,
        #[weak]
        name,
        #[weak]
        status,
        #[strong]
        on_done,
        move |_| {
            let title = name.text().trim().to_owned();
            if title.is_empty() {
                status.set_label(&t!("settings-folder-name-required"));
                return;
            }
            window.close();
            let ctx2 = Rc::clone(&ctx);
            let on_done = Rc::clone(&on_done);
            pick_chats(&ctx, &t!("settings-folder-chats-title"), move |chat_ids| {
                if chat_ids.is_empty() {
                    ctx2.announcer.announce(
                        crate::announcer::Class::Info,
                        &t!("settings-folder-needs-chat"),
                    );
                    return;
                }
                let ctx3 = Rc::clone(&ctx2);
                let title = title.clone();
                let on_done = Rc::clone(&on_done);
                glib::spawn_future_local(async move {
                    match ctx3.session.create_chat_folder(&title, chat_ids).await {
                        Ok(()) => {
                            ctx3.announcer.announce(
                                crate::announcer::Class::Info,
                                &t!("settings-folder-created"),
                            );
                            on_done();
                        }
                        Err(e) => ctx3.announcer.announce(
                            crate::announcer::Class::Urgent,
                            &t!("common-error-detail", error = e.to_string()),
                        ),
                    }
                });
            });
        }
    ));

    window.present();
    name.grab_focus();
}

/// A field with its own visible label, tied to the control by the
/// `labelled-by` relation — the way GTK documents form fields, rather than
/// duplicating the text into an accessible label and hiding the visible one.
fn labelled(text: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let box_ = gtk::Box::new(gtk::Orientation::Vertical, 2);
    let label = gtk::Label::builder()
        .label(text)
        .xalign(0.0)
        .css_classes(["caption-heading"])
        .build();
    box_.append(&label);
    box_.append(widget);
    let accessible: gtk::Accessible = widget.clone().upcast::<gtk::Widget>().into();
    accessible.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
    box_
}
