# Working with TDLib

TDLib does the Telegram protocol work: it keeps the connection, the local
database, files and call signalling. Lingram reaches it through its JSON
interface, `libtdjson`, wrapped by the `td-client` crate. This page describes
that crate, the rules for logging and for requests that carry secrets, how
to add a request, and the TDLib pitfalls the code guards against.

## The td-client crate

`crates/td-client` is small on purpose: `src/ffi.rs` declares the four C
functions from `td_json_client.h`, and `src/lib.rs` wraps them.

### The FFI declarations

`ffi.rs` declares:

- `td_create_client_id`: reserves the identifier of a new TDLib instance,
  which starts with the first request sent to it.
- `td_send(client_id, request)`: hands a NUL-terminated JSON request to a
  client. Callable from any thread; TDLib has parsed the request when it
  returns, so the buffer only has to live for the call.
- `td_receive(timeout)`: waits for the next update or answer of any client
  in the process. It must not be called from two threads at once, and its
  result is owned by TDLib and valid only until the next `td_receive` or
  `td_execute` on the same thread.
- `td_execute(request)`: runs a request TDLib documents as "Can be called
  synchronously" on the calling thread.

The signatures are asserted, not checked against the header, and the crate
root is their only caller. Linking is done by `crates/td-client/build.rs`
(see [how the build finds libtdjson](getting-started.md#how-the-build-finds-libtdjson)).

### The receive thread

`TdRuntime::global()` creates the process-wide runtime on first use and
spawns one OS thread, `td-receive`, that loops on `td_receive(0.5)` for
every client in the process (`crates/td-client/src/lib.rs`, `receive_loop`).
The half-second timeout bounds how long shutdown waits to join it. The
result is parsed straight from TDLib's buffer, before the next call can free
it.

Each parsed message is routed (`route` and `deliver`):

- A message with `@extra` is an answer. It goes to whoever is waiting for
  that request; `@extra` is removed first.
- A message with a `@client_id` that fits TDLib's 32-bit `int` is an update
  for that client and goes to the client's channel.
- Anything else is logged by `@type` and dropped, rather than guessed at.

When an update is `authorizationStateClosed`, it is delivered first, so
`Session::close` can see it, and then the client is forgotten: its update
route is removed and every request still waiting on it fails with
`TdError::ClientClosed`, since TDLib will never answer them.

### Clients and requests

`TdRuntime::create_client` reserves a client identifier and returns a
`TdHandle` with an unbounded channel of that client's updates. The handle
sends requests in three ways:

- `send_raw(request)`: stamps the request with a fresh `@extra`, records a
  `oneshot` for the answer, sends it, and awaits the answer. An answer of
  `@type` `error` becomes `TdError::Api { code, message }`.
- `send_secret(request)`: the same, for requests that carry a password, a
  recovery code or a card field (see
  [requests that carry secrets](#requests-that-carry-secrets)).
- `send_detached(request)`: fire-and-forget. The request is on the wire
  before the call returns, so it keeps its place in line with every later
  request; a failure is only logged, by the receive thread, under the
  request's `@type`. Bootstrap relies on this (see
  [requests before the parameters](#requests-before-the-parameters)).

Callers never set `@extra`; `dispatch` manages it. The typed `send` method
and the `TdFunction` trait exist but are unused today; requests are built
with `serde_json::json!` and answers decoded in `crates/tg-core/src/types.rs`
([ADR-1](architecture.md#adr-1-stock-tdjson-with-hand-typed-domain-types)).

`execute` wraps `td_execute` for local, synchronous functions such as
parsing Markdown and configuring the log. It must never be given a request
that needs the network.

### Shutdown

`TdRuntime::shutdown_global()` stops the runtime for good
(`crates/td-client/src/lib.rs`, `shutdown`):

1. It stops accepting requests and new clients, under a write lock, so
   nothing new reaches TDLib and nothing started before is still on its way.
   From then on every request fails at once with `TdError::ClientClosed`, and
   a client created afterwards gets no TDLib instance.
2. Any client still registered is sent `close` and given up to five seconds
   to report `authorizationStateClosed`. Normally every client has already
   closed by this point (see
   [application shutdown](state-and-sessions.md#application-shutdown)); this
   is a safety net, and a client that did not close is logged.
3. The receive thread is told to stop and joined.

The thread must be joined rather than left running: C and C++ destructors
dismantle TDLib after `main`, and a live `td_receive` would race them. The
runtime never starts again in the same process, which is why each shutdown
test lives in a test binary of its own (`crates/td-client/tests/shutdown.rs`).

## Requests that carry secrets

Sign-in codes, two-step passwords, recovery codes and the owner's password
for an ownership transfer go through `TdHandle::send_secret`. On the wire
the request is identical; the difference is what stays in memory. The
ordinary path leaves three unwiped copies on the heap (the `Value`'s
strings, the serialisation buffer and the `CString` copy). `send_secret`
instead serialises into one buffer allocated once at its final size, wiped
when dropped, and wipes every string in the request before dropping it; all
of that happens before it returns, so a future dropped without being polled
leaves nothing behind (`crates/td-client/src/lib.rs`, `send_secret`,
`secret_payload` and `zeroize_strings`).

The callers today are in `crates/tg-core/src/session/auth.rs`
(`checkAuthenticationCode`, `checkAuthenticationEmailCode`,
`checkAuthenticationPassword`, `checkAuthenticationPasswordRecoveryCode`,
`recoverAuthenticationPassword`), `session/account_settings.rs`
(`setPassword`) and `session/moderation.rs` (`transferChatOwnership`). Any
new request carrying a secret must use it too. Card numbers and security
codes never reach TDLib at all (see [payments](security.md#payments)).

## Logging rules

- **Only `@type` is logged.** `td-client` never logs a request or an answer
  in full, because payloads can carry the API hash, phone numbers and
  passwords (module comment of `crates/td-client/src/lib.rs`). At `trace`
  level each send is logged as its `@type` and `@extra`; a failed detached
  request is logged as its `@type` and TDLib's error. Keep it that way in
  any new code: name the `@type`, never the object.
- **TDLib's own log is set up before any client exists**, as Unigram does.
  `main.rs` calls `init_logging` with `tdlib.log` in the data directory at
  verbosity 1 (errors only), with an 8 MiB size limit and TDLib's standard
  error left alone (`crates/td-client/src/lib.rs`, `init_logging`).
- **If that cannot be done, TDLib's log is turned off.** TDLib's default is
  standard error at verbosity 5, which writes whole requests, answers and
  updates. `init_logging` falls back to `disable_logging` (empty stream,
  verbosity 0) when TDLib refuses either setting, and `main.rs` calls
  `disable_logging` directly when the data directory's path is not valid
  UTF-8 and therefore cannot be given to TDLib safely.

The interface follows the same rule: announcements are logged by class and
length only, never by text (`crates/tg-gtk/src/announcer.rs`, `emit`).

## Adding a request

### The schema is the authority

TDLib's schema, `td/generate/scheme/td_api.tl` in the TDLib source tree
(`third_party/td/td/generate/scheme/td_api.tl` when TDLib is cloned as
[getting started](getting-started.md#building-tdlib) describes), is the
authority for every function, field and type. Before adding or changing a
request, find it there and copy its field names and types; never guess them.
The hand-typed decoders mean a misspelt field is not a compile error, only a
silently missing value.

When you add one:

1. Find the function and its result type in `td_api.tl`, and read its
   comment for nullable fields, limits and when it can be called.
2. Add a `Session` method in the matching file under
   `crates/tg-core/src/session/`, building the request with `json!` and
   awaiting `send_raw` (or `send_secret`).
3. Decode the answer with a parser in `crates/tg-core/src/types.rs` or next
   to the method, using the helpers for TDLib's encodings (below).
4. If the request changes server state, the interface must announce what
   actually happened, including partial success and failure.

## Pitfalls

Each of the rules below exists because the simple approach was wrong.

### int64 values arrive as JSON strings

TDLib's JSON interface encodes `int64` fields, such as chat-list `order`,
`media_album_id`, event identifiers and similar, as strings. Reading one with
`as_i64()` yields `None` and the usual `unwrap_or(0)` then turns an ordering
key or a cursor into zero, which is not a wrong value but a broken one. Use
`types::parse_int64`, which accepts a string or a number and yields 0 for
anything else (`crates/tg-core/src/types.rs`). Its siblings `parse_int32` and
`parse_int32_or` read 32-bit identifiers without wrapping an out-of-range
value onto one that looks real. Fields typed `int53` in the schema, such as
chat and user identifiers, are JSON numbers.

### An absent optional object can mean "all"

Some optional parameters mean "everything" when absent, and an object with
every flag false means "nothing". `getChatEventLog.filters` is the example in
the code: the schema says "pass null to get chat events of all types", so
`Session::chat_event_log` takes `Option<ChatEventLogFilters>` and sends JSON
`null` for `None`; an all-false `chatEventLogFilters` would return an empty
log (`crates/tg-core/src/session/moderation.rs`). Keep such parameters
optional in the Rust signature, and read the schema comment to find out which
meaning absence has.

### Some writes replace the whole object

Several setters replace the object they are given rather than merging it,
so a field you leave out is reset:

- `setChatPermissions` replaces the whole `chatPermissions`. `ChatPermissions`
  in `crates/tg-core/src/types.rs` therefore models every field, and its
  request shape sends every field; `crates/tg-core/src/chat_admin.rs` plans
  edits from what was read back.
- `setChatMemberStatus` replaces the whole status. `ChatMemberStatus`
  carries every administrator right and both expiry fields through the round
  trip, so a promotion or restriction does not revoke what it did not
  mention (`crates/tg-core/src/types.rs`).
- `setForumTopicNotificationSettings` replaces the whole
  `chatNotificationSettings`. `Session::set_forum_topic_muted` fetches the
  topic with `getForumTopic`, changes only `use_default_mute_for` and
  `mute_for` in the JSON it got back, and sends that; a topic read back
  without settings is an error rather than a reason to send a stand-in
  (`crates/tg-core/src/session/topics.rs`).
- `setChatNotificationSettings` and `setUserPrivacySettingRules` follow the
  same pattern (`crates/tg-core/src/session/chats.rs`,
  `crates/tg-core/src/account.rs`).

The rule: read the current object, change only the fields you mean to, and
write back the whole thing, with the read made just before the write.

### Reloading a list needs a generation

Lists that page through TDLib, such as forum topics, members and the event
log, keep a generation counter. Every load increments it **before** checking
whether a load is already running; an answer is applied only if the
generation is still the one it was asked under, and a reload requested while
one is in flight is remembered and started when the current answer arrives
(`crates/tg-gtk/src/topics.rs`, `crates/tg-gtk/src/members.rs` and
`crates/tg-gtk/src/event_log.rs`, each in `load`). Incrementing after the
busy check would leave the old request current, and its answer would
repopulate the list for a query or filter the user has already left. The
shared-media tab in `crates/tg-gtk/src/chat_profile.rs` stamps its loads the
same way.

### The edges of a history

`crates/tg-core/src/loader.rs` decides which history page to ask for, and
when an end has been reached. Three rules from it:

- **A short page is not the end.** TDLib's schema says the number of
  returned messages "is chosen by TDLib and can be smaller than the specified
  limit". A page that extended nothing is repeated up to
  `EDGE_MAX_ATTEMPTS` (3) times before it is believed, because nothing else
  would ask again: pagination is driven by scrolling, and a page that added
  no rows moves nothing. An empty older page is the start of the history.
- **Reaching the present is proved against the scope's newest message.**
  An initial load around the read marker asks for only half a page newer than
  the marker, so "something newer than the marker arrived" is not "caught up".
  `reached_present` compares against the newest message of the chat, topic or
  thread as it stood when the load began, as Unigram's
  `DialogViewModel.IsEndReached` does; `apply_newer` takes the scope's newest
  message again at each call, because it moves.
- **The newest edge must not latch early.** `newest_loaded` also decides
  whether a live message may be inserted, and it blocks `begin_newer`.
  Setting it too early freezes the history; never setting it silences live
  messages. Where the scope names its newest message, empty newer pages
  leave the edge open for the next scroll instead of latching.

Every answer is checked against the request the loader is waiting for, so an
answer that crossed a jump in flight is ignored rather than applied.

### The 200-message history cap

The window keeps at most 200 messages (`MAX_WINDOW` in
`crates/tg-core/src/history.rs`). When a page takes it over the cap,
`HistoryWindow::trim` drops rows at the far end from the load and clears
that end's loaded flag, so scrolling back there loads it again. Rows moving
under the reader are corrected by `ScrollAnchor` in
`crates/tg-gtk/src/chat_view.rs`, which holds the oldest or newest row that
was already on screen while a page lands; it corrects the position of
visible rows, not the scroll adjustment's upper bound.

### Requests before the parameters

Until `setTdlibParameters` has opened the database, TDLib parks requests
such as `setOption` without answering them. Awaiting one there waits for
ever, with nothing logged. The start-up options are therefore sent with
`send_detached` and never awaited, but still before the parameters, because
TDLib applies the queued options when it initialises
(`crates/tg-core/src/reducer.rs`, `send_initial_options` and
`send_language_options`). `Session::close` puts its own `close` request
inside its time limit for the same reason. Start-up as a whole is described
in [state and sessions](state-and-sessions.md#start-up-of-a-client).

### Some Telegram links have no internal link type

`getInternalLinkType` answers a `tg:` link it does not know, such as
`tg://user?id=…`, with `internalLinkTypeUnknownDeepLink` and the link
itself. Lingram reads the person out of that link
(`tg_core::links::link_user_id`, read the way TDLib's own
`LinkManager::get_link_user_id` reads it when such a link becomes a mention)
and opens their chat; any other unknown link is said to be unsupported. See
invariant 158 in [design decisions](design-decisions.md).
