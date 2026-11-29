#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Package already-built release binaries into aether-licensed_<version>_<arch>.deb.
# Usage: build-deb.sh <output-dir>
set -euo pipefail

crate_dir="$(cd "$(dirname "$0")/.." && pwd)"
out_dir="${1:?usage: build-deb.sh <output-dir>}"
epoch="${SOURCE_DATE_EPOCH:-1767225600}"

version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$crate_dir/Cargo.toml" | head -1)"
arch="$(dpkg --print-architecture)"
target_dir="${CARGO_TARGET_DIR:-$crate_dir/target}"
bin_dir="$target_dir/release"

for bin in aether-licensed aether-lic; do
  [[ -x "$bin_dir/$bin" ]] || { echo "build-deb: missing $bin_dir/$bin; run cargo build --release first" >&2; exit 1; }
done

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

install -d "$stage/usr/bin" "$stage/usr/lib/systemd/system" "$stage/usr/lib/systemd/system-preset" \
  "$stage/usr/share/dbus-1/system.d" "$stage/usr/share/doc/aether-licensed" "$stage/DEBIAN"
install -m0755 "$bin_dir/aether-licensed" "$stage/usr/bin/aether-licensed"
install -m0755 "$bin_dir/aether-lic" "$stage/usr/bin/aether-lic"
install -m0644 "$crate_dir/packaging/systemd/aether-licensed.service" "$stage/usr/lib/systemd/system/"
install -m0644 "$crate_dir/packaging/systemd/50-aether-licensed.preset" "$stage/usr/lib/systemd/system-preset/"
install -m0644 "$crate_dir/packaging/dbus/org.aetheros.License1.conf" "$stage/usr/share/dbus-1/system.d/"
install -m0644 "$crate_dir/packaging/debian/copyright" "$stage/usr/share/doc/aether-licensed/copyright"
install -m0755 "$crate_dir/packaging/debian/postinst" "$stage/DEBIAN/postinst"

installed_kib=$(du -sk "$stage/usr" | cut -f1)
cat > "$stage/DEBIAN/control" <<CONTROL
Package: aether-licensed
Version: $version
Architecture: $arch
Maintainer: Project AetherOS Contributors <packaging@aetheros.example>
Section: admin
Priority: optional
Installed-Size: $installed_kib
Depends: libc6 (>= 2.34), dbus, systemd
Description: Project AetherOS licence and clock guard
 Verifies offline Ed25519-signed licences, guards against clock rollback and
 reports licence status on the system bus. A licence problem only disables
 paid features. Local files and login are never blocked.
CONTROL

# Fixed timestamps so identical inputs give identical packages.
find "$stage" -exec touch -h -d "@$epoch" {} +

mkdir -p "$out_dir"
deb="$out_dir/aether-licensed_${version}_${arch}.deb"
rm -f "$deb"
dpkg-deb --root-owner-group --build "$stage" "$deb" >/dev/null
echo "built $deb"
