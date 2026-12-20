# Batch G — Settings 1/2 (S14-001..137)

HEAD 187ab40, existing release binary (no rebuild). Xvfb :97 1280x800, demo Alex,
live flips + config read-back, consumer code traces, `audit-settings-wiring.sh`
(132 WIRING_OK, grep-level only), existing unit binaries (settings 34, theme 30 pass),
screenshots `shots-G/` inspected. **Not done:** 2-core/4GB QEMU timings (VM load
avg up to 7.66 from parallel batches), relogin persistence runs, real hardware,
Dark screenshot of every page (Appearance sampled), many-wallpaper library.
Page-itself FAILs are for an observed defect, not missing QEMU.

**Counts: 82 PASS / 32 FAIL / 23 UNTESTABLE / 0 NA**

## Blockers

1. **S14-101 credential leak** — Network page prints raw environment proxy
   including userinfo. Verified present with userinfo in this VM (value not
   recorded, bottom screenshot deliberately not taken). Any screenshot leaks it.
2. **S14-134 non-QWERTY typing** — host fields (Wi-Fi/hotspot/proxy/user
   passwords) and ~20 own apps use hardcoded evdev QWERTY `decode_key`
   (appkit:376); only modals keysym-decode. AZERTY/non-Latin types wrong.
3. **S14-120 display scaling inverted + stuck** — `--scale 1.5x1.5` makes UI
   smaller, not 150%; 100% omits `--scale 1x1` so old scale stays; xrandr
   status ignored, "applied" claimed live with screen unchanged, no Keep/Revert.
4. **S14-089/024 menu bar + surface opacity dead compositor-off** — panel:830
   forces alpha 1.0. This is the RDP path. Dock does it right (wallpaper blend).
5. **S14-044 Change with Light/Dark dead** for Highlands/non-Aurora/custom
   (UI never sets `dark_file`); **S14-038** Highlands has no L/D/HC variants.
6. **S14-128 no shortcut conflict check** — live: ctrl+alt+t saved to
   launchpad + spotlight + terminal at once.
7. **S14-029 Theme Editor Dock icon-size slider** overridden by
   `dock.toml icon_size` once the stepper is used.
8. **S14-064/065 Performance/frame rate** — Reduced claims opaque/no
   shadows/instant; actually `remote_motion_scale=1.0`, full durations, only
   30fps cap. 60/120fps dead under Auto comp-off/RDP, UI silent.
9. **Largest text breaks every page** (16 page rows + S14-009): font 20
   sidebar Search overlaps General, slider stubs, truncated status/values,
   clipping duration rows. See `shots-G/*-font20.png`.
10. **S14-099 IP address missing** — `host0@if3` vs sysfs `host0` lookup miss.
11. **S14-005** no login-items count/row. **S14-003** timezone "System
    default" (timedatectl in painter, no /etc/timezone fallback).
    **S14-008** custom colour chooser grey slab compositor-off.

## Other defects noted in JSON
Broken justified notes (Focus/Keyboard), General sharing gap, raw token keys
in status, Auto wallpaper swatch unlabeled, no Dock position control, no
Bluetooth menu-bar switch, Reduce Motion = fully off, xset status claimed
before worker result, proxy Apply doesn't set manual mode, BT pairing has no
agent (PIN devices), .deb Depends/Recommends lack nmcli/rfkill/bluez/
pulseaudio-utils/xinput — standalone install on minimal Debian loses those
pages (Markhor OS may cover).

## UNTESTABLE (23)
Compositing next-login, many-wallpaper timing, password wake, Wi-Fi/saved/
hotspot, all Bluetooth actions, all Sound hardware, Displays mode/brightness/
rotation/two-display/refresh/revert, Caps remap. Code paths traced and noted
per row; none claimed as hardware proof. Honest unavailable states PASS
(S14-098/102/109/117).

## Strong passes
Theme Editor reset/revert/save live, wallpaper Cancel truly reverts, Focus
schedule consumer with midnight wrap, motion durations all consumed, Dock
comp-off opacity, Control Hub tile filtering, double-click/pointer/repeat
persistence, saver preview, GTK daemon regen.
