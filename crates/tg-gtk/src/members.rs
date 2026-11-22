//! The profile's Members tab: the lists, and what a moderator may do from
//! them.
//!
//! There is one list with a chooser rather than four separate pages
//! (Members, Administrators, Restricted, Removed). It is the same decision the
//! Media tab already made here and for the same reason: a stable list of tabs
//! whose *value* changes is one thing to learn, where a tab strip that grows
//! and shrinks with the account's rights is a different shape every time.
//!
//! Three rules follow from that, and from the keyboard.
//!
//! - **The chooser is generation-stamped.** A `GtkDropDown` changes its value
//!   as the arrows pass through it, so reaching "Removed" really does load
//!   Administrators and Restricted on the way; a slow answer for a list the
//!   user has left must not overwrite the one on screen.
//! - **A list the server refuses is not offered.** `MemberFilter::available`
//!   gates Restricted and Removed on `can_restrict_members`, because TDLib
//!   refuses those filters outright without it.
//! - **The member menu is the pure layer's**, so what the menu offers and
//!   what the editors accept cannot drift.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use tg_core::moderation::{self, MemberAction, MemberFilter};
use tg_core::types::{Chat, ChatId, ChatMemberEntry, ChatMemberStatus, MessageSender};
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::member_edit::ChatFacts;
use crate::menu::{Anchor, MenuItem};
use crate::{focus, member_edit, menu};

/// How many members one request asks for.
const PAGE: i64 = 50;
/// The cap the profile's other paged list uses, for the same reason: the
/// accessibility tree stays bounded.
const MAX_ROWS: usize = 500;

enum Row {
    Member(Box<ChatMemberEntry>),
    More,
}

/// The tab's state, owned by the `reveal` closure `build` returns — which the
/// profile window's tab stack keeps for as long as it lives.
///
/// Nothing the window holds may hold this strongly, and this holds the
/// window only weakly: the stack is inside the window, so a strong reference
/// either way round is a cycle that keeps the whole profile window, and every
/// member row loaded into it, alive after it closes. Every handler on one of
/// the tab's own widgets therefore reaches the controller through a `Weak`.
struct Controller {
    session: Arc<Session>,
    announcer: Announcer,
    window: glib::WeakRef<gtk::Window>,
    chat_id: ChatId,
    is_channel: bool,
    list: gtk::ListBox,
    status: gtk::Label,
    rows: RefCell<Vec<Row>>,
    more_row: RefCell<Option<gtk::ListBoxRow>>,
    filters: Vec<MemberFilter>,
    filter: Cell<usize>,
    /// Stamped on every load so a slow answer for a filter the user has left
    /// is dropped rather than drawn.
    generation: Cell<u64>,
    loaded: Cell<i64>,
    loading: Cell<bool>,
    /// A load asked for while another was in flight; the one in the air
    /// starts it when it lands, because it cannot be cancelled.
    pending: Cell<bool>,
    /// Where the keyboard goes once the page in flight is drawn. Both reasons
    /// to load take away the row the user is standing on — "Load more" removes
    /// itself, a reload after an editor removes every row — and focus left on
    /// a removed row is focus nowhere.
    resume: RefCell<Option<Resume>>,
    /// The add-people picker is loading or open (`chat_create::pick_members`).
    picking: Rc<Cell<bool>>,
    on_open_chat: Rc<dyn Fn(ChatId)>,
}

/// Where focus continues after a load.
enum Resume {
    /// The first row the page added: reading goes on where "Load more" was.
    At(usize),
    /// The person who was acted on, wherever the reload put them; failing
    /// that, the row that took their place.
    Member {
        member_id: MessageSender,
        index: usize,
    },
}

impl Controller {
    fn filter(&self) -> MemberFilter {
        self.filters
            .get(self.filter.get())
            .copied()
            .unwrap_or(MemberFilter::Recent)
    }

    fn facts(&self) -> Option<ChatFacts> {
        chat_facts(&self.session, self.chat_id)
    }
}

/// The chat facts every decision and every editor needs, re-read from the
/// store rather than captured: an account promoted or demoted while a window
/// is open must not keep the menu it had.
pub(crate) fn chat_facts(session: &Session, chat_id: ChatId) -> Option<ChatFacts> {
    let chat = session.store.chat(chat_id)?;
    Some(ChatFacts {
        chat_id,
        kind: chat.kind,
        title: chat.title.clone(),
        // The topic-management right exists only in a forum, so the rights
        // editor asks the supergroup rather than assuming.
        is_forum: session
            .store
            .supergroup(chat.supergroup_id)
            .is_some_and(|group| group.is_forum),
        permissions: chat.permissions,
        my_status: session
            .store
            .member_status(&chat)
            .unwrap_or(ChatMemberStatus::Member),
    })
}

/// What this account may do about `member`, as menu lines: the pure
/// `moderation::member_menu`, so every surface that offers it offers the
/// same and the editors accept what it offers.
pub(crate) fn member_menu_lines(
    session: &Session,
    facts: &ChatFacts,
    member: &ChatMemberEntry,
) -> Vec<menu::MenuLine> {
    let context = facts.member_context(session.store.my_id(), member, member.status);
    let is_channel = facts.kind.is_channel();
    menu::lines(&moderation::member_menu(&context), |action| MenuItem {
        id: action.id().to_owned(),
        label: action.label(is_channel).to_owned(),
        accelerator: None,
    })
}

/// Carries out one of [`member_menu_lines`]' entries. The editors open over
/// `window`; `after` runs once an editor has closed, and `open_chat` opens
/// the member's private chat.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_member_menu_action(
    session: &Arc<Session>,
    announcer: &Announcer,
    window: &gtk::Window,
    id: &str,
    member: &ChatMemberEntry,
    facts: ChatFacts,
    after: Rc<dyn Fn()>,
    open_chat: impl FnOnce(&ChatMemberEntry) + 'static,
) {
    match id {
        _ if id == MemberAction::OpenChat.id() => open_chat(member),
        _ if id == (MemberAction::Promote { editing: false }).id() => {
            member_edit::present_admin(session, announcer, window, facts, member.clone(), after)
        }
        _ if id == (MemberAction::Restrict { editing: false }).id() => {
            member_edit::present_restriction(
                session,
                announcer,
                window,
                facts,
                member.clone(),
                after,
            )
        }
        _ if id == MemberAction::Remove.id() => {
            member_edit::confirm_removal(session, announcer, window, facts, member.clone(), after)
        }
        _ if id == MemberAction::Reinstate.id() => {
            member_edit::reinstate(session, announcer, facts, member.clone(), after)
        }
        other => tracing::debug!(action = other, "unhandled member action"),
    }
}

/// Builds the tab. `on_open_chat` opens a conversation with a member, which
/// only the shell can do.
#[allow(clippy::too_many_arguments)]
pub fn build(
    session: &Arc<Session>,
    announcer: &Announcer,
    switcher: &adw::ViewSwitcher,
    close: &gtk::Button,
    window: &gtk::Window,
    chat: &Chat,
    on_open_chat: Rc<dyn Fn(ChatId)>,
) -> (gtk::Widget, Rc<dyn Fn()>) {
    let is_channel = chat.kind.is_channel();
    let my_status = session
        .store
        .member_status(chat)
        .unwrap_or(ChatMemberStatus::Member);
    let filters = MemberFilter::available(&chat.kind, my_status.rights().can_restrict_members);

    let page = gtk::Box::new(gtk::Orientation::Vertical, 8);

    // The chooser exists only where there is more than one list to choose
    // between; a drop-down with one entry is a tab stop that does nothing.
    let chooser = (filters.len() > 1).then(|| {
        let label = gtk::Label::builder()
            .label(t!("members-show"))
            .xalign(0.0)
            .build();
        let names: Vec<String> = filters
            .iter()
            .map(|filter| tg_summary::member_filter_label(*filter, is_channel))
            .collect();
        let drop_down =
            gtk::DropDown::from_strings(&names.iter().map(String::as_str).collect::<Vec<_>>());
        // A `GtkDropDown` renames itself after its selection, so the name
        // comes from the relation to a real label.
        drop_down.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.append(&label);
        row.append(&drop_down);
        page.append(&row);
        drop_down
    });

    let status = gtk::Label::builder()
        .label(t!("common-loading"))
        .xalign(0.0)
        .wrap(true)
        .build();
    status.set_accessible_role(gtk::AccessibleRole::Status);
    page.append(&status);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["card-list"])
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label(&if is_channel {
            t!("members-list-subscribers")
        } else {
            t!("members-list-members")
        }),
        gtk::accessible::Property::Description(&t!("members-list-help")),
    ]);
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .vexpand(true)
        .build();
    page.append(&scroller);

    // Adding people needs the right to invite them, and a channel calls them
    // subscribers.
    let add = gtk::Button::builder()
        .label(if is_channel {
            t!("members-add-subscribers")
        } else {
            t!("members-add-members")
        })
        .halign(gtk::Align::End)
        .visible(my_status.rights().can_invite_users)
        .build();
    page.append(&add);

    let controller = Rc::new(Controller {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        window: window.downgrade(),
        chat_id: chat.id,
        is_channel,
        list: list.clone(),
        status,
        rows: RefCell::new(Vec::new()),
        more_row: RefCell::new(None),
        filters,
        filter: Cell::new(0),
        generation: Cell::new(0),
        loaded: Cell::new(0),
        loading: Cell::new(false),
        pending: Cell::new(false),
        resume: RefCell::new(None),
        picking: Rc::new(Cell::new(false)),
        on_open_chat,
    });

    // Weak, like the controller: the switcher holds the stack this list is
    // in, so a strong one here would be a cycle through the window.
    focus::make_single_tab_stop(
        &list,
        {
            let add = add.downgrade();
            let close = close.downgrade();
            move || match add.upgrade() {
                Some(add) if add.is_visible() => Some(add.upcast()),
                _ => close.upgrade().map(|close| close.upcast()),
            }
        },
        {
            let switcher = switcher.downgrade();
            let chooser = chooser.as_ref().map(|drop_down| drop_down.downgrade());
            move || match &chooser {
                Some(drop_down) => drop_down.upgrade().map(|drop_down| drop_down.upcast()),
                None => switcher.upgrade().map(|switcher| switcher.upcast()),
            }
        },
    );
    focus::ignore_horizontal_arrows(&list);

    if let Some(drop_down) = &chooser {
        let controller = Rc::downgrade(&controller);
        drop_down.connect_selected_notify(move |drop_down| {
            let Some(controller) = controller.upgrade() else {
                return;
            };
            let index = drop_down.selected() as usize;
            if controller.filter.replace(index) == index {
                return;
            }
            // The user is on the chooser, arrowing through lists. A place to
            // return to that a "Load more" left on the old list would pull
            // focus off it the moment the new list landed.
            controller.resume.replace(None);
            reload(&controller);
        });
    }

    list.connect_row_activated({
        let controller = Rc::downgrade(&controller);
        move |list, row| {
            let Some(controller) = controller.upgrade() else {
                return;
            };
            let index = row.index().max(0) as usize;
            // The borrow is released before anything is done about it: the
            // load path writes to the same `RefCell`.
            enum Activation {
                Copy(String),
                More,
                None,
            }
            let activation = {
                let rows = controller.rows.borrow();
                match rows.get(index) {
                    Some(Row::More) => Activation::More,
                    Some(Row::Member(member)) if !member.username.is_empty() => {
                        Activation::Copy(format!("@{}", member.username.trim_start_matches('@')))
                    }
                    _ => Activation::None,
                }
            };
            match activation {
                Activation::Copy(text) => {
                    list.clipboard().set_text(&text);
                    controller
                        .announcer
                        .announce(Class::Info, &t!("members-username-copied"));
                }
                Activation::More => {
                    *controller.resume.borrow_mut() = Some(Resume::At(index));
                    load(&controller);
                }
                Activation::None => {}
            }
        }
    });

    wire_context_menu(&controller);

    add.connect_clicked({
        let controller = Rc::downgrade(&controller);
        let close = close.downgrade();
        move |add| {
            let Some(controller) = controller.upgrade() else {
                return;
            };
            // The button was shown for the standing this account had when
            // the window opened. It may have been demoted since; the store
            // says what holds now, as `facts` does for the member menu. A
            // chat the store cannot read says nothing new, and leaves the
            // decision to the server, whose refusals are named per person.
            let may_invite = controller
                .facts()
                .is_none_or(|facts| facts.my_status.rights().can_invite_users);
            if !may_invite {
                // Focus moves before the button hides, so it is never left on
                // a hidden widget: back to a row of the list the user came
                // from, or on to Close when the list has none.
                if controller.list.row_at_index(0).is_some() {
                    focus::focus_list(&controller.list);
                } else if let Some(close) = close.upgrade() {
                    close.grab_focus();
                }
                add.set_visible(false);
                controller.announcer.announce(
                    Class::Info,
                    &if controller.is_channel {
                        t!("members-add-subscribers-not-allowed")
                    } else {
                        t!("members-add-members-not-allowed")
                    },
                );
                return;
            }
            add_members(&controller);
        }
    });

    // Loaded when the tab is first reached, not when the window opens. The
    // one strong reference to the controller: see `Controller`.
    let started = Cell::new(false);
    let reveal: Rc<dyn Fn()> = Rc::new({
        let controller = Rc::clone(&controller);
        move || {
            if !started.replace(true) {
                load(&controller);
            }
        }
    });
    (page.upcast(), reveal)
}

/// Empties the list and starts the chosen one from the top.
fn reload(controller: &Rc<Controller>) {
    controller.loaded.set(0);
    controller.rows.borrow_mut().clear();
    controller.more_row.replace(None);
    while let Some(row) = controller.list.first_child() {
        controller.list.remove(&row);
    }
    controller.status.set_label(&t!("common-loading"));
    load(controller);
}

fn load(controller: &Rc<Controller>) {
    // The generation moves *first*. Bumping it after the busy check would
    // leave a request already in flight current, and its answer would fill
    // the list with members of the filter the user has just left.
    let generation = controller.generation.get() + 1;
    controller.generation.set(generation);
    if controller.loading.get() {
        controller.pending.set(true);
        return;
    }
    controller.loading.set(true);
    let filter = controller.filter();
    let offset = controller.loaded.get();
    let controller = Rc::clone(controller);
    glib::spawn_future_local(async move {
        let result = controller
            .session
            .chat_members(controller.chat_id, filter, "", offset, PAGE)
            .await;
        controller.loading.set(false);
        // The user has moved on: this answer describes a list nobody is
        // looking at, and drawing it would replace the one they are.
        if controller.generation.get() != generation {
            if controller.pending.replace(false) {
                load(&controller);
            }
            return;
        }
        controller.pending.set(false);
        let page = match result {
            Ok(page) => page,
            Err(error) => {
                // The place to return to belonged to this load. Kept, it
                // would move focus when some later, unrelated load landed —
                // a filter chosen from the drop-down, say.
                controller.resume.replace(None);
                tracing::warn!(%error, "loading chat members failed");
                controller.status.set_label(&t!("members-load-failed"));
                controller.announcer.announce(
                    Class::Urgent,
                    &t!("members-load-failed-detail", error = error.to_string()),
                );
                // "Load more" stays where it was and asks again. A first
                // page, or the reload after an editor, has no such row, and
                // the tab loads only once: without one the list could not be
                // asked again short of reopening the window, so it offers one.
                if controller.more_row.borrow().is_none() {
                    let again = t!("common-try-again");
                    let row =
                        crate::widgets::append_labelled_row(&controller.list, &again, &again, true);
                    *controller.more_row.borrow_mut() = Some(row);
                    controller.rows.borrow_mut().push(Row::More);
                }
                return;
            }
        };
        // The trailing "Load more" row is dropped only once there is a page
        // to put after it: removing it before the answer arrives strands the
        // list on a transient failure. Taken out of its cell first: removing
        // a row emits selection and focus signals, and the borrow must not
        // still be held when they run.
        let stale_more = controller.more_row.borrow_mut().take();
        if let Some(row) = stale_more {
            controller.list.remove(&row);
            controller.rows.borrow_mut().pop();
        }
        for member in &page.members {
            append_member(&controller, member);
        }
        controller.loaded.set(offset + page.members.len() as i64);
        let shown = controller.loaded.get() as usize;
        let capped = shown >= MAX_ROWS;
        if page.has_more && !capped {
            let more = t!("members-load-more");
            let row = crate::widgets::append_labelled_row(&controller.list, &more, &more, true);
            *controller.more_row.borrow_mut() = Some(row);
            controller.rows.borrow_mut().push(Row::More);
        }
        resume_focus(&controller);
        controller.status.set_label(&list_summary(
            controller.filter(),
            controller.is_channel,
            shown,
            page.total_count,
            capped && page.has_more,
        ));
    });
}

/// Puts focus where the load that just landed was asked to leave it.
fn resume_focus(controller: &Rc<Controller>) {
    let Some(resume) = controller.resume.borrow_mut().take() else {
        return;
    };
    let index = match resume {
        Resume::At(index) => index,
        Resume::Member { member_id, index } => controller
            .rows
            .borrow()
            .iter()
            .position(|row| matches!(row, Row::Member(member) if member.member_id == member_id))
            .unwrap_or(index),
    };
    let count = controller.rows.borrow().len();
    if count == 0 {
        return;
    }
    if let Some(row) = controller.list.row_at_index(index.min(count - 1) as i32) {
        row.grab_focus();
    }
}

/// The status line under the list. Each list has whole sentences of its own,
/// never its name lowercased into a shared one: a list's name and the
/// sentence that counts it do not decline alike in every language.
fn list_summary(
    filter: MemberFilter,
    is_channel: bool,
    shown: usize,
    total: i64,
    truncated: bool,
) -> String {
    let base = match filter {
        MemberFilter::Recent => tg_summary::chat_member_summary(shown, total, is_channel),
        // The other three lists are small and named, so the count alone reads
        // better than the members wording.
        MemberFilter::Administrators => t!("members-summary-administrators", count = shown),
        MemberFilter::Restricted => t!("members-summary-restricted", count = shown),
        MemberFilter::Banned => t!("members-summary-removed", count = shown),
    };
    if truncated {
        t!("members-list-truncated", summary = base)
    } else {
        base
    }
}

fn append_member(controller: &Rc<Controller>, member: &ChatMemberEntry) {
    let mut narration = tg_summary::chat_member_label(member);
    if !member.tag.trim().is_empty() {
        narration.push_str(", ");
        narration.push_str(&t!("members-row-titled", tag = member.tag.trim()));
    }
    let spoken = if member.username.is_empty() {
        narration.clone()
    } else {
        format!("{narration}, {}", t!("members-row-copy-hint"))
    };
    // Enter copies the username, and does nothing for a member without one:
    // that row is a fact whose actions are in its menu (invariant 94).
    crate::widgets::append_labelled_row(
        &controller.list,
        &narration,
        &spoken,
        !member.username.is_empty(),
    );
    controller
        .rows
        .borrow_mut()
        .push(Row::Member(Box::new(member.clone())));
}

/// One accessible node per row: the row carries the whole sentence and the
/// label inside it is decoration.
fn wire_context_menu(controller: &Rc<Controller>) {
    menu::wire_list_context_menu(&controller.list, {
        let controller = Rc::downgrade(controller);
        move |point| {
            if let Some(controller) = controller.upgrade() {
                open_member_menu(&controller, point);
            }
        }
    });
}

fn focused_member(controller: &Rc<Controller>) -> Option<(gtk::ListBoxRow, ChatMemberEntry)> {
    let row = controller
        .list
        .focus_child()
        .and_downcast::<gtk::ListBoxRow>()
        .or_else(|| controller.list.selected_row())?;
    let index = row.index().max(0) as usize;
    let rows = controller.rows.borrow();
    match rows.get(index) {
        Some(Row::Member(member)) => Some((row.clone(), (**member).clone())),
        _ => None,
    }
}

fn open_member_menu(controller: &Rc<Controller>, point: Option<(f64, f64)>) {
    let Some((row, member)) = focused_member(controller) else {
        return;
    };
    let Some(facts) = controller.facts() else {
        return;
    };
    let lines = member_menu_lines(&controller.session, &facts, &member);
    if lines.is_empty() {
        // Nothing this account may do about this person. Saying so is better
        // than a menu key that appears broken.
        controller.announcer.announce(
            Class::Info,
            &t!("members-nothing-to-do", name = member.name.as_str()),
        );
        return;
    }
    let anchor = match point {
        Some((x, y)) => Anchor::Point(x, y),
        None => Anchor::Widget(row.upcast_ref()),
    };
    // Weak: the menu is parented to the list.
    let acting = Rc::downgrade(controller);
    let closing = Rc::downgrade(controller);
    let member_for_action = member.clone();
    menu::present(
        &controller.list,
        anchor,
        lines,
        &t!("members-menu-title", name = member.name.as_str()),
        move |id| {
            if let Some(acting) = acting.upgrade() {
                run_member_action(&acting, id, &member_for_action, facts.clone());
            }
        },
        move || {
            let Some(closing) = closing.upgrade() else {
                return;
            };
            if let Some(row) = closing.list.focus_child().and_downcast::<gtk::ListBoxRow>() {
                row.grab_focus();
            } else {
                focus::focus_list(&closing.list);
            }
        },
    );
}

fn run_member_action(
    controller: &Rc<Controller>,
    id: &str,
    member: &ChatMemberEntry,
    facts: ChatFacts,
) {
    // The editors are the profile window's children; without it there is
    // nothing to hang them off, and nobody to show them to.
    let Some(window) = controller.window.upgrade() else {
        return;
    };
    // Every editor reloads the list when it closes: a promotion, a
    // restriction and a removal all change the row that was acted on, and
    // nothing else would redraw it. Weak, so an editor outliving the profile
    // window does not keep its list.
    let after: Rc<dyn Fn()> = Rc::new({
        let resume_at = controller
            .rows
            .borrow()
            .iter()
            .position(
                |row| matches!(row, Row::Member(entry) if entry.member_id == member.member_id),
            )
            .unwrap_or(0);
        let controller = Rc::downgrade(controller);
        let member_id = member.member_id;
        move || {
            let Some(controller) = controller.upgrade() else {
                return;
            };
            *controller.resume.borrow_mut() = Some(Resume::Member {
                member_id,
                index: resume_at,
            });
            reload(&controller);
        }
    });
    let opening = Rc::clone(controller);
    run_member_menu_action(
        &controller.session,
        &controller.announcer,
        &window,
        id,
        member,
        facts,
        after,
        move |member| {
            let closing = opening.window.clone();
            let (session, announcer) = (Arc::clone(&opening.session), opening.announcer.clone());
            open_member_chat(
                &session,
                &announcer,
                member,
                Rc::new(move |chat_id| {
                    if let Some(window) = closing.upgrade() {
                        window.close();
                    }
                    (opening.on_open_chat)(chat_id);
                }),
            )
        },
    );
}

/// Opens a member's private chat once TDLib has it; `open_chat` closes
/// whatever window the member was chosen in and opens the conversation.
pub(crate) fn open_member_chat(
    session: &Arc<Session>,
    announcer: &Announcer,
    member: &ChatMemberEntry,
    open_chat: Rc<dyn Fn(ChatId)>,
) {
    let user_id = member.user_id;
    if user_id == 0 {
        return;
    }
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let name = member.name.clone();
    glib::spawn_future_local(async move {
        match session.private_chat_id(user_id).await {
            Ok(chat_id) => open_chat(chat_id),
            Err(error) => announcer.announce(
                Class::Urgent,
                &t!(
                    "members-open-chat-failed",
                    name = name,
                    error = error.to_string()
                ),
            ),
        }
    });
}

/// Adds people to the chat, one request each.
///
/// `addChatMember` is deliberately not batched into `addChatMembers`: privacy
/// settings refuse per person, and a batch that partly succeeded could only be
/// reported as a whole. One request each means the announcement can name who
/// was added and who was not.
fn add_members(controller: &Rc<Controller>) {
    let Some(window) = controller.window.upgrade() else {
        return;
    };
    // Strong: the picker is a window of its own, and the adds the user
    // confirms in it must not depend on anything else still holding this.
    let adding = Rc::clone(controller);
    crate::chat_create::pick_members(
        &controller.session,
        &controller.announcer,
        &window,
        Vec::new(),
        &controller.picking,
        move |user_ids| {
            if user_ids.is_empty() {
                return;
            }
            let controller = Rc::clone(&adding);
            glib::spawn_future_local(async move {
                let mut added = 0usize;
                let mut refused = Vec::new();
                for user_id in &user_ids {
                    let name = controller
                        .session
                        .store
                        .user(*user_id)
                        .map(|user| user.full_name())
                        .filter(|name| !name.trim().is_empty())
                        .unwrap_or_else(|| t!("members-user-fallback", id = user_id.to_string()));
                    match controller
                        .session
                        .add_chat_member(controller.chat_id, *user_id)
                        .await
                    {
                        Ok(()) => added += 1,
                        // Named, not counted, and with the server's reason:
                        // who was refused and why is the only part the user
                        // can do anything about.
                        Err(error) => refused.push((name, moderation::add_member_refusal(&error))),
                    }
                }
                // Said whether or not the profile window is still open: these
                // are writes the user asked for, and every outcome is reported.
                let message =
                    tg_summary::add_members_result(added, &refused, controller.is_channel);
                controller.announcer.announce(
                    if refused.is_empty() {
                        Class::Info
                    } else {
                        Class::Urgent
                    },
                    &message,
                );
                // Redrawn only where somebody can read it: a window closed
                // meanwhile would only be sent requests for a list nobody
                // sees.
                if controller
                    .window
                    .upgrade()
                    .is_some_and(|window| window.is_visible())
                {
                    reload(&controller);
                }
            });
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_lists_are_counted_in_whole_sentences() {
        assert_eq!(
            list_summary(MemberFilter::Administrators, false, 0, 0, false),
            "No one is an administrator"
        );
        assert_eq!(
            list_summary(MemberFilter::Banned, true, 3, 3, false),
            "3 removed"
        );
        assert_eq!(
            list_summary(MemberFilter::Restricted, false, 2, 9, true),
            "2 restricted. This is as far as the list goes"
        );
    }

    #[test]
    fn named_lists_are_counted_in_turkish() {
        tg_i18n::with_language("tr", || {
            assert_eq!(
                list_summary(MemberFilter::Administrators, false, 0, 0, false),
                "Yönetici yok"
            );
            assert_eq!(
                list_summary(MemberFilter::Banned, true, 3, 3, false),
                "Çıkarılan 3 kişi"
            );
            assert_eq!(
                list_summary(MemberFilter::Restricted, false, 2, 9, true),
                "Kısıtlanan 2 kişi. Liste daha fazlasını gösteremiyor"
            );
        });
    }
}
