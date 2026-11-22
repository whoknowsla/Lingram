//! Settings > Keyboard shortcuts: a list of the shortcut categories, a page
//! per category listing its shortcuts, and the editor that captures a new
//! one.
//!
//! The editor is a window of its own because it is a mode: while it is open
//! every key belongs to it, Tab and Enter included, and a separate window is
//! the one container that says so — the screen reader hears it open and
//! close, and nothing behind it can react to a key meant for it. Its rules
//! are `tg_core::shortcuts::Capture`: a modifier on its own or a key the
//! command may not have is ignored in silence; a chord is said once; Enter
//! confirms it, or restores the default when nothing is held; Escape leaves
//! everything as it was. Every sentence is `tg-summary`'s.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use adw::prelude::*;
use tg_core::shortcuts::{
    Capture, CaptureStep, Category as ShortcutCategory, Command, Keymap, Overrides,
};
use tg_i18n::t;

use super::{category, Category};
use crate::announcer::{Announcer, Class};
use crate::focus;
use crate::prefs::Prefs;
use crate::widgets::{append_labelled_row, append_narration_row, dialog_content, page_shell};

/// What these pages need. None of it belongs to an account — shortcuts are
/// the application's — which is also what lets the accessibility fixture
/// build the real pages without one.
#[derive(Clone)]
pub(crate) struct Env {
    pub prefs: Prefs,
    pub announcer: Announcer,
    /// The window the editor and the Reset all question open over.
    pub window: gtk::Window,
}

/// One command's row, kept so a change can be written into it in place: a
/// list rebuilt under the reading cursor loses the user's place in it.
struct CommandRow {
    command: Command,
    row: gtk::ListBoxRow,
}

pub(super) fn build(env: &Env, view: &adw::NavigationView) -> Category {
    let env = &Rc::new(env.clone());
    let page = category(
        "keyboard-shortcuts",
        &t!("settings-shortcuts-title"),
        &t!("settings-shortcuts-subtitle"),
    )
    .with_icon(&["input-keyboard-symbolic"], 1);

    let categories = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    categories.update_property(&[
        gtk::accessible::Property::Label(&t!("settings-shortcuts-categories-label")),
        gtk::accessible::Property::Description(&t!("settings-shortcuts-categories-description")),
    ]);
    focus::ignore_horizontal_arrows(&categories);

    let mut category_rows = Vec::new();
    let mut command_rows = Vec::new();
    for shortcut_category in ShortcutCategory::ALL {
        let row = append_narration_row(&categories, "");
        row.update_property(&[gtk::accessible::Property::Description(&t!(
            "settings-category-row-description"
        ))]);
        let (sub_page, rows) = category_page(env, shortcut_category);
        view.add(&sub_page);
        // Back from a category lands on the row it was opened from.
        sub_page.connect_hidden({
            let row = row.clone();
            move |_| {
                row.grab_focus();
            }
        });
        category_rows.push((shortcut_category, row));
        command_rows.extend(rows);
    }
    {
        // Weak: the view holds the page this list is on.
        let view = view.downgrade();
        categories.connect_row_activated(move |_, row| {
            let Some(shortcut_category) = ShortcutCategory::ALL.get(row.index() as usize) else {
                return;
            };
            if let Some(view) = view.upgrade() {
                view.push_by_tag(&page_tag(*shortcut_category));
            }
        });
    }

    let reset_all = gtk::Button::builder()
        .label(t!("settings-shortcuts-reset-all"))
        .halign(gtk::Align::Start)
        .margin_top(12)
        .build();
    reset_all.update_property(&[gtk::accessible::Property::Description(&t!(
        "settings-shortcuts-reset-all-description"
    ))]);
    reset_all.add_css_class("destructive-action");
    reset_all.connect_clicked({
        let env = Rc::clone(env);
        move |_| reset_everything(&env)
    });

    // The list is one Tab stop: Tab leaves it for Reset all, whichever row
    // the reading cursor is on, and Shift+Tab from the button comes back.
    // Each holds the other weakly: two siblings holding each other strongly
    // from their own key handlers would never be freed.
    focus::make_single_tab_stop(
        &categories,
        {
            let reset_all = reset_all.downgrade();
            move || reset_all.upgrade().map(Cast::upcast)
        },
        || None,
    );
    focus::make_single_tab_stop(&reset_all, || None, {
        let categories = categories.downgrade();
        move || {
            categories
                .upgrade()
                .map(|categories| focus::list_focus_widget(&categories))
        }
    });

    page.add_row(&categories);
    page.add_row(&reset_all);

    // Written from the keymap now and after every change, wherever it came
    // from: this editor, Reset all, or another account's Settings page. The
    // rows are held weakly: the preferences outlive this page, and a
    // listener holding its rows would keep the whole page alive — and keep
    // rewriting it — after the account it belongs to is gone.
    let category_rows: Vec<_> = category_rows
        .into_iter()
        .map(|(shortcut_category, row)| (shortcut_category, row.downgrade()))
        .collect();
    let command_rows: Vec<_> = command_rows.iter().map(Rc::downgrade).collect();
    let listener = env.prefs.connect_changed_until({
        let keymap_of = env.prefs.clone();
        // What the rows were last written from. Every preference change is
        // heard here — the volume, the theme — and rewriting the name of the
        // row under the reading cursor for one that is not about shortcuts
        // can have it read out again for nothing.
        let drawn: RefCell<Option<Overrides>> = RefCell::new(None);
        move |settings| {
            if drawn.borrow().as_ref() == Some(&settings.shortcuts) {
                return;
            }
            *drawn.borrow_mut() = Some(settings.shortcuts.clone());
            let keymap = keymap_of.keymap();
            for (shortcut_category, row) in &category_rows {
                if let Some(row) = row.upgrade() {
                    let label =
                        tg_summary::shortcut_category_row_label(&keymap, *shortcut_category);
                    set_row_text(&row, &label, &label);
                }
            }
            for command_row in command_rows.iter().filter_map(Weak::upgrade) {
                describe_command_row(&keymap, &command_row);
            }
        }
    });
    // The listener goes with the page. Settings are built per account and
    // thrown away with it, and one left behind each time would be called on
    // every preference change for good — holding the preferences it lives
    // in, so they could never be freed either.
    categories.connect_destroy({
        let prefs = env.prefs.clone();
        move |_| prefs.disconnect(listener)
    });
    page
}

pub(super) fn page_tag(shortcut_category: ShortcutCategory) -> String {
    format!("shortcuts-{}", shortcut_category.id())
}

/// The title of a category's page: "General shortcuts".
fn category_title(shortcut_category: ShortcutCategory) -> String {
    t!(
        "settings-shortcuts-category-title",
        category = tg_summary::shortcut_category_label(shortcut_category)
    )
}

/// One category's page: its shortcuts, one row each. Enter on a row opens the
/// editor.
fn category_page(
    env: &Rc<Env>,
    shortcut_category: ShortcutCategory,
) -> (adw::NavigationPage, Vec<Rc<CommandRow>>) {
    let title = category_title(shortcut_category);

    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label(&title),
        gtk::accessible::Property::Description(&t!("settings-shortcuts-list-description")),
    ]);
    focus::ignore_horizontal_arrows(&list);

    let rows: Vec<Rc<CommandRow>> = shortcut_category
        .commands()
        .into_iter()
        .map(|command| {
            let row = append_labelled_row(&list, "", "", true);
            row.update_property(&[gtk::accessible::Property::Description(&t!(
                "settings-shortcuts-row-description"
            ))]);
            Rc::new(CommandRow { command, row })
        })
        .collect();
    {
        let env = Rc::clone(env);
        let rows = rows.clone();
        // One editor at a time: a held Enter repeats before the first editor
        // has taken the keyboard, and would open a second one behind it.
        let editing = Rc::new(Cell::new(false));
        list.connect_row_activated(move |_, activated| {
            if editing.get() {
                return;
            }
            if let Some(command_row) = rows.iter().find(|row| &row.row == activated) {
                editing.set(true);
                edit(&env, command_row, &editing);
            }
        });
    }

    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.set_margin_top(12);
    column.set_margin_bottom(12);
    column.set_margin_start(12);
    column.set_margin_end(12);
    column.append(&list);
    // Not a stop of its own: the rows are, and an unnamed scroll pane
    // between the header and the list is a Tab that says nothing.
    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&column)
        .focusable(false)
        .vexpand(true)
        .build();
    let page = adw::NavigationPage::builder()
        .child(&page_shell(&scroller, &title))
        .title(&title)
        .tag(page_tag(shortcut_category))
        .build();
    (page, rows)
}

fn describe_command_row(keymap: &Keymap, command_row: &CommandRow) {
    let command = command_row.command;
    let visible = t!(
        "settings-shortcuts-row",
        command = tg_summary::shortcut_command_label(command),
        chord = tg_summary::shortcut_row_value(keymap, command)
    );
    let narration = tg_summary::shortcut_row_label(keymap, command);
    set_row_text(&command_row.row, &visible, &narration);
}

/// Rewrites a row built by `append_labelled_row`: its accessible name and
/// the presentation-only label inside it.
fn set_row_text(row: &gtk::ListBoxRow, visible: &str, narration: &str) {
    if let Some(label) = row.child().and_downcast::<gtk::Label>() {
        label.set_label(visible);
    }
    row.update_property(&[gtk::accessible::Property::Label(narration)]);
}

/// Reset all: asks first, because it undoes every change at once, unless
/// there is nothing to undo — then it only says so.
fn reset_everything(env: &Rc<Env>) {
    if !env.prefs.keymap().is_customized() {
        env.announcer
            .announce(Class::Info, &tg_summary::shortcuts_reset_all_done(false));
        return;
    }
    let env = Rc::clone(env);
    glib::spawn_future_local(async move {
        let confirmed = super::confirm_in(
            &env.window,
            &tg_summary::shortcuts_reset_all_heading(),
            &tg_summary::shortcuts_reset_all_body(),
            &t!("settings-shortcuts-reset"),
        )
        .await;
        if !confirmed {
            return;
        }
        env.prefs.update(|settings| settings.shortcuts.reset_all());
        env.announcer
            .announce(Class::Info, &tg_summary::shortcuts_reset_all_done(true));
    });
}

/// Opens the editor for one command.
fn edit(env: &Rc<Env>, command_row: &Rc<CommandRow>, editing: &Rc<Cell<bool>>) {
    let command = command_row.command;
    let label = tg_summary::shortcut_command_label(command);
    let window = gtk::Window::builder()
        .transient_for(&env.window)
        .modal(true)
        .title(t!(
            "settings-shortcuts-editor-title",
            command = label.as_str()
        ))
        .default_width(420)
        .resizable(false)
        .build();

    let content = dialog_content(12);
    let heading = gtk::Label::builder()
        .label(label)
        .xalign(0.0)
        .css_classes(["title-3"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    let current = gtk::Label::builder()
        .label(t!(
            "settings-shortcuts-current",
            chord = tg_summary::shortcut_row_value(&env.prefs.keymap(), command)
        ))
        .xalign(0.0)
        .wrap(true)
        .build();
    // Not a Status node on purpose: the chord is announced once, and a live
    // region changing with it would say it a second time.
    let held = gtk::Label::builder()
        .label(t!("settings-shortcuts-press"))
        .xalign(0.0)
        .wrap(true)
        .css_classes(["title-2"])
        .build();
    content.append(&heading);
    content.append(&current);
    content.append(&held);

    // For a pointer. None of them takes focus: every key in this window is
    // the editor's, and a focused button would take Enter and Space from it.
    let buttons = crate::widgets::button_row();
    let cancel = pointer_button(&t!("common-cancel"));
    let restore = pointer_button(&t!("settings-shortcuts-restore-default"));
    let save = pointer_button(&t!("common-save"));
    save.set_sensitive(false);
    save.add_css_class("suggested-action");
    buttons.append(&cancel);
    buttons.append(&restore);
    buttons.append(&save);
    content.append(&buttons);
    window.set_child(Some(&content));

    let capture = Rc::new(RefCell::new(Capture::default()));
    let apply: Rc<dyn Fn(CaptureStep)> = Rc::new({
        let env = Rc::clone(env);
        let command_row = Rc::clone(command_row);
        let window = window.downgrade();
        let capture = Rc::clone(&capture);
        let held = held.clone();
        let save = save.clone();
        move |step| {
            let Some(window) = window.upgrade() else {
                return;
            };
            match step {
                CaptureStep::Ignore => {}
                CaptureStep::Hold(chord) => {
                    let keymap = env.prefs.keymap();
                    held.set_label(&t!(
                        "settings-shortcuts-held",
                        chord = tg_summary::chord_visible(&chord)
                    ));
                    save.set_sensitive(true);
                    env.announcer.announce(
                        Class::Navigation,
                        &tg_summary::shortcut_held(&keymap, command, &chord),
                    );
                    *capture.borrow_mut() = Capture::Holding(chord);
                }
                CaptureStep::Confirm(chord) => {
                    let mut assigned = None;
                    env.prefs.update(|settings| {
                        assigned = settings.shortcuts.assign(command, chord.clone());
                    });
                    let Some(losers) = assigned else {
                        // Refused, and nothing changed. The capture should
                        // never hold such a chord, but if it and `assign` ever
                        // disagree, the editor stays open and says so rather
                        // than closing as if it had saved.
                        held.set_label(&t!("settings-shortcuts-press"));
                        save.set_sensitive(false);
                        *capture.borrow_mut() = Capture::Waiting;
                        env.announcer.announce(
                            Class::Urgent,
                            &tg_summary::shortcut_refused(command, &chord),
                        );
                        return;
                    };
                    finish(&window, &command_row);
                    if let Some(taken) = tg_summary::shortcut_taken_from(&losers) {
                        env.announcer.announce(Class::Info, &taken);
                    }
                }
                CaptureStep::Reset => {
                    let mut losers = Vec::new();
                    env.prefs
                        .update(|settings| losers = settings.shortcuts.reset(command));
                    finish(&window, &command_row);
                    env.announcer.announce(
                        Class::Info,
                        &tg_summary::shortcut_restored(command, &losers),
                    );
                }
                CaptureStep::Cancel => finish(&window, &command_row),
            }
        }
    });

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    // Not armed until a key is released or another key pressed: the Enter
    // or Space that opened the editor may still be held, repeating
    // (`shortcuts::may_be_opening_key`).
    let armed = Rc::new(Cell::new(false));
    keys.connect_key_pressed({
        let apply = Rc::clone(&apply);
        let capture = Rc::clone(&capture);
        let armed = Rc::clone(&armed);
        move |controller, key, _, state| {
            let chord = crate::keymap::chord_of(controller, key, state);
            if !armed.get() && tg_core::shortcuts::may_be_opening_key(chord.as_ref()) {
                return glib::Propagation::Stop;
            }
            armed.set(true);
            let step = capture.borrow().step(command, chord.as_ref());
            apply(step);
            // Every key is the editor's, refused ones too: Tab must not walk
            // out of it and Enter must not reach a button.
            glib::Propagation::Stop
        }
    });
    keys.connect_key_released(move |_, _, _, _| armed.set(true));
    window.add_controller(keys);

    cancel.connect_clicked({
        let apply = Rc::clone(&apply);
        move |_| apply(CaptureStep::Cancel)
    });
    restore.connect_clicked({
        let apply = Rc::clone(&apply);
        move |_| apply(CaptureStep::Reset)
    });
    save.connect_clicked({
        let apply = Rc::clone(&apply);
        let capture = Rc::clone(&capture);
        move |_| {
            let held = match &*capture.borrow() {
                Capture::Holding(chord) => Some(chord.clone()),
                Capture::Waiting => None,
            };
            if let Some(chord) = held {
                apply(CaptureStep::Confirm(chord));
            }
        }
    });
    window.connect_close_request({
        let command_row = Rc::clone(command_row);
        move |_| {
            command_row.row.grab_focus();
            glib::Propagation::Proceed
        }
    });
    // The one-editor latch is let go when the window goes, however it goes:
    // `close-request` is not emitted for a window destroyed any other way,
    // and a latch left set would leave every row of the list unopenable.
    window.connect_destroy({
        let editing = Rc::clone(editing);
        move |_| editing.set(false)
    });

    // Announced from this window, which is the one the screen reader is in;
    // and only once it is active, or the prompt would be spoken over — and
    // lost under — the window's own arrival.
    env.announcer.add_root(&window);
    let prompt = tg_summary::shortcut_capture_prompt(command);
    let prompted = Rc::new(Cell::new(false));
    window.connect_is_active_notify({
        let announcer = env.announcer.clone();
        let prompted = Rc::clone(&prompted);
        let prompt = prompt.clone();
        move |window| {
            if window.is_active() && !prompted.replace(true) {
                announcer.announce(Class::Navigation, &prompt);
            }
        }
    });
    window.present();
    if window.is_active() && !prompted.replace(true) {
        env.announcer.announce(Class::Navigation, &prompt);
    }
}

/// A button the pointer can use and the keyboard never lands on.
fn pointer_button(label: &str) -> gtk::Button {
    gtk::Button::builder()
        .label(label)
        .focusable(false)
        .focus_on_click(false)
        .build()
}

/// Closes the editor and puts focus back on the row it was opened from,
/// which by now reads the shortcut that is in force.
fn finish(window: &gtk::Window, command_row: &CommandRow) {
    window.close();
    command_row.row.grab_focus();
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_i18n::with_language;

    #[test]
    fn category_pages_are_titled_in_both_languages() {
        assert_eq!(
            category_title(ShortcutCategory::History),
            "Message history shortcuts"
        );
        with_language("tr", || {
            assert_eq!(
                category_title(ShortcutCategory::History),
                "Kısayollar: Mesaj geçmişi"
            );
            assert_eq!(
                t!("settings-shortcuts-editor-title", command = "Yanıtla"),
                "Kısayolu değiştir: Yanıtla"
            );
        });
    }
}
