# SPDX-License-Identifier: Apache-2.0
"""Tests for the aether-theme CLI. Written before implementation (TDD)."""
from __future__ import annotations

import shutil
from pathlib import Path

import pytest
import yaml

from aether_theme.cli import main

DEFAULT_BRAND = Path(__file__).resolve().parent.parent / "examples" / "default-brand.yaml"


def test_validate_accepts_default_brand(capsys):
    assert main(["validate", str(DEFAULT_BRAND)]) == 0
    assert "OK" in capsys.readouterr().out


def test_validate_rejects_bad_brand_with_exit_code_2(tmp_path, capsys):
    shutil.copytree(DEFAULT_BRAND.parent / "assets", tmp_path / "assets")
    data = yaml.safe_load(DEFAULT_BRAND.read_text(encoding="utf-8"))
    data["distro_slug"] = "Bad Slug"
    manifest = tmp_path / "brand.yaml"
    manifest.write_text(yaml.safe_dump(data), encoding="utf-8")
    assert main(["validate", str(manifest)]) == 2
    assert "distro_slug" in capsys.readouterr().err


def test_render_writes_tree_to_requested_root(tmp_path):
    root = tmp_path / "staging"
    assert main(["render", str(DEFAULT_BRAND), "--root", str(root)]) == 0
    assert (root / "etc/os-release").is_file()


def test_build_deb_writes_package_to_output_dir(tmp_path, monkeypatch):
    if shutil.which("dpkg-deb") is None:
        pytest.skip("dpkg-deb not installed")
    monkeypatch.setenv("SOURCE_DATE_EPOCH", "1767225600")
    out = tmp_path / "dist"
    assert main(["build-deb", str(DEFAULT_BRAND), "--out", str(out)]) == 0
    assert (out / "aetheros-branding-desktop_1.0_all.deb").is_file()


def test_no_subcommand_prints_usage_and_fails(capsys):
    with pytest.raises(SystemExit) as exc:
        main([])
    assert exc.value.code != 0
