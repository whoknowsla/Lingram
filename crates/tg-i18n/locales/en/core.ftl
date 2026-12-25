# Wording decided in tg-core: menu labels, settings choices, the names of
# things TDLib reports, and the reasons behind refusals.

## The Attach menu. The ellipsis is load-bearing: each opens a dialog first.

core-attach-photo = Photo…
core-attach-file = File…
core-attach-poll = Create a poll…
core-attach-contact = Contact…
core-attach-location = Location…

## A message's context menu.

core-message-reply = Reply
core-message-react = React
core-message-open-comments = Open comments
core-message-show-original = Go to the original message
core-message-pin = Pin
core-message-unpin = Unpin
core-message-forward = Forward…
core-message-copy-phone = Copy phone number
core-message-select = Select
core-message-copy-text = Copy text
core-message-copy-link = Copy link
core-message-save-to-saved = Save to Saved Messages
core-message-send-again = Send again here
core-message-search-from-sender = Messages from this sender
core-message-details = Message details
core-message-instant-view = Read article in Lingram
core-message-open-poll = Open poll
core-message-save-as = Save as…
core-message-retry = Try sending again
core-message-report = Report…

## Opening a message's attachment, from the menu and in announcements.

core-media-open-photo = Open photo
core-media-play-video = Play video
core-media-play-gif = Play GIF
core-media-play-music = Play music
core-media-play-voice = Play voice message
core-media-play-round = Play round message
core-media-open-document = Open document

## A chat's context menu in the chat list, the profile and the header.

core-chat-archive = Archive
core-chat-unarchive = Unarchive
core-chat-pin = Pin to top
core-chat-unpin = Unpin from top
core-chat-mute = Mute notifications
core-chat-unmute = Unmute notifications
core-chat-mark-read = Mark as read
core-chat-mark-unread = Mark as unread
core-chat-voice-call = Voice call
core-chat-video-call = Video call
core-chat-video-chat = Video chat
core-chat-start-secret = Start secret chat
core-chat-block-user = Block user
core-chat-block-bot = Block bot
core-chat-unblock-user = Unblock user
core-chat-unblock-bot = Unblock bot
core-chat-report = Report…
core-chat-delete = Delete chat
# The submenu holding Voice call and Video call.
core-chat-call-submenu = Call

## The menu shown while chats are selected in the chat list. $count is how
## many of the selected chats the entry changes.

core-chat-select = Select
core-chats-archive = { $count ->
    [one] Archive { $count } chat
   *[other] Archive { $count } chats
}
core-chats-unarchive = { $count ->
    [one] Unarchive { $count } chat
   *[other] Unarchive { $count } chats
}
core-chats-pin = { $count ->
    [one] Pin { $count } chat to top
   *[other] Pin { $count } chats to top
}
core-chats-unpin = { $count ->
    [one] Unpin { $count } chat from top
   *[other] Unpin { $count } chats from top
}
core-chats-mute = { $count ->
    [one] Mute { $count } chat
   *[other] Mute { $count } chats
}
core-chats-unmute = { $count ->
    [one] Unmute { $count } chat
   *[other] Unmute { $count } chats
}
core-chats-mark-read = { $count ->
    [one] Mark { $count } chat as read
   *[other] Mark { $count } chats as read
}
core-chats-mark-unread = { $count ->
    [one] Mark { $count } chat as unread
   *[other] Mark { $count } chats as unread
}
core-chats-clear-history = { $count ->
    [one] Clear history of { $count } chat
   *[other] Clear history of { $count } chats
}
core-chats-delete = { $count ->
    [one] Delete { $count } chat
   *[other] Delete { $count } chats
}
core-chats-clear-selection = Clear selection
# Said once a bulk action is over.
core-chats-archived = { $count ->
    [one] Archived { $count } chat
   *[other] Archived { $count } chats
}
core-chats-unarchived = { $count ->
    [one] Unarchived { $count } chat
   *[other] Unarchived { $count } chats
}
core-chats-pinned = { $count ->
    [one] Pinned { $count } chat
   *[other] Pinned { $count } chats
}
core-chats-unpinned = { $count ->
    [one] Unpinned { $count } chat
   *[other] Unpinned { $count } chats
}
core-chats-muted = { $count ->
    [one] Muted { $count } chat
   *[other] Muted { $count } chats
}
core-chats-unmuted = { $count ->
    [one] Unmuted { $count } chat
   *[other] Unmuted { $count } chats
}
core-chats-marked-read = { $count ->
    [one] Marked { $count } chat as read
   *[other] Marked { $count } chats as read
}
core-chats-marked-unread = { $count ->
    [one] Marked { $count } chat as unread
   *[other] Marked { $count } chats as unread
}
core-chats-cleared = { $count ->
    [one] Cleared the history of { $count } chat
   *[other] Cleared the history of { $count } chats
}
core-chats-deleted = { $count ->
    [one] Deleted { $count } chat
   *[other] Deleted { $count } chats
}
# $error is the first reason Telegram gave.
core-chats-failed = { $count ->
    [one] { $count } chat could not be changed: { $error }
   *[other] { $count } chats could not be changed: { $error }
}

## The Contacts tab: its order and the menu on a contact.

core-contacts-sort-name = Name
core-contacts-sort-last-seen = Last seen
core-contact-send-message = Send message
core-contact-view-profile = View profile
core-contact-edit = Edit contact…
core-contact-share = Share contact…
core-contact-delete = Delete contact

## The bar above a conversation with someone new.

# $name is the person's first name.
core-action-bar-add-contact-named = Add { $name } to contacts
core-action-bar-add-contact = Add to contacts
core-action-bar-share-phone = Share my phone number
core-action-bar-report-spam = Report spam
core-action-bar-dismiss = Dismiss

## The menu while messages are selected; each entry counts what it acts on.

core-selection-forward = { $count ->
    [one] Forward { $count } message…
   *[other] Forward { $count } messages…
}
core-selection-delete = { $count ->
    [one] Delete { $count } message
   *[other] Delete { $count } messages
}
core-selection-copy = { $count ->
    [one] Copy { $count } message
   *[other] Copy { $count } messages
}
core-selection-report = { $count ->
    [one] Report { $count } message…
   *[other] Report { $count } messages…
}
core-selection-clear = Clear selection

## A forum topic's context menu. Pin, mute and read reuse the chat entries.

core-topic-open = Open topic
core-topic-edit = Edit topic…
core-topic-close = Close topic
core-topic-reopen = Reopen topic
core-topic-hide = Hide from the list
core-topic-unhide = Show in the list
core-topic-delete = Delete topic

## A group or channel member's context menu.

core-member-open-chat = Open chat
core-member-promote = Promote to administrator…
core-member-edit-rights = Edit administrator rights…
core-member-restrict = Restrict…
core-member-change-restrictions = Change restrictions…
core-member-remove-channel = Remove from channel
core-member-remove-group = Remove from group
core-member-add-back = Add back

## Search results are listed under these headings.

core-search-chats = Chats
core-search-global = Global search

## The report dialog's heading before any reason has been chosen.

core-report-heading = Report

## Settings: notifications, privacy, two-step verification, proxies,
## data and devices.

core-notify-scope-private = Private chats
core-notify-scope-groups = Groups
core-notify-scope-channels = Channels

core-privacy-last-seen = Last seen and online
core-privacy-profile-photo = Profile photo
core-privacy-phone-number = Phone number
core-privacy-forwards = Forwarded messages link back to me
core-privacy-calls = Calls
core-privacy-chat-invites = Group and channel invites
core-privacy-found-by-phone = Finding me by phone number
core-privacy-voice-messages = Voice messages
core-privacy-bio = Bio
core-privacy-birthdate = Date of birth
core-privacy-peer-to-peer = Peer-to-peer calls
# The question each privacy setting's drop-down answers.
core-privacy-question-last-seen = Who can see when I was last online
core-privacy-question-profile-photo = Who can see my profile photo
core-privacy-question-phone-number = Who can see my phone number
core-privacy-question-bio = Who can see my bio
core-privacy-question-birthdate = Who can see my date of birth
core-privacy-question-forwards = Who can link back to my account from messages I forward
core-privacy-question-calls = Who can call me
core-privacy-question-peer-to-peer = Who my calls may connect to directly, which shows them my IP address
core-privacy-question-chat-invites = Who can add me to groups and channels
core-privacy-question-found-by-phone = Who can find me by my phone number
core-privacy-question-voice-messages = Who can send me voice and video messages

core-privacy-rule-everybody = Everybody
core-privacy-rule-contacts = My contacts
core-privacy-rule-nobody = Nobody
# Follows the rule in a privacy row's subtitle: "My contacts, 2 always
# allowed, 1 never allowed". $count is a number of people.
core-privacy-always-allowed = { $count } always allowed
core-privacy-never-allowed = { $count } never allowed
# Ends a privacy row's subtitle when the server holds rules this app has no
# control for (group members, Premium users, bots), set in another app.
core-privacy-other-rules = plus rules set in another Telegram app

core-password-off = Off, so anyone with your login code can sign in
# $hint is the hint the user wrote for their own password.
core-password-on-hint-email = On, hint “{ $hint }”, recovery email set
core-password-on-hint-no-email = On, hint “{ $hint }”, no recovery email
core-password-on-email = On, recovery email set
core-password-on-no-email = On, no recovery email
# A password change that waits for the code e-mailed to a new recovery
# address. $state is one of the lines above (what is in force now); $pattern
# is the masked address, such as a***@example.com.
core-password-awaiting-code = { $state }. A change is waiting for the code sent to { $pattern }

# $server and $port are the proxy's address; $kind is its protocol
# (SOCKS5, HTTP, MTProto).
core-proxy-summary = { $server }:{ $port }, { $kind }
core-proxy-summary-in-use = { $server }:{ $port }, { $kind }, in use
# Removing every proxy, as one sentence.
core-proxies-none-to-remove = There were no proxies to remove
core-proxies-all-removed = { $count ->
    [one] The proxy was removed. Lingram connects directly
   *[other] All { $count } proxies were removed. Lingram connects directly
}
core-proxies-partly-removed = { $removed ->
    [one] { $removed } of { $total } proxies was removed
   *[other] { $removed } of { $total } proxies were removed
}
# { $proxy } is the proxy's address, server and port.
core-proxy-not-removed = { $proxy } was not removed: { $error }
# $kind for a proxy protocol this version does not know.
core-proxy-kind-unknown = unknown type

core-network-wifi = Wi-Fi
core-network-mobile = Mobile data
core-network-other = Other connections

# Choices for how long new chats keep their messages.
core-auto-delete-day = After 1 day
core-auto-delete-week = After 1 week
core-auto-delete-month = After 1 month

# The first item of a logged-in device's description.
core-session-this-device = This device

## Lingram's own settings.

core-verbosity-quiet = Quiet, only errors and what I ask for
core-verbosity-important = Important, also new messages and drafts
core-verbosity-verbose = Verbose, also confirmations such as Copied

core-color-scheme-system = Follow the system
core-color-scheme-light = Light
core-color-scheme-dark = Dark
# Settings > Appearance > Time format. The examples show the same moment.
core-time-format-system = Follow the system
core-time-format-twelve-hour = 12-hour, such as 2:05 PM
core-time-format-twenty-four-hour = 24-hour, such as 14:05

## Names for people and chats that have none.

core-deleted-account = Deleted account
# $id is the account's number on Telegram.
core-user-fallback-name = User { $id }
core-chat-fallback-name = Chat { $id }
# Items after a person's name in the new-group member picker:
# "Ayşe, @ayse, bot, not in contacts".
core-person-bot = bot
core-person-not-contact = not in contacts

## Sign-in errors.

core-auth-error-connection = Connection problem, please try again
core-auth-error-flood = { $seconds ->
    [one] Too many attempts, please wait { $seconds } second
   *[other] Too many attempts, please wait { $seconds } seconds
}
core-auth-error-phone-invalid = Invalid phone number
core-auth-error-code-invalid = Incorrect code
core-auth-error-code-expired = Code expired, request a new one
core-auth-error-password-invalid = Incorrect password
core-auth-error-phone-banned = This phone number is banned

# How the sign-in code was sent, completing "Enter the code sent via …".
core-code-via-call = phone call
core-code-via-flash-call = flash call
core-code-via-missed-call = missed call
core-code-via-app = app
core-code-via-message = message

## Kinds of message content, for notifications and previews.

core-kind-photo = Photo
core-kind-video = Video
core-kind-gif = GIF
core-kind-music = Music
core-kind-voice = Voice message
core-kind-round = Round message
core-kind-document = Document
core-kind-sticker = Sticker
core-kind-poll = Poll
core-kind-contact = Contact
core-kind-location = Location
core-kind-venue = Venue
# A message's place, followed in the browser at OpenStreetMap.
core-link-open-map = Open in map
core-kind-game = Game
core-kind-invoice = Invoice
core-kind-dice = Dice
core-kind-emoji = Emoji
core-kind-story = Story
core-kind-call = Call
core-kind-paid-media = Paid media
core-kind-giveaway = Giveaway
core-kind-service = Service message
core-kind-attachment = Attachment
core-push-screenshot = Screenshot taken
core-push-new-message = New message

# A reaction made of a custom emoji, which has no character to show.
core-reaction-custom-emoji = Custom emoji

## Why a poll cannot be voted in.

core-poll-closed = This poll is closed
core-poll-not-sent = Send the poll before voting
core-poll-scheduled = Voting opens after the poll is sent
core-poll-country = Voting is unavailable in your country
# TDLib's pollVoteRestrictionReasonMembershipRequired: the poll's chat, a group
# or a channel, must have been joined at least a day ago.
core-poll-membership = Only those who have been members of the chat for at least a day can vote
core-poll-unavailable = Voting is unavailable

## Service messages. Each follows the name of whoever did it:
## "Ramazan joined the group". $title is a chat's or a topic's name.

core-service-added-member = added a member
core-service-removed-member = removed a member
core-service-joined-by-link = joined the group via invite link
# An administrator approved the person's request to join.
core-service-joined-by-request = was accepted into the group
core-service-changed-name = changed the name
core-service-changed-name-to = changed the name to { $title }
core-service-changed-photo = changed the photo
core-service-removed-photo = removed the photo
core-service-changed-theme = changed the theme
core-service-changed-auto-delete = changed the auto-delete timer
core-service-upgraded = upgraded the group to a supergroup
core-service-created-group = created the group
core-service-created-group-named = created the group { $title }
core-service-created-channel = created the channel
core-service-created-channel-named = created the channel { $title }
core-service-pinned = pinned a message
core-service-joined-telegram = joined Telegram
core-service-video-chat-started = started a video chat
core-service-video-chat-ended = ended the video chat
core-service-video-chat-scheduled = scheduled a video chat
core-service-created-topic = created a topic
core-service-created-topic-named = created the topic { $title }
core-service-edited-topic = edited the topic
core-service-renamed-topic = renamed the topic to { $title }
core-service-topic-status = changed the topic status
core-service-topic-visibility = changed the topic visibility
core-service-screenshot = took a screenshot
# These two stand alone, without a name before them.
core-service-photo-expired = Photo expired
core-service-video-expired = Video expired

## Checkout.

core-payment-card-number = Enter a valid card number
core-payment-card-expiry = Enter a valid future expiry date as month slash year
core-payment-card-security-code = Enter the 3- or 4-digit security code
core-payment-card-holder = Enter the cardholder name
core-payment-card-country = Enter a two-letter billing country code
core-payment-card-postal-code = Enter the billing postal code
core-payment-error-invalid-form = Telegram returned an invalid payment form
core-payment-error-insecure = The payment provider address is not secure
core-payment-error-network = Could not reach the payment provider
# $reason is the payment provider's own explanation, as it gave it.
core-payment-error-rejected = The payment provider rejected the card: { $reason }
core-payment-error-invalid-response = The payment provider returned an invalid response
core-payment-error-unsupported-provider = Lingram cannot pay through this payment provider. Nothing was sent.
# Stands in for $reason above when the provider gave none.
core-payment-no-reason = the provider did not give a reason
# $brand is a card network (Visa, Mastercard) or the word below;
# $digits are the card number's last four digits.
core-payment-card-title = { $brand } ending in { $digits }
core-payment-card-generic = Card
# An amount of money: $whole and $fraction are digits, $currency is the
# three-letter ISO code ("12.50 USD").
core-payment-amount = { $whole }.{ $fraction } { $currency }
core-payment-amount-whole = { $whole } { $currency }

## Why the message database is not encrypted, or could not be opened.
## Each completes "…stored without encryption, because …" and
## "Not encrypted: …", so it starts in lowercase. $error is the system's
## own error text.

core-keystore-no-randomness = no source of randomness on this system ({ $error })
core-keystore-unreachable = the password store could not be reached ({ $error })
core-keystore-missing = no password store is available on this system ({ $error })
core-keystore-locked = the password store is locked ({ $error })
core-keystore-unreadable = the password store could not be read ({ $error })
core-keystore-key-unreadable = the key is in the password store but could not be read; the store may be locked ({ $error })
core-keystore-not-saved = the key could not be saved to the password store ({ $error })
core-database-not-encrypted = the database could not be encrypted ({ $error })
# The name of the key's entry in the system password store, as a password
# manager lists it. $account is the account's folder name, a number.
core-keystore-item-label = Lingram message database ({ $account })
core-keystore-item-label-unnamed = Lingram message database (account)

## Instant View articles: what stands in for media Lingram does not fetch.

instant-view-loading = Loading the article
instant-view-none = This page has no Instant View; it opens in your browser
# $error says why TDLib could not give the article.
instant-view-failed = The Instant View could not be loaded: { $error }. The page opens in your browser instead.
instant-view-heading = Article
instant-view-photo = Photo
# $duration is minutes and seconds, such as 3:05.
instant-view-video = Video, { $duration }
instant-view-animation = GIF
# $title is the performer and title, whichever the article names.
instant-view-audio = Audio, { $title }
# An audio block that names neither a performer nor a title.
instant-view-audio-untitled = Audio
instant-view-voice = Voice message, { $duration }
instant-view-embedded = Embedded content, opens in your browser
# An embedded page whose address is not one Lingram opens.
instant-view-embedded-unavailable = Embedded content that cannot be shown
instant-view-related = Related articles
instant-view-map = Map at latitude { $latitude }, longitude { $longitude }, opens in your browser
