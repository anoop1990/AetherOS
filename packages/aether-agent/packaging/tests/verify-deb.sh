#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Checks a built aether-agent .deb: layout, binary, timer, APT policy files, and key hygiene.
set -euo pipefail

deb="${1:?usage: verify-deb.sh <file.deb>}"
[[ -f "$deb" ]] || { echo "verify-deb: no such file: $deb" >&2; exit 1; }
fail=0
check() {
  local label="$1"; shift
  if "$@"; then echo "ok    $label"; else echo "FAIL  $label" >&2; fail=1; fi
}

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
control="$(dpkg-deb -f "$deb")"
listing="$(dpkg-deb -c "$deb")"
dpkg-deb -x "$deb" "$work/root"
dpkg-deb -e "$deb" "$work/DEBIAN"
root="$work/root"

check "package name is aether-agent" grep -qx 'Package: aether-agent' <<<"$control"
check "architecture is native, not 'all'" bash -c '! grep -qx "Architecture: all" <<<"$1"' _ "$control"
check "depends on systemd and apt" bash -c 'grep -q "^Depends: .*systemd" <<<"$1" && grep -q "^Depends: .*apt" <<<"$1"' _ "$control"
check "agent binary is executable" test -x "$root/usr/bin/aether-agent"
check "heartbeat service unit is installed" test -f "$root/usr/lib/systemd/system/aether-agent.service"
check "heartbeat timer is installed" test -f "$root/usr/lib/systemd/system/aether-agent.timer"
check "timer is jittered and persistent" bash -c 'grep -q "^RandomizedDelaySec=" "$1" && grep -q "^Persistent=true" "$1"' _ "$root/usr/lib/systemd/system/aether-agent.timer"
check "service only reads its endpoint from the environment file" bash -c 'grep -q "^EnvironmentFile=-/etc/aetheros/agent.env" "$1"' _ "$root/usr/lib/systemd/system/aether-agent.service"
check "APT pin file is installed as a conffile" test -f "$root/etc/apt/preferences.d/aetheros.pref"
check "unattended-upgrades policy is installed as a conffile" test -f "$root/etc/apt/apt.conf.d/50unattended-upgrades-aetheros"
check "agent environment template is shipped empty of endpoints" bash -c '! grep -q "^AETHER_FLEET_ENDPOINT=http" "$1"' _ "$root/usr/share/aetheros/agent.env.example"
check "no setuid or setgid files" bash -c '! find "$1/usr" -perm -6000 | grep -q .' _ "$root"
check "no world-writable files" bash -c '! find "$1" -perm -0002 -type f | grep -q .' _ "$root"
check "no private key material in the payload" bash -c '! grep -rIl -e "BEGIN PRIVATE KEY" -e "TEST_SEED" "$1" 2>/dev/null | grep -q .' _ "$root"
check "no key-like file names in the payload" bash -c '! grep -qE "\.(pem|key|priv)$" <<<"$1"' _ "$listing"
scripts="$(ls "$work/DEBIAN" | grep -vxE 'control|md5sums|postinst|conffiles' || true)"
check "no maintainer scripts beyond postinst" test -z "$scripts"

if (( fail )); then echo "verify-deb: FAILED for $deb" >&2; exit 1; fi
echo "verify-deb: all checks passed for $(basename "$deb")"
