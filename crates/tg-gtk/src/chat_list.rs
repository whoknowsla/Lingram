//! Chat-list controller: mirrors the ordered
//! store index into a `gtk::ListBox` with an incremental remove+insert
//! algorithm — never a full rebuild per update. Rows update in place when
//! only content changed, so GTK keeps selection and AT focus stable.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use glib::clone;
use tg_core::actions::{chat_menu, ChatAction, ChatContext, MenuEntry};
use tg_core::call::{call_choices, CallMedia, CallOffer, RunningCall};
use tg_core::chat_selection::{
    chat_selection_menu, targets, BulkOutcome, ChatSelectionAction, SelectedChat,
};
use tg_core::events::{ChatListChangeKind, EventFilter, SemanticEvent};
use tg_core::localtime::now_unix;
use tg_core::selection::Selection;
use tg_core::shortcuts::{Command, Keymap};
use tg_core::types::{Chat, ChatId, ChatKind, ChatListKey, UserKind};
use tg_core::Session;
use tg_i18n::t;
use tg_summary::ChatRowFacts;

use crate::announcer::{Announcer, Class};
use crate::menu::{Anchor, MenuItem, MenuLine};
use crate::prefs::Prefs;
use crate::{calls, focus, menu, style};

const PAGE: usize = 40;
type ChatHandler = Rc<dyn Fn(ChatId)>;
type ModalHandler = Rc<dyn Fn(bool)>;
type CallHandler = Rc<dyn Fn(CallMedia, ChatId)>;

pub struct ChatList {
    pub root: gtk::Widget,
    pub list: gtk::ListBox,
    controller: Rc<Controller>,
}

impl ChatList {
    /// The handler is stored rather than bound straight to `row-activated`,
    /// because opening a chat is not only a row activation: starting a secret
    /// chat from the context menu has to open the conversation TDLib just
    /// created, and it has no row to activate yet.
    pub fn connect_open(&self, handler: impl Fn(ChatId) + 'static) {
        *self.controller.on_open.borrow_mut() = Some(Rc::new(handler));
    }

    /// Called once, when the list first has rows in it. The chat list is
    /// filled asynchronously, so anything that wants to put focus on a row
    /// has to wait for this rather than for sign-in.
    pub fn connect_populated(&self, handler: impl Fn() + 'static) {
        *self.controller.on_populated.borrow_mut() = Some(Rc::new(handler));
        self.controller.notify_populated();
    }

    pub fn show_list(&self, list: ChatListKey) {
        Controller::show_list(&self.controller, list);
    }

    pub fn connect_deleted(&self, handler: impl Fn(ChatId) + 'static) {
        *self.controller.on_deleted.borrow_mut() = Some(Rc::new(handler));
    }

    /// Reports whether one of this list's confirmations is up. The shell
    /// hands that to the conversation, because Escape is resolved once for
    /// the whole surface: without it, Escape aimed at a chat-row dialog
    /// unwinds the conversation ladder behind it and closes the chat.
    pub fn connect_modal(&self, handler: impl Fn(bool) + 'static) {
        *self.controller.on_modal.borrow_mut() = Some(Rc::new(handler));
    }

    /// The Call submenu's entries: Voice call and the group's video chat
    /// come as [`CallMedia::Voice`], Video call as [`CallMedia::Video`] —
    /// what the two keys mean on the same chat, so the shell resolves both
    /// the same way (`tg_core::call::call_shortcut`).
    pub fn connect_call(&self, handler: impl Fn(CallMedia, ChatId) + 'static) {
        *self.controller.on_call.borrow_mut() = Some(Rc::new(handler));
    }

    /// While this application is in a call the submenu offers no call with a
    /// person, as the conversation header offers none, and no video chat the
    /// keys would refuse as a second call (`tg_core::call::call_choices`).
    pub fn set_running_call(&self, running: Option<RunningCall>) {
        self.controller.running_call.set(running);
    }

    /// What the shell's Escape needs from the list: whether chats are being
    /// chosen, and a way to stop. Weak, because the shell keeps it in a
    /// handler that outlives nothing it should keep alive.
    pub fn selection_handle(&self) -> ChatListSelection {
        ChatListSelection {
            controller: Rc::downgrade(&self.controller),
        }
    }

    /// The chat whose row has keyboard focus, if focus is on one.
    pub fn chat_with_focus(&self) -> Option<ChatId> {
        let focus = self.list.root()?.focus()?;
        if !focus.is_ancestor(&self.list) {
            return None;
        }
        let row = if let Some(row) = focus.downcast_ref::<gtk::ListBoxRow>() {
            row.clone()
        } else {
            focus
                .ancestor(gtk::ListBoxRow::static_type())?
                .downcast()
                .ok()?
        };
        Some(row_chat_id(&row)).filter(|chat_id| *chat_id != 0)
    }
}

/// See [`ChatList::selection_handle`].
#[derive(Clone)]
pub struct ChatListSelection {
    controller: std::rc::Weak<Controller>,
}

impl ChatListSelection {
    /// True while the list's rows are check boxes.
    pub fn is_active(&self) -> bool {
        self.controller
            .upgrade()
            .is_some_and(|controller| controller.selection.borrow().is_active())
    }

    /// Whether keyboard focus is on the list or one of its rows.
    pub fn has_focus_within(&self) -> bool {
        self.controller.upgrade().is_some_and(|controller| {
            controller
                .list
                .root()
                .and_then(|root| root.focus())
                .is_some_and(|focus| {
                    focus.is_ancestor(&controller.list) || focus == controller.list
                })
                && !crate::focus::focus_is_inside_popover(&controller.window)
        })
    }

    pub fn leave(&self) {
        if let Some(controller) = self.controller.upgrade() {
            controller.leave_selection();
        }
    }

    /// The list on screen: the main list, the archive or a folder.
    pub fn current_list(&self) -> Option<ChatListKey> {
        self.controller
            .upgrade()
            .map(|controller| controller.current_list.get())
    }
}

struct Controller {
    session: Arc<Session>,
    announcer: Announcer,
    prefs: Prefs,
    window: gtk::Window,
    list: gtk::ListBox,
    current_list: Cell<ChatListKey>,
    /// Render-order mirror: chat id per ListBox row index.
    order: RefCell<Vec<ChatId>>,
    /// How many rows may be materialized. TDLib hands us the whole cached
    /// chat list at once; rendering all of it would put thousands of nodes
    /// in the accessibility tree for a screen reader to walk.
    rendered_cap: Cell<usize>,
    /// A `loadChats` asked for by scrolling is still out. Scrolling fires on
    /// every step of the wheel and every frame of an animation; without this
    /// each one queued another request for the same chats.
    requesting: Cell<bool>,
    on_populated: RefCell<Option<Rc<dyn Fn()>>>,
    populated: Cell<bool>,
    on_deleted: RefCell<Option<ChatHandler>>,
    on_open: RefCell<Option<ChatHandler>>,
    on_modal: RefCell<Option<ModalHandler>>,
    on_call: RefCell<Option<CallHandler>>,
    running_call: Cell<Option<RunningCall>>,
    /// The chats ticked while several are being chosen. Rows are check
    /// boxes only while it is active, and a row's role is fixed when it is
    /// built, so entering or leaving rebuilds them.
    selection: RefCell<Selection>,
}

impl Controller {
    /// Announces a dialog of this list's own opening or closing.
    fn set_modal(&self, open: bool) {
        // Cloned out first, as `notify_populated` does: in an `if let` the
        // borrow would last through the call, and a handler that replaced
        // itself would find the cell still borrowed.
        let handler = self.on_modal.borrow().clone();
        if let Some(handler) = handler {
            handler(open);
        }
    }

    fn open(&self, chat_id: ChatId) {
        if chat_id == 0 {
            return;
        }
        let handler = self.on_open.borrow().clone();
        if let Some(handler) = handler {
            handler(chat_id);
        }
    }
}

pub fn build(
    session: &Arc<Session>,
    announcer: &Announcer,
    window: &gtk::Window,
    prefs: &Prefs,
) -> ChatList {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["navigation-sidebar", "chat-list"])
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label(&t!("chat-list-label")),
        gtk::accessible::Property::Description(&tg_summary::chat_list_key_description(
            &prefs.keymap(),
        )),
    ]);
    // The description names the selection key, which the user may change.
    prefs.connect_changed({
        let list = list.downgrade();
        let prefs = prefs.clone();
        move |_| {
            if let Some(list) = list.upgrade() {
                list.update_property(&[gtk::accessible::Property::Description(
                    &tg_summary::chat_list_key_description(&prefs.keymap()),
                )]);
            }
        }
    });

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .vexpand(true)
        .build();

    let controller = Rc::new(Controller {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        prefs: prefs.clone(),
        window: window.clone(),
        list: list.clone(),
        current_list: Cell::new(ChatListKey::Main),
        order: RefCell::new(Vec::new()),
        rendered_cap: Cell::new(PAGE),
        requesting: Cell::new(false),
        on_populated: RefCell::new(None),
        populated: Cell::new(false),
        on_deleted: RefCell::new(None),
        on_open: RefCell::new(None),
        on_modal: RefCell::new(None),
        on_call: RefCell::new(None),
        running_call: Cell::new(None),
        selection: RefCell::new(Selection::default()),
    });

    // Every row says when its last message came, so a change of clock
    // redraws them, each in place: the list keeps its rows and its focus.
    // The listener goes with the list.
    let listener = crate::clock::on_change(prefs, {
        let controller = Rc::downgrade(&controller);
        move || {
            if let Some(controller) = controller.upgrade() {
                controller.refresh_all_rows();
            }
        }
    });
    let listening = prefs.clone();
    list.connect_destroy(move |_| listening.disconnect(listener));

    // Weak, here and on the scroller below: the controller owns the list, so
    // a strong reference from the list's own handlers would be a cycle that
    // outlives the surface. `ChatList` and the event task hold it.
    list.connect_row_activated(clone!(
        #[weak]
        controller,
        move |_, row| {
            // While chats are being chosen a row is a check box: activating it
            // ticks it, and never opens a chat the user meant to choose.
            if controller.selection.borrow().is_active() {
                controller.toggle_selection(row_chat_id(row));
            } else {
                controller.open(row_chat_id(row));
            }
        }
    ));

    wire_context_menu(&controller);
    wire_selection_keys(&controller);

    // Load more when scrolled near the bottom (Layer B incremental load).
    let vadj = scroller.vadjustment();
    vadj.connect_value_changed(clone!(
        #[weak]
        controller,
        move |adj| {
            if adj.value() + adj.page_size() >= adj.upper() - 200.0 {
                controller.grow();
                let target = controller.order.borrow().len() + PAGE;
                request_chats(&controller, target);
            }
        }
    ));

    // Subscribe-then-snapshot: events queued during the initial fill are
    // applied afterwards, so no gap is possible (ADR-2). The initial
    // `loadChats` waits for authorization — and re-runs after every TDLib
    // restart, once the client is Ready again.
    let mut events = session.subscribe(EventFilter::ChatList);
    let mut auth_rx = session.auth_state();
    glib::spawn_future_local(clone!(
        #[strong]
        controller,
        async move {
            while *auth_rx.borrow_and_update() != tg_core::types::AuthState::Ready {
                if auth_rx.changed().await.is_err() {
                    return;
                }
            }
            controller
                .session
                .ensure_chat_list(controller.current_list.get(), PAGE)
                .await;
            controller.rebuild_from_store();
            while let Some(event) = events.recv().await {
                controller.apply(event);
            }
        }
    ));

    ChatList {
        root: scroller.upcast(),
        list,
        controller,
    }
}

/// One `loadChats` at a time. The next scroll step after it lands asks again
/// if the list is still short, and `ensure_chat_list` itself returns at once
/// when the store already holds `target` chats or the whole list.
fn request_chats(controller: &Rc<Controller>, target: usize) {
    if controller.requesting.replace(true) {
        return;
    }
    let controller = Rc::clone(controller);
    glib::spawn_future_local(async move {
        let list = controller.current_list.get();
        controller.session.ensure_chat_list(list, target).await;
        controller.requesting.set(false);
        // Arrived chats surface as Moved events, which place the ones that
        // land inside the window. Any that arrived out of order, past a gap
        // the window had not reached yet, are filled in here.
        if controller.current_list.get() == list {
            controller.fill();
        }
    });
}

fn row_chat_id(row: &gtk::ListBoxRow) -> ChatId {
    // Chat id travels on the row's widget name (stable, no GObject subclass
    // needed for the milestone).
    row.widget_name().parse().unwrap_or(0)
}

fn wire_context_menu(controller: &Rc<Controller>) {
    menu::wire_list_context_menu(&controller.list, {
        // Weak for the same reason as the list's other handlers.
        let controller = Rc::downgrade(controller);
        move |point| {
            if let Some(controller) = controller.upgrade() {
                open_context_menu(&controller, point);
            }
        }
    });
}

fn open_context_menu(controller: &Rc<Controller>, point: Option<(f64, f64)>) {
    if controller.selection.borrow().is_active() {
        open_selection_menu(controller, point);
        return;
    }
    let focused = controller
        .list
        .focus_child()
        .and_downcast::<gtk::ListBoxRow>()
        .or_else(|| controller.list.selected_row())
        .or_else(|| controller.list.row_at_index(0));
    let Some(row) = focused else {
        return;
    };
    let chat_id = row_chat_id(&row);
    let Some(chat) = controller.session.store.chat(chat_id) else {
        return;
    };
    let list = controller.current_list.get();
    let position = chat.position_in(list);
    let offer = calls::call_offer(&controller.session, &chat);
    let peer_kind = chat
        .kind
        .peer_user_id()
        .and_then(|user_id| controller.session.store.user(user_id))
        .map(|user| user.kind);
    let my_id = controller.session.store.my_id();
    let context = ChatContext {
        list,
        is_pinned: position.is_some_and(|position| position.is_pinned),
        is_muted: chat.is_muted,
        is_saved_messages: chat.is_saved_messages(my_id),
        can_be_archived: chat.can_be_archived(my_id),
        is_unread: chat_is_unread(&chat),
        can_delete: chat.can_be_deleted(),
        can_start_secret_chat: tg_core::secret::can_start_secret_chat(
            &chat.kind,
            match chat.kind {
                ChatKind::Private { user_id } => {
                    controller.session.store.user(user_id).map(|user| user.kind)
                }
                _ => None,
            },
            controller.session.store.my_id(),
        ),
        can_block: tg_core::block::can_block(&chat.kind, controller.session.store.my_id()),
        is_blocked: chat.is_blocked(),
        peer_is_bot: peer_kind == Some(UserKind::Bot),
        can_report: tg_core::report::can_report_chat(
            chat.can_be_reported,
            chat.is_saved_messages(controller.session.store.my_id()),
        ),
        calls: call_choices(&offer, controller.running_call.get()),
    };
    let video_chat_label = match &offer {
        CallOffer::VideoChat(entry) => tg_summary::video_chat_entry_label(entry, now_unix()),
        _ => None,
    };
    let lines = chat_lines(
        &chat_menu(&context),
        &controller.prefs.keymap(),
        video_chat_label,
    );
    if lines.is_empty() {
        return;
    }
    let title = tg_summary::chat_display_title(&chat, &controller.facts_for(&chat));
    let anchor = match point {
        Some((x, y)) => Anchor::Point(x, y),
        None => Anchor::Widget(row.upcast_ref()),
    };
    let acting = Rc::clone(controller);
    let closing = Rc::clone(controller);
    menu::present(
        &controller.list,
        anchor,
        lines,
        &t!("chat-list-actions", title = title.as_str()),
        move |id| run_chat_action(&acting, id, &chat),
        move || {
            let index = closing.order.borrow().iter().position(|id| *id == chat_id);
            if let Some(row) = index.and_then(|index| closing.list.row_at_index(index as i32)) {
                row.grab_focus();
            }
        },
    );
}

/// What Mark as read acts on: any unread counter, or the manual mark.
fn chat_is_unread(chat: &Chat) -> bool {
    chat.unread_count > 0
        || chat.unread_mention_count > 0
        || chat.unread_reaction_count > 0
        || chat.is_marked_as_unread
}

/// The selection key, and Space while chats are being chosen.
///
/// Capture phase, as in the history: `gtk::ListBox` binds Space and Return
/// to "activate the cursor row" at class level, and Space must tick the row
/// rather than open its chat.
fn wire_selection_keys(controller: &Rc<Controller>) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(controller);
    keys.connect_key_pressed(move |key_controller, key, _, state| {
        use gtk::gdk::Key;
        let Some(controller) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        // A menu over the list is parented into it, so its keys pass through
        // here first: they are the menu's, not the list's.
        if crate::focus::focus_is_inside_popover(&controller.window) {
            return glib::Propagation::Proceed;
        }
        let focused = controller
            .list
            .focus_child()
            .and_downcast::<gtk::ListBoxRow>()
            .map(|row| row_chat_id(&row))
            .filter(|chat_id| *chat_id != 0);
        let control_or_alt = state
            .intersects(gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::ALT_MASK);
        if matches!(key, Key::space | Key::KP_Space)
            && !control_or_alt
            && controller.selection.borrow().is_active()
        {
            match focused {
                Some(chat_id) => controller.toggle_selection(chat_id),
                None => controller
                    .announcer
                    .announce(Class::Info, &t!("chat-list-selection-empty")),
            }
            return glib::Propagation::Stop;
        }
        let Some(chord) = crate::keymap::chord_of(key_controller, key, state) else {
            return glib::Propagation::Proceed;
        };
        if !controller
            .prefs
            .keymap()
            .matches(Command::SelectMessages, &chord)
        {
            return glib::Propagation::Proceed;
        }
        if controller.selection.borrow().is_active() {
            controller.leave_selection();
        } else if let Some(chat_id) = focused {
            // Entered with the chat the user is on ticked: the one they meant.
            controller.toggle_selection(chat_id);
        } else {
            return glib::Propagation::Proceed;
        }
        glib::Propagation::Stop
    });
    controller.list.add_controller(keys);
}

/// The menu shown on the Menu key while chats are being chosen: what can be
/// done to all of them, each entry counting the chats it changes.
fn open_selection_menu(controller: &Rc<Controller>, point: Option<(f64, f64)>) {
    let list = controller.current_list.get();
    let chats = controller.selected_chats();
    if chats.is_empty() {
        controller
            .announcer
            .announce(Class::Info, &t!("chat-list-selection-empty"));
        return;
    }
    let entries = chat_selection_menu(list, &chats);
    let lines = menu::lines(&entries, |action| MenuItem {
        id: action.id().to_owned(),
        label: action.label(targets(action, list, &chats).len()),
        accelerator: match action {
            ChatSelectionAction::ClearSelection => controller
                .prefs
                .keymap()
                .chord(Command::SelectMessages)
                .map(tg_core::shortcuts::Chord::to_accelerator),
            _ => None,
        },
    });
    let focused = controller
        .list
        .focus_child()
        .and_downcast::<gtk::ListBoxRow>()
        .or_else(|| controller.list.row_at_index(0));
    let anchor = match (point, focused.as_ref()) {
        (Some((x, y)), _) => Anchor::Point(x, y),
        (None, Some(row)) => Anchor::Widget(row.upcast_ref()),
        (None, None) => Anchor::Widget(controller.list.upcast_ref()),
    };
    let acting = Rc::clone(controller);
    let closing = Rc::clone(controller);
    let focused_chat = focused.as_ref().map(row_chat_id);
    // While the menu is up it owns Escape: without this, Escape would reach
    // the chat list's own rung and clear the selection under the open menu.
    controller.set_modal(true);
    menu::present(
        &controller.list,
        anchor,
        lines,
        &t!("chat-list-selection-actions", count = chats.len()),
        move |id| {
            if let Some(action) = ChatSelectionAction::from_id(id) {
                run_selection_action(&acting, action, &chats);
            }
        },
        move || {
            closing.set_modal(false);
            let index = focused_chat
                .and_then(|chat_id| closing.order.borrow().iter().position(|id| *id == chat_id));
            match index.and_then(|index| closing.list.row_at_index(index as i32)) {
                Some(row) => {
                    row.grab_focus();
                }
                None => {
                    focus::focus_list(&closing.list);
                }
            }
        },
    );
}

/// Carries out one entry of the selection menu on every chosen chat it
/// changes, one request after another, then leaves the mode and says what was
/// done — and, urgently, what was refused, since the rows alone do not show
/// which chats were left as they were.
fn run_selection_action(
    controller: &Rc<Controller>,
    action: ChatSelectionAction,
    chats: &[SelectedChat],
) {
    if action == ChatSelectionAction::ClearSelection {
        controller.leave_selection();
        return;
    }
    let list = controller.current_list.get();
    let ids = targets(action, list, chats);
    if ids.is_empty() {
        return;
    }
    let controller = Rc::clone(controller);
    glib::spawn_future_local(async move {
        if action.needs_confirmation() && !confirm_bulk(&controller, action, ids.len()).await {
            return;
        }
        let mut outcome = BulkOutcome::new();
        let mut deleted = Vec::new();
        // The selection as it is now, after the question: a chat that left
        // the list meanwhile left the selection, and is not acted on.
        let ids: Vec<ChatId> = ids
            .into_iter()
            .filter(|chat_id| controller.selection.borrow().contains(*chat_id))
            .collect();
        for chat_id in ids {
            let Some(chat) = controller.session.store.chat(chat_id) else {
                outcome.record(Err(t!("chat-list-chat-gone")));
                continue;
            };
            let session = &controller.session;
            let result = match action {
                ChatSelectionAction::Archive => {
                    session
                        .move_chat_to_list(chat_id, ChatListKey::Archive)
                        .await
                }
                ChatSelectionAction::Unarchive => {
                    session.move_chat_to_list(chat_id, ChatListKey::Main).await
                }
                ChatSelectionAction::Pin => session.set_chat_pinned(chat_id, list, true).await,
                ChatSelectionAction::Unpin => session.set_chat_pinned(chat_id, list, false).await,
                ChatSelectionAction::Mute => session.set_chat_muted(chat_id, true).await,
                ChatSelectionAction::Unmute => session.set_chat_muted(chat_id, false).await,
                // `toggle_chat_read` flips the chat's current state, so it is
                // asked only of a chat still in the state the menu saw: one
                // read elsewhere since is already where the user wanted it.
                ChatSelectionAction::MarkRead if chat_is_unread(&chat) => {
                    session.toggle_chat_read(&chat).await
                }
                ChatSelectionAction::MarkUnread if !chat_is_unread(&chat) => {
                    session.toggle_chat_read(&chat).await
                }
                ChatSelectionAction::MarkRead | ChatSelectionAction::MarkUnread => Ok(()),
                ChatSelectionAction::ClearHistory => session.clear_chat_history(chat_id).await,
                ChatSelectionAction::Delete => {
                    let result = session.delete_chat(&chat, false).await;
                    if result.is_ok() {
                        deleted.push(chat_id);
                    }
                    result
                }
                ChatSelectionAction::ClearSelection => Ok(()),
            };
            outcome.record(result);
        }
        // The chats were acted on, so the choice is spent.
        if controller.selection.borrow_mut().clear() {
            controller.rebuild_keeping_focus();
        }
        let handler = controller.on_deleted.borrow().clone();
        if let Some(handler) = handler {
            for chat_id in deleted {
                handler(chat_id);
            }
        }
        controller.announcer.announce(
            if outcome.has_failures() {
                Class::Urgent
            } else {
                Class::Info
            },
            &outcome.sentence(action),
        );
    });
}

/// The question before chats are deleted or their history cleared. Cancel is
/// the default: Enter on a dialog the user did not mean to open removes
/// nothing.
async fn confirm_bulk(
    controller: &Rc<Controller>,
    action: ChatSelectionAction,
    count: usize,
) -> bool {
    let (heading, body, confirm) = match action {
        ChatSelectionAction::Delete => (
            t!("chat-list-delete-many-heading", count = count),
            t!("chat-list-delete-many-body"),
            action.label(count),
        ),
        _ => (
            t!("chat-list-clear-many-heading", count = count),
            t!("chat-list-clear-many-body"),
            t!("chat-list-clear-many-confirm"),
        ),
    };
    let dialog = adw::AlertDialog::new(Some(&heading), Some(&body));
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("confirm", &confirm);
    dialog.set_response_appearance("confirm", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    controller.set_modal(true);
    let answer = dialog.choose_future(Some(&controller.window)).await;
    controller.set_modal(false);
    answer == "confirm"
}

/// `video_chat_label` is the group's entry as its header control reads —
/// "Join video chat, 3 participants" — because one entry means several
/// things.
fn chat_lines(
    entries: &[MenuEntry<ChatAction>],
    keymap: &Keymap,
    video_chat_label: Option<String>,
) -> Vec<MenuLine> {
    menu::lines(entries, |action| MenuItem {
        id: action.id().to_owned(),
        label: match (action, &video_chat_label) {
            (ChatAction::VideoChat, Some(label)) => label.clone(),
            _ => action.label().to_owned(),
        },
        accelerator: action.accelerator(keymap),
    })
}

fn run_chat_action(controller: &Rc<Controller>, id: &str, chat: &Chat) {
    let chat = chat.clone();
    let list = controller.current_list.get();
    match id {
        "archive" | "unarchive" => {
            let archive = id == "archive";
            let target = if archive {
                ChatListKey::Archive
            } else {
                ChatListKey::Main
            };
            let controller = Rc::clone(controller);
            glib::spawn_future_local(async move {
                match controller.session.move_chat_to_list(chat.id, target).await {
                    Ok(()) => controller.announcer.announce(
                        Class::Info,
                        &if archive {
                            t!("chat-list-archived")
                        } else {
                            t!("chat-list-unarchived")
                        },
                    ),
                    Err(error) => controller.announcer.announce(
                        Class::Urgent,
                        &t!("chat-list-move-failed", error = error.to_string()),
                    ),
                }
            });
        }
        "pin" | "unpin" => {
            let pin = id == "pin";
            let controller = Rc::clone(controller);
            glib::spawn_future_local(async move {
                match controller.session.set_chat_pinned(chat.id, list, pin).await {
                    Ok(()) => controller.announcer.announce(
                        Class::Info,
                        &if pin {
                            t!("chat-list-pinned")
                        } else {
                            t!("chat-list-unpinned")
                        },
                    ),
                    Err(error) => controller.announcer.announce(
                        Class::Urgent,
                        &if pin {
                            t!("chat-list-pin-failed", error = error.to_string())
                        } else {
                            t!("chat-list-unpin-failed", error = error.to_string())
                        },
                    ),
                }
            });
        }
        "mute" | "unmute" => {
            let mute = id == "mute";
            let controller = Rc::clone(controller);
            glib::spawn_future_local(async move {
                match controller.session.set_chat_muted(chat.id, mute).await {
                    Ok(()) => controller.announcer.announce(
                        Class::Info,
                        &if mute {
                            t!("chat-list-muted")
                        } else {
                            t!("chat-list-unmuted")
                        },
                    ),
                    Err(error) => controller.announcer.announce(
                        Class::Urgent,
                        &t!("chat-list-mute-failed", error = error.to_string()),
                    ),
                }
            });
        }
        "mark-read" | "mark-unread" => {
            let mark_read = id == "mark-read";
            let controller = Rc::clone(controller);
            glib::spawn_future_local(async move {
                match controller.session.toggle_chat_read(&chat).await {
                    Ok(()) => controller.announcer.announce(
                        Class::Info,
                        &if mark_read {
                            t!("chat-list-marked-read")
                        } else {
                            t!("chat-list-marked-unread")
                        },
                    ),
                    Err(error) => controller.announcer.announce(
                        Class::Urgent,
                        &t!("chat-list-read-failed", error = error.to_string()),
                    ),
                }
            });
        }
        "voice-call" | "video-chat" | "video-call" => {
            let media = if id == "video-call" {
                CallMedia::Video
            } else {
                CallMedia::Voice
            };
            let handler = controller.on_call.borrow().clone();
            if let Some(handler) = handler {
                handler(media, chat.id);
            }
        }
        "start-secret-chat" => start_secret_chat_flow(controller, chat),
        "block" | "unblock" => block_chat_flow(controller, chat, id == "block"),
        "report" => report_chat_flow(controller, chat),
        "select" => controller.toggle_selection(chat.id),
        "delete" => delete_chat_flow(controller, chat),
        other => tracing::debug!(action = other, "unhandled chat action"),
    }
}

/// Confirms before creating a secret chat: it is a second, separate
/// conversation with the same person, and a user who meant to open the
/// ordinary one would otherwise find themselves in a chat with no history and
/// no message box.
fn start_secret_chat_flow(controller: &Rc<Controller>, chat: Chat) {
    let ChatKind::Private { user_id } = chat.kind else {
        return;
    };
    let title = tg_summary::chat_display_title(&chat, &controller.facts_for(&chat));
    let dialog = adw::AlertDialog::new(
        Some(&t!("chat-list-secret-heading", title = title.as_str())),
        Some(&t!("chat-list-secret-body")),
    );
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("start", &t!("chat-list-secret-start"));
    dialog.set_default_response(Some("start"));
    dialog.set_close_response("cancel");
    let controller = Rc::clone(controller);
    glib::spawn_future_local(async move {
        controller.set_modal(true);
        let answer = dialog.choose_future(Some(&controller.window)).await;
        controller.set_modal(false);
        if answer != "start" {
            return;
        }
        match controller.session.create_secret_chat(user_id).await {
            Ok(chat_id) => {
                // Urgent: the whole surface is about to change under the user.
                controller.announcer.announce(
                    Class::Urgent,
                    &t!("chat-list-secret-created", title = title.as_str()),
                );
                controller.open(chat_id);
            }
            // The server made the chat; only opening it failed. Saying it
            // was not started would be untrue, and the user would start
            // another.
            Err(tg_core::session::SecretChatFailure {
                error,
                created: Some(_),
            }) => controller.announcer.announce(
                Class::Urgent,
                &t!(
                    "chat-list-secret-created-unopened",
                    title = title.as_str(),
                    error = error.to_string()
                ),
            ),
            Err(tg_core::session::SecretChatFailure {
                error,
                created: None,
            }) => controller.announcer.announce(
                Class::Urgent,
                &t!("chat-list-secret-failed", error = error.to_string()),
            ),
        }
    });
}

/// Blocking and unblocking both ask first. Both directions change what
/// another person may do to this account, and the row they were invoked from
/// says nothing about either afterwards — so the question, and then the
/// announcement, are the whole feedback the user gets.
fn block_chat_flow(controller: &Rc<Controller>, chat: Chat, blocking: bool) {
    let title = tg_summary::chat_display_title(&chat, &controller.facts_for(&chat));
    let bot = chat
        .kind
        .peer_user_id()
        .and_then(|user_id| controller.session.store.user(user_id))
        .is_some_and(|user| user.kind == UserKind::Bot);
    let dialog = adw::AlertDialog::new(
        Some(&tg_summary::block_confirmation_heading(&title, blocking)),
        Some(&tg_summary::block_confirmation_body(&title, blocking, bot)),
    );
    let confirm = if blocking { "block" } else { "unblock" };
    dialog.add_response("cancel", &t!("common-cancel"));
    // The same label the menu entry carried, so the question and the item
    // that asked it cannot drift apart.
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
    // Cancel is the default: Enter on a dialog the user did not mean to open
    // must not change what someone else can do.
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    let controller = Rc::clone(controller);
    glib::spawn_future_local(async move {
        // While the dialog is up it owns Escape, here as in the conversation.
        controller.set_modal(true);
        let answer = dialog.choose_future(Some(&controller.window)).await;
        controller.set_modal(false);
        if answer != confirm {
            return;
        }
        match controller.session.set_chat_blocked(&chat, blocking).await {
            Ok(()) => controller.announcer.announce(
                Class::Info,
                &tg_summary::block_announcement(&title, blocking),
            ),
            Err(error) => controller.announcer.announce(
                Class::Urgent,
                &if blocking {
                    t!("chat-list-block-failed", error = error.to_string())
                } else {
                    t!("chat-list-unblock-failed", error = error.to_string())
                },
            ),
        }
    });
}

/// Opens the report walk for a whole chat. There is no confirmation before
/// it: the walk's own first question *is* the confirmation, and it can be
/// left with Escape without anything having been sent.
fn report_chat_flow(controller: &Rc<Controller>, chat: Chat) {
    let title = tg_summary::chat_display_title(&chat, &controller.facts_for(&chat));
    controller.set_modal(true);
    let closing = Rc::clone(controller);
    crate::report::present(
        &controller.session,
        &controller.announcer,
        &controller.window,
        chat.id,
        chat.kind,
        &title,
        tg_core::report::ReportFlow::new(Vec::new()),
        // A chat row has no selection to make; the dialog says where the
        // messages would have to be chosen instead.
        None,
        Rc::new(move || {
            closing.set_modal(false);
            focus::focus_list(&closing.list);
        }),
    );
}

fn delete_chat_flow(controller: &Rc<Controller>, chat: Chat) {
    let controller = Rc::clone(controller);
    glib::spawn_future_local(async move {
        // Refreshed before the dialog is built, not after it is answered:
        // `can_be_deleted_for_all_users` decides whether the dialog offers
        // the choice at all, so a stale value would offer or withhold it
        // wrongly.
        let chat = controller.session.get_chat(chat.id).await.unwrap_or(chat);
        let title = tg_summary::chat_display_title(&chat, &controller.facts_for(&chat));
        let detail = if matches!(
            chat.kind,
            ChatKind::BasicGroup | ChatKind::Supergroup { .. }
        ) {
            t!("chat-list-delete-leaves")
        } else {
            t!("chat-list-delete-history")
        };
        let dialog = adw::AlertDialog::new(
            Some(&t!("chat-list-delete-heading", title = title.as_str())),
            Some(&detail),
        );

        // "Also delete for {name}" — only where TDLib will honour a revoke.
        let revoke_box = tg_core::permissions::delete_offers_revoke(
            &chat.kind,
            chat.can_be_deleted_for_all_users,
            controller.session.store.my_id(),
        )
        .then(|| {
            let check = gtk::CheckButton::with_label(&t!(
                "chat-list-delete-revoke",
                title = title.as_str()
            ));
            check.update_property(&[gtk::accessible::Property::Description(&t!(
                "chat-list-delete-revoke-description"
            ))]);
            dialog.set_extra_child(Some(&check));
            check
        });

        dialog.add_response("cancel", &t!("common-cancel"));
        dialog.add_response("delete", &t!("chat-list-delete-confirm"));
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        controller.set_modal(true);
        let answer = dialog.choose_future(Some(&controller.window)).await;
        controller.set_modal(false);
        if answer != "delete" {
            return;
        }
        let revoke = revoke_box.is_some_and(|check| check.is_active());
        match controller.session.delete_chat(&chat, revoke).await {
            Ok(()) => {
                controller.announcer.announce(
                    Class::Info,
                    &if revoke {
                        t!("chat-list-deleted-both")
                    } else {
                        t!("chat-list-deleted")
                    },
                );
                let handler = controller.on_deleted.borrow().clone();
                if let Some(handler) = handler {
                    handler(chat.id);
                }
            }
            Err(error) => controller.announcer.announce(
                Class::Urgent,
                &t!("chat-list-delete-failed", error = error.to_string()),
            ),
        }
    });
}

impl Controller {
    fn show_list(controller: &Rc<Controller>, list: ChatListKey) {
        if controller.current_list.replace(list) == list {
            focus::focus_list(&controller.list);
            return;
        }
        // A choice made in one list means nothing in another: Pin and Archive
        // act on the list the chats were chosen in. The rows are rebuilt
        // just below, as check boxes no longer.
        controller.selection.borrow_mut().clear();
        controller.rendered_cap.set(PAGE);
        controller
            .list
            .update_property(&[gtk::accessible::Property::Label(
                &if list == ChatListKey::Archive {
                    t!("chat-list-archived-label")
                } else {
                    t!("chat-list-label")
                },
            )]);
        controller.rebuild_from_store();
        let controller = Rc::clone(controller);
        glib::spawn_future_local(async move {
            controller.session.ensure_chat_list(list, PAGE).await;
            if controller.current_list.get() != list {
                return;
            }
            controller.rebuild_from_store();
            // Which sentence is said depends on the rows alone. Focus can be
            // refused for reasons of its own — the list hidden behind search
            // results, the window not active — and a list with chats in it
            // must never be announced as empty because of that.
            focus::focus_list(&controller.list);
            let empty = controller.order.borrow().is_empty();
            let archive = list == ChatListKey::Archive;
            let text = match (archive, empty) {
                (true, true) => t!("chat-list-archived-empty"),
                (true, false) => t!("chat-list-archived-label"),
                (false, true) => t!("chat-list-empty"),
                (false, false) => t!("chat-list-label"),
            };
            controller.announcer.announce(Class::Info, &text);
        });
    }

    fn rebuild_from_store(&self) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        self.order.borrow_mut().clear();
        let cap = self.rendered_cap.get();
        let ids = self
            .session
            .store
            .with_chat_list(self.current_list.get(), |idx| idx.range(0, cap));
        for id in ids {
            if let Some(chat) = self.session.store.chat(id) {
                let row = self.make_row(&chat);
                self.list.append(&row);
                self.order.borrow_mut().push(id);
            }
        }
        self.notify_populated();
    }

    /// Fires the "first rows are in" callback exactly once.
    fn notify_populated(&self) {
        if self.populated.get() || self.order.borrow().is_empty() {
            return;
        }
        let handler = self.on_populated.borrow().clone();
        if let Some(handler) = handler {
            self.populated.set(true);
            handler();
        }
    }

    /// Opens the window one page past what is drawn (scrolling to the
    /// bottom) and draws the known chats that fit. Chats TDLib has yet to
    /// send land in the opened space as they arrive.
    ///
    /// Measured from the rows drawn rather than from the cap: after removals
    /// the window can hold fewer rows than its cap, and growing only from a
    /// full window left those chats unreachable however far one scrolled.
    fn grow(&self) {
        let rendered = self.order.borrow().len();
        self.rendered_cap
            .set(self.rendered_cap.get().max(rendered + PAGE));
        self.fill();
    }

    /// Makes the rows exactly the store's first `rendered_cap` chats, in the
    /// store's order — the one rule every list event ends on.
    ///
    /// The store is written before its events are published, so by the time
    /// a burst of moves reaches the list the store is already final while the
    /// rows are still catching up. Moving one row per event against that
    /// final store can leave the rows skipping a chat or out of order (a
    /// move computed while another chat was still missing lands one place
    /// off). Comparing the whole window with the store's prefix after each
    /// event cannot drift: whatever the handler did, the rows end as the
    /// store says.
    ///
    /// The row the keyboard is on is never taken from under the user (the
    /// rule `trim_to_cap` keeps): if its chat is still in the list but past
    /// the window, it stays as the last row.
    fn fill(&self) {
        let cap = self.rendered_cap.get();
        let list = self.current_list.get();
        let mut desired: Vec<ChatId> = self
            .session
            .store
            .with_chat_list(list, |idx| idx.range(0, cap))
            .into_iter()
            .filter(|id| self.session.store.with_chat(*id, |_| ()).is_some())
            .collect();
        let focused_row = self.list.focus_child().and_downcast::<gtk::ListBoxRow>();
        let focused = focused_row.as_ref().map(row_chat_id);
        // Where the keyboard was, for when the store no longer lists that
        // chat: its Removed event may still be queued behind this one, and
        // finds no row left to move focus from.
        let focused_index = focused_row.and_then(|row| usize::try_from(row.index()).ok());
        if let Some(focused) = focused {
            // Known to the store as well as listed, like every other id in
            // `desired`: a row cannot be built for a chat the store no longer
            // holds.
            let still_listed = self
                .session
                .store
                .with_chat_list(list, |idx| idx.position_of(focused))
                .is_some()
                && self.session.store.with_chat(focused, |_| ()).is_some();
            if still_listed && !desired.contains(&focused) {
                desired.push(focused);
            }
        }
        let ops = window_ops(&self.order.borrow(), &desired);
        if ops.is_empty() {
            self.notify_populated();
            return;
        }
        let selected = self.list.selected_row().map(|row| row_chat_id(&row));
        // Set when a chat went from the store between building `desired` and
        // placing it — a client that closed clears the store from the
        // reducer's thread. The ops were computed as one sequence, each
        // against the order the ones before it leave, so skipping one would
        // put every later row one place off and the mirror out of step with
        // the list for good. The ops already applied kept the two in step,
        // so stopping here and comparing again is exact.
        let mut resync = false;
        for op in ops {
            match op {
                WindowOp::Place { id, from, to } => {
                    let Some(chat) = self.session.store.chat(id) else {
                        resync = true;
                        break;
                    };
                    let had_focus = from.and_then(|from| {
                        let row = self.list.row_at_index(from as i32)?;
                        let focused = row.has_focus();
                        self.order.borrow_mut().remove(from);
                        self.list.remove(&row);
                        Some(focused)
                    });
                    let row = self.make_row(&chat);
                    self.order.borrow_mut().insert(to, id);
                    self.list.insert(&row, to as i32);
                    if had_focus == Some(true) {
                        row.grab_focus();
                    }
                }
                WindowOp::Truncate(len) => {
                    while self.order.borrow().len() > len {
                        let last = self.order.borrow().len() - 1;
                        self.order.borrow_mut().pop();
                        if let Some(row) = self.list.row_at_index(last as i32) {
                            self.list.remove(&row);
                        }
                    }
                }
            }
        }
        if resync {
            // Against the store as it is now, which no longer lists the
            // missing chat. The selection and focus below are still this
            // call's: they were read before any row moved.
            self.fill();
        }
        // Selection follows the chat, not the index.
        if let Some(selected) = selected {
            let index = self.order.borrow().iter().position(|&id| id == selected);
            if let Some(row) = index.and_then(|index| self.list.row_at_index(index as i32)) {
                self.list.select_row(Some(&row));
            }
        }
        if let (Some(focused), Some(index)) = (focused, focused_index) {
            if !self.order.borrow().contains(&focused) {
                self.focus_row_near(index);
            }
        }
        self.notify_populated();
    }

    fn apply(&self, event: SemanticEvent) {
        match event {
            SemanticEvent::ChatListChanged {
                list,
                chat_id,
                kind,
            } => {
                if list != self.current_list.get() {
                    return;
                }
                match kind {
                    ChatListChangeKind::Removed => self.remove_row(chat_id),
                    ChatListChangeKind::Moved => {
                        self.move_row(chat_id);
                        // The move is placed against a store already
                        // final for the whole burst; this settles the rest.
                        self.fill();
                    }
                    ChatListChangeKind::Updated => self.refresh_row(chat_id),
                }
            }
            SemanticEvent::ChatUpdated { chat_id } => self.refresh_row(chat_id),
            SemanticEvent::HistoryChanged { .. }
            | SemanticEvent::TopicUpdated { .. }
            | SemanticEvent::FileUpdated { .. }
            | SemanticEvent::CallUpdated { .. }
            | SemanticEvent::CallSignalingData { .. }
            | SemanticEvent::GroupCallUpdated { .. }
            | SemanticEvent::GroupCallParticipantsChanged { .. }
            | SemanticEvent::NotificationChanged { .. }
            | SemanticEvent::NotificationsSynchronized { .. }
            | SemanticEvent::ChatFoldersChanged
            | SemanticEvent::UserUpdated { .. } => {}
        }
    }

    fn remove_row(&self, chat_id: ChatId) {
        // A chat that left the list — archived, deleted, moved elsewhere — is
        // no longer one the user can see ticked, so it is not acted on.
        self.selection.borrow_mut().remove_deleted(&[chat_id]);
        // The mirror is updated and its borrow released before any widget is
        // touched: removing a row and moving focus both emit GTK signals, and
        // a handler that reads `order` must not find it borrowed.
        let index = {
            let mut order = self.order.borrow_mut();
            let Some(index) = order.iter().position(|&id| id == chat_id) else {
                return;
            };
            order.remove(index);
            index
        };
        if let Some(row) = self.list.row_at_index(index as i32) {
            let had_focus = row.has_focus();
            self.list.remove(&row);
            // The window keeps its size: the chat just past it moves up into
            // the space, as it does in the store.
            self.fill();
            if had_focus {
                self.focus_row_near(index);
            }
        }
    }

    /// Focuses the row now at `index`, or the last one when the list ended
    /// there — where reading continues after the row the user was on went.
    fn focus_row_near(&self, index: usize) {
        let count = self.order.borrow().len();
        if count == 0 {
            return;
        }
        if let Some(row) = self.list.row_at_index(index.min(count - 1) as i32) {
            row.grab_focus();
        }
    }

    /// Computes the target index from the authoritative index, then
    /// remove+insert (never "move"); updates in place when the index did not
    /// actually change.
    fn move_row(&self, chat_id: ChatId) {
        // `Chat` owns its title, photo, draft and last message, so it is
        // copied out of the store only on the branches that render it — a
        // reordering burst walks most chats without touching a widget.
        if self.session.store.with_chat(chat_id, |_| ()).is_none() {
            return;
        }
        let target = self
            .session
            .store
            .with_chat_list(self.current_list.get(), |idx| idx.position_of(chat_id));
        let Some(target) = target else {
            self.remove_row(chat_id);
            return;
        };
        let current = self.order.borrow().iter().position(|&id| id == chat_id);
        match current {
            Some(index) if index == target => {
                self.refresh_row(chat_id);
            }
            Some(index) => {
                let Some(chat) = self.session.store.chat(chat_id) else {
                    return;
                };
                let focused = self
                    .list
                    .row_at_index(index as i32)
                    .is_some_and(|r| r.has_focus());
                let selected = self
                    .list
                    .selected_row()
                    .is_some_and(|r| r.index() == index as i32);
                // The rows mirror the store's first chats. A chat whose new
                // place is past them — or past the cap — has left the window:
                // parked at the bottom instead, it would stand where another
                // chat belongs and push every later insert one place off.
                // The one exception is the row the keyboard is on, which is
                // never taken from under the user (`trim_to_cap` keeps the
                // same rule): it stays, as the window's last row.
                let insert_at = {
                    let mut order = self.order.borrow_mut();
                    order.remove(index);
                    let inside = target <= order.len() && target < self.rendered_cap.get();
                    let at = if inside {
                        Some(target)
                    } else if focused {
                        Some(order.len())
                    } else {
                        None
                    };
                    if let Some(at) = at {
                        order.insert(at, chat_id);
                    }
                    at
                };
                if let Some(row) = self.list.row_at_index(index as i32) {
                    self.list.remove(&row);
                }
                let Some(insert_at) = insert_at else {
                    self.fill();
                    return;
                };
                let row = self.make_row(&chat);
                self.list.insert(&row, insert_at as i32);
                // Selection/focus follow the chat, not the index.
                if selected {
                    self.list.select_row(Some(&row));
                }
                if focused {
                    row.grab_focus();
                }
            }
            None => {
                // New row: materialize only inside the rendered window. The
                // cap must be read from `rendered_cap`, not from the current
                // row count — during the initial `loadChats` every cached
                // chat arrives as its own position update, and comparing
                // against a count that each insert grows would let the list
                // ratchet open to the entire account.
                let cap = self.rendered_cap.get();
                let rendered = self.order.borrow().len();
                if target <= rendered && target < cap {
                    let Some(chat) = self.session.store.chat(chat_id) else {
                        return;
                    };
                    let row = self.make_row(&chat);
                    self.order.borrow_mut().insert(target, chat_id);
                    self.list.insert(&row, target as i32);
                    self.trim_to_cap();
                    self.notify_populated();
                }
            }
        }
    }

    /// Drops rows that fell past the rendered window after an insert. The
    /// focused row is never removed under the user.
    fn trim_to_cap(&self) {
        let cap = self.rendered_cap.get();
        while self.order.borrow().len() > cap {
            let last = self.order.borrow().len() - 1;
            match self.list.row_at_index(last as i32) {
                Some(row) if !row.has_focus() => {
                    self.list.remove(&row);
                    self.order.borrow_mut().pop();
                }
                _ => break,
            }
        }
    }

    fn refresh_row(&self, chat_id: ChatId) {
        // Most refresh events name a chat that is not in the rendered window
        // — a contact going online fans out to every chat they are in. Find
        // the row first; only then is the chat worth copying out of the
        // store.
        let index = self.order.borrow().iter().position(|&id| id == chat_id);
        let Some(index) = index else {
            return;
        };
        if let Some(chat) = self.session.store.chat(chat_id) {
            self.refresh_row_widget(index, &chat);
        }
    }

    /// Redraws every row in place, for a change that touches them all.
    fn refresh_all_rows(&self) {
        let ids = self.order.borrow().clone();
        for (index, chat_id) in ids.into_iter().enumerate() {
            if let Some(chat) = self.session.store.chat(chat_id) {
                self.refresh_row_widget(index, &chat);
            }
        }
    }

    fn refresh_row_widget(&self, index: usize, chat: &Chat) {
        if let Some(row) = self.list.row_at_index(index as i32) {
            self.populate_row(&row, chat);
        }
    }

    fn make_row(&self, chat: &Chat) -> gtk::ListBoxRow {
        // While chats are being chosen the row *is* a check box to assistive
        // technology, so Orca says "checked" or "not checked" itself. The
        // role is fixed at construction, hence the rebuild on entering and
        // leaving the mode.
        let row = if self.selection.borrow().is_active() {
            gtk::ListBoxRow::builder()
                .accessible_role(gtk::AccessibleRole::Checkbox)
                .build()
        } else {
            gtk::ListBoxRow::new()
        };
        row.set_widget_name(&chat.id.to_string());
        self.populate_row(&row, chat);
        row
    }

    fn populate_row(&self, row: &gtk::ListBoxRow, chat: &Chat) {
        let facts = self.facts_for(chat);
        let now = now_unix();
        let content = row_content(chat, &facts, now);
        let checked = {
            let selection = self.selection.borrow();
            selection.is_active().then(|| selection.contains(chat.id))
        };
        match checked {
            Some(checked) => {
                // Visual affordance only: the row carries the check box
                // semantics, so the button stays out of the focus chain and
                // the accessibility tree.
                let check = gtk::CheckButton::builder()
                    .active(checked)
                    .can_focus(false)
                    .can_target(false)
                    .valign(gtk::Align::Center)
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build();
                let hbox = gtk::Box::builder()
                    .orientation(gtk::Orientation::Horizontal)
                    .spacing(8)
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build();
                hbox.append(&check);
                content.set_hexpand(true);
                hbox.append(&content);
                row.set_child(Some(&hbox));
                row.update_state(&[gtk::accessible::State::Checked(if checked {
                    gtk::AccessibleTristate::True
                } else {
                    gtk::AccessibleTristate::False
                })]);
            }
            None => row.set_child(Some(&content)),
        }
        // The row is ONE accessible item; its name is the full narration.
        let label = tg_summary::chat_row_label(chat, &facts, now);
        row.update_property(&[gtk::accessible::Property::Label(&label)]);
    }

    /// Ticks or unticks one chat, entering the mode first if it is off.
    fn toggle_selection(&self, chat_id: ChatId) {
        if chat_id == 0 {
            return;
        }
        let was_active = self.selection.borrow().is_active();
        let now_selected = self.selection.borrow_mut().toggle(chat_id);
        if was_active {
            // Only one row changed: patch it in place so reading stays put.
            let index = self.order.borrow().iter().position(|id| *id == chat_id);
            if let Some(chat) = self.session.store.chat(chat_id) {
                if let Some(index) = index {
                    self.refresh_row_widget(index, &chat);
                }
            }
        } else {
            self.rebuild_keeping_focus();
        }
        let count = self.selection.borrow().len();
        self.announcer.announce(
            Class::Info,
            &if now_selected {
                t!("chat-list-selected", count = count)
            } else {
                t!("chat-list-deselected", count = count)
            },
        );
    }

    /// Leaves the mode, unticking everything. Says so only if it was on.
    fn leave_selection(&self) {
        if !self.selection.borrow_mut().clear() {
            return;
        }
        self.rebuild_keeping_focus();
        self.announcer
            .announce(Class::Info, &t!("chat-list-selection-cleared"));
    }

    /// Rebuilds every row — their role changed — with focus back on the chat
    /// it was on.
    fn rebuild_keeping_focus(&self) {
        let focused = self
            .list
            .focus_child()
            .and_downcast::<gtk::ListBoxRow>()
            .map(|row| row_chat_id(&row));
        let selected = self.list.selected_row().map(|row| row_chat_id(&row));
        self.rebuild_from_store();
        let row_of = |chat_id: ChatId| {
            let index = self.order.borrow().iter().position(|id| *id == chat_id)?;
            self.list.row_at_index(index as i32)
        };
        if let Some(row) = selected.and_then(row_of) {
            self.list.select_row(Some(&row));
        }
        if let Some(row) = focused.and_then(row_of) {
            row.grab_focus();
        }
    }

    /// The chosen chats as the selection menu reads them, in list order.
    fn selected_chats(&self) -> Vec<SelectedChat> {
        let list = self.current_list.get();
        let my_id = self.session.store.my_id();
        let ids = self.selection.borrow().ids();
        let mut chats: Vec<(usize, SelectedChat)> = ids
            .into_iter()
            .filter_map(|id| {
                let chat = self.session.store.chat(id)?;
                let position = self
                    .session
                    .store
                    .with_chat_list(list, |index| index.position_of(id))
                    .unwrap_or(usize::MAX);
                Some((
                    position,
                    SelectedChat {
                        id,
                        kind: chat.kind,
                        is_pinned: chat
                            .position_in(list)
                            .is_some_and(|position| position.is_pinned),
                        is_muted: chat.is_muted,
                        is_unread: chat_is_unread(&chat),
                        can_be_deleted: chat.can_be_deleted(),
                        is_saved_messages: chat.is_saved_messages(my_id),
                        can_be_archived: chat.can_be_archived(my_id),
                    },
                ))
            })
            .collect();
        chats.sort_by_key(|(position, _)| *position);
        chats.into_iter().map(|(_, chat)| chat).collect()
    }

    fn facts_for(&self, chat: &Chat) -> ChatRowFacts {
        let my_id = self.session.store.my_id();
        let mut facts = peer_facts(&self.session, chat);
        if let Some(last) = &chat.last_message {
            facts.last_is_own =
                last.is_outgoing || (last.sender_user_id == Some(my_id) && my_id != 0);
            if !facts.last_is_own
                && matches!(
                    chat.kind,
                    ChatKind::BasicGroup | ChatKind::Supergroup { is_channel: false }
                )
            {
                facts.last_sender_name = self.session.store.sender_name(last);
            }
        }
        facts
    }
}

/// The facts about a chat's other side that its narration needs and the chat
/// itself does not carry: who the person is, and how far a secret chat's key
/// exchange has got. Every surface that names a chat row builds these, and
/// they must agree — the same chat may be on screen in two of them at once.
pub(crate) fn peer_facts(session: &Session, chat: &Chat) -> ChatRowFacts {
    let my_id = session.store.my_id();
    let mut facts = ChatRowFacts::default();
    if let Some(user_id) = chat.kind.peer_user_id() {
        facts.is_saved_messages = user_id == my_id && user_id != 0;
        session.store.with_user(user_id, |user| {
            facts.is_bot = user.kind == UserKind::Bot;
            facts.is_online = user.is_online && user_id != my_id;
            // TDLib leaves `chat.title` empty for deleted accounts; the user
            // record still carries whatever name is known.
            facts.fallback_title = user.full_name();
        });
    }
    // A secret chat row says where its key exchange has got to instead of a
    // message preview, so the row needs the secret chat itself.
    facts.secret_chat = chat
        .kind
        .secret_chat_id()
        .and_then(|id| session.store.secret_chat(id));
    facts
}

/// What a chat row shows: the avatar, then the title and time over the
/// preview and its badges.
///
/// Every widget in it is decoration. The row carries the whole narration as
/// its name — and the narration says each thing shown here: who, online,
/// muted, the counts, the preview, the time — so every label and picture is
/// Presentation, otherwise Orca reads the (untrimmed) child labels a second
/// time after the row narration. Nothing in it can take focus.
pub(crate) fn row_content(chat: &Chat, facts: &ChatRowFacts, now: i64) -> gtk::Box {
    let title_text = tg_summary::chat_display_title(chat, facts);

    let avatar = style::avatar(&title_text, 46, tg_core::appearance::chat_color(chat));
    if facts.is_saved_messages {
        style::set_saved_avatar(&avatar);
    }
    let picture = gtk::Overlay::builder()
        .child(&avatar)
        .valign(gtk::Align::Center)
        .build();
    if facts.is_online {
        let dot = gtk::Box::builder()
            .halign(gtk::Align::End)
            .valign(gtk::Align::End)
            .css_classes(["online-dot"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        picture.add_overlay(&dot);
    }

    let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    if matches!(chat.kind, ChatKind::Secret { .. }) {
        if let Some(lock) =
            style::decorative_icon(&["changes-prevent-symbolic", "channel-secure-symbolic"], 14)
        {
            lock.add_css_class("chat-state-icon");
            top.append(&lock);
        }
    }
    let title = style::visual_label(&title_text, &["chat-title"]);
    title.set_halign(gtk::Align::Start);
    title.set_ellipsize(gtk::pango::EllipsizeMode::End);
    top.append(&title);
    if chat.is_muted {
        if let Some(muted) = style::decorative_icon(&["audio-volume-muted-symbolic"], 14) {
            muted.add_css_class("chat-state-icon");
            top.append(&muted);
        }
    }
    let spacer = gtk::Box::builder().hexpand(true).build();
    top.append(&spacer);
    let time_text = chat
        .last_message
        .as_ref()
        .map(|last| tg_summary::chat_row_time(last.date, now))
        .unwrap_or_default();
    if !time_text.is_empty() {
        top.append(&style::visual_label(&time_text, &["chat-time"]));
    }

    // Visual preview, by the narration's rule: draft over last message,
    // and never a secret chat's content. Capped, not merely ellipsized —
    // a long channel post would otherwise live in the widget in full.
    let bottom = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let (prefix, preview_text) = tg_summary::chat_row_preview_parts(chat, facts);
    if let Some(prefix) = prefix {
        let mut classes = vec!["preview-prefix"];
        if prefix == tg_summary::PreviewPrefix::Draft {
            classes.push("draft");
        }
        bottom.append(&style::visual_label(&prefix.label(), &classes));
    }
    let preview = style::visual_label(&one_line(&preview_text), &["chat-preview"]);
    preview.set_halign(gtk::Align::Start);
    preview.set_hexpand(true);
    preview.set_xalign(0.0);
    preview.set_ellipsize(gtk::pango::EllipsizeMode::End);
    bottom.append(&preview);
    let badge = |text: &str, classes: &[&str]| {
        let mut all = vec!["badge"];
        all.extend_from_slice(classes);
        let label = style::visual_label(text, &all);
        label.set_valign(gtk::Align::Center);
        label.set_justify(gtk::Justification::Center);
        label
    };
    if chat.unread_mention_count > 0 {
        bottom.append(&badge("@", &[]));
    }
    if chat.unread_reaction_count > 0 {
        bottom.append(&badge("♥", &["reaction"]));
    }
    let muted: &[&str] = if chat.is_muted { &["muted"] } else { &[] };
    if chat.unread_count > 0 {
        bottom.append(&badge(&chat.unread_count.to_string(), muted));
    } else if chat.is_marked_as_unread {
        let mut classes = vec!["dot"];
        classes.extend_from_slice(muted);
        bottom.append(&badge("", &classes));
    }

    let text_box = gtk::Box::new(gtk::Orientation::Vertical, 3);
    text_box.set_hexpand(true);
    text_box.set_valign(gtk::Align::Center);
    text_box.append(&top);
    text_box.append(&bottom);

    // Presentation on the container too, which drops its whole subtree:
    // every widget in it is decoration, so the row's narration is the only
    // node a screen reader finds — not a nest of unnamed panels under it.
    let content = gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(12)
        .css_classes(["chat-row"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    content.append(&picture);
    content.append(&text_box);
    content
}

/// Collapses a message preview to a single short line for display.
fn one_line(text: &str) -> String {
    const MAX_CHARS: usize = 120;
    let flat: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(MAX_CHARS)
        .collect();
    flat.trim().to_owned()
}

/// One step that turns the drawn rows into the window the store describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WindowOp {
    /// Put chat `id` at `to`, taking its row out of `from` first if it is
    /// already drawn (a new row either way: rows are re-made, never moved).
    Place {
        id: ChatId,
        from: Option<usize>,
        to: usize,
    },
    /// Drop every row from this length on.
    Truncate(usize),
}

/// The steps from `current` to `desired`, position by position: each place
/// either already holds its chat or gets it, from further down or new. Rows
/// already right cost nothing, so a burst that settled on the first event
/// does no widget work on the rest.
fn window_ops(current: &[ChatId], desired: &[ChatId]) -> Vec<WindowOp> {
    let mut order = current.to_vec();
    let mut ops = Vec::new();
    for (to, &id) in desired.iter().enumerate() {
        if order.get(to) == Some(&id) {
            continue;
        }
        let from = order.iter().position(|&drawn| drawn == id);
        if let Some(from) = from {
            order.remove(from);
        }
        order.insert(to, id);
        ops.push(WindowOp::Place { id, from, to });
    }
    if order.len() > desired.len() {
        ops.push(WindowOp::Truncate(desired.len()));
    }
    ops
}

#[cfg(test)]
mod window_tests {
    use super::*;

    fn apply(current: &[ChatId], ops: &[WindowOp]) -> Vec<ChatId> {
        let mut order = current.to_vec();
        for op in ops {
            match *op {
                WindowOp::Place { id, from, to } => {
                    if let Some(from) = from {
                        assert_eq!(order.remove(from), id);
                    }
                    order.insert(to, id);
                }
                WindowOp::Truncate(len) => order.truncate(len),
            }
        }
        order
    }

    /// The review's case: rows that are not yet the store's prefix, moved
    /// one event at a time against a final store, ended `[F, A, C]` where
    /// the store says `[F, C, A]`. Settling against the whole prefix ends
    /// where the store does, whatever the rows held.
    #[test]
    fn the_window_ends_as_the_store_says_from_any_rows() {
        let (a, b, c, d, e, f, g) = (1, 2, 3, 4, 5, 6, 7);
        let desired = [f, c, a, d, e, g, b];
        for current in [
            vec![a, b, c],
            vec![f, a, c],
            vec![],
            vec![b, g, e, d, a, c, f],
            vec![9, a, 8, c],
        ] {
            let ops = window_ops(&current, &desired);
            assert_eq!(apply(&current, &ops), desired, "{current:?}");
        }
    }

    #[test]
    fn a_window_already_right_costs_nothing() {
        assert!(window_ops(&[1, 2, 3], &[1, 2, 3]).is_empty());
        assert_eq!(
            window_ops(&[1, 2, 3, 4], &[1, 2]),
            vec![WindowOp::Truncate(2)]
        );
    }
}
