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
use tg_core::composer::{Composer, ComposerHeader};
use tg_core::events::{EventFilter, HistoryChange, SemanticEvent};
use tg_core::history::Row;
use tg_core::interaction::{EscapeAction, EscapeContext};
use tg_core::loader::{HistoryLoader, HistoryRequest, PAGE_SIZE};
use tg_core::types::{Chat, ChatId, Draft, Message, MessageId, SendingState};
use tg_core::Session;
use tg_summary::MessageRowFacts;

use crate::announcer::{Announcer, Class};
use crate::sounds::{Effect, Sounds};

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
    /// A modal dialog is up and owns Escape.
    dialog_open: Cell<bool>,
    /// Suppress draft mirroring while the app itself writes the buffer.
    programmatic_edit: Cell<bool>,
}

pub fn build(session: &Arc<Session>, announcer: &Announcer, window: &gtk::Window) -> ChatView {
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
    list.update_property(&[gtk::accessible::Property::Label("Message history")]);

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
    composer_view.update_property(&[
        gtk::accessible::Property::Label("Message"),
        gtk::accessible::Property::Description(
            "Enter sends, Shift+Enter inserts a line break, Escape closes the conversation",
        ),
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
        sounds: Sounds::new(),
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
    });

    wire_scrolling(&inner);
    wire_composer(&inner);
    wire_history_keys(&inner);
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
    inner.announcer.announce(Class::Info, "Conversation closed");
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
    let widget_row = gtk::ListBoxRow::new();
    widget_row.set_widget_name(&row_key(row));
    populate_row(inner, &widget_row, row);
    widget_row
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

            widget_row.set_child(Some(&vbox));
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
    if !inner.window.is_active() || inner.chat_id.get() == 0 {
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
        // Filled in by the shell, which owns the search surface.
        focus_in_search: false,
        search_active: false,
    }
}

fn perform_escape(inner: &Rc<Inner>, action: EscapeAction) {
    match action {
        EscapeAction::Propagate | EscapeAction::ClearSearch => {}
        EscapeAction::CancelHeader => {
            inner.composer.borrow_mut().cancel_header();
            sync_header_ui(inner);
            sync_composer_text(inner);
            inner.composer_view.grab_focus();
            inner.announcer.announce(Class::Info, "Cancelled");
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
                Key::Return | Key::KP_Enter if !ctrl && !shift => {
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
    // Enter on a row jumps to its reply target.
    inner.list.connect_row_activated(clone!(
        #[strong]
        inner,
        move |_, row| {
            if let Some(id) = parse_message_key(&row.widget_name()) {
                let reply_target = inner
                    .loader
                    .borrow()
                    .window
                    .get_message(id)
                    .and_then(|m| m.reply_to.as_ref().map(|r| r.message_id));
                if let Some(target) = reply_target {
                    jump_to_message(&inner, target, Some(id));
                }
            }
        }
    ));

    let keys = gtk::EventControllerKey::new();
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
                Key::Delete => {
                    if let Some(message) = message {
                        delete_flow(&inner, message);
                        return glib::Propagation::Stop;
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
                    if let Some(message) = message {
                        if let Some(text) = message.text() {
                            inner.list.clipboard().set_text(text);
                            inner.announcer.announce(Class::Info, "Copied");
                            return glib::Propagation::Stop;
                        }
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
/// `updateDeleteMessages` (never optimistically).
fn delete_flow(inner: &Rc<Inner>, message: Message) {
    let chat_id = inner.chat_id.get();
    glib::spawn_future_local(clone!(
        #[strong]
        inner,
        async move {
            let properties = inner
                .session
                .get_message_properties(chat_id, message.id)
                .await
                .unwrap_or_default();
            if inner.chat_id.get() != chat_id {
                return;
            }
            if !properties.can_be_deleted_only_for_self && !properties.can_be_deleted_for_all_users
            {
                inner
                    .announcer
                    .announce(Class::Info, "This message cannot be deleted");
                return;
            }
            let dialog =
                adw::AlertDialog::new(Some("Delete message?"), Some("This cannot be undone."));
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
            if let Err(e) = inner
                .session
                .delete_messages(chat_id, vec![message.id], revoke)
                .await
            {
                inner
                    .announcer
                    .announce(Class::Urgent, &format!("Delete failed: {e}"));
            }
            // Row removal + focus handling happen on updateDeleteMessages.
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
