//! Linux one-to-one call media through NTgCalls/tgcalls.
//!
//! TDLib owns Telegram signaling and call state; this module owns the native
//! WebRTC media engine. The shared library is loaded at runtime so Lingram can
//! still start and expose an accessible installation error when it is absent.
//! All native commands run on a dedicated worker thread. Callback threads copy
//! their payload before publishing it and never touch GTK.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::PathBuf;
use std::ptr;
use std::sync::{mpsc, Arc, Mutex, OnceLock};

use tg_core::call::{RemoteMediaChange, RemoteStream, RemoteStreamState};
use tg_core::settings::DevicePreference;
use tg_core::types::{Call, CallProtocol, CallServerType, CallState, UserId};
use tg_i18n::t;

const NTG_DEVICE: i32 = 1 << 3;
/// `ntg_media_source_enum`'s `NTG_SHELL`. NTgCalls runs the string through
/// `boost::process::shell` — `/bin/sh -c` here — and reads raw frames from its
/// standard output.
///
/// This is how a screen is shared, and not for want of trying the obvious
/// route: the pinned build refuses `NTG_DESKTOP` outright on this platform
/// (`ntg_set_stream_sources` answers `-204: Unsupported platform for desktop
/// capture`, a compile-time gate rather than a capture failure — the libwebrtc
/// inside it does carry `ScreenCapturerX` and PipeWire), and
/// `ntg_get_media_devices` enumerates no screens at all. The shell source is
/// not a way around that; it is the engine's primary video path, the one
/// tgcalls builds every one of its own video sources on (`Media::video`,
/// `Media::av`, `src/media.rs`). `probe_presentation_*` pins both answers.
const NTG_SHELL: i32 = 1 << 1;
const NTG_EXTERNAL: i32 = 1 << 5;
/// The format every call device is opened in.
///
/// Telegram's voice path is mono at 48 kHz end to end — that is what Opus
/// carries — so asking a device for stereo buys nothing and costs twice.
/// A mono microphone (a USB headset's `mono-fallback` node is one) has every
/// sample duplicated by PulseAudio on the way in, so the engine can mix it
/// back down on the way out; the same happens in reverse on playback. Both
/// conversions run on a thread with 10 ms to fill.
const CALL_SAMPLE_RATE: u32 = 48_000;
const CALL_CHANNELS: u8 = 1;

/// What a shared screen is encoded at. Telegram's screencast is 720p, and the
/// point of a share here is that someone on the other end can *read* what is on
/// this screen, so the resolution is the part worth spending on; the frame rate
/// is not, since the content is overwhelmingly still text.
const SCREEN_SHARE_WIDTH: i16 = 1280;
const SCREEN_SHARE_HEIGHT: i16 = 720;
const SCREEN_SHARE_FPS: u8 = 30;

const NTG_STREAM_CAPTURE: i32 = 0;
const NTG_STREAM_PLAYBACK: i32 = 1;
const NTG_STREAM_MICROPHONE: i32 = 0;
const NTG_STREAM_CAMERA: i32 = 2;
const NTG_STREAM_SCREEN: i32 = 3;
/// `ntg_stream_status_enum`. The peer's microphone reports `Idling` when it
/// is muted and `Active` when it is not; a camera adds `Paused`.
const NTG_STATUS_ACTIVE: i32 = 0;
const NTG_STATUS_PAUSED: i32 = 1;
const NTG_STATE_CONNECTING: i32 = 0;
const NTG_STATE_CONNECTED: i32 = 1;
const NTG_STATE_TIMEOUT: i32 = 2;
const NTG_STATE_FAILED: i32 = 3;
const NTG_STATE_CLOSED: i32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Microphone,
    Speaker,
    Camera,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaDevice {
    pub name: String,
    /// NTgCalls' backend-specific JSON descriptor. It is opaque to Lingram.
    pub metadata: String,
}

impl MediaDevice {
    /// The platform identifier inside the descriptor — a PulseAudio node
    /// name, an ALSA PCM, a V4L2 path. This is what Settings persists,
    /// because it is the one name the rest of the app can also resolve.
    pub fn id(&self) -> String {
        device_id(&self.metadata).unwrap_or_default()
    }

    pub fn preference(&self) -> DevicePreference {
        DevicePreference {
            name: self.name.clone(),
            id: self.id(),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct DeviceInventory {
    pub microphones: Vec<MediaDevice>,
    pub speakers: Vec<MediaDevice>,
    pub cameras: Vec<MediaDevice>,
}

impl DeviceInventory {
    pub fn list(&self, kind: DeviceKind) -> &[MediaDevice] {
        match kind {
            DeviceKind::Microphone => &self.microphones,
            DeviceKind::Speaker => &self.speakers,
            DeviceKind::Camera => &self.cameras,
        }
    }

    pub fn resolve(&self, kind: DeviceKind, preference: &DevicePreference) -> Option<MediaDevice> {
        self.resolve_with_default(kind, preference, system_default_device_id(kind))
    }

    /// The preference carries the platform's own device id rather than
    /// NTgCalls' descriptor, because the same choice also has to reach
    /// GStreamer (`audio.rs`). Matching on the id is what keeps one setting
    /// meaningful across two media stacks that share nothing else.
    fn resolve_with_default(
        &self,
        kind: DeviceKind,
        preference: &DevicePreference,
        system_default: Option<String>,
    ) -> Option<MediaDevice> {
        let devices = self.list(kind);
        if !preference.id.is_empty() {
            if let Some(device) = devices
                .iter()
                .find(|device| device_id(&device.metadata).as_deref() == Some(&preference.id))
            {
                return Some(device.clone());
            }
        }

        if let Some(default_id) = system_default {
            if let Some(device) = devices
                .iter()
                .find(|device| device_id(&device.metadata).as_deref() == Some(&default_id))
            {
                return Some(device.clone());
            }
        }
        // A native ALSA backend has no Pulse server to query. Its
        // conventional `default` PCM follows the user's ALSA routing even
        // though hardware enumeration does not include that virtual id.
        if matches!(kind, DeviceKind::Microphone | DeviceKind::Speaker)
            && devices
                .iter()
                .any(|device| device_id(&device.metadata).is_some_and(|id| id.starts_with("hw:")))
        {
            return Some(conventional_default(kind));
        }
        // An audio kind never resolves to nothing. Handing the media engine a
        // null playback device is not "use the system default" — it is no
        // rendering at all, which sounds exactly like a working call in which
        // the other person is silent, with no error anywhere to say so.
        match devices.first() {
            Some(device) => Some(device.clone()),
            None if kind != DeviceKind::Camera => Some(conventional_default(kind)),
            None => None,
        }
    }

    /// The device this preference names, or `None` when it is not in the list.
    ///
    /// The opposite of [`resolve`] in its one important respect: it never
    /// substitutes another device. See [`next_device`] for why a call already
    /// running needs that.
    pub fn resolve_present(
        &self,
        kind: DeviceKind,
        preference: &DevicePreference,
    ) -> Option<MediaDevice> {
        if preference.id.is_empty() {
            return None;
        }
        self.list(kind)
            .iter()
            .find(|device| device_id(&device.metadata).as_deref() == Some(&preference.id))
            .cloned()
    }
}

/// Which device a call *already running* should move to, or `None` for "stay
/// on the one you have".
///
/// Two rules separate this from [`DeviceInventory::resolve`], and both were
/// learned from one call: a USB microphone's node left PulseAudio's list for
/// a second in the middle of a conversation, and the call spent the rest of
/// its life on the laptop's built-in microphone array.
///
/// * **A named device that is absent means "wait", not "use another one".**
///   Falling back is right when a call is starting — something has to be
///   opened. Mid-call it is a silent re-route to hardware the user is not
///   speaking into, and nothing announces it. Only a preference that follows
///   the system default resolves freely, because there "the system default"
///   *is* the choice.
/// * **Push only what actually changed.** Handing the engine a device
///   description tears the stream down and builds it again in both
///   directions, so re-pushing the device already in use is a glitch in a
///   live conversation with no upside.
pub fn next_device(
    inventory: &DeviceInventory,
    kind: DeviceKind,
    preference: &DevicePreference,
    current: Option<&MediaDevice>,
) -> Option<MediaDevice> {
    next_device_with_default(
        inventory,
        kind,
        preference,
        current,
        system_default_device_id(kind),
    )
}

/// The microphone and speaker a call in progress should move to, or `None`
/// when neither has anything better to go to.
///
/// The pair is decided together because moving one device is a mid-call
/// operation worth doing only when something really changed: a hardware list
/// that shuffled around the devices already in use is not a reason to touch
/// the call. The microphone is resolved first, so the two run in the order
/// the engine is given them.
pub fn next_devices(
    inventory: &DeviceInventory,
    microphone_preference: &DevicePreference,
    speaker_preference: &DevicePreference,
    applied_microphone: Option<&MediaDevice>,
    applied_speaker: Option<&MediaDevice>,
) -> Option<(Option<MediaDevice>, Option<MediaDevice>)> {
    let microphone = next_device(
        inventory,
        DeviceKind::Microphone,
        microphone_preference,
        applied_microphone,
    );
    let speaker = next_device(
        inventory,
        DeviceKind::Speaker,
        speaker_preference,
        applied_speaker,
    );
    if microphone.is_none() && speaker.is_none() {
        return None;
    }
    Some((microphone, speaker))
}

fn next_device_with_default(
    inventory: &DeviceInventory,
    kind: DeviceKind,
    preference: &DevicePreference,
    current: Option<&MediaDevice>,
    system_default: Option<String>,
) -> Option<MediaDevice> {
    let candidate = if preference.follows_system() {
        inventory.resolve_with_default(kind, preference, system_default)?
    } else {
        inventory.resolve_present(kind, preference)?
    };
    (Some(&candidate) != current).then_some(candidate)
}

/// The descriptor for "whatever the system is using", for when enumeration
/// produced nothing to choose from.
fn conventional_default(kind: DeviceKind) -> MediaDevice {
    MediaDevice {
        name: t!("calls-device-system-default"),
        metadata: serde_json::json!({
            "is_microphone": kind == DeviceKind::Microphone,
            "id": "default",
        })
        .to_string(),
    }
}

/// The sound server's default for an audio kind, from the live device
/// monitor (`audio::system_default_id`) — never a subprocess waited for on
/// the main loop, which is where every resolution here runs.
fn system_default_device_id(kind: DeviceKind) -> Option<String> {
    let direction = match kind {
        DeviceKind::Microphone => crate::audio::Direction::Input,
        DeviceKind::Speaker => crate::audio::Direction::Output,
        DeviceKind::Camera => return None,
    };
    crate::audio::system_default_id(direction)
}

fn device_id(metadata: &str) -> Option<String> {
    match serde_json::from_str::<serde_json::Value>(metadata).ok()? {
        serde_json::Value::Object(values) => values
            .get("id")
            .and_then(|id| id.as_str())
            .map(str::to_owned),
        // NTgCalls 2.2.5 serializes Linux camera metadata from
        // `json{{"id", id}}` as this two-item array. Accept it and normalize
        // before the media engine sees it.
        serde_json::Value::Array(values)
            if values.first().and_then(|value| value.as_str()) == Some("id") =>
        {
            values.get(1).and_then(|id| id.as_str()).map(str::to_owned)
        }
        _ => None,
    }
}

fn normalized_metadata(kind: DeviceKind, metadata: String) -> String {
    if kind != DeviceKind::Camera {
        return metadata;
    }
    device_id(&metadata)
        .map(|id| serde_json::json!({"id": id}).to_string())
        .unwrap_or(metadata)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    Connecting,
    Connected,
    Failed,
    Closed,
}

/// A control this client sends to a call already in progress, named so the
/// surface can say which one failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Mute,
    Devices,
    Signaling,
    StartScreenShare,
    /// Separate from starting, because the sentence has to be different: a
    /// share that would not stop may still be going out, which is the more
    /// urgent of the two.
    StopScreenShare,
}

#[derive(Debug, Clone)]
pub enum NativeEvent {
    Signaling(Vec<u8>),
    Connection(ConnectionState),
    /// A group call's offer, produced by the engine before anything is on the
    /// network. TDLib carries it to the server (`joinVideoChat`) and hands the
    /// answer back through [`GroupEngine::connect`]; the engine cannot join by
    /// itself.
    JoinPayload {
        payload: String,
        audio_source_id: i32,
    },
    /// The other side of a one-to-one call changed one of its streams —
    /// muted, unmuted, turned a camera on or off.
    ///
    /// NTgCalls reports this from the peer's `MediaStateMessage`
    /// (`p2p_call.cpp`), which is the only notice a private call gives that
    /// the other person has gone quiet on purpose. A group call does not need
    /// it: TDLib publishes each participant's mute state instead.
    RemoteMedia(RemoteMediaChange),
    /// What this call's outgoing media is actually doing, read back from the
    /// engine rather than assumed from the request that preceded it.
    ///
    /// The microphone and the camera are the controls whose state the user
    /// cannot perceive: believing a call is muted while it is still
    /// transmitting is the failure this event exists to prevent, so the
    /// buttons and the announcements both wait for it. A field is `None` only
    /// when nothing could establish it — an engine with no `ntg_get_state`,
    /// answering a request that did not name it.
    ///
    /// Every [`Control::Devices`] request ends in exactly one of these, after
    /// its `ControlFailed` if it failed, even when nothing could be read back
    /// (both fields `None`): the one-to-one coordinator counts the camera
    /// descriptions it sent and must be able to tell which answer is to the
    /// last of them.
    MediaApplied {
        /// The control this answers.
        control: Control,
        muted: Option<bool>,
        camera_enabled: Option<bool>,
    },
    /// A control sent during a call failed, and the call is still up.
    ///
    /// Ported from tgcalls, which discards the engine's error for mid-call
    /// operations (`Call::mute` is `let _ = self.ntg.mute(…).await`) and lets
    /// only the connection state end a call. Tearing a live conversation down
    /// because a microphone could not be muted loses far more than it saves —
    /// but the user still has to be told, or the surface is lying.
    ControlFailed {
        control: Control,
        message: String,
    },
    /// The presentation's own offer, produced before anything is on the
    /// network. TDLib carries it to the server
    /// (`startGroupCallScreenSharing`) and the answer comes back through
    /// [`GroupEngine::connect_presentation`] — the same shape the main join
    /// takes, because a screen share is a second connection to the same call.
    PresentationPayload {
        payload: String,
        audio_source_id: i32,
    },
    /// The screen is on the network and the capturer is running. The button
    /// and the announcement wait for this rather than the request, for the
    /// same reason mute does: a share nobody can see is invisible from here.
    PresentationStarted,
    Error(String),
}

/// A copied I420 frame. NTgCalls owns callback buffers only for the duration
/// of the callback, hence the owned `data` here.
#[derive(Debug, Clone)]
pub struct VideoFrame {
    pub width: u16,
    pub height: u16,
    pub rotation: u16,
    pub data: Vec<u8>,
}

#[derive(Default)]
struct LatestFrames {
    local: Option<VideoFrame>,
    remote: Option<VideoFrame>,
}

#[derive(Clone)]
pub struct NativeLibrary {
    api: Arc<Api>,
    protocol: CallProtocol,
    /// Read once at load: the engine cannot change underneath a live process,
    /// and the binding is never unloaded.
    version: Option<String>,
    /// Enumeration is a snapshot, and hardware is not: a headset plugged in
    /// after start-up is invisible to a list read once at load. Telegram
    /// Desktop re-reads its own list whenever a device fails to open or the
    /// system reports a change (`media_audio.cpp`, `forceRefresh`); this is
    /// the same idea with one list behind a lock.
    devices: Arc<Mutex<DeviceInventory>>,
}

impl NativeLibrary {
    /// The process-wide engine binding.
    ///
    /// Every account surface builds a private-call and a video-chat
    /// coordinator, and each asked for its own copy: eight `dlopen`s of
    /// NTgCalls and eight round trips to the sound server before the first
    /// window was on screen. There is one media engine and one set of
    /// hardware on this machine, so there is one binding — and refreshing
    /// the device list now serves every coordinator at once.
    pub fn load() -> Result<Self, String> {
        static SHARED: OnceLock<Result<NativeLibrary, String>> = OnceLock::new();
        SHARED.get_or_init(NativeLibrary::open).clone()
    }

    fn open() -> Result<Self, String> {
        let api = Arc::new(Api::load()?);
        let protocol = api.protocol()?;
        let version = api.version();
        let devices = api.devices()?;
        tracing::info!(
            version = version.as_deref().unwrap_or("unknown"),
            "native call engine loaded"
        );
        // Enumeration is the first thing to check when a call is one-way:
        // an empty speaker list means the media engine has nowhere to render
        // the other person, however healthy the connection looks.
        tracing::info!(
            microphones = devices.microphones.len(),
            speakers = devices.speakers.len(),
            cameras = devices.cameras.len(),
            "native call devices enumerated"
        );
        Ok(Self {
            api,
            protocol,
            version,
            devices: Arc::new(Mutex::new(devices)),
        })
    }

    pub fn protocol(&self) -> &CallProtocol {
        &self.protocol
    }

    /// The loaded engine's version, when it reports one.
    pub fn version(&self) -> Option<&str> {
        self.version.as_deref()
    }

    pub fn devices(&self) -> DeviceInventory {
        self.devices.lock().expect("device inventory lock").clone()
    }

    /// Re-reads the engine's device list. Called when the system's audio
    /// hardware changes, so a device attached after start-up can still be
    /// chosen — and so a call already running can move onto it.
    pub fn refresh_devices(&self) {
        match self.api.devices() {
            Ok(devices) => {
                tracing::info!(
                    microphones = devices.microphones.len(),
                    speakers = devices.speakers.len(),
                    cameras = devices.cameras.len(),
                    "native call devices re-enumerated"
                );
                *self.devices.lock().expect("device inventory lock") = devices;
            }
            Err(e) => tracing::warn!(error = %e, "call devices could not be re-enumerated"),
        }
    }

    pub fn start(
        &self,
        call: &Call,
        microphone: &DevicePreference,
        speaker: &DevicePreference,
        camera: &DevicePreference,
    ) -> Result<Engine, String> {
        let CallState::Ready {
            protocol,
            servers,
            encryption_key,
            allow_p2p,
            ..
        } = &call.state
        else {
            return Err(t!("call-native-not-ready"));
        };

        let inventory = self.devices();
        let config = EngineConfig {
            user_id: call.user_id,
            is_outgoing: call.is_outgoing,
            is_video: call.is_video,
            camera_enabled: call.is_video,
            protocol: protocol.clone(),
            servers: servers.clone(),
            encryption_key: encryption_key.clone(),
            allow_p2p: *allow_p2p,
            microphone: inventory.resolve(DeviceKind::Microphone, microphone),
            speaker: inventory.resolve(DeviceKind::Speaker, speaker),
            camera: inventory.resolve(DeviceKind::Camera, camera),
        };
        Engine::spawn(Arc::clone(&self.api), config)
    }

    /// Starts the media side of a group call (a video chat).
    ///
    /// A group call is not a peer connection: the engine produces an offer
    /// first, TDLib exchanges it for the server's answer, and only then is
    /// there a connection. So this returns as soon as the worker exists, and
    /// the offer arrives as [`NativeEvent::JoinPayload`].
    ///
    /// `chat_id` is only NTgCalls' key for this connection. Chat ids are
    /// negative and the user ids the one-to-one path uses are positive, so the
    /// two kinds of call cannot collide in its map.
    pub fn start_group(
        &self,
        chat_id: i64,
        microphone: &DevicePreference,
        speaker: &DevicePreference,
        muted: bool,
    ) -> Result<GroupEngine, String> {
        let inventory = self.devices();
        GroupEngine::spawn(
            Arc::clone(&self.api),
            GroupEngineConfig {
                chat_id,
                muted,
                microphone: inventory.resolve(DeviceKind::Microphone, microphone),
                speaker: inventory.resolve(DeviceKind::Speaker, speaker),
                sharing: false,
            },
        )
    }
}

#[derive(Clone)]
struct GroupEngineConfig {
    chat_id: i64,
    muted: bool,
    microphone: Option<MediaDevice>,
    speaker: Option<MediaDevice>,
    /// Whether the capture description carries a screen.
    ///
    /// It travels with the devices rather than being pushed once, so a device
    /// change mid-share re-sends the screen along with the microphone instead
    /// of quietly dropping the presentation.
    sharing: bool,
}

enum GroupCommand {
    /// The server's answer, as returned by `joinVideoChat`.
    Connect(String),
    Mute(bool),
    Devices {
        microphone: Option<MediaDevice>,
        speaker: Option<MediaDevice>,
    },
    /// Produce the presentation's own join payload. A screen share is a second
    /// connection to the same call, so it negotiates separately.
    StartPresentation,
    /// The server's answer, as returned by `startGroupCallScreenSharing`.
    ConnectPresentation(String),
    StopPresentation,
    /// Closes a presentation connection that never went on the wire — the
    /// server refused it, or the answer belongs to an attempt that is over.
    /// Quiet, because nothing was shared; but not optional: NTgCalls keeps
    /// the connection `ntg_init_presentation` opened, and refuses the next
    /// share with "Screen sharing already initialized" while it exists
    /// (`GroupCall::initPresentation`).
    AbandonPresentation,
    Stop,
}

/// The media half of one joined group call. Everything it does happens on its
/// own worker thread; nothing here touches GTK.
pub struct GroupEngine {
    commands: mpsc::Sender<GroupCommand>,
    events: mpsc::Receiver<NativeEvent>,
    /// Resolved at spawn, so the surface can leave the control out entirely
    /// rather than offering a button that will only report a failure.
    can_share_screen: bool,
    /// Raised by `Drop`; see [`Stopping`].
    stopping: Stopping,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl GroupEngine {
    fn spawn(api: Arc<Api>, config: GroupEngineConfig) -> Result<Self, String> {
        let (commands_tx, commands_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let can_share_screen = api.init_presentation.is_some()
            && api.stop_presentation.is_some()
            && screen_sharing_support().is_ok();
        let callback = Box::new(CallbackContext {
            events: events_tx.clone(),
            frames: Arc::new(Mutex::new(LatestFrames::default())),
        });
        let stopping = Stopping::default();
        let worker_stopping = stopping.clone();
        let worker = std::thread::Builder::new()
            .name("lingram-group-call".into())
            .spawn(move || {
                let callback = CallbackGuard::new(callback);
                let result = unsafe {
                    run_group_engine(
                        &api,
                        &config,
                        commands_rx,
                        &events_tx,
                        callback.as_ptr(),
                        &worker_stopping,
                    )
                };
                if let Err(error) = result {
                    let _ = events_tx.send(NativeEvent::Error(error));
                }
            })
            .map_err(|error| t!("call-native-group-thread-failed", error = error.to_string()))?;

        Ok(Self {
            commands: commands_tx,
            events: events_rx,
            can_share_screen,
            stopping,
            worker: Some(worker),
        })
    }

    /// Hands the engine the server's answer so it can connect.
    pub fn connect(&self, response_payload: String) {
        let _ = self.commands.send(GroupCommand::Connect(response_payload));
    }

    pub fn set_muted(&self, muted: bool) {
        let _ = self.commands.send(GroupCommand::Mute(muted));
    }

    pub fn set_devices(&self, microphone: Option<MediaDevice>, speaker: Option<MediaDevice>) {
        let _ = self.commands.send(GroupCommand::Devices {
            microphone,
            speaker,
        });
    }

    /// Asks for the presentation's join payload. It arrives as
    /// [`NativeEvent::PresentationPayload`].
    pub fn start_presentation(&self) {
        let _ = self.commands.send(GroupCommand::StartPresentation);
    }

    /// Hands the engine the server's answer so the screen can go on the wire.
    pub fn connect_presentation(&self, response_payload: String) {
        let _ = self
            .commands
            .send(GroupCommand::ConnectPresentation(response_payload));
    }

    pub fn stop_presentation(&self) {
        let _ = self.commands.send(GroupCommand::StopPresentation);
    }

    /// Closes the presentation connection a share that never started left
    /// behind. See [`GroupCommand::AbandonPresentation`].
    pub fn abandon_presentation(&self) {
        let _ = self.commands.send(GroupCommand::AbandonPresentation);
    }

    /// Whether this build can share a screen at all. False only against a
    /// library that does not export the presentation entry points.
    pub fn can_share_screen(&self) -> bool {
        self.can_share_screen
    }

    pub fn try_event(&self) -> Option<NativeEvent> {
        self.events.try_recv().ok()
    }
}

impl Drop for GroupEngine {
    fn drop(&mut self) {
        self.stopping.raise();
        let _ = self.commands.send(GroupCommand::Stop);
        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                tracing::warn!("group call media thread panicked during shutdown");
            }
        }
    }
}

/// Tells an engine's worker that the engine is being dropped.
///
/// `Drop` runs on the GTK main thread and joins the worker — it must, so the
/// native instance and its callbacks are gone before anything they use is
/// (invariant 32). The worker only reads `Stop` after everything queued in
/// front of it, though, and each queued step — a device push, a mute, a
/// presentation — may wait up to `ASYNC_TIMEOUT` on a struggling engine, as
/// may every setup step before the command loop. Raised first, this flag
/// makes the worker skip whatever is left of both and go straight to
/// teardown, so the window waits for the one step already in flight and the
/// stop, not for the whole backlog.
#[derive(Clone, Default)]
struct Stopping(Arc<std::sync::atomic::AtomicBool>);

impl Stopping {
    fn raise(&self) {
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }

    fn raised(&self) -> bool {
        self.0.load(std::sync::atomic::Ordering::Acquire)
    }
}

unsafe fn run_group_engine(
    api: &Api,
    config: &GroupEngineConfig,
    commands: mpsc::Receiver<GroupCommand>,
    events: &mpsc::Sender<NativeEvent>,
    callback: *mut CallbackContext,
    stopping: &Stopping,
) -> Result<(), String> {
    let ptr = (api.init)();
    if ptr == 0 {
        return Err(t!("call-native-init-failed"));
    }
    let _guard = InstanceGuard { api, ptr };
    check_immediate((api.on_connection)(
        ptr,
        connection_callback,
        callback.cast(),
    ))?;

    let key = config.chat_id;
    let payload = create_group_call(api, ptr, key)?;
    let audio_source_id =
        join_payload_source(&payload).ok_or_else(|| t!("call-native-join-without-source"))?;
    // An engine dropped during setup goes no further: `InstanceGuard`
    // destroys the half-built instance, as it does when a setup step fails.
    if stopping.raised() {
        return Ok(());
    }
    // Sources have to be attached after the connection exists — NTgCalls
    // refuses a description for a call it does not have yet — and the
    // playback pass is what makes it accept incoming audio at all.
    set_group_sources(api, ptr, key, config, NTG_STREAM_CAPTURE)?;
    if stopping.raised() {
        return Ok(());
    }
    set_group_sources(api, ptr, key, config, NTG_STREAM_PLAYBACK)?;
    if stopping.raised() {
        return Ok(());
    }
    if config.muted {
        wait_async(|future| (api.mute)(ptr, key, future))?;
    }
    events
        .send(NativeEvent::JoinPayload {
            payload,
            audio_source_id,
        })
        .map_err(|_| "The group call was closed before it could join".to_owned())?;

    // The description the call is currently running on. Devices and the screen
    // are both part of it, so each change re-sends the whole thing rather than
    // dropping whichever half it did not name.
    let mut current = config.clone();
    while let Ok(command) = commands.recv() {
        // Whatever is still queued behind a drop is for a call that is over.
        if stopping.raised() {
            break;
        }
        match command {
            GroupCommand::Connect(response) => {
                let response = c_string(&response)?;
                wait_async(|future| {
                    (api.connect_group)(ptr, key, response.as_ptr().cast_mut(), false, future)
                })?;
            }
            // An administrator's mute is forced onto this microphone here, so
            // a failure that went unreported would say "muted by an
            // administrator" while the microphone kept transmitting.
            GroupCommand::Mute(muted) => apply_mute(api, ptr, key, muted, events),
            GroupCommand::Devices {
                microphone,
                speaker,
            } => {
                current.microphone = microphone;
                current.speaker = speaker;
                // No camera in a video chat, so there is nothing here the
                // read-back could confirm; the return code is all there is.
                let result = set_group_sources(api, ptr, key, &current, NTG_STREAM_CAPTURE)
                    .and_then(|()| set_group_sources(api, ptr, key, &current, NTG_STREAM_PLAYBACK));
                report_control(events, Control::Devices, result);
            }
            GroupCommand::StartPresentation => match presentation_payload(api, ptr, key) {
                Ok((payload, audio_source_id)) => {
                    let _ = events.send(NativeEvent::PresentationPayload {
                        payload,
                        audio_source_id,
                    });
                }
                Err(message) => {
                    // The payload may have failed after the connection was
                    // opened — no payload string, no source in it — and a
                    // connection left behind refuses every later share. One
                    // that is on the wire is not this attempt's to close.
                    if !current.sharing {
                        close_presentation(api, ptr, key);
                    }
                    report_control(events, Control::StartScreenShare, Err(message));
                }
            },
            GroupCommand::ConnectPresentation(response) => {
                let connected = c_string(&response).and_then(|response| {
                    wait_async(|future| {
                        (api.connect_group)(ptr, key, response.as_ptr().cast_mut(), true, future)
                    })
                });
                // The capturer only starts once the screen is in the capture
                // description, so a failure past the connection is a share
                // that is negotiated and blank.
                let described = connected.is_ok();
                let result = connected.and_then(|()| {
                    current.sharing = true;
                    set_group_sources(api, ptr, key, &current, NTG_STREAM_CAPTURE)
                });
                match result {
                    Ok(()) => {
                        let _ = events.send(NativeEvent::PresentationStarted);
                    }
                    Err(message) => {
                        // Taken down here rather than left to the surface: the
                        // surface ends the share on the server, but only the
                        // engine can close the connection, and a negotiated,
                        // blank presentation is what the server would go on
                        // showing. The screen comes back out of the capture
                        // description too, in case the refused one applied in
                        // part.
                        current.sharing = false;
                        close_presentation(api, ptr, key);
                        if described {
                            if let Err(error) =
                                set_group_sources(api, ptr, key, &current, NTG_STREAM_CAPTURE)
                            {
                                tracing::warn!(%error, "screen could not be taken out of the capture");
                            }
                        }
                        report_control(events, Control::StartScreenShare, Err(message));
                    }
                }
            }
            GroupCommand::AbandonPresentation if !current.sharing => {
                close_presentation(api, ptr, key);
            }
            // A share is on the wire: whatever asked for this is stale.
            GroupCommand::AbandonPresentation => {}
            GroupCommand::StopPresentation => {
                // Cleared first and unconditionally: tgcalls' `stop_presentation`
                // does the same, because leaving the flag set on a failed stop
                // blocks every later share until something retries it.
                current.sharing = false;
                let stopped = match api.stop_presentation {
                    Some(stop) => wait_async(|future| stop(ptr, key, future)),
                    None => Err("This media engine cannot stop a screen share".to_owned()),
                };
                // Take the screen back out of the capture description even
                // when the presentation would not stop, so the ffmpeg capturer
                // is not left running against a connection that is going away.
                // Chaining these would skip the removal on exactly the failure
                // that most needs it.
                let removed = set_group_sources(api, ptr, key, &current, NTG_STREAM_CAPTURE);
                report_control(events, Control::StopScreenShare, stopped.and(removed));
            }
            GroupCommand::Stop => break,
        }
    }
    let _ = wait_teardown(|future| (api.stop)(ptr, key, future));
    Ok(())
}

/// Closes the presentation connection, if there is one, saying nothing.
///
/// For a share that never reached the screen: there is nothing to announce,
/// and `ntg_stop_presentation` refuses ("Presentation not initialized") when
/// no connection was opened, which here only means there was nothing to do.
unsafe fn close_presentation(api: &Api, ptr: usize, key: i64) {
    let Some(stop) = api.stop_presentation else {
        return;
    };
    if let Err(error) = wait_async(|future| stop(ptr, key, future)) {
        tracing::debug!(%error, "no screen-sharing connection to close");
    }
}

/// Produces the presentation's join payload and the synchronization source
/// inside it, which `startGroupCallScreenSharing` demands separately.
///
/// The payload is allocated by the library, so it is copied out and freed here,
/// the same as the main join's.
unsafe fn presentation_payload(api: &Api, ptr: usize, key: i64) -> Result<(String, i32), String> {
    let init = api
        .init_presentation
        .ok_or("This media engine cannot share a screen")?;
    let buffer = wait_async_output(
        ASYNC_TIMEOUT,
        ptr::null_mut::<c_char>(),
        |buffer, future| init(ptr, key, buffer, future),
    )?;
    let payload = api
        .take_string(buffer)
        .ok_or("The media engine produced no screen sharing payload")?;
    let audio_source_id = join_payload_source(&payload)
        .ok_or("The screen sharing payload carries no audio source")?;
    Ok((payload, audio_source_id))
}

/// Creates the connection and returns its join payload. The string is
/// allocated by the library, so it is copied out and freed here.
unsafe fn create_group_call(api: &Api, ptr: usize, key: i64) -> Result<String, String> {
    let buffer = wait_async_output(
        ASYNC_TIMEOUT,
        ptr::null_mut::<c_char>(),
        |buffer, future| (api.create_group)(ptr, key, buffer, future),
    )?;
    let payload = api
        .take_string(buffer)
        .ok_or_else(|| t!("call-native-no-join-payload"))?;
    Ok(payload)
}

/// The `ssrc` TDLib wants as `groupCallJoinParameters.audio_source_id`.
/// tgcalls writes it as a signed 32-bit value inside the join payload
/// (`GroupJoinInternalPayload::serialize`), and it is the only place the
/// client can learn it.
///
/// An RTP synchronization source is an unsigned 32-bit number, and TDLib's
/// `int32` carries the same 32 bits, so the unsigned spelling of one is
/// accepted too and reinterpreted, not converted. Anything outside both
/// ranges is no source at all: wrapping it would hand TDLib a different
/// number and fail the join with nothing pointing back here.
fn join_payload_source(payload: &str) -> Option<i32> {
    let value: serde_json::Value = serde_json::from_str(payload).ok()?;
    let ssrc = value["ssrc"].as_i64()?;
    i32::try_from(ssrc)
        .ok()
        .or_else(|| u32::try_from(ssrc).ok().map(|ssrc| ssrc as i32))
}

/// Audio-only media description for a group call.
///
/// The slot rule from [`audio_device_for`] applies unchanged here: capturing,
/// the `microphone` slot is this machine's microphone; playing back, it holds
/// the device that renders *everyone else*, and NTgCalls decides whether to
/// receive audio at all from that slot alone.
unsafe fn set_group_sources(
    api: &Api,
    ptr: usize,
    key: i64,
    config: &GroupEngineConfig,
    mode: c_int,
) -> Result<(), String> {
    let device = audio_device_for(mode, config.microphone.as_ref(), config.speaker.as_ref());
    let input = device
        .map(|device| c_string(&device.metadata))
        .transpose()?;
    let mut audio = input.as_ref().map(device_audio);
    let direction = stream_direction(mode);
    match device {
        Some(device) => tracing::info!(
            direction,
            device = %device.name,
            id = %device.id(),
            "group call audio device"
        ),
        None => tracing::warn!(
            direction,
            "group call audio has no device and will be silent"
        ),
    }
    // The screen rides in the same capture description as the microphone.
    // Sending a screen-only description — as tgcalls' `join_presentation`
    // does — would replace the capture sources this call is already using and
    // take the microphone with it.
    let capture_command = (config.sharing && mode == NTG_STREAM_CAPTURE)
        .then(|| c_string(&screen_capture_command()))
        .transpose()?;
    let mut screen = capture_command.as_ref().map(|command| NtgVideoDescription {
        media_source: NTG_SHELL,
        input: command.as_ptr().cast_mut(),
        width: SCREEN_SHARE_WIDTH,
        height: SCREEN_SHARE_HEIGHT,
        fps: SCREEN_SHARE_FPS,
        keep_open: false,
    });
    let description = NtgMediaDescription {
        microphone: audio
            .as_mut()
            .map_or(ptr::null_mut(), |value| value as *mut _),
        speaker: ptr::null_mut(),
        camera: ptr::null_mut(),
        screen: screen
            .as_mut()
            .map_or(ptr::null_mut(), |value| value as *mut _),
    };
    wait_async(|future| (api.set_sources)(ptr, key, mode, description, future))
}

struct EngineConfig {
    user_id: UserId,
    is_outgoing: bool,
    is_video: bool,
    camera_enabled: bool,
    protocol: CallProtocol,
    servers: Vec<tg_core::types::CallServer>,
    encryption_key: Vec<u8>,
    allow_p2p: bool,
    microphone: Option<MediaDevice>,
    speaker: Option<MediaDevice>,
    camera: Option<MediaDevice>,
}

enum Command {
    Signal(Vec<u8>),
    Mute(bool),
    Devices {
        microphone: Option<MediaDevice>,
        speaker: Option<MediaDevice>,
        camera: Option<MediaDevice>,
        is_video: bool,
        camera_enabled: bool,
    },
    Stop,
}

pub struct Engine {
    commands: mpsc::Sender<Command>,
    events: mpsc::Receiver<NativeEvent>,
    frames: Arc<Mutex<LatestFrames>>,
    /// Raised by `Drop`; see [`Stopping`].
    stopping: Stopping,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Engine {
    fn spawn(api: Arc<Api>, config: EngineConfig) -> Result<Self, String> {
        let (commands_tx, commands_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let frames = Arc::new(Mutex::new(LatestFrames::default()));
        let callback = Box::new(CallbackContext {
            events: events_tx.clone(),
            frames: Arc::clone(&frames),
        });
        let stopping = Stopping::default();
        let worker_stopping = stopping.clone();
        let worker = std::thread::Builder::new()
            .name("lingram-call".into())
            .spawn(move || {
                let callback = CallbackGuard::new(callback);
                let result = unsafe {
                    run_engine(
                        &api,
                        &config,
                        commands_rx,
                        &events_tx,
                        callback.as_ptr(),
                        &worker_stopping,
                    )
                };
                if let Err(error) = result {
                    let _ = events_tx.send(NativeEvent::Error(error));
                }
            })
            .map_err(|error| t!("call-native-thread-failed", error = error.to_string()))?;

        Ok(Self {
            commands: commands_tx,
            events: events_rx,
            frames,
            stopping,
            worker: Some(worker),
        })
    }

    pub fn signal(&self, data: Vec<u8>) {
        let _ = self.commands.send(Command::Signal(data));
    }

    pub fn set_muted(&self, muted: bool) {
        let _ = self.commands.send(Command::Mute(muted));
    }

    pub fn set_devices(
        &self,
        microphone: Option<MediaDevice>,
        speaker: Option<MediaDevice>,
        camera: Option<MediaDevice>,
        is_video: bool,
        camera_enabled: bool,
    ) {
        let _ = self.commands.send(Command::Devices {
            microphone,
            speaker,
            camera,
            is_video,
            camera_enabled,
        });
    }

    pub fn try_event(&self) -> Option<NativeEvent> {
        self.events.try_recv().ok()
    }

    pub fn take_frames(&self) -> (Option<VideoFrame>, Option<VideoFrame>) {
        // Poisoning is adopted here as it is in `frame_callback`, and for the
        // same reason: each slot holds one whole frame, so a panic elsewhere
        // cannot have left one half-written — and panicking the main thread
        // over it would take the call window down with it.
        let mut frames = self
            .frames
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (frames.local.take(), frames.remote.take())
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stopping.raise();
        let _ = self.commands.send(Command::Stop);
        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                tracing::warn!("call media thread panicked during shutdown");
            }
        }
    }
}

struct CallbackContext {
    events: mpsc::Sender<NativeEvent>,
    frames: Arc<Mutex<LatestFrames>>,
}

/// Owns the userdata pointer registered with NTgCalls. It is constructed on
/// the media worker (so a failed thread spawn simply drops the original Box)
/// and outlives `run_*_engine`'s destruction of the native instance.
///
/// **The allocation is deliberately never freed.** The Rust-side ordering is
/// correct and careful — this guard is constructed before the engine loop is
/// entered, so it outlives `InstanceGuard`'s `ntg_destroy`, and `ntg_destroy`
/// is fully synchronous in the pinned build. What that ordering cannot
/// establish is whether `NTgCalls::~NTgCalls()` **joins** every WebRTC and
/// media thread able to enter `frame_callback`, `connection_callback`,
/// `signaling_callback` or `remote_source_callback`. If one of them is in
/// flight when the destructor returns, freeing here is a use-after-free on a
/// media thread — the callbacks dereference this very pointer — and it would
/// land in a foreign thread's stack trace with nothing pointing back here.
///
/// The ntgcalls 2.2.5 source says it does not. `~NTgCalls`,
/// `CallInterface::stop` and `StreamManager::close` each *assign `nullptr`*
/// to their callbacks under a mutex, and none joins the threads that invoke
/// them. `framesCallback` is called straight from the media thread with no
/// lock at all — the C build's `THREAD_SAFE` is an empty scope — so nothing
/// orders an in-flight callback before the destructor returns. Calling
/// `ntg_stop` first, as both engines do, closes the connection before the
/// instance goes, which narrows the window but was not written as a fence.
///
/// The cost of not freeing is one `CallbackContext` per call: two handles,
/// tens of bytes, bounded by how many calls a session makes. That is the
/// cheaper side of the trade by a wide margin, and it is the fix rather than
/// a stopgap.
struct CallbackGuard(*mut CallbackContext);

impl CallbackGuard {
    fn new(context: Box<CallbackContext>) -> Self {
        Self(Box::into_raw(context))
    }

    fn as_ptr(&self) -> *mut CallbackContext {
        self.0
    }
}

unsafe fn run_engine(
    api: &Api,
    config: &EngineConfig,
    commands: mpsc::Receiver<Command>,
    events: &EventSink,
    callback: *mut CallbackContext,
    stopping: &Stopping,
) -> Result<(), String> {
    let ptr = (api.init)();
    if ptr == 0 {
        return Err(t!("call-native-init-failed"));
    }
    let _guard = InstanceGuard { api, ptr };

    check_immediate((api.on_signaling)(ptr, signaling_callback, callback.cast()))?;
    check_immediate((api.on_connection)(
        ptr,
        connection_callback,
        callback.cast(),
    ))?;
    check_immediate((api.on_frames)(ptr, frame_callback, callback.cast()))?;
    check_immediate((api.on_remote_source)(
        ptr,
        remote_source_callback,
        callback.cast(),
    ))?;

    // Between setup steps, an engine that is being dropped goes no further;
    // `InstanceGuard` destroys what was built, as when a step fails.
    wait_async(|future| (api.create_p2p)(ptr, config.user_id, future))?;
    if stopping.raised() {
        return Ok(());
    }
    set_sources(api, ptr, config.user_id, config, NTG_STREAM_CAPTURE)?;
    if stopping.raised() {
        return Ok(());
    }
    set_sources(api, ptr, config.user_id, config, NTG_STREAM_PLAYBACK)?;
    if stopping.raised() {
        return Ok(());
    }
    wait_async(|future| {
        (api.skip_exchange)(
            ptr,
            config.user_id,
            config.encryption_key.as_ptr(),
            config.encryption_key.len() as c_int,
            config.is_outgoing,
            future,
        )
    })?;
    if stopping.raised() {
        return Ok(());
    }
    connect(api, ptr, config)?;

    // Past this point the call is up, and nothing here ends it: a control that
    // fails is reported and the conversation continues. Only the setup above
    // and the connection-state callback can finish a call.
    while let Ok(command) = commands.recv() {
        // Whatever is still queued behind a drop is for a call that is over.
        if stopping.raised() {
            break;
        }
        match command {
            Command::Signal(mut data) => {
                // A late or malformed packet from the other side must not tear
                // the call down. If the connection really is broken the
                // connection callback says so, and that is the path that ends
                // it — the same division tgcalls draws between its signaling
                // pump and its connection state.
                let result = wait_async(|future| {
                    (api.send_signaling)(
                        ptr,
                        config.user_id,
                        data.as_mut_ptr(),
                        data.len() as c_int,
                        future,
                    )
                });
                report_control(events, Control::Signaling, result);
            }
            Command::Mute(muted) => apply_mute(api, ptr, config.user_id, muted, events),
            Command::Devices {
                microphone,
                speaker,
                camera,
                is_video,
                camera_enabled,
            } => {
                let updated = EngineConfig {
                    user_id: config.user_id,
                    is_outgoing: config.is_outgoing,
                    is_video,
                    camera_enabled,
                    protocol: config.protocol.clone(),
                    servers: config.servers.clone(),
                    encryption_key: config.encryption_key.clone(),
                    allow_p2p: config.allow_p2p,
                    microphone,
                    speaker,
                    camera,
                };
                // A device change is the one control that runs unprompted —
                // `follow_audio_devices` re-pushes on every hotplug — so a
                // headset unplugged mid-call would otherwise end the call.
                //
                // It also carries the camera toggle, which is why the result
                // goes through the read-back: a capture description that did
                // not apply would otherwise leave the camera transmitting
                // under a button that says it is off.
                let requested = set_sources(api, ptr, config.user_id, &updated, NTG_STREAM_CAPTURE)
                    .and_then(|()| {
                        set_sources(api, ptr, config.user_id, &updated, NTG_STREAM_PLAYBACK)
                    });
                apply_media_control(
                    api,
                    ptr,
                    config.user_id,
                    Control::Devices,
                    MediaRequest {
                        muted: None,
                        camera_enabled: updated.is_video.then_some(updated.camera_enabled),
                    },
                    requested,
                    events,
                );
            }
            Command::Stop => break,
        }
    }
    let _ = wait_teardown(|future| (api.stop)(ptr, config.user_id, future));
    Ok(())
}

/// The shell command that captures this display as the raw YUV420p the engine
/// reads off standard output.
///
/// Single-quoted for the same reason tgcalls quotes its own paths: the string
/// reaches `/bin/sh -c`, so an unquoted value from the environment would run as
/// a subcommand. `DISPLAY` is the only value interpolated and
/// [`screen_sharing_support`] has already refused anything but an X11 session,
/// but the quoting is not conditional on that.
fn screen_capture_command() -> String {
    let display = std::env::var("DISPLAY").unwrap_or_default();
    let display = format!("'{}'", display.replace('\'', r"'\''"));
    format!(
        "ffmpeg -v error -f x11grab -framerate {SCREEN_SHARE_FPS} -i {display} \
-an -f rawvideo -pix_fmt yuv420p \
-vf scale={SCREEN_SHARE_WIDTH}:{SCREEN_SHARE_HEIGHT},fps={SCREEN_SHARE_FPS} pipe:1"
    )
}

/// Why this machine cannot share a screen, or `None` when it can.
///
/// Checked before the control is built rather than when it is pressed: a button
/// that can only report a failure is a control that lies, and this one would
/// lie about something the user cannot see for themselves.
pub fn screen_sharing_support() -> Result<(), &'static str> {
    // x11grab reads an X server. Under Wayland it would capture only XWayland
    // surfaces — which is to say almost nothing, silently — and this ffmpeg
    // build offers no PipeWire capture device to use instead.
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        return Err("Screen sharing needs an X11 session; this one is Wayland");
    }
    if std::env::var_os("DISPLAY").is_none() {
        return Err("Screen sharing needs an X11 display");
    }
    if !executable_on_path("ffmpeg") {
        return Err("Screen sharing needs ffmpeg on the PATH");
    }
    Ok(())
}

fn executable_on_path(name: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|directory| {
        std::fs::metadata(directory.join(name)).is_ok_and(|metadata| metadata.is_file())
    })
}

/// What this call's outgoing media looks like from inside the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EngineMedia {
    muted: bool,
    camera_enabled: bool,
}

/// What a media control asked for. A field left `None` is one the request did
/// not name, so the read-back says nothing about whether it succeeded.
#[derive(Debug, Clone, Copy, Default)]
struct MediaRequest {
    muted: Option<bool>,
    camera_enabled: Option<bool>,
}

impl MediaRequest {
    /// Whether this request named anything `ntg_get_state` describes. A device
    /// swap names nothing: the engine reports mute and camera, not which
    /// microphone is open.
    fn is_observable(&self) -> bool {
        self.muted.is_some() || self.camera_enabled.is_some()
    }

    /// Whether the engine's state proves this request took effect.
    fn confirmed_by(&self, state: &EngineMedia) -> bool {
        self.is_observable()
            && self.muted.is_none_or(|muted| muted == state.muted)
            && self
                .camera_enabled
                .is_none_or(|enabled| enabled == state.camera_enabled)
    }
}

/// Runs a media control and publishes what the engine ended up doing.
///
/// Two tgcalls rules meet here. Its mid-call controls are non-fatal — mute is
/// `let _ = self.ntg.mute(…).await`, teardown warns and continues — and it
/// exposes the engine's own `media_state()` rather than trusting the request.
/// Both matter for the same reason: a microphone and a camera are the controls
/// whose state cannot be perceived, so a failure that only flipped a label
/// would leave the user transmitting while being told they were not, and
/// ending the call instead would cost a conversation over a recoverable slip.
///
/// **Success and failure are decided by the read-back, not by the return
/// code.** A request that reports success can leave the microphone live, and
/// one that reports failure may have taken effect anyway; announcing both a
/// failure and the state it failed to reach is the contradiction this avoids.
/// Only where the engine cannot be asked — no `ntg_get_state`, or a request
/// naming nothing it describes — does the return code decide, and for the
/// part of a device description the read-back cannot see (the microphone and
/// the speaker) a refused return code is reported as well.
unsafe fn apply_media_control(
    api: &Api,
    ptr: usize,
    key: i64,
    control: Control,
    request: MediaRequest,
    requested: Result<(), String>,
    events: &EventSink,
) {
    let observed = engine_media(api, ptr, key);
    let confirmed = observed
        .as_ref()
        .is_some_and(|state| request.confirmed_by(state));
    let succeeded = requested.is_ok();
    // A device description switches the microphone and the speaker as well,
    // and the read-back describes neither: a camera that came out as asked
    // proves nothing about them. Its refused return code is reported even
    // then, or a headset unplugged mid video call could leave the call
    // silent with nobody told.
    let unobserved_failure = control == Control::Devices && !succeeded;
    if !confirmed || unobserved_failure {
        match requested {
            Err(message) => report_control(events, control, Err(message)),
            // The engine answered "done" and then described something else.
            Ok(()) if observed.is_some() && request.is_observable() => report_control(
                events,
                control,
                Err("the media engine did not apply the change".to_owned()),
            ),
            Ok(()) => {}
        }
    }
    match observed {
        // The engine's own answer, whichever way the request went — but only
        // for what this request was about. Reporting the camera after a mute
        // would let a transient view of a starting camera flip a label nobody
        // touched.
        Some(state) => {
            let _ = events.send(NativeEvent::MediaApplied {
                control,
                muted: request.muted.map(|_| state.muted),
                camera_enabled: request.camera_enabled.map(|_| state.camera_enabled),
            });
        }
        // Nothing to go on beyond the request. On failure, invent no state:
        // the surface then keeps what it had.
        None if succeeded => {
            let _ = events.send(NativeEvent::MediaApplied {
                control,
                muted: request.muted,
                camera_enabled: request.camera_enabled,
            });
        }
        // A device request still ends in an answer, with nothing in it, so
        // the camera descriptions counted against answers stay in step.
        None if control == Control::Devices => {
            let _ = events.send(NativeEvent::MediaApplied {
                control,
                muted: None,
                camera_enabled: None,
            });
        }
        None => {}
    }
}

/// The engine's own view of this call's outgoing media.
///
/// `None` when the library does not export `ntg_get_state` or refuses the
/// query — callers then fall back to the request they made, never past it.
unsafe fn engine_media(api: &Api, ptr: usize, key: i64) -> Option<EngineMedia> {
    let get_state = api.get_state?;
    let state = wait_async_output(ASYNC_TIMEOUT, NtgMediaState::default(), |state, future| {
        get_state(ptr, key, state, future)
    })
    .ok()?;
    Some(EngineMedia {
        muted: state.muted,
        // An audio-only call reports its video stopped, so this reads false
        // there rather than claiming a camera that was never opened.
        camera_enabled: !state.video_stopped,
    })
}

/// Mutes or unmutes this side's microphone and reports what the engine says
/// the microphone is doing afterwards — never what the request returned
/// (invariant 65).
///
/// # Safety
/// `ptr` must be a live engine pointer owned by the calling worker.
unsafe fn apply_mute(api: &Api, ptr: usize, key: i64, muted: bool, events: &EventSink) {
    let function = if muted { api.mute } else { api.unmute };
    let requested = wait_async(|future| function(ptr, key, future));
    apply_media_control(
        api,
        ptr,
        key,
        Control::Mute,
        MediaRequest {
            muted: Some(muted),
            ..MediaRequest::default()
        },
        requested,
        events,
    );
}

/// Publishes a mid-call control failure without ending the call.
fn report_control(events: &EventSink, control: Control, result: Result<(), String>) {
    if let Err(message) = result {
        let _ = events.send(NativeEvent::ControlFailed { control, message });
    }
}

type EventSink = mpsc::Sender<NativeEvent>;

/// The device whose descriptor belongs in the media description's *first
/// audio slot*, for this stream mode.
///
/// The slots in `ntg_media_description_struct` do not name local hardware.
/// They name a stream, and which stream depends on the mode: capturing, the
/// `microphone` slot is this machine's microphone; playing back, it is the
/// **other party's** audio, and the descriptor in it says which local device
/// renders them. NTgCalls decides whether to receive audio at all from that
/// slot alone — `stream_manager.cpp`'s `optimizeSources` runs
/// `pc->enableAudioIncoming(writers.contains(Microphone) || …)` — so putting
/// the speaker in the `speaker` slot, as its name invites, negotiates a call
/// with no incoming audio: the other person hears you, you hear nothing, and
/// nothing reports an error. Its video counterpart was always right, which is
/// why video calls showed the remote picture while sounding one-way.
fn audio_device_for<'a>(
    mode: c_int,
    microphone: Option<&'a MediaDevice>,
    speaker: Option<&'a MediaDevice>,
) -> Option<&'a MediaDevice> {
    if mode == NTG_STREAM_PLAYBACK {
        speaker
    } else {
        microphone
    }
}

/// Which way this stream runs, for the log line that says which device it
/// reached.
fn stream_direction(mode: c_int) -> &'static str {
    if mode == NTG_STREAM_PLAYBACK {
        "playback"
    } else {
        "capture"
    }
}

/// The audio description for a local device. The returned struct borrows
/// `input`'s buffer, so that `CString` has to outlive it.
fn device_audio(input: &CString) -> NtgAudioDescription {
    NtgAudioDescription {
        media_source: NTG_DEVICE,
        input: input.as_ptr().cast_mut(),
        sample_rate: CALL_SAMPLE_RATE,
        channel_count: CALL_CHANNELS,
        keep_open: false,
    }
}

unsafe fn set_sources(
    api: &Api,
    ptr: usize,
    user_id: UserId,
    config: &EngineConfig,
    mode: c_int,
) -> Result<(), String> {
    let audio_device = audio_device_for(mode, config.microphone.as_ref(), config.speaker.as_ref());
    let audio_input = audio_device
        .map(|device| c_string(&device.metadata))
        .transpose()?;
    let camera_input = config
        .camera
        .as_ref()
        .map(|device| c_string(&device.metadata))
        .transpose()?;

    let mut audio = audio_input.as_ref().map(device_audio);
    let mut camera = if config.is_video {
        if mode == NTG_STREAM_CAPTURE {
            config
                .camera_enabled
                .then(|| {
                    camera_input.as_ref().map(|input| NtgVideoDescription {
                        media_source: NTG_DEVICE,
                        input: input.as_ptr().cast_mut(),
                        width: 1280,
                        height: 720,
                        fps: 30,
                        keep_open: false,
                    })
                })
                .flatten()
        } else {
            Some(NtgVideoDescription {
                media_source: NTG_EXTERNAL,
                input: ptr::null_mut(),
                width: 1280,
                height: 720,
                fps: 30,
                keep_open: false,
            })
        }
    } else {
        None
    };
    // Which device each direction actually got. Device names are local
    // hardware, not account data, and this is the only line that can
    // distinguish "the call is silent" from "the call is playing into a
    // device that is not the one you are listening to".
    let direction = stream_direction(mode);
    match audio_device {
        Some(device) => tracing::info!(
            direction,
            device = %device.name,
            id = %device.id(),
            sample_rate = CALL_SAMPLE_RATE,
            channels = CALL_CHANNELS,
            "call audio device"
        ),
        None => tracing::warn!(direction, "call audio has no device and will be silent"),
    }

    let description = NtgMediaDescription {
        microphone: audio
            .as_mut()
            .map_or(ptr::null_mut(), |value| value as *mut _),
        speaker: ptr::null_mut(),
        camera: camera
            .as_mut()
            .map_or(ptr::null_mut(), |value| value as *mut _),
        screen: ptr::null_mut(),
    };
    wait_async(|future| (api.set_sources)(ptr, user_id, mode, description, future))
}

unsafe fn connect(api: &Api, ptr: usize, config: &EngineConfig) -> Result<(), String> {
    struct OwnedServer {
        ipv4: CString,
        ipv6: CString,
        username: CString,
        password: CString,
        peer_tag: Vec<u8>,
        turn: bool,
        stun: bool,
        tcp: bool,
    }
    let owned: Vec<OwnedServer> = config
        .servers
        .iter()
        .map(|server| {
            let (username, password, peer_tag, turn, stun, tcp) = match &server.kind {
                CallServerType::TelegramReflector { peer_tag, is_tcp } => {
                    ("", "", peer_tag.clone(), false, false, *is_tcp)
                }
                CallServerType::Webrtc {
                    username,
                    password,
                    supports_turn,
                    supports_stun,
                } => (
                    username.as_str(),
                    password.as_str(),
                    Vec::new(),
                    *supports_turn,
                    *supports_stun,
                    false,
                ),
                CallServerType::Unsupported => ("", "", Vec::new(), false, false, false),
            };
            Ok(OwnedServer {
                ipv4: c_string(&server.ip_address)?,
                ipv6: c_string(&server.ipv6_address)?,
                username: c_string(username)?,
                password: c_string(password)?,
                peer_tag,
                turn,
                stun,
                tcp,
            })
        })
        .collect::<Result<_, String>>()?;
    let mut servers: Vec<NtgRtcServer> = config
        .servers
        .iter()
        .zip(&owned)
        .map(|(server, owned)| NtgRtcServer {
            id: server.id as u64,
            ipv4: owned.ipv4.as_ptr().cast_mut(),
            ipv6: owned.ipv6.as_ptr().cast_mut(),
            username: owned.username.as_ptr().cast_mut(),
            password: owned.password.as_ptr().cast_mut(),
            port: server.port.clamp(0, u16::MAX as i32) as u16,
            turn: owned.turn,
            stun: owned.stun,
            tcp: owned.tcp,
            peer_tag: owned.peer_tag.as_ptr().cast_mut(),
            peer_tag_size: owned.peer_tag.len() as c_int,
        })
        .collect();
    let versions: Vec<CString> = config
        .protocol
        .library_versions
        .iter()
        .map(|version| c_string(version))
        .collect::<Result<_, _>>()?;
    let mut version_ptrs: Vec<*mut c_char> = versions
        .iter()
        .map(|version| version.as_ptr().cast_mut())
        .collect();
    wait_async(|future| {
        (api.connect_p2p)(
            ptr,
            config.user_id,
            servers.as_mut_ptr(),
            servers.len() as c_int,
            version_ptrs.as_mut_ptr(),
            version_ptrs.len() as c_int,
            config.allow_p2p,
            future,
        )
    })
}

fn c_string(value: &str) -> Result<CString, String> {
    CString::new(value).map_err(|_| t!("call-native-nul-byte"))
}

/// How long a native engine operation may take before it is reported as
/// failed rather than waited on. See [`wait_async`].
const ASYNC_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// How long the final `ntg_stop` of an engine being dropped is waited on.
///
/// That wait runs while `Engine::drop` / `GroupEngine::drop` hold the GTK
/// main thread, after whatever step was already in flight has had its own
/// [`ASYNC_TIMEOUT`]; a full second timeout there doubled the longest freeze
/// a struggling engine could cause on closing a call. A healthy stop answers
/// in milliseconds. Giving up early is safe for the same reason any timeout
/// is (see [`wait_async_output`]), and it does not let the instance go before
/// the stop does: `ntg_destroy` first stops NTgCalls' own async worker, which
/// finishes the operation it is running before it returns (`~NTgCalls`,
/// `DESTROY_ASYNC`, ntgcalls 2.2.5).
const TEARDOWN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

unsafe extern "C" fn async_callback(user_data: *mut c_void) {
    crate::ffi::guard("async_callback", (), || {
        let sender = Box::from_raw(user_data.cast::<mpsc::Sender<()>>());
        let _ = sender.send(());
    });
}

/// Runs one NTgCalls operation and waits for its promise.
///
/// For an operation with nothing to hand back; see [`wait_async_output`].
unsafe fn wait_async(invoke: impl FnOnce(NtgAsync) -> c_int) -> Result<(), String> {
    wait_async_output(ASYNC_TIMEOUT, (), |_, future| invoke(future))
}

/// The engine's final stop, waited on for [`TEARDOWN_TIMEOUT`] only.
unsafe fn wait_teardown(invoke: impl FnOnce(NtgAsync) -> c_int) -> Result<(), String> {
    wait_async_output(TEARDOWN_TIMEOUT, (), |_, future| invoke(future))
}

/// Runs one NTgCalls operation that answers through an out-parameter, waits
/// for its promise, and returns what the engine wrote there (`output` itself
/// when it wrote nothing).
///
/// The wait is **bounded**, and everything the engine can still write to is
/// heap-allocated because of it. This is reached from `Engine::drop` and
/// `GroupEngine::drop`, which run on the GTK main thread: a promise NTgCalls
/// never resolves used to park the worker forever and freeze the window,
/// which is the one outcome this project's "announce failure, never hang"
/// posture does not allow.
///
/// Giving up on a wait is not the same as the operation being over, and that
/// is what shapes the allocation. NTgCalls holds `user_data`, `error_code`
/// and `error_message` for as long as the operation is outstanding — and the
/// out-parameter too: `ntg_create` and `ntg_init_presentation` capture their
/// `char**` and `ntg_get_state` its state pointer in the completion, and write
/// through them only when the promise fires (`bindings/ntgcalls.cpp`,
/// ntgcalls 2.2.5). Were any of them a stack local, a late promise would
/// write through it after this frame had gone — trading a frozen window for
/// corrupted stack, which is worse. They are boxed instead, and a timeout
/// leaks all four deliberately: small allocations, once, on a path that is
/// already reporting the engine as broken.
///
/// The operations' *inputs* need none of this. Every binding copies what it
/// is given — strings into `std::string`, signaling bytes, media
/// descriptions, servers and versions — while it evaluates its arguments,
/// before it returns, so they may be freed as soon as `invoke` has.
unsafe fn wait_async_output<T>(
    timeout: std::time::Duration,
    output: T,
    invoke: impl FnOnce(*mut T, NtgAsync) -> c_int,
) -> Result<T, String> {
    let (tx, rx) = mpsc::channel();
    let user_data = Box::into_raw(Box::new(tx));
    let error_code = Box::into_raw(Box::new(-4 as c_int));
    let error_message = Box::into_raw(Box::new(ptr::null_mut::<c_char>()));
    let output = Box::into_raw(Box::new(output));
    // Reclaims everything but the sender. Only ever called once the engine
    // can no longer write through any of it.
    let reclaim = |code: *mut c_int, message: *mut *mut c_char, output: *mut T| {
        let code = *Box::from_raw(code);
        let message = *Box::from_raw(message);
        let output = *Box::from_raw(output);
        (code, message, output)
    };

    let immediate = invoke(
        output,
        NtgAsync {
            user_data: user_data.cast(),
            error_code,
            error_message,
            promise: async_callback,
        },
    );
    if immediate != 0 {
        // A non-zero return means the operation never started, so nothing
        // will be written and nothing will call the promise.
        drop(Box::from_raw(user_data));
        reclaim(error_code, error_message, output);
        return Err(engine_error(immediate, ""));
    }
    match rx.recv_timeout(timeout) {
        Ok(()) => {}
        Err(mpsc::RecvTimeoutError::Timeout) => {
            // The operation is still outstanding: the sender inside NTgCalls
            // owns `user_data`, and the engine may still write the error
            // out-parameters and `output`. Everything stays allocated.
            return Err(t!("call-native-timeout"));
        }
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            return Err(t!("call-native-ended-unexpectedly"));
        }
    }
    // The promise fired, so the engine is done with all of it.
    let (error_code, error_message, output) = reclaim(error_code, error_message, output);
    let message = if error_message.is_null() {
        String::new()
    } else {
        let message = CStr::from_ptr(error_message).to_string_lossy().into_owned();
        // Unlike NTgCalls' normal output arrays (C++ new[]), its exception
        // bridge creates errorMessage with strdup, so free is the matching
        // allocator here.
        libc::free(error_message.cast());
        message
    };
    if error_code == 0 {
        Ok(output)
    } else {
        Err(engine_error(error_code, &message))
    }
}

fn check_immediate(code: c_int) -> Result<(), String> {
    if code == 0 {
        Ok(())
    } else {
        Err(engine_error(code, ""))
    }
}

/// NTgCalls' refusal as a sentence: its code, and its own message when it
/// gave one. The message is the engine's text and is passed on as it is.
fn engine_error(code: impl std::fmt::Display, message: &str) -> String {
    if message.is_empty() {
        t!("call-native-engine-error", code = code.to_string())
    } else {
        t!(
            "call-native-engine-error-detail",
            code = code.to_string(),
            message = message
        )
    }
}

unsafe extern "C" fn signaling_callback(
    _ptr: usize,
    _user_id: i64,
    data: *mut u8,
    size: c_int,
    user_data: *mut c_void,
) {
    crate::ffi::guard("signaling_callback", (), || {
        if data.is_null() || size <= 0 || user_data.is_null() {
            return;
        }
        let context = &*user_data.cast::<CallbackContext>();
        let data = std::slice::from_raw_parts(data, size as usize).to_vec();
        let _ = context.events.send(NativeEvent::Signaling(data));
    });
}

unsafe extern "C" fn connection_callback(
    _ptr: usize,
    _user_id: i64,
    info: NtgNetworkInfo,
    user_data: *mut c_void,
) {
    crate::ffi::guard("connection_callback", (), || {
        if user_data.is_null() {
            return;
        }
        let state = match info.state {
            NTG_STATE_CONNECTING => ConnectionState::Connecting,
            NTG_STATE_CONNECTED => ConnectionState::Connected,
            NTG_STATE_TIMEOUT | NTG_STATE_FAILED => ConnectionState::Failed,
            NTG_STATE_CLOSED => ConnectionState::Closed,
            _ => return,
        };
        let context = &*user_data.cast::<CallbackContext>();
        let _ = context.events.send(NativeEvent::Connection(state));
    });
}

unsafe extern "C" fn remote_source_callback(
    _ptr: usize,
    _user_id: i64,
    source: NtgRemoteSource,
    user_data: *mut c_void,
) {
    crate::ffi::guard("remote_source_callback", (), || {
        if user_data.is_null() {
            return;
        }
        let stream = match source.device {
            NTG_STREAM_MICROPHONE => RemoteStream::Microphone,
            NTG_STREAM_CAMERA => RemoteStream::Camera,
            NTG_STREAM_SCREEN => RemoteStream::Screen,
            // The speaker slot names a local rendering device, never a stream
            // the peer sends, so nothing about it can be reported as their
            // doing.
            _ => return,
        };
        let state = match source.state {
            NTG_STATUS_ACTIVE => RemoteStreamState::Active,
            NTG_STATUS_PAUSED => RemoteStreamState::Paused,
            _ => RemoteStreamState::Inactive,
        };
        let context = &*user_data.cast::<CallbackContext>();
        let _ = context
            .events
            .send(NativeEvent::RemoteMedia(RemoteMediaChange {
                stream,
                state,
            }));
    });
}

unsafe extern "C" fn frame_callback(
    _ptr: usize,
    _user_id: i64,
    mode: c_int,
    device: c_int,
    frames: *mut NtgFrame,
    size: u64,
    user_data: *mut c_void,
) {
    crate::ffi::guard("frame_callback", (), || {
        if device != NTG_STREAM_CAMERA || frames.is_null() || size == 0 || user_data.is_null() {
            return;
        }
        let context = &*user_data.cast::<CallbackContext>();
        let frames = std::slice::from_raw_parts(frames, size as usize);
        let Some(frame) = frames
            .iter()
            .find(|frame| !frame.data.is_null() && frame.size_data > 0)
        else {
            return;
        };
        let copied = VideoFrame {
            width: frame.frame_data.width,
            height: frame.frame_data.height,
            rotation: frame.frame_data.rotation,
            data: std::slice::from_raw_parts(frame.data, frame.size_data as usize).to_vec(),
        };
        // Poisoning is adopted: the slots hold only the latest frame, which
        // the next frame replaces whole, so there is no invariant a panic
        // elsewhere could have left half-kept.
        let mut latest = context
            .frames
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if mode == NTG_STREAM_CAPTURE {
            latest.local = Some(copied);
        } else {
            latest.remote = Some(copied);
        }
    });
}

struct InstanceGuard<'a> {
    api: &'a Api,
    ptr: usize,
}

impl Drop for InstanceGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            (self.api.destroy)(self.ptr);
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NtgAsync {
    user_data: *mut c_void,
    error_code: *mut c_int,
    error_message: *mut *mut c_char,
    promise: unsafe extern "C" fn(*mut c_void),
}

/// `ntg_media_state_struct` — what the engine believes its own streams are
/// doing. Only `muted` is read here; the video fields are declared because the
/// library writes the whole struct.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct NtgMediaState {
    muted: bool,
    video_paused: bool,
    video_stopped: bool,
    presentation_paused: bool,
}

#[repr(C)]
struct NtgAudioDescription {
    media_source: c_int,
    input: *mut c_char,
    sample_rate: u32,
    channel_count: u8,
    keep_open: bool,
}

#[repr(C)]
struct NtgVideoDescription {
    media_source: c_int,
    input: *mut c_char,
    width: i16,
    height: i16,
    fps: u8,
    keep_open: bool,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NtgMediaDescription {
    microphone: *mut NtgAudioDescription,
    speaker: *mut NtgAudioDescription,
    camera: *mut NtgVideoDescription,
    screen: *mut NtgVideoDescription,
}

#[repr(C)]
struct NtgRtcServer {
    id: u64,
    ipv4: *mut c_char,
    ipv6: *mut c_char,
    username: *mut c_char,
    password: *mut c_char,
    port: u16,
    turn: bool,
    stun: bool,
    tcp: bool,
    peer_tag: *mut u8,
    peer_tag_size: c_int,
}

#[repr(C)]
struct NtgProtocol {
    min_layer: i32,
    max_layer: i32,
    udp_p2p: bool,
    udp_reflector: bool,
    library_versions: *mut *mut c_char,
    library_versions_size: c_int,
}

#[repr(C)]
struct NtgDeviceInfo {
    name: *mut c_char,
    metadata: *mut c_char,
}

#[repr(C)]
struct NtgMediaDevices {
    microphone: *mut NtgDeviceInfo,
    size_microphone: c_int,
    speaker: *mut NtgDeviceInfo,
    size_speaker: c_int,
    camera: *mut NtgDeviceInfo,
    size_camera: c_int,
    screen: *mut NtgDeviceInfo,
    size_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NtgNetworkInfo {
    kind: c_int,
    state: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NtgFrameData {
    absolute_capture_timestamp_ms: i64,
    width: u16,
    height: u16,
    rotation: u16,
}

/// `ntg_remote_source_struct`. `ssrc` is zero in a one-to-one call, where
/// the change describes the single peer.
#[repr(C)]
#[derive(Clone, Copy)]
struct NtgRemoteSource {
    ssrc: u32,
    state: c_int,
    device: c_int,
}

#[repr(C)]
struct NtgFrame {
    ssrc: i64,
    data: *mut u8,
    size_data: c_int,
    frame_data: NtgFrameData,
}

type FnInit = unsafe extern "C" fn() -> usize;
type FnDestroy = unsafe extern "C" fn(usize) -> c_int;
type FnSimple = unsafe extern "C" fn(usize, i64, NtgAsync) -> c_int;
type FnCreateP2p = FnSimple;
type FnSkipExchange = unsafe extern "C" fn(usize, i64, *const u8, c_int, bool, NtgAsync) -> c_int;
type FnConnectP2p = unsafe extern "C" fn(
    usize,
    i64,
    *mut NtgRtcServer,
    c_int,
    *mut *mut c_char,
    c_int,
    bool,
    NtgAsync,
) -> c_int;
type FnSignaling = unsafe extern "C" fn(usize, i64, *mut u8, c_int, NtgAsync) -> c_int;
type FnCreateGroup = unsafe extern "C" fn(usize, i64, *mut *mut c_char, NtgAsync) -> c_int;
type FnConnectGroup = unsafe extern "C" fn(usize, i64, *mut c_char, bool, NtgAsync) -> c_int;
type FnProtocol = unsafe extern "C" fn(*mut NtgProtocol) -> c_int;
type FnSetSources = unsafe extern "C" fn(usize, i64, c_int, NtgMediaDescription, NtgAsync) -> c_int;
type FnDevices = unsafe extern "C" fn(*mut NtgMediaDevices) -> c_int;
type FnGetState = unsafe extern "C" fn(usize, i64, *mut NtgMediaState, NtgAsync) -> c_int;
type FnInitPresentation = unsafe extern "C" fn(usize, i64, *mut *mut c_char, NtgAsync) -> c_int;
type FnVersion = unsafe extern "C" fn(*mut *mut c_char) -> c_int;
type FnOnSignaling = unsafe extern "C" fn(
    usize,
    unsafe extern "C" fn(usize, i64, *mut u8, c_int, *mut c_void),
    *mut c_void,
) -> c_int;
type FnOnConnection = unsafe extern "C" fn(
    usize,
    unsafe extern "C" fn(usize, i64, NtgNetworkInfo, *mut c_void),
    *mut c_void,
) -> c_int;
type FnOnFrames = unsafe extern "C" fn(
    usize,
    unsafe extern "C" fn(usize, i64, c_int, c_int, *mut NtgFrame, u64, *mut c_void),
    *mut c_void,
) -> c_int;
type FnOnRemoteSource = unsafe extern "C" fn(
    usize,
    unsafe extern "C" fn(usize, i64, NtgRemoteSource, *mut c_void),
    *mut c_void,
) -> c_int;
type FnDeleteArray = unsafe extern "C" fn(*mut c_void);

/// The resolved NTgCalls entry points. Function pointers only: the `dlopen`
/// handle is deliberately not kept, because the binding lives as long as the
/// process (see [`NativeLibrary::load`]) and unloading a media engine whose
/// worker threads may still be winding down is the race this project avoids
/// everywhere else.
struct Api {
    /// C++ `operator delete[](void*)` from the same DSO which allocated all
    /// array outputs. NTgCalls 2.2.5 exposes no C deallocator of its own.
    delete_array: FnDeleteArray,
    init: FnInit,
    destroy: FnDestroy,
    create_p2p: FnCreateP2p,
    skip_exchange: FnSkipExchange,
    connect_p2p: FnConnectP2p,
    create_group: FnCreateGroup,
    connect_group: FnConnectGroup,
    send_signaling: FnSignaling,
    get_protocol: FnProtocol,
    set_sources: FnSetSources,
    mute: FnSimple,
    unmute: FnSimple,
    stop: FnSimple,
    get_devices: FnDevices,
    on_signaling: FnOnSignaling,
    on_connection: FnOnConnection,
    on_frames: FnOnFrames,
    on_remote_source: FnOnRemoteSource,
    /// Optional, so a library that predates them still loads and only loses
    /// the feature: a call that works without a version string is worth more
    /// than a refusal to start one.
    get_state: Option<FnGetState>,
    get_version: Option<FnVersion>,
    /// Screen sharing. Optional for the same reason as the two above: a
    /// library without it still runs a call, only without a presentation.
    init_presentation: Option<FnInitPresentation>,
    stop_presentation: Option<FnSimple>,
}

impl Api {
    fn load() -> Result<Self, String> {
        let candidates = library_candidates();
        let mut errors = Vec::new();
        for path in candidates {
            let path_text = path.to_string_lossy();
            let Ok(path_c) = CString::new(path_text.as_bytes()) else {
                continue;
            };
            unsafe {
                libc::dlerror();
                // The upstream Linux binary statically contains GLib for its
                // WebRTC device backend and exports those symbols. Without
                // DEEPBIND its constructors resolve against GTK's process
                // GLib and try to register fundamental GObject types twice,
                // aborting before a call starts. Keep the bundled runtime's
                // internal references in its own symbol scope.
                let handle = libc::dlopen(
                    path_c.as_ptr(),
                    libc::RTLD_NOW | libc::RTLD_LOCAL | libc::RTLD_DEEPBIND,
                );
                if handle.is_null() {
                    errors.push(format!("{}: {}", path.display(), dl_error()));
                    continue;
                }
                let loaded: Result<Self, String> = (|| {
                    Ok(Self {
                        // The pinned Linux build exports the Itanium C++ ABI
                        // symbol. Resolving it from this handle is essential:
                        // libc::free is not an ownership-compatible stand-in
                        // for memory returned by C++ new[].
                        delete_array: symbol(handle, b"_ZdaPv\0")?,
                        init: symbol(handle, b"ntg_init\0")?,
                        destroy: symbol(handle, b"ntg_destroy\0")?,
                        create_p2p: symbol(handle, b"ntg_create_p2p\0")?,
                        skip_exchange: symbol(handle, b"ntg_skip_exchange\0")?,
                        connect_p2p: symbol(handle, b"ntg_connect_p2p\0")?,
                        create_group: symbol(handle, b"ntg_create\0")?,
                        connect_group: symbol(handle, b"ntg_connect\0")?,
                        send_signaling: symbol(handle, b"ntg_send_signaling_data\0")?,
                        get_protocol: symbol(handle, b"ntg_get_protocol\0")?,
                        set_sources: symbol(handle, b"ntg_set_stream_sources\0")?,
                        mute: symbol(handle, b"ntg_mute\0")?,
                        unmute: symbol(handle, b"ntg_unmute\0")?,
                        stop: symbol(handle, b"ntg_stop\0")?,
                        get_devices: symbol(handle, b"ntg_get_media_devices\0")?,
                        on_signaling: symbol(handle, b"ntg_on_signaling_data\0")?,
                        on_connection: symbol(handle, b"ntg_on_connection_change\0")?,
                        on_frames: symbol(handle, b"ntg_on_frames\0")?,
                        on_remote_source: symbol(handle, b"ntg_on_remote_source_change\0")?,
                        get_state: optional_symbol(handle, b"ntg_get_state\0"),
                        get_version: optional_symbol(handle, b"ntg_get_version\0"),
                        init_presentation: optional_symbol(handle, b"ntg_init_presentation\0"),
                        stop_presentation: optional_symbol(handle, b"ntg_stop_presentation\0"),
                    })
                })();
                match loaded {
                    Ok(api) => return Ok(api),
                    Err(error) => {
                        // The handle is deliberately leaked here too, exactly
                        // as the success path leaks it. This library's ELF
                        // constructors have already run by the time a symbol
                        // is looked up, and it statically contains GLib and
                        // WebRTC (see the DEEPBIND comment above): those
                        // constructors register GObject types, may install
                        // `atexit` handlers, and may start threads. Unloading
                        // leaves every one of those pointing into a freed
                        // mapping. A leaked mapping on a path that is about
                        // to report "calling is unavailable" costs nothing.
                        errors.push(format!("{}: {error}", path.display()));
                    }
                }
            }
        }
        Err(library_missing(&errors.join("; ")))
    }

    /// The loaded engine's own version string.
    ///
    /// `None` when the library does not export it. Settings reports this so a
    /// call problem can be told apart from the wrong library being picked up
    /// off the system path — until now the only thing that surface could say
    /// was to run the setup script again.
    fn version(&self) -> Option<String> {
        let get_version = self.get_version?;
        let mut buffer: *mut c_char = ptr::null_mut();
        unsafe {
            if get_version(&mut buffer) != 0 {
                return None;
            }
            self.take_string(buffer)
                .filter(|version| !version.is_empty())
        }
    }

    fn protocol(&self) -> Result<CallProtocol, String> {
        let mut protocol = NtgProtocol {
            min_layer: 0,
            max_layer: 0,
            udp_p2p: false,
            udp_reflector: false,
            library_versions: ptr::null_mut(),
            library_versions_size: 0,
        };
        check_immediate(unsafe { (self.get_protocol)(&mut protocol) })?;
        let versions = unsafe {
            copy_string_array(
                self,
                protocol.library_versions,
                protocol.library_versions_size,
            )
        };
        Ok(CallProtocol {
            udp_p2p: protocol.udp_p2p,
            udp_reflector: protocol.udp_reflector,
            min_layer: protocol.min_layer,
            max_layer: protocol.max_layer,
            library_versions: versions,
        })
    }

    fn devices(&self) -> Result<DeviceInventory, String> {
        let mut devices = NtgMediaDevices {
            microphone: ptr::null_mut(),
            size_microphone: 0,
            speaker: ptr::null_mut(),
            size_speaker: 0,
            camera: ptr::null_mut(),
            size_camera: 0,
            screen: ptr::null_mut(),
            size_screen: 0,
        };
        check_immediate(unsafe { (self.get_devices)(&mut devices) })?;
        unsafe {
            let microphones = copy_devices(
                self,
                devices.microphone,
                devices.size_microphone,
                DeviceKind::Microphone,
            );
            let speakers = copy_devices(
                self,
                devices.speaker,
                devices.size_speaker,
                DeviceKind::Speaker,
            );
            let cameras = copy_devices(
                self,
                devices.camera,
                devices.size_camera,
                DeviceKind::Camera,
            );
            // Screen devices are not exposed by Lingram yet, but NTgCalls
            // allocates their array and nested strings on every enumeration.
            // Copying is unnecessary; releasing them is not.
            drop(copy_devices(
                self,
                devices.screen,
                devices.size_screen,
                DeviceKind::Camera,
            ));
            Ok(DeviceInventory {
                microphones,
                speakers,
                cameras,
            })
        }
    }

    unsafe fn delete_array<T>(&self, value: *mut T) {
        if !value.is_null() {
            (self.delete_array)(value.cast());
        }
    }

    /// Copies a string the library allocated and frees it with the library's
    /// own deleter, which is the only one that may free it. `None` for a null
    /// pointer, which every one of these calls can return.
    ///
    /// # Safety
    /// `value` must be null or a live NUL-terminated string this library
    /// allocated and has not freed; it is freed here, so no caller may use it
    /// afterwards.
    unsafe fn take_string(&self, value: *mut c_char) -> Option<String> {
        if value.is_null() {
            return None;
        }
        let copied = CStr::from_ptr(value).to_string_lossy().into_owned();
        self.delete_array(value);
        Some(copied)
    }
}

/// The engine's library, by the file name the loader looks for.
const LIBRARY_FILE: &str = "libntgcalls.so";
/// The variable that points the loader at a library anywhere else.
const LIBRARY_VARIABLE: &str = "LINGRAM_NTGCALLS_LIB";
/// The script that installs the call media engine, as the user types it to
/// run it: data the sentence is given, here and in Settings > Calls, never
/// words a translation could change.
pub(crate) const SETUP_SCRIPT: &str = "scripts/setup-ntgcalls.sh";

/// Said when no candidate loaded, and the reason calls are unavailable. The
/// library, script and variable are what the user types to put it right, so
/// they reach the sentence as data, never as words a translation could
/// change; `errors` is the loader's own report for each place it looked.
fn library_missing(errors: &str) -> String {
    t!(
        "call-native-library-missing",
        library = LIBRARY_FILE,
        script = SETUP_SCRIPT,
        variable = LIBRARY_VARIABLE,
        errors = errors
    )
}

fn library_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(path) = std::env::var_os(LIBRARY_VARIABLE) {
        paths.push(PathBuf::from(path));
    }
    // The build tree, and *only* in a development build.
    //
    // `env!("CARGO_MANIFEST_DIR")` resolves at compile time, so a release
    // binary embedded the build machine's absolute path — the builder's
    // username included — and then tried it ahead of `/usr/local/lib` and
    // `/usr/lib`. `dlopen` runs a library's ELF constructors before any
    // symbol is checked, so on any machine where that path is writable by
    // somebody else (a shared build host, a checkout under `/tmp`, a
    // group-writable `/srv`) they get arbitrary code inside Lingram at the
    // next call attempt. The release layout is covered by the `$ORIGIN`
    // rpath, and `LINGRAM_NTGCALLS_LIB` covers anything else.
    #[cfg(debug_assertions)]
    paths.push(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../third_party/ntgcalls/lib")
            .join(LIBRARY_FILE),
    );
    paths.push(PathBuf::from(LIBRARY_FILE));
    paths.push(std::path::Path::new("/usr/local/lib").join(LIBRARY_FILE));
    paths.push(std::path::Path::new("/usr/lib").join(LIBRARY_FILE));
    paths
}

/// A symbol the binding can do without. Loading it must not fail the load, so
/// its absence is a missing feature rather than a call that cannot start.
unsafe fn optional_symbol<T: Copy>(handle: *mut c_void, name: &[u8]) -> Option<T> {
    let resolved: Result<T, String> = symbol(handle, name);
    match resolved {
        Ok(value) => Some(value),
        Err(error) => {
            tracing::debug!(
                symbol = %String::from_utf8_lossy(&name[..name.len().saturating_sub(1)]),
                %error,
                "optional NTgCalls symbol is absent"
            );
            None
        }
    }
}

/// What this module says when `dlerror` reports nothing. It can reach an
/// urgent announcement, so it is a sentence rather than a code.
fn no_dl_detail() -> String {
    t!("call-native-no-loader-detail")
}

unsafe fn symbol<T: Copy>(handle: *mut c_void, name: &[u8]) -> Result<T, String> {
    crate::ffi::symbol(handle, name, &no_dl_detail())
}

unsafe fn copy_string_array(api: &Api, values: *mut *mut c_char, size: c_int) -> Vec<String> {
    if values.is_null() {
        return Vec::new();
    }
    let mut copied = Vec::with_capacity(size.max(0) as usize);
    if size > 0 {
        for value in std::slice::from_raw_parts(values, size as usize) {
            if let Some(copied_value) = api.take_string(*value) {
                copied.push(copied_value);
            }
        }
    }
    api.delete_array(values);
    copied
}

unsafe fn copy_devices(
    api: &Api,
    values: *mut NtgDeviceInfo,
    size: c_int,
    kind: DeviceKind,
) -> Vec<MediaDevice> {
    if values.is_null() {
        return Vec::new();
    }
    let mut copied = Vec::with_capacity(size.max(0) as usize);
    if size > 0 {
        for device in std::slice::from_raw_parts(values, size as usize) {
            let name = api
                .take_string(device.name)
                .unwrap_or_else(|| t!("calls-device-unnamed"));
            let metadata = api.take_string(device.metadata).unwrap_or_default();
            copied.push(MediaDevice {
                name,
                metadata: normalized_metadata(kind, metadata),
            });
        }
    }
    api.delete_array(values);
    copied
}

unsafe fn dl_error() -> String {
    crate::ffi::dl_error(&no_dl_detail())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_errors_wrap_the_engines_own_text() {
        assert_eq!(engine_error(-204, ""), "Native call engine error -204");
        assert_eq!(
            engine_error(3, "Unsupported platform"),
            "Native call engine error 3: Unsupported platform"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                engine_error(-204, "Unsupported platform"),
                "Yerel arama motoru hatası -204: Unsupported platform"
            );
        });
    }

    /// The library, script and variable reach the sentence as they are
    /// typed, in every language, and are the ones the loader really uses.
    #[test]
    fn the_missing_library_names_what_the_user_types() {
        let errors = "libntgcalls.so: not found";
        assert_eq!(
            library_missing(errors),
            "Calling needs libntgcalls.so. Run scripts/setup-ntgcalls.sh, or set \
             LINGRAM_NTGCALLS_LIB. libntgcalls.so: not found"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                library_missing(errors),
                "Arama yapmak için libntgcalls.so gerekiyor. scripts/setup-ntgcalls.sh \
                 betiğini çalıştırın ya da LINGRAM_NTGCALLS_LIB değişkenini ayarlayın. \
                 libntgcalls.so: not found"
            );
        });
        let candidates = library_candidates();
        assert!(candidates.contains(&PathBuf::from(LIBRARY_FILE)));
        assert!(candidates.contains(&PathBuf::from("/usr/lib/libntgcalls.so")));
    }

    #[test]
    fn a_join_payload_source_keeps_its_32_bits() {
        // tgcalls' own spelling: the bits of an unsigned source as `int32`.
        assert_eq!(
            join_payload_source(r#"{"ssrc":-1294967296,"ufrag":"a"}"#),
            Some(-1_294_967_296)
        );
        assert_eq!(join_payload_source(r#"{"ssrc":1234}"#), Some(1234));
        // The same source written unsigned is the same 32 bits.
        assert_eq!(
            join_payload_source(r#"{"ssrc":3000000000}"#),
            Some(3_000_000_000_u32 as i32)
        );
        // No 32-bit source at all: refused, never wrapped into another one.
        assert_eq!(join_payload_source(r#"{"ssrc":4294967296}"#), None);
        assert_eq!(join_payload_source(r#"{"ssrc":-2147483649}"#), None);
        assert_eq!(join_payload_source(r#"{"ufrag":"a"}"#), None);
        assert_eq!(join_payload_source("not json"), None);
    }

    fn microphone(id: &str) -> MediaDevice {
        MediaDevice {
            name: id.into(),
            metadata: serde_json::json!({"is_microphone": true, "id": id}).to_string(),
        }
    }

    fn microphones(ids: &[&str]) -> DeviceInventory {
        DeviceInventory {
            microphones: ids.iter().copied().map(microphone).collect(),
            ..Default::default()
        }
    }

    fn named(id: &str) -> DevicePreference {
        DevicePreference {
            name: id.into(),
            id: id.into(),
        }
    }

    /// The pair is decided together: a change to either side is a reason to
    /// re-push both, and a change to neither must leave the call alone.
    #[test]
    fn a_pair_of_devices_moves_only_when_one_of_them_has_somewhere_to_go() {
        let inventory = microphones(&["usb-headset", "built-in"]);
        let current = microphone("usb-headset");
        assert_eq!(
            next_devices(
                &inventory,
                &named("usb-headset"),
                &named("speakers"),
                Some(&current),
                None,
            ),
            None,
            "nothing changed for either side"
        );
        let (microphone_move, speaker_move) = next_devices(
            &inventory,
            &named("built-in"),
            &named("speakers"),
            Some(&current),
            None,
        )
        .expect("the microphone has somewhere to go");
        assert_eq!(microphone_move, Some(microphone("built-in")));
        assert_eq!(speaker_move, None, "the speaker was not in the inventory");
    }

    #[test]
    fn a_running_call_stays_put_when_its_microphone_leaves_the_list() {
        // The bug this exists for: a USB microphone's node disappeared from
        // PulseAudio for a second mid-call, and the fallback moved the call
        // onto the laptop's built-in array for the rest of the conversation.
        let inventory = microphones(&["built-in"]);
        let current = microphone("usb-headset");
        assert_eq!(
            next_device_with_default(
                &inventory,
                DeviceKind::Microphone,
                &named("usb-headset"),
                Some(&current),
                Some("built-in".to_owned()),
            ),
            None
        );
    }

    #[test]
    fn a_running_call_is_not_disturbed_when_nothing_changed() {
        // Re-pushing the device already in use restarts capture and playback,
        // which is audible; an unrelated device appearing must not do that.
        let inventory = microphones(&["usb-headset", "built-in"]);
        let current = microphone("usb-headset");
        assert_eq!(
            next_device_with_default(
                &inventory,
                DeviceKind::Microphone,
                &named("usb-headset"),
                Some(&current),
                None,
            ),
            None
        );
    }

    #[test]
    fn a_running_call_moves_when_the_chosen_device_comes_back() {
        let inventory = microphones(&["built-in", "usb-headset"]);
        let current = microphone("built-in");
        assert_eq!(
            next_device_with_default(
                &inventory,
                DeviceKind::Microphone,
                &named("usb-headset"),
                Some(&current),
                None,
            ),
            Some(microphone("usb-headset"))
        );
    }

    #[test]
    fn a_running_call_that_follows_the_system_follows_it_mid_call() {
        // "System default" is a choice about what the system is doing now, so
        // this one does re-resolve — unlike a named device.
        let inventory = microphones(&["built-in", "usb-headset"]);
        let current = microphone("built-in");
        assert_eq!(
            next_device_with_default(
                &inventory,
                DeviceKind::Microphone,
                &DevicePreference::default(),
                Some(&current),
                Some("usb-headset".to_owned()),
            ),
            Some(microphone("usb-headset"))
        );
    }

    #[test]
    fn a_call_with_no_device_yet_takes_the_one_it_resolves() {
        let inventory = microphones(&["usb-headset"]);
        assert_eq!(
            next_device_with_default(
                &inventory,
                DeviceKind::Microphone,
                &named("usb-headset"),
                None,
                None,
            ),
            Some(microphone("usb-headset"))
        );
    }

    #[test]
    fn empty_preference_falls_back_to_the_first_available_device() {
        let inventory = DeviceInventory {
            microphones: vec![MediaDevice {
                name: "Default".into(),
                metadata: r#"{"is_microphone":true,"id":"first"}"#.into(),
            }],
            ..Default::default()
        };
        assert_eq!(
            inventory
                .resolve(DeviceKind::Microphone, &DevicePreference::default())
                .unwrap()
                .metadata,
            r#"{"is_microphone":true,"id":"first"}"#
        );
    }

    #[test]
    fn missing_persisted_device_falls_back_safely() {
        let inventory = DeviceInventory {
            speakers: vec![MediaDevice {
                name: "Current".into(),
                metadata: "current".into(),
            }],
            ..Default::default()
        };
        let preference = DevicePreference {
            name: "Removed".into(),
            id: "old".into(),
        };
        assert_eq!(
            inventory
                .resolve(DeviceKind::Speaker, &preference)
                .unwrap()
                .metadata,
            "current"
        );
    }

    #[test]
    fn automatic_output_uses_the_reported_pulse_default_not_list_order() {
        let inventory = DeviceInventory {
            speakers: vec![
                MediaDevice {
                    name: "Unused HDMI".into(),
                    metadata: r#"{"is_microphone":false,"id":"hdmi"}"#.into(),
                },
                MediaDevice {
                    name: "USB headset".into(),
                    metadata: r#"{"is_microphone":false,"id":"usb"}"#.into(),
                },
            ],
            ..Default::default()
        };
        let selected = inventory
            .resolve_with_default(
                DeviceKind::Speaker,
                &DevicePreference::default(),
                Some("usb".into()),
            )
            .expect("default output exists");
        assert_eq!(selected.name, "USB headset");
    }

    #[test]
    fn the_application_wide_device_id_selects_the_matching_call_device() {
        // Settings stores the platform id, which is all GStreamer and
        // NTgCalls have in common; a call must still find its own device
        // from it, or picking a speaker would only affect voice messages.
        let inventory = DeviceInventory {
            speakers: vec![
                MediaDevice {
                    name: "Unused HDMI".into(),
                    metadata: r#"{"is_microphone":false,"id":"hdmi"}"#.into(),
                },
                MediaDevice {
                    name: "USB headset".into(),
                    metadata: r#"{"is_microphone":false,"id":"usb"}"#.into(),
                },
            ],
            ..Default::default()
        };
        let selected = inventory
            .resolve_with_default(
                DeviceKind::Speaker,
                &DevicePreference {
                    name: "USB headset".into(),
                    id: "usb".into(),
                },
                Some("hdmi".into()),
            )
            .expect("the chosen device exists");
        assert_eq!(selected.name, "USB headset");
    }

    #[test]
    fn removed_explicit_output_falls_back_to_the_current_system_default() {
        let inventory = DeviceInventory {
            speakers: vec![
                MediaDevice {
                    name: "Unused HDMI".into(),
                    metadata: r#"{"is_microphone":false,"id":"hdmi"}"#.into(),
                },
                MediaDevice {
                    name: "USB headset".into(),
                    metadata: r#"{"is_microphone":false,"id":"usb"}"#.into(),
                },
            ],
            ..Default::default()
        };
        let selected = inventory
            .resolve_with_default(
                DeviceKind::Speaker,
                &DevicePreference {
                    name: "Unplugged headset".into(),
                    id: "gone".into(),
                },
                Some("usb".into()),
            )
            .expect("default output exists");
        assert_eq!(selected.name, "USB headset");
    }

    #[test]
    fn ntgcalls_camera_array_metadata_is_normalized_to_an_object() {
        assert_eq!(
            normalized_metadata(DeviceKind::Camera, r#"["id","camera-1"]"#.into()),
            r#"{"id":"camera-1"}"#
        );
    }

    #[test]
    fn playback_routes_the_speaker_into_the_incoming_audio_slot() {
        // The regression this guards is a call that is audible in one
        // direction only: NTgCalls enables incoming audio solely on the
        // strength of the description's first audio slot, so a speaker left
        // in the slot named after it is silence with no error.
        let config = EngineConfig {
            user_id: 1,
            is_outgoing: true,
            is_video: false,
            camera_enabled: false,
            protocol: CallProtocol {
                udp_p2p: true,
                udp_reflector: true,
                min_layer: 92,
                max_layer: 92,
                library_versions: Vec::new(),
            },
            servers: Vec::new(),
            encryption_key: Vec::new(),
            allow_p2p: true,
            microphone: Some(MediaDevice {
                name: "Headset microphone".into(),
                metadata: r#"{"is_microphone":true,"id":"in"}"#.into(),
            }),
            speaker: Some(MediaDevice {
                name: "Headset".into(),
                metadata: r#"{"is_microphone":false,"id":"out"}"#.into(),
            }),
            camera: None,
        };

        assert_eq!(
            audio_device_for(
                NTG_STREAM_PLAYBACK,
                config.microphone.as_ref(),
                config.speaker.as_ref()
            )
            .map(MediaDevice::id),
            Some("out".to_owned())
        );
        assert_eq!(
            audio_device_for(
                NTG_STREAM_CAPTURE,
                config.microphone.as_ref(),
                config.speaker.as_ref()
            )
            .map(MediaDevice::id),
            Some("in".to_owned())
        );
    }

    #[test]
    fn a_request_is_confirmed_only_by_the_state_it_named() {
        let muted = EngineMedia {
            muted: true,
            camera_enabled: false,
        };
        let asked_mute = MediaRequest {
            muted: Some(true),
            camera_enabled: None,
        };
        assert!(asked_mute.confirmed_by(&muted));
        assert!(!MediaRequest {
            muted: Some(false),
            camera_enabled: None,
        }
        .confirmed_by(&muted));

        // A device swap names nothing `ntg_get_state` describes, so its state
        // can never confirm it and the return code has to decide.
        let swap = MediaRequest::default();
        assert!(!swap.is_observable());
        assert!(!swap.confirmed_by(&muted));

        // Every named field has to agree, not just one.
        let both = MediaRequest {
            muted: Some(true),
            camera_enabled: Some(true),
        };
        assert!(!both.confirmed_by(&muted));
        assert!(both.confirmed_by(&EngineMedia {
            muted: true,
            camera_enabled: true,
        }));
    }

    #[test]
    fn the_screen_capture_command_is_one_well_formed_shell_line() {
        let command = screen_capture_command();
        // A stray newline or an unstripped continuation would reach
        // `/bin/sh -c` as a second command.
        assert!(!command.contains('\n'), "{command}");
        assert!(!command.contains('\\'), "{command}");
        assert!(command.starts_with("ffmpeg "), "{command}");
        assert!(command.ends_with(" pipe:1"), "{command}");
        for piece in [
            "-f x11grab",
            "-f rawvideo",
            "-pix_fmt yuv420p",
            "scale=1280:720",
            "fps=30",
        ] {
            assert!(command.contains(piece), "{piece} missing from {command}");
        }
        // The display is the only interpolated value, and it is quoted.
        assert!(command.contains("-i '"), "{command}");
    }

    #[test]
    fn ntgcalls_ffi_struct_sizes_match_the_pinned_c_header() {
        // The callback structs are passed by value, so a layout drift would
        // shift subsequent arguments and turn an otherwise valid callback
        // into a native out-of-bounds read/write.
        assert_eq!(std::mem::size_of::<NtgAsync>(), 32);
        assert_eq!(std::mem::size_of::<NtgAudioDescription>(), 24);
        assert_eq!(std::mem::size_of::<NtgVideoDescription>(), 24);
        assert_eq!(std::mem::size_of::<NtgMediaDescription>(), 32);
        assert_eq!(std::mem::size_of::<NtgRtcServer>(), 64);
        assert_eq!(std::mem::size_of::<NtgProtocol>(), 32);
        assert_eq!(std::mem::size_of::<NtgMediaDevices>(), 64);
        assert_eq!(std::mem::size_of::<NtgNetworkInfo>(), 8);
        assert_eq!(std::mem::size_of::<NtgFrameData>(), 16);
        assert_eq!(std::mem::size_of::<NtgFrame>(), 40);
        // `ntg_media_state_struct` is written by the library through a pointer
        // this side allocates, so a shorter struct here would let it write past
        // the end of the local.
        assert_eq!(std::mem::size_of::<NtgMediaState>(), 4);
    }

    #[test]
    #[ignore = "diagnostic: initializes the installed native media engine"]
    fn probe_group_payload_uses_the_native_array_deallocator() {
        let _globals = crate::process_globals::lock();
        let api = Api::load().expect("installed NTgCalls library");
        unsafe {
            let ptr = (api.init)();
            assert_ne!(ptr, 0);
            let _instance = InstanceGuard { api: &api, ptr };
            let payload = create_group_call(&api, ptr, -1).expect("group join payload");
            assert!(join_payload_source(&payload).is_some());
            wait_async(|future| (api.stop)(ptr, -1, future)).expect("stop group call");
        }
    }

    /// Exercises the two symbols this binding resolves optionally, against the
    /// library actually installed. Their signatures were read out of the pinned
    /// build's DWARF rather than a header, so the round trip is the check that
    /// the reading was right.
    #[test]
    #[ignore = "diagnostic: initializes the installed native media engine"]
    fn probe_engine_reports_its_version_and_media_state() {
        let _globals = crate::process_globals::lock();
        let api = Api::load().expect("installed NTgCalls library");
        let version = api.version().expect("engine version");
        assert!(!version.is_empty());
        assert!(
            version
                .chars()
                .next()
                .is_some_and(|first| first.is_ascii_digit()),
            "version does not start with a number: {version:?}"
        );
        unsafe {
            let ptr = (api.init)();
            assert_ne!(ptr, 0);
            let _instance = InstanceGuard { api: &api, ptr };
            create_group_call(&api, ptr, -1).expect("group join payload");
            // An audio-only call reports its camera stopped, which is what
            // lets a device change observe the camera without inventing a
            // failure for every call that never had one.
            assert_eq!(
                engine_media(&api, ptr, -1),
                Some(EngineMedia {
                    muted: false,
                    camera_enabled: false
                })
            );
            wait_async(|future| (api.mute)(ptr, -1, future)).expect("mute");
            assert_eq!(
                engine_media(&api, ptr, -1).map(|state| state.muted),
                Some(true)
            );
            wait_async(|future| (api.unmute)(ptr, -1, future)).expect("unmute");
            assert_eq!(
                engine_media(&api, ptr, -1).map(|state| state.muted),
                Some(false)
            );
            wait_async(|future| (api.stop)(ptr, -1, future)).expect("stop group call");
        }
    }

    /// Checks the screen-sharing path as far as it can go without a server:
    /// the presentation produces its own offer with its own synchronization
    /// source, and the desktop capturer starts.
    ///
    /// NTgCalls enumerates no desktop devices on Linux, so an empty `input` is
    /// the only way to name a screen; this is what confirms the capturer
    /// accepts it rather than the description being silently ignored.
    #[test]
    #[ignore = "diagnostic: initializes the installed native media engine"]
    fn probe_presentation_offers_its_own_source_and_starts_a_capturer() {
        let _globals = crate::process_globals::lock();
        let api = Api::load().expect("installed NTgCalls library");
        assert!(api.init_presentation.is_some(), "no ntg_init_presentation");
        assert!(api.stop_presentation.is_some(), "no ntg_stop_presentation");
        let config = GroupEngineConfig {
            chat_id: -1,
            muted: true,
            microphone: None,
            speaker: None,
            sharing: true,
        };
        unsafe {
            let ptr = (api.init)();
            assert_ne!(ptr, 0);
            let _instance = InstanceGuard { api: &api, ptr };
            create_group_call(&api, ptr, -1).expect("group join payload");

            // A presentation is a second connection onto the first, so it
            // cannot be offered before the call's own RTC connection is up.
            // `screen_share_entry` keeps the control hidden until then.
            let refused = presentation_payload(&api, ptr, -1).expect_err("no RTC connection yet");
            assert!(
                refused.contains("requires RTC connection"),
                "unexpected refusal: {refused}"
            );

            // The reason this client captures through a shell command rather
            // than the engine's own desktop source.
            let empty = c_string("").expect("input");
            let mut desktop = NtgVideoDescription {
                media_source: 1 << 4,
                input: empty.as_ptr().cast_mut(),
                width: SCREEN_SHARE_WIDTH,
                height: SCREEN_SHARE_HEIGHT,
                fps: SCREEN_SHARE_FPS,
                keep_open: false,
            };
            let refused = wait_async(|future| {
                (api.set_sources)(
                    ptr,
                    -1,
                    NTG_STREAM_CAPTURE,
                    NtgMediaDescription {
                        microphone: ptr::null_mut(),
                        speaker: ptr::null_mut(),
                        camera: ptr::null_mut(),
                        screen: &mut desktop,
                    },
                    future,
                )
            })
            .expect_err("desktop capture is refused on this platform");
            assert!(
                refused.contains("Unsupported platform"),
                "unexpected refusal: {refused}"
            );

            // What this client actually sends, and the engine accepts.
            set_group_sources(&api, ptr, -1, &config, NTG_STREAM_CAPTURE)
                .expect("shell capture source accepted");
            wait_async(|future| (api.stop)(ptr, -1, future)).expect("stop group call");
        }
    }

    #[test]
    #[ignore = "measurement: cost of binding NTgCalls once versus per coordinator"]
    fn measure_ntgcalls_binding_cost() {
        let _globals = crate::process_globals::lock();
        use std::time::Instant;
        // One account surface builds two coordinators; four accounts is the cap.
        const COORDINATORS: u32 = 8;

        // Warm the page cache so the first open is not the only thing measured.
        let _ = NativeLibrary::open();

        let started = Instant::now();
        for _ in 0..COORDINATORS {
            NativeLibrary::open().expect("per-coordinator binding");
        }
        let per_instance = started.elapsed();

        let started = Instant::now();
        for _ in 0..COORDINATORS {
            NativeLibrary::load().expect("shared binding");
        }
        let shared = started.elapsed();

        eprintln!("ntgcalls {COORDINATORS}x per-coordinator: {per_instance:?}");
        eprintln!("ntgcalls {COORDINATORS}x shared:          {shared:?}");
    }

    #[test]
    #[ignore = "diagnostic: prints this machine's real call devices"]
    fn probe_ntgcalls_devices() {
        let _globals = crate::process_globals::lock();
        let native = match NativeLibrary::load() {
            Ok(native) => native,
            Err(e) => {
                eprintln!("LOAD FAILED: {e}");
                return;
            }
        };
        for (kind, label) in [
            (DeviceKind::Microphone, "MIC"),
            (DeviceKind::Speaker, "SPK"),
            (DeviceKind::Camera, "CAM"),
        ] {
            for device in native.devices().list(kind) {
                eprintln!(
                    "{label} name={:?} metadata={}",
                    device.name, device.metadata
                );
            }
        }
        let dir = std::path::PathBuf::from(std::env::var("HOME").expect("HOME"))
            .join(".local/share/lingram");
        let settings = tg_core::settings::AppSettings::load(&dir);
        eprintln!("PREF-IN  {:?}", settings.audio_input);
        eprintln!("PREF-OUT {:?}", settings.audio_output);
        eprintln!(
            "RESOLVED-MIC {:?}",
            native
                .devices()
                .resolve(DeviceKind::Microphone, &settings.audio_input)
        );
        eprintln!(
            "RESOLVED-SPK {:?}",
            native
                .devices()
                .resolve(DeviceKind::Speaker, &settings.audio_output)
        );
    }
}
