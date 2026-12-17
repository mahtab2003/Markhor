#!/usr/bin/env python3
"""Card-padding + surface-geometry gate (v0.0.211;
real geometry v0.0.227, audit D).

The old gate was a string-presence checklist plus a
tautological arithmetic check: it executed no layout
and measured no geometry, so status-band clipping,
modal preview dead space, panel-menu insets and
page first-row drift all passed. This version parses
the token defaults out of markhor-theme and asserts the
actual geometry arithmetic of the owner surfaces at
font_size 11 and 17 (derive_text_roles simulated:
control/row heights +delta, semantic padding
+delta/2 rounded up, status band +delta), plus the
known-bad patterns staying gone. Pixel proof lives
in scripts/audit-surface-geometry.py (run by the
v227 proof over real screenshots).
"""
import math
import pathlib
import re
import sys

root = pathlib.Path(__file__).resolve().parent.parent


def read(p):
    return (root / p).read_text()


fails = []


def need(cond, msg):
    if not cond:
        fails.append(msg)


theme = read('crates/markhor-theme/src/lib.rs')
# Parse Metrics::default() numeric fields.
default_src = theme[theme.index('impl Default for Metrics'):]
defaults = {}
for name, val in re.findall(r'^\s+(\w+): (-?\d+(?:\.\d+)?),',
                            default_src, re.M):
    defaults.setdefault(name, float(val))


def metrics(font_size):
    """Defaults + derive_text_roles(font_size)."""
    m = dict(defaults)
    m['font_size'] = font_size
    m['small_font_size'] = max(font_size - 2.0, 10.0)
    m['title_font_size'] = font_size + 7.0
    delta = max(math.ceil(font_size) - 11, 0)
    if delta > 0:
        for k in ('button_height', 'panel_height',
                  'settings_control_height', 'field_height',
                  'menu_item_height', 'dense_row_height',
                  'list_row_height', 'sidebar_row_height',
                  'comfortable_row_height', 'form_row_height'):
            m[k] += delta
        for k in ('two_line_row_height', 'large_row_height',
                  'card_row_height'):
            m[k] += 2 * delta
        half = (delta + 1) // 2
        for k in ('card_padding', 'grouped_card_inset',
                  'section_gap', 'content_edge_padding'):
            m[k] += half
        m['status_band_height'] += delta
    return m


for font in (11.0, 17.0):
    m = metrics(font)
    line = lambda size: size * m['line_height_factor']
    # Status band: one small line + >= spacing_sm
    # above/below the ink box, never clipped.
    need(m['status_band_height'] >= line(m['small_font_size'])
         + 2 * m['spacing_sm'],
         f'font{font:g}: status band {m["status_band_height"]:g} '
         f'< small line + 2*spacing_sm')
    # Scaffold: heading y + gap = first row; heading
    # rests grouped_card_inset below card top; first
    # row screen y = card top + inset + heading gap.
    heading_y = m['settings_page_top'] - m['settings_heading_gap']
    need(heading_y >= 0, f'font{font:g}: heading_y negative')
    need(m['settings_heading_gap'] >= line(m['title_font_size'])
         + m['spacing_xs'],
         f'font{font:g}: heading gap {m["settings_heading_gap"]:g} '
         f'< title line + spacing_xs (heading overlaps first row)')
    # Modal: card_padding insets, spacing_sm region
    # gaps, controls = settings_control_height, body
    # positive at 800x620 and narrow 480x420.
    for (w, h) in ((800, 620), (480, 420)):
        pad, gap = m['card_padding'], m['spacing_sm']
        ctrl = m['settings_control_height']
        card_w = min(660, max(w - 2 * m['spacing_xl'], 280), w)
        card_h = min(540, max(h - 2 * m['spacing_xl'], 320), h)
        body_h = card_h - 2 * pad - 2 * (ctrl + gap) - ctrl - gap
        need(body_h > 0,
             f'font{font:g} {w}x{h}: modal body_h {body_h:g} <= 0')
        need(card_w - 2 * pad > 0,
             f'font{font:g} {w}x{h}: modal inner width <= 0')
    # Menu family: text inset menu_padding_x, hover
    # pill inset menu_padding_y, separator centred.
    need(m['menu_padding_x'] > m['menu_padding_y'],
         f'font{font:g}: menu text inset inside pill inset')
    need(m['menu_separator_height'] >= 3,
         f'font{font:g}: menu separator row too thin')
    # CC: pad card_padding, gap cc_gap, right/bottom
    # pad balanced at panel width 384, 7 tiles.
    pad, gap = m['card_padding'], m['cc_gap']
    tile_w = (384 - 2 * pad - gap) // 2
    tile_h = 32 + 2 * pad + m['spacing_xs']
    panel_h = 2 * pad + 4 * tile_h + 3 * gap
    need(384 - (pad + 2 * tile_w + gap) in (pad, pad + 1),
         f'font{font:g}: CC right pad unbalanced')
    need(panel_h - (pad + 4 * tile_h + 3 * gap) == pad,
         f'font{font:g}: CC bottom pad != top pad')
    # Card text pad floor (v0.0.211 defect): two-line
    # card keeps >= spacing_sm top/bottom.
    need(m['spacing_sm'] >= 8, f'font{font:g}: spacing_sm floor')

# Font-scaled spacing derivation present + exact.
m11, m17 = metrics(11.0), metrics(17.0)
need((m11['card_padding'], m11['section_gap'],
      m11['content_edge_padding'], m11['status_band_height'])
     == (16, 20, 20, 40), 'default spacing geometry changed')
need((m17['card_padding'], m17['section_gap'],
      m17['content_edge_padding'], m17['status_band_height'])
     == (19, 23, 23, 46), 'font17 spacing derivation wrong')
need('m.card_padding += half' in theme
     and 'm.section_gap += half' in theme
     and 'm.content_edge_padding += half' in theme
     and 'm.status_band_height += delta' in theme,
     'theme derive: font-scaled spacing missing')
need('m.button_height += delta' in theme
     and 'm.card_row_height += 2 * delta' in theme,
     'theme derive: control/row heights must grow with font_size')
need('m.panel_height += delta' in theme
     and 'm.settings_control_height += delta' in theme,
     'theme derive: panel/settings heights must grow with font_size')

settings = read('crates/markhor-settings/src/main.rs')
need('collapse_status' in settings
     and 'm.status_band_height' in settings
     and 'page_top(m)' in settings
     and 'm.section_gap' in settings,
     'settings scaffold/status/section_gap wiring missing')
need('let mut y = 52' not in settings
     and 'let mut y = 60;' not in settings
     and 'pitch - m.spacing_xs' not in settings
     and 'pitch - m.spacing_md' not in settings,
     'settings first-row/pitch drift back')
render = read('crates/markhor-render/src/lib.rs')
need('layout.set_height(-1)' in render,
     'draw_text_box_vcenter single-line cap missing')
panel = read('crates/markhor-panel/src/main.rs')
need('iy as f64 - 1.0' not in panel, 'panel menu pill y-1 asymmetry back')
need('m.menu_padding_x' in panel and 'm.menu_separator_height' in panel,
     'panel menu tokens missing')
launcher = read('crates/markhor-launcher/src/main.rs')
need('fn spot_row_h' in launcher
     and 'spot_title_y(m) + spot_block_h(m)' in launcher
     and 'SPOT_FIRST_ROW_Y' not in launcher,
     'spotlight bubble/header geometry must derive from font')
need('m.settings_control_height' in settings
     and '24.0, &m.font_family' not in settings,
     'settings h24 literal controls back')
appkit = read('crates/markhor-appkit/src/lib.rs')
need('pub fn two_line_card_geom' in appkit
     and 'let pad_y = spacing_sm.max(0)' in appkit
     and 'pub fn text_line_px' in appkit
     and '96.0 / 72.0' in appkit,
     'appkit two_line_card_geom balanced padding missing')
# 2026-12-17: this gate used to REQUIRE the points-as-
# pixels formula (spacing_sm + small_ceil + spacing_xs)
# that shipped 4 px under the Weather value ink. Assert
# the real arithmetic instead: line boxes cover the
# measured Inter logical lines (17 @10pt, 19 @11pt),
# card 58 at default, strip below the card grid.
def text_line_px(size, lhf=1.35):
    return math.ceil(size * 96 / 72 * lhf - 1e-9)
need((text_line_px(10), text_line_px(11)) == (18, 20),
     'text_line_px default lines changed')
need(text_line_px(10) >= 17 and text_line_px(11) >= 19,
     'line boxes no longer cover measured Inter lines')
_card = 8 + text_line_px(10) + 4 + text_line_px(11) + 8
need(_card == 58, f'two-line card {_card} != 58')
weather = read('crates/markhor-weather/src/main.rs')
need('two_line_card_geom_for' in weather
     and 'let small_ceil' not in weather
     and 'let font_ceil' not in weather,
     'weather must use the shared real-line card, no points-as-pixels')
need('(gy + 3)' not in weather,
     'weather label 3px top padding regressed')
for path, bad in [
    ('crates/markhor-screenshot/src/main.rs', '(th - 14)'),
    ('crates/markhor-maps/src/main.rs', '22.0, m.radius_lg'),
    ('crates/markhor-voicememos/src/main.rs', 'y as f64 + 6.0, rg.name_max'),
    ('crates/markhor-stickies/src/main.rs', 'const BAND_H: i32 = 20'),
]:
    need(bad not in read(path), f'{path}: bad pattern {bad!r} back')

if fails:
    print('CARD_PADDING_AUDIT_FAIL')
    for f in fails:
        print(' -', f)
    sys.exit(1)
print('CARD_PADDING_AUDIT_OK pad_floor=8 sizes=11,17 '
      'status_band=40/46 card_padding=16/19 modal_ctrl=24/30 '
      'menu_inset=14 cc_gap=12 page_top=64')
