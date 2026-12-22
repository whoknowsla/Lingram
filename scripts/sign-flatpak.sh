#!/bin/sh
# Signs Lingram's Flatpak builds and makes what is published from them:
#
#   scripts/sign-flatpak.sh --site SITE_DIR --bundles OUT_DIR REPO_DIR...
#
# Each REPO_DIR is the target/flatpak/repo scripts/build-flatpak.sh wrote on
# one architecture. This merges them into one OSTree repository, signs every
# commit and the summary with the Flatpak signing key, and writes:
#
#   SITE_DIR/repo/                 the repository Flatpak installs update from
#   SITE_DIR/lingram.flatpakref    one-step install, adds Flathub for the runtime
#   SITE_DIR/lingram.flatpakrepo   the repository as a remote
#   SITE_DIR/dev.lingram.Lingram.gpg, version.txt, index.html
#   OUT_DIR/lingram-<version>-linux-<arch>.flatpak, a signed bundle per
#                                  architecture, which updates from the site
#
# The key comes from the environment variable FLATPAK_GPG_PRIVATE_KEY, an
# ASCII-armoured secret key without a passphrase, and its public half must be
# packaging/flatpak/dev.lingram.Lingram.gpg. Without it, as in a dry run, a
# throwaway key is made for this run alone, and the site and bundles say so
# by carrying that key: nothing signed with it is ever published
# (invariant 187). Signatures are detached, so signing changes no commit:
# what build-flatpak.sh compared with the archive and the AT-SPI check ran is
# what is published. Needs flatpak, ostree, gpg and base64. The release
# workflow runs it in the job `sign`; see docs/developer/ci-and-releases.md.
set -eu

fail() {
    printf 'sign-flatpak: %s\n' "$1" >&2
    exit 1
}

site='' bundles=''
while [ "$#" -gt 0 ]; do
    case "$1" in
        --site) [ "$#" -ge 2 ] || fail "--site needs a value"; site=$2; shift 2 ;;
        --bundles) [ "$#" -ge 2 ] || fail "--bundles needs a value"; bundles=$2; shift 2 ;;
        --) shift; break ;;
        -*) fail "unknown option '$1'" ;;
        *) break ;;
    esac
done
[ -n "$site" ] && [ -n "$bundles" ] && [ "$#" -ge 1 ] ||
    fail "usage: scripts/sign-flatpak.sh --site SITE_DIR --bundles OUT_DIR REPO_DIR..."
for tool in flatpak ostree gpg base64 python3; do
    command -v "$tool" >/dev/null 2>&1 || fail "required tool '$tool' not found"
done
project_dir=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
version=$(python3 -I -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["workspace"]["package"]["version"])' \
    "$project_dir/Cargo.toml")
app_id=dev.lingram.Lingram
url=${LINGRAM_FLATPAK_URL:-https://whoknowsla.github.io/Lingram}
flathub=https://dl.flathub.org/repo/flathub.flatpakrepo
committed_key=$project_dir/packaging/flatpak/$app_id.gpg

work=$(mktemp -d)
GNUPGHOME=$work/gnupg
export GNUPGHOME
# The agent holds the key in memory: stopped before its home is deleted, so
# nothing that runs after this script can ask it to sign.
trap 'gpgconf --kill gpg-agent 2>/dev/null || true; rm -rf "$work"' EXIT
mkdir -m 0700 "$GNUPGHOME"

if [ -n "${FLATPAK_GPG_PRIVATE_KEY:-}" ]; then
    printf '%s\n' "$FLATPAK_GPG_PRIVATE_KEY" | gpg --batch --quiet --import
    throwaway=false
else
    echo "sign-flatpak: FLATPAK_GPG_PRIVATE_KEY is not set; signing with a throwaway key, for a dry run only"
    # Its secret half is deleted with this script's folder; the expiry only
    # has to outlast the seven days a dry run keeps the bundles signed with
    # it, which no longer install once it has passed.
    gpg --batch --quiet --passphrase '' --quick-gen-key \
        'Lingram dry run, never published <dry-run@invalid>' rsa3072 sign 8d
    throwaway=true
fi
key=$(gpg --batch --with-colons --list-secret-keys | awk -F: '$1 == "fpr" { print $10; exit }')
[ -n "$key" ] || fail "no signing key could be read"
gpg --batch --export "$key" >"$work/key.gpg"
if [ "$throwaway" = false ] && ! cmp -s "$work/key.gpg" "$committed_key"; then
    fail "the signing key is not the one packaging/flatpak/$app_id.gpg publishes; installed copies would refuse its updates"
fi

# One repository for every architecture, starting empty: it holds this
# release alone, which is all Flatpak needs to update to it.
rm -rf "$site"
mkdir -p "$site" "$bundles"
ostree init --mode=archive-z2 --repo="$site/repo"
arches=''
for repo in "$@"; do
    [ -d "$repo/objects" ] || fail "$repo is not an OSTree repository"
    for ref in $(ostree refs --repo="$repo" | grep "^app/$app_id/"); do
        ostree pull-local --repo="$site/repo" "$repo" "$ref"
        arch=$(printf '%s' "$ref" | cut -d/ -f3)
        arches="$arches $arch"
        flatpak build-sign --arch="$arch" --gpg-sign="$key" --gpg-homedir="$GNUPGHOME" "$site/repo" "$app_id" stable
    done
done
[ -n "$arches" ] || fail "no Lingram build in $*"
flatpak build-update-repo --gpg-sign="$key" --gpg-homedir="$GNUPGHOME" --generate-static-deltas --prune \
    --title=Lingram --default-branch=stable "$site/repo"

# The key as flatpakref and flatpakrepo files carry it: the binary key,
# base64-encoded on one line.
encoded=$(base64 -w0 "$work/key.gpg")
cp "$work/key.gpg" "$site/$app_id.gpg"
printf '%s\n' "$version" >"$site/version.txt"
: >"$site/.nojekyll"
cat >"$site/lingram.flatpakref" <<EOF
[Flatpak Ref]
Name=$app_id
Branch=stable
Title=Lingram
Comment=Telegram client for the keyboard and the Orca screen reader
Url=$url/repo/
SuggestRemoteName=lingram
Homepage=https://github.com/whoknowsla/Lingram
RuntimeRepo=$flathub
IsRuntime=false
GPGKey=$encoded
EOF
cat >"$site/lingram.flatpakrepo" <<EOF
[Flatpak Repo]
Title=Lingram
Comment=Telegram client for the keyboard and the Orca screen reader
Url=$url/repo/
Homepage=https://github.com/whoknowsla/Lingram
GPGKey=$encoded
EOF
sed -e "s|@VERSION@|$version|g" -e "s|@URL@|$url|g" \
    "$project_dir/packaging/flatpak/index.html.in" >"$site/index.html"

for arch in $arches; do
    bundle=$bundles/lingram-$version-linux-$arch.flatpak
    flatpak build-bundle --arch="$arch" --gpg-sign="$key" --gpg-homedir="$GNUPGHOME" --gpg-keys="$work/key.gpg" \
        --repo-url="$url/repo/" --runtime-repo="$flathub" \
        "$site/repo" "$bundle" "$app_id" stable
    echo "sign-flatpak: wrote $bundle"
done
note=''
[ "$throwaway" = false ] || note=', a throwaway key'
echo "sign-flatpak: wrote the repository and the site in $site, signed by $key$note"
