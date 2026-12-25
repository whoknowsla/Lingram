//! The Contacts tab: every contact, searchable, in the order the user
//! chose, with what can be done to each one on its menu.
//!
//! The list follows the store. It subscribes to user changes before it
//! reads the contacts, so nothing that changes between the two is missed;
//! after that each `updateUser` that makes someone a contact adds their row,
//! one that unmakes them removes it, and a name or status change rewrites
//! the row and moves it to where the order now puts it. A row is moved, not
//! rebuilt, so a contact under the reading cursor keeps focus wherever the
//! order takes them.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use tg_core::call::CallMedia;
use tg_core::contacts::{self, ContactAction, ContactSort};
use tg_core::events::{EventFilter, SemanticEvent};
use tg_core::shortcuts::Command;
use tg_core::types::{ChatId, User, UserId};
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::focus;
use crate::prefs::Prefs;
use crate::style;

/// How long typing must pause before the search goes out.
const SEARCH_DEBOUNCE: Duration = Duration::from_millis(250);
/// The most contacts one search returns; TDLib's list is local, so this is
/// a bound on the answer, not a page.
const SEARCH_LIMIT: i32 = 1000;

type OpenHandler = Rc<dyn Fn(ChatId)>;
type CallHandler = Rc<dyn Fn(CallMedia, ChatId)>;

pub struct Contacts {
    pub root: gtk::Widget,
    inner: Rc<Inner>,
}

struct Inner {
    session: Arc<Session>,
    announcer: Announcer,
    prefs: Prefs,
    window: gtk::Window,
    search: gtk::SearchEntry,
    sort: gtk::DropDown,
    add: gtk::Button,
    list: gtk::ListBox,
    status: gtk::Label,
    /// One row per contact shown, by user id.
    rows: RefCell<HashMap<UserId, gtk::ListBoxRow>>,
    /// The sentence each row was last drawn with, so a redraw that would say
    /// the same leaves the row alone.
    drawn: RefCell<HashMap<UserId, String>>,
    /// The contacts the rows were last drawn from, which the list's sort and
    /// filter functions read.
    users: Rc<RefCell<HashMap<UserId, User>>>,
    order: Rc<Cell<ContactSort>>,
    /// The contacts the search matched; `None` while nothing is searched.
    matches: Rc<RefCell<Option<HashSet<UserId>>>>,
    searches: Cell<u64>,
    search_timer: RefCell<Option<glib::SourceId>>,
    /// Whether the list has been read at least once.
    loaded: Cell<bool>,
    /// A read of the whole list is under way.
    reading: Cell<bool>,
    /// Set while one of the tab's questions is up over the window, which
    /// then answers Escape itself.
    dialog_open: Cell<bool>,
    /// A contact just added whose row is not drawn yet: focus goes to the
    /// row when the person's `updateUser` brings it.
    landing: Cell<Option<UserId>>,
    on_open: RefCell<Option<OpenHandler>>,
    on_call: RefCell<Option<CallHandler>>,
}

impl Contacts {
    /// The list, for the shell's focus order.
    pub fn list(&self) -> gtk::ListBox {
        self.inner.list.clone()
    }

    /// The control just before the list, for Shift+Tab out of it.
    pub fn last_control(&self) -> gtk::Widget {
        self.inner.add.clone().upcast()
    }

    /// Puts focus where the tab starts: the list, or the search when there
    /// is nothing in the list to land on.
    pub fn focus(&self) {
        if !focus::focus_list_row(&self.inner.list) {
            self.inner.search.grab_focus();
        }
    }

    /// Redraws every row's presence, which goes stale on its own, and reads
    /// the list again if it has never been read: the first read may have
    /// failed.
    pub fn refresh(&self) {
        refresh_rows(&self.inner);
        if !self.inner.loaded.get()
            && self.inner.session.auth_state().borrow().clone() == tg_core::types::AuthState::Ready
        {
            let inner = Rc::clone(&self.inner);
            glib::spawn_future_local(async move { read_contacts(&inner).await });
        }
    }

    /// Whether a question of this tab's is up.
    pub fn dialog_open(&self) -> bool {
        self.inner.dialog_open.get()
    }

    /// Escape on the tab: clears a search and returns to the list. `false`
    /// when there is no search, so the shell decides what Escape means.
    pub fn escape(&self) -> bool {
        if self.inner.search.text().is_empty() {
            return false;
        }
        self.inner.search.set_text("");
        focus::focus_list(&self.inner.list);
        self.inner
            .announcer
            .announce(Class::Chatter, &t!("app-search-cleared"));
        true
    }

    /// Opening a contact's conversation: the shell opens the chat and shows
    /// the Chats tab.
    pub fn connect_open(&self, handler: impl Fn(ChatId) + 'static) {
        *self.inner.on_open.borrow_mut() = Some(Rc::new(handler));
    }

    pub fn connect_call(&self, handler: impl Fn(CallMedia, ChatId) + 'static) {
        *self.inner.on_call.borrow_mut() = Some(Rc::new(handler));
    }
}

pub fn build(
    session: &Arc<Session>,
    announcer: &Announcer,
    prefs: &Prefs,
    window: &gtk::Window,
) -> Contacts {
    let search = gtk::SearchEntry::builder()
        .placeholder_text(t!("contacts-search-placeholder"))
        .hexpand(true)
        .build();
    search.update_property(&[
        gtk::accessible::Property::Label(&t!("contacts-search-label")),
        gtk::accessible::Property::Description(&t!("contacts-search-description")),
    ]);

    let sort_labels: Vec<String> = ContactSort::ALL.iter().map(|sort| sort.label()).collect();
    let sort_labels: Vec<&str> = sort_labels.iter().map(String::as_str).collect();
    let order = prefs.read(|settings| settings.contacts_sort);
    let sort = gtk::DropDown::builder()
        .model(&gtk::StringList::new(&sort_labels))
        .selected(
            ContactSort::ALL
                .iter()
                .position(|sort| *sort == order)
                .unwrap_or(0) as u32,
        )
        .valign(gtk::Align::Center)
        .build();
    // A drop-down names itself after its choice; the persistent label beside
    // it is what keeps its name "Sort by".
    let sort_label = gtk::Label::builder()
        .label(t!("contacts-sort-label"))
        .valign(gtk::Align::Center)
        .build();
    sort.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
        sort_label.upcast_ref()
    ])]);

    let add = gtk::Button::builder()
        .label(t!("contacts-add"))
        .valign(gtk::Align::Center)
        .build();
    add.update_property(&[gtk::accessible::Property::Description(&t!(
        "contacts-add-description"
    ))]);

    let toolbar = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    toolbar.append(&search);
    toolbar.append(&sort_label);
    toolbar.append(&sort);
    toolbar.append(&add);

    let status = crate::widgets::status_label(t!("contacts-reading"));
    status.add_css_class("dim-label");

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["card-list"])
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label(&t!("contacts-list-label")),
        gtk::accessible::Property::Description(&tg_summary::contacts_list_description(
            &prefs.keymap(),
        )),
    ]);
    focus::ignore_horizontal_arrows(&list);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .focusable(false)
        .vexpand(true)
        .build();

    let column = gtk::Box::new(gtk::Orientation::Vertical, 8);
    column.set_margin_top(12);
    column.set_margin_bottom(12);
    column.set_margin_start(12);
    column.set_margin_end(12);
    column.append(&toolbar);
    column.append(&status);
    column.append(&scroller);
    let root = adw::Clamp::builder()
        .maximum_size(760)
        .tightening_threshold(560)
        .child(&column)
        .build();

    let inner = Rc::new(Inner {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        prefs: prefs.clone(),
        window: window.clone(),
        search,
        sort,
        add,
        list,
        status,
        rows: RefCell::new(HashMap::new()),
        drawn: RefCell::new(HashMap::new()),
        users: Rc::new(RefCell::new(HashMap::new())),
        order: Rc::new(Cell::new(order)),
        matches: Rc::new(RefCell::new(None)),
        searches: Cell::new(0),
        search_timer: RefCell::new(None),
        loaded: Cell::new(false),
        reading: Cell::new(false),
        dialog_open: Cell::new(false),
        landing: Cell::new(None),
        on_open: RefCell::new(None),
        on_call: RefCell::new(None),
    });

    wire_sorting(&inner);
    wire_search(&inner);
    wire_list(&inner);
    wire_add(&inner);
    keep_description_current(&inner);
    keep_clock_current(&inner);
    load(&inner);

    Contacts {
        root: root.upcast(),
        inner,
    }
}

/// The list orders and filters itself from the shared contact map: moving
/// a row is GTK re-sorting the row it already has.
fn wire_sorting(inner: &Rc<Inner>) {
    let users = Rc::clone(&inner.users);
    let order = Rc::clone(&inner.order);
    inner.list.set_sort_func(move |a, b| {
        let users = users.borrow();
        let (Some(a), Some(b)) = (
            row_user(a).and_then(|id| users.get(&id)),
            row_user(b).and_then(|id| users.get(&id)),
        ) else {
            return gtk::Ordering::Equal;
        };
        contacts::compare(a, b, order.get()).into()
    });
    let matches = Rc::clone(&inner.matches);
    inner.list.set_filter_func(
        move |row| match (matches.borrow().as_ref(), row_user(row)) {
            (Some(matches), Some(id)) => matches.contains(&id),
            _ => true,
        },
    );

    let weak = Rc::downgrade(inner);
    inner.sort.connect_selected_notify(move |sort| {
        let Some(inner) = weak.upgrade() else {
            return;
        };
        let Some(order) = ContactSort::ALL.get(sort.selected() as usize).copied() else {
            return;
        };
        if inner.order.replace(order) == order {
            return;
        }
        // Remembered without telling every preference listener: nothing
        // else draws from it.
        inner
            .prefs
            .record(|settings| settings.contacts_sort = order);
        inner.list.invalidate_sort();
    });
}

fn wire_search(inner: &Rc<Inner>) {
    let weak = Rc::downgrade(inner);
    inner.search.connect_search_changed(move |entry| {
        let Some(inner) = weak.upgrade() else {
            return;
        };
        let query = entry.text().trim().to_owned();
        // Every edit makes the search in flight stale at once.
        let generation = inner.searches.get().wrapping_add(1);
        inner.searches.set(generation);
        if query.is_empty() {
            if let Some(pending) = inner.search_timer.borrow_mut().take() {
                pending.remove();
            }
            inner.matches.replace(None);
            inner.list.invalidate_filter();
            show_status(&inner);
            return;
        }
        crate::timers::debounce(
            &inner,
            |inner| &inner.search_timer,
            SEARCH_DEBOUNCE,
            move |inner| {
                let inner = Rc::clone(inner);
                glib::spawn_future_local(async move {
                    let found = inner.session.search_contacts(&query, SEARCH_LIMIT).await;
                    if inner.searches.get() != generation {
                        return;
                    }
                    match found {
                        Ok(ids) => {
                            inner.matches.replace(Some(ids.into_iter().collect()));
                            inner.list.invalidate_filter();
                            show_status(&inner);
                        }
                        Err(error) => {
                            tracing::warn!(%error, "contact search failed");
                            // The list goes back to every contact rather than
                            // keep an older query's matches under this text.
                            inner.matches.replace(None);
                            inner.list.invalidate_filter();
                            let said = t!("contacts-search-failed", error = error.to_string());
                            inner.status.set_label(&said);
                            inner.announcer.announce(Class::Urgent, &said);
                        }
                    }
                });
            },
        );
    });

    // Down from the search steps into the list, as in every other search.
    let keys = gtk::EventControllerKey::new();
    let weak = Rc::downgrade(inner);
    keys.connect_key_pressed(move |_, key, _, _| {
        let Some(inner) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        if matches!(key, gtk::gdk::Key::Down | gtk::gdk::Key::KP_Down)
            && focus::focus_list_row(&inner.list)
        {
            return glib::Propagation::Stop;
        }
        glib::Propagation::Proceed
    });
    inner.search.add_controller(keys);
}

fn wire_list(inner: &Rc<Inner>) {
    let weak = Rc::downgrade(inner);
    inner.list.connect_row_activated(move |_, row| {
        if let (Some(inner), Some(user_id)) = (weak.upgrade(), row_user(row)) {
            act(&inner, user_id, ContactAction::SendMessage);
        }
    });

    // The delete key is the history's own, read from the keymap in force.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(inner);
    keys.connect_key_pressed(move |controller, key, _, state| {
        let Some(inner) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let Some(chord) = crate::keymap::chord_of(controller, key, state) else {
            return glib::Propagation::Proceed;
        };
        if !inner.prefs.keymap().matches(Command::Delete, &chord) {
            return glib::Propagation::Proceed;
        }
        match focused_user(&inner) {
            Some(user_id) => {
                act(&inner, user_id, ContactAction::Delete);
                glib::Propagation::Stop
            }
            None => glib::Propagation::Proceed,
        }
    });
    inner.list.add_controller(keys);

    let weak = Rc::downgrade(inner);
    crate::menu::wire_list_context_menu(&inner.list, move |point| {
        let Some(inner) = weak.upgrade() else {
            return;
        };
        let Some(row) = focused_row(&inner) else {
            return;
        };
        let Some(user) = row_user(&row).and_then(|id| inner.users.borrow().get(&id).cloned())
        else {
            return;
        };
        let keymap = inner.prefs.keymap();
        let entries = contacts::contact_menu(&user, inner.session.store.my_id());
        let lines = crate::menu::lines(&entries, |action| crate::menu::MenuItem {
            id: action.id().to_owned(),
            label: action.label(),
            accelerator: action.accelerator(&keymap),
        });
        let anchor = match point {
            Some((x, y)) => crate::menu::Anchor::Point(x, y),
            None => crate::menu::Anchor::Widget(row.upcast_ref()),
        };
        let acting = Rc::downgrade(&inner);
        let user_id = user.id;
        let returning = row.downgrade();
        crate::menu::present(
            &inner.list,
            anchor,
            lines,
            &t!("contacts-menu-label"),
            move |id| {
                if let (Some(inner), Some(action)) = (acting.upgrade(), ContactAction::from_id(id))
                {
                    act(&inner, user_id, action);
                }
            },
            move || {
                // Back to the row the menu was opened on, unless the action
                // took focus somewhere else.
                if let Some(row) = returning.upgrade() {
                    if row.root().and_then(|root| root.focus()).is_none() {
                        row.grab_focus();
                    }
                }
            },
        );
    });
}

fn wire_add(inner: &Rc<Inner>) {
    let weak = Rc::downgrade(inner);
    inner.add.connect_clicked(move |_| {
        let Some(inner) = weak.upgrade() else {
            return;
        };
        let landing = Rc::downgrade(&inner);
        crate::contact_form::present_new(
            &inner.session,
            &inner.announcer,
            &inner.window,
            move |user_id| {
                if let Some(inner) = landing.upgrade() {
                    land_on(&inner, user_id);
                }
            },
        );
    });
}

/// The list's description names the delete key in force; it is rewritten
/// when the shortcuts change, and only then.
fn keep_description_current(inner: &Rc<Inner>) {
    let list = inner.list.downgrade();
    let keymap_of = inner.prefs.clone();
    let drawn = RefCell::new(inner.prefs.read(|settings| settings.shortcuts.clone()));
    let listener = inner.prefs.connect_changed_until(move |settings| {
        if *drawn.borrow() == settings.shortcuts {
            return;
        }
        *drawn.borrow_mut() = settings.shortcuts.clone();
        if let Some(list) = list.upgrade() {
            list.update_property(&[gtk::accessible::Property::Description(
                &tg_summary::contacts_list_description(&keymap_of.keymap()),
            )]);
        }
    });
    let prefs = inner.prefs.clone();
    inner
        .list
        .connect_destroy(move |_| prefs.disconnect(listener));
}

/// Last-seen times are rewritten when the clock they are said on changes.
/// Showing the tab redraws them too, but the tab may be the one showing: on
/// another account's surface, or while the desktop's own clock is changed.
fn keep_clock_current(inner: &Rc<Inner>) {
    let listener = crate::clock::on_change(&inner.prefs, {
        let inner = Rc::downgrade(inner);
        move || {
            if let Some(inner) = inner.upgrade() {
                refresh_rows(&inner);
            }
        }
    });
    let prefs = inner.prefs.clone();
    inner
        .list
        .connect_destroy(move |_| prefs.disconnect(listener));
}

/// Subscribes, then reads: a change between the two arrives as an event
/// and is applied over the snapshot. The surface exists before the account
/// has signed in, and TDLib refuses `getContacts` until then, so the read
/// waits for authorization.
fn load(inner: &Rc<Inner>) {
    let mut events = inner.session.subscribe(EventFilter::Users);
    let mut auth = inner.session.auth_state();
    let weak = Rc::downgrade(inner);
    glib::spawn_future_local(async move {
        while *auth.borrow_and_update() != tg_core::types::AuthState::Ready {
            if auth.changed().await.is_err() {
                return;
            }
        }
        if let Some(inner) = weak.upgrade() {
            read_contacts(&inner).await;
        }
        while let Some(event) = events.recv().await {
            let SemanticEvent::UserUpdated { user_id } = event else {
                continue;
            };
            let Some(inner) = weak.upgrade() else {
                return;
            };
            apply_user(&inner, user_id);
        }
    });
}

/// Reads the whole list and draws it over whatever rows there are. A read
/// that fails says so and is tried again the next time the tab is shown.
async fn read_contacts(inner: &Rc<Inner>) {
    if inner.reading.replace(true) {
        return;
    }
    inner.status.set_label(&t!("contacts-reading"));
    let read = inner.session.contacts().await;
    inner.reading.set(false);
    match read {
        Ok(users) => {
            let my_id = inner.session.store.my_id();
            for user in users {
                if contacts::is_listed(&user, my_id) {
                    upsert(inner, user);
                }
            }
            inner.loaded.set(true);
            show_status(inner);
        }
        Err(error) => {
            tracing::warn!(%error, "contacts could not be read");
            inner
                .status
                .set_label(&t!("contacts-read-failed", error = error.to_string()));
        }
    }
}

/// Brings one user's row in line with the store.
fn apply_user(inner: &Rc<Inner>, user_id: UserId) {
    let user = inner.session.store.user(user_id);
    let my_id = inner.session.store.my_id();
    match user {
        Some(user) if contacts::is_listed(&user, my_id) => upsert(inner, user),
        _ => remove(inner, user_id),
    }
    if inner.loaded.get() {
        show_status(inner);
    }
    if inner.landing.get() == Some(user_id) {
        let row = inner.rows.borrow().get(&user_id).cloned();
        if let Some(row) = row {
            inner.landing.set(None);
            row.grab_focus();
        }
    }
}

/// Adds a contact's row, or rewrites the one they have and lets the order
/// move it.
fn upsert(inner: &Rc<Inner>, user: User) {
    let user_id = user.id;
    let label = tg_summary::contact_row_label(&user, now_unix());
    let existing = inner.rows.borrow().get(&user_id).cloned();
    match existing {
        Some(row) => {
            let changed = inner
                .users
                .borrow()
                .get(&user_id)
                .is_none_or(|drawn| !same_row(drawn, &user));
            inner.users.borrow_mut().insert(user_id, user.clone());
            if changed {
                fill_row(&row, &user, &label);
                inner.drawn.borrow_mut().insert(user_id, label);
                row.changed();
            }
        }
        None => {
            inner.users.borrow_mut().insert(user_id, user.clone());
            let row = gtk::ListBoxRow::builder().activatable(true).build();
            row.set_widget_name(&format!("u:{user_id}"));
            fill_row(&row, &user, &label);
            inner.drawn.borrow_mut().insert(user_id, label);
            inner.list.append(&row);
            inner.rows.borrow_mut().insert(user_id, row);
        }
    }
}

/// Whether two records of a person draw the same row.
fn same_row(a: &User, b: &User) -> bool {
    a.first_name == b.first_name
        && a.last_name == b.last_name
        && a.presence == b.presence
        && a.kind == b.kind
}

fn remove(inner: &Rc<Inner>, user_id: UserId) {
    let Some(row) = inner.rows.borrow_mut().remove(&user_id) else {
        return;
    };
    inner.users.borrow_mut().remove(&user_id);
    inner.drawn.borrow_mut().remove(&user_id);
    // The window's focus, not the active one's: a contact deleted from a
    // profile opened over this window leaves the row focused here while the
    // profile is the active window, and the user returns to this window.
    let had_focus = row.is_focus();
    let index = row.index();
    inner.list.remove(&row);
    // Focus left on a removed row is focus nowhere: the row that took its
    // place, or the one before it at the end, takes it instead. Either may
    // be filtered out by a search, and then refuses focus: another shown
    // row, and failing that the search, take it.
    if had_focus {
        let landed = inner
            .list
            .row_at_index(index)
            .or_else(|| inner.list.row_at_index(index - 1))
            .is_some_and(|row| row.grab_focus());
        if !landed && !focus::focus_list_row(&inner.list) {
            inner.search.grab_focus();
        }
    }
}

/// Draws a row: the narration is the row's name, and everything inside it
/// is decoration that says the same.
fn fill_row(row: &gtk::ListBoxRow, user: &User, label: &str) {
    let detail = tg_summary::contact_row_detail(user, now_unix());
    let name = tg_summary::contact_name(user);
    let avatar = style::avatar(&name, 40, tg_core::appearance::peer_color(user.id));
    let picture = gtk::Overlay::builder()
        .child(&avatar)
        .valign(gtk::Align::Center)
        .build();
    if user.is_online {
        let dot = gtk::Box::builder()
            .halign(gtk::Align::End)
            .valign(gtk::Align::End)
            .css_classes(["online-dot"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        picture.add_overlay(&dot);
    }
    let title = style::visual_label(&name, &["chat-title"]);
    title.set_halign(gtk::Align::Start);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let subtitle = style::visual_label(&detail, &["chat-preview"]);
    subtitle.set_halign(gtk::Align::Start);
    subtitle.set_ellipsize(gtk::pango::EllipsizeMode::End);
    let text = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(2)
        .valign(gtk::Align::Center)
        .hexpand(true)
        .build();
    text.append(&title);
    text.append(&subtitle);
    // Presentation on the container too, which drops its whole subtree:
    // the row's narration is the only node a screen reader finds under it.
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .margin_top(6)
        .margin_bottom(6)
        .margin_start(8)
        .margin_end(8)
        .css_classes(["chat-row"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    content.append(&picture);
    content.append(&text);
    row.set_child(Some(&content));
    row.update_property(&[gtk::accessible::Property::Label(label)]);
}

/// Rewrites every row's presence: "last seen 5 minutes ago" goes stale on
/// its own, so the tab redraws it each time it is shown.
fn refresh_rows(inner: &Rc<Inner>) {
    let now = now_unix();
    let rows: Vec<(gtk::ListBoxRow, User)> = {
        let users = inner.users.borrow();
        inner
            .rows
            .borrow()
            .iter()
            .filter_map(|(id, row)| users.get(id).map(|user| (row.clone(), user.clone())))
            .collect()
    };
    for (row, user) in rows {
        let label = tg_summary::contact_row_label(&user, now);
        // A row that would say the same is left as it is.
        if inner.drawn.borrow().get(&user.id) == Some(&label) {
            continue;
        }
        fill_row(&row, &user, &label);
        inner.drawn.borrow_mut().insert(user.id, label);
    }
    // Before the first read has answered, the line says it is reading, or
    // that the read failed; a count of the rows so far would claim a list
    // that has not been read.
    if inner.loaded.get() {
        show_status(inner);
    }
}

/// The line above the list, from what is shown now.
fn show_status(inner: &Rc<Inner>) {
    let matches = inner.matches.borrow();
    let users = inner.users.borrow();
    // Counted in place: this runs on every user change, and a copy of every
    // contact for two numbers was a burst of allocation per presence tick.
    let (shown, online) = users
        .values()
        .filter(|user| {
            matches
                .as_ref()
                .is_none_or(|matches| matches.contains(&user.id))
        })
        .fold((0, 0), |(shown, online), user| {
            (
                shown + 1,
                online + usize::from(user.presence == tg_core::types::UserPresence::Online),
            )
        });
    inner.status.set_label(&tg_summary::contacts_status(
        shown,
        online,
        matches.is_some(),
    ));
}

fn row_user(row: &gtk::ListBoxRow) -> Option<UserId> {
    row.widget_name().strip_prefix("u:")?.parse().ok()
}

fn focused_row(inner: &Inner) -> Option<gtk::ListBoxRow> {
    inner.list.focus_child().and_downcast::<gtk::ListBoxRow>()
}

fn focused_user(inner: &Inner) -> Option<UserId> {
    focused_row(inner).as_ref().and_then(row_user)
}

/// Puts focus on a contact's row once it is in the list: a contact just
/// added arrives with its `updateUser`, which the reducer may write after
/// the answer has reached this window. Until then the id waits in
/// `landing`, and [`apply_user`] focuses the row it draws.
fn land_on(inner: &Rc<Inner>, user_id: UserId) {
    if let Some(user) = inner.session.store.user(user_id) {
        if contacts::is_listed(&user, inner.session.store.my_id()) {
            upsert(inner, user);
        }
    }
    // Taken out of the map first: focus signals run handlers, and none of
    // them may find the map borrowed.
    let row = inner.rows.borrow().get(&user_id).cloned();
    match row {
        Some(row) => {
            inner.landing.set(None);
            row.grab_focus();
        }
        None => inner.landing.set(Some(user_id)),
    }
}

/// Runs one menu action on one contact.
fn act(inner: &Rc<Inner>, user_id: UserId, action: ContactAction) {
    let Some(user) = inner.users.borrow().get(&user_id).cloned() else {
        return;
    };
    match action {
        ContactAction::SendMessage => with_chat(inner, user_id, |inner, chat_id| {
            let open = inner.on_open.borrow().clone();
            if let Some(open) = open {
                open(chat_id);
            }
        }),
        ContactAction::VoiceCall | ContactAction::VideoCall => {
            let media = if action == ContactAction::VideoCall {
                CallMedia::Video
            } else {
                CallMedia::Voice
            };
            with_chat(inner, user_id, move |inner, chat_id| {
                let call = inner.on_call.borrow().clone();
                if let Some(call) = call {
                    call(media, chat_id);
                }
            });
        }
        ContactAction::StartSecretChat => start_secret_chat(inner, &user),
        ContactAction::ViewProfile => {
            let name = tg_summary::contact_name(&user);
            with_chat(inner, user_id, move |inner, chat_id| {
                let opening = Rc::downgrade(inner);
                let opening_message = Rc::downgrade(inner);
                let returning = inner.rows.borrow().get(&user_id).map(|row| row.downgrade());
                crate::chat_profile::present(
                    &inner.session,
                    &inner.announcer,
                    &inner.window,
                    chat_id,
                    &name,
                    // A message chosen in the profile's media opens the
                    // conversation it belongs to.
                    move |_| {
                        if let Some(inner) = opening_message.upgrade() {
                            let open = inner.on_open.borrow().clone();
                            if let Some(open) = open {
                                open(chat_id);
                            }
                        }
                    },
                    move |member_chat_id| {
                        if let Some(inner) = opening.upgrade() {
                            let open = inner.on_open.borrow().clone();
                            if let Some(open) = open {
                                open(member_chat_id);
                            }
                        }
                    },
                    |_| {},
                    move || {
                        if let Some(row) = returning.as_ref().and_then(|row| row.upgrade()) {
                            row.grab_focus();
                        }
                    },
                );
            });
        }
        ContactAction::Edit => {
            let returning = inner.rows.borrow().get(&user_id).map(|row| row.downgrade());
            crate::contact_form::present_edit(
                &inner.session,
                &inner.announcer,
                &inner.window,
                user,
                move || {
                    if let Some(row) = returning.as_ref().and_then(|row| row.upgrade()) {
                        row.grab_focus();
                    }
                },
            );
        }
        ContactAction::Share => {
            crate::forward::present_contact(&inner.session, &inner.announcer, &inner.window, user);
        }
        ContactAction::Delete => {
            let weak = Rc::downgrade(inner);
            inner.dialog_open.set(true);
            crate::contact_form::confirm_delete(
                &inner.session,
                &inner.announcer,
                &inner.window,
                &user,
                move |removed| {
                    // The row goes with the `updateUser` that follows; until
                    // then, and after a refusal, focus stays on it.
                    if let Some(inner) = weak.upgrade() {
                        inner.dialog_open.set(false);
                        if !removed {
                            let row = inner.rows.borrow().get(&user_id).cloned();
                            if let Some(row) = row {
                                row.grab_focus();
                            }
                        }
                    }
                },
            );
        }
    }
}

/// Runs `then` with the private chat with `user_id`, creating it first when
/// this account has never written to them.
fn with_chat(inner: &Rc<Inner>, user_id: UserId, then: impl FnOnce(&Rc<Inner>, ChatId) + 'static) {
    let inner = Rc::clone(inner);
    glib::spawn_future_local(async move {
        match inner.session.private_chat_id(user_id).await {
            Ok(chat_id) => then(&inner, chat_id),
            Err(error) => {
                tracing::warn!(%error, "the chat with a contact could not be opened");
                inner.announcer.announce(
                    Class::Urgent,
                    &t!("contacts-open-failed", error = error.to_string()),
                );
            }
        }
    });
}

/// A secret chat is a second, separate conversation with the same person,
/// so it is asked about first, as it is from the chat list.
fn start_secret_chat(inner: &Rc<Inner>, user: &User) {
    let name = tg_summary::contact_name(user);
    let dialog = adw::AlertDialog::new(
        Some(&t!("chat-list-secret-heading", title = name.as_str())),
        Some(&t!("chat-list-secret-body")),
    );
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("start", &t!("chat-list-secret-start"));
    dialog.set_default_response(Some("start"));
    dialog.set_close_response("cancel");
    let inner = Rc::clone(inner);
    let user_id = user.id;
    glib::spawn_future_local(async move {
        inner.dialog_open.set(true);
        let answer = dialog.choose_future(Some(&inner.window)).await;
        inner.dialog_open.set(false);
        if answer != "start" {
            return;
        }
        match inner.session.create_secret_chat(user_id).await {
            Ok(chat_id) => {
                inner.announcer.announce(
                    Class::Urgent,
                    &t!("chat-list-secret-created", title = name.as_str()),
                );
                let open = inner.on_open.borrow().clone();
                if let Some(open) = open {
                    open(chat_id);
                }
            }
            Err(tg_core::session::SecretChatFailure {
                error,
                created: Some(_),
            }) => inner.announcer.announce(
                Class::Urgent,
                &t!(
                    "chat-list-secret-created-unopened",
                    title = name.as_str(),
                    error = error.to_string()
                ),
            ),
            Err(tg_core::session::SecretChatFailure {
                error,
                created: None,
            }) => inner.announcer.announce(
                Class::Urgent,
                &t!("chat-list-secret-failed", error = error.to_string()),
            ),
        }
    });
}

/// Two contact rows as the accessibility fixture shows them, drawn by the
/// real row builder: each must be one node whose name is its sentence, with
/// the avatar and labels nowhere in the tree.
pub(crate) fn accessibility_fixture() -> gtk::ListBox {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["card-list"])
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label(&t!("contacts-list-label")),
        gtk::accessible::Property::Description(&tg_summary::contacts_list_description(
            &tg_core::shortcuts::Keymap::default(),
        )),
    ]);
    let person = |id, first: &str, last: &str, presence| User {
        id,
        first_name: first.into(),
        last_name: last.into(),
        phone_number: String::new(),
        usernames: Vec::new(),
        kind: tg_core::types::UserKind::Regular,
        is_online: presence == tg_core::types::UserPresence::Online,
        presence,
        is_premium: false,
        is_contact: true,
        is_mutual_contact: true,
        reads_all_group_messages: false,
    };
    for user in [
        person(1, "Ada", "Byron", tg_core::types::UserPresence::Online),
        person(2, "Grace", "", tg_core::types::UserPresence::LastWeek),
    ] {
        let row = gtk::ListBoxRow::builder().activatable(true).build();
        fill_row(&row, &user, &tg_summary::contact_row_label(&user, 0));
        list.append(&row);
    }
    list
}

fn now_unix() -> i64 {
    glib::real_time() / 1_000_000
}
