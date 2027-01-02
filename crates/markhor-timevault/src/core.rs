// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-timevault core — snapshot naming, rsync argv,
//! prune planning, systemd units and the delete guards.
//!
//! The hard rule lives here: nothing is ever deleted
//! unless it is a direct child of the chosen destination,
//! its name parses as a snapshot stamp, and it is not a
//! symlink. Restore never uses --delete.

use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub name: String,
    pub path: PathBuf,
}

/// "2027-01-02_183359" — sortable, filesystem-safe.
pub fn format_stamp(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> String {
    format!("{:04}-{:02}-{:02}_{:02}{:02}{:02}", y, mo, d, h, mi, s)
}

/// Parse a snapshot name (optionally suffixed "-2", "-3"
/// for same-second backups). Returns (y, mo, d, h, mi, s).
pub fn parse_snapshot_name(name: &str) -> Option<(i32, u32, u32, u32, u32, u32)> {
    let base = match name.rsplit_once('-') {
        Some((head, tail)) if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) && head.len() == 17 => head,
        _ => name,
    };
    let b = base.as_bytes();
    if base.len() != 17 || b[4] != b'-' || b[7] != b'-' || b[10] != b'_' {
        return None;
    }
    let num = |a: usize, n: usize| base.get(a..a + n)?.parse::<u32>().ok();
    let (y, mo, d) = (num(0, 4)? as i32, num(5, 2)?, num(8, 2)?);
    let (h, mi, s) = (num(11, 2)?, num(13, 2)?, num(15, 2)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 60 {
        return None;
    }
    Some((y, mo, d, h, mi, s))
}

pub fn is_snapshot_name(name: &str) -> bool {
    parse_snapshot_name(name).is_some()
}

/// Human label: "2 Jan 2027, 18:33".
pub fn snapshot_label(name: &str) -> String {
    const MONTHS: &[&str] = &["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    match parse_snapshot_name(name) {
        Some((y, mo, d, h, mi, _)) => format!(
            "{} {} {}, {:02}:{:02}",
            d,
            MONTHS[(mo.max(1).min(12) - 1) as usize],
            y,
            h,
            mi
        ),
        None => name.to_string(),
    }
}

/// Snapshots in `dest`, newest first. Only real
/// directories with stamp names — ".incomplete-*" staging
/// dirs and stray folders are ignored, never touched.
pub fn list_snapshots(dest: &Path) -> Vec<Snapshot> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dest) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if !is_snapshot_name(&name) {
                continue;
            }
            let is_dir = e
                .file_type()
                .map(|t| t.is_dir() && !t.is_symlink())
                .unwrap_or(false);
            if is_dir {
                out.push(Snapshot { name, path: e.path() });
            }
        }
    }
    out.sort_by(|a, b| b.name.cmp(&a.name));
    out
}

/// First free snapshot name for `base` stamp in `dest`.
pub fn unique_snapshot_name(dest: &Path, base: &str) -> String {
    if !dest.join(base).exists() {
        return base.to_string();
    }
    for n in 2..1000 {
        let cand = format!("{}-{}", base, n);
        if !dest.join(&cand).exists() {
            return cand;
        }
    }
    format!("{}-{}", base, std::process::id())
}

fn canon(p: &Path) -> Option<PathBuf> {
    std::fs::canonicalize(p).ok()
}

/// THE delete guard. A snapshot may be deleted only when:
/// dest exists, target is a direct child of dest (after
/// canonicalisation, so ".." and symlinked parents cannot
/// smuggle it out), the name parses as a stamp, and the
/// target itself is not a symlink.
pub fn guard_snapshot_delete(dest: &Path, target: &Path) -> Result<PathBuf, String> {
    let dest_c = canon(dest).ok_or_else(|| format!("Destination {} does not exist", dest.display()))?;
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .ok_or("No snapshot name")?;
    if !is_snapshot_name(&name) {
        return Err(format!("{} is not a Time Vault snapshot — refusing to delete", name));
    }
    let meta = std::fs::symlink_metadata(target)
        .map_err(|e| format!("Cannot inspect {}: {}", target.display(), e))?;
    if meta.file_type().is_symlink() {
        return Err(format!("{} is a symlink — refusing to delete", name));
    }
    if !meta.is_dir() {
        return Err(format!("{} is not a folder", name));
    }
    let target_c = canon(target).ok_or("Cannot resolve snapshot path")?;
    if target_c.parent() != Some(dest_c.as_path()) {
        return Err(format!(
            "{} is not directly inside {} — refusing to delete",
            target.display(),
            dest.display()
        ));
    }
    if target_c == dest_c {
        return Err("Refusing to delete the destination itself".into());
    }
    Ok(target_c)
}

/// Source/destination sanity before any backup runs:
/// source must exist, neither may contain the other
/// (rsync would recurse into its own output), and the
/// destination may not be the filesystem root.
pub fn guard_backup_paths(source: &Path, dest: &Path) -> Result<(), String> {
    if !source.exists() {
        return Err(format!("Source {} does not exist", source.display()));
    }
    if dest.as_os_str().is_empty() {
        return Err("Choose a destination first".into());
    }
    let src_c = canon(source).unwrap_or_else(|| source.to_path_buf());
    // Dest may not exist yet: canonicalise its parent and
    // re-attach the final component.
    let dest_c = match canon(dest) {
        Some(d) => d,
        None => {
            let parent = dest.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("/"));
            let parent_c = canon(parent)
                .ok_or_else(|| format!("Destination folder {} does not exist", parent.display()))?;
            match dest.file_name() {
                Some(n) => parent_c.join(n),
                None => parent_c,
            }
        }
    };
    if dest_c == Path::new("/") {
        return Err("The destination cannot be the root folder".into());
    }
    if src_c == dest_c {
        return Err("Source and destination are the same folder".into());
    }
    if dest_c.starts_with(&src_c) {
        return Err("The destination is inside the source — backups would contain themselves".into());
    }
    if src_c.starts_with(&dest_c) {
        return Err("The source is inside the destination — choose separate folders".into());
    }
    Ok(())
}

/// rsync argv for one snapshot. Contents of source land
/// in the snapshot dir; --link-dest hard-links unchanged
/// files against the previous snapshot (Time Machine
/// style), so each snapshot is a full browsable tree at
/// near-zero extra space. No --delete: the staging dir
/// starts empty.
pub fn rsync_backup_args(source: &Path, staging: &Path, link_dest: Option<&Path>) -> Vec<String> {
    let mut args = vec![
        "rsync".into(),
        "-aH".into(),
        "--info=progress2".into(),
        "--human-readable".into(),
    ];
    if let Some(prev) = link_dest {
        args.push(format!("--link-dest={}", prev.display()));
    }
    args.push(format!("{}/", source.display()));
    args.push(format!("{}/", staging.display()));
    args
}

/// Restore argv. Deliberately NO --delete: restoring can
/// add/overwrite, never remove what is already there.
pub fn rsync_restore_args(from: &Path, to_dir: &Path) -> Vec<String> {
    vec![
        "rsync".into(),
        "-aH".into(),
        "--info=progress2".into(),
        from.display().to_string(),
        format!("{}/", to_dir.display()),
    ]
}

/// Percent from an rsync --info=progress2 line:
/// "  1,234,567  42%  123.45MB/s    0:00:07 …"
pub fn parse_rsync_progress(line: &str) -> Option<f64> {
    for tok in line.split_whitespace() {
        if let Some(p) = tok.strip_suffix('%') {
            if let Ok(v) = p.parse::<f64>() {
                return Some(v.clamp(0.0, 100.0));
            }
        }
    }
    None
}

/// Days since civil epoch (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i32, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y } as i64;
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = ((m + 9) % 12) as i64;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Prune plan: keep the newest `keep_last` snapshots,
/// plus the newest snapshot of each of the last
/// `keep_days` days. Everything else is returned for
/// deletion (still passed through the delete guard).
/// `snapshots` must be newest-first; `today` is (y, mo, d).
pub fn prune_plan(
    snapshots: &[Snapshot],
    keep_last: usize,
    keep_days: i64,
    today: (i32, u32, u32),
) -> Vec<Snapshot> {
    let today_days = days_from_civil(today.0, today.1, today.2);
    let mut kept_days: Vec<i64> = Vec::new();
    let mut delete = Vec::new();
    for (i, snap) in snapshots.iter().enumerate() {
        if i < keep_last.max(1) {
            if let Some((y, mo, d, ..)) = parse_snapshot_name(&snap.name) {
                let day = days_from_civil(y, mo, d);
                if !kept_days.contains(&day) {
                    kept_days.push(day);
                }
            }
            continue;
        }
        let keep = match parse_snapshot_name(&snap.name) {
            Some((y, mo, d, ..)) => {
                let day = days_from_civil(y, mo, d);
                let within = today_days - day < keep_days.max(0) && day <= today_days;
                if within && !kept_days.contains(&day) {
                    kept_days.push(day);
                    true
                } else {
                    false
                }
            }
            None => false,
        };
        if !keep {
            delete.push(snap.clone());
        }
    }
    delete
}

/// Walk a tree: (files, bytes, unreadable entries).
/// Symlinks are counted as files, never followed.
pub fn dir_stats(root: &Path) -> (u64, u64, u64) {
    fn walk(dir: &Path, acc: &mut (u64, u64, u64)) {
        let rd = match std::fs::read_dir(dir) {
            Ok(r) => r,
            Err(_) => {
                acc.2 += 1;
                return;
            }
        };
        for e in rd.flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => walk(&e.path(), acc),
                Ok(_) => {
                    acc.0 += 1;
                    if let Ok(md) = e.metadata() {
                        acc.1 += md.len();
                    }
                }
                Err(_) => acc.2 += 1,
            }
        }
    }
    let mut acc = (0, 0, 0);
    walk(root, &mut acc);
    acc
}

/// Unique-inode bytes across snapshot dirs — the real
/// space Time Vault uses once hard links are accounted.
pub fn unique_bytes(roots: &[PathBuf]) -> u64 {
    use std::os::unix::fs::MetadataExt;
    let mut seen: std::collections::HashSet<(u64, u64)> = std::collections::HashSet::new();
    let mut total = 0u64;
    fn walk(dir: &Path, seen: &mut std::collections::HashSet<(u64, u64)>, total: &mut u64) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                if let Ok(t) = e.file_type() {
                    if t.is_dir() {
                        walk(&e.path(), seen, total);
                    } else if let Ok(md) = e.metadata() {
                        if seen.insert((md.dev(), md.ino())) {
                            *total += md.len();
                        }
                    }
                }
            }
        }
    }
    for r in roots {
        walk(r, &mut seen, &mut total);
    }
    total
}

/// Entries of a snapshot folder for browsing:
/// (name, is_dir, size), folders first, then name.
pub fn list_entries(dir: &Path) -> Vec<(String, bool, u64)> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            let size = if is_dir {
                0
            } else {
                e.metadata().map(|m| m.len()).unwrap_or(0)
            };
            out.push((e.file_name().to_string_lossy().to_string(), is_dir, size));
        }
    }
    out.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase())));
    out
}

/// A restore source must really live inside the snapshot
/// it claims to (canonical check, symlink-proof).
pub fn guard_restore_source(snapshot: &Path, chosen: &Path) -> Result<PathBuf, String> {
    let snap_c = canon(snapshot).ok_or("Snapshot no longer exists")?;
    let chosen_c = canon(chosen).ok_or("That file no longer exists in the snapshot")?;
    if chosen_c != snap_c && !chosen_c.starts_with(&snap_c) {
        return Err("That path is outside the snapshot — refusing to restore".into());
    }
    Ok(chosen_c)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Schedule {
    Off,
    Hourly,
    Daily,
    Weekly,
}

impl Schedule {
    pub fn label(&self) -> &'static str {
        match self {
            Schedule::Off => "Off",
            Schedule::Hourly => "Hourly",
            Schedule::Daily => "Daily",
            Schedule::Weekly => "Weekly",
        }
    }
    pub fn on_calendar(&self) -> Option<&'static str> {
        match self {
            Schedule::Off => None,
            Schedule::Hourly => Some("hourly"),
            Schedule::Daily => Some("daily"),
            Schedule::Weekly => Some("weekly"),
        }
    }
    pub fn from_label(s: &str) -> Schedule {
        match s {
            "Hourly" => Schedule::Hourly,
            "Daily" => Schedule::Daily,
            "Weekly" => Schedule::Weekly,
            _ => Schedule::Off,
        }
    }
}

fn systemd_quote(arg: &str) -> String {
    if arg.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.' | '=' | ':')) && !arg.is_empty() {
        arg.to_string()
    } else {
        format!("\"{}\"", arg.replace('\\', "\\\\").replace('"', "\\\"").replace('%', "%%"))
    }
}

/// systemd user service running one headless backup.
pub fn service_unit(exe: &Path, source: &Path, dest: &Path) -> String {
    format!(
        "[Unit]\nDescription=Time Vault backup\n\n[Service]\nType=oneshot\nExecStart={} --backup-once --source {} --dest {}\n",
        systemd_quote(&exe.display().to_string()),
        systemd_quote(&source.display().to_string()),
        systemd_quote(&dest.display().to_string())
    )
}

pub fn timer_unit(schedule: Schedule) -> Option<String> {
    schedule.on_calendar().map(|cal| {
        format!(
            "[Unit]\nDescription=Time Vault scheduled backup\n\n[Timer]\nOnCalendar={}\nPersistent=true\nUnit=markhor-timevault.service\n\n[Install]\nWantedBy=timers.target\n",
            cal
        )
    })
}

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub source: String,
    pub dest: String,
    pub keep_last: usize,
    pub keep_days: i64,
    pub schedule: Schedule,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            source: String::new(),
            dest: String::new(),
            keep_last: 10,
            keep_days: 30,
            schedule: Schedule::Off,
        }
    }
}

impl Config {
    pub fn to_json(&self) -> String {
        serde_json::json!({
            "source": self.source,
            "dest": self.dest,
            "keep_last": self.keep_last,
            "keep_days": self.keep_days,
            "schedule": self.schedule.label(),
        })
        .to_string()
    }
    pub fn from_json(text: &str) -> Config {
        let v: serde_json::Value = serde_json::from_str(text).unwrap_or(serde_json::Value::Null);
        let d = Config::default();
        Config {
            source: v.get("source").and_then(|x| x.as_str()).unwrap_or(&d.source).to_string(),
            dest: v.get("dest").and_then(|x| x.as_str()).unwrap_or(&d.dest).to_string(),
            keep_last: v.get("keep_last").and_then(|x| x.as_u64()).map(|n| n as usize).unwrap_or(d.keep_last).clamp(1, 999),
            keep_days: v.get("keep_days").and_then(|x| x.as_i64()).unwrap_or(d.keep_days).clamp(0, 3650),
            schedule: Schedule::from_label(v.get("schedule").and_then(|x| x.as_str()).unwrap_or("Off")),
        }
    }
}

/// Count differing entries in `rsync -n --itemize-changes`
/// output (verify: snapshot vs source).
pub fn count_itemize_diffs(output: &str) -> usize {
    output
        .lines()
        .filter(|l| {
            let l = l.trim();
            l.len() > 11 && (l.starts_with('>') || l.starts_with('<') || l.starts_with('c') || l.starts_with('*'))
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("markhor-tv-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn names_and_labels() {
        assert_eq!(format_stamp(2027, 1, 2, 18, 33, 59), "2027-01-02_183359");
        assert_eq!(parse_snapshot_name("2027-01-02_183359"), Some((2027, 1, 2, 18, 33, 59)));
        assert_eq!(parse_snapshot_name("2027-01-02_183359-2"), Some((2027, 1, 2, 18, 33, 59)));
        assert!(parse_snapshot_name("2027-13-02_183359").is_none());
        assert!(parse_snapshot_name("holiday-photos").is_none());
        assert!(parse_snapshot_name(".incomplete-2027-01-02_183359").is_none());
        assert_eq!(snapshot_label("2027-01-02_183359"), "2 Jan 2027, 18:33");
    }

    #[test]
    fn delete_guard_never_leaves_dest() {
        let base = tmp("guard");
        let dest = base.join("vault");
        let snap = dest.join("2027-01-02_183359");
        std::fs::create_dir_all(&snap).unwrap();
        assert!(guard_snapshot_delete(&dest, &snap).is_ok());
        // Stray folder inside dest: not a snapshot.
        let stray = dest.join("holiday-photos");
        std::fs::create_dir_all(&stray).unwrap();
        assert!(guard_snapshot_delete(&dest, &stray).is_err());
        // Snapshot-shaped name OUTSIDE dest.
        let outside = base.join("2027-01-02_183359");
        std::fs::create_dir_all(&outside).unwrap();
        assert!(guard_snapshot_delete(&dest, &outside).is_err());
        // Nested inside a snapshot.
        let nested = snap.join("2027-01-03_000000");
        std::fs::create_dir_all(&nested).unwrap();
        assert!(guard_snapshot_delete(&dest, &nested).is_err());
        // Symlink with a snapshot name pointing outside.
        #[cfg(unix)]
        {
            let link = dest.join("2027-01-04_000000");
            std::os::unix::fs::symlink(&outside, &link).unwrap();
            assert!(guard_snapshot_delete(&dest, &link).is_err());
        }
        // Dest itself.
        assert!(guard_snapshot_delete(&dest, &dest).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn backup_path_guards() {
        let base = tmp("paths");
        let src = base.join("home");
        std::fs::create_dir_all(&src).unwrap();
        assert!(guard_backup_paths(&src, &base.join("vault")).is_ok());
        assert!(guard_backup_paths(&src, &src.join("vault")).is_err());
        assert!(guard_backup_paths(&src, &src).is_err());
        assert!(guard_backup_paths(&base.join("missing"), &base.join("vault")).is_err());
        assert!(guard_backup_paths(&src, Path::new("/")).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn rsync_args_and_progress() {
        let args = rsync_backup_args(Path::new("/home/demo"), Path::new("/vault/.incomplete-x"), Some(Path::new("/vault/2027-01-01_000000")));
        assert!(args.iter().any(|a| a == "--link-dest=/vault/2027-01-01_000000"));
        assert_eq!(args.last().unwrap(), "/vault/.incomplete-x/");
        assert!(!args.iter().any(|a| a == "--delete"));
        let restore = rsync_restore_args(Path::new("/vault/snap/file.txt"), Path::new("/home/demo"));
        assert!(!restore.iter().any(|a| a == "--delete"));
        assert_eq!(parse_rsync_progress("  1,234,567  42%  123.45MB/s    0:00:07"), Some(42.0));
        assert_eq!(parse_rsync_progress("sending incremental file list"), None);
        assert_eq!(count_itemize_diffs(">f+++++++++ new.txt\n.d..t...... dir/\n*deleting old.txt\n"), 2);
    }

    #[test]
    fn prune_keeps_last_and_daily() {
        let mk = |name: &str| Snapshot { name: name.into(), path: PathBuf::from(name) };
        let snaps = vec![
            mk("2027-01-10_120000"),
            mk("2027-01-10_060000"),
            mk("2027-01-09_120000"),
            mk("2027-01-09_060000"),
            mk("2027-01-01_120000"),
            mk("2026-12-01_120000"),
        ];
        // Keep newest 1 + one per day for 7 days (today Jan 10):
        // keep Jan10 12:00, Jan9 12:00; delete the rest.
        let del = prune_plan(&snaps, 1, 7, (2027, 1, 10));
        let names: Vec<&str> = del.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["2027-01-10_060000", "2027-01-09_060000", "2027-01-01_120000", "2026-12-01_120000"]);
        // keep_last covers everything.
        assert!(prune_plan(&snaps, 99, 0, (2027, 1, 10)).is_empty());
        // Never prune the newest, even with keep_last=0.
        let del = prune_plan(&snaps, 0, 0, (2027, 1, 10));
        assert!(!del.iter().any(|s| s.name == "2027-01-10_120000"));
    }

    #[test]
    fn units_config_and_stats() {
        let svc = service_unit(Path::new("/usr/bin/markhor-timevault"), Path::new("/home/demo/My Docs"), Path::new("/mnt/vault"));
        assert!(svc.contains("--backup-once"));
        assert!(svc.contains("\"/home/demo/My Docs\""));
        assert!(timer_unit(Schedule::Daily).unwrap().contains("OnCalendar=daily"));
        assert!(timer_unit(Schedule::Off).is_none());
        let cfg = Config { source: "/a".into(), dest: "/b".into(), keep_last: 5, keep_days: 14, schedule: Schedule::Hourly };
        assert_eq!(Config::from_json(&cfg.to_json()), cfg);
        assert_eq!(Config::from_json("garbage"), Config::default());
        let base = tmp("stats");
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("a.txt"), b"12345").unwrap();
        std::fs::write(base.join("sub/b.txt"), b"123").unwrap();
        assert_eq!(dir_stats(&base), (2, 8, 0));
        // Hard link counted once in unique bytes.
        std::fs::hard_link(base.join("a.txt"), base.join("sub/a-link.txt")).unwrap();
        assert_eq!(unique_bytes(&[base.clone()]), 8);
        let entries = list_entries(&base);
        assert_eq!(entries[0].0, "sub");
        assert!(guard_restore_source(&base, &base.join("a.txt")).is_ok());
        assert!(guard_restore_source(&base, Path::new("/etc/hostname")).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn listing_ignores_staging_and_strays() {
        let base = tmp("list");
        for n in ["2027-01-02_183359", "2027-01-03_090000", ".incomplete-2027-01-03_100000", "notes"] {
            std::fs::create_dir_all(base.join(n)).unwrap();
        }
        let snaps = list_snapshots(&base);
        assert_eq!(snaps.len(), 2);
        assert_eq!(snaps[0].name, "2027-01-03_090000");
        assert_eq!(unique_snapshot_name(&base, "2027-01-02_183359"), "2027-01-02_183359-2");
        assert_eq!(unique_snapshot_name(&base, "2027-01-05_000000"), "2027-01-05_000000");
        let _ = std::fs::remove_dir_all(&base);
    }
}
