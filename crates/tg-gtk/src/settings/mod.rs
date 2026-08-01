//! The Settings tab: collapsed categories that expand into their settings.
//!
//! Every category is a `gtk::Expander`, which assistive technology reads as
//! one control with a collapsed/expanded state — so the page opens as a short
//! list of eight names rather than a hundred controls to walk past, and each
//! category is one Enter away.
//!
//! Two rules run through the whole page:
//!
//! * **Server settings are read back, never assumed.** A category loads from
//!   TDLib each time it is expanded, because another device can change any of
//!   it at any moment (`design-lessons.md`).
//! * **One accessible control per setting.** Rows are libadwaita rows
//!   (`SwitchRow`, `ComboRow`, `EntryRow`), which carry their own labels,
//!   roles and states, so a screen reader reads "Message preview, switch, on"
//!   without any of it being hand-assembled.

mod account;
mod data;
mod devices;
mod dialogs;
mod local;
mod notifications;
mod privacy;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use tg_core::Session;

use crate::announcer::{Announcer, Class};
use crate::prefs::Prefs;

pub struct Settings {
    pub root: gtk::Widget,
}

pub(crate) struct Ctx {
    pub session: Arc<Session>,
    pub announcer: Announcer,
    pub prefs: Prefs,
    pub window: gtk::Window,
    /// True while values are being written into widgets from the server, so
    /// the change handlers do not echo them straight back.
    pub syncing: Cell<bool>,
}

impl Ctx {
    /// Runs `edit` with the echo guard raised.
    pub fn quietly(&self, edit: impl FnOnce()) {
        self.syncing.set(true);
        edit();
        self.syncing.set(false);
    }
}

pub fn build(
    session: &Arc<Session>,
    announcer: &Announcer,
    prefs: &Prefs,
    window: &gtk::Window,
) -> Settings {
    let ctx = Rc::new(Ctx {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        prefs: prefs.clone(),
        window: window.clone(),
        syncing: Cell::new(false),
    });

    let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
    column.set_margin_top(12);
    column.set_margin_bottom(12);
    column.set_margin_start(12);
    column.set_margin_end(12);
    for category in [
        account::build(&ctx),
        notifications::build(&ctx),
        privacy::build(&ctx),
        data::build(&ctx),
        devices::build(&ctx),
        local::appearance(&ctx),
        local::accessibility(&ctx),
        local::about(),
    ] {
        column.append(category.widget());
    }

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&column)
        .vexpand(true)
        .build();

    Settings {
        root: scroller.upcast(),
    }
}

// ---------------------------------------------------------------------------
// Shared building blocks
// ---------------------------------------------------------------------------

/// A collapsed category: one accessible control that expands into its
/// settings.
///
/// `adw::ExpanderRow` would be the obvious choice and is *not* used, because
/// it puts two expandable nodes with the same name into the accessibility
/// tree — its outer row and its inner header — so a screen reader meets every
/// category twice. `gtk::Expander` is a single node with an expanded state,
/// which is what the "one accessible node per row" invariant asks for.
#[derive(Clone)]
pub(crate) struct Category {
    pub expander: gtk::Expander,
    group: adw::PreferencesGroup,
}

pub(crate) fn category(title: &str, subtitle: &str) -> Category {
    let group = adw::PreferencesGroup::new();
    let expander = gtk::Expander::builder()
        .label(title)
        .child(&group)
        .margin_top(4)
        .margin_bottom(4)
        .build();
    // The description carries what a subtitle would have said; the label is
    // the category name alone so it stays short when spoken.
    expander.update_property(&[
        gtk::accessible::Property::Label(title),
        gtk::accessible::Property::Description(subtitle),
    ]);
    Category { expander, group }
}

impl Category {
    pub fn add_row(&self, row: &impl IsA<gtk::Widget>) {
        self.group.add(row);
    }

    pub fn remove_row(&self, row: &impl IsA<gtk::Widget>) {
        self.group.remove(row);
    }

    pub fn widget(&self) -> &gtk::Expander {
        &self.expander
    }
}

/// Loads a category's server state every time it is opened.
pub(crate) fn on_expand(category: &Category, load: impl Fn() + 'static) {
    category.expander.connect_expanded_notify(move |expander| {
        if expander.is_expanded() {
            load();
        }
    });
}

pub(crate) fn action_row(title: &str, subtitle: &str) -> adw::ActionRow {
    adw::ActionRow::builder()
        .title(title)
        .subtitle(subtitle)
        .build()
}

/// An action row whose suffix button is also what activating the row does, so
/// the row is one stop and Enter on it does the obvious thing.
pub(crate) fn button_row(
    title: &str,
    subtitle: &str,
    label: &str,
) -> (adw::ActionRow, gtk::Button) {
    let button = gtk::Button::builder()
        .label(label)
        .valign(gtk::Align::Center)
        .build();
    let row = action_row(title, subtitle);
    row.add_suffix(&button);
    row.set_activatable_widget(Some(&button));
    (row, button)
}

/// A setting with a fixed set of answers.
///
/// `adw::ComboRow` is deliberately not used: it hangs combobox semantics on a
/// list row whose popover opens only when the *row* is activated, so Enter is
/// handled by the list and Alt+Down — the combination every toolkit binds to
/// "open the list" — reaches nothing at all. `gtk::DropDown` is the widget
/// GTK documents for the combobox role, and a role is a promise that the
/// matching keyboard interaction works: Enter, Space and Alt+Down all open
/// it, arrows move through the options, Escape closes it.
pub(crate) fn choice_row(
    title: &str,
    subtitle: &str,
    options: &[&str],
    selected: u32,
) -> (ChoiceRow, gtk::DropDown) {
    let drop_down = gtk::DropDown::builder()
        .model(&gtk::StringList::new(options))
        .selected(selected)
        .valign(gtk::Align::Center)
        .build();

    // The row is built by hand rather than with `adw::ActionRow` +
    // `set_activatable_widget`, because libadwaita makes a row's activatable
    // widget non-focusable so the row can be the single tab stop — which
    // leaves the combobox itself unreachable, and unreachable is exactly why
    // the old combo rows would not open.
    let label = gtk::Label::builder()
        .label(title)
        .xalign(0.0)
        .hexpand(true)
        .build();
    let caption = gtk::Label::builder()
        .label(subtitle)
        .xalign(0.0)
        .wrap(true)
        .css_classes(["dim-label", "caption"])
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();

    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.append(&label);
    text.append(&caption);

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    row.set_margin_top(8);
    row.set_margin_bottom(8);
    row.set_margin_start(12);
    row.set_margin_end(12);
    row.append(&text);
    row.append(&drop_down);

    // `GtkDropDown` names itself after the selected item, so a Label property
    // set here would be overwritten on every change. The `labelled-by`
    // relation is the documented way to give it a stable name: the screen
    // reader then reads "Theme, combo box, Follow the system".
    drop_down.update_relation(&[gtk::accessible::Relation::LabelledBy(&[label.upcast_ref()])]);
    drop_down.update_property(&[gtk::accessible::Property::Description(subtitle)]);

    (
        ChoiceRow {
            widget: row,
            caption,
        },
        drop_down,
    )
}

/// A choice row, with the caption that doubles as its live summary.
#[derive(Clone)]
pub(crate) struct ChoiceRow {
    widget: gtk::Box,
    caption: gtk::Label,
}

impl ChoiceRow {
    pub fn widget(&self) -> &gtk::Box {
        &self.widget
    }

    /// Updates the line under the title (what the current answer means).
    pub fn set_subtitle(&self, text: &str) {
        self.caption.set_label(text);
    }
}

/// Replaces a drop-down's options, keeping its accessible name.
pub(crate) fn set_choices(drop_down: &gtk::DropDown, options: &[&str], selected: u32) {
    drop_down.set_model(Some(&gtk::StringList::new(options)));
    drop_down.set_selected(selected);
}

pub(crate) fn destructive_button_row(
    title: &str,
    subtitle: &str,
    label: &str,
) -> (adw::ActionRow, gtk::Button) {
    let (row, button) = button_row(title, subtitle, label);
    button.add_css_class("destructive-action");
    (row, button)
}

/// Holds the rows a category rebuilds on every load, so they can be removed
/// again without touching the static ones.
#[derive(Default)]
pub(crate) struct DynamicRows {
    rows: RefCell<Vec<gtk::Widget>>,
}

impl DynamicRows {
    pub fn clear(&self, category: &Category) {
        for row in self.rows.borrow_mut().drain(..) {
            category.remove_row(&row);
        }
    }

    pub fn add(&self, category: &Category, row: &impl IsA<gtk::Widget>) {
        category.add_row(row);
        self.rows.borrow_mut().push(row.clone().upcast());
    }
}

/// Runs a settings write, announcing the outcome either way. A silent failure
/// here is the worst case: the widget would keep showing a value the server
/// never accepted.
pub(crate) fn run(
    ctx: &Rc<Ctx>,
    success: &'static str,
    task: impl std::future::Future<Output = tg_core::TdResult<()>> + 'static,
) {
    let ctx = Rc::clone(ctx);
    glib::spawn_future_local(async move {
        match task.await {
            Ok(()) => ctx.announcer.announce(Class::Info, success),
            Err(e) => {
                tracing::warn!(error = %e, "settings write failed");
                ctx.announcer
                    .announce(Class::Urgent, &format!("That did not work: {e}"));
            }
        }
    });
}

/// Confirms a destructive action before it happens.
pub(crate) async fn confirm(ctx: &Rc<Ctx>, heading: &str, body: &str, action: &str) -> bool {
    let dialog = adw::AlertDialog::new(Some(heading), Some(body));
    dialog.add_response("cancel", "Cancel");
    dialog.add_response("go", action);
    dialog.set_response_appearance("go", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.choose_future(Some(&ctx.window)).await == "go"
}
