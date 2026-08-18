//! "Forward to…" chat picker.
//!
//! Unigram routes every forward through a chat chooser and then calls
//! `forwardMessages` per target with the `send_copy` / `remove_caption`
//! options (`ChooseChatsViewModel.cs:728`,
//! `subsystem-message-operations.md`). This is the same flow with one target
//! at a time: a search box over the same three searches the sidebar uses, a
//! result list, and the "without quoting" option.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use glib::clone;
use gtk::prelude::*;
use tg_core::search::{build_rows, SearchRow};
use tg_core::types::{ChatId, ChatKind, ChatListKey, MessageId, UserKind};
use tg_core::Session;
use tg_summary::ChatRowFacts;

use crate::announcer::{Announcer, Class};
use crate::focus;

const DEBOUNCE_MS: u64 = 300;
/// Chats offered before the user types anything.
const RECENT: usize = 40;

struct Picker {
    session: Arc<Session>,
    list: gtk::ListBox,
    /// Chat id per rendered row; `None` for section headers.
    rows: RefCell<Vec<Option<ChatId>>>,
    generation: std::cell::Cell<u64>,
    timer: RefCell<Option<glib::SourceId>>,
}

/// Opens the picker. `message_ids` are forwarded from `from_chat_id` to
/// whichever chat the user activates.
pub fn present(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    from_chat_id: ChatId,
    message_ids: Vec<MessageId>,
) {
    if message_ids.is_empty() {
        return;
    }
    let count = message_ids.len();
    let plural = if count == 1 { "message" } else { "messages" };
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(format!("Forward {count} {plural}"))
        .default_width(420)
        .default_height(520)
        .build();

    let entry = gtk::SearchEntry::builder()
        .placeholder_text("Search chats or @username")
        .build();
    entry.update_property(&[
        gtk::accessible::Property::Label("Forward to"),
        gtk::accessible::Property::Description(
            "Type a name, then press Down and Enter to choose a chat.",
        ),
    ]);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .build();
    list.update_property(&[gtk::accessible::Property::Label("Chats")]);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .vexpand(true)
        .build();

    let send_copy = gtk::CheckButton::with_label("Forward without quoting the author");
    send_copy.update_property(&[gtk::accessible::Property::Label(
        "Forward without quoting the author",
    )]);

    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.append(&entry);
    content.append(&scroller);
    content.append(&send_copy);
    window.set_child(Some(&content));

    let picker = Rc::new(Picker {
        session: Arc::clone(session),
        list: list.clone(),
        rows: RefCell::new(Vec::new()),
        generation: std::cell::Cell::new(0),
        timer: RefCell::new(None),
    });

    render_recent(&picker);

    entry.connect_search_changed(clone!(
        #[strong]
        picker,
        move |entry| {
            let query = entry.text().to_string();
            if query.trim().is_empty() {
                picker.generation.set(picker.generation.get() + 1);
                render_recent(&picker);
                return;
            }
            schedule_query(&picker, query);
        }
    ));

    // Down from the entry steps into the list, mirroring the sidebar search.
    let entry_keys = gtk::EventControllerKey::new();
    entry_keys.connect_key_pressed(clone!(
        #[strong]
        picker,
        move |_, key, _, _| {
            if matches!(key, gtk::gdk::Key::Down | gtk::gdk::Key::KP_Down)
                && focus::focus_list(&picker.list)
            {
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    ));
    entry.add_controller(entry_keys);

    let escape = gtk::EventControllerKey::new();
    escape.set_propagation_phase(gtk::PropagationPhase::Capture);
    escape.connect_key_pressed(clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                window.close();
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        }
    ));
    window.add_controller(escape);

    list.connect_row_activated(clone!(
        #[strong]
        picker,
        #[strong]
        announcer,
        #[weak]
        window,
        #[weak]
        send_copy,
        move |_, row| {
            let index = row.index() as usize;
            let Some(chat_id) = picker.rows.borrow().get(index).copied().flatten() else {
                return;
            };
            let title = picker
                .session
                .store
                .chat(chat_id)
                .map(|c| c.title)
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| "the chat".to_owned());
            let send_copy = send_copy.is_active();
            let ids = message_ids.clone();
            let count = ids.len();
            window.close();
            glib::spawn_future_local(clone!(
                #[strong]
                picker,
                #[strong]
                announcer,
                async move {
                    match picker
                        .session
                        .forward_messages(chat_id, from_chat_id, ids, send_copy, false)
                        .await
                    {
                        Ok(()) => announcer.announce(
                            Class::Info,
                            &format!(
                                "Forwarded {count} {} to {title}",
                                if count == 1 { "message" } else { "messages" }
                            ),
                        ),
                        Err(e) => {
                            announcer.announce(Class::Urgent, &format!("Could not forward: {e}"))
                        }
                    }
                }
            ));
        }
    ));

    focus::ignore_horizontal_arrows(&list);
    window.present();
    entry.grab_focus();
}

/// The top of the main chat list, which is what the user forwards to most of
/// the time.
fn render_recent(picker: &Rc<Picker>) {
    let ids = picker
        .session
        .store
        .with_chat_list(ChatListKey::Main, |index| index.range(0, RECENT));
    let chats: Vec<tg_core::types::Chat> = ids
        .into_iter()
        .filter_map(|id| picker.session.store.chat(id))
        .collect();
    render(
        picker,
        &chats
            .iter()
            .cloned()
            .map(SearchRow::Chat)
            .collect::<Vec<_>>(),
    );
}

fn schedule_query(picker: &Rc<Picker>, query: String) {
    if let Some(timer) = picker.timer.borrow_mut().take() {
        timer.remove();
    }
    let weak = Rc::downgrade(picker);
    let id = glib::timeout_add_local_once(Duration::from_millis(DEBOUNCE_MS), move || {
        let Some(picker) = weak.upgrade() else {
            return;
        };
        picker.timer.borrow_mut().take();
        let generation = picker.generation.get() + 1;
        picker.generation.set(generation);
        glib::spawn_future_local(clone!(
            #[strong]
            picker,
            async move {
                let results = picker.session.search_chats(&query).await;
                if picker.generation.get() != generation {
                    return;
                }
                render(&picker, &build_rows(&results));
            }
        ));
    });
    *picker.timer.borrow_mut() = Some(id);
}

fn render(picker: &Rc<Picker>, rows: &[SearchRow]) {
    while let Some(child) = picker.list.first_child() {
        picker.list.remove(&child);
    }
    picker.rows.borrow_mut().clear();

    for row in rows {
        match row {
            SearchRow::Header(section) => {
                let label = gtk::Label::builder()
                    .label(section.title())
                    .halign(gtk::Align::Start)
                    .css_classes(["dim-label", "caption-heading"])
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build();
                let widget_row = gtk::ListBoxRow::builder()
                    .child(&label)
                    .activatable(false)
                    .selectable(false)
                    .build();
                widget_row.update_property(&[gtk::accessible::Property::Label(section.title())]);
                picker.list.append(&widget_row);
                picker.rows.borrow_mut().push(None);
            }
            SearchRow::Chat(chat) => {
                let facts = facts_for(picker, chat);
                let title = tg_summary::chat_display_title(chat, &facts);
                let label = gtk::Label::builder()
                    .label(&title)
                    .halign(gtk::Align::Start)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .margin_top(6)
                    .margin_bottom(6)
                    .margin_start(8)
                    .margin_end(8)
                    .accessible_role(gtk::AccessibleRole::Presentation)
                    .build();
                let widget_row = gtk::ListBoxRow::builder().child(&label).build();
                // One accessible node per row, like every other list here.
                widget_row.update_property(&[gtk::accessible::Property::Label(&title)]);
                picker.list.append(&widget_row);
                picker.rows.borrow_mut().push(Some(chat.id));
            }
        }
    }
}

fn facts_for(picker: &Rc<Picker>, chat: &tg_core::types::Chat) -> ChatRowFacts {
    let my_id = picker.session.store.my_id();
    let mut facts = ChatRowFacts::default();
    if let ChatKind::Private { user_id } | ChatKind::Secret { user_id, .. } = chat.kind {
        facts.is_saved_messages = user_id == my_id && user_id != 0;
        if let Some(user) = picker.session.store.user(user_id) {
            facts.is_bot = user.kind == UserKind::Bot;
            facts.fallback_title = user.full_name();
        }
    }
    facts
}
