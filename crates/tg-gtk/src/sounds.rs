//! In-app sound cues for sent and received messages.
//!
//! Unigram's rule (`DialogViewModel.PlaySound`, `Common/SoundEffects.cs`):
//! play only while the window is active, and skip the cue for muted chats.
//! The audio itself is Unigram's (see `assets/sounds/README.md`); it is
//! embedded so a release artifact needs no asset directory.
//!
//! A sound is a cue, never a substitute for speech — every event that plays
//! one is also announced or readable on the row (design-lessons.md: "sound as
//! the only new-message cue is insufficient for AT").

use std::cell::RefCell;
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
    const COUNT: usize = 8;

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
    fn uri(self) -> &'static str {
        static URIS: [OnceLock<String>; Cue::COUNT] = [const { OnceLock::new() }; Cue::COUNT];
        URIS[self as usize].get_or_init(|| sound_data_uri(self.bytes()))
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
    /// `repetitions` is how many times the cue plays: `None` until stopped.
    fn start(audio: &crate::audio::Audio, cue: Cue, repetitions: Option<u32>) -> Option<Self> {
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
        if let Some(bus) = pipeline.bus() {
            let remaining = Rc::new(std::cell::Cell::new(repetitions));
            let pipeline = pipeline.clone();
            let watch = bus.add_watch_local(move |_, message| match message.view() {
                gst::MessageView::Eos(_) => {
                    let repeat = match remaining.get() {
                        None => true,
                        Some(left) if left > 1 => {
                            remaining.set(Some(left - 1));
                            true
                        }
                        Some(_) => false,
                    };
                    if repeat
                        && pipeline
                            .seek_simple(
                                gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT,
                                gst::ClockTime::ZERO,
                            )
                            .is_ok()
                    {
                        glib::ControlFlow::Continue
                    } else {
                        let _ = pipeline.set_state(gst::State::Null);
                        glib::ControlFlow::Break
                    }
                }
                gst::MessageView::Error(error) => {
                    tracing::warn!(error = %error.error(), ?cue, "sound cue playback failed");
                    let _ = pipeline.set_state(gst::State::Null);
                    glib::ControlFlow::Break
                }
                _ => glib::ControlFlow::Continue,
            });
            stream.watch = Some(watch.ok()?);
        }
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
        if let Some(stream) = SoundStream::start(&self.audio, cue, Some(1)) {
            *self.playing.borrow_mut() = Some(stream);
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
        let (cue, repetitions) = match effect {
            CallEffect::Incoming => (Cue::VoipIncoming, None),
            CallEffect::Ringback => (Cue::VoipRingback, None),
            CallEffect::Connecting => (Cue::VoipConnecting, Some(1)),
            CallEffect::Busy => (Cue::VoipBusy, Some(4)),
            CallEffect::End => (Cue::VoipEnd, Some(1)),
            CallEffect::Failed => (Cue::VoipFailed, Some(1)),
        };
        self.stop();
        if let Some(stream) = SoundStream::start(&self.audio, cue, repetitions) {
            *self.playing.borrow_mut() = Some(stream);
        }
    }

    pub fn stop(&self) {
        self.playing.borrow_mut().take();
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

    const ALL: [Cue; Cue::COUNT] = [
        Cue::Sent,
        Cue::Received,
        Cue::VoipIncoming,
        Cue::VoipRingback,
        Cue::VoipConnecting,
        Cue::VoipBusy,
        Cue::VoipEnd,
        Cue::VoipFailed,
    ];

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
