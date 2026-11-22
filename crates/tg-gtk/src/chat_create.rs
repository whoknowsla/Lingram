//! Creating a group or a channel.
//!
//! Shaped for the keyboard: a window of labelled fields, a Create button that
//! stays disabled until the draft is valid, and a `Status` line naming the
//! earliest problem — the same contract the poll dialog keeps, and for the
//! same reason. TDLib would refuse a nameless chat only after the window had
//! closed.
//!
//! Members are picked in a second window rather than inline, which keeps the
//! create window a short list of fields instead of a form wrapped around a
//! contact list.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use tg_core::chat_admin::{self, NewChatKind};
use tg_core::secret::{self_destruct_index, self_destruct_options_for};
use tg_core::types::{ChatId, ChatKind, UserId};
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::focus;

/// Opens the create window. `on_created` receives the new chat once TDLib has
/// answered and the reducer has seen it, so the caller may open it directly.
pub fn present(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    kind: NewChatKind,
    on_created: impl Fn(ChatId) + 'static,
) {
    let is_channel = kind.is_channel();
    let title_text = &*tg_summary::new_chat_title(kind);
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(title_text)
        .default_width(480)
        .build();

    let root = gtk::Box::new(gtk::Orientation::Vertical, 10);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.set_margin_end(12);

    let heading = gtk::Label::builder()
        .label(title_text)
        .xalign(0.0)
        .wrap(true)
        .css_classes(["title-3"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    root.append(&heading);

    let status = gtk::Label::builder()
        .label(if is_channel {
            t!("chat-create-status-channel-name")
        } else {
            t!("chat-create-status-group-name")
        })
        .xalign(0.0)
        .wrap(true)
        .build();
    status.set_accessible_role(gtk::AccessibleRole::Status);
    root.append(&status);

    let name = gtk::Entry::new();
    root.append(&labelled(
        &tg_summary::chat_name_label(is_channel),
        &name,
        "",
    ));

    let description = gtk::Entry::new();
    root.append(&labelled(
        &t!("chat-create-description"),
        &description,
        &t!("chat-create-description-help"),
    ));

    // The auto-delete timer offered on the create form, from the same list
    // an existing chat uses so the two cannot drift apart — and asked
    // for the kind of chat this form makes: a group starts as a basic group,
    // a channel is a broadcast supergroup from the start.
    let ttl_kind = if is_channel {
        ChatKind::Supergroup { is_channel: true }
    } else {
        ChatKind::BasicGroup
    };
    let ttl_options = self_destruct_options_for(&ttl_kind, 0);
    let ttl_labels: Vec<String> = ttl_options
        .iter()
        .map(|seconds| tg_summary::self_destruct_timer_label(*seconds))
        .collect();
    let ttl_refs: Vec<&str> = ttl_labels.iter().map(String::as_str).collect();
    let ttl = gtk::DropDown::builder()
        .model(&gtk::StringList::new(&ttl_refs))
        .selected(self_destruct_index(&ttl_options, 0).unwrap_or(0) as u32)
        .build();
    root.append(&labelled(
        &t!("chat-create-auto-delete"),
        &ttl,
        &t!("chat-create-auto-delete-help"),
    ));

    // A channel is created empty and grows by invitation; a group can be
    // created with people already in it.
    let members: Rc<RefCell<Vec<UserId>>> = Rc::new(RefCell::new(Vec::new()));
    let members_button = gtk::Button::with_label(&t!("chat-create-choose-members"));
    if !is_channel {
        set_members_label(&members_button, 0);
        root.append(&members_button);
        let picking = Rc::new(Cell::new(false));
        members_button.connect_clicked({
            let session = Arc::clone(session);
            let announcer = announcer.clone();
            // Weak: the button lives inside this window, so a strong
            // reference here would keep both alive after it closes.
            let window = window.downgrade();
            let members = Rc::clone(&members);
            let button = members_button.downgrade();
            move |_| {
                let (Some(window), Some(button)) = (window.upgrade(), button.upgrade()) else {
                    return;
                };
                let chosen = members.borrow().clone();
                let members = Rc::clone(&members);
                pick_members(
                    &session,
                    &announcer,
                    &window,
                    chosen,
                    &picking,
                    move |picked| {
                        set_members_label(&button, picked.len());
                        *members.borrow_mut() = picked;
                    },
                );
            }
        });
    }

    // A group with topics is a forum from the start. A check box rather than
    // a third kind of chat in the menu: it is the same group, organised
    // differently, and its name and members are asked for the same way.
    let with_topics = gtk::CheckButton::with_label(&t!("chat-create-with-topics"));
    with_topics.update_property(&[gtk::accessible::Property::Description(&t!(
        "chat-create-with-topics-help"
    ))]);
    if !is_channel {
        root.append(&with_topics);
    }

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label(&t!("common-cancel"));
    let create = gtk::Button::with_label(&t!("common-create"));
    create.add_css_class("suggested-action");
    create.set_sensitive(false);
    buttons.append(&cancel);
    buttons.append(&create);
    root.append(&buttons);
    window.set_child(Some(&root));

    // Set from the click on Create until TDLib answers. While it is, an edit
    // to the name must not turn Create back on, or replace "Creating…" — a
    // second click would make a second chat.
    let creating = Rc::new(Cell::new(false));

    // The Create button and the status line answer the same question, so they
    // are driven from the same pure check.
    let revalidate = {
        let name = name.downgrade();
        let create = create.downgrade();
        let status = status.downgrade();
        let creating = Rc::clone(&creating);
        move || {
            let (Some(name), Some(create), Some(status)) =
                (name.upgrade(), create.upgrade(), status.upgrade())
            else {
                return;
            };
            if creating.get() {
                return;
            }
            let problem = chat_admin::title_problem(&name.text());
            create.set_sensitive(problem.is_none());
            status.set_label(&match problem {
                Some(chat_admin::TitleProblem::TooLong) => t!(
                    "chat-create-status-name-too-long",
                    max = chat_admin::TITLE_MAX_LENGTH
                ),
                Some(chat_admin::TitleProblem::Empty) if is_channel => {
                    t!("chat-create-status-channel-name")
                }
                Some(chat_admin::TitleProblem::Empty) => t!("chat-create-status-group-name"),
                None if is_channel => t!("chat-create-status-channel-ready"),
                None => t!("chat-create-status-group-ready"),
            });
        }
    };
    name.connect_changed({
        let revalidate = revalidate.clone();
        move |_| revalidate()
    });

    crate::widgets::close_on_click(&cancel, &window);

    let on_created = Rc::new(on_created);
    create.connect_clicked({
        let session = Arc::clone(session);
        let announcer = announcer.clone();
        let window = window.downgrade();
        let name = name.downgrade();
        let description = description.downgrade();
        let ttl = ttl.downgrade();
        let status = status.downgrade();
        let members = Rc::clone(&members);
        let on_created = Rc::clone(&on_created);
        let ttl_options = ttl_options.clone();
        let creating = Rc::clone(&creating);
        let with_topics = with_topics.downgrade();
        move |button| {
            let (Some(window), Some(name), Some(description), Some(ttl), Some(status)) = (
                window.upgrade(),
                name.upgrade(),
                description.upgrade(),
                ttl.upgrade(),
                status.upgrade(),
            ) else {
                return;
            };
            if creating.replace(true) {
                return;
            }
            let kind = if kind.is_channel() {
                kind
            } else {
                NewChatKind::group(with_topics.upgrade().is_some_and(|check| check.is_active()))
            };
            let title = name.text().to_string();
            let about = description.text().to_string();
            let seconds = ttl_options
                .get(ttl.selected() as usize)
                .copied()
                .unwrap_or(0);
            let chosen = members.borrow().clone();
            // Create stays sensitive while the request is out: `creating`
            // already refuses a second chat, and an insensitive button would
            // drop the focus that is on it, so a failure would leave the
            // keyboard nowhere in the form (invariant 65).
            status.set_label(&t!("chat-create-creating"));
            let session = Arc::clone(&session);
            let announcer = announcer.clone();
            let on_created = Rc::clone(&on_created);
            let creating = Rc::clone(&creating);
            let button = button.clone();
            glib::spawn_future_local(async move {
                let result = session
                    .create_chat(kind, &title, &about, &chosen, seconds)
                    .await;
                // Escape or Cancel while the request was out closes the
                // window, not the request: TDLib cannot take a chat back.
                let dismissed = !window.is_visible();
                match result {
                    Ok(created) => {
                        let mut sentences =
                            vec![tg_summary::chat_created_announcement(kind, title.trim())];
                        let name_of = |id: UserId| {
                            session
                                .store
                                .user(id)
                                .map(|user| user.full_name())
                                .filter(|name| !name.trim().is_empty())
                                .unwrap_or_else(|| {
                                    t!("chat-create-user-fallback", id = id.to_string())
                                })
                        };
                        // Somebody's privacy settings can refuse the
                        // invitation; saying nothing would leave the user
                        // believing they had added them.
                        if !created.failed_to_add.is_empty() {
                            let names: Vec<String> = created
                                .failed_to_add
                                .iter()
                                .map(|id| name_of(*id))
                                .collect();
                            sentences.push(tg_summary::failed_to_add_members_message(&names));
                        }
                        // A group with topics adds its people after it
                        // exists, and says who joined and why anyone did not.
                        if !created.refused.is_empty() {
                            let refused: Vec<(String, tg_core::moderation::AddMemberRefusal)> =
                                created
                                    .refused
                                    .iter()
                                    .map(|(id, refusal)| (name_of(*id), refusal.clone()))
                                    .collect();
                            sentences.push(tg_summary::add_members_result(
                                chosen.len().saturating_sub(refused.len()),
                                &refused,
                                false,
                            ));
                        }
                        if let Some(error) = &created.description_error {
                            sentences.push(t!(
                                "chat-create-description-failed",
                                error = error.to_string()
                            ));
                        }
                        // The outcome and what went wrong with it are one
                        // answer, said once — Urgent when any part of it is
                        // a warning, so the quiet tier still hears it.
                        let class = if sentences.len() > 1 {
                            Class::Urgent
                        } else {
                            Class::Info
                        };
                        // Closed before anything is said: announced from
                        // this window, the outcome would go with it.
                        window.close();
                        announcer.announce(class, &sentences.join(". "));
                        // A dialog the user dismissed while waiting does not
                        // then open the chat and pull focus after them. They
                        // have been told it exists.
                        if !dismissed {
                            on_created(created.chat_id);
                        }
                    }
                    Err(error) => {
                        let message = t!("chat-create-failed", error = error.to_string());
                        creating.set(false);
                        if !dismissed {
                            status.set_label(&message);
                            // Create stays only for a name that is still
                            // valid; it may have been edited meanwhile, from
                            // the name field, where the keyboard then is.
                            button.set_sensitive(chat_admin::title_problem(&name.text()).is_none());
                        }
                        announcer.announce(Class::Urgent, &message);
                    }
                }
            });
        }
    });

    focus::wire_escape(&window);
    // Announcements while this window is on screen have to come *from* it, or
    // they are emitted in the window the user just left.
    announcer.add_root(&window);
    window.present();
    name.grab_focus();
    revalidate();
}

/// A field with a real label widget beside it.
///
/// The relation rather than a `Label` property, because an entry and a
/// drop-down both rename themselves from their own contents; a name set as a
/// property would not survive the first keystroke.
pub(crate) fn labelled(text: &str, widget: &impl IsA<gtk::Widget>, description: &str) -> gtk::Box {
    let label = gtk::Label::builder().label(text).xalign(0.0).build();
    let row = gtk::Box::new(gtk::Orientation::Vertical, 4);
    row.append(&label);
    row.append(widget);
    let widget = widget.as_ref();
    widget.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
    if !description.is_empty() {
        widget.update_property(&[gtk::accessible::Property::Description(description)]);
    }
    row
}

fn set_members_label(button: &gtk::Button, count: usize) {
    let label = t!("chat-create-members-chosen", count = count);
    button.set_label(&label);
    button.update_property(&[
        gtk::accessible::Property::Label(&label),
        gtk::accessible::Property::Description(&t!("chat-create-members-help")),
    ]);
}

/// The people list as check boxes: one accessible node per row, Space ticks
/// it, Enter is not overloaded.
///
/// The list is `tg_core::people::member_candidates` — conversations first,
/// then contacts — rather than the address book alone, because an account
/// with no contacts still has people it talks to.
///
/// `picking` is the caller's, and is set from the click until the picker
/// closes. The window is modal, but it can only appear once the candidates
/// have loaded; until then every click would start another picker, each
/// seeded with the choice as it stood, and whichever was saved last would
/// silently drop the people chosen in the others.
pub(crate) fn pick_members(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    selected: Vec<UserId>,
    picking: &Rc<Cell<bool>>,
    on_save: impl Fn(Vec<UserId>) + 'static,
) {
    if picking.replace(true) {
        return;
    }
    let picking = Rc::clone(picking);
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let parent = parent.clone();
    glib::spawn_future_local(async move {
        let (candidates, contacts_error) = session.member_candidates().await;
        // The window it was asked from has gone while the list loaded.
        if !parent.is_visible() {
            picking.set(false);
            return;
        }
        if let Some(error) = contacts_error {
            // The conversation list still stands, so this is a partial
            // failure, not an empty picker — say which.
            announcer.announce(
                Class::Urgent,
                &t!("chat-create-contacts-failed", error = error.to_string()),
            );
        }
        let window = gtk::Window::builder()
            .transient_for(&parent)
            .modal(true)
            .title(t!("chat-create-choose-members-title"))
            .default_width(420)
            .default_height(520)
            .build();
        let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
        root.set_margin_top(12);
        root.set_margin_bottom(12);
        root.set_margin_start(12);
        root.set_margin_end(12);

        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["card-list"])
            .build();
        list.update_property(&[
            gtk::accessible::Property::Label(&t!("chat-create-people")),
            gtk::accessible::Property::Description(&t!("chat-create-people-help")),
        ]);
        // A set, because the candidates can run to thousands — every private
        // chat and the whole address book — and each one is looked up here.
        let selected: std::collections::HashSet<UserId> = selected.into_iter().collect();
        let checks: Rc<RefCell<Vec<(UserId, gtk::CheckButton)>>> =
            Rc::new(RefCell::new(Vec::with_capacity(candidates.len())));
        for candidate in &candidates {
            // The check box is the row's only node, so its label has to carry
            // everything that tells two people apart.
            let label = candidate.label();
            let check = gtk::CheckButton::builder()
                .label(&label)
                .active(selected.contains(&candidate.user_id))
                .build();
            let row = gtk::ListBoxRow::builder()
                .child(&check)
                .activatable(false)
                .build();
            list.append(&row);
            checks.borrow_mut().push((candidate.user_id, check));
        }
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&list)
            .vexpand(true)
            .build();
        root.append(&scroller);
        if candidates.is_empty() {
            root.append(&gtk::Label::new(Some(&t!("chat-create-nobody"))));
        }

        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        buttons.set_halign(gtk::Align::End);
        let cancel = gtk::Button::with_label(&t!("common-cancel"));
        let save = gtk::Button::with_label(&t!("common-done"));
        save.add_css_class("suggested-action");
        buttons.append(&cancel);
        buttons.append(&save);
        root.append(&buttons);
        window.set_child(Some(&root));

        crate::widgets::close_on_click(&cancel, &window);
        save.connect_clicked(glib::clone!(
            #[weak]
            window,
            #[strong]
            checks,
            move |_| {
                let chosen: Vec<UserId> = checks
                    .borrow()
                    .iter()
                    .filter(|(_, check)| check.is_active())
                    .map(|(id, _)| *id)
                    .collect();
                window.close();
                on_save(chosen);
            }
        ));

        focus::ignore_horizontal_arrows(&list);
        // A list is one tab stop. Every contact is a focusable `CheckButton`
        // inside its row, so without this Tab walks the whole address book
        // instead of leaving the list for Done. Arrows still move within it,
        // Space still ticks.
        focus::make_single_tab_stop(
            &list,
            {
                let cancel = cancel.clone();
                move || Some(cancel.clone().upcast())
            },
            {
                let save = save.clone();
                move || Some(save.clone().upcast())
            },
        );
        focus::wire_escape(&window);
        // Every way out — Done, Cancel, Escape, the window's own close —
        // passes through here.
        window.connect_close_request(move |_| {
            picking.set(false);
            glib::Propagation::Proceed
        });
        window.present();
        // Nobody to choose: Done, not the empty list, whose arrows would
        // find no row.
        if !focus::focus_list_row(&list) {
            save.grab_focus();
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn members_button_counts_the_chosen() {
        assert_eq!(
            tg_i18n::t!("chat-create-members-chosen", count = 0usize),
            "Members: none chosen"
        );
        assert_eq!(
            tg_i18n::t!("chat-create-members-chosen", count = 1usize),
            "Members: 1 chosen"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                tg_i18n::t!("chat-create-members-chosen", count = 0usize),
                "Üyeler: kimse seçilmedi"
            );
            assert_eq!(
                tg_i18n::t!("chat-create-members-chosen", count = 3usize),
                "Üyeler: 3 kişi seçildi"
            );
        });
    }
}
