//! Who may write in a chat.
//!
//! A read-only channel must not present a message box at all: an edit field
//! that silently refuses everything typed into it is worse than no field,
//! and a screen-reader user has no visual cue that it is inert. What stands
//! in its place is a read-only field whose text is the reason.
//!
//! The rule: the chat-wide permissions apply to ordinary members, an
//! administrator of a *broadcast channel* needs the explicit post right, and
//! anyone who has left or been banned may not write at all. Private chats
//! have no member status, so they fall back to the chat permissions.

use crate::types::{ChatKind, ChatMemberStatus, ChatPermissions};

/// Why the message box is missing, in the caller's terms. The user-facing
/// sentence lives in `tg-summary`, so the spoken and visible wordings cannot
/// drift apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendRestriction {
    /// A broadcast channel the user does not administer.
    ChannelReadOnly,
    /// A group whose permissions switch off sending for members.
    GroupMuted,
    /// This user in particular was restricted.
    Restricted,
    /// Left or banned: not a participant any more.
    NotMember,
    /// A secret chat whose key exchange has not finished. Nothing can be sent
    /// until the other device comes online and accepts.
    SecretChatPending,
    /// A secret chat that was cancelled by either side.
    SecretChatClosed,
    /// A closed forum topic, which takes messages only from whoever opened
    /// it and from those who manage topics (`forumTopicInfo.is_closed`).
    TopicClosed,
    /// This peer is on the main block list. Telegram lets a blocked
    /// conversation be reopened at once, so the surface offers the unblock in
    /// place of the message box rather than only explaining itself.
    Blocked { bot: bool },
    /// The other person deleted their account. TDLib still reports the
    /// chat's permissions as all allowed, but has no write access to a
    /// deleted user and refuses every send.
    DeletedAccount,
}

/// What the open chat allows this user to send.
///
/// Its `Default` allows everything — the opposite of [`AttachRights`], whose
/// default allows nothing. It is the state of a view with no chat in it yet,
/// never an answer about a chat: a refusal is spelt out, `text: false` with
/// the restriction that explains it, because a defaulted "refusal" would put
/// a message box in front of a send the server refuses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SendRights {
    pub text: bool,
    pub voice: bool,
    /// Set when `text` is false; explains it.
    pub restriction: Option<SendRestriction>,
}

impl Default for SendRights {
    fn default() -> Self {
        SendRights {
            text: true,
            voice: true,
            restriction: None,
        }
    }
}

/// Resolves the send rights for a chat from its permissions and the user's
/// membership — only those.
///
/// `status` is `None` for private and secret chats, and also whenever the
/// group behind a chat has not reached the store yet — an unknown group is
/// treated as an ordinary membership rather than as a refusal, because
/// hiding the composer on missing data would lock the user out of a chat
/// they can write in.
///
/// What is not a permission is the caller's to check first, and this never
/// answers [`SendRestriction::Blocked`], [`SendRestriction::SecretChatPending`],
/// [`SendRestriction::SecretChatClosed`] or [`SendRestriction::TopicClosed`]:
/// a blocked peer, a secret chat that is not `Ready` and a private chat both
/// reach here as `status == None` and so read as writable. Ask
/// `Store::send_rights`, which checks the block list and the secret chat's
/// state before calling this, unless the block and the secret chat are
/// already settled — as they are for a discussion or topic scope inside a
/// group.
pub fn send_rights(
    kind: &ChatKind,
    permissions: ChatPermissions,
    status: Option<ChatMemberStatus>,
) -> SendRights {
    let is_channel = kind.is_channel();
    let status = status.unwrap_or(ChatMemberStatus::Member);

    let (text, voice) = match status {
        ChatMemberStatus::Member => (
            permissions.can_send_basic_messages,
            permissions.can_send_voice_notes,
        ),
        ChatMemberStatus::Administrator { rights, .. } if is_channel => {
            (rights.can_post_messages, rights.can_post_messages)
        }
        // A basic group's creator who left is still reported as its creator,
        // not a member; TDLib refuses them write access to a basic group
        // they left (`have_input_peer_chat`), as it does anyone who left.
        ChatMemberStatus::Creator {
            is_member: false, ..
        } if matches!(kind, ChatKind::BasicGroup) => (false, false),
        ChatMemberStatus::Creator { .. } | ChatMemberStatus::Administrator { .. } => (true, true),
        // Restricted and then gone: not in the chat at all, exactly like
        // `Left` (the discussion exception is `discussion_member_status`'s).
        // The expiry needs no clock here: TDLib re-sends the status when a
        // restriction runs out (`on_channel_unban_timeout`).
        ChatMemberStatus::Restricted {
            is_member: false, ..
        } => (false, false),
        // The member's own permissions; [`attach_rights`] says why they are
        // not intersected with the chat's here.
        ChatMemberStatus::Restricted { permissions, .. } => (
            permissions.can_send_basic_messages,
            permissions.can_send_voice_notes,
        ),
        ChatMemberStatus::Left | ChatMemberStatus::Banned { .. } => (false, false),
    };

    let restriction = if text {
        None
    } else {
        Some(match status {
            ChatMemberStatus::Left
            | ChatMemberStatus::Banned { .. }
            | ChatMemberStatus::Creator {
                is_member: false, ..
            }
            | ChatMemberStatus::Restricted {
                is_member: false, ..
            } => SendRestriction::NotMember,
            _ if is_channel => SendRestriction::ChannelReadOnly,
            ChatMemberStatus::Restricted { .. } => SendRestriction::Restricted,
            _ => SendRestriction::GroupMuted,
        })
    };

    SendRights {
        text,
        // Voice is a subset of writing at all: a chat that refuses text
        // refuses voice notes too, whatever the flag says.
        voice: text && voice,
        restriction,
    }
}

/// The thread-only membership exception: a public discussion group can
/// allow comments without joining it. TDLib signals that with a left member
/// status plus `join_to_send_messages == false`; treating that as an ordinary
/// left chat would hide a composer that the server accepts. Someone
/// restricted there and then gone is the same, still held to their own
/// restriction.
pub fn discussion_member_status(
    status: ChatMemberStatus,
    join_to_send_messages: bool,
) -> ChatMemberStatus {
    if join_to_send_messages {
        return status;
    }
    match status {
        ChatMemberStatus::Left => ChatMemberStatus::Member,
        ChatMemberStatus::Restricted {
            is_member: false,
            restricted_until_date,
            permissions,
        } => ChatMemberStatus::Restricted {
            is_member: true,
            restricted_until_date,
            permissions,
        },
        other => other,
    }
}

/// Not in the chat: left it, or restricted and then left.
fn is_outside(status: ChatMemberStatus) -> bool {
    matches!(
        status,
        ChatMemberStatus::Left
            | ChatMemberStatus::Restricted {
                is_member: false,
                ..
            }
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscussionJoin {
    Join,
    Request,
}

/// The thread action shown in place of the composer when this discussion
/// requires membership before posting.
pub fn discussion_join(
    status: ChatMemberStatus,
    join_to_send_messages: bool,
    join_by_request: bool,
) -> Option<DiscussionJoin> {
    (is_outside(status) && join_to_send_messages).then_some(if join_by_request {
        DiscussionJoin::Request
    } else {
        DiscussionJoin::Join
    })
}

/// Whether a channel post's comments are worth opening: they can be written
/// in, or joined and then written in, or at least read. TDLib's
/// `can_get_message_thread` answers none of that — it is also true of a
/// discussion with no comments in a group that lets this user write none,
/// and opening that one shows an empty conversation with nothing to do in it.
pub fn discussion_opens(
    rights: SendRights,
    join: Option<DiscussionJoin>,
    has_comments: bool,
) -> bool {
    rights.text || join.is_some() || has_comments
}

/// Whether to speak the reason a chat has no message box.
///
/// Not while the chat is `opening`: the reason stands where the
/// message box would, and is read by whoever goes there to write. Spoken on
/// every entry it only talks over the message being read. In a chat already
/// open, the message box going away — or the reason changing — is something
/// nothing else on screen would tell.
pub fn restriction_is_news(opening: bool, previous: SendRights, now: SendRights) -> bool {
    !opening
        && now.restriction.is_some()
        && (previous.text || previous.restriction != now.restriction)
}

/// What the attach menu may offer in this chat.
///
/// Kept apart from [`SendRights`] because it answers a different question:
/// `SendRights` decides whether the message box exists at all, this decides
/// what goes *into* it. One chat permission gates each entry, and polls are
/// additionally restricted by where a poll is meaningful at all.
///
/// Its `Default` offers nothing, which is a real answer — no Attach button —
/// unlike [`SendRights`], whose default allows everything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AttachRights {
    pub photo: bool,
    pub document: bool,
    pub poll: bool,
    /// A contact card is a basic message (`can_send_basic_messages`), so it
    /// may go wherever text may.
    pub contact: bool,
}

impl AttachRights {
    /// Whether the Attach control should exist. A button whose menu would be
    /// empty is a tab stop that leads nowhere, so it is not shown at all.
    pub fn any(self) -> bool {
        self.photo || self.document || self.poll || self.contact
    }
}

/// The extra facts a *private* chat needs before it may carry a poll.
/// Groups always may; a one-to-one chat only with a bot or with oneself.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PrivatePeer {
    pub is_bot: bool,
    pub is_self: bool,
}

pub fn attach_rights(
    kind: &ChatKind,
    permissions: ChatPermissions,
    status: Option<ChatMemberStatus>,
    peer: PrivatePeer,
) -> AttachRights {
    // Nothing may be attached where nothing may be written: the same rule
    // that makes `voice` a subset of `text` in `send_rights`.
    if !send_rights(kind, permissions, status).text {
        return AttachRights::default();
    }
    let status = status.unwrap_or(ChatMemberStatus::Member);
    let effective = match status {
        // A creator, or an administrator of anything the post right did not
        // already exclude, is not bound by the chat-wide permissions.
        ChatMemberStatus::Creator { .. } | ChatMemberStatus::Administrator { .. } => {
            ChatPermissions::ALL
        }
        // The member's own permissions alone. TDLib's effective rule intersects
        // them with the chat's (`DialogParticipantStatus::apply_restrictions`)
        // — except for a member who boosted the group past its
        // `unrestrict_boost_count`, whom the chat's restrictions do not bind,
        // and this client does not track boosts. Intersecting here would
        // take Photo and File away from such a member, who can send them;
        // what is lost by not intersecting is an entry the server may refuse
        // in a chat whose defaults were narrowed after this member's own
        // restriction was set. `can_change_auto_delete` does intersect: it
        // decides whether a settings control exists, where hiding one the
        // server would refuse is this project's rule.
        ChatMemberStatus::Restricted { permissions, .. } => permissions,
        _ => permissions,
    };
    AttachRights {
        photo: effective.can_send_photos,
        document: effective.can_send_documents,
        poll: effective.can_send_polls && polls_are_meaningful(kind, peer),
        contact: effective.can_send_basic_messages,
    }
}

/// Where a poll can exist at all, independently of permissions. A broadcast
/// channel is excluded because the poll UI is a group affordance, and a
/// subscriber list cannot answer one.
fn polls_are_meaningful(kind: &ChatKind, peer: PrivatePeer) -> bool {
    match kind {
        ChatKind::BasicGroup => true,
        ChatKind::Supergroup { is_channel } => !is_channel,
        ChatKind::Private { .. } => peer.is_bot || peer.is_self,
        ChatKind::Secret { .. } => false,
    }
}

/// Whether deleting this chat can also delete it for the other person, i.e.
/// whether the delete dialog offers the "Also delete for {name}" choice.
///
/// The rule: a real user on the other side, not oneself, the server says
/// `can_be_deleted_for_all_users`, and not a secret chat — a secret chat is
/// deleted through `deleteChat`, which has no revoke flag to offer. Groups and
/// channels are excluded because their delete path leaves the chat first;
/// "for everyone" is not what it means there.
pub fn delete_offers_revoke(
    kind: &ChatKind,
    can_be_deleted_for_all_users: bool,
    my_id: crate::types::UserId,
) -> bool {
    let ChatKind::Private { user_id } = kind else {
        return false;
    };
    // 0 is no user at all: what `ChatKind`'s parser reads a chat type with no
    // `user_id` as. There is nobody on the other side to delete it for.
    can_be_deleted_for_all_users && *user_id != 0 && *user_id != my_id
}

/// The facts about a one-to-one chat that decide whether TDLib takes an
/// auto-delete timer there at all; groups and channels ignore them.
/// `Store::one_to_one` reads them for a chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OneToOne {
    /// The account's own Saved Messages.
    pub is_saved_messages: bool,
    /// Telegram's service-notifications chat, whose timer TDLib keeps fixed.
    pub is_service_notifications: bool,
    /// The other person deleted their account: TDLib has no write access to
    /// them.
    pub peer_deleted: bool,
    /// A secret chat that is not `Ready` — still pending, or closed — which
    /// TDLib has no write access to either.
    pub secret_not_ready: bool,
}

/// Whether this chat's auto-delete timer can be changed from here.
///
/// Anyone may set it in a one-to-one chat TDLib can write to that is not
/// their own Saved Messages or the service-notifications chat ([`OneToOne`]),
/// and in a group or channel only someone who may change its info. TDLib
/// would refuse the rest, and a control that is always refused is worse than
/// no control for a user who cannot see it grey out.
///
/// "May change its info" is TDLib's own answer
/// (`set_dialog_message_ttl` asks `can_change_info_and_settings` of the
/// account's effective permissions): in a group the chat-wide
/// `permissions.can_change_info` grants it to ordinary members, and to
/// administrators too; a restricted member holds it only where both their
/// own permissions and the chat's do. A channel's members never do.
/// `status` is `None` while the group is not in the store yet, read as an
/// ordinary membership, as [`send_rights`] reads it.
pub fn can_change_auto_delete(
    kind: &ChatKind,
    permissions: ChatPermissions,
    status: Option<ChatMemberStatus>,
    one_to_one: OneToOne,
) -> bool {
    let in_group = !kind.is_channel();
    match kind {
        ChatKind::Private { .. } | ChatKind::Secret { .. } => {
            !(one_to_one.is_saved_messages
                || one_to_one.is_service_notifications
                || one_to_one.peer_deleted
                || one_to_one.secret_not_ready)
        }
        // Not merely someone with a badge: an administrator without
        // `can_change_info` is refused by the server, and this project's own
        // rule is that a control which is always refused must not exist.
        ChatKind::BasicGroup | ChatKind::Supergroup { .. } => {
            match status.unwrap_or(ChatMemberStatus::Member) {
                // Gone from a basic group, and so without write access to it,
                // as `send_rights` says.
                ChatMemberStatus::Creator {
                    is_member: false, ..
                } if matches!(kind, ChatKind::BasicGroup) => false,
                ChatMemberStatus::Creator { .. } => true,
                ChatMemberStatus::Administrator { rights, .. } => {
                    rights.can_change_info || (in_group && permissions.can_change_info)
                }
                ChatMemberStatus::Member => in_group && permissions.can_change_info,
                ChatMemberStatus::Restricted {
                    is_member: true,
                    permissions: own,
                    ..
                } => in_group && own.can_change_info && permissions.can_change_info,
                ChatMemberStatus::Restricted { .. }
                | ChatMemberStatus::Left
                | ChatMemberStatus::Banned { .. } => false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ChatAdministratorRights;

    const CHANNEL: ChatKind = ChatKind::Supergroup { is_channel: true };
    const GROUP: ChatKind = ChatKind::Supergroup { is_channel: false };

    fn private() -> ChatKind {
        ChatKind::Private { user_id: 7 }
    }

    #[test]
    fn only_a_private_chat_with_another_person_can_be_deleted_for_both() {
        assert!(delete_offers_revoke(&private(), true, 1));
        // The server said no, it is oneself, it is a secret chat, or a group.
        assert!(!delete_offers_revoke(&private(), false, 1));
        assert!(!delete_offers_revoke(&private(), true, 7));
        assert!(!delete_offers_revoke(
            &ChatKind::Secret {
                user_id: 7,
                secret_chat_id: 1
            },
            true,
            1
        ));
        assert!(!delete_offers_revoke(&GROUP, true, 1));
        assert!(!delete_offers_revoke(&ChatKind::BasicGroup, true, 1));
        // A chat whose other side never parsed has nobody to delete it for.
        assert!(!delete_offers_revoke(
            &ChatKind::Private { user_id: 0 },
            true,
            1
        ));
    }

    /// The default is the empty view's, and allows everything; a refusal is
    /// never what a defaulted value means.
    #[test]
    fn the_send_default_allows_and_the_attach_default_offers_nothing() {
        let send = SendRights::default();
        assert!(send.text && send.voice && send.restriction.is_none());
        assert!(!AttachRights::default().any());
    }

    #[test]
    fn auto_delete_is_everyones_in_a_private_chat_and_an_admins_in_a_group() {
        assert!(can_change_auto_delete(
            &private(),
            ChatPermissions::NONE,
            None,
            OneToOne::default()
        ));
        // Saved Messages: there is no one else for a timer to apply to.
        // TDLib refuses the service chat, a deleted account and a secret
        // chat that is not ready as well.
        for refused in [
            OneToOne {
                is_saved_messages: true,
                ..OneToOne::default()
            },
            OneToOne {
                is_service_notifications: true,
                ..OneToOne::default()
            },
            OneToOne {
                peer_deleted: true,
                ..OneToOne::default()
            },
        ] {
            assert!(!can_change_auto_delete(
                &private(),
                ChatPermissions::NONE,
                None,
                refused
            ));
        }
        let secret = ChatKind::Secret {
            user_id: 7,
            secret_chat_id: 1,
        };
        assert!(can_change_auto_delete(
            &secret,
            ChatPermissions::NONE,
            None,
            OneToOne::default()
        ));
        assert!(!can_change_auto_delete(
            &secret,
            ChatPermissions::NONE,
            None,
            OneToOne {
                secret_not_ready: true,
                ..OneToOne::default()
            }
        ));
        // A basic group's creator who left has no write access to it.
        assert!(!can_change_auto_delete(
            &ChatKind::BasicGroup,
            ChatPermissions::ALL,
            Some(ChatMemberStatus::Creator {
                is_anonymous: false,
                is_member: false
            }),
            OneToOne::default()
        ));
        assert!(!can_change_auto_delete(
            &GROUP,
            ChatPermissions::NONE,
            Some(ChatMemberStatus::Member),
            OneToOne::default()
        ));
        assert!(can_change_auto_delete(
            &GROUP,
            ChatPermissions::NONE,
            Some(ChatMemberStatus::OWNER),
            OneToOne::default()
        ));
        // An administrator badge is not the gate; `can_change_info` is. The
        // server refuses the rest, and a control that is always refused is
        // worse than no control for a user who cannot see it grey out.
        assert!(!can_change_auto_delete(
            &CHANNEL,
            ChatPermissions::NONE,
            Some(ChatMemberStatus::administrator(
                ChatAdministratorRights::default()
            )),
            OneToOne::default()
        ));
        assert!(can_change_auto_delete(
            &CHANNEL,
            ChatPermissions::NONE,
            Some(ChatMemberStatus::administrator(ChatAdministratorRights {
                can_change_info: true,
                ..ChatAdministratorRights::default()
            })),
            OneToOne::default()
        ));
        assert!(!can_change_auto_delete(
            &ChatKind::BasicGroup,
            ChatPermissions::NONE,
            None,
            OneToOne::default()
        ));
    }

    /// In a group the chat-wide permission lets ordinary members change the
    /// timer, as TDLib's own check does; never in a channel.
    #[test]
    fn a_group_may_let_every_member_change_the_timer() {
        let mut open = ChatPermissions::NONE;
        open.can_change_info = true;
        assert!(can_change_auto_delete(
            &GROUP,
            open,
            Some(ChatMemberStatus::Member),
            OneToOne::default()
        ));
        assert!(can_change_auto_delete(
            &ChatKind::BasicGroup,
            open,
            None,
            OneToOne::default()
        ));
        assert!(can_change_auto_delete(
            &GROUP,
            open,
            Some(ChatMemberStatus::administrator(
                ChatAdministratorRights::default()
            )),
            OneToOne::default()
        ));
        assert!(!can_change_auto_delete(
            &CHANNEL,
            open,
            Some(ChatMemberStatus::Member),
            OneToOne::default()
        ));
        let restricted = |own: ChatPermissions| ChatMemberStatus::Restricted {
            is_member: true,
            restricted_until_date: 0,
            permissions: own,
        };
        assert!(can_change_auto_delete(
            &GROUP,
            open,
            Some(restricted(open)),
            OneToOne::default()
        ));
        assert!(!can_change_auto_delete(
            &GROUP,
            open,
            Some(restricted(ChatPermissions::NONE)),
            OneToOne::default()
        ));
        assert!(!can_change_auto_delete(
            &GROUP,
            open,
            Some(ChatMemberStatus::Left),
            OneToOne::default()
        ));
    }

    /// TDLib reports a basic group's creator who left as a creator who is
    /// not a member, and refuses every write from them.
    #[test]
    fn a_creator_who_left_a_basic_group_cannot_write_there() {
        let gone = ChatMemberStatus::Creator {
            is_anonymous: false,
            is_member: false,
        };
        let rights = send_rights(&ChatKind::BasicGroup, ChatPermissions::ALL, Some(gone));
        assert!(!rights.text && !rights.voice);
        assert_eq!(rights.restriction, Some(SendRestriction::NotMember));
        assert!(!attach_rights(
            &ChatKind::BasicGroup,
            ChatPermissions::ALL,
            Some(gone),
            PrivatePeer::default()
        )
        .any());
        // A creator who is still there writes as before.
        assert!(
            send_rights(
                &ChatKind::BasicGroup,
                ChatPermissions::NONE,
                Some(ChatMemberStatus::OWNER)
            )
            .text
        );
    }

    /// Only a basic group shuts out a creator who left: TDLib refuses a
    /// basic group to anyone who left it, while a supergroup's creator
    /// keeps writing there and setting its timer.
    #[test]
    fn a_creator_who_left_a_supergroup_still_writes_there() {
        let gone = ChatMemberStatus::Creator {
            is_anonymous: false,
            is_member: false,
        };
        assert!(send_rights(&GROUP, ChatPermissions::NONE, Some(gone)).text);
        let timer = |kind: &ChatKind| {
            can_change_auto_delete(kind, ChatPermissions::ALL, Some(gone), OneToOne::default())
        };
        assert!(timer(&GROUP));
        assert!(!timer(&ChatKind::BasicGroup));
    }

    /// A group's administrator without the right to change its info sets
    /// the timer only where the group lets every member do so.
    #[test]
    fn an_administrator_without_the_info_right_follows_the_group() {
        let admin = Some(ChatMemberStatus::administrator(ChatAdministratorRights {
            can_delete_messages: true,
            ..ChatAdministratorRights::default()
        }));
        let locked = ChatPermissions {
            can_change_info: false,
            ..ChatPermissions::ALL
        };
        assert!(!can_change_auto_delete(
            &GROUP,
            locked,
            admin,
            OneToOne::default()
        ));
        assert!(can_change_auto_delete(
            &GROUP,
            ChatPermissions::ALL,
            admin,
            OneToOne::default()
        ));
        assert!(!can_change_auto_delete(
            &CHANNEL,
            ChatPermissions::ALL,
            admin,
            OneToOne::default()
        ));
    }

    /// The join button replaces the composer only for someone outside a
    /// discussion that asks them to join before writing.
    #[test]
    fn only_an_outsider_asked_to_join_is_offered_the_join() {
        assert_eq!(discussion_join(ChatMemberStatus::Member, true, false), None);
        assert_eq!(discussion_join(ChatMemberStatus::Left, false, false), None);
    }

    #[test]
    fn any_single_attachment_kind_is_reason_enough_for_the_button() {
        assert!(!AttachRights::default().any());
        for rights in [
            AttachRights {
                photo: true,
                ..AttachRights::default()
            },
            AttachRights {
                document: true,
                ..AttachRights::default()
            },
            AttachRights {
                poll: true,
                ..AttachRights::default()
            },
            AttachRights {
                contact: true,
                ..AttachRights::default()
            },
        ] {
            assert!(rights.any(), "{rights:?}");
        }
    }

    /// Opening a chat that cannot be written in says nothing about it: the
    /// field in the message box's place is there to be read. A box that goes
    /// while the chat is open is spoken, because nothing else would tell.
    #[test]
    fn a_restriction_is_spoken_only_when_it_arrives_in_an_open_chat() {
        let refused = |restriction| SendRights {
            text: false,
            voice: false,
            restriction: Some(restriction),
        };
        let writable = SendRights::default();
        let channel = refused(SendRestriction::ChannelReadOnly);
        let muted = refused(SendRestriction::GroupMuted);

        for previous in [writable, channel, muted] {
            for now in [writable, channel, muted] {
                assert!(
                    !restriction_is_news(true, previous, now),
                    "{previous:?} {now:?}"
                );
            }
        }
        assert!(restriction_is_news(false, writable, muted));
        assert!(restriction_is_news(false, channel, muted));
        // Every chat update recomputes the rights; only a change is news.
        assert!(!restriction_is_news(false, muted, muted));
        assert!(!restriction_is_news(false, muted, writable));
    }

    /// Comments that can be neither read nor written are not opened: there
    /// would be nothing in them but the way back out.
    #[test]
    fn comments_open_only_where_there_is_something_to_do_in_them() {
        let writable = SendRights::default();
        let refused = SendRights {
            text: false,
            voice: false,
            restriction: Some(SendRestriction::GroupMuted),
        };
        assert!(!discussion_opens(refused, None, false));
        // Reading is enough, and so is being able to join and then write.
        assert!(discussion_opens(refused, None, true));
        assert!(discussion_opens(refused, Some(DiscussionJoin::Join), false));
        assert!(discussion_opens(
            refused,
            Some(DiscussionJoin::Request),
            false
        ));
        // An empty discussion is where the first comment is written.
        assert!(discussion_opens(writable, None, false));
    }

    /// Restricted and then gone is not a member: no composer, and a
    /// discussion's comment exception treats them as it treats anyone who
    /// left.
    #[test]
    fn a_restricted_non_member_is_outside_the_chat() {
        let gone = ChatMemberStatus::Restricted {
            is_member: false,
            restricted_until_date: 0,
            permissions: ChatPermissions::default(),
        };
        let rights = send_rights(&GROUP, ChatPermissions::default(), Some(gone));
        assert!(!rights.text);
        assert_eq!(rights.restriction, Some(SendRestriction::NotMember));
        assert_eq!(
            discussion_join(gone, true, false),
            Some(DiscussionJoin::Join)
        );
        let commenting = discussion_member_status(gone, false);
        assert!(send_rights(&GROUP, ChatPermissions::default(), Some(commenting)).text);
        assert_eq!(discussion_member_status(gone, true), gone);
    }

    #[test]
    fn private_chats_follow_the_chat_permissions() {
        let rights = send_rights(&private(), ChatPermissions::default(), None);
        assert!(rights.text && rights.voice);
        assert_eq!(rights.restriction, None);
        // A person who takes no voice messages: their privacy setting
        // arrives as the chat's voice-note permission.
        let no_voice = ChatPermissions {
            can_send_voice_notes: false,
            ..ChatPermissions::default()
        };
        let rights = send_rights(&private(), no_voice, None);
        assert!(rights.text);
        assert!(!rights.voice);
    }

    #[test]
    fn a_channel_member_cannot_post() {
        let rights = send_rights(
            &CHANNEL,
            ChatPermissions::NONE,
            Some(ChatMemberStatus::Member),
        );
        assert!(!rights.text);
        assert!(!rights.voice);
        assert_eq!(rights.restriction, Some(SendRestriction::ChannelReadOnly));
    }

    #[test]
    fn linked_discussions_can_send_without_joining_or_offer_the_required_join() {
        assert_eq!(
            discussion_member_status(ChatMemberStatus::Left, false),
            ChatMemberStatus::Member
        );
        assert_eq!(
            discussion_join(ChatMemberStatus::Left, true, false),
            Some(DiscussionJoin::Join)
        );
        assert_eq!(
            discussion_join(ChatMemberStatus::Left, true, true),
            Some(DiscussionJoin::Request)
        );
    }

    /// The case that motivated this: a channel administrator without the post
    /// right is as read-only as any subscriber, even though "administrator"
    /// sounds like it should be enough.
    #[test]
    fn a_channel_administrator_needs_the_post_right() {
        let denied = send_rights(
            &CHANNEL,
            ChatPermissions::NONE,
            Some(ChatMemberStatus::administrator(
                ChatAdministratorRights::default(),
            )),
        );
        assert!(!denied.text);
        assert_eq!(denied.restriction, Some(SendRestriction::ChannelReadOnly));

        let allowed = send_rights(
            &CHANNEL,
            ChatPermissions::NONE,
            Some(ChatMemberStatus::administrator(ChatAdministratorRights {
                can_post_messages: true,
                ..ChatAdministratorRights::default()
            })),
        );
        assert!(allowed.text && allowed.voice);
    }

    /// A creator or administrator attaches in a group whose permissions
    /// take attaching away from members; a member there cannot.
    #[test]
    fn a_group_administrator_attaches_despite_group_permissions() {
        let only_text = ChatPermissions {
            can_send_basic_messages: true,
            ..ChatPermissions::NONE
        };
        for status in [
            ChatMemberStatus::administrator(ChatAdministratorRights::default()),
            ChatMemberStatus::Creator {
                is_anonymous: false,
                is_member: true,
            },
        ] {
            let rights = attach_rights(&GROUP, only_text, Some(status), PrivatePeer::default());
            assert!(rights.photo && rights.document && rights.poll, "{status:?}");
        }
        let member = attach_rights(
            &GROUP,
            only_text,
            Some(ChatMemberStatus::Member),
            PrivatePeer::default(),
        );
        assert!(!member.photo && !member.document && !member.poll);
    }

    /// In a group the same administrator may write regardless of what the
    /// chat-wide permissions say — the post right is a channel concept.
    #[test]
    fn a_group_administrator_writes_despite_group_permissions() {
        let rights = send_rights(
            &GROUP,
            ChatPermissions::NONE,
            Some(ChatMemberStatus::administrator(
                ChatAdministratorRights::default(),
            )),
        );
        assert!(rights.text && rights.voice);
    }

    #[test]
    fn a_muted_group_names_its_own_reason() {
        let rights = send_rights(
            &GROUP,
            ChatPermissions::NONE,
            Some(ChatMemberStatus::Member),
        );
        assert_eq!(rights.restriction, Some(SendRestriction::GroupMuted));
    }

    #[test]
    fn an_individually_restricted_user_is_told_so() {
        let rights = send_rights(
            &GROUP,
            ChatPermissions::default(),
            Some(ChatMemberStatus::Restricted {
                is_member: true,
                restricted_until_date: 0,
                permissions: ChatPermissions::NONE,
            }),
        );
        assert!(!rights.text);
        assert_eq!(rights.restriction, Some(SendRestriction::Restricted));
    }

    #[test]
    fn leaving_removes_every_right() {
        for status in [
            ChatMemberStatus::Left,
            ChatMemberStatus::Banned {
                banned_until_date: 0,
            },
        ] {
            let rights = send_rights(&GROUP, ChatPermissions::default(), Some(status));
            assert!(!rights.text && !rights.voice);
            assert_eq!(rights.restriction, Some(SendRestriction::NotMember));
        }
    }

    /// A group that permits text but not voice notes keeps the composer and
    /// loses only the recorder.
    #[test]
    fn voice_can_be_refused_on_its_own() {
        let rights = send_rights(
            &GROUP,
            ChatPermissions {
                can_send_voice_notes: false,
                ..ChatPermissions::default()
            },
            Some(ChatMemberStatus::Member),
        );
        assert!(rights.text);
        assert!(!rights.voice);
        assert_eq!(rights.restriction, None);
    }

    /// An unknown group must not lock the user out.
    #[test]
    fn an_unknown_group_is_treated_as_an_ordinary_membership() {
        let rights = send_rights(&GROUP, ChatPermissions::default(), None);
        assert!(rights.text && rights.voice);
    }

    // -- Attach ----------------------------------------------------------

    #[test]
    fn a_read_only_channel_offers_nothing_to_attach() {
        let rights = attach_rights(
            &CHANNEL,
            ChatPermissions::NONE,
            Some(ChatMemberStatus::Member),
            PrivatePeer::default(),
        );
        assert_eq!(rights, AttachRights::default());
        assert!(!rights.any());
    }

    /// Each entry follows its own chat permission, so a group that allows
    /// files but not photos offers exactly one of them.
    #[test]
    fn each_entry_follows_its_own_permission() {
        let permissions = ChatPermissions {
            can_send_photos: false,
            ..ChatPermissions::default()
        };
        let rights = attach_rights(
            &GROUP,
            permissions,
            Some(ChatMemberStatus::Member),
            PrivatePeer::default(),
        );
        assert!(!rights.photo);
        assert!(rights.document);
        assert!(rights.poll);
        assert!(rights.any());
    }

    #[test]
    fn a_restricted_member_is_bound_by_their_own_permissions() {
        let rights = attach_rights(
            &GROUP,
            ChatPermissions::default(),
            Some(ChatMemberStatus::Restricted {
                is_member: true,
                restricted_until_date: 0,
                permissions: ChatPermissions {
                    can_send_basic_messages: true,
                    ..ChatPermissions::NONE
                },
            }),
            PrivatePeer::default(),
        );
        // Text alone still carries a contact card: it is a basic message.
        assert_eq!(
            rights,
            AttachRights {
                contact: true,
                ..AttachRights::default()
            }
        );
    }

    /// A poll needs somewhere it can be answered: groups always, a private
    /// chat only with a bot or with oneself, never a channel or secret chat.
    #[test]
    fn polls_are_offered_only_where_they_can_be_answered() {
        let member = Some(ChatMemberStatus::Member);
        let allowed = ChatPermissions::default();
        assert!(attach_rights(&GROUP, allowed, member, PrivatePeer::default()).poll);
        assert!(
            attach_rights(
                &ChatKind::BasicGroup,
                allowed,
                member,
                PrivatePeer::default()
            )
            .poll
        );
        // A channel administrator may post, but not a poll.
        assert!(
            !attach_rights(
                &CHANNEL,
                allowed,
                Some(ChatMemberStatus::administrator(ChatAdministratorRights {
                    can_post_messages: true,
                    ..ChatAdministratorRights::default()
                })),
                PrivatePeer::default(),
            )
            .poll
        );
        assert!(!attach_rights(&private(), allowed, None, PrivatePeer::default()).poll);
        assert!(
            attach_rights(
                &private(),
                allowed,
                None,
                PrivatePeer {
                    is_bot: true,
                    is_self: false
                },
            )
            .poll
        );
        assert!(
            attach_rights(
                &private(),
                allowed,
                None,
                PrivatePeer {
                    is_bot: false,
                    is_self: true
                },
            )
            .poll
        );
        assert!(
            !attach_rights(
                &ChatKind::Secret {
                    user_id: 7,
                    secret_chat_id: 1
                },
                allowed,
                None,
                PrivatePeer::default(),
            )
            .poll
        );
    }

    /// Photos and files still work in a one-to-one chat that may not hold a
    /// poll, so the menu is not all-or-nothing.
    #[test]
    fn an_ordinary_private_chat_still_attaches_files() {
        let rights = attach_rights(
            &private(),
            ChatPermissions::default(),
            None,
            PrivatePeer::default(),
        );
        assert!(rights.photo && rights.document && !rights.poll);
        assert!(rights.any());
    }
}
