# CI and releases

This page describes the GitHub Actions workflows in `.github/workflows/`, the
Dependabot configuration, the dependency audit and its ignore policy, the
release pipeline step by step, versioning and the changelog, and how to cut
a release.

## Rules every workflow follows

- Every action is pinned to a full commit SHA, with its version in a
  trailing comment (for example
  `actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1`).
  Dependabot reads the version from the comment and updates both together.
- Checkouts use `persist-credentials: false`.
- Workflow permissions start at `contents: read` (checks, accessibility,
  documentation and audit) or at nothing (release), and a job is given only
  what it needs.
- Every job runs on `ubuntu-24.04`, whose GTK and libadwaita are exactly the
  versions Lingram requires (`crates/tg-gtk/Cargo.toml`), and has a
  `timeout-minutes` so a hung step fails instead of running for GitHub's six
  hours.
- Every step that installs system packages has a limit of its own, 15
  minutes, and runs apt with `Acquire::Retries=3` and 30-second network
  timeouts. A package mirror that stops answering would otherwise make apt
  retry every package until the whole job's limit runs out: on 2026-11-11
  the accessibility run for a push to `main` spent all 90 minutes failing to
  resolve the mirror's name.
- TDLib is built from one pinned commit, `TD_COMMIT`
  (`022d60202e446ad1287b9fb68e687c8a0760788b`), set in the checks,
  accessibility and release workflows; change all three together.

## Checks workflow

`.github/workflows/checks.yml` runs on every push to `main`, on every pull
request, and by hand (`workflow_dispatch`). A newer push to the same pull
request cancels the run still going; runs on `main` are each kept.

Its one job, `gates` (90-minute limit), installs the GTK, libadwaita,
GStreamer and TDLib build packages and GStreamer's base and good plugin
sets (the voice and sound-cue tests build real pipelines and fail without
them), restores TDLib from the cache the
accessibility workflow saves (on a miss it builds TDLib for itself and does
not save it), installs the newest stable Rust with `rustfmt` and `clippy`,
and runs the four gates the release runs:

1. `python3 -I scripts/version.py check`, first, since it needs nothing
   installed (see [versioning](#versioning))
2. `cargo fmt --all --check`
3. `cargo clippy --locked --workspace --all-targets -- -D warnings`
4. `cargo test --locked --workspace`

Between the first two it also validates what software centres and the
Flatpak read, `desktop-file-validate packaging/dev.lingram.Lingram.desktop`
and `appstreamcli validate --no-net packaging/dev.lingram.Lingram.metainfo.xml`,
so a broken entry fails when it lands rather than in a release.

A commit that breaks one is therefore caught when it lands on `main`, not
when a release tag is pushed.

## Accessibility workflow

`.github/workflows/accessibility.yml` runs on every push to `main`, on
every pull request, and by hand (`workflow_dispatch`). A newer push to the same pull request cancels the run
still going; runs on `main` are each kept.

Its one job, `atspi` (90-minute limit), runs these steps:

1. **Install system dependencies**: the GTK, libadwaita and GStreamer
   development packages, Python GI with the AT-SPI typelib, `at-spi2-core`,
   `dbus-x11`, `xvfb`, and TDLib's build dependencies (the exact list is in
   [system packages](getting-started.md#ubuntu-2404)).
2. **Restore TDLib** from the Actions cache, under a key that names the TDLib
   commit, the runner image, the architecture and a build-configuration tag
   (`tdlib-<TD_COMMIT>-ubuntu-24.04-<arch>-release-1`). Bump `release-1` when
   the TDLib build configuration changes.
3. **Build TDLib** on a cache miss: fetch only the pinned commit, build
   `tdjson` with CMake and Ninja, and copy `libtdjson.so*` into
   `third_party/td/tdlib-install/lib`.
4. **Save TDLib** to the cache straight after the build, before any crate's
   build script or procedural macro has run, so nothing the job compiles
   later can change the cached library.
5. **Install Rust**: the newest stable toolchain.
6. **Check AT-SPI tree**: `scripts/check-atspi.sh`, which builds `lingram`
   and checks the accessibility fixture's tree in English and in Turkish (see
   [the AT-SPI fixture](testing.md#the-deterministic-at-spi-fixture)).
7. **Widget role tests on a display**: runs
   `cargo test -p tg-gtk -- --ignored widgets::` under `xvfb-run` and
   `dbus-run-session`, and fails if no test ran at all, because a filter that
   matches nothing passes in libtest and a renamed module would otherwise go
   quiet.

This workflow and the checks workflow are the two that run on pull requests
regardless of what changed. Format, Clippy and the full
`cargo test --workspace` are the checks workflow's. Pushing any branch other
than `main` runs neither, so run the gates locally before you push.

## Documentation workflow

`.github/workflows/docs.yml` runs on pushes to `main` and on pull requests
that change `docs/`, `scripts/check-docs.py` or the workflow itself. Its one
job, `books` (10-minute limit), downloads a pinned mdBook release and checks
its SHA-256, runs `python3 -I scripts/check-docs.py`, builds both books, and
builds them a second time to check that the same sources give the same
site.

## Audit workflow

`.github/workflows/audit.yml` checks `Cargo.lock` against the RustSec
advisory database. It runs:

- on pushes to `main` and on pull requests that change `Cargo.lock`, any
  `Cargo.toml`, `.cargo/audit.toml` or the workflow itself;
- every Monday at 06:17 UTC (`cron: "17 6 * * 1"`), because an advisory
  published today is about code that shipped earlier;
- when called by the release workflow (`workflow_call`), and by hand
  (`workflow_dispatch`).

Its concurrency group is per pull request for pull requests and per run for
everything else, so a push to `main`, the schedule and the release gate never
cancel or queue behind one another.

The `cargo-audit` job (20-minute limit):

1. **Install cargo-audit** from source with a pinned toolchain, Rust 1.99.1,
   and `cargo install cargo-audit --locked --version 0.22.2`. No Actions cache
   and no prebuilt binary are used, because this job is the release's
   dependency gate. The toolchain and the cargo-audit version are bumped
   together.
2. **Audit Cargo.lock**: `cargo audit --deny warnings`, so yanked,
   unmaintained and unsound crates fail the job as well as vulnerabilities.
3. **Every ignored advisory still applies**: each ignore in
   `.cargo/audit.toml` must end in a comment naming its crate, and the step
   fails if that crate is no longer in `Cargo.lock`, because `cargo audit`
   never reports an ignore that has stopped matching.

## Dependency audit

`.cargo/audit.toml` is read by `cargo audit` locally and in CI. Its policy,
stated at the top of the file:

- Only informational advisories with no fix available belong there, each
  with the reason and the condition for removing it.
- A vulnerability is never ignored; it is fixed in `Cargo.lock`.
- Each entry names its crate in a trailing comment (`"RUSTSEC-…", # crate`),
  which the audit workflow checks.

Today it ignores three advisories, `RUSTSEC-2026-0370` (`zvariant`),
`RUSTSEC-2026-0371` (`zbus_names`) and `RUSTSEC-2026-0372`
(`zvariant_derive`): those crates are unmaintained as separate crates since
they were folded into zbus 6, and they reach Lingram only through `oo7`, the
secret-store client behind the database key. Each comes out once
`cargo tree -i <crate>` no longer finds it, which needs an `oo7` release on
zbus 6. No code changed for them.

## Release workflow

`.github/workflows/release.yml` runs when a tag matching `v*` is pushed. One
run per tag at a time: a re-run or a re-pushed tag waits and is never
cancelled halfway. The top-level permissions are empty, and each job declares
its own. The work is split so that no job holds more than it needs.

### Job tdlib

Runs with `contents: read` and no secrets (90-minute limit).

1. Install TDLib's build dependencies.
2. Build TDLib from `TD_COMMIT`, fetching only that commit. It is built every
   time and **never restored from the Actions cache**: a tag build can
   restore any cache written on the default branch, and the accessibility
   workflow runs every build script and procedural macro in `Cargo.lock` in a
   job that can write one, so a library stored there could end up in the
   release.
3. Package `tdlib-install` as a tar archive (an artifact upload does not keep
   symbolic links, and `libtdjson.so` is one) and upload it as the artifact
   `tdlib`, kept for one day.

### Job audit

Calls `audit.yml` with `contents: read`. The build waits for it.

### Job build

Needs `tdlib` and `audit`; runs with `contents: read` (120-minute limit).

1. Check out the repository.
2. **Tag matches the version and the changelog**:
   `python3 -I scripts/version.py check --tag "$GITHUB_REF_NAME"`, checked
   before anything is installed or built. The tag must be `v` followed by
   exactly the workspace version: the archive is named from the tag, while
   the binary reports the version, so a mismatch would publish one version
   under the other's name. The version's `CHANGELOG.md` section must exist
   and list something; `--notes` writes it to `release-notes.md`, the
   release notes.
3. Install the GTK, libadwaita and GStreamer development packages, and
   GStreamer's base and good plugin sets, which the voice and sound-cue tests
   need.
4. Download and unpack the `tdlib` artifact into `third_party/td`, and
   install the newest stable Rust with `rustfmt` and `clippy`.
5. **Format check**: `cargo fmt --all --check`.
6. **Clippy**: `cargo clippy --locked --workspace --all-targets -- -D warnings`.
7. **Tests**: `cargo test --locked --workspace`.
8. **Release build (no credentials)**:
   `cargo build --locked --release -p tg-gtk`, and the SHA-256 of
   `target/release/lingram` is kept. Everything is compiled once with no
   secret in any environment, so no dependency's build script ever sees the
   credentials.
9. **Release build (credentials from secrets)**: the same command with
   `TELEGRAM_API_ID` and `TELEGRAM_API_HASH` set from repository secrets in
   this step's environment only. A missing secret fails the build rather than
   shipping a binary that would ask every user for credentials. Cargo
   recompiles only the crates whose `option_env!` reads changed (`tg-core`
   and the crates above it), so what runs with the secrets in its environment
   is `rustc`, the procedural macros those crates expand, and the linker.
10. **Credentials are baked into the binary**: the new digest must differ
    from the first. This proves Cargo noticed the change without the step
    needing the secrets or searching the binary for them.
11. **RUNPATH is exactly $ORIGIN**: read with `readelf -d`.
12. **libtdjson carries no search path beyond $ORIGIN**: every non-link
    `libtdjson.so*` must have no RPATH or RUNPATH, or exactly `$ORIGIN`.
13. **Assemble artifact** (see below), and upload it with
    `release-notes.md` as the artifact `release`, kept for one day.

### Job flatpak

Needs `build`; runs with `contents: read` and no secrets (60-minute limit).
It turns the archive `build` made into a Flatpak bundle, for people who
would rather not install GTK, libadwaita, GStreamer and NTgCalls themselves
(invariant 185).

1. Check out the repository and install `flatpak`, `flatpak-builder`,
   `desktop-file-utils`, `appstream`, `unzip` (with which `flatpak-builder`
   unpacks the NTgCalls archive), `librsvg2-common` (gdk-pixbuf's SVG
   loader, with which `flatpak` validates the exported icon) and the AT-SPI
   check's packages.
2. **Allow user namespaces**: bubblewrap, which every Flatpak build and run
   goes through, needs one, and Ubuntu 24.04 confines them with AppArmor.
3. Download the `release` artifact.
4. **Build the Flatpak**: `scripts/build-flatpak.sh` with the archive. It
   runs the version check against the archive's name, validates the
   desktop entry and the metainfo, requires the manifest to pin the NTgCalls
   version and checksum `scripts/setup-ntgcalls.sh` pins, adds Flathub from
   a `.flatpakrepo` pinned by SHA-256 (it carries the key every runtime
   download is verified with), builds `packaging/flatpak/dev.lingram.Lingram.yml`
   with `flatpak-builder`, which compiles nothing, and refuses a bundle whose
   `lingram` differs byte for byte from the archive's. The bundle is
   `lingram-<version>-linux-x86_64.flatpak`, on the branch `stable`, with
   Flathub named as the place its runtime comes from. The manifest turns
   AppStream composition off (`appstream-compose: false`): the SDK's
   composer reads the icon through glycin, whose loader needs a nested
   sandbox, a user session bus and Flatpak's portal, which a runner lacks.
   The metainfo is installed and validated as it is.
5. **AT-SPI check through the Flatpak**: installs the bundle for the user
   and runs `scripts/check-atspi.sh --flatpak dev.lingram.Lingram`, the
   accessibility workflow's check in English and Turkish, with the fixture
   started by `flatpak run`, so the tree is the one Orca reaches through
   Flatpak's accessibility bus.
6. Upload the bundle as the artifact `flatpak`, kept for one day.

The manifest follows the GNOME runtime's branch (`runtime-version`) rather
than a commit: the runtime's security updates reach users from Flathub
without a Lingram release, which is the point of using it. A new branch is
taken deliberately, by changing `runtime-version`, once the Flatpak's
AT-SPI check passes on it.

To build the bundle locally from a release archive:

```sh
scripts/build-flatpak.sh lingram-<version>-linux-x86_64.tar.gz
flatpak install --user target/flatpak/lingram-<version>-linux-x86_64.flatpak
scripts/check-atspi.sh --flatpak dev.lingram.Lingram
```

### Job publish

Needs `build` and `flatpak`; the only job with `contents: write` (15-minute
limit). It downloads the `release` and `flatpak` artifacts and runs the
runner's own `gh`, not a third-party action:

```sh
gh release create "$GITHUB_REF_NAME" "$ARTIFACT" "$BUNDLE" \
  --repo "$GITHUB_REPOSITORY" --verify-tag \
  --title "Lingram $version" --notes-file release-notes.md $prerelease
```

The release is titled with the version, and its notes are the version's
`CHANGELOG.md` section. A version with a pre-release part (`1.1.0-rc.1`)
adds `--prerelease`, so GitHub never marks it as the latest release.

It compiles nothing, runs none of the project's code and sees no secret.

### Archive layout and naming

The archive is `lingram-<version>-linux-x86_64.tar.gz`, where `<version>` is
the tag without its `v`. It unpacks to one directory of the same name
holding:

- `lingram`, the release binary;
- `libtdjson.so*`, copied with symbolic links preserved;
- `README.md` and `CHANGELOG.md`;
- `LICENSE`. The step refuses to publish if the repository has no
  `LICENSE`, because the GPL travels with every copy of the program.

The binary finds `libtdjson` beside itself through its `$ORIGIN` RUNPATH.
NTgCalls is not in the archive; on the user's machine it is found through
`LINGRAM_NTGCALLS_LIB`, the binary's own directory or the system's library
paths (see [loading NTgCalls](media-and-calls.md#loading-ntgcalls)).

### Checksums

The workflow does not publish a checksum file. The only digests it computes
are the two internal SHA-256 values that prove the credentials changed the
binary; neither is attached to the release.

## Dependabot

`.github/dependabot.yml` configures two ecosystems, both at the repository
root and both weekly:

- `github-actions`: keeps the SHA pins in `.github/workflows` current.
- `cargo`: keeps the crates in `Cargo.lock` current, including fixes nobody
  filed an advisory for.

For both, a seven-day cooldown (`default-days: 7`) holds a fresh release
back, since a compromised release is usually found and pulled within days.
Minor and patch updates arrive together in one pull request per ecosystem
(the groups `actions` and `cargo`); a semver-major update arrives in a pull
request of its own, so one that needs work does not hold the routine ones
back.

## Versioning

Lingram has one version, `version` in `[workspace.package]` of `Cargo.toml`,
inherited by every crate with `version.workspace = true`. It is what the
binary reports: the Settings About page and Telegram's list of active
sessions, through `application_version` in `setTdlibParameters`
(`crates/tg-core/src/reducer.rs`, `send_parameters`). A release tag is `v`
followed by exactly that version, for example `v1.0.0`; the release workflow
triggers on any tag matching `v*` and fails early if the rest does not match.

### What each part of the version means

The version follows [Semantic Versioning 2.0.0](https://semver.org/spec/v2.0.0.html),
`MAJOR.MINOR.PATCH`. Lingram is an application, not a library, so what it
promises is the behaviour its users rely on, and above all the keys and
speech of someone who uses it without sight:

- **Major**: something people rely on stops working the way it did. A
  feature or command is removed; a default shortcut changes or goes; the
  order or wording of a whole narration changes in a way that breaks a
  habit; settings, accounts or downloads need manual action to carry over;
  or the system requirements rise (a newer GTK, libadwaita, GStreamer or
  distribution).
- **Minor**: something is added and everything that worked before still
  works the same way: a feature, a command and its default key, a setting, a
  translation.
- **Patch**: fixes only. Bugs, security and accessibility fixes, and
  dependency updates, with nothing new to learn.

A pre-release is the coming version with a pre-release part, such as
`1.1.0-rc.1`, and is published as a GitHub pre-release. Build metadata
(`+…`) is not used.

### The changelog

`CHANGELOG.md` records every change people using Lingram can notice, newest
first. The change that makes one adds its line under `## Unreleased`, in the
same commit, grouped under `### Added`, `### Changed`, `### Removed`,
`### Fixed` or `### Security`. A release moves those lines into a section of
its own, `## X.Y.Z - YYYY-MM-DD`, which becomes its release notes. Write
entries for the people who use Lingram: what they can now do or hear, not
which module changed. Release notes are shown outside the repository, so an
entry names a file as a path rather than linking to it.

`main` always carries the newest released version: only a release commit
changes `version`. `scripts/version.py check`, the first gate of the checks
workflow and of the release, holds the pieces together:

- the version is SemVer, without build metadata;
- every member inherits it, and `Cargo.lock` records it for every member;
- `CHANGELOG.md` starts with `## Unreleased`, its released sections are
  dated, unique and newest first, the newest one is the version in
  `Cargo.toml`, and it lists something;
- the newest `<release>` in `packaging/dev.lingram.Lingram.metainfo.xml`,
  which software centres and the Flatpak show, is that version on that
  section's date.

## Cutting a release

1. Make sure the repository secrets `TELEGRAM_API_ID` and
   `TELEGRAM_API_HASH` are set; the build fails without them.
2. Choose the new version from what is under `## Unreleased` in
   `CHANGELOG.md` (see [what each part means](#what-each-part-of-the-version-means)),
   and raise it:

   ```sh
   python3 scripts/version.py bump 1.1.0
   ```

   This refuses a version that is not newer and an empty `## Unreleased`.
   It moves the Unreleased entries into a `## 1.1.0 - <today>` section, adds
   the release to the metainfo, sets `version` in `Cargo.toml`, lets Cargo
   update `Cargo.lock` (offline; no dependency changes), and runs the check.
   Read the new section, then commit the four files as
   `chore(release): 1.1.0`.
3. Run the gates locally: `cargo fmt --all --check`,
   `cargo clippy --workspace --all-targets -- -D warnings`,
   `cargo test --workspace` and `scripts/check-atspi.sh`, plus a manual pass
   with Orca for interface changes (see [testing](testing.md)).
4. Once the commit is on `main`, tag it with the matching tag and push the
   tag:

   ```sh
   git tag -a v1.1.0 -m 'Lingram 1.1.0'
   git push origin v1.1.0
   ```

5. Watch the Release workflow. If any gate fails, nothing is published; fix
   the problem and push the tag again (a re-pushed tag waits for any run
   still going).
