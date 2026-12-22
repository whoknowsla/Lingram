# Changelog

Every change people using Lingram can notice is recorded here, newest first.
Lingram follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html):
what counts as a major, a minor or a patch change is set out in the
developer documentation's
[Versioning](docs/developer/ci-and-releases.md#versioning) section.

Changes are listed under **Unreleased** until the next release. Each release
then has a section of its own, named by its version and date, which becomes
its release notes on GitHub.

## Unreleased

- Opening a channel or group you cannot write in no longer says so every
  time. A read-only **Message** field stands where the message box would be
  and gives the reason, so you find it when you press `Tab` to go and write.
  Lingram still speaks up when the message box goes away in a chat you have
  open.
- Opening a post's comments no longer leads to an empty conversation where
  you can neither read nor write. Lingram says
  **Comments are not allowed on this post** and you stay on the post.
- Comments that have none yet, in a discussion group you must join first, no
  longer invite you to write before you have joined.

## 1.0.0 - 2026-11-23

First stable release of Lingram, a Telegram client for Linux built to be used
entirely with a keyboard and the Orca screen reader. Every control can be
reached with the keyboard, has a name Orca reads, and every change you need
to know about is spoken.

### Added

- Messages: send, reply, edit, forward, delete, copy and pin; Markdown
  formatting; drafts; reactions; polls; search within a chat; comments on
  channel posts; selecting several messages at once; bot buttons, commands,
  mini apps and payments.
- Chats, groups and channels: archive, pin, mute and search chats; secret
  chats; blocking; contacts; creating and editing groups and channels; forum
  topics; member moderation, join requests and the recent actions log;
  reporting.
- Calls: private voice and video calls with the verification emoji read out,
  and video chats, with screen sharing on X11.
- Media: photos, music and video playback, voice messages played back at an
  adjustable speed, and recording.
- Accounts: up to ten Telegram accounts signed in at once, each staying
  connected.
- Keys and language: every command's shortcut can be changed in Settings,
  and the interface is available in English and Turkish.
- Privacy at rest: each account's message database is encrypted with a key
  kept in the desktop's password store, and Lingram says so when no password
  store is available rather than storing messages unencrypted in silence.
- `lingram --version` prints the version and `lingram --help` the options,
  without opening a window.
- Releases for Linux on x86_64 and aarch64, calls included on both. One
  command, `curl -fsSL
  https://github.com/whoknowsla/Lingram/releases/latest/download/install.sh
  | sh`, installs Lingram in the home folder with its menu entry, checks the
  download, asks before installing the system libraries it needs, and
  updates it when run again. A signed Flatpak repository installs Lingram
  with everything it needs on any distribution and updates it with the other
  Flatpak applications. Each release also has deb packages for Debian and
  Ubuntu, rpm packages for Fedora and openSUSE, a plain archive, and a
  `SHA256SUMS` file covering every download.

What Lingram does not do yet is listed on the User Guide's Limitations page,
`docs/user-guide/limitations.md`.
