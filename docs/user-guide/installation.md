# Installation

This page explains the two ways to install a released Lingram, what your
system needs for each, and where a copy you build yourself finds its
Telegram API credentials.

Released versions are published on the
[Releases page](https://github.com/whoknowsla/lingram/releases) of the
project's GitHub repository, each with a note of what changed. Each release
offers two downloads of the same program:

- **The Flatpak**, `lingram-<version>-linux-x86_64.flatpak`. It brings
  everything Lingram uses with it, calls and the web engine included, so you
  install no libraries yourself, and it runs on any distribution that has
  Flatpak. Start here unless you have a reason not to; see
  [Installing the Flatpak](#installing-the-flatpak).
- **The release archive**, `lingram-<version>-linux-x86_64.tar.gz`. It holds
  only Lingram and Telegram's client library, and uses the libraries
  installed on your system, which the next section lists. See
  [Installing from a release archive](#installing-from-a-release-archive).

## Installing the Flatpak

### What you need

- Linux on a 64-bit Intel or AMD processor (x86_64).
- Flatpak. Many distributions have it already; on Debian and Ubuntu install
  it with `sudo apt install flatpak`, on Arch Linux with
  `sudo pacman -S flatpak`.
- An internet connection the first time: Flatpak downloads the GNOME
  runtime from Flathub, several hundred megabytes, once. Other Flatpak
  applications built on it share the same copy.

Nothing else: GTK, libadwaita, GStreamer, the web engine, the call library
and `ffmpeg` for sharing your screen on X11 are all inside.

### Steps

1. Download `lingram-<version>-linux-x86_64.flatpak` from the newest release.
2. Open a terminal in the directory that holds it, and install it for your
   user:

   ```sh
   flatpak install --user lingram-<version>-linux-x86_64.flatpak
   ```

   Flatpak lists what it is about to install, including the GNOME runtime
   the first time, and asks you to confirm with `y`.
3. Start Lingram from your desktop's application menu, where it is called
   **Lingram**, or from the terminal:

   ```sh
   flatpak run dev.lingram.Lingram
   ```

To update, download the newer release's Flatpak and install it the same
way. To remove Lingram, run `flatpak uninstall --user dev.lingram.Lingram`;
add `--delete-data` to remove your accounts and settings as well.

### How the Flatpak differs

The Flatpak runs Lingram in a sandbox, which keeps it away from your other
files. You will notice that in a few places:

- It keeps its own accounts, settings and downloads, in
  `~/.var/app/dev.lingram.Lingram`. If you have used the release archive
  before, sign in again in the Flatpak; the two do not share accounts.
- Lingram can write only to your Downloads folder directly. A file you save
  anywhere else goes through the save dialog, which gives Lingram
  permission for that one file. Lingram still says where it was saved; on
  a desktop too old to tell it the real folder, it says the file's name and
  that it went to the folder you chose.
- Music and video play through GStreamer, because the Flatpak does not
  include libmpv.

Orca works with the Flatpak exactly as with any other copy of Lingram.

## System requirements

These are what the release archive, and a copy you build yourself, need.
The Flatpak needs only Flatpak; see [What you need](#what-you-need).

### Operating system and processor

- Lingram runs on Linux only.
- Release archives are built for 64-bit Intel and AMD processors (x86_64).
- Voice and video calls need x86_64 as well, because the call media library
  Lingram is set up to use, NTgCalls version 3.0.6, is a ready-made build for
  that processor. On another processor Lingram itself can be built and run,
  but calls work only if you build NTgCalls version 3 for that machine
  yourself.

### Libraries

Lingram needs these system libraries, at these versions or newer:

- GTK 4.14
- libadwaita 1.5
- GStreamer 1.20, with its base and good plugin sets. Voice messages are
  recorded and played through GStreamer (Opus audio in Ogg files, the
  `scaletempo` element for playback speed and the `level` element for the
  recording's waveform), and sound goes out through PulseAudio, which
  includes PipeWire's PulseAudio service, or through ALSA.

Release archives are built on Ubuntu 24.04, which ships GTK 4.14 and
libadwaita 1.5.

Three further libraries are optional:

- WebKitGTK 6.0, the web engine. With it, payment providers' own card forms,
  your bank's payment checks, bots' mini apps and Instant View articles open
  inside Lingram. Without it, Lingram still starts and works: those pages
  open in your web browser where that is possible, and Lingram says what is
  missing where it is not.
- libmpv, client API version 2. When it is installed, music and video play
  through it inside Lingram's own player window, which handles more formats.
  Without it, Lingram plays them with GStreamer instead, and still starts and
  works normally.
- GStreamer's libav plugin, which adds many more audio and video formats.

On Debian and Ubuntu the optional libraries come from these packages:

```sh
sudo apt install libwebkitgtk-6.0-4 libmpv2 gstreamer1.0-libav
```

On Arch Linux:

```sh
sudo pacman -S webkitgtk-6.0 mpv gst-libav
```

Lingram looks for WebKitGTK under the name `libwebkitgtk-6.0.so.4`. To use a
copy somewhere else, set `LINGRAM_WEBKIT_LIB` to its full path.

Lingram looks for libmpv under the names `libmpv.so.2` and then `libmpv.so`.
To use a copy somewhere else, set the environment variable `LINGRAM_MPV_LIB`
to its full path before starting Lingram.

### Desktop services

- **A password store** that offers the freedesktop Secret Service interface,
  such as GNOME Keyring or KWallet. Lingram encrypts each account's message
  database with a key it keeps there. Without one, Lingram still works, but
  stores your messages unencrypted and tells you so; see
  [The message database and your password store](getting-started.md#the-message-database-and-your-password-store).
- **A desktop notification server**, for notifications of new messages and
  incoming calls.

### Calls and screen sharing

- Calls need the NTgCalls library, `libntgcalls.so`. It is not part of the
  release archive; see
  [Adding call support to a release copy](#adding-call-support-to-a-release-copy).
  Settings, Calls has a **Call media engine** row when the library was found,
  and says **Call media unavailable** when it was not.
- Sharing your screen in a video chat needs the `ffmpeg` program on your
  `PATH` and an X11 session. Under Wayland, or without ffmpeg, the
  **Share screen** control is not offered at all. See
  [Calls and video chats](calls.md).

## Installing from a release archive

The archive needs the libraries in [System requirements](#system-requirements)
installed on your system.

### What the archive contains

Each release is one compressed archive named
`lingram-<version>-linux-x86_64.tar.gz`. It unpacks into a directory of the
same name holding:

- `lingram`, the program itself;
- `libtdjson.so` and its versioned copies, Telegram's own client library,
  which Lingram uses to talk to Telegram;
- `README.md`;
- `CHANGELOG.md`, what changed in each version;
- `LICENSE`, the GNU General Public License version 3 or later.

A release copy has the project's Telegram API credentials built in, so it
needs no credential setup of your own.

### Where Lingram looks for its libraries

The `lingram` program looks for `libtdjson.so`, `libntgcalls.so` and
`libmpv.so.2` in the directory it is in, and otherwise in the system's usual
library locations. It never looks in a directory above its own. You can
therefore start it from anywhere, by its full path, and you can move the whole
directory as long as the files inside it stay together.

### Choosing where to put it

Extract the archive into a directory that only you can write to, such as a
folder in your home directory. Do not extract it into a shared or
world-writable place such as `/tmp` or a shared network folder. Anyone who can
write to the directory that holds `lingram` can put a library there that
Lingram will load, and so run their own code inside Lingram with access to
your Telegram account.

### Steps

1. Open a terminal in the directory that holds the downloaded archive.
2. Extract it into your home directory:

   ```sh
   tar -xzf lingram-<version>-linux-x86_64.tar.gz -C ~
   ```

3. Start Lingram:

   ```sh
   ~/lingram-<version>-linux-x86_64/lingram
   ```

Replace `<version>` with the version in the archive's name. The first launch
is described in [First launch and signing in](getting-started.md).

### Adding call support to a release copy

Lingram is set up for NTgCalls version 3.0.6 for Linux x86_64, which comes
from the NTgCalls project's releases on GitHub. Lingram works only with
NTgCalls version 3: a library of an older or newer version is not used, and
calls are unavailable until the right one is installed. Lingram finds
`libntgcalls.so` in any of these places, checked in this order:

1. the file named by the environment variable `LINGRAM_NTGCALLS_LIB`;
2. the directory that holds the `lingram` program, and the system's usual
   library locations;
3. `/usr/local/lib`;
4. `/usr/lib`.

To put it beside the program:

1. Download
   `https://github.com/pytgcalls/ntgcalls/releases/download/v3.0.6/ntgcalls.linux-x86_64-shared_libs.zip`.
2. Check the download. Its SHA-256 checksum must be
   `b98b24d883f629d3285bfa9d46e5728759e5c346b05c904de06b2ffc9f3602b8`:

   ```sh
   sha256sum ntgcalls.linux-x86_64-shared_libs.zip
   ```

3. Unpack it and copy `lib/libntgcalls.so` from it into the directory that
   holds `lingram`.
4. Restart Lingram. Settings, Calls now has a **Call media engine** row.

## Building from source

Building Lingram yourself takes these steps, each described in detail in the
developer documentation's
[getting started page](../developer/getting-started.md):

1. Install Rust 1.97 or newer, and the development packages for GTK,
   libadwaita and GStreamer.
2. Build TDLib, Telegram's client library, into the place the build expects.
3. Run `scripts/setup-ntgcalls.sh` from the source tree to install the call
   library (x86_64 only).
4. Register your own Telegram application to get API credentials, as
   described below.
5. Build and run Lingram with Cargo.

## Telegram API credentials for a copy you build yourself

Every Telegram app identifies itself to Telegram with an application ID and
a hash. Release copies have them built in. A copy you build yourself needs a
pair of your own: register an application at <https://my.telegram.org/apps>,
which gives you an `api_id` (a number) and an `api_hash`. None are included
in the source code.

### Where Lingram looks

Lingram takes the first of these that provides both values, and nothing later
in the list can override it:

1. Values built into the program when it was compiled, from the variables
   `TELEGRAM_API_ID` and `TELEGRAM_API_HASH` in the build environment. A copy
   built this way always uses them.
2. The environment variables `TELEGRAM_API_ID` and `TELEGRAM_API_HASH` when
   Lingram starts.
3. A file called `.env`, looked for in these places in turn:
   - the file named by the environment variable `LINGRAM_ENV_FILE`;
   - `$XDG_CONFIG_HOME/lingram/.env`, which is `~/.config/lingram/.env` when
     `XDG_CONFIG_HOME` is not set;
   - `.env` in the directory that holds the `lingram` program;
   - in a debug build only, `.env` at the top of the source tree the program
     was built from.

Lingram never looks for a `.env` file in the directory you start it from, or
in any directory above it.

A `.env` file holds one value per line:

```sh
TELEGRAM_API_ID=
TELEGRAM_API_HASH=
```

Put your own values after the equals signs. An `export` in front of a line,
spaces around the equals sign, a value in quotes and a comment after a value
are all accepted. A value that is empty or only spaces counts as missing, and
`TELEGRAM_API_ID` must be a number.

### Who may own the file

Lingram reads a `.env` file only if it is a regular file that you own and
that nobody else can write to: neither its group nor other users may have
write permission. A file that fails this is ignored, and the reason is written
to the log Lingram prints in the terminal. To make a file pass, run:

```sh
chmod 600 ~/.config/lingram/.env
```

### The first run without credentials

When none of the places above gives both values, Lingram does not open a
window. Instead it:

1. creates an empty `~/.config/lingram/.env` (or the same file under
   `XDG_CONFIG_HOME`) that only you can read and write, holding the two
   variable names with nothing after them;
2. prints a message in the terminal that names that file and the address
   where you can register an application;
3. exits.

If that file already exists but still gives no usable values, the message
says so instead, and reminds you that both values must be filled in and that
the file must be one only you own and only you can write.

Because the message appears only in the terminal, start a self-built copy
from a terminal the first time, so that you hear it.

Lingram never prints or logs the credential values themselves.
