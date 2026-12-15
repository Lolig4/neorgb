#!/bin/sh
# Check that pyproject.toml, the spec, the PKGBUILD and the Debian changelog all
# carry the same version, and that it is the given one:
#
#   packaging/check-version.sh [version]
set -eu
cd "$(dirname "$0")/.."
py=$(sed -n 's/^version = "\(.*\)"/\1/p' pyproject.toml)
want=${1:-$py}
bad=0
check() {  # file version
    [ "$2" = "$want" ] || { echo "$1: $2 statt $want" >&2; bad=1; }
}
check pyproject.toml "$py"
check packaging/fedora/neorgb.spec "$(sed -n 's/^Version: *//p' packaging/fedora/neorgb.spec)"
check packaging/arch/PKGBUILD "$(sed -n 's/^pkgver=//p' packaging/arch/PKGBUILD)"
check packaging/debian/changelog "$(sed -n '1s/.*(\(.*\)-[^-]*).*/\1/p' packaging/debian/changelog)"
[ $bad = 0 ] && echo "Version $want"
exit $bad
