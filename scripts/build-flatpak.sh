#!/bin/sh
# Builds Lingram's Flatpak from a release archive:
#
#   scripts/build-flatpak.sh path/to/lingram-<version>-linux-<arch>.tar.gz
#
# with <arch> x86_64 or aarch64, on a machine of that architecture. It
# writes the OSTree repository target/flatpak/repo, which
# scripts/sign-flatpak.sh signs and publishes, and an unsigned bundle,
# target/flatpak/lingram-<version>-linux-<arch>.flatpak, for the AT-SPI check
# (scripts/check-atspi.sh --flatpak). Nothing is compiled: the Flatpak
# carries the archive's own `lingram`, `libtdjson` and `libntgcalls`
# (compared byte for byte below, invariant 186), and its desktop entry, icon
# and AppStream metadata. The GNOME runtime comes from Flathub when it is
# installed.
#
# Needs flatpak, flatpak-builder, desktop-file-validate (desktop-file-utils),
# appstreamcli (appstream), and gdk-pixbuf's SVG loader (librsvg2-common on
# Debian and Ubuntu), with which flatpak validates the exported icon. The
# release workflow runs it in the job `flatpak`; see
# docs/developer/ci-and-releases.md.
set -eu

fail() {
    printf 'build-flatpak: %s\n' "$1" >&2
    exit 1
}

[ "$#" -eq 1 ] || fail "usage: scripts/build-flatpak.sh lingram-<version>-linux-<arch>.tar.gz"
for tool in flatpak flatpak-builder desktop-file-validate appstreamcli curl sha256sum tar cmp python3 realpath; do
    command -v "$tool" >/dev/null 2>&1 || fail "required tool '$tool' not found"
done
[ -f "$1" ] || fail "no such archive: $1"
archive=$(realpath -- "$1")
project_dir=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$project_dir"

app_id=dev.lingram.Lingram
manifest=packaging/flatpak/$app_id.yml
work=target/flatpak

# The archive's name carries its version, which must be the workspace's: the
# check also holds the metainfo's newest release to it.
name=$(basename -- "$archive" .tar.gz)
case "$name" in
    lingram-*-linux-x86_64) arch=x86_64 ;;
    lingram-*-linux-aarch64) arch=aarch64 ;;
    *) fail "$archive is not named lingram-<version>-linux-<x86_64|aarch64>.tar.gz" ;;
esac
[ "$(flatpak --default-arch)" = "$arch" ] ||
    fail "$archive is for $arch, but this machine builds for $(flatpak --default-arch)"
version=${name#lingram-}
version=${version%-linux-"$arch"}
python3 -I scripts/version.py check --tag "v$version"

mkdir -p "$work"

# Flathub, for the runtime and the SDK. Its .flatpakrepo is pinned by
# checksum because it carries the key every runtime download is verified
# with; flatpak checks the signatures from there on.
flathub=https://dl.flathub.org/repo/flathub.flatpakrepo
flathub_sha256=3371dd250e61d9e1633630073fefda153cd4426f72f4afa0c3373ae2e8fea03a
if ! flatpak remote-list --user --columns=name | grep -qx flathub; then
    curl --fail --location --proto '=https' --proto-redir '=https' --retry 3 \
        --output "$work/flathub.flatpakrepo" "$flathub"
    actual=$(sha256sum "$work/flathub.flatpakrepo")
    actual=${actual%% *}
    [ "$actual" = "$flathub_sha256" ] ||
        fail "SHA-256 mismatch for $flathub: expected $flathub_sha256, got $actual"
    flatpak remote-add --user --if-not-exists flathub "$work/flathub.flatpakrepo"
fi

# The archive unpacked where the manifest's `dir` source expects it, and
# what software centres read from it validated.
rm -rf "$work/release"
mkdir -p "$work/release"
tar -xzf "$archive" -C "$work/release" --strip-components=1
for file in lingram libntgcalls.so share/applications/$app_id.desktop share/metainfo/$app_id.metainfo.xml; do
    [ -f "$work/release/$file" ] || fail "$archive has no $file"
done
desktop-file-validate "$work/release/share/applications/$app_id.desktop"
appstreamcli validate --no-net "$work/release/share/metainfo/$app_id.metainfo.xml"

# rofiles-fuse needs FUSE, which containers and some CI runners lack; it only
# guards the build directory against hard-link writes, and this build writes
# nothing but `install` and `cp` output. The repository starts empty, so it
# holds this build alone.
rm -rf "$work/repo"
flatpak-builder --user --install-deps-from=flathub --disable-rofiles-fuse \
    --force-clean --default-branch=stable --arch="$arch" \
    --state-dir="$work/state" --repo="$work/repo" \
    "$work/build" "$manifest"

# The point of building from the archive: what users run in the Flatpak is
# exactly what the release built, checked and baked its credentials into.
cmp "$work/release/lingram" "$work/build/files/bin/lingram" ||
    fail "the Flatpak's lingram differs from the release archive's"
for library in libntgcalls.so "$(cd "$work/release" && ls libtdjson.so.*)"; do
    cmp "$work/release/$library" "$work/build/files/lib/$library" ||
        fail "the Flatpak's $library differs from the release archive's"
done

bundle="$work/$name.flatpak"
flatpak build-bundle --arch="$arch" --runtime-repo="$flathub" "$work/repo" "$bundle" "$app_id" stable
echo "build-flatpak: wrote $work/repo and $bundle"
