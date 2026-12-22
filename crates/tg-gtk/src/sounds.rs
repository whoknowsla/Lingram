//! In-app sound cues for sent and received messages.
//!
//! The rule: play only while the window is active, and skip the cue for
//! muted chats. The audio is embedded so a release artifact needs no asset
//! directory; for where it comes from and its licence, see
//! `assets/sounds/README.md`.
//!
//! A sound is a cue, never a substitute for speech — every event that plays
//! one is also announced or readable on the row, because a sound alone is
//! not enough for someone using a screen reader.

use std::cell::RefCell;
use std::num::NonZeroU32;
use std::rc::Rc;
use std::sync::OnceLock;

use gstreamer as gst;
use gstreamer::prelude::*;
use gtk::glib;

const SENT: &[u8] = include_bytes!("../../../assets/sounds/sent.mp3");
const RECEIVED: &[u8] = include_bytes!("../../../assets/sounds/received.mp3");
const VOIP_INCOMING: &[u8] = include_bytes!("../../../assets/sounds/voip_incoming.mp3");
const VOIP_RINGBACK: &[u8] = include_bytes!("../../../assets/sounds/voip_ringback.mp3");
const VOIP_CONNECTING: &[u8] = include_bytes!("../../../assets/sounds/voip_connecting.mp3");
const VOIP_BUSY: &[u8] = include_bytes!("../../../assets/sounds/voip_busy.mp3");
const VOIP_END: &[u8] = include_bytes!("../../../assets/sounds/voip_end.mp3");
const VOIP_FAILED: &[u8] = include_bytes!("../../../assets/sounds/voip_failed.mp3");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Sent,
    Received,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallEffect {
    Incoming,
    Ringback,
    Connecting,
    Busy,
    End,
    Failed,
}

/// Every embedded sound, so each one's data URI is encoded once.
#[derive(Debug, Clone, Copy)]
enum Cue {
    Sent,
    Received,
    VoipIncoming,
    VoipRingback,
    VoipConnecting,
    VoipBusy,
    VoipEnd,
    VoipFailed,
}

impl Cue {
    fn bytes(self) -> &'static [u8] {
        match self {
            Cue::Sent => SENT,
            Cue::Received => RECEIVED,
            Cue::VoipIncoming => VOIP_INCOMING,
            Cue::VoipRingback => VOIP_RINGBACK,
            Cue::VoipConnecting => VOIP_CONNECTING,
            Cue::VoipBusy => VOIP_BUSY,
            Cue::VoipEnd => VOIP_END,
            Cue::VoipFailed => VOIP_FAILED,
        }
    }

    /// The cue as a `data:` URI. The audio never changes, so it is encoded
    /// the first time it is played rather than every time.
    ///
    /// Each cue's cache is its own, named in its own arm of a match the
    /// compiler holds complete: a new cue does not build without one. An
    /// array indexed by the variant had to be resized by hand, and when it
    /// was not, still built — and panicked the first time the cue played.
    fn uri(self) -> &'static str {
        macro_rules! encoded_once {
            () => {{
                static URI: OnceLock<String> = OnceLock::new();
                &URI
            }};
        }
        let cache: &'static OnceLock<String> = match self {
            Cue::Sent => encoded_once!(),
            Cue::Received => encoded_once!(),
            Cue::VoipIncoming => encoded_once!(),
            Cue::VoipRingback => encoded_once!(),
            Cue::VoipConnecting => encoded_once!(),
            Cue::VoipBusy => encoded_once!(),
            Cue::VoipEnd => encoded_once!(),
            Cue::VoipFailed => encoded_once!(),
        };
        cache.get_or_init(|| sound_data_uri(self.bytes()))
    }
}

/// Plays short cues, keeping the stream alive until it finishes.
#[derive(Clone)]
pub struct Sounds {
    playing: Rc<RefCell<Option<SoundStream>>>,
    enabled: Rc<std::cell::Cell<bool>>,
    audio: crate::audio::Audio,
}

struct SoundStream {
    pipeline: gst::Element,
    watch: Option<gst::bus::BusWatchGuard>,
}

impl Drop for SoundStream {
    fn drop(&mut self) {
        self.watch.take();
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

impl SoundStream {
    /// Builds a cue's pipeline and starts it, or says why not.
    ///
    /// The guard exists before anything can fail, so every way out — a bus
    /// that could not be watched, a start refused part-way through, with
    /// some elements already in `Ready` or `Paused` — puts the pipeline back
    /// to `Null` before it is dropped. GStreamer otherwise disposes it with a
    /// critical warning and the decoder and sink it held leak.
    ///
    /// `repetitions` is how many times the cue plays in all — once, four
    /// times — or `None` for over and over until stopped. Never zero: a cue
    /// is started to be heard.
    fn start(
        audio: &crate::audio::Audio,
        cue: Cue,
        repetitions: Option<NonZeroU32>,
    ) -> Option<Self> {
        let pipeline = crate::voice::build_stable_playbin()?;
        let mut stream = SoundStream {
            pipeline: pipeline.clone(),
            watch: None,
        };
        // GStreamer's core data-URI source lets the cues remain embedded in
        // the binary without routing them through GtkMediaFile/playbin3.
        pipeline.set_property("uri", cue.uri());
        audio.apply_to_playbin(&pipeline);
        if let Ok(fakesink) = gst::ElementFactory::make("fakesink").build() {
            pipeline.set_property("video-sink", &fakesink);
        }
        // Without a bus nothing would ever see the end of the cue: it would
        // neither loop nor let go of its decoder and sink. Not started, then.
        let Some(bus) = pipeline.bus() else {
            tracing::warn!(?cue, "sound cue pipeline has no bus");
            return None;
        };
        let remaining = Rc::new(std::cell::Cell::new(repetitions.map(NonZeroU32::get)));
        let watch = bus.add_watch_local({
            let pipeline = pipeline.clone();
            move |_, message| match message.view() {
                gst::MessageView::Eos(_) => {
                    let repeat = match remaining.get() {
                        None => true,
                        Some(left) if left > 1 => {
                            remaining.set(Some(left - 1));
                            true
                        }
                        Some(_) => false,
                    };
                    if !repeat {
                        let _ = pipeline.set_state(gst::State::Null);
                        return glib::ControlFlow::Break;
                    }
                    match pipeline.seek_simple(
                        gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT,
                        gst::ClockTime::ZERO,
                    ) {
                        Ok(()) => glib::ControlFlow::Continue,
                        // A ringtone meant to loop until answered stops here
                        // instead: worth a trace, or it is just "the ringing
                        // stopped early".
                        Err(error) => {
                            tracing::warn!(%error, ?cue, "sound cue could not start over");
                            let _ = pipeline.set_state(gst::State::Null);
                            glib::ControlFlow::Break
                        }
                    }
                }
                gst::MessageView::Error(error) => {
                    tracing::warn!(error = %error.error(), ?cue, "sound cue playback failed");
                    let _ = pipeline.set_state(gst::State::Null);
                    glib::ControlFlow::Break
                }
                _ => glib::ControlFlow::Continue,
            }
        });
        stream.watch = Some(watch.ok()?);
        if stream.pipeline.set_state(gst::State::Playing).is_err() {
            tracing::warn!(?cue, "sound cue pipeline refused to start");
            return None;
        }
        Some(stream)
    }
}

impl Sounds {
    pub fn new(prefs: &crate::prefs::Prefs, audio: &crate::audio::Audio) -> Self {
        let enabled = Rc::new(std::cell::Cell::new(true));
        let follower = Rc::clone(&enabled);
        prefs.connect_changed(move |settings| follower.set(settings.sound_cues));
        Sounds {
            playing: Rc::new(RefCell::new(None)),
            enabled,
            audio: audio.clone(),
        }
    }

    pub fn play(&self, effect: Effect) {
        if !self.enabled.get() {
            return;
        }
        let cue = match effect {
            Effect::Sent => Cue::Sent,
            Effect::Received => Cue::Received,
        };
        if let Some(stream) = SoundStream::start(&self.audio, cue, Some(NonZeroU32::MIN)) {
            // The cue it replaces is stopped after the cell is let go: its
            // `Drop` is a synchronous GStreamer state change, and nothing
            // should run inside this borrow that could reach the cell again.
            let previous = self.playing.replace(Some(stream));
            drop(previous);
        }
    }
}

/// The private-call sound channel. It is separate from message cues so an
/// incoming ringtone cannot be cut off by an unrelated sent-message sound.
#[derive(Clone)]
pub struct CallSounds {
    playing: Rc<RefCell<Option<SoundStream>>>,
    audio: crate::audio::Audio,
}

impl CallSounds {
    pub fn new(audio: &crate::audio::Audio) -> Self {
        CallSounds {
            playing: Rc::new(RefCell::new(None)),
            audio: audio.clone(),
        }
    }

    pub fn play(&self, effect: CallEffect) {
        const ONCE: Option<NonZeroU32> = Some(NonZeroU32::MIN);
        const BUSY_TONES: Option<NonZeroU32> = NonZeroU32::new(4);
        let (cue, repetitions) = match effect {
            CallEffect::Incoming => (Cue::VoipIncoming, None),
            CallEffect::Ringback => (Cue::VoipRingback, None),
            CallEffect::Connecting => (Cue::VoipConnecting, ONCE),
            CallEffect::Busy => (Cue::VoipBusy, BUSY_TONES),
            CallEffect::End => (Cue::VoipEnd, ONCE),
            CallEffect::Failed => (Cue::VoipFailed, ONCE),
        };
        self.stop();
        if let Some(stream) = SoundStream::start(&self.audio, cue, repetitions) {
            *self.playing.borrow_mut() = Some(stream);
        }
    }

    pub fn stop(&self) {
        // Taken out of the cell before it is stopped, as in `Sounds::play`:
        // `borrow_mut().take()` stopped it with the borrow still held.
        let stopped = self.playing.take();
        drop(stopped);
    }
}

fn sound_data_uri(bytes: &[u8]) -> String {
    format!(
        "data:audio/mpeg;base64,{}",
        tg_core::waveform::base64(bytes)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Cue; 8] = [
        Cue::Sent,
        Cue::Received,
        Cue::VoipIncoming,
        Cue::VoipRingback,
        Cue::VoipConnecting,
        Cue::VoipBusy,
        Cue::VoipEnd,
        Cue::VoipFailed,
    ];

    /// The pointer check pins the memoisation on purpose: a cue plays on
    /// every message sent and received, and re-encoding its sound each time
    /// was the cost the cache removed.
    #[test]
    fn each_cue_keeps_its_own_cached_uri() {
        for cue in ALL {
            assert_eq!(cue.uri(), sound_data_uri(cue.bytes()), "{cue:?}");
            // The same allocation the second time: encoded once.
            assert!(std::ptr::eq(cue.uri(), cue.uri()));
        }
        assert_ne!(Cue::Sent.uri(), Cue::Received.uri());
    }

    #[test]
    fn all_embedded_cues_decode_with_the_stable_backend() {
        for cue in ALL {
            let name = format!("{cue:?}");
            let pipeline = crate::voice::build_stable_playbin().expect("playbin is installed");
            pipeline.set_property("uri", cue.uri());
            let sink = gst::ElementFactory::make("fakesink")
                .build()
                .expect("fakesink is installed");
            pipeline.set_property("audio-sink", &sink);
            pipeline.set_property("video-sink", &sink);

            let bus = pipeline.bus().expect("playbin bus");
            pipeline
                .set_state(gst::State::Playing)
                .expect("cue pipeline starts");
            let message = bus
                .timed_pop_filtered(
                    gst::ClockTime::from_seconds(5),
                    &[gst::MessageType::Eos, gst::MessageType::Error],
                )
                .expect("cue reaches EOS");
            let _ = pipeline.set_state(gst::State::Null);

            if let gst::MessageView::Error(error) = message.view() {
                panic!("{name} cue failed to decode: {}", error.error());
            }
        }
    }
}
