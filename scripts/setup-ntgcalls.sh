#!/usr/bin/env bash
set -euo pipefail

# Installs the pinned NTgCalls build, the call media library:
#
#   scripts/setup-ntgcalls.sh [--arch x86_64|aarch64] [--dest DIR]
#
# TDLib provides call signaling but not WebRTC media; Lingram loads this
# LGPL-3.0-or-later library at runtime. The binding in
# crates/tg-gtk/src/call_native.rs is written against this version's C
# header, which is the same for both architectures, so the two change
# together. Without options it installs the build for this machine into
# third_party/ntgcalls, where a development build finds it; the release
# workflow passes --arch and --dest to put it in the release archive.
version="3.0.6"
sha256_x86_64="b98b24d883f629d3285bfa9d46e5728759e5c346b05c904de06b2ffc9f3602b8"
sha256_aarch64="11c8c3991d9f33ceef18248a327d4f32c2027fe0957dac6b31810196abf6baf6"

fail() {
  printf 'setup-ntgcalls: %s\n' "$1" >&2
  exit 1
}

project_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
arch="$(uname -m)"
destination="${project_dir}/third_party/ntgcalls"
while (($#)); do
  case "$1" in
    --arch)
      (($# >= 2)) || fail "--arch needs a value"
      arch="$2"
      shift 2
      ;;
    --dest)
      (($# >= 2)) || fail "--dest needs a value"
      destination="$2"
      shift 2
      ;;
    -h | --help)
      printf 'usage: scripts/setup-ntgcalls.sh [--arch x86_64|aarch64] [--dest DIR]\n'
      exit 0
      ;;
    *) fail "unknown option '$1'" ;;
  esac
done

# The project publishes one Linux build per architecture; anywhere else it
# would install a library that cannot load, and Lingram would only find out
# at its first call.
case "${arch}" in
  x86_64 | amd64)
    arch=x86_64
    asset=linux-x86_64
    sha256="${sha256_x86_64}"
    ;;
  aarch64 | arm64)
    arch=aarch64
    asset=linux-arm64
    sha256="${sha256_aarch64}"
    ;;
  *)
    fail "NTgCalls publishes Linux builds for x86_64 and aarch64, not ${arch}; build NTgCalls (https://github.com/pytgcalls/ntgcalls) for this machine, then install libntgcalls.so in /usr/local/lib or point LINGRAM_NTGCALLS_LIB at it"
    ;;
esac
archive="ntgcalls.${asset}-shared_libs.zip"
url="https://github.com/pytgcalls/ntgcalls/releases/download/v${version}/${archive}"
for tool in curl sha256sum unzip install; do
  command -v "${tool}" >/dev/null || fail "required tool '${tool}' not found"
done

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

printf 'Installed NTgCalls %s for %s at %s\n' "${version}" "${arch}" "${destination}/lib/libntgcalls.so"
