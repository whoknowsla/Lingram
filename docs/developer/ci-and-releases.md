# CI and releases

This page describes the GitHub Actions workflows in `.github/workflows/`, the
Dependabot configuration, the dependency audit and its ignore policy, the
release pipeline step by step and every form a release takes, versioning and
the changelog, how to cut a release, and the one-time setup a repository
needs before its first release.

## Rules every workflow follows

- Every action is pinned to a full commit SHA, with its version in a
  trailing comment (for example
  `actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1 # v7.0.1`).
  Dependabot reads the version from the comment and updates both together.
- Checkouts use `persist-credentials: false`.
- Workflow permissions start at `contents: read` (checks, accessibility,
  documentation and audit) or at nothing (release), and a job is given only
  what it needs.
- Every job runs on `ubuntu-24.04`, or for aarch64 in the release on
  `ubuntu-24.04-arm`, whose GTK and libadwaita are exactly the versions
  Lingram requires (`crates/tg-gtk/Cargo.toml`), and has a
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

A second job, `scripts` (10-minute limit), runs ShellCheck 0.12.0, from its
container image pinned by digest, over `scripts/*.sh` and
`packaging/install.sh`, and the release tools' tests,
`python3 -I -m unittest discover -s scripts -p 'test_*.py'`.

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
7. **Display tests**: runs the ignored tg-gtk tests under `xvfb-run` and
   `dbus-run-session`, skipping the probes, measurements and web engine
   tests (see [display tests](testing.md#display-tests)), with the GStreamer
   plugin packages the recorder tests need, and fails unless exactly 15
   passed, because a skip that matches nothing is silent in libtest and a
   renamed test would otherwise go quiet.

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

`.github/workflows/release.yml` builds, tests and publishes every download
of a version, for x86_64 and aarch64. It starts in three ways:

- **A pushed tag** matching `v*`, which is what `scripts/release.sh X.Y.Z`
  pushes together with its release commit. The run builds and publishes
  that tag.
- **Run workflow with publish on**, the button on the workflow's page or
  `scripts/release.sh --remote X.Y.Z`, on `main` only, with the version to
  release. The `bump` job raises `main` to it, commits, tags and pushes, and
  the same run then builds and publishes the tag; a push made with the
  workflow's own token starts no second run.
- **Run workflow with publish off**, a dry run on any branch, or
  `scripts/release.sh --dry-run [BRANCH]`. Everything is built, signed with
  a throwaway key and tested, and nothing is published; the files stay as
  the run's artifacts for seven days.

One run per ref at a time: a re-run or a re-pushed tag waits and is never
cancelled halfway. The top-level permissions are empty, and each job
declares its own. The work is split so that no job holds more than it
needs. While the repository is private, aarch64 is built only when the run
asks for it (`arm64`), since GitHub's arm64 runners are free for public
repositories only, and attestations and Pages, which need a public
repository, are skipped with a notice.

### The jobs

| Job | Runs on | Permissions | Does |
|---|---|---|---|
| `prepare` | x86_64 | none | decides whether the run publishes, and the processors |
| `bump` | x86_64 | `contents: write` | the button's publish only: the release commit and tag |
| `source` | x86_64 | `contents: read` | the commit, the version, the release notes, whether it becomes the latest |
| `tdlib` | each processor | none | TDLib from `TD_COMMIT` |
| `audit` | x86_64 | `contents: read` | `audit.yml` over `Cargo.lock` |
| `build` | each processor | `contents: read` | the gates, the release build, the archive |
| `packages` | each processor | `contents: read` | the deb and the rpm, tested with the install script |
| `flatpak` | each processor | `contents: read` | the Flatpak repository and the AT-SPI check through it |
| `sign` | x86_64 | `contents: read` | the signed repository, bundles and Pages site |
| `check-site` | x86_64 | `contents: read` | the signed site, as a user's Flatpak meets it |
| `publish` | x86_64 | `contents: write`, attestations | `SHA256SUMS`, attestations, the GitHub release |
| `pages` | x86_64 | `pages: write` | the Flatpak repository on GitHub Pages |

`bump` runs in every mode with nothing to do outside the button's publish,
because a skipped job would skip every job after it; its steps carry the
condition instead.

### Job bump

With the button's publish only. Checks out `main` with credentials (the one
checkout that keeps them), installs Rust, downloads the locked crates and
runs `scripts/release.sh --ci X.Y.Z` as `github-actions[bot]`: on `main`,
clean and equal to `origin/main`, with no tag `vX.Y.Z` yet, it raises the
version with `scripts/version.py bump` (or dates the version with
`scripts/version.py date` when it is the current one, never tagged),
commits `chore(release): X.Y.Z`, tags `vX.Y.Z` and pushes both with
`git push --atomic`. It compiles nothing.

### Job source

Checks out the bump commit, or the commit that started the run, and before
hours of building runs `python3 -I scripts/version.py check --tag vX.Y.Z
--notes release-notes.md`. The tag must be `v` followed by exactly the
workspace version: the downloads are named from the tag, while the binary
reports the version, so a mismatch would publish one version under the
other's name. The version's `CHANGELOG.md` section must exist and list
something; it becomes the release notes. Then
`scripts/release-latest.py VERSION TAGS…`, given every existing release
tag, says whether this version becomes the latest: only one with no
pre-release part and at least as new as every release.

### Job tdlib

Runs with no permissions and no secrets (90-minute limit), once per
processor.

1. Install TDLib's build dependencies.
2. Build TDLib from `TD_COMMIT`, fetching only that commit. It is built every
   time and **never restored from the Actions cache**: a tag build can
   restore any cache written on the default branch, and the accessibility
   workflow runs every build script and procedural macro in `Cargo.lock` in a
   job that can write one, so a library stored there could end up in the
   release.
3. Package `tdlib-install` as a tar archive (an artifact upload does not keep
   symbolic links, and `libtdjson.so` is one) and upload it as
   `tdlib-<processor>`, kept for one day.

### Job audit

Calls `audit.yml` with `contents: read`. The build waits for it.

### Job build

Needs `source`, `tdlib` and `audit`; runs with `contents: read` (150-minute
limit), once per processor.

1. Check out the commit `source` named, install the GTK, libadwaita and
   GStreamer development packages and GStreamer's base and good plugin
   sets, which the voice and sound-cue tests need, and unpack TDLib.
2. Install the newest stable Rust with `rustfmt` and `clippy`; on the arm64
   runner, from rustup.rs when the image has no rustup.
3. **Format check** and **Clippy**, on x86_64 only, since neither depends on
   the processor: `cargo fmt --all --check` and
   `cargo clippy --locked --workspace --all-targets -- -D warnings`.
4. **Tests**, on both: `cargo test --locked --workspace`.
5. **Release build (no credentials)**:
   `cargo build --locked --release -p tg-gtk`, and the SHA-256 of
   `target/release/lingram` is kept. Everything is compiled once with no
   secret in any environment, so no dependency's build script ever sees the
   credentials.
6. **Release build (credentials from secrets)**: the same command with
   `TELEGRAM_API_ID` and `TELEGRAM_API_HASH` set from repository secrets in
   this step's environment only. A missing secret fails the build rather than
   shipping a binary that would ask every user for credentials. Cargo
   recompiles only the crates whose `option_env!` reads changed (`tg-core`
   and the crates above it), so what runs with the secrets in its environment
   is `rustc`, the procedural macros those crates expand, and the linker.
7. **Credentials are baked into the binary**: the new digest must differ
   from the first. This proves Cargo noticed the change without the step
   needing the secrets or searching the binary for them.
8. **Assemble the archive**: `scripts/setup-ntgcalls.sh --arch` downloads
   and checks the NTgCalls build for the processor, and
   `scripts/assemble-release.sh` makes the archive (see
   [the archive](#the-archive)).
9. **The archive starts**: the unpacked `lingram --version` must print
   `Lingram X.Y.Z`. The archive is uploaded as `archive-<processor>`.

### Job packages

Needs `build`; runs with `contents: read` (60-minute limit), once per
processor. It installs `dpkg-dev`, `rpm` and Lingram's own runtime
libraries (`dpkg-shlibdeps` names the package of each library the binaries
link by asking the package database), runs
`scripts/build-packages.sh ARCHIVE dist` and copies `packaging/install.sh`
beside them, then runs `scripts/test-packages.sh dist <processor>`, which
in containers:

- unpacks the archive on Ubuntu 24.04 and runs `lingram --version`;
- installs the deb with `apt` on Ubuntu 24.04 and Debian 13, and the rpm
  with `dnf` on Fedora and with `zypper` on openSUSE Leap and Tumbleweed,
  checks that every installed file is the archive's, that the menu entry,
  icon and metainfo are in place, that the install script refuses to
  replace or remove the package's files, runs `lingram --version` from `/`,
  and removes the package;
- runs the install script on Ubuntu as a user with `sudo`, and as root on
  Fedora and Arch Linux (x86_64 only, which is all Arch publishes): the
  libraries installed for real, on Ubuntu under a terminal with no line
  redrawn over itself; a second run that finds nothing to do, clears a
  stale half-written copy and puts back a deleted command and menu entry;
  an older copy replaced; no icon cache made where there was none; a bad
  checksum refused; `--uninstall` keeping the user's data; a prefix with a
  space in it; optional packages that cannot be installed leaving Lingram
  installed; and, as root with no terminal, a refusal to install libraries
  without `--yes`;
- runs it on Ubuntu 22.04 and Alpine, whose C libraries cannot start a
  release, where it must refuse before installing anything and point to
  the Flatpak.

The deb, the rpm and `install.sh` are uploaded as `packages-<processor>`.

### Job flatpak

Needs `build`; runs with `contents: read` and no secrets (60-minute limit),
once per processor (see [the Flatpak](#the-flatpak)).

1. Install `flatpak`, `flatpak-builder`, `desktop-file-utils`, `appstream`,
   `librsvg2-common` (gdk-pixbuf's SVG loader, with which `flatpak`
   validates the exported icon), `ostree`, `gnupg` and the AT-SPI check's
   packages.
2. **Allow user namespaces**: bubblewrap, which every Flatpak build and run
   goes through, needs one, and Ubuntu 24.04 confines them with AppArmor.
3. **Build the Flatpak**: `scripts/build-flatpak.sh` with the archive.
4. **AT-SPI check through the Flatpak**: installs the unsigned bundle for
   the user and runs `scripts/check-atspi.sh --flatpak dev.lingram.Lingram`,
   the accessibility workflow's check in English and Turkish, with the
   fixture started by `flatpak run`, so the tree is the one Orca reaches
   through Flatpak's accessibility bus.
5. **Updates reach an installed copy**: `scripts/test-flatpak-update.sh`
   publishes the repository twice, the second time as a new commit in a new
   repository with no history, as every release does, both signed by a copy
   of `scripts/sign-flatpak.sh` with a key made for the test. It installs
   the first through `packaging/install.sh --flatpak` from the site's
   `lingram.flatpakref`, requires `flatpak update` to bring the second,
   requires a second run of the install script to find it current, and
   starts it.
6. Upload the OSTree repository, tarred, as `flatpak-repo-<processor>`.

### Job sign

Needs `flatpak`; runs with `contents: read` (45-minute limit). It unpacks
every processor's repository and runs `scripts/sign-flatpak.sh --site site
--bundles bundles REPO…`, which merges them into one repository, signs it
and writes the Pages site and the signed bundles (see
[the Flatpak repository](#the-flatpak-repository)). The signing step's
environment holds `FLATPAK_GPG_PRIVATE_KEY` only when the run publishes; a
publishing run without it fails, and a dry run signs with a throwaway key.
The script stops its GnuPG agent and deletes the key when it ends, and
nothing of the project's runs in this job. The bundles are uploaded as
`flatpak-bundles`, and the site as `flatpak-site` and as the Pages
artifact.

### Job check-site

Needs `sign`; runs with `contents: read` (30-minute limit), on a runner
that never held the key, because it starts Lingram.
`scripts/test-flatpak-site.sh` checks the site as a user meets it, under
`dbus-run-session`: it adds the repository from the site's
`.flatpakrepo`, with its address pointed at the local copy, so the key that
file carries must verify the summary; lists Lingram in it; requires the key
to outlast the seven days a dry run keeps its files; installs the signed
x86_64 bundle, which must name the published repository as its origin; and
runs `lingram --version` in it.

### Job publish

Needs `build`, `packages`, `sign` and `check-site`, and runs only when publishing
(20-minute limit). It downloads every archive, package, bundle and
`install.sh`, writes `SHA256SUMS` over them all, and, in a public
repository, signs a provenance attestation for each with
`actions/attest-build-provenance`. Then it runs the runner's own `gh`, not a
third-party action:

```sh
gh release create "v$VERSION" assets/* \
  --repo "$GITHUB_REPOSITORY" --verify-tag \
  --title "Lingram $VERSION" --notes-file release-notes.md \
  --latest="$LATEST" $prerelease
```

The release is titled with the version, and its notes are the version's
`CHANGELOG.md` section. A version with a pre-release part (`1.1.0-rc.1`)
adds `--prerelease`; `--latest` is what `source` decided. The install
script downloads from GitHub's latest release, so an older line's patch
never reaches it. The job compiles nothing, runs none of the project's code
and sees no secret.

### Job pages

Runs only when publishing a version that becomes the latest, in a public
repository; holds only `pages: write` and `id-token: write`. It deploys the
site `sign` made with `actions/deploy-pages`, to the `github-pages`
environment, whose deployment policy admits `main` and `v*` tags. Every
installed Flatpak updates from it.

### The archive

`scripts/assemble-release.sh --binary --tdlib --ntgcalls --arch --out`
makes `lingram-<version>-linux-<processor>.tar.gz`, with `<version>` read
from `Cargo.toml` and `<processor>` `x86_64` or `aarch64`. It unpacks to
one directory of the same name holding:

- `lingram`, the release binary;
- `libtdjson.so*`, copied with symbolic links preserved;
- `libntgcalls.so`, NTgCalls stripped of its debug sections (124 MB to
  about 50 MB) and nothing else;
- `share/applications`, `share/icons/hicolor/scalable/apps` and
  `share/metainfo`, the desktop entry, icon and metainfo;
- `README.md`, `CHANGELOG.md`, `LICENSE`, and `licenses/ntgcalls/` with
  NTgCalls' licence and notices.

Before it writes anything, it refuses an ELF file built for another
processor (`readelf -h`), a binary whose RUNPATH is not exactly `$ORIGIN`,
and a library with any search path but `$ORIGIN` (invariant 99). The
archive is reproducible: sorted names, owner and group 0, every time the
commit's time (or `SOURCE_DATE_EPOCH`), and `gzip -n`.

Every other form is made from this archive and carries its binary and
libraries byte for byte (invariant 186). The binary finds `libtdjson` and
`libntgcalls` beside itself through its `$ORIGIN` RUNPATH, which resolves
through the symbolic link each package puts on the `PATH`.

### The deb and the rpm

`scripts/build-packages.sh ARCHIVE OUTDIR` makes
`lingram_<version>_<amd64|arm64>.deb` and
`lingram-<version>-1.<x86_64|aarch64>.rpm`, a pre-release's `-` becoming
`~` so that it sorts before the release. Both install the archive's files
in `/usr/lib/lingram`, with `/usr/bin/lingram` linking to the binary, the
share files under `/usr/share`, and the licences and documents where each
format puts them.

- The deb's control file is `packaging/deb/control.in`; its `Depends` are
  what `dpkg-shlibdeps` finds for the binaries, the bundled libraries
  excluded, plus GStreamer's base and good plugins; it recommends
  WebKitGTK, libmpv and GStreamer's libav plugin and suggests `ffmpeg`.
  `packaging/deb/copyright` names the three licences.
- The rpm is built with `rpmbuild` from `packaging/rpm/lingram.spec.in`.
  Its requirements are rpm's own soname scan, the bundled libraries
  excluded, plus the plugins as boolean requirements that hold under
  Fedora's and openSUSE's names alike. rpm's stripping and debug packages
  are turned off: they would change the binary.

The script refuses packages whose dependencies do not name GTK, or that
require the bundled libraries from the system.

### The Flatpak

`scripts/build-flatpak.sh ARCHIVE` builds
`packaging/flatpak/dev.lingram.Lingram.yml` from the archive for the
archive's processor, which must be Flatpak's default one, into the OSTree
repository `target/flatpak/repo`, on the branch `stable`, and exports the
unsigned bundle `target/flatpak/lingram-<version>-linux-<processor>.flatpak`.
It validates the archive's desktop entry and metainfo, adds Flathub from a
`.flatpakrepo` pinned by SHA-256 (it carries the key every runtime download
is verified with), builds with `flatpak-builder`, which compiles nothing,
and refuses a build whose `lingram`, `libntgcalls.so` or `libtdjson` differ
byte for byte from the archive's. The manifest turns AppStream composition
off (`appstream-compose: false`): the SDK's composer reads the icon through
glycin, whose loader needs a nested sandbox, a user session bus and
Flatpak's portal, which a runner lacks. The metainfo is installed and
validated as it is.

The manifest follows the GNOME runtime's branch (`runtime-version`) rather
than a commit: the runtime's security updates reach users from Flathub
without a Lingram release, which is the point of using it. A new branch is
taken deliberately, by changing `runtime-version`, once the Flatpak's
AT-SPI check passes on it.

To build and check it locally from a release archive:

```sh
scripts/build-flatpak.sh lingram-<version>-linux-x86_64.tar.gz
flatpak install --user target/flatpak/lingram-<version>-linux-x86_64.flatpak
scripts/check-atspi.sh --flatpak dev.lingram.Lingram
```

### The Flatpak repository

`scripts/sign-flatpak.sh --site DIR --bundles DIR REPO…` pulls every
processor's commit into one archive-mode repository and signs each commit
and the summary with the key in `FLATPAK_GPG_PRIVATE_KEY`, which must match
`packaging/flatpak/dev.lingram.Lingram.gpg` (invariant 187). It writes the
GitHub Pages site:

- `repo/`, the signed repository, with static deltas;
- `lingram.flatpakref`, which `flatpak install --from` takes: the
  application, the branch, the repository's address, its key, and Flathub
  as the source of the runtime;
- `lingram.flatpakrepo`, the repository alone, for `flatpak remote-add`;
- `dev.lingram.Lingram.gpg`, the public key;
- `index.html`, a page saying how to install, update and remove, from
  `packaging/flatpak/index.html.in`;
- `version.txt` and `.nojekyll`.

The bundles it writes are signed and name the repository's address, so a
copy installed from a bundle updates from the repository. The site's
address is `https://whoknowsla.github.io/Lingram`;
`LINGRAM_FLATPAK_URL` overrides it for a fork. Without a key in the
environment it signs with a throwaway key that expires in eight days, past
the seven a dry run keeps its bundles: a bundle signed with an expired key
no longer installs.

### Checksums and provenance

`SHA256SUMS` lists every file the release offers. The install script
checks its download against it, and users can check any file with
`sha256sum --check --ignore-missing SHA256SUMS`. In a public repository
each file also has a provenance attestation, which
`gh attestation verify FILE --repo whoknowsla/Lingram` checks against the
workflow and commit that built it.

### The install script

`packaging/install.sh`, attached to every release, is what
`curl -fsSL https://github.com/whoknowsla/Lingram/releases/latest/download/install.sh | sh`
runs. It is POSIX `sh`, with its body in functions called on the last line.
It first refuses a system whose C library is not GNU's at version 2.39 or
newer (`getconf GNU_LIBC_VERSION`), which could not start a release, and
points to `--flatpak`; and a prefix where the package manager owns
`lib/lingram/lingram` or `bin/lingram`. It finds the newest version from where GitHub's `releases/latest` redirects
(or takes `--version`), downloads the archive and `SHA256SUMS` over HTTPS,
checks the one against the other, and installs into `~/.local`, or
`/usr/local` as root, or `--prefix`: the archive in `lib/lingram`, a link
`bin/lingram`, the menu entry with `Exec=` set to the full path, the icon
and the metainfo. It reads `/etc/os-release` to find `apt`, `dnf`, `pacman`
or `zypper`, names the missing required and optional packages, and installs
them only after asking on `/dev/tty`, with the package manager's output
passed through a pipe, so that it prints plain lines rather than progress
bars. Optional packages that fail leave the install going. A second run
of an installed version writes the command and menu entry again, and with
`--flatpak` updates an installed Flatpak. The rules it keeps are invariant 188;
its user-facing description is the user guide's
[Installation](../user-guide/installation.md#installing-with-the-install-script).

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

`scripts/version.py bump X.Y.Z` raises the version (see
[cutting a release](#cutting-a-release)). `scripts/version.py date
[--date YYYY-MM-DD]` moves the newest release, which must be the current
version, to today or the given day in both `CHANGELOG.md` and the metainfo,
for a version raised on one day and tagged on a later one, as 1.0.0 was; it
refuses a date before the release below it. `scripts/release.sh` runs
whichever of the two applies.

## Cutting a release

Releases are made from `main`, by one command:

```sh
scripts/release.sh 1.1.0
```

Choose the version from what is under `## Unreleased` in `CHANGELOG.md`
(see [what each part means](#what-each-part-of-the-version-means)). The
script:

1. refuses unless `main` is checked out, clean, and the same as
   `origin/main` after a fetch, and the tag `v1.1.0` does not exist yet;
2. raises the version with `scripts/version.py bump 1.1.0`, which refuses a
   version that is not newer and an empty `## Unreleased`, moves the
   entries into a `## 1.1.0 - <today>` section, adds the release to the
   metainfo, sets `version` in `Cargo.toml` and lets Cargo update
   `Cargo.lock` offline; or, when 1.1.0 is already the current version and
   was never tagged, dates it today with `scripts/version.py date`;
3. runs the gates: `cargo fmt --all --check`, Clippy, `cargo test` and the
   release tools' tests (`--skip-checks` leaves them to the workflow);
4. prints the release notes and asks before it changes anything outside
   the working tree (`--yes` does not ask);
5. commits `chore(release): 1.1.0`, tags `v1.1.0` and pushes `main` and the
   tag together with `git push --atomic`, so neither arrives without the
   other;
6. with `gh` installed, follows the release workflow's run until it ends,
   printing one line each time its state changes, never redrawing, and on a
   failure lists the failed jobs and steps.

Interface changes still need `scripts/check-atspi.sh` and a manual pass with
Orca before the release (see [testing](testing.md)); the script does not run
them.

Other ways:

- `scripts/release.sh --remote 1.1.0`, or the Release workflow's **Run
  workflow** button with publish on and the version filled in, does the
  same on GitHub instead: the `bump` job commits, tags and pushes, and the
  run publishes. Nothing is needed locally but `gh`.
- `scripts/release.sh --dry-run [BRANCH]`, or the button with publish off,
  runs the whole workflow on a branch, by default the current one as
  pushed, and publishes nothing. Do one before a release that changes the
  workflow or the packaging; download the run's artifacts to try the
  packages.
- Pushing a tag by hand still works: commit the version raised by
  `scripts/version.py bump`, then
  `git tag -a v1.1.0 -m 'Lingram 1.1.0' && git push origin main v1.1.0`.

If any gate fails, nothing is published. Fix the problem on `main`, delete
the tag locally and on `origin`, and release again, or re-run the failed
jobs when the failure was the runner's. A failed `pages` job after a
successful `publish` can be re-run on its own.

## Setting up a repository for releases

Once per repository, and again only when the signing key changes:

1. Set the secrets `TELEGRAM_API_ID` and `TELEGRAM_API_HASH` to the
   project's Telegram application (`gh secret set`); the build fails
   without them.
2. Make the repository public. GitHub Pages, the free arm64 runners and
   provenance attestations need it; until then releases are x86_64 only
   unless a run asks for aarch64, and installed Flatpaks have nowhere to
   update from.
3. Run `scripts/setup-release-repo.sh`. It makes the Flatpak signing key
   unless it exists, in `~/.local/share/lingram-release/gnupg` (RSA 4096, no
   expiry), exports the private key to
   `~/.local/share/lingram-release/flatpak-signing-key.asc` (mode `0600`),
   copies the public key to `packaging/flatpak/dev.lingram.Lingram.gpg`,
   stores the private key as the secret `FLATPAK_GPG_PRIVATE_KEY`, turns on
   GitHub Pages with the workflow as its source, and limits the
   `github-pages` environment's deployments to `main` and `v*` tags.
   `--key-only` stops after the secret, for a private repository.
4. Commit the public key if it changed, and keep a copy of the private key
   somewhere safe other than this computer: losing it means every installed
   Flatpak has to re-add the repository by hand.
