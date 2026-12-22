# Security

This page describes the security controls as they are implemented: how
credentials and secrets are handled, what is logged, how data is protected on
disk, how untrusted input from other Telegram users is treated, how payments
are tokenized, how native code is guarded, and how CI protects what it
publishes. Each control names the code that implements it.

One principle runs through all of it. The primary user hears only what
Lingram tells them: a file's name, a path, which account they are in. A
warning that is not announced does not exist for them, so a missing or
silent announcement counts as a missing security control.

## Telegram API credentials

- **None in the repository.** No `api_id` or `api_hash` is committed. A pair
  committed as a source literal would be published in every revision, could
  not be rotated out of the history, and would be shared by everyone who
  clones the project; Telegram limits or bans an `api_id` it sees abused,
  which would break the application for all of them
  (`crates/tg-core/src/config.rs`, module comment). `.env.example` is empty,
  and `.gitignore` excludes `.env`, `.env.*`, `*.env` and `.envrc`.
- **Releases get them at compile time.** The release workflow passes
  `TELEGRAM_API_ID` and `TELEGRAM_API_HASH` from repository secrets to the
  one build step that needs them, and `config.rs` captures them with
  `option_env!`. A binary built this way always uses them: neither the
  environment nor `LINGRAM_ENV_FILE` can point it at another application,
  because which application a user's traffic is attributed to is the
  build's decision.
- **A fixed lookup order.** Without baked-in values, `ApiCredentials::load`
  reads the process environment, then `.env` files at fixed places only
  (see [API credentials](getting-started.md#telegram-api-credentials)). It
  never searches the working directory or its parents, where any downloaded
  archive could plant a `.env`.
- **Ownership and mode checks on the file actually read.** A `.env` is read
  only if the open file is a regular file owned by the current user and not
  writable by group or others; the check and the read go through the same
  file handle, so the file cannot be swapped in between
  (`crates/tg-core/src/private_files.rs`, `read_private` and `is_private`).
  A refused file is logged with its path and reason, never its contents, and
  a malformed value is logged by key only.
- **Never printed.** `ApiCredentials` has a `Debug` implementation that
  prints `<redacted>` for both fields and no `Display` implementation.

## Secrets in memory

- **Passwords and codes** for sign-in, two-step verification and ownership
  transfer are held in `Zeroizing` strings and sent with
  `TdHandle::send_secret`, which serialises into one wiped buffer and wipes
  every string in the request before it returns
  (`crates/td-client/src/lib.rs`; the callers are listed under
  [requests that carry secrets](tdlib.md#requests-that-carry-secrets)).
- **Card numbers and security codes** are `Zeroizing<String>` fields of
  `CardInput` and the validated card, neither of which implements `Debug`
  (`crates/tg-core/src/payment.rs`). The request bodies for the payment
  provider are built in buffers sized up front and wiped on drop, and handed
  to the HTTP client as a wiping buffer.
- **The database key** is a `Zeroizing<Vec<u8>>` and its base64 form a
  `Zeroizing<String>` (`crates/tg-core/src/keystore.rs`, `DatabaseKey`).

## Logging

- **No request payloads.** `td-client` logs a request's `@type` (and, at
  `trace`, its `@extra`), never the object; payloads can contain the API
  hash, phone numbers and passwords (`crates/td-client/src/lib.rs`, module
  comment).
- **TDLib's own log** is set up before any client exists, at verbosity 1
  (errors only), in `tdlib.log` inside the owner-only data directory; if that
  cannot be done safely it is turned off, because TDLib's default of
  verbosity 5 on standard error writes whole requests and updates
  (`init_logging` and `disable_logging`, and `crates/tg-gtk/src/main.rs`).
- **No announcement text.** Announcements carry names, previews and message
  content, and a desktop launch sends standard error to the journal, so the
  announcer logs only the class and the number of characters
  (`crates/tg-gtk/src/announcer.rs`, `emit`).
- **Credentials are never part of a log span or event** (`main.rs`, at the
  subscriber's set-up).

## Data at rest

### Owner-only files and directories

The data directory, `$XDG_DATA_HOME/lingram`, is made mode `0700` at start-up,
narrowed if it was wider, and refused if another user owns it
(`crates/tg-gtk/src/main.rs`, `ensure_private_dir`). Each account's database
directory is made owner-only before TDLib is given it, every time, because
TDLib would otherwise create it `0750` and its binlog holds the account's
authorization key (`crates/tg-core/src/reducer.rs`, `bootstrap_client`).

Everything Lingram creates goes through `crates/tg-core/src/private_files.rs`
(`0700` directories, `0600` files, no writing through a symbolic link,
narrowing through the same handle that was checked), and `accounts.json` and
`settings.json` are replaced through owner-only temporary files
(`crates/tg-core/src/persist.rs`). Voice recordings, which `filesink` creates
with the umask's mode, are written into an owner-only directory and narrowed
when finished (`crates/tg-gtk/src/voice.rs`). Use these helpers for anything
new; never `std::fs::create_dir_all` or `File::create`. See
[private file creation](state-and-sessions.md#private-file-creation).

### Database encryption

Each TDLib database is encrypted with a 32-byte key from the operating
system's random source, kept in the platform secret store through `oo7`,
keyed by the database directory (`crates/tg-core/src/keystore.rs`). Without
it the binlog would give anyone who can read one file full access to the
account. The key is stored before `setDatabaseEncryptionKey` is sent, so an
interrupted migration is recovered on the next start rather than losing the
key.

The failure modes are explicit, never silent:

- No secret store, or a locked one, with an unencrypted database: the
  database stays unencrypted, and the user is told why once, at `Urgent`, and
  in Settings. The key is never written next to the data it would protect.
- An encrypted database whose key is missing, wrong or unreadable: the
  database is refused with the reason on the sign-in screen, and the user can
  try again or set the old database aside without deleting it.

The full sequence is in
[database encryption key](state-and-sessions.md#database-encryption-key).

### Account directories

A database directory is renamed or deleted only after TDLib has confirmed
`authorizationStateClosed`, and it is moved out of the numeric namespace
before it is deleted, so it can never be adopted again; account numbers are
never reused, so a removed account's number cannot point at another
person's data (`crates/tg-core/src/accounts.rs` and
`crates/tg-gtk/src/accounts.rs`; see
[retiring a directory](state-and-sessions.md#retiring-a-directory)).

## Untrusted input

Names, titles, file names, message text, links and media all come from other
people. None of it reaches a path, a URI handler, a decoder or a spoken label
unexamined.

### File names

`document.file_name`, `video.file_name` and `audio.title` reach the API
having passed only TDLib's empty-character stripping, which leaves `/`, `..`
and NUL. `tg_core::text::sanitize_file_name` keeps the last path component
only, replaces control characters and the characters TDLib's own
`clean_filename` refuses with `_`, drops invisible formatting, and limits the
name to 255 bytes (`crates/tg-core/src/text.rs`); every proposed name goes
through it (`crates/tg-core/src/types.rs`). After a save, the whole
destination path is announced (`media-saved-as`, "Saved as { $path }").

### Opening downloaded files

Before a downloaded file is handed to the desktop, `open_externally`
(`crates/tg-gtk/src/media.rs`) checks it:

- `tg_core::launch::file_risk` classifies the name: an extension the desktop
  runs or hands to an interpreter (`.desktop`, `.sh`, `.py`, `.exe`,
  `.AppImage` and more, extended from tdesktop's `IsExecutableName`) is
  `Executable`; a local web page is `LocalWebPage`
  (`crates/tg-core/src/launch.rs`).
- If the name settles nothing, the content type the desktop would resolve,
  which may come from sniffing the bytes, is checked with
  `content_type_risk`. A file whose type cannot be read is treated as a local
  web page.
- A risky file opens only after a confirmation dialog whose default and close
  response are Cancel. Where there is no window to ask from, such as a
  playback fallback, the file is refused with an announcement instead.

### Links and URIs

`tg_core::launch::uri_policy` classifies every URI before it reaches
`gtk::UriLauncher`: `http`, `https`, `mailto` and `tel` open directly; any
other scheme needs a confirmation that names the whole URI
(`chats-uri-question`, "Open { $uri }?"); a bare host is opened as `https`,
and something that only looks like one is asked about first
(`crates/tg-core/src/launch.rs`; the call site is in
`crates/tg-gtk/src/chat_view.rs`). Payment pages are stricter:
`launch::web_url` accepts only `http` and `https` with a host and refuses
anything else outright.

### Spoken labels

A display name carrying U+202E RIGHT-TO-LEFT OVERRIDE, a bidi isolate or a
zero-width character can reorder or hide what the screen reader says, so a
sender could impersonate another user or fake the application's own words.
`tg_core::text::sanitize_spoken` removes the bidi formatting characters, the
directional marks, the zero-width and other invisible formatting characters
and the tag characters, keeping a joiner only where it joins emoji
(`crates/tg-core/src/text.rs`). It is applied to names and titles as they
become labels. Message text is deliberately not filtered in the store,
because its entities are UTF-16 offsets into exactly those code units; it is
filtered where it becomes a label, in `tg-summary`.

`tg-i18n` also turns off Fluent's Unicode isolation marks around variables,
so the catalogs do not add back what this strips
(`crates/tg-i18n/src/lib.rs`, `load`).

### Notification bodies

Some notification servers parse the body as markup, so a sender's `<a href>`
would become a link in what the screen reader reads as plain text.
`crates/tg-gtk/src/notifications.rs` works out which GLib backend will
deliver notifications; for the freedesktop backend it asks the server's
`GetCapabilities`, and escapes the body when the server advertises
`body-markup`, or when it did not answer at all
(`freedesktop_body_format` fails closed).

Previews are decided by chat kind: a secret chat, or a chat the store cannot
resolve, never shows content, only "You have a new secret message" or "You
have a new message" (`NotificationItem::permits_preview` in
`crates/tg-core/src/types.rs`).

### Pictures

The in-process photo and profile-picture viewers decode inside the one
process that holds every account and any call, and a decoder allocates for
the size a header declares: a few hundred bytes of PNG can claim 65535 by
65535 pixels. `tg_core::image::within_limits` reads the declared size of
each frame from the header and refuses anything over 50 megapixels in total,
a zero dimension, or a format it cannot measure, before anything decodes it
(`crates/tg-core/src/image.rs`; checked in `crates/tg-gtk/src/media.rs`).

### Media that points elsewhere

A received playlist or streaming manifest must not make a player fetch a
sender-chosen address outside TDLib's proxy, revealing the user's address.
libmpv runs with `access-references=no`, `load-unsafe-playlists=no`, `ytdl=no`
and FFmpeg limited to the `file`, `crypto` and `data` protocols, and a file
that redirects is refused (`crates/tg-gtk/src/mpv.rs`). GStreamer's network
demuxers (HLS, DASH, Smooth Streaming, SDP) are ranked out of autoplugging
for the whole process, which also covers GTK's private pipeline
(`crates/tg-gtk/src/voice.rs`, `refuse_network_demuxers`).

### Text the user did not write

Markdown is parsed only for text the user typed in the composer. A bot's
keyboard label or a bot command is sent exactly as it is, so a bot cannot
place a hidden link in a message sent under the user's name
(`crates/tg-core/src/session/messaging.rs`, `send_text`).

### Protected content

Copying and saving check `messageProperties.can_be_saved` at the point where
text is copied or a file saved, and a failed check counts as "not allowed"
(`crates/tg-gtk/src/chat_view.rs`).

## Payments

Card details never reach TDLib or any party but the payment provider's
tokenizer; TDLib receives only the resulting token
(`crates/tg-core/src/payment.rs`).

- **Parsed host and path validation.** TDLib checks the SmartGlocal
  tokenization address with plain string prefix and suffix tests, which an
  address with the expected suffix in its query string or fragment passes.
  `smart_glocal_endpoint` parses the URL and requires the scheme `https`, a
  host that is `smart-glocal.com` or ends in `.smart-glocal.com`, the exact
  path `/cds/v1/tokenize/card`, no explicit port and no user information.
  Stripe's endpoint is the fixed `https://api.stripe.com/v1/tokens`.
- **No redirects.** The shared HTTP client is HTTPS-only with
  `redirect::Policy::none()`: a 307 or 308 would re-send the card to an
  address the validation never saw (`http_client`).
- **The system trust store.** `reqwest` is built with
  `rustls-tls-native-roots`, so a root the distribution or an administrator
  distrusts stops being trusted when the system updates (workspace
  `Cargo.toml`).
- **No external browser for card entry.** A provider's own card form opens
  in Lingram's web window (below), never in an ordinary browser, which could
  not return the token; without a web engine it is reported as unavailable.
- **Saved cards need the temporary password.** `inputCredentialsSaved` is
  sent only after `getTemporaryPasswordState` says one is valid or
  `createTemporaryPassword` made one, the two-step password going out through
  `send_secret` in a wiped buffer.
- **What a form hands back is a token.** `payment_form_submit` carries the
  provider's token and a card title (`tg_core::web::payment_form_submit`);
  the token is held in a wiped buffer until it becomes `inputCredentialsNew`,
  and its `Debug` is redacted.

## Web pages

WebKitGTK 6.0 is opened with `dlopen` (`crates/tg-gtk/src/webkit.rs`), never
linked, and only for four purposes (`tg_core::web::WebPurpose`): a payment
provider's form, a bank's 3-D Secure page, a bot's mini app, and an Instant
View article Lingram rendered itself.

- **One ephemeral session per window.** Every view has its own
  `webkit_network_session_new_ephemeral`: no cookie, cache or storage
  outlives the window or is shared with another. TLS errors fail
  (`WEBKIT_TLS_ERRORS_POLICY_FAIL`) and no exception is offered.
- **Hardened settings.** Developer tools, file access from file pages,
  universal access, data URLs in the top frame, script-opened windows,
  script clipboard access, WebRTC, camera and microphone, encrypted media,
  hyperlink auditing, DNS prefetching and full screen are off for every
  purpose (hyperlink auditing and DNS prefetching where the running WebKit
  still has them: from 2.50 auditing is always on, which gives a page that
  runs script nothing it could not send itself); script, WebGL and media only where the purpose needs them
  (`Hardening`). Every permission request is denied, the file chooser is
  cancelled, notifications are dropped, and nothing is downloaded: a
  top-document response the engine would download is refused, and every
  download the session starts any other way (a `download` link, the
  context menu's download items) is cancelled in `download-started`,
  before it chooses a file.
- **HTTPS only.** `decide_navigation` lets a view load only `https`
  addresses, its own `about:blank`/`about:srcdoc` and `blob:` documents.
  Plain HTTP, `file:`, `data:` and unknown schemes are refused; Telegram
  links are never loaded, and in a mini app are followed only after a
  click. A navigation does not say which frame it is for, so in a payment
  page an HTTPS Telegram link the page went to by itself is acted on only
  when its response turns out to be the top document's
  (`decide_main_response`): an embedded `t.me` post cannot end a payment.
  A `tg:` link has no response, so one the page went to by itself is
  refused: a frame from another origin was seen doing exactly that.
  No second window is ever created.
- **The bridge is the top frame's alone.** `window.TelegramWebviewProxy`
  exists only in the top frame, and the message handler only in Lingram's
  own script world, reached through a relay in that world: a frame from
  another origin can neither call the handler nor touch the top document.
  Messages over 256 KiB, malformed ones and ones whose event name is not a
  short identifier are dropped (`parse_bridge`). The relay sends each
  message with the address of the document that left it and whether the
  user had just acted in the page (`parse_relay`), because the view's own
  address is already the next page's while it loads. A mini app whose
  `webAppUrl.require_same_origin` is set is heard only from a document on
  that origin, never from a non-HTTPS one, and its answers go only to a
  shown document that could have asked. A link it opens in the browser
  needs a click in the page or on one of its buttons, at most one every two
  seconds, whether it asks through the bridge (`web_app_open_link`) or
  opens a `target=_blank` link or form (`WebWindow::set_open_outside`). A
  Telegram link it asks the bridge to follow (`web_app_open_tg_link`) needs
  the same click, as a navigation to one does (invariant 182).
- **Answers are data, never script, and never a click.** An event goes
  back to the page as one JSON string literal (`receive_event_script`),
  with U+2028 and U+2029 escaped, so no string from anywhere becomes code.
  WebKit runs anything Lingram evaluates as a user gesture, so it is
  evaluated in Lingram's own script world only; the relay passes the answer
  on through a `MessageChannel`, whose task carries no activation, and the
  page's receiver runs there. A page that asks for an answer cannot use it
  to open links or claim a press (invariant 166).
- **Consent before anything reaches someone.** Opening a bot's app (once per
  bot per run), letting it message the account, sending it the phone number
  (a blocked bot is refused, never unblocked), paying from it and closing an
  app that asked to be confirmed all ask first; the clipboard, location,
  sensors, biometrics and device storage are refused with the answer the
  page waits for (`tg_core::mini_app`).
- **Instant View has no script.** The article is Lingram's own escaped HTML
  (`tg_core::instant_view`), shown with JavaScript off under a
  Content-Security-Policy that loads nothing but pictures and media, set both
  on the view and in the document. Embedded third-party HTML is never run:
  it is offered as a link.
- **The host is the identity.** The window's title and status line name the
  host the engine actually loaded, never anything the page chose. It is
  the host of the shown document's origin, so a `blob:` document is named
  by the origin that made it, and a document without one is named by none,
  never by the page before it.
- **A page cannot hold the keyboard.** From a page's second question
  (`alert`, `confirm`, `prompt`) on, the dialog offers **Stop this page's
  questions**, after which the rest are dismissed until the page loads
  again. A mini app's popups (`web_app_open_popup`) are shown one at a time,
  and from its second popup on the dialog offers **Stop this app's popups**,
  after which the rest are answered as closed, unseen, until the app is
  opened again.

## Native code

- **No unwinding into C.** Every callback NTgCalls or libmpv calls into runs
  its body inside `ffi::guard`, which catches a panic, logs it, drops the
  event and returns a fallback value (`crates/tg-gtk/src/ffi.rs`). Since Rust
  1.81 an unwind at an `extern "C"` frame aborts the process; the guard keeps
  one malformed event from ending the application in the middle of a call.
  Any new `extern "C"` callback must use it.
- **No build-machine paths in library lookups.** The workspace NTgCalls path
  is a candidate only in debug builds; a release binary tries
  `LINGRAM_NTGCALLS_LIB`, its own directory and the system paths
  (`crates/tg-gtk/src/call_native.rs`, `library_candidates`). `dlopen` runs a
  library's constructors before any symbol is checked, so a writable
  candidate path would be code execution.
- **RUNPATH `$ORIGIN` only in releases.** A release binary looks for its
  libraries in its own directory and nowhere else; a path such as
  `$ORIGIN/../..` would let whoever can write to that parent run code inside
  Lingram before `main` (`build-support/dev-rpath.rs`). The release workflow
  checks that the binary's RUNPATH is exactly `$ORIGIN` and that the shipped
  `libtdjson` carries no search path beyond it.

## Flatpak permissions

The Flatpak bundle (`packaging/flatpak/dev.lingram.Lingram.yml`) runs Lingram
in Flatpak's sandbox. TDLib, GStreamer, WebKit and NTgCalls all parse what
strangers send, and the sandbox keeps a flaw in one of them away from the
rest of the user's files. Each permission is there for one feature, with its
reason beside it in the manifest:

- `--share=network`: Telegram, through TDLib, and payment tokenisation.
- `--socket=wayland`, `--socket=fallback-x11`, `--share=ipc`: the display.
- `--socket=pulseaudio`: voice messages, sound cues and calls.
- `--device=all`: the camera for video calls, which NTgCalls opens as a V4L2
  device; Flatpak has no narrower grant for a camera.
- `--talk-name=org.freedesktop.Notifications`: Lingram sends and withdraws
  its own notifications to keep them in step with Telegram.
- `--talk-name=org.freedesktop.secrets`: the database keys. oo7 uses the
  Secret portal where the desktop has one, the Secret Service otherwise.
- `--filesystem=xdg-download`: the Downloads folder, so a file saved there
  is read out under its real path.

Not granted: the home directory or any other folder, the host's
filesystem, or any other bus name. A file saved anywhere but Downloads goes
through the file chooser portal and reaches Lingram as a document-portal
path, which Lingram resolves to the real one before reading it out, and
never reads out as it is (invariant 185). A new permission is added only
with its reason, in the manifest and here.

## CI and the supply chain

- **Actions pinned to commit SHAs.** Every action in the workflows is pinned
  to a full commit SHA with its version in a trailing comment, because a tag
  or branch can be moved by whoever controls the action's repository.
  Dependabot keeps the pins current.
- **A cooldown on updates.** Dependabot holds a fresh release back for seven
  days (`.github/dependabot.yml`), since a compromised release is usually
  found and pulled within days.
- **`cargo audit --deny warnings`** runs when dependencies change, weekly,
  and as a gate before every release. Only informational advisories with no
  fix may be ignored, each in `.cargo/audit.toml` with its reason and its
  crate, and the workflow fails once an ignored crate leaves `Cargo.lock`. A
  vulnerability is never ignored; it is fixed in `Cargo.lock`.
- **Least privilege in the release.** Workflows default to read-only
  contents. In the release, TDLib is compiled in a job with no secrets; the
  credentials exist only in the environment of one build step, after
  everything has already been compiled once without them; and the two jobs
  with `contents: write` compile nothing. `bump`, which the Run workflow
  button's publish uses to commit the version and push the tag, runs only
  `scripts/release.sh` and `version.py`, with Cargo downloading the locked
  crates and resolving metadata offline; `publish` runs nothing of the
  project's and uses the runner's own `gh` rather than a third-party action.
  `pages` holds only `pages: write`.
- **No restored caches in a release.** The release builds TDLib from the
  pinned commit every time and never restores it from the Actions cache,
  because a cache entry can be written by any job on the default branch,
  including every build script and procedural macro in `Cargo.lock`.
- **Checkouts drop their credentials** (`persist-credentials: false`), and
  every cargo command resolves with `--locked`.
- **Every form repackages, none rebuilds** (invariant 186). The deb, the
  rpm, the Flatpak and the install script carry the release archive's
  `lingram`, `libtdjson` and `libntgcalls`, compared byte for byte, so every
  check the release ran covers them. NTgCalls is pinned by checksum in
  `scripts/setup-ntgcalls.sh`, and Flathub's `.flatpakrepo`, which carries
  the key every runtime download is verified with, is pinned by SHA-256 in
  `scripts/build-flatpak.sh`.
- **A signed Flatpak repository** (invariant 187). Installed Flatpaks
  update from GitHub Pages, so the repository and every commit in it are
  signed, and Flatpak refuses an update the key did not sign. The private
  key, `FLATPAK_GPG_PRIVATE_KEY`, reaches only the signing step of a run
  that publishes; `scripts/sign-flatpak.sh` refuses a key that does not
  match `packaging/flatpak/dev.lingram.Lingram.gpg`, stops its GnuPG agent
  when it ends, and a dry run signs with a throwaway key. The test that
  starts the signed Flatpak runs in a job of its own, `check-site`, which
  never held the key. If the key is lost or leaks, make a new one with
  `scripts/setup-release-repo.sh --key-only`, commit its public half, and
  tell users to remove and re-add the `lingram` remote: Flatpak trusts only
  the key it was given.
- **Checksums and provenance.** Every file a release offers is listed in
  `SHA256SUMS`, which the install script checks before it unpacks anything
  (invariant 188); in a public repository each file also has a provenance
  attestation signed through Sigstore, which `gh attestation verify` checks.
  The deb and the rpm are not signed with a key of their own.
- **The install script asks before root** (invariant 188). It uses `sudo`
  only after the user answers on the terminal, or with `--yes`, refuses a
  prefix every user can write to and a Lingram the package manager
  installed, and never removes the user's data.

The workflows are described in detail in
[CI and releases](ci-and-releases.md).

## Reporting a vulnerability

Please do not report security problems in public issues. How to report one
privately, and what to expect afterwards, is described in the repository's
`SECURITY.md`.
