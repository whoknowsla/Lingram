# Settings

Settings is the second tab of the main window, beside Chats. It holds your
Telegram account's settings, which Telegram keeps, and Lingram's own
preferences, which are kept on this computer.

## Opening Settings

1. Press `Ctrl+Tab` until Lingram says "Settings", or `Ctrl+Shift+Tab` from
   the Chats tab. Lingram puts focus in the list of categories. You can also `Tab` to the tab switcher and choose
   **Settings** there.
2. The list is called "Settings categories". Move with `Up` and `Down`. Each
   row is read as the category's name followed by a short summary of what is
   in it.
3. Press `Enter` to open a category. It opens as a page of its own, and
   Lingram says the page's name. Focus moves to the start of the page.

The list has twelve categories, in this order: Account, Notifications and
sounds, Privacy and security, Data and storage, Audio, Calls, Devices and
connections, Appearance, Language, Accessibility and behaviour, Keyboard
shortcuts and About. Each has a section below.

The category list is one `Tab` stop: `Tab` from it goes to the tab switcher.
Inside a page, `Tab` and `Shift+Tab` move between its controls.

## Going back to the list

Any of these returns from a category page to the list of categories, with
focus on the row you opened:

- `Escape`;
- `Alt+Left`;
- the **Back** button in the page's header.

Lingram says "Settings" when you are back. In Keyboard shortcuts, which has
pages of its own inside it, each of these goes back one page.

While a category page is open, `Escape` only goes back within Settings; it
does not reach a conversation open in the Chats tab. On the list of
categories, `Escape` returns to the **Chats** tab, as it does from
**Contacts**, and leaves any conversation open there as it was.

## Values come from Telegram each time

Account, notification, privacy, data and device settings belong to your
Telegram account, and another device can change them at any moment. Lingram
therefore reads them from Telegram each time you open the category, and
writes each change straight back. A control stays unavailable until its
value has been read, so it never shows a value that is not really in force.

If a value could not be read, the row says "Could not be read" with the
reason. If Telegram refuses a change, Lingram says so and shows the value
Telegram still holds.

The audio and camera lists are refreshed each time you open their category,
so a device you have just plugged in is listed. The other categories are
Lingram's own preferences; they take effect immediately. They are the same
for every account, so a change made in one account's Settings is shown at
once in every other account's Settings too.

## Account

Your name, username, bio and phone number.

- **First name**, **Last name**, **Username** and **Bio**: text fields. Type
  the new value and press `Enter`, or the apply button that appears, to save
  it. Lingram says "Name updated", "Username updated" or "Bio updated".
- **Phone number**: shown, not changeable here.
- **Log out**: "Ends this session and erases the local database". Lingram
  asks "Log out?" and warns "You will need the login code again to come
  back." The question's default button is **Cancel**.

## Notifications and sounds

Notifications per chat type, plus the send and receive cues.

For each of **Private chats**, **Groups** and **Channels** there are three
switches:

- "notifications": whether chats of this type notify you at all;
- "message preview": "Show who wrote and what they wrote" in the
  notification;
- "pinned messages": whether a pinned message notifies you.

The rows are named with the chat type first, for example "Groups, message
preview". Individual chats can still be muted from their own menu. A chat
you have never muted or unmuted by itself follows its type: while
notifications are off for that type, its row in the chat list says
"Notifications muted" and its menu offers **Unmute notifications**.

**Sound cues** ("Play a sound when a message is sent or received") is
Lingram's own setting. When it is on, a short sound plays when a message you
sent is delivered to Telegram, and when a message arrives in the open
conversation, as long as the window is active and the chat is not muted. The
sounds of calls are not affected by it.

## Privacy and security

Who can see you and reach you, blocked people, two-step verification and
contacts. The page has three sections, each a heading followed by a list:
**Privacy**, **Security** and **Contacts**.

### Privacy

The **Privacy** list has one row per setting, read as the setting and its
answer, for example "Phone number. My contacts, 2 always allowed". Move
with `Up` and `Down` and press `Enter` to open the setting's own page. The
settings are:

- Phone number
- Last seen and online
- Profile photo
- Bio
- Date of birth
- Forwarded messages link back to me
- Calls
- Voice messages
- Group and channel invites

A setting's page holds:

1. a drop-down asking the setting's question, for example **Who can see my
   phone number**, with the answers **Everybody**, **My contacts** and
   **Nobody**. Below the question is what is in force, exceptions included;
2. **Exceptions**, a list of two rows: **Always allow** and **Never allow**,
   each saying how many people it holds. **Choose…** on a row opens a list
   of people to tick. Exceptions hold whatever the answer above is. A
   person is on one list at most: saving **Always allow** takes everyone
   on it off **Never allow**, and the other way round, and Lingram says how
   many people that took off the other list.

Two pages hold a second setting about the same thing, under its own heading:

- **Phone number** also has **Finding me by phone number**, which asks **Who
  can find me by my phone number** and offers **Everybody** or **My
  contacts**;
- **Calls** also has **Peer-to-peer calls**, which asks who your calls may
  connect to directly. A direct connection shows the other side your IP
  address; with **Nobody**, calls go through Telegram's servers.

A change is written to Telegram at once and Lingram says "Privacy updated".
`Escape` or **Back** returns to the row the page was opened from.

### Security

- **Two-step verification**: **Change…** opens a dialog to set, change or
  remove the password that Telegram asks for in addition to the login code.
  Leave **New password** empty to turn it off; a recovery email cannot be
  given then, and the dialog says so. When you fill in **Recovery email
  address**, Telegram changes nothing until you confirm that address: after
  **Save** the dialog stays open, says which address the code was sent to,
  and asks for **Code from the email**. **Confirm** sends the code, and only
  then does Lingram say "Two-step verification updated". A wrong code is
  said and the field stays; **Send the code again** asks for a new email,
  and **Discard the change** keeps the settings you had. If you close the
  dialog first, the change keeps waiting: the row says which address it is
  waiting for, and **Change…** opens straight on the code step.
- **Messages stored on this device**: whether this account's message
  database is encrypted with a key kept in your desktop's password store,
  and why not if it is not. This is read-only.
- **Blocked people**: says how many people you have blocked. `Enter` opens
  the **Blocked people** page, which lists everyone you have blocked, each
  with an **Unblock** button. People are blocked from their chat's menu; see
  [Chats, groups and channels](chats.md).

### Contacts

- **Suggest frequent contacts**: a switch. On, the people you write to most
  are put first when you search. Turning it off asks first, because Telegram
  then deletes what it has learned about them.
- **Synced contacts**: how many phone numbers your devices have imported from
  address books. **Delete…** asks first, then makes Telegram forget them;
  your contacts stay as they are. The button is there only while there are
  numbers to delete.

Your contacts themselves are on the **Contacts** tab; see
[Contacts](contacts.md).

## Data and storage

Cache, network use, auto-download, folders and stickers.

- **Storage used**: how much space Telegram's files and database take on
  this computer. **Clear cache** deletes every downloaded file, including
  today's, except one that is open at that moment. Thumbnails, profile
  pictures, stickers and wallpapers stay.
- **Network used**: how much has been received and sent. **Reset
  statistics** starts the count again.
- **Auto-download on wi-fi**, **Auto-download on mobile data** and
  **Auto-download on other connections**: switches that let Telegram
  "Download photos and small files without asking" on each kind of network.
- **Delete new messages after**: the auto-delete timer for chats you start
  from now on: **Off**, **After 1 day**, **After 1 week** or **After 1
  month**.
- **Chat folders**: your folders, with **New folder…** to create one (a
  name and at least one chat) and **Delete** on each folder. The chats in a
  deleted folder are not deleted.
- **Sticker sets**: your installed sticker sets, each with **Remove**.

## Audio

The microphone and speaker used everywhere: calls, voice messages, media
playback and sounds.

- **Microphone** ("Records voice messages and calls").
- **Speaker** ("Plays voice messages, media, sound cues and calls").

Each is a drop-down. The first choice, **System default**, follows whatever
the system is using. A device you chose that is now unplugged stays in the
list as its name followed by "not connected"; meanwhile Lingram uses the
system default, and it goes back to your device when it returns. Lingram
says the change, for example "Speaker set to" and the device's name.

A private call that is already running follows a change made here. To change
a device for the current call only, use the call window's own menus; see
[Calls](calls.md#audio-and-camera-devices).

## Calls

The camera for video calls, how video chats are joined, and the call media
engine.

- **Camera**: the camera that new video calls use, with **System default**
  first. An unplugged camera is listed as "not connected", as above.
- **Join video chats with the microphone on**: off by default, so you join
  muted. When it is on, Lingram unmutes you once the video chat is connected,
  and says so as it does when you unmute yourself. In a chat whose
  administrators mute new participants you stay muted either way.
- **Call media engine**: the version of the installed call library.

If the call library is not installed, the page shows only **Call media
unavailable** with the instruction to run the setup script and restart
Lingram; see [Troubleshooting](troubleshooting.md#calls-do-not-work).

## Devices and connections

Logged-in devices, connected websites and proxies.

- **Other devices**: every other device signed in to this account, each with
  **Log out**, and **Log out everywhere else**, which asks first.
- **Log out idle devices**: devices you have not used for this long are
  signed out: **After 1 week**, **After 1 month**, **After 3 months** or
  **After 6 months**.
- **Connected websites**: websites you logged in to with Telegram, each with
  **Disconnect**, and **Disconnect all**, which asks first.
- **Proxies**: the proxies you have added, with **Use** and **Remove** on
  each. **Add a proxy…** opens a form with **Server**, **Port**, **Type**
  (SOCKS5, HTTP or MTProto), **Username, optional**, **Password, optional**
  and **MTProto secret**, and the button **Add and use**. **Connect directly**
  with its button **Use no proxy** stops using any proxy.
- **Remove all proxies**, with its button **Remove all…**, available while
  there is a proxy to remove. It asks "Remove all proxies?" first, with
  **Cancel** as the default. Lingram then removes each proxy and says how it
  went: that all of them were removed and it connects directly, or how many
  of them were removed and, for each one that was not, its address and why.

## Appearance

Theme, time format, message text size, and where conversations open.

- **Theme**: **Follow the system**, **Light** or **Dark**.
- **Time format**: the clock message times, last-seen times and every other
  time of day are shown and read out in. A change applies at once.
  - **Follow the system** (the default): the clock you chose in your
    desktop's date and time settings, if you chose one there, and otherwise
    the one usual for your system's region format.
  - **12-hour, such as 2:05 PM**
  - **24-hour, such as 14:05**
- **Message text size**: a number that multiplies the size of the
  conversation's text, from 0.8 to 2. Use `Up` and `Down` to change it.
- **Split view: conversations in their own window**: when on, opening a chat
  opens a separate window holding only that conversation. `Tab` stays inside
  it, and `Escape` closes it and returns to the chat list. See
  [Split view](navigation.md#split-view-a-conversation-in-its-own-window).

## Language

The language Lingram is shown and spoken in.

- **Language**: a drop-down listing every language Lingram is available in,
  each under its own name: currently English and Türkçe (Turkish).
- **Restart Lingram**, with its button **Restart now**: shown only while the
  language you chose is not yet the one in use.

Until you choose a language, Lingram follows your system's language, and
uses English if your system's language is not available. Once you choose
one, your choice is used from then on.

Menus, labels and announcements use the chosen language, and Telegram is
told it too, so bots and service messages can answer in it. A change takes
effect when Lingram restarts: Lingram says, for example, "Türkçe will be used
when Lingram restarts", and the line under the drop-down says which language
is in use now and which one comes after the restart. **Restart now** closes Lingram and opens it again in the new
language; drafts are kept. During a call it refuses and says to restart after
the call.

## Accessibility and behaviour

How much is spoken, which key sends, voice message speed and read receipts.

- **Spoken announcements** ("How much the app says on its own"):
  - **Quiet, only errors and what I ask for**
  - **Important, also new messages and drafts** (the default)
  - **Verbose, also confirmations such as Copied**

  What each level lets through is described in the
  [Accessibility guide](accessibility.md#how-lingram-speaks).
- **Enter sends the message** (on by default): "When off, Enter starts a new
  line and Ctrl+Enter sends". `Shift+Enter` always starts a new line.
- **Voice message speed**: the speed every voice message starts at, from
  0.25× to 2× in steps of 0.25; normal is 1×. `Shift+Left` and `Shift+Right`
  still change the speed of the one playing.
- **Mark messages as read while reading** (on by default): "When off,
  messages stay unread until you send something".

## Keyboard shortcuts

Change the keys for search, attaching, message actions and calls.

The page lists the four shortcut categories (General, Conversation, Message
history and Calls), each with its number of shortcuts, and the button
**Reset all shortcuts**. `Enter` on a category opens its list; `Enter` on a
shortcut opens the window that captures a new key. The procedure, the keys
that are not allowed and what happens when a key is taken are in
[Keyboard shortcuts](keyboard-shortcuts.md#changing-a-shortcut).

## About

Lingram's version, and **Settings file**, which shows where Lingram's own
preferences are saved.

## Where preferences are kept

Lingram's own preferences (sound cues, the audio and camera choices,
appearance, language, announcements, the send key, voice message speed,
reading behaviour, media volume and your keyboard shortcuts) are saved in one
file shared by all your accounts:

`~/.local/share/lingram/settings.json`

If the `XDG_DATA_HOME` environment variable is set, the file is
`$XDG_DATA_HOME/lingram/settings.json` instead. Settings > About shows the
exact path. If Lingram cannot save there, About says "None: these
preferences are not saved, and last only until Lingram closes".

Telegram account settings are not in this file; they are kept by Telegram.
