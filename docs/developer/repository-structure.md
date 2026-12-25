# Repository structure

This page walks through what the repository holds: the top-level entries,
the five workspace crates and their modules, and the supporting directories.
For how the parts work together, read [the architecture](architecture.md).

## Top-level entries

The tracked files and directories at the root of the repository are:

- `Cargo.toml`: the workspace manifest. It lists the five member crates,
  the shared package metadata (version, edition, `rust-version`, licence),
  the shared dependency versions and the build profiles.
- `Cargo.lock`: the locked dependency graph. Every CI build resolves with
  `--locked`, so a release is built from exactly this file.
- `clippy.toml`: forbids `std::env::set_var` and `std::env::remove_var`
  (see [the toolchain notes](getting-started.md#rust-toolchain)).
- `.cargo/audit.toml`: the advisories `cargo audit` is told to ignore, each
  with its reason and the condition for removing it (see
  [the dependency audit](ci-and-releases.md#dependency-audit)).
- `.env.example`: the empty credentials template, with the keys
  `TELEGRAM_API_ID` and `TELEGRAM_API_HASH` and no values.
- `.gitignore`: keeps out build output (`/target`), every `.env` variant and
  `.envrc`, `/third_party/` (TDLib and NTgCalls are built or downloaded
  there), `*.log`, `/sessions/`, `/.codegraph/`, a few local debugging
  files, and internal working material such as design notes, review output
  and coding-assistant state.
- `.github/`: the CI workflows and the Dependabot configuration.
- `assets/`: the sound effects compiled into the binary.
- `build-support/`: build-script code shared by several crates.
- `crates/`: the five workspace crates.
- `docs/`: this documentation and the user guide, as two mdBook projects.
- `scripts/`: the NTgCalls installer, the accessibility check, the
  documentation check, the version tool, and the release's scripts: one
  command to release, and the archive, packages and Flatpak builds and their
  tests.
- `packaging/`: the desktop entry, the application icon and the AppStream
  metadata (`dev.lingram.Lingram.*`), the install script (`install.sh`),
  the deb and rpm templates (`deb/`, `rpm/`), and the Flatpak manifest,
  signing key and repository page in `packaging/flatpak/`.
- `CHANGELOG.md`: every user-visible change, newest first, under
  `## Unreleased` until a release gives it a dated section (see
  [versioning](ci-and-releases.md#versioning)).
- `LICENSE`: the GNU General Public License, version 3. The workspace
  licence is `GPL-3.0-or-later`.
- `README.md`: the project overview, with links into the documentation.
- `CONTRIBUTING.md`: the short contributor guide; [Contributing](contributing.md)
  is the full one.
- `SECURITY.md`: how to report a vulnerability.
- `AGENTS.md`: the repository rules for automated coding assistants.
  `CLAUDE.md` imports it, so the rules are written once.

Two directories appear only after you set up a build, and neither is
tracked: `target/` (Cargo's output) and `third_party/` (TDLib in
`third_party/td`, NTgCalls in `third_party/ntgcalls`).

## The workspace crates

The workspace has five members, listed in `Cargo.toml`. Their dependency
directions are strict:

- `td-client` depends on no other workspace crate.
- `tg-i18n` depends on no other workspace crate.
- `tg-core` depends on `td-client` and `tg-i18n`.
- `tg-summary` depends on `tg-core` and `tg-i18n`.
- `tg-gtk` depends on `tg-core`, `tg-summary` and `tg-i18n`, and builds the
  `lingram` binary.

### Which crates must build without GTK

Only `tg-gtk` depends on GTK, libadwaita or GStreamer. `td-client`,
`tg-i18n`, `tg-core` and `tg-summary` have no GTK dependency in their
`Cargo.toml` files and must stay that way: they compile and run their tests
on a machine with no display and no GTK development files, which is what
keeps the domain logic testable. Code in those crates must never touch a
widget, and nothing in `tg-gtk` may touch a widget off the GTK main thread
(`crates/tg-gtk/src/main.rs`, module comment).

No crate is published (`publish = false` in the workspace manifest).

### td-client

The binding to TDLib's JSON interface. Its manifest declares
`links = "tdjson"`, so Cargo refuses a second package that links its own
copy.

- `src/ffi.rs`: the raw declarations of `td_create_client_id`, `td_send`,
  `td_receive` and `td_execute` from `td_json_client.h`, with their safety
  contracts.
- `src/lib.rs`: the process-wide runtime. One receive thread for every
  client, `@extra` correlation of answers, per-client update channels, the
  wiped-buffer path for secret requests, TDLib log configuration, and
  shutdown. Described in [working with TDLib](tdlib.md).
- `build.rs`: links `libtdjson` (see
  [how the build finds libtdjson](getting-started.md#how-the-build-finds-libtdjson)).
- `tests/shutdown.rs`: proves the receive thread can be joined; it must stay
  the only test in its binary.

### tg-i18n

Lingram's wording in every language it ships, as Project Fluent catalogs
compiled into the binary.

- `src/lib.rs`: the `t!` macro, catalog loading, language resolution,
  English fallback and decimal formatting.
- `build.rs`: embeds every `locales/<code>/*.ftl` file and stops the build on
  a malformed tree.
- `locales/en/` and `locales/tr/`: the English and Turkish catalogs, one file
  per area of the interface.
- `tests/catalogs.rs` and `tests/wording.rs`: completeness and correctness
  checks for the catalogs.
- `README.md`: the translator's guide.

All of this is described in [localization](localization.md).

### tg-core

The headless domain layer: sessions, the store and its reducer, and every
interface decision that can be made without a widget. Its build script is
`build-support/dev-rpath.rs`. The modules, by area:

Sessions, state and persistence:

- `session/`: the per-account `Session` facade. `mod.rs` holds the
  process-wide Tokio runtime, `Session::start` and shutdown; the other files
  split the one `impl Session` by subject: `auth.rs` (sign-in and closing),
  `account_settings.rs` (server-owned settings), `bots.rs`, `calls.rs`
  (call and video-chat signalling), `chat_admin.rs`, `chats.rs` (chat list
  and row operations, searches, profiles), `files.rs` (downloads),
  `history.rs` (history paging, message properties, reactions, read state),
  `messaging.rs` (send, edit, forward, delete, drafts), `moderation.rs`,
  `report.rs`, `secret_chats.rs` and `topics.rs`.
- `reducer.rs` (private): the per-session task that applies every TDLib
  update to the store and then publishes events; also the client bootstrap.
- `store.rs`: the per-session state, with read methods for everyone and a
  `StoreWriter` only the reducer holds.
- `events.rs`: the semantic events and the subscription hub.
- `types.rs`: the hand-typed subset of TDLib objects and their decoders,
  including `parse_int64`.
- `accounts.rs`: the account registry (`accounts.json`, numbered database
  directories, `MAX_ACCOUNTS`) and the rules for reading a closed client.
- `account.rs`: typed views of account settings that TDLib owns.
- `settings.rs`: Lingram's own preferences in `settings.json`.
- `persist.rs` (private): atomic, durable replacement of `accounts.json` and
  `settings.json`.
- `private_files.rs`: creating and reading files and directories with
  owner-only permissions.
- `keystore.rs`: the database encryption key in the platform secret store.
- `config.rs`: Telegram API credentials and the data directory.

Conversation logic:

- `history.rs`: the history window, separators, sender grouping and the
  unread divider, capped at 200 messages.
- `loader.rs`: the history loading state machine.
- `composer.rs`: composer state, reply and edit headers, drafts, and
  entity-preserving splitting of long text.
- `diff.rs` (private): a character diff the composer uses to keep a
  message's formatting through an edit.
- `completion.rs` (private): what the `/` and `@` completions share.
- `commands.rs`: bot commands and `/` completion.
- `mentions.rs`: mention candidates and `@` completion.
- `links.rs`: the activatable things inside a message's text and a bio, a
  place's map, and the Telegram links TDLib resolves.
- `selection.rs`: multi-message selection.
- `interaction.rs`: what `Escape` does next, and where a conversation
  opens and closes.
- `actions.rs`: what message, chat, selection and attach menus offer.
- `permissions.rs`: who may write, attach, delete for everyone, or change
  the auto-delete timer.
- `search.rs`: chat search sections.
- `poll.rs`: poll drafting and validation.
- `playback.rs`: what a key does in a media player window.
- `waveform.rs`: the voice-note waveform format.

Chats, people and administration:

- `profile.rs`: which profile tabs exist and how shared media is filtered.
- `people.rs`: who can be added to a new group.
- `block.rs`, `secret.rs`: blocking and secret-chat decisions.
- `chat_admin.rs`: creating and editing groups and channels.
- `moderation.rs`: who may act on whom, and with which rights.
- `join_requests.rs`: who may answer requests to join, and what each
  answer came to.
- `report.rs`: the server-driven report walk.
- `topics.rs`: forum topic lists and topic permissions.
- `call.rs`, `group_call.rs`: what call controls and video-chat controls
  offer.
- `payment.rs`: invoices, card validation and provider tokenization.

Text, safety and platform:

- `text.rs`: stripping bidi and invisible characters from spoken labels,
  and sanitizing file names.
- `launch.rs`: which files and URIs may be handed to the desktop, and which
  need a confirmation first.
- `document_portal.rs`: recognising a document-portal path and turning the
  portal's answer into the real path to read out.
- `image.rs`: reading a picture's declared size before anything decodes it.
- `appearance.rs`: which of Telegram's seven colours a chat or sender uses.
- `localtime.rs`: calendar arithmetic in the process time zone, and whether
  the locale uses the 12-hour or the 24-hour clock; the only place that
  calls the C library for either.
- `shortcuts.rs`: the configurable-shortcut registry (see
  [keyboard shortcuts for developers](keyboard-shortcuts.md)).

### tg-summary

Every user-facing sentence that describes content: row narrations, chat and
message previews, durations, sizes, dates, the conversation header's status,
and every sentence that names a changeable key. Pure functions over
`tg-core` types, with no GTK and no I/O (`crates/tg-summary/src/lib.rs`,
module comment).

- `src/lib.rs`: narrations and previews (for example `chat_row_label`,
  `message_row_label`, `content_summary`, `content_details`,
  `format_duration`, `format_size`).
- `src/clock.rs`: how a time of day is written, on the 12-hour or the
  24-hour clock in force (invariant 189).
- `src/shortcuts.rs`: shortcut command and category names, and how a key
  combination is said, always built from the keymap in force.

Its build script is `build-support/dev-rpath.rs`.

### tg-gtk

The GTK 4 and libadwaita interface, and the `lingram` binary. Its build
script is `build-support/dev-rpath.rs`. The modules, by area:

Application shell and accounts:

- `main.rs`: start-up, language choice, TDLib log set-up, application
  activation and shutdown.
- `app.rs`: the main window, one surface per account, split view, and
  window-level actions.
- `accounts.rs`: one live `Session` per account, and the sign-out, removal
  and set-aside choreography.
- `auth.rs`: the sign-in screens, a pure function of TDLib's authorization
  state.
- `restart.rs`: restarting Lingram after a language change.
- `prefs.rs`: the live view of Lingram's own preferences.
- `clock.rs`: puts the 12-hour or the 24-hour clock in force, from the
  preference or the system, and tells surfaces when to redraw their times.
- `busy.rs`: "a call is running" as one shared fact.

Lists and conversations:

- `chat_list.rs`: the chat list, mirroring the store's ordered index.
- `search.rs`: chat search above the chat list.
- `chat_view.rs`: the open conversation: history, pagination, read
  tracking, composer, drafts and the history key map.
- `chat_search.rs`: search inside one conversation.
- `chat_profile.rs`: the profile window and its tabs.
- `topics.rs`: a forum's topic list.
- `forward.rs`: the forward-to chat picker.
- `attach.rs`: the Attach menu.
- `emoji.rs`: the composer's emoji picker.
- `poll.rs`: reading and voting in a poll.
- `message_text.rs`: a read-only view of one message's text.
- `secret.rs`: secret-chat key and timer surfaces.
- `report.rs`: the report dialog.
- `payment.rs`: the invoice checkout.
- `chat_create.rs`, `chat_edit.rs`: creating and editing groups and
  channels.
- `members.rs`, `member_edit.rs`, `event_log.rs`: the Members tab, the
  rights and restriction editors, and recent actions.
- `join_requests.rs`: the list of people asking to join.
- `link_open.rs`: following a link from a window that is not a
  conversation, such as a bio in the chat information window.

Media and calls:

- `media.rs`: photo, video and audio windows, saving, and opening files
  outside Lingram.
- `mpv.rs`: the optional libmpv player, loaded at run time.
- `voice.rs`: voice-message playback and recording on GStreamer.
- `audio.rs`: the application-wide microphone and speaker.
- `sounds.rs`: sound cues, embedded from `assets/sounds/`.
- `calls.rs`: the one-to-one call coordinator and call window.
- `group_calls.rs`: the video-chat coordinator and window.
- `call_native.rs`: the NTgCalls binding and its worker threads.
- `ffi.rs`: what every C callback shares, including the panic guard.

Settings:

- `settings/mod.rs`: the Settings tab and its categories.
- `settings/account.rs`, `audio.rs`, `calls.rs`, `data.rs`, `devices.rs`,
  `language.rs`, `local.rs`, `notifications.rs`, `privacy.rs`,
  `shortcuts.rs`: one file per category or group of categories.
- `settings/dialogs.rs`: the editors those pages open.

Shared widget and accessibility infrastructure:

- `announcer.rs`: the single gateway for screen-reader announcements.
- `widgets.rs`: row shapes several surfaces build identically.
- `focus.rs`: focus policy for list surfaces.
- `menu.rs`: context menus built from `tg_core::actions`.
- `keymap.rs`: turning a key press into a shortcut chord.
- `timers.rs`: restartable debounce timers.
- `notifications.rs`: desktop notifications rendered from the store.
- `document_portal.rs`: asks the document portal for a saved file's real
  path inside the Flatpak.
- `style.rs` and `style.css`: the visual design, which is paint only.
- `atspi_fixture.rs`: the deterministic accessibility fixture.
- `process_globals.rs`: test-only serialisation of process-global resources
  (compiled only for tests).

## scripts

- `scripts/setup-ntgcalls.sh`: downloads, verifies and installs the pinned
  NTgCalls build for x86_64 or aarch64 (see
  [installing NTgCalls](getting-started.md#installing-ntgcalls-for-calls)).
- `scripts/check-atspi.sh`: builds `lingram`, then runs the accessibility
  check under Xvfb and a private D-Bus session, in English and in Turkish;
  with `--flatpak APP_ID` it checks an installed Flatpak instead.
- `scripts/release.sh`: cuts a release with one command, or starts a dry
  run (see [cutting a release](ci-and-releases.md#cutting-a-release)).
- `scripts/release-latest.py`: whether a version becomes the latest release.
- `scripts/test_release_tools.py`: tests of the two Python release tools: the
  version order, `version.py check`, `bump` and `date`, and which release is
  the latest.
- `scripts/assemble-release.sh`: the release archive, from the binary, TDLib
  and NTgCalls (see [the archive](ci-and-releases.md#the-archive)).
- `scripts/build-packages.sh`: the deb and the rpm, from the archive.
- `scripts/test-packages.sh`: installs and starts the archive, the packages
  and the install script in distribution containers.
- `scripts/build-flatpak.sh`: builds the Flatpak repository and bundle from
  a release archive (see [the Flatpak](ci-and-releases.md#the-flatpak)).
- `scripts/sign-flatpak.sh`: signs the Flatpak repository and bundles and
  writes the GitHub Pages site.
- `scripts/test-flatpak-site.sh`: checks the signed repository as a user's
  Flatpak meets it.
- `scripts/test-flatpak-update.sh`: checks that an installed Flatpak
  updates from one release's repository to the next.
- `scripts/setup-release-repo.sh`: once per repository: the signing key,
  its secret, and GitHub Pages.
- `scripts/check_atspi.py`: the check itself: it launches the fixture and
  asserts its AT-SPI tree (see [testing](testing.md#the-deterministic-at-spi-fixture)).
- `scripts/check-docs.py`: the documentation's structure and links.
- `scripts/version.py`: `check` holds `Cargo.toml`, `Cargo.lock` and
  `CHANGELOG.md` to one version; `bump` raises it for a release, and `date`
  moves a raised version to the day it is tagged (see
  [versioning](ci-and-releases.md#versioning)).

## build-support

Build-script code included by path (`#[path]`), because a build script is a
crate of its own:

- `build-support/tdjson.rs`: where `libtdjson` is, for linking and for the
  development rpath.
- `build-support/dev-rpath.rs`: the build script of `tg-core`, `tg-summary`
  and `tg-gtk`. It emits the `$ORIGIN` RUNPATH for every Linux build, and the
  absolute TDLib directory only for unoptimised debug builds.

## assets

`assets/sounds/` holds the sent and received message cues and six call
effects (`voip_busy.mp3`, `voip_connecting.mp3`, `voip_end.mp3`,
`voip_failed.mp3`, `voip_incoming.mp3`, `voip_ringback.mp3`). Their origin
and GPL-3.0 licence are recorded in `assets/sounds/README.md`, and
`crates/tg-gtk/src/sounds.rs` embeds them with `include_bytes!`, so a release
needs no asset directory.

## .github

- `.github/workflows/accessibility.yml`: the AT-SPI check and the display
  tests, on pushes to `main` and on pull requests.
- `.github/workflows/checks.yml`: format, Clippy and the whole test suite,
  on pushes to `main` and on pull requests.
- `.github/workflows/audit.yml`: `cargo audit` against `Cargo.lock`.
- `.github/workflows/docs.yml`: the two mdBook builds and the documentation
  check, when `docs/` changes.
- `.github/workflows/release.yml`: the release pipeline, on `v*` tags.
- `.github/dependabot.yml`: weekly updates for GitHub Actions and Cargo.

All of them are described in [CI and releases](ci-and-releases.md).
