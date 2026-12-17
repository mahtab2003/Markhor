#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Audit Markhor app-icon coverage against the vendored mac-style sets.

Mirrors the resolver in crates/markhor-render/src/lib.rs (IconCache):
  lookup_app: mac-style remap (assets/icon-remap.json) first, then
  resolve(name): the name itself, then icon_alias(name), then
  icon_alternates() of both; each candidate is searched SVG-before-PNG
  in the flat theme dirs (WhiteSur <-> MacTahoe inherit each other),
  assets/icons/markhor-extra, the hicolor first-party tree, system theme
  layout and /usr/share/pixmaps.  When nothing resolves, the
  Categories= glyph (category_icon) is used, and only then the
  letter tile.

This script checks the repo-vendored locations only (plus any
--system-root given), and classifies every audited app as:
  remap     mac-remap target resolves in a vendored set
  vendored  the Icon= name itself ships in WhiteSur/MacTahoe
  alias     icon_alias()/icon_alternates() target ships
  markhor-extra  original Markhor-drawn icon in assets/icons/markhor-extra
  first-party  markhor-* icon in assets/icons/hicolor
  category  only the Categories= glyph resolves (GENERIC)
  missing   nothing resolves; letter tile (MISSING)
  absolute  Icon= is an absolute path (system file, not mac-style)

A remap/alias target that is a category glyph (applications-*) is
reported as GENERIC too, as is a direct hit on a tiny currentColor
action/symbolic glyph (e.g. WhiteSur's zoom.svg is a 32px action
glyph shadowing the Zoom brand tile).

Usage:
  scripts/icon-audit.py [--desktops DIR] [--tsv FILE] [--system-root DIR]
  --desktops  also audit every *.desktop in DIR
  --tsv       also audit rows "file|Name=..|Icon=..|Categories=.." as
              captured from a remote host, e.g.
              ssh host 'for f in /usr/share/applications/*.desktop; do
                echo "$(basename $f)|$(grep -m1 ^Name= $f)|\
$(grep -m1 ^Icon= $f)|$(grep -m1 ^Categories= $f)"; done'
Exit status is 1 when any audited app is GENERIC or MISSING.
"""
import argparse
import json
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# Representative third-party set (owner's dock + common Linux apps).
# (label, Icon= name as shipped by the app/flatpak, Categories=)
THIRD_PARTY = [
    ("Google Chrome", "google-chrome", "Network;WebBrowser;"),
    ("Google Chrome (flatpak)", "com.google.Chrome", "Network;WebBrowser;"),
    ("Chromium", "chromium", "Network;WebBrowser;"),
    ("Chromium (flatpak)", "org.chromium.Chromium", "Network;WebBrowser;"),
    ("Firefox", "firefox", "Network;WebBrowser;"),
    ("Firefox (flatpak)", "org.mozilla.firefox", "Network;WebBrowser;"),
    ("Firefox ESR", "firefox-esr", "Network;WebBrowser;"),
    ("Thunderbird", "thunderbird", "Network;Email;"),
    ("Thunderbird (flatpak)", "org.mozilla.thunderbird", "Network;Email;"),
    ("WhatsApp", "whatsapp", "Network;InstantMessaging;"),
    ("WhatsApp (ZapZap)", "com.rtosta.zapzap", "Network;InstantMessaging;"),
    ("VS Code", "code", "Development;IDE;"),
    ("VS Code (flatpak)", "com.visualstudio.code", "Development;IDE;"),
    ("VSCodium", "codium", "Development;IDE;"),
    ("VLC", "vlc", "AudioVideo;Player;"),
    ("VLC (flatpak)", "org.videolan.VLC", "AudioVideo;Player;"),
    ("Telegram", "telegram-desktop", "Network;InstantMessaging;"),
    ("Telegram (flatpak)", "org.telegram.desktop", "Network;InstantMessaging;"),
    ("Spotify", "spotify", "AudioVideo;Audio;Player;"),
    ("Spotify (flatpak)", "com.spotify.Client", "AudioVideo;Audio;Player;"),
    ("GIMP", "gimp", "Graphics;"),
    ("GIMP (flatpak)", "org.gimp.GIMP", "Graphics;"),
    ("LibreOffice", "libreoffice-startcenter", "Office;"),
    ("LibreOffice Writer", "libreoffice-writer", "Office;WordProcessor;"),
    ("LibreOffice Calc", "libreoffice-calc", "Office;Spreadsheet;"),
    ("LibreOffice Impress", "libreoffice-impress", "Office;Presentation;"),
    ("LibreOffice Draw", "libreoffice-draw", "Graphics;"),
    ("LibreOffice Base", "libreoffice-base", "Office;Database;"),
    ("LibreOffice Math", "libreoffice-math", "Office;"),
    ("LibreOffice Writer (flatpak)", "org.libreoffice.LibreOffice.writer", "Office;WordProcessor;"),
    ("Files (Nautilus)", "org.gnome.Nautilus", "System;FileManager;"),
    ("Thunar", "thunar", "System;FileManager;"),
    ("Terminal (GNOME)", "org.gnome.Terminal", "System;TerminalEmulator;"),
    ("Terminal (Xfce)", "org.xfce.terminal", "System;TerminalEmulator;"),
    ("Settings (GNOME)", "org.gnome.Settings", "Settings;"),
    ("Settings (Xfce)", "xfce4-settings-manager", "Settings;"),
    ("Camera (Cheese)", "org.gnome.Cheese", "AudioVideo;Photography;"),
    ("Camera (Snapshot)", "org.gnome.Snapshot", "AudioVideo;Photography;"),
    ("Muse", "claude", "Utility;"),
    ("Muse", "claude-desktop", "Utility;"),
    ("Discord", "discord", "Network;InstantMessaging;"),
    ("Discord (flatpak)", "com.discordapp.Discord", "Network;InstantMessaging;"),
    ("Slack", "slack", "Network;InstantMessaging;"),
    ("Slack (flatpak)", "com.slack.Slack", "Network;InstantMessaging;"),
    ("Zoom", "zoom", "Network;VideoConference;"),
    ("Zoom (flatpak)", "us.zoom.Zoom", "Network;VideoConference;"),
    ("OBS Studio", "obs-studio", "AudioVideo;Recorder;"),
    ("OBS Studio (flatpak)", "org.obsproject.Studio", "AudioVideo;Recorder;"),
    ("Blender", "blender", "Graphics;"),
    ("Blender (flatpak)", "org.blender.Blender", "Graphics;"),
    ("Inkscape", "inkscape", "Graphics;"),
    ("Inkscape (flatpak)", "org.inkscape.Inkscape", "Graphics;"),
    ("Krita", "krita", "Graphics;"),
    ("Krita (flatpak)", "org.kde.krita", "Graphics;"),
    ("Steam", "steam", "Game;"),
    ("Steam (flatpak)", "com.valvesoftware.Steam", "Game;"),
    ("Signal", "signal-desktop", "Network;InstantMessaging;"),
    ("Signal (flatpak)", "org.signal.Signal", "Network;InstantMessaging;"),
    ("Element", "element-desktop", "Network;InstantMessaging;"),
    ("Element (flatpak)", "im.riot.Riot", "Network;InstantMessaging;"),
    ("Obsidian", "obsidian", "Office;"),
    ("Obsidian (flatpak)", "md.obsidian.Obsidian", "Office;"),
    ("Postman", "postman", "Development;"),
    ("Postman (flatpak)", "com.getpostman.Postman", "Development;"),
    ("Docker", "docker", "Development;"),
    ("Docker Desktop", "com.docker.Docker", "Development;"),
    ("GitKraken", "gitkraken", "Development;"),
    ("GitKraken (flatpak)", "com.axosoft.GitKraken", "Development;"),
    ("Trash", "user-trash", ""),
    ("Trash (full)", "user-trash-full", ""),
]

GENERIC_TARGETS = ("applications-",)


def parse_lib_rs():
    """Extract icon_alias / icon_alternates / category_icon from the
    resolver source so the audit can never drift from the code."""
    src = open(os.path.join(ROOT, "crates/markhor-render/src/lib.rs")).read()

    def section(start, end):
        return src.split(start, 1)[1].split(end, 1)[0]

    alias = {}
    for names, target in re.findall(
            r'((?:"[^"]+"\s*(?:\|\s*)?)+) =>\s*(?:\{\s*)?Some\("([^"]+)"\)',
            section("fn icon_alias", "fn sibling_theme")):
        for n in re.findall(r'"([^"]+)"', names):
            alias[n] = target
    alternates = {}
    for name, targets in re.findall(r'"([^"]+)" => &\[([^\]]*)\]',
                                    section("fn icon_alternates", "fn system_theme_files")):
        alternates[name] = re.findall(r'"([^"]+)"', targets)
    # category_icon: two passes, additional categories first.
    cat_src = section("pub fn category_icon", "pub fn lookup_app")
    passes = cat_src.split("for cat in categories.split(';')")
    cat_maps = []
    for chunk in passes[1:]:
        m = {}
        for cats, target in re.findall(r'((?:"[^"]+"\s*(?:\|\s*)?)+) =>\s*(?:\{\s*)?Some\("([^"]+)"\)', chunk):
            for c in re.findall(r'"([^"]+)"', cats):
                m[c] = target
        cat_maps.append(m)

    def category_icon(categories):
        for m in cat_maps:
            for cat in categories.split(";"):
                if cat.strip() in m:
                    return m[cat.strip()]
        return None

    return alias, alternates, category_icon


class Sets:
    def __init__(self, system_root=None):
        self.dirs = []  # (source label, dir) in resolver order
        for theme in ("WhiteSur", "MacTahoe"):
            self.dirs.append(("vendored:" + theme,
                              os.path.join(ROOT, "assets/icons", theme)))
        self.dirs.append(("markhor-extra", os.path.join(ROOT, "assets/icons/markhor-extra")))
        self.dirs.append(("first-party",
                          os.path.join(ROOT, "assets/icons/hicolor/scalable/apps")))
        if system_root:
            for sub in ("usr/share/icons/hicolor/scalable/apps",
                        "usr/share/icons/hicolor/48x48/apps",
                        "usr/share/pixmaps"):
                self.dirs.append(("system", os.path.join(system_root, sub)))

    def find(self, name):
        """(source, path) for one bare icon name, SVG before PNG."""
        if name.startswith("/"):
            return ("absolute", name)
        base = re.sub(r"\.(svg|png)$", "", name)
        for ext in (".svg", ".png"):
            for label, d in self.dirs:
                p = os.path.join(d, base + ext)
                if os.path.isfile(p):
                    return (label, p)
        return None


def is_action_glyph(path):
    """Tiny currentColor SVGs are action/symbolic glyphs, not app tiles."""
    if not path.endswith(".svg") or os.path.getsize(path) > 2000:
        return False
    try:
        return "currentColor" in open(path, errors="ignore").read()
    except OSError:
        return False


def resolve(sets, remap, alias, alternates, category_icon, icon, categories):
    """Return (class, detail)."""
    if icon.startswith("/") and icon not in remap:
        return ("absolute", icon)
    if icon in remap:
        target = remap[icon]
        hit = sets.find(target)
        if hit:
            if target.startswith(GENERIC_TARGETS):
                return ("category", f"remap->{target} (generic glyph)")
            return ("remap", f"remap->{target} [{hit[0]}]")
    names = [icon]
    if alias.get(icon) and alias[icon] != icon:
        names.append(alias[icon])
    for n in list(names):
        for alt in alternates.get(n, []):
            if alt not in names:
                names.append(alt)
    for i, cand in enumerate(names):
        hit = sets.find(cand)
        if hit:
            if is_action_glyph(hit[1]):
                return ("category", f"{cand} is an action glyph, not an app tile")
            if i == 0:
                cls = {"markhor-extra": "markhor-extra", "first-party": "first-party"}.get(
                    hit[0], "vendored")
                return (cls, f"{cand} [{hit[0]}]")
            return ("alias", f"alias->{cand} [{hit[0]}]")
    cat = category_icon(categories or "")
    if cat and sets.find(cat):
        return ("category", f"category->{cat}")
    return ("missing", "letter tile")


def desktop_rows(directory):
    rows = []
    for f in sorted(os.listdir(directory)):
        if not f.endswith(".desktop"):
            continue
        fields = {}
        for line in open(os.path.join(directory, f), errors="ignore"):
            if line.startswith("[Desktop Action"):
                break
            m = re.match(r"(Name|Icon|Categories|NoDisplay)=(.*)", line.strip())
            if m and m.group(1) not in fields:
                fields[m.group(1)] = m.group(2)
        if fields.get("NoDisplay", "").lower() == "true":
            continue  # URI handlers etc.: never shown as app tiles
        rows.append((fields.get("Name", f), fields.get("Icon", ""),
                     fields.get("Categories", "")))
    return rows


def tsv_rows(path):
    rows = []
    for line in open(path, errors="ignore"):
        parts = line.rstrip("\n").split("|")
        if len(parts) < 3:
            continue
        fields = {}
        for part in parts[1:]:
            m = re.match(r"(Name|Icon|Categories|NoDisplay)=(.*)", part)
            if m:
                fields[m.group(1)] = m.group(2)
        if fields.get("NoDisplay", "").lower() == "true":
            continue
        rows.append((fields.get("Name", parts[0]), fields.get("Icon", ""),
                     fields.get("Categories", "")))
    return rows


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--desktops", action="append", default=[],
                    help="extra directory of .desktop files to audit")
    ap.add_argument("--tsv", action="append", default=[],
                    help="extra captured Name/Icon/Categories rows")
    ap.add_argument("--system-root", default=None,
                    help="also search <root>/usr/share/icons + pixmaps")
    args = ap.parse_args()

    remap = {k: v for k, v in json.load(
        open(os.path.join(ROOT, "assets/icon-remap.json"))).items()
        if not k.startswith("_")}
    alias, alternates, category_icon = parse_lib_rs()
    sets = Sets(args.system_root)

    groups = [("first-party (assets/applications)",
               desktop_rows(os.path.join(ROOT, "assets/applications"))),
              ("third-party representative set", THIRD_PARTY)]
    for d in args.desktops:
        groups.append((f"desktops in {d}", desktop_rows(d)))
    for t in args.tsv:
        groups.append((f"captured rows in {t}", tsv_rows(t)))

    bad = []
    for title, rows in groups:
        counts = {}
        print(f"\n== {title} ({len(rows)} apps)")
        for name, icon, cats in rows:
            if not icon:
                cls, detail = "missing", "no Icon= line"
            else:
                cls, detail = resolve(sets, remap, alias, alternates,
                                      category_icon, icon, cats)
            counts[cls] = counts.get(cls, 0) + 1
            flag = "  <-- GENERIC/MISSING" if cls in ("category", "missing", "absolute") else ""
            print(f"  {cls:12s} {name:34s} Icon={icon:44s} {detail}{flag}")
            if cls in ("category", "missing", "absolute"):
                bad.append((title, name, icon, cls, detail))
        print("  totals:", ", ".join(f"{k}={v}" for k, v in sorted(counts.items())))

    print(f"\n== missing/generic list ({len(bad)})")
    for title, name, icon, cls, detail in bad:
        print(f"  [{cls}] {name} (Icon={icon}) — {detail}  ({title})")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
