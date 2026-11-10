# Introduction to the developer documentation

Lingram is a Telegram client for Linux written in Rust with GTK 4, libadwaita
and TDLib. It is built keyboard-first and screen-reader-first: its primary
user is blind and works with the Orca screen reader and a keyboard only.

This book is for contributors and maintainers who need to understand how the
code is really put together before changing it. Every statement in it is
grounded in the source, and repository paths are given in backticks so that
you can open the file the statement comes from. If you want to use Lingram
rather than work on it, read the
[user guide](../user-guide/introduction.md) instead.

## What the project holds itself to

### Accessibility is a correctness requirement

A feature that cannot be reached with the keyboard, that has no accessible
name, or that cannot be understood without sight is broken, in the same way
that a crash is broken. It is not a polish item to be fixed later. Concretely,
the code follows rules such as these:

- A control that would be refused is not shown at all, rather than shown
  disabled, because a screen-reader user cannot see a button grey out
  (`crates/tg-core/src/group_call.rs`, `VideoChatEntry`).
- Each chat row and message row is one accessible node whose name is the whole
  sentence a listener needs, built in `crates/tg-summary/src/lib.rs`.
- Every spoken announcement goes through one gateway with a deliberate
  politeness class (`crates/tg-gtk/src/announcer.rs`).
- State the user cannot perceive, such as whether the microphone is really
  muted, is reported from what the media engine says it did, never from what
  was requested (`crates/tg-gtk/src/call_native.rs`, `apply_media_control`).

The rules themselves are collected in
[the accessibility rules](accessibility-rules.md); how they are applied is
described in [accessibility architecture](accessibility.md).

### Unigram's behaviour is the reference, not its code

Unigram, the open-source Telegram client for Windows, is the behavioural
reference: how it uses TDLib, in which order it sends requests, what it does
at the edges of a history or a list. Lingram ports those behaviours and cites
Unigram's public source files in comments (for example
`DialogViewModel.IsEndReached` in `crates/tg-core/src/loader.rs`, or
`VoipGroupCall.cs` in `crates/tg-core/src/group_call.rs`). It never copies
Unigram's Windows implementation, and where the Linux platform lacks a
guarantee Unigram relies on, the rule is ported rather than inherited
(`crates/tg-core/src/launch.rs` explains one such case).

### Domain logic stays out of GTK

Only the `tg-gtk` crate knows about GTK. Decisions that could be tested
without a display — what a menu offers, what `Escape` does next, who may
write in a chat, which history page to load — are pure functions in
`tg-core`, and every sentence the interface shows or speaks is built in
`tg-summary` from the catalogs in `tg-i18n`. The crates `td-client`,
`tg-core`, `tg-summary` and `tg-i18n` have no GTK dependency at all
(their `Cargo.toml` files), so they build and test headless.

### Server state is read back, and every write is reported

Settings that Telegram owns are fetched from TDLib each time they are shown,
because another device can change them; only Lingram's own preferences are
kept locally (`crates/tg-core/src/settings.rs`, module comment). The outcome
of a write is announced as it actually happened: a partial success is
reported as partial, and a failure is never presented as success.

## Reading order

Read the pages in this order the first time; it follows the book's table of
contents, and each page assumes the ones before it.

1. [Development environment](getting-started.md): toolchain, system
   packages, TDLib, NTgCalls, API credentials, building and running, and
   every environment variable the code reads.
2. [Repository structure](repository-structure.md): what each top-level
   directory and each crate holds, module by module.
3. [Contributing](contributing.md): how to propose a change.
4. [Architecture overview](architecture.md): the layers, the threads, the
   update flow from TDLib to the screen, and the architecture decisions that
   code comments cite as ADR-1 to ADR-5.
5. [TDLib integration](tdlib.md): the `td-client` crate, request
   correlation, logging rules, and the TDLib pitfalls the code guards
   against.
6. [State, sessions and accounts](state-and-sessions.md): the store, the
   reducer, events, the account registry, start-up, sign-out and shutdown,
   and what is persisted where.
7. [User interface](user-interface.md): how the GTK layer is built.
8. [Media and calls](media-and-calls.md): audio devices, players, voice
   messages, private calls, video chats and screen sharing.
9. [Localization](localization.md): the Fluent catalogs, how text is looked
   up, and how to add a language.
10. [Accessibility architecture](accessibility.md): how names, roles, focus
    and announcements are produced.
11. [Accessibility rules](accessibility-rules.md): the rules every change
    has to keep.
12. [Keyboard shortcuts](keyboard-shortcuts.md): the registry of
    configurable shortcuts and how to add one.
13. [Testing](testing.md): what the test suites cover, how to run them, and
    what still needs a manual pass with Orca.
14. [CI and releases](ci-and-releases.md): the workflows, Dependabot, the
    dependency audit and the release pipeline.
15. [Security](security.md): the security controls as they are
    implemented.
16. [Design decisions and invariants](design-decisions.md): the numbered
    implementation invariants that code comments refer to.
17. [Troubleshooting](troubleshooting.md): build, link and runtime problems
    developers run into.
