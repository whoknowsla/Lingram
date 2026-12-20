//! One microphone and one speaker for the whole application.
//!
//! The device a user picks is not a call setting. A blind user who routes
//! Telegram to a headset means *Telegram*, not "the call part of Telegram" —
//! a voice message that answers on the laptop speakers while the call it
//! replies to went to the headset is a bug, not a nuance. So the choice lives
//! here, once, and every audio path in the app resolves it:
//!
//! * calls, through NTgCalls' own device list (`call_native.rs`),
//! * voice-message playback and recording, and the cues (`voice.rs`,
//!   `sounds.rs`), by building the sink or source element themselves,
//! * libmpv music/video playback, through its PulseAudio/ALSA device name,
//! * the GStreamer video fallback, which runs on `GtkMediaFile` and exposes
//!   no device API at all — see `route_foreign_streams`.
//!
//! The identifier stored in settings is the platform's own: a PulseAudio node
//! name, or an ALSA PCM where there is no sound server. That is deliberately
//! *not* any one library's descriptor, because it is the only name all three
//! backends above already agree on — it is what `pactl` prints, what
//! NTgCalls reports, and what GStreamer's `device` property takes.

use std::cell::{Cell, RefCell};
use std::ffi::OsStr;
use std::rc::Rc;
use std::time::Duration;

use gstreamer as gst;
use gstreamer::prelude::*;
use gtk::gio;
use gtk::glib;
use tg_core::settings::DevicePreference;

use crate::prefs::Prefs;

/// How long to keep looking for a stream the app did not open itself. GTK
/// creates the fallback video stream well after `play()` returns, and how
/// long "well after" is depends on how long the decoder takes.
const ROUTING_ATTEMPTS: [u64; 4] = [150, 400, 900, 1800];

/// How long playback waits for the list of streams this process already
/// has. The video starts once it is in, so a sound server slow to answer
/// must not hold the picture up for longer than this.
const SNAPSHOT_TIMEOUT: Duration = Duration::from_millis(500);

/// How long to let the system's device list stop moving before reading it.
/// Long enough to cover a card switching profile, short enough that plugging
/// in a headset still feels immediate.
const DEVICE_SETTLE: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Direction {
    Input,
    Output,
}

impl Direction {
    fn device_class(self) -> &'static str {
        match self {
            Direction::Input => "Audio/Source",
            Direction::Output => "Audio/Sink",
        }
    }
}

/// One device the user can choose, as GStreamer sees it.
#[derive(Clone)]
pub struct AudioDevice {
    /// The platform identifier, shared with `pactl` and NTgCalls.
    pub id: String,
    /// What Settings shows.
    pub name: String,
    direction: Direction,
    /// Whether the sound server routes to this device when nobody chose one
    /// (the PulseAudio provider's `is-default`, the answer `pactl
    /// get-default-sink` gives).
    is_default: bool,
    /// The GStreamer element the device creates (`pulsesink`, `alsasrc`…),
    /// read once from the element `describe` already had to build. It decides
    /// which backend a device belongs to and how libmpv names it, and asking
    /// again meant instantiating a whole element per device per question.
    factory: Option<String>,
    /// Kept rather than rebuilt from the id: the device knows which element
    /// to instantiate and how to configure it, and asking it is the only way
    /// that stays correct when a machine has no sound server at all.
    device: gst::Device,
}

/// The application's audio routing, live.
#[derive(Clone)]
pub struct Audio {
    inner: Rc<Inner>,
}

struct Inner {
    devices: RefCell<Vec<AudioDevice>>,
    input: RefCell<DevicePreference>,
    output: RefCell<DevicePreference>,
    /// Run when the answer to "which device should I be using?" may have
    /// changed — either the preference or the hardware behind it.
    listeners: RefCell<Vec<Rc<dyn Fn()>>>,
    /// Held for the life of the app: dropping the monitor stops device
    /// notifications, and dropping the guard removes the watch that applies
    /// them.
    monitor: Option<gst::DeviceMonitor>,
    watch: RefCell<Option<gst::bus::BusWatchGuard>>,
    /// Set while a reload is already scheduled, so a burst of device messages
    /// costs one pass over the list rather than one each.
    settling: Cell<bool>,
}

impl Audio {
    /// Starts watching the system's devices and follows `prefs` from here on.
    pub fn new(prefs: &Prefs) -> Audio {
        let audio = Audio {
            inner: Rc::new(Inner {
                devices: RefCell::new(Vec::new()),
                input: RefCell::new(DevicePreference::default()),
                output: RefCell::new(DevicePreference::default()),
                listeners: RefCell::new(Vec::new()),
                monitor: start_monitor(),
                watch: RefCell::new(None),
                settling: Cell::new(false),
            }),
        };
        audio.reload_devices();
        audio.watch_devices();

        let follower = audio.clone();
        prefs.connect_changed(move |settings| {
            let changed = {
                let mut input = follower.inner.input.borrow_mut();
                let mut output = follower.inner.output.borrow_mut();
                let changed = *input != settings.audio_input || *output != settings.audio_output;
                input.clone_from(&settings.audio_input);
                output.clone_from(&settings.audio_output);
                changed
            };
            if changed {
                follower.notify();
            }
        });
        audio
    }

    /// Runs `listener` whenever the device this app should be using may have
    /// changed: the user picked another one, or the hardware behind the
    /// current choice appeared or went away.
    ///
    /// Anything holding a device open for a long time — a call above all —
    /// has to be told, not left on a device that is no longer the answer.
    /// Telegram Desktop draws the same line: `Calls::Call::setupMediaDevices`
    /// pushes every change of the resolved id straight into the running
    /// tgcalls instance rather than waiting for the next call
    /// (`calls_call.cpp`).
    pub fn connect_changed(&self, listener: impl Fn() + 'static) {
        self.inner.listeners.borrow_mut().push(Rc::new(listener));
    }

    fn notify(&self) {
        // Cloned before calling out: a listener may add another.
        let listeners = self.inner.listeners.borrow().clone();
        for listener in listeners {
            listener();
        }
    }

    /// The devices Settings offers, most useful first.
    pub fn list(&self, direction: Direction) -> Vec<AudioDevice> {
        self.inner
            .devices
            .borrow()
            .iter()
            .filter(|device| device.direction == direction)
            .cloned()
            .collect()
    }

    pub fn preference(&self, direction: Direction) -> DevicePreference {
        match direction {
            Direction::Input => self.inner.input.borrow().clone(),
            Direction::Output => self.inner.output.borrow().clone(),
        }
    }

    /// The sink a playback pipeline should use, or `None` for "whatever the
    /// system is routing to", which is also what a preferred device that is
    /// no longer plugged in falls back to.
    pub fn sink(&self) -> Option<gst::Element> {
        self.element(Direction::Output)
    }

    /// The source a recording pipeline should use, on the same terms.
    pub fn source(&self) -> Option<gst::Element> {
        self.element(Direction::Input)
    }

    /// Points a `playbin` at the chosen speaker. Kept as one call because
    /// every pipeline in the app that plays anything needs exactly this.
    pub fn apply_to_playbin(&self, playbin: &gst::Element) {
        if let Some(sink) = self.sink() {
            playbin.set_property("audio-sink", &sink);
        }
    }

    /// The selected output in libmpv's `audio-device` syntax. `None` means
    /// follow the system default, including when a saved device disappeared.
    pub fn mpv_output(&self) -> Option<String> {
        let preference = self.preference(Direction::Output);
        if preference.follows_system() {
            return None;
        }
        let devices = self.inner.devices.borrow();
        let device = devices
            .iter()
            .find(|device| device.direction == Direction::Output && device.id == preference.id)?;
        mpv_device_name(device.factory.as_deref(), &device.id)
    }

    fn element(&self, direction: Direction) -> Option<gst::Element> {
        let preference = self.preference(direction);
        if preference.follows_system() {
            return None;
        }
        let Some(device) = self
            .inner
            .devices
            .borrow()
            .iter()
            .find(|device| device.direction == direction && device.id == preference.id)
            .cloned()
        else {
            tracing::info!(
                device = %preference.name,
                "the preferred audio device is not present; using the system default"
            );
            return None;
        };
        match device.device.create_element(None) {
            Ok(element) => Some(element),
            Err(e) => {
                tracing::warn!(error = %e, device = %device.name, "audio device could not be opened");
                None
            }
        }
    }

    /// Moves this process's remaining PulseAudio streams onto the chosen
    /// speaker.
    ///
    /// Every pipeline the app builds itself is pointed at the device directly,
    /// which is exact and takes effect on the first sample. The GStreamer
    /// video fallback is not one of those: it runs on `GtkMediaFile`, whose pipeline is
    /// private to GTK — there is no property, no signal and no environment
    /// variable that selects its output device (`PULSE_SINK` is not read by
    /// libpulse; that was checked, not assumed). Asking the sound server to
    /// move the stream afterwards is the only mechanism left, and it is the
    /// same one a user would reach for in their own mixer.
    ///
    /// `start` is what opens the stream — making the `GtkMediaFile`, whose
    /// pipeline prerolls the moment its file is set, before any `play()` —
    /// and it runs here, once this process's existing streams have been
    /// listed. Only a GStreamer stream missing from that list is moved: the
    /// others are pipelines the app already pointed at the device itself. A
    /// call is never a candidate, before or after: its streams belong to
    /// NTgCalls' own sound-server client, and the user may have routed it
    /// somewhere else in its own window. Moving "every stream this process
    /// owns" took that call with it, and a cue or voice message that happened
    /// to be playing counted as the stream found, which ended the search
    /// before GTK had opened the one it was for.
    ///
    /// Every attempt runs, because a cue or voice message starting meanwhile
    /// is a GStreamer stream too and nothing in the listing tells it from
    /// GTK's; it already plays on the chosen speaker, so moving it there
    /// changes nothing. A stream already moved is not moved again. The
    /// preference is read at each attempt, so a speaker chosen while the
    /// search runs is the one the stream goes to.
    ///
    /// When the user follows the system default, or there is no
    /// PulseAudio-compatible server to ask, `start` runs and nothing moves.
    pub fn route_foreign_streams(&self, start: impl FnOnce() + 'static) {
        if self.preference(Direction::Output).follows_system() {
            start();
            return;
        }
        let audio = self.clone();
        glib::spawn_future_local(async move {
            let before = glib::future_with_timeout(SNAPSHOT_TIMEOUT, gstreamer_streams())
                .await
                .ok()
                .flatten();
            start();
            // No listing: without one there is no telling the new stream from
            // the call, and a server that cannot list will not move either.
            let Some(mut known) = before else {
                return;
            };
            for delay in ROUTING_ATTEMPTS {
                glib::timeout_future(Duration::from_millis(delay)).await;
                let sink = audio.preference(Direction::Output);
                if sink.follows_system() {
                    return;
                }
                move_new_streams(&sink.id, &mut known).await;
            }
        });
    }

    fn reload_devices(&self) {
        let Some(monitor) = self.inner.monitor.as_ref() else {
            return;
        };
        let devices = preferred_backend(
            monitor
                .devices()
                .into_iter()
                .filter_map(describe)
                .collect::<Vec<_>>(),
        );
        let defaults = SystemDefaults {
            input: default_id(&devices, Direction::Input),
            output: default_id(&devices, Direction::Output),
        };
        let defaults_changed = {
            let mut held = system_defaults().lock().unwrap_or_else(|e| e.into_inner());
            let changed = *held != defaults;
            *held = defaults;
            changed
        };
        let changed = {
            let mut held = self.inner.devices.borrow_mut();
            let changed = held.len() != devices.len()
                || held
                    .iter()
                    .zip(&devices)
                    .any(|(before, after)| !before.same_listing(after));
            *held = devices;
            // A new default changes what "System default" means to a call
            // that follows it, even when no device came or went.
            changed || defaults_changed
        };
        if changed {
            self.notify();
        }
    }

    /// Devices come and go while the app runs — a headset is plugged in, a
    /// Bluetooth speaker disconnects — and a stale list would offer Settings
    /// a device that cannot be opened, or hide the one the user just
    /// attached.
    fn watch_devices(&self) {
        let Some(bus) = self.inner.monitor.as_ref().and_then(|m| m.bus().into()) else {
            return;
        };
        let audio = self.clone();
        let watch = bus.add_watch_local(move |_, message| {
            if matches!(
                message.view(),
                gst::MessageView::DeviceAdded(_)
                    | gst::MessageView::DeviceRemoved(_)
                    | gst::MessageView::DeviceChanged(_)
            ) {
                audio.reload_devices_when_settled();
            }
            glib::ControlFlow::Continue
        });
        *self.inner.watch.borrow_mut() = watch.ok();
    }

    /// Re-reads the device list once the burst of messages has stopped.
    ///
    /// Device messages do not arrive one at a time. A card changing profile —
    /// which is what a USB headset does the moment something opens it —
    /// removes several nodes and adds them back over a few hundred
    /// milliseconds, and a monitor with `show_all_devices` set sees each of
    /// them through more than one provider. Answering every message means
    /// resolving against a list that is still mid-change, and the answer it
    /// gives is "the device you chose is gone".
    fn reload_devices_when_settled(&self) {
        if self.inner.settling.get() {
            return;
        }
        self.inner.settling.set(true);
        let audio = self.clone();
        glib::timeout_add_local_once(DEVICE_SETTLE, move || {
            audio.inner.settling.set(false);
            audio.reload_devices();
        });
    }
}

/// The devices the sound server routes to when nobody chose one, as of the
/// last device-list reload.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct SystemDefaults {
    input: Option<String>,
    output: Option<String>,
}

/// Process-wide, because the call engine resolves "System default" outside
/// any one account's `Audio`, and the sound server has one default for all.
fn system_defaults() -> &'static std::sync::Mutex<SystemDefaults> {
    static DEFAULTS: std::sync::OnceLock<std::sync::Mutex<SystemDefaults>> =
        std::sync::OnceLock::new();
    DEFAULTS.get_or_init(Default::default)
}

/// The platform id of the device the system routes `direction` to, from the
/// live device monitor.
///
/// This used to be a `pactl get-default-*` subprocess, run and waited for on
/// the main loop at every call start and every hotplug during a call — a
/// sound server slow to answer froze the whole window, call controls
/// included. The monitor already knows: PulseAudio's GStreamer provider marks
/// the default device `is-default`, and the list is re-read whenever a device
/// changes. `None` where there is no sound server to ask (plain ALSA), which
/// is what `pactl` answered there too.
pub fn system_default_id(direction: Direction) -> Option<String> {
    let defaults = system_defaults().lock().unwrap_or_else(|e| e.into_inner());
    match direction {
        Direction::Input => defaults.input.clone(),
        Direction::Output => defaults.output.clone(),
    }
}

fn default_id(devices: &[AudioDevice], direction: Direction) -> Option<String> {
    devices
        .iter()
        .find(|device| device.direction == direction && device.is_default)
        .map(|device| device.id.clone())
}

impl AudioDevice {
    pub fn preference(&self) -> DevicePreference {
        DevicePreference {
            name: self.name.clone(),
            id: self.id.clone(),
        }
    }

    /// Whether the two describe the same entry as anything reading the list
    /// sees it. A device that keeps its id but is renamed, or is reported in
    /// the other direction or by another element, is a change Settings has to
    /// show — comparing ids alone left it showing the old name.
    fn same_listing(&self, other: &AudioDevice) -> bool {
        self.id == other.id
            && self.name == other.name
            && self.direction == other.direction
            && self.factory == other.factory
    }
}

fn start_monitor() -> Option<gst::DeviceMonitor> {
    if !crate::voice::ensure_gstreamer() {
        return None;
    }
    let monitor = gst::DeviceMonitor::new();
    // Without this the monitor reports only PipeWire's view of the machine:
    // a provider may declare that it *hides* another, and PipeWire's hides
    // both PulseAudio's and ALSA's. Its devices identify themselves by an
    // object serial that changes on every boot, so a preference stored from
    // that list would not survive a restart. Showing the hidden providers as
    // well is what leaves `preferred_backend` a choice to make.
    monitor.set_show_all_devices(true);
    monitor.add_filter(Some(Direction::Input.device_class()), None);
    monitor.add_filter(Some(Direction::Output.device_class()), None);
    if let Err(e) = monitor.start() {
        tracing::warn!(error = %e, "audio devices could not be enumerated");
        return None;
    }
    Some(monitor)
}

/// Turns a GStreamer device into something that can be stored and shown, or
/// discards it. A device is only usable here if the element it creates names
/// its device in a `device` property: that string is the shared identifier,
/// and without it there is nothing stable to persist.
fn describe(device: gst::Device) -> Option<AudioDevice> {
    let class = device.device_class();
    let direction = if class.contains("Source") {
        Direction::Input
    } else {
        Direction::Output
    };
    let element = device.create_element(None).ok()?;
    element.find_property("device")?;
    // Read untyped: a provider whose `device` is not a string is skipped like
    // any other device without a usable name, where the typed read would
    // panic and take the whole enumeration down with it.
    let id = element
        .property_value("device")
        .get::<Option<String>>()
        .ok()
        .flatten()?;
    if id.is_empty() {
        return None;
    }
    if direction == Direction::Input && is_monitor(&id) {
        return None;
    }
    let name = device.display_name().to_string();
    let is_default = device
        .properties()
        .and_then(|properties| properties.get::<bool>("is-default").ok())
        .unwrap_or(false);
    let factory = element.factory().map(|factory| factory.name().to_string());
    Some(AudioDevice {
        id,
        name: if name.is_empty() {
            tg_i18n::t!("audio-device-unnamed")
        } else {
            name
        },
        direction,
        is_default,
        factory,
        device,
    })
}

/// A monitor source is the sound server playing back what is already going
/// out. It is a legitimate capture device, but never the one a user means by
/// "microphone", so it is kept out of the input list.
fn is_monitor(id: &str) -> bool {
    id.ends_with(".monitor")
}

/// One machine reports the same speaker through several providers —
/// PulseAudio, PipeWire and ALSA all describe it — and listing it three times
/// would make Settings unreadable and the persisted id ambiguous.
///
/// PulseAudio names are the ones to keep: they survive a reboot, they are what
/// `pactl` and NTgCalls speak, and on a PipeWire system the pulse layer is
/// present anyway. ALSA is the fallback for a machine with no sound server;
/// its `hw:` names are then the only ones there are. PipeWire's own provider
/// is skipped in both cases because it identifies a device by an object
/// serial that changes on every boot.
fn preferred_backend(devices: Vec<AudioDevice>) -> Vec<AudioDevice> {
    let mut pulse = Vec::new();
    let mut alsa = Vec::new();
    for device in devices {
        match device.factory.as_deref() {
            Some("pulsesrc") | Some("pulsesink") => pulse.push(device),
            Some("alsasrc") | Some("alsasink") => alsa.push(device),
            _ => {}
        }
    }
    let mut chosen = if pulse.is_empty() { alsa } else { pulse };
    keep_first_of_each(&mut chosen, |device| (device.direction, device.id.clone()));
    chosen.sort_by_cached_key(|device| device.name.to_lowercase());
    chosen
}

/// Drops every entry after the first with the same key, wherever it sits.
///
/// Done before the list is sorted by name, not after: the same id reported
/// under two names does not sort next to itself, so removing neighbours left
/// it listed twice — and `element()` and `mpv_output` only ever find the
/// first. The direction is part of the key because a sink and a source may
/// share an id, and each is a device of its own.
fn keep_first_of_each<T>(devices: &mut Vec<T>, key: impl Fn(&T) -> (Direction, String)) {
    let mut seen = std::collections::HashSet::new();
    devices.retain(|device| seen.insert(key(device)));
}

fn mpv_device_name(factory: Option<&str>, id: &str) -> Option<String> {
    match factory {
        Some("pulsesink") => Some(format!("pulse/{id}")),
        Some("alsasink") => Some(format!("alsa/{id}")),
        _ => None,
    }
}

/// The sink-input indexes GStreamer has open in this process right now, or
/// `None` when the sound server could not be asked.
async fn gstreamer_streams() -> Option<Vec<u64>> {
    let json = pactl(&["-f", "json", "list", "sink-inputs"]).await?;
    let client = glib::application_name();
    Some(gstreamer_stream_indexes(
        &json,
        &std::process::id().to_string(),
        client.as_deref(),
    ))
}

/// Asks the sound server to move this process's GStreamer streams that are
/// not in `known` onto `sink`. A stream that moves joins `known`, so a later
/// attempt leaves it alone; one the server refused is tried again next time.
async fn move_new_streams(sink: &str, known: &mut Vec<u64>) {
    let Some(streams) = gstreamer_streams().await else {
        return;
    };
    for index in new_streams(&streams, known) {
        if pactl(&["move-sink-input", &index.to_string(), sink])
            .await
            .is_some()
        {
            known.push(index);
        }
    }
}

/// The entries of `streams` that `known` does not hold.
fn new_streams(streams: &[u64], known: &[u64]) -> Vec<u64> {
    streams
        .iter()
        .copied()
        .filter(|index| !known.contains(index))
        .collect()
}

/// The sink-input indexes GStreamer opened in this process, out of `pactl -f
/// json list sink-inputs`. Everything else on the machine is somebody else's
/// audio and must not be touched. Within the process, `pulsesink` connects as
/// a client named after `client`, the application name, or after the binary
/// when there is none (`gst_pulse_client_name`, observed against the
/// installed plugin); a call's streams come from NTgCalls' own client and
/// carry its name instead.
fn gstreamer_stream_indexes(json: &str, pid: &str, client: Option<&str>) -> Vec<u64> {
    let Ok(streams) = serde_json::from_str::<serde_json::Value>(json) else {
        return Vec::new();
    };
    streams
        .as_array()
        .into_iter()
        .flatten()
        .filter(|stream| {
            let Some(properties) = stream.get("properties") else {
                return false;
            };
            let property = |key| properties.get(key).and_then(serde_json::Value::as_str);
            property("application.process.id") == Some(pid)
                && property("application.name").is_some_and(|name| {
                    Some(name) == client.or(property("application.process.binary"))
                })
        })
        .filter_map(|stream| stream.get("index").and_then(serde_json::Value::as_u64))
        .collect()
}

/// Runs `pactl` off the main loop. `None` covers every failure — no server,
/// no `pactl`, a refused move — because each one means the same thing here:
/// the stream stays where the system put it.
async fn pactl(arguments: &[&str]) -> Option<String> {
    let mut argv: Vec<&OsStr> = vec![OsStr::new("pactl")];
    argv.extend(arguments.iter().map(OsStr::new));
    let process = gio::Subprocess::newv(
        &argv,
        gio::SubprocessFlags::STDOUT_PIPE | gio::SubprocessFlags::STDERR_SILENCE,
    )
    .map_err(|e| tracing::debug!(error = %e, "pactl is not available"))
    .ok()?;
    let (stdout, _) = process
        .communicate_utf8_future(None)
        .await
        .map_err(|e| tracing::debug!(error = %e, "pactl did not answer"))
        .ok()?;
    // `communicate_utf8_future` has already waited for the process, so the
    // outcome is settled by now. Asked as "exited, with status 0": the exit
    // status alone is only defined for a process that exited, and asking it
    // of one a signal ended is a GLib critical.
    if !process.is_successful() {
        return None;
    }
    Some(stdout.map(|out| out.to_string()).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    const SINK_INPUTS: &str = r#"[
        {"index": 53, "properties": {"application.process.id": "3061",
            "application.name": "speech-dispatcher"}},
        {"index": 106, "properties": {"application.process.id": "77",
            "application.name": "lingram", "application.process.binary": "lingram"}},
        {"index": 107, "properties": {"application.name": "no pid at all"}},
        {"index": 108, "properties": {"application.process.id": "77",
            "application.name": "WEBRTC VoiceEngine",
            "application.process.binary": "lingram"}},
        {"index": 109, "properties": {"application.process.id": "77"}}
    ]"#;

    #[test]
    fn only_this_process_gstreamer_streams_are_moved() {
        // Moving another application's stream would reroute the screen
        // reader itself, which is the one sound the user cannot lose; and
        // 108 is a call, which plays where its own window sent it.
        assert_eq!(
            gstreamer_stream_indexes(SINK_INPUTS, "77", Some("lingram")),
            vec![106]
        );
    }

    #[test]
    fn without_an_application_name_gstreamer_goes_by_the_binary() {
        assert_eq!(gstreamer_stream_indexes(SINK_INPUTS, "77", None), vec![106]);
    }

    #[test]
    fn unreadable_stream_listings_move_nothing() {
        assert!(gstreamer_stream_indexes("not json", "77", Some("lingram")).is_empty());
        assert!(gstreamer_stream_indexes("[]", "77", Some("lingram")).is_empty());
    }

    #[test]
    fn only_streams_opened_after_the_listing_are_moved() {
        // 106 was already playing — a voice message — when the video asked
        // for its stream to be moved.
        let before = gstreamer_stream_indexes(SINK_INPUTS, "77", Some("lingram"));
        assert_eq!(new_streams(&[106, 108, 131], &[106]), vec![108, 131]);
        assert!(new_streams(&before, &before).is_empty());
    }

    #[test]
    fn a_device_listed_twice_is_kept_once_per_direction() {
        // Sorted by name the two "hw:1,0" sinks are not neighbours, which is
        // what let the same device through twice.
        let mut devices = vec![
            (Direction::Output, "hw:1,0", "Zebra speakers"),
            (Direction::Output, "hw:2,0", "Headset"),
            (Direction::Output, "hw:1,0", "Analog output"),
            (Direction::Input, "hw:1,0", "Analog input"),
        ];
        keep_first_of_each(&mut devices, |(direction, id, _)| {
            (*direction, (*id).to_owned())
        });
        assert_eq!(
            devices,
            vec![
                (Direction::Output, "hw:1,0", "Zebra speakers"),
                (Direction::Output, "hw:2,0", "Headset"),
                (Direction::Input, "hw:1,0", "Analog input"),
            ]
        );
    }

    #[test]
    fn libmpv_device_names_follow_the_selected_backend() {
        assert_eq!(
            mpv_device_name(Some("pulsesink"), "bluez_output.headset"),
            Some("pulse/bluez_output.headset".to_owned())
        );
        assert_eq!(
            mpv_device_name(Some("alsasink"), "hw:2,0"),
            Some("alsa/hw:2,0".to_owned())
        );
        assert_eq!(mpv_device_name(Some("pipewiresink"), "42"), None);
        assert_eq!(mpv_device_name(None, "default"), None);
    }

    #[test]
    #[ignore = "diagnostic: reads this machine's audio devices"]
    fn every_offered_device_carries_an_id_that_can_be_persisted() {
        // A device without a stable id would be listed in Settings and then
        // fail to come back after a restart. Tolerant of a machine with no
        // sound devices at all, which is what CI is.
        let Some(monitor) = start_monitor() else {
            return;
        };
        let devices =
            preferred_backend(monitor.devices().into_iter().filter_map(describe).collect());
        for device in &devices {
            assert!(!device.id.is_empty(), "{} has no id", device.name);
            assert!(!device.name.is_empty());
            assert!(
                !(device.direction == Direction::Input && is_monitor(&device.id)),
                "{} is a monitor offered as a microphone",
                device.name
            );
        }
        let inputs: Vec<_> = devices
            .iter()
            .filter(|d| d.direction == Direction::Input)
            .map(|d| d.id.clone())
            .collect();
        let mut unique = inputs.clone();
        unique.sort();
        unique.dedup();
        assert_eq!(
            inputs.len(),
            unique.len(),
            "the same device is listed twice"
        );
    }

    #[test]
    fn a_monitor_source_is_not_offered_as_a_microphone() {
        // The rule `describe` applies: a monitor is the sound server playing
        // back what is already going out, so recording it would send the
        // user's own output back to whoever they are talking to.
        assert!(is_monitor("alsa_output.speakers.monitor"));
        assert!(!is_monitor("alsa_input.headset"));
    }
}
