//! The microphone and speaker the whole application uses.
//!
//! One choice, not one per feature: see `audio.rs` for why, and for how the
//! same id reaches GStreamer, NTgCalls and the sound server. The list is
//! rebuilt on every visit because devices are plugged in and unplugged while
//! the app runs — the same reason the account categories re-read the server.

use std::cell::RefCell;
use std::rc::Rc;

use tg_core::settings::DevicePreference;

use crate::announcer::Class;
use crate::audio::{AudioDevice, Direction};

use super::{category, choice_row, on_open, set_choices, Category, Ctx};

pub(super) fn build(ctx: &Rc<Ctx>) -> Category {
    let category = category(
        "audio",
        "Audio",
        "The microphone and speaker used everywhere: calls, voice messages, media playback and sounds",
    )
        .with_icon(&["audio-speakers-symbolic", "audio-volume-high-symbolic"], 6);
    let microphone = device_row(
        ctx,
        &category,
        Direction::Input,
        "Microphone",
        "Records voice messages and calls",
    );
    let speaker = device_row(
        ctx,
        &category,
        Direction::Output,
        "Speaker",
        "Plays voice messages, media, sound cues and calls",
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
    title: &'static str,
    subtitle: &str,
) -> impl Fn() {
    let (row, drop_down) = choice_row(title, subtitle, &["System default"], 0);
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
            let chosen = choices
                .borrow()
                .get(drop_down.selected() as usize)
                .cloned()
                .unwrap_or_default();
            let spoken = if chosen.follows_system() {
                format!("{title} follows the system default")
            } else {
                format!("{title} set to {}", chosen.name)
            };
            ctx.prefs.update(|settings| match direction {
                Direction::Input => settings.audio_input = chosen.clone(),
                Direction::Output => settings.audio_output = chosen.clone(),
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
                        "System default".to_owned()
                    } else if devices.iter().any(|device| device.id == option.id) {
                        option.name.clone()
                    } else {
                        format!("{} — not connected", option.name)
                    }
                })
                .collect();
            let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
            let selected = options
                .iter()
                .position(|option| option.id == preference.id)
                .unwrap_or(0) as u32;

            *choices.borrow_mut() = options;
            ctx.quietly(|| set_choices(&drop_down, &label_refs, selected));
        }
    };
    reload();
    reload
}
