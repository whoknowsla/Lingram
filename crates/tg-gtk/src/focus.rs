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
pub fn make_single_tab_stop(
    widget: &impl IsA<gtk::Widget>,
    next: impl Fn() -> Option<gtk::Widget> + 'static,
    previous: impl Fn() -> Option<gtk::Widget> + 'static,
) {
    let controller = gtk::EventControllerKey::new();
    controller.set_propagation_phase(gtk::PropagationPhase::Capture);
    controller.connect_key_pressed(move |_, key, _, state| {
        use gtk::gdk::Key;
        let shift = state.contains(gtk::gdk::ModifierType::SHIFT_MASK);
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
            Some(widget) => {
                // Containers (a view switcher, say) are not focusable
                // themselves; fall through to their first focusable child so
                // they can still be a stop in the cycle.
                if !widget.grab_focus() {
                    widget.child_focus(gtk::DirectionType::TabForward);
                }
                glib::Propagation::Stop
            }
            // No neighbour declared: leave GTK's default behavior alone
            // rather than trapping focus inside the list.
            None => glib::Propagation::Proceed,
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

/// Returns the concrete row that should represent a list in the Tab cycle.
/// The list itself is only returned when it is genuinely empty.
pub fn list_focus_widget(list: &gtk::ListBox) -> gtk::Widget {
    list.focus_child()
        .and_downcast::<gtk::ListBoxRow>()
        .or_else(|| list.selected_row())
        .or_else(|| list.row_at_index(0))
        .map(gtk::prelude::Cast::upcast)
        .unwrap_or_else(|| list.clone().upcast())
}

/// True when the window's focus is one of `widgets` or a descendant of one.
pub fn is_within(window: &gtk::Window, widgets: &[gtk::Widget]) -> bool {
    let mut node = gtk::prelude::GtkWindowExt::focus(window);
    while let Some(current) = node {
        if widgets.contains(&current) {
            return true;
        }
        node = current.parent();
    }
    false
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
pub fn wire_escape(window: &gtk::Window) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        window,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if key == gtk::gdk::Key::Escape {
                window.close();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }
    ));
    window.add_controller(keys);
}
