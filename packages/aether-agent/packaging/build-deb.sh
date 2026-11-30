#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Package the release agent into aether-agent_<version>_<arch>.deb.
set -euo pipefail
crate_dir="$(cd "$(dirname "$0")/.." && pwd)"
out_dir="${1:?usage: build-deb.sh <output-dir>}"
epoch="${SOURCE_DATE_EPOCH:-1767225600}"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$crate_dir/Cargo.toml" | head -1)"
arch="$(dpkg --print-architecture)"
bin="${CARGO_TARGET_DIR:-$crate_dir/target}/release/aether-agent"
[[ -x "$bin" ]] || { echo "build-deb: missing $bin; run cargo build --release first" >&2; exit 1; }
pkg="$crate_dir/packaging"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT

install -d "$stage/usr/bin" "$stage/usr/lib/systemd/system" "$stage/usr/lib/systemd/system-preset" \
  "$stage/usr/share/aetheros" "$stage/etc/apt/preferences.d" "$stage/etc/apt/apt.conf.d" \
  "$stage/usr/share/doc/aether-agent" "$stage/DEBIAN"
install -m0755 "$bin" "$stage/usr/bin/aether-agent"
install -m0644 "$pkg/systemd/aether-agent.service" "$pkg/systemd/aether-agent.timer" "$stage/usr/lib/systemd/system/"
install -m0644 "$pkg/systemd/50-aether-agent.preset" "$stage/usr/lib/systemd/system-preset/"
install -m0644 "$pkg/systemd/agent.env.example" "$stage/usr/share/aetheros/agent.env.example"
install -m0644 "$pkg/apt/aetheros.pref" "$stage/etc/apt/preferences.d/aetheros.pref"
install -m0644 "$pkg/apt/50unattended-upgrades-aetheros" "$stage/etc/apt/apt.conf.d/50unattended-upgrades-aetheros"
install -m0644 "$crate_dir/../../LICENSE" "$stage/usr/share/doc/aether-agent/copyright"
install -m0755 "$pkg/debian/postinst" "$stage/DEBIAN/postinst"
# Admin-editable files are conffiles, so upgrades keep local changes.
printf '%s\n' /etc/apt/preferences.d/aetheros.pref /etc/apt/apt.conf.d/50unattended-upgrades-aetheros > "$stage/DEBIAN/conffiles"

installed_kib=$(du -sk "$stage/usr" "$stage/etc" | awk '{s+=$1} END {print s}')
cat > "$stage/DEBIAN/control" <<CONTROL
Package: aether-agent
Version: $version
Architecture: $arch
Maintainer: Project AetherOS Contributors <packaging@aetheros.example>
Section: admin
Priority: optional
Installed-Size: $installed_kib
Depends: libc6 (>= 2.34), systemd, apt, unattended-upgrades
Description: AetherOS device agent: non-personal heartbeat and APT channel switcher
 Sends one daily heartbeat containing eleven non-personal fields and applies
 the APT channel the fleet assigns. Only the agent's own fixed sources are read.
 The inspect-payload command shows exactly what would be sent.
CONTROL

find "$stage" -exec touch -h -d "@$epoch" {} +
mkdir -p "$out_dir"
deb="$out_dir/aether-agent_${version}_${arch}.deb"
rm -f "$deb"
dpkg-deb --root-owner-group --build "$stage" "$deb" >/dev/null
echo "built $deb"
