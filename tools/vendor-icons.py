#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Vendor the open mac-style SVG icon themes into assets/icons/.

Inputs (source checkouts, not committed):
  WS_ICONS   WhiteSur-icon-theme checkout   (default /tmp/ws-icons)
  MT_ICONS   MacTahoe-icon-theme checkout   (default /tmp/mt-icons)

For each theme, the categories the shell + ecosystem need are
flattened by icon name into assets/icons/<Theme>/<name>.svg:
  apps/scalable, places/scalable, devices/scalable, mimes/scalable,
  preferences/32, status/symbolic, status/32, actions/32,
  categories/32  (in that priority order — the first category to
  provide a name wins; collisions are printed, never silent).
Symlinks are dereferenced (a vendored file is always a real file).
Licences, source commits and archive hashes: see THIRD_PARTY.md.
"""
import os
import shutil
import sys

CATEGORIES = [
    "apps/scalable",
    "places/scalable",
    "devices/scalable",
    "mimes/scalable",
    "preferences/32",
    "status/symbolic",
    "status/32",
    "actions/32",
    "categories/32",
]

THEMES = [
    ("WhiteSur", os.environ.get("WS_ICONS", "/tmp/ws-icons")),
    ("MacTahoe", os.environ.get("MT_ICONS", "/tmp/mt-icons")),
]

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def vendor(theme: str, src_root: str) -> None:
    out_dir = os.path.join(ROOT, "assets", "icons", theme)
    os.makedirs(out_dir, exist_ok=True)
    seen: dict[str, str] = {}
    collisions = []
    total_bytes = 0
    for cat in CATEGORIES:
        cat_dir = os.path.join(src_root, "src", cat)
        if not os.path.isdir(cat_dir):
            print(f"{theme}: MISSING category {cat}")
            continue
        for entry in sorted(os.listdir(cat_dir)):
            if not entry.endswith(".svg"):
                continue
            name = entry[: -len(".svg")]
            src = os.path.join(cat_dir, entry)
            if name in seen:
                collisions.append(f"{name} ({cat} shadowed by {seen[name]})")
                continue
            seen[name] = cat
            dst = os.path.join(out_dir, entry)
            shutil.copyfile(src, dst)  # copyfile follows symlinks
            total_bytes += os.path.getsize(dst)
    print(f"{theme}: vendored {len(seen)} SVGs, {total_bytes / 1e6:.1f} MB")
    for c in collisions:
        print(f"{theme}: collision {c}")


def main() -> int:
    for theme, src in THEMES:
        if not os.path.isdir(src):
            print(f"{theme}: source checkout {src} not found")
            return 1
        vendor(theme, src)
    return 0


if __name__ == "__main__":
    sys.exit(main())
