#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Balanced-spacing audit (v0.0.159; widened v0.0.227,
owner defect round 2 slice 4 / audit D).

The old audit asserted vocabulary, not geometry: a
ratchet on `y += literal` with 10 literals of headroom
that missed by/sy/gy/ty advances, float advances,
initial offsets and every geometry function not named
*_pitch. Both audits were green while the owner's
five screenshots were defective.

Fails when:
- a row-pitch/row-height const literal exists outside
  markhor-theme (canonical pitches: dense 24 / list 30 /
  sidebar 32 / comfortable 38 / two-line 46 / large 54
  / card 64 / form 48);
- a pitch function returns a literal instead of a token;
- geometry-variable literal advances (`y/by/sy/gy/ty/
  py/ry/ly/bx/... += N`, float included) exceed the
  per-crate ceiling — ceilings are EXACTLY today's
  counts, no headroom; any new literal advance fails
  until an old one is tokenised (ratchet down only);
- off-scale literal advances (value not on the
  spacing scale {4,8,12,16,20,24}, the pitch set, or
  {1,2}) exceed their per-crate ceiling, flagged
  separately from on-scale ones;
- initial geometry offsets (`let mut y = N`) exceed
  their per-crate ceiling;
- a named owner-surface geometry function
  (modal_geometry, cc_geometry, content_viewport,
  item_h, slider_track, list_layout, content_column,
  page_top, heading_y, folder_geom, notes_header_h,
  dropdown_geom_for) references no spacing token;
- a semantic spacing token has <2 consuming crates
  without a documented single-surface reason.

Allowlist: calendar DAY_PITCH (month-grid cell
geometry, not a list row) — documented in STATUS.md
v0.0.159.
"""
import collections
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
ALLOW = {("markhor-calendar", "DAY_PITCH")}
TOKENS = {
    "dense_row_height", "list_row_height", "sidebar_row_height",
    "comfortable_row_height", "two_line_row_height",
    "large_row_height", "card_row_height", "form_row_height",
}
GEO_VARS = {
    "y", "x", "by", "sy", "gy", "ty", "py", "ry", "ly", "bx",
    "cx", "ky", "row_y", "offset", "top", "bottom", "h", "w",
    "gx", "sx", "ax", "wx", "dx",
}
SCALE = {1, 2, 4, 8, 12, 16, 20, 24, 26, 30, 32, 38, 46, 48, 54, 64}
# Exact v0.0.227 counts (no headroom). Lower these when
# tokenising; never raise without a STATUS note.
ADV_CEILING = {
    "markhor-calendar": 1, "markhor-launcher": 2, "markhor-music": 1,
    "markhor-notes": 1, "markhor-panel": 1, "markhor-photos": 2,
    "markhor-reminders": 7, "markhor-screenshot": 1,
    "markhor-settings": 11, "markhor-widgets": 1,
}
OFFSCALE_CEILING = {
    "markhor-music": 1, "markhor-panel": 1, "markhor-photos": 2,
    "markhor-reminders": 2, "markhor-screenshot": 1, "markhor-settings": 6,
}
INIT_CEILING = {
    "markhor-calendar": 1, "markhor-dock": 1, "markhor-files": 2,
    "markhor-launcher": 2, "markhor-music": 2, "markhor-notes": 2,
    "markhor-photos": 1, "markhor-podcasts": 1, "markhor-reminders": 2,
    "markhor-render": 3, "markhor-screenshot": 1, "markhor-wm": 1,
}
GEOMETRY_FNS = {  # fn -> crates (owner surfaces)
    "modal_geometry": {"markhor-settings"},
    "cc_geometry": {"markhor-control"},
    "content_viewport": {"markhor-settings"},
    "item_h": {"markhor-panel"},
    "slider_track": {"markhor-panel"},
    "list_layout": {"markhor-control"},
    "content_column": {"markhor-settings"},
    "page_top": {"markhor-settings"},
    "heading_y": {"markhor-settings"},
    "folder_geom": {"markhor-notes"},
    "notes_header_h": {"markhor-notes"},
    "dropdown_geom_for": {"markhor-panel"},
    "sheet_geometry": {"markhor-polkit-agent"},
}
# Semantic tokens: >=2 consuming crates, or a named
# single-surface reason (audit D section 6).
SEMANTIC = {
    "card_padding": None,
    "section_gap": None,
    "content_edge_padding": None,
    "label_control_gap": None,
    "menu_padding_x": None,
    "menu_separator_height": None,
    "toolbar_padding": "Files toolbar only",
    "toolbar_gap": "Files toolbar only",
    "menu_slider_min_width": "panel slider menus only",
    "settings_page_top": "Settings scaffold only",
    "settings_heading_gap": "Settings scaffold only",
    "status_band_height": "Settings status band only",
    "cc_gap": "Control Hub only",
    "grouped_card_inset": "Settings grouped card only",
    "grouped_card_top": "Settings grouped card only",
}

bad = []
pitch_fns = 0
adv = collections.Counter()
offscale = collections.Counter()
init = collections.Counter()
consumers = {tok: set() for tok in SEMANTIC}
geometry_checked = 0

for path in sorted(ROOT.glob("crates/markhor-*/src/*.rs")):
    app = path.parts[-3]
    src = path.read_text()
    if app != "markhor-theme":
        for tok in SEMANTIC:
            if f".{tok}" in src:
                consumers[tok].add(app)
        for var, val in re.findall(r"\b(\w+) \+= (\d+(?:\.\d+)?)\b", src):
            if var in GEO_VARS or var.endswith(("_y", "_x")):
                adv[app] += 1
                if float(val) not in SCALE:
                    offscale[app] += 1
        for var, _val in re.findall(r"let mut (\w+) = (\d+(?:\.\d+)?);", src):
            # 0.1.4.1: a zero initial offset is an accumulator
            # origin, not a spacing literal (Notes y/x/cx = 0
            # tripped the ceiling with no geometry involved).
            if float(_val) != 0 and (var in GEO_VARS or var.endswith(("_y", "_x"))):
                init[app] += 1
    if app == "markhor-theme":
        continue
    for m in re.finditer(r"const (\w*(?:PITCH|ROW_H)\w*): i32 = (\d+);", src):
        if (app, m.group(1)) in ALLOW:
            continue
        bad.append(f"{app}: const {m.group(1)} = {m.group(2)} (use a spacing token)")
    for m in re.finditer(r"fn (\w+_pitch|\w+_row_h)\(m: &markhor_theme::Metrics\) -> i32 \{ ([^}]+) \}", src):
        pitch_fns += 1
        expr = m.group(2)
        # 0.1.3: a row height derived from its sibling
        # _pitch(m) (itself audited by this same loop and
        # required to name a row token) is token-driven
        # transitively; duplicating the pitch formula in
        # daily_row_h is exactly the drift the Weather
        # spacing fix removed.
        if not any(f"m.{t}" in expr for t in TOKENS) \
                and "_pitch(m)" not in expr:
            bad.append(f"{app}: {m.group(1)} returns non-token expr: {expr}")
    for m in re.finditer(r"fn (\w+)\s*\(", src):
        if app not in GEOMETRY_FNS.get(m.group(1), set()):
            continue
        i = src.find("{", m.end())
        if i < 0:
            continue
        depth, j = 0, i
        while j < len(src):
            if src[j] == "{":
                depth += 1
            elif src[j] == "}":
                depth -= 1
                if depth == 0:
                    break
            j += 1
        body = src[i:j]
        sig = src[m.start():i]
        geometry_checked += 1
        if not ("m." in body or "metrics" in sig or "spacing" in sig
                or "page_top" in body or "heading_y" in body):
            bad.append(f"{app}: geometry fn {m.group(1)} references no token")

for name, counts, ceilings in (
        ("literal advances", adv, ADV_CEILING),
        ("off-scale advances", offscale, OFFSCALE_CEILING),
        ("initial offsets", init, INIT_CEILING)):
    for app in sorted(set(counts) | set(ceilings)):
        if counts[app] > ceilings.get(app, 0):
            bad.append(
                f"{app}: {name} {counts[app]} > ceiling "
                f"{ceilings.get(app, 0)} (tokenise, do not raise)")

for tok, reason in SEMANTIC.items():
    if len(consumers[tok]) < 2 and reason is None:
        bad.append(
            f"semantic token {tok}: consumers "
            f"{sorted(consumers[tok])} (<2, no documented reason)")
    if not consumers[tok]:
        bad.append(f"semantic token {tok}: consumed nowhere (dead token)")

if bad:
    print("SPACING_AUDIT_FAIL")
    for b in bad:
        print(" ", b)
    sys.exit(1)
print(
    f"SPACING_AUDIT_OK pitch_fns={pitch_fns} allowlist={len(ALLOW)} "
    f"advances={sum(adv.values())} offscale={sum(offscale.values())} "
    f"inits={sum(init.values())} geometry_fns={geometry_checked} "
    f"semantic_tokens={len(SEMANTIC)}")
