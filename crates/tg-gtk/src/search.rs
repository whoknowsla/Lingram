//! Chat search UI: an entry above the chat list whose results replace the
//! list while a query is active.
//!
//! Results are sectioned: known chats first, then public chats matched by
//! username, which is how you reach and message someone you have never
//! talked to.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use glib::clone;
use gtk::prelude::*;
use tg_core::localtime::now_unix;
use tg_core::search::{build_rows, result_count, SearchRow};
use tg_core::types::{Chat, ChatId};
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::focus;
use crate::prefs::Prefs;

/// The query is debounced before it goes to the network, which also keeps a
/// screen reader from being flooded with intermediate result counts.
const DEBOUNCE_MS: u64 = 300;

type OpenHandler = Rc<dyn Fn(ChatId)>;
type ActiveHandler = Rc<dyn Fn(bool)>;

/// The widgets are public for the shell to place and to wire focus through
/// (Tab neighbours, "is focus in here"). The rows are this module's: each
/// list child's index is its entry in `Inner::rows`, which activation and
/// Down from the entry both read, so nothing else adds or removes them.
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

pub fn build(session: &Arc<Session>, announcer: &Announcer, prefs: &Prefs) -> Search {
    let entry = gtk::SearchEntry::builder()
        .placeholder_text(t!("search-placeholder"))
        .css_classes(["sidebar-search"])
        .build();
    entry.update_property(&[
        gtk::accessible::Property::Label(&t!("search-label")),
        gtk::accessible::Property::Description(&t!("search-description")),
    ]);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["navigation-sidebar", "chat-list"])
        .build();
    list.update_property(&[gtk::accessible::Property::Label(&t!("search-results"))]);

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

    // Results left in the list say when each chat's last message came, so a
    // change of clock redraws them. The listener goes with the list.
    let listener = prefs.connect_changed_until({
        let inner = Rc::downgrade(&inner);
        let clock = crate::clock::DrawnClock::new();
        move |_| {
            if !clock.changed() {
                return;
            }
            if let Some(inner) = inner.upgrade() {
                redraw_results(&inner);
            }
        }
    });
    let listening = prefs.clone();
    list.connect_destroy(move |_| listening.disconnect(listener));

    // Every handler on the entry and the list holds `inner` weakly: `Inner`
    // owns both widgets, so a strong reference from their own handlers would
    // be a cycle neither side could leave. `Search` holds it for the surface.
    entry.connect_search_changed(clone!(
        #[weak]
        inner,
        move |entry| {
            let query = entry.text().to_string();
            let active = !query.trim().is_empty();
            // Bound before the call, so the `RefCell` is not still borrowed
            // while the handler runs and may set another.
            let handler = inner.on_query_change.borrow().clone();
            if let Some(handler) = handler {
                handler(active);
            }
            // Every edit makes whatever is in flight stale at once, not when
            // the debounce for the new text fires: an older request landing
            // inside that window must not draw results for text that is no
            // longer in the box.
            let generation = inner.generation.get() + 1;
            inner.generation.set(generation);
            if !active {
                // A query typed and cleared within the debounce would
                // otherwise still run, and draw and announce its results.
                if let Some(pending) = inner.timer.borrow_mut().take() {
                    pending.remove();
                }
                clear_results(&inner);
                return;
            }
            schedule_query(&inner, query, generation);
        }
    ));

    // Down from the entry steps into the results, so the whole flow is
    // type-then-arrow without hunting for the list.
    let entry_keys = gtk::EventControllerKey::new();
    entry_keys.connect_key_pressed(clone!(
        #[weak]
        inner,
        #[upgrade_or]
        glib::Propagation::Proceed,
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
        #[weak]
        inner,
        move |_, row| {
            let Ok(index) = usize::try_from(row.index()) else {
                return;
            };
            let chat_id = inner.rows.borrow().get(index).copied().flatten();
            let handler = inner.on_open.borrow().clone();
            if let (Some(chat_id), Some(handler)) = (chat_id, handler) {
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

    /// Clears the query. Focus is the caller's to place: every caller sends
    /// it on to the chat list, and moving it to the entry first would be one
    /// more focus change for a screen reader to speak.
    pub fn reset(&self) {
        self.inner.entry.set_text("");
    }

    pub fn has_query(&self) -> bool {
        !self.inner.entry.text().trim().is_empty()
    }
}

fn schedule_query(inner: &Rc<Inner>, query: String, generation: u64) {
    crate::timers::debounce(
        inner,
        |inner| &inner.timer,
        Duration::from_millis(DEBOUNCE_MS),
        move |inner| run_query(inner, query, generation),
    );
}

/// `generation` is the edit this query was typed in; any later edit has
/// already moved past it.
fn run_query(inner: &Rc<Inner>, query: String, generation: u64) {
    // Held weakly across the round trips, so a surface thrown away meanwhile
    // is neither kept alive by its own search nor drawn into and spoken for
    // afterwards. Upgraded only once the answer is in: `clone!`'s `#[weak]`
    // would upgrade as the future starts and hold it across the awaits.
    let session = Arc::clone(&inner.session);
    let inner = Rc::downgrade(inner);
    glib::spawn_future_local(async move {
        let results = session.search_chats(&query).await;
        let Some(inner) = inner.upgrade() else {
            return;
        };
        // A newer query started while this one was in flight.
        if inner.generation.get() != generation {
            return;
        }
        let incomplete = results.incomplete;
        let rows = build_rows(results);
        let count = result_count(&rows);
        render(&inner, &rows);
        let (class, said) = results_announcement(&query, count, incomplete);
        inner.announcer.announce(class, &said);
    });
}

/// Said once a query's results are in. A search that failed in part is not
/// "no results" — saying so would claim there is nothing to find — and one
/// that found nothing because it failed is an error the user must hear. The
/// forward picker says the two partial answers in the same words.
pub(crate) fn results_announcement(query: &str, count: usize, incomplete: bool) -> (Class, String) {
    match (count, incomplete) {
        (0, false) => (Class::Info, t!("search-no-results", query = query)),
        (0, true) => (Class::Urgent, t!("search-failed", query = query)),
        (n, false) => (Class::Info, t!("search-result-count", count = n)),
        (n, true) => (Class::Info, t!("search-result-count-partial", count = n)),
    }
}

fn clear_results(inner: &Rc<Inner>) {
    while let Some(child) = inner.list.first_child() {
        inner.list.remove(&child);
    }
    inner.rows.borrow_mut().clear();
}

fn first_result_row(inner: &Rc<Inner>) -> Option<gtk::ListBoxRow> {
    let index = inner.rows.borrow().iter().position(Option::is_some)?;
    inner.list.row_at_index(i32::try_from(index).ok()?)
}

fn render(inner: &Rc<Inner>, rows: &[SearchRow]) {
    // The rows are about to be replaced. A reader already arrowing through
    // the last results — Down pressed before the next keystroke's debounce
    // fired — would otherwise be left on a removed row, which is focus
    // nowhere.
    let focus_in_list = inner
        .list
        .root()
        .and_downcast::<gtk::Window>()
        .is_some_and(|window| focus::is_within(&window, &[inner.list.clone().upcast()]));
    clear_results(inner);
    let now = now_unix();
    // Built beside the list and put in place once, when every child is in.
    let mut ids = Vec::with_capacity(rows.len());
    for row in rows {
        match row {
            SearchRow::Header(section) => {
                let label = gtk::Label::builder()
                    .label(section.title())
                    .halign(gtk::Align::Start)
                    .css_classes(["dim-label", "caption-heading"])
                    .margin_top(10)
                    .margin_start(10)
                    .margin_bottom(2)
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build();
                let widget_row = gtk::ListBoxRow::builder()
                    .child(&label)
                    .activatable(false)
                    .selectable(false)
                    .build();
                widget_row.update_property(&[gtk::accessible::Property::Label(&section.title())]);
                inner.list.append(&widget_row);
                ids.push(None);
            }
            SearchRow::Chat(chat) => {
                let widget_row = gtk::ListBoxRow::new();
                fill_chat_row(inner, &widget_row, chat, now);
                inner.list.append(&widget_row);
                ids.push(Some(chat.id));
            }
        }
    }
    *inner.rows.borrow_mut() = ids;
    if focus_in_list {
        match first_result_row(inner) {
            Some(row) => {
                row.grab_focus();
            }
            None => {
                inner.entry.grab_focus();
            }
        }
    }
}

/// Draws a chat's result: the same picture as the chat list's row, and the
/// same single accessible name, one node like every other list in the app.
fn fill_chat_row(inner: &Inner, row: &gtk::ListBoxRow, chat: &Chat, now: i64) {
    let facts = crate::chat_list::peer_facts(&inner.session, chat);
    row.set_child(Some(&crate::chat_list::row_content(chat, &facts, now)));
    row.update_property(&[gtk::accessible::Property::Label(
        &tg_summary::chat_row_label(chat, &facts, now),
    )]);
}

/// Draws every result again in place, with nothing announced: the results
/// are the same ones, only their times are written differently.
fn redraw_results(inner: &Inner) {
    let now = now_unix();
    for (index, id) in inner.rows.borrow().iter().enumerate() {
        let chat = id.and_then(|id| inner.session.store.chat(id));
        let row = i32::try_from(index)
            .ok()
            .and_then(|index| inner.list.row_at_index(index));
        if let (Some(chat), Some(row)) = (chat, row) {
            fill_chat_row(inner, &row, &chat, now);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::results_announcement;
    use crate::announcer::Class;

    fn said(query: &str, count: usize, incomplete: bool) -> String {
        results_announcement(query, count, incomplete).1
    }

    #[test]
    fn the_announcement_counts_results() {
        assert_eq!(said("@ali", 0, false), "No results for @ali");
        assert_eq!(said("@ali", 1, false), "1 result");
        assert_eq!(said("@ali", 4, false), "4 results");
        assert_eq!(results_announcement("@ali", 0, false).0, Class::Info);
    }

    /// A failed search is never "no results": the user would conclude there
    /// is nobody to find.
    #[test]
    fn a_failed_search_says_it_failed() {
        assert_eq!(
            results_announcement("@ali", 0, true),
            (
                Class::Urgent,
                "The search for @ali could not be completed".to_owned()
            )
        );
        assert_eq!(
            results_announcement("@ali", 1, true),
            (
                Class::Info,
                "1 result; part of the search could not be completed".to_owned()
            )
        );
        assert_eq!(
            said("@ali", 4, true),
            "4 results; part of the search could not be completed"
        );
    }

    #[test]
    fn the_announcement_reads_in_turkish() {
        tg_i18n::with_language("tr", || {
            assert_eq!(said("@ali", 0, false), "@ali için sonuç bulunamadı");
            assert_eq!(said("@ali", 1, false), "1 sonuç");
            assert_eq!(said("@ali", 4, false), "4 sonuç");
            assert_eq!(said("@ali", 0, true), "@ali araması tamamlanamadı");
            assert_eq!(
                said("@ali", 4, true),
                "4 sonuç; aramanın bir bölümü tamamlanamadı"
            );
        });
    }
}
