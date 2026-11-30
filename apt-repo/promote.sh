#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Promote one exact version from one channel to the next. Promotion order is enforced by tools/repo.py.
set -euo pipefail

repo="${1:?usage: promote.sh <repo-dir> <package> <version> <from> <to>}"
pkg="${2:?missing package}"
version="${3:?missing version}"
src="${4:?missing source channel}"
dst="${5:?missing destination channel}"
here="$(cd "$(dirname "$0")" && pwd)"
: "${GNUPGHOME:?promote: set GNUPGHOME to the keyring that holds the signing key}"

python3 "$here/tools/repo.py" check-promotion "$here/channels.yaml" --from "$src" --to "$dst"

# reprepro keeps one version per suite, so the source's current version must be the one requested.
current="$(reprepro -b "$repo" list "$src" "$pkg" | awk -F': ' '{print $2}' | awk '{print $2}' | head -n1)"
if [[ "$current" != "$version" ]]; then
  echo "promote: $pkg version $version is not in $src (found: ${current:-none})" >&2
  exit 1
fi

reprepro -b "$repo" copy "$dst" "$src" "$pkg"
printf '%s %s %s %s->%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)" "$pkg" "$version" "$src" "$dst" >> "$repo/promotions.log"
echo "promote: $pkg $version moved $src -> $dst"
