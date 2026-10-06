//! What the conversation header's private-call controls offer.
//!
//! The rule itself is Unigram's (`UserDetailsPage`: a call button exists for a
//! regular user who is not yourself), with one addition this client needs:
//! **a call in progress removes the controls entirely**.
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

use crate::types::{CallState, ChatKind, UserId, UserKind};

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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CameraState {
    requested: bool,
    confirmed: bool,
}

impl CameraState {
    pub fn new(enabled: bool) -> Self {
        Self {
            requested: enabled,
            confirmed: enabled,
        }
    }

    /// What the engine is to be asked for.
    pub fn requested(self) -> bool {
        self.requested
    }

    /// Flips the request and returns it. Nothing is confirmed yet.
    pub fn toggle(&mut self) -> bool {
        self.requested = !self.requested;
        self.requested
    }

    /// Takes the request as the state. Only for a call with no engine yet:
    /// nothing is transmitting, so there is nothing to wait for.
    pub fn settle(&mut self) {
        self.confirmed = self.requested;
    }

    /// The engine's answer. Returns whether what the user was last told is
    /// no longer true — an answer that only repeats it (every device push
    /// carries the camera) stays quiet.
    pub fn applied(&mut self, enabled: bool) -> bool {
        let changed = self.confirmed != enabled;
        self.confirmed = enabled;
        self.requested = enabled;
        changed
    }

    /// A request the engine refused. The next description goes back to the
    /// last confirmed state rather than repeating the refused one, and the
    /// next toggle starts from what is really happening.
    pub fn refused(&mut self) {
        self.requested = self.confirmed;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::SecretChatId;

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

    /// The bug this type exists for: the request moved before the engine
    /// answered, so an answer compared with the request was never a change and
    /// "Camera on" was never said.
    #[test]
    fn a_confirmed_camera_toggle_is_a_change_even_though_the_request_moved_first() {
        let mut camera = CameraState::new(false);
        assert!(camera.toggle());
        assert!(camera.requested());
        assert!(camera.applied(true));
    }

    #[test]
    fn an_answer_that_repeats_the_confirmed_state_stays_quiet() {
        // A device push on hotplug carries the camera too.
        let mut camera = CameraState::new(true);
        assert!(!camera.applied(true));
    }

    #[test]
    fn an_engine_that_kept_the_camera_off_puts_the_request_back() {
        let mut camera = CameraState::new(false);
        camera.toggle();
        assert!(!camera.applied(false));
        assert!(!camera.requested());
        // The next toggle asks to turn it on again, not off.
        assert!(camera.toggle());
    }

    #[test]
    fn a_refused_request_is_not_repeated_by_the_next_description() {
        let mut camera = CameraState::new(true);
        camera.toggle();
        camera.refused();
        assert!(camera.requested());
    }

    #[test]
    fn without_an_engine_the_request_is_the_state() {
        let mut camera = CameraState::new(true);
        camera.toggle();
        camera.settle();
        assert!(!camera.applied(false));
    }
}
