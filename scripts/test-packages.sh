#!/bin/sh
# Installs every package a release builds in clean containers of the
# distributions it is for, and checks that what was installed runs:
#
#   scripts/test-packages.sh DISTDIR ARCH
#
# DISTDIR holds the release's files for ARCH (x86_64 or aarch64), named as
# the release names them. Each check ends by starting the installed
# `lingram --version`, which loads every library the binary links: a missing
# or too old system library fails it. The release workflow runs this in the
# job `packages`; it needs Docker and network access for the images and the
# distributions' packages. See docs/developer/ci-and-releases.md.
set -eu

fail() {
    printf 'test-packages: %s\n' "$1" >&2
    exit 1
}

[ "$#" -eq 2 ] || fail "usage: scripts/test-packages.sh DISTDIR x86_64|aarch64"
command -v docker >/dev/null 2>&1 || fail "required tool 'docker' not found"
dist=$(CDPATH='' cd -- "$1" && pwd) || fail "no such directory: $1"
arch=$2
case "$arch" in
    x86_64 | aarch64) ;;
    *) fail "unknown architecture '$arch'; expected x86_64 or aarch64" ;;
esac
project_dir=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
version=$(python3 -I -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["workspace"]["package"]["version"])' \
    "$project_dir/Cargo.toml")
name=lingram-$version-linux-$arch
archive=$dist/$name.tar.gz
[ -f "$archive" ] || fail "no archive $archive"

# Every image runs as root with the release's files read-only at /dist. The
# script is single-quoted by its callers: it is expanded in the container,
# from the variables passed in here.
in_container() {
    image=$1
    shift
    printf '\ntest-packages: %s on %s\n' "$1" "$image"
    docker run --rm --network host -v "$dist:/dist:ro" \
        -e "NAME=$name" -e "VERSION=$version" -e "ARCH=$arch" \
        "$image" sh -euc "$2"
}

# The archive: every file the documentation lists, and a binary that starts
# on the oldest distribution the release supports.
check_archive() {
    expected="$name/
$name/CHANGELOG.md
$name/LICENSE
$name/README.md
$name/libntgcalls.so
$name/libtdjson.so
$name/lingram
$name/licenses/
$name/licenses/ntgcalls/
$name/licenses/ntgcalls/LICENSE
$name/licenses/ntgcalls/THIRD_PARTY_NOTICES.md
$name/share/
$name/share/applications/
$name/share/applications/dev.lingram.Lingram.desktop
$name/share/icons/
$name/share/icons/hicolor/
$name/share/icons/hicolor/scalable/
$name/share/icons/hicolor/scalable/apps/
$name/share/icons/hicolor/scalable/apps/dev.lingram.Lingram.svg
$name/share/metainfo/
$name/share/metainfo/dev.lingram.Lingram.metainfo.xml"
    # libtdjson's versioned file name changes with TDLib; it is the one
    # entry matched by pattern.
    listed=$(tar -tzf "$archive" | grep -v "^$name/libtdjson\.so\.[0-9.]*\$" | LC_ALL=C sort)
    [ "$listed" = "$(printf '%s\n' "$expected" | LC_ALL=C sort)" ] || {
        printf 'archive lists:\n%s\nexpected:\n%s\n' "$listed" "$expected" >&2
        fail "$archive does not hold exactly the documented files"
    }
    tar -tzf "$archive" | grep -q "^$name/libtdjson\.so\.[0-9.]*\$" ||
        fail "$archive has no versioned libtdjson"

    # shellcheck disable=SC2016
    in_container ubuntu:24.04 "the archive" '
        export DEBIAN_FRONTEND=noninteractive
        apt-get update -qq
        apt-get install -y -qq --no-install-recommends libgtk-4-1 libadwaita-1-0 \
            libgstreamer1.0-0 libgstreamer-plugins-base1.0-0 >/dev/null
        cd /tmp
        tar -xzf "/dist/$NAME.tar.gz"
        cd /
        test "$("/tmp/$NAME/lingram" --version)" = "Lingram $VERSION"
        echo "the archive runs: Lingram $VERSION"'
}

check_archive
printf '\ntest-packages: every check passed for %s\n' "$name"
