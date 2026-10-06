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

pub fn shortcut_category_label(category: Category) -> &'static str {
    match category {
        Category::General => "General",
        Category::Conversation => "Conversation",
        Category::History => "Message history",
        Category::Calls => "Calls",
    }
}

/// What a command is called in the list of shortcuts.
pub fn shortcut_command_label(command: Command) -> &'static str {
    match command {
        Command::ShowChats => "Show the Chats tab",
        Command::ShowSettings => "Show the Settings tab",
        Command::SearchChats => "Search chats",
        Command::SearchConversation => "Search this conversation",
        Command::Attach => "Attach",
        Command::EmojiPicker => "Emoji picker",
        Command::RecordVoice => "Record a voice message",
        Command::Reply => "Reply",
        Command::Edit => "Edit",
        Command::Forward => "Forward",
        Command::OpenComments => "Open comments",
        Command::Delete => "Delete",
        Command::CopyText => "Copy text",
        Command::SaveFile => "Save file",
        Command::RetrySend => "Try sending again",
        Command::ReadText => "Open selectable text",
        Command::JumpToNewest => "Jump to the newest message",
        Command::VoiceCall => "Voice call, or a group's video chat",
        Command::VideoCall => "Video call",
        Command::AnswerCall => "Answer a call",
        Command::DeclineCall => "Decline a call",
        Command::MuteMicrophone => "Mute or unmute the microphone",
        Command::ReturnToCall => "Return to the call window",
        Command::ShareScreen => "Share screen in a video chat",
        Command::MuteParticipant => "Mute a video chat participant",
    }
}

/// How a chord is said: "Control Shift A". Modifiers in the order the
/// descriptions here have always used, and whole words, because "Ctrl" is
/// read letter by letter by more than one speech synthesizer.
pub fn chord_spoken(chord: &Chord) -> String {
    let mut words: Vec<String> = Vec::new();
    if chord.control {
        words.push("Control".to_owned());
    }
    if chord.alt {
        words.push("Alt".to_owned());
    }
    if chord.shift {
        words.push("Shift".to_owned());
    }
    words.push(key_spoken(chord.key()));
    words.join(" ")
}

/// How a chord is shown on screen: "Ctrl+Shift+A".
pub fn chord_visible(chord: &Chord) -> String {
    let mut parts: Vec<String> = Vec::new();
    if chord.control {
        parts.push("Ctrl".to_owned());
    }
    if chord.alt {
        parts.push("Alt".to_owned());
    }
    if chord.shift {
        parts.push("Shift".to_owned());
    }
    parts.push(key_spoken(chord.key()));
    parts.join("+")
}

/// A GDK key name as a person would say it.
fn key_spoken(key: &str) -> String {
    let named = match key {
        "Return" => "Enter",
        "Page_Up" => "Page Up",
        "Page_Down" => "Page Down",
        "comma" => "Comma",
        "period" => "Period",
        "slash" => "Slash",
        "backslash" => "Backslash",
        "minus" => "Minus",
        "equal" => "Equals",
        "plus" => "Plus",
        "semicolon" => "Semicolon",
        "colon" => "Colon",
        "apostrophe" => "Apostrophe",
        "quotedbl" => "Quote",
        "grave" => "Grave accent",
        "asciitilde" => "Tilde",
        "bracketleft" => "Left bracket",
        "bracketright" => "Right bracket",
        "braceleft" => "Left brace",
        "braceright" => "Right brace",
        "parenleft" => "Left parenthesis",
        "parenright" => "Right parenthesis",
        "less" => "Less than",
        "greater" => "Greater than",
        "question" => "Question mark",
        "exclam" => "Exclamation mark",
        "at" => "At sign",
        "numbersign" => "Number sign",
        "dollar" => "Dollar",
        "percent" => "Percent",
        "asciicircum" => "Caret",
        "ampersand" => "Ampersand",
        "asterisk" => "Asterisk",
        "underscore" => "Underscore",
        "bar" => "Vertical bar",
        "Print" => "Print Screen",
        // Letters outside ASCII reach this as GDK's names for them, which no
        // one would recognise read aloud. These are the Turkish Q letters and
        // the commonest Western European ones.
        "ccedilla" => "Ç",
        "gbreve" => "Ğ",
        "idotless" => "ı",
        "odiaeresis" => "Ö",
        "scedilla" => "Ş",
        "udiaeresis" => "Ü",
        "adiaeresis" => "Ä",
        "ssharp" => "ß",
        "eacute" => "É",
        "egrave" => "È",
        "agrave" => "À",
        "ntilde" => "Ñ",
        "aring" => "Å",
        "ae" => "Æ",
        "oslash" => "Ø",
        _ => "",
    };
    if !named.is_empty() {
        return named.to_owned();
    }
    let mut chars = key.chars();
    match (chars.next(), chars.next()) {
        (Some(letter), None) => letter.to_uppercase().collect(),
        _ => key.replace('_', " "),
    }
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
    let current = spoken(keymap, command).unwrap_or_else(|| "no shortcut".to_owned());
    if keymap.is_default(command) {
        format!("{label}: {current}")
    } else {
        let default = chord_spoken(&command.default_chord());
        format!("{label}: {current}. Default {default}")
    }
}

/// The key half of a row, for its visible line.
pub fn shortcut_row_value(keymap: &Keymap, command: Command) -> String {
    keymap
        .chord(command)
        .map(chord_visible)
        .unwrap_or_else(|| "No shortcut".to_owned())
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
        0 => format!("{name}, {count} shortcuts"),
        changed => format!("{name}, {count} shortcuts, {changed} changed"),
    }
}

/// Said when the editor opens. The rule for which keys count is said here,
/// once, because a refused key is ignored in silence afterwards.
pub fn shortcut_capture_prompt(command: Command) -> String {
    let label = shortcut_command_label(command);
    let default = chord_spoken(&command.default_chord());
    let rule = if command.takes_plain_keys() {
        ""
    } else {
        " It needs Control or Alt, or a function key."
    };
    format!(
        "Waiting for a new shortcut for {label}.{rule} Enter now restores the default, \
         {default}; Escape cancels."
    )
}

/// Said once when a chord is pressed in the editor. Names what the key does
/// elsewhere, because confirming it changes that too.
pub fn shortcut_held(keymap: &Keymap, command: Command, chord: &Chord) -> String {
    let mut sentence = chord_spoken(chord);
    sentence.push('.');
    let losers = keymap.conflicts(command, chord);
    if !losers.is_empty() {
        sentence.push_str(&format!(
            " It is the shortcut for {} now, which will be left without one.",
            join_labels(&losers)
        ));
    }
    let shared = keymap.shares(command, chord);
    if !shared.is_empty() {
        let others = join_labels(&shared);
        if command.heard_only_during_calls() {
            sentence.push_str(&format!(
                " Outside calls it stays the shortcut for {others}."
            ));
        } else {
            sentence.push_str(&format!(
                " During a call it is the shortcut for {others} instead."
            ));
        }
    }
    sentence.push_str(" Enter confirms, Escape cancels.");
    sentence
}

/// Said after a change, when it took the key from something else. Nothing
/// is said otherwise: the row focus returns to already reads the new key.
pub fn shortcut_taken_from(losers: &[Command]) -> Option<String> {
    match losers {
        [] => None,
        [one] => Some(format!(
            "{} has no shortcut now",
            shortcut_command_label(*one)
        )),
        many => Some(format!("{} have no shortcut now", join_labels(many))),
    }
}

/// Said after Enter restored a command's default in the editor.
pub fn shortcut_restored(command: Command, losers: &[Command]) -> String {
    let mut sentence = format!(
        "{} is back to {}",
        shortcut_command_label(command),
        chord_spoken(&command.default_chord())
    );
    if let Some(taken) = shortcut_taken_from(losers) {
        sentence.push_str(". ");
        sentence.push_str(&taken);
    }
    sentence
}

pub fn shortcuts_reset_all_heading() -> &'static str {
    "Reset all shortcuts?"
}

pub fn shortcuts_reset_all_body() -> &'static str {
    "Every keyboard shortcut goes back to its default."
}

/// Said after Reset all, or instead of asking when there is nothing to reset.
pub fn shortcuts_reset_all_done(changed_anything: bool) -> &'static str {
    if changed_anything {
        "Every shortcut is back to its default"
    } else {
        "Every shortcut is already at its default"
    }
}

fn join_labels(commands: &[Command]) -> String {
    let labels: Vec<&str> = commands
        .iter()
        .map(|command| shortcut_command_label(*command))
        .collect();
    match labels.as_slice() {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// "Shortcut: Control Shift M" for a button's description, or nothing when
/// the command has no key.
pub fn shortcut_hint(keymap: &Keymap, command: Command) -> String {
    spoken(keymap, command)
        .map(|chord| format!("Shortcut: {chord}"))
        .unwrap_or_default()
}

/// The history list's description: its fixed keys and every changeable one
/// the user still has.
pub fn history_key_description(keymap: &Keymap) -> String {
    let clause = |command: Command, what: &str| {
        spoken(keymap, command).map(|chord| format!("{chord} {what}"))
    };
    let fixed = |text: &str| Some(text.to_owned());
    let clauses: Vec<String> = [
        fixed("Up and Down move between messages"),
        clause(Command::Reply, "replies"),
        clause(Command::Edit, "edits"),
        clause(Command::Forward, "forwards"),
        clause(Command::OpenComments, "opens a channel post's comments"),
        fixed(
            "Space selects — or plays and pauses a voice message, Shift with Left and Right \
             change the playback speed",
        ),
        clause(Command::Delete, "deletes"),
        clause(Command::CopyText, "copies"),
        clause(Command::SaveFile, "saves media"),
        clause(Command::RecordVoice, "records a voice message"),
        clause(Command::RetrySend, "retries a failed send"),
        clause(Command::ReadText, "opens selectable message text"),
        fixed("Enter opens media, a poll, comments, or the quoted message"),
        clause(Command::JumpToNewest, "jumps to the newest"),
    ]
    .into_iter()
    .flatten()
    .collect();
    format!(
        "{}. The Menu key or Shift F10 opens all actions for the focused message.",
        clauses.join(", ")
    )
}

/// The Attach button's description.
pub fn attach_button_description(keymap: &Keymap) -> String {
    let opens = spoken(keymap, Command::Attach)
        .map(|chord| format!(" {chord} opens it from anywhere in this conversation"))
        .unwrap_or_default();
    format!("Opens the attach menu: photo, file, or a new poll.{opens}")
}

/// The record button's description.
pub fn record_button_description(keymap: &Keymap) -> String {
    match spoken(keymap, Command::RecordVoice) {
        Some(chord) => {
            format!("{chord} starts recording, {chord} again sends it, Escape cancels it")
        }
        None => {
            "Starts recording; pressing it again sends the recording. Escape cancels it".to_owned()
        }
    }
}

/// The status while a voice message is being recorded.
pub fn recording_status(keymap: &Keymap) -> String {
    match spoken(keymap, Command::RecordVoice) {
        Some(chord) => format!("Recording. {chord} sends it, Escape cancels it"),
        None => "Recording. The record button sends it, Escape cancels it".to_owned(),
    }
}

/// The emoji button's description.
pub fn emoji_button_description(keymap: &Keymap) -> String {
    let opens = spoken(keymap, Command::EmojiPicker)
        .map(|chord| format!(" {chord} opens it from the conversation."))
        .unwrap_or_default();
    format!(
        "Opens categorized emoji.{opens} In the picker, Control Left and Control Right switch \
         categories"
    )
}

/// A channel post's hint for reaching its comments.
pub fn comments_hint(keymap: &Keymap) -> String {
    match spoken(keymap, Command::OpenComments) {
        Some(chord) => format!(
            "Press {chord} to open this post's comments. Menu or Shift F10 also lists Open \
             comments."
        ),
        None => "Menu or Shift F10 lists Open comments.".to_owned(),
    }
}

/// The footer of a message that failed to send.
pub fn failed_send_footer(keymap: &Keymap) -> String {
    match spoken(keymap, Command::RetrySend) {
        Some(chord) => format!(" · not sent — press {chord} to retry"),
        None => " · not sent — the message menu retries it".to_owned(),
    }
}

/// Said when Escape leaves a call window for Lingram.
pub fn call_still_running(keymap: &Keymap) -> String {
    match spoken(keymap, Command::ReturnToCall) {
        Some(chord) => format!(
            "Lingram. The call is still running in its own window; Alt Tab or {chord} returns \
             to it"
        ),
        None => {
            "Lingram. The call is still running in its own window; Alt Tab returns to it".to_owned()
        }
    }
}

/// The conversation header's Voice call button.
pub fn voice_call_button_description(keymap: &Keymap) -> String {
    with_shortcut(
        "Calls this person without video",
        keymap,
        Command::VoiceCall,
    )
}

/// The conversation header's Video call button.
pub fn video_call_button_description(keymap: &Keymap) -> String {
    with_shortcut(
        "Calls this person with the camera enabled",
        keymap,
        Command::VideoCall,
    )
}

/// The conversation header's video-chat button, whose label already says
/// what it does: the Voice call key does the same from anywhere.
pub fn video_chat_button_description(keymap: &Keymap) -> String {
    shortcut_hint(keymap, Command::VoiceCall)
}

fn with_shortcut(sentence: &str, keymap: &Keymap, command: Command) -> String {
    match spoken(keymap, command) {
        Some(chord) => format!("{sentence}. Shortcut: {chord}"),
        None => sentence.to_owned(),
    }
}

/// Said when a call would start while another is running; the running
/// call's window comes up with it.
pub fn call_already_running() -> &'static str {
    "A call is already in progress"
}

/// Said when a start-call key finds nothing to call, naming the reason.
pub fn call_refusal(refusal: CallRefusal, keymap: &Keymap) -> String {
    match refusal {
        CallRefusal::NoChat => {
            "No chat to call. Focus a chat in the list or open a conversation first".to_owned()
        }
        CallRefusal::SavedMessages => "Saved Messages cannot be called".to_owned(),
        CallRefusal::Bot => "Bots cannot be called".to_owned(),
        CallRefusal::DeletedAccount => "A deleted account cannot be called".to_owned(),
        CallRefusal::PersonNotLoaded => {
            "This person's details have not loaded yet. Try again in a moment".to_owned()
        }
        CallRefusal::SecretChat => {
            "Calls go through the ordinary chat with this person, not the secret chat".to_owned()
        }
        CallRefusal::NoVideoChat => {
            "No video chat is running here, and starting one needs the right to manage video \
             chats"
                .to_owned()
        }
        CallRefusal::VideoChatHasNoCamera => {
            match spoken(keymap, Command::VoiceCall) {
                Some(chord) => {
                    format!("Video chats have no camera in Lingram. {chord} goes to this chat's video chat")
                }
                None => "Video chats have no camera in Lingram. The chat's Call menu goes to its \
                     video chat"
                    .to_owned(),
            }
        }
    }
}

/// The video chat's participant list description.
pub fn participants_description(keymap: &Keymap) -> String {
    let mute = spoken(keymap, Command::MuteParticipant)
        .map(|chord| format!(" {chord} mutes the one you are on."))
        .unwrap_or_default();
    format!("Up and Down read participants.{mute} Menu key opens actions.")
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
            "Message history, 10 shortcuts"
        );
    }

    #[test]
    fn the_prompt_states_the_rule_a_refused_key_will_not() {
        let prompt = shortcut_capture_prompt(Command::SearchChats);
        assert!(prompt.contains("Control or Alt"), "{prompt}");
        assert!(prompt.contains("Control K"), "{prompt}");
        let prompt = shortcut_capture_prompt(Command::Reply);
        assert!(!prompt.contains("Control or Alt"), "{prompt}");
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
        let sharing = shortcut_held(&keymap, Command::MuteMicrophone, &chord("<Control>k"));
        assert!(
            sharing.contains("Outside calls it stays the shortcut for Search chats"),
            "{sharing}"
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
            shortcut_restored(Command::Reply, &[Command::Forward]),
            "Reply is back to R. Forward has no shortcut now"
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
}
