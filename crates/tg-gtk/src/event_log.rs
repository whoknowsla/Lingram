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
//! - **The one actionable event carries its action.** A message the
//!   aggressive anti-spam filter deleted is the sole entry point for
//!   `reportSupergroupAntiSpamFalsePositive`, so those rows — and only those
//!   — offer it from the context menu.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use tg_core::types::{
    ChatEvent, ChatEventAction, ChatEventLogFilters, ChatId, MessageSender, UserId,
};
use tg_core::Session;

use crate::announcer::{Announcer, Class};
use crate::chat_create::wire_escape;
use crate::menu::{Anchor, MenuItem, MenuLine};
use crate::{focus, menu};

/// How many events one request asks for. TDLib caps this at 100.
const PAGE: i64 = 50;
/// The cap the profile's paged lists use, for the same reason: a bounded
/// accessibility tree.
const MAX_ROWS: usize = 500;

/// One switchable kind of event, in the order Unigram lists them.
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
    fn label(self) -> &'static str {
        match self {
            EventFilterFlag::MessageEdits => "Edited messages",
            EventFilterFlag::MessageDeletions => "Deleted messages",
            EventFilterFlag::MessagePins => "Pinned messages",
            EventFilterFlag::MemberJoins => "New members",
            EventFilterFlag::MemberLeaves => "Members who left",
            EventFilterFlag::MemberInvites => "Added members",
            EventFilterFlag::MemberPromotions => "Administrator changes",
            EventFilterFlag::MemberRestrictions => "Restrictions and removals",
            EventFilterFlag::MemberTagChanges => "Tag changes",
            EventFilterFlag::InfoChanges => "Name, description and photo",
            EventFilterFlag::SettingChanges => "Settings",
            EventFilterFlag::InviteLinkChanges => "Invite links",
            EventFilterFlag::VideoChatChanges => "Video chats",
            EventFilterFlag::ForumChanges => "Topics",
            EventFilterFlag::SubscriptionExtensions => "Subscriptions",
        }
    }

    fn set(self, filters: &mut ChatEventLogFilters, value: bool) {
        match self {
            EventFilterFlag::MessageEdits => filters.message_edits = value,
            EventFilterFlag::MessageDeletions => filters.message_deletions = value,
            EventFilterFlag::MessagePins => filters.message_pins = value,
            EventFilterFlag::MemberJoins => filters.member_joins = value,
            EventFilterFlag::MemberLeaves => filters.member_leaves = value,
            EventFilterFlag::MemberInvites => filters.member_invites = value,
            EventFilterFlag::MemberPromotions => filters.member_promotions = value,
            EventFilterFlag::MemberRestrictions => filters.member_restrictions = value,
            EventFilterFlag::MemberTagChanges => filters.member_tag_changes = value,
            EventFilterFlag::InfoChanges => filters.info_changes = value,
            EventFilterFlag::SettingChanges => filters.setting_changes = value,
            EventFilterFlag::InviteLinkChanges => filters.invite_link_changes = value,
            EventFilterFlag::VideoChatChanges => filters.video_chat_changes = value,
            EventFilterFlag::ForumChanges => filters.forum_changes = value,
            EventFilterFlag::SubscriptionExtensions => filters.subscription_extensions = value,
        }
    }
}

struct Row {
    /// The supergroup message this row's event deleted, when the anti-spam
    /// filter deleted it and Telegram will take a correction.
    anti_spam_message: Option<i64>,
    /// Kept so the "Load more" row can be told apart without a second list.
    is_more: bool,
}

struct Controller {
    session: Arc<Session>,
    announcer: Announcer,
    window: gtk::Window,
    chat_id: ChatId,
    supergroup_id: i64,
    list: gtk::ListBox,
    status: gtk::Label,
    search: gtk::SearchEntry,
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
}

/// Opens the log.
pub fn present(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    chat_id: ChatId,
    supergroup_id: i64,
    chat_title: &str,
    on_close: Rc<dyn Fn()>,
) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Recent actions")
        .default_width(640)
        .default_height(600)
        .build();
    window.update_property(&[gtk::accessible::Property::Modal(true)]);

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .margin_top(18)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();
    content.append(
        &gtk::Label::builder()
            .label(format!("Recent actions in {chat_title}"))
            .wrap(true)
            .xalign(0.0)
            .css_classes(["title-3"])
            .accessible_role(gtk::AccessibleRole::Heading)
            .build(),
    );
    content.append(
        &gtk::Label::builder()
            .label(
                "What administrators have done here in the last 48 hours. \
                 Only administrators can see this, and it cannot be edited.",
            )
            .wrap(true)
            .xalign(0.0)
            .build(),
    );

    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Search the log"));
    let search_label = gtk::Label::builder().label("Search").xalign(0.0).build();
    search.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
        search_label.upcast_ref()
    ])]);
    let search_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    search_row.append(&search_label);
    search.set_hexpand(true);
    search_row.append(&search);
    let filters_button = gtk::Button::with_label("Filters\u{2026}");
    search_row.append(&filters_button);
    content.append(&search_row);

    let status = gtk::Label::builder()
        .label("Loading\u{2026}")
        .wrap(true)
        .xalign(0.0)
        .build();
    status.set_accessible_role(gtk::AccessibleRole::Status);
    content.append(&status);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label("Recent actions"),
        gtk::accessible::Property::Description(
            "Up and Down read each action, newest first. The Menu key or \
             Shift F10 offers what can be done about one. A final Load more \
             row fetches older actions.",
        ),
    ]);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .vexpand(true)
        .build();
    content.append(&scroller);

    let close = gtk::Button::with_label("Close");
    close.set_halign(gtk::Align::End);
    content.append(&close);
    window.set_child(Some(&content));

    let controller = Rc::new(Controller {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        window: window.clone(),
        chat_id,
        supergroup_id,
        list: list.clone(),
        status,
        search: search.clone(),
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
        let controller = Rc::clone(&controller);
        move |_, row| {
            let index = row.index().max(0) as usize;
            let is_more = controller
                .rows
                .borrow()
                .get(index)
                .is_some_and(|row| row.is_more);
            if is_more {
                load(&controller);
            }
        }
    });

    search.connect_search_changed({
        let controller = Rc::clone(&controller);
        move |_| reload(&controller)
    });
    filters_button.connect_clicked({
        let controller = Rc::clone(&controller);
        move |_| present_filters(&controller)
    });
    close.connect_clicked({
        let window = window.clone();
        move |_| window.close()
    });

    wire_context_menu(&controller);
    wire_escape(&window);
    window.connect_close_request(move |_| {
        on_close();
        glib::Propagation::Proceed
    });
    window.present();
    load(&controller);
    focus::focus_list(&list);
}

fn reload(controller: &Rc<Controller>) {
    controller.from_event_id.set(0);
    controller.shown.set(0);
    controller.exhausted.set(false);
    controller.rows.borrow_mut().clear();
    controller.more_row.replace(None);
    while let Some(row) = controller.list.first_child() {
        controller.list.remove(&row);
    }
    controller.status.set_label("Loading\u{2026}");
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
                controller
                    .status
                    .set_label("Recent actions could not be loaded");
                controller.announcer.announce(
                    Class::Urgent,
                    &format!("Recent actions could not be loaded: {error}"),
                );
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
            let row = append_row(&controller.list, "Load older actions");
            *controller.more_row.borrow_mut() = Some(row);
            controller.rows.borrow_mut().push(Row {
                anti_spam_message: None,
                is_more: true,
            });
        }
        controller.status.set_label(&summary(&controller, capped));
    });
}

fn summary(controller: &Rc<Controller>, capped: bool) -> String {
    let shown = controller.shown.get();
    let filtered = !controller.search.text().is_empty()
        || controller.filters.get().is_some()
        || !controller.user_ids.borrow().is_empty();
    if shown == 0 {
        return if filtered {
            "No actions match this filter".to_owned()
        } else {
            "No actions in the last 48 hours".to_owned()
        };
    }
    let noun = if shown == 1 { "action" } else { "actions" };
    let mut text = format!("{shown} {noun}");
    if filtered {
        text.push_str(", filtered");
    }
    if capped {
        text.push_str(". This is as far as the list goes");
    }
    text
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
    for sender in wanted {
        let name = match sender {
            MessageSender::User(user_id) => {
                let cached = controller
                    .session
                    .store
                    .user(user_id)
                    .map(|user| user.full_name());
                match cached.filter(|name| !name.trim().is_empty()) {
                    Some(name) => name,
                    None => controller
                        .session
                        .fetch_user(user_id)
                        .await
                        .ok()
                        .map(|user| user.full_name())
                        .filter(|name| !name.trim().is_empty())
                        .unwrap_or_default(),
                }
            }
            MessageSender::Chat(chat_id) => controller
                .session
                .store
                .with_chat(chat_id, |chat| chat.title.clone())
                .unwrap_or_default(),
        };
        names.insert(sender, name);
    }
    names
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
    append_row(&controller.list, &narration);

    let anti_spam_message = match &event.action {
        ChatEventAction::MessageDeleted {
            message,
            can_report_anti_spam_false_positive: true,
        } => Some(message.id),
        _ => None,
    };
    controller.rows.borrow_mut().push(Row {
        anti_spam_message,
        is_more: false,
    });
}

/// One accessible node per row.
fn append_row(list: &gtk::ListBox, narration: &str) -> gtk::ListBoxRow {
    let label = gtk::Label::builder()
        .label(narration)
        .wrap(true)
        .xalign(0.0)
        .margin_top(8)
        .margin_bottom(8)
        .margin_start(12)
        .margin_end(12)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let row = gtk::ListBoxRow::builder().child(&label).build();
    row.update_property(&[gtk::accessible::Property::Label(narration)]);
    list.append(&row);
    row
}

fn wire_context_menu(controller: &Rc<Controller>) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed({
        let controller = Rc::clone(controller);
        move |_, key, _, state| {
            if menu::is_context_menu_key(key, state) {
                open_event_menu(&controller, None);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    });
    controller.list.add_controller(keys);

    let click = gtk::GestureClick::new();
    click.set_button(gtk::gdk::BUTTON_SECONDARY);
    click.connect_pressed({
        let controller = Rc::clone(controller);
        move |_, _, x, y| {
            if let Some(row) = controller.list.row_at_y(y as i32) {
                row.grab_focus();
                controller.list.select_row(Some(&row));
            }
            open_event_menu(&controller, Some((x, y)));
        }
    });
    controller.list.add_controller(click);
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
    let message_id = controller
        .rows
        .borrow()
        .get(index)
        .and_then(|row| row.anti_spam_message);
    let Some(message_id) = message_id else {
        // Every other line of the log is a record, not an action. Saying so
        // is better than a menu key that appears broken.
        controller
            .announcer
            .announce(Class::Info, "This action can be read but not acted on");
        return;
    };
    let anchor = match point {
        Some((x, y)) => Anchor::Point(x, y),
        None => Anchor::Widget(row.upcast_ref()),
    };
    let acting = Rc::clone(controller);
    let closing = Rc::clone(controller);
    menu::present(
        &controller.list,
        anchor,
        vec![MenuLine::Item(MenuItem {
            id: "report-anti-spam".to_owned(),
            label: "This was not spam".to_owned(),
            accelerator: None,
        })],
        "Actions for this entry",
        move |_| report_false_positive(&acting, message_id),
        move || {
            if let Some(row) = closing.list.focus_child().and_downcast::<gtk::ListBoxRow>() {
                row.grab_focus();
            } else {
                focus::focus_list(&closing.list);
            }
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
            Ok(()) => controller.announcer.announce(
                Class::Info,
                "Reported. Telegram will look at why this message was deleted.",
            ),
            Err(error) => controller
                .announcer
                .announce(Class::Urgent, &format!("The report was not sent: {error}")),
        }
    });
}

/// Which kinds of action to show, and whose.
fn present_filters(controller: &Rc<Controller>) {
    let window = gtk::Window::builder()
        .transient_for(&controller.window)
        .modal(true)
        .title("Filter recent actions")
        .default_width(460)
        .default_height(560)
        .build();
    window.update_property(&[gtk::accessible::Property::Modal(true)]);

    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(10)
        .margin_top(18)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build();
    content.append(
        &gtk::Label::builder()
            .label("Filter recent actions")
            .wrap(true)
            .xalign(0.0)
            .css_classes(["title-3"])
            .accessible_role(gtk::AccessibleRole::Heading)
            .build(),
    );
    content.append(
        &gtk::Label::builder()
            .label("With nothing ticked, every kind of action is shown.")
            .wrap(true)
            .xalign(0.0)
            .build(),
    );

    let current = controller.filters.get().unwrap_or_default();
    let draft = Rc::new(Cell::new(current));
    let kinds = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    kinds.update_property(&[
        gtk::accessible::Property::Label("Kinds of action"),
        gtk::accessible::Property::Description("Space includes or excludes one kind"),
    ]);
    focus::ignore_horizontal_arrows(&kinds);
    for flag in FILTER_FLAGS {
        let mut probe = ChatEventLogFilters::default();
        flag.set(&mut probe, true);
        let check = gtk::CheckButton::builder()
            .label(flag.label())
            // Reading a flag back means asking the same question the setter
            // answers; a probe keeps the two in one place.
            .active(flag_is_set(&current, flag))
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
        .build();
    people.update_property(&[
        gtk::accessible::Property::Label("Administrators"),
        gtk::accessible::Property::Description(
            "Space includes or excludes one. With nobody ticked, everyone is shown.",
        ),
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

    let buttons = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .halign(gtk::Align::End)
        .build();
    let clear = gtk::Button::with_label("Show everything");
    let cancel = gtk::Button::with_label("Cancel");
    let apply = gtk::Button::builder()
        .label("Apply")
        .css_classes(["suggested-action"])
        .build();
    buttons.append(&clear);
    buttons.append(&cancel);
    buttons.append(&apply);
    content.append(&buttons);
    window.set_child(Some(&content));

    focus::make_single_tab_stop(
        &kinds,
        {
            let people = people.clone();
            move || Some(people.clone().upcast())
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
            let kinds = kinds.clone();
            move || Some(kinds.clone().upcast())
        },
    );

    cancel.connect_clicked({
        let window = window.clone();
        move |_| window.close()
    });
    clear.connect_clicked({
        let controller = Rc::clone(controller);
        let window = window.clone();
        move |_| {
            controller.filters.set(None);
            controller.user_ids.borrow_mut().clear();
            window.close();
            reload(&controller);
        }
    });
    apply.connect_clicked({
        let controller = Rc::clone(controller);
        let window = window.clone();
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
            window.close();
            reload(&controller);
        }
    });

    wire_escape(&window);
    window.present();
    focus::focus_list(&kinds);

    // The administrator list is fetched after the window is up, so the kinds
    // are usable immediately rather than behind a request.
    let controller_people = Rc::clone(controller);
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
        for admin in admins {
            let name = controller_people
                .session
                .store
                .user(admin.user_id)
                .map(|user| user.full_name())
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| format!("User {}", admin.user_id));
            let label = if admin.is_owner {
                format!("{name}, owner")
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

/// Reads one flag back out of the filter object. TDLib's filters are a flat
/// struct of bools with no accessor, so the question is asked here rather
/// than duplicated at every call site.
fn flag_is_set(filters: &ChatEventLogFilters, flag: EventFilterFlag) -> bool {
    match flag {
        EventFilterFlag::MessageEdits => filters.message_edits,
        EventFilterFlag::MessageDeletions => filters.message_deletions,
        EventFilterFlag::MessagePins => filters.message_pins,
        EventFilterFlag::MemberJoins => filters.member_joins,
        EventFilterFlag::MemberLeaves => filters.member_leaves,
        EventFilterFlag::MemberInvites => filters.member_invites,
        EventFilterFlag::MemberPromotions => filters.member_promotions,
        EventFilterFlag::MemberRestrictions => filters.member_restrictions,
        EventFilterFlag::MemberTagChanges => filters.member_tag_changes,
        EventFilterFlag::InfoChanges => filters.info_changes,
        EventFilterFlag::SettingChanges => filters.setting_changes,
        EventFilterFlag::InviteLinkChanges => filters.invite_link_changes,
        EventFilterFlag::VideoChatChanges => filters.video_chat_changes,
        EventFilterFlag::ForumChanges => filters.forum_changes,
        EventFilterFlag::SubscriptionExtensions => filters.subscription_extensions,
    }
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
