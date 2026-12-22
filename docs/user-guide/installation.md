# Installation

This page explains the ways to install a released Lingram, what your system
needs for each, how to update and remove it, and where a copy you build
yourself finds its Telegram API credentials.

Released versions are published on the
[Releases page](https://github.com/whoknowsla/Lingram/releases) of the
project's GitHub repository, each with a note of what changed. Every release
is built for two kinds of processor: 64-bit Intel and AMD (x86_64), and
64-bit ARM (aarch64, which Debian and Ubuntu call arm64). Each offers the
same program, calls included, in these forms:

- **The install script**, one command that downloads Lingram, checks it,
  installs it in your home folder and adds it to your application menu. It
  offers to install the system libraries Lingram needs. Running it again
  updates Lingram. See
  [Installing with the install script](#installing-with-the-install-script).
- **The Flatpak**, which brings everything Lingram uses with it, so it needs
  no libraries from your distribution, runs on any distribution that has
  Flatpak, and updates with your other Flatpak applications. See
  [Installing the Flatpak](#installing-the-flatpak).
- **A deb package** for Debian, Ubuntu and the distributions built on them,
  and **an rpm package** for Fedora and openSUSE. See
  [Installing the deb or rpm package](#installing-the-deb-or-rpm-package).
- **The release archive**, a compressed folder to unpack anywhere you like.
  See [Installing from a release archive](#installing-from-a-release-archive).

If you are not sure, use the install script on Debian 13, Ubuntu 24.04,
Fedora, Arch Linux or openSUSE Leap 16 and newer, and the Flatpak on any
other distribution, including older releases of those.

## Installing with the install script

### What you need

- Linux on an x86_64 or aarch64 processor, with the GNU C library 2.39 or
  newer: Debian 13, Ubuntu 24.04, Fedora 40, openSUSE Leap 16, Arch Linux, or
  newer releases of them. On older distributions use the Flatpak; the
  script says so and stops before it installs anything.
- `curl`, `tar` and `sha256sum`, which nearly every distribution has.
- For installing the libraries in
  [System requirements](#system-requirements): Debian, Ubuntu, Fedora, Arch
  Linux, openSUSE or a distribution built on one of them, and `sudo`. On
  any other distribution the script says which libraries Lingram needs, and
  you install them yourself.

### Steps

1. Open a terminal and run:

   ```sh
   curl -fsSL https://github.com/whoknowsla/Lingram/releases/latest/download/install.sh | sh
   ```

2. The script says which version it is downloading, and that it checked the
   download against the release's list of checksums.
3. If libraries Lingram cannot start without are missing, it names them and
   asks **Install them now?** Press `Enter` to install them; `sudo` then asks
   for your password. It names a second, optional set, which adds payment
   pages and mini apps, Lingram's own music and video player, more media
   formats and screen sharing, and asks **Install them as well?**, which
   installs nothing unless you type `y`.
4. It says where Lingram was installed. Start Lingram from your
   application menu, where it is called **Lingram**, or run `lingram` in a
   terminal.

Lingram goes into `~/.local/lib/lingram`, with the command
`~/.local/bin/lingram`, the menu entry and the icon under `~/.local/share`.
Run as root, the script installs into `/usr/local` instead, for every user
of the computer. If `~/.local/bin` is not on your `PATH`, the script says
so; the menu entry works either way.

Everything the script and your package manager print is plain lines, with
no progress bars. If the optional packages cannot be installed, for example
because another repository's `ffmpeg` is in the way, the script says so and
installs Lingram without them.

The script never uses `sudo` without asking. When nothing can answer its
question, as when another script runs it, it stops instead, and prints the
command that would install the libraries. Add `--yes` to install the
required libraries without asking; the optional ones are then skipped.

To read the script before running it, download it first:

```sh
curl -fsSLO https://github.com/whoknowsla/Lingram/releases/latest/download/install.sh
less install.sh
sh install.sh
```

### Options

Options go after `sh -s --` when the script comes through a pipe, for
example `curl -fsSL … | sh -s -- --uninstall`, or after `sh install.sh`:

- `--prefix FOLDER` installs under another folder instead of `~/.local`.
  The script refuses a folder that every user can write to: anyone who can
  write there could put a library beside Lingram that it would load.
- `--version X` installs version X instead of the newest.
- `--yes` installs missing required libraries without asking.
- `--no-deps` neither checks nor installs libraries.
- `--uninstall` removes Lingram.
- `--flatpak` installs the Flatpak instead, as in
  [Installing the Flatpak](#installing-the-flatpak), or updates it when it
  is installed.
- `--archive FILE` installs from a release archive you already downloaded,
  checked against the `SHA256SUMS` file beside it if there is one.
- `--help` lists the options.

### Updating and removing

To update, run the same command again. When the newest version is already
installed it says so, puts back its command and menu entry if they went
missing, and changes nothing else. The new version is unpacked beside
the old one and started once before it takes the old one's place, so a
download that went wrong never leaves you without a working Lingram.

To remove Lingram, run the command with `--uninstall`, adding the same
`--prefix` if you chose one. Your accounts, messages and settings stay in
`~/.local/share/lingram` and `~/.config/lingram`; delete those folders to
remove them as well.

## Installing the Flatpak

### What you need

- Linux on an x86_64 or aarch64 processor.
- Flatpak. Many distributions have it already; on Debian and Ubuntu install
  it with `sudo apt install flatpak`, on Arch Linux with
  `sudo pacman -S flatpak`.
- An internet connection the first time: Flatpak downloads the GNOME
  runtime from Flathub, several hundred megabytes, once. Other Flatpak
  applications built on it share the same copy.

Nothing else: GTK, libadwaita, GStreamer, the web engine, the call library
and `ffmpeg` for sharing your screen on X11 are all inside.

### Steps

1. Open a terminal and install Lingram for your user:

   ```sh
   flatpak install --user --from https://whoknowsla.github.io/Lingram/lingram.flatpakref
   ```

   This adds Lingram's Flatpak repository, called `lingram`, and Flathub if
   you do not have it yet. Flatpak lists what it is about to install,
   including the GNOME runtime the first time, and asks you to confirm with
   `y`.
2. Start Lingram from your desktop's application menu, where it is called
   **Lingram**, or from the terminal:

   ```sh
   flatpak run dev.lingram.Lingram
   ```

Each release also offers the Flatpak as a single file,
`lingram-<version>-linux-<processor>.flatpak`, for a computer without the
internet access the repository needs; install it with
`flatpak install --user` followed by the file's name. A copy installed from
the file still updates from the repository.

The repository is signed. Flatpak checks every update against the key it
received when you installed Lingram, and refuses one that was not signed
with it.

### Updating and removing

Lingram updates whenever you update your Flatpak applications, from your
software centre or with:

```sh
flatpak update
```

To remove Lingram, run `flatpak uninstall --user dev.lingram.Lingram`; add
`--delete-data` to remove your accounts and settings as well. Then
`flatpak remote-delete --user lingram` removes the repository.

### How the Flatpak differs

The Flatpak runs Lingram in a sandbox, which keeps it away from your other
files. You will notice that in a few places:

- It keeps its own accounts, settings and downloads, in
  `~/.var/app/dev.lingram.Lingram`. If you have used another form of
  Lingram before, sign in again in the Flatpak; the two do not share
  accounts.
- Lingram can write only to your Downloads folder directly. A file you save
  anywhere else goes through the save dialog, which gives Lingram
  permission for that one file. Lingram still says where it was saved; on
  a desktop too old to tell it the real folder, it says the file's name and
  that it went to the folder you chose.
- Music and video play through GStreamer, because the Flatpak does not
  include libmpv.

Orca works with the Flatpak exactly as with any other copy of Lingram.

## Installing the deb or rpm package

The packages install Lingram for every user of the computer, with the
command `/usr/bin/lingram`, the menu entry and the icon, and the libraries
it needs, which your package manager installs with it. The install script
leaves a Lingram a package installed alone. Download the package
for your processor from the newest release, open a terminal in the folder
that holds it, and install it:

- Debian, Ubuntu and distributions built on them, for x86_64
  `lingram_<version>_amd64.deb` and for aarch64
  `lingram_<version>_arm64.deb`:

  ```sh
  sudo apt install ./lingram_<version>_amd64.deb
  ```

- Fedora, for x86_64 `lingram-<version>-1.x86_64.rpm` and for aarch64
  `lingram-<version>-1.aarch64.rpm`:

  ```sh
  sudo dnf install ./lingram-<version>-1.x86_64.rpm
  ```

- openSUSE Leap 16 and Tumbleweed:

  ```sh
  sudo zypper install --allow-unsigned-rpm ./lingram-<version>-1.x86_64.rpm
  ```

The packages are not signed with a key of their own: check one against the
release's checksums first, as in [Checking a download](#checking-a-download).
They need the same distributions as the install script. They recommend
the optional libraries, which `apt`, `dnf` and `zypper` install too unless
you have told them not to; the deb only suggests `ffmpeg`, so on Debian and
Ubuntu install it yourself for screen sharing.

A package does not update by itself. To update, install the newer release's
package the same way. To remove Lingram, run `sudo apt remove lingram`,
`sudo dnf remove lingram` or `sudo zypper remove lingram`. Your accounts and
settings stay in your home folder, as with the install script.

## Checking a download

Every release has a file named `SHA256SUMS` that lists the SHA-256 checksum
of each of its downloads. The install script checks its download against it
by itself. To check a file you downloaded, put `SHA256SUMS` in the same
folder and run:

```sh
sha256sum --check --ignore-missing SHA256SUMS
```

It prints the file's name followed by `OK`, or `FAILED` if the file is not
the one the release published.

Releases also carry signed records of which build, from which commit of the
source code, made each file. With GitHub's command-line tool you can check
one:

```sh
gh attestation verify lingram_<version>_amd64.deb --repo whoknowsla/Lingram
```

## System requirements

These are what the install script, the deb and rpm packages and the release
archive need, and a copy you build yourself. The Flatpak needs only Flatpak;
see [Installing the Flatpak](#installing-the-flatpak).

### Operating system and processor

- Lingram runs on Linux only.
- Releases are built for x86_64 and aarch64 processors, on Ubuntu 24.04, and
  need the GNU C library 2.39 or newer: Debian 13, Ubuntu 24.04, Fedora 40,
  openSUSE Leap 16, Arch Linux, or newer.
- Voice and video calls work on both processors. They use the call media
  library NTgCalls version 3.0.6, which every release includes.

### Libraries

Lingram needs these system libraries, at these versions or newer:

- GTK 4.14
- libadwaita 1.5
- GStreamer 1.20, with its base and good plugin sets. Voice messages are
  recorded and played through GStreamer (Opus audio in Ogg files, the
  `scaletempo` element for playback speed and the `level` element for the
  recording's waveform), and sound goes out through PulseAudio, which
  includes PipeWire's PulseAudio service, or through ALSA.
- OpenSSL 3, which Telegram's client library uses. On Arch Linux it is the
  package `openssl-3`, and on openSUSE `libopenssl3`.

The install script and the packages install these for you. To install them
yourself, use your distribution's package names:

| Distribution | Packages |
|---|---|
| Debian, Ubuntu | `libgtk-4-1 libadwaita-1-0 gstreamer1.0-plugins-base gstreamer1.0-plugins-good` |
| Fedora | `gtk4 libadwaita gstreamer1-plugins-base gstreamer1-plugins-good` |
| Arch Linux | `gtk4 libadwaita gst-plugins-base gst-plugins-good openssl-3` |
| openSUSE | `libgtk-4-1 libadwaita-1-0 gstreamer-plugins-base gstreamer-plugins-good libopenssl3` |

Four further programs and libraries are optional:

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
- `ffmpeg`, for sharing your screen in a video chat.

| Distribution | Packages |
|---|---|
| Debian, Ubuntu | `libwebkitgtk-6.0-4 libmpv2 gstreamer1.0-libav ffmpeg` |
| Fedora | `webkitgtk6.0 mpv-libs gstreamer1-plugin-libav ffmpeg-free` |
| Arch Linux | `webkitgtk-6.0 mpv gst-libav ffmpeg` |
| openSUSE | `libwebkitgtk-6_0-4 libmpv2 gstreamer-plugins-libav ffmpeg` |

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

- Calls need the NTgCalls library, `libntgcalls.so`, which every release
  includes beside the `lingram` program. Settings, Calls has a **Call media
  engine** row when the library was found, and says **Call media
  unavailable** when it was not.
- Sharing your screen in a video chat needs the `ffmpeg` program on your
  `PATH` and an X11 session. Under Wayland, or without ffmpeg, the
  **Share screen** control is not offered at all. See
  [Calls and video chats](calls.md).

## Installing from a release archive

The archive needs the libraries in [System requirements](#system-requirements)
installed on your system. The install script installs this same archive and
does the steps below for you; unpack it yourself when you want Lingram in a
folder of your choosing and nothing else changed.

### What the archive contains

Each release has one archive for each processor, named
`lingram-<version>-linux-x86_64.tar.gz` and
`lingram-<version>-linux-aarch64.tar.gz`. It unpacks into a folder of the
same name holding:

- `lingram`, the program itself;
- `libtdjson.so` and its versioned copies, Telegram's own client library,
  which Lingram uses to talk to Telegram;
- `libntgcalls.so`, the call media library;
- `share`, holding the menu entry, the icon and the description software
  centres show;
- `README.md`;
- `CHANGELOG.md`, what changed in each version;
- `LICENSE`, the GNU General Public License version 3 or later, and
  `licenses`, the call library's licence and notices.

A release copy has the project's Telegram API credentials built in, so it
needs no credential setup of your own.

### Where Lingram looks for its libraries

The `lingram` program looks for `libtdjson.so`, `libntgcalls.so` and
`libmpv.so.2` in the folder it is in, and otherwise in the system's usual
library locations. It never looks in a folder above its own. You can
therefore start it from anywhere, by its full path, and you can move the
whole folder as long as the files inside it stay together. The environment
variable `LINGRAM_NTGCALLS_LIB` names another copy of the call library to use
instead, which must be NTgCalls version 3.

### Choosing where to put it

Extract the archive into a folder that only you can write to, such as a
folder in your home folder. Do not extract it into a shared or
world-writable place such as `/tmp` or a shared network folder. Anyone who can
write to the folder that holds `lingram` can put a library there that
Lingram will load, and so run their own code inside Lingram with access to
your Telegram account.

### Steps

1. Open a terminal in the folder that holds the downloaded archive.
2. Extract it into your home folder:

   ```sh
   tar -xzf lingram-<version>-linux-x86_64.tar.gz -C ~
   ```

3. Start Lingram:

   ```sh
   ~/lingram-<version>-linux-x86_64/lingram
   ```

Replace `<version>` with the version in the archive's name, and `x86_64`
with `aarch64` on an ARM computer. The first launch is described in
[First launch and signing in](getting-started.md).

## Building from source

Building Lingram yourself takes these steps, each described in detail in the
developer documentation's
[getting started page](../developer/getting-started.md):

1. Install Rust 1.97 or newer, and the development packages for GTK,
   libadwaita and GStreamer.
2. Build TDLib, Telegram's client library, into the place the build expects.
3. Run `scripts/setup-ntgcalls.sh` from the source tree to install the call
   library for your processor, x86_64 or aarch64.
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
