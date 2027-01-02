// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-timevault — Time Vault (Time Machine
//! equivalent). Timestamped rsync --link-dest snapshots:
//! every snapshot is a full browsable tree, unchanged
//! files hard-linked so it costs almost nothing.
//! Schedule via a systemd user timer running this binary
//! with --backup-once. Deletion only ever happens inside
//! the destination, through core::guard_snapshot_delete.

mod core;

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;

use core::{Config, Schedule, Snapshot};
use markhor_appkit::{Hits, Key};
use markhor_theme::LiveTheme;

enum Msg {
    Progress(f64, String),
    Done(String),
}

fn config_path() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/".into())).join(".config")
        });
    base.join("markhor").join("timevault.json")
}

fn load_config() -> Config {
    std::fs::read_to_string(config_path())
        .map(|t| Config::from_json(&t))
        .unwrap_or_default()
}

fn save_config(cfg: &Config) -> Result<(), String> {
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, cfg.to_json()).map_err(|e| e.to_string())
}

fn now_stamp() -> String {
    let n = markhor_appkit::now_local();
    core::format_stamp(n.date.y, n.date.m, n.date.d, n.h, n.mi, n.s)
}

fn today() -> (i32, u32, u32) {
    let n = markhor_appkit::now_local();
    (n.date.y, n.date.m, n.date.d)
}

/// One backup run, shared by the UI thread and
/// --backup-once. Progress callback receives (percent,
/// current line). Returns the snapshot name.
fn run_backup(
    source: &Path,
    dest: &Path,
    child_slot: Option<&std::sync::Arc<std::sync::Mutex<Option<std::process::Child>>>>,
    mut progress: impl FnMut(f64, &str),
) -> Result<String, String> {
    core::guard_backup_paths(source, dest)?;
    std::fs::create_dir_all(dest).map_err(|e| format!("Cannot create {}: {}", dest.display(), e))?;
    let snapshots = core::list_snapshots(dest);
    let name = core::unique_snapshot_name(dest, &now_stamp());
    let staging = dest.join(format!(".incomplete-{}", name));
    if staging.exists() {
        // Leftover from a crashed run: it is inside dest
        // and named as staging, safe to remove.
        std::fs::remove_dir_all(&staging)
            .map_err(|e| format!("Cannot clear old staging folder: {}", e))?;
    }
    std::fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
    let args = core::rsync_backup_args(
        source,
        &staging,
        snapshots.first().map(|s| s.path.as_path()),
    );
    let mut cmd = std::process::Command::new(&args[0]);
    cmd.args(&args[1..])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("Cannot run rsync: {}", e))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let err_thread = std::thread::spawn(move || {
        let mut text = String::new();
        if let Some(err) = stderr {
            use std::io::Read;
            let mut err = err;
            let _ = err.read_to_string(&mut text);
        }
        text
    });
    if let Some(slot) = child_slot {
        // Hand the child to the UI so Cancel can kill it;
        // we still need to wait — poll instead.
        if let Ok(mut guard) = slot.lock() {
            *guard = Some(child);
        }
        if let Some(out) = stdout {
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(p) = core::parse_rsync_progress(&line) {
                    progress(p, &line);
                }
            }
        }
        let status = loop {
            let done = {
                let mut guard = slot.lock().map_err(|_| "cancel lock poisoned")?;
                match guard.as_mut() {
                    Some(c) => match c.try_wait() {
                        Ok(Some(s)) => {
                            *guard = None;
                            Some(s)
                        }
                        Ok(None) => None,
                        Err(e) => return Err(e.to_string()),
                    },
                    None => return Err("Backup cancelled".into()),
                }
            };
            if let Some(s) = done {
                break s;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        let err_text = err_thread.join().unwrap_or_default();
        finish_backup(dest, &staging, &name, status.success(), &err_text)
    } else {
        if let Some(out) = stdout {
            for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                if let Some(p) = core::parse_rsync_progress(&line) {
                    progress(p, &line);
                }
            }
        }
        let status = child.wait().map_err(|e| e.to_string())?;
        let err_text = err_thread.join().unwrap_or_default();
        finish_backup(dest, &staging, &name, status.success(), &err_text)
    }
}

fn finish_backup(
    dest: &Path,
    staging: &Path,
    name: &str,
    success: bool,
    err_text: &str,
) -> Result<String, String> {
    if success {
        let target = dest.join(name);
        std::fs::rename(staging, &target)
            .map_err(|e| format!("Backup done but rename failed: {}", e))?;
        Ok(name.to_string())
    } else {
        // Remove only our own staging dir inside dest.
        if staging.parent() == Some(dest)
            && staging
                .file_name()
                .map(|n| n.to_string_lossy().starts_with(".incomplete-"))
                .unwrap_or(false)
        {
            let _ = std::fs::remove_dir_all(staging);
        }
        let tail = err_text
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("rsync failed");
        Err(format!("Backup failed: {}", tail.trim()))
    }
}

/// Prune per policy; every deletion re-checked by the
/// guard. Returns (deleted, errors).
fn run_prune(cfg: &Config) -> (usize, Vec<String>) {
    let dest = Path::new(&cfg.dest);
    let snapshots = core::list_snapshots(dest);
    let plan = core::prune_plan(&snapshots, cfg.keep_last, cfg.keep_days, today());
    let mut deleted = 0;
    let mut errors = Vec::new();
    for snap in &plan {
        match core::guard_snapshot_delete(dest, &snap.path) {
            Ok(path) => match std::fs::remove_dir_all(&path) {
                Ok(()) => deleted += 1,
                Err(e) => errors.push(format!("{}: {}", snap.name, e)),
            },
            Err(e) => errors.push(e),
        }
    }
    (deleted, errors)
}

fn backup_once_cli(args: &[String]) -> i32 {
    let mut cfg = load_config();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--source" if i + 1 < args.len() => {
                cfg.source = args[i + 1].clone();
                i += 1;
            }
            "--dest" if i + 1 < args.len() => {
                cfg.dest = args[i + 1].clone();
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    if cfg.source.is_empty() || cfg.dest.is_empty() {
        eprintln!("timevault: source/destination not configured");
        return 2;
    }
    match run_backup(Path::new(&cfg.source), Path::new(&cfg.dest), None, |_, _| {}) {
        Ok(name) => {
            println!("timevault: snapshot {} created", name);
            let (deleted, errors) = run_prune(&cfg);
            if deleted > 0 {
                println!("timevault: pruned {} old snapshot(s)", deleted);
            }
            for e in errors {
                eprintln!("timevault: prune: {}", e);
            }
            0
        }
        Err(e) => {
            eprintln!("timevault: {}", e);
            1
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum PanelPurpose {
    Source,
    Dest,
    RestoreTo,
}

struct App {
    conn: markhor_x11::Conn,
    win: u32,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    glyphs: markhor_render::GlyphCache,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    cfg: Config,
    snapshots: Vec<Snapshot>,
    selected_snap: Option<usize>,
    browse_rel: PathBuf, // inside selected snapshot
    entries: Vec<(String, bool, u64)>,
    selected_entry: Option<usize>,
    status: String,
    busy: Option<String>,
    progress: f64,
    child_slot: std::sync::Arc<std::sync::Mutex<Option<std::process::Child>>>,
    panel: Option<markhor_appkit::OpenPanel>,
    panel_purpose: PanelPurpose,
    schedule_open: bool,
    prune_confirm: Option<Vec<Snapshot>>,
    scroll_snaps: usize,
    scroll_entries: usize,
    tx: Sender<Msg>,
    rx: Receiver<Msg>,
    demo: bool,
    dirty: bool,
}

impl App {
    fn refresh(&mut self) {
        if self.demo {
            let names = [
                "2027-01-02_183359",
                "2027-01-02_120000",
                "2027-01-01_183000",
                "2026-12-31_183000",
                "2026-12-28_183000",
            ];
            self.snapshots = names
                .iter()
                .map(|n| Snapshot {
                    name: n.to_string(),
                    path: PathBuf::from(&self.cfg.dest).join(n),
                })
                .collect();
        } else if !self.cfg.dest.is_empty() {
            self.snapshots = core::list_snapshots(Path::new(&self.cfg.dest));
        } else {
            self.snapshots.clear();
        }
        if self.selected_snap.map(|i| i >= self.snapshots.len()).unwrap_or(true) {
            self.selected_snap = if self.snapshots.is_empty() { None } else { Some(0) };
            self.browse_rel = PathBuf::new();
        }
        self.refresh_entries();
        self.dirty = true;
    }

    fn refresh_entries(&mut self) {
        self.selected_entry = None;
        self.scroll_entries = 0;
        if self.demo {
            self.entries = if self.browse_rel.as_os_str().is_empty() {
                vec![
                    ("Documents".into(), true, 0),
                    ("Pictures".into(), true, 0),
                    ("Projects".into(), true, 0),
                    ("notes.txt".into(), false, 4_210),
                    ("budget-2027.ods".into(), false, 88_400),
                ]
            } else {
                vec![
                    ("report-final.pdf".into(), false, 1_240_000),
                    ("report-draft.pdf".into(), false, 980_000),
                    ("letter-to-bank.txt".into(), false, 2_300),
                ]
            };
            return;
        }
        match self.selected_snap.and_then(|i| self.snapshots.get(i)) {
            Some(snap) => {
                self.entries = core::list_entries(&snap.path.join(&self.browse_rel));
            }
            None => self.entries.clear(),
        }
    }

    fn spawn_job<F>(&mut self, label: &str, f: F)
    where
        F: FnOnce(Sender<Msg>) -> String + Send + 'static,
    {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(label.to_string());
        self.progress = 0.0;
        self.status = format!("{}…", label);
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let status = f(tx.clone());
            let _ = tx.send(Msg::Done(status));
        });
        self.dirty = true;
    }

    fn chosen_path(&self) -> Option<PathBuf> {
        // Snapshot + browse dir + selected entry (or the
        // browse dir itself when nothing is selected).
        let snap = self.selected_snap.and_then(|i| self.snapshots.get(i))?;
        let mut p = snap.path.join(&self.browse_rel);
        if let Some(i) = self.selected_entry {
            if let Some((name, _, _)) = self.entries.get(i) {
                p = p.join(name);
            }
        }
        Some(p)
    }

    fn act(&mut self, action: &str) {
        if self.schedule_open {
            self.schedule_act(action);
            self.dirty = true;
            return;
        }
        if self.prune_confirm.is_some() {
            match action {
                "prune:cancel" => self.prune_confirm = None,
                "prune:confirm" => {
                    self.prune_confirm = None;
                    if self.demo {
                        self.status = "Demo data — nothing was deleted".into();
                    } else {
                        let cfg = self.cfg.clone();
                        self.spawn_job("Pruning old snapshots", move |_| {
                            let (deleted, errors) = run_prune(&cfg);
                            if errors.is_empty() {
                                format!("Pruned {} old snapshot(s)", deleted)
                            } else {
                                format!("Pruned {}; errors: {}", deleted, errors.join("; "))
                            }
                        });
                    }
                }
                _ => {}
            }
            self.dirty = true;
            return;
        }
        match action {
            "backup" => {
                if self.demo {
                    self.status = "Demo data — no backup was run".into();
                    self.dirty = true;
                    return;
                }
                if self.cfg.source.is_empty() || self.cfg.dest.is_empty() {
                    self.status = "Choose a source and a destination first".into();
                    self.dirty = true;
                    return;
                }
                let cfg = self.cfg.clone();
                let slot = self.child_slot.clone();
                self.spawn_job("Backing up", move |tx| {
                    let tx2 = tx.clone();
                    match run_backup(
                        Path::new(&cfg.source),
                        Path::new(&cfg.dest),
                        Some(&slot),
                        move |p, line| {
                            let _ = tx2.send(Msg::Progress(p, line.to_string()));
                        },
                    ) {
                        Ok(name) => {
                            let (deleted, _) = run_prune(&cfg);
                            if deleted > 0 {
                                format!("Backup complete ({}) · pruned {} old", core::snapshot_label(&name), deleted)
                            } else {
                                format!("Backup complete ({})", core::snapshot_label(&name))
                            }
                        }
                        Err(e) => e,
                    }
                });
            }
            "cancel" => {
                if let Ok(mut guard) = self.child_slot.lock() {
                    if let Some(mut child) = guard.take() {
                        let _ = child.kill();
                        let _ = child.wait();
                        self.status = "Cancelling…".into();
                    }
                }
            }
            "choose-source" => self.open_folder_panel(PanelPurpose::Source, "Choose Source Folder"),
            "choose-dest" => self.open_folder_panel(PanelPurpose::Dest, "Choose Destination Folder"),
            "schedule" => self.schedule_open = true,
            "verify" => {
                let Some(snap) = self.selected_snap.and_then(|i| self.snapshots.get(i)).cloned() else {
                    self.status = "No snapshot to verify".into();
                    self.dirty = true;
                    return;
                };
                if self.demo {
                    self.status = "Demo snapshot verified: 1,284 files, no differences".into();
                    self.dirty = true;
                    return;
                }
                let source = self.cfg.source.clone();
                self.spawn_job("Verifying snapshot", move |_| {
                    let (files, bytes, unreadable) = core::dir_stats(&snap.path);
                    let mut msg = format!(
                        "{}: {} files, {}",
                        core::snapshot_label(&snap.name),
                        files,
                        fmt_bytes(bytes)
                    );
                    if unreadable > 0 {
                        msg += &format!(", {} unreadable", unreadable);
                    }
                    if !source.is_empty() && Path::new(&source).exists() {
                        let out = std::process::Command::new("rsync")
                            .args([
                                "-aHn",
                                "--itemize-changes",
                                &format!("{}/", source),
                                &format!("{}/", snap.path.display()),
                            ])
                            .output();
                        match out {
                            Ok(o) => {
                                let diffs = core::count_itemize_diffs(&String::from_utf8_lossy(&o.stdout));
                                if diffs == 0 {
                                    msg += " · matches source exactly";
                                } else {
                                    msg += &format!(" · {} item(s) differ from source now", diffs);
                                }
                            }
                            Err(e) => msg += &format!(" · compare failed: {}", e),
                        }
                    }
                    msg
                });
            }
            "prune" => {
                let plan = core::prune_plan(&self.snapshots, self.cfg.keep_last, self.cfg.keep_days, today());
                if plan.is_empty() {
                    self.status = format!(
                        "Nothing to prune (keep newest {} + daily for {} days)",
                        self.cfg.keep_last, self.cfg.keep_days
                    );
                } else {
                    self.prune_confirm = Some(plan);
                }
            }
            "restore-original" => {
                let Some(chosen) = self.chosen_path() else {
                    self.status = "Select a snapshot file or folder first".into();
                    self.dirty = true;
                    return;
                };
                // Original location = source + path inside snapshot.
                let snap = self.snapshots[self.selected_snap.unwrap()].clone();
                let rel = chosen.strip_prefix(&snap.path).unwrap_or(Path::new("")).to_path_buf();
                let target_dir = Path::new(&self.cfg.source).join(rel.parent().unwrap_or(Path::new("")));
                self.restore(chosen, snap.path.clone(), target_dir);
            }
            "restore-to" => {
                if self.chosen_path().is_none() {
                    self.status = "Select a snapshot file or folder first".into();
                    self.dirty = true;
                    return;
                }
                self.open_folder_panel(PanelPurpose::RestoreTo, "Restore To Folder");
            }
            "browse-up" => {
                if self.browse_rel.pop() {
                    self.refresh_entries();
                }
            }
            a if a.starts_with("snap:") => {
                if let Ok(i) = a[5..].parse::<usize>() {
                    self.selected_snap = Some(i);
                    self.browse_rel = PathBuf::new();
                    self.refresh_entries();
                }
            }
            a if a.starts_with("entry:") => {
                if let Ok(i) = a[6..].parse::<usize>() {
                    if self.selected_entry == Some(i) {
                        // Second click opens a folder.
                        if let Some((name, is_dir, _)) = self.entries.get(i).cloned() {
                            if is_dir {
                                self.browse_rel.push(name);
                                self.refresh_entries();
                            }
                        }
                    } else {
                        self.selected_entry = Some(i);
                    }
                }
            }
            _ => {}
        }
        self.dirty = true;
    }

    fn restore(&mut self, chosen: PathBuf, snap_path: PathBuf, target_dir: PathBuf) {
        if self.demo {
            self.status = format!("Demo data — would restore to {}", target_dir.display());
            self.dirty = true;
            return;
        }
        let chosen_c = match core::guard_restore_source(&snap_path, &chosen) {
            Ok(p) => p,
            Err(e) => {
                self.status = e;
                self.dirty = true;
                return;
            }
        };
        if target_dir.starts_with(&snap_path) {
            self.status = "Cannot restore into the snapshot itself".into();
            self.dirty = true;
            return;
        }
        let name = chosen_c
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        self.spawn_job(&format!("Restoring {}", name), move |tx| {
            if let Err(e) = std::fs::create_dir_all(&target_dir) {
                return format!("Restore failed: {}", e);
            }
            let args = core::rsync_restore_args(&chosen_c, &target_dir);
            match std::process::Command::new(&args[0])
                .args(&args[1..])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
            {
                Ok(mut child) => {
                    if let Some(out) = child.stdout.take() {
                        for line in std::io::BufReader::new(out).lines().map_while(Result::ok) {
                            if let Some(p) = core::parse_rsync_progress(&line) {
                                let _ = tx.send(Msg::Progress(p, line));
                            }
                        }
                    }
                    match child.wait() {
                        Ok(s) if s.success() => {
                            format!("Restored {} to {}", name, target_dir.display())
                        }
                        Ok(s) => format!("Restore failed (rsync {})", s),
                        Err(e) => format!("Restore failed: {}", e),
                    }
                }
                Err(e) => format!("Cannot run rsync: {}", e),
            }
        });
    }

    fn open_folder_panel(&mut self, purpose: PanelPurpose, title: &str) {
        let start = match purpose {
            PanelPurpose::Source if !self.cfg.source.is_empty() => PathBuf::from(&self.cfg.source),
            PanelPurpose::Dest if !self.cfg.dest.is_empty() => PathBuf::from(&self.cfg.dest),
            _ => PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/".into())),
        };
        let mut spec = markhor_appkit::PanelSpec::open_file(title, start);
        spec.kind = markhor_appkit::PanelKind::OpenFolder;
        spec.choose_label = "Choose".into();
        self.panel_purpose = purpose;
        self.panel = Some(markhor_appkit::OpenPanel::new(spec));
        self.dirty = true;
    }

    fn panel_outcome(&mut self, outcome: Option<markhor_appkit::PanelOutcome>) {
        match outcome {
            Some(markhor_appkit::PanelOutcome::Chosen(path)) => {
                self.panel = None;
                match self.panel_purpose {
                    PanelPurpose::Source => {
                        self.cfg.source = path.display().to_string();
                        self.persist();
                        self.status = format!("Source: {}", path.display());
                    }
                    PanelPurpose::Dest => {
                        self.cfg.dest = path.display().to_string();
                        self.persist();
                        self.refresh();
                        self.status = format!(
                            "Destination: {} · {} snapshot(s)",
                            path.display(),
                            self.snapshots.len()
                        );
                    }
                    PanelPurpose::RestoreTo => {
                        if let (Some(chosen), Some(snap)) = (
                            self.chosen_path(),
                            self.selected_snap.and_then(|i| self.snapshots.get(i)).cloned(),
                        ) {
                            self.restore(chosen, snap.path.clone(), path);
                        }
                    }
                }
            }
            Some(markhor_appkit::PanelOutcome::Cancelled) => self.panel = None,
            None => {}
        }
        self.dirty = true;
    }

    fn persist(&mut self) {
        if !self.demo {
            if let Err(e) = save_config(&self.cfg) {
                self.status = format!("Cannot save settings: {}", e);
            }
        }
    }

    fn schedule_act(&mut self, action: &str) {
        match action {
            "sched:close" => self.schedule_open = false,
            "sched:off" => self.cfg.schedule = Schedule::Off,
            "sched:hourly" => self.cfg.schedule = Schedule::Hourly,
            "sched:daily" => self.cfg.schedule = Schedule::Daily,
            "sched:weekly" => self.cfg.schedule = Schedule::Weekly,
            "sched:keep-last-minus" => self.cfg.keep_last = self.cfg.keep_last.saturating_sub(1).max(1),
            "sched:keep-last-plus" => self.cfg.keep_last = (self.cfg.keep_last + 1).min(999),
            "sched:keep-days-minus" => self.cfg.keep_days = (self.cfg.keep_days - 1).max(0),
            "sched:keep-days-plus" => self.cfg.keep_days = (self.cfg.keep_days + 1).min(3650),
            "sched:install" => {
                self.persist();
                if self.demo {
                    self.status = "Demo data — no timer was installed".into();
                    self.schedule_open = false;
                    return;
                }
                let cfg = self.cfg.clone();
                self.schedule_open = false;
                self.spawn_job("Installing schedule", move |_| install_timer(&cfg));
            }
            "sched:remove" => {
                self.cfg.schedule = Schedule::Off;
                self.persist();
                if self.demo {
                    self.status = "Demo data — nothing to remove".into();
                    self.schedule_open = false;
                    return;
                }
                self.schedule_open = false;
                self.spawn_job("Removing schedule", move |_| remove_timer());
            }
            _ => {}
        }
    }

    fn poll(&mut self) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::Progress(p, _line) => {
                    self.progress = p;
                    self.dirty = true;
                }
                Msg::Done(status) => {
                    self.busy = None;
                    self.progress = 0.0;
                    self.status = status;
                    self.refresh();
                    self.dirty = true;
                }
            }
        }
    }
}

fn fmt_bytes(n: u64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1000.0 && i < UNITS.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 {
        format!("{} B", n)
    } else if v >= 100.0 {
        format!("{:.0} {}", v, UNITS[i])
    } else {
        format!("{:.1} {}", v, UNITS[i])
    }
}

fn systemd_user_dir() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from(std::env::var("HOME").unwrap_or_else(|_| "/".into())).join(".config")
        });
    base.join("systemd").join("user")
}

fn systemctl_user(args: &[&str]) -> Result<String, String> {
    let out = std::process::Command::new("systemctl")
        .arg("--user")
        .args(args)
        .output()
        .map_err(|e| format!("systemctl: {}", e))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr)
            .lines()
            .last()
            .unwrap_or("systemctl failed")
            .trim()
            .to_string())
    }
}

fn install_timer(cfg: &Config) -> String {
    if cfg.schedule == Schedule::Off {
        return remove_timer();
    }
    if cfg.source.is_empty() || cfg.dest.is_empty() {
        return "Choose a source and destination before scheduling".into();
    }
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("markhor-timevault"));
    let dir = systemd_user_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        return format!("Cannot create {}: {}", dir.display(), e);
    }
    let service = core::service_unit(&exe, Path::new(&cfg.source), Path::new(&cfg.dest));
    let Some(timer) = core::timer_unit(cfg.schedule) else {
        return "No schedule selected".into();
    };
    if let Err(e) = std::fs::write(dir.join("markhor-timevault.service"), service) {
        return format!("Cannot write service unit: {}", e);
    }
    if let Err(e) = std::fs::write(dir.join("markhor-timevault.timer"), timer) {
        return format!("Cannot write timer unit: {}", e);
    }
    match systemctl_user(&["daemon-reload"])
        .and_then(|_| systemctl_user(&["enable", "--now", "markhor-timevault.timer"]))
    {
        Ok(_) => format!("Scheduled {} backups (systemd user timer)", cfg.schedule.label().to_lowercase()),
        Err(e) => format!(
            "Units written to {} but systemctl failed: {} (no user session?)",
            dir.display(),
            e
        ),
    }
}

fn remove_timer() -> String {
    let dir = systemd_user_dir();
    let _ = systemctl_user(&["disable", "--now", "markhor-timevault.timer"]);
    let mut removed = 0;
    for name in ["markhor-timevault.timer", "markhor-timevault.service"] {
        if std::fs::remove_file(dir.join(name)).is_ok() {
            removed += 1;
        }
    }
    let _ = systemctl_user(&["daemon-reload"]);
    if removed > 0 {
        "Schedule removed".into()
    } else {
        "No schedule was installed".into()
    }
}

fn text(
    ctx: &cairo::Context,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    m: &markhor_theme::Metrics,
    size: f64,
    weight: markhor_render::Weight,
    color: markhor_theme::Rgba,
    s: &str,
) {
    markhor_render::draw_text_box_vcenter(ctx, x, y, w.max(0.0), h, &m.font_family, size, weight, color, s, false);
}

impl App {
    #[allow(clippy::too_many_arguments)]
    fn toolbar_item(
        &mut self,
        ctx: &cairo::Context,
        x: i32,
        icon: &str,
        label: &str,
        action: &str,
        enabled: bool,
        m: &markhor_theme::Metrics,
        t: &markhor_theme::Theme,
    ) {
        let (w, h, y) = (62, 52, 6);
        let hovered = self
            .tracker
            .pointer
            .map(|(px, py)| px >= x && px < x + w && py >= y && py < y + h)
            .unwrap_or(false);
        if enabled && hovered {
            markhor_render::fill_rounded(ctx, x as f64 + 2.0, y as f64, (w - 4) as f64, h as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(0.35));
        }
        let ink = t.colors.c(&t.colors.text).with_alpha(if enabled { 1.0 } else { 0.35 });
        if icon.starts_with("lucide:") {
            self.glyphs.draw(ctx, icon, x as f64 + (w - 24) as f64 / 2.0, y as f64 + 4.0, 24.0, ink);
        } else {
            self.icons.draw_icon(ctx, icon, label, x as f64 + (w - 26) as f64 / 2.0, y as f64 + 3.0, 26.0);
        }
        markhor_render::draw_text_box_vcenter(ctx, x as f64, (y + 30) as f64, w as f64, 18.0, &m.font_family, m.small_font_size - 1.0, markhor_render::Weight::Normal, ink, label, true);
        if enabled {
            self.hits.push(x, y, w, h, action);
        } else {
            self.hits.push_disabled(x, y, w, h, action);
        }
    }

    fn draw(&mut self) {
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w.max(50), self.h.max(50));
        let surf = markhor_render::new_surface(w, h);
        let ctx = cairo::Context::new(&surf).unwrap();
        self.hits.clear();
        markhor_render::set(&ctx, t.colors.c(&t.colors.background));
        ctx.rectangle(0.0, 0.0, w as f64, h as f64);
        let _ = ctx.fill();
        let pad = m.spacing_lg;
        let ink = t.colors.c(&t.colors.text);
        let sub_ink = t.colors.c(&t.colors.text_secondary);
        markhor_appkit::heading_box(&ctx, pad, 16, 220, &m, &t, "Time Vault");
        let busy = self.busy.is_some();
        let has_snap = self.selected_snap.is_some();
        let items: Vec<(&str, &str, &str, bool)> = if busy {
            vec![("lucide:x", "Cancel", "cancel", true)]
        } else {
            vec![
                ("lucide:refresh-cw", "Back Up", "backup", true),
                ("lucide:check", "Verify", "verify", has_snap),
                ("lucide:clock", "Schedule", "schedule", true),
                ("lucide:trash-2", "Prune", "prune", has_snap),
            ]
        };
        let mut tx = w - pad - items.len() as i32 * 62;
        for (icon, label, action, enabled) in &items {
            self.toolbar_item(&ctx, tx, icon, label, action, *enabled, &m, &t);
            tx += 62;
        }
        markhor_appkit::draw_hairline_h(&ctx, 0.0, 64.0, w as f64, &t);

        // Setup card: source / destination / schedule.
        let card_y = 76;
        let card_h = 108;
        markhor_appkit::draw_card(&ctx, pad as f64, card_y as f64, (w - pad * 2) as f64, card_h as f64, &m, &t);
        let cx = pad + 18;
        let cw = w - pad * 2 - 36;
        let choose_w = markhor_appkit::button_width(&ctx, "Choose…", &m);
        let rows: [(&str, &str, &str); 2] = [
            ("Back up", if self.cfg.source.is_empty() { "Not chosen" } else { &self.cfg.source }, "choose-source"),
            ("To", if self.cfg.dest.is_empty() { "Not chosen" } else { &self.cfg.dest }, "choose-dest"),
        ];
        for (i, (label, value, action)) in rows.iter().enumerate() {
            let y = card_y + 14 + i as i32 * 36;
            text(&ctx, cx as f64, y as f64, 76.0, 28.0, &m, m.font_size, markhor_render::Weight::Normal, sub_ink, label);
            self.icons.draw_icon(&ctx, "folder", value, (cx + 80) as f64, (y + 2) as f64, 24.0);
            text(&ctx, (cx + 112) as f64, y as f64, (cw - 112 - choose_w - 12) as f64, 28.0, &m, m.font_size, markhor_render::Weight::Medium, ink, value);
            markhor_appkit::button_state(&ctx, &mut self.hits, cx + cw - choose_w, y, choose_w, "Choose…", false, action,
                markhor_appkit::ControlState { disabled: busy, ..Default::default() }, &m, &t);
        }
        let last = self
            .snapshots
            .first()
            .map(|s| core::snapshot_label(&s.name))
            .unwrap_or_else(|| "never".into());
        let summary = format!(
            "Last backup: {} · {} snapshot(s) · Schedule: {} · Keep newest {} + daily {} days",
            last,
            self.snapshots.len(),
            self.cfg.schedule.label(),
            self.cfg.keep_last,
            self.cfg.keep_days
        );
        text(&ctx, cx as f64, (card_y + card_h - 30) as f64, cw as f64, 22.0, &m, m.small_font_size, markhor_render::Weight::Normal, sub_ink, &summary);

        // Progress.
        let mut top = card_y + card_h + 14;
        if busy {
            markhor_appkit::draw_progress_bar(&ctx, pad as f64, top as f64 + 4.0, (w - pad * 2) as f64, (self.progress / 100.0).clamp(0.0, 1.0), &t);
            top += 24;
        }

        // Timeline (left) + browse (right).
        let side_w = 252.min(w / 3).max(190);
        markhor_appkit::draw_section_header(&ctx, pad as f64, top as f64, (side_w - pad) as f64, "Timeline", &m, &t);
        let list_top = top + 24;
        let row_h = 40;
        let rows_visible = ((h - list_top - 44) / row_h).max(1) as usize;
        self.scroll_snaps = self.scroll_snaps.min(self.snapshots.len().saturating_sub(1));
        if self.snapshots.is_empty() {
            text(&ctx, pad as f64, list_top as f64, (side_w - pad - 8) as f64, 40.0, &m, m.small_font_size, markhor_render::Weight::Normal, sub_ink,
                 "No snapshots yet — choose folders and Back Up Now");
        }
        for (vi, snap) in self.snapshots.iter().skip(self.scroll_snaps).take(rows_visible).enumerate() {
            let idx = self.scroll_snaps + vi;
            let y = list_top + vi as i32 * row_h;
            if self.selected_snap == Some(idx) {
                let _ = markhor_appkit::draw_sidebar_row_bubble(&ctx, side_w, y, row_h - 4, &m, &t);
            }
            self.glyphs.draw(&ctx, "lucide:clock", (pad - 2) as f64, (y + 8) as f64, 18.0, sub_ink);
            text(&ctx, (pad + 24) as f64, y as f64 + 1.0, (side_w - pad - 32) as f64, 20.0, &m, m.font_size, markhor_render::Weight::Medium, ink, &core::snapshot_label(&snap.name));
            text(&ctx, (pad + 24) as f64, y as f64 + 19.0, (side_w - pad - 32) as f64, 16.0, &m, m.small_font_size, markhor_render::Weight::Normal, sub_ink, &snap.name);
            self.hits.push(4, y, side_w - 8, row_h - 4, &format!("snap:{}", idx));
        }
        markhor_appkit::draw_hairline_v(&ctx, side_w as f64, top as f64, (h - top - 36) as f64, &t);

        let dx = side_w + pad;
        let dw = (w - dx - pad).max(160);
        // Breadcrumb + restore buttons.
        let crumb = if self.browse_rel.as_os_str().is_empty() {
            self.selected_snap
                .and_then(|i| self.snapshots.get(i))
                .map(|s| core::snapshot_label(&s.name))
                .unwrap_or_else(|| "Snapshot".into())
        } else {
            format!("…/{}", self.browse_rel.display())
        };
        if !self.browse_rel.as_os_str().is_empty() {
            self.glyphs.draw(&ctx, "lucide:chevron-left", dx as f64, top as f64, 18.0, ink);
            self.hits.push(dx, top - 2, 24, 24, "browse-up");
            text(&ctx, (dx + 26) as f64, top as f64, (dw - 26) as f64, 20.0, &m, m.font_size, markhor_render::Weight::Semibold, ink, &crumb);
        } else {
            text(&ctx, dx as f64, top as f64, dw as f64, 20.0, &m, m.font_size, markhor_render::Weight::Semibold, ink, &crumb);
        }
        let entry_top = list_top;
        let erow_h = 34;
        let erows = ((h - entry_top - 92) / erow_h).max(1) as usize;
        self.scroll_entries = self.scroll_entries.min(self.entries.len().saturating_sub(1));
        if has_snap && self.entries.is_empty() {
            text(&ctx, dx as f64, entry_top as f64, dw as f64, 24.0, &m, m.small_font_size, markhor_render::Weight::Normal, sub_ink, "This folder is empty in the snapshot");
        }
        for (vi, (name, is_dir, size)) in self.entries.iter().skip(self.scroll_entries).take(erows).enumerate() {
            let idx = self.scroll_entries + vi;
            let y = entry_top + vi as i32 * erow_h;
            if self.selected_entry == Some(idx) {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(&ctx, dx as f64, y as f64, dw as f64, (erow_h - 3) as f64, m.selection_radius, fill.with_alpha(0.25));
            }
            self.icons.draw_icon(&ctx, if *is_dir { "folder" } else { "text-x-generic" }, name, dx as f64 + 4.0, (y + 3) as f64, 24.0);
            text(&ctx, (dx + 36) as f64, y as f64, (dw - 130) as f64, erow_h as f64, &m, m.font_size, markhor_render::Weight::Normal, ink, name);
            if !is_dir {
                text(&ctx, (dx + dw - 90) as f64, y as f64, 90.0, erow_h as f64, &m, m.small_font_size, markhor_render::Weight::Normal, sub_ink, &fmt_bytes(*size));
            } else {
                self.glyphs.draw(&ctx, "lucide:chevron-right", (dx + dw - 20) as f64, (y + 8) as f64, 16.0, sub_ink);
            }
            self.hits.push(dx, y, dw, erow_h - 3, &format!("entry:{}", idx));
        }
        // Restore buttons.
        let by = h - 84;
        let b1 = markhor_appkit::button_width(&ctx, "Restore to Original", &m);
        let b2 = markhor_appkit::button_width(&ctx, "Restore to…", &m);
        let can_restore = has_snap && !busy;
        markhor_appkit::button_state(&ctx, &mut self.hits, dx + dw - b1 - b2 - 10, by, b1, "Restore to Original", false, "restore-original",
            markhor_appkit::ControlState { disabled: !can_restore, ..Default::default() }, &m, &t);
        markhor_appkit::button_state(&ctx, &mut self.hits, dx + dw - b2, by, b2, "Restore to…", false, "restore-to",
            markhor_appkit::ControlState { disabled: !can_restore, ..Default::default() }, &m, &t);
        let hint = if self.selected_entry.is_some() {
            "Selected item will be restored (never deletes existing files)"
        } else {
            "Select a file or folder, or restore the whole folder shown"
        };
        text(&ctx, dx as f64, by as f64, (dw - b1 - b2 - 24).max(0) as f64, 28.0, &m, m.small_font_size, markhor_render::Weight::Normal, sub_ink, hint);

        if self.schedule_open {
            self.draw_schedule(&ctx, w, h, &m, &t);
        }
        if self.prune_confirm.is_some() {
            self.draw_prune(&ctx, w, h, &m, &t);
        }
        if let Some(panel) = &mut self.panel {
            panel.paint(&ctx, w, h, &m, &t);
        }
        markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        markhor_appkit::draw_status_line(&ctx, pad as f64, (h - markhor_appkit::STATUS_LINE_BOTTOM) as f64, (w - pad * 2) as f64, &self.status, &m, &t);
        drop(ctx);
        let mut surf = surf;
        markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
        self.dirty = false;
    }

    fn draw_schedule(&mut self, ctx: &cairo::Context, w: i32, h: i32, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        markhor_render::paint_scrim(ctx, 0.0, 0.0, w as f64, h as f64);
        let cw = 460.min(w - 32);
        let ch = 380.min(h - 32);
        let cx = (w - cw) / 2;
        let cy = (h - ch) / 2;
        markhor_appkit::draw_card(ctx, cx as f64, cy as f64, cw as f64, ch as f64, m, t);
        let ink = t.colors.c(&t.colors.text);
        let sub = t.colors.c(&t.colors.text_secondary);
        let px = cx + 24;
        let pw = cw - 48;
        markhor_appkit::heading_box(ctx, px, cy + 20, pw, m, t, "Schedule");
        text(ctx, px as f64, (cy + 52) as f64, pw as f64, 36.0, m, m.font_size, markhor_render::Weight::Normal, sub,
             "Automatic backups run through a systemd user timer");
        let opts = [
            ("Off", "sched:off", Schedule::Off),
            ("Hourly", "sched:hourly", Schedule::Hourly),
            ("Daily", "sched:daily", Schedule::Daily),
            ("Weekly", "sched:weekly", Schedule::Weekly),
        ];
        let widths: Vec<i32> = vec![70, 90, 80, 90];
        let rects = markhor_appkit::draw_segmented(ctx, px, cy + 96, m.field_height, &widths,
            &opts.iter().map(|o| o.0).collect::<Vec<_>>(),
            opts.iter().position(|o| o.2 == self.cfg.schedule).unwrap_or(0),
            m.font_size, None, m, t);
        for (rect, (_, action, _)) in rects.iter().zip(opts.iter()) {
            self.hits.push(rect.0, rect.1, rect.2, rect.3, action);
        }
        // Retention steppers.
        let mut y = cy + 150;
        for (label, value, minus, plus) in [
            ("Keep newest snapshots", format!("{}", self.cfg.keep_last), "sched:keep-last-minus", "sched:keep-last-plus"),
            ("Plus one per day for (days)", format!("{}", self.cfg.keep_days), "sched:keep-days-minus", "sched:keep-days-plus"),
        ] {
            text(ctx, px as f64, y as f64, (pw - 150) as f64, 30.0, m, m.font_size, markhor_render::Weight::Normal, ink, label);
            let bw = 34;
            markhor_appkit::button_state(ctx, &mut self.hits, px + pw - 130, y, bw, "−", false, minus, Default::default(), m, t);
            markhor_render::draw_text_box_vcenter(ctx, (px + pw - 92) as f64, y as f64, 52.0, 30.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, ink, &value, true);
            markhor_appkit::button_state(ctx, &mut self.hits, px + pw - bw, y, bw, "+", false, plus, Default::default(), m, t);
            y += 44;
        }
        text(ctx, px as f64, y as f64, pw as f64, 36.0, m, m.small_font_size, markhor_render::Weight::Normal, sub,
             "Pruning only deletes snapshots inside the destination folder");
        let install_w = markhor_appkit::button_width(ctx, "Install Schedule", m);
        let remove_w = markhor_appkit::button_width(ctx, "Remove", m);
        let cancel_w = markhor_appkit::button_width(ctx, "Cancel", m);
        let by = cy + ch - 56;
        markhor_appkit::button_state(ctx, &mut self.hits, px, by, remove_w, "Remove", false, "sched:remove", Default::default(), m, t);
        markhor_appkit::button_state(ctx, &mut self.hits, px + pw - cancel_w - install_w - 10, by, cancel_w, "Cancel", false, "sched:close", Default::default(), m, t);
        markhor_appkit::button_state(ctx, &mut self.hits, px + pw - install_w, by, install_w, "Install Schedule", true, "sched:install", Default::default(), m, t);
    }

    fn draw_prune(&mut self, ctx: &cairo::Context, w: i32, h: i32, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let Some(plan) = self.prune_confirm.clone() else { return };
        markhor_render::paint_scrim(ctx, 0.0, 0.0, w as f64, h as f64);
        let cw = 460.min(w - 32);
        let ch = 360.min(h - 32);
        let cx = (w - cw) / 2;
        let cy = (h - ch) / 2;
        markhor_appkit::draw_card(ctx, cx as f64, cy as f64, cw as f64, ch as f64, m, t);
        let ink = t.colors.c(&t.colors.text);
        let sub = t.colors.c(&t.colors.text_secondary);
        let px = cx + 24;
        let pw = cw - 48;
        markhor_appkit::heading_box(ctx, px, cy + 20, pw, m, t, "Prune Old Snapshots?");
        text(ctx, px as f64, (cy + 52) as f64, pw as f64, 22.0, m, m.font_size, markhor_render::Weight::Normal, sub,
             &format!("{} snapshot(s) will be deleted from the destination:", plan.len()));
        let mut y = cy + 84;
        for snap in plan.iter().take(8) {
            text(ctx, px as f64, y as f64, pw as f64, 22.0, m, m.font_size, markhor_render::Weight::Normal, ink,
                 &format!("{}  ({})", core::snapshot_label(&snap.name), snap.name));
            y += 24;
        }
        if plan.len() > 8 {
            text(ctx, px as f64, y as f64, pw as f64, 22.0, m, m.small_font_size, markhor_render::Weight::Normal, sub,
                 &format!("…and {} more", plan.len() - 8));
        }
        let cancel_w = markhor_appkit::button_width(ctx, "Cancel", m);
        let prune_w = markhor_appkit::button_width(ctx, "Prune", m);
        let by = cy + ch - 56;
        markhor_appkit::button_state(ctx, &mut self.hits, px + pw - cancel_w - prune_w - 10, by, cancel_w, "Cancel", false, "prune:cancel", Default::default(), m, t);
        markhor_appkit::button_state(ctx, &mut self.hits, px + pw - prune_w, by, prune_w, "Prune", true, "prune:confirm", Default::default(), m, t);
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--backup-once") {
        std::process::exit(backup_once_cli(&args));
    }
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-timevault [--backup-once [--source DIR] [--dest DIR]]");
        return;
    }
    let demo = std::env::var("MARKHOR_TIMEVAULT_DEMO").is_ok();
    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-timevault",
        "Time Vault",
        "MARKHOR_TIMEVAULT_GEOMETRY",
        (170, 80, 960, 640),
        markhor_appkit::WindowSize { min: (760, 500), max: None },
    );
    let (tx, rx) = channel();
    let theme = LiveTheme::new();
    let icons = markhor_render::IconCache::new(&theme.theme.icon_theme.clone());
    let cfg = if demo {
        Config {
            source: "/home/demo".into(),
            dest: "/run/media/demo/BACKUP/TimeVault".into(),
            keep_last: 10,
            keep_days: 30,
            schedule: Schedule::Daily,
        }
    } else {
        load_config()
    };
    let mut app = App {
        conn,
        win,
        w,
        h,
        theme,
        icons,
        glyphs: markhor_render::GlyphCache::new(),
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        cfg,
        snapshots: Vec::new(),
        selected_snap: None,
        browse_rel: PathBuf::new(),
        entries: Vec::new(),
        selected_entry: None,
        status: String::new(),
        busy: None,
        progress: 0.0,
        child_slot: std::sync::Arc::new(std::sync::Mutex::new(None)),
        panel: None,
        panel_purpose: PanelPurpose::Source,
        schedule_open: false,
        prune_confirm: None,
        scroll_snaps: 0,
        scroll_entries: 0,
        tx,
        rx,
        demo,
        dirty: true,
    };
    app.refresh();
    app.status = if app.cfg.source.is_empty() || app.cfg.dest.is_empty() {
        "Choose a source and destination to start backing up".into()
    } else {
        format!("{} snapshot(s) in {}", app.snapshots.len(), app.cfg.dest)
    };
    let menubar: markhor_appkit::appmenu::Menus = vec![
        (
            "Backup".into(),
            vec![
                ("Back Up Now".into(), "backup".into()),
                ("Verify Snapshot".into(), "verify".into()),
                ("Schedule…".into(), "schedule".into()),
                ("Prune Old Snapshots…".into(), "prune".into()),
            ],
        ),
        (
            "Restore".into(),
            vec![
                ("Restore to Original".into(), "restore-original".into()),
                ("Restore to…".into(), "restore-to".into()),
            ],
        ),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("TIMEVAULT_READY snapshots={}", app.snapshots.len());
    markhor_core::log("markhor-timevault", "TIMEVAULT_READY");
    app.draw();
    loop {
        if app.theme.poll() {
            app.dirty = true;
        }
        app.poll();
        if let Some(panel) = &mut app.panel {
            if panel.poll() {
                app.dirty = true;
            }
        }
        if let Some(event) = markhor_appkit::poll_event(&app.conn) {
            if let Some(action) = markhor_appkit::appmenu::action_for(&app.conn, &menubar, &event) {
                app.act(&action);
            }
            match event {
                Event::Expose(e) => {
                    if e.window == app.win && e.count == 0 {
                        app.dirty = true;
                    }
                }
                Event::ConfigureNotify(e) => {
                    if e.window == app.win && (app.w != e.width as i32 || app.h != e.height as i32) {
                        app.w = e.width as i32;
                        app.h = e.height as i32;
                        app.dirty = true;
                    }
                }
                Event::MotionNotify(e) => {
                    app.tracker.pointer = Some((e.event_x as i32, e.event_y as i32));
                    app.tracker.apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                    app.dirty = true;
                }
                Event::ButtonPress(e) => {
                    if app.panel.is_some() {
                        let m = app.theme.metrics.clone();
                        let (pw, ph) = (app.w, app.h);
                        let outcome = app.panel.as_mut().and_then(|p| {
                            p.press(e.event_x as i32, e.event_y as i32, e.detail, pw, ph, &m)
                        });
                        app.panel_outcome(outcome);
                        app.dirty = true;
                    } else if e.detail == 4 || e.detail == 5 {
                        if (e.event_x as i32) < 260 {
                            if e.detail == 4 {
                                app.scroll_snaps = app.scroll_snaps.saturating_sub(2);
                            } else {
                                app.scroll_snaps += 2;
                            }
                        } else if e.detail == 4 {
                            app.scroll_entries = app.scroll_entries.saturating_sub(2);
                        } else {
                            app.scroll_entries += 2;
                        }
                        app.dirty = true;
                    } else if e.detail == 1 {
                        if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                            app.act(&action);
                        }
                    }
                }
                Event::KeyPress(e) => {
                    if app.panel.is_some() {
                        if let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state)) {
                            let m = app.theme.metrics.clone();
                            let outcome = app.panel.as_mut().and_then(|p| p.key(&key, false, app.w, app.h, &m));
                            app.panel_outcome(outcome);
                        }
                        app.dirty = true;
                    } else if let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state)) {
                        match key {
                            Key::Escape => {
                                app.schedule_open = false;
                                app.prune_confirm = None;
                            }
                            Key::Down | Key::Up => {
                                let cur = app.selected_snap.unwrap_or(0);
                                let idx = if key == Key::Down {
                                    (cur + 1).min(app.snapshots.len().saturating_sub(1))
                                } else {
                                    cur.saturating_sub(1)
                                };
                                if !app.snapshots.is_empty() {
                                    app.act(&format!("snap:{}", idx));
                                }
                            }
                            _ => {
                                if let Some(fk) = app.tracker.focus_key(&app.hits, e.detail, u16::from(e.state)) {
                                    if let markhor_appkit::FocusKey::Activate(a) = fk {
                                        app.act(&a);
                                    }
                                }
                            }
                        }
                        app.dirty = true;
                    }
                }
                _ => {}
            }
        }
        if app.dirty {
            app.draw();
        }
        let _ = app.conn.flush();
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}
