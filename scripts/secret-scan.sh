#!/usr/bin/env bash
# SPDX-License-Identifier: Apache-2.0
# Fail if any tracked or unignored file contains private key or token material.
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

# Patterns: PEM private keys, AWS access key IDs, GitHub and Slack tokens.
patterns='-----BEGIN ((RSA|EC|DSA|OPENSSH|PGP|ENCRYPTED) )?PRIVATE KEY|AKIA[0-9A-Z]{16}|gh[pousr]_[A-Za-z0-9]{36}|xox[baprs]-[A-Za-z0-9-]{10,}'

hits=$(git ls-files --cached --others --exclude-standard -z \
  | xargs -0 -r grep -IlE -e "$patterns" -- 2>/dev/null || true)

if [[ -n "$hits" ]]; then
  echo "secret-scan: possible secret material in:" >&2
  echo "$hits" >&2
  exit 1
fi
echo "secret-scan: clean"
