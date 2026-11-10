# Lingram

Lingram is a Telegram client for Linux, built keyboard-first and
screen-reader-first. It is designed to be used entirely with a keyboard and
the [Orca](https://orca.gnome.org/) screen reader: every control can be
reached, every control has a name, and every change the user needs to know
about is spoken. It works for sighted users too, following the desktop's
light, dark and high-contrast styles.

Lingram is written in Rust with GTK 4 and libadwaita, and talks to Telegram
through [TDLib](https://core.telegram.org/tdlib). It is in active development
(version 0.1.0); no release has been published yet.

## Features

- Messaging: send, reply, edit, forward, delete, copy and pin messages;
  Markdown formatting; drafts; reactions; polls; search within a chat;
  channel comments; bot buttons, commands and payments.
- Chats, groups and channels: archive, pin, mute and search chats; secret
  chats; blocking; creating and editing groups and channels; forum topics;
  member moderation and the recent actions log; reporting.
- Calls: private voice and video calls with verification emoji, and video
  chats with screen sharing on X11.
- Media: photos, music and video playback, voice messages with adjustable
  speed, and recording.
- Up to four Telegram accounts at once.
- Configurable keyboard shortcuts and an interface in English or Turkish.
- Each account's message database is encrypted at rest when a desktop
  password store (such as GNOME Keyring or KWallet) holds its key; Lingram
  says so when none is available.

What Lingram does not do yet is listed in the User Guide's
[Limitations](docs/user-guide/limitations.md) page.

## Getting Lingram

Lingram runs on Linux. Until a release is published, it is built from
source; building needs Rust, the GTK 4, libadwaita and GStreamer development
packages, TDLib, and Telegram API credentials of your own.

- [Installation](docs/user-guide/installation.md) describes the
  requirements, the release archive and where Lingram looks for its
  credentials.
- [Development environment](docs/developer/getting-started.md) gives the
  complete build instructions.

## Documentation

- [User Guide](docs/user-guide/introduction.md): signing in, finding your
  way around, messages, chats, media, calls and settings.
- [Keyboard shortcuts](docs/user-guide/keyboard-shortcuts.md): every key,
  and how to change them.
- [Accessibility guide](docs/user-guide/accessibility.md): using Lingram
  with Orca and the keyboard.
- [Developer Documentation](docs/developer/introduction.md): architecture,
  testing, accessibility rules and releases.

## Contributing and reporting problems

Contributions are welcome; read [CONTRIBUTING.md](CONTRIBUTING.md) first.
Report bugs and ask questions in the
[issue tracker](https://github.com/whoknowsla/Lingram/issues); the User
Guide's [Troubleshooting](docs/user-guide/troubleshooting.md) page says what
to include. Report security vulnerabilities privately, as described in
[SECURITY.md](SECURITY.md).

## License

Lingram is free software, licensed under the GNU General Public License,
version 3 or any later version. See [LICENSE](LICENSE).

The sent, received and call sound effects come from
[Unigram](https://github.com/UnigramDev/Unigram), also licensed under the
GPL version 3 ([assets/sounds/README.md](assets/sounds/README.md)). Unigram is
also the reference for much of Lingram's Telegram behaviour; no Unigram code
is used. Calls use the [NTgCalls](https://github.com/pytgcalls/ntgcalls)
library, licensed under the LGPL version 3 or later, which is installed
separately.
