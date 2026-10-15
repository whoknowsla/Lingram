#!/bin/sh
set -eu

project_dir=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$project_dir"

cargo build -p tg-gtk --bin lingram

if ! command -v xvfb-run >/dev/null 2>&1; then
    echo "check-atspi: install xvfb; GTK Broadway doesn't export a reliable isolated AT-SPI tree" >&2
    exit 2
fi

# English first (every name asserted), then Turkish (the same tree, nothing
# a real builder names left in English).
exec xvfb-run -a dbus-run-session -- sh -c '
    python3 scripts/check_atspi.py target/debug/lingram &&
    LINGRAM_LANGUAGE=tr python3 scripts/check_atspi.py target/debug/lingram
'
