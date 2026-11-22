//! Group calls (video chats) — coordinator and accessible call window.
//!
//! The lifecycle: one group call at a time, the engine's join payload
//! exchanged through TDLib rather than signaled directly, an administrator's
//! mute forced onto the local microphone, and a call that TDLib says needs
//! rejoining treated as not joined — and joined again, in place. What is
//! deliberately absent is everything a screen-reader user cannot use and
//! this client cannot honestly provide: incoming video (there is no grid to
//! look at), RTMP streams, recording, and the local-only "mute for me" and
//! per-participant volume, which the loaded media engine gives no way to
//! apply — see invariant 27 in `docs/developer/design-decisions.md`. Sharing
//! this user's *own* screen is here, because it points outward: it shows a
//! sighted participant what the user cannot describe.
//!
//! The decisions live in `tg_core::group_call`; this file is the surface.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use adw::prelude::*;
use tg_core::events::{EventFilter, SemanticEvent};
use tg_core::group_call::{self, MuteShortcut, ParticipantAction, SelfMuteState, VideoChatEntry};
use tg_core::settings::DevicePreference;
use tg_core::shortcuts::{Chord, Command};
use tg_core::types::{Chat, ChatId, GroupCallId, GroupCallParticipant, MessageSender};
use tg_core::Session;
use tg_i18n::t;
use tg_summary::GroupCallEnd;

use crate::announcer::{Announcer, Class};
use crate::busy::BusyBroadcast;
use crate::call_native::{
    next_devices, Control, DeviceKind, GroupEngine, MediaDevice, NativeEvent, NativeLibrary,
    ShareEnd, Unresponsive,
};
use crate::prefs::Prefs;

/// The chat's video-chat entry (`group_call::entry`) from what the store
/// holds — the header's control, the chat list's Call submenu and the Voice
/// call key all read it here.
///
/// The chat names its call, but the call itself reaches the store only once
/// something asks for it; it is asked for here, so the next read can count
/// its participants. Until then it reads as joinable, which it is.
pub(crate) fn video_chat_entry(session: &Arc<Session>, chat: &Chat) -> VideoChatEntry {
    let call = chat
        .video_chat
        .and_then(|video_chat| session.store.group_call(video_chat.group_call_id));
    if let (Some(video_chat), None) = (chat.video_chat, &call) {
        let session = Arc::clone(session);
        glib::spawn_future_local(async move {
            let _ = session.get_group_call(video_chat.group_call_id).await;
        });
    }
    group_call::entry(
        &chat.kind,
        session.store.member_status(chat),
        chat.video_chat,
        call.as_ref(),
    )
}

pub struct Coordinator {
    inner: Rc<Inner>,
}

struct Inner {
    application: adw::Application,
    parent: gtk::Window,
    session: Arc<Session>,
    announcer: Announcer,
    prefs: Prefs,
    /// The application's microphone and speaker, which a running video chat
    /// follows unless the user chose otherwise in its window.
    audio: crate::audio::Audio,
    native: Result<NativeLibrary, String>,
    active: RefCell<Option<ActiveCall>>,
    /// Mirror of `active.is_some()`, kept so a change can be reported once
    /// rather than on every update that touches the call.
    busy: BusyBroadcast,
    window: RefCell<Option<CallWindow>>,
    events_task: RefCell<Option<glib::JoinHandle<()>>>,
    /// Whether the native-engine drain timer is currently installed.
    polling: Cell<bool>,
    /// The engine has been told to be stuck once; said again only after it
    /// answered in between.
    stall_said: Cell<bool>,
    /// Each participant's last known mute state, so a change can be reported
    /// once, and the call it was collected in.
    ///
    /// Empty until the first list of a call arrives — that snapshot is not
    /// news and must not be announced, the same rule the notification
    /// renderer follows for `updateActiveNotifications`. Emptied when the call
    /// ends (`finish`, `shutdown`), because the map would otherwise survive
    /// into the *next* call: rejoining the same video chat later would then
    /// report everyone whose mute state differed from last time as having
    /// just changed it. The call id it was collected in is kept with it, so a
    /// list for another call is never compared against this one.
    mute_states: RefCell<(Option<GroupCallId>, HashMap<MessageSender, bool>)>,
    /// Bumped by every `join`, so each attempt can be told from the last.
    join_generation: Cell<u64>,
}

struct ActiveCall {
    group_call_id: GroupCallId,
    chat_id: ChatId,
    /// The microphone's own state. TDLib's copy follows it, not the reverse:
    /// the button has to answer instantly, and the server echo arrives later.
    muted: bool,
    connected: bool,
    /// Set once `joinVideoChat` has been answered, so a later `is_joined ==
    /// false` can be told apart from the gap before the join lands.
    joined: bool,
    microphone: DevicePreference,
    speaker: DevicePreference,
    /// The user chose this call's microphone or speaker in the call window.
    /// That choice holds against Settings for the rest of the call, as it
    /// does in a private call; otherwise the call follows Settings.
    microphone_chosen_here: bool,
    speaker_chosen_here: bool,
    /// What the engine was last handed, as opposed to what the user asked
    /// for. A preference is a name; this is the device behind it, and the two
    /// stop agreeing the moment hardware comes or goes mid-call.
    applied_microphone: Option<MediaDevice>,
    applied_speaker: Option<MediaDevice>,
    /// A mute change the engine carried out before this account's own
    /// participant reached the store, so the server could not be told then.
    /// Sent once the participant arrives (`apply_participants`), or the room
    /// would go on hearing the state the user joined with.
    server_mute_unsent: bool,
    /// Whether this client's screen is on the wire. The server does not report
    /// it back for the sharer — `groupCallParticipant.screen_sharing_video_info`
    /// describes *other* people — so this is the only record of it.
    sharing: bool,
    /// A share asked for and not yet answered, so a second press cannot start
    /// two presentations while the first is still negotiating.
    share_pending: bool,
    /// A stop asked for and not yet confirmed by the engine. `sharing` is
    /// cleared on the way out, so this is what remembers that the screen may
    /// still be going out until the engine says otherwise.
    share_stopping: bool,
    /// A stop that failed: the screen may still be out, so whatever ends
    /// the share later (a rejoin, the end of the call) still says it.
    share_unconfirmed: bool,
    /// Unmute once this join connects, as the user asked to join unmuted.
    /// Spent on that first connection: a rejoin after a network loss keeps
    /// the microphone as the user left it.
    unmute_pending: bool,
    /// Which attempt the pending share belongs to.
    ///
    /// `startGroupCallScreenSharing` is awaited, and in that window the user
    /// can leave this call and join another, or rejoin this one. Either way the
    /// engine behind `active` is a different one with a different
    /// synchronization source, and feeding it the old transport would connect a
    /// presentation nobody asked for. The identifier alone is not enough:
    /// rejoining the same chat keeps it.
    share_generation: u64,
    /// Which join attempt this call is, for the same reason as
    /// `share_generation`: `joinVideoChat` is awaited, and an answer that
    /// lands after the user left — or left and rejoined the same chat, which
    /// keeps the id — belongs to an engine that no longer exists.
    join_generation: u64,
    /// An administrator's mute has been re-sent to the engine after it
    /// reported a live microphone; cleared once it reports quiet. Keeps an
    /// engine that will not mute from being asked forever.
    force_retried: bool,
    engine: Option<GroupEngine>,
}

/// Which share the engine ended without being asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LostShare {
    /// One that was on the wire and said to be.
    Running,
    /// One still waiting for its own connection: never said to have
    /// started, so it is said not to have started rather than to have
    /// stopped.
    Starting,
}

impl ActiveCall {
    /// Settings decides the call's devices, except one the user chose in the
    /// call window.
    fn follow_settings(&mut self, microphone: DevicePreference, speaker: DevicePreference) {
        if !self.microphone_chosen_here {
            self.microphone = microphone;
        }
        if !self.speaker_chosen_here {
            self.speaker = speaker;
        }
    }

    /// The engine took a share down by itself: its capture ended or its
    /// connection gave up. A share still connecting counts as much as one
    /// running: left pending, every later press would answer "already
    /// starting" for the rest of the call.
    fn share_ended_by_engine(&mut self) -> Option<LostShare> {
        let lost = if self.sharing {
            LostShare::Running
        } else if self.share_pending {
            LostShare::Starting
        } else {
            return None;
        };
        self.sharing = false;
        self.share_pending = false;
        self.share_generation += 1;
        Some(lost)
    }

    /// The engine could not confirm a stop. Whatever ends the share later
    /// still says the screen may have been out. When the stop was the
    /// engine's own, of a share still connecting, that share will never
    /// start: true, and it is no longer pending.
    fn stop_refused(&mut self) -> bool {
        let pending_lost = !self.share_stopping && !self.sharing && self.share_pending;
        self.share_stopping = false;
        self.share_unconfirmed = true;
        if pending_lost {
            self.share_pending = false;
            self.share_generation += 1;
        }
        pending_lost
    }

    /// The mute the server is still owed now that this account's own
    /// participant is known, if it differs from what the server holds. Spent
    /// either way; an administrator's mute is the server's own decision and
    /// owes nothing.
    fn unsent_server_mute(&mut self, me: &GroupCallParticipant) -> Option<bool> {
        if !std::mem::take(&mut self.server_mute_unsent) || group_call::must_force_mute(me) {
            return None;
        }
        (me.is_muted_for_all_users != self.muted).then_some(self.muted)
    }
}

/// The one place a device reaches the engine, so `applied_*` cannot drift
/// from what the call is really using — that record is what tells a later
/// hardware change whether anything needs to move at all.
fn send_devices(
    active: &mut ActiveCall,
    microphone: Option<MediaDevice>,
    speaker: Option<MediaDevice>,
) {
    let Some(engine) = &active.engine else {
        return;
    };
    engine.set_devices(microphone.clone(), speaker.clone());
    active.applied_microphone = microphone;
    active.applied_speaker = speaker;
}

/// The engine's reason a share ended, as the sentence that says it names it.
/// A share the user stopped is said the same way as one a call took with it.
fn summary_share_end(cause: ShareEnd) -> tg_summary::ScreenShareEnd {
    match cause {
        ShareEnd::Requested => tg_summary::ScreenShareEnd::Stopped,
        ShareEnd::CaptureEnded => tg_summary::ScreenShareEnd::CaptureEnded,
        ShareEnd::ConnectionLost => tg_summary::ScreenShareEnd::ConnectionLost,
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
            tracing::warn!(error, "group calls unavailable");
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
                active: RefCell::new(None),
                busy: BusyBroadcast::default(),
                window: RefCell::new(None),
                events_task: RefCell::new(None),
                polling: Cell::new(false),
                stall_said: Cell::new(false),
                mute_states: RefCell::new((None, HashMap::new())),
                join_generation: Cell::new(0),
            }),
        });
        coordinator.subscribe();
        coordinator.follow_audio_devices(audio);
        coordinator
    }

    /// Whether this coordinator is holding a video chat right now.
    pub fn is_busy(&self) -> bool {
        self.inner.active.borrow().is_some()
    }

    /// The video chat's keys outside its own window: mute from any window,
    /// and Return to the call window — the same two a private call answers
    /// there (`calls::Coordinator::handle_shell_key`). Returns whether the key
    /// was taken.
    ///
    /// The shell asks this from the main window and from split view's
    /// conversation window, for every account. Without it, the video chat's
    /// Escape would promise a way back that only a private call kept.
    pub fn handle_shell_key(self: &Rc<Self>, chord: &Chord) -> bool {
        if !self.is_busy() {
            return false;
        }
        let keymap = self.inner.prefs.keymap();
        if keymap.matches(Command::MuteMicrophone, chord) {
            self.toggle_mute();
            return true;
        }
        if keymap.matches(Command::ReturnToCall, chord) {
            if let Some(window) = self.inner.window.borrow().as_ref() {
                window.window.present();
                return true;
            }
        }
        false
    }

    /// Reports the start and end of a video chat, running once immediately —
    /// the same contract the one-to-one coordinator offers, so the shell can
    /// treat both kinds of call as one "in a call" fact.
    pub fn connect_busy_changed(&self, listener: impl Fn(bool) + 'static) {
        self.inner.busy.connect(self.is_busy(), listener);
    }

    fn notify_busy(&self) {
        self.inner.busy.set(self.is_busy());
    }

    /// Stops native media and callback polling before application-wide TDLib
    /// and runtime teardown begins.
    pub fn shutdown(&self) {
        if let Some(task) = self.inner.events_task.borrow_mut().take() {
            task.abort();
        }
        let active = self.inner.active.borrow_mut().take();
        drop(active);
        self.forget_mute_states();
        self.notify_busy();
        // Taken out before closing: `close` emits close-request, which comes
        // back into this coordinator, and must not find `window` borrowed.
        let window = self.inner.window.borrow_mut().take();
        if let Some(window) = window {
            window.window.close();
        }
    }

    /// A group call holds a device open for as long as it lasts, so it follows
    /// the application's choice rather than resolving once — the same rule the
    /// one-to-one coordinator follows, and for the same reason.
    fn follow_audio_devices(self: &Rc<Self>, audio: &crate::audio::Audio) {
        let weak = Rc::downgrade(self);
        let audio = audio.clone();
        audio.connect_changed(move || {
            let Some(coordinator) = weak.upgrade() else {
                return;
            };
            coordinator.reapply_devices();
        });
    }

    /// Moves a video chat onto another device, when there is one to move to.
    ///
    /// The active-call check comes first and is not an optimization: hardware
    /// changes reach every account's coordinator, and re-reading the engine's
    /// device list enumerates cameras as well as sound cards. Doing that for
    /// a coordinator that is not in a call is pure cost on the main loop.
    fn reapply_devices(&self) {
        if self.inner.active.borrow().is_none() {
            return;
        }
        let Ok(native) = &self.inner.native else {
            return;
        };
        native.refresh_devices();
        let inventory = native.devices();
        let mut active_ref = self.inner.active.borrow_mut();
        let Some(active) = active_ref.as_mut() else {
            return;
        };
        // The join copied Settings once; a change made there since is the
        // user's choice for this call too, unless they chose in its window.
        let audio = &self.inner.audio;
        active.follow_settings(
            audio.preference(crate::audio::Direction::Input),
            audio.preference(crate::audio::Direction::Output),
        );
        if let Some((microphone, speaker)) = next_devices(
            &inventory,
            &active.microphone,
            &active.speaker,
            active.applied_microphone.as_ref(),
            active.applied_speaker.as_ref(),
        ) {
            let microphone = microphone.or_else(|| active.applied_microphone.clone());
            let speaker = speaker.or_else(|| active.applied_speaker.clone());
            send_devices(active, microphone, speaker);
        }
        let shown = (active.microphone.clone(), active.speaker.clone());
        drop(active_ref);
        // Whether or not the call moved, the window names what it follows
        // and offers the devices there are now.
        if let Some(window) = self.inner.window.borrow().as_ref() {
            for choice in &window.device_choices {
                match choice.kind() {
                    DeviceKind::Microphone => choice.show(&inventory, &shown.0),
                    DeviceKind::Speaker => choice.show(&inventory, &shown.1),
                    DeviceKind::Camera => {}
                }
            }
        }
    }

    /// Hands the engine the devices the call should be using now, resolving
    /// each preference from scratch. The starting path, where falling back to
    /// another device is right because something has to be opened;
    /// [`Coordinator::reapply_devices`] is the mid-call one.
    fn push_devices(&self) {
        let Ok(native) = &self.inner.native else {
            return;
        };
        let inventory = native.devices();
        let mut active = self.inner.active.borrow_mut();
        let Some(active) = active.as_mut() else {
            return;
        };
        let microphone = inventory.resolve(DeviceKind::Microphone, &active.microphone);
        let speaker = inventory.resolve(DeviceKind::Speaker, &active.speaker);
        send_devices(active, microphone, speaker);
    }

    fn subscribe(self: &Rc<Self>) {
        // Subscribe before anything is joined, so a call this account is
        // already in cannot slip through the gap.
        let mut events = self.inner.session.subscribe(EventFilter::Calls);
        let weak = Rc::downgrade(self);
        let task = glib::spawn_future_local(async move {
            while let Some(event) = events.recv().await {
                let Some(coordinator) = weak.upgrade() else {
                    break;
                };
                match event {
                    SemanticEvent::GroupCallUpdated { group_call_id } => {
                        coordinator.apply_call(group_call_id);
                    }
                    SemanticEvent::GroupCallParticipantsChanged { group_call_id } => {
                        coordinator.apply_participants(group_call_id);
                    }
                    _ => {}
                }
            }
        });
        *self.inner.events_task.borrow_mut() = Some(task);
    }

    /// Whether this coordinator is currently in the given call.
    pub fn is_in(&self, group_call_id: GroupCallId) -> bool {
        self.active_call_id() == Some(group_call_id)
    }

    /// One participant of the call in hand, with whether this account may
    /// manage it — the pair every participant decision in
    /// `tg_core::group_call` is made from.
    fn participant_rights(
        &self,
        group_call_id: GroupCallId,
        participant_id: MessageSender,
    ) -> Option<(GroupCallParticipant, bool)> {
        let participant = self
            .inner
            .session
            .store
            .group_call_participants(group_call_id)
            .into_iter()
            .find(|item| item.participant_id == participant_id)?;
        let can_manage = self
            .inner
            .session
            .store
            .group_call(group_call_id)
            .is_some_and(|call| call.can_be_managed);
        Some((participant, can_manage))
    }

    /// The call this coordinator is holding, if it is holding one. Every
    /// request below needs it and none of them may keep the borrow while
    /// awaiting, so the read is short and returns a copy.
    /// The video chat this coordinator is in.
    pub(crate) fn active_call_id(&self) -> Option<GroupCallId> {
        self.inner
            .active
            .borrow()
            .as_ref()
            .map(|active| active.group_call_id)
    }

    /// The single entry point the chat surface uses: it hands over the
    /// decision `tg_core::group_call::entry` already made, so the button, the
    /// menu and this code cannot disagree about what should happen.
    pub fn activate(self: &Rc<Self>, chat_id: ChatId, entry: VideoChatEntry) {
        match entry {
            VideoChatEntry::None => {}
            VideoChatEntry::Start { .. } => self.start(chat_id),
            VideoChatEntry::Join { group_call_id, .. } => self.join(chat_id, group_call_id),
            VideoChatEntry::Scheduled {
                group_call_id,
                can_start,
                notification_enabled,
                ..
            } => self.handle_scheduled(group_call_id, can_start, notification_enabled),
            VideoChatEntry::Return { group_call_id } => {
                if self.is_in(group_call_id) {
                    self.present_window();
                } else {
                    // TDLib says this account is in the call but this client
                    // is not: it was joined from another device, so this one
                    // has to join for itself.
                    self.join(chat_id, group_call_id);
                }
            }
        }
    }

    fn start(self: &Rc<Self>, chat_id: ChatId) {
        let session = Arc::clone(&self.inner.session);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = session.create_video_chat(chat_id, "", 0).await;
            let Some(coordinator) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(group_call_id) if group_call_id != 0 => {
                    coordinator.join(chat_id, group_call_id);
                }
                Ok(_) => coordinator.report(&t!("group-call-create-failed")),
                Err(error) => {
                    coordinator.report(&t!(
                        "group-call-create-failed-detail",
                        error = error.to_string()
                    ));
                }
            }
        });
    }

    fn handle_scheduled(
        self: &Rc<Self>,
        group_call_id: GroupCallId,
        can_start: bool,
        notification_enabled: bool,
    ) {
        let session = Arc::clone(&self.inner.session);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let enabled = !notification_enabled;
            let result = if can_start {
                session.start_scheduled_video_chat(group_call_id).await
            } else {
                session
                    .toggle_video_chat_start_notification(group_call_id, enabled)
                    .await
            };
            let Some(coordinator) = weak.upgrade() else {
                return;
            };
            let outcome = match result {
                Ok(()) if can_start => t!("group-call-starting"),
                Ok(()) if enabled => t!("group-call-notify-on"),
                Ok(()) => t!("group-call-notify-off"),
                Err(error) if can_start => {
                    t!("group-call-start-failed", error = error.to_string())
                }
                Err(error) => t!("group-call-change-failed", error = error.to_string()),
            };
            coordinator.report(&outcome);
        });
    }

    fn join(self: &Rc<Self>, chat_id: ChatId, group_call_id: GroupCallId) {
        if self.is_in(group_call_id) {
            self.present_window();
            return;
        }
        if self.inner.active.borrow().is_some() {
            self.report(&t!("group-call-leave-first"));
            return;
        }
        let native = match &self.inner.native {
            Ok(native) => native.clone(),
            Err(error) => {
                self.report(error);
                return;
            }
        };
        let settings = self.inner.prefs.get();
        let microphone = settings.audio_input;
        let speaker = settings.audio_output;
        // Telegram joins muted, always: an unmuted join would put a room's
        // worth of people in earshot of a microphone the user never opened.
        // The same resolution `start_group` performs internally, recorded on
        // the call below so a later hardware change knows what it is already
        // on and leaves it alone.
        let inventory = native.devices();
        let applied_microphone = inventory.resolve(DeviceKind::Microphone, &microphone);
        let applied_speaker = inventory.resolve(DeviceKind::Speaker, &speaker);
        let engine = match native.start_group(
            chat_id,
            &microphone,
            &speaker,
            true,
            self.unresponsive_notice(),
        ) {
            Ok(engine) => engine,
            Err(error) => {
                self.report(&t!("group-call-start-failed", error = error.to_string()));
                return;
            }
        };
        let join_generation = self.inner.join_generation.get() + 1;
        self.inner.join_generation.set(join_generation);
        *self.inner.active.borrow_mut() = Some(ActiveCall {
            group_call_id,
            chat_id,
            muted: true,
            connected: false,
            joined: false,
            microphone,
            speaker,
            microphone_chosen_here: false,
            speaker_chosen_here: false,
            applied_microphone,
            applied_speaker,
            server_mute_unsent: false,
            sharing: false,
            share_pending: false,
            share_stopping: false,
            share_unconfirmed: false,
            unmute_pending: self
                .inner
                .prefs
                .read(|settings| settings.join_video_chats_unmuted),
            share_generation: 0,
            join_generation,
            force_retried: false,
            engine: Some(engine),
        });
        self.poll_native();
        self.notify_busy();
        self.ensure_window(chat_id);
        self.set_status_now(true);
        self.refresh_controls();

        // The call object may not be in the store yet — a call this client
        // just created certainly is not — and the window's title, admin
        // controls and invite link all read it.
        let session = Arc::clone(&self.inner.session);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let _ = session.get_group_call(group_call_id).await;
            let _ = session
                .load_group_call_participants(group_call_id, 100)
                .await;
            if let Some(coordinator) = weak.upgrade() {
                coordinator.apply_call(group_call_id);
                coordinator.apply_participants(group_call_id);
            }
        });
    }

    /// The engine produced its offer; TDLib carries it to the server and the
    /// answer goes straight back into the engine.
    fn send_join(self: &Rc<Self>, payload: String, audio_source_id: i32) {
        let details = self.inner.active.borrow().as_ref().map(|active| {
            (
                active.group_call_id,
                active.chat_id,
                active.muted,
                active.join_generation,
            )
        });
        let Some((group_call_id, chat_id, muted, generation)) = details else {
            return;
        };
        let session = Arc::clone(&self.inner.session);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            // Which identity to appear as. Most chats answer with only
            // oneself; a channel administrator may also appear as the channel,
            // and TDLib remembers the last choice as the chat's default.
            let participant_id = session
                .store
                .chat(chat_id)
                .and_then(|chat| chat.video_chat)
                .and_then(|video_chat| video_chat.default_participant_id);
            let result = session
                .join_video_chat(
                    group_call_id,
                    participant_id,
                    audio_source_id,
                    &payload,
                    muted,
                )
                .await;
            let Some(coordinator) = weak.upgrade() else {
                return;
            };
            // Only the call and engine that produced this offer may have the
            // answer, and only its own refusal is its failure.
            let current = coordinator
                .inner
                .active
                .borrow()
                .as_ref()
                .map(|active| (active.group_call_id, active.join_generation));
            if current != Some((group_call_id, generation)) {
                tracing::debug!(
                    group_call_id,
                    "join answer for an attempt that is over; dropped"
                );
                // A join the server admitted for a call the user has left is
                // taken back — unless they are in that same call again, where
                // their newer join replaces it on the server.
                let rejoined = current.is_some_and(|(id, _)| id == group_call_id);
                if matches!(&result, Ok(response) if !response.is_empty()) && !rejoined {
                    let _ = session.leave_group_call(group_call_id).await;
                }
                return;
            }
            match result {
                Ok(response) if !response.is_empty() => {
                    let mut active = coordinator.inner.active.borrow_mut();
                    if let Some(active) = active.as_mut() {
                        active.joined = true;
                        if let Some(engine) = &active.engine {
                            engine.connect(response);
                        }
                    }
                }
                Ok(_) => coordinator.fail(&t!("group-call-no-connection-details")),
                Err(error) => {
                    coordinator.fail(&t!("group-call-join-refused", error = error.to_string()))
                }
            }
        });
    }

    /// Starts draining the native engine on the main loop, if it is not
    /// already being drained. Runs only while this coordinator holds a video
    /// chat; see the note on the private-call coordinator's counterpart.
    fn poll_native(self: &Rc<Self>) {
        if self.inner.polling.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(std::time::Duration::from_millis(50), move || {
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
        let stalled = self
            .inner
            .active
            .borrow()
            .as_ref()
            .and_then(|active| active.engine.as_ref())
            .is_some_and(GroupEngine::is_stalled);
        // A native call that never returns would otherwise leave a mute or a
        // stop with no answer at all, and the microphone's state unknown.
        if stalled && !self.inner.stall_said.replace(true) {
            self.announce(&t!("call-native-not-answering"), Class::Urgent);
        } else if !stalled {
            self.inner.stall_said.set(false);
        }
        let mut events = Vec::new();
        if let Some(active) = self.inner.active.borrow().as_ref() {
            if let Some(engine) = &active.engine {
                while let Some(event) = engine.try_event() {
                    events.push(event);
                }
            }
        }
        for event in events {
            match event {
                NativeEvent::JoinPayload {
                    payload,
                    audio_source_id,
                } => self.send_join(payload, audio_source_id),
                NativeEvent::Connection(crate::call_native::ConnectionState::Connected) => {
                    let changed = {
                        let mut active = self.inner.active.borrow_mut();
                        match active.as_mut() {
                            Some(active) if !active.connected => {
                                active.connected = true;
                                true
                            }
                            _ => false,
                        }
                    };
                    if changed {
                        self.set_status_now(false);
                        self.announce(&t!("group-call-joined"), Class::Info);
                        // Screen sharing needs the RTC connection that just
                        // came up, so this is where its control appears.
                        self.refresh_controls();
                        self.unmute_on_join();
                    }
                }
                NativeEvent::Connection(crate::call_native::ConnectionState::Failed) => {
                    self.fail(&t!("group-call-connection-failed"));
                }
                NativeEvent::Connection(crate::call_native::ConnectionState::Closed) => {
                    self.finish(GroupCallEnd::Disconnected);
                }
                NativeEvent::Connection(crate::call_native::ConnectionState::Connecting) => {
                    self.set_status_now(true);
                }
                // Only a one-to-one call signals through TDLib.
                NativeEvent::Signaling(_) => {}
                // A group call's participant states come from TDLib
                // (`updateGroupCallParticipant`), which names who changed;
                // the engine only knows synchronization sources.
                NativeEvent::RemoteMedia(_) => {}
                // The engine's own answer about this microphone, which is what
                // the button, the announcement and the server write all wait
                // for.
                NativeEvent::MediaApplied { muted, .. } => {
                    if let Some(muted) = muted {
                        self.apply_mute_state(muted);
                    }
                }
                // Reported, never fatal: a video chat outlives a control it
                // could not carry out.
                NativeEvent::ControlFailed { control, message } => {
                    tracing::warn!(?control, %message, "video chat control failed");
                    // The stop has its answer, and the answer is that the
                    // screen may still be out: the sentence below says so.
                    if control == Control::StopScreenShare {
                        let pending_lost = self
                            .inner
                            .active
                            .borrow_mut()
                            .as_mut()
                            .is_some_and(ActiveCall::stop_refused);
                        // The engine's own stop of a share still connecting:
                        // that share is over here, and the server, which
                        // accepted it, is told so.
                        if pending_lost {
                            self.refresh_controls();
                            self.end_screen_sharing();
                        }
                    }
                    // A share that could not start is a share that is not
                    // happening, so the button goes back — and the server may
                    // already have accepted it, so that has to be undone too.
                    if control == Control::StartScreenShare {
                        self.cancel_screen_share();
                        self.end_screen_sharing();
                    }
                    self.announce(
                        &tg_summary::call_control_failed(crate::calls::summary_control(control)),
                        Class::Urgent,
                    );
                }
                // The engine's offer. TDLib carries it to the server and the
                // answer comes back to the engine.
                NativeEvent::PresentationPayload {
                    payload,
                    audio_source_id,
                } => self.start_screen_sharing(payload, audio_source_id),
                // The screen is on the wire and the capturer is running. Only
                // now is it true, so only now is it said.
                NativeEvent::PresentationStarted => {
                    if let Some(active) = self.inner.active.borrow_mut().as_mut() {
                        active.sharing = true;
                        active.share_pending = false;
                    }
                    self.refresh_controls();
                    self.announce(&tg_summary::screen_share_announcement(true), Class::Urgent);
                }
                NativeEvent::PresentationStopped { cause } => self.screen_share_stopped(cause),
                NativeEvent::Error(error) => {
                    self.fail(&t!("group-call-media-failed", error = error.to_string()));
                }
            }
        }
    }

    /// TDLib changed the call. Two of its fields decide whether this client is
    /// still in it at all: `need_rejoin` means the join was lost, and losing
    /// `is_joined` without it means the call was left somewhere else or ended.
    fn apply_call(self: &Rc<Self>, group_call_id: GroupCallId) {
        if !self.is_in(group_call_id) {
            return;
        }
        let Some(call) = self.inner.session.store.group_call(group_call_id) else {
            return;
        };
        if !call.is_active {
            self.finish(GroupCallEnd::EndedForEveryone);
            return;
        }
        let joined_here = self
            .inner
            .active
            .borrow()
            .as_ref()
            .is_some_and(|active| active.joined);
        if joined_here && call.need_rejoin {
            self.rejoin();
            return;
        }
        if joined_here && !call.is_joined {
            self.finish(GroupCallEnd::Left);
            return;
        }
        self.refresh_window();
    }

    /// The server dropped this client from the call — `need_rejoin`, TDLib's
    /// "kicked from the call because of network loss" — while the engine and
    /// the window went on as if nothing had happened, so the user sat in a
    /// call that was no longer carrying them.
    ///
    /// So the call is joined again in place: a fresh join behind the same
    /// window, with the microphone as the user left it. The engine is
    /// replaced rather than asked for a second offer, because NTgCalls
    /// refuses another connection on the same instance (`GroupCall::init`:
    /// "Connection already made").
    /// `joined` goes back to false, so the updates that keep arriving until the
    /// new join lands do not start another. A screen share does not survive
    /// it — the presentation went with the old connection — and is said to
    /// have ended.
    fn rejoin(self: &Rc<Self>) {
        let native = match &self.inner.native {
            Ok(native) => native.clone(),
            Err(error) => {
                let error = error.clone();
                self.fail(&error);
                return;
            }
        };
        let details = self.inner.active.borrow_mut().as_mut().map(|active| {
            (
                active.chat_id,
                active.muted,
                active.microphone.clone(),
                active.speaker.clone(),
                active.sharing || active.share_stopping || active.share_unconfirmed,
                // Out first: it holds the devices the new engine opens.
                active.engine.take(),
            )
        });
        let Some((chat_id, muted, microphone, speaker, was_sharing, old_engine)) = details else {
            return;
        };
        // An engine that would not stop may still be sending the screen, and
        // has already said so through its own notice.
        let old_engine_stopped = old_engine.is_none_or(GroupEngine::shut_down);
        let inventory = native.devices();
        let applied_microphone = inventory.resolve(DeviceKind::Microphone, &microphone);
        let applied_speaker = inventory.resolve(DeviceKind::Speaker, &speaker);
        let engine = match native.start_group(
            chat_id,
            &microphone,
            &speaker,
            muted,
            self.unresponsive_notice(),
        ) {
            Ok(engine) => engine,
            Err(error) => {
                self.fail(&t!("group-call-start-failed", error = error.to_string()));
                return;
            }
        };
        let join_generation = self.inner.join_generation.get() + 1;
        self.inner.join_generation.set(join_generation);
        if let Some(active) = self.inner.active.borrow_mut().as_mut() {
            active.joined = false;
            active.connected = false;
            active.sharing = false;
            active.share_pending = false;
            active.share_stopping = false;
            active.share_unconfirmed = false;
            active.share_generation += 1;
            active.join_generation = join_generation;
            active.force_retried = false;
            active.applied_microphone = applied_microphone;
            active.applied_speaker = applied_speaker;
            active.engine = Some(engine);
        }
        if was_sharing && old_engine_stopped {
            self.announce(&tg_summary::screen_share_announcement(false), Class::Urgent);
        }
        self.announce(&t!("group-call-rejoining"), Class::Urgent);
        self.set_status_now(true);
        self.refresh_controls();
    }

    fn apply_participants(self: &Rc<Self>, group_call_id: GroupCallId) {
        if !self.is_in(group_call_id) {
            return;
        }
        // An administrator's mute only changes server state; a client that
        // does not act on it keeps transmitting after being silenced.
        if let Some(me) = self.inner.session.store.group_call_self(group_call_id) {
            if group_call::must_force_mute(&me) {
                // The announcement waits for the engine here too, and for the
                // sharpest version of the reason: "muted by an administrator"
                // said over a microphone that never went quiet is the one
                // sentence in this window that cannot be checked by ear.
                //
                // Asked whatever `active.muted` says: that is the last state
                // the engine *confirmed*, and `toggle_mute` leaves it alone
                // while an unmute is in flight — exactly the moment the
                // microphone is about to open. The request is idempotent, and
                // `apply_mute_state` says nothing when nothing changed.
                let engine_asked = {
                    let active = self.inner.active.borrow();
                    match active.as_ref() {
                        Some(active) => match active.engine.as_ref() {
                            Some(engine) => {
                                engine.set_muted(true);
                                true
                            }
                            None => false,
                        },
                        // No call: nothing to force.
                        None => true,
                    }
                };
                if !engine_asked {
                    self.apply_mute_state(true);
                }
            }
            // A mute change made before this participant was known.
            let owed = self
                .inner
                .active
                .borrow_mut()
                .as_mut()
                .and_then(|active| active.unsent_server_mute(&me));
            if let Some(muted) = owed {
                self.send_self_mute(group_call_id, me.participant_id, muted);
            }
        }
        self.refresh_window();
    }

    /// Takes the microphone off mute once the call is connected, when the
    /// user asked to join unmuted. Through the same path as the user's own
    /// unmute, so the engine's answer still decides what is said and sent;
    /// never where an administrator's mute holds, where it would only raise
    /// a hand nobody asked to raise.
    fn unmute_on_join(self: &Rc<Self>) {
        if !self
            .inner
            .prefs
            .read(|settings| settings.join_video_chats_unmuted)
        {
            return;
        }
        let details = self.inner.active.borrow_mut().as_mut().map(|active| {
            (
                active.group_call_id,
                active.muted,
                std::mem::replace(&mut active.unmute_pending, false),
            )
        });
        let Some((group_call_id, true, true)) = details else {
            return;
        };
        let forced = self
            .inner
            .session
            .store
            .group_call_self(group_call_id)
            .as_ref()
            .is_some_and(group_call::must_force_mute);
        if !forced {
            self.toggle_mute();
        }
    }

    fn toggle_mute(self: &Rc<Self>) {
        let details = self
            .inner
            .active
            .borrow()
            .as_ref()
            .map(|active| (active.group_call_id, active.muted));
        let Some((group_call_id, was_muted)) = details else {
            return;
        };
        let me = self.inner.session.store.group_call_self(group_call_id);
        // An administrator's mute cannot be taken off; the same key asks to
        // speak instead, which is what the button already says it does.
        if let Some(me) = &me {
            if group_call::must_force_mute(me) {
                self.toggle_hand(me.participant_id, !me.is_hand_raised);
                return;
            }
        }
        let muted = !was_muted;
        let engine_asked = {
            let active = self.inner.active.borrow();
            match active.as_ref().and_then(|active| active.engine.as_ref()) {
                Some(engine) => {
                    engine.set_muted(muted);
                    true
                }
                None => false,
            }
        };
        // Nothing on screen and nothing on the server moves yet: the engine's
        // answer decides both, so this client cannot tell the room it is muted
        // while its microphone is still live.
        if !engine_asked {
            self.apply_mute_state(muted);
        }
    }

    /// Records the microphone state the engine reports, says it, and tells the
    /// server. Reached from the engine's answer, or directly when there is no
    /// engine yet to answer.
    fn apply_mute_state(self: &Rc<Self>, muted: bool) {
        let details = {
            let mut active = self.inner.active.borrow_mut();
            match active.as_mut() {
                Some(active) if active.muted != muted => {
                    active.muted = muted;
                    Some(active.group_call_id)
                }
                _ => None,
            }
        };
        let Some(group_call_id) = details else {
            return;
        };
        let me = self.inner.session.store.group_call_self(group_call_id);
        // An administrator's mute reaches here by the same route as the user's
        // own, but it is not the same news: the user did not do this, and the
        // button will not undo it. And it is only that news once the engine
        // says the microphone is quiet — an unmute that was already in flight
        // can land after the force, and "muted" said over a live microphone
        // is the one sentence here that cannot be checked by ear.
        let forced = me.as_ref().is_some_and(group_call::must_force_mute);
        if forced && muted {
            if let Some(active) = self.inner.active.borrow_mut().as_mut() {
                active.force_retried = false;
            }
            self.announce(
                &tg_summary::self_mute_announcement(SelfMuteState::MutedByAdmin {
                    hand_raised: false,
                }),
                Class::Urgent,
            );
        } else if forced {
            let retried = {
                let mut active = self.inner.active.borrow_mut();
                match active.as_mut() {
                    Some(active) if !active.force_retried => {
                        active.force_retried = true;
                        if let Some(engine) = &active.engine {
                            engine.set_muted(true);
                        }
                        true
                    }
                    _ => false,
                }
            };
            self.announce(
                &if retried {
                    t!("group-call-forced-mute-retrying")
                } else {
                    t!("group-call-forced-mute-failed")
                },
                Class::Urgent,
            );
        } else {
            self.announce(
                &tg_summary::self_mute_announcement(if muted {
                    SelfMuteState::Muted
                } else {
                    SelfMuteState::Unmuted
                }),
                Class::Info,
            );
        }
        self.refresh_controls();

        // The server half. A mute change the user makes is sent to the server
        // too, so other participants see the state this client is in — but a
        // forced mute is already the server's own decision, so echoing it
        // back would be a write for nothing.
        if forced {
            return;
        }
        let Some(participant_id) = me.map(|me| me.participant_id) else {
            // Pressed before the join brought this account's participant
            // into the store: owed until it arrives, not dropped.
            if let Some(active) = self.inner.active.borrow_mut().as_mut() {
                active.server_mute_unsent = true;
            }
            return;
        };
        // This write carries the latest state, so nothing older is owed.
        if let Some(active) = self.inner.active.borrow_mut().as_mut() {
            active.server_mute_unsent = false;
        }
        self.send_self_mute(group_call_id, participant_id, muted);
    }

    /// Tells the server this account's own mute, so other participants see
    /// the state its microphone is in. A refused unmute is taken back on the
    /// microphone too ([`Coordinator::mute_after_refused_unmute`]).
    fn send_self_mute(
        self: &Rc<Self>,
        group_call_id: GroupCallId,
        participant_id: MessageSender,
        muted: bool,
    ) {
        let session = Arc::clone(&self.inner.session);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            if let Err(error) = session
                .toggle_group_call_participant_is_muted(group_call_id, participant_id, muted)
                .await
            {
                if let Some(coordinator) = weak.upgrade() {
                    coordinator.report(&t!("group-call-mute-refused", error = error.to_string()));
                    if !muted {
                        coordinator.mute_after_refused_unmute(group_call_id);
                    }
                }
            }
        });
    }

    /// The server refused an unmute the engine had already carried out.
    ///
    /// The microphone is live and the room is told it is not — the one way
    /// round this must never be left. The engine is asked to mute again, and
    /// its answer goes back through [`Coordinator::apply_mute_state`], which
    /// says so and tells the server, so the microphone, the button and the
    /// server agree again. A refused *mute* is left alone: the microphone is
    /// already quiet, and undoing it would open it.
    fn mute_after_refused_unmute(self: &Rc<Self>, group_call_id: GroupCallId) {
        let engine_asked = {
            let active = self.inner.active.borrow();
            match active.as_ref() {
                // Unmuted still, in the call the refusal was for.
                Some(active) if active.group_call_id == group_call_id && !active.muted => {
                    match active.engine.as_ref() {
                        Some(engine) => {
                            engine.set_muted(true);
                            true
                        }
                        None => false,
                    }
                }
                _ => return,
            }
        };
        if !engine_asked {
            self.apply_mute_state(true);
        }
    }

    fn toggle_hand(self: &Rc<Self>, participant_id: MessageSender, raised: bool) {
        let Some(group_call_id) = self.active_call_id() else {
            return;
        };
        let session = Arc::clone(&self.inner.session);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = session
                .toggle_group_call_participant_hand(group_call_id, participant_id, raised)
                .await;
            let Some(coordinator) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(()) => coordinator.announce(
                    &if raised {
                        t!("group-call-hand-raised")
                    } else {
                        t!("group-call-hand-lowered")
                    },
                    Class::Info,
                ),
                Err(error) => {
                    coordinator.report(&t!("group-call-hand-failed", error = error.to_string()))
                }
            }
        });
    }

    /// Ctrl+M on the participant list.
    ///
    /// The decision is `group_call::mute_shortcut`, so this key and the
    /// participant menu can never disagree about what is possible. A refusal
    /// is spoken: silence would be indistinguishable from a key that did not
    /// arrive.
    fn mute_shortcut(self: &Rc<Self>, participant_id: Option<MessageSender>) {
        let Some(participant_id) = participant_id else {
            self.announce(&t!("group-call-no-participant"), Class::Urgent);
            return;
        };
        let Some(group_call_id) = self.active_call_id() else {
            return;
        };
        let Some((participant, can_manage)) =
            self.participant_rights(group_call_id, participant_id)
        else {
            return;
        };
        let name = self.sender_name(participant_id);
        match group_call::mute_shortcut(&participant, can_manage) {
            MuteShortcut::MuteForAll => self.mute_participant(participant_id, true),
            MuteShortcut::AllowToUnmute => self.mute_participant(participant_id, false),
            MuteShortcut::ToggleSelf => self.toggle_mute(),
            MuteShortcut::Unavailable => {
                self.announce(&tg_summary::participant_mute_refused(&name), Class::Urgent)
            }
        }
    }

    fn mute_participant(self: &Rc<Self>, participant_id: MessageSender, muted: bool) {
        let Some(group_call_id) = self.active_call_id() else {
            return;
        };
        let session = Arc::clone(&self.inner.session);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = session
                .toggle_group_call_participant_is_muted(group_call_id, participant_id, muted)
                .await;
            let Some(coordinator) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(()) => {
                    let name = coordinator.sender_name(participant_id);
                    coordinator.announce(
                        &tg_summary::participant_mute_result(&name, muted),
                        Class::Info,
                    )
                }
                // Every write reports its outcome: a silent failure would
                // leave the list claiming a change the server never made.
                Err(error) => {
                    coordinator.report(&t!("group-call-change-failed", error = error.to_string()))
                }
            }
        });
    }

    fn leave(self: &Rc<Self>) {
        let Some(group_call_id) = self.active_call_id() else {
            return;
        };
        self.leave_on_server(group_call_id);
        self.finish(GroupCallEnd::Left);
    }

    fn leave_on_server(&self, group_call_id: GroupCallId) {
        let session = Arc::clone(&self.inner.session);
        glib::spawn_future_local(async move {
            // The media is already stopped here, so the user is out of the
            // call whatever the answer; a refusal only means the server may
            // list them a while longer. Logged, not announced, as a private
            // call's refused discard is: TDLib also refuses, with
            // GROUPCALL_JOIN_MISSING, a call that has already ended or no
            // longer counts this account as joined, and saying the user may
            // still be in it would then be false.
            if let Err(error) = session.leave_group_call(group_call_id).await {
                tracing::warn!(%error, group_call_id, "leaving the video chat was refused");
            }
        });
    }

    fn end_for_everyone(self: &Rc<Self>) {
        let Some(group_call_id) = self.active_call_id() else {
            return;
        };
        let session = Arc::clone(&self.inner.session);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = session.end_group_call(group_call_id).await;
            if let Some(coordinator) = weak.upgrade() {
                match result {
                    // Only the call that was ended: the user may have left
                    // and joined another while this was on its way.
                    Ok(()) if coordinator.is_in(group_call_id) => {
                        coordinator.finish(GroupCallEnd::EndedForEveryone)
                    }
                    Ok(()) => {}
                    Err(error) => {
                        coordinator.report(&t!("group-call-end-failed", error = error.to_string()))
                    }
                }
            }
        });
    }

    fn copy_invite_link(self: &Rc<Self>) {
        let Some(group_call_id) = self.active_call_id() else {
            return;
        };
        let session = Arc::clone(&self.inner.session);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let stored = session
                .store
                .group_call(group_call_id)
                .map(|call| call.invite_link)
                .filter(|link| !link.is_empty());
            let link = match stored {
                Some(link) => Ok(link),
                None => {
                    session
                        .get_video_chat_invite_link(group_call_id, false)
                        .await
                }
            };
            let Some(coordinator) = weak.upgrade() else {
                return;
            };
            match link {
                Ok(link) if !link.is_empty() => {
                    coordinator.inner.parent.clipboard().set_text(&link);
                    coordinator.announce(&t!("group-call-invite-copied"), Class::Info);
                }
                Ok(_) => coordinator.report(&t!("group-call-no-invite-link")),
                Err(error) => coordinator.report(&t!(
                    "group-call-invite-unavailable",
                    error = error.to_string()
                )),
            }
        });
    }

    fn finish(self: &Rc<Self>, reason: GroupCallEnd) {
        if self.inner.active.borrow().is_none() {
            return;
        }
        let was_sharing = self.inner.active.borrow().as_ref().is_some_and(|active| {
            active.sharing || active.share_stopping || active.share_unconfirmed
        });
        // Stopping the engine stops the media thread and the native instance,
        // and with it the screen capturer. Out of the cell first, as in
        // `shutdown`: that teardown waits for the media thread, and the cell
        // is not held borrowed across it.
        let mut active = self.inner.active.borrow_mut().take();
        let engine_stopped = active
            .as_mut()
            .and_then(|active| active.engine.take())
            .is_none_or(GroupEngine::shut_down);
        drop(active);
        self.forget_mute_states();
        self.notify_busy();
        // A call that ends while the screen is out takes the share with it.
        // The user has no other way to learn their screen is private again —
        // unless the engine would not stop, which it has said itself, and
        // then the screen may not be private at all.
        if was_sharing && engine_stopped {
            self.announce(&tg_summary::screen_share_announcement(false), Class::Urgent);
        }
        self.announce(
            &tg_summary::group_call_ended_announcement(reason),
            Class::Urgent,
        );
        // Out of the cell first, as in `shutdown`: closing re-enters here.
        let window = self.inner.window.borrow_mut().take();
        if let Some(window) = window {
            window.window.close();
        }
    }

    /// The next call's first participant list is a snapshot again, not news.
    fn forget_mute_states(&self) {
        *self.inner.mute_states.borrow_mut() = (None, HashMap::new());
    }

    fn fail(self: &Rc<Self>, message: &str) {
        self.announce(message, Class::Urgent);
        self.set_status_text(message);
        // A join the server accepted still counts this account in the call
        // after the media gives up: the room would go on listing the user,
        // and the chat would offer a way back into a call they are not in.
        let joined = self
            .inner
            .active
            .borrow()
            .as_ref()
            .filter(|active| active.joined)
            .map(|active| active.group_call_id);
        if let Some(group_call_id) = joined {
            self.leave_on_server(group_call_id);
        }
        self.finish(GroupCallEnd::Disconnected);
    }

    /// An outcome the user asked for, spoken but not fatal.
    fn report(&self, message: &str) {
        self.announce(message, Class::Urgent);
        self.set_status_text(message);
    }

    fn announce(&self, message: &str, class: Class) {
        self.inner.announcer.announce(class, message);
    }

    /// How an engine that will not stop tells the user so (invariant 156).
    /// Urgent: whatever it was sending may still be going out.
    fn unresponsive_notice(&self) -> Unresponsive {
        let announcer = self.inner.announcer.clone();
        Box::new(move || {
            announcer.announce(Class::Urgent, &t!("call-native-unresponsive"));
        })
    }

    // ------------------------------------------------------------------
    // Window
    // ------------------------------------------------------------------

    pub(crate) fn present_window(self: &Rc<Self>) {
        if let Some(window) = self.inner.window.borrow().as_ref() {
            window.window.present();
        }
    }

    fn ensure_window(self: &Rc<Self>, chat_id: ChatId) {
        if self.inner.window.borrow().is_some() {
            self.present_window();
            return;
        }
        let title = self
            .inner
            .session
            .store
            .chat(chat_id)
            .map(|chat| chat.title)
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| t!("group-call-untitled"));
        let inventory = self
            .inner
            .native
            .as_ref()
            .ok()
            .map(|native| native.devices());
        let settings = self.inner.prefs.get();
        let window = CallWindow::new(
            &self.inner.application,
            &title,
            inventory.as_ref(),
            &settings.audio_input,
            &settings.audio_output,
            Rc::downgrade(self),
        );
        window.window.present();
        *self.inner.window.borrow_mut() = Some(window);
    }

    fn set_status_now(&self, connecting: bool) {
        let Some(active) = self.inner.active.borrow().as_ref().map(|active| {
            (
                active.group_call_id,
                self.inner.session.store.group_call(active.group_call_id),
            )
        }) else {
            return;
        };
        let (group_call_id, call) = active;
        let participants = self
            .inner
            .session
            .store
            .group_call_participants(group_call_id);
        let speaking: Vec<String> = participants
            .iter()
            .filter(|participant| participant.is_speaking)
            .map(|participant| self.sender_name(participant.participant_id))
            .collect();
        let title = call
            .as_ref()
            .map(|call| call.title.clone())
            .unwrap_or_default();
        let count = call
            .as_ref()
            .map(|call| call.participant_count)
            .unwrap_or(participants.len() as i64);
        self.set_status_text(&tg_summary::group_call_status(
            connecting, &title, count, &speaking,
        ));
    }

    fn set_status_text(&self, text: &str) {
        if let Some(window) = self.inner.window.borrow().as_ref() {
            window.status.set_label(text);
        }
    }

    fn refresh_window(self: &Rc<Self>) {
        self.set_status_now(
            !self
                .inner
                .active
                .borrow()
                .as_ref()
                .is_some_and(|active| active.connected),
        );
        self.refresh_participants();
        self.refresh_controls();
    }

    /// Says who just muted or unmuted, at `Class::Chatter`.
    ///
    /// A one-to-one call announces this as `Info`, because there is nothing
    /// else in the window that can carry it. A video chat is different: the
    /// participant list already reads each person's state, and a call with
    /// twenty people in it would otherwise talk over everything the user was
    /// doing. `Chatter` is the class for exactly that trade — silent at the
    /// default tier, available to anyone who turns verbosity up.
    fn announce_mute_changes(
        self: &Rc<Self>,
        group_call_id: GroupCallId,
        participants: &[GroupCallParticipant],
    ) {
        // Compared and replaced under the borrow, spoken after it: naming
        // and announcing run code of their own, and none of it should find
        // the history held.
        let changed: Vec<(MessageSender, bool)> = {
            let mut history = self.inner.mute_states.borrow_mut();
            let first_load = history.0 != Some(group_call_id) || history.1.is_empty();
            let mut changed = Vec::new();
            let mut next = HashMap::with_capacity(participants.len());
            for participant in participants {
                let muted = participant.is_muted_for_all_users;
                if !first_load
                    && !participant.is_current_user
                    && history
                        .1
                        .get(&participant.participant_id)
                        .is_some_and(|was| *was != muted)
                {
                    changed.push((participant.participant_id, muted));
                }
                next.insert(participant.participant_id, muted);
            }
            *history = (Some(group_call_id), next);
            changed
        };
        for (participant_id, muted) in changed {
            let name = self.sender_name(participant_id);
            self.announce(
                &tg_summary::participant_mute_change(&name, muted),
                Class::Chatter,
            );
        }
    }

    fn refresh_controls(self: &Rc<Self>) {
        let Some(window) = self.inner.window.borrow().as_ref().map(CallWindow::handles) else {
            return;
        };
        let (group_call_id, muted) = match self.inner.active.borrow().as_ref() {
            Some(active) => (active.group_call_id, active.muted),
            None => return,
        };
        let me = self.inner.session.store.group_call_self(group_call_id);
        let state = group_call::self_mute_state(me.as_ref(), muted);
        let label = tg_summary::self_mute_label(state);
        window.mute.set_label(&label);
        window
            .mute
            .update_property(&[gtk::accessible::Property::Label(&label)]);

        let call = self.inner.session.store.group_call(group_call_id);
        let can_manage = call.as_ref().is_some_and(|call| call.can_be_managed);
        window.end.set_visible(can_manage);

        // Absent, not disabled: an unreachable control still costs a tab stop.
        match self.screen_share_entry() {
            group_call::ScreenShareEntry::Unavailable => window.share.set_visible(false),
            entry => {
                let label =
                    tg_summary::screen_share_label(entry == group_call::ScreenShareEntry::Stop);
                window.share.set_visible(true);
                window.share.set_label(&label);
                window.share.update_property(&[
                    gtk::accessible::Property::Label(&label),
                    gtk::accessible::Property::Description(&tg_summary::shortcut_hint(
                        &self.inner.prefs.keymap(),
                        Command::ShareScreen,
                    )),
                ]);
            }
        }
    }

    /// Starts or stops sharing this client's screen.
    ///
    /// Nothing on screen moves here: the button and the announcement wait for
    /// the engine, the same rule the microphone follows. A screen going out to
    /// other people is not something the user can check for themselves, so the
    /// surface must not claim it before it is true.
    fn toggle_screen_share(self: &Rc<Self>) {
        // Ctrl+Shift+S reaches here as well as the button, and the button is
        // absent wherever sharing is not allowed. So the decision is taken
        // again rather than assumed, or the shortcut would negotiate a share
        // in a call that has no control for it — on Wayland, before the RTC
        // connection, or while an administrator has this microphone shut.
        if self.screen_share_entry() == group_call::ScreenShareEntry::Unavailable {
            self.announce(&t!("group-call-screen-unavailable"), Class::Info);
            return;
        }
        let action = {
            let mut active_ref = self.inner.active.borrow_mut();
            let Some(active) = active_ref.as_mut() else {
                return;
            };
            let Some(engine) = active.engine.as_ref() else {
                return;
            };
            if active.sharing {
                engine.stop_presentation();
                // Cleared on the way out rather than on the engine's answer:
                // stopping must never be blocked by a stop that failed, or the
                // screen stays shared with no way to take it back. Only the
                // sentence waits: the engine confirms the screen is out of the
                // capture (`PresentationStopped`) or says it may not be
                // (`ControlFailed`).
                active.sharing = false;
                active.share_pending = false;
                active.share_stopping = true;
                active.share_generation += 1;
                Some(false)
            } else if active.share_pending {
                // Already negotiating. Saying so is better than silence on a
                // button that looks like it did nothing.
                None
            } else {
                engine.start_presentation();
                active.share_pending = true;
                active.share_generation += 1;
                Some(true)
            }
        };
        match action {
            Some(false) => {
                self.refresh_controls();
                self.end_screen_sharing();
            }
            Some(true) => self.announce(&t!("group-call-screen-starting"), Class::Info),
            None => self.announce(&t!("group-call-screen-already-starting"), Class::Info),
        }
    }

    /// What the screen-sharing control offers right now. One decision, read by
    /// the button, the shortcut and the refresh alike.
    fn screen_share_entry(&self) -> group_call::ScreenShareEntry {
        let (group_call_id, sharing, connected, engine_can_share) =
            match self.inner.active.borrow().as_ref() {
                Some(active) => (
                    active.group_call_id,
                    active.sharing,
                    active.connected,
                    active
                        .engine
                        .as_ref()
                        .is_some_and(GroupEngine::can_share_screen),
                ),
                None => return group_call::ScreenShareEntry::Unavailable,
            };
        if !engine_can_share {
            return group_call::ScreenShareEntry::Unavailable;
        }
        let Some(call) = self.inner.session.store.group_call(group_call_id) else {
            return group_call::ScreenShareEntry::Unavailable;
        };
        let me = self.inner.session.store.group_call_self(group_call_id);
        group_call::screen_share_entry(&call, me.as_ref(), connected, sharing)
    }

    /// The engine confirmed a share is down, its screen out of the capture.
    ///
    /// A stop the user asked for was cleared, and sent to the server, when it
    /// was asked; all that is left is to say so. A share that ended by itself
    /// — the capture command exited, or its connection gave up — is cleared
    /// and ended on the server here, and the sentence names why, because
    /// nothing the user did prompted it. Only the share the user believes is
    /// running is: one they have stopped answers through its own stop, and a
    /// newer attempt is not this notice's to cancel.
    fn screen_share_stopped(self: &Rc<Self>, cause: ShareEnd) {
        if cause == ShareEnd::Requested {
            match self.inner.active.borrow_mut().as_mut() {
                Some(active) => active.share_stopping = false,
                None => return,
            }
            self.announce(
                &tg_summary::screen_share_ended(summary_share_end(cause)),
                Class::Urgent,
            );
            return;
        }
        // A share still waiting for its connection ends here too, when that
        // connection fails or its capture exits first.
        let lost = self
            .inner
            .active
            .borrow_mut()
            .as_mut()
            .and_then(ActiveCall::share_ended_by_engine);
        let Some(lost) = lost else {
            return;
        };
        self.refresh_controls();
        self.end_screen_sharing();
        let sentence = match lost {
            LostShare::Running => tg_summary::screen_share_ended(summary_share_end(cause)),
            LostShare::Starting => {
                tg_summary::call_control_failed(tg_summary::CallControl::StartScreenShare)
            }
        };
        self.announce(&sentence, Class::Urgent);
    }

    /// Tells the server the screen share is over. Always sent, even when the
    /// engine's own stop failed, so the call's participants stop being offered
    /// a stream that is no longer produced.
    fn end_screen_sharing(self: &Rc<Self>) {
        let Some(group_call_id) = self.active_call_id() else {
            return;
        };
        self.end_screen_sharing_for(group_call_id);
    }

    /// Ends a share on a named call, which may no longer be the one in hand —
    /// a start that the server accepted and nothing here can now produce still
    /// has to be taken back.
    fn end_screen_sharing_for(self: &Rc<Self>, group_call_id: GroupCallId) {
        let session = Arc::clone(&self.inner.session);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            if let Err(error) = session.end_group_call_screen_sharing(group_call_id).await {
                if let Some(coordinator) = weak.upgrade() {
                    coordinator.report(&t!(
                        "group-call-screen-stop-refused",
                        error = error.to_string()
                    ));
                }
            }
        });
    }

    /// Trades the engine's presentation offer for the server's answer.
    fn start_screen_sharing(self: &Rc<Self>, payload: String, audio_source_id: i32) {
        let Some((group_call_id, generation, join_generation)) =
            self.inner.active.borrow().as_ref().map(|active| {
                (
                    active.group_call_id,
                    active.share_generation,
                    active.join_generation,
                )
            })
        else {
            return;
        };
        let session = Arc::clone(&self.inner.session);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = session
                .start_group_call_screen_sharing(group_call_id, audio_source_id, &payload)
                .await;
            let Some(coordinator) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(response) => {
                    let sent = {
                        let active = coordinator.inner.active.borrow();
                        match active.as_ref() {
                            // Only the engine that produced this offer may
                            // have it: leaving and rejoining during the await
                            // leaves a different engine with a different
                            // synchronization source behind `active`.
                            Some(active)
                                if active.group_call_id == group_call_id
                                    && active.share_generation == generation
                                    && active.share_pending =>
                            {
                                match active.engine.as_ref() {
                                    Some(engine) => {
                                        engine.connect_presentation(response);
                                        true
                                    }
                                    None => false,
                                }
                            }
                            _ => false,
                        }
                    };
                    // This call is gone, or has been left and rejoined. The
                    // server accepted a presentation nothing will now produce.
                    if !sent {
                        coordinator.share_attempt_over(group_call_id, generation, join_generation);
                        coordinator.end_screen_sharing_for(group_call_id);
                    }
                }
                Err(error) => {
                    coordinator.share_attempt_over(group_call_id, generation, join_generation);
                    coordinator.announce(
                        &t!("group-call-screen-refused", error = error.to_string()),
                        Class::Urgent,
                    );
                }
            }
        });
    }

    /// A share attempt that will never reach the wire: the server refused it,
    /// or its answer arrived for an attempt that is over.
    ///
    /// Its pending state is cleared only while it is still the attempt in
    /// hand — a stale answer must not cancel a newer share, possibly in
    /// another call. And the presentation connection it opened is closed on
    /// the engine that opened it: `ntg_init_presentation` already ran, and
    /// NTgCalls refuses the next share on that engine while the connection
    /// exists. Not when a newer share is now using that engine.
    fn share_attempt_over(
        self: &Rc<Self>,
        group_call_id: GroupCallId,
        share_generation: u64,
        join_generation: u64,
    ) {
        {
            let mut active = self.inner.active.borrow_mut();
            let Some(active) = active.as_mut().filter(|active| {
                active.group_call_id == group_call_id && active.join_generation == join_generation
            }) else {
                return;
            };
            if active.share_generation == share_generation {
                active.share_pending = false;
                active.sharing = false;
                active.share_generation += 1;
            }
            if !active.sharing && !active.share_pending {
                if let Some(engine) = active.engine.as_ref() {
                    engine.abandon_presentation();
                }
            }
        }
        self.refresh_controls();
    }

    /// A share that never got on the wire. Puts the button back where it was.
    fn cancel_screen_share(self: &Rc<Self>) {
        if let Some(active) = self.inner.active.borrow_mut().as_mut() {
            active.share_pending = false;
            active.sharing = false;
            // Any answer still in flight belongs to an attempt that is over.
            active.share_generation += 1;
        }
        self.refresh_controls();
    }

    fn refresh_participants(self: &Rc<Self>) {
        let Some(group_call_id) = self.active_call_id() else {
            return;
        };
        let participants = self
            .inner
            .session
            .store
            .group_call_participants(group_call_id);
        self.announce_mute_changes(group_call_id, &participants);
        let rows: Vec<(MessageSender, String)> = participants
            .iter()
            .map(|participant| {
                (
                    participant.participant_id,
                    tg_summary::group_call_participant_label(
                        &self.sender_name(participant.participant_id),
                        participant,
                    ),
                )
            })
            .collect();
        if let Some(window) = self.inner.window.borrow().as_ref() {
            window.set_participants(&rows);
        }
    }

    fn sender_name(&self, sender: MessageSender) -> String {
        match sender {
            MessageSender::User(user_id) => crate::calls::user_name(&self.inner.session, user_id)
                .unwrap_or_else(|| t!("calls-telegram-user")),
            MessageSender::Chat(chat_id) => self
                .inner
                .session
                .store
                .chat(chat_id)
                .map(|chat| chat.title)
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| t!("group-call-unnamed-chat")),
        }
    }

    /// The context menu of one participant row, built from the pure decision
    /// layer so the menu cannot offer what the server would refuse.
    fn present_participant_menu(
        self: &Rc<Self>,
        row: &gtk::ListBoxRow,
        participant_id: MessageSender,
        anchor: crate::menu::Anchor<'_>,
    ) {
        let Some(group_call_id) = self.active_call_id() else {
            return;
        };
        let Some((participant, can_manage)) =
            self.participant_rights(group_call_id, participant_id)
        else {
            return;
        };
        let name = self.sender_name(participant_id);
        let actions = group_call::participant_actions(&participant, can_manage);
        if actions.is_empty() {
            return;
        }
        let lines: Vec<crate::menu::MenuLine> = actions
            .iter()
            .map(|action| {
                crate::menu::MenuLine::Item(crate::menu::MenuItem {
                    id: action_id(*action).to_owned(),
                    label: tg_summary::participant_action_label(*action, &name),
                    accelerator: None,
                })
            })
            .collect();
        let weak = Rc::downgrade(self);
        crate::menu::present(
            row,
            anchor,
            lines,
            &t!("group-call-participant-actions", name = name.as_str()),
            move |id| {
                let Some(coordinator) = weak.upgrade() else {
                    return;
                };
                match id {
                    "mute-for-all" => coordinator.mute_participant(participant_id, true),
                    "allow-to-unmute" => coordinator.mute_participant(participant_id, false),
                    "raise-hand" => coordinator.toggle_hand(participant_id, true),
                    "lower-hand" => coordinator.toggle_hand(participant_id, false),
                    _ => {}
                }
            },
            || {},
        );
    }
}

fn action_id(action: ParticipantAction) -> &'static str {
    match action {
        ParticipantAction::MuteForAll => "mute-for-all",
        ParticipantAction::AllowToUnmute => "allow-to-unmute",
        ParticipantAction::LowerHand => "lower-hand",
        ParticipantAction::RaiseHand => "raise-hand",
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(task) = self.events_task.borrow_mut().take() {
            task.abort();
        }
    }
}

struct WindowHandles {
    mute: gtk::Button,
    share: gtk::Button,
    end: gtk::Button,
}

struct CallWindow {
    window: adw::ApplicationWindow,
    status: gtk::Label,
    participants: gtk::ListBox,
    mute: gtk::Button,
    share: gtk::Button,
    end: gtk::Button,
    /// Which participants the list currently shows, so a refresh that changes
    /// nothing does not rebuild rows under the reading cursor.
    shown: RefCell<Vec<(MessageSender, String)>>,
    /// The device menus, kept so they can follow a call that moves to
    /// another device without them.
    device_choices: Vec<crate::calls::DeviceChoice>,
}

impl CallWindow {
    fn handles(&self) -> WindowHandles {
        WindowHandles {
            mute: self.mute.clone(),
            share: self.share.clone(),
            end: self.end.clone(),
        }
    }

    fn new(
        application: &adw::Application,
        title: &str,
        inventory: Option<&crate::call_native::DeviceInventory>,
        microphone: &DevicePreference,
        speaker: &DevicePreference,
        coordinator: Weak<Coordinator>,
    ) -> Self {
        // Not `transient_for`: see `calls.rs`. A window manager treats a
        // transient window as a dialog of its parent and keeps it out of
        // Alt+Tab, which is the opposite of what a call window is for.
        let window = adw::ApplicationWindow::builder()
            .application(application)
            .title(t!("group-call-window-title", title = title))
            .default_width(480)
            .default_height(560)
            .build();

        let heading = gtk::Label::builder()
            .label(title)
            .css_classes(["title-1"])
            .wrap(true)
            .build();
        heading.set_accessible_role(gtk::AccessibleRole::Heading);

        let status = gtk::Label::builder()
            .label(t!("group-call-joining"))
            .wrap(true)
            .build();
        status.set_accessible_role(gtk::AccessibleRole::Status);

        let participants = gtk::ListBox::new();
        participants.set_selection_mode(gtk::SelectionMode::Single);
        participants.add_css_class("card-list");
        let keymap = coordinator
            .upgrade()
            .map(|coordinator| coordinator.inner.prefs.keymap())
            .unwrap_or_default();
        participants.update_property(&[
            gtk::accessible::Property::Label(&t!("group-call-participants")),
            gtk::accessible::Property::Description(&tg_summary::participants_description(&keymap)),
        ]);
        // Left and Right inside a list otherwise reach the window and look
        // like the row was activated.
        crate::focus::ignore_horizontal_arrows(&participants);
        let scroller = gtk::ScrolledWindow::builder()
            .child(&participants)
            .vexpand(true)
            .build();

        // Joined muted, always, so the button starts out offering the
        // microphone; `refresh_controls` keeps it in step from then on.
        let mute_label = tg_summary::self_mute_label(SelfMuteState::Muted);
        let mute = gtk::Button::builder().label(mute_label.as_str()).build();
        mute.update_property(&[
            gtk::accessible::Property::Label(&mute_label),
            gtk::accessible::Property::Description(&tg_summary::shortcut_hint(
                &keymap,
                Command::MuteMicrophone,
            )),
        ]);
        // Hidden until the call is known to allow it, so a share that cannot
        // happen costs no tab stop. Its label is its accessible name because
        // the one button says two different things.
        let share = gtk::Button::builder()
            .label(tg_summary::screen_share_label(false).as_str())
            .visible(false)
            .build();
        share.update_property(&[
            gtk::accessible::Property::Label(&tg_summary::screen_share_label(false)),
            gtk::accessible::Property::Description(&tg_summary::shortcut_hint(
                &keymap,
                Command::ShareScreen,
            )),
        ]);
        let invite = gtk::Button::builder()
            .label(t!("group-call-copy-invite"))
            .build();
        let leave = gtk::Button::builder().label(t!("group-call-leave")).build();
        let end = gtk::Button::builder()
            .label(t!("group-call-end-for-everyone"))
            .css_classes(["destructive-action"])
            .visible(false)
            .build();

        let actions = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        actions.set_halign(gtk::Align::Center);
        actions.add_css_class("call-actions");
        actions.append(&mute);
        actions.append(&share);
        actions.append(&invite);
        actions.append(&leave);
        actions.append(&end);

        let devices = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let mut device_choices = Vec::new();
        if let Some(inventory) = inventory {
            for (kind, preference) in [
                (DeviceKind::Microphone, microphone),
                (DeviceKind::Speaker, speaker),
            ] {
                let choice = crate::calls::device_choice(inventory, kind, preference);
                choice.connect_selected({
                    let coordinator = coordinator.clone();
                    move |preference| {
                        if let Some(coordinator) = coordinator.upgrade() {
                            coordinator.update_device(kind, preference);
                        }
                    }
                });
                devices.append(&choice.row);
                device_choices.push(choice);
            }
        }

        let content = gtk::Box::new(gtk::Orientation::Vertical, 12);
        content.add_css_class("call");
        content.set_margin_top(18);
        content.set_margin_bottom(18);
        content.set_margin_start(18);
        content.set_margin_end(18);
        content.append(&heading);
        content.append(&status);
        content.append(&scroller);
        content.append(&actions);
        content.append(&devices);
        window.set_content(Some(&content));

        crate::calls::on_click(&mute, &coordinator, |c| c.toggle_mute());
        crate::calls::on_click(&share, &coordinator, |c| c.toggle_screen_share());
        crate::calls::on_click(&invite, &coordinator, |c| c.copy_invite_link());
        crate::calls::on_click(&leave, &coordinator, |c| c.leave());
        crate::calls::on_click(&end, &coordinator, |c| c.end_for_everyone());
        window.connect_close_request({
            let coordinator = coordinator.clone();
            move |_| {
                if let Some(coordinator) = coordinator.upgrade() {
                    if coordinator.inner.active.borrow().is_some() {
                        coordinator.leave();
                    }
                }
                glib::Propagation::Proceed
            }
        });

        // Ctrl+Shift+M mutes from anywhere in the window, and the context menu
        // keys open the focused participant's actions. Capture phase, because
        // `gtk::ListBox` binds Return and Space at class level.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let coordinator = coordinator.clone();
            let participants = participants.clone();
            let focus_in_participants = {
                let window = window.clone();
                let list = participants.clone();
                move || {
                    crate::focus::is_within(window.clone().upcast_ref(), &[list.clone().upcast()])
                }
            };
            move |controller, key, _, state| {
                let Some(coordinator) = coordinator.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                let keymap = coordinator.inner.prefs.keymap();
                let chord = crate::keymap::chord_of(controller, key, state);
                let pressed = |command| chord.as_ref().is_some_and(|c| keymap.matches(command, c));
                if pressed(Command::MuteMicrophone) {
                    coordinator.toggle_mute();
                    return glib::Propagation::Stop;
                }
                // The button is hidden where sharing is not allowed, so the
                // key answers for itself rather than checking again.
                if pressed(Command::ShareScreen) {
                    coordinator.toggle_screen_share();
                    return glib::Propagation::Stop;
                }
                // Only while the reading cursor is actually in the list.
                // The selection survives focus moving to Leave or a device
                // button, so an ungated Ctrl+M there would mute whoever
                // happened to be selected last rather than the person under
                // the cursor.
                if pressed(Command::MuteParticipant) && focus_in_participants() {
                    let participant = participants
                        .selected_row()
                        .and_then(|row| participant_of(&row));
                    coordinator.mute_shortcut(participant);
                    return glib::Propagation::Stop;
                }
                if crate::menu::is_context_menu_key(key, state) {
                    if let Some(row) = participants.selected_row() {
                        if let Some(sender) = participant_of(&row) {
                            let widget: gtk::Widget = row.clone().upcast();
                            coordinator.present_participant_menu(
                                &row,
                                sender,
                                crate::menu::Anchor::Widget(&widget),
                            );
                            return glib::Propagation::Stop;
                        }
                    }
                }
                glib::Propagation::Proceed
            }
        });
        window.add_controller(keys);

        // Escape leaves the video-chat window for Lingram without leaving the
        // call, in the bubble phase so a participant menu or a device
        // combobox still owns Escape while it is open.
        if let Some(owner) = coordinator.upgrade() {
            window.add_controller(crate::calls::escape_to_main_window(
                &owner.inner.parent,
                &owner.inner.announcer,
                &owner.inner.prefs,
            ));
            owner.inner.announcer.add_root(&window);
        }

        Self {
            window,
            status,
            participants,
            mute,
            share,
            end,
            shown: RefCell::new(Vec::new()),
            device_choices,
        }
    }

    /// Updates the participant list, keeping the user's place in it.
    ///
    /// A row's narration changes whenever somebody starts or stops speaking,
    /// so with the same people in the same order the rows are relabelled in
    /// place: rebuilding them would take the focused row out from under the
    /// reader every few seconds. When people join, leave or move, the list
    /// is rebuilt, the same person is selected again, and focus goes back
    /// into the list if it was there.
    fn set_participants(&self, rows: &[(MessageSender, String)]) {
        if *self.shown.borrow() == rows {
            return;
        }
        let same_people = {
            let shown = self.shown.borrow();
            shown.len() == rows.len() && shown.iter().zip(rows).all(|((was, _), (is, _))| was == is)
        };
        if same_people {
            let previous = self.shown.borrow().clone();
            for (index, ((_, label), (_, old))) in rows.iter().zip(&previous).enumerate() {
                if label == old {
                    continue;
                }
                let Some(row) = i32::try_from(index)
                    .ok()
                    .and_then(|index| self.participants.row_at_index(index))
                else {
                    continue;
                };
                if let Some(text) = row.child().and_downcast::<gtk::Label>() {
                    text.set_label(label);
                }
                row.update_property(&[gtk::accessible::Property::Label(label)]);
            }
            *self.shown.borrow_mut() = rows.to_vec();
            return;
        }

        let had_focus = self.participants.focus_child().is_some();
        let focused = self
            .participants
            .selected_row()
            .and_then(|row| participant_of(&row));
        while let Some(child) = self.participants.first_child() {
            self.participants.remove(&child);
        }
        for (sender, label) in rows {
            let text = gtk::Label::builder()
                .label(label)
                .xalign(0.0)
                .wrap(true)
                .build();
            // One accessible node per row: the row carries the whole
            // narration and the label inside it must not be read again.
            text.set_accessible_role(gtk::AccessibleRole::Presentation);
            let row = gtk::ListBoxRow::builder().child(&text).build();
            row.update_property(&[gtk::accessible::Property::Label(label)]);
            unsafe {
                row.set_data("participant", *sender);
            }
            self.participants.append(&row);
        }
        *self.shown.borrow_mut() = rows.to_vec();

        if let Some(focused) = focused {
            let mut index = 0;
            while let Some(row) = self.participants.row_at_index(index) {
                if participant_of(&row) == Some(focused) {
                    self.participants.select_row(Some(&row));
                    break;
                }
                index += 1;
            }
        }
        // Removing the focused row left the window with no focus at all;
        // selecting is not focusing. The same person's row, or the first
        // row if they left, takes it back.
        if had_focus {
            crate::focus::focus_list_row(&self.participants);
        }
    }
}

fn participant_of(row: &gtk::ListBoxRow) -> Option<MessageSender> {
    // SAFETY: the value is written once per row in `set_participants` with
    // the same type, and rows are never shared between lists.
    unsafe {
        row.data::<MessageSender>("participant")
            .map(|ptr| *ptr.as_ref())
    }
}

impl Coordinator {
    fn update_device(self: &Rc<Self>, kind: DeviceKind, preference: DevicePreference) {
        {
            let mut active = self.inner.active.borrow_mut();
            let Some(active) = active.as_mut() else {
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
                DeviceKind::Camera => return,
            }
        }
        self.push_devices();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call() -> ActiveCall {
        ActiveCall {
            group_call_id: 7,
            chat_id: -100,
            muted: true,
            connected: true,
            joined: true,
            microphone: DevicePreference::default(),
            speaker: DevicePreference::default(),
            microphone_chosen_here: false,
            speaker_chosen_here: false,
            applied_microphone: None,
            applied_speaker: None,
            server_mute_unsent: false,
            sharing: false,
            share_pending: false,
            share_stopping: false,
            share_unconfirmed: false,
            unmute_pending: false,
            share_generation: 0,
            join_generation: 1,
            force_retried: false,
            engine: None,
        }
    }

    fn device(id: &str) -> DevicePreference {
        DevicePreference {
            name: id.to_owned(),
            id: id.to_owned(),
        }
    }

    fn me(muted: bool, can_unmute_self: bool) -> GroupCallParticipant {
        GroupCallParticipant {
            participant_id: MessageSender::User(1),
            audio_source_id: 0,
            bio: String::new(),
            is_current_user: true,
            is_speaking: false,
            is_hand_raised: false,
            can_be_muted_for_all_users: false,
            can_be_unmuted_for_all_users: false,
            is_muted_for_all_users: muted,
            is_muted_for_current_user: false,
            can_unmute_self,
            volume_level: 10000,
            order: "1".to_owned(),
        }
    }

    #[test]
    fn a_video_chat_follows_settings_except_where_its_window_chose() {
        let mut active = call();
        active.follow_settings(device("headset-mic"), device("headset"));
        assert_eq!(active.microphone, device("headset-mic"));
        assert_eq!(active.speaker, device("headset"));

        active.speaker = device("laptop");
        active.speaker_chosen_here = true;
        active.follow_settings(device("usb-mic"), device("tv"));
        assert_eq!(active.microphone, device("usb-mic"));
        assert_eq!(
            active.speaker,
            device("laptop"),
            "the window's choice holds"
        );
    }

    #[test]
    fn a_share_whose_connection_fails_before_it_starts_is_over() {
        let mut active = call();
        active.share_pending = true;
        assert_eq!(active.share_ended_by_engine(), Some(LostShare::Starting));
        assert!(
            !active.share_pending,
            "every later press would say it is starting"
        );
        assert_eq!(active.share_generation, 1);

        let mut active = call();
        active.sharing = true;
        assert_eq!(active.share_ended_by_engine(), Some(LostShare::Running));
        assert!(!active.sharing);

        // Nothing out and nothing asked for: a late notice for an old share.
        assert_eq!(call().share_ended_by_engine(), None);
    }

    #[test]
    fn a_refused_stop_of_a_connecting_share_ends_that_share() {
        let mut active = call();
        active.share_pending = true;
        assert!(active.stop_refused());
        assert!(!active.share_pending);
        assert!(active.share_unconfirmed);

        // The user's own stop, with a new share already asked for behind
        // it: the refusal is the old stop's, and the new attempt stands.
        let mut active = call();
        active.share_stopping = true;
        active.share_pending = true;
        assert!(!active.stop_refused());
        assert!(active.share_pending);
        assert!(!active.share_stopping);
        assert!(active.share_unconfirmed);
    }

    #[test]
    fn a_mute_pressed_before_the_participant_was_known_is_sent_once_it_is() {
        let mut active = call();
        active.muted = false;
        active.server_mute_unsent = true;
        // Joined muted; the user has unmuted since.
        assert_eq!(active.unsent_server_mute(&me(true, true)), Some(false));
        assert_eq!(
            active.unsent_server_mute(&me(true, true)),
            None,
            "owed once, not on every list"
        );

        // Already what the server holds: nothing to write.
        let mut active = call();
        active.server_mute_unsent = true;
        assert_eq!(active.unsent_server_mute(&me(true, true)), None);
        assert!(!active.server_mute_unsent);

        // An administrator's mute owes nothing back.
        let mut active = call();
        active.muted = false;
        active.server_mute_unsent = true;
        assert_eq!(active.unsent_server_mute(&me(true, false)), None);

        // Nothing pressed early: nothing owed.
        let mut active = call();
        active.muted = false;
        assert_eq!(active.unsent_server_mute(&me(true, true)), None);
    }
}
