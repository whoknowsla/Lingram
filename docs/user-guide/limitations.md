# Limitations

This page lists what Lingram does not do, so you do not spend time looking
for it. Some of it may be added later; some is left out on purpose, and then
the reason is given. Use another Telegram app for these tasks when you need them.

## Messages

- Only the text of a text message can be edited. The caption of a photo,
  file or other media cannot be changed after it is sent.
- Messages cannot be scheduled for later, and scheduled messages are not
  shown.
- Lingram does not tell others that you are typing.
- Messages cannot be translated, and voice messages cannot be turned into
  text.
- Stickers are read as their emoji and the word "Sticker". Stickers cannot
  be sent, and there is no sticker picker.
- Some kinds of message are read only as a short label naming their kind,
  with their caption if they have one, and offer nothing more: for example
  games, dice, stories, paid media and giveaways. Checklists are read as an
  attachment.
- A location is read as coordinates, not as an address: Telegram gives no
  address for a bare location, and Lingram does not send where the sender
  is to another service to find one. **Open in map** shows it in your
  browser. How long a live location will go on updating is not said.
- Several photos or videos sent together as an album appear as separate
  messages.
- Typing an emoji's name does not suggest emoji. Paid reactions are not
  available, and custom emoji cannot be browsed beyond the reactions Telegram
  offers for each message.

## Sending media and polls

- The Attach menu sends photos, files, polls, contacts and locations typed as
  coordinates. Videos, music and other media can be sent only as files.
  Lingram cannot find your position, and live locations and venues cannot be
  sent.
- A contact can be sent only when you can see their phone number. Someone
  saved by their username whose number is hidden from you cannot be shared.
- There is no camera capture.
- There is no upload progress. Lingram says when an upload starts; whether it
  was delivered is read on the message itself.
- Polls are regular polls with fixed answers. Quizzes, polls that voters can
  add answers to, and polls that close at a set time cannot be created.

## Downloads and playback

- There is no downloads screen. A download's progress is said on the
  message it belongs to.
- A media file is opened only when it has downloaded completely; it cannot
  be played while it is still downloading.

## Bots and payments

- Inline bots (typing a bot's @username followed by a query) are not
  supported.
- Mini apps cannot use your location, the clipboard, sensors, biometrics,
  full screen or storage on this computer, and cannot send prepared
  messages, set an emoji status or open a chat chooser. Bots' attachment
  and side menus are not shown.
- Opening a mini app is confirmed once per bot in each session of Lingram,
  not remembered between sessions.
- Pictures and videos in an Instant View article are named, not shown or
  played.
- Web pages need WebKitGTK 6.0; see [Installing Lingram](installation.md).
  Once it is installed, the next page opens without restarting Lingram.
- In a web window, `Escape` belongs to the window: a page's own use of the
  key, other than closing a drop-down list, is not reached.
- A bot's menu button is not shown, and keyboard buttons that ask for your
  contact, location or a poll, or that switch to an inline query, are not
  supported. Pressing an unsupported button says "This button is not
  supported yet".
- Chats that need a bot's approval to join cannot be joined; Lingram says so.
- Telegram Premium can be bought only through the payment link Telegram
  offers; gifting Premium and gift codes are not supported.
- Receipts of past payments cannot be viewed.

## Chats, contacts and accounts

- Contacts can be added, edited and deleted one at a time, but not imported
  from an address book or a file.
- A photo or video chosen in the Media tab of a profile opened from the
  Contacts tab opens the conversation, not that message. The same profile
  opened from the conversation goes to the message.
- A link to a message followed from a person's bio opens the chat the
  message is in, not the message itself.
- Chat folders can be created and deleted in Settings, but not edited, and
  the chat list cannot be switched to show one folder. The chat list shows
  your chats and your archived chats.
- The blocked list in Settings > Privacy and security can unblock people but
  not add them. People are blocked from their own chat; a group member
  cannot be blocked from one of their messages.
- Up to ten accounts can be signed in at once. The account menu does not
  show how many unread messages each account has, and the order of accounts
  cannot be changed.

## Groups, channels and topics

- A group's or channel's photo cannot be set or removed.
- A channel's discussion group, or the channel a group discusses, can be
  opened from the chat information window, but which group is linked cannot
  be changed. A group's sticker set, profile colours, boosts, statistics and
  revenue cannot be managed.
- Only the chat's primary invite link can be created and copied. Named
  links, expiry dates, member limits and revoking links are not available.
  Join requests can be answered, but not searched or listed by the link
  they came through.
- A public link that can only be bought is refused rather than bought.
- A public group or channel opened from the search results cannot be joined
  from its conversation, which only says **Join this chat to send
  messages**. Opening the same chat from a link or an `@username` in a
  message offers **Join**.
- Restricting a member offers fixed durations (an hour, a day, a week, a
  month, or forever); a custom end date cannot be entered.
- A forum topic's icon is a colour chosen when the topic is created; it
  cannot be changed afterwards. Pinned topics cannot be reordered, and a
  topic's link cannot be copied.
- Reactions, a chat's photo, sponsored messages and stories cannot be
  reported. Chats, messages and spam can.

## Calls and video chats

- Private calls have no screen sharing, and a voice call cannot be switched
  to video.
- In video chats you take part with your voice only. On purpose, Lingram
  does not offer what a screen reader user cannot use or what it cannot
  carry out honestly:
  - no camera in video chats;
  - no video from other participants, since there is nothing to look at;
  - no live streams, and no recording;
  - no "mute for me" and no volume per participant, because the call
    library offers no way to apply them.
- A new video chat cannot be scheduled; Lingram can start or join one, and
  start or follow one that was scheduled elsewhere.
- Screen sharing in video chats needs an X11 session and ffmpeg; it is not
  available under Wayland.
- Only version 3 of the call library works. Every release includes it; a
  copy you build yourself gets it from the provided setup script, for x86_64
  and aarch64 computers, and on any other processor only if you build the
  library yourself.
- If the call library stops responding when a call ends, Lingram cannot stop
  it: it is left running in the background until you quit Lingram, and
  Lingram says so.

## Settings and security

- There is no passcode or local lock for Lingram.
- Who can see the music on your profile, whether gifts are saved to it and
  who can send you messages without paying are not offered in Settings >
  Privacy and security.
- A privacy setting's exceptions name people only. Exceptions for the
  members of a group, for Premium users or for bots, set in another Telegram
  app, are kept when you change the setting and said as "plus rules set in
  another Telegram app", but cannot be seen or changed here.
- Telegram's themes, chat wallpapers and chat themes are not offered. The
  Appearance settings choose light or dark and the size of message text.

## The Flatpak

The Flatpak has everything the other forms of a release have, with these exceptions
(see [How the Flatpak differs](installation.md#how-the-flatpak-differs)):

- Music and video play through GStreamer; the libmpv player is not
  included.
- It keeps its own accounts and settings, separate from a copy installed
  any other way.
- With **Time format** on **Follow the system**, it cannot see a clock chosen
  in your desktop's settings and uses the one usual for your region. If that
  is not the one you want, choose it in Settings > Appearance.

## Installing

- The deb and rpm packages do not update by themselves, and are not
  signed with a key of their own; the release's checksums cover them. The
  Flatpak updates with your other Flatpak applications, and the install
  script updates Lingram each time you run it.
- Releases need the GNU C library 2.39 or newer; on older distributions,
  such as Debian 12, only the Flatpak runs.
- Releases are built for x86_64 and aarch64 processors only.

## Known problems

- In split view, `Escape` pressed in the main window may act on the separate
  conversation window, for example by closing its suggestion list, before a
  further `Escape` closes the conversation.
- Accessibility limitations, such as punctuation names at Orca's higher
  punctuation levels, are listed in the
  [Accessibility guide](accessibility.md#known-accessibility-limitations).
