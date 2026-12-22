#!/bin/sh
# Checks the signed Flatpak repository and bundles that scripts/sign-flatpak.sh
# made, the way a user's Flatpak meets them:
#
#   scripts/test-flatpak-site.sh SITE_DIR BUNDLE
#
# The repository in SITE_DIR, added from the site's own lingram.flatpakrepo,
# must verify with the key that file carries and list Lingram; the key must
# outlast the seven days a dry run's files are kept; the signed BUNDLE (for
# this machine's architecture) must
# install with its signature checked, remember the repository as where its
# updates come from, and start: `lingram --version` inside the sandbox
# prints the workspace version. Runs as the current user, in a scratch
# Flatpak installation that it removes afterwards; needs flatpak and network
# access to Flathub for the runtime. The release workflow runs it in the job
# `check-site`, apart from the job that holds the signing key, because it
# starts Lingram. scripts/test-flatpak-update.sh checks updates.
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

# A bundle signed with an expired key no longer installs, so the key must
# outlast the seven days a dry run keeps its files.
mkdir -m 0700 "$scratch/gnupg"
expires=$(GNUPGHOME=$scratch/gnupg gpg --batch --with-colons --show-keys "$site/$app_id.gpg" 2>/dev/null |
    awk -F: '$1 == "pub" { print $7; exit }')
if [ -n "$expires" ] && [ "$expires" -lt $(($(date +%s) + 7 * 86400)) ]; then
    fail "the signing key expires on $(date -u -d "@$expires" +%F), before the dry run's files are deleted"
fi
export FLATPAK_USER_DIR="${FLATPAK_USER_DIR:-$scratch/flatpak}"
flatpak uninstall --user --noninteractive "$app_id" >/dev/null 2>&1 || true
flatpak remote-delete --user --force lingram-test >/dev/null 2>&1 || true

# The repository, added from the published .flatpakrepo with its address
# pointed at the local copy: its summary must verify with the key the file
# carries, and it must offer Lingram on this architecture.
sed "s|^Url=.*|Url=file://$site/repo/|" "$site/lingram.flatpakrepo" >"$scratch/local.flatpakrepo"
flatpak remote-add --user lingram-test "$scratch/local.flatpakrepo"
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
