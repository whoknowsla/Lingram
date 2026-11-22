//! A forum's topic list: the surface between the chat list and a topic's
//! conversation.
//!
//! A forum supergroup has no single history, so opening one opens *this*
//! instead of a conversation. Choosing a topic then opens the ordinary
//! conversation scoped to it, and Escape unwinds one rung at a time — topic
//! back to topic list, topic list back to chat list — which is the ladder
//! this client uses everywhere else.
//!
//! Three things shape it:
//!
//! - **The list owns its rows.** `Store` is the reducer's mirror of chats and
//!   messages and the reducer is its only writer, so topics are not in it. A
//!   `TopicUpdated` event names one topic and this list re-reads that one from
//!   TDLib — an id-only invalidation, exactly like every other event here,
//!   with the re-read pointed somewhere else.
//! - **A row is one accessible node** carrying the whole narration from
//!   `tg_summary::topic_row_label`, because a topic list is read by arrowing
//!   down it.
//! - **What a row's menu offers is `tg_core::topics::topic_menu`**, so the
//!   menu and the requests behind it cannot disagree — including the two
//!   rules that are Telegram's rather than this client's: the General topic
//!   is hidden rather than deleted, and a topic's creator may manage their
//!   own topic without the administrator right.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use tg_core::events::{EventFilter, SemanticEvent};
use tg_core::session::ForumTopicOffset;
use tg_core::topics::{self, TopicAction, TopicContext};
use tg_core::types::{ChatId, ChatMemberStatus, ForumTopic, ForumTopicId};
use tg_core::{Session, TdError};
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::menu::{Anchor, MenuItem};
use crate::widgets::append_narration_row as append_row;
use crate::{focus, menu};

/// How many topics one request asks for.
const PAGE: i64 = 40;
/// The most rows this list will ever hold, matching the Members and Recent
/// actions surfaces: a bounded accessibility tree is a requirement here, not
/// a nicety.
const MAX_ROWS: usize = 500;

type TopicHandler = Rc<dyn Fn(ChatId, ForumTopic)>;
type CloseHandler = Rc<dyn Fn()>;

pub struct Topics {
    pub root: gtk::Widget,
    pub list: gtk::ListBox,
    controller: Rc<Controller>,
}

struct Controller {
    session: Arc<Session>,
    announcer: Announcer,
    window: gtk::Window,
    chat_id: Cell<ChatId>,
    heading: gtk::Label,
    status: gtk::Label,
    search: gtk::SearchEntry,
    new_button: gtk::Button,
    list: gtk::ListBox,
    /// The rows on screen, in the order they are drawn. A trailing "Load
    /// more" is represented by `None` so one index maps to one row.
    rows: RefCell<Vec<Option<ForumTopic>>>,
    more_row: RefCell<Option<gtk::ListBoxRow>>,
    offset: Cell<ForumTopicOffset>,
    exhausted: Cell<bool>,
    loading: Cell<bool>,
    /// A load asked for while another was in flight; the one in the air
    /// starts it when it lands, because it cannot be cancelled.
    pending: Cell<bool>,
    /// `forumTopics.total_count`, so the status can say "40 of 200".
    total: Cell<i64>,
    /// Stamped on every load, so an answer for a chat or a query the user has
    /// left is dropped rather than drawn.
    generation: Cell<u64>,
    events_task: RefCell<Option<glib::JoinHandle<()>>>,
    on_open: RefCell<Option<TopicHandler>>,
    on_close: RefCell<Option<CloseHandler>>,
    /// How many of this surface's own dialogs are up — the editor, the
    /// delete question — so Escape is theirs until the last one goes.
    dialogs_open: Cell<u32>,
    /// The search entry's `search-changed` handler, blocked while `open`
    /// empties the entry itself.
    search_handler: RefCell<Option<glib::SignalHandlerId>>,
    /// Where the keyboard goes once the page in flight is drawn. `None`
    /// leaves focus alone — a search typed into the entry must not be pulled
    /// into the list after every keystroke's results.
    resume: RefCell<Option<Resume>>,
}

/// Where focus continues after a load.
enum Resume {
    /// The top of the list: the forum was just opened.
    First,
    /// The first row the page added, where "Load more" was.
    At(usize),
    /// The topic the reader was on, wherever the reload put it; failing that,
    /// the row that took its place. A reload — a new topic, or one updated
    /// beyond the loaded page — must not throw the reader back to the top.
    Topic { id: ForumTopicId, index: usize },
}

impl Topics {
    /// Called when a topic is chosen. The *whole* topic is handed over, not
    /// its id and label: the conversation needs its draft, whether it is
    /// closed, and who created it, and re-fetching them would be a request
    /// for something the list already had.
    pub fn connect_open(&self, handler: impl Fn(ChatId, ForumTopic) + 'static) {
        *self.controller.on_open.borrow_mut() = Some(Rc::new(handler));
    }

    /// Called when Escape leaves the topic list for the chat list.
    pub fn connect_close(&self, handler: impl Fn() + 'static) {
        *self.controller.on_close.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn open(&self, chat_id: ChatId) {
        Controller::open(&self.controller, chat_id);
    }

    pub fn close(&self) {
        Controller::close(&self.controller);
    }

    pub fn current_chat_id(&self) -> ChatId {
        self.controller.chat_id.get()
    }
}

pub fn build(session: &Arc<Session>, announcer: &Announcer, window: &gtk::Window) -> Rc<Topics> {
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.set_margin_top(8);
    root.set_margin_bottom(8);
    root.set_margin_start(8);
    root.set_margin_end(8);

    let heading = gtk::Label::builder()
        .label(t!("topics-title"))
        .wrap(true)
        .xalign(0.0)
        .css_classes(["title-4"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    root.append(&heading);

    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some(&t!("topics-search")));
    let search_label = gtk::Label::builder()
        .label(t!("topics-search"))
        .xalign(0.0)
        .build();
    search.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
        search_label.upcast_ref()
    ])]);
    search.set_hexpand(true);
    let new_button = gtk::Button::builder()
        .label(t!("topics-new-button"))
        .visible(false)
        .build();
    let controls = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    controls.append(&search);
    controls.append(&new_button);
    root.append(&controls);

    let status = crate::widgets::status_label("");
    root.append(&status);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["navigation-sidebar"])
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label(&t!("topics-title")),
        gtk::accessible::Property::Description(&t!("topics-list-help")),
    ]);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .vexpand(true)
        .build();
    root.append(&scroller);

    let controller = Rc::new(Controller {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        window: window.clone(),
        chat_id: Cell::new(0),
        heading,
        status,
        search: search.clone(),
        new_button: new_button.clone(),
        list: list.clone(),
        rows: RefCell::new(Vec::new()),
        more_row: RefCell::new(None),
        offset: Cell::new(ForumTopicOffset::default()),
        exhausted: Cell::new(false),
        loading: Cell::new(false),
        pending: Cell::new(false),
        total: Cell::new(0),
        generation: Cell::new(0),
        events_task: RefCell::new(None),
        on_open: RefCell::new(None),
        on_close: RefCell::new(None),
        dialogs_open: Cell::new(0),
        search_handler: RefCell::new(None),
        resume: RefCell::new(None),
    });

    focus::ignore_horizontal_arrows(&list);
    focus::make_single_tab_stop(
        &list,
        {
            let search = search.clone();
            move || Some(search.clone().upcast())
        },
        {
            let new_button = new_button.clone();
            let search = search.clone();
            move || {
                Some(if new_button.is_visible() {
                    new_button.clone().upcast()
                } else {
                    search.clone().upcast()
                })
            }
        },
    );

    // Weak, in every handler on a widget the controller owns: a strong one
    // would be a cycle neither could leave. `Topics` holds the controller,
    // and the event task already holds it weakly for the same reason.
    list.connect_row_activated({
        let controller = Rc::downgrade(&controller);
        move |_, row| {
            let (Some(controller), Ok(index)) =
                (controller.upgrade(), usize::try_from(row.index()))
            else {
                return;
            };
            Controller::activate(&controller, index);
        }
    });
    let search_handler = search.connect_search_changed({
        let controller = Rc::downgrade(&controller);
        move |_| {
            if let Some(controller) = controller.upgrade() {
                Controller::reload(&controller);
            }
        }
    });
    *controller.search_handler.borrow_mut() = Some(search_handler);
    new_button.connect_clicked({
        let controller = Rc::downgrade(&controller);
        move |_| {
            if let Some(controller) = controller.upgrade() {
                Controller::present_editor(&controller, None);
            }
        }
    });
    wire_keys(&controller);

    Rc::new(Topics {
        root: root.upcast(),
        list,
        controller,
    })
}

impl Controller {
    /// Whether this account may manage topics here. It decides the menu and,
    /// with it, whether a hidden General topic is still listed — its row
    /// carries the only Unhide there is.
    fn manages_topics(&self) -> bool {
        self.session
            .store
            .chat(self.chat_id.get())
            .and_then(|chat| self.session.store.member_status(&chat))
            .is_some_and(topics::manages_topics)
    }

    fn open(controller: &Rc<Controller>, chat_id: ChatId) {
        if controller.chat_id.replace(chat_id) == chat_id && !controller.rows.borrow().is_empty() {
            focus::focus_list(&controller.list);
            return;
        }
        Self::clear_search_quietly(controller);
        let title = controller
            .session
            .store
            .chat(chat_id)
            .map(|chat| chat.title)
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| t!("topics-title"));
        controller.heading.set_label(&title);

        // Subscribing before the first load, like every other surface here:
        // a topic created between the request and the subscription would
        // otherwise never appear.
        Self::subscribe(controller, chat_id);
        Self::update_new_button(controller);
        // Where focus goes is settled before the load is asked for: set
        // after, it would hold only because the answer cannot arrive before
        // this returns, and `reload` would first record a place in the forum
        // being left.
        *controller.resume.borrow_mut() = Some(Resume::First);
        Self::reload(controller);
    }

    /// Empties the search entry without its `search-changed` reload. An
    /// entry that becomes empty emits that at once rather than after its
    /// typing delay, and `open` reloads straight afterwards anyway: the
    /// first request would only be thrown away by the second.
    fn clear_search_quietly(controller: &Rc<Controller>) {
        let handler = controller.search_handler.borrow();
        match handler.as_ref() {
            Some(handler) => {
                controller.search.block_signal(handler);
                controller.search.set_text("");
                controller.search.unblock_signal(handler);
            }
            None => controller.search.set_text(""),
        }
    }

    fn close(controller: &Rc<Controller>) {
        if let Some(task) = controller.events_task.borrow_mut().take() {
            task.abort();
        }
        controller.chat_id.set(0);
        // A load still in the air is stale from here, and nothing it was
        // carrying — a place to return focus to, a load queued behind it —
        // outlives the surface: the next `open` starts from nothing.
        // `loading` stays: the request in the air clears it when it lands.
        controller.generation.set(controller.generation.get() + 1);
        controller.pending.set(false);
        controller.resume.replace(None);
        controller.offset.set(ForumTopicOffset::default());
        controller.exhausted.set(false);
        controller.total.set(0);
        controller.rows.borrow_mut().clear();
        controller.more_row.replace(None);
        while let Some(row) = controller.list.first_child() {
            controller.list.remove(&row);
        }
    }

    fn subscribe(controller: &Rc<Controller>, chat_id: ChatId) {
        if let Some(task) = controller.events_task.borrow_mut().take() {
            task.abort();
        }
        let mut events = controller.session.subscribe(EventFilter::Topics(chat_id));
        let weak = Rc::downgrade(controller);
        let task = glib::spawn_future_local(async move {
            while let Some(event) = events.recv().await {
                let Some(controller) = weak.upgrade() else {
                    return;
                };
                if controller.chat_id.get() != chat_id {
                    continue;
                }
                match event {
                    SemanticEvent::TopicUpdated { topic_id, .. } => {
                        Self::refresh_topic(&controller, topic_id).await;
                    }
                    SemanticEvent::ChatUpdated { .. } => {
                        // Turning topics off — here or on another device —
                        // leaves this list acting on a chat that no longer
                        // has one, so the surface goes rather than lingering.
                        if !controller.session.shows_topics(chat_id) {
                            let handler = controller.on_close.borrow().clone();
                            if let Some(handler) = handler {
                                controller
                                    .announcer
                                    .announce(Class::Urgent, &t!("topics-turned-off"));
                                handler();
                            }
                            return;
                        }
                        if let Some(chat) = controller.session.store.chat(chat_id) {
                            if !chat.title.trim().is_empty() {
                                controller.heading.set_label(&chat.title);
                            }
                        }
                        Self::update_new_button(&controller);
                    }
                    _ => {}
                }
            }
        });
        *controller.events_task.borrow_mut() = Some(task);
    }

    /// Re-reads one topic and patches its row in place, so the reading
    /// position never moves — the same rule the history's selection toggle
    /// follows.
    async fn refresh_topic(controller: &Rc<Controller>, topic_id: ForumTopicId) {
        let chat_id = controller.chat_id.get();
        let result = controller.session.forum_topic(chat_id, topic_id).await;
        // The reader may have moved to another forum while this was out, and
        // topic ids repeat between forums — General's is the same in all of
        // them. Nothing below may touch a list that is not this forum's.
        if controller.chat_id.get() != chat_id {
            return;
        }
        let topic = match result {
            Ok(topic) => topic,
            Err(error) if topic_is_gone(&error) => {
                Self::remove_topic(controller, topic_id);
                return;
            }
            // A timeout, a lost connection or a flood wait says nothing
            // about the topic; its row stays as it was.
            Err(error) => {
                tracing::warn!(%error, "re-reading a forum topic failed");
                return;
            }
        };
        if !topics::is_listed(&topic, controller.manages_topics()) {
            Self::remove_topic(controller, topic_id);
            return;
        }
        let index = controller
            .rows
            .borrow()
            .iter()
            .position(|row| row.as_ref().is_some_and(|row| row.info.id == topic_id));
        match index {
            Some(index) => {
                if let Some(row) = controller.list.row_at_index(index as i32) {
                    set_row_label(&row, &tg_summary::topic_row_label(&topic));
                }
                controller.rows.borrow_mut()[index] = Some(topic);
            }
            // A topic the list does not hold. New, or lifted to the top by a
            // new message, it lands among the rows drawn, and reloading is
            // the honest answer: its place is TDLib's to decide, and guessing
            // it would put the topic in the wrong place. Past the last row
            // while pages remain, it belongs to a page not yet loaded and
            // arrives with it — reloading for every message there would
            // throw away the pages the reader had loaded.
            None => {
                let more_to_load =
                    !controller.exhausted.get() || controller.rows.borrow().len() >= MAX_ROWS;
                let reload = {
                    let rows = controller.rows.borrow();
                    let last = rows.iter().rev().find_map(Option::as_ref);
                    topics::update_needs_reload(&topic, last, more_to_load)
                };
                if reload {
                    Self::reload(controller);
                }
            }
        }
    }

    fn remove_topic(controller: &Rc<Controller>, topic_id: ForumTopicId) {
        let index = controller
            .rows
            .borrow()
            .iter()
            .position(|row| row.as_ref().is_some_and(|row| row.info.id == topic_id));
        let Some(index) = index else {
            return;
        };
        if let Some(row) = controller.list.row_at_index(index as i32) {
            controller.list.remove(&row);
        }
        controller.rows.borrow_mut().remove(index);
        Self::set_summary(controller);
    }

    fn reload(controller: &Rc<Controller>) {
        // The rows are about to go. If the reader is on one, keep their place
        // by topic, not by position; if they are elsewhere — typing a search,
        // or in a topic's conversation — this reload is not theirs to follow.
        //
        // Whoever asked for this reload may already have said where focus
        // goes — an opening (the top) or a save (the saved topic) — and that
        // stands. A "Load more" still in the air does not: its row goes with
        // every other, and the reader may have left the list since pressing
        // it. Kept, its index would pull focus onto whatever row of the fresh
        // list has that number, or into the list mid-search.
        let decided = matches!(
            *controller.resume.borrow(),
            Some(Resume::First | Resume::Topic { .. })
        );
        if !decided {
            let place = Self::focus_in_list(controller)
                .then(|| Self::focused_place(controller))
                .flatten();
            controller.resume.replace(place);
        }
        controller.offset.set(ForumTopicOffset::default());
        controller.exhausted.set(false);
        controller.total.set(0);
        controller.rows.borrow_mut().clear();
        controller.more_row.replace(None);
        while let Some(row) = controller.list.first_child() {
            controller.list.remove(&row);
        }
        controller.status.set_label(&t!("common-loading"));
        Self::load(controller);
    }

    fn load(controller: &Rc<Controller>) {
        let chat_id = controller.chat_id.get();
        // The generation moves *first*, so a request already in flight is
        // stale from this moment. Bumping it after the busy check would leave
        // the old one current, and its answer would repopulate the list for a
        // query — or a whole forum — the user has left.
        let generation = controller.generation.get() + 1;
        controller.generation.set(generation);
        if chat_id == 0 || controller.exhausted.get() {
            return;
        }
        if controller.loading.get() {
            controller.pending.set(true);
            return;
        }
        controller.loading.set(true);
        let query = controller.search.text().to_string();
        let offset = controller.offset.get();
        let controller = Rc::clone(controller);
        glib::spawn_future_local(async move {
            let result = controller
                .session
                .forum_topics(chat_id, &query, offset, PAGE)
                .await;
            controller.loading.set(false);
            if controller.generation.get() != generation || controller.chat_id.get() != chat_id {
                if controller.pending.replace(false) {
                    // The load that replaces this one carries the place to
                    // return to.
                    Self::load(&controller);
                } else {
                    // Nothing follows to carry it; kept, it would wait for
                    // some unrelated load and pull focus then.
                    controller.resume.replace(None);
                }
                return;
            }
            controller.pending.set(false);
            let page = match result {
                Ok(page) => page,
                Err(error) => {
                    tracing::warn!(%error, "loading forum topics failed");
                    // The place to return to belonged to this load. Kept,
                    // the next one — a search typed into the entry — would
                    // pull focus into the list mid-word, and `reload` would
                    // stop recording where the reader is.
                    let resume = controller.resume.replace(None);
                    controller.status.set_label(&t!("topics-load-failed"));
                    controller.announcer.announce(
                        Class::Urgent,
                        &t!("topics-load-failed-detail", error = error.to_string()),
                    );
                    // "Load more" failing leaves its row, and focus on it. A
                    // reload or an opening took every row, the reader's with
                    // it: the list itself keeps the keyboard in this surface,
                    // where Escape still leads back.
                    if matches!(resume, Some(Resume::First | Resume::Topic { .. })) {
                        focus::focus_list(&controller.list);
                    }
                    return;
                }
            };
            if let Some(row) = controller.more_row.borrow_mut().take() {
                controller.list.remove(&row);
                controller.rows.borrow_mut().pop();
            }
            // Counted before the filter below: the end of the list is what the
            // server says, not what is left to draw.
            let returned = page.topics.len();
            // A hidden General topic stays for someone who can manage topics:
            // its row carries the only Unhide there is.
            let manages = controller.manages_topics();
            let mut topics: Vec<ForumTopic> = page
                .topics
                .into_iter()
                .filter(|topic| topics::is_listed(topic, manages))
                .collect();
            topics::sort(&mut topics);
            for topic in &topics {
                append_row(&controller.list, &tg_summary::topic_row_label(topic));
                controller.rows.borrow_mut().push(Some(topic.clone()));
            }
            controller.total.set(page.total_count);
            if !more_to_load(returned, controller.rows.borrow().len()) {
                controller.exhausted.set(true);
            } else {
                controller.offset.set(ForumTopicOffset {
                    date: page.next_offset_date,
                    message_id: page.next_offset_message_id,
                    topic_id: page.next_offset_topic_id,
                });
                let row = append_row(&controller.list, &t!("topics-load-more"));
                *controller.more_row.borrow_mut() = Some(row);
                controller.rows.borrow_mut().push(None);
            }
            Self::set_summary(&controller);
            Self::resume_focus(&controller);
        });
    }

    /// Whether the keyboard is on this list right now.
    fn focus_in_list(controller: &Rc<Controller>) -> bool {
        controller
            .list
            .root()
            .and_downcast::<gtk::Window>()
            .is_some_and(|window| focus::is_within(&window, &[controller.list.clone().upcast()]))
    }

    /// Puts focus where the load that just landed was asked to leave it, and
    /// nowhere otherwise. "Load more" removed the row it was activated from;
    /// a reload removed every row.
    fn resume_focus(controller: &Rc<Controller>) {
        let Some(resume) = controller.resume.borrow_mut().take() else {
            return;
        };
        let index = match resume {
            Resume::First => 0,
            Resume::At(index) => index,
            Resume::Topic { id, index } => controller
                .rows
                .borrow()
                .iter()
                .position(|row| row.as_ref().is_some_and(|topic| topic.info.id == id))
                .unwrap_or(index),
        };
        let count = controller.rows.borrow().len();
        match controller
            .list
            .row_at_index(index.min(count.saturating_sub(1)) as i32)
        {
            Some(row) => {
                row.grab_focus();
            }
            None => {
                focus::focus_list(&controller.list);
            }
        }
    }

    fn set_summary(controller: &Rc<Controller>) {
        let shown = controller
            .rows
            .borrow()
            .iter()
            .filter(|row| row.is_some())
            .count();
        let searching = !controller.search.text().is_empty();
        controller.status.set_label(&tg_summary::topic_list_summary(
            shown,
            // The server's own total, not the number drawn: a forum with more
            // than one page would otherwise claim to be as big as its first.
            controller.total.get(),
            searching,
            controller.exhausted.get() && controller.total.get() > shown as i64,
        ));
    }

    fn update_new_button(controller: &Rc<Controller>) {
        let chat_id = controller.chat_id.get();
        let visible = controller.session.store.chat(chat_id).is_some_and(|chat| {
            // The member's *effective* status, which for a restricted
            // member is their own permission rather than the chat's.
            let status = controller
                .session
                .store
                .member_status(&chat)
                .unwrap_or(ChatMemberStatus::Member);
            topics::can_create_topic(status, chat.permissions.can_create_topics)
        });
        controller.new_button.set_visible(visible);
    }

    fn activate(controller: &Rc<Controller>, index: usize) {
        let topic = controller.rows.borrow().get(index).cloned().flatten();
        match topic {
            Some(topic) => {
                let handler = controller.on_open.borrow().clone();
                if let Some(handler) = handler {
                    handler(controller.chat_id.get(), topic);
                }
            }
            None => {
                *controller.resume.borrow_mut() = Some(Resume::At(index));
                Self::load(controller);
            }
        }
    }

    /// Where the reader is in the list, as a reload should return them: by
    /// topic on a topic's row, by position on "Load more" — whose row the
    /// reload draws again at the end of the first page.
    fn focused_place(controller: &Rc<Controller>) -> Option<Resume> {
        let row = controller
            .list
            .focus_child()
            .and_downcast::<gtk::ListBoxRow>()
            .or_else(|| controller.list.selected_row())?;
        let index = row.index().max(0) as usize;
        let topic = controller.rows.borrow().get(index).cloned().flatten();
        Some(match topic {
            Some(topic) => Resume::Topic {
                id: topic.info.id,
                index,
            },
            None => Resume::At(index),
        })
    }

    fn focused(controller: &Rc<Controller>) -> Option<(gtk::ListBoxRow, ForumTopic)> {
        let row = controller
            .list
            .focus_child()
            .and_downcast::<gtk::ListBoxRow>()
            .or_else(|| controller.list.selected_row())?;
        let index = row.index().max(0) as usize;
        let topic = controller.rows.borrow().get(index).cloned().flatten()?;
        Some((row, topic))
    }

    fn open_menu(controller: &Rc<Controller>, point: Option<(f64, f64)>) {
        let Some((row, topic)) = Self::focused(controller) else {
            return;
        };
        let Some(chat) = controller.session.store.chat(controller.chat_id.get()) else {
            return;
        };
        let context = TopicContext {
            my_status: controller
                .session
                .store
                .member_status(&chat)
                .unwrap_or(ChatMemberStatus::Member),
            my_id: controller.session.store.my_id(),
            is_general: topic.info.is_general,
            is_closed: topic.info.is_closed,
            is_hidden: topic.info.is_hidden,
            is_pinned: topic.is_pinned,
            is_muted: topic.is_muted,
            is_unread: topics::is_unread(&topic),
            creator_id: topic.info.creator_id,
        };
        let lines = menu::lines(&topics::topic_menu(&context), |action| MenuItem {
            id: action.id().to_owned(),
            label: action.label().to_owned(),
            accelerator: None,
        });
        if lines.is_empty() {
            return;
        }
        let anchor = match point {
            Some((x, y)) => Anchor::Point(x, y),
            None => Anchor::Widget(row.upcast_ref()),
        };
        let acting = Rc::clone(controller);
        let closing = Rc::clone(controller);
        let name = topic.info.name.clone();
        menu::present(
            &controller.list,
            anchor,
            lines,
            &t!("topics-menu-title", name = name),
            move |id| Self::run_action(&acting, id, &topic),
            move || {
                if let Some(row) = closing.list.focus_child().and_downcast::<gtk::ListBoxRow>() {
                    row.grab_focus();
                } else {
                    focus::focus_list(&closing.list);
                }
            },
        );
    }

    fn run_action(controller: &Rc<Controller>, id: &str, topic: &ForumTopic) {
        let action = [
            TopicAction::Open,
            TopicAction::Edit,
            TopicAction::Pin,
            TopicAction::Unpin,
            TopicAction::Close,
            TopicAction::Reopen,
            TopicAction::Hide,
            TopicAction::Unhide,
            TopicAction::Mute,
            TopicAction::Unmute,
            TopicAction::MarkRead,
            TopicAction::Delete,
        ]
        .into_iter()
        .find(|action| action.id() == id);
        let Some(action) = action else {
            return;
        };
        match action {
            TopicAction::Open => {
                let handler = controller.on_open.borrow().clone();
                if let Some(handler) = handler {
                    handler(controller.chat_id.get(), topic.clone());
                }
            }
            TopicAction::Edit => Self::present_editor(controller, Some(topic.clone())),
            TopicAction::Delete => Self::confirm_delete(controller, topic.clone()),
            _ => Self::apply(controller, action, topic.clone()),
        }
    }

    /// Runs one toggle and reports its outcome. Nothing is redrawn here: the
    /// server answers with `updateForumTopic`, which the subscription turns
    /// into a re-read of exactly that row.
    fn apply(controller: &Rc<Controller>, action: TopicAction, topic: ForumTopic) {
        // The forum the menu was opened in, read now rather than when the
        // task first runs.
        let chat_id = controller.chat_id.get();
        let controller = Rc::clone(controller);
        glib::spawn_future_local(async move {
            let id = topic.info.id;
            let session = &controller.session;
            let result = match action {
                TopicAction::Pin => session.set_forum_topic_pinned(chat_id, id, true).await,
                TopicAction::Unpin => session.set_forum_topic_pinned(chat_id, id, false).await,
                TopicAction::Close => session.set_forum_topic_closed(chat_id, id, true).await,
                TopicAction::Reopen => session.set_forum_topic_closed(chat_id, id, false).await,
                // Hiding takes no topic id: it is the General topic's own
                // request, and there is only one General topic per chat.
                TopicAction::Hide => session.set_general_topic_hidden(chat_id, true).await,
                TopicAction::Unhide => session.set_general_topic_hidden(chat_id, false).await,
                TopicAction::Mute => session.set_forum_topic_muted(chat_id, id, true).await,
                TopicAction::Unmute => session.set_forum_topic_muted(chat_id, id, false).await,
                TopicAction::MarkRead => {
                    session
                        .read_forum_topic(
                            chat_id,
                            id,
                            topic.last_message.as_ref().map(|m| m.id).unwrap_or(0),
                        )
                        .await
                }
                _ => return,
            };
            // The outcome names the topic, whichever way it went: the row's
            // state, counts and last message are the row's own.
            let name = tg_summary::topic_name(&topic);
            match result {
                Ok(()) => controller.announcer.announce(
                    Class::Info,
                    &tg_summary::topic_action_announcement(&name, action),
                ),
                Err(error) => controller.announcer.announce(
                    Class::Urgent,
                    &t!(
                        "topics-change-failed",
                        name = name.as_str(),
                        error = error.to_string()
                    ),
                ),
            }
        });
    }

    fn confirm_delete(controller: &Rc<Controller>, topic: ForumTopic) {
        let dialog = adw::AlertDialog::new(
            Some(&t!(
                "topics-delete-heading",
                name = topic.info.name.as_str()
            )),
            Some(&tg_summary::topic_delete_body(&topic.info.name)),
        );
        dialog.add_response("cancel", &t!("common-cancel"));
        dialog.add_response("delete", &t!("topics-delete"));
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        // Cancel is the default: Enter must not delete a topic and everything
        // in it.
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        // The forum the question is about, fixed before it is asked. While
        // it is up the surface can close (topics turned off elsewhere) or
        // another forum can open; read afterwards, the id would be 0, or the
        // same topic id would name a topic there — General's is the same in
        // every forum. The answer is about this forum's topic, and its
        // outcome is said whichever list is on screen by then.
        let chat_id = controller.chat_id.get();
        let controller = Rc::clone(controller);
        glib::spawn_future_local(async move {
            controller
                .dialogs_open
                .set(controller.dialogs_open.get() + 1);
            let answer = dialog.choose_future(Some(&controller.window)).await;
            controller
                .dialogs_open
                .set(controller.dialogs_open.get().saturating_sub(1));
            if answer != "delete" {
                return;
            }
            match controller
                .session
                .delete_forum_topic(chat_id, topic.info.id)
                .await
            {
                Ok(()) => {
                    controller.announcer.announce(
                        Class::Info,
                        &tg_summary::topic_action_announcement(
                            &topic.info.name,
                            TopicAction::Delete,
                        ),
                    );
                    // TDLib publishes no update for a topic that is gone.
                    if controller.chat_id.get() == chat_id {
                        Self::remove_topic(&controller, topic.info.id);
                        focus::focus_list(&controller.list);
                    }
                }
                Err(error) => controller.announcer.announce(
                    Class::Urgent,
                    &t!(
                        "topics-delete-failed",
                        name = topic.info.name.as_str(),
                        error = error.to_string()
                    ),
                ),
            }
        });
    }

    /// The create/rename dialog. `existing` is `None` for a new topic.
    fn present_editor(controller: &Rc<Controller>, existing: Option<ForumTopic>) {
        let editing = existing.is_some();
        let window = gtk::Window::builder()
            .transient_for(&controller.window)
            .modal(true)
            .title(if editing {
                t!("topics-edit-title")
            } else {
                t!("topics-new-title")
            })
            .default_width(420)
            .build();
        window.update_property(&[gtk::accessible::Property::Modal(true)]);

        let content = crate::widgets::dialog_content(10);
        content.append(
            &gtk::Label::builder()
                .label(if editing {
                    t!("topics-edit-title")
                } else {
                    t!("topics-new-title")
                })
                .wrap(true)
                .xalign(0.0)
                .css_classes(["title-3"])
                .accessible_role(gtk::AccessibleRole::Heading)
                .build(),
        );

        let name_label = gtk::Label::builder()
            .label(t!("topics-name"))
            .xalign(0.0)
            .build();
        let name = gtk::Entry::builder()
            .text(
                existing
                    .as_ref()
                    .map(|topic| topic.info.name.as_str())
                    .unwrap_or(""),
            )
            .build();
        name.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
            name_label.upcast_ref()
        ])]);
        content.append(&name_label);
        content.append(&name);

        // The colour list only exists for a new topic: `editForumTopic`
        // changes the custom emoji, never the colour, so a chooser there
        // would be a control that changes nothing.
        let colors = (!editing).then(|| {
            let label = gtk::Label::builder()
                .label(t!("topics-colour"))
                .xalign(0.0)
                .build();
            let names: Vec<String> = topics::TOPIC_COLORS
                .iter()
                .map(|color| tg_summary::topic_color_label(*color))
                .collect();
            let choice =
                gtk::DropDown::from_strings(&names.iter().map(String::as_str).collect::<Vec<_>>());
            choice.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.append(&label);
            row.append(&choice);
            content.append(&row);
            choice
        });

        let status = crate::widgets::status_label("");
        content.append(&status);

        let buttons = crate::widgets::button_row();
        let cancel = gtk::Button::with_label(&t!("common-cancel"));
        let save = gtk::Button::builder()
            .label(if editing {
                t!("common-save")
            } else {
                t!("common-create")
            })
            .css_classes(["suggested-action"])
            .sensitive(false)
            .build();
        buttons.append(&cancel);
        buttons.append(&save);
        content.append(&buttons);
        window.set_child(Some(&content));

        // The name is checked as it is typed and the reason is a `Status`,
        // because TDLib's own rejection would arrive after the dialog closed.
        let validate = {
            let name = name.clone();
            let save = save.clone();
            let status = status.clone();
            move || {
                match topics::topic_name_problem(&name.text()) {
                    Some(problem) => {
                        // An empty box on a dialog just opened is not an
                        // error yet; it only disables the button.
                        if !name.text().is_empty() {
                            status.set_label(&tg_summary::topic_name_problem_text(problem));
                        } else {
                            status.set_label("");
                        }
                        save.set_sensitive(false);
                    }
                    None => {
                        status.set_label("");
                        save.set_sensitive(true);
                    }
                }
            }
        };
        validate();
        name.connect_changed({
            let validate = validate.clone();
            move |_| validate()
        });

        crate::widgets::close_on_click(&cancel, &window);
        // The forum this dialog creates in or renames in, fixed now: the
        // surface may close or move to another forum while it is up, and the
        // write still belongs to the forum it was asked in.
        let chat_id = controller.chat_id.get();
        // One write at a time. A flag rather than an insensitive Save: the
        // keyboard is on Save when it is pressed, an insensitive button drops
        // that focus, and after a refusal it would be nowhere (invariant 65).
        let busy = Rc::new(Cell::new(false));
        save.connect_clicked({
            let controller = Rc::clone(controller);
            // Weak: the button is inside this window, and a strong reference
            // would be a cycle that kept the window after it closed.
            let window = window.downgrade();
            let name = name.clone();
            let status = status.clone();
            let colors = colors.clone();
            move |_| {
                let text = name.text().trim().to_owned();
                if busy.get() || topics::topic_name_problem(&text).is_some() {
                    return;
                }
                let color = colors
                    .as_ref()
                    .and_then(|choice| {
                        topics::TOPIC_COLORS
                            .get(choice.selected() as usize)
                            .copied()
                    })
                    .unwrap_or(topics::TOPIC_COLORS[0]);
                busy.set(true);
                status.set_label(&t!("topics-saving"));
                let controller = Rc::clone(&controller);
                let window = window.clone();
                let status = status.clone();
                let busy = Rc::clone(&busy);
                let existing = existing.clone();
                glib::spawn_future_local(async move {
                    let result = match &existing {
                        Some(topic) => controller
                            .session
                            // The icon is left alone: passing `None` keeps
                            // whatever emoji the topic has, where passing 0
                            // would clear it.
                            .edit_forum_topic(chat_id, topic.info.id, &text, None)
                            .await
                            .map(|()| None),
                        None => controller
                            .session
                            .create_forum_topic(
                                chat_id,
                                &text,
                                tg_core::types::ForumTopicIcon {
                                    color,
                                    custom_emoji_id: 0,
                                },
                            )
                            .await
                            .map(Some),
                    };
                    match result {
                        Ok(created) => {
                            // Closed before it is said, so the announcement
                            // comes from the window the user is back in.
                            if let Some(window) = window.upgrade() {
                                window.close();
                            }
                            controller.announcer.announce(
                                Class::Info,
                                &if created.is_some() {
                                    t!("topics-created", name = text.as_str())
                                } else {
                                    t!("topics-renamed", name = text.as_str())
                                },
                            );
                            // The list is redrawn only if it still shows the
                            // forum this was saved in.
                            if controller.chat_id.get() != chat_id {
                                return;
                            }
                            // Focus follows the topic just saved: the dialog
                            // was opened from the list, and the reload is
                            // about to replace the row it came from.
                            let id = created
                                .as_ref()
                                .map(|info| info.id)
                                .or(existing.as_ref().map(|topic| topic.info.id));
                            if let Some(id) = id {
                                let index = controller
                                    .rows
                                    .borrow()
                                    .iter()
                                    .position(|row| {
                                        row.as_ref().is_some_and(|topic| topic.info.id == id)
                                    })
                                    .unwrap_or(0);
                                *controller.resume.borrow_mut() = Some(Resume::Topic { id, index });
                            }
                            Self::reload(&controller);
                        }
                        Err(error) => {
                            let message = t!("topics-save-failed", error = error.to_string());
                            status.set_label(&message);
                            controller.announcer.announce(Class::Urgent, &message);
                            busy.set(false);
                        }
                    }
                });
            }
        });

        // Counted down on `destroy`, not `close-request`: a window can go
        // without asking to close (its parent destroyed, `destroy()` called),
        // and Escape must not stay dead behind it.
        controller
            .dialogs_open
            .set(controller.dialogs_open.get() + 1);
        let closing = Rc::clone(controller);
        window.connect_destroy(move |_| {
            closing
                .dialogs_open
                .set(closing.dialogs_open.get().saturating_sub(1));
        });
        crate::focus::wire_escape(&window);
        // A refusal is said while the dialog stays open (invariant 61).
        controller.announcer.add_root(&window);
        window.present();
        name.grab_focus();
    }
}

/// Escape and the context-menu key. Escape is bound on the *list* rather
/// than on the window, so a dialog of this surface's own — the editor, the
/// delete question — still owns it while it is up, which is the same rule the
/// conversation follows.
fn wire_keys(controller: &Rc<Controller>) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed({
        // Weak: these controllers live on the list the controller owns.
        let controller = Rc::downgrade(controller);
        move |_, key, _, state| {
            let Some(controller) = controller.upgrade() else {
                return glib::Propagation::Proceed;
            };
            // A topic's menu is parented to this list, so its keys pass
            // through here first: Escape there closes the menu, not the
            // list, and the Menu key does not stack a second menu
            // (invariant 62). The list's window is asked, not the shell's,
            // because split view moves the list into its own window.
            if controller
                .list
                .root()
                .and_downcast::<gtk::Window>()
                .is_some_and(|window| focus::focus_is_inside_popover(&window))
            {
                return glib::Propagation::Proceed;
            }
            if menu::is_context_menu_key(key, state) {
                Controller::open_menu(&controller, None);
                return glib::Propagation::Stop;
            }
            if key == gtk::gdk::Key::Escape && controller.dialogs_open.get() == 0 {
                let handler = controller.on_close.borrow().clone();
                if let Some(handler) = handler {
                    handler();
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        }
    });
    controller.list.add_controller(keys);

    let click = gtk::GestureClick::new();
    click.set_button(gtk::gdk::BUTTON_SECONDARY);
    click.connect_pressed({
        let controller = Rc::downgrade(controller);
        move |_, _, x, y| {
            let Some(controller) = controller.upgrade() else {
                return;
            };
            // A click below the last row is on no topic. Opening the menu
            // anyway would offer the focused or selected topic's actions at
            // a place that is not that topic.
            let Some(row) = controller.list.row_at_y(y as i32) else {
                return;
            };
            row.grab_focus();
            controller.list.select_row(Some(&row));
            Controller::open_menu(&controller, Some((x, y)));
        }
    });
    controller.list.add_controller(click);
}

/// Whether a page that just landed leaves more to load after it.
///
/// TDLib pages topics by a three-part cursor and signals the end by
/// returning nothing, not by a flag — so `returned` is what the server sent,
/// before any filtering. A page whose only topic was a hidden General is not
/// the last one, though it adds no row. The list is also bounded like the
/// other paged lists here, so the GTK and AT-SPI trees stay a size a screen
/// reader can cross.
fn more_to_load(returned: usize, rows: usize) -> bool {
    returned > 0 && rows < MAX_ROWS
}

fn set_row_label(row: &gtk::ListBoxRow, narration: &str) {
    if let Some(label) = row.child().and_downcast::<gtk::Label>() {
        label.set_label(narration);
    }
    row.update_property(&[gtk::accessible::Property::Label(narration)]);
}

/// Whether re-reading a topic failed because the topic is gone.
///
/// TDLib answers `getForumTopic` for a deleted topic with an empty result,
/// which reaches a client as 404 (`ForumTopicManager::on_get_forum_topic`
/// sets a null value, `Td::send_result` turns that into "Not Found"); the
/// server's own words for an id that names nothing are `TOPIC_ID_INVALID`
/// and `TOPIC_DELETED`. Anything else — a timeout, a lost connection, a
/// flood wait — says nothing about the topic.
pub(crate) fn topic_is_gone(error: &TdError) -> bool {
    match error {
        TdError::Api { code: 404, .. } => true,
        TdError::Api { message, .. } => {
            message.contains("TOPIC_ID_INVALID") || message.contains("TOPIC_DELETED")
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn api(code: i32, message: &str) -> TdError {
        TdError::Api {
            code,
            message: message.to_owned(),
        }
    }

    #[test]
    fn only_an_empty_answer_or_the_row_cap_ends_the_list() {
        // The server's empty page is the end.
        assert!(!more_to_load(0, 12));
        // A page the filter emptied — only the hidden General topic — is not.
        assert!(more_to_load(1, 40));
        assert!(more_to_load(PAGE as usize, 40));
        // The row cap ends it whatever the server has left.
        assert!(!more_to_load(PAGE as usize, MAX_ROWS));
    }

    #[test]
    fn only_a_missing_topic_removes_its_row() {
        assert!(topic_is_gone(&api(404, "Not Found")));
        assert!(topic_is_gone(&api(400, "TOPIC_ID_INVALID")));
        assert!(topic_is_gone(&api(400, "TOPIC_DELETED")));

        assert!(!topic_is_gone(&api(420, "FLOOD_WAIT_30")));
        assert!(!topic_is_gone(&api(500, "Request timeout")));
        assert!(!topic_is_gone(&api(400, "CHANNEL_PRIVATE")));
        assert!(!topic_is_gone(&TdError::ClientClosed));
    }
}
