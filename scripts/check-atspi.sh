#!/bin/sh
# Checks the accessibility tree of the deterministic fixture, in English and
# in Turkish:
#
#   scripts/check-atspi.sh                       # a fresh debug build
#   scripts/check-atspi.sh --flatpak APP_ID      # an installed Flatpak
set -eu

project_dir=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$project_dir"

case "$#:${1:-}" in
    0:) launcher=cargo ;;
    2:--flatpak) launcher=flatpak ;;
    *)
        echo "usage: scripts/check-atspi.sh [--flatpak APP_ID]" >&2
        exit 2
        ;;
esac

# Before the build, which can take minutes, rather than after it: the tools,
# and the Python bindings the check imports, with the same interpreter and
# flags the check runs under.
for tool in "$launcher" xvfb-run dbus-run-session python3 timeout; do
    if ! command -v "$tool" >/dev/null 2>&1; then
        echo "check-atspi: '$tool' not found; the check needs $launcher, Xvfb (xvfb-run), D-Bus (dbus-run-session), coreutils (timeout) and Python 3 with GI and AT-SPI" >&2
        exit 2
    fi
done
if ! python3 -c 'import gi; gi.require_version("Atspi", "2.0"); from gi.repository import Atspi' >/dev/null 2>&1; then
    echo "check-atspi: Python 3 cannot load AT-SPI through GI; install PyGObject and the Atspi 2.0 typelib (python3-gi and gir1.2-atspi-2.0 on Debian and Ubuntu)" >&2
    exit 2
fi

# The executable this build produced, as Cargo reports it: CARGO_TARGET_DIR,
# build.target-dir and build.target all move it, and an old binary left
# elsewhere must not be checked in place of the one just built. Diagnostics
# still reach the terminal; only Cargo's JSON messages are captured, and a
# failed build stops the script here with Cargo's own error.
if [ "$launcher" = cargo ]; then
    messages=$(cargo build -p tg-gtk --bin lingram --message-format=json-render-diagnostics)
    binary=$(printf '%s\n' "$messages" | python3 -I -c 'import json, sys
found = {
    message["executable"]
    for message in map(json.loads, sys.stdin)
    if message.get("reason") == "compiler-artifact"
    and message["target"]["name"] == "lingram"
    and message.get("executable")
}
if len(found) != 1:
    sys.exit(f"check-atspi: expected one lingram executable from cargo, got {sorted(found)}")
print(found.pop())')
    set -- "$binary"
fi

# English first (every name asserted), then Turkish (the same tree, nothing
# a real builder names left in English). Each run names its language: one
# inherited from the caller's environment would turn the English run into a
# second Turkish one. Both always run, each says which language failed, and
# each is bounded, so a walk that never returns cannot hold Xvfb and the
# private bus open until something outside kills them.
exec xvfb-run -a dbus-run-session -- sh -c '
    status=0
    for language in en tr; do
        code=0
        LINGRAM_LANGUAGE="$language" timeout -k 10 180 python3 scripts/check_atspi.py "$@" || code=$?
        case "$code" in
            0) ;;
            124) echo "check-atspi: the $language check did not finish within 180 seconds" >&2; status=1 ;;
            *) echo "check-atspi: the $language check failed" >&2; status=1 ;;
        esac
    done
    exit "$status"
' check-atspi "$@"
