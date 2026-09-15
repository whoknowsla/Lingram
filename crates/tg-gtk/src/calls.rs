//! One-to-one call coordinator and accessible call window.
//!
//! Unigram's lifecycle is preserved: one active private call, a separate
//! incoming/outgoing window, TDLib signaling bridged to tgcalls, and distinct
//! sounds for ringing/connecting/busy/end/failure. Screen sharing is
//! deliberately absent.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::gio;
use tg_core::events::{EventFilter, SemanticEvent};
use tg_core::settings::DevicePreference;
use tg_core::types::{Call, CallDiscardReason, CallId, CallState, UserId};
use tg_core::Session;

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
    native: Result<NativeLibrary, String>,
    sounds: CallSounds,
    active: RefCell<Option<ActiveCall>>,
    /// Mirror of `active.is_some()`, kept so a change can be reported once
    /// rather than on every update that touches the call.
    busy: BusyBroadcast,
    /// Outgoing requests canceled before `createCall` returned an id.
    canceled_outgoing: RefCell<std::collections::HashSet<UserId>>,
    window: RefCell<Option<CallWindow>>,
    events_task: RefCell<Option<glib::JoinHandle<()>>>,
    /// Whether the native-engine drain timer is currently installed.
    polling: Cell<bool>,
}

struct ActiveCall {
    id: CallId,
    user_id: UserId,
    is_outgoing: bool,
    is_video: bool,
    muted: bool,
    camera_enabled: bool,
    microphone: DevicePreference,
    speaker: DevicePreference,
    camera: DevicePreference,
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
            user_id,
            is_outgoing: true,
            is_video,
            muted: false,
            camera_enabled: is_video,
            microphone: settings.audio_input,
            speaker: settings.audio_output,
            camera: settings.call_camera,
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
                native,
                sounds: CallSounds::new(audio),
                active: RefCell::new(None),
                busy: BusyBroadcast::default(),
                canceled_outgoing: RefCell::new(std::collections::HashSet::new()),
                window: RefCell::new(None),
                events_task: RefCell::new(None),
                polling: Cell::new(false),
            }),
        });
        coordinator.subscribe();
        coordinator.follow_audio_devices(audio);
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
        if let Some(window) = self.inner.window.borrow_mut().take() {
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
    fn follow_audio_devices(self: &Rc<Self>, audio: &crate::audio::Audio) {
        let weak = Rc::downgrade(self);
        let audio = audio.clone();
        let listener_audio = audio.clone();
        audio.connect_changed(move || {
            let Some(coordinator) = weak.upgrade() else {
                return;
            };
            coordinator.reapply_devices(&listener_audio);
        });
    }

    fn reapply_devices(&self, audio: &crate::audio::Audio) {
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
        let microphone_preference = audio.preference(crate::audio::Direction::Input);
        let speaker_preference = audio.preference(crate::audio::Direction::Output);
        let mut active_ref = self.inner.active.borrow_mut();
        let Some(active) = active_ref.as_mut() else {
            return;
        };
        // `next_devices` decides both whether there is anything to move to
        // and whether moving is an improvement; a hardware list that changed
        // around the devices in use is not a reason to touch the call.
        let Some((microphone, speaker)) = next_devices(
            &inventory,
            &microphone_preference,
            &speaker_preference,
            active.applied_microphone.as_ref(),
            active.applied_speaker.as_ref(),
        ) else {
            return;
        };
        active.microphone = microphone_preference;
        active.speaker = speaker_preference;
        let camera = selected_device(Some(native), DeviceKind::Camera, &active.camera);
        let microphone = microphone.or_else(|| active.applied_microphone.clone());
        let speaker = speaker.or_else(|| active.applied_speaker.clone());
        self.send_devices(active, microphone, speaker, camera);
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
            active.camera_enabled,
        );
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

    pub fn start_outgoing(self: &Rc<Self>, user_id: UserId, is_video: bool) {
        if self.inner.active.borrow().is_some() {
            self.inner
                .announcer
                .announce(Class::Urgent, "A call is already in progress");
            if let Some(window) = self.inner.window.borrow().as_ref() {
                window.window.present();
            }
            return;
        }
        let protocol = match &self.inner.native {
            Ok(native) => native.protocol().clone(),
            Err(error) => {
                self.inner.announcer.announce(Class::Urgent, error);
                return;
            }
        };
        self.inner.canceled_outgoing.borrow_mut().remove(&user_id);
        *self.inner.active.borrow_mut() =
            Some(ActiveCall::pending(user_id, is_video, &self.inner.prefs));
        self.poll_native();
        self.notify_busy();
        self.ensure_window(user_id, is_video);
        self.set_status(if is_video {
            "Starting video call"
        } else {
            "Starting voice call"
        });
        self.show_outgoing_controls();

        let weak = Rc::downgrade(self);
        let session = Arc::clone(&self.inner.session);
        glib::spawn_future_local(async move {
            match session.create_call(user_id, &protocol, is_video).await {
                Ok(call_id) if call_id != 0 => {
                    if let Some(coordinator) = weak.upgrade() {
                        let canceled = coordinator
                            .inner
                            .canceled_outgoing
                            .borrow()
                            .contains(&user_id);
                        if canceled {
                            let _ = session.discard_call(call_id, false, 0, is_video).await;
                            coordinator.close();
                            return;
                        }
                        if let Some(active) = coordinator.inner.active.borrow_mut().as_mut() {
                            if active.user_id == user_id && active.id == 0 {
                                active.id = call_id;
                            }
                        }
                        if let Some(call) = coordinator.inner.session.store.call(call_id) {
                            coordinator.apply_call(call);
                        }
                    }
                }
                Ok(_) => {
                    if let Some(coordinator) = weak.upgrade() {
                        coordinator.fail("Telegram did not return a call identifier");
                    }
                }
                Err(error) => {
                    if let Some(coordinator) = weak.upgrade() {
                        coordinator.fail(&format!("The call could not be started: {error}"));
                    }
                }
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
    /// mute from any window, and Ctrl+Shift+C back into the call window.
    /// Returns whether the key was taken.
    ///
    /// The shell asks this from the main window and from split view's
    /// conversation window, for every account — an incoming call belongs to
    /// whichever account it rang on, not the one on screen.
    pub fn handle_shell_key(
        self: &Rc<Self>,
        key: gtk::gdk::Key,
        state: gtk::gdk::ModifierType,
    ) -> bool {
        if self.inner.active.borrow().is_none() {
            return false;
        }
        if self.answer_key(key, state) {
            return true;
        }
        if is_mute_shortcut(key, state) {
            self.toggle_mute();
            return true;
        }
        if is_call_window_shortcut(key, state) {
            if let Some(window) = self.inner.window.borrow().as_ref() {
                window.window.present();
                return true;
            }
        }
        false
    }

    /// Ctrl+Shift+A answers and Ctrl+Shift+D declines, but only while the
    /// call is ringing. Returns whether the key was taken.
    ///
    /// Outside that moment the keys are not the call's: Ctrl+Shift+A is
    /// Attach in an open conversation, and it has to reach it. Inside it the
    /// call wins, because these handlers capture at the window, above
    /// everything that window holds.
    fn answer_key(self: &Rc<Self>, key: gtk::gdk::Key, state: gtk::gdk::ModifierType) -> bool {
        let answer = is_answer_shortcut(key, state);
        if !answer && !is_decline_shortcut(key, state) {
            return false;
        }
        if !self.awaits_answer() {
            return false;
        }
        // Said, because the key may come from a window the call is not in,
        // where the status line changing is nothing the user can hear.
        if answer {
            self.accept();
            self.inner.announcer.announce(Class::Info, "Accepting call");
        } else {
            self.decline();
            self.inner.announcer.announce(Class::Info, "Call declined");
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
        let canceled_before_creation = call.is_outgoing
            && self
                .inner
                .canceled_outgoing
                .borrow()
                .contains(&call.user_id);
        if canceled_before_creation {
            if call.state.is_terminal() {
                self.inner
                    .canceled_outgoing
                    .borrow_mut()
                    .remove(&call.user_id);
                return;
            }
            let session = Arc::clone(&self.inner.session);
            let call_id = call.id;
            let is_video = call.is_video;
            glib::spawn_future_local(async move {
                let _ = session.discard_call(call_id, false, 0, is_video).await;
            });
            self.close();
            return;
        }
        let active_identity = self
            .inner
            .active
            .borrow()
            .as_ref()
            .map(|active| (active.id, active.user_id));
        if let Some((active_id, active_user)) = active_identity {
            let is_pending_outgoing = active_id == 0 && active_user == call.user_id;
            if active_id != call.id && !is_pending_outgoing {
                if !call.is_outgoing && !call.state.is_terminal() {
                    // Unigram declines a second incoming call as busy.
                    let session = Arc::clone(&self.inner.session);
                    glib::spawn_future_local(async move {
                        let _ = session.discard_call(call.id, true, 0, call.is_video).await;
                    });
                }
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
                    self.set_status(if *is_received {
                        "Ringing"
                    } else if *is_created {
                        "Waiting for the other person"
                    } else {
                        "Requesting call"
                    });
                    self.inner.sounds.play(CallEffect::Ringback);
                } else {
                    self.show_incoming_controls();
                    self.set_status(if call.is_video {
                        "Incoming video call"
                    } else {
                        "Incoming voice call"
                    });
                    self.inner.sounds.play(CallEffect::Incoming);
                    self.inner.announcer.announce(
                        Class::Urgent,
                        if call.is_video {
                            "Incoming video call"
                        } else {
                            "Incoming voice call"
                        },
                    );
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
                self.set_status("Exchanging encryption keys");
            }
            CallState::Ready { emojis, .. } => {
                self.show_active_controls();
                self.set_status("Connecting");
                self.show_encryption(emojis);
                self.inner.sounds.play(CallEffect::Connecting);
                self.start_media(&call);
            }
            CallState::HangingUp => self.set_status("Ending call"),
            CallState::Discarded { reason } => self.finish(*reason),
            CallState::Error { message, .. } => {
                let message = if message.is_empty() {
                    "The call failed".to_owned()
                } else {
                    format!("The call failed: {message}")
                };
                self.fail(&message);
            }
            CallState::Unsupported(_) => self.fail("This call state is not supported"),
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
        match native.start(call, &active.microphone, &active.speaker, &active.camera) {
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
                self.fail(&format!("Call media could not start: {error}"));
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
                    self.set_status("Connecting");
                }
                NativeEvent::Connection(ConnectionState::Connected) => {
                    self.inner.sounds.stop();
                    if let Some(active) = self.inner.active.borrow_mut().as_mut() {
                        active.connected_at.get_or_insert_with(Instant::now);
                    }
                    self.set_status("Call connected");
                    self.inner.announcer.announce(Class::Info, "Call connected");
                }
                NativeEvent::Connection(ConnectionState::Failed) => {
                    self.fail("The call connection failed");
                    self.discard(true);
                }
                NativeEvent::Connection(ConnectionState::Closed) => {
                    self.set_status("Call ended");
                }
                NativeEvent::RemoteMedia(change) => self.remote_media_changed(change),
                // The engine's own answer about this call's outgoing media.
                // Only a real change is spoken: a refused mute or camera
                // toggle leaves the state where it was, and `ControlFailed` is
                // what reports that.
                NativeEvent::MediaApplied {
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
                                let camera_changed = camera_enabled.is_some_and(|enabled| {
                                    let changed = active.camera_enabled != enabled;
                                    active.camera_enabled = enabled;
                                    changed
                                });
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
                    self.inner.announcer.announce(
                        Class::Urgent,
                        tg_summary::call_control_failed(summary_control(control)),
                    );
                }
                // Only a group call negotiates through a join payload or a
                // presentation; a one-to-one call produces neither.
                NativeEvent::JoinPayload { .. }
                | NativeEvent::PresentationPayload { .. }
                | NativeEvent::PresentationStarted => {}
                NativeEvent::Error(error) => {
                    self.fail(&format!("Call media failed: {error}"));
                    self.discard(true);
                }
            }
        }
        if let Some(window) = self.inner.window.borrow().as_ref() {
            if let Some(frame) = frames.0 {
                set_picture_frame(&window.local_video, frame);
            }
            if let Some(frame) = frames.1 {
                set_picture_frame(&window.remote_video, frame);
            }
        }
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
    /// the same four, nobody is between you. Unigram shows them as soon as
    /// the call is established and explains them in a popup; the check is
    /// worthless if the user never learns it is there, so it is announced
    /// rather than left to be found by tabbing.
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
            let title =
                user_name(&self.inner.session, user_id).unwrap_or_else(|| "Telegram user".into());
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
        self.set_status("Accepting call");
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
                    coordinator.fail(&format!("The call could not be accepted: {error}"));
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
            if let Some(active) = self.inner.active.borrow_mut().as_mut() {
                active.terminal = true;
                self.inner
                    .canceled_outgoing
                    .borrow_mut()
                    .insert(active.user_id);
            }
            self.set_status("Canceling call");
            return;
        }
        self.set_status("Ending call");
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
            window.mute.set_label(if muted { "Unmute" } else { "Mute" });
            window.mute.update_property(&[
                gtk::accessible::Property::Label(if muted {
                    "Unmute microphone"
                } else {
                    "Mute microphone"
                }),
                gtk::accessible::Property::Description("Shortcut: Control Shift M"),
            ]);
        }
        let message = if muted {
            "Microphone muted"
        } else {
            "Microphone unmuted"
        };
        self.inner.announcer.announce(Class::Info, message);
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
        let requested = !active.camera_enabled;
        // The description the engine is handed is built from this field, so it
        // has to carry the request; `MediaApplied` puts back whatever the
        // engine really did.
        active.camera_enabled = requested;
        let has_engine = active.engine.is_some();
        self.push_devices(active);
        drop(active_ref);
        // Before the engine exists there is nothing transmitting, so the state
        // is simply recorded and carried in when media starts.
        if !has_engine {
            self.show_camera_state(requested);
        }
    }

    /// Puts the engine's answer on the camera button and says it.
    fn show_camera_state(&self, enabled: bool) {
        if let Some(window) = self.inner.window.borrow().as_ref() {
            window.camera.set_label(if enabled {
                "Turn camera off"
            } else {
                "Turn camera on"
            });
            window.local_video.set_visible(enabled);
        }
        self.inner.announcer.announce(
            Class::Info,
            if enabled { "Camera on" } else { "Camera off" },
        );
    }

    fn update_devices(&self, kind: DeviceKind, preference: DevicePreference) {
        let mut active_ref = self.inner.active.borrow_mut();
        let Some(active) = active_ref.as_mut() else {
            return;
        };
        match kind {
            DeviceKind::Microphone => active.microphone = preference,
            DeviceKind::Speaker => active.speaker = preference,
            DeviceKind::Camera => active.camera = preference,
        }
        self.push_devices(active);
        drop(active_ref);
        self.inner
            .announcer
            .announce(Class::Info, "Call device changed");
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
            self.set_status("Call declined");
        } else {
            self.inner.sounds.play(CallEffect::End);
            self.set_status(if matches!(reason, CallDiscardReason::Missed) {
                "Missed call"
            } else {
                "Call ended"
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
        let call_id = {
            let mut active_ref = self.inner.active.borrow_mut();
            let Some(active) = active_ref.as_mut() else {
                return;
            };
            if active.terminal {
                return;
            }
            active.terminal = true;
            active.engine.take();
            active.id
        };
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_millis(1800), move || {
            if let Some(coordinator) = weak.upgrade() {
                let still_same = coordinator
                    .inner
                    .active
                    .borrow()
                    .as_ref()
                    .is_some_and(|active| active.id == call_id && active.terminal);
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
        if let Some(window) = self.inner.window.borrow_mut().take() {
            window.window.close();
        }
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
}

impl CallWindow {
    #[allow(clippy::too_many_arguments)]
    fn new(
        application: &adw::Application,
        title: &str,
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
            .title(format!("Call with {title}"))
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
            .label(if is_video { "Video call" } else { "Voice call" })
            .css_classes(["dim-label"])
            .build();
        let status = gtk::Label::builder()
            .label("Preparing call")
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
            .label("Encryption key")
            .visible(false)
            .build();

        let remote_video = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Contain)
            .can_shrink(true)
            .vexpand(true)
            .visible(is_video)
            .build();
        remote_video.update_property(&[
            gtk::accessible::Property::Label("Remote video"),
            gtk::accessible::Property::Description("Video from the other call participant"),
        ]);
        let local_video = gtk::Picture::builder()
            .content_fit(gtk::ContentFit::Contain)
            .can_shrink(true)
            .halign(gtk::Align::End)
            .visible(is_video)
            .build();
        local_video.set_size_request(180, 120);
        local_video.update_property(&[
            gtk::accessible::Property::Label("Camera preview"),
            gtk::accessible::Property::Description("Your outgoing camera video"),
        ]);
        let videos = gtk::Overlay::new();
        videos.set_child(Some(&remote_video));
        videos.add_overlay(&local_video);
        videos.set_visible(is_video);
        videos.set_vexpand(is_video);

        let accept = gtk::Button::builder()
            .label("Accept")
            .css_classes(["suggested-action"])
            .build();
        accept.update_property(&[
            gtk::accessible::Property::Label("Accept call"),
            gtk::accessible::Property::Description("Shortcut: Control Shift A"),
        ]);
        let decline = gtk::Button::builder()
            .label("Decline")
            .css_classes(["destructive-action"])
            .build();
        decline.update_property(&[
            gtk::accessible::Property::Label("Decline call"),
            gtk::accessible::Property::Description("Shortcut: Control Shift D"),
        ]);
        let mute = gtk::Button::builder().label("Mute").visible(false).build();
        mute.update_property(&[
            gtk::accessible::Property::Label("Mute microphone"),
            gtk::accessible::Property::Description("Shortcut: Control Shift M"),
        ]);
        let camera = gtk::Button::builder()
            .label("Turn camera off")
            .visible(false)
            .build();
        camera.update_property(&[gtk::accessible::Property::Label("Turn camera off")]);
        let end = gtk::Button::builder()
            .label("End call")
            .css_classes(["destructive-action"])
            .visible(false)
            .build();
        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        actions.set_halign(gtk::Align::Center);
        actions.append(&accept);
        actions.append(&decline);
        actions.append(&mute);
        actions.append(&camera);
        actions.append(&end);

        let devices = gtk::Box::new(gtk::Orientation::Vertical, 6);
        devices.set_visible(false);
        for (kind, label, preference) in [
            (DeviceKind::Microphone, "Microphone", microphone),
            (DeviceKind::Speaker, "Speaker", speaker),
            (DeviceKind::Camera, "Camera", camera_preference),
        ] {
            if kind == DeviceKind::Camera && !is_video {
                continue;
            }
            let choice = device_choice(inventory, kind, label, preference);
            choice.connect_selected({
                let coordinator = coordinator.clone();
                move |preference| {
                    if let Some(coordinator) = coordinator.upgrade() {
                        coordinator.update_devices(kind, preference);
                    }
                }
            });
            devices.append(&choice.row);
        }

        let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
        content.set_margin_top(18);
        content.set_margin_bottom(18);
        content.set_margin_start(18);
        content.set_margin_end(18);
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
            move |button| {
                let Some(coordinator) = coordinator.upgrade() else {
                    return;
                };
                let text = button
                    .label()
                    .map(|label| label.to_string())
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
                let emoji = text
                    .split_once(": ")
                    .map(|(_, rest)| rest.to_owned())
                    .unwrap_or(text);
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
            move |_| {
                if let Some(coordinator) = coordinator.upgrade() {
                    if coordinator
                        .inner
                        .active
                        .borrow()
                        .as_ref()
                        .is_some_and(|active| !active.terminal)
                    {
                        coordinator.discard(false);
                        return glib::Propagation::Stop;
                    }
                }
                glib::Propagation::Proceed
            }
        });
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let coordinator = coordinator.clone();
            move |_, key, _, state| {
                let Some(coordinator) = coordinator.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                if coordinator.answer_key(key, state) {
                    return glib::Propagation::Stop;
                }
                if is_mute_shortcut(key, state) {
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
            ));
            // Call status is announced while the user is in this window, so
            // it has to be announced *from* this window.
            owner.inner.announcer.add_root(&window);
        }

        Self {
            window,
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
        let label = format!("Encryption key: {text}");
        let description = tg_summary::call_encryption_description(peer_name);
        self.encryption.set_label(&label);
        self.encryption.update_property(&[
            gtk::accessible::Property::Label(&label),
            gtk::accessible::Property::Description(&description),
        ]);
        self.encryption.set_visible(true);
    }

    fn set_identity(&self, user_id: UserId, is_video: bool, session: &Session) {
        let title = user_name(session, user_id).unwrap_or_else(|| "Telegram user".into());
        self.person.set_label(&title);
        self.call_type
            .set_label(if is_video { "Video call" } else { "Voice call" });
        self.window.set_title(Some(&format!("Call with {title}")));
    }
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
        .title("Encryption key")
        .default_width(420)
        .build();
    let root = gtk::Box::new(gtk::Orientation::Vertical, 8);
    root.set_margin_top(12);
    root.set_margin_bottom(12);
    root.set_margin_start(12);
    root.set_margin_end(12);

    let heading = gtk::Label::builder()
        .label("Encryption key of this call")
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
        gtk::accessible::Property::Label("Encryption key"),
        gtk::accessible::Property::Description(&description),
    ]);
    root.append(&view);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    buttons.set_halign(gtk::Align::End);
    let copy = gtk::Button::with_label("Copy key");
    let close = gtk::Button::with_label("Close");
    buttons.append(&copy);
    buttons.append(&close);
    root.append(&buttons);
    window.set_child(Some(&root));

    let copied = emoji.to_owned();
    let announcer_copy = announcer.clone();
    copy.connect_clicked(move |button| {
        button.clipboard().set_text(&copied);
        announcer_copy.announce(Class::Chatter, "Encryption key copied");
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

pub(crate) fn is_mute_shortcut(key: gtk::gdk::Key, state: gtk::gdk::ModifierType) -> bool {
    let modifiers = gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::SHIFT_MASK;
    matches!(key, gtk::gdk::Key::m | gtk::gdk::Key::M) && state.contains(modifiers)
}

/// Ctrl+Shift+A: answer the call that is ringing. The same key is Attach in
/// an open conversation; [`Coordinator::answer_key`] decides which it is.
pub(crate) fn is_answer_shortcut(key: gtk::gdk::Key, state: gtk::gdk::ModifierType) -> bool {
    let modifiers = gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::SHIFT_MASK;
    matches!(key, gtk::gdk::Key::a | gtk::gdk::Key::A) && state.contains(modifiers)
}

/// Ctrl+Shift+D: decline the call that is ringing.
pub(crate) fn is_decline_shortcut(key: gtk::gdk::Key, state: gtk::gdk::ModifierType) -> bool {
    let modifiers = gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::SHIFT_MASK;
    matches!(key, gtk::gdk::Key::d | gtk::gdk::Key::D) && state.contains(modifiers)
}

/// Ctrl+Shift+C: the way back to the call window from the conversation.
///
/// A call runs in its own window precisely so the rest of the app stays
/// usable during it, which means the keyboard has to be able to go both ways.
/// Escape leaves the call window; this comes back to it.
///
/// The call window is an ordinary top-level window, so Alt+Tab reaches it
/// like any other and this shortcut is a convenience rather than the only
/// way in. It is still worth having: the conversation header deliberately
/// shows no call control while a call is running
/// (`tg_core::call::call_controls`), so there is nothing there to activate.
pub(crate) fn is_call_window_shortcut(key: gtk::gdk::Key, state: gtk::gdk::ModifierType) -> bool {
    let modifiers = gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::SHIFT_MASK;
    matches!(key, gtk::gdk::Key::c | gtk::gdk::Key::C) && state.contains(modifiers)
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
) -> gtk::EventControllerKey {
    let keys = gtk::EventControllerKey::new();
    let parent = parent.clone();
    let announcer = announcer.clone();
    keys.connect_key_pressed(move |_, key, _, _| {
        if key != gtk::gdk::Key::Escape {
            return glib::Propagation::Proceed;
        }
        return_to_main_window(&parent, &announcer);
        glib::Propagation::Stop
    });
    keys
}

/// Presents the main window and says the call survived it.
///
/// The call is a window, not a mode — reading and answering messages during
/// one is ordinary use. Escape here must therefore never be mistaken for
/// hanging up, so it says what it did and what it did not do.
pub(crate) fn return_to_main_window(parent: &gtk::Window, announcer: &Announcer) {
    parent.present();
    announcer.announce(
        Class::Info,
        "Lingram. The call is still running in its own window; Alt Tab or Control Shift C \
         returns to it",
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
    action: gio::SimpleAction,
    label_text: String,
    choices: Rc<Vec<Option<MediaDevice>>>,
}

impl DeviceChoice {
    /// Called with the new preference whenever a menu item is activated.
    /// Never fires for the item that is already current, so re-choosing the
    /// device in use does not restart the stream.
    pub fn connect_selected(&self, on_change: impl Fn(DevicePreference) + 'static) {
        let button = self.button.clone();
        let label_text = self.label_text.clone();
        let choices = Rc::clone(&self.choices);
        self.action.connect_activate(move |action, target| {
            let Some(index) = target.and_then(glib::Variant::get::<i32>) else {
                return;
            };
            if action.state().and_then(|state| state.get::<i32>()) == Some(index) {
                return;
            }
            action.set_state(&index.to_variant());
            let choice = choices.get(index as usize).and_then(Clone::clone);
            set_device_label(&button, &label_text, choice.as_ref());
            on_change(choice.map(|device| device.preference()).unwrap_or_default());
        });
    }
}

/// The button's visible label and its accessible name, kept identical: the
/// name *is* the current answer, so a screen reader and the screen agree.
fn set_device_label(button: &gtk::MenuButton, label_text: &str, device: Option<&MediaDevice>) {
    let name = device.map_or(DEVICE_SYSTEM_DEFAULT, |device| device.name.as_str());
    let label = format!("{label_text}: {name}");
    button.set_label(&label);
    button.update_property(&[gtk::accessible::Property::Label(&label)]);
}

const DEVICE_SYSTEM_DEFAULT: &str = "System default";

pub(crate) fn device_choice(
    inventory: &DeviceInventory,
    kind: DeviceKind,
    label_text: &str,
    preference: &DevicePreference,
) -> DeviceChoice {
    let mut choices = vec![None];
    choices.extend(inventory.list(kind).iter().cloned().map(Some));
    let selected = choices
        .iter()
        .position(|choice| {
            choice
                .as_ref()
                .is_some_and(|device| device.id() == preference.id)
        })
        .unwrap_or(0) as i32;

    // A stateful action with an integer target is what makes the menu a real
    // radio group: `GtkPopoverMenu` gives each item the "radio menu item"
    // role and the checked state, so the screen reader says which device is
    // in use without the label having to repeat it.
    let action = gio::SimpleAction::new_stateful(
        "choose",
        Some(glib::VariantTy::INT32),
        &selected.to_variant(),
    );
    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&action);

    let menu = gio::Menu::new();
    for (index, choice) in choices.iter().enumerate() {
        let name = choice
            .as_ref()
            .map_or(DEVICE_SYSTEM_DEFAULT, |device| device.name.as_str());
        let item = gio::MenuItem::new(Some(name), None);
        item.set_action_and_target_value(Some("device.choose"), Some(&(index as i32).to_variant()));
        menu.append_item(&item);
    }

    let button = gtk::MenuButton::builder()
        .menu_model(&menu)
        .hexpand(true)
        .halign(gtk::Align::Fill)
        .build();
    button.insert_action_group("device", Some(&actions));
    crate::menu::keep_focus_in_button_menu(&button);
    let current = choices.get(selected as usize).and_then(Clone::clone);
    set_device_label(&button, label_text, current.as_ref());
    button.update_property(&[gtk::accessible::Property::Description(&format!(
        "Chooses which {} this call uses",
        label_text.to_lowercase()
    ))]);

    let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    row.append(&button);
    DeviceChoice {
        row,
        button,
        action,
        label_text: label_text.to_owned(),
        choices: Rc::new(choices),
    }
}

fn set_picture_frame(picture: &gtk::Picture, frame: VideoFrame) {
    let Some((width, height, rgba)) = i420_to_rgba(&frame) else {
        return;
    };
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

    /// The two window-crossing keys must stay distinct: one mutes, the other
    /// walks between the call and the conversation.
    #[test]
    fn returning_to_the_call_window_has_its_own_shortcut() {
        let both = gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::SHIFT_MASK;
        assert!(is_call_window_shortcut(gtk::gdk::Key::c, both));
        assert!(is_call_window_shortcut(gtk::gdk::Key::C, both));
        assert!(!is_call_window_shortcut(
            gtk::gdk::Key::c,
            gtk::gdk::ModifierType::CONTROL_MASK
        ));
        assert!(!is_call_window_shortcut(gtk::gdk::Key::m, both));
        assert!(!is_mute_shortcut(gtk::gdk::Key::c, both));
    }

    /// Shift turns the letter's keyval upper case, so both spellings count;
    /// Control alone is not the shortcut, and the two never answer for each
    /// other.
    #[test]
    fn answer_and_decline_need_control_and_shift() {
        let both = gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::SHIFT_MASK;
        for key in [gtk::gdk::Key::a, gtk::gdk::Key::A] {
            assert!(is_answer_shortcut(key, both));
            assert!(!is_decline_shortcut(key, both));
        }
        for key in [gtk::gdk::Key::d, gtk::gdk::Key::D] {
            assert!(is_decline_shortcut(key, both));
            assert!(!is_answer_shortcut(key, both));
        }
        let control = gtk::gdk::ModifierType::CONTROL_MASK;
        assert!(!is_answer_shortcut(gtk::gdk::Key::a, control));
        assert!(!is_decline_shortcut(gtk::gdk::Key::d, control));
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
        assert!(rgba.chunks_exact(4).all(|pixel| pixel[3] == 255));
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

    #[test]
    fn mute_shortcut_requires_control_and_shift() {
        let both = gtk::gdk::ModifierType::CONTROL_MASK | gtk::gdk::ModifierType::SHIFT_MASK;
        assert!(is_mute_shortcut(gtk::gdk::Key::m, both));
        assert!(is_mute_shortcut(gtk::gdk::Key::M, both));
        assert!(!is_mute_shortcut(
            gtk::gdk::Key::m,
            gtk::gdk::ModifierType::CONTROL_MASK
        ));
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
}
