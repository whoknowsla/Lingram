# Keyboard shortcuts

This page describes how changeable keyboard shortcuts work in the code: the
registry that declares them, how a key press is matched, how the user's changes
are stored and resolved, which keys may never be a shortcut, the editor that
captures a new key, and how descriptions name keys. The complete list of keys
for users is in the user guide's
[keyboard shortcuts reference](../user-guide/keyboard-shortcuts.md); it is not
repeated here.

## Fixed keys and changeable keys

Lingram has two kinds of keys.

- **Fixed keys** are the ones an accessible role promises: the arrows, `Tab`
  and `Shift+Tab`, `Enter`, `Space`, `Escape`, `Page Up` and `Page Down`, the
  `Menu` key and `Shift+F10`, and the media players' key map
  (`tg_core::playback::playback_command`). They are handled directly in the
  widgets' key controllers and never change.
- **Changeable keys** are commands declared in `crates/tg-core/src/shortcuts.rs`.
  There are 25, in four categories. The user can give any of them another key,
  or none, in Settings > Keyboard shortcuts.

Everything below is about the changeable keys.

## The registry

Every changeable shortcut is one entry in the `commands!` table in
`crates/tg-core/src/shortcuts.rs`. One entry is the whole declaration (see
invariant 120 in [Design decisions and invariants](design-decisions.md)). An
entry looks like this:

```rust
Attach {
    id: "attach",
    category: Conversation,
    default: "<Control><Shift>a",
    heard_in: [Main],
    layer: Always,
    keys: Modified,
}
```

Every field is required:

- `id`: the stable name the settings file stores a change under. Never rename
  one: a renamed id silently resets every user's change to that shortcut.
- `category`: the group it is listed under in Settings > Keyboard shortcuts
  (`Category::General`, `Conversation`, `History` or `Calls`, listed in
  `Category::ALL` order; `History` is shown as "Message history"). The settings
  page is built from `Category::commands`, so the entry alone puts the command
  on it, editable, with its default and a way to restore it.
- `default`: the key in GTK's accelerator syntax (`"<Control><Shift>p"`,
  `"F5"`, `"r"`).
- `heard_in`: the windows its handler listens in. `Main` is everything in the
  main window (chat list, conversation, history) and split view's conversation
  window; `CallWindow` is a private call's window; `VideoChat` is a video
  chat's window. This is what decides which commands can collide: two commands
  that share a place are within reach of each other.
- `layer`: `Always`, or `DuringCall` for a key that only means something while
  there is a call and then wins over an everyday command on the same key.
- `keys`: `Modified` for a command heard wherever a text field may have focus,
  `ListKey` for one heard only while the message history has focus, where plain
  keys are allowed. This selects the rules in [`accepts`](#keys-that-cannot-be-a-shortcut).

The macro generates the `Command` enum, `Command::ALL` in table order (the
order a category page lists commands and the order defaults claim keys), and a
private `Spec` per command. A compile-time check stops the build if
`Command::ALL` and the enum's discriminants ever disagree.

The module's tests hold the table to its own rules: every command is in exactly
one category (`every_command_is_in_exactly_one_category`), ids are unique and
read back (`ids_are_unique_and_read_back`), every default passes `accepts`
(`every_default_obeys_its_own_rules`), and the defaults resolve to themselves
with no default losing its key to another
(`the_defaults_are_the_keymap_nobody_changed`).

## Chords, keymaps and overrides

The types in `crates/tg-core/src/shortcuts.rs` carry no GTK; a key is a GDK key
name such as `"a"`, `"F5"` or `"Return"`.

- **`Chord`** is a key plus Control, Alt and Shift. Super, Hyper and Meta have
  no field on purpose: the window manager owns them, so a chord that needs one
  is not a chord the client can promise to hear. `Chord::new` folds a letter to
  lower case with Shift carried as a modifier, folds the keypad onto the keys it
  duplicates (keypad 1 is 1), and folds hand-edited names such as `return` or
  `page_up` onto GDK's spelling. `Chord::parse` and `Chord::to_accelerator`
  read and write GTK's accelerator syntax; `parse` refuses a chord that needs
  Super and a function key GDK never produces, such as `F25` or `F05`.
- **`Overrides`** is what the settings file keeps: a map from command id to an
  accelerator string, or `null` for a command the user left without a
  shortcut. It holds only what differs from a default, so a default changed in
  a later version still reaches every command the user never touched. An id
  this version does not know is kept, so moving to an older build and back
  loses nothing. A stored chord the command may no longer have (a hand edit, or
  a rule added since) is ignored and the default applies. It is the
  `shortcuts` field of `AppSettings` in `crates/tg-core/src/settings.rs`,
  written to `settings.json` in the data directory.
- **`Keymap`** is every command's chord once the overrides are applied.
  `Keymap::new` gives the user's own choices the first claim, then the
  defaults, each in table order; a command whose chord is already claimed by a
  colliding command goes without. That order means a later version's new
  default can never take a key the user already moved onto another command,
  and a hand-edited file that repeats a chord is harmless. The questions a
  handler or the editor asks are `chord`, `matches`, `command_among`,
  `is_default`, `is_customized`, `conflicts` and `shares`.

## How a key press is matched

The keymap in force is cached in `tg-gtk`'s preferences:
`Prefs::keymap` (`crates/tg-gtk/src/prefs.rs`) returns an `Rc<Keymap>`, and the
cache is rebuilt only when a preference write changes the `shortcuts` field.
Every handler asks for it at the moment of the key press, so a change in
Settings applies to the next key without anything being rebuilt or rebound
(invariant 96).

Every handler turns its event into a chord with `keymap::chord_of` in
`crates/tg-gtk/src/keymap.rs`. It reads the key through the current event's
`gdk_key_event_get_match` (`KeyEvent::match_` in gtk4-rs), which is what GTK's
own accelerators use: Shift is carried as a modifier, a letter is folded to
lower case, and a modifier the keyboard layout consumed is dropped. The same
physical chord therefore reads the same when it is captured in Settings and when
it is pressed later. It returns `None` for a chord held with Super, Hyper or
Meta and for a modifier pressed on its own.

The handlers then ask the keymap, never compare `gdk::Key` values:

- A single command: `chat_view::pressed` (`crates/tg-gtk/src/chat_view.rs`)
  answers whether a key press is a given command's, for `Command::Attach`,
  `Command::EmojiPicker` and `Command::RecordVoice`.
- A group of commands: the history's key controller collects
  `Category::History.commands()` and asks `Keymap::command_among` which one the
  chord is, then runs it in `history_command`. The shell does the same for
  `NextTab` and `PreviousTab`, `SearchChats` and `SearchConversation`, and
  `VoiceCall` and `VideoCall` (`crates/tg-gtk/src/app.rs`).
- Call keys: `calls::Coordinator::handle_shell_key` and
  `group_calls::Coordinator::handle_shell_key` match `AnswerCall`,
  `DeclineCall`, `MuteMicrophone` and `ReturnToCall` (a video chat answers only
  the last two), and the video chat's own window matches `MuteMicrophone`,
  `ShareScreen` and `MuteParticipant`
  (`crates/tg-gtk/src/calls.rs`, `crates/tg-gtk/src/group_calls.rs`).

`crates/tg-gtk/src/keymap.rs` states the rule this enforces: nothing else in the
GTK layer names a key the user can change.

## Layers, and why call keys win

A `DuringCall` command is heard only while there is a call, and while there is
one it is heard first. `app::install_call_keys` puts a capture-phase key
controller on the main window and on split view's conversation window. It asks
every account's private-call and video-chat coordinators in account order,
because a call rings on the account it was made to, not the one on screen.
Capturing at the window is what lets it see a key before the conversation's
handlers below it.

That is why a call command may share a chord with an everyday one. By default
`Ctrl+Shift+A` is both `Attach` (`Always`) and `AnswerCall` (`DuringCall`): while
a call rings it answers, otherwise it attaches. Answer and Decline act only
while `tg_core::call::awaits_answer` holds (invariant 95); outside that window
the key falls through to what it meant before. Two commands of the same layer
within reach of each other may never share a chord.

## Conflicts and reassignment

Two commands collide when they are different commands in the same layer that
share at least one place in `heard_in`. Everything in the main window is one
place, because its handlers nest and a window-level capture handler sees a key
before the history list below it does. So giving `Reply` the key `Ctrl+K`
takes it from `SearchChats`, rather than leaving `Reply` a key that never
fires.

The rule is Unigram's (`ShortcutsService.cs`, `Update`): taking a chord that
another command holds moves it, and the other command is left with none.

- `Keymap::conflicts` lists who would lose the chord. The editor says so in the
  sentence it speaks when the chord is pressed, before the user confirms
  (`tg_summary::shortcut_held`).
- `Overrides::assign` makes the change and returns the commands that lost the
  chord; they are stored as `null`. After the editor closes, the loss is
  announced as `Class::Info` (`tg_summary::shortcut_taken_from`). `assign`
  returns `None`, changing nothing, for a chord `accepts` refuses.
- `Keymap::shares` lists commands in the other layer that keep the chord beside
  this one. That is said, never refused: the editor adds "Outside calls it
  stays the shortcut for …" or "During a call it is the shortcut for …
  instead".
- `Overrides::reset` puts one command back on its default, taking it from
  whoever holds it, and returns those; `Overrides::reset_all` clears every
  change.

## Keys that cannot be a shortcut

`shortcuts::accepts(command, chord)` decides whether a command may have a
chord (invariant 97). For every command it refuses:

- a modifier or lock key on its own, and dead keys;
- `Escape`, `Backspace`, the `Menu` key and `Insert` (the screen reader's own
  modifier), whatever is held with them;
- `Tab` and `Space` on their own, with `Shift` or with `Alt`. Held with
  `Ctrl` (and optionally `Shift`) they type nothing, so `Ctrl+Tab` and
  `Ctrl+Shift+Tab` may be shortcuts for a command heard anywhere in the
  window (a list's tab stop takes them before a history command could), and
  `Ctrl+Space` may be one for a message history command only, because
  anywhere text is typed it switches the input method;
- `Shift+F10`, the other context-menu key;
- a bare `Enter`, which activates a row and confirms in the editor;
- a chord that would not read back as itself from the settings file.

For a `Modified` command, heard wherever a text field may have focus, it also
refuses:

- any chord without Control or Alt, unless the key is a function key `F1` to
  `F24` (Unigram's `TryGetShortcut` rule), because a plain or Shift-only key
  would be typed instead;
- the caret keys (arrows, `Home`, `End`, `Page Up`, `Page Down`), `Enter` and
  `Delete`, with any modifiers;
- a text field's own Control keys: `Ctrl+A`, `Ctrl+C`, `Ctrl+V`, `Ctrl+X`,
  `Ctrl+Z`, `Ctrl+Y`, `Ctrl+Shift+Z`, `Ctrl+Shift+U` (Unicode entry),
  `Ctrl+.` and `Ctrl+;` (GTK's emoji chooser), `Ctrl+/` and `Ctrl+\`.

GTK also binds `Ctrl+Shift+A` to unselect all in a text field. That one chord
is deliberately left to `Attach` (and to `AnswerCall` during a call).

A `ListKey` command, heard only in the message history, may have plain keys,
as `Reply` has always had `r`. Only the keys that move the list cursor need
Control or Alt there.

## The shortcut editor

Settings > Keyboard shortcuts is built in `crates/tg-gtk/src/settings/shortcuts.rs`:
a list of the four categories with a **Reset all shortcuts** button after it, a
page per category listing its commands, and an editor that captures a new key.
Each command row reads "command: key" and is rewritten in place whenever the
shortcuts change, from this editor, Reset all, or another account's Settings
page; a list rebuilt under the reading cursor would lose the user's place.

`Enter` on a command row opens the editor. It is a separate modal window,
transient for the main window, because it is a mode (invariant 98): while it is
open every key belongs to it, `Tab` and `Enter` included, and a separate window
is what tells the screen reader the mode began and ended. Its key controller
runs in the capture phase and stops every key. Its **Cancel**,
**Restore default** and **Save** buttons are for the pointer only and never
take focus, because a focused button would take `Enter` and `Space` from the
editor.

The rules are `shortcuts::Capture::step`, which turns one key press into a
`CaptureStep`:

- a modifier on its own, a key the command may not have, or the chord already
  held (key repeat): `Ignore`, and nothing is said;
- a new acceptable chord: `Hold`, said once;
- `Enter` with a chord held: `Confirm`;
- `Enter` before any chord: `Reset`, which restores the default;
- `Escape`: `Cancel`, which changes nothing.

What is spoken, all through the [announcer](accessibility.md#announcements):

- The prompt (`tg_summary::shortcut_capture_prompt`) is `Class::Navigation`,
  and waits until the window is active, so the window's own arrival is not
  spoken over it. It states the rule for the keys once, because refused keys
  are ignored in silence afterwards.
- The held chord (`tg_summary::shortcut_held`) is `Class::Navigation`: the key,
  who would lose it, who shares it, and "Enter confirms, Escape cancels." The
  label that shows the chord is deliberately not a `Status` node, which would
  say it a second time.
- After a confirm, a lost key is announced as `Class::Info`; a refusal after
  all is `Class::Urgent` and leaves the editor open; a reset is `Class::Info`.

Leaving the editor returns focus to the command's row, which by then reads the
key in force; leaving a category page returns focus to the category's row.
**Reset all shortcuts** asks first, unless nothing has been changed, in which
case it only says so.

## How keys are named in descriptions

Only `tg-summary` names a changeable key, and only from the keymap in force
(`crates/tg-summary/src/shortcuts.rs`). A description that still said
"Control R" after the user moved recording to another key would be a control
that lies.

- `chord_spoken` says a chord in whole words ("Control Shift A"), because
  "Ctrl" is read letter by letter by more than one speech synthesizer;
  `chord_visible` shows it as "Ctrl+Shift+A". Both name the key in the
  interface language.
- `shortcut_command_label` names each command. It is an exhaustive match, so a
  new command does not compile until it has a name.
- The sentences that mention a key are built here, falling back to a sentence
  without a key when the command has none: `history_key_description`,
  `attach_button_description`, `record_button_description`,
  `recording_status`, `emoji_button_description`, `comments_hint`,
  `failed_send_footer`, `call_still_running`, `voice_call_button_description`,
  `video_call_button_description`, `video_chat_button_description`,
  `call_refusal`, `participants_description` and `shortcut_hint` ("Shortcut:
  Control Shift M").
- Menu accelerators come from the same keymap: `MessageAction::accelerator`
  and `ChatAction::accelerator` in `crates/tg-core/src/actions.rs` return the
  accelerator text a menu shows. **Select** shows the selection-mode key
  (`Command::SelectMessages`); `Enter` (open media or a poll) is the row's
  own fixed key.

Descriptions are rewritten when preferences change. `chat_view::describe_shortcuts`
rewrites every description in the conversation that names a key (the history,
the record, attach, emoji and call buttons) on every preference change, and the
settings rows are rewritten by their own listener.

## Adding a shortcut

1. Add one entry to the `commands!` table in `crates/tg-core/src/shortcuts.rs`,
   with a doc comment saying what it does. Choose an `id` you will never
   rename, the `category` it is listed under, a `default` that passes
   `accepts`, every window its handler will listen in for `heard_in`, the
   `layer`, and `keys: Modified` unless it is heard only in the message
   history. Do not add enum variants, `ALL` entries or match arms by hand, and
   do not derive the layer or the key policy from the category: `VoiceCall`
   and `VideoCall` are listed under Calls but are `Always`.
2. Run `cargo test -p tg-core shortcuts`. The tests refuse a default that
   breaks the command's own key rules or collides with another default.
3. Build. The compiler stops at `tg_summary::shortcut_command_label`; add the
   arm, and add the catalog message it uses (`shortcuts-command-<id>`) to
   `crates/tg-i18n/locales/en/shortcuts.ftl` and to every other locale (see
   [the localisation page](localization.md)).
4. Write the handler in each window named in `heard_in`. Convert the event with
   `keymap::chord_of` and ask `Prefs::keymap()` (`matches` or
   `command_among`); never test a `gdk::Key` for a changeable command. A
   `DuringCall` command belongs in the call coordinators' key handling, so it
   is seen before everyday handlers.
5. If any description, status or menu should mention the key, build that
   sentence in `crates/tg-summary/src/shortcuts.rs` from the keymap, with a
   form for a command that has no key, and make sure it is rewritten when
   preferences change (in `chat_view::describe_shortcuts` for the
   conversation, or a `Prefs::connect_changed` listener elsewhere).
6. Nothing is needed for the settings page: the command appears on its
   category's page automatically. The AT-SPI fixture asserts the category rows'
   names, including their shortcut counts ("General, 4 shortcuts",
   "Message history, 11 shortcuts" in `scripts/check_atspi.py`), so a new
   command in one of those categories means updating that expected name; run
   `scripts/check-atspi.sh` (see [the testing page](testing.md)).
7. Add the key to the user guide's
   [keyboard shortcuts reference](../user-guide/keyboard-shortcuts.md).
