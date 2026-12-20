//! Voice messages: playing one at an adjustable rate, and recording one.
//!
//! `gtk::MediaFile` is not used here even though it plays audio, because it
//! exposes no playback rate — and a voice message that cannot be slowed down
//! or sped up is the one thing a listener asks for most. GStreamer is the
//! same stack GTK is already running on, so this is one dependency deeper,
//! not a second media engine.
//!
//! Two rules shape the API:
//!
//! * **One voice message plays at a time.** Starting a second stops the
//!   first, exactly as every Telegram client behaves; the player is owned by
//!   the conversation, not by a row.
//! * **Every outcome is spoken.** GStreamer reports a missing decoder, a
//!   missing microphone and end-of-stream asynchronously, long after the call
//!   that started them returned. Silence would leave the user pressing keys
//!   at something that stopped working.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;

use gstreamer as gst;
use gstreamer::prelude::*;
use gtk::glib;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::audio::Audio;

/// Level readings per second while recording; 20 is fine enough for a
/// hundred-sample waveform up to a five-minute message.
const LEVEL_HZ: u64 = 20;

/// Initialises GStreamer once per process. Returns false when the library is
/// unusable, so callers can say so rather than crash.
pub(crate) fn ensure_gstreamer() -> bool {
    static READY: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *READY.get_or_init(|| match gst::init() {
        Ok(()) => {
            refuse_network_demuxers();
            true
        }
        Err(e) => {
            tracing::warn!(error = %e, "GStreamer could not be initialised");
            false
        }
    })
}

/// Demuxers that turn a file's bytes into network requests: an HLS or DASH
/// manifest names segments on a server, a Smooth Streaming manifest the same,
/// and an SDP description opens RTP sockets. Every file this process plays is
/// a received attachment, so a manifest inside one must not make GStreamer
/// fetch a sender-chosen address outside TDLib's proxy — the libmpv player
/// refuses the same thing with `access-references=no` (invariant 101).
const NETWORK_DEMUXERS: &[&str] = &[
    "hlsdemux",
    "hlsdemux2",
    "dashdemux",
    "dashdemux2",
    "mssdemux",
    "mssdemux2",
    "sdpdemux",
];

/// Takes the network demuxers out of autoplugging for this process. Rank
/// `NONE` is what `decodebin` skips, so `playbin`, the discoverer and GTK's
/// own `GtkMediaFile` pipeline all stop at "no decoder" instead. The registry
/// is process-wide, which is the point: it covers the pipeline GTK hides.
fn refuse_network_demuxers() {
    let registry = gst::Registry::get();
    for name in NETWORK_DEMUXERS {
        if let Some(feature) = registry.lookup_feature(name) {
            feature.set_rank(gst::Rank::NONE);
        }
    }
}

// ---------------------------------------------------------------------------
// Playback
// ---------------------------------------------------------------------------

/// What a player is doing, for the caller's own labels and announcements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerState {
    Idle,
    Playing,
    Paused,
}

type StateHandler = Rc<dyn Fn(PlayerState)>;
type FailureHandler = Rc<dyn Fn(String)>;

/// A single-stream audio player with a playback rate.
#[derive(Clone)]
pub struct Player {
    inner: Rc<PlayerInner>,
}

struct PlayerInner {
    pipeline: RefCell<Option<gst::Element>>,
    announcer: Announcer,
    /// Read at every `play`, not once here: the user may change the speaker
    /// in Settings between two voice messages.
    audio: Audio,
    /// Identifies what is loaded, so the caller can tell "this message" from
    /// "some other message" without holding the path.
    token: RefCell<Option<String>>,
    rate: Cell<f64>,
    /// Output level, 1.0 being the file's own. Held here rather than read
    /// back from the pipeline because `play` builds a new one for every
    /// stream, and a volume the user chose must survive that.
    volume: Cell<f64>,
    /// A rate seek refused before preroll is retried on the first
    /// `AsyncDone`. A successful seek clears this before it can emit its own
    /// `AsyncDone`, otherwise that completion would start an endless seek
    /// loop.
    rate_pending: Cell<bool>,
    state: Cell<PlayerState>,
    listeners: RefCell<Vec<StateHandler>>,
    failure_listeners: RefCell<Vec<FailureHandler>>,
    missing_plugins: RefCell<Vec<String>>,
    /// Path handed to the system player if GStreamer cannot decode the file.
    path: RefCell<String>,
    /// Dropping this guard removes the bus watch, so it has to be held for
    /// as long as the stream it belongs to — discarding it would silence
    /// every late error and the end of the message.
    watch: RefCell<Option<gst::bus::BusWatchGuard>>,
}

impl Player {
    pub fn new(announcer: &Announcer, audio: &Audio) -> Player {
        Player {
            inner: Rc::new(PlayerInner {
                pipeline: RefCell::new(None),
                announcer: announcer.clone(),
                audio: audio.clone(),
                token: RefCell::new(None),
                rate: Cell::new(1.0),
                volume: Cell::new(1.0),
                rate_pending: Cell::new(false),
                state: Cell::new(PlayerState::Idle),
                listeners: RefCell::new(Vec::new()),
                failure_listeners: RefCell::new(Vec::new()),
                missing_plugins: RefCell::new(Vec::new()),
                path: RefCell::new(String::new()),
                watch: RefCell::new(None),
            }),
        }
    }

    /// Runs `handler` whenever playback starts, pauses or ends, so a button
    /// label follows the stream instead of predicting it.
    pub fn connect_state(&self, handler: impl Fn(PlayerState) + 'static) {
        self.inner.listeners.borrow_mut().push(Rc::new(handler));
    }

    /// Overrides the default external-player fallback. The hybrid media
    /// window uses this to try libmpv/GStreamer in place before giving up.
    pub fn connect_failure(&self, handler: impl Fn(String) + 'static) {
        self.inner
            .failure_listeners
            .borrow_mut()
            .push(Rc::new(handler));
    }

    pub fn state(&self) -> PlayerState {
        self.inner.state.get()
    }

    /// The token of what is loaded, playing or paused.
    pub fn token(&self) -> Option<String> {
        self.inner.token.borrow().clone()
    }

    pub fn rate(&self) -> f64 {
        self.inner.rate.get()
    }

    /// Applies an output level to the stream in hand and to every stream
    /// after it. `playbin` is built with `soft-volume`, so this is a
    /// pipeline-local gain and never touches the sound server's own volume —
    /// changing that would move the screen reader with it.
    pub fn set_volume(&self, volume: f64) {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            1.0
        };
        self.inner.volume.set(volume);
        // Cloned out first, like every other method here: setting the
        // property emits `notify::volume` synchronously, and nothing that
        // runs from it may find the pipeline still borrowed.
        let pipeline = self.inner.pipeline.borrow().clone();
        if let Some(pipeline) = pipeline {
            pipeline.set_property("volume", volume);
        }
    }

    /// Starts `path` at `rate`. Any previous stream is dropped first.
    /// Returns false when GStreamer refused to build a pipeline at all.
    pub fn play(&self, token: &str, path: &str, rate: f64) -> bool {
        self.stop();
        *self.inner.path.borrow_mut() = path.to_owned();
        self.inner.missing_plugins.borrow_mut().clear();
        if !ensure_gstreamer() {
            self.report_failure(t!("voice-playback-unavailable"));
            return false;
        }
        let Some(pipeline) = build_playbin() else {
            self.report_failure(t!("voice-playback-unavailable"));
            return false;
        };
        let uri = match glib::filename_to_uri(path, None) {
            Ok(uri) => uri,
            Err(e) => {
                tracing::warn!(error = %e, "voice note path is not a valid URI");
                self.report_failure(t!("voice-invalid-path"));
                return false;
            }
        };
        pipeline.set_property("uri", uri.as_str());
        pipeline.set_property("volume", self.inner.volume.get());
        self.inner.audio.apply_to_playbin(&pipeline);
        let rate = playable_rate(rate);
        self.inner.rate.set(rate);
        self.inner
            .rate_pending
            .set((rate - 1.0).abs() > f64::EPSILON);

        // A stream nothing listens to could never say it ended or failed:
        // it would sit "playing" while Space toggled a pipeline at its end.
        // Refused like a pipeline that will not start, so the caller's
        // fallback runs instead.
        if !self.watch_bus(&pipeline) {
            let _ = pipeline.set_state(gst::State::Null);
            self.inner.rate_pending.set(false);
            self.report_failure(t!("voice-could-not-play"));
            return false;
        }
        if pipeline.set_state(gst::State::Playing).is_err() {
            tracing::warn!("voice note pipeline refused to start");
            let _ = pipeline.set_state(gst::State::Null);
            self.inner.watch.borrow_mut().take();
            self.inner.rate_pending.set(false);
            self.report_failure(t!("voice-could-not-play"));
            return false;
        }
        // Only now: a caller reading `token()` takes it to mean this message
        // is loaded, which a pipeline that refused to start is not.
        *self.inner.token.borrow_mut() = Some(token.to_owned());
        *self.inner.pipeline.borrow_mut() = Some(pipeline);
        self.set_state(PlayerState::Playing);
        true
    }

    /// Play ↔ pause. Returns the state it settled on.
    pub fn toggle(&self) -> PlayerState {
        let pipeline = self.inner.pipeline.borrow().clone();
        let Some(pipeline) = pipeline else {
            return PlayerState::Idle;
        };
        let (target, state) = match self.inner.state.get() {
            PlayerState::Playing => (gst::State::Paused, PlayerState::Paused),
            _ => (gst::State::Playing, PlayerState::Playing),
        };
        if pipeline.set_state(target).is_err() {
            return self.inner.state.get();
        }
        self.set_state(state);
        // A rate refused after preroll waits for an `AsyncDone` that may not
        // come until the next seek; resuming is another point the pipeline
        // can take it.
        if state == PlayerState::Playing {
            retry_pending_rate(&self.inner.rate_pending, || self.apply_rate());
        }
        state
    }

    /// Applies a new playback rate to the stream in hand, keeping the
    /// position. A rate change is a seek in GStreamer, and a seek before the
    /// pipeline knows its position is refused — so an early one is simply
    /// stored and applied by the next call that succeeds.
    pub fn set_rate(&self, rate: f64) {
        self.inner.rate.set(playable_rate(rate));
        self.inner.rate_pending.set(false);
        if !self.apply_rate() {
            self.inner.rate_pending.set(true);
        }
    }

    fn apply_rate(&self) -> bool {
        let pipeline = self.inner.pipeline.borrow().clone();
        let Some(pipeline) = pipeline else {
            return false;
        };
        let rate = self.inner.rate.get();
        let position = pipeline
            .query_position::<gst::ClockTime>()
            .unwrap_or(gst::ClockTime::ZERO);
        match pipeline.seek(
            rate,
            gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
            gst::SeekType::Set,
            position,
            gst::SeekType::None,
            gst::ClockTime::NONE,
        ) {
            Ok(()) => true,
            Err(e) => {
                tracing::debug!(error = %e, "playback rate change was refused");
                false
            }
        }
    }

    pub fn position(&self) -> Option<f64> {
        let pipeline = self.inner.pipeline.borrow().clone()?;
        pipeline
            .query_position::<gst::ClockTime>()
            .map(|t| t.seconds_f64())
    }

    pub fn duration(&self) -> Option<f64> {
        let pipeline = self.inner.pipeline.borrow().clone()?;
        pipeline
            .query_duration::<gst::ClockTime>()
            .map(|t| t.seconds_f64())
    }

    pub fn seek_relative(&self, seconds: f64) {
        let Some(position) = self.position() else {
            return;
        };
        let Some(target) = seek_target(position, seconds, self.duration()) else {
            return;
        };
        let pipeline = self.inner.pipeline.borrow().clone();
        let Some(pipeline) = pipeline else {
            return;
        };
        let _ = pipeline.seek(
            self.inner.rate.get(),
            gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
            gst::SeekType::Set,
            target,
            gst::SeekType::None,
            gst::ClockTime::NONE,
        );
    }

    /// Tears the stream down. Safe to call when nothing is playing.
    pub fn stop(&self) {
        // The watch goes first: a pipeline torn down under a live watch can
        // still post messages at a player that no longer has a stream.
        self.inner.watch.borrow_mut().take();
        if let Some(pipeline) = self.inner.pipeline.borrow_mut().take() {
            let _ = pipeline.set_state(gst::State::Null);
        }
        *self.inner.token.borrow_mut() = None;
        self.inner.rate_pending.set(false);
        self.set_state(PlayerState::Idle);
    }

    fn set_state(&self, state: PlayerState) {
        if self.inner.state.get() == state {
            return;
        }
        self.inner.state.set(state);
        let listeners = self.inner.listeners.borrow().clone();
        for listener in listeners {
            listener(state);
        }
    }

    /// Watches for the two things that only ever arrive late: the decoder
    /// giving up, and the stream ending.
    ///
    /// The watch holds the player weakly. It is owned by the player's own
    /// `watch` guard, so a strong handle here was a cycle: an owner that let
    /// go of the last `Player` without calling `stop` left the watch
    /// installed and the message playing, with nothing left that could stop
    /// it. Now the player goes, and its `Drop` takes the stream with it.
    ///
    /// False when the bus could not be watched; the caller must not play a
    /// stream nothing would hear end.
    ///
    /// The end of the stream and an error both end this watch. `stop` drops
    /// its guard from inside its own dispatch — GLib keeps a source alive
    /// until its callback returns — and the closure says `Break` as well, so
    /// the intent does not rest on that alone. `stop` also runs the state
    /// listeners, and a failure listener may start another stream before
    /// this callback returns; that stream is a new pipeline with a bus and a
    /// watch of its own, which `Break` here does not touch.
    fn watch_bus(&self, pipeline: &gst::Element) -> bool {
        let Some(bus) = pipeline.bus() else {
            tracing::warn!("voice playback pipeline has no bus to watch");
            return false;
        };
        let weak = Rc::downgrade(&self.inner);
        let watch = bus.add_watch_local(move |_, message| {
            let Some(inner) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let player = Player { inner };
            match message.view() {
                gst::MessageView::Eos(_) => {
                    player.stop();
                    player
                        .inner
                        .announcer
                        .announce(Class::Info, &t!("media-finished"));
                    return glib::ControlFlow::Break;
                }
                gst::MessageView::Error(error) => {
                    let error = error.error();
                    tracing::warn!(%error, "voice playback failed");
                    let missing = player.inner.missing_plugins.borrow().clone();
                    player.stop();
                    player.report_failure(crate::media::playback_failure_message(
                        crate::media::is_missing_decoder(&error),
                        &missing,
                    ));
                    return glib::ControlFlow::Break;
                }
                gst::MessageView::Element(_) => {
                    if let Ok(missing) = gstreamer_pbutils::MissingPluginMessage::parse(message) {
                        let description = missing.description().to_string();
                        let mut held = player.inner.missing_plugins.borrow_mut();
                        if !held.contains(&description) {
                            held.push(description);
                        }
                    }
                }
                gst::MessageView::AsyncDone(_) => {
                    // The first point a seek is accepted: apply any rate the
                    // caller asked for before the pipeline was ready. Consume
                    // the retry before seeking: that successful seek emits
                    // another AsyncDone and must not trigger itself forever.
                    retry_pending_rate(&player.inner.rate_pending, || player.apply_rate());
                }
                _ => {}
            }
            glib::ControlFlow::Continue
        });
        match watch {
            Ok(watch) => {
                *self.inner.watch.borrow_mut() = Some(watch);
                true
            }
            Err(error) => {
                tracing::warn!(%error, "voice playback bus could not be watched");
                false
            }
        }
    }

    fn report_failure(&self, message: String) {
        let listeners = self.inner.failure_listeners.borrow().clone();
        if listeners.is_empty() {
            self.inner.announcer.announce(Class::Urgent, &message);
            let path = self.inner.path.borrow().clone();
            if !path.is_empty() {
                crate::media::open_externally(None, &path, &self.inner.announcer);
            }
            return;
        }
        for listener in listeners {
            listener(message.clone());
        }
    }
}

impl Drop for PlayerInner {
    fn drop(&mut self) {
        // The same teardown as `stop`, for an owner that never called it: a
        // pipeline left playing would go on speaking with nothing to stop it.
        self.watch.get_mut().take();
        if let Some(pipeline) = self.pipeline.get_mut().take() {
            let _ = pipeline.set_state(gst::State::Null);
        }
    }
}

fn retry_pending_rate(pending: &Cell<bool>, apply: impl FnOnce() -> bool) {
    if pending.replace(false) && !apply() {
        pending.set(true);
    }
}

/// A rate GStreamer will take in a seek. Zero, a negative rate or NaN is
/// refused by every seek, and a refused rate is retried on every later
/// `AsyncDone` — so it is replaced here, before it is stored, by the nearest
/// end of the ladder the keyboard steps through, or 1× when it is no number.
fn playable_rate(rate: f64) -> f64 {
    let (slowest, fastest) = (
        tg_core::settings::PLAYBACK_SPEEDS[0],
        tg_core::settings::PLAYBACK_SPEEDS[tg_core::settings::PLAYBACK_SPEEDS.len() - 1],
    );
    if rate.is_finite() && rate > 0.0 {
        rate.clamp(slowest, fastest)
    } else {
        1.0
    }
}

/// Where a relative seek lands, or `None` when it cannot be expressed.
///
/// A non-finite target is no position at all — cast straight to nanoseconds
/// it silently became the start — and a huge one saturated to `u64::MAX`,
/// which is `GST_CLOCK_TIME_NONE`. So the target is checked, kept inside the
/// stream when its length is known, and converted by the checked constructor.
fn seek_target(position: f64, seconds: f64, duration: Option<f64>) -> Option<gst::ClockTime> {
    let target = position + seconds;
    if !target.is_finite() {
        return None;
    }
    let end = duration
        .filter(|duration| duration.is_finite() && *duration > 0.0)
        .unwrap_or(f64::MAX);
    gst::ClockTime::try_from_seconds_f64(target.clamp(0.0, end)).ok()
}

fn build_playbin() -> Option<gst::Element> {
    let playbin = build_stable_playbin()?;
    // Make the filter compulsory. Without this flag playbin may bypass it,
    // which turns a 1.5× voice message higher-pitched as well as faster.
    playbin.set_property_from_str("flags", "audio+soft-volume+force-filters");
    if let Ok(scaletempo) = gst::ElementFactory::make("scaletempo").build() {
        // Spend a little more CPU matching adjacent speech windows than the
        // general-purpose defaults. Voice notes are short and intelligibility
        // matters more here than minimum latency.
        //
        // Tuning, not function: `set_property` panics on a property this
        // build lacks or types differently, and a panic here — on the key
        // press that plays a message — aborts the whole client. A filter
        // without one of them keeps its own default and still holds pitch.
        for (name, value) in [
            ("stride", 20u32.to_value()),
            ("overlap", 0.5f64.to_value()),
            ("search", 30u32.to_value()),
        ] {
            let settable = scaletempo.find_property(name).is_some_and(|spec| {
                spec.flags().contains(glib::ParamFlags::WRITABLE)
                    && !spec.flags().contains(glib::ParamFlags::CONSTRUCT_ONLY)
                    && value.type_().is_a(spec.value_type())
            });
            if settable {
                scaletempo.set_property_from_value(name, &value);
            } else {
                tracing::warn!(property = name, "scaletempo lacks a tuning property");
            }
        }
        playbin.set_property("audio-filter", &scaletempo);
    }
    if let Ok(fakesink) = gst::ElementFactory::make("fakesink").build() {
        playbin.set_property("video-sink", &fakesink);
    }
    Some(playbin)
}

/// `playbin3` in GStreamer 1.28.4 can abort the whole process in
/// `mq_slot_handle_stream_start` when short cue and voice pipelines overlap.
/// The mature playbin uses decodebin rather than decodebin3, supports the
/// same rate seeks and filters, and fails through the bus instead of an
/// assertion.
pub(crate) fn build_stable_playbin() -> Option<gst::Element> {
    ensure_gstreamer()
        .then(|| gst::ElementFactory::make("playbin").build().ok())
        .flatten()
}

// ---------------------------------------------------------------------------
// Recording
// ---------------------------------------------------------------------------

/// A finished recording, ready to be sent.
pub struct Recording {
    pub path: String,
    pub duration: i64,
    /// Telegram's packed 5-bit waveform.
    pub waveform: Vec<u8>,
}

/// Who hears that a recording failed (`Recorder::connect_failure`).
type RecorderFailure = Rc<RefCell<Option<Rc<dyn Fn()>>>>;

/// Records one Ogg Opus voice note.
///
/// Opus in Ogg is what Telegram voice notes are; anything else is accepted by
/// the server but shows up on other clients as a file attachment rather than
/// a playable voice message.
pub struct Recorder {
    pipeline: gst::Pipeline,
    path: PathBuf,
    started: std::time::Instant,
    levels: Rc<RefCell<Levels>>,
    /// Held for the life of the recording; see `finish` for why it is
    /// dropped before the end-of-stream is awaited.
    watch: Option<gst::bus::BusWatchGuard>,
    /// Set when the pipeline posts an error after it started: the source
    /// stopped (a device unplugged, the sound server restarted), so nothing
    /// is being recorded and no end of stream will ever be written.
    failed: Rc<Cell<bool>>,
    /// Told once, when that happens, so the failure is heard while the user
    /// would otherwise go on talking into nothing.
    on_failure: RecorderFailure,
    /// Set once `finish` has handed the file over. Until then a recorder
    /// that goes away — an early return, a closed chat, a panic — takes its
    /// file with it (see `Drop`).
    kept: bool,
}

impl Drop for Recorder {
    /// A recording of the user's voice is only ever kept on purpose. Without
    /// this a dropped recorder left its pipeline in `Playing`: GStreamer
    /// disposes it with a warning and leaks the elements, so the microphone
    /// could stay open, still writing a file nobody would send or delete.
    fn drop(&mut self) {
        self.watch.take();
        let _ = self.pipeline.set_state(gst::State::Null);
        if !self.kept {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

impl Recorder {
    /// Builds and starts a recorder. `Err` carries a sentence fit to be
    /// announced as-is.
    pub fn start(directory: &std::path::Path, audio: &Audio) -> Result<Recorder, String> {
        if !ensure_gstreamer() {
            return Err(t!("voice-recording-unavailable"));
        }
        // Owner-only: these are recordings of the user's own voice, and they
        // sit in the cache for a day after they are sent. The directory is
        // narrowed if an older version left it wider, not merely created
        // narrow: `filesink` writes each recording with the umask's mode,
        // and until `finish` restricts the finished file, the directory is
        // what keeps it from other users.
        tg_core::private_files::ensure_private_dir(directory)
            .map_err(|e| t!("voice-recording-folder-failed", error = e.to_string()))?;
        sweep_old_recordings(directory);
        let path = recording_path(directory);

        // The source is built separately from the rest of the chain so the
        // chosen microphone arrives as an element property rather than as a
        // device name pasted into a launch string, which would have to be
        // quoted correctly for every id a sound server can produce.
        let source = audio.source().map_or_else(
            || {
                gst::ElementFactory::make("autoaudiosrc")
                    .build()
                    .map_err(|e| {
                        tracing::warn!(error = %e, "no audio source element is installed");
                        t!("voice-no-recorder")
                    })
            },
            Ok,
        )?;
        Self::start_from(source, path)
    }

    /// Records from `source` into `path`: the chain behind the microphone.
    fn start_from(source: gst::Element, path: PathBuf) -> Result<Recorder, String> {
        let location = path.to_string_lossy().into_owned();
        let encoder = build_encoder(&location)?;
        let pipeline = gst::Pipeline::new();
        pipeline
            .add_many([&source, encoder.upcast_ref::<gst::Element>()])
            .and_then(|()| source.link(&encoder))
            .map_err(|e| {
                tracing::warn!(error = %e, "recording pipeline could not be linked");
                t!("voice-no-recorder")
            })?;

        let levels = Rc::new(RefCell::new(Levels::default()));
        let failed = Rc::new(Cell::new(false));
        let on_failure = RecorderFailure::default();
        let watch = pipeline.bus().and_then(|bus| {
            let levels = Rc::clone(&levels);
            let failed = Rc::clone(&failed);
            let on_failure = Rc::clone(&on_failure);
            bus.add_watch_local(move |_, message| {
                match message.view() {
                    gst::MessageView::Element(element) => {
                        if let Some(structure) = element.structure() {
                            levels.borrow_mut().take(structure);
                        }
                    }
                    // Consumed here, so `finish` would never see it: record
                    // it, and say it now rather than at the stop.
                    gst::MessageView::Error(error) => {
                        tracing::warn!(error = %error.error(), "the recording failed");
                        if !failed.replace(true) {
                            let handler = on_failure.borrow().clone();
                            if let Some(handler) = handler {
                                handler();
                            }
                        }
                        return glib::ControlFlow::Break;
                    }
                    _ => {}
                }
                glib::ControlFlow::Continue
            })
            // Not fatal: unwatched, the `level` messages wait on the bus,
            // and `finish` reads them all on its way to the end of stream.
            .inspect_err(|error| {
                tracing::warn!(%error, "recording bus could not be watched");
            })
            .ok()
        });

        // Built before it is started, so a start that fails part-way — with
        // some elements already past `Ready` and `filesink` having opened the
        // file — is torn down and its file removed by `Drop`.
        let recorder = Recorder {
            pipeline,
            path,
            started: std::time::Instant::now(),
            levels,
            watch,
            failed,
            on_failure,
            kept: false,
        };
        recorder
            .pipeline
            .set_state(gst::State::Playing)
            .map_err(|e| {
                tracing::warn!(error = %e, "recorder refused to start");
                t!("voice-microphone-failed")
            })?;
        Ok(recorder)
    }

    /// Finishes the file cleanly. Ogg needs its end-of-stream written before
    /// the file is closed — without it the file is truncated and other
    /// clients refuse to play it — so this sends EOS and waits for the muxer
    /// to acknowledge it.
    ///
    /// The level watch is dropped first, deliberately: a bus can be *either*
    /// watched or polled, and a watch swallows the very message this is
    /// waiting for. With the watch gone the wait is milliseconds. It runs on
    /// the calling thread — the main loop — so the timeout is what bounds
    /// it: a wedged encoder holds the window for at most that long, not for
    /// good.
    ///
    /// Only an acknowledged end-of-stream is a recording. An error, or no
    /// answer within the timeout, means the Ogg stream was never closed: the
    /// file is truncated, other clients will not play it, and it is thrown
    /// away rather than sent.
    ///
    /// The duration sent is the audio the encoder was given, summed from the
    /// `level` messages — including those still queued when the watch was
    /// dropped, which the wait reads on its way — rather than the time since
    /// `start`, which also counts the microphone's start-up and so can
    /// disagree with the file and its waveform. The wall clock stands in only
    /// if no level message arrived at all.
    pub fn finish(mut self) -> Result<Recording, String> {
        let elapsed = self.started.elapsed().as_secs_f64();
        self.watch.take();
        // A pipeline that has already failed writes no end of stream, and
        // waiting for one would only hold the window for the timeout.
        if self.failed.get() {
            return Err(t!("voice-recording-interrupted"));
        }
        self.pipeline.send_event(gst::event::Eos::new());
        let ended = self
            .pipeline
            .bus()
            .and_then(|bus| wait_for_end(&bus, &self.levels));
        let _ = self.pipeline.set_state(gst::State::Null);
        match ended.as_ref().map(|message| message.view()) {
            Some(gst::MessageView::Eos(_)) => {}
            Some(gst::MessageView::Error(error)) => {
                tracing::warn!(error = %error.error(), "the recording could not be finished");
                return Err(t!("voice-recording-incomplete"));
            }
            _ => {
                tracing::warn!("the recording's end of stream was not acknowledged in time");
                return Err(t!("voice-recording-incomplete"));
            }
        }

        let (waveform, duration) = {
            let levels = self.levels.borrow();
            (
                tg_core::waveform::pack(&levels.peaks),
                levels.recorded_seconds().unwrap_or(elapsed),
            )
        };
        // GStreamer's `filesink` has no mode property, so the recording is
        // created with the process umask (`0644` by default) and narrowed
        // here — the first moment the file is complete and closed.
        if let Err(e) = tg_core::private_files::restrict(&self.path) {
            tracing::warn!(error = %e, "could not restrict the recording's permissions");
        }
        let path = self.path.to_string_lossy().into_owned();
        match std::fs::metadata(&self.path) {
            Ok(meta) if meta.len() > 0 => {
                self.kept = true;
                Ok(Recording {
                    path,
                    duration: duration.round().max(1.0) as i64,
                    waveform,
                })
            }
            // `Drop` removes the empty file.
            _ => Err(t!("voice-nothing-recorded")),
        }
    }

    /// Runs `handler` once if the recording fails after it started, from the
    /// main loop. The recording is lost by then: the caller should throw it
    /// away (`cancel`) and say so.
    pub fn connect_failure(&self, handler: impl Fn() + 'static) {
        *self.on_failure.borrow_mut() = Some(Rc::new(handler));
    }

    /// Throws the recording away, file and all — which is what dropping an
    /// unfinished recorder does.
    pub fn cancel(self) {
        drop(self);
    }
}

/// Everything downstream of the microphone: the waveform tap, the Opus
/// encoder Telegram voice notes are made of, and the file.
///
/// `level` sits in the middle purely to gather the waveform other clients
/// draw; it passes the audio through untouched.
fn build_encoder(location: &str) -> Result<gst::Bin, String> {
    // Every element is built and linked here rather than parsed from a launch
    // string, so the file path arrives as a *property*. In a launch string a
    // `"` or a `\` in the cache directory closes the quoted `location` and
    // the rest of the path is parsed as pipeline syntax. That needs control of
    // this process's environment, which already implies code execution — so it
    // is hardening rather than a live bug — but the microphone source is built
    // separately for exactly this reason and the file was the one exception.
    let unavailable = |what: &'static str| {
        move |e: glib::BoolError| {
            tracing::warn!(element = what, error = %e, "recording pipeline could not be built");
            t!("voice-no-recorder")
        }
    };
    let convert = gst::ElementFactory::make("audioconvert")
        .build()
        .map_err(unavailable("audioconvert"))?;
    let resample = gst::ElementFactory::make("audioresample")
        .build()
        .map_err(unavailable("audioresample"))?;
    // Telegram voice notes are mono 48 kHz Opus.
    let caps = gst::ElementFactory::make("capsfilter")
        .property(
            "caps",
            gst::Caps::builder("audio/x-raw")
                .field("channels", 1i32)
                .field("rate", 48_000i32)
                .build(),
        )
        .build()
        .map_err(unavailable("capsfilter"))?;
    // `level` passes the audio through untouched; it is here only to gather
    // the waveform other clients draw.
    let level = gst::ElementFactory::make("level")
        .property("interval", 1_000_000_000u64 / LEVEL_HZ)
        .build()
        .map_err(unavailable("level"))?;
    let encoder = gst::ElementFactory::make("opusenc")
        .property("bitrate", 32_000i32)
        .build()
        .map_err(unavailable("opusenc"))?;
    let muxer = gst::ElementFactory::make("oggmux")
        .build()
        .map_err(unavailable("oggmux"))?;
    let sink = gst::ElementFactory::make("filesink")
        .property("location", location)
        .build()
        .map_err(unavailable("filesink"))?;

    let bin = gst::Bin::new();
    let chain = [&convert, &resample, &caps, &level, &encoder, &muxer, &sink];
    bin.add_many(chain).map_err(|e| {
        tracing::warn!(error = %e, "recording pipeline could not be assembled");
        t!("voice-no-recorder")
    })?;
    gst::Element::link_many(chain).map_err(|e| {
        tracing::warn!(error = %e, "recording pipeline could not be linked");
        t!("voice-no-recorder")
    })?;

    // The caller links the microphone to this bin, so the head of the chain
    // has to be reachable from outside it.
    let entry = convert
        .static_pad("sink")
        .ok_or_else(|| t!("voice-no-recorder"))?;
    let ghost = gst::GhostPad::with_target(&entry).map_err(|e| {
        tracing::warn!(error = %e, "recording pipeline has no input");
        t!("voice-no-recorder")
    })?;
    bin.add_pad(&ghost).map_err(|e| {
        tracing::warn!(error = %e, "recording pipeline input could not be exposed");
        t!("voice-no-recorder")
    })?;
    Ok(bin)
}

/// Converts the loudest channel's peak (dBFS, ≤ 0) into 0.0..=1.0.
///
/// `level` posts one value per channel as a `GValueArray`
/// (`G_TYPE_VALUE_ARRAY`), not a `GstValueList`: reading it as a list failed
/// on every message, and every recording went out with a flat waveform.
/// `GstValueArray` is accepted as well, the type GStreamer has been moving
/// such fields to.
fn peak_of(structure: &gst::StructureRef) -> Option<f64> {
    fn loudest_of<'a>(values: impl Iterator<Item = &'a glib::Value>) -> f64 {
        values
            .filter_map(|value| value.get::<f64>().ok())
            .fold(f64::NEG_INFINITY, f64::max)
    }
    let loudest = if let Ok(peaks) = structure.get::<&glib::ValueArray>("peak") {
        loudest_of(peaks.iter())
    } else {
        let peaks = structure.get::<gst::Array>("peak").ok()?;
        loudest_of(peaks.as_slice().iter().map(std::ops::Deref::deref))
    };
    if !loudest.is_finite() {
        return None;
    }
    // -60 dBFS is silence for speech; anything quieter is noise floor.
    Some(((loudest + 60.0) / 60.0).clamp(0.0, 1.0))
}

/// What the `level` element has reported of a recording so far.
#[derive(Default)]
struct Levels {
    /// One peak per interval, for the waveform.
    peaks: Vec<f64>,
    /// The audio those intervals covered, in nanoseconds, from each
    /// message's own `duration` — every interval, the silent ones included.
    recorded: u64,
}

impl Levels {
    /// Takes one element message; any that is not `level`'s is ignored.
    fn take(&mut self, structure: &gst::StructureRef) {
        if structure.name() != "level" {
            return;
        }
        if let Some(peak) = peak_of(structure) {
            self.peaks.push(peak);
        }
        if let Ok(duration) = structure.get::<u64>("duration") {
            self.recorded = self.recorded.saturating_add(duration);
        }
    }

    /// The recorded length, or `None` when no interval was reported.
    fn recorded_seconds(&self) -> Option<f64> {
        (self.recorded > 0).then(|| gst::ClockTime::from_nseconds(self.recorded).seconds_f64())
    }
}

/// How long `finish` waits for the muxer to acknowledge the end of stream.
const FINISH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// Pops `bus` until the end of stream or an error, or until
/// [`FINISH_TIMEOUT`] has passed, handing the `level` messages met on the way
/// to `levels`. Messages already queued are still read once the time is up,
/// so the last of the waveform is not lost to a slow final flush.
fn wait_for_end(bus: &gst::Bus, levels: &RefCell<Levels>) -> Option<gst::Message> {
    let deadline = std::time::Instant::now() + FINISH_TIMEOUT;
    loop {
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        let message = bus.timed_pop_filtered(
            gst::ClockTime::from_nseconds(u64::try_from(left.as_nanos()).unwrap_or(u64::MAX)),
            &[
                gst::MessageType::Eos,
                gst::MessageType::Error,
                gst::MessageType::Element,
            ],
        )?;
        match message.view() {
            gst::MessageView::Element(element) => {
                if let Some(structure) = element.structure() {
                    levels.borrow_mut().take(structure);
                }
            }
            _ => return Some(message),
        }
    }
}

/// Whether a cache entry is named the way [`recording_path`] names one, the
/// older `voice-<millis>.ogg` included. The sweep removes nothing else.
fn is_recording_name(name: &str) -> bool {
    name.starts_with("voice-") && name.ends_with(".ogg")
}

/// A path for a new recording that no other recording has.
///
/// The millisecond alone is not enough: a clock set back can repeat one,
/// and a clock before 1970 gives every recording the same zero. `filesink`
/// would then truncate a file TDLib may still be uploading, and the first
/// recorder's `Drop` would delete the second's. So the name also carries this
/// process and a count, and steps past anything already there.
fn recording_path(directory: &std::path::Path) -> PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    let process = std::process::id();
    loop {
        let count = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = directory.join(format!("voice-{millis}-{process}-{count}.ogg"));
        if std::fs::symlink_metadata(&path).is_err() {
            return path;
        }
    }
}

/// Where recordings are kept until TDLib has uploaded them. Deliberately the
/// cache directory and not a temporary file: TDLib uploads from the path
/// given to it, so the file has to outlive the send call.
pub fn recording_directory() -> PathBuf {
    glib::user_cache_dir().join("lingram").join("voice")
}

/// Sent recordings cannot be deleted straight away — TDLib may still be
/// uploading from the path — so yesterday's are cleared when the next one
/// starts. A day is well past any upload that is still going to succeed.
///
/// Only this module's own files go: regular files named as recordings are.
/// Anything else that ends up in the folder is not a recording to sweep.
fn sweep_old_recordings(directory: &std::path::Path) {
    const KEEP: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let ours = entry.file_name().to_str().is_some_and(is_recording_name)
            && entry.file_type().is_ok_and(|kind| kind.is_file());
        if !ours {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .is_ok_and(|modified| modified.elapsed().is_ok_and(|age| age > KEEP));
        if stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_core::private_files::Scratch;

    /// A received HLS manifest played through GStreamer must not fetch the
    /// segment it names. A loopback listener stands in for the sender's host.
    #[test]
    #[ignore = "initialises GStreamer; run deliberately"]
    fn a_manifest_inside_an_attachment_is_not_followed() {
        let _globals = crate::process_globals::lock();
        assert!(ensure_gstreamer(), "GStreamer is not available");
        for name in NETWORK_DEMUXERS {
            if let Some(feature) = gst::Registry::get().lookup_feature(name) {
                assert_eq!(
                    feature.rank(),
                    gst::Rank::NONE,
                    "{name} can still be autoplugged"
                );
            }
        }

        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("loopback listener");
        listener
            .set_nonblocking(true)
            .expect("non-blocking listener");
        let port = listener.local_addr().expect("listener address").port();
        let scratch = Scratch::new("hls");
        let fixture = scratch.join("manifest.mp3");
        std::fs::write(
            &fixture,
            format!(
                "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXTINF:1,\nhttp://127.0.0.1:{port}/leak.ts\n#EXT-X-ENDLIST\n"
            ),
        )
        .expect("manifest fixture");
        let playbin = build_stable_playbin().expect("playbin");
        let uri = glib::filename_to_uri(&fixture, None).expect("file URI");
        playbin.set_property("uri", uri.as_str());
        playbin.set_property_from_str("flags", "audio");
        let _ = playbin.set_state(gst::State::Paused);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let mut contacted = false;
        while std::time::Instant::now() < deadline && !contacted {
            contacted = listener.accept().is_ok();
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = playbin.set_state(gst::State::Null);
        assert!(
            !contacted,
            "GStreamer fetched the address a received file named"
        );
    }

    /// The recording chain really links, with a path that would have broken a
    /// launch string.
    ///
    /// `#[ignore]`d and holding `process_globals::lock` like the other
    /// diagnostics here: it initialises GStreamer, which is one per process.
    /// It builds and links elements only — no device is opened and the
    /// pipeline is never played — so it needs the plugins installed but no
    /// microphone.
    #[test]
    #[ignore = "initialises GStreamer; run deliberately"]
    fn the_recording_chain_links_with_a_path_a_launch_string_would_break() {
        let _globals = crate::process_globals::lock();
        assert!(ensure_gstreamer(), "GStreamer is not available");
        let hostile = r#"/tmp/lin gram" ! fakesink name=x \/voice.ogg"#;
        let bin = build_encoder(hostile).expect("the chain builds");
        assert!(
            bin.static_pad("sink").is_some(),
            "the microphone has nowhere to link to"
        );
        let sink = bin
            .by_name("filesink0")
            .or_else(|| {
                bin.iterate_elements()
                    .into_iter()
                    .flatten()
                    .find(|e| e.factory().is_some_and(|f| f.name() == "filesink"))
            })
            .expect("the file sink is in the bin");
        assert_eq!(
            sink.property::<Option<String>>("location").as_deref(),
            Some(hostile),
            "the path must survive verbatim as a property"
        );
    }

    #[test]
    fn successful_rate_retry_is_not_repeated_by_its_own_completion() {
        let pending = Cell::new(true);
        let attempts = Cell::new(0);

        retry_pending_rate(&pending, || {
            attempts.set(attempts.get() + 1);
            true
        });
        // A successful flushing seek emits AsyncDone. Handling that event
        // again must not issue a second seek.
        retry_pending_rate(&pending, || {
            attempts.set(attempts.get() + 1);
            true
        });

        assert_eq!(attempts.get(), 1);
        assert!(!pending.get());
    }

    #[test]
    fn refused_rate_retry_stays_pending_for_the_next_preroll_event() {
        let pending = Cell::new(true);
        retry_pending_rate(&pending, || false);
        assert!(pending.get());
    }

    #[test]
    fn stable_player_does_not_use_the_crashing_playbin3_backend() {
        let player = build_stable_playbin().expect("playbin is installed");
        assert_eq!(player.factory().expect("factory").name(), "playbin");
    }

    #[test]
    fn the_recording_chain_still_writes_a_playable_file_without_its_source() {
        // The microphone is now a separate element so the chosen device can
        // be set as a property rather than pasted into a launch string. This
        // proves the rest of the chain still links to an arbitrary source and
        // produces a non-empty Ogg — with a test tone, never the microphone.
        assert!(ensure_gstreamer(), "GStreamer is required for this test");
        let scratch = Scratch::new("encoder");
        let path = scratch.join("recording.ogg");
        let location = path.to_string_lossy().into_owned();

        let source = gst::ElementFactory::make("audiotestsrc")
            .property("num-buffers", 20i32)
            .build()
            .expect("audiotestsrc is installed");
        let encoder = build_encoder(&location).expect("the encoder chain builds");
        let pipeline = gst::Pipeline::new();
        pipeline
            .add_many([&source, encoder.upcast_ref::<gst::Element>()])
            .expect("elements are added");
        source.link(&encoder).expect("source links to the encoder");

        let bus = pipeline.bus().expect("pipeline bus");
        pipeline
            .set_state(gst::State::Playing)
            .expect("the recorder starts");
        let message = bus.timed_pop_filtered(
            gst::ClockTime::from_seconds(10),
            &[gst::MessageType::Eos, gst::MessageType::Error],
        );
        let _ = pipeline.set_state(gst::State::Null);

        match message.as_deref().map(gst::MessageRef::view) {
            Some(gst::MessageView::Error(error)) => panic!("recording failed: {}", error.error()),
            None => panic!("the recording never finished"),
            _ => {}
        }
        let written = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
        assert!(written > 0, "the recording is empty");
    }

    /// The waveform comes from the `level` element's own messages, read the
    /// way `peak_of` reads them. A test tone has a peak well above silence,
    /// so a reading of `None` here is a field that was never parsed — which
    /// is what sent every recording out with a flat waveform.
    #[test]
    fn a_real_level_message_yields_a_peak() {
        assert!(ensure_gstreamer(), "GStreamer is required for this test");
        let source = gst::ElementFactory::make("audiotestsrc")
            .property("num-buffers", 20i32)
            .build()
            .expect("audiotestsrc is installed");
        let level = gst::ElementFactory::make("level")
            .property("interval", 1_000_000_000u64 / LEVEL_HZ)
            .build()
            .expect("level is installed");
        let sink = gst::ElementFactory::make("fakesink")
            .property("sync", false)
            .build()
            .expect("fakesink is installed");
        let pipeline = gst::Pipeline::new();
        pipeline
            .add_many([&source, &level, &sink])
            .expect("elements are added");
        gst::Element::link_many([&source, &level, &sink]).expect("the chain links");

        let bus = pipeline.bus().expect("pipeline bus");
        pipeline
            .set_state(gst::State::Playing)
            .expect("the chain starts");
        let mut levels = Levels::default();
        while let Some(message) = bus.timed_pop_filtered(
            gst::ClockTime::from_seconds(10),
            &[
                gst::MessageType::Element,
                gst::MessageType::Eos,
                gst::MessageType::Error,
            ],
        ) {
            match message.view() {
                gst::MessageView::Element(element) => {
                    if let Some(structure) = element.structure().filter(|s| s.name() == "level") {
                        levels.take(structure);
                        break;
                    }
                }
                gst::MessageView::Error(error) => panic!("the tone failed: {}", error.error()),
                _ => break,
            }
        }
        let _ = pipeline.set_state(gst::State::Null);
        let peak = *levels
            .peaks
            .first()
            .expect("a level message carries a readable peak");
        assert!(peak > 0.0, "a test tone read as silence: {peak}");
        // The same message says how much audio it covered, which is what the
        // recording's duration is summed from.
        let seconds = levels
            .recorded_seconds()
            .expect("a level message carries its duration");
        assert!(
            seconds > 0.0 && seconds <= 0.1,
            "one 50 ms interval read as {seconds} s"
        );
    }

    /// A microphone that fails mid-recording (unplugged, the sound server
    /// restarted) posts its error after `start` has returned. That error
    /// must be heard when it happens, and stopping must not then wait for an
    /// end of stream the failed pipeline will never write.
    #[test]
    fn a_microphone_that_fails_mid_recording_is_reported_at_once() {
        assert!(ensure_gstreamer(), "GStreamer is required for this test");
        let scratch = Scratch::new("recorder-failure");
        let context = glib::MainContext::new();
        context
            .with_thread_default(|| {
                let source = gst::ElementFactory::make("audiotestsrc")
                    .property("is-live", true)
                    .build()
                    .expect("audiotestsrc is installed");
                let recorder = Recorder::start_from(source.clone(), scratch.join("voice-test.ogg"))
                    .expect("the recorder starts");
                let failed = Rc::new(Cell::new(0));
                recorder.connect_failure({
                    let failed = Rc::clone(&failed);
                    move || failed.set(failed.get() + 1)
                });
                // Waits on what is being waited for, with a deadline, so a
                // loaded machine is slower but never wrong.
                let settle_until = |unmet: &str, done: &dyn Fn() -> bool| {
                    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                    while !done() {
                        assert!(std::time::Instant::now() < deadline, "{unmet}");
                        if !context.iteration(false) {
                            std::thread::sleep(std::time::Duration::from_millis(1));
                        }
                    }
                };
                settle_until("the recording never started", &|| {
                    source.current_state() == gst::State::Playing
                });

                // What a lost device does: the source stops and says why.
                source.set_locked_state(true);
                let _ = source.set_state(gst::State::Null);
                let _ = source.post_message(
                    gst::message::Error::builder(gst::ResourceError::Read, "device lost")
                        .src(&source)
                        .build(),
                );
                settle_until("the failure was not reported when it happened", &|| {
                    failed.get() >= 1
                });
                while context.iteration(false) {}
                assert_eq!(failed.get(), 1, "the failure was reported more than once");

                let started = std::time::Instant::now();
                let result = recorder.finish();
                assert!(
                    started.elapsed() < std::time::Duration::from_secs(1),
                    "stopping waited for an end of stream that cannot come"
                );
                assert_eq!(result.err(), Some(t!("voice-recording-interrupted")));
                assert_eq!(failed.get(), 1, "stopping reported the failure again");
            })
            .expect("thread-default test context");
    }

    #[test]
    fn a_recording_path_is_new_and_only_recordings_are_swept() {
        let directory = Scratch::new("voice-names");
        let first = recording_path(&directory);
        std::fs::write(&first, b"x").expect("first recording");
        let second = recording_path(&directory);

        assert_ne!(first, second, "two recordings share a file");
        for path in [&first, &second] {
            let name = path.file_name().and_then(|name| name.to_str()).unwrap();
            assert!(is_recording_name(name), "{name} would never be swept");
        }
        // The older name, from before the process and count were added.
        assert!(is_recording_name("voice-1730000000000.ogg"));
        assert!(!is_recording_name("upload.part"));
        assert!(!is_recording_name("voice-notes.txt"));
        assert!(!is_recording_name("other.ogg"));
    }

    #[test]
    fn unplayable_rates_are_replaced_before_they_reach_a_seek() {
        assert_eq!(playable_rate(1.5), 1.5);
        assert_eq!(playable_rate(0.0), 1.0);
        assert_eq!(playable_rate(-2.0), 1.0);
        assert_eq!(playable_rate(f64::NAN), 1.0);
        assert_eq!(playable_rate(f64::INFINITY), 1.0);
        assert_eq!(playable_rate(0.01), 0.25);
        assert_eq!(playable_rate(9.0), 2.0);
    }

    #[test]
    fn a_seek_target_stays_inside_the_stream() {
        let seconds = |target: Option<gst::ClockTime>| target.map(gst::ClockTime::seconds);
        assert_eq!(seconds(seek_target(10.0, 5.0, Some(60.0))), Some(15));
        assert_eq!(seconds(seek_target(3.0, -5.0, Some(60.0))), Some(0));
        assert_eq!(seconds(seek_target(58.0, 300.0, Some(60.0))), Some(60));
        assert_eq!(seek_target(f64::NAN, 5.0, Some(60.0)), None);
        assert_eq!(seek_target(10.0, f64::INFINITY, None), None);
        // A target past what a clock time can hold, with no known length to
        // clamp it to, is no seek at all — it used to saturate into
        // `CLOCK_TIME_NONE`.
        assert_eq!(seek_target(0.0, 1e300, None), None);
    }

    #[test]
    fn voice_player_installs_a_tuned_pitch_preserving_filter() {
        let player = build_playbin().expect("voice playbin is available");
        let filter = player
            .property::<Option<gst::Element>>("audio-filter")
            .expect("scaletempo is installed");
        assert_eq!(filter.factory().expect("factory").name(), "scaletempo");
        assert_eq!(filter.property::<u32>("stride"), 20);
        assert_eq!(filter.property::<f64>("overlap"), 0.5);
        assert_eq!(filter.property::<u32>("search"), 30);
    }
}
