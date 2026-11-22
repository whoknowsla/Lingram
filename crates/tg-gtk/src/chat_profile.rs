//! Conversation profile/details surface opened from the chat title.
//!
//! The profile is a set of tabs: the facts, who is in the chat, and what has
//! been sent in it. Which tabs exist is `tg_core::profile::profile_tabs` — a
//! tab that could only ever say "not available" is a tab stop that costs a
//! keystroke for nothing, so a channel that hides its members simply has no
//! Members tab.
//!
//! Two deliberate choices:
//!
//! - One Media tab with a filter chooser, rather than a tab per media kind
//!   with the empty ones hidden, which would make the tab list change shape
//!   between chats. The tab list is stable, and the kind is a value the user
//!   sets rather than a place they have to find.
//! - Rows that carry an identifier — a username, a phone number, an invite
//!   link — copy it on Enter. That is the only thing anyone does with them,
//!   and the row says so in its own name rather than leaving the keyboard
//!   promise unspoken.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use tg_core::actions::ChatAction;
use tg_core::contacts::{self, ContactAction};
use tg_core::events::{EventFilter, SemanticEvent};
use tg_core::localtime::now_unix;
use tg_core::profile::{profile_tabs, MediaFilter, ProfileTab};
use tg_core::types::{
    ChatId, ChatMemberStatus, ChatMessageSearchOffset, ChatProfile, MessageId, UserKind,
};
use tg_core::Session;
use tg_i18n::t;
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

/// What activating a row turned out to mean, resolved before the row list is
/// borrowed again.
enum Activation {
    Open(MessageId),
    More,
}

/// A row of the Media list that pages: either a real result or the trailing
/// "Load more" row, which is a row rather than a button so the list stays a
/// single tab stop.
enum PagedRow {
    /// A media result, which jumps the conversation to that message.
    Message(MessageId),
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
    // Opens a conversation with somebody named in this window — a member of
    // the group, reached from the Members tab. Distinct from
    // `on_chat_replaced`, which is about *this* chat becoming another one.
    on_open_chat: impl Fn(ChatId) + 'static,
    on_chat_replaced: impl Fn(ChatId) + 'static,
    on_close: impl Fn() + 'static,
) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(t!("profile-window-title", title = title))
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
    let status = gtk::Label::builder()
        .label(t!("profile-loading"))
        .xalign(0.0)
        .wrap(true)
        .build();
    status.set_accessible_role(gtk::AccessibleRole::Status);
    // The chat's avatar beside its name. Paint: the heading names the chat.
    let names = gtk::Box::new(gtk::Orientation::Vertical, 4);
    names.set_valign(gtk::Align::Center);
    names.set_hexpand(true);
    names.append(&heading);
    names.append(&status);
    let header = gtk::Box::new(gtk::Orientation::Horizontal, 14);
    header.set_margin_bottom(4);
    let chat = session.store.chat(chat_id);
    let avatar = crate::style::avatar(
        title,
        64,
        chat.as_ref().map_or_else(
            || tg_core::appearance::peer_color_of_chat_id(chat_id),
            tg_core::appearance::chat_color,
        ),
    );
    let my_id = session.store.my_id();
    if chat
        .as_ref()
        .and_then(|chat| chat.kind.peer_user_id())
        .is_some_and(|user_id| user_id != 0 && user_id == my_id)
    {
        crate::style::set_saved_avatar(&avatar);
    }
    header.append(&avatar);
    header.append(&names);
    root.append(&header);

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
        .label(t!("common-close"))
        .halign(gtk::Align::End)
        .build();
    root.append(&close);
    window.set_child(Some(&root));

    crate::widgets::close_on_click(&close, &window);
    // Set while one of this window's own confirmations is up: this Escape
    // runs in the capture phase, so without the guard the first Escape out of
    // a dialog would close the whole information window instead of the
    // question it was aimed at. A popover (the Media and Members filters, a
    // member's menu) is in this window's tree too, and its Escape is its own
    // (invariant 62).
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
            if key == gtk::gdk::Key::Escape
                && !dialog_open.get()
                && !focus::focus_is_inside_popover(&window)
            {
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
    // Copy confirmations, block outcomes and load failures are spoken while
    // the user is in this window (invariant 61).
    announcer.add_root(&window);
    window.present();

    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let on_chat_replaced: Rc<dyn Fn(ChatId)> = Rc::new(on_chat_replaced);
    let on_open_message: Rc<dyn Fn(MessageId)> = Rc::new(on_open_message);
    let on_open_chat: Rc<dyn Fn(ChatId)> = Rc::new(on_open_chat);
    glib::spawn_future_local(async move {
        let result = session.chat_profile(chat_id).await;
        // Closed while the profile loaded: nothing is left to build tabs
        // into, focus or announce from — the failure included, which would
        // otherwise be said about a window the user has already left.
        if !window.is_visible() {
            return;
        }
        match result {
            Ok(profile) => {
                let is_channel = profile.kind.is_channel();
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
                            Rc::clone(&on_open_chat),
                            Rc::clone(&dialog_open),
                        ),
                        ProfileTab::Members => {
                            // Built from the chat rather than from ids: the
                            // member menu needs this account's own standing
                            // and the chat's default permissions, neither of
                            // which the profile carries. Asked of TDLib when
                            // the store has not seen the chat: `profile_tabs`
                            // said this tab exists, and it must not vanish
                            // without a word.
                            let chat = match session.store.chat(chat_id) {
                                Some(chat) => Some(chat),
                                None => session
                                    .get_chat(chat_id)
                                    .await
                                    .inspect_err(|error| {
                                        tracing::warn!(
                                            %error,
                                            "the Members tab was left out: the chat could not be read"
                                        );
                                    })
                                    .ok(),
                            };
                            // The same question after this wait.
                            if !window.is_visible() {
                                return;
                            }
                            let Some(chat) = chat else {
                                continue;
                            };
                            let (page, reveal) = crate::members::build(
                                &session,
                                &announcer,
                                &switcher,
                                &close,
                                &window,
                                &chat,
                                Rc::clone(&on_open_chat),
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
                    tabs.add_titled(&page, Some(tab_id(tab)), &name);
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
                status.set_label(&t!("profile-loaded"));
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
                status.set_label(&t!("profile-load-failed"));
                announcer.announce(
                    Class::Urgent,
                    &t!("profile-load-failed-detail", error = error.to_string()),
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
        .css_classes(["card-list"])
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
        .label(t!("common-loading"))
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
    on_open_chat: Rc<dyn Fn(ChatId)>,
    dialog_open: Rc<Cell<bool>>,
) -> gtk::Widget {
    let page = gtk::Box::new(gtk::Orientation::Vertical, 8);
    let (list, scroller) = paged_list(
        &t!("profile-information-list"),
        &t!("profile-information-help"),
    );
    page.append(&scroller);

    // A chat reached from here — through a link in the bio or the linked
    // chat — opens in the conversation, and this window, which is about
    // another chat, closes first, the way the Members tab opens a member.
    let open_chat: Rc<dyn Fn(ChatId)> = {
        let window = window.downgrade();
        Rc::new(move |chat_id| {
            if let Some(window) = window.upgrade() {
                window.close();
            }
            on_open_chat(chat_id);
        })
    };
    let links = Rc::new(crate::link_open::LinkContext {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        window: window.downgrade(),
        dialog_open: Rc::clone(&dialog_open),
        open_chat: Rc::clone(&open_chat),
    });

    let rows: Rc<Vec<ProfileRow>> = Rc::new(tg_summary::chat_profile_rows(profile, now_unix()));
    for row in rows.iter() {
        if row.link.is_some() {
            // Built as a link, because Enter follows it.
            crate::widgets::append_compact_row(
                &list,
                &row.narration(),
                Some(gtk::AccessibleRole::Link),
                true,
            );
            continue;
        }
        crate::widgets::append_labelled_row(
            &list,
            &t!(
                "profile-row",
                name = row.name.as_str(),
                value = row.value.as_str()
            ),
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
            if let Some(link) = &entry.link {
                crate::link_open::follow(&links, link.action.clone());
                return;
            }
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
        .label(t!("profile-self-destruct-button"))
        .visible(false)
        .build();
    timer_button.update_property(&[gtk::accessible::Property::Description(&t!(
        "profile-self-destruct-help"
    ))]);
    let key_button = gtk::Button::builder()
        .label(t!("profile-encryption-key-button"))
        .visible(false)
        .build();
    key_button.update_property(&[gtk::accessible::Property::Description(&t!(
        "profile-encryption-key-help"
    ))]);
    let edit_button = gtk::Button::builder()
        .label(t!("profile-edit-button"))
        .visible(false)
        .build();
    // A channel's discussion group, or the channel a group discusses: the
    // other half of the same conversation, so it comes first.
    let (linked_label, linked_help) = if profile.kind.is_channel() {
        (
            t!("profile-open-discussion"),
            t!("profile-open-discussion-help"),
        )
    } else {
        (
            t!("profile-open-linked-channel"),
            t!("profile-open-linked-channel-help"),
        )
    };
    let linked_button = gtk::Button::builder()
        .label(linked_label)
        .visible(false)
        .build();
    linked_button.update_property(&[gtk::accessible::Property::Description(&linked_help)]);
    // Blocking is about the person, not the chat, so it sits with the other
    // things this window can do to them rather than among the facts above.
    let block_button = gtk::Button::builder()
        .label(ChatAction::Block { bot: false }.label())
        .visible(false)
        .build();
    // Recent actions is a moderator's view of this chat, so it sits with the
    // editor rather than with the things this window does to a person.
    let log_button = gtk::Button::builder()
        .label(t!("profile-recent-actions-button"))
        .visible(false)
        .build();
    log_button.update_property(&[gtk::accessible::Property::Description(&t!(
        "profile-recent-actions-help"
    ))]);
    // The people waiting to be let in, with how many there are: the count
    // is why the button is worth pressing.
    let join_requests_button = gtk::Button::builder().visible(false).build();
    join_requests_button.update_property(&[gtk::accessible::Property::Description(&t!(
        "profile-join-requests-help"
    ))]);

    // Reporting is about the chat, and it is the one control here that sends
    // something outside Telegram's own conversation, so it sits last.
    let report_button = gtk::Button::builder()
        .label(ChatAction::Report.label())
        .visible(false)
        .build();
    report_button.update_property(&[gtk::accessible::Property::Description(&t!(
        "profile-report-help"
    ))]);
    // The person's entry in the contacts, beside the other things this
    // window does to them.
    let contact = ContactButtons::new();
    actions.append(&linked_button);
    actions.append(&edit_button);
    actions.append(&log_button);
    actions.append(&join_requests_button);
    actions.append(&timer_button);
    actions.append(&key_button);
    actions.append(&contact.add);
    actions.append(&contact.edit);
    actions.append(&contact.share);
    actions.append(&contact.delete);
    actions.append(&block_button);
    actions.append(&report_button);
    page.append(&actions);

    // Every neighbour is held weakly, as in the media page below: the
    // switcher holds the stack that holds this page and its list, so a
    // strong edge from the list's own key handler back to it would be a
    // cycle that outlives the window.
    focus::make_single_tab_stop(
        &list,
        {
            let close = close.downgrade();
            // In the order the actions row shows them.
            let buttons = [
                linked_button.downgrade(),
                edit_button.downgrade(),
                log_button.downgrade(),
                join_requests_button.downgrade(),
                timer_button.downgrade(),
                key_button.downgrade(),
                contact.add.downgrade(),
                contact.edit.downgrade(),
                contact.share.downgrade(),
                contact.delete.downgrade(),
                block_button.downgrade(),
                report_button.downgrade(),
            ];
            move || {
                buttons
                    .iter()
                    .find_map(|button| button.upgrade().filter(|button| button.is_visible()))
                    .or_else(|| close.upgrade())
                    .map(Cast::upcast)
            }
        },
        {
            let switcher = switcher.downgrade();
            move || switcher.upgrade().map(Cast::upcast)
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
            timer_button.set_label(&t!("profile-auto-delete-button"));
            timer_button.update_property(&[gtk::accessible::Property::Description(&t!(
                "profile-auto-delete-help"
            ))]);
        }
        let session_timer = Arc::clone(session);
        let announcer_timer = announcer.clone();
        let window_timer = window.downgrade();
        let kind = profile.kind;
        let opened_with = profile.message_auto_delete_time;
        timer_button.connect_clicked(move |_| {
            let Some(window_timer) = window_timer.upgrade() else {
                return;
            };
            // Read at every press, not when the window opened: a timer set
            // from this button a moment ago — or from another device — is
            // the one the dialog has to start from. The reducer keeps the
            // store's copy current (`updateChatMessageAutoDeleteTime`).
            let seconds = session_timer
                .store
                .with_chat(chat_id, |chat| chat.message_auto_delete_time)
                .unwrap_or(opened_with);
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
    if profile.linked_chat_id != 0 {
        linked_button.set_visible(true);
        let session_linked = Arc::clone(session);
        let announcer_linked = announcer.clone();
        let linked_chat_id = profile.linked_chat_id;
        let open_linked = Rc::clone(&open_chat);
        let busy = Rc::new(Cell::new(false));
        linked_button.connect_clicked(move |_| {
            // One lookup at a time: a second press while TDLib answers would
            // open the chat twice.
            if busy.replace(true) {
                return;
            }
            let session = Arc::clone(&session_linked);
            let announcer = announcer_linked.clone();
            let open_linked = Rc::clone(&open_linked);
            let busy = Rc::clone(&busy);
            glib::spawn_future_local(async move {
                let result = session.openable_chat(linked_chat_id).await;
                busy.set(false);
                match result {
                    Ok(chat_id) => open_linked(chat_id),
                    Err(error) => announcer.announce(
                        Class::Urgent,
                        &t!("profile-linked-chat-failed", error = error.to_string()),
                    ),
                }
            });
        });
    }
    if profile.can_edit {
        let is_channel = profile.kind.is_channel();
        let label = &*tg_summary::chat_edit_title(is_channel);
        edit_button.set_label(label);
        edit_button.update_property(&[
            gtk::accessible::Property::Label(label),
            gtk::accessible::Property::Description(&t!("profile-edit-help")),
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
    if profile.can_read_event_log {
        log_button.set_visible(true);
        let session_log = Arc::clone(session);
        let announcer_log = announcer.clone();
        let window_log = window.downgrade();
        let title = tg_summary::profile_display_title(profile);
        let supergroup_id = profile.supergroup_id;
        let dialog_open_log = Rc::clone(&dialog_open);
        let open_from_log = Rc::clone(&open_chat);
        log_button.connect_clicked(move |_| {
            let Some(window_log) = window_log.upgrade() else {
                return;
            };
            // As the block button does: one of this window's dialogs at a
            // time, or the first to close would clear the flag under the
            // other.
            if dialog_open_log.get() {
                return;
            }
            dialog_open_log.set(true);
            let closing = Rc::clone(&dialog_open_log);
            crate::event_log::present(
                &session_log,
                &announcer_log,
                &window_log,
                chat_id,
                supergroup_id,
                &title,
                Rc::clone(&open_from_log),
                Rc::new(move || closing.set(false)),
            );
        });
    }
    if profile.offers_join_requests() {
        wire_join_requests(
            session,
            announcer,
            window,
            &join_requests_button,
            chat_id,
            &tg_summary::profile_display_title(profile),
            profile.pending_join_requests,
            Rc::clone(&dialog_open),
        );
    }
    if profile.can_report {
        report_button.set_visible(true);
        let session_report = Arc::clone(session);
        let announcer_report = announcer.clone();
        let window_report = window.downgrade();
        let title = tg_summary::profile_display_title(profile);
        let kind = profile.kind;
        let dialog_open_report = Rc::clone(&dialog_open);
        report_button.connect_clicked(move |_| {
            let Some(window_report) = window_report.upgrade() else {
                return;
            };
            // The report walk asks its first question before any window is
            // up, and the button stays live meanwhile: without this a second
            // press started a second walk sharing the one flag.
            if dialog_open_report.get() {
                return;
            }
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
    if let Some(user_id) = profile
        .kind
        .peer_user_id()
        .filter(|id| *id != 0 && !profile.is_saved_messages)
    {
        contact.wire(session, announcer, window, user_id, &actions);
    }
    actions.set_visible(
        linked_button.is_visible()
            || edit_button.is_visible()
            || timer_button.is_visible()
            || key_button.is_visible()
            || contact.any_visible()
            || block_button.is_visible()
            || log_button.is_visible()
            || join_requests_button.is_visible()
            || report_button.is_visible(),
    );
    page.upcast()
}

/// The person's contact controls. Which of them show is read from the store
/// whenever the person changes, so adding or deleting the contact from here,
/// or from another device, turns Add into Edit and back while the window is
/// open.
struct ContactButtons {
    add: gtk::Button,
    edit: gtk::Button,
    share: gtk::Button,
    delete: gtk::Button,
}

impl ContactButtons {
    fn new() -> ContactButtons {
        let button = |label: String, help: String| {
            let button = gtk::Button::builder().label(label).visible(false).build();
            button.update_property(&[gtk::accessible::Property::Description(&help)]);
            button
        };
        ContactButtons {
            add: button(
                t!("core-action-bar-add-contact"),
                t!("profile-add-contact-help"),
            ),
            edit: button(ContactAction::Edit.label(), t!("profile-edit-contact-help")),
            share: button(
                ContactAction::Share.label(),
                t!("profile-share-contact-help"),
            ),
            delete: button(
                ContactAction::Delete.label(),
                t!("profile-delete-contact-help"),
            ),
        }
    }

    fn any_visible(&self) -> bool {
        [&self.add, &self.edit, &self.share, &self.delete]
            .iter()
            .any(|button| button.is_visible())
    }

    fn wire(
        &self,
        session: &Arc<Session>,
        announcer: &Announcer,
        window: &gtk::Window,
        user_id: tg_core::types::UserId,
        actions: &gtk::Box,
    ) {
        // Held weakly everywhere: the window owns these buttons.
        let buttons = [
            self.add.downgrade(),
            self.edit.downgrade(),
            self.share.downgrade(),
            self.delete.downgrade(),
        ];
        let actions = actions.downgrade();
        let show = {
            let session = Arc::clone(session);
            let buttons = buttons.clone();
            move || {
                let [Some(add), Some(edit), Some(share), Some(delete)] =
                    buttons.each_ref().map(|button| button.upgrade())
                else {
                    return;
                };
                let my_id = session.store.my_id();
                let user = session.store.user(user_id);
                // The window's focus, not the active one's: the change
                // usually arrives while the contact form or the question
                // over this window is the active window.
                let had_focus = [&add, &edit, &delete].iter().any(|b| b.is_focus());
                let is_contact = user.as_ref().is_some_and(|u| contacts::can_edit(u, my_id));
                add.set_visible(user.as_ref().is_some_and(|u| contacts::can_add(u, my_id)));
                edit.set_visible(is_contact);
                delete.set_visible(is_contact);
                share.set_visible(user.as_ref().is_some_and(contacts::can_share));
                if let Some(actions) = actions.upgrade() {
                    if add.is_visible() || edit.is_visible() || share.is_visible() {
                        actions.set_visible(true);
                    }
                }
                // The button pressed may just have been hidden by its own
                // success: focus goes to the one that took its place.
                if had_focus && ![&add, &edit, &delete].iter().any(|b| b.is_focus()) {
                    if is_contact {
                        edit.grab_focus();
                    } else {
                        add.grab_focus();
                    }
                }
            }
        };
        // Subscribed before the first drawing: a change between the two
        // arrives as an event and is drawn over it.
        let mut events = session.subscribe(EventFilter::Users);
        show();
        let show_on_change = show.clone();
        let following = glib::spawn_future_local(async move {
            while let Some(event) = events.recv().await {
                if event == (SemanticEvent::UserUpdated { user_id }) {
                    show_on_change();
                }
            }
        });
        // The subscription goes with the window, not with the next change
        // after it.
        window.connect_destroy(move |_| following.abort());

        for button in [&self.add, &self.edit] {
            let session = Arc::clone(session);
            let announcer = announcer.clone();
            let window = window.downgrade();
            button.connect_clicked(move |_| {
                let (Some(window), Some(user)) = (window.upgrade(), session.store.user(user_id))
                else {
                    return;
                };
                crate::contact_form::present_edit(&session, &announcer, &window, user, || {});
            });
        }
        {
            let session = Arc::clone(session);
            let announcer = announcer.clone();
            let window = window.downgrade();
            self.share.connect_clicked(move |_| {
                let (Some(window), Some(user)) = (window.upgrade(), session.store.user(user_id))
                else {
                    return;
                };
                crate::forward::present_contact(&session, &announcer, &window, user);
            });
        }
        {
            let session = Arc::clone(session);
            let announcer = announcer.clone();
            let window = window.downgrade();
            self.delete.connect_clicked(move |_| {
                let (Some(window), Some(user)) = (window.upgrade(), session.store.user(user_id))
                else {
                    return;
                };
                crate::contact_form::confirm_delete(&session, &announcer, &window, &user, |_| {});
            });
        }
    }
}

/// The profile's join requests button. Its name carries how many people are
/// waiting, read again from TDLib when the list closes, so it never goes on
/// claiming people the list has just let in.
#[allow(clippy::too_many_arguments)]
fn wire_join_requests(
    session: &Arc<Session>,
    announcer: &Announcer,
    window: &gtk::Window,
    button: &gtk::Button,
    chat_id: ChatId,
    title: &str,
    pending: i64,
    dialog_open: Rc<Cell<bool>>,
) {
    let set_count = |button: &gtk::Button, count: i64| {
        let label = t!("profile-join-requests", count = count);
        button.set_label(&label);
        button.update_property(&[gtk::accessible::Property::Label(&label)]);
    };
    set_count(button, pending);
    button.set_visible(true);
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let window = window.downgrade();
    let title = title.to_owned();
    button.connect_clicked(move |button| {
        let Some(parent) = window.upgrade() else {
            return;
        };
        // One of this window's dialogs at a time, as Recent actions does.
        if dialog_open.get() {
            return;
        }
        dialog_open.set(true);
        // Whether a ban is offered is this account's standing now.
        let my_status = session
            .store
            .chat(chat_id)
            .and_then(|chat| session.store.member_status(&chat))
            .unwrap_or(ChatMemberStatus::Member);
        let closing = Rc::clone(&dialog_open);
        let recount = Arc::clone(&session);
        let button = button.downgrade();
        crate::join_requests::present(
            &session,
            &announcer,
            &parent,
            chat_id,
            &title,
            my_status,
            Rc::new(move || {
                closing.set(false);
                let recount = Arc::clone(&recount);
                let button = button.clone();
                glib::spawn_future_local(async move {
                    if let (Ok(count), Some(button)) = (
                        recount.pending_join_requests(chat_id).await,
                        button.upgrade(),
                    ) {
                        set_count(&button, count);
                    }
                });
            }),
        );
    });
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
    // The button is passed in rather than captured: the label is applied
    // from the button's own handler, and a button holding a closure that
    // holds the button would never be freed.
    let apply_label = {
        let blocked = Rc::clone(&blocked);
        move |button: &gtk::Button| {
            let label = if blocked.get() {
                ChatAction::Unblock { bot }.label()
            } else {
                ChatAction::Block { bot }.label()
            };
            button.set_label(&label);
            button.update_property(&[
                gtk::accessible::Property::Label(&label),
                // A bot is neither called nor told when you are online, so
                // it is not promised either — the confirmation and the
                // conversation's own button describe a bot the same way.
                gtk::accessible::Property::Description(&match (blocked.get(), bot) {
                    (true, false) => t!("profile-unblock-person-help"),
                    (true, true) => t!("profile-unblock-bot-help"),
                    (false, false) => t!("profile-block-person-help"),
                    (false, true) => t!("profile-block-bot-help"),
                }),
            ]);
        }
    };
    apply_label(button);
    button.set_visible(true);

    // From the click until the server's answer has been handled — the
    // question *and* the request. Set here, synchronously: the dialog only
    // appears on a later turn of the main loop, and a second press before
    // then, or while the request is out with `blocked` still the old value,
    // would ask the same question again and send the same write twice.
    let busy = Rc::new(Cell::new(false));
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
        if dialog_open.get() || busy.get() {
            return;
        }
        busy.set(true);
        // The dialog owns Escape while it is up; this window's own
        // capture-phase handler would otherwise close it outright.
        dialog_open.set(true);
        let blocking = !blocked.get();
        let dialog = adw::AlertDialog::new(
            Some(&tg_summary::block_confirmation_heading(&title, blocking)),
            Some(&tg_summary::block_confirmation_body(&title, blocking, bot)),
        );
        let confirm = if blocking { "block" } else { "unblock" };
        dialog.add_response("cancel", &t!("common-cancel"));
        dialog.add_response(
            confirm,
            &if blocking {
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
        let busy = Rc::clone(&busy);
        glib::spawn_future_local(async move {
            let answer = dialog.choose_future(Some(&window)).await;
            dialog_open.set(false);
            if answer != confirm {
                busy.set(false);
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
            busy.set(false);
            // The button stays where the user left it either way: only its
            // label changes, so focus never has to be rescued.
            button.grab_focus();
            match result {
                Ok(()) => {
                    blocked.set(blocking);
                    apply_label(&button);
                    announcer.announce(
                        Class::Info,
                        &tg_summary::block_announcement(&title, blocking),
                    );
                }
                // The label still says what the server believes, because it
                // was never changed.
                Err(error) => announcer.announce(
                    Class::Urgent,
                    &t!("profile-block-failed", error = error.to_string()),
                ),
            }
        });
    });
}

// ---------------------------------------------------------------------------
// Members
// ---------------------------------------------------------------------------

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
    let labels: gtk::StringList = MediaFilter::ALL
        .iter()
        .map(|filter| tg_summary::media_filter_label(*filter))
        .collect();
    let chooser = gtk::DropDown::builder().model(&labels).selected(0).build();
    // Not `Presentation`: that role removes the node from the accessibility
    // tree entirely, and the `labelled-by` below would then name the
    // drop-down after something that is not there. `settings::choice_row`
    // and `chat_create::labelled` both point the relation at a real label
    // for the same reason.
    let caption = gtk::Label::builder()
        .label(t!("profile-media-show"))
        .xalign(0.0)
        .build();
    chooser.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
        caption.upcast_ref()
    ])]);
    chooser.update_property(&[gtk::accessible::Property::Description(&t!(
        "profile-media-filter-help"
    ))]);
    let chooser_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    chooser_row.append(&caption);
    chooser_row.append(&chooser);
    page.append(&chooser_row);

    let (list, scroller) = paged_list(&t!("profile-media-list"), &t!("profile-media-help"));
    page.append(&scroller);
    // Each neighbour is held weakly. The list and the chooser name each
    // other, and two siblings holding each other strongly from their own key
    // handlers would never be freed (`settings::shortcuts` draws the same
    // line); the switcher holds the stack that holds both.
    focus::make_single_tab_stop(
        &list,
        {
            let close = close.downgrade();
            move || close.upgrade().map(Cast::upcast)
        },
        {
            let chooser = chooser.downgrade();
            move || chooser.upgrade().map(Cast::upcast)
        },
    );
    focus::make_single_tab_stop(
        &chooser,
        {
            let list = list.downgrade();
            let close = close.downgrade();
            // Never aim a tab stop at an empty list. `focus::list_focus_widget`
            // falls back to the `ListBox` itself when it has no rows, and
            // focusing the box rather than a row is exactly what the project
            // forbids: there is no cursor row, so the arrows have nothing to
            // move from. A filter with no matches — or one still loading —
            // therefore hands Tab straight to Close.
            move || match list.upgrade().filter(|list| list.row_at_index(0).is_some()) {
                Some(list) => Some(focus::list_focus_widget(&list)),
                None => close.upgrade().map(Cast::upcast),
            }
        },
        {
            let switcher = switcher.downgrade();
            move || switcher.upgrade().map(Cast::upcast)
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
    // The row to focus once the page in flight is drawn: "Load more" removes
    // the row the user activated it from, and focus left there is lost.
    let resume: Rc<Cell<Option<usize>>> = Rc::new(Cell::new(None));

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
        let resume = Rc::clone(&resume);
        move |restart: bool| {
            let (Some(list), Some(chooser)) = (list_weak.upgrade(), chooser_weak.upgrade()) else {
                return;
            };
            if restart {
                // A new filter keeps focus on the chooser that changed it.
                resume.set(None);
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
            let Some(filter) = MediaFilter::from_index(chooser.selected() as usize) else {
                // Nothing selected: put the chooser back on its first entry,
                // whose own change starts the search it then shows.
                chooser.set_selected(0);
                return;
            };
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
            let resume = Rc::clone(&resume);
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
                        // Clamped before anything is drawn, so the cap is the
                        // list's bound: TDLib's pages run short, and a page
                        // appended whole to a list just under the cap would
                        // carry it most of a page past it.
                        let room = MAX_ROWS.saturating_sub(shown.get());
                        let kept = page.messages.len().min(room);
                        for message in &page.messages[..kept] {
                            let sender = session.store.sender_name(message);
                            let narration =
                                tg_summary::message_search_result_label(message, &sender, now);
                            crate::widgets::append_labelled_row(
                                &list, &narration, &narration, true,
                            );
                            rows.borrow_mut().push(PagedRow::Message(message.id));
                        }
                        shown.set(shown.get() + kept);
                        *next.borrow_mut() = page.next;
                        let capped = shown.get() >= MAX_ROWS;
                        // Messages left out by the clamp are more, as much as
                        // a further page would be.
                        let more = kept < page.messages.len()
                            || (next.borrow().is_some() && !page.messages.is_empty());
                        if more && !capped {
                            let more_label = t!("profile-load-more");
                            *more_row.borrow_mut() = Some(crate::widgets::append_labelled_row(
                                &list,
                                &more_label,
                                &more_label,
                                true,
                            ));
                            rows.borrow_mut().push(PagedRow::More);
                        }
                        if let Some(index) = resume.take() {
                            let count = rows.borrow().len();
                            if count > 0 {
                                if let Some(row) = list.row_at_index(index.min(count - 1) as i32) {
                                    row.grab_focus();
                                }
                            }
                        }
                        let summary =
                            tg_summary::media_result_summary(filter, shown.get(), page.total_count);
                        status.set_label(&if capped && more {
                            t!("profile-media-truncated", summary = summary)
                        } else {
                            summary
                        });
                    }
                    Err(error) => {
                        tracing::warn!(%error, "loading shared media failed");
                        status.set_label(&t!("profile-media-load-failed"));
                        announcer.announce(
                            Class::Urgent,
                            &t!(
                                "profile-media-load-failed-detail",
                                error = error.to_string()
                            ),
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
        let resume = Rc::clone(&resume);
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
                Some(Activation::More) => {
                    resume.set(Some(index));
                    load(false);
                }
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
