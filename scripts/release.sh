#!/bin/sh
# Releases Lingram. Everything after the tag is the release workflow's:
# it builds, tests and packages every download for x86_64 and aarch64 and
# publishes them (docs/developer/ci-and-releases.md).
#
#   scripts/release.sh X.Y.Z [--skip-checks] [--yes]
#       On an up-to-date, clean `main`: raise the version to X.Y.Z (or, when
#       X.Y.Z is the current version and not yet tagged, date it today), run
#       the gates, show the release notes, ask, then commit
#       `chore(release): X.Y.Z`, tag vX.Y.Z and push both together.
#   scripts/release.sh --remote X.Y.Z
#       The same, done by the release workflow on GitHub instead of here
#       (the Release workflow's "Run workflow" button).
#   scripts/release.sh --dry-run [BRANCH]
#       Run the whole release workflow on BRANCH (default: the current one)
#       without publishing anything; its files are kept for 7 days.
#   scripts/release.sh --ci X.Y.Z [--no-push]
#       What the release workflow's bump job runs: no questions, no gates.
#
# Progress is printed as plain lines, one per change, never redrawn.
set -eu

fail() {
    printf 'release: %s\n' "$1" >&2
    exit 1
}

say() {
    printf '%s\n' "$*"
}

usage() {
    sed -n '2,20s/^# \{0,1\}//p' "$0"
}

project_dir=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$project_dir"
repo=${LINGRAM_GITHUB_REPO:-whoknowsla/Lingram}
workflow=release.yml

mode=local version='' skip_checks=false assume_yes=false push=true branch=''
while [ "$#" -gt 0 ]; do
    case "$1" in
        --remote) mode=remote; shift ;;
        --dry-run) mode=dry-run; shift; if [ "$#" -gt 0 ] && [ "${1#-}" = "$1" ]; then branch=$1; shift; fi ;;
        --ci) mode=ci; shift ;;
        --skip-checks) skip_checks=true; shift ;;
        --yes | -y) assume_yes=true; shift ;;
        --no-push) push=false; shift ;;
        -h | --help) usage; exit 0 ;;
        -*) fail "unknown option '$1'; see --help" ;;
        *) [ -z "$version" ] || fail "one version only"; version=${1#v}; shift ;;
    esac
done

current_version() {
    python3 -I -c 'import sys, tomllib; print(tomllib.load(open(sys.argv[1], "rb"))["workspace"]["package"]["version"])' Cargo.toml
}

# Follows a workflow run until it ends, printing a line only when its state
# changes, and fails if the run did.
watch_run() {
    run=$1 last=''
    say "Following the run: https://github.com/$repo/actions/runs/$run"
    while :; do
        state=$(gh run view "$run" --repo "$repo" --json status,conclusion --jq '.status + " " + .conclusion')
        if [ "$state" != "$last" ]; then
            say "The run is ${state% *}."
            last=$state
        fi
        case "$state" in
            completed\ success) say "The run succeeded."; return 0 ;;
            completed\ *)
                say "The run ended: ${state#completed }. The failed steps:"
                gh run view "$run" --repo "$repo" --json jobs \
                    --jq '.jobs[] | select(.conclusion == "failure") | .name + ": " + ([.steps[] | select(.conclusion == "failure") | .name] | join(", "))'
                return 1
                ;;
        esac
        sleep 60
    done
}

# Starts the release workflow by hand and follows the run it made.
dispatch() {
    ref=$1
    shift
    command -v gh >/dev/null 2>&1 || fail "this needs the GitHub command line tool, gh"
    since=$(date -u +%Y-%m-%dT%H:%M:%SZ)
    gh workflow run "$workflow" --repo "$repo" --ref "$ref" "$@" >/dev/null
    say "Started the release workflow on $ref."
    run=''
    for _ in 1 2 3 4 5 6 7 8 9 10 11 12; do
        sleep 5
        run=$(gh run list --repo "$repo" --workflow "$workflow" --event workflow_dispatch \
            --branch "$ref" --limit 5 --json databaseId,createdAt \
            --jq "[.[] | select(.createdAt >= \"$since\")] | last | .databaseId // empty")
        [ -z "$run" ] || break
    done
    [ -n "$run" ] || fail "the run did not appear; see https://github.com/$repo/actions/workflows/$workflow"
    watch_run "$run"
}

case "$mode" in
    dry-run)
        [ -n "$branch" ] || branch=$(git rev-parse --abbrev-ref HEAD)
        [ -z "$(git status --porcelain)" ] || say "Note: uncommitted changes are not part of the dry run."
        if [ "$(git rev-parse HEAD)" != "$(git rev-parse "origin/$branch" 2>/dev/null || true)" ] &&
            [ "$branch" = "$(git rev-parse --abbrev-ref HEAD)" ]; then
            say "Note: $branch has commits that are not pushed; the dry run builds origin/$branch."
        fi
        dispatch "$branch" -f publish=false
        exit $?
        ;;
    remote)
        [ -n "$version" ] || fail "usage: scripts/release.sh --remote X.Y.Z"
        dispatch main -f publish=true -f version="$version"
        exit $?
        ;;
esac

[ -n "$version" ] || fail "usage: scripts/release.sh X.Y.Z; see --help"
tag=v$version

# The release is cut from main as everyone else sees it.
[ "$(git rev-parse --abbrev-ref HEAD)" = main ] || fail "check out main first; releases are made from main"
[ -z "$(git status --porcelain)" ] || fail "the working tree has uncommitted changes"
git fetch --quiet origin main --tags
[ "$(git rev-parse HEAD)" = "$(git rev-parse origin/main)" ] ||
    fail "main is not the same as origin/main; pull or push first"
if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
    fail "the tag $tag already exists"
fi

current=$(current_version)
if [ "$version" = "$current" ]; then
    # Raised earlier and never tagged, like the first release: dated today.
    python3 -I scripts/version.py date
else
    python3 -I scripts/version.py bump "$version"
fi

if [ "$mode" = local ] && [ "$skip_checks" = false ]; then
    say "Running the gates. This takes a while; the release workflow runs them again."
    cargo fmt --all --check
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo test --locked --workspace
    python3 -I -m unittest discover -s scripts -p 'test_*.py'
fi

notes=$(mktemp)
trap 'rm -f "$notes"' EXIT
python3 -I scripts/version.py check --tag "$tag" --notes "$notes"
if [ "$mode" = local ]; then
    say ""
    say "The release notes for Lingram $version:"
    say ""
    cat "$notes"
    say ""
    if [ "$assume_yes" = false ]; then
        printf 'Commit, tag %s and push them to origin, which publishes the release? [y/N] ' "$tag"
        read -r answer || answer=''
        case "$answer" in
            [Yy]*) ;;
            *)
                say "Nothing was committed. The version files are changed in the working tree; undo them with: git checkout -- ."
                exit 1
                ;;
        esac
    fi
fi

git add Cargo.toml Cargo.lock CHANGELOG.md packaging/dev.lingram.Lingram.metainfo.xml
if ! git diff --cached --quiet; then
    git commit --quiet -m "chore(release): $version"
fi
git tag -a "$tag" -m "Lingram $version"
say "Committed and tagged $tag."
[ "$push" = true ] || exit 0

# Together or not at all: a tag without its commit on main, or the reverse,
# would leave the release half made.
git push --quiet --atomic origin main "$tag"
say "Pushed main and $tag. The release workflow now builds and publishes it."
[ "$mode" = local ] || exit 0
command -v gh >/dev/null 2>&1 || {
    say "Follow it at https://github.com/$repo/actions/workflows/$workflow"
    exit 0
}
run=''
for _ in 1 2 3 4 5 6 7 8 9 10 11 12; do
    sleep 5
    run=$(gh run list --repo "$repo" --workflow "$workflow" --branch "$tag" --limit 1 \
        --json databaseId --jq '.[0].databaseId // empty')
    [ -z "$run" ] || break
done
[ -n "$run" ] || fail "the run for $tag did not appear; see https://github.com/$repo/actions/workflows/$workflow"
watch_run "$run"
