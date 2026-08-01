//! Open-chat controller: history window rendering, pagination, read
//! tracking, composer with reply/edit headers, drafts, deletion, resend, and
//! the keyboard map (`subsystem-message-history.md`,
//! `interaction-invariants.md`, `subsystem-message-operations.md`).
//!
//! One controller instance is reused across chats; per-chat state resets on
//! open. Rows are reconciled by key so focus and Orca reading position
//! survive incremental updates.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use glib::clone;
use tg_core::actions::{
    message_menu, selection_menu, MenuEntry, MessageAction, MessageContext, SelectionAction,
    SelectionContext,
};
use tg_core::composer::{Composer, ComposerHeader};
use tg_core::events::{EventFilter, HistoryChange, SemanticEvent};
use tg_core::history::Row;
use tg_core::interaction::{EscapeAction, EscapeContext};
use tg_core::loader::{HistoryLoader, HistoryRequest, PAGE_SIZE};
use tg_core::selection::Selection;
use tg_core::types::{Chat, ChatId, Draft, Message, MessageId, MessageProperties, SendingState};
use tg_core::Session;
use tg_summary::MessageRowFacts;

use crate::announcer::{Announcer, Class};
use crate::menu::{Anchor, MenuItem, MenuLine};
use crate::sounds::{Effect, Sounds};
use crate::{forward, media, menu};

/// Edge threshold for triggering older/newer loads (Unigram's base 800 px).
const LOAD_THRESHOLD_PX: f64 = 800.0;
/// Read-marking debounce (Unigram `Constants.AnimatedThrottle`).
const READ_DEBOUNCE_MS: u64 = 200;
/// Draft save debounce.
const DRAFT_DEBOUNCE_MS: u64 = 1000;

pub struct ChatView {
    pub root: gtk::Widget,
    inner: Rc<Inner>,
}

struct Inner {
    session: Arc<Session>,
    announcer: Announcer,
    sounds: Sounds,
    window: gtk::Window,

    title_label: gtk::Label,
    list: gtk::ListBox,
    scroller: gtk::ScrolledWindow,
    header_revealer: gtk::Revealer,
    header_label: gtk::Label,
    composer_view: gtk::TextView,

    chat_id: Cell<ChatId>,
    loader: RefCell<HistoryLoader>,
    composer: RefCell<Composer>,
    /// Rendered row keys, parallel to the ListBox children.
    keys: RefCell<Vec<String>>,
    events_task: RefCell<Option<glib::JoinHandle<()>>>,
    read_timer: RefCell<Option<glib::SourceId>>,
    draft_timer: RefCell<Option<glib::SourceId>>,
    /// Jump-back stack (`RepliesStack`).
    replies_stack: RefCell<Vec<MessageId>>,
    /// Invoked when the user closes the conversation (Escape at the
    /// composer with nothing left to unwind).
    on_close: RefCell<Option<Rc<dyn Fn()>>>,
    /// Unseen count while reading history (newest slice not loaded).
    unseen_below: Cell<u32>,
    /// A modal dialog or context menu is up and owns Escape.
    dialog_open: Cell<bool>,
    /// Suppress draft mirroring while the app itself writes the buffer.
    programmatic_edit: Cell<bool>,
    /// Multi-select state (`interaction-invariants.md §9`).
    selection: RefCell<Selection>,
    /// Enter sends (the default) or inserts a newline.
    send_by_enter: Cell<bool>,
    /// Report visible messages as read while scrolling.
    mark_read_on_scroll: Cell<bool>,
}

pub fn build(
    session: &Arc<Session>,
    announcer: &Announcer,
    window: &gtk::Window,
    prefs: &crate::prefs::Prefs,
) -> ChatView {
    // Heading role: Orca can jump between headings and reads the open
    // conversation's name without the user hunting for it.
    let title_label = gtk::Label::builder()
        .label("No conversation open")
        .css_classes(["title-4"])
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .margin_top(6)
        .margin_bottom(6)
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .build();
    const HISTORY_KEYS: &str = "Up and Down move between messages. r replies, e edits, f forwards, Space selects, Delete deletes, Ctrl+C copies, Ctrl+S saves media, F5 retries a failed send, Enter opens media or the quoted message, Ctrl+End jumps to the newest. The Menu key or Shift+F10 opens all actions for the focused message.";
    list.update_property(&[
        gtk::accessible::Property::Label("Message history"),
        gtk::accessible::Property::Description(HISTORY_KEYS),
    ]);

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .vexpand(true)
        .build();

    let header_label = gtk::Label::builder()
        .label("")
        .halign(gtk::Align::Start)
        .ellipsize(gtk::pango::EllipsizeMode::End)
        .css_classes(["dim-label"])
        .build();
    header_label.set_accessible_role(gtk::AccessibleRole::Status);
    let header_revealer = gtk::Revealer::builder()
        .child(&header_label)
        .reveal_child(false)
        .build();

    let composer_view = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .accepts_tab(false)
        .top_margin(8)
        .bottom_margin(8)
        .left_margin(8)
        .right_margin(8)
        .build();
    // GTK documents HelpText as the home for non-standard keyboard
    // interactions, but gtk4-rs 0.11 does not bind that property yet, so the
    // key map goes in Description — which is what Orca reads today anyway.
    const COMPOSER_KEYS: &str =
        "Enter sends, Shift+Enter inserts a line break, Page Up and Page Down reach the messages, Escape closes the conversation";
    composer_view.update_property(&[
        gtk::accessible::Property::Label("Message"),
        gtk::accessible::Property::Description(COMPOSER_KEYS),
        gtk::accessible::Property::MultiLine(true),
    ]);
    let composer_frame = gtk::Frame::builder().child(&composer_view).build();

    // NOTE: containers must keep their default role — the Presentation role
    // removes their entire subtree from the accessibility tree, not just the
    // node itself. It is used below only on decorative leaf labels.
    let root = gtk::Box::new(gtk::Orientation::Vertical, 4);
    root.append(&title_label);
    root.append(&scroller);
    root.append(&header_revealer);
    root.append(&composer_frame);

    let inner = Rc::new(Inner {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        sounds: Sounds::new(prefs),
        window: window.clone(),
        title_label,
        list: list.clone(),
        scroller: scroller.clone(),
        header_revealer,
        header_label,
        composer_view: composer_view.clone(),
        chat_id: Cell::new(0),
        loader: RefCell::new(HistoryLoader::new()),
        composer: RefCell::new(Composer::new()),
        keys: RefCell::new(Vec::new()),
        events_task: RefCell::new(None),
        read_timer: RefCell::new(None),
        draft_timer: RefCell::new(None),
        replies_stack: RefCell::new(Vec::new()),
        on_close: RefCell::new(None),
        dialog_open: Cell::new(false),
        unseen_below: Cell::new(0),
        programmatic_edit: Cell::new(false),
        selection: RefCell::new(Selection::default()),
        send_by_enter: Cell::new(true),
        mark_read_on_scroll: Cell::new(true),
    });

    {
        let inner = Rc::clone(&inner);
        prefs.connect_changed(move |settings| {
            inner.send_by_enter.set(settings.send_by_enter);
            inner.mark_read_on_scroll.set(settings.mark_read_on_scroll);
            // The composer's description doubles as its instructions, so it
            // has to follow the preference too.
            inner
                .composer_view
                .update_property(&[gtk::accessible::Property::Description(
                    if settings.send_by_enter {
                        "Enter sends, Shift+Enter inserts a line break, Escape closes the conversation"
                    } else {
                        "Ctrl+Enter sends, Enter inserts a line break, Escape closes the conversation"
                    },
                )]);

        });
    }

    wire_scrolling(&inner);
    wire_composer(&inner);
    wire_history_keys(&inner);
    wire_context_menu(&inner);
    wire_focus_rescan(&inner);

    ChatView {
        root: root.upcast(),
        inner,
    }
}

impl ChatView {
    pub fn open(&self, chat_id: ChatId) {
        open_chat(&self.inner, chat_id);
    }

    /// The message list, for the shell's focus order.
    pub fn history_widget(&self) -> gtk::Widget {
        self.inner.list.clone().upcast()
    }

    /// The message entry, for the shell's focus order.
    pub fn composer_widget(&self) -> gtk::Widget {
        self.inner.composer_view.clone().upcast()
    }

    pub fn is_open(&self) -> bool {
        self.inner.chat_id.get() != 0
    }

    /// The conversation's share of the Escape ladder's input. The shell adds
    /// the search fields and resolves the action, because Escape spans
    /// surfaces this controller cannot see.
    pub fn escape_context(&self) -> EscapeContext {
        escape_context(&self.inner)
    }

    /// Carries out an Escape action that belongs to the conversation.
    pub fn perform_escape(&self, action: EscapeAction) {
        perform_escape(&self.inner, action);
    }

    /// Registers the "conversation closed" handler (the shell moves focus
    /// back to the chat list).
    pub fn connect_close(&self, handler: impl Fn() + 'static) {
        *self.inner.on_close.borrow_mut() = Some(Rc::new(handler));
    }

    /// Flushes pending state (draft) — call on window close.
    pub fn flush(&self) {
        flush_draft(&self.inner);
    }
}

// ---------------------------------------------------------------------------
// Opening a chat
// ---------------------------------------------------------------------------

/// Closes the conversation: flush the draft, release the TDLib chat, drop
/// the subscription, clear the view, and hand focus back to the shell.
fn close_view(inner: &Rc<Inner>) {
    let chat_id = inner.chat_id.get();
    if chat_id == 0 {
        return;
    }
    flush_draft(inner);
    inner.session.close_chat(chat_id);
    if let Some(task) = inner.events_task.borrow_mut().take() {
        task.abort();
    }
    if let Some(timer) = inner.read_timer.borrow_mut().take() {
        timer.remove();
    }
    if let Some(timer) = inner.draft_timer.borrow_mut().take() {
        timer.remove();
    }

    inner.chat_id.set(0);
    *inner.loader.borrow_mut() = HistoryLoader::new();
    *inner.composer.borrow_mut() = Composer::new();
    inner.keys.borrow_mut().clear();
    inner.replies_stack.borrow_mut().clear();
    inner.selection.borrow_mut().clear();
    inner.unseen_below.set(0);
    while let Some(child) = inner.list.first_child() {
        inner.list.remove(&child);
    }
    sync_header_ui(inner);
    sync_composer_text(inner);
    inner.title_label.set_label("No conversation open");
    inner
        .list
        .update_property(&[gtk::accessible::Property::Label("Message history")]);

    // Clone out of the RefCell before calling: the handler moves focus and
    // may re-enter this controller.
    let handler = inner.on_close.borrow().clone();
    if let Some(handler) = handler {
        handler();
    }
    inner
        .announcer
        .announce(Class::Chatter, "Conversation closed");
}

/// Chat name for the header, with the same empty-title fallbacks the chat
/// list uses (TDLib leaves `title` blank for deleted accounts).
fn display_title(inner: &Rc<Inner>, chat: &Chat) -> String {
    let my_id = inner.session.store.my_id();
    let mut facts = tg_summary::ChatRowFacts::default();
    if let tg_core::types::ChatKind::Private { user_id }
    | tg_core::types::ChatKind::Secret { user_id } = chat.kind
    {
        facts.is_saved_messages = user_id == my_id && user_id != 0;
        if let Some(user) = inner.session.store.user(user_id) {
            facts.fallback_title = user.full_name();
        }
    }
    tg_summary::chat_display_title(chat, &facts)
}

fn open_chat(inner: &Rc<Inner>, chat_id: ChatId) {
    let previous = inner.chat_id.get();
    if previous == chat_id {
        inner.composer_view.grab_focus();
        return;
    }
    if previous != 0 {
        flush_draft(inner);
        inner.session.close_chat(previous);
    }
    if let Some(task) = inner.events_task.borrow_mut().take() {
        task.abort();
    }

    inner.chat_id.set(chat_id);
    *inner.loader.borrow_mut() = HistoryLoader::new();
    *inner.composer.borrow_mut() = Composer::new();
    inner.keys.borrow_mut().clear();
    inner.replies_stack.borrow_mut().clear();
    inner.selection.borrow_mut().clear();
    inner.unseen_below.set(0);
    while let Some(child) = inner.list.first_child() {
        inner.list.remove(&child);
    }

    let Some(chat) = inner.session.store.chat(chat_id) else {
        return;
    };
    let title = display_title(inner, &chat);
    inner.title_label.set_label(&title);
    // Naming the list itself tells Orca which conversation it just entered.
    inner
        .list
        .update_property(&[gtk::accessible::Property::Label(&format!(
            "Message history, {title}"
        ))]);
    inner.session.open_chat(chat_id);

    // Draft restore before focus, so the announcement follows focus text.
    apply_draft_to_ui(inner, chat.draft.as_ref(), false);

    // Event subscription BEFORE the initial load (subscribe-then-snapshot).
    let mut events = inner.session.subscribe(EventFilter::Chat(chat_id));
    let task = glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            initial_load(&inner, &chat).await;
            while let Some(event) = events.recv().await {
                handle_event(&inner, event).await;
            }
        }
    ));
    *inner.events_task.borrow_mut() = Some(task);
}

async fn initial_load(inner: &Rc<Inner>, chat: &Chat) {
    let chat_id = chat.id;
    let mut request = inner.loader.borrow_mut().begin_initial(
        chat.last_read_inbox_message_id,
        chat.last_message.as_ref().map(|m| m.id),
    );
    while let Some(req) = request.take() {
        let result = inner.session.fetch_history(chat_id, &req).await;
        if inner.chat_id.get() != chat_id {
            return; // user switched away mid-load
        }
        match result {
            Ok(messages) => {
                request = inner.loader.borrow_mut().apply_initial(messages);
            }
            Err(e) => {
                tracing::warn!(error = %e, "initial history load failed");
                inner.loader.borrow_mut().abort();
                break;
            }
        }
    }
    reconcile(inner, None);

    // Focus: first unread message if any, else the newest row; screen
    // reader announces the focused row (jump-focus rule).
    let focus_index = {
        let loader = inner.loader.borrow();
        loader
            .window
            .first_unread_index()
            .or_else(|| (!loader.window.rows().is_empty()).then(|| loader.window.rows().len() - 1))
    };
    if let Some(index) = focus_index {
        if let Some(row) = inner.list.row_at_index(index as i32) {
            row.grab_focus();
            scroll_to_row(inner, index);
        }
    } else {
        inner.composer_view.grab_focus();
    }
    schedule_read_scan(inner);
}

// ---------------------------------------------------------------------------
// Event handling
// ---------------------------------------------------------------------------

async fn handle_event(inner: &Rc<Inner>, event: SemanticEvent) {
    let chat_id = inner.chat_id.get();
    match event {
        SemanticEvent::HistoryChanged {
            chat_id: ev_chat,
            change,
        } if ev_chat == chat_id => match change {
            HistoryChange::NewMessage(id) => on_new_message(inner, id),
            HistoryChange::SendSucceeded { old_id, new_id } => {
                inner.selection.borrow_mut().rename(old_id, new_id);
                if let Some(message) = inner.session.cached_message(chat_id, new_id) {
                    let replaced = inner
                        .loader
                        .borrow_mut()
                        .window
                        .replace_message(old_id, message);
                    if replaced {
                        reconcile(inner, None);
                    }
                }
                // Cue only; the row already reads "sent … Not seen".
                if inner.window.is_active() {
                    inner.sounds.play(Effect::Sent);
                }
            }
            HistoryChange::SendFailed {
                old_id,
                new_id,
                error,
                ..
            } => {
                if let Some(message) = inner.session.cached_message(chat_id, new_id) {
                    inner
                        .loader
                        .borrow_mut()
                        .window
                        .replace_message(old_id, message);
                    reconcile(inner, None);
                }
                let text = if error.is_empty() {
                    "Message not sent".to_owned()
                } else {
                    format!("Message not sent: {error}")
                };
                inner.announcer.announce(Class::Urgent, &text);
            }
            HistoryChange::Deleted(ids) => on_deleted(inner, &ids),
            HistoryChange::Edited(id) => on_edited(inner, id).await,
            HistoryChange::ReadStateChanged => refresh_outgoing_rows(inner),
        },
        SemanticEvent::ChatUpdated { chat_id: ev_chat } if ev_chat == chat_id => {
            if let Some(chat) = inner.session.store.chat(chat_id) {
                inner.title_label.set_label(&display_title(inner, &chat));
                // Second-device draft: apply only when composer not dirty.
                apply_draft_to_ui(inner, chat.draft.as_ref(), true);
            }
        }
        _ => {}
    }
}

fn on_new_message(inner: &Rc<Inner>, id: MessageId) {
    let chat_id = inner.chat_id.get();
    let Some(message) = inner.session.cached_message(chat_id, id) else {
        return;
    };
    let is_own = message.is_outgoing;
    let newest_loaded = inner.loader.borrow().window.newest_loaded;

    // Incoming cue for the chat on screen, skipped for muted chats and while
    // the window is in the background (Unigram's PlaySound conditions).
    if !is_own && inner.window.is_active() {
        let muted = inner
            .session
            .store
            .chat(chat_id)
            .map(|c| c.is_muted)
            .unwrap_or(false);
        if !muted {
            inner.sounds.play(Effect::Received);
        }
    }

    if !newest_loaded {
        if is_own {
            // Own pending message while scrolled up → jump to present
            // (`interaction-invariants.md §7`).
            jump_to_present(inner, id);
        } else {
            let n = inner.unseen_below.get() + 1;
            inner.unseen_below.set(n);
            let text = if n == 1 {
                "1 new message below".to_owned()
            } else {
                format!("{n} new messages below")
            };
            inner.announcer.announce(Class::NewBelow, &text);
        }
        return;
    }

    let at_bottom = is_at_bottom(inner);
    let sender = inner.session.store.sender_name(&message);
    let summary = tg_summary::content_summary(&message.content);
    let pushed = inner.loader.borrow_mut().window.push_live(message);
    if pushed {
        reconcile(inner, None);
        if is_own || at_bottom {
            scroll_to_bottom(inner);
        }
        if !is_own {
            let text = if sender.is_empty() {
                summary
            } else {
                format!("{sender}: {summary}")
            };
            inner.announcer.announce(Class::Incoming, &text);
        }
        schedule_read_scan(inner);
    }
}

fn on_deleted(inner: &Rc<Inner>, ids: &[MessageId]) {
    // The selection must never outlive the messages it names
    // (`interaction-invariants.md §9`).
    inner.selection.borrow_mut().retain_existing(ids);

    // Focus restoration rule (`interaction-invariants.md §8`): move focus to
    // the adjacent row and announce; never let focus fall to the window.
    let focused_key = current_focus_key(inner);
    let focused_deleted = focused_key
        .as_deref()
        .and_then(parse_message_key)
        .map(|id| ids.contains(&id))
        .unwrap_or(false);
    let focus_index = focused_key
        .as_ref()
        .and_then(|k| inner.keys.borrow().iter().position(|key| key == k));

    // Deleting the reply target flips the composer header off.
    {
        let mut composer = inner.composer.borrow_mut();
        let header_target = match &composer.header {
            ComposerHeader::Reply { message_id, .. } => Some(*message_id),
            ComposerHeader::Edit { message_id, .. } => Some(*message_id),
            ComposerHeader::None => None,
        };
        if header_target.map(|t| ids.contains(&t)).unwrap_or(false) {
            composer.cancel_header();
            drop(composer);
            sync_header_ui(inner);
        }
    }

    let removed = inner.loader.borrow_mut().window.remove_messages(ids);
    if removed.is_empty() {
        return;
    }
    reconcile(inner, None);
    if focused_deleted {
        let keys = inner.keys.borrow();
        let target = focus_index.unwrap_or(0).min(keys.len().saturating_sub(1));
        drop(keys);
        if let Some(row) = inner.list.row_at_index(target as i32) {
            row.grab_focus();
        } else {
            inner.composer_view.grab_focus();
        }
        inner.announcer.announce(Class::Urgent, "Message deleted");
    }
}

async fn on_edited(inner: &Rc<Inner>, id: MessageId) {
    let chat_id = inner.chat_id.get();
    if !inner.loader.borrow().window.contains(id) {
        return;
    }
    let message = match inner.session.cached_message(chat_id, id) {
        Some(m) => Some(m),
        None => inner.session.get_message(chat_id, id).await.ok(),
    };
    if inner.chat_id.get() != chat_id {
        return;
    }
    if let Some(message) = message {
        if inner.loader.borrow_mut().window.update_message(message) {
            reconcile(inner, None);
        }
    }
}

// ---------------------------------------------------------------------------
// Row rendering & reconciliation
// ---------------------------------------------------------------------------

fn row_key(row: &Row) -> String {
    match row {
        Row::Message(e) => format!("m:{}", e.message.id),
        Row::DateSeparator(day) => format!("d:{day}"),
        Row::UnreadDivider => "u".to_owned(),
    }
}

fn parse_message_key(key: &str) -> Option<MessageId> {
    key.strip_prefix("m:").and_then(|s| s.parse().ok())
}

/// Key-based reconciliation of the ListBox against the history window.
/// Focus and scroll position survive; when `anchor_prepend` is set the
/// scroll offset is corrected after allocation so the anchor row stays put
/// (GTK has no KeepLastItemInView — `interaction-invariants.md §4`).
fn reconcile(inner: &Rc<Inner>, anchor_prepend: Option<()>) {
    let loader = inner.loader.borrow();
    let desired: Vec<(String, &Row)> = loader
        .window
        .rows()
        .iter()
        .map(|r| (row_key(r), r))
        .collect();

    let vadj = inner.scroller.vadjustment();
    let old_value = vadj.value();
    let old_upper = vadj.upper();

    let mut keys = inner.keys.borrow_mut();
    // Pass 1: remove rows that disappeared.
    let desired_set: std::collections::HashSet<&str> =
        desired.iter().map(|(k, _)| k.as_str()).collect();
    let mut i = 0;
    while i < keys.len() {
        if !desired_set.contains(keys[i].as_str()) {
            if let Some(row) = inner.list.row_at_index(i as i32) {
                inner.list.remove(&row);
            }
            keys.remove(i);
        } else {
            i += 1;
        }
    }
    // Pass 2: walk desired order; insert or update.
    for (index, (key, row)) in desired.iter().enumerate() {
        let present = keys.get(index).map(|k| k == key).unwrap_or(false);
        if present {
            if let Some(widget_row) = inner.list.row_at_index(index as i32) {
                populate_row(inner, &widget_row, row);
            }
        } else {
            let widget_row = build_row(inner, row);
            inner.list.insert(&widget_row, index as i32);
            keys.insert(index, key.clone());
        }
    }
    // Pass 3: drop any trailing extras (duplicate keys shifted down).
    while keys.len() > desired.len() {
        let index = keys.len() - 1;
        if let Some(row) = inner.list.row_at_index(index as i32) {
            inner.list.remove(&row);
        }
        keys.pop();
    }
    drop(keys);
    drop(loader);

    if anchor_prepend.is_some() {
        // Restore the anchor after GTK re-allocates, in the same frame
        // batch, so AT does not observe an intermediate position.
        let scroller = inner.scroller.clone();
        glib::idle_add_local_once(move || {
            let vadj = scroller.vadjustment();
            let delta = vadj.upper() - old_upper;
            if delta > 0.0 {
                vadj.set_value(old_value + delta);
            }
        });
    }
}

fn build_row(inner: &Rc<Inner>, row: &Row) -> gtk::ListBoxRow {
    // In selection mode a message row *is* a check box as far as assistive
    // technology is concerned, so Orca announces "checked"/"not checked"
    // without the label having to spell it out. The accessible role is fixed
    // at construction, which is why entering or leaving selection mode
    // rebuilds the rows instead of patching them.
    let selecting = inner.selection.borrow().is_active() && matches!(row, Row::Message(_));
    let widget_row = if selecting {
        gtk::ListBoxRow::builder()
            .accessible_role(gtk::AccessibleRole::Checkbox)
            .build()
    } else {
        gtk::ListBoxRow::new()
    };
    widget_row.set_widget_name(&row_key(row));
    populate_row(inner, &widget_row, row);
    widget_row
}

/// Rebuilds every row from scratch, preserving the focused row. Used when a
/// construction-time property (the accessible role) has to change.
fn rebuild_rows(inner: &Rc<Inner>) {
    let focused = current_focus_key(inner);
    while let Some(child) = inner.list.first_child() {
        inner.list.remove(&child);
    }
    inner.keys.borrow_mut().clear();
    reconcile(inner, None);
    if let Some(key) = focused {
        let index = inner.keys.borrow().iter().position(|k| *k == key);
        if let Some(row) = index.and_then(|i| inner.list.row_at_index(i as i32)) {
            row.grab_focus();
        }
    }
}

fn populate_row(inner: &Rc<Inner>, widget_row: &gtk::ListBoxRow, row: &Row) {
    let now = now_unix();
    match row {
        Row::DateSeparator(day) => {
            let text = tg_summary::date_separator_label(*day, now);
            let label = gtk::Label::builder()
                .label(&text)
                .css_classes(["dim-label", "caption-heading"])
                .margin_top(8)
                .margin_bottom(4)
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            widget_row.set_child(Some(&label));
            widget_row.set_activatable(false);
            widget_row.update_property(&[gtk::accessible::Property::Label(&text)]);
        }
        Row::UnreadDivider => {
            let label = gtk::Label::builder()
                .label("Unread messages")
                .css_classes(["dim-label"])
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            widget_row.set_child(Some(&label));
            widget_row.set_activatable(false);
            widget_row.update_property(&[gtk::accessible::Property::Label("Unread messages")]);
        }
        Row::Message(entry) => {
            let msg = &entry.message;
            let chat = inner.session.store.chat(inner.chat_id.get());
            let facts = message_facts(inner, msg, chat.as_ref(), entry.is_first);

            // The row is ONE accessible item (its label is the narration);
            // every label inside is presentation-only so Orca never reads the
            // visual text a second time.
            let vbox = gtk::Box::new(gtk::Orientation::Vertical, 2);
            vbox.set_margin_top(4);
            vbox.set_margin_bottom(4);
            vbox.set_margin_start(8);
            vbox.set_margin_end(8);

            if !facts.sender_name.is_empty() {
                let sender = gtk::Label::builder()
                    .label(&facts.sender_name)
                    .halign(gtk::Align::Start)
                    .css_classes(["caption-heading"])
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build();
                vbox.append(&sender);
            }
            if msg.reply_to.is_some() {
                let reply_line = if facts.reply_sender.is_empty() {
                    "↳ reply".to_owned()
                } else if facts.reply_preview.is_empty() {
                    format!("↳ {}", facts.reply_sender)
                } else {
                    format!("↳ {}: {}", facts.reply_sender, facts.reply_preview)
                };
                let reply = gtk::Label::builder()
                    .label(&reply_line)
                    .halign(gtk::Align::Start)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .css_classes(["dim-label", "caption"])
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build();
                vbox.append(&reply);
            }
            let body = gtk::Label::builder()
                .label(tg_summary::content_summary(&msg.content))
                .halign(gtk::Align::Start)
                .wrap(true)
                .wrap_mode(gtk::pango::WrapMode::WordChar)
                .xalign(0.0)
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            vbox.append(&body);

            let mut footer = tg_summary::relative_time(msg.date, now);
            if msg.edit_date > 0 {
                footer.push_str(" · edited");
            }
            match &msg.sending_state {
                SendingState::Pending => footer.push_str(" · sending…"),
                SendingState::Failed { .. } => footer.push_str(" · not sent — press F5 to retry"),
                SendingState::Sent if msg.is_outgoing && !msg.is_channel_post => {
                    footer.push_str(if facts.is_read_by_recipient {
                        " · seen"
                    } else {
                        " · not seen"
                    });
                }
                SendingState::Sent => {}
            }
            let footer_label = gtk::Label::builder()
                .label(&footer)
                .halign(if msg.is_outgoing {
                    gtk::Align::End
                } else {
                    gtk::Align::Start
                })
                .css_classes(["dim-label", "caption"])
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            vbox.append(&footer_label);

            let selection = inner.selection.borrow();
            if selection.is_active() {
                let checked = selection.contains(msg.id);
                // Visual affordance only — the row itself carries the check
                // box semantics, so the button must stay out of the focus
                // chain and out of the accessibility tree.
                let check = gtk::CheckButton::builder()
                    .active(checked)
                    .can_focus(false)
                    .can_target(false)
                    .valign(gtk::Align::Start)
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build();
                let hbox = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                hbox.append(&check);
                vbox.set_hexpand(true);
                hbox.append(&vbox);
                widget_row.set_child(Some(&hbox));
                widget_row.update_state(&[gtk::accessible::State::Checked(if checked {
                    gtk::AccessibleTristate::True
                } else {
                    gtk::AccessibleTristate::False
                })]);
            } else {
                widget_row.set_child(Some(&vbox));
            }
            drop(selection);
            widget_row.set_activatable(true);
            let narration = tg_summary::message_row_label(msg, &facts, now);
            widget_row.update_property(&[gtk::accessible::Property::Label(&narration)]);
        }
    }
}

fn message_facts(
    inner: &Rc<Inner>,
    msg: &Message,
    chat: Option<&Chat>,
    is_first: bool,
) -> MessageRowFacts {
    let mut facts = MessageRowFacts::default();
    // Sender spoken/shown only when informative: incoming in groups,
    // first message of a group block.
    let group_chat = chat
        .map(|c| {
            matches!(
                c.kind,
                tg_core::types::ChatKind::BasicGroup
                    | tg_core::types::ChatKind::Supergroup { is_channel: false }
            )
        })
        .unwrap_or(false);
    if !msg.is_outgoing && group_chat && is_first {
        facts.sender_name = inner.session.store.sender_name(msg);
    }
    if let Some(reply) = &msg.reply_to {
        let loader = inner.loader.borrow();
        if let Some(target) = loader.window.get_message(reply.message_id) {
            facts.reply_sender = inner.session.store.sender_name(target);
            facts.reply_preview = if reply.quote_text.is_empty() {
                tg_summary::content_summary(&target.content)
            } else {
                reply.quote_text.clone()
            };
        } else if !reply.quote_text.is_empty() {
            facts.reply_preview = reply.quote_text.clone();
        }
    }
    if let Some(chat) = chat {
        facts.is_read_by_recipient = msg.is_outgoing && msg.id <= chat.last_read_outbox_message_id;
    }
    facts
}

fn refresh_outgoing_rows(inner: &Rc<Inner>) {
    let loader = inner.loader.borrow();
    let rows: Vec<(usize, Row)> = loader
        .window
        .rows()
        .iter()
        .enumerate()
        .filter(|(_, r)| r.message().map(|m| m.is_outgoing).unwrap_or(false))
        .map(|(i, r)| (i, r.clone()))
        .collect();
    drop(loader);
    for (index, row) in rows {
        if let Some(widget_row) = inner.list.row_at_index(index as i32) {
            populate_row(inner, &widget_row, &row);
        }
    }
}

// ---------------------------------------------------------------------------
// Scrolling, pagination, read tracking
// ---------------------------------------------------------------------------

fn wire_scrolling(inner: &Rc<Inner>) {
    let vadj = inner.scroller.vadjustment();
    vadj.connect_value_changed(clone!(
        #[strong]
        inner,
        move |adj| {
            if inner.chat_id.get() == 0 {
                return;
            }
            if adj.value() < LOAD_THRESHOLD_PX {
                load_older(&inner);
            }
            if adj.value() + adj.page_size() > adj.upper() - LOAD_THRESHOLD_PX {
                load_newer(&inner);
            }
            schedule_read_scan(&inner);
        }
    ));
}

fn load_older(inner: &Rc<Inner>) {
    let request = inner.loader.borrow_mut().begin_older();
    if let Some(request) = request {
        run_load(inner, request, true);
    }
}

fn load_newer(inner: &Rc<Inner>) {
    let request = inner.loader.borrow_mut().begin_newer();
    if let Some(request) = request {
        run_load(inner, request, false);
    }
}

fn run_load(inner: &Rc<Inner>, request: HistoryRequest, older: bool) {
    let chat_id = inner.chat_id.get();
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let result = inner.session.fetch_history(chat_id, &request).await;
            if inner.chat_id.get() != chat_id {
                return;
            }
            match result {
                Ok(messages) => {
                    let delta = {
                        let mut loader = inner.loader.borrow_mut();
                        if older {
                            loader.apply_older(messages)
                        } else {
                            loader.apply_newer(messages)
                        }
                    };
                    if delta.structural {
                        reconcile(&inner, older.then_some(()));
                        schedule_read_scan(&inner);
                    }
                }
                Err(e) => {
                    tracing::warn!(error = %e, "history page load failed");
                    inner.loader.borrow_mut().abort();
                }
            }
        }
    ));
}

fn is_at_bottom(inner: &Rc<Inner>) -> bool {
    let vadj = inner.scroller.vadjustment();
    vadj.value() + vadj.page_size() >= vadj.upper() - 40.0
}

fn scroll_to_bottom(inner: &Rc<Inner>) {
    let scroller = inner.scroller.clone();
    glib::idle_add_local_once(move || {
        let vadj = scroller.vadjustment();
        vadj.set_value(vadj.upper() - vadj.page_size());
    });
    inner.unseen_below.set(0);
}

fn scroll_to_row(inner: &Rc<Inner>, index: usize) {
    let list = inner.list.clone();
    let scroller = inner.scroller.clone();
    glib::idle_add_local_once(move || {
        if let Some(row) = list.row_at_index(index as i32) {
            let y = row
                .compute_bounds(&list)
                .map(|b| f64::from(b.y()))
                .unwrap_or(0.0);
            let vadj = scroller.vadjustment();
            vadj.set_value(y.max(0.0).min(vadj.upper() - vadj.page_size()));
        }
    });
}

/// Debounced visible-message scan → `viewMessages`
/// (`interaction-invariants.md §1-2`): fully visible rows only, the bottom
/// partially visible row counts only when it is the final row; sent only
/// while the window is active; synthetic and unsent rows excluded.
fn schedule_read_scan(inner: &Rc<Inner>) {
    if let Some(timer) = inner.read_timer.borrow_mut().take() {
        timer.remove();
    }
    let inner_weak = Rc::downgrade(inner);
    let id = glib::timeout_add_local_once(Duration::from_millis(READ_DEBOUNCE_MS), move || {
        let Some(inner) = inner_weak.upgrade() else {
            return;
        };
        inner.read_timer.borrow_mut().take();
        run_read_scan(&inner);
    });
    *inner.read_timer.borrow_mut() = Some(id);
}

fn run_read_scan(inner: &Rc<Inner>) {
    if !inner.window.is_active() || inner.chat_id.get() == 0 || !inner.mark_read_on_scroll.get() {
        return;
    }
    let vadj = inner.scroller.vadjustment();
    let (top, bottom) = (vadj.value(), vadj.value() + vadj.page_size());
    let keys = inner.keys.borrow();
    let last_index = keys.len().saturating_sub(1);
    let mut ids = Vec::new();
    for (index, key) in keys.iter().enumerate() {
        let Some(message_id) = parse_message_key(key) else {
            continue;
        };
        let Some(row) = inner.list.row_at_index(index as i32) else {
            continue;
        };
        let Some(bounds) = row.compute_bounds(&inner.list) else {
            continue;
        };
        let (y, height) = (f64::from(bounds.y()), f64::from(bounds.height()));
        let fully_visible = y >= top - 1.0 && y + height <= bottom + 1.0;
        let partial_last = index == last_index && y < bottom && y + height > top;
        if fully_visible || partial_last {
            let sent = inner
                .loader
                .borrow()
                .window
                .get_message(message_id)
                .map(|m| m.sending_state == SendingState::Sent)
                .unwrap_or(false);
            if sent {
                ids.push(message_id);
            }
        }
    }
    drop(keys);
    inner.session.view_messages(inner.chat_id.get(), ids);
}

fn wire_focus_rescan(inner: &Rc<Inner>) {
    // Re-run the visibility scan when the window regains focus — the
    // documented Unigram gap, fixed (`interaction-invariants.md §2`).
    inner.window.connect_is_active_notify(clone!(
        #[strong]
        inner,
        move |window| {
            inner.session.set_online(window.is_active());
            if window.is_active() {
                schedule_read_scan(&inner);
            }
        }
    ));
}

// ---------------------------------------------------------------------------
// Composer
// ---------------------------------------------------------------------------

/// Escape is bound once, on the window, in the capture phase: a controller
/// attached to an individual widget only sees the key when focus happens to
/// sit on that widget or a descendant, which made the ladder depend on where
/// focus had drifted. The decision itself is `tg_core::interaction`.
fn escape_context(inner: &Rc<Inner>) -> EscapeContext {
    EscapeContext {
        chat_open: inner.chat_id.get() != 0,
        dialog_open: inner.dialog_open.get(),
        has_composer_header: inner.composer.borrow().header != ComposerHeader::None,
        focus_in_history: focus_is_in_history(inner),
        jump_origin: inner.replies_stack.borrow().last().copied(),
        selection_active: inner.selection.borrow().is_active(),
        // Filled in by the shell, which owns the search surface.
        focus_in_search: false,
        search_active: false,
    }
}

fn perform_escape(inner: &Rc<Inner>, action: EscapeAction) {
    match action {
        EscapeAction::Propagate | EscapeAction::ClearSearch => {}
        EscapeAction::ClearSelection => leave_selection(inner),
        EscapeAction::CancelHeader => {
            inner.composer.borrow_mut().cancel_header();
            sync_header_ui(inner);
            sync_composer_text(inner);
            inner.composer_view.grab_focus();
            inner.announcer.announce(Class::Chatter, "Cancelled");
        }
        EscapeAction::JumpBack(origin) => {
            inner.replies_stack.borrow_mut().pop();
            jump_to_message(inner, origin, None);
        }
        EscapeAction::FocusComposer => {
            inner.composer_view.grab_focus();
        }
        EscapeAction::CloseChat => close_view(inner),
    }
}

/// True when keyboard focus is the history list or one of its rows.
fn focus_is_in_history(inner: &Rc<Inner>) -> bool {
    let mut node = gtk::prelude::GtkWindowExt::focus(&inner.window);
    while let Some(widget) = node {
        if widget == inner.list.clone().upcast::<gtk::Widget>() {
            return true;
        }
        node = widget.parent();
    }
    false
}

fn wire_composer(inner: &Rc<Inner>) {
    let buffer = inner.composer_view.buffer();
    buffer.connect_changed(clone!(
        #[strong]
        inner,
        move |buffer| {
            if inner.programmatic_edit.get() || inner.chat_id.get() == 0 {
                return;
            }
            let text = buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .to_string();
            inner.composer.borrow_mut().set_text_from_user(text);
            schedule_draft_flush(&inner);
        }
    ));

    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(clone!(
        #[strong]
        inner,
        move |_, key, _, state| {
            use gtk::gdk::Key;
            let ctrl = state.contains(gtk::gdk::ModifierType::CONTROL_MASK);
            let shift = state.contains(gtk::gdk::ModifierType::SHIFT_MASK);
            match key {
                // Which of Enter and Ctrl+Enter sends is the user's choice;
                // Shift+Enter always inserts a line break.
                Key::Return | Key::KP_Enter if !shift && ctrl != inner.send_by_enter.get() => {
                    submit_composer(&inner);
                    glib::Propagation::Stop
                }
                Key::Up if composer_empty_at_start(&inner) => {
                    start_edit_last(&inner);
                    glib::Propagation::Stop
                }
                // Escape is handled once, at the window (see wire_escape).
                Key::Page_Up => {
                    focus_history_edge(&inner, true);
                    glib::Propagation::Stop
                }
                Key::Page_Down => {
                    focus_history_edge(&inner, false);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        }
    ));
    inner.composer_view.add_controller(keys);
}

fn composer_empty_at_start(inner: &Rc<Inner>) -> bool {
    let buffer = inner.composer_view.buffer();
    buffer.char_count() == 0 && inner.composer.borrow().header == ComposerHeader::None
}

fn submit_composer(inner: &Rc<Inner>) {
    let chat_id = inner.chat_id.get();
    if chat_id == 0 {
        return;
    }
    let buffer = inner.composer_view.buffer();
    let text = buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string();
    if text.trim().is_empty() {
        return;
    }
    let header = inner.composer.borrow().header.clone();
    match header {
        ComposerHeader::Edit {
            message_id,
            original,
        } => {
            if text == original.text {
                // No-op edit: just close the header (MESSAGE_NOT_MODIFIED
                // avoidance).
                inner.composer.borrow_mut().clear_after_send();
                sync_header_ui(inner);
                sync_composer_text(inner);
                return;
            }
            glib::spawn_future_local(clone!(
                #[strong]
                inner,
                async move {
                    match inner.session.edit_text(chat_id, message_id, &text).await {
                        Ok(()) => {
                            inner.composer.borrow_mut().clear_after_send();
                            sync_header_ui(&inner);
                            sync_composer_text(&inner);
                        }
                        Err(e) => {
                            inner
                                .announcer
                                .announce(Class::Urgent, &format!("Edit failed: {e}"));
                        }
                    }
                }
            ));
        }
        header => {
            let reply_to = match header {
                ComposerHeader::Reply { message_id, .. } => Some(message_id),
                _ => None,
            };
            // Clear immediately (no optimistic rows — TDLib's pending
            // message arrives via update within milliseconds).
            inner.composer.borrow_mut().clear_after_send();
            sync_header_ui(inner);
            sync_composer_text(inner);
            glib::spawn_future_local(clone!(
                #[strong]
                inner,
                async move {
                    if let Err(e) = inner.session.send_text(chat_id, reply_to, &text).await {
                        inner
                            .announcer
                            .announce(Class::Urgent, &format!("Message not sent: {e}"));
                        // Restore the text so nothing is lost.
                        inner.programmatic_edit.set(true);
                        inner.composer_view.buffer().set_text(&text);
                        inner.programmatic_edit.set(false);
                        inner.composer.borrow_mut().set_text_from_user(text.clone());
                    }
                }
            ));
        }
    }
}

fn start_edit_last(inner: &Rc<Inner>) {
    // Up in an empty composer edits the last own message
    // (`EditLastMessage`); TDLib's messageProperties decides editability.
    let chat_id = inner.chat_id.get();
    let last_own = {
        let loader = inner.loader.borrow();
        loader
            .window
            .rows()
            .iter()
            .rev()
            .filter_map(Row::message)
            .find(|m| m.is_outgoing && m.text().is_some())
            .cloned()
    };
    let Some(message) = last_own else {
        return;
    };
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let editable = inner
                .session
                .get_message_properties(chat_id, message.id)
                .await
                .map(|p| p.can_be_edited)
                .unwrap_or(false);
            if inner.chat_id.get() != chat_id {
                return;
            }
            if !editable {
                inner
                    .announcer
                    .announce(Class::Info, "This message can no longer be edited");
                return;
            }
            begin_edit_ui(&inner, &message);
        }
    ));
}

fn begin_edit_ui(inner: &Rc<Inner>, message: &Message) {
    let Some(text) = message.text() else {
        return;
    };
    let formatted = tg_core::types::FormattedText::plain(text);
    inner
        .composer
        .borrow_mut()
        .begin_edit(message.id, formatted);
    sync_header_ui(inner);
    sync_composer_text(inner);
    inner.composer_view.grab_focus();
    inner
        .announcer
        .announce(Class::Info, &format!("Editing message: {text}"));
}

fn begin_reply_ui(inner: &Rc<Inner>, message: &Message) {
    let sender = inner.session.store.sender_name(message);
    let preview = tg_summary::content_summary(&message.content);
    inner
        .composer
        .borrow_mut()
        .begin_reply(message.id, sender.clone(), preview);
    sync_header_ui(inner);
    inner.composer_view.grab_focus();
    let name = if sender.is_empty() {
        "message".to_owned()
    } else {
        sender
    };
    inner
        .announcer
        .announce(Class::Info, &format!("Replying to {name}"));
}

fn sync_header_ui(inner: &Rc<Inner>) {
    let composer = inner.composer.borrow();
    match &composer.header {
        ComposerHeader::None => {
            inner.header_revealer.set_reveal_child(false);
            inner.header_label.set_label("");
            inner
                .composer_view
                .update_property(&[gtk::accessible::Property::Label("Message")]);
        }
        ComposerHeader::Reply {
            sender, preview, ..
        } => {
            let text = if preview.is_empty() {
                format!("Replying to {sender}")
            } else {
                format!("Replying to {sender}: {preview}")
            };
            inner.header_label.set_label(&text);
            inner.header_revealer.set_reveal_child(true);
            let a11y = format!("{text} — edit text");
            inner
                .composer_view
                .update_property(&[gtk::accessible::Property::Label(&a11y)]);
        }
        ComposerHeader::Edit { .. } => {
            inner.header_label.set_label("Editing message");
            inner.header_revealer.set_reveal_child(true);
            inner
                .composer_view
                .update_property(&[gtk::accessible::Property::Label("Edit message")]);
        }
    }
}

fn sync_composer_text(inner: &Rc<Inner>) {
    let text = inner.composer.borrow().text.clone();
    inner.programmatic_edit.set(true);
    inner.composer_view.buffer().set_text(&text);
    inner.programmatic_edit.set(false);
}

fn apply_draft_to_ui(inner: &Rc<Inner>, draft: Option<&Draft>, remote: bool) {
    let changed = inner.composer.borrow_mut().apply_draft(draft, remote);
    if !changed {
        return;
    }
    // Resolve the reply header's display strings from available data.
    let reply_id = match inner.composer.borrow().header {
        ComposerHeader::Reply { message_id, .. } => Some(message_id),
        _ => None,
    };
    if let Some(id) = reply_id {
        let target = inner
            .loader
            .borrow()
            .window
            .get_message(id)
            .cloned()
            .or_else(|| inner.session.cached_message(inner.chat_id.get(), id));
        if let Some(target) = target {
            let sender = inner.session.store.sender_name(&target);
            let preview = tg_summary::content_summary(&target.content);
            inner.composer.borrow_mut().begin_reply(id, sender, preview);
        }
    }
    sync_header_ui(inner);
    sync_composer_text(inner);
    if let Some(draft) = draft {
        inner
            .announcer
            .announce(Class::Info, &tg_summary::draft_restored_announcement(draft));
    }
}

fn schedule_draft_flush(inner: &Rc<Inner>) {
    if let Some(timer) = inner.draft_timer.borrow_mut().take() {
        timer.remove();
    }
    let inner_weak = Rc::downgrade(inner);
    let id = glib::timeout_add_local_once(Duration::from_millis(DRAFT_DEBOUNCE_MS), move || {
        if let Some(inner) = inner_weak.upgrade() {
            inner.draft_timer.borrow_mut().take();
            flush_draft(&inner);
        }
    });
    *inner.draft_timer.borrow_mut() = Some(id);
}

fn flush_draft(inner: &Rc<Inner>) {
    let chat_id = inner.chat_id.get();
    if chat_id == 0 {
        return;
    }
    if let Some(draft) = inner.composer.borrow_mut().draft_to_flush() {
        inner.session.set_draft(chat_id, draft);
    }
}

// ---------------------------------------------------------------------------
// History keyboard map
// ---------------------------------------------------------------------------

fn wire_history_keys(inner: &Rc<Inner>) {
    // Enter opens the attached media; on a plain reply it jumps to the
    // quoted original instead.
    inner.list.connect_row_activated(clone!(
        #[strong]
        inner,
        move |_, row| {
            let Some(id) = parse_message_key(&row.widget_name()) else {
                return;
            };
            let Some(message) = inner.loader.borrow().window.get_message(id).cloned() else {
                return;
            };
            if message.content.media().is_some() {
                media::open(
                    &inner.session,
                    &inner.announcer,
                    &inner.window,
                    inner.chat_id.get(),
                    &message,
                );
                return;
            }
            if let Some(target) = message.reply_to.as_ref().map(|r| r.message_id) {
                jump_to_message(&inner, target, Some(id));
            }
        }
    ));

    // Capture phase: `gtk::ListBox` binds Space and Return to "activate the
    // cursor row" at class level, and class bindings would otherwise run
    // first — Space would open the message instead of ticking its check box.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(clone!(
        #[strong]
        inner,
        move |controller, key, _, state| {
            use gtk::gdk::Key;
            let ctrl = state.contains(gtk::gdk::ModifierType::CONTROL_MASK);
            let focused = controller
                .widget()
                .and_downcast::<gtk::ListBox>()
                .and_then(|list| list.focus_child())
                .and_downcast::<gtk::ListBoxRow>();
            let message = focused
                .as_ref()
                .and_then(|row| parse_message_key(&row.widget_name()))
                .and_then(|id| inner.loader.borrow().window.get_message(id).cloned());
            match key {
                Key::space | Key::KP_Space => {
                    if let Some(message) = message {
                        toggle_selection(&inner, message.id);
                        return glib::Propagation::Stop;
                    }
                    glib::Propagation::Proceed
                }
                Key::Delete => {
                    // In selection mode Delete acts on the whole selection,
                    // which is what the check boxes led the user to expect.
                    let ids = act_on(&inner, message.as_ref());
                    if !ids.is_empty() {
                        delete_flow(&inner, ids);
                        return glib::Propagation::Stop;
                    }
                    glib::Propagation::Proceed
                }
                Key::f if !ctrl => {
                    let ids = act_on(&inner, message.as_ref());
                    if !ids.is_empty() {
                        forward_flow(&inner, ids);
                        return glib::Propagation::Stop;
                    }
                    glib::Propagation::Proceed
                }
                Key::s if ctrl => {
                    if let Some(message) = message {
                        if message.content.media().is_some() {
                            media::save(&inner.session, &inner.announcer, &inner.window, &message);
                            return glib::Propagation::Stop;
                        }
                    }
                    glib::Propagation::Proceed
                }
                Key::r if !ctrl => {
                    if let Some(message) = message {
                        begin_reply_ui(&inner, &message);
                        return glib::Propagation::Stop;
                    }
                    glib::Propagation::Proceed
                }
                Key::e if !ctrl => {
                    if let Some(message) = message {
                        if message.is_outgoing {
                            let inner = inner.clone();
                            glib::spawn_future_local(async move {
                                let chat_id = inner.chat_id.get();
                                let editable = inner
                                    .session
                                    .get_message_properties(chat_id, message.id)
                                    .await
                                    .map(|p| p.can_be_edited)
                                    .unwrap_or(false);
                                if editable && inner.chat_id.get() == chat_id {
                                    begin_edit_ui(&inner, &message);
                                } else {
                                    inner
                                        .announcer
                                        .announce(Class::Info, "This message cannot be edited");
                                }
                            });
                            return glib::Propagation::Stop;
                        }
                    }
                    glib::Propagation::Proceed
                }
                Key::F5 => {
                    if let Some(message) = message {
                        if matches!(message.sending_state, SendingState::Failed { .. }) {
                            resend(&inner, message.id);
                            return glib::Propagation::Stop;
                        }
                    }
                    glib::Propagation::Proceed
                }
                Key::c if ctrl => {
                    let ids = act_on(&inner, message.as_ref());
                    if !ids.is_empty() && copy_messages(&inner, &ids) {
                        return glib::Propagation::Stop;
                    }
                    glib::Propagation::Proceed
                }
                // Escape is handled once, at the window (see wire_escape).
                Key::End if ctrl => {
                    jump_to_present_bottom(&inner);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            }
        }
    ));
    inner.list.add_controller(keys);
}

fn focus_history_edge(inner: &Rc<Inner>, first_visible: bool) {
    let vadj = inner.scroller.vadjustment();
    let (top, bottom) = (vadj.value(), vadj.value() + vadj.page_size());
    let keys = inner.keys.borrow();
    let mut target: Option<usize> = None;
    for index in 0..keys.len() {
        let Some(row) = inner.list.row_at_index(index as i32) else {
            continue;
        };
        let Some(bounds) = row.compute_bounds(&inner.list) else {
            continue;
        };
        let (y, height) = (f64::from(bounds.y()), f64::from(bounds.height()));
        if y >= top - 1.0 && y + height <= bottom + 1.0 && keys[index].starts_with("m:") {
            if first_visible {
                target = Some(index);
                break;
            }
            target = Some(index);
        }
    }
    drop(keys);
    if let Some(index) = target {
        if let Some(row) = inner.list.row_at_index(index as i32) {
            row.grab_focus();
        }
    }
}

fn resend(inner: &Rc<Inner>, message_id: MessageId) {
    let chat_id = inner.chat_id.get();
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            match inner.session.resend_message(chat_id, message_id).await {
                Ok(()) => inner.announcer.announce(Class::Info, "Resending message"),
                Err(e) => inner
                    .announcer
                    .announce(Class::Urgent, &format!("Resend failed: {e}")),
            }
        }
    ));
}

/// Delete flow: TDLib's message properties decide whether "delete for
/// everyone" is offered; rows disappear only on the server-confirmed
/// `updateDeleteMessages` (never optimistically). With several messages the
/// options are intersected — "for everyone" is offered only when it is true
/// of every one of them, which is how Unigram's popup computes it.
fn delete_flow(inner: &Rc<Inner>, ids: Vec<MessageId>) {
    if ids.is_empty() {
        return;
    }
    let chat_id = inner.chat_id.get();
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let properties = combined_properties(&inner, chat_id, &ids).await;
            if inner.chat_id.get() != chat_id {
                return;
            }
            if !properties.can_be_deleted() {
                inner.announcer.announce(
                    Class::Info,
                    if ids.len() == 1 {
                        "This message cannot be deleted"
                    } else {
                        "These messages cannot be deleted"
                    },
                );
                return;
            }
            let heading = if ids.len() == 1 {
                "Delete message?".to_owned()
            } else {
                format!("Delete {} messages?", ids.len())
            };
            let dialog = adw::AlertDialog::new(Some(&heading), Some("This cannot be undone."));
            dialog.add_response("cancel", "Cancel");
            if properties.can_be_deleted_only_for_self {
                dialog.add_response("me", "Delete for me");
            }
            if properties.can_be_deleted_for_all_users {
                dialog.add_response("all", "Delete for everyone");
                dialog.set_response_appearance("all", adw::ResponseAppearance::Destructive);
            }
            dialog.set_default_response(Some("cancel"));
            dialog.set_close_response("cancel");
            // While the dialog is up it owns Escape (its close response).
            inner.dialog_open.set(true);
            let response = dialog.choose_future(Some(&inner.window)).await;
            inner.dialog_open.set(false);
            let revoke = match response.as_str() {
                "all" => true,
                "me" => false,
                _ => return,
            };
            if let Err(e) = inner.session.delete_messages(chat_id, ids, revoke).await {
                inner
                    .announcer
                    .announce(Class::Urgent, &format!("Delete failed: {e}"));
            }
            // Row removal + focus handling happen on updateDeleteMessages.
        }
    ));
}

/// Intersection of `messageProperties` over several messages: an action is
/// offered only when every message allows it.
async fn combined_properties(
    inner: &Rc<Inner>,
    chat_id: ChatId,
    ids: &[MessageId],
) -> MessageProperties {
    let mut combined: Option<MessageProperties> = None;
    for id in ids {
        let properties = inner
            .session
            .get_message_properties(chat_id, *id)
            .await
            .unwrap_or_default();
        combined = Some(match combined {
            None => properties,
            Some(previous) => MessageProperties {
                can_be_edited: previous.can_be_edited && properties.can_be_edited,
                can_be_deleted_only_for_self: previous.can_be_deleted_only_for_self
                    && properties.can_be_deleted_only_for_self,
                can_be_deleted_for_all_users: previous.can_be_deleted_for_all_users
                    && properties.can_be_deleted_for_all_users,
                can_be_replied: previous.can_be_replied && properties.can_be_replied,
                can_be_forwarded: previous.can_be_forwarded && properties.can_be_forwarded,
                can_be_pinned: previous.can_be_pinned && properties.can_be_pinned,
                can_be_saved: previous.can_be_saved && properties.can_be_saved,
                can_get_link: previous.can_get_link && properties.can_get_link,
            },
        });
    }
    combined.unwrap_or_default()
}

// ---------------------------------------------------------------------------
// Selection mode
// ---------------------------------------------------------------------------

/// The messages an action applies to: the whole selection when selection mode
/// is on and non-empty, otherwise just the focused message.
fn act_on(inner: &Rc<Inner>, focused: Option<&Message>) -> Vec<MessageId> {
    let selection = inner.selection.borrow();
    if selection.is_active() && !selection.is_empty() {
        return selection.ids();
    }
    drop(selection);
    focused.map(|m| vec![m.id]).into_iter().flatten().collect()
}

fn toggle_selection(inner: &Rc<Inner>, id: MessageId) {
    let was_active = inner.selection.borrow().is_active();
    let now_selected = inner.selection.borrow_mut().toggle(id);
    if was_active {
        // Only the one row changed: patch its check state in place so the
        // reading position never moves.
        let key = format!("m:{id}");
        let index = inner.keys.borrow().iter().position(|k| *k == key);
        let entry = {
            let loader = inner.loader.borrow();
            loader
                .window
                .index_of(id)
                .and_then(|i| loader.window.rows().get(i).cloned())
        };
        if let (Some(index), Some(entry)) = (index, entry) {
            if let Some(row) = inner.list.row_at_index(index as i32) {
                populate_row(inner, &row, &entry);
            }
        }
    } else {
        // Entering selection mode changes every row's accessible role.
        rebuild_rows(inner);
    }
    let count = inner.selection.borrow().len();
    inner.announcer.announce(
        Class::Info,
        &format!(
            "{}, {count} selected",
            if now_selected {
                "Selected"
            } else {
                "Deselected"
            }
        ),
    );
}

fn leave_selection(inner: &Rc<Inner>) {
    if !inner.selection.borrow_mut().clear() {
        return;
    }
    rebuild_rows(inner);
    inner.announcer.announce(Class::Info, "Selection cleared");
}

fn copy_messages(inner: &Rc<Inner>, ids: &[MessageId]) -> bool {
    let loader = inner.loader.borrow();
    let text: Vec<String> = ids
        .iter()
        .filter_map(|id| loader.window.get_message(*id))
        .map(|message| match message.text() {
            Some(text) => text.to_owned(),
            None => tg_summary::content_summary(&message.content),
        })
        .filter(|t| !t.is_empty())
        .collect();
    drop(loader);
    if text.is_empty() {
        return false;
    }
    inner.list.clipboard().set_text(&text.join("\n\n"));
    inner.announcer.announce(
        Class::Chatter,
        &if ids.len() == 1 {
            "Copied".to_owned()
        } else {
            format!("Copied {} messages", text.len())
        },
    );
    true
}

fn forward_flow(inner: &Rc<Inner>, ids: Vec<MessageId>) {
    let chat_id = inner.chat_id.get();
    if chat_id == 0 || ids.is_empty() {
        return;
    }
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let properties = combined_properties(&inner, chat_id, &ids).await;
            if inner.chat_id.get() != chat_id {
                return;
            }
            if !properties.can_be_forwarded {
                inner.announcer.announce(
                    Class::Info,
                    if ids.len() == 1 {
                        "This message cannot be forwarded"
                    } else {
                        "These messages cannot be forwarded"
                    },
                );
                return;
            }
            leave_selection(&inner);
            forward::present(
                &inner.session,
                &inner.announcer,
                &inner.window,
                chat_id,
                ids,
            );
        }
    ));
}

// ---------------------------------------------------------------------------
// Context menu (Menu key, Shift+F10, right click)
// ---------------------------------------------------------------------------

fn wire_context_menu(inner: &Rc<Inner>) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(clone!(
        #[strong]
        inner,
        move |_, key, _, state| {
            if menu::is_context_menu_key(key, state) {
                open_context_menu(&inner, None);
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    ));
    inner.list.add_controller(keys);

    let click = gtk::GestureClick::new();
    click.set_button(gtk::gdk::BUTTON_SECONDARY);
    click.connect_pressed(clone!(
        #[strong]
        inner,
        move |_, _, x, y| {
            if let Some(row) = row_at_position(&inner, y) {
                row.grab_focus();
            }
            open_context_menu(&inner, Some((x, y)));
        }
    ));
    inner.list.add_controller(click);
}

fn row_at_position(inner: &Rc<Inner>, y: f64) -> Option<gtk::ListBoxRow> {
    inner.list.row_at_y(y as i32)
}

/// Builds the menu for the current focus, fetching the permissions first so
/// nothing is offered that TDLib would refuse.
fn open_context_menu(inner: &Rc<Inner>, point: Option<(f64, f64)>) {
    let chat_id = inner.chat_id.get();
    if chat_id == 0 {
        return;
    }
    let focused_row = inner
        .list
        .focus_child()
        .and_downcast::<gtk::ListBoxRow>()
        .or_else(|| inner.list.row_at_index(0));
    let focused = focused_row
        .as_ref()
        .and_then(|row| parse_message_key(&row.widget_name()))
        .and_then(|id| inner.loader.borrow().window.get_message(id).cloned());

    // A populated selection gets the bulk menu; anything else acts on the
    // focused message.
    let selection_ids = {
        let selection = inner.selection.borrow();
        (selection.is_active() && !selection.is_empty()).then(|| selection.ids())
    };

    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let (lines, label) = match &selection_ids {
                Some(ids) => {
                    let properties = combined_properties(&inner, chat_id, ids).await;
                    let has_text = {
                        let loader = inner.loader.borrow();
                        ids.iter()
                            .filter_map(|id| loader.window.get_message(*id))
                            .any(|m| m.text().is_some() || !m.content.caption().is_empty())
                    };
                    let context = SelectionContext {
                        count: ids.len(),
                        can_forward_all: properties.can_be_forwarded,
                        can_delete_all: properties.can_be_deleted(),
                        can_copy_any: has_text,
                    };
                    (
                        selection_lines(&selection_menu(&context), ids.len()),
                        format!("Actions for {} selected messages", ids.len()),
                    )
                }
                None => {
                    let Some(message) = focused.clone() else {
                        return;
                    };
                    let properties = inner
                        .session
                        .get_message_properties(chat_id, message.id)
                        .await
                        .unwrap_or_default();
                    let context = MessageContext {
                        properties,
                        is_pinned: message.is_pinned,
                        has_text: message.text().is_some(),
                        has_caption: !message.content.caption().is_empty(),
                        media: message.content.media().map(|(kind, _)| kind),
                        has_reply_target: message.reply_to.is_some(),
                        sending_state: Some(message.sending_state.clone()),
                    };
                    (
                        message_lines(&message_menu(&context)),
                        "Message actions".to_owned(),
                    )
                }
            };
            if inner.chat_id.get() != chat_id || lines.is_empty() {
                return;
            }

            let anchor = match point {
                Some((x, y)) => Anchor::Point(x, y),
                None => match &focused_row {
                    Some(row) => Anchor::Widget(row.upcast_ref::<gtk::Widget>()),
                    None => Anchor::Point(0.0, 0.0),
                },
            };
            // The popover owns Escape while it is up.
            inner.dialog_open.set(true);
            let closing = Rc::clone(&inner);
            let acting = Rc::clone(&inner);
            let selection_ids = selection_ids.clone();
            let focused = focused.clone();
            menu::present(
                &inner.list,
                anchor,
                lines,
                &label,
                move |id| match &selection_ids {
                    Some(ids) => run_selection_action(&acting, id, ids),
                    None => {
                        if let Some(message) = &focused {
                            run_message_action(&acting, id, message);
                        }
                    }
                },
                move || {
                    closing.dialog_open.set(false);
                    // Focus returns to the row the menu was opened from.
                    if let Some(row) = closing.list.focus_child().and_downcast::<gtk::ListBoxRow>()
                    {
                        row.grab_focus();
                    }
                },
            );
        }
    ));
}

fn message_lines(entries: &[MenuEntry<MessageAction>]) -> Vec<MenuLine> {
    entries
        .iter()
        .map(|entry| match entry {
            MenuEntry::Separator => MenuLine::Separator,
            MenuEntry::Item(action) => MenuLine::Item(MenuItem {
                id: action.id().to_owned(),
                label: action.label(),
                accelerator: action.accelerator().map(str::to_owned),
            }),
        })
        .collect()
}

fn selection_lines(entries: &[MenuEntry<SelectionAction>], count: usize) -> Vec<MenuLine> {
    entries
        .iter()
        .map(|entry| match entry {
            MenuEntry::Separator => MenuLine::Separator,
            MenuEntry::Item(action) => MenuLine::Item(MenuItem {
                id: action.id().to_owned(),
                label: action.label(count),
                accelerator: None,
            }),
        })
        .collect()
}

fn run_message_action(inner: &Rc<Inner>, id: &str, message: &Message) {
    let chat_id = inner.chat_id.get();
    match id {
        "reply" => begin_reply_ui(inner, message),
        "edit" => begin_edit_ui(inner, message),
        "show-original" => {
            if let Some(target) = message.reply_to.as_ref().map(|r| r.message_id) {
                jump_to_message(inner, target, Some(message.id));
            }
        }
        "forward" => forward_flow(inner, vec![message.id]),
        "delete" => delete_flow(inner, vec![message.id]),
        "select" => toggle_selection(inner, message.id),
        "copy" => {
            copy_messages(inner, &[message.id]);
        }
        "copy-link" => copy_link(inner, message.id),
        "open-media" => media::open(
            &inner.session,
            &inner.announcer,
            &inner.window,
            chat_id,
            message,
        ),
        "save-media" => media::save(&inner.session, &inner.announcer, &inner.window, message),
        "retry" => resend(inner, message.id),
        "pin" | "unpin" => set_pinned(inner, message.id, id == "pin"),
        other => tracing::debug!(action = other, "unhandled message action"),
    }
}

fn run_selection_action(inner: &Rc<Inner>, id: &str, ids: &[MessageId]) {
    match id {
        "forward-all" => forward_flow(inner, ids.to_vec()),
        "delete-all" => delete_flow(inner, ids.to_vec()),
        "copy-all" => {
            // Unigram leaves selection mode once a bulk copy lands; keeping
            // the check boxes up after the work is done only adds a step.
            if copy_messages(inner, ids) {
                inner.selection.borrow_mut().clear();
                rebuild_rows(inner);
            }
        }
        "clear-selection" => leave_selection(inner),
        other => tracing::debug!(action = other, "unhandled selection action"),
    }
}

fn copy_link(inner: &Rc<Inner>, message_id: MessageId) {
    let chat_id = inner.chat_id.get();
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            match inner.session.message_link(chat_id, message_id).await {
                Ok(link) if !link.is_empty() => {
                    inner.list.clipboard().set_text(&link);
                    inner.announcer.announce(Class::Chatter, "Link copied");
                }
                _ => inner
                    .announcer
                    .announce(Class::Info, "This message has no public link"),
            }
        }
    ));
}

fn set_pinned(inner: &Rc<Inner>, message_id: MessageId, pin: bool) {
    let chat_id = inner.chat_id.get();
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let result = if pin {
                inner.session.pin_message(chat_id, message_id, false).await
            } else {
                inner.session.unpin_message(chat_id, message_id).await
            };
            match result {
                Ok(()) => inner.announcer.announce(
                    Class::Info,
                    if pin {
                        "Message pinned"
                    } else {
                        "Message unpinned"
                    },
                ),
                Err(e) => inner
                    .announcer
                    .announce(Class::Urgent, &format!("Could not change the pin: {e}")),
            }
        }
    ));
}

// ---------------------------------------------------------------------------
// Jumps
// ---------------------------------------------------------------------------

fn jump_to_message(inner: &Rc<Inner>, target: MessageId, origin: Option<MessageId>) {
    if let Some(origin) = origin {
        inner.replies_stack.borrow_mut().push(origin);
    }
    let index = inner.loader.borrow().window.index_of(target);
    if let Some(index) = index {
        // Keyboard-first client: jump focus = announcement (the AT-gated
        // focus rule collapses to "always focus" here, documented).
        if let Some(row) = inner.list.row_at_index(index as i32) {
            row.grab_focus();
            scroll_to_row(inner, index);
        }
        return;
    }
    // Target outside the window: load a slice around it.
    let chat_id = inner.chat_id.get();
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let request = HistoryRequest {
                from_message_id: target,
                offset: -(PAGE_SIZE / 2),
                limit: PAGE_SIZE,
            };
            let Ok(messages) = inner.session.fetch_history(chat_id, &request).await else {
                inner
                    .announcer
                    .announce(Class::Info, "Original message unavailable");
                return;
            };
            if inner.chat_id.get() != chat_id {
                return;
            }
            {
                let mut loader = inner.loader.borrow_mut();
                *loader = HistoryLoader::new();
                loader.window.reset_initial(messages, 0, false, false);
            }
            reconcile(&inner, None);
            let index = inner.loader.borrow().window.index_of(target);
            match index {
                Some(index) => {
                    if let Some(row) = inner.list.row_at_index(index as i32) {
                        row.grab_focus();
                        scroll_to_row(&inner, index);
                    }
                }
                None => {
                    inner
                        .announcer
                        .announce(Class::Info, "Original message was deleted");
                }
            }
            schedule_read_scan(&inner);
        }
    ));
}

fn jump_to_present(inner: &Rc<Inner>, focus_message: MessageId) {
    let chat_id = inner.chat_id.get();
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let request = HistoryRequest {
                from_message_id: 0,
                offset: 0,
                limit: PAGE_SIZE,
            };
            let Ok(messages) = inner.session.fetch_history(chat_id, &request).await else {
                return;
            };
            if inner.chat_id.get() != chat_id {
                return;
            }
            {
                let mut loader = inner.loader.borrow_mut();
                *loader = HistoryLoader::new();
                loader.window.reset_initial(messages, 0, false, true);
            }
            reconcile(&inner, None);
            inner.unseen_below.set(0);
            scroll_to_bottom(&inner);
            let index = inner.loader.borrow().window.index_of(focus_message);
            if let Some(index) = index {
                if let Some(row) = inner.list.row_at_index(index as i32) {
                    row.grab_focus();
                }
            }
            schedule_read_scan(&inner);
        }
    ));
}

fn jump_to_present_bottom(inner: &Rc<Inner>) {
    let newest_loaded = inner.loader.borrow().window.newest_loaded;
    if newest_loaded {
        scroll_to_bottom(inner);
        let last = inner.keys.borrow().len().saturating_sub(1);
        if let Some(row) = inner.list.row_at_index(last as i32) {
            row.grab_focus();
        }
        return;
    }
    let last_id = inner.loader.borrow().window.last_message_id().unwrap_or(0);
    jump_to_present(inner, last_id);
}

fn current_focus_key(inner: &Rc<Inner>) -> Option<String> {
    inner
        .list
        .focus_child()
        .and_downcast::<gtk::ListBoxRow>()
        .map(|row| row.widget_name().to_string())
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
