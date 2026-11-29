# SPDX-License-Identifier: Apache-2.0
"""Tests for the <slug>-branding-desktop metapackage. Written before implementation (TDD)."""
from __future__ import annotations

import hashlib
import shutil
import subprocess
from pathlib import Path

import pytest

from aether_theme.deb import build_deb
from aether_theme.manifest import load_manifest

DEFAULT_BRAND = Path(__file__).resolve().parent.parent / "examples" / "default-brand.yaml"

pytestmark = pytest.mark.skipif(shutil.which("dpkg-deb") is None, reason="dpkg-deb not installed")


@pytest.fixture()
def brand():
    return load_manifest(DEFAULT_BRAND)


def _sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def _field(deb: Path, name: str) -> str:
    out = subprocess.run(
        ["dpkg-deb", "-f", str(deb), name], check=True, capture_output=True, text=True
    )
    return out.stdout.strip()


def test_package_name_and_metadata(tmp_path, brand, monkeypatch):
    monkeypatch.setenv("SOURCE_DATE_EPOCH", "1767225600")
    deb = build_deb(brand, tmp_path / "out")
    assert deb.name == "aetheros-branding-desktop_1.0_all.deb"
    assert _field(deb, "Package") == "aetheros-branding-desktop"
    assert _field(deb, "Version") == "1.0"
    assert _field(deb, "Architecture") == "all"
    assert _field(deb, "Maintainer") == "Project AetherOS Contributors <packaging@aetheros.example>"
    assert _field(deb, "Description").splitlines()[0] == "Project AetherOS branding and theme files"


def test_package_has_no_maintainer_scripts(tmp_path, brand, monkeypatch):
    monkeypatch.setenv("SOURCE_DATE_EPOCH", "1767225600")
    deb = build_deb(brand, tmp_path / "out")
    control_dir = tmp_path / "control"
    subprocess.run(["dpkg-deb", "-e", str(deb), str(control_dir)], check=True)
    names = {p.name for p in control_dir.iterdir()}
    assert not names & {"preinst", "postinst", "prerm", "postrm", "config", "triggers"}
    assert {"control", "md5sums"} <= names


def test_package_files_are_owned_by_root(tmp_path, brand, monkeypatch):
    monkeypatch.setenv("SOURCE_DATE_EPOCH", "1767225600")
    deb = build_deb(brand, tmp_path / "out")
    listing = subprocess.run(
        ["dpkg-deb", "-c", str(deb)], check=True, capture_output=True, text=True
    ).stdout.splitlines()
    file_lines = [line for line in listing if not line.endswith("/")]
    assert file_lines
    assert all(line.split()[1] == "root/root" for line in file_lines)


def test_build_is_reproducible(tmp_path, brand, monkeypatch):
    monkeypatch.setenv("SOURCE_DATE_EPOCH", "1767225600")
    first = build_deb(brand, tmp_path / "one")
    second = build_deb(brand, tmp_path / "two")
    assert _sha256(first) == _sha256(second)


def test_conffiles_only_list_etc_paths(tmp_path, brand, monkeypatch):
    monkeypatch.setenv("SOURCE_DATE_EPOCH", "1767225600")
    deb = build_deb(brand, tmp_path / "out")
    control_dir = tmp_path / "control"
    subprocess.run(["dpkg-deb", "-e", str(deb), str(control_dir)], check=True)
    conffiles = (control_dir / "conffiles").read_text(encoding="utf-8").split()
    assert conffiles
    assert all(path.startswith("/etc/") for path in conffiles)
