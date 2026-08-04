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
        let bytes = match effect {
            Effect::Sent => SENT,
            Effect::Received => RECEIVED,
        };
        let Some(pipeline) = crate::voice::build_stable_playbin() else {
            return;
        };
        // GStreamer's core data-URI source lets the cues remain embedded in
        // the binary without routing them through GtkMediaFile/playbin3.
        let uri = sound_data_uri(bytes);
        pipeline.set_property("uri", uri.as_str());
        self.audio.apply_to_playbin(&pipeline);
        if let Ok(fakesink) = gst::ElementFactory::make("fakesink").build() {
            pipeline.set_property("video-sink", &fakesink);
        }

        let watch = pipeline.bus().map(|bus| {
            let pipeline = pipeline.clone();
            bus.add_watch_local(move |_, message| match message.view() {
                gst::MessageView::Eos(_) => {
                    let _ = pipeline.set_state(gst::State::Null);
                    glib::ControlFlow::Break
                }
                gst::MessageView::Error(error) => {
                    tracing::warn!(error = %error.error(), "sound cue playback failed");
                    let _ = pipeline.set_state(gst::State::Null);
                    glib::ControlFlow::Break
                }
                _ => glib::ControlFlow::Continue,
            })
        });
        let Ok(watch) = watch.transpose() else {
            return;
        };
        if pipeline.set_state(gst::State::Playing).is_err() {
            tracing::warn!("sound cue pipeline refused to start");
            return;
        }
        *self.playing.borrow_mut() = Some(SoundStream { pipeline, watch });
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
        let (bytes, repetitions) = match effect {
            CallEffect::Incoming => (VOIP_INCOMING, None),
            CallEffect::Ringback => (VOIP_RINGBACK, None),
            CallEffect::Connecting => (VOIP_CONNECTING, Some(1)),
            CallEffect::Busy => (VOIP_BUSY, Some(4)),
            CallEffect::End => (VOIP_END, Some(1)),
            CallEffect::Failed => (VOIP_FAILED, Some(1)),
        };
        self.stop();
        let Some(pipeline) = crate::voice::build_stable_playbin() else {
            return;
        };
        let uri = sound_data_uri(bytes);
        pipeline.set_property("uri", uri.as_str());
        self.audio.apply_to_playbin(&pipeline);
        if let Ok(fakesink) = gst::ElementFactory::make("fakesink").build() {
            pipeline.set_property("video-sink", &fakesink);
        }
        let remaining = Rc::new(std::cell::Cell::new(repetitions));
        let watch = pipeline.bus().map(|bus| {
            let pipeline = pipeline.clone();
            let remaining = Rc::clone(&remaining);
            bus.add_watch_local(move |_, message| match message.view() {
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
                    tracing::warn!(error = %error.error(), "call sound playback failed");
                    let _ = pipeline.set_state(gst::State::Null);
                    glib::ControlFlow::Break
                }
                _ => glib::ControlFlow::Continue,
            })
        });
        let Ok(watch) = watch.transpose() else {
            return;
        };
        if pipeline.set_state(gst::State::Playing).is_err() {
            tracing::warn!("call sound pipeline refused to start");
            return;
        }
        *self.playing.borrow_mut() = Some(SoundStream { pipeline, watch });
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

    #[test]
    fn all_embedded_cues_decode_with_the_stable_backend() {
        for (name, bytes) in [
            ("sent", SENT),
            ("received", RECEIVED),
            ("incoming", VOIP_INCOMING),
            ("ringback", VOIP_RINGBACK),
            ("connecting", VOIP_CONNECTING),
            ("busy", VOIP_BUSY),
            ("end", VOIP_END),
            ("failed", VOIP_FAILED),
        ] {
            let pipeline = crate::voice::build_stable_playbin().expect("playbin is installed");
            pipeline.set_property("uri", sound_data_uri(bytes));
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
