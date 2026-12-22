#!/bin/sh
# Prepares the GitHub repository for releases, once; running it again
# changes nothing that is already in place:
#
#   scripts/setup-release-repo.sh [--key-only]
#
# 1. The Flatpak signing key (invariant 187). Made unless it exists: RSA
#    4096, no expiry, no passphrase, kept in ~/.local/share/lingram-release
#    (mode 0700; LINGRAM_RELEASE_DIR overrides it). Its public half is
#    written to packaging/flatpak/dev.lingram.Lingram.gpg, to be committed;
#    its secret half is stored as the repository secret
#    FLATPAK_GPG_PRIVATE_KEY, which only a publishing release reads. Keep a
#    copy of flatpak-signing-key.asc from that directory somewhere safe: every
#    installed Flatpak trusts this key alone, and a lost key means asking
#    every user to add the repository again.
# 2. Unless --key-only, and only once the repository is public: GitHub Pages
#    published by GitHub Actions, and the `github-pages` environment allowed
#    to deploy from `main` and from `v*` tags, which is what a release run
#    is.
#
# Needs gpg and an authenticated gh with admin rights on the repository
# (LINGRAM_GITHUB_REPO, default whoknowsla/Lingram).
set -eu

fail() {
    printf 'setup-release-repo: %s\n' "$1" >&2
    exit 1
}

key_only=false
case "${1:-}" in
    '') ;;
    --key-only) key_only=true ;;
    *) fail "usage: scripts/setup-release-repo.sh [--key-only]" ;;
esac
for tool in gpg gh; do
    command -v "$tool" >/dev/null 2>&1 || fail "required tool '$tool' not found"
done
project_dir=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
repo=${LINGRAM_GITHUB_REPO:-whoknowsla/Lingram}
home=${HOME:?HOME is not set}
dir=${LINGRAM_RELEASE_DIR:-$home/.local/share/lingram-release}
public_key=$project_dir/packaging/flatpak/dev.lingram.Lingram.gpg
umask 077

mkdir -p "$dir/gnupg"
chmod 0700 "$dir" "$dir/gnupg"
GNUPGHOME=$dir/gnupg
export GNUPGHOME
key=$(gpg --batch --with-colons --list-secret-keys 2>/dev/null | awk -F: '$1 == "fpr" { print $10; exit }')
if [ -z "$key" ]; then
    echo "setup-release-repo: making the Flatpak signing key"
    gpg --batch --quiet --passphrase '' --quick-gen-key 'Lingram Flatpak repository' rsa4096 sign never
    key=$(gpg --batch --with-colons --list-secret-keys | awk -F: '$1 == "fpr" { print $10; exit }')
fi
[ -n "$key" ] || fail "no signing key in $GNUPGHOME"
gpg --batch --armor --export-secret-keys "$key" >"$dir/flatpak-signing-key.asc"
chmod 0600 "$dir/flatpak-signing-key.asc"
umask 022
gpg --batch --export "$key" >"$dir/dev.lingram.Lingram.gpg"
if cmp -s "$dir/dev.lingram.Lingram.gpg" "$public_key"; then
    echo "setup-release-repo: packaging/flatpak/dev.lingram.Lingram.gpg is already the key $key"
else
    cp "$dir/dev.lingram.Lingram.gpg" "$public_key"
    echo "setup-release-repo: wrote packaging/flatpak/dev.lingram.Lingram.gpg for the key $key; commit it"
fi
gh secret set FLATPAK_GPG_PRIVATE_KEY --repo "$repo" <"$dir/flatpak-signing-key.asc"
echo "setup-release-repo: stored the secret half as FLATPAK_GPG_PRIVATE_KEY in $repo"
echo "setup-release-repo: keep a copy of $dir/flatpak-signing-key.asc somewhere safe"

[ "$key_only" = false ] || exit 0

visibility=$(gh api "repos/$repo" --jq .visibility)
if [ "$visibility" != public ]; then
    echo "setup-release-repo: $repo is $visibility, and GitHub Pages needs it public; run this again once it is"
    exit 0
fi
if gh api "repos/$repo/pages" >/dev/null 2>&1; then
    gh api --silent -X PUT "repos/$repo/pages" -f build_type=workflow
else
    gh api --silent -X POST "repos/$repo/pages" -f build_type=workflow
fi
echo "setup-release-repo: GitHub Pages is published by GitHub Actions"
gh api --silent -X PUT "repos/$repo/environments/github-pages" --input - <<'EOF'
{"deployment_branch_policy": {"protected_branches": false, "custom_branch_policies": true}}
EOF
existing=$(gh api "repos/$repo/environments/github-pages/deployment-branch-policies" --jq '.branch_policies[] | "\(.type) \(.name)"')
for policy in 'branch main' 'tag v*'; do
    if printf '%s\n' "$existing" | grep -qxF "$policy"; then
        continue
    fi
    gh api --silent -X POST "repos/$repo/environments/github-pages/deployment-branch-policies" \
        -f type="${policy%% *}" -f name="${policy#* }"
done
echo "setup-release-repo: the github-pages environment deploys from main and from v* tags"
