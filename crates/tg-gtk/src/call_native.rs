//! Linux one-to-one call media through NTgCalls/tgcalls.
//!
//! TDLib owns Telegram signaling and call state; this module owns the native
//! WebRTC media engine. The shared library is loaded at runtime so Lingram can
//! still start and expose an accessible installation error when it is absent.
//! All native commands run on a dedicated worker thread. Callback threads copy
//! their payload before publishing it and never touch GTK.
//!
//! The binding is written against the C header NTgCalls 3.0.6 ships
//! (`include/ntgcalls.h`, generated from `schema/ntgcalls.ntl`). Every call
//! in that API blocks until it is done and answers with an `ntg_result`; the
//! layout of every struct crossing the boundary is pinned by
//! `ntgcalls_ffi_layouts_match_the_pinned_c_header`.

use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::PathBuf;
use std::ptr;
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::Duration;

use tg_core::call::{RemoteMediaChange, RemoteStream, RemoteStreamState};
use tg_core::settings::DevicePreference;
use tg_core::types::{Call, CallProtocol, CallServerType, CallState, UserId};
use tg_i18n::t;

/// `ntg_media_source`. A plain sequence since NTgCalls 3, no longer bit
/// flags: a 2.x value such as `NTG_DEVICE = 8` reaches the engine as
/// `NTG_MEDIA_SOURCE_UNKNOWN`, and the source is refused.
const NTG_MEDIA_SOURCE_DEVICE: c_int = 4;
/// `NTG_MEDIA_SOURCE_SHELL`. NTgCalls runs the string through a shell —
/// `/bin/sh -c` here — and reads raw frames from its standard output.
///
/// This is how a screen is shared, and not for want of trying the obvious
/// route: the engine's own desktop source (`NTG_MEDIA_SOURCE_DESKTOP`) is
/// refused on this desktop. `ntg_set_stream_sources` answers `-404:
/// Unsupported platform for desktop capture` and `ntg_get_media_devices`
/// enumerates no screens, because libwebrtc's generic desktop capturer is
/// created only for a Wayland session with PipeWire: it is a check the
/// library makes at run time on the session type, and an X11 session — the
/// only kind `screen_sharing_support` accepts — never passes it. The shell
/// source is not a way around that; it is the engine's primary video path,
/// the one tgcalls builds every one of its own video sources on
/// (`Media::video`, `Media::av`, `src/media.rs`). `probe_presentation_*`
/// pins both answers.
const NTG_MEDIA_SOURCE_SHELL: c_int = 2;
const NTG_MEDIA_SOURCE_EXTERNAL: c_int = 6;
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

/// `ntg_stream_mode`.
const NTG_STREAM_MODE_CAPTURE: c_int = 0;
const NTG_STREAM_MODE_PLAYBACK: c_int = 1;
/// `ntg_stream_device`.
const NTG_STREAM_DEVICE_MICROPHONE: c_int = 0;
const NTG_STREAM_DEVICE_CAMERA: c_int = 2;
const NTG_STREAM_DEVICE_SCREEN: c_int = 3;
/// `ntg_stream_status`. The peer's microphone reports `Idling` when it is
/// muted and `Active` when it is not; a camera adds `Paused`.
const NTG_STREAM_STATUS_ACTIVE: c_int = 0;
const NTG_STREAM_STATUS_PAUSED: c_int = 1;
/// `ntg_connection_state`. NTgCalls 3 swapped `FAILED` and `TIMEOUT` from
/// their 2.x values; both end a call here, so only the numbers moved.
const NTG_CONNECTION_STATE_CONNECTING: c_int = 0;
const NTG_CONNECTION_STATE_CONNECTED: c_int = 1;
const NTG_CONNECTION_STATE_FAILED: c_int = 2;
const NTG_CONNECTION_STATE_TIMEOUT: c_int = 3;
const NTG_CONNECTION_STATE_CLOSED: c_int = 4;
/// `ntg_connection_kind`: the call's own connection, or a screen share's
/// second connection onto the same group call.
const NTG_CONNECTION_KIND_NORMAL: c_int = 0;
const NTG_CONNECTION_KIND_PRESENTATION: c_int = 1;
/// `ntg_video_rotation`: an index of quarter turns, not degrees.
const NTG_VIDEO_ROTATION_90: c_int = 1;
const NTG_VIDEO_ROTATION_180: c_int = 2;
const NTG_VIDEO_ROTATION_270: c_int = 3;
/// `ntg_result`. Every other value is a failure; `ntg_last_error` carries its
/// text, except for a null pointer, which the binding refuses before it sets
/// anything.
const NTG_OK: c_int = 0;
const NTG_ERR_NULL_POINTER: c_int = -2;

/// The NTgCalls major version this binding is written for. The C header is
/// generated, and 3.0 reordered fields and renumbered enums under unchanged
/// symbol names, so another major version is refused rather than called.
const SUPPORTED_MAJOR_VERSION: &str = "3";

/// How long dropping an engine waits for its worker to finish before giving
/// up on it (invariant 156).
///
/// The wait holds the GTK main thread. A healthy engine is done in a fraction
/// of a second — the step in flight, `ntg_stop`, `ntg_instance_destroy` — so
/// this is long enough never to abandon one that is merely slow, and short
/// enough that a hung one costs the window a pause rather than its life.
const WORKER_EXIT_TIMEOUT: Duration = Duration::from_secs(5);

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
        // NTgCalls serializes Linux camera metadata from `json{{"id", id}}`,
        // which 2.2.5 was seen to turn into this two-item array; 3.0.6 builds
        // it with the same unchanged code. Accept it and normalize before the
        // media engine sees it.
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

/// Why a screen share ended, which is what the sentence saying so names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShareEnd {
    /// The user stopped it.
    Requested,
    /// The capture command exited — ffmpeg died, or the display went away —
    /// so the engine had nothing more to send. NTgCalls reports it through
    /// its stream-end callback.
    CaptureEnded,
    /// The presentation's own connection to the call failed or timed out.
    ConnectionLost,
}

/// What an engine does, on the GTK main thread, to tell the user it stopped
/// responding and had to be left running (invariant 156). Called at most
/// once, from the engine's `Drop` or its explicit shutdown.
pub type Unresponsive = Box<dyn FnOnce()>;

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
    /// The screen is out of the capture, confirmed by the engine's own state
    /// (`ntg_media_state.presentation_stopped`) wherever it can report one.
    /// A stop that cannot be confirmed is a `ControlFailed` for
    /// [`Control::StopScreenShare`] instead, never this.
    PresentationStopped {
        cause: ShareEnd,
    },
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

    /// Starts the media side of a one-to-one call. `unresponsive` is how the
    /// engine tells the user if, when it is dropped, its worker does not stop
    /// in time.
    pub fn start(
        &self,
        call: &Call,
        microphone: &DevicePreference,
        speaker: &DevicePreference,
        camera: &DevicePreference,
        unresponsive: Unresponsive,
    ) -> Result<Engine, String> {
        let CallState::Ready {
            protocol,
            servers,
            encryption_key,
            allow_p2p,
            custom_parameters,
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
            custom_parameters: engine_custom_parameters(custom_parameters),
            microphone: inventory.resolve(DeviceKind::Microphone, microphone),
            speaker: inventory.resolve(DeviceKind::Speaker, speaker),
            camera: inventory.resolve(DeviceKind::Camera, camera),
        };
        Engine::spawn(Arc::clone(&self.api), config, unresponsive)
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
        unresponsive: Unresponsive,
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
            unresponsive,
        )
    }
}

/// TDLib's `callStateReady.custom_parameters`, in the form the engine may be
/// given it, or `None` to give it nothing.
///
/// The string is the server's tuning for this call — which reflectors to use,
/// whether to skip the initial ping — and NTgCalls reads it as a JSON object
/// of booleans. Only an object is passed on. NTgCalls parses the text with no
/// fallback, so an empty or malformed string would fail the connection, and
/// it looks keys up later, on its own network threads, where anything that is
/// valid JSON but not an object throws with nothing to catch it. Without the
/// parameters the call still works, on the engine's defaults.
fn engine_custom_parameters(raw: &str) -> Option<CString> {
    if raw.trim().is_empty() {
        return None;
    }
    let is_object = matches!(
        serde_json::from_str::<serde_json::Value>(raw),
        Ok(serde_json::Value::Object(_))
    );
    // Never the text itself: it is server configuration, and a log is no
    // place for request payloads.
    let parameters = is_object.then(|| CString::new(raw).ok()).flatten();
    if parameters.is_none() {
        tracing::warn!(
            length = raw.len(),
            "the call's custom parameters are not a JSON object and were not passed on"
        );
    }
    parameters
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
    /// The share ended without being asked to: the capture command exited,
    /// or the presentation's connection was lost. Sent by the engine's own
    /// callbacks, so it reaches the worker in order with everything the
    /// surface asked for.
    PresentationEnded(ShareEnd),
    /// The presentation's own connection came up, which is when NTgCalls
    /// opens the capture (`CallInterface::set_connection_observer` starts the
    /// stream manager only then). Sent by the connection callback.
    PresentationConnected,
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
    worker: Worker,
}

impl GroupEngine {
    fn spawn(
        api: Arc<Api>,
        config: GroupEngineConfig,
        unresponsive: Unresponsive,
    ) -> Result<Self, String> {
        let (commands_tx, commands_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let can_share_screen = api.init_presentation.is_some()
            && api.stop_presentation.is_some()
            && screen_sharing_support().is_ok();
        let callback = Box::new(CallbackContext {
            events: events_tx.clone(),
            frames: Arc::new(Mutex::new(LatestFrames::default())),
            presentation: Some(commands_tx.clone()),
        });
        let stopping = Stopping::default();
        let worker_stopping = stopping.clone();
        let worker = Worker::spawn("lingram-group-call", unresponsive, move || {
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
            worker,
        })
    }

    /// Hands the engine the server's answer so it can connect.
    pub fn connect(&self, response_payload: String) {
        let _ = self.commands.send(GroupCommand::Connect(response_payload));
    }

    pub fn set_muted(&self, muted: bool) {
        let _ = self.commands.send(GroupCommand::Mute(muted));
    }

    /// The engine has been inside one native command for longer than it
    /// should: whatever was last asked of it has not been carried out.
    pub fn is_stalled(&self) -> bool {
        self.stopping.stalled()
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

    /// Stops the engine, as dropping it does, and says whether it really
    /// stopped: `false` when its worker did not finish in time and was left
    /// running (invariant 156). Whatever the engine was sending — the
    /// microphone, a shared screen — may then still be going out, so a
    /// caller must not say otherwise.
    pub fn shut_down(mut self) -> bool {
        self.stop()
    }

    fn stop(&mut self) -> bool {
        self.stopping.raise();
        let _ = self.commands.send(GroupCommand::Stop);
        self.worker.finish()
    }
}

impl Drop for GroupEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

/// An engine's worker thread, and how long its owner waits for it.
///
/// The owner is on the GTK main thread, and NTgCalls' calls block until they
/// are done with no way to bound them from outside. So the owner waits for
/// the worker's own word that it has finished, for [`WORKER_EXIT_TIMEOUT`],
/// and only then joins it. A worker that has not answered by then is stuck
/// inside a native call: it is detached rather than waited on, keeping its
/// native instance and callback context, which nothing else frees — they are
/// leaked on purpose, because the thread may still be using them. If the
/// stuck call ever returns, the worker sees the stop flag and finishes its
/// own teardown, releasing the devices. The owner is told, once, through
/// [`Unresponsive`] (invariant 156).
struct Worker {
    thread: Option<std::thread::JoinHandle<()>>,
    exited: mpsc::Receiver<()>,
    unresponsive: Option<Unresponsive>,
}

/// Says the worker has finished, from its last frame: a panic unwinding out
/// of the worker drops it too, so a worker that died still answers.
struct ExitSignal(mpsc::Sender<()>);

impl Drop for ExitSignal {
    fn drop(&mut self) {
        let _ = self.0.send(());
    }
}

impl Worker {
    fn spawn(
        name: &str,
        unresponsive: Unresponsive,
        body: impl FnOnce() + Send + 'static,
    ) -> std::io::Result<Self> {
        let (exit_tx, exit_rx) = mpsc::channel();
        let thread = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                let _exit = ExitSignal(exit_tx);
                body();
            })?;
        Ok(Self {
            thread: Some(thread),
            exited: exit_rx,
            unresponsive: Some(unresponsive),
        })
    }

    /// Waits for the worker to finish, as long as [`WORKER_EXIT_TIMEOUT`]
    /// allows. `true` when it did — and also on a second call, when there is
    /// nothing left to wait for.
    fn finish(&mut self) -> bool {
        self.finish_within(WORKER_EXIT_TIMEOUT)
    }

    fn finish_within(&mut self, timeout: Duration) -> bool {
        let Some(thread) = self.thread.take() else {
            return true;
        };
        let name = thread.thread().name().unwrap_or("call media").to_owned();
        match self.exited.recv_timeout(timeout) {
            // Finished, or gone without a word, which only a thread that has
            // ended can do: either way the join below does not wait.
            Ok(()) | Err(mpsc::RecvTimeoutError::Disconnected) => {
                if thread.join().is_err() {
                    tracing::warn!(thread = %name, "call media thread panicked during shutdown");
                }
                true
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                tracing::error!(
                    thread = %name,
                    waited = ?timeout,
                    "call media thread did not stop in time; it is left running, \
                     and its native instance and callback context are leaked"
                );
                drop(thread);
                if let Some(tell) = self.unresponsive.take() {
                    tell();
                }
                false
            }
        }
    }
}

/// Tells an engine's worker that the engine is being dropped.
///
/// `Drop` runs on the GTK main thread and waits for the worker, so the native
/// instance and its callbacks are gone before anything they use is
/// (invariant 32). The worker only reads `Stop` after everything queued in
/// front of it, though, and each queued step — a device push, a mute, a
/// presentation — is a native call that blocks for as long as the engine
/// takes, as is every setup step before the command loop. Raised first, this
/// flag makes the worker skip whatever is left of both and go straight to
/// teardown, so the window waits for the one step already in flight and the
/// stop, not for the whole backlog.
///
/// It also carries when the worker took up the command it is on, so the
/// window can tell an engine stuck inside a native call — which never
/// answers — from one that is merely between commands.
#[derive(Clone, Default)]
struct Stopping {
    raised: Arc<std::sync::atomic::AtomicBool>,
    /// Milliseconds since `epoch()` at which the current command began, or
    /// zero while the worker waits for one.
    busy_since: Arc<std::sync::atomic::AtomicU64>,
}

/// How long one native command may run before the user is told the engine
/// is not answering.
const STALL_AFTER: Duration = Duration::from_secs(10);

fn epoch() -> std::time::Instant {
    static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    *EPOCH.get_or_init(std::time::Instant::now)
}

impl Stopping {
    fn raise(&self) {
        self.raised
            .store(true, std::sync::atomic::Ordering::Release);
    }

    fn raised(&self) -> bool {
        self.raised.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Marks a command as running until the returned guard drops.
    fn busy(&self) -> BusyGuard<'_> {
        let now = epoch().elapsed().as_millis().max(1) as u64;
        self.busy_since
            .store(now, std::sync::atomic::Ordering::Release);
        BusyGuard(self)
    }

    /// Whether the command in hand has run longer than `STALL_AFTER`.
    fn stalled(&self) -> bool {
        let since = self.busy_since.load(std::sync::atomic::Ordering::Acquire);
        since != 0 && epoch().elapsed().as_millis() as u64 >= since + STALL_AFTER.as_millis() as u64
    }
}

struct BusyGuard<'a>(&'a Stopping);

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.0
            .busy_since
            .store(0, std::sync::atomic::Ordering::Release);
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
    let handle = (api.instance_create)();
    if handle.is_null() {
        return Err(t!("call-native-init-failed"));
    }
    let _guard = InstanceGuard { api, handle };
    // Every callback before the call exists: the instance reads the pointers
    // it was given without a lock, from its own threads, as soon as a call
    // can produce events.
    check(
        api,
        (api.on_connection)(handle, connection_callback, callback.cast()),
    )?;
    if let Some(on_stream_end) = api.on_stream_end {
        check(
            api,
            on_stream_end(handle, stream_end_callback, callback.cast()),
        )?;
    }

    let key = config.chat_id;
    let payload = create_group_call(api, handle, key)?;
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
    set_group_sources(api, handle, key, config, NTG_STREAM_MODE_CAPTURE)?;
    if stopping.raised() {
        return Ok(());
    }
    set_group_sources(api, handle, key, config, NTG_STREAM_MODE_PLAYBACK)?;
    if stopping.raised() {
        return Ok(());
    }
    if config.muted {
        // Whether this changed anything is beside the point: a microphone
        // already quiet is what was asked for.
        let mut changed = false;
        check(api, (api.mute)(handle, key, &mut changed))?;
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
    // A share negotiated and waiting for its own connection to come up.
    let mut presentation_connecting = false;
    while let Ok(command) = commands.recv() {
        // Whatever is still queued behind a drop is for a call that is over.
        if stopping.raised() {
            break;
        }
        let _busy = stopping.busy();
        match command {
            GroupCommand::Connect(response) => {
                let response = c_string(&response)?;
                check(
                    api,
                    (api.connect_group)(handle, key, response.as_ptr(), false),
                )?;
            }
            // An administrator's mute is forced onto this microphone here, so
            // a failure that went unreported would say "muted by an
            // administrator" while the microphone kept transmitting.
            GroupCommand::Mute(muted) => apply_mute(api, handle, key, muted, events),
            GroupCommand::Devices {
                microphone,
                speaker,
            } => {
                current.microphone = microphone;
                current.speaker = speaker;
                // No camera in a video chat, so there is nothing here the
                // read-back could confirm; the return code is all there is.
                let result = set_group_sources(api, handle, key, &current, NTG_STREAM_MODE_CAPTURE)
                    .and_then(|()| {
                        set_group_sources(api, handle, key, &current, NTG_STREAM_MODE_PLAYBACK)
                    });
                report_control(events, Control::Devices, result);
            }
            GroupCommand::StartPresentation => match presentation_payload(api, handle, key) {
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
                        close_presentation(api, handle, key);
                    }
                    report_control(events, Control::StartScreenShare, Err(message));
                }
            },
            GroupCommand::ConnectPresentation(response) => {
                let connected = c_string(&response).and_then(|response| {
                    check(
                        api,
                        (api.connect_group)(handle, key, response.as_ptr(), true),
                    )
                });
                // The capturer only starts once the screen is in the capture
                // description, so a failure past the connection is a share
                // that is negotiated and blank.
                let described = connected.is_ok();
                let result = connected.and_then(|()| {
                    current.sharing = true;
                    set_group_sources(api, handle, key, &current, NTG_STREAM_MODE_CAPTURE)
                });
                match result {
                    // Negotiated, but nothing is on the network until the
                    // presentation's connection comes up; `PresentationStarted`
                    // waits for it. One that never does reports a failure or
                    // a timeout, which ends the share as a lost connection.
                    Ok(()) => presentation_connecting = true,
                    Err(message) => {
                        // Taken down here rather than left to the surface: the
                        // surface ends the share on the server, but only the
                        // engine can close the connection, and a negotiated,
                        // blank presentation is what the server would go on
                        // showing. The screen comes back out of the capture
                        // description too, in case the refused one applied in
                        // part.
                        current.sharing = false;
                        close_presentation(api, handle, key);
                        if described {
                            if let Err(error) = set_group_sources(
                                api,
                                handle,
                                key,
                                &current,
                                NTG_STREAM_MODE_CAPTURE,
                            ) {
                                tracing::warn!(%error, "screen could not be taken out of the capture");
                            }
                        }
                        report_control(events, Control::StartScreenShare, Err(message));
                    }
                }
            }
            GroupCommand::PresentationConnected if presentation_connecting && current.sharing => {
                presentation_connecting = false;
                let _ = events.send(NativeEvent::PresentationStarted);
            }
            // A reconnect of a share already said, or a share already over.
            GroupCommand::PresentationConnected => {}
            GroupCommand::AbandonPresentation if !current.sharing => {
                close_presentation(api, handle, key);
            }
            // A share is on the wire: whatever asked for this is stale.
            GroupCommand::AbandonPresentation => {}
            GroupCommand::StopPresentation => {
                // Cleared first and unconditionally: tgcalls' `stop_presentation`
                // does the same, because leaving the flag set on a failed stop
                // blocks every later share until something retries it.
                current.sharing = false;
                presentation_connecting = false;
                stop_sharing(api, handle, key, &current, ShareEnd::Requested, events);
            }
            // The callbacks cannot tell one share from the next, so a notice
            // about a share that is already over is dropped here.
            GroupCommand::PresentationEnded(cause) if !current.sharing => {
                tracing::debug!(?cause, "a screen share that is already over ended");
            }
            GroupCommand::PresentationEnded(cause) => {
                // A capture's end can also be reported late, for the command
                // an earlier share started. Whether *this* capture is gone is
                // what the engine's own state says, where it can say it.
                let still_capturing = cause == ShareEnd::CaptureEnded
                    && engine_media(api, handle, key).is_some_and(|state| state.screen_shared);
                if still_capturing {
                    tracing::debug!("a screen capture ended, but not the one in use");
                } else {
                    current.sharing = false;
                    presentation_connecting = false;
                    stop_sharing(api, handle, key, &current, cause, events);
                }
            }
            GroupCommand::Stop => break,
        }
    }
    if let Err(error) = check(api, (api.stop)(handle, key)) {
        tracing::debug!(%error, "the video chat's media was already stopped");
    }
    Ok(())
}

/// Takes a screen share down and says whether it is really down.
///
/// The two halves run independently: the presentation's connection is
/// closed, and the screen leaves the capture description even when closing
/// refused, so the ffmpeg capturer is not left running against a connection
/// that is going away — chaining them would skip the removal on exactly the
/// failure that most needs it.
///
/// What is said afterwards is the engine's state, not either return code
/// (invariant 66): `presentation_stopped` is true only once no screen capture
/// is feeding the call, which is the one thing the user needs to know. Only
/// where the engine cannot report it do the return codes decide.
unsafe fn stop_sharing(
    api: &Api,
    handle: Handle,
    key: i64,
    current: &GroupEngineConfig,
    cause: ShareEnd,
    events: &EventSink,
) {
    let closed = match api.stop_presentation {
        Some(stop) => check(api, stop(handle, key)),
        None => Err("This media engine cannot stop a screen share".to_owned()),
    };
    let removed = set_group_sources(api, handle, key, current, NTG_STREAM_MODE_CAPTURE);
    let requested = closed.and(removed);
    match engine_media(api, handle, key) {
        Some(state) if !state.screen_shared => {
            if let Err(error) = requested {
                // Out of the capture all the same; a presentation connection
                // left open sends nothing, though it may refuse the next
                // share until the call is left.
                tracing::warn!(%error, "screen sharing stopped, though a step of it was refused");
            }
            let _ = events.send(NativeEvent::PresentationStopped { cause });
        }
        Some(_) => report_control(
            events,
            Control::StopScreenShare,
            Err(requested
                .err()
                .unwrap_or_else(|| "the media engine did not apply the change".to_owned())),
        ),
        None => match requested {
            Ok(()) => {
                let _ = events.send(NativeEvent::PresentationStopped { cause });
            }
            Err(message) => report_control(events, Control::StopScreenShare, Err(message)),
        },
    }
}

/// Closes the presentation connection, if there is one, saying nothing.
///
/// For a share that never reached the screen: there is nothing to announce,
/// and `ntg_stop_presentation` refuses ("Presentation not initialized") when
/// no connection was opened, which here only means there was nothing to do.
unsafe fn close_presentation(api: &Api, handle: Handle, key: i64) {
    let Some(stop) = api.stop_presentation else {
        return;
    };
    if let Err(error) = check(api, stop(handle, key)) {
        tracing::debug!(%error, "no screen-sharing connection to close");
    }
}

/// Produces the presentation's join payload and the synchronization source
/// inside it, which `startGroupCallScreenSharing` demands separately.
///
/// The payload is allocated by the library, so it is copied out and freed here,
/// the same as the main join's.
unsafe fn presentation_payload(
    api: &Api,
    handle: Handle,
    key: i64,
) -> Result<(String, i32), String> {
    let init = api
        .init_presentation
        .ok_or("This media engine cannot share a screen")?;
    let mut buffer: *mut c_char = ptr::null_mut();
    check(api, init(handle, key, &mut buffer))?;
    let payload = api
        .take_string(buffer)
        .ok_or("The media engine produced no screen sharing payload")?;
    let audio_source_id = join_payload_source(&payload)
        .ok_or("The screen sharing payload carries no audio source")?;
    Ok((payload, audio_source_id))
}

/// Creates the connection and returns its join payload. The string is
/// allocated by the library, so it is copied out and freed here.
unsafe fn create_group_call(api: &Api, handle: Handle, key: i64) -> Result<String, String> {
    let mut buffer: *mut c_char = ptr::null_mut();
    check(api, (api.create_group)(handle, key, &mut buffer))?;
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
    handle: Handle,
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
    let capture_command = (config.sharing && mode == NTG_STREAM_MODE_CAPTURE)
        .then(|| c_string(&screen_capture_command()))
        .transpose()?;
    let mut screen = capture_command.as_ref().map(|command| NtgVideoDescription {
        media_source: NTG_MEDIA_SOURCE_SHELL,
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
    check(api, (api.set_sources)(handle, key, mode, description))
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
    /// See [`engine_custom_parameters`].
    custom_parameters: Option<CString>,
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
    worker: Worker,
}

impl Engine {
    fn spawn(
        api: Arc<Api>,
        config: EngineConfig,
        unresponsive: Unresponsive,
    ) -> Result<Self, String> {
        let (commands_tx, commands_rx) = mpsc::channel();
        let (events_tx, events_rx) = mpsc::channel();
        let frames = Arc::new(Mutex::new(LatestFrames::default()));
        let callback = Box::new(CallbackContext {
            events: events_tx.clone(),
            frames: Arc::clone(&frames),
            // A private call shares no screen.
            presentation: None,
        });
        let stopping = Stopping::default();
        let worker_stopping = stopping.clone();
        let worker = Worker::spawn("lingram-call", unresponsive, move || {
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
            worker,
        })
    }

    pub fn signal(&self, data: Vec<u8>) {
        let _ = self.commands.send(Command::Signal(data));
    }

    pub fn set_muted(&self, muted: bool) {
        let _ = self.commands.send(Command::Mute(muted));
    }

    /// See [`GroupEngine::is_stalled`].
    pub fn is_stalled(&self) -> bool {
        self.stopping.stalled()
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
        self.worker.finish();
    }
}

struct CallbackContext {
    events: mpsc::Sender<NativeEvent>,
    frames: Arc<Mutex<LatestFrames>>,
    /// The group engine's own command queue, for the callbacks that end a
    /// screen share: the worker has to take the share down, and it reads
    /// nothing but this queue. `None` for a private call.
    presentation: Option<mpsc::Sender<GroupCommand>>,
}

/// Owns the userdata pointer registered with NTgCalls. It is constructed on
/// the media worker (so a failed thread spawn simply drops the original Box)
/// and outlives `run_*_engine`'s destruction of the native instance.
///
/// **The allocation is deliberately never freed.** The Rust-side ordering is
/// correct and careful — this guard is constructed before the engine loop is
/// entered, so it outlives `InstanceGuard`'s `ntg_instance_destroy`, which is
/// synchronous. What that ordering cannot establish is whether
/// `NTgCalls::~NTgCalls()` **joins** every WebRTC and media thread able to
/// enter `frame_callback`, `connection_callback`, `signaling_callback`,
/// `remote_source_callback` or `stream_end_callback`. If one of them is in
/// flight when the destructor returns, freeing here is a use-after-free on a
/// media thread — the callbacks dereference this very pointer — and it would
/// land in a foreign thread's stack trace with nothing pointing back here.
///
/// The ntgcalls 3.0.6 source does not show that it does. `~NTgCalls` clears
/// its callbacks under a mutex, stops every connection and then its update
/// thread, but the frame callback is entered from media threads, and the C
/// binding's trampolines read the registered function and this pointer
/// without a lock. Calling `ntg_stop` first, as both engines do, closes the
/// connection before the instance goes, which narrows the window but was not
/// written as a fence.
///
/// The cost of not freeing is one `CallbackContext` per call: a few channel
/// handles, tens of bytes, bounded by how many calls a session makes. That is
/// the cheaper side of the trade by a wide margin, and it is the fix rather
/// than a stopgap.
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
    let handle = (api.instance_create)();
    if handle.is_null() {
        return Err(t!("call-native-init-failed"));
    }
    let _guard = InstanceGuard { api, handle };

    // Every callback before the call exists: the instance reads the pointers
    // it was given without a lock, from its own threads, as soon as a call
    // can produce events.
    check(
        api,
        (api.on_signaling)(handle, signaling_callback, callback.cast()),
    )?;
    check(
        api,
        (api.on_connection)(handle, connection_callback, callback.cast()),
    )?;
    check(
        api,
        (api.on_frames)(handle, frame_callback, callback.cast()),
    )?;
    check(
        api,
        (api.on_remote_source)(handle, remote_source_callback, callback.cast()),
    )?;

    // Between setup steps, an engine that is being dropped goes no further;
    // `InstanceGuard` destroys what was built, as when a step fails.
    check(api, (api.create_p2p)(handle, config.user_id))?;
    if stopping.raised() {
        return Ok(());
    }
    set_sources(api, handle, config.user_id, config, NTG_STREAM_MODE_CAPTURE)?;
    if stopping.raised() {
        return Ok(());
    }
    set_sources(
        api,
        handle,
        config.user_id,
        config,
        NTG_STREAM_MODE_PLAYBACK,
    )?;
    if stopping.raised() {
        return Ok(());
    }
    check(
        api,
        (api.skip_exchange)(
            handle,
            config.user_id,
            config.encryption_key.as_ptr(),
            config.encryption_key.len(),
            config.is_outgoing,
        ),
    )?;
    if stopping.raised() {
        return Ok(());
    }
    connect(api, handle, config)?;

    // Past this point the call is up, and nothing here ends it: a control that
    // fails is reported and the conversation continues. Only the setup above
    // and the connection-state callback can finish a call.
    while let Ok(command) = commands.recv() {
        // Whatever is still queued behind a drop is for a call that is over.
        if stopping.raised() {
            break;
        }
        let _busy = stopping.busy();
        match command {
            Command::Signal(data) => {
                // A late or malformed packet from the other side must not tear
                // the call down. If the connection really is broken the
                // connection callback says so, and that is the path that ends
                // it — the same division tgcalls draws between its signaling
                // pump and its connection state.
                let result = check(
                    api,
                    (api.send_signaling)(handle, config.user_id, data.as_ptr(), data.len()),
                );
                report_control(events, Control::Signaling, result);
            }
            Command::Mute(muted) => apply_mute(api, handle, config.user_id, muted, events),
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
                    custom_parameters: config.custom_parameters.clone(),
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
                let requested = set_sources(
                    api,
                    handle,
                    config.user_id,
                    &updated,
                    NTG_STREAM_MODE_CAPTURE,
                )
                .and_then(|()| {
                    set_sources(
                        api,
                        handle,
                        config.user_id,
                        &updated,
                        NTG_STREAM_MODE_PLAYBACK,
                    )
                });
                apply_media_control(
                    api,
                    handle,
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
    if let Err(error) = check(api, (api.stop)(handle, config.user_id)) {
        tracing::debug!(%error, "the call's media was already stopped");
    }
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
    /// Whether a screen capture is feeding the call. It reads the capture
    /// description, not the presentation connection, which is the half that
    /// decides whether a screen can still be going out.
    screen_shared: bool,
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
    handle: Handle,
    key: i64,
    control: Control,
    request: MediaRequest,
    requested: Result<(), String>,
    events: &EventSink,
) {
    let observed = engine_media(api, handle, key);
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
unsafe fn engine_media(api: &Api, handle: Handle, key: i64) -> Option<EngineMedia> {
    let get_state = api.get_state?;
    let mut state = NtgMediaState::default();
    if let Err(error) = check(api, get_state(handle, key, &mut state)) {
        tracing::debug!(%error, "the media engine did not report its state");
        return None;
    }
    Some(EngineMedia {
        muted: state.muted,
        // An audio-only call reports its video stopped, so this reads false
        // there rather than claiming a camera that was never opened.
        camera_enabled: !state.video_stopped,
        screen_shared: !state.presentation_stopped,
    })
}

/// Mutes or unmutes this side's microphone and reports what the engine says
/// the microphone is doing afterwards — never what the request returned
/// (invariant 65).
///
/// The engine answers a microphone already in the asked-for state with
/// `NTG_OK` and "nothing changed", which is success here: the read-back is
/// what says where the microphone stands.
///
/// # Safety
/// `handle` must be a live engine instance owned by the calling worker.
unsafe fn apply_mute(api: &Api, handle: Handle, key: i64, muted: bool, events: &EventSink) {
    let function = if muted { api.mute } else { api.unmute };
    let mut changed = false;
    let requested = check(api, function(handle, key, &mut changed));
    apply_media_control(
        api,
        handle,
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
/// The slots in `ntg_media_description` do not name local hardware.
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
    if mode == NTG_STREAM_MODE_PLAYBACK {
        speaker
    } else {
        microphone
    }
}

/// Which way this stream runs, for the log line that says which device it
/// reached.
fn stream_direction(mode: c_int) -> &'static str {
    if mode == NTG_STREAM_MODE_PLAYBACK {
        "playback"
    } else {
        "capture"
    }
}

/// The audio description for a local device. The returned struct borrows
/// `input`'s buffer, so that `CString` has to outlive it.
fn device_audio(input: &CString) -> NtgAudioDescription {
    NtgAudioDescription {
        media_source: NTG_MEDIA_SOURCE_DEVICE,
        input: input.as_ptr().cast_mut(),
        sample_rate: CALL_SAMPLE_RATE,
        channel_count: CALL_CHANNELS,
        keep_open: false,
    }
}

unsafe fn set_sources(
    api: &Api,
    handle: Handle,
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
        if mode == NTG_STREAM_MODE_CAPTURE {
            config
                .camera_enabled
                .then(|| {
                    camera_input.as_ref().map(|input| NtgVideoDescription {
                        media_source: NTG_MEDIA_SOURCE_DEVICE,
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
                media_source: NTG_MEDIA_SOURCE_EXTERNAL,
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
    check(api, (api.set_sources)(handle, user_id, mode, description))
}

unsafe fn connect(api: &Api, handle: Handle, config: &EngineConfig) -> Result<(), String> {
    /// What one server's description points into. A field the server does
    /// not have stays `None` and reaches the engine as null, which is also
    /// how the engine tells the two kinds of server apart: a peer tag at all,
    /// even an empty one, makes a server a Telegram reflector.
    struct OwnedServer {
        ipv4: CString,
        ipv6: CString,
        username: Option<CString>,
        password: Option<CString>,
        peer_tag: Option<Vec<u8>>,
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
                    (None, None, Some(peer_tag.clone()), false, false, *is_tcp)
                }
                CallServerType::Webrtc {
                    username,
                    password,
                    supports_turn,
                    supports_stun,
                } => (
                    Some(c_string(username)?),
                    Some(c_string(password)?),
                    None,
                    *supports_turn,
                    *supports_stun,
                    false,
                ),
                CallServerType::Unsupported => (None, None, None, false, false, false),
            };
            Ok(OwnedServer {
                ipv4: c_string(&server.ip_address)?,
                ipv6: c_string(&server.ipv6_address)?,
                username,
                password,
                peer_tag,
                turn,
                stun,
                tcp,
            })
        })
        .collect::<Result<_, String>>()?;
    let optional_text = |value: &Option<CString>| {
        value
            .as_ref()
            .map_or(ptr::null_mut(), |value| value.as_ptr().cast_mut())
    };
    let servers: Vec<NtgRtcServer> = config
        .servers
        .iter()
        .zip(&owned)
        .map(|(server, owned)| NtgRtcServer {
            id: server.id as u64,
            ipv4: owned.ipv4.as_ptr().cast_mut(),
            ipv6: owned.ipv6.as_ptr().cast_mut(),
            port: server.port.clamp(0, u16::MAX as i32) as u16,
            username: optional_text(&owned.username),
            password: optional_text(&owned.password),
            turn: owned.turn,
            stun: owned.stun,
            tcp: owned.tcp,
            peer_tag: owned
                .peer_tag
                .as_ref()
                .map_or(ptr::null_mut(), |tag| tag.as_ptr().cast_mut()),
            peer_tag_len: owned.peer_tag.as_ref().map_or(0, Vec::len),
        })
        .collect();
    let versions: Vec<CString> = config
        .protocol
        .library_versions
        .iter()
        .map(|version| c_string(version))
        .collect::<Result<_, _>>()?;
    let version_ptrs: Vec<*const c_char> =
        versions.iter().map(|version| version.as_ptr()).collect();
    check(
        api,
        (api.connect_p2p)(
            handle,
            config.user_id,
            servers.as_ptr(),
            servers.len(),
            version_ptrs.as_ptr(),
            version_ptrs.len(),
            config.allow_p2p,
            config
                .custom_parameters
                .as_ref()
                .map_or(ptr::null(), |parameters| parameters.as_ptr()),
        ),
    )
}

fn c_string(value: &str) -> Result<CString, String> {
    CString::new(value).map_err(|_| t!("call-native-nul-byte"))
}

/// An `ntg_result` as a `Result`, carrying the engine's own text on failure.
///
/// That text is `ntg_last_error`, a per-thread buffer the binding fills when
/// it catches an exception. It is read here, on the thread that made the
/// call and before any other NTgCalls call can replace it, and copied. It is
/// never cleared, so after a success it describes some earlier failure, and
/// `NTG_ERR_NULL_POINTER` is returned before it is set: in both cases it is
/// not read.
///
/// # Safety
/// `code` must be the answer of the NTgCalls call made last on this thread.
unsafe fn check(api: &Api, code: c_int) -> Result<(), String> {
    if code == NTG_OK {
        return Ok(());
    }
    let message = if code == NTG_ERR_NULL_POINTER {
        String::new()
    } else {
        api.last_error()
    };
    Err(engine_error(code, &message))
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

/// What an `ntg_connection_state` means here. Failing and timing out are two
/// ways of giving up, and both end what they belong to.
fn connection_state(state: c_int) -> Option<ConnectionState> {
    match state {
        NTG_CONNECTION_STATE_CONNECTING => Some(ConnectionState::Connecting),
        NTG_CONNECTION_STATE_CONNECTED => Some(ConnectionState::Connected),
        NTG_CONNECTION_STATE_FAILED | NTG_CONNECTION_STATE_TIMEOUT => Some(ConnectionState::Failed),
        NTG_CONNECTION_STATE_CLOSED => Some(ConnectionState::Closed),
        _ => None,
    }
}

/// `ntg_video_rotation` in degrees, which is what the renderer turns a frame
/// by. The engine sends quarter turns as an index; anything else is drawn as
/// it came.
fn frame_rotation_degrees(rotation: c_int) -> u16 {
    match rotation {
        NTG_VIDEO_ROTATION_90 => 90,
        NTG_VIDEO_ROTATION_180 => 180,
        NTG_VIDEO_ROTATION_270 => 270,
        _ => 0,
    }
}

/// Whether a version string the library reports is one this binding can
/// call into. See [`SUPPORTED_MAJOR_VERSION`].
fn supported_version(version: &str) -> bool {
    version.trim().split('.').next() == Some(SUPPORTED_MAJOR_VERSION)
}

unsafe extern "C" fn signaling_callback(
    _handle: Handle,
    _user_id: i64,
    data: *const u8,
    size: usize,
    user_data: *mut c_void,
) {
    crate::ffi::guard("signaling_callback", (), || {
        if data.is_null() || size == 0 || user_data.is_null() {
            return;
        }
        let context = &*user_data.cast::<CallbackContext>();
        let data = std::slice::from_raw_parts(data, size).to_vec();
        let _ = context.events.send(NativeEvent::Signaling(data));
    });
}

unsafe extern "C" fn connection_callback(
    _handle: Handle,
    _chat_id: i64,
    info: NtgConnectionInfo,
    user_data: *mut c_void,
) {
    crate::ffi::guard("connection_callback", (), || {
        if user_data.is_null() {
            return;
        }
        let Some(state) = connection_state(info.state) else {
            return;
        };
        let context = &*user_data.cast::<CallbackContext>();
        match info.kind {
            NTG_CONNECTION_KIND_NORMAL => {
                let _ = context.events.send(NativeEvent::Connection(state));
            }
            // A screen share's own connection says nothing about the call's.
            // Closing it is what stopping a share does, and reading that as
            // the call closing would end the video chat for someone who only
            // stopped sharing. Only a connection that gave up ends the share.
            NTG_CONNECTION_KIND_PRESENTATION if state == ConnectionState::Failed => {
                if let Some(presentation) = &context.presentation {
                    let _ = presentation
                        .send(GroupCommand::PresentationEnded(ShareEnd::ConnectionLost));
                }
            }
            // Only now is the screen on the network.
            NTG_CONNECTION_KIND_PRESENTATION if state == ConnectionState::Connected => {
                if let Some(presentation) = &context.presentation {
                    let _ = presentation.send(GroupCommand::PresentationConnected);
                }
            }
            _ => {}
        }
    });
}

unsafe extern "C" fn remote_source_callback(
    _handle: Handle,
    _user_id: i64,
    source: NtgRemoteSource,
    user_data: *mut c_void,
) {
    crate::ffi::guard("remote_source_callback", (), || {
        if user_data.is_null() {
            return;
        }
        let stream = match source.device {
            NTG_STREAM_DEVICE_MICROPHONE => RemoteStream::Microphone,
            NTG_STREAM_DEVICE_CAMERA => RemoteStream::Camera,
            NTG_STREAM_DEVICE_SCREEN => RemoteStream::Screen,
            // The speaker slot names a local rendering device, never a stream
            // the peer sends, so nothing about it can be reported as their
            // doing.
            _ => return,
        };
        let state = match source.state {
            NTG_STREAM_STATUS_ACTIVE => RemoteStreamState::Active,
            NTG_STREAM_STATUS_PAUSED => RemoteStreamState::Paused,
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
    _handle: Handle,
    _user_id: i64,
    mode: c_int,
    device: c_int,
    frames: *const NtgFrame,
    size: usize,
    user_data: *mut c_void,
) {
    crate::ffi::guard("frame_callback", (), || {
        if device != NTG_STREAM_DEVICE_CAMERA
            || frames.is_null()
            || size == 0
            || user_data.is_null()
        {
            return;
        }
        let context = &*user_data.cast::<CallbackContext>();
        let frames = std::slice::from_raw_parts(frames, size);
        let Some(frame) = frames
            .iter()
            .find(|frame| !frame.data.is_null() && frame.data_len > 0)
        else {
            return;
        };
        let copied = VideoFrame {
            width: frame.frame_data.width,
            height: frame.frame_data.height,
            rotation: frame_rotation_degrees(frame.frame_data.rotation),
            data: std::slice::from_raw_parts(frame.data, frame.data_len).to_vec(),
        };
        // Poisoning is adopted: the slots hold only the latest frame, which
        // the next frame replaces whole, so there is no invariant a panic
        // elsewhere could have left half-kept.
        let mut latest = context
            .frames
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if mode == NTG_STREAM_MODE_CAPTURE {
            latest.local = Some(copied);
        } else {
            latest.remote = Some(copied);
        }
    });
}

/// A source ran out: a shell command exited, a file ended. The screen's
/// capture command is the only such source this client starts, so its end is
/// a share that has stopped sending, and the worker takes it down.
unsafe extern "C" fn stream_end_callback(
    _handle: Handle,
    _chat_id: i64,
    stream_type: c_int,
    device: c_int,
    user_data: *mut c_void,
) {
    crate::ffi::guard("stream_end_callback", (), || {
        if user_data.is_null() {
            return;
        }
        let context = &*user_data.cast::<CallbackContext>();
        match (&context.presentation, device) {
            (Some(presentation), NTG_STREAM_DEVICE_SCREEN) => {
                let _ = presentation.send(GroupCommand::PresentationEnded(ShareEnd::CaptureEnded));
            }
            _ => tracing::warn!(stream_type, device, "a call media source ended"),
        }
    });
}

struct InstanceGuard<'a> {
    api: &'a Api,
    handle: Handle,
}

impl Drop for InstanceGuard<'_> {
    fn drop(&mut self) {
        unsafe {
            (self.api.instance_destroy)(self.handle);
        }
    }
}

/// `ntg_instance`, which only the library sees inside.
#[repr(C)]
struct NtgInstance {
    _private: [u8; 0],
}

/// An engine instance. Created on, used on and destroyed on its worker; the
/// callbacks are handed it too, and ignore it.
type Handle = *mut NtgInstance;

/// `ntg_media_state` — what the engine believes its own streams are doing.
/// The library writes the whole struct through a pointer this side owns, so
/// every field is declared, read or not.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct NtgMediaState {
    muted: bool,
    video_paused: bool,
    video_stopped: bool,
    presentation_paused: bool,
    /// No screen capture in the call's capture description.
    presentation_stopped: bool,
}

/// `ntg_audio_description`.
#[repr(C)]
struct NtgAudioDescription {
    media_source: c_int,
    sample_rate: u32,
    channel_count: u8,
    input: *mut c_char,
    keep_open: bool,
}

/// `ntg_video_description`.
#[repr(C)]
struct NtgVideoDescription {
    media_source: c_int,
    width: i16,
    height: i16,
    fps: u8,
    input: *mut c_char,
    keep_open: bool,
}

/// `ntg_media_description`, passed by value. Its slots name streams, not
/// hardware; see [`audio_device_for`].
#[repr(C)]
#[derive(Clone, Copy)]
struct NtgMediaDescription {
    microphone: *mut NtgAudioDescription,
    speaker: *mut NtgAudioDescription,
    camera: *mut NtgVideoDescription,
    screen: *mut NtgVideoDescription,
}

/// `ntg_rtc_server`. `username`, `password` and `peer_tag` are optional, and
/// null when absent.
#[repr(C)]
struct NtgRtcServer {
    id: u64,
    ipv4: *mut c_char,
    ipv6: *mut c_char,
    port: u16,
    username: *mut c_char,
    password: *mut c_char,
    turn: bool,
    stun: bool,
    tcp: bool,
    peer_tag: *mut u8,
    peer_tag_len: usize,
}

/// `ntg_protocol`. Filled by the library, released with `ntg_protocol_free`.
#[repr(C)]
struct NtgProtocol {
    min_layer: i32,
    max_layer: i32,
    udp_p2p: bool,
    udp_reflector: bool,
    library_versions: *mut *mut c_char,
    library_versions_len: usize,
}

/// `ntg_device_info`.
#[repr(C)]
struct NtgDeviceInfo {
    name: *mut c_char,
    metadata: *mut c_char,
}

/// `ntg_media_devices`. Filled by the library, released with
/// `ntg_media_devices_free`.
#[repr(C)]
struct NtgMediaDevices {
    microphone: *mut NtgDeviceInfo,
    microphone_len: usize,
    speaker: *mut NtgDeviceInfo,
    speaker_len: usize,
    camera: *mut NtgDeviceInfo,
    camera_len: usize,
    screen: *mut NtgDeviceInfo,
    screen_len: usize,
}

/// `ntg_connection_info`, passed by value. The state comes first: NTgCalls 2
/// had the two the other way round.
#[repr(C)]
#[derive(Clone, Copy)]
struct NtgConnectionInfo {
    state: c_int,
    kind: c_int,
}

/// `ntg_frame_data`. `rotation` is an `ntg_video_rotation` index.
#[repr(C)]
#[derive(Clone, Copy)]
struct NtgFrameData {
    absolute_capture_timestamp_ms: i64,
    rotation: c_int,
    width: u16,
    height: u16,
}

/// `ntg_remote_source`. `ssrc` is zero in a one-to-one call, where the change
/// describes the single peer.
#[repr(C)]
#[derive(Clone, Copy)]
struct NtgRemoteSource {
    ssrc: u32,
    state: c_int,
    device: c_int,
}

/// `ntg_frame`. Valid only while the callback that receives it runs; the
/// library frees it afterwards.
#[repr(C)]
struct NtgFrame {
    ssrc: i64,
    data: *mut u8,
    data_len: usize,
    frame_data: NtgFrameData,
}

type FnInstanceCreate = unsafe extern "C" fn() -> Handle;
type FnInstanceDestroy = unsafe extern "C" fn(Handle);
/// `ntg_create_p2p_call`, `ntg_stop` and `ntg_stop_presentation`.
type FnChat = unsafe extern "C" fn(Handle, i64) -> c_int;
type FnSkipExchange = unsafe extern "C" fn(Handle, i64, *const u8, usize, bool) -> c_int;
type FnConnectP2p = unsafe extern "C" fn(
    Handle,
    i64,
    *const NtgRtcServer,
    usize,
    *const *const c_char,
    usize,
    bool,
    *const c_char,
) -> c_int;
type FnSendSignaling = unsafe extern "C" fn(Handle, i64, *const u8, usize) -> c_int;
/// `ntg_create_call` and `ntg_init_presentation`. The string they write is
/// the library's, released with `ntg_string_free`.
type FnStringOut = unsafe extern "C" fn(Handle, i64, *mut *mut c_char) -> c_int;
type FnConnectGroup = unsafe extern "C" fn(Handle, i64, *const c_char, bool) -> c_int;
type FnSetSources = unsafe extern "C" fn(Handle, i64, c_int, NtgMediaDescription) -> c_int;
/// `ntg_mute` and `ntg_unmute`; the flag says whether anything changed.
type FnMuteToggle = unsafe extern "C" fn(Handle, i64, *mut bool) -> c_int;
type FnGetState = unsafe extern "C" fn(Handle, i64, *mut NtgMediaState) -> c_int;
type FnDevices = unsafe extern "C" fn(*mut NtgMediaDevices) -> c_int;
type FnDevicesFree = unsafe extern "C" fn(*mut NtgMediaDevices);
type FnProtocol = unsafe extern "C" fn(*mut NtgProtocol) -> c_int;
type FnProtocolFree = unsafe extern "C" fn(*mut NtgProtocol);
type FnStringFree = unsafe extern "C" fn(*mut c_char);
/// `ntg_get_version` and `ntg_last_error`: text the library keeps, static or
/// per thread, which is copied and never freed.
type FnStaticString = unsafe extern "C" fn() -> *const c_char;
/// NTgCalls 2's `ntg_init`. Looked up only to name a library that is too old;
/// never called.
type FnLegacyInit = unsafe extern "C" fn() -> usize;
type CbSignaling = unsafe extern "C" fn(Handle, i64, *const u8, usize, *mut c_void);
type CbConnection = unsafe extern "C" fn(Handle, i64, NtgConnectionInfo, *mut c_void);
type CbFrames =
    unsafe extern "C" fn(Handle, i64, c_int, c_int, *const NtgFrame, usize, *mut c_void);
type CbRemoteSource = unsafe extern "C" fn(Handle, i64, NtgRemoteSource, *mut c_void);
type CbStreamEnd = unsafe extern "C" fn(Handle, i64, c_int, c_int, *mut c_void);
type FnOnSignaling = unsafe extern "C" fn(Handle, CbSignaling, *mut c_void) -> c_int;
type FnOnConnection = unsafe extern "C" fn(Handle, CbConnection, *mut c_void) -> c_int;
type FnOnFrames = unsafe extern "C" fn(Handle, CbFrames, *mut c_void) -> c_int;
type FnOnRemoteSource = unsafe extern "C" fn(Handle, CbRemoteSource, *mut c_void) -> c_int;
type FnOnStreamEnd = unsafe extern "C" fn(Handle, CbStreamEnd, *mut c_void) -> c_int;

/// The resolved NTgCalls entry points. Function pointers only: the `dlopen`
/// handle is deliberately not kept, because the binding lives as long as the
/// process (see [`NativeLibrary::load`]) and unloading a media engine whose
/// worker threads may still be winding down is the race this project avoids
/// everywhere else.
struct Api {
    instance_create: FnInstanceCreate,
    instance_destroy: FnInstanceDestroy,
    last_error: FnStaticString,
    /// Every string the library hands over is `malloc`ed, and this is the
    /// one function that may free it.
    string_free: FnStringFree,
    create_p2p: FnChat,
    skip_exchange: FnSkipExchange,
    connect_p2p: FnConnectP2p,
    create_group: FnStringOut,
    connect_group: FnConnectGroup,
    send_signaling: FnSendSignaling,
    get_protocol: FnProtocol,
    protocol_free: FnProtocolFree,
    set_sources: FnSetSources,
    mute: FnMuteToggle,
    unmute: FnMuteToggle,
    stop: FnChat,
    get_devices: FnDevices,
    devices_free: FnDevicesFree,
    on_signaling: FnOnSignaling,
    on_connection: FnOnConnection,
    on_frames: FnOnFrames,
    on_remote_source: FnOnRemoteSource,
    /// Optional, so a library that lacks them still loads and only loses the
    /// feature: a call that works without a version string, a state
    /// read-back or word of a capture that ended is worth more than a refusal
    /// to start one.
    on_stream_end: Option<FnOnStreamEnd>,
    get_state: Option<FnGetState>,
    get_version: Option<FnStaticString>,
    /// Screen sharing. Optional for the same reason as the three above: a
    /// library without it still runs a call, only without a presentation.
    init_presentation: Option<FnStringOut>,
    stop_presentation: Option<FnChat>,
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
                    // NTgCalls 2 exports most of the same names with other
                    // signatures, so a library without the 3.x instance API
                    // is named for what it is rather than half-resolved.
                    let instance_create = match symbol(handle, b"ntg_instance_create\0") {
                        Ok(instance_create) => instance_create,
                        Err(error) => {
                            let legacy: Option<FnLegacyInit> =
                                optional_symbol(handle, b"ntg_init\0");
                            return Err(if legacy.is_some() {
                                t!("call-native-library-version-2")
                            } else {
                                error
                            });
                        }
                    };
                    let get_version: Option<FnStaticString> =
                        optional_symbol(handle, b"ntg_get_version\0");
                    if let Some(version) = get_version.and_then(|get| copy_c_string(get())) {
                        if !supported_version(&version) {
                            return Err(t!("call-native-library-version", version = version));
                        }
                    }
                    Ok(Self {
                        instance_create,
                        instance_destroy: symbol(handle, b"ntg_instance_destroy\0")?,
                        last_error: symbol(handle, b"ntg_last_error\0")?,
                        string_free: symbol(handle, b"ntg_string_free\0")?,
                        create_p2p: symbol(handle, b"ntg_create_p2p_call\0")?,
                        skip_exchange: symbol(handle, b"ntg_skip_exchange\0")?,
                        connect_p2p: symbol(handle, b"ntg_connect_p2p\0")?,
                        create_group: symbol(handle, b"ntg_create_call\0")?,
                        connect_group: symbol(handle, b"ntg_connect\0")?,
                        send_signaling: symbol(handle, b"ntg_send_signaling_data\0")?,
                        get_protocol: symbol(handle, b"ntg_get_protocol\0")?,
                        protocol_free: symbol(handle, b"ntg_protocol_free\0")?,
                        set_sources: symbol(handle, b"ntg_set_stream_sources\0")?,
                        mute: symbol(handle, b"ntg_mute\0")?,
                        unmute: symbol(handle, b"ntg_unmute\0")?,
                        stop: symbol(handle, b"ntg_stop\0")?,
                        get_devices: symbol(handle, b"ntg_get_media_devices\0")?,
                        devices_free: symbol(handle, b"ntg_media_devices_free\0")?,
                        on_signaling: symbol(handle, b"ntg_on_signaling_data_callback\0")?,
                        on_connection: symbol(handle, b"ntg_on_connection_change_callback\0")?,
                        on_frames: symbol(handle, b"ntg_on_frames_callback\0")?,
                        on_remote_source: symbol(
                            handle,
                            b"ntg_on_remote_source_change_callback\0",
                        )?,
                        on_stream_end: optional_symbol(handle, b"ntg_on_stream_end_callback\0"),
                        get_state: optional_symbol(handle, b"ntg_get_state\0"),
                        get_version,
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
    /// was to run the setup script again. The string is the library's own
    /// constant, copied and never freed.
    fn version(&self) -> Option<String> {
        let get_version = self.get_version?;
        unsafe { copy_c_string(get_version()) }.filter(|version| !version.is_empty())
    }

    /// The engine's text for the last failure on this thread. See [`check`].
    fn last_error(&self) -> String {
        unsafe { copy_c_string((self.last_error)()) }.unwrap_or_default()
    }

    fn protocol(&self) -> Result<CallProtocol, String> {
        let mut protocol = NtgProtocol {
            min_layer: 0,
            max_layer: 0,
            udp_p2p: false,
            udp_reflector: false,
            library_versions: ptr::null_mut(),
            library_versions_len: 0,
        };
        unsafe {
            check(self, (self.get_protocol)(&mut protocol))?;
            let versions = copy_strings(protocol.library_versions, protocol.library_versions_len);
            // Frees the strings and their array; the struct itself is ours.
            (self.protocol_free)(&mut protocol);
            Ok(CallProtocol {
                udp_p2p: protocol.udp_p2p,
                udp_reflector: protocol.udp_reflector,
                min_layer: protocol.min_layer,
                max_layer: protocol.max_layer,
                library_versions: versions,
            })
        }
    }

    fn devices(&self) -> Result<DeviceInventory, String> {
        let mut devices = NtgMediaDevices {
            microphone: ptr::null_mut(),
            microphone_len: 0,
            speaker: ptr::null_mut(),
            speaker_len: 0,
            camera: ptr::null_mut(),
            camera_len: 0,
            screen: ptr::null_mut(),
            screen_len: 0,
        };
        unsafe {
            check(self, (self.get_devices)(&mut devices))?;
            let inventory = DeviceInventory {
                microphones: copy_devices(
                    devices.microphone,
                    devices.microphone_len,
                    DeviceKind::Microphone,
                ),
                speakers: copy_devices(devices.speaker, devices.speaker_len, DeviceKind::Speaker),
                cameras: copy_devices(devices.camera, devices.camera_len, DeviceKind::Camera),
            };
            // One call frees every list, the screens Lingram does not read
            // among them, and every string inside; the struct itself is ours.
            (self.devices_free)(&mut devices);
            Ok(inventory)
        }
    }

    /// Copies a string the library allocated and frees it with the library's
    /// own `ntg_string_free`, the only function that may. `None` for a null
    /// pointer.
    ///
    /// # Safety
    /// `value` must be null or a live NUL-terminated string this library
    /// allocated and has not freed; it is freed here, so no caller may use it
    /// afterwards.
    unsafe fn take_string(&self, value: *mut c_char) -> Option<String> {
        let copied = copy_c_string(value)?;
        (self.string_free)(value);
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

/// A copy of a C string the library still owns, or `None` for null.
///
/// # Safety
/// `value` must be null or a live NUL-terminated string.
unsafe fn copy_c_string(value: *const c_char) -> Option<String> {
    (!value.is_null()).then(|| CStr::from_ptr(value).to_string_lossy().into_owned())
}

/// Copies an array of library strings. Nothing is freed here: the struct the
/// array belongs to has its own release function, which frees the strings
/// and the array together.
///
/// # Safety
/// `values` must be null or point to `len` entries, each null or a live
/// NUL-terminated string.
unsafe fn copy_strings(values: *const *mut c_char, len: usize) -> Vec<String> {
    if values.is_null() || len == 0 {
        return Vec::new();
    }
    std::slice::from_raw_parts(values, len)
        .iter()
        .filter_map(|value| copy_c_string(*value))
        .collect()
}

/// Copies one list of an `ntg_media_devices`. As with [`copy_strings`],
/// nothing is freed here; `ntg_media_devices_free` releases every list.
///
/// # Safety
/// `values` must be null or point to `len` entries whose strings are each
/// null or live and NUL-terminated.
unsafe fn copy_devices(
    values: *const NtgDeviceInfo,
    len: usize,
    kind: DeviceKind,
) -> Vec<MediaDevice> {
    if values.is_null() || len == 0 {
        return Vec::new();
    }
    std::slice::from_raw_parts(values, len)
        .iter()
        .map(|device| MediaDevice {
            name: copy_c_string(device.name).unwrap_or_else(|| t!("calls-device-unnamed")),
            metadata: normalized_metadata(kind, copy_c_string(device.metadata).unwrap_or_default()),
        })
        .collect()
}

unsafe fn dl_error() -> String {
    crate::ffi::dl_error(&no_dl_detail())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `NTG_MEDIA_SOURCE_DESKTOP`, the engine's own desktop capture. Only
    /// the presentation diagnostic sends it, to pin the refusal that is the
    /// reason this client captures through a shell command instead.
    const NTG_MEDIA_SOURCE_DESKTOP: c_int = 5;

    #[test]
    fn engine_errors_wrap_the_engines_own_text() {
        assert_eq!(engine_error(-404, ""), "Native call engine error -404");
        assert_eq!(
            engine_error(-404, "Unsupported platform for desktop capture"),
            "Native call engine error -404: Unsupported platform for desktop capture"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                engine_error(-404, "Unsupported platform"),
                "Yerel arama motoru hatası -404: Unsupported platform"
            );
        });
    }

    /// NTgCalls 3 numbers its connection states differently from 2.x, with
    /// failing and timing out swapped; both have to end what they belong to.
    #[test]
    fn every_way_a_connection_gives_up_is_a_failure() {
        assert_eq!(connection_state(0), Some(ConnectionState::Connecting));
        assert_eq!(connection_state(1), Some(ConnectionState::Connected));
        assert_eq!(connection_state(2), Some(ConnectionState::Failed));
        assert_eq!(connection_state(3), Some(ConnectionState::Failed));
        assert_eq!(connection_state(4), Some(ConnectionState::Closed));
        assert_eq!(connection_state(5), None);
        assert_eq!(connection_state(-1), None);
    }

    /// The engine sends quarter turns as an index, and the renderer turns by
    /// degrees; reading the index as degrees would leave every frame upright.
    #[test]
    fn a_frame_rotation_index_becomes_degrees() {
        assert_eq!(frame_rotation_degrees(0), 0);
        assert_eq!(frame_rotation_degrees(1), 90);
        assert_eq!(frame_rotation_degrees(2), 180);
        assert_eq!(frame_rotation_degrees(3), 270);
        // Out of range, as a 2.x engine's degrees would be: drawn as it came.
        assert_eq!(frame_rotation_degrees(90), 0);
        assert_eq!(frame_rotation_degrees(-1), 0);
    }

    #[test]
    fn only_a_json_object_reaches_the_engine_as_custom_parameters() {
        let passed = engine_custom_parameters(r#"{"network_use_default_route":true}"#)
            .expect("an object is passed on");
        assert_eq!(
            passed.to_str().expect("text"),
            r#"{"network_use_default_route":true}"#
        );
        assert!(engine_custom_parameters("{}").is_some());
        // Nothing to pass: the engine's defaults apply.
        assert!(engine_custom_parameters("").is_none());
        assert!(engine_custom_parameters("  ").is_none());
        // Would fail the connection, or throw later on a network thread.
        assert!(engine_custom_parameters("not json").is_none());
        assert!(engine_custom_parameters("[true]").is_none());
        assert!(engine_custom_parameters("true").is_none());
        assert!(engine_custom_parameters(r#""text""#).is_none());
    }

    #[test]
    fn only_ntgcalls_3_is_called_into() {
        assert!(supported_version("3.0.6"));
        assert!(supported_version("3.1.0"));
        assert!(supported_version(" 3.0.6\n"));
        assert!(!supported_version("2.2.5"));
        assert!(!supported_version("4.0.0"));
        assert!(!supported_version("30.0.0"));
        assert!(!supported_version(""));
    }

    /// The words for a library that is the wrong version reach the user
    /// inside the "calling needs" sentence, in every language.
    #[test]
    fn a_library_of_another_version_is_named_as_one() {
        assert_eq!(
            t!("call-native-library-version", version = "2.2.5"),
            "this NTgCalls is version 2.2.5, and Lingram needs version 3"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(
                t!("call-native-library-version", version = "4.0.0"),
                "bu NTgCalls 4.0.0 sürümü, Lingram ise 3. sürümü gerektiriyor"
            );
        });
    }

    /// A worker that finishes is joined, and a second wait has nothing left
    /// to do; neither tells anyone the engine stopped responding.
    #[test]
    fn a_worker_that_finishes_is_joined_and_reports_nothing() {
        let told = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let told_by_worker = Arc::clone(&told);
        let mut worker = Worker::spawn(
            "lingram-test-worker",
            Box::new(move || told_by_worker.store(true, std::sync::atomic::Ordering::SeqCst)),
            || {},
        )
        .expect("thread");
        assert!(worker.finish());
        assert!(worker.finish());
        assert!(!told.load(std::sync::atomic::Ordering::SeqCst));
    }

    /// A worker that panics still says it has finished, so its owner joins
    /// it at once instead of waiting out the timeout and leaking it.
    #[test]
    fn a_worker_that_panics_still_answers() {
        let told = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let told_by_worker = Arc::clone(&told);
        let mut worker = Worker::spawn(
            "lingram-test-worker",
            Box::new(move || told_by_worker.store(true, std::sync::atomic::Ordering::SeqCst)),
            || panic!("a worker that dies"),
        )
        .expect("thread");
        let started = std::time::Instant::now();
        assert!(worker.finish());
        assert!(started.elapsed() < WORKER_EXIT_TIMEOUT);
        assert!(!told.load(std::sync::atomic::Ordering::SeqCst));
    }

    /// The other side of invariant 156: a worker stuck past the timeout is
    /// left behind, and its owner is told, once.
    #[test]
    fn a_worker_that_does_not_stop_is_left_behind_and_said_to_be() {
        let told = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let told_by_worker = Arc::clone(&told);
        let (release, stuck) = mpsc::channel::<()>();
        let mut worker = Worker::spawn(
            "lingram-test-worker",
            Box::new(move || {
                told_by_worker.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }),
            move || {
                let _ = stuck.recv();
            },
        )
        .expect("thread");
        let waited = Duration::from_millis(50);
        let started = std::time::Instant::now();
        assert!(!worker.finish_within(waited));
        assert!(started.elapsed() >= waited);
        assert_eq!(told.load(std::sync::atomic::Ordering::SeqCst), 1);

        // Asked again, there is nothing left to wait for, and nobody is told
        // twice.
        assert!(worker.finish());
        assert_eq!(told.load(std::sync::atomic::Ordering::SeqCst), 1);
        // Let the abandoned thread go, so the test leaves nothing running.
        let _ = release.send(());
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
            custom_parameters: None,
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
                NTG_STREAM_MODE_PLAYBACK,
                config.microphone.as_ref(),
                config.speaker.as_ref()
            )
            .map(MediaDevice::id),
            Some("out".to_owned())
        );
        assert_eq!(
            audio_device_for(
                NTG_STREAM_MODE_CAPTURE,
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
            screen_shared: false,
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
            screen_shared: false,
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

    /// Every struct that crosses the boundary, field by field, against the
    /// NTgCalls 3.0.6 header on x86_64. The numbers were printed by a C
    /// program compiled against that header, not worked out by hand.
    ///
    /// The header is generated, and 3.0 moved fields under unchanged names —
    /// the connection info's two fields swapped, the descriptions' `input`
    /// moved behind the scalars, the media state grew a fifth flag — so a
    /// layout that drifts again fails here rather than in a callback reading
    /// the wrong bytes, or a library writing past the end of a local.
    #[test]
    fn ntgcalls_ffi_layouts_match_the_pinned_c_header() {
        use std::mem::{offset_of, size_of};

        assert_eq!(size_of::<NtgMediaState>(), 5);
        assert_eq!(offset_of!(NtgMediaState, muted), 0);
        assert_eq!(offset_of!(NtgMediaState, video_paused), 1);
        assert_eq!(offset_of!(NtgMediaState, video_stopped), 2);
        assert_eq!(offset_of!(NtgMediaState, presentation_paused), 3);
        assert_eq!(offset_of!(NtgMediaState, presentation_stopped), 4);

        assert_eq!(size_of::<NtgAudioDescription>(), 32);
        assert_eq!(offset_of!(NtgAudioDescription, media_source), 0);
        assert_eq!(offset_of!(NtgAudioDescription, sample_rate), 4);
        assert_eq!(offset_of!(NtgAudioDescription, channel_count), 8);
        assert_eq!(offset_of!(NtgAudioDescription, input), 16);
        assert_eq!(offset_of!(NtgAudioDescription, keep_open), 24);

        assert_eq!(size_of::<NtgVideoDescription>(), 32);
        assert_eq!(offset_of!(NtgVideoDescription, media_source), 0);
        assert_eq!(offset_of!(NtgVideoDescription, width), 4);
        assert_eq!(offset_of!(NtgVideoDescription, height), 6);
        assert_eq!(offset_of!(NtgVideoDescription, fps), 8);
        assert_eq!(offset_of!(NtgVideoDescription, input), 16);
        assert_eq!(offset_of!(NtgVideoDescription, keep_open), 24);

        assert_eq!(size_of::<NtgMediaDescription>(), 32);
        assert_eq!(offset_of!(NtgMediaDescription, microphone), 0);
        assert_eq!(offset_of!(NtgMediaDescription, speaker), 8);
        assert_eq!(offset_of!(NtgMediaDescription, camera), 16);
        assert_eq!(offset_of!(NtgMediaDescription, screen), 24);

        assert_eq!(size_of::<NtgRtcServer>(), 72);
        assert_eq!(offset_of!(NtgRtcServer, id), 0);
        assert_eq!(offset_of!(NtgRtcServer, ipv4), 8);
        assert_eq!(offset_of!(NtgRtcServer, ipv6), 16);
        assert_eq!(offset_of!(NtgRtcServer, port), 24);
        assert_eq!(offset_of!(NtgRtcServer, username), 32);
        assert_eq!(offset_of!(NtgRtcServer, password), 40);
        assert_eq!(offset_of!(NtgRtcServer, turn), 48);
        assert_eq!(offset_of!(NtgRtcServer, stun), 49);
        assert_eq!(offset_of!(NtgRtcServer, tcp), 50);
        assert_eq!(offset_of!(NtgRtcServer, peer_tag), 56);
        assert_eq!(offset_of!(NtgRtcServer, peer_tag_len), 64);

        assert_eq!(size_of::<NtgProtocol>(), 32);
        assert_eq!(offset_of!(NtgProtocol, min_layer), 0);
        assert_eq!(offset_of!(NtgProtocol, max_layer), 4);
        assert_eq!(offset_of!(NtgProtocol, udp_p2p), 8);
        assert_eq!(offset_of!(NtgProtocol, udp_reflector), 9);
        assert_eq!(offset_of!(NtgProtocol, library_versions), 16);
        assert_eq!(offset_of!(NtgProtocol, library_versions_len), 24);

        assert_eq!(size_of::<NtgDeviceInfo>(), 16);
        assert_eq!(offset_of!(NtgDeviceInfo, name), 0);
        assert_eq!(offset_of!(NtgDeviceInfo, metadata), 8);

        assert_eq!(size_of::<NtgMediaDevices>(), 64);
        assert_eq!(offset_of!(NtgMediaDevices, microphone), 0);
        assert_eq!(offset_of!(NtgMediaDevices, microphone_len), 8);
        assert_eq!(offset_of!(NtgMediaDevices, speaker), 16);
        assert_eq!(offset_of!(NtgMediaDevices, speaker_len), 24);
        assert_eq!(offset_of!(NtgMediaDevices, camera), 32);
        assert_eq!(offset_of!(NtgMediaDevices, camera_len), 40);
        assert_eq!(offset_of!(NtgMediaDevices, screen), 48);
        assert_eq!(offset_of!(NtgMediaDevices, screen_len), 56);

        assert_eq!(size_of::<NtgConnectionInfo>(), 8);
        assert_eq!(offset_of!(NtgConnectionInfo, state), 0);
        assert_eq!(offset_of!(NtgConnectionInfo, kind), 4);

        assert_eq!(size_of::<NtgFrameData>(), 16);
        assert_eq!(offset_of!(NtgFrameData, absolute_capture_timestamp_ms), 0);
        assert_eq!(offset_of!(NtgFrameData, rotation), 8);
        assert_eq!(offset_of!(NtgFrameData, width), 12);
        assert_eq!(offset_of!(NtgFrameData, height), 14);

        assert_eq!(size_of::<NtgRemoteSource>(), 12);
        assert_eq!(offset_of!(NtgRemoteSource, ssrc), 0);
        assert_eq!(offset_of!(NtgRemoteSource, state), 4);
        assert_eq!(offset_of!(NtgRemoteSource, device), 8);

        assert_eq!(size_of::<NtgFrame>(), 40);
        assert_eq!(offset_of!(NtgFrame, ssrc), 0);
        assert_eq!(offset_of!(NtgFrame, data), 8);
        assert_eq!(offset_of!(NtgFrame, data_len), 16);
        assert_eq!(offset_of!(NtgFrame, frame_data), 24);

        // A C enum is an `int` here; `ntg_result` and every enum argument are
        // declared as one.
        assert_eq!(size_of::<c_int>(), 4);
        // An opaque handle is one pointer, as `ntg_instance*` is.
        assert_eq!(size_of::<Handle>(), size_of::<*mut c_void>());
    }

    /// The enum values this binding sends or matches, as the 3.0.6 header
    /// numbers them. The media sources stopped being bit flags in 3.0, which
    /// a source left at its 2.x value would only show as a refused device.
    #[test]
    fn ntgcalls_enum_values_match_the_pinned_c_header() {
        assert_eq!(NTG_MEDIA_SOURCE_SHELL, 2);
        assert_eq!(NTG_MEDIA_SOURCE_DEVICE, 4);
        assert_eq!(NTG_MEDIA_SOURCE_DESKTOP, 5);
        assert_eq!(NTG_MEDIA_SOURCE_EXTERNAL, 6);
        assert_eq!((NTG_STREAM_MODE_CAPTURE, NTG_STREAM_MODE_PLAYBACK), (0, 1));
        assert_eq!(
            (
                NTG_STREAM_DEVICE_MICROPHONE,
                NTG_STREAM_DEVICE_CAMERA,
                NTG_STREAM_DEVICE_SCREEN
            ),
            (0, 2, 3)
        );
        assert_eq!((NTG_STREAM_STATUS_ACTIVE, NTG_STREAM_STATUS_PAUSED), (0, 1));
        assert_eq!(
            (
                NTG_CONNECTION_STATE_CONNECTING,
                NTG_CONNECTION_STATE_CONNECTED,
                NTG_CONNECTION_STATE_FAILED,
                NTG_CONNECTION_STATE_TIMEOUT,
                NTG_CONNECTION_STATE_CLOSED
            ),
            (0, 1, 2, 3, 4)
        );
        assert_eq!(
            (NTG_CONNECTION_KIND_NORMAL, NTG_CONNECTION_KIND_PRESENTATION),
            (0, 1)
        );
        assert_eq!(
            (
                NTG_VIDEO_ROTATION_90,
                NTG_VIDEO_ROTATION_180,
                NTG_VIDEO_ROTATION_270
            ),
            (1, 2, 3)
        );
        assert_eq!((NTG_OK, NTG_ERR_NULL_POINTER), (0, -2));
    }

    /// `ntg_create_call` allocates its payload with `malloc`; this frees it
    /// with `ntg_string_free` against the installed library and checks the
    /// payload carries the source TDLib needs.
    #[test]
    #[ignore = "diagnostic: initializes the installed native media engine"]
    fn probe_group_payload_is_freed_by_the_library() {
        let _globals = crate::process_globals::lock();
        let api = Api::load().expect("installed NTgCalls library");
        unsafe {
            let handle = (api.instance_create)();
            assert!(!handle.is_null());
            let _instance = InstanceGuard { api: &api, handle };
            let payload = create_group_call(&api, handle, -1).expect("group join payload");
            assert!(join_payload_source(&payload).is_some());
            check(&api, (api.stop)(handle, -1)).expect("stop group call");
        }
    }

    /// Exercises the version, the state read-back and mute against the
    /// library actually installed, and the error path: a call the engine does
    /// not have is refused with its own text, read from `ntg_last_error` on
    /// this thread.
    #[test]
    #[ignore = "diagnostic: initializes the installed native media engine"]
    fn probe_engine_reports_its_version_and_media_state() {
        let _globals = crate::process_globals::lock();
        let api = Api::load().expect("installed NTgCalls library");
        let version = api.version().expect("engine version");
        assert!(
            supported_version(&version),
            "unexpected version {version:?}"
        );
        unsafe {
            let handle = (api.instance_create)();
            assert!(!handle.is_null());
            let _instance = InstanceGuard { api: &api, handle };

            let mut changed = false;
            let refused =
                check(&api, (api.mute)(handle, -2, &mut changed)).expect_err("no such call");
            assert!(
                refused.starts_with("Native call engine error -201: "),
                "unexpected refusal: {refused}"
            );

            create_group_call(&api, handle, -1).expect("group join payload");
            // An audio-only call reports its camera stopped, which is what
            // lets a device change observe the camera without inventing a
            // failure for every call that never had one, and no screen.
            assert_eq!(
                engine_media(&api, handle, -1),
                Some(EngineMedia {
                    muted: false,
                    camera_enabled: false,
                    screen_shared: false,
                })
            );
            check(&api, (api.mute)(handle, -1, &mut changed)).expect("mute");
            assert_eq!(
                engine_media(&api, handle, -1).map(|state| state.muted),
                Some(true)
            );
            // Asking again changes nothing, and is not a failure.
            check(&api, (api.mute)(handle, -1, &mut changed)).expect("mute again");
            assert!(!changed, "a second mute reported a change");
            check(&api, (api.unmute)(handle, -1, &mut changed)).expect("unmute");
            assert_eq!(
                engine_media(&api, handle, -1).map(|state| state.muted),
                Some(false)
            );
            check(&api, (api.stop)(handle, -1)).expect("stop group call");
        }
    }

    /// Checks the screen-sharing path as far as it can go without a server:
    /// the presentation needs the call's own connection first, the engine's
    /// desktop source is refused, the shell source is accepted, and the state
    /// read-back follows the screen into the capture description and out.
    ///
    /// Nothing is captured: the engine opens its sources only once a
    /// connection is up, and none is made here, so the capture command never
    /// runs. For the same reason the stream-end callback can be registered
    /// here but not made to fire; that takes a live call.
    #[test]
    #[ignore = "diagnostic: initializes the installed native media engine"]
    fn probe_presentation_offers_its_own_source_and_starts_a_capturer() {
        let _globals = crate::process_globals::lock();
        let api = Api::load().expect("installed NTgCalls library");
        assert!(api.init_presentation.is_some(), "no ntg_init_presentation");
        assert!(api.stop_presentation.is_some(), "no ntg_stop_presentation");
        let on_stream_end = api.on_stream_end.expect("no ntg_on_stream_end_callback");
        let (presentation_tx, presentation_rx) = mpsc::channel();
        let (events_tx, _events_rx) = mpsc::channel();
        let context = CallbackGuard::new(Box::new(CallbackContext {
            events: events_tx,
            frames: Arc::default(),
            presentation: Some(presentation_tx),
        }));
        let mut config = GroupEngineConfig {
            chat_id: -1,
            muted: true,
            microphone: None,
            speaker: None,
            sharing: true,
        };
        unsafe {
            let handle = (api.instance_create)();
            assert!(!handle.is_null());
            let _instance = InstanceGuard { api: &api, handle };
            check(
                &api,
                on_stream_end(handle, stream_end_callback, context.as_ptr().cast()),
            )
            .expect("stream-end callback registered");
            create_group_call(&api, handle, -1).expect("group join payload");

            // A presentation is a second connection onto the first, so it
            // cannot be offered before the call's own RTC connection is up.
            // `screen_share_entry` keeps the control hidden until then.
            let refused =
                presentation_payload(&api, handle, -1).expect_err("no RTC connection yet");
            assert!(
                refused.contains("-205") && refused.contains("requires RTC connection"),
                "unexpected refusal: {refused}"
            );

            // The reason this client captures through a shell command rather
            // than the engine's own desktop source.
            let empty = c_string("").expect("input");
            let mut desktop = NtgVideoDescription {
                media_source: NTG_MEDIA_SOURCE_DESKTOP,
                input: empty.as_ptr().cast_mut(),
                width: SCREEN_SHARE_WIDTH,
                height: SCREEN_SHARE_HEIGHT,
                fps: SCREEN_SHARE_FPS,
                keep_open: false,
            };
            let refused = check(
                &api,
                (api.set_sources)(
                    handle,
                    -1,
                    NTG_STREAM_MODE_CAPTURE,
                    NtgMediaDescription {
                        microphone: ptr::null_mut(),
                        speaker: ptr::null_mut(),
                        camera: ptr::null_mut(),
                        screen: &mut desktop,
                    },
                ),
            )
            .expect_err("desktop capture is refused on this platform");
            assert!(
                refused.contains("-404") && refused.contains("Unsupported platform"),
                "unexpected refusal: {refused}"
            );

            // What this client actually sends, and the engine accepts.
            set_group_sources(&api, handle, -1, &config, NTG_STREAM_MODE_CAPTURE)
                .expect("shell capture source accepted");
            assert_eq!(
                engine_media(&api, handle, -1).map(|state| state.screen_shared),
                Some(true),
                "the screen is not in the capture description"
            );
            assert!(
                presentation_rx.try_recv().is_err(),
                "a capture that never ran was reported as ended"
            );
            config.sharing = false;

            set_group_sources(&api, handle, -1, &config, NTG_STREAM_MODE_CAPTURE)
                .expect("screen taken out of the capture");
            assert_eq!(
                engine_media(&api, handle, -1).map(|state| state.screen_shared),
                Some(false)
            );
            check(&api, (api.stop)(handle, -1)).expect("stop group call");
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
