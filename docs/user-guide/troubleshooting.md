# Troubleshooting

Each section below starts with what you notice, then gives the steps that
fix it. If none of them helps, [report the problem](#reporting-a-bug).

## Telegram credentials not found

**Symptoms.** A copy of Lingram you built yourself does not open a window.
Started from a terminal, it prints a message beginning "lingram: Telegram
credentials not found" and names a file.

Every Telegram application needs an API ID and API hash. A copy built from
source has none of its own, so it needs yours.

1. Register an application at <https://my.telegram.org/apps>. You get an
   `api_id` (a number) and an `api_hash`.
2. Open the file the message names. On the first run Lingram creates it
   empty, usually as `~/.config/lingram/.env`, readable only by you. It
   contains two lines:

   ```
   TELEGRAM_API_ID=
   TELEGRAM_API_HASH=
   ```

3. Put your values after the equals signs and save the file.
4. Start Lingram again.

If the message instead says that the file "exists but gave no usable api_id
and api_hash", check that both values are filled in, and that the file is a
regular file owned by you that no other user can write to (for example with
`chmod 600 ~/.config/lingram/.env`). Lingram refuses a file other people
could have changed, and says why in the terminal.

The other places Lingram accepts credentials from, and their order, are
described in
[Installation](installation.md#telegram-api-credentials-for-a-copy-you-build-yourself).

## The message database will not open

**Symptoms.** Instead of the sign-in screen or your chats, an account shows a
sentence beginning "This account's message database cannot be opened", with
the buttons **Try again** and **Set aside and sign in again**.

Each account's messages are kept in a database on this computer, encrypted
with a key that is kept in your desktop's password store (such as GNOME
Keyring or KWallet). The sentence says what went wrong:

- "its key is in your password store, which is locked. Unlock it, then try
  again": unlock your keyring, for example by entering its password when the
  desktop asks, then press **Try again**.
- "its key is kept in a password store, and none is running on this
  system. Start one, such as GNOME Keyring or KWallet, then try again": start
  your password store, then press **Try again**.
- "its key could not be read from your password store. Try again": press
  **Try again**.
- "it is encrypted, and its key is no longer in your password store", or
  "the key in your password store does not unlock it": the key is gone or
  wrong, and **Try again** cannot help.

If the database cannot be opened at all, press **Set aside and sign in
again**. Lingram renames the account's old database folder instead of
deleting it, starts the account over, and says where the old folder is, for
example "The old database is kept in" followed by the path. The folder stays
in Lingram's data folder (usually `~/.local/share/lingram/`) under a name
ending in `.set-aside`. After you sign in, your chats come back from
Telegram. Secret chats and downloaded files do not; they stay in the old
folder, which Lingram never deletes.

How the database and its key work is explained in
[Getting started](getting-started.md#the-message-database-and-your-password-store).

## Lingram says your messages are stored without encryption

**Symptoms.** Lingram says "Your messages are stored on this device without
encryption, because" followed by a reason, for example that no password store
is available. Settings > Privacy and security > **Messages stored on this
device** says the same.

Lingram still works, but anyone who can read your files can read the
account. Install and start a password store such as GNOME Keyring or
KWallet, and make sure it is unlocked when Lingram starts.

## Cannot connect to Telegram

**Symptoms.** The connection status line, between the navigation menu
button and the search box, says "Waiting for network…", "Connecting…" or
"Updating…" for a long time. It is a status line, not a `Tab` stop; Orca's
review commands can read it. Lingram also announces connection changes at
the Important and Verbose announcement levels. When it is connected, the line
is empty.

1. "Waiting for network…" means the computer has no network. Check your
   connection.
2. If you use a proxy, check it in Settings > Devices and connections >
   **Proxies**. **Use no proxy** connects directly; **Add a proxy…** adds
   one.
3. "Updating…" after a long time offline is normal: Lingram is fetching
   what it missed. Wait for it to finish.

While Lingram is not connected, it shows no desktop notifications, so that
old messages are not announced again when it reconnects. More about the
status line is in [Getting started](getting-started.md#connection-status).

## Problems signing in

**Symptoms.** The sign-in screen shows an error under the field and Lingram
says it.

- "Invalid phone number": type the number with its country code, for example
  +44.
- "Incorrect code" or "Code expired, request a new one": check the code, or
  press **Resend code**.
- "Too many attempts, please wait" and a number of seconds: wait that long
  before trying again.
- "Connection problem, please try again": see
  [Cannot connect to Telegram](#cannot-connect-to-telegram).
- "Incorrect password": this is your two-step verification password, not
  the code. If you have forgotten it, use **Forgot password?**.

Signing in with a QR code is the secondary method: on the phone number page,
choose **Sign in with QR code**, then on your phone open Telegram's Settings,
Devices, Link Desktop Device and scan it. The code is refreshed in place as
it expires. If the code cannot be drawn, Lingram says so; use **Copy sign-in
link** instead. **Use a phone number instead** returns to the phone number.

Signing in is described step by step in [Getting started](getting-started.md).

## Media does not play

**Symptoms.** A video or song does not play in Lingram. Lingram says the file
needs something GStreamer does not have, or "This app cannot play that file",
and opens it in your media player instead.

1. Install the GStreamer libav codec package, which adds the most common
   audio and video decoders: `gst-libav` on Arch Linux, `gstreamer1.0-libav`
   on Debian and Ubuntu. The message names the package for you.
2. For music and video, Lingram prefers libmpv when it is installed. If
   Lingram says "libmpv is unavailable; using GStreamer for media playback",
   install your distribution's libmpv package (its library file is
   `libmpv.so.2`). If your libmpv is somewhere unusual, start Lingram with
   the environment variable `LINGRAM_MPV_LIB` set to the library's full path.
3. Restart Lingram.

Voice messages always play through GStreamer.

## Calls do not work

**Symptoms.** Starting a call says "Calling needs libntgcalls.so", or
Settings > Calls shows **Call media unavailable**.

Calls need the NTgCalls library. Every release includes it beside the
`lingram` program, so for a release copy this means the library was removed
or another copy is found first.

1. Install the library:
   - for a release copy, install Lingram again, as in
     [Installation](installation.md), which puts the library back;
   - for a development copy built from the source folder, run
     `scripts/setup-ntgcalls.sh` in that folder. It downloads a checked
     build of the library for your processor, x86_64 or aarch64, and the
     development copy finds it there;
   - anywhere else, put `libntgcalls.so` in `/usr/local/lib`, or start
     Lingram with the environment variable `LINGRAM_NTGCALLS_LIB` set to the
     library's full path.
2. Restart Lingram. Lingram looks for the library only when it starts.
3. Open Settings > Calls. **Call media engine** now shows the library's
   version.

If the message says the library is the wrong version, for example "this
NTgCalls is version 2.2.5, and Lingram needs version 3", Lingram found an
older or newer copy first. Run the setup script again, remove the other copy,
or set `LINGRAM_NTGCALLS_LIB` to the version 3 library.

If calls start but fail, Lingram says why, for example "The call connection
failed" or "Call media could not start" with the engine's reason. Check your
network, and that your microphone works in Settings > Audio.

## Screen sharing is not offered

**Symptoms.** In a video chat there is no **Share screen** button, and
`Ctrl+Shift+S` says "Screen sharing is not available here".

Screen sharing needs all of these:

1. An X11 session. Under Wayland it is not offered. Log out and choose an
   X11 (Xorg) session at the login screen, if your desktop has one.
2. The program ffmpeg, installed and on your PATH.
3. A call library that supports screen sharing. Lingram checks this when
   it loads the library.
4. A connected video chat that allows video, and no administrator's mute on
   you.

More is in [Calls](calls.md#sharing-your-screen-in-a-video-chat).

## An audio device is shown as not connected

**Symptoms.** In Settings > Audio or Settings > Calls, your device appears as
its name followed by "not connected".

Lingram remembers the device you chose even while it is unplugged, and uses
the system default meanwhile.

- Plug the device back in. Lingram uses it again without any change in
  Settings.
- Or choose another device, or **System default**, in the drop-down.

## No desktop notifications

**Symptoms.** New messages do not show desktop notifications.

1. Lingram's notifications are shown by your desktop's notification service.
   Make sure one is running; most desktops start one by themselves.
2. Lingram does not notify you about the chat you are reading while its
   window is active, and shows nothing while it is still connecting.
3. Check Settings > Notifications and sounds: each of **Private chats**,
   **Groups** and **Channels** has its own "notifications" switch, and a
   chat can be muted from its own menu.

A notification shows the sender and the message only when "message preview"
is on for that type of chat. Otherwise it says "You have a new message".
Notifications from secret chats never show the message; they say "You have
a new secret message". This is deliberate.

## Orca says nothing

**Symptoms.** Orca is running but says nothing in Lingram, or Lingram's
window is not listed by Orca.

1. Check that Orca speaks in other applications.
2. Check that the desktop's accessibility service (AT-SPI) is installed and
   running. Most desktops start it with Orca.
3. Make sure the environment variable `GTK_A11Y` is not set to `none`. As a
   test, start Lingram from a terminal with `GTK_A11Y=atspi lingram`, which
   asks GTK to use the accessibility service.
4. If Orca reads the window but Lingram announces nothing on its own, check
   Settings > Accessibility and behaviour > **Spoken announcements**. At
   **Quiet** only errors and what you ask for are spoken.

## Collecting logs

Lingram writes its log to the terminal it was started from, on standard
error. To save it to a file:

1. Open a terminal.
2. Start Lingram with `lingram 2> lingram.log`.
3. Reproduce the problem, then close Lingram.

By default the log holds Lingram's normal messages and some detail about its
core. For more detail, start it with `RUST_LOG=debug lingram 2> lingram.log`.

TDLib, the library that talks to Telegram, keeps its own error log in
Lingram's data folder, usually `~/.local/share/lingram/tdlib.log`.

Lingram's log is designed to leave out your credentials, the content of
requests sent to Telegram and the text of announcements. Read a log before
you share it all the same, and remove anything personal.

## Reporting a bug

Report bugs and ask questions in the project's issue tracker at
<https://github.com/whoknowsla/Lingram/issues>.

Include:

- Lingram's version, from Settings > About, or printed by `lingram --version`
  in a terminal (`flatpak run dev.lingram.Lingram --version` for the
  Flatpak);
- your Linux distribution and desktop, and whether it runs X11 or Wayland;
- your Orca version, if the problem concerns speech;
- what you did, step by step, with the keys you pressed;
- what you heard or saw, and what you expected instead;
- the relevant lines of the log, if you collected one.

Never include your `.env` file or its API hash, your phone number, login
codes or passwords, the contents of your messages, or anything from Lingram's
data folder.

Do not report a security vulnerability in a public issue. Report it
privately through the repository's **Security** tab, with **Report a
vulnerability**, as the project's security policy describes.
