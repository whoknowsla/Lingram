//! Who this account can put in a new group.
//!
//! Telegram's own clients pick members from the address book, but an account
//! that has never added a contact still has people it talks to. Unigram's
//! `ChooseChatsPopup` is built on the chat list for exactly that reason: it
//! offers the chats you already have, not a directory you may never have
//! filled in. This module is the decision layer for that list — pure, so the
//! ordering and the exclusions are tested rather than buried in a widget.
//!
//! Only people belong here. A group or a channel cannot be a member of
//! another group, so those chats never reach this list; bots can, and
//! Telegram allows adding them, so they stay.

use crate::types::{User, UserId, UserKind};
use std::collections::HashSet;
use tg_i18n::t;

/// One person offered as a prospective member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PersonCandidate {
    pub user_id: UserId,
    /// The name to show and to speak. Never empty — a user with no name at
    /// all falls back to their id, because an unnamed row is unpickable.
    pub name: String,
    /// The username without its `@` ([`User::first_username`]) when the
    /// account has one, else empty; [`PersonCandidate::label`] adds the `@`.
    /// Two people share a display name often enough that the row has to be
    /// able to disambiguate.
    pub username: String,
    pub kind: UserKind,
    /// True when this person is in the address book, false when they were
    /// found only because there is a conversation with them.
    pub is_contact: bool,
}

impl PersonCandidate {
    /// The whole row as one sentence, which is what the accessible name of a
    /// row has to be here — the check box is the only node, so everything
    /// that distinguishes this person has to be inside it.
    pub fn label(&self) -> String {
        let mut label = self.name.clone();
        if !self.username.is_empty() {
            label.push_str(", @");
            label.push_str(self.username.trim_start_matches('@'));
        }
        if self.kind == UserKind::Bot {
            label.push_str(", ");
            label.push_str(&t!("core-person-bot"));
        }
        if !self.is_contact {
            label.push_str(", ");
            label.push_str(&t!("core-person-not-contact"));
        }
        label
    }
}

/// Builds the list offered by the member picker.
///
/// `recent` is the users behind this account's private chats, already in
/// chat-list order, and `contacts` is the address book. Recent conversations
/// come first because they are why this list exists at all; contacts that
/// have no conversation follow, so an address book is never *lost* by
/// preferring history.
///
/// Excluded: this account itself (Saved Messages is a chat with yourself, not
/// a person to invite), deleted accounts (TDLib rejects adding them and their
/// row would have no name), a user whose id is 0 — no real account, only
/// what a `user` object without an `id` is read as, and nothing TDLib could
/// add — and duplicates: a contact you also have a chat with appears once, in
/// its recent position.
pub fn member_candidates(
    recent: &[User],
    contacts: &[User],
    my_id: UserId,
) -> Vec<PersonCandidate> {
    // Both inputs can run to thousands (every private chat, the whole address
    // book), so membership is a hash lookup rather than a scan per user.
    let mut seen: HashSet<UserId> = HashSet::with_capacity(recent.len() + contacts.len());
    let contact_ids: HashSet<UserId> = contacts.iter().map(|user| user.id).collect();
    let mut out = Vec::with_capacity(recent.len() + contacts.len());

    for (user, is_contact) in recent
        .iter()
        .map(|user| (user, contact_ids.contains(&user.id)))
        .chain(contacts.iter().map(|user| (user, true)))
    {
        if user.id == 0 || user.id == my_id || user.kind == UserKind::Deleted {
            continue;
        }
        if !seen.insert(user.id) {
            continue;
        }
        // Trimmed, so a person with only a last name is not spoken with a
        // leading space — copied again only when trimming changed it, which
        // for most of a long list it does not.
        let mut name = user.full_name();
        if name.trim().len() != name.len() {
            name = name.trim().to_owned();
        }
        if name.is_empty() {
            name = t!("core-user-fallback-name", id = user.id.to_string());
        }
        out.push(PersonCandidate {
            user_id: user.id,
            name,
            username: user.first_username(),
            kind: user.kind,
            is_contact,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::UserPresence;

    fn user(id: UserId, first: &str, kind: UserKind) -> User {
        User {
            is_contact: false,
            is_mutual_contact: false,
            reads_all_group_messages: false,
            id,
            first_name: first.to_owned(),
            last_name: String::new(),
            phone_number: String::new(),
            usernames: Vec::new(),
            kind,
            is_online: false,
            presence: UserPresence::Unknown,
            is_premium: false,
        }
    }

    #[test]
    fn people_from_conversations_come_before_contacts_without_one() {
        let recent = [user(2, "Talked", UserKind::Regular)];
        let contacts = [user(3, "Filed", UserKind::Regular)];
        let ids: Vec<UserId> = member_candidates(&recent, &contacts, 1)
            .iter()
            .map(|candidate| candidate.user_id)
            .collect();
        assert_eq!(ids, vec![2, 3]);
    }

    #[test]
    fn a_contact_you_also_have_a_chat_with_appears_once() {
        let recent = [user(2, "Both", UserKind::Regular)];
        let contacts = [user(2, "Both", UserKind::Regular)];
        let candidates = member_candidates(&recent, &contacts, 1);
        assert_eq!(candidates.len(), 1);
        // ...and is still known to be a contact, so the row does not claim
        // otherwise.
        assert!(candidates[0].is_contact);
        assert!(!candidates[0]
            .label()
            .contains(&t!("core-person-not-contact")));
    }

    #[test]
    fn yourself_and_deleted_accounts_are_never_offered() {
        let recent = [
            user(1, "Me", UserKind::Regular),
            user(4, "Gone", UserKind::Deleted),
            user(5, "Real", UserKind::Regular),
        ];
        let ids: Vec<UserId> = member_candidates(&recent, &[], 1)
            .iter()
            .map(|candidate| candidate.user_id)
            .collect();
        assert_eq!(ids, vec![5]);
    }

    /// Id 0 is a user object that never parsed, not a person; it is left
    /// out whether or not this account's own id is known yet.
    #[test]
    fn a_user_without_an_id_is_never_offered() {
        let recent = [user(0, "Nobody", UserKind::Regular)];
        let contacts = [
            user(0, "Nobody", UserKind::Regular),
            user(6, "Real", UserKind::Regular),
        ];
        for my_id in [1, 0] {
            let ids: Vec<UserId> = member_candidates(&recent, &contacts, my_id)
                .iter()
                .map(|candidate| candidate.user_id)
                .collect();
            assert_eq!(ids, vec![6], "my id {my_id}");
        }
    }

    #[test]
    fn a_padded_name_is_trimmed() {
        let mut padded = user(8, "  Ada", UserKind::Regular);
        padded.last_name = "Lovelace ".to_owned();
        assert_eq!(member_candidates(&[padded], &[], 1)[0].name, "Ada Lovelace");
    }

    #[test]
    fn bots_are_offered_and_say_so() {
        let candidates = member_candidates(&[user(7, "Helper", UserKind::Bot)], &[], 1);
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].label(), "Helper, bot, not in contacts");
    }

    #[test]
    fn a_last_name_alone_is_not_padded() {
        let mut only_last = user(4, "", UserKind::Regular);
        only_last.last_name = "Smith".to_owned();
        let candidates = member_candidates(&[only_last], &[], 1);
        assert_eq!(candidates[0].name, "Smith");
    }

    #[test]
    fn a_nameless_person_still_has_a_usable_row() {
        let candidates = member_candidates(&[user(9, "", UserKind::Regular)], &[], 1);
        assert_eq!(candidates[0].name, "User 9");
    }

    #[test]
    fn a_username_disambiguates_the_row() {
        let mut with_name = user(3, "Ada", UserKind::Regular);
        with_name.usernames = vec!["@ada".to_owned()];
        let candidates = member_candidates(&[], &[with_name], 1);
        assert_eq!(candidates[0].label(), "Ada, @ada");
    }
}
