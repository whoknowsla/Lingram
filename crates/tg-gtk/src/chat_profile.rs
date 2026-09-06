//! Conversation profile/details surface opened from the chat title.
//!
//! Unigram's profile is a set of tabs (`ProfileTabsViewModel`) and so is this
//! one: the facts, who is in the chat, and what has been sent in it. Which
//! tabs exist is `tg_core::profile::profile_tabs` — a tab that could only
//! ever say "not available" is a tab stop that costs a keystroke for
//! nothing, so a channel that hides its members simply has no Members tab.
//!
//! Two divergences from Unigram, both deliberate:
//!
//! - Unigram gives every media kind its own tab and hides the ones whose
//!   count is zero, so the tab list changes shape between chats. Here there
//!   is one Media tab with a filter chooser: the tab list is stable, and the
//!   kind is a value the user sets rather than a place they have to find.
//! - Rows that carry an identifier — a username, a phone number, an invite
//!   link — copy it on Enter. That is the only thing anyone does with them,
//!   and the row says so in its own name rather than leaving the keyboard
//!   promise unspoken.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use tg_core::actions::ChatAction;
use tg_core::profile::{profile_tabs, MediaFilter, ProfileTab};
use tg_core::types::{ChatId, ChatKind, ChatMessageSearchOffset, ChatProfile, MessageId, UserKind};
use tg_core::Session;
use tg_summary::ProfileRow;

use crate::announcer::{Announcer, Class};
use crate::focus;

/// How many members or media items one page asks for.
const PAGE: i64 = 50;

/// The most rows either paged list will ever hold.
///
/// AGENTS.md asks for long lists to stay windowed so the accessibility tree
/// stays bounded, and a channel with a hundred thousand subscribers would
/// otherwise grow it without limit. A *cap* rather than a sliding window on
/// purpose: a window that drops rows behind the user would silently remove
/// something they had already reached, which for a screen reader is worse
/// than being told the list stops here.
const MAX_ROWS: usize = 500;

/// A tab's stack-child name paired with the closure that loads it the first
/// time the tab is reached.
type Reveal = (&'static str, Rc<dyn Fn()>);

/// A row of a list that pages: either a real entry or the trailing
/// "Load more" row, which is a row rather than a button so the list stays a
/// single tab stop.
/// What activating a row turned out to mean, resolved before the row list is
/// borrowed again.
enum Activation {
    Copy(String, String),
    Open(MessageId),
    More,
}

enum PagedRow {
    /// A media result, which jumps the conversation to that message.
    Message(MessageId),
    /// A member row that carries an identifier worth copying.
    Copy(String, String),
    /// Inert: a member with nothing to copy, or an information fact.
    Inert,
    More,
}

/// Opens the chat information window.
///
/// `on_open_message` jumps the conversation to a message chosen in the Media
/// tab, the same way an in-chat search hit does.
///
/// `on_chat_replaced` is forwarded from the group/channel editor: upgrading a
/// basic group deactivates it and hands back a different chat, and this
/// window's own `chat_id` dies with it, so the caller has to move the
/// conversation across.
#[allow(clippy::too_many_arguments)]
pub fn present(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    chat_id: ChatId,
    title: &str,
    on_open_message: impl Fn(MessageId) + 'static,
    on_chat_replaced: impl Fn(ChatId) + 'static,
    on_close: impl Fn() + 'static,
) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(format!("{title} information"))
        .default_width(560)
        .default_height(560)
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

    // `adw::ViewStack` + `ViewSwitcher` is what gives assistive technology a
    // real `tab list` / `tab`, the same pairing the main window's Chats and
    // Settings tabs use. The switcher stays hidden until the profile has
    // loaded, because until then nobody knows which tabs exist.
    let tabs = adw::ViewStack::new();
    tabs.set_vexpand(true);
    let switcher = adw::ViewSwitcher::builder()
        .stack(&tabs)
        .policy(adw::ViewSwitcherPolicy::Wide)
        .visible(false)
        .build();
    let switcher_bar = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    switcher_bar.set_halign(gtk::Align::Center);
    switcher_bar.append(&switcher);
    root.append(&switcher_bar);
    root.append(&tabs);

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
    // Set while one of this window's own confirmations is up: this Escape
    // runs in the capture phase, so without the guard the first Escape out of
    // a dialog would close the whole information window instead of the
    // question it was aimed at.
    let dialog_open = Rc::new(Cell::new(false));
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[strong]
        dialog_open,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape && !dialog_open.get() {
                window.close();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    ));
    window.add_controller(keys);
    window.connect_close_request(move |_| {
        on_close();
        glib::Propagation::Proceed
    });
    window.present();

    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let on_chat_replaced: Rc<dyn Fn(ChatId)> = Rc::new(on_chat_replaced);
    let on_open_message: Rc<dyn Fn(MessageId)> = Rc::new(on_open_message);
    glib::spawn_future_local(async move {
        match session.chat_profile(chat_id).await {
            Ok(profile) => {
                let is_channel = matches!(profile.kind, ChatKind::Supergroup { is_channel: true });
                // A page loads when its tab is first reached. `reveal` is
                // that trigger, keyed by the stack child name.
                let mut reveals: Vec<Reveal> = Vec::new();
                for tab in profile_tabs(&profile) {
                    let name = tg_summary::profile_tab_label(tab, is_channel);
                    let page = match tab {
                        ProfileTab::Information => information_page(
                            &session,
                            &announcer,
                            &window,
                            &switcher,
                            &close,
                            chat_id,
                            &profile,
                            Rc::clone(&on_chat_replaced),
                            Rc::clone(&dialog_open),
                        ),
                        ProfileTab::Members => {
                            let (page, reveal) = members_page(
                                &session, &announcer, &switcher, &close, chat_id, is_channel,
                            );
                            reveals.push((tab_id(tab), reveal));
                            page
                        }
                        ProfileTab::Media => {
                            let (page, reveal) = media_page(
                                &session,
                                &announcer,
                                &switcher,
                                &close,
                                &window,
                                chat_id,
                                Rc::clone(&on_open_message),
                            );
                            reveals.push((tab_id(tab), reveal));
                            page
                        }
                    };
                    tabs.add_titled(&page, Some(tab_id(tab)), name);
                }
                tabs.connect_visible_child_notify(move |tabs| {
                    let Some(name) = tabs.visible_child_name() else {
                        return;
                    };
                    if let Some((_, reveal)) = reveals.iter().find(|(id, _)| *id == name) {
                        reveal();
                    }
                });
                switcher.set_visible(true);
                status.set_label("Chat information loaded");
                // Start on the facts, and put focus in them rather than on
                // the switcher: the details are what the window was opened
                // for, and the tabs are one Shift+Tab away.
                if let Some(page) = tabs.child_by_name(tab_id(ProfileTab::Information)) {
                    tabs.set_visible_child(&page);
                }
                focus_page(&tabs);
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

fn tab_id(tab: ProfileTab) -> &'static str {
    match tab {
        ProfileTab::Information => "information",
        ProfileTab::Members => "members",
        ProfileTab::Media => "media",
    }
}

/// Puts focus on the visible page's list, so a tab switch lands somewhere
/// that can be read rather than on the page container.
fn focus_page(tabs: &adw::ViewStack) {
    let Some(page) = tabs.visible_child() else {
        return;
    };
    if let Some(list) = find_list(&page) {
        focus::focus_list(&list);
    } else {
        page.child_focus(gtk::DirectionType::TabForward);
    }
}

fn find_list(widget: &gtk::Widget) -> Option<gtk::ListBox> {
    if let Ok(list) = widget.clone().downcast::<gtk::ListBox>() {
        return Some(list);
    }
    let mut child = widget.first_child();
    while let Some(node) = child {
        if let Some(list) = find_list(&node) {
            return Some(list);
        }
        child = node.next_sibling();
    }
    None
}

/// Builds a list that is one tab stop and swallows Left/Right.
fn paged_list(label: &str, description: &str) -> (gtk::ListBox, gtk::ScrolledWindow) {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label(label),
        gtk::accessible::Property::Description(description),
    ]);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&list)
        .build();
    focus::ignore_horizontal_arrows(&list);
    (list, scroller)
}

/// One row: a single accessible node whose name is the whole sentence, with
/// the visible label marked `Presentation` so it is not read twice.
fn append_row(
    list: &gtk::ListBox,
    visible: &str,
    narration: &str,
    activatable: bool,
) -> gtk::ListBoxRow {
    let label = gtk::Label::builder()
        .label(visible)
        .xalign(0.0)
        .wrap(true)
        .margin_top(8)
        .margin_bottom(8)
        .margin_start(12)
        .margin_end(12)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let row = gtk::ListBoxRow::builder()
        .child(&label)
        .activatable(activatable)
        .build();
    row.update_property(&[gtk::accessible::Property::Label(narration)]);
    list.append(&row);
    row
}

/// Removes the trailing "Load more" row, if there is one, so the next page
/// can be appended after the rows it already has.
fn take_more_row(
    list: &gtk::ListBox,
    rows: &Rc<RefCell<Vec<PagedRow>>>,
    more_row: &Rc<RefCell<Option<gtk::ListBoxRow>>>,
) {
    if let Some(row) = more_row.borrow_mut().take() {
        list.remove(&row);
        if matches!(rows.borrow().last(), Some(PagedRow::More)) {
            rows.borrow_mut().pop();
        }
    }
}

/// A page's own live region. It sits inside the page, so it is out of the
/// accessibility tree while that page is not the visible stack child and
/// cannot speak about a tab the user is not on.
fn page_status(page: &gtk::Box) -> gtk::Label {
    let status = gtk::Label::builder()
        .label("Loading\u{2026}")
        .xalign(0.0)
        .wrap(true)
        .build();
    status.set_accessible_role(gtk::AccessibleRole::Status);
    page.append(&status);
    status
}

fn clear_list(list: &gtk::ListBox) {
    while let Some(row) = list.row_at_index(0) {
        list.remove(&row);
    }
}

// ---------------------------------------------------------------------------
// Information
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn information_page(
    session: &Arc<Session>,
    announcer: &Announcer,
    window: &gtk::Window,
    switcher: &adw::ViewSwitcher,
    close: &gtk::Button,
    chat_id: ChatId,
    profile: &ChatProfile,
    on_chat_replaced: Rc<dyn Fn(ChatId)>,
    dialog_open: Rc<Cell<bool>>,
) -> gtk::Widget {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let (list, scroller) = paged_list(
        "Chat information",
        "Use Up and Down to read each detail. Enter copies a username, phone number or link.",
    );
    page.append(&scroller);

    let rows: Rc<Vec<ProfileRow>> = Rc::new(tg_summary::chat_profile_rows(profile, now_unix()));
    for row in rows.iter() {
        append_row(
            &list,
            &format!("{}: {}", row.name, row.value),
            &row.narration(),
            row.copy.is_some(),
        );
    }
    {
        let rows = Rc::clone(&rows);
        let announcer = announcer.clone();
        list.connect_row_activated(move |list, row| {
            let Some(entry) = rows.get(row.index().max(0) as usize) else {
                return;
            };
            let Some(text) = entry.copy.as_ref() else {
                return;
            };
            list.clipboard().set_text(text);
            // `Info`, not `Chatter`: a clipboard write changes nothing the
            // user can perceive any other way, and `Chatter` is silent at
            // the default verbosity tier — which would make Enter on this
            // row indistinguishable from Enter on a row that does nothing.
            // The invite-link copies in `chat_edit` and `group_calls` make
            // the same call.
            announcer.announce(Class::Info, &tg_summary::profile_row_copied(entry));
        });
    }

    // Secret-chat and editing controls. A hidden widget must never be a tab
    // stop, so the Tab neighbour is resolved at press time.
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
    let edit_button = gtk::Button::builder()
        .label("Edit\u{2026}")
        .visible(false)
        .build();
    // Blocking is about the person, not the chat, so it sits with the other
    // things this window can do to them rather than among the facts above.
    let block_button = gtk::Button::builder()
        .label(ChatAction::Block { bot: false }.label())
        .visible(false)
        .build();
    // Reporting is about the chat, and it is the one control here that sends
    // something outside Telegram's own conversation, so it sits last.
    let report_button = gtk::Button::builder()
        .label(ChatAction::Report.label())
        .visible(false)
        .build();
    report_button.update_property(&[gtk::accessible::Property::Description(
        "Asks Telegram's moderators to look at this chat",
    )]);
    actions.append(&edit_button);
    actions.append(&timer_button);
    actions.append(&key_button);
    actions.append(&block_button);
    actions.append(&report_button);
    page.append(&actions);

    focus::make_single_tab_stop(
        &list,
        {
            let close = close.clone();
            let edit_button = edit_button.clone();
            let timer_button = timer_button.clone();
            let key_button = key_button.clone();
            let block_button = block_button.clone();
            let report_button = report_button.clone();
            move || {
                Some(if edit_button.is_visible() {
                    edit_button.clone().upcast()
                } else if timer_button.is_visible() {
                    timer_button.clone().upcast()
                } else if key_button.is_visible() {
                    key_button.clone().upcast()
                } else if block_button.is_visible() {
                    block_button.clone().upcast()
                } else if report_button.is_visible() {
                    report_button.clone().upcast()
                } else {
                    close.clone().upcast()
                })
            }
        },
        {
            let switcher = switcher.clone();
            move || Some(switcher.clone().upcast())
        },
    );

    if let Some(secret) = profile.secret_chat.clone() {
        key_button.set_visible(true);
        let name = profile.title.clone();
        let announcer_key = announcer.clone();
        // Weak: the window owns this button, so a strong reference here
        // would keep the whole window alive after it closes.
        let window_key = window.downgrade();
        key_button.connect_clicked(move |_| {
            let Some(window_key) = window_key.upgrade() else {
                return;
            };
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
        let session_timer = Arc::clone(session);
        let announcer_timer = announcer.clone();
        let window_timer = window.downgrade();
        let kind = profile.kind;
        let seconds = profile.message_auto_delete_time;
        timer_button.connect_clicked(move |_| {
            let Some(window_timer) = window_timer.upgrade() else {
                return;
            };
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
        let is_channel = matches!(profile.kind, ChatKind::Supergroup { is_channel: true });
        let label = tg_summary::chat_edit_title(is_channel);
        edit_button.set_label(label);
        edit_button.update_property(&[
            gtk::accessible::Property::Label(label),
            gtk::accessible::Property::Description(
                "Opens the name, description, type, permissions and history settings of this chat",
            ),
        ]);
        edit_button.set_visible(true);
        let session_edit = Arc::clone(session);
        let announcer_edit = announcer.clone();
        let window_edit = window.downgrade();
        edit_button.connect_clicked(move |_| {
            let Some(window_edit) = window_edit.upgrade() else {
                return;
            };
            let replaced = Rc::clone(&on_chat_replaced);
            crate::chat_edit::present(
                &session_edit,
                &announcer_edit,
                &window_edit.clone(),
                chat_id,
                move |new_chat_id| {
                    // This window is about a chat that no longer exists;
                    // closing it is the only honest outcome, and the caller
                    // reopens the new one.
                    window_edit.close();
                    replaced(new_chat_id);
                },
                || {},
            );
        });
    }
    if profile.can_block {
        wire_profile_block(
            session,
            announcer,
            window,
            &block_button,
            chat_id,
            // Never `profile.title` raw: a deleted account — which is still
            // blockable — carries no name at all, and the question would ask
            // "Block ?".
            &tg_summary::profile_display_title(profile),
            matches!(profile.user_kind, Some(UserKind::Bot)),
            profile.is_blocked,
            Rc::clone(&dialog_open),
        );
    }
    if profile.can_report {
        report_button.set_visible(true);
        let session_report = Arc::clone(session);
        let announcer_report = announcer.clone();
        let window_report = window.downgrade();
        let title = tg_summary::profile_display_title(profile).to_owned();
        let kind = profile.kind;
        let dialog_open_report = Rc::clone(&dialog_open);
        report_button.connect_clicked(move |_| {
            let Some(window_report) = window_report.upgrade() else {
                return;
            };
            dialog_open_report.set(true);
            let closing = Rc::clone(&dialog_open_report);
            crate::report::present(
                &session_report,
                &announcer_report,
                &window_report,
                chat_id,
                kind,
                &title,
                tg_core::report::ReportFlow::new(Vec::new()),
                // This window shows no messages, so there is no selection to
                // make here; the dialog says where to make it.
                None,
                Rc::new(move || closing.set(false)),
            );
        });
    }
    actions.set_visible(
        edit_button.is_visible()
            || timer_button.is_visible()
            || key_button.is_visible()
            || block_button.is_visible()
            || report_button.is_visible(),
    );
    page.upcast()
}

/// The profile's block control. It carries the state itself rather than
/// re-reading the profile: this window is a snapshot taken when it opened,
/// and the label has to follow the button that was just pressed.
#[allow(clippy::too_many_arguments)]
fn wire_profile_block(
    session: &Arc<Session>,
    announcer: &Announcer,
    window: &gtk::Window,
    button: &gtk::Button,
    chat_id: ChatId,
    title: &str,
    bot: bool,
    is_blocked: bool,
    dialog_open: Rc<Cell<bool>>,
) {
    let blocked = Rc::new(Cell::new(is_blocked));
    let apply_label = {
        let button = button.clone();
        let blocked = Rc::clone(&blocked);
        move || {
            let label = if blocked.get() {
                ChatAction::Unblock { bot }.label()
            } else {
                ChatAction::Block { bot }.label()
            };
            button.set_label(label);
            button.update_property(&[
                gtk::accessible::Property::Label(label),
                // A bot is neither called nor told when you are online, so
                // it is not promised either — the confirmation and the
                // conversation's own button describe a bot the same way.
                gtk::accessible::Property::Description(match (blocked.get(), bot) {
                    (true, false) => "Lets this person message and call you again",
                    (true, true) => "Lets this bot send messages again",
                    (false, false) => "Stops this person messaging and calling you",
                    (false, true) => "Stops this bot sending messages",
                }),
            ]);
        }
    };
    apply_label();
    button.set_visible(true);

    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let window = window.downgrade();
    let title = title.to_owned();
    button.connect_clicked(move |button| {
        let Some(window) = window.upgrade() else {
            return;
        };
        // One question at a time, and the button keeps focus while it is
        // asked: an insensitive widget cannot hold focus, and this one is
        // where the keyboard is standing.
        if dialog_open.get() {
            return;
        }
        let blocking = !blocked.get();
        let dialog = adw::AlertDialog::new(
            Some(&tg_summary::block_confirmation_heading(&title, blocking)),
            Some(&tg_summary::block_confirmation_body(&title, blocking, bot)),
        );
        let confirm = if blocking { "block" } else { "unblock" };
        dialog.add_response("cancel", "Cancel");
        dialog.add_response(
            confirm,
            if blocking {
                ChatAction::Block { bot }.label()
            } else {
                ChatAction::Unblock { bot }.label()
            },
        );
        if blocking {
            dialog.set_response_appearance(confirm, adw::ResponseAppearance::Destructive);
        }
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let session = Arc::clone(&session);
        let announcer = announcer.clone();
        let title = title.clone();
        let blocked = Rc::clone(&blocked);
        let apply_label = apply_label.clone();
        let button = button.clone();
        let dialog_open = Rc::clone(&dialog_open);
        glib::spawn_future_local(async move {
            // The dialog owns Escape while it is up; this window's own
            // capture-phase handler would otherwise close it outright.
            dialog_open.set(true);
            let answer = dialog.choose_future(Some(&window)).await;
            dialog_open.set(false);
            if answer != confirm {
                button.grab_focus();
                return;
            }
            let chat = match session.store.chat(chat_id) {
                Some(chat) => Ok(chat),
                None => session.get_chat(chat_id).await,
            };
            let result = match chat {
                Ok(chat) => session.set_chat_blocked(&chat, blocking).await,
                Err(error) => Err(error),
            };
            // The button stays where the user left it either way: only its
            // label changes, so focus never has to be rescued.
            button.grab_focus();
            match result {
                Ok(()) => {
                    blocked.set(blocking);
                    apply_label();
                    announcer.announce(
                        Class::Info,
                        &tg_summary::block_announcement(&title, blocking),
                    );
                }
                // The label still says what the server believes, because it
                // was never changed.
                Err(error) => announcer.announce(
                    Class::Urgent,
                    &format!("Could not change the block: {error}"),
                ),
            }
        });
    });
}

// ---------------------------------------------------------------------------
// Members
// ---------------------------------------------------------------------------

fn members_page(
    session: &Arc<Session>,
    announcer: &Announcer,
    switcher: &adw::ViewSwitcher,
    close: &gtk::Button,
    chat_id: ChatId,
    is_channel: bool,
) -> (gtk::Widget, Rc<dyn Fn()>) {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 8);
    // Its own `Status`, not the window's: two tabs writing to one status
    // means whichever request finished last describes a page the user is not
    // looking at, and a `Status` change is spoken.
    let status = page_status(&page);
    let (list, scroller) = paged_list(
        if is_channel { "Subscribers" } else { "Members" },
        "Use Up and Down to read each person. Enter copies a username. \
         A final Load more row fetches the next page.",
    );
    page.append(&scroller);
    focus::make_single_tab_stop(
        &list,
        {
            let close = close.clone();
            move || Some(close.clone().upcast())
        },
        {
            let switcher = switcher.clone();
            move || Some(switcher.clone().upcast())
        },
    );

    let rows: Rc<RefCell<Vec<PagedRow>>> = Rc::new(RefCell::new(Vec::new()));
    let more_row: Rc<RefCell<Option<gtk::ListBoxRow>>> = Rc::new(RefCell::new(None));
    let loaded = Rc::new(Cell::new(0i64));
    let loading = Rc::new(Cell::new(false));

    // Weak, and deliberately so: the list owns the row-activated handler,
    // the handler owns this closure, and a strong list here would close that
    // ring and leak the whole page every time the window is opened.
    let list_weak = list.downgrade();
    let load = Rc::new({
        let session = Arc::clone(session);
        let announcer = announcer.clone();
        let status = status.clone();
        let list_weak = list_weak.clone();
        let rows = Rc::clone(&rows);
        let more_row = Rc::clone(&more_row);
        let loaded = Rc::clone(&loaded);
        let loading = Rc::clone(&loading);
        move || {
            if loading.get() {
                return;
            }
            let Some(list) = list_weak.upgrade() else {
                return;
            };
            loading.set(true);
            let session = Arc::clone(&session);
            let announcer = announcer.clone();
            let status = status.clone();
            let rows = Rc::clone(&rows);
            let more_row = Rc::clone(&more_row);
            let loaded = Rc::clone(&loaded);
            let loading = Rc::clone(&loading);
            glib::spawn_future_local(async move {
                let offset = loaded.get();
                let result = session.chat_members(chat_id, offset, PAGE).await;
                loading.set(false);
                match result {
                    Ok(page) => {
                        // The trailing "Load more" row is dropped only once
                        // there is a page to put after it. Removing it before
                        // the request is answered strands the list on a
                        // transient failure: the cursor is still valid but
                        // nothing on screen can ask for the next page again.
                        take_more_row(&list, &rows, &more_row);
                        for member in &page.members {
                            let narration = tg_summary::chat_member_label(member);
                            let copyable = (!member.username.is_empty())
                                .then(|| format!("@{}", member.username.trim_start_matches('@')));
                            let spoken = match &copyable {
                                Some(_) => format!("{narration}, press Enter to copy username"),
                                None => narration.clone(),
                            };
                            append_row(&list, &narration, &spoken, copyable.is_some());
                            rows.borrow_mut().push(match copyable {
                                Some(text) => PagedRow::Copy("Username".to_owned(), text),
                                None => PagedRow::Inert,
                            });
                        }
                        loaded.set(offset + page.members.len() as i64);
                        let shown = loaded.get() as usize;
                        let capped = shown >= MAX_ROWS;
                        if page.has_more && !capped {
                            *more_row.borrow_mut() =
                                Some(append_row(&list, "Load more", "Load more", true));
                            rows.borrow_mut().push(PagedRow::More);
                        }
                        let summary =
                            tg_summary::chat_member_summary(shown, page.total_count, is_channel);
                        // Setting the `Status` once, not twice: it is a live
                        // region, and two writes in a row are two
                        // announcements of the same thing.
                        status.set_label(&if capped && page.has_more {
                            format!("{summary}. This is as far as the list goes")
                        } else {
                            summary
                        });
                    }
                    Err(error) => {
                        tracing::warn!(%error, "loading chat members failed");
                        status.set_label("Members could not be loaded");
                        announcer.announce(
                            Class::Urgent,
                            &format!("Members could not be loaded: {error}"),
                        );
                    }
                }
            });
        }
    });

    {
        let rows = Rc::clone(&rows);
        let announcer = announcer.clone();
        let load = Rc::clone(&load);
        list.connect_row_activated(move |list, row| {
            // The borrow is released before anything is done about it:
            // `load` writes to the same `RefCell`, and holding a read borrow
            // across the call is a panic waiting for a scheduling change.
            let index = row.index().max(0) as usize;
            let action = {
                let rows = rows.borrow();
                match rows.get(index) {
                    Some(PagedRow::Copy(name, text)) => {
                        Some(Activation::Copy(name.clone(), text.clone()))
                    }
                    Some(PagedRow::More) => Some(Activation::More),
                    _ => None,
                }
            };
            match action {
                Some(Activation::Copy(name, text)) => {
                    list.clipboard().set_text(&text);
                    announcer.announce(Class::Info, &format!("{name} copied"));
                }
                Some(Activation::More) => load(),
                _ => {}
            }
        });
    }
    // Loaded when the tab is first reached, not when the window opens: the
    // profile is usually opened for the facts, and a request nobody asked
    // for is a request nobody should pay for.
    let started = Cell::new(false);
    let reveal: Rc<dyn Fn()> = Rc::new(move || {
        if !started.replace(true) {
            load();
        }
    });
    (page.upcast(), reveal)
}

// ---------------------------------------------------------------------------
// Media
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn media_page(
    session: &Arc<Session>,
    announcer: &Announcer,
    switcher: &adw::ViewSwitcher,
    close: &gtk::Button,
    window: &gtk::Window,
    chat_id: ChatId,
    on_open_message: Rc<dyn Fn(MessageId)>,
) -> (gtk::Widget, Rc<dyn Fn()>) {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let status = page_status(&page);

    // A `GtkDropDown` renames itself after its selected item, so a `Label`
    // property never survives; the name comes from a real label through the
    // `labelled-by` relation.
    let labels: Vec<&str> = MediaFilter::ALL
        .iter()
        .map(|filter| tg_summary::media_filter_label(*filter))
        .collect();
    let chooser = gtk::DropDown::builder()
        .model(&gtk::StringList::new(&labels))
        .selected(0)
        .build();
    // Not `Presentation`: that role removes the node from the accessibility
    // tree entirely, and the `labelled-by` below would then name the
    // drop-down after something that is not there. `settings::choice_row`
    // and `chat_create::labelled` both point the relation at a real label
    // for the same reason.
    let caption = gtk::Label::builder().label("Show").xalign(0.0).build();
    chooser.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
        caption.upcast_ref()
    ])]);
    chooser.update_property(&[gtk::accessible::Property::Description(
        "Chooses which kind of shared media is listed",
    )]);
    let chooser_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    chooser_row.append(&caption);
    chooser_row.append(&chooser);
    page.append(&chooser_row);

    let (list, scroller) = paged_list(
        "Shared media",
        "Use Up and Down to read each item, then Enter to open it in the conversation. \
         A final Load more row fetches older items.",
    );
    page.append(&scroller);
    focus::make_single_tab_stop(
        &list,
        {
            let close = close.clone();
            move || Some(close.clone().upcast())
        },
        {
            let chooser = chooser.clone();
            move || Some(chooser.clone().upcast())
        },
    );
    focus::make_single_tab_stop(
        &chooser,
        {
            let list = list.clone();
            let close = close.clone();
            // Never aim a tab stop at an empty list. `focus::list_focus_widget`
            // falls back to the `ListBox` itself when it has no rows, and
            // focusing the box rather than a row is exactly what the project
            // forbids: there is no cursor row, so the arrows have nothing to
            // move from. A filter with no matches — or one still loading —
            // therefore hands Tab straight to Close.
            move || {
                Some(match list.row_at_index(0) {
                    Some(_) => focus::list_focus_widget(&list),
                    None => close.clone().upcast(),
                })
            }
        },
        {
            let switcher = switcher.clone();
            move || Some(switcher.clone().upcast())
        },
    );

    let rows: Rc<RefCell<Vec<PagedRow>>> = Rc::new(RefCell::new(Vec::new()));
    let more_row: Rc<RefCell<Option<gtk::ListBoxRow>>> = Rc::new(RefCell::new(None));
    let next: Rc<RefCell<Option<ChatMessageSearchOffset>>> = Rc::new(RefCell::new(None));
    let shown = Rc::new(Cell::new(0usize));
    let loading = Rc::new(Cell::new(false));
    // A drop-down changes value as the arrows move through it, so reaching
    // the eighth filter issues eight requests. The stamp makes a slow answer
    // for a filter the user has already left unable to overwrite the one on
    // screen — the same rule `chat_edit`'s username check follows.
    let generation = Rc::new(Cell::new(0u64));

    // Weak for the same reason as the members list: the chooser and the list
    // both own handlers that own this closure.
    let list_weak = list.downgrade();
    let chooser_weak = chooser.downgrade();
    let load = Rc::new({
        let session = Arc::clone(session);
        let announcer = announcer.clone();
        let status = status.clone();
        let list_weak = list_weak.clone();
        let chooser_weak = chooser_weak.clone();
        let rows = Rc::clone(&rows);
        let more_row = Rc::clone(&more_row);
        let next = Rc::clone(&next);
        let shown = Rc::clone(&shown);
        let loading = Rc::clone(&loading);
        let generation = Rc::clone(&generation);
        move |restart: bool| {
            let (Some(list), Some(chooser)) = (list_weak.upgrade(), chooser_weak.upgrade()) else {
                return;
            };
            if restart {
                generation.set(generation.get() + 1);
                clear_list(&list);
                rows.borrow_mut().clear();
                *more_row.borrow_mut() = None;
                *next.borrow_mut() = None;
                shown.set(0);
            } else if loading.get() {
                return;
            }
            let stamp = generation.get();
            let filter = MediaFilter::from_index(chooser.selected() as usize);
            loading.set(true);
            let session = Arc::clone(&session);
            let announcer = announcer.clone();
            let status = status.clone();
            let rows = Rc::clone(&rows);
            let more_row = Rc::clone(&more_row);
            let next = Rc::clone(&next);
            let shown = Rc::clone(&shown);
            let loading = Rc::clone(&loading);
            let generation = Rc::clone(&generation);
            glib::spawn_future_local(async move {
                let cursor = next.borrow().clone();
                let result = session
                    .chat_media(chat_id, filter, cursor.as_ref(), PAGE)
                    .await;
                if generation.get() != stamp {
                    // The user moved on; this answer is about a filter that
                    // is no longer on screen.
                    return;
                }
                loading.set(false);
                match result {
                    Ok(page) => {
                        // Only once the page has arrived: see the members
                        // loader for why.
                        take_more_row(&list, &rows, &more_row);
                        let now = now_unix();
                        for message in &page.messages {
                            let sender = session.store.sender_name(message);
                            let narration =
                                tg_summary::message_search_result_label(message, &sender, now);
                            append_row(&list, &narration, &narration, true);
                            rows.borrow_mut().push(PagedRow::Message(message.id));
                        }
                        shown.set(shown.get() + page.messages.len());
                        *next.borrow_mut() = page.next;
                        let capped = shown.get() >= MAX_ROWS;
                        let more = next.borrow().is_some() && !page.messages.is_empty();
                        if more && !capped {
                            *more_row.borrow_mut() =
                                Some(append_row(&list, "Load more", "Load more", true));
                            rows.borrow_mut().push(PagedRow::More);
                        }
                        let summary =
                            tg_summary::media_result_summary(filter, shown.get(), page.total_count);
                        status.set_label(&if capped && more {
                            format!("{summary}. This is as far as the list goes")
                        } else {
                            summary
                        });
                    }
                    Err(error) => {
                        tracing::warn!(%error, "loading shared media failed");
                        status.set_label("Shared media could not be loaded");
                        announcer.announce(
                            Class::Urgent,
                            &format!("Shared media could not be loaded: {error}"),
                        );
                    }
                }
            });
        }
    });

    {
        let load = Rc::clone(&load);
        chooser.connect_selected_notify(move |_| load(true));
    }
    {
        let rows = Rc::clone(&rows);
        let load = Rc::clone(&load);
        // Weak: the window owns this page, which owns the list, which owns
        // this handler.
        let window = window.downgrade();
        list.connect_row_activated(move |_, row| {
            let index = row.index().max(0) as usize;
            let action = {
                let rows = rows.borrow();
                match rows.get(index) {
                    Some(PagedRow::Message(id)) => Some(Activation::Open(*id)),
                    Some(PagedRow::More) => Some(Activation::More),
                    _ => None,
                }
            };
            match action {
                Some(Activation::Open(message_id)) => {
                    // The conversation is behind this window; jumping to a
                    // message means going back to it.
                    if let Some(window) = window.upgrade() {
                        window.close();
                    }
                    on_open_message(message_id);
                }
                Some(Activation::More) => load(false),
                _ => {}
            }
        });
    }
    let started = Cell::new(false);
    let reveal: Rc<dyn Fn()> = Rc::new(move || {
        if !started.replace(true) {
            load(true);
        }
    });
    (page.upcast(), reveal)
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
