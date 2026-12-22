#!/bin/sh
# Builds Lingram's deb and rpm from a release archive:
#
#   scripts/build-packages.sh lingram-<version>-linux-<arch>.tar.gz OUTDIR
#
# writes OUTDIR/lingram_<version>_<amd64|arm64>.deb and
# OUTDIR/lingram-<version>-1.<arch>.rpm. Nothing is compiled: both carry the
# archive's binary and libraries byte for byte (invariant 186), installed in
# /usr/lib/lingram with /usr/bin/lingram linking to the binary; its $ORIGIN
# search path still finds the libraries beside it through the link.
#
# Their dependencies are read from the files themselves: dpkg-shlibdeps
# names the Debian and Ubuntu packages that provide every library the
# binaries link, and rpmbuild requires each library by soname, which Fedora
# and openSUSE both provide. Run it on the architecture the archive is for,
# on Ubuntu 24.04 like the release, with dpkg-dev, rpm and binutils and the
# libraries Lingram links installed: dpkg-shlibdeps asks the package database
# which package provides each (libgtk-4-1, libadwaita-1-0, libgstreamer1.0-0,
# libgstreamer-plugins-base1.0-0; the release workflow's job `packages` lists
# them).
set -eu

fail() {
    printf 'build-packages: %s\n' "$1" >&2
    exit 1
}

[ "$#" -eq 2 ] || fail "usage: scripts/build-packages.sh lingram-<version>-linux-<arch>.tar.gz OUTDIR"
for tool in dpkg-deb dpkg-shlibdeps rpmbuild rpm tar sed du; do
    command -v "$tool" >/dev/null 2>&1 || fail "required tool '$tool' not found"
done
[ -f "$1" ] || fail "no such archive: $1"
archive=$(realpath -- "$1")
mkdir -p "$2"
out=$(realpath -- "$2")
project_dir=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)

name=$(basename -- "$archive" .tar.gz)
case "$name" in
    lingram-*-linux-x86_64) arch=x86_64 deb_arch=amd64 ;;
    lingram-*-linux-aarch64) arch=aarch64 deb_arch=arm64 ;;
    *) fail "$archive is not named lingram-<version>-linux-<x86_64|aarch64>.tar.gz" ;;
esac
version=${name#lingram-}
version=${version%-linux-"$arch"}
python3 -I "$project_dir/scripts/version.py" check --tag "v$version" >/dev/null ||
    fail "the archive's version $version is not the workspace's"
# A pre-release part sorts before its release in both formats when it is
# written with a tilde: 1.1.0~rc.1 comes before 1.1.0.
package_version=$(printf '%s' "$version" | tr '-' '~')

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
tar -xzf "$archive" -C "$work"
release=$work/$name
[ -x "$release/lingram" ] || fail "$archive has no lingram binary"

# The deb, staged where dpkg-shlibdeps expects a package being built:
# libraries found inside it are the package's own and need nothing from the
# system.
stage=$work/debian/lingram
install -d "$stage/DEBIAN" "$stage/usr/lib/lingram" "$stage/usr/bin" \
    "$stage/usr/share/doc/lingram/ntgcalls"
cp -P "$release/lingram" "$release"/libtdjson.so* "$release/libntgcalls.so" "$stage/usr/lib/lingram/"
ln -s ../lib/lingram/lingram "$stage/usr/bin/lingram"
cp -R "$release/share" "$stage/usr/"
install -m 0644 "$project_dir/packaging/deb/copyright" "$release/README.md" \
    "$release/CHANGELOG.md" "$stage/usr/share/doc/lingram/"
install -m 0644 "$release"/licenses/ntgcalls/* "$stage/usr/share/doc/lingram/ntgcalls/"

printf 'Source: lingram\n\nPackage: lingram\nArchitecture: any\n' >"$work/debian/control"
elf_files=$(cd "$stage" && find usr/lib/lingram -type f -name 'lingram' -o -type f -name '*.so*')
# shellcheck disable=SC2086,SC2046 # one argument per ELF file; none has a space
shlibs=$(cd "$work" && dpkg-shlibdeps -O -l"$stage/usr/lib/lingram" \
    $(printf ' -edebian/lingram/%s' $elf_files) 2>"$work/shlibdeps.log") || {
    cat "$work/shlibdeps.log" >&2
    fail "dpkg-shlibdeps could not work out the deb's dependencies"
}
shlibs=${shlibs#shlibs:Depends=}
case "$shlibs" in
    *libgtk-4-1*) ;;
    *) fail "dpkg-shlibdeps did not find GTK 4 among the dependencies: $shlibs" ;;
esac
installed_size=$(du -sk --exclude=DEBIAN "$stage" | cut -f1)
sed -e "s|@VERSION@|$package_version|" -e "s|@ARCH@|$deb_arch|" \
    -e "s|@INSTALLED_SIZE@|$installed_size|" -e "s|@SHLIBS@|$shlibs|" \
    "$project_dir/packaging/deb/control.in" >"$stage/DEBIAN/control"
deb=$out/lingram_${package_version}_$deb_arch.deb
dpkg-deb --root-owner-group --build "$stage" "$deb" >/dev/null
printf 'build-packages: wrote %s\n  Depends: %s\n' "$deb" "$(dpkg-deb --field "$deb" Depends)"

# The rpm, from the same unpacked archive.
topdir=$work/rpm
mkdir -p "$topdir/SPECS" "$topdir/SOURCES"
ln -s "$release" "$topdir/SOURCES/$name"
sed -e "s|@VERSION@|$package_version|" -e "s|@NAME@|$name|" \
    "$project_dir/packaging/rpm/lingram.spec.in" >"$topdir/SPECS/lingram.spec"
rpmbuild --quiet -bb --target "$arch" --define "_topdir $topdir" \
    --define "_rpmdir $topdir/RPMS" "$topdir/SPECS/lingram.spec"
built=$topdir/RPMS/$arch/lingram-$package_version-1.$arch.rpm
[ -f "$built" ] || fail "rpmbuild did not write $built"
requires=$(rpm -qp --requires "$built")
printf '%s\n' "$requires" | grep -q '^libgtk-4\.so\.1()' ||
    fail "the rpm does not require GTK 4 by soname; automatic requires did not run:
$requires"
if printf '%s\n' "$requires" | grep -q -e '^libtdjson' -e '^libntgcalls'; then
    fail "the rpm asks the system for Lingram's own libraries:
$requires"
fi
rpm=$out/lingram-$package_version-1.$arch.rpm
cp "$built" "$rpm"
printf 'build-packages: wrote %s\n  Requires: %s\n' "$rpm" "$(printf '%s\n' "$requires" | grep -v '^rpmlib(' | tr '\n' ' ')"
