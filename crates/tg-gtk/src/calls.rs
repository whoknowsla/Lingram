//! One-to-one call coordinator and accessible call window.
//!
//! The lifecycle: one active private call, a separate incoming/outgoing
//! window, TDLib signaling bridged to tgcalls, and distinct sounds for
//! ringing/connecting/busy/end/failure. Screen sharing is deliberately
//! absent.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::gio;
use tg_core::call::{CallOffer, CameraState};
use tg_core::events::{EventFilter, SemanticEvent};
use tg_core::settings::DevicePreference;
use tg_core::shortcuts::{Chord, Command, Keymap};
use tg_core::types::{Call, CallDiscardReason, CallId, CallState, Chat, UserId};
use tg_core::Session;
use tg_i18n::t;

use crate::announcer::{Announcer, Class};
use crate::busy::BusyBroadcast;
use crate::call_native::{
    next_devices, ConnectionState, Control, DeviceInventory, DeviceKind, Engine, MediaDevice,
    NativeEvent, NativeLibrary, VideoFrame,
};
use crate::focus;
use crate::prefs::Prefs;
use crate::sounds::{CallEffect, CallSounds};

pub struct Coordinator {
    inner: Rc<Inner>,
}

struct Inner {
    application: adw::Application,
    parent: gtk::Window,
    session: Arc<Session>,
    announcer: Announcer,
    prefs: Prefs,
    /// The application's devices, which a running call follows
    /// ([`Coordinator::follow_audio_devices`]). Held here rather than by the
    /// listener registered on it: `Audio` keeps its listeners, so a listener
    /// holding the `Audio` would be a cycle.
    audio: crate::audio::Audio,
    native: Result<NativeLibrary, String>,
    sounds: CallSounds,
    active: RefCell<Option<ActiveCall>>,
    /// Mirror of `active.is_some()`, kept so a change can be reported once
    /// rather than on every update that touches the call.
    busy: BusyBroadcast,
    /// Numbers each outgoing attempt (`ActiveCall::attempt`), so the answer
    /// to its `createCall` acts on that attempt and nothing else: by the time
    /// it arrives the user may have hung up, or be calling someone — or the
    /// same person — again.
    outgoing_attempts: Cell<u64>,
    /// Calls this client created for an attempt that was over by the time
    /// they existed, and is taking back. Their updates must never be taken
    /// for the call in hand; the entry goes with their terminal update.
    abandoned_calls: RefCell<std::collections::HashSet<CallId>>,
    /// Whether a video frame is being converted for the local and remote
    /// picture, in that order. A frame that arrives meanwhile is skipped.
    converting: [Cell<bool>; 2],
    window: RefCell<Option<CallWindow>>,
    events_task: RefCell<Option<glib::JoinHandle<()>>>,
    /// Whether the native-engine drain timer is currently installed.
    polling: Cell<bool>,
    /// The engine has been told to be stuck once; said again only after it
    /// answered in between.
    stall_said: Cell<bool>,
}

/// What the answer to an outgoing attempt's `createCall` arrives to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Attempt {
    /// The attempt is the call in hand and still wanted.
    Current,
    /// The attempt is in hand, but the user hung up before it had a call.
    Canceled,
    /// Something else is in hand, or nothing is.
    Over,
}

/// Which picture a video frame is for.
#[derive(Debug, Clone, Copy)]
enum VideoSlot {
    Local = 0,
    Remote = 1,
}

struct ActiveCall {
    id: CallId,
    /// The outgoing attempt this call was started as here, or 0 for a call
    /// TDLib brought (an incoming one).
    attempt: u64,
    user_id: UserId,
    is_outgoing: bool,
    is_video: bool,
    muted: bool,
    /// This side's camera: the request the engine is handed, and the state
    /// it last confirmed, which is what the button says.
    camera_state: CameraState,
    microphone: DevicePreference,
    speaker: DevicePreference,
    camera: DevicePreference,
    /// The user chose this call's microphone or speaker in the call window.
    /// That choice is for this call alone, and it holds against Settings for
    /// the rest of the call: a device that comes or goes, or a headset that
    /// changes profile when it is opened, must not move the call back to the
    /// Settings device while the window still names the one chosen.
    microphone_chosen_here: bool,
    speaker_chosen_here: bool,
    /// What the engine was last handed, as opposed to what the user asked
    /// for. A preference is a name; this is the device behind it, and the two
    /// stop agreeing the moment hardware comes or goes mid-call.
    applied_microphone: Option<MediaDevice>,
    applied_speaker: Option<MediaDevice>,
    engine: Option<Engine>,
    last_signal: u64,
    connected_at: Option<Instant>,
    terminal: bool,
    /// Accept or Decline has already been chosen for this call here. TDLib's
    /// answer takes a moment, and until it lands the call still reads as
    /// ringing (`tg_core::call::awaits_answer`).
    answered: bool,
    /// What the other side last said about its own streams. `None` until the
    /// peer has reported anything, so the window claims nothing it was not
    /// told.
    remote_microphone_muted: Option<bool>,
    remote_camera_on: Option<bool>,
}

impl ActiveCall {
    /// A call TDLib has already named. `pending` is the same call before it
    /// has one, so only the server-owned fields differ.
    fn new(call: &Call, prefs: &Prefs) -> Self {
        Self {
            id: call.id,
            is_outgoing: call.is_outgoing,
            ..Self::pending(call.user_id, call.is_video, prefs)
        }
    }

    /// An outgoing call whose id has not come back yet.
    fn pending(user_id: UserId, is_video: bool, prefs: &Prefs) -> Self {
        let settings = prefs.get();
        Self {
            id: 0,
            attempt: 0,
            user_id,
            is_outgoing: true,
            is_video,
            muted: false,
            camera_state: CameraState::new(is_video),
            microphone: settings.audio_input,
            speaker: settings.audio_output,
            camera: settings.call_camera,
            microphone_chosen_here: false,
            speaker_chosen_here: false,
            applied_microphone: None,
            applied_speaker: None,
            engine: None,
            last_signal: 0,
            connected_at: None,
            terminal: false,
            answered: false,
            remote_microphone_muted: None,
            remote_camera_on: None,
        }
    }
}

impl Coordinator {
    pub fn new(
        application: &adw::Application,
        parent: &gtk::Window,
        session: &Arc<Session>,
        announcer: &Announcer,
        prefs: &Prefs,
        audio: &crate::audio::Audio,
    ) -> Rc<Self> {
        let native = NativeLibrary::load();
        if let Err(error) = &native {
            tracing::warn!(error, "private calls unavailable");
        }
        let coordinator = Rc::new(Self {
            inner: Rc::new(Inner {
                application: application.clone(),
                parent: parent.clone(),
                session: Arc::clone(session),
                announcer: announcer.clone(),
                prefs: prefs.clone(),
                audio: audio.clone(),
                native,
                sounds: CallSounds::new(audio),
                active: RefCell::new(None),
                busy: BusyBroadcast::default(),
                outgoing_attempts: Cell::new(0),
                abandoned_calls: RefCell::new(std::collections::HashSet::new()),
                converting: [Cell::new(false), Cell::new(false)],
                window: RefCell::new(None),
                events_task: RefCell::new(None),
                polling: Cell::new(false),
                stall_said: Cell::new(false),
            }),
        });
        coordinator.subscribe();
        coordinator.follow_audio_devices();
        coordinator
    }

    /// Stops native media and callback polling before application-wide TDLib
    /// and runtime teardown begins.
    pub fn shutdown(&self) {
        if let Some(task) = self.inner.events_task.borrow_mut().take() {
            task.abort();
        }
        self.inner.sounds.stop();
        let active = self.inner.active.borrow_mut().take();
        drop(active);
        self.notify_busy();
        // Out of the cell before closing: close-request comes back in here.
        let window = self.inner.window.borrow_mut().take();
        if let Some(window) = window {
            window.window.close();
        }
    }

    /// Keeps a call on the device the application is set to, for as long as
    /// the call lasts.
    ///
    /// A call is the one thing here that holds a device open for minutes at a
    /// time, so it is the one thing that cannot resolve its devices once and
    /// assume they stay true: the user may pick another speaker in Settings
    /// mid-call, or plug in the headset they meant to use, or unplug the one
    /// the call is on. Telegram Desktop pushes every change of the resolved
    /// id into the running instance for exactly this reason
    /// (`calls_call.cpp`, `Call::setupMediaDevices`) instead of waiting for
    /// the next call.
    fn follow_audio_devices(self: &Rc<Self>) {
        // Only the coordinator, and weakly: the listener outlives it in
        // `Audio`'s list, and must hold nothing once it is gone.
        let weak = Rc::downgrade(self);
        self.inner.audio.connect_changed(move || {
            let Some(coordinator) = weak.upgrade() else {
                return;
            };
            coordinator.reapply_devices();
        });
    }

    fn reapply_devices(&self) {
        let audio = &self.inner.audio;
        if self.inner.active.borrow().is_none() {
            return;
        }
        let Ok(native) = &self.inner.native else {
            return;
        };
        // The engine enumerated its devices when it loaded, so a device
        // attached since then is not in that list and cannot be resolved
        // from it until it is read again.
        native.refresh_devices();
        let inventory = native.devices();
        let mut active_ref = self.inner.active.borrow_mut();
        let Some(active) = active_ref.as_mut() else {
            return;
        };
        // Settings decides unless the user chose in the call window.
        if !active.microphone_chosen_here {
            active.microphone = audio.preference(crate::audio::Direction::Input);
        }
        if !active.speaker_chosen_here {
            active.speaker = audio.preference(crate::audio::Direction::Output);
        }
        // `next_devices` decides both whether there is anything to move to
        // and whether moving is an improvement; a hardware list that changed
        // around the devices in use is not a reason to touch the call.
        if let Some((microphone, speaker)) = next_devices(
            &inventory,
            &active.microphone,
            &active.speaker,
            active.applied_microphone.as_ref(),
            active.applied_speaker.as_ref(),
        ) {
            let camera = selected_device(Some(native), DeviceKind::Camera, &active.camera);
            let microphone = microphone.or_else(|| active.applied_microphone.clone());
            let speaker = speaker.or_else(|| active.applied_speaker.clone());
            self.send_devices(active, microphone, speaker, camera);
        }
        let shown = (
            active.microphone.clone(),
            active.speaker.clone(),
            active.camera.clone(),
        );
        drop(active_ref);
        // Whether or not the call moved, the window names what it follows
        // and offers the devices there are now.
        if let Some(window) = self.inner.window.borrow().as_ref() {
            window.show_devices(&inventory, &shown.0, &shown.1, &shown.2);
        }
    }

    /// Hands the engine the devices the active call should be using now,
    /// resolving each preference from scratch. This is the starting path,
    /// where falling back to another device is right because something has to
    /// be opened; [`Coordinator::reapply_devices`] is the mid-call one.
    fn push_devices(&self, active: &mut ActiveCall) {
        let native = self.inner.native.as_ref().ok();
        let microphone = selected_device(native, DeviceKind::Microphone, &active.microphone);
        let speaker = selected_device(native, DeviceKind::Speaker, &active.speaker);
        let camera = selected_device(native, DeviceKind::Camera, &active.camera);
        self.send_devices(active, microphone, speaker, camera);
    }

    /// The one place a device reaches the engine, so `applied_*` cannot drift
    /// from what the call is really using — that record is what tells a later
    /// hardware change whether anything needs to move at all.
    fn send_devices(
        &self,
        active: &mut ActiveCall,
        microphone: Option<MediaDevice>,
        speaker: Option<MediaDevice>,
        camera: Option<MediaDevice>,
    ) {
        let Some(engine) = active.engine.as_ref() else {
            return;
        };
        engine.set_devices(
            microphone.clone(),
            speaker.clone(),
            camera,
            active.is_video,
            active.camera_state.requested(),
        );
        // Counted for every description, a hotplug push's as much as a
        // toggle's: each carries the camera, and only the answer to the last
        // one may move the request (`CameraState::applied`).
        active.camera_state.sent();
        active.applied_microphone = microphone;
        active.applied_speaker = speaker;
    }

    /// Whether this coordinator is holding a call right now.
    pub fn is_busy(&self) -> bool {
        self.inner.active.borrow().is_some()
    }

    /// Reports the start and end of a call. Runs once immediately, so a
    /// listener has a single code path for "apply the call state".
    ///
    /// The conversation header uses it to take its call controls away for the
    /// duration: only one call runs at a time, so a second Start button would
    /// be a control that cannot act.
    pub fn connect_busy_changed(&self, listener: impl Fn(bool) + 'static) {
        self.inner.busy.connect(self.is_busy(), listener);
    }

    /// Republishes the call state. Called after every transition that creates
    /// or drops the active call; the latch decides whether anything changed.
    fn notify_busy(&self) {
        self.inner.busy.set(self.is_busy());
    }

    pub fn native(&self) -> Option<NativeLibrary> {
        self.inner.native.as_ref().ok().cloned()
    }

    /// Brings the call's window up, when there is one.
    pub fn present_window(&self) {
        if let Some(window) = self.inner.window.borrow().as_ref() {
            window.window.present();
        }
    }

    pub fn start_outgoing(self: &Rc<Self>, user_id: UserId, is_video: bool) {
        if self.inner.active.borrow().is_some() {
            self.inner
                .announcer
                .announce(Class::Urgent, &tg_summary::call_already_running());
            self.present_window();
            return;
        }
        let protocol = match &self.inner.native {
            Ok(native) => native.protocol().clone(),
            Err(error) => {
                self.inner.announcer.announce(Class::Urgent, error);
                return;
            }
        };
        let attempt = self.inner.outgoing_attempts.get() + 1;
        self.inner.outgoing_attempts.set(attempt);
        *self.inner.active.borrow_mut() = Some(ActiveCall {
            attempt,
            ..ActiveCall::pending(user_id, is_video, &self.inner.prefs)
        });
        self.poll_native();
        self.notify_busy();
        self.ensure_window(user_id, is_video);
        self.set_status(&if is_video {
            t!("calls-starting-video")
        } else {
            t!("calls-starting-voice")
        });
        self.show_outgoing_controls();

        let weak = Rc::downgrade(self);
        let session = Arc::clone(&self.inner.session);
        glib::spawn_future_local(async move {
            let result = session.create_call(user_id, &protocol, is_video).await;
            match weak.upgrade() {
                Some(coordinator) => coordinator.outgoing_created(attempt, is_video, result),
                // Nobody is left to hold the call: take it back rather than
                // leave the other person's phone ringing.
                None => {
                    if let Ok(call_id) = result {
                        if call_id != 0 {
                            let _ = session.discard_call(call_id, false, 0, is_video).await;
                        }
                    }
                }
            }
        });
    }

    /// Where the outgoing attempt `attempt` stands now.
    fn attempt(&self, attempt: u64) -> Attempt {
        match self.inner.active.borrow().as_ref() {
            Some(active) if attempt != 0 && active.attempt == attempt => {
                if !active.terminal {
                    Attempt::Current
                } else if active.id == 0 {
                    Attempt::Canceled
                } else {
                    // Ended with a call of its own, which its own updates
                    // are closing.
                    Attempt::Over
                }
            }
            _ => Attempt::Over,
        }
    }

    /// `createCall` answered for the outgoing attempt `attempt`.
    ///
    /// Only that attempt may take the answer. Checked by its number rather
    /// than by who was called: the user may have hung up and called the same
    /// person again meanwhile, and the old attempt's call must not become the
    /// new one — nor may a canceled attempt's answer close whatever call is in
    /// hand by now.
    fn outgoing_created(
        self: &Rc<Self>,
        attempt: u64,
        is_video: bool,
        result: tg_core::TdResult<CallId>,
    ) {
        let state = self.attempt(attempt);
        match result {
            Ok(call_id) if call_id != 0 => match state {
                Attempt::Current => {
                    // The server's word on which call is this attempt's,
                    // over anything an update may have suggested first.
                    if let Some(active) = self.inner.active.borrow_mut().as_mut() {
                        active.id = call_id;
                    }
                    if let Some(call) = self.inner.session.store.call(call_id) {
                        self.apply_call(call);
                    }
                }
                Attempt::Canceled => {
                    self.abandon_call(call_id, is_video);
                    self.close();
                }
                Attempt::Over => {
                    // Not when it is the call in hand (an attempt that ended
                    // with this call is being closed by its own updates), is
                    // already being taken back, or has already ended.
                    let held = self
                        .inner
                        .active
                        .borrow()
                        .as_ref()
                        .is_some_and(|active| active.id == call_id);
                    let taken_back = self.inner.abandoned_calls.borrow().contains(&call_id);
                    let ended = self
                        .inner
                        .session
                        .store
                        .call(call_id)
                        .is_some_and(|call| call.state.is_terminal());
                    if !held && !taken_back && !ended {
                        self.abandon_call(call_id, is_video);
                    }
                }
            },
            // No call was made. A canceled attempt has nothing left to wait
            // for: closing it here is what keeps it from holding the window,
            // the polling timer and the "in a call" state for good.
            _ if state == Attempt::Canceled => self.close(),
            _ if state == Attempt::Over => {}
            Ok(_) => self.fail(&t!("calls-no-call-identifier")),
            Err(error) => self.fail(&t!("calls-start-failed", error = error.to_string())),
        }
    }

    /// Hangs up a call this client created for nobody, and keeps its
    /// updates away from the call in hand until it is gone.
    ///
    /// The entry stays even when the hang-up fails. It goes with the call's
    /// terminal update, which TDLib delivers for every call — the server ends
    /// one nobody answers — and until then the call must not be mistaken for
    /// a later attempt to the same person (`is_pending_outgoing` in
    /// [`Coordinator::apply_call`]).
    fn abandon_call(self: &Rc<Self>, call_id: CallId, is_video: bool) {
        self.inner.abandoned_calls.borrow_mut().insert(call_id);
        let session = Arc::clone(&self.inner.session);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Err(error) = session.discard_call(call_id, false, 0, is_video).await else {
                return;
            };
            tracing::warn!(error = %error, "abandoned call could not be discarded");
            let Some(coordinator) = weak.upgrade() else {
                return;
            };
            // A call that is over anyway — the usual reason a hang-up is
            // refused — needs no word. One still live is ringing on the other
            // end after the user hung up, and nothing else here says so.
            let live = coordinator
                .inner
                .session
                .store
                .call(call_id)
                .is_some_and(|call| !call.state.is_terminal());
            if live {
                coordinator.inner.announcer.announce(
                    Class::Urgent,
                    &t!("calls-abandon-failed", error = error.to_string()),
                );
            }
        });
    }

    fn subscribe(self: &Rc<Self>) {
        // Subscribe before reading the snapshot: early incoming signaling can
        // enter the store while the call window is being built without a gap.
        let mut events = self.inner.session.subscribe(EventFilter::Calls);
        for call in self.inner.session.store.calls() {
            if !call.state.is_terminal() {
                self.apply_call(call);
            }
        }
        let weak = Rc::downgrade(self);
        let task = glib::spawn_future_local(async move {
            while let Some(event) = events.recv().await {
                let Some(coordinator) = weak.upgrade() else {
                    break;
                };
                match event {
                    SemanticEvent::CallUpdated { call_id } => {
                        if let Some(call) = coordinator.inner.session.store.call(call_id) {
                            coordinator.apply_call(call);
                        }
                    }
                    SemanticEvent::CallSignalingData { call_id, .. } => {
                        coordinator.drain_signaling(call_id);
                    }
                    _ => {}
                }
            }
        });
        *self.inner.events_task.borrow_mut() = Some(task);
    }

    /// The call's keys as the rest of Lingram sees them: answer, decline and
    /// mute from any window, and Return to the call window. Returns whether
    /// the key was taken.
    ///
    /// The shell asks this from the main window and from split view's
    /// conversation window, for every account — an incoming call belongs to
    /// whichever account it rang on, not the one on screen.
    pub fn handle_shell_key(self: &Rc<Self>, chord: &Chord) -> bool {
        if self.inner.active.borrow().is_none() {
            return false;
        }
        if self.answer_key(chord) {
            return true;
        }
        let keymap = self.inner.prefs.keymap();
        if keymap.matches(Command::MuteMicrophone, chord) {
            self.toggle_mute();
            return true;
        }
        // The way back from the conversation. Alt+Tab reaches the call window
        // like any other, so this is a convenience rather than the only way
        // in — but the conversation header shows no call control while a
        // call runs (`tg_core::call::call_controls`), so there is nothing
        // there to activate instead.
        if keymap.matches(Command::ReturnToCall, chord) {
            if let Some(window) = self.inner.window.borrow().as_ref() {
                window.window.present();
                return true;
            }
        }
        false
    }

    /// Answer and Decline — Ctrl+Shift+A and Ctrl+Shift+D unless the user
    /// changed them — but only while the call is ringing. Returns whether the
    /// key was taken.
    ///
    /// Outside that moment the keys are not the call's: Ctrl+Shift+A is
    /// Attach in an open conversation, and it has to reach it. Inside it the
    /// call wins, because these handlers capture at the window, above
    /// everything that window holds.
    fn answer_key(self: &Rc<Self>, chord: &Chord) -> bool {
        let keymap = self.inner.prefs.keymap();
        let answer = keymap.matches(Command::AnswerCall, chord);
        if !answer && !keymap.matches(Command::DeclineCall, chord) {
            return false;
        }
        if !self.awaits_answer() {
            return false;
        }
        // Said, because the key may come from a window the call is not in,
        // where the status line changing is nothing the user can hear.
        if answer {
            self.accept();
            self.inner
                .announcer
                .announce(Class::Info, &t!("calls-accepting"));
        } else {
            self.decline();
            self.inner
                .announcer
                .announce(Class::Info, &t!("calls-declined"));
        }
        true
    }

    /// Whether the active call is ringing and nobody has answered it here.
    fn awaits_answer(&self) -> bool {
        let active = self.inner.active.borrow();
        let Some(active) = active.as_ref() else {
            return false;
        };
        if active.terminal || active.id == 0 {
            return false;
        }
        self.inner
            .session
            .store
            .call(active.id)
            .is_some_and(|call| {
                tg_core::call::awaits_answer(active.is_outgoing, active.answered, &call.state)
            })
    }

    fn apply_call(self: &Rc<Self>, call: Call) {
        // A call created for an attempt that was over is being taken back,
        // and is never the call in hand.
        if self.inner.abandoned_calls.borrow().contains(&call.id) {
            if call.state.is_terminal() {
                self.inner.abandoned_calls.borrow_mut().remove(&call.id);
            }
            return;
        }
        let active_identity = self
            .inner
            .active
            .borrow()
            .as_ref()
            .map(|active| (active.id, active.user_id, active.terminal));
        if let Some((active_id, active_user, terminal)) = active_identity {
            let is_pending_outgoing =
                active_id == 0 && active_user == call.user_id && call.is_outgoing;
            if active_id != call.id && !is_pending_outgoing {
                if !call.is_outgoing && !call.state.is_terminal() {
                    // A second incoming call is declined as busy.
                    let session = Arc::clone(&self.inner.session);
                    glib::spawn_future_local(async move {
                        let _ = session.discard_call(call.id, true, 0, call.is_video).await;
                    });
                }
                return;
            }
            if terminal {
                if is_pending_outgoing {
                    // The user hung up before `createCall` answered, and this
                    // is the call it made.
                    if !call.state.is_terminal() {
                        self.abandon_call(call.id, call.is_video);
                    }
                    self.close();
                }
                // Otherwise its outcome has been said and its media dropped,
                // and the window is about to close. A late `Ready` would start
                // a new engine — microphone and camera — for a call being torn
                // down; a late `Discarded` would cover the failure that was
                // just reported with "call ended".
                return;
            }
        } else if call.state.is_terminal() {
            return;
        } else {
            *self.inner.active.borrow_mut() = Some(ActiveCall::new(&call, &self.inner.prefs));
            self.poll_native();
            self.notify_busy();
        }

        {
            let mut active_ref = self.inner.active.borrow_mut();
            let Some(active) = active_ref.as_mut() else {
                return;
            };
            active.id = call.id;
            active.user_id = call.user_id;
            active.is_outgoing = call.is_outgoing;
            active.is_video = call.is_video;
        }
        self.ensure_window(call.user_id, call.is_video);

        match &call.state {
            CallState::Pending {
                is_created,
                is_received,
            } => {
                if call.is_outgoing {
                    self.show_outgoing_controls();
                    self.set_status(&if *is_received {
                        t!("calls-ringing")
                    } else if *is_created {
                        t!("calls-waiting")
                    } else {
                        t!("calls-requesting")
                    });
                    self.inner.sounds.play(CallEffect::Ringback);
                } else {
                    self.show_incoming_controls();
                    let incoming = if call.is_video {
                        t!("calls-incoming-video")
                    } else {
                        t!("calls-incoming-voice")
                    };
                    self.set_status(&incoming);
                    self.inner.sounds.play(CallEffect::Incoming);
                    self.inner.announcer.announce(Class::Urgent, &incoming);
                    // Presenting a separate transient application window is
                    // GTK's foreground request. On Wayland the compositor has
                    // the final say about focus stealing.
                    if let Some(window) = self.inner.window.borrow().as_ref() {
                        window.window.present();
                        window.accept.grab_focus();
                    }
                }
            }
            CallState::ExchangingKeys => {
                self.inner.sounds.play(CallEffect::Connecting);
                self.show_outgoing_controls();
                self.set_status(&t!("calls-exchanging-keys"));
            }
            CallState::Ready { emojis, .. } => {
                self.show_active_controls();
                self.set_status(&t!("calls-connecting"));
                self.show_encryption(emojis);
                self.inner.sounds.play(CallEffect::Connecting);
                self.start_media(&call);
            }
            CallState::HangingUp => self.set_status(&t!("calls-ending")),
            CallState::Discarded { reason } => self.finish(*reason),
            CallState::Error { message, .. } => {
                let message = if message.is_empty() {
                    t!("calls-failed")
                } else {
                    t!("calls-failed-detail", error = message.as_str())
                };
                self.fail(&message);
            }
            CallState::Unsupported(_) => self.fail(&t!("calls-state-unsupported")),
        }
    }

    fn start_media(self: &Rc<Self>, call: &Call) {
        let mut active_ref = self.inner.active.borrow_mut();
        let Some(active) = active_ref.as_mut() else {
            return;
        };
        if active.engine.is_some() {
            drop(active_ref);
            self.drain_signaling(call.id);
            return;
        }
        let native = match &self.inner.native {
            Ok(native) => native,
            Err(error) => {
                let error = error.clone();
                drop(active_ref);
                self.fail(&error);
                return;
            }
        };
        // The same resolution `start` performs internally, recorded here so a
        // later hardware change knows what the call is already on and leaves
        // it alone.
        let inventory = native.devices();
        let announcer = self.inner.announcer.clone();
        let unresponsive: crate::call_native::Unresponsive = Box::new(move || {
            announcer.announce(Class::Urgent, &t!("call-native-unresponsive"));
        });
        match native.start(
            call,
            &active.microphone,
            &active.speaker,
            &active.camera,
            unresponsive,
        ) {
            Ok(engine) => {
                // A microphone muted before the media engine existed was only
                // a recorded intention; this is where it becomes true of the
                // call. The engine answers with `MediaApplied`, which finds the
                // state already set and stays quiet.
                if active.muted {
                    engine.set_muted(true);
                }
                active.engine = Some(engine);
                active.applied_microphone =
                    inventory.resolve(DeviceKind::Microphone, &active.microphone);
                active.applied_speaker = inventory.resolve(DeviceKind::Speaker, &active.speaker);
            }
            Err(error) => {
                drop(active_ref);
                self.fail(&t!("calls-media-start-failed", error = error.to_string()));
                return;
            }
        }
        drop(active_ref);
        self.drain_signaling(call.id);
    }

    fn drain_signaling(&self, call_id: CallId) {
        let mut active_ref = self.inner.active.borrow_mut();
        let Some(active) = active_ref.as_mut() else {
            return;
        };
        if active.id != call_id || active.engine.is_none() {
            return;
        }
        let signals = self
            .inner
            .session
            .store
            .call_signals_after(call_id, active.last_signal);
        let engine = active.engine.as_ref().expect("engine checked");
        for signal in signals {
            engine.signal(signal.data);
            active.last_signal = signal.sequence;
        }
    }

    /// Starts draining the native engine on the main loop, if it is not
    /// already being drained.
    ///
    /// This runs only while a call is in hand. The engine's callbacks arrive
    /// on its own worker thread and are picked up here at frame rate, so an
    /// always-on timer would wake the main loop thirty times a second — for
    /// every account, for the whole life of the application — to find no
    /// engine to read.
    fn poll_native(self: &Rc<Self>) {
        if self.inner.polling.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(33), move || {
            let Some(coordinator) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if coordinator.inner.active.borrow().is_none() {
                coordinator.inner.polling.set(false);
                return glib::ControlFlow::Break;
            }
            coordinator.poll_once();
            glib::ControlFlow::Continue
        });
    }

    fn poll_once(self: &Rc<Self>) {
        let (events, frames) = {
            let active_ref = self.inner.active.borrow();
            let Some(engine) = active_ref
                .as_ref()
                .and_then(|active| active.engine.as_ref())
            else {
                return;
            };
            // A native call that never returns would otherwise leave a mute
            // with no answer at all, and the microphone's state unknown.
            let stalled = engine.is_stalled();
            if stalled && !self.inner.stall_said.replace(true) {
                self.inner
                    .announcer
                    .announce(Class::Urgent, &t!("call-native-not-answering"));
            } else if !stalled {
                self.inner.stall_said.set(false);
            }
            let mut events = Vec::new();
            while let Some(event) = engine.try_event() {
                events.push(event);
            }
            (events, engine.take_frames())
        };
        for event in events {
            match event {
                NativeEvent::Signaling(data) => {
                    let Some(call_id) = self.inner.active.borrow().as_ref().map(|active| active.id)
                    else {
                        continue;
                    };
                    let session = Arc::clone(&self.inner.session);
                    glib::spawn_future_local(async move {
                        if let Err(error) = session.send_call_signaling_data(call_id, &data).await {
                            tracing::warn!(error = %error, "call signaling send failed");
                        }
                    });
                }
                NativeEvent::Connection(ConnectionState::Connecting) => {
                    self.set_status(&t!("calls-connecting"));
                }
                NativeEvent::Connection(ConnectionState::Connected) => {
                    self.inner.sounds.stop();
                    if let Some(active) = self.inner.active.borrow_mut().as_mut() {
                        active.connected_at.get_or_insert_with(Instant::now);
                    }
                    let connected = t!("calls-connected");
                    self.set_status(&connected);
                    self.inner.announcer.announce(Class::Info, &connected);
                }
                // Hung up first, then failed: `discard` stops the sounds and
                // says "ending", which done second cut off the failure sound
                // and replaced the reason on screen.
                NativeEvent::Connection(ConnectionState::Failed) => {
                    self.discard(true);
                    self.fail(&t!("calls-connection-failed"));
                }
                NativeEvent::Connection(ConnectionState::Closed) => {
                    self.set_status(&t!("calls-ended"));
                }
                NativeEvent::RemoteMedia(change) => self.remote_media_changed(change),
                // The engine's own answer about this call's outgoing media.
                // Only a real change is spoken: a refused mute or camera
                // toggle leaves the state where it was, and `ControlFailed` is
                // what reports that.
                NativeEvent::MediaApplied {
                    control,
                    muted,
                    camera_enabled,
                } => {
                    let (mute_changed, camera_changed) =
                        match self.inner.active.borrow_mut().as_mut() {
                            Some(active) => {
                                let mute_changed = muted.is_some_and(|muted| {
                                    let changed = active.muted != muted;
                                    active.muted = muted;
                                    changed
                                });
                                // Only a device description carries the
                                // camera, and every one of them is answered
                                // here once — with nothing read back, too —
                                // so the count of those sent stays in step.
                                let camera_changed = control == Control::Devices
                                    && active.camera_state.applied(camera_enabled);
                                (mute_changed, camera_changed)
                            }
                            None => (false, false),
                        };
                    if mute_changed {
                        self.show_mute_state(muted.expect("changed implies present"));
                    }
                    if camera_changed {
                        self.show_camera_state(camera_enabled.expect("changed implies present"));
                    }
                }
                // Reported, never fatal: the call survives a control it could
                // not carry out, and only the connection state ends one.
                NativeEvent::ControlFailed { control, message } => {
                    tracing::warn!(?control, %message, "call control failed");
                    // The device description carries the camera. A refused one
                    // must not be repeated by the next hotplug push, nor be
                    // what the next toggle flips.
                    if control == Control::Devices {
                        if let Some(active) = self.inner.active.borrow_mut().as_mut() {
                            active.camera_state.refused();
                        }
                    }
                    self.inner.announcer.announce(
                        Class::Urgent,
                        &tg_summary::call_control_failed(summary_control(control)),
                    );
                }
                // Only a group call negotiates through a join payload or a
                // presentation; a one-to-one call produces neither.
                NativeEvent::JoinPayload { .. }
                | NativeEvent::PresentationPayload { .. }
                | NativeEvent::PresentationStarted
                | NativeEvent::PresentationStopped { .. } => {}

                NativeEvent::Error(error) => {
                    self.discard(true);
                    self.fail(&t!("calls-media-failed", error = error.to_string()));
                }
            }
        }
        if let Some(frame) = frames.0 {
            self.show_frame(VideoSlot::Local, frame);
        }
        if let Some(frame) = frames.1 {
            self.show_frame(VideoSlot::Remote, frame);
        }
    }

    /// Puts a video frame on its picture.
    ///
    /// The YUV-to-RGBA conversion is per pixel — millions of operations for
    /// a 720p frame — and this runs up to thirty times a second for each of
    /// two streams. On the main loop that is the window, and the screen
    /// reader's speech with it, stuttering; so it runs on a worker, and a
    /// frame that arrives while the last one is still being converted is
    /// skipped, as the engine already skips frames nobody collected.
    fn show_frame(self: &Rc<Self>, slot: VideoSlot, frame: VideoFrame) {
        if self.inner.window.borrow().is_none() {
            return;
        }
        let Some(call_id) = self.inner.active.borrow().as_ref().map(|active| active.id) else {
            return;
        };
        if self.inner.converting[slot as usize].replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let converted = gio::spawn_blocking(move || i420_to_rgba(&frame))
                .await
                .ok()
                .flatten();
            let Some(coordinator) = weak.upgrade() else {
                return;
            };
            coordinator.inner.converting[slot as usize].set(false);
            let Some((width, height, rgba)) = converted else {
                return;
            };
            // A frame of a call that ended while it was converted is not
            // painted into the next one's window.
            let same_call = coordinator
                .inner
                .active
                .borrow()
                .as_ref()
                .is_some_and(|active| active.id == call_id);
            if !same_call {
                return;
            }
            let picture = coordinator
                .inner
                .window
                .borrow()
                .as_ref()
                .map(|window| match slot {
                    VideoSlot::Local => window.local_video.clone(),
                    VideoSlot::Remote => window.remote_video.clone(),
                });
            if let Some(picture) = picture {
                set_picture_rgba(&picture, width, height, rgba);
            }
        });
    }

    /// The other person muted, unmuted, or changed their camera.
    ///
    /// Announced as `Class::Info`, and mirrored into the window's remote
    /// status line: on a voice call there is nothing else at all to tell the
    /// user that the silence is deliberate rather than a broken connection.
    /// A change that repeats what is already known is dropped — tgcalls
    /// resends the media state on every renegotiation.
    fn remote_media_changed(self: &Rc<Self>, change: tg_core::call::RemoteMediaChange) {
        use tg_core::call::{RemoteStream, RemoteStreamState};
        let user_id = {
            let mut active_ref = self.inner.active.borrow_mut();
            let Some(active) = active_ref.as_mut() else {
                return;
            };
            let changed = match change.stream {
                RemoteStream::Microphone => {
                    let muted = change.state != RemoteStreamState::Active;
                    active.remote_microphone_muted.replace(muted) != Some(muted)
                }
                RemoteStream::Camera => {
                    let on = change.state == RemoteStreamState::Active;
                    active.remote_camera_on.replace(on) != Some(on)
                }
                // Screen sharing is neither sent nor rendered here.
                RemoteStream::Screen => return,
            };
            if !changed {
                return;
            }
            active.user_id
        };
        let name = user_name(&self.inner.session, user_id).unwrap_or_default();
        if let Some(message) = tg_summary::remote_media_announcement(&name, change) {
            self.inner.announcer.announce(Class::Info, &message);
        }
        self.refresh_remote_status();
    }

    fn refresh_remote_status(&self) {
        let (muted, camera) = {
            let active_ref = self.inner.active.borrow();
            let Some(active) = active_ref.as_ref() else {
                return;
            };
            (active.remote_microphone_muted, active.remote_camera_on)
        };
        let Some(muted) = muted else {
            return;
        };
        if let Some(window) = self.inner.window.borrow().as_ref() {
            window.set_remote_status(&tg_summary::remote_media_status(muted, camera));
        }
    }

    /// Puts the call's four verification emoji on screen and says them once.
    ///
    /// TDLib derives them from the key both sides agreed on
    /// (`callStateReady.emojis`), so they are the whole of Telegram's
    /// man-in-the-middle check: read them out, and if the other person hears
    /// the same four, nobody is between you. They are shown as soon as the
    /// call is established; the check is worthless if the user never learns
    /// it is there, so it is announced rather than left to be found by
    /// tabbing.
    fn show_encryption(self: &Rc<Self>, emojis: &[String]) {
        let text = tg_summary::call_encryption_emoji_text(emojis);
        if text.is_empty() {
            return;
        }
        let already_shown = self
            .inner
            .window
            .borrow()
            .as_ref()
            .is_some_and(|window| window.encryption_text.borrow().as_str() == text);
        if already_shown {
            return;
        }
        let name = self
            .inner
            .active
            .borrow()
            .as_ref()
            .map(|active| active.user_id)
            .and_then(|user_id| user_name(&self.inner.session, user_id))
            .unwrap_or_default();
        if let Some(window) = self.inner.window.borrow().as_ref() {
            window.set_encryption(&text, &name);
        }
        self.inner.announcer.announce(
            Class::Info,
            &tg_summary::call_encryption_announcement(emojis),
        );
    }

    fn ensure_window(self: &Rc<Self>, user_id: UserId, is_video: bool) {
        if self.inner.window.borrow().is_none() {
            let title = user_name(&self.inner.session, user_id)
                .unwrap_or_else(|| t!("calls-telegram-user"));
            let inventory = self
                .inner
                .native
                .as_ref()
                .map(NativeLibrary::devices)
                .unwrap_or_default();
            let settings = self.inner.prefs.get();
            let window = CallWindow::new(
                &self.inner.application,
                &title,
                tg_core::appearance::peer_color(user_id),
                is_video,
                &inventory,
                &settings.audio_input,
                &settings.audio_output,
                &settings.call_camera,
                Rc::downgrade(self),
            );
            *self.inner.window.borrow_mut() = Some(window);
        }
        if let Some(window) = self.inner.window.borrow().as_ref() {
            window.set_identity(user_id, is_video, &self.inner.session);
            window.window.present();
        }
    }

    fn accept(self: &Rc<Self>) {
        let Some(call_id) = self.inner.active.borrow_mut().as_mut().map(|active| {
            active.answered = true;
            active.id
        }) else {
            return;
        };
        let protocol = match &self.inner.native {
            Ok(native) => native.protocol().clone(),
            Err(error) => {
                self.fail(error);
                return;
            }
        };
        self.inner.sounds.stop();
        self.set_status(&t!("calls-accepting"));
        // Accept and Decline are about to be hidden, and one of them is where
        // the call window put focus when it rang. Left there, focus would sit
        // on nothing; Mute is the first control of the call that follows.
        // The window's own focus, not `has_focus`: the key may have been
        // pressed in another window, and the call window's focus is still
        // what the user lands on when they go back to it.
        let answer_had_focus = self.inner.window.borrow().as_ref().is_some_and(|window| {
            gtk::prelude::GtkWindowExt::focus(&window.window).is_some_and(|focus| {
                focus == *window.accept.upcast_ref::<gtk::Widget>()
                    || focus == *window.decline.upcast_ref::<gtk::Widget>()
            })
        });
        self.show_active_controls();
        if answer_had_focus {
            if let Some(window) = self.inner.window.borrow().as_ref() {
                window.mute.grab_focus();
            }
        }
        let session = Arc::clone(&self.inner.session);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            if let Err(error) = session.accept_call(call_id, &protocol).await {
                if let Some(coordinator) = weak.upgrade() {
                    coordinator.fail(&t!("calls-accept-failed", error = error.to_string()));
                }
            }
        });
    }

    /// Refuses a ringing call. The same request as hanging up, but it settles
    /// the answer first, so a key pressed again before TDLib replies cannot
    /// accept the call just refused.
    fn decline(&self) {
        if let Some(active) = self.inner.active.borrow_mut().as_mut() {
            active.answered = true;
        }
        self.discard(false);
    }

    fn discard(&self, disconnected: bool) {
        let details = self.inner.active.borrow().as_ref().map(|active| {
            let duration = active
                .connected_at
                .map(|started| started.elapsed().as_secs().min(i32::MAX as u64) as i32)
                .unwrap_or(0);
            (active.id, duration, active.is_video)
        });
        let Some((call_id, duration, is_video)) = details else {
            return;
        };
        self.inner.sounds.stop();
        if call_id == 0 {
            // No call to hang up yet. Marked so whichever comes first — the
            // `createCall` answer or the new call's update — takes it back
            // and closes (`outgoing_created`, `apply_call`).
            if let Some(active) = self.inner.active.borrow_mut().as_mut() {
                active.terminal = true;
            }
            self.set_status(&t!("calls-canceling"));
            return;
        }
        self.set_status(&t!("calls-ending"));
        let session = Arc::clone(&self.inner.session);
        glib::spawn_future_local(async move {
            if let Err(error) = session
                .discard_call(call_id, disconnected, duration, is_video)
                .await
            {
                tracing::warn!(error = %error, "call discard failed");
            }
        });
    }

    /// Asks the engine to change the microphone. Nothing on screen moves yet.
    ///
    /// The button and the announcement wait for [`NativeEvent::MediaApplied`],
    /// because the engine is the only thing that knows whether this microphone
    /// really went quiet — flipping the label on the request is how a user ends
    /// up transmitting while being told they are muted. Before the engine
    /// exists there is nothing to transmit through, so the state is simply
    /// recorded and carried into the call when media starts.
    fn toggle_mute(&self) {
        let mut active_ref = self.inner.active.borrow_mut();
        let Some(active) = active_ref.as_mut() else {
            return;
        };
        let requested = !active.muted;
        match active.engine.as_ref() {
            Some(engine) => {
                engine.set_muted(requested);
                drop(active_ref);
            }
            None => {
                active.muted = requested;
                drop(active_ref);
                self.show_mute_state(requested);
            }
        }
    }

    /// Puts the engine's answer on the button and says it.
    fn show_mute_state(&self, muted: bool) {
        if let Some(window) = self.inner.window.borrow().as_ref() {
            window.mute.set_label(&if muted {
                t!("calls-unmute")
            } else {
                t!("calls-mute")
            });
            window.mute.update_property(&[
                gtk::accessible::Property::Label(&if muted {
                    t!("calls-unmute-microphone")
                } else {
                    t!("calls-mute-microphone")
                }),
                gtk::accessible::Property::Description(&tg_summary::shortcut_hint(
                    &self.inner.prefs.keymap(),
                    Command::MuteMicrophone,
                )),
            ]);
        }
        let message = if muted {
            t!("calls-microphone-muted")
        } else {
            t!("calls-microphone-unmuted")
        };
        self.inner.announcer.announce(Class::Info, &message);
    }

    /// Asks the engine to turn the camera on or off. Nothing on screen moves
    /// yet.
    ///
    /// The same rule the microphone follows: a camera is a control whose state
    /// the user cannot perceive, so the label and the announcement wait for
    /// [`NativeEvent::MediaApplied`]. Turning the preview off on the request
    /// would say "Camera off" over a camera still transmitting.
    fn toggle_camera(&self) {
        let mut active_ref = self.inner.active.borrow_mut();
        let Some(active) = active_ref.as_mut() else {
            return;
        };
        // The description the engine is handed is built from the request;
        // `MediaApplied` confirms whatever the engine really did, and only
        // that moves the button.
        let requested = active.camera_state.toggle();
        let has_engine = active.engine.is_some();
        if !has_engine {
            // Before the engine exists there is nothing transmitting, so the
            // state is simply recorded and carried in when media starts.
            active.camera_state.settle();
        }
        self.push_devices(active);
        drop(active_ref);
        if !has_engine {
            self.show_camera_state(requested);
        }
    }

    /// Puts the engine's answer on the camera button and says it.
    fn show_camera_state(&self, enabled: bool) {
        if let Some(window) = self.inner.window.borrow().as_ref() {
            let label = if enabled {
                t!("calls-camera-turn-off")
            } else {
                t!("calls-camera-turn-on")
            };
            // The accessible name was set explicitly when the button was
            // built, so it overrides the visible label and has to move too.
            window.camera.set_label(&label);
            window
                .camera
                .update_property(&[gtk::accessible::Property::Label(&label)]);
            window.local_video.set_visible(enabled);
        }
        self.inner.announcer.announce(
            Class::Info,
            &if enabled {
                t!("calls-camera-on")
            } else {
                t!("calls-camera-off")
            },
        );
    }

    fn update_devices(&self, kind: DeviceKind, preference: DevicePreference) {
        let mut active_ref = self.inner.active.borrow_mut();
        let Some(active) = active_ref.as_mut() else {
            return;
        };
        match kind {
            DeviceKind::Microphone => {
                active.microphone = preference;
                active.microphone_chosen_here = true;
            }
            DeviceKind::Speaker => {
                active.speaker = preference;
                active.speaker_chosen_here = true;
            }
            DeviceKind::Camera => active.camera = preference,
        }
        self.push_devices(active);
        drop(active_ref);
        self.inner
            .announcer
            .announce(Class::Info, &t!("calls-device-changed"));
    }

    fn finish(self: &Rc<Self>, reason: CallDiscardReason) {
        let connected = self
            .inner
            .active
            .borrow()
            .as_ref()
            .is_some_and(|active| active.connected_at.is_some());
        let outgoing = self
            .inner
            .active
            .borrow()
            .as_ref()
            .is_some_and(|active| active.is_outgoing);
        self.inner.sounds.stop();
        if outgoing
            && !connected
            && matches!(
                reason,
                CallDiscardReason::Declined | CallDiscardReason::Missed
            )
        {
            self.inner.sounds.play(CallEffect::Busy);
            self.set_status(&t!("calls-declined"));
        } else {
            self.inner.sounds.play(CallEffect::End);
            self.set_status(&if matches!(reason, CallDiscardReason::Missed) {
                t!("calls-missed")
            } else {
                t!("calls-ended")
            });
        }
        self.mark_terminal_and_close();
    }

    fn fail(self: &Rc<Self>, message: &str) {
        self.inner.sounds.stop();
        self.inner.sounds.play(CallEffect::Failed);
        self.set_status(message);
        self.inner.announcer.announce(Class::Urgent, message);
        self.mark_terminal_and_close();
    }

    fn mark_terminal_and_close(self: &Rc<Self>) {
        // The call's id alone does not name it: every outgoing attempt that
        // ended before `createCall` answered has id 0, so a later attempt
        // closed the same way would match this timer and be torn down early.
        // The attempt number is unique to each outgoing attempt, and 0 for
        // an incoming call, whose id is its own.
        let (call_id, attempt) = {
            let mut active_ref = self.inner.active.borrow_mut();
            let Some(active) = active_ref.as_mut() else {
                return;
            };
            if active.terminal {
                return;
            }
            active.terminal = true;
            active.engine.take();
            (active.id, active.attempt)
        };
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(1800), move || {
            if let Some(coordinator) = weak.upgrade() {
                let still_same = coordinator
                    .inner
                    .active
                    .borrow()
                    .as_ref()
                    .is_some_and(|active| {
                        active.id == call_id && active.attempt == attempt && active.terminal
                    });
                if still_same {
                    coordinator.close();
                }
            }
        });
    }

    fn close(&self) {
        self.inner.sounds.stop();
        self.inner.active.borrow_mut().take();
        self.notify_busy();
        // Out of the cell before closing: close-request comes back in here.
        let window = self.inner.window.borrow_mut().take();
        if let Some(window) = window {
            window.window.close();
        }
    }

    /// The user closed the window of a call that is over or being canceled.
    /// Everything `close` would drop is dropped, without closing the window
    /// again from inside its own close-request.
    ///
    /// Except the attempt itself while it is being canceled before
    /// `createCall` has answered: until then nothing knows which call it
    /// made, and only the attempt in hand can recognise that call when it
    /// appears and hang it up. It goes, with the window already gone, when
    /// the answer or the call arrives (`outgoing_created`, `apply_call`).
    fn release_window(&self, closing: &adw::ApplicationWindow) {
        let ours = self
            .inner
            .window
            .borrow()
            .as_ref()
            .is_some_and(|window| window.window == *closing);
        if !ours {
            return;
        }
        let window = self.inner.window.borrow_mut().take();
        drop(window);
        let canceling = self
            .inner
            .active
            .borrow()
            .as_ref()
            .is_some_and(|active| active.terminal && active.id == 0);
        if canceling {
            return;
        }
        self.inner.sounds.stop();
        self.inner.active.borrow_mut().take();
        self.notify_busy();
    }

    fn set_status(&self, status: &str) {
        if let Some(window) = self.inner.window.borrow().as_ref() {
            window.status.set_label(status);
        }
    }

    fn show_incoming_controls(&self) {
        if let Some(window) = self.inner.window.borrow().as_ref() {
            window.accept.set_visible(true);
            window.decline.set_visible(true);
            window.end.set_visible(false);
            window.mute.set_visible(false);
            window.camera.set_visible(false);
            window.devices.set_visible(false);
        }
    }

    fn show_outgoing_controls(&self) {
        if let Some(window) = self.inner.window.borrow().as_ref() {
            window.accept.set_visible(false);
            window.decline.set_visible(false);
            window.end.set_visible(true);
            window.mute.set_visible(false);
            window.camera.set_visible(false);
            window.devices.set_visible(false);
        }
    }

    fn show_active_controls(&self) {
        let is_video = self
            .inner
            .active
            .borrow()
            .as_ref()
            .is_some_and(|active| active.is_video);
        if let Some(window) = self.inner.window.borrow().as_ref() {
            window.accept.set_visible(false);
            window.decline.set_visible(false);
            window.end.set_visible(true);
            window.mute.set_visible(true);
            window.camera.set_visible(is_video);
            window.devices.set_visible(true);
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(task) = self.events_task.borrow_mut().take() {
            task.abort();
        }
    }
}

/// The engine's control name in the vocabulary `tg-summary` speaks.
pub(crate) fn summary_control(control: Control) -> tg_summary::CallControl {
    match control {
        Control::Mute => tg_summary::CallControl::Mute,
        Control::Devices => tg_summary::CallControl::Devices,
        Control::Signaling => tg_summary::CallControl::Signaling,
        Control::StartScreenShare => tg_summary::CallControl::StartScreenShare,
        Control::StopScreenShare => tg_summary::CallControl::StopScreenShare,
    }
}

fn selected_device(
    native: Option<&NativeLibrary>,
    kind: DeviceKind,
    preference: &DevicePreference,
) -> Option<MediaDevice> {
    native.and_then(|native| native.devices().resolve(kind, preference))
}

struct CallWindow {
    window: adw::ApplicationWindow,
    /// The person's avatar, over their name on a voice call. Decoration.
    avatar: adw::Avatar,
    person: gtk::Label,
    call_type: gtk::Label,
    status: gtk::Label,
    /// What the other side is sending. Its own `Status` node, so a change
    /// reaches the screen reader without moving focus.
    remote_status: gtk::Label,
    /// Telegram's key-verification emoji. Hidden until the call is
    /// established, because before then there is no key to check.
    encryption: gtk::Button,
    encryption_text: RefCell<String>,
    remote_video: gtk::Picture,
    local_video: gtk::Picture,
    accept: gtk::Button,
    decline: gtk::Button,
    mute: gtk::Button,
    camera: gtk::Button,
    end: gtk::Button,
    devices: gtk::Box,
    /// The device menus in `devices`, kept so they can follow a call that
    /// moves to another device without them.
    device_choices: Vec<DeviceChoice>,
}

impl CallWindow {
    #[allow(clippy::too_many_arguments)]
    fn new(
        application: &adw::Application,
        title: &str,
        color: usize,
        is_video: bool,
        inventory: &DeviceInventory,
        microphone: &DevicePreference,
        speaker: &DevicePreference,
        camera_preference: &DevicePreference,
        coordinator: Weak<Coordinator>,
    ) -> Self {
        // Deliberately **not** `transient_for` the main window. A transient
        // window is a dialog as far as the window manager is concerned: it
        // is kept above its parent and most desktops leave it out of the
        // Alt+Tab list, so the only way back to it was Ctrl+Shift+C and the
        // only way past it was to move it. A call is a window, not a mode —
        // messaging during one is ordinary use — so it has to be an ordinary
        // top-level window that Alt+Tab reaches like any other.
        let window = adw::ApplicationWindow::builder()
            .application(application)
            .title(t!("calls-window-title", name = title))
            .default_width(if is_video { 760 } else { 420 })
            .default_height(if is_video { 600 } else { 380 })
            .build();

        let person = gtk::Label::builder()
            .label(title)
            .css_classes(["title-1"])
            .wrap(true)
            .build();
        person.set_accessible_role(gtk::AccessibleRole::Heading);
        let call_type = gtk::Label::builder()
            .label(call_type_label(is_video))
            .css_classes(["dim-label"])
            .build();
        let status = gtk::Label::builder()
            .label(t!("calls-preparing"))
            .wrap(true)
            .build();
        status.set_accessible_role(gtk::AccessibleRole::Status);
        let remote_status = gtk::Label::builder()
            .label("")
            .wrap(true)
            .visible(false)
            .build();
        remote_status.set_accessible_role(gtk::AccessibleRole::Status);
        let encryption = gtk::Button::builder()
            .label(t!("calls-encryption-key"))
            .visible(false)
            .build();

        let remote_video = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Contain)
            .can_shrink(true)
            .vexpand(true)
            .visible(is_video)
            .build();
        remote_video.update_property(&[
            gtk::accessible::Property::Label(&t!("calls-remote-video")),
            gtk::accessible::Property::Description(&t!("calls-remote-video-description")),
        ]);
        let local_video = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Contain)
            .can_shrink(true)
            .halign(gtk::Align::End)
            .visible(is_video)
            .build();
        local_video.set_size_request(180, 120);
        local_video.update_property(&[
            gtk::accessible::Property::Label(&t!("calls-camera-preview")),
            gtk::accessible::Property::Description(&t!("calls-camera-preview-description")),
        ]);
        let videos = gtk::Overlay::new();
        videos.set_child(Some(&remote_video));
        videos.add_overlay(&local_video);
        videos.set_visible(is_video);
        videos.set_vexpand(is_video);

        let accept = gtk::Button::builder()
            .label(t!("calls-accept"))
            .css_classes(["suggested-action", "call-accept"])
            .build();
        let keymap = keymap_of(&coordinator);
        let hint = |command| tg_summary::shortcut_hint(&keymap, command);
        accept.update_property(&[
            gtk::accessible::Property::Label(&t!("calls-accept-call")),
            gtk::accessible::Property::Description(&hint(Command::AnswerCall)),
        ]);
        let decline = gtk::Button::builder()
            .label(t!("calls-decline"))
            .css_classes(["destructive-action"])
            .build();
        decline.update_property(&[
            gtk::accessible::Property::Label(&t!("calls-decline-call")),
            gtk::accessible::Property::Description(&hint(Command::DeclineCall)),
        ]);
        let mute = gtk::Button::builder()
            .label(t!("calls-mute"))
            .visible(false)
            .build();
        mute.update_property(&[
            gtk::accessible::Property::Label(&t!("calls-mute-microphone")),
            gtk::accessible::Property::Description(&hint(Command::MuteMicrophone)),
        ]);
        let camera_label = t!("calls-camera-turn-off");
        let camera = gtk::Button::builder()
            .label(camera_label.as_str())
            .visible(false)
            .build();
        camera.update_property(&[gtk::accessible::Property::Label(&camera_label)]);
        let end = gtk::Button::builder()
            .label(t!("calls-end"))
            .css_classes(["destructive-action"])
            .visible(false)
            .build();
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        actions.set_halign(gtk::Align::Center);
        actions.add_css_class("call-actions");
        actions.append(&accept);
        actions.append(&decline);
        actions.append(&mute);
        actions.append(&camera);
        actions.append(&end);

        let devices = gtk::Box::new(gtk::Orientation::Vertical, 6);
        devices.set_visible(false);
        let mut device_choices = Vec::new();
        for (kind, preference) in [
            (DeviceKind::Microphone, microphone),
            (DeviceKind::Speaker, speaker),
            (DeviceKind::Camera, camera_preference),
        ] {
            if kind == DeviceKind::Camera && !is_video {
                continue;
            }
            let choice = device_choice(inventory, kind, preference);
            choice.connect_selected({
                let coordinator = coordinator.clone();
                move |preference| {
                    if let Some(coordinator) = coordinator.upgrade() {
                        coordinator.update_devices(kind, preference);
                    }
                }
            });
            devices.append(&choice.row);
            device_choices.push(choice);
        }

        // The person's avatar over their name on a voice call; a video call
        // has the picture itself. Decoration: the heading names them.
        let avatar = crate::style::avatar(title, 96, color);
        avatar.set_halign(gtk::Align::Center);
        avatar.set_margin_top(12);
        avatar.set_visible(!is_video);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
        content.add_css_class("call");
        content.set_margin_top(18);
        content.set_margin_bottom(18);
        content.set_margin_start(18);
        content.set_margin_end(18);
        content.append(&avatar);
        content.append(&person);
        content.append(&call_type);
        content.append(&status);
        content.append(&remote_status);
        content.append(&videos);
        content.append(&actions);
        content.append(&encryption);
        content.append(&devices);
        window.set_content(Some(&content));

        on_click(&accept, &coordinator, |c| c.accept());
        on_click(&decline, &coordinator, |c| c.decline());
        on_click(&end, &coordinator, |c| c.discard(false));
        on_click(&mute, &coordinator, |c| c.toggle_mute());
        on_click(&camera, &coordinator, |c| c.toggle_camera());
        encryption.connect_clicked({
            let coordinator = coordinator.clone();
            let window = window.clone();
            move |_| {
                let Some(coordinator) = coordinator.upgrade() else {
                    return;
                };
                // The emoji themselves, as `set_encryption` stored them, not
                // read back out of the translated label around them.
                let emoji = coordinator
                    .inner
                    .window
                    .borrow()
                    .as_ref()
                    .map(|window| window.encryption_text.borrow().clone())
                    .unwrap_or_default();
                let name = coordinator
                    .inner
                    .active
                    .borrow()
                    .as_ref()
                    .map(|active| active.user_id)
                    .and_then(|user_id| coordinator.inner.session.store.user(user_id))
                    .map(|user| user.full_name())
                    .unwrap_or_default();
                present_encryption_emoji(
                    &window.clone().upcast(),
                    &coordinator.inner.announcer,
                    &emoji,
                    &name,
                );
            }
        });
        window.connect_close_request({
            let coordinator = coordinator.clone();
            move |window| {
                if let Some(coordinator) = coordinator.upgrade() {
                    let live = coordinator
                        .inner
                        .active
                        .borrow()
                        .as_ref()
                        .is_some_and(|active| !active.terminal);
                    if live {
                        coordinator.discard(false);
                        return glib::Propagation::Stop;
                    }
                    // Over, or being canceled: the window may go now, and the
                    // call goes with it rather than staying "in a call" with
                    // no window to come back to.
                    coordinator.release_window(window);
                }
                glib::Propagation::Proceed
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let coordinator = coordinator.clone();
            move |controller, key, _, state| {
                let Some(coordinator) = coordinator.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                let Some(chord) = crate::keymap::chord_of(controller, key, state) else {
                    return glib::Propagation::Proceed;
                };
                if coordinator.answer_key(&chord) {
                    return glib::Propagation::Stop;
                }
                if coordinator
                    .inner
                    .prefs
                    .keymap()
                    .matches(Command::MuteMicrophone, &chord)
                {
                    coordinator.toggle_mute();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        });
        window.add_controller(keys);
        if let Some(owner) = coordinator.upgrade() {
            window.add_controller(escape_to_main_window(
                &owner.inner.parent,
                &owner.inner.announcer,
                &owner.inner.prefs,
            ));
            // Call status is announced while the user is in this window, so
            // it has to be announced *from* this window.
            owner.inner.announcer.add_root(&window);
        }

        Self {
            window,
            avatar,
            person,
            call_type,
            status,
            remote_status,
            encryption,
            encryption_text: RefCell::new(String::new()),
            remote_video,
            local_video,
            accept,
            decline,
            mute,
            camera,
            end,
            devices,
            device_choices,
        }
    }

    /// Names the devices the call now follows, from the devices there are.
    fn show_devices(
        &self,
        inventory: &DeviceInventory,
        microphone: &DevicePreference,
        speaker: &DevicePreference,
        camera: &DevicePreference,
    ) {
        for choice in &self.device_choices {
            let preference = match choice.kind() {
                DeviceKind::Microphone => microphone,
                DeviceKind::Speaker => speaker,
                DeviceKind::Camera => camera,
            };
            choice.show(inventory, preference);
        }
    }

    fn set_remote_status(&self, text: &str) {
        self.remote_status.set_label(text);
        self.remote_status.set_visible(!text.is_empty());
    }

    /// Shows the verification emoji as the button's own name, so tabbing onto
    /// it reads them, and hangs Telegram's explanation off its description.
    /// Activating it opens the same text with a copy button, because reading
    /// four emoji aloud to somebody is easier from a field than from a label.
    fn set_encryption(&self, text: &str, peer_name: &str) {
        *self.encryption_text.borrow_mut() = text.to_owned();
        let label = t!("calls-encryption-key-value", emoji = text);
        let description = tg_summary::call_encryption_description(peer_name);
        self.encryption.set_label(&label);
        self.encryption.update_property(&[
            gtk::accessible::Property::Label(&label),
            gtk::accessible::Property::Description(&description),
        ]);
        self.encryption.set_visible(true);
    }

    fn set_identity(&self, user_id: UserId, is_video: bool, session: &Session) {
        let title = user_name(session, user_id).unwrap_or_else(|| t!("calls-telegram-user"));
        crate::style::set_avatar(
            &self.avatar,
            &title,
            tg_core::appearance::peer_color(user_id),
        );
        self.avatar.set_visible(!is_video);
        self.person.set_label(&title);
        self.call_type.set_label(&call_type_label(is_video));
        self.window
            .set_title(Some(&t!("calls-window-title", name = title.as_str())));
    }
}

/// The line under the person's name: what kind of call this is.
fn call_type_label(is_video: bool) -> String {
    if is_video {
        t!("calls-type-video")
    } else {
        t!("calls-type-voice")
    }
}

/// The shortcuts in force, for a window built against a coordinator it holds
/// weakly. The defaults if the coordinator is already gone, which only a
/// window being torn down could observe.
fn keymap_of(coordinator: &Weak<Coordinator>) -> Rc<Keymap> {
    coordinator
        .upgrade()
        .map(|coordinator| coordinator.inner.prefs.keymap())
        .unwrap_or_default()
}

/// Wires a button to a coordinator method, holding the coordinator weakly:
/// the window outlives a call, and a strong handle here would keep the
/// coordinator alive through it.
pub(crate) fn on_click<C: 'static>(
    button: &gtk::Button,
    owner: &Weak<C>,
    action: impl Fn(&Rc<C>) + 'static,
) {
    let owner = owner.clone();
    button.connect_clicked(move |_| {
        if let Some(owner) = owner.upgrade() {
            action(&owner);
        }
    });
}

/// What a chat can be called with (`tg_core::call::call_offer`), from what
/// the store holds.
pub(crate) fn call_offer(session: &Arc<Session>, chat: &Chat) -> CallOffer {
    let other = chat
        .kind
        .peer_user_id()
        .and_then(|user_id| session.store.user(user_id))
        .map(|user| user.kind);
    tg_core::call::call_offer(
        &chat.kind,
        session.store.my_id(),
        other,
        crate::group_calls::video_chat_entry(session, chat),
    )
}

/// The other person's name as the store knows it, or `None` when there is
/// nothing usable there. What an unnamed peer is called is the caller's
/// choice: a window title says "Telegram user", a sentence that would read
/// oddly with a placeholder in it leaves the name out.
pub(crate) fn user_name(session: &Session, user_id: UserId) -> Option<String> {
    session
        .store
        .user(user_id)
        .map(|user| user.full_name())
        .filter(|name| !name.trim().is_empty())
}

/// The call's verification emoji, in a field that can be selected and
/// copied.
///
/// The same shape as the secret chat's encryption key (`secret.rs`), and for
/// the same reason: the check is performed by reading the value to the other
/// person or pasting it somewhere, which a label cannot do.
fn present_encryption_emoji(
    parent: &gtk::Window,
    announcer: &Announcer,
    emoji: &str,
    peer_name: &str,
) {
    let window = gtk::Window::builder()
        .transient_for(parent)
        .modal(true)
        .title(t!("calls-encryption-key"))
        .default_width(420)
        .build();
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.set_margin_end(12);

    let heading = gtk::Label::builder()
        .label(t!("calls-encryption-heading"))
        .xalign(0.0)
        .wrap(true)
        .css_classes(["title-3"])
        .accessible_role(gtk::AccessibleRole::Heading)
        .build();
    root.append(&heading);

    let description = tg_summary::call_encryption_description(peer_name);
    root.append(
        &gtk::Label::builder()
            .label(&description)
            .xalign(0.0)
            .wrap(true)
            .build(),
    );

    let view = gtk::TextView::builder()
        .editable(false)
        .cursor_visible(true)
        .wrap_mode(gtk::WrapMode::WordChar)
        .build();
    view.buffer().set_text(emoji);
    view.update_property(&[
        gtk::accessible::Property::Label(&t!("calls-encryption-key")),
        gtk::accessible::Property::Description(&description),
    ]);
    root.append(&view);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_halign(gtk::Align::End);
    let copy = gtk::Button::with_label(&t!("calls-copy-key"));
    let close = gtk::Button::with_label(&t!("common-close"));
    buttons.append(&copy);
    buttons.append(&close);
    root.append(&buttons);
    window.set_child(Some(&root));

    let copied = emoji.to_owned();
    let announcer_copy = announcer.clone();
    copy.connect_clicked(move |button| {
        button.clipboard().set_text(&copied);
        announcer_copy.announce(Class::Chatter, &t!("calls-encryption-copied"));
    });
    crate::widgets::close_on_click(&close, &window);
    focus::wire_escape(&window);
    // While this dialog is up it is the active toplevel, so the call window
    // registered with the announcer is not: without this, "Encryption key
    // copied" would be emitted from the shell window the user is not in.
    announcer.add_root(&window);
    window.present();
    view.grab_focus();
}

/// Escape in a call window: back to Lingram, with the call untouched.
///
/// Deliberately a **bubble**-phase controller, unlike the mute shortcut above
/// it. Escape belongs to whatever is innermost — a device drop-down's popup,
/// a participant menu — and only means "leave the call window" once nothing
/// inside has claimed it. A capture-phase handler would take Escape away from
/// an open combobox, which is the same class of bug as a role that lies about
/// the keyboard.
pub(crate) fn escape_to_main_window(
    parent: &gtk::Window,
    announcer: &Announcer,
    prefs: &Prefs,
) -> gtk::EventControllerKey {
    let keys = gtk::EventControllerKey::new();
    let parent = parent.clone();
    let announcer = announcer.clone();
    let prefs = prefs.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key != gtk::gdk::Key::Escape {
            return glib::Propagation::Proceed;
        }
        return_to_main_window(&parent, &announcer, &prefs);
        glib::Propagation::Stop
    });
    keys
}

/// Presents the main window and says the call survived it.
///
/// The call is a window, not a mode — reading and answering messages during
/// one is ordinary use. Escape here must therefore never be mistaken for
/// hanging up, so it says what it did and what it did not do.
pub(crate) fn return_to_main_window(parent: &gtk::Window, announcer: &Announcer, prefs: &Prefs) {
    parent.present();
    announcer.announce(
        Class::Info,
        &tg_summary::call_still_running(&prefs.keymap()),
    );
}

/// One device chooser in a call window: a button that opens a menu of the
/// devices, with the current one checked.
///
/// Deliberately **not** a `gtk::DropDown`. A combo box is a closed list whose
/// value changes as the arrow keys move through it, so on the keyboard every
/// device between here and the one wanted is selected on the way past — in a
/// call window that means the microphone or speaker is really switched, mid
/// call, several times. A menu button commits nothing until an item is
/// activated, exposes `has popup` and an expanded state, and is the same
/// widget the navigation menu already uses. The button's own label is the
/// answer ("Microphone: Built-in Audio"), so the current device is read
/// without opening anything.
pub(crate) struct DeviceChoice {
    pub row: gtk::Box,
    button: gtk::MenuButton,
    menu: gio::Menu,
    action: gio::SimpleAction,
    kind: DeviceKind,
    /// What each menu item stands for, by position: `None` is the system
    /// default. Replaced with the menu when the devices change.
    choices: Rc<RefCell<Vec<Option<MediaDevice>>>>,
}

impl DeviceChoice {
    pub fn kind(&self) -> DeviceKind {
        self.kind
    }

    /// Called with the new preference whenever a menu item is activated.
    /// Never fires for the item that is already current, so re-choosing the
    /// device in use does not restart the stream.
    pub fn connect_selected(&self, on_change: impl Fn(DevicePreference) + 'static) {
        let button = self.button.clone();
        let kind = self.kind;
        let choices = Rc::clone(&self.choices);
        self.action.connect_activate(move |action, target| {
            let Some(index) = target.and_then(glib::Variant::get::<i32>) else {
                return;
            };
            if action.state().and_then(|state| state.get::<i32>()) == Some(index) {
                return;
            }
            let Some(choice) = usize::try_from(index)
                .ok()
                .and_then(|index| choices.borrow().get(index).cloned())
            else {
                return;
            };
            action.set_state(&index.to_variant());
            let preference = choice.map(|device| device.preference()).unwrap_or_default();
            set_device_label(&button, kind, &device_label_name(&preference, None));
            on_change(preference);
        });
    }

    /// Shows `preference` as the call's device, from the devices there are
    /// now. The call can move without this menu: Settings changed, or a
    /// device came or went. The button must still name the device the call
    /// follows, and the menu offer a device plugged in since it was built.
    pub fn show(&self, inventory: &DeviceInventory, preference: &DevicePreference) {
        let choices = choices_for(inventory, self.kind);
        if *self.choices.borrow() != choices {
            fill_device_menu(&self.menu, &choices);
            *self.choices.borrow_mut() = choices;
        }
        let choices = self.choices.borrow();
        let selected = selected_choice(&choices, preference);
        self.action.set_state(&selected.unwrap_or(-1).to_variant());
        set_device_label(
            &self.button,
            self.kind,
            &device_label_name(preference, Some(&choices[..])),
        );
    }
}

/// The menu's items: the system default first, then every device of `kind`.
fn choices_for(inventory: &DeviceInventory, kind: DeviceKind) -> Vec<Option<MediaDevice>> {
    let mut choices = vec![None];
    choices.extend(inventory.list(kind).iter().cloned().map(Some));
    choices
}

/// The item that is `preference`: the first for the system default, none
/// for a device that is not connected.
fn selected_choice(choices: &[Option<MediaDevice>], preference: &DevicePreference) -> Option<i32> {
    if preference.follows_system() {
        return Some(0);
    }
    choices
        .iter()
        .position(|choice| {
            choice
                .as_ref()
                .is_some_and(|device| device.id() == preference.id)
        })
        .and_then(|index| i32::try_from(index).ok())
}

fn fill_device_menu(menu: &gio::Menu, choices: &[Option<MediaDevice>]) {
    menu.remove_all();
    for (index, choice) in choices.iter().enumerate() {
        let name = device_name(choice.as_ref());
        let item = gio::MenuItem::new(Some(&name), None);
        item.set_action_and_target_value(Some("device.choose"), Some(&(index as i32).to_variant()));
        menu.append_item(&item);
    }
}

/// How the button names `preference`. A chosen device that is not connected
/// keeps its name, followed by "not connected", as Settings shows it: it is
/// still the choice, and the call goes back to it when it returns. `choices`
/// is `None` when the device was just picked from the menu, so is present.
fn device_label_name(
    preference: &DevicePreference,
    choices: Option<&[Option<MediaDevice>]>,
) -> String {
    if preference.follows_system() {
        return t!("calls-device-system-default");
    }
    let name = if preference.name.trim().is_empty() {
        t!("calls-device-unnamed")
    } else {
        preference.name.clone()
    };
    match choices {
        Some(choices) if selected_choice(choices, preference).is_none() => {
            t!("settings-device-not-connected", device = name.as_str())
        }
        _ => name,
    }
}

/// The button's visible label and its accessible name, kept identical: the
/// name *is* the current answer, so a screen reader and the screen agree.
fn set_device_label(button: &gtk::MenuButton, kind: DeviceKind, name: &str) {
    let label = match kind {
        DeviceKind::Microphone => t!("calls-device-microphone", name = name),
        DeviceKind::Speaker => t!("calls-device-speaker", name = name),
        DeviceKind::Camera => t!("calls-device-camera", name = name),
    };
    button.set_label(&label);
    button.update_property(&[gtk::accessible::Property::Label(&label)]);
}

/// A device as a menu names it; the first item of every menu is the
/// system's own choice rather than a device.
fn device_name(device: Option<&MediaDevice>) -> String {
    device.map_or_else(
        || t!("calls-device-system-default"),
        |device| device.name.clone(),
    )
}

pub(crate) fn device_choice(
    inventory: &DeviceInventory,
    kind: DeviceKind,
    preference: &DevicePreference,
) -> DeviceChoice {
    // A stateful action with an integer target is what makes the menu a real
    // radio group: `GtkPopoverMenu` gives each item the "radio menu item"
    // role and the checked state, so the screen reader says which device is
    // in use without the label having to repeat it.
    let action =
        gio::SimpleAction::new_stateful("choose", Some(glib::VariantTy::INT32), &0.to_variant());
    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&action);

    let menu = gio::Menu::new();
    let button = gtk::MenuButton::builder()
        .menu_model(&menu)
        .hexpand(true)
        .halign(gtk::Align::Fill)
        .build();
    button.insert_action_group("device", Some(&actions));
    crate::menu::keep_focus_in_button_menu(&button);
    button.update_property(&[gtk::accessible::Property::Description(&match kind {
        DeviceKind::Microphone => t!("calls-device-microphone-description"),
        DeviceKind::Speaker => t!("calls-device-speaker-description"),
        DeviceKind::Camera => t!("calls-device-camera-description"),
    })]);

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&button);
    let choice = DeviceChoice {
        row,
        button,
        menu,
        action,
        kind,
        choices: Rc::new(RefCell::new(Vec::new())),
    };
    choice.show(inventory, preference);
    choice
}

fn set_picture_rgba(picture: &gtk::Picture, width: u16, height: u16, rgba: Vec<u8>) {
    let bytes = glib::Bytes::from_owned(rgba);
    let texture = gtk::gdk::MemoryTexture::new(
        width as i32,
        height as i32,
        gtk::gdk::MemoryFormat::R8g8b8a8,
        &bytes,
        width as usize * 4,
    );
    picture.set_paintable(Some(&texture));
}

fn i420_to_rgba(frame: &VideoFrame) -> Option<(u16, u16, Vec<u8>)> {
    let width = frame.width as usize;
    let height = frame.height as usize;
    if width == 0 || height == 0 || !width.is_multiple_of(2) || !height.is_multiple_of(2) {
        return None;
    }
    let y_size = width.checked_mul(height)?;
    let uv_size = (width / 2).checked_mul(height / 2)?;
    if frame.data.len() < y_size.checked_add(uv_size.checked_mul(2)?)? {
        return None;
    }
    let rotation = frame.rotation % 360;
    let (out_width, out_height) = if matches!(rotation, 90 | 270) {
        (height, width)
    } else {
        (width, height)
    };
    let mut rgba = vec![0_u8; out_width.checked_mul(out_height)?.checked_mul(4)?];
    for out_y in 0..out_height {
        for out_x in 0..out_width {
            let (x, y) = match rotation {
                90 => (out_y, height - 1 - out_x),
                180 => (width - 1 - out_x, height - 1 - out_y),
                270 => (width - 1 - out_y, out_x),
                _ => (out_x, out_y),
            };
            let yy = frame.data[y * width + x] as i32;
            let uv_index = (y / 2) * (width / 2) + x / 2;
            let u = frame.data[y_size + uv_index] as i32 - 128;
            let v = frame.data[y_size + uv_size + uv_index] as i32 - 128;
            let c = (yy - 16).max(0);
            let r = (298 * c + 409 * v + 128) >> 8;
            let g = (298 * c - 100 * u - 208 * v + 128) >> 8;
            let b = (298 * c + 516 * u + 128) >> 8;
            let offset = (out_y * out_width + out_x) * 4;
            rgba[offset] = r.clamp(0, 255) as u8;
            rgba[offset + 1] = g.clamp(0, 255) as u8;
            rgba[offset + 2] = b.clamp(0, 255) as u8;
            rgba[offset + 3] = 255;
        }
    }
    Some((out_width as u16, out_height as u16, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn call_window_wording_reads_in_turkish() {
        assert_eq!(call_type_label(true), "Video call");
        assert_eq!(t!("calls-window-title", name = "Ayşe"), "Call with Ayşe");
        assert_eq!(
            t!("calls-device-speaker", name = "USB headset"),
            "Speaker: USB headset"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(call_type_label(false), "Sesli arama");
            assert_eq!(t!("calls-window-title", name = "Ayşe"), "Ayşe ile arama");
            assert_eq!(
                t!(
                    "calls-device-microphone",
                    name = t!("calls-device-system-default")
                ),
                "Mikrofon: Sistem varsayılanı"
            );
            assert_eq!(
                t!("calls-failed-detail", error = "USER_BUSY"),
                "Arama başarısız oldu: USER_BUSY"
            );
        });
    }

    #[test]
    fn i420_frame_is_copied_to_opaque_rgba() {
        let frame = VideoFrame {
            width: 2,
            height: 2,
            rotation: 0,
            data: vec![235, 235, 235, 235, 128, 128],
        };
        let (width, height, rgba) = i420_to_rgba(&frame).expect("valid frame");
        assert_eq!((width, height), (2, 2));
        assert_eq!(rgba.len(), 16);
        assert!(rgba.as_chunks::<4>().0.iter().all(|pixel| pixel[3] == 255));
    }

    #[test]
    fn ninety_degree_video_rotation_swaps_dimensions() {
        let frame = VideoFrame {
            width: 2,
            height: 4,
            rotation: 90,
            data: vec![128; 12],
        };
        let (width, height, _) = i420_to_rgba(&frame).expect("valid frame");
        assert_eq!((width, height), (4, 2));
    }

    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    /// CPU consumed by this process so far, user plus system.
    fn cpu_time() -> Duration {
        // SAFETY: `getrusage` writes only into `usage`, which is a valid,
        // fully-initialized `libc::rusage` for the duration of the call.
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) } != 0 {
            return Duration::ZERO;
        }
        let seconds = |t: libc::timeval| {
            Duration::from_secs(t.tv_sec as u64) + Duration::from_micros(t.tv_usec as u64)
        };
        seconds(usage.ru_utime) + seconds(usage.ru_stime)
    }

    /// Runs the main loop for `window` with `timers` no-op poll callbacks
    /// installed, and reports the CPU it cost.
    fn idle_cost(timers: &[u64], window: Duration) -> Duration {
        // A context of this measurement's own, not the default one.
        //
        // `gtk::init` acquires the default main context and deliberately leaks
        // the acquisition (gtk4 `rt.rs`, and the issue it cites), so once any
        // test in this binary has initialised GTK no other thread can ever take
        // that context again — which is a permanent claim, not a race a lock
        // could serialise. Nothing here needs the *default* context: what is
        // being measured is what N repeating timeout sources cost a running
        // loop, and that is the same on any context.
        // Serialised with the other diagnostics as well: this one pins a core
        // for five seconds, and a measurement of idle cost is worth nothing
        // taken while something else is loading a media library beside it.
        let _globals = crate::process_globals::lock();
        let context = glib::MainContext::new();
        let _guard = context.acquire().expect("private main context");

        let mut sources = Vec::new();
        for &interval in timers {
            // What an always-on `poll_native` did on a coordinator holding no
            // call: upgrade the weak handle, find no active call, return.
            // `Arc` rather than `Rc` only because a source attached to a named
            // context carries a `Send` closure; the work is the same.
            let active: Arc<Mutex<Option<u32>>> = Arc::new(Mutex::new(None));
            let weak = Arc::downgrade(&active);
            std::mem::forget(active);
            let source = glib::timeout_source_new(
                Duration::from_millis(interval),
                None,
                glib::Priority::DEFAULT,
                move || match weak.upgrade() {
                    Some(active) => {
                        let _ = active.lock().expect("idle probe").is_some();
                        glib::ControlFlow::Continue
                    }
                    None => glib::ControlFlow::Break,
                },
            );
            source.attach(Some(&context));
            // The `Source`, not its `SourceId`: `SourceId::remove` looks the
            // source up in the *default* context and would not find one
            // attached anywhere else.
            sources.push(source);
        }

        let done = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&done);
        glib::timeout_source_new(window, None, glib::Priority::DEFAULT, move || {
            flag.store(true, Ordering::Release);
            glib::ControlFlow::Break
        })
        .attach(Some(&context));

        let before = cpu_time();
        // Blocking iteration: with no polling timers installed this sleeps
        // through the whole window, which is the point of the comparison.
        while !done.load(Ordering::Acquire) {
            context.iteration(true);
        }
        let cost = cpu_time().saturating_sub(before);

        for source in sources {
            source.destroy();
        }
        cost
    }

    #[test]
    #[ignore = "measurement: idle CPU cost of always-on native-callback polling"]
    fn measure_idle_call_polling() {
        // One private-call and one video-chat coordinator per account, at the
        // four-account cap: the timers an idle application used to run.
        const ACCOUNTS: usize = 4;
        let window = Duration::from_secs(5);

        let mut always_on = Vec::new();
        for _ in 0..ACCOUNTS {
            always_on.push(33);
            always_on.push(50);
        }

        let idle = idle_cost(&[], window);
        let polling = idle_cost(&always_on, window);

        eprintln!("idle main loop, {window:?}, no polling timers: {idle:?} CPU");
        eprintln!(
            "idle main loop, {window:?}, {} polling timers: {polling:?} CPU",
            always_on.len()
        );
    }

    fn microphone(id: &str) -> MediaDevice {
        MediaDevice {
            name: format!("{id} microphone"),
            metadata: format!(r#"{{"id":"{id}"}}"#),
        }
    }

    fn choice_state(choice: &DeviceChoice) -> Option<i32> {
        choice.action.state().and_then(|state| state.get::<i32>())
    }

    fn choice_label(choice: &DeviceChoice) -> String {
        choice
            .button
            .label()
            .map(|label| label.to_string())
            .unwrap_or_default()
    }

    /// The call can move to another device without its window's menu: a
    /// Settings change, a device that came or went. The button is the
    /// answer to "which device", so it has to follow, and a device plugged
    /// in mid-call has to be offered.
    #[test]
    #[ignore = "requires a display"]
    fn a_device_menu_follows_the_call_and_the_devices_there_are() {
        crate::process_globals::with_gtk(|| {
            let built_in = microphone("built-in");
            let headset = microphone("headset");
            let mut inventory = DeviceInventory {
                microphones: vec![built_in.clone()],
                ..DeviceInventory::default()
            };
            let choice = device_choice(&inventory, DeviceKind::Microphone, &built_in.preference());
            assert_eq!(choice_label(&choice), "Microphone: built-in microphone");
            assert_eq!(choice_state(&choice), Some(1));
            assert_eq!(choice.menu.n_items(), 2);

            // Plugged in, then chosen in Settings.
            inventory.microphones.push(headset.clone());
            choice.show(&inventory, &headset.preference());
            assert_eq!(choice.menu.n_items(), 3, "the new device is offered");
            assert_eq!(choice_label(&choice), "Microphone: headset microphone");
            assert_eq!(
                choice.button.accessible_role(),
                gtk::AccessibleRole::Button,
                "still the same control"
            );
            assert_eq!(choice_state(&choice), Some(2));

            // Unplugged: still the choice, named as Settings names it.
            inventory.microphones.pop();
            choice.show(&inventory, &headset.preference());
            assert_eq!(choice.menu.n_items(), 2);
            assert_eq!(
                choice_label(&choice),
                "Microphone: headset microphone, not connected"
            );
            assert_eq!(
                choice_state(&choice),
                Some(-1),
                "no item claims to be in use"
            );

            choice.show(&inventory, &DevicePreference::default());
            assert_eq!(choice_label(&choice), "Microphone: System default");
            assert_eq!(choice_state(&choice), Some(0));
        });
    }
}
