//! The microphone and speaker the whole application uses.
//!
//! One choice, not one per feature: see [`crate::audio`] for why, and for
//! how the same id reaches GStreamer, NTgCalls and the sound server. The list
//! is rebuilt on every visit because devices are plugged in and unplugged
//! while the app runs — the same reason the account categories re-read the
//! server.

use std::cell::RefCell;
use std::rc::Rc;

use tg_core::settings::DevicePreference;
use tg_i18n::t;

use crate::announcer::Class;
use crate::audio::{AudioDevice, Direction};

use super::{category, choice_row, on_open, set_choices, Category, Ctx};

pub(super) fn build(ctx: &Rc<Ctx>) -> Category {
    let category = category(
        "audio",
        &t!("settings-audio-title"),
        &t!("settings-audio-subtitle"),
    )
    .with_icon(
        &["audio-speakers-symbolic", "audio-volume-high-symbolic"],
        6,
    );
    let microphone = device_row(
        ctx,
        &category,
        Direction::Input,
        &t!("settings-audio-microphone"),
        &t!("settings-audio-microphone-subtitle"),
    );
    let speaker = device_row(
        ctx,
        &category,
        Direction::Output,
        &t!("settings-audio-speaker"),
        &t!("settings-audio-speaker-subtitle"),
    );
    on_open(&category, move || {
        microphone();
        speaker();
    });
    category
}

/// Adds one device chooser and returns the closure that reloads it.
fn device_row(
    ctx: &Rc<Ctx>,
    category: &Category,
    direction: Direction,
    title: &str,
    subtitle: &str,
) -> impl Fn() {
    let (row, drop_down) = choice_row(
        title,
        subtitle,
        &[t!("settings-device-system-default").as_str()],
        0,
    );
    category.add_row(row.widget());

    // The widget's positions mean nothing on their own: position 0 is always
    // "follow the system", and the rest shift as devices come and go.
    let choices: Rc<RefCell<Vec<DevicePreference>>> =
        Rc::new(RefCell::new(vec![DevicePreference::default()]));

    drop_down.connect_selected_notify({
        let ctx = Rc::clone(ctx);
        let choices = Rc::clone(&choices);
        move |drop_down| {
            // Reloading the list moves the selection; without this the reload
            // would write the value back as if the user had chosen it.
            if ctx.syncing.get() {
                return;
            }
            // A position with no entry is no choice at all — not "System
            // default", which written here would erase the device the user
            // picked.
            let Some(chosen) = choices.borrow().get(drop_down.selected() as usize).cloned() else {
                return;
            };
            let device = chosen.name.as_str();
            let spoken = match (direction, chosen.follows_system()) {
                (Direction::Input, true) => t!("settings-audio-microphone-follows-system"),
                (Direction::Input, false) => t!("settings-audio-microphone-set", device = device),
                (Direction::Output, true) => t!("settings-audio-speaker-follows-system"),
                (Direction::Output, false) => t!("settings-audio-speaker-set", device = device),
            };
            ctx.prefs.update(|settings| match direction {
                Direction::Input => settings.audio_input = chosen,
                Direction::Output => settings.audio_output = chosen,
            });
            ctx.announcer.announce(Class::Info, &spoken);
        }
    });

    let reload = {
        let ctx = Rc::clone(ctx);
        let choices = Rc::clone(&choices);
        move || {
            let devices = ctx.audio.list(direction);
            let preference = ctx.audio.preference(direction);
            let mut options = vec![DevicePreference::default()];
            options.extend(devices.iter().map(AudioDevice::preference));
            // A device that is remembered but not plugged in stays on the
            // list, named as such. Dropping it would silently redraw the
            // choice as "System default" and give the user nothing to
            // recognise when they plug the headset back in.
            if !preference.follows_system() && !options.iter().any(|o| o.id == preference.id) {
                options.push(preference.clone());
            }
            let labels: Vec<String> = options
                .iter()
                .map(|option| {
                    if option.follows_system() {
                        t!("settings-device-system-default")
                    } else if devices.iter().any(|device| device.id == option.id) {
                        option.name.clone()
                    } else {
                        t!(
                            "settings-device-not-connected",
                            device = option.name.as_str()
                        )
                    }
                })
                .collect();
            let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            // Always found: "System default" is entry 0 and a remembered
            // device was added above if it was missing. Not finding it would
            // redraw that device as "System default" — the outcome the list
            // is built to avoid — so it is logged rather than passed over.
            let selected = options
                .iter()
                .position(|option| option.id == preference.id)
                .unwrap_or_else(|| {
                    tracing::warn!(
                        id = %preference.id,
                        "the audio preference is missing from its own option list"
                    );
                    0
                }) as u32;

            *choices.borrow_mut() = options;
            set_choices(&ctx, &drop_down, &label_refs, selected);
        }
    };
    reload();
    reload
}
