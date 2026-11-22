//! "Forward to…" chat picker, which also sends a contact's card.
//!
//! Every forward goes through a chat chooser and then calls `forwardMessages`
//! per target with the `send_copy` / `remove_caption` options
//! The chooser is a search box over the
//! same three searches the sidebar uses, a result list, and the "without
//! quoting" and "remove captions" options.
//!
//! Forwarding takes one chat or several. `Enter` forwards to the focused
//! chat at once, as it always has. Each chat row is also a check box: `Space`
//! ticks it, and once anything is ticked `Enter` and the **Forward** button
//! send to every ticked chat instead, one request per chat, and the outcome
//! is said for all of them together.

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
    /// Rows are check boxes and several chats may be chosen.
    multiple: bool,
    /// The ticked chats, in the order they were ticked; kept across
    /// searches, so a chat found in one search stays chosen in the next.
    chosen: RefCell<Vec<ChatId>>,
    /// Sends to every ticked chat; shown while any is.
    send_chosen: RefCell<Option<gtk::Button>>,
    /// Chat id per rendered row; `None` for section headers.
    rows: RefCell<Vec<Option<ChatId>>>,
    generation: std::cell::Cell<u64>,
    timer: RefCell<Option<glib::SourceId>>,
}

/// What the chosen chats are handed: the session and announcer that outlive
/// the picker, and each chat with its title when it has one.
type OnChosen = Box<dyn Fn(Arc<Session>, Announcer, Vec<(ChatId, Option<String>)>)>;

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
    // Captions can be left out only of copies: a forward that quotes its
    // author always carries the message as it was.
    let remove_caption = gtk::CheckButton::with_label(&t!("forward-remove-captions"));
    remove_caption.set_sensitive(false);
    send_copy.connect_toggled({
        let remove_caption = remove_caption.downgrade();
        move |check| {
            if let Some(remove_caption) = remove_caption.upgrade() {
                remove_caption.set_sensitive(check.is_active());
                if !check.is_active() {
                    remove_caption.set_active(false);
                }
            }
        }
    });
    let options = gtk::Box::new(gtk::Orientation::Vertical, 4);
    options.append(&send_copy);
    options.append(&remove_caption);
    let copy_option = send_copy.downgrade();
    let caption_option = remove_caption.downgrade();
    open_picker(
        session,
        announcer,
        parent,
        &t!("forward-title", count = message_ids.len()),
        &t!("forward-search-label"),
        Some(options.upcast_ref()),
        true,
        Box::new(move |session, announcer, targets| {
            let send_copy = copy_option.upgrade().is_some_and(|check| check.is_active());
            let remove_caption = send_copy
                && caption_option
                    .upgrade()
                    .is_some_and(|check| check.is_active());
            forward(
                session,
                announcer,
                targets,
                from_chat_id,
                message_ids.clone(),
                send_copy,
                remove_caption,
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
        false,
        Box::new(move |session, announcer, targets| {
            let Some((chat_id, title)) = targets.into_iter().next() else {
                return;
            };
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
#[allow(clippy::too_many_arguments)]
fn open_picker(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    title: &str,
    search_label: &str,
    option: Option<&gtk::Widget>,
    multiple: bool,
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
        gtk::accessible::Property::Description(&if multiple {
            t!("forward-search-description")
        } else {
            t!("forward-search-description-single")
        }),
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
    let send_chosen = multiple.then(|| {
        let button = gtk::Button::builder()
            .halign(gtk::Align::End)
            .visible(false)
            .css_classes(["suggested-action"])
            .build();
        content.append(&button);
        button
    });
    window.set_child(Some(&content));

    let picker = Rc::new(Picker {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        list: list.clone(),
        multiple,
        chosen: RefCell::new(Vec::new()),
        send_chosen: RefCell::new(send_chosen.clone()),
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

    let on_chosen: Rc<OnChosen> = Rc::new(on_chosen);
    let choose = {
        let picker = Rc::downgrade(&picker);
        let announcer = announcer.clone();
        let window = window.downgrade();
        let on_chosen = Rc::clone(&on_chosen);
        Rc::new(move |focused: Option<ChatId>| {
            let (Some(picker), Some(window)) = (picker.upgrade(), window.upgrade()) else {
                return;
            };
            // Ticked chats win over the focused one: they are what the
            // check boxes led the user to expect.
            let chosen = picker.chosen.borrow().clone();
            let targets: Vec<ChatId> = if chosen.is_empty() {
                focused.into_iter().collect()
            } else {
                chosen
            };
            if targets.is_empty() {
                return;
            }
            let targets = targets
                .into_iter()
                .map(|chat_id| {
                    let title = picker
                        .session
                        .store
                        .chat(chat_id)
                        .map(|c| c.title)
                        .filter(|t| !t.is_empty());
                    (chat_id, title)
                })
                .collect();
            // The session, not the picker: the picker goes with the window
            // closed below, and the request outlives both. Read before the
            // window closes, so an option inside it still answers.
            let session = Arc::clone(&picker.session);
            on_chosen(session, announcer.clone(), targets);
            window.close();
        })
    };
    list.connect_row_activated(clone!(
        #[weak]
        picker,
        #[strong]
        choose,
        move |_, row| {
            let Ok(index) = usize::try_from(row.index()) else {
                return;
            };
            let chat_id = picker.rows.borrow().get(index).copied().flatten();
            if chat_id.is_some() || !picker.chosen.borrow().is_empty() {
                choose(chat_id);
            }
        }
    ));
    if let Some(button) = &send_chosen {
        let choose = Rc::clone(&choose);
        button.connect_clicked(move |_| choose(None));
    }
    if multiple {
        // Capture phase: `gtk::ListBox` binds Space to "activate the cursor
        // row" at class level, and Space must tick the row instead.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(&picker);
        keys.connect_key_pressed(move |_, key, _, state| {
            use gtk::gdk::{Key, ModifierType};
            let Some(picker) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if !matches!(key, Key::space | Key::KP_Space)
                || state.intersects(ModifierType::CONTROL_MASK | ModifierType::ALT_MASK)
            {
                return glib::Propagation::Proceed;
            }
            let row = picker.list.focus_child().and_downcast::<gtk::ListBoxRow>();
            let chat_id = row
                .and_then(|row| usize::try_from(row.index()).ok())
                .and_then(|index| picker.rows.borrow().get(index).copied().flatten());
            if let Some(chat_id) = chat_id {
                toggle_chosen(&picker, chat_id);
            }
            glib::Propagation::Stop
        });
        list.add_controller(keys);
    }

    // The list is one Tab stop (accessibility rule 4): GTK would otherwise
    // walk Tab through every chat before the options and the Forward button.
    // Tab goes on to the options, else the Forward button while it is shown,
    // else round to the search; Shift+Tab goes back to the search. All held
    // weakly: the entry's handlers hold the picker, and the picker the list.
    focus::make_single_tab_stop(
        &list,
        {
            let entry = entry.downgrade();
            let option = option.map(|option| option.downgrade());
            let send = send_chosen.as_ref().map(|button| button.downgrade());
            move || {
                option
                    .as_ref()
                    .and_then(glib::WeakRef::upgrade)
                    .or_else(|| {
                        send.as_ref()
                            .and_then(glib::WeakRef::upgrade)
                            .filter(|button| button.is_visible())
                            .map(Cast::upcast)
                    })
                    .or_else(|| entry.upgrade().map(Cast::upcast))
            }
        },
        {
            let entry = entry.downgrade();
            move || entry.upgrade().map(Cast::upcast)
        },
    );
    focus::ignore_horizontal_arrows(&list);
    window.present();
    entry.grab_focus();
}

/// Ticks or unticks a chat, redraws its row and says how many are chosen.
fn toggle_chosen(picker: &Rc<Picker>, chat_id: ChatId) {
    let now_chosen = {
        let mut chosen = picker.chosen.borrow_mut();
        match chosen.iter().position(|id| *id == chat_id) {
            Some(index) => {
                chosen.remove(index);
                false
            }
            None => {
                chosen.push(chat_id);
                true
            }
        }
    };
    let count = picker.chosen.borrow().len();
    let index = picker
        .rows
        .borrow()
        .iter()
        .position(|row| *row == Some(chat_id));
    if let Some(row) = index.and_then(|index| picker.list.row_at_index(index as i32)) {
        set_checked(&row, now_chosen);
    }
    if let Some(button) = picker.send_chosen.borrow().as_ref() {
        button.set_visible(count > 0);
        button.set_label(&t!("forward-to-chosen", chats = count));
    }
    picker.announcer.announce(
        Class::Info,
        &if now_chosen {
            t!("forward-chat-ticked", chats = count)
        } else {
            t!("forward-chat-unticked", chats = count)
        },
    );
}

fn set_checked(row: &gtk::ListBoxRow, checked: bool) {
    row.update_state(&[gtk::accessible::State::Checked(if checked {
        gtk::AccessibleTristate::True
    } else {
        gtk::AccessibleTristate::False
    })]);
    if checked {
        row.add_css_class("checked");
    } else {
        row.remove_css_class("checked");
    }
}

/// Forwards the messages to every target, one after another, and says what
/// really went: all of it in one sentence, or how far it got and why not.
fn forward(
    session: Arc<Session>,
    announcer: Announcer,
    targets: Vec<(ChatId, Option<String>)>,
    from_chat_id: ChatId,
    ids: Vec<MessageId>,
    send_copy: bool,
    remove_caption: bool,
) {
    let count = ids.len();
    glib::spawn_future_local(async move {
        let chats = targets.len();
        let mut complete = 0;
        let mut first_problem: Option<String> = None;
        let mut only_title = None;
        // The chats that did not get everything, named so the user knows
        // where to try again.
        let mut failed: Vec<String> = Vec::new();
        for (chat_id, title) in targets {
            let name = title
                .as_deref()
                .map(tg_core::text::sanitize_spoken)
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| t!("forward-unnamed-chat"));
            match session
                .forward_messages(
                    chat_id,
                    None,
                    from_chat_id,
                    ids.clone(),
                    send_copy,
                    remove_caption,
                )
                .await
            {
                Ok(sent) if sent == count => {
                    complete += 1;
                    only_title = title;
                }
                // TDLib refuses single messages with a null in the answer,
                // not with an error: say what really went.
                Ok(sent) => {
                    tracing::warn!(
                        to_chat_id = chat_id,
                        from_chat_id,
                        count,
                        sent,
                        "some messages could not be forwarded"
                    );
                    failed.push(name.clone());
                    first_problem.get_or_insert_with(|| {
                        if sent == 0 {
                            t!("forward-none", count = count)
                        } else {
                            t!("forward-partial", sent = sent, count = count)
                        }
                    });
                }
                Err(error) => {
                    // The announcement carries the reason; the log keeps
                    // what is needed to find out why. Never the titles:
                    // those are the user's chats.
                    tracing::warn!(
                        %error,
                        to_chat_id = chat_id,
                        from_chat_id,
                        count,
                        "forwarding messages failed"
                    );
                    failed.push(name.clone());
                    first_problem
                        .get_or_insert_with(|| t!("forward-failed", error = error.to_string()));
                }
            }
        }
        match (first_problem, chats) {
            (None, 1) => announcer.announce(Class::Info, &forwarded(count, only_title.as_deref())),
            (None, _) => announcer.announce(
                Class::Info,
                &t!("forward-done-many", count = count, chats = chats),
            ),
            (Some(problem), 1) => announcer.announce(Class::Urgent, &problem),
            (Some(problem), _) => announcer.announce(
                Class::Urgent,
                &format!(
                    "{} {} {problem}",
                    t!("forward-done-some", done = complete, chats = chats),
                    t!("forward-failed-chats", names = failed.join(", "))
                ),
            ),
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
                // A check box to assistive technology where several chats
                // can be chosen; the role is fixed when the row is built.
                let widget_row = if picker.multiple {
                    gtk::ListBoxRow::builder()
                        .accessible_role(gtk::AccessibleRole::Checkbox)
                        .child(&label)
                        .build()
                } else {
                    gtk::ListBoxRow::builder().child(&label).build()
                };
                // One accessible node per row, like every other list here.
                widget_row.update_property(&[gtk::accessible::Property::Label(&title)]);
                if picker.multiple {
                    set_checked(&widget_row, picker.chosen.borrow().contains(&chat.id));
                }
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
