//! What the Contacts tab, the contact forms and the contact actions say.

use tg_core::contacts::ContactProblem;
use tg_core::shortcuts::{Command, Keymap};
use tg_core::types::{User, UserKind};
use tg_i18n::t;

use crate::user_presence_label;

/// A contact's name as the list and the announcements say it: the saved
/// name, or "Deleted account" for an account that is gone.
pub fn contact_name(user: &User) -> String {
    if user.kind == UserKind::Deleted {
        return t!("content-deleted-account");
    }
    let name = user.full_name();
    if name.trim().is_empty() {
        t!("contacts-unnamed")
    } else {
        name
    }
}

/// What a contact row says under the name: how recently the person was
/// online, as the conversation header says it, or that it is a bot. Empty
/// for a deleted account.
pub fn contact_row_detail(user: &User, now_unix: i64) -> String {
    match user.kind {
        UserKind::Deleted => String::new(),
        UserKind::Bot => t!("contacts-bot"),
        UserKind::Regular => user_presence_label(user.presence, now_unix),
    }
}

/// One row of the contact list, read as one sentence: the name, then
/// [`contact_row_detail`].
pub fn contact_row_label(user: &User, now_unix: i64) -> String {
    let name = contact_name(user);
    let detail = contact_row_detail(user, now_unix);
    if detail.is_empty() {
        name
    } else {
        format!("{name}, {detail}")
    }
}

/// What a conversation's action bar is about, said before its buttons, when
/// its buttons alone do not say it: a bar about a request to join a group or
/// channel this person administers.
pub fn action_bar_note(bar: &tg_core::types::ChatActionBar) -> Option<String> {
    match bar {
        tg_core::types::ChatActionBar::JoinRequest {
            title, is_channel, ..
        } => Some(if *is_channel {
            t!("contacts-bar-join-request-channel", title = title.as_str())
        } else {
            t!("contacts-bar-join-request-group", title = title.as_str())
        }),
        _ => None,
    }
}

/// The list's description: what its keys do, with the delete key in force.
pub fn contacts_list_description(keymap: &Keymap) -> String {
    match keymap.chord(Command::Delete) {
        Some(chord) => t!(
            "contacts-list-description-key",
            chord = crate::chord_spoken(chord)
        ),
        None => t!("contacts-list-description"),
    }
}

/// The line above the list: how many contacts there are and how many are
/// online, or, while searching, how many match.
pub fn contacts_status(shown: usize, online: usize, searching: bool) -> String {
    match (searching, shown) {
        (true, 0) => t!("contacts-status-no-match"),
        (true, count) => t!("contacts-status-matches", count = count),
        (false, 0) => t!("contacts-status-empty"),
        (false, count) => t!("contacts-status-count", count = count, online = online),
    }
}

/// The line under a contact form while something stops it from saving.
pub fn contact_problem_text(problem: ContactProblem) -> String {
    use tg_core::contacts::{NAME_MAX_LENGTH, PHONE_MAX_DIGITS, PHONE_MIN_DIGITS};
    match problem {
        ContactProblem::FirstNameEmpty => t!("contacts-problem-first-name"),
        ContactProblem::FirstNameTooLong => {
            t!("contacts-problem-first-name-long", max = NAME_MAX_LENGTH)
        }
        ContactProblem::LastNameTooLong => {
            t!("contacts-problem-last-name-long", max = NAME_MAX_LENGTH)
        }
        ContactProblem::PhoneEmpty => t!("contacts-problem-phone"),
        ContactProblem::PhoneNotANumber => t!("contacts-problem-phone-not-number"),
        ContactProblem::PhoneTooShort => {
            t!("contacts-problem-phone-short", min = PHONE_MIN_DIGITS)
        }
        ContactProblem::PhoneTooLong => t!("contacts-problem-phone-long", max = PHONE_MAX_DIGITS),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_core::types::UserPresence;
    use tg_i18n::with_language;

    fn person(presence: UserPresence) -> User {
        User {
            id: 1,
            first_name: "Ada".into(),
            last_name: "Byron".into(),
            phone_number: String::new(),
            usernames: Vec::new(),
            kind: UserKind::Regular,
            is_online: presence == UserPresence::Online,
            presence,
            is_premium: false,
            is_contact: true,
            is_mutual_contact: false,
            reads_all_group_messages: false,
        }
    }

    #[test]
    fn a_row_is_the_name_then_the_presence() {
        assert_eq!(
            contact_row_label(&person(UserPresence::Online), 1_000),
            "Ada Byron, Online"
        );
        assert_eq!(
            contact_row_label(&person(UserPresence::LastWeek), 1_000),
            "Ada Byron, Last seen within a week"
        );
        let mut gone = person(UserPresence::Unknown);
        gone.kind = UserKind::Deleted;
        assert_eq!(contact_row_label(&gone, 1_000), "Deleted account");
        with_language("tr", || {
            assert_eq!(
                contact_row_label(&person(UserPresence::Online), 1_000),
                "Ada Byron, Çevrimiçi"
            );
        });
    }

    #[test]
    fn the_status_line_counts_what_is_shown() {
        assert_eq!(contacts_status(0, 0, false), "No contacts yet");
        assert_eq!(contacts_status(1, 0, false), "1 contact, 0 online");
        assert_eq!(contacts_status(12, 3, false), "12 contacts, 3 online");
        assert_eq!(contacts_status(0, 0, true), "No contact matches the search");
        assert_eq!(contacts_status(2, 1, true), "2 contacts match the search");
        with_language("tr", || {
            assert_eq!(contacts_status(12, 3, false), "12 kişi, 3 çevrimiçi");
        });
    }

    #[test]
    fn the_list_names_the_delete_key_in_force() {
        let keymap = Keymap::default();
        assert!(contacts_list_description(&keymap).contains("Delete deletes"));
        // Delete given to Reply leaves the delete command without a key.
        let mut overrides = tg_core::shortcuts::Overrides::default();
        let delete = tg_core::shortcuts::Chord::parse("Delete").expect("chord");
        overrides.assign(Command::Reply, delete);
        let without = Keymap::new(&overrides);
        assert_eq!(without.chord(Command::Delete), None);
        assert!(!contacts_list_description(&without).contains("Delete deletes"));
    }
}
