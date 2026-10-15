//! Call-only media defaults.
//!
//! The microphone and speaker used to live here. They are in **Audio** now,
//! because a device choice that only applied to calls left voice messages
//! and media playing somewhere else. What is left is the camera: it has no
//! meaning outside a video call, and unlike the audio devices it is
//! enumerated by NTgCalls rather than GStreamer, since nothing else in the
//! app opens a camera.

use std::rc::Rc;

use tg_core::settings::DevicePreference;
use tg_i18n::t;

use crate::call_native::{DeviceKind, MediaDevice, NativeLibrary};

use super::{action_row, category, choice_row, Category, Ctx};

pub(super) fn build(ctx: &Rc<Ctx>, native: Option<&NativeLibrary>) -> Category {
    let category = category(
        "calls",
        &t!("settings-calls-title"),
        &t!("settings-calls-camera-description"),
    )
    .with_icon(&["call-start-symbolic"], 3);
    let Some(native) = native else {
        category.add_row(&action_row(
            &t!("settings-calls-unavailable"),
            &t!("settings-calls-unavailable-subtitle"),
        ));
        return category;
    };
    add_camera(ctx, &category, native, &ctx.prefs.get().call_camera);
    add_engine(&category, native);
    category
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

fn add_camera(
    ctx: &Rc<Ctx>,
    category: &Category,
    native: &NativeLibrary,
    preference: &DevicePreference,
) {
    let inventory = native.devices();
    let cameras = inventory.list(DeviceKind::Camera);
    let mut choices: Vec<Option<MediaDevice>> = vec![None];
    choices.extend(cameras.iter().cloned().map(Some));
    let labels: Vec<String> = std::iter::once(t!("settings-device-system-default"))
        .chain(cameras.iter().map(|device| device.name.clone()))
        .collect();
    let labels_ref: Vec<&str> = labels.iter().map(String::as_str).collect();
    let selected = choices
        .iter()
        .position(|choice| {
            choice
                .as_ref()
                .is_some_and(|device| device.id() == preference.id)
        })
        .unwrap_or(0) as u32;
    let (row, dropdown) = choice_row(
        &t!("settings-calls-camera"),
        &t!("settings-calls-camera-description"),
        &labels_ref,
        selected,
    );
    let choices = Rc::new(choices);
    dropdown.connect_selected_notify({
        let ctx = Rc::clone(ctx);
        move |dropdown| {
            let preference = choices
                .get(dropdown.selected() as usize)
                .and_then(Clone::clone)
                .map(|device| device.preference())
                .unwrap_or_default();
            ctx.prefs
                .update(|settings| settings.call_camera = preference);
            ctx.announcer.announce(
                crate::announcer::Class::Info,
                &t!("settings-calls-camera-saved"),
            );
        }
    });
    category.add_row(row.widget());
}
