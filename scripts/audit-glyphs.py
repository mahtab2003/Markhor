#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# audit-glyphs.py — every "lucide:<name>"/"bootstrap:<name>"
# glyph referenced in crates/ must be vendored under
# assets/glyphs/<provider>/<name>.svg. v0.0.152: General,
# Printers & Scanners and Software Update mapped to files
# that were never vendored and painted blank tiles silently
# (owner video review). The one intentional exception is
# markhor-render's negative test name.
import os
import re
import sys

ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
EXCEPTIONS = {"lucide:no-such-glyph-xyz"}
refs = set()
for dirpath, _dirs, files in os.walk(os.path.join(ROOT, "crates")):
    for name in files:
        if not name.endswith(".rs"):
            continue
        text = open(os.path.join(dirpath, name), errors="replace").read()
        refs.update(re.findall(r'"((?:lucide|bootstrap):[a-z0-9-]+)"', text))

missing = []
for ref in sorted(refs - EXCEPTIONS):
    provider, file = ref.split(":", 1)
    path = os.path.join(ROOT, "assets", "glyphs", provider, file + ".svg")
    if not os.path.exists(path):
        missing.append(ref)

if missing:
    print("AUDIT_GLYPHS_FAIL missing:", ", ".join(missing))
    sys.exit(1)
print(f"AUDIT_GLYPHS_OK refs={len(refs - EXCEPTIONS)}")
