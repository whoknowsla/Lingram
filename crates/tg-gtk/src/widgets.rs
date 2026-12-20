//! Widget shapes that more than one surface builds identically.
//!
//! Both of these encode an accessibility rule rather than a look, which is
//! why they belong in one place: a second copy is a second chance to get the
//! rule wrong, and the copies are not next to each other to compare.

use adw::prelude::*;

/// A page with a header bar carrying its title.
///
/// The header is what gives a page a real Back button — reachable by Tab and
/// named by libadwaita — rather than only the Escape shortcut. libadwaita
/// draws that button only for a page it can go back from: the shell has to
/// be the child of an `adw::NavigationPage` pushed onto an
/// `adw::NavigationView` above another page, which is how every caller hosts
/// it. Anywhere else the header has a title and no Back button.
pub fn page_shell(content: &impl IsA<gtk::Widget>, title: &str) -> adw::ToolbarView {
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&adw::WindowTitle::new(title, "")));
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(content));
    toolbar
}

/// Appends a row that is read as one sentence: the row carries the whole
/// narration and the label inside it is decoration, or a screen reader reads
/// the text twice.
///
/// The row answers Enter — it is for a list whose `row-activated` handler
/// acts on it. A row of plain fact is built with
/// [`append_labelled_row`]`(list, text, text, false)` instead, so it is
/// plainly inert rather than silently doing nothing.
pub fn append_narration_row(list: &gtk::ListBox, narration: &str) -> gtk::ListBoxRow {
    append_labelled_row(list, narration, narration, true)
}

/// The same row where what is shown and what is spoken differ — a profile
/// row shows a value and says what it is for, a member row shows a name and
/// says the standing with it.
///
/// `activatable` is a promise about Enter, and `GtkListBoxRow` promises it by
/// default: a row that answers Enter passes `true` — anything less and
/// `row-activated` never fires, so the list's own handler is dead — and a row
/// of plain fact passes `false` to be plainly inert rather than silently
/// doing nothing.
pub fn append_labelled_row(
    list: &gtk::ListBox,
    visible: &str,
    narration: &str,
    activatable: bool,
) -> gtk::ListBoxRow {
    let label = gtk::Label::builder()
        .label(visible)
        .wrap(true)
        .xalign(0.0)
        .margin_top(8)
        .margin_bottom(8)
        .margin_start(12)
        .margin_end(12)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let row = gtk::ListBoxRow::builder()
        .child(&label)
        .activatable(activatable)
        .build();
    row.update_property(&[gtk::accessible::Property::Label(narration)]);
    list.append(&row);
    row
}

/// A compact row for the lists that hang off a message — its reactions, its
/// buttons and links, the completion popup — where the row is again the only
/// accessible node and the label inside it is decoration.
///
/// `role` is fixed at construction because GTK cannot change one afterwards,
/// and it is a promise about the keyboard: a `Button` or `Link` row answers
/// Enter, so it is always `activatable` — `row-activated` never fires on a
/// row that is not. A caller that asks for one without it is a bug a debug
/// build stops at; a release build keeps the promise the role makes rather
/// than ship a button Enter cannot press. `None` leaves the row with a list
/// item's own role.
pub fn append_compact_row(
    list: &gtk::ListBox,
    text: &str,
    role: Option<gtk::AccessibleRole>,
    activatable: bool,
) -> gtk::ListBoxRow {
    let answers_enter = matches!(
        role,
        Some(gtk::AccessibleRole::Button | gtk::AccessibleRole::Link)
    );
    debug_assert!(
        activatable || !answers_enter,
        "a row that says it is a button or a link has to answer Enter"
    );
    let activatable = activatable || answers_enter;
    let visual = gtk::Label::builder()
        .label(text)
        .halign(gtk::Align::Start)
        .margin_top(4)
        .margin_bottom(4)
        .margin_start(8)
        .margin_end(8)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let mut builder = gtk::ListBoxRow::builder()
        .child(&visual)
        .activatable(activatable);
    if let Some(role) = role {
        builder = builder.accessible_role(role);
    }
    let row = builder.build();
    row.update_property(&[gtk::accessible::Property::Label(text)]);
    list.append(&row);
    row
}

/// A label that reports progress, refusals and errors as a `Status` node.
///
/// It exists beside the announcer rather than instead of it: an announcement
/// is heard once and gone, while a `Status` node stays on the page and can be
/// read again by a user who missed it or came back to the window later.
pub fn status_label(text: impl Into<gtk::glib::GString>) -> gtk::Label {
    gtk::Label::builder()
        .label(text)
        .wrap(true)
        .xalign(0.0)
        .accessible_role(gtk::AccessibleRole::Status)
        .build()
}

/// The content box of a window built by hand rather than from libadwaita's
/// dialog: one column, with the padding the rest of the application uses.
pub fn dialog_content(spacing: i32) -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Vertical)
        .spacing(spacing)
        .margin_top(18)
        .margin_bottom(18)
        .margin_start(18)
        .margin_end(18)
        .build()
}

/// The row a window's own buttons sit in, at its trailing edge.
pub fn button_row() -> gtk::Box {
    gtk::Box::builder()
        .orientation(gtk::Orientation::Horizontal)
        .spacing(8)
        .halign(gtk::Align::End)
        .build()
}

/// Wires a Cancel or Close button to its window, holding the window weakly so
/// the button cannot keep a closed one alive.
pub fn close_on_click(button: &gtk::Button, window: &gtk::Window) {
    button.connect_clicked(gtk::glib::clone!(
        #[weak]
        window,
        move |_| window.close()
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The one child every row here has, which must be decoration.
    fn inner_label(row: &gtk::ListBoxRow) -> gtk::Label {
        row.child()
            .and_downcast::<gtk::Label>()
            .expect("the row's child is its visible label")
    }

    /// `GtkListBoxRow` is activatable by default, and every list built here
    /// that answers Enter relies on it: `row-activated` does not fire on a
    /// row that is not. A helper that quietly passed `false` would leave a
    /// member row saying "press Enter to copy" while Enter did nothing, and
    /// no test of the tree's roles or names would notice.
    #[test]
    #[ignore = "requires a display"]
    fn a_narration_row_still_answers_enter() {
        crate::process_globals::with_gtk(|| {
            let list = gtk::ListBox::new();
            assert!(append_narration_row(&list, "Grace, member").is_activatable());
            assert!(append_labelled_row(&list, "Grace", "Grace, member", true).is_activatable());
            assert!(!append_labelled_row(&list, "Joined", "Joined in May", false).is_activatable());
            assert!(append_compact_row(&list, "Open", None, true).is_activatable());
            assert!(!append_compact_row(&list, "3 reactions", None, false).is_activatable());
        });
    }

    /// What these helpers exist for: the row is the one node, with the role
    /// it was asked for, and the label inside it is Presentation so the
    /// screen reader does not read the text a second time. A status label is
    /// a Status node, so it can be found and read again.
    #[test]
    #[ignore = "requires a display"]
    fn rows_are_one_node_with_their_role_and_status_is_a_status() {
        crate::process_globals::with_gtk(|| {
            let list = gtk::ListBox::new();
            let narration = append_narration_row(&list, "Grace, member");
            let labelled = append_labelled_row(&list, "Grace", "Grace, member", true);
            let plain = append_compact_row(&list, "3 reactions", None, false);
            let button = append_compact_row(&list, "Open", Some(gtk::AccessibleRole::Button), true);
            let link = append_compact_row(&list, "Site", Some(gtk::AccessibleRole::Link), true);
            for row in [&narration, &labelled, &plain, &button, &link] {
                assert_eq!(
                    inner_label(row).accessible_role(),
                    gtk::AccessibleRole::Presentation
                );
            }
            assert_eq!(narration.accessible_role(), gtk::AccessibleRole::ListItem);
            assert_eq!(plain.accessible_role(), gtk::AccessibleRole::ListItem);
            assert_eq!(button.accessible_role(), gtk::AccessibleRole::Button);
            assert_eq!(link.accessible_role(), gtk::AccessibleRole::Link);
            // Each row is spoken as its narration, whatever it shows: a
            // labelled row shows "Grace" and is "Grace, member".
            use crate::test_support::accessible_label_is;
            for (row, spoken) in [
                (&narration, "Grace, member"),
                (&labelled, "Grace, member"),
                (&plain, "3 reactions"),
                (&button, "Open"),
                (&link, "Site"),
            ] {
                assert_eq!(accessible_label_is(row, spoken), Ok(()));
            }
            assert_eq!(inner_label(&labelled).label(), "Grace");

            // A status is read from its text as it changes, never from a
            // name fixed when it was made (accessibility rule 12).
            let status = status_label("Saved");
            assert_eq!(status.accessible_role(), gtk::AccessibleRole::Status);
            assert_eq!(accessible_label_is(&status, "Saved"), Ok(()));
            status.set_label("Could not save");
            assert_eq!(accessible_label_is(&status, "Could not save"), Ok(()));
        });
    }
}
