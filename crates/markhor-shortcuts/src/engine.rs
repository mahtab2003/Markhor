// SPDX-License-Identifier: GPL-3.0-or-later
//! Shortcuts engine: model, persistence, gallery, import/export,
//! triggers (hotkey registration + systemd user timer) and the
//! action runner. GUI lives in main.rs; everything here is
//! testable headlessly (paths are parameters where it matters).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub kind: String,
    /// Primary argument (app, shell line, message, path, percent…).
    pub arg: String,
    /// Secondary argument (notify body, …). May be empty.
    pub arg2: String,
}

impl Action {
    pub fn new(kind: &str, arg: &str) -> Self {
        Action {
            kind: kind.into(),
            arg: arg.into(),
            arg2: String::new(),
        }
    }
    pub fn with2(kind: &str, arg: &str, arg2: &str) -> Self {
        Action {
            kind: kind.into(),
            arg: arg.into(),
            arg2: arg2.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Shortcut {
    pub id: String,
    pub name: String,
    /// Tile colour "#rrggbb".
    pub color: String,
    /// Short glyph/letters drawn on the tile.
    pub glyph: String,
    /// "manual" | "hotkey" | "schedule"
    pub trigger: String,
    /// Chord for hotkey trigger, e.g. "super+shift+m".
    pub hotkey: String,
    /// "HH:MM" for schedule trigger.
    pub schedule_time: String,
    /// Comma day list for schedule, e.g. "Mon,Tue,Wed,Thu,Fri" ("" = daily).
    pub schedule_days: String,
    pub actions: Vec<Action>,
}

impl Shortcut {
    pub fn new(name: &str) -> Self {
        Shortcut {
            id: new_id(name),
            name: name.into(),
            color: "#0a84ff".into(),
            glyph: "S".into(),
            trigger: "manual".into(),
            hotkey: String::new(),
            schedule_time: "09:00".into(),
            schedule_days: String::new(),
            actions: Vec::new(),
        }
    }
    pub fn trigger_label(&self) -> String {
        match self.trigger.as_str() {
            "hotkey" if !self.hotkey.is_empty() => format!("Hotkey {}", self.hotkey),
            "hotkey" => "Hotkey (not set)".into(),
            "schedule" => format!(
                "Schedule {}{}",
                self.schedule_time,
                if self.schedule_days.is_empty() {
                    " daily".to_string()
                } else {
                    format!(" {}", self.schedule_days)
                }
            ),
            _ => "Manual".into(),
        }
    }
}

pub fn new_id(seed: &str) -> String {
    let slug: String = seed
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let slug = slug.trim_matches('-');
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "{}-{:x}",
        if slug.is_empty() { "shortcut" } else { slug },
        nanos & 0xffff_ffff
    )
}

/// (kind, label, default arg, hint). The full action catalogue.
pub const CATALOG: &[(&str, &str, &str, &str)] = &[
    (
        "open-app",
        "Open App",
        "markhor-files",
        "Executable or .desktop id",
    ),
    (
        "shell",
        "Run Shell Script",
        "echo hello",
        "Run with /bin/sh -c; output is logged",
    ),
    (
        "notify",
        "Show Notification",
        "Done",
        "Title; second field is the body",
    ),
    (
        "wallpaper",
        "Set Wallpaper",
        "",
        "Image path (applied via wallpapers.toml)",
    ),
    ("volume", "Set Volume", "50", "Percent 0-100"),
    ("brightness", "Set Brightness", "70", "Percent 0-100"),
    ("wait", "Wait", "2", "Seconds (max 3600)"),
    (
        "if-file",
        "If File Exists",
        "~/Documents",
        "If missing, the NEXT action is skipped",
    ),
    (
        "clipboard",
        "Copy to Clipboard",
        "Hello from Shortcuts",
        "Text to copy",
    ),
    (
        "screenshot",
        "Take Screenshot",
        "",
        "Optional output PNG path",
    ),
    ("dnd", "Do Not Disturb", "on", "on / off / toggle"),
    (
        "lock",
        "Lock Screen",
        "",
        "Locks immediately (markhor-lock)",
    ),
];

pub fn catalog_label(kind: &str) -> &'static str {
    CATALOG
        .iter()
        .find(|c| c.0 == kind)
        .map(|c| c.1)
        .unwrap_or("Action")
}
pub fn catalog_hint(kind: &str) -> &'static str {
    CATALOG
        .iter()
        .find(|c| c.0 == kind)
        .map(|c| c.3)
        .unwrap_or("")
}
pub fn is_known_kind(kind: &str) -> bool {
    CATALOG.iter().any(|c| c.0 == kind)
}

pub const COLORS: &[&str] = &[
    "#0a84ff", "#bf5af2", "#ff375f", "#ff9f0a", "#30d158", "#64d2ff", "#ffd60a", "#5e5ce6",
];

// ---------- persistence / import / export ----------

pub fn store_path() -> PathBuf {
    markhor_core::config_dir().join("shortcuts.json")
}

pub fn shortcut_to_json(s: &Shortcut) -> serde_json::Value {
    serde_json::json!({
        "id": s.id, "name": s.name, "color": s.color, "glyph": s.glyph,
        "trigger": s.trigger, "hotkey": s.hotkey,
        "schedule_time": s.schedule_time, "schedule_days": s.schedule_days,
        "actions": s.actions.iter().map(|a| serde_json::json!({
            "kind": a.kind, "arg": a.arg, "arg2": a.arg2
        })).collect::<Vec<_>>(),
    })
}

pub fn shortcut_from_json(v: &serde_json::Value) -> Option<Shortcut> {
    let name = v.get("name")?.as_str()?.trim().to_string();
    if name.is_empty() {
        return None;
    }
    let mut s = Shortcut::new(&name);
    if let Some(id) = v
        .get("id")
        .and_then(|x| x.as_str())
        .filter(|x| !x.is_empty())
    {
        s.id = id.to_string();
    }
    let get = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    if !get("color").is_empty() {
        s.color = get("color");
    }
    if !get("glyph").is_empty() {
        s.glyph = get("glyph");
    }
    let trig = get("trigger");
    if ["manual", "hotkey", "schedule"].contains(&trig.as_str()) {
        s.trigger = trig;
    }
    s.hotkey = get("hotkey");
    if !get("schedule_time").is_empty() {
        s.schedule_time = get("schedule_time");
    }
    s.schedule_days = get("schedule_days");
    if let Some(arr) = v.get("actions").and_then(|x| x.as_array()) {
        for a in arr {
            let kind = a.get("kind").and_then(|x| x.as_str()).unwrap_or("");
            if is_known_kind(kind) {
                s.actions.push(Action::with2(
                    kind,
                    a.get("arg").and_then(|x| x.as_str()).unwrap_or(""),
                    a.get("arg2").and_then(|x| x.as_str()).unwrap_or(""),
                ));
            }
        }
    }
    Some(s)
}

/// Parse an export document: {"shortcuts":[…]} or a bare array or
/// one shortcut object. Unknown action kinds are dropped, never fatal.
pub fn parse_import(text: &str) -> Result<Vec<Shortcut>, String> {
    let v: serde_json::Value =
        serde_json::from_str(text).map_err(|e| format!("not valid JSON: {}", e))?;
    let items: Vec<serde_json::Value> = if let Some(arr) = v.as_array() {
        arr.clone()
    } else if let Some(arr) = v.get("shortcuts").and_then(|x| x.as_array()) {
        arr.clone()
    } else if v.get("name").is_some() {
        vec![v]
    } else {
        return Err("no shortcuts found (expected {\"shortcuts\":[…]})".into());
    };
    let out: Vec<Shortcut> = items.iter().filter_map(shortcut_from_json).collect();
    if out.is_empty() {
        return Err("no valid shortcuts in file".into());
    }
    Ok(out)
}

pub fn export_json(list: &[Shortcut]) -> String {
    let v = serde_json::json!({
        "app": "markhor-shortcuts", "version": 1,
        "shortcuts": list.iter().map(shortcut_to_json).collect::<Vec<_>>(),
    });
    serde_json::to_string_pretty(&v).unwrap_or_else(|_| "{}".into())
}

pub fn load_from(path: &Path) -> Vec<Shortcut> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse_import(&text).unwrap_or_else(|_| {
            markhor_core::preserve_corrupt(path, &text);
            Vec::new()
        }),
        Err(_) => Vec::new(),
    }
}

pub fn save_to(path: &Path, list: &[Shortcut]) -> std::io::Result<()> {
    markhor_core::write_atomic(path, &export_json(list))
}

pub fn load() -> Vec<Shortcut> {
    let mut list = load_from(&store_path());
    if list.is_empty() {
        // First run: seed two honest, runnable examples.
        list = vec![gallery()[0].clone(), gallery()[2].clone()];
        let _ = save_to(&store_path(), &list);
    }
    list
}

pub fn save(list: &[Shortcut]) -> Result<(), String> {
    save_to(&store_path(), list).map_err(|e| format!("saving shortcuts: {}", e))
}

/// Import into `list`, giving imported copies fresh ids so an
/// import can never silently replace an existing shortcut.
pub fn merge_import(list: &mut Vec<Shortcut>, imported: Vec<Shortcut>) -> usize {
    let n = imported.len();
    for mut s in imported {
        if list.iter().any(|x| x.id == s.id) {
            s.id = new_id(&s.name);
        }
        list.push(s);
    }
    n
}

// ---------- gallery templates ----------

pub fn gallery() -> Vec<Shortcut> {
    let mk = |name: &str, color: &str, glyph: &str, actions: Vec<Action>| {
        let mut s = Shortcut::new(name);
        s.id = format!("gallery-{}", name.to_lowercase().replace(' ', "-"));
        s.color = color.into();
        s.glyph = glyph.into();
        s.actions = actions;
        s
    };
    vec![
        mk(
            "Morning Start",
            "#ff9f0a",
            "☀",
            vec![
                Action::new("brightness", "80"),
                Action::new("volume", "40"),
                Action::with2("notify", "Good morning", "Your day is set up."),
                Action::new("open-app", "markhor-calendar"),
            ],
        ),
        mk(
            "Focus Time",
            "#5e5ce6",
            "◉",
            vec![
                Action::new("dnd", "on"),
                Action::new("volume", "20"),
                Action::with2("notify", "Focus on", "Notifications are held."),
            ],
        ),
        mk(
            "Wind Down",
            "#bf5af2",
            "☾",
            vec![
                Action::new("brightness", "35"),
                Action::new("dnd", "on"),
                Action::with2("notify", "Wind down", "Screens dimmed, DND on."),
            ],
        ),
        mk(
            "Screenshot & Note",
            "#64d2ff",
            "▣",
            vec![
                Action::new("screenshot", ""),
                Action::new("clipboard", "Screenshot taken with Shortcuts"),
                Action::with2("notify", "Screenshot saved", "See ~/Pictures/Screenshots"),
            ],
        ),
        mk(
            "Back Up Documents",
            "#30d158",
            "⛁",
            vec![
                Action::new("if-file", "~/Documents"),
                Action::new(
                    "shell",
                    "tar -czf ~/Documents-backup.tgz -C ~ Documents && echo backed up",
                ),
                Action::with2("notify", "Backup done", "~/Documents-backup.tgz"),
            ],
        ),
        mk(
            "Leave Desk",
            "#ff375f",
            "⚿",
            vec![
                Action::new("dnd", "on"),
                Action::new("wait", "1"),
                Action::new("lock", ""),
            ],
        ),
    ]
}

// ---------- triggers: hotkey + systemd timer ----------

pub fn valid_time(s: &str) -> bool {
    let mut p = s.split(':');
    match (p.next(), p.next(), p.next()) {
        (Some(h), Some(m), None) => {
            h.len() == 2
                && m.len() == 2
                && h.parse::<u32>().map(|v| v < 24).unwrap_or(false)
                && m.parse::<u32>().map(|v| v < 60).unwrap_or(false)
        }
        _ => false,
    }
}

/// systemd OnCalendar value, e.g. "Mon..Fri 09:00" / "09:00".
pub fn on_calendar(s: &Shortcut) -> Result<String, String> {
    if !valid_time(&s.schedule_time) {
        return Err(format!("schedule time {:?} is not HH:MM", s.schedule_time));
    }
    let days = s.schedule_days.trim();
    if days.is_empty() {
        return Ok(format!("*-*-* {}:00", s.schedule_time));
    }
    const OK: &[&str] = &["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    for d in days.split(',') {
        if !OK.contains(&d.trim()) {
            return Err(format!("unknown day {:?} (use Mon,Tue,…)", d.trim()));
        }
    }
    Ok(format!("{} {}:00", days.replace(' ', ""), s.schedule_time))
}

pub fn unit_name(s: &Shortcut) -> String {
    let slug: String =
        s.id.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
    format!("markhor-shortcut-{}", slug.trim_matches('-'))
}

pub fn service_unit(s: &Shortcut, exe: &str) -> String {
    format!(
        "[Unit]\nDescription=Markhor Shortcut: {}\n\n[Service]\nType=oneshot\nExecStart={} --run {}\n",
        s.name.replace('\n', " "), exe, s.id
    )
}

pub fn timer_unit(s: &Shortcut) -> Result<String, String> {
    Ok(format!(
        "[Unit]\nDescription=Schedule for Markhor Shortcut: {}\n\n[Timer]\nOnCalendar={}\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n",
        s.name.replace('\n', " "), on_calendar(s)?
    ))
}

fn systemd_user_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| markhor_core::home_dir().join(".config"));
    base.join("systemd/user")
}

/// Write + enable the user timer for a scheduled shortcut.
/// Returns a human log line; unit files are written even when
/// systemctl is unavailable (they take effect once enabled).
pub fn install_timer(s: &Shortcut) -> Result<String, String> {
    let timer = timer_unit(s)?;
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "markhor-shortcuts".into());
    let dir = systemd_user_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let name = unit_name(s);
    markhor_core::write_atomic(
        &dir.join(format!("{}.service", name)),
        &service_unit(s, &exe),
    )
    .map_err(|e| e.to_string())?;
    markhor_core::write_atomic(&dir.join(format!("{}.timer", name)), &timer)
        .map_err(|e| e.to_string())?;
    let enabled = Command::new("systemctl")
        .args(["--user", "daemon-reload"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|st| st.success())
        .unwrap_or(false)
        && Command::new("systemctl")
            .args(["--user", "enable", "--now", &format!("{}.timer", name)])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|st| st.success())
            .unwrap_or(false);
    Ok(if enabled {
        format!("Timer {}.timer enabled ({})", name, on_calendar(s)?)
    } else {
        format!(
            "Timer units written to {} (systemctl --user unavailable; enable {}.timer manually)",
            dir.display(),
            name
        )
    })
}

pub fn remove_timer(s: &Shortcut) -> String {
    let name = unit_name(s);
    let _ = Command::new("systemctl")
        .args(["--user", "disable", "--now", &format!("{}.timer", name)])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    let dir = systemd_user_dir();
    let _ = std::fs::remove_file(dir.join(format!("{}.timer", name)));
    let _ = std::fs::remove_file(dir.join(format!("{}.service", name)));
    format!("Timer {}.timer removed", name)
}

/// Register the hotkey in ~/.config/markhor/keybindings.toml as a
/// custom [[binding]] command entry (the WM grabs it globally and
/// live-reloads the file). Existing content is preserved; a prior
/// entry for this shortcut id is replaced. Returns info text —
/// chord conflicts are resolved first-wins by the WM, so we also
/// report a clash when we can see one.
pub fn register_hotkey(s: &Shortcut) -> Result<String, String> {
    register_hotkey_in(s, &markhor_core::config_file("keybindings.toml"))
}

pub fn register_hotkey_in(s: &Shortcut, path: &Path) -> Result<String, String> {
    if markhor_core::keybinds::parse_binding(&s.hotkey).is_none() {
        return Err(format!(
            "{:?} is not a valid chord (need ctrl/alt/super, e.g. super+shift+m)",
            s.hotkey
        ));
    }
    let exe = std::env::current_exe()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|_| "markhor-shortcuts".into());
    let command = format!("{} --run {}", exe, s.id);
    let old = std::fs::read_to_string(path).unwrap_or_default();
    // Drop our previous [[binding]] block (marked by its command),
    // keep everything else byte-for-byte.
    let mut kept: Vec<&str> = Vec::new();
    let mut block: Vec<&str> = Vec::new();
    let mut in_block = false;
    fn flush<'a>(block: &mut Vec<&'a str>, kept: &mut Vec<&'a str>, id: &str) {
        let ours = block.iter().any(|l| l.contains("--run") && l.contains(id));
        if !ours {
            kept.extend(block.drain(..));
        } else {
            block.clear();
        }
    }
    for line in old.lines() {
        let t = line.trim();
        if t == "[[binding]]" || t == "[[custom]]" {
            if in_block {
                flush(&mut block, &mut kept, &s.id);
            }
            in_block = true;
            block.push(line);
        } else if t.starts_with('[') {
            if in_block {
                flush(&mut block, &mut kept, &s.id);
                in_block = false;
            }
            kept.push(line);
        } else if in_block {
            block.push(line);
        } else {
            kept.push(line);
        }
    }
    if in_block {
        flush(&mut block, &mut kept, &s.id);
    }
    let mut text = kept.join("\n");
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!(
        "\n# Shortcuts: {}\n[[binding]]\nkeys = \"{}\"\naction = \"command:{}\"\n",
        s.name.replace('\n', " "),
        s.hotkey,
        command
    ));
    markhor_core::write_atomic(path, &text).map_err(|e| e.to_string())?;
    // Conflict info (first-wins in the WM).
    let all = markhor_core::keybinds::parse_custom(&text);
    let clash = all
        .iter()
        .filter(|(a, k)| k.eq_ignore_ascii_case(&s.hotkey) && !a.contains(&s.id))
        .count();
    Ok(if clash > 0 {
        format!("Hotkey {} registered in keybindings.toml — note: {} other binding(s) use this chord; the WM fires the first", s.hotkey, clash)
    } else {
        format!(
            "Hotkey {} registered in keybindings.toml (WM live-reloads it)",
            s.hotkey
        )
    })
}

// ---------- runner ----------

pub fn expand_home(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/") {
        markhor_core::home_dir().join(rest)
    } else if p == "~" {
        markhor_core::home_dir()
    } else {
        PathBuf::from(p)
    }
}

fn run_cmd(cmd: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(cmd)
        .args(args)
        .output()
        .map_err(|e| format!("{}: {}", cmd, e))?;
    let mut text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if !err.is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(&err);
    }
    if out.status.success() {
        Ok(text)
    } else {
        Err(format!("{} exited {}: {}", cmd, out.status, text))
    }
}

fn pct(arg: &str) -> Result<i32, String> {
    arg.trim()
        .trim_end_matches('%')
        .parse::<i32>()
        .map(|v| v.clamp(0, 100))
        .map_err(|_| format!("{:?} is not a percent 0-100", arg))
}

/// Execute one action. Ok(log line) / Err(reason). `if-file` is
/// handled by the sequence runner (it skips the next action).
pub fn run_action(a: &Action) -> Result<String, String> {
    match a.kind.as_str() {
        "open-app" => {
            let app = a.arg.trim();
            if app.is_empty() {
                return Err("no app named".into());
            }
            // .desktop id or executable: gtk-launch handles both
            // ids and (via PATH lookup in the shell fallback) names.
            if Command::new("gtk-launch")
                .arg(app)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            {
                return Ok(format!("Opened {}", app));
            }
            Command::new(app)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map(|_| format!("Opened {}", app))
                .map_err(|e| format!("could not open {}: {}", app, e))
        }
        "shell" => {
            if a.arg.trim().is_empty() {
                return Err("empty shell script".into());
            }
            let out = run_cmd("/bin/sh", &["-c", &a.arg])?;
            Ok(if out.is_empty() {
                "Shell finished".into()
            } else {
                format!(
                    "Shell: {}",
                    out.lines().take(6).collect::<Vec<_>>().join(" | ")
                )
            })
        }
        "notify" => {
            let title = if a.arg.trim().is_empty() {
                "Shortcuts"
            } else {
                a.arg.trim()
            };
            if markhor_appkit::notify("Shortcuts", title, &a.arg2, "markhor-shortcuts") {
                Ok(format!("Notified: {}", title))
            } else {
                Err("no notification service answered".into())
            }
        }
        "wallpaper" => {
            let p = expand_home(a.arg.trim());
            if !p.is_file() {
                return Err(format!("wallpaper file not found: {}", p.display()));
            }
            let mut store = markhor_theme::wallpaper::Store::load();
            store
                .apply(
                    markhor_theme::wallpaper::Spec::image(&p.display().to_string()),
                    markhor_theme::wallpaper::Scope::AllSpaces,
                    0,
                )
                .map_err(|e| e.to_string())?;
            Ok(format!("Wallpaper set to {}", p.display()))
        }
        "volume" => {
            let v = pct(&a.arg)?;
            markhor_appkit::hw_async::sound_set_volume(v)?;
            Ok(format!("Volume {}%", v))
        }
        "brightness" => {
            let v = pct(&a.arg)?;
            markhor_appkit::hw_async::brightness_set(v)?;
            Ok(format!("Brightness {}%", v))
        }
        "wait" => {
            let secs: f64 = a
                .arg
                .trim()
                .parse()
                .map_err(|_| format!("{:?} is not a number of seconds", a.arg))?;
            let secs = secs.clamp(0.0, 3600.0);
            std::thread::sleep(std::time::Duration::from_secs_f64(secs));
            Ok(format!("Waited {}s", secs))
        }
        "if-file" => {
            let p = expand_home(a.arg.trim());
            Ok(format!(
                "{} {}",
                if p.exists() { "Exists:" } else { "Missing:" },
                p.display()
            ))
        }
        "clipboard" => {
            // Real X11/Wayland tools first; honest fallback file
            // (also what headless runs use) so the text is never lost.
            for (cmd, args) in [
                ("xclip", vec!["-selection", "clipboard"]),
                ("xsel", vec!["--clipboard", "--input"]),
                ("wl-copy", vec![]),
            ] {
                if markhor_appkit::hw_async::cmd_exists(cmd) {
                    use std::io::Write;
                    let mut child = Command::new(cmd)
                        .args(&args)
                        .stdin(Stdio::piped())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                        .map_err(|e| e.to_string())?;
                    if let Some(mut stdin) = child.stdin.take() {
                        let _ = stdin.write_all(a.arg.as_bytes());
                    }
                    // xclip forks to hold the selection; don't wait.
                    return Ok(format!(
                        "Copied to clipboard via {} ({} chars)",
                        cmd,
                        a.arg.chars().count()
                    ));
                }
            }
            let path = markhor_core::data_dir().join("shortcuts-clipboard.txt");
            markhor_core::write_atomic(&path, &a.arg).map_err(|e| e.to_string())?;
            Ok(format!(
                "No xclip/xsel/wl-copy — text saved to {}",
                path.display()
            ))
        }
        "screenshot" => {
            let dest = if a.arg.trim().is_empty() {
                let dir = markhor_core::home_dir().join("Pictures/Screenshots");
                let _ = std::fs::create_dir_all(&dir);
                let ts = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                dir.join(format!("shortcut-{}.png", ts))
            } else {
                expand_home(a.arg.trim())
            };
            if let Some(parent) = dest.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            // Markhor's own screenshot app first (its CLI captures
            // to the given path when supported), then scrot/import.
            for (cmd, args) in [
                ("scrot", vec![dest.display().to_string()]),
                (
                    "import",
                    vec!["-window".into(), "root".into(), dest.display().to_string()],
                ),
            ] {
                if markhor_appkit::hw_async::cmd_exists(cmd) {
                    run_cmd(cmd, &args.iter().map(|s| s.as_str()).collect::<Vec<_>>())?;
                    if dest.is_file() {
                        return Ok(format!("Screenshot saved to {}", dest.display()));
                    }
                }
            }
            Err("no scrot/ImageMagick import available to capture".into())
        }
        "dnd" => {
            let path = markhor_core::config_file("notify.toml");
            let mut v = markhor_core::read_toml_json(&path);
            if !v.is_object() {
                v = serde_json::json!({});
            }
            let cur = v.get("dnd").and_then(|x| x.as_bool()).unwrap_or(false)
                || v.get("focus_mode").and_then(|x| x.as_str()) == Some("dnd");
            let on = match a.arg.trim().to_lowercase().as_str() {
                "on" | "true" | "1" => true,
                "off" | "false" | "0" => false,
                "toggle" | "" => !cur,
                other => return Err(format!("DND expects on/off/toggle, got {:?}", other)),
            };
            let obj = v.as_object_mut().unwrap();
            obj.insert("dnd".into(), serde_json::json!(on));
            obj.insert(
                "focus_mode".into(),
                serde_json::json!(if on { "dnd" } else { "" }),
            );
            markhor_core::write_toml_json(&path, &v).map_err(|e| e.to_string())?;
            Ok(format!("Do Not Disturb {}", if on { "on" } else { "off" }))
        }
        "lock" => {
            for cmd in ["markhor-lock", "loginctl"] {
                let args: &[&str] = if cmd == "loginctl" {
                    &["lock-session"]
                } else {
                    &[]
                };
                if Command::new(cmd)
                    .args(args)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                    .is_ok()
                {
                    return Ok(format!("Locking via {}", cmd));
                }
            }
            Err("markhor-lock / loginctl not found".into())
        }
        other => Err(format!("unknown action kind {:?}", other)),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RunReport {
    pub lines: Vec<String>,
    pub ok: bool,
}

/// Run a shortcut in order, logging every step. A failed action
/// stops the run (like macOS Shortcuts) except that the failure
/// itself is logged; `if-file` with a missing file skips exactly
/// the next action and continues.
pub fn run_shortcut(s: &Shortcut, log: &mut dyn FnMut(&str)) -> RunReport {
    let mut lines = Vec::new();
    let mut push = |line: String, lines: &mut Vec<String>| {
        log(&line);
        lines.push(line);
    };
    push(
        format!(
            "▶ {} ({} action{})",
            s.name,
            s.actions.len(),
            if s.actions.len() == 1 { "" } else { "s" }
        ),
        &mut lines,
    );
    let mut i = 0;
    let mut ok = true;
    while i < s.actions.len() {
        let a = &s.actions[i];
        if a.kind == "if-file" {
            let p = expand_home(a.arg.trim());
            if p.exists() {
                push(
                    format!("✓ If File Exists: {} — continuing", p.display()),
                    &mut lines,
                );
            } else {
                let skipped = s
                    .actions
                    .get(i + 1)
                    .map(|n| catalog_label(&n.kind))
                    .unwrap_or("(nothing)");
                push(
                    format!(
                        "↷ {} missing — skipping next action ({})",
                        p.display(),
                        skipped
                    ),
                    &mut lines,
                );
                i += 1; // skip next
            }
            i += 1;
            continue;
        }
        match run_action(a) {
            Ok(msg) => push(format!("✓ {}: {}", catalog_label(&a.kind), msg), &mut lines),
            Err(e) => {
                push(
                    format!("✗ {} failed: {}", catalog_label(&a.kind), e),
                    &mut lines,
                );
                ok = false;
                break;
            }
        }
        i += 1;
    }
    push(
        if ok {
            format!("■ {} finished", s.name)
        } else {
            format!("■ {} stopped on error", s.name)
        },
        &mut lines,
    );
    RunReport { lines, ok }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "markhor-shortcuts-test-{}-{}",
            tag,
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&d);
        d
    }

    #[test]
    fn catalog_covers_required_actions() {
        for k in [
            "open-app",
            "shell",
            "notify",
            "wallpaper",
            "volume",
            "brightness",
            "wait",
            "if-file",
            "clipboard",
            "screenshot",
            "dnd",
            "lock",
        ] {
            assert!(is_known_kind(k), "missing {}", k);
        }
        assert_eq!(CATALOG.len(), 12);
    }

    #[test]
    fn json_round_trip_and_import_shapes() {
        let mut s = Shortcut::new("Test One");
        s.trigger = "schedule".into();
        s.schedule_time = "07:30".into();
        s.schedule_days = "Mon,Tue".into();
        s.actions = vec![
            Action::with2("notify", "Hi", "Body"),
            Action::new("wait", "1"),
        ];
        let text = export_json(std::slice::from_ref(&s));
        let back = parse_import(&text).unwrap();
        assert_eq!(back, vec![s.clone()]);
        // Bare array + single object + unknown kind dropped.
        let arr = format!(
            "[{}]",
            serde_json::to_string(&shortcut_to_json(&s)).unwrap()
        );
        assert_eq!(parse_import(&arr).unwrap().len(), 1);
        let single = r#"{"name":"Solo","actions":[{"kind":"shell","arg":"true"},{"kind":"bogus","arg":"x"}]}"#;
        let solo = parse_import(single).unwrap();
        assert_eq!(solo[0].actions.len(), 1);
        assert!(parse_import("not json").is_err());
        assert!(parse_import("{}").is_err());
    }

    #[test]
    fn persist_and_merge_import_fresh_ids() {
        let dir = tmp("persist");
        let path = dir.join("shortcuts.json");
        let mut s = Shortcut::new("Keep");
        s.actions.push(Action::new("shell", "true"));
        save_to(&path, std::slice::from_ref(&s)).unwrap();
        assert_eq!(load_from(&path), vec![s.clone()]);
        let mut list = vec![s.clone()];
        let n = merge_import(&mut list, vec![s.clone()]);
        assert_eq!(n, 1);
        assert_eq!(list.len(), 2);
        assert_ne!(list[0].id, list[1].id);
    }

    #[test]
    fn reorder_add_remove_model() {
        // The GUI mutates Vec<Action> directly; pin the semantics.
        let mut s = Shortcut::new("Order");
        s.actions = vec![Action::new("wait", "1"), Action::new("shell", "true")];
        s.actions.swap(0, 1);
        assert_eq!(s.actions[0].kind, "shell");
        s.actions.insert(1, Action::new("notify", "x"));
        assert_eq!(s.actions.len(), 3);
        s.actions.remove(1);
        assert_eq!(s.actions[1].kind, "wait");
    }

    #[test]
    fn run_shell_wait_and_if_file_skip() {
        let dir = tmp("run");
        let marker = dir.join("ran.txt");
        let mut s = Shortcut::new("Runner");
        s.actions = vec![
            Action::new("if-file", &dir.join("missing").display().to_string()),
            Action::new("shell", &format!("touch {}", marker.display())),
            Action::new("shell", "echo hello-shortcuts"),
            Action::new("wait", "0"),
        ];
        let mut seen = Vec::new();
        let rep = run_shortcut(&s, &mut |l| seen.push(l.to_string()));
        assert!(rep.ok, "{:?}", rep.lines);
        assert!(!marker.exists(), "skipped action must not run");
        assert!(rep.lines.iter().any(|l| l.contains("hello-shortcuts")));
        assert_eq!(seen, rep.lines);
        // Existing file: next action DOES run.
        s.actions[0] = Action::new("if-file", &dir.display().to_string());
        let rep = run_shortcut(&s, &mut |_| {});
        assert!(rep.ok && marker.exists());
    }

    #[test]
    fn run_failure_stops_and_logs() {
        let mut s = Shortcut::new("Failer");
        s.actions = vec![
            Action::new("shell", "exit 3"),
            Action::new("shell", "echo should-not-run"),
        ];
        let rep = run_shortcut(&s, &mut |_| {});
        assert!(!rep.ok);
        assert!(!rep.lines.iter().any(|l| l.contains("should-not-run")));
        assert!(rep.lines.iter().any(|l| l.contains("failed")));
    }

    #[test]
    fn schedule_units_and_validation() {
        let mut s = Shortcut::new("Daily");
        s.trigger = "schedule".into();
        s.schedule_time = "09:05".into();
        assert_eq!(on_calendar(&s).unwrap(), "*-*-* 09:05:00");
        s.schedule_days = "Mon,Tue,Wed,Thu,Fri".into();
        assert_eq!(on_calendar(&s).unwrap(), "Mon,Tue,Wed,Thu,Fri 09:05:00");
        s.schedule_days = "Funday".into();
        assert!(on_calendar(&s).is_err());
        s.schedule_days = String::new();
        s.schedule_time = "25:00".into();
        assert!(on_calendar(&s).is_err());
        s.schedule_time = "08:00".into();
        let timer = timer_unit(&s).unwrap();
        assert!(timer.contains("OnCalendar=*-*-* 08:00:00"));
        assert!(timer.contains("WantedBy=timers.target"));
        let svc = service_unit(&s, "/usr/bin/markhor-shortcuts");
        assert!(svc.contains(&format!(
            "ExecStart=/usr/bin/markhor-shortcuts --run {}",
            s.id
        )));
    }

    #[test]
    fn hotkey_registration_preserves_and_replaces() {
        let dir = tmp("hotkey");
        let path = dir.join("keybindings.toml");
        std::fs::write(&path, "spotlight = \"super+space\"\n\n[[binding]]\nkeys = \"super+e\"\naction = \"command:markhor-files\"\n").unwrap();
        let mut s = Shortcut::new("Hot");
        s.trigger = "hotkey".into();
        s.hotkey = "super+shift+m".into();
        let info = register_hotkey_in(&s, &path).unwrap();
        assert!(info.contains("registered"));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("super+space") && text.contains("markhor-files"));
        assert!(text.contains("super+shift+m") && text.contains(&s.id));
        // Re-register with a new chord: old block replaced, not duplicated.
        s.hotkey = "ctrl+alt+m".into();
        register_hotkey_in(&s, &path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.matches("--run").count(), 1);
        assert!(text.contains("ctrl+alt+m") && !text.contains("super+shift+m"));
        // Invalid chord refused, file untouched.
        s.hotkey = "m".into();
        assert!(register_hotkey_in(&s, &path).is_err());
    }

    #[test]
    fn gallery_templates_are_valid() {
        let g = gallery();
        assert!(g.len() >= 6);
        for s in &g {
            assert!(!s.actions.is_empty(), "{}", s.name);
            assert!(s.actions.iter().all(|a| is_known_kind(&a.kind)));
            // Every template round-trips through export/import.
            assert_eq!(
                parse_import(&export_json(std::slice::from_ref(s))).unwrap()[0].name,
                s.name
            );
        }
    }

    #[test]
    fn pct_and_time_validation() {
        assert_eq!(pct("50").unwrap(), 50);
        assert_eq!(pct("150").unwrap(), 100);
        assert!(pct("loud").is_err());
        assert!(valid_time("23:59") && !valid_time("24:00") && !valid_time("9:00"));
    }
}
