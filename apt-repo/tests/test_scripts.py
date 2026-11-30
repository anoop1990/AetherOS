# SPDX-License-Identifier: Apache-2.0
"""Shipped client configuration and the repository secret policy. Written before implementation (TDD)."""
import re
from pathlib import Path

REPO = Path(__file__).resolve().parents[1]


def test_unattended_upgrades_follow_only_stable_and_never_reboot():
    text = (REPO / "client/50unattended-upgrades-aetheros").read_text()
    assert 'origin=AetherOS,archive=stable' in text
    assert "canary" not in text
    assert 'Unattended-Upgrade::Automatic-Reboot "false";' in text


def test_client_sources_pin_the_signing_keyring():
    text = (REPO / "client/aetheros.sources").read_text()
    assert "Signed-By: /etc/apt/keyrings/aetheros-archive-keyring.gpg" in text
    assert "Enabled: no" in text  # the switcher writes the active channel; nothing is enabled by default here


def test_no_private_key_material_or_key_ids_are_committed():
    for path in REPO.rglob("*"):
        if path.is_file() and "tests" not in path.parts:
            text = path.read_text(errors="ignore")
            assert "PRIVATE KEY" not in text, path
            assert not re.search(r"\b[0-9A-F]{40}\b", text), f"key fingerprint in {path}"


def test_setup_script_requires_an_explicit_key_and_gnupghome():
    text = (REPO / "setup-repo.sh").read_text()
    assert "AETHER_REPO_SIGNING_KEY" in text and "GNUPGHOME" in text
    assert "set -euo pipefail" in text
    assert "eval" not in text and "sh -c" not in text
