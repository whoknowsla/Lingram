//! Accessible Unicode emoji picker for the message composer.
//!
//! Unigram groups standard emoji into eight categories. This GTK surface
//! keeps each category to one bounded arrow-navigable list: Tab crosses
//! regions, Up/Down reads emoji, Enter inserts, and Ctrl+Left/Right changes
//! category without sending focus through a row of tiny category buttons.
//!
//! Escape returns focus to the message box rather than to the button the
//! picker hangs off (`tg_core::interaction::emoji_picker_return`): the picker
//! exists to put emoji into a message, so that is where the user is going
//! next whichever way they opened it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use adw::prelude::*;
use glib::clone;

use tg_core::interaction::{emoji_picker_return, PickerReturn};
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::focus;

type Insert = Rc<dyn Fn(&str)>;
type SetOpen = Rc<dyn Fn(bool)>;
/// The message box to return to, resolved at close time: a chat that lost its
/// message box while the picker was open has none to go back to.
type MessageBox = Rc<dyn Fn() -> Option<gtk::Widget>>;

pub struct Picker {
    popover: gtk::Popover,
    list: gtk::ListBox,
    category: gtk::DropDown,
    current: Cell<usize>,
    anchor: gtk::Button,
    announcer: Announcer,
    insert: Insert,
    set_open: SetOpen,
    message_box: MessageBox,
    /// The anchor's `clicked` handler, disconnected when the picker goes, so
    /// the button is not left holding a handler that can only do nothing.
    clicked: RefCell<Option<glib::SignalHandlerId>>,
}

impl Picker {
    pub fn new(
        anchor: &gtk::Button,
        announcer: &Announcer,
        insert: impl Fn(&str) + 'static,
        set_open: impl Fn(bool) + 'static,
        message_box: impl Fn() -> Option<gtk::Widget> + 'static,
    ) -> Rc<Self> {
        let category_names: gtk::StringList = tg_summary::EMOJI_CATEGORIES
            .iter()
            .map(|category| category.name())
            .collect();
        let category_label = gtk::Label::builder()
            .label(t!("emoji-category-label"))
            .xalign(0.0)
            .build();
        let category = gtk::DropDown::builder()
            .model(&category_names)
            .selected(0)
            .hexpand(true)
            .build();
        category.update_relation(&[gtk::accessible::Relation::LabelledBy(&[
            category_label.upcast_ref()
        ])]);
        category.update_property(&[gtk::accessible::Property::Description(&t!(
            "emoji-category-description"
        ))]);

        let category_row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        category_row.append(&category_label);
        category_row.append(&category);

        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .css_classes(["card-list"])
            .build();
        list.update_property(&[
            gtk::accessible::Property::Label(&t!("emoji-list")),
            gtk::accessible::Property::Description(&t!("emoji-list-description")),
        ]);
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .min_content_width(260)
            .max_content_height(320)
            .propagate_natural_height(true)
            .child(&list)
            .build();
        let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
        content.set_margin_top(10);
        content.set_margin_bottom(10);
        content.set_margin_start(10);
        content.set_margin_end(10);
        content.append(&category_row);
        content.append(&scroller);

        let popover = gtk::Popover::builder()
            .autohide(true)
            .has_arrow(true)
            .position(gtk::PositionType::Top)
            .child(&content)
            .build();
        popover.set_parent(anchor);
        popover.update_property(&[gtk::accessible::Property::Label(&t!("emoji-picker"))]);

        let picker = Rc::new(Self {
            popover,
            list,
            category,
            current: Cell::new(0),
            anchor: anchor.clone(),
            announcer: announcer.clone(),
            insert: Rc::new(insert),
            set_open: Rc::new(set_open),
            message_box: Rc::new(message_box),
            clicked: RefCell::new(None),
        });
        picker.rebuild(false);

        picker.list.connect_row_activated(clone!(
            #[weak]
            picker,
            move |_, row| {
                let category = &tg_summary::EMOJI_CATEGORIES[picker.current.get()];
                let Some(emoji) = category.emoji.get(row.index() as usize) else {
                    return;
                };
                (picker.insert)(emoji);
                picker
                    .announcer
                    .announce(Class::Chatter, &t!("emoji-inserted", emoji = *emoji));
            }
        ));
        picker.category.connect_selected_notify(clone!(
            #[weak]
            picker,
            move |category| {
                let selected = category.selected() as usize;
                if selected < tg_summary::EMOJI_CATEGORIES.len() && selected != picker.current.get()
                {
                    picker.current.set(selected);
                    picker.rebuild(true);
                }
            }
        ));

        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(clone!(
            #[weak]
            picker,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, state| {
                // The category DropDown's list is a popover of its own,
                // parented inside `content`, so its keys pass through this
                // capture handler first. They are the combobox's: Escape
                // closes that list rather than the picker, and the arrows
                // move within it.
                if picker.category_list_has_focus() {
                    return glib::Propagation::Proceed;
                }
                let ctrl = state.contains(gtk::gdk::ModifierType::CONTROL_MASK);
                let delta = match key {
                    gtk::gdk::Key::Left | gtk::gdk::Key::KP_Left if ctrl => -1,
                    gtk::gdk::Key::Right | gtk::gdk::Key::KP_Right if ctrl => 1,
                    gtk::gdk::Key::Escape => {
                        picker.close_and_restore_focus();
                        return glib::Propagation::Stop;
                    }
                    _ => return glib::Propagation::Proceed,
                };
                let selected = tg_summary::step_emoji_category(picker.current.get(), delta);
                picker.category.set_selected(selected as u32);
                glib::Propagation::Stop
            }
        ));
        content.add_controller(keys);

        picker.popover.connect_closed(clone!(
            #[weak]
            picker,
            move |_| (picker.set_open)(false)
        ));
        let clicked = anchor.connect_clicked(clone!(
            #[weak]
            picker,
            move |_| picker.present()
        ));
        picker.clicked.replace(Some(clicked));

        focus::make_single_tab_stop(
            &picker.list,
            {
                let category = picker.category.clone();
                move || Some(category.clone().upcast())
            },
            {
                let category = picker.category.clone();
                move || Some(category.clone().upcast())
            },
        );
        picker
    }

    /// Opens the picker, or closes it when it is already open. The closing
    /// half is the shortcut's: a click on the Emoji button while the picker is
    /// up never gets here, because the press that lands outside an autohide
    /// popover is consumed in dismissing it (`gdk_surface_handle_event`).
    pub fn present(self: &Rc<Self>) {
        if self.popover.is_visible() {
            self.close_and_restore_focus();
            return;
        }
        (self.set_open)(true);
        self.popover.popup();
        let picker = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            // Closed again before this ran: focus must not move into a list
            // nobody can see.
            if let Some(picker) = picker.upgrade().filter(|p| p.popover.is_visible()) {
                focus::focus_list(&picker.list);
            }
        });
    }

    /// Whether keyboard focus is in the category DropDown's own popup list,
    /// as opposed to anywhere else in the picker.
    fn category_list_has_focus(&self) -> bool {
        let Some(focus) = self.popover.root().and_then(|root| root.focus()) else {
            return false;
        };
        // The nearest popover around the focus is the picker itself unless
        // focus is inside a popover nested within it.
        focus
            .ancestor(gtk::Popover::static_type())
            .is_some_and(|popover| popover != *self.popover.upcast_ref::<gtk::Widget>())
            && focus.is_ancestor(&self.category)
    }

    pub fn close(&self) {
        if self.popover.is_visible() {
            self.popover.popdown();
        }
    }

    /// Escape leaves the picker the way the user arrived: back in the message
    /// box, where the emoji they just inserted is, and where they were going
    /// to keep typing. Focus went to the Emoji button before, which is a tab
    /// stop away from the text and says nothing about where the caret is.
    fn close_and_restore_focus(&self) {
        self.popover.popdown();
        let message_box = (self.message_box)();
        match emoji_picker_return(message_box.is_some()) {
            PickerReturn::MessageBox => {
                // A message box that exists but cannot take focus right now
                // would leave focus nowhere; the button is still there.
                if !message_box.is_some_and(|widget| widget.grab_focus()) {
                    self.anchor.grab_focus();
                }
            }
            PickerReturn::Anchor => {
                self.anchor.grab_focus();
            }
        }
    }

    fn rebuild(&self, announce: bool) {
        // A category change from Ctrl+Left/Right keeps the reading cursor in
        // the emoji list. A change made through the real DropDown keeps focus
        // on that combobox, preserving the keyboard contract of its role.
        let list_widget: gtk::Widget = self.list.clone().upcast();
        let refocus_list = self.popover.is_visible()
            && self
                .anchor
                .root()
                .and_then(|root| root.downcast::<gtk::Window>().ok())
                .is_some_and(|window| focus::is_within(&window, &[list_widget]));
        while let Some(child) = self.list.first_child() {
            self.list.remove(&child);
        }
        let category = &tg_summary::EMOJI_CATEGORIES[self.current.get()];
        let row_description = t!("emoji-row-description");
        for emoji in category.emoji {
            let row = gtk::ListBoxRow::new();
            row.update_property(&[
                gtk::accessible::Property::Label(emoji),
                gtk::accessible::Property::Description(&row_description),
            ]);
            let visual = gtk::Label::builder()
                .label(*emoji)
                .xalign(0.5)
                .margin_top(4)
                .margin_bottom(4)
                .css_classes(["title-2"])
                .accessible_role(gtk::AccessibleRole::Presentation)
                .build();
            row.set_child(Some(&visual));
            self.list.append(&row);
        }
        self.list.select_row(self.list.row_at_index(0).as_ref());
        if refocus_list {
            focus::focus_list(&self.list);
        }
        if announce {
            self.announcer.announce(
                Class::Navigation,
                &tg_summary::emoji_category_announcement(self.current.get()),
            );
        }
    }
}

impl Drop for Picker {
    /// The popover was parented with `set_parent`, which nothing undoes by
    /// itself: left attached, the anchor is finalized with a child still on it
    /// (a GTK warning, and the popover leaks with it), or outlives the picker
    /// with a popover whose handlers all point at nothing. The same goes for
    /// the anchor's `clicked` handler, which would stay connected doing
    /// nothing. The picker holds the anchor, so this always runs while the
    /// anchor is still alive.
    fn drop(&mut self) {
        if let Some(clicked) = self.clicked.get_mut().take() {
            self.anchor.disconnect(clicked);
        }
        self.popover.unparent();
    }
}
