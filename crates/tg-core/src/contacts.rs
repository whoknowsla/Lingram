//! The contact list and the forms that change it, as pure decisions.
//!
//! Telegram keeps the list on the server: `getContacts` reads it, and every
//! change arrives as an `updateUser` whose `is_contact` flipped, so the list
//! is the set of users the store says are contacts. What this module decides
//! is everything the Contacts tab, the contact forms and the contact menu
//! need beyond that: the order of the list, which form input TDLib would
//! refuse, and what may be done to whom.

use std::cmp::Ordering;

use serde::{Deserialize, Serialize};

use crate::actions::MenuEntry;
use crate::shortcuts::{Chord, Command, Keymap};
use crate::types::{ChatActionBar, User, UserId, UserKind, UserPresence};
use tg_i18n::t;

/// The longest first or last name Telegram stores for a contact.
pub const NAME_MAX_LENGTH: usize = 64;

/// The fewest digits a number may have and still be one: the shortest
/// country code and subscriber number together.
pub const PHONE_MIN_DIGITS: usize = 5;

/// The most digits an international number has (E.164).
pub const PHONE_MAX_DIGITS: usize = 15;

/// The order the Contacts tab lists people in. Chosen in the tab and kept
/// with the other local preferences.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ContactSort {
    /// Alphabetical by first name, the last name standing in for an empty
    /// one.
    #[default]
    Name,
    /// Online first, then whoever was seen most recently, then the people
    /// whose privacy settings only say roughly when.
    LastSeen,
}

impl ContactSort {
    pub const ALL: [ContactSort; 2] = [ContactSort::Name, ContactSort::LastSeen];

    /// The stable name the preference is stored under.
    pub fn id(self) -> &'static str {
        match self {
            ContactSort::Name => "name",
            ContactSort::LastSeen => "last-seen",
        }
    }

    pub fn from_id(id: &str) -> Option<ContactSort> {
        ContactSort::ALL.into_iter().find(|sort| sort.id() == id)
    }

    pub fn label(self) -> String {
        match self {
            ContactSort::Name => t!("core-contacts-sort-name"),
            ContactSort::LastSeen => t!("core-contacts-sort-last-seen"),
        }
    }
}

/// Whether `user` belongs in the contact list. The account itself never
/// does, even when another device has saved it as a contact; until the
/// account's own id is known (`0`) nobody is listed, because the account
/// cannot yet be told apart from anyone else.
pub fn is_listed(user: &User, my_id: UserId) -> bool {
    user.is_contact && user.id != 0 && my_id != 0 && user.id != my_id
}

/// The name a contact is filed under: the first name, or the last name for
/// someone saved without one.
fn filing_name(user: &User) -> &str {
    if user.first_name.trim().is_empty() {
        user.last_name.trim()
    } else {
        user.first_name.trim()
    }
}

/// Two names in alphabetical order. Letters compare by their base letter
/// first, case folded and accents set aside, so "alice" and "Alice" sort
/// together and "Çağla", "Ömer" and "Émile" sit among the C, O and E names;
/// comparing code points would put every accented letter after the whole
/// unaccented alphabet, a block a listener cannot see is misplaced. Names
/// alike on that pass are told apart by their folded letters with the
/// accents, the plain letter first. Compared character by character: this
/// runs inside the list's sort function, many times per sort, and allocates
/// nothing.
fn cmp_folded(a: &str, b: &str) -> Ordering {
    base_letters(a)
        .cmp(base_letters(b))
        .then_with(|| folded(a).cmp(folded(b)))
}

/// `name` with case folded as for searching.
fn folded(name: &str) -> impl Iterator<Item = char> + '_ {
    name.chars().flat_map(crate::text::fold_case)
}

/// `name` reduced to the letters it is filed under: canonically decomposed
/// (NFD), the accents of the Latin, Greek and Cyrillic alphabets dropped,
/// case folded, and the Turkish dotless `ı`, which decomposes to nothing,
/// taken as `i`. Combining marks of other scripts are kept: there they can
/// be part of the letter.
fn base_letters(name: &str) -> impl Iterator<Item = char> + '_ {
    const NFD: icu_normalizer::DecomposingNormalizerBorrowed<'static> =
        icu_normalizer::DecomposingNormalizerBorrowed::new_nfd();
    let is_accent = |c: &char| {
        matches!(
            *c,
            '\u{0300}'..='\u{036F}'
                | '\u{1AB0}'..='\u{1AFF}'
                | '\u{1DC0}'..='\u{1DFF}'
                | '\u{20D0}'..='\u{20FF}'
                | '\u{FE20}'..='\u{FE2F}'
        )
    };
    NFD.normalize_iter(name.chars())
        .filter(move |c| !is_accent(c))
        .flat_map(crate::text::fold_case)
        .map(|c| if c == 'ı' { 'i' } else { c })
}

/// The whole names, first then last, folded: the tie-break after the
/// filing name.
fn cmp_full_names(a: &User, b: &User) -> Ordering {
    cmp_folded(&a.first_name, &b.first_name).then_with(|| cmp_folded(&a.last_name, &b.last_name))
}

/// How recently someone was seen, as a sort key: smaller is more recent.
fn presence_rank(presence: UserPresence) -> (u8, i64) {
    match presence {
        UserPresence::Online => (0, 0),
        UserPresence::Offline(when) if when > 0 => (1, -when),
        UserPresence::Recently => (2, 0),
        UserPresence::LastWeek => (3, 0),
        UserPresence::LastMonth => (4, 0),
        UserPresence::Offline(_) | UserPresence::Unknown => (5, 0),
    }
}

/// The order two contacts are listed in.
///
/// A deleted account goes last in either order: it has no name to file
/// under and nobody to reach. Equal keys fall back to the whole name and
/// then the id, so the order never depends on the order TDLib answered in
/// and a row does not jump between two equal neighbours.
pub fn compare(a: &User, b: &User, sort: ContactSort) -> Ordering {
    let deleted = |user: &User| user.kind == UserKind::Deleted;
    let by_name = || {
        cmp_folded(filing_name(a), filing_name(b))
            .then_with(|| cmp_full_names(a, b))
            .then_with(|| a.id.cmp(&b.id))
    };
    deleted(a).cmp(&deleted(b)).then_with(|| match sort {
        ContactSort::Name => by_name(),
        ContactSort::LastSeen => presence_rank(a.presence)
            .cmp(&presence_rank(b.presence))
            .then_with(by_name),
    })
}

/// Sorts a contact list in place.
pub fn sort(users: &mut [User], sort: ContactSort) {
    users.sort_by(|a, b| compare(a, b, sort));
}

/// How many of `users` are online now.
pub fn online_count(users: &[User]) -> usize {
    users
        .iter()
        .filter(|user| user.presence == UserPresence::Online)
        .count()
}

// ---------------------------------------------------------------------------
// The contact forms
// ---------------------------------------------------------------------------

/// The first thing wrong with a contact form, in the order the fields are
/// laid out, so the line under the form names the field the user meets
/// first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactProblem {
    FirstNameEmpty,
    FirstNameTooLong,
    LastNameTooLong,
    PhoneEmpty,
    /// Something other than digits and the usual separators.
    PhoneNotANumber,
    PhoneTooShort,
    PhoneTooLong,
}

/// A typed phone number as TDLib takes it: digits only.
///
/// A leading `+` and the separators people type between groups (spaces,
/// dashes, dots, parentheses, slashes) are dropped. `None` when anything
/// else is there, a letter say: guessing what was meant would import a
/// number the user never typed.
pub fn phone_digits(input: &str) -> Option<String> {
    let trimmed = input.trim();
    let rest = trimmed.strip_prefix('+').unwrap_or(trimmed);
    let mut digits = String::with_capacity(rest.len());
    for character in rest.chars() {
        match character {
            '0'..='9' => digits.push(character),
            ' ' | '\u{a0}' | '-' | '.' | '(' | ')' | '/' => {}
            _ => return None,
        }
    }
    Some(digits)
}

fn name_problem(first_name: &str, last_name: &str) -> Option<ContactProblem> {
    if first_name.trim().is_empty() {
        return Some(ContactProblem::FirstNameEmpty);
    }
    if first_name.trim().chars().count() > NAME_MAX_LENGTH {
        return Some(ContactProblem::FirstNameTooLong);
    }
    if last_name.trim().chars().count() > NAME_MAX_LENGTH {
        return Some(ContactProblem::LastNameTooLong);
    }
    None
}

/// What stops a new contact from being saved, or `None` when it can be.
pub fn new_contact_problem(
    first_name: &str,
    last_name: &str,
    phone: &str,
) -> Option<ContactProblem> {
    if let Some(problem) = name_problem(first_name, last_name) {
        return Some(problem);
    }
    let Some(digits) = phone_digits(phone) else {
        return Some(ContactProblem::PhoneNotANumber);
    };
    match digits.len() {
        0 => Some(ContactProblem::PhoneEmpty),
        n if n < PHONE_MIN_DIGITS => Some(ContactProblem::PhoneTooShort),
        n if n > PHONE_MAX_DIGITS => Some(ContactProblem::PhoneTooLong),
        _ => None,
    }
}

/// What stops an edited contact from being saved. The number is not part of
/// the form: it is the account's own and cannot be changed from here.
pub fn edit_contact_problem(first_name: &str, last_name: &str) -> Option<ContactProblem> {
    name_problem(first_name, last_name)
}

/// What the form's phone field starts with: the calling code of the
/// country TDLib places this connection in, so a local number only needs
/// its own digits. Empty when that is not known.
pub fn phone_prefill(calling_code: &str) -> String {
    let code: String = calling_code.chars().filter(char::is_ascii_digit).collect();
    if code.is_empty() {
        String::new()
    } else {
        format!("+{code} ")
    }
}

/// Whether `user` can be saved as a new contact from their profile or a
/// conversation: a real person, not this account, and not already one.
pub fn can_add(user: &User, my_id: UserId) -> bool {
    user.id != 0
        && my_id != 0
        && user.id != my_id
        && user.kind == UserKind::Regular
        && !user.is_contact
}

/// Whether `user` is a contact whose saved name can be changed, or who can
/// be removed from the list.
pub fn can_edit(user: &User, my_id: UserId) -> bool {
    is_listed(user, my_id)
}

/// Whether `user`'s card can be sent to a chat: a real person whose number
/// this account knows, this account included. A card carries the number
/// and the names only (`inputMessageContact` has no account in it), so a
/// card without the number would name nobody.
pub fn can_share(user: &User) -> bool {
    user.id != 0 && user.kind == UserKind::Regular && !user.phone_number.trim().is_empty()
}

// ---------------------------------------------------------------------------
// The contact menu
// ---------------------------------------------------------------------------

/// What the menu on a contact offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContactAction {
    SendMessage,
    VoiceCall,
    VideoCall,
    StartSecretChat,
    ViewProfile,
    Edit,
    Share,
    Delete,
}

impl ContactAction {
    pub fn id(self) -> &'static str {
        match self {
            ContactAction::SendMessage => "send-message",
            ContactAction::VoiceCall => "voice-call",
            ContactAction::VideoCall => "video-call",
            ContactAction::StartSecretChat => "start-secret-chat",
            ContactAction::ViewProfile => "view-profile",
            ContactAction::Edit => "edit",
            ContactAction::Share => "share",
            ContactAction::Delete => "delete",
        }
    }

    pub fn from_id(id: &str) -> Option<ContactAction> {
        CONTACT_ACTIONS.into_iter().find(|action| action.id() == id)
    }

    pub fn label(self) -> String {
        match self {
            ContactAction::SendMessage => t!("core-contact-send-message"),
            ContactAction::VoiceCall => t!("core-chat-voice-call"),
            ContactAction::VideoCall => t!("core-chat-video-call"),
            ContactAction::StartSecretChat => t!("core-chat-start-secret"),
            ContactAction::ViewProfile => t!("core-contact-view-profile"),
            ContactAction::Edit => t!("core-contact-edit"),
            ContactAction::Share => t!("core-contact-share"),
            ContactAction::Delete => t!("core-contact-delete"),
        }
    }

    /// The key that does the same on the focused contact. Enter sends a
    /// message, the row's own key; Delete is the same changeable key that
    /// deletes a message in the history.
    pub fn accelerator(self, keymap: &Keymap) -> Option<String> {
        match self {
            ContactAction::SendMessage => Some("Return".to_owned()),
            ContactAction::Delete => keymap.chord(Command::Delete).map(Chord::to_accelerator),
            ContactAction::VoiceCall
            | ContactAction::VideoCall
            | ContactAction::StartSecretChat
            | ContactAction::ViewProfile
            | ContactAction::Edit
            | ContactAction::Share => None,
        }
    }

    pub fn is_destructive(self) -> bool {
        matches!(self, ContactAction::Delete)
    }
}

const CONTACT_ACTIONS: [ContactAction; 8] = [
    ContactAction::SendMessage,
    ContactAction::VoiceCall,
    ContactAction::VideoCall,
    ContactAction::StartSecretChat,
    ContactAction::ViewProfile,
    ContactAction::Edit,
    ContactAction::Share,
    ContactAction::Delete,
];

/// The menu on one contact: reaching them first, then the record itself,
/// and Delete last on its own.
///
/// A deleted account can only be removed: there is nobody to write to or
/// call, and its card names nobody. A secret chat is offered to a regular
/// person only, as everywhere else (`secret::can_start_secret_chat`).
pub fn contact_menu(user: &User, my_id: UserId) -> Vec<MenuEntry<ContactAction>> {
    if !is_listed(user, my_id) {
        return Vec::new();
    }
    if user.kind == UserKind::Deleted {
        return vec![MenuEntry::Item(ContactAction::Delete)];
    }
    let mut entries = vec![MenuEntry::Item(ContactAction::SendMessage)];
    // A bot can be written to, never called, and has no secret chats.
    if user.kind == UserKind::Regular {
        entries.extend([
            MenuEntry::Item(ContactAction::VoiceCall),
            MenuEntry::Item(ContactAction::VideoCall),
            MenuEntry::Item(ContactAction::StartSecretChat),
        ]);
    }
    entries.push(MenuEntry::Separator);
    entries.push(MenuEntry::Item(ContactAction::ViewProfile));
    entries.push(MenuEntry::Item(ContactAction::Edit));
    if can_share(user) {
        entries.push(MenuEntry::Item(ContactAction::Share));
    }
    entries.push(MenuEntry::Separator);
    entries.push(MenuEntry::Item(ContactAction::Delete));
    entries
}

// ---------------------------------------------------------------------------
// The conversation's action bar
// ---------------------------------------------------------------------------

/// One button of the bar above a conversation (`chat.action_bar`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionBarButton {
    /// Opens the contact form for the chat's person.
    AddContact,
    /// `sharePhoneNumber` with the chat's person.
    SharePhoneNumber,
    /// Blocks the chat's person, after the usual question.
    Block,
    /// Opens the report walk for the chat.
    Report,
    /// Moves the chat out of the archive.
    Unarchive,
    /// `removeChatActionBar`: the bar goes, nothing else happens.
    Dismiss,
}

impl ActionBarButton {
    pub fn label(self, peer_first_name: &str) -> String {
        match self {
            ActionBarButton::AddContact if !peer_first_name.is_empty() => {
                t!("core-action-bar-add-contact-named", name = peer_first_name)
            }
            ActionBarButton::AddContact => t!("core-action-bar-add-contact"),
            ActionBarButton::SharePhoneNumber => t!("core-action-bar-share-phone"),
            ActionBarButton::Block => t!("core-chat-block-user"),
            ActionBarButton::Report => t!("core-action-bar-report-spam"),
            ActionBarButton::Unarchive => t!("core-chat-unarchive"),
            ActionBarButton::Dismiss => t!("core-action-bar-dismiss"),
        }
    }
}

/// The buttons a bar shows, in order. `is_private` is whether the chat has
/// one person on the other side: blocking and adding need someone to block
/// or add, and in a group the report is the whole bar. `chat.can_be_reported`
/// is deliberately not consulted: TDLib says the bar's report ignores it —
/// the bar itself is the permission.
///
/// The kinds about groups (members to invite, a join request) carry no
/// contact action, and their bar is only the way to dismiss it.
pub fn action_bar_buttons(bar: &ChatActionBar, is_private: bool) -> Vec<ActionBarButton> {
    let mut buttons = match bar {
        ChatActionBar::AddContact if is_private => vec![ActionBarButton::AddContact],
        ChatActionBar::SharePhoneNumber if is_private => vec![ActionBarButton::SharePhoneNumber],
        ChatActionBar::ReportAddBlock { can_unarchive } if is_private => {
            let mut buttons = Vec::new();
            if *can_unarchive {
                buttons.push(ActionBarButton::Unarchive);
            }
            buttons.extend([
                ActionBarButton::AddContact,
                ActionBarButton::Block,
                ActionBarButton::Report,
            ]);
            buttons
        }
        ChatActionBar::ReportSpam { can_unarchive } => {
            let mut buttons = Vec::new();
            if *can_unarchive {
                buttons.push(ActionBarButton::Unarchive);
            }
            buttons.push(ActionBarButton::Report);
            buttons
        }
        _ => Vec::new(),
    };
    buttons.push(ActionBarButton::Dismiss);
    buttons
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(id: UserId, first: &str, last: &str, presence: UserPresence) -> User {
        User {
            id,
            first_name: first.into(),
            last_name: last.into(),
            phone_number: "15550100".into(),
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

    fn ids(users: &[User]) -> Vec<UserId> {
        users.iter().map(|user| user.id).collect()
    }

    #[test]
    fn by_name_files_under_the_first_name_and_ignores_case() {
        let mut users = vec![
            user(1, "bob", "", UserPresence::Unknown),
            user(2, "", "Adams", UserPresence::Online),
            user(3, "Alice", "Zed", UserPresence::Unknown),
            user(4, "alice", "Young", UserPresence::Unknown),
        ];
        sort(&mut users, ContactSort::Name);
        assert_eq!(ids(&users), [2, 4, 3, 1]);
    }

    #[test]
    fn an_accented_name_is_filed_under_its_base_letter() {
        let mut users = vec![
            user(1, "Zeynep", "", UserPresence::Unknown),
            user(2, "Çağla", "", UserPresence::Unknown),
            user(3, "Ömer", "", UserPresence::Unknown),
            user(4, "Şule", "", UserPresence::Unknown),
            user(5, "Ümit", "", UserPresence::Unknown),
            user(6, "Émile", "", UserPresence::Unknown),
            user(7, "Can", "", UserPresence::Unknown),
            user(8, "Ozan", "", UserPresence::Unknown),
            user(9, "Işıl", "", UserPresence::Unknown),
            user(10, "Ilgaz", "", UserPresence::Unknown),
        ];
        sort(&mut users, ContactSort::Name);
        // Çağla (cagla) before Can, Ilgaz before Işıl (isil), Ömer (omer)
        // before Ozan; none of them after Zeynep.
        assert_eq!(ids(&users), [2, 7, 6, 10, 9, 3, 8, 4, 5, 1]);
    }

    #[test]
    fn names_alike_but_for_an_accent_put_the_plain_letter_first() {
        assert_eq!(cmp_folded("Çelal", "Celal"), Ordering::Greater);
        assert_eq!(cmp_folded("celal", "Celal"), Ordering::Equal);
        assert_eq!(cmp_folded("ΝΊΚΟΣ", "Νίκος"), Ordering::Equal);
    }

    #[test]
    fn by_last_seen_puts_the_online_first_and_the_vague_last() {
        let mut users = vec![
            user(1, "A", "", UserPresence::LastMonth),
            user(2, "B", "", UserPresence::Offline(100)),
            user(3, "C", "", UserPresence::Online),
            user(4, "D", "", UserPresence::Offline(500)),
            user(5, "E", "", UserPresence::Recently),
            user(6, "F", "", UserPresence::Unknown),
            user(7, "G", "", UserPresence::Online),
        ];
        sort(&mut users, ContactSort::LastSeen);
        assert_eq!(ids(&users), [3, 7, 4, 2, 5, 1, 6]);
        assert_eq!(online_count(&users), 2);
    }

    #[test]
    fn a_deleted_account_goes_last_in_either_order() {
        let mut gone = user(1, "Aaron", "", UserPresence::Online);
        gone.kind = UserKind::Deleted;
        for order in ContactSort::ALL {
            let mut users = vec![gone.clone(), user(2, "Zoe", "", UserPresence::Unknown)];
            sort(&mut users, order);
            assert_eq!(ids(&users), [2, 1], "{order:?}");
        }
    }

    #[test]
    fn equal_names_keep_a_fixed_order() {
        let mut users = vec![
            user(9, "Sam", "", UserPresence::Unknown),
            user(3, "Sam", "", UserPresence::Unknown),
        ];
        sort(&mut users, ContactSort::Name);
        assert_eq!(ids(&users), [3, 9]);
    }

    #[test]
    fn the_account_itself_is_never_listed() {
        let me = user(7, "Me", "", UserPresence::Online);
        assert!(!is_listed(&me, 7));
        assert!(is_listed(&me, 8));
        let mut stranger = user(8, "S", "", UserPresence::Online);
        stranger.is_contact = false;
        assert!(!is_listed(&stranger, 7));
    }

    #[test]
    fn a_phone_number_keeps_its_digits_and_drops_the_separators() {
        assert_eq!(
            phone_digits("+90 (555) 123-45.67").as_deref(),
            Some("905551234567")
        );
        assert_eq!(
            phone_digits(" 44 20/7946 0958 ").as_deref(),
            Some("442079460958")
        );
        assert_eq!(phone_digits("+90 555 12a"), None);
        assert_eq!(phone_digits("++90"), None);
    }

    #[test]
    fn the_new_contact_form_names_the_first_field_that_is_wrong() {
        use ContactProblem::*;
        assert_eq!(new_contact_problem("", "", ""), Some(FirstNameEmpty));
        assert_eq!(
            new_contact_problem("  ", "Smith", "+1 555 0100"),
            Some(FirstNameEmpty)
        );
        let long = "x".repeat(NAME_MAX_LENGTH + 1);
        assert_eq!(
            new_contact_problem(&long, "", "+15550100"),
            Some(FirstNameTooLong)
        );
        assert_eq!(
            new_contact_problem("Ann", &long, "+15550100"),
            Some(LastNameTooLong)
        );
        assert_eq!(new_contact_problem("Ann", "", ""), Some(PhoneEmpty));
        assert_eq!(new_contact_problem("Ann", "", " + "), Some(PhoneEmpty));
        // Doubled plus signs are not a number, however many digits follow.
        assert_eq!(new_contact_problem("Ann", "", "++"), Some(PhoneNotANumber));
        assert_eq!(
            new_contact_problem("Ann", "", "++90"),
            Some(PhoneNotANumber)
        );
        // The calling code the field starts with is not yet a number.
        assert_eq!(new_contact_problem("Ann", "", "+90 "), Some(PhoneTooShort));
        assert_eq!(
            new_contact_problem("Ann", "", "call me"),
            Some(PhoneNotANumber)
        );
        assert_eq!(
            new_contact_problem("Ann", "", "+90 12"),
            Some(PhoneTooShort)
        );
        assert_eq!(
            new_contact_problem("Ann", "", "+1234567890123456"),
            Some(PhoneTooLong)
        );
        assert_eq!(new_contact_problem("Ann", "", "+90 555 123 45 67"), None);
        let exact = "y".repeat(NAME_MAX_LENGTH);
        assert_eq!(edit_contact_problem(&exact, &exact), None);
        assert_eq!(edit_contact_problem("", "Smith"), Some(FirstNameEmpty));
    }

    #[test]
    fn the_phone_field_starts_with_the_calling_code() {
        assert_eq!(phone_prefill("90"), "+90 ");
        assert_eq!(phone_prefill("+44"), "+44 ");
        assert_eq!(phone_prefill(""), "");
    }

    #[test]
    fn only_a_person_who_is_not_a_contact_can_be_added() {
        let mut person = user(5, "P", "", UserPresence::Unknown);
        person.is_contact = false;
        assert!(can_add(&person, 1));
        assert!(!can_add(&person, 5), "oneself");
        assert!(!can_add(&person, 0), "before the account is known");
        let mut bot = person.clone();
        bot.kind = UserKind::Bot;
        assert!(!can_add(&bot, 1));
        assert!(!can_share(&bot));
        person.is_contact = true;
        assert!(!can_add(&person, 1));
        assert!(can_edit(&person, 1));
    }

    #[test]
    fn a_card_is_offered_only_for_a_known_number() {
        let mut hidden = user(5, "P", "", UserPresence::Unknown);
        hidden.phone_number.clear();
        assert!(!can_share(&hidden));
        assert!(!contact_menu(&hidden, 1).contains(&MenuEntry::Item(ContactAction::Share)));
        hidden.phone_number = "447700900123".into();
        assert!(can_share(&hidden));
    }

    #[test]
    fn a_contact_menu_reaches_the_person_then_the_record() {
        let contact = user(5, "P", "", UserPresence::Unknown);
        let actions: Vec<ContactAction> = contact_menu(&contact, 1)
            .iter()
            .filter_map(|entry| match entry {
                MenuEntry::Item(action) => Some(*action),
                _ => None,
            })
            .collect();
        assert_eq!(actions, CONTACT_ACTIONS);
        for action in CONTACT_ACTIONS {
            assert_eq!(ContactAction::from_id(action.id()), Some(action));
        }
        assert!(contact_menu(&contact, 5).is_empty());
    }

    #[test]
    fn a_bot_contact_is_written_to_and_never_called() {
        let mut bot = user(5, "Helper", "", UserPresence::Unknown);
        bot.kind = UserKind::Bot;
        let actions: Vec<ContactAction> = contact_menu(&bot, 1)
            .iter()
            .filter_map(|entry| match entry {
                MenuEntry::Item(action) => Some(*action),
                _ => None,
            })
            .collect();
        assert_eq!(
            actions,
            [
                ContactAction::SendMessage,
                ContactAction::ViewProfile,
                ContactAction::Edit,
                ContactAction::Delete
            ]
        );
    }

    #[test]
    fn nobody_is_listed_before_the_account_is_known() {
        let contact = user(5, "P", "", UserPresence::Unknown);
        assert!(!is_listed(&contact, 0));
    }

    #[test]
    fn a_deleted_contact_can_only_be_removed() {
        let mut gone = user(5, "", "", UserPresence::Unknown);
        gone.kind = UserKind::Deleted;
        assert_eq!(
            contact_menu(&gone, 1),
            vec![MenuEntry::Item(ContactAction::Delete)]
        );
    }

    #[test]
    fn the_delete_entry_names_the_delete_key_in_force() {
        let keymap = Keymap::default();
        assert_eq!(
            ContactAction::Delete.accelerator(&keymap).as_deref(),
            Some("Delete")
        );
        assert_eq!(
            ContactAction::SendMessage.accelerator(&keymap).as_deref(),
            Some("Return")
        );
        assert_eq!(ContactAction::Share.accelerator(&keymap), None);
    }

    #[test]
    fn a_private_bar_offers_what_its_kind_allows_and_always_a_dismiss() {
        use ActionBarButton::*;
        assert_eq!(
            action_bar_buttons(&ChatActionBar::AddContact, true),
            [AddContact, Dismiss]
        );
        assert_eq!(
            action_bar_buttons(&ChatActionBar::SharePhoneNumber, true),
            [SharePhoneNumber, Dismiss]
        );
        assert_eq!(
            action_bar_buttons(
                &ChatActionBar::ReportAddBlock {
                    can_unarchive: true
                },
                true
            ),
            [Unarchive, AddContact, Block, Report, Dismiss]
        );
        assert_eq!(
            action_bar_buttons(
                &ChatActionBar::ReportSpam {
                    can_unarchive: false
                },
                false
            ),
            [Report, Dismiss]
        );
        // Nobody to add in a group, whatever the bar says.
        assert_eq!(
            action_bar_buttons(&ChatActionBar::AddContact, false),
            [Dismiss]
        );
        assert_eq!(
            action_bar_buttons(&ChatActionBar::InviteMembers, false),
            [Dismiss]
        );
    }

    #[test]
    fn the_sort_preference_reads_back_from_its_id() {
        for order in ContactSort::ALL {
            assert_eq!(ContactSort::from_id(order.id()), Some(order));
            // The settings file spells it the same way.
            let written = serde_json::to_value(order).expect("serialized");
            assert_eq!(written, serde_json::Value::from(order.id()));
        }
        assert_eq!(ContactSort::from_id("by-height"), None);
    }
}
