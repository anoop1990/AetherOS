#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Channel model, promotion rules and reprepro configuration for the AetherOS repository.

The channel file is validated strictly. Unknown keys are refused, so a typo cannot
silently disable a check, and a signing key ID can never be stored in the file.
"""
from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

import yaml

TOP_KEYS = {"schema_version", "origin", "label", "architectures", "components", "channels", "oems"}
CHANNEL_KEYS = {"name", "promotes_from", "description"}
OEM_KEYS = {"slug"}
ARCHES = {"amd64", "arm64"}
KEY_ID = re.compile(r"^[0-9A-Fa-f]{16,64}$")
NAME = re.compile(r"^[A-Za-z][A-Za-z0-9 ._-]{0,31}$")


class ConfigError(ValueError):
    pass


def is_slug(s: str) -> bool:
    return (
        isinstance(s, str)
        and 2 <= len(s) <= 32
        and s[0].isascii()
        and s[0].islower()
        and all((c.isascii() and (c.islower() or c.isdigit())) or c == "-" for c in s)
        and not s.endswith("-")
        and "--" not in s
    )


def load(path: Path) -> dict:
    cfg = yaml.safe_load(Path(path).read_text())
    validate(cfg)
    return cfg


def validate(cfg: dict) -> None:
    if not isinstance(cfg, dict):
        raise ConfigError("channels file must be a mapping")
    unknown = set(cfg) - TOP_KEYS
    if unknown:
        raise ConfigError(f"unknown top-level keys: {sorted(unknown)}")
    if cfg.get("schema_version") != 1:
        raise ConfigError("schema_version must be 1")
    for field in ("origin", "label"):
        if not isinstance(cfg.get(field), str) or not NAME.match(cfg[field]):
            raise ConfigError(f"{field} is invalid")
    arches = cfg.get("architectures")
    if not isinstance(arches, list) or not arches or not set(arches) <= ARCHES or len(set(arches)) != len(arches):
        raise ConfigError("architectures must be a non-empty unique subset of amd64, arm64")
    if cfg.get("components") != ["main"]:
        raise ConfigError("components must be exactly [main]")

    channels = cfg.get("channels")
    if not isinstance(channels, list):
        raise ConfigError("channels must be a list")
    names = [c.get("name") if isinstance(c, dict) else None for c in channels]
    if len(set(names)) != len(names):
        raise ConfigError("duplicate channel names")
    if names != ["canary", "stable", "oem"]:
        raise ConfigError("channels must be canary, stable and oem in promotion order")
    for c in channels:
        if set(c) - CHANNEL_KEYS:
            raise ConfigError(f"unknown keys in channel {c.get('name')}")
        if "sign_with" in c or "key" in c:
            raise ConfigError("signing keys must not be stored in the channel file")
    expected_parent = {"canary": None, "stable": "canary", "oem": "stable"}
    for c in channels:
        if c.get("promotes_from") != expected_parent[c["name"]]:
            raise ConfigError(f"{c['name']} must promote from {expected_parent[c['name']]!r}")

    oems = cfg.get("oems", [])
    if not isinstance(oems, list):
        raise ConfigError("oems must be a list")
    slugs = []
    for o in oems:
        if not isinstance(o, dict) or set(o) - OEM_KEYS:
            raise ConfigError("each OEM entry may only have a slug")
        if not is_slug(o.get("slug")):
            raise ConfigError(f"unsafe OEM slug {o.get('slug')!r}")
        slugs.append(o["slug"])
    if len(set(slugs)) != len(slugs):
        raise ConfigError("duplicate OEM slugs")


def suites(cfg: dict) -> list[str]:
    out = ["canary", "stable"]
    out += [f"oem-{o['slug']}" for o in cfg.get("oems", [])]
    return out


def _parent(cfg: dict, suite: str) -> str | None:
    if suite == "canary":
        return None
    if suite == "stable":
        return "canary"
    if suite.startswith("oem-") and suite[4:] in {o["slug"] for o in cfg.get("oems", [])}:
        return "stable"
    raise ConfigError(f"unknown suite {suite!r}")


def check_promotion(cfg: dict, src: str, dst: str) -> None:
    """Promotion is one way: canary -> stable -> oem-<slug>. Anything else is refused."""
    if src not in suites(cfg) or dst not in suites(cfg):
        raise ConfigError(f"unknown suite in promotion {src!r} -> {dst!r}")
    if _parent(cfg, dst) != src:
        raise ConfigError(f"promotion {src} -> {dst} is not allowed; {dst} promotes from {_parent(cfg, dst)}")


def distributions(cfg: dict, key_id: str) -> str:
    if not key_id or not KEY_ID.match(key_id):
        raise ConfigError("signing key ID must be 16 to 64 hex characters")
    stanzas = []
    for suite in suites(cfg):
        stanzas.append(
            "\n".join(
                [
                    f"Codename: {suite}",
                    f"Suite: {suite}",
                    f"Origin: {cfg['origin']}",
                    f"Label: {cfg['label']}",
                    f"Architectures: {' '.join(cfg['architectures'])}",
                    f"Components: {' '.join(cfg['components'])}",
                    f"Description: {cfg['origin']} {suite}",
                    f"SignWith: {key_id}",
                ]
            )
            + "\n"
        )
    return "\n".join(stanzas)


def pin_file(cfg: dict) -> str:
    origin = cfg["origin"]
    return (
        "# Keep canary out of automatic installs. Stable is preferred. OEM suites use the same priority as stable.\n"
        f"Package: *\nPin: release o={origin},a=canary\nPin-Priority: 100\n\n"
        f"Package: *\nPin: release o={origin},a=stable\nPin-Priority: 500\n"
    )


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="repo.py")
    sub = parser.add_subparsers(dest="cmd", required=True)
    p = sub.add_parser("suites")
    p.add_argument("channels", type=Path)
    p = sub.add_parser("distributions")
    p.add_argument("channels", type=Path)
    p.add_argument("--key-id", required=True)
    p = sub.add_parser("check-promotion")
    p.add_argument("channels", type=Path)
    p.add_argument("--from", dest="src", required=True)
    p.add_argument("--to", dest="dst", required=True)
    p = sub.add_parser("pin")
    p.add_argument("channels", type=Path)
    args = parser.parse_args(argv)
    try:
        cfg = load(args.channels)
        if args.cmd == "suites":
            print("\n".join(suites(cfg)))
        elif args.cmd == "distributions":
            sys.stdout.write(distributions(cfg, args.key_id))
        elif args.cmd == "check-promotion":
            check_promotion(cfg, args.src, args.dst)
        elif args.cmd == "pin":
            sys.stdout.write(pin_file(cfg))
    except (ConfigError, OSError, yaml.YAMLError) as exc:
        print(f"repo: {exc}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
