//! Widget shapes that more than one surface builds identically.
//!
//! Both of these encode an accessibility rule rather than a look, which is
//! why they belong in one place: a second copy is a second chance to get the
//! rule wrong, and the copies are not next to each other to compare.

use adw::prelude::*;

/// A page with a header bar carrying its title.
///
/// The header is what gives a page a real Back button — reachable by Tab and
/// named by libadwaita — rather than only the Escape shortcut.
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
pub fn append_narration_row(list: &gtk::ListBox, narration: &str) -> gtk::ListBoxRow {
    let label = gtk::Label::builder()
        .label(narration)
        .wrap(true)
        .xalign(0.0)
        .margin_top(8)
        .margin_bottom(8)
        .margin_start(12)
        .margin_end(12)
        .accessible_role(gtk::AccessibleRole::Presentation)
        .build();
    let row = gtk::ListBoxRow::builder().child(&label).build();
    row.update_property(&[gtk::accessible::Property::Label(narration)]);
    list.append(&row);
    row
}
