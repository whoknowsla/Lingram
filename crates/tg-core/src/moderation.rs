//! Group and channel moderation: who may act on whom, and what the action is.
//!
//! Every decision here is a *pure* function for the same reason the message
//! menu is: the popup menu, the member list, the rights editor and the tests
//! all have to agree about what this account may do, and a rule that lives in
//! a widget callback cannot be checked.
//!
//! The three gating predicates are `can_promote`, `can_restrict` and
//! `can_remove`. They stay short because `ChatMemberStatus::rights` already
//! reports a creator as holding every right, which is what TDLib's own
//! description of `chatMemberStatusCreator` says it is, so the owner needs no
//! separate arm.
//!
//! Two rules are worth stating outright, because breaking either is silent:
//!
//! - **A right that is not applicable to this chat is written as `false`,
//!   never carried over** (editing messages exists only in a channel, pinning
//!   them only outside one). It matters because a supergroup that was once a
//!   channel, or a draft built from a member of another chat, would otherwise
//!   send TDLib a right the chat cannot honour.
//! - **An administrator left holding nothing is a demotion**, not an
//!   administrator with an empty menu: the write becomes
//!   `chatMemberStatusMember`, which is what the server would do with it
//!   anyway.

use crate::actions::MenuEntry;
use crate::types::{ChatAdministratorRights, ChatKind, ChatMemberStatus, ChatPermissions, UserId};
use tg_i18n::t;

/// What a member's context menu may offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberAction {
    /// Open the private conversation with this person.
    OpenChat,
    /// Make them an administrator, or change the rights of one.
    Promote { editing: bool },
    /// Restrict what they may send, or change an existing restriction.
    Restrict { editing: bool },
    /// Remove them from the chat. TDLib has no "remove": this writes
    /// `chatMemberStatusBanned`, which is also what lets them be added back.
    Remove,
    /// Lift a ban or a restriction, from the Removed and Restricted lists.
    Reinstate,
}

impl MemberAction {
    pub fn id(self) -> &'static str {
        match self {
            MemberAction::OpenChat => "member-open-chat",
            MemberAction::Promote { .. } => "member-promote",
            MemberAction::Restrict { .. } => "member-restrict",
            MemberAction::Remove => "member-remove",
            MemberAction::Reinstate => "member-reinstate",
        }
    }

    /// `is_channel` changes only the wording: "Remove from channel" against
    /// "Remove from group".
    pub fn label(self, is_channel: bool) -> String {
        match self {
            MemberAction::OpenChat => t!("core-member-open-chat"),
            MemberAction::Promote { editing: false } => t!("core-member-promote"),
            MemberAction::Promote { editing: true } => t!("core-member-edit-rights"),
            MemberAction::Restrict { editing: false } => t!("core-member-restrict"),
            MemberAction::Restrict { editing: true } => t!("core-member-change-restrictions"),
            MemberAction::Remove if is_channel => t!("core-member-remove-channel"),
            MemberAction::Remove => t!("core-member-remove-group"),
            MemberAction::Reinstate => t!("core-member-add-back"),
        }
    }

    pub fn is_destructive(self) -> bool {
        matches!(self, MemberAction::Remove)
    }
}

/// Everything a decision about one member needs.
#[derive(Debug, Clone, Copy)]
pub struct MemberContext {
    pub kind: ChatKind,
    /// This account's own standing in the chat.
    pub my_status: ChatMemberStatus,
    pub member_status: ChatMemberStatus,
    /// The member's user id, 0 when the member is a chat posting as itself —
    /// which TDLib allows only as a Left or Banned member.
    pub member_user_id: UserId,
    /// `chatMember.inviter_user_id == my_id`. The only thing that lets a
    /// basic group's administrator remove another administrator.
    pub invited_by_me: bool,
    pub my_id: UserId,
}

impl MemberContext {
    fn is_self(&self) -> bool {
        self.member_user_id != 0 && self.member_user_id == self.my_id
    }

    /// Whether this member is a person at all. A member with no user id is a
    /// *chat* posting as itself, and TDLib says such a member "can be only
    /// Left or Banned" — so promoting or restricting one would send a status
    /// the server does not accept for it. Removing and reinstating still
    /// work, which is why this gates only the two editors.
    fn is_user(&self) -> bool {
        self.member_user_id != 0
    }

    fn is_channel(&self) -> bool {
        self.kind.is_channel()
    }

    /// TDLib refuses to edit an administrator this account did not appoint,
    /// and says so before the request rather than after it.
    fn member_is_locked(&self) -> bool {
        matches!(
            self.member_status,
            ChatMemberStatus::Administrator {
                can_be_edited: false,
                ..
            }
        )
    }
}

/// May this account promote or edit this member's administrator rights?
pub fn can_promote(context: &MemberContext) -> bool {
    if context.member_status.is_creator() || context.is_self() || !context.is_user() {
        return false;
    }
    context.my_status.is_privileged() && context.my_status.rights().can_promote_members
}

/// May this account restrict what this member sends?
///
/// Never in a channel: `chatMemberStatusRestricted` is documented as "not
/// supported in basic groups and channels", so the entry is absent rather
/// than present and refused. Never on someone removed either: a restriction
/// is written as `Restricted { is_member: false }` (or `Left`), which would
/// quietly lift the ban — putting them back is Reinstate's job, and says so.
pub fn can_restrict(context: &MemberContext) -> bool {
    if context.member_status.is_creator()
        || matches!(context.member_status, ChatMemberStatus::Banned { .. })
        || context.member_is_locked()
        || context.is_self()
        || !context.is_user()
    {
        return false;
    }
    if context.is_channel() || matches!(context.kind, ChatKind::BasicGroup) {
        return false;
    }
    context.my_status.is_privileged() && context.my_status.rights().can_restrict_members
}

/// May this account remove this member?
pub fn can_remove(context: &MemberContext) -> bool {
    if context.member_status.is_creator() || context.member_is_locked() || context.is_self() {
        return false;
    }
    // The one basic-group exception: an administrator there may remove
    // only the members they invited themselves, whatever their rights say.
    if matches!(context.kind, ChatKind::BasicGroup) && context.my_status.is_administrator() {
        return context.invited_by_me;
    }
    context.my_status.is_privileged() && context.my_status.rights().can_restrict_members
}

/// The context menu for one member of a group or channel.
///
/// Removing is last and in a group of its own: it is the entry that takes
/// somebody out of the chat, and it must not sit next to the two that only
/// change what they may do inside it.
pub fn member_menu(context: &MemberContext) -> Vec<MenuEntry<MemberAction>> {
    let mut open = Vec::new();
    if context.is_user() && !context.is_self() {
        open.push(MemberAction::OpenChat);
    }

    let mut rights = Vec::new();
    if can_promote(context) {
        rights.push(MemberAction::Promote {
            editing: context.member_status.is_administrator(),
        });
    }
    if can_restrict(context) {
        rights.push(MemberAction::Restrict {
            editing: matches!(context.member_status, ChatMemberStatus::Restricted { .. }),
        });
    }

    // A removed member is put back rather than removed again. Someone who
    // left on their own was never removed: there is nothing to lift, and
    // writing their own status back would announce a change that did not
    // happen, so they get neither entry.
    let mut removal = Vec::new();
    match context.member_status {
        ChatMemberStatus::Banned { .. } => {
            if can_remove(context) {
                removal.push(MemberAction::Reinstate);
            }
        }
        ChatMemberStatus::Left => {}
        _ => {
            if can_remove(context) {
                removal.push(MemberAction::Remove);
            }
        }
    }

    crate::actions::flatten_groups(vec![open, rights, removal])
}

/// One editable administrator right. `can_manage_chat` is deliberately not
/// here: TDLib derives it, and the field is still carried through the round
/// trip by `ChatAdministratorRights`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminRight {
    ChangeInfo,
    PostMessages,
    EditMessages,
    DeleteMessages,
    ManageDirectMessages,
    InviteUsers,
    PinMessages,
    ManageTags,
    ManageTopics,
    RestrictMembers,
    PromoteMembers,
    ManageVideoChats,
    PostStories,
    EditStories,
    DeleteStories,
    IsAnonymous,
}

impl AdminRight {
    /// Every variant, for the passes that have to consider all of them
    /// rather than only the ones a particular chat offers. Listed by hand,
    /// so a test checks it reaches every editable field of
    /// `ChatAdministratorRights` exactly once: a right left out of it would
    /// escape the actor's cap in [`initial_promotion_rights`].
    pub const ALL: [AdminRight; 16] = [
        AdminRight::ChangeInfo,
        AdminRight::PostMessages,
        AdminRight::EditMessages,
        AdminRight::DeleteMessages,
        AdminRight::ManageDirectMessages,
        AdminRight::InviteUsers,
        AdminRight::PinMessages,
        AdminRight::ManageTags,
        AdminRight::ManageTopics,
        AdminRight::RestrictMembers,
        AdminRight::PromoteMembers,
        AdminRight::ManageVideoChats,
        AdminRight::PostStories,
        AdminRight::EditStories,
        AdminRight::DeleteStories,
        AdminRight::IsAnonymous,
    ];

    pub fn get(self, rights: &ChatAdministratorRights) -> bool {
        match self {
            AdminRight::ChangeInfo => rights.can_change_info,
            AdminRight::PostMessages => rights.can_post_messages,
            AdminRight::EditMessages => rights.can_edit_messages,
            AdminRight::DeleteMessages => rights.can_delete_messages,
            AdminRight::ManageDirectMessages => rights.can_manage_direct_messages,
            AdminRight::InviteUsers => rights.can_invite_users,
            AdminRight::PinMessages => rights.can_pin_messages,
            AdminRight::ManageTags => rights.can_manage_tags,
            AdminRight::ManageTopics => rights.can_manage_topics,
            AdminRight::RestrictMembers => rights.can_restrict_members,
            AdminRight::PromoteMembers => rights.can_promote_members,
            AdminRight::ManageVideoChats => rights.can_manage_video_chats,
            AdminRight::PostStories => rights.can_post_stories,
            AdminRight::EditStories => rights.can_edit_stories,
            AdminRight::DeleteStories => rights.can_delete_stories,
            AdminRight::IsAnonymous => rights.is_anonymous,
        }
    }

    pub fn set(self, rights: &mut ChatAdministratorRights, value: bool) {
        match self {
            AdminRight::ChangeInfo => rights.can_change_info = value,
            AdminRight::PostMessages => rights.can_post_messages = value,
            AdminRight::EditMessages => rights.can_edit_messages = value,
            AdminRight::DeleteMessages => rights.can_delete_messages = value,
            AdminRight::ManageDirectMessages => rights.can_manage_direct_messages = value,
            AdminRight::InviteUsers => rights.can_invite_users = value,
            AdminRight::PinMessages => rights.can_pin_messages = value,
            AdminRight::ManageTags => rights.can_manage_tags = value,
            AdminRight::ManageTopics => rights.can_manage_topics = value,
            AdminRight::RestrictMembers => rights.can_restrict_members = value,
            AdminRight::PromoteMembers => rights.can_promote_members = value,
            AdminRight::ManageVideoChats => rights.can_manage_video_chats = value,
            AdminRight::PostStories => rights.can_post_stories = value,
            AdminRight::EditStories => rights.can_edit_stories = value,
            AdminRight::DeleteStories => rights.can_delete_stories = value,
            AdminRight::IsAnonymous => rights.is_anonymous = value,
        }
    }
}

/// Which rights exist at all in this chat, in the order the rights editor
/// lists them.
///
/// A basic group answers with none: TDLib's own schema says "in basic groups,
/// administrators have all applicable rights", so the whole panel is hidden
/// there. A rights editor of unmovable check boxes would be a screenful of
/// tab stops that change nothing.
pub fn applicable_rights(kind: &ChatKind, is_forum: bool) -> Vec<AdminRight> {
    let is_channel = match kind {
        ChatKind::Supergroup { is_channel } => *is_channel,
        _ => return Vec::new(),
    };
    let mut rights = vec![AdminRight::ChangeInfo];
    if is_channel {
        rights.push(AdminRight::PostMessages);
        rights.push(AdminRight::EditMessages);
    }
    rights.push(AdminRight::DeleteMessages);
    if is_channel {
        rights.push(AdminRight::ManageDirectMessages);
    }
    rights.push(AdminRight::InviteUsers);
    if !is_channel {
        rights.push(AdminRight::PinMessages);
        rights.push(AdminRight::ManageTags);
    }
    if is_forum {
        rights.push(AdminRight::ManageTopics);
    }
    rights.push(AdminRight::RestrictMembers);
    rights.push(AdminRight::PostStories);
    rights.push(AdminRight::EditStories);
    rights.push(AdminRight::DeleteStories);
    // A channel's video chats are its live streams, managed with the same
    // right; TDLib keeps it for channels.
    rights.push(AdminRight::ManageVideoChats);
    rights.push(AdminRight::PromoteMembers);
    if !is_channel {
        rights.push(AdminRight::IsAnonymous);
    }
    rights
}

/// The rights a promotion starts from.
///
/// An existing administrator keeps what they hold of the rights this chat
/// has — one it does not offer has no check box, and [`promotion_status`]
/// writes it as `false` whatever the draft says, so the draft starts without
/// it rather than disagreeing with what Save will write. Anybody else starts
/// with everything applicable *except* the power to appoint further
/// administrators, which is Telegram's convention: handing out the right to
/// hand out rights is the one thing a new administrator does not get by
/// default.
///
/// An administrator somebody else appointed (`can_be_edited` false) is not a
/// draft at all: nothing can be saved, so the editor reports what they hold,
/// rights this account lacks included.
pub fn initial_promotion_rights(
    kind: &ChatKind,
    is_forum: bool,
    member_status: ChatMemberStatus,
    actor: ChatAdministratorRights,
) -> ChatAdministratorRights {
    if let ChatMemberStatus::Administrator {
        can_be_edited: false,
        rights,
    } = member_status
    {
        let mut shown = rights;
        let applicable = applicable_rights(kind, is_forum);
        for right in AdminRight::ALL {
            if !applicable.contains(&right) {
                right.set(&mut shown, false);
            }
        }
        return shown;
    }
    if let ChatMemberStatus::Administrator { rights, .. } = member_status {
        // Intersected with the actor's own, exactly as a fresh promotion is.
        // TDLib accepts only a subset of the caller's privileges and rejects
        // the *whole* request otherwise, so an existing administrator holding
        // one right this account lacks made every save fail — and the editor
        // rendered that right as insensitive-but-**ticked**, because setting
        // sensitivity is not setting state, so nothing on screen explained
        // it. Dropping it here means the save succeeds and the right this
        // account cannot grant is simply not among the ones it grants.
        let mut kept = intersect(rights, actor);
        let applicable = applicable_rights(kind, is_forum);
        for right in AdminRight::ALL {
            if !applicable.contains(&right) {
                right.set(&mut kept, false);
            }
        }
        return kept;
    }
    let mut rights = ChatAdministratorRights::default();
    for right in applicable_rights(kind, is_forum) {
        if right == AdminRight::PromoteMembers && !member_status.is_creator() {
            continue;
        }
        if right == AdminRight::IsAnonymous {
            // Anonymity is a choice about how they appear, not a power, so
            // it starts off.
            continue;
        }
        // Never more than the account doing the promoting holds: TDLib
        // accepts only a subset of the actor's own privileges and rejects
        // the *whole* request otherwise. Disabling those check boxes in the
        // surface is not enough — a disabled box that is still ticked is
        // still sent.
        if !right.get(&actor) {
            continue;
        }
        right.set(&mut rights, true);
    }
    rights
}

/// Every right in `held` that `actor` also holds.
fn intersect(
    held: ChatAdministratorRights,
    actor: ChatAdministratorRights,
) -> ChatAdministratorRights {
    let mut kept = ChatAdministratorRights::default();
    for right in AdminRight::ALL {
        if right.get(&held) && right.get(&actor) {
            right.set(&mut kept, true);
        }
    }
    // Anonymity says how somebody appears rather than what they may do, and
    // it is not one of the rights TDLib checks against the caller's own.
    kept.is_anonymous = held.is_anonymous;
    // `can_manage_chat` has no check box (TDLib derives it from any other
    // right), but it is still a right this administrator holds, and the
    // status is written back whole: dropping it here would revoke it.
    kept.can_manage_chat = held.can_manage_chat && actor.can_manage_chat;
    kept
}

/// The status to write for a promotion, with every inapplicable right forced
/// to `false`, every right `actor` does not hold left out, and an empty set
/// turned into a demotion.
///
/// The masking and the demotion are the two rules stated at the top of this
/// module. Two more apply here:
///
/// - The draft is capped by the actor's own rights here as well as where it
///   starts, because TDLib rejects the whole request for one right too many.
/// - `can_manage_chat`, which no check box shows, is written as TDLib derives
///   it — true whenever any other right is — and an administrator who holds
///   nothing *but* it (the minimal administrator bots create) is left as they
///   are when nothing was ticked. Saving an untouched editor demoted them;
///   the editor's Dismiss is how one is demoted on purpose.
pub fn promotion_status(
    kind: &ChatKind,
    is_forum: bool,
    current: ChatMemberStatus,
    chosen: ChatAdministratorRights,
    actor: ChatAdministratorRights,
) -> ChatMemberStatus {
    let applicable = applicable_rights(kind, is_forum);

    // The owner cannot be promoted; the only thing this dialog changes about
    // them is whether they are shown as an ordinary member of the group.
    if let ChatMemberStatus::Creator { is_member, .. } = current {
        return ChatMemberStatus::Creator {
            is_anonymous: applicable.contains(&AdminRight::IsAnonymous) && chosen.is_anonymous,
            is_member,
        };
    }

    // A basic group's administrators hold every right by definition, and the
    // server is told only "administrator or not". But TDLib reads an
    // administrator whose rights are all false as an ordinary member
    // (`DialogParticipantStatus::Administrator` with no flags is `Member`),
    // so the status must carry a right for the promotion to happen at all;
    // `can_manage_chat` is the one every administrator holds.
    if matches!(kind, ChatKind::BasicGroup) {
        return ChatMemberStatus::administrator(ChatAdministratorRights {
            can_manage_chat: true,
            ..ChatAdministratorRights::default()
        });
    }

    let mut rights = ChatAdministratorRights::default();
    for right in &applicable {
        // Anonymity is not checked against the caller's own rights.
        let allowed = *right == AdminRight::IsAnonymous || right.get(&actor);
        right.set(&mut rights, allowed && right.get(&chosen));
    }
    if rights.any() {
        rights.can_manage_chat = true;
        return ChatMemberStatus::administrator(rights);
    }
    match current {
        ChatMemberStatus::Administrator { rights: held, .. }
            if held.can_manage_chat
                && actor.can_manage_chat
                && applicable.iter().all(|right| !right.get(&held)) =>
        {
            ChatMemberStatus::administrator(ChatAdministratorRights {
                can_manage_chat: true,
                ..ChatAdministratorRights::default()
            })
        }
        // An administrator left holding nothing is demoted.
        ChatMemberStatus::Administrator { .. } => ChatMemberStatus::Member,
        // Anybody else granted nothing keeps the standing they had: writing
        // Member would lift a restriction or a ban, or add back someone who
        // is not in the chat, none of which this dialog showed.
        other => other,
    }
}

/// TDLib's `restricted_until_date`: "restricted for … less than 30 seconds
/// from the current time" is restricted forever.
const SHORTEST_RESTRICTION: i64 = 30;

/// How long a restriction or a ban lasts: a fixed list of durations, with no
/// custom-date entry — a date picker is a surface this client does not have,
/// and is recorded as a gap rather than approximated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RestrictionDuration {
    /// Keep the expiry the restriction already has. Offered only when there
    /// is one — without it, reopening the editor on a temporary restriction
    /// and pressing Save would silently make it permanent, because every
    /// other entry is a *new* deadline measured from now.
    Unchanged,
    Hour,
    Day,
    Week,
    Month,
    Forever,
}

impl RestrictionDuration {
    const NEW: [RestrictionDuration; 5] = [
        RestrictionDuration::Hour,
        RestrictionDuration::Day,
        RestrictionDuration::Week,
        RestrictionDuration::Month,
        RestrictionDuration::Forever,
    ];

    /// The entries the chooser offers. `existing_until` is the restriction's
    /// current expiry, 0 for none or for a new restriction; a temporary one
    /// still running at `now` gets a leading "leave unchanged" entry, which
    /// is then the default. One that has run out, or is within TDLib's
    /// 30-second window of doing so, has nothing left to keep.
    pub fn options(existing_until: i64, now: i64) -> Vec<RestrictionDuration> {
        let mut options = Vec::with_capacity(6);
        if existing_until > now + SHORTEST_RESTRICTION {
            options.push(RestrictionDuration::Unchanged);
        }
        options.extend(RestrictionDuration::NEW);
        options
    }

    /// The Unix time TDLib wants, from a clock reading. Zero means forever,
    /// which is what the schema asks for and what Telegram shows as "never
    /// expires".
    ///
    /// TDLib also reads any date less than 30 seconds away as forever, so a
    /// kept expiry that has run out by the time Save is pressed is moved to
    /// the nearest one TDLib still takes as temporary — "unchanged" must
    /// never become permanent. Nor may a permanent one become temporary:
    /// [`RestrictionDuration::options`] offers "unchanged" only for a
    /// temporary restriction, but keeping an expiry of 0 is keeping
    /// "forever", whoever asks.
    pub fn until(self, now: i64, existing_until: i64) -> i64 {
        match self {
            RestrictionDuration::Unchanged if existing_until == 0 => 0,
            RestrictionDuration::Unchanged => existing_until.max(now + SHORTEST_RESTRICTION + 1),
            RestrictionDuration::Hour => now + 60 * 60,
            RestrictionDuration::Day => now + 60 * 60 * 24,
            RestrictionDuration::Week => now + 60 * 60 * 24 * 7,
            RestrictionDuration::Month => now + 60 * 60 * 24 * 30,
            RestrictionDuration::Forever => 0,
        }
    }
}

/// The permissions a restriction editor starts from: the member's own if they
/// are already restricted, otherwise the chat's defaults — which is what
/// "restrict" means, taking something away from what everybody has.
pub fn initial_restriction(
    chat_permissions: ChatPermissions,
    member_status: ChatMemberStatus,
) -> ChatPermissions {
    match member_status {
        ChatMemberStatus::Restricted { permissions, .. } => permissions,
        _ => chat_permissions,
    }
}

/// The status a restriction writes.
///
/// A restriction that takes nothing away is not a restriction: TDLib would
/// store one that grants the chat defaults and the member would show as
/// "restricted" for no reason, so it collapses back to an ordinary member.
///
/// "Nothing" is judged against what the chat grants, not field for field.
/// The editor shows a box only for a permission the chat grants, so one the
/// chat has withdrawn since this member was restricted can still be set in
/// the draft, unseen; an exact comparison kept such a member "restricted"
/// with every box ticked. That hidden value is written back as it was when a
/// restriction remains: TDLib applies the chat's own permissions on top of a
/// member's, so it grants nothing today, and replacing it would change a
/// permission the editor never showed — it decides what this member may do
/// if the chat gives that permission back.
pub fn restriction_status(
    chat_permissions: ChatPermissions,
    chosen: ChatPermissions,
    until: i64,
    // Whether they are in the chat. Read back from their current status
    // rather than assumed: writing `true` for a restricted *non*-member
    // silently adds them to the group, which is not what restricting them
    // asked for.
    is_member: bool,
) -> ChatMemberStatus {
    if allowed_by_both(chosen, chat_permissions) == chat_permissions {
        // Lifting a restriction on somebody who is not in the chat leaves
        // them out of it; only a member becomes an ordinary member again.
        return if is_member {
            ChatMemberStatus::Member
        } else {
            ChatMemberStatus::Left
        };
    }
    ChatMemberStatus::Restricted {
        is_member,
        restricted_until_date: until,
        permissions: chosen,
    }
}

/// Every permission both `a` and `b` grant. Written out field by field, so a
/// permission added to `ChatPermissions` cannot be left out of it.
fn allowed_by_both(a: ChatPermissions, b: ChatPermissions) -> ChatPermissions {
    ChatPermissions {
        can_send_basic_messages: a.can_send_basic_messages && b.can_send_basic_messages,
        can_send_audios: a.can_send_audios && b.can_send_audios,
        can_send_documents: a.can_send_documents && b.can_send_documents,
        can_send_photos: a.can_send_photos && b.can_send_photos,
        can_send_videos: a.can_send_videos && b.can_send_videos,
        can_send_video_notes: a.can_send_video_notes && b.can_send_video_notes,
        can_send_voice_notes: a.can_send_voice_notes && b.can_send_voice_notes,
        can_send_polls: a.can_send_polls && b.can_send_polls,
        can_send_other_messages: a.can_send_other_messages && b.can_send_other_messages,
        can_add_link_previews: a.can_add_link_previews && b.can_add_link_previews,
        can_react_to_messages: a.can_react_to_messages && b.can_react_to_messages,
        can_edit_tag: a.can_edit_tag && b.can_edit_tag,
        can_change_info: a.can_change_info && b.can_change_info,
        can_invite_users: a.can_invite_users && b.can_invite_users,
        can_pin_messages: a.can_pin_messages && b.can_pin_messages,
        can_create_topics: a.can_create_topics && b.can_create_topics,
    }
}

/// Whether this member is currently in the chat, for the restriction editor's
/// round trip.
pub fn restriction_is_member(status: ChatMemberStatus) -> bool {
    match status {
        ChatMemberStatus::Restricted { is_member, .. } => is_member,
        ChatMemberStatus::Left | ChatMemberStatus::Banned { .. } => false,
        _ => true,
    }
}

/// The expiry an existing restriction already carries, 0 when there is none.
pub fn restriction_until(status: ChatMemberStatus) -> i64 {
    match status {
        ChatMemberStatus::Restricted {
            restricted_until_date,
            ..
        } => restricted_until_date,
        _ => 0,
    }
}

/// Whether this account may hand the chat over to this member.
///
/// Only an owner may, never to another owner, never to a bot or a deleted
/// account, and — Telegram's rule — only once the member already holds every
/// right the chat has, so ownership is never the first privilege somebody is
/// given.
pub fn can_transfer_ownership(
    kind: &ChatKind,
    is_forum: bool,
    my_status: ChatMemberStatus,
    member_status: ChatMemberStatus,
    member_is_regular_user: bool,
) -> bool {
    if !matches!(kind, ChatKind::Supergroup { .. }) {
        return false;
    }
    if !my_status.is_creator() || member_status.is_creator() || !member_is_regular_user {
        return false;
    }
    let rights = member_status.rights();
    applicable_rights(kind, is_forum)
        .into_iter()
        // Anonymity is a presentation choice, not a power, so it is not a
        // precondition for owning the chat.
        .filter(|right| *right != AdminRight::IsAnonymous)
        .all(|right| right.get(&rights))
}

/// What a moderator may do to the *senders* of the messages being deleted,
/// beside deleting them.
///
/// All three sit in the delete dialog rather than in a menu of their own,
/// and that is the right place: they are the things somebody deleting spam
/// wants in the same breath, and each is a check box they can leave alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DeleteExtras {
    /// Sweep every message these senders have posted here.
    pub delete_all: bool,
    /// Remove them from the chat.
    pub ban: bool,
    /// Report the messages to Telegram as spam (`reportSupergroupSpam`).
    pub report_spam: bool,
}

impl DeleteExtras {
    pub fn any(self) -> bool {
        self.delete_all || self.ban || self.report_spam
    }
}

/// Which of the three a delete dialog may offer.
///
/// All of them need a supergroup: `deleteChatMessagesBySender` and
/// `reportSupergroupSpam` are supergroup requests, and a basic group's
/// administrator cannot ban at all. None of them is offered for one's own
/// messages: the account itself is never among the senders they act on.
pub fn delete_extras(
    kind: &ChatKind,
    my_status: ChatMemberStatus,
    // At least one message, and every sender is somebody else.
    others_only: bool,
    // `messageProperties.can_report_supergroup_spam`, intersected over the
    // selection.
    can_report_supergroup_spam: bool,
) -> DeleteExtras {
    if !matches!(kind, ChatKind::Supergroup { is_channel: false }) || !others_only {
        return DeleteExtras::default();
    }
    let moderator = my_status.is_privileged() && my_status.rights().can_restrict_members;
    DeleteExtras {
        delete_all: moderator && my_status.rights().can_delete_messages,
        ban: moderator,
        // Reporting is not a moderator's privilege — any member may tell the
        // administrators something is spam, and TDLib says so per message.
        report_spam: can_report_supergroup_spam,
    }
}

/// Telegram's own slow-mode choices, in seconds. `0` is off.
///
/// Off and the six delays Telegram's apps offer. `setChatSlowModeDelay` also
/// takes 5 seconds, which no app offers; a chat another client set to it
/// still shows it, through [`slow_mode_options`]. A value the user cannot
/// type is a value the server cannot refuse, which is why this is a fixed
/// list rather than a number field.
pub const SLOW_MODE_DELAYS: [i64; 7] = [0, 10, 30, 60, 300, 900, 3600];

/// The index of the chat's current slow mode in [`SLOW_MODE_DELAYS`],
/// inserting it if another client set a value this list does not carry — the
/// same rule the self-destruct timer follows, and for the same reason: the
/// drop-down must not read "Off" while members are still being throttled.
pub fn slow_mode_options(current: i64) -> Vec<i64> {
    let mut options = SLOW_MODE_DELAYS.to_vec();
    if current > 0 && !options.contains(&current) {
        options.push(current);
        options.sort_unstable();
    }
    options
}

/// Which member list a page is showing. TDLib's `SupergroupMembersFilter`,
/// narrowed to the four a moderator works from: recent members,
/// administrators, restricted and removed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MemberFilter {
    #[default]
    Recent,
    Administrators,
    Restricted,
    Banned,
}

impl MemberFilter {
    pub const ALL: [MemberFilter; 4] = [
        MemberFilter::Recent,
        MemberFilter::Administrators,
        MemberFilter::Restricted,
        MemberFilter::Banned,
    ];

    pub fn td_type(self) -> &'static str {
        match self {
            MemberFilter::Recent => "supergroupMembersFilterRecent",
            MemberFilter::Administrators => "supergroupMembersFilterAdministrators",
            MemberFilter::Restricted => "supergroupMembersFilterRestricted",
            MemberFilter::Banned => "supergroupMembersFilterBanned",
        }
    }

    /// Whether the filter's request takes a `query` field. Sending one where
    /// TDLib does not expect it is not an error, but leaving it out where it
    /// is expected changes the request's shape.
    pub fn takes_query(self) -> bool {
        matches!(self, MemberFilter::Restricted | MemberFilter::Banned)
    }

    pub fn from_index(index: usize) -> MemberFilter {
        MemberFilter::ALL
            .get(index)
            .copied()
            .unwrap_or(MemberFilter::Recent)
    }

    /// The lists a basic group has: only its members. TDLib will not filter a
    /// basic group's membership at all — `getSupergroupMembers` needs a
    /// supergroup — so offering the chooser there would be a control that
    /// cannot work.
    pub fn available(kind: &ChatKind, can_restrict_members: bool) -> Vec<MemberFilter> {
        if !matches!(kind, ChatKind::Supergroup { .. }) {
            return vec![MemberFilter::Recent];
        }
        let mut filters = vec![MemberFilter::Recent, MemberFilter::Administrators];
        // The restricted and removed lists are administrator-only in TDLib,
        // which refuses the filters outright without the right.
        if can_restrict_members {
            filters.push(MemberFilter::Restricted);
            filters.push(MemberFilter::Banned);
        }
        filters
    }
}

/// Why one person could not be added to a chat.
///
/// The server's refusal becomes a sentence per cause. Reporting every
/// refusal as a privacy setting — what this client once did — blames the
/// person for a full group, a spam limit or a dropped connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddMemberRefusal {
    /// `USER_PRIVACY_RESTRICTED`: they do not let people add them.
    Privacy,
    /// `USER_NOT_MUTUAL_CONTACT`: they left, and only a mutual contact can
    /// bring them back.
    NotMutualContact,
    /// `YOU_BLOCKED_USER`.
    YouBlockedThem,
    /// `USER_KICKED`, `CHAT_ADMIN_BAN_REQUIRED`: they were removed from this
    /// chat and are still on its removed list.
    Removed,
    /// `USERS_TOO_MUCH`, `BOTS_TOO_MUCH`: the chat is full.
    ChatFull,
    /// `PEER_FLOOD`: Telegram is limiting this account's invitations.
    Limited,
    /// `USER_BLOCKED`, `USER_BOT`, `USER_ID_INVALID`: Telegram will not take
    /// this person here.
    NotAllowed,
    /// Anything else, with TDLib's own wording.
    Other(String),
}

/// Classifies an `addChatMember` failure.
pub fn add_member_refusal(error: &crate::TdError) -> AddMemberRefusal {
    let crate::TdError::Api { message, .. } = error else {
        return AddMemberRefusal::Other(error.to_string());
    };
    match message.as_str() {
        "USER_PRIVACY_RESTRICTED" => AddMemberRefusal::Privacy,
        "USER_NOT_MUTUAL_CONTACT" => AddMemberRefusal::NotMutualContact,
        "YOU_BLOCKED_USER" => AddMemberRefusal::YouBlockedThem,
        "USER_KICKED" | "CHAT_ADMIN_BAN_REQUIRED" => AddMemberRefusal::Removed,
        "USERS_TOO_MUCH" | "BOTS_TOO_MUCH" => AddMemberRefusal::ChatFull,
        "PEER_FLOOD" => AddMemberRefusal::Limited,
        "USER_BLOCKED" | "USER_BOT" | "USER_ID_INVALID" => AddMemberRefusal::NotAllowed,
        other => AddMemberRefusal::Other(other.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_privacy_refusal_is_reported_as_one() {
        let api = |message: &str| crate::TdError::Api {
            code: 400,
            message: message.to_owned(),
        };
        assert_eq!(
            add_member_refusal(&api("USER_PRIVACY_RESTRICTED")),
            AddMemberRefusal::Privacy
        );
        assert_eq!(
            add_member_refusal(&api("USERS_TOO_MUCH")),
            AddMemberRefusal::ChatFull
        );
        assert_eq!(
            add_member_refusal(&api("PEER_FLOOD")),
            AddMemberRefusal::Limited
        );
        assert_eq!(
            add_member_refusal(&crate::TdError::ClientClosed),
            AddMemberRefusal::Other(crate::TdError::ClientClosed.to_string())
        );
    }

    const GROUP: ChatKind = ChatKind::Supergroup { is_channel: false };
    const CHANNEL: ChatKind = ChatKind::Supergroup { is_channel: true };

    const ME: UserId = 1;
    const THEM: UserId = 2;

    fn admin(rights: ChatAdministratorRights) -> ChatMemberStatus {
        ChatMemberStatus::administrator(rights)
    }

    fn all_rights() -> ChatAdministratorRights {
        ChatMemberStatus::OWNER.rights()
    }

    fn context(kind: ChatKind, mine: ChatMemberStatus, theirs: ChatMemberStatus) -> MemberContext {
        MemberContext {
            kind,
            my_status: mine,
            member_status: theirs,
            member_user_id: THEM,
            invited_by_me: false,
            my_id: ME,
        }
    }

    #[test]
    fn nobody_may_act_on_the_owner_or_on_themselves() {
        let mut c = context(GROUP, ChatMemberStatus::OWNER, ChatMemberStatus::OWNER);
        assert!(!can_promote(&c));
        assert!(!can_restrict(&c));
        assert!(!can_remove(&c));

        c.member_status = ChatMemberStatus::Member;
        c.member_user_id = ME;
        assert!(!can_promote(&c));
        assert!(!can_restrict(&c));
        assert!(!can_remove(&c));
    }

    #[test]
    fn an_administrator_this_account_did_not_appoint_is_untouchable() {
        let locked = ChatMemberStatus::Administrator {
            can_be_edited: false,
            rights: ChatAdministratorRights::default(),
        };
        let c = context(GROUP, ChatMemberStatus::OWNER, locked);
        assert!(!can_restrict(&c));
        assert!(!can_remove(&c));
        // Promotion is deliberately *not* gated on can_be_edited: the server
        // decides, and the editor it opens is read-only in that case.
        assert!(can_promote(&c));
    }

    #[test]
    fn each_power_needs_the_matching_right() {
        let promoter = admin(ChatAdministratorRights {
            can_promote_members: true,
            ..ChatAdministratorRights::default()
        });
        let restricter = admin(ChatAdministratorRights {
            can_restrict_members: true,
            ..ChatAdministratorRights::default()
        });
        let plain = admin(ChatAdministratorRights::default());

        assert!(can_promote(&context(
            GROUP,
            promoter,
            ChatMemberStatus::Member
        )));
        assert!(!can_promote(&context(
            GROUP,
            restricter,
            ChatMemberStatus::Member
        )));
        assert!(can_restrict(&context(
            GROUP,
            restricter,
            ChatMemberStatus::Member
        )));
        assert!(!can_restrict(&context(
            GROUP,
            promoter,
            ChatMemberStatus::Member
        )));
        assert!(!can_remove(&context(
            GROUP,
            plain,
            ChatMemberStatus::Member
        )));
    }

    #[test]
    fn a_chat_posting_as_itself_can_only_be_removed_or_reinstated() {
        // TDLib: such a member "can be only Left or Banned", so promoting or
        // restricting one would send a status it does not accept.
        let mut c = context(GROUP, ChatMemberStatus::OWNER, ChatMemberStatus::Member);
        c.member_user_id = 0;
        assert!(!can_promote(&c));
        assert!(!can_restrict(&c));
        assert!(can_remove(&c));
    }

    #[test]
    fn a_channel_and_a_basic_group_cannot_restrict_at_all() {
        // chatMemberStatusRestricted is "not supported in basic groups and
        // channels", so the entry is absent rather than refused.
        let c = context(CHANNEL, ChatMemberStatus::OWNER, ChatMemberStatus::Member);
        assert!(!can_restrict(&c));
        assert!(can_remove(&c));
        let c = context(
            ChatKind::BasicGroup,
            ChatMemberStatus::OWNER,
            ChatMemberStatus::Member,
        );
        assert!(!can_restrict(&c));
    }

    #[test]
    fn a_basic_groups_administrator_removes_only_their_own_invitees() {
        let mut c = context(
            ChatKind::BasicGroup,
            admin(all_rights()),
            ChatMemberStatus::Member,
        );
        assert!(!can_remove(&c));
        c.invited_by_me = true;
        assert!(can_remove(&c));
        // The owner is not bound by it.
        c.my_status = ChatMemberStatus::OWNER;
        c.invited_by_me = false;
        assert!(can_remove(&c));
    }

    #[test]
    fn a_member_already_out_of_the_chat_is_added_back_not_removed_again() {
        let banned = ChatMemberStatus::Banned {
            banned_until_date: 0,
        };
        let entries: Vec<MemberAction> = MenuEntry::actions(&member_menu(&context(
            GROUP,
            ChatMemberStatus::OWNER,
            banned,
        )));
        assert!(entries.contains(&MemberAction::Reinstate));
        assert!(!entries.contains(&MemberAction::Remove));
        // Restricting them would write a status that lifts the ban.
        assert!(!entries
            .iter()
            .any(|action| matches!(action, MemberAction::Restrict { .. })));
    }

    #[test]
    fn the_menu_names_what_it_is_about_to_do() {
        let restricted = ChatMemberStatus::Restricted {
            is_member: true,
            restricted_until_date: 0,
            permissions: ChatPermissions::NONE,
        };
        let entries = member_menu(&context(GROUP, ChatMemberStatus::OWNER, restricted));
        let items: Vec<MemberAction> = MenuEntry::actions(&entries);
        assert!(items.contains(&MemberAction::Restrict { editing: true }));
        assert!(items.contains(&MemberAction::Promote { editing: false }));
        assert_eq!(MemberAction::Remove.label(true), "Remove from channel");
        assert_eq!(MemberAction::Remove.label(false), "Remove from group");
    }

    #[test]
    fn a_right_the_chat_does_not_have_is_never_offered() {
        let group = applicable_rights(&GROUP, false);
        assert!(group.contains(&AdminRight::PinMessages));
        assert!(group.contains(&AdminRight::IsAnonymous));
        assert!(group.contains(&AdminRight::ManageVideoChats));
        assert!(!group.contains(&AdminRight::PostMessages));
        assert!(!group.contains(&AdminRight::ManageDirectMessages));
        assert!(!group.contains(&AdminRight::ManageTopics));

        let channel = applicable_rights(&CHANNEL, false);
        assert!(channel.contains(&AdminRight::PostMessages));
        assert!(channel.contains(&AdminRight::EditMessages));
        assert!(channel.contains(&AdminRight::ManageDirectMessages));
        assert!(!channel.contains(&AdminRight::PinMessages));
        assert!(!channel.contains(&AdminRight::IsAnonymous));

        assert!(applicable_rights(&GROUP, true).contains(&AdminRight::ManageTopics));
        // A basic group's administrators hold everything; there is nothing to
        // choose, so the editor shows no check boxes.
        assert!(applicable_rights(&ChatKind::BasicGroup, false).is_empty());
    }

    #[test]
    fn an_inapplicable_right_is_written_false_not_carried_over() {
        // A full set, as if the draft came from a channel.
        let status = promotion_status(
            &GROUP,
            false,
            ChatMemberStatus::Member,
            all_rights(),
            all_rights(),
        );
        let ChatMemberStatus::Administrator { rights, .. } = status else {
            panic!("expected an administrator");
        };
        assert!(rights.can_pin_messages);
        assert!(!rights.can_post_messages);
        assert!(!rights.can_manage_direct_messages);
        assert!(!rights.can_manage_topics);
    }

    /// `can_manage_chat` has no check box and TDLib implies it from any
    /// other right; it must survive an edit, and a minimal administrator
    /// holding only it is not demoted by a save that changed nothing.
    #[test]
    fn managing_the_chat_is_carried_and_a_minimal_administrator_is_kept() {
        let minimal = ChatAdministratorRights {
            can_manage_chat: true,
            ..ChatAdministratorRights::default()
        };
        let current = ChatMemberStatus::administrator(minimal);
        let initial = initial_promotion_rights(&GROUP, false, current, all_rights());
        assert!(initial.can_manage_chat);
        assert_eq!(
            promotion_status(&GROUP, false, current, initial, all_rights()),
            current
        );

        // Any other right carries it, as TDLib derives it.
        let status = promotion_status(
            &GROUP,
            false,
            ChatMemberStatus::Member,
            ChatAdministratorRights {
                can_invite_users: true,
                ..ChatAdministratorRights::default()
            },
            all_rights(),
        );
        let ChatMemberStatus::Administrator { rights, .. } = status else {
            panic!("expected an administrator");
        };
        assert!(rights.can_manage_chat);
    }

    /// TDLib rejects the whole promotion for one right the actor lacks, so
    /// such a right is never written whatever the draft says.
    #[test]
    fn a_promotion_never_grants_more_than_the_actor_holds() {
        let actor = ChatAdministratorRights {
            can_manage_chat: true,
            can_invite_users: true,
            ..ChatAdministratorRights::default()
        };
        let status = promotion_status(&GROUP, false, ChatMemberStatus::Member, all_rights(), actor);
        let ChatMemberStatus::Administrator { rights, .. } = status else {
            panic!("expected an administrator");
        };
        assert!(rights.can_invite_users);
        assert!(!rights.can_delete_messages);
        assert!(!rights.can_restrict_members);
        assert!(!rights.can_promote_members);
    }

    #[test]
    fn an_administrator_left_holding_nothing_is_demoted() {
        let status = promotion_status(
            &GROUP,
            false,
            ChatMemberStatus::administrator(all_rights()),
            ChatAdministratorRights::default(),
            all_rights(),
        );
        assert_eq!(status, ChatMemberStatus::Member);
    }

    #[test]
    fn editing_the_owner_only_changes_whether_they_are_anonymous() {
        let owner = ChatMemberStatus::Creator {
            is_anonymous: false,
            is_member: true,
        };
        let status = promotion_status(
            &GROUP,
            false,
            owner,
            ChatAdministratorRights {
                is_anonymous: true,
                ..ChatAdministratorRights::default()
            },
            all_rights(),
        );
        assert_eq!(
            status,
            ChatMemberStatus::Creator {
                is_anonymous: true,
                is_member: true,
            }
        );
        // A channel has no anonymity, so the same draft leaves it off.
        let status = promotion_status(
            &CHANNEL,
            false,
            owner,
            ChatAdministratorRights {
                is_anonymous: true,
                ..ChatAdministratorRights::default()
            },
            all_rights(),
        );
        assert_eq!(status, owner);
    }

    #[test]
    fn a_new_administrator_cannot_appoint_further_ones() {
        let rights =
            initial_promotion_rights(&GROUP, false, ChatMemberStatus::Member, all_rights());
        assert!(rights.can_delete_messages);
        assert!(rights.can_restrict_members);
        assert!(!rights.can_promote_members);
        assert!(!rights.is_anonymous);
        // An existing administrator keeps exactly what they hold.
        let held = ChatAdministratorRights {
            can_change_info: true,
            ..ChatAdministratorRights::default()
        };
        assert_eq!(
            initial_promotion_rights(
                &GROUP,
                false,
                ChatMemberStatus::administrator(held),
                all_rights()
            ),
            held
        );
    }

    #[test]
    fn a_promotion_never_starts_from_more_than_the_actor_holds() {
        // TDLib accepts only a subset of the actor's own privileges and
        // rejects the whole request otherwise, so a right they lack must not
        // even be ticked.
        let actor = ChatAdministratorRights {
            can_delete_messages: true,
            can_restrict_members: true,
            can_promote_members: true,
            ..ChatAdministratorRights::default()
        };
        let rights = initial_promotion_rights(&GROUP, false, ChatMemberStatus::Member, actor);
        assert!(rights.can_delete_messages);
        assert!(rights.can_restrict_members);
        assert!(!rights.can_change_info);
        assert!(!rights.can_pin_messages);
        // Still never the power to appoint further administrators, even
        // though the actor has it.
        assert!(!rights.can_promote_members);
    }

    /// The same cap applies when *editing* somebody who is already an
    /// administrator, not only when promoting a member. Carrying their
    /// rights over verbatim meant every save failed — TDLib rejects the whole
    /// request over one right the caller lacks — while the editor showed that
    /// right as a ticked check box the user could not untick, because it set
    /// sensitivity and not state.
    #[test]
    fn editing_an_administrator_never_sends_more_than_the_actor_holds() {
        let held = ChatAdministratorRights {
            can_change_info: true,
            can_delete_messages: true,
            can_restrict_members: true,
            is_anonymous: true,
            ..ChatAdministratorRights::default()
        };
        let actor = ChatAdministratorRights {
            can_delete_messages: true,
            can_restrict_members: true,
            ..ChatAdministratorRights::default()
        };
        let start =
            initial_promotion_rights(&GROUP, false, ChatMemberStatus::administrator(held), actor);
        assert!(start.can_delete_messages);
        assert!(start.can_restrict_members);
        assert!(
            !start.can_change_info,
            "a right the actor does not hold must not be sent back"
        );
        // Anonymity is how they appear, not a power the server checks against
        // the caller, so it survives.
        assert!(start.is_anonymous);

        // An actor who holds everything changes nothing.
        assert_eq!(
            initial_promotion_rights(
                &GROUP,
                false,
                ChatMemberStatus::administrator(held),
                all_rights()
            ),
            held
        );
    }

    /// An administrator somebody else appointed cannot be edited, so the
    /// editor only reports what they hold: a right this account lacks is
    /// still theirs, and drawing it unticked would state something false.
    #[test]
    fn a_locked_administrator_is_shown_with_what_they_hold() {
        let held = ChatAdministratorRights {
            can_manage_chat: true,
            can_delete_messages: true,
            can_manage_video_chats: true,
            // A channel's right, which a group has no box for.
            can_post_messages: true,
            ..ChatAdministratorRights::default()
        };
        let actor = ChatAdministratorRights {
            can_manage_chat: true,
            can_delete_messages: true,
            can_promote_members: true,
            ..ChatAdministratorRights::default()
        };
        let locked = ChatMemberStatus::Administrator {
            can_be_edited: false,
            rights: held,
        };
        let shown = initial_promotion_rights(&GROUP, false, locked, actor);
        assert!(shown.can_delete_messages);
        assert!(
            shown.can_manage_video_chats,
            "held by them, though not by this account"
        );
        assert!(!shown.can_post_messages, "not a right this chat has");
        assert!(shown.can_manage_chat);
    }

    /// A right this chat does not offer has no check box and is written as
    /// `false`, so editing an administrator who holds one — a supergroup
    /// that was once a channel — starts without it rather than with a draft
    /// that disagrees with what Save writes.
    #[test]
    fn an_edit_starts_from_the_rights_this_chat_has() {
        let held = ChatAdministratorRights {
            can_manage_chat: true,
            can_post_messages: true,
            can_edit_messages: true,
            can_delete_messages: true,
            ..ChatAdministratorRights::default()
        };
        let start = initial_promotion_rights(&GROUP, false, admin(held), all_rights());
        assert!(!start.can_post_messages);
        assert!(!start.can_edit_messages);
        assert!(start.can_delete_messages);
        assert!(start.can_manage_chat, "no box, but held and kept");
        assert_eq!(
            promotion_status(&GROUP, false, admin(held), start, all_rights()),
            promotion_status(&GROUP, false, admin(held), held, all_rights()),
        );
    }

    /// `AdminRight::ALL` is listed by hand, and a right missing from it
    /// escapes the cap `intersect` puts on every edit. Setting each one in
    /// turn must reach every editable field — the struct literal below
    /// cannot compile without a field added later.
    #[test]
    fn every_editable_right_is_in_the_list_once() {
        let mut through_all = ChatAdministratorRights::default();
        for right in AdminRight::ALL {
            assert!(!right.get(&through_all), "{right:?} is listed twice");
            right.set(&mut through_all, true);
            assert!(right.get(&through_all), "{right:?}");
        }
        let every_field_but_manage_chat = ChatAdministratorRights {
            can_manage_chat: false,
            can_change_info: true,
            can_post_messages: true,
            can_edit_messages: true,
            can_delete_messages: true,
            can_invite_users: true,
            can_restrict_members: true,
            can_pin_messages: true,
            can_manage_topics: true,
            can_promote_members: true,
            can_manage_video_chats: true,
            can_post_stories: true,
            can_edit_stories: true,
            can_delete_stories: true,
            can_manage_direct_messages: true,
            can_manage_tags: true,
            is_anonymous: true,
        };
        assert_eq!(through_all, every_field_but_manage_chat);
    }

    #[test]
    fn a_restriction_that_takes_nothing_away_is_not_a_restriction() {
        let defaults = ChatPermissions::default();
        assert_eq!(
            restriction_status(defaults, defaults, 0, true),
            ChatMemberStatus::Member
        );
        let muted = ChatPermissions {
            can_send_basic_messages: false,
            ..defaults
        };
        assert_eq!(
            restriction_status(defaults, muted, 99, true),
            ChatMemberStatus::Restricted {
                is_member: true,
                restricted_until_date: 99,
                permissions: muted,
            }
        );
    }

    /// A permission the chat withdrew from everybody after this member was
    /// restricted has no box, so it can still be set in the draft. With every
    /// box ticked the member is restricted in nothing and becomes a member;
    /// while something is still taken away, the unseen value is written back
    /// as it was rather than replaced.
    #[test]
    fn a_restriction_is_judged_by_what_the_chat_grants() {
        let chat = ChatPermissions {
            can_send_photos: false,
            ..ChatPermissions::default()
        };
        let from_before = ChatPermissions::default();
        assert_eq!(
            restriction_status(chat, from_before, 0, true),
            ChatMemberStatus::Member
        );
        assert_eq!(
            restriction_status(chat, from_before, 0, false),
            ChatMemberStatus::Left
        );
        let muted = ChatPermissions {
            can_send_basic_messages: false,
            ..from_before
        };
        assert_eq!(
            restriction_status(chat, muted, 99, true),
            ChatMemberStatus::Restricted {
                is_member: true,
                restricted_until_date: 99,
                permissions: muted,
            }
        );
    }

    /// Every permission counts on its own: withdrawing any single one of
    /// what the chat grants is a restriction, not an ordinary member.
    #[test]
    fn withdrawing_any_one_permission_is_a_restriction() {
        let chat = ChatPermissions::ALL;
        let withdraw: [fn(&mut ChatPermissions); 16] = [
            |p| p.can_send_basic_messages = false,
            |p| p.can_send_audios = false,
            |p| p.can_send_documents = false,
            |p| p.can_send_photos = false,
            |p| p.can_send_videos = false,
            |p| p.can_send_video_notes = false,
            |p| p.can_send_voice_notes = false,
            |p| p.can_send_polls = false,
            |p| p.can_send_other_messages = false,
            |p| p.can_add_link_previews = false,
            |p| p.can_react_to_messages = false,
            |p| p.can_edit_tag = false,
            |p| p.can_change_info = false,
            |p| p.can_invite_users = false,
            |p| p.can_pin_messages = false,
            |p| p.can_create_topics = false,
        ];
        assert_eq!(
            restriction_status(chat, chat, 0, true),
            ChatMemberStatus::Member
        );
        for (field, take) in withdraw.iter().enumerate() {
            let mut chosen = chat;
            take(&mut chosen);
            assert!(
                matches!(
                    restriction_status(chat, chosen, 0, true),
                    ChatMemberStatus::Restricted { permissions, .. } if permissions == chosen
                ),
                "permission {field}"
            );
        }
    }

    #[test]
    fn a_restricted_member_is_in_the_chat_only_if_their_status_says_so() {
        let restricted = |is_member| ChatMemberStatus::Restricted {
            is_member,
            restricted_until_date: 0,
            permissions: ChatPermissions::NONE,
        };
        assert!(restriction_is_member(restricted(true)));
        assert!(!restriction_is_member(restricted(false)));
        assert!(!restriction_is_member(ChatMemberStatus::Left));
        assert!(restriction_is_member(ChatMemberStatus::Member));
    }

    /// Opening a private chat is offered for another person only: not for
    /// one's own row, and not for a chat posting as itself.
    #[test]
    fn only_another_person_can_be_messaged_from_the_members_list() {
        let offers_chat = |member_user_id| {
            let mut c = context(GROUP, ChatMemberStatus::OWNER, ChatMemberStatus::Member);
            c.member_user_id = member_user_id;
            MenuEntry::actions(&member_menu(&c)).contains(&MemberAction::OpenChat)
        };
        assert!(offers_chat(THEM));
        assert!(!offers_chat(ME));
        assert!(!offers_chat(0));
    }

    #[test]
    fn restricting_somebody_never_adds_them_to_the_chat() {
        let defaults = ChatPermissions::default();
        let muted = ChatPermissions {
            can_send_basic_messages: false,
            ..defaults
        };
        // A restricted *non*-member stays out: writing is_member true would
        // silently put them back in the group.
        assert_eq!(
            restriction_status(defaults, muted, 0, false),
            ChatMemberStatus::Restricted {
                is_member: false,
                restricted_until_date: 0,
                permissions: muted,
            }
        );
        // And lifting their restriction leaves them out rather than joining
        // them.
        assert_eq!(
            restriction_status(defaults, defaults, 0, false),
            ChatMemberStatus::Left
        );

        assert!(restriction_is_member(ChatMemberStatus::Restricted {
            is_member: true,
            restricted_until_date: 0,
            permissions: defaults,
        }));
        assert!(!restriction_is_member(ChatMemberStatus::Left));
        assert!(!restriction_is_member(ChatMemberStatus::Banned {
            banned_until_date: 0
        }));
    }

    #[test]
    fn an_existing_expiry_can_be_kept_rather_than_silently_made_permanent() {
        let existing = ChatMemberStatus::Restricted {
            is_member: true,
            restricted_until_date: 5_000,
            permissions: ChatPermissions::NONE,
        };
        assert_eq!(restriction_until(existing), 5_000);
        assert_eq!(restriction_until(ChatMemberStatus::Member), 0);

        // A temporary restriction gets a "leave unchanged" entry first, so
        // reopening the editor and saving does not turn it into forever.
        let options = RestrictionDuration::options(5_000, 1_000);
        assert_eq!(options.first(), Some(&RestrictionDuration::Unchanged));
        assert_eq!(RestrictionDuration::Unchanged.until(1_000, 5_000), 5_000);
        // A new restriction has nothing to keep.
        assert!(!RestrictionDuration::options(0, 1_000).contains(&RestrictionDuration::Unchanged));
    }

    /// TDLib reads an expiry under 30 seconds away as forever, so a
    /// restriction that has run out has nothing to keep, and "unchanged"
    /// pressed late never writes one.
    #[test]
    fn an_expired_restriction_is_never_kept_as_a_permanent_one() {
        assert!(
            !RestrictionDuration::options(5_000, 9_000).contains(&RestrictionDuration::Unchanged)
        );
        assert!(
            !RestrictionDuration::options(5_000, 4_980).contains(&RestrictionDuration::Unchanged)
        );
        let until = RestrictionDuration::Unchanged.until(9_000, 5_000);
        assert!(until > 9_000 + 30, "{until}");
    }

    /// The other direction: keeping "never expires" keeps it. "Unchanged" is
    /// offered only for a temporary restriction, but a stale choice or
    /// another caller must not turn forever into thirty-one seconds.
    #[test]
    fn a_permanent_restriction_kept_unchanged_stays_permanent() {
        assert_eq!(RestrictionDuration::Unchanged.until(9_000, 0), 0);
    }

    #[test]
    fn a_restriction_starts_from_what_the_member_already_has() {
        let defaults = ChatPermissions::default();
        assert_eq!(
            initial_restriction(defaults, ChatMemberStatus::Member),
            defaults
        );
        assert_eq!(
            initial_restriction(
                defaults,
                ChatMemberStatus::Restricted {
                    is_member: true,
                    restricted_until_date: 0,
                    permissions: ChatPermissions::NONE,
                }
            ),
            ChatPermissions::NONE
        );
    }

    #[test]
    fn forever_is_zero_and_everything_else_is_a_deadline() {
        assert_eq!(RestrictionDuration::Forever.until(1_000, 5_000), 0);
        assert_eq!(RestrictionDuration::Hour.until(1_000, 0), 1_000 + 3_600);
        assert_eq!(RestrictionDuration::Week.until(0, 0), 604_800);
    }

    #[test]
    fn ownership_goes_only_to_someone_who_already_holds_everything() {
        let full = all_rights();
        assert!(can_transfer_ownership(
            &GROUP,
            false,
            ChatMemberStatus::OWNER,
            ChatMemberStatus::administrator(full),
            true
        ));
        // One right short.
        let short = ChatAdministratorRights {
            can_delete_messages: false,
            ..full
        };
        assert!(!can_transfer_ownership(
            &GROUP,
            false,
            ChatMemberStatus::OWNER,
            ChatMemberStatus::administrator(short),
            true
        ));
        // Anonymity is not a precondition.
        let not_anonymous = ChatAdministratorRights {
            is_anonymous: false,
            ..full
        };
        assert!(can_transfer_ownership(
            &GROUP,
            false,
            ChatMemberStatus::OWNER,
            ChatMemberStatus::administrator(not_anonymous),
            true
        ));
        // Not from an administrator, not to a bot, not in a basic group.
        assert!(!can_transfer_ownership(
            &GROUP,
            false,
            ChatMemberStatus::administrator(full),
            ChatMemberStatus::administrator(full),
            true
        ));
        assert!(!can_transfer_ownership(
            &GROUP,
            false,
            ChatMemberStatus::OWNER,
            ChatMemberStatus::administrator(full),
            false
        ));
        assert!(!can_transfer_ownership(
            &ChatKind::BasicGroup,
            false,
            ChatMemberStatus::OWNER,
            ChatMemberStatus::administrator(full),
            true
        ));
    }

    #[test]
    fn the_delete_dialogs_extras_need_a_supergroup_and_somebody_elses_messages() {
        let moderator = admin(ChatAdministratorRights {
            can_restrict_members: true,
            can_delete_messages: true,
            ..ChatAdministratorRights::default()
        });
        let extras = delete_extras(&GROUP, moderator, true, true);
        assert!(extras.delete_all && extras.ban && extras.report_spam);

        // Own messages: none of the three.
        assert_eq!(
            delete_extras(&GROUP, moderator, false, true),
            DeleteExtras::default()
        );
        // A channel and a basic group have no such requests.
        assert_eq!(
            delete_extras(&CHANNEL, moderator, true, true),
            DeleteExtras::default()
        );
        assert_eq!(
            delete_extras(&ChatKind::BasicGroup, moderator, true, true),
            DeleteExtras::default()
        );

        // An ordinary member may still report spam, and nothing else.
        let member = delete_extras(&GROUP, ChatMemberStatus::Member, true, true);
        assert!(member.report_spam);
        assert!(!member.ban && !member.delete_all);

        // A moderator who may ban but not delete gets the ban only.
        let restricted = admin(ChatAdministratorRights {
            can_restrict_members: true,
            ..ChatAdministratorRights::default()
        });
        let extras = delete_extras(&GROUP, restricted, true, false);
        assert!(extras.ban);
        assert!(!extras.delete_all && !extras.report_spam);
        // One who may delete but not ban is no moderator: neither.
        let deleter = admin(ChatAdministratorRights {
            can_delete_messages: true,
            ..ChatAdministratorRights::default()
        });
        assert_eq!(
            delete_extras(&GROUP, deleter, true, false),
            DeleteExtras::default()
        );
    }

    #[test]
    fn an_unfamiliar_slow_mode_is_kept_rather_than_redrawn_as_off() {
        assert_eq!(slow_mode_options(0), SLOW_MODE_DELAYS.to_vec());
        let options = slow_mode_options(45);
        assert!(options.contains(&45));
        assert!(options.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn the_moderator_only_lists_are_offered_only_to_moderators() {
        assert_eq!(
            MemberFilter::available(&GROUP, false),
            vec![MemberFilter::Recent, MemberFilter::Administrators]
        );
        assert_eq!(MemberFilter::available(&GROUP, true).len(), 4);
        assert_eq!(
            MemberFilter::available(&ChatKind::BasicGroup, true),
            vec![MemberFilter::Recent]
        );
    }

    #[test]
    fn a_basic_group_promotion_carries_a_right_so_tdlib_promotes() {
        // TDLib turns an administrator with no rights at all into a member.
        let status = promotion_status(
            &ChatKind::BasicGroup,
            false,
            ChatMemberStatus::Member,
            ChatAdministratorRights::default(),
            all_rights(),
        );
        let ChatMemberStatus::Administrator { rights, .. } = status else {
            panic!("a basic-group promotion must write an administrator, got {status:?}");
        };
        assert!(rights.can_manage_chat);
    }

    #[test]
    fn a_channel_administrator_keeps_the_right_to_manage_live_streams() {
        assert!(applicable_rights(&CHANNEL, false).contains(&AdminRight::ManageVideoChats));
        let held = ChatAdministratorRights {
            can_manage_chat: true,
            can_post_messages: true,
            can_manage_video_chats: true,
            ..ChatAdministratorRights::default()
        };
        let current = admin(held);
        let draft = initial_promotion_rights(&CHANNEL, false, current, all_rights());
        assert!(draft.can_manage_video_chats);
        let ChatMemberStatus::Administrator { rights, .. } =
            promotion_status(&CHANNEL, false, current, draft, all_rights())
        else {
            panic!("an administrator with rights stays one");
        };
        assert!(rights.can_manage_video_chats);
    }

    #[test]
    fn granting_nothing_leaves_a_non_administrator_as_they_were() {
        let restricted = ChatMemberStatus::Restricted {
            is_member: true,
            restricted_until_date: 0,
            permissions: ChatPermissions::NONE,
        };
        let banned = ChatMemberStatus::Banned {
            banned_until_date: 0,
        };
        for current in [
            restricted,
            banned,
            ChatMemberStatus::Left,
            ChatMemberStatus::Member,
        ] {
            assert_eq!(
                promotion_status(
                    &GROUP,
                    false,
                    current,
                    ChatAdministratorRights::default(),
                    all_rights()
                ),
                current
            );
        }
        // An administrator left with nothing is still demoted.
        let held = ChatAdministratorRights {
            can_manage_chat: true,
            can_delete_messages: true,
            ..ChatAdministratorRights::default()
        };
        assert_eq!(
            promotion_status(
                &GROUP,
                false,
                admin(held),
                ChatAdministratorRights::default(),
                all_rights()
            ),
            ChatMemberStatus::Member
        );
    }

    #[test]
    fn someone_who_left_is_neither_added_back_nor_removed() {
        let left = member_menu(&context(
            GROUP,
            ChatMemberStatus::OWNER,
            ChatMemberStatus::Left,
        ));
        let actions = MenuEntry::actions(&left);
        assert!(!actions.contains(&MemberAction::Reinstate));
        assert!(!actions.contains(&MemberAction::Remove));

        let banned = ChatMemberStatus::Banned {
            banned_until_date: 0,
        };
        let removed = member_menu(&context(GROUP, ChatMemberStatus::OWNER, banned));
        assert!(MenuEntry::actions(&removed).contains(&MemberAction::Reinstate));
    }
}
