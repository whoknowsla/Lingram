# Troubleshooting

This page collects the problems developers run into when building, running
and testing Lingram, with the cause and the fix for each. Problems users meet
while using Lingram are in the
[user guide's troubleshooting page](../user-guide/troubleshooting.md).

## TDLib is not found when linking

Symptom: the build ends with a linker error such as
`unable to find library -ltdjson`, after a Cargo warning from `td-client`
saying `libtdjson.so not found in …; leaving it to the linker's default
search path`.

Cause: `build-support/tdjson.rs` found no `libtdjson.so` in `TDJSON_LIB_DIR`
or in `third_party/td/tdlib-install/lib`. The warning lists every candidate
and why it was passed over: no such directory, no `libtdjson` in it, a path
that is not valid UTF-8, or a comma or line break in the path.

Fix:

1. Build TDLib as described in
   [building TDLib](getting-started.md#building-tdlib), making sure the last
   step copies `libtdjson.so*` (with `cp -P`) into
   `third_party/td/tdlib-install/lib`.
2. Or point `TDJSON_LIB_DIR` at a directory that holds `libtdjson.so`.
3. Build again. While no library is found, the build script runs on every
   build, so it notices a library installed since.

## The binary cannot load libtdjson at run time

Symptom: `lingram` starts and immediately fails with
`error while loading shared libraries: libtdjson.so…`.

Cause: the runtime search path. A debug build carries the absolute path of
the TDLib directory it was linked against, but only when built unoptimised
(`PROFILE` is `debug` and `OPT_LEVEL` is `0`; see
`build-support/dev-rpath.rs`). A release build carries only `$ORIGIN`, its
own directory.

Fix:

- Check what the binary carries:
  `readelf -d target/debug/lingram | grep -i runpath`.
- For a release build run from the tree, copy
  `third_party/td/tdlib-install/lib/libtdjson.so*` with `cp -P` next to the
  binary, or set `LD_LIBRARY_PATH` for that run.
- If you moved or rebuilt TDLib since the last build, rebuild Lingram so the
  path is current.

## Sharing a target directory between checkouts breaks the link path

Symptom: after building another clone or a `git worktree` with the same
`CARGO_TARGET_DIR`, this checkout no longer links (`-ltdjson` missing), or
`readelf -d` shows a RUNPATH pointing into the other checkout.

Cause: build-script results are cached in the target directory, and the two
checkouts' packages share them. `td-client`'s build script may then keep the
other checkout's answer, which names that checkout's TDLib, or none, and
Cargo has no reason to run it again.

Fix:

```sh
cargo clean -p td-client
cargo build
```

If the RUNPATH still names the other checkout, clean the crates that use
`build-support/dev-rpath.rs` as their build script as well:
`cargo clean -p tg-core -p tg-summary -p tg-gtk`. To avoid the problem, give
each checkout its own target directory, and set `TDJSON_LIB_DIR` explicitly
when a checkout has no TDLib of its own.

## pkg-config cannot find gtk4, libadwaita or GStreamer

Symptom: a `*-sys` crate's build script fails with a pkg-config error naming
`gtk4`, `libadwaita-1`, `gstreamer-1.0` or `gstreamer-pbutils-1.0`, or
saying the installed version is too old.

Cause: the development files are missing, or older than the floors in
`crates/tg-gtk/Cargo.toml`: GTK 4.14, libadwaita 1.5, GStreamer 1.20.

Fix: install the packages listed in
[system packages](getting-started.md#system-packages). On Ubuntu 24.04 these
are `libgtk-4-dev`, `libadwaita-1-dev`, `libgstreamer1.0-dev` and
`libgstreamer-plugins-base1.0-dev`; on Arch Linux `gtk4`, `libadwaita`,
`gstreamer` and `gst-plugins-base-libs`. If the system's versions are older
than the floors, use a newer distribution; raising or lowering a floor is a
release decision, not a dependency bump.

## GTK starts but no accessibility tree appears

Symptom: an AT-SPI script finds no `lingram` application, or
`scripts/check-atspi.sh` cannot find the fixture window.

Causes and fixes:

- No accessibility bus. AT-SPI needs a D-Bus session bus and `at-spi2-core`.
  Under Xvfb there is no session bus unless you start one;
  `scripts/check-atspi.sh` runs everything inside
  `xvfb-run -a dbus-run-session`, which provides both a display and a
  private session bus. Run the script rather than starting the fixture by
  hand.
- GTK did not use the AT-SPI backend. `scripts/check_atspi.py` sets
  `GTK_A11Y=atspi`; set it yourself when you inspect a manually started
  Lingram under Xvfb.
- Missing tools. The script stops early, with exit code 2, if `cargo`,
  `xvfb-run`, `dbus-run-session`, `python3` or `timeout` is missing, or if
  Python cannot import `Atspi` 2.0 through GI. Install the packages it names.
- A walk that never ends. Each language's check is limited to 180 seconds;
  the script then says which language did not finish.

## Calls report that the media engine is missing

Symptom: starting a call says "Calling needs libntgcalls.so. Run
scripts/setup-ntgcalls.sh, or set LINGRAM_NTGCALLS_LIB." followed by the
loader's errors (`call-native-library-missing`), and Settings > Calls shows
**Call media unavailable**.

Fix:

1. Run `scripts/setup-ntgcalls.sh`. It installs
   `third_party/ntgcalls/lib/libntgcalls.so`, which debug builds look for.
2. For a release build, put `libntgcalls.so` beside the binary, in
   `/usr/local/lib` or `/usr/lib`, or set `LINGRAM_NTGCALLS_LIB` to its path.
3. Restart Lingram.

On anything but Linux on x86_64 or aarch64 the script refuses to install,
because NTgCalls publishes builds for those two only; a library of the wrong
architecture could not load. Build NTgCalls for your machine from its
sources and point `LINGRAM_NTGCALLS_LIB` at the result.

If the loader's report says the library is the wrong version
(`call-native-library-version` or `call-native-library-version-2`), a
library other than NTgCalls 3 was found first, often an old 2.x copy in
`/usr/local/lib`. The binding is written against the 3.0.6 header, and 2.x
exports many of the same names with other signatures, so it is refused
rather than called. Remove it, or point `LINGRAM_NTGCALLS_LIB` at the
library the setup script installed.

If calls work but screen sharing or the engine version is missing, the
library lacks an optional symbol (`ntg_init_presentation`,
`ntg_stop_presentation`, `ntg_get_version`, `ntg_get_state` or
`ntg_on_stream_end_callback`); see
[loading NTgCalls](media-and-calls.md#loading-ntgcalls).

## libmpv does not load

Symptom: Lingram announces "libmpv is unavailable; using GStreamer for media
playback" (`media-mpv-unavailable`), and every video uses the GStreamer
fallback.

Causes and fixes:

- libmpv is not installed, or not under the names Lingram tries
  (`libmpv.so.2`, then `libmpv.so`). Install it (`mpv` on Arch Linux), or set
  `LINGRAM_MPV_LIB` to the library's path.
- The library's client API is not 2.x; Lingram refuses it and logs the
  version it found.
- `LC_NUMERIC` was not `C` when `mpv_create` ran. Lingram forces it before
  every `mpv_create` (`force_c_numeric_locale` in
  `crates/tg-gtk/src/mpv.rs`); if you add another place that creates a
  player, it must do the same, or libmpv refuses for the rest of the session.

Run with `RUST_LOG=info,lingram=debug` to see why libmpv could not be used.
The interface code is compiled as the `lingram` binary crate, so its log
target starts with `lingram`, not `tg_gtk`.

## Credentials errors at start-up

- `Telegram credentials not found. Register an application at
  https://my.telegram.org/apps and put its api_id and api_hash in <path>`,
  where `<path>` is a file name: nothing gave credentials, and Lingram has just created an empty template
  at that path. Fill in both values.
- "… exists but gave no usable api_id and api_hash …": the file is there but
  did not count. Either a value is empty, or the file is not a regular file
  that only you own and only you can write. Check the log line that says why
  the file was refused, then fix the mode with `chmod 600` or the owner.
- "TELEGRAM_API_ID is not a number": the identifier did not parse as an
  integer.
- "HOME is not set, so there is nowhere to keep this account's data": run
  Lingram with an absolute `HOME`.

The messages are in `crates/tg-core/src/config.rs` (`ConfigError`). Remember
that a binary built with credentials in its environment ignores everything
at run time.

## Clippy passes locally but fails in CI

Cause: CI installs the newest stable Rust, whose Clippy can have new or
changed lints, while the workspace is developed against
`rust-version = "1.97"` (`Cargo.toml`). The release workflow runs
`cargo clippy --locked --workspace --all-targets -- -D warnings`, so any new
warning fails the release.

Fix: fix the lint in the code; do not lower `-D warnings`. Clippy's
`incompatible_msrv` lint also works in the other direction: it reports a
standard-library item newer than `rust-version`, so code that compiles on
CI's newer toolchain can still be refused. If a dependency genuinely needs a
newer Rust, raise `rust-version` with it.

## Debugging tips

- **Tracing filter.** Lingram logs to standard error through `tracing`, with
  the filter taken from `RUST_LOG` (`crates/tg-gtk/src/main.rs`). The default
  is `info,tg_core=debug`. Useful settings:
  - `RUST_LOG=debug` for everything at debug level;
  - `RUST_LOG=info,td_client=trace` to see every request's `@type` and
    `@extra` as it is sent;
  - `RUST_LOG=info,lingram::announcer=debug` to see each announcement's
    class and length (never its text). The interface crate's log target is
    `lingram`, the name of the binary it is compiled into.
- **TDLib's log** is `tdlib.log` in the data directory
  (`$XDG_DATA_HOME/lingram`, default `~/.local/share/lingram`), at verbosity
  1 (errors only), up to 8 MiB. Lingram does not raise its verbosity, because
  higher levels write whole requests and updates, message text and phone
  numbers included. If you raise it for your own debugging, do so with a
  throwaway account and delete the log afterwards.
- **A separate data directory.** Set `XDG_DATA_HOME` to an empty directory to
  run with no accounts, or to keep test-data-centre accounts
  (`LINGRAM_TEST_DC=1`) apart from your real ones.
- **The accessibility tree.** Inspect a running Lingram read-only with
  Python's `gi.repository.Atspi`, as described in
  [testing](testing.md#checking-a-live-build).
