# SPDX-License-Identifier: Apache-2.0
"""Channel model, promotion rules and reprepro configuration. Written before implementation (TDD)."""
import copy
from pathlib import Path

import pytest
import yaml

import sys
sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import repo  # noqa: E402

REPO_ROOT = Path(__file__).resolve().parents[1]


def base() -> dict:
    return yaml.safe_load((REPO_ROOT / "channels.yaml").read_text())


def test_shipped_channels_load_and_name_the_suites():
    cfg = repo.load(REPO_ROOT / "channels.yaml")
    assert repo.suites(cfg) == ["canary", "stable", "oem-acme"]


@pytest.mark.parametrize("slug", ["Acme", "acme;rm", "-acme", "acme-", "a--b", "", "x" * 40, "../etc"])
def test_rejects_unsafe_oem_slugs(slug):
    cfg = base()
    cfg["oems"] = [{"slug": slug}]
    with pytest.raises(repo.ConfigError):
        repo.validate(cfg)


def test_rejects_unknown_keys_so_typos_cannot_disable_checks():
    cfg = base()
    cfg["signing_key"] = "ABCDEF"
    with pytest.raises(repo.ConfigError):
        repo.validate(cfg)


def test_rejects_a_key_id_committed_to_the_file():
    cfg = base()
    cfg["channels"][0]["sign_with"] = "0xDEADBEEF"
    with pytest.raises(repo.ConfigError):
        repo.validate(cfg)


def test_rejects_promotion_cycles_and_unknown_parents():
    cfg = base()
    cfg["channels"][0]["promotes_from"] = "oem"
    with pytest.raises(repo.ConfigError):
        repo.validate(cfg)
    cfg = base()
    cfg["channels"][1]["promotes_from"] = "nightly"
    with pytest.raises(repo.ConfigError):
        repo.validate(cfg)


def test_rejects_duplicate_channels_and_oems():
    cfg = base()
    cfg["channels"].append(copy.deepcopy(cfg["channels"][0]))
    with pytest.raises(repo.ConfigError):
        repo.validate(cfg)
    cfg = base()
    cfg["oems"].append({"slug": "acme"})
    with pytest.raises(repo.ConfigError):
        repo.validate(cfg)


@pytest.mark.parametrize("src,dst", [("canary", "stable"), ("stable", "oem-acme")])
def test_allowed_promotions(src, dst):
    cfg = repo.load(REPO_ROOT / "channels.yaml")
    repo.check_promotion(cfg, src, dst)  # does not raise


@pytest.mark.parametrize("src,dst", [("canary", "oem-acme"), ("stable", "canary"), ("oem-acme", "stable"), ("canary", "canary"), ("stable", "oem-nobody")])
def test_refused_promotions(src, dst):
    cfg = repo.load(REPO_ROOT / "channels.yaml")
    with pytest.raises(repo.ConfigError):
        repo.check_promotion(cfg, src, dst)


def test_distributions_file_has_one_stanza_per_suite_and_the_signing_key():
    cfg = repo.load(REPO_ROOT / "channels.yaml")
    text = repo.distributions(cfg, key_id="0123456789ABCDEF0123456789ABCDEF01234567")
    stanzas = [s for s in text.strip().split("\n\n") if s.strip()]
    assert len(stanzas) == 3
    for stanza in stanzas:
        assert "Origin: AetherOS" in stanza
        assert "SignWith: 0123456789ABCDEF0123456789ABCDEF01234567" in stanza
        assert "Architectures: amd64 arm64" in stanza
        assert "Components: main" in stanza
    assert "Codename: oem-acme" in text


def test_distributions_refuses_an_empty_key_id():
    cfg = repo.load(REPO_ROOT / "channels.yaml")
    with pytest.raises(repo.ConfigError):
        repo.distributions(cfg, key_id="")
    with pytest.raises(repo.ConfigError):
        repo.distributions(cfg, key_id="x; rm -rf /")


def test_pin_file_keeps_canary_from_being_installed_automatically():
    text = repo.pin_file(repo.load(REPO_ROOT / "channels.yaml"))
    assert "Package: *\nPin: release o=AetherOS,a=canary\nPin-Priority: 100" in text
    assert "Pin: release o=AetherOS,a=stable\nPin-Priority: 500" in text
