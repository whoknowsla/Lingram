//! Read-only, selectable view of one message's textual content.

use std::cell::Cell;
use std::rc::Rc;

use gtk::prelude::*;
use tg_i18n::t;

use crate::announcer::Announcer;
use crate::focus;

/// Presents `text` in a modal text view. The text view receives initial focus
/// so keyboard and screen-reader users can immediately read, select, and copy
/// without crossing decorative controls first.
///
/// `copy_refused` is `Some` for content the server marked as not savable: the
/// text stays readable by caret and screen reader — a sighted reader sees it
/// too — but nothing can be selected, copied or cut, and the callback says
/// why. The window registers with `announcer`, because that explanation is
/// spoken while the user is in it, and an announcement from the window
/// behind is not heard.
pub fn present(
    parent: &gtk::Window,
    announcer: &Announcer,
    text: &str,
    copy_refused: Option<Box<dyn Fn()>>,
    on_close: impl Fn() + 'static,
) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(t!("message-text-title"))
        .default_width(640)
        .default_height(480)
        .build();
    announcer.add_root(&window);

    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.set_margin_end(12);

    let heading = gtk::Label::builder()
        .label(t!("message-text-title"))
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
    let description = if copy_refused.is_some() {
        t!("message-text-protected-description")
    } else {
        t!("message-text-description")
    };
    text_view.update_property(&[
        gtk::accessible::Property::Label(&t!("message-text-title")),
        gtk::accessible::Property::Description(&description),
    ]);
    if let Some(refused) = copy_refused {
        // The keyboard copy is a keybinding signal and the context menu's
        // is the `clipboard.copy` action; both are closed. Dragging out and
        // the X11 selection are closed below, by never keeping a selection.
        let refused = Rc::new(refused);
        for signal in ["copy-clipboard", "cut-clipboard"] {
            let refused = Rc::clone(&refused);
            text_view.connect_local(signal, false, move |values| {
                if let Ok(view) = values[0].get::<gtk::TextView>() {
                    view.stop_signal_emission_by_name(signal);
                }
                refused();
                None
            });
        }
        // Not durable on their own: `GtkTextView` re-derives these two from
        // the selection and editability whenever either changes. They stay
        // off because the `mark-set` handler below never lets a selection
        // stand — a change to that policy re-enables the context menu's Copy
        // and Cut, and has to close them some other way.
        text_view.action_set_enabled("clipboard.copy", false);
        text_view.action_set_enabled("clipboard.cut", false);

        // Closing the copy commands is not enough. On X11 a selection *is* a
        // copy: GtkTextBuffer hands every selection to the PRIMARY clipboard,
        // where a middle click pastes it into any other application, and a
        // selection can also be dragged out into one. So nothing stays
        // selected — the rule Telegram's own clients keep for protected
        // content, which disable text selection outright. The caret still
        // moves, so reading by character, word and line is untouched.
        //
        // The handler runs before the buffer's own `mark-set` handler, which
        // is the one that updates the selection clipboards, so by the time
        // that runs there is no selection to publish.
        //
        // `collapsing` guards against the handler's own `select_range`, which
        // re-enters this same closure; it is never shared, so it needs no
        // `Rc`, exactly like `told`.
        let collapsing = Cell::new(false);
        let told = Cell::new(false);
        text_view.buffer().connect_mark_set(move |buffer, _, mark| {
            if collapsing.get() || !buffer.has_selection() {
                return;
            }
            if !matches!(mark.name().as_deref(), Some("insert" | "selection_bound")) {
                return;
            }
            collapsing.set(true);
            let caret = buffer.iter_at_mark(&buffer.get_insert());
            buffer.select_range(&caret, &caret);
            collapsing.set(false);
            // Said once per window: a selection that silently refuses to
            // happen reads as a broken text box.
            if !told.replace(true) {
                refused();
            }
        });
    }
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
        .label(t!("common-close"))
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
