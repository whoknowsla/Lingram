//! Accessible in-conversation message search.
//!
//! The dialog searches through TDLib, keeps only the newest debounced query,
//! and jumps the existing history window to an activated hit. It presents
//! all hits as one arrow-navigable list and exposes pagination as a final,
//! explicit row.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use glib::clone;
use gtk::prelude::*;
use tg_core::localtime::now_unix;
use tg_core::types::{
    ChatId, ChatMessageSearchOffset, Message, MessageId, MessageTopic, SearchNarrowing,
};
use tg_core::Session;
use tg_i18n::t;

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
    narrowing: SearchNarrowing,
    on_open: Rc<dyn Fn(MessageId)>,
}

pub struct SearchScope<'a> {
    pub chat_id: ChatId,
    pub topic: Option<MessageTopic>,
    pub chat_title: &'a str,
    /// One sender, or the pinned messages, with what to call them ("Messages
    /// from Ada", "Pinned messages"): the list fills at once, and typing
    /// narrows it further.
    pub narrowing: Option<(SearchNarrowing, String)>,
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
        narrowing,
    } = scope;
    let (narrowing, narrowed_title) = match narrowing {
        Some((narrowing, title)) => (narrowing, Some(title)),
        None => (SearchNarrowing::default(), None),
    };
    let title = match &narrowed_title {
        Some(what) => t!(
            "search-messages-narrowed-title",
            what = what.as_str(),
            chat = chat_title
        ),
        None => t!("search-messages-title", chat = chat_title),
    };
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(&title)
        .default_width(620)
        .default_height(520)
        .build();
    // It speaks result counts and failures while the user is in it, and a
    // screen reader follows the window that has focus (invariant 61).
    announcer.add_root(&window);
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.set_margin_end(12);

    let entry = gtk::SearchEntry::builder()
        .placeholder_text(t!("search-messages-placeholder"))
        .build();
    entry.update_property(&[
        gtk::accessible::Property::Label(&t!("search-messages-label", chat = chat_title)),
        gtk::accessible::Property::Description(&t!("search-messages-description")),
    ]);
    root.append(&entry);

    let status = gtk::Label::builder()
        .label(t!("search-messages-prompt"))
        .xalign(0.0)
        .wrap(true)
        .build();
    status.set_accessible_role(gtk::AccessibleRole::Status);
    root.append(&status);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["card-list"])
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label(&t!("search-messages-results")),
        gtk::accessible::Property::Description(&t!("search-messages-results-description")),
    ]);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&list)
        .build();
    root.append(&scroller);

    let close = gtk::Button::builder()
        .label(t!("common-close"))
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
        narrowing,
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
                    // A row, never the empty list: with no results the
                    // list would take focus and the next arrow would find
                    // no row and leave it. Down then stays in the box.
                    if focus::focus_list_row(&inner.list) {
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

    crate::widgets::close_on_click(&close, &window);
    focus::wire_escape(&window);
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
            // A search already in flight cannot be recalled, but its answer
            // is now for nobody: moving the generation drops it, where it
            // would otherwise be announced — a failure even as Urgent —
            // after the dialog had gone.
            inner.generation.set(inner.generation.get() + 1);
            inner.loading.set(false);
            on_close();
            glib::Propagation::Proceed
        });
    }
    window.present();
    // Focus starts in the box. A narrowed search is filled at once, and its
    // first page moves focus onto the first result (`request_page`); put on
    // the list while it is still empty, focus would rest on the bare list
    // box and the first arrow would leave it.
    entry.grab_focus();
    if narrowing.is_narrowed() {
        schedule_query(&inner, String::new());
    }
}

fn schedule_query(inner: &Rc<Inner>, query: String) {
    let query = query.trim().to_owned();
    let generation = inner.generation.get() + 1;
    inner.generation.set(generation);
    inner.loading.set(false);
    *inner.next.borrow_mut() = None;
    *inner.query.borrow_mut() = query.clone();
    clear_rows(inner);
    if query.is_empty() && inner.narrowing.is_narrowed() {
        if let Some(timer) = inner.timer.borrow_mut().take() {
            timer.remove();
        }
        inner.status.set_label(&t!("search-messages-searching"));
        request_page(inner, query, generation, None, false);
        return;
    }
    if query.is_empty() {
        // Nothing to search for, so the pending search is dropped rather than
        // rescheduled: `debounce` below is what cancels it on every other
        // keystroke.
        if let Some(timer) = inner.timer.borrow_mut().take() {
            timer.remove();
        }
        inner.status.set_label(&t!("search-messages-prompt"));
        return;
    }
    inner.status.set_label(&t!("search-messages-searching"));
    crate::timers::debounce(
        inner,
        |inner| &inner.timer,
        Duration::from_millis(DEBOUNCE_MS),
        move |inner| request_page(inner, query, generation, None, false),
    );
}

fn load_more(inner: &Rc<Inner>) {
    if inner.loading.replace(true) {
        return;
    }
    let Some(next) = inner.next.borrow().clone() else {
        inner.loading.set(false);
        return;
    };
    // The "Load more" row stays until the page is in hand: removed now, a
    // failed request would leave nothing to retry with, and the row the user
    // is standing on would vanish from under them while they wait.
    inner.status.set_label(&t!("search-messages-loading-more"));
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
                .search_chat_messages(
                    inner.chat_id,
                    inner.topic,
                    &query,
                    next.as_ref(),
                    PAGE_SIZE,
                    inner.narrowing,
                )
                .await;
            if inner.generation.get() != generation || inner.query.borrow().as_str() != query {
                return;
            }
            match result {
                // TDLib drops a found message it cannot load from the page
                // and still moves the cursor past it
                // (`get_found_chat_messages_object`), so a page can arrive
                // empty with more behind it. Shown as it is, that reads "No
                // results" above a "Load more" row. Nothing has changed on
                // screen yet, so the next page is asked for in its place —
                // for as long as the cursor moves, which it does towards
                // older messages until it runs out.
                Ok(page)
                    if page.messages.is_empty() && page.next.is_some() && page.next != next =>
                {
                    request_page(&inner, query, generation, page.next, append);
                }
                Ok(page) => {
                    inner.loading.set(false);
                    if append {
                        remove_more_row(&inner);
                    } else {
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
                    let text = results_status(&query, shown, page.total_count);
                    inner.status.set_label(&text);
                    inner.announcer.announce(Class::Info, &text);
                    if !append && query.is_empty() && inner.narrowing.is_narrowed() {
                        focus::focus_list_row(&inner.list);
                    }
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
                    inner.loading.set(false);
                    tracing::warn!(%error, "message search failed");
                    inner.status.set_label(&t!("search-messages-failed"));
                    inner.announcer.announce(
                        Class::Urgent,
                        &t!("search-messages-failed-error", error = error.to_string()),
                    );
                }
            }
        }
    ));
}

/// The status line and announcement after a page of results: how many are
/// listed, of how many Telegram found when it says (`total_count` is -1
/// when it does not). Always the whole list, never the page that just
/// arrived: after "Load more", one new hit is not one result.
fn results_status(query: &str, shown: usize, total_count: i64) -> String {
    if shown == 0 && query.is_empty() {
        t!("search-messages-none-narrowed")
    } else if shown == 0 {
        t!("search-no-results", query = query)
    } else if total_count >= 0 {
        t!(
            "search-messages-shown-of-total",
            shown = shown,
            total = total_count
        )
    } else {
        t!("search-result-count", count = shown)
    }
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
        .label(t!("search-messages-more"))
        .xalign(0.0)
        .margin_top(10)
        .margin_bottom(10)
        .margin_start(12)
        .margin_end(12)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let row = gtk::ListBoxRow::builder().child(&label).build();
    row.update_property(&[gtk::accessible::Property::Label(&t!(
        "search-messages-more-label"
    ))]);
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

#[cfg(test)]
mod tests {
    use super::results_status;

    #[test]
    fn the_status_counts_what_is_listed() {
        assert_eq!(results_status("cats", 0, -1), "No results for cats");
        assert_eq!(results_status("cats", 5, 12), "5 of 12 results");
        assert_eq!(results_status("cats", 1, -1), "1 result");
        assert_eq!(results_status("cats", 3, -1), "3 results");
    }

    /// "Load more" brought one more hit to the fifty already listed. The
    /// count is the list's, not the page's.
    #[test]
    fn the_status_counts_every_page_not_the_last() {
        assert_eq!(results_status("cats", 51, -1), "51 results");
        assert_eq!(results_status("cats", 51, 80), "51 of 80 results");
    }

    #[test]
    fn the_status_reads_in_turkish() {
        tg_i18n::with_language("tr", || {
            assert_eq!(
                results_status("kediler", 0, -1),
                "kediler için sonuç bulunamadı"
            );
            assert_eq!(results_status("kediler", 5, 12), "12 sonuçtan 5 tanesi");
            assert_eq!(results_status("kediler", 1, -1), "1 sonuç");
            assert_eq!(results_status("kediler", 3, -1), "3 sonuç");
            assert_eq!(results_status("kediler", 51, -1), "51 sonuç");
        });
    }
}
