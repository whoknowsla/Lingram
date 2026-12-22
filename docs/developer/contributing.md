# Contributing

This page is the complete contributor guide. The repository's
`CONTRIBUTING.md` is its short version.

## The standard a change is held to

Lingram's primary user is blind and drives the application with Orca and a
keyboard. A change is correct only if everything it adds can be reached by
keyboard, has an accessible name and the right role, and tells the user
what happened. A change that looks right but cannot be reached, named or
understood without sight is a bug, and is reviewed as one.

The same standard applies to honesty about server state: every write to
Telegram reports its outcome, and a failure is announced. Nothing may imply
that the server holds a state it does not.

## Where code belongs

The workspace is layered, and the layers are enforced by what each crate
depends on. See [Repository structure](repository-structure.md) and the
[Architecture overview](architecture.md) for the details; in short:

- `td-client` is the TDLib FFI and nothing else.
- `tg-core` holds sessions, the store and reducer, and every decision the
  interface makes, as pure functions with unit tests. It never depends on
  GTK.
- `tg-summary` produces every sentence that describes Telegram content:
  row narration, previews, durations, sizes and announcements.
- `tg-i18n` holds the wording, in Fluent catalogs.
- `tg-gtk` is the only crate that knows GTK. Its callbacks call `tg-core`
  decisions rather than containing them.

`td-client`, `tg-core` and `tg-summary` must build and test without GTK.
Never touch a GTK widget off the GTK main thread.

## Coding conventions

- Formatting is `rustfmt` with its defaults; there is no `rustfmt.toml`.
- `cargo clippy --workspace --all-targets -- -D warnings` must be clean.
  `clippy.toml` forbids `std::env::set_var` and `remove_var`, because
  changing the environment races other threads' reads of it; the one
  sanctioned write happens in `crates/tg-gtk/src/main.rs` before any thread
  exists.
- Before adding a TDLib request, read its definition in
  `third_party/td/td/generate/scheme/td_api.tl`. Never guess a field name,
  a type or a permission. TDLib's `int64` fields arrive as JSON strings;
  read them with `types::parse_int64`. Requests such as
  `setChatPermissions` replace a whole object: read the current object and
  change only the fields you mean to change. [TDLib integration](tdlib.md)
  lists the other pitfalls.
- Every sentence the user hears or reads comes from the English catalog in
  `crates/tg-i18n/locales/en/`, and every English message needs its Turkish
  translation in `locales/tr/` (a test enforces this). Text that describes
  Telegram content is built in `tg-summary`. See [Localization](localization.md).
- Announcements go through `crates/tg-gtk/src/announcer.rs`, with a class
  chosen deliberately. See [Accessibility architecture](accessibility.md).
- A new keyboard shortcut is one entry in the `commands!` registry in
  `crates/tg-core/src/shortcuts.rs`. See [Keyboard shortcuts](keyboard-shortcuts.md).
- Files and directories the client creates are created private from the
  start with `tg_core::private_files`, not `std::fs::create_dir_all` or
  `File::create`.
- Secrets (passwords, login codes, card data) stay in `Zeroizing` buffers,
  and requests that carry them are sent with `TdHandle::send_secret`. Never
  log a request payload or the text of an announcement. See
  [Security](security.md).
- Every `extern "C"` callback runs its body inside `ffi::guard` so that a
  panic never unwinds into C.
- Explain why each new `unsafe` block is sound in a `// SAFETY:` comment.

## Tests

Put decisions in `tg-core` functions and test them there; that is where most
of the suite lives. Interface changes also need the deterministic AT-SPI
check, `scripts/check-atspi.sh`, and, for anything an automated test cannot
show, a pass with Orca. Never drive the application with synthetic key
events (`xdotool` and similar) to test it. [Testing](testing.md) explains
the suite, the fixture and what each can prove.

Before opening a pull request, run:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
scripts/check-atspi.sh            # for interface changes
python3 scripts/check-docs.py     # for documentation changes
python3 scripts/version.py check  # for CHANGELOG.md or version changes
```

On a pull request, CI runs the version check, formatting, clippy and the
full test suite (the checks workflow), the AT-SPI check, `cargo audit` when
the dependency files change, and the documentation check when `docs/`
changes. Run them yourself before opening a pull request all the same. CI's
Rust is the newest stable release, which can report lints a slightly older
local toolchain does not. [CI and releases](ci-and-releases.md) describes
each workflow.

## Commits

- Make each commit one logical change that builds and passes the tests.
- Write the subject in the [Conventional Commits](https://www.conventionalcommits.org/)
  form `type(scope): summary`, in the imperative, at most 72 characters.
  Types: `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci`,
  `style`, `chore`. The scope is the module or area, such as `composer`,
  `calls`, `settings`, `i18n` or `td-client`.
- In the body, explain why the change is needed and anything a reviewer
  cannot see from the diff: the TDLib behaviour it relies on, the rule it
  keeps.

An illustration of the form (not a real change):

```text
fix(composer): keep formatting when an edit is cancelled

Cancelling an edit restored the draft from its plain text, so bold and
links typed before the edit were lost. The draft is now restored from
the formatted text TDLib returned.
```

## Pull requests

A pull request description says what changed, why, and how it was verified,
including which checks ran and what was confirmed with Orca. Say plainly
what you could not verify; a reviewer can then check it.

Review pays particular attention to:

- keyboard reachability and Tab order, accessible names and roles, and that
  rows are read as one sentence ([Accessibility rules](accessibility-rules.md));
- the order Escape unwinds in, and where focus lands after every action;
- what is announced, with which class, and that failures are announced;
- TDLib request shapes against the schema;
- the invariants in [Design decisions and invariants](design-decisions.md)
  that the change touches.

## Documentation

Documentation changes go in the same pull request as the code they
describe.

- A change users can notice updates the [User Guide](../user-guide/introduction.md),
  and adds a line under `## Unreleased` in `CHANGELOG.md` (see
  [the changelog](ci-and-releases.md#the-changelog)). A changed or added key updates
  [Keyboard shortcuts](../user-guide/keyboard-shortcuts.md). A feature that
  is not finished is described in
  [Limitations](../user-guide/limitations.md), never as working.
- A new rule the code must keep is recorded in the developer documentation:
  an accessibility rule in [Accessibility rules](accessibility-rules.md), any
  other invariant in [Design decisions and invariants](design-decisions.md)
  under the next free number. Numbers are never reused, and code comments
  cite them as "invariant N".

Writing conventions for both books:

- British English, matching the interface.
- One `#` title per page; headings in sentence case, never skipping a level.
  Screen-reader users move through pages by heading.
- Name controls by their accessible name and role, exactly as the English
  catalog spells the name, and say how to reach them by keyboard. Never
  rely on position, colour or icons alone.
- Write keys as `Ctrl+Shift+A`, `Escape`, `Enter`, `Page Up`, in backticks.
  Give keyboard procedures as numbered steps.
- Use descriptive link text and relative links. From one book to the other,
  link `../developer/page.md` or `../user-guide/page.md`; link to a book's
  first page as `introduction.md`. Refer to repository files outside
  `docs/` by path in backticks, since the built book cannot link to them.
- Explain any diagram fully in prose.

Build the books and check them as described in the repository's
`docs/README.md`.
