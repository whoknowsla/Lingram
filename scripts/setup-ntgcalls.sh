#!/usr/bin/env bash
set -euo pipefail

# Pinned Linux x86_64 NTgCalls build. TDLib provides call signaling but not
# WebRTC media; Lingram loads this LGPL-3.0-or-later library at runtime.
version="2.2.5"
archive="ntgcalls.linux-x86_64-shared_libs.zip"
url="https://github.com/pytgcalls/ntgcalls/releases/download/v${version}/${archive}"
sha256="35ab2eff25e6d64e79b3fc537bca970ad4d9a63f4d7ab893fb0bba7f3c1e3987"
project_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
destination="${project_dir}/third_party/ntgcalls"
temporary="$(mktemp -d)"
trap 'rm -rf "${temporary}"' EXIT

curl --fail --location --output "${temporary}/${archive}" "${url}"
printf '%s  %s\n' "${sha256}" "${temporary}/${archive}" | sha256sum --check --status
unzip -q "${temporary}/${archive}" -d "${temporary}/unpacked"
mkdir -p "${destination}/lib"
install -m 0755 "${temporary}/unpacked/lib/libntgcalls.so" "${destination}/lib/libntgcalls.so"

printf 'Installed NTgCalls %s at %s\n' "${version}" "${destination}/lib/libntgcalls.so"
