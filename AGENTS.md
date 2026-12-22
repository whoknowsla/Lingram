# Instructions for coding assistants

These are the repository-wide rules for anyone changing Lingram, written for
automated coding assistants. The explanations live in the developer
documentation; this file only lists what must never be missed.

## What Lingram is

A Telegram client for Linux in Rust, GTK 4, libadwaita and TDLib, built
keyboard-first and screen-reader-first. Its primary user is blind and uses
Orca and a keyboard only. A change that cannot be reached, named, operated
or understood without sight is broken, whatever it looks like. Do not trade
accessibility for visual polish, convenience or framework defaults.

## Read before changing code

- `docs/developer/introduction.md` and `docs/developer/contributing.md`.
- `docs/developer/accessibility-rules.md` before any interface change.
- `docs/developer/design-decisions.md` for the numbered invariants that
  code comments cite as "invariant N".
- The page of `docs/developer/` that covers the subsystem you are changing.
- For user-visible behaviour and keys, `docs/user-guide/`.

## Rules

- Layers: `td-client`, `tg-core` and `tg-summary` never depend on GTK.
  Interface decisions are pure, tested functions in `tg-core`; `tg-gtk`
  callbacks call them. Never touch GTK widgets off the GTK main thread.
- State: the per-session reducer is the only writer of the `Store`. Write
  before publishing an event; events carry identifiers and consumers re-read
  the store; subscribe before taking a snapshot.
- TDLib: check every new request against
  `third_party/td/td/generate/scheme/td_api.tl`; never guess fields. Read
  `int64` values with `types::parse_int64`. Whole-object writes must carry
  the current values of fields you are not changing.
- Words: user-visible text comes from the `tg-i18n` English catalog, with a
  Turkish translation; descriptions of Telegram content come from
  `tg-summary`; announcements go through `tg-gtk/src/announcer.rs` with a
  deliberately chosen class.
- Keys: a new shortcut is one entry in the `commands!` registry in
  `crates/tg-core/src/shortcuts.rs`.
- Honesty: report the outcome of every write; announce failures; never
  imply a server state that is not confirmed.
- Security: credentials only through `tg_core::config`; never commit `.env`
  or any credential; never log request payloads or announcement text; keep
  secrets in `Zeroizing` buffers and send them with `send_secret`; create
  files with `tg_core::private_files`; wrap every `extern "C"` callback in
  `ffi::guard`. A new Flatpak permission needs its reason in
  `packaging/flatpak/dev.lingram.Lingram.yml` and in
  `docs/developer/security.md` (invariant 185).

## Checks

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
scripts/check-atspi.sh            # interface changes; needs Xvfb
python3 scripts/check-docs.py     # documentation changes
python3 scripts/version.py check  # CHANGELOG.md or version changes
```

When reporting results, keep three things apart: what you observed, what
you reasoned, and what still needs a manual Orca pass. Never inject
synthetic key events (`xdotool` and similar) into a running session.

## Documentation and working files

- Record a new rule in the developer documentation (an accessibility rule in
  `accessibility-rules.md`, any other invariant in `design-decisions.md`
  under the next free number) in the same change as the code. Do not keep
  rules, status notes or task logs in separate files.
- Add a line under `## Unreleased` in `CHANGELOG.md` for every user-visible
  change. Never change the version by hand: a release raises it with
  `scripts/version.py bump` (invariant 184).
- Update the user guide for every user-visible change, including
  `docs/user-guide/keyboard-shortcuts.md` for keys and
  `docs/user-guide/limitations.md` for anything unfinished.
- Scratch notes, review output and assistant state are never committed.
  `.gitignore` already covers `implementation_docs.md`, `ocrfindings*.txt`,
  `CLAUDE.local.md` and `.claude/`.
