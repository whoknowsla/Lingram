//! The categories backed by this client's own preferences rather than by
//! Telegram: appearance, accessibility and behaviour, and About.

use std::rc::Rc;

use adw::prelude::*;
use glib::clone;
use tg_core::settings::{AppSettings, ColorScheme, Verbosity};

use super::{action_row, category, Category, Ctx};
use crate::announcer::Class;

pub(super) fn appearance(ctx: &Rc<Ctx>) -> Category {
    let row = category("Appearance", "Theme and message text size");
    let settings = ctx.prefs.get();

    let scheme_labels: Vec<&str> = ColorScheme::ALL.iter().map(|s| s.label()).collect();
    let scheme = adw::ComboRow::builder()
        .title("Theme")
        .model(&gtk::StringList::new(&scheme_labels))
        .selected(
            ColorScheme::ALL
                .iter()
                .position(|s| *s == settings.color_scheme)
                .unwrap_or(0) as u32,
        )
        .build();
    row.add_row(&scheme);
    scheme.connect_selected_notify(clone!(
        #[strong]
        ctx,
        move |combo| {
            let Some(value) = ColorScheme::ALL.get(combo.selected() as usize).copied() else {
                return;
            };
            ctx.prefs.update(|settings| settings.color_scheme = value);
        }
    ));

    let (min, max) = AppSettings::FONT_SCALE_RANGE;
    let scale = adw::SpinRow::builder()
        .title("Message text size")
        .subtitle("A multiplier applied to the conversation")
        .adjustment(&gtk::Adjustment::new(
            settings.font_scale,
            min,
            max,
            0.05,
            0.1,
            0.0,
        ))
        .digits(2)
        .build();
    row.add_row(&scale);
    scale.connect_value_notify(clone!(
        #[strong]
        ctx,
        move |spin| {
            let value = spin.value();
            ctx.prefs.update(|settings| settings.font_scale = value);
        }
    ));

    row
}

pub(super) fn accessibility(ctx: &Rc<Ctx>) -> Category {
    let row = category(
        "Accessibility and behaviour",
        "How much is spoken, which key sends, read receipts",
    );
    let settings = ctx.prefs.get();

    let verbosity_labels: Vec<&str> = Verbosity::ALL.iter().map(|v| v.label()).collect();
    let verbosity = adw::ComboRow::builder()
        .title("Spoken announcements")
        .subtitle("How much the app says on its own")
        .model(&gtk::StringList::new(&verbosity_labels))
        .selected(
            Verbosity::ALL
                .iter()
                .position(|v| *v == settings.verbosity)
                .unwrap_or(1) as u32,
        )
        .build();
    row.add_row(&verbosity);
    verbosity.connect_selected_notify(clone!(
        #[strong]
        ctx,
        move |combo| {
            let Some(value) = Verbosity::ALL.get(combo.selected() as usize).copied() else {
                return;
            };
            ctx.prefs.update(|settings| settings.verbosity = value);
            // Announced as urgent so it is heard even when the new tier would
            // otherwise silence it.
            ctx.announcer
                .announce(Class::Urgent, &format!("Announcements: {}", value.label()));
        }
    ));

    let enter = adw::SwitchRow::builder()
        .title("Enter sends the message")
        .subtitle("When off, Enter starts a new line and Ctrl+Enter sends")
        .active(settings.send_by_enter)
        .build();
    row.add_row(&enter);
    enter.connect_active_notify(clone!(
        #[strong]
        ctx,
        move |switch| {
            let on = switch.is_active();
            ctx.prefs.update(|settings| settings.send_by_enter = on);
        }
    ));

    let mark_read = adw::SwitchRow::builder()
        .title("Mark messages as read while reading")
        .subtitle("When off, messages stay unread until you send something")
        .active(settings.mark_read_on_scroll)
        .build();
    row.add_row(&mark_read);
    mark_read.connect_active_notify(clone!(
        #[strong]
        ctx,
        move |switch| {
            let on = switch.is_active();
            ctx.prefs
                .update(|settings| settings.mark_read_on_scroll = on);
        }
    ));

    row
}

pub(super) fn about() -> Category {
    let row = category("About", concat!("Lingram ", env!("CARGO_PKG_VERSION")));
    row.add_row(&action_row(
        "Lingram",
        concat!(
            "version ",
            env!("CARGO_PKG_VERSION"),
            " — keyboard-first Telegram for Linux"
        ),
    ));
    row.add_row(&action_row(
        "Settings file",
        "~/.local/share/lingram/settings.json",
    ));
    row
}
