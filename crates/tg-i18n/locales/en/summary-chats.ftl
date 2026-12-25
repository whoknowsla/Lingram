# Chat list rows, message rows, dates and times, bot menus, accounts,
# opening files and links, calls and video chats, and creating and editing
# groups and channels.
#
# Rows are read aloud as one sentence: the code joins these phrases with
# ", " in a fixed order (who, reply, forward, content, pinned, edited, time,
# delivery), so each one must make sense on its own between commas.
#
# Capitals follow one rule: a phrase starts with a capital, as an item of a
# list does ("Pinned", "Seen", "Online"), except a time phrase ("sent at
# 14:05", "at 14:05"), which starts lowercase because it says when the
# phrase before it happened: "Photo, Edited, sent at 14:05, Seen".
#
# Some sentences below take a reason that is not Lingram's own wording:
# Telegram's, TDLib's or the system's text, which is in English whatever the
# language, normally has no full stop of its own, and is put in exactly as
# given. Each such message says where its reason comes from; keep the
# reason where a quoted reason reads well, after a colon.

## Chat list rows

chats-row-secret = Secret chat
# $title is the chat's name.
chats-row-bot = Bot, { $title }
chats-row-group = Group, { $title }
chats-row-channel = Channel, { $title }
chats-row-online = Online
# Never 0: a chat with nothing unread leaves this phrase out.
chats-row-unread = { $count ->
    [one] { $count } new message
   *[other] { $count } new messages
}
chats-row-marked-unread = Marked unread
# Unread messages that mention the user; never 0, like chats-row-unread.
chats-row-mentions = { $count ->
    [one] { $count } mention
   *[other] { $count } mentions
}
chats-row-new-reactions = New reactions
chats-row-muted = Notifications muted
# An unsent draft; $text is its beginning. Also spoken when a draft is put
# back into the message box.
chats-row-draft = Draft: { $text }
# The last message, sent by the user; $text describes it.
chats-row-from-you = From you: { $text }
# The last message in a group; $name is who sent it, $text describes it.
chats-row-from = From { $name }: { $text }

# Painted before a chat row's preview text.
chats-preview-prefix-draft = Draft:
chats-preview-prefix-you = You:
# $name is the sender of the last message.
chats-preview-prefix-sender = { $name }:

## Message rows

chats-message-reply = Replying to message
# $preview is the beginning of the message replied to.
chats-message-reply-preview = Replying to message: { $preview }
# $name is the author of the message replied to.
chats-message-reply-to = Replying to { $name }
chats-message-reply-to-preview = Replying to { $name }: { $preview }
chats-message-forwarded = Forwarded
# $name is the original sender or channel.
chats-message-forwarded-from = Forwarded from { $name }
# $name is the channel or group the post came from; $author is the person
# who signed it there.
chats-message-forwarded-from-by = Forwarded from { $name }, by { $author }
chats-message-pinned = Pinned
chats-message-edited = Edited
chats-message-sending = Sending…
chats-message-failed = Not sent, retry available
# $error is the reason, as Telegram gave it ("Message is too long"): see the
# note at the top about such reasons.
chats-message-failed-error = Not sent: { $error }, retry available
# The same, for a message Telegram will not take again as it is: the message
# menu offers no retry, so neither does this.
chats-message-failed-no-retry = Not sent
chats-message-failed-error-no-retry = Not sent: { $error }
# When the user's own message was sent. $when chooses the case: today and
# yesterday give the clock in $time ("14:05" or "2:05 PM"), anything older gives the full
# date in $date ("12 March 2026"). A message whose time is not known has no
# time phrase at all.
chats-message-sent = { $when ->
    [today] sent at { $time }
    [yesterday] sent yesterday at { $time }
   *[date] sent { $date }
}
# The same for a message someone else sent.
chats-message-received = { $when ->
    [today] received at { $time }
    [yesterday] received yesterday at { $time }
   *[date] received { $date }
}
# Delivery of the user's own message.
chats-message-seen = Seen
chats-message-not-seen = Not seen

## Dates and times

# A date separator in a chat's history, and the chat list's time column.
chats-day-today = Today
chats-day-yesterday = Yesterday
# A time of day on the 12-hour clock, without and with seconds. $hour is 1 to
# 12, $minute and $second always have two digits, and $period is "am" or "pm".
# The 24-hour clock ("14:05") is the same in every language and has no message.
chats-clock-twelve-hour = { $period ->
    [am] { $hour }:{ $minute } AM
   *[pm] { $hour }:{ $minute } PM
}
chats-clock-twelve-hour-seconds = { $period ->
    [am] { $hour }:{ $minute }:{ $second } AM
   *[pm] { $hour }:{ $minute }:{ $second } PM
}
# When something happened today or yesterday; $time is the clock, "14:05" or
# "2:05 PM" as the user prefers. Older moments are said as a full date (chats-date).
chats-time-today = at { $time }
chats-time-yesterday = yesterday at { $time }
# A full date: $day and $year are numbers, $month a name from chats-month-*.
chats-date = { $day } { $month } { $year }
# The chat list's time column for a date this year and in an earlier year;
# $month is a short name from chats-month-short-*.
chats-row-time-day-month = { $day } { $month }
chats-row-time-full-date = { $day } { $month } { $year }
# The clock inside a message bubble of an edited message.
chats-bubble-time-edited = edited { $time }

chats-month-january = January
chats-month-february = February
chats-month-march = March
chats-month-april = April
chats-month-may = May
chats-month-june = June
chats-month-july = July
chats-month-august = August
chats-month-september = September
chats-month-october = October
chats-month-november = November
chats-month-december = December

# Short month names for the chat list's narrow time column.
chats-month-short-january = Jan
chats-month-short-february = Feb
chats-month-short-march = Mar
chats-month-short-april = Apr
chats-month-short-may = May
chats-month-short-june = Jun
chats-month-short-july = Jul
chats-month-short-august = Aug
chats-month-short-september = Sep
chats-month-short-october = Oct
chats-month-short-november = Nov
chats-month-short-december = Dec

# Short weekday names for the chat list's time column, within the last week.
chats-weekday-short-monday = Mon
chats-weekday-short-tuesday = Tue
chats-weekday-short-wednesday = Wed
chats-weekday-short-thursday = Thu
chats-weekday-short-friday = Fri
chats-weekday-short-saturday = Sat
chats-weekday-short-sunday = Sun

## Links and bot buttons in a message
# A list row's role is said by the screen reader; these never say "link" or
# "button".

# $name is a username or the linked person's name.
chats-link-open-chat = { $name }, open chat
chats-link-email = { $address }, write mail
chats-link-phone = { $number }, call
# $command is a bot command such as /start.
chats-link-command = { $command }, send command
# $text is the button's own text; $host is a web site such as example.com.
chats-button-opens-host = { $text }, opens { $host }
chats-button-copies = { $text }, copies text
chats-button-opens-chat = { $text }, opens a chat
chats-button-checkout = { $text }, opens secure checkout
chats-button-mini-app = { $text }, opens a mini app
chats-button-unsupported = { $text }, not supported yet
chats-bot-items-region = Buttons and links in focused message
chats-bot-items-region-description = Up and Down move between them, Enter activates. Shift Tab returns to the message.
# The popup listing people to mention, spoken as it opens or narrows.
chats-mention-popup = { $count ->
    [0] No matching people
    [one] { $count } person, Tab completes the mention
   *[other] { $count } people, Up and Down to choose, Tab completes the mention
}
# The popup listing bot commands, spoken as it opens or narrows.
chats-command-popup = { $count ->
    [0] No matching commands
    [one] { $count } command, Tab completes it
   *[other] { $count } commands, Up and Down to choose, Tab completes
}
# A bot replaced its button menu; $count is how many buttons the menu now
# has, and $focused is the button now under the cursor.
chats-menu-updated = Menu updated, { $count ->
    [one] { $count } button
   *[other] { $count } buttons
}. { $focused }
# A bot button was pressed and the bot answered without text.
chats-callback-sent = Sent to the bot

## Attaching

chats-poll-no-question = Enter a question before creating the poll
chats-poll-question-too-long = The question is too long
chats-poll-too-few-options = Enter at least two answers
chats-poll-too-many-options = That is more answers than Telegram allows
chats-poll-option-too-long = One of the answers is too long
chats-poll-duplicate-option = Two answers are the same; make them different
# Spoken once an attachment starts uploading; $name is the file's name.
chats-sending-photo = Sending photo
chats-sending-photo-named = Sending photo, { $name }
chats-sending-file = Sending file
chats-sending-file-named = Sending file, { $name }

## Accounts

# An account in the account menu with no name to show; $number is its place
# in the menu (1, 2, …), $phone its phone number.
chats-account-not-signed-in = Account { $number }, not signed in
chats-account-numbered = Account { $number }
chats-account-numbered-phone = Account { $number }, { $phone }
# Spoken after switching accounts; $account names the account.
chats-account-switched = { $account }, chat list
# $account is the account's name or phone number.
chats-account-signed-out = { $account } was signed out. Its messages on this device have been deleted.
chats-account-signed-out-unnamed = This account was signed out. Its messages on this device have been deleted.
chats-account-files-kept = The messages and files of { $account } could not be removed from this device, and are still there.
chats-account-files-kept-unnamed = The messages and files of this account could not be removed from this device, and are still there.
# Whether the account's message database is encrypted on disk.
chats-storage-checking = Checking…
chats-storage-encrypted = Encrypted with a key kept in your password store
# $reason says why it could not be encrypted: one of Lingram's own
# core-keystore-* clauses, which start lowercase and end without a full stop
# so that they fit after "because" as well as after a colon.
chats-storage-unencrypted = Not encrypted: { $reason }
chats-storage-unprotected = Your messages are stored on this device without encryption, because { $reason }. Anyone who can read the files can use this account. Settings, Privacy and security says the same.
# The description of the sign-in screens' Change phone number button.
chats-change-phone-description = Goes back to the phone number, to sign in with a different one
chats-change-phone-description-number = Signing in with { $number }. Goes back to the phone number to change it
# Why the account's message database cannot be opened.
chats-database-key-missing = This account's message database cannot be opened: it is encrypted, and its key is no longer in your password store
chats-database-key-wrong = This account's message database cannot be opened: the key in your password store does not unlock it
chats-database-no-store = This account's message database cannot be opened: its key is kept in a password store, and none is running on this system. Start one, such as GNOME Keyring or KWallet, then try again
chats-database-store-locked = This account's message database cannot be opened: its key is in your password store, which is locked. Unlock it, then try again
chats-database-key-unreadable = This account's message database cannot be opened: its key could not be read from your password store. Try again
# $error is TDLib's own error text.
chats-database-failed = This account's message database cannot be opened: { $error }
chats-database-set-aside-description = Keeps the old database folder under a new name and starts this account over. After you sign in, your chats come back from Telegram; secret chats and downloaded files stay in the old folder
# $path is the folder the old database was moved to.
chats-database-set-aside-done = The old database is kept in { $path }. Sign in to start this account again
# $reason is one of Lingram's accounts-* clauses (lowercase, no full stop)
# or the system's own text for why the folder could not be renamed.
chats-database-set-aside-failed = The database could not be set aside: { $reason }. Nothing was changed
# The account limit was reached; $count is the limit.
chats-accounts-full = This is the limit of { $count } accounts. Log out of one from its Settings tab before adding another.
# The Cancel button while adding an account; $account names where it returns.
chats-cancel-new-account = Cancel and return to { $account }

## Opening files and links

# $name is a file's name.
chats-risky-file-question = Open { $name }?
chats-risky-page-question = Open { $name } in your browser?
chats-risky-file-detail = This kind of file is run by the system rather than read. Only open it if you know who sent it and what it does.
chats-risky-page-detail = A web page opened from this device can read files on it and can tell the sender that you opened it.
chats-risky-file-refusal = { $name } was not opened: this kind of file is run by the system. Use Save to put it somewhere you choose first.
# $uri is the whole address that would be opened.
chats-uri-question = Open { $uri }?
# $scheme is the part of the address before the colon, such as "magnet".
chats-uri-detail = This is not a web address. It opens with whatever application handles { $scheme } links on this system.

## Video chats and calls

chats-video-chat-start-stream = Start live stream
chats-video-chat-start = Start video chat
chats-video-chat-join = Join video chat
# Never 0: a call whose count is not known yet says chats-video-chat-join.
chats-video-chat-join-count = Join video chat, { $count ->
    [one] { $count } participant
   *[other] { $count } participants
}
# A scheduled video chat. $when chooses the case: $time is always the clock
# ("18:00"), and any day but today and yesterday also gives the full date in
# $date. Yesterday is a chat whose start time has passed but that nobody has
# started yet. "unknown" is a chat whose start time Telegram did not give.
chats-video-chat-scheduled-start = { $when ->
    [today] Video chat scheduled for today at { $time }, start it now
    [yesterday] Video chat scheduled for yesterday at { $time }, start it now
    [unknown] Video chat scheduled, start it now
   *[date] Video chat scheduled for { $date } at { $time }, start it now
}
chats-video-chat-scheduled-notified = { $when ->
    [today] Video chat scheduled for today at { $time }, you will be notified
    [yesterday] Video chat scheduled for yesterday at { $time }, you will be notified
    [unknown] Video chat scheduled, you will be notified
   *[date] Video chat scheduled for { $date } at { $time }, you will be notified
}
# The control turns on a reminder for the scheduled video chat.
chats-video-chat-scheduled-notify = { $when ->
    [today] Video chat scheduled for today at { $time }, get notified
    [yesterday] Video chat scheduled for yesterday at { $time }, get notified
    [unknown] Video chat scheduled, get notified
   *[date] Video chat scheduled for { $date } at { $time }, get notified
}
chats-video-chat-return = Return to video chat
# Can be 0 while a call is still connecting: "0 participants".
chats-participants = { $count ->
    [one] { $count } participant
   *[other] { $count } participants
}
chats-call-connecting = Connecting
# $name is one participant; $names is a list of several.
chats-call-speaking-one = { $name } is speaking
chats-call-speaking-many = { $names } are speaking
# A participant row for the user themself; $name is their name.
chats-participant-you = { $name }, you
chats-participant-speaking = speaking
chats-participant-muted-by-admin = muted by admin
chats-participant-muted = muted
chats-participant-listening = listening
chats-participant-hand-raised = hand raised
# The button for the user's own microphone, named for what pressing it does.
chats-self-mute = Mute
chats-self-unmute = Unmute
chats-self-muted-ask = Muted by admin, ask to speak
chats-self-muted-hand-raised = Muted by admin, hand raised
# Spoken when the user's own microphone changes.
chats-microphone-on = Microphone on
chats-microphone-off = Microphone off
chats-muted-by-administrator = Muted by an administrator
chats-hand-raised = Hand raised
chats-call-control-mute-failed = The microphone could not be changed. The call is still connected
chats-call-control-devices-failed = The call could not switch audio device. The call is still connected
chats-call-control-signaling-failed = A call connection message was not delivered
chats-call-control-share-failed = The screen could not be shared. The call is still connected
chats-call-control-stop-share-failed = Screen sharing may not have stopped. Your screen could still be shared; leave the call to be certain
chats-screen-share-stop = Stop sharing screen
chats-screen-share-start = Share screen
chats-screen-share-started = Sharing your screen with the call
chats-screen-share-stopped = Screen sharing stopped. Your screen is no longer shared
# Spoken when a screen share stops without the user asking, because the
# program capturing the screen exited.
chats-screen-share-capture-ended = Screen sharing stopped because the screen capture ended. Your screen is no longer shared
# Spoken when a screen share stops without the user asking, because its own
# connection to the video chat failed.
chats-screen-share-connection-lost = Screen sharing stopped because its connection was lost. Your screen is no longer shared
# Menu entries for a participant; $name is the participant's name.
chats-participant-action-mute = Mute { $name } for everyone
chats-participant-action-allow = Allow { $name } to speak
chats-participant-action-lower-hand = Lower { $name }'s hand
chats-participant-action-raise-hand = Raise hand to speak
chats-participant-mute-refused = You cannot change { $name }'s microphone
chats-participant-mute-refused-unnamed = You cannot change this participant's microphone
chats-participant-muted-for-all = Muted { $name } for everyone
chats-participant-muted-for-all-unnamed = Muted for everyone
chats-participant-allowed = Allowed { $name } to speak
chats-participant-allowed-unnamed = Allowed to speak
# Another participant's microphone changed.
chats-participant-now-muted = { $name } muted
chats-participant-now-muted-unnamed = A participant muted
chats-participant-now-unmuted = { $name } unmuted
chats-participant-now-unmuted-unnamed = A participant unmuted
chats-video-chat-left = You left the video chat
chats-video-chat-ended = The video chat ended
chats-video-chat-disconnected = Disconnected from the video chat
# The four emoji derived from a call's key; $name is the other person.
chats-call-encryption-description = This call is end-to-end encrypted. If these emoji are the same on { $name }'s screen, the call is secure.
chats-call-encryption-description-unnamed = This call is end-to-end encrypted. If these emoji are the same on the other person's screen, the call is secure.
# $emoji is the four emoji, separated by spaces.
chats-call-encryption-key = Encryption key: { $emoji }
# What the other person in a call just did; $name is their name.
chats-remote-microphone-on = { $name } unmuted their microphone
chats-remote-microphone-on-unnamed = The other person unmuted their microphone
chats-remote-microphone-off = { $name } muted their microphone
chats-remote-microphone-off-unnamed = The other person muted their microphone
chats-remote-camera-on = { $name } turned their camera on
chats-remote-camera-on-unnamed = The other person turned their camera on
chats-remote-camera-paused = { $name } paused their camera
chats-remote-camera-paused-unnamed = The other person paused their camera
chats-remote-camera-off = { $name } turned their camera off
chats-remote-camera-off-unnamed = The other person turned their camera off
# The call window's line about what the other side sends; the camera part
# follows the microphone part after a comma.
chats-remote-status-microphone-off = Their microphone is off
chats-remote-status-microphone-on = Their microphone is on
chats-remote-status-camera-on = camera on
chats-remote-status-camera-off = camera off

## Creating and editing groups and channels

chats-new-group = New Group
chats-new-channel = New Channel
chats-group-name = Group name
chats-channel-name = Channel name
# $title is the new chat's name.
chats-group-created = Group { $title } created
chats-channel-created = Channel { $title } created
chats-forum-created = Group { $title } created, with topics
# How many people were added to a group or channel.
chats-members-added = { $count ->
    [0] Nobody was added
    [one] { $count } member added
   *[other] { $count } members added
}
chats-subscribers-added = { $count ->
    [0] Nobody was added
    [one] { $count } subscriber added
   *[other] { $count } subscribers added
}
# Why people could not be added; $names is a list of their names, joined
# with commas, and each sentence covers everyone it applies to.
chats-add-refused-privacy = { $names } could not be added because of their privacy settings
chats-add-refused-left-group = { $names } left this group, and only a mutual contact can add them back
chats-add-refused-left-channel = { $names } left this channel, and only a mutual contact can add them back
chats-add-refused-blocked = { $names } could not be added because you blocked them
chats-add-refused-removed-group = { $names } could not be added because they were removed from this group; take them off the removed list first
chats-add-refused-removed-channel = { $names } could not be added because they were removed from this channel; take them off the removed list first
chats-add-refused-full-group = { $names } could not be added because this group is full
chats-add-refused-full-channel = { $names } could not be added because this channel is full
chats-add-refused-limited = { $names } could not be added: Telegram is limiting invitations from this account for now
chats-add-refused-not-allowed-group = { $names } cannot be added to this group
chats-add-refused-not-allowed-channel = { $names } cannot be added to this channel
# $detail is Telegram's own reason, often an error code such as
# USER_CHANNELS_TOO_MUCH.
chats-add-refused-other = { $names } could not be added: { $detail }
chats-edit-channel = Edit channel
chats-edit-group = Edit group
chats-type-row-channel-public = Channel type: Public
chats-type-row-channel-private = Channel type: Private
chats-type-row-group-public = Group type: Public
chats-type-row-group-private = Group type: Private
chats-type-channel-public-description = Public channels can be found in search, and anyone can join them.
chats-type-channel-private-description = Private channels can only be joined through an invite link.
chats-type-group-public-description = Public groups can be found in search, their history is available to everyone, and anyone can join.
chats-type-group-private-description = Private groups can only be joined by invitation or through an invite link.
# Whether new members see the messages sent before they joined.
chats-history-visible = Visible
chats-history-hidden = Hidden
chats-history-visible-description = New members will see messages that were sent before they joined.
chats-history-hidden-description = New members will not see earlier messages.
# $granted is how many of the permissions below members have now, $total
# how many there are in the list.
chats-permissions-row = Permissions: { $granted } of { $total } allowed
# What members of a group may do; Telegram's own names for them.
chats-permission-send-messages = Send Messages
chats-permission-send-photos = Send Photos
chats-permission-send-videos = Send Videos
chats-permission-send-stickers = Send Stickers and GIFs
chats-permission-send-music = Send Music
chats-permission-send-files = Send Files
chats-permission-send-voice = Send Voice Messages
chats-permission-send-video-messages = Send Video Messages
chats-permission-send-polls = Send Polls
chats-permission-embed-links = Embed Links
chats-permission-send-reactions = Send Reactions
# A member may change the tag shown beside their own messages.
chats-permission-edit-tag = Change Their Own Tag
chats-permission-add-users = Add Users
chats-permission-pin-messages = Pin Messages
chats-permission-change-info = Change Chat Info
chats-permission-create-topics = Create Topics
# A public link's name (t.me/name), checked before Telegram is asked.
chats-username-empty = Enter a link.
chats-username-too-short = Links must have at least 5 characters.
chats-username-too-long = A link cannot be longer than 32 characters.
chats-username-invalid-character = A link may only contain letters, numbers and underscores.
chats-username-starts-with-letter = A link must start with a letter.
chats-username-ends-with-underscore = A link cannot end with an underscore.
chats-username-double-underscore = A link cannot have two underscores in a row.
# $username is the link the user typed.
chats-username-available = { $username } is available.
chats-username-occupied = This link is already taken.
chats-username-invalid = This link is invalid.
chats-username-too-many-public = You already have as many public groups and channels as this account allows.
chats-username-purchasable = This link is not free; it can only be bought, which Lingram does not do.
chats-username-public-groups-unavailable = This account cannot be a member of public groups, so it cannot give this chat a public link. The link itself is fine.
chats-username-unrecognised = Telegram gave an answer Lingram does not understand, so it cannot say whether this link can be used.
# $names is a list of the chat's other public links.
chats-other-usernames-warning = This chat also stays reachable at { $names }, which Lingram cannot remove, so it will not become private.
chats-delete-channel = Delete Channel
chats-delete-group = Delete Group
# $title is the chat's name.
chats-delete-channel-confirmation = Delete the channel { $title }? Every subscriber is removed and all messages are deleted. This cannot be undone.
chats-delete-group-confirmation = Delete the group { $title }? Every member is removed and all messages are deleted. This cannot be undone.
# Spoken after editing a group or channel: how many of the changes were saved.
chats-edit-saved = { $count ->
    [0] Nothing was changed
    [one] { $count } change saved
   *[other] { $count } changes saved
}

## A message's details window: one label per row, followed by its value.

details-message-id = Message ID
details-chat-id = Chat ID
details-sent = Sent
details-edited = Edited
details-sender = From
details-sender-id = Sender ID
details-forwarded-from = Forwarded from
details-forward-author = Signed by
details-replies = Replies
