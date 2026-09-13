//! Context menus for list rows.
//!
//! The menu is opened by the Menu key, Shift+F10 or a right click — the
//! Windows convention the user expects — and is built from the pure decision
//! layer in `tg_core::actions`, so what the menu offers and what the keyboard
//! offers can never drift apart.
//!
//! A `gtk::PopoverMenu` is used rather than a hand-built list because it is
//! already what AT-SPI expects a menu to look like: it takes focus, exposes
//! `menu`/`menu item` roles, arrow-navigates, and closes on Escape without the
//! window's Escape ladder ever seeing the key (the popover is its own native
//! surface).

use std::rc::Rc;

use gtk::gio;
use gtk::prelude::*;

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
    let on_activate = Rc::new(on_activate);
    let group = gio::SimpleActionGroup::new();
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
                let action = gio::SimpleAction::new(&item.id, None);
                let id = item.id.clone();
                let handler = Rc::clone(&on_activate);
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
        }
    }
    if section.n_items() > 0 {
        model.append_section(None, &section);
    }

    let popover = gtk::PopoverMenu::from_model(Some(&model));
    popover.set_has_arrow(false);
    popover.set_position(gtk::PositionType::Bottom);
    popover.insert_action_group("menu", Some(&group));
    popover.update_property(&[gtk::accessible::Property::Label(accessible_label)]);
    popover.set_parent(&parent);
    keep_focus_in_menu(&popover);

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

/// True for the two key combinations that mean "open the context menu" —
/// the Menu (application) key and Shift+F10, matching Windows.
/// Wires a list's two ways of asking for a context menu.
///
/// The key controller captures, because `gtk::ListBox` binds the menu key at
/// class level and would otherwise answer first. A secondary click moves
/// focus and selection to the row under the pointer before the menu opens,
/// so the menu, the selection and what the screen reader last named are the
/// same row.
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
    click.connect_pressed({
        let list = list.clone();
        move |_, _, x, y| {
            if let Some(row) = list.row_at_y(y as i32) {
                row.grab_focus();
                list.select_row(Some(&row));
            }
            open(Some((x, y)));
        }
    });
    list.add_controller(click);
}

pub fn is_context_menu_key(key: gtk::gdk::Key, state: gtk::gdk::ModifierType) -> bool {
    matches!(key, gtk::gdk::Key::Menu)
        || (key == gtk::gdk::Key::F10 && state.contains(gtk::gdk::ModifierType::SHIFT_MASK))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn popover_of(parent: &gtk::Widget) -> gtk::PopoverMenu {
        let mut child = parent.first_child();
        while let Some(current) = child {
            if let Some(popover) = current.downcast_ref::<gtk::PopoverMenu>() {
                return popover.clone();
            }
            child = current.next_sibling();
        }
        panic!("the menu should be parented to the list it was opened from");
    }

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
        // `gtk::init` takes the default main context, which is one per
        // process.
        let _globals = crate::process_globals::lock();
        gtk::init().expect("GTK display");
        let window = gtk::Window::new();
        let list = gtk::ListBox::new();
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&gtk::Label::new(Some("Grace"))));
        list.append(&row);
        window.set_child(Some(&list));

        present(
            &list,
            Anchor::Widget(row.upcast_ref()),
            vec![MenuLine::Item(MenuItem {
                id: "open-chat".to_owned(),
                label: "Open chat".to_owned(),
                accelerator: None,
            })],
            "Actions for Grace",
            |_| {},
            || {},
        );

        let popover = popover_of(list.upcast_ref());
        let (scrollers, items) = focusable(&popover);
        assert_eq!(scrollers, 0, "the popover's scroller must not take focus");
        assert_eq!(items, 1, "the one menu item must still take focus");
        popover.popdown();
    }
}
