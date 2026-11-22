//! Recent actions: the chat's own event log.
//!
//! TDLib returns a page of `chatEvent`s newest first and pages it by *event
//! id* rather than by offset, so a log that grows while it is being read
//! neither skips nor repeats an entry. That is the whole reason this list
//! does not reuse the profile's offset-paged helper.
//!
//! Three things shape the surface:
//!
//! - **One row is one sentence.** `tg_summary::chat_event_sentence` composes
//!   it — who did it, what they did, to whom, and what the message was — and
//!   the row is a single accessible node carrying that string. A log is read
//!   by arrowing down it, and a row that needed two nodes to be understood
//!   would double the reading.
//! - **Names are resolved before the sentence is built.** An event carries
//!   ids, not names, so each page resolves the actor and the second person
//!   through the store, falling back to `getUser` — and to "Someone" when
//!   even that fails, because a line that says nothing is worse than one that
//!   says a person it could not name.
//! - **A line's menu acts on the person who did it.** The member is read
//!   from the server when the menu is asked for (`getChatMember`), and the
//!   menu is the Members tab's (`moderation::member_menu`), with the same
//!   editors behind it. A message the aggressive anti-spam filter deleted is
//!   also the sole entry point for `reportSupergroupAntiSpamFalsePositive`,
//!   so those lines — and only those — offer it first.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use tg_core::localtime::now_unix;
use tg_core::types::{
    ChatEvent, ChatEventAction, ChatEventLogFilters, ChatId, ChatMemberEntry, MessageSender, UserId,
};
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::focus::wire_escape;
use crate::menu::{Anchor, MenuItem, MenuLine};
use crate::widgets::append_narration_row as append_row;
use crate::{focus, menu};

/// How many events one request asks for. TDLib caps this at 100.
const PAGE: i64 = 50;
/// The cap the profile's paged lists use, for the same reason: a bounded
/// accessibility tree.
const MAX_ROWS: usize = 500;
/// How long typing in the search box has to pause before the log is asked
/// again; the same wait as the other searches that go to the server.
const SEARCH_DEBOUNCE_MS: u64 = 300;

/// One switchable kind of event, in the order the filter list shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EventFilterFlag {
    MessageEdits,
    MessageDeletions,
    MessagePins,
    MemberJoins,
    MemberLeaves,
    MemberInvites,
    MemberPromotions,
    MemberRestrictions,
    MemberTagChanges,
    InfoChanges,
    SettingChanges,
    InviteLinkChanges,
    VideoChatChanges,
    ForumChanges,
    SubscriptionExtensions,
}

const FILTER_FLAGS: [EventFilterFlag; 15] = [
    EventFilterFlag::MemberRestrictions,
    EventFilterFlag::MemberPromotions,
    EventFilterFlag::MemberJoins,
    EventFilterFlag::MemberInvites,
    EventFilterFlag::MemberLeaves,
    EventFilterFlag::MemberTagChanges,
    EventFilterFlag::MessageDeletions,
    EventFilterFlag::MessageEdits,
    EventFilterFlag::MessagePins,
    EventFilterFlag::InfoChanges,
    EventFilterFlag::SettingChanges,
    EventFilterFlag::InviteLinkChanges,
    EventFilterFlag::VideoChatChanges,
    EventFilterFlag::ForumChanges,
    EventFilterFlag::SubscriptionExtensions,
];

impl EventFilterFlag {
    fn label(self) -> String {
        match self {
            EventFilterFlag::MessageEdits => t!("event-log-kind-edits"),
            EventFilterFlag::MessageDeletions => t!("event-log-kind-deletions"),
            EventFilterFlag::MessagePins => t!("event-log-kind-pins"),
            EventFilterFlag::MemberJoins => t!("event-log-kind-joins"),
            EventFilterFlag::MemberLeaves => t!("event-log-kind-leaves"),
            EventFilterFlag::MemberInvites => t!("event-log-kind-invites"),
            EventFilterFlag::MemberPromotions => t!("event-log-kind-promotions"),
            EventFilterFlag::MemberRestrictions => t!("event-log-kind-restrictions"),
            EventFilterFlag::MemberTagChanges => t!("event-log-kind-tags"),
            EventFilterFlag::InfoChanges => t!("event-log-kind-info"),
            EventFilterFlag::SettingChanges => t!("event-log-kind-settings"),
            EventFilterFlag::InviteLinkChanges => t!("event-log-kind-invite-links"),
            EventFilterFlag::VideoChatChanges => t!("event-log-kind-video-chats"),
            EventFilterFlag::ForumChanges => t!("event-log-kind-topics"),
            EventFilterFlag::SubscriptionExtensions => t!("event-log-kind-subscriptions"),
        }
    }

    /// The one place a flag is tied to its field. TDLib's filters are a flat
    /// struct of bools with no accessor; both reading and writing go through
    /// this, so the two cannot drift apart.
    fn field(self, filters: &mut ChatEventLogFilters) -> &mut bool {
        match self {
            EventFilterFlag::MessageEdits => &mut filters.message_edits,
            EventFilterFlag::MessageDeletions => &mut filters.message_deletions,
            EventFilterFlag::MessagePins => &mut filters.message_pins,
            EventFilterFlag::MemberJoins => &mut filters.member_joins,
            EventFilterFlag::MemberLeaves => &mut filters.member_leaves,
            EventFilterFlag::MemberInvites => &mut filters.member_invites,
            EventFilterFlag::MemberPromotions => &mut filters.member_promotions,
            EventFilterFlag::MemberRestrictions => &mut filters.member_restrictions,
            EventFilterFlag::MemberTagChanges => &mut filters.member_tag_changes,
            EventFilterFlag::InfoChanges => &mut filters.info_changes,
            EventFilterFlag::SettingChanges => &mut filters.setting_changes,
            EventFilterFlag::InviteLinkChanges => &mut filters.invite_link_changes,
            EventFilterFlag::VideoChatChanges => &mut filters.video_chat_changes,
            EventFilterFlag::ForumChanges => &mut filters.forum_changes,
            EventFilterFlag::SubscriptionExtensions => &mut filters.subscription_extensions,
        }
    }

    fn set(self, filters: &mut ChatEventLogFilters, value: bool) {
        *self.field(filters) = value;
    }

    fn is_set(self, filters: ChatEventLogFilters) -> bool {
        let mut filters = filters;
        *self.field(&mut filters)
    }
}

struct Row {
    /// The supergroup message this row's event deleted, when the anti-spam
    /// filter deleted it and Telegram will take a correction.
    anti_spam_message: Option<i64>,
    /// Who did what the row records, whom the row's menu acts on.
    member: Option<MessageSender>,
    /// Kept so the "Load more" row can be told apart without a second list.
    is_more: bool,
}

/// Owned by the log window's close-request handler, so it lives exactly as
/// long as the window. Everything else that reaches it from the window's own
/// widgets — their signal handlers — holds it weakly, and it holds the window
/// weakly: the widgets it does hold strongly would otherwise keep the
/// handlers, the handlers it, and it them, long after the window closed.
struct Controller {
    session: Arc<Session>,
    announcer: Announcer,
    /// Only the parent the filter window is put over.
    window: glib::WeakRef<gtk::Window>,
    chat_id: ChatId,
    supergroup_id: i64,
    list: gtk::ListBox,
    status: gtk::Label,
    search: gtk::SearchEntry,
    /// Where focus goes when the first page lands with nothing in it.
    close: gtk::Button,
    rows: RefCell<Vec<Row>>,
    more_row: RefCell<Option<gtk::ListBoxRow>>,
    /// Which kinds to show, or `None` for every kind. TDLib wants **null**
    /// for "all types"; an all-false filter object asks for none of them and
    /// comes back empty, which is not the same request at all.
    filters: Cell<Option<ChatEventLogFilters>>,
    /// Whose actions to show; empty means everyone's.
    user_ids: RefCell<Vec<UserId>>,
    /// The id the next page starts from; 0 for the first.
    from_event_id: Cell<i64>,
    shown: Cell<usize>,
    exhausted: Cell<bool>,
    loading: Cell<bool>,
    /// A load asked for while another was in flight. The one in the air
    /// cannot be cancelled, so it starts this one when it lands.
    pending: Cell<bool>,
    generation: Cell<u64>,
    /// The reload waiting for typing in the search box to stop.
    search_timer: RefCell<Option<glib::SourceId>>,
    /// The row to focus once the page in flight is drawn. "Load older
    /// actions" removes the row it was activated from, and focus left on a
    /// removed row is focus nowhere. The first page is asked for with 0: put
    /// on the list while it is still empty, focus would rest on the bare list
    /// box, and the first arrow would leave the list instead of reading an
    /// action.
    resume: Cell<Option<usize>>,
    /// A line's menu is waiting for the member it is about to be read; a
    /// second Menu press meanwhile would open a second menu.
    menu_pending: Cell<bool>,
    /// Opens a member's chat in the conversation, closing the windows this
    /// one sits over.
    on_open_chat: Rc<dyn Fn(ChatId)>,
}

/// Opens the log. `on_open_chat` opens a member's chat in the
/// conversation, for the Open chat entry of a line's menu.
#[allow(clippy::too_many_arguments)]
pub fn present(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    chat_id: ChatId,
    supergroup_id: i64,
    chat_title: &str,
    on_open_chat: Rc<dyn Fn(ChatId)>,
    on_close: Rc<dyn Fn()>,
) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(t!("event-log-title"))
        .default_width(640)
        .default_height(600)
        .build();
    window.update_property(&[gtk::accessible::Property::Modal(true)]);

    let content = crate::widgets::dialog_content(10);
    content.append(
        &gtk::Label::builder()
            .label(t!("event-log-heading", chat = chat_title))
            .wrap(true)
            .xalign(0.0)
            .css_classes(["title-3"])
            .accessible_role(gtk::AccessibleRole::Heading)
            .build(),
    );
    content.append(
        &gtk::Label::builder()
            .label(t!("event-log-intro"))
            .wrap(true)
            .xalign(0.0)
            .build(),
    );

    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some(&t!("event-log-search-placeholder")));
    let search_label = gtk::Label::builder()
        .label(t!("common-search"))
        .xalign(0.0)
        .build();
    search.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
        search_label.upcast_ref()
    ])]);
    let search_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    search_row.append(&search_label);
    search.set_hexpand(true);
    search_row.append(&search);
    let filters_button = gtk::Button::with_label(&t!("event-log-filters-button"));
    search_row.append(&filters_button);
    content.append(&search_row);

    let status = crate::widgets::status_label(t!("common-loading"));
    content.append(&status);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["card-list"])
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label(&t!("event-log-title")),
        gtk::accessible::Property::Description(&t!("event-log-list-help")),
    ]);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .vexpand(true)
        .build();
    content.append(&scroller);

    let close = gtk::Button::with_label(&t!("common-close"));
    close.set_halign(gtk::Align::End);
    content.append(&close);
    window.set_child(Some(&content));

    let controller = Rc::new(Controller {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        window: window.downgrade(),
        chat_id,
        supergroup_id,
        list: list.clone(),
        status,
        search: search.clone(),
        close: close.clone(),
        rows: RefCell::new(Vec::new()),
        more_row: RefCell::new(None),
        filters: Cell::new(None),
        user_ids: RefCell::new(Vec::new()),
        from_event_id: Cell::new(0),
        shown: Cell::new(0),
        exhausted: Cell::new(false),
        loading: Cell::new(false),
        pending: Cell::new(false),
        generation: Cell::new(0),
        search_timer: RefCell::new(None),
        resume: Cell::new(Some(0)),
        menu_pending: Cell::new(false),
        on_open_chat,
    });

    focus::make_single_tab_stop(
        &list,
        {
            let close = close.clone();
            move || Some(close.clone().upcast())
        },
        {
            let filters_button = filters_button.clone();
            move || Some(filters_button.clone().upcast())
        },
    );
    focus::ignore_horizontal_arrows(&list);

    list.connect_row_activated({
        let controller = Rc::downgrade(&controller);
        move |_, row| {
            let Some(controller) = controller.upgrade() else {
                return;
            };
            let index = row.index().max(0) as usize;
            let is_more = controller
                .rows
                .borrow()
                .get(index)
                .is_some_and(|row| row.is_more);
            if is_more {
                controller.resume.set(Some(index));
                load(&controller);
            }
        }
    });

    // Every reload empties the list and asks TDLib again, so it waits for
    // the typing to stop, as the other searches against the server do.
    search.connect_search_changed({
        let controller = Rc::downgrade(&controller);
        move |_| {
            if let Some(controller) = controller.upgrade() {
                // Somebody typing is in the search box, and the page that
                // lands meanwhile must not pull them out of it.
                controller.resume.set(None);
                crate::timers::debounce(
                    &controller,
                    |controller| &controller.search_timer,
                    Duration::from_millis(SEARCH_DEBOUNCE_MS),
                    reload,
                );
            }
        }
    });
    filters_button.connect_clicked({
        let controller = Rc::downgrade(&controller);
        move |_| {
            if let Some(controller) = controller.upgrade() {
                present_filters(&controller);
            }
        }
    });
    crate::widgets::close_on_click(&close, &window);

    wire_context_menu(&controller);
    wire_escape(&window);
    window.connect_close_request({
        let controller = Rc::clone(&controller);
        move |_| {
            // A search still waiting to run would ask TDLib for a log nobody
            // is reading.
            if let Some(pending) = controller.search_timer.borrow_mut().take() {
                pending.remove();
            }
            on_close();
            glib::Propagation::Proceed
        }
    });
    // "Not spam", a member's read failing and the Menu key finding nothing
    // are said while the user is in this window (invariant 61).
    announcer.add_root(&window);
    window.present();
    // Focus goes to the first action once the first page is in (`resume`).
    load(&controller);
}

fn reload(controller: &Rc<Controller>) {
    // This reload reads the search box as it is now, which is what a pending
    // debounced one would have done.
    if let Some(pending) = controller.search_timer.borrow_mut().take() {
        pending.remove();
    }
    controller.resume.set(None);
    controller.from_event_id.set(0);
    controller.shown.set(0);
    controller.exhausted.set(false);
    controller.rows.borrow_mut().clear();
    controller.more_row.replace(None);
    while let Some(row) = controller.list.first_child() {
        controller.list.remove(&row);
    }
    controller.status.set_label(&t!("common-loading"));
    load(controller);
}

fn load(controller: &Rc<Controller>) {
    // The generation moves *first*, so a request already in flight is stale
    // from this moment. Bumping it after the busy check below would leave the
    // old request current, and its answer would repopulate the list with
    // results for a query or filter the user has left.
    let generation = controller.generation.get() + 1;
    controller.generation.set(generation);
    if controller.exhausted.get() {
        return;
    }
    if controller.loading.get() {
        // Something is already in the air. Its answer is stale now, and it
        // starts the replacement itself when it lands.
        controller.pending.set(true);
        return;
    }
    controller.loading.set(true);
    let query = controller.search.text().to_string();
    let from = controller.from_event_id.get();
    let filters = controller.filters.get();
    let user_ids = controller.user_ids.borrow().clone();
    let controller = Rc::clone(controller);
    glib::spawn_future_local(async move {
        let result = controller
            .session
            .chat_event_log(controller.chat_id, &query, from, PAGE, filters, &user_ids)
            .await;
        controller.loading.set(false);
        // The query or the filters moved on while this was in flight: this
        // answer describes a log nobody is looking at.
        if controller.generation.get() != generation {
            if controller.pending.replace(false) {
                load(&controller);
            }
            return;
        }
        controller.pending.set(false);
        let events = match result {
            Ok(events) => events,
            Err(error) => {
                tracing::warn!(%error, "loading the chat event log failed");
                // The place to return to belonged to this request. Kept, it
                // would move focus when some later page landed.
                controller.resume.set(None);
                controller.status.set_label(&t!("event-log-load-failed"));
                controller.announcer.announce(
                    Class::Urgent,
                    &t!("event-log-load-failed-detail", error = error.to_string()),
                );
                // "Load older actions" stays where it was and asks again. A
                // first page that failed has no such row, and without one
                // the only way to retry would be to change the search or
                // reopen the window — so the list offers one.
                if controller.more_row.borrow().is_none() {
                    let row = append_row(&controller.list, &t!("common-try-again"));
                    *controller.more_row.borrow_mut() = Some(row);
                    controller.rows.borrow_mut().push(Row {
                        anti_spam_message: None,
                        member: None,
                        is_more: true,
                    });
                }
                return;
            }
        };
        if let Some(row) = controller.more_row.borrow_mut().take() {
            controller.list.remove(&row);
            controller.rows.borrow_mut().pop();
        }
        // Names are resolved once per page rather than once per row: a page
        // of fifty events from three administrators is three lookups.
        let names = resolve_names(&controller, &events).await;
        if controller.generation.get() != generation {
            if controller.pending.replace(false) {
                load(&controller);
            }
            return;
        }
        for event in &events {
            append_event(&controller, event, &names);
        }
        controller.shown.set(controller.shown.get() + events.len());
        if let Some(last) = events.last() {
            controller.from_event_id.set(last.id);
        }
        // TDLib signals the end of the log by returning nothing, not by a
        // flag, so a short page is not the end — an empty one is.
        let capped = controller.shown.get() >= MAX_ROWS;
        if events.is_empty() {
            controller.exhausted.set(true);
        } else if !capped {
            let row = append_row(&controller.list, &t!("event-log-load-older"));
            *controller.more_row.borrow_mut() = Some(row);
            controller.rows.borrow_mut().push(Row {
                anti_spam_message: None,
                member: None,
                is_more: true,
            });
        }
        controller.status.set_label(&summary(&controller, capped));
        if let Some(index) = controller.resume.take() {
            let count = controller.rows.borrow().len();
            match count
                .checked_sub(1)
                .and_then(|last| controller.list.row_at_index(index.min(last) as i32))
            {
                Some(row) => {
                    controller.list.select_row(Some(&row));
                    row.grab_focus();
                }
                // A log with nothing in it: the status line says so, and the
                // keyboard rests on Close rather than on an empty list.
                None => {
                    controller.close.grab_focus();
                }
            }
        }
    });
}

fn summary(controller: &Rc<Controller>, capped: bool) -> String {
    let filtered = !controller.search.text().is_empty()
        || controller.filters.get().is_some()
        || !controller.user_ids.borrow().is_empty();
    summary_text(controller.shown.get(), filtered, capped)
}

/// The status line: how many actions are listed, whether a filter narrowed
/// them, and whether the list stopped short of the log.
fn summary_text(shown: usize, filtered: bool, capped: bool) -> String {
    if shown == 0 {
        return if filtered {
            t!("event-log-no-match")
        } else {
            t!("event-log-empty")
        };
    }
    let text = if filtered {
        t!("event-log-count-filtered", count = shown)
    } else {
        t!("event-log-count", count = shown)
    };
    if capped {
        t!("event-log-truncated", summary = text)
    } else {
        text
    }
}

/// Resolves every id a page's events name, once each.
async fn resolve_names(
    controller: &Rc<Controller>,
    events: &[ChatEvent],
) -> HashMap<MessageSender, String> {
    let mut wanted: Vec<MessageSender> = Vec::new();
    for event in events {
        for sender in [
            event.member_id,
            tg_summary::chat_event_subject(&event.action),
        ]
        .into_iter()
        .flatten()
        {
            if !wanted.contains(&sender) {
                wanted.push(sender);
            }
        }
    }
    let mut names = HashMap::new();
    let mut lookups = Vec::new();
    for sender in wanted {
        match sender {
            MessageSender::User(user_id) => match cached_user_name(&controller.session, user_id) {
                Some(name) => {
                    names.insert(sender, name);
                }
                None => lookups.push((sender, look_up_user_name(&controller.session, user_id))),
            },
            MessageSender::Chat(chat_id) => {
                let title = controller
                    .session
                    .store
                    .with_chat(chat_id, |chat| chat.title.clone())
                    .unwrap_or_default();
                names.insert(sender, title);
            }
        }
    }
    // Every lookup is already running; awaiting them in turn costs the
    // slowest one, not their sum.
    for (sender, lookup) in lookups {
        names.insert(sender, lookup.await.unwrap_or_default());
    }
    names
}

/// The store's name for a user, when it has a non-empty one.
fn cached_user_name(session: &Session, user_id: UserId) -> Option<String> {
    session
        .store
        .user(user_id)
        .map(|user| user.full_name())
        .filter(|name| !name.trim().is_empty())
}

/// Starts asking TDLib for a user the store cannot name. Empty when TDLib
/// cannot either — the sentence then says "Someone" — and the reason is
/// logged rather than dropped. Spawned, so several run at once.
fn look_up_user_name(session: &Arc<Session>, user_id: UserId) -> glib::JoinHandle<String> {
    let session = Arc::clone(session);
    glib::spawn_future_local(async move {
        match session.fetch_user(user_id).await {
            Ok(user) => Some(user.full_name())
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_default(),
            Err(error) => {
                tracing::debug!(%error, "looking up a user named in the event log failed");
                String::new()
            }
        }
    })
}

fn append_event(
    controller: &Rc<Controller>,
    event: &ChatEvent,
    names: &HashMap<MessageSender, String>,
) {
    let name_of = |sender: Option<MessageSender>| {
        sender
            .and_then(|sender| names.get(&sender))
            .cloned()
            .unwrap_or_default()
    };
    let actor = name_of(event.member_id);
    let subject = name_of(tg_summary::chat_event_subject(&event.action));
    let sentence = tg_summary::chat_event_sentence(event, &actor, &subject);
    // The time is part of the row's own name: a log is read by arrowing
    // through it, and "when" is the second thing every line needs.
    let when = tg_summary::relative_time(event.date, now_unix());
    let narration = format!("{sentence}, {when}");
    // A line of the log is a fact: Enter does nothing on it (its one
    // action, where it has one, is in its menu), so the row is inert rather
    // than an activatable row with nothing behind it.
    crate::widgets::append_labelled_row(&controller.list, &narration, &narration, false);

    let anti_spam_message = match &event.action {
        ChatEventAction::MessageDeleted {
            message,
            can_report_anti_spam_false_positive: true,
        } => Some(message.id),
        _ => None,
    };
    controller.rows.borrow_mut().push(Row {
        anti_spam_message,
        member: event.member_id,
        is_more: false,
    });
}

fn wire_context_menu(controller: &Rc<Controller>) {
    menu::wire_list_context_menu(&controller.list, {
        let controller = Rc::downgrade(controller);
        move |point| {
            if let Some(controller) = controller.upgrade() {
                open_event_menu(&controller, point);
            }
        }
    });
}

fn open_event_menu(controller: &Rc<Controller>, point: Option<(f64, f64)>) {
    let Some(row) = controller
        .list
        .focus_child()
        .and_downcast::<gtk::ListBoxRow>()
        .or_else(|| controller.list.selected_row())
    else {
        return;
    };
    let index = row.index().max(0) as usize;
    let (message_id, member_id) = controller
        .rows
        .borrow()
        .get(index)
        .map_or((None, None), |row| (row.anti_spam_message, row.member));
    let mut lines = Vec::new();
    if message_id.is_some() {
        lines.push(MenuLine::Item(MenuItem {
            id: REPORT_ANTI_SPAM.to_owned(),
            label: t!("event-log-not-spam"),
            accelerator: None,
        }));
    }
    let Some(member_id) = member_id else {
        present_event_menu(controller, &row, point, lines, None, message_id);
        return;
    };
    // What may be done about the person is decided from their standing now,
    // read from the server, not from the line of the log, which is history:
    // the same freshness the member editors keep.
    if controller.menu_pending.replace(true) {
        return;
    }
    let controller = Rc::clone(controller);
    glib::spawn_future_local(async move {
        let entry = controller
            .session
            .chat_member_entry(controller.chat_id, member_id)
            .await;
        controller.menu_pending.set(false);
        // The page was reloaded while the member was read: the row the menu
        // was asked for is gone.
        if row.parent().is_none() {
            return;
        }
        let facts = crate::members::chat_facts(&controller.session, controller.chat_id);
        let member = match (entry, facts) {
            (Ok(member), Some(facts)) => {
                lines.extend(crate::members::member_menu_lines(
                    &controller.session,
                    &facts,
                    &member,
                ));
                Some((member, facts))
            }
            (Ok(_), None) => None,
            (Err(error), _) => {
                tracing::warn!(%error, "reading the member behind a log entry failed");
                controller.announcer.announce(
                    Class::Urgent,
                    &t!("event-log-member-failed", error = error.to_string()),
                );
                // Nothing else to offer: the failure is the whole answer,
                // not followed by a claim that the line cannot be acted on.
                if lines.is_empty() {
                    return;
                }
                None
            }
        };
        present_event_menu(&controller, &row, point, lines, member, message_id);
    });
}

/// The id of the one entry that is not a member action.
const REPORT_ANTI_SPAM: &str = "report-anti-spam";

/// Shows a log line's menu: the anti-spam correction where it applies, and
/// what this account may do about the person who did it.
fn present_event_menu(
    controller: &Rc<Controller>,
    row: &gtk::ListBoxRow,
    point: Option<(f64, f64)>,
    lines: Vec<MenuLine>,
    member: Option<(ChatMemberEntry, crate::member_edit::ChatFacts)>,
    message_id: Option<i64>,
) {
    if lines.is_empty() {
        // Saying so is better than a menu key that appears broken.
        let text = match &member {
            Some((member, _)) => t!("members-nothing-to-do", name = member.name.as_str()),
            None => t!("event-log-no-actions"),
        };
        controller.announcer.announce(Class::Info, &text);
        return;
    }
    let anchor = match point {
        Some((x, y)) => Anchor::Point(x, y),
        None => Anchor::Widget(row.upcast_ref()),
    };
    let title = match &member {
        Some((member, _)) => t!("members-menu-title", name = member.name.as_str()),
        None => t!("event-log-entry-actions"),
    };
    let acting = Rc::downgrade(controller);
    let closing = Rc::downgrade(controller);
    let index = row.index();
    menu::present(
        &controller.list,
        anchor,
        lines,
        &title,
        move |id| {
            let Some(acting) = acting.upgrade() else {
                return;
            };
            if id == REPORT_ANTI_SPAM {
                if let Some(message_id) = message_id {
                    report_false_positive(&acting, message_id);
                }
                return;
            }
            if let Some((member, facts)) = &member {
                act_on_member(&acting, id, member, facts.clone(), index);
            }
        },
        move || {
            let Some(closing) = closing.upgrade() else {
                return;
            };
            if let Some(row) = closing.list.focus_child().and_downcast::<gtk::ListBoxRow>() {
                row.grab_focus();
            } else {
                focus::focus_list(&closing.list);
            }
        },
    );
}

/// Runs a member action chosen from a log line, with the editors the
/// Members tab uses. Focus comes back to the same line once an editor
/// closes; opening the person's chat closes this window first.
fn act_on_member(
    controller: &Rc<Controller>,
    id: &str,
    member: &ChatMemberEntry,
    facts: crate::member_edit::ChatFacts,
    index: i32,
) {
    let Some(window) = controller.window.upgrade() else {
        return;
    };
    let after: Rc<dyn Fn()> = Rc::new({
        let controller = Rc::downgrade(controller);
        move || {
            let Some(controller) = controller.upgrade() else {
                return;
            };
            match controller.list.row_at_index(index) {
                Some(row) => {
                    row.grab_focus();
                }
                None => {
                    focus::focus_list(&controller.list);
                }
            }
        }
    });
    let session = Arc::clone(&controller.session);
    let announcer = controller.announcer.clone();
    let on_open_chat = Rc::clone(&controller.on_open_chat);
    let closing = controller.window.clone();
    crate::members::run_member_menu_action(
        &controller.session,
        &controller.announcer,
        &window,
        id,
        member,
        facts,
        after,
        move |member| {
            crate::members::open_member_chat(
                &session,
                &announcer,
                member,
                Rc::new(move |chat_id| {
                    if let Some(window) = closing.upgrade() {
                        window.close();
                    }
                    on_open_chat(chat_id);
                }),
            )
        },
    );
}

fn report_false_positive(controller: &Rc<Controller>, message_id: i64) {
    let controller = Rc::clone(controller);
    glib::spawn_future_local(async move {
        match controller
            .session
            .report_supergroup_anti_spam_false_positive(controller.supergroup_id, message_id)
            .await
        {
            Ok(()) => controller
                .announcer
                .announce(Class::Info, &t!("event-log-reported")),
            Err(error) => controller.announcer.announce(
                Class::Urgent,
                &t!("event-log-report-failed", error = error.to_string()),
            ),
        }
    });
}

/// Which kinds of action to show, and whose.
fn present_filters(controller: &Rc<Controller>) {
    let window = gtk::Window::builder()
        .modal(true)
        .title(t!("event-log-filter-title"))
        .default_width(460)
        .default_height(560)
        .build();
    window.set_transient_for(controller.window.upgrade().as_ref());
    window.update_property(&[gtk::accessible::Property::Modal(true)]);

    let content = crate::widgets::dialog_content(10);
    content.append(
        &gtk::Label::builder()
            .label(t!("event-log-filter-title"))
            .wrap(true)
            .xalign(0.0)
            .css_classes(["title-3"])
            .accessible_role(gtk::AccessibleRole::Heading)
            .build(),
    );
    content.append(
        &gtk::Label::builder()
            .label(t!("event-log-filter-intro"))
            .wrap(true)
            .xalign(0.0)
            .build(),
    );

    let current = controller.filters.get().unwrap_or_default();
    let draft = Rc::new(Cell::new(current));
    let kinds = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["card-list"])
        .build();
    kinds.update_property(&[
        gtk::accessible::Property::Label(&t!("event-log-filter-kinds")),
        gtk::accessible::Property::Description(&t!("event-log-filter-kinds-help")),
    ]);
    focus::ignore_horizontal_arrows(&kinds);
    for flag in FILTER_FLAGS {
        let check = gtk::CheckButton::builder()
            .label(flag.label())
            .active(flag.is_set(current))
            .build();
        check.connect_toggled({
            let draft = Rc::clone(&draft);
            move |check| {
                let mut filters = draft.get();
                flag.set(&mut filters, check.is_active());
                draft.set(filters);
            }
        });
        kinds.append(
            &gtk::ListBoxRow::builder()
                .child(&check)
                .activatable(false)
                .build(),
        );
    }
    let kinds_scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&kinds)
        .vexpand(true)
        .build();
    content.append(&kinds_scroller);

    // Whose actions. Built from the chat's own administrator list, because
    // only an administrator can appear in this log at all.
    let people = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["card-list"])
        .build();
    people.update_property(&[
        gtk::accessible::Property::Label(&t!("event-log-filter-admins")),
        gtk::accessible::Property::Description(&t!("event-log-filter-admins-help")),
    ]);
    focus::ignore_horizontal_arrows(&people);
    let chosen: Rc<RefCell<Vec<UserId>>> =
        Rc::new(RefCell::new(controller.user_ids.borrow().clone()));
    let people_scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&people)
        .vexpand(true)
        .build();
    content.append(&people_scroller);

    let buttons = crate::widgets::button_row();
    let clear = gtk::Button::with_label(&t!("event-log-filter-clear"));
    let cancel = gtk::Button::with_label(&t!("common-cancel"));
    let apply = gtk::Button::builder()
        .label(t!("event-log-filter-apply"))
        .css_classes(["suggested-action"])
        .build();
    buttons.append(&clear);
    buttons.append(&cancel);
    buttons.append(&apply);
    content.append(&buttons);
    window.set_child(Some(&content));

    // The two lists are each other's neighbours, so each holds the other
    // weakly: held strongly from their own key handlers, neither would ever
    // be freed — nor Clear, nor the log's controller behind it.
    //
    // Each aims at a row of the other, never at the list itself: a focused
    // list box has no cursor row, and the arrows would have nothing to move
    // from. The administrators arrive after the window opens, and may not
    // arrive at all, so until there is one Tab goes on to Clear.
    focus::make_single_tab_stop(
        &kinds,
        {
            let people = people.downgrade();
            let clear = clear.clone();
            move || match people
                .upgrade()
                .filter(|people| people.row_at_index(0).is_some())
            {
                Some(people) => Some(focus::list_focus_widget(&people)),
                None => Some(clear.clone().upcast()),
            }
        },
        {
            let clear = clear.clone();
            move || Some(clear.clone().upcast())
        },
    );
    focus::make_single_tab_stop(
        &people,
        {
            let clear = clear.clone();
            move || Some(clear.clone().upcast())
        },
        {
            let kinds = kinds.downgrade();
            move || {
                kinds
                    .upgrade()
                    .map(|kinds| focus::list_focus_widget(&kinds))
            }
        },
    );

    crate::widgets::close_on_click(&cancel, &window);
    // The window weakly from its own buttons, which it owns.
    clear.connect_clicked({
        let controller = Rc::clone(controller);
        let window = window.downgrade();
        move |_| {
            controller.filters.set(None);
            controller.user_ids.borrow_mut().clear();
            if let Some(window) = window.upgrade() {
                window.close();
            }
            reload(&controller);
        }
    });
    apply.connect_clicked({
        let controller = Rc::clone(controller);
        let window = window.downgrade();
        let draft = Rc::clone(&draft);
        let chosen = Rc::clone(&chosen);
        move |_| {
            // An empty selection means "everything", which is null on the
            // wire rather than an object that excludes every kind.
            let kinds = draft.get();
            controller
                .filters
                .set((kinds != ChatEventLogFilters::default()).then_some(kinds));
            *controller.user_ids.borrow_mut() = chosen.borrow().clone();
            if let Some(window) = window.upgrade() {
                window.close();
            }
            reload(&controller);
        }
    });

    wire_escape(&window);
    window.present();
    focus::focus_list(&kinds);

    // The administrator list is fetched after the window is up, so the kinds
    // are usable immediately rather than behind a request.
    let controller_people = Rc::clone(controller);
    // Weak: rows for a filter window already closed are work for nobody.
    let filter_window = window.downgrade();
    let still_open = move || {
        filter_window
            .upgrade()
            .is_some_and(|window| window.is_visible())
    };
    glib::spawn_future_local(async move {
        let admins = match controller_people
            .session
            .chat_administrators(controller_people.chat_id)
            .await
        {
            Ok(admins) => admins,
            Err(error) => {
                tracing::debug!(%error, "loading chat administrators failed");
                return;
            }
        };
        if !still_open() {
            return;
        }
        // Named the way the log's own rows are: the store first, then TDLib
        // for anyone it has not seen, all asked at once. An administrator
        // the store had not cached would otherwise be a bare number here.
        let mut names = Vec::with_capacity(admins.len());
        let mut lookups = Vec::new();
        for (index, admin) in admins.iter().enumerate() {
            match cached_user_name(&controller_people.session, admin.user_id) {
                Some(name) => names.push(name),
                None => {
                    names.push(String::new());
                    lookups.push((
                        index,
                        look_up_user_name(&controller_people.session, admin.user_id),
                    ));
                }
            }
        }
        for (index, lookup) in lookups {
            names[index] = lookup.await.unwrap_or_default();
        }
        if !still_open() {
            return;
        }
        for (admin, name) in admins.into_iter().zip(names) {
            let name = Some(name)
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| t!("event-log-user-fallback", id = admin.user_id.to_string()));
            let label = if admin.is_owner {
                t!("event-log-filter-owner", name = name)
            } else {
                name
            };
            let check = gtk::CheckButton::builder()
                .label(&label)
                .active(chosen.borrow().contains(&admin.user_id))
                .build();
            let user_id = admin.user_id;
            let chosen = Rc::clone(&chosen);
            check.connect_toggled(move |check| {
                let mut chosen = chosen.borrow_mut();
                if check.is_active() {
                    if !chosen.contains(&user_id) {
                        chosen.push(user_id);
                    }
                } else {
                    chosen.retain(|id| *id != user_id);
                }
            });
            people.append(
                &gtk::ListBoxRow::builder()
                    .child(&check)
                    .activatable(false)
                    .build(),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each check box writes one field and reads back that same field, and
    /// no other: the list of kinds and the filter object agree.
    #[test]
    fn every_kind_reads_back_what_it_wrote() {
        for flag in FILTER_FLAGS {
            let mut filters = ChatEventLogFilters::default();
            flag.set(&mut filters, true);
            assert!(flag.is_set(filters), "{flag:?}");
            for other in FILTER_FLAGS.iter().filter(|other| **other != flag) {
                assert!(!other.is_set(filters), "{flag:?} also set {other:?}");
            }
            flag.set(&mut filters, false);
            assert_eq!(filters, ChatEventLogFilters::default(), "{flag:?}");
        }
    }

    #[test]
    fn summary_counts_and_qualifies() {
        assert_eq!(
            summary_text(0, false, false),
            "No actions in the last 48 hours"
        );
        assert_eq!(summary_text(1, false, false), "1 action");
        assert_eq!(
            summary_text(500, true, true),
            "500 actions, filtered. This is as far as the list goes"
        );
    }

    #[test]
    fn summary_in_turkish() {
        tg_i18n::with_language("tr", || {
            assert_eq!(
                summary_text(0, true, false),
                "Bu filtreyle eşleşen işlem yok"
            );
            assert_eq!(summary_text(1, false, false), "1 işlem");
            assert_eq!(
                summary_text(500, true, true),
                "500 işlem, filtrelenmiş. Liste daha fazlasını gösteremiyor"
            );
        });
    }
}
