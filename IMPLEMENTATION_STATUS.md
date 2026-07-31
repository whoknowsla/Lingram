# Implementation Status

First functional milestone (roadmap Phases 0–3, text messaging scope).
Architecture follows `~/git/Unigram/implementation_docs/` (rust-architecture.md
ADRs); divergences are listed at the bottom.

## Feature status

| Feature | Status | Where |
|---|---|---|
| tdjson FFI, single receive thread, `@extra` correlation | Done | `crates/td-client` |
| Session bootstrap (`setTdlibParameters`, options, per-session DB dir) | Done | `tg-core/src/reducer.rs` |
| Auth state machine + screens (phone, code, 2FA password, registration) | Done | `tg-core/src/types.rs`, `tg-gtk/src/auth.rs` |
| Reducer/store + semantic invalidation events (ADR-2/3) | Done | `tg-core/src/{store,reducer,events}.rs` |
| Ordered chat-list index + `loadChats` retry contract | Done | `tg-core/src/store.rs`, `session.rs` |
| Chat list UI (incremental remove+insert, in-place refresh) | Done | `tg-gtk/src/chat_list.rs` |
| History window: separators, 900 s grouping, unread divider, 200-row cap | Done + property-style tests | `tg-core/src/history.rs` |
| Pagination (older/newer, 800 px thresholds, single-flight, short-result loop) | Done | `tg-core/src/loader.rs`, `tg-gtk/src/chat_view.rs` |
| Read tracking (200 ms debounce, partial-visibility rule, active-window gate, focus-gain rescan) | Done | `tg-gtk/src/chat_view.rs` |
| Send text (markdown via `execute(parseMarkdown)`, entity-preserving split) | Done | `tg-core/src/{session,composer}.rs` |
| Reply / edit (Up-to-edit, `messageProperties` gating) | Done | `tg-gtk/src/chat_view.rs` |
| Delete (properties-driven revoke choice, server-confirmed removal only) | Done | same |
| Failed send recovery (`resendMessages`, F5, assertive announcement) | Done | same |
| Drafts (debounced save, flush on close, remote apply when not dirty, draft in chat-list preview + narration) | Done | `tg-core/src/composer.rs`, `tg-gtk` |
| Chat search: local chats, server title matches, public @usernames (message a stranger) | Done | `tg-core/src/search.rs`, `tg-gtk/src/search.rs` |
| Send/receive sound cues (Unigram's audio, embedded) | Done | `tg-gtk/src/sounds.rs` |
| Keyboard-only operation (Enter send, Shift/Ctrl+Enter newline, Up-to-edit, r/e/Delete/F5/Ctrl+C on rows, PageUp/Down composer↔history, Escape unwind, Ctrl+End jump to present) | Done | `tg-gtk/src/chat_view.rs` |
| Orca accessibility (row narration via tg-summary, `gtk_accessible_announce`, Announcer policy matrix, focus-after-delete rule, draft-restored announcement, connection hysteresis) | Done | `tg-summary`, `tg-gtk/src/announcer.rs` |
| Online state follows window focus | Done | `tg-gtk/src/{app,chat_view}.rs` |
| CI release workflow (tag push, fmt/clippy/test gates, secrets, artifact) | Done | `.github/workflows/release.yml` |

Test suite: 59 unit tests across td-client/tg-core/tg-summary (window
invariants, divider placement, split/draft round-trips, chat-list ordering,
event routing, narration order, the Escape ladder, service-message text,
empty-title fallbacks, search sectioning and query normalization). `cargo clippy --workspace --all-targets` is
warning-free.

## Accessibility invariants (learned from AT-SPI tree inspection)

These were verified by dumping the live accessible tree; breaking one is a
silent, screen-reader-only regression, so they are stated here explicitly.

1. **One accessible node per row.** A row's `Label` property is the whole
   narration from `tg-summary`. Every widget *inside* a row must carry
   `AccessibleRole::Presentation`, or Orca reads the row narration and then
   reads each visual label again — which is how a chat row ended up reciting
   an entire channel post after its own summary.
2. **Never put `Presentation` on a container that holds meaningful
   descendants.** In GTK 4 the role removes the *whole subtree*, not just the
   node; applying it to layout boxes made the sidebar and the conversation
   pane vanish from the tree entirely. It is used only on decorative leaves.
3. **A `Status` region's accessible name must stay its live text.** Giving the
   connection label a fixed name made Orca announce "Connection status"
   instead of the state that changed.
4. **Rows must never be nameless.** `chat_display_title` falls back from
   `chat.title` to the interlocutor's name to "Deleted account"/"Unnamed
   chat"; TDLib leaves the title empty for deleted accounts, which produced
   rows that spoke only a message preview and a date.
5. **Render a bounded window.** TDLib delivers the entire cached chat list as
   individual position updates; the list materializes `PAGE` rows and grows on
   scroll. An earlier version compared the insert position against the current
   row count, which let each insert raise the limit and opened all 295 chats
   into the accessibility tree at once.
6. **A list is one tab stop.** `gtk::ListBox` puts every row in the focus
   chain, so Tab walked the chat list row by row. Tab/Shift+Tab are
   intercepted (`tg-gtk/src/focus.rs`) and move between regions — search,
   chat list, history, composer — while arrows move within a list. Left and
   Right are swallowed inside the lists: they reached
   `adw::NavigationSplitView`, which treats them as pane navigation and so
   appeared to open the focused chat as if Enter had been pressed.
7. **Escape is bound once, on the window, in the capture phase.** Per-widget
   handlers only fire when focus happens to sit on that widget, which made the
   unwind ladder depend on focus drift. The decision itself is pure and tested
   in `tg_core::interaction`.

## Verified against a live TDLib

Cold start creates the session DB, negotiates `setTdlibParameters`
(TDLib 1.8.66), and reaches `authorizationStateWaitPhoneNumber`. On a signed-in
account the accessible tree was dumped over AT-SPI and confirms: chat rows
expose exactly the narration and no duplicate text children, message rows and
date separators are one node each, service messages read as human text, the
list is capped at one page, and the conversation heading/composer are named.
Escape's ladder is covered by unit tests and is bound at the window in the
capture phase; it has not been exercised by a live key press.

## Credentials

Single module: `crates/tg-core/src/config.rs`. Resolution: compile-time env
(GitHub Secrets in release builds) → process env → `.env` (auto-created with
dev defaults on first run, so a fresh clone works). `ApiCredentials` redacts
`Debug`; nothing logs payloads (td-client traces `@type` only; TDLib file log
verbosity 1, stderr not redirected). `.env` is gitignored and absent from
artifacts.

## Deliberate divergences from the docs

1. **No separate `td-types` crate.** ADR-1 option 2 types live in
   `tg-core::types` over `serde_json::Value`. The `TdFunction` trait seam for
   the ADR-1 option-3 generator exists in `td-client`. Splitting the crate is
   mechanical when the generated layer lands (Phase 4 gate).
2. **`gtk::ListBox` instead of `ListView`+`ListStore`.** The 200-row history
   cap and windowed chat list keep widget counts small; ListBox gives
   simpler, robust focus/AT behavior. Revisit for virtualization in Phase 4+.
3. **Message payload cache.** ADR-2 says "events carry ids, re-read the
   store"; the store therefore keeps a bounded (2048) cache of live-update
   messages so consumers can re-read payloads without a TDLib round trip.
   Fallback for cache misses: `getMessage`.
4. **`have_full` chat-list flag is written by the requester** (loadChats 404
   observer), not the reducer — a documented monotonic-flag exception to
   ADR-3's single-writer rule.
5. **Jump focus always focuses the target row** instead of Unigram's
   AT-listening gate: this is a keyboard-first client, focus *is* the
   navigation model. The AT-detection gate can be added when a
   pointer-centric mode exists.
6. **`messageProperties`.** The docs describe `Message.CanBeEdited` etc.;
   TDLib ≥ 1.8.33 moved these to `getMessageProperties`, which is what the
   delete/edit flows call (still "read the flags, never hardcode").
7. **Single reused chat controller** (state reset per chat) instead of
   ADR-5's LRU-3 live controllers; scroll-anchor persistence per chat is not
   yet implemented.
8. **Delivery state is narrated last, not first.** Unigram announces
   "Unread" as the *second* segment of an own message, before the reply
   context and the text itself (`MessageBubble.xaml.cs:402`), while "Read"
   comes last. This client says the message, then the time, then "Seen" or
   "Not seen", so content always precedes bookkeeping and the two states are
   symmetric.
9. **Unigram's modified tdjson is not reproduced** — stock `@extra`
   correlation, as the lifecycle doc itself mandates.

## Known gaps (next milestones)

- Media rendering (photos/videos/documents show as labeled placeholders with
  captions — readable, not downloadable).
- Notifications (`tg-notify` crate not started; TDLib notification groups
  unconsumed).
- Search, forwarding UI, multi-account UI, folders, archive.
- QR and email auth steps render a guidance screen instead of the flow.
- AT-SPI tree dump regression suite (roadmap cross-cutting) not yet wired.
