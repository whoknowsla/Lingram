# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this project is

Lingram is a Telegram client for Linux (Rust + GTK4 + libadwaita + TDLib) built
**keyboard-first and screen-reader-first**. The primary user is blind and drives
the app with Orca and the keyboard only. That is not a feature of this project,
it is the point of it: a change that looks fine but cannot be reached, named, or
understood without sight is a broken change.

Standing constraints, set by the project owner:

- **Follow the documented architecture** in `~/git/Unigram/implementation_docs/`.
  Do not redesign a documented decision unless implementation proves it wrong —
  and then record the divergence in `IMPLEMENTATION_STATUS.md` rather than
  diverging silently.
- **Reuse Unigram's *behavior*, never its Windows implementation.** Unigram
  (`~/git/Unigram/`, C#/UWP) is the reference for *what* Telegram clients do;
  the docs cite exact files and line numbers. Port the rule, not the code.
- **Keep GTK out of the domain layer.** `tg-core`, `tg-summary` and `td-client`
  compile and test without GTK.
- **Never touch GTK widgets off the main thread.**
- **Production quality, no placeholders** for core functionality.

## Commands

```sh
cargo build                     # debug; binary is target/debug/lingram
cargo run -p tg-gtk             # or just run the binary
cargo test --workspace          # 95 tests, all in tg-core/tg-summary/td-client
cargo test -p tg-core <name>    # single test, e.g. privacy_exceptions_are_written_before_the_catch_all
cargo clippy --workspace --all-targets -- -D warnings   # CI gate; must be clean
cargo fmt --all                 # CI gate
```

TDLib must exist before anything builds. `.cargo/config.toml` hard-codes the
rpath, so build it exactly where the workspace expects:

```sh
git clone https://github.com/tdlib/td.git third_party/td
cmake -S third_party/td -B third_party/td/build -DCMAKE_BUILD_TYPE=Release
cmake --build third_party/td/build --target tdjson -j$(nproc)
mkdir -p third_party/td/tdlib-install/lib
cp -P third_party/td/build/libtdjson.so* third_party/td/tdlib-install/lib/
```

The TDLib JSON schema at `third_party/td/td/generate/scheme/td_api.tl` is the
authority for every request shape — grep it before writing a new TDLib call
rather than guessing field names.

Useful env: `LINGRAM_TEST_DC=1` (test data centre), `GTK_A11Y=atspi` (force the
accessibility bridge on when launching for inspection).

Credentials load from exactly one place: `tg_core::config`. It resolves
compile-time env (CI secrets) → process env → `.env`, auto-creating `.env` with
dev defaults so a fresh clone runs. `ApiCredentials`'s `Debug` prints
`<redacted>`; nothing may log a request payload (td-client logs `@type` only).

## Architecture

Four crates, layered so the domain is testable headlessly:

```
td-client   tdjson FFI: one OS receive thread, @extra request correlation
tg-core     sessions, store/reducer, history & composer state machines (no GTK)
tg-summary  every user-facing string: narration, previews, durations, sizes
tg-gtk      the only crate that knows GTK exists
```

**The update pipeline (ADR-2/3).** TDLib updates land on the receive thread and
are forwarded to one **reducer task per session** (`tg-core/src/reducer.rs`).
The reducer is the *sole writer* of `Store`; it applies an update, then publishes
a **semantic event** (`ChatListChanged`, `HistoryChanged`, `ChatUpdated`) over a
filtered lossless mpsc. Events carry ids, not payloads — consumers re-read the
store. This ordering ("cache consistent before events fire") is load-bearing; do
not publish before writing.

Consequences worth knowing before you touch it:

- Subscribers subscribe **before** the initial snapshot load, so nothing is lost
  in the gap (`chat_list.rs`, `chat_view.rs` both do this).
- `Store` writes go through `StoreWriter`, which only the reducer owns. The one
  documented exception is `have_full`, set by the `loadChats` 404 observer.
- Live-update message payloads are cached (bounded, 2048) so consumers can
  re-read without a TDLib round trip; misses fall back to `getMessage`.

**Pure decision layers.** Logic that would otherwise hide in widget callbacks
lives in `tg-core` as pure, tested functions. When adding UI behavior, check
whether the decision belongs here instead:

- `interaction.rs` — the Escape ladder (`resolve_escape`), an ordered unwind:
  dialog → search → selection → composer header → jump-back → composer → close.
- `actions.rs` — what the message context menu offers, gated entirely on TDLib's
  `messageProperties`. Also defines the keyboard accelerators, so menu and
  shortcuts cannot drift.
- `selection.rs`, `search.rs`, `loader.rs`, `history.rs`, `composer.rs` — same
  idea for multi-select, search sectioning, pagination single-flight, the
  history window (separators, 900 s sender grouping, unread divider), and the
  entity-preserving UTF-16 text split.

**Settings** split by ownership: `tg-core/src/settings.rs` is *this client's*
preferences (persisted JSON, `~/.local/share/lingram/settings.json`);
`tg-core/src/account.rs` is *server* state TDLib owns. Account values are read
back from TDLib every time a category is opened and written straight through —
never cached and assumed, because another device can change them.
`tg-gtk/src/prefs.rs` broadcasts local preference changes so they apply live.

## Accessibility architecture

This is the part that requires reading several files to understand, and the part
where a plausible-looking change silently breaks the app for its only user.

**One accessible node per row.** A chat row, message row or search result is a
single AT node whose `Label` is the whole narration string from `tg-summary`.
Every widget *inside* the row carries `AccessibleRole::Presentation`. Forgetting
this makes Orca read the row summary and then re-read each visual label — that
is how a chat row once recited an entire channel post after its own summary.

**Never put `Presentation` on a container.** In GTK4 the role removes the entire
subtree, not just the node. It applied to a layout box once and the whole sidebar
vanished from the accessibility tree.

**`tg-summary` is the single source of user-facing text.** Narration, chat-list
previews and (eventually) notifications all come from the same functions, so the
spoken and visible versions cannot diverge — Unigram's own design lesson.
`content_summary` is the short preview form; `content_details` is the narration
form that adds duration, "Not played", and file size *only while the file is
still remote*. Message narration order is fixed and tested: sender → reply →
forward → content → pinned → edited → state/time → delivery.

**Announcements go through `tg-gtk/src/announcer.rs`, never directly.** It wraps
`gtk_accessible_announce()` (GTK ≥ 4.14 — this is why the project cannot move to
GTK3; ATK has no announcement API at all) and enforces the policy matrix from
`accessibility-observations.md §6`: each `Class` has a coalescing window, a rate
limit, and a minimum verbosity tier. `Urgent` always speaks; `Info` is state the
user cannot otherwise perceive; `Chatter` is a confirmation of something they
just did and is silent at the default tier. Choose the class deliberately.

**A role is a promise about the keyboard.** GTK states this outright, and two
bugs in this repo came from breaking it:

- `adw::ComboRow` hangs combobox semantics on a list row whose popover opens only
  on row activation — Enter goes to the ListBox and Alt+Down reaches nothing. Use
  `gtk::DropDown` (`settings::choice_row`).
- `AdwActionRow::set_activatable_widget` makes that widget **non-focusable** so
  the row is the single tab stop. Correct for a button, fatal for a combobox.

**Focus rules that are not obvious:**

- `grab_focus()` on a `gtk::ListBox` focuses the *box*, leaving its cursor row
  unset; the first Up/Down then finds no cursor, `keynav-failed` fires and focus
  leaves the list. Always use `focus::focus_list`, which focuses a row.
- Initial focus must be claimed **after** the chat list fills, because GTK gives
  start-up focus to the first focusable widget (the search box) while the list is
  still loading over the network.
- A list is one tab stop: Tab moves between regions (tab switcher → search →
  list → history → composer), arrows move within a list, and Left/Right are
  swallowed inside lists because they otherwise reach
  `adw::NavigationSplitView` and look like the row was activated.
- The history list's key controller runs in the **capture** phase, because
  `gtk::ListBox` binds Space and Return at class level and would otherwise open
  a message instead of ticking its check box.

**Roles cannot change at runtime.** Entering or leaving multi-select rebuilds
the message rows so they can be constructed with `AccessibleRole::Checkbox` plus
a `Checked` state — Orca then announces the state itself, and Space really does
toggle it, keeping the role's promise.

**Naming:** `GtkDropDown` renames itself after its selected item, so a `Label`
property never survives; use the `labelled-by` relation to a real label widget.
Dialog fields do the same. Non-standard key maps go in `Description` (GTK asks
for `HELP_TEXT`, but gtk4-rs 0.11 does not bind it and Orca reads `Description`).

`IMPLEMENTATION_STATUS.md` holds the numbered list of these invariants plus every
documented divergence from the design docs. **Read it before changing UI code and
update it when you learn a new one** — that file is how this knowledge survives
between sessions.

## Verifying accessibility work

Tests cover the pure decision layers, not the widget tree. For the tree, launch
the app and inspect it over AT-SPI from Python — this is read-only and does not
disturb the user:

```py
import gi; gi.require_version("Atspi", "2.0")
from gi.repository import Atspi
desktop = Atspi.get_desktop(0)   # find the "lingram" application, then walk it
```

Check: roles, `Label`, and the FOCUSABLE / EXPANDABLE / CHECKED states; that a
row has no duplicate text children; that focus after start-up sits on a chat row.
A `page tab` exposes a `click` action, so tabs can be switched without synthetic
key events.

**Do not inject synthetic key presses** (`xdotool` and friends). It steals the
owner's focus mid-session; they have declined it. This means genuine keyboard
behavior — whether a menu opens, whether Orca speaks — can only be confirmed by
the owner. Say plainly which parts you verified and which need their pass; do not
present reasoning about a widget as if it were an observation.

## Working style that this project expects

- Prefer fixing the *cause*. Several reported "GTK is broken" symptoms were bugs
  in this repo's own focus wiring.
- When TDLib, GTK or libadwaita behavior is uncertain, check the schema, the docs
  or the live tree before writing code around a guess.
- Announce failure. A settings write that silently fails leaves a widget lying
  about server state; every write reports its outcome.
