// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-voicememos — Voice Notes for Markhor (v0.0.10, H1).
//!
//! Records through ffmpeg (PulseAudio, falling back to ALSA)
//! into ~/.local/share/markhor/memos/*.wav. The microphone is
//! probed honestly at startup by attempting a 0.2 s capture:
//! machines without an input device (the VPS trial box) get the
//! designed "No microphone found" state instead of a record
//! button that cannot work. Recordings list with ffprobe
//! durations, play through ffplay, and can be deleted.

use std::process::{Child, Command, Stdio};

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::ConnectionExt as _;

use markhor_appkit::Hits;
use markhor_theme::LiveTheme;

fn memos_dir() -> std::path::PathBuf {
    let d = markhor_core::data_dir().join("memos");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Probe for a usable capture device: try a 0.2 s capture from
/// PulseAudio, then ALSA. Returns the ffmpeg input spec to use.
fn probe_device() -> Option<(&'static str, &'static str)> {
    // parec (PulseAudio) when ffmpeg capture is unavailable but
    // a PulseAudio server with a real source answers.
    let parec_ok = Command::new("pactl").args(["list", "short", "sources"]).output().map(|o| {
        o.status.success() && String::from_utf8_lossy(&o.stdout).lines().any(|l| !l.contains(".monitor"))
    }).unwrap_or(false);
    for (fmt, src, label) in [("pulse", "default", "Default microphone"), ("alsa", "default", "Default microphone")] {
        let ok = Command::new("ffmpeg")
            .args(["-y", "-loglevel", "error", "-f", fmt, "-i", src, "-t", "0.2", "-f", "null", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return Some((fmt, label));
        }
        let _ = src;
    }
    if parec_ok && markhor_core::which("parec") {
        return Some(("parec", "Default microphone"));
    }
    None
}

/// Waveform peaks (0..1) from a PCM WAV file, parsed directly —
/// no external tool. Empty for non-WAV / non-PCM files.
fn waveform_peaks(path: &std::path::Path, bars: usize) -> Vec<f64> {
    if bars == 0 { return Vec::new(); }
    // R21: a multi-GB file dropped in memos/ was read
    // whole into RAM on selection. Waveform is a preview;
    // refuse absurd sizes instead of OOMing the app.
    if std::fs::metadata(path).map(|m| m.len()).unwrap_or(0) > 512 * 1024 * 1024 {
        return Vec::new();
    }
    let Ok(data) = std::fs::read(path) else { return Vec::new() };
    if data.len() < 44 || &data[0..4] != b"RIFF" {
        return Vec::new();
    }
    // Find fmt (channels/bits) and data chunks.
    let (mut channels, mut bits) = (1usize, 16usize);
    let (mut off, mut pcm): (usize, &[u8]) = (12, &[]);
    while off + 8 <= data.len() {
        let id = &data[off..off + 4];
        let size = u32::from_le_bytes([data[off + 4], data[off + 5], data[off + 6], data[off + 7]]) as usize;
        let body = &data[(off + 8).min(data.len())..(off + 8 + size).min(data.len())];
        if id == b"fmt " && body.len() >= 16 {
            channels = u16::from_le_bytes([body[2], body[3]]).max(1) as usize;
            bits = u16::from_le_bytes([body[14], body[15]]) as usize;
        } else if id == b"data" {
            pcm = body;
            break;
        }
        off += 8 + size + (size % 2);
    }
    if pcm.is_empty() || bits != 16 {
        return Vec::new();
    }
    let frames = pcm.len() / (2 * channels);
    if frames == 0 {
        return Vec::new();
    }
    let per = (frames / bars).max(1);
    let mut out = Vec::new();
    for b in 0..bars {
        let start = b * per;
        if start >= frames {
            break;
        }
        let mut peak = 0f64;
        for f in start..(start + per).min(frames) {
            let i = f * 2 * channels;
            let v = i16::from_le_bytes([pcm[i], pcm[i + 1]]) as f64 / 32768.0;
            peak = peak.max(v.abs());
        }
        out.push(peak);
    }
    // Normalize to the loudest bar (relative waveform).
    let max = out.iter().cloned().fold(0.0f64, f64::max);
    if max > 0.0 {
        for v in &mut out {
            *v /= max;
        }
    }
    out
}

fn rename_memo(old_stem: &str, new_name: &str) -> Result<std::path::PathBuf, String> {
    let clean: String = new_name.trim().chars().map(|c| if c == '/' || c == '\\' { '_' } else { c }).collect();
    if clean.is_empty() {
        return Err("empty name".into());
    }
    for memo in list_memos() {
        if memo.name == old_stem {
            let ext = memo.path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_else(|| "wav".into());
            let target = memos_dir().join(format!("{}.{}", clean, ext));
            if clean == old_stem {
                return Ok(memo.path.clone()); // rename to self: no-op
            }
            if target.symlink_metadata().is_ok() {
                return Err("a memo with that name exists".into());
            }
            std::fs::rename(&memo.path, &target).map_err(|e| e.to_string())?;
            // R159: trim backups follow the memo, else Undo
            // Trim after a rename finds nothing and a later
            // memo reusing the old name could restore this
            // memo's backup over itself.
            if let Ok(rd) = std::fs::read_dir(trim_backup_dir()) {
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().to_string();
                    if parse_backup_epoch(&name, old_stem).is_some() {
                        let rest = &name[old_stem.len() + 2..];
                        let dest = trim_backup_dir()
                            .join(format!("{}__{}", clean, rest));
                        if dest.symlink_metadata().is_err() {
                            let _ = std::fs::rename(e.path(), dest);
                        }
                    }
                }
            }
            println!("VOICEMEMOS_RENAMED from={} to={}", old_stem, clean);
            return Ok(target);
        }
    }
    Err("memo not found".into())
}

fn export_memo(stem: &str, dest_dir: &std::path::Path) -> Result<std::path::PathBuf, String> {
    let _ = std::fs::create_dir_all(dest_dir);
    for memo in list_memos() {
        if memo.name == stem {
            let name = memo.path.file_name().ok_or("bad name")?;
            // R21: "memo.wav 2" lost its extension (the
            // Photos R17 shape); uniquify before it, and a
            // dangling symlink counts as taken.
            let stem = memo.path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_else(|| "memo".into());
            let ext = memo.path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_else(|| "wav".into());
            let mut target = dest_dir.join(name);
            let mut i = 2;
            while target.symlink_metadata().is_ok() {
                target = dest_dir.join(format!("{} {}.{}", stem, i, ext));
                i += 1;
            }
            std::fs::copy(&memo.path, &target).map_err(|e| e.to_string())?;
            println!("VOICEMEMOS_EXPORTED path={}", target.to_string_lossy());
            return Ok(target);
        }
    }
    Err("memo not found".into())
}

fn duration_of(path: &std::path::Path) -> f64 {
    // R22: list_memos() ffprobed every memo on every
    // refresh (N forks per repaint-triggering action).
    // Cache by (path, size, mtime); a re-recorded file
    // changes size/mtime and re-probes.
    thread_local! {
        static DUR_CACHE: std::cell::RefCell<std::collections::HashMap<
            std::path::PathBuf, (u64, i64, f64)>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    let meta = std::fs::metadata(path).ok();
    let key = meta.as_ref().map(|m| {
        let mt = m.modified().ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64).unwrap_or(0);
        (m.len(), mt)
    });
    if let Some((len, mt)) = key {
        let hit = DUR_CACHE.with(|c| c.borrow().get(path)
            .filter(|(l, t, _)| *l == len && *t == mt)
            .map(|(_, _, d)| *d));
        if let Some(d) = hit { return d; }
        let d = duration_probe(path);
        DUR_CACHE.with(|c| { c.borrow_mut().insert(path.to_path_buf(), (len, mt, d)); });
        return d;
    }
    duration_probe(path)
}

fn duration_probe(path: &std::path::Path) -> f64 {
    let out = Command::new("ffprobe")
        .args(["-v", "quiet", "-print_format", "json", "-show_format", "--"])
        .arg(path)
        .output();
    if let Ok(o) = out {
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&o.stdout) {
            return v["format"]["duration"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0.0);
        }
    }
    0.0
}

/// Playback speeds offered in the memo context menu.
const PLAY_SPEEDS: [f64; 5] = [0.5, 0.75, 1.0, 1.5, 2.0];

/// ffplay audio-filter argument for a playback speed:
/// None at 1x (no filter), else an atempo chain (atempo
/// accepts 0.5..=100 in modern ffmpeg; the offered range
/// is well inside). Unknown speeds clamp to the nearest
/// offered one so a stale value cannot break playback.
fn speed_filter(speed: f64) -> Option<String> {
    // R21: NaN speed panicked in partial_cmp().unwrap().
    let speed = if speed.is_finite() { speed } else { 1.0 };
    let nearest = PLAY_SPEEDS.iter()
        .min_by(|a, b| (*a - speed).abs().partial_cmp(&(*b - speed).abs()).unwrap())
        .copied().unwrap_or(1.0);
    if (nearest - 1.0).abs() < f64::EPSILON {
        None
    } else {
        Some(format!("atempo={}", nearest))
    }
}

fn speed_label(speed: f64) -> String {
    if speed == speed.trunc() {
        format!("{}x", speed as i64)
    } else {
        format!("{}x", speed)
    }
}

fn fmt_dur(s: f64) -> String { markhor_appkit::fmt_duration(s) } // R254

// --- Playback timeline / seek (r300fix3) --------------------------
//
// Owner: the timeline/time bar below the playing memo
// did not work. Three stacked causes: (1) the ffplay
// position parser took the first float in the whole
// stderr stream — "ffplay version 9.1" — so the
// position stuck at 9.1 s (and a seek offset was then
// added on top of ffplay's already-absolute -ss
// position, double-counting it); (2) the waveform
// scene node's fingerprint carried no play position,
// so the 5 Hz redraw painted nothing and the playhead
// never moved; (3) seek was press-only on the waveform
// and dead entirely for memos without PCM peaks.
// Now: status-segment parsing only, position in the
// fingerprint, and an explicit time bar under the
// waveform with click + drag seek (ffplay cannot seek
// in place, so release restarts it at the offset —
// the same honest restart Music/Podcasts use).

/// Timeline track span: x = 24 .. w-24, the same span
/// as the waveform bars, so playhead, track fill and
/// seek fraction all agree.
fn seek_frac_at_x(x: i32, w: i32) -> f64 {
    ((x - 24) as f64 / (w - 48).max(1) as f64).clamp(0.0, 1.0)
}

/// Seek target seconds for a pointer x. Clamped to
/// [0, dur]; a non-finite/zero duration seeks nowhere.
fn seek_time_at_x(x: i32, w: i32, dur: f64) -> f64 {
    if !dur.is_finite() || dur <= 0.0 {
        return 0.0;
    }
    (seek_frac_at_x(x, w) * dur).clamp(0.0, dur)
}

/// Commit clamp: restarting ffplay at exactly the
/// duration exits instantly, so the last sliver seeks
/// to just before the end instead.
fn seek_commit_time(frac: f64, dur: f64) -> f64 {
    if !frac.is_finite() || !dur.is_finite() || dur <= 0.0 {
        return 0.0;
    }
    (frac.clamp(0.0, 1.0) * dur).clamp(0.0, (dur - 0.25).max(0.0))
}

/// Playback position from one ffplay stderr segment.
/// Only status segments count ("  1.95 M-A:  0.000
/// fd= 0 aq= 208KB ..."); the banner/configuration/
/// Duration/Stream lines are rejected, as is the
/// leading "nan" status before the audio clock starts.
/// ffplay reports absolute media time even with -ss,
/// so no offset is added.
fn parse_ffplay_position(seg: &str) -> Option<f64> {
    if !(seg.contains("M-A:") || seg.contains("A-V:") || seg.contains("aq=")) {
        return None;
    }
    let first = seg.trim_start().split_whitespace().next()?;
    let v: f64 = first.parse().ok()?;
    (v.is_finite() && v >= 0.0).then_some(v)
}


// --- Waveform trim editing (v0.0.35) -------------------------------
//
// Trim a recording to a start/end selection with ffmpeg (already
// a package Recommends and the recording backend). Save-as keeps
// the original; replace first copies the original into
// memos/.trim-backups/ so Undo Trim can restore it. Without
// ffmpeg the trim is refused honestly. Transcription remains
// out of scope (no speech stack), named in FEATURE-MATRIX.

fn ffmpeg_available() -> bool {
    // PATH lookup, not an execution probe (perf 2026-12-23).
    markhor_core::which("ffmpeg")
}

/// Validate a trim range against the memo duration.
fn validate_trim(start: f64, end: f64, dur: f64) -> Result<(f64, f64), String> {
    if !start.is_finite() || !end.is_finite() || start < 0.0 {
        return Err("trim start must be >= 0".into());
    }
    if end <= start {
        return Err("trim end must be after trim start".into());
    }
    if dur > 0.0 && start >= dur {
        return Err(format!("trim start {:.2}s is past the end ({:.2}s)", start, dur));
    }
    // Clamp an end a hair past the duration (selection rounding).
    let end = if dur > 0.0 { end.min(dur) } else { end };
    if end - start < 0.05 {
        return Err("trim selection is too short (<0.05s)".into());
    }
    Ok((start, end))
}

fn trim_backup_dir() -> std::path::PathBuf {
    let d = memos_dir().join(".trim-backups");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Backup file name for a replace-trim: "<stem>__<epoch>.<ext>".
fn backup_name(stem: &str, ext: &str, epoch: u64) -> String {
    format!("{}__{}.{}", stem, epoch, ext)
}

/// R159: epoch of a trim backup "<stem>__<epoch>.<ext>",
/// strictly — stem "a" must not claim backups of stem
/// "a__1" ("a__1__1700000000.wav" prefix-matches "a__"
/// and the old parse fell back to epoch 0, still
/// eligible to be restored over the wrong memo).
fn parse_backup_epoch(name: &str, stem: &str) -> Option<u64> {
    let rest = name.strip_prefix(&format!("{}__", stem))?;
    let (epoch, ext) = rest.rsplit_once('.')?;
    if ext.is_empty() || epoch.is_empty()
        || !epoch.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    epoch.parse().ok()
}

/// Latest backup for a stem, if any.
fn latest_backup(stem: &str) -> Option<std::path::PathBuf> {
    let mut best: Option<(u64, std::path::PathBuf)> = None;
    if let Ok(rd) = std::fs::read_dir(trim_backup_dir()) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if let Some(epoch) = parse_backup_epoch(&name, stem) {
                if best.as_ref().map(|(b, _)| epoch >= *b).unwrap_or(true) {
                    best = Some((epoch, e.path()));
                }
            }
        }
    }
    best.map(|(_, p)| p)
}

/// Run ffmpeg trim of `src` [start,end] into `dst` (same ext).
fn ffmpeg_trim(src: &std::path::Path, dst: &std::path::Path, start: f64, end: f64) -> Result<(), String> {
    if !ffmpeg_available() {
        return Err("ffmpeg is not installed — install ffmpeg to trim recordings (it is a package Recommends)".into());
    }
    let out = Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-ss", &format!("{:.3}", start), "-to", &format!("{:.3}", end), "-i"])
        .arg(src)
        .arg(dst)
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("ffmpeg failed to start: {}", e))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(dst);
        return Err(format!("ffmpeg trim failed: {}", String::from_utf8_lossy(&out.stderr).trim()));
    }
    if !dst.exists() || std::fs::metadata(dst).map(|m| m.len()).unwrap_or(0) == 0 {
        let _ = std::fs::remove_file(dst);
        return Err("ffmpeg produced no output".into());
    }
    Ok(())
}

fn resolve_memo(stem_or_path: &str) -> Option<Memo> {
    let direct = std::path::PathBuf::from(stem_or_path);
    if direct.is_file() {
        return Some(Memo {
            name: direct.file_stem().unwrap_or_default().to_string_lossy().to_string(),
            dur: duration_of(&direct),
            path: direct,
        });
    }
    list_memos().into_iter().find(|m| m.name == stem_or_path)
}

/// Trim a memo. `replace=false` saves "<stem> trimmed" (keep-both
/// numbering) and leaves the original; `replace=true` backs the
/// original up first, then replaces it in place.
fn trim_memo(stem_or_path: &str, start: f64, end: f64, replace: bool) -> Result<std::path::PathBuf, String> {
    let memo = resolve_memo(stem_or_path).ok_or("memo not found")?;
    let (start, end) = validate_trim(start, end, memo.dur)?;
    let ext = memo.path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_else(|| "wav".into());
    if replace {
        let epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let backup = trim_backup_dir().join(backup_name(&memo.name, &ext, epoch));
        std::fs::copy(&memo.path, &backup).map_err(|e| format!("backup failed: {}", e))?;
        let tmp = memo.path.with_extension(format!("trim-tmp.{}", ext));
        match ffmpeg_trim(&memo.path, &tmp, start, end) {
            Ok(()) => {
                std::fs::rename(&tmp, &memo.path).map_err(|e| e.to_string())?;
                println!("VOICEMEMOS_TRIMMED name={} start={:.2} end={:.2} mode=replace backup={}",
                    memo.name, start, end, backup.to_string_lossy());
                Ok(memo.path.clone())
            }
            Err(e) => {
                let _ = std::fs::remove_file(&tmp);
                Err(e)
            }
        }
    } else {
        let dir = memo.path.parent().map(|p| p.to_path_buf()).unwrap_or_else(memos_dir);
        let mut target = dir.join(format!("{} trimmed.{}", memo.name, ext));
        let mut i = 2;
        while target.symlink_metadata().is_ok() {
            target = dir.join(format!("{} trimmed {}.{}", memo.name, i, ext));
            i += 1;
        }
        ffmpeg_trim(&memo.path, &target, start, end)?;
        println!("VOICEMEMOS_TRIMMED name={} start={:.2} end={:.2} mode=save-as path={}",
            memo.name, start, end, target.to_string_lossy());
        Ok(target)
    }
}

/// Restore the latest pre-trim backup over the memo.
fn undo_trim(stem_or_path: &str) -> Result<std::path::PathBuf, String> {
    let memo = resolve_memo(stem_or_path).ok_or("memo not found")?;
    let backup = latest_backup(&memo.name).ok_or("no trim backup for this memo")?;
    std::fs::copy(&backup, &memo.path).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&backup);
    println!("VOICEMEMOS_TRIM_UNDONE name={} restored_from={}", memo.name, backup.to_string_lossy());
    Ok(memo.path.clone())
}

#[derive(Clone)]
struct Memo {
    name: String,
    path: std::path::PathBuf,
    dur: f64,
}

fn list_memos() -> Vec<Memo> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(memos_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().map(|x| ["wav", "mp3", "m4a", "ogg"].contains(&x.to_string_lossy().to_lowercase().as_str())).unwrap_or(false) {
                out.push(Memo {
                    name: p.file_stem().unwrap_or_default().to_string_lossy().to_string(),
                    dur: duration_of(&p),
                    path: p,
                });
            }
        }
    }
    out.sort_by(|a, b| b.name.cmp(&a.name));
    out
}

/// RMS level 0..=1 of little-endian s16 PCM bytes (recording meter).
fn rms_level(bytes: &[u8]) -> f64 {
    if bytes.len() < 2 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    let mut n = 0usize;
    for pair in bytes.chunks_exact(2) {
        let v = i16::from_le_bytes([pair[0], pair[1]]) as f64 / 32768.0;
        sum += v * v;
        n += 1;
    }
    if n == 0 { 0.0 } else { (sum / n as f64).sqrt().clamp(0.0, 1.0) }
}

/// Recording elapsed excluding paused spans.
fn rec_elapsed(base: f64, started: std::time::Instant, paused: bool,
               now: std::time::Instant) -> f64 {
    if paused {
        base
    } else {
        base + now.duration_since(started).as_secs_f64()
    }
}

struct Memos {
    conn: markhor_appkit::Conn,
    win: x11rb::protocol::xproto::Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    // v0.0.16 R3: wheel scroll offset (rows) — lists used to
    // truncate at the fold with items unreachable.
    scroll: i32,
    /// v0.0.78 memo-list scrollbar thumb drag:
    /// (grab offset, track_y, track_h, thumb_h, max_off),
    /// same shape as the other apps' sb_drag, plus the
    /// last-scroll instant for scrollbar_visibility.
    sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_scroll: std::time::Instant,
    device: Option<(&'static str, &'static str)>,
    // 2026-12-19: the probe runs two real 0.2 s ffmpeg
    // captures plus pactl — it ran before the first
    // draw, so the window sat blank for it. Threaded.
    device_rx: Option<std::sync::mpsc::Receiver<Option<(&'static str, &'static str)>>>,
    memos: Vec<Memo>,
    recording: Option<Child>,
    rec_started: std::time::Instant,
    rec_path: Option<std::path::PathBuf>,
    playing: Option<Child>,
    playing_idx: Option<usize>,
    play_paused: bool,
    play_state: std::sync::Arc<std::sync::Mutex<(f64, f64)>>,
    rec_paused: bool,
    rec_base: f64,
    rec_level: f64,
    /// Playback speed multiplier (PLAY_SPEEDS), session
    /// state; applies to the next Play press.
    play_speed: f64,
    selected: Option<usize>,
    f_rename: String,
    f_rename_c: usize,
    f_search: String,
    f_search_c: usize,
    focus: u8, // 0 none, 1 rename, 2 search
    edit_anchor: Option<usize>,
    peaks: Vec<f64>,
    // v0.0.35 waveform trim: selection as fractions of duration.
    trim_mode: bool,
    trim_start: f64,
    trim_end: f64,
    trim_drag: Option<bool>, // Some(true)=start handle, Some(false)=end
    /// r300fix3 timeline drag: preview fraction while
    /// the pointer is down on the waveform/time bar;
    /// release commits (restart ffplay at the offset).
    seek_drag: Option<f64>,
    status: String,
    // Item I1: context menu + clipboard (memo rows).
    menu: markhor_appkit::ContextMenu,
    clip: markhor_appkit::Clipboard,
    menu_memo: Option<usize>,
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
    // v0.0.119 last logged status-line geometries.
    status_log: Vec<String>,
    // v0.0.120 last logged waveform-header geometries.
    header_log: Vec<String>,
    // v0.0.121 last logged trim-hint geometries.
    trim_hint_log: Vec<String>,
    // v0.0.145 last logged status-line geometries.
    lines_log: Vec<String>,
    // v0.0.194 empty-state geometry log dedupe.
    empty_log: String,
}


/// v0.0.78 memo-list scrollbar. Audit: there is no
/// sidebar in this app — the wheel handler split on
/// x<250 into a scroll_sub offset that nothing ever
/// painted, so wheeling over the left part of the
/// window scrolled nothing (dead zone), while the
/// real memo-list offset (scroll) was wheel-only
/// (+-3 rows, clamped only at the top — wheeling
/// down ran past the end) with no painted thumb, no
/// thumb drag and no track click. Same pattern as
/// Fonts v0.0.77: offset stays in row units, shared
/// appkit scrollbar math with view = visible rows
/// and max = hidden rows, one geometry helper shared
/// by painting and the press hit-test. (Store remains
/// wheel-only, named not hidden.)
fn list_row_h(m: &markhor_theme::Metrics) -> i32 { m.large_row_height - m.spacing_xs }
fn list_row_pitch(m: &markhor_theme::Metrics) -> i32 { m.large_row_height }
/// Waveform + status node height at the window bottom;
/// rows never paint into it.
const WAVE_NODE_H: i32 = 116;

/// Rows the painter shows: whole rows (44 px at 52 px
/// pitch from list_y) whose bottom stays above the
/// waveform/status node. The old painter broke on
/// y > h - 130 after painting, which with no
/// selection (list_y 150) painted a row over the
/// waveform node; take(list_visible_rows) cannot.
fn list_visible_rows(h: i32, list_y: i32, m: &markhor_theme::Metrics) -> i32 {
    ((h - WAVE_NODE_H - list_row_h(&m) - list_y).div_euclid(list_row_pitch(&m)) + 1).max(0)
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

fn list_scrollbar(w: i32, h: i32, list_y: i32, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<ListScrollbar> {
    let visible = list_visible_rows(h, list_y, &m);
    let max_off = total as i32 - visible;
    // Track spans the list viewport: first row top
    // down to the waveform node's top edge.
    let track_y = list_y;
    let track_h = h - WAVE_NODE_H - track_y;
    if max_off <= 0 || track_h <= 0 || w < 6 {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide in the gutter right of
    // the rows (rows end at w-24, Delete buttons at
    // w-40, so the thumb is clear of both); the press
    // is checked before the memo row/button hits.
    Some(ListScrollbar {
        track_x: (w - 16).clamp(0, pane_w(w, 6)), track_y, track_h, thumb_y, thumb_h,
        max_off, page: visible,
    })
}

/// v0.0.119 status-line bound. Audit: the status
/// line painted unbounded via draw_text at (24,
/// h - 24) and carries the memo name ("Playing
/// <name>", "Deleted <name>"), the exported path
/// and error text, so a long name/path ran past
/// the window edge. Now the line ellipsises into
/// the width left after the spacing_lg right
/// margin (max_w=720 at the default 760-wide
/// window, ending 16 before the edge), ink at
/// the same origin as before, so it never crosses
/// the edge at any name length and a short status
/// paints exactly as before.
fn status_max_w(w: i32, margin: i32) -> f64 {
    (w - 24 - margin).max(0) as f64
}

/// v0.0.120 waveform-header bound. Audit: the
/// waveform header line painted unbounded via
/// draw_text at (24, h - 104) and carries the
/// selected memo name and duration, so a long
/// name ran past the window edge. Now the line
/// ellipsises into the width left after the
/// spacing_lg right margin (max_w=720 at the
/// default 760-wide window, ending 16 before
/// the edge), ink at the same origin as before,
/// so it never crosses the edge at any name
/// length and a short header paints exactly as
/// before.
fn header_max_w(w: i32, margin: i32) -> f64 {
    (w - 24 - margin).max(0) as f64
}

/// v0.0.121 trim-hint bound. Audit: the trim
/// hint line painted unbounded via draw_text at
/// (24, wy + 66); it is a fixed 105-char hint
/// shown in trim mode, so at narrow widths it
/// ran past the window edge. Now the line
/// ellipsises into the width left after the
/// spacing_lg right margin (max_w=720 at the
/// default 760-wide window, ending 16 before
/// the edge), ink at the same origin as before,
/// so it never crosses the edge at any width
/// and at widths where it fits it paints
/// exactly as before.
fn trim_hint_max_w(w: i32, margin: i32) -> f64 {
    (w - 24 - margin).max(0) as f64
}

/// v0.0.145 status-line bounds. Audit: the last
/// unbounded draw_text lines in this app — the
/// Recording line, "No microphone found —
/// playback only", the device label (all at
/// x=24), the trim range label at x=146 and
/// "Waveform available for PCM WAV memos" at
/// x=24 — ran past narrow edges at larger
/// customised text sizes, and the trim label
/// could run under the Save Copy button fixed
/// at x=330. Now the x=24 lines ellipsise into
/// the width left after the spacing_lg right
/// margin (max_w=720 at the default 760-wide
/// window, 280 at 320 wide) and the trim label
/// into the smaller of that margin bound and
/// the space before Save Copy less the
/// spacing_sm gap (176 at default width, 158
/// at 320 wide), ink at the same origins, so a
/// line that fits paints exactly as before.
/// Returns (line_max_w, trim_label_max_w).
fn voice_lines_geometry(w: i32, margin: i32, gap: i32) -> (f64, f64) {
    let line_max_w = (w - 24 - margin).max(0) as f64;
    let trim_max_w = (330 - gap.max(0) - 146)
        .min(w - 146 - margin)
        .max(0) as f64;
    (line_max_w, trim_max_w)
}

/// v0.0.194 bounded Voice Notes geometry.
/// Audit: the No microphone found / No
/// Recordings Yet empty state used the fixed
/// 600 px box centred at w/2, so at narrow
/// 480 the box ran -60..540 and the hint
/// clipped at both window edges (at the
/// default 760 cx 380, box 80..680, exact).
/// Neighbour audit at font_size 17 / narrow:
/// the heading painted unbounded toward the
/// search field (fixed x w-246, negative
/// under 246 wide), the rename field +
/// Rename/Export row (220..696) and the trim
/// button row (330..676) ran off a narrow
/// window, memo-row Play/Delete (w-250 /
/// w-150) painted over the 300 px name box
/// and 200 px duration box, row/hit widths
/// (w-48) and the waveform width could go
/// negative, waveform bars kept a 2 px floor
/// past the right edge, and the scrollbar
/// thumb sat at w-16 past a tiny window. Now
/// the empty box is capped at
/// voicememos_empty_max_width and centred on
/// the window (480 box exact-width, cx 240),
/// the heading ellipsises clear of the
/// search field, the rename/trim rows shrink
/// inside the window (exact at 760; the trim
/// label keeps 80 px at 480 before its
/// buttons shrink), memo name/duration
/// ellipsise clear of Play, and neighbour
/// widths clamp at 0. Pure; VOICEMEMOS_EMPTY
/// logs it (shown=1 only in an empty state).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EmptyGeom { cx: i32, w: i32 }

fn voicememos_empty_geom(w: i32, m: &markhor_theme::Metrics) -> EmptyGeom {
    let w = w.max(0);
    EmptyGeom {
        cx: w / 2,
        w: m.voicememos_empty_max_width.max(0).min(w),
    }
}

/// Width past a fixed inset, clamped at 0.
fn pane_w(pw: i32, inset: i32) -> i32 {
    (pw - inset).max(0)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeaderGeom {
    heading_max: i32,
    search_x: i32,
    search_w: i32,
    record_w: i32,
    stop_w: i32,
}

/// 2026-12-20 audit S13-222: every button width here was a
/// fixed pixel count, so at 20 pt Rename/Export/Play/Delete
/// ellipsised inside their own buttons even in a wide
/// window, and the rename/trim rows touched. Widths and
/// row tops now grow with text size (exact at 11 pt).
fn voice_d(m: &markhor_theme::Metrics) -> i32 { (m.font_size - 11.0).max(0.0) as i32 }
fn rename_y(m: &markhor_theme::Metrics) -> i32 { 92 + voice_d(m) }
fn trim_y(m: &markhor_theme::Metrics) -> i32 { 128 + voice_d(m) * 2 }

fn header_geom(w: i32, m: &markhor_theme::Metrics) -> HeaderGeom {
    let w = w.max(0);
    let search_w = (222 + voice_d(m) * 8).min(pane_w(w, 48));
    let search_x = (w - 24 - search_w).max(0);
    HeaderGeom {
        heading_max: pane_w(search_x, 24 + m.spacing_sm.max(0)),
        search_x,
        search_w,
        record_w: (170 + voice_d(m) * 6).min(pane_w(w, 48)),
        stop_w: (130 + voice_d(m) * 5).min(pane_w(w, 48)),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RowGeom { xs: Vec<i32>, ws: Vec<i32> }

/// A control row starting at `start` with
/// spacing_sm gaps, right edge capped at
/// `right_cap` and inside the window; widths
/// shrink proportionally below their natural
/// total (exact while they fit).
fn bounded_row(w: i32, start: i32, right_cap: i32, natural: &[i32],
               m: &markhor_theme::Metrics) -> RowGeom {
    let w = w.max(0);
    let start = start.clamp(0, w);
    let right = right_cap.min(pane_w(w, 24)).max(start);
    let ws = markhor_appkit::bounded_button_row_gap(
        natural, right - start, m.spacing_sm, m);
    let mut xs = Vec::with_capacity(natural.len());
    let mut x = start;
    for &bw in &ws {
        xs.push(x.min(w));
        x += bw + m.spacing_sm.max(0);
    }
    RowGeom { xs, ws }
}

/// Rename field + Rename + Export (exact at
/// 760: 220/488/586, widths 260/90/110,
/// right edge 696).
fn selected_geom(w: i32, m: &markhor_theme::Metrics) -> RowGeom {
    let d = voice_d(m);
    bounded_row(w, 220 + d * 6, if d > 0 { w } else { 696 },
        &[(260 - d * 4).max(140), 90 + d * 6, 110 + d * 6], m)
}

/// Trim toggle + range label + Save Copy /
/// Replace / Undo Trim (exact at 760: toggle
/// 110, label box 176 ending 322, buttons
/// 330/448/566 width 110, right edge 676).
/// Below that the button row moves left and
/// shrinks, keeping an 80 px label box at
/// narrow 480 (buttons 234/311/388).
fn trim_geom(w: i32, m: &markhor_theme::Metrics) -> (i32, i32, RowGeom) {
    let w = w.max(0);
    let d = voice_d(m);
    let bw = 110 + d * 7;
    let right = (if d > 0 { w } else { 676 }).min(pane_w(w, 24));
    let start = (right - (bw * 3 + 16)).clamp(234.min(w), (330 + d * 10).max(234)).min(w);
    let label_max = pane_w(start, 146 + d * 6 + m.spacing_sm.max(0));
    ((110 + d * 6).min(pane_w(w, 48)), label_max,
     bounded_row(w, start, if d > 0 { w } else { 676 }, &[bw, bw, bw], m))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MemoRowGeom {
    row_w: i32,
    name_max: i32,
    dur_max: i32,
    play_x: i32,
    play_w: i32,
    del_x: i32,
    del_w: i32,
}

/// Memo row (exact at 760: row 712, name box
/// 300, duration box 200, Play 510/90,
/// Delete 610/110 ending 720). Play keeps
/// its w-250 slot while it fits; name and
/// duration ellipsise clear of it.
fn memo_row_geom(w: i32, m: &markhor_theme::Metrics) -> MemoRowGeom {
    let w = w.max(0);
    let right = pane_w(w, 40);
    let d = voice_d(m);
    let play_x = (w - 250 - d * 12).clamp(40.min(w), right.max(40.min(w)));
    let ws = markhor_appkit::bounded_button_row_gap(
        &[90 + d * 6, 110 + d * 6], pane_w(right, play_x), 10, m);
    let text_max = pane_w(play_x, 40 + m.spacing_sm.max(0));
    MemoRowGeom {
        row_w: pane_w(w, 48),
        name_max: 300.min(text_max),
        dur_max: 200.min(text_max),
        play_x,
        play_w: ws[0],
        del_x: (play_x + ws[0] + 10).min(w),
        del_w: ws[1],
    }
}

/// v0.0.194 large-text vertical neighbours
/// (seen in the narrow/font_size 17 proof
/// captures): the memo duration sat at a
/// fixed y+24 under the name (name ink
/// overlapped it at font_size 17), waveform
/// bars started at a fixed wy+22 under the
/// header, and the trim hint at wy+66
/// overlapped the status line at h-24.
/// Offsets now follow the line-height tokens
/// (exact at the default text size: duration
/// dy 24, bars top 22 height 36, hint dy
/// 66; at font_size 17 / small 15: 29, 25/33,
/// 60, each clear of the next line).
fn dur_dy(m: &markhor_theme::Metrics) -> i32 {
    24 + ((m.font_size-11.0).max(0.0)*1.6).ceil() as i32
}

fn wave_geom(m: &markhor_theme::Metrics) -> (i32, i32, i32) {
    let bars_top = 22.max(
        markhor_render::line_height(m, m.small_font_size).ceil() as i32 + 4);
    // r300fix3: bars end at wy+52 (was 58) so the
    // explicit time bar + elapsed/remaining labels
    // fit between the waveform and the status line
    // (wy+80) at every text size.
    let area_h = (30 - (bars_top - 22)).max(0);
    // Hint dy relative to wy (h-104): status
    // sits at h-24 = wy+80.
    let hint_dy = 66.min(80 - (m.small_font_size * 1.2).ceil() as i32 - 2);
    (bars_top, area_h, hint_dy)
}

/// r300fix3 time-bar geometry relative to wy (h-104):
/// (track_y, labels_y). Track 4 px at wy+56, labels
/// under it, both clear of the bars (end wy+52) and
/// the status line (wy+80). In trim mode the hint
/// keeps this band and the bar is not painted.
fn timeline_geom() -> (i32, i32) {
    (56, 63)
}

impl Memos {
    /// v0.0.48: retained-scene draw. Nodes: backdrop /
    /// header (title, search, record + rename + trim rows) /
    /// list / waveform + status. Rename/search typing
    /// repaints the header only (plus the list when the
    /// search filter changes); selecting a memo header +
    /// list + waveform; Export the waveform/status node
    /// only; an unchanged frame paints/presents 0.
    /// Recording, playback, trim and persistence untouched.
    /// List top edge: below the Trim row when a memo is
    /// selected, taller in trim mode (v0.0.49). One
    /// helper for the scene node boundary, the painter,
    /// the scrollbar geometry and the wheel region.
    fn list_top(&self, m: &markhor_theme::Metrics) -> i32 {
        if self.trim_mode { trim_y(m) + m.button_height + m.spacing_sm + 6 } else if self.selected.is_some() { trim_y(m) + m.button_height + m.spacing_sm } else { 150 + voice_d(m) * 2 }
    }

    /// Memos passing the search filter (the painted list).
    fn filtered_count(&self) -> usize {
        let q = self.f_search.trim().to_lowercase();
        self.memos.iter().filter(|mm| q.is_empty() || mm.name.to_lowercase().contains(&q)).count()
    }

    fn scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.sb_drag.is_some()
                    || self.last_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.78 memo-list scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track
    /// click pages/jumps per scrollbar_click, only
    /// while shown, checked before the memo row and
    /// Play/Delete button hits.
    fn scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let m = self.theme.metrics.clone();
        if !self.scrollbar_shown(&m) {
            return false;
        }
        let total = self.filtered_count();
        let Some(sb) = list_scrollbar(self.w, self.h, self.list_top(&m), total, self.scroll, &self.theme.metrics)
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
            println!("VOICEMEMOS_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.scroll = next;
            println!("VOICEMEMOS_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    fn draw(&mut self) {
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        // v0.0.78: clamp the offset itself (not just the
        // painted start), so search filtering, deleting
        // or resizing cannot strand it past the end.
        let max_off = (self.filtered_count() as i32
            - list_visible_rows(h, self.list_top(&m), &self.theme.metrics)).max(0);
        self.scroll = self.scroll.clamp(0, max_off);
        let gen = self.theme.generation;
        let caret = markhor_appkit::caret_visible(&m, markhor_appkit::monotonic_ms());
        let base = |id: u64, b: Bounds, extra: &dyn Fn(&mut VersionBuilder)| -> NodeSpec {
            let mut v = VersionBuilder::new();
            v.u64(gen).str(&t.mode).u64(id);
            extra(&mut v);
            NodeSpec::new(id, b, v.finish())
        };
        let sel = self.selected.and_then(|i| self.memos.get(i));
        // v0.0.49: header/list node boundary follows the
        // list_y the painter uses, so the Trim button
        // (128..128+button_height) is wholly in the header
        // node and the first row cannot paint over it.
        let head_h = self.list_top(&m);
        let mut specs: Vec<NodeSpec> = Vec::new();
        specs.push(base(1, Bounds::new(0, 0, w, h), &|_| {}));
        {
            let b = Bounds::new(0, 0, w, head_h.min(h));
            let ctl = self.ctl_fp(b);
            let head = (if self.device_rx.is_some() { "probing" } else { self.device.map(|d| d.1).unwrap_or("") },
                self.recording.is_some(),
                if self.recording.is_some() { fmt_dur(self.rec_started.elapsed().as_secs_f64()) } else { String::new() },
                self.memos.is_empty(), self.selected.map(|i| i as i64).unwrap_or(-1),
                sel.map(|mm| format!("{}|{:.1}", mm.name, mm.dur)).unwrap_or_default(),
                self.f_rename.clone(), self.f_rename_c, self.focus == 1,
                self.f_search.clone(), self.f_search_c, self.focus == 2,
                self.trim_mode, self.trim_start, self.trim_end);
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(head.0).bool(head.1).str(&head.2).bool(head.3)
                    .i64(head.4).str(&head.5).str(&head.6).u64(head.7 as u64)
                    .bool(head.8).bool(caret && head.8).str(&head.9)
                    .u64(head.10 as u64).bool(head.11).bool(caret && head.11)
                    .bool(head.12).f64(head.13).f64(head.14);
            }));
        }
        {
            let b = Bounds::new(0, head_h.min(h), w, (h - head_h - WAVE_NODE_H).max(0));
            let ctl = self.ctl_fp(b);
            let q = self.f_search.trim().to_lowercase();
            let rows: Vec<String> = self.memos.iter().enumerate()
                .filter(|(_, mm)| q.is_empty() || mm.name.to_lowercase().contains(&q))
                .map(|(i, mm)| format!("{}|{:.1}|{}", mm.name, mm.dur, self.selected == Some(i)))
                .collect();
            // r300fix3: playing row's Play/Pause label
            // must repaint on play/pause/finish.
            let list = (rows.join(";"), self.scroll, self.trim_mode,
                self.memos.is_empty(),
                self.device.is_none() && self.device_rx.is_none(),
                self.scrollbar_shown(&m),
                self.playing_idx.map(|i| i as i64).unwrap_or(-1),
                self.play_paused);
            specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&list.0).i32(list.1).bool(list.2).bool(list.3).bool(list.4)
                    .bool(list.5).i64(list.6).bool(list.7);
            }));
        }
        {
            let b = Bounds::new(0, (h - WAVE_NODE_H).max(0), w, WAVE_NODE_H.min(h));
            let ctl = self.ctl_fp(b);
            let peaks: Vec<String> = self.peaks.iter().map(|p| format!("{:.3}", p)).collect();
            // r300fix3: the playhead/time bar/header
            // time live in this node — without the play
            // position in the fingerprint the 5 Hz tick
            // repainted nothing and progress froze.
            // Quantised to 0.1 s (the tick cadence).
            let (play_pos, _) = *self.play_state.lock().unwrap();
            let wave = (sel.map(|mm| format!("{}|{:.1}", mm.name, mm.dur)).unwrap_or_default(),
                peaks.join(","), self.trim_mode, self.trim_start, self.trim_end,
                self.status.clone(), self.memos.is_empty(), self.device.is_none() && self.device_rx.is_none(),
                self.playing_idx.map(|i| i as i64).unwrap_or(-1),
                self.play_paused,
                (play_pos * 10.0).round() as i64,
                self.seek_drag.map(|f| (f * 1000.0).round() as i64).unwrap_or(-1));
            specs.push(base(4, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&wave.0).str(&wave.1).bool(wave.2)
                    .f64(wave.3).f64(wave.4).str(&wave.5).bool(wave.6).bool(wave.7)
                    .i64(wave.8).bool(wave.9).i64(wave.10).i64(wave.11);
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
        if self.hits_painted {
            self.hits = saved;
        } else {
            self.hits_painted = true;
        }
        ctx.restore().unwrap();
    }

    /// v0.0.48 scene: fingerprint of the rendered control
    /// states for hit regions from the previous frame
    /// intersecting `b`. Voice Notes uses the plain appkit
    /// button/field (no hover/pressed rendering); only the
    /// keyboard-focus ring is rendered, so only it is
    /// hashed (as v0.0.44-47).
    fn ctl_fp(&self, b: markhor_render::scene::Bounds) -> u64 {
        use markhor_render::scene::VersionBuilder;
        let mut v = VersionBuilder::new();
        for (x, y, w, h, action) in &self.hits.list {
            if *x < b.x + b.w && b.x < x + w && *y < b.y + b.h && b.y < y + h {
                let st = self.tracker.state(&self.hits, action);
                if st.focused {
                    v.str(action).bool(st.focused);
                }
            }
        }
        v.finish()
    }

    fn draw_body(&mut self, ctx: cairo::Context, m: markhor_theme::Metrics, t: markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        self.hits.clear();
        {
            markhor_render::set(&ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            // v0.0.194: bounded geometry for the
            // empty state and its neighbours
            // (exact at the default 760).
            let eg = voicememos_empty_geom(w, &m);
            let hg = header_geom(w, &m);
            let sg = selected_geom(w, &m);
            let (trim_toggle_w, trim_label_max, tg) = trim_geom(w, &m);
            let rg = memo_row_geom(w, &m);
            let empty_log = format!(
                "shown={} cx={} w={} win_w={} search_x={} search_w={} sel_right={} trim_right={} play_x={} name_max={}",
                if self.memos.is_empty() { 1 } else { 0 },
                eg.cx, eg.w, w, hg.search_x, hg.search_w,
                sg.xs[2] + sg.ws[2], tg.xs[2] + tg.ws[2],
                rg.play_x, rg.name_max);
            if self.empty_log != empty_log {
                println!("VOICEMEMOS_EMPTY {}", empty_log);
                self.empty_log = empty_log;
            }
            markhor_appkit::heading_box(&ctx, 24, 16, hg.heading_max, &m, &t, "Voice Notes");
            // v0.0.145: boxed status lines (were the
            // last unbounded draw_text in this app).
            // Measure every canonical line so the
            // geometry log proves the bounds even for
            // states this machine cannot show (no mic
            // here, so no Recording/device line).
            let (line_max, _) =
                voice_lines_geometry(w, m.spacing_lg, m.spacing_sm);
            let trim_max = trim_label_max as f64;
            let measure = |size: f64, weight: markhor_render::Weight, text: &str| {
                markhor_render::text_size(&ctx, &m.font_family, size, weight, text)
                    .0.round() as i32
            };
            let lines_log = format!(
                "font_size_x10={} w={} line_max_w={} trim_max_w={} rec_w={} nomic_w={} device_w={} trim_w={} wave_w={}",
                (m.font_size * 10.0).round() as i32, w,
                line_max.round() as i32, trim_max.round() as i32,
                measure(m.font_size + 4.0, markhor_render::Weight::Semibold,
                    "● Recording 59:59"),
                measure(m.font_size, markhor_render::Weight::Normal,
                    "No microphone found — playback only"),
                measure(m.font_size, markhor_render::Weight::Normal,
                    "Default microphone"),
                measure(m.font_size, markhor_render::Weight::Semibold,
                    "59:59 – 59:59 of 59:59"),
                measure(m.small_font_size, markhor_render::Weight::Normal,
                    "Waveform available for PCM WAV memos"));
            if !self.lines_log.contains(&lines_log) {
                println!("VOICEMEMOS_LINES {}", lines_log);
                self.lines_log.push(lines_log);
            }
            // R74: no search field until there are memos to search.
            if !self.memos.is_empty() {
                markhor_appkit::search_field(&ctx, &mut self.hits, hg.search_x, 12, hg.search_w, &self.f_search, self.f_search_c, self.focus == 2, "Search memos", "field:search", Some("search:clear"), &m, &t);
            }
            if self.recording.is_some() {
                let el = rec_elapsed(self.rec_base, self.rec_started,
                    self.rec_paused, std::time::Instant::now());
                markhor_render::draw_text_box(&ctx, 24.0, 64.0, line_max, &m.font_family, m.font_size + 4.0, markhor_render::Weight::Semibold, markhor_theme::Rgba::rgb("#ff453a"), &format!("{} {}", if self.rec_paused { "❚❚ Paused" } else { "● Recording" }, fmt_dur(el)), false);
                markhor_appkit::button(&ctx, &mut self.hits, 24, 100, hg.stop_w, "Stop", true, "stop", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, 24 + hg.stop_w + 8, 100, 110,
                    if self.rec_paused { "Resume" } else { "Pause" }, self.rec_paused,
                    "record:pause", &m, &t);
                // Input level meter from the recording file tail.
                let meter_x = 24 + hg.stop_w + 146;
                let meter_w = (w - meter_x - 24).clamp(60, 260);
                markhor_render::fill_rounded(&ctx, meter_x as f64, 108.0,
                    meter_w as f64, 10.0, markhor_appkit::pill_radius(10.0), t.colors.c(&t.colors.border));
                let lvl = if self.rec_paused { 0.0 } else { self.rec_level };
                let colour = if lvl > 0.85 {
                    markhor_theme::Rgba::rgb("#ff453a")
                } else if lvl > 0.6 {
                    markhor_theme::Rgba::rgb("#ff9f0a")
                } else {
                    t.colors.c(&t.colors.accent)
                };
                markhor_render::fill_rounded(&ctx, meter_x as f64, 108.0,
                    meter_w as f64 * lvl, 10.0, markhor_appkit::pill_radius(10.0), colour);
                markhor_render::draw_text_box(&ctx, meter_x as f64, 122.0, meter_w as f64,
                    &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary), "Input level", false);
            } else if self.device_rx.is_some() {
                markhor_render::draw_text_box(&ctx, 24.0, 66.0, line_max, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Looking for a microphone…", false);
            } else if self.device.is_none() && !self.memos.is_empty() {
                markhor_render::draw_text_box(&ctx, 24.0, 66.0, line_max, &m.font_family, m.font_size, markhor_render::Weight::Normal, markhor_appkit::error_ink(&t), "No microphone found — playback only", false);
            } else if let Some((_, label)) = self.device {
                markhor_render::draw_text_box(&ctx, 24.0, 66.0, line_max, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), label, false);
                markhor_appkit::button(&ctx, &mut self.hits, 24, 92, hg.record_w, "● Record", false, "record", &m, &t);
            }
            if self.selected.is_some() {
                markhor_appkit::text_field(&ctx, &mut self.hits, sg.xs[0], rename_y(&m), sg.ws[0], &self.f_rename, self.f_rename_c, self.focus == 1, "Rename selected memo", "field:rename", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, sg.xs[1], rename_y(&m) + 1, sg.ws[1], "Rename", false, "rename", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, sg.xs[2], rename_y(&m) + 1, sg.ws[2], "Export", false, "export", &m, &t);
            }
            // v0.0.35 trim controls row (only with a selection).
            if self.selected.is_some() {
                markhor_appkit::button(&ctx, &mut self.hits, 24, trim_y(&m), trim_toggle_w, if self.trim_mode { "Done" } else { "Trim…" }, self.trim_mode, "trim:toggle", &m, &t);
                if self.trim_mode {
                    if let Some(sel) = self.selected.and_then(|i| self.memos.get(i)) {
                        let label = format!("{} – {} of {}", fmt_dur(sel.dur * self.trim_start), fmt_dur(sel.dur * self.trim_end), fmt_dur(sel.dur));
                        markhor_render::draw_text_box(&ctx, 146.0, 136.0, trim_max, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &label, false);
                    }
                    markhor_appkit::button(&ctx, &mut self.hits, tg.xs[0], trim_y(&m), tg.ws[0], "Save Copy", false, "trim:save-as", &m, &t);
                    markhor_appkit::button(&ctx, &mut self.hits, tg.xs[1], trim_y(&m), tg.ws[1], "Replace", false, "trim:replace", &m, &t);
                    markhor_appkit::button(&ctx, &mut self.hits, tg.xs[2], trim_y(&m), tg.ws[2], "Undo Trim", false, "trim:undo", &m, &t);
                }
            }
            // v0.0.49: list starts below the Trim row
            // (128 + button_height + spacing_sm); at 150 the
            // first memo row painted over the Trim button's
            // bottom edge. Trim mode keeps its taller header.
            let list_y = self.list_top(&m);
            if self.memos.is_empty() && self.device.is_none() && self.device_rx.is_none() {
                let bottom = markhor_appkit::empty_state_w(&ctx, &mut self.icons, "audio-input-microphone", "No microphone found", "Connect a microphone, then check again — or review the input in Sound settings.", eg.cx as f64, h as f64 / 2.0 + 10.0, eg.w as f64, &m, &t);
                let bw = markhor_appkit::button_width(&ctx, "Sound Settings", &m)
                    .max(markhor_appkit::button_width(&ctx, "Check Again", &m)).max(140);
                let by = (bottom as i32 + m.spacing_md).min(h - 60);
                markhor_appkit::button(&ctx, &mut self.hits, eg.cx - bw - 6, by, bw, "Check Again", true, "mic:retry", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, eg.cx + 6, by, bw, "Sound Settings", false, "settings:sound", &m, &t);
            } else if self.memos.is_empty() {
                markhor_appkit::empty_state_w(&ctx, &mut self.icons, "audio-input-microphone", "No Recordings Yet", "Press Record to capture your first voice memo.", eg.cx as f64, h as f64 / 2.0 + 30.0, eg.w as f64, &m, &t);
            } else {
                let q = self.f_search.trim().to_lowercase();
                let visible: Vec<usize> = self.memos.iter().enumerate().filter(|(_, memo)| q.is_empty() || memo.name.to_lowercase().contains(&q)).map(|(i, _)| i).collect();
                let mut y = list_y;
                // v0.0.78: exactly the visible-row count
                // the scrollbar geometry uses, so rows
                // never paint over the waveform node.
                for &i in visible.iter().skip(self.scroll.max(0) as usize)
                    .take(list_visible_rows(h, list_y, &m).max(0) as usize) {
                    let memo = &self.memos[i];
                    self.hits.push(24, y, rg.row_w, list_row_h(&m), &format!("memo:{}", i));
                    let bg = if self.selected == Some(i) { t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA) } else { t.colors.c(&t.colors.surface) };
                    markhor_render::fill_rounded(&ctx, 24.0, y as f64, rg.row_w as f64, list_row_h(&m) as f64, m.selection_radius, bg);
                    markhor_render::draw_text_box(&ctx, 40.0, y as f64 + m.spacing_sm as f64, rg.name_max as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &memo.name, false);
                    markhor_render::draw_text_box(&ctx, 40.0, y as f64 + dur_dy(&m) as f64, rg.dur_max as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &fmt_dur(memo.dur), false);
                    let is_playing = self.playing.is_some() && self.playing_idx == Some(i);
                    markhor_appkit::button(&ctx, &mut self.hits, rg.play_x, y + 9, rg.play_w,
                        markhor_appkit::play_pause_label(is_playing, self.play_paused),
                        is_playing, &format!("play:{}", i), &m, &t);
                    markhor_appkit::button(&ctx, &mut self.hits, rg.del_x, y + 9, rg.del_w, "Delete", false, &format!("del:{}", i), &m, &t);
                    y += list_row_pitch(&m);
                }
                // v0.0.78 memo-list scrollbar thumb
                // (shared appkit math, one geometry
                // helper for paint + hit-test), only
                // while shown per scrollbar_visibility.
                if self.scrollbar_shown(&m) {
                    if let Some(sb) = list_scrollbar(w, h, list_y, visible.len(), self.scroll, &self.theme.metrics) {
                        markhor_render::fill_rounded(&ctx, sb.track_x as f64, sb.thumb_y as f64,
                            markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                            t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
                    }
                }
                // Waveform + timeline of the selected memo.
                if let Some(sel) = self.selected.and_then(|i| self.memos.get(i)) {
                    let wy = h - 104;
                    // r300fix3: one progress fraction for
                    // header, bars, playhead and time bar:
                    // the drag preview while scrubbing,
                    // else the live ffplay position.
                    let (play_pos, _) = *self.play_state.lock().unwrap();
                    let is_current = self.playing.is_some()
                        && self.selected == self.playing_idx;
                    let shown_pos = if let Some(f) = self.seek_drag {
                        f * sel.dur
                    } else if is_current {
                        play_pos.clamp(0.0, sel.dur.max(0.0))
                    } else {
                        0.0
                    };
                    let shown_frac = if sel.dur > 0.0 {
                        (shown_pos / sel.dur).clamp(0.0, 1.0)
                    } else {
                        0.0
                    };
                    // v0.0.120: boxed waveform header
                    // (was unbounded; a long memo name
                    // ran past the edge).
                    let header = if is_current || self.seek_drag.is_some() {
                        format!("{} \u{b7} {} / {}", sel.name, fmt_dur(shown_pos), fmt_dur(sel.dur))
                    } else {
                        format!("{} \u{b7} {}", sel.name, fmt_dur(sel.dur))
                    };
                    let (hw, _) = markhor_render::text_size(&ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, &header);
                    let header_max = header_max_w(w, m.spacing_lg);
                    let header_log = format!("line_w={} max_w={} x=24 w={} chars={}",
                        hw.round() as i32, header_max.round() as i32, w,
                        header.chars().count());
                    if !self.header_log.contains(&header_log) {
                        println!("VOICEMEMOS_WAVE_HEADER {}", header_log);
                        self.header_log.push(header_log);
                    }
                    markhor_render::draw_text_box(&ctx, 24.0, wy as f64, header_max, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), &header, false);
                    if self.peaks.is_empty() {
                        markhor_render::draw_text_box(&ctx, 24.0, (wy + 26) as f64, line_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Waveform available for PCM WAV memos", false);
                    } else {
                        let bw = pane_w(w, 48) as f64 / self.peaks.len() as f64;
                        for (i, peak) in self.peaks.iter().enumerate() {
                            let (bars_top, area_h, _) = wave_geom(&m);
                            let bh = (peak * area_h as f64).max(2.0).min(area_h as f64);
                            let frac = (i as f64 + 0.5) / self.peaks.len() as f64;
                            // Trim: inside/outside selection.
                            // Playback: played bars accent,
                            // unplayed muted (progress).
                            let colour = if self.trim_mode {
                                if frac >= self.trim_start && frac <= self.trim_end {
                                    t.colors.c(&t.colors.accent)
                                } else {
                                    t.colors.c(&t.colors.text_secondary).with_alpha(0.35)
                                }
                            } else if frac <= shown_frac {
                                t.colors.c(&t.colors.accent)
                            } else {
                                t.colors.c(&t.colors.text_secondary).with_alpha(0.45)
                            };
                            markhor_render::fill_rounded(&ctx, 24.0 + i as f64 * bw, wy as f64 + bars_top as f64 + (area_h as f64 - bh) / 2.0, (bw - 2.0).max(0.0).min(bw), bh, 1.0, colour);
                        }
                        if (is_current || self.seek_drag.is_some()) && sel.dur > 0.0 {
                            let hx = 24.0 + shown_frac * pane_w(w, 48) as f64;
                            let (bars_top, area_h, _) = wave_geom(&m);
                            markhor_render::fill_rounded(&ctx, hx - 1.0,
                                wy as f64 + (bars_top - 4) as f64, 2.0,
                                (area_h + 8) as f64, 1.0,
                                markhor_theme::Rgba::rgb("#ff453a"));
                        }
                    }
                    if self.trim_mode {
                        if !self.peaks.is_empty() {
                            // Selection handles + hint (drag on the waveform).
                            let wave_w = pane_w(w, 48) as f64;
                            for frac in [self.trim_start, self.trim_end] {
                                let hx = 24.0 + frac * wave_w;
                                let (bars_top, area_h, _) = wave_geom(&m);
                                markhor_render::fill_rounded(&ctx, hx - 1.5, wy as f64 + (bars_top - 4) as f64, 3.0, (area_h + 8) as f64, 1.5, t.colors.c(&t.colors.text));
                            }
                        }
                        // v0.0.121: boxed trim hint
                        // (was unbounded; at narrow
                        // widths it ran past the edge).
                        let hint = "Drag on the waveform to set the trim start/end, then Save Copy or Replace (Replace keeps an undo backup).";
                        let (hintw, _) = markhor_render::text_size(&ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, hint);
                        let hint_max = trim_hint_max_w(w, m.spacing_lg);
                        let hint_log = format!("line_w={} max_w={} x=24 w={} chars={}",
                            hintw.round() as i32, hint_max.round() as i32, w,
                            hint.chars().count());
                        if !self.trim_hint_log.contains(&hint_log) {
                            println!("VOICEMEMOS_TRIM_HINT {}", hint_log);
                            self.trim_hint_log.push(hint_log);
                        }
                        markhor_render::draw_text_box(&ctx, 24.0, (wy + wave_geom(&m).2) as f64, hint_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), hint, false);
                    } else {
                        // r300fix3 explicit time bar under
                        // the waveform: track, filled
                        // portion, knob, elapsed left and
                        // remaining right. Same x span as
                        // the bars; click/drag seeks (see
                        // timeline_pointer). Painted even
                        // without PCM peaks, so non-WAV
                        // memos still have a working bar.
                        let (track_y, labels_y) = timeline_geom();
                        let track_w = pane_w(w, 48) as f64;
                        markhor_render::fill_rounded(&ctx, 24.0,
                            (wy + track_y) as f64, track_w, 4.0, 2.0,
                            t.colors.c(&t.colors.border));
                        if shown_frac > 0.0 {
                            markhor_render::fill_rounded(&ctx, 24.0,
                                (wy + track_y) as f64,
                                (track_w * shown_frac).max(4.0).min(track_w),
                                4.0, 2.0, t.colors.c(&t.colors.accent));
                        }
                        let kx = 24.0 + shown_frac * track_w;
                        ctx.new_path();
                        ctx.arc(kx, (wy + track_y + 2) as f64, 6.0,
                            0.0, std::f64::consts::TAU);
                        markhor_render::set(&ctx, t.colors.c(&t.colors.accent));
                        let _ = ctx.fill();
                        let elapsed = fmt_dur(shown_pos);
                        let remaining = format!("-{}",
                            fmt_dur((sel.dur - shown_pos).max(0.0)));
                        let label_max = (track_w / 2.0 - 8.0).max(0.0);
                        markhor_render::draw_text_box(&ctx, 24.0,
                            (wy + labels_y) as f64, label_max,
                            &m.font_family, m.small_font_size,
                            markhor_render::Weight::Normal,
                            t.colors.c(&t.colors.text_secondary),
                            &elapsed, false);
                        let (rw, _) = markhor_render::text_size(&ctx,
                            &m.font_family, m.small_font_size,
                            markhor_render::Weight::Normal, &remaining);
                        markhor_render::draw_text_box(&ctx,
                            (w - 24) as f64 - rw.min(label_max),
                            (wy + labels_y) as f64, label_max,
                            &m.font_family, m.small_font_size,
                            markhor_render::Weight::Normal,
                            t.colors.c(&t.colors.text_secondary),
                            &remaining, false);
                    }
                }
            }
            // v0.0.119: boxed status line (was
            // unbounded; a long memo name / exported
            // path ran past the edge).
            let (stw, _) = markhor_render::text_size(&ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &self.status);
            let status_max = status_max_w(w, m.spacing_lg);
            let status_log = format!("line_w={} max_w={} x=24 w={} chars={}",
                stw.round() as i32, status_max.round() as i32, w,
                self.status.chars().count());
            if !self.status_log.contains(&status_log) {
                println!("VOICEMEMOS_STATUS {}", status_log);
                self.status_log.push(status_log);
            }
            markhor_render::draw_text_box(&ctx, 24.0, (h - 24) as f64, status_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.status, false);
            markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        }
    }

    fn select(&mut self, i: usize) {
        self.selected = Some(i);
        if let Some(memo) = self.memos.get(i) {
            self.f_rename = memo.name.clone();
            self.f_rename_c = self.f_rename.len();
            self.peaks = waveform_peaks(&memo.path, 64);
            self.trim_start = 0.0;
            self.trim_end = 1.0;
            self.seek_drag = None;
        }
    }

    /// Waveform trim drag: press/drag on the waveform moves the
    /// nearer handle. Returns true when the point is on it.
    fn trim_pointer(&mut self, x: i32, y: i32, press: bool) -> bool {
        if !self.trim_mode || self.selected.is_none() || self.peaks.is_empty() {
            return false;
        }
        let wy = self.h - 104;
        if x < 24 || x > self.w - 24 || y < wy + 14 || y > wy + 66 {
            return false;
        }
        let frac = ((x - 24) as f64 / (self.w - 48) as f64).clamp(0.0, 1.0);
        if press {
            self.trim_drag = Some((frac - self.trim_start).abs() <= (frac - self.trim_end).abs());
        }
        match self.trim_drag {
            Some(true) => self.trim_start = frac.min(self.trim_end - 0.01).max(0.0),
            Some(false) => self.trim_end = frac.max(self.trim_start + 0.01).min(1.0),
            None => return false,
        }
        if press {
            println!("VOICEMEMOS_TRIM_SELECT start={:.3} end={:.3}", self.trim_start, self.trim_end);
        }
        self.draw();
        true
    }

    fn start_play(&mut self, i: usize, at_secs: f64) {
        let Some(memo) = self.memos.get(i).cloned() else { return };
        if let Some(mut c) = self.playing.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        *self.play_state.lock().unwrap() = (at_secs, memo.dur);
        let mut cmd = Command::new("ffplay");
        cmd.args(["-nodisp", "-autoexit", "-loglevel", "info"]);
        if at_secs > 0.05 {
            cmd.args(["-ss", &format!("{:.2}", at_secs)]);
        }
        if let Some(f) = speed_filter(self.play_speed) {
            cmd.args(["-af", &f]);
        }
        let mut child = cmd
            .arg(&memo.path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .ok();
        if let Some(c) = child.as_mut() {
            if let Some(err) = c.stderr.take() {
                let state = self.play_state.clone();
                let dur = memo.dur;
                std::thread::spawn(move || {
                    use std::io::Read as _;
                    let mut err = err;
                    let mut buf = [0u8; 4096];
                    let mut text = String::new();
                    loop {
                        match err.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                text.push_str(&String::from_utf8_lossy(&buf[..n]));
                                // Status segments are \r-separated.
                                // r300fix3: parse ONLY status
                                // segments (parse_ffplay_position)
                                // — the old first-float-in-stream
                                // parse latched onto the banner
                                // version ("ffplay version 9.1")
                                // and froze the timeline at 9.1 s.
                                // Position is absolute media time
                                // (ffplay -ss included); no offset.
                                let mut latest = None;
                                for seg in text.split(['\r', '\n']) {
                                    if let Some(v) = parse_ffplay_position(seg) {
                                        latest = Some(v);
                                    }
                                }
                                if let Some(v) = latest {
                                    let mut g = state.lock().unwrap();
                                    g.0 = if dur > 0.0 { v.min(dur) } else { v };
                                }
                                if text.len() > 8192 {
                                    let tail = text.split(['\r', '\n'])
                                        .last().unwrap_or("").to_string();
                                    text = tail;
                                }
                            }
                        }
                    }
                });
            }
        }
        if child.is_none() {
            // Honest backend failure, not a fake Playing.
            self.playing = None;
            self.playing_idx = None;
            self.play_paused = false;
            self.status = "Could not start ffplay \u{2014} install ffmpeg to play recordings".into();
            println!("VOICEMEMOS_PLAY_FAILED name={}", memo.name);
            return;
        }
        self.playing = child;
        self.playing_idx = Some(i);
        self.play_paused = false;
        self.status = format!("Playing {} at {}", memo.name, speed_label(self.play_speed));
        println!("VOICEMEMOS_PLAY name={} speed={} at={:.2}",
            memo.name, self.play_speed, at_secs);
    }

    /// r300fix3 timeline press/drag (outside trim
    /// mode): press on the waveform OR the time bar
    /// starts a scrub preview; motion drags it;
    /// release commits. Works without PCM peaks (the
    /// bar is always painted). Returns true when the
    /// point is on the timeline.
    fn timeline_pointer(&mut self, x: i32, y: i32, press: bool) -> bool {
        if self.trim_mode {
            return false;
        }
        let Some(i) = self.selected else { return false };
        let Some(memo) = self.memos.get(i) else { return false };
        if !(memo.dur.is_finite() && memo.dur > 0.0) {
            return false;
        }
        let wy = self.h - 104;
        if press {
            // Waveform band through the time-bar labels.
            if x < 16 || x > self.w - 16 || y < wy + 14 || y > wy + 78 {
                return false;
            }
        } else if self.seek_drag.is_none() {
            return false;
        }
        let frac = seek_frac_at_x(x, self.w);
        if self.seek_drag.map(|f| (f - frac).abs() > 0.0005).unwrap_or(true) {
            self.seek_drag = Some(frac);
            println!("VOICEMEMOS_SEEK_DRAG frac={:.3} at={:.2}",
                frac, seek_time_at_x(x, self.w, memo.dur));
            self.draw();
        }
        true
    }

    /// Release after a timeline press/drag: commit the
    /// seek. ffplay cannot seek in place, so playback
    /// restarts at the offset (honest restart); a
    /// paused memo stays paused at the new position.
    fn timeline_release(&mut self) -> bool {
        let Some(frac) = self.seek_drag.take() else { return false };
        let Some(i) = self.selected else { return false };
        let Some(memo) = self.memos.get(i).cloned() else { return false };
        let at = seek_commit_time(frac, memo.dur);
        let was_paused = self.playing.is_some()
            && self.playing_idx == Some(i) && self.play_paused;
        println!("VOICEMEMOS_SEEK frac={:.3} at={:.2}", frac, at);
        self.start_play(i, at);
        if was_paused {
            if let Some(c) = &self.playing {
                let _ = Command::new("kill")
                    .args(["-STOP", &c.id().to_string()]).status();
            }
            self.play_paused = true;
            self.status = format!("Paused at {} / {}",
                fmt_dur(at), fmt_dur(memo.dur));
        }
        self.draw();
        true
    }

    fn act(&mut self, action: &str) {
        // R70 obvious next click: no-mic was a dead end
        // ("reopen Voice Notes"). Re-probe in place, or
        // jump to Sound settings to fix the input.
        if action == "mic:retry" {
            if self.device_rx.is_none() {
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let _ = tx.send(probe_device());
                });
                self.device_rx = Some(rx);
                self.status = "Looking for a microphone…".into();
            }
            self.draw();
            return;
        }
        if action == "settings:sound" {
            let _ = Command::new("markhor-settings")
                .args(["--page", "sound"]).spawn();
            return;
        }
        if action == "record:pause" {
            if let Some(c) = &self.recording {
                if self.rec_paused {
                    let _ = Command::new("kill")
                        .args(["-CONT", &c.id().to_string()]).status();
                    self.rec_started = std::time::Instant::now();
                    self.rec_paused = false;
                    self.status = "Recording…".into();
                } else {
                    let _ = Command::new("kill")
                        .args(["-STOP", &c.id().to_string()]).status();
                    self.rec_base += self.rec_started.elapsed().as_secs_f64();
                    self.rec_paused = true;
                    self.status = "Paused — the gap is not recorded".into();
                }
                println!("VOICEMEMOS_REC_PAUSED paused={}", self.rec_paused);
            }
            self.draw();
            return;
        }
        if action.starts_with("trim:") {
            match action {
                "trim:toggle" => {
                    self.trim_mode = !self.trim_mode;
                    self.status = if self.trim_mode { "Trim: drag on the waveform to choose start/end".into() } else { String::new() };
                    println!("VOICEMEMOS_TRIM_MODE on={}", self.trim_mode);
                }
                "trim:save-as" | "trim:replace" => {
                    if let Some(memo) = self.selected.and_then(|i| self.memos.get(i)) {
                        let (name, dur) = (memo.name.clone(), memo.dur);
                        match trim_memo(&name, dur * self.trim_start, dur * self.trim_end, action == "trim:replace") {
                            Ok(path) => {
                                self.status = format!("Trimmed {} – {} saved", fmt_dur(dur * self.trim_start), fmt_dur(dur * self.trim_end));
                                self.memos = list_memos();
                                let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
                                if let Some(i) = self.memos.iter().position(|mm| mm.name == stem) { self.select(i); }
                            }
                            Err(e) => self.status = format!("Trim failed: {}", e),
                        }
                    }
                }
                "trim:undo" => {
                    if let Some(memo) = self.selected.and_then(|i| self.memos.get(i)) {
                        let name = memo.name.clone();
                        match undo_trim(&name) {
                            Ok(_) => {
                                self.status = "Trim undone — original restored".into();
                                self.memos = list_memos();
                                if let Some(i) = self.memos.iter().position(|mm| mm.name == name) { self.select(i); }
                            }
                            Err(e) => self.status = format!("Undo trim failed: {}", e),
                        }
                    }
                }
                _ => {}
            }
            self.draw();
            return;
        }
        if action.starts_with("edit:") {
            self.edit_action(action);
            self.draw();
            return;
        }
        if let Some(i) = action.strip_prefix("memo:") {
            if let Ok(i) = i.parse::<usize>() {
                self.select(i);
            }
            self.draw();
            return;
        }
        if action == "about" {
            markhor_core::apps::launch(&["markhor-settings".into(), "--about-app".into(), "markhor-voicememos".into()]);
            return;
        }
        if action == "field:rename" {
            self.focus = 1;
        } else if action == "search:clear" {
            self.f_search.clear(); self.f_search_c = 0; self.focus = 2;
        } else if action == "field:search" {
            self.focus = 2;
        } else if action == "rename" {
            if let Some(memo) = self.selected.and_then(|i| self.memos.get(i)) {
                let old = memo.name.clone();
                match rename_memo(&old, &self.f_rename) {
                    Ok(_) => {
                        self.memos = list_memos();
                        if let Some(i) = self.memos.iter().position(|m| m.name == self.f_rename.trim()) {
                            self.select(i);
                        }
                        self.status = "Renamed".into();
                    }
                    Err(e) => self.status = format!("Rename failed: {}", e),
                }
            }
        } else if action == "export" {
            if let Some(memo) = self.selected.and_then(|i| self.memos.get(i)) {
                let dest = markhor_core::home_dir().join("Downloads");
                match export_memo(&memo.name.clone(), &dest) {
                    Ok(path) => self.status = format!("Exported to {}", path.to_string_lossy()),
                    Err(e) => self.status = format!("Export failed: {}", e),
                }
            }
        } else if action == "record" {
            if let Some((fmt, _)) = self.device {
                let dt = markhor_appkit::now_local();
                let name = format!("memo-{:04}-{:02}-{:02}-{:02}{:02}{:02}", dt.date.y, dt.date.m, dt.date.d, dt.h, dt.mi, dt.s);
                let path = memos_dir().join(format!("{}.wav", name));
                let child = if fmt == "parec" {
                    // Raw s16le capture; converted to WAV on stop.
                    let raw = path.with_extension("raw");
                    std::fs::File::create(&raw).ok().and_then(|f| {
                        Command::new("parec")
                            .args(["--format=s16le", "--rate=44100", "--channels=1"])
                            .stdin(Stdio::null())
                            .stdout(Stdio::from(f))
                            .stderr(Stdio::null())
                            .spawn()
                            .ok()
                    }).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::Other, "parec failed"))
                } else {
                    Command::new("ffmpeg")
                        .args(["-y", "-loglevel", "error", "-f", fmt, "-i", "default"])
                        .arg(&path)
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                };
                match child {
                    Ok(c) => {
                        self.recording = Some(c);
                        self.rec_paused = false;
                        self.rec_base = 0.0;
                        self.rec_level = 0.0;
                        self.rec_started = std::time::Instant::now();
                        self.rec_path = Some(path);
                        self.status = "Recording…".into();
                    }
                    Err(e) => self.status = format!("ffmpeg failed to start: {}", e),
                }
            }
        } else if action == "stop" {
            if let Some(mut c) = self.recording.take() {
                if self.rec_paused {
                    let _ = Command::new("kill")
                        .args(["-CONT", &c.id().to_string()]).status();
                    self.rec_paused = false;
                }
                // SIGINT lets ffmpeg finalise the WAV header.
                let _ = Command::new("kill").args(["-INT", &c.id().to_string()]).status();
                let _ = c.wait();
                // Round-4: conversion failure deleted the raw
                // capture and still claimed "Saved". Keep the
                // raw file and say so when the memo did not
                // actually land.
                let mut saved = true;
                if let Some(path) = self.rec_path.take() {
                    let raw = path.with_extension("raw");
                    if raw.exists() {
                        let converted = Command::new("ffmpeg")
                            .args(["-y", "-loglevel", "error", "-f", "s16le", "-ar", "44100", "-ac", "1", "-i"])
                            .arg(&raw)
                            .arg(&path)
                            .status()
                            .map(|st| st.success())
                            .unwrap_or(false);
                        if converted {
                            let _ = std::fs::remove_file(&raw);
                        } else {
                            saved = false;
                            println!("VOICEMEMO_CONVERT_FAILED raw={} kept", raw.display());
                        }
                    }
                    if saved {
                        saved = path.metadata().map(|m| m.len() > 0).unwrap_or(false);
                    }
                }
                self.status = if saved {
                    "Saved".into()
                } else {
                    "Recording could not be saved \u{2014} raw capture kept".into()
                };
                self.memos = list_memos();
            }
        } else if let Some(i) = action.strip_prefix("play:") {
            if let Ok(i) = i.parse::<usize>() {
                if self.playing.is_some() && self.playing_idx == Some(i) {
                    if let Some(c) = &self.playing {
                        let sig = if self.play_paused { "-CONT" } else { "-STOP" };
                        let _ = Command::new("kill")
                            .args([sig, &c.id().to_string()]).status();
                    }
                    self.play_paused = !self.play_paused;
                    self.status = if self.play_paused {
                        "Paused".into()
                    } else {
                        "Playing".into()
                    };
                    println!("VOICEMEMOS_PLAY_PAUSED paused={}", self.play_paused);
                } else {
                    self.select(i);
                    self.start_play(i, 0.0);
                }
            }
        } else if let Some(i) = action.strip_prefix("del:") {
            if let Some(memo) = i.parse::<usize>().ok().and_then(|i| self.memos.get(i)) {
                let name = memo.name.clone();
                let _ = std::fs::remove_file(&memo.path);
                self.selected = None;
                self.peaks.clear();
                self.memos = list_memos();
                self.status = format!("Deleted {}", name);
            }
        }
        self.draw();
    }
    // ---- Item I1: memo row context menu ----

    fn open_memo_menu(&mut self, i: usize, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        if i >= self.memos.len() {
            return;
        }
        self.menu_memo = Some(i);
        self.menu.open(
            &self.conn,
            x,
            y,
            vec![
                MenuItem::new("Play", "ctx:play"),
                MenuItem::submenu("Playback Speed", PLAY_SPEEDS.iter()
                    .map(|sp| MenuItem::checked(
                        &speed_label(*sp),
                        &format!("ctx:speed:{}", sp),
                        (self.play_speed - sp).abs() < f64::EPSILON,
                    ))
                    .collect()),
                MenuItem::new("Rename", "ctx:rename"),
                MenuItem::new("Export to Downloads", "ctx:export"),
                MenuItem::new("Trim…", "ctx:trim"),
                MenuItem::new("Copy File Path", "ctx:copy-path"),
                MenuItem::separator(),
                MenuItem::new("Delete", "ctx:delete"),
            ],
        );
        println!("VOICEMEMOS_MENU idx={}", i);
    }

    fn memos_menu_action(&mut self, action: &str) {
        let Some(i) = self.menu_memo else { return };
        match action {
            "ctx:play" => self.act(&format!("play:{}", i)),
            _ if action.starts_with("ctx:speed:") => {
                if let Ok(sp) = action["ctx:speed:".len()..].parse::<f64>() {
                    if PLAY_SPEEDS.contains(&sp) {
                        self.play_speed = sp;
                        self.status = format!("Playback speed {}", speed_label(sp));
                        println!("VOICEMEMOS_SPEED speed={}", sp);
                    }
                }
            }
            "ctx:rename" => {
                self.select(i);
                self.focus = 1;
            }
            "ctx:export" => {
                self.select(i);
                self.act("export");
            }
            "ctx:trim" => {
                self.select(i);
                if !self.trim_mode { self.act("trim:toggle"); }
            }
            "ctx:delete" => self.act(&format!("del:{}", i)),
            "ctx:copy-path" => {
                if let Some(memo) = self.memos.get(i) {
                    let p = memo.path.to_string_lossy().to_string();
                    self.clip.set_text(&self.conn, &p);
                    println!("VOICEMEMOS_COPY kind=path value={}", p);
                    self.status = "File path copied".into();
                }
            }
            _ => {}
        }
        self.draw();
    }
}

impl Memos {
    fn edit_action(&mut self, action: &str) {
        let (text, cursor) = match self.focus {
            1 => (&mut self.f_rename, &mut self.f_rename_c),
            2 => (&mut self.f_search, &mut self.f_search_c),
            _ => return,
        };
        let sel = self.edit_anchor.map(|a| (a.min(*cursor), a.max(*cursor))).filter(|(a, b)| a != b);
        match action {
            "edit:select-all" => { self.edit_anchor = Some(0); *cursor = text.len(); }
            "edit:copy" => {
                let t = match sel { Some((a, b)) => text[a..b].to_string(), None => text.clone() };
                self.clip.set_text(&self.conn, &t);
            }
            "edit:cut" => {
                let (a, b) = sel.unwrap_or((0, text.len()));
                let t = text[a..b].to_string();
                self.clip.set_text(&self.conn, &t);
                text.replace_range(a..b, "");
                *cursor = a;
                self.edit_anchor = None;
            }
            "edit:paste" => {
                if let Some(t) = self.clip.get_text(&self.conn) {
                    let t = t.replace('\n', " ");
                    if let Some((a, b)) = sel {
                        text.replace_range(a..b, &t);
                        *cursor = a + t.len();
                    } else {
                        text.insert_str(*cursor, &t);
                        *cursor += t.len();
                    }
                    self.edit_anchor = None;
                }
            }
            _ => {}
        }
    }

    fn key(&mut self, detail: u8, state: u16) {
        // v0.0.20 Tab traversal across appkit controls.
        if true {
            if let Some(fk) = self.tracker.focus_key(&self.hits, detail, state) {
                match fk {
                    markhor_appkit::FocusKey::Moved(a, kind) => {
                        println!("FOCUS app=voicememos action={}", a);
                        if kind == markhor_appkit::HitKind::TextField { self.act(&a); } else { self.focus = 0; self.draw(); }
                    }
                    markhor_appkit::FocusKey::Activate(a) => {
                        println!("CONTROL_ACTIVATE app=voicememos action={}", a);
                        self.act(&a);
                    }
                }
                return;
            }
        }
        let cmd = state & 64 != 0 && state & 4 != 0; // Cmd = Super+Ctrl
        let Some(key) = markhor_appkit::decode_key(detail, state) else { return };
        if cmd {
            if let markhor_appkit::Key::Char(c) = key {
                match c.to_ascii_lowercase() {
                    'f' => { self.focus = 2; self.draw(); }
                    'r' => self.act(if self.recording.is_some() { "stop" } else { "record" }),
                    'a' => { self.edit_action("edit:select-all"); self.draw(); }
                    'c' => { self.edit_action("edit:copy"); self.draw(); }
                    'x' => { self.edit_action("edit:cut"); self.draw(); }
                    'v' => { self.edit_action("edit:paste"); self.draw(); }
                    'q' => std::process::exit(0),
                    _ => {}
                }
            }
            return;
        }
        if self.focus != 0 {
            if key == markhor_appkit::Key::Enter {
                if self.focus == 1 { self.act("rename"); } else { self.focus = 0; self.draw(); }
                return;
            }
            if key == markhor_appkit::Key::Escape {
                self.focus = 0;
                self.draw();
                return;
            }
            self.edit_anchor = None;
            let changed = if self.focus == 1 {
                markhor_appkit::edit_line(&mut self.f_rename, &mut self.f_rename_c, &key)
            } else {
                markhor_appkit::edit_line(&mut self.f_search, &mut self.f_search_c, &key)
            };
            if changed {
                self.scroll = 0;
                self.draw();
            }
            return;
        }
        match key {
            markhor_appkit::Key::Char(' ') => {
                if let Some(i) = self.selected {
                    self.act(&format!("play:{}", i));
                }
            }
            markhor_appkit::Key::Down => {
                let n = self.memos.len();
                if n > 0 {
                    let i = self.selected.map(|i| (i + 1).min(n - 1)).unwrap_or(0);
                    self.select(i);
                    self.draw();
                }
            }
            markhor_appkit::Key::Up => {
                if let Some(i) = self.selected {
                    self.select(i.saturating_sub(1));
                    self.draw();
                }
            }
            markhor_appkit::Key::Delete => {
                if let Some(i) = self.selected {
                    self.act(&format!("del:{}", i));
                }
            }
            _ => {}
        }
    }
}


/// 2026-12-20 audit S13-222: at 520x380 (and 640x420) with
/// the largest text this window clipped and overlapped its
/// own controls. The minimum is now a size the layout is
/// actually engineered and screenshot-tested for, and it
/// GROWS with the user's text size -- 20 pt text in a
/// window sized for 11 pt cannot be made honest by
/// ellipsising every label. The WM clamps resize/restore
/// to these hints (and a screen smaller than the minimum
/// still wins, wmcore::clamp_size); a live text-size
/// change re-publishes them and grows the window.
fn window_min() -> (i32, i32) {
    let f = markhor_theme::Theme::load().metrics().font_size;
    markhor_appkit::scaled_window_min(f, (560, 840), (460, 600))
}

fn window_size() -> markhor_appkit::WindowSize {
    let (mw, mh) = window_min();
    markhor_appkit::WindowSize::capped(mw, mh, 1120, 880)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 2 && args[1] == "--probe" {
        match probe_device() {
            Some((fmt, label)) => println!("VOICEMEMOS_DEVICE {} via {}", label, fmt),
            None => println!("VOICEMEMOS_DEVICE none\nVOICEMEMOS_NO_MIC"),
        }
        return;
    }
    if args.len() == 4 && args[1] == "--rename" {
        match rename_memo(&args[2], &args[3]) {
            Ok(_) => println!("VOICEMEMOS_RENAME_OK name={}", args[3]),
            Err(e) => println!("VOICEMEMOS_RENAME_FAIL {}", e),
        }
        return;
    }
    if args.len() >= 3 && args[1] == "--export" {
        let dest = args.get(3).map(std::path::PathBuf::from).unwrap_or_else(|| markhor_core::home_dir().join("Downloads"));
        match export_memo(&args[2], &dest) {
            Ok(path) => println!("VOICEMEMOS_EXPORT_OK path={}", path.to_string_lossy()),
            Err(e) => println!("VOICEMEMOS_EXPORT_FAIL {}", e),
        }
        return;
    }
    if args.len() == 2 && args[1] == "--list" {
        let memos = list_memos();
        for memo in &memos {
            println!("VOICEMEMOS_MEMO {} duration={:.1}", memo.name, memo.dur);
        }
        println!("VOICEMEMOS_LIST_OK count={}", memos.len());
        return;
    }
    if args.len() >= 5 && args[1] == "--trim" {
        let start: f64 = args[3].parse().unwrap_or(-1.0);
        let end: f64 = args[4].parse().unwrap_or(-1.0);
        let replace = args.iter().any(|a| a == "--replace");
        match trim_memo(&args[2], start, end, replace) {
            Ok(path) => {
                println!("VOICEMEMOS_TRIM_OK path={} duration={:.2}", path.to_string_lossy(), duration_of(&path));
            }
            Err(e) => {
                println!("VOICEMEMOS_TRIM_FAIL {}", e);
                std::process::exit(1);
            }
        }
        return;
    }
    if args.len() == 3 && args[1] == "--undo-trim" {
        match undo_trim(&args[2]) {
            Ok(path) => println!("VOICEMEMOS_UNDO_TRIM_OK path={} duration={:.2}", path.to_string_lossy(), duration_of(&path)),
            Err(e) => {
                println!("VOICEMEMOS_UNDO_TRIM_FAIL {}", e);
                std::process::exit(1);
            }
        }
        return;
    }
    if args.len() == 3 && args[1] == "--waveform" {
        let peaks = waveform_peaks(&std::path::PathBuf::from(&args[2]), 64);
        let max = peaks.iter().cloned().fold(0.0f64, f64::max);
        println!("VOICEMEMOS_WAVEFORM bars={} peak={:.3}", peaks.len(), max);
        return;
    }
    let (conn, win, w, h) = markhor_appkit::open_window_sized("markhor-voicememos", "Voice Notes", "MARKHOR_VOICEMEMOS_GEOMETRY", (190, 100, 700, 520), window_size());
    let theme = LiveTheme::new();
    let (device_tx, device_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let _ = device_tx.send(probe_device()); });
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let mut app = Memos {
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        conn,
        win,
        w,
        h,
        theme,
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        scroll: 0,
        sb_drag: None,
        last_scroll: std::time::Instant::now(),
        device: None,
        device_rx: Some(device_rx),
        memos: list_memos(),
        recording: None,
        rec_started: std::time::Instant::now(),
        rec_path: None,
        playing: None,
        playing_idx: None,
        play_paused: false,
        play_state: std::sync::Arc::new(std::sync::Mutex::new((0.0, 0.0))),
        rec_paused: false,
        rec_base: 0.0,
        rec_level: 0.0,
        play_speed: 1.0,
        selected: None,
        f_rename: String::new(),
        f_rename_c: 0,
        f_search: String::new(),
        f_search_c: 0,
        focus: 0,
        edit_anchor: None,
        peaks: Vec::new(),
        trim_mode: false,
        trim_start: 0.0,
        trim_end: 1.0,
        trim_drag: None,
        seek_drag: None,
        status: String::new(),
        menu,
        clip,
        menu_memo: None,
        scene: markhor_render::scene::Scene::new(),
        hits_painted: false,
        status_log: Vec::new(),
        header_log: Vec::new(),
        trim_hint_log: Vec::new(),
        lines_log: Vec::new(),
        empty_log: String::new(),
    };
    if !app.memos.is_empty() {
        app.select(0);
    }
    app.draw();
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![
            ("Record".into(), "record".into()),
            ("Stop".into(), "stop".into()),
            ("-".into(), "-".into()),
            ("Rename Selected".into(), "field:rename".into()),
            ("Export Selected".into(), "export".into()),
            ("Trim Selected…".into(), "trim:toggle".into()),
            ("Undo Trim".into(), "trim:undo".into()),
        ]),
        ("Edit".into(), vec![
            ("Cut".into(), "edit:cut".into()),
            ("Copy".into(), "edit:copy".into()),
            ("Paste".into(), "edit:paste".into()),
            ("-".into(), "-".into()),
            ("Select All".into(), "edit:select-all".into()),
        ]),
        ("View".into(), vec![("Search Memos".into(), "field:search".into())]),
        ("Help".into(), vec![("About Voice Notes".into(), "about".into())]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("VOICEMEMOS_READY device=probing");
    markhor_core::log("markhor-voicememos", "VOICEMEMOS_READY");
    let mut last_tick = std::time::Instant::now();
    loop {
        if app.theme.poll() {
            { let (mw, mh) = window_min();
              markhor_appkit::set_size_hints(&app.conn, app.win, window_size());
              if app.w < mw || app.h < mh { let _ = app.conn.configure_window(app.win, &x11rb::protocol::xproto::ConfigureWindowAux::new().width(app.w.max(mw) as u32).height(app.h.max(mh) as u32)); } }
            app.icons.set_theme(&app.theme.theme.icon_theme.clone());
            app.draw();
        }
        if let Some(rx) = &app.device_rx {
            if let Ok(device) = rx.try_recv() {
                app.device = device;
                app.device_rx = None;
                println!("VOICEMEMOS_DEVICE device={}",
                    if app.device.is_some() { "found" } else { "none" });
                app.draw();
            }
        }
        // Redraw while recording (elapsed + level) or playing
        // (playhead), throttled to ~5 Hz.
        if (app.recording.is_some() || app.playing.is_some())
            && last_tick.elapsed().as_millis() >= 200 {
            last_tick = std::time::Instant::now();
            if app.recording.is_some() && !app.rec_paused {
                if let Some(path) = &app.rec_path {
                    let raw = path.with_extension("raw");
                    let src = if raw.exists() { raw } else { path.clone() };
                    if let Ok(mut f) = std::fs::File::open(&src) {
                        use std::io::{Read as _, Seek as _, SeekFrom};
                        if let Ok(meta) = f.metadata() {
                            let tail = meta.len().min(16384);
                            if f.seek(SeekFrom::End(-(tail as i64))).is_ok() {
                                let mut buf = vec![0u8; tail as usize];
                                if f.read_exact(&mut buf).is_ok() {
                                    app.rec_level = rms_level(&buf);
                                }
                            }
                        }
                    }
                }
            }
            app.draw();
        }
        if let Some(c) = &mut app.playing {
            if let Ok(Some(_)) = c.try_wait() {
                app.playing = None;
                app.playing_idx = None;
                app.play_paused = false;
                app.status = "Ready".into();
                app.draw();
            }
        }
        let Some(event) = markhor_appkit::poll_event(&app.conn) else { continue };
        app.clip.handle_event(&app.conn, &event);
        if app.menu.is_open() {
            match app.menu.handle_event(&app.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    app.memos_menu_action(&a);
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
            Event::MotionNotify(e) => {
                app.tracker.pointer = Some((e.event_x as i32, e.event_y as i32));
                // v0.0.78: memo-list thumb drag, live 1:1.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_scroll = std::time::Instant::now();
                    if next != app.scroll {
                        app.scroll = next;
                        println!("VOICEMEMOS_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                if app.trim_drag.is_some() {
                    app.trim_pointer(e.event_x as i32, e.event_y as i32, false);
                }
                if app.seek_drag.is_some() {
                    app.timeline_pointer(e.event_x as i32, e.event_y as i32, false);
                }
                app.tracker.apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
            }
            Event::ButtonRelease(e) => {
                // v0.0.78: release ends the scrollbar drag
                // wherever the pointer is.
                if e.detail == 1 {
                    if let Some((_, _, _, _, max_off)) = app.sb_drag.take() {
                        app.last_scroll = std::time::Instant::now();
                        println!("VOICEMEMOS_SB_DRAG_END offset={} max={}", app.scroll, max_off);
                        app.draw();
                    }
                }
                if e.detail == 1 && app.trim_drag.take().is_some() {
                    println!("VOICEMEMOS_TRIM_SELECT start={:.3} end={:.3}", app.trim_start, app.trim_end);
                    app.draw();
                }
                if e.detail == 1 {
                    // Timeline click/drag commit.
                    app.timeline_release();
                }
            }
            Event::ButtonPress(e) => {
                app.tracker.focused = None;
                if e.detail == 4 || e.detail == 5 {
                    // v0.0.78: wheel anywhere over the memo
                    // list (the old x<250 branch fed a
                    // scroll_sub nothing painted — a dead
                    // zone over the left of the window),
                    // clamped at both ends (was clamped
                    // only at the top).
                    let _m = app.theme.metrics.clone();
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    if y >= app.list_top(&app.theme.metrics) && y < app.h - WAVE_NODE_H {
                        let _ = x;
                        let d = markhor_appkit::wheel_delta(e.detail, 3.0, app.theme.metrics.scroll_factor());
                        let max_off = (app.filtered_count() as i32
                            - list_visible_rows(app.h, app.list_top(&app.theme.metrics), &app.theme.metrics)).max(0);
                        app.scroll = (app.scroll + d).clamp(0, max_off);
                        app.last_scroll = std::time::Instant::now();
                        println!("VOICEMEMOS_SCROLL offset={} max={}", app.scroll, max_off);
                        app.draw();
                    }
                } else if e.detail == 3 {
                    if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                        if let Some(i) = action.strip_prefix("memo:") {
                            if let Ok(i) = i.parse::<usize>() {
                                app.open_memo_menu(i, e.root_x as i32, e.root_y as i32);
                            }
                        } else if let Some(i) = action.strip_prefix("play:").or_else(|| action.strip_prefix("del:")) {
                            if let Ok(i) = i.parse::<usize>() {
                                app.open_memo_menu(i, e.root_x as i32, e.root_y as i32);
                            }
                        }
                    }
                } else if e.detail == 1
                    && app.scrollbar_press(e.event_x as i32, e.event_y as i32) {
                    // v0.0.78: scrollbar gutter before row hits.
                } else if e.detail == 1 {
                    if app.trim_pointer(e.event_x as i32, e.event_y as i32, true) {
                        // waveform trim handle grab
                    } else if app.timeline_pointer(e.event_x as i32, e.event_y as i32, true) {
                        // waveform/time-bar scrub (commit on release)
                    } else if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                        app.act(&action);
                    } else {
                        app.focus = 0;
                        app.draw();
                    }
                }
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
    fn corrupt_duration_and_speed_do_not_panic() {
        assert_eq!(fmt_dur(-90.0), "0:00");
        assert_eq!(fmt_dur(f64::NAN), "0:00");
        assert_eq!(fmt_dur(f64::INFINITY), "0:00");
        assert_eq!(fmt_dur(65.0), "1:05");
        assert_eq!(speed_filter(f64::NAN), None);
        assert!(waveform_peaks(std::path::Path::new("/nonexistent.wav"), 0).is_empty());
    }

    #[test]
    fn seek_fraction_and_time_math() {
        // Track span 24..736 at the default 760 width.
        assert_eq!(seek_frac_at_x(24, 760), 0.0);
        assert_eq!(seek_frac_at_x(736, 760), 1.0);
        assert_eq!(seek_frac_at_x(380, 760), 0.5);
        // Dragging past either end clamps, never wraps.
        assert_eq!(seek_frac_at_x(-100, 760), 0.0);
        assert_eq!(seek_frac_at_x(5000, 760), 1.0);
        // Narrow/tiny windows stay finite.
        assert_eq!(seek_frac_at_x(24, 48), 0.0);
        assert!(seek_frac_at_x(100, 20).is_finite());
        assert_eq!(seek_time_at_x(380, 760, 65.0), 32.5);
        assert_eq!(seek_time_at_x(736, 760, 65.0), 65.0);
        assert_eq!(seek_time_at_x(380, 760, 0.0), 0.0);
        assert_eq!(seek_time_at_x(380, 760, f64::NAN), 0.0);
        // Commit clamp: end seeks just before the end
        // so ffplay does not exit instantly; short
        // memos clamp to 0, never negative.
        assert_eq!(seek_commit_time(1.0, 65.0), 64.75);
        assert_eq!(seek_commit_time(0.5, 65.0), 32.5);
        assert_eq!(seek_commit_time(0.0, 65.0), 0.0);
        assert_eq!(seek_commit_time(1.0, 0.1), 0.0);
        assert_eq!(seek_commit_time(f64::NAN, 65.0), 0.0);
        // Time-bar band clears bars and status line.
        let (track_y, labels_y) = timeline_geom();
        let m = markhor_theme::Metrics::default();
        let (bars_top, area_h, _) = wave_geom(&m);
        assert!(bars_top + area_h < track_y);
        assert!(track_y + 4 <= labels_y && labels_y < 80);
    }

    #[test]
    fn ffplay_position_parser_rejects_banner() {
        // The r300fix3 root cause: the old parser took
        // the first float in the stream — the banner
        // version — and froze the timeline at 9.1 s.
        assert_eq!(parse_ffplay_position(
            "ffplay version 9.1 Copyright (c) 2003-2026"), None);
        assert_eq!(parse_ffplay_position(
            "  built with gcc 13 (Ubuntu 13.3.0)"), None);
        assert_eq!(parse_ffplay_position(
            "  Duration: 00:00:06.00, bitrate: 705 kb/s"), None);
        assert_eq!(parse_ffplay_position(
            "  Stream #0:0: Audio: pcm_s16le, 44100 Hz"), None);
        // Pre-clock nan status is not a position.
        assert_eq!(parse_ffplay_position(
            "    nan M-A:    nan fd=   0 aq=  208KB vq=    0KB"), None);
        // Real status segments, incl. after -ss (the
        // value is already absolute media time).
        assert_eq!(parse_ffplay_position(
            "   1.95 M-A:  0.000 fd=   0 aq=  208KB vq=    0KB"), Some(1.95));
        assert_eq!(parse_ffplay_position(
            "  32.50 M-A: -0.000 fd=   0 aq=    0KB"), Some(32.5));
        assert_eq!(parse_ffplay_position(""), None);
    }

    #[test]
    fn trim_range_validation() {
        assert_eq!(validate_trim(1.0, 3.0, 10.0).unwrap(), (1.0, 3.0));
        // End clamped to duration.
        assert_eq!(validate_trim(8.0, 10.4, 10.0).unwrap(), (8.0, 10.0));
        assert!(validate_trim(-1.0, 3.0, 10.0).is_err());
        assert!(validate_trim(3.0, 3.0, 10.0).is_err());
        assert!(validate_trim(3.0, 2.0, 10.0).is_err());
        assert!(validate_trim(11.0, 12.0, 10.0).is_err());
        assert!(validate_trim(1.0, 1.02, 10.0).is_err());
        assert!(validate_trim(f64::NAN, 3.0, 10.0).is_err());
    }


    #[test]
    fn list_scrollbar_geometry_and_drag_math() {
        // 760x540 window, memo selected (list_y 162),
        // rows 50 px at large pitch 54 above the 116 px
        // waveform node: 4 visible, 29 memos -> max
        // offset 25 rows, track x=744 y=162 h=262,
        // thumb h=36, page = 4 rows. Trim mode
        // (list_y 172) and no selection (150) also
        // show 4 whole rows, none over the waveform.
        assert_eq!(list_visible_rows(540, 162, &markhor_theme::Metrics::default()), 4);
        assert_eq!(list_visible_rows(540, 172, &markhor_theme::Metrics::default()), 4);
        assert_eq!(list_visible_rows(540, 150, &markhor_theme::Metrics::default()), 5);
        assert!(list_scrollbar(760, 540, 162, 4, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(list_scrollbar(760, 540, 162, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = list_scrollbar(760, 540, 162, 29, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (744, 162, 262));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (162, 36, 25, 4));
        // Grab at thumb centre (grab=22): no jump, half
        // travel (+108) lands at half the offset, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(180, 18, 162, 262, 36, 25), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(288, 18, 162, 262, 36, 25), 12);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 18, 162, 262, 36, 25), 25);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 18, 162, 262, 36, 25), 0);
        let end = list_scrollbar(760, 540, 162, 29, 25, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 162 + 262);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(end.thumb_y + 18, 18, 162, 262, end.thumb_h, 25), 25);
        // Track click pages one viewport of rows, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(414, 162, 262, 0, 25, 4, false), 4);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(170, 162, 262, 25, 25, 4, false), 21);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(293, 162, 262, 0, 25, 4, true), 12);
    }

    #[test]
    fn status_bound_geometry() {
        // Default 760-wide window, spacing_lg=16:
        // status ellipsises into 720 from x=24,
        // ending at 744, 16 before the edge.
        assert_eq!(status_max_w(760, 16), 720.0);
        assert_eq!(24.0 + status_max_w(760, 16), 744.0);
        // Degenerate widths clamp at zero, never
        // negative.
        assert_eq!(status_max_w(40, 16), 0.0);
        assert_eq!(status_max_w(20, 16), 0.0);
    }

    #[test]
    fn header_bound_geometry() {
        // Default 760-wide window, spacing_lg=16:
        // header ellipsises into 720 from x=24,
        // ending at 744, 16 before the edge.
        assert_eq!(header_max_w(760, 16), 720.0);
        assert_eq!(24.0 + header_max_w(760, 16), 744.0);
        // Degenerate widths clamp at zero, never
        // negative.
        assert_eq!(header_max_w(40, 16), 0.0);
        assert_eq!(header_max_w(20, 16), 0.0);
    }

    #[test]
    fn trim_hint_bound_geometry() {
        // Default 760-wide window, spacing_lg=16:
        // hint ellipsises into 720 from x=24,
        // ending at 744, 16 before the edge.
        assert_eq!(trim_hint_max_w(760, 16), 720.0);
        assert_eq!(24.0 + trim_hint_max_w(760, 16), 744.0);
        // Narrow 480-wide window: 440 from x=24.
        assert_eq!(trim_hint_max_w(480, 16), 440.0);
        // Degenerate widths clamp at zero, never
        // negative.
        assert_eq!(trim_hint_max_w(40, 16), 0.0);
        assert_eq!(trim_hint_max_w(20, 16), 0.0);
    }

    #[test]
    fn voice_lines_bound_geometry() {
        // Default 760-wide window, spacing_lg=16,
        // spacing_sm=8: x=24 lines box into 720
        // (ending 744, 16 before the edge); the
        // trim label at x=146 boxes into 176,
        // ending at 322, the spacing_sm gap before
        // Save Copy at x=330.
        assert_eq!(voice_lines_geometry(760, 16, 8), (720.0, 176.0));
        assert_eq!(146.0 + voice_lines_geometry(760, 16, 8).1, 322.0);
        // Narrow 320: lines box into 280 (ending
        // 304); trim label capped by the margin
        // bound at 158 (ending 304).
        assert_eq!(voice_lines_geometry(320, 16, 8), (280.0, 158.0));
        // Degenerate widths clamp at zero, never
        // negative.
        assert_eq!(voice_lines_geometry(40, 16, 8), (0.0, 0.0));
        assert_eq!(voice_lines_geometry(20, 16, 8), (0.0, 0.0));
    }

    #[test]
    fn voicememos_empty_bound_geometry() {
        let m = markhor_theme::Metrics::default();
        // Default 760: old centre and 600 box
        // exact; neighbours exact.
        assert_eq!(voicememos_empty_geom(760, &m),
                   EmptyGeom { cx: 380, w: 600 });
        let hg = header_geom(760, &m);
        assert_eq!((hg.heading_max, hg.search_x, hg.search_w,
                    hg.record_w, hg.stop_w),
                   (482, 514, 222, 170, 130));
        let sg = selected_geom(760, &m);
        assert_eq!(sg.xs, vec![220, 488, 586]);
        assert_eq!(sg.ws, vec![260, 90, 110]);
        let (tw, label, tg) = trim_geom(760, &m);
        assert_eq!((tw, label), (110, 176));
        assert_eq!(tg.xs, vec![330, 448, 566]);
        assert_eq!(tg.ws, vec![110, 110, 110]);
        let rg = memo_row_geom(760, &m);
        assert_eq!((rg.row_w, rg.name_max, rg.dur_max,
                    rg.play_x, rg.play_w, rg.del_x, rg.del_w),
                   (712, 300, 200, 510, 90, 610, 110));
        // Narrow 480: empty box window-bounded
        // and centred; rename/trim rows inside
        // the window; name clear of Play.
        assert_eq!(voicememos_empty_geom(480, &m),
                   EmptyGeom { cx: 240, w: 480 });
        let hg = header_geom(480, &m);
        assert_eq!((hg.heading_max, hg.search_x, hg.search_w),
                   (202, 234, 222));
        let sg = selected_geom(480, &m);
        assert_eq!(sg.xs, vec![220, 348, 404]);
        assert_eq!(sg.ws, vec![120, 48, 52]);
        assert_eq!(sg.xs[2] + sg.ws[2], 456);
        let (tw, label, tg) = trim_geom(480, &m);
        assert_eq!((tw, label), (110, 80));
        assert_eq!(tg.xs, vec![234, 311, 388]);
        assert_eq!(tg.ws, vec![69, 69, 68]);
        assert_eq!(tg.xs[2] + tg.ws[2], 456);
        let rg = memo_row_geom(480, &m);
        assert_eq!((rg.row_w, rg.name_max, rg.dur_max,
                    rg.play_x, rg.play_w, rg.del_x, rg.del_w),
                   (432, 182, 182, 230, 90, 330, 110));
        // Large-text vertical neighbours: exact
        // at default text, clear at font_size
        // 17 / small 15.
        assert_eq!(dur_dy(&m), 24);
        assert_eq!(wave_geom(&m), (22, 30, 66));
        let mut big = m.clone();
        big.font_size = 17.0;
        big.small_font_size = 15.0;
        assert_eq!(dur_dy(&big), 34); // S13-222 real line separation
        assert_eq!(wave_geom(&big), (25, 27, 60));
        // Invariant sweep: empty box inside the
        // window and centred, every neighbour
        // inside, no negative widths, text
        // clear of the next control.
        for w in [0, 20, 48, 100, 200, 320, 480, 600, 760, 980, 1400] {
            let eg = voicememos_empty_geom(w, &m);
            assert_eq!(eg.cx, w.max(0) / 2, "w={w}");
            assert_eq!(eg.w, 600.min(w.max(0)), "w={w}");
            assert!(eg.cx - eg.w / 2 >= 0, "w={w}");
            assert!(eg.cx + eg.w / 2 <= w.max(0), "w={w}");
            let hg = header_geom(w, &m);
            assert!(hg.heading_max >= 0 && hg.search_w >= 0, "w={w}");
            assert!(hg.search_x >= 0
                    && hg.search_x + hg.search_w <= w.max(0), "w={w}");
            assert!(24 + hg.heading_max <= hg.search_x
                    || hg.heading_max == 0, "w={w}");
            for row in [selected_geom(w, &m), trim_geom(w, &m).2] {
                for (x, bw) in row.xs.iter().zip(&row.ws) {
                    assert!(*bw >= 0 && *x >= 0
                            && x + bw <= w.max(0), "w={w}");
                }
            }
            let rg = memo_row_geom(w, &m);
            assert!(rg.row_w >= 0 && rg.name_max >= 0
                    && rg.dur_max >= 0, "w={w}");
            assert!(40 + rg.name_max <= rg.play_x
                    || rg.name_max == 0, "w={w}");
            assert!(rg.del_x + rg.del_w <= w.max(0), "w={w}");
            if let Some(sb) = list_scrollbar(w, 540, 150, 29, 0, &m) {
                assert!(sb.track_x >= 0 && sb.track_x + 6 <= w.max(0),
                        "w={w}");
            }
        }
    }

    #[test]
    fn backup_naming() {
        assert_eq!(backup_name("memo-1", "wav", 123), "memo-1__123.wav");
    }

    fn write_wav(path: &std::path::Path, secs: f64) {
        // Minimal 16-bit mono 8 kHz PCM WAV with a sine-ish ramp.
        let rate = 8000u32;
        let frames = (rate as f64 * secs) as usize;
        let mut data = Vec::new();
        for i in 0..frames {
            let v = ((i % 80) as i16 - 40) * 400;
            data.extend_from_slice(&v.to_le_bytes());
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * 2).to_le_bytes());
        out.extend_from_slice(&2u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        std::fs::write(path, out).unwrap();
    }

    #[test]
    fn ffmpeg_trim_real_file() {
        if !ffmpeg_available() {
            // Honest refusal path is the contract without ffmpeg.
            let dir = std::env::temp_dir().join(format!("nxvm-trim-{}", std::process::id()));
            let _ = std::fs::create_dir_all(&dir);
            let src = dir.join("a.wav");
            write_wav(&src, 2.0);
            assert!(ffmpeg_trim(&src, &dir.join("b.wav"), 0.5, 1.5).unwrap_err().contains("ffmpeg is not installed"));
            let _ = std::fs::remove_dir_all(&dir);
            return;
        }
        let dir = std::env::temp_dir().join(format!("nxvm-trim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let src = dir.join("memo.wav");
        write_wav(&src, 4.0);
        assert!((duration_of(&src) - 4.0).abs() < 0.2);
        let dst = dir.join("cut.wav");
        ffmpeg_trim(&src, &dst, 1.0, 3.0).unwrap();
        let d = duration_of(&dst);
        assert!((d - 2.0).abs() < 0.25, "trimmed duration {}", d);
        // Original untouched.
        assert!((duration_of(&src) - 4.0).abs() < 0.2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn playback_speed_filter_and_labels() {
        assert_eq!(speed_filter(1.0), None);
        assert_eq!(speed_filter(0.5).as_deref(), Some("atempo=0.5"));
        assert_eq!(speed_filter(1.5).as_deref(), Some("atempo=1.5"));
        assert_eq!(speed_filter(2.0).as_deref(), Some("atempo=2"));
        // Off-menu values clamp to the nearest offered speed.
        assert_eq!(speed_filter(1.4).as_deref(), Some("atempo=1.5"));
        assert_eq!(speed_filter(9.0).as_deref(), Some("atempo=2"));
        assert_eq!(speed_label(0.75), "0.75x");
        assert_eq!(speed_label(1.0), "1x");
        assert_eq!(speed_label(2.0), "2x");
    }
    #[test]
    fn level_and_elapsed_helpers() {
        assert_eq!(rms_level(&[]), 0.0);
        assert_eq!(rms_level(&[0, 0, 0, 0]), 0.0);
        let loud: Vec<u8> = (0..100).flat_map(|_| [0xFFu8, 0x7F]).collect();
        assert!(rms_level(&loud) > 0.99);
        let t0 = std::time::Instant::now();
        let t1 = t0 + std::time::Duration::from_secs(5);
        assert!((rec_elapsed(10.0, t0, true, t1) - 10.0).abs() < 0.001);
        assert!((rec_elapsed(10.0, t0, false, t1) - 15.0).abs() < 0.001);
    }

    #[test]
    fn backup_epoch_strict_stem() {
        assert_eq!(parse_backup_epoch("a__1700000000.wav", "a"), Some(1700000000));
        assert_eq!(parse_backup_epoch("a__1__1700000000.wav", "a"), None);
        assert_eq!(parse_backup_epoch("a__1__1700000000.wav", "a__1"), Some(1700000000));
        assert_eq!(parse_backup_epoch("a__x.wav", "a"), None);
        assert_eq!(parse_backup_epoch("a__123", "a"), None);
    }
}
