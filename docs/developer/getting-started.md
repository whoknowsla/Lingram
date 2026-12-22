# Getting started

This page takes you from a fresh clone to a running development build. It
covers the Rust toolchain, the system packages, the two native libraries
Lingram needs (TDLib and NTgCalls), Telegram API credentials, the build
commands, and every environment variable the code reads.

## Rust toolchain

The workspace declares its minimum Rust version in `Cargo.toml`:
`rust-version = "1.97"`. An older toolchain is refused by name. The comment
beside it explains the arrangement: the workspace is developed and tested
with that toolchain, while CI installs the newest stable release
(`rustup toolchain install stable` in `.github/workflows/accessibility.yml`,
`.github/workflows/checks.yml` and `.github/workflows/release.yml`). Clippy's `incompatible_msrv` lint keeps
code from using a standard-library item newer than the declared version, so
CI's newer standard library cannot leak into the code.

Because CI runs a newer Clippy than you may have locally, it can report
lints yours does not; see
[clippy differences](troubleshooting.md#clippy-passes-locally-but-fails-in-ci).

The repository also carries `clippy.toml`, which forbids `std::env::set_var`
and `std::env::remove_var`: changing the environment of a running process
races every `getenv` on other threads. The one sanctioned write is in
`crates/tg-gtk/src/main.rs` (`choose_language`), before any thread exists.

## System packages

Lingram needs the development files of GTK 4.14 or later, libadwaita 1.5 or
later and GStreamer 1.20 or later. These floors are set by the version
features in `crates/tg-gtk/Cargo.toml` (`v4_14`, `v1_5`, `v1_20`), and
pkg-config refuses older development files at build time.

### Ubuntu 24.04

The package lists below are copied from the CI workflows, which run on
Ubuntu 24.04.

To build the workspace and run its tests (`.github/workflows/release.yml`,
job `build`). The two plugin sets are for the tests: the voice and
sound-cue tests build real GStreamer pipelines.

```sh
sudo apt-get install -y --no-install-recommends \
  libgtk-4-dev libadwaita-1-dev \
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good
```

To build TDLib from source (`.github/workflows/release.yml`, job `tdlib`):

```sh
sudo apt-get install -y --no-install-recommends \
  gperf cmake ninja-build zlib1g-dev libssl-dev
```

To run the accessibility check as well (`.github/workflows/accessibility.yml`,
which installs everything in one step):

```sh
sudo apt-get install -y --no-install-recommends \
  libgtk-4-dev libadwaita-1-dev \
  libgstreamer1.0-dev libgstreamer-plugins-base1.0-dev \
  python3-gi gir1.2-atspi-2.0 at-spi2-core dbus-x11 xvfb \
  gperf cmake ninja-build zlib1g-dev libssl-dev
```

### Arch Linux

These package names were confirmed by asking pacman which package owns each
required file. Install what you need:

- Toolchain and build tools: `rust` (or a rustup-managed toolchain), `gcc`,
  `git`, `pkgconf`.
- Interface libraries: `gtk4`, `libadwaita`.
- GStreamer: `gstreamer` and `gst-plugins-base-libs` (the libraries, the
  pkg-config files and the `playbin` element), `gst-plugins-base` (the
  `opusenc` and `oggmux` elements voice recording uses, and the ALSA
  elements), `gst-plugins-good` (the `scaletempo`, `level`, `autoaudiosrc`,
  `pulsesink` and `pulsesrc` elements that voice playback, recording and
  device selection use).
- Optional media: `mpv` (provides `libmpv.so.2`, the preferred music and
  video player), `gst-libav` (broader GStreamer codec support), `ffmpeg`
  (needed only for sharing your screen in a video chat), `libpulse`
  (provides `pactl`, which audio routing uses for one fallback path).
- TDLib build: `cmake`, `gperf`, `ninja`, `openssl`, `zlib`.
- NTgCalls setup script: `curl`, `unzip`, `coreutils`.
- Accessibility check: `python-gobject`, `at-spi2-core`, `xorg-server-xvfb`,
  `dbus`.
- A Secret Service for the database encryption key, for example
  `gnome-keyring` (see
  [database encryption](state-and-sessions.md#database-encryption-key)).

## Building TDLib

TDLib is not vendored. Build its JSON interface library, `libtdjson`, into
`third_party/td/tdlib-install/lib`, which is where the build scripts look for
it. `third_party/` is in `.gitignore`. These commands come from `README.md`:

```sh
git clone https://github.com/tdlib/td.git third_party/td
cmake -S third_party/td -B third_party/td/build -DCMAKE_BUILD_TYPE=Release
cmake --build third_party/td/build --target tdjson -j$(nproc)
mkdir -p third_party/td/tdlib-install/lib
cp -P third_party/td/build/libtdjson.so* third_party/td/tdlib-install/lib/
```

CI and releases build one pinned TDLib commit, named by `TD_COMMIT` in
`.github/workflows/release.yml`, `.github/workflows/accessibility.yml` and
`.github/workflows/checks.yml`.
To build what a release links against, check that commit out before running
CMake:

```sh
git -C third_party/td checkout 022d60202e446ad1287b9fb68e687c8a0760788b
```

Keep the `-P` on `cp`: `libtdjson.so` is a symbolic link to the versioned
library, and the binary records the versioned name.

### How the build finds libtdjson

`build-support/tdjson.rs` decides where `libtdjson.so` is linked from. It is
shared by `crates/td-client/build.rs` (which links the library) and
`build-support/dev-rpath.rs` (which gives development binaries a runtime
search path). The candidates, in order:

1. The directory named by `TDJSON_LIB_DIR`, if set.
2. `third_party/td/tdlib-install/lib` in the workspace.

The first candidate that contains `libtdjson.so` is used, as a canonical
absolute path. A candidate whose path is not valid UTF-8, or contains a
comma or a line break, is passed over with a warning, because the path ends
up in linker arguments and Cargo directives. If neither candidate has the
library, the build warns and leaves it to the linker's default search path.

Cargo re-runs the build script when `TDJSON_LIB_DIR` changes, when the chosen
library changes or disappears, and while nothing has been found, so
installing TDLib after a failed first build is noticed on the next build.

## Installing NTgCalls for calls

TDLib carries call signalling but not the WebRTC media. That comes from
NTgCalls, a shared library Lingram loads at run time
(`crates/tg-gtk/src/call_native.rs`). Lingram starts without it; calls then
report that the engine is missing.

`scripts/setup-ntgcalls.sh` installs a pinned build:

- It installs the build for this machine's processor (`uname -m`), x86_64
  or aarch64, or the one `--arch` names; `--dest DIR` installs somewhere
  else, which the release workflow uses for the archive. On any other
  processor it stops and tells you to build NTgCalls yourself and install
  `libntgcalls.so` in `/usr/local/lib` or point `LINGRAM_NTGCALLS_LIB` at it.
- It needs `curl`, `sha256sum`, `unzip` and `install`.
- It downloads NTgCalls 3.0.6 (`ntgcalls.linux-x86_64-shared_libs.zip` or
  `ntgcalls.linux-arm64-shared_libs.zip`) from
  the project's GitHub releases over HTTPS only, retries transient failures,
  and verifies the archive's SHA-256 against the value in the script. The
  binding in `crates/tg-gtk/src/call_native.rs` is written against this
  version's C header, so the script and the binding change together.
- It installs `third_party/ntgcalls/lib/libntgcalls.so` (mode `0755`),
  copying to a temporary name first and renaming it into place, so an
  interrupted run never leaves a truncated library. The archive's `LICENSE`
  and `THIRD_PARTY_NOTICES.md` go beside it, in `third_party/ntgcalls/`.

Where Lingram looks for the library is described in
[loading NTgCalls](media-and-calls.md#loading-ntgcalls).

## Telegram API credentials

A source build needs your own Telegram API credentials: register an
application at <https://my.telegram.org/apps>. None are in the repository.
`.env.example` is the empty template with the two keys, `TELEGRAM_API_ID`
and `TELEGRAM_API_HASH`.

`crates/tg-core/src/config.rs` is the only module that reads credentials. It
tries these sources in order, and the first that has both values wins:

1. Values compiled into the binary from the build environment
   (`option_env!`). This is how release builds receive them. A binary built
   this way always uses them; nothing at run time can override them.
2. `TELEGRAM_API_ID` and `TELEGRAM_API_HASH` in the process environment.
3. A `.env` file at one of these fixed places, most specific first:
   - the file named by `LINGRAM_ENV_FILE`;
   - `$XDG_CONFIG_HOME/lingram/.env` (only if `XDG_CONFIG_HOME` is an
     absolute path), otherwise `~/.config/lingram/.env`;
   - `.env` in the directory that holds the running executable;
   - in debug builds only, `.env` at the root of the workspace the binary
     was compiled from.

A `.env` file is never searched for in the working directory or its
parents. Each candidate is opened once, and read only if that open file is a
regular file owned by the current user and not writable by group or others
(`crates/tg-core/src/private_files.rs`, `is_private` and `read_private`); a
refused file is logged with the reason, never with its contents. The parser
accepts an `export ` prefix, spaces around `=`, single or double quotes, and
a `#` comment after an unquoted value. A value that is blank after trimming
counts as absent.

If no source gives credentials, Lingram creates an empty template at the XDG
path with mode `0600`, prints its path and exits. If a file is already there
but gave nothing usable, the message says so instead of asking you to fill
in a file you already filled in.

## Building and running

Common commands:

```sh
cargo build                      # debug build, target/debug/lingram
cargo run -p tg-gtk              # build and run the debug binary
cargo test --workspace           # the headless test suite
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

The binary target is `lingram` in the `tg-gtk` package
(`crates/tg-gtk/Cargo.toml`). On start it checks credentials, makes the data
directory private, configures TDLib's log and then starts every known
account (`crates/tg-gtk/src/main.rs`). A second launch while Lingram is
running raises the existing window instead of opening another.

## Debug and release builds

The profiles are defined in the workspace `Cargo.toml`:

- `dev` (debug builds): your own crates at optimisation level 0 and fully
  debuggable, while every dependency is built at `opt-level = 2`, because
  unoptimised GTK, GStreamer and serde_json would make a debug session feel
  unlike the shipped program.
- `release`: thin LTO, one code-generation unit per crate, debug information
  stripped. Integer overflow wraps, as Rust's release default does, on
  purpose: a panic inside a GLib callback aborts the whole application.
- `profiling`: the release settings with symbols kept, for `perf` and
  `heaptrack`.

The runtime search path differs between them, and this matters when you run
a binary from the build tree. `build-support/dev-rpath.rs` is the build
script of `tg-core`, `tg-summary` and `tg-gtk`:

- Every Linux build gets the RUNPATH entry `$ORIGIN`, the binary's own
  directory.
- A development build (Cargo's `PROFILE` is `debug` and `OPT_LEVEL` is `0`)
  also gets the absolute path of the TDLib directory found as described
  above. `target/debug/lingram` therefore finds
  `third_party/td/tdlib-install/lib/libtdjson.so` by itself.
- A release build gets `$ORIGIN` and nothing else. The release workflow
  refuses any other RUNPATH (see
  [the release pipeline](ci-and-releases.md#release-workflow)).

So a release binary in `target/release/` looks for `libtdjson.so` only beside
itself or in the system's default library paths. To run one from the build
tree, copy `third_party/td/tdlib-install/lib/libtdjson.so*` (with `cp -P`)
next to it, which is the layout of a release archive, or set
`LD_LIBRARY_PATH` for that run.

`crates/td-client/build.rs` also emits the absolute TDLib path as an rpath,
in every profile, but that reaches only `td-client`'s own test binaries,
which need it; nothing that ships carries it.

## Environment variables

Each variable below is listed with where the code reads it and what it
does.

### Build time

- `TDJSON_LIB_DIR` (`build-support/tdjson.rs`): directory holding
  `libtdjson.so`, tried before `third_party/td/tdlib-install/lib`.
- `TELEGRAM_API_ID`, `TELEGRAM_API_HASH` (`crates/tg-core/src/config.rs`,
  `option_env!`): when set while `tg-core` compiles, they are baked into the
  binary and take precedence over everything at run time. Releases use this.

### Credentials and data locations

- `TELEGRAM_API_ID`, `TELEGRAM_API_HASH` (`crates/tg-core/src/config.rs`,
  `ApiCredentials::load`): credentials from the process environment, used
  when none were baked in.
- `LINGRAM_ENV_FILE` (`crates/tg-core/src/config.rs`,
  `env_file_candidates`): an explicit `.env` file, tried first among the
  files. It must pass the same ownership and permission check.
- `XDG_CONFIG_HOME` (`crates/tg-core/src/config.rs`, `config_env_path`):
  base of the default `.env` location; ignored unless absolute.
- `XDG_DATA_HOME` (`crates/tg-core/src/config.rs`, `data_dir`): base of the
  data directory, `$XDG_DATA_HOME/lingram`, otherwise
  `~/.local/share/lingram`; ignored unless absolute. It holds every account
  database, `accounts.json`, `settings.json` and `tdlib.log`.
- `HOME` (`crates/tg-core/src/config.rs`, `home`): used when the XDG
  variables are absent; without an absolute `HOME`, Lingram reports that
  there is nowhere to keep data and exits.

### Telegram and native libraries

- `LINGRAM_TEST_DC` (`crates/tg-core/src/session/mod.rs`, `Session::start`):
  if set to any value, every client is created with `use_test_dc`, which
  connects to Telegram's test data centre. See
  [testing against the test data centre](testing.md#the-telegram-test-data-centre).
- `LINGRAM_NTGCALLS_LIB` (`crates/tg-gtk/src/call_native.rs`,
  `library_candidates`): path to `libntgcalls.so`, tried before every other
  location.
- `LINGRAM_MPV_LIB` (`crates/tg-gtk/src/mpv.rs`, `library_candidates`): path
  to a libmpv shared library, tried before `libmpv.so.2` and `libmpv.so`.

### Language

- `LANGUAGE`, `LC_ALL`, `LC_MESSAGES`, `LANG`: read through
  `glib::language_names_with_category` in `crates/tg-gtk/src/main.rs` to
  choose the interface language when the user has not chosen one in
  Settings (see [how the language is chosen](localization.md#how-the-language-is-chosen)).
  When the user has chosen one, Lingram writes it to `LANGUAGE` before any
  thread starts, so GTK's own translated words agree.
- `LANG` is also read in `crates/tg-core/src/reducer.rs` (`send_parameters`)
  for TDLib's `system_language_code`, defaulting to `en`.
- `LINGRAM_LANGUAGE` (`crates/tg-gtk/src/main.rs`): read only in fixture
  mode, below. It selects the fixture's language; `en` when unset.

### Testing and accessibility

- `LINGRAM_ATSPI_FIXTURE` (`crates/tg-gtk/src/main.rs`): if present with any
  value, Lingram starts the deterministic, account-free accessibility
  fixture (`crates/tg-gtk/src/atspi_fixture.rs`) instead of the application.
  It creates no TDLib client and makes no network requests. See
  [the AT-SPI fixture](testing.md#the-deterministic-at-spi-fixture).
- `GTK_A11Y`: read by GTK itself, not by Lingram's code.
  `scripts/check_atspi.py` sets `GTK_A11Y=atspi` so GTK uses the AT-SPI
  accessibility backend under Xvfb.

### Logging

- `RUST_LOG` (`crates/tg-gtk/src/main.rs`): the `tracing` filter, read by
  `EnvFilter::try_from_default_env`. When unset or invalid the filter is
  `info,tg_core=debug`. Logs go to standard error. See
  [debugging tips](troubleshooting.md#debugging-tips).

### Desktop integration

These are read to predict how the desktop will treat Lingram, not to
configure it:

- `DISPLAY`, `WAYLAND_DISPLAY`, `PATH` (`crates/tg-gtk/src/call_native.rs`,
  `screen_sharing_support`): screen sharing is offered only in an X11
  session (`DISPLAY` set, `WAYLAND_DISPLAY` unset) with `ffmpeg` on the
  `PATH`. `DISPLAY` is also passed, quoted, to the capture command.
- `GNOTIFICATION_BACKEND`, `GIO_USE_PORTALS`, `SNAP`
  (`crates/tg-gtk/src/notifications.rs`): used to work out which GLib
  notification backend will deliver notifications, and therefore whether
  notification bodies must be escaped as markup.

## Optional tooling

The repository is sometimes navigated with a CodeGraph index, a
tree-sitter-based symbol graph kept in `.codegraph/`. It is optional: nothing
in the build, the tests or CI uses it, and `.codegraph/` is listed in
`.gitignore`. Plain `rg` over `crates/` works for everything this book
describes.
