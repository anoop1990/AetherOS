#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Create or refresh the signed AetherOS APT repository (reprepro).
#
# Required environment:
#   AETHER_REPO_SIGNING_KEY  key ID or fingerprint of the repository signing key
#   GNUPGHOME                keyring that holds that key (never committed)
set -euo pipefail

repo="${1:?usage: setup-repo.sh <repo-dir>}"
here="$(cd "$(dirname "$0")" && pwd)"
key="${AETHER_REPO_SIGNING_KEY:-}"
if [[ -z "$key" ]]; then
  echo "setup-repo: set AETHER_REPO_SIGNING_KEY to the repository signing key ID" >&2
  exit 2
fi
: "${GNUPGHOME:?setup-repo: set GNUPGHOME to the keyring that holds the signing key}"

mkdir -p "$repo/conf" "$repo/public"
python3 "$here/tools/repo.py" distributions "$here/channels.yaml" --key-id "$key" > "$repo/conf/distributions"
printf 'verbose\nignore wrongdistribution\n' > "$repo/conf/options"

# Binary keyring for apt's Signed-By. Only the public key is exported.
gpg --batch --yes --export "$key" > "$repo/public/aetheros-archive-keyring.gpg"

reprepro -b "$repo" export
echo "setup-repo: repository ready at $repo"
