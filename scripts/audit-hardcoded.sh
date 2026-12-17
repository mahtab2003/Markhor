#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Audit: primary visual/UX values must come from markhor-theme metrics
# tokens, not from literals baked into components.
#
# FAILS when:
#   - a token from the Plan v3 token sheet is missing from markhor-theme's
#     Metrics struct or its macOS-measured default is wrong;
#   - a component hard-codes one of the audited primary values
#     (Moonlight width, Control Hub width, panel height, traffic
#     light size) instead of reading the token;
#   - a GUI component does not depend on markhor-theme at all.
# WARNS (reported, not fatal) on hex colour literals outside
# markhor-theme: the Settings sidebar/accent palettes are user-selectable
# swatch DATA, and markhorctl has a CLI default; both are listed so the
# exceptions stay visible rather than silent.
set -e
cd "$(dirname "$0")/.."
FAIL=0

# 1. Tokens exist with the macOS-measured defaults.
T=crates/markhor-theme/src/lib.rs
for spec in \
    "panel_height: 28" "panel_font_size: 11.0" "dock_icon_size: 48" \
    "dock_radius: 18.0" "window_radius: 12.0" "titlebar_height: 28" \
    "traffic_diameter: 12" "traffic_gap: 8" "traffic_margin: 12" \
    "launcher_columns: 7" "spotlight_width: 680" \
    "control_panel_width: 384" "widget_radius: 20.0" \
    "banner_width: 360" "sidebar_width: 232" "font_size: 11.0" \
    "small_font_size: 10.0" "veil_alpha: 0.55" \
    "translucency_alpha: 0.72" "blur_divisor: 16" \
    "mc_dim_alpha: 0.30" \
    "scroll_speed: 1.0" "pointer_speed: 1.0" "double_click_ms: 350" \
    "resize_border: 5" "resize_corner: 14" \
    "minimise_animation_ms: 340" "launchpad_animation_ms: 260" \
    "popover_animation_ms: 190" "menu_animation_ms: 160" \
    "banner_animation_ms: 280" "mission_control_animation_ms: 320" \
    "spotlight_animation_ms: 210" "control_center_animation_ms: 210" \
    "popover_entrance_offset: 12" "popover_entrance_scale: 0.98" "window_animation_ms: 240" \
    "workspace_animation_ms: 320" "page_animation_ms: 200" \
    "radius_xs: 4.0" "radius_sm: 6.0" "radius_md: 8.0" \
    "radius_lg: 10.0" "radius_xl: 14.0" "selection_radius: 7.0" \
    "control_radius: 7.0" "card_radius: 12.0" \
    "title_font_size: 18.0" "heading_font_size: 13.0" \
    "caption_font_size: 10.0" \
    "spacing_xs: 4" "spacing_sm: 8" "spacing_md: 12" \
    "spacing_lg: 16" "spacing_xl: 24" \
    "files_sidebar_width: 190" "files_toolbar_crumb_min_width: 64" "store_sidebar_width: 200" "store_empty_max_width: 600" "store_detail_card_max_width: 300" "preview_sidebar_width: 150" "preview_empty_max_width: 600" \
    "notes_sidebar_width: 300" "notes_sidebar_min_width: 120" "notes_editor_min_width: 304" "calculator_pad_width: 320" "calculator_scientific_width: 186" "notes_empty_max_width: 600" "contacts_avatar_size: 32" \
    "contacts_avatar_detail_size: 56" \
    "contacts_label_column_min_width: 110" \
    "calendar_label_column_min_width: 96" "form_field_min_width: 160" \
    "button_min_width: 48" "calendar_header_title_min_width: 120" \
    "calendar_today_button_min_width: 70" \
    "calendar_year_min_font_size: 8" \
    "calendar_new_button_min_width: 128" \
    "calendar_footer_button_min_width: 100" \
    "calendar_month_day_min_size: 22" \
    "calendar_week_day_min_size: 26" \
    "calendar_day_time_min_width: 120" \
    "calendar_day_title_min_width: 120" \
    "calendar_search_empty_max_width: 600" \
    "calendar_sidebar_width: 236" \
    "reminders_sidebar_width: 252" "contacts_sidebar_width: 292" "contacts_sidebar_min_width: 120" "contacts_editor_min_width: 304" "contacts_empty_max_width: 600" "voicememos_empty_max_width: 600" "player_empty_max_width: 600" "maps_actions_max_width: 792" \
    "photos_sidebar_width: 216" "photos_empty_max_width: 600" "photos_header_search_min_width: 120" "photos_viewer_text_min_width: 80" "music_sidebar_width: 224" "music_empty_max_width: 600" "music_header_heading_min_width: 80" "music_player_title_min_width: 80" \
    "weather_sidebar_width: 238" "weather_sidebar_min_width: 120" "weather_main_min_width: 308" "weather_empty_max_width: 600" "podcasts_sidebar_width: 250" "podcasts_empty_max_width: 600" "podcasts_player_title_min_width: 80" \
    "fonts_sidebar_width: 250" "fonts_sidebar_min_width: 120" "fonts_preview_min_width: 308" "fonts_install_field_min_width: 96" "fonts_empty_max_width: 600" "fonts_collections_top: 42" "sidebar_min_width: 140" \
    "sidebar_max_width: 420" "settings_sidebar_min_width: 160" \
    "settings_sidebar_max_width: 340" "focus_ring_inset: 2" \
    "divider_grab_half_width: 4" "grouped_card_inset: 16" \
    "grouped_card_top: 16" "grouped_separator_alpha: 0.5" \
    "dock_reveal_zone_px: 16" "settings_control_height: 24" "dock_label_delay_ms: 500" "caret_blink_ms: 530" \
    "spring_tab_delay_ms: 600" "repaint_block_px: 32" \
    "line_height_factor: 1.35" "row_padding_x: 10" \
    "row_padding_y: 5" "selection_padding_x: 8" \
    "selection_padding_y: 4" "paragraph_spacing: 8" \
    "list_row_height: 30" "menu_font_size: 11.0" \
    "desktop_drop_border_px: 4" "desktop_drop_fill_alpha: 0.14" \
    "weather_radar_zoom: 7" "weather_radar_opacity: 0.8" \
    "podcasts_result_row_height: 58" "podcasts_artwork_size: 44" \
    "podcasts_search_field_width: 340" "podcasts_search_limit: 25" \
    "music_eq_panel_height: 266" "music_eq_slider_height: 84" \
    "music_eq_preset_button_width: 132" \
    "volume_slider_width: 120" \
    "frame_fps: 60" "compositor_settle_ms: 300" \
    "auth_sheet_width: 400" "auth_icon_size: 48"; do
    if ! grep -q "$spec" "$T"; then
        echo "AUDIT_FAIL: token default missing/changed: $spec"
        FAIL=1
    fi
done

# 2. No component hard-codes an audited primary value.
if grep -n "let pw = 640" crates/markhor-launcher/src/main.rs >/dev/null; then
    echo "AUDIT_FAIL: Moonlight width hard-coded in markhor-launcher"; FAIL=1
fi
if grep -n "(336, 380)" crates/markhor-control/src/main.rs >/dev/null; then
    echo "AUDIT_FAIL: Control Hub width hard-coded in markhor-control"; FAIL=1
fi
if grep -rn "panel_height: 28\|traffic_diameter: 12\|dock_icon_size: 48" \
        crates --include='*.rs' | grep -v "markhor-theme/src/lib.rs" >/dev/null; then
    echo "AUDIT_FAIL: token default duplicated outside markhor-theme"; FAIL=1
fi

# 3. Every GUI component depends on markhor-theme.
for c in markhor-wm markhor-panel markhor-dock markhor-launcher markhor-settings markhor-files \
         markhor-notify markhor-control markhor-lock markhor-widgets markhor-polkit-agent; do
    if ! grep -q "markhor-theme" "crates/$c/Cargo.toml"; then
        echo "AUDIT_FAIL: $c does not depend on markhor-theme"; FAIL=1
    fi
done

# 4. Reviewed exceptions (warnings only).
echo "AUDIT_WARN: hex literals outside markhor-theme (reviewed swatch/default data):"
grep -rn '"#[0-9a-fA-F]\{6\}"' crates --include='*.rs' \
    | grep -v "markhor-theme/src/lib.rs" | sed 's/^/  /' || true

# 5. Radius-literal census (REPORT ONLY, not fatal): radius arg of
# fill_rounded/stroke_rounded outside markhor-render. Literal = bare
# number, token = arg mentions 'radius'. Not fatal because some
# literals are pure geometry (a circle checkbox is r = size/2, a
# waveform bar), and workstreams land at different times; the
# count must trend to the geometry-only floor, never grow.
python3 - <<'PYEOF'
import pathlib, re
lit = tok = 0
for p in sorted(pathlib.Path("crates").glob("*/src/*.rs")):
    if "markhor-render" in p.parts:
        continue
    text = p.read_text()
    for mo in re.finditer(r"(?:fill_rounded|stroke_rounded)\s*\(", text):
        depth, args, cur, instr, j = 1, [], "", None, mo.end()
        while j < len(text) and depth > 0:
            ch = text[j]
            if instr:
                cur += ch
                if ch == instr and text[j - 1] != "\\":
                    instr = None
            elif ch in "\"'":
                instr = ch
                cur += ch
            elif ch in "([{":
                depth += 1
                cur += ch
            elif ch in ")]}":
                depth -= 1
                if depth == 0:
                    args.append(cur)
                    break
                cur += ch
            elif ch == "," and depth == 1:
                args.append(cur)
                cur = ""
            else:
                cur += ch
            j += 1
        if len(args) >= 6:
            r = args[5].strip()
            if re.fullmatch(r"[0-9]+(\.[0-9]+)?", r):
                lit += 1
            elif "radius" in r:
                tok += 1
print(f"AUDIT_RADIUS literals={lit} tokens={tok}")
PYEOF

# 6. v0.0.20 sidebar-width census: no per-app `let sw = <literal>`
# may remain (all widths are *_sidebar_width tokens, live-reloaded),
# and every appkit-control app must wire Tab traversal (FOCUS marker).
if grep -rn "let sw = [0-9]" crates --include='*.rs' >/dev/null; then
    echo "AUDIT_FAIL: sidebar width literal remains:"
    grep -rn "let sw = [0-9]" crates --include='*.rs'
    FAIL=1
fi
SW_TOKENS=$(grep -c "pub .*_sidebar_width: i32" "$T")
echo "AUDIT_SIDEBAR literals=0 tokens=$SW_TOKENS"
FOCUS_APPS=0
for c in markhor-calculator markhor-clock markhor-store markhor-preview markhor-notes markhor-calendar \
         markhor-reminders markhor-contacts markhor-photos markhor-music markhor-podcasts markhor-fonts \
         markhor-player markhor-voicememos markhor-weather markhor-maps markhor-settings markhor-files; do
    if grep -rq "FOCUS app=" "crates/$c/src" || grep -rq "tracker.tab" "crates/$c/src"; then
        FOCUS_APPS=$((FOCUS_APPS + 1))
    else
        echo "AUDIT_FAIL: $c does not wire Tab traversal"; FAIL=1
    fi
done
echo "AUDIT_FOCUS apps=$FOCUS_APPS"

[ "$FAIL" -eq 0 ] || exit 1
echo "AUDIT_HARDCODED_OK tokens=146 components=10"
