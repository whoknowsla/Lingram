//! Call-only media defaults.
//!
//! The microphone and speaker used to live here. They are in **Audio** now,
//! because a device choice that only applied to calls left voice messages
//! and media playing somewhere else. What is left is the camera: it has no
//! meaning outside a video call, and unlike the audio devices it is
//! enumerated by NTgCalls rather than GStreamer, since nothing else in the
//! app opens a camera.

use std::cell::RefCell;
use std::rc::Rc;

use glib::prelude::ObjectExt;
use tg_core::settings::DevicePreference;
use tg_i18n::t;

use crate::announcer::Class;
use crate::call_native::{DeviceKind, MediaDevice, NativeLibrary, SETUP_SCRIPT};

use super::{action_row, category, choice_row, on_open, set_choices, Category, Ctx};

pub(super) fn build(ctx: &Rc<Ctx>, native: Option<&NativeLibrary>) -> Category {
    let category = category(
        "calls",
        &t!("settings-calls-title"),
        &t!("settings-calls-subtitle"),
    )
    .with_icon(&["call-start-symbolic"], 3);
    let Some(native) = native else {
        category.add_row(&action_row(
            &t!("settings-calls-unavailable"),
            &t!("settings-calls-unavailable-subtitle", script = SETUP_SCRIPT),
        ));
        return category;
    };
    let reload = add_camera(ctx, &category, native);
    add_join_unmuted(ctx, &category);
    on_open(&category, reload);
    add_engine(&category, native);
    category
}

/// Whether video chats are joined with the microphone on.
fn add_join_unmuted(ctx: &Rc<Ctx>, category: &Category) {
    let switch = adw::SwitchRow::builder()
        .title(t!("settings-calls-join-unmuted"))
        .subtitle(t!("settings-calls-join-unmuted-subtitle"))
        .active(ctx.prefs.read(|settings| settings.join_video_chats_unmuted))
        .build();
    let weak_ctx = Rc::downgrade(ctx);
    switch.connect_active_notify(move |switch| {
        let Some(ctx) = weak_ctx.upgrade().filter(|ctx| !ctx.syncing.get()) else {
            return;
        };
        let on = switch.is_active();
        ctx.prefs
            .update(|settings| settings.join_video_chats_unmuted = on);
    });
    // Another account's Settings may change it (one preference for all).
    let weak_switch = switch.downgrade();
    super::follow_preferences(ctx, &switch, move |settings| {
        if let Some(switch) = weak_switch.upgrade() {
            switch.set_active(settings.join_video_chats_unmuted);
        }
    });
    category.add_row(&switch);
}

/// The loaded media engine, so a call problem can be told apart from the wrong
/// library being picked up off the system path.
///
/// A fact, not a control: the row is deliberately not activatable, because a
/// row that silently does nothing on Enter is worse than one plainly inert.
fn add_engine(category: &Category, native: &NativeLibrary) {
    let subtitle = match native.version() {
        Some(version) => format!("NTgCalls {version}"),
        None => t!("settings-calls-engine-no-version"),
    };
    category.add_row(&action_row(&t!("settings-calls-engine"), &subtitle));
}

/// The camera chooser, and the closure that rebuilds it from the engine's
/// device list and the saved preference.
///
/// Rebuilt on every visit, the way Audio is: a camera can be plugged in or
/// out while the app runs, and the preference can be changed on another
/// account's Settings page in the meantime.
fn add_camera(ctx: &Rc<Ctx>, category: &Category, native: &NativeLibrary) -> impl Fn() {
    let (row, dropdown) = choice_row(
        &t!("settings-calls-camera"),
        &t!("settings-calls-camera-description"),
        &[t!("settings-device-system-default").as_str()],
        0,
    );
    category.add_row(row.widget());

    // Position 0 is always "follow the system"; the rest are the entries
    // the last rebuild offered, in order.
    let choices: Rc<RefCell<Vec<DevicePreference>>> =
        Rc::new(RefCell::new(vec![DevicePreference::default()]));
    dropdown.connect_selected_notify({
        let ctx = Rc::clone(ctx);
        let choices = Rc::clone(&choices);
        move |dropdown| {
            // A rebuild moves the selection; that is not the user choosing.
            if ctx.syncing.get() {
                return;
            }
            let Some(preference) = choices.borrow().get(dropdown.selected() as usize).cloned()
            else {
                return;
            };
            let spoken = if preference.follows_system() {
                t!("settings-calls-camera-follows-system")
            } else {
                t!(
                    "settings-calls-camera-set",
                    device = preference.name.as_str()
                )
            };
            ctx.prefs
                .update(move |settings| settings.call_camera = preference);
            ctx.announcer.announce(Class::Info, &spoken);
        }
    });

    let ctx = Rc::clone(ctx);
    let native = native.clone();
    let draw = move |re_enumerate: bool| {
        // The engine's list is the one it read when it loaded, and is read
        // again only when audio hardware changes during a call: without this,
        // a camera plugged in since start-up would never be offered.
        if re_enumerate {
            native.refresh_devices();
        }
        let inventory = native.devices();
        let preference = ctx.prefs.get().call_camera;
        let (options, labels) = camera_choices(inventory.list(DeviceKind::Camera), &preference);
        let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
        let selected = options
            .iter()
            .position(|option| option.id == preference.id)
            .unwrap_or(0) as u32;
        *choices.borrow_mut() = options;
        set_choices(&ctx, &dropdown, &label_refs, selected);
    };
    // At start-up the list the engine has just read is current; every visit
    // after that reads it again.
    draw(false);
    move || draw(true)
}

/// What the camera chooser offers, and how each entry is named.
///
/// "System default" first. A camera whose descriptor carries no id is left
/// out: what is saved is the id, and an empty one *is* "System default", so
/// choosing it would quietly save the other answer. A remembered camera that
/// is not plugged in stays on the list, named as such, as in Audio — dropping
/// it would redraw the choice as "System default" while the preference
/// still names the camera, and the first touch of the chooser would erase it.
fn camera_choices(
    cameras: &[MediaDevice],
    preference: &DevicePreference,
) -> (Vec<DevicePreference>, Vec<String>) {
    let connected: Vec<DevicePreference> = cameras
        .iter()
        .map(MediaDevice::preference)
        .filter(|camera| {
            let offered = !camera.follows_system();
            if !offered {
                // Left out on purpose, but not without a trace: otherwise a
                // camera the engine found and this list dropped is invisible
                // in a bug report.
                tracing::warn!(name = %camera.name, "camera descriptor carries no id; not offered");
            }
            offered
        })
        .collect();
    let mut options = vec![DevicePreference::default()];
    options.extend(connected.iter().cloned());
    if !preference.follows_system() && !connected.iter().any(|c| c.id == preference.id) {
        options.push(preference.clone());
    }
    let labels = options
        .iter()
        .map(|option| {
            if option.follows_system() {
                t!("settings-device-system-default")
            } else if connected.iter().any(|camera| camera.id == option.id) {
                option.name.clone()
            } else {
                t!(
                    "settings-device-not-connected",
                    device = option.name.as_str()
                )
            }
        })
        .collect();
    (options, labels)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(name: &str, metadata: &str) -> MediaDevice {
        MediaDevice {
            name: name.to_owned(),
            metadata: metadata.to_owned(),
        }
    }

    fn remembered(name: &str, id: &str) -> DevicePreference {
        DevicePreference {
            name: name.to_owned(),
            id: id.to_owned(),
        }
    }

    #[test]
    fn a_camera_without_an_id_is_not_offered_as_a_choice() {
        let cameras = [
            camera("Webcam", r#"{"id":"/dev/video0"}"#),
            camera("Mystery", "not json"),
        ];
        let (options, labels) = camera_choices(&cameras, &DevicePreference::default());
        assert_eq!(
            options.iter().map(|o| o.id.as_str()).collect::<Vec<_>>(),
            ["", "/dev/video0"]
        );
        assert_eq!(labels, ["System default", "Webcam"]);
    }

    #[test]
    fn a_remembered_camera_that_is_unplugged_stays_selectable() {
        let cameras = [camera("Webcam", r#"{"id":"/dev/video0"}"#)];
        let preference = remembered("Studio camera", "/dev/video2");
        let (options, labels) = camera_choices(&cameras, &preference);
        assert_eq!(options.last(), Some(&preference));
        assert_eq!(
            labels,
            ["System default", "Webcam", "Studio camera, not connected"]
        );
    }

    /// The script's path reaches the sentence as it is typed, in every
    /// language.
    #[test]
    fn the_missing_engine_row_names_the_setup_script() {
        let subtitle = || t!("settings-calls-unavailable-subtitle", script = SETUP_SCRIPT);
        assert_eq!(
            subtitle(),
            "Run scripts/setup-ntgcalls.sh, then restart Lingram"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                subtitle(),
                "scripts/setup-ntgcalls.sh betiğini çalıştırın, ardından Lingram'ı yeniden \
                 başlatın"
            );
        });
    }
}
