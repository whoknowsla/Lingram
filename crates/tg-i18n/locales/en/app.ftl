# The main window: its navigation menu, tabs and connection status, the chat
# list and its actions, forwarding, the Attach menu, and desktop
# notifications.

## The navigation menu

# The menu item that shows the main list of chats.
app-menu-chats = Chats
app-menu-archived-chats = Archived Chats
app-menu-saved-messages = Saved Messages
app-menu-new-group = New Group
app-menu-new-channel = New Channel
app-menu-read-all = Mark All as Read
app-read-all-heading = Mark every chat as read?
app-read-all-archive-heading = Mark every archived chat as read?
app-read-all-body = Every unread message in the chats of the list on screen is marked as read, and so is every chat marked as unread. This cannot be undone.
app-read-all-confirm = Mark as read
app-read-all-done = All chats marked as read
app-read-all-failed = Could not mark the chats as read: { $error }
app-menu-premium = Telegram Premium
# The heading over the list of signed-in accounts.
app-menu-accounts = Accounts
app-menu-add-account = Add Account
app-navigation-menu = Navigation menu
# The short tooltip on the menu's button.
app-navigation-menu-tooltip = Menu
app-navigation-menu-description = Opens navigation options such as Saved Messages, creating a group or channel, switching account, and adding an account

## Tabs, pages and windows

# The tab that holds the chat list and the open chat. It, app-menu-chats and
# app-sidebar all read "Chats" in English but name three different things,
# so each is its own message and may be worded differently.
app-tab-chats = Chats
app-tab-contacts = Contacts
app-tab-settings = Settings
# The title of the side panel that holds the chat list.
app-sidebar = Chats
# The title of an open chat's page, and of its window in split view while the
# chat has no title of its own.
app-conversation = Conversation
# A forum's list of topics.
app-topics = Topics
# The button that leaves the sign-in screen of an account being added, when
# the account to return to has no name yet.
app-cancel-new-account = Cancel adding this account

## Announcements

app-opening-saved-messages = Opening Saved Messages
app-saved-messages-failed = Saved Messages could not be opened: { $error }
# Said when the window moves focus to the chat list by itself, as at
# start-up; the list's own name is chat-list-label.
app-chat-list = Chat list
app-search-cleared = Search cleared
app-split-view-on = Split view on: conversations open in their own window
app-split-view-off = Split view off: conversations open beside the chat list
app-signed-in = Signed in, chat list

## The connection status line

app-connection-waiting = Waiting for network…
app-connection-connecting = Connecting…
app-connection-updating = Updating…
app-connection-ready = Connected

## Accounts

# This and accounts-not-closed complete "The database could not be set
# aside: …" (chats-database-set-aside-failed).
accounts-gone = the account no longer exists
accounts-not-closed = TDLib did not confirm it closed
# This and accounts-gone also complete "Could not go back to the phone
# number: …" (auth-restart-failed), as the next two do.
accounts-busy = this account is already being closed
accounts-sign-in-moved-on = the sign-in has already moved past the QR code
# $error is the system's own reason, as it gave it.
accounts-list-not-saved = the list of accounts could not be saved ({ $error })
# Completes "The account could not be added: …" below.
accounts-numbers-used-up = every account number has been used
# Adding an account failed; $reason says why. Nothing was added.
accounts-not-added = The account could not be added: { $reason }. Nothing was changed

## The chat list

# The chat list's name, also said when the list has been switched to and
# filled; app-chat-list is said when the window focuses it by itself.
chat-list-label = Chat list
chat-list-archived-label = Archived chats
# The list's description: the keys that work in it.
chat-list-keys = Up and Down move between chats, Enter opens the focused chat, the Menu key or Shift F10 opens chat actions, Tab leaves the list
chat-list-empty = No chats
chat-list-archived-empty = No archived chats
# The name of a chat's context menu; $title is the chat's name.
chat-list-actions = Actions for { $title }
chat-list-archived = Chat archived
chat-list-unarchived = Chat unarchived
# $error is the reason Telegram gave.
chat-list-move-failed = Could not move the chat: { $error }
chat-list-pinned = Chat pinned
chat-list-unpinned = Chat unpinned
chat-list-pin-failed = Could not pin the chat: { $error }
chat-list-unpin-failed = Could not unpin the chat: { $error }
chat-list-muted = Chat muted
chat-list-unmuted = Chat unmuted
chat-list-mute-failed = Could not change notifications: { $error }
chat-list-marked-read = Chat marked as read
chat-list-marked-unread = Chat marked as unread
chat-list-read-failed = Could not change the read state: { $error }
chat-list-block-failed = Could not block: { $error }
chat-list-unblock-failed = Could not unblock: { $error }

## Starting a secret chat from the chat list

# $title is the other person's name.
chat-list-secret-heading = Start a secret chat with { $title }?
chat-list-secret-body = Secret chats are end-to-end encrypted and live only on the two devices that take part. This opens a new conversation, separate from the existing one, and it stays empty until the other person's device comes online.
chat-list-secret-start = Start
chat-list-secret-created = Secret chat with { $title } created, waiting for their device
# The chat exists on the server; only opening it here failed.
chat-list-secret-created-unopened = Secret chat with { $title } created, but it could not be opened: { $error }
chat-list-secret-failed = Could not start the secret chat: { $error }

## Deleting a chat

# $title is the chat's name.
chat-list-delete-heading = Delete { $title }?
chat-list-delete-leaves = This also leaves the group or channel. This cannot be undone.
chat-list-delete-history = The chat history will be removed from your chat list. This cannot be undone.
# A check box; $title is the other person's name.
chat-list-delete-revoke = Also delete for { $title }
chat-list-delete-revoke-description = Removes the conversation from their device too, not only from yours
chat-list-delete-confirm = Delete chat
chat-list-deleted-both = Chat deleted for both of you
chat-list-deleted = Chat deleted
chat-list-delete-failed = Could not delete the chat: { $error }

## Choosing several chats in the chat list

# A chat was ticked or unticked; $count is how many chats are selected now.
chat-list-selected = { $count ->
    [one] Selected, { $count } chat selected
   *[other] Selected, { $count } chats selected
}
chat-list-deselected = { $count ->
    [one] Deselected, { $count } chat selected
   *[other] Deselected, { $count } chats selected
}
chat-list-selection-cleared = Selection cleared
# A chosen chat vanished from this account before it could be changed.
chat-list-chat-gone = the chat is no longer in the list
# The name of the menu shown while chats are selected.
chat-list-selection-actions = { $count ->
    [one] Actions for { $count } selected chat
   *[other] Actions for { $count } selected chats
}
chat-list-selection-empty = No chats are selected. Space ticks the focused chat.
# The confirmation before several chats are deleted or cleared.
chat-list-delete-many-heading = { $count ->
    [one] Delete { $count } chat?
   *[other] Delete { $count } chats?
}
chat-list-delete-many-body = Chats with one person are deleted for you only, and secret chats on both devices. Groups and channels among them are left. This cannot be undone.
chat-list-clear-many-heading = { $count ->
    [one] Clear the history of { $count } chat?
   *[other] Clear the history of { $count } chats?
}
chat-list-clear-many-body = Their messages are removed for you only, and in secret chats on both devices; the chats stay in your list. This cannot be undone.
chat-list-clear-many-confirm = Clear history

## Forwarding messages

# The window's title.
forward-title = { $count ->
    [one] Forward { $count } message
   *[other] Forward { $count } messages
}
forward-search-placeholder = Search chats or @username
forward-search-label = Forward to
forward-search-description = Type a name, then press Down. Enter forwards to the focused chat, or, once chats are ticked with Space, to every ticked chat.
forward-search-description-single = Type a name, then press Down and Enter to choose a chat.
# The name of the list of chats to forward to.
forward-results = Chats
forward-without-author = Forward without quoting the author
forward-remove-captions = Remove captions
# The button that forwards to every ticked chat; $chats is how many.
forward-to-chosen = { $chats ->
    [one] Forward to { $chats } chat
   *[other] Forward to { $chats } chats
}
forward-chat-ticked = { $chats ->
    [one] Chosen, { $chats } chat chosen
   *[other] Chosen, { $chats } chats chosen
}
forward-chat-unticked = { $chats ->
    [one] Not chosen, { $chats } chat chosen
   *[other] Not chosen, { $chats } chats chosen
}
# $count is how many messages, $chats how many chats they went to.
forward-done-many = { $count ->
    [one] Forwarded { $count } message to { $chats } chats
   *[other] Forwarded { $count } messages to { $chats } chats
}
# Said before the first problem when only some chats received the messages.
forward-done-some = Forwarded to { $done } of { $chats } chats.
# The chats a forward to several did not fully reach; $names is a list.
forward-failed-chats = Not forwarded to { $names }.
forward-unnamed-chat = an unnamed chat
# $title is the chat the messages went to.
forward-done = { $count ->
    [one] Forwarded { $count } message to { $title }
   *[other] Forwarded { $count } messages to { $title }
}
# The same, for a chat with no title.
forward-done-unnamed = { $count ->
    [one] Forwarded { $count } message to the chat
   *[other] Forwarded { $count } messages to the chat
}
forward-failed = Could not forward: { $error }
# Some messages were refused one by one; $sent of $count went.
forward-partial = Forwarded only { $sent } of { $count } messages; the rest could not be forwarded
forward-none = { $count ->
    [one] The message could not be forwarded
   *[other] None of the { $count } messages could be forwarded
}

## Attaching a photo or a file

# The name of the Attach menu.
attach-menu = Attach
attach-choose-photo = Choose a photo to send
attach-choose-file = Choose a file to send
# The file chooser's confirm button.
attach-choose = Choose
# The name of the file chooser's filter that shows only pictures.
attach-images-filter = Images
# $error is the desktop's own reason.
attach-photo-not-chosen = The photo could not be chosen: { $error }
attach-file-not-chosen = The file could not be chosen: { $error }
attach-no-local-file = That location has no local file this app can upload
# Completes "The photo/file could not be chosen: …" above, for a path that
# is not valid UTF-8 and so cannot be handed to Telegram.
attach-path-not-unicode = its name or folder is not valid Unicode text, which Telegram requires
attach-send-photo = Send photo
attach-send-file = Send file
attach-send = Send
attach-caption = Caption (optional)
attach-as-file = Send as file
attach-as-file-subtitle = Keeps the original quality instead of compressing it
attach-caption-too-long = The caption is too long
# $error is the reason Telegram gave.
attach-photo-not-sent = The photo could not be sent: { $error }
attach-file-not-sent = The file could not be sent: { $error }

## Creating a poll

attach-poll-heading = Create a poll
attach-poll-question = Question
attach-poll-answers = Answers
# The field for one answer; $number counts from 1.
attach-poll-answer = Answer { $number }
attach-poll-anonymous = Anonymous
attach-poll-anonymous-subtitle = Nobody sees who voted for what
attach-poll-multiple = Multiple answers
attach-poll-multiple-subtitle = Each person may choose more than one
attach-poll-sending = Sending poll
attach-poll-not-sent = The poll could not be sent: { $error }

## Desktop notifications

notifications-call-title = Telegram call
notifications-call-body = Incoming call
notifications-secret-message = You have a new secret message
notifications-new-message = You have a new message
# A group message's notification: $name is who sent it, $text the message.
notifications-sender-body = { $name }: { $text }

## The command line

# The first line `lingram --help` prints. $program is the program's name as
# it is typed. "[option]" stands for one of the options listed below it.
cli-usage = Usage: { $program } [option]
cli-about = Lingram is a Telegram client built for the keyboard and the Orca screen reader. Start it without an option to open its window.
cli-option-version = Print the version and exit.
cli-option-help = Print this help and exit.
# $url is the address of the User Guide on the web.
cli-guide = User Guide: { $url }
