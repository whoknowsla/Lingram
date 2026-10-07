# Lingram contributor instructions

## Mission

Lingram is a keyboard-first, screen-reader-first Telegram client for Linux,
written in Rust with GTK4, libadwaita, and TDLib. Its primary user operates the
application with Orca and a keyboard. Accessibility is therefore a correctness
requirement: a change is broken if it cannot be reached, identified, operated,
or understood without sight.

Do not trade accessibility for visual polish, implementation convenience, or
framework defaults. Preserve an efficient sighted experience too, but resolve
conflicts in favor of reliable keyboard and assistive-technology behavior.

## Read before changing code

- Start with `README.md` for product behavior and the keyboard map.
- Read `IMPLEMENTATION_STATUS.md` before UI or interaction work. It records
  verified accessibility invariants and deliberate architectural divergences.
- Use `CLAUDE.md` as the detailed architecture and accessibility reference.
- The behavior documents in `~/git/Unigram/implementation_docs/` are the design
  authority. Reuse Unigram's behavior, not its C#/UWP implementation. If a
  documented decision proves unsuitable, record the divergence in
  `IMPLEMENTATION_STATUS.md`; never diverge silently.
- For new TDLib requests, verify request shapes against
  `third_party/td/td/generate/scheme/td_api.tl`. Do not guess field names or
  permissions.

## Navigating the source

The repository carries a CodeGraph index (`.codegraph/`), a tree-sitter symbol
graph reachable through the `codegraph_*` tools. Prefer it over text search for
structural questions — which symbol exists, where it is defined, what calls it,
and what a signature change would break. Several files in `tg-gtk` and `tg-core`
run to thousands of lines, so reading them front to back to answer such a
question repeats work the index has already done.

Use ripgrep for genuinely textual searches: TDLib `@type` values, the
`td_api.tl` schema, which the index does not cover, user-facing strings in
`tg-summary`, GTK action names, and log messages. Run `codegraph_impact` before
altering shared types in `store.rs`, `reducer.rs`, `events.rs`, or `types.rs`;
every layer reads them. The index lags file writes by about half a second, so do
not query it for code you edited moments earlier.

## Architecture boundaries

The workspace has four layers:

- `td-client`: tdjson FFI, receive thread, and `@extra` correlation.
- `tg-core`: sessions, store/reducer, and pure domain state machines.
- `tg-summary`: shared narration and Telegram-content summary text.
- `tg-gtk`: GTK4/libadwaita presentation and platform integration.

Keep GTK out of `td-client`, `tg-core`, and `tg-summary`. Put decisions in pure,
tested domain functions instead of hiding them in widget callbacks. Never touch
GTK widgets away from the GTK main thread.

The per-session reducer is the sole writer of `Store`, apart from the documented
monotonic `have_full` exception. Apply updates to the store before publishing
semantic events. Events carry identifiers; consumers re-read consistent state.
Subscribe before loading an initial snapshot so updates cannot fall into a gap.

Treat local preferences and TDLib-owned account settings differently. Local
preferences are persisted by `tg-core/src/settings.rs`; server settings are read
back from and written through to TDLib because another device may change them.
Every failed operation must be exposed accessibly instead of leaving the UI in a
plausible but false state.

## Accessibility requirements

Design and review every user-facing change for keyboard-only use and the AT-SPI
tree. Mouse support is useful, but never the only way to perform an action.

- Give every interactive control an accurate accessible role, stable name,
  state, and relationship. A role is a promise to support that role's standard
  keyboard behavior.
- Keep each chat, search-result, or message row as one accessible node. Its
  label is the complete narration. Mark decorative widgets inside it as
  `AccessibleRole::Presentation` so Orca does not repeat visual labels. A
  container whose every descendant is decoration (a row's avatar-and-labels
  child, a bubble) is Presentation too, so no unnamed panels hang under the
  row (`IMPLEMENTATION_STATUS.md` invariant 124).
- Never put `Presentation` on a container with meaningful descendants; GTK
  removes the whole subtree from the accessibility tree.
- The look is paint: build avatars, icons and tiles through
  `crates/tg-gtk/src/style.rs`, give an icon button its name explicitly before
  its picture, and use `style::Tooltip` rather than `set_tooltip_text`, which
  turns the tooltip into the accessible description of a control without one.
- Keep rows named even when Telegram data is empty. Use the established title
  fallbacks and the narration helpers in `tg-summary`.
- Keep lists to one Tab stop. Tab and Shift+Tab move between regions; arrow keys
  move within a list. Preserve the existing capture-phase key handling and
  Escape unwind behavior.
- Focus a concrete list row with `focus::focus_list`, not the `gtk::ListBox`
  itself. Preserve focus across refreshes, deletion, selection-mode rebuilds,
  dialogs, and navigation.
- Accessible roles cannot be changed at runtime. Rebuild rows when entering or
  leaving multi-select so checkbox roles and checked states remain truthful.
- Use `gtk::DropDown` for choice controls and connect a persistent external
  label through `labelled-by`. Do not use `adw::ComboRow`; its exposed combobox
  semantics are not keyboard-operable in this layout.
- Put non-standard keyboard instructions in the accessible `Description`.
- Keep long lists and histories windowed so the accessibility tree remains
  bounded and responsive.
- Send dynamic announcements only through `tg-gtk/src/announcer.rs`. Choose
  `Urgent`, `Info`, or `Chatter` deliberately so rate limiting, coalescing, and
  user verbosity settings continue to work.
- Put narration and Telegram-content preview changes in `tg-summary` so visual
  and spoken descriptions cannot drift. Preserve the tested message narration
  order.

Do not inject synthetic keyboard events with tools such as `xdotool`; they can
steal the project owner's focus. Use read-only AT-SPI inspection. Clearly state
which behavior was mechanically verified and which keyboard/Orca behavior still
needs the owner's manual pass.

## Build and verification

The project requires Rust 1.92 or newer, GTK 4.14 or newer, libadwaita 1.5 or
newer, and `libtdjson`. The expected TDLib location and setup are documented in
`README.md`; `TDJSON_LIB_DIR` may point to an alternative library directory.

Use the narrowest useful checks while iterating, then run the full gates for a
completed change:

```sh
rtk cargo fmt --all --check
rtk cargo clippy --workspace --all-targets -- -D warnings
rtk cargo test --workspace
```

For a focused domain change, run its package or named test first, for example:

```sh
rtk cargo test -p tg-core <test-name>
```

Pure behavior belongs in unit tests, especially focus decisions, Escape order,
menu/action gating, state transitions, window bounds, fallbacks, and narration
order. UI tests do not prove the accessible widget tree. For GTK changes, also
launch with the AT-SPI bridge and inspect roles, names, relationships, focusable
states, expanded/checked states, duplicate child text, and initial/restored
focus. Request a manual Orca/keyboard pass when real key behavior or speech
cannot be safely observed.

## Security and quality

- Deliver production-quality behavior; do not leave placeholders in core flows.
- Credentials are owned by `tg_core::config` and must stay redacted. Never log
  credentials, complete TDLib request payloads, or other sensitive chat data.
- Fix root causes and preserve existing invariants rather than layering timing
  hacks around unexplained GTK or TDLib behavior.
- Keep changes scoped. Do not overwrite unrelated work in a dirty worktree.
- Update `README.md` when user-visible behavior or shortcuts change. Update
  `IMPLEMENTATION_STATUS.md` when feature status, a verified accessibility
  invariant, or a deliberate design divergence changes.
