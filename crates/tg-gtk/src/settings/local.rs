//! The categories backed by this client's own preferences rather than by
//! Telegram: appearance, accessibility and behaviour, and About.

use std::rc::Rc;

use glib::clone;
use tg_core::settings::{
    nearest_playback_speed, AppSettings, ColorScheme, Verbosity, PLAYBACK_SPEEDS,
};

use super::{action_row, category, Category, Ctx};
use crate::announcer::Class;

pub(super) fn appearance(ctx: &Rc<Ctx>) -> Category {
    let row = category(
        "appearance",
        "Appearance",
        "Theme, message text size, and where conversations open",
    )
    .with_icon(
        &[
            "applications-graphics-symbolic",
            "preferences-desktop-appearance-symbolic",
        ],
        2,
    );
    let settings = ctx.prefs.get();

    let scheme_labels: Vec<String> = ColorScheme::ALL.iter().map(|s| s.label()).collect();
    let scheme_labels: Vec<&str> = scheme_labels.iter().map(String::as_str).collect();
    let (scheme_row, scheme) = super::choice_row(
        "Theme",
        "Light, dark, or whatever the desktop uses",
        &scheme_labels,
        ColorScheme::ALL
            .iter()
            .position(|s| *s == settings.color_scheme)
            .unwrap_or(0) as u32,
    );
    row.add_row(scheme_row.widget());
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

    // Split view is here rather than under Accessibility because it is about
    // where the conversation is drawn. What it buys is a keyboard promise: a
    // window of its own is the only container Tab cannot leave, so nothing
    // outside the conversation is reachable until Escape closes it.
    let split_view = adw::SwitchRow::builder()
        .title("Split view: conversations in their own window")
        .subtitle(
            "Opening a chat opens a separate window holding only that conversation; Tab stays inside it and Escape closes it and returns to the chat list",
        )
        .active(settings.split_view)
        .build();
    row.add_row(&split_view);
    split_view.connect_active_notify(clone!(
        #[strong]
        ctx,
        move |switch| {
            let on = switch.is_active();
            ctx.prefs.update(|settings| settings.split_view = on);
        }
    ));

    row
}

pub(super) fn accessibility(ctx: &Rc<Ctx>) -> Category {
    let row = category(
        "accessibility-and-behaviour",
        "Accessibility and behaviour",
        "How much is spoken, which key sends, voice message speed, read receipts",
    )
    .with_icon(&["preferences-desktop-accessibility-symbolic"], 5);
    let settings = ctx.prefs.get();

    let verbosity_labels: Vec<String> = Verbosity::ALL.iter().map(|v| v.label()).collect();
    let verbosity_labels: Vec<&str> = verbosity_labels.iter().map(String::as_str).collect();
    let (verbosity_row, verbosity) = super::choice_row(
        "Spoken announcements",
        "How much the app says on its own",
        &verbosity_labels,
        Verbosity::ALL
            .iter()
            .position(|v| *v == settings.verbosity)
            .unwrap_or(1) as u32,
    );
    row.add_row(verbosity_row.widget());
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

    // The rate a voice message *starts* at. Shift+Left/Right still change the
    // one in hand; that is deliberately not written back here, because a rate
    // picked for one long message is not a decision about every future one.
    let speed_labels: Vec<String> = PLAYBACK_SPEEDS
        .iter()
        .map(|s| tg_summary::playback_speed_label(*s))
        .collect();
    let speed_refs: Vec<&str> = speed_labels.iter().map(String::as_str).collect();
    let (speed_row, speed) = super::choice_row(
        "Voice message speed",
        "The speed voice messages start playing at; Shift with Left and Right change the one playing",
        &speed_refs,
        PLAYBACK_SPEEDS
            .iter()
            .position(|s| *s == nearest_playback_speed(settings.voice_playback_speed))
            .unwrap_or(3) as u32,
    );
    row.add_row(speed_row.widget());
    speed.connect_selected_notify(clone!(
        #[strong]
        ctx,
        move |combo| {
            let Some(value) = PLAYBACK_SPEEDS.get(combo.selected() as usize).copied() else {
                return;
            };
            ctx.prefs
                .update(|settings| settings.voice_playback_speed = value);
            ctx.announcer
                .announce(Class::Info, &tg_summary::playback_speed_announcement(value));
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

pub(super) fn about(ctx: &Rc<Ctx>) -> Category {
    let row = category(
        "about",
        "About",
        concat!("Lingram ", env!("CARGO_PKG_VERSION")),
    )
    .with_icon(&["help-about-symbolic"], 4);
    row.add_row(&action_row(
        "Lingram",
        concat!(
            "version ",
            env!("CARGO_PKG_VERSION"),
            " — keyboard-first Telegram for Linux"
        ),
    ));
    // The file really in use, not where it usually is: the data directory
    // follows `XDG_DATA_HOME`, and the user reading this is usually about to
    // go and look at it.
    row.add_row(&action_row(
        "Settings file",
        &ctx.prefs.file().display().to_string(),
    ));
    row
}
