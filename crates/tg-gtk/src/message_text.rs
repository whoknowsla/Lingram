//! Read-only, selectable view of one message's textual content.

use gtk::prelude::*;

use crate::focus;

/// Presents `text` in a modal text view. The text view receives initial focus
/// so keyboard and screen-reader users can immediately read, select, and copy
/// without crossing decorative controls first.
pub fn present(parent: &gtk::Window, text: &str, on_close: impl Fn() + 'static) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title("Message text")
        .default_width(640)
        .default_height(480)
        .build();

    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.set_margin_end(12);

    let heading = gtk::Label::builder()
        .label("Message text")
        .xalign(0.0)
        .css_classes(["title-3"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    root.append(&heading);

    let text_view = gtk::TextView::builder()
        .editable(false)
        .cursor_visible(true)
        .accepts_tab(false)
        .wrap_mode(gtk::WrapMode::WordChar)
        .hexpand(true)
        .vexpand(true)
        .build();
    text_view.set_left_margin(8);
    text_view.set_right_margin(8);
    text_view.set_top_margin(8);
    text_view.set_bottom_margin(8);
    text_view.update_property(&[
        gtk::accessible::Property::Label("Message text"),
        gtk::accessible::Property::Description(
            "Read only. Use the arrow keys to read, Shift with the arrow keys to select, Ctrl+A to select all, Ctrl+C to copy, and Escape to close.",
        ),
    ]);
    let buffer = text_view.buffer();
    buffer.set_text(text);
    buffer.place_cursor(&buffer.start_iter());

    let scroller = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&text_view)
        .build();
    root.append(&scroller);

    let close = gtk::Button::builder()
        .label("Close")
        .halign(gtk::Align::End)
        .build();
    root.append(&close);
    window.set_child(Some(&root));

    crate::widgets::close_on_click(&close, &window);
    focus::wire_escape(&window);
    window.connect_close_request(move |_| {
        on_close();
        glib::Propagation::Proceed
    });
    window.present();
    text_view.grab_focus();
}
