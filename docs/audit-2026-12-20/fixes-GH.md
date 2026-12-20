# Settings fixes G+H+D-settings — 2026-12-20

76 rows: {'fixed': 56, 'dependency': 7, 'partial': 13}. Crate: `crates/markhor-settings` only. No commit. No destructive/privileged action run.

## Critical
- Storage (S14-269): ancestry-aware protection + execute-time fresh guards; format only unmounted unprotected partitions with no open children, power-off removable only, system unmount/LUKS lock refused. Unit fixtures cover LUKS/LVM root, EFI, fstab home, swap, mounted/unmounted USB.
- Proxy (S14-101): credentials redacted at snapshot source. Apt: refresh+list async, failure never 'up to date', packages listed. Scaling reciprocal with Keep/Revert. Autologin off explicit in main LightDM config. Notify clear via daemon IPC. Timezone modal no per-zone spawns. Storage fast first paint. Shortcut conflict swap sheet.

## Font 20
Systematic: window grows with text size, dynamic sidebar/status, measured buttons/steppers, flow/stack rows, wider sliders, TE 1-col colours, login/users/printers/keyboard reflow. Screenshots (Xvfb :97, font20, demo home): `shots-GH-fixes/` — sampled visually General/Motion/Storage/Network/Users/Login/Update/About/Appearance/TE/Dock/Mouse/Sound/Bluetooth/Control Hub/Saver. Not every scrolled tail individually proven; no QEMU 2-core/4GB or hardware proof.

## Dependencies
- B: menu/surface opacity compositor-off. C: xinput packaging. WM/appkit: live cursor, portal colour slab, a11y consumers, other apps' QWERTY decode. Assets: Highlands variants. Session: XDG_CONFIG_DIRS/add login item. Consumers: Minder folders, $BROWSER, saver/widgets/Clock 12/24, Markpad scrolling. i18n: UI localisation/region.

## Tests
`CARGO_BUILD_JOBS=1 cargo test -p markhor-settings` 35 passed. Apt network refresh not run live; parsers/guards unit-tested. Confirm is an in-page card, not modal overlay. Unmounted unprotected internal partitions still offer Format (Disk Utility behaviour) behind confirm+fresh guard.

## Rows

- S14-001 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-003 [fixed] /etc/timezone then localtime symlink, no timedatectl in painter; General shot shows UTC
- S14-005 [fixed] General Login Items row with live count
- S14-006 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-008 [dependency] grey slab is markhor-portal colour sheet compositor-off (portal/appkit owner); Settings invocation correct, hex validated
- S14-009 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-019 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/; Theme Editor colour grid 1-col when hex+label do not fit, measured columns
- S14-024 [dependency] B: surface opacity compositor-off/RDP panel; Settings token correct
- S14-029 [fixed] TE dock_icon_size also writes dock.toml icon_size so slider wins
- S14-037 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-038 [partial] Highlands has no shipped Light/Dark/HC art (asset/theme dependency); UI no longer pretends, user can choose dark picture
- S14-044 [fixed] switch only for real pair; Choose/Change/Remove Dark Picture sets dark_file+pairing; Aurora pair works
- S14-049 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-054 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-059 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-064 [fixed] Reduced description truthful: 30fps cap, durations as set, Reduce Motion for instant (no opaque/no-shadow claim)
- S14-065 [fixed] page states Auto/Reduced RDP/no-compositor 30fps cap, Full lifts it
- S14-070 [partial] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/; Dock position honestly Bottom only for now (dock crate has no left/right)
- S14-084 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-089 [partial] B compositor-off opacity; Settings adds Use Theme sentinel + honest note
- S14-090 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-095 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-099 [fixed] parse_ip_brief strips @if3; unit test
- S14-101 [fixed] userinfo/query redacted at snapshot source; proxy host rejects @/scheme; Apply sets manual mode; unit test
- S14-103 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-110 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-118 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-120 [fixed] reciprocal UI%<->xrandr token, 100% always --scale 1, exit status, 15s Keep/Revert, save on Keep; unit test. Old 1.5 token now reads ~67% (its real effect)
- S14-126 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-128 [fixed] capture conflict sheet naming both actions, swap on confirm, pre-existing dupes listed
- S14-134 [partial] Settings: all fields/search/panel/Tab/Enter via server Keymap (AZERTY/AltGr/dead/Latin-1/Unicode); other ~20 apps shared dependency
- S14-135 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-139 [dependency] WM/appkit live cursor re-dress; Settings status now honest (new windows)
- S14-140 [dependency] WM/appkit; honest status
- S14-141 [dependency] C packaging xinput
- S14-142 [partial] collect no longer breaks before tapping, trackpad found; xinput packaging C
- S14-143 [partial] profile only if libinput prop present, current from device; xinput C
- S14-145 [fixed] no-trackpad/no-profile stated plainly
- S14-152 [partial] Settings scope stated honestly (step scrolling); Markpad wheel factor/scrollbars dependency
- S14-159 [fixed] collapse_line; unit test; privacy shot
- S14-161 [fixed] daemon IPC clear-history first, file only if daemon absent
- S14-165 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-171 [dependency] WM/appkit; honest status
- S14-173 [dependency] shell/app consumers: Differentiate/Transparency scope, cursor live (WM/appkit)
- S14-179 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-192 [fixed] real downscale blur, layout chip, cache key wallpaper/.face/font; sample time kept as preview convention
- S14-205 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-212 [fixed] main lightdm.conf (wins over drop-ins), explicit empty autologin-user/session off, markhor session on; unit test, never run privileged
- S14-216 [partial] polkit agents shown managed/always-on, no dead switch, dispatch guard; XDG_CONFIG_DIRS/add-item session dependency
- S14-228 [partial] system defaults shown, text category expanded, only declared mimes claimed, Minder/$BROWSER noted (consumers dependency)
- S14-231 [fixed] lpstat -r: absent vs installed-not-running vs running
- S14-237 [fixed] queue unavailable without running service
- S14-238 [fixed] Now re-read per second (cached 1s)
- S14-239 [fixed] zone.tab labels, no 484 date spawns, one cached preview, file timezone
- S14-243 [partial] labelled Menu-bar clock format + lock note; saver/widgets/Clock consumers dependency
- S14-245 [fixed] C/POSIX deduped, encodings collapsed, friendly names, generated-only stated
- S14-246 [partial] honest: apps follow at next login, Markhor UI English, no separate region (i18n dependency)
- S14-249 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S14-250 [fixed] async unprivileged apt refresh into ~/.cache/markhor/apt then list
- S14-251 [fixed] all upgradable packages listed name old->new
- S14-254 [fixed] refresh failure = state unknown/offline error, never up to date
- S14-255 [fixed] any apt nonzero = failure; checked flag only on success
- S14-256 [fixed] fast lsblk snapshot first, du/SMART second, measuring note
- S14-258 [fixed] udisks-gated mount/unmount/eject; swap/LUKS/LVM/RAID excluded from Mount
- S14-259 [partial] real table type/partition count/protection listed, honest no create/move (no fdisk fob-off as button)
- S14-265 [fixed] systemctl word parsed on nonzero; masked/not-found/no-systemd/fstrim-absent distinct
- S14-266 [fixed] native XDG trash empty when gio absent, guarded paths
- S14-269 [fixed] CRITICAL: ancestry protection (system mounts/EFI/BIOS/XBOOTLDR/swap/fstab/internal boot labels), format partitions-only unmounted no open children, poweroff removable only, unmount/LUKS guards, execute-time fresh re-read; unit fixtures LUKS-LVM root/EFI/fstab/swap/USB. Never run destructive
- S14-271 [fixed] X server version row+report, Display not screen, hostname /proc fallback
- S14-274 [fixed] Licences & Credits section, GPL + third-party buttons (installed paths, honest if absent)
- S13-041 [fixed] Ctrl+A select-all search: Backspace/Delete clears, typing replaces
- S13-044 [fixed] Tab: search+all filtered pages+controls, sidebar scroll-into-view
- S13-046 [partial] bordered confirm card at page top, scrolls to top, Cancel focused, stale focus cleared; in-page card not modal overlay
- S13-049 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S13-050 [fixed] font20 systematic: window grows with text, dynamic sidebar top/bubbles, 2-line status, measured buttons/steppers/flow+stack, wider sliders, collapsed literal-space gaps; screenshot in shots-GH-fixes/
- S13-075 [fixed] Terminal cursor blink switch + padding stepper in Appearance (terminal.toml cursor_blink/padding_px)
