// SPDX-License-Identifier: GPL-3.0-or-later
//! Home Hub model: rooms, accessories, scenes and
//! automation rules, persisted as JSON (0600 — accessory
//! commands/endpoints may embed tokens, so the file is
//! private even though it is not encrypted; that limit
//! is stated in the UI).
//!
//! Control is honest local control: each accessory may
//! carry a user-configured HTTP endpoint template and/or
//! shell command templates. Templates substitute
//! {state} (on/off), {value} and {name}. Nothing is
//! sent anywhere the user did not type. Commands run
//! with a hard timeout; HTTP goes through curl when
//! present (https included) with --max-time, falling
//! back to a minimal HTTP/1.1 client for plain http://.

use serde::{Deserialize, Serialize};
use std::io::{Read as _, Write as _};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

pub const KINDS: [&str; 6] = ["Light", "Switch", "Sensor", "Thermostat", "Lock", "Fan"];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Accessory {
    pub id: String,
    pub name: String,
    pub room: String,
    pub kind: String,
    pub on: bool,
    /// Brightness % (Light/Fan), target °C (Thermostat),
    /// last reading (Sensor).
    pub value: f64,
    /// HTTP endpoint template, e.g.
    /// http://192.168.1.50/relay?state={state}
    #[serde(default)]
    pub endpoint: String,
    /// Shell command templates (sh -c).
    #[serde(default)]
    pub cmd_on: String,
    #[serde(default)]
    pub cmd_off: String,
    /// Status command: stdout "on"/"off" or a number.
    #[serde(default)]
    pub cmd_status: String,
}

impl Default for Accessory {
    fn default() -> Self {
        Accessory {
            id: String::new(),
            name: String::new(),
            room: String::new(),
            kind: "Light".into(),
            on: false,
            value: 80.0,
            endpoint: String::new(),
            cmd_on: String::new(),
            cmd_off: String::new(),
            cmd_status: String::new(),
        }
    }
}

impl Accessory {
    pub fn has_control(&self) -> bool {
        !self.endpoint.trim().is_empty()
            || !self.cmd_on.trim().is_empty()
            || !self.cmd_off.trim().is_empty()
    }
    pub fn value_label(&self) -> String {
        match self.kind.as_str() {
            "Thermostat" => format!("{:.0}°C", self.value),
            "Sensor" => format!("{:.1}", self.value),
            "Light" | "Fan" => format!("{:.0}%", self.value),
            _ => String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SceneAction {
    pub accessory: String,
    pub on: bool,
    pub value: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Scene {
    pub id: String,
    pub name: String,
    pub actions: Vec<SceneAction>,
}

/// Automation rule. Two trigger shapes:
///  - time: fire at HH:MM once per day (last_fired day)
///  - trigger: when `trigger_accessory` turns
///    `trigger_on`, apply `scene` (or set one accessory).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Rule {
    pub id: String,
    pub name: String,
    pub enabled: bool,
    /// "time" or "trigger"
    pub kind: String,
    #[serde(default)]
    pub time: String, // HH:MM
    #[serde(default)]
    pub trigger_accessory: String,
    #[serde(default)]
    pub trigger_on: bool,
    /// Scene id to apply; empty = set `target_accessory`.
    #[serde(default)]
    pub scene: String,
    #[serde(default)]
    pub target_accessory: String,
    #[serde(default)]
    pub target_on: bool,
    /// YYYY-MM-DD of last time-rule firing.
    #[serde(default)]
    pub last_fired: String,
}

impl Default for Rule {
    fn default() -> Self {
        Rule {
            id: String::new(),
            name: String::new(),
            enabled: true,
            kind: "time".into(),
            time: "19:00".into(),
            trigger_accessory: String::new(),
            trigger_on: true,
            scene: String::new(),
            target_accessory: String::new(),
            target_on: true,
            last_fired: String::new(),
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Home {
    pub rooms: Vec<String>,
    pub accessories: Vec<Accessory>,
    pub scenes: Vec<Scene>,
    pub rules: Vec<Rule>,
}

impl Home {
    pub fn accessory(&self, id: &str) -> Option<&Accessory> {
        self.accessories.iter().find(|a| a.id == id)
    }
    pub fn accessory_mut(&mut self, id: &str) -> Option<&mut Accessory> {
        self.accessories.iter_mut().find(|a| a.id == id)
    }
    pub fn ensure_room(&mut self, room: &str) {
        let room = room.trim();
        if !room.is_empty() && !self.rooms.iter().any(|r| r == room) {
            self.rooms.push(room.to_string());
        }
    }
}

/// Apply a scene to the model; returns ids that changed
/// state (so the caller can run their control hooks and
/// evaluate trigger rules).
pub fn apply_scene(home: &mut Home, scene_id: &str) -> Vec<String> {
    let Some(scene) = home.scenes.iter().find(|s| s.id == scene_id).cloned() else {
        return Vec::new();
    };
    let mut changed = Vec::new();
    for act in &scene.actions {
        if let Some(acc) = home.accessory_mut(&act.accessory) {
            if acc.on != act.on || (acc.value - act.value).abs() > f64::EPSILON {
                acc.on = act.on;
                acc.value = act.value;
                changed.push(acc.id.clone());
            }
        }
    }
    changed
}

/// Time rules due at `hhmm` on `today` (YYYY-MM-DD) that
/// have not fired today. Pure.
pub fn due_time_rules(home: &Home, hhmm: &str, today: &str) -> Vec<String> {
    home.rules
        .iter()
        .filter(|r| {
            r.enabled && r.kind == "time" && r.time == hhmm && r.last_fired != today
        })
        .map(|r| r.id.clone())
        .collect()
}

/// Trigger rules matching an accessory state change. Pure.
pub fn matching_trigger_rules(home: &Home, accessory_id: &str, on: bool) -> Vec<String> {
    home.rules
        .iter()
        .filter(|r| {
            r.enabled
                && r.kind == "trigger"
                && r.trigger_accessory == accessory_id
                && r.trigger_on == on
        })
        .map(|r| r.id.clone())
        .collect()
}

pub fn substitute(template: &str, acc: &Accessory) -> String {
    template
        .replace("{state}", if acc.on { "on" } else { "off" })
        .replace("{value}", &format!("{:.0}", acc.value))
        .replace("{name}", &acc.name)
}

/// Run a shell command with a hard timeout, capturing
/// stdout (truncated). Err carries a short reason.
pub fn run_command(cmd: &str, timeout: std::time::Duration) -> Result<String, String> {
    let mut child = std::process::Command::new("sh")
        .arg("-c")
        .arg(cmd)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("could not start sh: {}", e))?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut out = String::new();
                if let Some(mut so) = child.stdout.take() {
                    let _ = so.read_to_string(&mut out);
                }
                let out = out.trim().chars().take(400).collect::<String>();
                if status.success() {
                    return Ok(out);
                }
                let mut err = String::new();
                if let Some(mut se) = child.stderr.take() {
                    let _ = se.read_to_string(&mut err);
                }
                let err = err.trim().chars().take(200).collect::<String>();
                return Err(if err.is_empty() {
                    format!("command exited {}", status)
                } else {
                    err
                });
            }
            Ok(None) => {
                if start.elapsed() > timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("timed out after {}s", timeout.as_secs()));
                }
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Minimal HTTP/1.1 GET for plain http:// endpoints
/// (fallback when curl is absent).
fn http_get_plain(url: &str, timeout: std::time::Duration) -> Result<String, String> {
    let rest = url.strip_prefix("http://").ok_or("not an http:// URL")?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let addr = if hostport.contains(':') {
        hostport.to_string()
    } else {
        format!("{}:80", hostport)
    };
    let mut stream = std::net::TcpStream::connect_timeout(
        &addr.parse().map_err(|_| format!("bad address {}", addr))?,
        timeout,
    )
    .map_err(|e| format!("connect {}: {}", addr, e))?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    let req = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nUser-Agent: markhor-home\r\nConnection: close\r\n\r\n",
        path, hostport
    );
    stream.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut resp = String::new();
    stream.read_to_string(&mut resp).map_err(|e| e.to_string())?;
    let status = resp.lines().next().unwrap_or("").to_string();
    if status.contains(" 200") || status.contains(" 204") {
        let body = resp.split("\r\n\r\n").nth(1).unwrap_or("").trim();
        Ok(body.chars().take(400).collect())
    } else {
        Err(format!("HTTP {}", status))
    }
}

/// GET an endpoint template. curl first (https, auth in
/// URL, redirects off), plain client as fallback.
pub fn http_get(url: &str, timeout: std::time::Duration) -> Result<String, String> {
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err("endpoint must start with http:// or https://".into());
    }
    let secs = timeout.as_secs().max(1).to_string();
    match run_command(
        &format!(
            "curl -fsS --max-time {} -- {}",
            secs,
            shell_quote(url)
        ),
        timeout + std::time::Duration::from_secs(2),
    ) {
        Ok(out) => Ok(out),
        Err(e) => {
            if e.contains("curl: not found") || e.contains("command not found") {
                http_get_plain(url, timeout)
            } else {
                Err(e)
            }
        }
    }
}

pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Drive one accessory to its current model state via
/// its configured endpoint/command. Ok(message) or
/// Err(reason). No control configured = Ok note, the
/// state is local-only (stated, not faked).
pub fn control(acc: &Accessory) -> Result<String, String> {
    let timeout = std::time::Duration::from_secs(6);
    let mut did = Vec::new();
    if !acc.endpoint.trim().is_empty() {
        let url = substitute(acc.endpoint.trim(), acc);
        http_get(&url, timeout)?;
        did.push("HTTP");
    }
    let cmd = if acc.on { &acc.cmd_on } else { &acc.cmd_off };
    if !cmd.trim().is_empty() {
        run_command(&substitute(cmd.trim(), acc), timeout)?;
        did.push("command");
    }
    if did.is_empty() {
        Ok(format!("{}: local state only (no endpoint/command set)", acc.name))
    } else {
        Ok(format!("{} turned {} via {}", acc.name,
                   if acc.on { "on" } else { "off" }, did.join(" + ")))
    }
}

/// Read status via cmd_status / endpoint: parses
/// "on"/"off" or a number from the reply.
pub fn read_status(acc: &Accessory) -> Result<(Option<bool>, Option<f64>), String> {
    let timeout = std::time::Duration::from_secs(6);
    let reply = if !acc.cmd_status.trim().is_empty() {
        run_command(&substitute(acc.cmd_status.trim(), acc), timeout)?
    } else if !acc.endpoint.trim().is_empty() {
        http_get(&substitute(acc.endpoint.trim(), acc), timeout)?
    } else {
        return Err("no status command or endpoint set".into());
    };
    Ok(parse_status(&reply))
}

pub fn parse_status(reply: &str) -> (Option<bool>, Option<f64>) {
    let lower = reply.trim().to_lowercase();
    let on = if lower == "on" || lower == "true" || lower == "1" {
        Some(true)
    } else if lower == "off" || lower == "false" || lower == "0" {
        Some(false)
    } else if lower.contains("\"on\":true") || lower.contains("\"on\": true") {
        Some(true)
    } else if lower.contains("\"on\":false") || lower.contains("\"on\": false") {
        Some(false)
    } else {
        None
    };
    let value = lower
        .split(|c: char| !(c.is_ascii_digit() || c == '.' || c == '-'))
        .filter_map(|tok| tok.parse::<f64>().ok())
        .next();
    (on, value)
}

pub fn new_id() -> String {
    let mut buf = [0u8; 8];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        let _ = f.read_exact(&mut buf);
    }
    buf.iter().map(|b| format!("{:02x}", b)).collect()
}

pub fn data_path() -> PathBuf {
    if let Ok(p) = std::env::var("MARKHOR_HOME_FILE") {
        return PathBuf::from(p);
    }
    if let Ok(x) = std::env::var("XDG_DATA_HOME") {
        if !x.is_empty() {
            return PathBuf::from(x).join("markhor-home").join("home.json");
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join(".local/share/markhor-home/home.json")
}

pub fn save(path: &Path, home: &Home) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    let text = serde_json::to_string_pretty(home).map_err(|e| e.to_string())?;
    let tmp = path.with_extension("tmp");
    {
        let mut f = std::fs::OpenOptions::new()
            .write(true).create(true).truncate(true).mode(0o600)
            .open(&tmp).map_err(|e| e.to_string())?;
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
    }
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

pub fn load(path: &Path) -> Option<Home> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn acc(id: &str, on: bool) -> Accessory {
        Accessory { id: id.into(), name: id.into(), room: "Room".into(),
                    kind: "Light".into(), on, value: 50.0, ..Default::default() }
    }

    #[test]
    fn scene_apply_reports_changes() {
        let mut home = Home {
            rooms: vec!["Room".into()],
            accessories: vec![acc("a", false), acc("b", true)],
            scenes: vec![Scene {
                id: "s1".into(), name: "Evening".into(),
                actions: vec![
                    SceneAction { accessory: "a".into(), on: true, value: 40.0 },
                    SceneAction { accessory: "b".into(), on: true, value: 50.0 },
                    SceneAction { accessory: "ghost".into(), on: true, value: 1.0 },
                ],
            }],
            rules: vec![],
        };
        let changed = apply_scene(&mut home, "s1");
        assert_eq!(changed, vec!["a".to_string()]);
        assert!(home.accessory("a").unwrap().on);
        assert!(apply_scene(&mut home, "nope").is_empty());
    }

    #[test]
    fn time_and_trigger_rules() {
        let mut home = Home::default();
        home.rules = vec![
            Rule { id: "r1".into(), name: "Lights at 19".into(), kind: "time".into(),
                   time: "19:00".into(), ..Default::default() },
            Rule { id: "r2".into(), name: "Done today".into(), kind: "time".into(),
                   time: "19:00".into(), last_fired: "2027-01-02".into(), ..Default::default() },
            Rule { id: "r3".into(), name: "Off".into(), kind: "time".into(),
                   time: "19:00".into(), enabled: false, ..Default::default() },
            Rule { id: "r4".into(), name: "Door opens".into(), kind: "trigger".into(),
                   trigger_accessory: "door".into(), trigger_on: true, ..Default::default() },
        ];
        assert_eq!(due_time_rules(&home, "19:00", "2027-01-02"), vec!["r1".to_string()]);
        assert!(due_time_rules(&home, "19:01", "2027-01-02").is_empty());
        assert_eq!(matching_trigger_rules(&home, "door", true), vec!["r4".to_string()]);
        assert!(matching_trigger_rules(&home, "door", false).is_empty());
    }

    #[test]
    fn templates_and_status_parsing() {
        let mut a = acc("Lamp", true);
        a.value = 65.0;
        assert_eq!(substitute("http://x/{state}?b={value}&n={name}", &a),
                   "http://x/on?b=65&n=Lamp");
        a.on = false;
        assert_eq!(substitute("{state}", &a), "off");
        assert_eq!(parse_status("on"), (Some(true), None));
        assert_eq!(parse_status("off"), (Some(false), None));
        assert_eq!(parse_status("{\"on\": true, \"bri\": 180}"), (Some(true), Some(180.0)));
        assert_eq!(parse_status("21.5"), (None, Some(21.5)));
        assert_eq!(shell_quote("a'b"), "'a'\\''b'");
    }

    #[test]
    fn command_timeout_and_failure() {
        assert_eq!(run_command("echo hello", std::time::Duration::from_secs(2)).unwrap(), "hello");
        assert!(run_command("exit 3", std::time::Duration::from_secs(2)).is_err());
        let slow = run_command("sleep 5", std::time::Duration::from_millis(200));
        assert!(slow.unwrap_err().contains("timed out"));
    }

    #[test]
    fn local_only_control_is_honest() {
        let a = acc("Lamp", true);
        let msg = control(&a).unwrap();
        assert!(msg.contains("local state only"));
        let mut b = acc("Lamp", true);
        b.cmd_on = "true".into();
        assert!(control(&b).unwrap().contains("command"));
        b.cmd_on = "false".into();
        assert!(control(&b).is_err());
    }

    #[test]
    fn save_load_roundtrip_0600() {
        let dir = std::env::temp_dir().join(format!("markhor-home-test-{}", std::process::id()));
        let path = dir.join("home.json");
        let mut home = Home::default();
        home.ensure_room("Kitchen");
        home.ensure_room("Kitchen");
        home.accessories.push(acc("a", true));
        save(&path, &home).unwrap();
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.rooms, vec!["Kitchen".to_string()]);
        assert!(loaded.accessories[0].on);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
