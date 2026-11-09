# Lingram

A keyboard-first, screen-reader-first Telegram client for Linux
(Rust + GTK4 + libadwaita + TDLib). Architecture and behavior are derived
from an in-depth analysis of [Unigram](https://github.com/UnigramDev/Unigram)
— its TDLib usage patterns, not its Windows implementation.

## How it looks

For a sighted reader Lingram looks like a messaging app: colour avatars with
initials, messages as bubbles on a tinted background (your own on the right,
with ticks once delivered and read), date and service pills, icon buttons
for attaching, emoji, recording, searching and calling, and a sign-in card.
It follows the desktop's light or dark style, its accent colour and its
high-contrast setting. All of it is paint: every name, role, focus stop and
key is exactly what it is without it, and the accessibility check in CI
proves the new pictures never reach the screen reader.

## Building

Requirements: Rust ≥ 1.97, GTK ≥ 4.14, libadwaita ≥ 1.5, GStreamer ≥ 1.20,
TDLib's `libtdjson`, and NTgCalls for private-call media. libmpv client API
2.x is optional but recommended for broader music/video codec support. The
media gates are currently verified with GStreamer 1.28.6 (current stable),
the 0.25 Rust bindings, and libmpv client API 2.5.

```sh
# One-time: build TDLib into the location the workspace expects
git clone https://github.com/tdlib/td.git third_party/td
cmake -S third_party/td -B third_party/td/build -DCMAKE_BUILD_TYPE=Release
cmake --build third_party/td/build --target tdjson -j$(nproc)
mkdir -p third_party/td/tdlib-install/lib
cp -P third_party/td/build/libtdjson.so* third_party/td/tdlib-install/lib/

# One-time: install the pinned Linux tgcalls/WebRTC runtime for calls
scripts/setup-ntgcalls.sh

cargo run --release -p tg-gtk
```

Alternatively point `TDJSON_LIB_DIR` at a directory containing
`libtdjson.so`.

A source build needs Telegram API credentials of your own: register an
application at <https://my.telegram.org/apps>. None ship with the project. If
none are found, the first run creates an empty `~/.config/lingram/.env`
(mode `0600`), prints its path and exits; put `TELEGRAM_API_ID` and
`TELEGRAM_API_HASH` in it (see `.env.example`). The same two variables in the
environment, a file named by `LINGRAM_ENV_FILE`, or a `.env` beside the
executable work as well, and debug builds also read the workspace root's
`.env`. A `.env` is read only if you own it and nobody else can write to it,
and it is never looked for in the working directory. Release builds bake
credentials from the build environment instead (GitHub Actions secrets).

A release tarball carries `libtdjson.so` beside the binary, and the binary
looks in its own directory first for it, for `libntgcalls.so` and for
`libmpv.so.2` — that directory and no other, never a parent of it. Extract it
somewhere only you can write to: anyone who can write to that directory can
put code into Lingram.

Phone-number sign-in is the default authentication path. The phone page also
offers **Sign in with QR code** as a secondary choice. TDLib-driven email-code
steps and two-step-password recovery are supported when Telegram requires
them; QR links are refreshed in place and remain selectable and copyable.
Every step after the phone number — the code, email, two-step password and
registration — has **Change phone number**, whose description names the
number in use, so a typo can be heard and fixed: it returns to the phone page
with the number still there to correct, and **Back without changing the
number** returns to the step you left.

Each account's message database is encrypted with a key kept in your password
store (GNOME Keyring, KWallet). If Lingram cannot open it — the store is not
running or is locked, or the key is gone — the sign-in screen says which, in
place of "Connecting to Telegram…". **Try again** opens it again, after you
unlock the store for example. **Set aside and sign in again** renames the old
database folder (to `3.set-aside`, say, next to the others in
`~/.local/share/lingram`) rather than deleting it, and starts the account
over: your chats come back from Telegram after you sign in, while secret chats
and downloaded files stay in the old folder in case its key turns up.

## Keyboard map (chat surface)

The keys below are the defaults. Those that start, search, attach, act on a
message or answer a call can be changed in **Settings > Keyboard shortcuts**
(see below); the navigation keys — arrows, Tab, Enter, Space, Escape, the
Menu key — cannot.

| Key | Context | Action |
|---|---|---|
| Ctrl+1 / Ctrl+2 | anywhere | switch to the Chats or Settings tab |
| Ctrl+F | open conversation | search messages in that conversation |
| Ctrl+F / Ctrl+K | no open conversation | focus the chat and public-username search box |
| Ctrl+K | anywhere | focus the chat and public-username search box |
| Down | search box | step into the results |
| Tab / Shift+Tab | anywhere | move between navigation menu, chat search, chat list, profile picture, chat name, call actions (in private chats), message search, history, the focused message's reactions (when present), Attach, Emoji, and composer — a list is one stop, not one per row |
| Shift+Tab | composer | focus Emoji, then Attach when available, then the last visible message; further presses reach *Search messages*, *Video call*, *Voice call*, the chat name, then *Profile picture* in a private chat |
| Enter / Space | Search messages button | open a debounced, paginated search of the current conversation; Enter on a result jumps to that message |
| Enter / Space | chat name | open Telegram profile/chat information such as username, status, phone (when visible), about text and member count |
| Enter / Space | Profile picture | open the current chat picture, or announce that no profile picture is available |
| Enter / Space | Start voice call / Start video call | call the person in the open private chat |
| Enter / Space | Navigation menu | open the menu; switch between Chats and Archived Chats, or open *Saved Messages* |
| Enter | composer | send |
| Shift/Ctrl+Enter | composer | newline |
| @ | composer, at a word boundary | list people Telegram permits mentioning here; Up/Down chooses and Tab completes without moving focus |
| / | composer, at a word boundary | list advertised bot commands; Up/Down chooses and Tab completes without moving focus |
| Up | empty composer | edit your last message |
| Escape | anywhere in a chat | unwinds one step at a time: cancel reply/edit, then jump back, then leave the history for the composer, then close the conversation |
| PageUp / PageDown | composer | focus first/last visible message |
| Ctrl+Shift+A | open conversation, when no call is ringing | open the Attach menu (photo, file, poll) |
| Ctrl+Shift+E | open conversation | open or close the composer emoji picker |
| Ctrl+Left / Ctrl+Right | emoji picker | switch to the previous/next emoji category; wrapping at the ends |
| Menu key / Shift+F10 | focused message | open the actions menu; *React* opens the message-specific emoji picker |
| Menu key / Shift+F10 | focused chat | archive/unarchive, pin/unpin, mute/unmute, mark read/unread, call, or delete the chat; *Call* opens a submenu with *Voice call* and *Video call* for a person, or the group's video chat (start, join or return) |
| Right / Enter | a submenu entry such as *Call* | open the submenu; focus lands on its title, Down reaches its items |
| Left / Escape | inside a submenu | go back to the menu it was opened from; Escape there closes the menu |
| r / e | focused message | reply / edit |
| c | focused channel post with comments | open its discussion; Escape returns to the post |
| f | focused message or selection | forward to another chat |
| Delete | focused message or selection | delete (confirmation dialog) |
| Space | focused message | select / deselect — every row becomes a check box |
| F5 | focused failed message | retry send |
| Ctrl+C | focused message or selection | copy text |
| Ctrl+S | focused media message | save the file |
| Ctrl+Enter | focused message | open its text in a read-only view for reading, selecting, and copying |
| Enter | focused media, poll, or text channel post with comments | open the media viewer/player, poll answers, or discussion |
| Enter | focused reply message | jump to the quoted original |
| Ctrl+End | history | jump to newest message |
| Alt+V | focused chat, or the open conversation | voice call the person; on a group or channel, start, join or return to its video chat |
| Alt+Shift+V | focused chat, or the open conversation | video call the person (a group's video chat has no camera here, and the key says so) |
| Ctrl+Shift+A | while a call is ringing: main, conversation or call window | answer it — this takes priority over Attach until the call is answered or declined |
| Ctrl+Shift+D | while a call is ringing: main, conversation or call window | decline it |
| Ctrl+Shift+C | while a call is active | go back to the call window |
| Ctrl+Shift+M | while a call is active: main, conversation or call window | mute or unmute the microphone |
| Ctrl+Shift+S | in the video-chat window, once the call is connected | start or stop sharing your screen |

Escape unwinds the selection first, then the reply/edit header, then the
jump-back stack, then the conversation.

### Changing a shortcut

**Settings > Keyboard shortcuts** lists four categories — General,
Conversation, Message history and Calls — each with how many shortcuts it
holds and how many you changed. Enter opens one; each row says the command,
its key, and its default when yours differs. Enter on a row opens the
editor, which says it is waiting:

- Press the new combination. It is said once; Enter saves it and returns you
  to the list.
- Press Enter before anything else to put that shortcut back to its default.
- Escape leaves it unchanged.
- A key that cannot be a shortcut is ignored without a word: a modifier on
  its own, Space, Backspace, Tab, Escape, Enter on its own, the arrow keys
  and the Menu key. Outside the message history a shortcut also needs
  Control or Alt, or a function key, so it can never take a key you type —
  and the keys a text field uses (Control A, C, V, X, Z, Y, Control Shift U)
  are refused there too. In the message history, where nothing is typed,
  plain letters are fine: that is why Reply can be `r`.
- If another command already has the combination, the editor says so before
  you confirm, and that command is left without a shortcut. A call's key may
  share a combination with an everyday one — the call's wins only while there
  is a call, as Ctrl+Shift+A answers a ringing call and attaches otherwise.
  Voice call and Video call are listed under Calls but count as everyday
  keys: they start a call, so they work whenever there is none.

**Reset all shortcuts**, below the categories, asks first and then puts
every shortcut back to its default. The menus, the button descriptions and
the history's own key description follow whatever you choose.

Lingram starts on the Chats tab with focus in the chat list. Until a chat is
chosen, the conversation page is absent: there is no empty history, composer,
or voice-message button. Closing a conversation removes that page and returns
focus to the chat list.

Message reactions come from TDLib's live per-message availability response,
not a hardcoded emoji table. Activate *React* and arrow through the picker;
Enter adds the chosen emoji, or removes it when you already chose it. Reactions
are intentionally absent from the message row's ordinary arrow-key narration.
Tab from that focused message opens a separate Reactions list, where Up/Down
reads each emoji, its count, and whether you reacted.

The composer has an **Emoji picker** button immediately after **Attach**.
Its eight categories follow Unigram: Smileys and people, Animals and nature, Food
and drink, Activity, Travel and places, Objects, Symbols, and Flags. Up/Down
reads the current category as one bounded list, Enter inserts the focused
emoji at the message caret, Ctrl+Shift+E opens the picker, Ctrl+Left/Right
switches categories and announces the new category, and Escape closes the
picker and returns to its button.

Channel posts with a linked discussion expose **Leave a comment** or the live
comment count as part of the message row. Press `c`, activate the comments
label, or choose **Open comments** from the message menu to enter the linked
group's scoped thread. History, search, replies, drafts, attachments, voice
notes, read tracking, and sends stay inside that thread; Escape returns to the
channel post. If Telegram permits commenting without membership, the composer
is immediately available. If the discussion requires membership, Lingram
offers a keyboard-focusable **Join discussion** or **Request to join
discussion** control instead.

The conversation header follows Unigram's action model: the chat name opens
server-owned profile information, and *Search messages* uses Telegram's in-chat
search cursor. The title includes the person's online/last-seen status, or a
group/channel's member and online counts. Active typing, recording, uploading,
sticker and game actions replace that status; group actions name the people
involved. The picture opens immediately with the best embedded or cached
preview, then replaces it in place as TDLib downloads the full-resolution
current photo. Download progress and cancel/retry are keyboard accessible.
Only the open chat's small photo is prefetched; Lingram does not bulk-download
profile-photo history. TDLib keeps downloaded profile photos in its cache, and
ordinary cache clearing follows Telegram/Unigram policy by excluding that file
type. Search results form one arrow-navigable list; activate *Load more
results* to fetch the next page, and activate a message to load its history
slice and focus it.

Received polls are typed content rather than attachment placeholders. Enter
on a poll opens one arrow-navigable answer list. Options expose radio-button or
check-box roles as appropriate, results include percentages and vote counts
when Telegram permits them, and Tab reaches Vote and Close. Closed polls are
read-only and quizzes identify known correct answers.

Bot invoice **Pay** buttons open a keyboard-complete checkout instead of being
reported as unsupported. The checkout names the product, every price part and
the currency; collects seller-required order or shipping information; and
supports Telegram Stars plus native Stripe and SmartGlocal card forms. Card
fields are labelled for Orca, validation problems are live status messages,
and the final review defaults to Cancel so Enter cannot charge merely because
the dialog appeared. Lingram never stores or sends raw card details to TDLib:
they go over HTTPS to Telegram's selected provider, and TDLib receives only
the resulting token. A provider that requires an embedded web form is still
reported explicitly because this build has no GTK4 web runtime to complete
its credential callback safely.

Telegram application links stay in Lingram. Activating an `@username`, a
`t.me`/`telegram.me` public-chat link, Telegram message permalink, or a `tg:`
public-chat link opens the person, group, channel, or linked message here.
Private group and channel invitations show the chat name, type, description,
member count, and whether approval is required; existing members open the chat
directly, while everyone else can Join or Request to join from the dialog.
Ordinary web links still use the desktop browser.

Desktop notifications are sourced from TDLib notification groups for every
account. Replayed startup/reconnect snapshots, stale alerts, and the chat that
is currently open in the active window are suppressed. Preview-disabled and
secret-chat notifications use privacy-safe generic text. Activating an alert
switches to its account and opens the correct conversation.

### Voice and video calls

Private chats expose *Start voice call* and *Start video call*. Incoming and
outgoing calls use a separate window containing the person's name, call type,
live status, accept/decline/end controls, microphone mute, camera toggle, and
keyboard-operable microphone, speaker and camera choices. An incoming call
requests the foreground and focuses *Accept call*; compositors that enforce
Wayland focus-stealing prevention retain final authority over focus.

TDLib carries call state and signaling, while the dynamically loaded
[NTgCalls](https://github.com/pytgcalls/ntgcalls) library supplies Telegram's
tgcalls/WebRTC media. The setup script pins its replaceable
LGPL-3.0-or-later v2.2.5 build and verifies the upstream archive checksum.
Lingram searches its local
`third_party/ntgcalls` install, system library paths, or
`LINGRAM_NTGCALLS_LIB`. Run `scripts/setup-ntgcalls.sh` if call controls report
that the runtime is unavailable. Sharing this user's own screen is offered in
a video chat, captured with `ffmpeg -f x11grab`, so it needs ffmpeg on the
`PATH` and an X11 session; the control is absent otherwise. Incoming video is
intentionally not rendered.
Call ringing and transition sounds are Unigram's original six call effects.

### Media

Photos open in a viewer, videos and GIFs in a player, music and voice
messages in an audio player with a seek slider (Left/Right seek, Space plays
and pauses, Escape closes). Documents open in the system's default
application. Anything can be written to disk with "Save as…". Files are
downloaded through TDLib on demand and verified to still exist before use.
Activating the same media again while that download is pending does not start
a second download or player; Lingram announces that the download is already
in progress.

Music and video prefer libmpv, rendered inside the GTK window with Lingram's
own keyboard- and screen-reader-friendly controls. Voice playback/recording,
device monitoring and sound cues deliberately remain on GStreamer. libmpv is
loaded at runtime (`libmpv.so.2`, then `libmpv.so`), so Lingram still starts
when it is absent and automatically retries media with GStreamer in the same
window. `LINGRAM_MPV_LIB=/path/to/libmpv.so` overrides the lookup.

Install the optional runtime and GStreamer's broader codec set with:

```sh
sudo pacman -S mpv gst-libav                    # Arch
sudo apt install libmpv2 gstreamer1.0-libav     # Debian/Ubuntu
```

If neither backend has a decoder, the player reports the missing GStreamer
plugin without reading backend diagnostics aloud and hands the file to the
system media player. Every player also has an "Open in your media player"
button.

## Settings

The second tab (Ctrl+2, or Shift+Tab twice from the search box onto the tab
list). Twelve categories; Enter opens one as its own page and its values
load from TDLib right then, because another device can change any of them.

| Category | What is in it |
|---|---|
| Account | First and last name, username, bio, phone number, log out |
| Notifications and sounds | Notifications, message preview and pinned-message alerts per chat type; the send/receive cues |
| Privacy and security | Eight privacy rules with per-person "always allow"/"never allow" exceptions, two-step verification, blocked people |
| Data and storage | Cache size and clearing, network use and reset, auto-download per network, default auto-delete timer, chat folders, sticker sets |
| Audio | The microphone and speaker used everywhere: calls, voice messages, media playback and sound cues |
| Calls | The camera new video calls use |
| Devices and connections | Signed-in devices with individual and bulk logout, idle-device timeout, connected websites, proxies (SOCKS5/HTTP/MTProto) |
| Appearance | Theme, message text size |
| Language | English or Türkçe; takes effect after Restart now |
| Accessibility and behaviour | Announcement verbosity, which key sends, mark-as-read while reading |
| Keyboard shortcuts | Every changeable key, by area; Enter on one captures a new key |
| About | Version and where the settings file lives |

Local preferences live in `~/.local/share/lingram/settings.json`: sound cues,
announcement verbosity (quiet / important / verbose), theme, message text
size, whether Enter or Ctrl+Enter sends, whether messages are marked read
while you read them, and the audio devices.

### Language

Lingram speaks English and Turkish. Until you choose, it follows the
system's locale (`LANGUAGE`, then `LC_ALL`, `LC_MESSAGES`, `LANG`) — a
Turkish system gets Turkish — and anything else gets English. Settings >
Language lists each language under its own name; the choice is saved in
`settings.json`, wins over the system's locale from then on, and takes
effect when Lingram restarts, which the page offers to do (not while a
call is in progress). Telegram is told the same language, so bots and
Telegram's own messages can answer in it.

The wording lives in `crates/tg-i18n/locales/<language>/*.ftl`; adding a
language is adding a directory there (`crates/tg-i18n/README.md`).

The audio devices are one choice for the whole app, not a call setting.
Picking a speaker sends calls, voice messages, videos and cues to it; picking
a microphone records both calls and voice messages through it. A device that
is unplugged stays on the list, marked "not connected", and playback falls
back to the system default until it returns.

## Workspace

```
crates/td-client   tdjson FFI, receive thread, @extra correlation
crates/tg-core     sessions, store/reducer, history & composer logic (headless)
crates/tg-summary  narration & preview text (single source, Orca-first)
crates/tg-gtk      GTK4/libadwaita UI
```

`IMPLEMENTATION_STATUS.md` tracks feature status and documented divergences
from the design documents.

## Accessibility regression check

The deterministic AT-SPI fixture needs no Telegram account and sends no
network requests. On a system with Xvfb, Python GI and AT-SPI installed, run:

```sh
scripts/check-atspi.sh
```

It checks required roles, names and states, one-node row narrations, list
keyboard descriptions, poll checked state, unnamed focusable controls, and a
bounded tree without injecting keyboard events. The same command runs on pull
requests in `.github/workflows/accessibility.yml`.
