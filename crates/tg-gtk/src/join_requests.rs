//! The people waiting to join a group or channel, and the answers an
//! administrator gives them.
//!
//! Opened from the chat information window when this account may answer
//! (`tg_core::join_requests::offers_join_requests`). One row per person, read
//! as one sentence (`tg_summary::join_request_label`); `Enter` or the `Menu`
//! key on a row offers Approve, Decline and, with the right to ban, Decline
//! and ban (`request_actions`). Each answer is reported as TDLib gave it, and
//! an answered row leaves the list with focus on its neighbour. Approve all
//! and Decline all answer every request at once, after asking.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use tg_core::join_requests::{request_actions, JoinRequest, JoinRequestAction, JoinRequestOutcome};
use tg_core::localtime::now_unix;
use tg_core::types::{ChatId, ChatMemberStatus};
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::menu::{Anchor, MenuItem, MenuLine};
use crate::{focus, menu};

/// How many requests one page asks for. TDLib takes up to 100.
const PAGE: i64 = 50;
/// The cap the other paged lists use, for a bounded accessibility tree.
const MAX_ROWS: usize = 500;

enum Row {
    Request { request: JoinRequest, name: String },
    More,
}

/// Owned by the window's close-request handler; everything the window's own
/// widgets reach it through is weak, as in the event log.
struct Controller {
    session: Arc<Session>,
    announcer: Announcer,
    window: glib::WeakRef<gtk::Window>,
    chat_id: ChatId,
    /// This account's standing, which decides whether a ban is offered.
    my_status: ChatMemberStatus,
    list: gtk::ListBox,
    status: gtk::Label,
    approve_all: gtk::Button,
    decline_all: gtk::Button,
    /// Where the keyboard goes once nobody is left to answer.
    close: gtk::Button,
    rows: RefCell<Vec<Row>>,
    total: Cell<i64>,
    loading: Cell<bool>,
    /// An answer or a question is out: one at a time.
    busy: Cell<bool>,
    /// One of this window's questions is up, and owns Escape.
    dialog_open: Cell<bool>,
    exhausted: Cell<bool>,
    /// Moved by every reload, so a page asked for before it is dropped and
    /// asked for again rather than drawn into the emptied list.
    generation: Cell<u64>,
}

/// Opens the list for `chat_id`, whose title the heading names.
pub fn present(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    chat_id: ChatId,
    chat_title: &str,
    my_status: ChatMemberStatus,
    on_close: Rc<dyn Fn()>,
) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(t!("join-requests-title"))
        .default_width(560)
        .default_height(520)
        .build();
    window.update_property(&[gtk::accessible::Property::Modal(true)]);

    let content = crate::widgets::dialog_content(10);
    content.append(
        &gtk::Label::builder()
            .label(t!("join-requests-heading", chat = chat_title))
            .wrap(true)
            .xalign(0.0)
            .css_classes(["title-3"])
            .accessible_role(gtk::AccessibleRole::Heading)
            .build(),
    );
    let status = crate::widgets::status_label(t!("common-loading"));
    content.append(&status);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["card-list"])
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label(&t!("join-requests-list")),
        gtk::accessible::Property::Description(&t!("join-requests-list-help")),
    ]);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .vexpand(true)
        .build();
    content.append(&scroller);

    let buttons = crate::widgets::button_row();
    let approve_all = gtk::Button::with_label(&t!("join-requests-approve-all"));
    let decline_all = gtk::Button::with_label(&t!("join-requests-decline-all"));
    decline_all.add_css_class("destructive-action");
    let close = gtk::Button::with_label(&t!("common-close"));
    // Nothing to answer until a page says there is.
    approve_all.set_sensitive(false);
    decline_all.set_sensitive(false);
    buttons.append(&approve_all);
    buttons.append(&decline_all);
    buttons.append(&close);
    content.append(&buttons);
    window.set_child(Some(&content));

    let controller = Rc::new(Controller {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        window: window.downgrade(),
        chat_id,
        my_status,
        list: list.clone(),
        status,
        approve_all: approve_all.clone(),
        decline_all: decline_all.clone(),
        close: close.clone(),
        rows: RefCell::new(Vec::new()),
        total: Cell::new(0),
        loading: Cell::new(false),
        busy: Cell::new(false),
        dialog_open: Cell::new(false),
        exhausted: Cell::new(false),
        generation: Cell::new(0),
    });

    focus::make_single_tab_stop(
        &list,
        {
            let (approve_all, close) = (approve_all.downgrade(), close.downgrade());
            move || {
                approve_all
                    .upgrade()
                    .filter(|button| button.is_sensitive())
                    .map(Cast::upcast)
                    .or_else(|| close.upgrade().map(Cast::upcast))
            }
        },
        {
            let close = close.downgrade();
            move || close.upgrade().map(Cast::upcast)
        },
    );
    focus::ignore_horizontal_arrows(&list);

    list.connect_row_activated({
        let controller = Rc::downgrade(&controller);
        move |_, row| {
            let Some(controller) = controller.upgrade() else {
                return;
            };
            let is_more = matches!(
                controller.rows.borrow().get(row.index().max(0) as usize),
                Some(Row::More)
            );
            if is_more {
                load(&controller);
            } else {
                open_request_menu(&controller, row, None);
            }
        }
    });
    menu::wire_list_context_menu(&list, {
        let controller = Rc::downgrade(&controller);
        move |point| {
            let Some(controller) = controller.upgrade() else {
                return;
            };
            let row = controller
                .list
                .focus_child()
                .and_downcast::<gtk::ListBoxRow>()
                .or_else(|| controller.list.selected_row());
            if let Some(row) = row {
                open_request_menu(&controller, &row, point);
            }
        }
    });
    for (button, approve) in [(&approve_all, true), (&decline_all, false)] {
        button.connect_clicked({
            let controller = Rc::downgrade(&controller);
            move |_| {
                if let Some(controller) = controller.upgrade() {
                    answer_all(&controller, approve);
                }
            }
        });
    }
    crate::widgets::close_on_click(&close, &window);

    // Escape belongs to an open popover or question first, then closes the
    // window.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed({
        let controller = Rc::downgrade(&controller);
        move |_, key, _, _| {
            let Some(controller) = controller.upgrade() else {
                return glib::Propagation::Proceed;
            };
            let Some(window) = controller.window.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if key != gtk::gdk::Key::Escape
                || controller.dialog_open.get()
                || focus::focus_is_inside_popover(&window)
            {
                return glib::Propagation::Proceed;
            }
            window.close();
            glib::Propagation::Stop
        }
    });
    window.add_controller(keys);
    window.connect_close_request({
        let controller = Rc::clone(&controller);
        move |_| {
            // Answers still out report themselves from the window behind;
            // the rows they would remove go with this window.
            controller.rows.borrow_mut().clear();
            on_close();
            glib::Propagation::Proceed
        }
    });
    announcer.add_root(&window);
    window.present();
    // Focus goes to the first request once the page is in (`load`): put on
    // the list while it is empty, it would rest on the bare list box, and
    // the first arrow would leave the list instead of reading a request.
    load(&controller);
}

/// Loads the next page, continuing after the last request listed.
fn load(controller: &Rc<Controller>) {
    if controller.loading.replace(true) || controller.exhausted.get() {
        return;
    }
    let after = controller
        .rows
        .borrow()
        .iter()
        .rev()
        .find_map(|row| match row {
            Row::Request { request, .. } => Some(request.clone()),
            Row::More => None,
        });
    let generation = controller.generation.get();
    let controller = Rc::clone(controller);
    glib::spawn_future_local(async move {
        let result = controller
            .session
            .join_requests(controller.chat_id, after.as_ref(), PAGE)
            .await;
        // Names are read before anything is drawn, and the generation is
        // checked after them: a reload while a name was being fetched must
        // not have this page's rows drawn into the list it emptied.
        let page = match result {
            Ok(page) => {
                let mut people = Vec::with_capacity(page.requests.len());
                for request in &page.requests {
                    people.push(person(&controller.session, request.user_id).await);
                }
                Ok((page, people))
            }
            Err(error) => Err(error),
        };
        controller.loading.set(false);
        if controller.generation.get() != generation {
            load(&controller);
            return;
        }
        let (page, people) = match page {
            Ok(page) => page,
            Err(error) => {
                tracing::warn!(%error, "loading join requests failed");
                let message = t!("join-requests-load-failed", error = error.to_string());
                controller.status.set_label(&message);
                controller.announcer.announce(Class::Urgent, &message);
                return;
            }
        };
        // The row that asked for more goes; the page takes its place.
        let more_at = controller
            .rows
            .borrow()
            .iter()
            .position(|row| matches!(row, Row::More));
        if let Some(index) = more_at {
            if let Some(row) = controller.list.row_at_index(index as i32) {
                controller.list.remove(&row);
            }
            controller.rows.borrow_mut().remove(index);
        }
        let first_new = controller.rows.borrow().len();
        for (request, (name, username)) in page.requests.iter().zip(people) {
            let narration = tg_summary::join_request_label(&name, &username, request, now_unix());
            crate::widgets::append_narration_row(&controller.list, &narration);
            controller.rows.borrow_mut().push(Row::Request {
                request: request.clone(),
                name,
            });
        }
        controller.total.set(page.total_count);
        let listed = listed(&controller);
        // An empty page is the end. The count is approximate, so either a
        // full page or a count above what is listed is reason to offer more.
        if page.requests.is_empty() || listed >= MAX_ROWS {
            controller.exhausted.set(true);
        } else if page.requests.len() as i64 >= PAGE || (listed as i64) < page.total_count {
            crate::widgets::append_narration_row(&controller.list, &t!("join-requests-load-more"));
            controller.rows.borrow_mut().push(Row::More);
        }
        refresh_summary(&controller);
        // The first page, or the next one after "Load more": focus goes to
        // its first request. A next page that came back empty leaves the
        // last request listed; a list with nothing in it leaves Close.
        if more_at.is_some() || first_new == 0 {
            let target = controller.list.row_at_index(first_new as i32).or_else(|| {
                first_new
                    .checked_sub(1)
                    .and_then(|last| controller.list.row_at_index(last as i32))
            });
            match target {
                Some(row) => {
                    controller.list.select_row(Some(&row));
                    row.grab_focus();
                }
                None => {
                    controller.close.grab_focus();
                }
            }
        }
    });
}

/// The person's name and username, from the store or from TDLib.
async fn person(session: &Arc<Session>, user_id: i64) -> (String, String) {
    let user = match session.store.user(user_id) {
        Some(user) => Some(user),
        None => session.fetch_user(user_id).await.ok(),
    };
    match user {
        Some(user) if !user.full_name().trim().is_empty() => {
            (user.full_name(), user.first_username())
        }
        Some(user) => (
            t!("members-user-fallback", id = user_id.to_string()),
            user.first_username(),
        ),
        None => (
            t!("members-user-fallback", id = user_id.to_string()),
            String::new(),
        ),
    }
}

fn listed(controller: &Controller) -> usize {
    controller
        .rows
        .borrow()
        .iter()
        .filter(|row| matches!(row, Row::Request { .. }))
        .count()
}

/// The status line, and whether the answer-all buttons have anything to
/// answer.
fn refresh_summary(controller: &Controller) {
    let shown = listed(controller);
    controller
        .status
        .set_label(&tg_summary::join_request_summary(
            shown,
            controller.total.get(),
        ));
    controller.approve_all.set_sensitive(shown > 0);
    controller.decline_all.set_sensitive(shown > 0);
}

fn open_request_menu(
    controller: &Rc<Controller>,
    row: &gtk::ListBoxRow,
    point: Option<(f64, f64)>,
) {
    let index = row.index().max(0) as usize;
    let (request, name) = match controller.rows.borrow().get(index) {
        Some(Row::Request { request, name }) => (request.clone(), name.clone()),
        _ => return,
    };
    if controller.busy.get() {
        controller
            .announcer
            .announce(Class::Info, &t!("join-requests-busy"));
        return;
    }
    let is_supergroup = controller
        .session
        .store
        .chat(controller.chat_id)
        .is_some_and(|chat| matches!(chat.kind, tg_core::types::ChatKind::Supergroup { .. }));
    let lines: Vec<MenuLine> = request_actions(controller.my_status, is_supergroup)
        .into_iter()
        .map(|action| {
            MenuLine::Item(MenuItem {
                id: action.id().to_owned(),
                label: action_label(action),
                accelerator: None,
            })
        })
        .collect();
    let anchor = match point {
        Some((x, y)) => Anchor::Point(x, y),
        None => Anchor::Widget(row.upcast_ref()),
    };
    let acting = Rc::downgrade(controller);
    let closing = Rc::downgrade(controller);
    menu::present(
        &controller.list,
        anchor,
        lines,
        &t!("join-requests-menu-title", name = name.as_str()),
        move |id| {
            if let (Some(controller), Some(action)) =
                (acting.upgrade(), JoinRequestAction::from_id(id))
            {
                answer(&controller, &request, &name, action);
            }
        },
        move || {
            let Some(closing) = closing.upgrade() else {
                return;
            };
            if !closing.busy.get() {
                focus::focus_list(&closing.list);
            }
        },
    );
}

fn action_label(action: JoinRequestAction) -> String {
    match action {
        JoinRequestAction::Approve => t!("join-requests-approve"),
        JoinRequestAction::Decline => t!("join-requests-decline"),
        JoinRequestAction::DeclineAndBan => t!("join-requests-decline-ban"),
    }
}

/// Answers one request and says what came of it. An answered row leaves
/// the list, and focus goes to the row that took its place.
fn answer(
    controller: &Rc<Controller>,
    request: &JoinRequest,
    name: &str,
    action: JoinRequestAction,
) {
    if controller.busy.replace(true) {
        return;
    }
    let controller = Rc::clone(controller);
    let user_id = request.user_id;
    let name = name.to_owned();
    glib::spawn_future_local(async move {
        let outcome = controller
            .session
            .answer_join_request(controller.chat_id, user_id, action)
            .await;
        controller.busy.set(false);
        let name = name.as_str();
        let message = match &outcome {
            JoinRequestOutcome::Approved => t!("join-requests-approved", name = name),
            JoinRequestOutcome::Declined => t!("join-requests-declined", name = name),
            JoinRequestOutcome::DeclinedAndBanned => {
                t!("join-requests-declined-banned", name = name)
            }
            JoinRequestOutcome::DeclinedNotBanned(error) => t!(
                "join-requests-declined-not-banned",
                name = name,
                error = error.as_str()
            ),
            JoinRequestOutcome::Failed(error) => t!(
                "join-requests-answer-failed",
                name = name,
                error = error.as_str()
            ),
        };
        if outcome.answered() {
            remove_request(&controller, user_id);
        } else {
            // The row stays; the keyboard goes back to it from the menu.
            focus::focus_list(&controller.list);
        }
        let class = if outcome.is_failure() {
            Class::Urgent
        } else {
            Class::Info
        };
        controller.announcer.announce(class, &message);
    });
}

/// Takes an answered request out of the list and keeps the keyboard on the
/// row that took its place, or on the status line once nobody is left.
fn remove_request(controller: &Rc<Controller>, user_id: i64) {
    let index =
        controller.rows.borrow().iter().position(
            |row| matches!(row, Row::Request { request, .. } if request.user_id == user_id),
        );
    let Some(index) = index else {
        return;
    };
    if let Some(row) = controller.list.row_at_index(index as i32) {
        controller.list.remove(&row);
    }
    controller.rows.borrow_mut().remove(index);
    controller.total.set((controller.total.get() - 1).max(0));
    refresh_summary(controller);
    let count = controller.rows.borrow().len();
    if count == 0 {
        controller.close.grab_focus();
        return;
    }
    let target = index.min(count - 1);
    if let Some(row) = controller.list.row_at_index(target as i32) {
        row.grab_focus();
    }
}

/// Approves or declines every request at once, after asking.
fn answer_all(controller: &Rc<Controller>, approve: bool) {
    if controller.busy.replace(true) {
        return;
    }
    let Some(window) = controller.window.upgrade() else {
        controller.busy.set(false);
        return;
    };
    let count = controller.total.get().max(listed(controller) as i64);
    let (heading, body, confirm) = if approve {
        (
            t!("join-requests-approve-all-heading", count = count),
            t!("join-requests-approve-all-body"),
            t!("join-requests-approve-all-confirm"),
        )
    } else {
        (
            t!("join-requests-decline-all-heading", count = count),
            t!("join-requests-decline-all-body"),
            t!("join-requests-decline-all-confirm"),
        )
    };
    let dialog = adw::AlertDialog::new(Some(&heading), Some(&body));
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("go", &confirm);
    if !approve {
        dialog.set_response_appearance("go", adw::ResponseAppearance::Destructive);
    }
    // Every request at once: Enter must not answer them merely because the
    // question appeared.
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let controller = Rc::clone(controller);
    glib::spawn_future_local(async move {
        controller.dialog_open.set(true);
        let response = dialog.choose_future(Some(&window)).await;
        controller.dialog_open.set(false);
        if response != "go" {
            controller.busy.set(false);
            return;
        }
        let result = controller
            .session
            .answer_all_join_requests(controller.chat_id, approve)
            .await;
        controller.busy.set(false);
        match result {
            Ok(()) => {
                controller.announcer.announce(
                    Class::Info,
                    &if approve {
                        t!("join-requests-all-approved")
                    } else {
                        t!("join-requests-all-declined")
                    },
                );
                reload(&controller);
            }
            Err(error) => controller.announcer.announce(
                Class::Urgent,
                &t!("join-requests-all-failed", error = error.to_string()),
            ),
        }
    });
}

/// Reads the list again from the start: after answering everyone, what is
/// left is what the server says, not what this window assumed.
fn reload(controller: &Rc<Controller>) {
    controller.generation.set(controller.generation.get() + 1);
    controller.rows.borrow_mut().clear();
    while let Some(row) = controller.list.first_child() {
        controller.list.remove(&row);
    }
    controller.exhausted.set(false);
    controller.total.set(0);
    controller.status.set_label(&t!("common-loading"));
    controller.close.grab_focus();
    load(controller);
}
