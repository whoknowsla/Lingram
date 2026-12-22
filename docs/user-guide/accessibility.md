# Accessibility guide

Lingram is built to be used entirely with a keyboard and the Orca screen
reader. This guide explains how its lists, regions, announcements, menus and
dialogs behave, so you know what to expect, and ends with short procedures
for common tasks. The full key reference is in
[Keyboard shortcuts](keyboard-shortcuts.md); moving around the window is
described in [Finding your way around](navigation.md).

## Using Lingram with Orca

No special setup is needed. Start Orca as usual, then start Lingram. GTK, the
toolkit Lingram uses, talks to Orca through the desktop's accessibility
service.

When Lingram starts, focus goes to the first chat as soon as the chat list
has loaded, and Lingram says "Chat list". If you have already moved
somewhere else by then, for example into the search box, focus is left where
you are.

Starting Lingram a second time does not open a second window; it brings the
running one forward.

If Orca says nothing at all in Lingram, see
[Troubleshooting](troubleshooting.md#orca-says-nothing).

## How lists work

The chat list, the search results, the message history, the Settings
categories, a video chat's participants and Lingram's other lists all work
the same way:

- A list is a single `Tab` stop. `Tab` moves past the whole list to the next
  region; it does not walk through its rows.
- Inside a list, `Up` and `Down` move from row to row.
- Each row is read as one complete sentence. A chat row, for example, gives
  the chat's name, its last message and its unread state in one go, and a
  message row gives the sender, any reply or forward, the content, and the
  time and delivery state. Nothing on the row is read twice.
- `Left` and `Right` do nothing in a list, so a chat or message is never
  opened by accident.
- `Enter` activates the row; the `Menu` key or `Shift+F10` opens its menu.

## Regions and the Tab key

The main window is divided into regions, and `Tab` and `Shift+Tab` move from
one region to the next: the navigation menu button, the search box, the chat
list, the conversation header's buttons, the message history, and the
message box with its buttons. Some regions appear only when they apply, such
as the reactions to a message or a bot's buttons under it. The exact order,
and how split view keeps `Tab` inside the conversation window, are described
in [Moving between regions with Tab](navigation.md#moving-between-regions-with-tab).

## How Lingram speaks

Lingram tells Orca about changes you could not otherwise notice: a message
arriving, a send failing, a download finishing. It does this with screen
reader announcements, which Orca speaks without moving your focus.

### Kinds of announcement

Every announcement has one of these kinds:

- **Urgent**: errors, failures and things that need you now, such as "Message
  not sent", an incoming call, a message you were on being deleted, or a
  recording starting. Always spoken, and it interrupts.
- **Navigation**: where the keyboard just moved when Orca cannot tell by
  itself, for example the suggestion you arrowed to in the message box's
  suggestion list, the emoji category, a player's volume, or a key pressed in
  the shortcut capture window. Always spoken.
- **Informational**: state that you cannot see otherwise, such as new
  messages in the open conversation, a restored draft, the result of a jump,
  connection changes, or "Sending photo".
- **Confirmations**: confirmations of something you just did and can check
  for yourself, such as "Copied", "Selected" or "Cancelled".

Lingram also paces announcements so they do not pile up. An informational
announcement that repeats the previous one word for word is dropped. Several
messages that arrive together are read together. "New messages below" is
said at most every few seconds. A connection change is held for a few
seconds, so a connection that drops and comes straight back is not reported
twice.

### The Spoken announcements setting

Settings > Accessibility and behaviour > **Spoken announcements** chooses
how much Lingram says on its own:

- **Quiet, only errors and what I ask for**: urgent and navigation
  announcements only.
- **Important, also new messages and drafts** (the default): also every
  informational announcement.
- **Verbose, also confirmations such as Copied**: also the confirmations.

When you change it, Lingram says "Announcements:" and the new level.

### Which window speaks

Lingram speaks from the window you are in: the main window, split view's
conversation window, a call window, a player window or the shortcut capture
window. An account you are not looking at never speaks and never moves your
focus; its notifications still appear on the desktop.

## Sound cues

Settings > Notifications and sounds > **Sound cues** turns the short sounds
for messages on or off. When on, a sound plays when a message you sent
reaches Telegram, and when a message arrives in the open conversation. Cues
play only while the Lingram window is active, and not for muted chats. A cue
is never the only signal: everything that plays a sound is also announced or
readable on the message. Calls have their own ringing, connecting and ending
sounds, which this switch does not affect.

## Where focus goes

Lingram moves focus deliberately and never leaves it on something that has
disappeared.

- **At start-up**: the first chat, as described above.
- **Opening a chat**: the first unread message; if there is none, the newest
  message. In an empty chat focus goes to the message box, or to what stands
  in its place: **Join**, **Unblock**, or the read-only field that says why
  you cannot write there.
- **Closing a conversation** with `Escape`: back to the chat's row in the
  chat list.
- **When the message you are on is deleted**: the message that takes its
  place in the list, and Lingram says "Message deleted".
- **After a menu or dialog closes**: back where you were. Cancelling the
  Attach menu returns to the **Attach** button.
- **Closing the emoji picker**: the message box.
- **Going back in Settings**: the category row you opened.
- **Answering a call** from the call window: the **Mute microphone** button.

## Menus and submenus

Press the `Menu` key or `Shift+F10` on a chat, message, topic, member or
participant to open its menu. Move with `Up` and `Down` and press `Enter`.

- A menu lists only what you can really do in that place. Lingram asks
  Telegram first, so there are no unavailable items to step over.
- Where an item has a keyboard shortcut, the menu shows it.
- A submenu, such as **Call** in a chat's menu, opens with `Enter` or
  `Right`. `Left` or `Escape` goes back one level to the item you opened it
  from; `Escape` at the top level closes the menu.

## Dialogs

- `Tab` and `Shift+Tab` move between a dialog's fields and buttons; `Escape`
  closes it without doing anything.
- Questions that could lose something or put you at risk have **Cancel** as
  their default button: deleting messages, logging out, opening a risky file,
  resetting all shortcuts and similar. Pressing `Enter` without choosing
  therefore does nothing harmful.
- Dialogs that send something you have just prepared, such as a photo's
  caption or a new poll, have **Send** or **Create** as their default button.
- When something in a dialog is not right, a status line says what, as you
  type, and the button that would fail stays unavailable until it is fixed.
  The poll dialog and the caption length check work this way.
- Inside a dialog, `Escape` closes an open drop-down list or menu first, and
  only then the dialog.

## Drop-downs

Settings and dialogs use drop-downs for choices with a fixed set of answers.
Each drop-down is named by the label beside it, which never changes, so Orca
reads, for example, "Theme, combo box, Follow the system". The description
under it is read as the drop-down's description.

Press `Enter`, `Space` or `Alt+Down` to open the list, `Up` and `Down` to move,
`Enter` to choose and `Escape` to close without choosing.

In call windows, the microphone, speaker and camera are chosen from menu
buttons instead, such as "Microphone: System default". Opening the menu and
moving through it changes nothing until you press `Enter`, so a live call is
never switched to devices you merely pass on the way.

## Controls that are not shown

When something is not possible in a chat, Lingram leaves its control out
rather than showing it greyed out, so you do not have to step past dead
controls. For example, there is no **Attach** button where nothing can be
attached, no call buttons in chats that cannot be called, and no message box
in a channel where you cannot post. There, a read-only field takes the
message box's place and says why, for example "Only admins can post in this
channel", so you find it where you would go to write.

A few controls are unavailable for a moment instead: Settings controls until
their value has been read from Telegram, and a dialog's main button until
the dialog is filled in correctly.

## Escape

`Escape` always goes back one step, from the innermost thing outwards: it
closes a dialog or menu, cancels a recording, clears a search, closes the
suggestion list, leaves selection mode, cancels a reply or edit, returns from
a jump, and finally closes the conversation. The full order is in
[Leaving a conversation with Escape](navigation.md#leaving-a-conversation-with-escape).

In call windows, `Escape` returns to the main window and the call continues.

## Common tasks

### Reading new messages in a chat

1. In the chat list, move to the chat with `Up` and `Down`. Its row says how
   many unread messages it has.
2. Press `Enter`. Focus lands on the first unread message.
3. Press `Down` to read each following message.
4. When you are done, press `Escape` to move to the message box, and
   `Escape` again to return to the chat list.

### Replying to a message

1. In the message history, move to the message.
2. Press `R`. Focus moves to the message box, which says who you are
   replying to.
3. Type your reply and press `Enter`.

To cancel the reply instead, press `Escape` in the message box.

### Finding and opening a chat by name

1. Press `Ctrl+K`. Focus moves to the search box.
2. Type part of the chat's name, or a public @username.
3. Press `Down` to move to the results, then `Up` and `Down` to find the
   chat.
4. Press `Enter` to open it.

### Answering a call and comparing the verification emoji

1. When a call comes in, Lingram says "Incoming voice call" and the call
   window comes forward with focus on **Accept call**. Press `Enter`, or press
   `Ctrl+Shift+A` from wherever you are.
2. When the call is connected, Lingram says "Call connected".
3. In the call window, `Tab` to the button named "Encryption key:" followed
   by four emoji.
4. Read the four emoji to the other person and listen to theirs. If they are
   the same, the call is secure.
5. Press `Escape` to go back to your chats while the call continues, and
   `Ctrl+Shift+C` to return to the call.

More is in [Calls](calls.md).

### Sending a voice message

1. Open the chat.
2. Press `Ctrl+R`. Lingram says "Recording".
3. Speak your message.
4. Press `Ctrl+R` again to send it, or `Escape` to throw it away.

### Changing a keyboard shortcut

1. Press `Ctrl+Tab` until Lingram says "Settings", move to **Keyboard
   shortcuts** and press `Enter`.
2. Open a category with `Enter`, move to the shortcut and press `Enter`.
3. Press the new key combination, then `Enter` to confirm.

The rules for which keys are allowed are in
[Keyboard shortcuts](keyboard-shortcuts.md#changing-a-shortcut).

## What is not read on purpose

- **Reactions** are not part of a message's sentence, so moving through the
  history stays quick. When a message has reactions, `Tab` from it reaches a
  list of its reactions and their counts, and `Shift+Tab` returns to the
  message.
- **Pictures that only decorate**, such as the initials in a chat's round
  picture, are hidden from Orca. Text you can see on a row is part of the
  row's sentence and is not read again separately.
- **Typing and other activity** in a chat replaces the status in the
  conversation header, which is read with the chat's name, but it is never
  announced while you read.
- **Notifications from secret chats** never show the message; they say "You
  have a new secret message". Other notifications show the message only when
  previews are on for that type of chat in Settings.

## Known accessibility limitations

- With Orca's punctuation level set to Most or All, some announcements are
  read with punctuation names, because they contain colons, semicolons or
  parentheses, for example "Could not be read:" followed by the reason.
- In Settings > Account, the **Phone number** row shows a dash until your
  profile has been read, or when there is no number; Orca may read it as
  "em dash".
- On Wayland, an incoming call's window may not take focus by itself; use
  `Alt+Tab` or `Ctrl+Shift+A`.
- What else Lingram does not do yet is listed in
  [Limitations](limitations.md).
