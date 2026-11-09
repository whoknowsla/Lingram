//! Forum topics: what a topic list shows, and who may do what to a topic.
//!
//! A forum is a supergroup whose messages live in topics rather than in one
//! history. TDLib models that as a scope on almost every request the
//! conversation already makes — history, drafts, search, reads and every send
//! kind — which is why the topic is `MessageTopic::Forum` beside the
//! discussion-thread kind the comments feature added, and not a second
//! parallel path. **A request that drops the scope acts on the whole forum**,
//! which is the same failure comments were built to avoid.
//!
//! Two rules here are Telegram's rather than this client's, and both are easy
//! to break:
//!
//! - **The General topic is not an ordinary topic.** It cannot be deleted, it
//!   is the only one that can be *hidden*, and hiding it is a separate TDLib
//!   request (`toggleGeneralForumTopicIsHidden`) that takes no topic id.
//! - **A topic's creator may manage their own topic** without
//!   `can_manage_topics`. The schema says so on `editForumTopic` and
//!   `toggleForumTopicIsClosed` — "unless the user is creator of the topic" —
//!   so a member who opened a topic can still close or rename it.

use crate::actions::MenuEntry;
use crate::types::{ChatKind, ChatMemberStatus, ForumTopic, MessageSender, UserId};
use tg_i18n::t;

/// TDLib's cap on a topic name.
pub const MAX_TOPIC_NAME: usize = 128;

/// Telegram's six topic colours, in the order the picker offers them. TDLib
/// refuses anything else outright (`createForumTopic`'s own documentation
/// lists them), so this is a fixed list rather than a colour field.
pub const TOPIC_COLORS: [i64; 6] = [
    0x6F_B9F0, 0xFF_D67E, 0xCB_86DB, 0x8E_EE98, 0xFF_93B2, 0xFB_6F5F,
];

/// Whether this chat is a forum whose topic list should be shown.
///
/// `view_as_topics` alone is not the answer, and reading it that way hides a
/// whole class of forum. TDLib computes it as
/// `!view_as_messages && is_forum && !is_forum_tabs`
/// (`MessagesManager.cpp:29674`), so a forum that presents its topics as
/// *tabs* reports `view_as_topics == false` — and treating that as "read it
/// flat" would leave every topic but one unreachable. Tabs and a list are two
/// presentations of the same thing, and this client renders a list either way.
pub fn shows_topics(
    kind: &ChatKind,
    is_forum: bool,
    has_forum_tabs: bool,
    view_as_topics: bool,
) -> bool {
    matches!(kind, ChatKind::Supergroup { is_channel: false })
        && is_forum
        && (view_as_topics || has_forum_tabs)
}

/// Whether this account may create topics here.
///
/// TDLib gates creation on the `can_manage_topics` administrator right, and
/// on the chat's `can_create_topics` default permission for ordinary members
/// — which is why the chat permission is a parameter rather than an
/// assumption. An administrator is never held below the members: TDLib adds
/// the chat's default `can_create_topics` to an administrator's own rights
/// (`DialogParticipantStatus::apply_restrictions`), so promoting someone must
/// not take away a Create they had as a member.
pub fn can_create_topic(status: ChatMemberStatus, members_can_create_topics: bool) -> bool {
    match status {
        ChatMemberStatus::Creator { .. } => true,
        ChatMemberStatus::Administrator { rights, .. } => {
            rights.can_manage_topics || members_can_create_topics
        }
        // A restricted member carries their *own* permissions — that is what
        // restricting them means — so the chat's default says nothing about
        // them, and `createForumTopic` would refuse.
        ChatMemberStatus::Restricted {
            is_member,
            permissions,
            ..
        } => is_member && permissions.can_create_topics,
        // Somebody who is not in the chat cannot open a topic in it, whatever
        // the chat allows its members.
        ChatMemberStatus::Left | ChatMemberStatus::Banned { .. } => false,
        ChatMemberStatus::Member => members_can_create_topics,
    }
}

/// What a topic's context menu may offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopicAction {
    Open,
    /// Rename it, or change its icon.
    Edit,
    Pin,
    Unpin,
    Close,
    Reopen,
    /// General only, and administrator only.
    Hide,
    Unhide,
    Mute,
    Unmute,
    MarkRead,
    Delete,
}

impl TopicAction {
    pub fn id(self) -> &'static str {
        match self {
            TopicAction::Open => "topic-open",
            TopicAction::Edit => "topic-edit",
            TopicAction::Pin => "topic-pin",
            TopicAction::Unpin => "topic-unpin",
            TopicAction::Close => "topic-close",
            TopicAction::Reopen => "topic-reopen",
            TopicAction::Hide => "topic-hide",
            TopicAction::Unhide => "topic-unhide",
            TopicAction::Mute => "topic-mute",
            TopicAction::Unmute => "topic-unmute",
            TopicAction::MarkRead => "topic-mark-read",
            TopicAction::Delete => "topic-delete",
        }
    }

    pub fn label(self) -> String {
        match self {
            TopicAction::Open => t!("core-topic-open"),
            TopicAction::Edit => t!("core-topic-edit"),
            TopicAction::Pin => t!("core-chat-pin"),
            TopicAction::Unpin => t!("core-chat-unpin"),
            // "Close" is Telegram's word and it is worth keeping: a closed
            // topic still exists and can still be read, which "archive" or
            // "lock" would not convey.
            TopicAction::Close => t!("core-topic-close"),
            TopicAction::Reopen => t!("core-topic-reopen"),
            TopicAction::Hide => t!("core-topic-hide"),
            TopicAction::Unhide => t!("core-topic-unhide"),
            TopicAction::Mute => t!("core-chat-mute"),
            TopicAction::Unmute => t!("core-chat-unmute"),
            TopicAction::MarkRead => t!("core-chat-mark-read"),
            TopicAction::Delete => t!("core-topic-delete"),
        }
    }

    pub fn is_destructive(self) -> bool {
        matches!(self, TopicAction::Delete)
    }
}

/// Everything a decision about one topic needs.
#[derive(Debug, Clone, Copy)]
pub struct TopicContext {
    pub my_status: ChatMemberStatus,
    pub my_id: UserId,
    pub is_general: bool,
    pub is_closed: bool,
    pub is_hidden: bool,
    pub is_pinned: bool,
    pub is_muted: bool,
    pub is_unread: bool,
    pub creator_id: Option<MessageSender>,
}

impl TopicContext {
    /// Whether this account opened the topic. The schema's "unless the user
    /// is creator of the topic" exception hangs off exactly this.
    ///
    /// `my_id` is 0 until TDLib's `my_id` option has arrived (`Options`
    /// starts there), and 0 is no user — so an id not yet known owns
    /// nothing, rather than every topic whose creator also reads as 0.
    fn is_mine(&self) -> bool {
        self.my_id != 0 && self.creator_id == Some(MessageSender::User(self.my_id))
    }

    fn manages_topics(&self) -> bool {
        manages_topics(self.my_status)
    }

    /// Editing, closing and reopening: the administrator right, or one's own
    /// topic. The General topic is nobody's, so only the right opens it.
    fn may_edit(&self) -> bool {
        self.manages_topics() || (self.is_mine() && !self.is_general)
    }

    /// Deleting stays with administrators, and among them follows the right
    /// `deleteForumTopic` names — `can_delete_messages`, not
    /// `can_manage_topics`. TDLib refuses anyone without it before asking
    /// the server ("Not enough rights to delete the topic",
    /// `ForumTopicManager::delete_forum_topic`) unless they opened the topic
    /// themselves; that one it passes on for the server to decide, so an
    /// administrator's own topic keeps its Delete.
    fn may_delete(&self) -> bool {
        self.my_status.is_privileged()
            && (self.my_status.rights().can_delete_messages || self.is_mine())
    }
}

/// The context menu for one topic row.
pub fn topic_menu(context: &TopicContext) -> Vec<MenuEntry<TopicAction>> {
    let open = vec![TopicAction::Open];

    let mut state = Vec::new();
    if context.is_unread {
        state.push(TopicAction::MarkRead);
    }
    state.push(if context.is_muted {
        TopicAction::Unmute
    } else {
        TopicAction::Mute
    });

    let mut manage = Vec::new();
    if context.may_edit() && !context.is_general {
        // The General topic's name and icon are the chat's own and TDLib
        // refuses to edit them.
        manage.push(TopicAction::Edit);
    }
    if context.manages_topics() {
        manage.push(if context.is_pinned {
            TopicAction::Unpin
        } else {
            TopicAction::Pin
        });
    }
    if context.may_edit() {
        manage.push(if context.is_closed {
            TopicAction::Reopen
        } else {
            TopicAction::Close
        });
    }
    // Hiding is the General topic's alone, and administrators only: TDLib's
    // request takes no topic id and is documented for General.
    if context.is_general && context.manages_topics() {
        manage.push(if context.is_hidden {
            TopicAction::Unhide
        } else {
            TopicAction::Hide
        });
    }

    // Its own group, and never for General: `deleteForumTopic` removes every
    // message in it, and the General topic cannot be removed at all.
    let delete = (!context.is_general && context.may_delete())
        .then_some(TopicAction::Delete)
        .into_iter()
        .collect();

    crate::actions::flatten_groups(vec![open, state, manage, delete])
}

/// Orders a forum's topics the way the list shows them.
///
/// Pinned first, then by TDLib's own `order` descending, then by id
/// descending as the tie-break — the same shape the chat list uses, and for
/// the same reason: a stable order is what makes arrowing through a list
/// mean anything.
pub fn sort(topics: &mut [ForumTopic]) {
    topics.sort_by(order);
}

/// The list's order between two topics: `Less` when `a` is drawn first.
pub fn order(a: &ForumTopic, b: &ForumTopic) -> std::cmp::Ordering {
    b.is_pinned
        .cmp(&a.is_pinned)
        .then(b.order.cmp(&a.order))
        .then(b.info.id.cmp(&a.info.id))
}

/// Whether an update to a topic the list has not loaded asks for a reload.
///
/// A new topic, or an old one whose new message lifts it to the top, lands
/// among the rows already drawn, and only TDLib may say where — so those
/// reload. One that sorts after the last loaded row while pages remain
/// belongs to a page not yet fetched, and comes with it; reloading for it
/// would throw away every page the reader had loaded and send them back to
/// the first. `more_to_load` is true while pages remain, and also when the
/// list stopped at its row cap, whose rest it will never draw. The position
/// is TDLib's own `order`, never a guess.
pub fn update_needs_reload(
    topic: &ForumTopic,
    last_loaded: Option<&ForumTopic>,
    more_to_load: bool,
) -> bool {
    match last_loaded {
        Some(last) if more_to_load => order(topic, last) == std::cmp::Ordering::Less,
        _ => true,
    }
}

/// Whether a topic has anything unread at all.
pub fn is_unread(topic: &ForumTopic) -> bool {
    topic.unread_count > 0
        || topic.unread_mention_count > 0
        || topic.unread_reaction_count > 0
        || topic.unread_poll_vote_count > 0
}

/// Whether a topic belongs in the list.
///
/// A hidden General topic is not shown to ordinary members, which is what
/// hiding it means. It *is* shown to someone who can manage topics, because
/// its row carries the only Unhide there is — dropping it would make the
/// hiding irreversible from this client. Every other topic stays visible
/// whatever its state: a closed topic can still be read.
pub fn is_listed(topic: &ForumTopic, manages_topics: bool) -> bool {
    !(topic.info.is_general && topic.info.is_hidden) || manages_topics
}

/// Whether this account may manage topics here, which is what decides both
/// the hidden General row and most of the menu.
pub fn manages_topics(status: ChatMemberStatus) -> bool {
    status.is_privileged() && status.rights().can_manage_topics
}

/// What is wrong with a topic name, if anything. TDLib takes 1-128
/// characters and rejects the rest, so the dialog says so before the request
/// rather than after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TopicNameProblem {
    Empty,
    TooLong,
}

pub fn topic_name_problem(name: &str) -> Option<TopicNameProblem> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Some(TopicNameProblem::Empty);
    }
    if trimmed.chars().count() > MAX_TOPIC_NAME {
        return Some(TopicNameProblem::TooLong);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{
        ChatAdministratorRights, ChatPermissions, ForumTopicIcon, ForumTopicId, ForumTopicInfo,
    };

    const GROUP: ChatKind = ChatKind::Supergroup { is_channel: false };
    const ME: UserId = 1;

    fn manager() -> ChatMemberStatus {
        ChatMemberStatus::administrator(ChatAdministratorRights {
            can_manage_topics: true,
            ..ChatAdministratorRights::default()
        })
    }

    fn context(my_status: ChatMemberStatus) -> TopicContext {
        TopicContext {
            my_status,
            my_id: ME,
            is_general: false,
            is_closed: false,
            is_hidden: false,
            is_pinned: false,
            is_muted: false,
            is_unread: false,
            creator_id: Some(MessageSender::User(7)),
        }
    }

    fn items(context: &TopicContext) -> Vec<TopicAction> {
        MenuEntry::actions(&topic_menu(context))
    }

    fn topic(id: ForumTopicId, order: i64, is_pinned: bool) -> ForumTopic {
        ForumTopic {
            info: ForumTopicInfo {
                chat_id: 5,
                id,
                name: format!("Topic {id}"),
                icon: ForumTopicIcon::default(),
                creation_date: 0,
                creator_id: None,
                is_general: false,
                is_outgoing: false,
                is_closed: false,
                is_hidden: false,
            },
            last_message: None,
            order,
            is_pinned,
            unread_count: 0,
            unread_mention_count: 0,
            unread_reaction_count: 0,
            unread_poll_vote_count: 0,
            last_read_inbox_message_id: 0,
            is_muted: false,
            draft: None,
        }
    }

    #[test]
    fn a_topic_list_needs_a_forum_group() {
        assert!(shows_topics(&GROUP, true, false, true));
        assert!(!shows_topics(&GROUP, false, false, true));
        assert!(!shows_topics(
            &ChatKind::Supergroup { is_channel: true },
            true,
            false,
            true
        ));
        assert!(!shows_topics(&ChatKind::BasicGroup, true, false, true));
    }

    #[test]
    fn a_tabbed_forum_still_shows_its_topics() {
        // TDLib computes view_as_topics as `is_forum && !is_forum_tabs`
        // (MessagesManager.cpp:29674), so a tabbed forum reports false there.
        // Reading that as "show it flat" would leave every topic but one
        // unreachable — tabs and a list are two presentations of one thing.
        assert!(shows_topics(&GROUP, true, true, false));
        // A forum the user has chosen to read as one history stays flat.
        assert!(!shows_topics(&GROUP, true, false, false));
    }

    #[test]
    fn only_somebody_who_can_manage_topics_still_sees_a_hidden_general() {
        let mut general = topic(1, 0, false);
        general.info.is_general = true;
        general.info.is_hidden = true;
        // Its row carries the only Unhide there is, so hiding General must
        // not make itself irreversible.
        assert!(is_listed(&general, true));
        assert!(!is_listed(&general, false));
    }

    #[test]
    fn creating_a_topic_needs_the_members_own_permission() {
        let restricted = |can_create_topics| ChatMemberStatus::Restricted {
            is_member: true,
            restricted_until_date: 0,
            permissions: ChatPermissions {
                can_create_topics,
                ..ChatPermissions::default()
            },
        };
        // The chat's default says nothing about a restricted member.
        assert!(!can_create_topic(restricted(false), true));
        assert!(can_create_topic(restricted(true), false));
        // Somebody who is not in the chat cannot open a topic in it.
        assert!(!can_create_topic(ChatMemberStatus::Left, true));
        assert!(!can_create_topic(
            ChatMemberStatus::Banned {
                banned_until_date: 0
            },
            true
        ));
    }

    #[test]
    fn an_update_past_the_loaded_pages_waits_for_its_page() {
        let last = topic(40, 100, false);
        // Sorts after the last row while more pages remain: not this page's.
        assert!(!update_needs_reload(
            &topic(7, 50, false),
            Some(&last),
            true
        ));
        // A new message lifted it above the last row: it is drawn now.
        assert!(update_needs_reload(
            &topic(7, 500, false),
            Some(&last),
            true
        ));
        // Pinned sorts first whatever its order says.
        assert!(update_needs_reload(&topic(7, 1, true), Some(&last), true));
        // Every page is loaded: a topic the list lacks is a new one.
        assert!(update_needs_reload(
            &topic(7, 50, false),
            Some(&last),
            false
        ));
        // Nothing loaded yet: the reload is the first page.
        assert!(update_needs_reload(&topic(7, 50, false), None, true));
    }

    #[test]
    fn unread_poll_votes_count_as_unread() {
        let mut quiet = topic(1, 0, false);
        assert!(!is_unread(&quiet));
        quiet.unread_poll_vote_count = 1;
        assert!(is_unread(&quiet));
    }

    #[test]
    fn creating_a_topic_follows_the_right_or_the_chats_own_permission() {
        assert!(can_create_topic(manager(), false));
        // An administrator without the right is still held to no less than
        // the members are.
        assert!(can_create_topic(
            ChatMemberStatus::administrator(ChatAdministratorRights::default()),
            true
        ));
        assert!(!can_create_topic(
            ChatMemberStatus::administrator(ChatAdministratorRights::default()),
            false
        ));
        assert!(can_create_topic(ChatMemberStatus::OWNER, false));
        assert!(can_create_topic(ChatMemberStatus::Member, true));
        assert!(!can_create_topic(ChatMemberStatus::Member, false));
    }

    #[test]
    fn a_member_can_manage_the_topic_they_opened_but_not_anyone_elses() {
        let mut mine = context(ChatMemberStatus::Member);
        mine.creator_id = Some(MessageSender::User(ME));
        let entries = items(&mine);
        assert!(entries.contains(&TopicAction::Edit));
        assert!(entries.contains(&TopicAction::Close));
        // Pinning and deleting stay administrator-only.
        assert!(!entries.contains(&TopicAction::Pin));
        assert!(!entries.contains(&TopicAction::Delete));

        let theirs = items(&context(ChatMemberStatus::Member));
        assert!(!theirs.contains(&TopicAction::Edit));
        assert!(!theirs.contains(&TopicAction::Close));
        // Reading and muting are always one's own business.
        assert!(theirs.contains(&TopicAction::Open));
        assert!(theirs.contains(&TopicAction::Mute));
    }

    #[test]
    fn the_general_topic_is_hidden_rather_than_deleted_and_never_renamed() {
        let mut general = context(manager());
        general.is_general = true;
        let entries = items(&general);
        assert!(entries.contains(&TopicAction::Hide));
        assert!(!entries.contains(&TopicAction::Delete));
        assert!(!entries.contains(&TopicAction::Edit));
        // Closing it is still allowed, and it is still openable.
        assert!(entries.contains(&TopicAction::Close));
        assert!(entries.contains(&TopicAction::Open));

        general.is_hidden = true;
        assert!(items(&general).contains(&TopicAction::Unhide));

        // A member sees neither.
        let mut member = context(ChatMemberStatus::Member);
        member.is_general = true;
        let entries = items(&member);
        assert!(!entries.contains(&TopicAction::Hide));
        assert!(!entries.contains(&TopicAction::Close));
    }

    /// The chat's owner holds every right without a rights object of their
    /// own (`ChatMemberStatus::rights` makes one up), so the owner's menu is
    /// the whole menu.
    #[test]
    fn the_owner_is_offered_everything_an_ordinary_topic_allows() {
        let entries = items(&context(ChatMemberStatus::OWNER));
        for action in [
            TopicAction::Open,
            TopicAction::Mute,
            TopicAction::Edit,
            TopicAction::Pin,
            TopicAction::Close,
            TopicAction::Delete,
        ] {
            assert!(entries.contains(&action), "{action:?} missing: {entries:?}");
        }
        let mut general = context(ChatMemberStatus::OWNER);
        general.is_general = true;
        assert!(items(&general).contains(&TopicAction::Hide));
    }

    /// Delete follows the right TDLib checks for it, which is not the one
    /// that manages topics: offered to whoever may delete messages, and
    /// not to a topic manager for somebody else's topic, which TDLib
    /// refuses — though still for their own, which it lets through.
    #[test]
    fn deleting_a_topic_follows_the_right_to_delete_messages() {
        let deleter = ChatMemberStatus::administrator(ChatAdministratorRights {
            can_delete_messages: true,
            ..ChatAdministratorRights::default()
        });
        let entries = items(&context(deleter));
        assert!(entries.contains(&TopicAction::Delete));
        assert!(!entries.contains(&TopicAction::Pin));

        assert!(!items(&context(manager())).contains(&TopicAction::Delete));
        let mut own = context(manager());
        own.creator_id = Some(MessageSender::User(ME));
        assert!(items(&own).contains(&TopicAction::Delete));
    }

    #[test]
    fn each_toggle_offers_only_the_direction_it_is_not_in() {
        let mut c = context(manager());
        assert!(items(&c).contains(&TopicAction::Pin));
        assert!(items(&c).contains(&TopicAction::Close));
        assert!(items(&c).contains(&TopicAction::Mute));
        assert!(!items(&c).contains(&TopicAction::MarkRead));

        c.is_pinned = true;
        c.is_closed = true;
        c.is_muted = true;
        c.is_unread = true;
        let entries = items(&c);
        assert!(entries.contains(&TopicAction::Unpin));
        assert!(entries.contains(&TopicAction::Reopen));
        assert!(entries.contains(&TopicAction::Unmute));
        assert!(entries.contains(&TopicAction::MarkRead));
        assert!(!entries.contains(&TopicAction::Pin));
    }

    #[test]
    fn pinned_topics_come_first_and_the_rest_follow_tdlibs_order() {
        let mut topics = vec![
            topic(1, 100, false),
            topic(2, 300, false),
            topic(3, 50, true),
            topic(4, 200, false),
        ];
        sort(&mut topics);
        let ids: Vec<ForumTopicId> = topics.iter().map(|topic| topic.info.id).collect();
        assert_eq!(ids, vec![3, 2, 4, 1]);
    }

    #[test]
    fn only_a_hidden_general_topic_drops_out_of_the_list() {
        let mut general = topic(1, 0, false);
        general.info.is_general = true;
        assert!(is_listed(&general, false));
        general.info.is_hidden = true;
        assert!(!is_listed(&general, false));

        // A closed topic stays: it can still be read, and dropping it would
        // lose the history.
        let mut closed = topic(2, 0, false);
        closed.info.is_closed = true;
        assert!(is_listed(&closed, false));
    }

    #[test]
    fn a_name_is_checked_before_the_request_rather_than_after_it() {
        assert_eq!(topic_name_problem("  "), Some(TopicNameProblem::Empty));
        assert_eq!(
            topic_name_problem(&"a".repeat(MAX_TOPIC_NAME + 1)),
            Some(TopicNameProblem::TooLong)
        );
        // Counted in characters, not bytes, so a name in a non-Latin script
        // is not refused a quarter of the way in.
        assert_eq!(topic_name_problem(&"é".repeat(MAX_TOPIC_NAME)), None);
        assert_eq!(topic_name_problem("Announcements"), None);
    }
}
