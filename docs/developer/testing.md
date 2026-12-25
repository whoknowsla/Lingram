# Testing

This page describes how Lingram is tested: where the tests are, the
isolation rules every test follows, how to run all of them or one, how to
measure coverage and run mutation testing, the diagnostics that are ignored
by default and why they take a process-wide lock, the display tests, the
deterministic accessibility check, what CI runs, how to use Telegram's test
data centre, and what no automated test can prove.

## Where the tests are

- **Unit tests** sit in a `#[cfg(test)] mod tests` at the bottom of the
  module they test, in every crate. This is where nearly all of them are:
  the pure decision functions in `tg-core` (`interaction.rs`, `actions.rs`,
  `loader.rs`, `history.rs`, `permissions.rs`, `group_call.rs` and the rest),
  the narrations in `tg-summary`, the TDLib routing in `td-client`, and the
  helpers in `tg-gtk` that can be tested without a display.
- **Integration tests** are in `crates/*/tests/`:
  - `crates/td-client/tests/clients.rs`: real TDLib clients, before any
    parameters are set and so with no network, are answered in the order
    asked and closed at shutdown.
  - `crates/td-client/tests/shutdown.rs`: the TDLib receive thread can be
    joined.
  - `crates/tg-core/tests/shutdown.rs` and
    `crates/tg-core/tests/shutdown_before_start.rs`: process-wide teardown,
    including a runtime nothing had started.
  - `crates/tg-core/tests/files_are_created_private.rs`: no production
    source creates a file or a directory except through
    `tg_core::private_files`.
  - `crates/tg-i18n/tests/catalogs.rs` and `crates/tg-i18n/tests/wording.rs`:
    the catalog checks described in
    [localization](localization.md#what-the-tests-enforce).
  - `crates/tg-i18n/tests/language_choice.rs`: the chosen language is the
    one every thread reads, and one the build does not ship is refused.

Each shutdown test, and `clients.rs`, which shuts the runtime down at its
end, is the only test in its binary, and must stay so: the TDLib runtime and
the tg-core runtime are process-wide and never start again after shutdown,
and Cargo runs the tests of one binary in parallel, so a second test there
would fail at random. `language_choice.rs` is alone in its binary for the
same reason: the language is process-wide, and changing it beside other
tests would change their wording under them. The td-client integration tests share their deadline
helper through `crates/td-client/tests/common/mod.rs`.

Shared test helpers live in one place per crate rather than being copied
into each test module:

- `tg-core`'s `test-support` feature, which `tg-gtk` and `tg-summary`
  enable only as a dev-dependency, and which `tg-core` enables for its own
  integration tests through a dev-dependency on itself. It provides
  `tg_core::private_files::Scratch`, an owner-only directory with a random
  name that is removed when dropped; the constructors `types::test_user`,
  `types::test_chat` and `types::test_message`, which set every field a
  test does not name to its default; and `test_support::block_on`, which
  runs a future to completion or gives up at a deadline. Inside
  `tg-core`, `StoreWriter::for_test` gives a store and its writer, and
  `Session::refusing` a session whose every request fails at once
  (`td_client::TdHandle::refusing`, from td-client's `test-support`
  feature), for the paths that must say a request failed.
- `crates/tg-gtk/src/test_support.rs`: `pump_until`, which runs a main
  context until a condition holds or a deadline passes, and
  `with_private_context`, which runs a test on a main context of its own,
  so it never needs the process-default one `gtk::init` holds. For display
  tests: `list_window`, a presented window with a list of named rows;
  `open_one_item_menu` and `close_menu`, which open a row's menu and close
  it, waiting until it lets go of the list so the window can be destroyed;
  `wired_keys` and `capture_keys`, which find the capture-phase key
  controller the code under test added; `press`, which emits that
  controller's `key-pressed` signal in process; and `accessible_label_is`,
  which compares a widget's accessible Label through GTK's own test API.

## Isolation rules

Cargo runs a binary's tests in parallel threads, developers and coverage
builds run whole suites side by side, and CI runs them on a clean machine
with an empty home. A test that passes only alone, only from one directory
or only on its author's machine reports nothing. So every test:

- writes only into a directory of its own: `Scratch` in tg-core and the
  crates above it; in tg-i18n and td-client, which sit below tg-core, a
  name with the process id and the time in it, removed by a drop guard so
  a failed assertion still cleans up. Never a fixed path under `/tmp` or
  `CARGO_TARGET_TMPDIR`;
- passes whatever the working directory is (Cargo uses the package
  directory; a test binary run by hand may be anywhere). Reach files
  through `env!("CARGO_MANIFEST_DIR")`, never a relative path;
- leaves the process environment alone (`clippy.toml` refuses
  `std::env::set_var` and `remove_var`). What a test needs from the
  environment, it takes as an argument;
- waits for an observable event with a deadline, never for a fixed time: a
  fixed sleep is too short on a loaded machine and wasted on an idle one;
- passes in any language and time zone: user-visible text is compared with
  `t!`, and times are computed from explicit inputs;
- reads log lines only after deciding again whether they reach its
  subscriber. `tracing` decides that once per line of code, for every
  thread, and another test that first reaches the same line while
  `tracing::subscriber::with_default` is installing this test's subscriber
  leaves the line skipped for it. So a test that reads what was logged
  reaches every line once, calls `tracing::callsite::rebuild_interest_cache`
  with its subscriber in place, and reads only what the second pass logs
  (`td-client`'s `no_log_line_carries_what_a_request_or_an_answer_holds`,
  `tg-gtk`'s `a_panic_while_logging_stays_inside_the_guard`). A line no
  other test reaches needs none of this.

These are checked by running the already-built test binaries in random
order, several suites at once, one thread at a time, from other
directories, and under another environment. Stable test binaries accept
the unstable `--shuffle` option when `RUSTC_BOOTSTRAP=1` is set for that
run only (nothing is built with it):

```sh
cargo test --workspace --no-run      # prints each test binary's path
cd crates/tg-core && RUSTC_BOOTSTRAP=1 ../../target/debug/deps/tg_core-HASH \
    -Z unstable-options --shuffle --shuffle-seed 7
```

Repeat that with other seeds, with eight copies running at once, with
`--test-threads=1`, from the workspace root and from an empty directory,
and with `LANGUAGE=tr`, `TZ=Pacific/Kiritimati`, `TZ=America/Adak`, and
`HOME` and the `XDG_*` directories pointing at an empty directory.
`--report-time` (same `RUSTC_BOOTSTRAP=1` condition) prints how long each
test took.

## Running tests

The headless suite needs TDLib (the `td-client` tests and the shutdown
tests create clients and use `td_execute`), but no display, no GTK session
and no network:

```sh
cargo test --workspace                 # everything that is not ignored
cargo test -p tg-core                  # one crate
cargo test -p tg-core attach_flags_follow_900s_rule   # tests whose name contains this
cargo test -p tg-gtk -- --ignored widgets::           # ignored tests matching a filter
```

The filter is a substring of the test's path, such as
`history::tests::attach_flags_follow_900s_rule`; a module name followed by
`::` selects that module's tests.

## Coverage

`scripts/coverage.sh [OUTDIR]` builds every test with
`-C instrument-coverage` into its own target directory (`OUTDIR/target`,
default `target/coverage/target`), runs `cargo test --workspace`, and
writes a per-file report (`OUTDIR/report.txt`) and an lcov file
(`OUTDIR/lcov.info`) for an editor or `genhtml`. It prints the lines and
regions covered per crate.

It needs `llvm-profdata` and `llvm-cov` from an LLVM that reads rustc's
profile format: `rustup component add llvm-tools` installs matching ones,
or `LLVM_PROFDATA` and `LLVM_COV` can name others (a distribution's LLVM
that is newer than rustc's often cannot read the profiles).

The inline `mod tests` modules are counted as code, so the percentages are
for comparing one run with another, not absolute. tg-gtk's figure is low
because its widgets are exercised by the display tests and the AT-SPI
check, neither of which this script runs. No CI job measures coverage and
there is no threshold: a number to reach invites tests written for the
number.

## Mutation testing

[cargo-mutants](https://mutants.rs) changes the code one small edit at a
time (a condition inverted, a return value replaced, an operator swapped)
and runs that package's tests against each edit. An edit that no test
notices is *missed*: the tests do not check what that code decides.
`.cargo/mutants.toml` limits it to the four crates without GTK and builds
with the `mutants` profile from `Cargo.toml` (the test profile without
debug information).

```sh
cargo install --locked cargo-mutants
export TDJSON_LIB_DIR="$PWD/third_party/td/tdlib-install/lib"
cargo mutants --list | wc -l                       # how many mutants there are
cargo mutants -f crates/tg-core/src/permissions.rs # one file
cargo mutants -f crates/tg-core/src/permissions.rs --re 'send_rights'  # one function
```

Some mutants make a test allocate without end (a loop that no longer
advances, pushing forever), and one such test reached 40 GB. On a desktop
that brings in the kernel's out-of-memory killer, and systemd then stops
the whole terminal the run was started from. So run anything longer than a
single file in its own memory-limited unit, from a clean worktree of the
commit under test (cargo-mutants copies the working tree as it is,
uncommitted changes included):

```sh
git worktree add --detach ../lingram-mutants HEAD
systemd-run --user --unit=lingram-mutants --working-directory="$PWD/../lingram-mutants" \
    -p MemoryMax=40G -p MemorySwapMax=0 -p OOMPolicy=continue \
    --setenv=PATH="$PATH" --setenv=TDJSON_LIB_DIR="$TDJSON_LIB_DIR" \
    sh -c 'exec cargo mutants -j 6 --output /tmp/lingram-mutants > /tmp/lingram-mutants.log 2>&1'
```

A test the limit kills counts as caught, and `OOMPolicy=continue` keeps
the run going. `--iterate` in the same command retests only what was
missed last time. The worktree has its own sources but cargo-mutants
builds each copy in a target directory of its own, so it shares nothing
with the checkout's `target/`.

`TDJSON_LIB_DIR` is needed because cargo-mutants builds in copies of the
tree that leave out what `.gitignore` names, `third_party/` included.
`.cargo/mutants.toml` lists only exclusions, so `-f` narrows a run to the
files named. The
results are in `OUTPUT/mutants.out/`: `missed.txt` lists the surviving
edits, `caught.txt` the ones a test noticed. A new test for a missed
mutant is proven by running the `-f … --re …` line again and seeing it
reported as caught. Some mutants are equivalent (the edit changes nothing
observable, such as a capacity hint), and those are left missed.

`timeout.txt` mixes two different things. A mutant whose tests ran out of
time made them loop, which counts as caught. A mutant whose build ran out
of time was never tested at all: `outcomes.json` shows its last phase as
`Build`. Rerun those alone, one job at a time, before counting them, with
`cargo mutants -j 1 -f FILE --re 'FUNCTION'`.

No CI job runs it: a full run takes hours.

## Ignored diagnostics and process globals

Some tests are marked `#[ignore]` with a reason, and run only when asked for
with `--ignored`. They fall into four groups:

- **Display tests** (`"requires a display"`), in `crates/tg-gtk/src/widgets.rs`,
  `focus.rs`, `menu.rs`, `keymap.rs`, `calls.rs`, `media.rs`, `chat_view.rs` and
  `app.rs`. Keys and clicks reach them as the controller's own signal,
  emitted in the test's process (`test_support::press`): nothing is sent to
  the display. The two teardown tests
  (a conversation view, and a whole account surface) start a TDLib client on a
  database directory they cannot create, so the client is never given
  parameters and reaches no network; the surface's also loads the installed
  NTgCalls, as its call coordinators do.
- **Optional runtime tests** that need libmpv (`mpv.rs`, one of them also a
  display) or initialise GStreamer (`voice.rs`).
- **Machine diagnostics** that initialise the installed NTgCalls engine or
  print this machine's real call devices (`call_native.rs`), or check the
  sound devices this machine offers in Settings (`audio.rs`). Their outcome
  depends on the hardware, and on a machine with none they check nothing.
- **Web engine tests** that need WebKitGTK 6.0, a display and a session
  bus: `webkit.rs` reads back the hardening of a view, and
  `web_window_live_tests.rs` drives the real web window against a loopback
  HTTPS server (Python 3 and OpenSSL; the certificate is trusted for that
  window's session alone) and walks and presses the accessibility tree from
  a second process, as a screen reader does. It checks the bridge, frames
  from another origin, downloads, plain HTTP, an untrusted certificate,
  closing, a mini app's events carrying no click (against a control that
  must), the page's own questions and an Instant View article, prints
  every observation, and fails once all have run. Run it with
  `--nocapture` to see them; `LINGRAM_WEB_LIVE_TREE=1` also prints the
  tree.
- **Measurements** that time something rather than check it: native-callback
  polling cost (`calls.rs`), binding NTgCalls or libmpv once versus each time
  (`call_native.rs`, `mpv.rs`), and parsing a message page by hand versus with
  serde (`crates/tg-core/src/types.rs`).

Every test that touches a process-global resource takes
`process_globals::lock()` first (`crates/tg-gtk/src/process_globals.rs`).
The Rust test harness runs every test in one process on a thread of its own,
even with `--test-threads=1`, and two of the things these tests use exist
once per process:

- **GTK and the default main context.** gtk-rs records the thread that first
  calls `gtk::init` and panics if any other thread calls it, and `gtk::init`
  acquires the default main context for good, so no other thread can acquire
  it afterwards.
- **The dynamically loaded media libraries.** One measurement really unloads
  libmpv, which breaks any player another test holds open; NTgCalls carries
  its own GLib and is opened with `RTLD_DEEPBIND`, so opening it while libmpv
  is starting a player breaks the player.

Overlapping either pair fails whichever test loses the race, and the failure
moves between tests like flakiness. `lock` is a plain mutex, not reentrant:
code holding it must not call `lock` or `with_gtk` again. A poisoned lock is
adopted, so one failed test does not fail every later one.

For the same reason, code under test must not depend on the process-default
main context: player timers attach to the thread-default context instead
(`attach_tick` in `crates/tg-gtk/src/mpv.rs`).

## Display tests

A test that needs GTK runs its body through `process_globals::with_gtk`,
which sends it to the process's one long-lived GTK thread, initialises GTK
there and holds the lock while it runs:

- A panic in the body (a failed assertion) is caught on the GTK thread, so
  the thread survives for the next test, and re-raised on the test's own
  thread, so the test still fails with its own message.
- A body that has not answered within 120 seconds fails its test, and every
  later display test then fails at once rather than queue behind it, since
  GTK cannot be started again on another thread.

Display tests need a display and an accessibility bus. CI runs the 16 that
need nothing else; locally, add the web engine's view test if WebKitGTK 6.0
is installed (17):

```sh
# as CI does
xvfb-run -a dbus-run-session -- cargo test -p tg-gtk -- --ignored \
    --skip measure_ --skip probe_ --skip installed_libmpv \
    --skip webkit:: --skip web_window::live_tests
# with WebKitGTK 6.0
xvfb-run -a dbus-run-session -- cargo test -p tg-gtk -- --ignored \
    --skip measure_ --skip probe_ --skip installed_libmpv \
    --skip web_window::live_tests
```

The skipped ones are the probes and measurements below, which need real
devices, NTgCalls or libmpv, and the live web window test, which needs
WebKitGTK, OpenSSL and an accessibility registry the session bus can
start. CI checks that exactly 16 passed, so adding or removing a display
test means changing that count in `.github/workflows/accessibility.yml`.

## The deterministic AT-SPI fixture

Unit tests cannot prove what the accessibility tree looks like. The fixture
does, without a Telegram account and without network access.

- **`crates/tg-gtk/src/atspi_fixture.rs`** builds a fixed window titled
  "Lingram Accessibility Fixture", with sample chats, a message history, a
  poll, a payment form, video and audio players, the composer and the
  keyboard shortcut settings, using the real builders where it can. It
  creates no TDLib client. It is entered when `LINGRAM_ATSPI_FIXTURE` is set
  to any value (`crates/tg-gtk/src/main.rs`); ordinary start-up never reaches
  it. Its language comes from `LINGRAM_LANGUAGE`, defaulting to English.
- **`scripts/check-atspi.sh`** checks its tools first (`cargo`, `xvfb-run`,
  `dbus-run-session`, `python3`, `timeout`, and Python's AT-SPI bindings),
  builds `lingram` and takes the executable's path from Cargo's own messages,
  so a stale binary elsewhere is never checked. It then runs the check under
  `xvfb-run -a dbus-run-session`, once with `LINGRAM_LANGUAGE=en` and once with
  `tr`, each limited to 180 seconds, and says which language failed. With
  `--flatpak APP_ID` it builds nothing and checks the installed Flatpak,
  started with `flatpak run`, which the release does for its bundle.
- **`scripts/check_atspi.py`** waits up to ten seconds for the X server to
  accept connections (on CI the first fixture once found Xvfb not yet
  listening), starts the binary with `GTK_A11Y=atspi` and
  `LINGRAM_ATSPI_FIXTURE=1`, finds the fixture window, waits until the tree
  settles, and walks it.

What the check asserts in every language:

- the tree is bounded (at most 240 nodes);
- every focusable node has an accessible name, unless it is inside a named
  composite control;
- nothing but a real combo box is expandable, because Orca appends
  "collapsed" to any expandable node.

In English it also asserts:

- the required nodes exist by name, among them **Navigation menu**,
  **Search chats**, **Chat list**, **Search messages**, **Message history**,
  **Poll answers**, **Vote**, the card fields, the player controls,
  **Attach**, **Emoji picker**, **Message**, **Shortcut categories** and
  **Reset all shortcuts**;
- the inactive account surface does not leak into the tree;
- each row narration is a single node, and decorative row content does not
  appear in the tree;
- the poll exposes two radio buttons whose checked state matches the chosen
  answer;
- the card validation problem is a live status;
- the reason a chat cannot be written in is one focusable text field, named
  **Message**, that cannot be edited;
- lists and controls describe their keys: the one-tab-stop instruction, the
  message search shortcut, the emoji picker's category keys, the comments
  key on a channel post, the playback and player keys;
- the playback speed control is a combo box;
- the language chooser is one combo box named **Language** whose
  description says a change applies when Lingram restarts;
- the clock chooser is one combo box named **Time format** showing
  **Follow the system**.

In Turkish it asserts that none of a list of names the real builders give in
English survives, and that the language chooser is one combo box named
**Dil** showing **Türkçe**.

The check never injects keyboard events. It reads roles, names, states and
descriptions only.

## Tests in CI

- **`.github/workflows/accessibility.yml`**, on pushes to `main` and on pull
  requests, runs `scripts/check-atspi.sh` and the 17 display tests that need
  no hardware, NTgCalls, libmpv or WebKitGTK under Xvfb, and fails unless
  exactly that many passed.
- **`.github/workflows/checks.yml`**, on pushes to `main` and on pull
  requests, runs `cargo fmt --all --check`,
  `cargo clippy --locked --workspace --all-targets -- -D warnings` and
  `cargo test --locked --workspace`, and, in its `scripts` job, ShellCheck
  over every shell script and the release tools' tests
  (`python3 -I -m unittest discover -s scripts -p 'test_*.py'`).
- **`.github/workflows/release.yml`** runs the same three gates again before
  every release build, the tests on both processors, and then tests what it
  made: `scripts/test-packages.sh` installs and starts the archive, the deb,
  the rpm and the install script in distribution containers, the Flatpak's
  AT-SPI check runs through `flatpak run`,
  `scripts/test-flatpak-update.sh` installs from a signed site's
  flatpakref and updates to a next release, and
  `scripts/test-flatpak-site.sh` adds the signed repository and installs
  the signed bundle.

The release's package tests need Docker and run locally too, given a
directory holding the archive, the packages and `install.sh`:

```sh
scripts/build-packages.sh dist/lingram-<version>-linux-x86_64.tar.gz dist
cp packaging/install.sh dist/
scripts/test-packages.sh dist x86_64
```

Name some of `archive`, `deb`, `rpm` and `install-script` after the
processor to run only those.

Pushing a branch other than `main` runs neither workflow, so run the gates
yourself before pushing. The other ignored tests are never run in CI; run
the ones related to your change by hand. Details are in
[CI and releases](ci-and-releases.md).

## The Telegram test data centre

Set `LINGRAM_TEST_DC` to any value to create every client with TDLib's
`use_test_dc` parameter, which connects to Telegram's test servers instead of
production (`crates/tg-core/src/session/mod.rs`, `Session::start`). Test
accounts are separate from real ones and can be created and thrown away for
manual testing. Use a separate data directory as well, for example by
setting `XDG_DATA_HOME` to a scratch directory, so test accounts never share
`accounts.json` or database directories with your real ones.

## Checking a live build

To confirm what a change looks like to a screen reader in the real
application, inspect the running Lingram's accessibility tree read-only with
Python's AT-SPI bindings:

```python
import gi
gi.require_version("Atspi", "2.0")
from gi.repository import Atspi

desktop = Atspi.get_desktop(0)
for i in range(desktop.get_child_count()):
    app = desktop.get_child_at_index(i)
    if app and app.get_name() == "lingram":
        print(app.get_role_name(), app.get_child_count())
```

From the application node, walk the children and check roles, names,
descriptions and states such as `FOCUSABLE`, `EXPANDABLE` and `CHECKED`; that
no row's text is duplicated in its children; and that focus lands where it
should, for example on a chat row at start-up. Reading the tree this way does
not move focus or disturb the user.

## What automated tests cannot prove

The unit tests prove decisions, the catalog tests prove wording, and the
fixture proves the shape of one fixed tree. None of them proves:

- **What Orca actually says**, in which order, and whether an announcement is
  heard or cut off. GTK, AT-SPI and Orca versions differ between machines,
  and CI runs the GTK 4.14 of Ubuntu 24.04, which may be older than yours.
- **Behaviour with a live account**: real chats, real history paging, real
  calls, notifications and the secret store.
- **Keyboard behaviour end to end**: that a key reaches the handler you expect
  in every context and that focus goes where it should afterwards.

So every change to the interface needs a manual pass with Orca, keyboard
only, on a live account, before it is merged: open the affected surface,
reach every control with the keyboard, listen to what is said, and check that
failures are announced. When you report on a change, say which parts you
observed with Orca, which you only reasoned about, and which still need that
manual pass.

## No synthetic key injection

Tests and checks never inject synthetic key presses or pointer events, with
`xdotool` or anything else. Injected input steals focus from whatever the
person at the machine is doing, and for a screen-reader user that means
losing their place. The fixture check reads the tree only, and keyboard and
speech behaviour are confirmed by a person using the keyboard and Orca.
