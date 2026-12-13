#!/usr/bin/env bash
# Builds Apple's RPM for Fedora.
#
# It makes a source tarball of Apple and casement (the library it is drawn
# with, a path dependency: ../casement, or $CASEMENT_DIR) side by side, every
# crate vendored, so the build needs no network; then runs rpmbuild in
# target/rpmbuild (or $RPM_TOPDIR).
#
#   packaging/build-rpm.sh          # the RPM and the source RPM
#   packaging/build-rpm.sh --srpm   # only the source RPM (for mock or copr)
#
# It needs:
#   sudo dnf install rpm-build cargo rust gcc alsa-lib-devel desktop-file-utils
set -euo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
casement=$(cd "${CASEMENT_DIR:-$root/../casement}" && pwd)
top=${RPM_TOPDIR:-$root/target/rpmbuild}
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/Cargo.toml" | head -n1)
name=apple-$version

build=-ba
case "${1:-}" in
    --srpm) build=-bs ;;
    "") ;;
    *) echo "usage: $0 [--srpm]" >&2; exit 2 ;;
esac

[ -f "$casement/crates/casement/Cargo.toml" ] || {
    echo "casement is not at $casement: set CASEMENT_DIR to its checkout" >&2
    exit 1
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

echo ":: copying Apple ($root) and casement ($casement)"
mkdir -p "$work/$name/apple" "$work/$name/casement"
tar -C "$root" --no-wildcards-match-slash --exclude=./target --exclude=./.git --exclude='./screenshot-*.png' -cf - . | tar -C "$work/$name/apple" -xf -
tar -C "$casement" --exclude=./target --exclude=./.git -cf - . | tar -C "$work/$name/casement" -xf -

echo ":: vendoring the crates"
(
    cd "$work/$name/apple"
    mkdir -p .cargo
    cargo vendor --locked --quiet vendor > .cargo/config.toml
)

echo ":: listing their licenses"
(cd "$work/$name/apple" && cargo metadata --format-version 1 --locked --offline) | python3 -I -c '
import json, sys
m = json.load(sys.stdin)
crates = sorted({(p["name"], p["version"], p.get("license") or "see its files") for p in m["packages"] if p["source"]})
print("Apple is built with casement (MIT) and these crates, vendored in its")
print("source package, under their licenses (some only build on other systems).")
print()
for name, version, license in crates:
    print(f"{name} {version}: {license}")
' > "$work/$name/apple/LICENSE.dependencies"

echo ":: making $name.tar.gz"
mkdir -p "$top/SOURCES" "$top/SPECS"
tar -C "$work" -czf "$top/SOURCES/$name.tar.gz" "$name"
sed "s/@VERSION@/$version/g" "$root/packaging/apple.spec" > "$top/SPECS/apple.spec"

echo ":: rpmbuild $build"
rpmbuild --define "_topdir $top" "$build" "$top/SPECS/apple.spec"

echo
echo "Built:"
find "$top/RPMS" "$top/SRPMS" -name "$name-*.rpm" -newer "$top/SPECS/apple.spec" 2>/dev/null | sed 's/^/  /'
if [ "$build" = -ba ]; then
    echo "Install with:"
    echo "  sudo dnf install $(find "$top/RPMS" -name "$name-*.rpm" -newer "$top/SPECS/apple.spec" | head -n1)"
fi
