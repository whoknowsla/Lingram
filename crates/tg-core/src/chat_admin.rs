//! Creating a group or channel, and editing one that exists.
//!
//! Ported from Unigram's `NewGroupViewModel`, `NewChannelViewModel`,
//! `SupergroupEditViewModel`, `SupergroupEditViewModelBase`,
//! `SupergroupEditTypeViewModel` and `SupergroupPermissionsViewModel`. The
//! rules — who may edit what, when a basic group has to become a supergroup,
//! what makes a username valid, and the order the writes go out in — live
//! here as pure functions so they are tested without TDLib and without GTK,
//! and so the surface cannot offer a control the server will refuse.
//!
//! Two of those rules are worth stating before the code:
//!
//! - **A basic group cannot hold everything a draft may ask for.** A username
//!   and a chat-history choice both exist only on a supergroup, so asking for
//!   either upgrades the chat first (`UpgradeBasicGroupChatToSupergroupChat`).
//!   Unigram does exactly this in both of its edit paths.
//! - **`setChatPermissions` replaces the whole object**, so a draft carries
//!   every flag and never a delta.

use crate::types::{ChatKind, ChatMemberStatus, ChatPermissions};

/// Telegram's username length bounds, from Unigram's `IsValidUsername`.
pub const USERNAME_MIN_LENGTH: usize = 5;
pub const USERNAME_MAX_LENGTH: usize = 32;

/// The longest chat title, in characters: "1-128 characters" in TDLib's
/// schema for `createNewBasicGroupChat`, `createNewSupergroupChat` and
/// `setChatTitle` (`ChatManager::MAX_TITLE_LENGTH`).
pub const TITLE_MAX_LENGTH: usize = 128;

/// Which of the two things the "new chat" flow is creating.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewChatKind {
    /// A group: everyone may post, and it starts as a basic group so it can
    /// be created with no members at all.
    Group,
    /// A group with topics: a forum, which only a supergroup can be, so it
    /// is created as one (`createNewSupergroupChat` with `is_forum` set).
    /// That request takes no members, so they are added once it exists.
    Forum,
    /// A channel: a broadcast supergroup, created with `is_channel` set.
    Channel,
}

impl NewChatKind {
    pub fn is_channel(self) -> bool {
        matches!(self, NewChatKind::Channel)
    }

    /// What the New Group window creates: a group with topics when that
    /// box is ticked, an ordinary group otherwise. A channel has no such
    /// choice.
    pub fn group(with_topics: bool) -> NewChatKind {
        if with_topics {
            NewChatKind::Forum
        } else {
            NewChatKind::Group
        }
    }
}

/// Why a draft cannot be created or saved yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleProblem {
    /// Unigram's `CanCreate => !string.IsNullOrWhiteSpace(Title)`.
    Empty,
    /// Longer than [`TITLE_MAX_LENGTH`]. TDLib does not refuse such a title:
    /// `clean_name` cuts it to the limit and saves the rest, so the chat
    /// would carry a name the user never typed and was never told about.
    TooLong,
}

/// Whether the title a new or edited chat was given is usable.
///
/// Counted in characters after trimming, as TDLib counts it (`clean_name`
/// trims, then truncates to that many code points), so a title in a
/// non-Latin script is not refused a quarter of the way in.
pub fn title_problem(title: &str) -> Option<TitleProblem> {
    let title = title.trim();
    if title.is_empty() {
        Some(TitleProblem::Empty)
    } else if title.chars().count() > TITLE_MAX_LENGTH {
        Some(TitleProblem::TooLong)
    } else {
        None
    }
}

/// Why a public link is not acceptable. Ordered as Unigram reports them, so
/// the first problem is always the one the user should hear about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsernameProblem {
    Empty,
    TooShort,
    TooLong,
    InvalidCharacter,
    /// The first character is a digit or an underscore.
    NotStartingWithLetter,
    EndsWithUnderscore,
    DoubleUnderscore,
}

/// Client-side link validation, run before TDLib is asked.
///
/// This is Unigram's `IsValidUsername` plus the ordering of `UpdateIsValid`:
/// the server call (`checkChatUsername`) costs a round trip and answers a
/// different question — whether the link is *free* — so it is only worth
/// making once the text could be a link at all. The shape rules are TDLib's
/// own `is_valid_username` (td/telegram/misc.cpp): a letter first, then
/// letters, digits and single underscores, never an underscore last. A name
/// that passes here and fails there would only be refused after a basic
/// group had already been upgraded for it.
pub fn username_problem(username: &str) -> Option<UsernameProblem> {
    if username.is_empty() {
        return Some(UsernameProblem::Empty);
    }
    let length = username.chars().count();
    if length < USERNAME_MIN_LENGTH {
        return Some(UsernameProblem::TooShort);
    }
    if length > USERNAME_MAX_LENGTH {
        return Some(UsernameProblem::TooLong);
    }
    if !username
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return Some(UsernameProblem::InvalidCharacter);
    }
    if !username.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return Some(UsernameProblem::NotStartingWithLetter);
    }
    if username.ends_with('_') {
        return Some(UsernameProblem::EndsWithUnderscore);
    }
    if username.contains("__") {
        return Some(UsernameProblem::DoubleUnderscore);
    }
    None
}

/// The answer TDLib's `checkChatUsername` gave, narrowed to what the surface
/// says out loud.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsernameAvailability {
    Available,
    Occupied,
    Invalid,
    /// This account already owns as many public chats as it may.
    PublicChatsTooMany,
    /// A username that can only be bought, which this client does not do.
    Purchasable,
    /// This account may not be in public supergroups at all. The link is
    /// fine; the account is the problem, so it must not be reported as a
    /// malformed link the user could fix by typing something else.
    PublicGroupsUnavailable,
    /// An answer this client does not know. Not called invalid: that would
    /// tell the user to fix a link that may be fine.
    Unrecognised,
}

impl UsernameAvailability {
    pub fn parse(type_name: &str) -> UsernameAvailability {
        match type_name {
            "checkChatUsernameResultOk" => UsernameAvailability::Available,
            "checkChatUsernameResultUsernameOccupied" => UsernameAvailability::Occupied,
            "checkChatUsernameResultPublicChatsTooMany" => UsernameAvailability::PublicChatsTooMany,
            "checkChatUsernameResultUsernamePurchasable" => UsernameAvailability::Purchasable,
            "checkChatUsernameResultPublicGroupsUnavailable" => {
                UsernameAvailability::PublicGroupsUnavailable
            }
            "checkChatUsernameResultUsernameInvalid" => UsernameAvailability::Invalid,
            _ => UsernameAvailability::Unrecognised,
        }
    }

    pub fn is_available(self) -> bool {
        matches!(self, UsernameAvailability::Available)
    }
}

/// A group or channel that was just created.
#[derive(Debug, Clone)]
pub struct CreatedChat {
    pub chat_id: crate::types::ChatId,
    /// People whose privacy settings refused the invitation. Unigram shows
    /// the same list rather than pretending they joined.
    pub failed_to_add: Vec<crate::types::UserId>,
    /// For a group with topics, whose members are added one request each
    /// after it exists: everyone who was not, with the reason, so the
    /// announcement can say why rather than blame their privacy for a full
    /// chat or a dropped connection.
    pub refused: Vec<(crate::types::UserId, crate::moderation::AddMemberRefusal)>,
    /// Why the description could not be set, when the chat itself was
    /// created. `createNewBasicGroupChat` has no room for one, so a group's
    /// description is a second request that can fail on its own — and a
    /// created chat must not be reported as a failure, nor a lost
    /// description as a success. Kept as TDLib's error, not its text, so a
    /// caller can still tell a refusal from a flood wait; it becomes words
    /// only where it is said.
    pub description_error: Option<crate::TdError>,
}

/// The server-owned state an edit surface is built from.
///
/// Read back from TDLib every time the surface opens and never cached: this
/// is somebody else's state, and another device can change it (the same rule
/// `settings.rs` follows for account settings).
#[derive(Debug, Clone, PartialEq)]
pub struct ChatEditState {
    pub kind: ChatKind,
    pub title: String,
    pub description: String,
    /// The username this surface may write — TDLib's
    /// `usernames.editable_username`, which is what `setSupergroupUsername`
    /// changes. It is **not** what makes a chat public: it can be non-empty
    /// while disabled, and empty while the chat is still reachable through a
    /// collectible username.
    pub username: String,
    /// `usernames.active_usernames`: the links the chat can actually be
    /// reached by. Unigram's `HasActiveUsername` reads exactly this, and so
    /// does everything here that asks whether a chat is public.
    pub active_usernames: Vec<String>,
    pub is_all_history_available: bool,
    pub sign_messages: bool,
    pub show_message_sender: bool,
    pub has_linked_chat: bool,
    pub has_protected_content: bool,
    pub join_to_send_messages: bool,
    pub join_by_request: bool,
    pub permissions: ChatPermissions,
    pub status: ChatMemberStatus,
    pub invite_link: String,
    pub member_count: i64,
    /// Seconds a non-administrator must wait between messages, 0 for off.
    /// Supergroups only; TDLib has no such setting for a channel or a basic
    /// group.
    pub slow_mode_delay: i64,
    pub has_aggressive_anti_spam_enabled: bool,
    /// `supergroupFullInfo.can_toggle_aggressive_anti_spam`. Telegram only
    /// offers the filter above a member threshold of its own choosing, so the
    /// switch is absent rather than present and refused.
    pub can_toggle_aggressive_anti_spam: bool,
    /// Whether this supergroup's messages live in topics.
    pub is_forum: bool,
}

impl ChatEditState {
    pub fn is_channel(&self) -> bool {
        self.kind.is_channel()
    }

    pub fn is_basic_group(&self) -> bool {
        matches!(self.kind, ChatKind::BasicGroup)
    }

    /// Unigram's `HasActiveUsername`: a chat with a live link is public, and
    /// several controls are hidden for exactly that reason.
    pub fn is_public(&self) -> bool {
        !self.active_usernames.is_empty()
    }

    /// Live links this surface cannot clear — collectible usernames, and any
    /// other active name that is not the editable one.
    ///
    /// Clearing the editable username does not make such a chat private, so
    /// the surface has to say so rather than let the user believe it did.
    pub fn other_active_usernames(&self) -> Vec<&str> {
        self.active_usernames
            .iter()
            .map(String::as_str)
            .filter(|name| !name.eq_ignore_ascii_case(&self.username))
            .collect()
    }
}

/// The three member rights the edit surface is gated on, ported from
/// Unigram's `CanChangeInfo`, `CanInviteUsers` and `CanRestrictMembers`
/// (`TdExtensions.cs`). A plain member falls back to the chat-wide default
/// permissions; an administrator to their own rights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EditRights {
    pub can_change_info: bool,
    pub can_invite_users: bool,
    pub can_restrict_members: bool,
}

pub fn edit_rights(permissions: ChatPermissions, status: ChatMemberStatus) -> EditRights {
    match status {
        ChatMemberStatus::Creator { .. } | ChatMemberStatus::Administrator { .. } => {
            let rights = status.rights();
            EditRights {
                can_change_info: rights.can_change_info,
                can_invite_users: rights.can_invite_users,
                can_restrict_members: rights.can_restrict_members,
            }
        }
        ChatMemberStatus::Member => EditRights {
            can_change_info: permissions.can_change_info,
            can_invite_users: permissions.can_invite_users,
            can_restrict_members: false,
        },
        ChatMemberStatus::Restricted {
            is_member: true,
            permissions: own,
            ..
        } => EditRights {
            can_change_info: own.can_change_info,
            can_invite_users: own.can_invite_users,
            can_restrict_members: false,
        },
        // Restricted and then gone is not in the chat at all, exactly like
        // `Left` (`permissions::send_rights` reads it the same way): the
        // permissions it still carries are what applies if they come back,
        // and offering the name or invite rows on them would only plan
        // writes the server refuses.
        ChatMemberStatus::Restricted {
            is_member: false, ..
        }
        | ChatMemberStatus::Left
        | ChatMemberStatus::Banned { .. } => EditRights::default(),
    }
}

/// Which parts of the edit surface exist for this chat and this user.
///
/// A section that is not offered is *absent*, not disabled: an unreachable
/// control still costs a tab stop and still has to be explained, and the one
/// user of this client navigates by tabbing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct EditSections {
    /// Title and description are writable.
    pub name: bool,
    /// The public/private page, with the link. Creator only, as in Unigram.
    pub chat_type: bool,
    /// Chat history for new members. Groups only, and never once the group is
    /// public — a public group's history is always visible.
    pub history: bool,
    /// The default member permissions. Groups only, and only with the right
    /// to restrict members.
    pub permissions: bool,
    /// Sign messages. Channels only.
    pub sign_messages: bool,
    /// The invite link, which a public chat does not need.
    pub invite_link: bool,
    /// Deleting the whole chat. Creator only.
    pub delete: bool,
    /// Slow mode and the aggressive anti-spam filter. Groups only, and with
    /// the same right the permissions page needs — both decide what ordinary
    /// members may do, which is what `can_restrict_members` means.
    pub moderation: bool,
    /// The Topics switch. Owner only — TDLib requires owner privileges — and
    /// never on a discussion group, which cannot become a forum.
    pub topics: bool,
    /// Converting a basic group into a supergroup on its own, rather than
    /// as the first step of a save that needs one. Owner only, as
    /// `upgradeBasicGroupChatToSupergroupChat` requires, and only for a basic
    /// group.
    pub upgrade: bool,
}

impl EditSections {
    /// Whether the edit surface has anything at all to show.
    ///
    /// The profile's Edit entry point is gated on this rather than on holding
    /// *some* right, because the two are not the same question: an
    /// administrator of a public channel whose only right is `can_invite_users`
    /// holds a right, and still every section is hidden — a public chat needs
    /// no invite-link row.
    pub fn any(self) -> bool {
        self.name
            || self.moderation
            || self.chat_type
            || self.history
            || self.permissions
            || self.sign_messages
            || self.invite_link
            || self.delete
            || self.topics
            || self.upgrade
    }
}

/// The facts the section decision is made from.
///
/// Separate from [`ChatEditState`] so the profile can ask the same question
/// from what a profile fetch already has, without pretending to hold a whole
/// edit state it never read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SectionFacts {
    pub kind: ChatKind,
    /// Unigram's `HasActiveUsername`, not "has an editable username".
    pub is_public: bool,
    pub has_linked_chat: bool,
    pub permissions: ChatPermissions,
    pub status: ChatMemberStatus,
}

/// Everything the surface may show, given the chat and the user's standing.
///
/// The basic-group column is deliberately not the supergroup one: Unigram
/// gates a basic group's type and history rows on being the creator alone,
/// because both of them are really "turn this into a supergroup".
pub fn edit_sections(state: &ChatEditState) -> EditSections {
    edit_sections_for(SectionFacts {
        kind: state.kind,
        is_public: state.is_public(),
        has_linked_chat: state.has_linked_chat,
        permissions: state.permissions,
        status: state.status,
    })
}

pub fn edit_sections_for(facts: SectionFacts) -> EditSections {
    let rights = edit_rights(facts.permissions, facts.status);
    let creator = facts.status.is_creator();

    // Every kind is named: a kind added later has to be given its sections
    // here, rather than silently inheriting a supergroup's — `delete` and
    // `permissions` included.
    match facts.kind {
        ChatKind::BasicGroup => EditSections {
            name: rights.can_change_info,
            chat_type: creator,
            history: creator,
            permissions: rights.can_restrict_members,
            sign_messages: false,
            invite_link: rights.can_invite_users,
            delete: creator,
            // Absent, not offered-and-ignored. A basic group holds neither
            // setting, and unlike the history and username rows these do not
            // *cause* the upgrade — so a control here would take a slow-mode
            // value, plan nothing, and report that nothing changed.
            moderation: false,
            // A basic group is not a supergroup, and Telegram does not offer
            // the conversion in one step.
            topics: false,
            upgrade: creator,
        },
        // A one-to-one chat has nothing this surface edits.
        ChatKind::Private { .. } | ChatKind::Secret { .. } => EditSections::default(),
        ChatKind::Supergroup { is_channel } => EditSections {
            name: rights.can_change_info,
            chat_type: creator,
            history: rights.can_change_info
                && !facts.is_public
                && !is_channel
                && !facts.has_linked_chat,
            permissions: !is_channel && rights.can_restrict_members,
            sign_messages: is_channel && rights.can_change_info,
            invite_link: rights.can_invite_users && !facts.is_public,
            delete: creator,
            moderation: !is_channel && rights.can_restrict_members,
            // Owner only, as TDLib requires, and never on a discussion group:
            // "Discussion supergroups can't be converted to forums".
            topics: !is_channel && creator && !facts.has_linked_chat,
            // Already one.
            upgrade: false,
        },
    }
}

/// One switch on the group permissions page.
///
/// A flat list rather than a nested one: Unigram groups the media rows under
/// a "Send Media" header, which is a visual affordance. A screen reader reads
/// one list, so the rows carry their own complete names and the order is the
/// only grouping left.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionFlag {
    SendBasicMessages,
    SendPhotos,
    SendVideos,
    SendOtherMessages,
    SendAudios,
    SendDocuments,
    SendVoiceNotes,
    SendVideoNotes,
    SendPolls,
    AddLinkPreviews,
    ReactToMessages,
    /// `can_edit_tag`: a member may set their own tag, the title shown
    /// beside their messages.
    EditTag,
    InviteUsers,
    PinMessages,
    ChangeInfo,
    /// `can_create_topics`. Means something only in a forum, and is offered
    /// only there ([`permission_flags`]).
    CreateTopics,
}

/// Every row of the permissions page, one per `ChatPermissions` field, in
/// Unigram's `SupergroupPermissionsPage` order with the member's own tag
/// after reactions and topics last.
///
/// The test `the_rows_cover_every_permission` keeps this list honest: a new
/// `ChatPermissions` field fails it until it is given a row. A row a chat
/// does not show ([`permission_flags`]) is not lost by a save either:
/// `setChatPermissions` replaces the whole object, and the draft starts as a
/// copy of the server's ([`ChatEditDraft::from_state`]), so it goes back
/// exactly as it came.
pub const PERMISSION_FLAGS: [PermissionFlag; 16] = [
    PermissionFlag::SendBasicMessages,
    PermissionFlag::SendPhotos,
    PermissionFlag::SendVideos,
    PermissionFlag::SendOtherMessages,
    PermissionFlag::SendAudios,
    PermissionFlag::SendDocuments,
    PermissionFlag::SendVoiceNotes,
    PermissionFlag::SendVideoNotes,
    PermissionFlag::SendPolls,
    PermissionFlag::AddLinkPreviews,
    PermissionFlag::ReactToMessages,
    PermissionFlag::EditTag,
    PermissionFlag::InviteUsers,
    PermissionFlag::PinMessages,
    PermissionFlag::ChangeInfo,
    PermissionFlag::CreateTopics,
];

/// The rows a chat's permissions page shows. Creating topics is a switch
/// only in a forum: anywhere else it would be a row that changes nothing the
/// members can do.
pub fn permission_flags(is_forum: bool) -> Vec<PermissionFlag> {
    PERMISSION_FLAGS
        .iter()
        .copied()
        .filter(|flag| is_forum || *flag != PermissionFlag::CreateTopics)
        .collect()
}

impl PermissionFlag {
    pub fn get(self, permissions: &ChatPermissions) -> bool {
        match self {
            PermissionFlag::SendBasicMessages => permissions.can_send_basic_messages,
            PermissionFlag::SendPhotos => permissions.can_send_photos,
            PermissionFlag::SendVideos => permissions.can_send_videos,
            PermissionFlag::SendOtherMessages => permissions.can_send_other_messages,
            PermissionFlag::SendAudios => permissions.can_send_audios,
            PermissionFlag::SendDocuments => permissions.can_send_documents,
            PermissionFlag::SendVoiceNotes => permissions.can_send_voice_notes,
            PermissionFlag::SendVideoNotes => permissions.can_send_video_notes,
            PermissionFlag::SendPolls => permissions.can_send_polls,
            PermissionFlag::AddLinkPreviews => permissions.can_add_link_previews,
            PermissionFlag::ReactToMessages => permissions.can_react_to_messages,
            PermissionFlag::EditTag => permissions.can_edit_tag,
            PermissionFlag::InviteUsers => permissions.can_invite_users,
            PermissionFlag::PinMessages => permissions.can_pin_messages,
            PermissionFlag::ChangeInfo => permissions.can_change_info,
            PermissionFlag::CreateTopics => permissions.can_create_topics,
        }
    }

    pub fn set(self, permissions: &mut ChatPermissions, value: bool) {
        match self {
            PermissionFlag::SendBasicMessages => permissions.can_send_basic_messages = value,
            PermissionFlag::SendPhotos => permissions.can_send_photos = value,
            PermissionFlag::SendVideos => permissions.can_send_videos = value,
            PermissionFlag::SendOtherMessages => permissions.can_send_other_messages = value,
            PermissionFlag::SendAudios => permissions.can_send_audios = value,
            PermissionFlag::SendDocuments => permissions.can_send_documents = value,
            PermissionFlag::SendVoiceNotes => permissions.can_send_voice_notes = value,
            PermissionFlag::SendVideoNotes => permissions.can_send_video_notes = value,
            PermissionFlag::SendPolls => permissions.can_send_polls = value,
            PermissionFlag::AddLinkPreviews => permissions.can_add_link_previews = value,
            PermissionFlag::ReactToMessages => permissions.can_react_to_messages = value,
            PermissionFlag::EditTag => permissions.can_edit_tag = value,
            PermissionFlag::InviteUsers => permissions.can_invite_users = value,
            PermissionFlag::PinMessages => permissions.can_pin_messages = value,
            PermissionFlag::ChangeInfo => permissions.can_change_info = value,
            PermissionFlag::CreateTopics => permissions.can_create_topics = value,
        }
    }
}

/// How many of the switches a chat shows are on, for the "3/15" summary
/// Unigram shows on the row that opens the page.
pub fn granted_permission_count(permissions: &ChatPermissions, is_forum: bool) -> usize {
    permission_flags(is_forum)
        .iter()
        .filter(|flag| flag.get(permissions))
        .count()
}

/// What the user asked the chat to become.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatEditDraft {
    pub title: String,
    pub description: String,
    /// Empty means private. A non-empty link on a basic group forces an
    /// upgrade first.
    pub username: String,
    pub is_all_history_available: bool,
    pub sign_messages: bool,
    pub show_message_sender: bool,
    pub has_protected_content: bool,
    pub permissions: ChatPermissions,
    pub slow_mode_delay: i64,
    pub has_aggressive_anti_spam_enabled: bool,
    pub is_forum: bool,
}

impl ChatEditDraft {
    /// The draft that changes nothing.
    pub fn from_state(state: &ChatEditState) -> ChatEditDraft {
        ChatEditDraft {
            title: state.title.clone(),
            description: state.description.clone(),
            username: state.username.clone(),
            is_all_history_available: state.is_all_history_available,
            sign_messages: state.sign_messages,
            show_message_sender: state.show_message_sender,
            has_protected_content: state.has_protected_content,
            permissions: state.permissions,
            slow_mode_delay: state.slow_mode_delay,
            has_aggressive_anti_spam_enabled: state.has_aggressive_anti_spam_enabled,
            is_forum: state.is_forum,
        }
    }
}

/// One TDLib write the plan calls for, in the order it must be made.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatEditChange {
    Title(String),
    Description(String),
    Permissions(ChatPermissions),
    /// `upgradeBasicGroupChatToSupergroupChat`. Everything after this point
    /// refers to the *new* chat, so the caller has to re-resolve the chat id
    /// before continuing.
    UpgradeToSupergroup,
    AllHistoryAvailable(bool),
    Username(String),
    SignMessages {
        sign_messages: bool,
        show_message_sender: bool,
    },
    ProtectedContent(bool),
    SlowModeDelay(i64),
    AggressiveAntiSpam(bool),
    /// Turns the supergroup into a forum, or back. Placed last in the plan
    /// because it changes what every other setting *means* — a forum's
    /// messages live in topics — and a failure here should not have taken the
    /// rest of the save with it.
    IsForum(bool),
}

/// The ordered writes that turn `state` into `draft`.
///
/// The order is Unigram's, and it matters twice: the upgrade has to come
/// before anything only a supergroup can hold, and the title has to come
/// first so a failure later still leaves the rename the user could see.
/// Nothing that did not change is written — every request here is visible to
/// the other members, and a no-op `setChatTitle` is still a service message.
pub fn plan(state: &ChatEditState, draft: &ChatEditDraft) -> Vec<ChatEditChange> {
    let sections = edit_sections(state);
    let mut changes = Vec::new();

    // Both sides trimmed: a server value with a trailing newline, left as
    // it was, is not a change the user made.
    let title = draft.title.trim();
    if sections.name && !title.is_empty() && title != state.title.trim() {
        changes.push(ChatEditChange::Title(title.to_owned()));
    }
    let description = draft.description.trim();
    if sections.name && description != state.description.trim() {
        changes.push(ChatEditChange::Description(description.to_owned()));
    }
    if sections.permissions && draft.permissions != state.permissions {
        changes.push(ChatEditChange::Permissions(draft.permissions));
    }

    // A malformed link is never written, and above all never upgrades a
    // basic group for a write that is bound to be refused; the surface says
    // what is wrong with it before saving. Clearing the link is always fine.
    // Both sides trimmed, as the title is: this flag is what upgrades a basic
    // group, and stray whitespace on the server's copy must not read as a
    // change. Case is compared exactly — a link whose capitals changed is a
    // real edit, and Telegram keeps the capitals it is given.
    let username = draft.username.trim().to_owned();
    let wants_username = sections.chat_type
        && username != state.username.trim()
        && (username.is_empty() || username_problem(&username).is_none());
    let wants_history =
        sections.history && draft.is_all_history_available != state.is_all_history_available;

    // A basic group holds neither a username nor a history-visibility
    // choice, so either one means becoming a supergroup first.
    let upgrading =
        state.is_basic_group() && ((wants_username && !username.is_empty()) || wants_history);
    if upgrading {
        changes.push(ChatEditChange::UpgradeToSupergroup);
    }

    if wants_history {
        changes.push(ChatEditChange::AllHistoryAvailable(
            draft.is_all_history_available,
        ));
    }
    if wants_username && (!state.is_basic_group() || upgrading) {
        changes.push(ChatEditChange::Username(username));
    }
    // TDLib refuses a signature author without the signature, so the pair is
    // normalised first and compared as it would be written.
    let show_message_sender = draft.show_message_sender && draft.sign_messages;
    if sections.sign_messages
        && (draft.sign_messages != state.sign_messages
            || show_message_sender != state.show_message_sender)
    {
        changes.push(ChatEditChange::SignMessages {
            sign_messages: draft.sign_messages,
            show_message_sender,
        });
    }
    if sections.chat_type && draft.has_protected_content != state.has_protected_content {
        changes.push(ChatEditChange::ProtectedContent(
            draft.has_protected_content,
        ));
    }
    // Supergroup settings, and `sections.moderation` is already false for a
    // basic group, so there is no case here where the write would be planned
    // against a chat that cannot hold it.
    if sections.moderation && draft.slow_mode_delay != state.slow_mode_delay {
        changes.push(ChatEditChange::SlowModeDelay(draft.slow_mode_delay));
    }
    if sections.moderation
        && state.can_toggle_aggressive_anti_spam
        && draft.has_aggressive_anti_spam_enabled != state.has_aggressive_anti_spam_enabled
    {
        changes.push(ChatEditChange::AggressiveAntiSpam(
            draft.has_aggressive_anti_spam_enabled,
        ));
    }
    // Last, deliberately: turning topics on changes what every other setting
    // *means* — the chat's messages stop being one history — and a failure
    // here should not have taken the rest of the save with it.
    if sections.topics && draft.is_forum != state.is_forum {
        changes.push(ChatEditChange::IsForum(draft.is_forum));
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::ChatAdministratorRights;

    fn supergroup(is_channel: bool) -> ChatEditState {
        ChatEditState {
            kind: ChatKind::Supergroup { is_channel },
            title: "Team".into(),
            description: String::new(),
            username: String::new(),
            active_usernames: Vec::new(),
            is_all_history_available: true,
            sign_messages: false,
            show_message_sender: false,
            has_linked_chat: false,
            has_protected_content: false,
            join_to_send_messages: false,
            join_by_request: false,
            permissions: ChatPermissions::default(),
            status: ChatMemberStatus::OWNER,
            invite_link: String::new(),
            member_count: 3,
            slow_mode_delay: 0,
            has_aggressive_anti_spam_enabled: false,
            can_toggle_aggressive_anti_spam: true,
            is_forum: false,
        }
    }

    #[test]
    fn username_rules_match_unigram() {
        assert_eq!(username_problem(""), Some(UsernameProblem::Empty));
        assert_eq!(username_problem("abc"), Some(UsernameProblem::TooShort));
        assert_eq!(
            username_problem(&"a".repeat(33)),
            Some(UsernameProblem::TooLong)
        );
        assert_eq!(
            username_problem("1abcd"),
            Some(UsernameProblem::NotStartingWithLetter)
        );
        assert_eq!(
            username_problem("ab-cd"),
            Some(UsernameProblem::InvalidCharacter)
        );
        assert_eq!(username_problem("lingram_test"), None);
        assert_eq!(username_problem("a1_bcd"), None);
    }

    /// TDLib's `is_valid_username` refuses these too; passing them here
    /// would only have them refused after the save had started.
    #[test]
    fn username_shape_matches_tdlib() {
        assert_eq!(
            username_problem("_abcde"),
            Some(UsernameProblem::NotStartingWithLetter)
        );
        assert_eq!(
            username_problem("abcde_"),
            Some(UsernameProblem::EndsWithUnderscore)
        );
        assert_eq!(
            username_problem("ab__cde"),
            Some(UsernameProblem::DoubleUnderscore)
        );
        assert_eq!(
            username_problem("éabcde"),
            Some(UsernameProblem::InvalidCharacter)
        );
    }

    #[test]
    fn an_unknown_availability_answer_is_not_called_invalid() {
        assert_eq!(
            UsernameAvailability::parse("checkChatUsernameResultUsernameInvalid"),
            UsernameAvailability::Invalid
        );
        assert_eq!(
            UsernameAvailability::parse("checkChatUsernameResultSomethingNew"),
            UsernameAvailability::Unrecognised
        );
        assert!(!UsernameAvailability::Unrecognised.is_available());
    }

    /// A malformed link must not upgrade a basic group: the upgrade cannot
    /// be undone, and the link write after it would be refused.
    #[test]
    fn a_malformed_link_plans_no_upgrade_and_no_write() {
        let mut state = supergroup(false);
        state.kind = ChatKind::BasicGroup;
        state.is_all_history_available = false;
        for username in ["ab", "a-b-c-d", "1abcd", "abcde_"] {
            let mut draft = ChatEditDraft::from_state(&state);
            draft.username = username.into();
            assert!(plan(&state, &draft).is_empty(), "{username}");
        }
    }

    /// Server values with surrounding whitespace, left untouched, are not
    /// rewritten (a no-op `setChatTitle` is still a service message).
    #[test]
    fn untouched_whitespace_from_the_server_is_not_a_change() {
        let mut state = supergroup(false);
        state.title = "Team ".into();
        state.description = "About us\n".into();
        assert!(plan(&state, &ChatEditDraft::from_state(&state)).is_empty());
    }

    /// Without the signature the author line is off whatever the draft says,
    /// so changing only that switch writes nothing.
    #[test]
    fn the_author_switch_alone_changes_nothing_without_the_signature() {
        let state = supergroup(true);
        let mut draft = ChatEditDraft::from_state(&state);
        draft.show_message_sender = true;
        assert!(plan(&state, &draft).is_empty());
    }

    /// A member with no rights sees no editing surface at all, and a
    /// restricted member is held to their own permissions, not the chat's.
    #[test]
    fn rights_fall_back_to_the_chat_default_only_for_plain_members() {
        let mut permissions = ChatPermissions::NONE;
        permissions.can_change_info = true;
        assert_eq!(
            edit_rights(permissions, ChatMemberStatus::Member),
            EditRights {
                can_change_info: true,
                can_invite_users: false,
                can_restrict_members: false,
            }
        );
        assert_eq!(
            edit_rights(
                permissions,
                ChatMemberStatus::Restricted {
                    is_member: true,
                    restricted_until_date: 0,
                    permissions: ChatPermissions::NONE,
                }
            ),
            EditRights::default()
        );
        assert_eq!(
            edit_rights(ChatPermissions::NONE, ChatMemberStatus::Left),
            EditRights::default()
        );
    }

    /// The history row is what a public group must not offer: everyone can
    /// already read a public group, so a control claiming otherwise lies.
    #[test]
    fn a_public_group_offers_no_history_choice_and_no_invite_link() {
        let mut state = supergroup(false);
        assert!(edit_sections(&state).history);
        assert!(edit_sections(&state).invite_link);
        state.username = "lingram_test".into();
        state.active_usernames = vec!["lingram_test".into()];
        assert!(!edit_sections(&state).history);
        assert!(!edit_sections(&state).invite_link);
    }

    #[test]
    fn a_channel_signs_messages_and_has_no_member_permissions() {
        let sections = edit_sections(&supergroup(true));
        assert!(sections.sign_messages);
        assert!(!sections.permissions);
        let sections = edit_sections(&supergroup(false));
        assert!(!sections.sign_messages);
        assert!(sections.permissions);
    }

    /// Everything a basic group cannot hold has to upgrade it first, and the
    /// upgrade has to be planned *before* the write that needs it.
    #[test]
    fn a_basic_group_is_upgraded_before_a_username_is_set() {
        let mut state = supergroup(false);
        state.kind = ChatKind::BasicGroup;
        // A basic group is reported the way Unigram displays one: history is
        // hidden until the upgrade makes the choice real.
        state.is_all_history_available = false;
        let mut draft = ChatEditDraft::from_state(&state);
        draft.username = "lingram_test".into();
        let changes = plan(&state, &draft);
        assert_eq!(
            changes,
            vec![
                ChatEditChange::UpgradeToSupergroup,
                ChatEditChange::Username("lingram_test".into()),
            ]
        );
    }

    /// The New Group window's check box chooses a forum; a channel is never
    /// one.
    #[test]
    fn a_group_with_topics_is_created_as_a_forum() {
        assert_eq!(NewChatKind::group(true), NewChatKind::Forum);
        assert_eq!(NewChatKind::group(false), NewChatKind::Group);
        assert!(!NewChatKind::Forum.is_channel());
    }

    /// Converting on its own is the owner's, and only a basic group has
    /// anything to convert.
    #[test]
    fn only_a_basic_groups_owner_is_offered_the_conversion() {
        let mut state = supergroup(false);
        assert!(!edit_sections(&state).upgrade);
        state.kind = ChatKind::BasicGroup;
        assert!(edit_sections(&state).upgrade);
        state.status = ChatMemberStatus::administrator(ChatAdministratorRights {
            can_change_info: true,
            can_restrict_members: true,
            can_invite_users: true,
            ..ChatAdministratorRights::default()
        });
        assert!(!edit_sections(&state).upgrade);
        assert!(!edit_sections(&supergroup(true)).upgrade);
        // Asking for it plans nothing of its own: a conversion is a separate
        // request, never part of a save that did not need it.
        let mut owner = supergroup(false);
        owner.kind = ChatKind::BasicGroup;
        assert!(plan(&owner, &ChatEditDraft::from_state(&owner)).is_empty());
    }

    /// A live collectible username keeps a chat public even with no editable
    /// one, and an editable username that is not active does not make it
    /// public. Conflating the two hid the history row on private chats and
    /// showed it on public ones.
    #[test]
    fn public_means_an_active_username_not_an_editable_one() {
        let mut state = supergroup(false);
        state.username = "disabled_name".into();
        assert!(!state.is_public());
        assert!(edit_sections(&state).history);

        state.username = String::new();
        state.active_usernames = vec!["collectible".into()];
        assert!(state.is_public());
        assert!(!edit_sections(&state).history);
        assert_eq!(state.other_active_usernames(), vec!["collectible"]);
    }

    /// Holding a right is not the same as having something to change: the
    /// Edit entry point is gated on the sections, not on the rights.
    #[test]
    fn rights_without_a_visible_section_offer_no_editing() {
        let facts = SectionFacts {
            kind: ChatKind::Supergroup { is_channel: true },
            is_public: true,
            has_linked_chat: false,
            permissions: ChatPermissions::NONE,
            status: ChatMemberStatus::administrator(ChatAdministratorRights {
                can_invite_users: true,
                ..ChatAdministratorRights::default()
            }),
        };
        assert!(edit_rights(facts.permissions, facts.status).can_invite_users);
        assert!(!edit_sections_for(facts).any());

        // The same administrator on a *private* channel has the invite link.
        assert!(edit_sections_for(SectionFacts {
            is_public: false,
            ..facts
        })
        .any());
    }

    /// `setChatPermissions` replaces the whole object, so a flag the page
    /// does not show still has to survive a change to one it does. Sending
    /// the default for `can_edit_tag` would quietly revoke it.
    #[test]
    fn a_permission_the_page_does_not_show_survives_a_save() {
        // Not a forum, so the topics row is not on the page.
        let mut state = supergroup(false);
        state.permissions = ChatPermissions {
            can_create_topics: true,
            ..ChatPermissions::NONE
        };
        let mut draft = ChatEditDraft::from_state(&state);
        PermissionFlag::SendPolls.set(&mut draft.permissions, true);

        let changes = plan(&state, &draft);
        let [ChatEditChange::Permissions(written)] = changes.as_slice() else {
            panic!("expected exactly one permissions write, got {changes:?}");
        };
        assert!(written.can_send_polls);
        assert!(written.can_create_topics);
        // And a flag the page *does* show keeps the answer it was given.
        assert!(!written.can_send_basic_messages);
    }

    #[test]
    fn nothing_unchanged_is_written() {
        let state = supergroup(false);
        assert!(plan(&state, &ChatEditDraft::from_state(&state)).is_empty());
    }

    /// A blank title is not a rename: Unigram's Create button is disabled on
    /// one, and the edit path must not send it either.
    #[test]
    fn a_blank_title_is_never_written() {
        let state = supergroup(false);
        let mut draft = ChatEditDraft::from_state(&state);
        draft.title = "   ".into();
        assert!(plan(&state, &draft).is_empty());
        assert_eq!(title_problem("   "), Some(TitleProblem::Empty));
    }

    /// TDLib cuts a longer title to 128 characters and saves the rest, so
    /// one over the limit is a problem to report, not a title to send.
    /// Counted in characters after trimming, as TDLib counts it.
    #[test]
    fn a_title_past_the_limit_is_a_problem_not_a_truncation() {
        assert_eq!(title_problem(&"a".repeat(TITLE_MAX_LENGTH)), None);
        assert_eq!(
            title_problem(&"a".repeat(TITLE_MAX_LENGTH + 1)),
            Some(TitleProblem::TooLong)
        );
        assert_eq!(title_problem(&"é".repeat(TITLE_MAX_LENGTH)), None);
        assert_eq!(
            title_problem(&format!("  {}  ", "a".repeat(TITLE_MAX_LENGTH))),
            None
        );
    }

    /// Stray whitespace on the server's copy of the link is not a change:
    /// it would write the link again, and on a basic group upgrade it.
    #[test]
    fn untouched_whitespace_around_the_link_is_not_a_change() {
        let mut state = supergroup(false);
        state.username = "lingram_test ".into();
        state.active_usernames = vec!["lingram_test".into()];
        assert!(plan(&state, &ChatEditDraft::from_state(&state)).is_empty());

        // A changed capital is a real edit, and is written.
        let mut draft = ChatEditDraft::from_state(&state);
        draft.username = "Lingram_test".into();
        assert_eq!(
            plan(&state, &draft),
            vec![ChatEditChange::Username("Lingram_test".into())]
        );
    }

    /// Restricted and then gone is outside the chat, like `Left`: the
    /// permissions it still carries are not rights to edit with.
    #[test]
    fn a_restricted_user_who_left_has_no_edit_rights() {
        let mut own = ChatPermissions::NONE;
        own.can_change_info = true;
        own.can_invite_users = true;
        let restricted = |is_member| ChatMemberStatus::Restricted {
            is_member,
            restricted_until_date: 0,
            permissions: own,
        };
        assert_eq!(
            edit_rights(ChatPermissions::default(), restricted(true)),
            EditRights {
                can_change_info: true,
                can_invite_users: true,
                can_restrict_members: false,
            }
        );
        assert_eq!(
            edit_rights(ChatPermissions::default(), restricted(false)),
            EditRights::default()
        );
        assert!(!edit_sections_for(SectionFacts {
            kind: ChatKind::Supergroup { is_channel: false },
            is_public: false,
            has_linked_chat: false,
            permissions: ChatPermissions::default(),
            status: restricted(false),
        })
        .any());
    }

    /// Every row is one `ChatPermissions` field, no field has two rows, and
    /// every field has one. A field added to `ChatPermissions` fails this
    /// until it is given a row.
    #[test]
    fn the_rows_cover_every_permission() {
        let mut covered = ChatPermissions::NONE;
        for (index, flag) in PERMISSION_FLAGS.iter().enumerate() {
            assert!(
                !PERMISSION_FLAGS[..index].contains(flag),
                "{flag:?} is listed twice"
            );
            let before = covered;
            flag.set(&mut covered, true);
            assert_ne!(covered, before, "{flag:?} shares a field with another row");
            assert!(flag.get(&covered));
        }
        assert_eq!(covered, ChatPermissions::ALL);
        assert_eq!(granted_permission_count(&ChatPermissions::ALL, true), 16);
        // Outside a forum the topics row is not shown, and not counted.
        assert_eq!(granted_permission_count(&ChatPermissions::ALL, false), 15);
        assert!(!permission_flags(false).contains(&PermissionFlag::CreateTopics));
        assert!(permission_flags(false).contains(&PermissionFlag::EditTag));
        assert_eq!(permission_flags(true), PERMISSION_FLAGS.to_vec());
    }

    /// A section the user cannot reach must not be written either: the plan
    /// is the only thing between a stale draft and a rejected request.
    #[test]
    fn a_member_without_rights_writes_nothing() {
        let mut state = supergroup(false);
        state.status = ChatMemberStatus::Member;
        state.permissions = ChatPermissions::NONE;
        let mut draft = ChatEditDraft::from_state(&state);
        draft.title = "Renamed".into();
        draft.description = "New".into();
        draft.permissions = ChatPermissions::default();
        assert!(plan(&state, &draft).is_empty());
    }

    /// Turning the signature off has to take the author line with it, or
    /// TDLib is asked for a state it does not have.
    #[test]
    fn a_message_sender_cannot_outlive_the_signature() {
        let mut state = supergroup(true);
        state.sign_messages = true;
        state.show_message_sender = true;
        let mut draft = ChatEditDraft::from_state(&state);
        draft.sign_messages = false;
        assert_eq!(
            plan(&state, &draft),
            vec![ChatEditChange::SignMessages {
                sign_messages: false,
                show_message_sender: false,
            }]
        );
    }
}

#[cfg(test)]
mod moderation_section_tests {
    use super::*;
    use crate::types::ChatAdministratorRights;

    fn group() -> ChatEditState {
        ChatEditState {
            kind: ChatKind::Supergroup { is_channel: false },
            title: "Team".into(),
            description: String::new(),
            username: String::new(),
            active_usernames: Vec::new(),
            is_all_history_available: true,
            sign_messages: false,
            show_message_sender: false,
            has_linked_chat: false,
            has_protected_content: false,
            join_to_send_messages: false,
            join_by_request: false,
            permissions: ChatPermissions::default(),
            status: ChatMemberStatus::OWNER,
            invite_link: String::new(),
            member_count: 20,
            slow_mode_delay: 0,
            has_aggressive_anti_spam_enabled: false,
            can_toggle_aggressive_anti_spam: true,
            is_forum: false,
        }
    }

    #[test]
    fn topics_are_the_owners_choice_and_never_a_discussion_groups() {
        let state = group();
        assert!(edit_sections(&state).topics);

        let mut discussion = group();
        discussion.has_linked_chat = true;
        // "Discussion supergroups can't be converted to forums."
        assert!(!edit_sections(&discussion).topics);

        let mut channel = group();
        channel.kind = ChatKind::Supergroup { is_channel: true };
        assert!(!edit_sections(&channel).topics);

        let mut admin = group();
        admin.status = ChatMemberStatus::administrator(ChatAdministratorRights {
            can_change_info: true,
            can_restrict_members: true,
            ..ChatAdministratorRights::default()
        });
        // TDLib requires owner privileges, so an administrator gets no switch.
        assert!(!edit_sections(&admin).topics);
    }

    #[test]
    fn turning_topics_on_is_planned_last() {
        let state = group();
        let mut draft = ChatEditDraft::from_state(&state);
        draft.title = "Renamed".into();
        draft.slow_mode_delay = 30;
        draft.is_forum = true;
        let changes = plan(&state, &draft);
        assert_eq!(changes.last(), Some(&ChatEditChange::IsForum(true)));
        assert!(changes.contains(&ChatEditChange::SlowModeDelay(30)));
        assert!(changes.contains(&ChatEditChange::Title("Renamed".into())));
    }

    #[test]
    fn slow_mode_and_anti_spam_belong_to_groups_and_to_moderators() {
        assert!(edit_sections(&group()).moderation);

        let mut channel = group();
        channel.kind = ChatKind::Supergroup { is_channel: true };
        // A channel has no slow mode: only members post in a group.
        assert!(!edit_sections(&channel).moderation);

        let mut plain = group();
        plain.status = ChatMemberStatus::administrator(ChatAdministratorRights {
            can_change_info: true,
            ..ChatAdministratorRights::default()
        });
        assert!(!edit_sections(&plain).moderation);
    }

    #[test]
    fn only_changed_moderation_settings_are_written() {
        let state = group();
        let mut draft = ChatEditDraft::from_state(&state);
        assert!(plan(&state, &draft).is_empty());

        draft.slow_mode_delay = 30;
        assert_eq!(
            plan(&state, &draft),
            vec![ChatEditChange::SlowModeDelay(30)]
        );

        draft.has_aggressive_anti_spam_enabled = true;
        assert_eq!(
            plan(&state, &draft),
            vec![
                ChatEditChange::SlowModeDelay(30),
                ChatEditChange::AggressiveAntiSpam(true),
            ]
        );
    }

    #[test]
    fn the_anti_spam_switch_is_not_written_where_telegram_refuses_it() {
        let mut state = group();
        state.can_toggle_aggressive_anti_spam = false;
        let mut draft = ChatEditDraft::from_state(&state);
        draft.has_aggressive_anti_spam_enabled = true;
        assert!(plan(&state, &draft).is_empty());
    }

    #[test]
    fn a_basic_group_is_offered_neither_setting_at_all() {
        // Unlike the history and username rows, neither of these *causes*
        // the upgrade — so offering them here would take a slow-mode value,
        // plan nothing, and report that nothing changed. Absent is the
        // honest answer.
        let mut state = group();
        state.kind = ChatKind::BasicGroup;
        assert!(!edit_sections(&state).moderation);

        let mut draft = ChatEditDraft::from_state(&state);
        draft.slow_mode_delay = 60;
        assert!(plan(&state, &draft).is_empty());
    }
}
