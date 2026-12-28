// SPDX-License-Identifier: GPL-3.0-or-later
//! Batch B (2026-12-28): non-blocking hardware access for the
//! panel / Control Hub / Settings surfaces.
//!
//! The defect class this module exists to kill: menu-open and
//! slider paths synchronously forked nmcli / bluetoothctl
//! (once per device) / pactl on the UI thread with NO timeout,
//! so a slow NetworkManager/BlueZ/Pulse froze the bar for
//! seconds — or forever when a backend hung. The rules here:
//!
//! * UI threads only read caches ([`Swr`], stale-while-
//!   revalidate: show the stale value instantly, refresh on a
//!   worker, swap in when it lands).
//! * Every subprocess runs through [`run_timed`] with a hard
//!   deadline; a hung backend is killed and reported, never
//!   waited on forever.
//! * Slider applies are coalesced latest-wins on one worker
//!   ([`LatestWins`]) instead of one fork per motion event.
//! * Brightness goes through logind's Session.SetBrightness
//!   first (the unprivileged, session-granted path), then a
//!   direct sysfs write, and surfaces BOTH failure reasons in
//!   the UI — never a silent "permission denied", never sudo.
//! * One spacing scale ([`spacing`]) for the touched
//!   surfaces: 4/8/12/16/20/24, matching the theme defaults
//!   (spacing_xs/sm/md/lg = 4/8/12/16, section_gap = 20).

use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

/// The one spacing scale for panel / Control Hub / Settings /
/// appkit menu+slider surfaces. Layout constants on those
/// surfaces come from here (or the theme metrics that default
/// to the same values); off-scale literals (5, 6, 10, 14, 22…)
/// were the "inconsistent spacing" defect.
pub mod spacing {
    pub const XS: i32 = 4;
    pub const SM: i32 = 8;
    pub const MD: i32 = 12;
    pub const LG: i32 = 16;
    pub const XL: i32 = 20;
    pub const XXL: i32 = 24;
    pub const ALL: [i32; 6] = [XS, SM, MD, LG, XL, XXL];

    pub fn is_on_scale(v: i32) -> bool {
        ALL.contains(&v)
    }

    /// Nearest scale step (ties round up, values below XS
    /// clamp to XS, above XXL clamp to XXL). Pure.
    pub fn snap(v: i32) -> i32 {
        let mut best = XS;
        for step in ALL {
            if (v - step).abs() <= (v - best).abs() {
                best = step;
            }
        }
        best
    }
}

/// Default deadline for a backend query (nmcli/bluetoothctl/
/// pactl list-style calls). Generous for a loaded 2-core box,
/// finite so a hung daemon cannot wedge a menu forever.
pub const QUERY_TIMEOUT: Duration = Duration::from_secs(5);
/// Deadline for a backend mutation (volume set, radio toggle).
pub const APPLY_TIMEOUT: Duration = Duration::from_secs(5);

/// Run `cmd args` capturing stdout, killing the child at
/// `timeout`. Error text names the command and the reason
/// (exit status + stderr tail, spawn failure, or timeout) so
/// callers can surface it honestly. Worker-thread only: this
/// blocks the CALLING thread, which must never be the UI.
pub fn run_timed(cmd: &str, args: &[&str], timeout: Duration) -> Result<String, String> {
    run_timed_input(cmd, args, None, timeout)
}

/// [`run_timed`] with extra environment (locale/timezone
/// samples in Settings).
pub fn run_timed_env(
    cmd: &str,
    args: &[&str],
    env: &[(&str, &str)],
    timeout: Duration,
) -> Result<String, String> {
    run_timed_inner(cmd, args, None, env, timeout)
}

/// [`run_timed`] with optional stdin payload (never logged).
pub fn run_timed_input(
    cmd: &str,
    args: &[&str],
    input: Option<&str>,
    timeout: Duration,
) -> Result<String, String> {
    run_timed_inner(cmd, args, input, &[], timeout)
}

fn run_timed_inner(
    cmd: &str,
    args: &[&str],
    input: Option<&str>,
    env: &[(&str, &str)],
    timeout: Duration,
) -> Result<String, String> {
    use std::io::Read;
    let mut child = std::process::Command::new(cmd)
        .args(args)
        .envs(env.iter().copied())
        .stdin(if input.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("{} not available: {}", cmd, e))?;
    if let (Some(text), Some(mut stdin)) = (input, child.stdin.take()) {
        use std::io::Write;
        let _ = stdin.write_all(text.as_bytes());
        // stdin drops here: EOF for the child.
    }
    // Drain both pipes on side threads so a chatty child
    // cannot deadlock against a full pipe while we wait.
    let mut out_pipe = child.stdout.take();
    let out_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(p) = out_pipe.as_mut() {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let mut err_pipe = child.stderr.take();
    let err_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(p) = err_pipe.as_mut() {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    let _ = out_thread.join();
                    let _ = err_thread.join();
                    return Err(format!(
                        "{} {} timed out after {}s — the backend did not respond",
                        cmd,
                        args.join(" "),
                        timeout.as_secs().max(1)
                    ));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(e) => return Err(format!("{} failed: {}", cmd, e)),
        }
    };
    let stdout = out_thread.join().unwrap_or_default();
    let stderr = err_thread.join().unwrap_or_default();
    if status.success() {
        Ok(String::from_utf8_lossy(&stdout).trim().to_string())
    } else {
        let err = String::from_utf8_lossy(&stderr).trim().to_string();
        let out = String::from_utf8_lossy(&stdout).trim().to_string();
        let detail = if err.is_empty() { out } else { err };
        let detail: String = detail
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(180)
            .collect();
        Err(format!(
            "{} {} failed ({}): {}",
            cmd,
            args.join(" "),
            status
                .code()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "?".into()),
            detail
        ))
    }
}

/// PATH lookup without forking `which`.
pub fn cmd_exists(cmd: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).any(|p| p.join(cmd).is_file()))
        .unwrap_or(false)
}

/// Stale-while-revalidate cache: the UI reads [`Swr::get`]
/// (never blocks, returns the stale value or None on first
/// use) and calls [`Swr::refresh_if_stale`] / [`Swr::poll`]
/// from its loop; the fetch runs on a worker with a deadline.
/// A fetch that overruns `timeout` is abandoned (its late
/// result is dropped), the stale value stays on screen, and
/// `timed_out` is set so the surface can say so instead of
/// spinning forever.
pub struct Swr<T> {
    value: Option<T>,
    at: Option<Instant>,
    rx: Option<Receiver<T>>,
    loading_since: Option<Instant>,
    ttl: Duration,
    timeout: Duration,
    /// Last refresh overran its deadline (cleared on success).
    pub timed_out: bool,
    /// Backoff after a timeout so a hung backend is not
    /// respawned on every frame.
    retry_after: Option<Instant>,
}

impl<T: Send + 'static> Swr<T> {
    pub fn new(ttl: Duration, timeout: Duration) -> Swr<T> {
        Swr {
            value: None,
            at: None,
            rx: None,
            loading_since: None,
            ttl,
            timeout,
            timed_out: false,
            retry_after: None,
        }
    }

    pub fn get(&self) -> Option<&T> {
        self.value.as_ref()
    }

    pub fn is_loading(&self) -> bool {
        self.rx.is_some()
    }

    pub fn is_fresh(&self) -> bool {
        self.at.map(|at| at.elapsed() < self.ttl).unwrap_or(false)
    }

    /// Age of the cached value, for "updated Xs ago" honesty.
    pub fn age(&self) -> Option<Duration> {
        self.at.map(|at| at.elapsed())
    }

    /// Mark stale so the next refresh_if_stale refetches
    /// (after an action changed the backend state). The stale
    /// value stays visible meanwhile.
    pub fn invalidate(&mut self) {
        self.at = None;
        self.retry_after = None;
    }

    /// Install a value obtained elsewhere (e.g. optimistic
    /// slider position) as fresh.
    pub fn set(&mut self, value: T) {
        self.value = Some(value);
        self.at = Some(Instant::now());
        self.timed_out = false;
    }

    /// Spawn a worker fetch when the value is missing/stale
    /// and none is in flight. Returns true when a fetch was
    /// started. `fetch` is only invoked on the worker.
    pub fn refresh_if_stale<F>(&mut self, fetch: F) -> bool
    where
        F: FnOnce() -> T + Send + 'static,
    {
        if self.rx.is_some() || self.is_fresh() {
            return false;
        }
        if let Some(until) = self.retry_after {
            if Instant::now() < until {
                return false;
            }
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(fetch());
        });
        self.rx = Some(rx);
        self.loading_since = Some(Instant::now());
        true
    }

    /// Force a refresh even when fresh (explicit user action).
    pub fn refresh_now<F>(&mut self, fetch: F) -> bool
    where
        F: FnOnce() -> T + Send + 'static,
    {
        self.invalidate();
        self.refresh_if_stale(fetch)
    }

    /// Collect a finished fetch. Returns true when the value
    /// changed (caller redraws). Enforces the deadline: an
    /// overrun fetch is abandoned, stale value kept,
    /// `timed_out` set, retry backed off by one TTL.
    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.rx else { return false };
        match rx.try_recv() {
            Ok(v) => {
                self.rx = None;
                self.loading_since = None;
                self.value = Some(v);
                self.at = Some(Instant::now());
                self.timed_out = false;
                self.retry_after = None;
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                if self
                    .loading_since
                    .map(|t| t.elapsed() > self.timeout)
                    .unwrap_or(false)
                {
                    // Abandon: dropping rx makes the worker's
                    // send fail silently when it eventually
                    // returns; the UI keeps the stale value.
                    self.rx = None;
                    self.loading_since = None;
                    self.timed_out = true;
                    self.retry_after = Some(Instant::now() + self.ttl);
                    return true;
                }
                false
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.rx = None;
                self.loading_since = None;
                false
            }
        }
    }
}

/// Latest-wins slider applier: `submit(key, value)` never
/// blocks; one worker coalesces bursts per key over a short
/// debounce window and applies only the newest value per key,
/// so a drag forks pactl/logind a handful of times instead of
/// once per motion event (and never out of order). Results
/// land on the receiver for the UI loop to poll and surface.
pub struct LatestWins {
    tx: Sender<(String, i32)>,
    pub results: Receiver<(String, i32, Result<String, String>)>,
}

impl LatestWins {
    pub fn new<F>(debounce: Duration, apply: F) -> LatestWins
    where
        F: Fn(&str, i32) -> Result<String, String> + Send + 'static,
    {
        let (tx, rx) = std::sync::mpsc::channel::<(String, i32)>();
        let (rtx, rrx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(first) = rx.recv() {
                // Coalesce everything that arrives inside the
                // debounce window, newest per key wins,
                // first-seen key order preserved.
                let mut pending: Vec<(String, i32)> = vec![first];
                let deadline = Instant::now() + debounce;
                loop {
                    let wait = deadline.saturating_duration_since(Instant::now());
                    if wait.is_zero() {
                        break;
                    }
                    match rx.recv_timeout(wait) {
                        Ok((k, v)) => {
                            if let Some(slot) = pending.iter_mut().find(|(pk, _)| *pk == k) {
                                slot.1 = v;
                            } else {
                                pending.push((k, v));
                            }
                        }
                        Err(_) => break,
                    }
                }
                for (k, v) in pending {
                    let res = apply(&k, v);
                    let _ = rtx.send((k, v, res));
                }
            }
        });
        LatestWins { tx, results: rrx }
    }

    pub fn submit(&self, key: &str, value: i32) {
        let _ = self.tx.send((key.to_string(), value));
    }

    /// Drain finished applies without blocking.
    pub fn poll_results(&self) -> Vec<(String, i32, Result<String, String>)> {
        let mut out = Vec::new();
        while let Ok(r) = self.results.try_recv() {
            out.push(r);
        }
        out
    }
}

/// Honest, human reason for a permission/auth failure, with
/// the remedy — Settings surfaces this instead of a bare
/// "permission denied". None when the error is not a
/// permission/auth failure (caller uses its generic text).
pub fn permission_reason(err: &str) -> Option<String> {
    let low = err.to_lowercase();
    if low.contains("authentication was cancelled")
        || low.contains("authentication was canceled")
        || low.contains("request dismissed")
        || low.contains("dismissed")
        || err.contains("(126)")
    {
        Some(
            "administrator authentication was cancelled — nothing was changed. \
             Try again and approve the prompt to apply it."
                .into(),
        )
    } else if low.contains("not authorized")
        || low.contains("not authorised")
        || low.contains("interactive authentication required")
        || err.contains("(127)")
    {
        Some(
            "administrator authentication was not authorised for this account — \
             an administrator account is needed for this change."
                .into(),
        )
    } else if low.contains("permission denied") || low.contains("operation not permitted") {
        Some(
            "permission denied by the system — this account does not have \
             access to that device or file, and no administrator prompt was \
             offered for it."
                .into(),
        )
    } else {
        None
    }
}

// ---- Brightness: logind first, sysfs fallback ---------------

/// Which brightness path a set will take, decided purely so
/// the order is unit-testable: logind (session-granted,
/// unprivileged) always wins over a direct sysfs write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BrightnessPath {
    Logind,
    Sysfs,
    Unavailable,
}

pub fn choose_brightness_path(
    has_backlight: bool,
    logind_session: bool,
    sysfs_writable: bool,
) -> BrightnessPath {
    if !has_backlight {
        BrightnessPath::Unavailable
    } else if logind_session {
        BrightnessPath::Logind
    } else if sysfs_writable {
        BrightnessPath::Sysfs
    } else {
        // Still attempt logind at apply time (the session may
        // exist even when the probe could not confirm it);
        // the error surface explains both failures. This
        // variant is only for "known impossible" reporting.
        BrightnessPath::Unavailable
    }
}

/// One backlight device read from sysfs (cheap file reads —
/// no subprocess, safe anywhere; still cached by callers).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Backlight {
    pub device: String,
    pub percent: i32,
    pub raw: i64,
    pub max: i64,
    pub writable: bool,
}

fn read_i64(path: &std::path::Path) -> Option<i64> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| s.trim().parse::<i64>().ok())
}

/// First backlight device under `dir` (fixture-testable).
pub fn backlight_at(dir: &std::path::Path) -> Option<Backlight> {
    let mut entries: Vec<_> = std::fs::read_dir(dir).ok()?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        let max = read_i64(&p.join("max_brightness")).unwrap_or(0);
        if max <= 0 {
            continue;
        }
        // A device whose brightness file is unreadable is
        // still a device: percent is -1 (unknown) but a set
        // must still attempt logind and report honestly.
        let raw = read_i64(&p.join("brightness"))
            .or_else(|| read_i64(&p.join("actual_brightness")))
            .unwrap_or(-1);
        let writable = std::fs::OpenOptions::new()
            .write(true)
            .open(p.join("brightness"))
            .is_ok();
        return Some(Backlight {
            device: e.file_name().to_string_lossy().to_string(),
            percent: if raw < 0 { -1 } else { (raw * 100 / max).clamp(0, 100) as i32 },
            raw,
            max,
            writable,
        });
    }
    None
}

pub fn backlight() -> Option<Backlight> {
    backlight_at(std::path::Path::new("/sys/class/backlight"))
}

/// Current brightness percent: sysfs read; the sim-hardware
/// proof helper only when there is no real backlight (and
/// only ever called from worker/snap threads by callers).
pub fn brightness_pct() -> Option<i32> {
    if let Some(b) = backlight() {
        if b.percent >= 0 {
            return Some(b.percent);
        }
    }
    if cmd_exists("markhor-sim-brightness") {
        if let Ok(v) = run_timed("markhor-sim-brightness", &["get"], QUERY_TIMEOUT) {
            if let Ok(n) = v.trim().trim_end_matches('%').parse::<i32>() {
                return Some(n.clamp(0, 100));
            }
        }
    }
    None
}

/// logind Session.SetBrightness via the system bus with a
/// method timeout. Session resolution: XDG_SESSION_ID first,
/// then the session owning this process (GetSessionByPID).
fn logind_set_brightness(device: &str, raw: u32) -> Result<String, String> {
    let conn = zbus::blocking::connection::Builder::system()
        .map_err(|e| format!("no system bus for logind: {}", e))?
        .method_timeout(Duration::from_secs(3))
        .build()
        .map_err(|e| format!("could not connect to logind: {}", e))?;
    let manager = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.login1",
        "/org/freedesktop/login1",
        "org.freedesktop.login1.Manager",
    )
    .map_err(|e| format!("logind manager unavailable: {}", e))?;
    let session_path: zbus::zvariant::OwnedObjectPath =
        match std::env::var("XDG_SESSION_ID") {
            Ok(id) if !id.trim().is_empty() => manager
                .call("GetSession", &(id.trim(),))
                .map_err(|e| format!("logind session {} not found: {}", id.trim(), e))?,
            _ => manager
                .call("GetSessionByPID", &(std::process::id(),))
                .map_err(|e| format!("no logind session for this process: {}", e))?,
        };
    let session = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.login1",
        session_path.as_str(),
        "org.freedesktop.login1.Session",
    )
    .map_err(|e| format!("logind session unavailable: {}", e))?;
    session
        .call::<_, _, ()>("SetBrightness", &("backlight", device, raw))
        .map_err(|e| format!("logind SetBrightness refused: {}", e))?;
    Ok("logind".into())
}

/// Set brightness percent. Order: sim proof helper (only
/// when no real backlight), logind Session.SetBrightness,
/// direct sysfs write. On failure BOTH reasons are returned
/// for the UI — never silent, never sudo. Worker-thread only
/// (dbus + possible subprocess).
pub fn brightness_set(pct: i32) -> Result<String, String> {
    brightness_set_at(std::path::Path::new("/sys/class/backlight"), pct, &|dev, raw| {
        logind_set_brightness(dev, raw)
    })
}

/// Fixture-testable core of [`brightness_set`]: `logind` is
/// injected so tests prove path order and error surfacing
/// without a system bus.
pub fn brightness_set_at(
    dir: &std::path::Path,
    pct: i32,
    logind: &dyn Fn(&str, u32) -> Result<String, String>,
) -> Result<String, String> {
    let pct = pct.clamp(1, 100);
    let Some(bl) = backlight_at(dir) else {
        if cmd_exists("markhor-sim-brightness") {
            return run_timed(
                "markhor-sim-brightness",
                &["set", &pct.to_string()],
                APPLY_TIMEOUT,
            )
            .map(|_| format!("brightness {}%", pct));
        }
        return Err(
            "no backlight device on this machine (normal for a desktop, VM or \
             RDP session) — brightness cannot be changed here"
                .into(),
        );
    };
    let raw = ((bl.max * pct as i64) / 100).max(1);
    // 1) logind: the session-granted path, no privileges.
    let logind_err = match logind(&bl.device, raw as u32) {
        Ok(_) => {
            save_last_known_slider("brightness", pct);
            return Ok(format!("brightness {}% via logind", pct));
        }
        Err(e) => e,
    };
    // 2) Direct sysfs write (video/backlight group setups).
    let path = dir.join(&bl.device).join("brightness");
    match std::fs::write(&path, raw.to_string()) {
        Ok(()) => {
            save_last_known_slider("brightness", pct);
            Ok(format!("brightness {}% via backlight device", pct))
        }
        Err(e) => Err(format!(
            "brightness could not be changed — {} ; direct write to {} also \
             failed ({}). Your session was not granted backlight access and \
             this account cannot write the device; logging in through a \
             display manager (logind session) or adding the account to the \
             video group fixes it. No sudo was used.",
            logind_err,
            path.display(),
            e
        )),
    }
}

// ---- Sound apply (timed; reads stay in markhor-core) --------

/// Set output volume with a deadline (pactl, else amixer).
/// Worker-thread only.
pub fn sound_set_volume(pct: i32) -> Result<String, String> {
    let pct = pct.clamp(0, 100);
    if cmd_exists("pactl") {
        return run_timed(
            "pactl",
            &["set-sink-volume", "@DEFAULT_SINK@", &format!("{}%", pct)],
            APPLY_TIMEOUT,
        )
        .map(|_| {
            save_last_known_slider("volume", pct);
            format!("volume {}%", pct)
        });
    }
    if cmd_exists("amixer") {
        return run_timed(
            "amixer",
            &["set", "Master", &format!("{}%", pct)],
            APPLY_TIMEOUT,
        )
        .map(|_| format!("volume {}%", pct));
    }
    Err("no pactl/amixer to set volume — install PulseAudio/PipeWire tools".into())
}

pub fn sound_set_mute(on: bool) -> Result<String, String> {
    if cmd_exists("pactl") {
        return run_timed(
            "pactl",
            &["set-sink-mute", "@DEFAULT_SINK@", if on { "1" } else { "0" }],
            APPLY_TIMEOUT,
        )
        .map(|_| if on { "muted".into() } else { "unmuted".into() });
    }
    if cmd_exists("amixer") {
        return run_timed(
            "amixer",
            &["set", "Master", if on { "mute" } else { "unmute" }],
            APPLY_TIMEOUT,
        )
        .map(|_| if on { "muted".into() } else { "unmuted".into() });
    }
    Err("no pactl/amixer to mute — install PulseAudio/PipeWire tools".into())
}


/// Timed pactl mutation helper for the remaining slider /
/// sink paths (Settings input/balance/app volume, panel sink
/// selection). Worker-thread only.
pub fn pactl_timed(args: &[&str]) -> Result<String, String> {
    if !cmd_exists("pactl") {
        return Err("pactl not available — install PulseAudio/PipeWire tools".into());
    }
    run_timed("pactl", args, APPLY_TIMEOUT)
}

pub fn sound_set_sink(name: &str) -> Result<String, String> {
    pactl_timed(&["set-default-sink", name]).map(|_| format!("output {}", name))
}

pub fn sound_set_input_volume(pct: i32) -> Result<String, String> {
    pactl_timed(&["set-source-volume", "@DEFAULT_SOURCE@",
                  &format!("{}%", pct.clamp(0, 100))])
        .map(|_| format!("input volume {}%", pct.clamp(0, 100)))
}

pub fn sound_set_app_volume(id: &str, pct: i32) -> Result<String, String> {
    pactl_timed(&["set-sink-input-volume", id,
                  &format!("{}%", pct.clamp(0, 100))])
        .map(|_| format!("app volume {}%", pct.clamp(0, 100)))
}


/// Last-known slider positions, persisted so a slider
/// renders instantly at its previous value on first open
/// (stale-while-revalidate across restarts) instead of a
/// loading row. Saved on every successful apply; the fresh
/// backend value replaces it when the fetch lands.
pub fn last_known_slider(key: &str) -> Option<i32> {
    let v = markhor_core::read_toml_json(
        &markhor_core::config_file("slider-cache.toml"));
    v.get(key).and_then(|n| n.as_i64()).map(|n| (n as i32).clamp(0, 100))
}

pub fn save_last_known_slider(key: &str, pct: i32) {
    let path = markhor_core::config_file("slider-cache.toml");
    let mut v = markhor_core::read_toml_json(&path);
    if !v.is_object() {
        v = serde_json::json!({});
    }
    if let Some(obj) = v.as_object_mut() {
        obj.insert(key.to_string(), serde_json::json!(pct.clamp(0, 100)));
    }
    let _ = markhor_core::write_toml_json(&path, &v);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spacing_scale_is_4_8_12_16_20_24() {
        assert_eq!(spacing::ALL, [4, 8, 12, 16, 20, 24]);
        for v in spacing::ALL {
            assert!(spacing::is_on_scale(v));
            assert_eq!(spacing::snap(v), v);
        }
        // Off-scale literals from the old surfaces snap to
        // the nearest step (ties up).
        assert_eq!(spacing::snap(5), 4);
        assert_eq!(spacing::snap(6), 8);
        assert_eq!(spacing::snap(10), 12);
        assert_eq!(spacing::snap(14), 16);
        assert_eq!(spacing::snap(22), 24);
        assert_eq!(spacing::snap(0), 4);
        assert_eq!(spacing::snap(99), 24);
        assert!(!spacing::is_on_scale(14));
    }

    #[test]
    fn run_timed_kills_hung_backend() {
        let t0 = Instant::now();
        let r = run_timed("sleep", &["5"], Duration::from_millis(150));
        let err = r.unwrap_err();
        assert!(err.contains("timed out"), "{}", err);
        assert!(t0.elapsed() < Duration::from_secs(2), "{:?}", t0.elapsed());
        // Fast command still works; failure carries stderr.
        assert_eq!(
            run_timed("printf", &["hi"], Duration::from_secs(2)).unwrap(),
            "hi"
        );
        let err = run_timed("false", &[], Duration::from_secs(2)).unwrap_err();
        assert!(err.contains("failed"), "{}", err);
        let err = run_timed("markhor-no-such-cmd-xyz", &[], Duration::from_secs(2))
            .unwrap_err();
        assert!(err.contains("not available"), "{}", err);
    }

    #[test]
    fn swr_shows_stale_instantly_and_refreshes_async() {
        let mut c: Swr<i32> = Swr::new(Duration::from_millis(50), Duration::from_secs(2));
        assert_eq!(c.get(), None);
        // First fetch: UI get() does not block on the worker.
        let t0 = Instant::now();
        assert!(c.refresh_if_stale(|| {
            std::thread::sleep(Duration::from_millis(120));
            7
        }));
        assert!(t0.elapsed() < Duration::from_millis(50));
        assert_eq!(c.get(), None);
        assert!(c.is_loading());
        // Second refresh while loading is a no-op.
        assert!(!c.refresh_if_stale(|| 9));
        std::thread::sleep(Duration::from_millis(180));
        assert!(c.poll());
        assert_eq!(c.get(), Some(&7));
        assert!(c.is_fresh());
        // Fresh: no respawn. Stale: respawn, stale stays up.
        assert!(!c.refresh_if_stale(|| 9));
        std::thread::sleep(Duration::from_millis(70));
        assert!(c.refresh_if_stale(|| {
            std::thread::sleep(Duration::from_millis(80));
            9
        }));
        assert_eq!(c.get(), Some(&7), "stale value stays visible");
        std::thread::sleep(Duration::from_millis(140));
        assert!(c.poll());
        assert_eq!(c.get(), Some(&9));
    }

    #[test]
    fn swr_timeout_keeps_stale_and_backs_off() {
        let mut c: Swr<i32> = Swr::new(Duration::from_millis(60), Duration::from_millis(80));
        c.set(3);
        c.invalidate();
        assert!(c.refresh_if_stale(|| {
            std::thread::sleep(Duration::from_millis(600));
            4
        }));
        std::thread::sleep(Duration::from_millis(150));
        assert!(c.poll(), "timeout is a state change to surface");
        assert!(c.timed_out);
        assert_eq!(c.get(), Some(&3), "stale kept, never blanked");
        assert!(!c.is_loading());
        // Backoff: no immediate respawn against a hung backend.
        assert!(!c.refresh_if_stale(|| 5));
    }

    #[test]
    fn latest_wins_coalesces_drag_burst() {
        let applied = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = applied.clone();
        let applier = LatestWins::new(Duration::from_millis(40), move |k, v| {
            sink.lock().unwrap().push((k.to_string(), v));
            Ok(format!("{}={}", k, v))
        });
        for v in 0..50 {
            applier.submit("volume", v);
        }
        applier.submit("brightness", 30);
        std::thread::sleep(Duration::from_millis(250));
        let got = applied.lock().unwrap().clone();
        // One apply per key, newest value, not 51 forks.
        assert_eq!(got.len(), 2, "{:?}", got);
        assert!(got.contains(&("volume".to_string(), 49)));
        assert!(got.contains(&("brightness".to_string(), 30)));
        let results = applier.poll_results();
        assert_eq!(results.len(), 2);
        assert!(results.iter().all(|(_, _, r)| r.is_ok()));
    }

    fn fixture_backlight(tag: &str, cur: i64, max: i64) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "markhor-hw-async-{}-{}",
            tag,
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let dev = dir.join("intel_backlight");
        std::fs::create_dir_all(&dev).unwrap();
        std::fs::write(dev.join("brightness"), format!("{}\n", cur)).unwrap();
        std::fs::write(dev.join("max_brightness"), format!("{}\n", max)).unwrap();
        dir
    }

    #[test]
    fn brightness_path_selection_logind_first() {
        assert_eq!(
            choose_brightness_path(true, true, true),
            BrightnessPath::Logind
        );
        assert_eq!(
            choose_brightness_path(true, true, false),
            BrightnessPath::Logind
        );
        assert_eq!(
            choose_brightness_path(true, false, true),
            BrightnessPath::Sysfs
        );
        assert_eq!(
            choose_brightness_path(false, true, true),
            BrightnessPath::Unavailable
        );
    }

    #[test]
    fn brightness_set_uses_logind_before_sysfs() {
        let dir = fixture_backlight("logind", 400, 1000);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = seen.clone();
        let r = brightness_set_at(&dir, 60, &move |dev, raw| {
            sink.lock().unwrap().push((dev.to_string(), raw));
            Ok("logind".into())
        })
        .unwrap();
        assert!(r.contains("logind"), "{}", r);
        assert_eq!(
            seen.lock().unwrap().clone(),
            vec![("intel_backlight".to_string(), 600)]
        );
        // Sysfs untouched when logind succeeds.
        assert_eq!(
            std::fs::read_to_string(dir.join("intel_backlight/brightness")).unwrap(),
            "400\n"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn brightness_set_falls_back_to_sysfs_with_both_reasons() {
        let dir = fixture_backlight("sysfs", 400, 1000);
        // logind refuses, sysfs writable: fallback applies.
        let r = brightness_set_at(&dir, 25, &|_, _| {
            Err("logind SetBrightness refused: no session".into())
        })
        .unwrap();
        assert!(r.contains("backlight device"), "{}", r);
        assert_eq!(
            std::fs::read_to_string(dir.join("intel_backlight/brightness")).unwrap(),
            "250"
        );
        let _ = std::fs::remove_dir_all(&dir);

        // Both fail: error names both reasons + remedy, no sudo.
        let dir = fixture_backlight("bothfail", 400, 1000);
        let bright = dir.join("intel_backlight/brightness");
        std::fs::remove_file(&bright).unwrap();
        std::fs::create_dir(&bright).unwrap(); // write will fail
        let err = brightness_set_at(&dir, 25, &|_, _| {
            Err("logind SetBrightness refused: no session".into())
        })
        .unwrap_err();
        assert!(err.contains("logind"), "{}", err);
        assert!(err.contains("direct write"), "{}", err);
        assert!(err.contains("No sudo was used"), "{}", err);
        let _ = std::fs::remove_dir_all(&dir);

        // No device at all: honest unavailable (unless the sim
        // helper exists on this machine, which CI does not).
        if !cmd_exists("markhor-sim-brightness") {
            let empty = std::env::temp_dir().join(format!(
                "markhor-hw-async-empty-{}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&empty);
            std::fs::create_dir_all(&empty).unwrap();
            let err = brightness_set_at(&empty, 50, &|_, _| Ok("x".into()))
                .unwrap_err();
            assert!(err.contains("no backlight device"), "{}", err);
            let _ = std::fs::remove_dir_all(&empty);
        }
    }

    #[test]
    fn permission_reason_names_remedy() {
        let r = permission_reason("pkexec failed (126): dismissed").unwrap();
        assert!(r.contains("cancelled"), "{}", r);
        let r = permission_reason("write failed: Permission denied").unwrap();
        assert!(r.contains("permission denied"), "{}", r);
        assert!(r.contains("does not have access"), "{}", r);
        assert!(permission_reason("nmcli failed: no network").is_none());
    }
}
