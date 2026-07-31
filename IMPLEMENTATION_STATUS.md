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
| Keyboard-only operation (Enter send, Shift/Ctrl+Enter newline, Up-to-edit, r/e/Delete/F5/Ctrl+C on rows, PageUp/Down composer↔history, Escape unwind, Ctrl+End jump to present) | Done | `tg-gtk/src/chat_view.rs` |
| Orca accessibility (row narration via tg-summary, `gtk_accessible_announce`, Announcer policy matrix, focus-after-delete rule, draft-restored announcement, connection hysteresis) | Done | `tg-summary`, `tg-gtk/src/announcer.rs` |
| Online state follows window focus | Done | `tg-gtk/src/{app,chat_view}.rs` |
| CI release workflow (tag push, fmt/clippy/test gates, secrets, artifact) | Done | `.github/workflows/release.yml` |

Test suite: 43 unit tests across td-client/tg-core/tg-summary (window
invariants, divider placement, split/draft round-trips, chat-list ordering,
event routing, narration order). `cargo clippy --workspace --all-targets`
is warning-free.

## Verified against a live TDLib

Cold start creates the session DB, negotiates `setTdlibParameters`
(TDLib 1.8.66), and reaches `authorizationStateWaitPhoneNumber`. Full
login/messaging needs an interactive account and was not exercised in CI.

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
8. **Unigram's modified tdjson is not reproduced** — stock `@extra`
   correlation, as the lifecycle doc itself mandates.

## Known gaps (next milestones)

- Media rendering (photos/videos/documents show as labeled placeholders with
  captions — readable, not downloadable).
- Notifications (`tg-notify` crate not started; TDLib notification groups
  unconsumed).
- Search, forwarding UI, multi-account UI, folders, archive.
- QR and email auth steps render a guidance screen instead of the flow.
- AT-SPI tree dump regression suite (roadmap cross-cutting) not yet wired.
