//! Keyboard shortcuts: which commands have one, what each defaults to, where
//! its key is heard, and which keys the user may give it instead.
//!
//! The model is one table — a command enum, a default per command, overrides
//! read back from the settings file — and a key that is already taken is
//! taken: assigning it replaces whatever the chord held. On top of that come
//! the two things a keyboard-only user needs from it:
//!
//! * **A key that would break typing or moving is refused outright**
//!   ([`accepts`]). A bare modifier and a bare key other than F1–F24 are
//!   refused for every command heard while a text field may have focus; the
//!   message history — a list, where `r` has always meant Reply — may also
//!   have plain keys.
//! * **Nothing loses its key in silence.** Taking a chord reports who held it
//!   ([`Keymap::conflicts`]), so the editor can say so before the user
//!   confirms and the settings file records the loser as having none.
//!
//! No GTK. A key is a GDK key *name* (`"a"`, `"F5"`, `"Return"`) — what the
//! settings file stores and what `tg-gtk` turns a key event into.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Declares every command in one table.
///
/// **A shortcut is added here and nowhere else.** One entry is the whole
/// declaration, and every field is required, so a command cannot exist
/// without saying where it belongs:
///
/// * `id` — the stable name the settings file keys a change by. Never rename
///   one: a renamed id is a user's shortcut quietly reset. A command that is
///   removed has its id moved to [`RETIRED_IDS`], so the change a user made
///   to it is dropped rather than kept forever, and the id is never reused.
/// * `category` — the group Settings > Keyboard shortcuts lists it under. The
///   page is built from [`Category::commands`], so the entry alone puts the
///   command on it, editable, with its default and a Reset.
/// * `default` — its key, in GTK's accelerator syntax (`"<Control><Shift>p"`).
/// * `heard_in` — the windows its handler listens in ([`Place`]).
/// * `layer` — `Always`, or `DuringCall` for a key that only means something
///   while there is a call and wins over an everyday one then ([`Layer`]).
/// * `keys` — `Modified` wherever a text field may have focus, `ListKey` only
///   for a key heard while the message list has focus ([`Policy`]).
///
/// The compiler then asks for the rest: the command's name in
/// `tg_summary::shortcut_command_label` (an exhaustive match), and the
/// handler that reads it from the keymap in force — `Prefs::keymap` with
/// `keymap::chord_of` — wherever the command acts.
macro_rules! commands {
    ($(
        $(#[doc = $doc:literal])*
        $command:ident {
            id: $id:literal,
            category: $category:ident,
            default: $default:literal,
            heard_in: [$($place:ident),+ $(,)?],
            layer: $layer:ident,
            keys: $keys:ident $(,)?
        }
    )+) => {
        /// One thing a shortcut can do.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Command {
            $($(#[doc = $doc])* $command,)+
        }

        const COMMAND_COUNT: usize = [$(Command::$command),+].len();

        // `Command::default_chord_ref` indexes by discriminant into a table
        // built in `ALL`'s order; a variant out of step with `ALL` stops the
        // build rather than reading another command's chord.
        const _: () = {
            let mut index = 0;
            while index < COMMAND_COUNT {
                assert!(
                    Command::ALL[index] as usize == index,
                    "Command::ALL is not in discriminant order"
                );
                index += 1;
            }
        };

        impl Command {
            /// Every command, in table order: the order a category's page
            /// lists them in, and the order defaults claim their keys.
            pub const ALL: [Command; COMMAND_COUNT] = [$(Command::$command),+];

            fn spec(self) -> Spec {
                match self {
                    $(Command::$command => Spec {
                        id: $id,
                        category: Category::$category,
                        default: $default,
                        places: &[$(Place::$place),+],
                        layer: Layer::$layer,
                        policy: Policy::$keys,
                    },)+
                }
            }
        }
    };
}

commands! {
    /// The next of the account's tabs (Chats, Contacts, Settings), back to
    /// the first after the last.
    NextTab {
        id: "next-tab",
        category: General,
        default: "<Control>Tab",
        heard_in: [Main],
        layer: Always,
        keys: Modified,
    }
    /// The previous tab, round to the last from the first.
    PreviousTab {
        id: "previous-tab",
        category: General,
        default: "<Control><Shift>Tab",
        heard_in: [Main],
        layer: Always,
        keys: Modified,
    }
    SearchChats {
        id: "search-chats",
        category: General,
        default: "<Control>k",
        heard_in: [Main],
        layer: Always,
        keys: Modified,
    }
    SearchConversation {
        id: "search-conversation",
        category: General,
        default: "<Control>f",
        heard_in: [Main],
        layer: Always,
        keys: Modified,
    }
    Attach {
        id: "attach",
        category: Conversation,
        default: "<Control><Shift>a",
        heard_in: [Main],
        layer: Always,
        keys: Modified,
    }
    EmojiPicker {
        id: "emoji-picker",
        category: Conversation,
        default: "<Control><Shift>e",
        heard_in: [Main],
        layer: Always,
        keys: Modified,
    }
    /// The conversation's pinned messages, in the search window.
    PinnedMessages {
        id: "pinned-messages",
        category: Conversation,
        default: "<Control><Shift>p",
        heard_in: [Main],
        layer: Always,
        keys: Modified,
    }
    /// The group's or channel's recent actions, for its administrators.
    RecentActions {
        id: "recent-actions",
        category: Conversation,
        default: "<Control><Shift>r",
        heard_in: [Main],
        layer: Always,
        keys: Modified,
    }
    RecordVoice {
        id: "record-voice",
        category: Conversation,
        default: "<Control>r",
        heard_in: [Main],
        layer: Always,
        keys: Modified,
    }
    Reply {
        id: "reply",
        category: History,
        default: "r",
        heard_in: [Main],
        layer: Always,
        keys: ListKey,
    }
    Edit {
        id: "edit",
        category: History,
        default: "e",
        heard_in: [Main],
        layer: Always,
        keys: ListKey,
    }
    Forward {
        id: "forward",
        category: History,
        default: "f",
        heard_in: [Main],
        layer: Always,
        keys: ListKey,
    }
    OpenComments {
        id: "open-comments",
        category: History,
        default: "c",
        heard_in: [Main],
        layer: Always,
        keys: ListKey,
    }
    /// Starts selection mode with the focused message ticked, or ends it.
    /// Space ticks messages only while the mode is on, so outside it Space
    /// is free to play a voice message.
    SelectMessages {
        id: "select-messages",
        category: History,
        default: "<Control>space",
        heard_in: [Main],
        layer: Always,
        keys: ListKey,
    }
    Delete {
        id: "delete",
        category: History,
        default: "Delete",
        heard_in: [Main],
        layer: Always,
        keys: ListKey,
    }
    CopyText {
        id: "copy-text",
        category: History,
        default: "<Control>c",
        heard_in: [Main],
        layer: Always,
        keys: ListKey,
    }
    SaveFile {
        id: "save-file",
        category: History,
        default: "<Control>s",
        heard_in: [Main],
        layer: Always,
        keys: ListKey,
    }
    RetrySend {
        id: "retry-send",
        category: History,
        default: "F5",
        heard_in: [Main],
        layer: Always,
        keys: ListKey,
    }
    ReadText {
        id: "read-text",
        category: History,
        default: "<Control>Return",
        heard_in: [Main],
        layer: Always,
        keys: ListKey,
    }
    JumpToNewest {
        id: "jump-to-newest",
        category: History,
        default: "<Control>End",
        heard_in: [Main],
        layer: Always,
        keys: ListKey,
    }
    /// Calls the focused chat row's person, or the open conversation's, or
    /// opens a group's video chat. V for voice.
    VoiceCall {
        id: "voice-call",
        category: Calls,
        default: "<Alt>v",
        heard_in: [Main],
        layer: Always,
        keys: Modified,
    }
    /// The same with the camera on, for a one-to-one chat: Voice call's key
    /// with Shift added, the owner's choice.
    VideoCall {
        id: "video-call",
        category: Calls,
        default: "<Alt><Shift>v",
        heard_in: [Main],
        layer: Always,
        keys: Modified,
    }
    AnswerCall {
        id: "answer-call",
        category: Calls,
        default: "<Control><Shift>a",
        heard_in: [Main, CallWindow],
        layer: DuringCall,
        keys: Modified,
    }
    DeclineCall {
        id: "decline-call",
        category: Calls,
        default: "<Control><Shift>d",
        heard_in: [Main, CallWindow],
        layer: DuringCall,
        keys: Modified,
    }
    MuteMicrophone {
        id: "mute-microphone",
        category: Calls,
        default: "<Control><Shift>m",
        heard_in: [Main, CallWindow, VideoChat],
        layer: DuringCall,
        keys: Modified,
    }
    ReturnToCall {
        id: "return-to-call",
        category: Calls,
        default: "<Control><Shift>c",
        heard_in: [Main],
        layer: DuringCall,
        keys: Modified,
    }
    ShareScreen {
        id: "share-screen",
        category: Calls,
        default: "<Control><Shift>s",
        heard_in: [VideoChat],
        layer: DuringCall,
        keys: Modified,
    }
    MuteParticipant {
        id: "mute-participant",
        category: Calls,
        default: "<Control>m",
        heard_in: [VideoChat],
        layer: DuringCall,
        keys: Modified,
    }
}

/// One command's entry in the table.
struct Spec {
    id: &'static str,
    category: Category,
    default: &'static str,
    places: &'static [Place],
    layer: Layer,
    policy: Policy,
}

/// The groups the Settings page lists, in the order it lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Category {
    /// Heard anywhere on the account's surface.
    General,
    /// Heard anywhere in an open conversation.
    Conversation,
    /// Heard while a message in the history has focus.
    History,
    /// Placing, answering and controlling calls. Most are heard only during
    /// a call; starting one is heard whenever there is none.
    Calls,
}

impl Category {
    pub const ALL: [Category; 4] = [
        Category::General,
        Category::Conversation,
        Category::History,
        Category::Calls,
    ];

    /// The category's commands, in the order the page lists them.
    pub fn commands(self) -> Vec<Command> {
        Command::ALL
            .into_iter()
            .filter(|command| command.category() == self)
            .collect()
    }

    /// Stable name for a page tag and in tests.
    pub fn id(self) -> &'static str {
        match self {
            Category::General => "general",
            Category::Conversation => "conversation",
            Category::History => "history",
            Category::Calls => "calls",
        }
    }
}

/// Which window a command's key is listened for in. Everything in the main
/// window — the chat list, the conversation, its history, and split view's
/// conversation window — is one place: their handlers are nested, and a
/// window-level capture handler sees a key before the history list below it
/// does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Main,
    CallWindow,
    VideoChat,
}

/// When a command's key is live. A call's keys are heard only while there is
/// a call, and while there is one they are heard first (the call handlers
/// capture at the window), so a call command may share a chord with an
/// everyday one — the shape of Ctrl+Shift+A, which answers while a call rings
/// and attaches otherwise. Two commands of the same layer may not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Layer {
    Always,
    DuringCall,
}

/// Which keys a command may be given ([`accepts`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Policy {
    /// Heard while a text field may have focus, so a plain key would be typed
    /// and not reach it — and would stop being typable if it did.
    Modified,
    /// Heard only while the message list has focus, where nothing is typed.
    ListKey,
}

impl Command {
    /// Stable name the settings file keys a change by.
    pub fn id(self) -> &'static str {
        self.spec().id
    }

    pub fn from_id(id: &str) -> Option<Command> {
        Command::ALL.into_iter().find(|command| command.id() == id)
    }

    pub fn category(self) -> Category {
        self.spec().category
    }

    /// The key this client has always used, before anyone changed it.
    pub fn default_chord(self) -> Chord {
        self.default_chord_ref().clone()
    }

    /// [`Command::default_chord`] without the copy. The literals are parsed
    /// once, on first use, rather than on every keymap build and every
    /// "is this the default" question.
    fn default_chord_ref(self) -> &'static Chord {
        static DEFAULTS: std::sync::OnceLock<Vec<Chord>> = std::sync::OnceLock::new();
        let defaults = DEFAULTS.get_or_init(|| {
            Command::ALL
                .iter()
                .map(|command| {
                    Chord::parse(command.spec().default)
                        .expect("a command's default is an accelerator")
                })
                .collect()
        });
        // `ALL` is the declaration order, which is the discriminant order —
        // checked when the table is compiled, beside `COMMAND_COUNT`.
        &defaults[self as usize]
    }

    /// Whether the key means something only while there is a call — and
    /// then wins over an everyday command on the same key.
    pub fn heard_only_during_calls(self) -> bool {
        self.layer() == Layer::DuringCall
    }

    /// Whether a plain key may be this command's: true only where nothing is
    /// typed, the message history.
    pub fn takes_plain_keys(self) -> bool {
        self.policy() == Policy::ListKey
    }

    fn places(self) -> &'static [Place] {
        self.spec().places
    }

    fn layer(self) -> Layer {
        self.spec().layer
    }

    fn policy(self) -> Policy {
        self.spec().policy
    }

    /// Whether both commands can be heard in the same window.
    fn reaches(self, other: Command) -> bool {
        self.places()
            .iter()
            .any(|place| other.places().contains(place))
    }

    /// Whether the two may not share a chord: the same layer, within reach of
    /// each other, so one of them would never be heard.
    fn collides(self, other: Command) -> bool {
        self != other && self.layer() == other.layer() && self.reaches(other)
    }
}

/// A key and the modifiers held with it.
///
/// Super, Hyper and Meta have no field on purpose: the window manager owns
/// them (the owner's i3 runs on Super), so a chord that needs one is not a
/// chord this client can promise to hear.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Chord {
    key: String,
    pub control: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Chord {
    /// A chord from a GDK key name. Letters are folded to lower case, with
    /// Shift carried as a modifier the way GTK's accelerators carry it, and
    /// the keypad is folded onto the keys it duplicates, so keypad 1 is 1.
    ///
    /// `ISO_Left_Tab` is the key value Shift gives Tab, so it is Tab with
    /// Shift held, whether or not the layout reported Shift as consumed:
    /// read without it, Control Shift Tab would be Control Tab.
    pub fn new(key: &str, control: bool, alt: bool, shift: bool) -> Chord {
        Chord {
            key: normalize_key(key),
            control,
            alt,
            shift: shift || key == "ISO_Left_Tab",
        }
    }

    /// The GDK name of the key, without modifiers.
    pub fn key(&self) -> &str {
        &self.key
    }

    pub fn has_modifier(&self) -> bool {
        self.control || self.alt || self.shift
    }

    /// A modifier or lock key on its own: half a chord, still being pressed.
    pub fn is_modifier_only(&self) -> bool {
        is_modifier_key(&self.key)
    }

    /// Reads the accelerator form [`Chord::to_accelerator`] writes, which is
    /// also GTK's (`<Control><Shift>a`). `None` for anything else, including
    /// a chord that needs Super.
    pub fn parse(text: &str) -> Option<Chord> {
        let mut rest = text.trim();
        let (mut control, mut alt, mut shift) = (false, false, false);
        while let Some(after) = rest.strip_prefix('<') {
            let (name, tail) = after.split_once('>')?;
            match name.to_ascii_lowercase().as_str() {
                "control" | "ctrl" | "primary" => control = true,
                "alt" | "mod1" => alt = true,
                "shift" => shift = true,
                _ => return None,
            }
            rest = tail;
        }
        if rest.is_empty() || rest.contains(['<', '>']) {
            return None;
        }
        // A hand-edited `F05` or `f25` names no key GDK produces, and would
        // win over the default while never matching a key press.
        if looks_like_function_key(rest) && !is_function_key(&normalize_key(rest)) {
            return None;
        }
        Some(Chord::new(rest, control, alt, shift))
    }

    /// GTK's accelerator syntax, modifiers in a fixed order: what the
    /// settings file stores and what a menu's `accel` attribute reads.
    pub fn to_accelerator(&self) -> String {
        let mut text = String::new();
        if self.control {
            text.push_str("<Control>");
        }
        if self.alt {
            text.push_str("<Alt>");
        }
        if self.shift {
            text.push_str("<Shift>");
        }
        text.push_str(&self.key);
        text
    }
}

/// GDK's names for the named keys a chord may hold, in GDK's own spelling.
/// A settings file edited by hand may say `return` or `page_up`; GDK only
/// ever reports `Return` and `Page_Up`, so those are folded onto the real
/// name rather than kept as a key that can never be pressed.
const NAMED_KEYS: &[&str] = &[
    "Return",
    "Delete",
    "Home",
    "End",
    "Page_Up",
    "Page_Down",
    "Left",
    "Right",
    "Up",
    "Down",
    "Begin",
    "Escape",
    "Tab",
    "BackSpace",
    "space",
    "Insert",
    "Menu",
    "Print",
    "Pause",
    "Scroll_Lock",
    "comma",
    "period",
    "slash",
    "backslash",
    "semicolon",
    "apostrophe",
    "grave",
    "minus",
    "equal",
    "plus",
    "asterisk",
    "bracketleft",
    "bracketright",
];

/// `F` or `f` and nothing but digits after it: meant as a function key.
fn looks_like_function_key(key: &str) -> bool {
    key.strip_prefix(['F', 'f'])
        .is_some_and(|number| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
}

fn normalize_key(key: &str) -> String {
    let mut chars = key.chars();
    if let (Some(letter), None) = (chars.next(), chars.next()) {
        if letter.is_ascii_alphabetic() {
            return letter.to_ascii_lowercase().to_string();
        }
    }
    if looks_like_function_key(key) {
        return format!("F{}", &key[1..]);
    }
    if let Some(named) = NAMED_KEYS
        .iter()
        .find(|named| named.eq_ignore_ascii_case(key))
    {
        return (*named).to_owned();
    }
    let folded = match key {
        "ISO_Left_Tab" | "KP_Tab" => "Tab",
        "KP_Enter" => "Return",
        "KP_Delete" => "Delete",
        "KP_Insert" => "Insert",
        "KP_Home" => "Home",
        "KP_End" => "End",
        "KP_Page_Up" | "KP_Prior" | "Prior" => "Page_Up",
        "KP_Page_Down" | "KP_Next" | "Next" => "Page_Down",
        "KP_Left" => "Left",
        "KP_Right" => "Right",
        "KP_Up" => "Up",
        "KP_Down" => "Down",
        "KP_Space" => "space",
        "KP_Add" => "plus",
        "KP_Subtract" => "minus",
        "KP_Multiply" => "asterisk",
        "KP_Divide" => "slash",
        "KP_Decimal" => "period",
        "KP_Separator" => "comma",
        "KP_Equal" => "equal",
        other => match other.strip_prefix("KP_") {
            Some(digit) if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() => digit,
            _ => other,
        },
    };
    folded.to_owned()
}

fn is_modifier_key(key: &str) -> bool {
    matches!(
        key,
        "Shift_L"
            | "Shift_R"
            | "Control_L"
            | "Control_R"
            | "Alt_L"
            | "Alt_R"
            | "Meta_L"
            | "Meta_R"
            | "Super_L"
            | "Super_R"
            | "Hyper_L"
            | "Hyper_R"
            | "ISO_Level3_Shift"
            | "ISO_Level5_Shift"
            | "ISO_Group_Shift"
            | "ISO_Next_Group"
            | "ISO_Prev_Group"
            | "Mode_switch"
            | "Caps_Lock"
            | "Shift_Lock"
            | "Num_Lock"
            | "Scroll_Lock"
    )
}

/// F1 to F24, the one kind of plain key any shortcut may have, wherever it
/// is heard.
fn is_function_key(key: &str) -> bool {
    key.strip_prefix('F')
        .filter(|number| !number.starts_with('0'))
        .and_then(|number| number.parse::<u8>().ok())
        .is_some_and(|number| (1..=24).contains(&number))
}

/// The keys that move a caret or a list cursor.
fn is_navigation(key: &str) -> bool {
    matches!(
        key,
        "Left" | "Right" | "Up" | "Down" | "Home" | "End" | "Page_Up" | "Page_Down" | "Begin"
    )
}

/// Keys that already mean something everywhere, whatever is held with them:
/// Escape leaves, Tab moves between regions, Space and the Menu key are what
/// a row's role promises, Backspace edits, and Insert is the screen reader's
/// own modifier. Tab and Space have one exception, [`frees_reserved_key`].
fn is_reserved_key(key: &str) -> bool {
    is_modifier_key(key)
        || key.starts_with("dead_")
        || matches!(
            key,
            "Escape" | "Tab" | "BackSpace" | "space" | "Menu" | "Insert" | "VoidSymbol"
        )
}

/// Whether `chord` is Tab or Space held with Control, which leaves both keys
/// their meaning: Tab and Shift Tab still move between regions, Space still
/// ticks and activates, and Alt Tab still belongs to the desktop. Control Tab
/// is the tab key every tabbed interface has. Alt held as well is refused, so
/// a chord never reaches into the window manager's Alt Tab.
///
/// Control Tab only for a command heard anywhere in the window: those are
/// caught at the surface's root, before any list. A list's own tab stop
/// (`focus::make_single_tab_stop`) takes Control Tab as GTK's second focus
/// move, ahead of the list's own keys, so a history or contact-list command
/// on it would never run.
///
/// Control Space only for a command heard in the message history: it is the
/// input-method switch of IBus and fcitx, and a command heard while a text
/// field has focus would take it from every message box and search field.
fn frees_reserved_key(command: Command, chord: &Chord) -> bool {
    if !chord.control || chord.alt {
        return false;
    }
    match chord.key() {
        "Tab" => command.policy() == Policy::Modified,
        "space" => command.policy() == Policy::ListKey,
        _ => false,
    }
}

/// What a text field does with Control held: select all (Control A, and
/// Control slash), unselect all (Control backslash), copy, paste, cut, undo,
/// redo, GTK's Unicode entry (Control Shift U) and its emoji chooser (Control
/// period, Control semicolon). A shortcut on one of these would take it from
/// every message box and search field.
///
/// GTK also binds Control Shift A to unselect-all. That one chord is left to
/// Attach (and to Answer during a call), deliberately: it is the attach key
/// this client has always had, and any caret movement clears a selection
/// just as well, while an attach key nobody can find is lost entirely.
fn is_text_editing(chord: &Chord) -> bool {
    if !chord.control || chord.alt {
        return false;
    }
    matches!(
        (chord.key(), chord.shift),
        (
            "a" | "c" | "v" | "x" | "z" | "y" | "period" | "semicolon" | "slash" | "backslash",
            false
        ) | ("z" | "u", true)
    )
}

/// Whether `command` may be given `chord`.
///
/// Every command refuses a modifier on its own, the reserved keys (Tab, and
/// for the history Space, are allowed with Control, [`frees_reserved_key`]),
/// Shift+F10
/// (the context-menu key) and a bare Enter (it activates a row, and in the
/// shortcut editor it confirms). Past that it depends on where the command is
/// heard:
///
/// * **Anywhere a text field may have focus** — every command outside the
///   message history — needs Control or Alt, or a function key, because a
///   plain or Shift-only key would be typed instead of reaching it. The
///   caret keys, Enter, Delete and a text field's own Control shortcuts are
///   refused for the same reason.
/// * **The message history** is a list where nothing is typed, so plain keys
///   are allowed there, as `r` for Reply has always been; only the keys that
///   move the list cursor need Control or Alt.
pub fn accepts(command: Command, chord: &Chord) -> bool {
    // A chord is kept as its accelerator text. One that does not read back
    // as itself — a key GDK can report but `Chord::parse` refuses, such as
    // F25 — would be stored, dropped at the next start, and the shortcut
    // silently back on its default.
    if Chord::parse(&chord.to_accelerator()).as_ref() != Some(chord) {
        return false;
    }
    let key = chord.key();
    if is_reserved_key(key) && !frees_reserved_key(command, chord) {
        return false;
    }
    if key == "F10" && chord.shift && !chord.control && !chord.alt {
        return false;
    }
    if key == "Return" && !chord.has_modifier() {
        return false;
    }
    match command.policy() {
        Policy::ListKey => !is_navigation(key) || chord.control || chord.alt,
        Policy::Modified => {
            if is_navigation(key) || matches!(key, "Return" | "Delete") || is_text_editing(chord) {
                return false;
            }
            chord.control || chord.alt || is_function_key(key)
        }
    }
}

/// Every command's chord once the user's changes are applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keymap {
    chords: BTreeMap<Command, Option<Chord>>,
}

impl Default for Keymap {
    fn default() -> Self {
        Keymap::new(&Overrides::default())
    }
}

impl Keymap {
    /// Applies `overrides` to the defaults.
    ///
    /// A chord is never handed out twice within reach of itself: the user's
    /// own choices claim theirs first, then the defaults, each in table order,
    /// and whatever finds its chord already claimed goes without. That is
    /// what keeps a chord the user moved onto one command from also being a
    /// later version's new default for another — the user's choice wins — and
    /// what makes a hand-edited file that repeats a chord harmless.
    pub fn new(overrides: &Overrides) -> Keymap {
        let wanted: Vec<(Command, Option<Chord>, bool)> = Command::ALL
            .into_iter()
            .map(|command| match overrides.choice(command) {
                Some(chord) => (command, chord, true),
                None => (command, Some(command.default_chord()), false),
            })
            .collect();
        let mut chords = BTreeMap::new();
        let mut claimed: Vec<(Command, Chord)> = Vec::new();
        for users_turn in [true, false] {
            for (command, chord, chosen) in &wanted {
                if *chosen != users_turn {
                    continue;
                }
                let chord = chord.clone().filter(|chord| {
                    !claimed
                        .iter()
                        .any(|(holder, held)| held == chord && command.collides(*holder))
                });
                if let Some(chord) = &chord {
                    claimed.push((*command, chord.clone()));
                }
                chords.insert(*command, chord);
            }
        }
        Keymap { chords }
    }

    /// The command's chord, or `None` when it has been left without one.
    pub fn chord(&self, command: Command) -> Option<&Chord> {
        self.chords.get(&command).and_then(Option::as_ref)
    }

    pub fn matches(&self, command: Command, chord: &Chord) -> bool {
        self.chord(command) == Some(chord)
    }

    /// The first of `commands` that `chord` is bound to.
    pub fn command_among(&self, chord: &Chord, commands: &[Command]) -> Option<Command> {
        commands
            .iter()
            .copied()
            .find(|command| self.matches(*command, chord))
    }

    pub fn is_default(&self, command: Command) -> bool {
        self.chord(command) == Some(command.default_chord_ref())
    }

    /// Whether anything differs from the defaults.
    pub fn is_customized(&self) -> bool {
        Command::ALL
            .into_iter()
            .any(|command| !self.is_default(command))
    }

    /// The commands that would lose `chord` if `command` took it.
    pub fn conflicts(&self, command: Command, chord: &Chord) -> Vec<Command> {
        Command::ALL
            .into_iter()
            .filter(|other| command.collides(*other) && self.matches(*other, chord))
            .collect()
    }

    /// The commands that would keep `chord` beside `command`, in the other
    /// layer: a call command and an everyday one, where the call's wins while
    /// there is a call. Worth saying, never worth refusing.
    pub fn shares(&self, command: Command, chord: &Chord) -> Vec<Command> {
        Command::ALL
            .into_iter()
            .filter(|other| {
                *other != command
                    && other.layer() != command.layer()
                    && command.reaches(*other)
                    && self.matches(*other, chord)
            })
            .collect()
    }
}

/// The ids of commands this client no longer has. Never reused: a change a
/// user made to one of them would otherwise bind the new command.
///
/// `show-chats` and `show-settings` were the Ctrl+1 and Ctrl+2 tab keys,
/// replaced by Next tab and Previous tab, which walk every tab.
pub const RETIRED_IDS: &[&str] = &["show-chats", "show-settings"];

/// The user's changes to the defaults, as the settings file keeps them: a
/// command's id and its chord, or `null` for a command left with no
/// shortcut.
///
/// Only what differs from a default is kept, so a default changed in a later
/// version still reaches every command the user never touched. An id this
/// version does not know is kept too, so going back to an older build and
/// forward again costs nothing, except a retired one ([`RETIRED_IDS`]),
/// which is dropped as the file is read.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct Overrides(BTreeMap<String, Option<String>>);

impl<'de> Deserialize<'de> for Overrides {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut changes = BTreeMap::<String, Option<String>>::deserialize(deserializer)?;
        changes.retain(|id, _| !RETIRED_IDS.contains(&id.as_str()));
        Ok(Overrides(changes))
    }
}

impl Overrides {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The user's choice for `command`: `None` when there is none it can
    /// use, `Some(None)` when it was left without a shortcut. A stored chord
    /// the command may not have — a hand edit, or a rule added since — is
    /// treated as no choice, and the default applies.
    fn choice(&self, command: Command) -> Option<Option<Chord>> {
        match self.0.get(command.id())? {
            None => Some(None),
            Some(text) => Chord::parse(text)
                .filter(|chord| accepts(command, chord))
                .map(Some),
        }
    }

    fn set(&mut self, command: Command, chord: Option<Chord>) {
        if chord.as_ref() == Some(command.default_chord_ref()) {
            self.0.remove(command.id());
        } else {
            self.0.insert(
                command.id().to_owned(),
                chord.map(|chord| chord.to_accelerator()),
            );
        }
    }

    /// Gives `command` the chord, taking it from whatever held it within
    /// reach, and returns those — they now have no shortcut, and the user
    /// has to be told. `None`, with nothing changed, for a chord [`accepts`]
    /// refuses.
    pub fn assign(&mut self, command: Command, chord: Chord) -> Option<Vec<Command>> {
        if !accepts(command, &chord) {
            return None;
        }
        let losers = Keymap::new(self).conflicts(command, &chord);
        // A stored choice of the same chord that already lost it — a file
        // naming one chord twice — holds nothing in the keymap, so it is not
        // a loser to report. But it is still a claim, and the next keymap
        // build replays the user's choices in table order: one listed before
        // `command` would take the chord back from it. It is cleared
        // silently; it had no shortcut before and has none after.
        let stale: Vec<Command> = Command::ALL
            .into_iter()
            .filter(|other| {
                command.collides(*other)
                    && !losers.contains(other)
                    && self.choice(*other) == Some(Some(chord.clone()))
            })
            .collect();
        self.set(command, Some(chord));
        for loser in losers.iter().chain(&stale) {
            self.set(*loser, None);
        }
        Some(losers)
    }

    /// Puts `command` back on its default, taking that from whatever holds
    /// it now, and returns those.
    pub fn reset(&mut self, command: Command) -> Vec<Command> {
        self.assign(command, command.default_chord())
            .unwrap_or_default()
    }

    pub fn reset_all(&mut self) {
        self.0.clear();
    }
}

/// Where the shortcut editor is: waiting for keys, or holding a chord the
/// user has not confirmed yet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Capture {
    #[default]
    Waiting,
    Holding(Chord),
}

/// What one key pressed in the shortcut editor does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CaptureStep {
    /// Nothing, and nothing is said: a modifier still being pressed, a key
    /// this command may not have, or the chord already held (key repeat).
    Ignore,
    /// A new chord is held. Said once; Enter confirms it.
    Hold(Chord),
    /// Enter with a chord held.
    Confirm(Chord),
    /// Enter before any chord: the default comes back.
    Reset,
    /// Escape: nothing changes.
    Cancel,
}

impl Capture {
    /// Decides a key press. `pressed` is `None` for a key that cannot be a
    /// chord at all (one held with Super), which is ignored like any other
    /// refused key.
    pub fn step(&self, command: Command, pressed: Option<&Chord>) -> CaptureStep {
        let Some(chord) = pressed else {
            return CaptureStep::Ignore;
        };
        if chord.key() == "Escape" {
            return CaptureStep::Cancel;
        }
        if chord.key() == "Return" && !chord.has_modifier() {
            return match self {
                Capture::Waiting => CaptureStep::Reset,
                Capture::Holding(held) => CaptureStep::Confirm(held.clone()),
            };
        }
        if !accepts(command, chord) {
            return CaptureStep::Ignore;
        }
        if matches!(self, Capture::Holding(held) if held == chord) {
            return CaptureStep::Ignore;
        }
        CaptureStep::Hold(chord.clone())
    }
}

/// Whether a press reaching the shortcut editor may still be the key that
/// opened it: Enter or Space with no modifier, either of which activates a row
/// of the command list. GTK does not mark a key repeat, and a held key
/// repeats into the editor as soon as it has the keyboard, where a repeated
/// Enter would restore the default and close it at once. So until the editor
/// has seen a key released, or any other key pressed, these presses are not
/// input.
pub fn may_be_opening_key(pressed: Option<&Chord>) -> bool {
    pressed.is_some_and(|chord| !chord.has_modifier() && matches!(chord.key(), "Return" | "space"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chord(text: &str) -> Chord {
        Chord::parse(text).expect("valid chord")
    }

    #[test]
    fn every_command_is_in_exactly_one_category() {
        let listed: usize = Category::ALL
            .into_iter()
            .map(|category| category.commands().len())
            .sum();
        assert_eq!(listed, Command::ALL.len());
    }

    /// An id is what the settings file remembers a change by.
    #[test]
    fn ids_are_unique_and_read_back() {
        for command in Command::ALL {
            assert_eq!(Command::from_id(command.id()), Some(command));
        }
        let mut ids: Vec<_> = Command::ALL.iter().map(|c| c.id()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), Command::ALL.len());
    }

    /// A category's id names its settings page, so each has its own.
    #[test]
    fn every_category_has_its_own_id() {
        let ids: std::collections::HashSet<_> = Category::ALL.iter().map(|c| c.id()).collect();
        assert_eq!(ids.len(), Category::ALL.len());
        assert_eq!(Category::General.id(), "general");
    }

    /// Where text may have focus, Control with a key a text field uses is
    /// refused, but adding Alt makes it a chord no field claims.
    #[test]
    fn a_text_field_keeps_its_own_control_keys_but_not_control_alt() {
        assert!(!accepts(Command::Attach, &chord("<Control>c")));
        assert!(!accepts(Command::Attach, &chord("<Control><Shift>z")));
        assert!(accepts(Command::Attach, &chord("<Control><Alt>c")));
    }

    #[test]
    fn a_modifier_alone_is_half_a_chord_and_the_first_bound_command_answers() {
        assert!(Chord::new("Control_L", true, false, false).is_modifier_only());
        assert!(!chord("<Control>k").is_modifier_only());
        let keymap = Keymap::default();
        let attach = Command::Attach.default_chord();
        assert_eq!(
            keymap.command_among(&attach, &[Command::AnswerCall, Command::Attach]),
            Some(Command::AnswerCall)
        );
        assert_eq!(
            keymap.command_among(&attach, &[Command::Attach]),
            Some(Command::Attach)
        );
        assert_eq!(
            keymap.command_among(&chord("<Control><Alt>F12"), &Command::ALL),
            None
        );
    }

    #[test]
    fn every_default_obeys_its_own_rules() {
        for command in Command::ALL {
            assert!(
                accepts(command, &command.default_chord()),
                "{command:?} default refused"
            );
        }
    }

    /// The defaults resolve to themselves: no default loses its chord to
    /// another, and the one deliberate overlap — Ctrl+Shift+A, Attach and
    /// Answer call — survives because the two are in different layers.
    #[test]
    fn the_defaults_are_the_keymap_nobody_changed() {
        let keymap = Keymap::default();
        for command in Command::ALL {
            assert!(keymap.is_default(command), "{command:?}");
        }
        assert!(!keymap.is_customized());
        let answer = Command::AnswerCall.default_chord();
        assert!(keymap.matches(Command::Attach, &answer));
        assert_eq!(
            keymap.shares(Command::AnswerCall, &answer),
            [Command::Attach]
        );
        assert!(keymap.conflicts(Command::AnswerCall, &answer).is_empty());
    }

    /// Starting a call is listed with the calls but heard whenever there is
    /// none: it may not share a key with an everyday command, and it may
    /// share one with a call's own.
    #[test]
    fn starting_a_call_is_an_everyday_key_listed_with_the_calls() {
        assert_eq!(
            Category::Calls.commands()[..2],
            [Command::VoiceCall, Command::VideoCall]
        );
        for command in [Command::VoiceCall, Command::VideoCall] {
            assert!(!command.heard_only_during_calls(), "{command:?}");
            assert!(!command.takes_plain_keys(), "{command:?}");
        }
        assert!(Command::AnswerCall.heard_only_during_calls());
        assert!(Command::Reply.takes_plain_keys());
        assert_eq!(Command::VoiceCall.default_chord(), chord("<Alt>v"));
        assert_eq!(Command::VideoCall.default_chord(), chord("<Alt><Shift>v"));

        let mut overrides = Overrides::default();
        assert_eq!(
            overrides.assign(Command::VoiceCall, chord("<Control>k")),
            Some(vec![Command::SearchChats])
        );
        let mut overrides = Overrides::default();
        let mute = chord("<Control><Shift>m");
        assert_eq!(
            overrides.assign(Command::VideoCall, mute.clone()),
            Some(vec![])
        );
        assert_eq!(
            Keymap::new(&overrides).shares(Command::VideoCall, &mute),
            [Command::MuteMicrophone]
        );
    }

    #[test]
    fn a_chord_reads_back_from_its_accelerator() {
        for command in Command::ALL {
            let chord = command.default_chord();
            assert_eq!(Chord::parse(&chord.to_accelerator()), Some(chord));
        }
        assert_eq!(
            chord("<Control><Shift>a").to_accelerator(),
            "<Control><Shift>a"
        );
        assert_eq!(chord("<Shift><Ctrl>A"), chord("<Control><Shift>a"));
        assert_eq!(Chord::parse("<Super>a"), None);
        assert_eq!(Chord::parse("<Control>"), None);
        assert_eq!(Chord::parse("<Control"), None);
    }

    /// A hand-edited key name in the wrong case is read as the key GDK
    /// reports; a function key GDK never produces is no chord at all, so
    /// the default stays rather than a key nobody can press.
    #[test]
    fn hand_edited_key_names_resolve_to_real_keys() {
        assert_eq!(chord("<Control>return"), chord("<Control>Return"));
        assert_eq!(chord("f5"), chord("F5"));
        assert_eq!(chord("<Control>page_up").key(), "Page_Up");
        assert_eq!(Chord::parse("<Alt>F05"), None);
        assert_eq!(Chord::parse("F25"), None);
        assert_eq!(Chord::parse("F0"), None);
    }

    /// GTK's select-all and unselect-all on slash and backslash are a text
    /// field's own, like Control A.
    #[test]
    fn text_fields_keep_their_selection_keys() {
        for key in ["<Control>slash", "<Control>backslash", "<Control>a"] {
            assert!(!accepts(Command::SearchChats, &chord(key)), "{key}");
        }
    }

    #[test]
    fn the_keypad_is_the_key_it_duplicates() {
        assert_eq!(Chord::new("KP_1", true, false, false), chord("<Control>1"));
        assert_eq!(
            Chord::new("KP_Enter", true, false, false),
            chord("<Control>Return")
        );
        assert_eq!(Chord::new("ISO_Left_Tab", false, false, true).key(), "Tab");
        // Shift is what makes the key ISO_Left_Tab, reported or not.
        assert_eq!(
            Chord::new("ISO_Left_Tab", true, false, false),
            chord("<Control><Shift>Tab")
        );
        assert_eq!(
            Chord::new("A", true, false, true),
            chord("<Control><Shift>a")
        );
    }

    /// The owner's own examples: Control alone, Backspace, Space, Escape.
    #[test]
    fn modifiers_and_reserved_keys_are_never_a_shortcut() {
        for command in Command::ALL {
            for key in ["Control_L", "Shift_R", "Alt_L", "BackSpace", "Escape"] {
                for control in [false, true] {
                    let pressed = Chord::new(key, control, false, false);
                    assert!(!accepts(command, &pressed), "{command:?} took {key}");
                }
            }
            // Tab and Space keep their meaning bare, with Shift and with Alt,
            // whatever else is held.
            for key in ["space", "Tab"] {
                for (control, alt, shift) in [
                    (false, false, false),
                    (false, false, true),
                    (false, true, false),
                    (false, true, true),
                    (true, true, false),
                    (true, true, true),
                ] {
                    let pressed = Chord::new(key, control, alt, shift);
                    assert!(
                        !accepts(command, &pressed),
                        "{command:?} took {}",
                        pressed.to_accelerator()
                    );
                }
            }
            assert!(!accepts(command, &chord("Return")), "{command:?}");
            assert!(!accepts(command, &chord("<Shift>F10")), "{command:?}");
            assert!(!accepts(command, &chord("<Control>Menu")), "{command:?}");
        }
    }

    /// Control Tab types nothing, and is free for a command heard anywhere
    /// in the window; a list's tab stop takes it first, so a history command
    /// cannot have it. Control Space is free only in the history: anywhere
    /// text is typed it switches the input method.
    #[test]
    fn tab_and_space_are_free_with_control_held() {
        for taken in ["<Control>Tab", "<Control><Shift>Tab"] {
            assert!(accepts(Command::NextTab, &chord(taken)), "{taken}");
            assert!(!accepts(Command::Reply, &chord(taken)), "{taken}");
        }
        for taken in ["<Control>space", "<Control><Shift>space"] {
            assert!(accepts(Command::Reply, &chord(taken)), "{taken}");
            assert!(!accepts(Command::NextTab, &chord(taken)), "{taken}");
        }
    }

    /// The user's changes as the settings file writes them.
    fn settings_file(json: &str) -> Overrides {
        serde_json::from_str(json).expect("a settings file")
    }

    /// A change to a command that is gone is dropped when the file is read,
    /// and no command has a retired id.
    #[test]
    fn a_retired_id_is_dropped_and_never_reused() {
        let read = settings_file(r#"{"show-chats": "<Control>1", "reply": "q"}"#);
        assert_eq!(
            serde_json::to_value(&read).expect("written back"),
            serde_json::json!({"reply": "q"})
        );
        for command in Command::ALL {
            assert!(!RETIRED_IDS.contains(&command.id()), "{command:?}");
        }
    }

    /// Where a text field may have focus, a plain or Shift-only key would be
    /// typed instead — and could no longer be typed.
    #[test]
    fn a_command_heard_while_typing_needs_control_or_alt() {
        let search = Command::SearchChats;
        assert!(!accepts(search, &chord("k")));
        assert!(!accepts(search, &chord("<Shift>k")));
        assert!(accepts(search, &chord("<Control>k")));
        assert!(accepts(search, &chord("<Alt>k")));
        assert!(accepts(search, &chord("F7")));
        assert!(accepts(search, &chord("<Shift>F7")));
    }

    #[test]
    fn a_command_heard_while_typing_leaves_the_text_field_its_keys() {
        let attach = Command::Attach;
        for taken in [
            "<Control>a",
            "<Control>c",
            "<Control>v",
            "<Control>x",
            "<Control>z",
            "<Control><Shift>z",
            "<Control><Shift>u",
            "<Control>period",
            "<Control>Left",
            "<Control>End",
            "<Control>Return",
            "<Shift>Return",
            "<Control>Delete",
        ] {
            assert!(!accepts(attach, &chord(taken)), "{taken}");
        }
    }

    /// The history is a list: `r` has always been Reply there. Only the keys
    /// that move its cursor need Control or Alt.
    #[test]
    fn the_history_takes_plain_keys_but_not_its_own_arrows() {
        let reply = Command::Reply;
        assert!(accepts(reply, &chord("q")));
        assert!(accepts(reply, &chord("<Shift>q")));
        assert!(accepts(reply, &chord("Delete")));
        assert!(accepts(reply, &chord("<Control>c")));
        assert!(accepts(reply, &chord("<Control>Return")));
        assert!(accepts(reply, &chord("<Control>Home")));
        assert!(!accepts(reply, &chord("Down")));
        assert!(!accepts(reply, &chord("<Shift>Left")));
        assert!(!accepts(reply, &chord("Page_Up")));
    }

    #[test]
    fn a_super_chord_is_refused_where_it_is_read() {
        let overrides = settings_file(r#"{"reply": "<Super>r"}"#);
        assert!(Keymap::new(&overrides).is_default(Command::Reply));
    }

    /// A chord that is taken is taken. The command it was taken from is
    /// returned, so it can be said, and left without one.
    #[test]
    fn taking_a_chord_leaves_its_holder_without_one() {
        let mut overrides = Overrides::default();
        let losers = overrides.assign(Command::Reply, chord("<Control>k"));
        assert_eq!(losers, Some(vec![Command::SearchChats]));
        let keymap = Keymap::new(&overrides);
        assert_eq!(keymap.chord(Command::Reply), Some(&chord("<Control>k")));
        assert_eq!(keymap.chord(Command::SearchChats), None);
        // Reply's own key is free now, and nothing claims it.
        assert!(keymap
            .command_among(&chord("r"), &Category::History.commands())
            .is_none());
    }

    /// A call command and an everyday one may share: the call's wins only
    /// while there is a call.
    #[test]
    fn a_call_key_shared_with_an_everyday_one_takes_nothing() {
        let mut overrides = Overrides::default();
        let losers = overrides.assign(Command::MuteMicrophone, chord("<Control>k"));
        assert_eq!(losers, Some(vec![]));
        let keymap = Keymap::new(&overrides);
        assert!(keymap.matches(Command::SearchChats, &chord("<Control>k")));
        assert!(keymap.matches(Command::MuteMicrophone, &chord("<Control>k")));
    }

    /// Share screen and Search chats are never heard in the same window.
    #[test]
    fn commands_in_different_windows_do_not_collide() {
        let keymap = Keymap::default();
        assert!(keymap
            .conflicts(Command::ShareScreen, &chord("<Control>k"))
            .is_empty());
        assert!(keymap
            .shares(Command::ShareScreen, &chord("<Control>k"))
            .is_empty());
        assert_eq!(
            keymap.conflicts(Command::ShareScreen, &chord("<Control>m")),
            [Command::MuteParticipant]
        );
    }

    #[test]
    fn a_refused_chord_changes_nothing() {
        let mut overrides = Overrides::default();
        assert_eq!(overrides.assign(Command::SearchChats, chord("k")), None);
        assert!(overrides.is_empty());
    }

    /// Only differences are stored, so a future default still reaches every
    /// command the user never touched.
    #[test]
    fn choosing_the_default_again_stores_nothing() {
        let mut overrides = Overrides::default();
        overrides.assign(Command::Reply, chord("q"));
        assert!(!overrides.is_empty());
        overrides.assign(Command::Reply, chord("r"));
        assert!(overrides.is_empty());
    }

    #[test]
    fn resetting_takes_the_default_back_from_whoever_has_it() {
        let mut overrides = Overrides::default();
        overrides.assign(Command::Forward, chord("r"));
        let keymap = Keymap::new(&overrides);
        assert_eq!(keymap.chord(Command::Reply), None);

        let losers = overrides.reset(Command::Reply);
        assert_eq!(losers, [Command::Forward]);
        let keymap = Keymap::new(&overrides);
        assert!(keymap.is_default(Command::Reply));
        assert_eq!(keymap.chord(Command::Forward), None);
    }

    #[test]
    fn resetting_everything_is_the_defaults() {
        let mut overrides = Overrides::default();
        overrides.assign(Command::Reply, chord("<Control>k"));
        overrides.assign(Command::Attach, chord("<Alt>a"));
        assert!(Keymap::new(&overrides).is_customized());
        overrides.reset_all();
        assert_eq!(Keymap::new(&overrides), Keymap::default());
    }

    /// A hand-edited file that gives two commands one chord cannot make
    /// either unreachable in a way the editor would not show: the first in
    /// table order keeps it.
    #[test]
    fn a_repeated_chord_in_the_file_is_given_once() {
        let overrides = settings_file(r#"{"reply": "q", "edit": "q"}"#);
        let keymap = Keymap::new(&overrides);
        assert!(keymap.matches(Command::Reply, &chord("q")));
        assert_eq!(keymap.chord(Command::Edit), None);
    }

    /// The chord such a file repeats, given to a third command: the copy
    /// that already lost it holds nothing to report, but it must not take
    /// the chord back from the command the user just gave it to.
    #[test]
    fn a_chord_moved_past_a_repeat_in_the_file_stays_where_it_was_put() {
        let mut overrides = settings_file(r#"{"reply": "q", "edit": "q"}"#);
        // Only Reply held it, so only Reply has lost something to say.
        assert_eq!(
            overrides.assign(Command::Forward, chord("q")),
            Some(vec![Command::Reply])
        );
        let keymap = Keymap::new(&overrides);
        assert!(keymap.matches(Command::Forward, &chord("q")));
        assert_eq!(keymap.chord(Command::Reply), None);
        // Edit had no shortcut before, and has none now.
        assert_eq!(keymap.chord(Command::Edit), None);
    }

    /// GDK reports F25 to F35 on keyboards that have them, but the settings
    /// file reads only F1 to F24, so such a chord would be kept for one run
    /// and silently gone at the next: it is refused in the editor instead.
    #[test]
    fn a_key_the_settings_file_cannot_read_back_is_refused() {
        for (command, modifier) in [(Command::Reply, false), (Command::SearchChats, true)] {
            let high = Chord::new("F25", modifier, false, false);
            assert!(!accepts(command, &high), "{command:?}");
            assert_eq!(
                Capture::Waiting.step(command, Some(&high)),
                CaptureStep::Ignore
            );
            let mut overrides = Overrides::default();
            assert_eq!(overrides.assign(command, high), None);
            assert!(overrides.is_empty());
            // The highest key the file does read is still a shortcut.
            assert!(accepts(command, &Chord::new("F24", modifier, false, false)));
        }
    }

    /// The user's choice beats a default that arrives later on the same key.
    #[test]
    fn a_users_chord_outranks_a_default_on_the_same_key() {
        let overrides = settings_file(r#"{"reply": "e"}"#);
        let keymap = Keymap::new(&overrides);
        assert!(keymap.matches(Command::Reply, &chord("e")));
        assert_eq!(keymap.chord(Command::Edit), None);
    }

    #[test]
    fn overrides_round_trip_through_json_and_keep_unknown_ids() {
        let mut overrides = settings_file(r#"{"from-a-later-version": "<Alt>x"}"#);
        overrides.assign(Command::Reply, chord("<Control>k"));
        let text = serde_json::to_string(&overrides).expect("serialize");
        assert!(text.contains(r#""search-chats":null"#), "{text}");
        assert!(
            text.contains(r#""from-a-later-version":"<Alt>x""#),
            "{text}"
        );
        let back: Overrides = serde_json::from_str(&text).expect("deserialize");
        assert_eq!(back, overrides);
    }

    #[test]
    fn the_editor_waits_through_modifiers_and_refused_keys() {
        let waiting = Capture::Waiting;
        let reply = Command::Reply;
        for key in ["Control_L", "Shift_L", "space", "BackSpace", "Down"] {
            let pressed = Chord::new(key, false, false, false);
            assert_eq!(waiting.step(reply, Some(&pressed)), CaptureStep::Ignore);
        }
        assert_eq!(waiting.step(reply, None), CaptureStep::Ignore);
        assert_eq!(
            waiting.step(Command::SearchChats, Some(&chord("k"))),
            CaptureStep::Ignore
        );
    }

    #[test]
    fn enter_resets_before_a_chord_and_confirms_after_one() {
        let enter = chord("Return");
        assert_eq!(
            Capture::Waiting.step(Command::Reply, Some(&enter)),
            CaptureStep::Reset
        );
        let held = Capture::Holding(chord("q"));
        assert_eq!(
            held.step(Command::Reply, Some(&enter)),
            CaptureStep::Confirm(chord("q"))
        );
        // Control Enter is a chord, not a confirmation.
        assert_eq!(
            held.step(Command::Reply, Some(&chord("<Control>Return"))),
            CaptureStep::Hold(chord("<Control>Return"))
        );
    }

    /// The editor opens on Enter or Space in the command list, and a key
    /// held a little too long repeats into it: as input, the repeat of
    /// Enter restored the default and closed the editor at once.
    #[test]
    fn the_key_that_opened_the_editor_is_not_input() {
        for opening in ["Return", "KP_Enter", "space"] {
            assert!(may_be_opening_key(Some(&chord(opening))), "{opening}");
        }
        for other in ["<Control>Return", "<Shift>space", "q", "Escape"] {
            assert!(!may_be_opening_key(Some(&chord(other))), "{other}");
        }
        assert!(!may_be_opening_key(None));
    }

    #[test]
    fn escape_cancels_whatever_is_held() {
        for state in [Capture::Waiting, Capture::Holding(chord("q"))] {
            assert_eq!(
                state.step(Command::Reply, Some(&chord("Escape"))),
                CaptureStep::Cancel
            );
        }
    }

    /// Said once: a held-down chord repeats its key press, and a repeat is
    /// not a new chord.
    #[test]
    fn a_repeated_chord_is_said_once() {
        let pressed = chord("<Control><Shift>r");
        let step = Capture::Waiting.step(Command::RecordVoice, Some(&pressed));
        assert_eq!(step, CaptureStep::Hold(pressed.clone()));
        let held = Capture::Holding(pressed.clone());
        assert_eq!(
            held.step(Command::RecordVoice, Some(&pressed)),
            CaptureStep::Ignore
        );
        assert_eq!(
            held.step(Command::RecordVoice, Some(&chord("<Alt>r"))),
            CaptureStep::Hold(chord("<Alt>r"))
        );
    }
}
