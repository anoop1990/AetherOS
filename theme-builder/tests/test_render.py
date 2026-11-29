# SPDX-License-Identifier: Apache-2.0
"""Tests for the branding renderer. Written before the implementation (TDD)."""
from __future__ import annotations

import hashlib
from pathlib import Path

import pytest

from aether_theme.manifest import load_manifest
from aether_theme.render import escape_text, render_tree

DEFAULT_BRAND = Path(__file__).resolve().parent.parent / "examples" / "default-brand.yaml"

EXPECTED_FILES = [
    "etc/os-release",
    "etc/plymouth/plymouthd.conf",
    "usr/share/plymouth/themes/aetheros/aetheros.plymouth",
    "usr/share/plymouth/themes/aetheros/aetheros.script",
    "usr/share/plymouth/themes/aetheros/logo.png",
    "usr/share/grub/themes/aetheros/theme.txt",
    "usr/share/grub/themes/aetheros/background.png",
    "etc/default/grub.d/50-aetheros-theme.cfg",
    "etc/lightdm/lightdm-gtk-greeter.conf.d/50-aetheros.conf",
    "usr/share/backgrounds/aetheros/wallpaper.png",
    "usr/share/aetheros/theme/aether-colors.css",
    "usr/share/aetheros/theme/qt/aetheros.colors",
    "usr/share/calamares/branding/aetheros/branding.desc",
    "usr/share/calamares/branding/aetheros/show.qml",
    "usr/share/calamares/branding/aetheros/logo.png",
    "etc/apt/sources.list.d/aetheros.sources",
    "usr/share/aetheros/brand.json",
]


@pytest.fixture()
def brand():
    return load_manifest(DEFAULT_BRAND)


@pytest.fixture()
def tree(tmp_path, brand):
    root = tmp_path / "root"
    render_tree(brand, root)
    return root


def _read(root: Path, rel: str) -> str:
    return (root / rel).read_text(encoding="utf-8")


def test_renders_every_expected_file(tree):
    for rel in EXPECTED_FILES:
        assert (tree / rel).is_file(), f"missing {rel}"


def test_os_release_carries_brand_identity(tree, brand):
    values = {}
    for line in _read(tree, "etc/os-release").splitlines():
        key, _, value = line.partition("=")
        values[key] = value.strip('"')
    assert values["NAME"] == "Project AetherOS"
    assert values["PRETTY_NAME"] == "Project AetherOS 1.0"
    assert values["ID"] == "aetheros"
    assert values["VERSION_ID"] == "1.0"
    assert values["HOME_URL"] == "https://aetheros.example/"


def test_grub_theme_uses_brand_colours(tree):
    theme = _read(tree, "usr/share/grub/themes/aetheros/theme.txt")
    assert 'desktop-color: "#0D1117"' in theme
    assert '"#1F6FEB"' in theme


def test_plymouth_definition_points_at_slug_directory(tree):
    definition = _read(tree, "usr/share/plymouth/themes/aetheros/aetheros.plymouth")
    assert "ImageDir=/usr/share/plymouth/themes/aetheros" in definition
    assert "ScriptFile=/usr/share/plymouth/themes/aetheros/aetheros.script" in definition
    assert "Name=Project AetherOS" in definition


def test_plymouthd_conf_selects_brand_theme(tree):
    assert "Theme=aetheros" in _read(tree, "etc/plymouth/plymouthd.conf")


def test_lightdm_greeter_uses_brand_wallpaper(tree):
    conf = _read(tree, "etc/lightdm/lightdm-gtk-greeter.conf.d/50-aetheros.conf")
    assert "background=/usr/share/backgrounds/aetheros/wallpaper.png" in conf


def test_gtk_css_defines_colour_tokens(tree):
    css = _read(tree, "usr/share/aetheros/theme/aether-colors.css")
    assert "@define-color aether_primary #1F6FEB;" in css
    assert "@define-color aether_background #0D1117;" in css


def test_qt_colour_scheme_uses_rgb_triplets(tree):
    scheme = _read(tree, "usr/share/aetheros/theme/qt/aetheros.colors")
    assert "[Colors:Window]" in scheme
    assert "BackgroundNormal=22,27,34" in scheme  # surface #161B22
    assert "ForegroundNormal=230,237,243" in scheme  # foreground #E6EDF3


def test_calamares_branding_desc_names_the_distro(tree):
    desc = _read(tree, "usr/share/calamares/branding/aetheros/branding.desc")
    assert 'componentName:  "aetheros"' in desc
    assert 'productName:    "Project AetherOS"' in desc


def test_apt_sources_have_one_stanza_per_channel_signed_by_keyring(tree):
    sources = _read(tree, "etc/apt/sources.list.d/aetheros.sources")
    stanzas = [s for s in sources.strip().split("\n\n") if s.strip()]
    assert len(stanzas) == 2
    assert "Suites: canary" in stanzas[0]
    assert "Suites: stable" in stanzas[1]
    for stanza in stanzas:
        assert "URIs: https://apt.aetheros.example/repo" in stanza
        assert "Signed-By: /usr/share/keyrings/aetheros-archive-keyring.gpg" in stanza
        assert "Components: main" in stanza


def test_brand_json_is_deterministic_and_secret_free(tree):
    text = _read(tree, "usr/share/aetheros/brand.json")
    assert text == _read(tree, "usr/share/aetheros/brand.json")
    assert '"distro_slug": "aetheros"' in text
    # Absolute asset paths from the build host must not leak into shipped files.
    assert str(DEFAULT_BRAND.parent) not in text


def test_rendering_twice_is_byte_identical(tmp_path, brand):
    def digest(root: Path) -> str:
        h = hashlib.sha256()
        for path in sorted(p for p in root.rglob("*") if p.is_file()):
            h.update(str(path.relative_to(root)).encode())
            h.update(path.read_bytes())
        return h.hexdigest()

    first, second = tmp_path / "a", tmp_path / "b"
    render_tree(brand, first)
    render_tree(brand, second)
    assert digest(first) == digest(second)


def test_refuses_to_render_into_existing_non_empty_dir(tmp_path, brand):
    root = tmp_path / "root"
    root.mkdir()
    (root / "keep.txt").write_text("do not clobber", encoding="utf-8")
    with pytest.raises(FileExistsError):
        render_tree(brand, root)
    assert (root / "keep.txt").read_text(encoding="utf-8") == "do not clobber"


def test_refuses_system_root_as_target(brand):
    with pytest.raises(ValueError, match="refusing"):
        render_tree(brand, Path("/"))


@pytest.mark.parametrize(
    ("raw", "expected"),
    [
        ('plain', 'plain'),
        ('say "hi"', 'say \\"hi\\"'),
        ('back\\slash', 'back\\\\slash'),
        ("dollar $x", "dollar $x"),
    ],
)
def test_escape_text_for_quoted_contexts(raw, expected):
    assert escape_text(raw) == expected


def test_force_overwrites_branding_files_but_never_deletes_unrelated_content(tmp_path, brand):
    root = tmp_path / "root"
    root.mkdir()
    (root / "keep.txt").write_text("unrelated user data", encoding="utf-8")
    render_tree(brand, root, force=True)
    assert (root / "keep.txt").read_text(encoding="utf-8") == "unrelated user data"
    assert (root / "etc/os-release").is_file()


def test_refuses_symlinked_directory_inside_root(tmp_path, brand):
    outside = tmp_path / "outside"
    outside.mkdir()
    root = tmp_path / "root"
    root.mkdir()
    (root / "etc").symlink_to(outside, target_is_directory=True)
    with pytest.raises(ValueError, match="symlink"):
        render_tree(brand, root, force=True)
    assert list(outside.iterdir()) == []


def test_replaces_symlinked_file_instead_of_following_it(tmp_path, brand):
    victim = tmp_path / "victim"
    victim.write_text("untouched", encoding="utf-8")
    root = tmp_path / "root"
    (root / "etc").mkdir(parents=True)
    (root / "etc/os-release").symlink_to(victim)
    render_tree(brand, root, force=True)
    assert victim.read_text(encoding="utf-8") == "untouched"
    assert not (root / "etc/os-release").is_symlink()
    assert "NAME=" in (root / "etc/os-release").read_text(encoding="utf-8")
