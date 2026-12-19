#!/bin/sh
# Builds Lingram's Flatpak bundle from a release archive:
#
#   scripts/build-flatpak.sh path/to/lingram-<version>-linux-x86_64.tar.gz
#
# writes target/flatpak/lingram-<version>-linux-x86_64.flatpak. Nothing is
# compiled: the bundle carries the archive's own `lingram` and `libtdjson`
# (compared byte for byte below), the pinned NTgCalls build, and the desktop
# entry, icon and AppStream metadata from packaging/. The GNOME runtime comes
# from Flathub when the bundle is installed.
#
# Needs flatpak, flatpak-builder, desktop-file-validate (desktop-file-utils),
# appstreamcli (appstream), unzip, with which flatpak-builder unpacks the
# NTgCalls archive, and gdk-pixbuf's SVG loader (librsvg2-common on Debian
# and Ubuntu), with which flatpak validates the exported icon. The release workflow runs it in the job
# `flatpak`; see docs/developer/ci-and-releases.md.
set -eu

fail() {
    printf 'build-flatpak: %s\n' "$1" >&2
    exit 1
}

[ "$#" -eq 1 ] || fail "usage: scripts/build-flatpak.sh lingram-<version>-linux-x86_64.tar.gz"
for tool in flatpak flatpak-builder desktop-file-validate appstreamcli unzip curl sha256sum tar cmp python3 realpath; do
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
    lingram-*-linux-x86_64) ;;
    *) fail "$archive is not named lingram-<version>-linux-x86_64.tar.gz" ;;
esac
version=${name#lingram-}
version=${version%-linux-x86_64}
python3 -I scripts/version.py check --tag "v$version"

desktop-file-validate "packaging/$app_id.desktop"
appstreamcli validate --no-net "packaging/$app_id.metainfo.xml"

# One NTgCalls for both ways of getting calls: the manifest must pin what
# scripts/setup-ntgcalls.sh pins.
ntgcalls_version=$(sed -n 's/^version="\(.*\)"$/\1/p' scripts/setup-ntgcalls.sh)
ntgcalls_sha256=$(sed -n 's/^sha256="\(.*\)"$/\1/p' scripts/setup-ntgcalls.sh)
[ -n "$ntgcalls_version" ] && [ -n "$ntgcalls_sha256" ] ||
    fail "could not read the NTgCalls pin from scripts/setup-ntgcalls.sh"
grep -q "/download/v$ntgcalls_version/" "$manifest" && grep -q "sha256: $ntgcalls_sha256\$" "$manifest" ||
    fail "$manifest does not pin NTgCalls $ntgcalls_version with the checksum scripts/setup-ntgcalls.sh names"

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

# The archive unpacked where the manifest's `dir` source expects it.
rm -rf "$work/release"
mkdir -p "$work/release"
tar -xzf "$archive" -C "$work/release" --strip-components=1
[ -f "$work/release/lingram" ] || fail "$archive has no lingram binary"

# rofiles-fuse needs FUSE, which containers and some CI runners lack; it only
# guards the build directory against hard-link writes, and this build writes
# nothing but `install` and `cp` output.
flatpak-builder --user --install-deps-from=flathub --disable-rofiles-fuse \
    --force-clean --default-branch=stable \
    --state-dir="$work/state" --repo="$work/repo" \
    "$work/build" "$manifest"

# The point of building from the archive: what users run in the Flatpak is
# exactly what the release built, checked and baked its credentials into.
cmp "$work/release/lingram" "$work/build/files/bin/lingram" ||
    fail "the Flatpak's lingram differs from the release archive's"

bundle="$work/$name.flatpak"
flatpak build-bundle --runtime-repo="$flathub" "$work/repo" "$bundle" "$app_id" stable
echo "build-flatpak: wrote $bundle"
