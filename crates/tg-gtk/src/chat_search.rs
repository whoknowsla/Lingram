//! Accessible in-conversation message search.
//!
//! Unigram searches through TDLib, keeps only the newest debounced query,
//! and jumps the existing history window to an activated hit. This dialog
//! follows that behavior while presenting all hits as one arrow-navigable
//! list and exposing pagination as a final, explicit row.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use glib::clone;
use gtk::prelude::*;
use tg_core::types::{ChatId, ChatMessageSearchOffset, Message, MessageId, MessageTopic};
use tg_core::Session;

use crate::announcer::{Announcer, Class};
use crate::focus;

const DEBOUNCE_MS: u64 = 300;
const PAGE_SIZE: i64 = 50;

#[derive(Debug, Clone, Copy)]
enum SearchRow {
    Message(MessageId),
    More,
}

struct Inner {
    session: Arc<Session>,
    announcer: Announcer,
    list: gtk::ListBox,
    status: gtk::Label,
    rows: RefCell<Vec<SearchRow>>,
    next: RefCell<Option<ChatMessageSearchOffset>>,
    query: RefCell<String>,
    generation: Cell<u64>,
    loading: Cell<bool>,
    timer: RefCell<Option<glib::SourceId>>,
    chat_id: ChatId,
    topic: Option<MessageTopic>,
    on_open: Rc<dyn Fn(MessageId)>,
}

pub struct SearchScope<'a> {
    pub chat_id: ChatId,
    pub topic: Option<MessageTopic>,
    pub chat_title: &'a str,
}

pub fn present(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    scope: SearchScope<'_>,
    on_open: impl Fn(MessageId) + 'static,
    on_close: impl Fn() + 'static,
) {
    let SearchScope {
        chat_id,
        topic,
        chat_title,
    } = scope;
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(format!("Search in {chat_title}"))
        .default_width(620)
        .default_height(520)
        .build();
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.set_margin_end(12);

    let entry = gtk::SearchEntry::builder()
        .placeholder_text("Search messages")
        .build();
    entry.update_property(&[
        gtk::accessible::Property::Label(&format!("Search messages in {chat_title}")),
        gtk::accessible::Property::Description(
            "Type a word or phrase. Down moves to the results. Escape closes search.",
        ),
    ]);
    root.append(&entry);

    let status = gtk::Label::builder()
        .label("Type a word or phrase to search this conversation")
        .xalign(0.0)
        .wrap(true)
        .build();
    status.set_accessible_role(gtk::AccessibleRole::Status);
    root.append(&status);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label("Message search results"),
        gtk::accessible::Property::Description(
            "Use Up and Down, then Enter to jump to a message. A final Load more row fetches older results.",
        ),
    ]);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&list)
        .build();
    root.append(&scroller);

    let close = gtk::Button::builder()
        .label("Close")
        .halign(gtk::Align::End)
        .build();
    root.append(&close);
    window.set_child(Some(&root));

    let inner = Rc::new(Inner {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        list: list.clone(),
        status,
        rows: RefCell::new(Vec::new()),
        next: RefCell::new(None),
        query: RefCell::new(String::new()),
        generation: Cell::new(0),
        loading: Cell::new(false),
        timer: RefCell::new(None),
        chat_id,
        topic,
        on_open: Rc::new(on_open),
    });

    {
        let weak = Rc::downgrade(&inner);
        entry.connect_search_changed(move |entry| {
            if let Some(inner) = weak.upgrade() {
                schedule_query(&inner, entry.text().to_string());
            }
        });
    }

    let entry_keys = gtk::EventControllerKey::new();
    {
        let weak = Rc::downgrade(&inner);
        entry_keys.connect_key_pressed(move |_, key, _, _| {
            let Some(inner) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            match key {
                gtk::gdk::Key::Down | gtk::gdk::Key::KP_Down => {
                    if focus::focus_list(&inner.list) {
                        glib::Propagation::Stop
                    } else {
                        glib::Propagation::Proceed
                    }
                }
                _ => glib::Propagation::Proceed,
            }
        });
    }
    entry.add_controller(entry_keys);

    {
        let weak = Rc::downgrade(&inner);
        let window = window.downgrade();
        list.connect_row_activated(move |_, row| {
            let Some(inner) = weak.upgrade() else {
                return;
            };
            let action = inner.rows.borrow().get(row.index() as usize).copied();
            match action {
                Some(SearchRow::Message(message_id)) => {
                    if let Some(window) = window.upgrade() {
                        window.close();
                    }
                    (inner.on_open)(message_id);
                }
                Some(SearchRow::More) => load_more(&inner),
                None => {}
            }
        });
    }

    close.connect_clicked(clone!(
        #[weak]
        window,
        move |_| window.close()
    ));
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                window.close();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    ));
    window.add_controller(keys);
    focus::ignore_horizontal_arrows(&list);
    focus::make_single_tab_stop(
        &list,
        {
            let close = close.clone();
            move || Some(close.clone().upcast())
        },
        {
            let entry = entry.clone();
            move || Some(entry.clone().upcast())
        },
    );

    {
        // The modal owns the controller state until it closes. `Inner` does
        // not own the modal, so this strong edge has no reference cycle.
        let inner = Rc::clone(&inner);
        window.connect_close_request(move |_| {
            if let Some(timer) = inner.timer.borrow_mut().take() {
                timer.remove();
            }
            on_close();
            glib::Propagation::Proceed
        });
    }
    window.present();
    entry.grab_focus();
}

fn schedule_query(inner: &Rc<Inner>, query: String) {
    if let Some(timer) = inner.timer.borrow_mut().take() {
        timer.remove();
    }
    let query = query.trim().to_owned();
    let generation = inner.generation.get() + 1;
    inner.generation.set(generation);
    inner.loading.set(false);
    *inner.next.borrow_mut() = None;
    *inner.query.borrow_mut() = query.clone();
    clear_rows(inner);
    if query.is_empty() {
        inner
            .status
            .set_label("Type a word or phrase to search this conversation");
        return;
    }
    inner.status.set_label("Searching…");
    let weak = Rc::downgrade(inner);
    let id = glib::timeout_add_local_once(Duration::from_millis(DEBOUNCE_MS), move || {
        let Some(inner) = weak.upgrade() else {
            return;
        };
        inner.timer.borrow_mut().take();
        request_page(&inner, query, generation, None, false);
    });
    *inner.timer.borrow_mut() = Some(id);
}

fn load_more(inner: &Rc<Inner>) {
    if inner.loading.replace(true) {
        return;
    }
    let Some(next) = inner.next.borrow().clone() else {
        inner.loading.set(false);
        return;
    };
    remove_more_row(inner);
    inner.status.set_label("Loading more results…");
    request_page(
        inner,
        inner.query.borrow().clone(),
        inner.generation.get(),
        Some(next),
        true,
    );
}

fn request_page(
    inner: &Rc<Inner>,
    query: String,
    generation: u64,
    next: Option<ChatMessageSearchOffset>,
    append: bool,
) {
    inner.loading.set(true);
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let result = inner
                .session
                .search_chat_messages(inner.chat_id, inner.topic, &query, next.as_ref(), PAGE_SIZE)
                .await;
            if inner.generation.get() != generation || inner.query.borrow().as_str() != query {
                return;
            }
            inner.loading.set(false);
            match result {
                Ok(page) => {
                    if !append {
                        clear_rows(&inner);
                    }
                    let shown_before = inner
                        .rows
                        .borrow()
                        .iter()
                        .filter(|row| matches!(row, SearchRow::Message(_)))
                        .count();
                    let page_count = page.messages.len();
                    append_messages(&inner, page.messages);
                    *inner.next.borrow_mut() = page.next;
                    if inner.next.borrow().is_some() {
                        append_more_row(&inner);
                    }
                    let shown = inner
                        .rows
                        .borrow()
                        .iter()
                        .filter(|row| matches!(row, SearchRow::Message(_)))
                        .count();
                    let text = if shown == 0 {
                        format!("No results for {query}")
                    } else if page.total_count >= 0 {
                        format!("{shown} of {} results", page.total_count)
                    } else if page_count == 1 {
                        "1 result".to_owned()
                    } else {
                        format!("{shown} results")
                    };
                    inner.status.set_label(&text);
                    inner.announcer.announce(Class::Info, &text);
                    if append {
                        let target = if page_count > 0 {
                            shown_before
                        } else {
                            shown_before.saturating_sub(1)
                        };
                        if let Some(row) = inner.list.row_at_index(target as i32) {
                            row.grab_focus();
                        }
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, "message search failed");
                    inner.status.set_label("Message search failed");
                    inner
                        .announcer
                        .announce(Class::Urgent, &format!("Message search failed: {error}"));
                }
            }
        }
    ));
}

fn append_messages(inner: &Rc<Inner>, messages: Vec<Message>) {
    let now = now_unix();
    for message in messages {
        let sender = inner.session.store.sender_name(&message);
        let narration = tg_summary::message_search_result_label(&message, &sender, now);
        let label = gtk::Label::builder()
            .label(&narration)
            .xalign(0.0)
            .wrap(true)
            .margin_top(8)
            .margin_bottom(8)
            .margin_start(12)
            .margin_end(12)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let row = gtk::ListBoxRow::builder().child(&label).build();
        row.update_property(&[gtk::accessible::Property::Label(&narration)]);
        inner.list.append(&row);
        inner.rows.borrow_mut().push(SearchRow::Message(message.id));
    }
}

fn append_more_row(inner: &Rc<Inner>) {
    let label = gtk::Label::builder()
        .label("Load more results")
        .xalign(0.0)
        .margin_top(10)
        .margin_bottom(10)
        .margin_start(12)
        .margin_end(12)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let row = gtk::ListBoxRow::builder().child(&label).build();
    row.update_property(&[gtk::accessible::Property::Label(
        "Load more message search results",
    )]);
    inner.list.append(&row);
    inner.rows.borrow_mut().push(SearchRow::More);
}

fn remove_more_row(inner: &Rc<Inner>) {
    if matches!(inner.rows.borrow().last(), Some(SearchRow::More)) {
        let index = inner.rows.borrow().len() - 1;
        if let Some(row) = inner.list.row_at_index(index as i32) {
            inner.list.remove(&row);
        }
        inner.rows.borrow_mut().pop();
    }
}

fn clear_rows(inner: &Rc<Inner>) {
    while let Some(child) = inner.list.first_child() {
        inner.list.remove(&child);
    }
    inner.rows.borrow_mut().clear();
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs() as i64
}
