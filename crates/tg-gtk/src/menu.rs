//! Context menus for list rows.
//!
//! The menu is opened by the Menu key, Shift+F10 or a right click — the
//! Windows convention the user expects — and is built from the pure decision
//! layer in `tg_core::actions`, so what the menu offers and what the keyboard
//! offers can never drift apart.
//!
//! A `gtk::PopoverMenu` is used rather than a hand-built list because it is
//! already what AT-SPI expects a menu to look like: it takes focus, exposes
//! `menu`/`menu item` roles, arrow-navigates, and closes on Escape. A window's
//! capture-phase Escape handler still sees that key first, so every such
//! handler stands aside while focus is inside a popover
//! (`focus::focus_is_inside_popover`, invariant 62).
//!
//! A submenu slides in over its parent, GTK's default: Right, Enter or Space
//! on its entry opens it with focus on its title row, which names it and
//! reads as expanded. GTK's other mode, separate nested popovers, closes the
//! whole menu when a submenu closes (`cascade-popdown`, observed on GTK
//! 4.22), so Left would throw the user out of the menu entirely.

use std::rc::Rc;

use gtk::gio;
use gtk::prelude::*;
use tg_core::actions::MenuEntry;

/// One activatable entry. `id` is both the `GAction` name and the token
/// handed back to the caller.
pub struct MenuItem {
    pub id: String,
    pub label: String,
    pub accelerator: Option<String>,
}

pub enum MenuLine {
    Item(MenuItem),
    Separator,
    /// An entry that opens a second level holding `lines`.
    Submenu {
        label: String,
        lines: Vec<MenuLine>,
    },
}

/// The decision layer's entries as menu lines, submenus included; `item`
/// makes each action's line.
pub fn lines<T: Copy>(entries: &[MenuEntry<T>], item: impl Fn(T) -> MenuItem) -> Vec<MenuLine> {
    entries
        .iter()
        .map(|entry| match entry {
            MenuEntry::Separator => MenuLine::Separator,
            MenuEntry::Item(action) => MenuLine::Item(item(*action)),
            MenuEntry::Submenu { label, items } => MenuLine::Submenu {
                label: (*label).to_owned(),
                lines: items
                    .iter()
                    .map(|action| MenuLine::Item(item(*action)))
                    .collect(),
            },
        })
        .collect()
}

/// Where the menu should point.
pub enum Anchor<'a> {
    /// Below a row (keyboard invocation): the popover points at the row.
    Widget(&'a gtk::Widget),
    /// At a pointer position in `parent` coordinates (mouse invocation).
    Point(f64, f64),
}

/// Builds and pops up a menu attached to `parent`.
///
/// The popover owns its action group and unparents itself once closed, so
/// callers do not have to keep anything alive.
pub fn present(
    parent: &impl IsA<gtk::Widget>,
    anchor: Anchor<'_>,
    lines: Vec<MenuLine>,
    accessible_label: &str,
    on_activate: impl Fn(&str) + 'static,
    on_closed: impl Fn() + 'static,
) {
    if lines.is_empty() {
        return;
    }
    let parent: gtk::Widget = parent.as_ref().clone();
    let on_activate: Rc<dyn Fn(&str)> = Rc::new(on_activate);
    let group = gio::SimpleActionGroup::new();
    let model = build_model(lines, &group, &on_activate);

    let popover = gtk::PopoverMenu::from_model(Some(&model));
    popover.set_has_arrow(false);
    popover.set_position(gtk::PositionType::Bottom);
    popover.insert_action_group("menu", Some(&group));
    popover.update_property(&[gtk::accessible::Property::Label(accessible_label)]);
    popover.set_parent(&parent);
    keep_focus_in_menu(&popover);
    wire_submenu_return(&popover);

    match anchor {
        Anchor::Widget(widget) => {
            if let Some(bounds) = widget.compute_bounds(&parent) {
                popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(
                    bounds.x() as i32,
                    bounds.y() as i32,
                    bounds.width() as i32,
                    bounds.height() as i32,
                )));
            }
        }
        Anchor::Point(x, y) => {
            popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        }
    }

    popover.connect_closed(move |popover| {
        on_closed();
        // Unparent after the close finishes; doing it inline disposes the
        // widget that is still emitting the signal.
        let popover = popover.clone();
        glib::idle_add_local_once(move || popover.unparent());
    });
    popover.popup();
}

/// One level of the menu. Every action, a submenu's included, goes into the
/// one `group`, so ids are unique across the whole menu.
fn build_model(
    lines: Vec<MenuLine>,
    group: &gio::SimpleActionGroup,
    on_activate: &Rc<dyn Fn(&str)>,
) -> gio::Menu {
    let model = gio::Menu::new();
    let mut section = gio::Menu::new();

    for line in lines {
        match line {
            MenuLine::Separator => {
                if section.n_items() > 0 {
                    model.append_section(None, &section);
                    section = gio::Menu::new();
                }
            }
            MenuLine::Item(item) => {
                // GIO refuses a name with a dot or a space in it, and the
                // binding then has no action to give back; a repeated id
                // would quietly replace the first row's action with the
                // second's. Either is a caller's mistake, made once in code.
                if !gio::Action::name_is_valid(&item.id) {
                    debug_assert!(false, "menu item id {:?} is not an action name", item.id);
                    tracing::error!(id = %item.id, "menu item skipped: its id is not an action name");
                    continue;
                }
                debug_assert!(
                    group.lookup_action(&item.id).is_none(),
                    "menu item id {:?} is used twice in one menu",
                    item.id
                );
                let action = gio::SimpleAction::new(&item.id, None);
                let id = item.id.clone();
                let handler = Rc::clone(on_activate);
                action.connect_activate(move |_, _| handler(&id));
                group.add_action(&action);

                let entry =
                    gio::MenuItem::new(Some(&item.label), Some(&format!("menu.{}", item.id)));
                if let Some(accel) = &item.accelerator {
                    // PopoverMenu renders this next to the label, so the menu
                    // also teaches the shortcut.
                    entry.set_attribute_value("accel", Some(&accel.to_variant()));
                }
                section.append_item(&entry);
            }
            MenuLine::Submenu { label, lines } => {
                let submenu = build_model(lines, group, on_activate);
                section.append_submenu(Some(&label), &submenu);
            }
        }
    }
    if section.n_items() > 0 {
        model.append_section(None, &section);
    }
    model
}

/// Left and Escape on a submenu go back to the menu it was opened from.
///
/// GTK goes back only from the submenu's title row — Left there, or Enter —
/// and Escape anywhere closes the whole menu. Every other menu the user has
/// worked closes one level per Escape, and Left from any of a submenu's
/// items returns to its parent. Captured, so the popover's own Escape (close
/// everything) never sees a key that has gone back a level.
///
/// "Left" is the arrow that points back: in a right-to-left layout GTK opens
/// a submenu with Left and leaves it with Right, so the two trade places.
fn wire_submenu_return(popover: &gtk::PopoverMenu) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let menu = popover.downgrade();
    keys.connect_key_pressed(move |_, key, _, state| {
        let Some(menu) = menu.upgrade() else {
            return gtk::glib::Propagation::Proceed;
        };
        if goes_back(key, state, menu.direction()) && return_from_submenu(&menu) {
            gtk::glib::Propagation::Stop
        } else {
            gtk::glib::Propagation::Proceed
        }
    });
    popover.add_controller(keys);
}

/// A back key with Control, Alt and Shift all released: Shift+Left and the
/// rest belong to whoever binds them.
fn goes_back(
    key: gtk::gdk::Key,
    state: gtk::gdk::ModifierType,
    direction: gtk::TextDirection,
) -> bool {
    use gtk::gdk::ModifierType;
    let held = ModifierType::CONTROL_MASK | ModifierType::ALT_MASK | ModifierType::SHIFT_MASK;
    is_back_key(key, direction) && !state.intersects(held)
}

/// Escape, or the arrow pointing back the way a submenu slid in.
fn is_back_key(key: gtk::gdk::Key, direction: gtk::TextDirection) -> bool {
    use gtk::gdk::Key;
    let back_arrow = if direction == gtk::TextDirection::Rtl {
        matches!(key, Key::Right | Key::KP_Right)
    } else {
        matches!(key, Key::Left | Key::KP_Left)
    };
    back_arrow || key == Key::Escape
}

/// Goes back one level when a submenu is on screen, and says whether one
/// was.
///
/// This activates the submenu's title row, GTK's own way back: it slides the
/// parent in, clears the expanded state on both rows and puts focus on the
/// entry the submenu was opened from. That row is the first child of the
/// stack page that holds focus (`gtkmodelbutton.c`, `switch_menu`).
fn return_from_submenu(popover: &gtk::PopoverMenu) -> bool {
    if popover.visible_submenu().is_none_or(|name| name == "main") {
        return false;
    }
    let Some(mut page) = popover.root().and_then(|root| root.focus()) else {
        return false;
    };
    if !page.is_ancestor(popover) {
        return false;
    }
    loop {
        let Some(parent) = page.parent() else {
            return false;
        };
        if parent.is::<gtk::Stack>() {
            break;
        }
        page = parent;
    }
    let Some(title) = page.first_child() else {
        return false;
    };
    // `GtkModelButton` is private to GTK, so the title row is reached by its
    // place in the tree. A GTK that builds the page differently must leave
    // the key to GTK, not panic in `emit_by_name` — which it does on a widget
    // with no `clicked` to emit, and equally on one whose `clicked` takes
    // arguments or returns a value, so the signature is checked too.
    let Some(clicked) = glib::subclass::signal::SignalId::lookup("clicked", title.type_()) else {
        return false;
    };
    let signature = clicked.query();
    if signature.n_params() != 0 || signature.return_type().type_() != glib::Type::UNIT {
        return false;
    }
    title.emit_by_name::<()>("clicked", &[]);
    true
}

/// Takes the popover's own scroller out of the focus chain.
///
/// Every `GtkPopoverMenu` wraps its items in a `GtkScrolledWindow`, and that
/// scroller is focusable. With two or more items GTK wraps from the last back
/// to the first and nobody ever reaches it; with a single item there is
/// nothing to wrap to, so Down leaves the item for the scroller — a node Orca
/// reads as "scroll pane", where the arrows scroll a menu that does not
/// scroll and no direction leads back to the item, leaving Escape as the only
/// way out. Verified on GTK 4.22.
///
/// The scroller is left in the accessibility tree (`Presentation` on a
/// container would drop the items with it); it only stops taking focus, which
/// costs nothing — arrowing between items scrolls a long menu on its own.
pub fn keep_focus_in_menu(popover: &gtk::PopoverMenu) {
    fn defuse(widget: &gtk::Widget) {
        if let Some(scroller) = widget.downcast_ref::<gtk::ScrolledWindow>() {
            scroller.set_focusable(false);
        }
        let mut child = widget.first_child();
        while let Some(current) = child {
            defuse(&current);
            child = current.next_sibling();
        }
    }
    defuse(popover.upcast_ref());
}

/// The same rule for a menu hung off a `GtkMenuButton`, whose popover the
/// button builds for itself.
pub fn keep_focus_in_button_menu(button: &gtk::MenuButton) {
    if let Some(popover) = button.popover().and_downcast::<gtk::PopoverMenu>() {
        keep_focus_in_menu(&popover);
    }
}

/// Wires a list's two ways of asking for a context menu.
///
/// The key controller captures, because `gtk::ListBox` binds the menu key at
/// class level and would otherwise answer first. A secondary click moves
/// focus and selection to the row under the pointer before the menu opens,
/// so the menu, the selection and what the screen reader last named are the
/// same row; a click on no row opens nothing.
///
/// `open` is given `None` for the keyboard and the pointer's position for a
/// click, in `list`'s own coordinates. That is the space [`Anchor::Point`]
/// is read in when `list` is also the `parent` handed to [`present`], as it
/// is for every list here; a menu parented anywhere else must translate the
/// point first (`list.compute_point(&parent, …)`).
pub fn wire_list_context_menu(list: &gtk::ListBox, open: impl Fn(Option<(f64, f64)>) + 'static) {
    let open = Rc::new(open);

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed({
        let open = Rc::clone(&open);
        move |_, key, _, state| {
            if is_context_menu_key(key, state) {
                open(None);
                return gtk::glib::Propagation::Stop;
            }
            gtk::glib::Propagation::Proceed
        }
    });
    list.add_controller(keys);

    let click = gtk::GestureClick::new();
    click.set_button(gtk::gdk::BUTTON_SECONDARY);
    // The list is the gesture's own widget, reached through it rather than
    // captured: a captured list would be held by its own controller.
    click.connect_pressed(move |gesture, _, x, y| {
        let Some(list) = gesture.widget().and_downcast::<gtk::ListBox>() else {
            return;
        };
        // A click on no row — below the last one, say — asks about nothing.
        // Opening anyway would act on whichever row happened to be focused
        // or selected, which is not the one the pointer was on.
        let Some(row) = list.row_at_y(y as i32) else {
            return;
        };
        row.grab_focus();
        list.select_row(Some(&row));
        open(Some((x, y)));
    });
    list.add_controller(click);
}

/// True for the two key combinations that mean "open the context menu" —
/// the Menu (application) key and Shift+F10, matching Windows — and for
/// nothing else: Ctrl+Shift+F10 or Ctrl+Menu belong to whoever binds them,
/// and the capturing controller would otherwise swallow them. Caps Lock is
/// not a modifier here.
pub fn is_context_menu_key(key: gtk::gdk::Key, state: gtk::gdk::ModifierType) -> bool {
    use gtk::gdk::ModifierType;
    let held = state
        & (ModifierType::CONTROL_MASK
            | ModifierType::ALT_MASK
            | ModifierType::SHIFT_MASK
            | ModifierType::SUPER_MASK
            | ModifierType::HYPER_MASK
            | ModifierType::META_MASK);
    match key {
        gtk::gdk::Key::Menu => held.is_empty(),
        gtk::gdk::Key::F10 => held == ModifierType::SHIFT_MASK,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::test_support::{list_window, popover_of};

    /// Counts the focusable widgets of each kind in the popover: the scroller
    /// that must not take focus, and the items that must.
    fn focusable(popover: &gtk::PopoverMenu) -> (usize, usize) {
        fn walk(widget: &gtk::Widget, counts: &mut (usize, usize)) {
            if widget.is_focusable() {
                if widget.downcast_ref::<gtk::ScrolledWindow>().is_some() {
                    counts.0 += 1;
                } else {
                    counts.1 += 1;
                }
            }
            let mut child = widget.first_child();
            while let Some(current) = child {
                walk(&current, counts);
                child = current.next_sibling();
            }
        }
        let mut counts = (0, 0);
        walk(popover.upcast_ref(), &mut counts);
        counts
    }

    /// A menu of one item is where GTK's own wrapping does not save us: with
    /// nothing to wrap to, Down leaves the item for the popover's scroller,
    /// which Orca reads as "scroll pane" and which no arrow key leads back
    /// out of. This is the members list's non-administrator menu — one
    /// *Open chat* — so the scroller must be out of the focus chain and the
    /// item must still be in it.
    #[test]
    #[ignore = "requires a display"]
    fn a_menu_keeps_its_scroller_out_of_the_focus_chain() {
        crate::process_globals::with_gtk(a_menu_keeps_its_scroller_out_of_the_focus_chain_on_gtk);
    }

    fn a_menu_keeps_its_scroller_out_of_the_focus_chain_on_gtk() {
        let (window, list, rows) = list_window(&["Grace"]);
        let popover = crate::test_support::open_one_item_menu(&list, &rows[0]);
        let (scrollers, items) = focusable(&popover);
        assert_eq!(scrollers, 0, "the popover's scroller must not take focus");
        assert_eq!(items, 1, "the one menu item must still take focus");
        crate::test_support::close_menu(&popover);
        window.destroy();
    }

    fn item(id: &str, label: &str) -> MenuLine {
        MenuLine::Item(MenuItem {
            id: id.to_owned(),
            label: label.to_owned(),
            accelerator: None,
        })
    }

    /// The text a focused menu row shows, its own label first.
    fn row_text(widget: &gtk::Widget) -> String {
        fn walk(widget: &gtk::Widget, texts: &mut Vec<String>) {
            if let Some(label) = widget.downcast_ref::<gtk::Label>() {
                texts.push(label.label().to_string());
            }
            let mut child = widget.first_child();
            while let Some(current) = child {
                walk(&current, texts);
                child = current.next_sibling();
            }
        }
        let mut texts = Vec::new();
        walk(widget, &mut texts);
        texts.join("|")
    }

    /// GTK leaves a sliding submenu only from its title row, and its Escape
    /// closes the whole menu. Going back from any of the submenu's items has
    /// to land on the entry it was opened from, with the menu still open.
    /// The arrows that move between items are GTK's own `move-focus`
    /// bindings, emitted directly; the keys that go back are sent to the
    /// menu's own key controller, in process.
    #[test]
    #[ignore = "requires a display"]
    fn leaving_a_submenu_goes_back_one_level() {
        crate::process_globals::with_gtk(leaving_a_submenu_goes_back_one_level_on_gtk);
    }

    fn leaving_a_submenu_goes_back_one_level_on_gtk() {
        use crate::test_support::{capture_keys, press};
        use gtk::gdk::{Key, ModifierType};
        let (window, list, rows) = list_window(&["Grace"]);
        present(
            &list,
            Anchor::Widget(rows[0].upcast_ref()),
            vec![
                item("archive", "Archive"),
                MenuLine::Separator,
                MenuLine::Submenu {
                    label: "Call".to_owned(),
                    lines: vec![
                        item("voice-call", "Voice call"),
                        item("video-call", "Video call"),
                    ],
                },
            ],
            "Actions for Grace",
            |_| {},
            || {},
        );
        let popover = popover_of(list.upcast_ref());
        let context = glib::MainContext::default();
        let settle = |done: &dyn Fn() -> bool| {
            crate::test_support::pump_until(&context, std::time::Duration::from_secs(5), done);
        };
        settle(&|| popover.is_mapped() && GtkWindowExt::focus(&window).is_some());
        let focused = || {
            GtkWindowExt::focus(&window)
                .map(|widget| row_text(&widget))
                .unwrap_or_default()
        };
        // Focus moves inside the emission; only pending work is left to run.
        let step = |direction: gtk::DirectionType| {
            popover.emit_by_name::<()>("move-focus", &[&direction]);
            while context.iteration(false) {}
        };

        let keys = capture_keys(&popover);
        let back_on_call = || {
            assert_eq!(popover.visible_submenu().as_deref(), Some("main"));
            assert!(focused().starts_with("Call"), "{}", focused());
            assert!(popover.is_visible(), "going back must not close the menu");
        };

        assert!(!return_from_submenu(&popover), "nothing to leave yet");
        assert!(
            !press(&keys, Key::Left, ModifierType::empty()),
            "Left in the top menu is GTK's"
        );
        step(gtk::DirectionType::Down);
        assert!(focused().starts_with("Call"), "{}", focused());
        step(gtk::DirectionType::Right);
        assert_eq!(popover.visible_submenu().as_deref(), Some("Call"));
        step(gtk::DirectionType::Down);
        assert_eq!(focused(), "Voice call");

        assert!(
            !press(&keys, Key::Left, ModifierType::SHIFT_MASK),
            "Shift+Left is not a way back"
        );
        assert_eq!(popover.visible_submenu().as_deref(), Some("Call"));
        assert!(press(&keys, Key::Escape, ModifierType::empty()));
        back_on_call();

        // In again, wherever GTK puts focus inside the submenu, and out with
        // Left this time.
        step(gtk::DirectionType::Right);
        assert_eq!(popover.visible_submenu().as_deref(), Some("Call"));
        assert!(press(&keys, Key::Left, ModifierType::empty()));
        back_on_call();
        crate::test_support::close_menu(&popover);
        window.destroy();
    }

    /// A secondary click moves focus and the selection to the row under the
    /// pointer before the menu opens, so the menu, the selection and the row
    /// the screen reader last named are one row; a click below the last row
    /// opens nothing. The click is the gesture's own `pressed` signal,
    /// emitted in process.
    #[test]
    #[ignore = "requires a display"]
    fn a_secondary_click_opens_the_menu_of_the_row_under_it() {
        crate::process_globals::with_gtk(|| {
            let (window, list, rows) = list_window(&["Ann", "Bob", "Cy"]);
            let opened = Rc::new(std::cell::RefCell::new(Vec::new()));
            wire_list_context_menu(&list, {
                let opened = Rc::clone(&opened);
                move |at| opened.borrow_mut().push(at)
            });
            let context = glib::MainContext::default();
            crate::test_support::pump_until(&context, std::time::Duration::from_secs(5), || {
                rows[2].height() > 0
            });
            let controllers = list.observe_controllers();
            let click = (0..controllers.n_items())
                .filter_map(|index| controllers.item(index).and_downcast::<gtk::GestureClick>())
                .find(|click| click.button() == gtk::gdk::BUTTON_SECONDARY)
                .expect("the list's secondary-click gesture");
            let bounds = rows[1].compute_bounds(&list).expect("Bob is laid out");
            let middle = f64::from(bounds.y() + bounds.height() / 2.0);

            click.emit_by_name::<()>("pressed", &[&1i32, &10.0f64, &middle]);
            assert_eq!(opened.borrow().as_slice(), [Some((10.0, middle))]);
            assert_eq!(list.selected_row().as_ref(), Some(&rows[1]));
            assert_eq!(
                GtkWindowExt::focus(&window).as_ref(),
                Some(rows[1].upcast_ref::<gtk::Widget>())
            );

            let below = f64::from(list.height()) + 50.0;
            click.emit_by_name::<()>("pressed", &[&1i32, &10.0f64, &below]);
            assert_eq!(opened.borrow().len(), 1, "a click on no row opens nothing");
            assert_eq!(list.selected_row().as_ref(), Some(&rows[1]));
            window.destroy();
        });
    }

    #[test]
    fn a_held_modifier_is_not_a_way_back() {
        use gtk::gdk::{Key, ModifierType};
        use gtk::TextDirection::Ltr;
        assert!(goes_back(Key::Left, ModifierType::empty(), Ltr));
        assert!(goes_back(Key::Escape, ModifierType::empty(), Ltr));
        // Caps Lock is a state, not a modifier.
        assert!(goes_back(Key::Left, ModifierType::LOCK_MASK, Ltr));
        for held in [
            ModifierType::SHIFT_MASK,
            ModifierType::CONTROL_MASK,
            ModifierType::ALT_MASK,
        ] {
            assert!(!goes_back(Key::Left, held, Ltr), "{held:?}");
            assert!(!goes_back(Key::Escape, held, Ltr), "{held:?}");
        }
        assert!(!goes_back(Key::Right, ModifierType::empty(), Ltr));
    }

    #[test]
    fn only_menu_and_shift_f10_open_a_context_menu() {
        use gtk::gdk::{Key, ModifierType};
        let none = ModifierType::empty();
        assert!(is_context_menu_key(Key::Menu, none));
        assert!(is_context_menu_key(Key::F10, ModifierType::SHIFT_MASK));
        // Caps Lock is a state, not a modifier.
        assert!(is_context_menu_key(Key::Menu, ModifierType::LOCK_MASK));
        assert!(!is_context_menu_key(Key::F10, none));
        assert!(!is_context_menu_key(
            Key::F10,
            ModifierType::SHIFT_MASK | ModifierType::CONTROL_MASK
        ));
        assert!(!is_context_menu_key(
            Key::F10,
            ModifierType::SHIFT_MASK | ModifierType::ALT_MASK
        ));
        assert!(!is_context_menu_key(Key::Menu, ModifierType::CONTROL_MASK));
        assert!(!is_context_menu_key(Key::Menu, ModifierType::SHIFT_MASK));
    }

    #[test]
    fn the_back_arrow_follows_the_text_direction() {
        use gtk::gdk::Key;
        use gtk::TextDirection;
        assert!(is_back_key(Key::Left, TextDirection::Ltr));
        assert!(!is_back_key(Key::Right, TextDirection::Ltr));
        assert!(is_back_key(Key::Right, TextDirection::Rtl));
        assert!(!is_back_key(Key::Left, TextDirection::Rtl));
        assert!(is_back_key(Key::Escape, TextDirection::Rtl));
        assert!(is_back_key(Key::KP_Left, TextDirection::Ltr));
    }
}
