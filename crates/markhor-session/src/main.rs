// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-session: the Markhor session supervisor. Spawns the components from
//! session.toml (or the built-in default set), restarts any that crash,
//! honours XDG autostart, and serves the "session" IPC socket
//! (status / logout / restart-component). Prints SESSION_STARTED once the
//! initial set is running.

use std::collections::HashMap;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use markhor_session::restart::{Decision, RestartPolicy};

struct Running {
    /// None while waiting out a backoff delay, or after giving up.
    child: Option<Child>,
    restarts: u32,
    spec: markhor_session::Component,
    started_at: Instant,
    policy: RestartPolicy,
    restart_at: Option<Instant>,
    gave_up: bool,
    last_error: String,
}

impl Running {
    fn new(child: Child, spec: markhor_session::Component) -> Self {
        Running {
            child: Some(child),
            restarts: 0,
            spec,
            started_at: Instant::now(),
            policy: RestartPolicy::new(),
            restart_at: None,
            gave_up: false,
            last_error: String::new(),
        }
    }
}

/// Bounded subprocess for login token application
/// (2026-12-29 hang resilience): xrandr/xinput/xmodmap/
/// setxkbmap/xset/powerprofilesctl all talk to the X server
/// or a D-Bus daemon, and several run BEFORE components
/// start (keyboard layout, display, night mode) — one wedged
/// helper used to stall the whole login with a blank screen.
/// Every blocking call in this file goes through here
/// (3 s bound, core's run_command_timeout); spawns that
/// never wait are unaffected.
fn run_cmd(program: &str, args: &[&str]) -> std::io::Result<std::process::Output> {
    markhor_core::command_output_timeout(program, args)
}

fn run_cmd_owned(program: &str, args: &[String]) -> std::io::Result<std::process::Output> {
    let refs: Vec<&str> = args.iter().map(|a| a.as_str()).collect();
    run_cmd(program, &refs)
}

/// Kill + reap with a bound: a child in uninterruptible
/// sleep must not hang logout / idle-lock / alarm reaping
/// forever on wait(). Gives up after 2 s (init reaps it).
fn kill_and_reap(child: &mut Child) {
    let _ = child.kill();
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) if Instant::now() >= deadline => return,
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
        }
    }
}

fn run_cmd_status(
    program: &str,
    args: &[&str],
) -> std::io::Result<std::process::ExitStatus> {
    run_cmd(program, args).map(|o| o.status)
}

/// Parse $DISPLAY into (host, display number). Local forms
/// (":10", ":10.0", "unix/:10") return host None.
fn parse_display() -> Option<(Option<String>, u32)> {
    let d = std::env::var("DISPLAY").ok()?;
    let d = d.trim();
    if d.is_empty() {
        return None;
    }
    let (host, rest) = match d.rsplit_once(':') {
        Some((h, r)) => (h, r),
        None => return None,
    };
    let num: u32 = rest.split('.').next()?.parse().ok()?;
    let host = if host.is_empty() || host == "unix" {
        None
    } else {
        Some(host.to_string())
    };
    Some((host, num))
}

/// True when the X server for $DISPLAY accepts a connection.
/// Socket-level on purpose: cheap enough to poll, and a refused
/// connect is exactly the "display is gone / not up yet" signal
/// (a stale socket file with no listener refuses, too).
fn display_reachable() -> bool {
    use std::io::Read;
    let Some((host, num)) = parse_display() else {
        return false;
    };
    match host {
        None => {
            let path = format!("/tmp/.X11-unix/X{}", num);
            match std::os::unix::net::UnixStream::connect(&path) {
                Ok(mut s) => {
                    // The server speaks first only after the client
                    // setup request; a bare connect+close is a
                    // well-formed aborted client. Nudge the read
                    // side shut so the server reaps it at once.
                    let _ = s.shutdown(std::net::Shutdown::Both);
                    let mut buf = [0u8; 1];
                    let _ = s.read(&mut buf);
                    true
                }
                Err(_) => false,
            }
        }
        Some(host) => {
            use std::net::ToSocketAddrs;
            let addr = format!("{}:{}", host, 6000 + num);
            match addr.to_socket_addrs().ok().and_then(|mut a| a.next()) {
                Some(a) => {
                    std::net::TcpStream::connect_timeout(&a, Duration::from_millis(500)).is_ok()
                }
                None => false,
            }
        }
    }
}

/// Item Q2: wait (bounded) for the X display to accept
/// connections before starting anything. The 2026-12-10 incident
/// was a login whose X server died under the session; the mirror
/// failure — components started against a display that is not up
/// yet — crash-loops the same way. If the display never comes up
/// the login must FAIL VISIBLY (one fatal line, non-zero exit)
/// instead of white-screening forever.
fn wait_for_display() {
    let display = std::env::var("DISPLAY").unwrap_or_default();
    if display.trim().is_empty() {
        markhor_core::log("markhor-session", "SESSION_FATAL DISPLAY is not set; Markhor needs an X display");
        std::process::exit(1);
    }
    let wait_secs: u64 = std::env::var("MARKHOR_SESSION_DISPLAY_WAIT_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(15);
    let deadline = Instant::now() + Duration::from_secs(wait_secs);
    let mut announced = false;
    loop {
        if display_reachable() {
            if announced {
                markhor_core::log("markhor-session", &format!("DISPLAY_READY {}", display));
            }
            return;
        }
        if Instant::now() >= deadline {
            markhor_core::log(
                "markhor-session",
                &format!(
                    "SESSION_FATAL display {} did not accept connections within {}s; exiting so the login fails visibly",
                    display, wait_secs
                ),
            );
            std::process::exit(1);
        }
        if !announced {
            announced = true;
            markhor_core::log(
                "markhor-session",
                &format!("DISPLAY_WAIT {} (up to {}s)", display, wait_secs),
            );
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// True when a process with this exact comm name exists (used by the
/// idle watcher so it never double-starts a lock the user opened from
/// the panel menu).
fn proc_running(name: &str) -> bool {
    // S1-014: only a LIVE process of THIS user on THIS display
    // counts. The global comm scan let one zombie markhor-lock
    // (or another seat's) block idle lock+saver forever.
    let uid = std::fs::read_to_string("/proc/self/status").ok()
        .and_then(|t| t.lines().find(|l| l.starts_with("Uid:"))
            .and_then(|l| l.split_whitespace().nth(1)).map(|v| v.to_string()));
    let disp = std::env::var("DISPLAY").unwrap_or_default();
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for e in rd.flatten() {
            let fname = e.file_name();
            let Some(n) = fname.to_str() else { continue };
            if !n.chars().all(|c| c.is_ascii_digit()) { continue; }
            if std::fs::read_to_string(e.path().join("comm")).map(|c| c.trim() != name).unwrap_or(true) { continue; }
            let status = std::fs::read_to_string(e.path().join("status")).unwrap_or_default();
            let state = status.lines().find(|l| l.starts_with("State:"))
                .and_then(|l| l.split_whitespace().nth(1)).unwrap_or("");
            if state == "Z" || state == "X" { continue; } // zombie/dead
            if let Some(u) = &uid {
                let pu = status.lines().find(|l| l.starts_with("Uid:"))
                    .and_then(|l| l.split_whitespace().nth(1)).unwrap_or("");
                if pu != u { continue; }
            }
            if !disp.is_empty() {
                let env = std::fs::read(e.path().join("environ")).unwrap_or_default();
                let want = format!("DISPLAY={}", disp);
                if !env.split(|b| *b == 0).any(|kv| kv == want.as_bytes()) { continue; }
            }
            return true;
        }
    }
    false
}

/// The Lock Screen tokens (lock.toml): (lock_idle_minutes,
/// saver_idle_minutes); 0 = never for both. Read fresh on every
/// watcher poll so Settings changes apply live.
fn lock_idle_tokens() -> (f64, f64) {
    let v = markhor_core::read_toml_json(&markhor_core::config_file("lock.toml"));
    // Floor positive values at 3 s (round-6): a
    // hand-edited 0.001 min re-locked almost
    // immediately after unlock — a lock loop. The
    // idle-lock proof's 0.05 min still works.
    // R8: absent key = secure default (saver 5, lock 15);
    // explicit 0 = Never, honoured exactly.
    let clamp = |n: f64| if n <= 0.0 { 0.0 } else { n.clamp(0.05, 1440.0) };
    (clamp(markhor_core::lock_idle_minutes(&v)),
     clamp(markhor_core::saver_idle_minutes(&v)))
}

fn spawn_idle(name: &str) -> Option<Child> {
    // Sibling of markhor-session wins (dev tree / absolute
    // start), PATH otherwise — same rule as alarm checks.
    let sibling = std::env::current_exe().ok()
        .and_then(|e| e.parent().map(|d| d.join(name)))
        .filter(|p| p.is_file());
    let program: std::ffi::OsString = match sibling {
        Some(p) => p.into_os_string(),
        None => name.into(),
    };
    Command::new(program)
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| {
            markhor_core::log("markhor-session", &format!("idle spawn {} failed: {}", name, e));
            e
        })
        .ok()
}

/// Spawn one alarm `--check` pass (see markhor_session::alarm).
/// Binary resolution matches spawn/spawn_idle — a bare name on
/// PATH, which is how the installed session and the dev proofs
/// (target/debug on PATH) both run — with one addition: a
/// sibling of the running markhor-session binary wins when present,
/// so a session started by absolute path still checks with its
/// own build's apps. All stdio is null: the passes print a
/// `*_CHECK fired=N` line that would otherwise land in the
/// session log every round; failures are reported by the
/// caller's once-per-app log line instead. The error is
/// returned, not logged, for the same reason spawn returns its.
fn spawn_alarm_check(name: &str) -> Result<Child, String> {
    let sibling = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(name)))
        .filter(|p| p.is_file());
    let program: std::ffi::OsString = match sibling {
        Some(p) => p.into_os_string(),
        None => name.into(),
    };
    Command::new(program)
        .arg("--check")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())
}

/// Re-apply the persisted display tokens (display.toml, written by
/// Settings → Displays) at login: mode + scale via xrandr on the
/// first connected output (v0.0.9 item A). Best-effort — a headless
/// or odd server just logs the skip; the shell reads the live size
/// either way.
fn apply_display_tokens() {
    // v0.0.231: output/rate/rotation/primary/
    // arrangement tokens join mode+scale (Settings
    // Displays depth). Saved output wins when still
    // connected; else first connected (old behaviour).
    let v = markhor_core::read_toml_json(&markhor_core::config_file("display.toml"));
    let get = |k: &str| v.get(k).and_then(|x| x.as_str())
        .unwrap_or("").to_string();
    let (mode, rate, rotation, primary, arrangement, saved_output) = (
        get("mode"), get("rate"), get("rotation"), get("primary"),
        get("arrangement"), get("output"));
    // Clamp (round-6): a hand-edited scale of -2 or
    // 100 went straight to xrandr --scale.
    let scale = v.get("scale").and_then(|x| x.as_f64())
        .filter(|n| n.is_finite()).unwrap_or(1.0)
        .clamp(0.4, 2.5);
    if mode.is_empty() && rotation.is_empty() && primary.is_empty()
        && arrangement.is_empty() && (scale - 1.0).abs() < 0.001
    {
        return;
    }
    let query = run_cmd("xrandr", &["--query"]).ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let connected: Vec<String> = query.lines()
        .filter(|l| l.contains(" connected"))
        .filter_map(|l| l.split_whitespace().next()
            .map(|s| s.to_string()))
        .collect();
    let output = if connected.iter().any(|o| o == &saved_output) {
        saved_output.clone()
    } else if let Some(first) = connected.first() {
        first.clone()
    } else {
        markhor_core::log("markhor-session", "DISPLAY_APPLY_SKIP no connected output");
        return;
    };
    let mut args: Vec<String> = vec!["--output".into(), output.clone()];
    if !mode.is_empty() {
        args.push("--mode".into());
        args.push(mode.clone());
        if !rate.is_empty() {
            args.push("--rate".into());
            args.push(rate.clone());
        }
    }
    if matches!(rotation.as_str(), "left" | "right" | "inverted" | "normal")
        && !rotation.is_empty()
    {
        args.push("--rotate".into());
        args.push(rotation.clone());
    }
    if (scale - 1.0).abs() >= 0.001 {
        args.push("--scale".into());
        args.push(format!("{}x{}", scale, scale));
    }
    if let Some((how, other)) = arrangement.split_once(':') {
        let flag = match how {
            "mirror" => Some("--same-as"),
            "right-of" => Some("--right-of"),
            "left-of" => Some("--left-of"),
            "above" => Some("--above"),
            "below" => Some("--below"),
            _ => None,
        };
        if let Some(flag) = flag {
            if connected.iter().any(|o| o == other) && other != output {
                args.push(flag.into());
                args.push(other.to_string());
            }
        }
    }
    match run_cmd_owned("xrandr", &args).map(|o| o.status) {
        Ok(s) if s.success() => {
            println!("DISPLAY_APPLIED output={} mode={} scale={}", output, mode, scale);
            markhor_core::log("markhor-session", "DISPLAY_APPLIED");
        }
        Ok(s) => markhor_core::log("markhor-session", &format!("DISPLAY_APPLY_FAIL status={}", s)),
        Err(e) => markhor_core::log("markhor-session", &format!("DISPLAY_APPLY_FAIL {}", e)),
    }
    if !primary.is_empty() && connected.iter().any(|o| o == &primary) {
        let _ = run_cmd_status("xrandr", &["--output", &primary, "--primary"]);
    }
}

/// Re-apply Night Mode (control.toml `night_mode`, legacy
/// theme.toml fallback — markhor_session::login::night_mode_choice)
/// at login (v0.0.217). Control Hub applies the warm gamma
/// the moment the tile is toggled, but gamma does not survive
/// a relogin and nothing re-applied it, so the tile showed On
/// over a neutral display. Called after apply_display_tokens
/// (a mode/scale change can reset gamma, so Night Mode must
/// land after it) and before any component starts.
///
/// Only an explicit on=true is applied. Off/absent is a skip,
/// never a neutral-gamma write: neutralising on every login
/// would clobber a gamma the user set outside Markhor (their
/// own xrandr/redshift), and Markhor only owns the display
/// while Night Mode is on. Missing/corrupt config reads as no
/// choice (read_toml_json) and is skipped the same way.
/// Failure is logged with status + stderr, never as applied,
/// and never blocks the session.
fn apply_night_mode() {
    let control = markhor_core::read_toml_json(&markhor_core::config_file("control.toml"));
    let theme = markhor_core::read_toml_json(&markhor_core::config_file("theme.toml"));
    match markhor_session::login::night_mode_choice(&control, &theme) {
        None => markhor_core::log(
            "markhor-session",
            "NIGHT_MODE_SKIP no saved night_mode in control.toml/theme.toml; display gamma left as-is",
        ),
        Some((false, source)) => markhor_core::log(
            "markhor-session",
            &format!(
                "NIGHT_MODE_SKIP night_mode=false in {}; display gamma left as-is",
                source
            ),
        ),
        Some((true, source)) => {
            // Plain `xrandr`, exactly as markhor-control's toggle
            // queries, and the same first-connected selection.
            let output = match run_cmd("xrandr", &[]) {
                Ok(o) if o.status.success() => {
                    markhor_session::login::first_connected_output(
                        &String::from_utf8_lossy(&o.stdout),
                    )
                }
                Ok(o) => {
                    let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                    markhor_core::log(
                        "markhor-session",
                        &format!(
                            "NIGHT_MODE_FAIL xrandr query status={} {}",
                            o.status, err
                        ),
                    );
                    return;
                }
                Err(e) => {
                    markhor_core::log(
                        "markhor-session",
                        &format!("NIGHT_MODE_FAIL xrandr query: {}", e),
                    );
                    return;
                }
            };
            let Some(output) = output else {
                markhor_core::log(
                    "markhor-session",
                    "NIGHT_MODE_SKIP no connected output",
                );
                return;
            };
            let args = markhor_session::login::night_mode_xrandr_args(&output);
            match run_cmd_owned("xrandr", &args) {
                Ok(o) if o.status.success() => {
                    println!(
                        "NIGHT_MODE_APPLIED output={} gamma={} brightness={} source={}",
                        output,
                        markhor_core::NIGHT_MODE_GAMMA,
                        markhor_core::NIGHT_MODE_BRIGHTNESS,
                        source
                    );
                    markhor_core::log(
                        "markhor-session",
                        &format!(
                            "NIGHT_MODE_APPLIED output={} gamma={} brightness={} source={}",
                            output,
                            markhor_core::NIGHT_MODE_GAMMA,
                            markhor_core::NIGHT_MODE_BRIGHTNESS,
                            source
                        ),
                    );
                }
                Ok(o) => {
                    let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                    markhor_core::log(
                        "markhor-session",
                        &format!(
                            "NIGHT_MODE_FAIL xrandr {} status={} {}",
                            args.join(" "),
                            o.status,
                            err
                        ),
                    );
                }
                Err(e) => markhor_core::log(
                    "markhor-session",
                    &format!("NIGHT_MODE_FAIL xrandr {}: {}", args.join(" "), e),
                ),
            }
        }
    }
}

/// Re-apply the pointer acceleration profile (mouse.toml
/// `accel_profile`, Settings -> Mouse) at login (v0.0.219).
/// Settings applies the libinput profile live via xinput but
/// persisted nothing, so a relogin/replug reset the device to
/// the libinput adaptive default and the Flat choice was
/// silently lost; Settings now persists it on a successful
/// apply and the session re-applies it here, before
/// components start. Every pointer device is tried (the
/// master pointer has no libinput property and fails, as it
/// does from Settings); success on at least one device is
/// applied, zero is an honest FAIL with the last status +
/// stderr. Absent/invalid choice leaves devices exactly as
/// the system set them. Never blocks the session.
fn apply_accel_profile() {
    let kv = markhor_core::read_toml_json(&markhor_core::config_file("mouse.toml"));
    let profile = match markhor_session::login::accel_profile_choice(&kv) {
        None => {
            markhor_core::log(
                "markhor-session",
                "ACCEL_PROFILE_SKIP no saved accel_profile in mouse.toml; pointer devices left as-is",
            );
            return;
        }
        Some(Err(e)) => {
            markhor_core::log("markhor-session", &format!("ACCEL_PROFILE_SKIP {}", e));
            return;
        }
        Some(Ok(p)) => p,
    };
    let list = match run_cmd("xinput", &["list"]) {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).into_owned(),
        Ok(o) => {
            let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
            markhor_core::log(
                "markhor-session",
                &format!("ACCEL_PROFILE_FAIL xinput list status={} {}", o.status, err),
            );
            return;
        }
        Err(e) => {
            markhor_core::log(
                "markhor-session",
                &format!("ACCEL_PROFILE_FAIL xinput list: {}", e),
            );
            return;
        }
    };
    let ids = markhor_session::login::parse_xinput_pointer_ids(&list);
    if ids.is_empty() {
        markhor_core::log(
            "markhor-session",
            "ACCEL_PROFILE_SKIP xinput reports no pointer devices",
        );
        return;
    }
    let mut applied = 0usize;
    let mut last_fail = String::new();
    for id in &ids {
        let args = markhor_session::login::accel_set_prop_args(id, &profile);
        match run_cmd_owned("xinput", &args) {
            Ok(o) if o.status.success() => applied += 1,
            Ok(o) => {
                let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                last_fail = format!("xinput {} status={} {}", args.join(" "), o.status, err);
            }
            Err(e) => last_fail = format!("xinput {}: {}", args.join(" "), e),
        }
    }
    if applied > 0 {
        println!("ACCEL_PROFILE_APPLIED profile={} devices={}", profile, applied);
        markhor_core::log(
            "markhor-session",
            &format!("ACCEL_PROFILE_APPLIED profile={} devices={}", profile, applied),
        );
    } else {
        markhor_core::log(
            "markhor-session",
            &format!("ACCEL_PROFILE_FAIL profile={} {}", profile, last_fail),
        );
    }
}


/// v0.0.232: re-apply Mouse depth tokens (mouse.toml
/// natural_scrolling / tapping / accel_speed, Settings ->
/// Mouse) and the Caps Lock remap (keyboard.toml
/// caps_remap, Settings -> Keyboard) at login. Absent
/// tokens leave devices exactly as the system set them;
/// failures log, never block the session.
fn apply_pointer_keyboard_tokens() {
    let mv = markhor_core::read_toml_json(&markhor_core::config_file("mouse.toml"));
    let natural = mv.get("natural_scrolling").and_then(|v| v.as_bool());
    let tapping = mv.get("tapping").and_then(|v| v.as_bool());
    let accel_speed = mv.get("accel_speed").and_then(|v| v.as_f64())
        .map(|v| v.clamp(-1.0, 1.0));
    // Batch 9 trackpad choices/toggles. Only values in
    // markhor_core::trackpad are ever passed to xinput.
    let choices: Vec<(&str, Vec<&str>)> = markhor_core::trackpad::CHOICES
        .iter()
        .filter_map(|(key, _, prop, _)| {
            let value = mv.get(*key).and_then(|v| v.as_str())?;
            markhor_core::trackpad::choice_values(key, value)
                .map(|values| (*prop, values))
        })
        .collect();
    let toggles: Vec<(&str, bool)> = markhor_core::trackpad::TOGGLES
        .iter()
        .filter_map(|(key, _, prop)| {
            mv.get(*key).and_then(|v| v.as_bool()).map(|on| (*prop, on))
        })
        .collect();
    if natural.is_some() || tapping.is_some() || accel_speed.is_some()
        || !choices.is_empty() || !toggles.is_empty() {
        if let Ok(o) = run_cmd("xinput", &["list"]) {
            let ids = markhor_session::login::parse_xinput_pointer_ids(
                &String::from_utf8_lossy(&o.stdout));
            let mut applied = 0usize;
            for id in &ids {
                let mut props: Vec<(&str, String)> = Vec::new();
                if let Some(n) = natural {
                    props.push(("libinput Natural Scrolling Enabled",
                                if n { "1".into() } else { "0".into() }));
                }
                if let Some(tp) = tapping {
                    props.push(("libinput Tapping Enabled",
                                if tp { "1".into() } else { "0".into() }));
                }
                if let Some(sp) = accel_speed {
                    props.push(("libinput Accel Speed",
                                format!("{:.2}", sp)));
                }
                for (prop, val) in props {
                    if run_cmd("xinput", &["set-prop", id, prop, &val])
                        .map(|o| o.status.success())
                        .unwrap_or(false)
                    {
                        applied += 1;
                    }
                }
                for (prop, values) in &choices {
                    let mut args = vec!["set-prop", id.as_str(), prop];
                    args.extend(values.iter().copied());
                    if run_cmd("xinput", &args)
                        .map(|o| o.status.success())
                        .unwrap_or(false)
                    {
                        applied += 1;
                    }
                }
                for (prop, on) in &toggles {
                    if run_cmd("xinput", &["set-prop", id, prop,
                               if *on { "1" } else { "0" }])
                        .map(|o| o.status.success())
                        .unwrap_or(false)
                    {
                        applied += 1;
                    }
                }
            }
            markhor_core::log("markhor-session", &format!(
                "POINTER_TOKENS_APPLIED natural={:?} tapping={:?} accel_speed={:?} choices={} toggles={} props={}",
                natural, tapping, accel_speed, choices.len(), toggles.len(), applied));
        }
    }
    let kv = markhor_core::read_toml_json(&markhor_core::config_file("keyboard.toml"));
    if let Some(choice) = kv.get("caps_remap").and_then(|v| v.as_str()) {
        if choice != "none" && !choice.is_empty() {
            let pke = run_cmd("xmodmap", &["-pke"])
                .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                .unwrap_or_default();
            // After a remap Caps_Lock may be gone from the
            // map; the evdev keycode 66 fallback matches
            // Settings' apply path.
            let code = markhor_core::caps_keycode(&pke).unwrap_or(66);
            match markhor_core::caps_remap_exprs(choice, code) {
                Some(exprs) => {
                    let mut ok = true;
                    for e in &exprs {
                        ok &= run_cmd("xmodmap", &["-e", e])
                            .map(|o| o.status.success())
                            .unwrap_or(false);
                    }
                    markhor_core::log("markhor-session", &format!(
                        "CAPS_REMAP_APPLIED choice={} keycode={} ok={}",
                        choice, code, ok));
                }
                None => markhor_core::log("markhor-session", &format!(
                    "CAPS_REMAP_SKIP invalid caps_remap {:?}", choice)),
            }
        }
    }
}

/// v0.0.232 low-power automation (Settings -> Battery
/// battery.toml low_power_auto/threshold): one latched
/// switch to the power-saver profile when discharging
/// at/below the threshold. Decision math is markhor-core's.
fn low_power_tick(latched: &mut bool) {
    let v = markhor_core::read_toml_json(&markhor_core::config_file("battery.toml"));
    let enabled = v.get("low_power_auto").and_then(|x| x.as_bool())
        .unwrap_or(false);
    if !enabled {
        *latched = false;
        return;
    }
    let threshold = v.get("low_power_threshold")
        .and_then(|x| x.as_i64()).unwrap_or(20).clamp(5, 90);
    let (percent, discharging) = match markhor_core::probe::battery() {
        markhor_core::probe::Probe::Available(b) => (
            b.get("percent").and_then(|p| p.as_i64()).unwrap_or(-1),
            b.get("status").and_then(|s| s.as_str()) == Some("Discharging"),
        ),
        _ => (-1, false),
    };
    if percent < 0 {
        return;
    }
    let (switch, new_latch) = markhor_core::low_power_decision(
        true, percent, discharging, threshold, *latched);
    *latched = new_latch;
    if switch {
        let r = run_cmd("powerprofilesctl", &["set", "power-saver"]);
        let ok = r.map(|o| o.status.success()).unwrap_or(false);
        println!("LOW_POWER_SWITCH percent={} threshold={} ok={}",
                 percent, threshold, ok);
        markhor_core::log("markhor-session", &format!(
            "LOW_POWER_SWITCH percent={} threshold={} ok={}",
            percent, threshold, ok));
    }
}

/// Re-apply the audible-bell token (sound.toml, Settings → Sound)
/// at login via xset (v0.0.9).
fn apply_sound_tokens() {
    let bell = markhor_core::read_toml_json(&markhor_core::config_file("sound.toml"))
        .get("bell")
        .and_then(|x| x.as_bool())
        .unwrap_or(true);
    let _ = run_cmd_status("xset", &["b", if bell { "on" } else { "off" }]);
    markhor_core::log("markhor-session", &format!("BELL_APPLIED {}", if bell { "on" } else { "off" }));
    // Batch 6 startup chime: off by default, played only
    // when the user opted in (sound.toml startup_chime).
    if markhor_core::play_ui_sound("startup") {
        markhor_core::log("markhor-session", "STARTUP_CHIME played");
    }
}

/// Export the saved language (language.toml, Settings →
/// Language & Region) into this process's environment
/// (v0.0.216). Called before anything is spawned, so every
/// component/plugin/autostart/alarm child inherits LANG (and
/// the derived LANGUAGE). Nothing saved = inherited env left
/// exactly as the display manager set it. Invalid saved value
/// = logged and ignored, never exported. An inherited LC_ALL
/// still overrides LANG for children (no LC_* convention in
/// Settings); say so in the log instead of pretending.
fn apply_language_env() {
    let kv = markhor_core::read_toml_json(&markhor_core::config_file("language.toml"));
    match markhor_session::login::language_choice(&kv) {
        None => markhor_core::log(
            "markhor-session",
            "LANGUAGE_APPLY_SKIP no saved locale in language.toml",
        ),
        Some(Err(e)) => markhor_core::log(
            "markhor-session",
            &format!("LANGUAGE_APPLY_FAIL {} in language.toml; keeping inherited LANG", e),
        ),
        Some(Ok(locale)) => {
            let pairs = markhor_session::login::language_env(&locale);
            for (k, v) in &pairs {
                std::env::set_var(k, v);
            }
            let desc: Vec<String> = pairs.iter().map(|(k, v)| format!("{}={}", k, v)).collect();
            println!("LANGUAGE_APPLIED {}", desc.join(" "));
            markhor_core::log(
                "markhor-session",
                &format!("LANGUAGE_APPLIED {}", desc.join(" ")),
            );
            if let Ok(lc_all) = std::env::var("LC_ALL") {
                if !lc_all.is_empty() {
                    markhor_core::log(
                        "markhor-session",
                        &format!(
                            "LANGUAGE_NOTE inherited LC_ALL={} overrides LANG for children",
                            lc_all
                        ),
                    );
                }
            }
        }
    }
}

/// Re-apply the saved keyboard layout/variant (keyboard.toml,
/// Settings → Keyboard) via setxkbmap (v0.0.216), before any
/// component starts so the first keystrokes use it. Nothing
/// saved = system layout left alone. Failure (missing
/// setxkbmap, unknown layout on this machine) is logged with
/// the backend's own error — never reported as applied.
fn apply_keyboard_layout() {
    let kv = markhor_core::read_toml_json(&markhor_core::config_file("keyboard.toml"));
    match markhor_session::login::keyboard_choice(&kv) {
        None => markhor_core::log(
            "markhor-session",
            "KEYBOARD_LAYOUT_SKIP no saved layout in keyboard.toml",
        ),
        Some(Err(e)) => markhor_core::log(
            "markhor-session",
            &format!("KEYBOARD_LAYOUT_FAIL {} in keyboard.toml; layout unchanged", e),
        ),
        Some(Ok(choice)) => {
            let args = markhor_session::login::setxkbmap_args(&choice);
            match run_cmd_owned("setxkbmap", &args) {
                Ok(o) if o.status.success() => {
                    println!("KEYBOARD_LAYOUT_APPLIED setxkbmap {}", args.join(" "));
                    markhor_core::log(
                        "markhor-session",
                        &format!("KEYBOARD_LAYOUT_APPLIED setxkbmap {}", args.join(" ")),
                    );
                }
                Ok(o) => {
                    let err = String::from_utf8_lossy(&o.stderr).trim().to_string();
                    markhor_core::log(
                        "markhor-session",
                        &format!(
                            "KEYBOARD_LAYOUT_FAIL setxkbmap {} status={} {}",
                            args.join(" "),
                            o.status,
                            err
                        ),
                    );
                }
                Err(e) => markhor_core::log(
                    "markhor-session",
                    &format!("KEYBOARD_LAYOUT_FAIL setxkbmap {}: {}", args.join(" "), e),
                ),
            }
        }
    }
}

/// Apply the mac-style terminal profile at login — ONLY on a
/// fresh account, explicit terminal.toml `apply_profile =
/// true` opt-in, or over Markhor-marked files (2026-12-29
/// owner defect: this used to overwrite his existing XFCE
/// terminal setup at every login). An existing unmarked
/// terminalrc/xfconf channel is preserved byte-for-byte and
/// logged as such. Values come from terminal.toml + the
/// user's metrics override (the Settings path applies with
/// the exact live metrics, under the same core decision).
fn apply_terminal_tokens() {
    let cfg = markhor_core::read_toml_json(&markhor_core::config_file("terminal.toml"));
    let profile = cfg.get("profile").and_then(|x| x.as_str()).unwrap_or("pro").to_string();
    let blink = cfg.get("cursor_blink").and_then(|x| x.as_bool()).unwrap_or(true);
    let pad = cfg.get("padding_px").and_then(|x| x.as_i64())
        .unwrap_or(10).clamp(0, 64) as i32;
    // v0.0.54: macOS Terminal has no in-window menubar.
    let show_menubar = cfg.get("show_menubar").and_then(|x| x.as_bool()).unwrap_or(false);
    let metrics = markhor_core::read_toml_json(&markhor_core::config_file("metrics.toml"));
    // v0.0.154: Reduce Transparency makes the terminal
    // background opaque too.
    let darkness = if metrics.get("reduce_transparency").and_then(|x| x.as_bool()).unwrap_or(false) {
        1.0
    } else {
        metrics.get("translucency_alpha").and_then(|x| x.as_f64())
            .filter(|n| n.is_finite()).unwrap_or(0.72).clamp(0.0, 1.0)
    };
    let font_size = cfg
        .get("font_size")
        .and_then(|x| x.as_f64())
        .filter(|n| n.is_finite())
        .unwrap_or_else(|| metrics.get("font_size").and_then(|x| x.as_f64())
            .filter(|n| n.is_finite()).unwrap_or(13.0) - 1.0)
        .clamp(6.0, 48.0);
    let applied = markhor_core::apply_terminal_profile(
        &profile,
        &markhor_core::terminal_font_family(),
        font_size,
        darkness,
        blink,
        pad,
        show_menubar,
    );
    if applied.is_empty() {
        match markhor_core::terminal_profile_decision() {
            _ if !markhor_core::terminal_profile_opt_in() => {
                // 2026-12-30: no opt-in = no writes into
                // xfce/gtk config, fresh account included.
                markhor_core::log("markhor-session",
                    "TERMINAL_PROFILE_PRESERVED no opt-in; user terminal/XFCE/GTK config left untouched (set terminal.toml apply_profile=true to opt in)");
            }
            _ => {
                markhor_core::log("markhor-session", "TERMINAL_PROFILE_MISSING template not found");
            }
        }
    } else {
        markhor_core::log("markhor-session", &format!("TERMINAL_PROFILE_APPLIED profile={} decision={:?}",
            applied, markhor_core::terminal_profile_decision()));
    }
}

/// Spawn one component. The error is RETURNED, not logged here:
/// the supervisor decides how (and how often) a failure is
/// logged — under the old log-here-and-respawn-instantly shape a
/// dead display produced ~60,000 log lines (item Q1).
fn spawn(spec: &markhor_session::Component) -> Result<Child, String> {
    if spec.exec.is_empty() {
        return Err("empty exec".to_string());
    }
    Command::new(&spec.exec[0])
        .args(&spec.exec[1..])
        .stdin(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())
}

/// Polkit authentication agent (v0.0.12 item N1, v0.0.230
/// owner round 2 slice 7): PackageKit transactions from
/// markhor-store and service actions (timedate1, udisks2, …)
/// are interactive, and polkit can only prompt when an
/// agent is registered for the session. Without one,
/// every install in a real session died with "Failed to
/// obtain authentication" (error 48) and nothing on
/// screen — the owner's "applications not installing"
/// report; with lxpolkit it prompted through a GTK dialog
/// — the owner's round-2 screenshot.
///
/// First choice is now our own markhor-polkit-agent (macOS
/// sheet, password relayed only to polkit's setuid
/// helper). It prints POLKIT_AGENT_READY once registered
/// with polkitd, or POLKIT_AGENT_REGISTER_FAILED + exit 2
/// when it cannot register (no polkitd / helper / system
/// bus / session). Only then does the session start a
/// fallback agent (lxpolkit first — mate-polkit is broken
/// without org.gnome.SessionManager, proven by the N1 VPS
/// proof: it crashes on the uncreated client object when
/// a challenge arrives and shows no dialog; lxpolkit
/// tracks the session through logind directly). The
/// choice and every fallback reason are logged honestly.
/// The Markhor agent is supervised: a crash restarts it with
/// backoff (bounded), then falls back like a
/// registration failure. Logout stops supervision (the
/// session sweep terminates the agent itself).
fn start_polkit_agent(logout: Arc<std::sync::atomic::AtomicBool>) {
    let (outcome_tx, outcome_rx) =
        std::sync::mpsc::channel::<&'static str>();
    std::thread::spawn(move || {
        polkit_agent_supervisor(logout, outcome_tx);
    });
    // Wait briefly so the agent decision lands in the log
    // before SESSION_STARTED (proofs grep the order); a
    // slow registration continues in the supervisor
    // thread and still falls back if it fails.
    match outcome_rx.recv_timeout(Duration::from_secs(4)) {
        Ok(_) => {}
        Err(_) => {
            markhor_core::log(
                "markhor-session",
                "POLKIT_AGENT registration still pending; session continues",
            );
        }
    }
}

/// Supervisor thread for markhor-polkit-agent (see
/// start_polkit_agent). Sends exactly one outcome
/// ("markhor" / "fallback" / "none") for the first decision.
fn polkit_agent_supervisor(
    logout: Arc<std::sync::atomic::AtomicBool>,
    outcome_tx: std::sync::mpsc::Sender<&'static str>,
) {
    use std::io::BufRead;
    use std::sync::atomic::Ordering;
    // Prefer the binary beside markhor-session (installed
    // layout and dev tree alike), else PATH.
    let agent_bin = std::env::current_exe()
        .ok()
        .and_then(|exe| {
            let cand = exe.with_file_name("markhor-polkit-agent");
            cand.exists().then(|| cand.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "markhor-polkit-agent".to_string());
    let mut outcome_sent = false;
    let send_outcome = |v: &'static str, sent: &mut bool| {
        if !*sent {
            *sent = true;
            let _ = outcome_tx.send(v);
        }
    };
    let mut restarts = 0u32;
    loop {
        if logout.load(Ordering::SeqCst) {
            return;
        }
        let spawned = Command::new(&agent_bin)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let mut child = match spawned {
            Ok(c) => c,
            Err(e) => {
                markhor_core::log(
                    "markhor-session",
                    &format!(
                        "POLKIT_AGENT_FAIL markhor-polkit-agent spawn: {e}; starting fallback"
                    ),
                );
                let started = start_fallback_polkit_agent();
                send_outcome(
                    if started { "fallback" } else { "none" },
                    &mut outcome_sent,
                );
                return;
            }
        };
        let pid = child.id();
        let (line_tx, line_rx) = std::sync::mpsc::channel::<String>();
        if let Some(stdout) = child.stdout.take() {
            std::thread::spawn(move || {
                let reader = std::io::BufReader::new(stdout);
                for line in reader.lines() {
                    match line {
                        Ok(l) => {
                            if line_tx.send(l).is_err() {
                                break;
                            }
                        }
                        Err(_) => break,
                    }
                }
            });
        }
        // Registration handshake: first stdout line decides.
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut ready = false;
        let mut fail_reason = String::new();
        while Instant::now() < deadline {
            match line_rx.recv_timeout(Duration::from_millis(200)) {
                Ok(line) if line.starts_with("POLKIT_AGENT_READY") => {
                    ready = true;
                    println!("POLKIT_AGENT markhor-polkit-agent pid={pid}");
                    markhor_core::log(
                        "markhor-session",
                        &format!("POLKIT_AGENT markhor-polkit-agent ({line})"),
                    );
                    send_outcome("markhor", &mut outcome_sent);
                    break;
                }
                Ok(line)
                    if line.starts_with("POLKIT_AGENT_REGISTER_FAILED") =>
                {
                    fail_reason = line;
                    break;
                }
                Ok(line) => {
                    markhor_core::log("markhor-session", &format!("polkit: {line}"));
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if matches!(child.try_wait(), Ok(Some(_))) {
                        fail_reason =
                            "markhor-polkit-agent exited during registration"
                                .into();
                        break;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    fail_reason =
                        "markhor-polkit-agent closed stdout during registration"
                            .into();
                    break;
                }
            }
        }
        if !ready {
            if fail_reason.is_empty() {
                fail_reason = "registration timed out".into();
            }
            kill_and_reap(&mut child);
            markhor_core::log(
                "markhor-session",
                &format!(
                    "POLKIT_AGENT_FAIL markhor-polkit-agent {fail_reason}; starting fallback"
                ),
            );
            let started = start_fallback_polkit_agent();
            send_outcome(
                if started { "fallback" } else { "none" },
                &mut outcome_sent,
            );
            return;
        }
        // Registered: monitor until exit, forwarding the
        // agent's AUTH_* lines to the session log.
        let status = loop {
            match line_rx.recv_timeout(Duration::from_millis(250)) {
                Ok(line) => {
                    markhor_core::log("markhor-session", &format!("polkit: {line}"));
                }
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                    if let Ok(Some(s)) = child.try_wait() {
                        break s;
                    }
                }
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    match child.wait() {
                        Ok(s) => break s,
                        Err(e) => {
                            markhor_core::log(
                                "markhor-session",
                                &format!(
                                    "POLKIT_AGENT_FAIL markhor-polkit-agent wait: {e}; starting fallback"
                                ),
                            );
                            start_fallback_polkit_agent();
                            return;
                        }
                    }
                }
            }
        };
        if logout.load(Ordering::SeqCst) {
            return;
        }
        restarts += 1;
        if restarts > 3 {
            markhor_core::log(
                "markhor-session",
                &format!(
                    "POLKIT_AGENT_FAIL markhor-polkit-agent exited ({status}) after {restarts} restarts; starting fallback"
                ),
            );
            start_fallback_polkit_agent();
            return;
        }
        let backoff = Duration::from_secs(1u64 << (restarts - 1));
        markhor_core::log(
            "markhor-session",
            &format!(
                "POLKIT_AGENT markhor-polkit-agent exited ({status}); restart {restarts} in {}s",
                backoff.as_secs()
            ),
        );
        let until = Instant::now() + backoff;
        while Instant::now() < until {
            if logout.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Fallback agents, lxpolkit first (see start_polkit_agent
/// for why mate-polkit cannot lead). Fire-and-forget: if
/// it exits, prompts fall back to polkit's
/// non-interactive answer and markhor-store shows the error.
/// Returns whether one started.
fn start_fallback_polkit_agent() -> bool {
    const CANDIDATES: &[&str] = &[
        "/usr/bin/lxpolkit",
        "/usr/libexec/polkit-mate-authentication-agent-1",
        "/usr/lib/polkit-mate/polkit-mate-authentication-agent-1",
        "/usr/lib/x86_64-linux-gnu/polkit-mate/polkit-mate-authentication-agent-1",
        // Multi-arch (0.1.4): Debian multiarch triplet dirs for
        // arm64 / armhf (Raspberry Pi) / i386 installs.
        "/usr/lib/aarch64-linux-gnu/polkit-mate/polkit-mate-authentication-agent-1",
        "/usr/lib/arm-linux-gnueabihf/polkit-mate/polkit-mate-authentication-agent-1",
        "/usr/lib/i386-linux-gnu/polkit-mate/polkit-mate-authentication-agent-1",
        "/usr/lib/polkit-gnome/polkit-gnome-authentication-agent-1",
        "/usr/libexec/polkit-gnome-authentication-agent-1",
        "/usr/lib/x86_64-linux-gnu/libexec/polkit-kde-authentication-agent-1",
        "/usr/lib/aarch64-linux-gnu/libexec/polkit-kde-authentication-agent-1",
        "/usr/lib/arm-linux-gnueabihf/libexec/polkit-kde-authentication-agent-1",
        "/usr/lib/i386-linux-gnu/libexec/polkit-kde-authentication-agent-1",
        "/usr/lib/polkit-kde-authentication-agent-1",
        "/usr/bin/polkit-mate-authentication-agent-1",
        "/usr/bin/polkit-gnome-authentication-agent-1",
        "/usr/libexec/polkit-kde-authentication-agent-1",
    ];
    for cand in CANDIDATES {
        if std::path::Path::new(cand).exists() {
            match Command::new(cand).stdin(Stdio::null()).spawn() {
                Ok(child) => {
                    println!("POLKIT_AGENT {} pid={}", cand, child.id());
                    markhor_core::log(
                        "markhor-session",
                        &format!("POLKIT_AGENT_FALLBACK {cand}"),
                    );
                    std::mem::forget(child);
                    return true;
                }
                Err(e) => {
                    markhor_core::log(
                        "markhor-session",
                        &format!("POLKIT_AGENT_FAIL {cand} {e}"),
                    );
                }
            }
        }
    }
    // PATH fallback for layouts the table missed (same
    // order: lxpolkit first).
    for name in ["lxpolkit", "polkit-mate-authentication-agent-1", "polkit-gnome-authentication-agent-1", "polkit-kde-authentication-agent-1"] {
        if markhor_core::apps::exe_exists(name) {
            if let Ok(child) = Command::new(name).stdin(Stdio::null()).spawn() {
                println!("POLKIT_AGENT {} pid={}", name, child.id());
                markhor_core::log(
                    "markhor-session",
                    &format!("POLKIT_AGENT_FALLBACK {name}"),
                );
                std::mem::forget(child);
                return true;
            }
        }
    }
    println!("POLKIT_AGENT none");
    markhor_core::log(
        "markhor-session",
        "POLKIT_AGENT none installed (installs that need authentication will fail with polkit's error, shown by markhor-store)",
    );
    false
}

/// Apply the restart policy after one failure (exit or failed
/// spawn): either schedule the next attempt after the backoff
/// delay, or give up with ONE clear log line. This is the whole
/// Q1 contract — a crash loop can now cost at most
/// MAX_CONSECUTIVE_FAILURES exit lines + one give-up line per
/// component, and the supervisor never spins. Returns a short
/// description of the decision for the caller's single log line.
fn schedule_restart(name: &str, r: &mut Running, runtime: Duration) -> String {
    if !r.spec.restart {
        return "not supervised for restart".to_string();
    }
    match r.policy.on_exit(runtime) {
        Decision::RestartAfter(delay) => {
            r.restart_at = Some(Instant::now() + delay);
            format!(
                "restart in {:.1}s (consecutive failures {})",
                delay.as_secs_f64(),
                r.policy.failures()
            )
        }
        Decision::GiveUp => {
            r.gave_up = true;
            r.restart_at = None;
            println!(
                "SUPERVISOR_GIVE_UP {} failures={} last_error={}",
                name,
                r.policy.failures(),
                r.last_error
            );
            // Round-4: give-up was log-only — the panel/Dock
            // simply never came back with no explanation on
            // screen. Notify (best effort: if markhor-notify
            // itself gave up, the log line remains).
            let _ = Command::new("notify-send")
                .args(["-a", "Markhor",
                       &format!("{} stopped and could not restart", name),
                       &format!("Last error: {}. Log out and back in to try again.", r.last_error)])
                .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
                .spawn();
            format!(
                "gave up after {} consecutive instant failures; last error: {}",
                r.policy.failures(),
                r.last_error
            )
        }
    }
}

/// Session-end sweep (2026-12-14 orphan incident): user apps
/// are launched by the dock/launcher, not supervised here, so
/// stopping the components alone left them behind — and an
/// app that survived display loss spun at 100% CPU for days.
/// Terminate every markhor-* process belonging to this session
/// (same uid, exact DISPLAY match — see markhor_session::sweep),
/// SIGTERM first, SIGKILL for survivors after a short grace.
/// PID-scoped throughout; another session's apps are never
/// touched. Returns how many processes were terminated.
/// S5-005 follow-up: a CONFIRMED logout first asks every
/// client window to close politely (WM IPC close =
/// WM_DELETE_WINDOW where advertised), so apps save state
/// and foreign apps get their save prompt, instead of the
/// old straight-to-SIGTERM sweep. Bounded grace: a hung
/// app or an unanswered prompt cannot block logout forever
/// (the confirm dialog already warned unsaved changes may
/// be lost); the markhor-* sweep and display teardown
/// follow as before. Shell surfaces are skipped — the
/// supervisor stops its own components next.
fn close_clients_politely() {
    let Ok((conn, screen)) = markhor_x11::connect() else { return };
    let root = markhor_x11::root(&conn, screen);
    let Ok(atoms) = markhor_x11::Atoms::load(&conn) else { return };
    let clients: Vec<u32> =
        markhor_x11::get_cardinals(&conn, root, atoms.net_client_list)
            .into_iter().filter(|w| {
                let (i, c) = markhor_x11::window_class(&conn, *w);
                let key = if !c.is_empty() { c } else { i };
                !matches!(key.as_str(),
                    "markhor-wm" | "markhor-dock" | "markhor-panel"
                    | "markhor-widgets" | "markhor-notify"
                    | "markhor-launcher" | "markhor-control")
            }).collect();
    if clients.is_empty() { return; }
    for w in &clients {
        let _ = markhor_ipc::call("wm",
            &serde_json::json!({"cmd": "close", "window": w}));
    }
    markhor_core::log("markhor-session",
        &format!("logout: WM_DELETE to {} client(s)", clients.len()));
    let deadline = Instant::now() + Duration::from_millis(2500);
    while Instant::now() < deadline {
        let left = markhor_x11::get_cardinals(&conn, root, atoms.net_client_list);
        if !clients.iter().any(|w| left.contains(w)) { break; }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn sweep_session_apps(reason: &str) -> usize {
    use std::os::unix::fs::MetadataExt;
    let our_display = std::env::var("DISPLAY").unwrap_or_default();
    if our_display.is_empty() {
        return 0;
    }
    let self_pid = std::process::id();
    let our_uid = std::fs::metadata("/proc/self").map(|m| m.uid()).unwrap_or(u32::MAX);
    let mut pids: Vec<u32> = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for e in rd.flatten() {
            let fname = e.file_name();
            let Some(s) = fname.to_str() else { continue };
            let Ok(pid) = s.parse::<u32>() else { continue };
            if pid == self_pid {
                continue;
            }
            if std::fs::metadata(e.path()).map(|m| m.uid()).unwrap_or(u32::MAX) != our_uid {
                continue;
            }
            let exe_name = std::fs::read_link(e.path().join("exe"))
                .ok()
                .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                .unwrap_or_default();
            let environ = std::fs::read(e.path().join("environ")).unwrap_or_default();
            let display_env = environ
                .split(|b| *b == 0)
                .filter_map(|kv| std::str::from_utf8(kv).ok())
                .find_map(|kv| kv.strip_prefix("DISPLAY="));
            if markhor_session::sweep::is_session_app(&exe_name, display_env, &our_display) {
                pids.push(pid);
            }
        }
    }
    if pids.is_empty() {
        return 0;
    }
    markhor_core::log(
        "markhor-session",
        &format!("{reason}: terminating {} session app(s) {pids:?}", pids.len()),
    );
    let signal = |sig: &str, targets: &[u32]| {
        if targets.is_empty() {
            return;
        }
        let mut args: Vec<String> = vec![sig.to_string()];
        args.extend(targets.iter().map(|pid| pid.to_string()));
        let _ = run_cmd_owned("kill", &args);
    };
    signal("-TERM", &pids);
    // Grace period: apps exit on SIGTERM/display loss in well
    // under a second; poll briefly, then SIGKILL survivors so
    // session end can never leave a spinner behind.
    let deadline = Instant::now() + Duration::from_secs(2);
    let mut survivors: Vec<u32> = pids.clone();
    while Instant::now() < deadline {
        survivors.retain(|pid| std::path::Path::new(&format!("/proc/{pid}")).exists());
        if survivors.is_empty() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if !survivors.is_empty() {
        markhor_core::log(
            "markhor-session",
            &format!("{reason}: SIGKILL {} survivor(s) {survivors:?}", survivors.len()),
        );
        signal("-KILL", &survivors);
    }
    pids.len()
}

/// R8: lock on suspend + logind Lock signal. Nothing
/// listened before, so Sleep (panel/launcher/lid) resumed
/// straight into the unlocked session, and
/// `loginctl lock-session` did nothing. A delay inhibitor
/// holds sleep until the lock window is up (bounded).
/// require_password=false in lock.toml opts out, exactly
/// like the saver wake path. No system bus = logged, the
/// idle watcher still covers idle.
fn start_sleep_lock_listener() {
    std::thread::spawn(|| {
        let conn = match zbus::blocking::Connection::system() {
            Ok(c) => c,
            Err(e) => {
                markhor_core::log("markhor-session",
                    &format!("sleep-lock listener: no system bus ({e})"));
                return;
            }
        };
        let mgr = match zbus::blocking::Proxy::new(&conn,
            "org.freedesktop.login1", "/org/freedesktop/login1",
            "org.freedesktop.login1.Manager") {
            Ok(p) => p,
            Err(e) => {
                markhor_core::log("markhor-session",
                    &format!("sleep-lock listener: logind unavailable ({e})"));
                return;
            }
        };
        // Delay inhibitor fd: held while we lock, released
        // after. Re-taken after every resume.
        let take_inhibitor = |mgr: &zbus::blocking::Proxy| {
            mgr.call::<_, _, zbus::zvariant::OwnedFd>("Inhibit",
                &("sleep", "Markhor", "Lock screen before sleep", "delay"))
                .ok()
        };
        let mut inhibitor: Option<zbus::zvariant::OwnedFd> = take_inhibitor(&mgr);
        let _ = &inhibitor; // held for its Drop (delay lock)
        let signals = match mgr.receive_all_signals() {
            Ok(s) => s,
            Err(e) => {
                markhor_core::log("markhor-session",
                    &format!("sleep-lock listener: signals failed ({e})"));
                return;
            }
        };
        // Session Lock signal (loginctl lock-session).
        if let Ok(path) = mgr.call::<_, _, zbus::zvariant::OwnedObjectPath>(
            "GetSessionByPID", &(std::process::id(),)) {
            if let Ok(sess) = zbus::blocking::Proxy::new(&conn,
                "org.freedesktop.login1", path.as_str(),
                "org.freedesktop.login1.Session") {
                if let Ok(lock_signals) = sess.receive_signal("Lock") {
                    std::thread::spawn(move || {
                        for _ in lock_signals {
                            lock_now("logind Lock signal");
                        }
                    });
                }
            }
        }
        markhor_core::log("markhor-session",
            "sleep-lock listener ready (PrepareForSleep + Lock)");
        println!("SLEEP_LOCK_LISTENER_READY");
        for msg in signals {
            let member = msg.header().member()
                .map(|m| m.to_string()).unwrap_or_default();
            if member != "PrepareForSleep" { continue; }
            let going_down: bool = msg.body().deserialize().unwrap_or(false);
            if going_down {
                lock_now("PrepareForSleep");
                // Give the lock window time to map before
                // releasing the delay inhibitor.
                std::thread::sleep(Duration::from_millis(600));
                drop(inhibitor.take());
            } else {
                inhibitor = take_inhibitor(&mgr);
                let _ = &inhibitor;
                markhor_core::log("markhor-session", "resumed from sleep");
            }
        }
    });
}

fn lock_now(why: &str) {
    let v = markhor_core::read_toml_json(&markhor_core::config_file("lock.toml"));
    let require = v.get("require_password").and_then(|x| x.as_bool())
        .unwrap_or(true);
    if !require {
        markhor_core::log("markhor-session",
            &format!("{why}: require_password off, not locking"));
        return;
    }
    if proc_running("markhor-lock") || proc_running("markhor-saver") {
        return;
    }
    match spawn_idle("markhor-lock") {
        Some(mut child) => {
            markhor_core::log("markhor-session",
                &format!("{why}: lock started"));
            println!("SLEEP_LOCK_STARTED why={why}");
            std::thread::spawn(move || { let _ = child.wait(); });
        }
        None => markhor_core::log("markhor-session",
            &format!("{why}: markhor-lock spawn FAILED")),
    }
}

/// R8 first-run: fresh profile = no Markhor config yet and
/// no welcome marker. Existing users (config present, no
/// marker) get the marker written silently — no surprise
/// setup window on upgrade.
#[derive(Debug, PartialEq)]
enum WelcomeDecision { Show, SkipDone, SkipExisting }

fn welcome_decision(marker_exists: bool, has_config: bool) -> WelcomeDecision {
    if marker_exists {
        WelcomeDecision::SkipDone
    } else if has_config {
        WelcomeDecision::SkipExisting
    } else {
        WelcomeDecision::Show
    }
}

fn first_run_welcome_needed() -> bool {
    let marker = markhor_core::config_file("welcome-done");
    let known = ["theme.toml", "dock.toml", "session.toml",
        "lock.toml", "notify.toml", "metrics.toml"];
    let has_config = known.iter()
        .any(|f| markhor_core::config_file(f).exists());
    match welcome_decision(marker.exists(), has_config) {
        WelcomeDecision::Show => true,
        WelcomeDecision::SkipDone => false,
        WelcomeDecision::SkipExisting => {
            let _ = markhor_core::write_atomic(&marker, "existing profile\n");
            false
        }
    }
}

/// R26: one session per runtime dir. A second
/// markhor-session (double login, manual run beside the
/// real one) spawned a duplicate WM/panel/Dock set and
/// stole the IPC sockets (serve() unlinks the path).
/// flock on runtime_dir/session.lock, held for life;
/// the fd is intentionally leaked. Returns false when
/// another live session holds it.
fn acquire_single_instance() -> bool {
    use std::os::unix::io::AsRawFd;
    let path = markhor_core::runtime_dir().join("session.lock");
    let file = match std::fs::OpenOptions::new()
        .create(true).write(true).truncate(false).open(&path) {
        Ok(f) => f,
        Err(e) => {
            markhor_core::log("markhor-session",
                &format!("SESSION_LOCK open failed ({e}); continuing"));
            return true;
        }
    };
    extern "C" { fn flock(fd: i32, operation: i32) -> i32; }
    const LOCK_EX_NB: i32 = 2 | 4;
    if unsafe { flock(file.as_raw_fd(), LOCK_EX_NB) } != 0 {
        return false;
    }
    std::mem::forget(file);
    true
}

fn main() {
    if !acquire_single_instance() {
        markhor_core::log("markhor-session",
            "SESSION_FATAL another markhor-session is already running for this runtime dir; exiting");
        eprintln!("markhor-session: another session is already running");
        std::process::exit(1);
    }
    // Item Q2 first: nothing (polkit agent, xrandr/xset token
    // application, components) starts against a display that is
    // not accepting connections yet.
    wait_for_display();
    // 0.1.4: a previous session in this same X server may
    // have left its compositor decision on the root (the
    // server does not reset while any client stays
    // connected). Clear it BEFORE spawning anything, or
    // shell surfaces pick their window depth from the stale
    // decision — the comp-on black Dock slab.
    if let Ok((conn, screen)) = markhor_x11::connect() {
        let root = markhor_x11::root(&conn, screen);
        markhor_x11::clear_comp_decision(&conn, root);
    }
    // v0.0.233 (audit E2.4/E2.2): name the desktop so
    // OnlyShowIn/NotShowIn, portals.conf selection
    // (markhor-portals.conf) and GTK portal use all key
    // off Markhor. Inherited by every child below.
    std::env::set_var("XDG_CURRENT_DESKTOP", "Markhor");
    std::env::set_var("XDG_SESSION_DESKTOP", "Markhor");
    std::env::set_var("DESKTOP_SESSION", "markhor");
    if std::env::var("GTK_USE_PORTAL").is_err() {
        std::env::set_var("GTK_USE_PORTAL", "1");
    }
    // 2026-12-19 toolkit audit #4: Qt apps were unthemed
    // Fusion, light even in Markhor Dark, wrong font. The
    // gtk3 platform theme (qt5/qt6-gtk-platformtheme,
    // Recommends) builds the Qt palette + font from the
    // generated Markhor GTK theme's named colours. If the
    // plugin is absent Qt warns and falls back to Fusion —
    // no worse than before. A user's own choice wins.
    if std::env::var("QT_QPA_PLATFORMTHEME").is_err() {
        std::env::set_var("QT_QPA_PLATFORMTHEME", "gtk3");
    }
    // R33 (proved live): GtkSettings reads a distro
    // /etc/gtk-3.0/settings.ini AFTER XSETTINGS, so on
    // Ubuntu gtk-theme-name=Yaru + no prefer-dark beat
    // the published Markhor theme — GTK apps stayed
    // light Yaru in Markhor Dark (chooser body white,
    // theme-name read back as Yaru). Writing the user's
    // gtk settings.ini is exactly the overwrite the
    // owner rejected; GTK_THEME is the session-scoped
    // override GTK itself provides (env beats
    // settings.ini, dies with the session, inherited by
    // children). The generated gtk.css always carries
    // the current mode's palette, so no :dark suffix.
    // A user's own GTK_THEME, the gtk_follow_theme
    // escape hatch, and high-contrast all win.
    if std::env::var("GTK_THEME").is_err() {
        let theme = markhor_theme::Theme::load();
        let m = theme.metrics();
        if m.gtk_follow_theme && theme.mode != "high-contrast" {
            std::env::set_var("GTK_THEME", "Markhor");
        }
    }
    // R58 session-scoped file defaults: our mimeapps.list
    // lives in Markhor's own config dir, prepended to
    // XDG_CONFIG_DIRS for this session only — the user's
    // ~/.config/mimeapps.list (Xfce) is never touched.
    {
        let dir = markhor_core::config_dir().join("session-config");
        let _ = std::fs::create_dir_all(&dir);
        // R67: kept identical to packaging/markhor-mimeapps.list
        // (session copy had drifted: no wav/quicktime/executable,
        // no text/image/video long tail — those fell through to
        // foreign defaults, e.g. Chrome search).
        let _ = std::fs::write(dir.join("mimeapps.list"),
            "[Default Applications]\n\
             inode/directory=markhor-files.desktop\n\
             audio/mpeg=markhor-music.desktop\n\
             audio/flac=markhor-music.desktop\n\
             audio/ogg=markhor-music.desktop\n\
             audio/wav=markhor-music.desktop\n\
             audio/mp4=markhor-music.desktop\n\
             audio/x-m4a=markhor-music.desktop\n\
             audio/aac=markhor-music.desktop\n\
             audio/opus=markhor-music.desktop\n\
             video/mp4=markhor-player.desktop\n\
             video/x-matroska=markhor-player.desktop\n\
             video/webm=markhor-player.desktop\n\
             video/quicktime=markhor-player.desktop\n\
             video/x-msvideo=markhor-player.desktop\n\
             video/mpeg=markhor-player.desktop\n\
             video/x-m4v=markhor-player.desktop\n\
             image/png=markhor-preview.desktop\n\
             image/jpeg=markhor-preview.desktop\n\
             image/gif=markhor-preview.desktop\n\
             image/webp=markhor-preview.desktop\n\
             image/svg+xml=markhor-preview.desktop\n\
             image/tiff=markhor-preview.desktop\n\
             image/bmp=markhor-preview.desktop\n\
             application/pdf=markhor-preview.desktop\n\
             text/plain=markhor-preview.desktop\n\
             application/vnd.debian.binary-package=markhor-store.desktop\n\
             application/x-deb=markhor-store.desktop\n\
             application/x-executable=markhor-files.desktop\n\
             application/vnd.appimage=markhor-files.desktop\n\
             ");
        let prev = std::env::var("XDG_CONFIG_DIRS")
            .unwrap_or_else(|_| "/etc/xdg".into());
        std::env::set_var("XDG_CONFIG_DIRS",
            format!("{}:{}", dir.display(), prev));
    }
    markhor_core::log("markhor-session",
        "SESSION_ENV XDG_CURRENT_DESKTOP=Markhor GTK_USE_PORTAL=1");
    // v0.0.216: saved language first (env, inherited by every
    // child spawned below), then saved keyboard layout, both
    // before the polkit agent and components start.
    apply_language_env();
    apply_keyboard_layout();
    // Created before the polkit agent so its supervisor
    // thread can stop restarting at logout.
    let logout = Arc::new(std::sync::atomic::AtomicBool::new(false));
    start_polkit_agent(logout.clone());
    apply_display_tokens();
    // v0.0.217: Night Mode after the display mode/scale apply
    // (which can reset gamma), before components start.
    apply_night_mode();
    // 2026-12-24 perf round: sound/terminal/pointer tokens
    // and the hardware probe are subprocess chains (pactl,
    // fc-list + xfconf-query, xinput list + per-device
    // xinput, nmcli/bluetoothctl/...) that ran sequentially
    // BEFORE the WM/panel/Dock were even spawned — on the
    // weak RDP box that is seconds of blank desktop at
    // login. None of them gates a component's first paint
    // (keyboard layout + display above do), so they run on
    // a side thread while components start. Sequential
    // within the thread: accel and pointer/keyboard both
    // drive xinput/xset and must not interleave.
    std::thread::spawn(|| {
        apply_sound_tokens();
        apply_terminal_tokens();
        apply_accel_profile();
        apply_pointer_keyboard_tokens();
        // Item J2: degraded-mode logging — one line per
        // hardware feature (found via what source /
        // unavailable why) so proot-style failures are
        // diagnosable from the session log.
        for line in markhor_core::probe::summary_lines() {
            markhor_core::log("markhor-session", &line);
        }
    });
    let components = markhor_session::load_components();
    let state: Arc<Mutex<HashMap<String, Running>>> = Arc::new(Mutex::new(HashMap::new()));

    {
        let mut map = state.lock().unwrap();
        for spec in &components {
            match spawn(spec) {
                Ok(child) => {
                    markhor_core::log("markhor-session", &format!("started {} pid={}", spec.name, child.id()));
                    map.insert(spec.name.clone(), Running::new(child, spec.clone()));
                }
                Err(e) => {
                    // Still supervised: enter through the same
                    // backoff path as a crash, so a component
                    // that cannot spawn at login retries a
                    // bounded number of times instead of either
                    // vanishing silently or spinning.
                    markhor_core::log("markhor-session", &format!("spawn {} failed: {}", spec.name, e));
                    let mut r = Running {
                        child: None,
                        restarts: 0,
                        spec: spec.clone(),
                        started_at: Instant::now(),
                        policy: RestartPolicy::new(),
                        restart_at: None,
                        gave_up: false,
                        last_error: e,
                    };
                    let decision = schedule_restart(&spec.name, &mut r, Duration::ZERO);
                    markhor_core::log("markhor-session", &format!("{} {}", spec.name, decision));
                    map.insert(spec.name.clone(), r);
                }
            }
        }
    }

    // Plugins: separate supervised processes from plugins.toml.
    for spec in markhor_session::load_plugins() {
        markhor_core::log("markhor-session", &format!("plugin loaded: {}", spec.name));
        match spawn(&spec) {
            Ok(child) => {
                state.lock().unwrap().insert(spec.name.clone(), Running::new(child, spec));
            }
            Err(e) => {
                markhor_core::log("markhor-session", &format!("spawn {} failed: {}", spec.name, e));
            }
        }
    }

    for e in markhor_session::autostart_entries() {
        if let Some(why) = &e.hidden_reason {
            markhor_core::log("markhor-session", &format!(
                "autostart-hidden {} ({})", e.file, why));
        }
    }
    // XDG autostart (fire and forget; not supervised).
    for (name, exec) in markhor_session::autostart_commands() {
        markhor_core::log("markhor-session", &format!("autostart {}", name));
        // Round-4: silent spawn failure (missing binary,
        // permission denied, empty Exec) meant a login app
        // simply never appeared. Watched launch logs +
        // notifies spawn and early-death failures.
        if exec.is_empty() {
            markhor_core::log("markhor-session", &format!(
                "LAUNCH_FAIL app={} error=empty Exec line in autostart entry",
                name));
        } else {
            // Login helpers: human name, log-only
            // failure — no shell-error notification
            // at every login.
            markhor_core::apps::launch_named(&exec, &name, false);
        }
    }

    // R8: sleep/lock listener + first-run welcome.
    start_sleep_lock_listener();
    if first_run_welcome_needed() {
        // R47: a fresh profile may have no standard user
        // folders at all (Minder favourites were dead
        // clicks). Create them once, here, honouring
        // user-dirs.dirs; never on later logins.
        let home = markhor_core::home_dir();
        let ud = std::fs::read_to_string(home.join(".config/user-dirs.dirs")).ok();
        let made = markhor_core::ensure_user_dirs(&home, ud.as_deref());
        if !made.is_empty() {
            markhor_core::log("markhor-session",
                &format!("first run: created {} user folder(s)", made.len()));
        }
        markhor_core::log("markhor-session", "first run: welcome");
        println!("FIRST_RUN_WELCOME");
        let sibling = std::env::current_exe().ok()
            .and_then(|e| e.parent().map(|d| d.join("markhor-welcome")))
            .filter(|p| p.is_file());
        let program: std::ffi::OsString = match sibling {
            Some(p) => p.into_os_string(),
            None => "markhor-welcome".into(),
        };
        match Command::new(program).stdin(Stdio::null()).spawn() {
            Ok(mut child) => {
                std::thread::spawn(move || { let _ = child.wait(); });
            }
            Err(e) => {
                // R164: a missing/broken welcome binary must
                // not retry every login — ensure_user_dirs
                // above would recreate folders the user
                // deleted, forever. Mark done, log plainly.
                markhor_core::log("markhor-session",
                    &format!("welcome spawn failed: {e} (marking first-run done)"));
                let _ = markhor_core::write_atomic(
                    &markhor_core::config_file("welcome-done"),
                    "welcome spawn failed\n");
            }
        }
    }

    // Pointer & keyboard tokens (v0.0.8): Settings applies these via
    // xset the moment they change; the session re-applies them at
    // every login so they survive restarts (previously key repeat
    // was lost on relogin — nothing re-applied keyboard.toml).
    // Layout/variant from the same file are applied earlier,
    // before components start (apply_keyboard_layout, v0.0.216).
    {
        // R44: only re-apply what the user actually set.
        // Defaults used to run unconditionally, so a fresh
        // Markhor login silently replaced the system/Xfce
        // key-repeat and pointer settings with 500/30 and
        // xset m 20/20 even if Settings was never opened.
        let kv = markhor_core::read_toml_json(&markhor_core::config_file("keyboard.toml"));
        if kv.get("repeat_delay").is_some() || kv.get("repeat_rate").is_some() {
            let delay = kv.get("repeat_delay").and_then(|v| v.as_i64())
                .unwrap_or(500).clamp(100, 2000);
            let rate = kv.get("repeat_rate").and_then(|v| v.as_i64())
                .unwrap_or(30).clamp(2, 100);
            let _ = run_cmd("xset",
                &["r", "rate", &delay.to_string(), &rate.to_string()]);
            markhor_core::log("markhor-session", &format!("applied xset r rate {} {}", delay, rate));
        }
        let mv = markhor_core::read_toml_json(&markhor_core::config_file("metrics.toml"));
        if let Some(speed) = mv.get("pointer_speed").and_then(|v| v.as_f64())
            .filter(|n| n.is_finite()).map(|n| n.clamp(0.5, 2.0))
        {
            let num = (speed * 20.0).round() as i32;
            let _ = run_cmd("xset", &["m", &format!("{}/20", num), "4"]);
            markhor_core::log("markhor-session", &format!("applied xset m {}/20 (pointer_speed {})", num, speed));
        }
    }

    // IPC: status / logout / plugin registry.
    let plugin_registry: std::sync::Arc<std::sync::Mutex<Vec<String>>> =
        std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    {
        let state = state.clone();
        let logout = logout.clone();
        let registry = plugin_registry.clone();
        markhor_ipc::serve_background("session", move |req| {
            match req.get("cmd").and_then(|c| c.as_str()) {
                Some("register-plugin") => {
                    let name = req.get("name").and_then(|n| n.as_str()).unwrap_or("unnamed").to_string();
                    let mut reg = registry.lock().unwrap();
                    if !reg.contains(&name) {
                        reg.push(name.clone());
                    }
                    markhor_core::log("markhor-session", &format!("plugin registered: {}", name));
                    serde_json::json!({"ok": true, "registered": name})
                }
                Some("plugins") => {
                    let reg = registry.lock().unwrap();
                    serde_json::json!({"ok": true, "plugins": reg.clone()})
                }
                Some("status") => {
                    let map = state.lock().unwrap();
                    let items: Vec<_> = map
                        .iter()
                        .map(|(name, r)| {
                            serde_json::json!({
                                "name": name,
                                "pid": r.child.as_ref().map(|c| c.id()).unwrap_or(0),
                                "restarts": r.restarts,
                                // R35: an optional component that
                                // exited cleanly (stickies with no
                                // notes) reported "backoff" with 0
                                // failures — indistinguishable from
                                // a crash loop. No restart scheduled
                                // and not gave-up = stopped/on-demand.
                                "state": if r.gave_up {
                                    "gave-up"
                                } else if r.child.is_some() {
                                    "running"
                                } else if r.restart_at.is_some() {
                                    "backoff"
                                } else {
                                    "stopped"
                                },
                                "consecutive_failures": r.policy.failures(),
                            })
                        })
                        .collect();
                    serde_json::json!({"ok": true, "components": items})
                }
                Some("logout") => {
                    // S1-017: unconfirmed logout shows the WM
                    // confirmation dialog; only confirmed:true
                    // (its Log Out button / markhorctl --yes) ends
                    // the session. WM unreachable = escape hatch.
                    if req.get("confirmed").and_then(|c| c.as_bool()).unwrap_or(false) {
                        logout.store(true, std::sync::atomic::Ordering::SeqCst);
                        serde_json::json!({"ok": true})
                    } else {
                        match markhor_ipc::call("wm", &serde_json::json!({"cmd": "confirm-logout"})) {
                            Ok(v) if v.get("ok").and_then(|o| o.as_bool()).unwrap_or(false) =>
                                serde_json::json!({"ok": true, "confirming": true}),
                            _ => { logout.store(true, std::sync::atomic::Ordering::SeqCst);
                                   serde_json::json!({"ok": true, "note": "wm unreachable, logged out directly"}) }
                        }
                    }
                }
                _ => serde_json::json!({"ok": false, "error": "unknown cmd"}),
            }
        });
    }

    println!("SESSION_STARTED components={}", components.len());
    markhor_core::log("markhor-session", "SESSION_STARTED");

    // Alarm checker state (markhor_session::alarm): calendar /
    // reminders / clock `--check` passes run on a schedule so
    // alarms fire with the apps closed. Fire-and-forget like
    // the idle children below — never supervised, never
    // restarted, reaped with try_wait on the 2 s poll; a
    // still-running pass suppresses its own next round (no
    // pile-up, no double-fire beyond the apps' persisted
    // notified markers), and a hung pass is killed after
    // CHECK_TIMEOUT. Logout/display-loss exits do not wait for
    // a pass in flight: it is short-lived, finishes on its own
    // (firing a due alarm during logout is harmless), and is
    // reaped by init once orphaned — the checker must never
    // delay either exit path.
    let session_start = Instant::now();
    let mut alarm_last_run: Option<Duration> = None;
    let mut alarm_children: Vec<(&'static str, Child, Instant)> = Vec::new();
    // Failure logging is once per app until it next succeeds:
    // a missing/broken checker binary must cost one log line,
    // not one per round forever (item Q1's lesson).
    let mut alarm_error_logged: std::collections::HashSet<&'static str> =
        std::collections::HashSet::new();
    match markhor_session::alarm::check_interval() {
        Some(iv) => markhor_core::log(
            "markhor-session",
            &format!(
                "alarm checker armed: {} --check every {}s (first in {}s)",
                markhor_session::alarm::CHECKERS.join("/"),
                iv.as_secs(),
                markhor_session::alarm::FIRST_CHECK_DELAY.as_secs()
            ),
        ),
        None => markhor_core::log(
            "markhor-session",
            "alarm checker disabled (session.toml alarm_check_secs = 0)",
        ),
    }

    // Idle watcher (v0.0.9): screen saver + idle lock, driven by the
    // lock.toml tokens (Settings → Lock Screen) and the X server's
    // own idle counter (MIT-SCREEN-SAVER QueryInfo). Polls every
    // ~2 s; both children are fire-and-forget (never supervised —
    // exiting is their normal end), and a panel-launched markhor-lock is
    // respected via the /proc check so nothing ever double-starts.
    let xconn = markhor_x11::connect().ok();
    if xconn.is_none() {
        markhor_core::log("markhor-session", "idle watcher disabled: no X connection");
    }
    let mut saver_child: Option<Child> = None;
    let mut low_power_latched = false;
    let mut lock_child: Option<Child> = None;
    // R38: idle spawn-failure backoff. A missing/broken
    // markhor-lock retried every 2 s poll forever (log
    // spam, and the saver was killed on every retry).
    // One attempt per minute until it spawns.
    let mut lock_retry_after: Option<Instant> = None;
    let mut saver_retry_after: Option<Instant> = None;
    let mut tick: u32 = 0;
    // Display-loss watchdog (item Q2): if the X server dies
    // under a live session the session is over. The old
    // behaviour — supervisor alive, components crash-looping
    // against a dead socket, white screen forever — is the
    // 2026-12-10 incident. Two consecutive failed display
    // probes (~4 s, so a transient server restart is ridden
    // out) and the supervisor ends the session visibly: one
    // fatal line, children stopped, non-zero exit, so xrdp /
    // the display manager tears the login down and the user
    // can reconnect to a fresh session.
    let mut display_failures: u32 = 0;

    loop {
        if logout.load(std::sync::atomic::Ordering::SeqCst) {
            markhor_core::log("markhor-session", "logout requested, stopping components");
            close_clients_politely(); // before the WM itself stops
            let mut map = state.lock().unwrap();
            for (_, mut r) in map.drain() {
                if let Some(child) = r.child.as_mut() {
                    kill_and_reap(child);
                }
            }
            drop(map);
            sweep_session_apps("logout");
            println!("SESSION_ENDED");
            std::process::exit(0);
        }
        tick = tick.wrapping_add(1);
        if tick % 8 == 0 {
            if display_reachable() {
                if display_failures > 0 {
                    markhor_core::log(
                        "markhor-session",
                        &format!(
                            "DISPLAY_RECOVERED {}",
                            std::env::var("DISPLAY").unwrap_or_default()
                        ),
                    );
                }
                display_failures = 0;
            } else {
                display_failures += 1;
                if display_failures == 1 {
                    markhor_core::log("markhor-session", "display probe failed; rechecking before ending session");
                }
                if display_failures >= 2 {
                    markhor_core::log(
                        "markhor-session",
                        &format!(
                            "SESSION_FATAL display {} lost mid-session; ending session so the login can be retried",
                            std::env::var("DISPLAY").unwrap_or_default()
                        ),
                    );
                    let mut map = state.lock().unwrap();
                    for (_, mut r) in map.drain() {
                        if let Some(child) = r.child.as_mut() {
                            kill_and_reap(child);
                        }
                    }
                    drop(map);
                    sweep_session_apps("display lost");
                    std::process::exit(1);
                }
            }
            // Reap finished idle children first.
            for slot in [&mut saver_child, &mut lock_child] {
                if let Some(c) = slot.as_mut() {
                    if matches!(c.try_wait(), Ok(Some(_))) {
                        *slot = None;
                    }
                }
            }
            // Alarm checker round (markhor_session::alarm). Runs on
            // this 2 s poll regardless of the idle watcher's X
            // connection — the passes talk to markhor-notify, not X.
            // Reaping first: finished passes clear their error
            // latch on a clean exit and log once on a bad one;
            // a pass past CHECK_TIMEOUT is killed and reaped so
            // a hang cannot suppress that app forever.
            alarm_children.retain_mut(|(name, child, started)| match child.try_wait() {
                Ok(Some(status)) => {
                    if status.success() {
                        alarm_error_logged.remove(name);
                    } else if alarm_error_logged.insert(name) {
                        markhor_core::log(
                            "markhor-session",
                            &format!("alarm check {} --check exited {}", name, status),
                        );
                    }
                    false
                }
                Ok(None) if started.elapsed() >= markhor_session::alarm::CHECK_TIMEOUT => {
                    kill_and_reap(child);
                    if alarm_error_logged.insert(name) {
                        markhor_core::log(
                            "markhor-session",
                            &format!(
                                "alarm check {} --check hung past {}s; killed",
                                name,
                                markhor_session::alarm::CHECK_TIMEOUT.as_secs()
                            ),
                        );
                    }
                    false
                }
                _ => true,
            });
            if let Some(interval) = markhor_session::alarm::check_interval() {
                let elapsed = session_start.elapsed();
                if markhor_session::alarm::due(elapsed, alarm_last_run, interval) {
                    alarm_last_run = Some(elapsed);
                    for name in markhor_session::alarm::CHECKERS {
                        // Previous pass still running: skip this
                        // app this round rather than pile up.
                        if alarm_children.iter().any(|(n, _, _)| n == name) {
                            continue;
                        }
                        match spawn_alarm_check(name) {
                            Ok(child) => alarm_children.push((name, child, Instant::now())),
                            Err(e) => {
                                if alarm_error_logged.insert(name) {
                                    markhor_core::log(
                                        "markhor-session",
                                        &format!(
                                            "alarm check {} --check spawn failed: {}",
                                            name, e
                                        ),
                                    );
                                }
                            }
                        }
                    }
                }
            }
            low_power_tick(&mut low_power_latched);
            if let Some((xc, screen)) = &xconn {
                let (lock_min, saver_min) = lock_idle_tokens();
                if lock_min > 0.0 || saver_min > 0.0 {
                    let root = markhor_x11::root(xc, *screen);
                    if let Some(idle) = markhor_x11::idle_ms(xc, root) {
                        let idle_s = idle as f64 / 1000.0;
                        let lock_running = lock_child.is_some() || proc_running("markhor-lock");
                        let saver_running = saver_child.is_some() || proc_running("markhor-saver");
                        let lock_backoff = lock_retry_after
                            .map(|t| Instant::now() < t).unwrap_or(false);
                        let saver_backoff = saver_retry_after
                            .map(|t| Instant::now() < t).unwrap_or(false);
                        if lock_min > 0.0 && idle_s >= lock_min * 60.0 && !lock_running && !lock_backoff {
                            if let Some(mut c) = saver_child.take() {
                                kill_and_reap(&mut c);
                            }
                            if proc_running("markhor-saver") {
                                let _ = run_cmd("pkill", &["-x", "markhor-saver"]);
                            }
                            lock_child = spawn_idle("markhor-lock");
                            if lock_child.is_none() {
                                lock_retry_after = Some(Instant::now()
                                    + Duration::from_secs(60));
                            }
                            if lock_child.is_some() {
                                println!("IDLE_LOCK_STARTED idle_s={:.0} threshold_min={}", idle_s, lock_min);
                                markhor_core::log("markhor-session", "idle lock started");
                            }
                        } else if saver_min > 0.0 && idle_s >= saver_min * 60.0 && !lock_running && !saver_running && !saver_backoff {
                            saver_child = spawn_idle("markhor-saver");
                            if saver_child.is_none() {
                                saver_retry_after = Some(Instant::now()
                                    + Duration::from_secs(60));
                            }
                            if saver_child.is_some() {
                                println!("IDLE_SAVER_STARTED idle_s={:.0} threshold_min={}", idle_s, saver_min);
                                markhor_core::log("markhor-session", "idle screen saver started");
                            }
                        }
                    }
                }
            }
        }
        {
            // Supervision with backoff (item Q1). A component exit
            // is logged once, classified (display loss is named
            // distinctly — item Q2), and the next attempt is
            // scheduled through the restart policy instead of
            // respawning in the same tick.
            let mut map = state.lock().unwrap();
            for (name, r) in map.iter_mut() {
                if r.gave_up {
                    continue;
                }
                let exited = match r.child.as_mut() {
                    Some(child) => match child.try_wait() {
                        Ok(Some(status)) => Some(status),
                        _ => None,
                    },
                    None => None,
                };
                if let Some(status) = exited {
                    r.child = None;
                    let runtime = r.started_at.elapsed();
                    // Display-loss classification: if the X socket
                    // refuses connections now, the exit is part of
                    // a display death, not a component crash —
                    // say so in the one log line this exit costs.
                    let display_lost = !display_reachable();
                    r.last_error = if display_lost {
                        format!("display lost ({}); exit {}", std::env::var("DISPLAY").unwrap_or_default(), status)
                    } else {
                        format!("exit {}", status)
                    };
                    let decision = schedule_restart(name, r, runtime);
                    markhor_core::log(
                        "markhor-session",
                        &format!(
                            "{} exited ({}) after {:.1}s{}; {}",
                            name,
                            status,
                            runtime.as_secs_f64(),
                            if display_lost { " — display lost" } else { "" },
                            decision
                        ),
                    );
                }
                // Backoff elapsed → next attempt.
                if r.child.is_none() && !r.gave_up {
                    if let Some(at) = r.restart_at {
                        if Instant::now() >= at {
                            r.restart_at = None;
                            match spawn(&r.spec) {
                                Ok(child) => {
                                    r.restarts += 1;
                                    r.started_at = Instant::now();
                                    println!("SUPERVISOR_RESTART {} count={}", name, r.restarts);
                                    r.child = Some(child);
                                }
                                Err(e) => {
                                    r.last_error = format!("spawn failed: {}", e);
                                    let decision = schedule_restart(name, r, Duration::ZERO);
                                    markhor_core::log(
                                        "markhor-session",
                                        &format!("spawn {} failed: {}; {}", name, e, decision),
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

#[cfg(test)]
mod welcome_tests {
    use super::{welcome_decision, WelcomeDecision};
    #[test]
    fn decision_table() {
        assert_eq!(welcome_decision(false, false), WelcomeDecision::Show);
        assert_eq!(welcome_decision(true, false), WelcomeDecision::SkipDone);
        assert_eq!(welcome_decision(false, true), WelcomeDecision::SkipExisting);
        assert_eq!(welcome_decision(true, true), WelcomeDecision::SkipDone);
    }
}
