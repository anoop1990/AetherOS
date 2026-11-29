# SPDX-License-Identifier: Apache-2.0
"""Load and validate brand.yaml.

Security properties:
  * YAML is parsed with yaml.safe_load only (no object construction).
  * Every string is rejected if it contains control characters.
  * Values are checked against brand.schema.json (closed object shapes,
    anchored regular expressions).
  * Asset paths must be relative, must resolve (after symlink resolution)
    inside the brand directory, must have an allowed extension, must match
    the file's magic bytes, and must not exceed MAX_ASSET_BYTES.
"""
from __future__ import annotations

import json
import os
from pathlib import Path
from typing import Any

import jsonschema
import yaml

SCHEMA_PATH = Path(__file__).resolve().parent / "brand.schema.json"

MAX_ASSET_BYTES = 8 * 1024 * 1024

# Allowed raster formats and the magic bytes each must start with.
# SVG is deliberately excluded: it can carry script and external references.
ASSET_MAGIC = {
    ".png": b"\x89PNG\r\n\x1a\n",
    ".jpg": b"\xff\xd8\xff",
    ".jpeg": b"\xff\xd8\xff",
}

ASSET_FIELDS = ("logo", "wallpaper", "boot_logo", "installer_logo")


class ManifestError(ValueError):
    """Raised for any invalid brand manifest. The message names the field."""


def _load_schema() -> dict[str, Any]:
    return json.loads(SCHEMA_PATH.read_text(encoding="utf-8"))


def _iter_strings(node: Any, path: str = "$"):
    if isinstance(node, str):
        yield path, node
    elif isinstance(node, dict):
        for key, value in node.items():
            yield from _iter_strings(value, f"{path}.{key}")
    elif isinstance(node, list):
        for index, value in enumerate(node):
            yield from _iter_strings(value, f"{path}[{index}]")


def _check_control_characters(data: Any) -> None:
    # Checked before the schema: regex '$' in Python matches before a trailing
    # newline, so the schema alone would let "1.0\n" through.
    for path, text in _iter_strings(data):
        if any(ord(ch) < 0x20 or ord(ch) == 0x7F for ch in text):
            raise ManifestError(f"{path}: contains control characters")


def _schema_errors(data: Any) -> list[str]:
    validator = jsonschema.Draft202012Validator(_load_schema())
    errors = sorted(validator.iter_errors(data), key=lambda err: list(err.absolute_path))
    return [f"{err.json_path}: {err.message}" for err in errors]


def _resolve_asset(brand_dir: Path, value: str, field: str) -> Path:
    if not isinstance(value, str) or not value:
        raise ManifestError(f"{field}: must be a non-empty relative path")
    if os.path.isabs(value) or value.startswith("~") or "\\" in value or "\x00" in value:
        raise ManifestError(f"{field}: must be a relative path inside the brand directory")

    real = Path(os.path.realpath(brand_dir / value))
    if not real.is_relative_to(brand_dir):
        raise ManifestError(f"{field}: resolves outside the brand directory")
    if not real.is_file():
        raise ManifestError(f"{field}: file not found: {value}")

    extension = Path(value).suffix.lower()
    magic = ASSET_MAGIC.get(extension)
    if magic is None:
        raise ManifestError(f"{field}: extension {extension!r} is not allowed")

    size = real.stat().st_size
    if size > MAX_ASSET_BYTES:
        raise ManifestError(f"{field}: {size} bytes exceeds the {MAX_ASSET_BYTES} byte limit")

    with real.open("rb") as handle:
        head = handle.read(len(magic))
    if head != magic:
        raise ManifestError(f"{field}: file content does not match a {extension} image")
    return real


def load_manifest(path: str | os.PathLike[str]) -> dict[str, Any]:
    """Parse and validate a brand manifest.

    Returns the manifest as a dict. ``assets`` values are replaced with the
    absolute, symlink-resolved paths of the verified files.
    """
    manifest_path = Path(path)
    try:
        raw = manifest_path.read_text(encoding="utf-8")
    except (OSError, UnicodeDecodeError) as exc:
        raise ManifestError(f"cannot read {manifest_path}: {exc}") from exc

    try:
        data = yaml.safe_load(raw)
    except yaml.YAMLError as exc:
        raise ManifestError(f"invalid YAML in {manifest_path}: {exc}") from exc

    if not isinstance(data, dict):
        raise ManifestError("$: manifest must be a mapping")

    _check_control_characters(data)

    errors = _schema_errors(data)
    if errors:
        raise ManifestError("; ".join(errors))

    brand_dir = manifest_path.resolve().parent
    resolved_assets = {
        field: str(_resolve_asset(brand_dir, data["assets"][field], f"assets.{field}"))
        for field in ASSET_FIELDS
    }
    data["assets"] = resolved_assets
    return data
