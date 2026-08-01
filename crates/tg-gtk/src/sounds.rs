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

use gtk::prelude::*;

const SENT: &[u8] = include_bytes!("../../../assets/sounds/sent.mp3");
const RECEIVED: &[u8] = include_bytes!("../../../assets/sounds/received.mp3");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effect {
    Sent,
    Received,
}

/// Plays short cues, keeping each stream alive until it finishes.
#[derive(Clone)]
pub struct Sounds {
    playing: Rc<RefCell<Vec<gtk::MediaFile>>>,
    enabled: Rc<std::cell::Cell<bool>>,
}

impl Sounds {
    pub fn new(prefs: &crate::prefs::Prefs) -> Self {
        let enabled = Rc::new(std::cell::Cell::new(true));
        let follower = Rc::clone(&enabled);
        prefs.connect_changed(move |settings| follower.set(settings.sound_cues));
        Sounds {
            playing: Rc::new(RefCell::new(Vec::new())),
            enabled,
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
        let stream = gtk::gio::MemoryInputStream::from_bytes(&glib::Bytes::from_static(bytes));
        let media = gtk::MediaFile::for_input_stream(&stream);

        // Media playback needs a GStreamer backend; without one the file
        // reports an error and we simply stay silent.
        if media.error().is_some() {
            return;
        }

        // Drop finished streams, and keep this one alive until it ends.
        self.playing
            .borrow_mut()
            .retain(|m| m.is_playing() || !m.is_ended());
        let playing = Rc::clone(&self.playing);
        media.connect_ended_notify(move |media| {
            if media.is_ended() {
                playing.borrow_mut().retain(|m| m != media);
            }
        });
        media.play();
        self.playing.borrow_mut().push(media);
    }
}
