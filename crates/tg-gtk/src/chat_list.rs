//! Chat-list controller (`subsystem-chat-list.md`): mirrors the ordered
//! store index into a `gtk::ListBox` with Unigram's incremental
//! remove+insert algorithm — never a full rebuild per update. Rows update in
//! place when only content changed, so GTK keeps selection and AT focus
//! stable.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use glib::clone;
use gtk::prelude::*;
use tg_core::events::{ChatListChangeKind, EventFilter, SemanticEvent};
use tg_core::types::{Chat, ChatId, ChatKind, ChatListKey, UserKind};
use tg_core::Session;
use tg_summary::ChatRowFacts;

const PAGE: usize = 40;

pub struct ChatList {
    pub root: gtk::Widget,
    pub list: gtk::ListBox,
}

struct Controller {
    session: Arc<Session>,
    list: gtk::ListBox,
    /// Render-order mirror: chat id per ListBox row index.
    order: RefCell<Vec<ChatId>>,
}

pub fn build(session: &Arc<Session>, on_open: impl Fn(ChatId) + 'static) -> ChatList {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["navigation-sidebar"])
        .build();
    list.update_property(&[gtk::accessible::Property::Label("Chat list")]);

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .vexpand(true)
        .build();

    let controller = Rc::new(Controller {
        session: Arc::clone(session),
        list: list.clone(),
        order: RefCell::new(Vec::new()),
    });

    list.connect_row_activated(move |_, row| {
        let id = row_chat_id(row);
        if id != 0 {
            on_open(id);
        }
    });

    // Load more when scrolled near the bottom (Layer B incremental load).
    let vadj = scroller.vadjustment();
    vadj.connect_value_changed(clone!(
        #[strong]
        controller,
        move |adj| {
            if adj.value() + adj.page_size() >= adj.upper() - 200.0 {
                let target = controller.order.borrow().len() + PAGE;
                request_chats(&controller, target);
            }
        }
    ));

    // Subscribe-then-snapshot: events queued during the initial fill are
    // applied afterwards, so no gap is possible (ADR-2). The initial
    // `loadChats` waits for authorization — and re-runs after every TDLib
    // restart (`ChatListViewModel`'s reload-on-Ready rule).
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
                .ensure_chat_list(ChatListKey::Main, PAGE)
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
    }
}

fn request_chats(controller: &Rc<Controller>, target: usize) {
    let controller = Rc::clone(controller);
    glib::spawn_future_local(async move {
        controller
            .session
            .ensure_chat_list(ChatListKey::Main, target)
            .await;
        // Arrived chats surface as Moved events; nothing else to do here.
    });
}

fn row_chat_id(row: &gtk::ListBoxRow) -> ChatId {
    // Chat id travels on the row's widget name (stable, no GObject subclass
    // needed for the milestone).
    row.widget_name().parse().unwrap_or(0)
}

impl Controller {
    fn rebuild_from_store(&self) {
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        self.order.borrow_mut().clear();
        let ids = self
            .session
            .store
            .with_chat_list(ChatListKey::Main, |idx| idx.all());
        for id in ids {
            if let Some(chat) = self.session.store.chat(id) {
                let row = self.make_row(&chat);
                self.list.append(&row);
                self.order.borrow_mut().push(id);
            }
        }
    }

    fn apply(&self, event: SemanticEvent) {
        match event {
            SemanticEvent::ChatListChanged {
                list,
                chat_id,
                kind,
            } => {
                if list != ChatListKey::Main {
                    return;
                }
                match kind {
                    ChatListChangeKind::Removed => self.remove_row(chat_id),
                    ChatListChangeKind::Moved => self.move_row(chat_id),
                    ChatListChangeKind::Updated => self.refresh_row(chat_id),
                }
            }
            SemanticEvent::ChatUpdated { chat_id } => self.refresh_row(chat_id),
            SemanticEvent::HistoryChanged { .. } => {}
        }
    }

    fn remove_row(&self, chat_id: ChatId) {
        let mut order = self.order.borrow_mut();
        if let Some(index) = order.iter().position(|&id| id == chat_id) {
            order.remove(index);
            if let Some(row) = self.list.row_at_index(index as i32) {
                let had_focus = row.has_focus();
                self.list.remove(&row);
                if had_focus {
                    if let Some(next) = self
                        .list
                        .row_at_index(index.min(order.len().saturating_sub(1)) as i32)
                    {
                        next.grab_focus();
                    }
                }
            }
        }
    }

    /// Unigram's algorithm: compute the target index from the authoritative
    /// index, then remove+insert (never "move"); update in place when the
    /// index did not actually change.
    fn move_row(&self, chat_id: ChatId) {
        let Some(chat) = self.session.store.chat(chat_id) else {
            return;
        };
        let target = self
            .session
            .store
            .with_chat_list(ChatListKey::Main, |idx| idx.position_of(chat_id));
        let Some(target) = target else {
            self.remove_row(chat_id);
            return;
        };
        let current = self.order.borrow().iter().position(|&id| id == chat_id);
        match current {
            Some(index) if index == target => {
                self.refresh_row_widget(index, &chat);
            }
            Some(index) => {
                let focused = self
                    .list
                    .row_at_index(index as i32)
                    .map(|r| r.has_focus())
                    .unwrap_or(false);
                let selected = self
                    .list
                    .selected_row()
                    .map(|r| r.index() == index as i32)
                    .unwrap_or(false);
                {
                    let mut order = self.order.borrow_mut();
                    order.remove(index);
                    let target = target.min(order.len());
                    order.insert(target, chat_id);
                }
                if let Some(row) = self.list.row_at_index(index as i32) {
                    self.list.remove(&row);
                }
                let row = self.make_row(&chat);
                let insert_at = self.order.borrow().iter().position(|&id| id == chat_id);
                if let Some(at) = insert_at {
                    self.list.insert(&row, at as i32);
                    // Selection/focus follow the chat, not the index
                    // (`ChatListViewModel` selection maintenance).
                    if selected {
                        self.list.select_row(Some(&row));
                    }
                    if focused {
                        row.grab_focus();
                    }
                }
            }
            None => {
                // New row: only materialize when it lands inside the
                // already-rendered window (or directly after it).
                let rendered = self.order.borrow().len();
                if target <= rendered {
                    let row = self.make_row(&chat);
                    self.order.borrow_mut().insert(target, chat_id);
                    self.list.insert(&row, target as i32);
                }
            }
        }
    }

    fn refresh_row(&self, chat_id: ChatId) {
        let index = self.order.borrow().iter().position(|&id| id == chat_id);
        if let (Some(index), Some(chat)) = (index, self.session.store.chat(chat_id)) {
            self.refresh_row_widget(index, &chat);
        }
    }

    fn refresh_row_widget(&self, index: usize, chat: &Chat) {
        if let Some(row) = self.list.row_at_index(index as i32) {
            self.populate_row(&row, chat);
        }
    }

    fn make_row(&self, chat: &Chat) -> gtk::ListBoxRow {
        let row = gtk::ListBoxRow::new();
        row.set_widget_name(&chat.id.to_string());
        self.populate_row(&row, chat);
        row
    }

    fn populate_row(&self, row: &gtk::ListBoxRow, chat: &Chat) {
        let facts = self.facts_for(chat);
        let now = now_unix();

        let title = gtk::Label::builder()
            .label(&chat.title)
            .halign(gtk::Align::Start)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["heading"])
            .build();

        // Visual preview: draft wins over last message (matches narration).
        let preview_text = if let Some(draft) = &chat.draft {
            format!("Draft: {}", draft.text.text.replace('\n', " "))
        } else if let Some(last) = &chat.last_message {
            tg_summary::content_summary(&last.content).replace('\n', " ")
        } else {
            String::new()
        };
        let preview = gtk::Label::builder()
            .label(&preview_text)
            .halign(gtk::Align::Start)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .css_classes(["dim-label"])
            .build();

        let text_box = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text_box.set_hexpand(true);
        text_box.append(&title);
        text_box.append(&preview);

        let hbox = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        hbox.set_margin_top(6);
        hbox.set_margin_bottom(6);
        hbox.set_margin_start(8);
        hbox.set_margin_end(8);
        hbox.append(&text_box);
        if chat.unread_count > 0 {
            let badge = gtk::Label::builder()
                .label(chat.unread_count.to_string())
                .valign(gtk::Align::Center)
                .css_classes(["badge"])
                .build();
            hbox.append(&badge);
        }

        row.set_child(Some(&hbox));
        // The row is ONE accessible item; its name is the full narration.
        let label = tg_summary::chat_row_label(chat, &facts, now);
        row.update_property(&[gtk::accessible::Property::Label(&label)]);
    }

    fn facts_for(&self, chat: &Chat) -> ChatRowFacts {
        let my_id = self.session.store.my_id();
        let mut facts = ChatRowFacts::default();
        if let ChatKind::Private { user_id } | ChatKind::Secret { user_id } = chat.kind {
            facts.is_saved_messages = user_id == my_id && user_id != 0;
            if let Some(user) = self.session.store.user(user_id) {
                facts.is_bot = user.kind == UserKind::Bot;
                facts.is_online = user.is_online && user_id != my_id;
            }
        }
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

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
