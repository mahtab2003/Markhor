// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-session: session configuration model shared by the supervisor and
//! the `markhor` entry point.

use serde_json::Value;

#[derive(Debug, Clone)]
pub struct Component {
    pub name: String,
    pub exec: Vec<String>,
    pub restart: bool,
}

/// Default component set for a full Markhor session. Later phases extend it;
/// the list is data (session.toml can override), not code.
pub fn default_components() -> Vec<Component> {
    let mk = |name: &str, exec: &[&str]| Component {
        name: name.to_string(),
        exec: exec.iter().map(|s| s.to_string()).collect(),
        restart: true,
    };
    // Sticky Notes is restart=false: with an empty note store the
    // daemon exits cleanly (nothing to show) and the supervisor
    // leaves it down — `markhor-stickies --new` starts it on demand.
    // That keeps the idle session lean (item H1 RSS budget).
    let mk_opt = |name: &str, exec: &[&str]| Component {
        name: name.to_string(),
        exec: exec.iter().map(|s| s.to_string()).collect(),
        restart: false,
    };
    vec![
        // Own Secret Service first: it must own
        // org.freedesktop.secrets before any app can
        // D-Bus-activate gnome-keyring for the name
        // (no activation file ships — gnome-keyring owns
        // that path; see docs/SECRET-SERVICE-AND-GREETER.md).
        mk("secrets", &["markhor-secrets"]),
        mk("theme", &["markhor-theme"]),
        mk("wm", &["markhor-wm"]),
        mk("panel", &["markhor-panel"]),
        mk("dock", &["markhor-dock"]),
        mk("notify", &["markhor-notify"]),
        // v0.0.233: portal backend + NM/BlueZ agents
        // (audit E2.2/E2e); D-Bus activation also works,
        // session start guarantees agent registration.
        mk("portal", &["markhor-portal"]),
        mk("launcher", &["markhor-launcher"]),
        mk("clipboard", &["markhor-clipboard"]),
        mk("widgets", &["markhor-widgets"]),
        mk_opt("stickies", &["markhor-stickies"]),
    ]
}

/// Load components from ~/.config/markhor/session.toml:
/// `components = ["markhor-wm", "markhor-panel", ...]` (binary names) or the default.
pub fn load_components() -> Vec<Component> {
    let v = markhor_core::read_toml_json(&markhor_core::config_file("session.toml"));
    if let Some(arr) = v.get("components").and_then(|c| c.as_array()) {
        let list: Vec<Component> = arr
            .iter()
            .filter_map(|item| {
                item.as_str().map(|name| Component {
                    name: name.trim_start_matches("markhor-").to_string(),
                    exec: vec![name.to_string()],
                    restart: true,
                })
            })
            .collect();
        if !list.is_empty() {
            return list;
        }
    }
    default_components()
}

/// Load plugin specs from ~/.config/markhor/plugins.toml:
/// `plugins = [{ name = "hello", command = "markhor-plugin-hello" }, ...]`.
/// Plugins are separate processes supervised by the session; they talk
/// back over the "session" IPC socket (register-plugin / plugins).
pub fn load_plugins() -> Vec<Component> {
    let v = markhor_core::read_toml_json(&markhor_core::config_file("plugins.toml"));
    let mut out = Vec::new();
    if let Some(arr) = v.get("plugins").and_then(|c| c.as_array()) {
        for item in arr {
            let name = item.get("name").and_then(|n| n.as_str()).unwrap_or("plugin");
            let command = match item.get("command").and_then(|c| c.as_str()) {
                Some(c) => c.to_string(),
                None => continue,
            };
            out.push(Component {
                name: format!("plugin-{}", name),
                exec: vec![
                    "env".to_string(),
                    format!("MARKHOR_PLUGIN_NAME={}", name),
                    command,
                ],
                restart: true,
            });
        }
    }
    out
}

/// One XDG autostart entry as Settings > Login Items
/// shows it (v0.0.155). The user dir shadows the system
/// dir by file name (XDG convention): a user copy with
/// Hidden=true disables a system entry, which is exactly
/// what the toggle writes.
#[derive(Debug, Clone)]
pub struct AutostartEntry {
    /// .desktop file name (identity / shadowing key).
    pub file: String,
    /// Name= label (falls back to the file stem).
    pub label: String,
    pub exec: Vec<String>,
    pub enabled: bool,
    /// True when the winning copy lives in the user dir.
    pub user_copy: bool,
    /// v0.0.233 (audit E2.4): why this entry does not
    /// run in an Markhor session even when enabled —
    /// OnlyShowIn/NotShowIn mismatch or a foreign agent
    /// Markhor replaces. Shown in Login Items as
    /// "hidden in Markhor" instead of silently dropped.
    pub hidden_reason: Option<String>,
    /// TryExec= guard: when the named binary is not
    /// installed the entry must not run at all (the
    /// spec's whole point) instead of failing at login.
    pub try_exec: Option<String>,
}

/// Foreign session agents Markhor replaces with its own
/// mac-style surfaces (audit E2.1): each brings a GTK
/// tray/dialog and races ours for the same D-Bus role.
/// Matched on .desktop file stem or Exec basename.
pub const FOREIGN_AGENTS: &[(&str, &str)] = &[
    ("nm-applet", "replaced by Markhor"),
    ("blueman-applet", "replaced by Markhor"),
    ("blueman", "replaced by Markhor"),
    // markhor-secrets is Markhor's own Secret Service
    // (org.freedesktop.secrets); gnome-keyring would race
    // it for the bus name.
    ("gnome-keyring", "replaced by Markhor"),
    ("gnome-keyring-daemon", "replaced by Markhor"),
    ("update-notifier", "replaced by Markhor"),
    ("gnome-software", "replaced by Markhor"),
    ("xfce4-power-manager", "replaced by Markhor"),
    ("mate-power-manager", "replaced by Markhor"),
    ("notification-daemon", "replaced by Markhor"),
    ("xfce4-notifyd", "replaced by Markhor"),
    ("dunst", "replaced by Markhor"),
    ("mako", "replaced by Markhor"),
    // Foreign desktop shells from the user's other session
    // (2026-12-29: background non-closable windows on login).
    // xfdesktop/xfce4-panel/xfsettingsd autostarted into
    // Markhor draw a second desktop/panel with no close
    // button and fight the WM/panel for struts and focus.
    ("xfdesktop", "replaced by Markhor"),
    ("xfce4-panel", "replaced by Markhor"),
    ("xfsettingsd", "replaced by Markhor"),
    ("xfwm4", "replaced by Markhor"),
    ("xfce4-session", "replaced by Markhor"),
    ("caja", "replaced by Markhor"),
    ("nemo-desktop", "replaced by Markhor"),
    ("pcmanfm", "replaced by Markhor"),
];

/// Foreign screen lockers / screensavers (2026-12-29 owner
/// defect: a light-locker window on login with no way to
/// close it). Markhor has its own lock (markhor-lock) and
/// saver; a second locker autostarted from the user's XFCE
/// setup can grab the screen, strand an override-redirect
/// window, or lock behind Markhor's back. Suppressed by
/// .desktop stem AND by any Exec token basename, so wrappers
/// (`sh -c light-locker`, absolute paths, flags) cannot slip
/// one through. Deliberately NOT here: ibus-daemon and
/// indicator helpers — input methods must keep working
/// (Urdu/Arabic input depends on ibus) and indicators are
/// D-Bus services that draw no window of their own; the
/// tray applets that DO draw (nm-applet, blueman) are
/// already in FOREIGN_AGENTS above.
pub const SCREEN_LOCKERS: &[&str] = &[
    "light-locker",
    "xfce4-screensaver",
    "gnome-screensaver",
    "xscreensaver",
    "mate-screensaver",
    "cinnamon-screensaver",
    "kscreenlocker",
    "kscreenlocker_greet",
    "xss-lock",
    "i3lock",
    "slock",
    "swaylock",
    "hyprlock",
    "betterlockscreen",
];

/// Why an autostart entry must not run in Markhor, or
/// None when it may. Pure; `desktop` is the session's
/// XDG_CURRENT_DESKTOP value ("Markhor").
pub fn autostart_hidden_reason(
    file: &str, exec: &[String],
    only_show_in: Option<&str>, not_show_in: Option<&str>,
    desktop: &str,
) -> Option<String> {
    let listed = |v: Option<&str>| -> Vec<String> {
        v.unwrap_or("").split(';')
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty()).collect()
    };
    let only = listed(only_show_in);
    if !only.is_empty() && !only.iter().any(|d| d == desktop) {
        return Some(format!("only for {}", only.join(", ")));
    }
    let not = listed(not_show_in);
    if not.iter().any(|d| d == desktop) {
        return Some(format!("hidden in {}", desktop));
    }
    let stem = file.trim_end_matches(".desktop");
    let exe = exec.first()
        .map(|e| e.rsplit('/').next().unwrap_or(e).to_string())
        .unwrap_or_default();
    // Screen lockers first, with their own reason: matched on
    // the stem (incl. light-locker-settings style suffixes is
    // NOT wanted — settings UIs are harmless and stay; only
    // the daemon names below, exact or stem-prefixed by the
    // daemon name + "-") and on any Exec token basename.
    for name in SCREEN_LOCKERS {
        let stem_hit = stem == *name
            || (stem.starts_with(&format!("{}-", name))
                && !stem.ends_with("-settings"));
        // Any Exec token, and any word inside a token: a
        // wrapper's `sh -c "/usr/bin/light-locker --flag"`
        // carries the daemon inside one quoted string.
        let exec_hit = exec.iter().any(|t| {
            t.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-')))
                .any(|w| w.rsplit('/').next().unwrap_or(w) == *name)
        });
        if stem_hit || exec_hit {
            return Some(format!(
                "screen locker suppressed ({name}): Markhor has its own lock"));
        }
    }
    for (name, why) in FOREIGN_AGENTS {
        if stem == *name || stem.starts_with(&format!("{}-", name))
            || exe == *name
        {
            return Some((*why).to_string());
        }
    }
    None
}

fn parse_autostart_file(path: &std::path::Path, file: &str, user_copy: bool)
    -> Option<AutostartEntry>
{
    let text = std::fs::read_to_string(path).ok()?;
    let mut label = None;
    let mut try_exec = None;
    let mut exec = Vec::new();
    let mut only_show_in = None;
    let mut not_show_in = None;
    for line in text.lines() {
        if label.is_none() {
            if let Some(v) = line.strip_prefix("Name=") {
                label = Some(v.trim().to_string());
            }
        }
        if try_exec.is_none() {
            if let Some(v) = line.strip_prefix("TryExec=") {
                try_exec = Some(v.trim().to_string());
            }
        }
        if let Some(v) = line.strip_prefix("OnlyShowIn=") {
            only_show_in = Some(v.trim().to_string());
        }
        if let Some(v) = line.strip_prefix("NotShowIn=") {
            not_show_in = Some(v.trim().to_string());
        }
        if exec.is_empty() {
            if let Some(v) = line.strip_prefix("Exec=") {
                // S1-011: quote-aware (Exec=/bin/sh -c "a b").
                exec = markhor_core::apps::tokenise_exec(v.trim())
                    .into_iter().filter(|t| !(t.starts_with('%') && t.len() == 2)).collect();
            }
        }
    }
    if exec.is_empty() {
        return None;
    }
    // R195: key-anchored parse — substring matched a
    // Comment/Name mentioning Hidden=true and missed
    // "Hidden = true" spacing entirely.
    let key_is = |key: &str, val: &str| text.lines().any(|l| {
        l.split_once('=').map(|(k, v)| {
            k.trim() == key && v.trim().eq_ignore_ascii_case(val)
        }).unwrap_or(false)
    });
    let enabled = !key_is("Hidden", "true")
        && !key_is("X-GNOME-Autostart-enabled", "false");
    let hidden_reason = autostart_hidden_reason(
        file, &exec, only_show_in.as_deref(),
        not_show_in.as_deref(), "Markhor");
    Some(AutostartEntry {
        file: file.to_string(),
        label: label.unwrap_or_else(|| file.trim_end_matches(".desktop").to_string()),
        exec,
        enabled,
        user_copy,
        hidden_reason,
        try_exec,
    })
}

/// All autostart entries from explicit dirs (user first,
/// shadowing by file name), sorted by label. Split out
/// for unit tests.
pub fn autostart_entries_in(
    user_dir: Option<&std::path::Path>, sys_dir: &std::path::Path,
) -> Vec<AutostartEntry> {
    let mut out: Vec<AutostartEntry> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let dirs: Vec<(std::path::PathBuf, bool)> = user_dir
        .map(|d| (d.to_path_buf(), true)).into_iter()
        .chain(std::iter::once((sys_dir.to_path_buf(), false)))
        .collect();
    for (dir, user_copy) in dirs {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            let mut names: Vec<String> = entries.flatten()
                .map(|e| e.file_name().to_string_lossy().to_string())
                .filter(|n| n.ends_with(".desktop"))
                .collect();
            names.sort();
            for name in names {
                if !seen.insert(name.clone()) {
                    continue;
                }
                if let Some(e) = parse_autostart_file(&dir.join(&name), &name, user_copy) {
                    out.push(e);
                }
            }
        }
    }
    out.sort_by(|a, b| a.label.to_lowercase().cmp(&b.label.to_lowercase()));
    out
}

pub fn autostart_entries() -> Vec<AutostartEntry> {
    let user = std::env::var("HOME")
        .map(|h| std::path::PathBuf::from(format!("{}/.config/autostart", h))).ok();
    autostart_entries_in(user.as_deref(), std::path::Path::new("/etc/xdg/autostart"))
}

/// Persist a Login Items toggle: write the user-dir copy
/// with Hidden flipped, preserving Name/Exec (v0.0.155).
/// The session honours it at next login via
/// autostart_commands (user copy shadows system).
pub fn set_autostart_enabled(
    home: &std::path::Path, entry: &AutostartEntry, enabled: bool,
) -> std::io::Result<()> {
    let dir = home.join(".config/autostart");
    std::fs::create_dir_all(&dir)?;
    // R195: quote Exec tokens with spaces/quotes so the
    // toggle rewrite does not split one argument in two.
    let exec_line = entry.exec.iter().map(|t| {
        if t.is_empty() || t.chars().any(|c| c.is_whitespace() || c == '"') {
            format!("\"{}\"", t.replace('\\', "\\\\").replace('"', "\\\""))
        } else {
            t.clone()
        }
    }).collect::<Vec<_>>().join(" ");
    let text = format!(
        "[Desktop Entry]\nType=Application\nName={}\nExec={}\nHidden={}\nX-GNOME-Autostart-enabled={}\n",
        entry.label,
        exec_line,
        if enabled { "false" } else { "true" },
        if enabled { "true" } else { "false" },
    );
    markhor_core::write_atomic(&dir.join(&entry.file), &text)
}

/// Parse XDG autostart .desktop files (~/.config/autostart and
/// /etc/xdg/autostart), returning Exec command lines to spawn.
/// Entries with Hidden=true or X-GNOME-Autostart-enabled=false are skipped.
pub fn autostart_commands() -> Vec<(String, Vec<String>)> {
    autostart_entries().into_iter()
        .filter(|e| e.enabled && e.hidden_reason.is_none())
        .filter(|e| e.try_exec.as_deref()
            .map(markhor_core::apps::exe_exists).unwrap_or(true))
        // Item N1: the polkit authentication agent is
        // started explicitly by markhor-session; its autostart
        // .desktop would launch a SECOND agent whose
        // registration fails (proven by the N1 VPS proof).
        .filter(|e| !((e.file.starts_with("polkit-")
            && e.file.contains("authentication-agent"))
            || e.file == "lxpolkit.desktop"
            // v0.0.230: our own agent is started (and
            // supervised) explicitly by markhor-session; its
            // autostart entry exists for session managers
            // that are not markhor-session.
            || e.file == "markhor-polkit-agent.desktop"))
        // The human Name= label travels with the argv:
        // a failure must never be reported under the
        // raw program name ("Could not open sh").
        .map(|e| (e.label, e.exec))
        .collect()
}

/// Supervisor restart policy (v0.0.15 item Q1).
///
/// The incident that forced this: the X server died under a live
/// RDP session and the supervisor respawned every component the
/// instant it exited — ~60,000 restarts, each logging a line,
/// .xsession-errors grown to 1.4 MB, a white screen and a spinning
/// CPU. Restarts now back off exponentially and stop after a
/// bounded run of consecutive instant failures, so a dead display
/// (or a component that can never start) costs a handful of log
/// lines, not thousands.
pub mod restart {
    use std::time::Duration;

    /// A component that stayed up at least this long was healthy;
    /// its exit resets the failure streak.
    pub const HEALTHY_RUNTIME: Duration = Duration::from_secs(60);
    /// Consecutive instant failures after which the supervisor
    /// gives up on a component. With the backoff schedule below
    /// (0.5+1+2+5+10×5 s) ten failures span about a minute.
    pub const MAX_CONSECUTIVE_FAILURES: u32 = 10;

    /// Delay before the restart that follows failure number
    /// `failures` (1-based): 0.5 s, 1 s, 2 s, 5 s, then 10 s cap.
    pub fn backoff_delay(failures: u32) -> Duration {
        match failures {
            0 | 1 => Duration::from_millis(500),
            2 => Duration::from_secs(1),
            3 => Duration::from_secs(2),
            4 => Duration::from_secs(5),
            _ => Duration::from_secs(10),
        }
    }

    #[derive(Debug, PartialEq, Eq)]
    pub enum Decision {
        RestartAfter(Duration),
        GiveUp,
    }

    #[derive(Debug, Default)]
    pub struct RestartPolicy {
        failures: u32,
    }

    impl RestartPolicy {
        pub fn new() -> Self {
            Self { failures: 0 }
        }

        pub fn failures(&self) -> u32 {
            self.failures
        }

        /// Record one exit (or failed spawn, runtime zero) and
        /// decide what happens next.
        pub fn on_exit(&mut self, runtime: Duration) -> Decision {
            if runtime >= HEALTHY_RUNTIME {
                self.failures = 0;
                return Decision::RestartAfter(Duration::ZERO);
            }
            self.failures += 1;
            if self.failures >= MAX_CONSECUTIVE_FAILURES {
                Decision::GiveUp
            } else {
                Decision::RestartAfter(backoff_delay(self.failures))
            }
        }
    }
}

/// Periodic alarm checker (calendar reminders / reminders due
/// times / clock alarms).
///
/// Each of those apps already knows how to fire what is due —
/// `markhor-calendar --check`, `markhor-reminders --check` and
/// `markhor-clock --check` run one headless pass and exit, persisting
/// their notified/fired markers so nothing fires twice — but
/// until now the pass only ran from inside the open app window,
/// so an alarm whose app was closed never fired. The supervisor
/// now spawns the three `--check` passes on a schedule (see
/// markhor-session's main loop): fire-and-forget, never supervised,
/// never restarted. This module is the pure schedule decision so
/// it can be unit-tested without a session.
pub mod alarm {
    use std::time::Duration;

    /// Apps whose headless `--check` pass the session runs.
    pub const CHECKERS: &[&str] = &["markhor-calendar", "markhor-reminders", "markhor-clock"];

    /// Default seconds between check rounds when session.toml
    /// has no `alarm_check_secs` token. Well under the apps'
    /// minute-granularity fire windows, cheap enough (three
    /// short-lived processes) to run all session.
    pub const DEFAULT_INTERVAL_SECS: u64 = 30;
    /// Delay before the first round after login, so an alarm
    /// that came due while logged out fires promptly instead of
    /// waiting a full interval — but after the shell components
    /// (markhor-notify included) have had a moment to come up.
    pub const FIRST_CHECK_DELAY: Duration = Duration::from_secs(5);
    /// Token clamp: below this the spawn churn costs more than
    /// the minute-granularity alarms can gain; above this an
    /// "at time" reminder could land visibly late.
    pub const MIN_INTERVAL_SECS: u64 = 5;
    pub const MAX_INTERVAL_SECS: u64 = 3600;
    /// A `--check` pass is a store read plus at most a few
    /// notifications; one still running after this is hung
    /// (e.g. on a wedged notify socket) and is killed so it
    /// cannot suppress every later round for that app.
    pub const CHECK_TIMEOUT: Duration = Duration::from_secs(60);

    /// Interval from the session.toml `alarm_check_secs` token:
    /// missing/garbage → default, `0` (or negative) → checker
    /// disabled, otherwise clamped to
    /// [MIN_INTERVAL_SECS, MAX_INTERVAL_SECS].
    pub fn interval_from_token(token: Option<f64>) -> Option<Duration> {
        match token {
            None => Some(Duration::from_secs(DEFAULT_INTERVAL_SECS)),
            Some(v) if !v.is_finite() => Some(Duration::from_secs(DEFAULT_INTERVAL_SECS)),
            Some(v) if v <= 0.0 => None,
            Some(v) => Some(Duration::from_secs(
                (v.round() as u64).clamp(MIN_INTERVAL_SECS, MAX_INTERVAL_SECS),
            )),
        }
    }

    /// Read the token fresh (Settings-style live apply, like the
    /// lock idle tokens): editing session.toml changes the
    /// cadence — or disables the checker — without a relogin.
    pub fn check_interval() -> Option<Duration> {
        let v = markhor_core::read_toml_json(&markhor_core::config_file("session.toml"));
        interval_from_token(v.get("alarm_check_secs").and_then(|x| x.as_f64()))
    }

    /// Pure schedule decision. `elapsed` is time since session
    /// start, `last_run` the elapsed value at the previous
    /// round (None before the first). First round is due at
    /// FIRST_CHECK_DELAY; later rounds one interval after the
    /// previous round started, however long the loop was busy
    /// in between (a late round runs once, never catches up in
    /// a burst).
    pub fn due(elapsed: Duration, last_run: Option<Duration>, interval: Duration) -> bool {
        match last_run {
            None => elapsed >= FIRST_CHECK_DELAY,
            Some(last) => elapsed >= last.saturating_add(interval),
        }
    }
}

/// Session-end sweep matching (2026-12-14 orphan incident):
/// user apps are launched by the dock/launcher, not supervised
/// here, so logout/display-loss must also terminate the markhor-*
/// processes belonging to THIS session — identified by exe
/// basename and an exact DISPLAY match (screen suffix
/// normalised), never by name alone, so another session of
/// the same user on a different display is untouched.
/// markhor-session itself is excluded. Pure; unit-tested.
pub mod sweep {
    fn normalise_display(d: &str) -> &str {
        // ":10.0" and ":10" are the same display.
        match d.rsplit_once('.') {
            Some((head, screen)) if screen.chars().all(|c| c.is_ascii_digit()) && head.contains(':') => head,
            _ => d,
        }
    }

    pub fn is_session_app(exe_name: &str, display_env: Option<&str>, our_display: &str) -> bool {
        if !exe_name.starts_with("markhor-") || exe_name == "markhor-session" {
            return false;
        }
        match display_env {
            Some(d) => normalise_display(d.trim()) == normalise_display(our_display.trim()),
            None => false,
        }
    }
}

/// Login-time application of the Settings host-system choices
/// (v0.0.216, closing the v0.0.214 honest limit): Settings →
/// Keyboard persists layout/variant to keyboard.toml and
/// Settings → Language & Region persists locale/lang to
/// language.toml, both claiming the session applies them at
/// login — until now nothing read them back. Pure parsing /
/// validation / command-and-env construction; the supervisor
/// (main.rs) runs the command and sets the env before spawning
/// any component, so every child inherits the language.
pub mod login {
    use serde_json::Value;

    /// A saved keyboard choice ready for setxkbmap.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct KeyboardChoice {
        pub layout: String,
        /// Empty = the layout's default variant.
        pub variant: String,
    }

    /// xkb layout/variant codes are plain tokens (`us`, `de`,
    /// `dvorak`, `nodeadkeys`). Anything else — whitespace, a
    /// leading dash (setxkbmap option injection from a
    /// hand-edited file), shell punctuation, a comma list
    /// Settings never writes — is rejected, never passed on.
    fn valid_xkb_code(s: &str) -> bool {
        !s.is_empty()
            && s.len() <= 32
            && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
            && !s.starts_with('-')
    }

    /// Parse keyboard.toml. `None` = nothing saved (leave the
    /// system layout alone). `Some(Err(..))` = saved but
    /// invalid, with the reason for the session log. A variant
    /// saved without a layout means Settings applied it on the
    /// implicit `us` layout (its variant picker defaults the
    /// same way), so mirror that instead of dropping it.
    pub fn keyboard_choice(kv: &Value) -> Option<Result<KeyboardChoice, String>> {
        let layout = kv.get("layout").and_then(|v| v.as_str()).unwrap_or("").trim();
        let variant = kv.get("variant").and_then(|v| v.as_str()).unwrap_or("").trim();
        if layout.is_empty() && variant.is_empty() {
            return None;
        }
        let layout = if layout.is_empty() { "us" } else { layout };
        if !valid_xkb_code(layout) {
            return Some(Err(format!("invalid layout {:?}", layout)));
        }
        if !variant.is_empty() && !valid_xkb_code(variant) {
            return Some(Err(format!("invalid variant {:?}", variant)));
        }
        Some(Ok(KeyboardChoice {
            layout: layout.to_string(),
            variant: variant.to_string(),
        }))
    }

    /// setxkbmap argv, same positional shape Settings uses when
    /// applying immediately: `setxkbmap <layout> [<variant>]`.
    pub fn setxkbmap_args(choice: &KeyboardChoice) -> Vec<String> {
        if choice.variant.is_empty() {
            vec![choice.layout.clone()]
        } else {
            vec![choice.layout.clone(), choice.variant.clone()]
        }
    }

    /// Locale names from `locale -a` (`en_US.utf8`,
    /// `ur_PK.utf8`, `C.UTF-8`, `de_DE@euro`). Reject anything
    /// with whitespace/control/punctuation outside that shape.
    fn valid_locale(s: &str) -> bool {
        !s.is_empty()
            && s.len() <= 64
            && !s.starts_with('-')
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '@'))
    }

    /// Parse language.toml (`locale`, falling back to the `lang`
    /// mirror Settings writes alongside it). Same None/Err
    /// contract as `keyboard_choice`.
    pub fn language_choice(kv: &Value) -> Option<Result<String, String>> {
        let loc = kv
            .get("locale")
            .and_then(|v| v.as_str())
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .or_else(|| {
                kv.get("lang")
                    .and_then(|v| v.as_str())
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
            })?;
        if valid_locale(loc) {
            Some(Ok(loc.to_string()))
        } else {
            Some(Err(format!("invalid locale {:?}", loc)))
        }
    }

    /// Env pairs for a saved locale: LANG verbatim (the export
    /// Settings promises), plus LANGUAGE as the GNU priority
    /// list derived from it (`ur_PK.utf8` -> `ur_PK:ur`;
    /// codeset/modifier stripped). C/POSIX get LANG only —
    /// LANGUAGE has no meaning there. No LC_* is touched: no
    /// such convention exists in Settings or the session, and
    /// an inherited LC_ALL keeps overriding, as before.
    pub fn language_env(locale: &str) -> Vec<(String, String)> {
        let mut env = vec![("LANG".to_string(), locale.to_string())];
        let base = locale
            .split(['.', '@'])
            .next()
            .unwrap_or("")
            .trim();
        if !base.is_empty() && base != "C" && base != "POSIX" {
            let language = match base.split_once('_') {
                Some((lang, _)) if !lang.is_empty() => format!("{}:{}", base, lang),
                _ => base.to_string(),
            };
            env.push(("LANGUAGE".to_string(), language));
        }
        env
    }

    /// Night Mode choice (v0.0.217): Control Hub persists
    /// `night_mode` in control.toml (v0.0.213) and applies the
    /// warm gamma immediately, but nothing re-applied it at
    /// login, so after a relogin the tile showed On over a
    /// neutral display. Same sources/precedence as
    /// markhor-control's `night_mode_on`: control.toml wins, a
    /// legacy pre-v0.0.213 theme.toml value is honoured until
    /// the next toggle writes control.toml. A non-boolean
    /// value counts as absent in that file (mirroring
    /// markhor-control's `as_bool()` reads), so a corrupt
    /// control.toml cannot mask a valid legacy theme value.
    /// Returns the choice plus the file it came from (for the
    /// session log); `None` = saved nowhere.
    pub fn night_mode_choice(
        control: &Value,
        theme: &Value,
    ) -> Option<(bool, &'static str)> {
        if let Some(on) = control.get("night_mode").and_then(|v| v.as_bool()) {
            return Some((on, "control.toml"));
        }
        theme
            .get("night_mode")
            .and_then(|v| v.as_bool())
            .map(|on| (on, "theme.toml"))
    }

    /// First connected output in `xrandr` output — exactly
    /// markhor-control's selection in `set_night_mode` (first line
    /// containing " connected", first whitespace token), so
    /// the login re-apply warms the same output the toggle
    /// did. (" disconnected" does not contain " connected":
    /// the character before "connected" there is 's'.)
    pub fn first_connected_output(xrandr_text: &str) -> Option<String> {
        xrandr_text
            .lines()
            .find(|l| l.contains(" connected"))
            .and_then(|l| l.split_whitespace().next().map(|s| s.to_string()))
    }

    /// xrandr argv that applies Night Mode to `output`, same
    /// shape and shared markhor_core values as markhor-control's toggle.
    pub fn night_mode_xrandr_args(output: &str) -> Vec<String> {
        vec![
            "--output".to_string(),
            output.to_string(),
            "--gamma".to_string(),
            markhor_core::NIGHT_MODE_GAMMA.to_string(),
            "--brightness".to_string(),
            markhor_core::NIGHT_MODE_BRIGHTNESS.to_string(),
        ]
    }
    /// Pointer acceleration profile choice (v0.0.219):
    /// Settings -> Mouse applies the libinput accel profile
    /// live via xinput but persisted nothing, so a relogin or
    /// replug silently reset the device to the libinput
    /// adaptive default and the user's Flat choice was lost.
    /// Settings now persists `accel_profile` in mouse.toml on
    /// a successful apply; the session re-applies it at login.
    /// Same None/Err contract as `keyboard_choice`: only the
    /// two values Settings offers are valid, anything else in
    /// a hand-edited file is rejected, never passed to xinput.
    pub fn accel_profile_choice(kv: &Value) -> Option<Result<String, String>> {
        let v = kv.get("accel_profile")?.as_str().map(|s| s.trim())?;
        if v.is_empty() {
            return None;
        }
        match v {
            "adaptive" | "flat" => Some(Ok(v.to_string())),
            other => Some(Err(format!("invalid accel_profile {:?}", other))),
        }
    }

    /// Pointer device ids from `xinput list` — same selection
    /// as Settings' parser (lines mentioning "pointer", the
    /// `id=N` token), ids only. Non-numeric ids are dropped:
    /// they go straight into an xinput argv.
    pub fn parse_xinput_pointer_ids(text: &str) -> Vec<String> {
        text.lines()
            .filter(|l| l.contains("pointer"))
            .filter_map(|l| {
                let id = l.split("id=").nth(1)?.split_whitespace().next()?;
                if !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()) {
                    Some(id.to_string())
                } else {
                    None
                }
            })
            .collect()
    }

    /// xinput argv that applies `profile` to device `id`,
    /// same property and value pair Settings uses live
    /// (adaptive = 1,0; flat = 0,1).
    pub fn accel_set_prop_args(id: &str, profile: &str) -> Vec<String> {
        let (a, b) = if profile == "flat" { ("0", "1") } else { ("1", "0") };
        vec![
            "set-prop".to_string(),
            id.to_string(),
            "libinput Accel Profile Enabled".to_string(),
            a.to_string(),
            b.to_string(),
        ]
    }
}

pub fn session_value(components: &[Component]) -> Value {
    Value::Array(
        components
            .iter()
            .map(|c| Value::String(c.name.clone()))
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn autostart_only_not_show_in_and_foreign_agents() {
        let ex = |v: &str| vec![v.to_string()];
        // OnlyShowIn=GNOME; must not run in Markhor.
        assert!(autostart_hidden_reason("nm-applet.desktop",
            &ex("nm-applet"), Some("GNOME;Unity;"), None, "Markhor").is_some());
        // OnlyShowIn=Markhor runs; no restriction runs.
        assert!(autostart_hidden_reason("mine.desktop",
            &ex("mine"), Some("Markhor;"), None, "Markhor").is_none());
        assert!(autostart_hidden_reason("mine.desktop",
            &ex("mine"), None, None, "Markhor").is_none());
        // NotShowIn=Markhor hidden.
        assert!(autostart_hidden_reason("mine.desktop",
            &ex("mine"), None, Some("Markhor;KDE;"), "Markhor").is_some());
        // Foreign agents denied even without OnlyShowIn,
        // by file stem and by Exec basename.
        for f in ["blueman.desktop", "gnome-keyring.desktop",
                  "update-notifier.desktop", "nm-applet.desktop"] {
            assert!(autostart_hidden_reason(f, &ex("whatever"),
                None, None, "Markhor").is_some(), "{}", f);
        }
        assert!(autostart_hidden_reason("custom.desktop",
            &ex("/usr/bin/blueman-applet"), None, None, "Markhor").is_some());
        // Keyring: replaced by markhor-secrets (own
        // Secret Service), so gnome-keyring is hidden.
        let why = autostart_hidden_reason("gnome-keyring.desktop",
            &ex("gnome-keyring-daemon"), None, None, "Markhor").unwrap();
        assert!(why.contains("replaced by Markhor"), "{}", why);
        // Our own entries run.
        assert!(autostart_hidden_reason("markhor-polkit-agent.desktop",
            &ex("markhor-polkit-agent"), Some("Markhor;"), None, "Markhor").is_none());
    }

    #[test]
    fn autostart_screen_lockers_suppressed_ibus_kept() {
        // 2026-12-29: light-locker (and friends) autostarted
        // from the user's XFCE setup stranded a non-closable
        // window on Markhor login. Every locker is hidden
        // with a logged reason, by stem and by Exec token.
        let ex = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        for (file, exec) in [
            ("light-locker.desktop", ex(&["light-locker"])),
            ("xfce4-screensaver.desktop", ex(&["xfce4-screensaver"])),
            ("org.gnome.ScreenSaver.desktop", ex(&["gnome-screensaver"])),
            ("xscreensaver.desktop", ex(&["xscreensaver", "-no-splash"])),
            ("mate-screensaver.desktop", ex(&["mate-screensaver"])),
            // Wrapper / absolute path cannot slip one through.
            ("custom.desktop", ex(&["/bin/sh", "-c", "/usr/bin/light-locker --lock-after-screensaver=5"])),
            ("custom2.desktop", ex(&["xss-lock", "--", "i3lock"])),
        ] {
            let why = autostart_hidden_reason(file, &exec, None, None, "Markhor")
                .unwrap_or_else(|| panic!("{file} must be suppressed"));
            assert!(why.contains("screen locker suppressed"), "{file}: {why}");
            assert!(why.contains("own lock"), "{file}: {why}");
        }
        // Foreign XFCE shell pieces draw non-closable
        // background windows; suppressed as replaced.
        for f in ["xfdesktop.desktop", "xfce4-panel.desktop", "xfsettingsd.desktop"] {
            assert!(autostart_hidden_reason(f, &ex(&["whatever"]), None, None, "Markhor").is_some(), "{f}");
        }
        // Input methods and ordinary apps still run: ibus
        // must never be suppressed (Urdu/Arabic input), and
        // a locker's settings UI is harmless.
        assert!(autostart_hidden_reason("ibus.desktop",
            &ex(&["ibus-daemon", "--xim"]), None, None, "Markhor").is_none());
        assert!(autostart_hidden_reason("light-locker-settings.desktop",
            &ex(&["light-locker-settings"]), None, None, "Markhor").is_none());
        assert!(autostart_hidden_reason("chat.desktop",
            &ex(&["chat"]), None, None, "Markhor").is_none());
    }

    #[test]
    fn backoff_schedule_and_cap() {
        use restart::*;
        use std::time::Duration;
        assert_eq!(backoff_delay(1), Duration::from_millis(500));
        assert_eq!(backoff_delay(2), Duration::from_secs(1));
        assert_eq!(backoff_delay(3), Duration::from_secs(2));
        assert_eq!(backoff_delay(4), Duration::from_secs(5));
        assert_eq!(backoff_delay(5), Duration::from_secs(10));
        assert_eq!(backoff_delay(99), Duration::from_secs(10));
    }

    #[test]
    fn crash_loop_gives_up_bounded() {
        use restart::*;
        use std::time::Duration;
        let mut p = RestartPolicy::new();
        // Instant exits: 9 restarts with growing delays, the 10th
        // consecutive failure gives up. Total delay across the
        // streak is about a minute, never a spin.
        let mut total = Duration::ZERO;
        for i in 1..MAX_CONSECUTIVE_FAILURES {
            match p.on_exit(Duration::from_millis(10)) {
                Decision::RestartAfter(d) => total += d,
                Decision::GiveUp => panic!("gave up early at failure {}", i),
            }
        }
        assert_eq!(p.on_exit(Duration::from_millis(10)), Decision::GiveUp);
        assert_eq!(p.failures(), MAX_CONSECUTIVE_FAILURES);
        assert!(total >= Duration::from_secs(50) && total <= Duration::from_secs(70));
    }

    #[test]
    fn healthy_runtime_resets_streak() {
        use restart::*;
        use std::time::Duration;
        let mut p = RestartPolicy::new();
        for _ in 0..5 {
            p.on_exit(Duration::from_millis(10));
        }
        assert_eq!(p.failures(), 5);
        // Ran healthily past the threshold: streak cleared and the
        // restart is immediate.
        assert_eq!(
            p.on_exit(HEALTHY_RUNTIME + Duration::from_secs(1)),
            Decision::RestartAfter(Duration::ZERO)
        );
        assert_eq!(p.failures(), 0);
        // And a later crash starts the schedule from the bottom.
        assert_eq!(
            p.on_exit(Duration::from_millis(10)),
            Decision::RestartAfter(Duration::from_millis(500))
        );
    }

    #[test]
    fn alarm_first_check_prompt_then_interval() {
        use alarm::*;
        use std::time::Duration;
        let iv = Duration::from_secs(30);
        // Nothing before the first-check delay, due at it.
        assert!(!due(Duration::ZERO, None, iv));
        assert!(!due(FIRST_CHECK_DELAY - Duration::from_millis(1), None, iv));
        assert!(due(FIRST_CHECK_DELAY, None, iv));
        assert!(due(Duration::from_secs(600), None, iv));
        // Later rounds: one interval after the previous round.
        let last = Some(FIRST_CHECK_DELAY);
        assert!(!due(
            FIRST_CHECK_DELAY + iv - Duration::from_millis(1),
            last,
            iv
        ));
        assert!(due(FIRST_CHECK_DELAY + iv, last, iv));
        // A long stall (suspend, busy loop) makes exactly one
        // round due; the caller records that round as last_run,
        // so there is no catch-up burst.
        assert!(due(FIRST_CHECK_DELAY + iv * 100, last, iv));
        assert!(!due(
            FIRST_CHECK_DELAY + iv * 100 + Duration::from_secs(1),
            Some(FIRST_CHECK_DELAY + iv * 100),
            iv
        ));
    }

    #[test]
    fn alarm_interval_token_default_disable_clamp() {
        use alarm::*;
        use std::time::Duration;
        assert_eq!(
            interval_from_token(None),
            Some(Duration::from_secs(DEFAULT_INTERVAL_SECS))
        );
        assert_eq!(
            interval_from_token(Some(f64::NAN)),
            interval_from_token(None)
        );
        // 0 / negative disables the checker entirely.
        assert_eq!(interval_from_token(Some(0.0)), None);
        assert_eq!(interval_from_token(Some(-5.0)), None);
        // In-range values pass through (rounded); extremes clamp.
        assert_eq!(interval_from_token(Some(45.0)), Some(Duration::from_secs(45)));
        assert_eq!(
            interval_from_token(Some(1.0)),
            Some(Duration::from_secs(MIN_INTERVAL_SECS))
        );
        assert_eq!(
            interval_from_token(Some(86_400.0)),
            Some(Duration::from_secs(MAX_INTERVAL_SECS))
        );
        // The three apps with a headless --check pass.
        assert_eq!(CHECKERS, ["markhor-calendar", "markhor-reminders", "markhor-clock"]);
    }

    #[test]
    fn sweep_matches_only_this_sessions_markhor_apps() {
        use sweep::is_session_app;
        // This session's apps match, screen suffix normalised.
        assert!(is_session_app("markhor-calendar", Some(":10"), ":10"));
        assert!(is_session_app("markhor-calendar", Some(":10.0"), ":10"));
        assert!(is_session_app("markhor-files", Some(":10"), ":10.0"));
        // Another session (different display) is untouched.
        assert!(!is_session_app("markhor-calendar", Some(":11"), ":10"));
        // No DISPLAY in env: not ours to kill.
        assert!(!is_session_app("markhor-calendar", None, ":10"));
        // Non-Markhor processes and the supervisor itself excluded.
        assert!(!is_session_app("firefox", Some(":10"), ":10"));
        assert!(!is_session_app("markhor-session", Some(":10"), ":10"));
    }

    #[test]
    fn defaults_include_core_shell() {
        let comps = default_components();
        let names: Vec<&str> = comps.iter().map(|c| c.name.as_str()).collect();
        assert!(names.contains(&"wm"));
        assert!(names.contains(&"panel"));
        assert!(names.contains(&"dock"));
        assert!(names.contains(&"launcher"));
    }

    #[test]
    fn login_items_toggle_shadows_and_disables() {
        // v0.0.155: system entry enabled; user Hidden=true
        // copy shadows it disabled; re-enable flips back.
        let root = std::env::temp_dir().join(format!("markhor-login-items-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let sys = root.join("sys");
        let home = root.join("home");
        std::fs::create_dir_all(&sys).unwrap();
        std::fs::write(sys.join("chat.desktop"),
            "[Desktop Entry]\nType=Application\nName=Chat\nExec=chat --min\n").unwrap();
        std::fs::write(sys.join("off.desktop"),
            "[Desktop Entry]\nType=Application\nName=Off\nExec=off\nHidden=true\n").unwrap();
        let user_dir = home.join(".config/autostart");
        let entries = autostart_entries_in(Some(&user_dir), &sys);
        assert_eq!(entries.len(), 2);
        let chat = entries.iter().find(|e| e.file == "chat.desktop").unwrap();
        assert!(chat.enabled && !chat.user_copy && chat.label == "Chat");
        assert!(!entries.iter().find(|e| e.file == "off.desktop").unwrap().enabled);
        set_autostart_enabled(&home, chat, false).unwrap();
        let entries = autostart_entries_in(Some(&user_dir), &sys);
        let chat = entries.iter().find(|e| e.file == "chat.desktop").unwrap();
        assert!(!chat.enabled && chat.user_copy, "disabled via user shadow copy");
        set_autostart_enabled(&home, chat, true).unwrap();
        let entries = autostart_entries_in(Some(&user_dir), &sys);
        assert!(entries.iter().find(|e| e.file == "chat.desktop").unwrap().enabled);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn autostart_hidden_key_parse_and_exec_quoting() {
        let root = std::env::temp_dir().join(format!("markhor-autostart-r195-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let sys = root.join("sys");
        let home = root.join("home");
        std::fs::create_dir_all(&sys).unwrap();
        // Comment mentioning Hidden=true must not disable;
        // spaced Hidden = true must.
        std::fs::write(sys.join("a.desktop"),
            "[Desktop Entry]\nType=Application\nName=A\nComment=not Hidden=true here\nExec=run \"two words\"\n").unwrap();
        std::fs::write(sys.join("b.desktop"),
            "[Desktop Entry]\nType=Application\nName=B\nExec=run\nHidden = true\n").unwrap();
        let user_dir = home.join(".config/autostart");
        let entries = autostart_entries_in(Some(&user_dir), &sys);
        let a = entries.iter().find(|e| e.file == "a.desktop").unwrap();
        assert!(a.enabled);
        assert_eq!(a.exec, vec!["run", "two words"]);
        assert!(!entries.iter().find(|e| e.file == "b.desktop").unwrap().enabled);
        set_autostart_enabled(&home, a, false).unwrap();
        let entries = autostart_entries_in(Some(&user_dir), &sys);
        let a = entries.iter().find(|e| e.file == "a.desktop").unwrap();
        assert_eq!(a.exec, vec!["run", "two words"], "quoted arg survives toggle");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn login_keyboard_choice_parsing_and_args() {
        use login::*;
        // Nothing saved / corrupt-shaped config: no choice.
        assert_eq!(keyboard_choice(&serde_json::json!({})), None);
        assert_eq!(
            keyboard_choice(&serde_json::json!({"layout": "", "variant": ""})),
            None
        );
        assert_eq!(
            keyboard_choice(&serde_json::json!({"layout": 3})),
            None
        );
        // Layout only, and layout+variant (Settings' two shapes).
        let c = keyboard_choice(&serde_json::json!({"layout": "de", "variant": ""}))
            .unwrap()
            .unwrap();
        assert_eq!(setxkbmap_args(&c), vec!["de"]);
        let c = keyboard_choice(&serde_json::json!({"layout": "us", "variant": "dvorak"}))
            .unwrap()
            .unwrap();
        assert_eq!(setxkbmap_args(&c), vec!["us", "dvorak"]);
        // Variant-only mirrors Settings' implicit `us`.
        let c = keyboard_choice(&serde_json::json!({"variant": "intl"}))
            .unwrap()
            .unwrap();
        assert_eq!(setxkbmap_args(&c), vec!["us", "intl"]);
        // Hand-edited junk is rejected, never option-injected.
        for bad in ["-option", "us;rm", "us,de", "u s", ""] {
            if bad.is_empty() {
                continue;
            }
            assert!(
                keyboard_choice(&serde_json::json!({"layout": bad}))
                    .unwrap()
                    .is_err(),
                "layout {:?} must be rejected",
                bad
            );
        }
        assert!(keyboard_choice(
            &serde_json::json!({"layout": "us", "variant": "-v"})
        )
        .unwrap()
        .is_err());
    }

    #[test]
    fn login_language_choice_and_env() {
        use login::*;
        assert_eq!(language_choice(&serde_json::json!({})), None);
        assert_eq!(
            language_choice(&serde_json::json!({"locale": "ur_PK.utf8", "lang": "ur_PK.utf8"}))
                .unwrap()
                .unwrap(),
            "ur_PK.utf8"
        );
        // `lang` mirror alone still counts.
        assert_eq!(
            language_choice(&serde_json::json!({"lang": "de_DE.UTF-8"}))
                .unwrap()
                .unwrap(),
            "de_DE.UTF-8"
        );
        assert!(language_choice(&serde_json::json!({"locale": "en US; rm"}))
            .unwrap()
            .is_err());
        assert_eq!(
            language_env("ur_PK.utf8"),
            vec![
                ("LANG".to_string(), "ur_PK.utf8".to_string()),
                ("LANGUAGE".to_string(), "ur_PK:ur".to_string()),
            ]
        );
        assert_eq!(
            language_env("de_DE@euro"),
            vec![
                ("LANG".to_string(), "de_DE@euro".to_string()),
                ("LANGUAGE".to_string(), "de_DE:de".to_string()),
            ]
        );
        // C/POSIX: LANG only, no LANGUAGE.
        assert_eq!(
            language_env("C.UTF-8"),
            vec![("LANG".to_string(), "C.UTF-8".to_string())]
        );
    }

    #[test]
    fn login_night_mode_choice_precedence() {
        use login::night_mode_choice;
        // control.toml wins over the legacy theme.toml value,
        // in both directions (markhor-control's precedence).
        assert_eq!(
            night_mode_choice(
                &serde_json::json!({"night_mode": true}),
                &serde_json::json!({"night_mode": false}),
            ),
            Some((true, "control.toml"))
        );
        assert_eq!(
            night_mode_choice(
                &serde_json::json!({"night_mode": false}),
                &serde_json::json!({"night_mode": true}),
            ),
            Some((false, "control.toml"))
        );
        // Legacy theme.toml alone is honoured (migration).
        assert_eq!(
            night_mode_choice(
                &serde_json::json!({}),
                &serde_json::json!({"night_mode": true}),
            ),
            Some((true, "theme.toml"))
        );
        // Saved nowhere (missing/corrupt files read as {}):
        // no choice, session leaves the display alone.
        assert_eq!(
            night_mode_choice(&serde_json::json!({}), &serde_json::json!({})),
            None
        );
        // Non-boolean counts as absent in that file, mirroring
        // markhor-control's as_bool() reads: a corrupt control value
        // does not mask a valid legacy theme value, and a
        // corrupt value alone is no choice at all.
        assert_eq!(
            night_mode_choice(
                &serde_json::json!({"night_mode": "yes"}),
                &serde_json::json!({"night_mode": true}),
            ),
            Some((true, "theme.toml"))
        );
        assert_eq!(
            night_mode_choice(
                &serde_json::json!({"night_mode": 1}),
                &serde_json::json!({}),
            ),
            None
        );
    }

    #[test]
    fn login_night_mode_output_and_args() {
        use login::{first_connected_output, night_mode_xrandr_args};
        // First connected output wins; disconnected outputs
        // and indented mode lines are skipped (markhor-control's
        // exact selection).
        let text = "Screen 0: minimum 320 x 200, current 1920 x 1080\n\
                    HDMI-1 disconnected (normal left inverted right x axis y axis)\n\
                    eDP-1 connected primary 1920x1080+0+0 (normal) 344mm x 194mm\n\
                       1920x1080     60.00*+\n\
                    DP-1 connected 1280x720+0+0 (normal) 200mm x 100mm\n";
        assert_eq!(first_connected_output(text).as_deref(), Some("eDP-1"));
        assert_eq!(first_connected_output("HDMI-1 disconnected\n"), None);
        assert_eq!(first_connected_output(""), None);
        // Exact argv the toggle runs, with the shared values.
        assert_eq!(
            night_mode_xrandr_args("eDP-1"),
            vec![
                "--output",
                "eDP-1",
                "--gamma",
                "1.0:0.85:0.68",
                "--brightness",
                "0.95",
            ]
        );
        assert_eq!(markhor_core::NIGHT_MODE_GAMMA, "1.0:0.85:0.68");
        assert_eq!(markhor_core::NIGHT_MODE_BRIGHTNESS, "0.95");
    }

    #[test]
    fn login_accel_profile_choice() {
        use login::accel_profile_choice;
        // The two values Settings offers round-trip.
        for v in ["adaptive", "flat"] {
            assert_eq!(
                accel_profile_choice(&serde_json::json!({"accel_profile": v})),
                Some(Ok(v.to_string()))
            );
        }
        // Absent/empty/non-string (missing or corrupt
        // mouse.toml): no choice, devices left alone.
        assert_eq!(accel_profile_choice(&serde_json::json!({})), None);
        assert_eq!(
            accel_profile_choice(&serde_json::json!({"accel_profile": ""})),
            None
        );
        assert_eq!(
            accel_profile_choice(&serde_json::json!({"accel_profile": 1})),
            None
        );
        // Anything else is rejected, never passed to xinput.
        assert!(matches!(
            accel_profile_choice(&serde_json::json!({"accel_profile": "custom"})),
            Some(Err(_))
        ));
        assert!(matches!(
            accel_profile_choice(
                &serde_json::json!({"accel_profile": "--help"})
            ),
            Some(Err(_))
        ));
    }

    #[test]
    fn login_accel_pointer_ids_and_args() {
        use login::{accel_set_prop_args, parse_xinput_pointer_ids};
        // Real `xinput list` shape: master + slaves, keyboard
        // lines excluded, ids in list order.
        let text = "\u{239c} Virtual core pointer  id=2  [master pointer]\n\
                    \u{23a1}   \u{21b3} Logitech Mouse  id=10  [slave  pointer  (2)]\n\
                    \u{23a1}   \u{21b3} Touchpad  id=12  [slave  pointer  (2)]\n\
                    \u{239f} Virtual core keyboard  id=3  [master keyboard]\n";
        assert_eq!(parse_xinput_pointer_ids(text), vec!["2", "10", "12"]);
        assert_eq!(parse_xinput_pointer_ids(""), Vec::<String>::new());
        // Non-numeric id never reaches an argv.
        assert_eq!(
            parse_xinput_pointer_ids("Mouse id=10;rm [slave pointer]"),
            Vec::<String>::new()
        );
        // Exact argv Settings runs live, both profiles.
        assert_eq!(
            accel_set_prop_args("10", "flat"),
            vec!["set-prop", "10", "libinput Accel Profile Enabled", "0", "1"]
        );
        assert_eq!(
            accel_set_prop_args("10", "adaptive"),
            vec!["set-prop", "10", "libinput Accel Profile Enabled", "1", "0"]
        );
    }
}
