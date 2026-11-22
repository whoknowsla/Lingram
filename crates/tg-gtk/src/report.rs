//! The report dialog: one window that walks TDLib's `reportChat` questions.
//!
//! The shape of the walk belongs to the server (`tg_core::report`), so this
//! window has no fixed pages — it renders whatever the last answer asked for
//! and sends the next request. Three things it does deliberately:
//!
//! - **One page at a time, with a real heading.** The heading is the option
//!   that led here, so a screen reader that re-reads the window says where in
//!   the questions the user is.
//! - **Every write reports its outcome.** A report that failed silently would
//!   leave the user believing moderators had been told.
//! - **`reportChatResultMessagesRequired` closes the window** and hands the
//!   half-finished walk back to the conversation, which enters selection
//!   mode. The chosen option and comment survive that trip, so the user
//!   answers the moderators' questions once.
//!
//! Escape closes the whole dialog, as it does in every other dialog here;
//! stepping back one question is the Back button (also Alt+Left), which is
//! the first control after the page's own region.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use gtk::prelude::*;
use tg_core::report::{ReportFlow, ReportOption, ReportPrompt, MAX_REPORT_TEXT};
use tg_core::types::{ChatId, ChatKind};
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::focus;

struct Ui {
    window: gtk::Window,
    heading: gtk::Label,
    body: gtk::Box,
    status: gtk::Label,
    back: gtk::Button,
    cancel: gtk::Button,
    send: gtk::Button,
}

struct Dialog {
    session: Arc<Session>,
    announcer: Announcer,
    chat_id: ChatId,
    kind: ChatKind,
    ui: Ui,
    flow: RefCell<ReportFlow>,
    busy: Cell<bool>,
    /// The window has been closed — by Escape, Cancel, or the walk ending.
    /// An answer still in flight then reports only what the server did, and
    /// `on_close` has already run.
    closed: Cell<bool>,
    /// The comment box, which exists only while the comment page is on
    /// screen — every other page rebuilds the body without one.
    comment_view: RefCell<Option<gtk::TextView>>,
    /// What Send's sensitivity should return to once a request finishes.
    /// Read back rather than inferred from the widget, which is disabled for
    /// the duration of the request.
    send_enabled: Cell<bool>,
    on_messages_required: Option<Rc<dyn Fn(ReportFlow)>>,
    on_close: Rc<dyn Fn()>,
    /// The dialog's one strong reference to itself while its window is open:
    /// every handler on its widgets holds it weakly. Let go by [`release`].
    keeper: RefCell<Option<Rc<Dialog>>>,
}

/// Opens the report walk for `flow`, which already carries the message ids
/// (empty for a whole-chat report).
///
/// The first question is asked *before* any window appears, so no window
/// exists until the server needs something. A report that the server accepts
/// outright, or that immediately asks for a selection, therefore never opens
/// and closes a window under the user — which for a screen reader is a whole
/// context switch reported for nothing.
///
/// `on_messages_required` is the conversation's selection mode; a surface
/// that has none — a chat row, a profile — passes `None` and the answer says
/// where the messages have to be chosen instead.
///
/// `on_close` runs exactly once, on every path, including the ones where no
/// window is ever built: callers use it to give focus back.
#[allow(clippy::too_many_arguments)]
pub fn present(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    chat_id: ChatId,
    kind: ChatKind,
    chat_title: &str,
    flow: ReportFlow,
    on_messages_required: Option<Rc<dyn Fn(ReportFlow)>>,
    on_close: Rc<dyn Fn()>,
) {
    // Nothing on screen changes until the answer arrives, so the wait itself
    // has to be spoken.
    announcer.announce(Class::Info, &t!("report-contacting"));
    let session = Arc::clone(session);
    let announcer = announcer.clone();
    let parent = parent.clone();
    let chat_title = chat_title.to_owned();
    glib::spawn_future_local(async move {
        let mut flow = flow;
        let request = flow.request().clone();
        let result = match session.report_chat(chat_id, &request).await {
            Ok(result) => result,
            Err(error) => {
                announcer.announce(
                    Class::Urgent,
                    &t!("report-failed", error = error.to_string()),
                );
                on_close();
                return;
            }
        };
        let prompt = flow.accept(result);
        match prompt {
            ReportPrompt::Sent => {
                announcer.announce(Class::Info, &tg_summary::report_sent());
                on_close();
            }
            ReportPrompt::ChooseMessages => {
                match &on_messages_required {
                    Some(resume) => resume(flow),
                    None => {
                        announcer.announce(Class::Urgent, &tg_summary::report_choose_messages())
                    }
                }
                on_close();
            }
            prompt => {
                let dialog = build(
                    &session,
                    &announcer,
                    &parent,
                    chat_id,
                    kind,
                    &chat_title,
                    flow,
                    on_messages_required,
                    on_close,
                );
                dialog.ui.window.present();
                render(&dialog, &prompt);
            }
        }
    });
}

/// Builds the window around a walk that has already been answered once. It is
/// presented by the caller, before the first page is rendered — a page grabs
/// focus, and focus cannot land in a window that is not on screen yet.
#[allow(clippy::too_many_arguments)]
fn build(
    session: &Arc<Session>,
    announcer: &Announcer,
    parent: &gtk::Window,
    chat_id: ChatId,
    kind: ChatKind,
    chat_title: &str,
    flow: ReportFlow,
    on_messages_required: Option<Rc<dyn Fn(ReportFlow)>>,
    on_close: Rc<dyn Fn()>,
) -> Rc<Dialog> {
    let message_count = flow.request().message_ids.len();
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(tg_summary::report_window_title(message_count))
        .default_width(520)
        .default_height(520)
        .build();
    window.update_property(&[gtk::accessible::Property::Modal(true)]);

    let content = crate::widgets::dialog_content(12);

    let heading = gtk::Label::builder()
        .label(flow.heading())
        .wrap(true)
        .xalign(0.0)
        .css_classes(["title-3"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    content.append(&heading);

    let subject = gtk::Label::builder()
        .label(tg_summary::report_subject(chat_title, message_count))
        .wrap(true)
        .xalign(0.0)
        .build();
    content.append(&subject);

    // The page itself. Rebuilt on every answer, because a page of options and
    // a page with a comment box share nothing.
    let body = gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(8)
        .vexpand(true)
        .build();
    content.append(&body);

    // Progress, refusals and every error land here as well as in the
    // announcer: a `Status` node is re-readable, an announcement is not.
    let status = crate::widgets::status_label("");
    content.append(&status);

    let buttons = crate::widgets::button_row();
    let back = gtk::Button::builder()
        .label(t!("common-back"))
        .visible(false)
        .build();
    back.update_property(&[gtk::accessible::Property::Description(&t!(
        "report-back-help"
    ))]);
    let cancel = gtk::Button::with_label(&t!("common-cancel"));
    let send = gtk::Button::builder()
        .label(t!("report-send"))
        .css_classes(["suggested-action"])
        .visible(false)
        .build();
    buttons.append(&back);
    buttons.append(&cancel);
    buttons.append(&send);
    content.append(&buttons);
    window.set_child(Some(&content));

    let dialog = Rc::new(Dialog {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        chat_id,
        kind,
        ui: Ui {
            window: window.clone(),
            heading,
            body,
            status,
            back: back.clone(),
            cancel: cancel.clone(),
            send: send.clone(),
        },
        flow: RefCell::new(flow),
        busy: Cell::new(false),
        closed: Cell::new(false),
        comment_view: RefCell::new(None),
        send_enabled: Cell::new(false),
        on_messages_required,
        on_close,
        keeper: RefCell::new(None),
    });

    // `Dialog` holds its widgets, so every handler on them holds it weakly;
    // a strong one would be a cycle that leaked the window, the session and
    // the caller's callbacks with every report. The one strong reference is
    // the dialog's own keeper, let go when the window closes.
    dialog.keeper.replace(Some(Rc::clone(&dialog)));
    crate::widgets::close_on_click(&cancel, &window);
    back.connect_clicked({
        let dialog = Rc::downgrade(&dialog);
        move |_| {
            if let Some(dialog) = dialog.upgrade() {
                go_back(&dialog);
            }
        }
    });
    send.connect_clicked({
        let dialog = Rc::downgrade(&dialog);
        move |_| {
            if let Some(dialog) = dialog.upgrade() {
                submit_comment(&dialog);
            }
        }
    });

    wire_keys(&dialog);
    // Each new page and each failure is said while the user is in this
    // window (invariant 61).
    announcer.add_root(&window);
    window.connect_close_request({
        let dialog = Rc::downgrade(&dialog);
        move |_| {
            if let Some(dialog) = dialog.upgrade() {
                release(&dialog);
            }
            glib::Propagation::Proceed
        }
    });
    dialog
}

/// The window is going: marks the dialog closed, runs `on_close` and lets go
/// of the keeper. Once only, however many times or ways the window is asked
/// to go, and afterwards the dialog lives only as long as a request still in
/// flight holds it.
fn release(dialog: &Rc<Dialog>) {
    let Some(kept) = dialog.keeper.take() else {
        return;
    };
    dialog.closed.set(true);
    (dialog.on_close)();
    drop(kept);
}

/// Sends the pending request and renders whatever comes back.
fn step(dialog: &Rc<Dialog>) {
    if dialog.busy.replace(true) {
        return;
    }
    set_controls_sensitive(dialog, false);
    dialog.ui.status.set_label(&t!("report-contacting"));
    let request = dialog.flow.borrow().request().clone();
    let dialog = Rc::clone(dialog);
    glib::spawn_future_local(async move {
        let answer = dialog.session.report_chat(dialog.chat_id, &request).await;
        dialog.busy.set(false);
        if dialog.closed.get() {
            // The user left while this was out. Nothing more is asked and no
            // selection is started for a report they dismissed — but a
            // report the server took is said, because it was sent.
            if let Ok(result) = answer {
                if dialog.flow.borrow_mut().accept(result) == ReportPrompt::Sent {
                    dialog
                        .announcer
                        .announce(Class::Info, &tg_summary::report_sent());
                }
            }
            return;
        }
        set_controls_sensitive(&dialog, true);
        match answer {
            Ok(result) => {
                let prompt = dialog.flow.borrow_mut().accept(result);
                render(&dialog, &prompt);
            }
            Err(error) => {
                // The walk keeps its place: the same request can be retried,
                // or the user can step back and answer differently.
                let message = t!("report-failed", error = error.to_string());
                dialog.ui.status.set_label(&message);
                dialog.announcer.announce(Class::Urgent, &message);
                dialog.ui.cancel.grab_focus();
            }
        }
    });
}

fn render(dialog: &Rc<Dialog>, prompt: &ReportPrompt) {
    dialog.ui.status.set_label("");
    dialog.comment_view.replace(None);
    let heading = dialog.flow.borrow().heading().to_owned();
    dialog.ui.heading.set_label(&heading);
    dialog
        .ui
        .back
        .set_visible(dialog.flow.borrow().can_go_back());
    clear(&dialog.ui.body);

    match prompt {
        ReportPrompt::ChooseOption { subtitle, options } => {
            render_options(dialog, subtitle, options);
        }
        ReportPrompt::EnterText { is_optional, .. } => {
            render_comment(dialog, *is_optional);
        }
        ReportPrompt::ChooseMessages => {
            // The one answer this window cannot satisfy. Hand the walk to the
            // conversation rather than restarting it, so the questions
            // already answered stay answered.
            dialog.ui.send.set_visible(false);
            set_send_enabled(dialog, false);
            match &dialog.on_messages_required {
                Some(resume) => {
                    let flow = dialog.flow.borrow().clone();
                    // The conversation takes over before this window closes,
                    // the order `present` keeps when no window was ever
                    // built: selection mode places focus, and `on_close` then
                    // finds it there rather than moving it a second time.
                    // Hidden first, so what selection mode announces comes
                    // from a window still on screen, not from this one.
                    //
                    // Released and destroyed by hand rather than through
                    // `close()`, which does nothing to a window GTK no longer
                    // counts as realized: closing the hidden window relied on
                    // GTK keeping it realized. The close handler would do no
                    // more than `release` does.
                    dialog.ui.window.set_visible(false);
                    resume(flow);
                    release(dialog);
                    dialog.ui.window.destroy();
                }
                None => {
                    // Reached from a chat row or a profile, where there is no
                    // selection to make. Saying where to go is the only
                    // honest outcome; closing on nothing would read as a
                    // crash.
                    let message = tg_summary::report_choose_messages();
                    dialog.ui.status.set_label(&message);
                    dialog.announcer.announce(Class::Urgent, &message);
                    dialog.ui.cancel.grab_focus();
                }
            }
        }
        ReportPrompt::Sent => {
            // Closed before it is said: an announcement made from a window
            // that is torn down straight after goes with it.
            dialog.ui.window.close();
            dialog
                .announcer
                .announce(Class::Info, &tg_summary::report_sent());
        }
    }
}

fn render_options(dialog: &Rc<Dialog>, subtitle: &str, options: &[ReportOption]) {
    dialog.ui.send.set_visible(false);
    set_send_enabled(dialog, false);
    if !subtitle.is_empty() {
        let label = gtk::Label::builder()
            .label(subtitle)
            .wrap(true)
            .xalign(0.0)
            .build();
        dialog.ui.body.append(&label);
    }
    if options.is_empty() {
        // The server asked for a choice and offered none. Nothing here can
        // recover from that, so say so rather than showing an empty list.
        let message = t!("report-no-options");
        dialog.ui.status.set_label(&message);
        dialog.announcer.announce(Class::Urgent, &message);
        dialog.ui.cancel.grab_focus();
        return;
    }

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["card-list"])
        .build();
    let name = if subtitle.is_empty() {
        t!("report-reasons")
    } else {
        subtitle.to_owned()
    };
    list.update_property(&[
        gtk::accessible::Property::Label(&name),
        gtk::accessible::Property::Description(&t!("report-reasons-help")),
    ]);
    for option in options {
        let row = gtk::ListBoxRow::new();
        // One accessible node per row: the row is named with the whole
        // option, and the label inside it is decoration.
        row.update_property(&[gtk::accessible::Property::Label(&option.text)]);
        let visual = gtk::Label::builder()
            .label(&option.text)
            .wrap(true)
            .xalign(0.0)
            .margin_top(10)
            .margin_bottom(10)
            .margin_start(12)
            .margin_end(12)
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        row.set_child(Some(&visual));
        list.append(&row);
    }
    let count = options.len();
    let choices = options.to_vec();
    list.connect_row_activated({
        let dialog = Rc::downgrade(dialog);
        move |_, row| {
            let Some(dialog) = dialog.upgrade() else {
                return;
            };
            // A row outside the list answers -1; that is no option at all,
            // not the first one.
            let Some(option) = usize::try_from(row.index())
                .ok()
                .and_then(|index| choices.get(index))
            else {
                return;
            };
            // Refused when this page is no longer the one on screen: sending
            // anyway would repeat the request that produced it.
            if dialog.flow.borrow_mut().choose(option) {
                step(&dialog);
            }
        }
    });
    let scroller = gtk::ScrolledWindow::builder()
        .child(&list)
        .vexpand(true)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    dialog.ui.body.append(&scroller);

    // In the order the buttons are laid out after the list: Tab reaches Back
    // first when there is a question to step back to, and Shift+Tab wraps
    // round to the last button shown, Cancel (a page of options has no
    // Send).
    focus::make_single_tab_stop(
        &list,
        {
            let back = dialog.ui.back.clone();
            let cancel = dialog.ui.cancel.clone();
            move || {
                Some(if back.is_visible() {
                    back.clone().upcast()
                } else {
                    cancel.clone().upcast()
                })
            }
        },
        {
            let cancel = dialog.ui.cancel.clone();
            move || Some(cancel.clone().upcast())
        },
    );
    focus::ignore_horizontal_arrows(&list);
    announce_page(
        dialog,
        &t!("report-reasons-page", name = name.as_str(), count = count),
    );
    focus::focus_list(&list);
}

fn render_comment(dialog: &Rc<Dialog>, is_optional: bool) {
    dialog.ui.send.set_visible(true);
    set_send_enabled(dialog, is_optional);

    let name = &tg_summary::report_comment_label(is_optional);
    let label = gtk::Label::builder().label(name).xalign(0.0).build();
    dialog.ui.body.append(&label);

    let view = gtk::TextView::builder()
        .wrap_mode(gtk::WrapMode::WordChar)
        .accepts_tab(false)
        .build();
    // A `GtkTextView` renames itself from its own contents, so the name comes
    // from the relation to a real label rather than from a `Label` property.
    view.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
    // Said with the box when it takes focus, and shown below it for the eye.
    let info = tg_summary::report_comment_info(&dialog.kind);
    view.update_property(&[gtk::accessible::Property::Description(&info)]);
    let scroller = gtk::ScrolledWindow::builder()
        .child(&view)
        .vexpand(true)
        .min_content_height(120)
        .hscrollbar_policy(gtk::PolicyType::Never)
        .build();
    dialog.ui.body.append(&scroller);

    let info = gtk::Label::builder()
        .label(info)
        .wrap(true)
        .xalign(0.0)
        .build();
    dialog.ui.body.append(&info);

    view.buffer().connect_changed({
        let dialog = Rc::downgrade(dialog);
        move |buffer| {
            let Some(dialog) = dialog.upgrade() else {
                return;
            };
            let text = buffer_text(buffer);
            dialog.flow.borrow_mut().set_comment_draft(&text);
            let length = text.chars().count();
            let over = length.saturating_sub(MAX_REPORT_TEXT);
            if over > 0 {
                // Refused rather than truncated: a comment silently cut in
                // half would report something the user did not write.
                dialog.ui.status.set_label(&t!(
                    "report-comment-too-long",
                    over = over,
                    max = MAX_REPORT_TEXT
                ));
                set_send_enabled(&dialog, false);
            } else {
                dialog.ui.status.set_label("");
                set_send_enabled(&dialog, is_optional || !text.trim().is_empty());
            }
        }
    });
    // What was written here before — before Back, or before the walk went
    // through selection mode — comes back with the page. Put in after the
    // handler is connected, so Send and the length check follow it.
    let draft = dialog.flow.borrow().comment_draft().to_owned();
    if !draft.is_empty() {
        view.buffer().set_text(&draft);
    }
    dialog.comment_view.replace(Some(view.clone()));

    announce_page(dialog, name);
    view.grab_focus();
}

fn submit_comment(dialog: &Rc<Dialog>) {
    // Checked before the flow is touched: `comment` rewrites the pending
    // request, which must stay the one in flight until its answer is in.
    if dialog.busy.get() {
        return;
    }
    let Some(view) = dialog.comment_view.borrow().clone() else {
        return;
    };
    let text = buffer_text(&view.buffer());
    if text.chars().count() > MAX_REPORT_TEXT {
        return;
    }
    if !dialog.flow.borrow_mut().comment(&text) {
        return;
    }
    step(dialog);
}

fn go_back(dialog: &Rc<Dialog>) {
    if dialog.busy.get() {
        return;
    }
    let restored = dialog.flow.borrow_mut().back().cloned();
    if let Some(prompt) = restored {
        render(dialog, &prompt);
    }
}

/// Escape closes, Alt+Left steps back. Both are captured at the window so a
/// list or a text view cannot swallow them first.
fn wire_keys(dialog: &Rc<Dialog>) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed({
        let dialog = Rc::downgrade(dialog);
        move |_, key, _, state| {
            let Some(dialog) = dialog.upgrade() else {
                return glib::Propagation::Proceed;
            };
            handle_key(&dialog, key, state)
        }
    });
    dialog.ui.window.add_controller(keys);
}

fn handle_key(
    dialog: &Rc<Dialog>,
    key: gtk::gdk::Key,
    state: gtk::gdk::ModifierType,
) -> glib::Propagation {
    match key {
        // The comment box's own context menu is a popover in this window,
        // and its Escape is its own (invariant 62).
        gtk::gdk::Key::Escape if !focus::focus_is_inside_popover(&dialog.ui.window) => {
            dialog.ui.window.close();
            glib::Propagation::Stop
        }
        gtk::gdk::Key::Left if state.contains(gtk::gdk::ModifierType::ALT_MASK) => {
            if dialog.ui.back.is_visible() {
                go_back(dialog);
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
        _ => glib::Propagation::Proceed,
    }
}

/// The page changed under a focus that has not moved yet, so nothing in GTK
/// or AT-SPI marks it. `Info`, not `Chatter`: this is state the user cannot
/// otherwise perceive.
fn announce_page(dialog: &Rc<Dialog>, what: &str) {
    let heading = dialog.flow.borrow().heading().to_owned();
    dialog.announcer.announce(
        Class::Info,
        &t!("report-page", heading = heading, page = what),
    );
}

fn set_controls_sensitive(dialog: &Rc<Dialog>, sensitive: bool) {
    dialog.ui.back.set_sensitive(sensitive);
    // Send returns to what the page decided, not to "enabled": a comment page
    // whose box is still empty must not offer to send nothing.
    dialog
        .ui
        .send
        .set_sensitive(sensitive && dialog.send_enabled.get());
    dialog.ui.body.set_sensitive(sensitive);
}

fn set_send_enabled(dialog: &Rc<Dialog>, enabled: bool) {
    dialog.send_enabled.set(enabled);
    dialog.ui.send.set_sensitive(enabled && !dialog.busy.get());
}

fn buffer_text(buffer: &gtk::TextBuffer) -> String {
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), false)
        .to_string()
}

fn clear(container: &gtk::Box) {
    while let Some(child) = container.first_child() {
        container.remove(&child);
    }
}
