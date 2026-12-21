//! What the keyboard shortcuts are called and how a chord is said — in the
//! Settings page that changes them, in the editor that captures one, and in
//! every description that tells the user which key does what.
//!
//! Every sentence that names a changeable key is built here from the keymap
//! in force, never written with the key in it: a description that still says
//! "Control R" after the user moved recording to another key is a control
//! that lies.

use tg_core::call::CallRefusal;
use tg_core::shortcuts::{Category, Chord, Command, Keymap};
use tg_i18n::t;

pub fn shortcut_category_label(category: Category) -> String {
    match category {
        Category::General => t!("shortcuts-category-general"),
        Category::Conversation => t!("shortcuts-category-conversation"),
        Category::History => t!("shortcuts-category-history"),
        Category::Calls => t!("shortcuts-category-calls"),
    }
}

/// What a command is called in the list of shortcuts.
pub fn shortcut_command_label(command: Command) -> String {
    match command {
        Command::NextTab => t!("shortcuts-command-next-tab"),
        Command::PreviousTab => t!("shortcuts-command-previous-tab"),
        Command::SearchChats => t!("shortcuts-command-search-chats"),
        Command::SearchConversation => t!("shortcuts-command-search-conversation"),
        Command::Attach => t!("shortcuts-command-attach"),
        Command::EmojiPicker => t!("shortcuts-command-emoji-picker"),
        Command::RecordVoice => t!("shortcuts-command-record-voice"),
        Command::PinnedMessages => t!("shortcuts-command-pinned-messages"),
        Command::RecentActions => t!("shortcuts-command-recent-actions"),
        Command::Reply => t!("shortcuts-command-reply"),
        Command::Edit => t!("shortcuts-command-edit"),
        Command::Forward => t!("shortcuts-command-forward"),
        Command::OpenComments => t!("shortcuts-command-open-comments"),
        Command::SelectMessages => t!("shortcuts-command-select-messages"),
        Command::Delete => t!("shortcuts-command-delete"),
        Command::CopyText => t!("shortcuts-command-copy-text"),
        Command::SaveFile => t!("shortcuts-command-save-file"),
        Command::RetrySend => t!("shortcuts-command-retry-send"),
        Command::ReadText => t!("shortcuts-command-read-text"),
        Command::JumpToNewest => t!("shortcuts-command-jump-to-newest"),
        Command::VoiceCall => t!("shortcuts-command-voice-call"),
        Command::VideoCall => t!("shortcuts-command-video-call"),
        Command::AnswerCall => t!("shortcuts-command-answer-call"),
        Command::DeclineCall => t!("shortcuts-command-decline-call"),
        Command::MuteMicrophone => t!("shortcuts-command-mute-microphone"),
        Command::ReturnToCall => t!("shortcuts-command-return-to-call"),
        Command::ShareScreen => t!("shortcuts-command-share-screen"),
        Command::MuteParticipant => t!("shortcuts-command-mute-participant"),
    }
}

/// How a chord is said: "Control Shift A". Modifiers in the order the
/// descriptions here have always used, and whole words, because "Ctrl" is
/// read letter by letter by more than one speech synthesizer.
pub fn chord_spoken(chord: &Chord) -> String {
    let mut words: Vec<String> = Vec::new();
    if chord.control {
        words.push(t!("shortcuts-modifier-control-spoken"));
    }
    if chord.alt {
        words.push(t!("shortcuts-modifier-alt"));
    }
    if chord.shift {
        words.push(t!("shortcuts-modifier-shift"));
    }
    words.push(key_spoken(chord.key()));
    words.join(" ")
}

/// How a chord is shown on screen: "Ctrl+Shift+A". Only the modifiers are
/// written differently from [`chord_spoken`]; the key is named the same way
/// in both, in the language in force ("Ctrl+Left", "Ctrl+Page Up", Turkish
/// "Ctrl+Sol ok"), because GDK's own spelling of it ("Page_Up",
/// "parenleft") is not what the keycap shows either.
pub fn chord_visible(chord: &Chord) -> String {
    let mut parts: Vec<String> = Vec::new();
    if chord.control {
        parts.push(t!("shortcuts-modifier-control"));
    }
    if chord.alt {
        parts.push(t!("shortcuts-modifier-alt"));
    }
    if chord.shift {
        parts.push(t!("shortcuts-modifier-shift"));
    }
    parts.push(key_spoken(chord.key()));
    parts.join("+")
}

/// A GDK key name as a person would say it, which is also the key half of
/// the chord shown on screen ([`chord_visible`]).
fn key_spoken(key: &str) -> String {
    if let Some(name) = key_name(key) {
        return name;
    }
    // Anything else is printed on the key as GDK names it: a letter or digit
    // (shown in capitals, as on the keycap), F1 to F24, or a rarer key. A
    // character GDK has no name for comes as its code point, which is said
    // as the character itself.
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(letter), None) => letter.to_uppercase().collect(),
        _ => match unnamed_character(key) {
            Some(letter) => letter.to_uppercase().collect(),
            None => key.replace('_', " "),
        },
    }
}

/// The character behind GDK's name for a key that types one but has no
/// keysym name of its own: `gdk_keyval_name` gives those as `U+0259`.
fn unnamed_character(key: &str) -> Option<char> {
    let code = u32::from_str_radix(key.strip_prefix("U+")?, 16).ok()?;
    char::from_u32(code).filter(|letter| !letter.is_control())
}

/// The name of a key that has one in the language in force, or `None` for
/// a key that is said as it is printed.
fn key_name(key: &str) -> Option<String> {
    let named = match key {
        "Return" => t!("shortcuts-key-enter"),
        "Page_Up" => t!("shortcuts-key-page-up"),
        "Page_Down" => t!("shortcuts-key-page-down"),
        "Home" => t!("shortcuts-key-home"),
        "End" => t!("shortcuts-key-end"),
        "Delete" => t!("shortcuts-key-delete"),
        "Left" => t!("shortcuts-key-left"),
        "Right" => t!("shortcuts-key-right"),
        "Up" => t!("shortcuts-key-up"),
        "Down" => t!("shortcuts-key-down"),
        "Print" => t!("shortcuts-key-print"),
        // Held with Control these two are shortcuts (`shortcuts::accepts`).
        "space" => t!("shortcuts-key-space"),
        "Tab" => t!("shortcuts-key-tab"),
        // No shortcut is ever put on these, but the keypad folds onto some
        // of them, and a chord is named here whatever key it holds.
        "Insert" => t!("shortcuts-key-insert"),
        "BackSpace" => t!("shortcuts-key-backspace"),
        "Escape" => t!("shortcuts-key-escape"),
        "Menu" => t!("shortcuts-key-menu"),
        "Pause" => t!("shortcuts-key-pause"),
        "comma" => t!("shortcuts-key-comma"),
        "period" => t!("shortcuts-key-period"),
        "slash" => t!("shortcuts-key-slash"),
        "backslash" => t!("shortcuts-key-backslash"),
        "minus" => t!("shortcuts-key-minus"),
        "equal" => t!("shortcuts-key-equal"),
        "plus" => t!("shortcuts-key-plus"),
        "semicolon" => t!("shortcuts-key-semicolon"),
        "colon" => t!("shortcuts-key-colon"),
        "apostrophe" => t!("shortcuts-key-apostrophe"),
        "quotedbl" => t!("shortcuts-key-quote"),
        "grave" => t!("shortcuts-key-grave"),
        "asciitilde" => t!("shortcuts-key-tilde"),
        "bracketleft" => t!("shortcuts-key-left-bracket"),
        "bracketright" => t!("shortcuts-key-right-bracket"),
        "braceleft" => t!("shortcuts-key-left-brace"),
        "braceright" => t!("shortcuts-key-right-brace"),
        "parenleft" => t!("shortcuts-key-left-parenthesis"),
        "parenright" => t!("shortcuts-key-right-parenthesis"),
        "less" => t!("shortcuts-key-less"),
        "greater" => t!("shortcuts-key-greater"),
        "question" => t!("shortcuts-key-question"),
        "exclam" => t!("shortcuts-key-exclamation"),
        "at" => t!("shortcuts-key-at"),
        "numbersign" => t!("shortcuts-key-number-sign"),
        "dollar" => t!("shortcuts-key-dollar"),
        "percent" => t!("shortcuts-key-percent"),
        "asciicircum" => t!("shortcuts-key-caret"),
        "ampersand" => t!("shortcuts-key-ampersand"),
        "asterisk" => t!("shortcuts-key-asterisk"),
        "underscore" => t!("shortcuts-key-underscore"),
        "bar" => t!("shortcuts-key-bar"),
        // The capital of `i` is İ in Turkish: the letter's name is the
        // language's, or a Turkish reader hears the key beside it (ı).
        "i" => t!("shortcuts-key-i"),
        // Letters outside ASCII reach this as GDK's names for them, which no
        // one would recognise read aloud. These are the Turkish Q letters and
        // the commonest Western European ones. Unlike `i` above, each is
        // written the same way in every language, so none of them is
        // wording. Each is the capital printed on the keycap, except two:
        "ccedilla" => "Ç".to_owned(),
        "gbreve" => "Ğ".to_owned(),
        // The dotless ı stays small: its capital is I, which outside Turkish
        // names the `i` key beside it.
        "idotless" => "ı".to_owned(),
        "odiaeresis" => "Ö".to_owned(),
        "scedilla" => "Ş".to_owned(),
        "udiaeresis" => "Ü".to_owned(),
        "adiaeresis" => "Ä".to_owned(),
        // ß stays small, as on the German keycap: its capital is usually
        // written SS, which reads as two keys.
        "ssharp" => "ß".to_owned(),
        "eacute" => "É".to_owned(),
        "egrave" => "È".to_owned(),
        "agrave" => "À".to_owned(),
        "ntilde" => "Ñ".to_owned(),
        "aring" => "Å".to_owned(),
        "ae" => "Æ".to_owned(),
        "oslash" => "Ø".to_owned(),
        _ => return None,
    };
    Some(named)
}

/// The chord a command has, said, or `None` when it has none.
fn spoken(keymap: &Keymap, command: Command) -> Option<String> {
    keymap.chord(command).map(chord_spoken)
}

/// One row of a category's list. The row is the whole sentence: the
/// command, its key, and — only when it differs — the default, so a changed
/// shortcut is recognisable as changed without opening it.
pub fn shortcut_row_label(keymap: &Keymap, command: Command) -> String {
    let label = shortcut_command_label(command);
    let default = || chord_spoken(&command.default_chord());
    match spoken(keymap, command) {
        Some(chord) if keymap.is_default(command) => {
            t!("shortcuts-row", command = label, chord = chord)
        }
        Some(chord) => t!(
            "shortcuts-row-changed",
            command = label,
            chord = chord,
            default = default()
        ),
        // A command without a key is never at its default: every default is
        // a key.
        None => t!("shortcuts-row-none", command = label, default = default()),
    }
}

/// The key half of a row, for its visible line.
pub fn shortcut_row_value(keymap: &Keymap, command: Command) -> String {
    keymap
        .chord(command)
        .map(chord_visible)
        .unwrap_or_else(|| t!("shortcuts-no-shortcut"))
}

/// One row of the list of categories: its name, how many shortcuts it holds
/// and how many of them the user has changed.
pub fn shortcut_category_row_label(keymap: &Keymap, category: Category) -> String {
    let commands = category.commands();
    let changed = commands
        .iter()
        .filter(|command| !keymap.is_default(**command))
        .count();
    let name = shortcut_category_label(category);
    let count = commands.len();
    match changed {
        0 => t!("shortcuts-category-row", category = name, count = count),
        changed => t!(
            "shortcuts-category-row-changed",
            category = name,
            count = count,
            changed = changed
        ),
    }
}

/// Said when the editor opens. The rule for which keys count is said here,
/// once, because a refused key is ignored in silence afterwards.
pub fn shortcut_capture_prompt(command: Command) -> String {
    let label = shortcut_command_label(command);
    let default = chord_spoken(&command.default_chord());
    if command.takes_plain_keys() {
        t!(
            "shortcuts-capture-prompt",
            command = label,
            default = default
        )
    } else {
        t!(
            "shortcuts-capture-prompt-modified",
            command = label,
            default = default
        )
    }
}

/// Said once when a chord is pressed in the editor. Names what the key does
/// elsewhere, because confirming it changes that too.
pub fn shortcut_held(keymap: &Keymap, command: Command, chord: &Chord) -> String {
    let mut sentences = vec![t!("shortcuts-held", chord = chord_spoken(chord))];
    let losers = keymap.conflicts(command, chord);
    if !losers.is_empty() {
        sentences.push(t!(
            "shortcuts-held-takes",
            commands = join_labels(&losers),
            count = losers.len()
        ));
    }
    let shared = keymap.shares(command, chord);
    if !shared.is_empty() {
        let others = join_labels(&shared);
        let count = shared.len();
        sentences.push(if command.heard_only_during_calls() {
            t!(
                "shortcuts-held-shared-outside-calls",
                commands = others,
                count = count
            )
        } else {
            t!(
                "shortcuts-held-shared-during-calls",
                commands = others,
                count = count
            )
        });
    }
    sentences.push(t!("shortcuts-held-confirm"));
    sentences.join(" ")
}

/// Said after a change, when it took the key from something else. Nothing
/// is said otherwise: the row focus returns to already reads the new key.
pub fn shortcut_taken_from(losers: &[Command]) -> Option<String> {
    match losers {
        [] => None,
        losers => Some(t!(
            "shortcuts-taken-from",
            commands = join_labels(losers),
            count = losers.len()
        )),
    }
}

/// Said after Enter restored a command's default in the editor.
pub fn shortcut_restored(command: Command, losers: &[Command]) -> String {
    let label = shortcut_command_label(command);
    let chord = chord_spoken(&command.default_chord());
    match shortcut_taken_from(losers) {
        None => t!("shortcuts-restored", command = label, chord = chord),
        Some(taken) => t!(
            "shortcuts-restored-taking",
            command = label,
            chord = chord,
            taken = taken
        ),
    }
}

/// Said when a confirmed chord is refused after all and nothing changed:
/// the editor stays open, waiting for another.
pub fn shortcut_refused(command: Command, chord: &Chord) -> String {
    t!(
        "shortcuts-refused",
        chord = chord_spoken(chord),
        command = shortcut_command_label(command)
    )
}

pub fn shortcuts_reset_all_heading() -> String {
    t!("shortcuts-reset-all-heading")
}

pub fn shortcuts_reset_all_body() -> String {
    t!("shortcuts-reset-all-body")
}

/// Said after Reset all, or instead of asking when there is nothing to reset.
pub fn shortcuts_reset_all_done(changed_anything: bool) -> String {
    if changed_anything {
        t!("shortcuts-reset-all-done")
    } else {
        t!("shortcuts-reset-all-nothing")
    }
}

/// "Reply, Edit and Forward": command names as one list.
///
/// Every sentence that takes the list names at least one command, so a
/// caller decides what to say when there is none (usually nothing) before it
/// asks: an empty list would leave a sentence that names nothing.
fn join_labels(commands: &[Command]) -> String {
    debug_assert!(
        !commands.is_empty(),
        "join_labels: a sentence needs at least one command to name"
    );
    let labels: Vec<String> = commands
        .iter()
        .map(|command| shortcut_command_label(*command))
        .collect();
    match labels.as_slice() {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => t!(
            "shortcuts-list",
            items = init.join(", "),
            last = last.as_str()
        ),
    }
}

/// "Shortcut: Control Shift M" for a button's description, or nothing when
/// the command has no key.
pub fn shortcut_hint(keymap: &Keymap, command: Command) -> String {
    spoken(keymap, command)
        .map(|chord| t!("shortcuts-hint", chord = chord))
        .unwrap_or_default()
}

/// The history list's description: its fixed keys and every changeable one
/// the user still has.
pub fn history_key_description(keymap: &Keymap) -> String {
    let key = |command: Command| spoken(keymap, command);
    let clauses: Vec<String> = [
        Some(t!("shortcuts-history-move")),
        key(Command::Reply).map(|chord| t!("shortcuts-history-reply", chord = chord)),
        key(Command::Edit).map(|chord| t!("shortcuts-history-edit", chord = chord)),
        key(Command::Forward).map(|chord| t!("shortcuts-history-forward", chord = chord)),
        key(Command::OpenComments)
            .map(|chord| t!("shortcuts-history-open-comments", chord = chord)),
        Some(t!("shortcuts-history-space")),
        key(Command::SelectMessages)
            .map(|chord| t!("shortcuts-history-select-messages", chord = chord)),
        key(Command::Delete).map(|chord| t!("shortcuts-history-delete", chord = chord)),
        key(Command::CopyText).map(|chord| t!("shortcuts-history-copy-text", chord = chord)),
        key(Command::SaveFile).map(|chord| t!("shortcuts-history-save-file", chord = chord)),
        key(Command::RecordVoice).map(|chord| t!("shortcuts-history-record-voice", chord = chord)),
        key(Command::RetrySend).map(|chord| t!("shortcuts-history-retry-send", chord = chord)),
        key(Command::ReadText).map(|chord| t!("shortcuts-history-read-text", chord = chord)),
        Some(t!("shortcuts-history-enter")),
        key(Command::JumpToNewest)
            .map(|chord| t!("shortcuts-history-jump-to-newest", chord = chord)),
    ]
    .into_iter()
    .flatten()
    .collect();
    t!("shortcuts-history-description", keys = clauses.join(", "))
}

/// The chat list's description: its fixed keys, and the selection key while
/// the user still has one.
pub fn chat_list_key_description(keymap: &Keymap) -> String {
    match spoken(keymap, Command::SelectMessages) {
        Some(chord) => t!("shortcuts-chat-list-keys-select", chord = chord),
        None => t!("chat-list-keys"),
    }
}

/// What Space on a message that has nothing to play says outside selection
/// mode: how to start selecting, with the key in force, or with the menu's
/// Select when the user has taken the key away.
pub fn selection_mode_hint(keymap: &Keymap) -> String {
    match spoken(keymap, Command::SelectMessages) {
        Some(chord) => t!("shortcuts-selection-hint-key", chord = chord),
        None => t!("shortcuts-selection-hint"),
    }
}

/// The Attach button's description.
pub fn attach_button_description(keymap: &Keymap) -> String {
    match spoken(keymap, Command::Attach) {
        Some(chord) => t!("shortcuts-attach-description-key", chord = chord),
        None => t!("shortcuts-attach-description"),
    }
}

/// The record button's description.
pub fn record_button_description(keymap: &Keymap) -> String {
    match spoken(keymap, Command::RecordVoice) {
        Some(chord) => t!("shortcuts-record-description-key", chord = chord),
        None => t!("shortcuts-record-description"),
    }
}

/// The status while a voice message is being recorded.
pub fn recording_status(keymap: &Keymap) -> String {
    match spoken(keymap, Command::RecordVoice) {
        Some(chord) => t!("shortcuts-recording-status-key", chord = chord),
        None => t!("shortcuts-recording-status"),
    }
}

/// The emoji button's description.
pub fn emoji_button_description(keymap: &Keymap) -> String {
    match spoken(keymap, Command::EmojiPicker) {
        Some(chord) => t!("shortcuts-emoji-description-key", chord = chord),
        None => t!("shortcuts-emoji-description"),
    }
}

/// A channel post's hint for reaching its comments.
pub fn comments_hint(keymap: &Keymap) -> String {
    match spoken(keymap, Command::OpenComments) {
        Some(chord) => t!("shortcuts-comments-hint-key", chord = chord),
        None => t!("shortcuts-comments-hint"),
    }
}

/// The footer of a message that failed to send. It names a way to retry
/// only when TDLib can retry the send (`can_retry`), as the message menu
/// offers one only then.
pub fn failed_send_footer(keymap: &Keymap, can_retry: bool) -> String {
    if !can_retry {
        return t!("shortcuts-failed-send-no-retry");
    }
    match spoken(keymap, Command::RetrySend) {
        Some(chord) => t!("shortcuts-failed-send-key", chord = chord),
        None => t!("shortcuts-failed-send"),
    }
}

/// Said when Escape leaves a call window for Lingram.
pub fn call_still_running(keymap: &Keymap) -> String {
    match spoken(keymap, Command::ReturnToCall) {
        Some(chord) => t!("shortcuts-call-still-running-key", chord = chord),
        None => t!("shortcuts-call-still-running"),
    }
}

/// The conversation header's Voice call button.
pub fn voice_call_button_description(keymap: &Keymap) -> String {
    match spoken(keymap, Command::VoiceCall) {
        Some(chord) => t!("shortcuts-voice-call-description-key", chord = chord),
        None => t!("shortcuts-voice-call-description"),
    }
}

/// The conversation header's Video call button.
pub fn video_call_button_description(keymap: &Keymap) -> String {
    match spoken(keymap, Command::VideoCall) {
        Some(chord) => t!("shortcuts-video-call-description-key", chord = chord),
        None => t!("shortcuts-video-call-description"),
    }
}

/// The conversation header's video-chat button, whose label already says
/// what it does: the Voice call key does the same from anywhere.
pub fn video_chat_button_description(keymap: &Keymap) -> String {
    shortcut_hint(keymap, Command::VoiceCall)
}

/// Said when a call would start while another is running; the running
/// call's window comes up with it.
pub fn call_already_running() -> String {
    t!("shortcuts-call-already-running")
}

/// Said when a start-call key finds nothing to call, naming the reason.
pub fn call_refusal(refusal: CallRefusal, keymap: &Keymap) -> String {
    match refusal {
        CallRefusal::NoChat => t!("shortcuts-call-refusal-no-chat"),
        CallRefusal::SavedMessages => t!("shortcuts-call-refusal-saved-messages"),
        CallRefusal::Bot => t!("shortcuts-call-refusal-bot"),
        CallRefusal::DeletedAccount => t!("shortcuts-call-refusal-deleted-account"),
        CallRefusal::PersonNotLoaded => t!("shortcuts-call-refusal-person-not-loaded"),
        CallRefusal::SecretChat => t!("shortcuts-call-refusal-secret-chat"),
        CallRefusal::NoVideoChat => t!("shortcuts-call-refusal-no-video-chat"),
        CallRefusal::VideoChatHasNoCamera => match spoken(keymap, Command::VoiceCall) {
            Some(chord) => t!("shortcuts-call-refusal-no-camera-key", chord = chord),
            None => t!("shortcuts-call-refusal-no-camera"),
        },
    }
}

/// The video chat's participant list description.
pub fn participants_description(keymap: &Keymap) -> String {
    match spoken(keymap, Command::MuteParticipant) {
        Some(chord) => t!("shortcuts-participants-description-key", chord = chord),
        None => t!("shortcuts-participants-description"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tg_core::shortcuts::Overrides;

    fn chord(text: &str) -> Chord {
        Chord::parse(text).expect("valid chord")
    }

    #[test]
    fn a_chord_is_said_in_whole_words() {
        assert_eq!(chord_spoken(&chord("<Control><Shift>a")), "Control Shift A");
        assert_eq!(chord_spoken(&chord("<Control>Return")), "Control Enter");
        assert_eq!(chord_spoken(&chord("<Alt>Page_Down")), "Alt Page Down");
        assert_eq!(chord_spoken(&chord("F5")), "F5");
        assert_eq!(chord_spoken(&chord("<Control>period")), "Control Period");
        assert_eq!(chord_visible(&chord("<Control><Shift>a")), "Ctrl+Shift+A");
        assert_eq!(chord_spoken(&chord("<Alt>scedilla")), "Alt Ş");
        assert_eq!(chord_spoken(&chord("<Control>KP_Add")), "Control Plus");
    }

    /// Every key the chord normalises to is said by its name, never by
    /// GDK's spelling of it, and in the language in force.
    #[test]
    fn keys_gdk_spells_its_own_way_are_named() {
        assert_eq!(chord_spoken(&chord("<Control>KP_Space")), "Control Space");
        assert_eq!(chord_spoken(&chord("<Control>KP_Insert")), "Control Insert");
        assert_eq!(chord_spoken(&chord("<Shift>ISO_Left_Tab")), "Shift Tab");
        assert_eq!(
            chord_spoken(&chord("<Control>BackSpace")),
            "Control Backspace"
        );
        assert_eq!(chord_spoken(&chord("<Alt>Escape")), "Alt Escape");
        assert_eq!(chord_spoken(&chord("<Control>Menu")), "Control Menu");
        assert_eq!(chord_visible(&chord("<Control>Pause")), "Ctrl+Pause");
        // A character with no keysym name is said as the character.
        assert_eq!(chord_spoken(&chord("<Alt>U+0259")), "Alt Ə");
        assert_eq!(chord_spoken(&chord("<Alt>U+0007")), "Alt U+0007");
        assert_eq!(
            chord_spoken(&chord("<Control>Scroll_Lock")),
            "Control Scroll Lock"
        );
        tg_i18n::with_language("tr", || {
            assert_eq!(chord_spoken(&chord("<Control>KP_Space")), "Kontrol Boşluk");
            assert_eq!(chord_spoken(&chord("<Alt>Escape")), "Alt Esc");
            assert_eq!(chord_spoken(&chord("<Control>Menu")), "Kontrol Menü");
        });
    }

    #[test]
    fn a_row_names_the_default_only_when_it_differs() {
        let defaults = Keymap::default();
        assert_eq!(shortcut_row_label(&defaults, Command::Reply), "Reply: R");

        let mut overrides = Overrides::default();
        overrides.assign(Command::Reply, chord("<Control>k"));
        let changed = Keymap::new(&overrides);
        assert_eq!(
            shortcut_row_label(&changed, Command::Reply),
            "Reply: Control K. Default R"
        );
        assert_eq!(
            shortcut_row_label(&changed, Command::SearchChats),
            "Search chats: no shortcut. Default Control K"
        );
        assert_eq!(
            shortcut_category_row_label(&changed, Category::General),
            "General, 4 shortcuts, 1 changed"
        );
        assert_eq!(
            shortcut_category_row_label(&defaults, Category::History),
            "Message history, 11 shortcuts"
        );
    }

    #[test]
    fn a_refused_chord_says_nothing_changed_in_both_languages() {
        let refused = || shortcut_refused(Command::SearchChats, &chord("Delete"));
        assert_eq!(
            refused(),
            "Delete cannot be the shortcut for Search chats. Nothing was changed; \
             press another shortcut, or Escape to cancel."
        );
        tg_i18n::with_language("tr", || {
            assert!(refused().starts_with("Delete, "), "{}", refused());
            assert!(refused().contains("Hiçbir şey değişmedi"), "{}", refused());
        });
    }

    #[test]
    fn the_prompt_states_the_rule_a_refused_key_will_not() {
        let prompt = shortcut_capture_prompt(Command::SearchChats);
        assert!(prompt.contains("Control or Alt"), "{prompt}");
        assert_eq!(
            prompt,
            t!(
                "shortcuts-capture-prompt-modified",
                command = shortcut_command_label(Command::SearchChats),
                default = "Control K"
            )
        );
        let prompt = shortcut_capture_prompt(Command::Reply);
        assert!(!prompt.contains("Control or Alt"), "{prompt}");
        assert_eq!(
            prompt,
            t!(
                "shortcuts-capture-prompt",
                command = shortcut_command_label(Command::Reply),
                default = "R"
            )
        );
    }

    /// The history list's key help is its description, the first thing
    /// Orca reads about the keys there. Every key is in it, in a fixed
    /// order, with the chord the user has; a command whose key another one
    /// took drops out, and nothing else changes.
    #[test]
    fn the_history_help_names_every_key_in_order() {
        let help = |reply: Option<&str>, edit: &str| {
            let mut keys = vec![t!("shortcuts-history-move")];
            keys.extend(reply.map(|chord| t!("shortcuts-history-reply", chord = chord)));
            keys.extend([
                t!("shortcuts-history-edit", chord = edit),
                t!("shortcuts-history-forward", chord = "F"),
                t!("shortcuts-history-open-comments", chord = "C"),
                t!("shortcuts-history-space"),
                t!("shortcuts-history-select-messages", chord = "Control Space"),
                t!("shortcuts-history-delete", chord = "Delete"),
                t!("shortcuts-history-copy-text", chord = "Control C"),
                t!("shortcuts-history-save-file", chord = "Control S"),
                t!("shortcuts-history-record-voice", chord = "Control R"),
                t!("shortcuts-history-retry-send", chord = "F5"),
                t!("shortcuts-history-read-text", chord = "Control Enter"),
                t!("shortcuts-history-enter"),
                t!("shortcuts-history-jump-to-newest", chord = "Control End"),
            ]);
            t!("shortcuts-history-description", keys = keys.join(", "))
        };
        assert_eq!(
            history_key_description(&Keymap::default()),
            help(Some("R"), "E")
        );
        let mut overrides = Overrides::default();
        assert_eq!(
            overrides.assign(Command::Edit, chord("r")),
            Some(vec![Command::Reply])
        );
        assert_eq!(
            history_key_description(&Keymap::new(&overrides)),
            help(None, "R")
        );
    }

    #[test]
    fn a_held_chord_says_what_it_takes_and_what_it_shares() {
        let keymap = Keymap::default();
        assert_eq!(
            shortcut_held(&keymap, Command::Reply, &chord("q")),
            "Q. Enter confirms, Escape cancels."
        );
        let taking = shortcut_held(&keymap, Command::Reply, &chord("<Control>k"));
        assert!(taking.contains("shortcut for Search chats now"), "{taking}");
        assert!(
            taking.contains("which will be left without one"),
            "{taking}"
        );
        let search = shortcut_command_label(Command::SearchChats);
        assert_eq!(
            taking,
            [
                t!("shortcuts-held", chord = "Control K"),
                t!("shortcuts-held-takes", commands = search.clone(), count = 1),
                t!("shortcuts-held-confirm"),
            ]
            .join(" ")
        );
        let sharing = shortcut_held(&keymap, Command::MuteMicrophone, &chord("<Control>k"));
        assert!(
            sharing.contains("Outside calls it stays the shortcut for Search chats"),
            "{sharing}"
        );
        assert_eq!(
            sharing,
            [
                t!("shortcuts-held", chord = "Control K"),
                t!(
                    "shortcuts-held-shared-outside-calls",
                    commands = search,
                    count = 1
                ),
                t!("shortcuts-held-confirm"),
            ]
            .join(" ")
        );
        let shared = shortcut_held(&keymap, Command::EmojiPicker, &chord("<Control><Shift>m"));
        assert!(
            shared.contains("During a call it is the shortcut for Mute or unmute"),
            "{shared}"
        );
        // Starting a call is listed with the calls but heard outside them,
        // so it is the everyday command of the two.
        let starting = shortcut_held(&keymap, Command::VoiceCall, &chord("<Control><Shift>m"));
        assert!(
            starting.contains("During a call it is the shortcut for Mute or unmute"),
            "{starting}"
        );
        let prompt = shortcut_capture_prompt(Command::VideoCall);
        assert!(prompt.contains("Control or Alt"), "{prompt}");
        assert!(prompt.contains("Alt Shift V"), "{prompt}");
    }

    #[test]
    fn the_call_keys_are_named_where_the_calls_are() {
        let defaults = Keymap::default();
        assert_eq!(
            shortcut_row_label(&defaults, Command::VoiceCall),
            "Voice call, or a group's video chat: Alt V"
        );
        assert_eq!(
            voice_call_button_description(&defaults),
            "Calls this person without video. Shortcut: Alt V"
        );
        assert_eq!(
            video_call_button_description(&defaults),
            "Calls this person with the camera enabled. Shortcut: Alt Shift V"
        );
        assert_eq!(video_chat_button_description(&defaults), "Shortcut: Alt V");
        assert_eq!(
            call_refusal(CallRefusal::VideoChatHasNoCamera, &defaults),
            "Video chats have no camera in Lingram. Alt V goes to this chat's video chat"
        );

        let mut overrides = Overrides::default();
        overrides.assign(Command::Reply, chord("<Alt>v"));
        let changed = Keymap::new(&overrides);
        assert_eq!(
            voice_call_button_description(&changed),
            "Calls this person without video"
        );
        assert_eq!(video_chat_button_description(&changed), "");
        assert!(!call_refusal(CallRefusal::VideoChatHasNoCamera, &changed).contains("Alt"));
    }

    #[test]
    fn taking_a_key_from_several_commands_is_said_in_the_plural() {
        assert_eq!(
            t!(
                "shortcuts-held-takes",
                commands = join_labels(&[Command::Reply, Command::Edit]),
                count = 2
            ),
            "It is the shortcut for Reply and Edit now, which will all be left without one."
        );
    }

    #[test]
    fn losing_a_shortcut_is_said_and_keeping_one_is_not() {
        assert_eq!(shortcut_taken_from(&[]), None);
        assert_eq!(
            shortcut_taken_from(&[Command::Edit]).as_deref(),
            Some("Edit has no shortcut now")
        );
        assert_eq!(
            shortcut_taken_from(&[Command::Edit, Command::Forward]).as_deref(),
            Some("Edit and Forward have no shortcut now")
        );
        assert_eq!(
            shortcut_taken_from(&[Command::Reply, Command::Edit, Command::Forward]).as_deref(),
            Some("Reply, Edit and Forward have no shortcut now")
        );
        assert_eq!(
            shortcut_restored(Command::Reply, &[Command::Forward]),
            "Reply is back to R. Forward has no shortcut now."
        );
    }

    /// The descriptions say the keys the user has, and leave out a command
    /// that has none rather than naming a key that does nothing.
    #[test]
    fn descriptions_follow_the_keymap() {
        let defaults = Keymap::default();
        let history = history_key_description(&defaults);
        assert!(history.contains("R replies"), "{history}");
        assert!(
            history.contains("Control End jumps to the newest"),
            "{history}"
        );
        assert_eq!(
            record_button_description(&defaults),
            "Control R starts recording, Control R again sends it, Escape cancels it"
        );
        assert_eq!(
            shortcut_hint(&defaults, Command::MuteMicrophone),
            "Shortcut: Control Shift M"
        );

        let mut overrides = Overrides::default();
        overrides.assign(Command::Edit, chord("r"));
        overrides.assign(Command::RecordVoice, chord("<Alt>v"));
        let changed = Keymap::new(&overrides);
        let history = history_key_description(&changed);
        assert!(!history.contains("replies"), "{history}");
        assert!(history.contains("R edits"), "{history}");
        assert!(history.contains("Alt V records"), "{history}");
        assert!(recording_status(&changed).contains("Alt V sends it"));
    }

    /// A failed message's footer follows the time in its narration, joined
    /// by a comma: it names the retry key the user has, or, with none, where
    /// the retry is instead.
    #[test]
    fn the_failed_send_footer_names_the_retry_key() {
        let defaults = Keymap::default();
        let mut overrides = Overrides::default();
        overrides.assign(Command::SaveFile, chord("F5"));
        let without = Keymap::new(&overrides);
        assert_eq!(
            failed_send_footer(&defaults, true),
            "not sent, press F5 to retry"
        );
        assert_eq!(
            failed_send_footer(&without, true),
            "not sent, retry it from the message menu"
        );
        // A send TDLib will not retry is not offered again anywhere.
        for keymap in [&defaults, &without] {
            assert_eq!(
                failed_send_footer(keymap, false),
                t!("shortcuts-failed-send-no-retry")
            );
            assert!(!failed_send_footer(keymap, false).contains("retry"));
        }
        tg_i18n::with_language("tr", || {
            assert_eq!(
                failed_send_footer(&defaults, true),
                "gönderilmedi, yeniden denemek için F5 kısayoluna basın"
            );
            assert_eq!(
                failed_send_footer(&without, true),
                "gönderilmedi, mesaj menüsünden yeniden gönderebilirsiniz"
            );
        });
    }

    /// Each button's description names the key its command has, and with
    /// none says only how else it opens, rather than naming a key that does
    /// nothing.
    #[test]
    fn button_descriptions_name_the_key_their_command_has() {
        let defaults = Keymap::default();
        let key = |command: Command| chord_spoken(defaults.chord(command).expect("a default"));
        // The keymap after some other command took `command`'s key: the
        // user moved it, so no sentence may still name it.
        let taken_from = |command: Command| -> Keymap {
            let chord = defaults.chord(command).expect("a default").clone();
            Command::ALL
                .into_iter()
                .filter(|taker| *taker != command)
                .find_map(|taker| {
                    let mut overrides = Overrides::default();
                    (overrides.assign(taker, chord.clone()) == Some(vec![command]))
                        .then(|| Keymap::new(&overrides))
                })
                .unwrap_or_else(|| panic!("no command can take {command:?}'s key"))
        };
        type Describe = fn(&Keymap) -> String;
        type WithKey = fn(String) -> String;
        let descriptions: [(Command, Describe, WithKey, String); 12] = [
            (
                Command::EmojiPicker,
                emoji_button_description,
                |chord| t!("shortcuts-emoji-description-key", chord = chord),
                t!("shortcuts-emoji-description"),
            ),
            (
                Command::Attach,
                attach_button_description,
                |chord| t!("shortcuts-attach-description-key", chord = chord),
                t!("shortcuts-attach-description"),
            ),
            (
                Command::MuteParticipant,
                participants_description,
                |chord| t!("shortcuts-participants-description-key", chord = chord),
                t!("shortcuts-participants-description"),
            ),
            (
                Command::SelectMessages,
                chat_list_key_description,
                |chord| t!("shortcuts-chat-list-keys-select", chord = chord),
                t!("chat-list-keys"),
            ),
            (
                Command::SelectMessages,
                selection_mode_hint,
                |chord| t!("shortcuts-selection-hint-key", chord = chord),
                t!("shortcuts-selection-hint"),
            ),
            (
                Command::RecordVoice,
                record_button_description,
                |chord| t!("shortcuts-record-description-key", chord = chord),
                t!("shortcuts-record-description"),
            ),
            (
                Command::RecordVoice,
                recording_status,
                |chord| t!("shortcuts-recording-status-key", chord = chord),
                t!("shortcuts-recording-status"),
            ),
            (
                Command::OpenComments,
                comments_hint,
                |chord| t!("shortcuts-comments-hint-key", chord = chord),
                t!("shortcuts-comments-hint"),
            ),
            (
                Command::ReturnToCall,
                call_still_running,
                |chord| t!("shortcuts-call-still-running-key", chord = chord),
                t!("shortcuts-call-still-running"),
            ),
            (
                Command::VoiceCall,
                voice_call_button_description,
                |chord| t!("shortcuts-voice-call-description-key", chord = chord),
                t!("shortcuts-voice-call-description"),
            ),
            (
                Command::VideoCall,
                video_call_button_description,
                |chord| t!("shortcuts-video-call-description-key", chord = chord),
                t!("shortcuts-video-call-description"),
            ),
            (
                Command::RetrySend,
                |keymap| failed_send_footer(keymap, true),
                |chord| t!("shortcuts-failed-send-key", chord = chord),
                t!("shortcuts-failed-send"),
            ),
        ];
        for (command, describe, with_key, without_key) in descriptions {
            assert_eq!(describe(&defaults), with_key(key(command)), "{command:?}");
            let without = taken_from(command);
            assert_eq!(without.chord(command), None, "{command:?}");
            assert_eq!(describe(&without), without_key, "{command:?}");
        }
    }

    /// Each command is its own row on the Settings page: two with one name
    /// could not be told apart by ear.
    #[test]
    fn every_command_has_a_name_of_its_own() {
        let mut seen = std::collections::BTreeMap::new();
        for command in Command::ALL {
            let label = shortcut_command_label(command);
            assert!(!label.trim().is_empty(), "{command:?}");
            if let Some(other) = seen.insert(label.clone(), command) {
                panic!("{other:?} and {command:?} are both called {label:?}");
            }
        }
    }

    #[test]
    fn resetting_every_shortcut_says_whether_anything_changed() {
        assert_eq!(
            shortcuts_reset_all_done(true),
            t!("shortcuts-reset-all-done")
        );
        assert_eq!(
            shortcuts_reset_all_done(false),
            t!("shortcuts-reset-all-nothing")
        );
        assert_ne!(
            shortcuts_reset_all_done(true),
            shortcuts_reset_all_done(false)
        );
    }

    /// The confirmation before every shortcut is reset, and the urgent
    /// sentence for a second call, are the catalog's.
    #[test]
    fn fixed_sentences_are_the_catalogs() {
        assert_eq!(
            shortcuts_reset_all_heading(),
            t!("shortcuts-reset-all-heading")
        );
        assert_eq!(shortcuts_reset_all_body(), t!("shortcuts-reset-all-body"));
        assert_eq!(call_already_running(), t!("shortcuts-call-already-running"));
    }

    /// Every key with a name of its own is said by it, never by GDK's
    /// spelling, and no two keys sound alike in either language: a
    /// listener told one key must not press another.
    #[test]
    fn every_named_key_has_a_name_no_other_key_shares() {
        let named = [
            "Return",
            "Page_Up",
            "Page_Down",
            "Home",
            "End",
            "Delete",
            "Left",
            "Right",
            "Up",
            "Down",
            "Print",
            "space",
            "Tab",
            "Insert",
            "BackSpace",
            "Escape",
            "Menu",
            "Pause",
            "comma",
            "period",
            "slash",
            "backslash",
            "minus",
            "equal",
            "plus",
            "semicolon",
            "colon",
            "apostrophe",
            "quotedbl",
            "grave",
            "asciitilde",
            "bracketleft",
            "bracketright",
            "braceleft",
            "braceright",
            "parenleft",
            "parenright",
            "less",
            "greater",
            "question",
            "exclam",
            "at",
            "numbersign",
            "dollar",
            "percent",
            "asciicircum",
            "ampersand",
            "asterisk",
            "underscore",
            "bar",
            "i",
            "ccedilla",
            "gbreve",
            "idotless",
            "odiaeresis",
            "scedilla",
            "udiaeresis",
            "adiaeresis",
            "ssharp",
            "eacute",
            "egrave",
            "agrave",
            "ntilde",
            "aring",
            "ae",
            "oslash",
        ];
        for language in ["en", "tr"] {
            tg_i18n::with_language(language, || {
                let mut heard = std::collections::BTreeMap::new();
                for key in named {
                    let name = key_name(key).unwrap_or_else(|| panic!("{key} has no name"));
                    assert!(!name.is_empty() && !name.contains('_'), "{key}: {name:?}");
                    if let Some(other) = heard.insert(name.clone(), key) {
                        panic!("{language}: {key} and {other} are both said {name:?}");
                    }
                }
            });
        }
    }

    #[test]
    fn a_rows_value_is_its_visible_chord() {
        let defaults = Keymap::default();
        assert_eq!(shortcut_row_value(&defaults, Command::Reply), "R");
        let mut overrides = Overrides::default();
        overrides.assign(Command::Edit, chord("r"));
        assert_eq!(
            shortcut_row_value(&Keymap::new(&overrides), Command::Reply),
            t!("shortcuts-no-shortcut")
        );
    }

    #[test]
    fn keys_are_named_in_turkish() {
        tg_i18n::with_language("tr", || {
            assert_eq!(chord_spoken(&chord("<Control><Shift>a")), "Kontrol Shift A");
            assert_eq!(chord_visible(&chord("<Control><Shift>a")), "Ctrl+Shift+A");
            assert_eq!(chord_spoken(&chord("<Control>Return")), "Kontrol Enter");
            assert_eq!(chord_spoken(&chord("<Alt>Page_Down")), "Alt Page Down");
            assert_eq!(chord_spoken(&chord("<Control>period")), "Kontrol Nokta");
            assert_eq!(chord_visible(&chord("<Control>Left")), "Ctrl+Sol ok");
            // The dotted i's capital, not the dotless key beside it.
            assert_eq!(chord_spoken(&chord("<Control>i")), "Kontrol İ");
            assert_eq!(chord_spoken(&chord("<Alt>idotless")), "Alt ı");
        });
    }

    #[test]
    fn rows_and_counts_read_in_turkish() {
        let mut overrides = Overrides::default();
        overrides.assign(Command::Reply, chord("<Control>k"));
        let changed = Keymap::new(&overrides);
        tg_i18n::with_language("tr", || {
            assert_eq!(
                shortcut_row_label(&Keymap::default(), Command::Reply),
                "Yanıtla: R"
            );
            assert_eq!(
                shortcut_row_label(&changed, Command::Reply),
                "Yanıtla: Kontrol K. Varsayılan: R"
            );
            assert_eq!(
                shortcut_row_label(&changed, Command::SearchChats),
                "Sohbetlerde ara: kısayol yok. Varsayılan: Kontrol K"
            );
            assert_eq!(
                shortcut_category_row_label(&changed, Category::General),
                "Genel, 4 kısayol, 1 tanesi değiştirildi"
            );
            assert_eq!(
                shortcut_category_row_label(&changed, Category::History),
                "Mesaj geçmişi, 11 kısayol, 1 tanesi değiştirildi"
            );
        });
    }

    #[test]
    fn losing_and_taking_read_in_turkish() {
        let keymap = Keymap::default();
        tg_i18n::with_language("tr", || {
            assert_eq!(
                shortcut_taken_from(&[Command::Edit]).as_deref(),
                Some("Artık kısayolu yok: Düzenle")
            );
            assert_eq!(
                shortcut_taken_from(&[Command::Reply, Command::Edit, Command::Forward]).as_deref(),
                Some("Artık kısayolları yok: Yanıtla, Düzenle ve İlet")
            );
            assert_eq!(
                shortcut_restored(Command::Reply, &[Command::Forward]),
                "Yanıtla kısayolu varsayılana döndü: R. Artık kısayolu yok: İlet."
            );
            assert_eq!(
                shortcut_held(&keymap, Command::Reply, &chord("<Control>k")),
                "Kontrol K. Şu anda bu kısayolu şu komut kullanıyor: Sohbetlerde ara. \
                 Onaylarsanız o komut kısayolsuz kalacak. Enter onaylar, Esc iptal eder."
            );
            assert_eq!(
                shortcut_held(&keymap, Command::MuteMicrophone, &chord("<Control>k")),
                "Kontrol K. Arama yokken bu kısayolu yine şu komut kullanır: Sohbetlerde ara. \
                 Enter onaylar, Esc iptal eder."
            );
        });
    }

    #[test]
    fn descriptions_read_in_turkish() {
        let defaults = Keymap::default();
        tg_i18n::with_language("tr", || {
            let history = history_key_description(&defaults);
            assert!(history.starts_with("Yukarı ve Aşağı oklar"), "{history}");
            assert!(history.contains(", R yanıtlar, E düzenler, "), "{history}");
            assert!(
                history.ends_with(
                    "Kontrol End en yeni mesaja gider. Menü tuşu veya Shift F10, odaktaki \
                     mesajın tüm işlemlerini açar."
                ),
                "{history}"
            );
            assert_eq!(
                record_button_description(&defaults),
                "Kontrol R kaydı başlatır, yeniden Kontrol R kaydı gönderir, Esc iptal eder"
            );
            assert_eq!(
                shortcut_capture_prompt(Command::SearchChats),
                "Yeni kısayol bekleniyor: Sohbetlerde ara. Kısayolda Kontrol ya da Alt veya bir \
                 işlev tuşu olmalı. Şimdi Enter'a basarsanız varsayılan kısayol geri yüklenir: \
                 Kontrol K. Esc iptal eder."
            );
            assert_eq!(
                shortcut_hint(&defaults, Command::MuteMicrophone),
                "Kısayol: Kontrol Shift M"
            );
        });
    }
}
