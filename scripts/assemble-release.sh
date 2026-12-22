#!/bin/sh
# Assembles a release archive from a release build:
#
#   scripts/assemble-release.sh --binary target/release/lingram \
#       --tdlib third_party/td/tdlib-install/lib --ntgcalls DIR \
#       --arch x86_64|aarch64 --out DIR
#
# writes DIR/lingram-<version>-linux-<arch>.tar.gz, where <version> is the
# workspace version. --ntgcalls names what scripts/setup-ntgcalls.sh
# installed (lib/libntgcalls.so, LICENSE, THIRD_PARTY_NOTICES.md). Every
# other form of the release (the Flatpak, the deb, the rpm and the install
# script) is made from this archive, and carries its `lingram` and
# `libtdjson` byte for byte (invariant 186). The release workflow runs it in
# the job `build`; see docs/developer/ci-and-releases.md.
set -eu

fail() {
    printf 'assemble-release: %s\n' "$1" >&2
    exit 1
}

binary='' tdlib='' ntgcalls='' arch='' out=''
while [ "$#" -gt 0 ]; do
    [ "$#" -ge 2 ] || fail "$1 needs a value"
    case "$1" in
        --binary) binary=$2 ;;
        --tdlib) tdlib=$2 ;;
        --ntgcalls) ntgcalls=$2 ;;
        --arch) arch=$2 ;;
        --out) out=$2 ;;
        *) fail "unknown option '$1'" ;;
    esac
    shift 2
done
[ -n "$binary" ] && [ -n "$tdlib" ] && [ -n "$ntgcalls" ] && [ -n "$arch" ] && [ -n "$out" ] ||
    fail "usage: scripts/assemble-release.sh --binary FILE --tdlib DIR --ntgcalls DIR --arch x86_64|aarch64 --out DIR"
for tool in readelf strip tar gzip python3; do
    command -v "$tool" >/dev/null 2>&1 || fail "required tool '$tool' not found"
done

case "$arch" in
    x86_64) machine='Advanced Micro Devices X86-64' ;;
    aarch64) machine='AArch64' ;;
    *) fail "unknown architecture '$arch'; expected x86_64 or aarch64" ;;
esac

project_dir=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
version=$(python3 -I -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["workspace"]["package"]["version"])' \
    "$project_dir/Cargo.toml")
name=lingram-$version-linux-$arch
library=$ntgcalls/lib/libntgcalls.so

[ -f "$binary" ] || fail "no binary at $binary"
[ -f "$library" ] || fail "no libntgcalls.so at $library; run scripts/setup-ntgcalls.sh --arch $arch --dest $ntgcalls"
ls "$tdlib"/libtdjson.so.* >/dev/null 2>&1 || fail "no libtdjson.so.* in $tdlib"
# The GPL travels with every copy of the program it covers, and the LGPL with
# the call library.
for notice in "$project_dir/LICENSE" "$ntgcalls/LICENSE" "$ntgcalls/THIRD_PARTY_NOTICES.md"; do
    [ -f "$notice" ] || fail "$notice is missing; refusing to publish without it"
done

# Built for the architecture the archive is named for: a mixed-up artifact
# would otherwise publish a program that cannot start under the other's name.
same_machine() {
    readelf -h "$1" | grep -q "Machine:[[:space:]]*$machine\$" ||
        fail "$1 is not built for $arch"
}

# A shipped search path must not leave the installation directory (invariant
# 99): anything beyond `$ORIGIN` is a directory some other local user may be
# able to write to. The binary needs exactly `$ORIGIN`, to find libtdjson
# and libntgcalls beside it; the libraries need none.
search_path() {
    readelf -d "$1" | sed -n 's/.*(R\(UN\)\{0,1\}PATH).*\[\(.*\)\]/\2/p'
}
same_machine "$binary"
# shellcheck disable=SC2016 # the literal text $ORIGIN, never expanded
[ "$(search_path "$binary")" = '$ORIGIN' ] ||
    fail "$binary has the search path '$(search_path "$binary")'; it must be exactly \$ORIGIN"
for shared in "$tdlib"/libtdjson.so.* "$library"; do
    [ -L "$shared" ] && continue
    same_machine "$shared"
    # shellcheck disable=SC2016 # the literal text $ORIGIN, never expanded
    case "$(search_path "$shared")" in
        '' | '$ORIGIN') ;;
        *) fail "$shared has a search path outside \$ORIGIN: $(search_path "$shared")" ;;
    esac
done

mkdir -p "$out"
staging=$(mktemp -d)
trap 'rm -rf "$staging"' EXIT
root=$staging/$name
mkdir -p "$root/share/applications" "$root/share/icons/hicolor/scalable/apps" \
    "$root/share/metainfo" "$root/licenses/ntgcalls"
install -m 0755 "$binary" "$root/lingram"
cp -P "$tdlib"/libtdjson.so* "$root/"
# NTgCalls is published with its debugging information, more than half of
# its 120 MB; it is left out of the copy users download. The exported
# interface the binding loads is untouched.
strip --strip-debug -o "$root/libntgcalls.so" "$library"
chmod 0755 "$root/libntgcalls.so"
install -m 0644 "$project_dir/packaging/dev.lingram.Lingram.desktop" "$root/share/applications/"
install -m 0644 "$project_dir/packaging/dev.lingram.Lingram.svg" "$root/share/icons/hicolor/scalable/apps/"
install -m 0644 "$project_dir/packaging/dev.lingram.Lingram.metainfo.xml" "$root/share/metainfo/"
install -m 0644 "$project_dir/README.md" "$project_dir/CHANGELOG.md" "$project_dir/LICENSE" "$root/"
install -m 0644 "$ntgcalls/LICENSE" "$ntgcalls/THIRD_PARTY_NOTICES.md" "$root/licenses/ntgcalls/"

# Ordered, owned by root and dated by the commit, so the same inputs give
# the same archive.
epoch=${SOURCE_DATE_EPOCH:-$(git -C "$project_dir" log -1 --format=%ct 2>/dev/null || date +%s)}
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$epoch" \
    -C "$staging" -cf - "$name" | gzip -9n >"$out/$name.tar.gz"
printf 'assemble-release: wrote %s\n' "$out/$name.tar.gz"
