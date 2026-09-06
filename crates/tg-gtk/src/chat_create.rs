//! Creating a group or a channel.
//!
//! Unigram's `NewGroupPopup` / `NewChannelPopup` reshaped for the keyboard: a
//! window of labelled fields, a Create button that stays disabled until the
//! draft is valid, and a `Status` line naming the earliest problem — the same
//! contract the poll dialog keeps, and for the same reason. TDLib would
//! refuse a nameless chat only after the window had closed.
//!
//! Members are picked in a second window rather than inline. Unigram does the
//! same (`ChooseChatsPopup.PickUsersAsync`), and it keeps the create window a
//! short list of fields instead of a form wrapped around a contact list.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use tg_core::chat_admin::{self, NewChatKind};
use tg_core::secret::{self_destruct_index, self_destruct_options_for};
use tg_core::types::{ChatId, ChatKind, UserId};
use tg_core::Session;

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
    let title_text = tg_summary::new_chat_title(kind);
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
            "Enter a channel name."
        } else {
            "Enter a group name."
        })
        .xalign(0.0)
        .wrap(true)
        .build();
    status.set_accessible_role(gtk::AccessibleRole::Status);
    root.append(&status);

    let name = gtk::Entry::new();
    root.append(&labelled(
        tg_summary::chat_name_label(is_channel),
        &name,
        "",
    ));

    let description = gtk::Entry::new();
    root.append(&labelled(
        "Description",
        &description,
        "Optional. Shown to anyone who opens the chat's information.",
    ));

    // The auto-delete timer Unigram offers on the create form, from the same
    // list an existing chat uses so the two cannot drift apart.
    let ttl_options = self_destruct_options_for(&ChatKind::BasicGroup, 0);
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
        "Auto-delete messages",
        &ttl,
        "How long after sending a message is deleted for everyone.",
    ));

    // A channel is created empty and grows by invitation; a group can be
    // created with people already in it, which is what Unigram's flow does.
    let members: Rc<RefCell<Vec<UserId>>> = Rc::new(RefCell::new(Vec::new()));
    let members_button = gtk::Button::with_label("Choose members\u{2026}");
    if !is_channel {
        set_members_label(&members_button, 0);
        root.append(&members_button);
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
                pick_members(&session, &announcer, &window, chosen, move |picked| {
                    set_members_label(&button, picked.len());
                    *members.borrow_mut() = picked;
                });
            }
        });
    }

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label("Cancel");
    let create = gtk::Button::with_label("Create");
    create.add_css_class("suggested-action");
    create.set_sensitive(false);
    buttons.append(&cancel);
    buttons.append(&create);
    root.append(&buttons);
    window.set_child(Some(&root));

    // The Create button and the status line answer the same question, so they
    // are driven from the same pure check.
    let revalidate = {
        let name = name.downgrade();
        let create = create.downgrade();
        let status = status.downgrade();
        move || {
            let (Some(name), Some(create), Some(status)) =
                (name.upgrade(), create.upgrade(), status.upgrade())
            else {
                return;
            };
            let problem = chat_admin::title_problem(&name.text());
            create.set_sensitive(problem.is_none());
            status.set_label(match problem {
                Some(_) if is_channel => "Enter a channel name.",
                Some(_) => "Enter a group name.",
                None if is_channel => "Ready to create the channel.",
                None => "Ready to create the group.",
            });
        }
    };
    name.connect_changed({
        let revalidate = revalidate.clone();
        move |_| revalidate()
    });

    cancel.connect_clicked(glib::clone!(
        #[weak]
        window,
        move |_| window.close()
    ));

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
            let title = name.text().to_string();
            let about = description.text().to_string();
            let seconds = ttl_options
                .get(ttl.selected() as usize)
                .copied()
                .unwrap_or(0);
            let chosen = members.borrow().clone();
            button.set_sensitive(false);
            status.set_label("Creating\u{2026}");
            let session = Arc::clone(&session);
            let announcer = announcer.clone();
            let button = button.clone();
            let on_created = Rc::clone(&on_created);
            glib::spawn_future_local(async move {
                match session
                    .create_chat(kind, &title, &about, &chosen, seconds)
                    .await
                {
                    Ok(created) => {
                        announcer.announce(
                            Class::Info,
                            &tg_summary::chat_created_announcement(kind, title.trim()),
                        );
                        // Somebody's privacy settings can refuse the
                        // invitation; saying nothing would leave the user
                        // believing they had added them.
                        if !created.failed_to_add.is_empty() {
                            let names: Vec<String> = created
                                .failed_to_add
                                .iter()
                                .map(|id| {
                                    session
                                        .store
                                        .user(*id)
                                        .map(|user| user.full_name())
                                        .filter(|name| !name.trim().is_empty())
                                        .unwrap_or_else(|| format!("User {id}"))
                                })
                                .collect();
                            announcer.announce(
                                Class::Urgent,
                                &tg_summary::failed_to_add_members_message(&names),
                            );
                        }
                        if let Some(error) = &created.description_error {
                            announcer.announce(
                                Class::Urgent,
                                &format!("The description could not be set: {error}"),
                            );
                        }
                        window.close();
                        on_created(created.chat_id);
                    }
                    Err(error) => {
                        let message = format!("The chat could not be created: {error}");
                        status.set_label(&message);
                        announcer.announce(Class::Urgent, &message);
                        button.set_sensitive(true);
                    }
                }
            });
        }
    });

    wire_escape(&window);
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
    let label = match count {
        0 => "Members: none chosen".to_owned(),
        1 => "Members: 1 chosen".to_owned(),
        n => format!("Members: {n} chosen"),
    };
    button.set_label(&label);
    button.update_property(&[
        gtk::accessible::Property::Label(&label),
        gtk::accessible::Property::Description(
            "Opens the list of people you have talked with and your contacts. \
             A group can also be created with nobody in it.",
        ),
    ]);
}

/// The people list as check boxes: one accessible node per row, Space ticks
/// it, Enter is not overloaded.
///
/// The list is `tg_core::people::member_candidates` — conversations first,
/// then contacts — rather than the address book alone, because an account
/// with no contacts still has people it talks to.
pub(crate) fn pick_members(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    selected: Vec<UserId>,
    on_save: impl Fn(Vec<UserId>) + 'static,
) {
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let parent = parent.clone();
    glib::spawn_future_local(async move {
        let (candidates, contacts_error) = session.member_candidates().await;
        if let Some(error) = contacts_error {
            // The conversation list still stands, so this is a partial
            // failure, not an empty picker — say which.
            announcer.announce(
                Class::Urgent,
                &format!(
                    "Your contacts could not be loaded: {error}. \
                     People you have talked with are still listed."
                ),
            );
        }
        let window = gtk::Window::builder()
            .transient_for(&parent)
            .modal(true)
            .title("Choose members")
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
            .build();
        list.update_property(&[
            gtk::accessible::Property::Label("People"),
            gtk::accessible::Property::Description("Space adds or removes a person."),
        ]);
        let checks: Rc<RefCell<Vec<(UserId, gtk::CheckButton)>>> =
            Rc::new(RefCell::new(Vec::new()));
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
            root.append(&gtk::Label::new(Some(
                "There is nobody to add yet. The group can be created empty, \
                 and people can be added once you have talked with them.",
            )));
        }

        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        buttons.set_halign(gtk::Align::End);
        let cancel = gtk::Button::with_label("Cancel");
        let save = gtk::Button::with_label("Done");
        save.add_css_class("suggested-action");
        buttons.append(&cancel);
        buttons.append(&save);
        root.append(&buttons);
        window.set_child(Some(&root));

        cancel.connect_clicked(glib::clone!(
            #[weak]
            window,
            move |_| window.close()
        ));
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
        wire_escape(&window);
        window.present();
        if !focus::focus_list(&list) {
            save.grab_focus();
        }
    });
}

/// Escape closes the window, in the capture phase so it never reaches the
/// chat surface's own Escape ladder behind it.
pub(crate) fn wire_escape(window: &gtk::Window) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                window.close();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    ));
    window.add_controller(keys);
}
