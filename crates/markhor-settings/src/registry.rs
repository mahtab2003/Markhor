// SPDX-License-Identifier: GPL-3.0-or-later
//! Redesign Phase 2 (§4.3): the wired-control registry.
//!
//! Every rendered switch/slider (and the major segmented /
//! modal / host controls) is registered here with the real
//! backend it drives, a hard timeout, and whether the auth
//! modal is required. Search (§4.5) reads this same registry,
//! and the audit test in main.rs asserts every rendered
//! switch/slider action maps to a registry entry and that
//! ids are unique — the audit cannot drift from what ships.
//!
//! Write path contract: config controls write through
//! `write_toml_verified` (readback must match, failure
//! reverts the status to an error + remedy, never a silent
//! no-op); host controls run as timed async jobs
//! (`host_async`, `run_timed`) and refresh the HostSnap
//! readback after completion. `timeout_ms` is the bound the
//! job/config write is held to (2 s local config, 5 s
//! service, 10 s network join per §4.3).

#[derive(Clone, Copy, Debug)]
pub struct Control {
    /// Stable id, e.g. `wifi.power`.
    pub id: &'static str,
    /// Settings page id the control renders on.
    pub section: &'static str,
    /// Human label; search matches this.
    pub label: &'static str,
    /// Real backend driven.
    pub backend: &'static str,
    pub timeout_ms: u32,
    /// Auth modal (pkexec/polkit) required.
    pub auth: bool,
    /// Extra search terms (space separated).
    pub synonyms: &'static str,
    /// Dispatch action this control fires (prefix match:
    /// dynamic suffixes after the registered prefix are the
    /// control's argument, e.g. `host:wifi-sel:<ssid>`).
    pub action: &'static str,
}

const CFG: u32 = 2_000;
const SVC: u32 = 5_000;
const NET: u32 = 10_000;

macro_rules! c {
    ($id:expr, $sec:expr, $label:expr, $be:expr, $to:expr, $auth:expr, $syn:expr, $act:expr) => {
        Control { id: $id, section: $sec, label: $label, backend: $be,
                  timeout_ms: $to, auth: $auth, synonyms: $syn, action: $act }
    };
}

pub const REGISTRY: &[Control] = &[
    // ---- Wi-Fi / Network (NetworkManager via nmcli) ----
    c!("wifi.power", "wifi", "Wi-Fi", "NetworkManager (nmcli radio)", NET, false, "wireless radio on off", "host:wifi-toggle"),
    c!("wifi.rescan", "wifi", "Rescan for networks", "NetworkManager (nmcli)", NET, false, "scan refresh ssid", "host:wifi-rescan"),
    c!("wifi.select", "wifi", "Select network", "NetworkManager (nmcli)", NET, false, "ssid join", "host:wifi-sel:"),
    c!("wifi.join", "wifi", "Join network", "NetworkManager (nmcli --wait, readback)", NET, false, "connect password join", "host:wifi-connect"),
    c!("wifi.disconnect", "wifi", "Disconnect", "NetworkManager (nmcli)", NET, false, "leave", "host:wifi-disconnect"),
    c!("wifi.hotspot.start", "wifi", "Personal Hotspot", "NetworkManager (nmcli hotspot)", NET, false, "hotspot share access point", "host:hotspot-start"),
    c!("wifi.hotspot.stop", "wifi", "Stop Hotspot", "NetworkManager (nmcli)", NET, false, "hotspot", "host:hotspot-stop"),
    c!("network.autoconnect", "network", "Auto-join", "NetworkManager connection.autoconnect (readback)", SVC, false, "auto join automatic connect", "host:conn-autoconnect:"),
    c!("network.forget", "network", "Forget connection", "NetworkManager (nmcli connection delete)", SVC, false, "forget remove saved", "host:conn-forget:"),
    c!("network.vpn", "network", "VPN connection", "NetworkManager VPN profile", NET, false, "vpn wireguard openvpn", "host:vpn-"),
    c!("network.dns", "network", "DNS servers", "NetworkManager ipv4.dns + ignore-auto-dns (readback)", SVC, false, "dns nameserver manual", "host:dns-apply"),
    c!("network.proxy.mode", "network", "Proxy mode", "GNOME proxy gsettings (readback)", SVC, false, "proxy pac manual", "host:proxy-mode:"),
    c!("network.proxy.apply", "network", "Proxy host and port", "GNOME proxy gsettings (readback)", SVC, false, "proxy host port", "host:proxy-apply"),
    // ---- Bluetooth (BlueZ via bluetoothctl) ----
    c!("bluetooth.power", "bluetooth", "Bluetooth", "BlueZ (bluetoothctl power, readback)", SVC, false, "radio on off", "host:bt-toggle"),
    c!("bluetooth.discoverable", "bluetooth", "Discoverable", "BlueZ (bluetoothctl discoverable)", SVC, false, "visible discoverable", "host:bt-discoverable"),
    c!("bluetooth.pairable", "bluetooth", "Pairable", "BlueZ (bluetoothctl pairable)", SVC, false, "pairing allowed", "host:bt-pairable"),
    c!("bluetooth.scan", "bluetooth", "Scan for devices", "BlueZ (bluetoothctl scan)", NET, false, "scan discover nearby", "host:bt-scan"),
    c!("bluetooth.pair", "bluetooth", "Pair device", "BlueZ (bluetoothctl pair)", NET, false, "pair headset speaker", "host:bt-pair:"),
    c!("bluetooth.connect", "bluetooth", "Connect device", "BlueZ (bluetoothctl connect)", NET, false, "connect", "host:bt-connect:"),
    c!("bluetooth.disconnect", "bluetooth", "Disconnect device", "BlueZ (bluetoothctl disconnect)", SVC, false, "disconnect", "host:bt-disconnect:"),
    c!("bluetooth.trust", "bluetooth", "Trust device", "BlueZ (bluetoothctl trust)", SVC, false, "trust", "host:bt-trust:"),
    c!("bluetooth.forget", "bluetooth", "Forget device", "BlueZ (bluetoothctl remove)", SVC, false, "forget unpair remove", "host:bt-forget:"),
    // ---- Notifications / Focus ----
    c!("notifications.dnd", "notifications", "Do Not Disturb", "notify.toml (markhor-notify, verified write)", CFG, false, "dnd silence banners", "notif-dnd"),
    c!("notifications.app", "notifications", "Allow notifications per app", "notify.toml disabled_apps (verified write)", CFG, false, "per app allow banner", "notif-app:"),
    c!("notifications.test", "notifications", "Send test notification", "markhor-notify IPC", SVC, false, "test banner", "host:notif-test"),
    c!("notifications.history.clear", "notifications", "Clear notification history", "markhor-notify IPC", SVC, false, "history clear", "host:notif-history-clear"),
    c!("focus.dnd", "focus", "Do Not Disturb", "notify.toml (markhor-notify, verified write)", CFG, false, "focus dnd silence", "notif-dnd"),
    c!("focus.schedule", "focus", "Focus schedule", "notify.toml focus_schedule_* (verified write)", CFG, false, "schedule night", "focus-schedule"),
    c!("focus.schedule.start", "focus", "Schedule starts", "notify.toml (verified write)", CFG, false, "start time", "focus-start"),
    c!("focus.schedule.end", "focus", "Schedule ends", "notify.toml (verified write)", CFG, false, "end time", "focus-end"),
    // ---- Sound (PipeWire/PulseAudio via pactl) ----
    c!("sound.volume", "sound", "Output volume", "PipeWire/PulseAudio (pactl set-sink-volume, readback)", SVC, false, "volume speaker loudness", "hslider:volume"),
    c!("sound.mute", "sound", "Mute output", "PipeWire/PulseAudio (pactl set-sink-mute)", SVC, false, "mute silence", "host:mute-toggle"),
    c!("sound.input.volume", "sound", "Input volume", "PipeWire/PulseAudio (pactl set-source-volume)", SVC, false, "microphone mic input", "hslider:input-volume"),
    c!("sound.input.mute", "sound", "Mute input", "PipeWire/PulseAudio (pactl set-source-mute)", SVC, false, "microphone mute", "host:input-mute-toggle"),
    c!("sound.balance", "sound", "Balance", "PipeWire/PulseAudio (pactl channel volumes)", SVC, false, "left right balance", "hslider:balance"),
    c!("sound.app.volume", "sound", "App volume", "PipeWire/PulseAudio (pactl sink-input)", SVC, false, "per app volume", "hslider:app-vol:"),
    c!("sound.app.mute", "sound", "Mute app", "PipeWire/PulseAudio (pactl sink-input mute)", SVC, false, "per app mute", "host:app-mute:"),
    c!("sound.output.device", "sound", "Output device", "PipeWire/PulseAudio (pactl set-default-sink)", SVC, false, "speaker headphones sink device", "host:sink:"),
    c!("sound.input.device", "sound", "Input device", "PipeWire/PulseAudio (pactl set-default-source)", SVC, false, "microphone source device", "host:source:"),
    c!("sound.output.port", "sound", "Output port", "PipeWire/PulseAudio (pactl set-sink-port)", SVC, false, "port headphones line", "host:sink-port:"),
    c!("sound.bell", "sound", "Alert bell", "sound.toml (markhor-session, verified write)", CFG, false, "bell alert beep", "bell"),
    c!("sound.bell.volume", "sound", "Alert volume", "sound.toml (verified write)", CFG, false, "bell volume", "hslider:bell"),
    c!("sound.alert.play", "sound", "Play alert sound", "pw-play / pactl sample", SVC, false, "preview alert", "host:alert-play"),
    c!("sound.chime", "sound", "Startup chime", "sound.toml (verified write)", CFG, false, "startup chime boot", "startup-chime"),
    c!("sound.chime.play", "sound", "Play startup chime", "pw-play", SVC, false, "preview chime", "host:chime-play"),
    c!("sound.ui", "sound", "Interface sounds", "sound.toml (verified write)", CFG, false, "ui sounds clicks", "ui-sounds"),
    // ---- General sub-pages ----
    c!("general.update.check", "software-update", "Check for Updates", "apt lists refresh (timed job)", NET, false, "software update upgrade", "update:check"),
    c!("general.update.store", "software-update", "Open Markhor Store", "markhor-store launch", SVC, false, "store updates", "update:store"),
    c!("general.loginitem", "login-items", "Login items", "XDG autostart mask (markhor-session, verified write)", CFG, false, "autostart login startup background", "loginitem:"),
    c!("general.defaultapp", "default-apps", "Default apps", "XDG mimeapps.list (verified write)", CFG, false, "browser mail terminal default", "defapp:"),
    c!("general.defaultapp.set", "default-apps", "Set default app", "XDG mimeapps.list (verified write)", CFG, false, "browser mail terminal default", "defapp-set:"),
    c!("general.datetime.ntp", "date-time", "Set time automatically", "timedatectl set-ntp", SVC, true, "ntp automatic time sync", "host:ntp-toggle"),
    c!("general.datetime.timezone", "date-time", "Time zone", "timedatectl set-timezone", SVC, true, "timezone zone city", "host:timezone:"),
    c!("general.datetime.manual", "date-time", "Set date and time manually", "timedatectl set-time", SVC, true, "manual date clock", "host:set-time"),
    c!("general.language.locale", "language", "Language & Region", "locale config (verified write)", CFG, false, "locale language region format", "host:locale:"),
    c!("general.storage.mount", "storage", "Mount drive", "udisksctl mount", SVC, false, "mount disk drive", "host:mount:"),
    c!("general.storage.unmount", "storage", "Unmount drive", "udisksctl unmount", SVC, false, "unmount eject", "host:unmount:"),
    c!("general.storage.eject", "storage", "Eject drive", "udisksctl power-off", SVC, false, "eject usb", "host:eject:"),
    c!("general.storage.trash", "storage", "Empty Trash", "XDG trash (timed job)", SVC, false, "trash empty bin", "host:trash-empty"),
    c!("general.storage.cache", "storage", "Open cache folder", "Minder (xdg-open)", SVC, false, "cache cleanup", "host:open-cache"),
    c!("general.storage.trim", "storage", "Trim SSD", "fstrim via pkexec", NET, true, "trim ssd", "host:trim-run"),
    c!("general.about.copy", "about", "Copy system report", "clipboard", CFG, false, "about report copy", "about:copy-report"),
    // ---- Accessibility ----
    c!("accessibility.transparency", "accessibility", "Reduce Transparency", "metrics.toml reduce_transparency (verified write)", CFG, false, "transparency blur", "a11y-transparency"),
    c!("accessibility.contrast", "accessibility", "Increase Contrast", "metrics.toml increase_contrast (verified write)", CFG, false, "contrast", "a11y-contrast"),
    c!("accessibility.differentiate", "accessibility", "Differentiate Without Colour", "metrics.toml (verified write)", CFG, false, "colour color differentiate", "a11y-differentiate"),
    c!("accessibility.cursor.size", "accessibility", "Pointer size", "metrics.toml cursor_size + Xcursor (verified write)", CFG, false, "cursor pointer size", "cursor-size:"),
    c!("motion.enabled", "motion", "Animations", "metrics.toml animations_enabled (verified write)", CFG, false, "animation motion enable", "motion-enabled"),
    c!("motion.reduce", "motion", "Reduce Motion", "metrics.toml reduce_motion (verified write)", CFG, false, "reduce motion animation", "motion-reduce"),
    c!("motion.speed", "motion", "Animation speed", "metrics.toml animation_scale (verified write)", CFG, false, "speed faster slower", "hslider:anim-speed"),
    c!("motion.intensity", "motion", "Animation intensity", "metrics.toml animation_intensity (verified write)", CFG, false, "intensity travel bounce", "hslider:anim-intensity"),
    c!("motion.frame.fps", "motion", "Frame rate", "metrics.toml frame_fps (verified write)", CFG, false, "fps frame rate 60 120", "frame-fps:"),
    c!("motion.duration", "motion", "Animation durations", "metrics.toml split duration tokens (verified write)", CFG, false, "duration minimise popover", "host:motion-dur:"),
    c!("scrolling.direction", "scrolling", "Scroll direction", "metrics.toml scroll_direction (verified write)", CFG, false, "natural traditional direction", "scrolldir:"),
    c!("scrolling.smooth", "scrolling", "Smooth scrolling", "metrics.toml smooth_scrolling (verified write)", CFG, false, "smooth scroll", "scrollsmooth"),
    c!("scrolling.speed", "scrolling", "Scroll speed", "metrics.toml scroll_speed (verified write)", CFG, false, "scroll speed", "scrollspeed:"),
    c!("scrolling.bar.visibility", "scrolling", "Show scroll bars", "metrics.toml scrollbar_visibility (verified write)", CFG, false, "scrollbar visibility always automatic", "scrollbarvis:"),
    c!("scrolling.bar.click", "scrolling", "Click in scroll bar", "metrics.toml scrollbar_click (verified write)", CFG, false, "scrollbar click jump page position", "scrollbarclick:"),
    // ---- Appearance ----
    c!("appearance.mode", "appearance", "Appearance mode (Light/Dark/Auto)", "theme.toml mode (set_mode, readback)", CFG, false, "light dark auto appearance night", "mode:"),
    c!("appearance.accent", "appearance", "Accent colour", "theme.toml colors.accent (verified save)", CFG, false, "accent colour color tint", "accent:"),
    c!("appearance.accent.custom", "appearance", "Custom accent colour", "markhor-portal colour picker -> theme.toml", NET, false, "custom accent colour", "accent-custom"),
    c!("appearance.highlight", "appearance", "Highlight colour", "theme.toml colors.selection (verified save)", CFG, false, "highlight selection colour", "highlight:"),
    c!("appearance.text.size", "appearance", "Text size", "metrics.toml font_size (verified write)", CFG, false, "font text size bigger", "font:"),
    c!("appearance.font.family", "appearance", "Font", "metrics.toml font_family (verified write)", CFG, false, "font family typeface", "fontfamily:"),
    c!("appearance.text.aa", "appearance", "Text smoothing", "metrics.toml text_antialias (verified write)", CFG, false, "smoothing antialias", "textaa:"),
    c!("appearance.text.hinting", "appearance", "Hinting", "metrics.toml text_hinting (verified write)", CFG, false, "hinting", "texthint:"),
    c!("appearance.text.subpixel", "appearance", "Subpixel order", "metrics.toml text_subpixel_order (verified write)", CFG, false, "subpixel rgb", "textsub:"),
    c!("appearance.icon.theme", "appearance", "Icon theme", "theme.toml icon_theme (verified save)", CFG, false, "icons theme pack", "icontheme:"),
    c!("appearance.mac.icons", "appearance", "Mac-style icons for Linux apps", "metrics.toml mac_style_icons (verified write)", CFG, false, "icons remap", "macicons"),
    c!("appearance.gtk.follow", "appearance", "GTK apps follow Markhor theme", "metrics.toml gtk_follow_theme (verified write)", CFG, false, "gtk theme follow", "gtkfollow"),
    c!("appearance.sidebar.icon.size", "appearance", "Sidebar icon size", "metrics.toml sidebar_icon_size (verified write)", CFG, false, "sidebar icon size small medium large", "sidebar-icon:"),
    c!("appearance.scrollbar.visibility", "appearance", "Show scroll bars", "metrics.toml scrollbar_visibility (verified write)", CFG, false, "scrollbar visibility", "scrollbarvis:"),
    c!("appearance.scrollbar.click", "appearance", "Click in scroll bar", "metrics.toml scrollbar_click (verified write)", CFG, false, "scrollbar click jump", "scrollbarclick:"),
    c!("appearance.terminal.profile", "appearance", "Terminal profile", "terminal.toml + apply_terminal_profile (verified write)", CFG, false, "terminal profile", "termprof:"),
    c!("appearance.terminal.menu", "appearance", "Show Terminal menu bar", "terminal.toml (verified write)", CFG, false, "terminal menu bar", "termmenu"),
    c!("appearance.terminal.blink", "appearance", "Terminal cursor blink", "terminal.toml (verified write)", CFG, false, "terminal cursor blink", "termblink"),
    c!("appearance.compositing", "appearance", "Compositing", "metrics.toml compositing mode (verified write)", CFG, false, "compositor effects transparency", "compmode:"),
    c!("appearance.preset", "appearance", "Theme preset", "theme.toml + wallpaper store (verified save)", CFG, false, "preset theme aurora", "preset:"),
    c!("appearance.translucency", "appearance", "Translucency", "metrics.toml translucency_alpha (verified write)", CFG, false, "translucency transparency blur", "vis:translucency:"),
    c!("appearance.corner", "appearance", "Corner radius", "metrics.toml window_radius (verified write)", CFG, false, "corner radius rounded", "vis:corner:"),
    c!("appearance.vis.step", "appearance", "Dock, menu bar, window and shadow geometry", "metrics.toml geometry tokens (verified write; dock/panel/wm/launcher/notify/widgets poll live)", CFG, false, "dock spacing padding margin radius menu bar height shadow markpad columns notification widget window button size", "vis-step:"),
    c!("appearance.panel.position", "appearance", "Menu bar position", "panel.toml position (markhor-panel, live mtime poll)", CFG, false, "panel menu bar position top bottom left right", "panel-pos:"),
    c!("appearance.panel.autohide", "appearance", "Menu bar automatically hide", "panel.toml autohide (verified write)", CFG, false, "panel menu bar autohide hide", "panel-autohide"),
    c!("appearance.dock.position", "appearance", "Dock position", "dock.toml position (verified write)", CFG, false, "dock position bottom left right top orientation", "dock-pos:"),
    c!("appearance.winbtn.side", "appearance", "Window button side", "wm.toml window_button_side (verified write)", CFG, false, "window buttons side left right traffic", "winbtn-side:"),
    c!("appearance.winbtn.style", "appearance", "Window button style", "wm.toml window_button_style (verified write)", CFG, false, "window buttons style traffic square minimal", "winbtn-style:"),
    c!("appearance.winbtn.order", "appearance", "Window button order", "wm.toml window_button_order (verified write)", CFG, false, "window buttons order close minimise maximise", "winbtn-order:"),
    c!("appearance.winbtn.colour", "appearance", "Window button colours", "theme.toml colors.traffic_* (markhor-wm paints live)", CFG, false, "window button colour color close minimise maximise traffic", "traffic:"),
    c!("keyboard.custom", "keyboard", "Custom shortcuts", "keybindings.toml [[custom]] (verified write)", CFG, false, "custom shortcut keybinding command add remove", "kb-custom-"),
    c!("theme.editor.select", "theme-editor", "Theme token", "theme.toml/metrics.toml (verified write)", CFG, false, "theme editor token colour", "te-select:"),
    c!("theme.editor.swatch", "theme-editor", "Theme colour swatch", "theme.toml colors (verified save)", CFG, false, "colour swatch", "te-swatch:"),
    c!("theme.editor.slider", "theme-editor", "Theme metric slider", "metrics.toml (verified write)", CFG, false, "metric slider spacing radius", "te-slider:"),
    c!("theme.editor.rgb", "theme-editor", "Theme colour RGB", "theme.toml colors (verified save)", CFG, false, "rgb colour", "te-rgb:"),
    c!("theme.editor.alpha", "theme-editor", "Theme surface alpha", "theme.toml surface_alpha (verified save)", CFG, false, "alpha transparency", "te-alpha"),
    c!("theme.editor.preset", "theme-editor", "Theme preset file", "preset import/export (verified write)", CFG, false, "preset import export", "te-preset:"),
    // ---- Desktop & Dock ----
    c!("dock.size", "desktop-dock", "Dock icon size", "dock.toml icon_size (verified write)", CFG, false, "dock size icons bigger", "dock-size:"),
    c!("dock.magnification", "desktop-dock", "Magnification", "dock.toml magnification (verified write)", CFG, false, "magnification zoom hover", "dock:magnification"),
    c!("dock.magnification.size", "desktop-dock", "Magnification size", "metrics.toml dock_magnification (verified write)", CFG, false, "magnification size", "hslider:dock-mag"),
    c!("dock.autohide", "desktop-dock", "Automatically hide Dock", "dock.toml autohide (verified write)", CFG, false, "autohide hide dock", "dock:autohide"),
    c!("dock.autohide.delay", "desktop-dock", "Auto-hide delay", "dock.toml autohide_delay_ms (verified write)", CFG, false, "autohide delay", "dockhide:"),
    c!("dock.reserve.space", "desktop-dock", "Reserve space for Dock", "dock.toml reserve_space (verified write)", CFG, false, "reserve space overlay", "dock:reserve_space"),
    c!("dock.show.running", "desktop-dock", "Show running apps", "dock.toml show_running (verified write)", CFG, false, "running apps", "dock:show_running"),
    c!("dock.show.indicators", "desktop-dock", "Show indicators for open applications", "dock.toml show_indicators (verified write)", CFG, false, "indicators dots open", "dock:show_indicators"),
    c!("dock.show.recents", "desktop-dock", "Show recent apps in Dock", "dock.toml show_recents (verified write)", CFG, false, "recent apps", "dock:show_recents"),
    c!("dock.show.stack", "desktop-dock", "Downloads stack in Dock", "dock.toml show_stack (verified write)", CFG, false, "downloads stack", "dock:show_stack"),
    c!("dock.opacity", "desktop-dock", "Dock opacity", "metrics.toml dock_alpha (verified write)", CFG, false, "dock opacity transparency", "hslider:dock-opacity"),
    c!("dock.motion.speed", "desktop-dock", "Dock motion speed", "metrics.toml dock_animation_ms (verified write)", CFG, false, "dock speed animation", "hslider:dock-speed"),
    c!("dock.autohide.speed", "desktop-dock", "Auto-hide speed", "metrics.toml dock_autohide_animation_ms (verified write)", CFG, false, "autohide speed", "hslider:dock-hide-speed"),
    c!("dock.bounce", "desktop-dock", "Launch bounce", "metrics.toml dock_bounce (verified write)", CFG, false, "bounce launch", "dock-bounce"),
    c!("dock.bounce.speed", "desktop-dock", "Bounce speed", "metrics.toml dock_bounce_ms (verified write)", CFG, false, "bounce speed", "hslider:dock-bounce-speed"),
    c!("dock.minimise.effect", "desktop-dock", "Minimise effect", "metrics.toml minimise_effect (verified write)", CFG, false, "minimise genie scale magic lamp effect", "dockminfx:set:"),
    c!("desktop.icons", "desktop-dock", "Show icons on the desktop", "desktop.toml (verified write)", CFG, false, "desktop icons files", "desktop-icons"),
    c!("desktop.hot.corners", "desktop-dock", "Hot corners", "corners.toml (verified write)", CFG, false, "hot corners edges", "corner-set:"),
    c!("desktop.widgets", "desktop-dock", "Desktop widgets", "widgets.toml (markhor-widgets, verified write)", CFG, false, "widgets clock calendar weather", "widgets:enabled"),
    c!("desktop.widgets.kind", "desktop-dock", "Widget cards", "widgets.toml (verified write)", CFG, false, "widget cards", "widgets:kind:"),
    c!("menubar.items", "panel-items", "Menu bar items", "panel.toml (markhor-panel, verified write)", CFG, false, "menu bar clock wifi battery items", "panelitem:"),
    c!("menubar.clock.format", "panel-items", "Clock format", "panel.toml clock_24h (verified write)", CFG, false, "clock 24 hour format", "panelclock:"),
    c!("menubar.alpha", "panel-items", "Menu bar opacity", "metrics.toml panel_alpha (verified write)", CFG, false, "menu bar opacity transparency", "panelalpha:"),
    c!("controlhub.modules", "control-center", "Control Hub modules", "control.toml (markhor-control, verified write)", CFG, false, "control hub centre modules tiles", "ccmod:"),
    c!("moonlight.sources", "spotlight", "Moonlight search sources", "search.toml (markhor-search, verified write)", CFG, false, "moonlight search spotlight sources", "spot:"),
    c!("moonlight.clipboard", "spotlight", "Record Clipboard History", "clipboard config (verified write)", CFG, false, "clipboard history record", "clip-history"),
    c!("moonlight.clipboard.pause", "spotlight", "Pause Clipboard History", "clipboard config (verified write)", CFG, false, "clipboard pause", "clip-pause"),
    c!("moonlight.clipboard.clear", "spotlight", "Clear Clipboard History", "clipboard history file", CFG, false, "clipboard clear", "clip-clear"),
    // ---- Displays (xrandr / logind backlight) ----
    c!("displays.brightness", "displays", "Brightness", "logind/backlight (readback)", SVC, false, "brightness dim", "hslider:brightness"),
    c!("displays.mode", "displays", "Resolution", "xrandr mode (timed, keep/revert confirm)", SVC, false, "resolution mode refresh hz", "host:disp-mode:"),
    c!("displays.scale", "displays", "Display scaling", "xrandr --scale + display.toml", SVC, false, "scaling scale hidpi", "disp-scale:"),
    c!("displays.rotation", "displays", "Rotation", "xrandr --rotate (timed, keep/revert)", SVC, false, "rotation rotate portrait", "host:disp-rotate:"),
    c!("displays.arrange", "displays", "Arrangement", "xrandr position (timed, keep/revert)", SVC, false, "arrange mirror primary position", "host:disp-arrange:"),
    c!("displays.primary", "displays", "Primary display", "xrandr --primary", SVC, false, "primary main monitor", "host:disp-primary:"),
    c!("displays.keep", "displays", "Keep display changes", "display.toml (verified write)", CFG, false, "keep apply", "host:disp-keep"),
    c!("displays.revert", "displays", "Revert display changes", "xrandr revert argv", SVC, false, "revert undo", "host:disp-revert"),
    // ---- Wallpaper / Screen Saver / Lock Screen ----
    c!("wallpaper.select", "wallpaper", "Wallpaper", "wallpapers.toml store (verified write)", CFG, false, "wallpaper background picture", "wp:sel:"),
    c!("wallpaper.set", "wallpaper", "Set wallpaper", "wallpapers.toml store + WM reload IPC", CFG, false, "set wallpaper apply", "wp:set"),
    c!("wallpaper.mode", "wallpaper", "Wallpaper fit", "wallpapers.toml mode (verified write)", CFG, false, "fill fit stretch centre tile", "wp:mode:"),
    c!("wallpaper.scope", "wallpaper", "Wallpaper scope", "wallpapers.toml scope (verified write)", CFG, false, "all spaces this space", "wp:scope:"),
    c!("wallpaper.dynamic", "wallpaper", "Dynamic wallpaper", "wallpapers.toml dynamic (verified write)", CFG, false, "dynamic time of day", "wp:dynamic"),
    c!("wallpaper.pair", "wallpaper", "Change with Light/Dark", "wallpapers.toml pair (verified write)", CFG, false, "light dark pair change", "wp:pair"),
    c!("wallpaper.next", "wallpaper", "Next wallpaper", "wallpaper store rotation", CFG, false, "next rotate", "wallpaper:next"),
    c!("saver.idle", "screen-saver", "Start screen saver after idle", "lock.toml saver_idle_minutes (verified write)", CFG, false, "saver idle timer", "saveridle:"),
    c!("saver.style", "screen-saver", "Screen saver style", "lock.toml saver_style (verified write)", CFG, false, "saver style clock wallpaper", "saverstyle:"),
    c!("saver.preview", "screen-saver", "Preview screen saver", "markhor-saver launch", SVC, false, "preview saver", "host:saver-preview"),
    c!("lock.require.password", "lockscreen", "Require password to wake", "lock.toml require_password (verified write)", CFG, false, "password wake lock", "lockreqpw"),
    c!("lock.idle", "lockscreen", "Lock after idle", "lock.toml lock_idle_minutes (verified write)", CFG, false, "lock idle sleep", "lockidle:"),
    c!("lock.now", "lockscreen", "Lock now", "markhor-lock launch", SVC, false, "lock now", "host:lock-now"),
    c!("login.screen.options", "login-screen", "Login screen options", "login.toml (markhor-greeter/lock, verified write)", CFG, false, "login greeting avatar wallpaper preset", "login-toggle:"),
    c!("login.screen.set", "login-screen", "Login screen choice", "login.toml (verified write)", CFG, false, "login choice", "login-set:"),
    c!("login.screen.preset", "login-screen", "Login screen preset", "login.toml (verified write)", CFG, false, "login preset layout", "login-preset:"),
    // ---- Battery / Power (UPower, power-profiles-daemon) ----
    c!("battery.profile", "battery", "Power mode", "power-profiles-daemon (powerprofilesctl, readback)", SVC, false, "power profile saver performance balanced", "host:power-profile:"),
    c!("battery.low.auto", "battery", "Low Power Mode automatically", "power config (verified write)", CFG, false, "low power automatic", "host:low-power-auto"),
    c!("battery.low.threshold", "battery", "Low Power threshold", "power config (verified write)", CFG, false, "low power threshold percent", "host:low-power-threshold:"),
    c!("battery.charge.limit", "battery", "Charge limit", "sysfs charge_control_end_threshold via pkexec", SVC, true, "charge limit health 80", "hslider:charge-limit"),
    // ---- Privacy & Security ----
    c!("privacy.notifications.app", "privacy", "Notifications by app", "notify.toml disabled_apps (verified write)", CFG, false, "privacy notifications per app", "notif-app:"),
    c!("privacy.history.clear", "privacy", "Clear Notification History", "markhor-notify IPC", SVC, false, "privacy history clear", "host:notif-history-clear"),
    // ---- Users & Groups (accountsservice / shadow via pkexec) ----
    c!("users.add", "users", "Add user", "useradd via pkexec", SVC, true, "add user account", "host:user-add"),
    c!("users.remove", "users", "Remove user", "userdel via pkexec", SVC, true, "remove delete user", "host:user-remove:"),
    c!("users.password", "users", "Change password", "passwd via pkexec", SVC, true, "password change", "host:user-passwd:"),
    c!("users.type", "users", "Account type", "usermod admin group via pkexec", SVC, true, "admin standard account type", "host:user-type:"),
    c!("users.fullname", "users", "Full name", "chfn via pkexec", SVC, true, "full name", "host:user-fullname"),
    c!("users.avatar", "users", "Avatar picture", "accountsservice / ~/.face (verified write)", CFG, false, "avatar picture photo", "host:user-avatar"),
    c!("users.guest", "users", "Guest account", "LightDM guest config via pkexec", SVC, true, "guest account", "host:guest-toggle"),
    c!("users.autologin", "users", "Log in automatically", "LightDM autologin config via pkexec", SVC, true, "automatic login autologin", "host:autologin-toggle"),
    // ---- Keyboard / Mouse / Trackpad (xinput, xset, xmodmap) ----
    c!("keyboard.layout", "keyboard", "Keyboard layout", "keyboard.toml + setxkbmap (verified write)", CFG, false, "layout language xkb input source", "host:kb-layout:"),
    c!("keyboard.variant", "keyboard", "Keyboard variant", "keyboard.toml + setxkbmap (verified write)", CFG, false, "variant layout", "host:kb-variant:"),
    c!("keyboard.repeat.delay", "keyboard", "Key repeat delay", "keyboard.toml + xset r rate (verified write)", CFG, false, "repeat delay", "hslider:kb-delay"),
    c!("keyboard.repeat.rate", "keyboard", "Key repeat rate", "keyboard.toml + xset r rate (verified write)", CFG, false, "repeat rate speed", "hslider:kb-rate"),
    c!("keyboard.caps.remap", "keyboard", "Caps Lock remapping", "keyboard.toml + xmodmap (verified write)", CFG, false, "caps lock modifier remap escape ctrl", "host:caps-remap:"),
    c!("keyboard.shortcuts", "keyboard", "Keyboard shortcuts", "keybindings.toml (markhor-wm, verified write)", CFG, false, "shortcuts hotkeys keybindings", "keybind:"),
    c!("keyboard.shortcuts.reset", "keyboard", "Reset shortcuts", "keybindings.toml reset (verified write)", CFG, false, "reset shortcuts defaults", "keybind-reset"),
    c!("mouse.speed", "mouse", "Tracking speed", "pointer.toml + xinput (verified write)", CFG, false, "pointer tracking speed acceleration", "hslider:pointer-speed"),
    c!("mouse.accel.profile", "mouse", "Acceleration profile", "pointer.toml + xinput (verified write)", CFG, false, "acceleration profile flat adaptive", "host:accel:"),
    c!("mouse.natural.scroll", "mouse", "Natural scrolling", "pointer.toml + xinput (verified write)", CFG, false, "natural scroll direction", "host:natural-scroll"),
    c!("mouse.accel.speed", "mouse", "Acceleration speed", "pointer.toml + xinput (verified write)", CFG, false, "acceleration speed pointer", "hslider:accel-speed"),
    c!("mouse.double.click", "mouse", "Double-click speed", "metrics.toml double_click_ms (verified write)", CFG, false, "double click speed", "hslider:dblclick"),
    c!("mouse.double.click.test", "mouse", "Double-click test", "local test area", CFG, false, "double click test", "host:dbl-test"),
    c!("trackpad.tap", "mouse", "Tap to click", "pointer.toml + xinput libinput tapping (verified write)", CFG, false, "tap to click trackpad", "host:tapping"),
    c!("trackpad.toggle", "mouse", "Trackpad options", "pointer.toml + xinput libinput (verified write)", CFG, false, "trackpad gestures scroll zoom", "host:trackpad-toggle:"),
    c!("trackpad.choice", "mouse", "Trackpad click/scroll method", "pointer.toml + xinput libinput (verified write)", CFG, false, "click method scroll method two finger edge", "host:trackpad-choice:"),
    // ---- Printers & Scanners (CUPS via lpadmin/lpstat) ----
    c!("printers.add", "printers", "Add printer", "CUPS lpadmin via pkexec", SVC, true, "add printer cups", "host:printer-add-lpadmin"),
    c!("printers.default", "printers", "Default printer", "CUPS lpoptions", SVC, false, "default printer", "host:printer-default:"),
    c!("printers.remove", "printers", "Remove printer", "CUPS lpadmin -x via pkexec", SVC, true, "remove printer", "host:printer-remove:"),
    c!("printers.test", "printers", "Print test page", "CUPS lp test page", SVC, false, "test page print", "host:printer-test:"),
    c!("printers.job.cancel", "printers", "Cancel print job", "CUPS cancel", SVC, false, "cancel job queue", "host:job-cancel:"),
];

/// Registry entry for a dispatch action (longest prefix wins,
/// so `host:wifi-connect` beats a hypothetical `host:`).
pub fn lookup(action: &str) -> Option<&'static Control> {
    REGISTRY.iter()
        .filter(|e| action == e.action || action.starts_with(e.action))
        .max_by_key(|e| e.action.len())
}

/// §4.5 search: label, synonyms, section id and control id,
/// case-insensitive substring per term (all terms must hit).
/// In-memory over a static table: well under the 50 ms budget.
pub fn search(query: &str) -> Vec<&'static Control> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let terms: Vec<&str> = q.split_whitespace().collect();
    REGISTRY.iter().filter(|e| {
        let hay = format!("{} {} {} {}",
            e.label.to_lowercase(), e.synonyms, e.section, e.id);
        terms.iter().all(|t| hay.contains(t))
    }).collect()
}

/// Page ids that contain at least one control matching the
/// query (sidebar filtering reads the registry, §4.5).
pub fn sections_matching(query: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = Vec::new();
    for e in search(query) {
        if !out.contains(&e.section) {
            out.push(e.section);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_ids_unique_and_complete() {
        let mut seen = std::collections::HashSet::new();
        for e in REGISTRY {
            assert!(seen.insert(e.id), "duplicate registry id {}", e.id);
            assert!(!e.label.is_empty() && !e.backend.is_empty()
                && !e.action.is_empty(), "incomplete entry {}", e.id);
            assert!(matches!(e.timeout_ms, 2_000 | 5_000 | 10_000),
                "timeout off the §4.3 scale: {}", e.id);
        }
        assert!(REGISTRY.len() >= 100, "registry shrank: {}", REGISTRY.len());
    }

    #[test]
    fn registry_search_synonyms_and_speed() {
        // "wireless" finds Wi-Fi power; "genie" finds the
        // minimise effect; multi-term narrows.
        assert!(search("wireless").iter().any(|e| e.id == "wifi.power"));
        assert!(search("genie").iter().any(|e| e.id == "dock.minimise.effect"));
        assert!(search("dock magnification").iter()
            .all(|e| e.section == "desktop-dock"));
        assert!(search("zzzznope").is_empty());
        let started = std::time::Instant::now();
        for _ in 0..100 {
            std::hint::black_box(search("wifi volume dock"));
        }
        assert!(started.elapsed().as_millis() < 50,
            "100 registry searches must stay under the 50 ms/keystroke budget");
    }

    #[test]
    fn registry_lookup_longest_prefix() {
        assert_eq!(lookup("host:wifi-connect").unwrap().id, "wifi.join");
        assert_eq!(lookup("dock:autohide").unwrap().id, "dock.autohide");
        assert!(lookup("page:general").is_none());
    }
}
