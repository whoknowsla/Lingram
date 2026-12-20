#!/bin/sh
# Measures how much of the code the workspace's tests run:
#
#   scripts/coverage.sh [OUTDIR]          # default target/coverage
#
# builds every test with -C instrument-coverage into OUTDIR/target (its own
# target directory, so the ordinary build is left alone), runs
# `cargo test --workspace`, and writes OUTDIR/report.txt (per file) and
# OUTDIR/lcov.info, then prints lines and regions covered per crate. Inline
# `mod tests` count toward the figures, so compare runs with each other
# rather than reading them as absolute numbers.
#
# It needs llvm-profdata and llvm-cov from the same LLVM as rustc: rustup's
# llvm-tools component (`rustup component add llvm-tools`), or LLVM_PROFDATA
# and LLVM_COV naming tools that read rustc's profile format.
# docs/developer/testing.md, "Coverage".
set -eu

project_dir=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
cd "$project_dir"

case $# in
    0) out=target/coverage ;;
    1) out=$1 ;;
    *) echo "usage: scripts/coverage.sh [OUTDIR]" >&2; exit 2 ;;
esac
mkdir -p "$out"
out=$(CDPATH='' cd -- "$out" && pwd)

host=$(rustc -vV | sed -n 's/^host: //p')
tools="$(rustc --print sysroot)/lib/rustlib/$host/bin"
profdata=${LLVM_PROFDATA:-$tools/llvm-profdata}
cov=${LLVM_COV:-$tools/llvm-cov}
for tool in "$profdata" "$cov"; do
    if [ ! -x "$tool" ]; then
        echo "coverage: $tool not found: run \`rustup component add llvm-tools\`, or set LLVM_PROFDATA and LLVM_COV to tools whose LLVM matches \`rustc -vV\`" >&2
        exit 1
    fi
done

rm -rf "$out/prof"
mkdir -p "$out/prof"
CARGO_TARGET_DIR=$out/target
RUSTFLAGS='-C instrument-coverage'
export CARGO_TARGET_DIR RUSTFLAGS

tests_passed=yes
LLVM_PROFILE_FILE="$out/prof/%p-%m.profraw" \
    cargo test --workspace --no-fail-fast >"$out/test.log" 2>&1 || tests_passed=no

objects=$(cargo test --workspace --no-run --message-format=json 2>/dev/null |
    python3 -I -c '
import json, sys
for line in sys.stdin:
    message = json.loads(line)
    if (message.get("reason") == "compiler-artifact"
            and message.get("profile", {}).get("test")
            and message.get("executable")):
        print("-object=" + message["executable"])
')

"$profdata" merge -sparse "$out"/prof/*.profraw -o "$out/merged.profdata"
ignore='/\.cargo/|/rustc/|/tests/|third_party'
# shellcheck disable=SC2086 # one -object=PATH word per test binary
"$cov" report --instr-profile="$out/merged.profdata" $objects \
    --ignore-filename-regex="$ignore" >"$out/report.txt"
# shellcheck disable=SC2086
"$cov" export --format=lcov --instr-profile="$out/merged.profdata" $objects \
    --ignore-filename-regex="$ignore" >"$out/lcov.info"

# Columns: file, regions, missed regions, cover, functions, missed
# functions, cover, lines, missed lines, cover, ...
awk '
    $1 ~ /\.rs$/ && NF >= 10 {
        split($1, part, "/")
        crate = (part[1] == "crates") ? part[2] : part[1]
        regions[crate] += $2; regions_missed[crate] += $3
        lines[crate] += $8; lines_missed[crate] += $9
    }
    END {
        for (crate in lines)
            printf "%s: lines %.1f%% (%d/%d), regions %.1f%%\n", crate,
                100 * (lines[crate] - lines_missed[crate]) / lines[crate],
                lines[crate] - lines_missed[crate], lines[crate],
                100 * (regions[crate] - regions_missed[crate]) / regions[crate]
    }
' "$out/report.txt" | sort
tail -n 1 "$out/report.txt"

if [ "$tests_passed" = no ]; then
    echo "coverage: some tests failed; see $out/test.log" >&2
    exit 1
fi
