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
//!   it at any moment.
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
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use adw::prelude::*;
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::focus;
use crate::prefs::Prefs;
use crate::widgets::page_shell;

/// The Settings tab. Keep it for as long as `root` is on screen: the tab's
/// own handlers hold its navigation — and through it every category —
/// weakly, so that dropping this is what lets an account's Settings go.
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

    /// Puts focus where the tab is showing: into the open page, or on the
    /// category list when no page is open. The list is on a page of its own
    /// that an open page hides, and focus sent there would go nowhere.
    pub fn focus(&self) {
        let page_open = self.inner.open.borrow().is_some();
        if page_open {
            if let Some(page) = self.inner.view.visible_page() {
                if page.child_focus(gtk::DirectionType::TabForward) {
                    return;
                }
            }
        }
        focus::focus_list(&self.inner.list);
    }
}

/// The navigation state of the Settings tab.
struct Navigation {
    view: adw::NavigationView,
    list: gtk::ListBox,
    /// Tag of the open category page, if any.
    open: RefCell<Option<String>>,
    /// The row the open category was opened from, which Back returns focus
    /// to. Asking the list does not work: GTK forgets a list's focus child
    /// once focus moves into the page, and this list selects nothing, so the
    /// list alone would always answer with its first row.
    opened_from: RefCell<Option<gtk::ListBoxRow>>,
    /// The categories, owned here, each with the list row that opens it.
    /// Everything inside a category — its rows' handlers, its own reload —
    /// holds it weakly: a widget in the category's group holding the group
    /// strongly is a cycle nothing ever breaks.
    categories: Vec<(gtk::ListBoxRow, Category)>,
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
    ///
    /// The guard is put back to what it was rather than lowered, so a nested
    /// call — a listener that runs inside another quiet edit — cannot drop it
    /// in the middle of the outer edit and let the rest of it go to the
    /// server as if the user had made it. Restored on unwind too.
    pub fn quietly(&self, edit: impl FnOnce()) {
        raised(&self.syncing, edit);
    }
}

/// Runs `edit` with `flag` set, then puts it back to what it was.
fn raised(flag: &Cell<bool>, edit: impl FnOnce()) {
    struct Restore<'a> {
        flag: &'a Cell<bool>,
        previous: bool,
    }
    impl Drop for Restore<'_> {
        fn drop(&mut self) {
            self.flag.set(self.previous);
        }
    }
    let _restore = Restore {
        previous: flag.replace(true),
        flag,
    };
    edit();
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
        privacy::build(&ctx, &view),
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

    // Each row is kept with its category, so activating a row opens that
    // row's page whatever else the list comes to hold, rather than the
    // category at the same position.
    let categories: Vec<(gtk::ListBoxRow, Category)> = categories
        .into_iter()
        .map(|category| {
            let row = category.entry_row();
            list.append(&row);
            view.add(&category.page());
            (row, category)
        })
        .collect();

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
        opened_from: RefCell::new(None),
        categories,
        announcer: announcer.clone(),
    });

    // Opening a category loads it from the server first, then pushes. Both
    // handlers below hold the navigation weakly: it holds the list and the
    // view they are connected to.
    {
        let navigation = Rc::downgrade(&navigation);
        list.connect_row_activated(move |_, row| {
            let Some(navigation) = navigation.upgrade() else {
                return;
            };
            let Some(category) = navigation
                .categories
                .iter()
                .find(|(entry, _)| entry == row)
                .map(|(_, category)| category.clone())
            else {
                return;
            };
            *navigation.opened_from.borrow_mut() = Some(row.clone());
            category.loader()();
            navigation.view.push_by_tag(category.tag());
        });
    }

    // The page a category lives on is only known to the view; asking it back
    // is how the shell knows whether Escape has a page to pop.
    {
        let navigation = Rc::downgrade(&navigation);
        view.connect_visible_page_notify(move |view| {
            let Some(navigation) = navigation.upgrade() else {
                return;
            };
            let page = view.visible_page();
            let title = page.as_ref().map(|page| page.title()).unwrap_or_default();
            // Every page pushed here has a tag; the list's is "categories".
            let open = page
                .and_then(|page| page.tag())
                .map(|tag| tag.to_string())
                .filter(|tag| tag != "categories");
            let inside = open.is_some();
            let was_inside = navigation.open.borrow().is_some();
            *navigation.open.borrow_mut() = open;

            // Focus lands where the page starts, and the page says its own
            // name — a screen reader has no other cue that the surface
            // changed under it.
            if inside {
                navigation.announcer.announce(Class::Info, &title);
            } else if was_inside {
                let opened_from = navigation.opened_from.borrow_mut().take();
                if !opened_from.is_some_and(|row| row.grab_focus()) {
                    focus::focus_list(&navigation.list);
                }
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
pub(crate) struct Category(Rc<CategoryParts>);

struct CategoryParts {
    /// The page's tag, which is how the row's activation reaches the page
    /// without the row holding it.
    tag: String,
    title: String,
    subtitle: String,
    /// The tile beside the title: icon candidates and a peer colour.
    icon: Cell<Option<(&'static [&'static str], usize)>>,
    group: adw::PreferencesGroup,
    /// Loads the category's server state; run each time the page opens.
    load: RefCell<Option<Loader>>,
}

/// A category as its own rows and its own reload hold it.
///
/// Those all live inside the category's group, so a strong hold from any of
/// them — a Delete button's handler, the reload closure the category itself
/// stores — would keep the group alive for as long as the group exists, which
/// is forever. The navigation owns the category; everything inside it asks.
#[derive(Clone)]
pub(crate) struct WeakCategory(Weak<CategoryParts>);

impl WeakCategory {
    pub fn upgrade(&self) -> Option<Category> {
        self.0.upgrade().map(Category)
    }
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
    Category(Rc::new(CategoryParts {
        tag: tag.to_owned(),
        title: title.to_owned(),
        subtitle: subtitle.to_owned(),
        icon: Cell::new(None),
        group: adw::PreferencesGroup::new(),
        load: RefCell::new(None),
    }))
}

impl Category {
    /// Gives the category's row a coloured icon tile. Paint only.
    pub fn with_icon(self, icons: &'static [&'static str], color: usize) -> Self {
        self.0.icon.set(Some((icons, color)));
        self
    }

    pub fn downgrade(&self) -> WeakCategory {
        WeakCategory(Rc::downgrade(&self.0))
    }

    fn tag(&self) -> &str {
        &self.0.tag
    }

    pub fn add_row(&self, row: &impl IsA<gtk::Widget>) {
        self.0.group.add(row);
    }

    pub fn remove_row(&self, row: &impl IsA<gtk::Widget>) {
        self.0.group.remove(row);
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
            .label(&self.0.title)
            .xalign(0.0)
            .css_classes(["category-title"])
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build();
        let subtitle = gtk::Label::builder()
            .label(&self.0.subtitle)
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
            .0
            .icon
            .get()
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
                title = self.0.title.as_str(),
                subtitle = self.0.subtitle.as_str()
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
        column.append(&self.0.group);

        // Not a stop of its own: every category page holds focusable rows,
        // and an unnamed scroll pane before them is a Tab that says nothing.
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&clamped(&column))
            .focusable(false)
            .vexpand(true)
            .build();
        adw::NavigationPage::builder()
            .child(&page_shell(&scroller, &self.0.title))
            .title(&self.0.title)
            .tag(&self.0.tag)
            .build()
    }

    fn loader(&self) -> Loader {
        match self.0.load.borrow().clone() {
            Some(load) => load,
            None => Rc::new(|| {}),
        }
    }
}

/// Keeps controls for this client's own preferences in step with them.
///
/// The preferences are one for the installation, but every account has its
/// own Settings: a switch flipped on one account's page left the same switch
/// on the others' saying the old value, read out as the state in force.
/// `write` puts the current values into the controls, quietly, so their
/// change handlers do not take it for the user's choice; it must hold the
/// controls weakly. The listener goes with `owner`, as the Language page's
/// does: the preferences outlive any account's Settings.
pub(crate) fn follow_preferences(
    ctx: &Rc<Ctx>,
    owner: &impl IsA<gtk::Widget>,
    write: impl Fn(&tg_core::settings::AppSettings) + 'static,
) {
    let listener = ctx.prefs.connect_changed_until({
        let ctx = Rc::downgrade(ctx);
        move |settings| {
            if let Some(ctx) = ctx.upgrade() {
                ctx.quietly(|| write(settings));
            }
        }
    });
    let prefs = ctx.prefs.clone();
    owner.connect_destroy(move |_| prefs.disconnect(listener));
}

/// Registers the reload a category runs every time its page is opened.
///
/// Named for what it guarantees rather than for the widget event behind it:
/// server settings are read back on every visit, never cached and assumed.
pub(crate) fn on_open(category: &Category, load: impl Fn() + 'static) {
    *category.0.load.borrow_mut() = Some(Rc::new(load));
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
            drop_down: drop_down.clone(),
        },
        drop_down,
    )
}

/// A choice row, with the caption that doubles as its live summary.
///
/// It holds its own drop-down, so a handler connected to that drop-down must
/// not hold the row: that would be the widget keeping itself alive.
#[derive(Clone)]
pub(crate) struct ChoiceRow {
    widget: gtk::Box,
    caption: gtk::Label,
    drop_down: gtk::DropDown,
}

impl ChoiceRow {
    pub fn widget(&self) -> &gtk::Box {
        &self.widget
    }

    pub fn drop_down(&self) -> &gtk::DropDown {
        &self.drop_down
    }

    /// For something that outlives the row — a preference listener — to
    /// reach it without keeping it alive.
    pub fn downgrade(&self) -> WeakChoiceRow {
        WeakChoiceRow {
            widget: self.widget.downgrade(),
            caption: self.caption.downgrade(),
            drop_down: self.drop_down.downgrade(),
        }
    }

    /// Updates the line under the title (what the current answer means),
    /// and the combo box's description with it: the caption is drawn for
    /// sight only, so the description is what a screen reader reads.
    pub fn set_subtitle(&self, text: &str) {
        self.caption.set_label(text);
        self.drop_down
            .update_property(&[gtk::accessible::Property::Description(text)]);
    }
}

#[derive(Clone)]
pub(crate) struct WeakChoiceRow {
    widget: glib::WeakRef<gtk::Box>,
    caption: glib::WeakRef<gtk::Label>,
    drop_down: glib::WeakRef<gtk::DropDown>,
}

impl WeakChoiceRow {
    pub fn upgrade(&self) -> Option<ChoiceRow> {
        Some(ChoiceRow {
            widget: self.widget.upgrade()?,
            caption: self.caption.upgrade()?,
            drop_down: self.drop_down.upgrade()?,
        })
    }
}

/// Replaces a drop-down's options, keeping its accessible name.
///
/// Swapping the model moves the selection — to nothing, then to `selected` —
/// and each move is a `notify::selected` the drop-down's own handler would
/// otherwise take for the user choosing. So the swap is done under the echo
/// guard, here, rather than trusting every caller to remember it.
pub(crate) fn set_choices(ctx: &Ctx, drop_down: &gtk::DropDown, options: &[&str], selected: u32) {
    ctx.quietly(|| {
        drop_down.set_model(Some(&gtk::StringList::new(options)));
        drop_down.set_selected(selected);
    });
}

/// A drop-down's values with the one in force added, in order, when it is
/// not among them.
///
/// Another client can set a value this list does not offer. Drawing the
/// nearest entry instead — or the first, "Off" for a timer that is running —
/// shows an answer the server does not hold, one touch away from being
/// written over the real one. `self_destruct_options_for` is the same rule
/// for a chat's timer.
pub(crate) fn options_with(base: &[i64], current: i64) -> Vec<i64> {
    let mut options = base.to_vec();
    if !options.contains(&current) {
        let at = options
            .iter()
            .position(|option| *option > current)
            .unwrap_or(options.len());
        options.insert(at, current);
    }
    options
}

/// The line a row shows when what it describes could not be read: neither
/// "Reading…" forever nor an empty answer ("No folders") the server never
/// gave. Logged here, once, for every such row.
pub(crate) fn read_failed(what: &'static str, error: &tg_core::TdError) -> String {
    tracing::warn!(%error, what, "settings read failed");
    t!("settings-read-failed", error = error.to_string())
}

/// Says that a refused write's read-back failed as well. The refusal has
/// been said already, but the control still shows the answer the server
/// refused, and nothing could be read to put in its place: without this the
/// row's own line is the only trace, heard only when the user goes back to
/// it. The failure itself is logged by [`read_failed`].
pub(crate) fn read_back_failed(ctx: &Ctx, error: &tg_core::TdError) {
    ctx.announcer.announce(
        Class::Urgent,
        &t!("settings-read-back-failed", error = error.to_string()),
    );
}

/// Numbers something's reads and changes, so a slow answer cannot draw over
/// a newer one.
///
/// A category reload is several round trips, and a page can be reloaded
/// while one is still out — opened twice, or read back after a write. Each
/// reload takes a stamp, draws nothing once a newer one has begun, and draws
/// each section in one go after its read (clear and add with no `await`
/// between), so two reloads can neither double a list nor mix two answers.
/// The same counter, advanced by every flip of a switch or a combo box, stops
/// a read sent before the flip from putting the old answer back over it.
#[derive(Clone, Default)]
pub(crate) struct Generation(Rc<Cell<u64>>);

impl Generation {
    /// Starts a new generation and returns its stamp.
    pub fn advance(&self) -> u64 {
        let stamp = self.0.get().wrapping_add(1);
        self.0.set(stamp);
        stamp
    }

    /// The stamp in force now, for a read that should only draw if nothing
    /// newer starts before it lands.
    pub fn current(&self) -> u64 {
        self.0.get()
    }

    pub fn is_current(&self, stamp: u64) -> bool {
        self.0.get() == stamp
    }
}

/// One setting's server round trips, run one after another.
///
/// A write here is read-modify-write: read the whole object, change one
/// field, write it back whole. Two in flight together both read the same
/// object, and the second write puts back what the first one changed — two
/// switches flipped in quick succession, and the first flip is undone on the
/// server while its switch still shows it. Queued, each read sees the write
/// before it, and the writes land in the order the user made them. A page's
/// read of the same setting goes through the same queue, so it can never be
/// answered from before a write and drawn after it.
#[derive(Clone, Default)]
pub(crate) struct Serial(Rc<SerialQueue>);

#[derive(Default)]
struct SerialQueue {
    running: Cell<bool>,
    tasks: RefCell<VecDeque<Pin<Box<dyn Future<Output = ()>>>>>,
}

impl Serial {
    /// Queues `task`; it starts when everything queued before it has ended.
    pub fn push(&self, task: impl Future<Output = ()> + 'static) {
        self.0.tasks.borrow_mut().push_back(Box::pin(task));
        if self.0.running.replace(true) {
            return;
        }
        let queue = Rc::clone(&self.0);
        glib::spawn_future_local(async move {
            // Lowered however the drain ends. A task that panics ends it
            // early — glib drops the future and goes on — and a flag left
            // raised then would queue every later write behind a drain that
            // no longer exists, never to be sent. The next push starts a new
            // drain, which runs whatever was left queued.
            struct Running(Rc<SerialQueue>);
            impl Drop for Running {
                fn drop(&mut self) {
                    self.0.running.set(false);
                }
            }
            let running = Running(queue);
            loop {
                let next = running.0.tasks.borrow_mut().pop_front();
                let Some(task) = next else {
                    break;
                };
                task.await;
            }
        });
    }

    /// Queues `task` like [`Serial::push`] and waits for its answer: a read
    /// that has to see every write queued before it, by a caller that goes
    /// on to other things afterwards. `None` when the task was dropped
    /// before it answered.
    pub async fn answer<T: 'static>(&self, task: impl Future<Output = T> + 'static) -> Option<T> {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        self.push(async move {
            // The caller may have stopped waiting; the answer is then nobody's.
            let _ = sender.send(task.await);
        });
        receiver.await.ok()
    }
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
        // Taken out first: removing a widget can run
        // handlers, and none of them may meet this list still borrowed.
        let rows = std::mem::take(&mut *self.rows.borrow_mut());
        for row in rows {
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
    category: &WeakCategory,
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
                reload_category(&category);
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
/// Nothing, when the category is gone with the account it belonged to.
pub(crate) fn reload_category(category: &WeakCategory) {
    if let Some(category) = category.upgrade() {
        category.loader()();
    }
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

/// The privacy section of Privacy and security as the accessibility fixture
/// shows it.
pub(crate) fn privacy_fixture() -> gtk::Box {
    privacy::fixture()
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn an_inner_quiet_edit_leaves_the_outer_one_quiet() {
        let syncing = Cell::new(false);
        let mut seen = Vec::new();
        raised(&syncing, || {
            raised(&syncing, || seen.push(syncing.get()));
            // Still inside the outer edit: what is written now is the
            // server's value going into a widget, not the user's choice.
            seen.push(syncing.get());
        });
        seen.push(syncing.get());
        assert_eq!(seen, [true, true, false]);
    }

    #[test]
    fn a_value_the_list_lacks_is_offered_in_order() {
        assert_eq!(options_with(&[7, 30, 90, 183], 30), [7, 30, 90, 183]);
        assert_eq!(options_with(&[7, 30, 90, 183], 365), [7, 30, 90, 183, 365]);
        assert_eq!(options_with(&[7, 30, 90, 183], 14), [7, 14, 30, 90, 183]);
        assert_eq!(options_with(&[0, 86_400], 3_600), [0, 3_600, 86_400]);
    }

    #[test]
    fn a_newer_generation_retires_the_older_stamp() {
        let generation = Generation::default();
        let first = generation.advance();
        assert!(generation.is_current(first));
        let second = generation.advance();
        assert!(!generation.is_current(first));
        assert!(generation.is_current(second));
        assert_eq!(generation.current(), second);
    }

    /// Each task starts only when the one before it has ended, even when the
    /// earlier one is the slower: the read in a read-modify-write must see
    /// the write queued before it.
    #[test]
    fn queued_round_trips_run_one_after_another() {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                context.block_on(async {
                    let serial = Serial::default();
                    let log = Rc::new(RefCell::new(Vec::new()));
                    for (task, delay) in [(1, 20), (2, 1), (3, 5)] {
                        let log = Rc::clone(&log);
                        serial.push(async move {
                            log.borrow_mut().push((task, "start"));
                            glib::timeout_future(Duration::from_millis(delay)).await;
                            log.borrow_mut().push((task, "end"));
                        });
                    }
                    let finished = Rc::new(Cell::new(false));
                    serial.push({
                        let finished = Rc::clone(&finished);
                        async move { finished.set(true) }
                    });
                    while !finished.get() {
                        glib::timeout_future(Duration::from_millis(1)).await;
                    }
                    assert_eq!(
                        *log.borrow(),
                        [
                            (1, "start"),
                            (1, "end"),
                            (2, "start"),
                            (2, "end"),
                            (3, "start"),
                            (3, "end"),
                        ]
                    );
                    assert!(!serial.0.running.get());
                })
            })
            .expect("a fresh context is free to own");
    }

    /// A task that panics ends its drain, but not the queue: what is pushed
    /// afterwards still runs.
    #[test]
    fn a_panicking_round_trip_does_not_stall_the_ones_after_it() {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                context.block_on(async {
                    let serial = Serial::default();
                    serial.push(async { panic!("a settings task panicked") });
                    while serial.0.running.get() {
                        glib::timeout_future(Duration::from_millis(1)).await;
                    }
                    let ran = Rc::new(Cell::new(false));
                    serial.push({
                        let ran = Rc::clone(&ran);
                        async move { ran.set(true) }
                    });
                    for _ in 0..1000 {
                        if ran.get() {
                            break;
                        }
                        glib::timeout_future(Duration::from_millis(1)).await;
                    }
                    assert!(ran.get());
                })
            })
            .expect("a fresh context is free to own");
    }

    /// An answered read waits its turn behind what was queued before it.
    #[test]
    fn an_answer_comes_after_the_round_trips_queued_before_it() {
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                context.block_on(async {
                    let serial = Serial::default();
                    let written = Rc::new(Cell::new(false));
                    serial.push({
                        let written = Rc::clone(&written);
                        async move {
                            glib::timeout_future(Duration::from_millis(10)).await;
                            written.set(true);
                        }
                    });
                    let seen = serial
                        .answer({
                            let written = Rc::clone(&written);
                            async move { written.get() }
                        })
                        .await;
                    assert_eq!(seen, Some(true));
                })
            })
            .expect("a fresh context is free to own");
    }
}
