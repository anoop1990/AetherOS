#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Upload a package. Only canary accepts uploads. Everything else is reached by promotion.
set -euo pipefail

repo="${1:?usage: publish.sh <repo-dir> <canary> <package.deb>}"
suite="${2:?usage: publish.sh <repo-dir> <canary> <package.deb>}"
deb="${3:?usage: publish.sh <repo-dir> <canary> <package.deb>}"
here="$(cd "$(dirname "$0")" && pwd)"

if [[ "$suite" != "canary" ]]; then
  echo "publish: only canary accepts uploads; promote $suite from canary instead" >&2
  exit 2
fi
[[ -f "$deb" ]] || { echo "publish: no such package: $deb" >&2; exit 2; }
: "${GNUPGHOME:?publish: set GNUPGHOME to the keyring that holds the signing key}"

reprepro -b "$repo" includedeb "$suite" "$deb"
echo "publish: $(basename "$deb") uploaded to $suite"
