//! What the conversation header's private-call controls offer, and what a
//! chat can be called with from the chat list and the start-call keys.
//!
//! The rule itself is that a call button exists for a regular user who is
//! not yourself, with one addition this client needs: **a call in progress
//! removes the controls entirely**.
//!
//! Removing rather than disabling is the same decision the rest of this app
//! makes about controls that cannot act — a hidden button costs no tab stop,
//! while a disabled one is a stop that says "no". It also keeps a promise the
//! call surface cannot otherwise keep: there is exactly one call at a time
//! (`calls.rs` refuses a second and says so), so a Start-call button during a
//! call is a control that lies.
//!
//! No GTK, no TDLib round trip: everything here is decided from state the
//! store already holds, so the header can be rebuilt on every call event.

use crate::group_call::VideoChatEntry;
use crate::types::{CallState, ChatKind, GroupCallId, UserId, UserKind};

/// The two private-call controls of a conversation header.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CallControls {
    pub voice: bool,
    pub video: bool,
}

impl CallControls {
    /// Both controls, as an ordinary one-to-one chat with an idle app offers.
    fn both() -> CallControls {
        CallControls {
            voice: true,
            video: true,
        }
    }

    pub fn any(self) -> bool {
        self.voice || self.video
    }
}

/// Which call controls this chat's header shows.
///
/// * `kind` — the chat being read.
/// * `my_id` — the signed-in user, so Saved Messages offers no call.
/// * `other` — the other person's kind, `None` while the user is not in the
///   store yet. An unknown user gets no controls: a call that TDLib would
///   refuse must not be offered in the meantime.
/// * `call_in_progress` — this application is already in a call, private or
///   group. The controls come off for the duration.
pub fn call_controls(
    kind: &ChatKind,
    my_id: UserId,
    other: Option<UserKind>,
    call_in_progress: bool,
) -> CallControls {
    if call_in_progress {
        return CallControls::default();
    }
    let ChatKind::Private { user_id } = kind else {
        // A secret chat is deliberately included here: TDLib places the call
        // on the ordinary private chat with the same person, and that chat is
        // where the controls belong.
        return CallControls::default();
    };
    if *user_id == my_id {
        return CallControls::default();
    }
    match other {
        Some(UserKind::Regular) => CallControls::both(),
        _ => CallControls::default(),
    }
}

/// Whether a private call is still waiting for this user's answer — the only
/// time the answer and decline shortcuts may act on it.
///
/// Those keys work from every Lingram window, and Ctrl+Shift+A is also Attach
/// in an open conversation, so the gate has to be exact: while it holds, the
/// call takes the keys; otherwise they mean what they always meant.
///
/// * An outgoing call is not this user's to answer.
/// * `answered` — Accept or Decline was already chosen here. TDLib's update
///   is still in flight, so the call still reads as pending, and a second
///   press would send `acceptCall` twice, or accept a call just declined.
/// * Anything past `Pending` has been settled already.
pub fn awaits_answer(is_outgoing: bool, answered: bool, state: &CallState) -> bool {
    !is_outgoing && !answered && matches!(state, CallState::Pending { .. })
}

/// What a chat can be called with from outside its conversation header: the
/// chat list's Call submenu and the two start-call shortcuts. The same rules
/// as the header — [`call_controls`] for a person, the group's video-chat
/// entry ([`crate::group_call::entry`]) for a group or channel — so the menu,
/// the keys and the header never disagree about a chat.
///
/// An offer says what the chat allows, not what may start now: it does not
/// know about the call already running. It is acted on only through
/// [`call_choices`] and [`call_shortcut`], which weigh that call; started
/// straight from an offer, a second private call would begin during the
/// first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallOffer {
    /// A one-to-one call with this person.
    Person { user_id: UserId },
    /// The chat's video chat, in the state its header control shows.
    VideoChat(VideoChatEntry),
    /// Nothing to call, and why.
    Unavailable(CallRefusal),
}

/// Why a chat has no call to offer — said when a start-call key is pressed
/// on it, because a key that does nothing in silence is a broken key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallRefusal {
    /// The key was pressed with no chat row focused and no conversation open.
    NoChat,
    /// The chat with yourself.
    SavedMessages,
    Bot,
    DeletedAccount,
    /// The other person is not in the store yet. A call TDLib might refuse
    /// is not placed in the meantime ([`call_controls`]).
    PersonNotLoaded,
    /// A secret chat. TDLib places the call on the ordinary private chat with
    /// the same person, which is where the controls are.
    SecretChat,
    /// A group or channel with no video chat running and no right to start
    /// one.
    NoVideoChat,
    /// Video call on a group: this client never sends a camera into a video
    /// chat (invariant 27), so the key would promise what it cannot do.
    VideoChatHasNoCamera,
}

/// Which start-call command was pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallMedia {
    Voice,
    Video,
}

/// What a start-call shortcut does on the chat it targets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallShortcut {
    Person {
        user_id: UserId,
        video: bool,
    },
    VideoChat(VideoChatEntry),
    Refuse(CallRefusal),
    /// A call is already running and this would start or join another:
    /// say so and bring the running call's window up.
    Busy(RunningCall),
}

/// The call this application is in, from either coordinator. One call runs
/// at a time, of either kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunningCall {
    Private,
    VideoChat { group_call_id: GroupCallId },
}

/// What a chat offers to call.
///
/// * `kind`, `my_id`, `other` — as [`call_controls`] takes them.
/// * `video_chat` — the group's entry as [`crate::group_call::entry`]
///   decides it; ignored for a one-to-one chat.
///
/// Whether a call is already running is not asked: a group's entry stays
/// (it is how the user returns to the call), and a person's call is gated
/// by the caller — the menu hides it, the shortcut lets the call coordinator
/// say a call is in progress and bring its window up.
pub fn call_offer(
    kind: &ChatKind,
    my_id: UserId,
    other: Option<UserKind>,
    video_chat: VideoChatEntry,
) -> CallOffer {
    match kind {
        ChatKind::Private { user_id } if *user_id == my_id => {
            CallOffer::Unavailable(CallRefusal::SavedMessages)
        }
        ChatKind::Private { user_id } => match other {
            Some(UserKind::Regular) => CallOffer::Person { user_id: *user_id },
            Some(UserKind::Bot) => CallOffer::Unavailable(CallRefusal::Bot),
            Some(UserKind::Deleted) => CallOffer::Unavailable(CallRefusal::DeletedAccount),
            None => CallOffer::Unavailable(CallRefusal::PersonNotLoaded),
        },
        ChatKind::Secret { .. } => CallOffer::Unavailable(CallRefusal::SecretChat),
        ChatKind::BasicGroup | ChatKind::Supergroup { .. } => match video_chat {
            VideoChatEntry::None => CallOffer::Unavailable(CallRefusal::NoVideoChat),
            entry => CallOffer::VideoChat(entry),
        },
    }
}

/// Which entries the chat list's Call submenu holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CallChoices {
    pub voice: bool,
    pub video: bool,
    pub video_chat: bool,
}

impl CallChoices {
    pub fn any(self) -> bool {
        self.voice || self.video || self.video_chat
    }
}

/// The Call submenu for an offer, given the call this application is
/// already in. A person's call is removed while any call runs, exactly as the
/// header's buttons are. A video chat's entry stays only where
/// [`call_shortcut`] would act on it rather than answer
/// [`CallShortcut::Busy`]: the way back into the video chat already joined,
/// and a scheduled one's entry. Starting or joining another video chat
/// during a call is refused, so the menu does not offer it.
pub fn call_choices(offer: &CallOffer, running: Option<RunningCall>) -> CallChoices {
    match offer {
        CallOffer::Person { .. } if running.is_none() => CallChoices {
            voice: true,
            video: true,
            video_chat: false,
        },
        CallOffer::VideoChat(entry) => CallChoices {
            video_chat: matches!(
                video_chat_action(entry, running),
                CallShortcut::VideoChat(_)
            ),
            ..CallChoices::default()
        },
        _ => CallChoices::default(),
    }
}

/// What starting a call does — from a start-call key, the chat list's Call
/// submenu or the conversation header. `offer` is `None` when there is no
/// chat to act on; `running` is the call this application is already in.
///
/// One call at a time, of either kind: neither coordinator knows about the
/// other, so this is the one place both are asked. A second call is refused
/// with the running one's window brought up. Going back into the video chat
/// already joined is not a second call, and neither is a scheduled video
/// chat's entry, which starts it for its members or toggles a reminder
/// without joining.
pub fn call_shortcut(
    media: CallMedia,
    offer: Option<&CallOffer>,
    running: Option<RunningCall>,
) -> CallShortcut {
    match (offer, media) {
        (None, _) => CallShortcut::Refuse(CallRefusal::NoChat),
        (Some(CallOffer::Unavailable(refusal)), _) => CallShortcut::Refuse(*refusal),
        // An offer `call_offer` never makes, refused with the reason it
        // would have given rather than acted on as an entry with no control.
        (Some(CallOffer::VideoChat(VideoChatEntry::None)), _) => {
            CallShortcut::Refuse(CallRefusal::NoVideoChat)
        }
        (Some(CallOffer::VideoChat(_)), CallMedia::Video) => {
            CallShortcut::Refuse(CallRefusal::VideoChatHasNoCamera)
        }
        (Some(CallOffer::Person { user_id }), media) => match running {
            Some(running) => CallShortcut::Busy(running),
            None => CallShortcut::Person {
                user_id: *user_id,
                video: media == CallMedia::Video,
            },
        },
        (Some(CallOffer::VideoChat(entry)), CallMedia::Voice) => video_chat_action(entry, running),
    }
}

/// What acting on a video chat's entry does, given the call already
/// running: the one rule the Call submenu and the start-call keys share, so
/// neither has to borrow the other's arguments to ask it.
///
/// Going back into the video chat already joined is not a second call, and
/// neither is a scheduled one's entry, which starts it for its members or
/// toggles a reminder without joining. Starting one, or joining any other,
/// is.
fn video_chat_action(entry: &VideoChatEntry, running: Option<RunningCall>) -> CallShortcut {
    let starts_another = match entry {
        VideoChatEntry::None => return CallShortcut::Refuse(CallRefusal::NoVideoChat),
        VideoChatEntry::Return { .. } | VideoChatEntry::Scheduled { .. } => false,
        VideoChatEntry::Join { group_call_id, .. } => {
            running
                != Some(RunningCall::VideoChat {
                    group_call_id: *group_call_id,
                })
        }
        VideoChatEntry::Start { .. } => true,
    };
    match running {
        Some(running) if starts_another => CallShortcut::Busy(running),
        _ => CallShortcut::VideoChat(entry.clone()),
    }
}

/// What the other side of a one-to-one call just did to one of its streams.
///
/// A private call carries no participant list, so the only way a blind user
/// can tell that the other person muted themselves is to be told. tgcalls
/// signals it: the peer sends a `MediaStateMessage`, and NTgCalls turns that
/// into a remote-source change (`p2p_call.cpp` — `{0, micState, Microphone}`).
/// It is state the user has no other way to perceive, which is what
/// `Class::Info` is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteStream {
    Microphone,
    Camera,
    Screen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteStreamState {
    /// Sending.
    Active,
    /// Held, but still negotiated — a paused camera.
    Paused,
    /// Off.
    Inactive,
}

/// One remote media-state change, as the call window reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteMediaChange {
    pub stream: RemoteStream,
    pub state: RemoteStreamState,
}

/// This side's camera in a one-to-one call: what the engine was last asked
/// for, and what it last said it is doing.
///
/// The two differ while a toggle is in flight. The capture description the
/// engine is handed is built from the request, but the button and the
/// announcement follow the engine's read-back (invariant 65) — and a change
/// can only be noticed by comparing that answer with what was *confirmed*
/// before it. Comparing it with the request, which has already moved, finds
/// nothing to say, and the user is never told the camera came on.
///
/// Every description handed to the engine is counted — a toggle's and a
/// hotplug push's alike, since each carries the camera — and every answer
/// takes one off. Only the answer to the last one outstanding may move the
/// request: that description carried the user's latest choice, and every
/// earlier answer reports something sent before it. Inferring "in flight"
/// from the two differing failed after two toggles (they agree again), and
/// counting toggles alone failed after two pushes (their answers used the
/// toggle's count up); either way a stale "on" moved the request back, and
/// the next push turned on a camera the user had just turned off.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CameraState {
    requested: bool,
    confirmed: bool,
    /// Descriptions handed to the engine and not answered yet.
    pending: u32,
}

impl CameraState {
    pub fn new(enabled: bool) -> Self {
        Self {
            requested: enabled,
            confirmed: enabled,
            pending: 0,
        }
    }

    /// What the engine is to be asked for.
    pub fn requested(self) -> bool {
        self.requested
    }

    /// Flips the request and returns it. Nothing is confirmed yet, and
    /// nothing is sent: the description that carries it is counted by
    /// [`CameraState::sent`].
    pub fn toggle(&mut self) -> bool {
        self.requested = !self.requested;
        self.requested
    }

    /// A description carrying [`CameraState::requested`] was handed to the
    /// engine; its answer is [`CameraState::applied`].
    pub fn sent(&mut self) {
        self.pending = self.pending.saturating_add(1);
    }

    /// Takes the request as the state. Only for a call with no engine yet:
    /// nothing is transmitting, so there is nothing to wait for.
    pub fn settle(&mut self) {
        self.confirmed = self.requested;
        self.pending = 0;
    }

    /// The engine's answer to one description, in the order they were sent,
    /// with the camera it read back — `None` when nothing could establish
    /// it. Returns whether what the user was last told is no longer true; an
    /// answer that only repeats it (every device push carries the camera)
    /// stays quiet.
    ///
    /// Once nothing else is outstanding the request follows the engine, so
    /// the next toggle starts from what is really happening. Before that the
    /// answer is to something sent before the latest description and leaves
    /// the request alone: otherwise the next push would quietly undo what
    /// the user asked for.
    pub fn applied(&mut self, enabled: Option<bool>) -> bool {
        self.pending = self.pending.saturating_sub(1);
        let Some(enabled) = enabled else {
            return false;
        };
        let changed = self.confirmed != enabled;
        self.confirmed = enabled;
        if self.pending == 0 {
            self.requested = enabled;
        }
        changed
    }

    /// The engine refused a description; its [`CameraState::applied`]
    /// answer still follows. When it was the last outstanding, the next
    /// description goes back to the last confirmed state rather than
    /// repeating the refused one. A newer description outstanding carries a
    /// later choice of the user's, which a refused older one must not undo.
    pub fn refused(&mut self) {
        if self.pending <= 1 {
            self.requested = self.confirmed;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::SecretChatId;

    /// One control is reason enough to show the call controls at all.
    #[test]
    fn any_single_call_control_counts() {
        assert!(!CallControls::default().any());
        assert!(CallControls {
            voice: true,
            video: false
        }
        .any());
        assert!(CallControls {
            voice: false,
            video: true
        }
        .any());
        assert!(!CallChoices::default().any());
        for choices in [
            CallChoices {
                voice: true,
                ..CallChoices::default()
            },
            CallChoices {
                video: true,
                ..CallChoices::default()
            },
            CallChoices {
                video_chat: true,
                ..CallChoices::default()
            },
        ] {
            assert!(choices.any(), "{choices:?}");
        }
    }

    const ME: UserId = 7;
    const THEM: UserId = 11;

    fn private() -> ChatKind {
        ChatKind::Private { user_id: THEM }
    }

    #[test]
    fn a_regular_person_can_be_called_both_ways() {
        assert_eq!(
            call_controls(&private(), ME, Some(UserKind::Regular), false),
            CallControls {
                voice: true,
                video: true
            }
        );
    }

    /// The reported requirement: while a call is running, no other call may be
    /// started, so the header offers neither control — in this conversation or
    /// any other the user browses to during the call.
    #[test]
    fn a_call_in_progress_removes_both_controls() {
        let controls = call_controls(&private(), ME, Some(UserKind::Regular), true);
        assert_eq!(controls, CallControls::default());
        assert!(!controls.any());
    }

    #[test]
    fn saved_messages_offers_no_call() {
        let me = ChatKind::Private { user_id: ME };
        assert!(!call_controls(&me, ME, Some(UserKind::Regular), false).any());
    }

    #[test]
    fn bots_and_deleted_accounts_cannot_be_called() {
        for kind in [UserKind::Bot, UserKind::Deleted] {
            assert!(!call_controls(&private(), ME, Some(kind), false).any());
        }
    }

    /// The user has not reached the store yet. Offering a call that TDLib
    /// would refuse is worse than a control that appears a moment later.
    #[test]
    fn an_unknown_user_gets_no_controls() {
        assert!(!call_controls(&private(), ME, None, false).any());
    }

    fn ringing() -> CallState {
        CallState::Pending {
            is_created: true,
            is_received: true,
        }
    }

    #[test]
    fn a_ringing_incoming_call_awaits_an_answer() {
        assert!(awaits_answer(false, false, &ringing()));
    }

    /// Ctrl+Shift+A is Attach whenever it is not answering. An outgoing call
    /// ringing on the other end must leave it alone.
    #[test]
    fn an_outgoing_call_is_not_ours_to_answer() {
        assert!(!awaits_answer(true, false, &ringing()));
    }

    /// Between the key and TDLib's update the call still reads as pending;
    /// a second press must not accept it again, or accept a declined call.
    #[test]
    fn a_call_answered_here_takes_no_second_answer() {
        assert!(!awaits_answer(false, true, &ringing()));
    }

    #[test]
    fn a_settled_call_takes_no_answer() {
        let settled = [
            CallState::ExchangingKeys,
            CallState::HangingUp,
            CallState::Discarded {
                reason: crate::types::CallDiscardReason::Declined,
            },
            CallState::Error {
                code: 400,
                message: String::new(),
            },
        ];
        for state in settled {
            assert!(!awaits_answer(false, false, &state), "{state:?}");
        }
    }

    #[test]
    fn only_one_to_one_chats_carry_call_controls() {
        let group_kinds = [
            ChatKind::BasicGroup,
            ChatKind::Supergroup { is_channel: false },
            ChatKind::Supergroup { is_channel: true },
            ChatKind::Secret {
                user_id: THEM,
                secret_chat_id: 3 as SecretChatId,
            },
        ];
        for kind in group_kinds {
            assert!(!call_controls(&kind, ME, Some(UserKind::Regular), false).any());
        }
    }

    fn join() -> VideoChatEntry {
        VideoChatEntry::Join {
            group_call_id: 5,
            participant_count: 3,
        }
    }

    #[test]
    fn a_person_is_offered_both_calls_unless_a_call_is_running() {
        let offer = call_offer(
            &private(),
            ME,
            Some(UserKind::Regular),
            VideoChatEntry::None,
        );
        assert_eq!(offer, CallOffer::Person { user_id: THEM });
        assert_eq!(
            call_choices(&offer, None),
            CallChoices {
                voice: true,
                video: true,
                video_chat: false
            }
        );
        // The header's rule: no second call is offered during one.
        assert!(!call_choices(&offer, Some(RunningCall::Private)).any());
        assert!(!call_choices(&offer, Some(RunningCall::VideoChat { group_call_id: 5 })).any());
    }

    /// The menu and the keys offer a person exactly when the header does.
    #[test]
    fn a_person_is_offered_wherever_the_header_offers_a_call() {
        let me = ChatKind::Private { user_id: ME };
        for kind in [private(), me] {
            for other in [
                Some(UserKind::Regular),
                Some(UserKind::Bot),
                Some(UserKind::Deleted),
                None,
            ] {
                let offered = matches!(
                    call_offer(&kind, ME, other, VideoChatEntry::None),
                    CallOffer::Person { .. }
                );
                assert_eq!(
                    offered,
                    call_controls(&kind, ME, other, false).any(),
                    "{kind:?} {other:?}"
                );
            }
        }
    }

    #[test]
    fn a_chat_that_cannot_be_called_says_why() {
        let me = ChatKind::Private { user_id: ME };
        let cases = [
            (me, Some(UserKind::Regular), CallRefusal::SavedMessages),
            (private(), Some(UserKind::Bot), CallRefusal::Bot),
            (
                private(),
                Some(UserKind::Deleted),
                CallRefusal::DeletedAccount,
            ),
            (private(), None, CallRefusal::PersonNotLoaded),
            (
                ChatKind::Secret {
                    user_id: THEM,
                    secret_chat_id: 3 as SecretChatId,
                },
                Some(UserKind::Regular),
                CallRefusal::SecretChat,
            ),
            (ChatKind::BasicGroup, None, CallRefusal::NoVideoChat),
        ];
        for (kind, other, refusal) in cases {
            let offer = call_offer(&kind, ME, other, VideoChatEntry::None);
            assert_eq!(offer, CallOffer::Unavailable(refusal), "{kind:?}");
            assert!(!call_choices(&offer, None).any());
            for media in [CallMedia::Voice, CallMedia::Video] {
                assert_eq!(
                    call_shortcut(media, Some(&offer), None),
                    CallShortcut::Refuse(refusal)
                );
            }
        }
    }

    /// A video chat's entry is also the way back into it, so it stays while
    /// that call is running; an entry the keys would refuse as busy does not.
    #[test]
    fn a_group_offers_its_video_chat_entry_only_where_it_would_act() {
        let groups = [
            ChatKind::BasicGroup,
            ChatKind::Supergroup { is_channel: false },
            ChatKind::Supergroup { is_channel: true },
        ];
        let entry_only = CallChoices {
            voice: false,
            video: false,
            video_chat: true,
        };
        let this_call = RunningCall::VideoChat { group_call_id: 5 };
        let other_call = RunningCall::VideoChat { group_call_id: 6 };
        for kind in groups {
            let offer = call_offer(&kind, ME, None, join());
            assert_eq!(offer, CallOffer::VideoChat(join()));
            assert_eq!(call_choices(&offer, None), entry_only);
            // Joining the video chat already running is going back into it.
            assert_eq!(call_choices(&offer, Some(this_call)), entry_only);
            // Joining another one is a second call, which is refused.
            for running in [RunningCall::Private, other_call] {
                assert!(!call_choices(&offer, Some(running)).any(), "{running:?}");
            }
            // Return and a scheduled chat's entry never start a second call.
            for entry in [
                VideoChatEntry::Return { group_call_id: 5 },
                VideoChatEntry::Scheduled {
                    group_call_id: 5,
                    start_date: 1,
                    can_start: false,
                    notification_enabled: false,
                },
            ] {
                let offer = CallOffer::VideoChat(entry);
                for running in [None, Some(RunningCall::Private), Some(other_call)] {
                    assert_eq!(call_choices(&offer, running), entry_only);
                }
            }
        }
    }

    /// The menu offers a group's entry exactly when the keys act on it.
    #[test]
    fn the_menu_and_the_keys_agree_on_a_video_chat_during_a_call() {
        let offer = CallOffer::VideoChat(join());
        for running in [
            None,
            Some(RunningCall::Private),
            Some(RunningCall::VideoChat { group_call_id: 5 }),
            Some(RunningCall::VideoChat { group_call_id: 6 }),
        ] {
            let acts = !matches!(
                call_shortcut(CallMedia::Voice, Some(&offer), running),
                CallShortcut::Busy(_)
            );
            assert_eq!(call_choices(&offer, running).video_chat, acts);
        }
    }

    /// An entry meaning "no control at all" was forwarded to the coordinator
    /// as a video chat to act on, and the menu listed it.
    #[test]
    fn an_offer_of_no_video_chat_is_refused_and_not_listed() {
        let nothing = CallOffer::VideoChat(VideoChatEntry::None);
        for running in [None, Some(RunningCall::Private)] {
            for media in [CallMedia::Voice, CallMedia::Video] {
                assert_eq!(
                    call_shortcut(media, Some(&nothing), running),
                    CallShortcut::Refuse(CallRefusal::NoVideoChat)
                );
            }
            assert!(!call_choices(&nothing, running).any());
        }
    }

    #[test]
    fn the_keys_start_what_the_menu_offers() {
        let person = CallOffer::Person { user_id: THEM };
        assert_eq!(
            call_shortcut(CallMedia::Voice, Some(&person), None),
            CallShortcut::Person {
                user_id: THEM,
                video: false
            }
        );
        assert_eq!(
            call_shortcut(CallMedia::Video, Some(&person), None),
            CallShortcut::Person {
                user_id: THEM,
                video: true
            }
        );
        let group = CallOffer::VideoChat(join());
        assert_eq!(
            call_shortcut(CallMedia::Voice, Some(&group), None),
            CallShortcut::VideoChat(join())
        );
        // No camera goes into a video chat, so Video call does not pretend.
        assert_eq!(
            call_shortcut(CallMedia::Video, Some(&group), None),
            CallShortcut::Refuse(CallRefusal::VideoChatHasNoCamera)
        );
        assert_eq!(
            call_shortcut(CallMedia::Voice, None, None),
            CallShortcut::Refuse(CallRefusal::NoChat)
        );
    }

    /// One call at a time, of either kind: a person's call during a video
    /// chat is refused like one during another private call, and so is a
    /// video chat started or joined during either.
    #[test]
    fn a_second_call_brings_up_the_running_one() {
        let person = CallOffer::Person { user_id: THEM };
        let in_group = RunningCall::VideoChat { group_call_id: 5 };
        for running in [RunningCall::Private, in_group] {
            for media in [CallMedia::Voice, CallMedia::Video] {
                assert_eq!(
                    call_shortcut(media, Some(&person), Some(running)),
                    CallShortcut::Busy(running)
                );
            }
            let start = CallOffer::VideoChat(VideoChatEntry::Start { is_channel: false });
            assert_eq!(
                call_shortcut(CallMedia::Voice, Some(&start), Some(running)),
                CallShortcut::Busy(running)
            );
        }
        let other_group = CallOffer::VideoChat(VideoChatEntry::Join {
            group_call_id: 9,
            participant_count: 2,
        });
        assert_eq!(
            call_shortcut(CallMedia::Voice, Some(&other_group), Some(in_group)),
            CallShortcut::Busy(in_group)
        );
        assert_eq!(
            call_shortcut(
                CallMedia::Voice,
                Some(&CallOffer::VideoChat(join())),
                Some(RunningCall::Private)
            ),
            CallShortcut::Busy(RunningCall::Private)
        );
    }

    /// Going back into the call already joined is not a second call, nor is
    /// a scheduled video chat's start or reminder.
    #[test]
    fn the_running_call_and_a_scheduled_one_stay_reachable() {
        let in_group = RunningCall::VideoChat { group_call_id: 5 };
        let back = VideoChatEntry::Return { group_call_id: 5 };
        assert_eq!(
            call_shortcut(
                CallMedia::Voice,
                Some(&CallOffer::VideoChat(back.clone())),
                Some(in_group)
            ),
            CallShortcut::VideoChat(back)
        );
        // Joined elsewhere, rejoining here: the same call, so not refused.
        assert_eq!(
            call_shortcut(
                CallMedia::Voice,
                Some(&CallOffer::VideoChat(join())),
                Some(in_group)
            ),
            CallShortcut::VideoChat(join())
        );
        let scheduled = VideoChatEntry::Scheduled {
            group_call_id: 9,
            start_date: 100,
            can_start: true,
            notification_enabled: false,
        };
        assert_eq!(
            call_shortcut(
                CallMedia::Voice,
                Some(&CallOffer::VideoChat(scheduled.clone())),
                Some(RunningCall::Private)
            ),
            CallShortcut::VideoChat(scheduled)
        );
        // A refusal is still its own cause, call or no call.
        assert_eq!(
            call_shortcut(
                CallMedia::Voice,
                Some(&CallOffer::Unavailable(CallRefusal::Bot)),
                Some(RunningCall::Private)
            ),
            CallShortcut::Refuse(CallRefusal::Bot)
        );
    }

    /// The bug this type exists for: the request moved before the engine
    /// answered, so an answer compared with the request was never a change and
    /// "Camera on" was never said.
    #[test]
    fn a_confirmed_camera_toggle_is_a_change_even_though_the_request_moved_first() {
        let mut camera = CameraState::new(false);
        assert!(camera.toggle());
        camera.sent();
        assert!(camera.requested());
        assert!(camera.applied(Some(true)));
    }

    #[test]
    fn an_answer_that_repeats_the_confirmed_state_stays_quiet() {
        // A device push on hotplug carries the camera too.
        let mut camera = CameraState::new(true);
        camera.sent();
        assert!(!camera.applied(Some(true)));
    }

    #[test]
    fn an_engine_that_kept_the_camera_off_puts_the_request_back() {
        // The engine reports a description it did not apply as
        // `ControlFailed` before its read-back.
        let mut camera = CameraState::new(false);
        camera.toggle();
        camera.sent();
        camera.refused();
        assert!(!camera.applied(Some(false)));
        assert!(!camera.requested());
        // The next toggle asks to turn it on again, not off.
        assert!(camera.toggle());
    }

    #[test]
    fn a_refusal_with_nothing_read_back_still_puts_the_request_back() {
        let mut camera = CameraState::new(false);
        camera.toggle();
        camera.sent();
        camera.refused();
        assert!(!camera.applied(None));
        assert!(!camera.requested());
    }

    #[test]
    fn a_device_push_answered_during_a_toggle_does_not_cancel_it() {
        let mut camera = CameraState::new(false);
        // A hotplug push sent before the toggle, with the camera it carried:
        // still off.
        camera.sent();
        assert!(camera.toggle());
        camera.sent();
        assert!(!camera.applied(Some(false)));
        // The next description still asks for the camera.
        assert!(camera.requested());
        // The toggle's own answer is the change the user is told about.
        assert!(camera.applied(Some(true)));
        assert!(camera.requested());
    }

    /// On, then off again, before the engine answered either: the request
    /// and the confirmed state agree again, so the first answer ("on") was
    /// taken for a device push and moved the request to on — and the next
    /// hotplug description turned the camera back on.
    #[test]
    fn a_second_toggle_before_the_first_answer_is_not_undone_by_it() {
        let mut camera = CameraState::new(false);
        assert!(camera.toggle());
        camera.sent();
        assert!(!camera.toggle());
        camera.sent();
        // The first toggle's answer is a real change, and is said…
        assert!(camera.applied(Some(true)));
        // …but the user's latest choice is still what the engine is asked.
        assert!(!camera.requested());
        assert!(camera.applied(Some(false)));
        assert!(!camera.requested());
    }

    /// Two hotplug pushes outstanding, then the camera turned off: counting
    /// toggles alone let the first push's answer use the toggle's count up,
    /// and the second ("still on") moved the request back on — so the next
    /// push turned the camera on again.
    #[test]
    fn answers_to_pushes_sent_before_a_toggle_do_not_undo_it() {
        let mut camera = CameraState::new(true);
        camera.sent();
        camera.sent();
        assert!(!camera.toggle());
        camera.sent();
        assert!(!camera.applied(Some(true)));
        assert!(!camera.requested());
        assert!(!camera.applied(Some(true)));
        assert!(!camera.requested());
        assert!(camera.applied(Some(false)));
        assert!(!camera.requested());
    }

    /// A push sent before the toggle failed: what the user chose since is
    /// still on its way, and the refusal must not put the old state back.
    #[test]
    fn a_refused_older_description_does_not_undo_a_newer_choice() {
        let mut camera = CameraState::new(true);
        camera.sent();
        assert!(!camera.toggle());
        camera.sent();
        camera.refused();
        assert!(!camera.requested());
        assert!(!camera.applied(Some(true)));
        assert!(!camera.requested());
        assert!(camera.applied(Some(false)));
        assert!(!camera.requested());
    }

    #[test]
    fn with_nothing_in_flight_the_request_follows_the_engine() {
        let mut camera = CameraState::new(true);
        // The camera went away on its own, read back by a hotplug push.
        camera.sent();
        assert!(camera.applied(Some(false)));
        assert!(!camera.requested());
        assert!(camera.toggle());
    }

    #[test]
    fn a_refused_request_is_not_repeated_by_the_next_description() {
        let mut camera = CameraState::new(true);
        camera.toggle();
        camera.sent();
        camera.refused();
        assert!(camera.requested());
    }

    #[test]
    fn without_an_engine_the_request_is_the_state() {
        let mut camera = CameraState::new(true);
        camera.toggle();
        camera.settle();
        camera.sent();
        assert!(!camera.applied(Some(false)));
    }
}
