// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-store — Markhor Store for Markhor (v0.0.8 ecosystem).
//!
//! Browse/search the machine's REAL apt catalogue (parsed from
//! `apt-cache dumpavail`), with installed state from dpkg. Install
//! and remove go through PackageKit on the system bus with the
//! interactive=true hint set before the mutating call (PackageKit
//! 1.x has no allow-interactive flag; the hint is what makes
//! polkit prompt). Dependency previews are read-only
//! `apt-get -s` simulations — never a PackageKit simulate, which
//! the apt backend ignores. When PackageKit or the system bus is
//! unavailable the app says so plainly instead of faking success.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

use markhor_appkit::{decode_key, edit_line, HitKind, HoverTracker, Hits, Key};
use markhor_theme::{LiveTheme, Metrics, Theme};

#[derive(Clone)]
struct Pkg {
    name: String,
    version: String,
    section: String,
    size: u64,
    desc: String,
}

/// v0.0.96: catalogue search shared by the --search CLI.
/// The CLI used to `.take(10)` name-only matches and report
/// the capped count as matches=, so every hit past the 10th
/// was unreachable from the CLI even though the GUI search
/// is uncapped. Now: every package whose name OR short
/// description contains the query (the GUI's match rule),
/// no cap, in catalogue order.
/// R134: Debian version comparison (dpkg verrevcmp):
/// epoch, then upstream, then revision; '~' sorts
/// before everything, letters before non-letters.
fn deb_verrevcmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let order = |c: Option<u8>| -> i32 {
        match c {
            None => 0,
            Some(b'~') => -1,
            Some(c) if c.is_ascii_digit() => 0,
            Some(c) if c.is_ascii_alphabetic() => c as i32,
            Some(c) => c as i32 + 256,
        }
    };
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() || j < b.len() {
        let mut first_diff = Equal;
        while (i < a.len() && !a[i].is_ascii_digit()) || (j < b.len() && !b[j].is_ascii_digit()) {
            let (oa, ob) = (order(a.get(i).copied()), order(b.get(j).copied()));
            if oa != ob { return oa.cmp(&ob); }
            i += 1; j += 1;
        }
        while i < a.len() && a[i] == b'0' { i += 1; }
        while j < b.len() && b[j] == b'0' { j += 1; }
        while i < a.len() && j < b.len() && a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            if first_diff == Equal { first_diff = a[i].cmp(&b[j]); }
            i += 1; j += 1;
        }
        if i < a.len() && a[i].is_ascii_digit() { return Greater; }
        if j < b.len() && b[j].is_ascii_digit() { return Less; }
        if first_diff != Equal { return first_diff; }
    }
    Equal
}

fn deb_version_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let split = |v: &str| {
        let (epoch, rest) = match v.split_once(':') {
            Some((e, r)) if e.bytes().all(|c| c.is_ascii_digit()) && !e.is_empty() =>
                (e.parse::<u64>().unwrap_or(0), r),
            _ => (0, v),
        };
        let (up, rev) = match rest.rsplit_once('-') {
            Some((u, r)) => (u, r),
            None => (rest, "0"),
        };
        (epoch, up.to_string(), rev.to_string())
    };
    let (ea, ua, ra) = split(a);
    let (eb, ub, rb) = split(b);
    ea.cmp(&eb)
        .then_with(|| deb_verrevcmp(&ua, &ub))
        .then_with(|| deb_verrevcmp(&ra, &rb))
        .then(Equal)
}

fn search_catalogue<'a>(catalogue: &'a [Pkg], query: &str) -> Vec<&'a Pkg> {
    let q = query.to_lowercase();
    catalogue.iter()
        .filter(|p| p.name.to_lowercase().contains(&q) || p.desc.to_lowercase().contains(&q))
        .collect()
}

/// Parse `apt-cache dumpavail` stanzas. Short fields
/// only: the long description of ~90k packages was
/// kept in RAM (up to 600 chars each) for a detail
/// page that shows one package — that one is fetched
/// on demand now (long_description).
struct CatalogueParser {
    pkgs: Vec<Pkg>,
    cur: Option<Pkg>,
}

impl CatalogueParser {
    fn new() -> Self {
        CatalogueParser { pkgs: Vec::with_capacity(1 << 16), cur: None }
    }
    fn flush(&mut self) {
        if let Some(p) = self.cur.take() {
            if !p.name.is_empty() {
                self.pkgs.push(p);
            }
        }
    }
    fn feed(&mut self, line: &str) {
        if line.is_empty() {
            self.flush();
            return;
        }
        if line.starts_with(' ') {
            return; // long-description continuation
        }
        let Some((k, v)) = line.split_once(':') else { return };
        let v = v.trim();
        match k {
            "Package" => {
                self.flush();
                self.cur = Some(Pkg {
                    name: if valid_package_name(v) { v.to_string() } else { String::new() },
                    version: String::new(), section: String::new(), size: 0, desc: String::new(),
                });
            }
            "Version" => if let Some(p) = &mut self.cur {
                if p.version.is_empty() { p.version = v.to_string(); }
            },
            "Section" => if let Some(p) = &mut self.cur { p.section = v.to_string(); },
            "Size" => if let Some(p) = &mut self.cur { p.size = v.parse().unwrap_or(0); },
            "Description" => if let Some(p) = &mut self.cur {
                if p.desc.is_empty() { p.desc = v.to_string(); }
            },
            _ => {}
        }
    }
    /// Byte-level feed for the dumpavail stream: only the
    /// five wanted fields pay UTF-8/allocation; the other
    /// ~1.5M lines (Depends, SHA256, continuations) are
    /// rejected on their first bytes. This is the cold-load
    /// hot path (101 MB / 2M lines here).
    fn feed_bytes(&mut self, line: &[u8]) {
        let line = match line.last() {
            Some(b'\n') => &line[..line.len() - 1],
            _ => line,
        };
        let line = match line.last() {
            Some(b'\r') => &line[..line.len() - 1],
            _ => line,
        };
        if line.is_empty() {
            self.flush();
            return;
        }
        let value = |prefix: &[u8]| -> Option<&[u8]> {
            line.strip_prefix(prefix).map(|v| {
                let v = v.strip_prefix(b" ").unwrap_or(v);
                let mut end = v.len();
                while end > 0 && (v[end - 1] == b' ' || v[end - 1] == b'\t') {
                    end -= 1;
                }
                &v[..end]
            })
        };
        match line[0] {
            b'P' => if let Some(v) = value(b"Package:") {
                self.flush();
                let name = String::from_utf8_lossy(v);
                self.cur = Some(Pkg {
                    name: if valid_package_name(&name) { name.into_owned() } else { String::new() },
                    version: String::new(), section: String::new(), size: 0, desc: String::new(),
                });
            },
            b'V' => if let (Some(v), Some(p)) = (value(b"Version:"), &mut self.cur) {
                if p.version.is_empty() { p.version = String::from_utf8_lossy(v).into_owned(); }
            },
            b'S' => {
                if let Some(v) = value(b"Section:") {
                    if let Some(p) = &mut self.cur {
                        p.section = String::from_utf8_lossy(v).into_owned();
                    }
                } else if let Some(v) = value(b"Size:") {
                    if let Some(p) = &mut self.cur {
                        p.size = v.iter().fold(0u64, |acc, b| {
                            if b.is_ascii_digit() { acc * 10 + (b - b'0') as u64 } else { acc }
                        });
                    }
                }
            }
            b'D' => if let (Some(v), Some(p)) = (value(b"Description:"), &mut self.cur) {
                if p.desc.is_empty() { p.desc = String::from_utf8_lossy(v).into_owned(); }
            },
            _ => {}
        }
    }
    fn finish(mut self) -> Vec<Pkg> {
        self.flush();
        // dumpavail repeats a package across archives/suites;
        // keep the NEWEST version (R134: keeping the first
        // showed an older suite's version/size/description).
        let mut best: std::collections::HashMap<String, usize> =
            std::collections::HashMap::with_capacity(self.pkgs.len());
        let mut deduped: Vec<Pkg> = Vec::with_capacity(self.pkgs.len());
        for p in self.pkgs {
            match best.get(&p.name) {
                Some(&i) => {
                    if deb_version_cmp(&p.version, &deduped[i].version) == std::cmp::Ordering::Greater {
                        deduped[i] = p;
                    }
                }
                None => {
                    best.insert(p.name.clone(), deduped.len());
                    deduped.push(p);
                }
            }
        }
        deduped.sort_by(|a, b| a.name.cmp(&b.name));
        deduped
    }
}

#[cfg(test)]
fn parse_catalogue(lines: impl Iterator<Item = String>) -> Vec<Pkg> {
    let mut parser = CatalogueParser::new();
    for line in lines {
        parser.feed(line.trim_end_matches(['\n', '\r']));
    }
    parser.finish()
}

/// Stream-parse dumpavail reusing one line buffer. The old
/// `BufReader::lines()` allocated a String for every one of
/// the ~2M lines (long descriptions included) — a large
/// slice of the cold-load seconds on a debug/weak CPU.
fn parse_catalogue_stream<R: std::io::BufRead>(mut reader: R) -> Vec<Pkg> {
    let mut parser = CatalogueParser::new();
    let mut buf: Vec<u8> = Vec::with_capacity(512);
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                // Continuation lines are the bulk of the
                // bytes; skip them without any further work.
                if buf.first() == Some(&b' ') {
                    continue;
                }
                parser.feed_bytes(&buf);
            }
        }
    }
    parser.finish()
}

/// Phase 4 app-page Information (§6.1 Store): maintainer,
/// homepage, installed size and dependency count from the
/// same apt-cache stanza — real metadata, never invented.
/// Pure for tests.
fn package_info(stanza: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let get = |key: &str| -> Option<String> {
        stanza.lines().find_map(|l| {
            l.strip_prefix(key)
                .and_then(|r| r.strip_prefix(':'))
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        })
    };
    if let Some(v) = get("Maintainer") {
        out.push(("Maintainer".into(), v));
    }
    if let Some(v) = get("Homepage") {
        out.push(("Homepage".into(), v));
    }
    if let Some(v) = get("Installed-Size") {
        if let Ok(kb) = v.parse::<u64>() {
            out.push(("Installed size".into(), fmt_download(kb.saturating_mul(1024))));
        }
    }
    if let Some(v) = get("Depends") {
        let n = v.split(',').filter(|d| !d.trim().is_empty()).count();
        out.push(("Dependencies".into(), format!("{}", n)));
    }
    out.push((
        "Source".into(),
        "Signed apt repositories (signatures verified by apt/PackageKit)".into(),
    ));
    out
}

/// One package's long description + Information rows, on
/// demand. apt-cache is bounded at 5 s (§5.3).
fn long_description(name: &str) -> (String, Vec<(String, String)>) {
    if !valid_package_name(name) {
        return (String::new(), Vec::new());
    }
    let mut child = match std::process::Command::new("apt-cache")
        .args(["show", "--", name])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return (String::new(), Vec::new()),
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let out = loop {
        match child.try_wait() {
            Ok(Some(_)) => break child.wait_with_output().ok(),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let Some(o) = out else { return (String::new(), Vec::new()) };
    let info = package_info(&String::from_utf8_lossy(&o.stdout));
    let mut desc = String::new();
    let mut in_desc = false;
    for line in String::from_utf8_lossy(&o.stdout).lines() {
        if line.starts_with("Description:") || line.starts_with("Description-en:") {
            if in_desc { break; }
            in_desc = true;
            continue;
        }
        if in_desc {
            if let Some(rest) = line.strip_prefix(' ') {
                let rest = rest.trim();
                if rest != "." && desc.len() < 1200 {
                    if !desc.is_empty() { desc.push(' '); }
                    desc.push_str(rest);
                }
            } else {
                break;
            }
        }
    }
    (desc, info)
}

/// Stamp of everything dumpavail reads: every apt list
/// file plus dpkg's status/available (name, size,
/// mtime). `apt update` or an install changes it, so
/// the disk cache can never serve a stale catalogue.
fn catalogue_stamp() -> String {
    let mut h: u64 = 1469598103934665603;
    let mix = |h: &mut u64, bytes: &[u8]| {
        for b in bytes {
            *h ^= *b as u64;
            *h = h.wrapping_mul(1099511628211);
        }
    };
    let mut paths: Vec<PathBuf> = std::fs::read_dir("/var/lib/apt/lists")
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    paths.sort();
    paths.push(PathBuf::from("/var/lib/dpkg/status"));
    paths.push(PathBuf::from("/var/lib/dpkg/available"));
    for p in paths {
        mix(&mut h, p.to_string_lossy().as_bytes());
        if let Ok(md) = std::fs::metadata(&p) {
            mix(&mut h, &md.len().to_le_bytes());
            if let Ok(t) = md.modified() {
                if let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) {
                    mix(&mut h, &d.as_nanos().to_le_bytes());
                }
            }
        }
    }
    format!("{h:016x}")
}

fn catalogue_cache_path() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from).filter(|p| p.is_absolute())
        .unwrap_or_else(|| markhor_core::home_dir().join(".cache"));
    base.join("markhor").join("store-catalogue.tsv")
}

fn catalogue_to_tsv(pkgs: &[Pkg], stamp: &str) -> String {
    let mut out = format!("markhor-store-catalogue\t1\t{stamp}\n");
    for p in pkgs {
        fn clean<'a>(v: &'a str) -> std::borrow::Cow<'a, str> {
            if v.contains(['\t', '\n', '\r']) {
                std::borrow::Cow::Owned(v.replace(['\t', '\n', '\r'], " "))
            } else {
                std::borrow::Cow::Borrowed(v)
            }
        }
        use std::fmt::Write as _;
        let _ = write!(out, "{}\t{}\t{}\t{}\t{}\n",
            clean(&p.name), clean(&p.version), clean(&p.section),
            p.size, clean(&p.desc));
    }
    out
}

fn catalogue_rows<'a>(lines: impl Iterator<Item = &'a str>) -> Option<Vec<Pkg>> {
    let pkgs: Vec<Pkg> = lines.filter_map(|l| {
        let mut f = l.split('\t');
        Some(Pkg {
            name: f.next()?.to_string(),
            version: f.next()?.to_string(),
            section: f.next()?.to_string(),
            size: f.next()?.parse().unwrap_or(0),
            desc: f.next().unwrap_or_default().to_string(),
        })
    }).filter(|p| valid_package_name(&p.name)).collect();
    (!pkgs.is_empty()).then_some(pkgs)
}

fn catalogue_from_tsv(text: &str, stamp: &str) -> Option<Vec<Pkg>> {
    let mut lines = text.lines();
    if lines.next()? != format!("markhor-store-catalogue\t1\t{stamp}") {
        return None;
    }
    catalogue_rows(lines)
}

/// The on-disk cache whatever its stamp: shown
/// provisionally (labelled refreshing) while a fresh
/// catalogue loads, so a stamp change (`apt update`, an
/// install) never sends the user back to a skeleton.
fn catalogue_from_tsv_any(text: &str) -> Option<Vec<Pkg>> {
    let mut lines = text.lines();
    if !lines.next()?.starts_with("markhor-store-catalogue\t1\t") {
        return None;
    }
    catalogue_rows(lines)
}

fn cached_catalogue_any() -> Option<Vec<Pkg>> {
    let text = std::fs::read_to_string(catalogue_cache_path()).ok()?;
    catalogue_from_tsv_any(&text)
}

/// Run a command capturing stdout with a hard deadline:
/// a hung apt-cache/dpkg-query must surface as an error,
/// never as a catalogue that loads forever (2027-01-02
/// sweep: skeleton still up at 3 s with no way out).
fn run_bounded(program: &str, args: &[&str], secs: u64) -> Result<Vec<u8>, String> {
    let mut child = std::process::Command::new(program)
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("{program} could not start: {e}"))?;
    let mut stdout = child.stdout.take()
        .ok_or_else(|| format!("{program}: no stdout pipe"))?;
    let reader = std::thread::spawn(move || {
        use std::io::Read as _;
        let mut buf = Vec::new();
        let _ = stdout.read_to_end(&mut buf);
        buf
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let out = reader.join().unwrap_or_default();
                return if status.success() {
                    Ok(out)
                } else {
                    Err(format!("{program} failed ({status})"))
                };
            }
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program} timed out after {secs} s"));
            }
        }
    }
}

/// Cold catalogue load, bounded and honest about failure.
/// Ok((packages, from_cache)).
fn load_catalogue_result() -> Result<(Vec<Pkg>, bool), String> {
    // 2026-12-19 low-spec launch: dumpavail is ~97 MB
    // here and was read whole, lossy-copied and parsed
    // with long descriptions on every open. Now a
    // stamp-checked disk cache, and the cold path
    // streams the pipe line by line.
    let stamp = catalogue_stamp();
    let cache = catalogue_cache_path();
    if let Ok(text) = std::fs::read_to_string(&cache) {
        if let Some(pkgs) = catalogue_from_tsv(&text, &stamp) {
            println!("STORE_CATALOGUE_CACHE hit packages={}", pkgs.len());
            return Ok((pkgs, true));
        }
    }
    let mut child = std::process::Command::new("apt-cache")
        .arg("dumpavail")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("apt-cache could not start: {e}"))?;
    let stdout = child.stdout.take()
        .ok_or_else(|| "apt-cache: no stdout pipe".to_string())?;
    // Parse on a reader thread so the deadline below can
    // kill a hung apt-cache instead of blocking on its pipe.
    let reader = std::thread::spawn(move || {
        parse_catalogue_stream(std::io::BufReader::with_capacity(1 << 18, stdout))
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(25);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("apt-cache timed out after 25 s reading the package lists".into());
            }
        }
    };
    let pkgs = reader.join().unwrap_or_default();
    if !status.success() {
        return Err(format!("apt-cache failed ({status}) reading the package lists"));
    }
    if pkgs.is_empty() {
        return Err("apt-cache returned no packages — the package lists on this machine look empty".into());
    }
    if let Some(dir) = cache.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = cache.with_extension("tsv.tmp");
    if std::fs::write(&tmp, catalogue_to_tsv(&pkgs, &stamp)).is_ok() {
        let _ = std::fs::rename(&tmp, &cache);
    }
    println!("STORE_CATALOGUE_CACHE cold packages={}", pkgs.len());
    Ok((pkgs, false))
}


fn installed_set() -> HashSet<String> {
    // v0.0.16: filter on dpkg status — without it a package in
    // unpack/config-files state counted as installed, which the
    // busy-poll below would surface as a premature row flip.
    let out = run_bounded("dpkg-query", &["-W", "-f=${Package} ${db:Status-Status}\n"], 5);
    match out {
        Ok(bytes) => String::from_utf8_lossy(&bytes)
            .lines()
            .filter_map(|l| {
                let (name, status) = l.rsplit_once(' ')?;
                (status == "installed").then(|| name.to_string())
            })
            .collect(),
        Err(_) => HashSet::new(),
    }
}


/// Packages the Store must never remove: Markhor itself (every
/// Markhor app shares this one package, so "Remove Calculator"
/// would have removed the whole desktop — audit S13-058/059)
/// and the base system a session cannot run without.
/// Sidebar grows with text size (font20 'Desktop & ...').
fn store_sw(m: &markhor_theme::Metrics) -> i32 {
    m.store_sidebar_width.max((m.font_size * 13.0) as i32)
}
fn protected_package(name: &str) -> bool {
    matches!(name, "markhor" | "markhor-os" | "dpkg" | "apt" | "libc6"
        | "systemd" | "init" | "bash" | "coreutils" | "xserver-xorg"
        | "xserver-xorg-core" | "dbus" | "polkitd" | "packagekit"
        | "lightdm" | "linux-image-generic")
        || name.starts_with("linux-image-")
}

/// Debian package name shape (policy: lowercase letters,
/// digits, + - . , starting alphanumeric). Everything that
/// reaches apt/PackageKit must match — a name from the CLI,
/// a poisoned catalogue cache, or an apt-list parse must
/// never become an apt option (`-oDPkg::Pre-Invoke=...`).
fn valid_package_name(name: &str) -> bool {
    let base = name.split(':').next().unwrap_or(name);
    !base.is_empty()
        && base.len() <= 128
        && base.chars().next().map(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).unwrap_or(false)
        && base.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "+-.".contains(c))
        && name.split(':').count() <= 2
        && name
            .split(':')
            .nth(1)
            .map(|a| !a.is_empty() && a.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
            .unwrap_or(true)
}

/// Protected packages a simulation would REMOVE (the named
/// package check alone missed cascades: removing a library
/// could take markhor/systemd with it, confirmed in a
/// 7-line-truncated sheet).
fn protected_removals(sim: &str) -> Vec<String> {
    sim.lines()
        .filter_map(|l| l.strip_prefix("Remv "))
        .filter_map(|rest| rest.split_whitespace().next())
        .filter(|n| protected_package(n))
        .map(|n| n.to_string())
        .collect()
}

fn fmt_download(bytes: u64) -> String {
    // R252: shared fmt_storage_bytes; Store alone used
    // 0/1/2 decimals by unit.
    if bytes == 0 { "size not in catalogue".into() }
    else { format!("{} download", markhor_core::names::fmt_storage_bytes(bytes)) }
}

/// Curated category for a raw apt section ("universe/net",
/// "multiverse/games", …): 142 raw sections become a short
/// human list; the raw section stays on the detail page.
fn section_group(section: &str) -> &'static str {
    let base = section.rsplit('/').next().unwrap_or(section);
    match base {
        "gnome" | "kde" | "xfce" | "x11" | "graphics" | "fonts" => "Desktop & Graphics",
        "games" => "Games",
        "net" | "web" | "mail" | "news" | "comm" => "Internet & Network",
        "sound" | "video" => "Audio & Video",
        "editors" | "text" | "tex" | "doc" => "Office & Text",
        "devel" | "libdevel" | "debug" | "python" | "perl" | "ruby" | "java"
        | "javascript" | "haskell" | "lisp" | "ocaml" | "rust" | "golang"
        | "php" | "cli-mono" | "gnu-r" | "introspection" => "Development",
        "science" | "math" | "electronics" | "education" | "hamradio" => "Science & Education",
        "database" => "Databases",
        "admin" | "utils" | "shells" | "misc" | "otherosfs" | "embedded"
        | "kernel" | "base" | "metapackages" | "tasks" | "virtual" => "System & Utilities",
        "libs" | "oldlibs" => "Libraries",
        "localization" => "Languages",
        _ => "Other",
    }
}
const CATEGORY_ORDER: [&str; 12] = ["Desktop & Graphics", "Internet & Network",
    "Audio & Video", "Games", "Office & Text", "Science & Education",
    "Development", "Databases", "System & Utilities", "Libraries",
    "Languages", "Other"];

/// Two-line row text geometry from the real line heights,
/// centred in the row (fixed +3/+25 overlapped at font 20).
fn row_lines(m: &markhor_theme::Metrics, row_h: i32) -> (f64, f64, f64, f64) {
    let h1 = markhor_render::line_height(m, m.font_size).max(16.0);
    let h2 = markhor_render::line_height(m, m.small_font_size).max(14.0);
    let top = ((row_h as f64 - 6.0 - h1 - h2) / 2.0).max(0.0);
    (top, h1, top + h1, h2)
}

#[derive(Clone)]
enum PendingAction { Remove(String), Install(String), UpdateAll(Vec<String>) }
#[derive(Clone)]
struct ConfirmSheet {
    title: String,
    lines: Vec<String>,
    confirm_label: String,
    destructive: bool,
    pending: PendingAction,
}

fn simulate(action: &str, pkg: &str) -> Result<String, String> {
    if !valid_package_name(pkg) {
        return Err(format!("not a valid package name: {}", pkg));
    }
    if action != "install" && action != "remove" {
        return Err(format!("unknown simulation action: {}", action));
    }
    // Bounded: this runs on the UI thread (preview/remove
    // confirm); a wedged apt froze the Store window.
    let mut child = std::process::Command::new("apt-get")
        .args(["-s", action, "--", pkg])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("apt-get simulation failed: {}", e))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    let out = loop {
        match child.try_wait() {
            Ok(Some(_)) => break child.wait_with_output().ok(),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("apt simulation timed out after 15 s".into());
            }
        }
    };
    match out {
        Some(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).to_string()),
        // Nonexistent/broken package: apt's own error, never
        // "0 changes" success (audit S13-063).
        Some(o) => {
            let err = String::from_utf8_lossy(&o.stderr).to_string();
            let lines: Vec<&str> = err.lines()
                .filter(|l| l.starts_with("E:") || l.contains("Unable") || l.contains("not found"))
                .collect();
            Err(if lines.is_empty() {
                format!("apt simulation failed ({})", o.status)
            } else { lines.join(" ") })
        }
        None => Err("apt simulation produced no output".into()),
    }
}

/// v0.0.101: every Inst/Remv change line from an
/// `apt-get -s` simulation, uncapped. The GUI Preview
/// action used to `.take(4)` these and join them into
/// the one-line status, so a package with more than
/// four dependencies previewed incompletely with no
/// count of the rest; the --preview CLI printed only
/// a count of Inst lines. Now both surfaces list
/// every change (the GUI in a scrolling sheet).
fn preview_changes(sim: &str) -> Vec<String> {
    sim.lines()
        .filter(|l| l.starts_with("Inst ") || l.starts_with("Remv "))
        .map(|l| l.to_string())
        .collect()
}

// --- PackageKit ---------------------------------------------------------------

enum PkMsg {
    Progress(String),
    ProgressPct(u32),
    Done(String),
    Failed(String),
    /// Item I4: the upgradable list (name, old, new, pkg-id)
    /// plus the source it honestly came from.
    UpdatesList(Vec<Update>, String),
}

#[derive(Clone)]
struct Update {
    name: String,
    old: String,
    new: String,
    id: String,
}

/// One installed GUI application for the Installed tab
/// (item I4): the .desktop entry joined with its owning dpkg
/// package's version and installed size.
#[derive(Clone)]
struct InstalledApp {
    name: String,
    icon: String,
    #[allow(dead_code)] // carried data, read by tests/debug paths
    exec: Vec<String>,
    /// Full entry for launches (item N3: launch_entry honours
    /// Terminal=/TryExec=/field codes and reports failures).
    entry: markhor_core::apps::AppEntry,
    pkg: String,
    version: String,
    size_kb: u64,
    local: bool, // no owning package (per-user .desktop)
}

fn dpkg_versions() -> std::collections::HashMap<String, (String, u64)> {
    let mut out = std::collections::HashMap::new();
    if let Ok(bytes) = run_bounded("dpkg-query", &["-W", "-f=${Package} ${Version} ${Installed-Size}\n"], 5) {
        for line in String::from_utf8_lossy(&bytes).lines() {
            let mut parts = line.splitn(3, ' ');
            if let (Some(p), Some(v), Some(s)) = (parts.next(), parts.next(), parts.next()) {
                out.insert(p.to_string(), (v.to_string(), s.parse().unwrap_or(0)));
            }
        }
    }
    out
}

/// The Installed tab's data: every scanned GUI app whose
/// .desktop file is owned by an installed dpkg package (one
/// batched dpkg-query -S call), plus Markhor's own per-user apps
/// (labelled as local installs — they belong to the markhor
/// package on a real install and resolve there).
fn load_installed_apps() -> Vec<InstalledApp> {
    let apps = markhor_core::apps::scan();
    let versions = dpkg_versions();
    let dirs = markhor_core::apps::application_dirs();
    let mut paths: Vec<String> = Vec::new();
    for a in &apps {
        for d in &dirs {
            let p = d.join(format!("{}.desktop", a.id)).to_string_lossy().to_string();
            if std::path::Path::new(&p).exists() {
                paths.push(p);
                break;
            }
        }
    }
    let mut owner: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    if !paths.is_empty() {
        let mut argv: Vec<&str> = vec!["-S"];
        argv.extend(paths.iter().map(|p| p.as_str()));
        if let Ok(bytes) = run_bounded("dpkg-query", &argv, 5) {
            for line in String::from_utf8_lossy(&bytes).lines() {
                if let Some((pkg, path)) = line.split_once(": ") {
                    owner.insert(path.trim().to_string(), pkg.trim().to_string());
                }
            }
        }
    }
    let mut out = Vec::new();
    for a in apps {
        let mut found: Option<InstalledApp> = None;
        for d in &dirs {
            let p = d.join(format!("{}.desktop", a.id)).to_string_lossy().to_string();
            if let Some(pkg) = owner.get(&p) {
                let (version, size_kb) = versions.get(pkg).cloned().unwrap_or_default();
                found = Some(InstalledApp {
                    name: a.name.clone(),
                    icon: a.icon.clone(),
                    exec: a.exec.clone(),
                    entry: a.clone(),
                    pkg: pkg.clone(),
                    version,
                    size_kb,
                    local: false,
                });
                break;
            }
        }
        if let Some(f) = found {
            out.push(f);
        } else if a.id.starts_with("markhor-") {
            // Per-user seeded Markhor apps (dev sessions): they are
            // part of the markhor package on a real install.
            out.push(InstalledApp {
                name: a.name.clone(),
                icon: a.icon.clone(),
                exec: a.exec.clone(),
                entry: a.clone(),
                pkg: "markhor".into(),
                version: markhor_core::version().into(),
                size_kb: 0,
                local: true,
            });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Forward a blocking zbus signal iterator onto a
/// channel so every wait can carry a real deadline.
/// Round-3 audit: the old loops checked elapsed time
/// only when a signal arrived, so a silent PackageKit
/// (hung backend, no Finished) hung the worker — and
/// the Store's busy state — forever, despite the
/// documented 600 s deadline.
fn pk_signal_channel(
    signals: impl Iterator<Item = zbus::Message> + Send + 'static,
) -> Receiver<zbus::Message> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for msg in signals {
            if tx.send(msg).is_err() { break; }
        }
    });
    rx
}

/// Next signal before `deadline`, or an honest timeout
/// error naming the operation.
fn pk_next(
    rx: &Receiver<zbus::Message>,
    deadline: std::time::Instant,
    what: &str,
) -> Result<Option<zbus::Message>, String> {
    let left = deadline.saturating_duration_since(
        std::time::Instant::now());
    if left.is_zero() {
        return Err(format!("PackageKit {} timed out", what));
    }
    match rx.recv_timeout(left) {
        Ok(msg) => Ok(Some(msg)),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) =>
            Err(format!("PackageKit {} timed out", what)),
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) =>
            Ok(None),
    }
}

fn pk_deadline(secs: u64) -> std::time::Instant {
    std::time::Instant::now() + std::time::Duration::from_secs(secs)
}

/// PackageKit updates worker (item I4): RefreshCache, then
/// GetUpdates collecting Package signals; falls back to
/// `apt list --upgradable` when PackageKit is unreachable,
/// and says which source produced the list.
fn pk_updates_thread(tx: Sender<PkMsg>) {
    let run_pk = || -> Result<Vec<Update>, String> {
        let conn = zbus::blocking::Connection::system().map_err(|e| format!("no system bus: {}", e))?;
        let new_tid = |conn: &zbus::blocking::Connection| -> Result<zbus::zvariant::OwnedObjectPath, String> {
            let pk = zbus::blocking::Proxy::new(conn, "org.freedesktop.PackageKit", "/org/freedesktop/PackageKit", "org.freedesktop.PackageKit")
                .map_err(|e| e.to_string())?;
            pk.call("CreateTransaction", &()).map_err(|e| format!("PackageKit CreateTransaction: {}", e))
        };
        // RefreshCache (its own transaction).
        {
            let tid = new_tid(&conn)?;
            let proxy = zbus::blocking::Proxy::new(&conn, "org.freedesktop.PackageKit", tid.as_str(), "org.freedesktop.PackageKit.Transaction")
                .map_err(|e| e.to_string())?;
            let signals = proxy.receive_all_signals().map_err(|e| e.to_string())?;
            let rx = pk_signal_channel(signals);
            proxy.call::<_, _, ()>("RefreshCache", &(false)).map_err(|e| format!("PackageKit RefreshCache: {}", e))?;
            let deadline = pk_deadline(180);
            loop {
                let Some(msg) = pk_next(&rx, deadline, "refresh")? else {
                    return Err("PackageKit signal stream closed during refresh".into());
                };
                let member = msg.header().member().map(|m| m.as_str().to_string());
                match member.as_deref() {
                    Some("Finished") => break,
                    Some("ErrorCode") => {
                        let body = msg.body();
                        if let Ok((code, details)) = body.deserialize::<(u32, String)>() {
                            return Err(format!("PackageKit refresh error {}: {}", code, details));
                        }
                    }
                    _ => {}
                }
            }
        }
        // GetUpdates.
        let tid = new_tid(&conn)?;
        let proxy = zbus::blocking::Proxy::new(&conn, "org.freedesktop.PackageKit", tid.as_str(), "org.freedesktop.PackageKit.Transaction")
            .map_err(|e| e.to_string())?;
        let signals = proxy.receive_all_signals().map_err(|e| e.to_string())?;
        let rx = pk_signal_channel(signals);
        proxy.call::<_, _, ()>("GetUpdates", &(0u64)).map_err(|e| format!("PackageKit GetUpdates: {}", e))?;
        let versions = dpkg_versions();
        let mut out = Vec::new();
        let deadline = pk_deadline(180);
        loop {
            let Some(msg) = pk_next(&rx, deadline, "GetUpdates")? else {
                return Err("PackageKit signal stream closed during GetUpdates".into());
            };
            let member = msg.header().member().map(|m| m.as_str().to_string());
            match member.as_deref() {
                Some("Package") => {
                    let body = msg.body();
                    if let Ok((_info, id, _summary)) = body.deserialize::<(u32, String, String)>() {
                        // package-id = name;version;arch;repo
                        let mut parts = id.split(';');
                        if let (Some(name), Some(newv)) = (parts.next(), parts.next()) {
                            let old = versions.get(name).map(|(v, _)| v.clone()).unwrap_or_default();
                            out.push(Update { name: name.to_string(), old, new: newv.to_string(), id: id.clone() });
                        }
                    }
                }
                Some("Finished") => break,
                Some("ErrorCode") => {
                    let body = msg.body();
                    if let Ok((code, details)) = body.deserialize::<(u32, String)>() {
                        return Err(format!("PackageKit GetUpdates error {}: {}", code, details));
                    }
                }
                _ => {}
            }
        }
        Ok(out)
    };
    match run_pk() {
        Ok(list) => {
            let _ = tx.send(PkMsg::UpdatesList(list, "PackageKit".into()));
        }
        Err(pk_err) => {
            // Honest fallback: apt's own upgradable listing.
            let mut list = Vec::new();
            if let Ok(o) = std::process::Command::new("apt").args(["list", "--upgradable"]).output() {
                for line in String::from_utf8_lossy(&o.stdout).lines().skip(1) {
                    // name/repo new-version arch [upgradable from: old]
                    let mut parts = line.split_whitespace();
                    if let (Some(name_repo), Some(newv)) = (parts.next(), parts.next()) {
                        let name = name_repo.split('/').next().unwrap_or(name_repo).to_string();
                        if !valid_package_name(&name) {
                            continue;
                        }
                        let old = line
                            .split("[upgradable from: ")
                            .nth(1)
                            .map(|s| s.trim_end_matches(']').trim().to_string())
                            .unwrap_or_default();
                        list.push(Update { name, old, new: newv.to_string(), id: String::new() });
                    }
                }
            }
            let _ = tx.send(PkMsg::UpdatesList(list, format!("apt list (PackageKit failed: {})", pk_err)));
        }
    }
}

/// UpdatePackages worker (item I4): same hint + single-stream
/// discipline as install/remove. With no stored package-ids
/// (apt-fallback list) it resolves each name first.
fn pk_update_thread(names: Vec<String>, ids: Vec<String>, tx: Sender<PkMsg>) {
    let progress_tx = tx.clone();
    let run = move || -> Result<String, String> {
        if names.iter().any(|n| !valid_package_name(n)) {
            return Err("update list contains an invalid package name".into());
        }
        let conn = zbus::blocking::Connection::system().map_err(|e| format!("no system bus: {}", e))?;
        let mut use_ids = ids.into_iter().filter(|i| !i.is_empty()).collect::<Vec<_>>();
        if use_ids.is_empty() {
            for n in &names {
                use_ids.push(pk_resolve(&conn, n)?);
            }
        }
        let tid: zbus::zvariant::OwnedObjectPath = {
            let pk = zbus::blocking::Proxy::new(&conn, "org.freedesktop.PackageKit", "/org/freedesktop/PackageKit", "org.freedesktop.PackageKit")
                .map_err(|e| e.to_string())?;
            pk.call("CreateTransaction", &()).map_err(|e| format!("PackageKit CreateTransaction: {}", e))?
        };
        let proxy = zbus::blocking::Proxy::new(&conn, "org.freedesktop.PackageKit", tid.as_str(), "org.freedesktop.PackageKit.Transaction")
            .map_err(|e| e.to_string())?;
        let _: Result<(), zbus::Error> = proxy.call("SetHints", &(vec!["interactive=true"]));
        *pk_cancel_slot().lock().unwrap() = Some(tid.to_string());
        let signals = proxy.receive_all_signals().map_err(|e| e.to_string())?;
        let rx = pk_signal_channel(signals);
        proxy
            .call::<_, _, ()>("UpdatePackages", &(0u64, use_ids))
            .map_err(|e| format!("PackageKit UpdatePackages: {}", e))?;
        let _ = progress_tx.send(PkMsg::Progress(format!("Updating {} package(s)…", names.len())));
        let deadline = pk_deadline(600);
        loop {
            let Some(msg) = pk_next(&rx, deadline, "update")? else {
                return Err("PackageKit signal stream closed before Finished".into());
            };
            let member = msg.header().member().map(|m| m.as_str().to_string());
            match member.as_deref() {
                Some("Finished") => {
                    let body = msg.body();
                    let (exit, _): (u32, u32) = body.deserialize().map_err(|e| e.to_string())?;
                    if exit == 1 {
                        return Ok(format!("Updated {}", names.join(", ")));
                    }
                    return Err(format!("PackageKit transaction exited with code {}", exit));
                }
                Some("ErrorCode") => {
                    let body = msg.body();
                    if let Ok((code, details)) = body.deserialize::<(u32, String)>() {
                        return Err(format!("PackageKit error {}: {}", code, details));
                    }
                }
                Some("ItemProgress") => {
                    let body = msg.body();
                    if let Ok((_id, _status, pct)) = body.deserialize::<(String, u32, u32)>() {
                        if pct <= 100 { let _ = progress_tx.send(PkMsg::ProgressPct(pct)); }
                    }
                }
                _ => {}
            }
        }
    };
    match run() {
        Ok(msg) => {
            let _ = tx.send(PkMsg::Done(msg));
        }
        Err(e) => {
            let _ = tx.send(PkMsg::Failed(e));
        }
    }
}

/// Resolve a package name to its PackageKit package-id via the
/// Resolve method (collecting the Package signal).
fn pk_resolve(conn: &zbus::blocking::Connection, name: &str) -> Result<String, String> {
    if !valid_package_name(name) {
        return Err(format!("not a valid package name: {}", name));
    }
    let tid: zbus::zvariant::OwnedObjectPath = {
        let pk = zbus::blocking::Proxy::new(conn, "org.freedesktop.PackageKit", "/org/freedesktop/PackageKit", "org.freedesktop.PackageKit")
            .map_err(|e| e.to_string())?;
        pk.call("CreateTransaction", &()).map_err(|e| format!("PackageKit CreateTransaction: {}", e))?
    };
    let tx = zbus::blocking::Proxy::new(conn, "org.freedesktop.PackageKit", tid.as_str(), "org.freedesktop.PackageKit.Transaction")
        .map_err(|e| e.to_string())?;
    let signals = tx.receive_all_signals().map_err(|e| e.to_string())?;
    let rx = pk_signal_channel(signals);
    tx.call::<_, _, ()>("Resolve", &(1u64, vec![name])).map_err(|e| format!("PackageKit Resolve: {}", e))?;
    // Collect every Package signal until Finished and prefer
    // an exact name match (multi-arch/virtual provides can
    // emit other packages first; taking the first signal
    // could install/remove the wrong one). Bounded.
    let deadline = pk_deadline(30);
    let mut candidates: Vec<(u32, String)> = Vec::new();
    loop {
        let Some(msg) = pk_next(&rx, deadline, "Resolve")? else {
            break;
        };
        let member = msg.header().member().map(|m| m.as_str().to_string());
        match member.as_deref() {
            Some("Package") => {
                let body = msg.body();
                if let Ok((info, pkg_id, _)) = body.deserialize::<(u32, String, String)>() {
                    candidates.push((info, pkg_id));
                }
            }
            Some("Finished") => break,
            Some("ErrorCode") => {
                let body = msg.body();
                if let Ok((code, details)) = body.deserialize::<(u32, String)>() {
                    return Err(format!("PackageKit Resolve error {}: {}", code, details));
                }
            }
            _ => {}
        }
    }
    let exact = candidates
        .iter()
        .find(|(_, id)| id.split(';').next() == Some(name));
    // PkInfoEnum: 1 = installed, 2 = available. Prefer
    // installed (remove/update), else available, else first.
    let chosen = exact
        .or_else(|| candidates.iter().find(|(info, _)| *info == 1))
        .or_else(|| candidates.iter().find(|(info, _)| *info == 2))
        .or_else(|| candidates.first());
    chosen
        .map(|(_, id)| id.clone())
        .ok_or_else(|| "PackageKit Resolve returned no package".to_string())
}

/// Live transaction path for Cancel (set by worker threads).
fn pk_cancel_slot() -> &'static std::sync::Mutex<Option<String>> {
    static SLOT: std::sync::OnceLock<std::sync::Mutex<Option<String>>> = std::sync::OnceLock::new();
    SLOT.get_or_init(|| std::sync::Mutex::new(None))
}
fn pk_cancel_current() {
    let tid = pk_cancel_slot().lock().unwrap().clone();
    if let Some(tid) = tid {
        std::thread::spawn(move || {
            if let Ok(conn) = zbus::blocking::Connection::system() {
                if let Ok(proxy) = zbus::blocking::Proxy::new(&conn, "org.freedesktop.PackageKit", tid.as_str(), "org.freedesktop.PackageKit.Transaction") {
                    let _: Result<(), zbus::Error> = proxy.call("Cancel", &());
                    println!("STORE_PK_CANCEL_SENT");
                }
            }
        });
    }
}
fn pk_transact(action: &str, name: String, tx: Sender<PkMsg>) {
    let progress_tx = tx.clone();
    let run = move || -> Result<String, String> {
        if !valid_package_name(&name) {
            return Err(format!("not a valid package name: {}", name));
        }
        if action == "remove" && protected_package(&name) {
            return Err(format!("{} is a protected system package", name));
        }
        let conn = zbus::blocking::Connection::system().map_err(|e| format!("no system bus: {}", e))?;
        let pkg_id = pk_resolve(&conn, &name)?;
        let tid: zbus::zvariant::OwnedObjectPath = {
            let pk = zbus::blocking::Proxy::new(&conn, "org.freedesktop.PackageKit", "/org/freedesktop/PackageKit", "org.freedesktop.PackageKit")
                .map_err(|e| e.to_string())?;
            pk.call("CreateTransaction", &()).map_err(|e| format!("PackageKit CreateTransaction: {}", e))?
        };
        let proxy = zbus::blocking::Proxy::new(&conn, "org.freedesktop.PackageKit", tid.as_str(), "org.freedesktop.PackageKit.Transaction")
            .map_err(|e| e.to_string())?;
        // Interactive hint BEFORE the mutating call (polkit prompt).
        let _: Result<(), zbus::Error> = proxy.call("SetHints", &(vec!["interactive=true"]));
        *pk_cancel_slot().lock().unwrap() = Some(tid.to_string());
        // ONE stream for ALL of the transaction's signals: two
        // per-member streams race on the shared connection and
        // swallow each other's messages (see the wait loop note).
        let signals = proxy.receive_all_signals().map_err(|e| e.to_string())?;
        let rx = pk_signal_channel(signals);
        let ids = vec![pkg_id];
        match action {
            "install" => proxy
                .call::<_, _, ()>("InstallPackages", &(0u64, ids))
                .map_err(|e| format!("PackageKit InstallPackages: {}", e))?,
            _ => proxy
                .call::<_, _, ()>("RemovePackages", &(0u64, ids, true, false))
                .map_err(|e| format!("PackageKit RemovePackages: {}", e))?,
        }
        let _ = progress_tx.send(PkMsg::Progress(format!("{} {}: transaction running…", action, name)));
        // Wait for the transaction's Finished / ErrorCode on the
        // single all-signals stream, matching by member name.
        // v0.0.9 fix (VPS-proven): the original loop polled two
        // per-member zbus streams with blocking next() calls — the
        // ErrorCode poll blocked forever on success, and parallel
        // streams swallow each other's messages — so the UI sat at
        // "transaction running…" after dpkg had already committed
        // the install. Liveness deadline: 600 s without completion
        // (progress signals keep arriving during healthy runs).
        let started = std::time::Instant::now();
        let deadline = pk_deadline(600);
        loop {
            let Some(msg) = pk_next(&rx, deadline, "transaction")? else {
                return Err("PackageKit signal stream closed before Finished".into());
            };
            let member = msg.header().member().map(|m| m.as_str().to_string());
            match member.as_deref() {
                Some("Finished") => {
                    let body = msg.body();
                    // PackageKit Finished = (exit u32, runtime u32).
                    let (exit, _): (u32, u32) = body.deserialize().map_err(|e| e.to_string())?;
                    // v0.0.16: timestamp the Finished receipt so a
                    // slow row refresh can be attributed (backend
                    // latency vs UI reload) from the log alone.
                    println!(
                        "STORE_PK_FINISHED action={} pkg={} exit={} elapsed_ms={}",
                        action,
                        name,
                        exit,
                        started.elapsed().as_millis()
                    );
                    if exit == 1 {
                        return Ok(format!("{} {} completed", action, name));
                    }
                    return Err(format!("PackageKit transaction exited with code {}", exit));
                }
                Some("ErrorCode") => {
                    let body = msg.body();
                    if let Ok((code, details)) = body.deserialize::<(u32, String)>() {
                        return Err(format!("PackageKit error {}: {}", code, details));
                    }
                }
                Some("ItemProgress") => {
                    let body = msg.body();
                    if let Ok((_id, _status, pct)) = body.deserialize::<(String, u32, u32)>() {
                        if pct <= 100 { let _ = progress_tx.send(PkMsg::ProgressPct(pct)); }
                    }
                }
                _ => {}
            }
        }
    };
    match run() {
        Ok(msg) => {
            let _ = tx.send(PkMsg::Done(msg));
        }
        Err(e) => {
            let _ = tx.send(PkMsg::Failed(e));
        }
    }
}

// --- App ----------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Browse,
    Installed,
    Updates,
}

/// v0.0.19: shared control states, read against the PREVIOUS
/// frame's complete hit list (the current one is still being
/// built while drawing).
#[allow(clippy::too_many_arguments)]
fn btn_dis(tr: &HoverTracker, prev: &Hits, hits: &mut Hits, ctx: &cairo::Context, x: i32, y: i32, w: i32, label: &str, active: bool, action: &str, disabled: bool, m: &Metrics, t: &Theme) {
    let mut st = tr.state(prev, action);
    st.disabled = disabled;
    markhor_appkit::button_state(ctx, hits, x, y, w, label, active, action, st, m, t);
}
#[allow(clippy::too_many_arguments)]
fn btn(tr: &HoverTracker, prev: &Hits, hits: &mut Hits, ctx: &cairo::Context, x: i32, y: i32, w: i32, label: &str, active: bool, action: &str, m: &Metrics, t: &Theme) {
    btn_dis(tr, prev, hits, ctx, x, y, w, label, active, action, false, m, t);
}
#[allow(clippy::too_many_arguments)]
fn field(tr: &HoverTracker, prev: &Hits, hits: &mut Hits, ctx: &cairo::Context, x: i32, y: i32, w: i32, text: &str, cursor: usize, focused: bool, placeholder: &str, action: &str, m: &Metrics, t: &Theme) {
    let mut st = tr.state(prev, action);
    let focused = focused || st.focused;
    st.focused = focused;
    // r300fix batch3: search fields wear the magnifier.
    if action == "field:search" {
        markhor_appkit::search_field_state(ctx, hits, x, y, w, text, cursor, focused, placeholder, action, Some("search:clear"), st, m, t);
    } else {
        markhor_appkit::text_field_state(ctx, hits, x, y, w, text, cursor, focused, placeholder, action, st, m, t);
    }
}

/// Catalogue-load results, arriving independently: the
/// catalogue no longer waits for the installed-set and
/// installed-apps scans behind it in one thread (their
/// sum was the >3 s skeleton), and a stale on-disk cache
/// is shown provisionally while the fresh load runs.
enum LoadMsg {
    Provisional(Vec<Pkg>),
    Catalogue(Result<(Vec<Pkg>, bool), String>),
    Installed(HashSet<String>),
    Apps(Vec<InstalledApp>),
}

struct Store {
    conn: markhor_appkit::Conn,
    win: Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    hits: Hits,
    prev_hits: Hits,
    tracker: HoverTracker,
    last_caret_draw: std::time::Instant,
    catalogue: Vec<Pkg>,
    installed: HashSet<String>,
    category: String, // "all" | "installed" | section name
    query: String,
    query_c: usize,
    focus_search: bool,
    query_all_selected: bool,
    confirm: Option<ConfirmSheet>,
    detail_app: Option<String>,
    menu_app: Option<String>,
    selected: Option<String>,
    scroll: i32,
    /// v0.0.79 list scrollbar thumb drag: (grab offset,
    /// track_y, track_h, thumb_h, max_off), same shape as
    /// the other apps' sb_drag, plus the last-scroll
    /// instant for scrollbar_visibility.
    sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_scroll: std::time::Instant,
    /// v0.0.80 Browse category sidebar scroll offset, in
    /// rows, with its own thumb drag + last-scroll instant
    /// (the sidebar and the list scroll independently).
    cat_scroll: i32,
    cat_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_cat_scroll: std::time::Instant,
    /// v0.0.101 Preview sheet: (package, every simulated
    /// change), row scroll offset, thumb drag and
    /// last-scroll instant for scrollbar_visibility.
    preview: Option<(String, Vec<String>)>,
    preview_scroll: i32,
    preview_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_preview_scroll: std::time::Instant,
    status: String,
    busy: bool,
    pk_rx: Receiver<PkMsg>,
    pk_tx: Sender<PkMsg>,
    // Item I4: App Center tabs.
    tab: Tab,
    installed_apps: Vec<InstalledApp>,
    updates: Vec<Update>,
    updates_state: u8, // 0 not loaded, 1 loading, 2 loaded
    updates_source: String,
    // Item I1/I3: row context menu.
    menu: markhor_appkit::ContextMenu,
    menu_pkg: Option<String>,
    // v0.0.16: category list cached after catalogue load (was
    // rebuilt from ~90k packages on every draw).
    categories: Vec<String>,
    // v0.0.16: last installed-set poll while a transaction runs.
    last_busy_poll: std::time::Instant,
    // v0.0.16: catalogue still loading (loading state drawn).
    loading: bool,
    /// v0.0.20: catalogue load runs on a thread; result arrives
    /// here so the window stays responsive (busy cursor) instead
    /// of blocking the event loop for the whole apt-cache dump.
    load_rx: Option<std::sync::mpsc::Receiver<LoadMsg>>,
    /// Honest load failure (timeout / apt-cache error /
    /// empty lists): Browse shows it with a Retry button
    /// instead of a skeleton that never resolves.
    load_error: Option<String>,
    load_started: Option<std::time::Instant>,
    sort: u8, // 0 name, 1 size, 2 installed first
    detail: Option<String>,
    detail_desc: std::collections::HashMap<String, String>,
    detail_info: std::collections::HashMap<String, Vec<(String, String)>>,
    detail_rx: Option<std::sync::mpsc::Receiver<(String, String, Vec<(String, String)>)>>,
    progress_pct: Option<u32>,
    last_failed: Option<(String, String)>,
    vis_cache: Vec<usize>,
    vis_key: String,
    clip: markhor_appkit::Clipboard,
    // v0.0.128 last logged detail-pane name geometries.
    detail_name_log: Vec<String>,
    /// v0.0.185 deduped empty-state geometry log.
    empty_log: String,
    /// v0.0.197 deduped toolbar/detail geometry log.
    geom_log: String,
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
}

/// v0.0.79 Store list scrollbar. Audit: the shared
/// pixel scroll offset (Browse catalogue / Installed /
/// Updates, one offset for the three tab lists) was
/// wheel-only — ButtonPress detail 4/5 anywhere in the
/// window (toolbar, sidebar and detail page included),
/// clamped only at the top in the handler (draw()
/// clamped the painted offset, so the wheel kept
/// accumulating past the end), with no painted thumb,
/// no thumb drag and no track click. Worse, the row
/// painters used the ABSOLUTE row index for the row's
/// y (`list_y + vi * row_h - scroll % row_h` after
/// `enumerate().skip(scroll / row_h)`), so scrolling
/// down pushed the rows DOWN the window instead of up
/// — a few wheel notches left a growing blank gap at
/// the list top and rows fell off the bottom. Same
/// pattern as Voice Notes v0.0.78, in pixel units (the
/// offset stays pixels; view = visible rows * row_h,
/// max = hidden rows * row_h, page = one viewport):
/// shared appkit scrollbar math, one geometry helper
/// shared by painting and the press hit-test. The
/// Browse category sidebar still truncates at the fold
/// (named deferred, next in this pattern).
/// v0.0.128 Detail/status pane name + version bound.
/// Audit: the Browse detail pane painted
/// "{name} {version}" unbounded via draw_text at
/// (px, dy + 10) while the description below it was
/// already boxed to pw; the longest catalogue line
/// (google-android-platform-34-upsidedowncakeprivacy
/// sandbox-installer + its version, 119 chars) ran
/// past the window edge at narrow widths. Now the
/// line ellipsises into pw — the same content width
/// as the description and status lines below it,
/// ending 20 before the right edge — ink at the same
/// origin, so a line that fits paints exactly as
/// before.
fn detail_name_max_w(pw: i32) -> f64 {
    (pw as f64).max(0.0)
}

/// v0.0.185 Store empty-state geometry. Audit: all
/// four empty states (Browse loading / no-results,
/// Installed, Updates) used the fixed 600 px box
/// centred at (px+w)/2, so at narrow widths it
/// clipped past the pane (at 700 wide: box 160..760
/// against the 220..680 pane) and sat 10 px right
/// of the pane centre even at the default 980.
/// Neighbour audit at font_size 17 / narrow: the
/// row/state/status text widths (pw-190, pw-300,
/// pw-260, pw) and row hit widths could go
/// negative, the Installed/Updates headings were
/// unbounded draw_text, and the Browse search
/// field's 120 px floor pushed the clear button
/// over the Sort button at narrow widths. Now the
/// empty box is capped at store_empty_max_width
/// and centred on the pane (the default 600 px box
/// is exact at 980 wide), text/hit widths clamp
/// at 0, headings ellipsise inside the pane, and
/// the search field yields to the measured toolbar
/// (the result count drops out before the field
/// collapses at narrow/font 17), the
/// Installed/Updates sub line moves below the
/// grown heading ink, and the Updates
/// Refresh/Update All buttons grow to their
/// measured labels (exact at default width).
/// Pure; STORE_EMPTY
/// logs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EmptyGeom {
    cx: i32,
    w: i32,
}

fn store_empty_geom(px: i32, pw: i32,
                    m: &markhor_theme::Metrics) -> EmptyGeom {
    let pw = pw.max(0);
    EmptyGeom {
        cx: px + pw / 2,
        w: m.store_empty_max_width.max(0).min(pw),
    }
}

/// Pane text width past a fixed inset, clamped at
/// 0 (was pw-inset, negative at degenerate widths).
fn pane_text_w(pw: i32, inset: i32) -> i32 {
    (pw - inset).max(0)
}

/// v0.0.223 content pane geometry (pure):
/// content_edge_padding was documented, shipped
/// in every theme and already a Theme Editor
/// slider, but consumed nowhere — editing it
/// changed nothing. The Store content pane
/// hard-coded exactly that inset at all five
/// sites (browse, detail, installed, updates,
/// preview sheet: px = sidebar + 20,
/// pw = w - px - 20), so the token now drives
/// it with default rendering exact. The pad
/// clamps at 0 and the pane width never goes
/// negative, so an extreme pad at a narrow
/// width shrinks the pane instead of painting
/// past the window edge.
fn content_pane(sw: i32, w: i32,
                m: &markhor_theme::Metrics) -> (i32, i32) {
    let pad = m.content_edge_padding.max(0);
    let px = sw + pad;
    (px, (w - px - pad).max(0))
}

/// Browse toolbar geometry (pure): search field +
/// clear + Sort + Refresh + result count,
/// right-aligned from measured widths. The search
/// field was floored at 120 px, so the clear
/// button overlapped Sort at narrow widths; with
/// the floor simply removed it collapsed to a
/// caret sliver at narrow/font 17. Now the result
/// count drops out first when the field would
/// fall below SEARCH_MIN_W. v0.0.197: at narrow
/// 480 (pane 240) / font_size 17 even that left
/// Sort painting over the sidebar with the
/// search field collapsed to 0, so search, Sort
/// and Refresh now shrink proportionally inside
/// the pane (labels ellipsise in-button, every
/// control reachable). Exact at the default
/// width (count shown, same positions) and at
/// every width where the count-drop layout
/// already kept the field usable.
const SEARCH_MIN_W: i32 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ToolbarGeom {
    search_w: i32,
    sort_x: i32,
    sort_w: i32,
    refresh_x: i32,
    refresh_w: i32,
    count_x: i32,
    show_count: bool,
}

#[allow(clippy::too_many_arguments)]
fn browse_toolbar(px: i32, pw: i32, count_w: i32,
                  refresh_w: i32, sort_w: i32, gap: i32,
                  clear_w: i32) -> ToolbarGeom {
    let layout = |count_w: i32| {
        let count_x = px + pw - count_w;
        let refresh_x = count_x - gap - refresh_w;
        let sort_x = refresh_x - gap - sort_w;
        (sort_x - gap - clear_w - gap - px,
         sort_x, refresh_x, count_x)
    };
    let (search_w, sort_x, refresh_x, count_x) =
        layout(count_w);
    if search_w >= SEARCH_MIN_W {
        return ToolbarGeom { search_w, sort_x, sort_w,
                             refresh_x, refresh_w,
                             count_x, show_count: true };
    }
    let (search_w, sort_x, refresh_x, count_x) = layout(0);
    if search_w >= SEARCH_MIN_W {
        return ToolbarGeom { search_w, sort_x, sort_w,
                             refresh_x, refresh_w,
                             count_x, show_count: false };
    }
    // v0.0.197 proportional shrink: the pane holds
    // search + clear + Sort + Refresh + 3 gaps.
    let avail = (pw - clear_w - 3 * gap).max(0);
    let desired = SEARCH_MIN_W + sort_w.max(0)
        + refresh_w.max(0);
    let scale = |v: i32| if desired > 0 {
        (v.max(0) as i64 * avail as i64 / desired as i64)
            as i32
    } else { 0 };
    let search_w = scale(SEARCH_MIN_W).min(avail);
    let sort_w2 = scale(sort_w).min(avail - search_w);
    let refresh_w2 = avail - search_w - sort_w2;
    let sort_x = px + search_w + gap + clear_w + gap;
    let refresh_x = sort_x + sort_w2 + gap;
    ToolbarGeom { search_w, sort_x, sort_w: sort_w2,
                  refresh_x, refresh_w: refresh_w2,
                  count_x: px + pw, show_count: false }
}

/// v0.0.197 Store detail action row + Screenshots
/// card geometry (pure). The row was fixed
/// offsets from bx=px+88 (Open/Install 96,
/// Remove at +104, Preview changes at +208
/// width 150, right edge bx+358) and the card a
/// fixed 300 px, so at narrow 480 (px=220,
/// pw=240) Preview changes painted and
/// hit-tested entirely past the window edge,
/// Remove crossed it, and the card/text clipped
/// at the edge. Now the row shrinks
/// proportionally inside the pane (exact at the
/// default 980) and the card is capped by
/// store_detail_card_max_width to the pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DetailGeom {
    a_x: i32,
    a_w: i32,
    b_x: i32,
    b_w: i32,
    preview_x: i32,
    preview_w: i32,
    card_w: i32,
    card_text_w: i32,
}

fn store_detail_geom(px: i32, pw: i32,
                     m: &markhor_theme::Metrics) -> DetailGeom {
    let bx = px + 88;
    let avail = (px + pw.max(0) - bx).max(0);
    let total = 358;
    let (a_w, b_off, b_w, p_off) = if avail >= total {
        (96, 104, 96, 208)
    } else {
        let scale = |v: i32| (v as i64 * avail as i64
            / total as i64) as i32;
        (scale(96), scale(104), scale(96), scale(208))
    };
    let preview_x = bx + p_off;
    let card_w = m.store_detail_card_max_width.max(0)
        .min(pw.max(0));
    DetailGeom {
        a_x: bx, a_w,
        b_x: bx + b_off, b_w,
        preview_x,
        preview_w: if avail >= total { 150 }
                   else { (bx + avail - preview_x).max(0) },
        card_w,
        card_text_w: (card_w - 32).max(0),
    }
}

/// v0.0.197 Updates header buttons (pure):
/// Refresh + Update All right-aligned in the
/// pane, shrinking proportionally when their
/// measured widths exceed it (they painted over
/// the heading/sub-line at narrow/font 17).
/// Exact when they fit. Returns
/// (refresh_x, refresh_w, all_x, all_w) relative
/// to the pane left edge.
fn updates_header_geom(pw: i32, refresh_w: i32,
                       all_w: i32, gap: i32)
    -> (i32, i32, i32, i32) {
    let pw = pw.max(0);
    let total = refresh_w.max(0)
        + if all_w > 0 { gap + all_w.max(0) } else { 0 };
    if total <= pw {
        return (pw - total, refresh_w.max(0),
                pw - all_w.max(0), all_w.max(0));
    }
    let avail = (pw - if all_w > 0 { gap } else { 0 })
        .max(0);
    let denom = (refresh_w.max(0) + all_w.max(0)).max(1);
    let rw = (refresh_w.max(0) as i64 * avail as i64
        / denom as i64) as i32;
    let aw = avail - rw;
    (0, rw, (rw + if all_w > 0 { gap } else { 0 }).min(pw), aw)
}

/// Installed/Updates sub-line y: below the heading
/// ink at large text (the fixed y=38 overlapped
/// the font_size 17 heading), exact 38 at default.
fn heading_sub_y(m: &markhor_theme::Metrics) -> i32 {
    let ink = markhor_render::line_height(m, m.heading_font_size);
    ((16.0 + ink + 2.0).ceil() as i32).max(38)
}

fn list_row_h(m: &markhor_theme::Metrics) -> i32 { m.large_row_height }

/// R20 keyboard list navigation: next selected index for a
/// delta (arrows ±1, Page ±view_rows, Home/End extremes via
/// huge deltas), clamped. None = empty list.
fn nav_index(cur: Option<usize>, len: usize, delta: i64) -> Option<usize> {
    if len == 0 { return None; }
    let base = cur.filter(|&i| i < len).map(|i| i as i64)
        .unwrap_or(if delta < 0 { len as i64 } else { -1 });
    Some((base + delta).clamp(0, len as i64 - 1) as usize)
}

/// Scroll offset revealing row `idx` (minimum move).
fn reveal_scroll(scroll: i32, idx: usize, view_rows: i32, row_h: i32) -> i32 {
    let top = idx as i32 * row_h;
    if top < scroll { top }
    else if top + row_h > scroll + view_rows.max(1) * row_h {
        top + row_h - view_rows.max(1) * row_h
    } else { scroll }
}

/// (list_y, visible whole rows) per tab — the exact
/// numbers the three painters use.
fn list_geometry(tab: Tab, h: i32, m: &markhor_theme::Metrics, detail_reserved: bool) -> (i32, i32) {
    match tab {
        // Detail pane reserved only while something is
        // selected/busy — it used to leave 150 px blank.
        Tab::Browse => (58, ((h - 58 - if detail_reserved { 150 } else { 40 }) / list_row_h(&m)).max(1)),
        Tab::Installed | Tab::Updates => {
            (66, ((h - 66 - 40) / list_row_h(&m)).max(1))
        }
    }
}

struct ListScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn list_scrollbar(w: i32, h: i32, tab: Tab, total: usize, off: i32, m: &markhor_theme::Metrics, detail_reserved: bool) -> Option<ListScrollbar> {
    let (list_y, view_rows) = list_geometry(tab, h, m, detail_reserved);
    let view_h = view_rows * list_row_h(m);
    let max_off = (total as i32 - view_rows).max(0) * list_row_h(m);
    if max_off <= 0 || view_h <= 0 {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        list_y, view_h, view_h, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide in the gutter right of
    // the rows (rows and their Install/Open/Update
    // buttons end at w-20, so the thumb at w-14 is
    // clear of both); the press is checked before the
    // row/button hits.
    Some(ListScrollbar {
        track_x: w - 14, track_y: list_y, track_h: view_h,
        thumb_y, thumb_h, max_off, page: view_h,
    })
}

/// v0.0.80 Browse category sidebar scrollbar. Audit:
/// the category list (~142 sections on this machine)
/// was painted from y=144 at a 31 px pitch and simply
/// truncated at the fold — 15 rows reachable in a
/// 620 px window, the rest unreachable by any means
/// (no offset, no wheel, no thumb), unlike macOS.
/// The sidebar now genuinely scrolls in row units with
/// the shared appkit scrollbar math, one geometry
/// helper shared by painting and the press hit-test,
/// mirroring the v0.0.79 list.
fn tab_pitch(m: &markhor_theme::Metrics) -> i32 { m.sidebar_row_height }
fn cat_top(m: &markhor_theme::Metrics) -> i32 { 12 + 3 * tab_pitch(m) + 36 }
fn cat_pitch(m: &markhor_theme::Metrics) -> i32 { m.sidebar_row_height }
fn cat_row_h(m: &markhor_theme::Metrics) -> i32 { m.sidebar_row_height - m.spacing_xs }

fn cat_visible_rows(h: i32, m: &markhor_theme::Metrics) -> i32 {
    // Painted rows: y = 144, 175, ... while the row top
    // stays <= h-40 (the old draw loop's break).
    ((h - 40 - cat_top(m)).max(0) / cat_pitch(&m) + 1).max(1)
}

fn cat_scrollbar(sw: i32, h: i32, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<ListScrollbar> {
    let visible = cat_visible_rows(h, &m);
    let max_off = total as i32 - visible;
    if max_off <= 0 {
        return None;
    }
    let track_h = (visible - 1) * cat_pitch(&m) + cat_row_h(&m);
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        cat_top(m), track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide at the sidebar's right
    // edge (category text ends well clear of it); the
    // press is checked before the category row hits.
    Some(ListScrollbar {
        track_x: sw - 10, track_y: cat_top(m), track_h,
        thumb_y, thumb_h, max_off, page: visible,
    })
}

/// v0.0.101 Preview sheet geometry: an 8-row viewport
/// over every simulated change, sheet anchored above
/// the status line in the content column. One helper
/// shared by painting, wheel and press hit-tests.
const PREVIEW_ROWS: i32 = 8;
fn preview_row_h(m: &markhor_theme::Metrics) -> i32 { m.dense_row_height }
const PREVIEW_HEAD_H: i32 = 40;

fn preview_panel(sw: i32, w: i32, h: i32, m: &markhor_theme::Metrics) -> (i32, i32, i32, i32) {
    let (px, pw) = content_pane(sw, w, m);
    let ph = PREVIEW_HEAD_H + PREVIEW_ROWS * preview_row_h(&m) + 12;
    (px, (h - 34 - ph).max(0), pw, ph)
}

fn preview_scrollbar(sw: i32, w: i32, h: i32, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<ListScrollbar> {
    let (px, py, pw, _ph) = preview_panel(sw, w, h, m);
    let max_off = total as i32 - PREVIEW_ROWS;
    if max_off <= 0 {
        return None;
    }
    let track_y = py + PREVIEW_HEAD_H;
    let track_h = PREVIEW_ROWS * preview_row_h(&m);
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, PREVIEW_ROWS, max_off, off.clamp(0, max_off));
    Some(ListScrollbar {
        track_x: px + pw - 14, track_y, track_h,
        thumb_y, thumb_h, max_off, page: PREVIEW_ROWS,
    })
}

impl Store {
    /// Kick off (or retry) the catalogue load: catalogue,
    /// installed set and installed apps in parallel, stale
    /// cache first when there is one. Replacing load_rx
    /// orphans any previous load's results.
    fn start_load(&mut self) {
        self.loading = true;
        self.load_error = None;
        self.load_started = Some(std::time::Instant::now());
        self.vis_key.clear();
        let (tx, rx) = std::sync::mpsc::channel::<LoadMsg>();
        self.load_rx = Some(rx);
        let tx_cat = tx.clone();
        std::thread::spawn(move || {
            // Provisional stale cache (stamp mismatch only:
            // a stamp hit is the final answer below).
            if let Some(pkgs) = cached_catalogue_any() {
                let _ = tx_cat.send(LoadMsg::Provisional(pkgs));
            }
            let _ = tx_cat.send(LoadMsg::Catalogue(load_catalogue_result()));
        });
        let tx_inst = tx.clone();
        std::thread::spawn(move || {
            let _ = tx_inst.send(LoadMsg::Installed(installed_set()));
        });
        std::thread::spawn(move || {
            let _ = tx.send(LoadMsg::Apps(load_installed_apps()));
        });
    }

    /// Drain load results; returns true when a redraw is
    /// due. Also enforces the UI deadline so a wedged load
    /// becomes an honest error with Retry, not a skeleton.
    fn poll_load(&mut self, pk_ok: bool) -> bool {
        let mut redraw = false;
        if let Some(rx) = &self.load_rx {
            while let Ok(msg) = rx.try_recv() {
                redraw = true;
                match msg {
                    LoadMsg::Provisional(pkgs) => {
                        if self.catalogue.is_empty() {
                            println!("STORE_CATALOGUE_PROVISIONAL packages={}", pkgs.len());
                            self.catalogue = pkgs;
                            self.categories.clear();
                            self.categories = self.categories();
                            self.vis_key.clear();
                            self.status = "Showing the cached catalogue — refreshing…".into();
                        }
                    }
                    LoadMsg::Catalogue(Ok((catalogue, from_cache))) => {
                        self.catalogue = catalogue;
                        self.categories.clear();
                        self.categories = self.categories();
                        self.vis_key.clear();
                        self.loading = false;
                        self.load_error = None;
                        self.load_started = None;
                        self.status = if pk_ok {
                            String::new()
                        } else {
                            "PackageKit unavailable: no system bus on this machine — installs will report the blocker".into()
                        };
                        println!("STORE_READY packages={} categories={} cache={} pk={}",
                            self.catalogue.len(), self.categories.len(),
                            if from_cache { "hit" } else { "cold" },
                            if pk_ok { "available" } else { "unavailable" });
                        markhor_core::log("markhor-store", "STORE_READY");
                    }
                    LoadMsg::Catalogue(Err(e)) => {
                        self.loading = false;
                        self.load_started = None;
                        println!("STORE_LOAD_ERROR {}", e);
                        markhor_core::log("markhor-store", &format!("STORE_LOAD_ERROR {}", e));
                        if self.catalogue.is_empty() {
                            self.load_error = Some(e);
                            self.status = "Catalogue couldn't load".into();
                        } else {
                            self.status = format!("Refresh failed: {} — showing the cached catalogue", e);
                        }
                    }
                    LoadMsg::Installed(installed) => {
                        self.installed = installed;
                        self.vis_key.clear();
                    }
                    LoadMsg::Apps(apps) => {
                        self.installed_apps = apps;
                    }
                }
            }
        }
        if self.loading {
            if let Some(started) = self.load_started {
                if started.elapsed() > std::time::Duration::from_secs(30) {
                    self.loading = false;
                    self.load_started = None;
                    redraw = true;
                    println!("STORE_LOAD_TIMEOUT");
                    if self.catalogue.is_empty() {
                        self.load_error = Some(
                            "Reading the package lists timed out after 30 s. Retry, or check that the system package lists are readable.".into());
                        self.status = "Catalogue couldn't load".into();
                    } else {
                        self.status = "Refresh timed out — showing the cached catalogue".into();
                    }
                }
            }
        }
        redraw
    }

    /// Rows in the current tab's list (0 on the detail
    /// page, which has no list).
    fn detail_reserved(&self) -> bool {
        self.tab == Tab::Browse && (self.selected.is_some() || self.busy || self.last_failed.is_some())
    }
    fn list_total(&mut self) -> usize {
        if self.detail.is_some() {
            return 0;
        }
        match self.tab {
            Tab::Browse => self.visible().len(),
            Tab::Installed => self.installed_apps.len(),
            Tab::Updates => self.updates.len(),
        }
    }

    fn scrollbar_shown(&self, m: &Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.sb_drag.is_some()
                    || self.last_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.79 list scrollbar press: thumb press drags
    /// (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while
    /// shown, checked before the row/button hits.
    fn scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let m = self.theme.metrics.clone();
        if !self.scrollbar_shown(&m) {
            return false;
        }
        let total = self.list_total();
        let Some(sb) = list_scrollbar(self.w, self.h, self.tab, total, self.scroll, &self.theme.metrics, self.detail_reserved())
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= self.w
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("STORE_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.scroll = next;
            println!("STORE_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.79: paint the list scrollbar thumb (shared
    /// appkit math, one geometry helper for paint +
    /// hit-test), only while shown per
    /// scrollbar_visibility.
    fn paint_scrollbar(&self, ctx: &cairo::Context, m: &Metrics, t: &Theme, total: usize) {
        if self.scrollbar_shown(m) {
            if let Some(sb) = list_scrollbar(self.w, self.h, self.tab, total, self.scroll, &self.theme.metrics, self.detail_reserved()) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64,
                    markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                    t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
    }

    fn cat_scrollbar_shown(&self, m: &Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.cat_sb_drag.is_some()
                    || self.last_cat_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.80 category sidebar scrollbar press: thumb
    /// press drags (grab offset preserved, no jump),
    /// track click pages/jumps per scrollbar_click, only
    /// while shown and only on Browse, checked before
    /// the category row hits.
    fn cat_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.tab != Tab::Browse || self.detail.is_some() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.cat_scrollbar_shown(&m) {
            return false;
        }
        let sw = store_sw(&m).min(self.w);
        let total = self.categories().len();
        let Some(sb) = cat_scrollbar(sw, self.h, total, self.cat_scroll, &self.theme.metrics)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sw
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_cat_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.cat_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("STORE_CAT_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.cat_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.cat_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.cat_scroll = next;
            println!("STORE_CAT_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.80: paint the category sidebar thumb, only
    /// while shown per scrollbar_visibility.
    fn paint_cat_scrollbar(&self, ctx: &cairo::Context, m: &Metrics, t: &Theme, total: usize) {
        if self.cat_scrollbar_shown(m) {
            let sw = store_sw(m).min(self.w);
            if let Some(sb) = cat_scrollbar(sw, self.h, total, self.cat_scroll, &self.theme.metrics) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64,
                    markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                    t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
    }

    fn preview_scrollbar_shown(&self, m: &Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.preview_sb_drag.is_some()
                    || self.last_preview_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.101 Preview sheet scrollbar press: thumb
    /// drag (grab preserved), track click pages/jumps
    /// per scrollbar_click, only while shown, checked
    /// before the row/button hits under the sheet.
    fn preview_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let Some((_, changes)) = &self.preview else { return false };
        let total = changes.len();
        let m = self.theme.metrics.clone();
        if !self.preview_scrollbar_shown(&m) {
            return false;
        }
        let sw = store_sw(&m).min(self.w);
        let Some(sb) = preview_scrollbar(sw, self.w, self.h, total, self.preview_scroll, &self.theme.metrics)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sb.track_x + 14
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_preview_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.preview_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("STORE_PREVIEW_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.preview_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.preview_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.preview_scroll = next;
            println!("STORE_PREVIEW_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.101: paint the Preview sheet — every
    /// simulated change in an 8-row scrolling viewport
    /// (was the first 4 joined into the status line),
    /// header with the true count, Close button, gutter
    /// thumb per scrollbar_visibility. Painted last so
    /// its hits sit above the page beneath.
    fn draw_preview(&mut self, ctx: &cairo::Context, m: &Metrics, t: &Theme) {
        let Some((name, changes)) = self.preview.clone() else { return };
        let sw = store_sw(m).min(self.w);
        let (px, py, pw, ph) = preview_panel(sw, self.w, self.h, &self.theme.metrics);
        let max_off = (changes.len() as i32 - PREVIEW_ROWS).max(0);
        self.preview_scroll = self.preview_scroll.clamp(0, max_off);
        markhor_appkit::draw_card(ctx, px as f64, py as f64, pw as f64, ph as f64, m, t);
        let head = if changes.is_empty() {
            format!("Preview {}: no changes (or simulation unavailable)", name)
        } else {
            format!("Preview {}: {} change(s)", name, changes.len())
        };
        markhor_render::draw_text_box_vcenter(ctx, (px + 16) as f64, py as f64,
            (pw - 130) as f64, PREVIEW_HEAD_H as f64, &m.font_family,
            m.font_size, markhor_render::Weight::Semibold,
            t.colors.c(&t.colors.text), &head, false);
        btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx,
            px + pw - 96, py + 6, 80, "Close", false, "preview:close", m, t);
        // Swallow clicks on the sheet body (above the
        // page hits beneath, below Close/scrollbar).
        self.hits.push_kind(px, py + PREVIEW_HEAD_H, pw,
            ph - PREVIEW_HEAD_H, "preview:sheet", HitKind::Plain);
        if changes.is_empty() {
            markhor_render::draw_text_box(ctx, (px + 16) as f64,
                (py + PREVIEW_HEAD_H + 8) as f64, (pw - 32) as f64,
                &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "The read-only apt simulation reported no installs or removals for this package.", false);
        }
        for (i, line) in changes.iter().skip(self.preview_scroll as usize)
            .take(PREVIEW_ROWS as usize).enumerate() {
            let ry = py + PREVIEW_HEAD_H + i as i32 * preview_row_h(&m);
            markhor_render::draw_text_box_vcenter(ctx, (px + 16) as f64, ry as f64,
                (pw - 44) as f64, preview_row_h(&m) as f64, &m.font_family,
                m.small_font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text), line, false);
        }
        if self.preview_scrollbar_shown(m) {
            if let Some(sb) = preview_scrollbar(sw, self.w, self.h, changes.len(), self.preview_scroll, &self.theme.metrics) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64,
                    markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                    t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
    }

    fn categories(&self) -> Vec<String> {
        if !self.categories.is_empty() {
            return self.categories.clone();
        }
        let mut out = vec!["all".to_string()];
        for g in CATEGORY_ORDER {
            if self.catalogue.iter().any(|p| section_group(&p.section) == g) {
                out.push(g.to_string());
            }
        }
        out
    }

    fn visible(&mut self) -> Vec<usize> {
        // v0.0.17 row-lag fix: cache the filtered+sorted index
        // list; recomputing lowercase scans over ~90k packages
        // twice per draw made typing/scrolling lag.
        let key = format!("{}|{}|{}|{}|{}", self.query, self.category, self.sort, self.catalogue.len(), self.installed.len());
        if key != self.vis_key {
            let q = self.query.to_lowercase();
            let mut idx: Vec<usize> = self.catalogue.iter().enumerate()
                .filter(|(_, p)| match self.category.as_str() {
                    "all" => true,
                    "installed" => self.installed.contains(&p.name),
                    s => section_group(&p.section) == s,
                })
                .filter(|(_, p)| q.is_empty() || p.name.to_lowercase().contains(&q) || p.desc.to_lowercase().contains(&q))
                .map(|(i, _)| i).collect();
            match self.sort {
                1 => idx.sort_by(|a, b| self.catalogue[*b].size.cmp(&self.catalogue[*a].size)),
                2 => idx.sort_by_key(|i| !self.installed.contains(&self.catalogue[*i].name)),
                _ => {}
            }
            self.vis_cache = idx;
            self.vis_key = key;
        }
        self.vis_cache.clone()
    }

    /// v0.0.48: retained-scene draw. Nodes: backdrop /
    /// sidebar (tabs + categories) / toolbar (search row,
    /// tab headings, detail Back) / content (package,
    /// installed and updates lists, detail body) / status.
    /// Search typing repaints toolbar + content; hover the
    /// node holding the row/control; tab and category
    /// switches sidebar + toolbar + content; Preview
    /// changes the status node only; an unchanged frame
    /// paints/presents 0. Catalogue loading, PackageKit
    /// transactions and the honest blocker are untouched.
    fn draw(&mut self) {
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        // Control states are read against the previous
        // frame's complete hit list (as before); clone it
        // so an unchanged frame keeps its hits for clicks.
        self.prev_hits = self.hits.clone();
        // Warm the visible-list cache so the hashes below
        // are settled within the frame.
        let vis = self.visible();
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let gen = self.theme.generation;
        let sw = store_sw(&m).min(w);
        let caret = markhor_appkit::caret_visible(&m, markhor_appkit::monotonic_ms());
        let tab_id = match self.tab { Tab::Browse => 0u64, Tab::Installed => 1, Tab::Updates => 2 };
        let base = |id: u64, b: Bounds, extra: &dyn Fn(&mut VersionBuilder)| -> NodeSpec {
            let mut v = VersionBuilder::new();
            v.u64(gen).str(&t.mode).u64(id)
                .str(self.confirm.as_ref().map(|c| c.title.as_str()).unwrap_or(""))
                .u64(self.confirm.as_ref().map(|c| c.lines.len() as u64).unwrap_or(0))
                .str(self.detail_app.as_deref().unwrap_or(""))
                .bool(self.query_all_selected);
            extra(&mut v);
            NodeSpec::new(id, b, v.finish())
        };
        let mut specs: Vec<NodeSpec> = Vec::new();
        specs.push(base(1, Bounds::new(0, 0, w, h), &|_| {}));
        {
            let b = Bounds::new(0, 0, sw, h);
            let ctl = self.ctl_fp(b);
            let cats = if self.tab == Tab::Browse && self.detail.is_none() {
                self.categories().join(";")
            } else { String::new() };
            let side = (tab_id, self.updates.len(), self.category.clone(),
                cats, self.detail.is_some(), self.cat_scroll,
                self.cat_scrollbar_shown(&m));
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).u64(side.0).u64(side.1 as u64).str(&side.2)
                    .str(&side.3).bool(side.4).i32(side.5).bool(side.6);
            }));
        }
        {
            let b = Bounds::new(sw, 0, (w - sw).max(0), 58.min(h));
            let ctl = self.ctl_fp(b);
            let tool = (tab_id, self.detail.clone().unwrap_or_default(),
                self.query.clone(), self.query_c, self.focus_search,
                self.sort, self.loading, self.busy, vis.len(),
                self.installed_apps.len(), self.updates_state,
                self.updates.len(), self.updates_source.clone());
            specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).u64(tool.0).str(&tool.1).str(&tool.2)
                    .u64(tool.3 as u64).bool(tool.4).bool(caret && tool.4)
                    .u64(tool.5 as u64).bool(tool.6).bool(tool.7)
                    .u64(tool.8 as u64).u64(tool.9 as u64).u64(tool.10 as u64)
                    .u64(tool.11 as u64).str(&tool.12);
            }));
        }
        {
            let b = Bounds::new(sw, 58.min(h), (w - sw).max(0), (h - 58 - 34).max(0));
            let ctl = self.ctl_fp(b);
            // Hash only the rows that can be on screen (the
            // catalogue is ~90k rows; hashing it whole per
            // frame would defeat the migration).
            let skip = (self.scroll.max(0) / 52) as usize;
            let rows: Vec<String> = vis.iter().skip(skip).take(24)
                .map(|&i| { let p = &self.catalogue[i];
                    format!("{}|{}|{}|{}", p.name, p.version, p.desc, self.installed.contains(&p.name)) })
                .collect();
            let apps: Vec<String> = self.installed_apps.iter().skip(skip).take(24)
                .map(|a| format!("{}|{}|{}|{}|{}", a.pkg, a.name, a.version, a.size_kb, a.local))
                .collect();
            let upds: Vec<String> = self.updates.iter().skip(skip).take(24)
                .map(|u| format!("{}|{}|{}", u.name, u.old, u.new)).collect();
            let detail = self.detail.as_ref().map(|name| {
                let pkg = self.catalogue.iter().find(|p| &p.name == name)
                    .map(|p| format!("{}|{}|{}|{}|{}|{:?}", p.version, p.section, p.size, p.desc, self.detail_desc.get(name).cloned().unwrap_or_default(), self.detail_info.get(name)))
                    .unwrap_or_default();
                let app = self.installed_apps.iter().find(|a| &a.pkg == name)
                    .map(|a| format!("{}|{}|{}", a.name, a.icon, a.version)).unwrap_or_default();
                format!("{}|{}|{}|{}", name, pkg, app, self.installed.contains(name))
            }).unwrap_or_default();
            let sel = self.selected.as_ref().map(|name| {
                let pkg = self.catalogue.iter().find(|p| &p.name == name)
                    .map(|p| format!("{}|{}|{}|{}", p.version, p.section, p.size, p.desc))
                    .unwrap_or_default();
                format!("{}|{}", name, pkg)
            }).unwrap_or_default();
            let preview_fp = self.preview.as_ref().map(|(n, c)|
                format!("{}|{}|{}|{}|{}", n, c.len(), self.preview_scroll,
                    self.preview_scrollbar_shown(&m), c.join(";")))
                .unwrap_or_default();
            let content = (tab_id, detail, sel, self.scroll, self.scrollbar_shown(&m),
                self.category.clone(),
                self.query.clone(), self.sort, self.loading, self.busy,
                self.progress_pct.map(|p| p as i64).unwrap_or(-1),
                self.last_failed.is_some(), rows.join(";"), apps.join(";"),
                upds.join(";"), self.updates_state, self.installed_apps.len(),
                self.updates.len(), preview_fp, self.load_error.clone().unwrap_or_default());
            specs.push(base(4, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).u64(content.0).str(&content.1).str(&content.2)
                    .i32(content.3).bool(content.4).str(&content.5).str(&content.6)
                    .u64(content.7 as u64).bool(content.8).bool(content.9)
                    .i64(content.10).bool(content.11).str(&content.12)
                    .str(&content.13).str(&content.14).u64(content.15 as u64)
                    .u64(content.16 as u64).u64(content.17 as u64).str(&content.18).str(&content.19);
            }));
        }
        {
            let b = Bounds::new(sw, (h - 34).max(0), (w - sw).max(0), 34.min(h));
            let ctl = self.ctl_fp(b);
            let status = self.status.clone();
            specs.push(base(5, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&status);
            }));
        }
        self.hits_painted = false;
        let bounds: std::collections::HashMap<u64, Bounds> =
            specs.iter().map(|s| (s.id, s.bounds)).collect();
        let mut scene = std::mem::take(&mut self.scene);
        scene.frame_present_changed_begin();
        let mut stats = scene.frame_to_surface(w, h, &specs, &mut |id, ctx, _nw, _nh| {
            self.paint_node(id, ctx, bounds[&id], &m, &t);
        });
        scene.frame_present_changed_finish(&self.conn, self.win, w, h, m.repaint_block_px, &mut stats);
        self.scene = scene;
    }

    /// Paint one scene node: run the original full-body
    /// painter clipped to the node's bounds (the v0.0.40
    /// Settings band pattern). The first node painted in a
    /// frame captures the hit list the body rebuilds; later
    /// nodes discard theirs. An unchanged frame paints no
    /// node and keeps the previous hits. Named delta: text
    /// grayscale AA on transparent retained rasters.
    fn paint_node(&mut self, id: u64, ctx: &cairo::Context, b: markhor_render::scene::Bounds, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        if id == 1 {
            markhor_render::set(ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, b.w as f64, b.h as f64);
            let _ = ctx.fill();
            return;
        }
        let mut fo = cairo::FontOptions::new().unwrap();
        fo.set_antialias(cairo::Antialias::Gray);
        ctx.set_font_options(&fo);
        ctx.save().unwrap();
        ctx.rectangle(0.0, 0.0, b.w as f64, b.h as f64);
        ctx.clip();
        ctx.translate(-b.x as f64, -b.y as f64);
        let saved = std::mem::take(&mut self.hits);
        self.draw_body(ctx.clone(), m.clone(), t.clone());
        self.draw_confirm(ctx, m, t);
        if self.hits_painted {
            self.hits = saved;
        } else {
            self.hits_painted = true;
        }
        ctx.restore().unwrap();
    }

    /// v0.0.48 scene: fingerprint of the rendered control
    /// states for hit regions from the previous frame
    /// intersecting `b`. Store renders hover/pressed
    /// (button_state/text_field_state, tab/category/row
    /// tints), so those are hashed alongside the
    /// keyboard-focus ring, as Preview does.
    fn ctl_fp(&self, b: markhor_render::scene::Bounds) -> u64 {
        use markhor_render::scene::VersionBuilder;
        let mut v = VersionBuilder::new();
        for (x, y, w, h, action) in &self.prev_hits.list {
            if *x < b.x + b.w && b.x < x + w && *y < b.y + b.h && b.y < y + h {
                let st = self.tracker.state(&self.prev_hits, action);
                if st.hovered || st.pressed || st.focused {
                    v.str(action).bool(st.hovered).bool(st.pressed).bool(st.focused);
                }
            }
        }
        v.finish()
    }

    /// v0.0.185: paint a pane-bounded empty state
    /// (store_empty_geom) and log its geometry.
    #[allow(clippy::too_many_arguments)]
    fn draw_empty(&mut self, ctx: &cairo::Context, kind: &str,
                  title: &str, hint: &str, px: i32, pw: i32,
                  cy: f64, m: &Metrics, t: &Theme) {
        let g = store_empty_geom(px, pw, m);
        let log = format!("kind={} px={} pw={} cx={} w={}",
                          kind, px, pw, g.cx, g.w);
        if log != self.empty_log {
            println!("STORE_EMPTY {}", log);
            self.empty_log = log;
        }
        let hint_bottom = markhor_appkit::empty_state_w(ctx, &mut self.icons,
            "application-software", title, hint,
            g.cx as f64, cy, g.w as f64, m, t);
        // R80: obvious recovery primary in the empty
        // state itself (was text only; Refresh hid in
        // the toolbar).
        let bw = markhor_appkit::button_width(ctx, "Refresh Catalogue", m).max(160);
        markhor_appkit::button(ctx, &mut self.hits,
            g.cx - bw / 2, (hint_bottom + m.spacing_md as f64) as i32, bw,
            "Refresh Catalogue", true, "refresh-cache", m, t);
    }

    fn draw_body(&mut self, ctx: cairo::Context, m: Metrics, t: Theme) {
        let (w, h) = (self.w, self.h);
        self.hits.clear();
        {
            markhor_render::set(&ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            // Sidebar: App Center tabs (item I4), then the
            // Browse categories.
            let sw = store_sw(&m);
            markhor_render::set(&ctx, t.colors.c(&t.colors.surface).with_alpha(0.65));
            ctx.rectangle(0.0, 0.0, sw as f64, h as f64);
            let _ = ctx.fill();
            for (i, (tab, label)) in [(Tab::Browse, "Browse"), (Tab::Installed, "Installed"), (Tab::Updates, "Updates")].iter().enumerate() {
                let ty = 12 + i as i32 * tab_pitch(&m);
                let tab_h = tab_pitch(&m) - 5;
                let tab_action = match tab { Tab::Browse => "tab:browse", Tab::Installed => "tab:installed", Tab::Updates => "tab:updates" };
                let st = self.tracker.state(&self.prev_hits, tab_action);
                if self.tab == *tab {
                    // R111 hierarchy: tab (primary) selection
                    // stronger than category (secondary) —
                    // both at 0.4 read as two selections.
                    markhor_render::fill_rounded(&ctx, 8.0, ty as f64, (sw - 16) as f64, tab_h as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(0.62));
                } else if st.hovered || st.pressed {
                    markhor_render::fill_rounded(&ctx, 8.0, ty as f64, (sw - 16) as f64, tab_h as f64, m.selection_radius, markhor_appkit::hover_wash(st, &t).unwrap_or_else(|| t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::HOVER_WASH_ALPHA)));
                }
                if st.focused { let (rx, ry, rw, rh, rr) = markhor_appkit::focus_ring_geom_r(8.0, ty as f64, (sw - 16) as f64, tab_h as f64, m.selection_radius, &m); markhor_appkit::stroke_focus_ring(&ctx, rx, ry, rw, rh, rr, &m, &t); }
                // 2026-12-30 substance pass: real counts as
                // right-aligned badges (Installed/Updates),
                // label stays clean instead of "Updates (3)".
                markhor_render::draw_text_box_vcenter(&ctx, 18.0, ty as f64, (sw - 70) as f64, tab_h as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), label, false);
                let badge = match tab {
                    Tab::Installed if !self.installed.is_empty() => Some(self.installed.len()),
                    Tab::Updates if !self.updates.is_empty() => Some(self.updates.len()),
                    _ => None,
                };
                if let Some(n) = badge {
                    markhor_appkit::draw_count_badge(&ctx, (sw - 16) as f64,
                        ty as f64 + tab_h as f64 / 2.0, n, &m, &t);
                }
                self.hits.push(8, ty, sw - 16, tab_h, tab_action);
            }
            if self.detail.is_some() {
                self.draw_detail(&ctx, &m, &t, w, h);
                return;
            }
            if self.tab == Tab::Installed {
                // The Installed/Updates bodies render in the
                // main area below; the sidebar ends at the tabs.
                self.draw_installed(&ctx, &m, &t, w, h);
                return;
            }
            if self.tab == Tab::Updates {
                self.draw_updates(&ctx, &m, &t, w, h);
                return;
            }
            markhor_render::draw_text(&ctx, 16.0, (cat_top(&m) - 28) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "Categories");
            // v0.0.80: the category list scrolls in row
            // units (was truncated at the fold — most
            // sections unreachable). Clamp here so a
            // catalogue refresh or resize cannot strand
            // the offset past the end.
            let cats = self.categories();
            let cat_total = cats.len();
            let cat_max = (cat_total as i32 - cat_visible_rows(h, &m)).max(0);
            self.cat_scroll = self.cat_scroll.clamp(0, cat_max);
            let mut y = cat_top(&m);
            for cat in cats.into_iter().skip(self.cat_scroll as usize)
                .take(cat_visible_rows(h, &m) as usize) {
                let label = match cat.as_str() {
                    "all" => "All Packages".to_string(),
                    s => s.to_string(),
                };
                let st = self.tracker.state(&self.prev_hits, &format!("cat:{}", cat));
                if self.category == cat {
                    markhor_render::fill_rounded(&ctx, 8.0, y as f64, (sw - 16) as f64, cat_row_h(&m) as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(0.25));
                } else if st.hovered || st.pressed {
                    markhor_render::fill_rounded(&ctx, 8.0, y as f64, (sw - 16) as f64, cat_row_h(&m) as f64, m.selection_radius, markhor_appkit::hover_wash(st, &t).unwrap_or_else(|| t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::HOVER_WASH_ALPHA)));
                }
                if st.focused { let (rx, ry, rw, rh, rr) = markhor_appkit::focus_ring_geom_r(8.0, y as f64, (sw - 16) as f64, cat_row_h(&m) as f64, m.selection_radius, &m); markhor_appkit::stroke_focus_ring(&ctx, rx, ry, rw, rh, rr, &m, &t); }
                markhor_render::draw_text_box_vcenter(&ctx, 18.0, y as f64, (sw - 34) as f64, cat_row_h(&m) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &label, false);
                self.hits.push_kind(8, y, sw - 16, cat_row_h(&m), &format!("cat:{}", cat), HitKind::Plain);
                y += cat_pitch(&m);
            }
            self.paint_cat_scrollbar(&ctx, &m, &t, cat_total);
            // Main: search + list.
            let (px, pw) = content_pane(sw, w, &m);
            // v0.0.49: toolbar laid out right-aligned from
            // measured widths — the result count ellipsised
            // ("89820 r...") in its guessed 74px box, and
            // "Sort: Installed" in 118. The count is measured
            // at the widest plausible catalogue size so the
            // row does not jump as the filter changes.
            let result_count = self.visible().len();
            let count_label = if self.loading && self.catalogue.is_empty() { "Loading\u{2026}".to_string() } else { markhor_core::count_noun(result_count, "result", "results") };
            let (count_tw, _) = markhor_render::text_size(&ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &format!("{} results", self.catalogue.len().max(result_count).max(88888)));
            let count_w = count_tw.ceil() as i32 + m.spacing_xs;
            let refresh_w = markhor_appkit::button_width(&ctx, "Refresh", &m);
            let sort_w = ["Sort: Name", "Sort: Size", "Sort: Installed"]
                .iter().map(|l| markhor_appkit::button_width(&ctx, l, &m)).max().unwrap_or(118);
            let gap = m.spacing_sm;
            let clear_w = 34;
            let tb = browse_toolbar(px, pw, count_w,
                refresh_w, sort_w, gap, clear_w);
            let (search_w, sort_x, refresh_x, count_x) =
                (tb.search_w, tb.sort_x, tb.refresh_x, tb.count_x);
            {
                let log = format!("kind=browse win_w={} edge_pad={} px={} pw={} search_w={} sort_x={} sort_w={} refresh_x={} refresh_w={} count={} right={}",
                    w, m.content_edge_padding.max(0), px, pw, tb.search_w, tb.sort_x, tb.sort_w,
                    tb.refresh_x, tb.refresh_w,
                    tb.show_count as i32,
                    tb.refresh_x + tb.refresh_w);
                if log != self.geom_log {
                    println!("STORE_GEOM {}", log);
                    self.geom_log = log;
                }
            }
            field(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, px, 14, search_w, &self.query, self.query_c, self.focus_search, "Search packages", "field:search", &m, &t);
            if self.query_all_selected && !self.query.is_empty() {
                let (tw, _) = markhor_render::text_size(&ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &self.query);
                markhor_render::fill_rounded(&ctx, (px + 8) as f64, 18.0, (tw + 6.0).min((search_w - 16).max(0) as f64), 20.0, 4.0, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::TEXT_SELECTION_ALPHA));
            }
            if !self.query.is_empty() {
                btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, px + search_w + gap, 15, clear_w, "×", false, "search:clear", &m, &t);
            }
            let sort_label = ["Sort: Name", "Sort: Size", "Sort: Installed"][self.sort as usize];
            btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, sort_x, 15, tb.sort_w, sort_label, false, "sort:cycle", self.catalogue.is_empty(), &m, &t);
            btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, refresh_x, 15, tb.refresh_w, "Refresh", false, "refresh-cache", self.busy || self.loading, &m, &t);
            if tb.show_count {
                markhor_render::draw_text_box_vcenter(&ctx, count_x as f64, 14.0, count_w as f64, 28.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &count_label, false);
            }
            let row_h = list_row_h(&m);
            let (list_y, view_rows) = list_geometry(Tab::Browse, h, &m, self.detail_reserved());
            // Clamp before borrowing the catalogue for the list.
            let list_len = self.visible().len();
            let max_scroll = ((list_len as i32 - view_rows).max(0)) * row_h;
            self.scroll = self.scroll.clamp(0, max_scroll);
            let list = self.visible();
            if list.is_empty() {
                if self.loading {
                    // 2026-12-30: skeleton rows (icon + two
                    // text bars + pill) so the loading pane
                    // reads as a list arriving, not a blank
                    // page; spacing on the 12/16/20 scale.
                    markhor_render::draw_text_box(&ctx, px as f64, (list_y + 4) as f64, pw as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Loading catalogue\u{2026}", false);
                    markhor_render::draw_text_box(&ctx, px as f64, (list_y + 32) as f64, pw as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Reading the system package lists.", false);
                    for i in 0..6 {
                        let ry = list_y + 72 + i * (row_h + 4);
                        if ry + row_h > h - 48 { break; }
                        markhor_appkit::draw_skeleton_row(&ctx, px as f64, ry as f64, pw as f64, &t);
                    }
                } else if let Some(err) = self.load_error.clone() {
                    // Honest failure with the recovery in the
                    // pane itself (draw_empty's button is
                    // Refresh Catalogue = retry the load).
                    let hint = format!("{}. Check the system package lists, then retry.", err);
                    self.draw_empty(&ctx, "load-error", "Catalogue couldn't load", &hint, px, pw, (h / 2 - 40) as f64, &m, &t);
                } else {
                    self.draw_empty(&ctx, "browse", "No packages found", "Try a different search or category.", px, pw, (h / 2 - 40) as f64, &m, &t);
                }
            }
            // v0.0.79: clip rows to the list viewport —
            // the partial row at a pixel offset painted
            // over the toolbar above and the detail pane
            // below (each scene node repaints the body
            // clipped only to its own band).
            ctx.save().unwrap();
            ctx.rectangle((px - 6) as f64, list_y as f64,
                (pw + 12) as f64, (view_rows * row_h) as f64);
            ctx.clip();
            let skip = (self.scroll / row_h) as usize;
            for (vi, &idx) in list.iter().enumerate().skip(skip).take(view_rows as usize + 1) {
                // v0.0.79: row y from the position WITHIN
                // the viewport (vi - skip); the absolute
                // index pushed rows down as you scrolled.
                let ry = list_y + (vi - skip) as i32 * row_h - (self.scroll % row_h);
                if ry + row_h < list_y || ry > list_y + view_rows * row_h {
                    continue;
                }
                // Clone the row's fields (≤ view_rows+1 rows) so
                // icon/hit mutation does not fight the borrow.
                let p = self.catalogue[idx].clone();
                let is_inst = self.installed.contains(&p.name);
                let sel = self.selected.as_deref() == Some(p.name.as_str());
                if sel {
                    markhor_render::fill_rounded(&ctx, (px - 6) as f64, ry as f64, (pw + 12) as f64, (row_h - 6) as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
                } else if self.tracker.state(&self.prev_hits, &format!("pkg:{}", p.name)).hovered {
                    markhor_render::fill_rounded(&ctx, (px - 6) as f64, ry as f64, (pw + 12) as f64, (row_h - 6) as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::HOVER_WASH_ALPHA));
                }
                // R20: keyboard focus ring on the row itself
                // (Tab/nav landed here invisibly before).
                if self.tracker.state(&self.prev_hits, &format!("pkg:{}", p.name)).focused {
                    { let (rx, ry2, rw, rh, rr) = markhor_appkit::focus_ring_geom_r((px - 6) as f64, ry as f64, (pw + 12) as f64, (row_h - 6) as f64, m.selection_radius, &m); markhor_appkit::stroke_focus_ring(&ctx, rx, ry2, rw, rh, rr, &m, &t); }
                }
                if vi > skip {
                    markhor_render::set(&ctx, t.colors.c(&t.colors.border).with_alpha(0.45));
                    ctx.rectangle((px + 46) as f64, ry as f64, (pw - 46) as f64, 1.0);
                    let _ = ctx.fill();
                }
                self.icons.draw_icon(&ctx, "application-software", &p.name, px as f64, (ry + 6) as f64, 34.0);
                // Item M4: two-line row — each line's ink centred
                // in its half of the text block, the block centred
                // against the 34 px icon (centre ry+23).
                markhor_render::draw_text_box_vcenter(&ctx, (px + 46) as f64, ry as f64 + row_lines(&m, row_h).0, pane_text_w(pw, 190) as f64, row_lines(&m, row_h).1, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &p.name, false);
                markhor_render::draw_text_box_vcenter(&ctx, (px + 46) as f64, ry as f64 + row_lines(&m, row_h).2, pane_text_w(pw, 190) as f64, row_lines(&m, row_h).3, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("{} — {}", p.version, p.desc), false);
                let protected = is_inst && protected_package(&p.name);
                let (label, action, active) = if protected {
                    ("System", format!("protected:{}", p.name), false)
                } else if is_inst {
                    ("Remove", format!("remove:{}", p.name), false)
                } else {
                    ("Install", format!("install:{}", p.name), true)
                };
                btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, px + pw - 96, ry + 8, 96, label, active, &action, self.busy || protected, &m, &t);
                self.hits.push_kind(px - 6, ry, pane_text_w(pw, 110), row_h - 6, &format!("pkg:{}", p.name), HitKind::Plain);
            }
            ctx.restore().unwrap();
            self.paint_scrollbar(&ctx, &m, &t, list_len);
            if self.busy {
                let bw2 = pw - 130;
                markhor_render::fill_rounded(&ctx, px as f64, (h - 152) as f64, bw2 as f64, 8.0, m.radius_xs, t.colors.c(&t.colors.border).with_alpha(0.6));
                let pct = self.progress_pct.unwrap_or(0).min(100) as f64 / 100.0;
                if pct > 0.0 { markhor_render::fill_rounded(&ctx, px as f64, (h - 152) as f64, bw2 as f64 * pct, 8.0, m.radius_xs, t.colors.c(&t.colors.accent)); }
                btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, px + pw - 110, h - 162, 110, "Cancel", false, "pk:cancel", &m, &t);
            }
            if self.last_failed.is_some() && !self.busy {
                btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, px + pw - 110, h - 162, 110, "Retry", true, "pk:retry", &m, &t);
            }
            // Detail / status pane (only when reserved).
            let dy = h - 128;
            if self.detail_reserved() {
            markhor_appkit::draw_hairline_h(&ctx, px as f64, dy as f64, pw as f64, &t);
            if let Some(name) = &self.selected {
                if let Some(p) = self.catalogue.iter().find(|p| &p.name == name) {
                    // v0.0.128: boxed name + version line
                    // (was unbounded draw_text; a long
                    // package name/version ran past the
                    // window edge at narrow widths).
                    let name_line = format!("{} {}", p.name, p.version);
                    let (line_w, _) = markhor_render::text_size(&ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, &name_line);
                    let name_max = detail_name_max_w(pw);
                    let name_log = format!("line_w={} max_w={} x={} w={} pw={} chars={}",
                        line_w.round() as i32, name_max.round() as i32, px, w, pw,
                        name_line.chars().count());
                    if !self.detail_name_log.contains(&name_log) {
                        println!("STORE_DETAIL_NAME {}", name_log);
                        self.detail_name_log.push(name_log);
                    }
                    markhor_render::draw_text_box(&ctx, px as f64, (dy + 10) as f64, name_max, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &name_line, false);
                    markhor_render::draw_text_box(&ctx, px as f64, (dy + 34) as f64, pane_text_w(pw, 0) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("{} · {} · {}", section_group(&p.section), fmt_download(p.size), p.desc), false);
                    btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, px, dy + 62, 190, "Preview changes", false, "preview", &m, &t);
                }
            }
            }
            if !self.status.is_empty() && (!self.loading || !self.catalogue.is_empty()) {
                markhor_render::draw_text_box(&ctx, px as f64, (h - 30) as f64, pane_text_w(pw, 0) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.status, false);
            }
            self.draw_preview(&ctx, &m, &t);
        }
    }

    fn draw_detail(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, w: i32, h: i32) {
        let (px, pw) = content_pane(store_sw(m), w, m);
        let name = self.detail.clone().unwrap_or_default();
        btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, px, 14, 90, "‹ Back", false, "detail:back", m, t);
        let pkg = self.catalogue.iter().find(|p| p.name == name).cloned();
        // App identity first: many apps share one package.
        let inst_app = self.detail_app.as_ref()
            .and_then(|id| self.installed_apps.iter().find(|a| &a.entry.id == id).cloned())
            .or_else(|| self.installed_apps.iter().find(|a| a.pkg == name).cloned());
        let is_inst = self.installed.contains(&name) || inst_app.is_some();
        self.icons.draw_icon_app(ctx, inst_app.as_ref().map(|a| a.icon.as_str()).unwrap_or("application-software"), &name, "", px as f64, 58.0, 72.0);
        let title = inst_app.as_ref().map(|a| a.name.clone()).unwrap_or_else(|| name.clone());
        // v0.0.49: title/subtitle boxed to the content width
        // (unbounded draw_text clipped at the right edge).
        markhor_render::draw_text_box(ctx, (px + 88) as f64, 62.0, pane_text_w(pw, 88) as f64, &m.font_family, m.font_size + 8.0, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), &title, false);
        let (version, section, size) = pkg.as_ref().map(|p| (p.version.clone(), p.section.clone(), p.size)).unwrap_or_else(|| (inst_app.as_ref().map(|a| a.version.clone()).unwrap_or_default(), String::new(), 0));
        markhor_render::draw_text_box(ctx, (px + 88) as f64, 96.0, pane_text_w(pw, 88) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary),
            &format!("{} · version {} · {} · {} · {}", name, if version.is_empty() { "—" } else { &version }, if section.is_empty() { "Markhor".to_string() } else { section.clone() }, fmt_download(size), if inst_app.as_ref().map(|a| a.local).unwrap_or(false) { "Installed (part of Markhor)" } else if is_inst { "Installed" } else { "Not installed" }), false);
        // v0.0.197: bounded action row (exact at 980).
        let dg = store_detail_geom(px, pw, m);
        {
            let log = format!("kind=detail win_w={} edge_pad={} px={} pw={} a_x={} a_w={} b_x={} b_w={} preview_x={} preview_w={} card_w={} right={}",
                w, m.content_edge_padding.max(0), px, pw, dg.a_x, dg.a_w, dg.b_x, dg.b_w,
                dg.preview_x, dg.preview_w, dg.card_w,
                dg.preview_x + dg.preview_w);
            if log != self.geom_log {
                println!("STORE_GEOM {}", log);
                self.geom_log = log;
            }
        }
        // Contiguous actions (no hole where Remove would be);
        // protected packages explain themselves, no Remove.
        let mut slots: Vec<(&str, String, bool, bool)> = Vec::new();
        if is_inst {
            if let Some(a) = &inst_app {
                slots.push(("Open", format!("openapp:{}", a.entry.id), true, false));
            }
            if !protected_package(&name) {
                slots.push(("Remove", format!("remove:{}", name), false, self.busy));
            }
        } else {
            slots.push(("Install", format!("install:{}", name), true, self.busy));
        }
        slots.push(("Preview changes", "preview".into(), false, false));
        let positions = [(dg.a_x, dg.a_w), (dg.b_x, dg.b_w), (dg.preview_x, dg.preview_w)];
        for (i, (label, action, active, dis)) in slots.iter().enumerate() {
            let (x, w0) = positions[i.min(2)];
            let w0 = if *label == "Preview changes" { dg.preview_w.max(w0) } else { w0 };
            btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, ctx, x, 122, w0, label, *active, action, *dis, m, t);
        }
        if protected_package(&name) && is_inst {
            markhor_render::draw_text_box(ctx, px as f64, 162.0, pane_text_w(pw, 0) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Part of the system — the Store will not remove it (removing it would remove the desktop).", false);
        }
        if self.busy {
            markhor_render::fill_rounded(ctx, px as f64, 162.0, pane_text_w(pw, 130) as f64, 8.0, m.radius_xs, t.colors.c(&t.colors.border).with_alpha(0.6));
            let pct = self.progress_pct.unwrap_or(0).min(100) as f64 / 100.0;
            if pct > 0.0 { markhor_render::fill_rounded(ctx, px as f64, 162.0, pane_text_w(pw, 130) as f64 * pct, 8.0, m.radius_xs, t.colors.c(&t.colors.accent)); }
            btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, px + pw - 110, 152, 110, "Cancel", false, "pk:cancel", m, t);
        }
        let long = self.detail_desc.get(&name).cloned().unwrap_or_default();
        let desc = pkg.as_ref().map(|p| if long.trim().is_empty() { p.desc.clone() } else { format!("{}. {}", p.desc, long.trim()) }).unwrap_or_else(|| "No catalogue description on this machine.".into());
        markhor_render::draw_text(ctx, px as f64, 192.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "About");
        markhor_render::draw_text_multiline(ctx, px as f64, 218.0, pane_text_w(pw, 0) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &desc, 6, false);
        // Screenshots: apt/AppStream here carries none — honest placeholder.
        markhor_render::draw_text(ctx, px as f64, 330.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Screenshots");
        markhor_render::fill_rounded(ctx, px as f64, 358.0, dg.card_w as f64, 150.0, m.radius_lg, t.colors.c(&t.colors.surface).with_alpha(0.7));
        markhor_render::draw_text_multiline(ctx, (px + 16) as f64, 400.0, dg.card_text_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "No screenshots in the local package metadata for this package.", 3, false);
        // Phase 4 Information section (real apt metadata).
        if let Some(info) = self.detail_info.get(&name) {
            if !info.is_empty() && h > 560 {
                markhor_render::draw_text(ctx, px as f64, 524.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Information");
                let mut iy = 548.0;
                for (k, v) in info {
                    if iy > (h - 48) as f64 {
                        break;
                    }
                    markhor_render::draw_text_box(ctx, px as f64, iy, 140.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), k, false);
                    markhor_render::draw_text_box(ctx, (px + 148) as f64, iy, pane_text_w(pw, 148) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), v, false);
                    iy += 22.0;
                }
            }
        }
        if self.last_failed.is_some() && !self.busy {
            btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, px + pw - 110, 152, 110, "Retry", true, "pk:retry", m, t);
        }
        if !self.status.is_empty() {
            markhor_render::draw_text_box(ctx, px as f64, (h - 30) as f64, pane_text_w(pw, 0) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.status, false);
        }
        self.draw_preview(ctx, m, t);
    }

    /// Item I4: the Installed tab — every installed GUI app
    /// with its package version + installed size, Open and
    /// Remove actions.
    fn draw_installed(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, w: i32, h: i32) {
        let (px, pw) = content_pane(store_sw(m), w, m);
        markhor_render::draw_text_box(ctx, px as f64, 16.0, pane_text_w(pw, 0) as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), "Installed", false);
        markhor_render::draw_text_box_vcenter(ctx, px as f64, heading_sub_y(m) as f64, pane_text_w(pw, 0) as f64, 20.0, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("{} applications · from the system .desktop set ∩ installed packages (dpkg)", self.installed_apps.len()), false);
        let row_h = list_row_h(&m);
        let (list_y, view_rows) = list_geometry(Tab::Installed, h, m, false);
        let max_scroll = ((self.installed_apps.len() as i32 - view_rows).max(0)) * row_h;
        self.scroll = self.scroll.clamp(0, max_scroll);
        if self.installed_apps.is_empty() {
            self.draw_empty(ctx, "installed", "No installed applications found", "No .desktop entry on this machine is owned by an installed package.", px, pw, (h / 2 - 40) as f64, m, t);
        }
        let apps = self.installed_apps.clone();
        ctx.save().unwrap();
        ctx.rectangle((px - 6) as f64, list_y as f64,
            (pw + 12) as f64, (view_rows * row_h) as f64);
        ctx.clip();
        let skip = (self.scroll / row_h) as usize;
        for (vi, a) in apps.iter().enumerate().skip(skip).take(view_rows as usize + 1) {
            let ry = list_y + (vi - skip) as i32 * row_h - (self.scroll % row_h);
            if ry + row_h < list_y || ry > h - 30 {
                continue;
            }
            if self.tracker.state(&self.prev_hits, &format!("app:{}", a.entry.id)).focused {
                { let (rx, ry2, rw, rh, rr) = markhor_appkit::focus_ring_geom_r((px - 6) as f64, ry as f64, (pw + 12) as f64, (row_h - 6) as f64, m.selection_radius, &m); markhor_appkit::stroke_focus_ring(ctx, rx, ry2, rw, rh, rr, &m, &t); }
            }
            if self.tracker.state(&self.prev_hits, &format!("app:{}", a.entry.id)).hovered {
                markhor_render::fill_rounded(ctx, (px - 6) as f64, ry as f64, (pw + 12) as f64, (row_h - 6) as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::HOVER_WASH_ALPHA));
            }
            self.icons.draw_icon_app(ctx, &a.icon, &a.name, "", px as f64, (ry + 6) as f64, 34.0);
            markhor_render::draw_text_box_vcenter(ctx, (px + 46) as f64, ry as f64 + row_lines(m, row_h).0, pane_text_w(pw, 300) as f64, row_lines(m, row_h).1, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &a.name, false);
            let sub = if a.local {
                format!("{} {} · part of Markhor", a.pkg, a.version)
            } else if a.size_kb >= 1024 {
                format!("{} {} · {:.1} MB on disk", a.pkg, a.version, a.size_kb as f64 / 1024.0)
            } else {
                format!("{} {} · {} KB on disk", a.pkg, a.version, a.size_kb)
            };
            markhor_render::draw_text_box_vcenter(ctx, (px + 46) as f64, ry as f64 + row_lines(m, row_h).2, pane_text_w(pw, 300) as f64, row_lines(m, row_h).3, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &sub, false);
            btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, px + pw - 204, ry + 8, 96, "Open", false, &format!("openapp:{}", a.entry.id), m, t);
            if protected_package(&a.pkg) {
                btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, ctx, px + pw - 96, ry + 8, 96, "System", false, &format!("protected:{}", a.pkg), true, m, t);
            } else {
                btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, ctx, px + pw - 96, ry + 8, 96, "Remove", false, &format!("remove:{}", a.pkg), self.busy, m, t);
            }
            self.hits.push_kind(px - 6, ry, pane_text_w(pw, 220), row_h - 6, &format!("app:{}", a.entry.id), HitKind::Plain);
        }
        ctx.restore().unwrap();
        self.paint_scrollbar(ctx, m, t, apps.len());
        if !self.status.is_empty() {
            markhor_render::draw_text_box(ctx, px as f64, (h - 30) as f64, pane_text_w(pw, 0) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.status, false);
        }
        self.draw_preview(ctx, m, t);
    }

    /// Item I4: the Updates tab — Refresh (PackageKit
    /// RefreshCache), the upgradable list old → new, Update
    /// All + per-package update.
    fn draw_updates(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, w: i32, h: i32) {
        let (px, pw) = content_pane(store_sw(m), w, m);
        markhor_render::draw_text_box(ctx, px as f64, 16.0, pane_text_w(pw, 0) as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), "Updates", false);
        let state = match self.updates_state {
            1 => "Refreshing via PackageKit…".to_string(),
            2 if self.updates.is_empty() => format!("Up to date · checked via {}", self.updates_source),
            2 => format!("{} update(s) available · via {}", self.updates.len(), self.updates_source),
            _ => "Not checked yet".to_string(),
        };
        // v0.0.185: buttons grow to their measured
        // labels (fixed 100/108 ellipsised "Update
        // All" at font_size 17); floors keep the
        // default geometry exact.
        let refresh_w = markhor_appkit::button_width(ctx, "Refresh", m).max(100);
        let all_w = if self.updates.is_empty() { 0 } else {
            markhor_appkit::button_width(ctx, "Update All", m).max(108)
        };
        let btns_w = refresh_w + if all_w > 0 { all_w + 12 } else { 0 };
        // v0.0.197: header buttons bounded to the pane.
        let (urx, urw, uax, uaw) =
            updates_header_geom(pw, refresh_w, all_w, 12);
        markhor_render::draw_text_box_vcenter(ctx, px as f64, heading_sub_y(m) as f64, pane_text_w(pw, btns_w.min(pw.max(0)) + 52) as f64, 20.0, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &state, false);
        btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, ctx, px + urx, 12, urw, "Refresh", false, "upd:refresh", self.updates_state == 1 || self.busy, m, t);
        if !self.updates.is_empty() {
            btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, ctx, px + uax, 12, uaw, "Update All", true, "upd:all", self.busy, m, t);
        }
        let row_h = list_row_h(&m);
        let (list_y, view_rows) = list_geometry(Tab::Updates, h, m, false);
        let max_scroll = ((self.updates.len() as i32 - view_rows).max(0)) * row_h;
        self.scroll = self.scroll.clamp(0, max_scroll);
        if self.updates_state == 2 && self.updates.is_empty() {
            self.draw_empty(ctx, "updates", "Everything is up to date", "No package on this machine has a newer version available.", px, pw, (h / 2 - 40) as f64, m, t);
        }
        let updates = self.updates.clone();
        ctx.save().unwrap();
        ctx.rectangle((px - 6) as f64, list_y as f64,
            (pw + 12) as f64, (view_rows * row_h) as f64);
        ctx.clip();
        let skip = (self.scroll / row_h) as usize;
        for (vi, u) in updates.iter().enumerate().skip(skip).take(view_rows as usize + 1) {
            let ry = list_y + (vi - skip) as i32 * row_h - (self.scroll % row_h);
            if ry + row_h < list_y || ry > h - 30 {
                continue;
            }
            if self.tracker.state(&self.prev_hits, &format!("pkg:{}", u.name)).focused {
                { let (rx, ry2, rw, rh, rr) = markhor_appkit::focus_ring_geom_r((px - 6) as f64, ry as f64, (pw + 12) as f64, (row_h - 6) as f64, m.selection_radius, &m); markhor_appkit::stroke_focus_ring(ctx, rx, ry2, rw, rh, rr, &m, &t); }
            }
            if self.tracker.state(&self.prev_hits, &format!("pkg:{}", u.name)).hovered {
                markhor_render::fill_rounded(ctx, (px - 6) as f64, ry as f64, (pw + 12) as f64, (row_h - 6) as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::HOVER_WASH_ALPHA));
            }
            self.icons.draw_icon(ctx, "application-software", &u.name, px as f64, (ry + 6) as f64, 34.0);
            markhor_render::draw_text_box_vcenter(ctx, (px + 46) as f64, ry as f64 + row_lines(&m, row_h).0, pane_text_w(pw, 190) as f64, row_lines(&m, row_h).1, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &u.name, false);
            markhor_render::draw_text_box_vcenter(ctx, (px + 46) as f64, ry as f64 + row_lines(&m, row_h).2, pane_text_w(pw, 190) as f64, row_lines(&m, row_h).3, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("{} → {}", u.old, u.new), false);
            btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, ctx, px + pw - 96, ry + 8, 96, "Update", true, &format!("upd:one:{}", u.name), self.busy, m, t);
            self.hits.push_kind(px - 6, ry, pane_text_w(pw, 110), row_h - 6, &format!("pkg:{}", u.name), HitKind::Plain);
        }
        ctx.restore().unwrap();
        self.paint_scrollbar(ctx, m, t, updates.len());
        if !self.status.is_empty() {
            markhor_render::draw_text_box(ctx, px as f64, (h - 30) as f64, pane_text_w(pw, 0) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.status, false);
        }
        self.draw_preview(ctx, m, t);
    }

    fn request_remove(&mut self, name: &str) {
        if protected_package(name) {
            self.status = format!("{} is part of the system and will not be removed by the Store", name);
            println!("STORE_REMOVE_REFUSED pkg={} protected=1", name);
            self.draw(); return;
        }
        match simulate("remove", name) {
            Ok(sim) => {
                let protected = protected_removals(&sim);
                if !protected.is_empty() {
                    self.status = format!(
                        "Removing {} would also remove system package(s): {} — refused",
                        name,
                        protected.join(", ")
                    );
                    println!("STORE_REMOVE_REFUSED pkg={} protected_cascade={}", name, protected.join(","));
                    self.draw();
                    return;
                }
                let mut changes = preview_changes(&sim);
                // Removals first: the sheet shows 7 lines, and
                // what disappears matters more than installs.
                changes.sort_by_key(|l| !l.starts_with("Remv "));
                let apps: Vec<String> = self.installed_apps.iter()
                    .filter(|a| a.pkg == name).map(|a| a.name.clone()).collect();
                let mut lines = vec![format!("apt would make {} change(s):", changes.len())];
                lines.extend(changes.iter().take(7).cloned());
                if changes.len() > 7 { lines.push(format!("…and {} more (Preview changes shows every one)", changes.len() - 7)); }
                if apps.len() > 1 {
                    lines.push(format!("This package also provides: {}", apps.join(", ")));
                }
                lines.push("You will be asked for your password.".into());
                self.confirm = Some(ConfirmSheet {
                    title: format!("Remove {}?", name), lines,
                    confirm_label: "Remove".into(), destructive: true,
                    pending: PendingAction::Remove(name.to_string()) });
                println!("STORE_REMOVE_CONFIRM pkg={} changes={}", name, changes.len());
            }
            Err(e) => {
                self.status = format!("Cannot remove {}: {}", name, e);
                println!("STORE_REMOVE_REFUSED pkg={} error={}", name, e);
            }
        }
        self.draw();
    }

    fn draw_confirm(&mut self, ctx: &cairo::Context, m: &Metrics, t: &Theme) {
        let Some(c) = self.confirm.clone() else { return };
        let (w, h) = (self.w, self.h);
        markhor_render::paint_scrim(ctx, 0.0, 0.0, w as f64, h as f64);
        let bw = 560.min((w - 32).max(300));
        let pitch = (m.dense_row_height.max(20)) as f64;
        let bh = (128.0 + c.lines.len() as f64 * pitch) as i32; // r300fix5 footer gap
        let bh = bh.min((h - 24).max(200));
        let (bx, by) = ((w - bw) / 2, ((h - bh) / 2).max(8));
        markhor_render::fill_rounded(ctx, bx as f64, by as f64, bw as f64, bh as f64, m.radius_xl, t.colors.c(&t.colors.background));
        markhor_render::stroke_rounded(ctx, bx as f64, by as f64, bw as f64, bh as f64, m.radius_xl, t.colors.c(&t.colors.border), 1.0);
        markhor_render::draw_text_box(ctx, (bx + 24) as f64, (by + 20) as f64, (bw - 48) as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &c.title, false);
        for (i, line) in c.lines.iter().enumerate() {
            let y = by as f64 + 56.0 + i as f64 * pitch;
            if y + pitch > (by + bh - 64) as f64 { break; } // 16 above Cancel
            markhor_render::draw_text_box_vcenter(ctx, (bx + 24) as f64, y, (bw - 48) as f64, pitch, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), line, false);
        }
        self.hits.push_kind(bx, by, bw, bh, "confirm:sheet", HitKind::Plain);
        btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, bx + bw - 236, by + bh - 48, 104, "Cancel", false, "confirm:no", m, t);
        btn(&self.tracker, &self.prev_hits, &mut self.hits, ctx, bx + bw - 124, by + bh - 48, 100, &c.confirm_label, true, "confirm:yes", m, t);
        let _ = c.destructive;
    }

    fn start_updates_refresh(&mut self) {
        if self.updates_state == 1 {
            return;
        }
        self.updates_state = 1;
        self.status = "Refreshing package lists via PackageKit…".into();
        let tx = self.pk_tx.clone();
        std::thread::spawn(move || pk_updates_thread(tx));
        self.draw();
    }

    fn start_update(&mut self, names: Vec<String>) {
        if self.busy {
            self.status = "Another transaction is already running".into();
            self.draw();
            return;
        }
        self.busy = true;
        let ids: Vec<String> = self
            .updates
            .iter()
            .filter(|u| names.contains(&u.name))
            .map(|u| u.id.clone())
            .collect();
        self.status = format!("Requesting update of {} via PackageKit…", names.join(", "));
        let tx = self.pk_tx.clone();
        std::thread::spawn(move || pk_update_thread(names, ids, tx));
        self.draw();
    }

    fn open_pkg_menu(&mut self, name: &str, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        self.menu_pkg = Some(name.to_string());
        let is_inst = self.installed.contains(name);
        let mut items = Vec::new();
        if is_inst {
            // Open only when a .desktop entry exists for it.
            if self.menu_app.is_some() || self.installed_apps.iter().any(|a| a.pkg == name) {
                items.push(MenuItem::new("Open", "ctx:open"));
            }
            if protected_package(name) {
                items.push(MenuItem::disabled("Remove (system package)", "ctx:remove"));
            } else {
                items.push(MenuItem::new("Remove…", "ctx:remove"));
            }
        } else {
            items.push(MenuItem::new("Install", "ctx:install"));
        }
        items.push(MenuItem::new("View Details", "ctx:detail"));
        items.push(MenuItem::new("Preview Changes", "ctx:preview"));
        self.menu.open(&self.conn, x, y, items);
        println!("STORE_MENU pkg={}", name);
    }

    fn store_menu_action(&mut self, action: &str) {
        let Some(name) = self.menu_pkg.clone() else { return };
        match action {
            "ctx:install" => {
                self.selected = Some(name.clone());
                self.start_pk("install", &name);
            }
            "ctx:remove" => {
                self.selected = Some(name.clone());
                self.request_remove(&name);
                return;
            }
            "ctx:open" => {
                let app = self.menu_app.as_ref()
                    .and_then(|id| self.installed_apps.iter().find(|a| &a.entry.id == id))
                    .or_else(|| self.installed_apps.iter().find(|a| a.pkg == name));
                if let Some(a) = app {
                    if markhor_core::apps::launch_entry(&a.entry, &[], &[], "markhor-store").is_ok() {
                        println!("STORE_OPEN_APP app={} pkg={}", a.entry.id, name);
                    }
                }
            }
            "ctx:detail" => { self.act(&format!("pkg:{}", name)); return; }
            "ctx:preview" => {
                self.selected = Some(name);
                self.act("preview");
                return;
            }
            _ => {}
        }
        self.draw();
    }

    /// Install gate: simulate first. An install that would
    /// REMOVE other packages (conflicts) or cannot be
    /// simulated must not go straight to PackageKit — the
    /// user confirms the removals, and a protected cascade
    /// is refused outright (same rule as remove).
    fn start_pk(&mut self, action: &str, name: &str) {
        if action == "install" && !self.busy {
            if !valid_package_name(name) {
                self.status = format!("Not a valid package name: {}", name);
                self.draw();
                return;
            }
            match simulate("install", name) {
                Ok(sim) => {
                    let protected = protected_removals(&sim);
                    if !protected.is_empty() {
                        self.status = format!(
                            "Installing {} would remove system package(s): {} — refused",
                            name,
                            protected.join(", ")
                        );
                        println!("STORE_INSTALL_REFUSED pkg={} protected_cascade={}", name, protected.join(","));
                        self.draw();
                        return;
                    }
                    let mut changes = preview_changes(&sim);
                    let removals = changes.iter().filter(|l| l.starts_with("Remv ")).count();
                    if removals > 0 {
                        changes.sort_by_key(|l| !l.starts_with("Remv "));
                        let mut lines = vec![format!(
                            "Installing {} would REMOVE {} package(s) ({} change(s) total):",
                            name,
                            removals,
                            changes.len()
                        )];
                        lines.extend(changes.iter().take(7).cloned());
                        if changes.len() > 7 {
                            lines.push(format!("…and {} more (Preview changes shows every one)", changes.len() - 7));
                        }
                        lines.push("You will be asked for your password.".into());
                        self.confirm = Some(ConfirmSheet {
                            title: format!("Install {}?", name),
                            lines,
                            confirm_label: "Install".into(),
                            destructive: true,
                            pending: PendingAction::Install(name.to_string()),
                        });
                        println!("STORE_INSTALL_CONFIRM pkg={} removals={}", name, removals);
                        self.draw();
                        return;
                    }
                }
                Err(e) => {
                    self.status = format!("Cannot install {}: {}", name, e);
                    println!("STORE_INSTALL_REFUSED pkg={} error={}", name, e);
                    self.draw();
                    return;
                }
            }
        }
        self.start_pk_confirmed(action, name);
    }

    fn start_pk_confirmed(&mut self, action: &str, name: &str) {
        if action == "remove" && protected_package(name) {
            self.status = format!("{} is part of the system and will not be removed by the Store", name);
            println!("STORE_REMOVE_REFUSED pkg={} protected=1", name);
            self.draw(); return;
        }
        if self.busy {
            self.status = "Another transaction is already running".into();
            self.draw();
            return;
        }
        self.busy = true;
        self.progress_pct = None;
        self.last_failed = Some((action.to_string(), name.to_string()));
        self.status = format!("Requesting {} of {} via PackageKit…", action, name);
        let tx = self.pk_tx.clone();
        let action = action.to_string();
        let name = name.to_string();
        std::thread::spawn(move || pk_transact(&action, name, tx));
        self.draw();
    }

    fn act(&mut self, action: &str) {
        if action == "about" {
            markhor_core::apps::launch(&["markhor-settings".into(), "--about-app".into(), "markhor-store".into()]);
            return;
        }
        if action == "confirm:no" || action == "confirm:sheet" {
            if action == "confirm:no" { self.confirm = None; println!("STORE_CONFIRM_NO"); }
        } else if action == "confirm:yes" {
            if let Some(c) = self.confirm.take() {
                match c.pending {
                    PendingAction::Remove(n) => { self.start_pk("remove", &n); return; }
                    PendingAction::Install(n) => { self.start_pk_confirmed("install", &n); return; }
                    PendingAction::UpdateAll(names) => { self.start_update(names); return; }
                }
            }
        } else if let Some(n) = action.strip_prefix("protected:") {
            self.status = format!("{} is part of the system and will not be removed by the Store", n);
        } else if let Some(id) = action.strip_prefix("app:") {
            if let Some(a) = self.installed_apps.iter().find(|a| a.entry.id == id).cloned() {
                self.detail_app = Some(id.to_string());
                self.act(&format!("pkg:{}", a.pkg));
                return;
            }
        } else if action == "preview:close" {
            self.preview = None;
            self.preview_scroll = 0;
            println!("STORE_PREVIEW_CLOSE");
        } else if action == "preview:sheet" {
            // Sheet body: swallow the click.
        } else if action == "detail:back" {
            self.preview = None;
            self.detail = None; self.detail_app = None;
            println!("STORE_DETAIL_BACK");
        } else if action == "search:clear" {
            self.query.clear(); self.query_c = 0; self.scroll = 0;
            println!("STORE_SEARCH count={}", self.visible().len());
        } else if action == "sort:cycle" {
            self.sort = (self.sort + 1) % 3; self.scroll = 0;
            println!("STORE_SORT mode={}", self.sort);
        } else if action == "refresh-cache" {
            // Same threaded load as startup (also the Retry
            // button in the load-error state): the window
            // froze for the whole dump before.
            self.status = if self.catalogue.is_empty() {
                "Loading package catalogue…".into()
            } else {
                "Refreshing package catalogue…".into()
            };
            self.start_load();
            println!("STORE_REFRESH started");
        } else if action == "pk:cancel" {
            pk_cancel_current();
            self.status = "Cancelling transaction…".into();
        } else if action == "pk:retry" {
            if let Some((a, n)) = self.last_failed.take() { self.start_pk(&a, &n); return; }
        } else if action == "copy-name" {
            if let Some(n) = self.selected.clone().or_else(|| self.detail.clone()) {
                self.clip.set_text(&self.conn, &n);
                self.status = "Package name copied".into();
            }
        } else if action == "focus-search" {
            self.tab = Tab::Browse; self.detail = None; self.focus_search = true;
            self.tracker.focused = Some("field:search".into());
        } else if let Some(tb) = action.strip_prefix("tab:") {
            self.tab = match tb {
                "installed" => Tab::Installed,
                "updates" => Tab::Updates,
                _ => Tab::Browse,
            };
            self.scroll = 0;
            self.detail = None;
            self.preview = None;
            println!("STORE_TAB {}", tb);
            self.focus_search = self.tab == Tab::Browse && self.focus_search;
            if self.tab == Tab::Updates && self.updates_state == 0 {
                self.start_updates_refresh();
                return;
            }
        } else if action == "upd:refresh" {
            self.updates_state = 0;
            self.start_updates_refresh();
            return;
        } else if action == "upd:all" {
            let names: Vec<String> = self.updates.iter().map(|u| u.name.clone()).collect();
            if !names.is_empty() {
                let mut lines = vec![format!("{} package(s) will be updated:", names.len())];
                lines.extend(self.updates.iter().take(7).map(|u| format!("{}  {} → {}", u.name, u.old, u.new)));
                if names.len() > 7 { lines.push(format!("…and {} more", names.len() - 7)); }
                lines.push("You will be asked for your password. Save your work first.".into());
                self.confirm = Some(ConfirmSheet { title: "Update all packages?".into(), lines,
                    confirm_label: "Update All".into(), destructive: false,
                    pending: PendingAction::UpdateAll(names) });
                println!("STORE_UPDATE_ALL_CONFIRM count={}", self.updates.len());
                self.draw();
            }
            return;
        } else if let Some(n) = action.strip_prefix("upd:one:") {
            // Same confirmation as Update All (it went
            // straight to PackageKit before).
            let n = n.to_string();
            let line = self
                .updates
                .iter()
                .find(|u| u.name == n)
                .map(|u| format!("{}  {} → {}", u.name, u.old, u.new))
                .unwrap_or_else(|| n.clone());
            self.confirm = Some(ConfirmSheet {
                title: format!("Update {}?", n),
                lines: vec![
                    line,
                    "You will be asked for your password. Save your work first.".into(),
                ],
                confirm_label: "Update".into(),
                destructive: false,
                pending: PendingAction::UpdateAll(vec![n]),
            });
            self.draw();
            return;
        } else if let Some(pkg) = action.strip_prefix("openapp:") {
            // App id, never package (every Markhor app shares
            // pkg=markhor; package lookup opened Calculator).
            if let Some(a) = self.installed_apps.iter().find(|a| a.entry.id == pkg)
                .or_else(|| self.installed_apps.iter().find(|a| a.pkg == pkg && self.installed_apps.iter().filter(|x| x.pkg == pkg).count() == 1)) {
                if markhor_core::apps::launch_entry(&a.entry, &[], &[], "markhor-store").is_ok() {
                    self.status = format!("Opened {}", a.name);
                    println!("STORE_OPEN_APP app={} pkg={}", a.entry.id, a.pkg);
                } else {
                    self.status = format!("Could not open {} — see the notification for the error", a.name);
                }
            }
        } else if let Some(c) = action.strip_prefix("cat:") {
            self.category = c.to_string();
            self.scroll = 0;
            println!("STORE_CATEGORY cat={} count={}", c, self.visible().len());
        } else if let Some(n) = action.strip_prefix("pkg:") {
            if self.detail_app.as_ref().map(|id| !self.installed_apps.iter().any(|a| &a.entry.id == id && a.pkg == n)).unwrap_or(false) {
                self.detail_app = None;
            }
            self.selected = Some(n.to_string());
            self.detail = Some(n.to_string());
            self.preview = None;
            if !self.detail_desc.contains_key(n) {
                let (tx, rx) = std::sync::mpsc::channel();
                self.detail_rx = Some(rx);
                let name = n.to_string();
                std::thread::spawn(move || {
                    let (d, info) = long_description(&name);
                    let _ = tx.send((name, d, info));
                });
            }
            println!("STORE_DETAIL pkg={}", n);
        } else if let Some(n) = action.strip_prefix("install:") {
            let n = n.to_string();
            self.selected = Some(n.clone());
            self.start_pk("install", &n);
            return;
        } else if let Some(n) = action.strip_prefix("remove:") {
            let n = n.to_string();
            self.selected = Some(n.clone());
            self.request_remove(&n);
            return;
        } else {
            match action {
                "field:search" => { self.focus_search = true; self.tracker.focused = Some(action.into()); }
                "search:clear" => { self.query.clear(); self.query_c = 0; self.focus_search = true; }
                "preview" => {
                    if let Some(name) = self.selected.clone().or_else(|| self.detail.clone()) {
                        let is_inst = self.installed.contains(&name);
                        let sim = match simulate(if is_inst { "remove" } else { "install" }, &name) {
                            Ok(v) => v,
                            Err(e) => {
                                self.status = format!("Preview {}: {}", name, e);
                                println!("STORE_PREVIEW_ERROR pkg={} error={}", name, e);
                                self.draw();
                                return;
                            }
                        };
                        let changes = preview_changes(&sim);
                        let max_off = (changes.len() as i32 - PREVIEW_ROWS).max(0);
                        self.status = if changes.is_empty() {
                            format!("Preview {}: no changes (or simulation unavailable)", name)
                        } else {
                            format!("Preview {}: {} change(s) — scroll the sheet to see every one", name, changes.len())
                        };
                        println!("STORE_PREVIEW pkg={} changes={} max={}", name, changes.len(), max_off);
                        self.preview = Some((name, changes));
                        self.preview_scroll = 0;
                        self.last_preview_scroll = std::time::Instant::now();
                    }
                }
                _ => {}
            }
        }
        self.draw();
    }

    fn key(&mut self, detail: u8, state: u16) {
        if state & (64 | 4) != 0 {
            match decode_key(detail, 0) {
                Some(Key::Char('a')) if self.focus_search => {
                    self.query_all_selected = true;
                    self.query_c = self.query.chars().count();
                    self.draw();
                }
                Some(Key::Char('f')) => self.act("focus-search"),
                Some(Key::Char('c')) => self.act("copy-name"),
                Some(Key::Char('r')) => self.act("refresh-cache"),
                _ => {}
            }
            return;
        }
        if detail == 23 {
            if let Some(action) = self.tracker.tab(&self.hits, state & 1 != 0) {
                self.focus_search = action == "field:search";
            }
            self.draw();
            return;
        }
        let Some(key) = decode_key(detail, state) else { return };
        if matches!(key, Key::Enter | Key::Char(' ')) {
            if let Some(action) = self.tracker.focused.clone() {
                if !action.starts_with("field:") {
                    self.act(&action);
                    return;
                }
            }
        }
        // R20: arrow/Page/Home/End list navigation. Tab only
        // ever reached the visible rows' hits, so a keyboard
        // user could not scroll the 90k catalogue at all.
        // Down/Up also work from the search field (macOS);
        // Home/End stay text-cursor keys while typing.
        if self.confirm.is_none() && self.preview.is_none() && self.detail.is_none() {
            let m = self.theme.metrics.clone();
            let (_, view_rows) = list_geometry(self.tab, self.h, &m, self.detail_reserved());
            let delta = match key {
                Key::Down => Some(1i64),
                Key::Up => Some(-1),
                Key::PageDown => Some(view_rows.max(1) as i64),
                Key::PageUp => Some(-(view_rows.max(1) as i64)),
                Key::Home if !self.focus_search => Some(i64::MIN / 2),
                Key::End if !self.focus_search => Some(i64::MAX / 2),
                _ => None,
            };
            if let Some(delta) = delta {
                let names: Vec<String> = match self.tab {
                    Tab::Browse => self.visible().iter()
                        .map(|&i| self.catalogue[i].name.clone()).collect(),
                    Tab::Installed => self.installed_apps.iter()
                        .map(|a| a.entry.id.clone()).collect(),
                    Tab::Updates => self.updates.iter()
                        .map(|u| u.name.clone()).collect(),
                };
                let cur = self.selected.as_ref()
                    .and_then(|s| names.iter().position(|n| n == s));
                if let Some(idx) = nav_index(cur, names.len(), delta) {
                    let name = names[idx].clone();
                    self.scroll = reveal_scroll(self.scroll, idx, view_rows, list_row_h(&m));
                    self.tracker.focused = Some(if self.tab == Tab::Installed {
                        format!("app:{}", name)
                    } else { format!("pkg:{}", name) });
                    if self.tab != Tab::Installed { self.selected = Some(name); }
                    println!("STORE_NAV idx={} total={}", idx, names.len());
                }
                self.draw();
                return;
            }
        }
        if key == Key::Escape {
            if self.confirm.is_some() { self.act("confirm:no"); }
            else if self.preview.is_some() { self.act("preview:close"); }
            else if self.detail.is_some() { self.act("detail:back"); } else { self.act("search:clear"); }
            return;
        }
        if !self.focus_search {
            return;
        }
        if self.query_all_selected {
            self.query_all_selected = false;
            match key {
                Key::Backspace | Key::Delete => {
                    self.query.clear(); self.query_c = 0; self.scroll = 0;
                    println!("STORE_SEARCH query= count={}", self.visible().len());
                    self.draw(); return;
                }
                Key::Char(_) => { self.query.clear(); self.query_c = 0; }
                _ => {}
            }
        }
        if edit_line(&mut self.query, &mut self.query_c, &key) {
            self.scroll = 0;
            let n = self.visible().len(); println!("STORE_SEARCH query={} count={}", self.query, n);
            self.draw();
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 3 && args[1] == "--search" {
        let catalogue = match load_catalogue_result() {
            Ok((pkgs, _)) => pkgs,
            Err(e) => {
                println!("STORE_SEARCH_ERROR {}", e);
                std::process::exit(1);
            }
        };
        let hits = search_catalogue(&catalogue, &args[2]);
        for p in &hits {
            println!("{} {} — {}", p.name, p.version, p.desc);
        }
        println!("STORE_SEARCH_OK matches={}", hits.len());
        return;
    }
    if args.len() == 3 && args[1] == "--preview" {
        match simulate("install", &args[2]) {
            Ok(sim) => {
                let changes = preview_changes(&sim);
                for line in &changes { println!("{}", line); }
                println!("STORE_PREVIEW_OK changes={}", changes.len());
            }
            Err(e) => {
                eprintln!("STORE_PREVIEW_ERROR pkg={} {}", args[2], e);
                std::process::exit(1);
            }
        }
        return;
    }
    if args.len() == 2 && args[1] == "--installed" {
        // Item I4 proof surface: the Installed tab's data.
        let apps = load_installed_apps();
        for a in &apps {
            println!("{} | pkg={} version={} size_kb={} local={}", a.name, a.pkg, a.version, a.size_kb, a.local);
        }
        println!("STORE_INSTALLED_OK count={}", apps.len());
        return;
    }
    if args.len() == 2 && args[1] == "--updates" {
        // Item I4 proof surface: refresh + upgradable list via
        // the same worker the Updates tab uses.
        let (tx, rx) = std::sync::mpsc::channel();
        pk_updates_thread(tx);
        match rx.recv() {
            Ok(PkMsg::UpdatesList(list, source)) => {
                for u in &list {
                    println!("{} {} -> {}", u.name, u.old, u.new);
                }
                println!("STORE_UPDATES_OK count={} source={}", list.len(), source);
            }
            _ => println!("STORE_UPDATES_FAIL no response"),
        }
        return;
    }
    let (conn, win, w, h) = markhor_appkit::open_window_sized("markhor-store", "Markhor Store", "MARKHOR_STORE_GEOMETRY", (110, 70, 940, 620), markhor_appkit::WindowSize::new(560, 400));
    let _ = conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().event_mask(
        EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION
            | EventMask::KEY_PRESS | EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY
            | EventMask::ENTER_WINDOW | EventMask::LEAVE_WINDOW));
    let theme = LiveTheme::new();
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let (pk_tx, pk_rx) = std::sync::mpsc::channel();
    // v0.0.16: paint the loading state BEFORE the catalogue
    // load (apt-cache dumpavail over ~90k packages takes
    // seconds); the window used to sit mapped and BLACK for
    // the whole load — the v0.0.16 audit's app-store shot.
    let catalogue: Vec<Pkg> = Vec::new();
    let installed: HashSet<String> = HashSet::new();
    let installed_apps: Vec<InstalledApp> = Vec::new();
    let pk_ok = std::path::Path::new("/run/dbus/system_bus_socket").exists();
    let mut app = Store {
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        conn,
        win,
        w,
        h,
        theme,
        hits: Hits::default(),
        prev_hits: Hits::default(),
        tracker: HoverTracker::new(),
        last_caret_draw: std::time::Instant::now(),
        catalogue,
        installed,
        category: "all".into(),
        query: String::new(),
        query_c: 0,
        focus_search: false,
        query_all_selected: false,
        confirm: None,
        detail_app: None,
        menu_app: None,
        selected: None,
        scroll: 0,
        sb_drag: None,
        last_scroll: std::time::Instant::now(),
        cat_scroll: 0,
        cat_sb_drag: None,
        last_cat_scroll: std::time::Instant::now(),
        preview: None,
        preview_scroll: 0,
        preview_sb_drag: None,
        last_preview_scroll: std::time::Instant::now(),
        status: "Loading package catalogue…".into(),
        busy: false,
        pk_rx,
        pk_tx,
        tab: Tab::Browse,
        installed_apps,
        updates: Vec::new(),
        updates_state: 0,
        updates_source: String::new(),
        menu,
        menu_pkg: None,
        categories: Vec::new(),
        last_busy_poll: std::time::Instant::now(),
        loading: true,
        load_rx: None,
        load_error: None,
        load_started: None,
        sort: 0,
        detail: None,
        detail_desc: std::collections::HashMap::new(),
        detail_info: std::collections::HashMap::new(),
        detail_rx: None,
        progress_pct: None,
        last_failed: None,
        vis_cache: Vec::new(),
        vis_key: String::new(),
        clip,
        detail_name_log: Vec::new(),
        empty_log: String::new(),
        geom_log: String::new(),
        scene: markhor_render::scene::Scene::new(),
        hits_painted: false,
    };
    // Start the load BEFORE the first paint so it overlaps
    // it; the skeleton (or provisional cache, when it lands)
    // is the first frame either way.
    app.start_load();
    app.draw();
    let _ = app.conn.flush();
    println!("STORE_LOADING");
    // Item N5: publish the global-menu tree to the panel.
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![("Refresh Catalogue".into(), "refresh-cache".into()), ("Refresh Updates".into(), "upd:refresh".into()), ("Update All".into(), "upd:all".into())]),
        ("Edit".into(), vec![("Find".into(), "focus-search".into()), ("Copy Package Name".into(), "copy-name".into()), ("Clear Search".into(), "search:clear".into())]),
        ("View".into(), vec![("Browse".into(), "tab:browse".into()), ("Installed".into(), "tab:installed".into()), ("Updates".into(), "tab:updates".into()), ("Cycle Sort".into(), "sort:cycle".into()), ("Back".into(), "detail:back".into())]),
        ("Help".into(), vec![("About Store".into(), "about".into())]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    loop {
        if app.poll_load(pk_ok) {
            app.draw();
        }
        if let Some(rx) = &app.detail_rx {
            if let Ok((name, desc, info)) = rx.try_recv() {
                app.detail_info.insert(name.clone(), info);
                app.detail_desc.insert(name, desc);
                app.detail_rx = None;
                app.draw();
            }
        }
        if app.theme.poll() {
            app.icons.set_theme(&app.theme.theme.icon_theme.clone());
            app.draw();
        }
        // v0.0.16: while a transaction runs, poll dpkg state
        // once a second and redraw on change — the Browse row
        // flips as soon as dpkg commits, instead of waiting for
        // PackageKit's Finished (observed ~30 s later). `busy`
        // still gates new transactions until Finished.
        if app.busy && app.last_busy_poll.elapsed() >= std::time::Duration::from_secs(1) {
            app.last_busy_poll = std::time::Instant::now();
            let now_installed = installed_set();
            if now_installed != app.installed {
                app.installed = now_installed;
                println!("STORE_ROW_REFRESH source=busy-poll");
                app.draw();
            }
        }
        while let Ok(msg) = app.pk_rx.try_recv() {
            match msg {
                PkMsg::Progress(s) => app.status = s,
                PkMsg::ProgressPct(pct) => { app.progress_pct = Some(pct); app.status = format!("Transaction {}%…", pct); }
                PkMsg::Done(s) => {
                    app.status = s;
                    app.busy = false;
                    app.progress_pct = None;
                    app.last_failed = None;
                    app.vis_key.clear();
                    app.installed = installed_set();
                    // Row state first, redraw, then the heavier
                    // installed-apps rescan (v0.0.16).
                    app.draw();
                    app.installed_apps = load_installed_apps();
                    println!("STORE_PK_DONE");
                    // A completed update changes the list.
                    if app.updates_state == 2 {
                        app.updates_state = 0;
                        app.start_updates_refresh();
                    }
                }
                PkMsg::Failed(s) => {
                    // Item N1(b): a failed transaction is NEVER
                    // silent — the exact PackageKit/polkit error
                    // text goes to the status line verbatim, to
                    // stdout and to the log, and stays until the
                    // next action replaces it.
                    println!("STORE_PK_FAILED {}", s);
                    markhor_core::log("markhor-store", &format!("STORE_PK_FAILED {}", s));
                    app.status = format!("Failed: {}", s);
                    app.busy = false;
                }
                PkMsg::UpdatesList(list, source) => {
                    app.updates = list;
                    app.updates_source = source;
                    app.updates_state = 2;
                    app.status = format!("Updates checked via {}", app.updates_source);
                    println!("STORE_UPDATES_LISTED count={} source={}", app.updates.len(), app.updates_source);
                }
            }
            app.draw();
        }
        // Caret blink: redraw at most every caret_blink_ms/2
        // while the search field is focused (poll sleeps 20 ms).
        let blink = app.theme.metrics.caret_blink_ms;
        if app.focus_search && blink > 0 && app.last_caret_draw.elapsed() >= std::time::Duration::from_millis((blink / 2).max(1)) {
            app.last_caret_draw = std::time::Instant::now();
            app.draw();
        }
        let Some(event) = markhor_appkit::poll_event(&app.conn) else { continue };
        app.clip.handle_event(&app.conn, &event);
        if app.menu.is_open() {
            match app.menu.handle_event(&app.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    app.store_menu_action(&a);
                    let _ = app.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Closed | markhor_appkit::menu::Outcome::Consumed => {
                    app.draw();
                    let _ = app.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Ignored => {}
            }
        }
        // Item N5: panel global-menu activation.
        if let Some(action) = markhor_appkit::appmenu::action_for(&app.conn, &menubar, &event) {
            app.act(&action);
            let _ = app.conn.flush();
            continue;
        }
        match event {
            Event::Expose(e) => {
                if e.window == app.win {
                    app.scene.note_expose(e.x as i32, e.y as i32, e.width as i32, e.height as i32);
                    if e.count == 0 {
                        app.draw();
                    }
                }
            }
            Event::ConfigureNotify(e) => {
                if e.window == app.win {
                    // v0.0.59: NW bit-gravity means a shrink sends no
                    // expose; redraw on the size change itself (the
                    // block diff presents only what moved).
                    let resized = app.w != e.width as i32 || app.h != e.height as i32;
                    app.w = e.width as i32;
                    app.h = e.height as i32;
                    if resized {
                        app.draw();
                    }
                }
            }
            Event::ButtonPress(e) => {
                if e.detail == 4 || e.detail == 5 {
                    // v0.0.79: wheel over the list only
                    // (was anywhere in the window —
                    // toolbar, sidebar and detail page
                    // included), clamped at both ends
                    // (was clamped only at the top, the
                    // offset accumulating past the end).
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    let sw = store_sw(&app.theme.metrics);
                    let (list_y, view_rows) = list_geometry(app.tab, app.h, &app.theme.metrics, app.detail_reserved());
                    let (ppx, ppy, ppw, pph) = preview_panel(sw.min(app.w), app.w, app.h, &app.theme.metrics);
                    if app.preview.is_some() && x >= ppx && x < ppx + ppw
                        && y >= ppy && y < ppy + pph {
                        // v0.0.101: wheel over the Preview
                        // sheet scrolls its changes only
                        // (3 rows/notch), clamped both ends.
                        let total = app.preview.as_ref().map(|(_, c)| c.len()).unwrap_or(0);
                        let max_off = (total as i32 - PREVIEW_ROWS).max(0);
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * app.theme.metrics.scroll_factor()) as i32;
                        app.preview_scroll = (app.preview_scroll + delta).clamp(0, max_off);
                        app.last_preview_scroll = std::time::Instant::now();
                        println!("STORE_PREVIEW_SCROLL offset={} max={}", app.preview_scroll, max_off);
                        app.draw();
                    } else if app.detail.is_none() && app.tab == Tab::Browse
                        && x < sw && y >= cat_top(&app.theme.metrics)
                        && y < cat_top(&app.theme.metrics) + (cat_visible_rows(app.h, &app.theme.metrics) - 1) * cat_pitch(&app.theme.metrics) + cat_row_h(&app.theme.metrics) {
                        // v0.0.80: wheel over the category
                        // sidebar scrolls the categories
                        // (3 rows/notch, same scroll_factor
                        // convention as the list), clamped
                        // at both ends.
                        let total = app.categories().len();
                        let max_off = (total as i32 - cat_visible_rows(app.h, &app.theme.metrics)).max(0);
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * app.theme.metrics.scroll_factor()) as i32;
                        app.cat_scroll = (app.cat_scroll + delta).clamp(0, max_off);
                        app.last_cat_scroll = std::time::Instant::now();
                        println!("STORE_CAT_SCROLL offset={} max={}", app.cat_scroll, max_off);
                        app.draw();
                    } else if app.detail.is_none() && x >= sw
                        && y >= list_y && y < list_y + view_rows * list_row_h(&app.theme.metrics) {
                        let total = app.list_total();
                        let max_off = (total as i32 - view_rows).max(0) * list_row_h(&app.theme.metrics);
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * 26.0 * app.theme.metrics.scroll_factor()) as i32;
                        app.scroll = (app.scroll + delta).clamp(0, max_off);
                        app.last_scroll = std::time::Instant::now();
                        println!("STORE_SCROLL offset={} max={}", app.scroll, max_off);
                        app.draw();
                    }
                } else if e.detail == 3 {
                    if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                        if let Some(id) = action.strip_prefix("app:") {
                            if let Some(a) = app.installed_apps.iter().find(|a| a.entry.id == id).cloned() {
                                app.menu_app = Some(id.to_string());
                                app.detail_app = Some(id.to_string());
                                app.selected = Some(a.pkg.clone());
                                app.open_pkg_menu(&a.pkg, e.root_x as i32, e.root_y as i32);
                            }
                        } else if let Some(n) = action.strip_prefix("pkg:") {
                            let n = n.to_string();
                            app.menu_app = None;
                            app.selected = Some(n.clone());
                            app.open_pkg_menu(&n, e.root_x as i32, e.root_y as i32);
                        }
                    }
                    app.draw();
                } else if e.detail == 1
                    && app.preview_scrollbar_press(e.event_x as i32, e.event_y as i32) {
                    // v0.0.101: Preview gutter before page hits.
                } else if e.detail == 1
                    && app.cat_scrollbar_press(e.event_x as i32, e.event_y as i32) {
                    // v0.0.80: category gutter before row hits.
                } else if e.detail == 1
                    && app.scrollbar_press(e.event_x as i32, e.event_y as i32) {
                    // v0.0.79: scrollbar gutter before row hits.
                } else if e.detail == 1 {
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    app.tracker.pointer = Some((x, y));
                    match app.hits.at(x, y) {
                        // List-row selection stays on press.
                        Some(action) if action.starts_with("pkg:") || action.starts_with("app:") => app.act(&action),
                        Some(action) => {
                            if !action.starts_with("field:") { app.tracker.focused = None; }
                            if app.tracker.on_press(&app.hits, x, y) { app.draw(); }
                        }
                        None => {}
                    }
                }
            }
            Event::ButtonRelease(e) => {
                // v0.0.79: release ends the scrollbar drag
                // wherever the pointer is.
                if e.detail == 1 && app.preview_sb_drag.is_some() {
                    let (_, _, _, _, max_off) = app.preview_sb_drag.take().unwrap();
                    app.last_preview_scroll = std::time::Instant::now();
                    println!("STORE_PREVIEW_SB_DRAG_END offset={} max={}", app.preview_scroll, max_off);
                    app.draw();
                } else if e.detail == 1 && app.cat_sb_drag.is_some() {
                    let (_, _, _, _, max_off) = app.cat_sb_drag.take().unwrap();
                    app.last_cat_scroll = std::time::Instant::now();
                    println!("STORE_CAT_SB_DRAG_END offset={} max={}", app.cat_scroll, max_off);
                    app.draw();
                } else if e.detail == 1 && app.sb_drag.is_some() {
                    let (_, _, _, _, max_off) = app.sb_drag.take().unwrap();
                    app.last_scroll = std::time::Instant::now();
                    println!("STORE_SB_DRAG_END offset={} max={}", app.scroll, max_off);
                    app.draw();
                } else if e.detail == 1 {
                    if let Some(action) = app.tracker.on_release(&app.hits, e.event_x as i32, e.event_y as i32) {
                        println!("CONTROL_ACTIVATE app=store action={}", action);
                        app.act(&action);
                    } else {
                        app.draw();
                    }
                }
            }
            Event::MotionNotify(e) => {
                // v0.0.101: Preview thumb drag, live 1:1.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.preview_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_preview_scroll = std::time::Instant::now();
                    if next != app.preview_scroll {
                        app.preview_scroll = next;
                        println!("STORE_PREVIEW_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                // v0.0.80: category thumb drag, live 1:1.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.cat_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_cat_scroll = std::time::Instant::now();
                    if next != app.cat_scroll {
                        app.cat_scroll = next;
                        println!("STORE_CAT_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                // v0.0.79: list thumb drag, live 1:1.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_scroll = std::time::Instant::now();
                    if next != app.scroll {
                        app.scroll = next;
                        println!("STORE_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                let changed = app.tracker.on_motion(&app.hits, e.event_x as i32, e.event_y as i32);
                app.tracker.busy = app.busy || app.loading;
                app.tracker.apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                if changed { app.draw(); }
            }
            Event::LeaveNotify(e) => {
                if e.event == app.win && app.tracker.on_leave() { app.draw(); }
            }
            Event::KeyPress(e) => app.key(e.detail, u16::from(e.state)),
            _ => {}
        }
        let _ = app.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyboard_nav_index_and_reveal() {
        assert_eq!(nav_index(None, 0, 1), None);
        assert_eq!(nav_index(None, 10, 1), Some(0));
        assert_eq!(nav_index(None, 10, -1), Some(9));
        assert_eq!(nav_index(Some(9), 10, 1), Some(9));
        assert_eq!(nav_index(Some(3), 10, 5), Some(8));
        assert_eq!(nav_index(Some(3), 10, i64::MAX / 2), Some(9));
        assert_eq!(nav_index(Some(99), 10, 1), Some(0));
        // Reveal: row 20 (h 52) in a 10-row view from top.
        assert_eq!(reveal_scroll(0, 20, 10, 52), 11 * 52);
        assert_eq!(reveal_scroll(11 * 52, 20, 10, 52), 11 * 52);
        assert_eq!(reveal_scroll(11 * 52, 2, 10, 52), 2 * 52);
    }

    #[test]
    fn package_name_and_protected_cascade() {
        assert!(valid_package_name("hello"));
        assert!(valid_package_name("libstdc++6:amd64"));
        assert!(valid_package_name("g++-12"));
        assert!(!valid_package_name("-oDPkg::Pre-Invoke=evil"));
        assert!(!valid_package_name("--force-yes"));
        assert!(!valid_package_name("Hello"));
        assert!(!valid_package_name("a b"));
        assert!(!valid_package_name(""));
        assert!(simulate("install", "-oProxy::x").is_err());
        let sim = "Inst foo (1.0 Debian:12 [amd64])\nRemv markhor [0.1.4]\nRemv hello [2.10]\nRemv systemd [252]\n";
        assert_eq!(protected_removals(sim), ["markhor", "systemd"]);
        assert!(protected_removals("Inst hello (2.10)\n").is_empty());
    }

    #[test]
    fn pk_wait_times_out_on_silence() {
        // A silent PackageKit must error at the deadline,
        // not hang the busy state forever.
        let (_tx, rx) = std::sync::mpsc::channel::<zbus::Message>();
        let err = pk_next(&rx, pk_deadline(0), "Resolve")
            .unwrap_err();
        assert!(err.contains("timed out"), "{}", err);
        drop(_tx);
        assert!(pk_next(&rx, pk_deadline(5), "Resolve")
            .unwrap().is_none(), "closed stream is None");
    }

    #[test]
    fn stale_cache_parses_for_provisional_and_bounded_cmd_times_out() {
        let pkgs = parse_catalogue(
            "Package: alpha\nVersion: 1.0\nSection: utils\nSize: 10\nDescription: Alpha pkg\n\n"
                .lines().map(|l| l.to_string()));
        let tsv = catalogue_to_tsv(&pkgs, "oldstamp");
        // Stamp-checked read refuses it; provisional read serves it.
        assert!(catalogue_from_tsv(&tsv, "newstamp").is_none());
        let any = catalogue_from_tsv_any(&tsv).unwrap();
        assert_eq!(any.len(), 1);
        assert_eq!(any[0].name, "alpha");
        assert!(catalogue_from_tsv_any("not a cache\nalpha\t1\tutils\t1\tx\n").is_none());
        // A wedged command is an error, never an endless load.
        let err = run_bounded("sleep", &["5"], 0).unwrap_err();
        assert!(err.contains("timed out"), "err={err}");
        assert!(run_bounded("definitely-not-a-real-program-xyz", &[], 1).is_err());
    }

    #[test]
    fn catalogue_stream_parse_matches_line_parse() {
        let dump = "Package: alpha\nVersion: 1.0\nSection: utils\nSize: 10\nDescription: Alpha\n long description\n more\n\nPackage: beta\nVersion: 2.0\nDescription: Beta\n\n";
        let a = parse_catalogue(dump.lines().map(|l| l.to_string()));
        let b = parse_catalogue_stream(std::io::Cursor::new(dump.as_bytes()));
        assert_eq!(a.len(), 2);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].name, "alpha");
        assert_eq!(b[0].desc, "Alpha");
        assert_eq!(b[1].version, "2.0");
    }

    #[test]
    fn catalogue_parse_and_stamp_cache_roundtrip() {
        let dump = "Package: beta\nVersion: 2.0\nSection: net\nSize: 2048\nDescription: Beta tool\n long text that must not be kept\n .\n more\n\nPackage: alpha\nVersion: 1.0\nSection: utils\nSize: 1024\nDescription: Alpha\ttabbed\n\nPackage: beta\nVersion: 9.9\nSection: net\nSize: 4096\nDescription: duplicate archive\n";
        let pkgs = parse_catalogue(dump.lines().map(|l| l.to_string()));
        assert_eq!(pkgs.len(), 2, "duplicate archive stanza dropped");
        assert_eq!(pkgs[0].name, "alpha");
        assert_eq!((pkgs[1].version.as_str(), pkgs[1].size), ("9.9", 4096), "R134 newest stanza wins");
        let tsv = catalogue_to_tsv(&pkgs, "abc123");
        let back = catalogue_from_tsv(&tsv, "abc123").unwrap();
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].desc, "Alpha tabbed", "tabs cannot break rows");
        assert_eq!(back[1].section, "net");
        // apt update / install changes the stamp: stale
        // cache is refused, never served.
        assert!(catalogue_from_tsv(&tsv, "different").is_none());
        assert!(catalogue_from_tsv("", "abc123").is_none());
        assert!(catalogue_from_tsv("markhor-store-catalogue\t1\tabc123\n", "abc123").is_none());
    }

    #[test]
    fn list_scrollbar_geometry_and_drag_math() {
        // 980x620 window. Browse: list_y 58, 7 whole
        // rows above the detail pane, track x=966 y=58
        // h=378 (large pitch 54), page = 378 px. A
        // catalogue-scale list (89,820) floors the thumb
        // at 28 px; max offset (89820-7)*54.
        // Installed/Updates: list_y 66, 9 rows, h=486.
        assert_eq!(list_geometry(Tab::Browse, 620, &markhor_theme::Metrics::default(), true), (58, 7));
        assert_eq!(list_geometry(Tab::Installed, 620, &markhor_theme::Metrics::default(), true), (66, 9));
        assert_eq!(list_geometry(Tab::Updates, 620, &markhor_theme::Metrics::default(), true), (66, 9));
        assert!(list_scrollbar(980, 620, Tab::Browse, 7, 0, &markhor_theme::Metrics::default(), true).is_none());
        assert!(list_scrollbar(980, 620, Tab::Browse, 0, 0, &markhor_theme::Metrics::default(), true).is_none());
        let max = (89820 - 7) * 54;
        let sb = list_scrollbar(980, 620, Tab::Browse, 89820, 0, &markhor_theme::Metrics::default(), true).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (966, 58, 378));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (58, 28, max, 378));
        // Grab at thumb centre (grab=14): no jump, half
        // travel (+168) lands at half the offset, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(72, 14, 58, 378, 28, max), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(247, 14, 58, 378, 28, max), max / 2);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(422, 14, 58, 378, 28, max), max);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 14, 58, 378, 28, max), max);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 14, 58, 378, 28, max), 0);
        let end = list_scrollbar(980, 620, Tab::Browse, 89820, max, &markhor_theme::Metrics::default(), true).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 58 + 378);
        // Track click pages one viewport, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(424, 58, 378, 0, max, 378, false), 378);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(66, 58, 378, max / 2, max, 378, false), max / 2 - 378);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(247, 58, 378, 0, max, 378, true), max / 2);
        // Category sidebar: sidebar pitch 32, 14 visible
        // rows in a 620 px window, track x=190 y=144
        // h=444.
        assert_eq!(cat_visible_rows(620, &markhor_theme::Metrics::default()), 14);
        assert!(cat_scrollbar(200, 620, 14, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(cat_scrollbar(200, 620, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let csb = cat_scrollbar(200, 620, 142, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((csb.track_x, csb.track_y, csb.track_h), (190, 144, 444));
        assert_eq!(csb.max_off, 128);
        assert_eq!(csb.page, 14);
        let cend = cat_scrollbar(200, 620, 142, 128, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(cend.thumb_y + cend.thumb_h, 144 + 444);
        // Installed tab geometry with a short overflow.
        let sb = list_scrollbar(980, 620, Tab::Installed, 29, 0, &markhor_theme::Metrics::default(), true).unwrap();
        assert_eq!((sb.track_y, sb.track_h, sb.max_off, sb.page), (66, 486, 20 * 54, 486));
    }

    #[test]
    fn preview_changes_uncapped_and_sheet_geometry() {
        // v0.0.101: 18 Inst + 2 Remv interleaved with
        // other simulation lines. The old GUI kept the
        // first 4; the old CLI counted Inst only.
        let mut sim = String::from("Reading package lists... Done\n");
        for i in 1..=18 {
            sim.push_str(&format!("Inst dep-{i:02} (1.0 Ubuntu:24.04/noble [amd64])\n"));
            if i == 5 { sim.push_str("Remv old-a [1.0]\nConf dep-05 (1.0)\n"); }
            if i == 12 { sim.push_str("Remv old-b [2.0]\n"); }
        }
        sim.push_str("18 upgraded, 18 newly installed.\n");
        let changes = preview_changes(&sim);
        assert_eq!(changes.len(), 20);
        assert_eq!(changes[4], "Inst dep-05 (1.0 Ubuntu:24.04/noble [amd64])");
        assert_eq!(changes[5], "Remv old-a [1.0]");
        assert!(changes[19].starts_with("Inst dep-18"));
        assert!(preview_changes("no changes here\n").is_empty());
        // Sheet in a 980x620 window, sidebar 200: panel
        // x=220 w=740, head 40 + 8*24 + 12 = 244 tall
        // (dense pitch 24), y=620-34-244=342; track
        // x=946 y=382 h=192.
        assert_eq!(preview_panel(200, 980, 620, &markhor_theme::Metrics::default()), (220, 342, 740, 244));
        assert!(preview_scrollbar(200, 980, 620, 8, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = preview_scrollbar(200, 980, 620, 20, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (946, 382, 192));
        assert_eq!((sb.max_off, sb.page), (12, 8));
        let end = preview_scrollbar(200, 980, 620, 20, 12, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 382 + 192);
    }

    #[test]
    fn cli_search_is_uncapped_and_matches_name_or_desc() {
        // v0.0.96: 25 name matches + 3 description-only
        // matches + 2 non-matches. The old CLI returned the
        // first 10 name matches and reported matches=10.
        let mk = |name: &str, desc: &str| Pkg {
            name: name.into(), version: "1.0".into(), section: "misc".into(),
            size: 0, desc: desc.into(),
        };
        let mut catalogue: Vec<Pkg> = (1..=25)
            .map(|i| mk(&format!("firefox-addon-{i:02}"), "add-on"))
            .collect();
        catalogue.push(mk("unrelated-a", "nothing here"));
        catalogue.push(mk("desc-hit-1", "works with Firefox"));
        catalogue.push(mk("desc-hit-2", "FIREFOX theme"));
        catalogue.push(mk("desc-hit-3", "a firefox wrapper"));
        catalogue.push(mk("unrelated-b", "nothing either"));
        let hits = search_catalogue(&catalogue, "FireFox");
        assert_eq!(hits.len(), 28);
        assert_eq!(hits[10].name, "firefox-addon-11");
        assert_eq!(hits[24].name, "firefox-addon-25");
        assert_eq!(hits[27].name, "desc-hit-3");
        assert!(search_catalogue(&catalogue, "no-such-thing").is_empty());
    }

    #[test]
    fn r134_debian_version_cmp_and_newest_dedup() {
        use std::cmp::Ordering::*;
        // Each pair verified against dpkg --compare-versions.
        assert_eq!(deb_version_cmp("1.0~beta1", "1.0"), Less);
        assert_eq!(deb_version_cmp("1:0.5", "2.0"), Greater);
        assert_eq!(deb_version_cmp("1.0-1", "1.0-2"), Less);
        assert_eq!(deb_version_cmp("1.0a", "1.0.1"), Less);
        assert_eq!(deb_version_cmp("1.09", "1.1"), Greater);
        assert_eq!(deb_version_cmp("2.7.2+dfsg-1", "2.7.2-1"), Greater);
        assert_eq!(deb_version_cmp("1.0", "1.0-0"), Equal);
        let lines = ["Package: foo", "Version: 1.0", "Description: old", "",
                     "Package: foo", "Version: 2.0", "Description: new", "",
                     "Package: foo", "Version: 1.5", "Description: mid", ""]
            .iter().map(|s| s.to_string());
        let pkgs = parse_catalogue(lines);
        assert_eq!(pkgs.len(), 1);
        assert_eq!(pkgs[0].version, "2.0");
        assert_eq!(pkgs[0].desc, "new");
    }

    #[test]
    fn detail_name_bound_geometry() {
        // Default 980-wide window, sidebar 200:
        // px=220, pw=740; the name line ellipsises
        // into 740, ending at 960, 20 before the
        // right edge — same box as the description.
        assert_eq!(detail_name_max_w(740), 740.0);
        assert_eq!(220.0 + detail_name_max_w(740), 960.0);
        // Narrow 560-wide window: pw=320, box ends
        // at 540, still 20 before the edge;
        // degenerate widths clamp at zero.
        assert_eq!(detail_name_max_w(320), 320.0);
        assert_eq!(220.0 + detail_name_max_w(320), 540.0);
        assert_eq!(detail_name_max_w(0), 0.0);
        assert_eq!(detail_name_max_w(-40), 0.0);
    }

    #[test]
    fn store_empty_state_pane_bounded() {
        let m = markhor_theme::Metrics::default();
        assert_eq!(m.store_empty_max_width, 600);
        // Default 980 wide: px=220, pw=740. The empty
        // box keeps the old 600 px width, centred on
        // the pane (220+370; the old (px+w)/2=600 sat
        // 10 px right of centre).
        let g = store_empty_geom(220, 740, &m);
        assert_eq!((g.cx, g.w), (590, 600));
        // Narrow 700 wide: pw=460, the empty box is
        // pane-bounded instead of the fixed 600 px
        // box (160..760) clipping past the pane
        // (220..680), still centred.
        let g = store_empty_geom(220, 460, &m);
        assert_eq!((g.cx, g.w), (450, 460));
        // Neighbour clamps: row/state text widths and
        // the search field never go negative; the
        // default search width is unchanged.
        assert_eq!(pane_text_w(740, 190), 550);
        assert_eq!(pane_text_w(460, 300), 160);
        assert_eq!(pane_text_w(100, 300), 0);
        assert_eq!(pane_text_w(-40, 0), 0);
        // Toolbar: exact at default (count shown);
        // narrow/font 17 drops the count so the
        // search field stays usable; degenerate
        // widths clamp at 0 with no overlap.
        let tb = browse_toolbar(220, 740, 95, 75, 125, 8, 34);
        assert!(tb.show_count);
        assert_eq!((tb.search_w, tb.sort_x, tb.refresh_x,
                    tb.count_x), (379, 649, 782, 865));
        let tb = browse_toolbar(220, 460, 150, 95, 165, 8, 34);
        assert!(!tb.show_count);
        assert!(tb.search_w >= SEARCH_MIN_W, "{tb:?}");
        assert_eq!(220 + tb.search_w + 8 + 34 + 8, tb.sort_x);
        // v0.0.197: degenerate widths shrink
        // proportionally instead of collapsing the
        // field to 0 / painting Sort over the sidebar.
        let tb = browse_toolbar(220, 100, 150, 95, 165, 8, 34);
        assert!(tb.search_w > 0 && tb.sort_x >= 220
                && tb.refresh_x + tb.refresh_w <= 320,
                "{tb:?}");
        // Heading sub line: exact 38 at default,
        // below the grown heading at font_size 17.
        assert_eq!(heading_sub_y(&m), 38);
        let mut big = m.clone();
        big.font_size = 17.0;
        // R218: heading token drives the heading;
        // text scaling sets it to font_size + 2.
        big.heading_font_size = 19.0;
        assert!(heading_sub_y(&big) > 38);
        // Invariant sweep: empty box inside the pane,
        // centred on it, capped at the token, never
        // negative; text widths clamped at 0.
        for px in [0, 220] {
            for pw in (-40..=900).step_by(7) {
                let g = store_empty_geom(px, pw, &m);
                let bound = pw.max(0);
                assert_eq!(g.w,
                           m.store_empty_max_width.min(bound),
                           "px={px} pw={pw} {g:?}");
                assert_eq!(g.cx, px + bound / 2,
                           "px={px} pw={pw} {g:?}");
                assert!(g.cx - g.w / 2 >= px
                        && g.cx + g.w / 2 <= px + bound,
                        "px={px} pw={pw} {g:?}");
                for inset in [0, 88, 190, 260, 300] {
                    assert_eq!(pane_text_w(pw, inset),
                               (pw - inset).max(0),
                               "pw={pw} inset={inset}");
                }
            }
        }
    }
    #[test]
    fn store_toolbar_detail_window_bounded() {
        let m = markhor_theme::Metrics::default();
        assert_eq!(m.store_detail_card_max_width, 300);
        // Toolbar exact at default 980 (px=220,
        // pw=740): count shown, measured widths kept.
        let tb = browse_toolbar(220, 740, 95, 75, 125, 8, 34);
        assert_eq!((tb.search_w, tb.sort_x, tb.sort_w,
                    tb.refresh_x, tb.refresh_w, tb.count_x,
                    tb.show_count),
                   (379, 649, 125, 782, 75, 865, true));
        // Narrow 480 (pw=240) at font_size 17
        // measured widths: search/Sort/Refresh shrink
        // proportionally inside the pane, Sort clear
        // of the sidebar, right edge exact.
        let tb = browse_toolbar(220, 240, 150, 95, 165, 8, 34);
        assert!(!tb.show_count);
        assert!(tb.search_w > 0 && tb.sort_w > 0
                && tb.refresh_w > 0, "{tb:?}");
        assert_eq!(220 + tb.search_w + 8 + 34 + 8, tb.sort_x);
        assert_eq!(tb.sort_x + tb.sort_w + 8, tb.refresh_x);
        assert_eq!(tb.refresh_x + tb.refresh_w, 460);
        // Detail exact at default 980: fixed offsets
        // and the 300 px card unchanged.
        let dg = store_detail_geom(220, 740, &m);
        assert_eq!((dg.a_x, dg.a_w, dg.b_x, dg.b_w,
                    dg.preview_x, dg.preview_w,
                    dg.card_w, dg.card_text_w),
                   (308, 96, 412, 96, 516, 150, 300, 268));
        // Narrow 480: row inside the pane (Preview
        // changes reachable, right edge 460), card
        // pane-bounded.
        let dg = store_detail_geom(220, 240, &m);
        assert!(dg.a_w > 0 && dg.b_w > 0
                && dg.preview_w > 0, "{dg:?}");
        assert!(dg.a_x >= 220 && dg.b_x > dg.a_x
                && dg.preview_x > dg.b_x, "{dg:?}");
        assert_eq!(dg.preview_x + dg.preview_w, 460);
        assert_eq!((dg.card_w, dg.card_text_w), (240, 208));
        // Updates header exact when it fits, bounded
        // when measured widths exceed the pane.
        assert_eq!(updates_header_geom(740, 100, 108, 12),
                   (520, 100, 632, 108));
        let (rx, rw, ax, aw) =
            updates_header_geom(240, 130, 150, 12);
        assert_eq!(rx, 0);
        assert!(rw > 0 && aw > 0 && ax + aw == 240);
        assert_eq!(updates_header_geom(240, 100, 0, 12),
                   (140, 100, 240, 0));
        // Invariant sweep: toolbar and detail row
        // never paint/hit past the pane, never
        // negative, no overlap, at any width.
        for pw in (-40..=900).step_by(7) {
            let tb = browse_toolbar(220, pw, 150, 95, 165, 8, 34);
            let bound = 220 + pw.max(0);
            assert!(tb.search_w >= 0 && tb.sort_w >= 0
                    && tb.refresh_w >= 0, "pw={pw} {tb:?}");
            if pw >= 58 {
                assert!(tb.sort_x >= 220
                        && tb.refresh_x >= tb.sort_x
                        && tb.refresh_x + tb.refresh_w <= bound,
                        "pw={pw} {tb:?}");
            }
            let dg = store_detail_geom(220, pw, &m);
            assert!(dg.a_w >= 0 && dg.b_w >= 0
                    && dg.preview_w >= 0
                    && dg.card_w >= 0
                    && dg.card_text_w >= 0, "pw={pw} {dg:?}");
            assert!(dg.preview_x + dg.preview_w <= bound.max(308),
                    "pw={pw} {dg:?}");
            assert!(dg.card_w <= pw.max(0), "pw={pw} {dg:?}");
            let (rx, rw, ax, aw) =
                updates_header_geom(pw, 130, 150, 12);
            assert!(rx >= 0 && rw >= 0 && aw >= 0
                    && ax + aw <= pw.max(0),
                    "pw={pw} rx={rx} rw={rw} ax={ax} aw={aw}");
        }
    }
    #[test]
    fn store_content_edge_padding_token() {
        // v0.0.223: content_edge_padding (20) was
        // documented, themed and a Theme Editor
        // slider but consumed nowhere. Default
        // geometry is the old hard-coded inset
        // exact (sidebar 200 -> px 220, pw 740 at
        // 980; narrow 480 -> pw 240).
        let m = markhor_theme::Metrics::default();
        assert_eq!(m.content_edge_padding, 20);
        assert_eq!(content_pane(200, 980, &m), (220, 740));
        assert_eq!(content_pane(200, 480, &m), (220, 240));
        // Custom pad moves both edges.
        let mut custom = m.clone();
        custom.content_edge_padding = 36;
        assert_eq!(content_pane(200, 980, &custom),
                   (236, 708));
        assert_eq!(content_pane(200, 480, &custom),
                   (236, 208));
        // Zero / negative clamp; extreme pad at a
        // narrow width shrinks the pane to 0,
        // never negative or past the edge.
        custom.content_edge_padding = 0;
        assert_eq!(content_pane(200, 980, &custom),
                   (200, 780));
        custom.content_edge_padding = -8;
        assert_eq!(content_pane(200, 980, &custom),
                   (200, 780));
        custom.content_edge_padding = 400;
        let (px, pw) = content_pane(200, 480, &custom);
        assert_eq!(pw, 0);
        assert!(px >= 200);
    }
    #[test]
    fn audit_d_protected_categories_sizes_and_preview_error() {
        assert!(protected_package("markhor"));
        assert!(protected_package("linux-image-6.12.0-amd64"));
        assert!(protected_package("dpkg"));
        assert!(!protected_package("hello"));
        assert_eq!(section_group("universe/net"), "Internet & Network");
        assert_eq!(section_group("multiverse/games"), "Games");
        assert_eq!(section_group("database"), "Databases");
        assert!(CATEGORY_ORDER.len() <= 12);
        assert_eq!(fmt_download(26_000), "26 KB download");
        assert_eq!(fmt_download(1_500_000), "1.5 MB download");
        assert!(!fmt_download(40_000).contains("0.0"));
        // Browse without a selection gets the rows back.
        let m = markhor_theme::Metrics::default();
        assert!(list_geometry(Tab::Browse, 620, &m, false).1 > list_geometry(Tab::Browse, 620, &m, true).1);
        // Font-20 row lines never overlap.
        let mut big = m.clone(); big.font_size = 20.0; big.small_font_size = 19.0;
        let (y1, h1, y2, h2) = row_lines(&big, 72);
        assert!(y1 + h1 <= y2 + 0.01 && y2 + h2 <= 72.0, "{:?}", (y1, h1, y2, h2));
        assert!(cat_top(&big) >= cat_top(&m));
        // Nonexistent package is an error where apt exists.
        if std::process::Command::new("apt-get").arg("--version").output().map(|o| o.status.success()).unwrap_or(false) {
            assert!(simulate("install", "no-such-pkg-xyz123-markhor").is_err());
        }
    }

    #[test]
    fn package_info_from_stanza() {
        let stanza = "Package: demo\nMaintainer: Alex <alex@example.com>\nHomepage: https://example.com\nInstalled-Size: 2048\nDepends: libc6, libssl3 (>= 3.0), zlib1g\n";
        let info = package_info(stanza);
        assert!(info.contains(&("Maintainer".into(), "Alex <alex@example.com>".into())));
        assert!(info.contains(&("Dependencies".into(), "3".into())));
        assert!(info.iter().any(|(k, v)| k == "Source" && v.contains("Signed")));
        // Missing fields are omitted, never invented.
        let info = package_info("Package: bare\n");
        assert_eq!(info.len(), 1);
    }
}
