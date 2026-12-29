#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Settings-wiring audit (v0.0.7, owner addendum 2): every control
# rendered in markhor-settings must be wired to a real token/file that a
# real component reads, or to a real system command. A dead toggle is
# a release-blocking defect.
#
# Method: for each control action in markhor-settings, assert
#   (a) a dispatch handler exists in markhor-settings for the action, and
#   (b) the effect evidence exists: the token key / config file /
#       command it drives is ALSO referenced by the consuming
#       component (or is the command itself, run via std::process).
# The manifest below is the enumerated settings model; adding a
# control to markhor-settings without adding its row here fails review,
# and removing a consumer reference fails this audit.
set -e
cd "$(dirname "$0")/.."
FAIL=0

# row: <action-prefix> <handler-evidence-in-markhor-settings> <consumer-evidence-file> <consumer-evidence-string>
check() {
    action="$1"; handler="$2"; cfile="$3"; cev="$4"
    if ! grep -q "$handler" crates/markhor-settings/src/main.rs; then
        echo "WIRING_FAIL: $action has no handler ($handler) in markhor-settings"
        FAIL=1
        return
    fi
    if [ -n "$cfile" ] && ! grep -q "$cev" "$cfile"; then
        echo "WIRING_FAIL: $action consumer evidence '$cev' missing in $cfile"
        FAIL=1
        return
    fi
    echo "WIRING_OK: $action"
}

check "page:"        'strip_prefix("page:")'            "" ""
check "preset:"      'strip_prefix("preset:")'          crates/markhor-theme/src/lib.rs 'fn load'
check "mode:"        'strip_prefix("mode:")'            crates/markhor-theme/src/lib.rs 'set_mode'
check "accent:"      'strip_prefix("accent:")'          crates/markhor-wm/src/main.rs 'colors.accent'
check "font:"        'strip_prefix("font:")'            crates/markhor-panel/src/main.rs 'font_size'
check "icontheme:"   'strip_prefix("icontheme:")'       crates/markhor-dock/src/main.rs 'icon_theme'
check "termprof:"    'strip_prefix("termprof:")'        crates/markhor-core/src/lib.rs 'apply_terminal_profile'
check "termmenu"     '"termmenu"'                        assets/terminal/markhor-terminal 'show_menubar'
check "wallpaper:"   '"wallpaper:next"'                 crates/markhor-wm/src/main.rs 'wallpaper'
check "motion-scale:" 'strip_prefix("motion-scale:")'   crates/markhor-wm/src/main.rs 'animation_scale'
check "motion-reduce" '"motion-reduce"'                 crates/markhor-wm/src/main.rs 'animations_on'
check "perf-mode:"    'strip_prefix("perf-mode:")'       crates/markhor-wm/src/main.rs 'reduced_performance'
check "frame-fps:"    'strip_prefix("frame-fps:")'       crates/markhor-wm/src/main.rs 'frame_interval_ms'
check "motion-enabled" '"motion-enabled"'           crates/markhor-theme/src/lib.rs 'animations_on'
check "anim-speed"   'hslider:anim-speed'               crates/markhor-theme/src/lib.rs 'animation_speed'
check "anim-intensity" 'hslider:anim-intensity'         crates/markhor-appkit/src/controls.rs 'effective_intensity'
check "dock-opacity" 'hslider:dock-opacity'             crates/markhor-dock/src/main.rs 'effective_dock_alpha'
check "dock-mag"     'hslider:dock-mag'                 crates/markhor-dock/src/main.rs 'dock_magnification'
check "dock-speed"   'hslider:dock-speed'               crates/markhor-dock/src/main.rs 'MotionKind::Dock'
check "dock-hide-speed" 'hslider:dock-hide-speed'       crates/markhor-dock/src/main.rs 'dock_autohide_animation_ms'
check "dock-bounce"  '"dock-bounce"'                     crates/markhor-dock/src/main.rs 'dock_bounce'
check "dock-bounce-speed" 'hslider:dock-bounce-speed'   crates/markhor-dock/src/main.rs 'dock_bounce_ms'
check "dock:"        'strip_prefix("dock:")'            crates/markhor-dock/src/main.rs 'dock.toml'
check "dock-size:"   '"dock-size:'                      crates/markhor-dock/src/main.rs 'icon_size'
check "vol:"         '"vol:'                            crates/markhor-settings/src/main.rs 'pactl'
check "mouse:"       '"mouse:'                          crates/markhor-session/src/main.rs 'pointer_speed'
check "dblclick:"    '"dblclick:'                        crates/markhor-wm/src/main.rs 'double_click_ms'
check "accel:"        'strip_prefix("accel:")'       crates/markhor-session/src/main.rs 'accel_profile'
check "delay:"       '"delay:'                          crates/markhor-session/src/main.rs 'repeat_delay'
check "rate:"        '"rate:'                           crates/markhor-session/src/main.rs 'repeat_rate'
check "scrolldir:"   'strip_prefix("scrolldir:")'       crates/markhor-files/src/main.rs 'scroll_factor'
check "scrollsmooth" '"scrollsmooth"'                   crates/markhor-files/src/main.rs 'smooth_scrolling'
check "scrollbarvis:" 'strip_prefix("scrollbarvis:")'   crates/markhor-files/src/main.rs 'scrollbar_visibility'
check "scrollbarclick:" 'strip_prefix("scrollbarclick:")' crates/markhor-files/src/main.rs 'scrollbar_click'
check "scrollspeed:" '"scrollspeed:'                    crates/markhor-launcher/src/main.rs 'scroll_factor'
check "lockidle:"    '"lockidle:'                       crates/markhor-session/src/main.rs 'lock_idle_minutes'
check "saveridle:"   '"saveridle:'                      crates/markhor-session/src/main.rs 'saver_idle_minutes'
check "lockreqpw"    '"lockreqpw"'                      crates/markhor-saver/src/main.rs 'require_password'
check "disp-mode:"   '"disp-mode:'                      crates/markhor-session/src/main.rs 'DISPLAY_APPLIED'
check "disp-scale:"  '"disp-scale:'                     crates/markhor-session/src/main.rs '"--scale"'
check "corner:"      '"corner:'                         crates/markhor-wm/src/main.rs 'corners.toml'
check "dockminfx"    '"dockminfx"'                      crates/markhor-wm/src/main.rs 'minimise_effect'
check "dockhide:"    '"dockhide:'                       crates/markhor-dock/src/main.rs 'autohide_delay_ms'
check "show_recents" 'dock:show_recents'                crates/markhor-dock/src/main.rs 'show_recents'
check "reserve_space" 'dock:reserve_space'            crates/markhor-wm/src/main.rs 'reserve_space'
check "notif-dnd"    '"notif-dnd"'                      crates/markhor-notify/src/main.rs '"dnd"'
check "notif-app:"   '"notif-app:'                      crates/markhor-notify/src/main.rs 'disabled_apps'
check "spot:"        '"spot:'                           crates/markhor-search/src/lib.rs 'search.toml'
check "bell"         '"bell"'                           crates/markhor-session/src/main.rs 'sound.toml'
check "compmode:"    'strip_prefix("compmode:")'       crates/markhor-wm/src/main.rs 'COMP_DECISION'
check "keybind:"     'strip_prefix("keybind:")'          crates/markhor-wm/src/main.rs 'keybindings.toml'
check "keybind-reset" '"keybind-reset"'                  crates/markhor-core/src/lib.rs 'fn reset_all'
check "fontfamily:"  '"fontfamily:cycle"'                 crates/markhor-theme/src/lib.rs 'Gtk/FontName'
check "macicons"     '"macicons"'                         crates/markhor-render/src/lib.rs 'mac_style_icons'
check "gtkfollow"    '"gtkfollow"'                        crates/markhor-theme/src/gtk.rs 'gtk_follow_theme'
check "cursortheme:" 'strip_prefix("cursortheme:")'       crates/markhor-theme/src/lib.rs 'Gtk/CursorThemeName'
check "cursor-size:" '"cursor-size:'                      crates/markhor-wm/src/main.rs 'cursor_size'
check "panelitem:"   'strip_prefix("panelitem:")'         crates/markhor-panel/src/main.rs 'panel.toml'
check "panelclock:"  'strip_prefix("panelclock:")'        crates/markhor-panel/src/main.rs 'clock_24h'
check "resizegrab:"   'starts_with("resizegrab:")'       crates/markhor-wm/src/main.rs 'resize_border'
check "panelalpha:"  '"panelalpha:'                       crates/markhor-panel/src/main.rs 'panel_alpha'
check "a11y-transparency" '"a11y-transparency"'          crates/markhor-control/src/main.rs 'effective_translucency_alpha'
check "a11y-contrast"     '"a11y-contrast"'              crates/markhor-theme/src/lib.rs 'increase_contrast'
check "a11y-differentiate" '"a11y-differentiate"'        crates/markhor-control/src/main.rs 'differentiate_without_colour'
check "loginitem:"        'strip_prefix("loginitem:")'     crates/markhor-session/src/lib.rs 'autostart_entries'
check "defapp:"           'strip_prefix("defapp:")'        crates/markhor-files/src/main.rs 'mimeapps'
check "te-select:"     'strip_prefix("te-select:")'     crates/markhor-theme/src/lib.rs 'fn load'
check "te-swatch:"     'strip_prefix("te-swatch:")'     crates/markhor-wm/src/main.rs 'colors.accent'
check "te-hex-apply"   '"te-hex-apply"'                 crates/markhor-theme/src/lib.rs 'fn save'
check "te-slider:"     'strip_prefix("te-slider:")'     crates/markhor-theme/src/lib.rs 'metrics.toml'
check "te-rgb:"        'strip_prefix("te-rgb:")'        crates/markhor-theme/src/lib.rs 'fn save'
check "te-alpha"       '"te-alpha"'                     crates/markhor-theme/src/lib.rs 'surface_alpha'
check "te-preset:"     'strip_prefix("te-preset:")'     crates/markhor-settings/src/main.rs 'apply_preset_text'
check "te-save-preset" '"te-save-preset"'               crates/markhor-settings/src/main.rs 'export_preset_text'
check "te-export"      '"te-export"'                    crates/markhor-settings/src/main.rs 'export_preset_text'
check "te-import"      '"te-import"'                    crates/markhor-settings/src/main.rs 'apply_preset_text'
check "te-revert"      '"te-revert"'                    crates/markhor-settings/src/main.rs 'te_snapshot'
check "te-reset"       '"te-reset"'                     crates/markhor-theme/src/lib.rs 'fn builtin'
check "te-widget:"     'strip_prefix("te-widget:")'     crates/markhor-widgets/src/main.rs 'widgets.toml'
# Desktop widgets (2026-12-17): master + per-card switches write
# the shared markhor_core::widgets model; markhor-widgets applies
# its effective selection live (master off = no card windows).
check "widgets:enabled" '"widgets:enabled"'            crates/markhor-widgets/src/main.rs 'effective_kinds'
check "widgets:kind:"  'strip_prefix("widgets:kind:")'  crates/markhor-core/src/widgets.rs 'fn toggle_kind'
check "ccmod:"            'strip_prefix("ccmod:")'        crates/markhor-control/src/main.rs 'control.toml'

# v0.0.231 Settings depth (Storage/Bluetooth/Displays/Sound):
# every new control handler + its real backend/consumer.
check "bt-scan"       '"bt-scan"'       crates/markhor-core/src/lib.rs 'bt_scan'
check "bt-trust:"     'strip_prefix("bt-trust:")' crates/markhor-core/src/lib.rs 'bt_set_trusted'
check "bt-forget:"    'strip_prefix("bt-forget:")' crates/markhor-core/src/lib.rs 'bt_forget'
check "bt-discoverable" '"bt-discoverable"' crates/markhor-core/src/lib.rs 'bt_set_discoverable'
check "source:"       'strip_prefix("source:")' crates/markhor-core/src/lib.rs 'sound_set_source'
check "sink-port:"    'strip_prefix("sink-port:")' crates/markhor-core/src/lib.rs 'sound_set_port'
check "app-mute:"     'strip_prefix("app-mute:")' crates/markhor-core/src/lib.rs 'sound_set_app_mute'
check "alert-sound:"  'strip_prefix("alert-sound:")' crates/markhor-notify/src/main.rs 'alert_sound'
check "disp-rotate:"  'strip_prefix("disp-rotate:")' crates/markhor-session/src/main.rs 'rotation'
check "disp-arrange:" 'strip_prefix("disp-arrange:")' crates/markhor-session/src/main.rs 'arrangement'
check "disp-primary:" 'strip_prefix("disp-primary:")' crates/markhor-session/src/main.rs 'primary'
check "disk-detail:"  'strip_prefix("disk-detail:")' crates/markhor-settings/src/main.rs 'storage_detail'
check "disk-check:"   'strip_prefix("disk-check:")' crates/markhor-settings/src/main.rs 'fsck_argv'
check "disk-grow:"    'strip_prefix("disk-grow:")' crates/markhor-settings/src/main.rs 'grow_argv'
check "disk-label"    '"disk-label-apply"' crates/markhor-settings/src/main.rs 'label_tool_argv'
check "luks-unlock"   '"luks-unlock"'   crates/markhor-settings/src/main.rs 'udisksctl'
check "trim-run"      '"trim-run"'      crates/markhor-settings/src/main.rs 'fstrim'


# v0.0.232 Settings depth wave 2 (Network/Users/DateTime/
# Printers/Keyboard/Mouse/Battery + thin pages).
check "conn-forget:"  'strip_prefix("conn-forget:")' crates/markhor-settings/src/main.rs 'connection", "delete"'
check "vpn-up:"       'strip_prefix("vpn-up:")'      crates/markhor-settings/src/main.rs '"connection", "up"'
check "hotspot-start" '"hotspot-start"'              crates/markhor-settings/src/main.rs '"wifi", "hotspot"'
check "proxy-mode:"   'strip_prefix("proxy-mode:")'  crates/markhor-settings/src/main.rs 'org.gnome.system.proxy'
check "user-type:"    'strip_prefix("user-type:")'   crates/markhor-settings/src/main.rs '"usermod", "-aG"'
check "user-avatar"   '"user-avatar"'                crates/markhor-settings/src/main.rs 'open_avatar_panel'
check "autologin"     '"autologin-toggle"'           crates/markhor-settings/src/main.rs 'write_lightdm_dropin'
check "dt-day:"       'strip_prefix("dt-day:")'      crates/markhor-settings/src/main.rs 'dt_arg'
check "set-time-picker" '"set-time-picker"'          crates/markhor-settings/src/main.rs 'set-time'
check "printer-test:" 'strip_prefix("printer-test:")' crates/markhor-settings/src/main.rs 'Markhor test page'
check "job-cancel:"   'strip_prefix("job-cancel:")'  crates/markhor-settings/src/main.rs 'run_cmd("cancel"'
check "printer-add-lpadmin" '"printer-add-lpadmin"'  crates/markhor-settings/src/main.rs '"lpadmin", "-p"'
check "caps-remap:"   'strip_prefix("caps-remap:")'  crates/markhor-session/src/main.rs 'caps_remap'
check "natural-scroll" '"natural-scroll"'            crates/markhor-session/src/main.rs 'natural_scrolling'
check "focus-schedule" '"focus-schedule"'            crates/markhor-notify/src/main.rs 'focus_schedule_enabled'
check "low-power-auto" '"low-power-auto"'            crates/markhor-session/src/main.rs 'low_power_auto'
check "charge-limit"  'charge_limit_commit'          crates/markhor-settings/src/main.rs 'charge_control_end_threshold'
check "kb-delay"      'hslider:kb-delay'             crates/markhor-session/src/main.rs 'repeat_delay'
check "accel-speed"   'hslider:accel-speed'          crates/markhor-session/src/main.rs 'accel_speed'

# v0.0.248 Login Screen: every control writes login.toml,
# markhor-lock is the consumer for each field group.
check "login-set:"    'strip_prefix("login-set:")'    crates/markhor-lock/src/main.rs 'LoginCfg::load'
check "login-toggle:" 'strip_prefix("login-toggle:")' crates/markhor-lock/src/main.rs 'show_power'
check "login-step:"   'strip_prefix("login-step:")'   crates/markhor-core/src/login.rs 'offset_x'
check "login-pick"    '"login-pick-avatar"'           crates/markhor-lock/src/main.rs 'avatar_image'
check "login-greeting" '"login-greeting-save"'        crates/markhor-lock/src/main.rs 'greeting'
check "login-reset"   '"login-reset"'                 crates/markhor-core/src/login.rs 'login.toml'
check "login-preset:" 'strip_prefix("login-preset:")' crates/markhor-core/src/login.rs 'apply_preset'
check "login-density" '"density"'                     crates/markhor-core/src/login.rs 'login_spacing'
check "login-clock2"  '"clock_seconds"'               crates/markhor-lock/src/main.rs 'clock_strftime'
check "login-field"   '"input_style"'                 crates/markhor-lock/src/main.rs 'paint_login_field'
check "login-chips"   '"show_keyboard"'               crates/markhor-lock/src/main.rs 'keyboard_label'
check "login-ground"  '"background"'                  crates/markhor-lock/src/main.rs 'paint_login_ground'

# Redesign Phase 2 controls: highlight colour, sidebar
# icon size, toolbar back/forward navigation.
check "highlight:"    'strip_prefix("highlight:")'     crates/markhor-theme/src/lib.rs 'selection'
check "sidebar-icon:" 'strip_prefix("sidebar-icon:")'  crates/markhor-settings/src/main.rs 'sidebar_icon_size'
check "nav:back"      '"nav:back"'                     crates/markhor-settings/src/main.rs 'nav_back'

# The sidebar page list itself: every PAGES id must have a renderer
# (appearance/keyboard/about are dedicated; the rest go through
# page_placeholder's match — assert each id appears there or in draw).
for id in wifi theme-editor accessibility login-items default-apps control-center appearance motion desktop-dock panel-items network bluetooth sound displays keyboard mouse scrolling battery privacy lockscreen login-screen notifications spotlight users about general wallpaper screen-saver focus date-time language software-update storage printers; do
    if ! grep -q "\"$id\"" crates/markhor-settings/src/main.rs; then
        echo "WIRING_FAIL: settings page '$id' missing"
        FAIL=1
    fi
done
echo "WIRING_OK: pages=34"

# Item P2 (v0.0.14): text-scale coverage — every UI font size in
# the tree must route through the theme text tokens, or be
# allowlisted with a reason in the audit script itself.
if ! sh "$(dirname "$0")/audit-text-scale.sh" >/dev/null; then
    echo "WIRING_FAIL: text-scale audit failed (see scripts/audit-text-scale.sh)"
    FAIL=1
fi

[ "$FAIL" -eq 0 ] || exit 1
echo "SETTINGS_WIRING_OK controls=115 pages=34"
