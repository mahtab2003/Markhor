// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-music — Music for Markhor (v0.0.8 ecosystem).
//!
//! Library = ~/Music plus user folders (music.toml), scanned for
//! mp3/ogg/flac/wav/m4a, plus tracks the user explicitly adds
//! (Add Music / Open File panel, a file argument, or an XDND
//! drop) — those persist in the store so a rescan of the Music
//! folder never drops a track that lives elsewhere. Playback is a real ffplay subprocess (the
//! system audio stack via ffmpeg): position/duration are parsed
//! from its status stream, pause is SIGSTOP/SIGCONT, seek restarts
//! at an offset, volume restarts at the current position with a
//! new -volume. Playlists persist in
//! ~/.local/share/markhor/music.json. Without ffplay the app shows
//! the honest "no player backend" state instead of pretending.
//! Equaliser (v0.0.61, drag v0.0.62): 10-band presets +
//! per-band sliders (press-and-drag; commit on release),
//! persisted in the store and applied as an ffplay -af
//! equalizer filter chain on every launch; changing it during
//! playback restarts in place at the current position, like
//! volume. Track titles come from real ffprobe metadata (title/artist/
//! album, cached per file; v0.0.9) with the file name as fallback.
//! dependency set, and inventing metadata would be worse.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

use markhor_appkit::Hits;
use markhor_theme::LiveTheme;

const EXTS: &[&str] = &["mp3", "ogg", "flac", "wav", "m4a"];

/// v0.0.61 equaliser: 10 bands (macOS Music layout), gains in
/// dB, clamped to +/-12. Applied as an ffplay `-af` chain of
/// peaking `equalizer` filters (one octave wide), preceded by
/// a headroom `volume` cut equal to the largest boost so a
/// boosted preset cannot clip. All-flat means no filter at all.
const EQ_BANDS: [u32; 10] = [32, 64, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
const EQ_BAND_LABELS: [&str; 10] = ["32", "64", "125", "250", "500", "1k", "2k", "4k", "8k", "16k"];
const EQ_PRESETS: &[(&str, [f64; 10])] = &[
    ("Flat", [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Bass Booster", [7.0, 6.0, 5.0, 3.0, 1.0, 0.0, -1.0, -1.0, 0.0, 0.0]),
    ("Bass Reducer", [-6.0, -5.0, -4.0, -3.0, -1.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
    ("Treble Booster", [0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 3.0, 5.0, 6.0, 7.0]),
    ("Treble Reducer", [0.0, 0.0, 0.0, 0.0, 0.0, -1.0, -3.0, -5.0, -6.0, -7.0]),
    ("Vocal", [-2.0, -1.0, 0.0, 2.0, 4.0, 4.0, 3.0, 1.0, 0.0, -1.0]),
    ("Rock", [5.0, 4.0, 2.0, 0.0, -1.0, 0.0, 2.0, 3.0, 4.0, 5.0]),
    ("Jazz", [5.0, 3.0, 1.0, 2.0, -1.0, -1.0, 0.0, 1.0, 3.0, 5.0]),
    ("Classical", [5.0, 4.0, 3.0, 2.0, -1.0, -1.0, 0.0, 2.0, 3.0, 4.0]),
    ("Electronic", [6.0, 5.0, 2.0, 0.0, -2.0, 2.0, 1.0, 2.0, 4.0, 5.0]),
    ("Acoustic", [4.0, 3.0, 2.0, 1.0, 2.0, 2.0, 3.0, 3.0, 2.0, 1.0]),
];

fn eq_clamp(g: f64) -> f64 {
    if g.is_finite() { g.clamp(-12.0, 12.0) } else { 0.0 }
}

/// Preset lookup by display name or slug ("bass-booster",
/// "Bass Booster", "bass_booster" all match).
fn eq_preset(name: &str) -> Option<(&'static str, [f64; 10])> {
    let want = name.trim().to_lowercase().replace(['-', '_'], " ");
    EQ_PRESETS.iter().find(|(n, _)| n.to_lowercase() == want).map(|(n, g)| (*n, *g))
}

/// ffplay -af argument for these gains; None when flat.
fn eq_filter(gains: &[f64; 10]) -> Option<String> {
    let gains: [f64; 10] = std::array::from_fn(|i| eq_clamp(gains[i]));
    if gains.iter().all(|g| g.abs() < 0.05) {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    let boost = gains.iter().cloned().fold(0.0f64, f64::max);
    if boost > 0.05 {
        parts.push(format!("volume={:.1}dB", -boost));
    }
    for (f, g) in EQ_BANDS.iter().zip(gains.iter()) {
        if g.abs() >= 0.05 {
            parts.push(format!("equalizer=f={}:width_type=o:width=1:g={:.1}", f, g));
        }
    }
    Some(parts.join(","))
}

/// v0.0.62 slider drag math (pure, unit-tested): y within an
/// EQ band track maps to +12..-12 dB snapped to 0.5 dB,
/// clamped when the pointer drags past either end.
fn eq_gain_at_y(y: i32, top: i32, height: i32) -> f64 {
    let frac = ((y - top) as f64 / height.max(1) as f64).clamp(0.0, 1.0);
    ((12.0 - frac * 24.0) * 2.0).round() / 2.0
}

/// Apply a drag position to one band; None when the band is
/// invalid or the snapped gain did not change (so motion
/// events only repaint/log on a real step).
fn eq_drag_gains(gains: &[f64; 10], band: usize, y: i32, top: i32, height: i32) -> Option<[f64; 10]> {
    if band >= 10 {
        return None;
    }
    let gain = eq_gain_at_y(y, top, height);
    if (gains[band] - gain).abs() < 0.01 {
        return None;
    }
    let mut out = *gains;
    out[band] = gain;
    Some(out)
}

/// v0.0.62 seek drag math: x within the progress track maps
/// to a 0..1 fraction, clamped past either end.
fn seek_frac_at_x(x: i32, px: i32, pw: i32) -> f64 {
    ((x - px) as f64 / pw.max(1) as f64).clamp(0.0, 1.0)
}

/// v0.0.68 main-list scrollbar. Audit: the track/group list
/// scrolled by wheel only — no scrollbar was painted at all
/// (unlike Files/Photos v0.0.65, Player v0.0.66, Notification
/// Center v0.0.67) and the wheel offset was unbounded, so
/// scrolling down past the end left a blank list. One
/// geometry helper shared by painting and the press
/// hit-test so they can never disagree; row units
/// throughout: `visible` rows on screen of `total`, scrolled
/// `off` rows. Rows start at y=62 with a 58 px pitch and
/// stop above the player bar (h-bar_h, v0.0.147: the bar
/// grows a second button row at large text); the painted row count
/// is the visible count.
struct ListScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: usize,
    visible: usize,
}

fn list_row_pitch(m: &markhor_theme::Metrics) -> i32 { m.large_row_height }
fn list_visible_rows(h: i32, bar_h: i32, m: &markhor_theme::Metrics) -> usize {
    // Painted rows: iy = 62, 120, ... while the previous
    // row's iy+58 stays <= h-bar_h-54 (the draw loop's
    // break; bar_h=96 is the old h-150 break).
    ((h - bar_h - 116).max(0) / list_row_pitch(m) + 1) as usize
}

fn list_scrollbar(w: i32, h: i32, bar_h: i32, total: usize, off: usize, m: &markhor_theme::Metrics) -> Option<ListScrollbar> {
    let visible = list_visible_rows(h, bar_h, m);
    if total <= visible {
        return None;
    }
    let max_off = total - visible;
    let track_y = 56;
    let track_h = (h - bar_h - track_y).max(0);
    if track_h <= 0 {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, visible as i32, max_off as i32, off.min(max_off) as i32);
    // Thumb painted 6 px wide at the window's right edge
    // (x = w - 10), as in the Notice Center.
    Some(ListScrollbar { track_x: w - 10, track_y, track_h, thumb_y, thumb_h, max_off, visible })
}

/// v0.0.68 scrollbar thumb drag: row offset for a pointer
/// that grabbed the thumb `grab_offset` px below its top.
/// Shared appkit math (v0.0.65) in row units: grab offset
/// preserved (no jump; a plain click changes nothing), the
/// thumb tracks the pointer 1:1. Pure.
fn list_sb_drag_offset(pointer_y: i32, grab_offset: i32, track_y: i32, track_h: i32, thumb_h: i32, max_off: usize) -> usize {
    markhor_appkit::scrollbar_drag_scroll(pointer_y, grab_offset, track_y, track_h, thumb_h, max_off as i32).max(0) as usize
}

/// v0.0.68 scrollbar track click (the scrollbar_click
/// token): "position" jumps proportionally, "page" pages one
/// visible screen of rows towards the click. Pure.
fn list_sb_click_offset(y: i32, track_y: i32, track_h: i32, current: usize, max_off: usize, page_rows: usize, position: bool) -> usize {
    markhor_appkit::scrollbar_click_scroll(y, track_y, track_h, current as i32, max_off as i32, page_rows as i32, position).max(0) as usize
}

/// v0.0.69 sidebar (playlist list) scrollbar. Audit: the
/// sidebar wheel offset scroll_sub was dead — incremented
/// unbounded on wheel but never read by painting, so with
/// more playlists than fit, rows painted straight over the
/// playlist form/buttons below and the rest were
/// unreachable, unlike macOS. The playlist section now
/// genuinely scrolls in row units (pitch 38, first row at
/// y=188, viewport ending above the fixed form at h-156),
/// with one geometry helper shared by painting and the
/// press hit-test, mirroring the v0.0.68 main list.
const SIDEBAR_PL_TOP: i32 = 188;
fn sidebar_row_pitch(m: &markhor_theme::Metrics) -> i32 { m.comfortable_row_height }

fn sidebar_visible_rows(h: i32, extra: i32, m: &markhor_theme::Metrics) -> usize {
    ((h - 164 - extra.max(0) - SIDEBAR_PL_TOP).max(0) / sidebar_row_pitch(&m)) as usize
}

#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
fn sidebar_scrollbar(sw: i32, h: i32, extra: i32, total: usize, off: usize, m: &markhor_theme::Metrics) -> Option<ListScrollbar> {
    let visible = sidebar_visible_rows(h, extra, &m);
    if visible == 0 || total <= visible {
        return None;
    }
    let max_off = total - visible;
    let track_y = SIDEBAR_PL_TOP;
    let track_h = (h - 164 - extra.max(0) - track_y).max(0);
    if track_h <= 0 {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, visible as i32, max_off as i32, off.min(max_off) as i32);
    // Thumb painted 6 px wide at the sidebar's right edge.
    Some(ListScrollbar { track_x: sw - 10, track_y, track_h, thumb_y, thumb_h, max_off, visible })
}

/// v0.0.108 sidebar partition + Up Next queue scrollbar.
/// Audit: queue rows painted after the playlist rows
/// until y passed h - 200 and broke, with no scrollbar
/// or wheel handling for the queue, so queued tracks
/// past the fold were unreachable there — and when the
/// playlist list filled its viewport the whole Up Next
/// section (header included) was skipped, however long
/// the queue. The sidebar below the playlist header is
/// now partitioned between the playlist list (row units,
/// v0.0.69) and the Up Next list (pixel units, clipped
/// to its viewport, exactly like the v0.0.100-107
/// lists): when everything fits the layout is identical
/// to before (playlists natural height, Up Next right
/// below, no thumb); on overflow each list keeps its
/// natural height when the other does not need the
/// space, else they split the space, so neither section
/// can starve the other and the playlist form below
/// stays fixed and unobscured. Gutter thumb per
/// scrollbar_visibility, shared appkit math, one
/// geometry helper for paint + hit-test, press-on-thumb
/// drag (grab offset preserved), track click
/// pages/jumps per scrollbar_click checked before the
/// other hits, wheel over the queue scrolls the queue
/// only (wheel elsewhere in the sidebar still scrolls
/// the playlists), clamped at both ends, adding to the
/// queue reveals the new tail and Play Next reveals
/// the front (the app never opens mid-scroll), and the
/// retained-scene fingerprint carries the offset.
/// R126: shuffle candidates = tracks not yet played in
/// this shuffle cycle (macOS plays each once, then stops
/// when Repeat is Off). Empty means the cycle is done.
fn shuffle_candidates(tracks: &[PathBuf], played: &std::collections::HashSet<PathBuf>) -> Vec<PathBuf> {
    tracks.iter().filter(|t| !played.contains(*t)).cloned().collect()
}

fn queue_pitch(m: &markhor_theme::Metrics) -> i32 { m.sidebar_row_height }
const QUEUE_HEADER_H: i32 = 34; // 10 gap + 24 header

struct SidebarLayout {
    pl_visible: usize,
    queue_header_y: i32,
    queue_list_y: i32,
    queue_view_h: i32,
}

fn queue_content_h(total: usize, m: &markhor_theme::Metrics) -> i32 {
    total as i32 * queue_pitch(&m)
}

fn queue_max(total: usize, view_h: i32, m: &markhor_theme::Metrics) -> i32 {
    (queue_content_h(total, &m) - view_h).max(0)
}

/// Partition the sidebar space below the playlist rows'
/// top (y=188) and above the fixed playlist form
/// (form at h - 156, 8 px gap) between playlists and
/// the Up Next section.
fn sidebar_layout(h: i32, extra: i32, playlists: usize, queue: usize, m: &markhor_theme::Metrics) -> SidebarLayout {
    let bottom = h - 164 - extra.max(0);
    if queue == 0 {
        return SidebarLayout {
            pl_visible: sidebar_visible_rows(h, extra, &m),
            queue_header_y: 0,
            queue_list_y: 0,
            queue_view_h: 0,
        };
    }
    let avail = (bottom - SIDEBAR_PL_TOP).max(0);
    let pl_want = playlists as i32 * sidebar_row_pitch(&m);
    let q_want = queue_content_h(queue, m);
    let space = (avail - QUEUE_HEADER_H).max(0);
    let pl_alloc = if pl_want + q_want <= space {
        pl_want
    } else {
        // Overflow: a list that needs less than half
        // keeps its natural height and the other takes
        // the rest; two hungry lists split the space.
        pl_want.min((space - q_want).max(space / 2))
    };
    let pl_visible = if playlists == 0 {
        0
    } else {
        ((pl_alloc / sidebar_row_pitch(&m)).max(1) as usize).min(playlists)
    };
    let queue_header_y = SIDEBAR_PL_TOP + pl_visible as i32 * sidebar_row_pitch(&m) + 10;
    let queue_list_y = queue_header_y + 24;
    let queue_view_h = q_want.min((bottom - queue_list_y).max(0));
    SidebarLayout { pl_visible, queue_header_y, queue_list_y, queue_view_h }
}

fn queue_scrollbar(sw: i32, list_y: i32, view_h: i32, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<ListScrollbar> {
    let max_off = queue_max(total, view_h, m);
    if max_off <= 0 || view_h <= 0 {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        list_y, view_h, view_h, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide at the sidebar's right
    // edge, like the playlist list above it.
    Some(ListScrollbar {
        track_x: sw - 10, track_y: list_y, track_h: view_h,
        thumb_y, thumb_h, max_off: max_off as usize,
        visible: view_h as usize,
    })
}

/// Playlist scrollbar for a caller-chosen visible row
/// count (the v0.0.108 partition can shrink it below
/// sidebar_visible_rows when a queue is present).
fn sidebar_scrollbar_rows(sw: i32, h: i32, total: usize, off: usize, visible: usize, m: &markhor_theme::Metrics) -> Option<ListScrollbar> {
    if visible == 0 || total <= visible {
        return None;
    }
    let max_off = total - visible;
    let track_y = SIDEBAR_PL_TOP;
    let track_h = visible as i32 * sidebar_row_pitch(&m);
    if track_h <= 0 || track_y + track_h > h {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, visible as i32, max_off as i32, off.min(max_off) as i32);
    Some(ListScrollbar { track_x: sw - 10, track_y, track_h, thumb_y, thumb_h, max_off, visible })
}

#[derive(Clone)]
struct Playlist {
    name: String,
    tracks: Vec<PathBuf>,
}

fn store_path() -> PathBuf {
    markhor_core::data_dir().join("music.json")
}

#[derive(Default)]
struct Store {
    playlists: Vec<Playlist>,
    /// Tracks added explicitly (panel / CLI arg / drop) that may
    /// live outside the scanned folders; merged into every scan.
    added: Vec<PathBuf>,
    hidden: Vec<PathBuf>, // deleted from library (files kept)
    queue: Vec<PathBuf>,  // Up Next, front plays first
    shuffle: bool,
    repeat: u8, // 0 off, 1 all, 2 one
    volume: i32,
    eq_preset: String, // preset name or "Custom"
    eq_gains: [f64; 10],
}

fn paths_of(v: &serde_json::Value, key: &str) -> Vec<PathBuf> {
    v.get(key)
        .and_then(|a| a.as_array())
        .map(|a| a.iter().filter_map(|t| t.as_str().map(PathBuf::from)).collect())
        .unwrap_or_default()
}

fn load_store() -> Store {
    let v = markhor_appkit::load_json(&store_path());
    let mut st = Store { volume: 80, eq_preset: "Flat".into(), ..Default::default() };
    if let Some(arr) = v.get("playlists").and_then(|p| p.as_array()) {
        for p in arr {
            st.playlists.push(Playlist {
                name: p.get("name").and_then(|n| n.as_str()).unwrap_or("Playlist").to_string(),
                tracks: paths_of(p, "tracks"),
            });
        }
    }
    st.added = paths_of(&v, "added");
    st.hidden = paths_of(&v, "hidden");
    st.queue = paths_of(&v, "queue");
    st.shuffle = v.get("shuffle").and_then(|b| b.as_bool()).unwrap_or(false);
    // R15: corrupt repeat (e.g. 7, or 256 wrapping to 0)
    // falls back to off instead of an unlabelled state.
    st.repeat = match v.get("repeat").and_then(|b| b.as_u64()) {
        Some(r @ 0..=2) => r as u8,
        _ => 0,
    };
    if let Some(vol) = v.get("volume").and_then(|b| b.as_i64()) {
        st.volume = vol.clamp(0, 100) as i32;
    }
    // v0.0.61 EQ: a stored preset name wins unless gains were
    // customised; unknown names / malformed gains fall back to
    // Flat rather than inventing a curve.
    if let Some(name) = v.get("eq_preset").and_then(|b| b.as_str()) {
        if let Some((canon, gains)) = eq_preset(name) {
            st.eq_preset = canon.to_string();
            st.eq_gains = gains;
        } else if name == "Custom" {
            st.eq_preset = "Custom".into();
        }
    }
    if let Some(arr) = v.get("eq_gains").and_then(|b| b.as_array()) {
        if arr.len() == 10 {
            for (i, g) in arr.iter().enumerate() {
                st.eq_gains[i] = eq_clamp(g.as_f64().unwrap_or(0.0));
            }
        }
    }
    st
}

fn save_store(st: &Store) {
    let pls: Vec<serde_json::Value> = st
        .playlists
        .iter()
        .map(|p| serde_json::json!({"name": p.name, "tracks": p.tracks.iter().map(|t| t.to_string_lossy()).collect::<Vec<_>>()}))
        .collect();
    markhor_appkit::save_json(
        &store_path(),
        &serde_json::json!({
            "playlists": pls,
            "added": st.added.iter().map(|t| t.to_string_lossy()).collect::<Vec<_>>(),
            "hidden": st.hidden.iter().map(|t| t.to_string_lossy()).collect::<Vec<_>>(),
            "queue": st.queue.iter().map(|t| t.to_string_lossy()).collect::<Vec<_>>(),
            "shuffle": st.shuffle, "repeat": st.repeat, "volume": st.volume,
            "eq_preset": st.eq_preset, "eq_gains": st.eq_gains,
        }),
    );
}

fn scan_library() -> Vec<PathBuf> {
    let mut out = Vec::new();
    for f in &load_folders() {
        scan_folder(f, &mut out, 0);
    }
    out.sort();
    out.dedup();
    out
}

fn load_folders() -> Vec<PathBuf> {
    let v = markhor_core::read_toml_json(&markhor_core::config_file("music.toml"));
    let mut out = Vec::new();
    if let Some(arr) = v.get("folders").and_then(|f| f.as_array()) {
        for f in arr {
            if let Some(s) = f.as_str() {
                out.push(PathBuf::from(s));
            }
        }
    }
    if out.is_empty() {
        out.push(markhor_core::home_dir().join("Music"));
    }
    out
}

/// Async library scan with progress + cancel (Phase 5): walks the
/// same folders as scan_library, reporting (found, folders_done)
/// and stopping promptly when cancelled. Returns (tracks, cancelled).
fn scan_library_progress(
    progress: &std::sync::Arc<std::sync::Mutex<(usize, usize)>>,
    cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>,
) -> (Vec<PathBuf>, bool) {
    fn walk(dir: &PathBuf, out: &mut Vec<PathBuf>, depth: usize,
            progress: &std::sync::Arc<std::sync::Mutex<(usize, usize)>>,
            cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>) {
        if depth > 4 || cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        if let Ok(rd) = std::fs::read_dir(dir) {
            let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
            entries.sort();
            for p in entries {
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    return;
                }
                // R15: never follow symlinked folders — a link
                // back to a parent duplicated the whole library
                // per depth level, a link to / scanned the disk.
                if p.symlink_metadata().map(|m| m.is_dir()).unwrap_or(false) {
                    walk(&p, out, depth + 1, progress, cancel);
                } else if p.extension().map(|e| EXTS.contains(
                    &e.to_string_lossy().to_lowercase().as_str())).unwrap_or(false) {
                    out.push(p);
                }
            }
        }
        let mut g = progress.lock().unwrap();
        g.0 = out.len();
        g.1 += 1;
    }
    let mut out = Vec::new();
    for f in &load_folders() {
        walk(f, &mut out, 0, progress, cancel);
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
    }
    out.sort();
    out.dedup();
    (out, cancel.load(std::sync::atomic::Ordering::Relaxed))
}

/// Embedded lyrics via ffprobe format tags (async caller).
fn probe_lyrics(path: &PathBuf) -> Option<String> {
    let out = Command::new("ffprobe")
        .args(["-v", "quiet", "-show_entries", "format_tags=lyrics,LYRICS",
               "-of", "default=noprint_wrappers=1:nokey=1", "--"])
        .arg(path)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() { None } else { Some(text) }
}

/// Extract embedded cover art to the cache (async caller).
fn extract_cover(path: &PathBuf) -> Option<PathBuf> {
    let dir = markhor_core::data_dir().join("music-art");
    std::fs::create_dir_all(&dir).ok()?;
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in path.to_string_lossy().bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    let dest = dir.join(format!("{:016x}.png", hash));
    if dest.exists() {
        return Some(dest);
    }
    let ok = Command::new("ffmpeg")
        .args(["-y", "-loglevel", "error", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-frames:v", "1"])
        .arg(&dest)
        .status()
        .map(|st| st.success())
        .unwrap_or(false);
    if ok && dest.exists() {
        Some(dest)
    } else {
        let _ = std::fs::remove_file(&dest);
        None
    }
}

fn scan_folder(dir: &PathBuf, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 4 {
        return;
    }
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.symlink_metadata().map(|m| m.is_dir()).unwrap_or(false) {
                scan_folder(&p, out, depth + 1);
            } else if p.extension().map(|e| EXTS.contains(&e.to_string_lossy().to_lowercase().as_str())).unwrap_or(false) {
                out.push(p);
            }
        }
    }
}

/// Is this path a playable-by-extension audio file?
fn is_audio_path(path: &std::path::Path) -> bool {
    path.extension()
        .map(|e| EXTS.contains(&e.to_string_lossy().to_lowercase().as_str()))
        .unwrap_or(false)
}

/// Normalise a user-supplied path (CLI arg / panel / drop):
/// `file://` URIs decode, `~/` expands, relative paths resolve
/// against the cwd, and an existing file canonicalises so the
/// same track added twice (relative + absolute, symlink + real)
/// is one library row. None for an empty string.
fn normalise_path(raw: &str) -> Option<PathBuf> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if let Some(p) = markhor_appkit::xdnd::uri_decode_to_path(raw) {
        return Some(p.canonicalize().unwrap_or(p));
    }
    let expanded = if let Some(rest) = raw.strip_prefix("~/") {
        markhor_core::home_dir().join(rest)
    } else {
        PathBuf::from(raw)
    };
    let abs = if expanded.is_absolute() {
        expanded
    } else {
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")).join(expanded)
    };
    Some(abs.canonicalize().unwrap_or(abs))
}

/// Expand add/open/drop inputs into audio tracks: files pass
/// through when their extension is audio, folders scan
/// recursively (same depth/extension rules as the library
/// scan), anything else is counted as skipped so the status
/// line can say so honestly. Order preserved, duplicates out.
fn expand_audio_inputs(inputs: &[PathBuf]) -> (Vec<PathBuf>, usize) {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut skipped = 0usize;
    for input in inputs {
        if input.is_dir() {
            let before = out.len();
            scan_folder(input, &mut out, 0);
            if out.len() == before {
                skipped += 1;
            }
        } else if input.is_file() && is_audio_path(input) {
            out.push(input.clone());
        } else {
            skipped += 1;
        }
    }
    out.sort();
    out.dedup();
    (out, skipped)
}

/// Merge a fresh folder scan with the explicitly-added tracks
/// (only ones that still exist), sorted + deduped — the one
/// library shape every rescan lands in.
fn merge_library(mut scanned: Vec<PathBuf>, added: &[PathBuf]) -> Vec<PathBuf> {
    for p in added {
        if p.is_file() && is_audio_path(p) {
            scanned.push(p.clone());
        }
    }
    scanned.sort();
    scanned.dedup();
    scanned
}

/// File/folder arguments from argv (everything that is not a
/// `--flag`): `markhor-music song.mp3 ~/Albums` opens, adds
/// and plays. Headless `--` hooks are handled by cli() first.
fn file_args(args: &[String]) -> Vec<PathBuf> {
    args.iter().skip(1)
        .filter(|a| !a.starts_with("--"))
        .filter_map(|a| normalise_path(a))
        .collect()
}

fn fmt_clock(secs: f64) -> String {
    if !secs.is_finite() || secs < 0.0 {
        return "0:00".into();
    }
    let s = secs as i64;
    format!("{}:{:02}", s / 60, s % 60)
}

struct Player {
    child: Option<Child>,
    state: Arc<Mutex<(f64, f64)>>, // (position s, duration s)
    current: Option<PathBuf>,
    paused: bool,
    volume: i32, // 0..100
    eq_filter: Option<String>, // ffplay -af chain, None = flat
    backend: bool,
    last_exit_ok: bool,
    started_at: Option<std::time::Instant>,
}

impl Player {
    fn new() -> Player {
        Player {
            child: None,
            state: Arc::new(Mutex::new((0.0, 0.0))),
            current: None,
            paused: false,
            volume: 80,
            eq_filter: None,
            last_exit_ok: true,
            started_at: None,
            backend: markhor_core::which("ffplay"), // PATH lookup; executing ffplay -version cost ~300 ms before first paint (perf 2026-12-23)
        }
    }

    /// False when ffplay could not be started at all
    /// (removed/non-executable after the startup probe):
    /// the caller must not claim "Playing" (round-4).
    fn play(&mut self, path: &PathBuf, seek: f64) -> bool {
        self.stop();
        if !self.backend {
            return false;
        }
        let mut cmd = Command::new("ffplay");
        cmd.arg("-nodisp").arg("-autoexit").arg("-loglevel").arg("info");
        if seek > 0.5 {
            cmd.arg("-ss").arg(format!("{:.2}", seek));
        }
        cmd.arg("-volume").arg(self.volume.to_string());
        if let Some(af) = &self.eq_filter {
            cmd.arg("-af").arg(af);
        }
        // R15: "--" so a track named like an ffplay option
        // (-volume, -af...) is a file, not a flag.
        cmd.arg("--").arg(path);
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        let spawned = cmd.spawn();
        if let Err(e) = &spawned {
            println!("MUSIC_SPAWN_FAILED err={}", e);
            self.last_exit_ok = false;
            self.current = None;
            return false;
        }
        if let Ok(mut child) = spawned {
            if let Some(mut err) = child.stderr.take() {
                let state = self.state.clone();
                std::thread::spawn(move || {
                    let mut buf = [0u8; 4096];
                    let mut text = String::new();
                    loop {
                        match err.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                text.push_str(&String::from_utf8_lossy(&buf[..n]));
                                // ffplay status lines are \r-separated;
                                // keep only the tail to bound memory.
                                if text.len() > 8192 {
                                    let tail = text.split(['\r', '\n']).last().unwrap_or("").to_string();
                                    text = tail;
                                }
                                let mut st = state.lock().unwrap();
                                for seg in text.split(['\r', '\n']) {
                                    if let Some(d) = seg.split("Duration: ").nth(1) {
                                        // "00:00:30.00, start: ..." — keep
                                        // only the time before the comma.
                                        let d = d.trim().split(',').next().unwrap_or("");
                                        let parts: Vec<f64> = d.split(':').filter_map(|p| p.parse().ok()).collect();
                                        if parts.len() == 3 {
                                            st.1 = parts[0] * 3600.0 + parts[1] * 60.0 + parts[2];
                                        }
                                    }
                                    // Status line starts with the current
                                    // time in seconds, e.g. "  12.34".
                                    let first = seg.trim_start().split(' ').next().unwrap_or("");
                                    if let Ok(v) = first.parse::<f64>() {
                                        if v >= 0.0 && (seg.contains("A-V:") || seg.contains("aq=")) {
                                            st.0 = v;
                                        }
                                    }
                                }
                            }
                        }
                    }
                });
            }
            self.child = Some(child);
            self.started_at = Some(std::time::Instant::now());
            self.current = Some(path.clone());
            self.paused = false;
            // NB: read the duration in a separate statement —
            // locking the same Mutex twice in one expression
            // deadlocks the player thread (found by the extended
            // daily-driver: ffplay played, the app froze, the
            // position never advanced).
            let dur = self.state.lock().unwrap().1;
            *self.state.lock().unwrap() = (seek, dur);
            true
        } else {
            false
        }
    }

    fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.paused = false;
    }

    fn toggle_pause(&mut self) {
        if let Some(c) = &self.child {
            let pid = c.id() as i32;
            let sig = if self.paused { "CONT" } else { "STOP" };
            let _ = Command::new("kill").arg(format!("-{}", sig)).arg(pid.to_string()).status();
            self.paused = !self.paused;
        }
    }

    fn finished(&mut self) -> bool {
        if let Some(c) = &mut self.child {
            if let Ok(Some(status)) = c.try_wait() {
                self.last_exit_ok = status.success();
                self.child = None;
                self.current = None;
                self.paused = false;
                return true;
            }
        }
        false
    }
}

/// Real track metadata from ffprobe (v0.0.9 item 3): title /
/// artist / album, empty strings when the file has no tags (the UI
/// then falls back to the file name, as before).
#[derive(Clone, Default)]
struct Tags {
    title: String,
    artist: String,
    album: String,
    /// ffprobe found a real audio stream (2026-12-20 audit
    /// S13-156: a text file named .mp3 listed as a normal
    /// MP3 and Play silently skipped it). True when ffprobe
    /// itself is missing -- unknown is not condemned.
    playable: bool,
    /// R63: track length seconds (ffprobe format.duration),
    /// 0 = unknown. Rows showed only the file extension
    /// ("WAV") — useless beside a song title.
    duration: f64,
}

/// R48: tag cache on disk. The in-memory cache died with
/// the process, so EVERY Music launch re-ffprobed every
/// track (300 tracks = 300 execs before the library
/// settled, measured 1 ffprobe for a 1-track library).
/// Entries key on (path, size, mtime): a retagged or
/// replaced file reprobes, an untouched library launches
/// with zero ffprobe execs.
fn tags_cache_path() -> PathBuf {
    markhor_core::data_dir().join("music-tags.json")
}

fn file_stamp(path: &PathBuf) -> Option<(u64, i64)> {
    let md = std::fs::metadata(path).ok()?;
    let mtime = md.modified().ok()?
        .duration_since(std::time::UNIX_EPOCH).ok()?.as_secs() as i64;
    Some((md.len(), mtime))
}

fn load_tags_cache() -> std::collections::HashMap<PathBuf, Tags> {
    let v = markhor_appkit::load_json(&tags_cache_path());
    let mut out = std::collections::HashMap::new();
    if let Some(obj) = v.as_object() {
        for (path, e) in obj {
            let p = PathBuf::from(path);
            let (size, mtime) = match file_stamp(&p) {
                Some(s) => s,
                None => continue,
            };
            if e.get("size").and_then(|x| x.as_u64()) != Some(size)
                || e.get("mtime").and_then(|x| x.as_i64()) != Some(mtime) {
                continue;
            }
            let get = |k: &str| e.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
            out.insert(p, Tags {
                title: get("title"), artist: get("artist"), album: get("album"),
                playable: e.get("playable").and_then(|x| x.as_bool()).unwrap_or(false),
                duration: e.get("duration").and_then(|x| x.as_f64()).unwrap_or(0.0),
            });
        }
    }
    out
}

fn save_tags_cache(tags: &std::collections::HashMap<PathBuf, Tags>) {
    let mut obj = serde_json::Map::new();
    for (p, t) in tags.iter().take(5000) {
        if let Some((size, mtime)) = file_stamp(p) {
            obj.insert(p.to_string_lossy().to_string(), serde_json::json!({
                "size": size, "mtime": mtime, "title": t.title,
                "artist": t.artist, "album": t.album, "playable": t.playable, "duration": t.duration,
            }));
        }
    }
    markhor_appkit::save_json(&tags_cache_path(), &serde_json::Value::Object(obj));
}

fn probe_tags(path: &PathBuf) -> Tags {
    if !path.exists() {
        return Tags::default();
    }
    let out = std::process::Command::new("ffprobe")
        .args(["-v", "quiet", "-print_format", "json", "-show_format",
               "-show_streams", "-select_streams", "a", "--"])
        .arg(path)
        .output();
    let Ok(out) = out else {
        return Tags { playable: true, ..Tags::default() };
    };
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
        return Tags::default();
    };
    let playable = v.get("streams").and_then(|s| s.as_array())
        .map(|a| !a.is_empty()).unwrap_or(false);
    let duration = v.get("format").and_then(|f| f.get("duration"))
        .and_then(|d| d.as_str()).and_then(|d| d.parse::<f64>().ok())
        .unwrap_or(0.0);
    let Some(tags) = v.get("format").and_then(|f| f.get("tags")) else {
        return Tags { playable, duration, ..Tags::default() };
    };
    let get = |k: &str| {
        tags.as_object()
            .and_then(|o| {
                o.iter()
                    .find(|(kk, _)| kk.eq_ignore_ascii_case(k))
                    .and_then(|(_, vv)| vv.as_str())
            })
            .unwrap_or("")
            .trim()
            .to_string()
    };
    Tags { title: get("title"), artist: get("artist"), album: get("album"), playable, duration }
}

/// Honest refusal for a track that cannot play, or None
/// when it can (S13-156). Pure apart from the probe.
fn unplayable_reason(path: &PathBuf, playable: bool) -> Option<String> {
    let name = path.file_name().map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if !path.exists() {
        Some(format!("{} is missing \u{2014} the file was moved or deleted", name))
    } else if !playable {
        Some(format!("Cannot play {} \u{2014} damaged, or not really an audio file", name))
    } else {
        None
    }
}

/// v0.0.186 Music empty-state geometry. Audit:
/// both No Songs states (Songs list, Albums/
/// Artists groups) used the fixed 600 px box
/// centred at (px+w)/2, so at narrow widths it
/// clipped past the pane (at 700 wide: box
/// 174..774 against the 248..676 pane, the hint
/// clipped at both edges in pre-fix captures at
/// font_size 17, light and dark) and sat 12 px
/// right of the pane centre even at the default
/// 900. Neighbour audit at font_size 17 /
/// narrow: the view heading (a playlist, album
/// or artist name) was unbounded draw_text
/// running over the search field, the search
/// field's fixed 220 px at px+pw-220 started
/// left of the pane at degenerate widths (the
/// group back button likewise), the now-playing
/// title bound (pw-200) ran 50 px under the
/// transport buttons at px+pw-250, and the
/// row/sidebar text and hit widths (pw-150,
/// pw-140, pw-30, sw-72, sw-60, sw-38, sw-24,
/// sw-16) could go negative. Now the empty box
/// is capped at music_empty_max_width and
/// centred on the pane (the default 600 px box
/// is exact at 900 wide), the heading
/// ellipsises before the toolbar, the search
/// field shrinks inside the pane instead of
/// starting over the sidebar, the title bound
/// stops a gap before transport, and text/hit
/// widths clamp at 0. Pure; MUSIC_EMPTY logs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EmptyGeom {
    cx: i32,
    w: i32,
}

fn music_empty_geom(px: i32, pw: i32,
                    m: &markhor_theme::Metrics) -> EmptyGeom {
    let pw = pw.max(0);
    EmptyGeom {
        cx: px + pw / 2,
        w: m.music_empty_max_width.max(0).min(pw),
    }
}

/// Pane text width past a fixed inset, clamped at
/// 0 (was pw-inset, negative at degenerate widths).
fn pane_text_w(pw: i32, inset: i32) -> i32 {
    (pw - inset).max(0)
}

/// Header toolbar geometry (pure): heading +
/// optional group back button + search field,
/// right-aligned. The heading was unbounded and
/// the field fixed at 220 px from px+pw-220, so
/// a long playlist/album name ran over the
/// field and the field started over the sidebar
/// at degenerate widths. Now the heading
/// ellipsises before the toolbar and the field
/// shrinks inside the pane (the back button
/// keeps its 100 px, the field yields first).
/// Exact at the default width (search 220 at
/// pw-220, back 100 at pw-330).
/// v0.0.199: at narrow 480 (pw 208) that bound
/// left the heading 0 px wide behind a
/// full-pane search field (both text sizes),
/// and with a group open the back button
/// painted at px-12 over the sidebar. Now once
/// the heading would fall below
/// music_header_heading_min_width the controls
/// shrink proportionally inside the pane right
/// of the reserved heading span (heading 80 /
/// search 116 at 480; heading 80 / back 48 /
/// search 58 with a group). Exact at every
/// width where the heading already stayed
/// usable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeaderGeom {
    heading_max_w: i32,
    back_off: i32,
    back_w: i32,
    search_off: i32,
    search_w: i32,
}

fn header_geom(pw: i32, back: bool,
               m: &markhor_theme::Metrics) -> HeaderGeom {
    let pw = pw.max(0);
    let back_reserve = if back { 110 } else { 0 };
    let search_w = 220.min((pw - back_reserve).max(0));
    let search_off = pw - search_w;
    let back_off = search_off - 110;
    let heading_max_w = if back {
        (back_off - 12).max(0)
    } else {
        (search_off - 12).max(0)
    };
    let heading_min = m.music_header_heading_min_width.max(0);
    if heading_max_w >= heading_min {
        return HeaderGeom {
            heading_max_w, back_off, back_w: 100,
            search_off, search_w,
        };
    }
    if pw <= heading_min + 12 {
        return HeaderGeom {
            heading_max_w: pw, back_off: pw, back_w: 0,
            search_off: pw, search_w: 0,
        };
    }
    let avail = pw - heading_min - 12;
    if back {
        let widths = markhor_appkit::bounded_button_row_gap(
            &[100, 220], avail, 10, m);
        let (back_w, search_w) = (widths[0], widths[1]);
        let search_off = pw - search_w;
        let back_off = search_off - 10 - back_w;
        HeaderGeom {
            heading_max_w: (back_off - 12).max(0),
            back_off, back_w, search_off, search_w,
        }
    } else {
        let search_w = 220.min(avail);
        let search_off = pw - search_w;
        HeaderGeom {
            heading_max_w: (search_off - 12).max(0),
            back_off: search_off - 110, back_w: 100,
            search_off, search_w,
        }
    }
}

/// v0.0.146 now-playing line bounds. Audit
/// (measured ink, Inter): the player bar painted
/// the no-backend line at px, the elapsed clock
/// at px, "Volume N%" at bx=px+pw-250 and the EQ
/// preset name at ex+spacing_lg+92 unbounded via
/// draw_text. At the default text size the
/// no-backend line (340 px) and elapsed clock
/// ("59:59 / 59:59" 83 px, Shuffle fixed at
/// px+96) fit, but "Volume 100%" (85 px) already
/// ran 1 px under the volume slider fixed at
/// bx+84 with no gap; at font_size 17 the
/// no-backend line is 519 px (past a 760-wide
/// window's edge from px=248), the elapsed clock
/// 115 px (under Shuffle), "Volume 100%" 126 px
/// (42 px under the slider) and the "Equaliser"
/// heading 113 px, so the preset name at the
/// fixed +92 offset overlapped the heading ink
/// by 21 px. Now every line ellipsises into a
/// derived bound and the neighbours move instead
/// of the canonical labels truncating: Shuffle
/// (and Repeat/EQ with it) shifts right so the
/// canonical elapsed clock keeps the spacing_sm
/// gap, capped so EQ still ends a gap before
/// the volume block; the slider shifts right of
/// the canonical "Volume 100%" plus the gap and
/// the whole volume block shifts left if that
/// would push the slider past the player bar's
/// right edge; the preset name starts after the
/// measured heading plus the gap. Default
/// geometry is unchanged except the slider,
/// which moves 9 px right so "Volume 100%"
/// clears it (slider_x=719 at 900 wide).
struct MusicLines {
    nobackend_max_w: f64,
    elapsed_max_w: f64,
    shuffle_off: i32,
    vol_x: i32,
    vol_max_w: f64,
    slider_x: i32,
    slider_w: i32,
    title_max_w: i32,
    transport_row: bool,
    transport_x: i32,
    prev_w: i32,
    play_w: i32,
    next_w: i32,
    stop_w: i32,
}

/// v0.0.200 bounded player bar. Audit (narrow
/// 480, pw 208, both text sizes): the title
/// bound pw-254 collapsed to 0, the transport
/// row started at px+pw-250 = px-42 painting
/// Prev over the sidebar, and the Volume label
/// at vol_x 206/202 (over the sidebar) overlapped
/// the elapsed clock at px. Now once the title
/// would fall below music_player_title_min_width
/// the transport moves to its own row under the
/// title (bar grows a row, the v0.0.147 pattern),
/// shrinking proportionally inside the pane, and
/// once the Volume block would overlap the
/// canonical clock the label/slider shrink
/// proportionally right of it. Exact at the
/// default width and wherever the title stayed
/// usable and the clock cleared the Volume
/// block.
fn music_lines_geometry(
    w: i32, sidebar: i32, spacing_xl: i32, spacing_lg: i32,
    gap: i32, slider_w: i32, elapsed_w: i32, volume_w: i32,
    m: &markhor_theme::Metrics,
) -> MusicLines {
    let gap = gap.max(0);
    let px = sidebar + spacing_xl;
    let pw = (w - px - spacing_xl).max(0);
    let bx = px + pw - 250;
    // Shuffle/Repeat/EQ row: EQ ends 246 px right
    // of Shuffle; keep a gap before the volume
    // block at bx when the width allows it.
    let shuffle_cap = (pw - 250 - gap - 246).max(96);
    let shuffle_off = (elapsed_w + gap).clamp(96, shuffle_cap);
    let mut elapsed_max_w = (shuffle_off - gap)
        .min(w - spacing_lg - px).max(0) as f64;
    let slider_off = (volume_w + gap).max(84);
    let mut vol_x = (px + pw - slider_off - slider_w)
        .min(bx).max(spacing_lg);
    let mut vol_max_w = (slider_off - gap).max(0) as f64;
    let mut slider_x = vol_x + slider_off;
    let mut slider_w = slider_w.max(0);
    // Transport + title. The title bound stops before
    // the Lyrics/Full buttons (bx-156) when they show:
    // pw-254 alone let a long title paint under them,
    // and at font_size 20 even "Nothing playing"
    // overlapped Lyrics (round-6 capture). The row
    // threshold grows with text size so the title
    // keeps a readable width or transport takes its
    // own row.
    let lyrics_left = if bx - 156 > px + 200 { bx - 156 } else { bx };
    let title_old = (pw - 254).max(0)
        .min((lyrics_left - px - gap).max(0));
    let title_min = m.music_player_title_min_width.max(0)
        + ((m.font_size - 11.0).max(0.0) * 16.0) as i32;
    let transport_row = title_old < title_min;
    let (title_max_w, transport_x, prev_w, play_w, next_w, stop_w) =
        if transport_row {
            let widths = markhor_appkit::bounded_button_row_gap(
                &[44, 56, 44, 70], pw, gap, m);
            let row_w = widths.iter().sum::<i32>() + 3 * gap;
            (pw, px + (pw - row_w).max(0),
             widths[0], widths[1], widths[2], widths[3])
        } else {
            (title_old, bx, 44, 56, 44, 70)
        };
    // Bottom row: Volume block clear of the clock.
    if vol_x < px + elapsed_w.max(0) {
        let elapsed_reserve = elapsed_w.max(0).min(pw);
        elapsed_max_w = elapsed_reserve as f64;
        vol_x = px + elapsed_reserve + gap;
        let avail = (px + pw - vol_x).max(0);
        let widths = markhor_appkit::bounded_button_row_gap(
            &[volume_w.max(0), slider_w], avail, gap, m);
        vol_max_w = widths[0] as f64;
        slider_w = widths[1];
        slider_x = vol_x + widths[0] + gap;
        if avail == 0 {
            slider_x = vol_x;
        }
    }
    // Clock keeps its measured width when Volume is clear
    // (shuffle cap used to ellipsise it at large text).
    elapsed_max_w = elapsed_max_w.max(
        (elapsed_w.max(0).min((vol_x - px - gap).max(0))) as f64);
    MusicLines {
        nobackend_max_w: pw as f64,
        elapsed_max_w,
        shuffle_off,
        vol_x,
        vol_max_w,
        slider_x,
        slider_w,
        title_max_w,
        transport_row,
        transport_x,
        prev_w, play_w, next_w, stop_w,
    }
}

/// v0.0.146 EQ heading/preset bounds: the preset
/// name starts at the larger of the old fixed
/// offset and the measured heading plus the
/// spacing_sm gap, and both lines ellipsise
/// inside the panel's spacing_lg insets.
/// Returns (heading_max_w, preset_off,
/// preset_max_w), offsets from the panel x.
fn eq_lines_geometry(ew: i32, spacing_lg: i32, gap: i32, heading_w: i32) -> (f64, i32, f64) {
    let preset_off = (spacing_lg + 92)
        .max(spacing_lg + heading_w + gap.max(0));
    (
        (ew - 2 * spacing_lg).max(0) as f64,
        preset_off,
        (ew - preset_off - spacing_lg).max(0) as f64,
    )
}

/// v0.0.147 Shuffle/Repeat/EQ + EQ preset buttons
/// sized to their labels. Audit (measured ink,
/// Inter): the player-bar buttons were fixed at
/// 78/108/44 px and the EQ preset buttons at the
/// music_eq_preset_button_width token (132 px),
/// labels ellipsising inside row_padding_x
/// insets (boxes 58/88/24/112). At the default
/// text size every label fits (Shuffle 48,
/// widest Repeat "Repeat: One" 83, EQ 19,
/// widest preset "Treble Reducer" 102); at
/// font_size 17 they measure 74/132/31/160, so
/// all four truncated ("Shu…", "Repea…", "…",
/// "Bass Bo…"). Now each button is the larger
/// of its old fixed width and its widest
/// canonical label plus the insets. The preset
/// grid then wraps to fewer per row and the EQ
/// panel grows to keep the sliders inside it
/// (eq_preset_geometry / eq_panel_height). The
/// Shuffle row cannot fit beside the elapsed
/// clock and volume block at font_size 17 in a
/// 900-wide window (sized row 313 px, 243 px
/// available), so when the sized row does not
/// fit on the elapsed/volume line the player
/// bar grows a second row for it instead of
/// truncating any label (bar 96 -> 96 +
/// button_height + 2*spacing_sm); at narrow
/// widths the row caps inside the player-bar
/// width, shrinking proportionally. Default
/// geometry is unchanged except the EQ panel,
/// 1 px taller so its band labels keep the
/// spacing_xs bottom margin.
struct MusicButtons {
    shuffle_w: i32,
    repeat_w: i32,
    eq_w: i32,
    row_w: i32,
    two_row: bool,
}

fn music_buttons_geometry(
    avail_one_row: i32, pw: i32, gap: i32, inset: i32,
    shuffle_label_w: i32, repeat_label_w: i32, eq_label_w: i32,
) -> MusicButtons {
    let gap = gap.max(0);
    let mut widths = [
        78.max(shuffle_label_w + 2 * inset.max(0)),
        108.max(repeat_label_w + 2 * inset.max(0)),
        44.max(eq_label_w + 2 * inset.max(0)),
    ];
    let row_w = widths.iter().sum::<i32>() + 2 * gap;
    if row_w <= avail_one_row {
        return MusicButtons {
            shuffle_w: widths[0], repeat_w: widths[1],
            eq_w: widths[2], row_w, two_row: false,
        };
    }
    // Second row: cap inside the player-bar width.
    let avail = (pw - 2 * gap).max(0);
    let sum = widths.iter().sum::<i32>();
    if sum > avail && sum > 0 {
        for w in widths.iter_mut() {
            *w = *w * avail / sum;
        }
    }
    MusicButtons {
        shuffle_w: widths[0], repeat_w: widths[1],
        eq_w: widths[2],
        row_w: widths.iter().sum::<i32>() + 2 * gap,
        two_row: true,
    }
}

/// v0.0.147 EQ preset grid: button width is the
/// larger of the token and the widest preset
/// label plus the row_padding_x insets, capped
/// inside the panel's spacing_md insets; the
/// grid wraps at that width. Returns
/// (button_w, per_row, rows).
fn eq_preset_geometry(
    ew: i32, token_bw: i32, widest_label_w: i32,
    inset: i32, spacing_md: i32, gap: i32, count: i32,
) -> (i32, i32, i32) {
    let bw = token_bw.max(widest_label_w + 2 * inset.max(0))
        .min((ew - 2 * spacing_md).max(0));
    let per_row = ((ew - 2 * spacing_md + gap.max(0))
        / (bw + gap.max(0)).max(1)).max(1);
    let rows = (count.max(0) + per_row - 1) / per_row;
    (bw, per_row, rows)
}

/// v0.0.147 EQ panel height: the token, or the
/// height the heading + preset rows + band
/// sliders + labels actually need (plus the
/// spacing_xs bottom margin), whichever is
/// taller. Default 267 (token 266, content
/// 263); font_size 17 wraps to 4 preset rows
/// and needs 317.
#[allow(clippy::too_many_arguments)]
fn eq_panel_height(
    token_h: i32, rows: i32, heading_h: i32, small_h: i32,
    spacing_md: i32, spacing_sm: i32, spacing_xs: i32,
    button_h: i32, slider_h: i32,
) -> i32 {
    let content = spacing_md + heading_h + spacing_sm
        + rows.max(0) * (button_h + spacing_sm)
        + spacing_md + small_h + spacing_xs
        + slider_h + spacing_xs + (small_h + 4);
    token_h.max(content + spacing_sm)
}

/// v0.0.147 derived Music layout, recomputed at
/// the start of every draw() from the measured
/// canonical labels and shared by the scene
/// bounds, painting and the EQ drag hit-test so
/// they can never disagree.
#[derive(Clone, Copy)]
struct MusicLayout {
    bar_h: i32,
    shuffle_w: i32,
    repeat_w: i32,
    eq_w: i32,
    row_w: i32,
    two_row: bool,
    /// v0.0.200 transport on its own row below
    /// the title (player bar grows by
    /// button_height + spacing_sm).
    transport_row: bool,
    player_extra: i32,
    eq_bw: i32,
    eq_per_row: i32,
    eq_rows: i32,
    eq_panel_h: i32,
    shuffle_label_w: i32,
    repeat_label_w: i32,
    eq_label_w: i32,
    preset_label_w: i32,
    sidebar_extra: i32,
    sidebar_status_h: i32,
}

impl Default for MusicLayout {
    fn default() -> Self {
        MusicLayout {
            bar_h: 112, shuffle_w: 78, repeat_w: 108,
            eq_w: 44, row_w: 246, two_row: false,
            transport_row: false, player_extra: 0,
            eq_bw: 132, eq_per_row: 4, eq_rows: 3,
            eq_panel_h: 266, shuffle_label_w: 0,
            repeat_label_w: 0, eq_label_w: 0,
            preset_label_w: 0, sidebar_extra: 0,
            sidebar_status_h: 0,
        }
    }
}


/// v0.0.148 sidebar text bounds. Audit: the
/// Library/Playlists/Up Next headings and the
/// Songs/Albums/Artists rows painted unbounded
/// draw_text (a narrow/custom sidebar or a large
/// count ran past the sidebar edge), the
/// Rename/Delete buttons were fixed half-widths
/// (96 px each at the 224 token) ellipsising
/// inside row_padding_x insets, so "Rename"
/// truncated ("Rena…") at font_size 17, and the
/// two-line status at fixed h-48 clipped at the
/// window bottom at font_size 17 (both visible
/// in the v0.0.147 captures). Now headings box
/// inside the 16 px margins, browse rows inside
/// their selection bubble, Rename/Delete size to
/// their labels plus the compact
/// selection_padding_x insets (the v0.0.85
/// compact-row pattern; old half-widths kept as
/// the floor, proportional cap inside the
/// sidebar), and the status block lifts so its
/// measured wrapped height keeps the spacing_sm
/// bottom margin without touching the buttons
/// above it. Default geometry unchanged.
struct SidebarText {
    heading_max_w: f64,
    browse_max_w: f64,
    rename_w: i32,
    delete_w: i32,
}

fn sidebar_text_geometry(
    sw: i32, gap: i32, inset: i32,
    rename_label_w: i32, delete_label_w: i32,
) -> SidebarText {
    let gap = gap.max(0);
    let old = ((sw - 32) / 2).max(0);
    let mut widths = [
        old.max(rename_label_w + 2 * inset.max(0)),
        old.max(delete_label_w + 2 * inset.max(0)),
    ];
    let avail = (sw - 24 - gap).max(0);
    // Over the available width: first take the
    // excess from whichever button has slack
    // above its label need (Delete's old
    // half-width funds Rename's growth), and
    // only shrink proportionally when neither
    // label can fit whole.
    let needs = [
        rename_label_w + 2 * inset.max(0),
        delete_label_w + 2 * inset.max(0),
    ];
    let mut excess = widths.iter().sum::<i32>() - avail;
    for i in 0..2 {
        if excess <= 0 { break; }
        let slack = (widths[i] - needs[i]).max(0);
        let take = slack.min(excess);
        widths[i] -= take;
        excess -= take;
    }
    let sum = widths.iter().sum::<i32>();
    if sum > avail && sum > 0 {
        for w in widths.iter_mut() {
            *w = *w * avail / sum;
        }
    }
    SidebarText {
        heading_max_w: (sw - 32).max(0) as f64,
        browse_max_w: (sw - 40).max(0) as f64,
        rename_w: widths[0],
        delete_w: widths[1],
    }
}

/// v0.0.148 form-stack growth: the status zone
/// below the Rename/Delete row was a fixed
/// 48 px, but a two-line status at font_size 17
/// measures 56 px, so it clipped at the bottom
/// edge. The whole form stack (field, Create,
/// Rename/Delete) lifts by the excess and the
/// sidebar partition above it shrinks to match
/// (sidebar_layout's extra), instead of the
/// status truncating or overlapping.
fn sidebar_form_extra(status_h: i32, spacing_sm: i32) -> i32 {
    (status_h.max(0) + spacing_sm.max(0) - 48).max(0)
}

/// v0.0.148 status top: the old h-48 when the
/// zone did not grow; otherwise bottom-aligned
/// with the spacing_sm margin, never
/// overlapping the lifted Rename/Delete row.
fn sidebar_status_y(
    h: i32, extra: i32, button_h: i32,
    spacing_xs: i32, spacing_sm: i32, status_h: i32,
) -> i32 {
    let top = if extra > 0 {
        h - spacing_sm.max(0) - status_h.max(0)
    } else {
        h - 48
    };
    top.max(h - 84 - extra.max(0) + button_h + spacing_xs.max(0))
}

struct Music {
    conn: markhor_appkit::Conn,
    win: Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    // v0.0.16 R3: wheel scroll offset (rows) — lists used to
    // truncate at the fold with items unreachable.
    scroll: i32,
    scroll_sub: i32,
    library: Vec<PathBuf>,
    playlists: Vec<Playlist>,
    hidden: Vec<PathBuf>,
    view: Option<usize>, // None = library, Some(i) = playlist i
    browse: u8,          // 0 songs, 1 albums, 2 artists
    group: Option<String>,
    shuffle: bool,
    repeat: u8,
    selected: Option<PathBuf>,
    player: Player,
    f_new: String,
    f_new_c: usize,
    /// R89: playlist create/rename is a dedicated modal
    /// (Some(false)=create, Some(true)=rename), not an
    /// always-visible sidebar form.
    pl_modal: Option<bool>,
    f_search: String,
    f_search_c: usize,
    focus: u8, // 0 none, 1 new-playlist, 2 search
    edit_anchor: Option<usize>,
    clip: markhor_appkit::Clipboard,
    status: String,
    last_draw_s: i64,
    last_pos_s: i64,
    tags: std::collections::HashMap<PathBuf, Tags>,
    /// R9: tag probing is async (one worker, ffprobe per
    /// track off the UI thread). Before, draw() probed the
    /// WHOLE library synchronously on first paint after a
    /// scan — 300 tracks froze the window for seconds
    /// (measured: 0 presents during a 3.5 s scroll).
    tags_pending: std::collections::HashSet<PathBuf>,
    tags_req: Option<std::sync::mpsc::Sender<PathBuf>>,
    tags_rx: Option<std::sync::mpsc::Receiver<(PathBuf, Tags)>>,
    tags_log_done: bool,
    // Item I1/I3: context menu + the Play Next queue.
    eq_open: bool,
    eq_preset: String,
    eq_gains: [f64; 10],
    // v0.0.62 drag state: band being dragged (preview only,
    // commit on release) / seek target fraction preview.
    eq_drag: Option<usize>,
    seek_drag: Option<f64>,
    /// v0.0.64 volume-slider drag preview (None = not
    /// dragging); the volume commits once, on release.
    vol_drag: Option<i32>,
    /// v0.0.68 main-list scrollbar drag: (grab offset,
    /// track_y, track_h, thumb_h, max_off) while held,
    /// plus the last scroll instant for the
    /// scrollbar_visibility=when-scrolling token.
    sb_drag: Option<(i32, i32, i32, i32, usize)>,
    /// v0.0.69 sidebar scrollbar drag, same shape as sb_drag.
    sub_sb_drag: Option<(i32, i32, i32, i32, usize)>,
    /// v0.0.108 Up Next queue scroll offset (pixels),
    /// its scrollbar drag (same shape), and the queue
    /// viewport geometry from the last paint, shared by
    /// the press/wheel hit-tests.
    scroll_queue: i32,
    queue_sb_drag: Option<(i32, i32, i32, i32, usize)>,
    queue_list_y: i32,
    queue_view_h: i32,
    queue_max: i32,
    last_scroll: std::time::Instant,
    menu: markhor_appkit::ContextMenu,
    menu_track: Option<PathBuf>,
    menu_playlist: Option<usize>,
    up_next: Vec<PathBuf>,
    /// R126: tracks already played in this shuffle cycle.
    shuffle_played: std::collections::HashSet<PathBuf>,
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
    // v0.0.146 painted volume-slider x (derived
    // from the measured Volume label), shared by
    // the drag hit-test; last logged line bounds.
    vol_slider_x: i32,
    /// v0.0.200 painted volume slider width
    /// (shrinks at narrow; drag math follows it).
    vol_slider_w: i32,
    lines_log: Vec<String>,
    /// v0.0.186 deduped empty-state geometry log.
    empty_log: String,
    /// v0.0.199 last logged header geometry
    /// (change-from-last, so returning from a
    /// group re-logs the bounded header).
    header_log: String,
    // v0.0.147 derived layout (player-bar height,
    // sized Shuffle/Repeat/EQ + preset buttons),
    // recomputed at the start of every draw().
    layout: MusicLayout,
    scan_job: Option<(std::sync::Arc<std::sync::Mutex<(usize, usize)>>,
                      std::sync::Arc<std::sync::atomic::AtomicBool>,
                      std::sync::mpsc::Receiver<(Vec<PathBuf>, bool)>)>,
    lyrics_open: bool,
    lyrics: Option<(PathBuf, Option<String>)>,
    lyrics_rx: Option<std::sync::mpsc::Receiver<(PathBuf, Option<String>)>>,
    np_full: bool,
    art_cache: std::collections::HashMap<PathBuf, Option<PathBuf>>,
    art_rx: Option<std::sync::mpsc::Receiver<(PathBuf, Option<PathBuf>)>>,
    art_tx: Option<std::sync::mpsc::Sender<(PathBuf, Option<PathBuf>)>>,
    /// Explicitly-added tracks (persisted; see Store::added).
    added: Vec<PathBuf>,
    /// Add/Open panel overlay + what choosing does:
    /// true = add and play the first chosen track.
    panel: Option<markhor_appkit::OpenPanel>,
    panel_play: bool,
    /// XDND drop target state (hover source + offered types,
    /// then the pending selection conversion).
    xdnd: markhor_appkit::xdnd::Atoms,
    drop_hover: Option<(u32, u32, Vec<u32>)>, // source, version, types
    drop_pending: Option<(u32, u32, u32)>,    // source, version, chosen type
    drop_incr: Option<markhor_appkit::xdnd::IncrReceiver>,
}

impl Music {
    /// Tags for a track, cached for the process lifetime
    /// (a rescan reuses the cache). R9: a cache miss queues
    /// ONE background worker (sequential ffprobe, no thread
    /// storm) and returns the unknown state — filename
    /// title, playable assumed — so first paint after a
    /// large scan never waits on hundreds of forks. The
    /// real tags land via poll_workers and repaint.
    fn tags_for(&mut self, p: &PathBuf) -> Tags {
        if let Some(t) = self.tags.get(p) {
            return t.clone();
        }
        if self.tags_pending.insert(p.clone()) {
            if self.tags_req.is_none() {
                let (req_tx, req_rx) = std::sync::mpsc::channel::<PathBuf>();
                let (res_tx, res_rx) = std::sync::mpsc::channel::<(PathBuf, Tags)>();
                std::thread::spawn(move || {
                    while let Ok(path) = req_rx.recv() {
                        let tags = probe_tags(&path);
                        if res_tx.send((path, tags)).is_err() {
                            break;
                        }
                    }
                });
                self.tags_req = Some(req_tx);
                self.tags_rx = Some(res_rx);
            }
            if let Some(tx) = &self.tags_req {
                let _ = tx.send(p.clone());
            }
        }
        Tags { playable: true, ..Tags::default() }
    }

    /// Synchronous probe for the one track the user just
    /// asked to play: the unplayable refusal (S13-156)
    /// must be honest before ffplay is handed the file.
    fn tags_for_sync(&mut self, p: &PathBuf) -> Tags {
        if let Some(t) = self.tags.get(p) {
            return t.clone();
        }
        let t = probe_tags(p);
        self.tags_pending.remove(p);
        self.tags.insert(p.clone(), t.clone());
        t
    }

    /// (title, subtitle) for display: tags win, file name is the
    /// fallback; subtitle is "Artist — Album" with either part
    /// optional.
    fn display_for(&mut self, p: &PathBuf) -> (String, String) {
        let tg = self.tags_for(p);
        let title = if !tg.title.is_empty() {
            tg.title
        } else {
            p.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
        };
        let sub = match (tg.artist.is_empty(), tg.album.is_empty()) {
            (false, false) => format!("{} — {}", tg.artist, tg.album),
            (false, true) => tg.artist,
            (true, false) => tg.album,
            (true, true) => String::new(),
        };
        (title, sub)
    }

    fn save(&self) {
        save_store(&Store {
            playlists: self.playlists.clone(),
            added: self.added.clone(),
            hidden: self.hidden.clone(),
            queue: self.up_next.clone(),
            shuffle: self.shuffle,
            repeat: self.repeat,
            volume: self.player.volume,
            eq_preset: self.eq_preset.clone(),
            eq_gains: self.eq_gains,
        });
    }

    fn view_tracks(&mut self) -> Vec<PathBuf> {
        let base: Vec<PathBuf> = match self.view {
            None => self.library.iter().filter(|p| !self.hidden.contains(p)).cloned().collect(),
            Some(i) => self.playlists.get(i).map(|p| p.tracks.clone()).unwrap_or_default(),
        };
        let q = self.f_search.trim().to_lowercase();
        let group = self.group.clone();
        let browse = self.browse;
        let mut out = Vec::new();
        for p in base {
            if let Some(g) = &group {
                let tg = self.tags_for(&p);
                let key = if browse == 1 { tg.album } else { tg.artist };
                let key = if key.is_empty() { "Unknown".to_string() } else { key };
                if &key != g {
                    continue;
                }
            }
            if !q.is_empty() {
                let (title, sub) = self.display_for(&p);
                let hay = format!("{} {} {}", title, sub, p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()).to_lowercase();
                if !hay.contains(&q) {
                    continue;
                }
            }
            out.push(p);
        }
        out
    }

    /// Album or artist groups with track counts (browse 1/2).
    fn groups(&mut self) -> Vec<(String, usize)> {
        let base: Vec<PathBuf> = self.library.iter().filter(|p| !self.hidden.contains(p)).cloned().collect();
        let mut map: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
        for p in &base {
            let tg = self.tags_for(p);
            let key = if self.browse == 1 { tg.album } else { tg.artist };
            let key = if key.is_empty() { "Unknown".to_string() } else { key };
            *map.entry(key).or_default() += 1;
        }
        map.into_iter().collect()
    }

    fn rescan(&mut self) {
        if self.scan_job.is_some() {
            self.status = "Library scan already running".into();
            return;
        }
        let progress = std::sync::Arc::new(std::sync::Mutex::new((0usize, 0usize)));
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let (progress, cancel) = (progress.clone(), cancel.clone());
            std::thread::spawn(move || {
                let _ = tx.send(scan_library_progress(&progress, &cancel));
            });
        }
        self.scan_job = Some((progress, cancel, rx));
        self.status = "Scanning library…".into();
        println!("MUSIC_SCAN_START");
    }

    fn poll_workers(&mut self) {
        if let Some((_, _, rx)) = &self.scan_job {
            if let Ok((tracks, cancelled)) = rx.try_recv() {
                self.scan_job = None;
                if cancelled {
                    self.status = format!(
                        "Scan cancelled — {} found so far kept out; library unchanged",
                        markhor_core::count_noun(tracks.len(), "song", "songs"));
                    println!("MUSIC_SCAN_CANCELLED found={}", tracks.len());
                } else {
                    self.library = merge_library(tracks, &self.added);
                    self.status = format!("Library: {}", markhor_core::count_noun(self.library.len(), "song", "songs"));
                    println!("MUSIC_RESCAN tracks={}", self.library.len());
                }
                self.draw();
            }
        }
        if let Some(rx) = &self.lyrics_rx {
            if let Ok((path, text)) = rx.try_recv() {
                self.lyrics_rx = None;
                self.lyrics = Some((path, text));
                self.draw();
            }
        }
        if let Some(rx) = &self.art_rx {
            while let Ok((path, art)) = rx.try_recv() {
                self.art_cache.insert(path, art);
            }
        }
        // R9: landed tag probes repaint once per batch.
        let mut landed = false;
        if let Some(rx) = &self.tags_rx {
            while let Ok((path, tags)) = rx.try_recv() {
                self.tags_pending.remove(&path);
                if !self.tags_log_done
                    && self.library.first() == Some(&path) {
                    self.tags_log_done = true;
                    println!("MUSIC_TAGS title={:?} artist={:?} album={:?}",
                        tags.title, tags.artist, tags.album);
                }
                self.tags.insert(path, tags);
                landed = true;
            }
        }
        if landed {
            // Persist once the probe queue drains, not per
            // track (300 tracks must not mean 300 rewrites).
            if self.tags_pending.is_empty() {
                save_tags_cache(&self.tags);
            }
            self.draw();
        }
    }

    fn ensure_art(&mut self, path: &PathBuf) {
        if self.art_cache.contains_key(path) {
            return;
        }
        self.art_cache.insert(path.clone(), None);
        if self.art_tx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            self.art_tx = Some(tx);
            self.art_rx = Some(rx);
        }
        let tx = self.art_tx.as_ref().unwrap().clone();
        let path2 = path.clone();
        std::thread::spawn(move || {
            let art = extract_cover(&path2);
            let _ = tx.send((path2, art));
        });
    }

    fn fetch_lyrics(&mut self, path: &PathBuf) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.lyrics_rx = Some(rx);
        let path2 = path.clone();
        std::thread::spawn(move || {
            let _ = tx.send((path2.clone(), probe_lyrics(&path2)));
        });
    }

    /// Add tracks from any entry point (panel, CLI arg, drop):
    /// folders expand, non-audio is skipped and counted, new
    /// tracks join the library AND the persisted added list
    /// (so rescans/restarts keep them wherever they live), a
    /// previously deleted-from-library track comes back, and
    /// `play` starts the first track. Returns tracks added
    /// that were not already in the library.
    fn add_tracks(&mut self, inputs: &[PathBuf], play: bool, source: &str) -> usize {
        let (tracks, skipped) = expand_audio_inputs(inputs);
        if tracks.is_empty() {
            self.status = if skipped > 0 {
                "No audio files in that selection — mp3, ogg, flac, wav or m4a".into()
            } else {
                "Nothing to add".into()
            };
            println!("MUSIC_ADD_NONE source={} skipped={}", source, skipped);
            self.draw();
            return 0;
        }
        let mut fresh = 0usize;
        for t in &tracks {
            if !self.library.contains(t) {
                self.library.push(t.clone());
                fresh += 1;
            }
            if !self.added.contains(t) {
                self.added.push(t.clone());
            }
            self.hidden.retain(|h| h != t);
        }
        self.library.sort();
        self.library.dedup();
        self.view = None;
        self.browse = 0;
        self.group = None;
        self.scroll = 0;
        self.selected = tracks.first().cloned();
        self.save();
        println!("MUSIC_ADD source={} tracks={} fresh={} skipped={} library={} first={}",
            source, tracks.len(), fresh, skipped, self.library.len(),
            tracks.first().map(|t| t.to_string_lossy().to_string()).unwrap_or_default());
        if play {
            if let Some(first) = tracks.first().cloned() {
                self.play_path(&first);
            }
        } else {
            self.status = format!("Added {} song{} to your library{}",
                tracks.len(), if tracks.len() == 1 { "" } else { "s" },
                if skipped > 0 { format!(" ({} skipped — not audio)", skipped) } else { String::new() });
        }
        self.draw();
        fresh
    }

    /// Open the shared appkit panel: Add Music (multi-select,
    /// add only), Open File (multi-select, add + play first),
    /// Add Folder (whole folder, add only).
    fn open_add_panel(&mut self, play: bool, folder: bool) {
        let home = markhor_core::home_dir();
        let start = ["Music", "Downloads"].iter()
            .map(|d| home.join(d)).find(|d| d.is_dir())
            .unwrap_or(home);
        let title = if folder { "Add Folder to Library" }
            else if play { "Open Audio File" } else { "Add Music to Library" };
        let mut spec = markhor_appkit::PanelSpec::open_file(title, start);
        if folder {
            spec.kind = markhor_appkit::PanelKind::OpenFolder;
            spec.choose_label = "Add Folder".into();
            spec.filter_label = "Folders of audio files".into();
        } else {
            spec.extensions = EXTS.iter().map(|e| e.to_string()).collect();
            spec.filter_label = "Audio files".into();
            spec.choose_label = if play { "Open".into() } else { "Add to Library".into() };
            spec.multiple = true;
        }
        self.panel = Some(markhor_appkit::OpenPanel::new(spec));
        self.panel_play = play;
        println!("MUSIC_PANEL_OPEN play={} folder={}", play, folder);
        self.draw();
    }

    fn panel_outcome(&mut self, outcome: Option<markhor_appkit::PanelOutcome>) {
        match outcome {
            None => { self.draw(); }
            Some(markhor_appkit::PanelOutcome::Cancelled) => {
                self.panel = None;
                println!("MUSIC_PANEL_CANCEL");
                self.draw();
            }
            Some(markhor_appkit::PanelOutcome::Chosen(first)) => {
                let paths = self.panel.as_ref()
                    .map(|p| p.chosen_paths(&first))
                    .unwrap_or_else(|| vec![first]);
                let play = self.panel_play;
                self.panel = None;
                let paths: Vec<PathBuf> = paths.iter()
                    .filter_map(|p| normalise_path(&p.to_string_lossy()))
                    .collect();
                self.add_tracks(&paths, play, if play { "open-panel" } else { "add-panel" });
            }
        }
    }

    /// XDND drop target: dropping audio files/folders from
    /// Files (or any XDND source) adds them and plays the
    /// first. Always reports Copy — the source keeps its
    /// files; we only reference them in the library.
    fn handle_xdnd(&mut self, event: &Event) -> bool {
        use markhor_appkit::xdnd::{self, Action as XAction};
        let atoms = self.xdnd;
        match event {
            Event::ClientMessage(e) if e.type_ == atoms.enter => {
                let data = e.data.as_data32();
                let version = match data[1] >> 24 { 0 => 1, v => v.min(xdnd::XDND_VERSION) };
                let types = xdnd::enter_types(&self.conn, &atoms, data[0], &data);
                println!("MUSIC_XDND_ENTER source={:#x} version={} supported={}",
                    data[0], version, atoms.choose_type(&types).is_some());
                self.drop_hover = Some((data[0], version, types));
                true
            }
            Event::ClientMessage(e) if e.type_ == atoms.position => {
                let data = e.data.as_data32();
                let accept = self.drop_hover.as_ref()
                    .filter(|(src, _, _)| *src == data[0])
                    .map(|(_, _, types)| atoms.choose_type(types).is_some())
                    .unwrap_or(false);
                xdnd::send_status(&self.conn, &atoms, self.win, data[0], accept, XAction::Copy);
                if accept && self.status != "Drop audio files to add them to your library" {
                    self.status = "Drop audio files to add them to your library".into();
                    self.draw();
                }
                true
            }
            Event::ClientMessage(e) if e.type_ == atoms.leave => {
                if self.drop_hover.as_ref().map(|(src, _, _)| *src == e.data.as_data32()[0]).unwrap_or(false) {
                    self.drop_hover = None;
                    println!("MUSIC_XDND_LEAVE");
                }
                true
            }
            Event::ClientMessage(e) if e.type_ == atoms.drop => {
                let data = e.data.as_data32();
                let hover = if self.drop_hover.as_ref().map(|(src, _, _)| *src == data[0]).unwrap_or(false) {
                    self.drop_hover.take()
                } else { None };
                match hover {
                    Some((source, version, types)) if atoms.choose_type(&types).is_some() => {
                        let chosen = atoms.choose_type(&types).unwrap();
                        println!("MUSIC_XDND_DROP source={:#x} type={}", source, atoms.type_name(chosen));
                        self.drop_pending = Some((source, version, chosen));
                        let _ = self.conn.convert_selection(
                            self.win, atoms.selection, chosen, atoms.selection, data[2]);
                        let _ = self.conn.flush();
                    }
                    other => {
                        let version = other.map(|(_, v, _)| v).unwrap_or(xdnd::XDND_VERSION);
                        xdnd::send_finished(&self.conn, &atoms, self.win, data[0], version, false, XAction::Copy);
                        println!("MUSIC_XDND_FINISHED success=false items=0 rejected=1");
                        self.status = "That drop had no audio files".into();
                        self.draw();
                    }
                }
                true
            }
            Event::SelectionNotify(e) if e.selection == atoms.selection && e.requestor == self.win => {
                let Some((source, version, chosen)) = self.drop_pending else { return true };
                if e.property == 0 {
                    self.drop_pending = None;
                    xdnd::send_finished(&self.conn, &atoms, self.win, source, version, false, XAction::Copy);
                    println!("MUSIC_XDND_FINISHED success=false items=0 refused=1");
                    self.status = "Drop failed — the source refused the data".into();
                    self.draw();
                    return true;
                }
                let reply = self.conn
                    .get_property(false, self.win, e.property, AtomEnum::ANY, 0, 4_000_000)
                    .ok().and_then(|c| c.reply().ok());
                let Some(reply) = reply else {
                    self.drop_pending = None;
                    xdnd::send_finished(&self.conn, &atoms, self.win, source, version, false, XAction::Copy);
                    println!("MUSIC_XDND_FINISHED success=false items=0 unreadable=1");
                    self.draw();
                    return true;
                };
                if reply.type_ == atoms.incr {
                    self.drop_incr = Some(xdnd::IncrReceiver::new());
                    let _ = self.conn.delete_property(self.win, e.property);
                    let _ = self.conn.flush();
                    return true;
                }
                let _ = self.conn.delete_property(self.win, e.property);
                let _ = self.conn.flush();
                self.drop_pending = None;
                let text = String::from_utf8_lossy(&reply.value).to_string();
                self.finish_drop(source, version, chosen, &text);
                true
            }
            Event::PropertyNotify(e) if e.window == self.win
                && e.state == Property::NEW_VALUE
                && self.drop_incr.is_some()
                && e.atom == atoms.selection => {
                let reply = self.conn
                    .get_property(true, self.win, e.atom, AtomEnum::ANY, 0, 4_000_000)
                    .ok().and_then(|c| c.reply().ok());
                let _ = self.conn.flush();
                let chunk = reply.map(|r| r.value).unwrap_or_default();
                let result = self.drop_incr.as_mut().map(|r| r.push(&chunk));
                if let Some(Ok(Some(bytes))) = result {
                    self.drop_incr = None;
                    if let Some((source, version, chosen)) = self.drop_pending.take() {
                        let text = String::from_utf8_lossy(&bytes).to_string();
                        self.finish_drop(source, version, chosen, &text);
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn finish_drop(&mut self, source: u32, version: u32, chosen: u32, text: &str) {
        use markhor_appkit::xdnd::{self, Action as XAction};
        let atoms = self.xdnd;
        let paths = if chosen == atoms.gnome_copied_files {
            xdnd::parse_gnome(text).map(|(_, ps)| ps).unwrap_or_default()
        } else {
            xdnd::parse_uri_list(text)
        };
        let paths: Vec<PathBuf> = paths.iter()
            .filter_map(|p| normalise_path(&p.to_string_lossy()))
            .collect();
        let (tracks, _) = expand_audio_inputs(&paths);
        let success = !tracks.is_empty();
        if success {
            self.add_tracks(&paths, true, "drop");
        } else {
            self.status = "That drop had no audio files".into();
            self.draw();
        }
        xdnd::send_finished(&self.conn, &atoms, self.win, source, version, success, XAction::Copy);
        println!("MUSIC_XDND_FINISHED success={} action=copy items={}", success, tracks.len());
    }

    fn delete_from_library(&mut self, path: &PathBuf) {
        if !self.hidden.contains(path) {
            self.hidden.push(path.clone());
        }
        self.added.retain(|t| t != path);
        for pl in &mut self.playlists {
            pl.tracks.retain(|t| t != path);
        }
        self.up_next.retain(|t| t != path);
        self.save();
        println!("MUSIC_DELETE_FROM_LIBRARY path={}", path.to_string_lossy());
        self.status = "Deleted from library (file kept on disk)".into();
    }

    // ---- Item I1/I3: track context menu ----

    fn open_track_menu(&mut self, path: PathBuf, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        self.menu_track = Some(path);
        self.menu_playlist = None;
        let mut items = vec![
            MenuItem::new("Play", "ctx:play"),
            MenuItem::new("Play Next", "ctx:play-next"),
            MenuItem::new("Add to Queue", "ctx:queue"),
        ];
        if self.playlists.is_empty() {
            items.push(MenuItem::disabled("Add to Playlist", "ctx:none"));
        } else {
            let subs: Vec<MenuItem> = self
                .playlists
                .iter()
                .enumerate()
                .map(|(i, p)| MenuItem::new(&p.name, &format!("ctx:add:{}", i)))
                .collect();
            items.push(MenuItem::submenu("Add to Playlist", subs));
        }
        items.push(MenuItem::new("Show in Files", "ctx:show-files"));
        items.push(MenuItem::separator());
        items.push(MenuItem::new("Delete from Library", "ctx:delete-library"));
        self.menu.open(&self.conn, x, y, items);
        println!("MUSIC_MENU");
    }

    fn music_menu_action(&mut self, action: &str) {
        if action.starts_with("plctx:") {
            self.playlist_menu_action(action);
            return;
        }
        let Some(path) = self.menu_track.clone() else { return };
        match action {
            "ctx:play" => self.play_path(&path),
            "ctx:play-next" => {
                self.up_next.insert(0, path.clone());
                self.reveal_queue(true);
                self.save();
                println!("MUSIC_PLAY_NEXT path={}", path.to_string_lossy());
                self.status = "Queued to play next".into();
            }
            "ctx:queue" => {
                self.up_next.push(path.clone());
                self.reveal_queue(false);
                self.save();
                println!("MUSIC_QUEUE_ADD path={} queue={}", path.to_string_lossy(), self.up_next.len());
                self.status = format!("Added to queue ({} up next)", self.up_next.len());
            }
            "ctx:delete-library" => self.delete_from_library(&path),
            "ctx:show-files" => {
                if let Some(parent) = path.parent() {
                    let sibling = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|d| d.join("markhor-files"))).filter(|p| p.exists());
                    let program = sibling.unwrap_or_else(|| PathBuf::from("markhor-files"));
                    let ok = markhor_core::apps::launch(&[program.to_string_lossy().to_string(), parent.to_string_lossy().to_string()]);
                    println!("MUSIC_SHOW_FILES dir={} ok={}", parent.to_string_lossy(), ok);
                    if !ok { self.status = "Could not open Files".into(); }
                }
            }
            _ => {
                if let Some(i) = action.strip_prefix("ctx:add:") {
                    if let Ok(i) = i.parse::<usize>() {
                        if let Some(pl) = self.playlists.get_mut(i) {
                            if !pl.tracks.contains(&path) {
                                pl.tracks.push(path.clone());
                            }
                            self.save();
                            println!("MUSIC_ADD_TO_PLAYLIST path={}", path.to_string_lossy());
                            self.status = "Added to playlist".into();
                        }
                    }
                }
            }
        }
        self.draw();
    }

    fn open_playlist_menu(&mut self, i: usize, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        self.menu_playlist = Some(i);
        self.menu_track = None;
        self.menu.open(
            &self.conn,
            x,
            y,
            vec![
                MenuItem::new("Play Playlist", "plctx:play"),
                MenuItem::new("Rename Playlist", "plctx:rename"),
                MenuItem::separator(),
                MenuItem::new("Delete Playlist", "plctx:delete"),
            ],
        );
        println!("MUSIC_PLAYLIST_MENU idx={}", i);
    }

    fn playlist_menu_action(&mut self, action: &str) {
        let Some(i) = self.menu_playlist else { return };
        match action {
            "plctx:play" => {
                self.view = Some(i);
                if let Some(first) = self.view_tracks().first().cloned() {
                    self.play_path(&first);
                }
            }
            "plctx:rename" => {
                // Prefill the name field; Rename Playlist applies it.
                if let Some(pl) = self.playlists.get(i) {
                    self.f_new = pl.name.clone();
                    self.f_new_c = self.f_new.len();
                }
                self.view = Some(i);
                self.pl_modal = Some(true);
                self.focus = 1;
            }
            "plctx:delete" => {
                if i < self.playlists.len() {
                    let gone = self.playlists.remove(i);
                    if self.view == Some(i) {
                        self.view = None;
                    }
                    self.save();
                    println!("MUSIC_PLAYLIST_DELETED name={}", gone.name);
                    self.status = "Playlist deleted".into();
                }
            }
            _ => {}
        }
        self.draw();
    }

    fn play_path(&mut self, path: &PathBuf) {
        self.selected = Some(path.clone());
        self.shuffle_played.insert(path.clone());
        // S13-156: never hand ffplay a file with no audio
        // stream and then auto-advance in silence -- stop,
        // name the problem, and stay on the track.
        let playable = self.tags_for_sync(path).playable;
        if let Some(reason) = unplayable_reason(path, playable) {
            self.player.stop();
            self.player.current = None;
            self.status = reason.clone();
            println!("MUSIC_UNPLAYABLE path={} reason={}", path.to_string_lossy(), reason);
            return;
        }
        let started = self.player.play(path, 0.0);
        self.status = if started {
            format!("Playing {}", path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
        } else if self.player.backend {
            "Could not start ffplay \u{2014} playback unavailable".into()
        } else {
            "No player backend: install ffmpeg (ffplay) to play audio".into()
        };
    }

    /// v0.0.61: apply an EQ curve everywhere: persist it, hand
    /// the filter to the player (every launch path — play,
    /// next/prev, seek, volume restart, repeat — goes through
    /// Player::play), and restart in place at the current
    /// position when something is playing, like volume does.
    fn set_eq(&mut self, preset: &str, gains: [f64; 10]) {
        self.eq_preset = preset.to_string();
        self.eq_gains = std::array::from_fn(|i| eq_clamp(gains[i]));
        self.player.eq_filter = eq_filter(&self.eq_gains);
        self.save();
        println!("MUSIC_EQ preset={:?} filter={}", self.eq_preset,
            self.player.eq_filter.as_deref().unwrap_or("none"));
        self.status = format!("Equaliser: {}", self.eq_preset);
        if let Some(cur) = self.player.current.clone() {
            let pos = self.player.state.lock().unwrap().0;
            let was_paused = self.player.paused;
            if self.player.play(&cur, pos) {
                if was_paused {
                    self.player.toggle_pause();
                }
            } else {
                self.status = "Playback stopped \u{2014} could not restart ffplay".into();
            }
        }
    }

    /// v0.0.68: rows in the main list right now — album/
    /// artist groups in group browse, tracks otherwise.
    fn list_total(&mut self) -> usize {
        if self.view.is_none() && self.browse != 0 && self.group.is_none() {
            self.groups().len()
        } else {
            self.view_tracks().len()
        }
    }

    /// v0.0.68: is the list scrollbar shown right now
    /// (scrollbar_visibility token)? An invisible thumb is
    /// not a hidden grab target; dragging keeps it shown
    /// under when-scrolling.
    fn scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.sb_drag.is_some() || self.sub_sb_drag.is_some() || self.queue_sb_drag.is_some()
                    || self.last_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.68 list scrollbar press: a press on the thumb
    /// starts a drag (grab offset preserved, no jump); a
    /// press on the track pages/jumps per the
    /// scrollbar_click token. Returns true when the press
    /// landed on the scrollbar, checked before the row hits
    /// so the gutter strip cannot be stolen. Never while
    /// the EQ panel covers the list.
    fn scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.eq_open {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.scrollbar_shown(&m) {
            return false;
        }
        let total = self.list_total();
        let off = self.scroll.max(0) as usize;
        let Some(sb) = list_scrollbar(self.w, self.h, self.layout.bar_h, total, off, &self.theme.metrics) else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs || x >= self.w
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("MUSIC_SB_DRAG_BEGIN offset={} max={} grab={}",
                off.min(sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = list_sb_click_offset(y, sb.track_y, sb.track_h,
                off.min(sb.max_off), sb.max_off, sb.visible,
                m.scrollbar_click == "position");
            self.scroll = next as i32;
            println!("MUSIC_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.69 sidebar scrollbar press: same contract as
    /// the main list — thumb press drags (grab offset
    /// preserved), track click pages/jumps per
    /// scrollbar_click, only while shown, checked before
    /// the sidebar row hits.
    fn sidebar_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let m = self.theme.metrics.clone();
        if !self.scrollbar_shown(&m) {
            return false;
        }
        let sw = sidebar_w(&m).min(self.w);
        let off = self.scroll_sub.max(0) as usize;
        let visible = sidebar_layout(self.h, self.layout.sidebar_extra, self.playlists.len(), self.up_next.len(), &self.theme.metrics).pl_visible;
        let Some(sb) = sidebar_scrollbar_rows(sw, self.h, self.playlists.len(), off, visible, &self.theme.metrics) else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs || x >= sw
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.sub_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("MUSIC_SB_SUB_DRAG_BEGIN offset={} max={} grab={}",
                off.min(sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = list_sb_click_offset(y, sb.track_y, sb.track_h,
                off.min(sb.max_off), sb.max_off, sb.visible,
                m.scrollbar_click == "position");
            self.scroll_sub = next as i32;
            println!("MUSIC_SB_SUB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.108 Up Next scrollbar press: same contract
    /// as the playlist list — thumb press drags (grab
    /// offset preserved), track click pages/jumps per
    /// scrollbar_click, only while shown, checked
    /// before the other hits.
    fn queue_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let m = self.theme.metrics.clone();
        if !self.scrollbar_shown(&m) {
            return false;
        }
        let sw = sidebar_w(&m).min(self.w);
        let Some(sb) = queue_scrollbar(sw, self.queue_list_y, self.queue_view_h, self.up_next.len(), self.scroll_queue, &self.theme.metrics) else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs || x >= sw
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.queue_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("MUSIC_QUEUE_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.scroll_queue.clamp(0, sb.max_off as i32), sb.max_off, y - sb.thumb_y);
        } else {
            let next = list_sb_click_offset(y, sb.track_y, sb.track_h,
                self.scroll_queue.clamp(0, sb.max_off as i32) as usize, sb.max_off, sb.visible,
                m.scrollbar_click == "position");
            self.scroll_queue = next as i32;
            println!("MUSIC_QUEUE_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.108: adding to the queue reveals the new
    /// tail; Play Next reveals the front.
    fn reveal_queue(&mut self, front: bool) {
        let layout = sidebar_layout(self.h, self.layout.sidebar_extra, self.playlists.len(), self.up_next.len(), &self.theme.metrics);
        let max = queue_max(self.up_next.len(), layout.queue_view_h, &self.theme.metrics);
        self.scroll_queue = if front { 0 } else { max };
        self.last_scroll = std::time::Instant::now();
        println!("MUSIC_QUEUE_SCROLL offset={} max={} items={}",
            self.scroll_queue, max, self.up_next.len());
    }

    /// EQ panel geometry (shared by paint + slider clicks):
    /// (x, y, w, h) of the card, and the slider track top.
    /// v0.0.147: measure the canonical labels and
    /// derive the layout (sized buttons, second
    /// player-bar row when the Shuffle row cannot
    /// fit beside elapsed + volume, EQ preset grid
    /// wrap + panel height). Called at the start
    /// of draw() so scene bounds, painting and
    /// hit-tests all share one geometry.
    fn compute_layout(&self, m: &markhor_theme::Metrics) -> MusicLayout {
        let surf = cairo::ImageSurface::create(cairo::Format::ARgb32, 1, 1)
            .expect("scratch surface");
        let ctx = cairo::Context::new(&surf).expect("scratch context");
        let measure = |size: f64, text: &str| {
            markhor_render::text_size(&ctx, &m.font_family, size,
                markhor_render::Weight::Normal, text).0.round() as i32
        };
        let px = sidebar_w(&m) + m.spacing_xl;
        let pw = (self.w - px - m.spacing_xl).max(0);
        let lines = music_lines_geometry(self.w, sidebar_w(&m),
            m.spacing_xl, m.spacing_lg, m.spacing_sm,
            m.volume_slider_width,
            measure(m.small_font_size, "59:59 / 59:59"),
            measure(m.small_font_size, "Volume 100%"), m);
        let shuffle_label_w = measure(m.font_size, "Shuffle");
        let repeat_label_w = measure(m.font_size, "Repeat: One");
        let eq_label_w = measure(m.font_size, "EQ");
        let avail_one_row = lines.vol_x - m.spacing_sm
            - (px + lines.shuffle_off);
        let buttons = music_buttons_geometry(avail_one_row, pw,
            m.spacing_sm, m.row_padding_x,
            shuffle_label_w, repeat_label_w, eq_label_w);
        let sidebar_status_h = markhor_render::wrapped_text_height(&ctx,
            (sidebar_w(&m) - 24).max(0) as f64,
            &m.font_family, m.small_font_size,
            markhor_render::Weight::Normal,
            "Equaliser: Treble Booster", 2).0.ceil() as i32;
        let preset_label_w = EQ_PRESETS.iter()
            .map(|(name, _)| measure(m.font_size, name))
            .max().unwrap_or(0);
        let (eq_bw, eq_per_row, eq_rows) = eq_preset_geometry(pw,
            m.music_eq_preset_button_width, preset_label_w,
            m.row_padding_x, m.spacing_md, m.spacing_sm,
            EQ_PRESETS.len() as i32);
        let player_extra = if lines.transport_row {
            m.button_height + m.spacing_sm
        } else { 0 };
        MusicLayout {
            bar_h: 112 + (m.font_size-11.0).max(0.0) as i32 * 3 + player_extra + if buttons.two_row {
                m.button_height + 2 * m.spacing_sm
            } else { 0 },
            shuffle_w: buttons.shuffle_w,
            repeat_w: buttons.repeat_w,
            eq_w: buttons.eq_w,
            row_w: buttons.row_w,
            two_row: buttons.two_row,
            transport_row: lines.transport_row,
            player_extra,
            eq_bw, eq_per_row, eq_rows,
            eq_panel_h: eq_panel_height(m.music_eq_panel_height,
                eq_rows, m.heading_font_size as i32,
                m.small_font_size as i32, m.spacing_md,
                m.spacing_sm, m.spacing_xs, m.button_height,
                m.music_eq_slider_height),
            shuffle_label_w, repeat_label_w, eq_label_w,
            preset_label_w,
            // R9: while a scan runs, reserve its progress
            // row + Cancel button above the playlist form
            // (they painted over the form/status before).
            sidebar_extra: sidebar_form_extra(sidebar_status_h, m.spacing_sm)
                + if self.scan_job.is_some() { 56 } else { 0 },
            sidebar_status_h,
        }
    }

    fn eq_panel(&self, m: &markhor_theme::Metrics) -> (i32, i32, i32, i32) {
        let px = sidebar_w(&m) + m.spacing_xl;
        let pw = (self.w - px - m.spacing_xl).max(0);
        let ph = self.layout.eq_panel_h;
        (px, (self.h - self.layout.bar_h - m.spacing_sm - ph).max(0), pw, ph)
    }

    fn eq_slider_top(&self, m: &markhor_theme::Metrics) -> i32 {
        let (_, py, _, _) = self.eq_panel(m);
        let rows = self.layout.eq_rows;
        py + m.spacing_md + m.heading_font_size as i32 + m.spacing_sm
            + rows * (m.button_height + m.spacing_sm) + m.spacing_md
            + m.small_font_size as i32 + m.spacing_xs
    }

    /// v0.0.62 EQ slider drag: press starts a drag and
    /// previews the gain, motion updates the preview live
    /// (Custom curve, knob follows the pointer), release
    /// commits exactly once via set_eq — persist + restart
    /// in place preserving position/paused, like the old
    /// click. A plain click is a zero-length drag and keeps
    /// the v0.0.61 behaviour. Playback is never restarted
    /// per motion event.
    fn eq_drag_to(&mut self, band: usize, y: i32) {
        let m = self.theme.metrics.clone();
        let top = self.eq_slider_top(&m);
        if let Some(gains) = eq_drag_gains(&self.eq_gains, band, y, top, m.music_eq_slider_height) {
            self.eq_gains = gains;
            self.eq_preset = "Custom".into();
            self.status = format!("Equaliser: Custom ({} {:+.1} dB)", EQ_BAND_LABELS[band], gains[band]);
            println!("MUSIC_EQ_DRAG band={} label={} gain={:+.1}", band, EQ_BAND_LABELS[band], gains[band]);
            self.draw();
        }
    }

    fn eq_drag_begin(&mut self, band: usize, y: i32) {
        if band >= 10 {
            return;
        }
        self.eq_drag = Some(band);
        self.eq_drag_to(band, y);
    }

    fn eq_drag_end(&mut self, y: i32) {
        if let Some(band) = self.eq_drag.take() {
            self.eq_drag_to(band, y);
            println!("MUSIC_EQ_DRAG_END band={} label={} gain={:+.1}", band, EQ_BAND_LABELS[band], self.eq_gains[band]);
            let gains = self.eq_gains;
            self.set_eq("Custom", gains);
            self.draw();
        }
    }

    /// v0.0.62 seek drag geometry (shared press/motion/
    /// release): progress track x/width from tokens.
    fn seek_frac(&self, x: i32) -> f64 {
        let m = &self.theme.metrics;
        let px = sidebar_w(&m) + m.spacing_xl;
        let pw = self.w - px - m.spacing_xl;
        seek_frac_at_x(x, px, pw)
    }

    /// v0.0.64 volume slider geometry (shared press/motion/
    /// release; v0.0.146 the slider x is the painted
    /// one, derived from the measured Volume label,
    /// Podcasts vol_slider_x pattern).
    fn volume_at(&self, x: i32) -> i32 {
        markhor_appkit::volume_at_x(x, self.vol_slider_x, self.vol_slider_w)
    }

    /// Commit a volume exactly once (release of a drag, a
    /// plain click, or menu +/-): persist + restart in place
    /// preserving position/paused (ffplay takes -volume only
    /// at start).
    fn set_volume(&mut self, v: i32) {
        self.player.volume = v.clamp(0, 100);
        self.save();
        println!("MUSIC_VOLUME volume={} paused={}", self.player.volume, self.player.paused);
        self.status = format!("Volume {}%", self.player.volume);
        if let Some(cur) = self.player.current.clone() {
            let pos = self.player.state.lock().unwrap().0;
            let was_paused = self.player.paused;
            if self.player.play(&cur, pos) {
                if was_paused {
                    self.player.toggle_pause();
                }
            } else {
                self.status = "Playback stopped \u{2014} could not restart ffplay".into();
            }
        }
        self.draw();
    }

    fn step(&mut self, delta: i32) {
        self.step_inner(delta, false);
    }

    fn step_inner(&mut self, delta: i32, auto: bool) {
        // The Up Next queue wins over list order.
        if delta == 1 && !self.up_next.is_empty() {
            let next = self.up_next.remove(0);
            self.save();
            println!("MUSIC_PLAY_NEXT_CONSUMED path={}", next.to_string_lossy());
            self.play_path(&next);
            return;
        }
        let tracks = self.view_tracks();
        if tracks.is_empty() {
            return;
        }
        if self.shuffle && delta == 1 && tracks.len() > 1 {
            // R126: was a fresh random pick every advance,
            // so shuffle+Repeat Off never ended and tracks
            // repeated while others never played. Pick from
            // the unplayed remainder; an exhausted cycle
            // stops on auto-advance with Repeat Off (same
            // clean end state as sequential), and wraps on
            // Repeat All or a manual Next.
            let mut cands = shuffle_candidates(&tracks, &self.shuffle_played);
            if cands.is_empty() {
                if auto && self.repeat != 1 {
                    self.player.current = None;
                    self.player.paused = false;
                    *self.player.state.lock().unwrap() = (0.0, 0.0);
                    self.shuffle_played.clear();
                    self.status = "Finished \u{2014} press play to replay".into();
                    println!("MUSIC_FINISHED shuffle_cycle_done=1");
                    return;
                }
                self.shuffle_played.clear();
                if let Some(c) = &self.player.current {
                    self.shuffle_played.insert(c.clone());
                }
                cands = shuffle_candidates(&tracks, &self.shuffle_played);
            }
            let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as usize).unwrap_or(0);
            let p = cands[seed % cands.len()].clone();
            println!("MUSIC_SHUFFLE_NEXT path={} remaining={}", p.to_string_lossy(), cands.len());
            self.play_path(&p);
            return;
        }
        let cur = self
            .player
            .current
            .as_ref()
            .and_then(|c| tracks.iter().position(|t| t == c))
            .unwrap_or(0);
        let raw = cur as i32 + delta;
        if auto && raw >= tracks.len() as i32 && self.repeat != 1 {
            // R53 end-state reset (owner: end-of-song play
            // button stuck, can't interact): current was
            // restored for the advance decision and never
            // cleared, so the bar showed pause forever and
            // toggle_pause had no child to signal. Clear to
            // a clean stopped state; play replays selection.
            self.player.current = None;
            self.player.paused = false;
            *self.player.state.lock().unwrap() = (0.0, 0.0);
            self.status = "Finished \u{2014} press play to replay".into();
            println!("MUSIC_FINISHED");
            return;
        }
        let next = raw.rem_euclid(tracks.len() as i32) as usize;
        let p = tracks[next].clone();
        self.play_path(&p);
    }

    /// v0.0.46: retained-scene draw. Nodes: backdrop /
    /// sidebar (library, playlists, up next, playlist form,
    /// status) / content (heading, search, group/track
    /// list) / player bar. Search typing repaints the
    /// content only; playlist-name typing the sidebar only;
    /// selecting a track the content (+sidebar when the
    /// add-to-playlist "+" appears); playback progress the
    /// player bar only; an unchanged frame paints/presents
    /// 0. Library scan, tags, ffplay playback and the store
    /// are untouched.
    fn draw(&mut self) {
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        // v0.0.147: derived layout first, so the
        // scene bounds below already carry the
        // grown player bar at large text.
        self.layout = self.compute_layout(&m);
        // R9: no whole-library tag probe here (it froze
        // first paint after a scan for seconds). tags_for
        // queues misses on the background worker; the
        // fingerprint below hashes cached tags only, so a
        // landed batch repaints exactly once.
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let gen = self.theme.generation;
        let sw = sidebar_w(&m).min(w);
        // v0.0.69: sidebar offset clamped before
        // fingerprinting so deleting playlists / resizing
        // cannot strand it past the end. v0.0.108: the
        // visible count comes from the sidebar partition
        // (a present queue can shrink it), and the queue
        // offset clamps the same way.
        let layout = sidebar_layout(h, self.layout.sidebar_extra, self.playlists.len(), self.up_next.len(), &self.theme.metrics);
        let sub_max = self.playlists.len().saturating_sub(layout.pl_visible);
        self.scroll_sub = self.scroll_sub.clamp(0, sub_max as i32);
        let sub_sb_shown = sub_max > 0 && self.scrollbar_shown(&m);
        let q_max = queue_max(self.up_next.len(), layout.queue_view_h, &self.theme.metrics);
        self.scroll_queue = self.scroll_queue.clamp(0, q_max);
        let queue_sb_shown = q_max > 0 && self.scrollbar_shown(&m);
        let caret = markhor_appkit::caret_visible(&m, markhor_appkit::monotonic_ms());
        let base = |id: u64, b: Bounds, extra: &dyn Fn(&mut VersionBuilder)| -> NodeSpec {
            let mut v = VersionBuilder::new();
            v.u64(gen).str(&t.mode).u64(id);
            extra(&mut v);
            NodeSpec::new(id, b, v.finish())
        };
        let mut specs: Vec<NodeSpec> = Vec::new();
        specs.push(base(1, Bounds::new(0, 0, w, h), &|_| {}));
        {
            let b = Bounds::new(0, 0, sw, h);
            let ctl = self.ctl_fp(b);
            let playlists: Vec<String> = self.playlists.iter()
                .map(|p| format!("{}|{}", p.name, p.tracks.len())).collect();
            let up_next_hash = {
                let mut v = VersionBuilder::new();
                for p in self.up_next.clone() {
                    v.str(&p.to_string_lossy());
                    if let Some(t) = self.tags.get(&p) {
                        v.str(&t.title);
                    }
                }
                v.finish()
            };
            let side = (self.library.iter().filter(|p| !self.hidden.contains(p)).count(),
                self.view.map(|i| i as i64).unwrap_or(-1), self.browse,
                playlists.join(";"), up_next_hash,
                self.selected.is_some() && self.view.is_none(),
                self.f_new.clone(), self.f_new_c, self.focus == 1,
                format!("{}|{:?}", self.status, self.pl_modal), self.scroll_sub, sub_sb_shown,
                self.scroll_queue, queue_sb_shown,
                // R9: scan progress is painted in this
                // node; hash it or the count freezes.
                self.scan_job.as_ref().map(|(pr, _, _)| *pr.lock().unwrap()));
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).u64(side.0 as u64).i64(side.1).u64(side.2 as u64)
                    .str(&side.3).u64(side.4).bool(side.5).str(&side.6)
                    .u64(side.7 as u64).bool(side.8).bool(caret && side.8)
                    .str(&side.9).i32(side.10).bool(side.11)
                    .i32(side.12).bool(side.13)
                    .u64(side.14.map(|(f, d)| (f as u64) << 32 | d as u64).unwrap_or(0));
            }));
        }
        {
            let b = Bounds::new(sw, 0, (w - sw).max(0), (h - self.layout.bar_h).max(0));
            let ctl = self.ctl_fp(b);
            // R9: hash paths + cached tags directly; the
            // old format!-per-track + join built one giant
            // String per frame for a large library.
            let view_tracks = self.view_tracks();
            let tracks_hash = {
                let mut v = VersionBuilder::new();
                for p in &view_tracks {
                    v.str(&p.to_string_lossy());
                    match self.tags.get(p) {
                        Some(t) => { v.str(&t.title).str(&t.artist).str(&t.album).bool(t.playable); }
                        None => { v.str(""); }
                    }
                }
                v.finish()
            };
            let tracks_len = view_tracks.len();
            let groups: Vec<(String, usize)> = if self.view.is_none() && self.browse != 0 && self.group.is_none() {
                self.groups()
            } else {
                Vec::new()
            };
            let groups_hash = {
                let mut v = VersionBuilder::new();
                for (n, c) in &groups {
                    v.str(n).u64(*c as u64);
                }
                v.finish()
            };
            // v0.0.68: the wheel/drag offset can never pass
            // the end of the list (a search or resize that
            // shrinks it clamps here, before fingerprinting).
            let list_total = if self.view.is_none() && self.browse != 0 && self.group.is_none() {
                groups.len()
            } else {
                tracks_len
            };
            let max_off = list_total.saturating_sub(list_visible_rows(h, self.layout.bar_h, &self.theme.metrics));
            if self.scroll > max_off as i32 {
                self.scroll = max_off as i32;
            }
            if self.scroll < 0 {
                self.scroll = 0;
            }
            let sb_shown = max_off > 0 && self.scrollbar_shown(&m);
            let content = (self.view.map(|i| i as i64).unwrap_or(-1),
                self.view.and_then(|i| self.playlists.get(i)).map(|p| p.name.clone()).unwrap_or_default(),
                self.browse, self.group.clone().unwrap_or_default(),
                self.f_search.clone(), self.f_search_c, self.focus == 2,
                self.scroll, tracks_hash, groups_hash,
                self.selected.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                self.player.current.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                self.eq_open, self.eq_preset.clone(),
                self.eq_gains.iter().map(|g| format!("{:.1}", g)).collect::<Vec<_>>().join(","),
                sb_shown);
            specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).i64(content.0).str(&content.1).u64(content.2 as u64)
                    .str(&content.3).str(&content.4).u64(content.5 as u64)
                    .bool(content.6).bool(caret && content.6).i32(content.7)
                    .u64(content.8).u64(content.9).str(&content.10)
                    .str(&content.11).bool(content.12).str(&content.13)
                    .str(&content.14).bool(content.15);
            }));
        }
        {
            let b = Bounds::new(sw, (h - self.layout.bar_h).max(0), (w - sw).max(0), self.layout.bar_h.min(h));
            let ctl = self.ctl_fp(b);
            let (pos, dur) = *self.player.state.lock().unwrap();
            let (title, sub) = match self.player.current.clone() {
                Some(p) => self.display_for(&p),
                None => ("Nothing playing".to_string(), String::new()),
            };
            let frac = if dur > 0.0 { (pos / dur).clamp(0.0, 1.0) } else { 0.0 };
            let px = sw + m.spacing_xl;
            let pw = (w - px - m.spacing_xl).max(0);
            let bar = (title, sub, self.player.backend, self.player.paused,
                self.player.current.is_some(), fmt_clock(pos), fmt_clock(dur),
                (pw as f64 * frac) as i32, self.shuffle, self.repeat,
                self.seek_drag.map(|f| (f * 1000.0) as i32).unwrap_or(-1),
                self.vol_drag.unwrap_or(self.player.volume), self.up_next.len(),
                self.eq_open, self.eq_preset.clone(),
                self.layout.bar_h, self.layout.shuffle_w,
                self.layout.repeat_w, self.layout.eq_w,
                self.layout.eq_bw, self.layout.eq_rows,
                self.layout.eq_panel_h,
                self.layout.transport_row);
            specs.push(base(4, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&bar.0).str(&bar.1).bool(bar.2).bool(bar.3)
                    .bool(bar.4).str(&bar.5).str(&bar.6).i32(bar.7)
                    .bool(bar.8).u64(bar.9 as u64).i32(bar.10)
                    .i32(bar.11).u64(bar.12 as u64).bool(bar.13).str(&bar.14)
                    .i32(bar.15).i32(bar.16).i32(bar.17).i32(bar.18)
                    .i32(bar.19).i32(bar.20).i32(bar.21)
                    .bool(bar.22);
            }));
        }
        if let Some(panel) = &self.panel {
            let sig = panel.log_line(w, h, &m);
            specs.push(base(9, Bounds::new(0, 0, w, h), &move |v: &mut VersionBuilder| {
                v.str(&sig);
            }));
        }
        self.hits_painted = false;
        let bounds: std::collections::HashMap<u64, Bounds> =
            specs.iter().map(|s| (s.id, s.bounds)).collect();
        let mut scene = std::mem::take(&mut self.scene);
        // Present via changed-block diff (v0.0.38 pattern):
        // adjacent node damage would otherwise merge into
        // one bounding present.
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
        if id == 9 {
            if let Some(panel) = &mut self.panel {
                let (w, h) = (self.w, self.h);
                panel.paint(ctx, w, h, m, t);
            }
            return;
        }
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

    /// v0.0.46 scene: fingerprint of the keyboard-focus
    /// ring for hit regions from the previous frame
    /// intersecting `b`, so a focus change repaints only
    /// the node(s) containing that control. Hover/pressed
    /// are not hashed: this app's controls are the plain
    /// appkit button/field, which render no hover or
    /// pressed state (measured: hashing them repainted
    /// nodes whose pixels never change).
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

    /// v0.0.186: paint a pane-bounded empty state
    /// (music_empty_geom) and log its geometry.
    #[allow(clippy::too_many_arguments)]
    fn draw_empty(&mut self, ctx: &cairo::Context, kind: &str,
                  px: i32, pw: i32, top: i32, bottom: i32,
                  heading_max_w: i32, search_w: i32,
                  m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        // Centre the whole block (icon..hint..CTA) in the
        // space between header and player bar. The old
        // fixed cy=h/2-60 with the CTA at cy+132 painted
        // the buttons over the hint and the player bar at
        // font_size 20 (round-6 capture).
        let block = 36.0 + markhor_appkit::empty_state_below(m, true)
            + m.spacing_md as f64 + m.button_height as f64;
        let cy = (top as f64 + ((bottom - top) as f64 - block) / 2.0
            + 36.0).max(top as f64 + 36.0);
        let g = music_empty_geom(px, pw, m);
        let log = format!(
            "kind={} px={} pw={} cx={} w={} heading_max_w={} search_w={}",
            kind, px, pw, g.cx, g.w, heading_max_w, search_w);
        if log != self.empty_log {
            println!("MUSIC_EMPTY {}", log);
            self.empty_log = log;
        }
        let hint_bottom = markhor_appkit::empty_state_w(ctx, &mut self.icons,
            "gnome-music", "No Songs",
            "Add music from anywhere on this computer, open a file, or drop audio files onto this window.",
            g.cx as f64, cy, g.w as f64, m, t);
        // Empty-state call to action: the library is never a
        // dead end (owner verdict 2026-12-30 — there was no
        // way to add music at all). Two centred buttons under
        // the hint, bounded inside the pane.
        let bw = 168.min((pw - 12) / 2).max(0);
        if bw >= 96 {
            let by = hint_bottom as i32 + m.spacing_md;
            markhor_appkit::button(ctx, &mut self.hits, g.cx - bw - 6, by, bw,
                "Add Music…", true, "add:music", m, t);
            markhor_appkit::button(ctx, &mut self.hits, g.cx + 6, by, bw,
                "Open File…", false, "open:file", m, t);
        }
    }

    fn draw_body(&mut self, ctx: cairo::Context, m: markhor_theme::Metrics, t: markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        self.hits.clear();
        {
            markhor_render::set(&ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            // Sidebar.
            let sw = sidebar_w(&m);
            markhor_render::set(&ctx, t.colors.c(&t.colors.surface).with_alpha(0.65));
            ctx.rectangle(0.0, 0.0, sw as f64, h as f64);
            let _ = ctx.fill();
            // v0.0.148: bounded sidebar text (see
            // sidebar_text_geometry). Measure the
            // canonical labels so the log proves
            // the bounds for states not on screen.
            let measure = |size: f64, weight: markhor_render::Weight, text: &str| {
                markhor_render::text_size(&ctx, &m.font_family, size, weight, text)
                    .0.round() as i32
            };
            let heading_w = ["Library", "Playlists", "Up Next (99)"].iter()
                .map(|t| measure(m.small_font_size, markhor_render::Weight::Semibold, t))
                .max().unwrap_or(0);
            let browse_w = ["Songs (9999)", "Albums", "Artists"].iter()
                .map(|t| measure(m.font_size, markhor_render::Weight::Normal, t))
                .max().unwrap_or(0);
            let rename_label_w = measure(m.font_size, markhor_render::Weight::Normal, "Rename");
            let delete_label_w = measure(m.font_size, markhor_render::Weight::Normal, "Delete");
            let side = sidebar_text_geometry(sw, m.spacing_sm,
                m.selection_padding_x, rename_label_w, delete_label_w);
            let status_h = self.layout.sidebar_status_h;
            let extra = self.layout.sidebar_extra;
            let status_y = sidebar_status_y(h, extra, m.button_height,
                m.spacing_xs, m.spacing_sm, status_h);
            let side_log = format!(
                "font_size_x10={} w={} h={} heading_max_w={} heading_w={} browse_max_w={} browse_w={} rename_w={} rename_label_w={} delete_w={} delete_label_w={} status_y={} status_h={} form_extra={}",
                (m.font_size * 10.0).round() as i32, w, h,
                side.heading_max_w.round() as i32, heading_w,
                side.browse_max_w.round() as i32, browse_w,
                side.rename_w, rename_label_w,
                side.delete_w, delete_label_w,
                status_y, status_h, extra);
            if !self.lines_log.contains(&side_log) {
                println!("MUSIC_SIDEBAR {}", side_log);
                self.lines_log.push(side_log);
            }
            markhor_render::draw_text_box(&ctx, 16.0, 16.0, side.heading_max_w, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "Library", false);
            let mut y = 44;
            let visible_songs = self.library.iter().filter(|p| !self.hidden.contains(p)).count();
            for (browse, label) in [(0u8, format!("Songs ({})", visible_songs)), (1, "Albums".to_string()), (2, "Artists".to_string())] {
                let row_g = markhor_appkit::sidebar_row_geom(sw, y, m.sidebar_row_height, &m);
                if self.view.is_none() && self.browse == browse {
                    markhor_appkit::draw_sidebar_row_bubble(&ctx, sw, y, m.sidebar_row_height, &m, &t);
                }
                markhor_render::draw_text_box_vcenter(&ctx, row_g.label_x, y as f64, side.browse_max_w, m.sidebar_row_height as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &label, false);
                self.hits.push(row_g.bubble_x as i32, y, row_g.bubble_w as i32, m.sidebar_row_height, &format!("browse:{}", browse));
                y += m.comfortable_row_height;
            }
            y += 6;
            markhor_render::draw_text_box(&ctx, 16.0, y as f64, side.heading_max_w, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "Playlists", false);
            y += m.spacing_xl;
            // v0.0.69: only the scrolled window of playlists
            // paints (was: all of them, over the form below).
            // v0.0.108: the window size comes from the
            // sidebar partition, so a present Up Next queue
            // always keeps its own section below.
            let layout = sidebar_layout(h, self.layout.sidebar_extra, self.playlists.len(), self.up_next.len(), &self.theme.metrics);
            let sub_off = (self.scroll_sub.max(0) as usize)
                .min(self.playlists.len().saturating_sub(layout.pl_visible));
            let sub_visible = layout.pl_visible;
            for (i, p) in self.playlists.iter().enumerate().skip(sub_off).take(sub_visible) {
                let row_g = markhor_appkit::sidebar_row_geom(sw, y, m.sidebar_row_height, &m);
                if self.view == Some(i) {
                    markhor_appkit::draw_sidebar_row_bubble(&ctx, sw, y, m.sidebar_row_height, &m, &t);
                }
                markhor_render::draw_text_box_vcenter(&ctx, row_g.label_x, y as f64, pane_text_w(sw, 72) as f64, m.sidebar_row_height as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &format!("{} ({})", p.name, p.tracks.len()), false);
                self.hits.push(row_g.bubble_x as i32, y, pane_text_w(sw, 60), m.sidebar_row_height, &format!("view:pl:{}", i));
                // + adds the selected library track to this playlist.
                if self.selected.is_some() && self.view.is_none() {
                    markhor_render::draw_text_box_vcenter(&ctx, (sw - 40) as f64, y as f64, 26.0, 32.0, &m.font_family, m.font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.accent), "+", true);
                    self.hits.push(sw - 44, y, 36, 32, &format!("pladd:{}", i));
                }
                y += m.comfortable_row_height;
            }
            // v0.0.69 sidebar scrollbar thumb (shared
            // geometry with the press hit-test).
            if self.scrollbar_shown(&m) {
                if let Some(sb) = sidebar_scrollbar_rows(sw, h, self.playlists.len(), sub_off, layout.pl_visible, &self.theme.metrics) {
                    markhor_render::fill_rounded(&ctx, sb.track_x as f64, sb.thumb_y as f64, markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0, t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
                }
            }
            // v0.0.108: every queued track in a bounded
            // viewport above the fixed playlist form (was:
            // break past h - 200, and the whole section
            // skipped when playlists filled the sidebar),
            // scrolling in pixel units, clipped to the
            // viewport, gutter thumb per
            // scrollbar_visibility. Identical layout when
            // everything fits (viewport = content, no
            // thumb, section right below the playlists).
            self.queue_list_y = layout.queue_list_y;
            self.queue_view_h = layout.queue_view_h;
            self.queue_max = queue_max(self.up_next.len(), layout.queue_view_h, &self.theme.metrics);
            self.scroll_queue = self.scroll_queue.clamp(0, self.queue_max);
            if !self.up_next.is_empty() {
                markhor_render::draw_text_box(&ctx, 16.0, layout.queue_header_y as f64, side.heading_max_w, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), &format!("Up Next ({})", self.up_next.len()), false);
                let off = self.scroll_queue;
                ctx.save().unwrap();
                ctx.rectangle(0.0, layout.queue_list_y as f64, sw as f64, layout.queue_view_h.max(0) as f64);
                ctx.clip();
                for (qi, qp) in self.up_next.clone().iter().enumerate() {
                    let ry = layout.queue_list_y + qi as i32 * queue_pitch(&m) - off;
                    if ry + 28 <= layout.queue_list_y || ry >= layout.queue_list_y + layout.queue_view_h {
                        continue;
                    }
                    let (qname, _) = self.display_for(qp);
                    markhor_render::draw_text_box_vcenter(&ctx, 20.0, ry as f64, pane_text_w(sw, 38) as f64, 28.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("{}. {}", qi + 1, qname), false);
                }
                ctx.restore().unwrap();
                if self.scrollbar_shown(&m) {
                    if let Some(sb) = queue_scrollbar(sw, layout.queue_list_y, layout.queue_view_h, self.up_next.len(), off, &self.theme.metrics) {
                        markhor_render::fill_rounded(&ctx, sb.track_x as f64, sb.thumb_y as f64, markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0, t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
                    }
                }
            }
            // R89: one obvious entry point; the form
            // itself lives in the modal (drawn last).
            markhor_appkit::button_state(&ctx, &mut self.hits, 12, h - 120 - extra, pane_text_w(sw, 24), "New Playlist", false, "plmodal:new",
                markhor_appkit::ControlState::default(), &m, &t);
            // v0.0.148: sized to labels, compact insets.
            let no_playlist = markhor_appkit::ControlState {
                disabled: self.view.is_none(), ..Default::default() };
            // R76: Rename/Delete only with a playlist
            // selected (density; disabled pair read as
            // permanent form clutter).
            if self.view.is_some() {
                markhor_appkit::button_state_inset(&ctx, &mut self.hits, 12, h - 84 - extra, side.rename_w, "Rename", false, "plmodal:rename", no_playlist, &m, &t, m.selection_padding_x);
                markhor_appkit::button_state_inset(&ctx, &mut self.hits, 12 + side.rename_w + m.spacing_sm, h - 84 - extra, side.delete_w, "Delete", false, "pldelete", no_playlist, &m, &t, m.selection_padding_x);
            }
            // Track list.
            let px = sw + m.spacing_xl;
            let pw = (w - px - m.spacing_xl).max(0);
            let view_title: String = match self.view {
                Some(i) => self.playlists.get(i).map(|p| p.name.clone()).unwrap_or_default(),
                None => match (&self.group, self.browse) {
                    (Some(g), _) => g.clone(),
                    (None, 1) => "Albums".to_string(),
                    (None, 2) => "Artists".to_string(),
                    _ => "Songs".to_string(),
                },
            };
            // v0.0.186: bounded heading + toolbar
            // (header_geom; exact at default width).
            let hdr = header_geom(pw, self.group.is_some(), &m);
            let header_log = format!(
                "w={} pw={} back={} heading_max_w={} back_off={} back_w={} search_off={} search_w={}",
                w, pw, self.group.is_some() as i32,
                hdr.heading_max_w, hdr.back_off, hdr.back_w,
                hdr.search_off, hdr.search_w);
            if header_log != self.header_log {
                println!("MUSIC_HEADER {}", header_log);
                self.header_log = header_log;
            }
            // Add/Open toolbar buttons between the heading and
            // search (owner verdict 2026-12-30): always visible
            // at usable widths; the heading ellipsises first.
            // At narrow widths the File menu, Cmd+O and the
            // empty-state buttons carry the same actions.
            // R68: measured button widths — fixed 104
            // truncated both labels at font_size 17
            // ("Add Mu…/Open Fi…", large-text sweep).
            let add_w = markhor_appkit::button_width(&ctx, "Add Music…", &m).max(104);
            let open_w = markhor_appkit::button_width(&ctx, "Open File…", &m).max(104);
            let toolbar_w = markhor_appkit::toolbar_row_total(&[add_w, open_w], &m);
            let toolbar = hdr.heading_max_w >= toolbar_w + 120 && self.group.is_none();
            let heading_max = if toolbar { hdr.heading_max_w - toolbar_w - markhor_appkit::toolbar_gap(&m) } else { hdr.heading_max_w };
            markhor_appkit::heading_box(&ctx, px, 16, heading_max, &m, &t, &view_title);
            if toolbar {
                let bx = px + hdr.search_off - toolbar_w;
                let top = markhor_appkit::toolbar_top(&m);
                markhor_appkit::button(&ctx, &mut self.hits, bx, top, add_w, "Add Music…", false, "add:music", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, bx + add_w + markhor_appkit::toolbar_gap(&m), top, open_w, "Open File…", false, "open:file", &m, &t);
            }
            markhor_appkit::search_field(&ctx, &mut self.hits, px + hdr.search_off, 12, hdr.search_w, &self.f_search, self.f_search_c, self.focus == 2, "Search", "field:search", Some("field:search:clear"), &m, &t);
            if self.group.is_some() {
                markhor_appkit::button(&ctx, &mut self.hits, px + hdr.back_off, 12, hdr.back_w, "‹ All", false, "group:back", &m, &t);
            }
            let mut list_total = 0usize;
            if self.view.is_none() && self.browse != 0 && self.group.is_none() {
                // Album/artist group list.
                let groups = self.groups();
                list_total = groups.len();
                let mut gy = 62;
                if groups.is_empty() {
                    self.draw_empty(&ctx, "groups", px, pw, 62, h - self.layout.bar_h, hdr.heading_max_w, hdr.search_w, &m, &t);
                }
                for (name, count) in groups.iter().skip(self.scroll.max(0) as usize) {
                    // v0.0.31 T10: 40px artwork in a 52px row
                    // (was 24px in 34px), text inset 12 after it.
                    self.icons.draw_icon(&ctx, "gnome-music", "", (px + 2) as f64, gy as f64, 40.0);
                    markhor_render::draw_text_box_vcenter(&ctx, (px + 54) as f64, (gy - 6) as f64, pane_text_w(pw, 150) as f64, 52.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), name, false);
                    markhor_render::draw_text_box_vcenter(&ctx, (px + pw - 96) as f64, (gy - 6) as f64, 80.0, 52.0, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &markhor_core::count_noun(*count, "song", "songs"), true);
                    self.hits.push(px - 8, gy - 6, (pw + 16).max(0), 52, &format!("group:{}", name));
                    gy += list_row_pitch(&m);
                    if gy > h - self.layout.bar_h - 54 {
                        break;
                    }
                }
            }
            let tracks = if self.view.is_none() && self.browse != 0 && self.group.is_none() { Vec::new() } else { self.view_tracks() };
            if !(self.view.is_none() && self.browse != 0 && self.group.is_none()) {
                list_total = tracks.len();
            }
            let mut iy = 62;
            if tracks.is_empty() && !(self.view.is_none() && self.browse != 0 && self.group.is_none()) {
                self.draw_empty(&ctx, "songs", px, pw, 62, h - self.layout.bar_h, hdr.heading_max_w, hdr.search_w, &m, &t);
            }
            for p in tracks.iter().skip(self.scroll.max(0) as usize) {
                let playing = self.player.current.as_ref() == Some(p);
                let sel = self.selected.as_ref() == Some(p);
                // v0.0.31 T10: 52px row (was 34), 40px artwork
                // (was 24) inset 10 from the bubble edge, text
                // 12 after the artwork; title/subtitle bands
                // 20+18 with a real gap, block centred in the row.
                let row_top = iy - 6;
                if sel || playing {
                    markhor_render::fill_rounded(&ctx, (px - 8) as f64, row_top as f64, (pw + 16).max(0) as f64, 52.0, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(if playing { 0.45 } else { 0.3 }));
                }
                self.icons.draw_icon(&ctx, "gnome-music", "", (px + 2) as f64, iy as f64, 40.0);
                let (name, sub) = self.display_for(p);
                let col = if playing { t.colors.c(&t.colors.accent) } else { t.colors.c(&t.colors.text) };
                if sub.is_empty() {
                    markhor_render::draw_text_box_vcenter(&ctx, (px + 54) as f64, row_top as f64, pane_text_w(pw, 140) as f64, 52.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, col, &name, false);
                } else {
                    let th = (m.font_size * m.line_height_factor).ceil() as i32;
                    markhor_render::draw_text_box_vcenter(&ctx, (px + 54) as f64, (row_top + 4) as f64, pane_text_w(pw, 170) as f64, th as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, col, &name, false);
                    markhor_render::draw_text_box_vcenter(&ctx, (px + 54) as f64, (row_top + 4 + th) as f64, pane_text_w(pw, 170) as f64, m.small_font_size * m.line_height_factor, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &sub, false);
                }
                let row_tags = self.tags_for(p);
                if row_tags.playable {
                    // R63: duration (was bare "WAV" ext) +
                    // obvious play affordance on the
                    // selected/playing row.
                    if row_tags.duration > 0.0 {
                        markhor_render::draw_text_box_vcenter(&ctx, (px + pw - 82 - (m.font_size-11.0).max(0.0) as i32*5) as f64, row_top as f64, (44 + (m.font_size-11.0).max(0.0) as i32*5) as f64, 52.0, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &fmt_clock(row_tags.duration), true);
                    }
                    if sel || playing {
                        let (fill, ink) = t.colors.accent_pair();
                        ctx.arc((px + pw - 104) as f64, (row_top + 26) as f64, 13.0, 0.0, std::f64::consts::TAU);
                        markhor_render::set(&ctx, fill);
                        let _ = ctx.fill();
                        markhor_render::draw_text_box_vcenter(&ctx, (px + pw - 117) as f64, (row_top + 13) as f64, 26.0, 26.0, &m.font_family, m.small_font_size, markhor_render::Weight::Bold, ink, if playing && !self.player.paused { "\u{275a}\u{275a}" } else { "\u{25b6}" }, true);
                    }
                } else {
                    markhor_render::draw_text_box_vcenter(&ctx, (px + pw - 128 - (m.font_size-11.0).max(0.0) as i32*9) as f64, row_top as f64, (90 + (m.font_size-11.0).max(0.0) as i32*9) as f64, 52.0, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, markhor_theme::Rgba::rgb("#ff453a"), "Cannot play", true);
                }
                if self.view.is_some() {
                    markhor_render::draw_text_box_vcenter(&ctx, (px + pw - 30) as f64, row_top as f64, 24.0, 52.0, &m.font_family, m.font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text_secondary), "×", true);
                    self.hits.push(px + pw - 32, row_top, 28, 52, &format!("plremove:{}", p.to_string_lossy()));
                }
                self.hits.push(px - 8, row_top, pane_text_w(pw, 30), 52, &format!("track:{}", p.to_string_lossy()));
                // R63 row separator (inset past artwork).
                markhor_render::set(&ctx, t.colors.c(&t.colors.border).with_alpha(0.45));
                ctx.rectangle((px + 54) as f64, (row_top + 51) as f64, (pw - 54).max(0) as f64, 1.0);
                let _ = ctx.fill();
                iy += list_row_pitch(&m);
                if iy > h - self.layout.bar_h - 54 {
                    break;
                }
            }
            // v0.0.68 list scrollbar thumb (shared geometry
            // with the press hit-test; scrollbar_visibility
            // token; the EQ panel paints over it when open).
            if self.scrollbar_shown(&m) {
                if let Some(sb) = list_scrollbar(w, h, self.layout.bar_h, list_total, self.scroll.max(0) as usize, &self.theme.metrics) {
                    markhor_render::fill_rounded(&ctx, sb.track_x as f64, sb.thumb_y as f64, markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0, t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
                }
            }
            // Player bar.
            let by = h - self.layout.bar_h;
            markhor_render::set(&ctx, t.colors.c(&t.colors.border).with_alpha(0.7));
            ctx.rectangle(px as f64, by as f64, pw as f64, 1.0);
            let _ = ctx.fill();
            let (pos, dur) = *self.player.state.lock().unwrap();
            let (title, sub) = match self.player.current.clone() {
                Some(p) => self.display_for(&p),
                None => ("Nothing playing".to_string(), String::new()),
            };
            // v0.0.146: boxed now-playing lines.
            // Measure the canonical labels so the
            // geometry log proves the bounds even
            // for states this machine cannot show
            // (ffplay present, so no no-backend
            // line; volume below 100).
            let measure = |size: f64, weight: markhor_render::Weight, text: &str| {
                markhor_render::text_size(&ctx, &m.font_family, size, weight, text)
                    .0.round() as i32
            };
            let nobackend_w = measure(m.small_font_size, markhor_render::Weight::Normal,
                "No player backend — install ffmpeg (ffplay) for playback");
            let elapsed_w = measure(m.small_font_size, markhor_render::Weight::Normal,
                "59:59 / 59:59");
            let volume_w = measure(m.small_font_size, markhor_render::Weight::Normal,
                "Volume 100%");
            let heading_w = measure(m.heading_font_size, markhor_render::Weight::Semibold,
                "Equaliser");
            let preset_w = measure(m.small_font_size, markhor_render::Weight::Normal,
                "Treble Booster");
            let lines = music_lines_geometry(w, sidebar_w(&m),
                m.spacing_xl, m.spacing_lg, m.spacing_sm,
                m.volume_slider_width, elapsed_w, volume_w, &m);
            let (eq_heading_max, eq_preset_off, eq_preset_max) =
                eq_lines_geometry(pw, m.spacing_lg, m.spacing_sm, heading_w);
            self.vol_slider_x = lines.slider_x;
            self.vol_slider_w = lines.slider_w;
            let lines_log = format!(
                "font_size_x10={} w={} nobackend_max_w={} nobackend_w={} elapsed_max_w={} elapsed_w={} shuffle_off={} vol_x={} vol_max_w={} volume_w={} slider_x={} slider_w={} title_max_w={} transport_row={} transport_x={} prev_w={} play_w={} next_w={} stop_w={} eq_heading_max_w={} heading_w={} eq_preset_off={} eq_preset_max_w={} preset_w={}",
                (m.font_size * 10.0).round() as i32, w,
                lines.nobackend_max_w.round() as i32, nobackend_w,
                lines.elapsed_max_w.round() as i32, elapsed_w,
                lines.shuffle_off, lines.vol_x,
                lines.vol_max_w.round() as i32, volume_w,
                lines.slider_x, lines.slider_w,
                lines.title_max_w, lines.transport_row as i32,
                lines.transport_x, lines.prev_w, lines.play_w,
                lines.next_w, lines.stop_w,
                eq_heading_max.round() as i32, heading_w,
                eq_preset_off,
                eq_preset_max.round() as i32, preset_w);
            if !self.lines_log.contains(&lines_log) {
                println!("MUSIC_LINES {}", lines_log);
                self.lines_log.push(lines_log);
            }
            // v0.0.147 sized-button geometry log.
            let lay = self.layout;
            let buttons_log = format!(
                "font_size_x10={} w={} shuffle_w={} shuffle_label_w={} repeat_w={} repeat_label_w={} eq_w={} eq_label_w={} row_w={} two_row={} bar_h={} eq_bw={} preset_label_w={} eq_per_row={} eq_rows={} eq_panel_h={}",
                (m.font_size * 10.0).round() as i32, w,
                lay.shuffle_w, lay.shuffle_label_w,
                lay.repeat_w, lay.repeat_label_w,
                lay.eq_w, lay.eq_label_w, lay.row_w,
                lay.two_row as i32, lay.bar_h, lay.eq_bw,
                lay.preset_label_w, lay.eq_per_row,
                lay.eq_rows, lay.eq_panel_h);
            if !self.lines_log.contains(&buttons_log) {
                println!("MUSIC_BUTTONS {}", buttons_log);
                self.lines_log.push(buttons_log);
            }
            // v0.0.200: title bound from the bounded
            // player geometry (full pane on its own
            // row at narrow, exact beside transport
            // otherwise).
            // Now-playing artwork (48px, embedded cover when present).
            if let Some(cur) = self.player.current.clone() {
                self.ensure_art(&cur);
                let art = self.art_cache.get(&cur).cloned().flatten();
                match art.and_then(|a| cairo::ImageSurface::create_from_png(
                    &mut std::fs::File::open(&a).ok()?).ok()) {
                    Some(img) if img.width() > 0 && img.height() > 0 => {
                        // r100fix1: cover-crop, never stretch
                        // non-square artwork into the tile.
                        let sc = (48.0 / img.width() as f64)
                            .max(48.0 / img.height() as f64);
                        ctx.save().unwrap();
                        markhor_render::rounded_rect(&ctx, px as f64,
                            (by + 6) as f64, 48.0, 48.0, m.radius_sm);
                        ctx.clip();
                        ctx.translate(px as f64
                            + (48.0 - img.width() as f64 * sc) / 2.0,
                            (by + 6) as f64
                            + (48.0 - img.height() as f64 * sc) / 2.0);
                        ctx.scale(sc, sc);
                        let _ = ctx.set_source_surface(&img, 0.0, 0.0);
                        let _ = ctx.paint();
                        ctx.restore().unwrap();
                    }
                    _ => self.icons.draw_icon(&ctx, "gnome-music", "",
                        px as f64, (by + 6) as f64, 48.0),
                }
            } else {
                self.icons.draw_icon(&ctx, "gnome-music", "",
                    px as f64, (by + 6) as f64, 48.0);
            }
            markhor_render::draw_text_box(&ctx, (px + 60) as f64, (by + m.spacing_md) as f64, (lines.title_max_w - 60).max(40) as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &title, false);
            if self.player.backend && !sub.is_empty() {
                markhor_render::draw_text_box(&ctx, (px + 60) as f64, (by + 36) as f64, (lines.title_max_w - 60).max(40) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &sub, false);
            }
            if !self.player.backend {
                markhor_render::draw_text_box(&ctx, px as f64, (by + 38) as f64, lines.nobackend_max_w, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, markhor_theme::Rgba::rgb("#ff453a"), "No player backend — install ffmpeg (ffplay) for playback", false);
            }
            // Progress. While seek-dragging (v0.0.62) the bar
            // and clock preview the drag target; the seek
            // itself happens once, on release.
            let frac = match self.seek_drag {
                Some(f) => f,
                None if dur > 0.0 => (pos / dur).clamp(0.0, 1.0),
                None => 0.0,
            };
            let shown_pos = match self.seek_drag {
                Some(f) if dur > 0.0 => f * dur,
                _ => pos,
            };
            markhor_render::fill_rounded(&ctx, px as f64, (by + 60 + lay.player_extra) as f64, pw as f64, 6.0, m.radius_xs, t.colors.c(&t.colors.border).with_alpha(0.5));
            if frac > 0.0 {
                markhor_render::fill_rounded(&ctx, px as f64, (by + 60 + lay.player_extra) as f64, pw as f64 * frac, 6.0, m.radius_xs, t.colors.c(&t.colors.accent));
            }
            if self.player.current.is_some() {
                self.hits.push_kind(px, by + 52 + lay.player_extra, pw, 22, "seek", markhor_appkit::HitKind::DividerV);
            }
            // v0.0.147: bottom row (elapsed + volume)
            // sits below the Shuffle row when the bar
            // grew a second row.
            let bottom_y = by + 78 + lay.player_extra + if lay.two_row {
                m.button_height + 2 * m.spacing_sm
            } else { 0 };
            markhor_render::draw_text_box(&ctx, px as f64, (bottom_y + 8) as f64, lines.elapsed_max_w, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &if dur > 0.0 { format!("{} / -{}", fmt_clock(shown_pos), fmt_clock((dur - shown_pos).max(0.0))) } else { fmt_clock(shown_pos) }, false);
            // Transport (v0.0.200: own row under the
            // title at narrow, widths bounded inside
            // the pane; exact beside the title
            // otherwise).
            let bx = lines.transport_x;
            let ty = if lines.transport_row { by + 60 } else { by + m.spacing_md };
            // Transport is inert with nothing loaded: dim it
            // and register disabled hits (round-2 audit: Play
            // painted accent-active over "Nothing playing").
            // Shuffle/Repeat/EQ/volume are settings and stay live.
            let idle = markhor_appkit::ControlState {
                disabled: self.player.current.is_none(), ..Default::default() };
            markhor_appkit::button_state(&ctx, &mut self.hits, bx, ty, lines.prev_w, "|‹", false, "prev", idle, &m, &t);
            markhor_appkit::button_state(&ctx, &mut self.hits, bx + lines.prev_w + m.spacing_sm, ty, lines.play_w, if self.player.current.is_some() && !self.player.paused { "❚❚" } else { "▶" }, self.player.current.is_some() || self.selected.is_some() || !self.library.is_empty(), "playpause", idle, &m, &t); // R53 replayable
            markhor_appkit::button_state(&ctx, &mut self.hits, bx + lines.prev_w + lines.play_w + 2 * m.spacing_sm, ty, lines.next_w, "›|", false, "next", idle, &m, &t);
            markhor_appkit::button_state(&ctx, &mut self.hits, bx + lines.prev_w + lines.play_w + lines.next_w + 3 * m.spacing_sm, ty, lines.stop_w, "Stop", false, "stop", idle, &m, &t);
            // v0.0.146: the row follows the derived
            // Shuffle offset (px+96 at default size).
            // v0.0.147: buttons sized to their widest
            // labels; on the grown second row the row
            // starts at the bar's left edge instead.
            let (sx, row_y) = if lay.two_row {
                (px, by + 78 + lay.player_extra + m.spacing_sm)
            } else {
                (px + lines.shuffle_off, by + 78 + lay.player_extra)
            };
            markhor_appkit::button(&ctx, &mut self.hits, sx, row_y, lay.shuffle_w, "Shuffle", self.shuffle, "shuffle", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, sx + lay.shuffle_w + m.spacing_sm, row_y, lay.repeat_w, match self.repeat { 1 => "Repeat: All", 2 => "Repeat: One", _ => "Repeat: Off" }, self.repeat != 0, "repeat", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, sx + lay.shuffle_w + lay.repeat_w + 2 * m.spacing_sm, row_y, lay.eq_w, "EQ", self.eq_open || self.eq_preset != "Flat", "eq:toggle", &m, &t);
            if bx - 156 > px + 200 {
                markhor_appkit::button_state(&ctx, &mut self.hits, bx - 156, ty, 76, "Lyrics", self.lyrics_open, "lyrics:toggle", idle, &m, &t);
                markhor_appkit::button_state(&ctx, &mut self.hits, bx - 72, ty, 64, "Full", self.np_full, "np:full", idle, &m, &t);
            }
            // v0.0.64: macOS-style volume slider (drag, live
            // preview, commit on release) replaces the +/-
            // step buttons; menu Volume Up/Down remain.
            let shown_vol = self.vol_drag.unwrap_or(self.player.volume);
            markhor_render::draw_text_box(&ctx, lines.vol_x as f64, (bottom_y + 8) as f64, lines.vol_max_w, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("Volume {}%", shown_vol), false);
            markhor_appkit::volume_slider_w(&ctx, &mut self.hits, lines.slider_x, bottom_y, shown_vol, lines.slider_w, &m, &t);
            if let Some((progress, _, _)) = &self.scan_job {
                let (found, folders) = *progress.lock().unwrap();
                let sy = h - 150;
                markhor_render::draw_text_box(&ctx, 12.0, sy as f64,
                    pane_text_w(sw, 24) as f64, &m.font_family, m.small_font_size,
                    markhor_render::Weight::Normal, t.colors.c(&t.colors.text),
                    &format!("Scanning… {}, {}", markhor_core::count_noun(found, "song", "songs"), markhor_core::count_noun(folders, "folder", "folders")), false);
                markhor_appkit::button(&ctx, &mut self.hits, 12, sy + 22,
                    pane_text_w(sw, 24), "Cancel Scan", false, "scan:cancel", &m, &t);
            }
            if !self.status.is_empty() {
                // v0.0.148: lift clear of the bottom edge.
                let actual_h = markhor_render::wrapped_text_height(&ctx,
                    (sw - 24).max(0) as f64, &m.font_family, m.small_font_size,
                    markhor_render::Weight::Normal, &self.status, 2).0.ceil() as i32;
                let sy = sidebar_status_y(h, self.layout.sidebar_extra,
                    m.button_height, m.spacing_xs, m.spacing_sm, actual_h);
                markhor_render::draw_text_multiline(&ctx, 12.0, sy as f64, pane_text_w(sw, 24) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.status, 2, false);
            }
            if self.eq_open {
                self.draw_eq_panel(&ctx, &m, &t);
            }
            if self.lyrics_open {
                self.draw_lyrics_panel(&ctx, &m, &t);
            }
            if self.np_full {
                self.draw_np_full(&ctx, &m, &t);
            }
            if let Some(rename) = self.pl_modal {
                // R89 dedicated modal: dim + centred card,
                // one accent primary, Cancel secondary.
                // Only modal hits are live while open.
                self.hits.clear();
                ctx.set_source_rgba(0.0, 0.0, 0.0, 0.35);
                ctx.rectangle(0.0, 0.0, w as f64, h as f64);
                let _ = ctx.fill();
                let cw = 360.min(w - 32).max(240);
                let ch = 176;
                let cx = (w - cw) / 2;
                let cy = (h - ch) / 2;
                markhor_render::fill_rounded(&ctx, cx as f64, cy as f64, cw as f64, ch as f64, m.card_radius, t.colors.c(&t.colors.surface));
                markhor_render::stroke_rounded(&ctx, cx as f64, cy as f64, cw as f64, ch as f64, m.card_radius, t.colors.c(&t.colors.border), 1.0);
                markhor_render::draw_text_box(&ctx, (cx + 20) as f64, (cy + 16) as f64, (cw - 40) as f64, &m.font_family, m.font_size + 2.0, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), if rename { "Rename Playlist" } else { "New Playlist" }, false);
                markhor_appkit::text_field(&ctx, &mut self.hits, cx + 20, cy + 56, cw - 40, &self.f_new, self.f_new_c, self.focus == 1, "Playlist name", "field:newpl", &m, &t);
                let bw = (cw - 48) / 2;
                markhor_appkit::button_state(&ctx, &mut self.hits, cx + 20, cy + ch - 52, bw, "Cancel", false, "plmodal:cancel",
                    markhor_appkit::ControlState::default(), &m, &t);
                markhor_appkit::button_state(&ctx, &mut self.hits, cx + 28 + bw, cy + ch - 52, bw, if rename { "Rename" } else { "Create" }, true, if rename { "plrename" } else { "plnew" },
                    markhor_appkit::ControlState { disabled: self.f_new.trim().is_empty(), ..Default::default() }, &m, &t);
            }
            markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        }
    }

    /// v0.0.61 equaliser card above the player bar: preset
    /// buttons (active = current preset) + 10 vertical band
    /// sliders, click a column to set that band (Custom).
    fn draw_eq_panel(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let (ex, ey, ew, eh) = self.eq_panel(m);
        markhor_render::fill_rounded(ctx, ex as f64, ey as f64, ew as f64, eh as f64, m.card_radius, t.colors.c(&t.colors.surface));
        markhor_render::stroke_rounded(ctx, ex as f64, ey as f64, ew as f64, eh as f64, m.card_radius, t.colors.c(&t.colors.border), 1.0);
        // v0.0.146: heading/preset boxed, preset
        // after the measured heading (old fixed
        // offset at default size).
        let heading_w = markhor_render::text_size(ctx, &m.font_family,
            m.heading_font_size, markhor_render::Weight::Semibold, "Equaliser")
            .0.round() as i32;
        let (heading_max, preset_off, preset_max) =
            eq_lines_geometry(ew, m.spacing_lg, m.spacing_sm, heading_w);
        markhor_render::draw_text_box(ctx, (ex + m.spacing_lg) as f64, (ey + m.spacing_md) as f64, heading_max, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Equaliser", false);
        markhor_render::draw_text_box(ctx, (ex + preset_off) as f64, (ey + m.spacing_md + 2) as f64, preset_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.eq_preset, false);
        // v0.0.147: preset buttons sized to the
        // widest label, grid wrapped to match.
        let bw = self.layout.eq_bw;
        let per_row = self.layout.eq_per_row;
        let mut by = ey + m.spacing_md + m.heading_font_size as i32 + m.spacing_sm;
        for (i, (name, _)) in EQ_PRESETS.iter().enumerate() {
            let col = i as i32 % per_row;
            if i > 0 && col == 0 {
                by += m.button_height + m.spacing_sm;
            }
            markhor_appkit::button(ctx, &mut self.hits, ex + m.spacing_md + col * (bw + m.spacing_sm), by, bw, name, self.eq_preset == *name, &format!("eq:preset:{}", name), m, t);
        }
        let top = self.eq_slider_top(m);
        let sh = m.music_eq_slider_height;
        let col_w = ew / 10;
        let zero_y = top + sh / 2;
        for i in 0..10 {
            let cx = ex + i as i32 * col_w + col_w / 2;
            let gain = self.eq_gains[i];
            // dB value, track, zero line, filled span, knob, label.
            markhor_render::draw_text_box_vcenter(ctx, (ex + i as i32 * col_w) as f64, (top - m.small_font_size as i32 - m.spacing_xs) as f64, col_w as f64, m.small_font_size, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("{:+.0}", gain), true);
            markhor_render::fill_rounded(ctx, (cx - 2) as f64, top as f64, 4.0, sh as f64, m.radius_xs, t.colors.c(&t.colors.border).with_alpha(0.6));
            let knob_y = top as f64 + (12.0 - gain) / 24.0 * sh as f64;
            let (fy, fh) = if knob_y < zero_y as f64 { (knob_y, zero_y as f64 - knob_y) } else { (zero_y as f64, knob_y - zero_y as f64) };
            if fh > 0.5 {
                markhor_render::fill_rounded(ctx, (cx - 2) as f64, fy, 4.0, fh, m.radius_xs, t.colors.c(&t.colors.accent));
            }
            markhor_render::set(ctx, t.colors.c(&t.colors.accent));
            ctx.arc(cx as f64, knob_y, 7.0, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
            markhor_render::set(ctx, t.colors.c(&t.colors.surface));
            ctx.arc(cx as f64, knob_y, 3.0, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
            markhor_render::draw_text_box_vcenter(ctx, (ex + i as i32 * col_w) as f64, (top + sh + m.spacing_xs) as f64, col_w as f64, m.small_font_size + 4.0, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), EQ_BAND_LABELS[i], true);
            self.hits.push(ex + i as i32 * col_w, top, col_w, sh, &format!("eqband:{}", i));
        }
    }

    fn draw_lyrics_panel(&mut self, ctx: &cairo::Context,
                         m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        let pw2 = (w - 80).clamp(280, 560);
        let ph2 = (h - 160).clamp(200, 480);
        let (x, y) = ((w - pw2) / 2, (h - ph2) / 2);
        markhor_render::fill_rounded(ctx, x as f64, y as f64, pw2 as f64, ph2 as f64,
            m.card_radius, t.colors.c(&t.colors.surface));
        markhor_render::stroke_rounded(ctx, x as f64, y as f64, pw2 as f64, ph2 as f64,
            m.card_radius, t.colors.c(&t.colors.border), 1.0);
        markhor_render::draw_text_box(ctx, (x + 20) as f64, (y + 16) as f64,
            (pw2 - 120) as f64, &m.font_family, m.heading_font_size,
            markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Lyrics", false);
        markhor_appkit::button(ctx, &mut self.hits, x + pw2 - 92, y + 12, 76,
            "Close", false, "lyrics:toggle", m, t);
        let body = match (&self.player.current, &self.lyrics) {
            (Some(cur), Some((path, Some(text)))) if cur == path => text.clone(),
            (Some(cur), Some((path, None))) if cur == path =>
                "No embedded lyrics in this track.".to_string(),
            (Some(_), _) => "Reading lyrics…".to_string(),
            _ => "Nothing playing.".to_string(),
        };
        ctx.save().unwrap();
        ctx.rectangle((x + 20) as f64, (y + 56) as f64,
            (pw2 - 40) as f64, (ph2 - 76) as f64);
        ctx.clip();
        markhor_render::draw_text_multiline(ctx, (x + 20) as f64, (y + 56) as f64,
            (pw2 - 40) as f64, &m.font_family, m.font_size,
            markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &body, 60, false);
        ctx.restore().unwrap();
    }

    fn draw_np_full(&mut self, ctx: &cairo::Context,
                    m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        markhor_render::set(ctx, t.colors.c(&t.colors.background));
        ctx.rectangle(0.0, 0.0, w as f64, h as f64);
        let _ = ctx.fill();
        let (pos, dur) = *self.player.state.lock().unwrap();
        let (title, sub) = match self.player.current.clone() {
            Some(p) => self.display_for(&p),
            None => ("Nothing playing".to_string(), String::new()),
        };
        let art_size = ((h as f64) * 0.45).min(360.0);
        let ax = (w as f64 - art_size) / 2.0;
        let ay = 48.0;
        if let Some(cur) = self.player.current.clone() {
            self.ensure_art(&cur);
            let art = self.art_cache.get(&cur).cloned().flatten();
            match art.and_then(|a| cairo::ImageSurface::create_from_png(
                &mut std::fs::File::open(&a).ok()?).ok()) {
                Some(img) if img.width() > 0 && img.height() > 0 => {
                    ctx.save().unwrap();
                    ctx.translate(ax, ay);
                    ctx.scale(art_size / img.width() as f64,
                              art_size / img.height() as f64);
                    let _ = ctx.set_source_surface(&img, 0.0, 0.0);
                    let _ = ctx.paint();
                    ctx.restore().unwrap();
                }
                _ => self.icons.draw_icon(ctx, "gnome-music", "", ax, ay, art_size),
            }
        } else {
            self.icons.draw_icon(ctx, "gnome-music", "", ax, ay, art_size);
        }
        let ty = ay + art_size + 24.0;
        markhor_render::draw_text_box_vcenter(ctx, 40.0, ty, (w - 80) as f64, 32.0,
            &m.font_family, m.heading_font_size + 4.0, markhor_render::Weight::Semibold,
            t.colors.c(&t.colors.text), &title, true);
        markhor_render::draw_text_box_vcenter(ctx, 40.0, ty + 36.0, (w - 80) as f64, 24.0,
            &m.font_family, m.font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary), &sub, true);
        let bar_w = (w - 160).clamp(200, 640);
        let bar_x = (w - bar_w) / 2;
        let bar_y = (ty + 84.0) as i32;
        let frac = if dur > 0.0 { (pos / dur).clamp(0.0, 1.0) } else { 0.0 };
        markhor_render::fill_rounded(ctx, bar_x as f64, bar_y as f64, bar_w as f64, 6.0,
            3.0, t.colors.c(&t.colors.border).with_alpha(0.5));
        if frac > 0.0 {
            markhor_render::fill_rounded(ctx, bar_x as f64, bar_y as f64,
                bar_w as f64 * frac, 6.0, 3.0, t.colors.c(&t.colors.accent));
        }
        markhor_render::draw_text_box(ctx, bar_x as f64, (bar_y + 12) as f64, 90.0,
            &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary), &fmt_clock(pos), false);
        markhor_render::draw_text_box(ctx, (bar_x + bar_w - 90) as f64,
            (bar_y + 12) as f64, 90.0, &m.font_family, m.small_font_size,
            markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary),
            &format!("-{}", fmt_clock((dur - pos).max(0.0))), true);
        let cy = bar_y + 44;
        let cx = w / 2;
        markhor_appkit::button(ctx, &mut self.hits, cx - 150, cy, 64, "|‹", false, "prev", m, t);
        markhor_appkit::button(ctx, &mut self.hits, cx - 72, cy, 72,
            if self.player.current.is_some() && !self.player.paused { "❚❚" } else { "▶" },
            true, "playpause", m, t);
        markhor_appkit::button(ctx, &mut self.hits, cx + 14, cy, 64, "›|", false, "next", m, t);
        markhor_appkit::button(ctx, &mut self.hits, cx + 92, cy, 76, "Close", false, "np:full", m, t);
    }

    fn act(&mut self, action: &str) {
        if action == "add:music" {
            self.open_add_panel(false, false);
            return;
        }
        if action == "add:folder" {
            self.open_add_panel(false, true);
            return;
        }
        if action == "open:file" {
            self.open_add_panel(true, false);
            return;
        }
        if action == "about" {
            markhor_core::apps::launch(&["markhor-settings".into(), "--about-app".into(), "markhor-music".into()]);
            return;
        }
        if action == "scan:cancel" {
            if let Some((_, cancel, _)) = &self.scan_job {
                cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                self.status = "Cancelling scan…".into();
                println!("MUSIC_SCAN_CANCEL");
            }
            self.draw();
            return;
        }
        if action == "lyrics:toggle" {
            self.lyrics_open = !self.lyrics_open;
            if self.lyrics_open {
                if let Some(cur) = self.player.current.clone() {
                    let stale = self.lyrics.as_ref()
                        .map(|(p, _)| p != &cur).unwrap_or(true);
                    if stale {
                        self.fetch_lyrics(&cur);
                    }
                }
            }
            println!("MUSIC_LYRICS open={}", self.lyrics_open);
            self.draw();
            return;
        }
        if action == "np:full" {
            self.np_full = !self.np_full;
            println!("MUSIC_NP_FULL on={}", self.np_full);
            self.draw();
            return;
        }
        if action == "eq:toggle" {
            self.eq_open = !self.eq_open;
            println!("MUSIC_EQ_PANEL open={}", self.eq_open);
        } else if let Some(name) = action.strip_prefix("eq:preset:") {
            if let Some((canon, gains)) = eq_preset(name) {
                self.set_eq(canon, gains);
            }
        } else if action.starts_with("edit:") {
            self.edit_action(action);
        } else if let Some(b) = action.strip_prefix("browse:") {
            self.browse = b.parse().unwrap_or(0);
            self.view = None;
            self.group = None;
            self.scroll = 0;
        } else if action == "group:back" {
            self.group = None;
            self.scroll = 0;
        } else if let Some(g) = action.strip_prefix("group:") {
            self.group = Some(g.to_string());
            self.scroll = 0;
        } else if let Some(p) = action.strip_prefix("track:") {
            let path = PathBuf::from(p);
            if self.selected.as_ref() == Some(&path) && self.player.current.as_ref() == Some(&path) {
                self.player.toggle_pause();
            } else if self.selected.as_ref() == Some(&path) {
                self.play_path(&path);
            } else {
                self.selected = Some(path);
            }
        } else if let Some(i) = action.strip_prefix("view:pl:") {
            self.view = i.parse().ok();
            self.group = None;
        } else if let Some(i) = action.strip_prefix("pladd:") {
            if let (Ok(i), Some(sel)) = (i.parse::<usize>(), self.selected.clone()) {
                if let Some(pl) = self.playlists.get_mut(i) {
                    if !pl.tracks.contains(&sel) {
                        pl.tracks.push(sel);
                        self.save();
                        self.status = "Added to playlist".into();
                    }
                }
            }
        } else if let Some(p) = action.strip_prefix("plremove:") {
            if let Some(i) = self.view {
                if let Some(pl) = self.playlists.get_mut(i) {
                    pl.tracks.retain(|t| t != &PathBuf::from(p));
                    self.save();
                }
            }
        } else {
            match action {
                "view:library" => { self.view = None; self.browse = 0; self.group = None; }
                "field:newpl" => self.focus = 1,
                "plmodal:new" => {
                    self.pl_modal = Some(false);
                    self.f_new.clear(); self.f_new_c = 0;
                    self.focus = 1;
                }
                "plmodal:cancel" => {
                    self.pl_modal = None;
                    self.focus = 0;
                }
                "field:search:clear" => {
                    self.f_search.clear();
                    self.f_search_c = 0;
                    self.focus = 2;
                }
                "field:search" => self.focus = 2,
                "rescan" => self.rescan(),
                "shuffle" => {
                    self.shuffle = !self.shuffle;
                    self.save();
                    println!("MUSIC_SHUFFLE on={}", self.shuffle);
                    self.status = if self.shuffle { "Shuffle on".into() } else { "Shuffle off".into() };
                }
                "repeat" => {
                    self.repeat = (self.repeat + 1) % 3;
                    self.save();
                    println!("MUSIC_REPEAT mode={}", self.repeat);
                    self.status = match self.repeat { 1 => "Repeat all".into(), 2 => "Repeat one".into(), _ => "Repeat off".into() };
                }
                "plmodal:rename" => {
                    if let Some(pl) = self.view.and_then(|i| self.playlists.get(i)) {
                        self.f_new = pl.name.clone();
                        self.f_new_c = self.f_new.len();
                    }
                    self.pl_modal = Some(true);
                    self.focus = 1;
                }
                "plrename" => {
                    self.pl_modal = None;
                    self.focus = 0;
                    let name = self.f_new.trim().to_string();
                    if let (Some(i), false) = (self.view, name.is_empty()) {
                        if let Some(pl) = self.playlists.get_mut(i) {
                            pl.name = name.clone();
                            self.save();
                            println!("MUSIC_PLAYLIST_RENAMED name={}", name);
                            self.status = "Playlist renamed".into();
                        }
                    } else {
                        self.status = "Select a playlist and type its new name".into();
                    }
                }
                "pldelete" => {
                    if let Some(i) = self.view.take() {
                        if i < self.playlists.len() {
                            self.playlists.remove(i);
                            self.save();
                            self.status = "Playlist deleted".into();
                        }
                    }
                }
                "delete-library" => {
                    if let Some(sel) = self.selected.clone() {
                        self.delete_from_library(&sel);
                    }
                }
                "reveal" => {
                    if let Some(sel) = self.selected.clone() {
                        self.menu_track = Some(sel);
                        self.music_menu_action("ctx:show-files");
                        return;
                    }
                }
                "queue-selected" => {
                    if let Some(sel) = self.selected.clone() {
                        self.up_next.push(sel);
                        self.reveal_queue(false);
                        self.save();
                        self.status = format!("Added to queue ({} up next)", self.up_next.len());
                    }
                }
                "play-next-selected" => {
                    if let Some(sel) = self.selected.clone() {
                        self.up_next.insert(0, sel);
                        self.reveal_queue(true);
                        self.save();
                        self.status = "Queued to play next".into();
                    }
                }
                "plnew" => {
                    self.pl_modal = None;
                    self.focus = 0;
                    let name = self.f_new.trim().to_string();
                    if !name.is_empty() {
                        self.playlists.push(Playlist { name, tracks: Vec::new() });
                        self.save();
                        self.f_new.clear();
                        self.f_new_c = 0;
                        self.status = "Playlist created".into();
                    }
                }
                "playpause" => {
                    if self.player.current.is_some() {
                        self.player.toggle_pause();
                    } else if let Some(sel) = self.selected.clone().or_else(|| self.view_tracks().first().cloned()) {
                        self.play_path(&sel);
                    }
                }
                "stop" => {
                    self.player.stop();
                    self.player.current = None;
                    self.status = "Stopped".into();
                }
                "prev" => self.step(-1),
                "next" => self.step(1),
                "vol:-" | "vol:+" => {
                    let d = if action == "vol:+" { 10 } else { -10 };
                    self.set_volume(self.player.volume + d);
                }
                "seek" | "volume" => {} // handled with coordinates in the event loop
                _ => {}
            }
        }
        self.draw();
    }

    fn seek_to(&mut self, frac: f64) {
        if let Some(cur) = self.player.current.clone() {
            let dur = self.player.state.lock().unwrap().1;
            if dur > 0.0 {
                let was_paused = self.player.paused;
                // R190: far-right scrubber clamped off EOF
                // (R184 Player class): frac 1.0 restarted
                // ffplay at exactly dur and auto-advanced.
                let target = (frac * dur).min((dur - 0.5).max(0.0));
                println!("MUSIC_SEEK frac={:.3} position={:.1} duration={:.1}", frac, target, dur);
                if self.player.play(&cur, target) {
                    if was_paused {
                        self.player.toggle_pause();
                    }
                } else {
                    self.status = "Playback stopped \u{2014} could not restart ffplay".into();
                }
            }
        }
        self.draw();
    }

    fn edit_action(&mut self, action: &str) {
        // Edit menu / Cmd+X/C/V/A on the focused field; with no
        // field focused, Copy copies the selected track path.
        let (text, cursor) = match self.focus {
            1 => (&mut self.f_new, &mut self.f_new_c),
            2 => (&mut self.f_search, &mut self.f_search_c),
            _ => {
                if action == "edit:copy" {
                    if let Some(sel) = &self.selected {
                        self.clip.set_text(&self.conn, &sel.to_string_lossy());
                        self.status = "Track path copied".into();
                    }
                }
                return;
            }
        };
        let sel = self.edit_anchor.map(|a| (a.min(*cursor), a.max(*cursor))).filter(|(a, b)| a != b);
        match action {
            "edit:select-all" => {
                self.edit_anchor = Some(0);
                *cursor = text.len();
            }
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
        if self.panel.is_some() {
            if let Some(key) = markhor_appkit::decode_key(detail, state) {
                let cmd = state & 64 != 0 && state & 4 != 0;
                let m = self.theme.metrics.clone();
                let (w, h) = (self.w, self.h);
                if let Some(panel) = &mut self.panel {
                    panel.set_modifiers(state & 4 != 0, state & 1 != 0);
                }
                let outcome = self.panel.as_mut()
                    .and_then(|p| p.key(&key, cmd, w, h, &m));
                self.panel_outcome(outcome);
            }
            return;
        }
        // v0.0.20 Tab traversal across appkit controls.
        if true {
            if let Some(fk) = self.tracker.focus_key(&self.hits, detail, state) {
                match fk {
                    markhor_appkit::FocusKey::Moved(a, kind) => {
                        println!("FOCUS app=music action={}", a);
                        if kind == markhor_appkit::HitKind::TextField { self.act(&a); } else { self.focus = 0; self.draw(); }
                    }
                    markhor_appkit::FocusKey::Activate(a) => {
                        println!("CONTROL_ACTIVATE app=music action={}", a);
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
                    'o' => { self.open_add_panel(true, false); }
                    'n' => { self.focus = 1; self.draw(); }
                    'a' => { self.edit_action("edit:select-all"); self.draw(); }
                    'c' => { self.edit_action("edit:copy"); self.draw(); }
                    'x' => { self.edit_action("edit:cut"); self.draw(); }
                    'v' => { self.edit_action("edit:paste"); self.draw(); }
                    'r' => { self.rescan(); self.draw(); }
                    'q' => { self.player.stop(); std::process::exit(0); }
                    _ => {}
                }
            }
            return;
        }
        if self.focus != 0 {
            if key == markhor_appkit::Key::Enter {
                if self.focus == 1 {
                    self.act(if self.pl_modal == Some(true) { "plrename" } else { "plnew" });
                } else { self.focus = 0; self.draw(); }
                return;
            }
            if key == markhor_appkit::Key::Escape {
                self.pl_modal = None;
                self.focus = 0;
                self.draw();
                return;
            }
            self.edit_anchor = None;
            let changed = if self.focus == 1 {
                markhor_appkit::edit_line(&mut self.f_new, &mut self.f_new_c, &key)
            } else {
                markhor_appkit::edit_line(&mut self.f_search, &mut self.f_search_c, &key)
            };
            if changed || matches!(key, markhor_appkit::Key::Left | markhor_appkit::Key::Right) {
                self.scroll = 0;
                self.draw();
            }
            return;
        }
        match key {
            markhor_appkit::Key::Escape => {
                if self.np_full { self.act("np:full"); }
                else if self.lyrics_open { self.act("lyrics:toggle"); }
            }
            markhor_appkit::Key::Char('l') => self.act("lyrics:toggle"),
            markhor_appkit::Key::Char('f') => self.act("np:full"),
            markhor_appkit::Key::Char(' ') => self.act("playpause"),
            markhor_appkit::Key::Right => self.act("next"),
            markhor_appkit::Key::Left => self.act("prev"),
            markhor_appkit::Key::Up => self.act("vol:+"),
            markhor_appkit::Key::Down => self.act("vol:-"),
            _ => {}
        }
    }
}

fn cli(args: &[String]) -> bool {
    // Headless hooks for proofs; same store/scan code as the UI.
    let mut st = load_store();
    match args.get(1).map(|a| a.as_str()) {
        Some("--create-playlist") if args.len() == 3 => {
            if !st.playlists.iter().any(|p| p.name == args[2]) {
                st.playlists.push(Playlist { name: args[2].clone(), tracks: Vec::new() });
                save_store(&st);
            }
            println!("MUSIC_PLAYLIST_OK name={}", args[2]);
            true
        }
        Some("--add-to-playlist") if args.len() == 4 => {
            if let Some(pl) = st.playlists.iter_mut().find(|p| p.name == args[2]) {
                let path = PathBuf::from(&args[3]);
                if !pl.tracks.contains(&path) {
                    pl.tracks.push(path);
                }
                let n = pl.tracks.len();
                save_store(&st);
                println!("MUSIC_ADD_TO_PLAYLIST_OK playlist={} tracks={}", args[2], n);
            } else {
                println!("MUSIC_ADD_TO_PLAYLIST_FAIL no such playlist");
            }
            true
        }
        Some("--rename-playlist") if args.len() == 4 => {
            if let Some(pl) = st.playlists.iter_mut().find(|p| p.name == args[2]) {
                pl.name = args[3].clone();
                save_store(&st);
                println!("MUSIC_PLAYLIST_RENAMED name={}", args[3]);
            } else {
                println!("MUSIC_PLAYLIST_RENAME_FAIL");
            }
            true
        }
        Some("--queue") if args.len() >= 3 => {
            for a in &args[2..] {
                st.queue.push(PathBuf::from(a));
            }
            save_store(&st);
            println!("MUSIC_QUEUE_OK queue={}", st.queue.iter().map(|q| q.to_string_lossy()).collect::<Vec<_>>().join(","));
            true
        }
        Some("--play-next") if args.len() == 3 => {
            st.queue.insert(0, PathBuf::from(&args[2]));
            save_store(&st);
            println!("MUSIC_PLAY_NEXT_OK queue={}", st.queue.len());
            true
        }
        Some("--remove-from-library") if args.len() == 3 => {
            let path = PathBuf::from(&args[2]);
            if !st.hidden.contains(&path) {
                st.hidden.push(path.clone());
            }
            for pl in &mut st.playlists {
                pl.tracks.retain(|t| t != &path);
            }
            save_store(&st);
            println!("MUSIC_DELETE_FROM_LIBRARY path={}", args[2]);
            true
        }
        Some("--set-shuffle") if args.len() == 3 => {
            st.shuffle = args[2] == "on";
            save_store(&st);
            println!("MUSIC_SHUFFLE on={}", st.shuffle);
            true
        }
        Some("--set-repeat") if args.len() == 3 => {
            st.repeat = match args[2].as_str() { "all" => 1, "one" => 2, _ => 0 };
            save_store(&st);
            println!("MUSIC_REPEAT mode={}", st.repeat);
            true
        }
        Some("--search") if args.len() == 3 => {
            let q = args[2].to_lowercase();
            let mut n = 0;
            for path in scan_library() {
                if st.hidden.contains(&path) {
                    continue;
                }
                let tg = probe_tags(&path);
                let hay = format!("{} {} {} {}", tg.title, tg.artist, tg.album, path.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default()).to_lowercase();
                if hay.contains(&q) {
                    println!("MUSIC_SEARCH_HIT {}", path.to_string_lossy());
                    n += 1;
                }
            }
            println!("MUSIC_SEARCH_OK hits={}", n);
            true
        }
        Some("--groups") if args.len() == 3 => {
            let mut map: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
            for path in scan_library() {
                let tg = probe_tags(&path);
                let key = if args[2] == "albums" { tg.album } else { tg.artist };
                *map.entry(if key.is_empty() { "Unknown".into() } else { key }).or_default() += 1;
            }
            for (k, v) in &map {
                println!("MUSIC_GROUP {} {}", k, v);
            }
            println!("MUSIC_GROUPS_OK groups={}", map.len());
            true
        }
        Some("--eq-list") if args.len() == 2 => {
            for (name, _) in EQ_PRESETS {
                println!("MUSIC_EQ_PRESET {}", name);
            }
            println!("MUSIC_EQ_LIST_OK presets={} current={:?}", EQ_PRESETS.len(), st.eq_preset);
            true
        }
        Some("--eq-show") if args.len() == 2 => {
            println!("MUSIC_EQ preset={:?} gains={} filter={}", st.eq_preset,
                st.eq_gains.iter().map(|g| format!("{:.1}", g)).collect::<Vec<_>>().join(","),
                eq_filter(&st.eq_gains).as_deref().unwrap_or("none"));
            true
        }
        Some("--eq") if args.len() == 3 => {
            match eq_preset(&args[2]) {
                Some((canon, gains)) => {
                    st.eq_preset = canon.to_string();
                    st.eq_gains = gains;
                    save_store(&st);
                    println!("MUSIC_EQ_OK preset={:?} filter={}", canon,
                        eq_filter(&gains).as_deref().unwrap_or("none"));
                }
                None => {
                    println!("MUSIC_EQ_FAIL unknown preset {:?} (see --eq-list)", args[2]);
                    std::process::exit(1);
                }
            }
            true
        }
        Some("--eq-gains") if args.len() == 3 => {
            let parts: Vec<f64> = args[2].split(',').filter_map(|p| p.trim().parse().ok()).collect();
            if parts.len() != 10 {
                println!("MUSIC_EQ_FAIL --eq-gains needs 10 comma-separated dB values");
                std::process::exit(1);
            }
            st.eq_preset = "Custom".into();
            st.eq_gains = std::array::from_fn(|i| eq_clamp(parts[i]));
            save_store(&st);
            println!("MUSIC_EQ_OK preset=\"Custom\" filter={}",
                eq_filter(&st.eq_gains).as_deref().unwrap_or("none"));
            true
        }
        _ => false,
    }
}


/// 2026-12-20 audit small-window class: at 520x380 (and 640x420) with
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
    let t = ((f - 11.0) / 9.0).clamp(0.0, 1.0);
    let mix = |a: i32, b: i32| a + ((b - a) as f64 * t).round() as i32;
    (mix(640, 960), mix(460, 620))
}

fn window_size() -> markhor_appkit::WindowSize {
    let (mw, mh) = window_min();
    markhor_appkit::WindowSize::new(mw, mh)
}

/// S13-173/214 class: sidebar grows with text size
/// (fixed token ellipsised Favourites/collections at 20 pt).
fn sidebar_w(m: &markhor_theme::Metrics) -> i32 {
    m.music_sidebar_width + (m.font_size - 11.0).max(0.0) as i32 * 8
}

fn main() {
    // Stop the media child on WM_DELETE (appkit).
    markhor_appkit::manual_close();
    let args: Vec<String> = std::env::args().collect();
    if cli(&args) {
        return;
    }
    let (conn, win, w, h) = markhor_appkit::open_window_sized("markhor-music", "Music", "MARKHOR_MUSIC_GEOMETRY", (130, 80, 880, 580), window_size());
    let theme = LiveTheme::new();
    // First paint before the library scan (perf 2026-12-23:
    // a recursive ~/Music walk must not delay the window;
    // the list lands before READY, same total time).
    let library: Vec<PathBuf> = Vec::new();
    let store = load_store();
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let xdnd_atoms = markhor_appkit::xdnd::Atoms::load(&conn);
    let mut app = Music {
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        conn,
        win,
        w,
        h,
        theme,
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        scroll: 0,
        scroll_sub: 0,
        library,
        playlists: store.playlists,
        hidden: store.hidden,
        view: None,
        browse: 0,
        group: None,
        shuffle: store.shuffle,
        repeat: store.repeat,
        selected: None,
        eq_open: false,
        eq_drag: None,
        seek_drag: None,
        vol_drag: None,
        sb_drag: None,
        sub_sb_drag: None,
        scroll_queue: 0,
        queue_sb_drag: None,
        queue_list_y: 0,
        queue_view_h: 0,
        queue_max: 0,
        last_scroll: std::time::Instant::now(),
        eq_preset: store.eq_preset.clone(),
        eq_gains: store.eq_gains,
        player: { let mut pl = Player::new(); pl.volume = store.volume; pl.eq_filter = eq_filter(&store.eq_gains); pl },
        f_new: String::new(),
        pl_modal: None,
        f_new_c: 0,
        f_search: String::new(),
        f_search_c: 0,
        focus: 0,
        edit_anchor: None,
        clip,
        status: String::new(),
        last_draw_s: 0,
        last_pos_s: -1,
        tags: load_tags_cache(),
        tags_pending: std::collections::HashSet::new(),
        tags_req: None,
        tags_rx: None,
        tags_log_done: false,
        menu,
        menu_track: None,
        menu_playlist: None,
        up_next: store.queue,
        shuffle_played: std::collections::HashSet::new(),
        scene: markhor_render::scene::Scene::new(),
        hits_painted: false,
        vol_slider_x: 0,
        vol_slider_w: 120,
        layout: MusicLayout::default(),
        lines_log: Vec::new(),
        empty_log: String::new(),
        header_log: String::new(),
        scan_job: None,
        lyrics_open: false,
        lyrics: None,
        lyrics_rx: None,
        np_full: false,
        art_cache: std::collections::HashMap::new(),
        art_rx: None,
        art_tx: None,
        added: store.added.clone(),
        panel: None,
        panel_play: false,
        xdnd: xdnd_atoms,
        drop_hover: None,
        drop_pending: None,
        drop_incr: None,
    };
    // XDND drop target (audio files/folders from Files).
    markhor_appkit::xdnd::set_aware(&app.conn, app.win, &app.xdnd);
    app.draw();
    app.rescan();
    app.draw();
    // File/folder arguments open + add + play (the desktop
    // entry's %F, Files "Open With", a terminal path). The
    // async rescan merges the persisted added list, so it
    // cannot drop these when it lands.
    let arg_tracks = file_args(&args);
    if !arg_tracks.is_empty() {
        println!("MUSIC_ARG_OPEN inputs={}", arg_tracks.len());
        app.add_tracks(&arg_tracks, true, "cli-arg");
    }
    // R9: queue the first track's probe; MUSIC_TAGS is
    // logged when it lands (poll_workers), never blocking
    // startup on ffprobe.
    if let Some(first) = app.library.first().cloned() {
        let _ = app.tags_for(&first);
    }
        // Item N5: publish the global-menu tree to the panel.
    // Full menu bar (panel owns App/Window): File/Edit/View/
    // Playback/Help, every item wired to act().
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![
            ("Add Music…".into(), "add:music".into()),
            ("Open File…".into(), "open:file".into()),
            ("Add Folder to Library…".into(), "add:folder".into()),
            ("-".into(), "-".into()),
            ("New Playlist".into(), "field:newpl".into()),
            ("Rescan Library".into(), "rescan".into()),
            ("-".into(), "-".into()),
            ("Reveal in Files".into(), "reveal".into()),
            ("Delete from Library".into(), "delete-library".into()),
        ]),
        ("Edit".into(), vec![
            ("Cut".into(), "edit:cut".into()),
            ("Copy".into(), "edit:copy".into()),
            ("Paste".into(), "edit:paste".into()),
            ("-".into(), "-".into()),
            ("Select All".into(), "edit:select-all".into()),
        ]),
        ("View".into(), vec![
            ("Songs".into(), "browse:0".into()),
            ("Albums".into(), "browse:1".into()),
            ("Artists".into(), "browse:2".into()),
        ]),
        ("Playback".into(), vec![
            ("Play/Pause".into(), "playpause".into()),
            ("Next".into(), "next".into()),
            ("Previous".into(), "prev".into()),
            ("Stop".into(), "stop".into()),
            ("-".into(), "-".into()),
            ("Play Next".into(), "play-next-selected".into()),
            ("Add to Queue".into(), "queue-selected".into()),
            ("Shuffle".into(), "shuffle".into()),
            ("Repeat".into(), "repeat".into()),
            ("Volume Up".into(), "vol:+".into()),
            ("Volume Down".into(), "vol:-".into()),
            ("-".into(), "-".into()),
            ("Equaliser".into(), "eq:toggle".into()),
            ("Lyrics".into(), "lyrics:toggle".into()),
            ("Full Screen Now Playing".into(), "np:full".into()),
            ("EQ: Flat".into(), "eq:preset:Flat".into()),
            ("EQ: Bass Booster".into(), "eq:preset:Bass Booster".into()),
            ("EQ: Treble Booster".into(), "eq:preset:Treble Booster".into()),
            ("EQ: Vocal".into(), "eq:preset:Vocal".into()),
            ("EQ: Rock".into(), "eq:preset:Rock".into()),
            ("EQ: Jazz".into(), "eq:preset:Jazz".into()),
            ("EQ: Classical".into(), "eq:preset:Classical".into()),
            ("EQ: Electronic".into(), "eq:preset:Electronic".into()),
        ]),
        ("Help".into(), vec![("About Music".into(), "about".into())]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
println!("MUSIC_READY tracks={} backend={}", app.library.len(), if app.player.backend { "ffplay" } else { "none" });
    markhor_core::log("markhor-music", "MUSIC_READY");
    loop {
        app.poll_workers();
        if app.scan_job.is_some() {
            app.draw();
        }
        if app.theme.poll() {
            { let (mw, mh) = window_min();
              markhor_appkit::set_size_hints(&app.conn, app.win, window_size());
              if app.w < mw || app.h < mh { let _ = app.conn.configure_window(app.win, &x11rb::protocol::xproto::ConfigureWindowAux::new().width(app.w.max(mw) as u32).height(app.h.max(mh) as u32)); } }
            app.icons.set_theme(&app.theme.theme.icon_theme.clone());
            app.draw();
        }
        // Auto-advance when a track finishes; refresh progress 2x/s.
        if app.player.current.is_some() {
            let cur = app.player.current.clone();
            if app.player.finished() {
                // A player that dies at once (no audio device,
                // codec ffplay cannot decode) must SAY so, not
                // race through the whole library in silence
                // (S13-156 / the S13-158 no-audio simulation).
                let ran = app.player.started_at.map(|t| t.elapsed().as_secs_f64()).unwrap_or(99.0);
                let (pos, dur) = *app.player.state.lock().unwrap();
                if !app.player.last_exit_ok || (ran < 1.5 && dur > 3.0 && pos < 1.0) {
                    *app.player.state.lock().unwrap() = (0.0, 0.0);
                    app.status = "Playback failed \u{2014} no audio output or unsupported codec".into();
                    println!("MUSIC_PLAYBACK_FAILED ran={:.2} pos={:.1} dur={:.1} ok={}", ran, pos, dur, app.player.last_exit_ok);
                    app.draw();
                } else if app.repeat == 2 {
                    if let Some(c) = cur {
                        app.play_path(&c);
                    }
                } else {
                    // step_inner(auto) needs a current to measure
                    // from; restore it for the advance decision.
                    app.player.current = cur;
                    app.step_inner(1, true);
                }
                app.draw();
            }
            let now_s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64 / 500).unwrap_or(0);
            if now_s != app.last_draw_s {
                app.last_draw_s = now_s;
                // Position state line (proof surface): the
                // daily-driver gate asserts the position advances.
                if !app.player.paused {
                    let (pos, dur) = *app.player.state.lock().unwrap();
                    if pos as i64 != app.last_pos_s {
                        app.last_pos_s = pos as i64;
                        println!("MUSIC_POS position={:.0} duration={:.0}", pos, dur);
                    }
                }
                app.draw();
            }
        }
        let Some(event) = markhor_appkit::poll_event(&app.conn) else {
            if markhor_appkit::take_close_request().is_some() {
                app.player.stop();
                println!("WM_DELETE_CLOSE app=music");
                std::process::exit(0);
            }
            continue;
        };
        app.clip.handle_event(&app.conn, &event);
        if app.handle_xdnd(&event) {
            let _ = app.conn.flush();
            continue;
        }
        if app.panel.is_some() {
            match &event {
                Event::ButtonPress(e) => {
                    let m = app.theme.metrics.clone();
                    let (w, h) = (app.w, app.h);
                    if let Some(panel) = &mut app.panel {
                        panel.set_modifiers(u16::from(e.state) & 4 != 0, u16::from(e.state) & 1 != 0);
                    }
                    let outcome = app.panel.as_mut().and_then(|p| p.press(
                        e.event_x as i32, e.event_y as i32, e.detail, w, h, &m));
                    app.panel_outcome(outcome);
                    let _ = app.conn.flush();
                    continue;
                }
                Event::KeyPress(e) => {
                    app.key(e.detail, u16::from(e.state));
                    let _ = app.conn.flush();
                    continue;
                }
                Event::Expose(e) if e.window == app.win => {
                    app.scene.note_expose(e.x as i32, e.y as i32, e.width as i32, e.height as i32);
                    if e.count == 0 { app.draw(); }
                    let _ = app.conn.flush();
                    continue;
                }
                Event::ConfigureNotify(e) if e.window == app.win => {
                    app.w = e.width as i32;
                    app.h = e.height as i32;
                    app.draw();
                    let _ = app.conn.flush();
                    continue;
                }
                _ => {}
            }
        }
        if app.menu.is_open() {
            match app.menu.handle_event(&app.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    app.music_menu_action(&a);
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
                app.tracker.apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                // v0.0.68: scrollbar thumb drag scrolls live
                // 1:1 (grab offset preserved, no jump).
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.queue_sb_drag {
                    let next = list_sb_drag_offset(e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_scroll = std::time::Instant::now();
                    if next as i32 != app.scroll_queue {
                        app.scroll_queue = next as i32;
                        println!("MUSIC_QUEUE_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                } else if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.sub_sb_drag {
                    let next = list_sb_drag_offset(e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_scroll = std::time::Instant::now();
                    if next as i32 != app.scroll_sub {
                        app.scroll_sub = next as i32;
                        println!("MUSIC_SB_SUB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                } else if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.sb_drag {
                    let next = list_sb_drag_offset(e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_scroll = std::time::Instant::now();
                    if next as i32 != app.scroll {
                        app.scroll = next as i32;
                        println!("MUSIC_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                // v0.0.62: live drag previews (no commit).
                } else if let Some(band) = app.eq_drag {
                    app.eq_drag_to(band, e.event_y as i32);
                } else if app.vol_drag.is_some() {
                    let v = app.volume_at(e.event_x as i32);
                    if app.vol_drag != Some(v) {
                        app.vol_drag = Some(v);
                        println!("MUSIC_VOLUME_DRAG volume={}", v);
                        app.draw();
                    }
                } else if app.seek_drag.is_some() {
                    let frac = app.seek_frac(e.event_x as i32);
                    if app.seek_drag.map(|f| (f - frac).abs() > 0.001).unwrap_or(false) {
                        app.seek_drag = Some(frac);
                        println!("MUSIC_SEEK_DRAG frac={:.3}", frac);
                        app.draw();
                    }
                }
            }
            Event::ButtonRelease(e) => {
                // v0.0.62: commit a slider drag exactly once.
                if e.detail == 1 {
                    if let Some((_, _, _, _, max_off)) = app.queue_sb_drag.take() {
                        app.last_scroll = std::time::Instant::now();
                        println!("MUSIC_QUEUE_SB_DRAG_END offset={} max={}", app.scroll_queue.max(0), max_off);
                        app.draw();
                    } else if let Some((_, _, _, _, max_off)) = app.sub_sb_drag.take() {
                        app.last_scroll = std::time::Instant::now();
                        println!("MUSIC_SB_SUB_DRAG_END offset={} max={}", app.scroll_sub.max(0), max_off);
                        app.draw();
                    } else if let Some((_, _, _, _, max_off)) = app.sb_drag.take() {
                        app.last_scroll = std::time::Instant::now();
                        println!("MUSIC_SB_DRAG_END offset={} max={}", app.scroll.max(0), max_off);
                        app.draw();
                    } else if app.eq_drag.is_some() {
                        app.eq_drag_end(e.event_y as i32);
                    } else if app.vol_drag.take().is_some() {
                        let v = app.volume_at(e.event_x as i32);
                        app.set_volume(v);
                    } else if let Some(_) = app.seek_drag.take() {
                        let frac = app.seek_frac(e.event_x as i32);
                        app.seek_to(frac);
                    }
                }
            }
            Event::ButtonPress(e) => {
                app.tracker.focused = None;
                if e.detail == 4 || e.detail == 5 {
                    // Wheel: 3 rows/notch, sidebar vs main list.
                    let d = markhor_appkit::wheel_delta(e.detail, 3.0, app.theme.metrics.scroll_factor());
                    if (e.event_x as i32) < sidebar_w(&app.theme.metrics)
                        && !app.up_next.is_empty()
                        && (e.event_y as i32) >= app.queue_list_y
                        && (e.event_y as i32) < app.queue_list_y + app.queue_view_h {
                        // v0.0.108: wheel over the queue
                        // scrolls the queue only, one row
                        // pitch per notch, clamped.
                        let delta = markhor_appkit::wheel_delta(e.detail, queue_pitch(&app.theme.metrics) as f64, app.theme.metrics.scroll_factor());
                        app.scroll_queue = (app.scroll_queue + delta).clamp(0, app.queue_max);
                        app.last_scroll = std::time::Instant::now();
                        println!("MUSIC_QUEUE_SCROLL offset={} max={} items={}",
                            app.scroll_queue, app.queue_max, app.up_next.len());
                    } else if (e.event_x as i32) < sidebar_w(&app.theme.metrics) {
                        // v0.0.69: clamped at both ends (was
                        // unbounded and never painted).
                        // v0.0.108: visible count from the
                        // sidebar partition.
                        let visible = sidebar_layout(app.h, app.layout.sidebar_extra, app.playlists.len(), app.up_next.len(), &app.theme.metrics).pl_visible;
                        let max_off = app.playlists.len()
                            .saturating_sub(visible) as i32;
                        app.scroll_sub = (app.scroll_sub + d).clamp(0, max_off);
                        app.last_scroll = std::time::Instant::now();
                        println!("MUSIC_SCROLL_SUB offset={} max={}", app.scroll_sub, max_off);
                    } else {
                        // v0.0.68: clamp at the end of the list
                        // (was unbounded: a blank list past the
                        // last row).
                        let max_off = app.list_total()
                            .saturating_sub(list_visible_rows(app.h, app.layout.bar_h, &app.theme.metrics)) as i32;
                        app.scroll = (app.scroll + d).clamp(0, max_off);
                        app.last_scroll = std::time::Instant::now();
                        println!("MUSIC_SCROLL offset={} max={}", app.scroll, max_off);
                    }
                    app.draw();
                } else if e.detail == 3 {
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    if let Some(action) = app.hits.at(x, y) {
                        if let Some(p) = action.strip_prefix("track:") {
                            app.open_track_menu(PathBuf::from(p), e.root_x as i32, e.root_y as i32);
                        } else if let Some(i) = action.strip_prefix("view:pl:") {
                            if let Ok(i) = i.parse::<usize>() {
                                app.open_playlist_menu(i, e.root_x as i32, e.root_y as i32);
                            }
                        }
                    }
                    app.draw();
                } else if e.detail == 1 {
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    // v0.0.68: scrollbar gutter before row hits.
                    if app.queue_scrollbar_press(x, y) || app.sidebar_scrollbar_press(x, y) || app.scrollbar_press(x, y) {
                        // handled (drag started or track paged)
                    } else if let Some(action) = app.hits.at(x, y) {
                        if let Some(b) = action.strip_prefix("eqband:") {
                            if let Ok(band) = b.parse::<usize>() {
                                app.eq_drag_begin(band, y);
                            }
                        } else if action == "seek" {
                            let frac = app.seek_frac(x);
                            app.seek_drag = Some(frac);
                            println!("MUSIC_SEEK_DRAG frac={:.3}", frac);
                            app.draw();
                        } else if action == "volume" {
                            let v = app.volume_at(x);
                            app.vol_drag = Some(v);
                            println!("MUSIC_VOLUME_DRAG volume={}", v);
                            app.draw();
                        } else {
                            app.act(&action);
                        }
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
    fn r126_shuffle_cycle_excludes_played() {
        let tracks: Vec<PathBuf> = ["a.mp3", "b.mp3", "c.mp3"].iter().map(PathBuf::from).collect();
        let played: std::collections::HashSet<PathBuf> =
            [PathBuf::from("a.mp3"), PathBuf::from("c.mp3")].into_iter().collect();
        assert_eq!(shuffle_candidates(&tracks, &played), vec![PathBuf::from("b.mp3")]);
        let all: std::collections::HashSet<PathBuf> = tracks.iter().cloned().collect();
        assert!(shuffle_candidates(&tracks, &all).is_empty(), "exhausted cycle must be empty so Repeat Off can stop");
    }

    #[test]
    fn r15_scan_does_not_follow_symlinked_folders() {
        let dir = std::env::temp_dir().join(format!("markhor-r15-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("real")).unwrap();
        std::fs::write(dir.join("real/song.mp3"), b"x").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("real"), dir.join("link")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&dir, dir.join("real/loop")).unwrap();
        let mut out = Vec::new();
        scan_folder(&dir, &mut out, 0);
        assert_eq!(out.len(), 1, "symlinked folders duplicated the library: {:?}", out);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn eq_flat_has_no_filter() {
        assert_eq!(eq_filter(&[0.0; 10]), None);
        let (_, gains) = eq_preset("Flat").unwrap();
        assert_eq!(eq_filter(&gains), None);
    }

    #[test]
    fn eq_bass_booster_filter_shape() {
        let (name, gains) = eq_preset("bass-booster").unwrap();
        assert_eq!(name, "Bass Booster");
        let f = eq_filter(&gains).unwrap();
        // Headroom cut equals the largest boost, then one
        // peaking filter per non-zero band.
        assert!(f.starts_with("volume=-7.0dB,"), "{}", f);
        assert!(f.contains("equalizer=f=32:width_type=o:width=1:g=7.0"), "{}", f);
        assert!(f.contains("equalizer=f=64:width_type=o:width=1:g=6.0"), "{}", f);
        assert!(!f.contains("f=1000"), "zero band omitted: {}", f);
        assert_eq!(f.matches("equalizer=").count(), 7, "{}", f);
    }

    #[test]
    fn eq_cut_only_preset_has_no_headroom() {
        let (_, gains) = eq_preset("Treble Reducer").unwrap();
        let f = eq_filter(&gains).unwrap();
        assert!(!f.contains("volume="), "{}", f);
        assert!(f.contains("equalizer=f=16000:width_type=o:width=1:g=-7.0"), "{}", f);
    }

    #[test]
    fn eq_preset_lookup_and_invalid() {
        assert!(eq_preset("ROCK").is_some());
        assert!(eq_preset("treble_booster").is_some());
        assert!(eq_preset("Custom").is_none());
        assert!(eq_preset("loudness-max").is_none());
        assert!(eq_preset("").is_none());
    }

    #[test]
    fn eq_gains_clamped() {
        let f = eq_filter(&[99.0, -99.0, f64::NAN, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]).unwrap();
        assert!(f.contains("volume=-12.0dB"), "{}", f);
        assert!(f.contains("g=12.0"), "{}", f);
        assert!(f.contains("g=-12.0"), "{}", f);
        assert!(!f.contains("f=125"), "NaN band dropped: {}", f);
    }

    #[test]
    fn eq_drag_gain_math() {
        // Track top=100, height=84 (the shipped token).
        assert_eq!(eq_gain_at_y(100, 100, 84), 12.0);
        assert_eq!(eq_gain_at_y(184, 100, 84), -12.0);
        assert_eq!(eq_gain_at_y(142, 100, 84), 0.0);
        // Dragging past either end clamps, never wraps.
        assert_eq!(eq_gain_at_y(-500, 100, 84), 12.0);
        assert_eq!(eq_gain_at_y(5000, 100, 84), -12.0);
        // 0.5 dB snapping: 10px down from top = 12-2.857 -> 9.0.
        assert_eq!(eq_gain_at_y(110, 100, 84), 9.0);
        assert_eq!(eq_gain_at_y(121, 100, 84), 6.0);
        // Degenerate height never divides by zero.
        assert_eq!(eq_gain_at_y(100, 100, 0), 12.0);
    }

    #[test]
    fn eq_drag_gains_transitions() {
        let flat = [0.0; 10];
        // A motion step changes only the dragged band.
        let g = eq_drag_gains(&flat, 9, 110, 100, 84).unwrap();
        assert_eq!(g[9], 9.0);
        assert!(g[..9].iter().all(|v| *v == 0.0));
        // Same snapped value again: no change, no repaint.
        assert!(eq_drag_gains(&g, 9, 111, 100, 84).is_none());
        // Invalid band is ignored.
        assert!(eq_drag_gains(&flat, 10, 110, 100, 84).is_none());
        // Dragging back to the centre returns to 0 dB.
        assert_eq!(eq_drag_gains(&g, 9, 142, 100, 84).unwrap()[9], 0.0);
    }

    #[test]
    fn seek_drag_frac_math() {
        assert_eq!(seek_frac_at_x(248, 248, 628), 0.0);
        assert_eq!(seek_frac_at_x(876, 248, 628), 1.0);
        assert!((seek_frac_at_x(562, 248, 628) - 0.5).abs() < 0.001);
        // Past either end clamps.
        assert_eq!(seek_frac_at_x(0, 248, 628), 0.0);
        assert_eq!(seek_frac_at_x(5000, 248, 628), 1.0);
        assert_eq!(seek_frac_at_x(248, 248, 0), 0.0);
    }

    #[test]
    fn music_lines_bound_geometry() {
        // Default 900-wide window, sidebar 224,
        // spacing_xl 24, spacing_lg 16, gap 8,
        // slider 120, measured canonical labels
        // elapsed 83 / Volume 100% 85 / heading
        // 78: px=248 pw=628 bx=626. No-backend
        // boxes into pw; Shuffle stays at px+96,
        // elapsed into 88; the slider moves 9 px
        // right of the old bx+84 so "Volume 100%"
        // clears it by the gap (vol_max_w=85,
        // slider_x=719); EQ preset at the old
        // +108 offset, boxed into 504.
        let d = music_lines_geometry(900, 224, 24, 16, 8, 120, 83, 85, &markhor_theme::Metrics::default());
        assert_eq!(d.nobackend_max_w, 628.0);
        assert_eq!((d.elapsed_max_w, d.shuffle_off), (88.0, 96));
        assert_eq!((d.vol_x, d.vol_max_w, d.slider_x), (626, 85.0, 719));
        assert_eq!(eq_lines_geometry(628, 16, 8, 78), (596.0, 108, 504.0));
        // font_size 17 measured labels elapsed
        // 115 / Volume 126 / heading 113: Shuffle
        // shifts to px+123 (EQ ends px+369, a gap
        // before bx=px+378), elapsed fits whole;
        // the volume block shifts 4 px left so
        // the slider still ends at the bar's
        // right edge 876; preset starts after
        // the heading at +137.
        let l = music_lines_geometry(900, 224, 24, 16, 8, 120, 115, 126, &markhor_theme::Metrics::default());
        assert_eq!((l.elapsed_max_w, l.shuffle_off), (115.0, 123));
        assert_eq!((l.vol_x, l.vol_max_w, l.slider_x), (622, 126.0, 756));
        assert_eq!(l.slider_x + 120, 876);
        assert_eq!(eq_lines_geometry(628, 16, 8, 113), (596.0, 137, 475.0));
        // Narrow 320, default labels: pw=48, the
        // no-backend line boxes inside the right
        // margin (248+48=296); v0.0.200 bounded
        // player: title takes the pane, transport
        // shrinks inside it, the clock reserves
        // the pane and the Volume block collapses
        // past it (nothing paints over the
        // sidebar), EQ preset bound clamps to
        // zero inside the 48-wide panel.
        let n = music_lines_geometry(320, 224, 24, 16, 8, 120, 83, 85, &markhor_theme::Metrics::default());
        assert_eq!(n.nobackend_max_w, 48.0);
        assert_eq!((n.elapsed_max_w, n.shuffle_off), (48.0, 96));
        assert_eq!((n.vol_x, n.vol_max_w, n.slider_x, n.slider_w),
                   (304, 0.0, 304, 0));
        assert_eq!((n.title_max_w, n.transport_row, n.transport_x),
                   (48, true, 248));
        assert_eq!(eq_lines_geometry(48, 16, 8, 78), (16.0, 108, 0.0));
        // Degenerate width: bounds clamp at zero,
        // never negative.
        let z = music_lines_geometry(100, 224, 24, 16, 8, 120, 83, 85, &markhor_theme::Metrics::default());
        assert_eq!(z.nobackend_max_w, 0.0);
        assert_eq!(z.elapsed_max_w, 0.0);
        assert!(z.vol_max_w >= 0.0);
    }


    #[test]
    fn music_player_narrow_bounded() {
        // v0.0.200: narrow 480 (pw 208) collapsed
        // the title to 0, painted Prev over the
        // sidebar (transport_x px-42) and the
        // Volume label over the elapsed clock.
        // Now transport takes its own row inside
        // the pane and Volume/slider shrink right
        // of the reserved clock; exact at 900 and
        // at the title boundary.
        let m = markhor_theme::Metrics::default();
        assert_eq!(m.music_player_title_min_width, 80);
        let d = music_lines_geometry(900, 224, 24, 16, 8, 120, 83, 85, &m);
        // Title bound stops before Lyrics (bx-156=470):
        // 470-248-8=214 (round-6; was 374, under the
        // Lyrics/Full buttons).
        assert_eq!((d.title_max_w, d.transport_row, d.transport_x,
                    d.prev_w, d.play_w, d.next_w, d.stop_w),
                   (214, false, 626, 44, 56, 44, 70));
        assert_eq!((d.vol_x, d.slider_x, d.slider_w), (626, 719, 120));
        let l = music_lines_geometry(900, 224, 24, 16, 8, 120, 115, 126, &m);
        assert_eq!((l.title_max_w, l.transport_row, l.transport_x),
                   (214, false, 626));
        assert_eq!((l.vol_x, l.slider_x, l.slider_w), (622, 756, 120));
        // Boundary pw 338 (w 610): title exactly
        // the token (bound is pw-258 since round-6
        // stops it before the transport/Lyrics),
        // geometry exact for transport.
        let b = music_lines_geometry(610, 224, 24, 16, 8, 120, 83, 85, &m);
        assert_eq!((b.title_max_w, b.transport_row, b.transport_x,
                    b.prev_w, b.play_w, b.next_w, b.stop_w),
                   (80, false, 336, 44, 56, 44, 70));
        assert_eq!((b.vol_x, b.slider_x, b.slider_w), (336, 429, 120));
        // Narrow 480 default: title full pane,
        // transport 37/49/37/61 filling the pane,
        // clock 83 reserved, Volume 48 / slider
        // 61 ending at the pane edge 456.
        let n = music_lines_geometry(480, 224, 24, 16, 8, 120, 83, 85, &m);
        assert_eq!((n.title_max_w, n.transport_row, n.transport_x,
                    n.prev_w, n.play_w, n.next_w, n.stop_w),
                   (208, true, 248, 37, 49, 37, 61));
        assert_eq!((n.elapsed_max_w, n.vol_x, n.vol_max_w,
                    n.slider_x, n.slider_w),
                   (83.0, 339, 48.0, 395, 61));
        assert_eq!(n.slider_x + n.slider_w, 456);
        // Narrow 480 font_size 17: clock 115
        // reserved, Volume 40 / slider 37.
        let n = music_lines_geometry(480, 224, 24, 16, 8, 120, 115, 126, &m);
        assert_eq!((n.title_max_w, n.transport_row, n.transport_x),
                   (208, true, 248));
        assert_eq!((n.elapsed_max_w, n.vol_x, n.vol_max_w,
                    n.slider_x, n.slider_w),
                   (115.0, 371, 40.0, 419, 37));
        assert_eq!(n.slider_x + n.slider_w, 456);
        // Invariant sweep: transport and Volume
        // block inside the pane, clock clear of
        // the Volume label, title never hidden
        // while the pane has width.
        for w in (300..=1000).step_by(7) {
            for (elapsed_w, volume_w) in [(83, 85), (115, 126)] {
                let g = music_lines_geometry(w, 224, 24, 16, 8, 120,
                                             elapsed_w, volume_w, &m);
                let px = 248;
                let pw = (w - px - 24).max(0);
                assert!(g.title_max_w >= 80.min(pw), "w={w}");
                assert!(g.transport_x >= px, "w={w}");
                assert!(g.transport_x + g.prev_w + g.play_w
                        + g.next_w + g.stop_w + 24 <= px + pw,
                        "w={w}");
                assert!(g.vol_x >= px + elapsed_w.min(pw)
                        || g.vol_x >= px, "w={w}");
                if pw >= 208 {
                    assert!(g.vol_x >= px + elapsed_w, "w={w}");
                    assert!(g.slider_x + g.slider_w <= px + pw,
                            "w={w}");
                    assert!(g.slider_w >= 37, "w={w}");
                }
            }
        }
    }

    #[test]
    fn music_buttons_sized_geometry() {
        // Default measured labels Shuffle 48 /
        // Repeat: One 83 / EQ 19 / widest preset
        // 102, inset 10, gap 8: old fixed widths
        // already fit, one row (avail 274 at 900
        // wide), preset grid 132x4-per-row, panel
        // 267 (token 266 + spacing_xs margin).
        let d = music_buttons_geometry(274, 628, 8, 10, 48, 83, 19);
        assert_eq!((d.shuffle_w, d.repeat_w, d.eq_w), (78, 108, 44));
        assert_eq!((d.row_w, d.two_row), (246, false));
        assert_eq!(eq_preset_geometry(628, 132, 102, 10, 12, 8, 11),
            (132, 4, 3));
        assert_eq!(eq_panel_height(266, 3, 13, 10, 12, 8, 4, 26, 84), 271); // v0.0.211 bottom pad spacing_sm
        // font_size 17 labels 74/132/31/160: sized
        // widths 94/152/51, row 313 > 243 available
        // beside elapsed + volume, so the bar grows
        // a second row; presets 180 wide wrap to
        // 3 per row / 4 rows, panel grows to 317.
        let l = music_buttons_geometry(243, 628, 8, 10, 74, 132, 31);
        assert_eq!((l.shuffle_w, l.repeat_w, l.eq_w), (94, 152, 51));
        assert_eq!((l.row_w, l.two_row), (313, true));
        assert_eq!(eq_preset_geometry(628, 132, 160, 10, 12, 8, 11),
            (180, 3, 4));
        assert_eq!(eq_panel_height(266, 4, 19, 15, 12, 8, 4, 26, 84), 321);
        // Wide window at font_size 17: the sized
        // row fits on one line again.
        let w = music_buttons_geometry(400, 900, 8, 10, 74, 132, 31);
        assert_eq!((w.row_w, w.two_row), (313, false));
        // Narrow 320 (pw=48) at font_size 17: the
        // second row caps inside pw, shrinking
        // proportionally; preset buttons cap
        // inside the panel insets, 1 per row.
        let n = music_buttons_geometry(-306, 48, 8, 10, 74, 132, 31);
        assert_eq!((n.shuffle_w, n.repeat_w, n.eq_w), (10, 16, 5));
        assert!(n.row_w <= 48 && n.two_row);
        assert_eq!(eq_preset_geometry(48, 132, 160, 10, 12, 8, 11),
            (24, 1, 11));
    }

    #[test]
    fn list_scrollbar_geometry_and_drag_math() {
        // 900x580 window: 7 rows painted of 28, max offset 21,
        // track y=56 h=428, thumb h=107 at the top.
        assert_eq!(list_visible_rows(580, 96, &markhor_theme::Metrics::default()), 7);
        // v0.0.147 grown bar (138): still 7 rows at the
        // large pitch 54 (v0.0.159; was 6 at pitch 58).
        assert_eq!(list_visible_rows(580, 138, &markhor_theme::Metrics::default()), 7);
        assert!(list_scrollbar(900, 580, 96, 7, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(list_scrollbar(900, 580, 96, 3, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = list_scrollbar(900, 580, 96, 28, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (890, 56, 428));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.visible), (56, 107, 21, 7));
        // Grab at the thumb centre (grab=53): no jump, half
        // travel lands near half the rows, ends clamp.
        assert_eq!(list_sb_drag_offset(109, 53, 56, 428, 107, 21), 0);
        assert_eq!(list_sb_drag_offset(269, 53, 56, 428, 107, 21), 10);
        assert_eq!(list_sb_drag_offset(9999, 53, 56, 428, 107, 21), 21);
        assert_eq!(list_sb_drag_offset(-9999, 53, 56, 428, 107, 21), 0);
        assert_eq!(list_sb_drag_offset(269, 53, 56, 428, 107, 0), 0);
        // Thumb at max offset sits at the track end, and a
        // drag from there round-trips.
        let end = list_scrollbar(900, 580, 96, 28, 21, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 56 + 428);
        assert_eq!(list_sb_drag_offset(end.thumb_y + 53, 53, 56, 428, end.thumb_h, 21), 21);
        // Track click: page one screen towards the click, or
        // jump proportionally in position mode.
        assert_eq!(list_sb_click_offset(400, 56, 428, 0, 21, 7, false), 7);
        assert_eq!(list_sb_click_offset(80, 56, 428, 10, 21, 7, false), 3);
        assert_eq!(list_sb_click_offset(270, 56, 428, 0, 21, 7, true), 10);
    }

    #[test]
    fn sidebar_scrollbar_geometry_and_drag_math() {
        // 224x580 sidebar: playlist rows from y=188, 6
        // visible of 28, max offset 22, track h=228,
        // thumb h=48 at the top.
        assert_eq!(sidebar_visible_rows(580, 0, &markhor_theme::Metrics::default()), 6);
        assert!(sidebar_scrollbar(224, 580, 0, 6, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(sidebar_scrollbar(224, 580, 0, 3, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = sidebar_scrollbar(224, 580, 0, 28, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (214, 188, 228));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.visible), (188, 48, 22, 6));
        // Grab at thumb centre (grab=24): no jump, half
        // travel lands at half the rows, ends clamp.
        assert_eq!(list_sb_drag_offset(212, 24, 188, 228, 48, 22), 0);
        assert_eq!(list_sb_drag_offset(302, 24, 188, 228, 48, 22), 11);
        assert_eq!(list_sb_drag_offset(9999, 24, 188, 228, 48, 22), 22);
        assert_eq!(list_sb_drag_offset(-9999, 24, 188, 228, 48, 22), 0);
        let end = sidebar_scrollbar(224, 580, 0, 28, 22, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 188 + 228);
        assert_eq!(list_sb_drag_offset(end.thumb_y + 24, 24, 188, 228, end.thumb_h, 22), 22);
        // Track click pages one visible screen, or jumps.
        assert_eq!(list_sb_click_offset(400, 188, 228, 0, 22, 6, false), 6);
        assert_eq!(list_sb_click_offset(200, 188, 228, 11, 22, 6, false), 5);
        assert_eq!(list_sb_click_offset(302, 188, 228, 0, 22, 6, true), 11);
    }

    #[test]
    fn queue_scrollbar_geometry_and_drag_math() {
        // 980x620, 2 playlists, 16 queued: playlists keep
        // their natural 2 rows, Up Next header y=274,
        // list y=298 h=158, content 512, max offset 354.
        let layout = sidebar_layout(620, 0, 2, 16, &markhor_theme::Metrics::default());
        assert_eq!(layout.pl_visible, 2);
        assert_eq!((layout.queue_header_y, layout.queue_list_y, layout.queue_view_h), (274, 298, 158));
        assert_eq!(queue_max(16, layout.queue_view_h, &markhor_theme::Metrics::default()), 354);
        // No queue: playlist window is the v0.0.69 one.
        assert_eq!(sidebar_layout(620, 0, 28, 0, &markhor_theme::Metrics::default()).pl_visible, sidebar_visible_rows(620, 0, &markhor_theme::Metrics::default()));
        // Everything fits: identical layout, no thumb.
        let fit = sidebar_layout(620, 0, 2, 3, &markhor_theme::Metrics::default());
        assert_eq!((fit.pl_visible, fit.queue_header_y, fit.queue_list_y, fit.queue_view_h), (2, 274, 298, 96));
        assert!(queue_scrollbar(224, fit.queue_list_y, fit.queue_view_h, 3, 0, &markhor_theme::Metrics::default()).is_none());
        // Two hungry lists split the space: neither the
        // playlists nor the queue can starve the other.
        let split = sidebar_layout(620, 0, 28, 16, &markhor_theme::Metrics::default());
        assert_eq!(split.pl_visible, 3);
        assert_eq!((split.queue_header_y, split.queue_list_y, split.queue_view_h), (312, 336, 120));
        assert_eq!(queue_max(16, split.queue_view_h, &markhor_theme::Metrics::default()), 392);
        // A short queue keeps its natural height and the
        // playlists take the rest.
        let short_q = sidebar_layout(620, 0, 28, 2, &markhor_theme::Metrics::default());
        assert_eq!(short_q.queue_view_h, 64);
        assert_eq!(short_q.pl_visible, 4);
        let sb = queue_scrollbar(224, 298, 158, 16, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (214, 298, 158));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.visible), (298, 48, 354, 158));
        // Grab at thumb centre (grab=24): no jump, ends
        // clamp, drag from max round-trips.
        assert_eq!(list_sb_drag_offset(322, 24, 298, 158, 48, 354), 0);
        assert_eq!(list_sb_drag_offset(9999, 24, 298, 158, 48, 354), 354);
        assert_eq!(list_sb_drag_offset(-9999, 24, 298, 158, 48, 354), 0);
        let end = queue_scrollbar(224, 298, 158, 16, 354, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 298 + 158);
        assert_eq!(list_sb_drag_offset(end.thumb_y + 24, 24, 298, 158, end.thumb_h, 354), 354);
        // Track click pages one viewport towards the
        // click, or jumps proportionally in position mode.
        assert_eq!(list_sb_click_offset(310, 298, 158, 354, 354, 158, false), 196);
        assert_eq!(list_sb_click_offset(440, 298, 158, 0, 354, 158, false), 158);
        assert_eq!(list_sb_click_offset(377, 298, 158, 0, 354, 158, true), 177);
    }


    #[test]
    fn sidebar_text_sized_geometry() {
        // Default labels fit the old half-widths:
        // geometry unchanged at the 224 token.
        let d = sidebar_text_geometry(224, 8, 8, 38, 34);
        assert_eq!((d.heading_max_w, d.browse_max_w), (192.0, 184.0));
        assert_eq!((d.rename_w, d.delete_w), (96, 96));
        // font_size 17 labels (measured in proof):
        // Rename sizes past the old half, Delete
        // keeps it, both inside the sidebar.
        let l = sidebar_text_geometry(224, 8, 8, 88, 70);
        assert_eq!((l.rename_w, l.delete_w), (104, 88));
        assert!(12 + l.rename_w + 8 + l.delete_w <= 224 - 12);
        // Narrow sidebar caps proportionally.
        let n = sidebar_text_geometry(120, 8, 8, 88, 70);
        assert!(n.rename_w + n.delete_w <= 120 - 24 - 8);
        assert_eq!((n.heading_max_w, n.browse_max_w), (88.0, 80.0));
        // Status: no growth at default height (old
        // top h-48); a 56 px two-line block grows
        // the form stack by 16 and bottom-aligns
        // clear of the lifted buttons.
        assert_eq!(sidebar_form_extra(19, 8), 0);
        assert_eq!(sidebar_form_extra(56, 8), 16);
        assert_eq!(sidebar_status_y(580, 0, 26, 4, 8, 19), 532);
        assert_eq!(sidebar_status_y(580, 16, 26, 4, 8, 56), 516);
        assert!(516 >= 580 - 84 - 16 + 26);
        // Partition shrinks with the grown stack.
        assert_eq!(sidebar_visible_rows(580, 0, &markhor_theme::Metrics::default()), 6);
        assert_eq!(sidebar_visible_rows(580, 16, &markhor_theme::Metrics::default()), 5);
    }

    #[test]
    fn eq_store_round_trip() {
        // Serialise exactly as save_store does and parse back
        // through the same field logic load_store uses.
        let (_, gains) = eq_preset("Jazz").unwrap();
        let v = serde_json::json!({"eq_preset": "Jazz", "eq_gains": gains});
        let (canon, want) = eq_preset(v["eq_preset"].as_str().unwrap()).unwrap();
        assert_eq!(canon, "Jazz");
        let arr = v["eq_gains"].as_array().unwrap();
        assert_eq!(arr.len(), 10);
        for (i, g) in arr.iter().enumerate() {
            assert_eq!(eq_clamp(g.as_f64().unwrap()), want[i]);
        }
        // Custom gains survive with clamping.
        let v = serde_json::json!({"eq_preset": "Custom",
            "eq_gains": [20.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, -20.0]});
        assert_eq!(v["eq_preset"].as_str().unwrap(), "Custom");
        assert_eq!(eq_clamp(v["eq_gains"][0].as_f64().unwrap()), 12.0);
        assert_eq!(eq_clamp(v["eq_gains"][9].as_f64().unwrap()), -12.0);
    }

    #[test]
    fn music_empty_and_header_geometry() {
        let m = markhor_theme::Metrics::default();
        // Default 900 wide: px=248, pw=628, the
        // 600 px box exact, centred on the pane
        // (was (px+w)/2=574, 12 px right).
        let g = music_empty_geom(248, 628, &m);
        assert_eq!((g.cx, g.w), (562, 600));
        // Narrow 700: pane-bounded (was box
        // 174..774 against the 248..676 pane).
        let g = music_empty_geom(248, 428, &m);
        assert_eq!((g.cx, g.w), (462, 428));
        // Header exact at default, with/without back.
        let hd = header_geom(628, false, &m);
        assert_eq!((hd.heading_max_w, hd.search_off, hd.search_w),
                   (396, 408, 220));
        let hd = header_geom(628, true, &m);
        assert_eq!((hd.heading_max_w, hd.back_off, hd.search_off, hd.search_w),
                   (286, 298, 408, 220));
        // Narrow: field keeps 220, heading bounded;
        // degenerate: heading span reserved, the
        // controls shrink inside the pane (v0.0.199).
        let hd = header_geom(428, false, &m);
        assert_eq!((hd.heading_max_w, hd.search_off, hd.search_w),
                   (196, 208, 220));
        let hd = header_geom(150, true, &m);
        assert_eq!((hd.heading_max_w, hd.back_off, hd.back_w,
                    hd.search_off, hd.search_w),
                   (80, 92, 15, 117, 33));
        assert_eq!(pane_text_w(628, 254), 374);
        assert_eq!(pane_text_w(100, 254), 0);
        // Invariant sweep: box inside the pane,
        // toolbar inside the pane, no negatives.
        for pw in (0..=900).step_by(7) {
            let g = music_empty_geom(248, pw, &m);
            assert!(g.w >= 0 && g.w <= pw.max(0));
            assert!(g.cx - g.w / 2 >= 248);
            assert!(g.cx + g.w / 2 <= 248 + pw.max(0) + 1);
            for back in [false, true] {
                let hd = header_geom(pw, back, &m);
                assert!(hd.heading_max_w >= 0 && hd.search_w >= 0);
                assert!(hd.search_off >= 0);
                assert!(hd.search_off + hd.search_w <= pw.max(0));
                if back {
                    assert!(hd.back_off >= 0, "pw={pw}");
                    assert!(hd.back_off + hd.back_w <= hd.search_off,
                            "pw={pw}");
                }
            }
        }
    }

    #[test]
    fn music_header_narrow_bounded() {
        // v0.0.199: narrow 480 (pw 208) collapsed
        // the view heading to 0 behind a full-pane
        // search field, and the group back button
        // painted at px-12 over the sidebar. Now
        // the heading span is reserved and the
        // controls shrink proportionally inside
        // the pane; exact at 900 and wherever the
        // heading already stayed usable.
        let m = markhor_theme::Metrics::default();
        assert_eq!(m.music_header_heading_min_width, 80);
        let hd = header_geom(628, false, &m);
        assert_eq!((hd.heading_max_w, hd.search_off, hd.search_w),
                   (396, 408, 220));
        let hd = header_geom(628, true, &m);
        assert_eq!((hd.heading_max_w, hd.back_off, hd.back_w,
                    hd.search_off, hd.search_w),
                   (286, 298, 100, 408, 220));
        // Boundary widths stay exact (heading 80).
        let hd = header_geom(312, false, &m);
        assert_eq!((hd.heading_max_w, hd.search_off, hd.search_w),
                   (80, 92, 220));
        let hd = header_geom(422, true, &m);
        assert_eq!((hd.heading_max_w, hd.back_off, hd.back_w,
                    hd.search_off, hd.search_w),
                   (80, 92, 100, 202, 220));
        // Narrow 480: heading visible, search
        // usable, right edge at the pane edge.
        let hd = header_geom(208, false, &m);
        assert_eq!((hd.heading_max_w, hd.search_off, hd.search_w),
                   (80, 92, 116));
        let hd = header_geom(208, true, &m);
        assert_eq!((hd.heading_max_w, hd.back_off, hd.back_w,
                    hd.search_off, hd.search_w),
                   (80, 92, 48, 150, 58));
        // Invariant sweep: heading never hidden
        // while the pane can afford the span,
        // controls inside the pane, no overlap.
        for pw in (0..=900).step_by(7) {
            for back in [false, true] {
                let hd = header_geom(pw, back, &m);
                assert!(hd.heading_max_w >= 0 && hd.search_w >= 0
                        && hd.back_w >= 0, "pw={pw}");
                assert!(hd.search_off >= 0
                        && hd.search_off + hd.search_w <= pw,
                        "pw={pw}");
                if pw >= 208 {
                    assert!(hd.heading_max_w >= 80, "pw={pw}");
                    assert!(hd.search_w >= 58, "pw={pw}");
                }
                if back && pw >= 208 {
                    assert!(hd.back_off >= 92, "pw={pw}");
                    assert!(hd.back_w >= 48, "pw={pw}");
                    assert!(hd.back_off + hd.back_w + 10
                            == hd.search_off, "pw={pw}");
                }
            }
        }
    }
    #[test]
    fn add_open_input_expansion() {
        // Owner verdict 2026-12-30: no way to add music.
        // Files pass by audio extension, folders expand,
        // everything else is counted skipped, dupes merge.
        let dir = std::env::temp_dir().join(format!("mh-music-add-{}", std::process::id()));
        let sub = dir.join("album");
        std::fs::create_dir_all(&sub).unwrap();
        for name in ["a.mp3", "b.FLAC", "notes.txt"] {
            std::fs::write(dir.join(name), b"x").unwrap();
        }
        std::fs::write(sub.join("c.wav"), b"x").unwrap();
        let (tracks, skipped) = expand_audio_inputs(&[
            dir.clone(), dir.join("a.mp3"), dir.join("missing.mp3"),
        ]);
        assert_eq!(tracks.len(), 3, "{:?}", tracks);
        assert_eq!(skipped, 1);
        assert!(is_audio_path(std::path::Path::new("x.M4A")));
        assert!(!is_audio_path(std::path::Path::new("x.mp4")));
        // Merge keeps added tracks outside the scan folders.
        let merged = merge_library(vec![dir.join("a.mp3")], &[sub.join("c.wav"), dir.join("gone.mp3")]);
        assert_eq!(merged.len(), 2);
        // CLI args: flags out, file:// decoded, ~/ expanded.
        let args: Vec<String> = ["markhor-music", "--eq-show", "file:///tmp/a%20b.mp3", "~/Music"]
            .iter().map(|s| s.to_string()).collect();
        let files = file_args(&args);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0], PathBuf::from("/tmp/a b.mp3"));
        assert!(files[1].ends_with("Music"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn scan_progress_cancel() {
        let progress = std::sync::Arc::new(std::sync::Mutex::new((0usize, 0usize)));
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let (tracks, cancelled) = scan_library_progress(&progress, &cancel);
        assert!(cancelled);
        assert!(tracks.is_empty());
    }

}
