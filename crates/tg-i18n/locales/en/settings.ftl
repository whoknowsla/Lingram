# The Settings tab: its list of categories, every category's page, and the
# editors those pages open. The Language category is in language.ftl.

## The tab and its list of categories.
##
## The keys the list descriptions in this file name (Up and Down, Enter,
## Escape, Tab) are the lists' own, which no keyboard shortcut can be given
## (Settings > Keyboard shortcuts refuses them), so they are wording. A key
## the user can change is never written into a sentence: it comes in as
## $chord (shortcuts.ftl).

settings-title = Settings
settings-categories-label = Settings categories
settings-categories-description = Up and Down move between categories, Enter opens one, Escape goes back
# One row of the category list, as the screen reader reads it: the
# category's name, then the line under it.
settings-category-row = { $title }. { $subtitle }
settings-category-row-description = Enter opens this category
# A device chooser's first choice: whatever the desktop is set to use.
settings-device-system-default = System default
# A person or chat that has no name to show; $id is its number.
settings-user-fallback-name = User { $id }
settings-chat-fallback-name = Chat { $id }
# A remembered device — microphone, speaker, camera — that is unplugged now.
settings-device-not-connected = { $device }, not connected
# The line under a value or list that could not be read from Telegram;
# $error is the reason as TDLib gave it.
settings-read-failed = Could not be read: { $error }
# Said after a change was refused, when reading back what the server holds
# failed too: the control still shows the refused answer.
settings-read-back-failed = What the server holds now could not be read either, so what is shown may not be in force: { $error }

## Account.

settings-account-title = Account
settings-account-subtitle = Your name, username, bio and phone number
settings-account-first-name = First name
settings-account-last-name = Last name
settings-account-username = Username
settings-account-bio = Bio
settings-account-phone = Phone number
settings-account-name-updated = Name updated
settings-account-username-updated = Username updated
settings-account-bio-updated = Bio updated
# Applying the name before this visit's read of the profile has landed:
# the half not yet read would have been sent empty.
settings-account-name-not-read = The name was not changed: your profile has not been read from Telegram yet
# Applying the username or the bio before this visit's read has landed, or
# after it failed: the field may not show what Telegram holds.
settings-account-username-not-read = The username was not changed: your profile has not been read from Telegram yet
settings-account-bio-not-read = The bio was not changed: your profile has not been read from Telegram yet
# $error is the reason as TDLib gave it.
settings-account-profile-unreadable = Your profile could not be read: { $error }
# The row's title, its button, and the button that confirms it.
settings-account-log-out = Log out
settings-account-log-out-subtitle = Ends this session and erases the local database
settings-account-log-out-heading = Log out?
settings-account-log-out-body = You will need the login code again to come back.

## Notifications and sounds.

settings-notifications-title = Notifications and sounds
settings-notifications-subtitle = Per chat type, plus the send and receive cues
# $scope is a kind of chat: "Private chats", "Groups", "Channels".
settings-notifications-enabled = { $scope }, notifications
settings-notifications-preview = { $scope }, message preview
settings-notifications-preview-subtitle = Show who wrote and what they wrote
settings-notifications-pinned = { $scope }, pinned messages
settings-notifications-updated = Notifications updated
settings-notifications-sound-cues = Sound cues
settings-notifications-sound-cues-subtitle = Play a sound when a message is sent or received

## Privacy and security.

settings-privacy-title = Privacy and security
settings-privacy-subtitle = Who can see you and reach you, blocked people, two-step verification, contacts
settings-privacy-updated = Privacy updated
# The three sections of the page.
settings-privacy-section-privacy = Privacy
settings-privacy-section-privacy-description = Who can see what about you, and who can reach you. Enter opens a setting.
settings-privacy-section-security = Security
settings-privacy-section-contacts = Contacts
# The description of a row that opens a page of its own.
settings-privacy-opens-page = Enter opens this setting
# On a setting's page: the people for whom its answer does not hold.
settings-privacy-exceptions = Exceptions
settings-privacy-exceptions-description = People for whom the answer above does not hold, whatever it is
settings-privacy-always-allow = Always allow
settings-privacy-never-allow = Never allow
# How many people an exception list holds.
settings-privacy-people = { $count ->
    [0] Nobody
    [one] 1 person
   *[other] { $count } people
}
# An exception row's subtitle when rules this app has no control for (group
# members, Premium users, bots) are on that list too. $people is
# settings-privacy-people.
settings-privacy-people-and-other = { $people }, plus rules set in another Telegram app
# Titles of the window that picks the people on an exception list. $setting
# is what the rule is about: "Profile photo", "Phone number".
settings-privacy-always-allow-title = { $setting }, always allow
settings-privacy-never-allow-title = { $setting }, never allow
settings-privacy-choose = Choose…
settings-privacy-setting-unreadable = Could not read this setting, so the exceptions were left as they are
settings-privacy-contacts-unreadable = Could not read your contacts, so the exceptions were left as they are
settings-privacy-exceptions-updated = Exceptions updated
# Said after saving one exception list took people off the other: someone
# put on Always allow leaves Never allow, and the other way round. $count is
# how many left it.
settings-privacy-exceptions-updated-off-never = { $count ->
    [one] Exceptions updated. 1 person was taken off Never allow
   *[other] Exceptions updated. { $count } people were taken off Never allow
}
settings-privacy-exceptions-updated-off-always = { $count ->
    [one] Exceptions updated. 1 person was taken off Always allow
   *[other] Exceptions updated. { $count } people were taken off Always allow
}
settings-privacy-storage = Messages stored on this device
settings-privacy-checking = Checking…
settings-privacy-change = Change…
settings-privacy-blocked = Blocked people
settings-privacy-blocked-count = { $count ->
    [0] Nobody is blocked
    [one] 1 person
   *[other] { $count } people
}
# The line under a blocked person's name.
settings-privacy-blocked-row = Blocked
settings-privacy-unblock = Unblock
settings-privacy-unblocked = Unblocked
# Contacts: frequent contacts and the numbers imported from address books.
settings-privacy-suggest = Suggest frequent contacts
settings-privacy-suggest-subtitle = Puts the people you write to most at the top when you search
settings-privacy-suggest-question = Stop suggesting frequent contacts?
settings-privacy-suggest-body = Telegram deletes what it has learned about the people you write to most.
settings-privacy-suggest-turn-off = Turn off
settings-privacy-suggest-on = Frequent contacts are suggested
settings-privacy-suggest-off = Frequent contacts are no longer suggested
settings-privacy-synced = Synced contacts
settings-privacy-synced-count = { $count ->
    [0] No numbers imported from address books
    [one] 1 number imported from address books
   *[other] { $count } numbers imported from address books
}
settings-privacy-synced-delete = Delete…
settings-privacy-synced-question = Delete synced contacts?
settings-privacy-synced-body = Telegram forgets the numbers your devices imported from address books. Your contacts stay as they are.
settings-privacy-synced-confirm = Delete
settings-privacy-synced-deleted = Synced contacts deleted

## Two-step verification.

settings-two-step-title = Two-step verification
settings-two-step-explain-change = Enter your current password to change or remove it. Leave the new password empty to turn two-step verification off.
settings-two-step-explain-new = A password is asked for in addition to the login code when you sign in on a new device.
settings-two-step-current = Current password
settings-two-step-new = New password
settings-two-step-repeat = Repeat the new password
settings-two-step-hint = Hint
settings-two-step-email-optional = Recovery email address, optional
settings-two-step-mismatch = The two new passwords do not match
settings-two-step-turned-off = Two-step verification turned off
settings-two-step-updated = Two-step verification updated
settings-two-step-email-needs-password = A recovery email needs a password. Leave the email empty to turn two-step verification off
# The step after Save when a recovery email was given: Telegram applies
# nothing until the code it e-mailed is entered. $pattern is the masked
# address, such as a***@example.com.
settings-two-step-code-explain = Telegram sent a code to { $pattern }. Nothing has changed yet: the new settings apply once you enter the code here. If you close this window, the change keeps waiting and you can enter the code later from here.
settings-two-step-code = Code from the email
settings-two-step-code-empty = Enter the code from the email
settings-two-step-code-wrong = That code was not accepted. Check the email, or send the code again
settings-two-step-confirm = Confirm
settings-two-step-code-resend = Send the code again
settings-two-step-code-resent = A new code was sent to { $pattern }
settings-two-step-discard = Discard the change
settings-two-step-discarded = Change discarded. The two-step verification you had before is still in force
settings-two-step-discard-failed = The change is still waiting for its code; discarding it did not take effect
settings-two-step-not-applied = Nothing was changed: the confirmation expired or was cancelled on another device
# Which form opens depends on whether a password is set; $error is the
# reason as TDLib gave it.
settings-two-step-unreadable = Could not read whether a password is set, so nothing was opened: { $error }

## Picking people or chats.

settings-pick-nothing = Nothing to choose from
# The last row of a long list of chats or people; $count are not shown yet.
settings-pick-more = Show { $count } more

## Data and storage.

settings-data-title = Data and storage
settings-data-subtitle = Cache, network use, auto-download, folders, stickers
settings-data-storage = Storage used
settings-data-clear-cache = Clear cache
settings-data-cache-cleared = Cache cleared
# $files_size and $database_size are sizes ("12.5 MB"); $count counts files.
settings-data-storage-summary = { $count ->
    [one] { $files_size } in 1 file, database { $database_size }
   *[other] { $files_size } in { $count } files, database { $database_size }
}
settings-data-network = Network used
settings-data-reset-statistics = Reset statistics
settings-data-statistics-reset = Statistics reset
# $received and $sent are sizes ("12.5 MB").
settings-data-network-summary = { $received } received, { $sent } sent
settings-data-auto-download-wifi = Auto-download on wi-fi
settings-data-auto-download-mobile = Auto-download on mobile data
settings-data-auto-download-other = Auto-download on other connections
settings-data-auto-download-subtitle = Download photos and small files without asking
settings-data-auto-download-updated = Auto-download updated
# $error is the reason as TDLib gave it.
settings-data-auto-download-failed = Auto-download was not changed: { $error }
settings-data-auto-delete = Delete new messages after
settings-data-auto-delete-subtitle = Applies to chats you start from now on
settings-data-auto-delete-updated = Auto-delete updated
settings-data-folders = Chat folders
settings-data-new-folder = New folder…
settings-data-folder-count = { $count ->
    [one] 1 folder
   *[other] { $count } folders
}
settings-data-no-folders = No folders
# The line under a folder's name.
settings-data-folder = Folder
# $title is the folder's name.
settings-data-delete-folder-heading = Delete the folder “{ $title }”?
settings-data-delete-folder-body = The chats in it are not deleted.
settings-data-folder-deleted = Folder deleted
settings-data-sticker-sets = Sticker sets
settings-data-sticker-set-count = { $count ->
    [one] 1 set installed
   *[other] { $count } sets installed
}
settings-data-sticker-count = { $count ->
    [one] 1 sticker
   *[other] { $count } stickers
}
settings-data-sticker-set-removed = Sticker set removed
settings-data-no-sticker-sets = No sticker sets installed

## A new chat folder.

settings-folder-new-title = New folder
settings-folder-name = Folder name
settings-folder-choose-chats = Choose chats
settings-folder-name-required = A name is required
settings-folder-chats-title = Chats in this folder
settings-folder-needs-chat = A folder needs at least one chat
settings-folder-created = Folder created

## Audio.

settings-audio-title = Audio
settings-audio-subtitle = The microphone and speaker used everywhere: calls, voice messages, media playback and sounds
settings-audio-microphone = Microphone
settings-audio-microphone-subtitle = Records voice messages and calls
settings-audio-microphone-follows-system = Microphone follows the system default
# $device is the device's name as the sound system gives it.
settings-audio-microphone-set = Microphone set to { $device }
settings-audio-speaker = Speaker
settings-audio-speaker-subtitle = Plays voice messages, media, sound cues and calls
settings-audio-speaker-follows-system = Speaker follows the system default
settings-audio-speaker-set = Speaker set to { $device }

## Calls.

settings-calls-title = Calls
settings-calls-subtitle = The camera for video calls, and the call media engine
settings-calls-camera-description = The camera new video calls use
settings-calls-unavailable = Call media unavailable
# $script is the path of the script that installs the engine, which the
# user types to run it: it is never translated.
settings-calls-unavailable-subtitle = Run { $script }, then restart Lingram
settings-calls-join-unmuted = Join video chats with the microphone on
settings-calls-join-unmuted-subtitle = Off: you join muted and unmute yourself. A chat whose administrators mute new participants keeps you muted either way.
settings-calls-engine = Call media engine
settings-calls-engine-no-version = NTgCalls, version not reported
settings-calls-camera = Camera
settings-calls-camera-follows-system = Camera follows the system default
# $device is the camera's name as the system gives it.
settings-calls-camera-set = Camera set to { $device }

## Devices and connections.

settings-devices-title = Devices and connections
settings-devices-subtitle = Logged-in devices, connected websites, proxies
settings-devices-other = Other devices
settings-devices-log-out-others = Log out everywhere else
settings-devices-log-out-others-heading = Log out everywhere else?
settings-devices-log-out-others-body = Every other device signed in with this account will be logged out.
# The button that confirms it, and the button beside one device.
settings-devices-log-out = Log out
settings-devices-others-logged-out = Other devices logged out
settings-devices-other-count = { $count ->
    [0] No other device is signed in
    [one] 1 other device
   *[other] { $count } other devices
}
settings-devices-ttl = Log out idle devices
settings-devices-ttl-subtitle = Devices you have not used for this long are signed out
settings-devices-ttl-week = After 1 week
settings-devices-ttl-month = After 1 month
settings-devices-ttl-three-months = After 3 months
settings-devices-ttl-six-months = After 6 months
# A limit set on another device that is none of the four above.
settings-devices-ttl-days = { $count ->
    [one] After 1 day
   *[other] After { $count } days
}
# Said once a new limit is saved.
settings-devices-ttl-updated = Idle device logout updated
# The server's list of devices came without the idle limit.
settings-devices-ttl-unknown = The server did not say what the limit is, so the one shown may not be in force
settings-devices-unknown-application = Unknown application
settings-devices-device-logged-out = Device logged out
settings-devices-websites = Connected websites
settings-devices-disconnect-all = Disconnect all
settings-devices-disconnect-all-heading = Disconnect all websites?
settings-devices-disconnect-all-body = Every website you logged in to with Telegram will be logged out, and you will have to log in to each of them again.
settings-devices-websites-disconnected = All websites disconnected
settings-devices-website-count = { $count ->
    [one] 1 website
   *[other] { $count } websites
}
settings-devices-no-websites = No websites are connected
settings-devices-disconnect = Disconnect
settings-devices-website-disconnected = Website disconnected
settings-devices-proxies = Proxies
settings-devices-add-proxy = Add a proxy…
# $server and $port are the proxy's address.
settings-devices-proxy-using = Using { $server }:{ $port }
# $count proxies are set up and none of them is in use.
settings-devices-proxy-none-in-use = { $count } configured, none in use
settings-devices-no-proxies = No proxies configured
settings-devices-proxy-in-use-button = In use
settings-devices-proxy-use = Use
settings-devices-proxy-in-use = Proxy in use
settings-devices-proxy-removed = Proxy removed
# $server is the proxy's address.
settings-devices-remove-proxy-heading = Remove the proxy { $server }?
settings-devices-remove-proxy-body = Its address, port and sign-in details are deleted, and cannot be brought back from here.
settings-devices-direct = Connect directly
settings-devices-direct-subtitle = Stop using any proxy
settings-devices-direct-button = Use no proxy
settings-devices-remove-all-proxies = Remove all proxies
settings-devices-remove-all-proxies-subtitle = Removes every saved proxy, and Lingram connects directly
settings-devices-remove-all-proxies-button = Remove all…
settings-devices-remove-all-proxies-heading = Remove all proxies?
settings-devices-remove-all-proxies-body = Every saved proxy is removed, with its address and sign-in details, and Lingram connects to Telegram directly. This cannot be undone.
settings-devices-connecting-directly = Connecting directly

## Adding a proxy.

settings-proxy-title = Add a proxy
settings-proxy-server = Server
settings-proxy-port = Port
settings-proxy-type = Type
settings-proxy-username-optional = Username, optional
settings-proxy-password-optional = Password, optional
settings-proxy-secret = MTProto secret
settings-proxy-add-and-use = Add and use
settings-proxy-port-invalid = The port must be a number from 1 to 65535
settings-proxy-server-required = A server address is required
settings-proxy-secret-required = An MTProto proxy needs its secret
settings-proxy-added = Proxy added and in use

## Appearance.

settings-appearance-title = Appearance
settings-appearance-subtitle = Theme, time format, message text size, and where conversations open
settings-appearance-theme = Theme
settings-appearance-theme-subtitle = Light, dark, or whatever the desktop uses
settings-appearance-time-format = Time format
settings-appearance-time-format-subtitle = The clock message times and other times of day are written in
settings-appearance-text-size = Message text size
settings-appearance-text-size-subtitle = A multiplier applied to the conversation
settings-appearance-split-view = Split view: conversations in their own window
settings-appearance-split-view-subtitle = Opening a chat opens a separate window holding only that conversation; Tab stays inside it and Escape closes it and returns to the chat list

## Accessibility and behaviour.

settings-accessibility-title = Accessibility and behaviour
settings-accessibility-subtitle = How much is spoken, which key sends, voice message speed, read receipts
settings-accessibility-announcements = Spoken announcements
settings-accessibility-announcements-subtitle = How much the app says on its own
# Said when the level changes; $level is the level chosen.
settings-accessibility-announcements-changed = Announcements: { $level }
settings-accessibility-enter-sends = Enter sends the message
settings-accessibility-enter-sends-subtitle = When off, Enter starts a new line and Ctrl+Enter sends
settings-accessibility-voice-speed = Voice message speed
settings-accessibility-voice-speed-subtitle = The speed voice messages start playing at; Shift with Left and Right change the one playing
settings-accessibility-mark-read = Mark messages as read while reading
settings-accessibility-mark-read-subtitle = When off, messages stay unread until you send something

## About.

settings-about-title = About
# $version is Lingram's version number.
settings-about-version = version { $version }, keyboard-first Telegram for Linux
settings-about-settings-file = Settings file
# Instead of a path, when the preferences are kept only in memory.
settings-about-settings-file-none = None: these preferences are not saved, and last only until Lingram closes

## Keyboard shortcuts.

settings-shortcuts-title = Keyboard shortcuts
settings-shortcuts-subtitle = Change the keys for search, attaching, message actions and calls
settings-shortcuts-categories-label = Shortcut categories
settings-shortcuts-categories-description = Up and Down move between categories, Enter opens one, Tab reaches Reset all shortcuts
settings-shortcuts-reset-all = Reset all shortcuts
settings-shortcuts-reset-all-description = Puts every keyboard shortcut back to its default
# The button that confirms Reset all shortcuts.
settings-shortcuts-reset = Reset
# A category's page; $category is its name: "General", "Calls".
settings-shortcuts-category-title = { $category } shortcuts
settings-shortcuts-list-description = Up and Down move between shortcuts, Enter changes the focused one, Escape goes back
settings-shortcuts-row-description = Enter changes this shortcut
# A command's row as shown; $command is its name, $chord its keys or
# "No shortcut".
settings-shortcuts-row = { $command }: { $chord }
# The editor's window title; $command is the command's name.
settings-shortcuts-editor-title = New shortcut for { $command }
settings-shortcuts-current = Current shortcut: { $chord }
settings-shortcuts-press = Press the new shortcut
settings-shortcuts-held = New shortcut: { $chord }. Enter saves it.
settings-shortcuts-restore-default = Restore default
