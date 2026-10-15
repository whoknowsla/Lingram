//! The Settings tab: a list of categories, each of which opens as its own
//! page.
//!
//! The categories used to be expanders, which put a hundred controls into one
//! long page whose length changed under the reading cursor as things opened
//! and closed. They are now an `adw::NavigationView`: the tab shows a short
//! list of names, Enter on one pushes a page containing only that category's
//! settings, and Back — the header button, Escape, or Alt+Left — returns to
//! the list with focus on the row it was opened from.
//!
//! Three rules run through the whole surface:
//!
//! * **Server settings are read back, never assumed.** A category loads from
//!   TDLib each time it is opened, because another device can change any of
//!   it at any moment (`design-lessons.md`).
//! * **One accessible control per setting.** Rows are libadwaita rows
//!   (`SwitchRow`, `EntryRow`), which carry their own labels, roles and
//!   states, so a screen reader reads "Message preview, switch, on" without
//!   any of it being hand-assembled.
//! * **A setting with a fixed set of answers is a combo box** — see
//!   `choice_row`, and the note there on why it is not `adw::ComboRow`.

mod account;
mod audio;
mod calls;
mod data;
mod devices;
mod dialogs;
mod language;
mod local;
mod notifications;
mod privacy;
mod shortcuts;

pub(crate) use shortcuts::Env as ShortcutsEnv;

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use adw::prelude::*;
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::focus;
use crate::prefs::Prefs;
use crate::widgets::page_shell;

pub struct Settings {
    pub root: gtk::Widget,
    inner: Rc<Navigation>,
}

impl Settings {
    /// The category list, for the shell's focus order.
    pub fn list(&self) -> gtk::ListBox {
        self.inner.list.clone()
    }

    /// Returns to the category list. `false` when the list is already what is
    /// showing, so the caller can let Escape carry on to the next rung.
    pub fn go_back(&self) -> bool {
        if self.inner.open.borrow().is_none() {
            return false;
        }
        self.inner.view.pop();
        true
    }
}

/// The navigation state of the Settings tab.
struct Navigation {
    view: adw::NavigationView,
    list: gtk::ListBox,
    /// Tag of the open category page, if any.
    open: RefCell<Option<String>>,
    announcer: Announcer,
}

pub(crate) struct Ctx {
    pub session: Arc<Session>,
    pub announcer: Announcer,
    pub prefs: Prefs,
    pub audio: crate::audio::Audio,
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
    audio: &crate::audio::Audio,
    window: &gtk::Window,
    call_media: Option<&crate::call_native::NativeLibrary>,
) -> Settings {
    let ctx = Rc::new(Ctx {
        session: Arc::clone(session),
        announcer: announcer.clone(),
        prefs: prefs.clone(),
        audio: audio.clone(),
        window: window.clone(),
        syncing: Cell::new(false),
    });

    // Made first, because Keyboard shortcuts puts pages of its own on it: a
    // category of categories, each one a page deeper.
    let view = adw::NavigationView::new();

    let categories = [
        account::build(&ctx),
        notifications::build(&ctx),
        privacy::build(&ctx),
        data::build(&ctx),
        audio::build(&ctx),
        calls::build(&ctx, call_media),
        devices::build(&ctx),
        local::appearance(&ctx),
        language::build(&ctx),
        local::accessibility(&ctx),
        shortcuts::build(
            &shortcuts::Env {
                prefs: ctx.prefs.clone(),
                announcer: ctx.announcer.clone(),
                window: ctx.window.clone(),
            },
            &view,
        ),
        local::about(&ctx),
    ];

    // -- The list of categories -------------------------------------------
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    list.update_property(&[
        gtk::accessible::Property::Label(&t!("settings-categories-label")),
        gtk::accessible::Property::Description(&t!("settings-categories-description")),
    ]);
    // Left and Right otherwise reach the navigation split view behind the
    // tab and look like the row was activated.
    focus::ignore_horizontal_arrows(&list);

    for category in &categories {
        list.append(&category.entry_row());
        view.add(&category.page());
    }

    let list_column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    list_column.set_margin_top(12);
    list_column.set_margin_bottom(12);
    list_column.set_margin_start(12);
    list_column.set_margin_end(12);
    list_column.append(&list);

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&clamped(&list_column))
        .vexpand(true)
        .build();
    let settings_title = t!("settings-title");
    let root_page = adw::NavigationPage::builder()
        .child(&page_shell(&scroller, &settings_title))
        .title(settings_title.as_str())
        .tag("categories")
        .build();
    view.add(&root_page);
    view.replace(&[root_page]);

    let navigation = Rc::new(Navigation {
        view: view.clone(),
        list: list.clone(),
        open: RefCell::new(None),
        announcer: announcer.clone(),
    });

    // Opening a category loads it from the server first, then pushes.
    let openers: Vec<(String, Rc<dyn Fn()>)> = categories
        .iter()
        .map(|category| (category.tag.clone(), category.loader()))
        .collect();
    {
        let navigation = Rc::clone(&navigation);
        list.connect_row_activated(move |_, row| {
            let index = row.index();
            let Some((tag, load)) = openers.get(index as usize) else {
                return;
            };
            load();
            navigation.view.push_by_tag(tag);
        });
    }

    // The page a category lives on is only known to the view; asking it back
    // is how the shell knows whether Escape has a page to pop.
    {
        let navigation = Rc::clone(&navigation);
        view.connect_visible_page_notify(move |view| {
            let tag = view
                .visible_page()
                .and_then(|page| page.tag())
                .map(|tag| tag.to_string());
            let title = view
                .visible_page()
                .and_then(|page| page.title().into())
                .unwrap_or_default();
            let inside = tag.as_deref().is_some_and(|tag| tag != "categories");
            let was_inside = navigation.open.borrow().is_some();
            *navigation.open.borrow_mut() = inside.then(|| tag.clone().unwrap_or_default());

            // Focus lands where the page starts, and the page says its own
            // name — a screen reader has no other cue that the surface
            // changed under it.
            if inside {
                navigation.announcer.announce(Class::Info, &title);
            } else if was_inside {
                focus::focus_list(&navigation.list);
                navigation
                    .announcer
                    .announce(Class::Info, &t!("settings-title"));
            }
        });
    }

    Settings {
        root: view.upcast(),
        inner: navigation,
    }
}

// ---------------------------------------------------------------------------
// Shared building blocks
// ---------------------------------------------------------------------------

/// One settings category: a row in the list, and the page that row opens.
///
/// The row is a plain `adw::ActionRow` rather than anything expandable, so
/// assistive technology meets exactly one node per category with no state to
/// interpret — the category is a place you go, not a thing that unfolds.
#[derive(Clone)]
pub(crate) struct Category {
    /// Both the page tag and the row's identity, so activating row *n* opens
    /// page *n* without either side holding a widget reference.
    tag: String,
    title: String,
    subtitle: String,
    /// The tile beside the title: icon candidates and a peer colour.
    icon: Option<(&'static [&'static str], usize)>,
    group: adw::PreferencesGroup,
    /// Loads the category's server state; run each time the page opens.
    load: Rc<RefCell<Option<Loader>>>,
}

/// A category's "read this back from the server" closure.
type Loader = Rc<dyn Fn()>;

/// A settings column at a readable width on a wide window. `adw::Clamp` is a
/// plain container; it adds no stop and no name.
fn clamped(child: &impl IsA<gtk::Widget>) -> adw::Clamp {
    adw::Clamp::builder()
        .maximum_size(720)
        .tightening_threshold(560)
        .child(child)
        .build()
}

/// `tag` names the page for navigation and never changes; `title` is what the
/// row and the page say, in the interface language.
pub(crate) fn category(tag: &str, title: &str, subtitle: &str) -> Category {
    Category {
        tag: tag.to_owned(),
        title: title.to_owned(),
        subtitle: subtitle.to_owned(),
        icon: None,
        group: adw::PreferencesGroup::new(),
        load: Rc::new(RefCell::new(None)),
    }
}

impl Category {
    /// Gives the category's row a coloured icon tile. Paint only.
    pub fn with_icon(mut self, icons: &'static [&'static str], color: usize) -> Self {
        self.icon = Some((icons, color));
        self
    }

    pub fn add_row(&self, row: &impl IsA<gtk::Widget>) {
        self.group.add(row);
    }

    pub fn remove_row(&self, row: &impl IsA<gtk::Widget>) {
        self.group.remove(row);
    }

    /// The row in the categories list.
    ///
    /// Built by hand rather than as an `adw::ActionRow` for the reason every
    /// row in this app is: libadwaita exposes the title and subtitle as label
    /// children of the row, so a screen reader reads the row's name and then
    /// reads both labels again. The row here is one node whose name is the
    /// whole sentence, and the labels inside it are presentation-only.
    fn entry_row(&self) -> gtk::ListBoxRow {
        let title = gtk::Label::builder()
            .label(&self.title)
            .xalign(0.0)
            .css_classes(["category-title"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let subtitle = gtk::Label::builder()
            .label(&self.subtitle)
            .xalign(0.0)
            .wrap(true)
            .css_classes(["category-subtitle"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();

        let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        text.append(&title);
        text.append(&subtitle);

        // Decoration all the way down, so Presentation on the container
        // too: the row's sentence is the only node under it.
        let content = gtk::Box::builder()
            .orientation(gtk::Orientation::Horizontal)
            .spacing(12)
            .css_classes(["category-row"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        if let Some(tile) = self
            .icon
            .and_then(|(icons, color)| crate::style::icon_tile(icons, color))
        {
            content.append(&tile);
        }
        content.append(&text);
        if let Some(chevron) = crate::style::decorative_icon(&["go-next-symbolic"], 16) {
            chevron.add_css_class("dim-label");
            content.append(&chevron);
        }

        let row = gtk::ListBoxRow::builder()
            .activatable(true)
            .child(&content)
            .build();
        row.update_property(&[
            gtk::accessible::Property::Label(&t!(
                "settings-category-row",
                title = self.title.as_str(),
                subtitle = self.subtitle.as_str()
            )),
            gtk::accessible::Property::Description(&t!("settings-category-row-description")),
        ]);
        row
    }

    /// The page the row opens.
    fn page(&self) -> adw::NavigationPage {
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.set_margin_top(12);
        column.set_margin_bottom(12);
        column.set_margin_start(12);
        column.set_margin_end(12);
        column.append(&self.group);

        // Not a stop of its own: every category page holds focusable rows,
        // and an unnamed scroll pane before them is a Tab that says nothing.
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&clamped(&column))
            .focusable(false)
            .vexpand(true)
            .build();
        adw::NavigationPage::builder()
            .child(&page_shell(&scroller, &self.title))
            .title(&self.title)
            .tag(&self.tag)
            .build()
    }

    fn loader(&self) -> Loader {
        match self.load.borrow().clone() {
            Some(load) => load,
            None => Rc::new(|| {}),
        }
    }
}

/// Registers the reload a category runs every time its page is opened.
///
/// Named for what it guarantees rather than for the widget event behind it:
/// server settings are read back on every visit, never cached and assumed
/// (`design-lessons.md`).
pub(crate) fn on_open(category: &Category, load: impl Fn() + 'static) {
    *category.load.borrow_mut() = Some(Rc::new(load));
}

pub(crate) fn action_row(title: &str, subtitle: &str) -> adw::ActionRow {
    // Titles and subtitles here carry remote names — blocked people,
    // sessions, websites, folders, sticker sets — and `use-markup` defaults to
    // true, so an ampersand blanked the row and an `<a href>` became a
    // focusable link that skipped `launch::uri_policy`. Set before the text.
    adw::ActionRow::builder()
        .use_markup(false)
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
    success: String,
    task: impl std::future::Future<Output = tg_core::TdResult<()>> + 'static,
) {
    let ctx = Rc::clone(ctx);
    glib::spawn_future_local(async move {
        match task.await {
            Ok(()) => ctx.announcer.announce(Class::Info, &success),
            Err(e) => {
                tracing::warn!(error = %e, "settings write failed");
                ctx.announcer.announce(
                    Class::Urgent,
                    &t!("common-error-detail", error = e.to_string()),
                );
            }
        }
    });
}

/// A write that changes one of a category's own lists — a device logged out,
/// a person unblocked, a proxy put in use. On success the category is read
/// back from the server, because a row for something that is gone, or a
/// "Use" button on the proxy now in use, is a list that lies.
///
/// Focus moves first to `landing`, a row the reload keeps: the row the user
/// acted from is about to be removed, and focus left on a removed row is
/// focus nowhere.
pub(crate) fn run_and_reload(
    ctx: &Rc<Ctx>,
    category: &Category,
    landing: Option<gtk::Widget>,
    success: String,
    task: impl std::future::Future<Output = tg_core::TdResult<()>> + 'static,
) {
    let ctx = Rc::clone(ctx);
    let category = category.clone();
    glib::spawn_future_local(async move {
        match task.await {
            Ok(()) => {
                if let Some(landing) = landing {
                    landing.grab_focus();
                }
                ctx.announcer.announce(Class::Info, &success);
                category.loader()();
            }
            Err(e) => {
                tracing::warn!(error = %e, "settings write failed");
                ctx.announcer.announce(
                    Class::Urgent,
                    &t!("common-error-detail", error = e.to_string()),
                );
            }
        }
    });
}

/// Re-reads a category from the server, for an editor that changed it.
pub(crate) fn reload_category(category: &Category) {
    category.loader()();
}

/// Confirms a destructive action before it happens.
pub(crate) async fn confirm(ctx: &Rc<Ctx>, heading: &str, body: &str, action: &str) -> bool {
    confirm_in(&ctx.window, heading, body, action).await
}

/// The same question over a given window, for a page that has no account.
pub(crate) async fn confirm_in(
    window: &gtk::Window,
    heading: &str,
    body: &str,
    action: &str,
) -> bool {
    let dialog = adw::AlertDialog::new(Some(heading), Some(body));
    dialog.add_response("cancel", &t!("common-cancel"));
    dialog.add_response("go", action);
    dialog.set_response_appearance("go", adw::ResponseAppearance::Destructive);
    dialog.set_default_response(Some("cancel"));
    dialog.set_close_response("cancel");
    dialog.choose_future(Some(window)).await == "go"
}

/// The Keyboard shortcuts page as the accessibility fixture shows it: the
/// real builder on a view of its own, at the category list, or a page deeper
/// when `open` names a category.
pub(crate) fn shortcuts_fixture(
    env: &shortcuts::Env,
    open: Option<tg_core::shortcuts::Category>,
) -> adw::NavigationView {
    let view = adw::NavigationView::builder()
        .animate_transitions(false)
        .build();
    let category = shortcuts::build(env, &view);
    let page = category.page();
    view.add(&page);
    view.replace(&[page]);
    if let Some(open) = open {
        view.push_by_tag(&shortcuts::page_tag(open));
    }
    view
}

/// The Language choice as the accessibility fixture shows it.
pub(crate) fn language_fixture() -> gtk::Box {
    language::fixture()
}

/// Two rows of the Settings category list as the accessibility fixture shows
/// them, built by the real row builder: each must be one node whose name is
/// its sentence, with the icon tile and labels nowhere in the tree.
pub(crate) fn categories_fixture() -> gtk::ListBox {
    let list = gtk::ListBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .css_classes(["boxed-list"])
        .build();
    list.update_property(&[gtk::accessible::Property::Label(&t!(
        "settings-categories-label"
    ))]);
    for row in [
        category(
            "account",
            &t!("settings-account-title"),
            &t!("settings-account-subtitle"),
        )
        .with_icon(&["avatar-default-symbolic"], 5),
        category(
            "appearance",
            &t!("settings-appearance-title"),
            &t!("settings-appearance-subtitle"),
        )
        .with_icon(
            &[
                "applications-graphics-symbolic",
                "preferences-desktop-appearance-symbolic",
            ],
            2,
        ),
    ] {
        list.append(&row.entry_row());
    }
    list
}
