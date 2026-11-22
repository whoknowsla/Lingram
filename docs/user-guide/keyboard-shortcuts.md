# Keyboard shortcuts

This page lists every key Lingram responds to. It has two parts:

- [Changeable shortcuts](#changeable-shortcuts): the 28 shortcuts you can
  give other keys in Settings. The tables show their default keys.
- [Keys that cannot be changed](#keys-that-cannot-be-changed): the keys that
  belong to lists, text boxes, menus, dialogs, players and call windows.

The last part, [Changing a shortcut](#changing-a-shortcut), explains how to
give a command another key and which keys are not allowed.

Keys are written as they are printed on the keyboard, joined with plus signs:
`Ctrl+Shift+A` means hold Control and Shift and press A. Letters are not case
sensitive. The keys on the numeric keypad work the same as their main
keyboard equivalents.

"Main window" in these tables includes the separate conversation window that
opens when Split view is on (see [Settings](settings.md#appearance)).

## Changeable shortcuts

Every command below can be given another key in Settings > Keyboard
shortcuts. If you have changed a key, use your key instead of the default.
Descriptions that Lingram reads out, such as a button's description, always
name the key currently in force.

### General shortcuts

These work anywhere in the main window, including inside an open
conversation.

| Action | Default key | Works in | Only during a call |
| --- | --- | --- | --- |
| Next tab | `Ctrl+Tab` | Main window | No |
| Previous tab | `Ctrl+Shift+Tab` | Main window | No |
| Search chats | `Ctrl+K` | Main window | No |
| Search this conversation | `Ctrl+F` | Main window | No |

- **Next tab** and **Previous tab** move along the tabs, from the last back
  to the first and the other way round. They say the tab's name and put focus
  in its list.
- **Search chats** moves focus to the search box above the chat list. From
  the Contacts or Settings tab it first returns to the **Chats** tab and says
  so.
- **Search this conversation** opens the search window for the conversation
  that is open, returning to the **Chats** tab first when the conversation is
  on it. With no conversation open, it moves to the search box, like
  **Search chats**. Neither works on the sign-in screen.

### Conversation shortcuts

These work anywhere in an open conversation: in the message history, the
message box and on the buttons around it. They do nothing while no
conversation is open.

| Action | Default key | Works in | Only during a call |
| --- | --- | --- | --- |
| Attach | `Ctrl+Shift+A` | Main window | No |
| Emoji picker | `Ctrl+Shift+E` | Main window | No |
| Pinned messages | `Ctrl+Shift+P` | Main window | No |
| Recent actions | `Ctrl+Shift+R` | Main window | No |
| Record a voice message | `Ctrl+R` | Main window | No |

- **Attach** opens the Attach menu. It does nothing in a chat where you cannot
  attach anything. While a call is ringing, the same default key answers the
  call instead (see [Call shortcuts](#call-shortcuts)).
- **Emoji picker** opens the emoji picker, or closes it if it is open. It
  works only in chats where you can write.
- **Pinned messages** opens the search window with the chat's pinned
  messages.
- **Recent actions** opens a group's or channel's recent actions, where you
  are an administrator who may read them; elsewhere Lingram says they are
  only for administrators.
- **Record a voice message** starts recording; pressing it again stops and
  sends the recording. `Escape` cancels the recording.

### Message history shortcuts

These work while a message in the message history has focus. In selection
mode, Delete, Copy text and Forward act on all selected messages.

| Action | Default key | Works in | Only during a call |
| --- | --- | --- | --- |
| Reply | `R` | Main window | No |
| Edit | `E` | Main window | No |
| Forward | `F` | Main window | No |
| Open comments | `C` | Main window | No |
| Start or end selection mode | `Ctrl+Space` | Main window | No |
| Delete | `Delete` | Main window | No |
| Copy text | `Ctrl+C` | Main window | No |
| Save file | `Ctrl+S` | Main window | No |
| Try sending again | `F5` | Main window | No |
| Open selectable text | `Ctrl+Enter` | Main window | No |
| Jump to the newest message | `Ctrl+End` | Main window | No |

- **Reply** and **Edit** first ask Telegram whether the message can be
  replied to or edited. If not, Lingram says "This message cannot be replied
  to" or "This message cannot be edited". Only your own messages can be
  edited.
- **Open comments** works on a channel post that has comments.
- **Start or end selection mode** starts selection mode with the focused
  message selected; pressed again, it clears the selection and ends the mode.
  In the chat list it does the same with chats; see
  [Choosing several chats](chats.md#choosing-several-chats).
- **Delete** opens the delete question for the focused message, or for every
  selected message in selection mode. On the **Contacts** tab the same key
  deletes the focused contact.
- **Save file** works on a message with a photo, video, file or other media.
- **Try sending again** works on a message that failed to send.
- **Open selectable text** opens the message's text in a read-only window
  where you can move through it with the arrow keys.
- **Copy text** and **Save file** are refused for protected messages; see
  [Media](media.md#protected-messages).

### Call shortcuts

**Voice call** and **Video call** start a call. The others work only while a
call is ringing or running; at other times their keys keep their everyday
meaning.

| Action | Default key | Works in | Only during a call |
| --- | --- | --- | --- |
| Voice call, or a group's video chat | `Alt+V` | Main window | No |
| Video call | `Alt+Shift+V` | Main window | No |
| Answer a call | `Ctrl+Shift+A` | Main window, call window | Yes |
| Decline a call | `Ctrl+Shift+D` | Main window, call window | Yes |
| Mute or unmute the microphone | `Ctrl+Shift+M` | Main window, call window, video chat window | Yes |
| Return to the call window | `Ctrl+Shift+C` | Main window | Yes |
| Share screen in a video chat | `Ctrl+Shift+S` | Video chat window | Yes |
| Mute a video chat participant | `Ctrl+M` | Video chat window | Yes |

- **Voice call, or a group's video chat** acts on the chat row that has focus
  in the chat list, or else on the open conversation. For a person it starts
  a voice call; for a group or channel it starts, joins or returns to the
  video chat. If the chat cannot be called, Lingram says why.
- **Video call** does the same with the camera on. Video chats have no camera
  in Lingram, so in a group it says so.
- **Answer a call** and **Decline a call** act only while a call is ringing.
  At any other time `Ctrl+Shift+A` is **Attach**.
- **Mute a video chat participant** works only while focus is in the
  participant list. It acts on the participant under the cursor; on your own
  row it mutes or unmutes your microphone. See [Calls](calls.md#video-chats).

## Keys that cannot be changed

These keys belong to the kind of control they act on, or to the desktop, and
are the same everywhere in Lingram.

### Anywhere in the main window

This table lists the keys that work wherever you are in the main window.

| Key | Action |
| --- | --- |
| `Tab`, `Shift+Tab` | Move to the next or previous region. Each list is one stop. |
| `Escape` | Go back one step: cancel, close or return, innermost first. The order is described in [Leaving a conversation with Escape](navigation.md#leaving-a-conversation-with-escape). |
| `Menu`, `Shift+F10` | Open the context menu of the focused chat, message, topic or member. |

### Chat list

This table lists the keys of the chat list and of the search results that
replace it while you search.

| Key | Action |
| --- | --- |
| `Up`, `Down` | Move between chats. |
| `Home`, `End` | Move to the first or last chat in the list. |
| `Enter` | Open the chat. |
| `Menu`, `Shift+F10` | Open the chat's context menu, or the menu for the selected chats. |
| `Ctrl+Space` | Start choosing several chats with the focused one ticked, or stop. |
| `Space`, `Enter` while choosing | Tick or untick the focused chat. |
| `Escape` while choosing | Clear the selection and stop choosing. |
| `Left`, `Right` | Do nothing, so that a chat is never opened by accident. |

### Contacts tab

This table lists the keys of the contact list on the **Contacts** tab; see
[Contacts](contacts.md).

| Key | Action |
| --- | --- |
| `Up`, `Down` | Move between contacts. |
| `Enter` | Open the conversation with the contact. |
| `Delete` | Delete the contact, after a question. This is the **Delete** shortcut. |
| `Menu`, `Shift+F10` | Open the contact's menu. |
| `Down` in **Search contacts** | Move to the first contact shown. |
| `Escape` | Clear the search; with no search, return to the **Chats** tab. |

### Search box

This table lists the keys of the search box above the chat list.

| Key | Action |
| --- | --- |
| Typing | Searches chats and public usernames as you type. |
| `Down` | Move to the first result. |
| `Escape` | Clear the search and return to the chat list. |

### Message history

This table lists the keys that work while a message has focus.

| Key | Action |
| --- | --- |
| `Up`, `Down` | Move between messages. |
| `Home`, `End` | Move to the oldest or newest message loaded so far. |
| `Page Up`, `Page Down` | Move a screenful at a time. |
| `Enter` | Open the message's media or poll, a channel post's comments, the conversation with a shared contact, or the message it replies to. |
| `Space` | Play or pause a voice message. In selection mode, `Space` selects instead, on every message. |
| `Ctrl+Space` | Start selection mode with the focused message selected, or end it. |
| `Shift+Left`, `Shift+Right` | Make the voice message that is playing slower or faster. |
| `Menu`, `Shift+F10` | Open all actions for the focused message, or for the selection. |
| `Escape` | Cancel a reply or edit you are writing; otherwise, after a jump to a quoted message, go back to where you were; otherwise move to the message box, or close a chat that has no message box. |

### Selection mode

Selection mode starts when you press `Ctrl+Space` on a message or choose
**Select** in its menu. Each message then has a check box.

| Key | Action |
| --- | --- |
| `Space` | Select or deselect the focused message. |
| `Menu`, `Shift+F10` | Open the menu of actions for all selected messages. |
| `Escape`, `Ctrl+Space` | Clear the selection and leave selection mode. |

The message history shortcuts **Delete**, **Copy text** and **Forward** act on
all selected messages.

### Message box

This table lists the keys of the message box. Which key sends is set in
Settings > Accessibility and behaviour with the **Enter sends the message**
switch.

| Key | Action |
| --- | --- |
| `Enter` | Send the message (when **Enter sends the message** is on). |
| `Ctrl+Enter` | Send the message (when **Enter sends the message** is off). |
| `Shift+Enter` | Insert a line break. When **Enter sends the message** is off, `Enter` also inserts a line break. |
| `Up` | In an empty message box, with no reply or edit in progress, edit your last text message. |
| `Page Up` | Move to the first message visible on screen. |
| `Page Down` | Move to the last message visible on screen. |
| `Shift+Tab` | Move to the **Emoji picker** button. |
| `Escape` | Cancel a reply or an edit. With nothing to cancel, close the conversation. |

### Suggestion list

Typing `/` at the start of the message or after a space, in a chat whose bots
offer commands, shows a list of those commands. Typing `@` shows a list of
people you can mention. Focus stays in the message box.

| Key | Action |
| --- | --- |
| `Up`, `Down` | Move through the suggestions. Each one is read out. |
| `Tab` | Insert the chosen suggestion. |
| `Escape` | Close the list. |
| `Enter` | Send the message as typed; the list does not use `Enter`. |

### Buttons beside the message box

This table lists the keys of the Attach and Emoji picker buttons and of the
regions that appear under a message.

| Key | Where | Action |
| --- | --- | --- |
| `Shift+Tab` | **Attach** button | Return to the last message visible on screen. |
| `Shift+Tab` | **Emoji picker** button | Move to **Attach**, or to the messages if there is no Attach button. |
| `Up`, `Down` | Reactions list under a message | Read the reactions and their counts. |
| `Shift+Tab` | Reactions list | Return to the message. |
| `Up`, `Down`, `Enter` | Bot buttons list under a message | Move between the buttons and links, and press one. |

### Emoji picker

This table lists the keys of the emoji picker.

| Key | Action |
| --- | --- |
| `Up`, `Down` | Move between emoji in the current category. |
| `Enter` | Insert the emoji into the message box. The picker stays open. |
| `Ctrl+Left`, `Ctrl+Right` | Switch to the previous or next category. The category name and its number of emoji are read. |
| `Tab` | Move between the emoji list and the **Emoji category** drop-down. |
| `Escape` | Close the picker and return to the message box. |

### Voice messages

This table lists the keys for voice messages in the message history. The
recording key is the changeable **Record a voice message** shortcut.

| Key | Action |
| --- | --- |
| `Space` | Play or pause the focused voice message. |
| `Shift+Left`, `Shift+Right` | Slower or faster, in steps of 0.25, from 0.25 to 2 times. |
| `Ctrl+R` | Start recording; press again to stop and send. |
| `Escape` | Cancel the recording. Nothing is sent. |

### Menus

This table lists the keys of every menu, including context menus and the
Attach menu.

| Key | Action |
| --- | --- |
| `Up`, `Down` | Move between items. |
| `Enter` | Choose the item, or open a submenu. |
| `Right` | Open a submenu. |
| `Left`, `Escape` | In a submenu, go back to the menu it was opened from. |
| `Escape` | In the top level of a menu, close it. |

### Dialogs and windows

This table lists the keys of dialogs and of the smaller windows Lingram
opens.

| Key | Action |
| --- | --- |
| `Tab`, `Shift+Tab` | Move between controls. |
| `Enter` | Press the focused button, or the dialog's default button. |
| `Escape` | Close the dialog or window without doing anything. When a drop-down list or menu inside it is open, `Escape` closes only that. |

### Drop-downs, switches and text fields

This table lists the keys of the controls in Settings and in dialogs.

| Key | Control | Action |
| --- | --- | --- |
| `Enter`, `Space`, `Alt+Down` | Drop-down | Open the list. |
| `Up`, `Down` | Open drop-down | Move through the choices. |
| `Enter` | Open drop-down | Choose. |
| `Escape` | Open drop-down | Close the list without choosing. |
| `Space` | Switch | Turn on or off. |
| `Enter` | Field with an apply button (Settings > Account) | Save the field. |

### Media player windows

These keys work anywhere in the video player window and the audio player
window, except inside the open **Playback speed** list.

| Key | Action |
| --- | --- |
| `Space` | Play or pause. |
| `Left`, `Right` | Back or forward 5 seconds. |
| `Shift+Left`, `Shift+Right` | Back or forward 1 minute. |
| `Ctrl+Left`, `Ctrl+Right` | Back or forward 5 minutes. |
| `Up`, `Down` | Volume up or down by 5 percent. The new volume is read. |
| `Ctrl+Shift+Left`, `Ctrl+Shift+Right` | Slower or faster (audio player only). |
| `Escape` | Close the player. |

### Picture viewers

The photo viewer and the profile picture viewer close with `Escape`. In the
profile picture viewer, `Tab` reaches the button that cancels or restarts the
full-size download.

### Other windows

This table lists the keys of the other windows that open from a
conversation, a chat list or Settings.

| Key | Window | Action |
| --- | --- | --- |
| `Down` | Search in a conversation | Move from the search box to the results. |
| `Enter` | Search in a conversation | Jump to the message, or load more results on the last row. |
| `Down` | Forward picker | Move from the search box to the list of chats. |
| `Enter` | Forward picker | Forward to the chosen chat. |
| `Up`, `Down`, `Enter`, `Space` | Poll | Move between answers and choose one; `Tab` then reaches **Vote**. |
| `Up`, `Down`, `Enter` | React | Move between reactions and add or remove one. |
| Arrow keys, `Shift` with arrows, `Ctrl+A`, `Ctrl+C` | Message text | Read, select and copy. Protected text cannot be selected or copied. |
| `Escape` | Topic list | Close the topic list and return to the chat list. |
| `Menu`, `Shift+F10` | Topic list, members list, recent actions, join requests | Open the menu for the focused row. In recent actions it acts on the person who did it. |
| `Enter` | Join requests | Open the menu for the focused request: approve, decline, or decline and ban. |
| `Enter` | Chat information | Copy a row that says "press Enter to copy", or follow a link from the bio. |
| `Escape` | Group or channel editing | Go back one page; on the first page, close the window. |
| `Alt+Left` | Report | Go back to the previous question. |
| `Escape` | Sign-in screen of an account being added | Cancel adding the account. |

### Web page windows

These keys work in the windows that show payment forms, bank checks, mini
apps and articles; see [Web pages in Lingram](messages.md#web-pages-in-lingram).

| Key | Action |
| --- | --- |
| `Escape` | Go back in a mini app that has a back button; otherwise close the window. |
| `Ctrl+W` | Close the window. |
| `F5` | Reload the page. |
| `Alt+Left` | Go back. |

### Call window

This table lists the keys of a private call's window. The answer, decline
and mute keys are the changeable call shortcuts.

| Key | Action |
| --- | --- |
| `Tab`, `Shift+Tab` | Move between the call's buttons and device menus. |
| `Ctrl+Shift+A`, `Ctrl+Shift+D` | Answer or decline a ringing call. |
| `Ctrl+Shift+M` | Mute or unmute your microphone. |
| `Enter`, `Space` | On a device menu button, open the menu of devices. |
| `Escape` | Return to the main window. The call keeps running. |
| `Alt+Tab` | The desktop's window switcher; reaches the call window like any other. |

### Video chat window

This table lists the keys of a video chat's window.

| Key | Action |
| --- | --- |
| `Up`, `Down` | In the participant list, move between participants. |
| `Menu`, `Shift+F10` | Open the actions for the selected participant. |
| `Ctrl+M` | In the participant list, mute or allow to speak the participant under the cursor. |
| `Ctrl+Shift+M` | Mute or unmute your microphone, or raise or lower your hand when an administrator has muted you. |
| `Ctrl+Shift+S` | Start or stop sharing your screen, where screen sharing is available. |
| `Escape` | Return to the main window. You stay in the video chat. |

### Main window during a call

While a call rings or runs, these keys work in the main window as well:
`Ctrl+Shift+A` and `Ctrl+Shift+D` answer or decline a ringing private call,
`Ctrl+Shift+M` mutes or unmutes your microphone, and `Ctrl+Shift+C` brings
the call window back.

### Settings

This table lists the keys of the Settings tab.

| Key | Action |
| --- | --- |
| `Up`, `Down` | Move between categories. |
| `Enter` | Open the category as its own page. |
| `Escape`, `Alt+Left` | Go back to the list of categories, to the row you came from. |
| `Escape` on the list of categories | Return to the **Chats** tab. A conversation open there is left as it was. |
| `Tab` | From the category list, move to the tab switcher. In Keyboard shortcuts, move to **Reset all shortcuts**. |

### Shortcut capture window

While the window that captures a new shortcut is open, every key belongs to
it; `Tab` does not move focus and no button takes `Enter`. The `Enter` or
`Space` that opened it counts only once you have let go of it, so holding it
a moment too long does not restore the default.

| Key | Action |
| --- | --- |
| A key combination | Becomes the new shortcut, waiting for confirmation. It is said once. |
| `Enter` | Confirm the new shortcut. Pressed before any combination, it restores the default. |
| `Escape` | Close without changing anything. |
| A refused key | Nothing happens, and nothing is said. |

## Changing a shortcut

1. Press `Ctrl+Tab` until Lingram says "Settings".
2. Move to **Keyboard shortcuts** with `Down` and press `Enter`.
3. Choose a category, for example "Message history, 11 shortcuts", and press
   `Enter`.
4. Move to the command, for example "Reply: R", and press `Enter`. The
   window "New shortcut for Reply" opens and Lingram says what it is waiting
   for.
5. Press the new key combination. Lingram says it once, and says whether it
   takes the key from another command.
6. Press `Enter` to confirm. The window closes and focus returns to the row,
   which now reads the new key.

To put one command back on its default key, open it as above and press
`Enter` before pressing anything else. `Escape` closes the window without a
change.

A row you have changed reads its default too, for example "Reply: P. Default
R"; a command left without a key reads "no shortcut".

To put every command back on its default, press `Tab` from the list of
categories to reach **Reset all shortcuts**, press `Enter`, and confirm with
**Reset**. The question's default button is **Cancel**.

Your changes are kept in Lingram's settings file (see
[Settings](settings.md#where-preferences-are-kept)), and apply to every
account.

### Keys that can never be assigned

These keys are refused for every command, because they already mean
something everywhere:

- a modifier key on its own (Shift, Control, Alt and the lock keys);
- `Backspace`, `Escape` and the `Menu` key;
- `Space` and `Tab` on their own, with `Shift` or with `Alt`. With `Ctrl`
  held, `Tab` can be a shortcut for a command that works anywhere in the
  window, as `Ctrl+Tab` is, but not for a message history command, because
  in a list `Ctrl+Tab` moves to the next part of the window. `Space` with
  `Ctrl` can be a shortcut only for a message history command, as
  `Ctrl+Space` is: anywhere you type, `Ctrl+Space` often switches the
  keyboard's input method;
- `Insert`, which is the screen reader's own modifier key;
- `Shift+F10`, which opens context menus;
- `Enter` without a modifier, which activates rows and confirms the
  capture window;
- any combination with the Super (Windows), Hyper or Meta key, which belong
  to the window manager.

Commands outside the message history (the General, Conversation and Calls
categories) are heard while a text box may have focus, so a key typed into
the box must not reach them. For them:

- the key needs `Ctrl` or `Alt`, unless it is a function key from `F1` to
  `F24`;
- the arrow keys, `Home`, `End`, `Page Up`, `Page Down`, `Enter` and
  `Delete` are refused, with or without modifiers;
- the editing keys of text boxes are refused: `Ctrl+A`, `Ctrl+C`, `Ctrl+V`,
  `Ctrl+X`, `Ctrl+Z`, `Ctrl+Y`, `Ctrl+Shift+Z`, `Ctrl+Shift+U` (Unicode
  entry), `Ctrl+Period`, `Ctrl+Semicolon`, `Ctrl+Slash` and
  `Ctrl+Backslash`.

Message history commands are heard only on a message, where nothing is
typed, so plain letter keys such as `R` are allowed. Only the keys that move
through the list (the arrow keys, `Home`, `End`, `Page Up`, `Page Down`) need
`Ctrl` or `Alt`.

A refused key is ignored in the capture window without a word; press
another.

### When the key is already in use

Two commands that can be heard in the same window cannot share a key. If you
choose a key that another command has, Lingram says so before you confirm,
for example "It is the shortcut for Forward now, which will be left without
one." When you confirm, the other command has no shortcut, and Lingram says
"Forward has no shortcut now". You can then give that command a new key the
same way.

### Call keys and everyday keys

Call commands that work only during a call may share a key with an everyday
command; during a call the call command wins. This is how `Ctrl+Shift+A`
answers a ringing call and attaches otherwise. When you choose such a key,
Lingram says "During a call it is the shortcut for Answer a call instead" or
"Outside calls it stays the shortcut for Attach".
