#!/usr/bin/env bash
set -euo pipefail

# Pinned Linux x86_64 NTgCalls build. TDLib provides call signaling but not
# WebRTC media; Lingram loads this LGPL-3.0-or-later library at runtime. The
# binding in crates/tg-gtk/src/call_native.rs is written against this
# version's C header, so the two change together.
version="3.0.6"
archive="ntgcalls.linux-x86_64-shared_libs.zip"
url="https://github.com/pytgcalls/ntgcalls/releases/download/v${version}/${archive}"
sha256="b98b24d883f629d3285bfa9d46e5728759e5c346b05c904de06b2ffc9f3602b8"

fail() {
  printf 'setup-ntgcalls: %s\n' "$1" >&2
  exit 1
}

# The archive holds one Linux x86_64 build; anywhere else it would install a
# library that cannot load, and Lingram would only find out at its first call.
host="$(uname -s) $(uname -m)"
[[ "${host}" == "Linux x86_64" ]] ||
  fail "this pinned build is for Linux x86_64, not ${host}; build NTgCalls (https://github.com/pytgcalls/ntgcalls) for this machine, then install libntgcalls.so in /usr/local/lib or point LINGRAM_NTGCALLS_LIB at it"
for tool in curl sha256sum unzip install; do
  command -v "${tool}" >/dev/null || fail "required tool '${tool}' not found"
done

project_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
destination="${project_dir}/third_party/ntgcalls"
temporary="$(mktemp -d)"
partial=""
trap 'rm -rf "${temporary}"; [[ -z "${partial}" ]] || rm -f "${partial}"' EXIT

# HTTPS for the request and for every redirect GitHub answers it with: the
# checksum below catches a changed archive either way, but nothing is fetched
# in the clear. Transient network failures are retried.
curl --fail --location --proto '=https' --proto-redir '=https' \
  --retry 3 --retry-connrefused --output "${temporary}/${archive}" "${url}"
actual="$(sha256sum "${temporary}/${archive}")"
actual="${actual%% *}"
[[ "${actual}" == "${sha256}" ]] ||
  fail "SHA-256 mismatch for ${archive}: expected ${sha256}, got ${actual}"
unzip -q "${temporary}/${archive}" -d "${temporary}/unpacked"
library="${temporary}/unpacked/lib/libntgcalls.so"
[[ -f "${library}" ]] || fail "${archive} has no lib/libntgcalls.so"

# Copied beside its final name, then renamed over it: an interrupted copy
# never leaves a truncated libntgcalls.so that the next run of Lingram would
# load. The copy's name is this run's own, so two runs at once cannot rename
# each other's half-written file into place, and the exit trap removes it if
# the rename never happens.
mkdir -p "${destination}/lib"
partial="$(mktemp "${destination}/lib/.libntgcalls.so.XXXXXX")"
install -m 0755 "${library}" "${partial}"
mv -f "${partial}" "${destination}/lib/libntgcalls.so"
partial=""

# The library's licence and the notices for what it bundles travel with it.
for notice in LICENSE THIRD_PARTY_NOTICES.md; do
  if [[ -f "${temporary}/unpacked/${notice}" ]]; then
    install -m 0644 "${temporary}/unpacked/${notice}" "${destination}/${notice}"
  fi
done

printf 'Installed NTgCalls %s at %s\n' "${version}" "${destination}/lib/libntgcalls.so"
