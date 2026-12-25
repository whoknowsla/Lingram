# What messages, chats and people are called when they are shown or
# spoken: chat names, message contents, profiles, presence, the
# conversation header, players, reports and sizes (tg-summary).

## Chat names

content-saved-messages = Saved Messages
content-deleted-account = Deleted account
content-unnamed-chat = Unnamed chat

## Message contents

# Said when editing starts; { $text } is the message being edited.
content-editing = Editing message: { $text }
content-not-savable = { $count ->
    [one] This message is protected and cannot be copied or saved
   *[other] These messages are protected and cannot be copied or saved
}
content-unsupported = Unsupported attachment, update the app
content-photo = Photo
content-video = Video
content-gif = GIF
content-music = Music
content-voice-message = Voice message
# A voice or round video message the user has not listened to yet.
content-not-played = Not played
# A round video message.
content-round-message = Round message
content-document = Document
content-sticker = Sticker
# { $emoji } is the emoji the sticker stands for.
content-sticker-emoji = { $emoji } Sticker
content-quiz = Quiz
content-anonymous-poll = Anonymous poll
# A download under way. $percent is a whole number, $done and $total are
# sizes ("3.0 MB").
content-downloading = Downloading, { $percent } percent, { $done } of { $total }
content-downloading-unsized = Downloading, { $done } so far
# The progress bar of a download, inside its message.
content-download-bar = Download progress
content-contact = Contact
content-location = Location
content-live-location = Live location
content-venue = Venue
# A place's coordinates, in degrees with a point: "latitude 41.00824,
# longitude 28.97836". Negative is south or west.
content-place-coordinates = latitude { $latitude }, longitude { $longitude }
# How exact the sender's device says the coordinates are.
content-place-accuracy = { $metres ->
    [one] accurate to { $metres } metre
   *[other] accurate to { $metres } metres
}
# A live location whose sender has stopped sharing it.
content-live-location-ended = no longer updating
content-poll = Poll
# A closed poll, whose results will not change any more.
content-poll-final = Final results
content-poll-votes = { $count ->
    [one] { $count } vote
   *[other] { $count } votes
}
# The sender of one's own message in a search result.
content-you = You

## Reactions and emoji

# { $emoji } is the reaction itself, { $count } how many people chose it.
content-reaction = { $emoji }: { $count ->
    [one] { $count } reaction
   *[other] { $count } reactions
}
# The same, for a reaction the user chose too; it repeats content-reaction
# itself, so the two cannot drift apart.
content-reaction-chosen = { content-reaction }, you reacted
content-emoji-people = Smileys and people
content-emoji-nature = Animals and nature
content-emoji-food = Food and drink
content-emoji-activity = Activity
content-emoji-travel = Travel and places
content-emoji-objects = Objects
content-emoji-symbols = Symbols
content-emoji-flags = Flags
# Said on switching category: its name and how many emoji it holds.
content-emoji-category = { $name }, { $count } emoji

## Comments

content-leave-comment = Leave a comment
content-comments = Comments
content-comment-count = { $count ->
    [one] { $count } comment
   *[other] { $count } comments
}

## Chat information

# A row of the information page: { $name } is the row's name ("Username"),
# { $value } what it holds.
content-profile-row-copyable = { $name }, { $value }, press Enter to copy
# { $name } is the name of the row whose value was copied ("Username").
content-profile-row-copied = { $name } copied
content-profile-type = Type
content-profile-username = Username
content-profile-phone = Phone
content-profile-status = Status
content-profile-members = Members
content-profile-subscribers = Subscribers
content-profile-account = Account
content-profile-about = About
# A row for something in the bio that can be followed; { $link } says what
# it is and where it goes ("example.com", "@news, open chat").
content-profile-bio-link = In the bio, { $link }
content-profile-invite-link = Invite link
content-profile-encryption = Encryption
content-profile-self-destruct = Self-destruct timer
content-profile-auto-delete = Auto-delete
# The chat's own number, as bots and other clients address it.
content-profile-id = ID
# Why Telegram restricts this person's or this channel's content.
content-profile-restriction = Restriction
content-profile-sensitive = Content marked as sensitive
# A bot's row: what it can read in the groups it is in.
content-profile-group-messages = Group messages
content-profile-bot-reads-all = Reads every message in its groups
content-profile-bot-reads-addressed = Reads only commands and messages addressed to it
content-type-bot = Bot
content-type-secret-chat = Secret chat
content-type-person = Person
content-type-group = Group
content-type-channel = Channel
content-tab-information = Information
content-tab-media = Media

## Shared media

content-media-photos-and-videos = Photos and videos
content-media-photos = Photos
content-media-videos = Videos
content-media-gifs = GIFs
content-media-music = Music
content-media-voice-and-video = Voice and video messages
content-media-files = Files
content-media-links = Links
# The same kinds as they stand inside the sentences below, after the number
# $count (0 when there are none).
content-media-kind-photos-and-videos = { $count ->
    [one] photo or video
   *[other] photos and videos
}
content-media-kind-photos = { $count ->
    [one] photo
   *[other] photos
}
content-media-kind-videos = { $count ->
    [one] video
   *[other] videos
}
content-media-kind-gifs = { $count ->
    [one] GIF
   *[other] GIFs
}
content-media-kind-music = { $count ->
    [one] music file
   *[other] music files
}
content-media-kind-voice-and-video = { $count ->
    [one] voice or video message
   *[other] voice and video messages
}
content-media-kind-files = { $count ->
    [one] file
   *[other] files
}
content-media-kind-links = { $count ->
    [one] link
   *[other] links
}
# { $kind } is one of the content-media-kind messages above, for no items.
content-media-none = No { $kind } in this chat
# Part of the list is loaded: { $shown } of { $total } items of { $kind },
# which agrees with { $total }.
content-media-partial = { $shown } of { $total } { $kind }
# The whole list is loaded; { $kind } agrees with { $shown }.
content-media-all = { $shown } { $kind }

## Members

content-member-bot = bot
# A bot that can read every message in the group, not only commands.
content-member-bot-reads-all = bot that reads every message
content-member-creator = creator
content-member-administrator = administrator
content-member-restricted = restricted
content-member-banned = banned
# A member who has left the chat.
content-member-left = left
content-member-count = { $count ->
    [one] { $count } member
   *[other] { $count } members
}
content-subscriber-count = { $count ->
    [one] { $count } subscriber
   *[other] { $count } subscribers
}
content-members-none = No members listed
content-subscribers-none = No subscribers listed
# Part of the list is loaded: { $shown } of { $total } members.
content-members-partial = { $shown } of { $total ->
    [one] { $total } member
   *[other] { $total } members
}
content-subscribers-partial = { $shown } of { $total ->
    [one] { $total } subscriber
   *[other] { $total } subscribers
}

## Invites

content-invite-paid = This invite requires a paid subscription
content-invite-approval = An administrator must approve your request

## Secret chats

content-secret-waiting = Waiting for the other person to come online
# { $name } is the other person's name.
content-secret-waiting-for = Waiting for { $name } to come online
content-secret-they-joined = They joined your secret chat
content-secret-joined-yours = { $name } joined your secret chat
content-secret-you-joined = You joined the secret chat
content-secret-cancelled = Secret chat cancelled
content-encryption-key-description = This key was derived from the encryption key for this secret chat. If it reads the same on the other person's device, end-to-end encryption is guaranteed.
# { $name } is the other person's name, used twice.
content-encryption-key-description-with = This key was derived from the encryption key for this secret chat with { $name }. If it reads the same on { $name }'s device, end-to-end encryption is guaranteed.

## Timers

# How long a self-destruct or auto-delete timer is, read aloud.
content-seconds = { $count ->
    [one] { $count } second
   *[other] { $count } seconds
}
content-minutes = { $count ->
    [one] { $count } minute
   *[other] { $count } minutes
}
content-hours = { $count ->
    [one] { $count } hour
   *[other] { $count } hours
}
content-days = { $count ->
    [one] { $count } day
   *[other] { $count } days
}
content-weeks = { $count ->
    [one] { $count } week
   *[other] { $count } weeks
}
# How often a paid subscription renews, in the checkout review.
content-renews-months = { $count ->
    [one] Subscription renews every month.
   *[other] Subscription renews every { $count } months.
}
content-renews-weeks = { $count ->
    [one] Subscription renews every week.
   *[other] Subscription renews every { $count } weeks.
}
content-renews-days = { $count ->
    [one] Subscription renews every day.
   *[other] Subscription renews every { $count } days.
}
content-renews-hours = { $count ->
    [one] Subscription renews every hour.
   *[other] Subscription renews every { $count } hours.
}
content-renews-minutes = { $count ->
    [one] Subscription renews every minute.
   *[other] Subscription renews every { $count } minutes.
}
content-renews-seconds = { $count ->
    [one] Subscription renews every second.
   *[other] Subscription renews every { $count } seconds.
}

## Presence and the conversation header

content-online = Online
content-offline = Offline
content-last-seen-just-now = Last seen just now
content-last-seen-minutes = { $count ->
    [one] Last seen { $count } minute ago
   *[other] Last seen { $count } minutes ago
}
# { $time } is "at 14:05", "yesterday at 14:05" (or "2:05 PM") or a date.
content-last-seen-at = Last seen { $time }
content-last-seen-recently = Last seen recently
content-last-seen-week = Last seen within a week
content-last-seen-month = Last seen within a month
content-last-seen-long-ago = Last seen a long time ago
# How many members of a group are online now; always more than one.
content-online-count = { $count } online

# What someone in a one-to-one chat is doing right now.
content-action-typing = typing
content-action-recording-video = recording a video
content-action-sending-video = sending a video
content-action-recording-voice = recording a voice message
content-action-sending-voice = sending a voice message
content-action-sending-photo = sending a photo
content-action-sending-file = sending a file
content-action-choosing-sticker = choosing a sticker
content-action-choosing-location = choosing a location
content-action-choosing-contact = choosing a contact
content-action-playing-game = playing a game
content-action-recording-video-message = recording a video message
content-action-sending-video-message = sending a video message
# { $emoji } is the emoji whose animations are being watched.
content-action-watching-emoji = watching { $emoji } animations
content-action-watching = watching an animation
# The same in a group: { $name } is the person doing it.
content-action-typing-by = { $name } is typing
content-action-recording-video-by = { $name } is recording a video
content-action-sending-video-by = { $name } is sending a video
content-action-recording-voice-by = { $name } is recording a voice message
content-action-sending-voice-by = { $name } is sending a voice message
content-action-sending-photo-by = { $name } is sending a photo
content-action-sending-file-by = { $name } is sending a file
content-action-choosing-sticker-by = { $name } is choosing a sticker
content-action-choosing-location-by = { $name } is choosing a location
content-action-choosing-contact-by = { $name } is choosing a contact
content-action-playing-game-by = { $name } is playing a game
content-action-recording-video-message-by = { $name } is recording a video message
content-action-sending-video-message-by = { $name } is sending a video message
content-action-watching-emoji-by = { $name } is watching { $emoji } animations
content-action-watching-by = { $name } is watching an animation
# Two people of a group at once; { $first } and { $second } are names.
content-action-two-typing = { $first } and { $second } are typing
# More than two: { $count } is how many beyond the two named.
content-action-many-typing = { $first }, { $second } and { $count } more are typing

## Players

# The playback rate in a menu: "1.25×".
content-speed = { $rate }×
content-speed-normal = Speed: normal
content-speed-times = Speed: { $rate } times
content-volume-muted = Volume: muted
content-volume-full = Volume: full
content-volume-percent = Volume: { $percent } percent
# The media window's keys, read from the position slider's description.
content-player-keys-speed = Left and Right seek five seconds, with Shift one minute, with Control five minutes. Up and Down change the volume. Control and Shift with Left and Right change the speed. Space plays or pauses. Escape closes the player
content-player-keys = Left and Right seek five seconds, with Shift one minute, with Control five minutes. Up and Down change the volume. Space plays or pauses. Escape closes the player
# The play button's description, the short form of the keys above.
content-player-button-speed = Space plays or pauses, Left and Right seek, Control and Shift with Left and Right change the speed, Escape closes the player
content-player-button = Space plays or pauses, Left and Right seek five seconds, Escape closes the player

## Why a chat has no message box

content-restricted-channel = Only admins can post in this channel
content-restricted-group-muted = Sending messages is turned off in this group
content-restricted = You are not allowed to send messages here
content-restricted-not-member = Join this chat to send messages
content-restricted-secret-pending = Waiting for the other person's device to accept this secret chat
content-restricted-secret-closed = This secret chat was cancelled
content-restricted-topic-closed = This topic is closed
content-restricted-blocked-person = You blocked this person. Unblock them to send messages
content-restricted-blocked-bot = You blocked this bot. Unblock it to write here
content-restricted-deleted-account = This account was deleted, so messages cannot be sent to it

## Blocking

# { $name } is the person's or bot's name.
content-block-heading = Block { $name }?
content-unblock-heading = Unblock { $name }?
content-block-body-person = { $name } will not be able to message or call you, and will not see when you are online.
content-block-body-bot = { $name } will stop sending you messages. You can unblock it again at any time.
content-unblock-body-person = { $name } will be able to message and call you again.
content-unblock-body-bot = { $name } will be able to message you again.
content-blocked = { $name } blocked
content-unblocked = { $name } unblocked

## Reports

content-report-chat-title = Report chat
content-report-messages-title = { $count ->
    [one] Report message
   *[other] Report { $count } messages
}
# { $name } is the chat being reported.
content-report-chat-subject = Reporting { $name } to Telegram's moderators.
content-report-messages-subject = { $count ->
    [one] Reporting one message in { $name } to Telegram's moderators.
   *[other] Reporting { $count } messages in { $name } to Telegram's moderators.
}
content-report-comment-optional = Comment (optional)
content-report-comment = Comment
content-report-comment-info-person = Please help the moderators by saying what is wrong with the person you are reporting.
content-report-comment-info-group = Please help the moderators by saying what is wrong with the group you are reporting.
content-report-comment-info-channel = Please help the moderators by saying what is wrong with the channel you are reporting.
content-report-sent = Report sent. Telegram moderators will review it.
content-report-choose-messages = Choose the messages to report with the space bar, then report the selection from the message menu.

## Sizes

# { $size } is a number with one decimal, already written in the language's
# own way: "1.5", "1,5".
content-size-gb = { $size } GB
content-size-mb = { $size } MB
content-size-kb = { $size } KB
# Bytes are a whole number, so this one is given { $count } rather than
# { $size }, for its plural to choose on.
content-size-bytes = { $count ->
    [one] { $count } byte
   *[other] { $count } bytes
}

## Join requests

# When a person asked to join; { $when } is "today at 14:05" or a date.
content-join-request-asked = asked { $when }
content-join-requests-none = Nobody is waiting to join
content-join-requests-count = { $count ->
    [one] { $count } request to join
   *[other] { $count } requests to join
}
content-join-requests-partial = { $shown } of { $total } requests to join
