# Installation

This page lists what your system needs to run Lingram, how a release archive
is laid out and where to put it, and where a copy you build yourself finds its
Telegram API credentials.

Released versions are published on the
[Releases page](https://github.com/whoknowsla/lingram/releases) of the
project's GitHub repository, each with a note of what changed. Download the
archive from the newest release, unless you want to build Lingram from source.

## System requirements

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
