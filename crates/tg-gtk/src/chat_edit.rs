//! Editing a group or a channel.
//!
//! Unigram's `SupergroupEditPage` with its `SupergroupEditTypePage` and
//! `SupergroupPermissionsPage` subpages, rebuilt as an `adw::NavigationView`
//! in a window of its own — the same shape the Settings tab uses, so Escape,
//! Back and the page announcement all behave the way they do there.
//!
//! Three rules this surface keeps, all of them Unigram's:
//!
//! - **The state is read back from TDLib every time the window opens**, never
//!   taken from the store. Another device edits the same chat.
//! - **A section the user may not change is absent**, not disabled
//!   (`tg_core::chat_admin::edit_sections`). An unreachable control still
//!   costs a tab stop.
//! - **Saving is a plan, not a form post.** `chat_admin::plan` decides which
//!   requests to make and in what order, because a basic group has to become
//!   a supergroup before it can hold a public link, and everything after that
//!   point addresses a different chat.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use adw::prelude::*;
use tg_core::chat_admin::{
    self, ChatEditChange, ChatEditDraft, ChatEditState, UsernameAvailability,
};
use tg_core::types::ChatId;
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::focus;
use crate::widgets::page_shell;

/// How long typing has to stop before the link is checked with the server.
const USERNAME_CHECK_DELAY: Duration = Duration::from_millis(600);

/// The editor's own state, shared by every control on every page.
///
/// The widgets are held **weakly**. Each control's callback owns an
/// `Rc<Editor>`, and each control lives inside this window: a strong widget
/// reference here would close that loop and leak the whole page tree every
/// time the window was opened.
struct Editor {
    session: Arc<Session>,
    announcer: Announcer,
    window: glib::WeakRef<gtk::Window>,
    view: glib::WeakRef<adw::NavigationView>,
    status: glib::WeakRef<gtk::Label>,
    /// The chat being edited. Replaced when a basic group is upgraded, since
    /// every later request addresses the new supergroup.
    chat_id: Cell<ChatId>,
    state: RefCell<ChatEditState>,
    draft: RefCell<ChatEditDraft>,
    /// The last answer `checkChatUsername` gave, and the link it was about.
    /// Saving a public chat refuses to go ahead without an affirmative one:
    /// TDLib would reject it anyway, after the window had closed.
    checked: RefCell<Option<(String, UsernameAvailability)>>,
    /// Bumped on every keystroke so a late check for an old link is dropped.
    check_generation: Cell<u64>,
    /// The pending link check, so each keystroke replaces the last one
    /// rather than leaving it to fire (`timers::debounce`).
    username_check: RefCell<Option<glib::SourceId>>,
    /// Whether the user chose "public" on the type page. Kept apart from the
    /// draft's link, because an empty link means "private" to the plan: a
    /// chat switched to public with no link typed, or a public chat whose
    /// link was cleared, would otherwise quietly save as private.
    wants_public: Cell<bool>,
    /// A write is out — the save plan or the deletion. Shared with the
    /// window's close-request handler, which refuses the first close until it
    /// has answered: a partial save's retry lives in this window.
    saving: Rc<WriteState>,
    /// A partial save failed and the chat could not be re-read after it, so
    /// `state` may predate writes that landed. The next Save reads it again
    /// before planning; planned against the old baseline, a retry could
    /// redo a write that already happened — a second upgrade of a group
    /// that is a supergroup by now.
    stale: Cell<bool>,
    /// Told when an upgrade replaced the chat with a different one, so the
    /// surfaces behind this window stop addressing a deactivated id.
    on_chat_replaced: Rc<dyn Fn(ChatId)>,
}

/// Whether a write — the save plan or the deletion — is out, as both the
/// editor and the window's close-request handler see it.
#[derive(Default)]
struct WriteState {
    out: Cell<bool>,
    /// The window has already refused to close once during this write.
    close_refused: Cell<bool>,
}

impl WriteState {
    /// Starts a write. False when one is already out.
    fn begin(&self) -> bool {
        if self.out.replace(true) {
            return false;
        }
        self.close_refused.set(false);
        true
    }

    fn end(&self) {
        self.out.set(false);
    }

    fn is_out(&self) -> bool {
        self.out.get()
    }

    /// Whether this request to close is refused: only the first one while a
    /// write is out.
    fn refuse_close(&self) -> bool {
        self.out.get() && !self.close_refused.replace(true)
    }
}

/// Opens the edit window for `chat_id`.
///
/// `on_chat_replaced` fires when an edit upgraded a basic group: TDLib
/// deactivates the old chat and answers with a new id, so every surface still
/// pointing at the old one — the profile, the open conversation — has to be
/// moved across or it goes on addressing a chat that no longer exists.
pub fn present(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    chat_id: ChatId,
    on_chat_replaced: impl Fn(ChatId) + 'static,
    on_close: impl Fn() + 'static,
) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(t!("chat-edit-window-title"))
        .default_width(560)
        .default_height(620)
        .build();

    let loading = gtk::Label::builder()
        .label(t!("chat-edit-loading"))
        .wrap(true)
        .build();
    loading.set_accessible_role(gtk::AccessibleRole::Status);
    window.set_child(Some(&loading));
    wire_back_escape(&window);
    // This window does most of its talking through the announcer — status,
    // page names, save results — so it has to be the node they come from.
    announcer.add_root(&window);
    // Escape, Cancel and the window's own close button all come through
    // here. While a write is out the window stays the first time it is
    // asked to close: closed, it would take a partial save's retry with it.
    // Not the second time. TDLib holds a request until the network answers
    // it, so a write can stay out for as long as the connection is down —
    // and this window is modal, so refusing for good would hold the whole
    // application with it. A write left running still reports its outcome,
    // from the window the user goes back to.
    let saving = Rc::new(WriteState::default());
    window.connect_close_request({
        let saving = Rc::clone(&saving);
        let announcer = announcer.clone();
        move |_| {
            if saving.refuse_close() {
                announcer.announce(Class::Info, &t!("chat-edit-saving-close-again"));
                return glib::Propagation::Stop;
            }
            on_close();
            glib::Propagation::Proceed
        }
    });
    window.present();
    loading.grab_focus();

    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let on_chat_replaced: Rc<dyn Fn(ChatId)> = Rc::new(on_chat_replaced);
    // Weak: closing the window while the settings load must not keep it
    // alive to be built into, announced from and focused, unseen.
    let window = window.downgrade();
    glib::spawn_future_local(async move {
        let result = session.chat_edit_state(chat_id).await;
        let Some(window) = window.upgrade().filter(|window| window.is_visible()) else {
            return;
        };
        match result {
            Ok(state) => build(
                &session,
                &announcer,
                &window,
                chat_id,
                state,
                saving,
                on_chat_replaced,
            ),
            Err(error) => {
                let message = t!("chat-edit-load-failed", error = error.to_string());
                loading.set_label(&message);
                announcer.announce(Class::Urgent, &message);
            }
        }
    });
}

fn build(
    session: &Arc<Session>,
    announcer: &Announcer,
    window: &gtk::Window,
    chat_id: ChatId,
    state: ChatEditState,
    saving: Rc<WriteState>,
    on_chat_replaced: Rc<dyn Fn(ChatId)>,
) {
    let sections = chat_admin::edit_sections(&state);
    let is_channel = state.is_channel();
    let title_text = &*tg_summary::chat_edit_title(is_channel);
    window.set_title(Some(title_text));

    let view = adw::NavigationView::new();
    let status = gtk::Label::builder()
        .label("")
        .xalign(0.0)
        .wrap(true)
        .build();
    status.set_accessible_role(gtk::AccessibleRole::Status);

    let editor = Rc::new(Editor {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        window: window.downgrade(),
        view: view.downgrade(),
        status: status.downgrade(),
        chat_id: Cell::new(chat_id),
        draft: RefCell::new(ChatEditDraft::from_state(&state)),
        state: RefCell::new(state.clone()),
        checked: RefCell::new(None),
        check_generation: Cell::new(0),
        username_check: RefCell::new(None),
        wants_public: Cell::new(state.is_public()),
        saving,
        stale: Cell::new(false),
        on_chat_replaced,
    });

    // -- Root page ---------------------------------------------------------
    let column = gtk::Box::new(gtk::Orientation::Vertical, 10);
    column.set_margin_top(12);
    column.set_margin_bottom(12);
    column.set_margin_start(12);
    column.set_margin_end(12);
    column.append(&status);

    // On the view before any subpage: `NavigationView::add` pushes the first
    // page it is given onto an empty stack, so a subpage added first would be
    // the page the window was on until something replaced it.
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&column)
        .vexpand(true)
        .build();
    let root_page = adw::NavigationPage::builder()
        .child(&page_shell(&scroller, title_text))
        .title(title_text)
        .tag("edit")
        .build();
    view.add(&root_page);

    let mut first_field: Option<gtk::Widget> = None;
    if sections.name {
        let name = gtk::Entry::builder().text(&state.title).build();
        first_field = Some(name.clone().upcast());
        name.connect_changed({
            let editor = Rc::clone(&editor);
            move |entry| editor.draft.borrow_mut().title = entry.text().to_string()
        });
        column.append(&field(&tg_summary::chat_name_label(is_channel), &name, ""));

        let about = gtk::Entry::builder().text(&state.description).build();
        about.connect_changed({
            let editor = Rc::clone(&editor);
            move |entry| editor.draft.borrow_mut().description = entry.text().to_string()
        });
        column.append(&field(
            &t!("chat-edit-description"),
            &about,
            &t!("chat-edit-description-help"),
        ));
    } else {
        column.append(
            &gtk::Label::builder()
                .label(format!(
                    "{}\n{}",
                    state.title,
                    if state.description.is_empty() {
                        t!("chat-edit-no-description")
                    } else {
                        state.description.clone()
                    }
                ))
                .xalign(0.0)
                .wrap(true)
                .build(),
        );
    }

    if sections.chat_type {
        let button = gtk::Button::new();
        set_chat_type_label(&button, is_channel, state.is_public());
        button.connect_clicked({
            let editor = Rc::clone(&editor);
            move |_| {
                if let Some(view) = editor.view.upgrade() {
                    view.push_by_tag("type");
                }
            }
        });
        column.append(&button);
        view.add(&type_page(&editor, &button));
    }

    if sections.history {
        let labels = [
            &*tg_summary::history_visibility_label(true),
            &*tg_summary::history_visibility_label(false),
        ];
        let choice = gtk::DropDown::builder()
            .model(&gtk::StringList::new(&labels))
            .selected(u32::from(!state.is_all_history_available))
            .build();
        let caption = gtk::Label::builder()
            .label(tg_summary::history_visibility_description(
                state.is_all_history_available,
            ))
            .xalign(0.0)
            .wrap(true)
            .css_classes(["dim-label", "caption"])
            .build();
        caption.set_accessible_role(gtk::AccessibleRole::Presentation);
        choice.connect_selected_notify({
            let editor = Rc::clone(&editor);
            let caption = caption.clone();
            move |drop_down| {
                let visible = drop_down.selected() == 0;
                editor.draft.borrow_mut().is_all_history_available = visible;
                caption.set_label(&tg_summary::history_visibility_description(visible));
            }
        });
        let row = field(
            &t!("chat-edit-history"),
            &choice,
            &t!("chat-edit-history-help"),
        );
        row.append(&caption);
        column.append(&row);
    }

    if sections.permissions {
        let button = gtk::Button::new();
        set_permissions_label(&button, &state.permissions, state.is_forum);
        button.connect_clicked({
            let editor = Rc::clone(&editor);
            move |_| {
                if let Some(view) = editor.view.upgrade() {
                    view.push_by_tag("permissions");
                }
            }
        });
        column.append(&button);
        view.add(&permissions_page(&editor, &button));
    }

    if sections.topics {
        // Turning topics on changes what the chat *is* — its messages stop
        // being one history — so it says what happens rather than only what
        // it toggles.
        let forum = switch_row(
            &t!("chat-edit-topics"),
            &t!("chat-edit-topics-help"),
            state.is_forum,
        );
        forum.switch.connect_active_notify({
            let editor = Rc::clone(&editor);
            move |toggle| {
                editor.draft.borrow_mut().is_forum = toggle.is_active();
            }
        });
        column.append(&forum.row);
    }

    if sections.moderation {
        // Slow mode and the anti-spam filter both decide what *members* may
        // do, so they sit with the permissions row rather than with the
        // chat's own settings.
        let options = tg_core::moderation::slow_mode_options(state.slow_mode_delay);
        let labels: Vec<String> = options
            .iter()
            .map(|seconds| tg_summary::slow_mode_label(*seconds))
            .collect();
        let model: Vec<&str> = labels.iter().map(String::as_str).collect();
        let choice = gtk::DropDown::from_strings(&model);
        if let Some(index) = options
            .iter()
            .position(|value| *value == state.slow_mode_delay)
        {
            choice.set_selected(index as u32);
        }
        choice.connect_selected_notify({
            let editor = Rc::clone(&editor);
            let options = options.clone();
            move |drop_down| {
                let seconds = options
                    .get(drop_down.selected() as usize)
                    .copied()
                    .unwrap_or(0);
                editor.draft.borrow_mut().slow_mode_delay = seconds;
            }
        });
        column.append(&field(
            &t!("chat-edit-slow-mode"),
            &choice,
            &t!("chat-edit-slow-mode-help"),
        ));

        // Absent, not disabled, where Telegram will not honour it: TDLib
        // offers the filter only above a member threshold of its own.
        if state.can_toggle_aggressive_anti_spam {
            let anti_spam = switch_row(
                &t!("chat-edit-anti-spam"),
                &t!("chat-edit-anti-spam-help"),
                state.has_aggressive_anti_spam_enabled,
            );
            anti_spam.switch.connect_active_notify({
                let editor = Rc::clone(&editor);
                move |toggle| {
                    editor.draft.borrow_mut().has_aggressive_anti_spam_enabled = toggle.is_active();
                }
            });
            column.append(&anti_spam.row);
        }
    }

    if sections.sign_messages {
        let sign = switch_row(
            &t!("chat-edit-sign-messages"),
            &t!("chat-edit-sign-messages-help"),
            state.sign_messages,
        );
        let sender = switch_row(
            &t!("chat-edit-show-author"),
            &t!("chat-edit-show-author-help"),
            state.show_message_sender,
        );
        sign.switch.connect_active_notify({
            let editor = Rc::clone(&editor);
            let sender = sender.switch.clone();
            move |toggle| {
                let on = toggle.is_active();
                editor.draft.borrow_mut().sign_messages = on;
                // The author line cannot outlive the signature it hangs off.
                if !on && sender.is_active() {
                    sender.set_active(false);
                }
                sender.set_sensitive(on);
            }
        });
        sender.switch.set_sensitive(state.sign_messages);
        sender.switch.connect_active_notify({
            let editor = Rc::clone(&editor);
            move |toggle| editor.draft.borrow_mut().show_message_sender = toggle.is_active()
        });
        column.append(&sign.row);
        column.append(&sender.row);
    }

    if sections.invite_link {
        let invite = gtk::Button::with_label(&t!("chat-edit-copy-invite"));
        invite.update_property(&[gtk::accessible::Property::Description(&t!(
            "chat-edit-copy-invite-help"
        ))]);
        invite.connect_clicked({
            let editor = Rc::clone(&editor);
            move |_| editor.copy_invite_link()
        });
        column.append(&invite);
    }

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_halign(gtk::Align::End);
    let cancel = gtk::Button::with_label(&t!("common-cancel"));
    let save = gtk::Button::with_label(&t!("common-save"));
    save.add_css_class("suggested-action");
    buttons.append(&cancel);
    buttons.append(&save);
    column.append(&buttons);

    if sections.upgrade {
        let upgrade = gtk::Button::with_label(&t!("chat-edit-upgrade"));
        upgrade.set_halign(gtk::Align::Start);
        upgrade.update_property(&[gtk::accessible::Property::Description(&t!(
            "chat-edit-upgrade-help"
        ))]);
        upgrade.connect_clicked({
            let editor = Rc::clone(&editor);
            move |_| editor.confirm_upgrade()
        });
        column.append(&upgrade);
    }

    if sections.delete {
        let delete = gtk::Button::with_label(&tg_summary::delete_chat_label(is_channel));
        delete.add_css_class("destructive-action");
        delete.set_halign(gtk::Align::Start);
        delete.connect_clicked({
            let editor = Rc::clone(&editor);
            move |_| editor.confirm_delete()
        });
        column.append(&delete);
    }

    crate::widgets::close_on_click(&cancel, window);
    save.connect_clicked({
        let editor = Rc::clone(&editor);
        move |button| editor.save(button)
    });

    // A subpage says its own name on arrival: focus moves inside it, and
    // nothing else tells a screen reader the surface changed.
    view.connect_visible_page_notify({
        let announcer = announcer.clone();
        move |view| {
            if let Some(page) = view.visible_page() {
                announcer.announce(Class::Info, page.title().as_str());
            }
        }
    });

    // Escape is `wire_back_escape`'s, installed when the window opened: it pops a
    // subpage before it closes the window, now that there is a view to pop.
    window.set_child(Some(&view));
    editor.set_status(&t!("chat-edit-loaded"));
    // Focus starts on the first thing there is to change; Save is the last
    // stop, not the first, and replacing the loading label left focus
    // nowhere.
    match first_field {
        Some(field) => {
            field.grab_focus();
        }
        None => {
            save.grab_focus();
        }
    }
}

/// Escape leaves a subpage before it leaves the window, so Back and Escape
/// agree — and belongs to a popup before either, as it does under
/// `focus::wire_escape`: a drop-down's list is a popover inside this window,
/// and its Escape closes the list, not the page behind it (invariant 62).
///
/// One controller for all three, installed while the window still shows its
/// loading line, so the outcome never rests on which of two capture-phase
/// controllers GTK happens to run first. Capture phase, because the pages
/// hold lists that bind keys of their own.
fn wire_back_escape(window: &gtk::Window) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if key != gtk::gdk::Key::Escape || focus::focus_is_inside_popover(&window) {
                return glib::Propagation::Proceed;
            }
            let popped = window
                .child()
                .and_downcast::<adw::NavigationView>()
                .is_some_and(|view| view.pop());
            if !popped {
                window.close();
            }
            glib::Propagation::Stop
        }
    ));
    window.add_controller(keys);
}

// ---------------------------------------------------------------------------
// Subpages
// ---------------------------------------------------------------------------

/// Public or private, and the link a public chat is reached by.
///
/// Two radio buttons rather than a drop-down: the choice changes what the
/// rest of the page means, and a radio group announces the alternatives
/// without opening anything.
fn type_page(editor: &Rc<Editor>, opener: &gtk::Button) -> adw::NavigationPage {
    let state = editor.state.borrow().clone();
    let is_channel = state.is_channel();
    let title = if is_channel {
        t!("chat-edit-channel-type")
    } else {
        t!("chat-edit-group-type")
    };
    let title = title.as_str();

    let column = gtk::Box::new(gtk::Orientation::Vertical, 10);
    column.set_margin_top(12);
    column.set_margin_bottom(12);
    column.set_margin_start(12);
    column.set_margin_end(12);

    let public = gtk::CheckButton::with_label(&t!("chat-edit-public"));
    let private = gtk::CheckButton::with_label(&t!("chat-edit-private"));
    private.set_group(Some(&public));
    public.set_active(state.is_public());
    private.set_active(!state.is_public());
    public.update_property(&[gtk::accessible::Property::Description(
        &tg_summary::chat_type_description(is_channel, true),
    )]);
    private.update_property(&[gtk::accessible::Property::Description(
        &tg_summary::chat_type_description(is_channel, false),
    )]);
    column.append(&public);
    column.append(&private);

    let explanation = gtk::Label::builder()
        .label(tg_summary::chat_type_description(
            is_channel,
            state.is_public(),
        ))
        .xalign(0.0)
        .wrap(true)
        .build();
    explanation.set_accessible_role(gtk::AccessibleRole::Presentation);
    column.append(&explanation);

    let link = gtk::Entry::builder().text(&state.username).build();
    link.set_sensitive(state.is_public());
    column.append(&field(
        &t!("chat-edit-public-link"),
        &link,
        &t!("chat-edit-public-link-help"),
    ));

    let link_status = gtk::Label::builder()
        .label("")
        .xalign(0.0)
        .wrap(true)
        .build();
    link_status.set_accessible_role(gtk::AccessibleRole::Status);
    column.append(&link_status);

    // A chat can stay reachable at a name this surface cannot clear — a
    // collectible username, or one bought elsewhere. Choosing "private" then
    // does not make it private, and saying nothing would be the lie.
    let others: Vec<String> = state
        .other_active_usernames()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let remaining = gtk::Label::builder()
        .label("")
        .xalign(0.0)
        .wrap(true)
        .visible(false)
        .build();
    remaining.set_accessible_role(gtk::AccessibleRole::Status);
    column.append(&remaining);

    let protect = switch_row(
        &t!("chat-edit-protect"),
        &t!("chat-edit-protect-help"),
        state.has_protected_content,
    );
    protect.switch.connect_active_notify({
        let editor = Rc::clone(editor);
        move |toggle| editor.draft.borrow_mut().has_protected_content = toggle.is_active()
    });
    column.append(&protect.row);

    // Choosing "private" clears the link, which is exactly what TDLib is
    // asked to do: an empty `setSupergroupUsername` makes a chat private.
    let apply_kind = {
        let editor = Rc::clone(editor);
        let link = link.clone();
        let link_status = link_status.clone();
        let explanation = explanation.clone();
        let opener = opener.clone();
        let remaining = remaining.clone();
        move |is_public: bool| {
            editor.wants_public.set(is_public);
            link.set_sensitive(is_public);
            explanation.set_label(&tg_summary::chat_type_description(is_channel, is_public));
            set_chat_type_label(&opener, is_channel, is_public);
            if is_public {
                remaining.set_visible(false);
                let username = link.text().trim().to_owned();
                editor.draft.borrow_mut().username = username.clone();
                editor.check_username(&username, &link_status);
            } else {
                // A check still waiting for the old link — debounced, or
                // already at the server — would otherwise land after this,
                // saying "available" or "taken" about a chat that is now
                // private, and leave its answer in `checked`.
                editor
                    .check_generation
                    .set(editor.check_generation.get() + 1);
                *editor.checked.borrow_mut() = None;
                editor.draft.borrow_mut().username = String::new();
                link_status.set_label("");
                if !others.is_empty() {
                    let names: Vec<&str> = others.iter().map(String::as_str).collect();
                    remaining.set_label(&tg_summary::other_active_usernames_warning(&names));
                    remaining.set_visible(true);
                }
            }
        }
    };
    public.connect_toggled({
        let apply_kind = apply_kind.clone();
        move |button| {
            if button.is_active() {
                apply_kind(true);
            }
        }
    });
    private.connect_toggled({
        let apply_kind = apply_kind.clone();
        move |button| {
            if button.is_active() {
                apply_kind(false);
            }
        }
    });
    link.connect_changed({
        let editor = Rc::clone(editor);
        let link_status = link_status.clone();
        move |entry| {
            // Trimmed once, here, so the draft, the availability check and
            // the comparison after a partial save all hold the same link.
            let username = entry.text().trim().to_owned();
            editor.draft.borrow_mut().username = username.clone();
            editor.check_username(&username, &link_status);
        }
    });

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&column)
        .vexpand(true)
        .build();
    adw::NavigationPage::builder()
        .child(&page_shell(&scroller, title))
        .title(title)
        .tag("type")
        .build()
}

/// The default member permissions, as one list of check boxes.
fn permissions_page(editor: &Rc<Editor>, opener: &gtk::Button) -> adw::NavigationPage {
    let (permissions, is_forum) = {
        let state = editor.state.borrow();
        (state.permissions, state.is_forum)
    };
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["card-list"])
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label(&t!("chat-edit-member-permissions")),
        gtk::accessible::Property::Description(&t!("chat-edit-member-permissions-help")),
    ]);
    focus::ignore_horizontal_arrows(&list);

    for flag in chat_admin::permission_flags(is_forum) {
        // The check button is the row's whole content, so the row is one
        // accessible node and Space toggles it natively.
        let check = gtk::CheckButton::builder()
            .label(tg_summary::permission_label(flag))
            .active(flag.get(&permissions))
            .build();
        check.connect_toggled({
            let editor = Rc::clone(editor);
            let opener = opener.clone();
            move |button| {
                let mut draft = editor.draft.borrow_mut();
                flag.set(&mut draft.permissions, button.is_active());
                let permissions = draft.permissions;
                drop(draft);
                set_permissions_label(&opener, &permissions, is_forum);
            }
        });
        list.append(
            &gtk::ListBoxRow::builder()
                .child(&check)
                .activatable(false)
                .build(),
        );
    }

    // A list is one tab stop. `gtk::ListBox` puts every row in the focus
    // chain, so without this Tab walks all fourteen check boxes instead of
    // leaving the list — and the only way out would be to tab through the
    // lot. Arrows still move within it; Space still toggles.
    let back = gtk::Button::with_label(&t!("common-back"));
    back.set_halign(gtk::Align::Start);
    back.update_property(&[gtk::accessible::Property::Description(&t!(
        "chat-edit-back-help"
    ))]);
    back.connect_clicked({
        let editor = Rc::clone(editor);
        move |_| {
            if let Some(view) = editor.view.upgrade() {
                view.pop();
            }
        }
    });
    focus::make_single_tab_stop(
        &list,
        {
            let back = back.clone();
            move || Some(back.clone().upcast())
        },
        {
            let back = back.clone();
            move || Some(back.clone().upcast())
        },
    );

    let column = gtk::Box::new(gtk::Orientation::Vertical, 10);
    column.set_margin_top(12);
    column.set_margin_bottom(12);
    column.set_margin_start(12);
    column.set_margin_end(12);
    column.append(&list);
    column.append(&back);

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&column)
        .vexpand(true)
        .build();
    let title = t!("chat-edit-permissions");
    adw::NavigationPage::builder()
        .child(&page_shell(&scroller, &title))
        .title(title.as_str())
        .tag("permissions")
        .build()
}

// ---------------------------------------------------------------------------
// Behaviour
// ---------------------------------------------------------------------------

impl Editor {
    fn window(&self) -> Option<gtk::Window> {
        self.window.upgrade()
    }

    fn set_status(&self, text: &str) {
        if let Some(status) = self.status.upgrade() {
            status.set_label(text);
        }
    }

    fn close(&self) {
        if let Some(window) = self.window() {
            window.close();
        }
    }

    fn report(&self, text: &str) {
        self.set_status(text);
        self.announcer.announce(Class::Urgent, text);
    }

    /// Validates the link and, once it could be one at all, asks TDLib
    /// whether it is free.
    ///
    /// The server call is debounced and generation-stamped: typing a link is
    /// a dozen keystrokes, and a slow answer for a prefix must never
    /// overwrite the answer for what is on screen now.
    fn check_username(self: &Rc<Self>, username: &str, status: &gtk::Label) {
        let username = username.trim().to_owned();
        let generation = self.check_generation.get() + 1;
        self.check_generation.set(generation);
        *self.checked.borrow_mut() = None;

        if let Some(problem) = chat_admin::username_problem(&username) {
            // Nothing to ask the server about, so a check still waiting for
            // an earlier spelling goes too.
            if let Some(pending) = self.username_check.borrow_mut().take() {
                pending.remove();
            }
            status.set_label(&tg_summary::username_problem_message(problem));
            return;
        }
        status.set_label(&t!("chat-edit-checking-link"));

        // Each keystroke replaces the waiting check instead of queueing
        // another, and the check holds the editor and its status line only
        // weakly: one that comes due after the window has closed asks the
        // server about nothing.
        let status = status.downgrade();
        crate::timers::debounce(
            self,
            |editor| &editor.username_check,
            USERNAME_CHECK_DELAY,
            move |editor| {
                if editor.check_generation.get() != generation
                    || !editor.window().is_some_and(|window| window.is_visible())
                {
                    return;
                }
                let chat_id = editor.chat_id.get();
                let editor = Rc::clone(editor);
                glib::spawn_future_local(async move {
                    let result = editor.session.check_chat_username(chat_id, &username).await;
                    if editor.check_generation.get() != generation {
                        return;
                    }
                    let Some(status) = status.upgrade() else {
                        return;
                    };
                    match result {
                        Ok(availability) => {
                            status.set_label(&tg_summary::username_availability_message(
                                availability,
                                &username,
                            ));
                            *editor.checked.borrow_mut() = Some((username, availability));
                        }
                        Err(error) => {
                            status.set_label(&t!(
                                "chat-edit-link-check-failed",
                                error = error.to_string()
                            ));
                        }
                    }
                });
            },
        );
    }

    /// Whether the draft's public link may be sent.
    ///
    /// A link that has not come back Available is refused here rather than at
    /// TDLib, because by then the window would be closed and the failure
    /// would have nowhere to be reported.
    fn username_ready(&self) -> Result<(), String> {
        let draft = self.draft.borrow();
        let username = draft.username.trim().to_owned();
        drop(draft);
        let (current, currently_public) = {
            let state = self.state.borrow();
            (state.username.clone(), state.is_public())
        };
        if public_without_link(
            self.wants_public.get(),
            &username,
            &current,
            currently_public,
        ) {
            return Err(tg_summary::username_problem_message(
                chat_admin::UsernameProblem::Empty,
            ));
        }
        if username.is_empty() || username == current {
            return Ok(());
        }
        if let Some(problem) = chat_admin::username_problem(&username) {
            return Err(tg_summary::username_problem_message(problem));
        }
        match self.checked.borrow().as_ref() {
            Some((checked, availability))
                if *checked == username && availability.is_available() =>
            {
                Ok(())
            }
            Some((checked, availability)) if *checked == username => Err(
                tg_summary::username_availability_message(*availability, &username),
            ),
            _ => Err(t!("chat-edit-link-not-checked")),
        }
    }

    /// Runs the plan, one request at a time, and says how much of it landed.
    ///
    /// Sequential rather than concurrent on purpose: the upgrade in the
    /// middle changes which chat the rest of the plan is about.
    fn save(self: &Rc<Self>, button: &gtk::Button) {
        // Save stays sensitive while a deletion is out, so this is reachable;
        // a press that does nothing must still say why.
        if !self.saving.begin() {
            self.report(&t!("chat-edit-saving"));
            return;
        }
        if !self.stale.get() {
            self.save_planned(button);
            return;
        }
        // The chat is read again before anything is planned against it (see
        // `stale`), inside the same write, so nothing can start under it.
        button.set_sensitive(false);
        self.set_status(&t!("chat-edit-saving"));
        let editor = Rc::clone(self);
        let button = button.clone();
        glib::spawn_future_local(async move {
            match editor.reload_state().await {
                Ok(()) => {
                    editor.stale.set(false);
                    button.set_sensitive(true);
                    editor.save_planned(&button);
                }
                Err(error) => {
                    editor.saving.end();
                    button.set_sensitive(true);
                    editor.report(&t!("chat-edit-reread-failed", error = error));
                }
            }
        });
    }

    /// The rest of [`Editor::save`], against a baseline that is current.
    /// Called with the write already begun; every way out ends it.
    fn save_planned(self: &Rc<Self>, button: &gtk::Button) {
        // A cleared name is a rejected rename, not an absent one. `plan`
        // simply omits a blank title, so without this the window would close
        // saying "Nothing was changed" — or save the other changes — while
        // the rename the user asked for was silently dropped.
        if chat_admin::edit_sections(&self.state.borrow()).name {
            if let Some(problem) = chat_admin::title_problem(&self.draft.borrow().title) {
                self.saving.end();
                self.report(&match problem {
                    chat_admin::TitleProblem::Empty => t!("chat-edit-name-empty"),
                    chat_admin::TitleProblem::TooLong => {
                        t!(
                            "chat-edit-name-too-long",
                            max = chat_admin::TITLE_MAX_LENGTH
                        )
                    }
                });
                return;
            }
        }
        if let Err(problem) = self.username_ready() {
            self.saving.end();
            self.report(&problem);
            return;
        }
        let changes = chat_admin::plan(&self.state.borrow(), &self.draft.borrow());
        if changes.is_empty() {
            self.saving.end();
            self.close();
            self.announcer
                .announce(Class::Info, &tg_summary::chat_edit_saved_announcement(0));
            return;
        }
        button.set_sensitive(false);
        self.set_status(&t!("chat-edit-saving"));
        let editor = Rc::clone(self);
        let button = button.clone();
        glib::spawn_future_local(async move {
            let mut applied = 0;
            let mut failure = None;
            for change in &changes {
                match editor
                    .session
                    .apply_chat_edit(editor.chat_id.get(), change)
                    .await
                {
                    Ok(next) => {
                        if matches!(change, ChatEditChange::UpgradeToSupergroup) {
                            // TDLib deactivated the old chat and answered with
                            // a different one. Everything after this addresses
                            // the new id, and so must every surface behind
                            // this window.
                            editor.chat_id.set(next);
                            (editor.on_chat_replaced)(next);
                        }
                        applied += 1;
                    }
                    Err(error) => {
                        failure = Some(format!("{error}"));
                        break;
                    }
                }
            }
            match failure {
                None => {
                    // Released first: the window refuses to close while a
                    // write is out. Closed before it is said, so the
                    // announcement comes from the window the user is back in
                    // rather than from this one as it is torn down.
                    editor.saving.end();
                    editor.close();
                    editor.announcer.announce(
                        Class::Info,
                        &tg_summary::chat_edit_saved_announcement(applied),
                    );
                }
                Some(error) => {
                    // A partial save is the dangerous case, twice over. The
                    // window must not close showing values the server never
                    // took — and the retry must not re-plan the writes that
                    // did land. After an upgrade succeeded and the username
                    // failed, a stale state would plan a second
                    // `UpgradeToSupergroup` against the already-upgraded chat
                    // and never reach the write the user came back to fix, so
                    // the state is re-read from the server before Save is
                    // offered again — and when that read fails too, before
                    // the next Save plans anything (`stale`), so the draft
                    // survives a transient failure instead of being lost to
                    // closing and reopening the window.
                    let reloaded = editor.reload_state().await.is_ok();
                    editor.stale.set(!reloaded);
                    // The count, not a sentence about it: the catalog
                    // words the case where the first write failed.
                    let message = if reloaded {
                        t!("chat-edit-partial", count = applied, error = error)
                    } else {
                        t!("chat-edit-partial-stale", count = applied, error = error)
                    };
                    editor.report(&message);
                    editor.saving.end();
                    button.set_sensitive(true);
                }
            }
        });
    }

    /// Re-reads the chat from TDLib into `state`, so the next plan is made
    /// against what the server actually holds.
    ///
    /// The draft is deliberately left alone: it is what the user asked for,
    /// and a retry should still ask for it. Only the baseline moves.
    async fn reload_state(&self) -> Result<(), String> {
        match self.session.chat_edit_state(self.chat_id.get()).await {
            Ok(state) => {
                // A link that is now live is no longer a link to check.
                if state.username == self.draft.borrow().username {
                    *self.checked.borrow_mut() = None;
                }
                *self.state.borrow_mut() = state;
                Ok(())
            }
            Err(error) => {
                tracing::warn!(%error, "re-reading chat settings failed");
                Err(error.to_string())
            }
        }
    }

    fn copy_invite_link(self: &Rc<Self>) {
        let existing = self.state.borrow().invite_link.clone();
        let editor = Rc::clone(self);
        glib::spawn_future_local(async move {
            let link = if existing.is_empty() {
                match editor
                    .session
                    .primary_invite_link(editor.chat_id.get())
                    .await
                {
                    Ok(link) => {
                        editor.state.borrow_mut().invite_link = link.clone();
                        link
                    }
                    Err(error) => {
                        editor.report(&t!("chat-edit-invite-failed", error = error.to_string()));
                        return;
                    }
                }
            } else {
                existing
            };
            if link.is_empty() {
                editor.report(&t!("chat-edit-no-invite"));
                return;
            }
            if let Some(window) = editor.window() {
                window.clipboard().set_text(&link);
            }
            let copied = t!("chat-edit-invite-copied");
            editor.set_status(&copied);
            editor.announcer.announce(Class::Info, &copied);
        });
    }

    /// Converts a basic group into a supergroup on its own, after asking.
    ///
    /// The conversion cannot be undone and gives the chat a new id, so this
    /// window — built for the basic group — closes once it lands, and the
    /// surfaces behind it move to the new chat (`on_chat_replaced`), as a
    /// save that converted does. Changes not yet saved are refused first
    /// rather than lost with the window.
    fn confirm_upgrade(self: &Rc<Self>) {
        if self.saving.is_out() {
            self.report(&t!("chat-edit-saving"));
            return;
        }
        // A save that upgraded the group already made it a supergroup; asking
        // the irreversible question again would only meet TDLib's refusal.
        if self.state.borrow().kind != tg_core::types::ChatKind::BasicGroup {
            self.report(&t!("chat-edit-upgrade-done"));
            return;
        }
        if !chat_admin::plan(&self.state.borrow(), &self.draft.borrow()).is_empty() {
            self.report(&t!("chat-edit-upgrade-unsaved"));
            return;
        }
        let title = self.state.borrow().title.clone();
        let dialog = adw::AlertDialog::new(
            Some(&t!("chat-edit-upgrade-heading")),
            Some(&t!("chat-edit-upgrade-body", title = title.as_str())),
        );
        dialog.add_response("cancel", &t!("common-cancel"));
        dialog.add_response("upgrade", &t!("chat-edit-upgrade-confirm"));
        // It cannot be taken back, so Enter must not do it merely because
        // the question appeared.
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");

        let editor = Rc::clone(self);
        glib::spawn_future_local(async move {
            let Some(window) = editor.window() else {
                return;
            };
            if dialog.choose_future(Some(&window)).await != "upgrade" {
                return;
            }
            if !editor.saving.begin() {
                editor.report(&t!("chat-edit-saving"));
                return;
            }
            editor.set_status(&t!("chat-edit-upgrading"));
            let result = editor
                .session
                .upgrade_to_supergroup(editor.chat_id.get())
                .await;
            editor.saving.end();
            match result {
                Ok(new_chat_id) => {
                    editor.chat_id.set(new_chat_id);
                    (editor.on_chat_replaced)(new_chat_id);
                    // Closed before it is said, so the announcement comes
                    // from the window the user is back in.
                    editor.close();
                    editor.announcer.announce(
                        Class::Info,
                        &t!("chat-edit-upgraded", title = title.as_str()),
                    );
                }
                Err(error) => {
                    editor.report(&t!("chat-edit-upgrade-failed", error = error.to_string()))
                }
            }
        });
    }

    fn confirm_delete(self: &Rc<Self>) {
        // Not while the save plan runs: the delete could address the basic
        // group an upgrade is about to replace, and the plan's remaining
        // writes would then fail against a chat that is gone.
        if self.saving.is_out() {
            self.report(&t!("chat-edit-saving"));
            return;
        }
        let (is_channel, title) = {
            let state = self.state.borrow();
            (state.is_channel(), state.title.clone())
        };
        let dialog = adw::AlertDialog::new(
            Some(&tg_summary::delete_chat_label(is_channel)),
            Some(&tg_summary::delete_chat_confirmation(is_channel, &title)),
        );
        dialog.add_response("cancel", &t!("common-cancel"));
        dialog.add_response("delete", &tg_summary::delete_chat_label(is_channel));
        dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        // Enter must never delete a chat merely because the dialog appeared.
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");

        let editor = Rc::clone(self);
        glib::spawn_future_local(async move {
            let Some(window) = editor.window() else {
                return;
            };
            if dialog.choose_future(Some(&window)).await != "delete" {
                return;
            }
            // The question was modal, but a save may have been started
            // before it was asked; and Save must not start under the delete.
            if !editor.saving.begin() {
                editor.report(&t!("chat-edit-saving"));
                return;
            }
            let result = editor
                .session
                .delete_chat_for_all(editor.chat_id.get())
                .await;
            editor.saving.end();
            match result {
                Ok(()) => {
                    editor.close();
                    editor.announcer.announce(
                        Class::Info,
                        &if is_channel {
                            t!("chat-edit-channel-deleted")
                        } else {
                            t!("chat-edit-group-deleted")
                        },
                    );
                }
                Err(error) => {
                    editor.report(&t!("chat-edit-delete-failed", error = error.to_string()))
                }
            }
        });
    }
}

/// Whether saving would lose the user's "public": chosen with no link, where
/// an empty link means "private" to `chat_admin::plan`. A private chat
/// switched to public and saved without a link would stay private; a public
/// chat whose link was cleared would become private — both while the page
/// says "public".
///
/// A chat that is public only through a name this surface cannot edit — a
/// collectible username — has no editable link to begin with and stays
/// public without one, so leaving it empty is not refused.
fn public_without_link(
    wants_public: bool,
    link: &str,
    current_link: &str,
    currently_public: bool,
) -> bool {
    wants_public && link.is_empty() && (!current_link.is_empty() || !currently_public)
}

// ---------------------------------------------------------------------------
// Small shared pieces
// ---------------------------------------------------------------------------

/// A labelled field. The relation rather than a `Label` property, because an
/// entry and a drop-down both rename themselves from their own contents.
fn field(text: &str, widget: &impl IsA<gtk::Widget>, description: &str) -> gtk::Box {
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

struct SwitchRow {
    row: gtk::Box,
    switch: gtk::Switch,
}

/// A switch with a real label beside it, named through the relation so the
/// state and the name are two separate things a screen reader can read.
fn switch_row(title: &str, description: &str, active: bool) -> SwitchRow {
    let label = gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .hexpand(true)
        .build();
    let switch = gtk::Switch::builder()
        .active(active)
        .valign(gtk::Align::Center)
        .build();
    switch.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
    switch.update_property(&[gtk::accessible::Property::Description(description)]);
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.append(&label);
    row.append(&switch);
    SwitchRow { row, switch }
}

/// The opener button's label *is* the current answer, so the row reads as
/// "Group type: Public" without anything having to be opened.
fn set_chat_type_label(button: &gtk::Button, is_channel: bool, is_public: bool) {
    let label = tg_summary::chat_type_row_label(is_channel, is_public);
    button.set_label(&label);
    button.update_property(&[
        gtk::accessible::Property::Label(&label),
        gtk::accessible::Property::Description(&tg_summary::chat_type_description(
            is_channel, is_public,
        )),
    ]);
}

fn set_permissions_label(
    button: &gtk::Button,
    permissions: &tg_core::types::ChatPermissions,
    is_forum: bool,
) {
    let label = tg_summary::permissions_row_label(
        chat_admin::granted_permission_count(permissions, is_forum),
        chat_admin::permission_flags(is_forum).len(),
    );
    button.set_label(&label);
    button.update_property(&[
        gtk::accessible::Property::Label(&label),
        gtk::accessible::Property::Description(&t!("chat-edit-permissions-help")),
    ]);
}

#[cfg(test)]
mod tests {
    use super::public_without_link;

    #[test]
    fn a_private_chat_made_public_needs_a_link() {
        assert!(public_without_link(true, "", "", false));
        assert!(!public_without_link(true, "club", "", false));
        // Left private: nothing to refuse.
        assert!(!public_without_link(false, "", "", false));
    }

    #[test]
    fn clearing_a_public_link_while_public_is_refused() {
        assert!(public_without_link(true, "", "club", true));
        // Choosing private is how a link is dropped on purpose.
        assert!(!public_without_link(false, "", "club", true));
    }

    #[test]
    fn a_chat_public_only_by_a_collectible_name_may_keep_no_link() {
        assert!(!public_without_link(true, "", "", true));
    }
}
