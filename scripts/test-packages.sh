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

# What every package must have put in place, run in the container after it
# was installed: the archive's own binary and libraries, byte for byte, a
# `lingram` on PATH that starts through its symbolic link from another
# directory, and the desktop entry, icon and metadata.
# shellcheck disable=SC2016 # expanded in the container
installed_checks='
    mkdir -p /tmp/archive
    tar -xzf "/dist/$NAME.tar.gz" -C /tmp/archive
    for file in lingram libntgcalls.so $(cd "/tmp/archive/$NAME" && ls libtdjson.so.*); do
        cmp "/tmp/archive/$NAME/$file" "/usr/lib/lingram/$file"
    done
    test -L /usr/lib/lingram/libtdjson.so
    test -f /usr/share/applications/dev.lingram.Lingram.desktop
    test -f /usr/share/icons/hicolor/scalable/apps/dev.lingram.Lingram.svg
    test -f /usr/share/metainfo/dev.lingram.Lingram.metainfo.xml
    cd /
    test "$(lingram --version)" = "Lingram $VERSION"
    echo "installed and runs: Lingram $VERSION"
'

# A pre-release part is written with a tilde in both package formats, which
# sorts it before the release it leads up to.
package_version=$(printf '%s' "$version" | tr '-' '~')
case "$arch" in
    x86_64) deb_arch=amd64 ;;
    aarch64) deb_arch=arm64 ;;
esac
deb=lingram_${package_version}_$deb_arch.deb
rpm=lingram-$package_version-1.$arch.rpm

check_deb() {
    [ -f "$dist/$deb" ] || fail "no package $dist/$deb"
    for image in ubuntu:24.04 debian:13; do
        # shellcheck disable=SC2016
        in_container "$image" "the deb" "
            export DEBIAN_FRONTEND=noninteractive
            apt-get update -qq
            apt-get install -y -qq '/dist/$deb' >/dev/null
            $installed_checks
            apt-get remove -y -qq lingram >/dev/null
            ! test -e /usr/bin/lingram
            ! test -e /usr/lib/lingram
            echo 'removed cleanly'"
    done
}

check_rpm() {
    [ -f "$dist/$rpm" ] || fail "no package $dist/$rpm"
    # shellcheck disable=SC2016
    in_container fedora:44 "the rpm" "
        dnf install -y -q '/dist/$rpm' >/dev/null
        $installed_checks
        dnf remove -y -q lingram >/dev/null
        ! test -e /usr/bin/lingram
        echo 'removed cleanly'"
    # zypper refuses an unsigned package unless told: the release's packages
    # are checked by SHA256SUMS and their provenance attestation instead.
    # shellcheck disable=SC2016
    in_container opensuse/leap:16.0 "the rpm" "
        zypper --non-interactive --quiet install --allow-unsigned-rpm '/dist/$rpm' diffutils >/dev/null
        $installed_checks
        zypper --non-interactive --quiet remove lingram >/dev/null
        ! test -e /usr/bin/lingram
        echo 'removed cleanly'"
}

# The install script, as a user of each distribution family runs it: with
# the release's checksums beside the archive, on an image without GTK, so the
# libraries are installed for real through the distribution's package
# manager. The download itself is not exercised here (--archive): the
# release is not published yet when this runs.
# shellcheck disable=SC2016 # expanded in the container
install_script_setup='
    mkdir -p /tmp/release /tmp/archive /tmp/bad
    cp "/dist/$NAME.tar.gz" /tmp/release/
    (cd /tmp/release && sha256sum "$NAME.tar.gz" >SHA256SUMS)
    tar -xzf "/dist/$NAME.tar.gz" -C /tmp/archive
    cp "/dist/$NAME.tar.gz" /tmp/bad/
    printf "%064d  %s\n" 0 "$NAME.tar.gz" >/tmp/bad/SHA256SUMS
    chmod -R a+rX /tmp/release /tmp/archive /tmp/bad
'
# Run as the user the install is for, with PREFIX where it went.
# shellcheck disable=SC2016 # expanded in the container
install_script_checks='
    installer="sh /dist/install.sh --archive /tmp/release/$NAME.tar.gz"
    cd /
    test "$("$PREFIX/bin/lingram" --version)" = "Lingram $VERSION"
    cmp "/tmp/archive/$NAME/lingram" "$PREFIX/lib/lingram/lingram"
    grep -qx "Exec=$PREFIX/bin/lingram" "$PREFIX/share/applications/dev.lingram.Lingram.desktop"
    test -f "$PREFIX/share/icons/hicolor/scalable/apps/dev.lingram.Lingram.svg"
    test -f "$PREFIX/share/metainfo/dev.lingram.Lingram.metainfo.xml"

    # Run again with no terminal and without --yes: nothing to ask, nothing
    # to do, and a half-written copy an interrupted run left is cleared.
    mkdir -p "$PREFIX/lib/lingram.new/left-over"
    $installer </dev/null >/tmp/again.txt 2>&1
    grep -q "already installed" /tmp/again.txt
    ! test -e "$PREFIX/lib/lingram.new"

    # A download that does not match its checksum is never installed.
    if sh /dist/install.sh --archive "/tmp/bad/$NAME.tar.gz" --yes >/tmp/bad.txt 2>&1; then
        cat /tmp/bad.txt; echo "a mismatched checksum was installed"; exit 1
    fi
    grep -q "checksum" /tmp/bad.txt

    # Removing it leaves the accounts and settings alone.
    mkdir -p "$HOME/.local/share/lingram"
    : >"$HOME/.local/share/lingram/keep"
    sh /dist/install.sh --uninstall --prefix "$PREFIX" </dev/null
    ! test -e "$PREFIX/lib/lingram"
    ! test -e "$PREFIX/bin/lingram"
    ! test -e "$PREFIX/share/applications/dev.lingram.Lingram.desktop"
    test -f "$HOME/.local/share/lingram/keep"

    # A prefix with a space in it.
    $installer --prefix "/tmp/with space" --no-deps </dev/null
    test "$("/tmp/with space/bin/lingram" --version)" = "Lingram $VERSION"
    grep -qx "Exec=\"/tmp/with space/bin/lingram\"" "/tmp/with space/share/applications/dev.lingram.Lingram.desktop"
    echo "the install script installs, updates, refuses a bad checksum and uninstalls"
'

check_install_script() {
    [ -f "$dist/install.sh" ] || fail "no install script $dist/install.sh"

    # Ubuntu, as an ordinary user who may use sudo: the libraries come from
    # apt through sudo, Lingram goes to ~/.local.
    # shellcheck disable=SC2016
    in_container ubuntu:24.04 "the install script" "
        export DEBIAN_FRONTEND=noninteractive
        apt-get update -qq
        apt-get install -y -qq --no-install-recommends sudo >/dev/null
        useradd -m tester
        echo 'tester ALL=(ALL) NOPASSWD:ALL' >/etc/sudoers.d/tester
        $install_script_setup
        cat >/tmp/as-user.sh <<'END'
set -eu
NAME=\$1 VERSION=\$2 PREFIX=\$HOME/.local
sh /dist/install.sh --archive /tmp/release/\$NAME.tar.gz --yes
$install_script_checks
END
        su tester -s /bin/sh -c \"sh /tmp/as-user.sh \$NAME \$VERSION\""

    # Fedora and Arch Linux as root: Lingram goes to /usr/local. Without a
    # terminal to ask and without --yes, missing libraries stop the install
    # with the command that installs them, rather than a sudo nobody agreed
    # to.
    for image in fedora:44 archlinux:latest; do
        [ "$image" != archlinux:latest ] || [ "$arch" = x86_64 ] || continue
        # shellcheck disable=SC2016
        in_container "$image" "the install script" "
            if command -v pacman >/dev/null; then pacman -Syu --noconfirm --quiet diffutils >/dev/null; fi
            if command -v dnf >/dev/null; then dnf install -y -q diffutils >/dev/null; fi
            $install_script_setup
            PREFIX=/usr/local
            if sh /dist/install.sh --archive /tmp/release/\$NAME.tar.gz </dev/null >/tmp/first.txt 2>&1; then
                cat /tmp/first.txt; echo 'installed without its libraries'; exit 1
            fi
            grep -q 'no terminal' /tmp/first.txt
            sh /dist/install.sh --archive /tmp/release/\$NAME.tar.gz --yes
            $install_script_checks"
    done
}

check_archive
check_deb
check_rpm
check_install_script
printf '\ntest-packages: every check passed for %s\n' "$name"
