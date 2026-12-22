//! Helpers shared by tg-gtk's tests.

use std::time::{Duration, Instant};

/// Runs `context` until `done` holds or `limit` passes, and says whether
/// `done` held. Between turns with nothing to dispatch it sleeps a
/// millisecond rather than spinning, so a test that waits does not take a
/// core from the work it waits for.
pub(crate) fn pump_until(
    context: &glib::MainContext,
    limit: Duration,
    mut done: impl FnMut() -> bool,
) -> bool {
    let end = Instant::now() + limit;
    loop {
        while context.iteration(false) {}
        if done() {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Runs `body` with a new main context acquired and made this thread's
/// default, for code under test that attaches its sources to the thread
/// default and must not depend on the process-default context (which
/// `gtk::init` takes for good on the display-test thread).
pub(crate) fn with_private_context<R>(body: impl FnOnce(&glib::MainContext) -> R) -> R {
    let context = glib::MainContext::new();
    let _owner = context.acquire().expect("a new main context is free");
    context
        .with_thread_default(|| body(&context))
        .expect("a new main context can be made the thread default")
}

/// A presented window holding a list with one plain row per name.
pub(crate) fn list_window(names: &[&str]) -> (gtk::Window, gtk::ListBox, Vec<gtk::ListBoxRow>) {
    use gtk::prelude::*;
    let window = gtk::Window::new();
    let list = gtk::ListBox::new();
    let rows = names
        .iter()
        .map(|name| {
            let row = gtk::ListBoxRow::new();
            row.set_child(Some(&gtk::Label::new(Some(name))));
            list.append(&row);
            row
        })
        .collect();
    window.set_child(Some(&list));
    window.present();
    (window, list, rows)
}

/// Opens the members list's one-item menu, *Open chat*, over `row`, the way
/// a list's context menu is opened, and returns its popover.
pub(crate) fn open_one_item_menu(list: &gtk::ListBox, row: &gtk::ListBoxRow) -> gtk::PopoverMenu {
    use crate::menu::{Anchor, MenuItem, MenuLine};
    use gtk::prelude::*;
    crate::menu::present(
        list,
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
    popover_of(list.upcast_ref())
}

/// Closes a menu [`crate::menu::present`] opened, and waits until it has
/// let go of its parent: destroying the window under a menu that is still
/// parented makes GTK loop on removing it.
pub(crate) fn close_menu(popover: &gtk::PopoverMenu) {
    use gtk::prelude::*;
    popover.popdown();
    assert!(
        pump_until(
            &glib::MainContext::default(),
            Duration::from_secs(5),
            || { popover.parent().is_none() }
        ),
        "a closed menu lets go of its parent"
    );
}

/// The menu parented to `parent`, as [`crate::menu::present`] parents it.
pub(crate) fn popover_of(parent: &gtk::Widget) -> gtk::PopoverMenu {
    use gtk::prelude::*;
    let mut child = parent.first_child();
    while let Some(current) = child {
        if let Some(popover) = current.downcast_ref::<gtk::PopoverMenu>() {
            return popover.clone();
        }
        child = current.next_sibling();
    }
    panic!("the menu should be parented to the widget it was opened from");
}

/// The capture-phase key controllers on `widget`, GTK's own among them (a
/// window has one from the start).
fn capture_key_controllers(widget: &gtk::Widget) -> Vec<gtk::EventControllerKey> {
    use gtk::prelude::*;
    let controllers = widget.observe_controllers();
    (0..controllers.n_items())
        .filter_map(|index| {
            controllers
                .item(index)
                .and_downcast::<gtk::EventControllerKey>()
        })
        .filter(|keys| keys.propagation_phase() == gtk::PropagationPhase::Capture)
        .collect()
}

/// The one capture-phase key controller on `widget`, for a widget GTK gives
/// none of its own (a popover, a list).
pub(crate) fn capture_keys(
    widget: &impl gtk::prelude::IsA<gtk::Widget>,
) -> gtk::EventControllerKey {
    let mut found = capture_key_controllers(widget.as_ref());
    assert_eq!(found.len(), 1, "one capture-phase key controller");
    found.remove(0)
}

/// The capture-phase key controller `wire` adds to `widget`, told apart from
/// any it had before.
pub(crate) fn wired_keys(
    widget: &impl gtk::prelude::IsA<gtk::Widget>,
    wire: impl FnOnce(),
) -> gtk::EventControllerKey {
    let before = capture_key_controllers(widget.as_ref());
    wire();
    let mut added: Vec<_> = capture_key_controllers(widget.as_ref())
        .into_iter()
        .filter(|keys| !before.contains(keys))
        .collect();
    assert_eq!(added.len(), 1, "one capture-phase key controller added");
    added.remove(0)
}

/// Emits `keys`' own `key-pressed` signal, in this process, as GTK does when
/// a key reaches the controller: nothing is sent to the display or to any
/// other program. True when the handler stopped the key.
pub(crate) fn press(
    keys: &gtk::EventControllerKey,
    key: gtk::gdk::Key,
    state: gtk::gdk::ModifierType,
) -> bool {
    use gtk::glib::translate::IntoGlib;
    use gtk::prelude::*;
    keys.emit_by_name::<bool>("key-pressed", &[&key.into_glib(), &0u32, &state])
}

/// Whether `widget`'s accessible Label is `expected`; on a mismatch, the
/// Label it has.
pub(crate) fn accessible_label_is(
    widget: &impl gtk::prelude::IsA<gtk::Accessible>,
    expected: &str,
) -> Result<(), String> {
    use gtk::glib::translate::{from_glib_full, ToGlibPtr};
    let expected = std::ffi::CString::new(expected).expect("no NUL in a label");
    // SAFETY: a live accessible, the property whose value is one C string,
    // and that string. GTK answers NULL on a match, or a string of the value
    // it has, which is ours to free.
    let mismatch = unsafe {
        gtk::ffi::gtk_test_accessible_check_property(
            widget.as_ref().to_glib_none().0,
            gtk::ffi::GTK_ACCESSIBLE_PROPERTY_LABEL,
            expected.as_ptr(),
        )
    };
    if mismatch.is_null() {
        Ok(())
    } else {
        // SAFETY: GTK allocated it for the caller.
        let actual: gtk::glib::GString = unsafe { from_glib_full(mismatch) };
        Err(actual.to_string())
    }
}
