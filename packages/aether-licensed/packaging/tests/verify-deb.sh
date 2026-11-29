#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Checks a built aether-licensed .deb: metadata, file layout, permissions, and that
# no private key material or test fixtures are shipped.
set -euo pipefail

deb="${1:?usage: verify-deb.sh <file.deb>}"
[[ -f "$deb" ]] || { echo "verify-deb: no such file: $deb" >&2; exit 1; }

fail=0
check() {
  local label="$1"
  shift
  if "$@"; then
    echo "ok    $label"
  else
    echo "FAIL  $label" >&2
    fail=1
  fi
}

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
control="$(dpkg-deb -f "$deb")"
listing="$(dpkg-deb -c "$deb")"
dpkg-deb -x "$deb" "$work/root"
dpkg-deb -e "$deb" "$work/DEBIAN"
root="$work/root"

check "package name is aether-licensed" grep -qx 'Package: aether-licensed' <<<"$control"
check "architecture is not 'all' (binaries are native)" bash -c '! grep -qx "Architecture: all" <<<"$1"' _ "$control"
check "depends on systemd and dbus" bash -c 'grep -q "^Depends: .*systemd" <<<"$1" && grep -q "^Depends: .*dbus" <<<"$1"' _ "$control"
check "daemon binary is executable" test -x "$root/usr/bin/aether-licensed"
check "CLI binary is executable" test -x "$root/usr/bin/aether-lic"
check "systemd unit is installed" test -f "$root/usr/lib/systemd/system/aether-licensed.service"
check "D-Bus policy is installed" test -f "$root/usr/share/dbus-1/system.d/org.aetheros.License1.conf"
check "systemd preset is installed" test -f "$root/usr/lib/systemd/system-preset/50-aether-licensed.preset"
check "copyright file is installed" test -f "$root/usr/share/doc/aether-licensed/copyright"
check "no setuid or setgid binaries" bash -c '! find "$1/usr" -perm -6000 | grep -q .' _ "$root"
check "no world-writable files" bash -c '! find "$1" -perm -0002 -type f | grep -q .' _ "$root"
check "no private key material in the payload" bash -c '! grep -rIl -e "BEGIN PRIVATE KEY" -e "TEST_SEED" "$1" 2>/dev/null | grep -q .' _ "$root"
check "no key-like file names in the payload" bash -c '! grep -qE "\.(pem|key|priv)$" <<<"$1"' _ "$listing"
check "no configuration files under /etc are shipped" bash -c '! find "$1/etc" -type f 2>/dev/null | grep -q .' _ "$root"

# Only postinst may be a maintainer script. No pre/post removal hooks.
scripts="$(ls "$work/DEBIAN" | grep -vxE 'control|md5sums|postinst' || true)"
check "no maintainer scripts beyond postinst" test -z "$scripts"

if (( fail )); then
  echo "verify-deb: FAILED for $deb" >&2
  exit 1
fi
echo "verify-deb: all checks passed for $(basename "$deb")"
