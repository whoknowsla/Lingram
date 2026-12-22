#!/bin/sh
# Checks that an installed Flatpak updates from one release to the next, the
# way scripts/sign-flatpak.sh publishes them: every release a new repository
# whose commit has no parent, signed with the same key.
#
#   scripts/test-flatpak-update.sh REPO_DIR
#
# REPO_DIR is the unsigned repository scripts/build-flatpak.sh made. Two
# releases are made from it, the second a new commit of the same files, and
# each is published to a local folder by a copy of sign-flatpak.sh whose
# committed key is one made for this test. The first is installed with
# `packaging/install.sh --flatpak` from the site's lingram.flatpakref; the
# second must arrive through `flatpak update`, a second run of the install
# script must find it current, and Lingram must start. Runs in a scratch
# Flatpak installation unless FLATPAK_USER_DIR names one; needs flatpak,
# ostree, gpg and network access to Flathub for the runtime. The release
# workflow runs it in the job `flatpak`.
set -eu

fail() {
    printf 'test-flatpak-update: %s\n' "$1" >&2
    exit 1
}

[ "$#" -eq 1 ] || fail "usage: scripts/test-flatpak-update.sh REPO_DIR"
for tool in flatpak ostree gpg python3; do
    command -v "$tool" >/dev/null 2>&1 || fail "required tool '$tool' not found"
done
[ -d "$1/objects" ] || fail "$1 is not an OSTree repository"
repo=$(realpath -- "$1")
project_dir=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
version=$(python3 -I -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["workspace"]["package"]["version"])' \
    "$project_dir/Cargo.toml")
app_id=dev.lingram.Lingram
ref=app/$app_id/$(flatpak --default-arch)/stable
ostree rev-parse --repo="$repo" "$ref" >/dev/null 2>&1 || fail "$repo has no $ref"

scratch=$(mktemp -d)
trap 'gpgconf --homedir "$scratch/gnupg" --kill gpg-agent 2>/dev/null || true; rm -rf "$scratch"' EXIT
export FLATPAK_USER_DIR="${FLATPAK_USER_DIR:-$scratch/flatpak}"
flatpak uninstall --user --noninteractive "$app_id" >/dev/null 2>&1 || true
flatpak remote-delete --user --force lingram >/dev/null 2>&1 || true

# A copy of the signing script, in a tree whose committed key is this
# test's, so it signs both releases with the same key as a real release
# would, and with nothing but this key.
tree=$scratch/tree
mkdir -p "$tree/scripts" "$tree/packaging/flatpak"
cp "$project_dir/scripts/sign-flatpak.sh" "$tree/scripts/"
cp "$project_dir/Cargo.toml" "$tree/"
cp "$project_dir/packaging/flatpak/index.html.in" "$tree/packaging/flatpak/"
mkdir -m 0700 "$scratch/gnupg"
GNUPGHOME=$scratch/gnupg gpg --batch --quiet --passphrase '' --quick-gen-key \
    'Lingram update test, never published <update-test@invalid>' rsa3072 sign 1d
GNUPGHOME=$scratch/gnupg gpg --batch --export >"$tree/packaging/flatpak/$app_id.gpg"
key=$(GNUPGHOME=$scratch/gnupg gpg --batch --armor --export-secret-keys)
site=$scratch/site

publish() {
    FLATPAK_GPG_PRIVATE_KEY=$key LINGRAM_FLATPAK_URL=file://$site \
        "$tree/scripts/sign-flatpak.sh" --site "$site" --bundles "$scratch/bundles" "$1" >/dev/null
}

commit() {
    flatpak info --user --show-commit "$app_id"
}

# The first release, installed the way the user guide says.
publish "$repo"
LINGRAM_FLATPAKREF=$site/lingram.flatpakref sh "$project_dir/packaging/install.sh" --flatpak --yes </dev/null
first=$(commit)
[ "$first" = "$(ostree rev-parse --repo="$site/repo" "$ref")" ] || fail "the installed commit is not the published one"

# The next release: a new commit, newer by its timestamp, in a new
# repository with no history, replacing the first as GitHub Pages does.
sleep 1
ostree init --mode=archive-z2 --repo="$scratch/next"
flatpak build-commit-from --src-repo="$repo" --timestamp=NOW "$scratch/next" "$ref" >/dev/null
publish "$scratch/next"
flatpak update --user --noninteractive "$app_id" </dev/null
second=$(commit)
[ "$second" != "$first" ] || fail "flatpak update did not update Lingram"
[ "$second" = "$(ostree rev-parse --repo="$site/repo" "$ref")" ] || fail "the update is not the published commit"

# Running the install script again finds it current.
LINGRAM_FLATPAKREF=$site/lingram.flatpakref sh "$project_dir/packaging/install.sh" --flatpak --yes </dev/null >"$scratch/again.txt" 2>&1 ||
    { cat "$scratch/again.txt"; fail "running the install script again failed"; }
grep -q "already installed" "$scratch/again.txt" || { cat "$scratch/again.txt"; fail "the second run did not find Lingram installed"; }
said=$(flatpak run --user --command=lingram "$app_id" --version)
[ "$said" = "Lingram $version" ] || fail "the Flatpak said '$said', not 'Lingram $version'"

flatpak uninstall --user --noninteractive "$app_id" >/dev/null
flatpak remote-delete --user --force lingram >/dev/null
printf 'test-flatpak-update: installed from the flatpakref, updated to a new repository, and found current again: %s\n' "$said"
