#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Package already-built release binaries into aether-ai-assistant_<version>_<arch>.deb.
# Model weights are not included. They are large and ship in a separate package.
# Usage: build-deb.sh <output-dir>
set -euo pipefail

crate_dir="$(cd "$(dirname "$0")/.." && pwd)"
out_dir="${1:?usage: build-deb.sh <output-dir>}"
epoch="${SOURCE_DATE_EPOCH:-1767225600}"

version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$crate_dir/Cargo.toml" | head -1)"
arch="$(dpkg --print-architecture)"
bin_dir="${CARGO_TARGET_DIR:-$crate_dir/target}/release"

for bin in aether-assistd ask-os aether-ai-helper; do
  [[ -x "$bin_dir/$bin" ]] || { echo "build-deb: missing $bin_dir/$bin; run cargo build --release first" >&2; exit 1; }
done

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
pkg="$crate_dir/packaging"

install -d "$stage/usr/bin" "$stage/usr/libexec/aetheros" "$stage/usr/lib/systemd/user" \
  "$stage/usr/lib/systemd/user-preset" "$stage/usr/share/polkit-1/actions" \
  "$stage/usr/share/applications" "$stage/usr/share/aetheros/ai" \
  "$stage/usr/share/doc/aether-ai-assistant" "$stage/DEBIAN"

install -m0755 "$bin_dir/aether-assistd" "$stage/usr/bin/aether-assistd"
install -m0755 "$bin_dir/ask-os" "$stage/usr/bin/ask-os"
install -m0755 "$pkg/overlay/aether-overlay" "$stage/usr/bin/aether-overlay"
# The privileged helper is root-owned and not writable by anyone else.
install -m0755 "$bin_dir/aether-ai-helper" "$stage/usr/libexec/aetheros/aether-ai-helper"
install -m0644 "$pkg/systemd/aether-assistd.service" "$stage/usr/lib/systemd/user/"
install -m0644 "$pkg/systemd/50-aether-assistd.preset" "$stage/usr/lib/systemd/user-preset/"
install -m0644 "$pkg/polkit/org.aetheros.ai.policy" "$stage/usr/share/polkit-1/actions/"
install -m0644 "$pkg/overlay/aether-overlay.desktop" "$stage/usr/share/applications/"
install -m0644 "$pkg/overlay/aetheros-hotkey.dconf" "$stage/usr/share/aetheros/ai/"
install -m0644 "$crate_dir/../../LICENSE" "$stage/usr/share/doc/aether-ai-assistant/copyright"

installed_kib=$(du -sk "$stage/usr" | cut -f1)
cat > "$stage/DEBIAN/control" <<CONTROL
Package: aether-ai-assistant
Version: $version
Architecture: $arch
Maintainer: Project AetherOS Contributors <packaging@aetheros.example>
Section: admin
Priority: optional
Installed-Size: $installed_kib
Depends: libc6 (>= 2.34), policykit-1, systemd, coreutils, iproute2
Recommends: zenity
Suggests: llama-server
Description: Project AetherOS local system assistant (ask-os)
 Answers questions about this machine using a language model that runs
 entirely locally. The daemon listens on 127.0.0.1 only and sends no prompts
 or files off the machine. Privileged changes need explicit approval and
 a polkit authentication.
CONTROL

# Fixed timestamps so identical inputs give identical packages.
find "$stage" -exec touch -h -d "@$epoch" {} +

mkdir -p "$out_dir"
deb="$out_dir/aether-ai-assistant_${version}_${arch}.deb"
rm -f "$deb"
dpkg-deb --root-owner-group --build "$stage" "$deb" >/dev/null
echo "built $deb"
