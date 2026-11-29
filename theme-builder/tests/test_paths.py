# SPDX-License-Identifier: Apache-2.0
"""Tests for asset path safety. Written before the implementation (TDD)."""
from __future__ import annotations

import os
import shutil
from pathlib import Path

import pytest
import yaml

from aether_theme.manifest import ManifestError, load_manifest

EXAMPLE_DIR = Path(__file__).resolve().parent.parent / "examples"
PNG_MAGIC = b"\x89PNG\r\n\x1a\n"


def _brand_with_assets(tmp_path: Path) -> Path:
    shutil.copytree(EXAMPLE_DIR / "assets", tmp_path / "assets", dirs_exist_ok=True)
    data = yaml.safe_load((EXAMPLE_DIR / "default-brand.yaml").read_text(encoding="utf-8"))
    manifest = tmp_path / "brand.yaml"
    manifest.write_text(yaml.safe_dump(data, sort_keys=False), encoding="utf-8")
    return manifest


def _set_wallpaper(manifest: Path, value: str) -> None:
    data = yaml.safe_load(manifest.read_text(encoding="utf-8"))
    data["assets"]["wallpaper"] = value
    manifest.write_text(yaml.safe_dump(data, sort_keys=False), encoding="utf-8")


def test_valid_asset_in_subdirectory_resolves_inside_brand_dir(tmp_path):
    manifest = _brand_with_assets(tmp_path)
    brand = load_manifest(manifest)
    resolved = Path(brand["assets"]["wallpaper"])
    assert resolved == (tmp_path / "assets" / "wallpaper.png").resolve()


@pytest.mark.parametrize("value", ["/etc/passwd", "/usr/share/backgrounds/x.png"])
def test_rejects_absolute_asset_paths(tmp_path, value):
    manifest = _brand_with_assets(tmp_path)
    _set_wallpaper(manifest, value)
    with pytest.raises(ManifestError, match="assets.wallpaper"):
        load_manifest(manifest)


@pytest.mark.parametrize("value", ["../secret.png", "assets/../../secret.png", "./../x.png"])
def test_rejects_parent_traversal(tmp_path, value):
    manifest = _brand_with_assets(tmp_path)
    (tmp_path.parent / "secret.png").write_bytes(PNG_MAGIC + b"0" * 16)
    _set_wallpaper(manifest, value)
    with pytest.raises(ManifestError, match="assets.wallpaper"):
        load_manifest(manifest)


def test_rejects_symlink_escaping_brand_dir(tmp_path):
    outside = tmp_path / "outside"
    outside.mkdir()
    (outside / "real.png").write_bytes(PNG_MAGIC + b"0" * 16)
    brand_dir = tmp_path / "brand"
    brand_dir.mkdir()
    manifest = _brand_with_assets(brand_dir)
    os.symlink(outside / "real.png", brand_dir / "assets" / "linked.png")
    _set_wallpaper(manifest, "assets/linked.png")
    with pytest.raises(ManifestError, match="assets.wallpaper"):
        load_manifest(manifest)


def test_rejects_extension_outside_allowlist(tmp_path):
    manifest = _brand_with_assets(tmp_path)
    (tmp_path / "assets" / "evil.sh").write_text("#!/bin/sh\nid\n", encoding="utf-8")
    _set_wallpaper(manifest, "assets/evil.sh")
    with pytest.raises(ManifestError, match="assets.wallpaper"):
        load_manifest(manifest)


def test_rejects_file_whose_content_is_not_the_declared_image_type(tmp_path):
    manifest = _brand_with_assets(tmp_path)
    (tmp_path / "assets" / "fake.png").write_text("<script>alert(1)</script>", encoding="utf-8")
    _set_wallpaper(manifest, "assets/fake.png")
    with pytest.raises(ManifestError, match="assets.wallpaper"):
        load_manifest(manifest)


def test_rejects_oversized_asset(tmp_path, monkeypatch):
    import aether_theme.manifest as manifest_mod

    monkeypatch.setattr(manifest_mod, "MAX_ASSET_BYTES", 1024)
    manifest = _brand_with_assets(tmp_path)
    (tmp_path / "assets" / "big.png").write_bytes(PNG_MAGIC + b"0" * 4096)
    _set_wallpaper(manifest, "assets/big.png")
    with pytest.raises(ManifestError, match="assets.wallpaper"):
        load_manifest(manifest)


def test_rejects_missing_asset(tmp_path):
    manifest = _brand_with_assets(tmp_path)
    _set_wallpaper(manifest, "assets/nope.png")
    with pytest.raises(ManifestError, match="assets.wallpaper"):
        load_manifest(manifest)
