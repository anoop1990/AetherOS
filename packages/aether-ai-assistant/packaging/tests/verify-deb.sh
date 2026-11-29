#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Checks a built aether-ai-assistant .deb: metadata, layout, privileged-helper
# permissions, polkit policy, no model weights, and no key or secret material.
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

check "package name is aether-ai-assistant" grep -qx 'Package: aether-ai-assistant' <<<"$control"
check "architecture is not 'all' (binaries are native)" bash -c '! grep -qx "Architecture: all" <<<"$1"' _ "$control"
check "depends on polkit (pkexec) and systemd" bash -c 'grep -q "^Depends: .*policykit-1" <<<"$1" && grep -q "^Depends: .*systemd" <<<"$1"' _ "$control"
check "assistant daemon is executable" test -x "$root/usr/bin/aether-assistd"
check "ask-os CLI is executable" test -x "$root/usr/bin/ask-os"
check "overlay launcher is executable" test -x "$root/usr/bin/aether-overlay"
check "privileged helper is installed under libexec" test -x "$root/usr/libexec/aetheros/aether-ai-helper"
check "privileged helper is mode 0755 and root-owned" bash -c '[[ "$(stat -c %a "$1")" == 755 ]] && [[ "$(stat -c %U "$1")" == root ]]' _ "$root/usr/libexec/aetheros/aether-ai-helper"
check "helper is not in a user-writable location" bash -c '! [[ "$1" == */home/* ]]' _ "$root/usr/libexec/aetheros/aether-ai-helper"
check "polkit action policy is installed" test -f "$root/usr/share/polkit-1/actions/org.aetheros.ai.policy"
check "user daemon unit is installed" test -f "$root/usr/lib/systemd/user/aether-assistd.service"
check "user preset is installed" test -f "$root/usr/lib/systemd/user-preset/50-aether-assistd.preset"
check "desktop entry is installed" test -f "$root/usr/share/applications/aether-overlay.desktop"
check "hotkey definition is installed" test -f "$root/usr/share/aetheros/ai/aetheros-hotkey.dconf"
check "copyright file is installed" test -f "$root/usr/share/doc/aether-ai-assistant/copyright"

check "no setuid or setgid files" bash -c '! find "$1/usr" -perm -6000 | grep -q .' _ "$root"
check "no world-writable files" bash -c '! find "$1" -perm -0002 -type f | grep -q .' _ "$root"
check "no model weights are bundled" bash -c '! find "$1" -iname "*.gguf" | grep -q .' _ "$root"
check "no private key material in the payload" bash -c '! grep -rIl -e "BEGIN PRIVATE KEY" -e "BEGIN OPENSSH PRIVATE KEY" "$1" 2>/dev/null | grep -q .' _ "$root"
check "no key-like file names in the payload" bash -c '! grep -qE "\.(pem|key|priv)$" <<<"$1"' _ "$listing"
check "no configuration files under /etc are shipped" bash -c '! find "$1/etc" -type f 2>/dev/null | grep -q .' _ "$root"

scripts="$(ls "$work/DEBIAN" | grep -vxE 'control|md5sums' || true)"
check "the package ships no maintainer scripts" test -z "$scripts"

if (( fail )); then
  echo "verify-deb: FAILED for $deb" >&2
  exit 1
fi
echo "verify-deb: all checks passed for $(basename "$deb")"
