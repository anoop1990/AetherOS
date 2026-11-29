# SPDX-License-Identifier: Apache-2.0
"""aether-theme command-line interface.

Exit codes: 0 success, 1 build/render failure, 2 invalid manifest or usage.
"""
from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

from aether_theme.deb import build_deb
from aether_theme.manifest import ManifestError, load_manifest
from aether_theme.render import render_tree


def _build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="aether-theme", description="Compile brand.yaml into AetherOS branding.")
    sub = parser.add_subparsers(dest="command", required=True)

    validate = sub.add_parser("validate", help="validate a brand manifest")
    validate.add_argument("manifest", type=Path)

    render = sub.add_parser("render", help="render branding files into a root tree")
    render.add_argument("manifest", type=Path)
    render.add_argument("--root", type=Path, required=True, help="empty directory to write into")
    render.add_argument("--force", action="store_true", help="replace the directory if it exists")

    deb = sub.add_parser("build-deb", help="build the <slug>-branding-desktop package")
    deb.add_argument("manifest", type=Path)
    deb.add_argument("--out", type=Path, required=True, help="directory for the .deb")
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = _build_parser()
    args = parser.parse_args(argv)

    try:
        brand = load_manifest(args.manifest)
    except ManifestError as exc:
        print(f"aether-theme: invalid manifest: {exc}", file=sys.stderr)
        return 2

    try:
        if args.command == "validate":
            print(f"OK: {brand['distro_slug']} {brand['version']} ({args.manifest})")
            return 0
        if args.command == "render":
            written = render_tree(brand, args.root, force=args.force)
            print(f"rendered {len(written)} files into {args.root}")
            return 0
        if args.command == "build-deb":
            deb_path = build_deb(brand, args.out)
            print(f"built {deb_path}")
            return 0
    except (OSError, ValueError, RuntimeError, subprocess.CalledProcessError) as exc:
        print(f"aether-theme: {args.command} failed: {exc}", file=sys.stderr)
        return 1

    parser.error(f"unknown command {args.command}")  # pragma: no cover
    return 2  # pragma: no cover


if __name__ == "__main__":
    raise SystemExit(main())
