# State and sessions

This page describes the state Lingram keeps and the lifecycle around it: one
session per account, the store and its single writer, the events consumers
subscribe to, the account registry, how a client starts and how it ends, the
order in which the application shuts down, and what is persisted on disk.

## Sessions

Each account has one `Session` (`crates/tg-core/src/session/mod.rs`).
`Session::start` creates everything the account needs:

- a TDLib client, from `TdRuntime::global().create_client()`, with its
  update channel;
- an empty `Store` and an `EventHub`;
- `watch` channels for the authorization state, the connection state, the
  storage protection verdict and the database state;
- the bounded message cache;
- the sticky `logged_out` flag;
- the reducer task, spawned on the tg-core runtime, plus a small task that
  logs it if the reducer ever stops by panicking.

It then sends `getOption("version")`, because TDLib starts a client's
authorization state machine only when the client receives its first
request. The rest of the `impl Session` is split by subject across the files
in `crates/tg-core/src/session/` and is the only API the interface uses.

On the GTK side, `AccountManager` in `crates/tg-gtk/src/accounts.rs` holds one
live `Session` per known account. `start` brings every known account up at
launch, so background accounts stay connected and keep receiving
notifications. Only the account on screen is marked online, and only while
the window is active (`set_online`, which sets TDLib's `online` option).

## The store and its single writer

The `Store` (`crates/tg-core/src/store.rs`) is the session's mirror of what
TDLib has reported. It holds, each behind its own `RwLock`:

- chats, and reverse links from a peer user, a secret chat or a group call to
  the chats they belong to;
- users, supergroups and basic groups;
- secret chats, with their state, layer and key hash;
- chat actions (typing, recording and so on) per chat;
- the ordered chat lists (main, archive, folders), with a `have_full` flag
  each;
- a few typed options (`my_id`, message and caption length limits, the poll
  answer limit);
- files by identifier;
- one-to-one calls, group calls and group-call participants;
- the bounded queue of call signalling packets;
- notification groups and notifications, and whether TDLib's
  active-notification snapshot has arrived;
- the chat folder list.

The store does not hold message bodies, forum topics or account settings.
Message bodies are in the message cache below; topics are re-read from TDLib
by the topic list; account settings are read from TDLib on each visit.

Readers call methods such as `Store::chat`, `Store::user` or
`Store::send_rights` from any thread; each takes a read lock, clones what it
needs and releases it. Writing is possible only through `StoreWriter`, which
the reducer alone owns
([ADR-3](architecture.md#adr-3-a-single-writer-for-the-store-cheap-readers)).
When a client reaches `authorizationStateClosed`, the reducer clears the
store and the message cache (`forget_mirrors` in
`crates/tg-core/src/reducer.rs`), since the cache holds whole messages,
secret-chat bodies included.

### The documented exception

One write happens outside the reducer: when `loadChats` answers 404 for a
list, the session marks that list `have_full`, because only the requester
sees that answer (`Store::mark_list_full_readside` in
`crates/tg-core/src/session/mod.rs`, called from
`crates/tg-core/src/session/chats.rs`). The flag only ever goes from false to
true.

### The message cache

`MessageCache` in `crates/tg-core/src/reducer.rs` keeps up to 2048 messages
(`MESSAGE_CACHE_CAP`), evicting the oldest inserted first. The reducer adds
messages from live updates and patches them on edits, reactions, pinning and
poll results; the session adds the messages its history and `getMessage`
requests return (`crates/tg-core/src/session/history.rs`). Consumers read it
with `Session::cached_message` and fall back to `Session::get_message` on a
miss. An `updatePoll` updates every cached message that shows that poll,
which is how a poll's results reach every message that displays it.

## Events and subscriptions

A consumer subscribes with `Session::subscribe(filter)` and gets a
`Subscription`, whose `recv` it awaits on the GTK main loop
(`crates/tg-core/src/events.rs`). The filters are:

- `ChatList`: every chat-list change and every `ChatUpdated`;
- `Chat(id)`: one chat's history changes and `ChatUpdated`;
- `Chats(a, b)`: the same for two chats, used for a channel post and its
  discussion group;
- `File(id)`: one file's progress;
- `Calls`: one-to-one and group call state, signalling and participants;
- `Notifications`: notification changes and snapshots;
- `Topics(id)`: one forum's topic changes and its `ChatUpdated`;
- `ChatFolders`: the chat folder list;
- `All`: everything, for tests and logging.

Subscribe before you take the initial snapshot, and apply events after it
(see [the update flow](architecture.md#the-update-flow)). Dropping the
`Subscription` unsubscribes.

## Accounts

### The registry

`Registry` in `crates/tg-core/src/accounts.rs` records which accounts this
installation knows, which one is shown, and where each one's TDLib database
is. It is ported from Unigram's `LifetimeService`:

- Each account is a numbered directory under the data directory (`0`, `1`
  and so on), holding that account's TDLib database.
- `accounts.json` in the data directory lists the accounts, with a cached
  display name, user identifier and phone number for each, so the account
  menu can name them before their sessions connect. The cache is refreshed
  from `getMe` on sign-in and is never used to authorise anything.
- At most `MAX_ACCOUNTS` (4) accounts, as in Unigram; TDLib itself has no
  limit. `Registry::can_add` is the only place the cap is enforced.

Identifiers are never reused. `next_id` is one past the highest identifier
ever used and is persisted in `accounts.json`, so removing account 1 and
adding another does not hand 1 back to a different person
(`crates/tg-core/src/accounts.rs`, `next_id`). `Registry::add` creates the
owner-only directory immediately, so a slot added but not yet signed in is
not forgotten if Lingram stops before its client starts.

On load, `reconcile` brings `accounts.json` in line with the directories on
disk. A record without a directory is dropped. A numbered directory without a
record is adopted as an account nobody has signed in to yet. This is a
deliberate divergence from Unigram, which deletes such directories: a lost or
damaged registry file must never cost the user a message database. An
installation with neither gets exactly one empty slot. An unreadable
`accounts.json` is treated as empty and rebuilt from the directories.

### Start-up of a client

When a new client asks for `authorizationStateWaitTdlibParameters`, the
reducer spawns `bootstrap_client` on the tg-core runtime
(`crates/tg-core/src/reducer.rs`):

1. It sends the start-up options with `send_detached`, in Unigram's order:
   `online` false, `use_pfs` true, `notification_group_count_max` 25, then
   the language options (`language_pack_database_path`,
   `localization_target`, `language_pack_id`). They are sent, never awaited:
   TDLib parks them until the parameters arrive, and awaiting them would hang
   every account before sign-in. They must still arrive first, because TDLib
   applies queued options when it initialises.
2. It makes the account directory owner-only (`ensure_private_dir`) before
   TDLib is given it. A directory that cannot be made private is refused like
   a database that will not open.
3. It looks the database key up in the platform secret store
   (`keystore::lookup`) and sends `setTdlibParameters` with it. What happens
   next depends on the answer; see
   [database encryption key](#database-encryption-key).
4. If the database cannot be opened, the database state becomes `Refused`
   with the reason, and the task waits for the user to ask for another try
   (**Try again** on the sign-in screen) or for the client to close.

When the client reaches `authorizationStateReady`, the reducer preloads the
first 20 chats of the main list with a detached `loadChats`.

### Sign-out versus close

TDLib reports `authorizationStateClosed` for three different events: a
`logOut` finishing, a `close` finishing, and the client being destroyed at
shutdown. Reading every `Closed` as a sign-out once deleted accounts when the
application quit, because forgetting an account deletes its database.

So the reducer records the one fact that distinguishes them: when it sees
`authorizationStateLoggingOut` it sets the session's `logged_out` flag, and
the flag is never cleared (`Reducer::apply_auth`). It has to be sticky and
set by the reducer, because the authorization state is published on a `watch`
channel that keeps only the latest value, and a consumer that is not
scheduled between `LoggingOut` and `Closed` would only ever see `Closed`.

`tg_core::accounts::after_close` then weighs the facts in a `ClientClosed`:
whether the application is shutting down, whether this client is being closed
deliberately, whether the user restarted the sign-in from the phone number,
and whether the client logged out. Anything not known to be a sign-out is an
ordinary close: answering "yes" wrongly deletes a signed-in account's
database, answering "no" wrongly costs a stale row until the next start.
`closed_is_sign_out` is true only for `AfterClose::SignedOut`.

### Retiring a directory

A database is renamed or deleted only after its client has confirmed
`authorizationStateClosed`, because TDLib holds it open until then
(`crates/tg-gtk/src/accounts.rs`, `close_client`).

`Session::close` (`crates/tg-core/src/session/auth.rs`) sends `close` and
waits up to five seconds for `Closed`; the request itself is inside that time
limit, because a client closed before its parameters were sent never answers
it. It returns whether the close was confirmed. A slot whose client did not
confirm is recorded as unconfirmed and its directory is never retired; the
account is kept and given a fresh client instead.

`Registry::retire_directory` then moves the directory out of the numeric
namespace before deleting it, to a name starting with `removed-`, so
`reconcile` can never adopt it again. If the delete fails, the directory is
orphaned, logged, and deleted by `sweep_retired` at the next load. The
record is dropped only after the directory has been moved, so a failure
leaves the account, its record and its database all in place. When an
account is removed, its key is also dropped from the secret store
(`keystore::forget`).

`Registry::set_aside_directory` is the non-destructive variant, used by
**Set aside and sign in again** when a database cannot be opened. It renames
the directory to `<id>.set-aside` (then `<id>.set-aside-2` and so on) and
never deletes it: secret chats and downloaded files live only there, and the
key may still turn up.

## Application shutdown

The order matters, and nothing is detached. In `crates/tg-gtk/src/main.rs`,
`GApplication::shutdown` runs:

1. `Prefs::flush`, which writes any preference still waiting to be saved.
2. `AccountManager::shutdown` (`crates/tg-gtk/src/accounts.rs`). Its
   listeners run first, so each account shell stops native media. Then it
   starts `Session::close` for every client and waits for all of them on the
   tg-core runtime; a client that did not confirm is logged.
3. `tg_core::shutdown` (`crates/tg-core/src/session/mod.rs`), which calls
   `TdRuntime::shutdown_global` to join the TDLib receive thread (see
   [shutdown](tdlib.md#shutdown)) and then `shutdown_runtime`, which drops the
   Tokio runtime and joins its workers.

`shutdown_runtime` is irreversible, even for a runtime nothing had started;
a later `tg_core::runtime()` call logs a warning, and work spawned on it never
runs. The tests for this live in binaries of their own
(`crates/tg-core/tests/shutdown.rs` and `shutdown_before_start.rs`).

Native call engines join their worker threads when they are dropped
(`Drop for Engine` and `Drop for GroupEngine` in
`crates/tg-gtk/src/call_native.rs`), on the GTK main thread.

The reason for the strict order: C and C++ destructors tear TDLib down after
`main` returns, and any thread still inside TDLib or a media library at that
moment races them. If a language change asked for a restart, `main` calls
`restart::exec` only after all of this has finished
(`crates/tg-gtk/src/restart.rs`).

## Persistence

Lingram keeps very little of its own; TDLib's database is the message store.
Everything lives in the data directory, `$XDG_DATA_HOME/lingram` (default
`~/.local/share/lingram`, from `tg_core::config::data_dir`), which `main.rs`
makes owner-only (mode `0700`) at start-up, narrowing it if it was wider and
refusing to start if another user owns it.

### settings.json

`AppSettings` in `crates/tg-core/src/settings.rs` holds Lingram's own
preferences: sound cues, announcement verbosity, colour scheme, text size,
which key sends, whether reading marks messages read, split view, voice
playback speed, media volume, the microphone, speaker and call camera, the
shortcut overrides, auto-download choices and the interface language. Server
settings are not in it; they belong to TDLib and are read back on every visit
(`crates/tg-core/src/account.rs`).

The file is replaced atomically and durably by `persist::write_atomic`: a
sibling temporary file, created exclusively and owner-only, is written and
synced, renamed over the target, and the directory is synced
(`crates/tg-core/src/persist.rs`). `accounts.json` is written the same way.
A `settings.json` that cannot be parsed is renamed aside to
`settings.json.unreadable-<seconds>` rather than overwritten, and defaults are
used.

`crates/tg-gtk/src/prefs.rs` holds the live copy and tells listeners about
changes. `Prefs::record` persists a value without notifying anyone, for
values that change on every held key press, such as media volume.

### Private file creation

Everything Lingram creates under the data and cache directories is about one
person, so `crates/tg-core/src/private_files.rs` creates it owner-only
regardless of the umask:

- `create_dir_all` creates missing directories with mode `0700`.
- `ensure_private_dir` creates a directory or narrows an existing one to
  `0700` through a single open handle, and refuses one another user owns.
- `create_file` creates or truncates a file with mode `0600`, refusing a
  symbolic link at the path.
- `create_new_file` creates a file that did not exist (`O_EXCL`), `0600`.
- `restrict` narrows a file another library created, such as a GStreamer
  recording, to `0600` without following a link.
- `read_private` reads a configuration file only if the opened file is a
  regular file owned by the current user and not writable by others, up to
  1 MiB.

Use these, never `std::fs::create_dir_all` or `File::create`, for anything
Lingram writes.

### Database encryption key

Each account's TDLib database is encrypted with a key held in the platform
secret store (`crates/tg-core/src/keystore.rs`), reached through the `oo7`
crate over the Secret Service D-Bus interface: GNOME Keyring, KWallet, or a
portal in a sandbox. Without it, `td.binlog` would hold the MTProto
authorization key unencrypted, and reading that one file would give full
access to the account.

- The key is 32 bytes from the operating system's random source
  (`DatabaseKey::generate`), handed to TDLib base64-encoded and wiped from
  memory when dropped.
- It is filed under the attributes `application` = `lingram`, `purpose` =
  `tdlib-database` and `database` = the exact database directory string
  given to TDLib. It is keyed by directory, not by account number, because a
  registry rebuilt from disk could renumber accounts.

What `bootstrap_client` does with the lookup's answer
(`crates/tg-core/src/reducer.rs`, `open_database`):

- **A key is on record:** the database is opened with it. If TDLib answers
  that it is the wrong key, a previous run stored the key but did not finish
  encrypting, so the database is opened with the empty key and the
  encryption is redone with the same key.
- **No key on record:** the database is opened unencrypted (as every
  database created before this feature is), a new key is generated, and once
  the client reaches `authorizationStateReady` the key is stored and
  `setDatabaseEncryptionKey` re-encrypts the database in place. The wait is
  required: TDLib refuses `setDatabaseEncryptionKey` with 401 Unauthorized
  from a client that has not signed in. The key is stored before the
  request, so a crash between the two is recoverable on the next start.
- **No usable secret store:** the database is opened as it is and the
  session's storage protection becomes `Unencrypted` with the reason.

### Why the keystore runs on the tg-core runtime

`oo7` reaches D-Bus through `zbus` built with its Tokio backend, so every
task `zbus` starts internally is a Tokio spawn, which panics outside a Tokio
runtime. The GTK main loop is not one, and a panic inside
`glib::spawn_future_local` silently kills that one future. So nothing in
`keystore.rs` is a plain `async fn`: `lookup`, `remember` and `forget` run
their work on the tg-core runtime (`on_runtime`) and return a future that
only waits for the result, which any executor can await
(`crates/tg-core/src/keystore.rs`).

### When the secret store is unavailable

Nothing in the keystore fails a sign-in. When no Secret Service is running,
or it is locked and stays locked, or it cannot give the key:

- If the database is not encrypted yet, Lingram opens it unencrypted and says
  so: `StorageProtection::Unencrypted` carries the reason, the active account
  announces it once at `Urgent` (`warn_once_if_storage_is_unprotected` in
  `crates/tg-gtk/src/app.rs`), and the storage row in Settings shows it
  (`crates/tg-gtk/src/settings/privacy.rs`). It never stores the key in the
  clear while appearing encrypted.
- If the database is encrypted and its key cannot be had, the database is
  refused: the sign-in screen shows the reason in place of the connecting
  message, with **Try again** (after unlocking the store, say) and
  **Set aside and sign in again** (`crates/tg-gtk/src/auth.rs`; the reasons
  are the `chats-database-*` messages in
  `crates/tg-i18n/locales/en/summary-chats.ftl`).
