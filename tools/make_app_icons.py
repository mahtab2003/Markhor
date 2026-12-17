#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Generate the first-party Markhor app icons (v0.0.12 item N4).

One consistent family: a 512x512 rounded-square tile with a
per-app vertical gradient (the WhiteSur/MacTahoe visual
language) and a simple white glyph drawn from geometric
primitives. Output: assets/icons/hicolor/scalable/apps/markhor-<app>.svg — installed
by the .deb to /usr/share/icons/hicolor/scalable/apps/ and
referenced by each app's .desktop Icon=, so an Markhor app's icon
resolves on ANY install, not only where a mac-style theme
happens to ship a lookalike name.
"""
import math
import os

OUT = os.path.join(os.path.dirname(__file__), "..", "assets", "icons", "hicolor", "scalable", "apps")

W = 'fill="#ffffff"'
WA = 'fill="#ffffff" fill-opacity="0.85"'
WO = 'fill="none" stroke="#ffffff" stroke-width="26" stroke-linecap="round" stroke-linejoin="round"'


def icon(name, c1, c2, glyph, extra_defs=""):
    svg = f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512">
  <defs>
    <linearGradient id="bg" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="{c1}"/>
      <stop offset="1" stop-color="{c2}"/>
    </linearGradient>{extra_defs}
  </defs>
  <rect x="6" y="6" width="500" height="500" rx="112" fill="url(#bg)"/>
{glyph}
</svg>
'''
    path = os.path.join(OUT, f"markhor-{name}.svg")
    with open(path, "w") as f:
        f.write(svg)
    print("wrote", path)


def gear(cx, cy, r_out, r_in, teeth=8):
    parts = []
    for i in range(teeth):
        a = 2 * math.pi * i / teeth
        w = 0.30  # half tooth angle
        pts = []
        for ang, r in ((a - w, r_in), (a - w * 0.55, r_out), (a + w * 0.55, r_out), (a + w, r_in)):
            pts.append(f"{cx + r * math.cos(ang):.1f},{cy + r * math.sin(ang):.1f}")
        parts.append(f'<polygon points="{" ".join(pts)}" {W}/>')
    parts.append(f'<circle cx="{cx}" cy="{cy}" r="{r_in}" {W}/>')
    parts.append(f'<circle cx="{cx}" cy="{cy}" r="{r_in * 0.45:.0f}" fill="#8e8e93"/>')
    return "\n".join(parts)


os.makedirs(OUT, exist_ok=True)

# Files — a folder.
icon("files", "#57b6f0", "#1c7ed6", '''
  <path d="M76 168 a24 24 0 0 1 24-24 h96 l36 40 h204 a24 24 0 0 1 24 24 v176 a24 24 0 0 1-24 24 H100 a24 24 0 0 1-24-24 z" fill="#ffffff"/>
  <rect x="76" y="196" width="360" height="26" fill="#000000" fill-opacity="0.08"/>
''')

# Settings — a gear on graphite.
icon("settings", "#a7adb5", "#63676d", "  " + gear(256, 256, 150, 104))

# Store — a shopping bag.
icon("store", "#5ec2f7", "#0a6cff", '''
  <path d="M150 178 h212 l-14 218 a28 28 0 0 1-28 26 H192 a28 28 0 0 1-28-26 z" fill="#ffffff"/>
  <path d="M206 196 v-34 a50 50 0 0 1 100 0 v34" fill="none" stroke="#ffffff" stroke-width="26" stroke-linecap="round"/>
  <circle cx="206" cy="200" r="11" fill="#0a6cff"/>
  <circle cx="306" cy="200" r="11" fill="#0a6cff"/>
''')

# Notes — a ruled page with a folded corner.
icon("notes", "#ffd60a", "#f5b90d", '''
  <path d="M140 92 h176 l56 56 v272 a16 16 0 0 1-16 16 H140 a16 16 0 0 1-16-16 V108 a16 16 0 0 1 16-16z" fill="#ffffff"/>
  <path d="M316 92 v40 a16 16 0 0 0 16 16 h40z" fill="#e8e8e8"/>
  <g stroke="#c7c7cc" stroke-width="13" stroke-linecap="round">
    <line x1="162" y1="216" x2="350" y2="216"/>
    <line x1="162" y1="272" x2="350" y2="272"/>
    <line x1="162" y1="328" x2="300" y2="328"/>
  </g>
''')

# Calendar — page, binder rings, day grid.
icon("calendar", "#ffffff", "#e8e8ec", '''
  <rect x="84" y="104" width="344" height="320" rx="28" fill="#ffffff"/>
  <path d="M84 132 a28 28 0 0 1 28-28 h288 a28 28 0 0 1 28 28 v44 H84z" fill="#fc3c44"/>
  <rect x="140" y="78" width="26" height="66" rx="13" fill="#48484a"/>
  <rect x="346" y="78" width="26" height="66" rx="13" fill="#48484a"/>
  <g fill="#48484a">
    <circle cx="150" cy="248" r="17"/><circle cx="226" cy="248" r="17"/><circle cx="302" cy="248" r="17"/><circle cx="378" cy="248" r="17"/>
    <circle cx="150" cy="322" r="17"/><circle cx="226" cy="322" r="17"/><circle cx="302" cy="322" r="17"/>
  </g>
  <circle cx="378" cy="322" r="17" fill="#fc3c44"/>
'''.replace('fill="#ffffff"\n  <path d="M84 132', 'fill="#f2f2f7"\n  <path d="M84 132'))

# Reminders — checked list.
icon("reminders", "#ffffff", "#ececf0", '''
  <rect x="76" y="84" width="360" height="344" rx="30" fill="#ffffff"/>
  <g>
    <circle cx="140" cy="160" r="24" fill="#ff9f0a"/>
    <path d="M128 160 l9 9 l17-18" fill="none" stroke="#ffffff" stroke-width="9" stroke-linecap="round" stroke-linejoin="round"/>
    <rect x="188" y="147" width="196" height="26" rx="13" fill="#3a3a3c"/>
    <circle cx="140" cy="256" r="24" fill="#30d158"/>
    <path d="M128 256 l9 9 l17-18" fill="none" stroke="#ffffff" stroke-width="9" stroke-linecap="round" stroke-linejoin="round"/>
    <rect x="188" y="243" width="160" height="26" rx="13" fill="#3a3a3c"/>
    <circle cx="140" cy="352" r="24" fill="#0a84ff"/>
    <rect x="188" y="339" width="178" height="26" rx="13" fill="#c7c7cc"/>
  </g>
'''.replace('fill="#ffffff"\n  <g>', 'fill="#f7f7fa"\n  <g>'))

# Clock — face and hands.
icon("clock", "#3a3a3c", "#000000", '''
  <circle cx="256" cy="256" r="168" fill="#ffffff"/>
  <g stroke="#1d1d1f" stroke-width="17" stroke-linecap="round">
    <line x1="256" y1="256" x2="256" y2="158"/>
    <line x1="256" y1="256" x2="330" y2="292"/>
  </g>
  <circle cx="256" cy="256" r="15" fill="#ff9f0a"/>
''')

# Calculator — body, display, keys.
icon("calculator", "#5a5a5e", "#1d1d1f", '''
  <rect x="136" y="78" width="240" height="356" rx="30" fill="#2c2c2e"/>
  <rect x="164" y="106" width="184" height="62" rx="10" fill="#a8e063"/>
  <g fill="#f5f5f7">
    <circle cx="190" cy="212" r="17"/><circle cx="256" cy="212" r="17"/><circle cx="322" cy="212" r="17"/>
    <circle cx="190" cy="276" r="17"/><circle cx="256" cy="276" r="17"/><circle cx="322" cy="276" r="17"/>
    <circle cx="190" cy="340" r="17"/><circle cx="256" cy="340" r="17"/>
  </g>
  <circle cx="322" cy="340" r="17" fill="#ff9f0a"/>
  <rect x="164" y="386" width="104" height="30" rx="15" fill="#f5f5f7"/>
  <circle cx="322" cy="401" r="17" fill="#ff9f0a"/>
''')

# Music — a quaver.
icon("music", "#fc5c7d", "#fc3c44", '''
  <path d="M292 344 a46 34 0 1 1-14-26.6 V132 l130-26 v186.4 a46 34 0 1 1-14-26.6 V146 l-88 18z" fill="#ffffff"/>
''')

# Photos — framed landscape.
icon("photos", "#ffffff", "#e9e9ee", '''
  <rect x="80" y="104" width="352" height="304" rx="26" fill="#ffffff"/>
  <circle cx="352" cy="176" r="30" fill="#ffd60a"/>
  <path d="M80 356 L206 226 L288 302 L340 254 L432 344 V382 a26 26 0 0 1-26 26 H106 a26 26 0 0 1-26-26z" fill="#34c759"/>
  <path d="M80 382 a26 26 0 0 0 26 26 h300 a26 26 0 0 0 26-26 v-10 L318 268 L206 374 L80 252z" fill="#0a84ff" fill-opacity="0.85"/>
'''.replace('fill="#ffffff"\n  <circle', 'fill="#fdfdff"\n  <circle'))

# Preview — an eye.
icon("preview", "#64d2ff", "#0a84ff", '''
  <path d="M64 256 C130 148 382 148 448 256 C382 364 130 364 64 256z" fill="#ffffff"/>
  <circle cx="256" cy="256" r="72" fill="#0a84ff"/>
  <circle cx="256" cy="256" r="30" fill="#1d1d1f"/>
  <circle cx="280" cy="232" r="13" fill="#ffffff"/>
''')

# Screenshot — crop corners over a dot.
icon("screenshot", "#98989d", "#48484a", '''
  <g fill="none" stroke="#ffffff" stroke-width="30" stroke-linecap="round">
    <path d="M116 176 V132 a16 16 0 0 1 16-16 h44"/>
    <path d="M336 116 h44 a16 16 0 0 1 16 16 v44"/>
    <path d="M396 336 v44 a16 16 0 0 1-16 16 h-44"/>
    <path d="M176 396 h-44 a16 16 0 0 1-16-16 v-44"/>
  </g>
  <circle cx="256" cy="256" r="34" fill="#ffffff"/>
''')

# Weather — sun behind a cloud.
icon("weather", "#5ec2f7", "#0a84ff", '''
  <g stroke="#ffd60a" stroke-width="20" stroke-linecap="round">
    <line x1="176" y1="76" x2="176" y2="112"/>
    <line x1="86" y1="122" x2="112" y2="148"/>
    <line x1="266" y1="122" x2="240" y2="148"/>
    <line x1="64" y1="212" x2="100" y2="212"/>
  </g>
  <circle cx="176" cy="186" r="58" fill="#ffd60a"/>
  <path d="M150 386 a66 66 0 0 1 4-131.8 A88 88 0 0 1 322 236 a58 58 0 0 1-8 150z" fill="#ffffff"/>
''')

# Terminal — prompt glyphs on near-black.
icon("terminal", "#3a3a3c", "#000000", '''
  <path d="M120 168 l84 66-84 66" fill="none" stroke="#30d158" stroke-width="30" stroke-linecap="round" stroke-linejoin="round"/>
  <rect x="226" y="286" width="150" height="28" rx="6" fill="#30d158"/>
''')

# Contacts — a person on a book.
icon("contacts", "#b8b8bd", "#7a7a80", '''
  <rect x="104" y="84" width="304" height="344" rx="24" fill="#ffffff"/>
  <rect x="104" y="84" width="34" height="344" rx="17" fill="#0a84ff"/>
  <circle cx="272" cy="206" r="52" fill="#8e8e93"/>
  <path d="M182 368 a90 62 0 0 1 180 0 v22 H182z" fill="#8e8e93"/>
''')

# Sticky Notes — a note, slightly turned, folded corner.
icon("stickies", "#ffe45e", "#ffd60a", '''
  <g transform="rotate(-4 256 256)">
    <path d="M128 118 h256 v218 l-58 58 H128z" fill="#fff3a0"/>
    <path d="M326 394 v-58 h58z" fill="#e6c619"/>
    <g stroke="#b89b00" stroke-width="11" stroke-linecap="round" opacity="0.55">
      <line x1="164" y1="188" x2="348" y2="188"/>
      <line x1="164" y1="242" x2="348" y2="242"/>
      <line x1="164" y1="296" x2="292" y2="296"/>
    </g>
  </g>
''')

# Maps — a pin.
icon("maps", "#7ee787", "#30b455", '''
  <path d="M256 76 c-70 0-124 52-124 118 0 84 104 218 116 232 a10 10 0 0 0 16 0 c12-14 116-148 116-232 0-66-54-118-124-118z" fill="#fc3c44"/>
  <circle cx="256" cy="196" r="54" fill="#ffffff"/>
''')

# Podcasts — broadcast rings.
icon("podcasts", "#b06ab3", "#7d3ac1", '''
  <circle cx="256" cy="226" r="34" fill="#ffffff"/>
  <g fill="none" stroke="#ffffff" stroke-linecap="round">
    <path d="M196 168 a84 84 0 0 0 0 116" stroke-width="24"/>
    <path d="M316 168 a84 84 0 0 1 0 116" stroke-width="24"/>
    <path d="M156 130 a140 140 0 0 0 0 192" stroke-width="24" opacity="0.7"/>
    <path d="M356 130 a140 140 0 0 1 0 192" stroke-width="24" opacity="0.7"/>
  </g>
  <rect x="242" y="300" width="28" height="80" rx="14" fill="#ffffff"/>
  <path d="M176 402 h160" stroke="#ffffff" stroke-width="24" stroke-linecap="round"/>
''')

# Voice Notes — a waveform.
icon("voicememos", "#fc6a5e", "#fc3c44", '''
  <g fill="#ffffff">
    <rect x="106" y="216" width="26" height="80" rx="13"/>
    <rect x="152" y="186" width="26" height="140" rx="13"/>
    <rect x="198" y="146" width="26" height="220" rx="13"/>
    <rect x="244" y="196" width="26" height="120" rx="13"/>
    <rect x="290" y="166" width="26" height="180" rx="13"/>
    <rect x="336" y="206" width="26" height="100" rx="13"/>
    <rect x="382" y="226" width="26" height="60" rx="13"/>
  </g>
''')

# Fonts — a serif Aa.
icon("fonts", "#f5f5f7", "#c9c9cf", '''
  <text x="118" y="352" font-family="DejaVu Serif, serif" font-size="248" font-weight="bold" fill="#1d1d1f">A</text>
  <text x="272" y="352" font-family="DejaVu Serif, serif" font-size="176" fill="#1d1d1f">a</text>
''')

# Player — a video frame with a play glyph.
icon("player", "#3a3a3c", "#000000", '''
  <rect x="72" y="118" width="368" height="276" rx="24" fill="#1d1d1f"/>
  <rect x="72" y="118" width="368" height="276" rx="24" fill="none" stroke="#ffffff" stroke-opacity="0.25" stroke-width="4"/>
  <path d="M226 190 l116 66-116 66z" fill="#ffffff"/>
''')
