#!/bin/sh
# Installs every package a release builds in clean containers of the
# distributions it is for, and checks that what was installed runs:
#
#   scripts/test-packages.sh DISTDIR ARCH [CHECK...]
#
# DISTDIR holds the release's files for ARCH (x86_64 or aarch64), named as
# the release names them. Each check ends by starting the installed
# `lingram --version`, which loads every library the binary links: a missing
# or too old system library fails it. The release workflow runs this in the
# job `packages`; it needs Docker and network access for the images and the
# distributions' packages. CHECK names some of archive, deb, rpm and
# install-script to run only those; all four run by default. See
# docs/developer/ci-and-releases.md.
set -eu

fail() {
    printf 'test-packages: %s\n' "$1" >&2
    exit 1
}

[ "$#" -ge 2 ] || fail "usage: scripts/test-packages.sh DISTDIR x86_64|aarch64 [archive|deb|rpm|install-script...]"
command -v docker >/dev/null 2>&1 || fail "required tool 'docker' not found"
dist=$(CDPATH='' cd -- "$1" && pwd) || fail "no such directory: $1"
arch=$2
case "$arch" in
    x86_64 | aarch64) ;;
    *) fail "unknown architecture '$arch'; expected x86_64 or aarch64" ;;
esac
shift 2
checks=${*:-archive deb rpm install-script}
for check in $checks; do
    case "$check" in
        archive | deb | rpm | install-script) ;;
        *) fail "unknown check '$check'; expected archive, deb, rpm or install-script" ;;
    esac
done
wants() {
    case " $checks " in *" $1 "*) return 0 ;; *) return 1 ;; esac
}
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

    # The install script never replaces or removes what the package manager
    # installed.
    if sh /dist/install.sh --uninstall --prefix /usr </dev/null >/tmp/guard.txt 2>&1; then
        cat /tmp/guard.txt; echo "the install script removed the package'"'"'s files"; exit 1
    fi
    grep -q "package manager" /tmp/guard.txt
    if sh /dist/install.sh --archive "/dist/$NAME.tar.gz" --prefix /usr --no-deps </dev/null >/tmp/guard.txt 2>&1; then
        cat /tmp/guard.txt; echo "the install script replaced the package'"'"'s files"; exit 1
    fi
    grep -q "package manager" /tmp/guard.txt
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
        ! test -e /usr/lib/lingram
        echo 'removed cleanly'"
    # zypper refuses an unsigned package unless told: the release's packages
    # are checked by SHA256SUMS and their provenance attestation instead.
    # shellcheck disable=SC2016
    # Leap is the oldest openSUSE the release supports, Tumbleweed the one
    # that changes first.
    for image in opensuse/leap:16.0 opensuse/tumbleweed:latest; do
        # shellcheck disable=SC2016
        in_container "$image" "the rpm" "
            zypper --non-interactive --quiet install --allow-unsigned-rpm '/dist/$rpm' diffutils >/dev/null
            $installed_checks
            zypper --non-interactive --quiet remove lingram >/dev/null
            ! test -e /usr/bin/lingram
            ! test -e /usr/lib/lingram
            echo 'removed cleanly'"
    done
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

    # No icon cache where there was none: GTK would trust it over icons
    # other programs add later.
    ! test -e "$PREFIX/share/icons/hicolor/icon-theme.cache"

    # Run again with no terminal and without --yes: nothing to ask, nothing
    # to do, and a half-written copy an interrupted run left is cleared.
    mkdir -p "$PREFIX/lib/lingram.new/left-over"
    $installer </dev/null >/tmp/again.txt 2>&1
    grep -q "already installed" /tmp/again.txt
    ! test -e "$PREFIX/lib/lingram.new"

    # Running it again puts back a missing command and menu entry.
    rm "$PREFIX/bin/lingram" "$PREFIX/share/applications/dev.lingram.Lingram.desktop"
    $installer </dev/null >/tmp/again.txt 2>&1
    grep -q "already installed" /tmp/again.txt
    test "$("$PREFIX/bin/lingram" --version)" = "Lingram $VERSION"
    grep -qx "Exec=$PREFIX/bin/lingram" "$PREFIX/share/applications/dev.lingram.Lingram.desktop"

    # An older copy is replaced, and nothing of it is left beside the new one.
    rm "$PREFIX/lib/lingram/lingram"
    printf "#!/bin/sh\necho Lingram 0.9.0\n" >"$PREFIX/lib/lingram/lingram"
    chmod 755 "$PREFIX/lib/lingram/lingram"
    $installer </dev/null >/tmp/update.txt 2>&1
    grep -q "Installed Lingram $VERSION" /tmp/update.txt
    cmp "/tmp/archive/$NAME/lingram" "$PREFIX/lib/lingram/lingram"
    ! test -e "$PREFIX/lib/lingram.old"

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
        # ffmpeg cannot be installed, as when another repository's ffmpeg
        # conflicts with the distribution's.
        printf 'Package: ffmpeg\\nPin: release *\\nPin-Priority: -1\\n' >/etc/apt/preferences.d/no-ffmpeg
        $install_script_setup
        cat >/tmp/as-user.sh <<'END'
set -eu
NAME=\$1 VERSION=\$2 PREFIX=\$HOME/.local
# On a terminal, as a person runs it: everything it and the package manager
# print is plain lines, with no progress bar redrawn over itself, which a
# screen reader would read again and again.
script -qec \"sh /dist/install.sh --archive /tmp/release/\$NAME.tar.gz --yes\" /tmp/first.txt </dev/null
if perl -ne 'exit 1 if /\\r(?!\\n)/' /tmp/first.txt; then :; else
    cat -A /tmp/first.txt | grep -m5 '\\^M[^\$]'; echo 'the install printed a line redrawn over itself'; exit 1
fi
$install_script_checks

# Optional packages that fail to install leave Lingram installed, and say so.
printf 'y\\n' | script -qec \"sh /dist/install.sh --archive /tmp/release/\$NAME.tar.gz --prefix /tmp/optional\" /tmp/optional.txt
grep -q 'could not be installed' /tmp/optional.txt
test \"\$(/tmp/optional/bin/lingram --version)\" = \"Lingram \$VERSION\"
END
        su tester -s /bin/sh -c \"sh /tmp/as-user.sh \$NAME \$VERSION\""

    # A system whose C library is too old, or not GNU's, is told to use the
    # Flatpak before anything is installed.
    for image in ubuntu:22.04 alpine:latest; do
        # shellcheck disable=SC2016
        in_container "$image" "the install script refusing this system" "
            $install_script_setup
            if sh /dist/install.sh --archive /tmp/release/\$NAME.tar.gz --yes </dev/null >/tmp/old.txt 2>&1; then
                cat /tmp/old.txt; echo 'installed where it cannot run'; exit 1
            fi
            cat /tmp/old.txt
            grep -q 'GNU C library' /tmp/old.txt
            grep -q -- '--flatpak' /tmp/old.txt
            ! test -e /usr/local/lib/lingram"
    done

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

if wants archive; then check_archive; fi
if wants deb; then check_deb; fi
if wants rpm; then check_rpm; fi
if wants install-script; then check_install_script; fi
printf '\ntest-packages: every check passed for %s\n' "$name"
