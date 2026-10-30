#!/bin/sh
set -eu

project_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$project_dir"

# Before the build, which can take minutes, rather than after it.
for tool in xvfb-run dbus-run-session python3; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "check-atspi: '$tool' not found; the check needs Xvfb (xvfb-run), D-Bus (dbus-run-session) and Python 3 with GI and AT-SPI" >&2
        exit 2
    fi
done

cargo build -p tg-gtk --bin lingram

# Wherever Cargo put it: CARGO_TARGET_DIR or build.target-dir may move the
# target directory, and an old binary left in ./target must not be checked
# in place of the one just built.
target_dir=$(cargo metadata --format-version 1 --no-deps |
    python3 -I -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')
binary="$target_dir/debug/lingram"

# English first (every name asserted), then Turkish (the same tree, nothing
# a real builder names left in English). Each run names its language: one
# inherited from the caller's environment would turn the English run into a
# second Turkish one.
exec xvfb-run -a dbus-run-session -- sh -c '
    LINGRAM_LANGUAGE=en python3 scripts/check_atspi.py "$1" &&
    LINGRAM_LANGUAGE=tr python3 scripts/check_atspi.py "$1"
' check-atspi "$binary"
