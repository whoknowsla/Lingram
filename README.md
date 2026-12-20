# Lingram

Lingram is a Telegram client for Linux that is built to be used entirely
with a keyboard and a screen reader. It is developed with, and for, people
who use the [Orca](https://orca.gnome.org/) screen reader: every control can
be reached with the keyboard, every control has a name Orca reads, and every
change you need to know about is spoken. Sighted users get an ordinary GTK
application that follows the desktop's light, dark and high-contrast styles.

Lingram is written in Rust with GTK 4 and libadwaita, and talks to Telegram
through Telegram's own client library, [TDLib](https://core.telegram.org/tdlib).

## Project status

Lingram has stable releases, numbered with
[Semantic Versioning](https://semver.org/), for Linux on x86_64 and aarch64
(64-bit ARM). Each one is published on the project's GitHub
[Releases page](https://github.com/whoknowsla/Lingram/releases) as an install
script, a Flatpak, deb and rpm packages and an archive. What changed in each
version is in [CHANGELOG.md](CHANGELOG.md). Development
continues on `main`. What Lingram does not do yet is listed on the User
Guide's [Limitations](docs/user-guide/limitations.md) page.

The project's checks run in GitHub Actions on every change to `main`:
format, Clippy and the test suite; an accessibility check of the running
application's tree as Orca sees it; the documentation build; and a weekly
audit of every dependency against the RustSec advisory database. See
[CI and releases](docs/developer/ci-and-releases.md).

## What it does

- **Messages**: send, reply, edit, forward, delete, copy and pin; Markdown
  formatting; drafts; reactions; polls; search within a chat; comments on
  channel posts; bot buttons, commands, mini apps and payments.
- **Chats, groups and channels**: archive, pin, mute and search chats;
  secret chats; blocking; contacts; creating and editing groups and
  channels; forum topics; member moderation, join requests and the recent
  actions log; reporting.
- **Calls**: private voice and video calls with the verification emoji read
  out, and video chats, with screen sharing on X11.
- **Media**: photos, music and video playback, voice messages played back at
  an adjustable speed, and recording.
- **Accounts**: up to ten Telegram accounts signed in at once.
- **Your keys and language**: every command's shortcut can be changed in
  Settings, and the interface is available in English and Turkish.
- **Privacy at rest**: each account's message database is encrypted with a
  key kept in your desktop's password store (such as GNOME Keyring or
  KWallet). When no password store is available, Lingram tells you instead of
  silently storing your messages unencrypted.

## Using Lingram with Orca

Lingram is designed around a few habits that hold everywhere:

- **Tab** moves between the regions of a screen (the tab switcher, the search
  box, the chat list, the message history, the message box), and the arrow
  keys move within a region.
- **Enter** opens or activates what has focus, and **Escape** goes back one
  step: it closes a dialog, cancels a recording, leaves search, and finally
  closes the conversation and returns you to the chat list.
- The **Menu** key, or **Shift+F10**, opens the actions for the chat or
  message that has focus. Each action in the menu names its shortcut.
- **Ctrl+K** searches your chats, **Ctrl+F** searches the open conversation,
  and **Ctrl+Tab** moves between the Chats, Contacts and Settings tabs.

The [Accessibility guide](docs/user-guide/accessibility.md) explains how
Lingram and Orca work together, and
[Keyboard shortcuts](docs/user-guide/keyboard-shortcuts.md) lists every key
and how to change it.

## Installing

On Debian 13, Ubuntu 24.04, Fedora 40, openSUSE Leap 16, Arch Linux or newer,
one command installs Lingram in your home folder and adds it to your
application menu. It checks the download, and asks before it installs any
system library with `sudo`:

```sh
curl -fsSL https://github.com/whoknowsla/Lingram/releases/latest/download/install.sh | sh
```

Run it again to update. To remove Lingram, end the command with
`sh -s -- --uninstall` instead of `sh`. On any distribution with Flatpak, including older ones, install the
Flatpak, which updates with your other Flatpak applications:

```sh
flatpak install --user --from https://whoknowsla.github.io/Lingram/lingram.flatpakref
```

Each release also has deb and rpm packages and a plain archive.
[Installation](docs/user-guide/installation.md) describes every form, how to
check a download, and how to update and remove each.

## Requirements

The Flatpak needs only Linux and Flatpak; everything else is inside it. The
other forms, and a copy you build yourself, need:

- Linux on x86_64 or aarch64, with the GNU C library 2.39 or newer.
- GTK 4.14, libadwaita 1.5, GStreamer 1.20 (with its base and good plugins)
  and OpenSSL 3, or newer. The install script and the packages install
  them.
- A Secret Service password store such as GNOME Keyring or KWallet, for the
  database encryption key, and a notification server.
- Optional: WebKitGTK 6.0 for payment pages, mini apps and Instant View
  inside Lingram; libmpv 2 for its music and video player; `ffmpeg` for
  sharing your screen in a video chat.

[Installation](docs/user-guide/installation.md) gives the details, including
the package names for Debian, Ubuntu, Fedora, Arch Linux and openSUSE.

## Building from source

The complete instructions, with the package lists for Ubuntu 24.04 and Arch
Linux, are in the developer documentation's
[Getting started](docs/developer/getting-started.md) page. In short:

1. Install Rust 1.97 or newer (for example with
   [rustup](https://rustup.rs/)) and the development packages for GTK 4,
   libadwaita and GStreamer. On Ubuntu 24.04:

   ```sh
   sudo apt-get install -y --no-install-recommends \
     libgtk-4-dev libadwaita-1-dev \
     libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
     gperf cmake ninja-build zlib1g-dev libssl-dev
   ```

2. Build TDLib's JSON library into `third_party/td/tdlib-install/lib`, where
   the build looks for it:

   ```sh
   git clone https://github.com/tdlib/td.git third_party/td
   cmake -S third_party/td -B third_party/td/build -DCMAKE_BUILD_TYPE=Release
   cmake --build third_party/td/build --target tdjson -j$(nproc)
   mkdir -p third_party/td/tdlib-install/lib
   cp -P third_party/td/build/libtdjson.so* third_party/td/tdlib-install/lib/
   ```

   Releases link against one pinned TDLib commit, named by `TD_COMMIT` in
   `.github/workflows/release.yml`; check it out before running CMake to
   build exactly that.

3. For calls, install the pinned NTgCalls library, for x86_64 or aarch64.
   The script checks the download's SHA-256 before installing it:

   ```sh
   scripts/setup-ntgcalls.sh
   ```

4. Get Telegram API credentials of your own by registering an application
   at <https://my.telegram.org/apps>. No credentials are included in the
   source code.

5. Build and run:

   ```sh
   cargo run -p tg-gtk
   ```

   The first time, start Lingram from a terminal. With no credentials yet,
   it creates an empty `~/.config/lingram/.env` that only you can read,
   prints its path, and exits. Fill in the two values and start it again:

   ```sh
   TELEGRAM_API_ID=
   TELEGRAM_API_HASH=
   ```

   The other places Lingram accepts credentials from are listed under
   [Telegram API credentials](docs/user-guide/installation.md#telegram-api-credentials-for-a-copy-you-build-yourself).

Then sign in with your phone number as described in
[First launch and signing in](docs/user-guide/getting-started.md).

## Documentation

- [User Guide](docs/user-guide/introduction.md): installing, signing in,
  finding your way around, messages, chats, contacts, media, calls,
  settings and troubleshooting.
- [Developer documentation](docs/developer/introduction.md): the
  architecture, how state flows from TDLib to the screen, the accessibility
  rules every change follows, the numbered design decisions, testing, and
  CI and releases.

Both are [mdBook](https://rust-lang.github.io/mdBook/) projects;
[docs/README.md](docs/README.md) explains how to build them.

## Repository layout

| Path | What it holds |
| --- | --- |
| `crates/td-client` | The connection to TDLib: its JSON interface and the one thread that receives from it. |
| `crates/tg-core` | Sessions, the state store and every interface decision, as plain, tested Rust with no GTK. |
| `crates/tg-summary` | Every sentence Lingram shows or speaks about Telegram content. |
| `crates/tg-i18n` | The English and Turkish text catalogs. |
| `crates/tg-gtk` | The GTK 4 and libadwaita interface, and the `lingram` program. |
| `docs/` | The User Guide and the developer documentation. |
| `scripts/` | The NTgCalls installer, the accessibility check and the documentation check. |

[Repository structure](docs/developer/repository-structure.md) describes
every crate and module.

## Development

Before you send a change, run the same gates CI runs:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
scripts/check-atspi.sh            # interface changes; needs Xvfb
python3 scripts/check-docs.py     # documentation changes
python3 scripts/version.py check  # CHANGELOG.md or version changes
```

Automated checks cannot hear what Orca says. An interface change is finished
only when it has also been tried with Orca and the keyboard alone; the
[accessibility rules](docs/developer/accessibility-rules.md) and
[testing](docs/developer/testing.md) pages say what to check.

Read [CONTRIBUTING.md](CONTRIBUTING.md) before you start.

## Reporting problems

Report bugs and ask questions in the
[issue tracker](https://github.com/whoknowsla/Lingram/issues); the User
Guide's [Troubleshooting](docs/user-guide/troubleshooting.md) page says what
to include. Report security vulnerabilities privately, as described in
[SECURITY.md](SECURITY.md).

## License and credits

Lingram is free software: you can redistribute it and modify it under the
terms of the GNU General Public License, version 3 or (at your option) any
later version. See [LICENSE](LICENSE).

- The sent, received and call sound effects come from
  [Unigram](https://github.com/UnigramDev/Unigram), also licensed under the
  GPL version 3; see [assets/sounds/README.md](assets/sounds/README.md).
  Unigram is also the reference for much of Lingram's Telegram behaviour; no
  Unigram code is used.
- Calls use the [NTgCalls](https://github.com/pytgcalls/ntgcalls) library,
  licensed under the LGPL version 3 or later, which is installed separately.
- Lingram talks to Telegram through [TDLib](https://github.com/tdlib/td),
  licensed under the Boost Software License 1.0.
