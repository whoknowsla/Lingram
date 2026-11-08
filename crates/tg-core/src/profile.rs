//! What a chat's information surface may show, and how its shared media is
//! filtered.
//!
//! Unigram's profile is a set of tabs (`ProfileTabsViewModel`): the details,
//! the members, and one tab per kind of shared media. The kinds are not a
//! free choice — each is a TDLib `SearchMessagesFilter`, and Unigram picks a
//! specific set of them. This module is that decision, kept pure so the tabs
//! offered and the requests issued cannot drift apart.
//!
//! The one divergence from Unigram is deliberate and is an accessibility
//! one: Unigram gives every media kind its own tab and hides a tab whose
//! count is zero, which means the tab list changes shape under the user.
//! Here there is a single Media tab with a filter chooser, so the tab list is
//! stable and the kind is a value the user sets rather than a place they have
//! to find.

use crate::types::{ChatKind, ChatProfile};

/// One page of the chat information window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileTab {
    /// The facts: type, username, phone, status, description, links.
    Information,
    /// Who is in the group or channel.
    Members,
    /// What has been sent here, filtered by kind.
    Media,
}

/// The tabs this chat's information window should carry.
///
/// `Information` is always present. `Members` needs a chat that *has*
/// members and a server that will list them — TDLib refuses
/// `getSupergroupMembers` for a supergroup or channel whose
/// `can_get_members` is false, and a tab that can only ever say "not
/// available" is a tab stop that costs the user a keystroke for nothing.
/// `Media` is offered everywhere, including a private chat, because shared
/// media exists in every conversation.
///
/// Saved Messages needs no case of its own: it is a private chat (with
/// oneself), so it gets a private chat's tabs — no members, and media like
/// any other conversation.
pub fn profile_tabs(profile: &ChatProfile) -> Vec<ProfileTab> {
    // At most the three tabs there are.
    let mut tabs = Vec::with_capacity(3);
    tabs.push(ProfileTab::Information);
    let has_members = match profile.kind {
        ChatKind::Private { .. } | ChatKind::Secret { .. } => false,
        // A basic group's members arrive inside `basicGroupFullInfo`, so
        // there is nothing to ask permission for.
        ChatKind::BasicGroup => true,
        ChatKind::Supergroup { .. } => profile.can_get_members,
    };
    if has_members {
        tabs.push(ProfileTab::Members);
    }
    tabs.push(ProfileTab::Media);
    tabs
}

/// Declares [`MediaFilter`] and [`MediaFilter::ALL`] from one list, so a
/// filter cannot exist without the chooser offering it — the reason
/// `shortcuts::commands!` declares commands the same way. A hand-kept `ALL`
/// still compiled when a variant was added, and the new filter was then
/// silently never offered.
macro_rules! media_filters {
    ($($variant:ident,)+) => {
        /// A kind of shared media, which is a TDLib `SearchMessagesFilter`.
        ///
        /// The set is Unigram's (`ProfileTabsViewModel.LoadTabs`) plus the
        /// two halves of its combined media tab: it offers photos and videos
        /// together, but the request for either alone is a real filter and
        /// asking for just one is the obvious thing to want from a chooser.
        ///
        /// Each variant is named after its constructor, less the
        /// `searchMessagesFilter` prefix.
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum MediaFilter {
            $($variant,)+
        }

        impl MediaFilter {
            /// Every filter, in the order the chooser offers them — the
            /// order they are declared in. Photos and videos together is
            /// first because it is Unigram's default Media tab.
            pub const ALL: [MediaFilter; [$(stringify!($variant)),+].len()] =
                [$(MediaFilter::$variant),+];
        }
    };
}

media_filters! {
    PhotoAndVideo,
    Photo,
    Video,
    Animation,
    Audio,
    VoiceAndVideoNote,
    Document,
    Url,
}

impl MediaFilter {
    /// The TDLib constructor name. Checked against
    /// `td_api.tl`'s `SearchMessagesFilter` class.
    pub fn td_type(self) -> &'static str {
        match self {
            MediaFilter::PhotoAndVideo => "searchMessagesFilterPhotoAndVideo",
            MediaFilter::Photo => "searchMessagesFilterPhoto",
            MediaFilter::Video => "searchMessagesFilterVideo",
            MediaFilter::Animation => "searchMessagesFilterAnimation",
            MediaFilter::Audio => "searchMessagesFilterAudio",
            MediaFilter::VoiceAndVideoNote => "searchMessagesFilterVoiceAndVideoNote",
            MediaFilter::Document => "searchMessagesFilterDocument",
            MediaFilter::Url => "searchMessagesFilterUrl",
        }
    }

    /// The chooser entry at `index`, for reading a `GtkDropDown` selection
    /// back without the widget layer knowing the order. `None` for an index
    /// that names no entry — `GTK_INVALID_LIST_POSITION` when nothing is
    /// selected — so the caller decides, rather than a search running for a
    /// filter the chooser is not showing.
    pub fn from_index(index: usize) -> Option<MediaFilter> {
        MediaFilter::ALL.get(index).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ChatKind, ChatProfile};

    fn profile(kind: ChatKind, can_get_members: bool) -> ChatProfile {
        ChatProfile {
            title: "Chat".to_owned(),
            kind,
            user_kind: None,
            is_saved_messages: false,
            username: String::new(),
            phone_number: String::new(),
            about: String::new(),
            presence: None,
            is_premium: false,
            member_count: None,
            invite_link: String::new(),
            message_auto_delete_time: 0,
            can_set_auto_delete: false,
            can_edit: false,
            can_get_members,
            secret_chat: None,
            can_block: false,
            is_blocked: false,
            can_report: false,
            can_read_event_log: false,
            supergroup_id: 0,
        }
    }

    #[test]
    fn a_private_chat_has_no_members_tab() {
        assert_eq!(
            profile_tabs(&profile(ChatKind::Private { user_id: 3 }, true)),
            vec![ProfileTab::Information, ProfileTab::Media]
        );
    }

    #[test]
    fn a_basic_group_always_lists_its_members() {
        // They arrive inside `basicGroupFullInfo`; there is no permission.
        assert!(profile_tabs(&profile(ChatKind::BasicGroup, false)).contains(&ProfileTab::Members));
    }

    #[test]
    fn a_channel_that_hides_its_members_gets_no_members_tab() {
        let hidden = profile(ChatKind::Supergroup { is_channel: true }, false);
        assert!(!profile_tabs(&hidden).contains(&ProfileTab::Members));
        let listed = profile(ChatKind::Supergroup { is_channel: true }, true);
        assert!(profile_tabs(&listed).contains(&ProfileTab::Members));
    }

    #[test]
    fn every_chat_offers_shared_media() {
        for kind in [
            ChatKind::Private { user_id: 3 },
            ChatKind::BasicGroup,
            ChatKind::Supergroup { is_channel: false },
            ChatKind::Supergroup { is_channel: true },
            ChatKind::Secret {
                user_id: 3,
                secret_chat_id: 1,
            },
        ] {
            assert!(profile_tabs(&profile(kind, false)).contains(&ProfileTab::Media));
        }
    }

    /// Saved Messages is a private chat with oneself: the same tabs as any
    /// private chat, with no case of its own.
    #[test]
    fn saved_messages_has_a_private_chats_tabs() {
        let saved = ChatProfile {
            is_saved_messages: true,
            ..profile(ChatKind::Private { user_id: 3 }, true)
        };
        assert_eq!(
            profile_tabs(&saved),
            vec![ProfileTab::Information, ProfileTab::Media]
        );
    }

    #[test]
    fn filters_name_real_tdlib_constructors() {
        // Each of these is a line in `td_api.tl`'s `SearchMessagesFilter`
        // class; a typo here is a request TDLib rejects at run time. The
        // expectation comes from the variant's own name, not from a second
        // copy of the strings, so a typo in `td_type` cannot pass by being
        // copied into the test as well.
        for filter in MediaFilter::ALL {
            assert_eq!(filter.td_type(), format!("searchMessagesFilter{filter:?}"));
        }
    }

    #[test]
    fn an_index_that_names_no_entry_is_no_filter() {
        assert_eq!(MediaFilter::from_index(0), Some(MediaFilter::PhotoAndVideo));
        assert_eq!(MediaFilter::from_index(7), Some(MediaFilter::Url));
        assert_eq!(MediaFilter::from_index(8), None);
        // GTK_INVALID_LIST_POSITION.
        assert_eq!(MediaFilter::from_index(u32::MAX as usize), None);
    }
}
