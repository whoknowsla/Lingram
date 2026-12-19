#!/bin/sh
# Lingram's installer. Run it with:
#
#   curl -fsSL https://github.com/whoknowsla/Lingram/releases/latest/download/install.sh | sh
#
# or, to pass options:
#
#   curl -fsSL https://github.com/whoknowsla/Lingram/releases/latest/download/install.sh | sh -s -- --help
#
# It downloads the newest release archive for this machine, checks it
# against the release's SHA256SUMS, installs Lingram under ~/.local (or
# /usr/local when run as root), adds it to the application menu, and offers
# to install the system libraries it needs with the distribution's package
# manager, asking first. Running it again updates Lingram. --uninstall
# removes it and keeps your accounts and settings; --flatpak installs the
# Flatpak instead. Everything it prints is plain text, one sentence a line.
#
# The whole script is one function called on its last line, so a download
# cut short runs nothing, and no command it starts can read the rest of the
# script from standard input. See docs/user-guide/installation.md, and
# invariant 188 in docs/developer/design-decisions.md.
set -eu

main() {
    repository=whoknowsla/Lingram
    flatpakref=https://whoknowsla.github.io/Lingram/lingram.flatpakref
    app_id=dev.lingram.Lingram

    prefix='' version='' mode=install assume_yes=false check_deps=true archive=''
    while [ "$#" -gt 0 ]; do
        case "$1" in
            --prefix) need_value "$@"; prefix=$2; shift 2 ;;
            --prefix=*) prefix=${1#*=}; shift ;;
            --version) need_value "$@"; version=${2#v}; shift 2 ;;
            --version=*) version=${1#*=}; version=${version#v}; shift ;;
            --archive) need_value "$@"; archive=$2; shift 2 ;;
            --archive=*) archive=${1#*=}; shift ;;
            --uninstall) mode=uninstall; shift ;;
            --flatpak) mode=flatpak; shift ;;
            --yes | -y) assume_yes=true; shift ;;
            --no-deps) check_deps=false; shift ;;
            -h | --help) usage; return 0 ;;
            *) fail "unknown option '$1'. Run it with --help to see the options." ;;
        esac
    done

    umask 022
    if [ -z "$prefix" ]; then
        if [ "$(id -u)" -eq 0 ]; then
            prefix=/usr/local
        else
            [ -n "${HOME:-}" ] || fail "HOME is not set, so there is no ~/.local to install into. Choose a place with --prefix."
            prefix=$HOME/.local
        fi
    fi
    case "$prefix" in
        /*) ;;
        *) prefix=$(pwd)/$prefix ;;
    esac
    family=$(detect_family)

    case "$mode" in
        uninstall) uninstall ;;
        flatpak) install_flatpak ;;
        install) install_release ;;
    esac
}

usage() {
    cat <<'EOF'
Installs Lingram, a Telegram client for the keyboard and the Orca screen reader.

Usage: install.sh [options]

Options:
  --prefix DIR    Install under DIR. The default is ~/.local, or /usr/local
                  when run as root.
  --version X     Install version X instead of the newest.
  --yes           Install missing system libraries without asking.
  --no-deps       Do not check or install system libraries.
  --uninstall     Remove Lingram. Your accounts and settings are kept.
  --flatpak       Install the Flatpak instead, which updates with your other
                  Flatpak applications.
  --archive FILE  Install from a release archive already downloaded.
  --help          Print this help.

Running it again updates Lingram to the newest version.
EOF
}

say() {
    printf '%s\n' "$*"
}

fail() {
    printf 'Lingram installer: %s\n' "$*" >&2
    exit 1
}

need_value() {
    [ "$#" -ge 2 ] || fail "$1 needs a value."
}

# Asks a yes or no question on the terminal, even when the script itself
# arrives on standard input. Answers 0 for yes and 1 for no; with no
# terminal at all, 2.
ask() {
    question=$1 default=$2
    # In a subshell, and with a regular command: a failed redirection on a
    # special built-in such as : would end the whole script.
    if ! (true </dev/tty) 2>/dev/null; then
        return 2
    fi
    if [ "$default" = yes ]; then hint='[Y/n]'; else hint='[y/N]'; fi
    printf '%s %s ' "$question" "$hint" >/dev/tty
    read -r answer </dev/tty || answer=''
    case "$answer" in
        [Yy]*) return 0 ;;
        [Nn]*) return 1 ;;
        '') [ "$default" = yes ] && return 0 || return 1 ;;
        *) return 1 ;;
    esac
}

# The distribution's package manager family, from /etc/os-release.
detect_family() {
    ids=''
    if [ -r /etc/os-release ]; then
        # shellcheck disable=SC1091 # the running system's own file
        ids=$(. /etc/os-release && printf '%s %s' "${ID:-}" "${ID_LIKE:-}")
    fi
    case " $ids " in
        *' debian '* | *' ubuntu '*) echo apt ;;
        *' fedora '* | *' rhel '* | *' centos '*) echo dnf ;;
        *' arch '* | *' archlinux '*) echo pacman ;;
        *suse*) echo zypper ;;
        *) echo unknown ;;
    esac
}

# TDLib is built against OpenSSL 3; distributions that have moved on to a
# newer OpenSSL ship version 3 in a package of its own.
required_packages() {
    case "$family" in
        apt) echo 'libgtk-4-1 libadwaita-1-0 gstreamer1.0-plugins-base gstreamer1.0-plugins-good' ;;
        dnf) echo 'gtk4 libadwaita gstreamer1-plugins-base gstreamer1-plugins-good' ;;
        pacman) echo 'gtk4 libadwaita gst-plugins-base gst-plugins-good openssl-3' ;;
        zypper) echo 'libgtk-4-1 libadwaita-1-0 gstreamer-plugins-base gstreamer-plugins-good libopenssl3' ;;
    esac
}

optional_packages() {
    case "$family" in
        apt) echo 'libwebkitgtk-6.0-4 libmpv2 gstreamer1.0-libav ffmpeg' ;;
        dnf) echo 'webkitgtk6.0 mpv-libs gstreamer1-plugin-libav ffmpeg-free' ;;
        pacman) echo 'webkitgtk-6.0 mpv gst-libav ffmpeg' ;;
        zypper) echo 'libwebkitgtk-6_0-4 libmpv2 gstreamer-plugins-libav ffmpeg' ;;
    esac
}

is_installed() {
    case "$family" in
        apt) [ "$(dpkg-query -W -f='${db:Status-Status}' "$1" 2>/dev/null)" = installed ] ;;
        dnf | zypper) rpm -q "$1" >/dev/null 2>&1 ;;
        pacman) pacman -Q "$1" >/dev/null 2>&1 ;;
        *) return 1 ;;
    esac
}

missing_from() {
    missing=''
    for package in $1; do
        is_installed "$package" || missing="$missing $package"
    done
    printf '%s' "${missing# }"
}

# The command that installs packages, as the user would type it.
install_command() {
    as_root=''
    [ "$(id -u)" -eq 0 ] || as_root='sudo '
    case "$family" in
        apt) printf '%sapt-get install -y %s' "$as_root" "$1" ;;
        dnf) printf '%sdnf install -y %s' "$as_root" "$1" ;;
        pacman) printf '%spacman -S --needed --noconfirm %s' "$as_root" "$1" ;;
        zypper) printf '%szypper --non-interactive install %s' "$as_root" "$1" ;;
    esac
}

run_install_command() {
    if [ "$(id -u)" -eq 0 ]; then
        elevate=''
    elif command -v sudo >/dev/null 2>&1; then
        elevate=sudo
    elif command -v doas >/dev/null 2>&1; then
        elevate=doas
    else
        fail "installing packages needs root, and neither sudo nor doas is installed. Install them yourself with: $(install_command "$1")"
    fi
    say "Running: $(install_command "$1")"
    if [ "$family" = apt ]; then
        $elevate apt-get update -q </dev/null || fail "apt-get update failed."
    fi
    # shellcheck disable=SC2086 # one argument per package name
    case "$family" in
        apt) $elevate apt-get install -y -q $1 </dev/null ;;
        dnf) $elevate dnf install -y $1 </dev/null ;;
        pacman) $elevate pacman -S --needed --noconfirm $1 </dev/null ;;
        zypper) $elevate zypper --non-interactive install $1 </dev/null ;;
    esac || fail "the package manager could not install: $1"
}

# The libraries Lingram cannot start without, and the ones that add
# features; both asked about, never installed unasked.
ensure_dependencies() {
    [ "$check_deps" = true ] || return 0
    if [ "$family" = unknown ]; then
        say "This distribution is not one the installer knows, so it cannot check the system libraries."
        say "Lingram needs GTK 4.14, libadwaita 1.5 and GStreamer 1.20 with its base and good plugins, or newer, and OpenSSL 3."
        return 0
    fi
    missing=$(missing_from "$(required_packages)")
    if [ -n "$missing" ]; then
        say "Lingram needs these packages, which are not installed: $missing."
        if [ "$assume_yes" = true ]; then
            run_install_command "$missing"
        else
            status=0
            ask "Install them now?" yes || status=$?
            case "$status" in
                0) run_install_command "$missing" ;;
                1) fail "Lingram cannot start without them. Install them with: $(install_command "$missing")" ;;
                *) fail "there is no terminal to ask whether to install them. Install them with: $(install_command "$missing"), or run the installer again with --yes." ;;
            esac
        fi
    fi
    optional=$(missing_from "$(optional_packages)")
    [ -n "$optional" ] || return 0
    say "These optional packages add payment pages and mini apps, Lingram's own music and video player, more media formats and screen sharing: $optional."
    status=0
    if [ "$assume_yes" = true ]; then
        status=2
    else
        ask "Install them as well?" no || status=$?
    fi
    if [ "$status" -eq 0 ]; then
        run_install_command "$optional"
    else
        say "Skipped. To install them later, run: $(install_command "$optional")"
    fi
}

fetch() {
    if command -v curl >/dev/null 2>&1; then
        curl --fail --silent --show-error --location --proto '=https' --proto-redir '=https' \
            --retry 3 --output "$2" "$1"
    elif command -v wget >/dev/null 2>&1; then
        wget --quiet --https-only --tries=3 --output-document="$2" "$1"
    else
        fail "downloading needs curl or wget, and neither is installed."
    fi
}

newest_version() {
    command -v curl >/dev/null 2>&1 || fail "finding the newest version needs curl. Install curl, or name a version with --version."
    url=$(curl --fail --silent --show-error --location --proto '=https' --output /dev/null \
        --write-out '%{url_effective}' "https://github.com/$repository/releases/latest") ||
        fail "could not reach GitHub to find the newest version."
    case "$url" in
        */tag/v*) printf '%s' "${url##*/tag/v}" ;;
        *) fail "GitHub did not name a newest release." ;;
    esac
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d ' ' -f 1
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | cut -d ' ' -f 1
    else
        fail "checking the download needs sha256sum or shasum, and neither is installed."
    fi
}

# Checks FILE against the SHA256SUMS beside it; refuses on a mismatch, and
# when downloading, also when there is no checksum at all.
verify() {
    file=$1 sums=$(dirname -- "$1")/SHA256SUMS required=$2
    if [ ! -f "$sums" ]; then
        [ "$required" = false ] || fail "the release has no SHA256SUMS to check the download against."
        say "There is no SHA256SUMS beside $file, so it is not checked."
        return 0
    fi
    expected=$(awk -v name="$(basename -- "$file")" '$2 == name || $2 == "*" name { print $1; exit }' "$sums")
    [ -n "$expected" ] || fail "SHA256SUMS does not list $(basename -- "$file")."
    [ "$(sha256_of "$file")" = "$expected" ] ||
        fail "the checksum of $(basename -- "$file") does not match SHA256SUMS, so it was not installed. The download may be damaged; try again."
    say "Checked $(basename -- "$file") against SHA256SUMS."
}

machine_arch() {
    case "$(uname -m)" in
        x86_64 | amd64) echo x86_64 ;;
        aarch64 | arm64) echo aarch64 ;;
        *) fail "Lingram is released for x86_64 and aarch64 processors, not $(uname -m). See the building from source section of the installation guide." ;;
    esac
}

# Refuses a directory other users can write to: they could put a library
# beside the binary that Lingram would load.
refuse_shared() {
    if [ -d "$1" ] && [ -n "$(find "$1" -maxdepth 0 -perm -0002 ! -perm -1000 2>/dev/null)" ]; then
        fail "$1 can be written by every user, so Lingram is not installed there. Choose another place with --prefix."
    fi
}

installed_version() {
    if [ -x "$prefix/lib/lingram/lingram" ]; then
        "$prefix/lib/lingram/lingram" --version 2>/dev/null </dev/null | sed -n 's/^Lingram //p'
    fi
}

install_release() {
    [ "$(uname -s)" = Linux ] || fail "Lingram runs on Linux only."
    arch=$(machine_arch)
    for directory in "$prefix" "$prefix/lib" "$prefix/bin"; do
        refuse_shared "$directory"
    done
    mkdir -p "$prefix/lib" 2>/dev/null && [ -w "$prefix/lib" ] ||
        fail "cannot write to $prefix. Run it as root for a place every user shares, or choose another place with --prefix."
    # A copy an interrupted run left half-written is never used; clear it.
    rm -rf "$prefix/lib/lingram.new" "$prefix/lib/lingram.old"

    work=$(mktemp -d)
    trap 'rm -rf "$work"' EXIT
    if [ -n "$archive" ]; then
        [ -f "$archive" ] || fail "there is no file $archive."
        name=$(basename -- "$archive" .tar.gz)
        case "$name" in
            lingram-*-linux-"$arch") ;;
            lingram-*-linux-*) fail "$archive is for another processor; this machine needs a linux-$arch archive." ;;
            *) fail "$archive is not a Lingram release archive." ;;
        esac
        version=${name#lingram-}
        version=${version%-linux-"$arch"}
        verify "$archive" false
    else
        [ -n "$version" ] || version=$(newest_version)
        name=lingram-$version-linux-$arch
        base=https://github.com/$repository/releases/download/v$version
        say "Downloading Lingram $version for $arch."
        fetch "$base/SHA256SUMS" "$work/SHA256SUMS" || fail "could not download the checksums of version $version. Is it a released version?"
        fetch "$base/$name.tar.gz" "$work/$name.tar.gz" || fail "could not download $name.tar.gz."
        archive=$work/$name.tar.gz
        verify "$archive" true
    fi

    if [ "$(installed_version)" = "$version" ]; then
        say "Lingram $version is already installed in $prefix. There is nothing to do."
        return 0
    fi

    ensure_dependencies

    # Unpacked beside the installed copy and started once before it replaces
    # it, so a copy that cannot start never takes the old one's place.
    staging=$prefix/lib/lingram.new
    mkdir -p "$staging"
    tar -xzf "$archive" -C "$staging" --strip-components=1 --no-same-owner ||
        fail "could not unpack $(basename -- "$archive")."
    said=$("$staging/lingram" --version 2>&1 </dev/null) || {
        rm -rf "$staging"
        fail "the new copy of Lingram could not start, so it was not installed. It said: $said"
    }
    if [ -e "$prefix/lib/lingram" ]; then
        mv "$prefix/lib/lingram" "$prefix/lib/lingram.old"
    fi
    mv "$staging" "$prefix/lib/lingram"
    rm -rf "$prefix/lib/lingram.old"

    mkdir -p "$prefix/bin" "$prefix/share/applications" \
        "$prefix/share/icons/hicolor/scalable/apps" "$prefix/share/metainfo"
    ln -sfn ../lib/lingram/lingram "$prefix/bin/lingram"
    # The menu entry starts this copy by its full path, whatever PATH holds.
    # A path with a space or another reserved character is quoted the way
    # the desktop entry specification asks.
    command=$prefix/bin/lingram
    case "$command" in
        *[!A-Za-z0-9/._+-]*)
            escaped=$(printf '%s' "$command" | sed 's/[\\"`$]/\\&/g')
            command="\"$escaped\""
            ;;
    esac
    sed "s|^Exec=lingram\$|Exec=$(printf '%s' "$command" | sed 's/[|&\\]/\\&/g')|" \
        "$prefix/lib/lingram/share/applications/$app_id.desktop" \
        >"$prefix/share/applications/$app_id.desktop"
    cp "$prefix/lib/lingram/share/icons/hicolor/scalable/apps/$app_id.svg" \
        "$prefix/share/icons/hicolor/scalable/apps/"
    cp "$prefix/lib/lingram/share/metainfo/$app_id.metainfo.xml" "$prefix/share/metainfo/"
    refresh_menus

    say "Installed Lingram $version in $prefix/lib/lingram."
    say "Start it from your application menu, where it is called Lingram, or by running: $prefix/bin/lingram"
    case ":${PATH:-}:" in
        *":$prefix/bin:"*) ;;
        *) say "$prefix/bin is not on your PATH, so typing lingram alone will not find it until you add it." ;;
    esac
    say "To update it later, run this installer again. To remove it, run it with --uninstall."
}

refresh_menus() {
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database -q "$prefix/share/applications" 2>/dev/null || true
    fi
    if command -v gtk-update-icon-cache >/dev/null 2>&1; then
        gtk-update-icon-cache -q -t "$prefix/share/icons/hicolor" 2>/dev/null || true
    fi
}

uninstall() {
    found=false
    if [ -e "$prefix/lib/lingram" ]; then
        rm -rf "$prefix/lib/lingram" "$prefix/lib/lingram.new" "$prefix/lib/lingram.old"
        found=true
    fi
    if [ -L "$prefix/bin/lingram" ] && [ "$(readlink "$prefix/bin/lingram")" = ../lib/lingram/lingram ]; then
        rm -f "$prefix/bin/lingram"
    fi
    rm -f "$prefix/share/applications/$app_id.desktop" \
        "$prefix/share/icons/hicolor/scalable/apps/$app_id.svg" \
        "$prefix/share/metainfo/$app_id.metainfo.xml"
    refresh_menus
    if [ "$found" = true ]; then
        say "Removed Lingram from $prefix."
    else
        say "Lingram was not installed in $prefix; removed what was left of its menu entry, if anything."
    fi
    say "Your accounts, messages and settings are kept in ~/.local/share/lingram and ~/.config/lingram. Delete those folders to remove them too."
}

install_flatpak() {
    if ! command -v flatpak >/dev/null 2>&1; then
        say "The Flatpak needs Flatpak itself, which is not installed."
        [ "$family" != unknown ] || fail "install Flatpak with your distribution's package manager, then run this again."
        status=0
        if [ "$assume_yes" = true ]; then status=0; else ask "Install Flatpak now?" yes || status=$?; fi
        case "$status" in
            0) run_install_command flatpak ;;
            1) fail "install it with: $(install_command flatpak), then run this again." ;;
            *) fail "there is no terminal to ask. Install it with: $(install_command flatpak), or run the installer again with --yes." ;;
        esac
    fi
    say "Installing the Lingram Flatpak from $flatpakref. The first time, Flatpak also installs the GNOME runtime from Flathub, several hundred megabytes."
    if [ "$assume_yes" = false ]; then
        status=0
        ask "Go ahead?" yes || status=$?
        [ "$status" -ne 1 ] || fail "nothing was installed."
    fi
    flatpak install --user --noninteractive --from "$flatpakref" </dev/null ||
        fail "Flatpak could not install Lingram."
    say "Installed. Start Lingram from your application menu, or with: flatpak run $app_id"
    say "It updates with your other Flatpak applications, or when you run: flatpak update"
}

main "$@"
