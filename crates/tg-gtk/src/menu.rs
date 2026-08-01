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

/// True for the two key combinations that mean "open the context menu" —
/// the Menu (application) key and Shift+F10, matching Windows.
pub fn is_context_menu_key(key: gtk::gdk::Key, state: gtk::gdk::ModifierType) -> bool {
    matches!(key, gtk::gdk::Key::Menu)
        || (key == gtk::gdk::Key::F10 && state.contains(gtk::gdk::ModifierType::SHIFT_MASK))
}
