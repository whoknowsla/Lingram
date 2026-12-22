# Keyboard shortcuts: the Settings page that changes them, the editor that
# captures a new one, the names of keys, and every description that says
# which key does what.
#
# $chord is always a key combination as it is said aloud, built from the
# key names below: "Control Shift A", "Alt V", "F5", "R".
# $command is the name of a shortcut's command (shortcuts-command-…).
# $commands is one or more of those names as a list (shortcuts-list).
#
# The keys written out in a sentence (Up and Down, Enter, Escape, Space,
# Shift with Left or Right, the Menu key, Shift F10, Alt Tab, the emoji
# picker's Control Left and Control Right) belong to the lists, the picker
# and the desktop, and cannot be changed in Settings, so they are wording.
# A key the user can change is never written out: it comes in as $chord.

## The groups on the Settings page.

shortcuts-category-general = General
shortcuts-category-conversation = Conversation
shortcuts-category-history = Message history
shortcuts-category-calls = Calls

## What each command is called in the list of shortcuts, and in sentences
## that name it.

shortcuts-command-next-tab = Next tab
shortcuts-command-previous-tab = Previous tab
shortcuts-command-search-chats = Search chats
shortcuts-command-search-conversation = Search this conversation
shortcuts-command-attach = Attach
shortcuts-command-emoji-picker = Emoji picker
shortcuts-command-record-voice = Record a voice message
shortcuts-command-pinned-messages = Pinned messages
shortcuts-command-recent-actions = Recent actions
shortcuts-command-reply = Reply
shortcuts-command-edit = Edit
shortcuts-command-forward = Forward
shortcuts-command-open-comments = Open comments
shortcuts-command-select-messages = Start or end selection mode
shortcuts-command-delete = Delete
shortcuts-command-copy-text = Copy text
shortcuts-command-save-file = Save file
shortcuts-command-retry-send = Try sending again
shortcuts-command-read-text = Open selectable text
shortcuts-command-jump-to-newest = Jump to the newest message
shortcuts-command-voice-call = Voice call, or a group's video chat
shortcuts-command-video-call = Video call
shortcuts-command-answer-call = Answer a call
shortcuts-command-decline-call = Decline a call
shortcuts-command-mute-microphone = Mute or unmute the microphone
shortcuts-command-return-to-call = Return to the call window
shortcuts-command-share-screen = Share screen in a video chat
shortcuts-command-mute-participant = Mute a video chat participant

## Modifier keys. A chord is said as its words joined by spaces ("Control
## Shift A") and shown joined by plus signs ("Ctrl+Shift+A").

# Control as it is said aloud, in a whole word: "Ctrl" is read letter by
# letter by more than one speech synthesizer.
shortcuts-modifier-control-spoken = Control
# Control as it is shown on screen.
shortcuts-modifier-control = Ctrl
shortcuts-modifier-alt = Alt
shortcuts-modifier-shift = Shift

## Key names. Letters, digits and F1–F24 are shown as they are printed on
## the key and need no message.

shortcuts-key-enter = Enter
shortcuts-key-page-up = Page Up
shortcuts-key-page-down = Page Down
shortcuts-key-home = Home
shortcuts-key-end = End
shortcuts-key-delete = Delete
shortcuts-key-left = Left
shortcuts-key-right = Right
shortcuts-key-up = Up
shortcuts-key-down = Down
shortcuts-key-print = Print Screen
shortcuts-key-space = Space
shortcuts-key-tab = Tab
shortcuts-key-insert = Insert
shortcuts-key-backspace = Backspace
shortcuts-key-escape = Escape
shortcuts-key-menu = Menu
shortcuts-key-pause = Pause
shortcuts-key-comma = Comma
shortcuts-key-period = Period
shortcuts-key-slash = Slash
shortcuts-key-backslash = Backslash
shortcuts-key-minus = Minus
shortcuts-key-equal = Equals
shortcuts-key-plus = Plus
shortcuts-key-semicolon = Semicolon
shortcuts-key-colon = Colon
shortcuts-key-apostrophe = Apostrophe
shortcuts-key-quote = Quote
shortcuts-key-grave = Grave accent
shortcuts-key-tilde = Tilde
shortcuts-key-left-bracket = Left bracket
shortcuts-key-right-bracket = Right bracket
shortcuts-key-left-brace = Left brace
shortcuts-key-right-brace = Right brace
shortcuts-key-left-parenthesis = Left parenthesis
shortcuts-key-right-parenthesis = Right parenthesis
shortcuts-key-less = Less than
shortcuts-key-greater = Greater than
shortcuts-key-question = Question mark
shortcuts-key-exclamation = Exclamation mark
shortcuts-key-at = At sign
shortcuts-key-number-sign = Number sign
shortcuts-key-dollar = Dollar
shortcuts-key-percent = Percent
shortcuts-key-caret = Caret
shortcuts-key-ampersand = Ampersand
shortcuts-key-asterisk = Asterisk
shortcuts-key-underscore = Underscore
shortcuts-key-bar = Vertical bar
# The letter I key (the one that types a dotted i), as a capital: in
# Turkish that is İ, never I, which names the dotless ı key.
shortcuts-key-i = I

## Settings > Keyboard shortcuts.

# One row of a category's list: the command and its key.
shortcuts-row = { $command }: { $chord }
# The same row when the user changed the key; $default is the original key.
shortcuts-row-changed = { $command }: { $chord }. Default { $default }
# The same row when the user left the command without a key.
shortcuts-row-none = { $command }: no shortcut. Default { $default }
# Shown where a command's key would be, when it has none.
shortcuts-no-shortcut = No shortcut
# One row of the list of categories. $category is a category's name
# (shortcuts-category-…), $count how many shortcuts it holds.
shortcuts-category-row = { $category }, { $count ->
        [one] { $count } shortcut
       *[other] { $count } shortcuts
    }
# The same row when the user changed $changed of them.
shortcuts-category-row-changed = { $category }, { $count ->
        [one] { $count } shortcut
       *[other] { $count } shortcuts
    }, { $changed } changed
# "Reply, Edit and Forward". $items is every name but the last, already
# joined with commas; $last is the last one.
shortcuts-list = { $items } and { $last }

## The editor that captures a new key. Everything here is spoken.

# Said when the editor opens, for a message-history command: any key is
# allowed. $default is the command's original key.
shortcuts-capture-prompt = Waiting for a new shortcut for { $command }. Enter now restores the default, { $default }; Escape cancels.
# The same, for a command heard where a text field may have focus.
shortcuts-capture-prompt-modified = Waiting for a new shortcut for { $command }. It needs Control or Alt, or a function key. Enter now restores the default, { $default }; Escape cancels.
# Said once when a key combination is pressed in the editor: the first
# sentence. The sentences below follow it when they apply, then
# shortcuts-held-confirm.
shortcuts-held = { $chord }.
# $commands hold this key now and will lose it; $count is how many.
shortcuts-held-takes = { $count ->
        [one] It is the shortcut for { $commands } now, which will be left without one.
       *[other] It is the shortcut for { $commands } now, which will all be left without one.
    }
# A call command is being given a key an everyday command keeps outside calls.
shortcuts-held-shared-outside-calls = Outside calls it stays the shortcut for { $commands }.
# An everyday command is being given a key a call command uses during calls.
shortcuts-held-shared-during-calls = During a call it is the shortcut for { $commands } instead.
shortcuts-held-confirm = Enter confirms, Escape cancels.
# Said after a change took the key from $commands; $count is how many.
shortcuts-taken-from = { $count ->
        [one] { $commands } has no shortcut now
       *[other] { $commands } have no shortcut now
    }
# Said after Enter restored a command's original key, $chord.
shortcuts-restored = { $command } is back to { $chord }
# The same, when that took the key from other commands; $taken is the
# shortcuts-taken-from sentence, which has no full stop of its own.
shortcuts-restored-taking = { $command } is back to { $chord }. { $taken }.
# A confirmed key the editor refused after all; nothing changed and the
# editor is still waiting.
shortcuts-refused = { $chord } cannot be the shortcut for { $command }. Nothing was changed; press another shortcut, or Escape to cancel.
shortcuts-reset-all-heading = Reset all shortcuts?
shortcuts-reset-all-body = Every keyboard shortcut goes back to its default.
shortcuts-reset-all-done = Every shortcut is back to its default
shortcuts-reset-all-nothing = Every shortcut is already at its default

## Descriptions that name keys.

# A button's description: the key that does what the button does.
shortcuts-hint = Shortcut: { $chord }
# Said when Space is pressed on a message with nothing to play while
# selection mode is off.
shortcuts-selection-hint-key = { $chord } starts selection mode, then Space selects messages
shortcuts-selection-hint = Choose Select in the message menu to start selection mode, then Space selects messages
# The chat list's description while the selection key is assigned.
shortcuts-chat-list-keys-select = Up and Down move between chats, Enter opens the focused chat, { $chord } starts or ends choosing several chats and Space then ticks them, the Menu key or Shift F10 opens chat actions, Tab leaves the list
# The message history's description is these clauses, joined by commas
# (shortcuts-history-description). Each $chord does what follows it.
shortcuts-history-move = Up and Down move between messages
shortcuts-history-reply = { $chord } replies
shortcuts-history-edit = { $chord } edits
shortcuts-history-forward = { $chord } forwards
shortcuts-history-open-comments = { $chord } opens a channel post's comments
shortcuts-history-space = Space plays and pauses a voice message, and selects a message in selection mode, Shift with Left or Right changes the playback speed
shortcuts-history-select-messages = { $chord } starts or ends selection mode
shortcuts-history-delete = { $chord } deletes
shortcuts-history-copy-text = { $chord } copies
shortcuts-history-save-file = { $chord } saves media
shortcuts-history-record-voice = { $chord } records a voice message
shortcuts-history-retry-send = { $chord } retries a failed send
shortcuts-history-read-text = { $chord } opens selectable message text
shortcuts-history-enter = Enter opens media, a poll, comments, a shared contact, or the quoted message
shortcuts-history-jump-to-newest = { $chord } jumps to the newest
# $keys is the clauses above, joined by commas.
shortcuts-history-description = { $keys }. The Menu key or Shift F10 opens all actions for the focused message.
shortcuts-attach-description = Opens the attach menu: photo, file, a new poll, or a contact.
shortcuts-attach-description-key = Opens the attach menu: photo, file, a new poll, or a contact. { $chord } opens it from anywhere in this conversation
shortcuts-record-description = Starts recording; pressing it again sends the recording. Escape cancels it
shortcuts-record-description-key = { $chord } starts recording, { $chord } again sends it, Escape cancels it
# The status line while a voice message is being recorded.
shortcuts-recording-status = Recording. The record button sends it, Escape cancels it
shortcuts-recording-status-key = Recording. { $chord } sends it, Escape cancels it
shortcuts-emoji-description = Opens categorized emoji. In the picker, Control Left and Control Right switch categories
shortcuts-emoji-description-key = Opens categorized emoji. { $chord } opens it from the conversation. In the picker, Control Left and Control Right switch categories
# Under a channel post. "Open comments" is the message menu's item.
shortcuts-comments-hint = Menu or Shift F10 lists Open comments.
shortcuts-comments-hint-key = Press { $chord } to open this post's comments. Menu or Shift F10 also lists Open comments.
# The end of a message's description when it failed to send; it follows
# the time, so it starts in lower case.
shortcuts-failed-send = not sent, retry it from the message menu
shortcuts-failed-send-key = not sent, press { $chord } to retry
# For a message Telegram will not take again as it is, which has no retry.
shortcuts-failed-send-no-retry = not sent
# Said when Escape leaves a call's window for the main window.
shortcuts-call-still-running = Lingram. The call is still running in its own window; Alt Tab returns to it
shortcuts-call-still-running-key = Lingram. The call is still running in its own window; Alt Tab or { $chord } returns to it
shortcuts-voice-call-description = Calls this person without video
shortcuts-voice-call-description-key = Calls this person without video. Shortcut: { $chord }
shortcuts-video-call-description = Calls this person with the camera enabled
shortcuts-video-call-description-key = Calls this person with the camera enabled. Shortcut: { $chord }
# The video chat's participant list.
shortcuts-participants-description = Up and Down read participants. Menu key opens actions.
shortcuts-participants-description-key = Up and Down read participants. { $chord } mutes the one you are on. Menu key opens actions.

## A start-call key that cannot start a call.

shortcuts-call-already-running = A call is already in progress
shortcuts-call-refusal-no-chat = No chat to call. Focus a chat in the list or open a conversation first
shortcuts-call-refusal-saved-messages = Saved Messages cannot be called
shortcuts-call-refusal-bot = Bots cannot be called
shortcuts-call-refusal-deleted-account = A deleted account cannot be called
shortcuts-call-refusal-person-not-loaded = This person's details have not loaded yet. Try again in a moment
shortcuts-call-refusal-secret-chat = Calls go through the ordinary chat with this person, not the secret chat
shortcuts-call-refusal-no-video-chat = No video chat is running here, and starting one needs the right to manage video chats
# The video call key, pressed in a group: video chats have no camera here.
# "Call menu" is the chat's menu of calls.
shortcuts-call-refusal-no-camera = Video chats have no camera in Lingram. The chat's Call menu goes to its video chat
shortcuts-call-refusal-no-camera-key = Video chats have no camera in Lingram. { $chord } goes to this chat's video chat
