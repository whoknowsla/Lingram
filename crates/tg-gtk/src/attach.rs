//! The Attach menu: send a photo, send a file, create a poll, send a
//! contact.
//!
//! What the menu offers is decided in `tg_core::actions::attach_menu` from
//! `tg_core::permissions::attach_rights`, so the menu, the Ctrl+Shift+A
//! shortcut and the button's own visibility cannot disagree about what this
//! chat allows — the same rule the message context menu follows.
//!
//! Two accessibility decisions run through this file:
//!
//! * **The file chooser is `gtk::FileDialog`, not a hand-built browser.** It
//!   is the desktop's own dialog (portal-backed), already known to Orca, and
//!   already keyboard-complete. Reimplementing it would mean reimplementing
//!   its accessibility too, worse.
//! * **The poll dialog refuses rather than warns.** Its Create button is off
//!   until the poll is valid, and a `Status` label says which problem is in
//!   the way, so a screen-reader user never sends a poll that TDLib will
//!   reject after the dialog has already closed.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use gtk::gio;
use tg_core::actions::{attach_menu, AttachAction, MenuEntry};
use tg_core::permissions::AttachRights;
use tg_core::poll::{PollDraft, MAX_OPTION_CHARS, MAX_QUESTION_CHARS, MIN_OPTIONS};
use tg_core::types::{ChatId, MessageId};
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::menu::{self, Anchor, MenuItem};

/// A callback that can call itself once the closure exists: the answer-row
/// builder appends the next row, and the row it appends must be able to do
/// the same.
type SelfReferentialAction = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

/// Everything one attach action needs. Rebuilt per invocation because the
/// open chat and the composer's reply header both change under it.
pub struct Ctx {
    pub session: Arc<Session>,
    pub window: gtk::Window,
    pub announcer: Announcer,
    pub chat_id: ChatId,
    pub topic: Option<tg_core::types::MessageTopic>,
    pub reply_to: Option<MessageId>,
    /// What this chat allows. Carried here because the send dialog needs it
    /// too: the compressed/unchanged toggle may only offer a mode the chat
    /// actually permits.
    pub rights: AttachRights,
    /// Tells the chat surface that a modal is up, so Escape belongs to the
    /// dialog and not to the Escape ladder.
    pub set_modal: Rc<dyn Fn(bool)>,
    /// Puts focus back where the user left it once the menu or dialog is
    /// gone. Focus that silently stays on a destroyed widget is the worst
    /// outcome here — the user hears nothing at all.
    pub restore_focus: Rc<dyn Fn()>,
}

/// Opens the attach menu under `anchor`. Does nothing when the chat allows
/// no attachment at all, which is also when the button does not exist.
pub fn present_menu(anchor: &gtk::Widget, ctx: Ctx) {
    let entries = attach_menu(ctx.rights);
    if entries.is_empty() {
        return;
    }
    // An activated id is looked up among what this menu offered, so the menu
    // and what its items do come from the one list.
    let offered = MenuEntry::actions(&entries);
    let lines = menu::lines(&entries, |action| MenuItem {
        id: action.id().to_owned(),
        label: action.label().to_owned(),
        // The accelerator opens this menu; repeating it on every item would
        // teach the user that Ctrl+Shift+A picks Photo.
        accelerator: None,
    });

    let ctx = Rc::new(ctx);
    (ctx.set_modal)(true);
    let on_activate = {
        let ctx = Rc::clone(&ctx);
        move |id: &str| {
            let action = offered
                .iter()
                .copied()
                .find(|candidate| candidate.id() == id);
            match action {
                Some(AttachAction::Photo) => choose_and_send(Rc::clone(&ctx), Kind::Photo),
                Some(AttachAction::File) => choose_and_send(Rc::clone(&ctx), Kind::File),
                Some(AttachAction::Poll) => create_poll(Rc::clone(&ctx)),
                Some(AttachAction::Contact) => choose_contact(Rc::clone(&ctx)),
                Some(AttachAction::Location) => send_location(Rc::clone(&ctx)),
                None => {}
            }
        }
    };
    let on_closed = {
        let ctx = Rc::clone(&ctx);
        move || (ctx.set_modal)(false)
    };
    menu::present(
        anchor,
        Anchor::Widget(anchor),
        lines,
        &t!("attach-menu"),
        on_activate,
        on_closed,
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Photo,
    File,
}

impl Kind {
    fn dialog_title(self) -> String {
        match self {
            Kind::Photo => t!("attach-choose-photo"),
            Kind::File => t!("attach-choose-file"),
        }
    }

    /// The chooser failed for a reason other than being dismissed.
    fn not_chosen(self, error: &str) -> String {
        match self {
            Kind::Photo => t!("attach-photo-not-chosen", error = error),
            Kind::File => t!("attach-file-not-chosen", error = error),
        }
    }

    /// TDLib refused the send. `self` is the mode it was sent in, which the
    /// dialog's switch may have changed from the one chosen in the menu.
    fn not_sent(self, error: &str) -> String {
        match self {
            Kind::Photo => t!("attach-photo-not-sent", error = error),
            Kind::File => t!("attach-file-not-sent", error = error),
        }
    }
}

/// Asks for a file, then asks for the caption and the mode before sending.
///
/// The two steps are separate dialogs on purpose: `gtk::FileDialog` is the
/// desktop's own chooser and cannot carry extra fields, and bolting a caption
/// onto a file name is not something a file chooser is allowed to do. So the
/// picker comes first, then a dialog with the caption box and the "send as
/// file" toggle.
fn choose_and_send(ctx: Rc<Ctx>, kind: Kind) {
    let dialog = gtk::FileDialog::builder()
        .title(kind.dialog_title())
        .accept_label(t!("attach-choose"))
        .modal(true)
        .build();
    if kind == Kind::Photo {
        // A named filter beats an extension list: the chooser announces the
        // filter by this name.
        let images = gtk::FileFilter::new();
        images.set_name(Some(&t!("attach-images-filter")));
        images.add_mime_type("image/*");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&images);
        dialog.set_filters(Some(&filters));
        dialog.set_default_filter(Some(&images));
    }

    (ctx.set_modal)(true);
    let window = ctx.window.clone();
    dialog.open(Some(&window), gio::Cancellable::NONE, move |result| {
        (ctx.set_modal)(false);
        let file = match result {
            Ok(file) => file,
            Err(error) => {
                // Dismissing the chooser is not a failure worth speaking; it
                // arrives as the same error as a real one.
                if !error.matches(gtk::DialogError::Dismissed) {
                    ctx.announcer
                        .announce(Class::Urgent, &kind.not_chosen(&error.to_string()));
                }
                (ctx.restore_focus)();
                return;
            }
        };
        let Some(path) = file.path() else {
            ctx.announcer
                .announce(Class::Urgent, &t!("attach-no-local-file"));
            (ctx.restore_focus)();
            return;
        };
        // TDLib takes a local file by its path as a JSON string, which has to
        // be Unicode. A lossy conversion would hand it a path that does not
        // exist and turn the real reason into "file not found".
        let Some(path) = path.to_str().map(str::to_owned) else {
            ctx.announcer.announce(
                Class::Urgent,
                &kind.not_chosen(&t!("attach-path-not-unicode")),
            );
            (ctx.restore_focus)();
            return;
        };
        let name = std::path::Path::new(&path)
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
            .to_owned();
        confirm_and_send(Rc::clone(&ctx), kind, path, name);
    });
}

/// True when the name looks like an image. Guessed from the name alone —
/// `gio::content_type_guess` does no I/O, and the answer only decides whether
/// to *offer* the compression choice, never what is sent.
fn looks_like_an_image(file_name: &str) -> bool {
    let (content_type, _uncertain) =
        gio::functions::content_type_guess(Some(std::path::Path::new(file_name)), None);
    content_type.starts_with("image/")
}

/// The caption and mode dialog. Send stays available with an empty caption —
/// a caption is optional, and the dialog must not turn "send this file" into
/// a writing task.
fn confirm_and_send(ctx: Rc<Ctx>, kind: Kind, path: String, file_name: String) {
    let caption_limit = ctx.session.store.message_caption_length_max();

    let dialog = adw::AlertDialog::new(
        Some(&match kind {
            Kind::Photo => t!("attach-send-photo"),
            Kind::File => t!("attach-send-file"),
        }),
        Some(&file_name),
    );
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("send", &t!("attach-send"));
    dialog.set_response_appearance("send", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("send"));
    dialog.set_close_response("cancel");

    let caption = adw::EntryRow::builder().title(t!("attach-caption")).build();
    let group = adw::PreferencesGroup::new();
    group.add(&caption);

    // The "send as file" toggle, as one switch row. It is offered only when
    // the chat permits both modes and the file could plausibly be
    // compressed; otherwise the mode the user chose in the menu is the only
    // one available and a dead switch would just be a lie.
    let can_choose = ctx.rights.photo && ctx.rights.document && looks_like_an_image(&file_name);
    let as_file = adw::SwitchRow::builder()
        .title(t!("attach-as-file"))
        .subtitle(t!("attach-as-file-subtitle"))
        .active(kind == Kind::File)
        .visible(can_choose)
        .build();
    group.add(&as_file);

    let too_long = crate::widgets::status_label("");
    too_long.add_css_class("dim-label");
    too_long.set_visible(false);

    let form = gtk::Box::new(gtk::Orientation::Vertical, 12);
    form.append(&group);
    form.append(&too_long);
    dialog.set_extra_child(Some(&form));

    // TDLib counts a caption in UTF-16 code units and rejects an over-long
    // one after the dialog has closed, which is unattributable by ear.
    //
    // Weak: the entry is inside the dialog, so a strong dialog here would be
    // a cycle that kept both alive after closing (as in `create_poll`).
    caption.connect_changed({
        let dialog = dialog.downgrade();
        let too_long = too_long.downgrade();
        move |entry| {
            let (Some(dialog), Some(too_long)) = (dialog.upgrade(), too_long.upgrade()) else {
                return;
            };
            let length: usize = entry.text().encode_utf16().count();
            let over = length > caption_limit;
            if over {
                too_long.set_label(&t!("attach-caption-too-long"));
            } else {
                too_long.set_label("");
            }
            too_long.set_visible(over);
            dialog.set_response_enabled("send", !over);
        }
    });

    (ctx.set_modal)(true);
    glib::spawn_future_local(async move {
        let response = dialog.choose_future(Some(&ctx.window)).await;
        (ctx.set_modal)(false);
        (ctx.restore_focus)();
        if response != "send" {
            return;
        }
        let caption = caption.text().to_string();
        let compressed = if can_choose {
            !as_file.is_active()
        } else {
            kind == Kind::Photo
        };
        let sent_as = if compressed { Kind::Photo } else { Kind::File };
        ctx.announcer.announce(
            Class::Info,
            &tg_summary::attachment_sending(compressed, &file_name),
        );
        let result = if compressed {
            ctx.session
                .send_photo(ctx.chat_id, ctx.topic, ctx.reply_to, &path, &caption)
                .await
        } else {
            ctx.session
                .send_document(ctx.chat_id, ctx.topic, ctx.reply_to, &path, &caption)
                .await
        };
        if let Err(error) = result {
            ctx.announcer
                .announce(Class::Urgent, &sent_as.not_sent(&error.to_string()));
        }
    });
}

/// Asks for a location as latitude and longitude, checks it as it is typed,
/// and sends it. **Send** stays insensitive while the first problem is said
/// in the status line; Cancel is the closing answer.
fn send_location(ctx: Rc<Ctx>) {
    (ctx.set_modal)(true);
    let dialog = adw::AlertDialog::new(
        Some(&t!("attach-location-heading")),
        Some(&t!("attach-location-body")),
    );
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("send", &t!("attach-location-send"));
    dialog.set_response_appearance("send", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("send"));
    dialog.set_close_response("cancel");
    dialog.set_response_enabled("send", false);
    let latitude = adw::EntryRow::builder()
        .title(t!("attach-location-latitude"))
        .build();
    let longitude = adw::EntryRow::builder()
        .title(t!("attach-location-longitude"))
        .build();
    let fields = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    fields.update_property(&[gtk::accessible::Property::Label(&t!(
        "attach-location-heading"
    ))]);
    fields.append(&latitude);
    fields.append(&longitude);
    let status = crate::widgets::status_label("");
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.append(&fields);
    content.append(&status);
    dialog.set_extra_child(Some(&content));

    let check = {
        let dialog = dialog.downgrade();
        let latitude = latitude.downgrade();
        let longitude = longitude.downgrade();
        let status = status.downgrade();
        move || {
            let (Some(dialog), Some(latitude), Some(longitude), Some(status)) = (
                dialog.upgrade(),
                latitude.upgrade(),
                longitude.upgrade(),
                status.upgrade(),
            ) else {
                return;
            };
            let result = tg_core::location::parse_coordinates(&latitude.text(), &longitude.text());
            status.set_label(&match result {
                Ok(_) => String::new(),
                Err(problem) => tg_summary::coordinate_problem(problem),
            });
            dialog.set_response_enabled("send", result.is_ok());
        }
    };
    let check = Rc::new(check);
    for field in [&latitude, &longitude] {
        let check = Rc::clone(&check);
        field.connect_changed(move |_| check());
    }
    // Once at the start, so the status line says what is missing while Send
    // is still unavailable.
    check();
    glib::spawn_future_local(async move {
        let answer = dialog.choose_future(Some(&ctx.window)).await;
        (ctx.set_modal)(false);
        let coordinates = tg_core::location::parse_coordinates(&latitude.text(), &longitude.text());
        let (answer, Ok((lat, lon))) = (answer, coordinates) else {
            (ctx.restore_focus)();
            return;
        };
        if answer != "send" {
            (ctx.restore_focus)();
            return;
        }
        match ctx
            .session
            .send_location(ctx.chat_id, ctx.topic, ctx.reply_to, lat, lon)
            .await
        {
            Ok(()) => ctx
                .announcer
                .announce(Class::Info, &t!("attach-location-sent")),
            Err(error) => ctx.announcer.announce(
                Class::Urgent,
                &t!("attach-location-failed", error = error.to_string()),
            ),
        }
        (ctx.restore_focus)();
    });
}

/// The poll composer. One `EntryRow` per answer, plus one spare blank row so
/// another answer can be typed without hunting for an Add button — the spare
/// is dropped by `PollDraft::normalized` and never reaches TDLib.
fn create_poll(ctx: Rc<Ctx>) {
    let max_options = ctx.session.store.poll_answer_count_max();

    let dialog = adw::AlertDialog::new(Some(&t!("attach-poll-heading")), None);
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("create", &t!("common-create"));
    dialog.set_response_appearance("create", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("create"));
    dialog.set_close_response("cancel");

    let question = adw::EntryRow::builder()
        .title(t!("attach-poll-question"))
        .build();
    // A width hint only, sized to the longest question a poll may have; the
    // same goes for the answer rows below. The length itself is enforced by
    // `PollDraft::validate`, whose problem the status line says. Deliberately
    // not `set_max_length`: an entry that stops taking characters drops what
    // is typed or pasted past the limit without a word, where this dialog
    // refuses the poll and says why.
    question.set_max_width_chars(MAX_QUESTION_CHARS as i32);
    let question_group = adw::PreferencesGroup::new();
    question_group.add(&question);

    let answers_group = adw::PreferencesGroup::builder()
        .title(t!("attach-poll-answers"))
        .build();
    let answer_rows: Rc<RefCell<Vec<adw::EntryRow>>> = Rc::new(RefCell::new(Vec::new()));

    let anonymous = adw::SwitchRow::builder()
        .title(t!("attach-poll-anonymous"))
        .subtitle(t!("attach-poll-anonymous-subtitle"))
        .active(true)
        .build();
    let multiple = adw::SwitchRow::builder()
        .title(t!("attach-poll-multiple"))
        .subtitle(t!("attach-poll-multiple-subtitle"))
        .active(false)
        .build();
    let options_group = adw::PreferencesGroup::new();
    options_group.add(&anonymous);
    options_group.add(&multiple);

    // Says what is still missing. A Status role is read when its text
    // changes without moving focus, which is exactly right for a rule the
    // user runs into while typing.
    let problem_label = crate::widgets::status_label("");
    problem_label.add_css_class("dim-label");

    let form = gtk::Box::new(gtk::Orientation::Vertical, 12);
    form.append(&question_group);
    form.append(&answers_group);
    form.append(&options_group);
    form.append(&problem_label);
    dialog.set_extra_child(Some(&form));

    // Every handler below lives on a widget inside the dialog, so each one
    // holds the form *weakly*. A strong dialog, row or row list in any of them
    // is a cycle through the widget tree that nothing breaks: the dialog,
    // every row and every closure stayed alive after it closed, one more set
    // each time a poll was composed. The strong references are the future's
    // below, and they go when the dialog has answered.
    let read_draft = {
        let question = question.downgrade();
        let answer_rows = Rc::downgrade(&answer_rows);
        let anonymous = anonymous.downgrade();
        let multiple = multiple.downgrade();
        move || {
            Some(poll_draft(
                &question.upgrade()?,
                &answer_rows.upgrade()?.borrow(),
                &anonymous.upgrade()?,
                &multiple.upgrade()?,
            ))
        }
    };

    let revalidate: Rc<dyn Fn()> = {
        let dialog = dialog.downgrade();
        let problem_label = problem_label.downgrade();
        Rc::new(move || {
            let (Some(dialog), Some(problem_label), Some(draft)) =
                (dialog.upgrade(), problem_label.upgrade(), read_draft())
            else {
                return;
            };
            let text = match draft.validate(max_options) {
                Ok(()) => String::new(),
                Err(problem) => tg_summary::poll_problem_message(problem).to_owned(),
            };
            if problem_label.label() != text {
                problem_label.set_label(&text);
            }
            problem_label.set_visible(!text.is_empty());
            dialog.set_response_enabled("create", text.is_empty());
        })
    };

    // `add_answer_row` needs to call itself when the last row is filled, so
    // it goes through a cell rather than capturing itself — weakly, or the
    // cell would hold the closure that holds the cell.
    let add_answer_row: SelfReferentialAction = Rc::new(RefCell::new(None));
    {
        let answers_group = answers_group.downgrade();
        let answer_rows = Rc::downgrade(&answer_rows);
        let revalidate = Rc::clone(&revalidate);
        let add_again = Rc::downgrade(&add_answer_row);
        let adder: Rc<dyn Fn()> = Rc::new(move || {
            let (Some(answers_group), Some(answer_rows)) =
                (answers_group.upgrade(), answer_rows.upgrade())
            else {
                return;
            };
            let index = answer_rows.borrow().len();
            if index >= max_options {
                return;
            }
            let row = adw::EntryRow::builder()
                .title(t!("attach-poll-answer", number = index + 1))
                .build();
            row.set_max_width_chars(MAX_OPTION_CHARS as i32);
            row.connect_changed({
                let revalidate = Rc::clone(&revalidate);
                let add_again = add_again.clone();
                let answer_rows = Rc::downgrade(&answer_rows);
                move |row| {
                    // Typing into the last row reveals the next empty one, so
                    // the number of answers grows by typing rather than by
                    // finding a button.
                    let is_last = answer_rows
                        .upgrade()
                        .is_some_and(|rows| rows.borrow().last().is_some_and(|last| last == row));
                    if is_last && !row.text().trim().is_empty() {
                        // Taken out of the cell first: `add` borrows the row
                        // list, and a borrow of the cell held across the call
                        // would make any re-entry a `BorrowMutError`.
                        let add = add_again.upgrade().and_then(|cell| cell.borrow().clone());
                        if let Some(add) = add {
                            add();
                        }
                    }
                    revalidate();
                }
            });
            answers_group.add(&row);
            answer_rows.borrow_mut().push(row);
        });
        *add_answer_row.borrow_mut() = Some(Rc::clone(&adder));
        // Start with the minimum plus the spare, so the shape of the form is
        // obvious the first time it is read.
        for _ in 0..MIN_OPTIONS + 1 {
            adder();
        }
    }

    question.connect_changed({
        let revalidate = Rc::clone(&revalidate);
        move |_| revalidate()
    });
    for row in [&anonymous, &multiple] {
        row.connect_active_notify({
            let revalidate = Rc::clone(&revalidate);
            move |_| revalidate()
        });
    }
    revalidate();

    (ctx.set_modal)(true);
    glib::spawn_future_local(async move {
        // The form's owners for as long as the dialog is up; see above. The
        // fields are held here too, strongly — this future is on no widget —
        // so the answer is read from what the user filled in, never from a
        // field that might have gone, which would drop the poll unsaid.
        let _form = add_answer_row;
        let response = dialog.choose_future(Some(&ctx.window)).await;
        (ctx.set_modal)(false);
        (ctx.restore_focus)();
        if response != "create" {
            return;
        }
        let draft = poll_draft(&question, &answer_rows.borrow(), &anonymous, &multiple);
        if let Err(problem) = draft.validate(max_options) {
            ctx.announcer
                .announce(Class::Urgent, &tg_summary::poll_problem_message(problem));
            return;
        }
        ctx.announcer
            .announce(Class::Info, &t!("attach-poll-sending"));
        if let Err(error) = ctx
            .session
            .send_poll(ctx.chat_id, ctx.topic, ctx.reply_to, &draft)
            .await
        {
            ctx.announcer.announce(
                Class::Urgent,
                &t!("attach-poll-not-sent", error = error.to_string()),
            );
        }
    });
}

/// Picks one of the contacts and sends their card here. The list is read
/// first, in name order; typing narrows it by name or username.
fn choose_contact(ctx: Rc<Ctx>) {
    glib::spawn_future_local(async move {
        let mut users = match ctx.session.contacts().await {
            Ok(users) => users,
            Err(error) => {
                (ctx.restore_focus)();
                ctx.announcer.announce(
                    Class::Urgent,
                    &t!("contacts-read-failed", error = error.to_string()),
                );
                return;
            }
        };
        let my_id = ctx.session.store.my_id();
        users.retain(|user| tg_core::contacts::is_listed(user, my_id));
        let had_contacts = !users.is_empty();
        users.retain(tg_core::contacts::can_share);
        if users.is_empty() {
            (ctx.restore_focus)();
            // No contacts at all, or only ones whose card says nothing: bots
            // and deleted accounts. The two are told apart.
            ctx.announcer.announce(
                Class::Info,
                &if had_contacts {
                    t!("attach-contact-none-shareable")
                } else {
                    t!("contacts-status-empty")
                },
            );
            return;
        }
        tg_core::contacts::sort(&mut users, tg_core::contacts::ContactSort::Name);
        present_contact_picker(ctx, users);
    });
}

fn present_contact_picker(ctx: Rc<Ctx>, users: Vec<tg_core::types::User>) {
    let window = gtk::Window::builder()
        .transient_for(&ctx.window)
        .modal(true)
        .title(t!("attach-contact-title"))
        .default_width(420)
        .default_height(520)
        .build();
    ctx.announcer.add_root(&window);
    let search = gtk::SearchEntry::builder()
        .placeholder_text(t!("contacts-search-placeholder"))
        .build();
    search.update_property(&[
        gtk::accessible::Property::Label(&t!("contacts-search-label")),
        gtk::accessible::Property::Description(&t!("contacts-search-description")),
    ]);
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::Single)
        .css_classes(["card-list"])
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label(&t!("attach-contact-list")),
        gtk::accessible::Property::Description(&t!("attach-contact-list-description")),
    ]);
    let now = glib::real_time() / 1_000_000;
    let users = Rc::new(users);
    // How many are shown, said where Contacts says it, and aloud when a
    // search finds nobody: a list that empties in silence says nothing.
    let status = crate::widgets::status_label(tg_summary::contacts_status(
        users.len(),
        tg_core::contacts::online_count(&users),
        false,
    ));
    status.add_css_class("dim-label");
    // The query as last typed, folded once per edit rather than per row.
    let query = Rc::new(RefCell::new(String::new()));
    for user in users.iter() {
        crate::widgets::append_narration_row(&list, &tg_summary::contact_row_label(user, now));
    }
    crate::focus::ignore_horizontal_arrows(&list);
    // One Tab stop for the whole list (accessibility rule 4), with the search
    // on either side of it: GTK would otherwise make every contact a stop,
    // and the way back to the search one Shift+Tab per row. Weakly, because
    // the search's handlers hold the list.
    {
        let next = search.downgrade();
        let previous = search.downgrade();
        crate::focus::make_single_tab_stop(
            &list,
            move || next.upgrade().map(Cast::upcast),
            move || previous.upgrade().map(Cast::upcast),
        );
    }
    {
        let users = Rc::clone(&users);
        let query = Rc::clone(&query);
        list.set_filter_func(move |row| {
            let query = query.borrow();
            if query.is_empty() {
                return true;
            }
            // A row that maps to no contact is hidden, never matched.
            usize::try_from(row.index())
                .ok()
                .and_then(|index| users.get(index))
                .is_some_and(|user| matches_query(user, &query))
        });
    }
    {
        let list = list.downgrade();
        let status = status.downgrade();
        let users = Rc::clone(&users);
        let announcer = ctx.announcer.clone();
        search.connect_search_changed(move |entry| {
            let typed = entry.text().trim().to_lowercase();
            *query.borrow_mut() = typed.clone();
            if let Some(list) = list.upgrade() {
                list.invalidate_filter();
            }
            let shown: Vec<_> = users
                .iter()
                .filter(|user| typed.is_empty() || matches_query(user, &typed))
                .cloned()
                .collect();
            let said = tg_summary::contacts_status(
                shown.len(),
                tg_core::contacts::online_count(&shown),
                !typed.is_empty(),
            );
            if let Some(status) = status.upgrade() {
                status.set_label(&said);
            }
            if !typed.is_empty() && shown.is_empty() {
                announcer.announce(Class::Info, &said);
            }
        });
    }
    let keys = gtk::EventControllerKey::new();
    {
        let list = list.downgrade();
        keys.connect_key_pressed(move |_, key, _, _| {
            if matches!(key, gtk::gdk::Key::Down | gtk::gdk::Key::KP_Down)
                && list
                    .upgrade()
                    .is_some_and(|list| crate::focus::focus_list(&list))
            {
                return glib::Propagation::Stop;
            }
            glib::Propagation::Proceed
        });
    }
    search.add_controller(keys);

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&list)
        .vexpand(true)
        .build();
    let content = crate::widgets::dialog_content(8);
    content.append(&search);
    content.append(&status);
    content.append(&scroller);
    window.set_child(Some(&content));

    {
        let ctx = Rc::clone(&ctx);
        let window = window.downgrade();
        list.connect_row_activated(move |_, row| {
            let Some(user) = usize::try_from(row.index())
                .ok()
                .and_then(|index| users.get(index))
                .cloned()
            else {
                return;
            };
            if let Some(window) = window.upgrade() {
                window.close();
            }
            let ctx = Rc::clone(&ctx);
            glib::spawn_future_local(async move {
                let name = tg_summary::contact_name(&user);
                match ctx
                    .session
                    .send_contact(ctx.chat_id, ctx.topic, ctx.reply_to, &user)
                    .await
                {
                    Ok(()) => ctx.announcer.announce(
                        Class::Info,
                        &t!("contacts-shared-unnamed", name = name.as_str()),
                    ),
                    Err(error) => {
                        tracing::warn!(%error, to_chat_id = ctx.chat_id, "sending a contact failed");
                        ctx.announcer.announce(
                            Class::Urgent,
                            &t!("contacts-share-failed", error = error.to_string()),
                        );
                    }
                }
            });
        });
    }
    {
        let ctx = Rc::clone(&ctx);
        window.connect_close_request(move |_| {
            (ctx.set_modal)(false);
            (ctx.restore_focus)();
            glib::Propagation::Proceed
        });
    }
    crate::focus::wire_escape(&window);
    (ctx.set_modal)(true);
    window.present();
    // The search first, as in every picker: Down moves into the list.
    search.grab_focus();
}

/// Whether a contact's name or one of their usernames holds `query`, which
/// is already folded to lower case.
fn matches_query(user: &tg_core::types::User, query: &str) -> bool {
    user.full_name().to_lowercase().contains(query)
        || user
            .usernames
            .iter()
            .any(|name| name.to_lowercase().contains(query))
}

/// The poll as the form reads now: the question, every answer row (the
/// spare blank one included; `PollDraft::normalized` drops it) and the two
/// switches.
fn poll_draft(
    question: &adw::EntryRow,
    answers: &[adw::EntryRow],
    anonymous: &adw::SwitchRow,
    multiple: &adw::SwitchRow,
) -> PollDraft {
    PollDraft {
        question: question.text().to_string(),
        options: answers.iter().map(|row| row.text().to_string()).collect(),
        anonymous: anonymous.is_active(),
        multiple_answers: multiple.is_active(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each failure is a whole sentence of its own, not "The {noun} could
    /// not be sent", so Turkish can put the noun where it belongs.
    #[test]
    fn failures_are_whole_sentences_in_english_and_turkish() {
        assert_eq!(
            Kind::Photo.not_sent("too big"),
            "The photo could not be sent: too big"
        );
        assert_eq!(
            Kind::File.not_chosen("gone"),
            "The file could not be chosen: gone"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                Kind::Photo.not_sent("too big"),
                "Fotoğraf gönderilemedi: too big"
            );
            assert_eq!(Kind::File.not_chosen("gone"), "Dosya seçilemedi: gone");
            assert_eq!(t!("attach-poll-answer", number = 3_usize), "Seçenek 3");
        });
    }
}
