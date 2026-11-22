//! Keyboard focus policy for list surfaces.
//!
//! A `gtk::ListBox` puts every row in the window's focus chain, so Tab walks
//! the rows one by one — 40 tab stops to cross a chat list. The expected
//! behavior (and what `gtk::ListView` does natively) is that a list is a
//! *single* tab stop: arrows move within it, Tab leaves it. GTK offers no
//! switch for this on `ListBox`, so the keys are intercepted here and focus
//! is moved to explicitly declared neighbours.

use gtk::prelude::*;

/// Makes `widget` behave as one tab stop. `next`/`previous` are resolved when
/// the key is pressed, so callers can point at widgets whose relevance
/// changes at runtime (for example the composer only once a chat is open).
///
/// Both closures live in a controller that `widget` owns, for as long as
/// `widget` does. Whatever they hold strongly therefore cannot go before it:
/// capturing `widget` itself, an ancestor of it, anything that owns it, or a
/// neighbour whose own tab stop holds `widget` back, makes a cycle that
/// frees none of them. Such a target is held weakly (`downgrade()` and
/// `upgrade()` when the key is pressed); a plain sibling that holds nothing
/// of `widget` may be held as it is.
///
/// Ctrl+Tab and Ctrl+Shift+Tab hop too: in GTK they are the same move out of
/// a widget that keeps plain Tab for itself, and handing them to the default
/// chain would walk a list's rows one by one. Tab held with Alt, Super, Hyper
/// or Meta is not a focus move at all, and is left alone.
pub fn make_single_tab_stop(
    widget: &impl IsA<gtk::Widget>,
    next: impl Fn() -> Option<gtk::Widget> + 'static,
    previous: impl Fn() -> Option<gtk::Widget> + 'static,
) {
    let controller = gtk::EventControllerKey::new();
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    controller.connect_key_pressed(move |_, key, _, state| {
        use gtk::gdk::{Key, ModifierType};
        let foreign = ModifierType::ALT_MASK
            | ModifierType::SUPER_MASK
            | ModifierType::HYPER_MASK
            | ModifierType::META_MASK;
        if state.intersects(foreign) {
            return glib::Propagation::Proceed;
        }
        let shift = state.contains(ModifierType::SHIFT_MASK);
        let target = match key {
            // Shift+Tab arrives as ISO_Left_Tab on X11.
            Key::ISO_Left_Tab => previous(),
            Key::Tab | Key::KP_Tab => {
                if shift {
                    previous()
                } else {
                    next()
                }
            }
            _ => return glib::Propagation::Proceed,
        };
        match target {
            // Containers (a view switcher, say) are not focusable themselves;
            // fall through to their first focusable child so they can still
            // be a stop in the cycle.
            Some(widget)
                if widget.grab_focus() || widget.child_focus(gtk::DirectionType::TabForward) =>
            {
                glib::Propagation::Stop
            }
            // No neighbour declared, or one that cannot take focus right now
            // (hidden, insensitive, nothing focusable inside): leave the key
            // to GTK's own chain rather than swallowing it and leaving focus
            // stuck where it was.
            _ => glib::Propagation::Proceed,
        }
    });
    widget.as_ref().add_controller(controller);
}

/// Moves focus onto a list's selected row, or its first row.
///
/// `grab_focus()` on a `gtk::ListBox` focuses the box itself and leaves its
/// cursor row unset; Up/Down then find no cursor to move from, `keynav-failed`
/// fires, and focus leaves the list instead of walking it. Focusing a row is
/// what makes arrow navigation work at all.
pub fn focus_list(list: &gtk::ListBox) -> bool {
    list_focus_widget(list).grab_focus()
}

/// Moves focus onto a list's row as [`focus_list`] does, but never onto the
/// bare list: `false` when no row is shown, so the caller can put focus
/// somewhere that answers the keys. An empty list box still takes focus,
/// and arrows there find no row and leave it.
pub fn focus_list_row(list: &gtk::ListBox) -> bool {
    let target = list_focus_widget(list);
    target != *list.upcast_ref::<gtk::Widget>() && target.grab_focus()
}

/// Returns the concrete row that should represent a list in the Tab cycle.
/// The list itself is only returned when it has no row that can be shown.
///
/// A row a filter has hidden (a search that excludes it) is never chosen: it
/// cannot take focus, and naming it would leave focus where it was while the
/// rows that are shown go unreached.
pub fn list_focus_widget(list: &gtk::ListBox) -> gtk::Widget {
    let shown = |row: &gtk::ListBoxRow| row.is_visible() && row.is_child_visible();
    list.focus_child()
        .and_downcast::<gtk::ListBoxRow>()
        .filter(shown)
        .or_else(|| list.selected_row().filter(shown))
        .or_else(|| {
            let mut child = list.first_child();
            while let Some(widget) = child {
                if let Some(row) = widget.downcast_ref::<gtk::ListBoxRow>() {
                    if shown(row) {
                        return Some(row.clone());
                    }
                }
                child = widget.next_sibling();
            }
            None
        })
        .map(gtk::prelude::Cast::upcast)
        .unwrap_or_else(|| list.clone().upcast())
}

/// Whether the user is in `window`. Active alone is not enough: GTK can leave
/// a window it has just hidden active until the focus-out arrives, and a
/// hidden window is nowhere the user can be.
pub fn user_is_in(window: &gtk::Window) -> bool {
    window.is_visible() && window.is_active()
}

/// True when the window's focus is one of `widgets` or a descendant of one.
pub fn is_within(window: &gtk::Window, widgets: &[gtk::Widget]) -> bool {
    focus_and_ancestors(window).any(|widget| widgets.contains(&widget))
}

/// The window's focus widget, then each of its parents in turn up to the
/// window. Empty when nothing has focus.
fn focus_and_ancestors(window: &gtk::Window) -> impl Iterator<Item = gtk::Widget> {
    std::iter::successors(gtk::prelude::GtkWindowExt::focus(window), |widget| {
        widget.parent()
    })
}

/// Swallows Left/Right inside a vertical list.
///
/// The rows are not expandable and have nothing to the side, but the keys
/// otherwise reach `adw::NavigationSplitView`, which treats them as
/// "move between sidebar and content" and so appeared to open the focused
/// chat as if Enter had been pressed.
pub fn ignore_horizontal_arrows(widget: &impl IsA<gtk::Widget>) {
    let controller = gtk::EventControllerKey::new();
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    controller.connect_key_pressed(move |_, key, _, _| {
        use gtk::gdk::Key;
        match key {
            Key::Left | Key::Right | Key::KP_Left | Key::KP_Right => glib::Propagation::Stop,
            _ => glib::Propagation::Proceed,
        }
    });
    widget.as_ref().add_controller(controller);
}

/// Escape closes the window, in the capture phase so it never reaches the
/// chat surface's own Escape ladder behind it.
///
/// Except while focus is inside a popover — a drop-down's list, a menu: a
/// popover is parented into this window's tree, so this controller sees its
/// keys first, and the first Escape there belongs to the popup (invariant
/// 62), not to the whole window behind it.
pub fn wire_escape(window: &gtk::Window) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape && !focus_is_inside_popover(&window) {
                window.close();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    ));
    window.add_controller(keys);
}

/// True when the window's focus is inside a popover.
///
/// A `GtkPopover` is parented to the widget it hangs off, so it is inside
/// its window's tree and a capture-phase controller there sees its keys
/// first; Escape in particular belongs to the popup while it is up.
pub fn focus_is_inside_popover(window: &gtk::Window) -> bool {
    focus_and_ancestors(window).any(|widget| widget.is::<gtk::Popover>())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list box with no row still takes focus, so `focus_list` reports
    /// success and leaves the keyboard on the bare list, where the arrows
    /// find no row. A window that falls back to another control when the
    /// list cannot be focused must ask `focus_list_row`, which says no.
    #[test]
    #[ignore = "requires a display"]
    fn an_empty_list_is_no_place_for_focus() {
        crate::process_globals::with_gtk(|| {
            let window = gtk::Window::new();
            let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let list = gtk::ListBox::new();
            let done = gtk::Button::with_label("Done");
            column.append(&list);
            column.append(&done);
            window.set_child(Some(&column));
            window.present();

            assert!(focus_list(&list), "an empty list box still takes focus");
            assert_eq!(
                GtkWindowExt::focus(&window).as_ref(),
                Some(list.upcast_ref::<gtk::Widget>()),
                "and the focus is the bare list, with no row under it"
            );
            assert!(!focus_list_row(&list));

            let row = gtk::ListBoxRow::new();
            row.set_child(Some(&gtk::Label::new(Some("Grace"))));
            list.append(&row);
            assert!(focus_list_row(&list));
            assert_eq!(
                GtkWindowExt::focus(&window).as_ref(),
                Some(row.upcast_ref::<gtk::Widget>())
            );
            window.destroy();
        });
    }

    /// A row's menu is parented to its list, so it is inside the list's
    /// window: the window's focus is the menu's item, and every
    /// capture-phase handler on that window or that list has to stand aside
    /// for it (invariant 62).
    #[test]
    #[ignore = "requires a display"]
    fn a_menu_over_a_list_holds_the_focus_of_its_window() {
        crate::process_globals::with_gtk(|| {
            use crate::menu::{Anchor, MenuItem, MenuLine};
            let window = gtk::Window::new();
            let list = gtk::ListBox::new();
            let row = gtk::ListBoxRow::new();
            row.set_child(Some(&gtk::Label::new(Some("Grace"))));
            list.append(&row);
            window.set_child(Some(&list));
            window.present();
            focus_list(&list);
            assert!(!focus_is_inside_popover(&window));

            crate::menu::present(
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
            let context = glib::MainContext::default();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !focus_is_inside_popover(&window) && std::time::Instant::now() < deadline {
                context.iteration(false);
            }
            assert!(
                focus_is_inside_popover(&window),
                "the open menu holds the window's focus"
            );
            let focused = GtkWindowExt::focus(&window).expect("something has focus");
            assert!(
                focused.is_ancestor(&list),
                "and it is inside the list, whose own key handlers see its keys first"
            );
            // Closed rather than destroyed with the window: tearing a window
            // down under an open popover makes GTK loop on removing it.
            if let Some(popover) = focused.ancestor(gtk::Popover::static_type()) {
                popover.downcast::<gtk::Popover>().unwrap().popdown();
            }
        });
    }
}
