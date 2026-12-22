//! Group calls (Telegram "video chats"), as decisions rather than widgets.
//!
//! A video chat is a call *bound to a chat*: TDLib keeps it in
//! `chat.video_chat`, and everything about it — who is in it, who may manage
//! it, whether this user is muted — arrives as `groupCall` and
//! `groupCallParticipant` objects. Nothing here talks to TDLib or to GTK; it
//! answers the questions the surface would otherwise answer inline, so they
//! can be tested:
//!
//! - what a chat's video-chat entry point should offer ([`entry`]),
//! - what pressing the mute button means right now ([`self_mute_state`]),
//! - which participant actions are real ([`participant_actions`]),
//! - the order the participant list is read in ([`sort_participants`]).

use crate::types::{
    ChatAdministratorRights, ChatKind, ChatMemberStatus, GroupCall, GroupCallParticipant,
    MessageSender,
};

/// What the chat's video-chat entry point offers, given who this user is and
/// what TDLib says is running.
///
/// A control that would be refused is not offered at all: a screen-reader user
/// cannot see a button grey out, so an unreachable action is only a wasted tab
/// stop and a misleading promise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VideoChatEntry {
    /// No call and no right to start one — no control at all.
    None,
    /// No call is running and this user may create one.
    Start { is_channel: bool },
    /// A call is running and this user is not in it.
    Join {
        group_call_id: crate::types::GroupCallId,
        participant_count: i64,
    },
    /// A call is scheduled. `can_start` is the administrator's "start now";
    /// otherwise the entry toggles the start notification.
    Scheduled {
        group_call_id: crate::types::GroupCallId,
        start_date: i64,
        can_start: bool,
        notification_enabled: bool,
    },
    /// This user is already in the call; the entry returns to its window.
    Return {
        group_call_id: crate::types::GroupCallId,
    },
}

/// Whether this user may create or manage a chat's video chat.
///
/// TDLib's own rule for `createVideoChat`: basic groups, supergroups and
/// channels only, and the `can_manage_video_chats` administrator right. A
/// creator always has it.
pub fn can_manage_video_chats(kind: &ChatKind, status: Option<ChatMemberStatus>) -> bool {
    match kind {
        ChatKind::Private { .. } | ChatKind::Secret { .. } => false,
        ChatKind::BasicGroup | ChatKind::Supergroup { .. } => matches!(
            status,
            Some(ChatMemberStatus::Creator { .. })
                | Some(ChatMemberStatus::Administrator {
                    rights: ChatAdministratorRights {
                        can_manage_video_chats: true,
                        ..
                    },
                    ..
                })
        ),
    }
}

/// What the chat's video-chat control offers.
///
/// `call` is the store's copy of the call `chat.video_chat` names, which may
/// legitimately be missing until `getGroupCall` answers — an unfetched call is
/// still a joinable one, so it is reported as [`VideoChatEntry::Join`] rather
/// than hidden. Its count is then `0`, which
/// `tg_summary::video_chat_entry_label` renders with no count at all ("Join
/// video chat"), never as "0 participants".
pub fn entry(
    kind: &ChatKind,
    status: Option<ChatMemberStatus>,
    video_chat: Option<crate::types::VideoChat>,
    call: Option<&GroupCall>,
) -> VideoChatEntry {
    let is_channel = kind.is_channel();
    let manage = can_manage_video_chats(kind, status);

    let Some(video_chat) = video_chat else {
        return if manage {
            VideoChatEntry::Start { is_channel }
        } else {
            VideoChatEntry::None
        };
    };
    let group_call_id = video_chat.group_call_id;

    let Some(call) = call else {
        return VideoChatEntry::Join {
            group_call_id,
            participant_count: 0,
        };
    };

    // A call TDLib has ended is the same as no call: the slot stays filled.
    if !call.is_active && !call.is_scheduled() {
        return if manage {
            VideoChatEntry::Start { is_channel }
        } else {
            VideoChatEntry::None
        };
    }
    if call.is_scheduled() {
        return VideoChatEntry::Scheduled {
            group_call_id,
            start_date: call.scheduled_start_date,
            // The call's own flag, not the chat right: `startScheduledVideoChat`
            // is refused unless `can_be_managed` is set
            // (`GroupCallManager::start_scheduled_group_call`).
            can_start: call.can_be_managed,
            notification_enabled: call.enabled_start_notification,
        };
    }
    // `need_rejoin` means TDLib no longer holds the join: the user is out of
    // the call whatever `is_joined` still says, so the entry must offer to go
    // back in rather than to re-open a window over a dead connection.
    if call.is_joined && !call.need_rejoin {
        return VideoChatEntry::Return { group_call_id };
    }
    VideoChatEntry::Join {
        group_call_id,
        participant_count: call.participant_count,
    }
}

/// What this user's own mute button means right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelfMuteState {
    /// Live: pressing mutes.
    Unmuted,
    /// Muted by choice: pressing unmutes.
    Muted,
    /// Muted by an administrator: pressing raises a hand instead, because
    /// TDLib would refuse an unmute
    /// (`is_muted_for_all_users && !can_unmute_self`).
    MutedByAdmin { hand_raised: bool },
}

/// Resolves the mute button from the current user's participant record.
///
/// `me` is the record TDLib marks `is_current_user`, as
/// `Store::group_call_self` finds it. Any other record is deliberately not
/// read for the administrator's mute — someone else being silenced says
/// nothing about this button — so a caller that matched the record some
/// other way would get [`SelfMuteState::Unmuted`]/[`SelfMuteState::Muted`]
/// from `local_muted` alone. Resolve it through that flag, which is also what
/// [`must_force_mute`] and the engine go by.
///
/// `local_muted` is the engine's own microphone state, which leads while
/// TDLib has not yet echoed a change back; the participant record is
/// authoritative only about whether unmuting is *allowed*.
pub fn self_mute_state(me: Option<&GroupCallParticipant>, local_muted: bool) -> SelfMuteState {
    match me {
        Some(participant) if must_force_mute(participant) => SelfMuteState::MutedByAdmin {
            hand_raised: participant.is_hand_raised,
        },
        _ if local_muted => SelfMuteState::Muted,
        _ => SelfMuteState::Unmuted,
    }
}

/// Whether the engine's microphone must be forced shut.
///
/// An administrator muting someone only changes server state, so a client
/// that does not act on it keeps transmitting after being muted.
pub fn must_force_mute(participant: &GroupCallParticipant) -> bool {
    participant.is_current_user && silenced_by_admin(participant)
}

/// `is_muted_for_all_users && !can_unmute_self`: an administrator's mute
/// this participant cannot lift. The one copy of the condition, so the
/// button, the engine and the menu cannot disagree about it.
fn silenced_by_admin(participant: &GroupCallParticipant) -> bool {
    participant.is_muted_for_all_users && !participant.can_unmute_self
}

/// What the screen-sharing control offers, or that there is none.
///
/// Screen sharing is the one visual affordance this client does implement,
/// because its direction is outward: the user shares their own screen so a
/// sighted person on the other end can see what they cannot describe. Nothing
/// incoming is rendered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScreenShareEntry {
    /// Not offered at all — no tab stop, the same rule every other unavailable
    /// control here follows.
    Unavailable,
    Start,
    Stop,
}

/// Whether this client may share its screen in the call it is in.
///
/// The server has to allow video in this call at all, and an administrator's
/// mute takes it away — the same condition as [`must_force_mute`], because a
/// participant who may not speak may not present either. `sharing` is this
/// client's own state, which the server does not report back for the sharer.
pub fn screen_share_entry(
    call: &GroupCall,
    me: Option<&GroupCallParticipant>,
    connected: bool,
    sharing: bool,
) -> ScreenShareEntry {
    if sharing {
        // Always offer the way out of a share already running, whatever the
        // server has decided since: stopping is how the user closes a window
        // they cannot see.
        return ScreenShareEntry::Stop;
    }
    // The presentation is a second connection *onto* the first, and the engine
    // says so: asking for one before the call's own RTC connection is up is
    // refused with "Presentation connection requires RTC connection". Offering
    // the button earlier would turn that into a failure the user hears.
    if !connected || !call.is_joined || call.need_rejoin || !call.can_enable_video {
        return ScreenShareEntry::Unavailable;
    }
    match me {
        Some(me) if must_force_mute(me) => ScreenShareEntry::Unavailable,
        _ => ScreenShareEntry::Start,
    }
}

/// What the participant list offers on a participant, in menu order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticipantAction {
    /// Mute for everyone. Administrators only, and real: TDLib applies it
    /// server-side.
    MuteForAll,
    /// Allow this participant to unmute themselves again.
    AllowToUnmute,
    /// Take one's own hand down, or an administrator's lowering of someone
    /// else's.
    LowerHand,
    /// Ask to speak while muted by an administrator.
    RaiseHand,
}

/// The real actions for a participant.
///
/// "Mute for me" and per-participant volume are deliberately absent: both are
/// local mixing decisions that the loaded call engine gives no way to apply,
/// so offering them would leave a control that reports a change nothing
/// carries out.
pub fn participant_actions(
    participant: &GroupCallParticipant,
    can_manage: bool,
) -> Vec<ParticipantAction> {
    let mut actions = Vec::new();
    if participant.is_current_user {
        if must_force_mute(participant) {
            actions.push(if participant.is_hand_raised {
                ParticipantAction::LowerHand
            } else {
                ParticipantAction::RaiseHand
            });
        }
        return actions;
    }
    if can_manage {
        if participant.can_be_muted_for_all_users {
            actions.push(ParticipantAction::MuteForAll);
        }
        if participant.can_be_unmuted_for_all_users {
            actions.push(ParticipantAction::AllowToUnmute);
        }
        if participant.is_hand_raised {
            actions.push(ParticipantAction::LowerHand);
        }
    }
    actions
}

/// What the mute shortcut does to the participant under the reading cursor.
///
/// The participant list is the only place a group call names people, so it is
/// also the only place a moderator can act on one; the context menu already
/// carries the full set of actions, and this is the one action that deserves
/// a key of its own — silencing someone is time-critical in a way that
/// lowering a hand is not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MuteShortcut {
    MuteForAll,
    AllowToUnmute,
    /// The cursor is on your own row, so the shortcut means your own
    /// microphone — the same thing the mute button does, which the caller
    /// resolves through [`must_force_mute`] / [`self_mute_state`]: under an
    /// administrator's mute it raises or lowers the hand, as the menu's
    /// `RaiseHand`/`LowerHand` do, because TDLib refuses the unmute.
    ToggleSelf,
    /// Nothing this user may do to this participant.
    Unavailable,
}

/// Ctrl+M on a participant row.
///
/// On anyone else's row it is derived from the same facts as
/// [`participant_actions`], so the shortcut and the menu cannot disagree:
/// whichever of "mute for everyone" and "allow to speak" TDLib says is
/// possible is the one it does, and nothing when the menu offers neither.
///
/// Your own row is the deliberate exception. The shortcut there is always
/// [`MuteShortcut::ToggleSelf`] — the mute button's own action — while the
/// menu lists only the raised hand, and only under an administrator's mute:
/// muting yourself is the button's job, not a menu entry. Do not "align" the
/// two: that would take your own microphone off Ctrl+M on your own row.
pub fn mute_shortcut(participant: &GroupCallParticipant, can_manage: bool) -> MuteShortcut {
    if participant.is_current_user {
        return MuteShortcut::ToggleSelf;
    }
    if !can_manage {
        return MuteShortcut::Unavailable;
    }
    if participant.can_be_muted_for_all_users {
        MuteShortcut::MuteForAll
    } else if participant.can_be_unmuted_for_all_users {
        MuteShortcut::AllowToUnmute
    } else {
        MuteShortcut::Unavailable
    }
}

/// Applies one `updateGroupCallParticipant` to a list, returning the new list.
///
/// TDLib sends whole participants and marks a departure with an empty
/// `order`, so this both inserts and removes. The list is kept sorted, because
/// a screen reader reads it top to bottom and an unsorted insert would move
/// people around under the cursor.
pub fn merge_participant(
    participants: &[GroupCallParticipant],
    incoming: GroupCallParticipant,
) -> Vec<GroupCallParticipant> {
    // Sized up front: a filter's size hint starts at nothing, and a large
    // call's list would otherwise be regrown several times per update.
    let mut next: Vec<GroupCallParticipant> = Vec::with_capacity(participants.len() + 1);
    next.extend(
        participants
            .iter()
            .filter(|existing| existing.participant_id != incoming.participant_id)
            .cloned(),
    );
    if incoming.is_listed() {
        next.push(incoming);
    }
    // The rest is already in order, so this stable sort is one linear pass
    // over that run plus the new entry's place.
    sort_participants(&mut next);
    next
}

/// TDLib's participant order: `order` descending as a string, ties broken by
/// the identifier so the sequence is stable between updates.
///
/// This only orders. It does not apply TDLib's departure rule — an empty
/// `order` means the participant has left — because it cannot remove
/// anything from a slice: a list from anywhere but [`merge_participant`] has
/// to drop the entries that fail [`GroupCallParticipant::is_listed`] first,
/// or someone who left is still read out.
pub fn sort_participants(participants: &mut [GroupCallParticipant]) {
    participants.sort_by(|left, right| {
        right
            .order
            .cmp(&left.order)
            .then_with(|| sender_key(left.participant_id).cmp(&sender_key(right.participant_id)))
    });
}

fn sender_key(sender: MessageSender) -> (u8, i64) {
    match sender {
        MessageSender::User(id) => (0, id),
        MessageSender::Chat(id) => (1, id),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::VideoChat;

    const GROUP: ChatKind = ChatKind::Supergroup { is_channel: false };
    const CHANNEL: ChatKind = ChatKind::Supergroup { is_channel: true };

    fn admin(can_manage_video_chats: bool) -> Option<ChatMemberStatus> {
        Some(ChatMemberStatus::Administrator {
            can_be_edited: true,
            rights: ChatAdministratorRights {
                can_post_messages: true,
                can_manage_video_chats,
                ..ChatAdministratorRights::default()
            },
        })
    }

    fn call(id: crate::types::GroupCallId) -> GroupCall {
        GroupCall {
            id,
            title: String::new(),
            invite_link: String::new(),
            scheduled_start_date: 0,
            enabled_start_notification: false,
            is_active: true,
            is_video_chat: true,
            is_rtmp_stream: false,
            is_joined: false,
            need_rejoin: false,
            can_be_managed: false,
            can_enable_video: true,
            participant_count: 3,
            has_hidden_listeners: false,
            loaded_all_participants: false,
            recent_speakers: Vec::new(),
            mute_new_participants: false,
            can_toggle_mute_new_participants: false,
            duration: 0,
        }
    }

    fn participant(id: i64, order: &str) -> GroupCallParticipant {
        GroupCallParticipant {
            participant_id: MessageSender::User(id),
            audio_source_id: id as i32,
            bio: String::new(),
            is_current_user: false,
            is_speaking: false,
            is_hand_raised: false,
            can_be_muted_for_all_users: true,
            can_be_unmuted_for_all_users: false,
            is_muted_for_all_users: false,
            is_muted_for_current_user: false,
            can_unmute_self: true,
            volume_level: 10_000,
            order: order.to_owned(),
        }
    }

    /// A call this client is joined to and connected on.
    fn joined_call() -> GroupCall {
        GroupCall {
            is_joined: true,
            ..call(7)
        }
    }

    #[test]
    fn screen_sharing_is_offered_once_the_call_is_joined_and_connected() {
        let call = joined_call();
        assert_eq!(
            screen_share_entry(&call, None, true, false),
            ScreenShareEntry::Start
        );
    }

    #[test]
    fn screen_sharing_waits_for_the_rtc_connection() {
        // The engine refuses a presentation before the call's own connection
        // is up ("Presentation connection requires RTC connection"), so the
        // control must not exist yet.
        let call = joined_call();
        assert_eq!(
            screen_share_entry(&call, None, false, false),
            ScreenShareEntry::Unavailable
        );
    }

    #[test]
    fn a_call_that_refuses_video_refuses_a_screen() {
        let call = GroupCall {
            can_enable_video: false,
            ..joined_call()
        };
        assert_eq!(
            screen_share_entry(&call, None, true, false),
            ScreenShareEntry::Unavailable
        );
    }

    #[test]
    fn an_administrators_mute_takes_screen_sharing_away_too() {
        // A participant who may not speak may not present either.
        let mut me = participant(1, "1");
        me.is_current_user = true;
        me.is_muted_for_all_users = true;
        me.can_unmute_self = false;
        assert!(must_force_mute(&me));
        assert_eq!(
            screen_share_entry(&joined_call(), Some(&me), true, false),
            ScreenShareEntry::Unavailable
        );
        // Muted, but free to unmute: still a speaker, so still a presenter.
        me.can_unmute_self = true;
        assert_eq!(
            screen_share_entry(&joined_call(), Some(&me), true, false),
            ScreenShareEntry::Start
        );
    }

    #[test]
    fn a_share_already_running_can_always_be_stopped() {
        // Whatever the server has decided since — a lost join, an
        // administrator's mute — stopping stays reachable, because it is the
        // only way to take back a screen the user cannot see.
        let refusing = GroupCall {
            is_joined: false,
            need_rejoin: true,
            can_enable_video: false,
            ..call(7)
        };
        let mut me = participant(1, "1");
        me.is_current_user = true;
        me.is_muted_for_all_users = true;
        me.can_unmute_self = false;
        assert_eq!(
            screen_share_entry(&refusing, Some(&me), false, true),
            ScreenShareEntry::Stop
        );
    }

    #[test]
    fn a_lost_join_withdraws_screen_sharing() {
        let call = GroupCall {
            need_rejoin: true,
            ..joined_call()
        };
        assert_eq!(
            screen_share_entry(&call, None, true, false),
            ScreenShareEntry::Unavailable
        );
    }

    fn video_chat(group_call_id: crate::types::GroupCallId) -> Option<VideoChat> {
        Some(VideoChat {
            group_call_id,
            has_participants: true,
            default_participant_id: None,
        })
    }

    #[test]
    fn only_an_administrator_with_the_right_may_start_a_video_chat() {
        assert!(can_manage_video_chats(&GROUP, admin(true)));
        assert!(!can_manage_video_chats(&GROUP, admin(false)));
        assert!(can_manage_video_chats(
            &GROUP,
            Some(ChatMemberStatus::OWNER)
        ));
        assert!(!can_manage_video_chats(
            &GROUP,
            Some(ChatMemberStatus::Member)
        ));
        // A one-to-one chat has a private call, never a video chat.
        assert!(!can_manage_video_chats(
            &ChatKind::Private { user_id: 7 },
            Some(ChatMemberStatus::OWNER)
        ));
    }

    #[test]
    fn a_member_of_a_chat_without_a_call_gets_no_control() {
        assert_eq!(
            entry(&GROUP, Some(ChatMemberStatus::Member), None, None),
            VideoChatEntry::None
        );
        assert_eq!(
            entry(&CHANNEL, admin(true), None, None),
            VideoChatEntry::Start { is_channel: true }
        );
    }

    #[test]
    fn an_ended_call_leaves_the_slot_filled_and_must_not_be_offered_as_joinable() {
        let mut ended = call(9);
        ended.is_active = false;
        assert_eq!(
            entry(
                &GROUP,
                Some(ChatMemberStatus::Member),
                video_chat(9),
                Some(&ended)
            ),
            VideoChatEntry::None
        );
        assert_eq!(
            entry(&GROUP, admin(true), video_chat(9), Some(&ended)),
            VideoChatEntry::Start { is_channel: false }
        );
    }

    #[test]
    fn a_call_named_by_the_chat_but_not_yet_fetched_is_still_joinable() {
        assert_eq!(
            entry(&GROUP, Some(ChatMemberStatus::Member), video_chat(9), None),
            VideoChatEntry::Join {
                group_call_id: 9,
                participant_count: 0
            }
        );
    }

    #[test]
    fn needing_to_rejoin_offers_join_rather_than_return() {
        let mut joined = call(9);
        joined.is_joined = true;
        assert_eq!(
            entry(
                &GROUP,
                Some(ChatMemberStatus::Member),
                video_chat(9),
                Some(&joined)
            ),
            VideoChatEntry::Return { group_call_id: 9 }
        );
        joined.need_rejoin = true;
        assert_eq!(
            entry(
                &GROUP,
                Some(ChatMemberStatus::Member),
                video_chat(9),
                Some(&joined)
            ),
            VideoChatEntry::Join {
                group_call_id: 9,
                participant_count: 3
            }
        );
    }

    #[test]
    fn a_scheduled_call_reports_who_may_start_it() {
        let mut scheduled = call(9);
        scheduled.scheduled_start_date = 1_800_000_000;
        scheduled.enabled_start_notification = true;
        assert_eq!(
            entry(
                &GROUP,
                Some(ChatMemberStatus::Member),
                video_chat(9),
                Some(&scheduled)
            ),
            VideoChatEntry::Scheduled {
                group_call_id: 9,
                start_date: 1_800_000_000,
                can_start: false,
                notification_enabled: true,
            }
        );
        scheduled.can_be_managed = true;
        assert!(matches!(
            entry(&GROUP, admin(true), video_chat(9), Some(&scheduled)),
            VideoChatEntry::Scheduled {
                can_start: true,
                ..
            }
        ));
    }

    /// TDLib refuses `startScheduledVideoChat` without the call's own
    /// `can_be_managed`, whatever the chat right says, so "start now" follows
    /// the call and anyone else is offered the start notification.
    #[test]
    fn starting_a_scheduled_call_follows_the_call_not_the_chat_right() {
        let mut scheduled = call(9);
        scheduled.scheduled_start_date = 1_800_000_000;
        scheduled.can_be_managed = false;
        assert!(matches!(
            entry(&GROUP, admin(true), video_chat(9), Some(&scheduled)),
            VideoChatEntry::Scheduled {
                can_start: false,
                ..
            }
        ));
    }

    #[test]
    fn being_muted_by_an_administrator_is_not_the_same_as_being_muted() {
        let mut me = participant(1, "1");
        me.is_current_user = true;
        assert_eq!(self_mute_state(Some(&me), true), SelfMuteState::Muted);
        assert_eq!(self_mute_state(Some(&me), false), SelfMuteState::Unmuted);

        me.is_muted_for_all_users = true;
        me.can_unmute_self = false;
        assert_eq!(
            self_mute_state(Some(&me), false),
            SelfMuteState::MutedByAdmin { hand_raised: false }
        );
        assert!(must_force_mute(&me));

        // Muted for everyone but still allowed to speak is an ordinary mute.
        me.can_unmute_self = true;
        assert_eq!(self_mute_state(Some(&me), true), SelfMuteState::Muted);
        assert!(!must_force_mute(&me));

        // Someone else's administrator mute says nothing about this button.
        let mut other = participant(2, "2");
        other.is_muted_for_all_users = true;
        other.can_unmute_self = false;
        assert_eq!(self_mute_state(Some(&other), false), SelfMuteState::Unmuted);
    }

    #[test]
    fn a_participant_offers_only_actions_the_server_would_accept() {
        let other = participant(2, "5");
        assert_eq!(participant_actions(&other, false), Vec::new());
        assert_eq!(
            participant_actions(&other, true),
            vec![ParticipantAction::MuteForAll]
        );

        let mut muted = participant(2, "5");
        muted.can_be_muted_for_all_users = false;
        muted.can_be_unmuted_for_all_users = true;
        muted.is_hand_raised = true;
        assert_eq!(
            participant_actions(&muted, true),
            vec![
                ParticipantAction::AllowToUnmute,
                ParticipantAction::LowerHand
            ]
        );
    }

    #[test]
    fn only_a_user_an_administrator_silenced_is_offered_a_raised_hand() {
        let mut me = participant(1, "9");
        me.is_current_user = true;
        assert_eq!(participant_actions(&me, false), Vec::new());

        me.is_muted_for_all_users = true;
        me.can_unmute_self = false;
        assert_eq!(
            participant_actions(&me, false),
            vec![ParticipantAction::RaiseHand]
        );
        me.is_hand_raised = true;
        assert_eq!(
            participant_actions(&me, false),
            vec![ParticipantAction::LowerHand]
        );
    }

    #[test]
    fn participants_sort_by_descending_order_and_a_departure_removes_one() {
        let list = vec![participant(1, "5"), participant(2, "9")];
        let merged = merge_participant(&list, participant(3, "7"));
        assert_eq!(
            merged
                .iter()
                .map(|item| item.participant_id)
                .collect::<Vec<_>>(),
            vec![
                MessageSender::User(2),
                MessageSender::User(3),
                MessageSender::User(1)
            ]
        );

        let left = merge_participant(&merged, participant(3, ""));
        assert_eq!(left.len(), 2);
        assert!(left
            .iter()
            .all(|item| item.participant_id != MessageSender::User(3)));

        // Equal orders keep one stable sequence: people before chats, each
        // by identifier, whatever order they arrived in.
        let mut tied = vec![
            participant(9, "5"),
            participant(4, "5"),
            participant(4, "5"),
        ];
        tied[2].participant_id = MessageSender::Chat(-100);
        tied[1].participant_id = MessageSender::Chat(-200);
        tied.push(participant(2, "5"));
        sort_participants(&mut tied);
        assert_eq!(
            tied.iter()
                .map(|item| item.participant_id)
                .collect::<Vec<_>>(),
            [
                MessageSender::User(2),
                MessageSender::User(9),
                MessageSender::Chat(-200),
                MessageSender::Chat(-100),
            ]
        );
    }

    /// On someone else's row the shortcut and the menu are derived from the
    /// same TDLib facts, so one can never offer what the other refuses; on
    /// your own row the shortcut is your microphone.
    #[test]
    fn the_mute_shortcut_never_offers_what_the_menu_would_not() {
        let mut participant = participant(1, "1");
        participant.can_be_muted_for_all_users = true;
        assert_eq!(mute_shortcut(&participant, true), MuteShortcut::MuteForAll);
        assert!(participant_actions(&participant, true).contains(&ParticipantAction::MuteForAll));
        assert_eq!(
            mute_shortcut(&participant, false),
            MuteShortcut::Unavailable
        );

        participant.can_be_muted_for_all_users = false;
        participant.can_be_unmuted_for_all_users = true;
        assert_eq!(
            mute_shortcut(&participant, true),
            MuteShortcut::AllowToUnmute
        );

        participant.can_be_unmuted_for_all_users = false;
        assert_eq!(mute_shortcut(&participant, true), MuteShortcut::Unavailable);

        participant.is_current_user = true;
        assert_eq!(mute_shortcut(&participant, true), MuteShortcut::ToggleSelf);
    }
}
