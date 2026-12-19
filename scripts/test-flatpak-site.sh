#!/bin/sh
# Checks the signed Flatpak repository and bundles that scripts/sign-flatpak.sh
# made, the way a user's Flatpak meets them:
#
#   scripts/test-flatpak-site.sh SITE_DIR BUNDLE
#
# The repository in SITE_DIR must verify with the key the site publishes and
# list Lingram; the signed BUNDLE (for this machine's architecture) must
# install with its signature checked, remember the repository as where its
# updates come from, and start: `lingram --version` inside the sandbox
# prints the workspace version. Runs as the current user, in a scratch
# Flatpak installation that it removes afterwards; needs flatpak and network
# access to Flathub for the runtime. The release workflow runs it in the job
# `sign`.
set -eu

fail() {
    printf 'test-flatpak-site: %s\n' "$1" >&2
    exit 1
}

[ "$#" -eq 2 ] || fail "usage: scripts/test-flatpak-site.sh SITE_DIR BUNDLE"
command -v flatpak >/dev/null 2>&1 || fail "required tool 'flatpak' not found"
site=$(CDPATH='' cd -- "$1" && pwd) || fail "no such directory: $1"
[ -f "$2" ] || fail "no such bundle: $2"
bundle=$(realpath -- "$2")
project_dir=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
version=$(python3 -I -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["workspace"]["package"]["version"])' \
    "$project_dir/Cargo.toml")
app_id=dev.lingram.Lingram

for file in repo/summary repo/summary.sig lingram.flatpakref lingram.flatpakrepo \
    dev.lingram.Lingram.gpg index.html version.txt; do
    [ -f "$site/$file" ] || fail "the site has no $file"
done
[ "$(cat "$site/version.txt")" = "$version" ] || fail "version.txt says $(cat "$site/version.txt"), not $version"
grep -q "^GPGKey=$(base64 -w0 "$site/dev.lingram.Lingram.gpg")\$" "$site/lingram.flatpakref" ||
    fail "lingram.flatpakref does not carry the site's key"
grep -q "^GPGKey=$(base64 -w0 "$site/dev.lingram.Lingram.gpg")\$" "$site/lingram.flatpakrepo" ||
    fail "lingram.flatpakrepo does not carry the site's key"

# A scratch installation, so nothing the user has installed is touched,
# unless the caller names one (to keep the runtime between runs).
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
export FLATPAK_USER_DIR="${FLATPAK_USER_DIR:-$scratch/flatpak}"
flatpak uninstall --user --noninteractive "$app_id" >/dev/null 2>&1 || true
flatpak remote-delete --user --force lingram-test >/dev/null 2>&1 || true

# The repository, as `flatpak remote-add` of the published .flatpakrepo
# would add it, but from the local copy: its summary must verify with the
# key, and it must offer Lingram on this architecture.
flatpak remote-add --user --gpg-import="$site/dev.lingram.Lingram.gpg" \
    lingram-test "file://$site/repo"
flatpak remote-ls --user --columns=application lingram-test | grep -qx "$app_id" ||
    fail "the repository does not offer $app_id"

# The bundle, which brings the runtime from Flathub as an end user's would.
flatpak install --user --noninteractive --bundle "$bundle"
origin=$(flatpak info --user --show-origin "$app_id")
url=$(flatpak remotes --user --columns=name,url | awk -v name="$origin" '$1 == name { print $2 }')
case "$url" in
    https://*/repo/ | https://*/repo) ;;
    *) fail "the installed bundle updates from '$url', not the published repository" ;;
esac
said=$(flatpak run --user --command=lingram "$app_id" --version)
[ "$said" = "Lingram $version" ] || fail "the Flatpak said '$said', not 'Lingram $version'"
printf 'test-flatpak-site: the repository verifies, and the bundle installs and starts: %s, updating from %s\n' "$said" "$url"
