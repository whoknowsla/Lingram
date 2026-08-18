//! Chat search UI: an entry above the chat list whose results replace the
//! list while a query is active (`subsystem-search.md`).
//!
//! Results are sectioned exactly like Unigram's — known chats first, then
//! public chats matched by username, which is how you reach and message
//! someone you have never talked to.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use glib::clone;
use gtk::prelude::*;
use tg_core::search::{build_rows, result_count, SearchRow};
use tg_core::types::{ChatId, ChatKind, UserKind};
use tg_core::Session;
use tg_summary::ChatRowFacts;

use crate::announcer::{Announcer, Class};
use crate::focus;

/// Unigram debounces the query by `Constants.TypingTimeout` before hitting
/// the network; the same delay keeps a screen reader from being flooded with
/// intermediate result counts.
const DEBOUNCE_MS: u64 = 300;

type OpenHandler = Rc<dyn Fn(ChatId)>;
type ActiveHandler = Rc<dyn Fn(bool)>;

pub struct Search {
    pub entry: gtk::SearchEntry,
    pub results: gtk::Widget,
    pub list: gtk::ListBox,
    inner: Rc<Inner>,
}

struct Inner {
    session: Arc<Session>,
    announcer: Announcer,
    entry: gtk::SearchEntry,
    list: gtk::ListBox,
    /// Chat id per rendered row index; `None` for section headers.
    rows: RefCell<Vec<Option<ChatId>>>,
    /// Only the newest query may publish results.
    generation: Cell<u64>,
    timer: RefCell<Option<glib::SourceId>>,
    on_open: RefCell<Option<OpenHandler>>,
    on_query_change: RefCell<Option<ActiveHandler>>,
}

pub fn build(session: &Arc<Session>, announcer: &Announcer) -> Search {
    let entry = gtk::SearchEntry::builder()
        .placeholder_text("Search chats or @username")
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(6)
        .margin_end(6)
        .build();
    const SEARCH_KEYS: &str =
        "Type a name or @username. Down moves to the results, Escape clears the search.";
    entry.update_property(&[
        gtk::accessible::Property::Label("Search chats"),
        gtk::accessible::Property::Description(SEARCH_KEYS),
    ]);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["navigation-sidebar"])
        .build();
    list.update_property(&[gtk::accessible::Property::Label("Search results")]);

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .vexpand(true)
        .build();

    let inner = Rc::new(Inner {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        entry: entry.clone(),
        list: list.clone(),
        rows: RefCell::new(Vec::new()),
        generation: Cell::new(0),
        timer: RefCell::new(None),
        on_open: RefCell::new(None),
        on_query_change: RefCell::new(None),
    });

    entry.connect_search_changed(clone!(
        #[strong]
        inner,
        move |entry| {
            let query = entry.text().to_string();
            let active = !query.trim().is_empty();
            if let Some(handler) = inner.on_query_change.borrow().clone() {
                handler(active);
            }
            if !active {
                inner.generation.set(inner.generation.get() + 1);
                clear_results(&inner);
                return;
            }
            schedule_query(&inner, query);
        }
    ));

    // Down from the entry steps into the results, so the whole flow is
    // type-then-arrow without hunting for the list.
    let entry_keys = gtk::EventControllerKey::new();
    entry_keys.connect_key_pressed(clone!(
        #[strong]
        inner,
        move |_, key, _, _| {
            use gtk::gdk::Key;
            match key {
                Key::Down | Key::KP_Down => {
                    if let Some(row) = first_result_row(&inner) {
                        row.grab_focus();
                        return glib::Propagation::Stop;
                    }
                    glib::Propagation::Proceed
                }
                _ => glib::Propagation::Proceed,
            }
        }
    ));
    entry.add_controller(entry_keys);

    list.connect_row_activated(clone!(
        #[strong]
        inner,
        move |_, row| {
            let index = row.index();
            let chat_id = inner.rows.borrow().get(index as usize).copied().flatten();
            if let (Some(chat_id), Some(handler)) = (chat_id, inner.on_open.borrow().clone()) {
                handler(chat_id);
            }
        }
    ));

    focus::ignore_horizontal_arrows(&list);

    Search {
        entry,
        results: scroller.upcast(),
        list,
        inner,
    }
}

impl Search {
    /// Called with the chat id when a result is activated.
    pub fn connect_open(&self, handler: impl Fn(ChatId) + 'static) {
        *self.inner.on_open.borrow_mut() = Some(Rc::new(handler));
    }

    /// Called with `true` when a query becomes active and `false` when the
    /// search is cleared, so the shell can swap the sidebar contents.
    pub fn connect_active(&self, handler: impl Fn(bool) + 'static) {
        *self.inner.on_query_change.borrow_mut() = Some(Rc::new(handler));
    }

    /// Clears the query and hands focus back to the entry.
    pub fn reset(&self) {
        self.inner.entry.set_text("");
    }

    pub fn has_query(&self) -> bool {
        !self.inner.entry.text().trim().is_empty()
    }
}

fn schedule_query(inner: &Rc<Inner>, query: String) {
    if let Some(timer) = inner.timer.borrow_mut().take() {
        timer.remove();
    }
    let weak = Rc::downgrade(inner);
    let id = glib::timeout_add_local_once(Duration::from_millis(DEBOUNCE_MS), move || {
        let Some(inner) = weak.upgrade() else {
            return;
        };
        inner.timer.borrow_mut().take();
        run_query(&inner, query);
    });
    *inner.timer.borrow_mut() = Some(id);
}

fn run_query(inner: &Rc<Inner>, query: String) {
    let generation = inner.generation.get() + 1;
    inner.generation.set(generation);
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let results = inner.session.search_chats(&query).await;
            // A newer query started while this one was in flight.
            if inner.generation.get() != generation {
                return;
            }
            let rows = build_rows(&results);
            let count = result_count(&rows);
            render(&inner, &rows);
            let message = match count {
                0 => format!("No results for {query}"),
                1 => "1 result".to_owned(),
                n => format!("{n} results"),
            };
            inner.announcer.announce(Class::Info, &message);
        }
    ));
}

fn clear_results(inner: &Rc<Inner>) {
    while let Some(child) = inner.list.first_child() {
        inner.list.remove(&child);
    }
    inner.rows.borrow_mut().clear();
}

fn first_result_row(inner: &Rc<Inner>) -> Option<gtk::ListBoxRow> {
    let index = inner.rows.borrow().iter().position(Option::is_some)?;
    inner.list.row_at_index(index as i32)
}

fn render(inner: &Rc<Inner>, rows: &[SearchRow]) {
    clear_results(inner);
    let now = now_unix();
    for row in rows {
        match row {
            SearchRow::Header(section) => {
                let label = gtk::Label::builder()
                    .label(section.title())
                    .halign(gtk::Align::Start)
                    .css_classes(["dim-label", "caption-heading"])
                    .margin_top(8)
                    .margin_start(8)
                    .margin_bottom(2)
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build();
                let widget_row = gtk::ListBoxRow::builder()
                    .child(&label)
                    .activatable(false)
                    .selectable(false)
                    .build();
                widget_row.update_property(&[gtk::accessible::Property::Label(section.title())]);
                inner.list.append(&widget_row);
                inner.rows.borrow_mut().push(None);
            }
            SearchRow::Chat(chat) => {
                let facts = facts_for(inner, chat);
                let title = gtk::Label::builder()
                    .label(tg_summary::chat_display_title(chat, &facts))
                    .halign(gtk::Align::Start)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .margin_top(6)
                    .margin_bottom(6)
                    .margin_start(8)
                    .margin_end(8)
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build();
                let widget_row = gtk::ListBoxRow::builder().child(&title).build();
                // One node per row, like every other list in the app.
                widget_row.update_property(&[gtk::accessible::Property::Label(
                    &tg_summary::chat_row_label(chat, &facts, now),
                )]);
                inner.list.append(&widget_row);
                inner.rows.borrow_mut().push(Some(chat.id));
            }
        }
    }
}

fn facts_for(inner: &Rc<Inner>, chat: &tg_core::types::Chat) -> ChatRowFacts {
    let my_id = inner.session.store.my_id();
    let mut facts = ChatRowFacts::default();
    if let ChatKind::Private { user_id } | ChatKind::Secret { user_id, .. } = chat.kind {
        facts.is_saved_messages = user_id == my_id && user_id != 0;
        if let Some(user) = inner.session.store.user(user_id) {
            facts.is_bot = user.kind == UserKind::Bot;
            facts.is_online = user.is_online && user_id != my_id;
            facts.fallback_title = user.full_name();
        }
    }
    facts.secret_chat = chat
        .kind
        .secret_chat_id()
        .and_then(|id| inner.session.store.secret_chat(id));
    facts
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
