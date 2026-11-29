#!/usr/bin/env python3
# SPDX-License-Identifier: Apache-2.0
"""Deterministically generate the example brand PNG assets.

Pure standard library (zlib + struct) so the output is byte-for-byte reproducible.
"""
from __future__ import annotations

import struct
import sys
import zlib
from pathlib import Path


def _chunk(tag: bytes, data: bytes) -> bytes:
    body = tag + data
    return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)


def write_png(path: Path, width: int, height: int, rgb_at) -> None:
    raw = bytearray()
    for y in range(height):
        raw.append(0)  # filter type: none
        for x in range(width):
            raw.extend(rgb_at(x, y, width, height))
    ihdr = struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0)
    png = b"\x89PNG\r\n\x1a\n" + _chunk(b"IHDR", ihdr) + _chunk(b"IDAT", zlib.compress(bytes(raw), 9)) + _chunk(b"IEND", b"")
    path.write_bytes(png)


def logo_pixel(x: int, y: int, w: int, h: int) -> tuple[int, int, int]:
    # Dark square with a centred blue disc: a neutral placeholder mark.
    cx, cy, r = w / 2, h / 2, min(w, h) / 3
    if (x - cx) ** 2 + (y - cy) ** 2 <= r * r:
        return (0x1F, 0x6F, 0xEB)
    return (0x0D, 0x11, 0x17)


def wallpaper_pixel(x: int, y: int, w: int, h: int) -> tuple[int, int, int]:
    # Vertical gradient from background to surface colour.
    t = y / max(h - 1, 1)
    top, bottom = (0x0D, 0x11, 0x17), (0x16, 0x1B, 0x22)
    return tuple(round(a + (b - a) * t) for a, b in zip(top, bottom))


def main(out_dir: Path) -> None:
    out_dir.mkdir(parents=True, exist_ok=True)
    write_png(out_dir / "logo.png", 128, 128, lambda x, y, w, h: logo_pixel(x, y, w, h))
    write_png(out_dir / "wallpaper.png", 320, 200, lambda x, y, w, h: wallpaper_pixel(x, y, w, h))


if __name__ == "__main__":
    main(Path(sys.argv[1]) if len(sys.argv) > 1 else Path(__file__).resolve().parent.parent / "examples" / "assets")
