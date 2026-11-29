# SPDX-License-Identifier: Apache-2.0
"""Tests for brand.yaml validation. Written before the implementation (TDD)."""
from __future__ import annotations

import copy
import shutil
from pathlib import Path

import pytest
import yaml

from aether_theme.manifest import ManifestError, load_manifest

HERE = Path(__file__).resolve().parent
EXAMPLE_DIR = HERE.parent / "examples"
DEFAULT_BRAND = EXAMPLE_DIR / "default-brand.yaml"


def _write_brand(tmp_path: Path, data: dict) -> Path:
    """Copy the example assets next to a temporary brand.yaml and write data."""
    assets_src = EXAMPLE_DIR / "assets"
    assets_dst = tmp_path / "assets"
    shutil.copytree(assets_src, assets_dst, dirs_exist_ok=True)
    manifest = tmp_path / "brand.yaml"
    manifest.write_text(yaml.safe_dump(data, sort_keys=False), encoding="utf-8")
    return manifest


def _default_data() -> dict:
    return yaml.safe_load(DEFAULT_BRAND.read_text(encoding="utf-8"))


def test_default_brand_is_valid():
    brand = load_manifest(DEFAULT_BRAND)
    assert brand["distro_slug"] == "aetheros"
    assert brand["distro_name"] == "Project AetherOS"
    assert brand["version"] == "1.0"


@pytest.mark.parametrize(
    "slug",
    ["Aether", "1aether", "aether os", "aether;rm", "a", "aether/../x", "", "aether_os", "x" * 40],
)
def test_rejects_invalid_distro_slug(tmp_path, slug):
    data = _default_data()
    data["distro_slug"] = slug
    with pytest.raises(ManifestError, match="distro_slug"):
        load_manifest(_write_brand(tmp_path, data))


@pytest.mark.parametrize(
    "name",
    ['Aether"; rm -rf /', "Aether\nOS", "Aether$(id)", "<script>x</script>", "Aether`id`", "Aether{x}", "Aether\\x", ""],
)
def test_rejects_injection_characters_in_distro_name(tmp_path, name):
    data = _default_data()
    data["distro_name"] = name
    with pytest.raises(ManifestError, match="distro_name"):
        load_manifest(_write_brand(tmp_path, data))


@pytest.mark.parametrize("version", ["1", "1.0.0.0", "v1.0", "1.0; reboot", "1.0\n"])
def test_rejects_bad_version(tmp_path, version):
    data = _default_data()
    data["version"] = version
    with pytest.raises(ManifestError, match="version"):
        load_manifest(_write_brand(tmp_path, data))


@pytest.mark.parametrize("color", ["red", "#GGGGGG", "#1234567", "#12345", "rgb(1,2,3)", "#fff;"])
def test_rejects_non_hex_colors(tmp_path, color):
    data = _default_data()
    data["colors"]["primary"] = color
    with pytest.raises(ManifestError, match="colors.primary"):
        load_manifest(_write_brand(tmp_path, data))


def test_rejects_unknown_top_level_key(tmp_path):
    data = _default_data()
    data["postinst_script"] = "rm -rf /"
    with pytest.raises(ManifestError, match="postinst_script"):
        load_manifest(_write_brand(tmp_path, data))


def test_rejects_missing_required_field(tmp_path):
    data = _default_data()
    del data["vendor_name"]
    with pytest.raises(ManifestError, match="vendor_name"):
        load_manifest(_write_brand(tmp_path, data))


@pytest.mark.parametrize(
    "url",
    ["http://apt.aetheros.example/repo", "https://user:pw@apt.aetheros.example/repo", "file:///etc", "https://apt.aetheros.example/repo name"],
)
def test_rejects_unsafe_apt_channel_urls(tmp_path, url):
    data = _default_data()
    data["apt"]["channel_base_url"] = url
    with pytest.raises(ManifestError, match="channel_base_url"):
        load_manifest(_write_brand(tmp_path, data))


@pytest.mark.parametrize(
    "path",
    ["/etc/passwd", "/usr/share/keyrings/../../../etc/shadow", "/usr/share/keyrings/x.gpg;id"],
)
def test_rejects_keyring_path_outside_keyring_dir(tmp_path, path):
    data = _default_data()
    data["apt"]["keyring_path"] = path
    with pytest.raises(ManifestError, match="keyring_path"):
        load_manifest(_write_brand(tmp_path, data))


def test_rejects_unknown_apt_channel(tmp_path):
    data = _default_data()
    data["apt"]["channels"] = ["canary", "nightly"]
    with pytest.raises(ManifestError, match="channels"):
        load_manifest(_write_brand(tmp_path, data))


def test_rejects_yaml_with_python_object_tags(tmp_path):
    bad = tmp_path / "brand.yaml"
    bad.write_text("!!python/object/apply:os.system ['id']\n", encoding="utf-8")
    with pytest.raises(ManifestError):
        load_manifest(bad)


def test_rejects_wrong_schema_version(tmp_path):
    data = copy.deepcopy(_default_data())
    data["schema_version"] = 2
    with pytest.raises(ManifestError, match="schema_version"):
        load_manifest(_write_brand(tmp_path, data))
