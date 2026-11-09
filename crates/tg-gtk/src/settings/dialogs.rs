//! Modal editors the settings categories open: picking people or chats,
//! setting the two-step password, adding a proxy.
//!
//! All three are keyboard-shaped: a list you arrow through, Space to tick,
//! Enter to accept, Escape to abandon.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use glib::clone;
use tg_core::account::ProxyKind;
use tg_core::types::{ChatId, ChatListKey, User, UserId};
use tg_i18n::t;
use zeroize::Zeroizing;

use super::Ctx;
use crate::announcer::Class;
use crate::focus;

/// Common modal shell over `parent`: titled, Escape closes, content in a
/// vertical box.
fn shell(parent: &gtk::Window, title: &str) -> (gtk::Window, gtk::Box) {
    let window = gtk::Window::builder()
        .transient_for(parent)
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

/// A checkable list of names over `parent`. `on_save` gets the ids ticked
/// when the user pressed Save, and answers whether that closes the list: a
/// caller that needs at least one tick refuses an empty Save, and the list
/// stays open with its ticks as they were. Never fires on cancel. Returns
/// the window, so a caller can follow it closing.
fn pick(
    parent: &gtk::Window,
    title: &str,
    entries: Vec<(i64, String)>,
    selected: &[i64],
    on_save: impl Fn(Vec<i64>) -> bool + 'static,
) -> gtk::Window {
    let (window, content) = shell(parent, title);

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
    // accessible node and Space toggles it natively. Rows are drawn a page
    // at a time behind a "Show more" row: an account with thousands of chats
    // would otherwise put a node per chat in the tree at once (the chat
    // list's own rule), yet every one stays reachable.
    let picker = Rc::new(Picker {
        list: list.clone(),
        entries,
        selected: selected.iter().copied().collect(),
        checks: RefCell::new(Vec::new()),
        more: RefCell::new(None),
    });
    if picker.entries.is_empty() {
        content.append(&gtk::Label::new(Some(&t!("settings-pick-nothing"))));
    }
    Picker::show_page(&picker);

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
        picker,
        move |_| {
            if on_save(picker.chosen()) {
                window.close();
            }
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
    window
}

/// How many rows of a picker are drawn before a "Show more" row.
const PICK_PAGE: usize = 100;

/// A picker's rows, drawn a page at a time.
struct Picker {
    list: gtk::ListBox,
    entries: Vec<(i64, String)>,
    /// What was ticked when the picker opened.
    selected: std::collections::HashSet<i64>,
    /// The rows drawn so far, in `entries` order.
    checks: RefCell<Vec<(i64, gtk::CheckButton)>>,
    /// The trailing "Show more" row, while entries remain undrawn.
    more: RefCell<Option<gtk::ListBoxRow>>,
}

impl Picker {
    /// Draws the next page, with a "Show more" row after it if anything is
    /// still left, and returns the first row it drew.
    fn show_page(picker: &Rc<Picker>) -> Option<gtk::ListBoxRow> {
        if let Some(more) = picker.more.borrow_mut().take() {
            picker.list.remove(&more);
        }
        let start = picker.checks.borrow().len();
        let end = (start + PICK_PAGE).min(picker.entries.len());
        let mut first = None;
        for (id, name) in &picker.entries[start..end] {
            let check = gtk::CheckButton::builder()
                .label(name)
                .active(picker.selected.contains(id))
                .build();
            let row = gtk::ListBoxRow::builder()
                .child(&check)
                .activatable(false)
                .build();
            picker.list.append(&row);
            first.get_or_insert(row);
            picker.checks.borrow_mut().push((*id, check));
        }
        let left = picker.entries.len() - end;
        if left > 0 {
            let button = gtk::Button::with_label(&t!("settings-pick-more", count = left));
            let row = gtk::ListBoxRow::builder()
                .child(&button)
                .activatable(false)
                .build();
            let weak = Rc::downgrade(picker);
            button.connect_clicked(move |_| {
                let Some(picker) = weak.upgrade() else {
                    return;
                };
                // Reading goes on where "Show more" was.
                if let Some(row) = Picker::show_page(&picker) {
                    row.grab_focus();
                }
            });
            picker.list.append(&row);
            *picker.more.borrow_mut() = Some(row);
        }
        first
    }

    /// What is ticked: the drawn rows as they stand, and the rows never
    /// drawn as they were when the picker opened.
    fn chosen(&self) -> Vec<i64> {
        let checks = self.checks.borrow();
        let drawn = checks
            .iter()
            .filter(|(_, check)| check.is_active())
            .map(|(id, _)| *id);
        let undrawn = self.entries[checks.len()..]
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| self.selected.contains(id));
        drawn.chain(undrawn).collect()
    }
}

/// What the user did in an exception editor: whom it offered, and which of
/// them were left ticked.
///
/// Applied to the list as the server holds it when the write goes out, not
/// as it was when the editor opened — the editor can stay open for minutes,
/// and a list read then and written back now would undo whatever another
/// device changed in between.
pub(super) struct ExceptionEdit {
    offered: Vec<UserId>,
    ticked: Vec<UserId>,
}

impl ExceptionEdit {
    /// The list to write: the ticked people, plus anyone on `current` the
    /// editor did not offer, so nobody leaves the list except by being
    /// unticked (`account::apply_exception_edit`).
    pub fn apply_to(&self, current: &[UserId]) -> Vec<UserId> {
        tg_core::account::apply_exception_edit(current, &self.offered, &self.ticked)
    }
}

/// Picks people for a privacy exception list: every contact, plus everyone
/// already on the list who is not one (`account::exception_candidates`).
/// A failed contact read opens nothing: an editor missing people would
/// write their removal.
pub(super) fn pick_users(
    ctx: &Rc<Ctx>,
    title: &str,
    selected: Vec<UserId>,
    on_save: impl Fn(ExceptionEdit) + 'static,
) {
    let ctx = Rc::clone(ctx);
    let title = title.to_owned();
    glib::spawn_future_local(async move {
        let contacts = match ctx.session.contacts().await {
            Ok(contacts) => contacts,
            Err(error) => {
                tracing::warn!(%error, "contacts read failed; exception editor not opened");
                ctx.announcer
                    .announce(Class::Urgent, &t!("settings-privacy-contacts-unreadable"));
                return;
            }
        };
        let contact_ids: Vec<UserId> = contacts.iter().map(|user| user.id).collect();
        let offered = tg_core::account::exception_candidates(&contact_ids, &selected);
        let mut known: HashMap<UserId, User> =
            contacts.into_iter().map(|user| (user.id, user)).collect();
        // The people on the list who are not contacts, read together rather
        // than one round trip after another while the editor waits to open.
        let reads: Vec<_> = offered
            .iter()
            .copied()
            .filter(|id| !known.contains_key(id))
            .map(|id| {
                let session = Arc::clone(&ctx.session);
                glib::spawn_future_local(async move { session.fetch_user(id).await })
            })
            .collect();
        for read in reads {
            match read.await {
                Ok(Ok(user)) => {
                    known.insert(user.id, user);
                }
                // Offered all the same, under their number: leaving them
                // out would write them off the list.
                Ok(Err(error)) => {
                    tracing::warn!(%error, "exception list member read failed");
                }
                Err(error) => tracing::warn!(%error, "exception list member read dropped"),
            }
        }
        let entries: Vec<(i64, String)> = offered
            .iter()
            .map(|&id| {
                let name = known.get(&id).map(User::full_name).unwrap_or_default();
                let name = if name.trim().is_empty() {
                    t!("settings-user-fallback-name", id = id.to_string())
                } else {
                    name
                };
                (id, name)
            })
            .collect();
        pick(&ctx.window, &title, entries, &selected, move |ticked| {
            on_save(ExceptionEdit {
                offered: offered.clone(),
                ticked,
            });
            true
        });
    });
}

/// Picks chats from the main list — all of it as far as it has loaded, not
/// a first page: a chat further down has to be reachable too, through the
/// picker's "Show more".
fn pick_chats(
    ctx: &Rc<Ctx>,
    parent: &gtk::Window,
    title: &str,
    on_save: impl Fn(Vec<ChatId>) -> bool + 'static,
) -> gtk::Window {
    let ids = ctx
        .session
        .store
        .with_chat_list(ChatListKey::Main, |index| index.range(0, index.len()));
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
    pick(parent, title, entries, &[], on_save)
}

/// Sets, changes or removes two-step verification. Leaving the new password
/// empty removes it, which is how every Telegram client spells "turn it off".
pub(super) fn two_step(ctx: &Rc<Ctx>, has_password: bool, on_done: impl Fn() + 'static) {
    let (window, content) = shell(&ctx.window, &t!("settings-two-step-title"));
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

    // Every field is named by its visible label alone (`labelled`): a second
    // name set as a property disagreed with what is on screen.
    //
    // The current-password field exists only when there is a password. Built
    // regardless and left unparented, nothing held it once this function
    // returned, and Save — which holds it weakly — then did nothing at all
    // when setting a first password.
    let old = has_password.then(|| gtk::PasswordEntry::builder().show_peek_icon(true).build());
    let new = gtk::PasswordEntry::builder().show_peek_icon(true).build();
    let confirm = gtk::PasswordEntry::builder().show_peek_icon(true).build();
    let hint = gtk::Entry::new();
    let email = gtk::Entry::new();

    let grid = gtk::Box::new(gtk::Orientation::Vertical, 6);
    if let Some(old) = &old {
        grid.append(&labelled(&t!("settings-two-step-current"), old));
    }
    grid.append(&labelled(&t!("settings-two-step-new"), &new));
    grid.append(&labelled(&t!("settings-two-step-repeat"), &confirm));
    grid.append(&labelled(&t!("settings-two-step-hint"), &hint));
    grid.append(&labelled(&t!("settings-two-step-email-optional"), &email));
    content.append(&grid);
    let old_field = old.as_ref().map(|old| old.downgrade());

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
    // One request at a time. A second Save while the first is out would send
    // the old password again after the first had already replaced it, and
    // its refusal would be read out as a failure over a change that worked.
    // A flag rather than an insensitive button: the button has focus, and an
    // insensitive focus widget leaves the screen reader nowhere.
    let saving = Rc::new(Cell::new(false));
    save.connect_clicked(clone!(
        #[strong]
        ctx,
        #[weak]
        window,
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
        #[strong]
        saving,
        move |_| {
            if saving.get() {
                return;
            }
            let new_password = Zeroizing::new(new.text().to_string());
            let repeated = Zeroizing::new(confirm.text().to_string());
            if *new_password != *repeated {
                let mismatch = t!("settings-two-step-mismatch");
                status.set_label(&mismatch);
                ctx.announcer
                    .announce(crate::announcer::Class::Urgent, &mismatch);
                return;
            }
            let old_password = match &old_field {
                // There for as long as the window is, which is upgraded above.
                Some(old) => {
                    let Some(old) = old.upgrade() else {
                        return;
                    };
                    Zeroizing::new(old.text().to_string())
                }
                // No password yet: TDLib takes an empty current one.
                None => Zeroizing::new(String::new()),
            };
            let hint_text = hint.text().to_string();
            let email_text = email.text().trim().to_owned();
            let removing = new_password.is_empty();
            saving.set(true);
            let ctx = Rc::clone(&ctx);
            let on_done = Rc::clone(&on_done);
            let saving = Rc::clone(&saving);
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
                saving.set(false);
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
    match &old {
        Some(old) => old.grab_focus(),
        None => new.grab_focus(),
    };
}

/// A port as typed, when it is one: 1 to 65535. Checked here rather than
/// left to TDLib, whose refusal ("Wrong port number") is in English and
/// comes after a round trip.
fn proxy_port(text: &str) -> Option<u16> {
    text.trim().parse::<u16>().ok().filter(|port| *port != 0)
}

/// Says why a form cannot be sent yet: on the form's status line, and aloud,
/// because the button that was pressed did nothing visible.
fn refuse(ctx: &Ctx, status: &gtk::Label, message: &str) {
    status.set_label(message);
    ctx.announcer.announce(Class::Urgent, message);
}

/// Adds a proxy.
pub(super) fn add_proxy(ctx: &Rc<Ctx>, on_done: impl Fn() + 'static) {
    let (window, content) = shell(&ctx.window, &t!("settings-proxy-title"));
    window.set_default_height(380);

    // Named by their visible labels alone (`labelled`), "optional" included,
    // so what is heard is what is on screen. The type's drop-down could not
    // keep a name property anyway: it names itself after its selection.
    let server = gtk::Entry::new();
    let port = gtk::Entry::new();
    let kinds = gtk::StringList::new(&["SOCKS5", "HTTP", "MTProto"]);
    let kind = gtk::DropDown::builder().model(&kinds).build();
    let username = gtk::Entry::new();
    let password = gtk::PasswordEntry::builder().show_peek_icon(true).build();
    let secret = gtk::Entry::new();

    content.append(&labelled(&t!("settings-proxy-server"), &server));
    content.append(&labelled(&t!("settings-proxy-port"), &port));
    content.append(&labelled(&t!("settings-proxy-type"), &kind));
    content.append(&labelled(
        &t!("settings-proxy-username-optional"),
        &username,
    ));
    content.append(&labelled(
        &t!("settings-proxy-password-optional"),
        &password,
    ));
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
    // One request at a time, for the same reason as two-step verification:
    // a repeated Enter would otherwise send it again before the first answer.
    let adding = Rc::new(Cell::new(false));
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
        #[strong]
        adding,
        move |_| {
            if adding.get() {
                return;
            }
            let host = server.text().trim().to_owned();
            if host.is_empty() {
                refuse(&ctx, &status, &t!("settings-proxy-server-required"));
                return;
            }
            let Some(port_number) = proxy_port(&port.text()) else {
                refuse(&ctx, &status, &t!("settings-proxy-port-invalid"));
                return;
            };
            let proxy_kind = match kind.selected() {
                1 => ProxyKind::Http {
                    username: username.text().to_string(),
                    password: password.text().to_string(),
                    // This dialog does not offer the choice: a proxy that
                    // tunnels TCP through `CONNECT`, as before.
                    http_only: false,
                },
                2 => {
                    let secret = secret.text().trim().to_owned();
                    if secret.is_empty() {
                        refuse(&ctx, &status, &t!("settings-proxy-secret-required"));
                        return;
                    }
                    ProxyKind::Mtproto { secret }
                }
                _ => ProxyKind::Socks5 {
                    username: username.text().to_string(),
                    password: password.text().to_string(),
                },
            };
            adding.set(true);
            let ctx = Rc::clone(&ctx);
            let on_done = Rc::clone(&on_done);
            let adding = Rc::clone(&adding);
            glib::spawn_future_local(async move {
                let added = ctx
                    .session
                    .add_proxy(&host, port_number, &proxy_kind, true)
                    .await;
                adding.set(false);
                match added {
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
///
/// The name stays where it was typed until the folder exists: the chat list
/// opens over this window rather than in its place, so leaving the list, a
/// Save with nothing ticked, or a refused request all come back to a name
/// that is still there instead of an editor that has to be started again.
pub(super) fn create_folder(ctx: &Rc<Ctx>, on_done: impl Fn() + 'static) {
    let (window, content) = shell(&ctx.window, &t!("settings-folder-new-title"));
    window.set_default_height(220);

    let name = gtk::Entry::new();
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
    // Set from the chosen chats going out until the answer: a second folder
    // is not started from the same name meanwhile.
    let creating = Rc::new(Cell::new(false));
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
        #[strong]
        creating,
        move |_| {
            if creating.get() {
                return;
            }
            let title = name.text().trim().to_owned();
            if title.is_empty() {
                refuse(&ctx, &status, &t!("settings-folder-name-required"));
                return;
            }
            let picker = pick_chats(&ctx, &window, &t!("settings-folder-chats-title"), {
                let ctx = Rc::clone(&ctx);
                let on_done = Rc::clone(&on_done);
                let creating = Rc::clone(&creating);
                let (window, name, status) =
                    (window.downgrade(), name.downgrade(), status.downgrade());
                move |chat_ids| {
                    if chat_ids.is_empty() {
                        // The list stays open, ticks and all.
                        ctx.announcer
                            .announce(Class::Urgent, &t!("settings-folder-needs-chat"));
                        return false;
                    }
                    creating.set(true);
                    let ctx = Rc::clone(&ctx);
                    let title = title.clone();
                    let on_done = Rc::clone(&on_done);
                    let creating = Rc::clone(&creating);
                    let (window, name, status) = (window.clone(), name.clone(), status.clone());
                    glib::spawn_future_local(async move {
                        let created = ctx.session.create_chat_folder(&title, chat_ids).await;
                        creating.set(false);
                        match created {
                            Ok(()) => {
                                ctx.announcer
                                    .announce(Class::Info, &t!("settings-folder-created"));
                                if let Some(window) = window.upgrade() {
                                    window.close();
                                }
                                on_done();
                            }
                            Err(e) => {
                                // Back to the name, which is still there to
                                // try again with.
                                let message = t!("common-error-detail", error = e.to_string());
                                if let Some(status) = status.upgrade() {
                                    status.set_label(&message);
                                }
                                ctx.announcer.announce(Class::Urgent, &message);
                                // The chat list closed while the folder was
                                // being made, so it handed nothing back: the
                                // name's window is brought forward first, or
                                // the focus asked for here may never arrive.
                                if let Some(window) = window.upgrade() {
                                    window.present();
                                }
                                if let Some(name) = name.upgrade() {
                                    name.grab_focus();
                                }
                            }
                        }
                    });
                    true
                }
            });
            // Leaving the list without a folder — Cancel, Escape — lands back
            // on the name rather than wherever the window manager puts focus.
            picker.connect_close_request(clone!(
                #[weak]
                window,
                #[weak]
                name,
                #[strong]
                creating,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_| {
                    if !creating.get() {
                        window.present();
                        name.grab_focus();
                    }
                    glib::Propagation::Proceed
                }
            ));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proxy_port_is_a_number_from_one_to_65535() {
        assert_eq!(proxy_port("1080"), Some(1080));
        assert_eq!(proxy_port(" 443 "), Some(443));
        assert_eq!(proxy_port("65535"), Some(65535));
        for refused in ["0", "65536", "-5", "99999999999", "", "port"] {
            assert_eq!(proxy_port(refused), None, "{refused:?}");
        }
    }

    #[test]
    fn an_exception_edit_applies_to_the_list_as_it_is_now() {
        // Opened over [2, 9]; offered contacts 1 and 2 plus 9; the user
        // ticked 1 and left 9. Meanwhile another device added 7.
        let edit = ExceptionEdit {
            offered: vec![1, 2, 9],
            ticked: vec![1, 9],
        };
        assert_eq!(edit.apply_to(&[2, 9, 7]), vec![1, 9, 7]);
    }
}
