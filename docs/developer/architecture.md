# Architecture

This page describes how Lingram is put together: the layers and the
direction of their dependencies, the threads and how data crosses between
them, the path an update takes from TDLib to the screen, how requests are
matched to their answers, and where interface decisions are made. It ends
with the architecture decisions that code comments cite as ADR-1 to ADR-5.

## Layers

Lingram is four layers, each a crate (or two) that depends only on the
layers below it:

1. `td-client` is the binding to TDLib's JSON interface (`libtdjson`). It
   knows nothing about Telegram concepts; it moves JSON objects in and out
   and matches answers to requests.
2. `tg-core` is the domain layer. It owns one `Session` per account, the
   store each session reads from, the reducer that writes it, and every
   decision about the interface that can be made without a widget. It
   depends on `td-client` and on `tg-i18n` for the few sentences it builds
   itself, such as menu labels and refusal reasons.
3. `tg-summary` turns `tg-core` values into the sentences the interface shows
   and speaks: row narrations, previews, durations, sizes, statuses. It
   depends on `tg-core` and `tg-i18n`.
4. `tg-gtk` is the GTK 4 and libadwaita interface and the `lingram` binary.
   It depends on all of the above.

`tg-i18n` sits beside the stack: it holds the wording in every language and
depends on no other workspace crate.

The direction matters. Nothing below `tg-gtk` may depend on GTK, so the
domain logic and every sentence can be tested without a display. The GTK
layer never sees a raw TDLib update; it talks to the `Session` facade only
(`crates/tg-core/src/session/mod.rs`, module comment).

## Threads

Four kinds of thread carry the application, plus the media libraries' own:

- **The TDLib receive thread.** `td-client` starts one OS thread, named
  `td-receive`, on first use of `TdRuntime::global()`. It is the only caller
  of `td_receive` in the process, for every account's client: the tdjson
  header forbids calling `td_receive` from two threads at once
  (`crates/td-client/src/ffi.rs`). It blocks for up to half a second at a
  time, decodes each message, and routes it.
- **The tg-core Tokio runtime.** `tg-core` runs one multi-threaded Tokio
  runtime with two worker threads named `tg-core`, owned by a thread named
  `tg-core-owner` (`crates/tg-core/src/session/mod.rs`, `runtime_owner`).
  Anything that needs timers, detached spawning or a Tokio context runs
  there: the reducers, the client bootstrap, closing clients, the secret
  store and payment tokenization.
- **One reducer task per session.** `Session::start` spawns
  `reducer::run` on the tg-core runtime. It is the only code that writes
  that session's store.
- **The GTK main thread.** Every widget is created and changed here and
  nowhere else. Session events and session futures are awaited on the GLib
  main loop with `glib::spawn_future_local` (`crates/tg-gtk/src/main.rs`,
  module comment).

Native media brings its own threads. Each call engine runs its NTgCalls
commands on a dedicated worker thread (`crates/tg-gtk/src/call_native.rs`);
NTgCalls calls back from its media threads; libmpv renders and reports from
its own; GStreamer runs streaming threads. None of them touches GTK.

### How data crosses between threads

- **Receive thread to reducer.** Each client has a Tokio unbounded channel;
  the receive thread sends every update for that client's `@client_id` into
  it, and the reducer task receives them (`crates/td-client/src/lib.rs`,
  `deliver`).
- **Receive thread to a waiting request.** The answer to a request goes to a
  Tokio `oneshot` channel registered when the request was sent (see
  [requests and answers](#requests-and-answers)).
- **Reducer to everyone else.** The reducer writes the store, which is a set
  of `std::sync::RwLock` maps that any thread can read, and then publishes a
  semantic event to every matching subscriber over a Tokio unbounded channel
  (`crates/tg-core/src/events.rs`). Scalar state that only matters in its
  latest value, such as the authorization state, connection state, storage
  protection and database state, travels on `tokio::sync::watch` channels
  (`crates/tg-core/src/session/mod.rs`, `Session`).
- **tg-core to GTK.** Session methods return futures that do not depend on
  the runtime that awaits them, so the GTK main loop awaits them directly;
  work that needs Tokio is spawned onto the tg-core runtime and only its
  result is awaited on the GTK side (`Session::close` and the keystore
  functions follow this contract).
- **Native media to GTK.** Engine callbacks copy their payload and send it
  over a standard-library channel; the call coordinators drain that channel
  from a GTK timer (`crates/tg-gtk/src/calls.rs` and
  `crates/tg-gtk/src/group_calls.rs`, `poll_native`).

## The update flow

Every change Telegram reports reaches the screen by the same path:

```text
 libtdjson
    |  td_receive (one call site, one thread)
    v
 td-receive thread ---- answer with @extra ----> oneshot -> awaiting request
    |
    |  update with @client_id
    v
 per-client unbounded channel
    |
    v
 reducer task (one per session, on the tg-core runtime)
    |  1. write the Store (StoreWriter)
    |  2. publish an ID-only SemanticEvent
    v
 EventHub: filter per subscriber, unbounded channel each
    |
    v
 consumer (chat list, conversation, call window, notifications)
    |  re-reads the Store, then updates widgets on the GTK main thread
    v
 screen and screen reader
```

Read from the top. TDLib hands the receive thread one JSON object at a time.
If it carries `@extra`, it is an answer to a request and goes straight to the
code awaiting that request. Otherwise it is an update for the client named by
its `@client_id`, and it is queued on that client's channel. A message with
neither is logged by its `@type` and dropped, because guessing a recipient
would hand it to the wrong account.

The session's reducer takes updates off its channel one at a time and
applies each with `Reducer::apply` (`crates/tg-core/src/reducer.rs`). For
each one it first writes the store, and only then publishes an event. The
event carries identifiers and the kind of change, never the TDLib payload:
`ChatListChanged`, `HistoryChanged`, `ChatUpdated`, `FileUpdated`,
`CallUpdated`, `CallSignalingData`, `GroupCallUpdated`,
`GroupCallParticipantsChanged`, `NotificationChanged`,
`NotificationsSynchronized`, `TopicUpdated` and `ChatFoldersChanged`
(`crates/tg-core/src/events.rs`). Where TDLib names something other than a
chat, such as a secret chat or a group call, the reducer resolves the chat
first and publishes events about the chat, so consumers keyed by chat see
them.

The event hub filters each event against every subscriber's `EventFilter`
before sending it. A chat-list surface subscribes with `ChatList`, an open
conversation with `Chat(id)` (or `Chats(a, b)` for a channel post and its
discussion group), a media viewer with `File(id)`, call windows with
`Calls`, and so on. Delivery is unbounded and lossless, with one deliberate
exception: `FileUpdated`, `CallSignalingData` and
`GroupCallParticipantsChanged` are coalesced per subscriber, so while one of
these for a given identifier is still unread, another for the same
identifier is not queued behind it. Each of them only says "re-read the
store", and the one already waiting will. History and notification events
are never coalesced, because they carry what changed.

The consumer, running on the GTK main thread, receives the event and reads
the current state back from the store, or from the session's bounded message
cache for message bodies, and updates its widgets.

Two ordering rules hold this together:

- **Never publish before writing.** The reducer writes the store and then
  publishes, so any consumer that reads after receiving an event sees at
  least the state the event describes. This is Unigram's "cache consistent
  before events fire" rule (`ClientService.OnResult`), without running
  subscriber code on the receive thread (`crates/tg-core/src/reducer.rs`,
  module comment).
- **Subscribe before taking the snapshot.** A surface subscribes first and
  then loads its initial state; events that arrive during the load queue up
  and are applied afterwards, so nothing can fall between the snapshot and
  the first event. The chat list (`crates/tg-gtk/src/chat_list.rs`) and the
  conversation (`crates/tg-gtk/src/chat_view.rs`, "Event subscription BEFORE
  the initial load") both follow it.

A consumer that drops its `Subscription` unsubscribes; the hub prunes closed
subscribers when it next publishes.

## Requests and answers

A request is a JSON object built at the call site with `serde_json::json!`
and sent with `TdHandle::send_raw` (or `send_secret`, or `send_detached`).
`td-client` stamps it with an `@extra` value taken from a process-wide
counter, records where the answer should go, and passes it to `td_send`
(`crates/td-client/src/lib.rs`, `dispatch`). When TDLib answers, it echoes
the same `@extra`; the receive thread looks it up, removes `@extra` from the
answer, and completes the waiting `oneshot`. An answer whose `@type` is
`error` becomes `TdError::Api` with TDLib's code and message.

`@extra` is managed entirely by `td-client`; callers must not set it. This is
TDLib's stock correlation mechanism. Unigram uses an out-of-band request
identifier that only exists in a modified tdjson, and that must not be
reproduced (`crates/td-client/src/ffi.rs`, module comment).

Details, including detached requests and shutdown, are in
[working with TDLib](tdlib.md).

## Where interface decisions live

The GTK layer builds widgets and wires events; it does not decide what an
interface should do. Those decisions are pure functions in `tg-core`, with
unit tests next to them, so they can be read, tested and changed without a
display:

- `crates/tg-core/src/interaction.rs`: what `Escape` does next
  (`resolve_escape`), where a conversation opens and closes in single or
  split view (`ConversationHost`, `open_conversation`,
  `close_conversation`), and where focus returns after the emoji picker.
- `crates/tg-core/src/actions.rs`: what the message, chat, selection and
  attach menus offer, driven entirely by TDLib's `messageProperties` and the
  chat's rights, with the same definitions supplying the accelerators.
- `crates/tg-core/src/permissions.rs`: who may write in a chat
  (`send_rights`), attach what (`attach_rights`), delete for everyone
  (`delete_offers_revoke`) or change the auto-delete timer.
- `crates/tg-core/src/selection.rs`: multi-message selection state.
- `crates/tg-core/src/search.rs`: chat search sections and query
  normalisation.
- `crates/tg-core/src/loader.rs`: which history page to request next, and
  when an edge of the history has really been reached.
- `crates/tg-core/src/history.rs`: the history window: date separators,
  900-second sender grouping, the unread divider and the 200-message cap.
- `crates/tg-core/src/composer.rs`: composer state, reply and edit headers,
  drafts, and splitting long formatted text without breaking entities.
- Others in the same style: `call.rs` and `group_call.rs` (call controls),
  `profile.rs` (profile tabs), `moderation.rs`, `chat_admin.rs`,
  `topics.rs`, `report.rs`, `block.rs`, `secret.rs`, `people.rs`,
  `playback.rs` (player keys) and `shortcuts.rs` (the shortcut registry).

The words those decisions turn into are `tg-summary`'s. A widget asks
`tg-summary` for its label or narration and `tg-core` for what it may do;
it composes neither itself.

## Architecture decisions

Code comments refer to five architecture decisions by number. Each
subsection below says what the decision is and how the code implements it
today.

### ADR-1: Stock tdjson with hand-typed domain types

Lingram talks to TDLib through the stock tdjson C interface and correlates
answers with the stock `@extra` field (`crates/td-client/src/lib.rs`,
`dispatch`, "ADR-1 correlation"). It does not use a third-party Rust binding
crate, and it does not generate types from TDLib's schema.

Requests are written as JSON at the call site, and answers and updates are
decoded by hand-written, tolerant parsers over `serde_json::Value` in
`crates/tg-core/src/types.rs` ("ADR-1 option 2" in its module comment). Only
the subset of TDLib objects the client uses is modelled. Unknown
constructors degrade to explicit `Unsupported` or `Other` variants instead of
failing the update stream, and `int64` fields, which TDLib sends as JSON
strings, are decoded with `parse_int64`. `td-client` also offers a typed
path (the `TdFunction` trait and `TdHandle::send`), but nothing implements
it today; every request goes through `send_raw`, `send_secret` or
`send_detached`.

The consequence is a small surface fully under the project's control, at
the price that a misspelt field name is not caught by the compiler: always
check a new request against TDLib's schema (see
[the schema](tdlib.md#the-schema-is-the-authority)).

### ADR-2: One reducer per session, ID-only events, consumers re-read

TDLib updates are applied by one reducer task per session, which writes the
store and then publishes semantic invalidation events; consumers re-read the
store rather than receiving payloads (`crates/tg-core/src/reducer.rs` and
`crates/tg-core/src/events.rs`, module comments). Raw updates are never
broadcast, so no consumer depends on TDLib's update shapes and no consumer
can miss an update because it fell behind: delivery is lossless, and a
consumer that resubscribes rebuilds from a snapshot first
(subscribe-then-snapshot, `crates/tg-gtk/src/chat_list.rs`).

Re-reading the store would mean a TDLib round trip for message bodies, which
the store does not hold, so the session keeps a bounded message cache of up
to 2048 messages from live updates and loaded history
(`crates/tg-core/src/reducer.rs`, `MessageCache`; `Session::cached_message`
is the "ADR-2 store re-read" in `crates/tg-core/src/session/mod.rs`). A miss
falls back to `getMessage`. Scalar state is published on `watch` channels
rather than as events.

The flow is described in full under [the update flow](#the-update-flow).

### ADR-3: A single writer for the store, cheap readers

Each session's `Store` is a set of `RwLock`-protected maps. The reducer is
the only writer: write methods live on `StoreWriter`, which only the reducer
task owns, so no other writer can exist (`crates/tg-core/src/store.rs`,
module comment and `StoreWriter`). Readers take a read lock, clone what they
need and release it; no lock is ever held across an `.await`. Locks recover
from poisoning, so a panic in one place does not turn every later read on
the GTK thread into a panic too.

There is one documented exception: the `have_full` flag of a chat list,
set by the session itself when TDLib answers `loadChats` with 404, because
only the requester sees that answer (`Store::mark_list_full_readside` in
`crates/tg-core/src/session/mod.rs`, "documented ADR-3 exception").

The message cache beside the store is a best-effort mirror, not part of the
store, and the session's history requests also write to it.

### ADR-4: GTK 4.14, libadwaita, and one announcement path

The interface requires GTK 4.14 or later and libadwaita 1.5 or later, set as
version features in `crates/tg-gtk/Cargo.toml` (`v4_14`, `v1_5`); CI builds
on Ubuntu 24.04, whose GTK and libadwaita are exactly at that floor. GTK 4.14
is the first with `gtk_accessible_announce`, which every announcement goes
through, by way of the single gateway in `crates/tg-gtk/src/announcer.rs`.
libadwaita is required, not optional.

Where an announcement might not be heard, a label with the `Status` role
carries the same text, since Orca tracks status roles without announcements
(the "ADR-4 fallback" in `crates/tg-gtk/src/auth.rs`, on the sign-in
screens' error label).

### ADR-5: A bounded history window

An open conversation holds at most 200 messages in memory, the window size
proven by Unigram (`crates/tg-core/src/history.rs`, `MAX_WINDOW`). When a page
pushes the window over the cap, rows are trimmed from the end opposite the
load and that end's "fully loaded" flag is cleared, so it can be loaded again
(`HistoryWindow::trim`, after Unigram's `DialogViewModel`). The GTK layer
corrects the scroll position for rows that move as a page lands
(`ScrollAnchor` in `crates/tg-gtk/src/chat_view.rs`). This keeps memory and
the accessibility tree small, which matters because Orca walks the tree.

Nothing else about a closed conversation is retained on the client: there is
no cache of conversation controllers and no saved scroll position; the
history is loaded from TDLib again when the conversation is reopened.

## Unigram as the behavioural reference

Where TDLib leaves a choice to the client (request order at start-up, how
to page a history, what counts as the end of a list, which options to set
before `setTdlibParameters`), Lingram does what Unigram does and says so in
a comment naming the Unigram source file, for example `ClientService.cs`
in `crates/tg-core/src/reducer.rs` or `DialogViewModel.cs` in
`crates/tg-core/src/history.rs`. Where Lingram deliberately differs, the
comment says why. The account registry, for example, adopts unknown
database directories where Unigram deletes them, so that a lost registry file
can never cost the user a message database (`crates/tg-core/src/accounts.rs`,
module comment). Numbered
invariants, including the recorded divergences, are listed in
[design decisions](design-decisions.md).
