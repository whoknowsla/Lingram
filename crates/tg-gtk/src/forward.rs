//! "Forward to…" chat picker, which also sends a contact's card.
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
use tg_core::search::{build_rows, result_count, SearchRow};
use tg_core::types::{ChatId, ChatListKey, MessageId};
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::focus;

const DEBOUNCE_MS: u64 = 300;
/// Chats offered before the user types anything.
const RECENT: usize = 40;

struct Picker {
    session: Arc<Session>,
    announcer: Announcer,
    list: gtk::ListBox,
    /// Chat id per rendered row; `None` for section headers.
    rows: RefCell<Vec<Option<ChatId>>>,
    generation: std::cell::Cell<u64>,
    timer: RefCell<Option<glib::SourceId>>,
}

/// What a chosen chat is handed: the session and announcer that outlive the
/// picker, the chat, and its title when it has one.
type OnChosen = Box<dyn Fn(Arc<Session>, Announcer, ChatId, Option<String>)>;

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
    let send_copy = gtk::CheckButton::with_label(&t!("forward-without-author"));
    send_copy.update_property(&[gtk::accessible::Property::Label(&t!(
        "forward-without-author"
    ))]);
    let option = send_copy.downgrade();
    open_picker(
        session,
        announcer,
        parent,
        &t!("forward-title", count = message_ids.len()),
        &t!("forward-search-label"),
        Some(send_copy.upcast_ref()),
        Box::new(move |session, announcer, chat_id, title| {
            let send_copy = option.upgrade().is_some_and(|check| check.is_active());
            forward(
                session,
                announcer,
                chat_id,
                title,
                from_chat_id,
                message_ids.clone(),
                send_copy,
            );
        }),
    );
}

/// Opens the picker for sending `user`'s contact card to a chat.
pub fn present_contact(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    user: tg_core::types::User,
) {
    let name = tg_summary::contact_name(&user);
    open_picker(
        session,
        announcer,
        parent,
        &t!("contacts-share-title", name = name.as_str()),
        &t!("contacts-share-search-label", name = name.as_str()),
        None,
        Box::new(move |session, announcer, chat_id, title| {
            let user = user.clone();
            let name = name.clone();
            glib::spawn_future_local(async move {
                // Refused here rather than sent and refused: a chat that
                // takes no messages says so in words the user has heard
                // before.
                let allowed = session.store.send_rights(chat_id).text;
                if !allowed {
                    announcer.announce(Class::Urgent, &t!("contacts-share-refused"));
                    return;
                }
                match session.send_contact(chat_id, None, None, &user).await {
                    Ok(()) => announcer.announce(
                        Class::Info,
                        &match title {
                            Some(title) => {
                                t!("contacts-shared", name = name.as_str(), title = title)
                            }
                            None => t!("contacts-shared-unnamed", name = name.as_str()),
                        },
                    ),
                    Err(error) => {
                        tracing::warn!(%error, to_chat_id = chat_id, "sending a contact failed");
                        announcer.announce(
                            Class::Urgent,
                            &t!("contacts-share-failed", error = error.to_string()),
                        );
                    }
                }
            });
        }),
    );
}

/// The chooser itself: a search over the same three searches the sidebar
/// uses, the result list, and `option` under it when the purpose has one.
/// `search_label` names the search field by what choosing a chat will do,
/// since the field is where focus starts.
fn open_picker(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    title: &str,
    search_label: &str,
    option: Option<&gtk::Widget>,
    on_chosen: OnChosen,
) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(title)
        .default_width(420)
        .default_height(520)
        .build();
    // A search that failed in part is said while the picker is open, and
    // must be said from the window the user is in.
    announcer.add_root(&window);

    let entry = gtk::SearchEntry::builder()
        .placeholder_text(t!("forward-search-placeholder"))
        .build();
    entry.update_property(&[
        gtk::accessible::Property::Label(search_label),
        gtk::accessible::Property::Description(&t!("forward-search-description")),
    ]);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["card-list"])
        .build();
    list.update_property(&[gtk::accessible::Property::Label(&t!("forward-results"))]);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .vexpand(true)
        .build();

    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.append(&entry);
    content.append(&scroller);
    if let Some(option) = option {
        content.append(option);
    }
    window.set_child(Some(&content));

    let picker = Rc::new(Picker {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        list: list.clone(),
        rows: RefCell::new(Vec::new()),
        generation: std::cell::Cell::new(0),
        timer: RefCell::new(None),
    });

    render_recent(&picker);

    // The entry's handlers hold the picker strongly — the entry belongs to
    // the window, so they go when it does. The list's handler below cannot:
    // the picker owns the list, and that would be a cycle.
    entry.connect_search_changed(clone!(
        #[strong]
        picker,
        move |entry| {
            let query = entry.text().to_string();
            // Every edit makes whatever is in flight stale at once, not when
            // the next debounce fires.
            let generation = picker.generation.get() + 1;
            picker.generation.set(generation);
            if query.trim().is_empty() {
                // Typed and cleared within the debounce: the pending search
                // would otherwise still run and replace the recent chats.
                if let Some(pending) = picker.timer.borrow_mut().take() {
                    pending.remove();
                }
                render_recent(&picker);
                return;
            }
            schedule_query(&picker, query, generation);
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

    focus::wire_escape(&window);
    // Every way out — Escape, a chosen chat, the window manager — ends the
    // search with the window: the pending debounce is removed, and whatever
    // search is in flight goes stale instead of filling a list nobody sees.
    window.connect_close_request(clone!(
        #[weak]
        picker,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_| {
            picker.generation.set(picker.generation.get() + 1);
            if let Some(pending) = picker.timer.borrow_mut().take() {
                pending.remove();
            }
            glib::Propagation::Proceed
        }
    ));

    list.connect_row_activated(clone!(
        #[weak]
        picker,
        #[strong]
        announcer,
        #[weak]
        window,
        move |_, row| {
            let Ok(index) = usize::try_from(row.index()) else {
                return;
            };
            let Some(chat_id) = picker.rows.borrow().get(index).copied().flatten() else {
                return;
            };
            let title = picker
                .session
                .store
                .chat(chat_id)
                .map(|c| c.title)
                .filter(|t| !t.is_empty());
            // The session, not the picker: the picker goes with the window
            // closed below, and the request outlives both. Read before the
            // window closes, so an option inside it still answers.
            let session = Arc::clone(&picker.session);
            on_chosen(session, announcer.clone(), chat_id, title);
            window.close();
        }
    ));

    focus::ignore_horizontal_arrows(&list);
    window.present();
    entry.grab_focus();
}

/// Forwards the messages and says what really went.
fn forward(
    session: Arc<Session>,
    announcer: Announcer,
    chat_id: ChatId,
    title: Option<String>,
    from_chat_id: ChatId,
    ids: Vec<MessageId>,
    send_copy: bool,
) {
    let count = ids.len();
    // Captions travel with the messages: the only option this picker
    // offers is "without quoting" (`send_copy`).
    let remove_caption = false;
    glib::spawn_future_local(async move {
        match session
            .forward_messages(chat_id, from_chat_id, ids, send_copy, remove_caption)
            .await
        {
            Ok(sent) if sent == count => {
                announcer.announce(Class::Info, &forwarded(count, title.as_deref()))
            }
            // TDLib refuses single messages with a null in the
            // answer, not with an error: say what really went.
            Ok(sent) => {
                tracing::warn!(
                    to_chat_id = chat_id,
                    from_chat_id,
                    count,
                    sent,
                    "some messages could not be forwarded"
                );
                announcer.announce(
                    Class::Urgent,
                    &if sent == 0 {
                        t!("forward-none", count = count)
                    } else {
                        t!("forward-partial", sent = sent, count = count)
                    },
                )
            }
            Err(error) => {
                // The announcement carries the reason; the log keeps what is
                // needed to find out why. Never the titles: those are the
                // user's chats.
                tracing::warn!(
                    %error,
                    to_chat_id = chat_id,
                    from_chat_id,
                    count,
                    "forwarding messages failed"
                );
                announcer.announce(
                    Class::Urgent,
                    &t!("forward-failed", error = error.to_string()),
                )
            }
        }
    });
}

/// What is said once the messages have gone: how many, and where to — the
/// chat's title, or "the chat" when it has none.
fn forwarded(count: usize, title: Option<&str>) -> String {
    match title {
        Some(title) => t!("forward-done", count = count, title = title),
        None => t!("forward-done-unnamed", count = count),
    }
}

/// The top of the main chat list, which is what the user forwards to most of
/// the time.
fn render_recent(picker: &Rc<Picker>) {
    let ids = picker
        .session
        .store
        .with_chat_list(ChatListKey::Main, |index| index.range(0, RECENT));
    let rows: Vec<SearchRow> = ids
        .into_iter()
        .filter_map(|id| picker.session.store.chat(id))
        .map(SearchRow::Chat)
        .collect();
    render(picker, &rows);
}

/// `generation` is the edit this query was typed in.
fn schedule_query(picker: &Rc<Picker>, query: String, generation: u64) {
    crate::timers::debounce(
        picker,
        |picker| &picker.timer,
        Duration::from_millis(DEBOUNCE_MS),
        move |picker| {
            glib::spawn_future_local(clone!(
                #[strong]
                picker,
                async move {
                    let results = picker.session.search_chats(&query).await;
                    if picker.generation.get() != generation {
                        return;
                    }
                    let incomplete = results.incomplete;
                    let rows = build_rows(results);
                    render(&picker, &rows);
                    if let Some((class, said)) =
                        partial_search_announcement(&query, result_count(&rows), incomplete)
                    {
                        picker.announcer.announce(class, &said);
                    }
                }
            ));
        },
    );
}

/// What the picker says once a search is in. A complete answer is not
/// spoken — the list is there to arrow into — but one that failed in part
/// is, in the sidebar search's words: a short list must not pass for all
/// there is, and an empty one is a failure, not "no results".
fn partial_search_announcement(
    query: &str,
    count: usize,
    incomplete: bool,
) -> Option<(Class, String)> {
    incomplete.then(|| crate::search::results_announcement(query, count, true))
}

fn render(picker: &Rc<Picker>, rows: &[SearchRow]) {
    while let Some(child) = picker.list.first_child() {
        picker.list.remove(&child);
    }
    // One entry per row appended below, in the same order: row activation
    // reads this by `ListBoxRow::index()`.
    let mut ids = Vec::with_capacity(rows.len());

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
                widget_row.update_property(&[gtk::accessible::Property::Label(&section.title())]);
                picker.list.append(&widget_row);
                ids.push(None);
            }
            SearchRow::Chat(chat) => {
                let facts = crate::chat_list::peer_facts(&picker.session, chat);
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
                ids.push(Some(chat.id));
            }
        }
    }
    picker.rows.replace(ids);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_forward_announcement_counts_in_english_and_turkish() {
        assert_eq!(forwarded(1, Some("Ada")), "Forwarded 1 message to Ada");
        assert_eq!(forwarded(3, Some("Ada")), "Forwarded 3 messages to Ada");
        assert_eq!(forwarded(1, None), "Forwarded 1 message to the chat");
        tg_i18n::with_language("tr", || {
            assert_eq!(forwarded(3, Some("Ada")), "3 mesaj şuraya iletildi: Ada");
            assert_eq!(forwarded(1, None), "1 mesaj sohbete iletildi");
            assert_eq!(t!("forward-title", count = 2_usize), "2 mesajı ilet");
        });
    }

    /// A search that failed in part is said, never left to pass for all
    /// there is; an empty one is a failure the user must hear. A complete
    /// answer stays unspoken, as it always has in the picker.
    #[test]
    fn a_partial_search_says_so_and_a_complete_one_stays_quiet() {
        assert_eq!(partial_search_announcement("Ada", 0, false), None);
        assert_eq!(partial_search_announcement("Ada", 3, false), None);
        assert_eq!(
            partial_search_announcement("Ada", 0, true),
            Some((
                Class::Urgent,
                "The search for Ada could not be completed".to_owned()
            ))
        );
        assert_eq!(
            partial_search_announcement("Ada", 3, true),
            Some((
                Class::Info,
                "3 results; part of the search could not be completed".to_owned()
            ))
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                partial_search_announcement("Ada", 0, true).map(|(_, said)| said),
                Some("Ada araması tamamlanamadı".to_owned())
            );
        });
    }
}
