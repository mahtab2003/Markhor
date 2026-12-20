// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-player — Player for Markhor (v0.0.10, H1).
//!
//! A QuickTime-style video player: ffplay renders the video in
//! its own window (ffplay has no embed mode — stated honestly in
//! the UI), while this window is the control surface: open a
//! file (argument, or the path field), play/pause (SIGSTOP /
//! SIGCONT like markhor-music), stop, and a seek bar (restart at the
//! target offset). Position and duration come from ffplay's
//! status stream, or — under mpv, whose --no-terminal silences
//! that stream entirely — from mpv's JSON IPC socket
//! (get_property time-pos / duration), the interface mpv
//! documents for other programs.
//! Files opens videos here by default (video mime types are
//! also registered in markhor-player.desktop).

use std::io::{BufRead as _, Read as _, Write as _};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::ConnectionExt as _;

use markhor_appkit::Hits;
use markhor_theme::LiveTheme;

#[derive(Clone, Default)]
struct Store {
    recents: Vec<String>,
    playlist: Vec<String>,
    speed: f64,
    volume: i32,
    fullscreen: bool,
}

fn store_path() -> std::path::PathBuf {
    markhor_core::data_dir().join("player.json")
}

fn load_store() -> Store {
    let v = markhor_appkit::load_json(&store_path());
    let arr = |k: &str| v.get(k).and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
    Store {
        recents: arr("recents"),
        playlist: arr("playlist"),
        speed: v.get("speed").and_then(|x| x.as_f64()).unwrap_or(1.0).clamp(0.25, 3.0),
        volume: v.get("volume").and_then(|x| x.as_i64()).unwrap_or(80).clamp(0, 100) as i32,
        fullscreen: v.get("fullscreen").and_then(|x| x.as_bool()).unwrap_or(false),
    }
}

fn save_store(st: &Store) {
    markhor_appkit::save_json(&store_path(), &serde_json::json!({
        "recents": st.recents, "playlist": st.playlist, "speed": st.speed,
        "volume": st.volume, "fullscreen": st.fullscreen,
    }));
}

fn which(cmd: &str) -> bool {
    Command::new(cmd).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false)
        || Command::new(cmd).arg("-version").stdout(Stdio::null()).stderr(Stdio::null()).status().map(|s| s.success()).unwrap_or(false)
}

/// Backend: mpv when present (embedded subtitle selection,
/// speed, fullscreen), else ffplay (external .srt sidecar only).
fn backend_name() -> &'static str {
    if which("mpv") {
        "mpv"
    } else if which("ffplay") {
        "ffplay"
    } else {
        "none"
    }
}

/// One embedded subtitle stream. Two different numbers name
/// it, and confusing them was the v0.0.57 bug: ffprobe's
/// `index` is the GLOBAL stream index (video 0, audio 1,
/// subtitles 2, 3, ...), while mpv's `--sid` takes mpv's own
/// per-type track ID — 1 for the first subtitle track, 2 for
/// the second (mpv reserves `--ff-sid` for the FFmpeg stream
/// index). Both are kept: stream_index for reporting, mpv_sid
/// for the mpv command line.
#[derive(Clone, Debug, PartialEq)]
struct SubtitleTrack {
    stream_index: i64,
    mpv_sid: i64,
    label: String,
}

/// Pure parse of ffprobe `-show_streams -select_streams s`
/// JSON into subtitle tracks, in ffprobe order. The mpv sid
/// is the 1-based ordinal among subtitle tracks only, never
/// the global stream index.
fn parse_subtitle_tracks(v: &serde_json::Value) -> Vec<SubtitleTrack> {
    let Some(arr) = v.get("streams").and_then(|s| s.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .enumerate()
        .map(|(n, st)| {
            let stream_index = st.get("index").and_then(|i| i.as_i64()).unwrap_or(n as i64);
            let lang = st.get("tags").and_then(|t| t.get("language")).and_then(|l| l.as_str()).unwrap_or("");
            let codec = st.get("codec_name").and_then(|c| c.as_str()).unwrap_or("subtitles");
            SubtitleTrack {
                stream_index,
                mpv_sid: n as i64 + 1,
                label: if lang.is_empty() { format!("Track {} ({})", n + 1, codec) } else { format!("{} ({})", lang, codec) },
            }
        })
        .collect()
}

/// Honest refusal for a LOCAL source that cannot play
/// (2026-12-20 audit S13-241: a corrupt .mkv played,
/// then reported "Finished" at 0:00/0:00 with no error).
/// URLs are not pre-probed (a slow server must not freeze
/// Open); their failure is caught from the backend's exit.
/// None = playable, or ffprobe missing (unknown).
fn unplayable_reason(src: &str) -> Option<String> {
    if src.contains("://") {
        return None;
    }
    let path = std::path::Path::new(src);
    let name = path.file_name().map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| src.to_string());
    if !path.exists() {
        return Some(format!("{} is missing \u{2014} the file was moved or deleted", name));
    }
    let out = Command::new("ffprobe")
        .args(["-v", "quiet", "-print_format", "json", "-show_streams"])
        .arg(src).output();
    let Ok(out) = out else { return None };
    let v: serde_json::Value = serde_json::from_slice(&out.stdout)
        .unwrap_or(serde_json::Value::Null);
    let streams = v.get("streams").and_then(|s| s.as_array()).cloned().unwrap_or_default();
    if streams.is_empty() {
        return Some(format!("Cannot play {} \u{2014} damaged, or not really a media file", name));
    }
    let has_av = streams.iter().any(|s| matches!(
        s.get("codec_type").and_then(|t| t.as_str()), Some("video") | Some("audio")));
    if !has_av {
        return Some(format!("Cannot play {} \u{2014} no video or audio stream in it", name));
    }
    None
}

/// Subtitle streams of a source via ffprobe (empty when the
/// file has none, ffprobe is missing, or it cannot be probed).
fn subtitle_tracks(src: &str) -> Vec<SubtitleTrack> {
    let out = Command::new("ffprobe")
        .args(["-v", "quiet", "-print_format", "json", "-show_streams", "-select_streams", "s"])
        .arg(src)
        .output();
    match out {
        Ok(o) => serde_json::from_slice::<serde_json::Value>(&o.stdout)
            .map(|v| parse_subtitle_tracks(&v))
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// Subtitle selection cycle: Off -> track 0 -> ... -> last
/// track -> Off. No tracks keeps Off.
fn next_sub_sel(sel: Option<usize>, tracks: usize) -> Option<usize> {
    if tracks == 0 {
        return None;
    }
    match sel {
        None => Some(0),
        Some(i) if i + 1 < tracks => Some(i + 1),
        _ => None,
    }
}

/// The mpv command line (without argv[0]). `--sid` carries
/// the per-type mpv track ID; `--no-terminal` silences mpv's
/// terminal status line completely, so position/duration are
/// read over the JSON IPC socket at `ipc_path` instead of
/// being parsed from stderr (which stays empty under mpv).
fn mpv_args(speed: f64, volume: i32, fullscreen: bool, seek: f64, sub: Option<&SubtitleTrack>, ipc_path: &str, src: &str) -> Vec<String> {
    let mut a = vec![
        "--no-terminal".to_string(),
        format!("--input-ipc-server={}", ipc_path),
        format!("--speed={}", speed),
        format!("--volume={}", volume),
    ];
    if fullscreen {
        a.push("--fullscreen".to_string());
    }
    if seek > 0.5 {
        a.push(format!("--start={:.1}", seek));
    }
    match sub {
        Some(t) => a.push(format!("--sid={}", t.mpv_sid)),
        None => a.push("--sid=no".to_string()),
    }
    a.push(src.to_string());
    a
}

/// One JSON IPC get_property request line. request_id 1 is
/// time-pos, 2 is duration (see parse_ipc_response).
fn ipc_request(prop: &str, request_id: i64) -> String {
    format!("{{\"command\":[\"get_property\",\"{}\"],\"request_id\":{}}}\n", prop, request_id)
}

/// Parse one JSON IPC reply line into (request_id, value).
/// Events (no request_id), errors and malformed lines yield
/// None — never an invented position.
fn parse_ipc_response(line: &str) -> Option<(i64, f64)> {
    let v: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    if v.get("error").and_then(|e| e.as_str()) != Some("success") {
        return None;
    }
    let id = v.get("request_id").and_then(|i| i.as_i64())?;
    let data = v.get("data").and_then(|d| d.as_f64()).filter(|d| d.is_finite())?;
    Some((id, data))
}

/// Poll mpv's IPC socket for time-pos/duration into the
/// shared (position, duration) state until mpv exits or the
/// socket closes. Connect retries cover mpv still starting;
/// a read timeout (e.g. SIGSTOP pause) just re-polls.
fn spawn_mpv_ipc(ipc_path: std::path::PathBuf, state: Arc<Mutex<(f64, f64)>>) {
    std::thread::spawn(move || {
        let mut stream = None;
        for _ in 0..50 {
            match std::os::unix::net::UnixStream::connect(&ipc_path) {
                Ok(s) => { stream = Some(s); break; }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
            }
        }
        if let Some(stream) = stream {
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(500)));
            let mut writer = match stream.try_clone() { Ok(w) => w, Err(_) => return };
            let mut reader = std::io::BufReader::new(stream);
            let mut line = String::new();
            loop {
                if writer.write_all(ipc_request("time-pos", 1).as_bytes()).is_err()
                    || writer.write_all(ipc_request("duration", 2).as_bytes()).is_err() {
                    break;
                }
                // Drain replies until both arrive or the read
                // times out; events interleave and are skipped.
                let mut got = 0;
                while got < 2 {
                    line.clear();
                    match reader.read_line(&mut line) {
                        Ok(0) => { got = usize::MAX; break; } // mpv exited
                        Ok(_) => {
                            if let Some((id, val)) = parse_ipc_response(&line) {
                                let mut st = state.lock().unwrap();
                                if id == 1 && val >= 0.0 { st.0 = val; got += 1; }
                                if id == 2 && val > 0.0 { st.1 = val; got += 1; }
                            }
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
                            || e.kind() == std::io::ErrorKind::TimedOut => break,
                        Err(_) => { got = usize::MAX; break; }
                    }
                }
                if got == usize::MAX { break; }
                std::thread::sleep(std::time::Duration::from_millis(250));
            }
        }
        let _ = std::fs::remove_file(&ipc_path);
    });
}

/// Parse one ffplay status segment into (position, duration):
/// the "Duration: HH:MM:SS.xx," header and the periodic
/// "<pos> A-V: ... vq=... aq=..." line. (mpv never emits
/// these — see spawn_mpv_ipc.)
fn parse_ffplay_status(seg: &str, st: &mut (f64, f64)) {
    if let Some(d) = seg.split("Duration: ").nth(1) {
        let d = d.trim().split(',').next().unwrap_or("");
        let parts: Vec<f64> = d.split(':').filter_map(|p| p.parse().ok()).collect();
        if parts.len() == 3 {
            st.1 = parts[0] * 3600.0 + parts[1] * 60.0 + parts[2];
        }
    }
    let first = seg.trim_start().split(' ').next().unwrap_or("");
    if let Ok(v) = first.parse::<f64>() {
        if v >= 0.0 && (seg.contains("A-V:") || seg.contains("vq=") || seg.contains("aq=")) {
            st.0 = v;
        }
    }
}

/// One embedded chapter (ffprobe `-show_chapters`).
#[derive(Clone, Debug, PartialEq)]
struct Chapter {
    start: f64,
    end: f64,
    title: String,
}

/// Pure parse of ffprobe `-show_chapters` JSON: `chapters[]` with
/// `start_time`/`end_time` (strings in ffprobe output; numbers
/// tolerated) and `tags.title`. Entries without a usable start
/// are skipped; untitled chapters fall back to "Chapter N" by
/// their position once sorted by start. Anything malformed or
/// missing yields an empty list — never a panic, never invented
/// chapters.
fn parse_chapters(v: &serde_json::Value) -> Vec<Chapter> {
    let Some(arr) = v.get("chapters").and_then(|c| c.as_array()) else {
        return Vec::new();
    };
    let secs = |c: &serde_json::Value, k: &str| -> Option<f64> {
        let x = c.get(k)?;
        x.as_f64().or_else(|| x.as_str().and_then(|s| s.trim().parse::<f64>().ok()))
            .filter(|s| s.is_finite())
    };
    let mut chapters: Vec<Chapter> = arr
        .iter()
        .filter_map(|c| {
            let start = secs(c, "start_time")?.max(0.0);
            let end = secs(c, "end_time").unwrap_or(start).max(start);
            let title = c
                .get("tags")
                .and_then(|t| t.get("title"))
                .and_then(|t| t.as_str())
                .map(|t| t.trim().replace(['\n', '\r'], " "))
                .unwrap_or_default();
            Some(Chapter { start, end, title })
        })
        .collect();
    chapters.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap_or(std::cmp::Ordering::Equal));
    for (i, c) in chapters.iter_mut().enumerate() {
        if c.title.is_empty() {
            c.title = format!("Chapter {}", i + 1);
        }
    }
    chapters
}

/// Real chapters of a source via ffprobe (empty when the file has
/// none, ffprobe is missing, or the source cannot be probed).
fn probe_chapters(src: &str) -> Vec<Chapter> {
    let out = Command::new("ffprobe")
        .args(["-v", "quiet", "-print_format", "json", "-show_chapters"])
        .arg(src)
        .output();
    match out {
        Ok(o) => serde_json::from_slice::<serde_json::Value>(&o.stdout)
            .map(|v| parse_chapters(&v))
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// Index of the chapter containing `pos` (the last chapter whose
/// start is at or before it), or None before the first chapter.
fn current_chapter(chapters: &[Chapter], pos: f64) -> Option<usize> {
    chapters.iter().rposition(|c| pos + 0.001 >= c.start)
}

/// Prev/next chapter target index. Prev: more than 3s into the
/// current chapter goes to its start, otherwise the previous
/// chapter. Next: the following chapter (the first one when
/// playback is still before it). None when there is nowhere to go.
fn chapter_step(chapters: &[Chapter], pos: f64, dir: i32) -> Option<usize> {
    if chapters.is_empty() {
        return None;
    }
    match current_chapter(chapters, pos) {
        None => (dir > 0).then_some(0),
        Some(cur) => {
            if dir > 0 {
                (cur + 1 < chapters.len()).then_some(cur + 1)
            } else if pos - chapters[cur].start > 3.0 {
                Some(cur)
            } else {
                cur.checked_sub(1)
            }
        }
    }
}

/// Y of the Playlist/Recent/Chapters headings; the lists scene
/// node starts here and the status line owns the bottom 34px.
const LIST_HEADING_Y: i32 = 292;

/// S13-242: headings were pinned at 292 while the path,
/// seek, transport and volume rows above grew with text,
/// so at 20 pt everything stacked into the lists.
fn list_heading_y(m: &markhor_theme::Metrics) -> i32 {
    LIST_HEADING_Y + (m.font_size - 11.0).max(0.0) as i32 * 5
}
fn player_d(m: &markhor_theme::Metrics) -> i32 { (m.font_size - 11.0).max(0.0) as i32 }

/// Geometry of the three list columns, shared by painting, the
/// wheel handler and the scene-version hash so they can never
/// disagree. Columns are the existing layout: 24px margins,
/// 16px gutters, rows starting 22px below the heading with the
/// row rect 3px above the text baseline (at 860x560 with the
/// default 28px row height: col_w=260, text x=24/300/576, row
/// area y=311..526, 7 fully visible rows).
#[derive(Clone, Copy, Debug, PartialEq)]
struct ColumnGeometry {
    col_w: i32,
    /// Text x of each column.
    xs: [i32; 3],
    /// Selection/hit x of each column (8px left of the text).
    clip_xs: [i32; 3],
    /// Top of the first row rect.
    top: i32,
    /// Bottom of the list area (status line starts here).
    bottom: i32,
    row_h: i32,
    step: i32,
    /// Fully visible rows in the row area.
    visible: usize,
}

fn column_geometry(w: i32, h: i32, row_h: i32) -> ColumnGeometry {
    let col_w = ((w - 48 - 32) / 3).max(80);
    let col2_x = 24 + col_w + 16;
    let col3_x = col2_x + col_w + 16;
    let row_h = row_h.max(20);
    let step = row_h + 2;
    let heading_y = LIST_HEADING_Y + (row_h - 28).max(0) * 5;
    let top = heading_y + 22 + (row_h - 28).max(0) * 2 - 3;
    let bottom = (h - 34 - (row_h - 28).max(0)).max(heading_y);
    let area = (bottom - top).max(0);
    // n rows need n*step - 2 px (no gap after the last row).
    let visible = if area >= row_h { ((area + 2) / step) as usize } else { 0 };
    ColumnGeometry {
        col_w,
        xs: [24, col2_x, col3_x],
        clip_xs: [16, col2_x - 8, col3_x - 8],
        top,
        bottom,
        row_h,
        step,
        visible,
    }
}

impl ColumnGeometry {
    /// Height of the painted row area (visible rows + gaps).
    fn rows_h(&self) -> i32 {
        if self.visible > 0 {
            self.visible as i32 * self.step - 2
        } else {
            0
        }
    }

    /// Column under a point (heading through list bottom), for
    /// wheel routing; gutters and the status line scroll nothing.
    fn column_at(&self, x: i32, y: i32) -> Option<usize> {
        if y < self.top - 30 || y >= self.bottom {
            return None;
        }
        (0..3).find(|&c| x >= self.clip_xs[c] && x < self.clip_xs[c] + self.col_w)
    }
}

/// Largest legal scroll offset (in rows) for a list.
fn max_scroll_offset(len: usize, visible: usize) -> usize {
    if visible == 0 {
        0
    } else {
        len.saturating_sub(visible)
    }
}

fn clamp_scroll_offset(offset: usize, len: usize, visible: usize) -> usize {
    offset.min(max_scroll_offset(len, visible))
}

/// Rows actually painted/hit-testable for an offset.
fn visible_range(offset: usize, len: usize, visible: usize) -> std::ops::Range<usize> {
    let start = clamp_scroll_offset(offset, len, visible);
    start..len.min(start + visible)
}

/// Offset that brings `current` into view with the smallest
/// move; an already-visible row keeps the offset (manual scroll
/// is not fought).
fn follow_offset(offset: usize, current: usize, len: usize, visible: usize) -> usize {
    if visible == 0 || current >= len {
        return clamp_scroll_offset(offset, len, visible);
    }
    let offset = clamp_scroll_offset(offset, len, visible);
    let next = if current < offset {
        current
    } else if current >= offset + visible {
        current + 1 - visible
    } else {
        offset
    };
    clamp_scroll_offset(next, len, visible)
}

/// Wheel rows for one notch: 3 rows (contacts/music pattern),
/// signed and scaled by the scroll tokens via `scroll_factor`
/// (natural scrolling, the default, makes button 4 move down
/// the list and button 5 move up, as in Files/Photos). A notch
/// always moves at least one row when scrolling is enabled.
fn wheel_rows(detail: u8, scroll_factor: f64) -> i32 {
    let raw = match detail {
        4 => -3.0,
        5 => 3.0,
        _ => return 0,
    };
    let rows = (raw * scroll_factor).round() as i32;
    if rows == 0 && scroll_factor != 0.0 {
        (raw * scroll_factor).signum() as i32
    } else {
        rows
    }
}

/// Scrollbar thumb (y offset within the track, height), or
/// None when the list fits — the thumb exists only on overflow.
fn scrollbar_thumb(track_h: i32, len: usize, visible: usize, offset: usize, min_thumb: i32) -> Option<(i32, i32)> {
    let max = max_scroll_offset(len, visible);
    if max == 0 || track_h <= 0 {
        return None;
    }
    let thumb_h = ((track_h as f64 * visible as f64 / len as f64) as i32)
        .clamp(min_thumb.min(track_h), track_h);
    let thumb_y = ((track_h - thumb_h) as f64 * offset.min(max) as f64 / max as f64) as i32;
    Some((thumb_y, thumb_h))
}

/// v0.0.66 scrollbar thumb drag for the three list columns:
/// row offset for a pointer that grabbed the thumb
/// `grab_offset` px below its top. Delegates to the shared
/// appkit math (v0.0.65 Files/Photos) in row units, so the
/// grab offset is preserved (no jump; a plain click on the
/// thumb changes nothing) and the thumb tracks 1:1. Pure.
fn sb_drag_offset(pointer_y: i32, grab_offset: i32, track_y: i32, track_h: i32, thumb_h: i32, max_offset: usize) -> usize {
    markhor_appkit::scrollbar_drag_scroll(pointer_y, grab_offset, track_y, track_h, thumb_h, max_offset as i32).max(0) as usize
}

/// v0.0.66 scrollbar track click (the scrollbar_click token):
/// "position" jumps proportionally, "page" pages one visible
/// screen of rows towards the click. Shared appkit math in
/// row units. Pure.
fn sb_click_offset(y: i32, track_y: i32, track_h: i32, current: usize, max_offset: usize, page_rows: usize, position: bool) -> usize {
    markhor_appkit::scrollbar_click_scroll(y, track_y, track_h, current as i32, max_offset as i32, page_rows as i32, position).max(0) as usize
}

/// Track x of a column scrollbar (gutter right of the column,
/// spacing_xs gap, spacing_sm wide), shared by painting and
/// the press hit-test so they can never disagree.
fn scrollbar_track_x(g: &ColumnGeometry, col: usize, w: i32, spacing_xs: i32, spacing_sm: i32) -> i32 {
    (g.clip_xs[col] + g.col_w + spacing_xs).min(w - spacing_sm)
}

/// v0.0.63 seek drag math (mirrors markhor-music v0.0.62): x
/// within the seek track maps to a 0..1 fraction, clamped
/// past either end.
fn seek_frac_at_x(x: i32, px: i32, pw: i32) -> f64 {
    ((x - px) as f64 / pw.max(1) as f64).clamp(0.0, 1.0)
}


/// v0.0.195 bounded Player geometry. Audit:
/// the No Video Open empty state was the last
/// fixed-600 px empty_state caller, centred at
/// w/2, so at narrow 480 the box ran -60..540
/// and the hint clipped at both window edges
/// (at the default 860 cx 430, box 130..730,
/// exact). Neighbour audit at narrow/font 17:
/// the heading painted unbounded toward the
/// Backend label (fixed x w-220, negative
/// under 220 wide), the path field width
/// (w-280) went negative under 280, the
/// transport row ran to x=832 and the
/// subtitles/Restart row to 528, the volume
/// label painted unbounded toward the slider,
/// and name/subtitle/status boxes (w-48) and
/// the seek bar (w-2*spacing_xl) could go
/// negative. Now the empty box is capped at
/// player_empty_max_width and centred on the
/// window (480 box exact-width, cx 240), the
/// heading ellipsises clear of a boxed
/// Backend label, the path row keeps its
/// buttons inside the window while the field
/// shrinks, transport and subtitles rows
/// shrink proportionally inside the window
/// (exact at 860), and neighbour widths clamp
/// at 0. Pure; PLAYER_EMPTY logs it (shown=1
/// only with no source open).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EmptyGeom { cx: i32, cy: i32, w: i32 }

fn player_empty_geom(w: i32, m: &markhor_theme::Metrics) -> EmptyGeom {
    let w = w.max(0);
    // Vertical neighbour (seen in the narrow/
    // font_size 17 proof captures): the hint
    // wraps to two lines and its second line
    // sat on the Playlist/Recent/Chapters
    // headings (LIST_HEADING_Y). Cap cy so a
    // two-line hint bottom clears the headings
    // by spacing_xs (exact cy 186 at default
    // text; 164 at font_size 17).
    let base_cy = 210 - m.spacing_xl;
    let cy_max = (list_heading_y(m) - m.spacing_xs - 36 - m.spacing_md
        - markhor_render::line_height(m, m.heading_font_size).ceil() as i32
        - m.spacing_xs
        - (2.0 * markhor_render::line_height(m, m.font_size)).ceil() as i32)
        .max(0);
    EmptyGeom {
        cx: w / 2,
        cy: base_cy.min(cy_max).max(0),
        w: m.player_empty_max_width.max(0).min(w),
    }
}

/// Seek clock baseline: exact by+16 at
/// default text, lifted at large text so the
/// clock ink clears the transport row (204).
fn seek_clock_y(m: &markhor_theme::Metrics) -> f64 {
    184.0_f64.min(
        204.0 - markhor_render::line_height(m, m.small_font_size) - 2.0)
}

/// Width past a fixed inset, clamped at 0.
fn pane_w(pw: i32, inset: i32) -> i32 { (pw - inset).max(0) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeaderGeom { heading_max: i32, backend_x: i32, backend_w: i32 }

fn header_geom(w: i32, m: &markhor_theme::Metrics) -> HeaderGeom {
    let w = w.max(0);
    let backend_w = (196 + player_d(m) * 10).min(pane_w(w, 48));
    let backend_x = (w - 24 - backend_w).max(0);
    HeaderGeom {
        heading_max: pane_w(backend_x, 24 + m.spacing_sm.max(0)),
        backend_x, backend_w,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PathGeom { field_w: i32, open_x: i32, open_w: i32, add_x: i32, add_w: i32 }

/// Path field + Open + Add to List (exact at
/// 860: field 580, Open 614/104, Add 726/110,
/// right edge 836; at 480 field 200, Open
/// 234, Add 346, right edge 456).
fn path_geom(w: i32, m: &markhor_theme::Metrics) -> PathGeom {
    let w = w.max(0);
    let right = pane_w(w, 24);
    let ws = markhor_appkit::bounded_button_row_gap(
        &[104 + player_d(m) * 5, 110 + player_d(m) * 8], pane_w(right, 24), 8, m);
    let add_x = pane_w(right, ws[1]);
    let open_x = pane_w(add_x, 8 + ws[0]);
    PathGeom {
        field_w: pane_w(open_x, 24 + 10),
        open_x, open_w: ws[0], add_x, add_w: ws[1],
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct RowGeom { xs: Vec<i32>, ws: Vec<i32> }

/// A control row starting at `start` with
/// 8 px gaps, right edge capped at
/// `right_cap` and inside the window; widths
/// shrink proportionally below their natural
/// total (exact while they fit).
fn bounded_row(w: i32, start: i32, right_cap: i32, natural: &[i32],
               m: &markhor_theme::Metrics) -> RowGeom {
    let w = w.max(0);
    let start = start.clamp(0, w);
    let right = right_cap.min(pane_w(w, 24)).max(start);
    let ws = markhor_appkit::bounded_button_row_gap(natural, right - start, 8, m);
    let mut xs = Vec::with_capacity(natural.len());
    let mut x = start;
    for &bw in &ws { xs.push(x.min(w)); x += bw + 8; }
    RowGeom { xs, ws }
}

/// Transport row (exact at 860: xs 24..728,
/// right edge 832).
fn transport_geom(w: i32, m: &markhor_theme::Metrics) -> RowGeom {
    let d = player_d(m);
    bounded_row(w, 24, if d > 0 { w } else { 832 },
        &[64 + d * 2, 104 + d * 5, 84 + d * 4, 64 + d * 2, 118 + d * 8, 110 + d * 7, 104 + d * 8, 104 + d * 8], m)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct VolumeGeom {
    label_max: i32, slider_x: i32, slider_w: i32,
    sub_x: i32, sub_w: i32, restart_x: i32, restart_w: i32,
}

/// Volume label + slider + Subtitles +
/// Restart (exact at 860: label box 78,
/// slider 110/120, Subtitles 240/170,
/// Restart 418/110, right edge 528; at 480
/// the buttons shrink to 127/81 ending 456).
fn volume_geom(w: i32, m: &markhor_theme::Metrics) -> VolumeGeom {
    let w = w.max(0);
    let d = player_d(m);
    let slider_x = (110 + d * 9).min(w);
    let slider_w = m.volume_slider_width.max(0)
        .min(pane_w(pane_w(w, 24), slider_x));
    let row = bounded_row(w, slider_x + m.volume_slider_width.max(0) + 10, if d > 0 { w } else { 528 }, &[170 + d * 10, 110 + d * 6], m);
    VolumeGeom {
        label_max: pane_w(slider_x, 24 + 8),
        slider_x, slider_w,
        sub_x: row.xs[0], sub_w: row.ws[0],
        restart_x: row.xs[1], restart_w: row.ws[1],
    }
}

struct Player {
    conn: markhor_appkit::Conn,
    win: x11rb::protocol::xproto::Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    source: Option<String>, // file path or URL
    playlist: Vec<String>,
    current: Option<usize>, // index into playlist
    recents: Vec<String>,
    child: Option<Child>,
    state: Arc<Mutex<(f64, f64)>>,
    paused: bool,
    backend: &'static str,
    speed: f64,
    volume: i32,
    fullscreen: bool,
    subs: Vec<SubtitleTrack>,
    sub_sel: Option<usize>, // index into subs; None = off
    chapters: Vec<Chapter>,
    path_text: String,
    path_c: usize,
    focus_path: bool,
    edit_anchor: Option<usize>,
    status: String,
    menu: markhor_appkit::ContextMenu,
    clip: markhor_appkit::Clipboard,
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
    /// Row scroll offsets of the three list columns.
    scroll_playlist: usize,
    scroll_recent: usize,
    scroll_chapters: usize,
    /// Chapter the list last auto-followed; follow runs only
    /// when the current chapter changes, so manual wheel
    /// scrolling within a chapter is left alone.
    last_followed_chapter: Option<usize>,
    /// ffplay's clock restarts at 0 after -ss, so its reported
    /// position is relative to the seek point; this base makes
    /// position() absolute (mpv reports absolute, base 0).
    pos_base: f64,
    /// v0.0.63: seek-bar drag preview fraction (None = not
    /// dragging); the seek commits once, on release.
    seek_drag: Option<f64>,
    /// v0.0.64 volume-slider drag preview; commit on release.
    vol_drag: Option<i32>,
    /// v0.0.66 list scrollbar thumb drag in progress:
    /// (column, grab offset within the thumb, track_y,
    /// track_h, thumb_h) captured at press.
    sb_drag: Option<(usize, i32, i32, i32, i32)>,
    /// Last 500ms playback-progress tick (markhor-music pattern).
    last_draw_s: i64,
    // v0.0.195 empty-state geometry log dedupe.
    empty_log: String,
}

impl Player {
    fn save(&self) {
        save_store(&Store {
            recents: self.recents.clone(),
            playlist: self.playlist.clone(),
            speed: self.speed,
            volume: self.volume,
            fullscreen: self.fullscreen,
        });
    }

    fn open_source(&mut self, src: &str, autoplay: bool) {
        self.source = Some(src.to_string());
        self.path_text = src.to_string();
        self.path_c = self.path_text.len();
        self.subs = subtitle_tracks(src);
        self.sub_sel = None;
        self.chapters = probe_chapters(src);
        // New source: chapters start at the top and follow the
        // chapter at position 0 on the next draw; the recents
        // list gains this source at its head.
        self.scroll_chapters = 0;
        self.last_followed_chapter = None;
        self.scroll_recent = 0;
        // A new source starts at 0 with unknown duration until
        // playback reports it (keeps the chapter highlight and
        // seek-bar ticks honest for the new file).
        *self.state.lock().unwrap() = (0.0, 0.0);
        self.pos_base = 0.0;
        self.recents.retain(|r| r != src);
        self.recents.insert(0, src.to_string());
        self.recents.truncate(10);
        if let Some(i) = self.playlist.iter().position(|p| p == src) {
            self.current = Some(i);
        }
        self.save();
        println!("PLAYER_OPEN src={} backend={} subtitles={} chapters={}", src, self.backend, self.subs.len(), self.chapters.len());
        if autoplay {
            self.play(0.0);
        }
    }

    fn step(&mut self, delta: i32) {
        if self.playlist.is_empty() {
            self.status = "Playlist is empty — add the open file or a URL".into();
            return;
        }
        let cur = self.current.unwrap_or(0) as i32;
        let next = (cur + delta).rem_euclid(self.playlist.len() as i32) as usize;
        self.current = Some(next);
        let src = self.playlist[next].clone();
        println!("PLAYER_STEP index={} src={}", next, src);
        self.open_source(&src, true);
    }

    /// Seek to chapter `i` by restarting playback at its start
    /// (the same mechanism as the seek bar).
    fn seek_to_chapter(&mut self, i: usize) {
        let Some(c) = self.chapters.get(i).cloned() else { return };
        // An explicit chapter step/click always brings the
        // target into view immediately, even when it is the
        // chapter already playing. Record it as followed so
        // the position stream restarting at the seek point
        // cannot bounce the list back to chapter 0.
        self.last_followed_chapter = Some(i);
        let g = column_geometry(self.w, self.h, self.theme.metrics.list_row_height);
        if g.visible > 0 {
            let next = follow_offset(self.scroll_chapters, i, self.chapters.len(), g.visible);
            if next != self.scroll_chapters {
                self.scroll_chapters = next;
                println!("PLAYER_SCROLL column=chapters offset={} max={} visible={} total={} reason=follow chapter={}",
                    next, max_scroll_offset(self.chapters.len(), g.visible), g.visible, self.chapters.len(), i);
            }
        }
        println!("PLAYER_CHAPTER index={} start={:.3} title={}", i, c.start, c.title);
        let was_paused = self.paused;
        self.play(c.start);
        if was_paused {
            self.toggle_pause();
        }
        if self.child.is_some() {
            self.status = format!("Chapter {}: {}", i + 1, c.title);
        }
    }

    /// Prev/next chapter (dir -1/+1), with an honest status when
    /// there is no chapter to go to.
    fn step_chapter(&mut self, dir: i32) {
        let (pos, _) = self.position();
        match chapter_step(&self.chapters, pos, dir) {
            Some(i) => self.seek_to_chapter(i),
            None => {
                println!("PLAYER_CHAPTER_NONE dir={} chapters={}", if dir > 0 { "next" } else { "prev" }, self.chapters.len());
                self.status = if self.source.is_none() {
                    "Open a file to use chapters".into()
                } else if self.chapters.is_empty() {
                    "No chapters in this file".into()
                } else if dir > 0 {
                    "No next chapter".into()
                } else {
                    "No previous chapter".into()
                };
            }
        }
    }

    fn play(&mut self, seek: f64) {
        let Some(src) = self.source.clone() else { return };
        self.stop_child();
        if self.backend == "none" {
            self.status = "No player backend — install mpv or ffmpeg (ffplay)".into();
            return;
        }
        if let Some(reason) = unplayable_reason(&src) {
            self.status = reason.clone();
            println!("PLAYER_UNPLAYABLE src={} reason={}", src, reason);
            return;
        }
        let mut ipc_path: Option<std::path::PathBuf> = None;
        let mut cmd = if self.backend == "mpv" {
            static IPC_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let seq = IPC_SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::var_os("XDG_RUNTIME_DIR")
                .map(std::path::PathBuf::from)
                .unwrap_or_else(std::env::temp_dir);
            let path = dir.join(format!("markhor-player-mpv-{}-{}.sock", std::process::id(), seq));
            let _ = std::fs::remove_file(&path);
            let sub = self.sub_sel.and_then(|i| self.subs.get(i));
            let mut c = Command::new("mpv");
            c.args(mpv_args(self.speed, self.volume, self.fullscreen, seek, sub, &path.to_string_lossy(), &src));
            ipc_path = Some(path);
            c
        } else {
            let mut c = Command::new("ffplay");
            c.arg("-autoexit").arg("-loglevel").arg("info");
            if self.fullscreen {
                c.arg("-fs");
            }
            if seek > 0.5 {
                c.arg("-ss").arg(format!("{:.1}", seek));
            }
            c.arg("-volume").arg(self.volume.to_string());
            if (self.speed - 1.0).abs() > 0.01 {
                c.arg("-vf").arg(format!("setpts=PTS/{:.2}", self.speed));
                c.arg("-af").arg(format!("atempo={:.2}", self.speed.clamp(0.5, 2.0)));
            }
            // ffplay cannot select embedded subtitle streams; an
            // external .srt sidecar is burned via the subtitles
            // filter when subtitles are on.
            if self.sub_sel.is_some() {
                let sidecar = std::path::PathBuf::from(&src).with_extension("srt");
                if sidecar.exists() {
                    c.arg("-vf").arg(format!("subtitles={}", sidecar.to_string_lossy().replace(':', "\\:")));
                }
            }
            c.arg(&src);
            c
        };
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        if let Ok(mut child) = cmd.spawn() {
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
                                if text.len() > 8192 {
                                    text = text.split(['\r', '\n']).last().unwrap_or("").to_string();
                                }
                                let mut st = state.lock().unwrap();
                                for seg in text.split(['\r', '\n']) {
                                    parse_ffplay_status(seg, &mut st);
                                }
                            }
                        }
                    }
                });
            }
            if let Some(path) = ipc_path.take() {
                spawn_mpv_ipc(path, self.state.clone());
            }
            self.child = Some(child);
            self.paused = false;
            let dur = self.state.lock().unwrap().1;
            self.pos_base = if self.backend == "ffplay" { seek } else { 0.0 };
            *self.state.lock().unwrap() =
                (if self.backend == "ffplay" { 0.0 } else { seek }, dur);
            self.status = format!("Playing via {} (video in the {} window)", self.backend, self.backend);
            let sid = self.sub_sel.and_then(|i| self.subs.get(i)).map(|t| t.mpv_sid.to_string()).unwrap_or_else(|| "no".into());
            println!("PLAYER_PLAY src={} backend={} sid={} speed={} volume={} fullscreen={}", src, self.backend, sid, self.speed, self.volume, self.fullscreen);
        }
    }

    fn stop_child(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.paused = false;
    }

    fn toggle_pause(&mut self) {
        if let Some(c) = &self.child {
            let sig = if self.paused { "CONT" } else { "STOP" };
            let _ = Command::new("kill").arg(format!("-{}", sig)).arg(c.id().to_string()).status();
            self.paused = !self.paused;
        }
    }

    fn position(&self) -> (f64, f64) {
        let (pos, dur) = *self.state.lock().unwrap();
        (pos + self.pos_base, dur)
    }

    /// Clamp the three column offsets to the current window
    /// and list lengths (resize/list-change safe), and
    /// auto-follow the current chapter when — and only when —
    /// it has changed since the last follow, so playback and
    /// chapter steps bring it into view without fighting
    /// manual wheel scrolling frame after frame.
    fn sync_list_scroll(&mut self) {
        let g = column_geometry(self.w, self.h, self.theme.metrics.list_row_height);
        self.scroll_playlist = clamp_scroll_offset(self.scroll_playlist, self.playlist.len(), g.visible);
        self.scroll_recent = clamp_scroll_offset(self.scroll_recent, self.recents.len(), g.visible);
        self.scroll_chapters = clamp_scroll_offset(self.scroll_chapters, self.chapters.len(), g.visible);
        if g.visible == 0 {
            return;
        }
        let (pos, _) = self.position();
        let cur = current_chapter(&self.chapters, pos);
        if cur != self.last_followed_chapter {
            if let Some(i) = cur {
                let next = follow_offset(self.scroll_chapters, i, self.chapters.len(), g.visible);
                if next != self.scroll_chapters {
                    self.scroll_chapters = next;
                    println!("PLAYER_SCROLL column=chapters offset={} max={} visible={} total={} reason=follow chapter={}",
                        next, max_scroll_offset(self.chapters.len(), g.visible), g.visible, self.chapters.len(), i);
                }
            }
            self.last_followed_chapter = cur;
        }
    }

    /// Mouse wheel over a list column scrolls that column
    /// only (X11 buttons 4/5, scroll tokens via scroll_factor).
    fn wheel(&mut self, x: i32, y: i32, detail: u8) {
        let g = column_geometry(self.w, self.h, self.theme.metrics.list_row_height);
        let Some(col) = g.column_at(x, y) else { return };
        let rows = wheel_rows(detail, self.theme.metrics.scroll_factor());
        let (name, offset, len) = match col {
            0 => ("playlist", &mut self.scroll_playlist, self.playlist.len()),
            1 => ("recent", &mut self.scroll_recent, self.recents.len()),
            _ => ("chapters", &mut self.scroll_chapters, self.chapters.len()),
        };
        *offset = clamp_scroll_offset(
            (*offset as i32 + rows).max(0) as usize, len, g.visible);
        println!("PLAYER_SCROLL column={} offset={} max={} visible={} total={} reason=wheel detail={}",
            name, *offset, max_scroll_offset(len, g.visible), g.visible, len, detail);
        self.draw();
    }

    fn column_state(&self, col: usize) -> (&'static str, usize, usize) {
        match col {
            0 => ("playlist", self.scroll_playlist, self.playlist.len()),
            1 => ("recent", self.scroll_recent, self.recents.len()),
            _ => ("chapters", self.scroll_chapters, self.chapters.len()),
        }
    }

    fn set_column_offset(&mut self, col: usize, offset: usize) {
        match col {
            0 => self.scroll_playlist = offset,
            1 => self.scroll_recent = offset,
            _ => self.scroll_chapters = offset,
        }
    }

    /// v0.0.66 scrollbar press on a list column: a press on
    /// the thumb starts a drag (grab offset preserved, no
    /// jump); a press on the track pages/jumps per the
    /// scrollbar_click token. The thumbs were affordance-only
    /// before (wheel was the only way to scroll). Returns
    /// true when the press landed on a scrollbar, checked
    /// before row hits so the gutter strip cannot be stolen.
    fn scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let m = self.theme.metrics.clone();
        let g = column_geometry(self.w, self.h, m.list_row_height);
        for col in 0..3 {
            let (name, offset, len) = self.column_state(col);
            let max = max_scroll_offset(len, g.visible);
            let Some((thumb_y, thumb_h)) = scrollbar_thumb(g.rows_h(), len, g.visible, offset, m.spacing_xl) else { continue };
            let track_x = scrollbar_track_x(&g, col, self.w, m.spacing_xs, m.spacing_sm);
            if x < track_x - m.spacing_xs || x >= track_x + m.spacing_sm + m.spacing_xs
                || y < g.top || y >= g.top + g.rows_h() {
                continue;
            }
            let thumb_top = g.top + thumb_y;
            if y >= thumb_top && y < thumb_top + thumb_h {
                self.sb_drag = Some((col, y - thumb_top, g.top, g.rows_h(), thumb_h));
                println!("PLAYER_SB_DRAG_BEGIN column={} offset={} max={} grab={}", name, offset, max, y - thumb_top);
            } else {
                let next = sb_click_offset(y, g.top, g.rows_h(), offset, max, g.visible,
                    m.scrollbar_click == "position");
                self.set_column_offset(col, next);
                println!("PLAYER_SB_TRACK column={} offset={} max={}", name, next, max);
            }
            self.draw();
            return true;
        }
        false
    }

    /// v0.0.47: retained-scene draw. Nodes: backdrop /
    /// header (title, backend, path field, Open/Add) /
    /// stage (source, seek bar, transport, volume) /
    /// lists (playlist, recents, chapters) / status.
    /// Path typing repaints the header only; transport and
    /// volume the stage (+status); playlist edits the
    /// lists (+status); playback progress the stage only;
    /// an unchanged frame paints/presents 0. Playback,
    /// probing and the store are untouched.
    fn draw(&mut self) {
        self.sync_list_scroll();
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let gen = self.theme.generation;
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
            let b = Bounds::new(0, 0, w, 96.min(h));
            let ctl = self.ctl_fp(b);
            let head = (self.backend, self.path_text.clone(), self.path_c, self.focus_path);
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(head.0).str(&head.1).u64(head.2 as u64)
                    .bool(head.3).bool(caret && head.3);
            }));
        }
        {
            let b = Bounds::new(0, 96, w, (292 - 96).min((h - 96).max(0)));
            let ctl = self.ctl_fp(b);
            let (pos, dur) = self.position();
            let sub_label = match self.sub_sel.and_then(|i| self.subs.get(i)) {
                Some(t) => t.label.clone(),
                None => "Off".to_string(),
            };
            // v0.0.63: while seek-dragging the bar + clock
            // preview the drag target.
            let shown_pos = match self.seek_drag {
                Some(f) if dur > 0.0 => f * dur,
                _ => pos,
            };
            let frac = if dur > 0.0 { (shown_pos / dur).clamp(0.0, 1.0) } else { 0.0 };
            let ticks: Vec<String> = self.chapters.iter()
                .map(|c| format!("{:.1}", c.start)).collect();
            let stage = (self.source.clone().unwrap_or_default(), self.backend,
                sub_label, self.subs.len(), fmt_t(shown_pos), fmt_t(dur),
                ((w - 2 * m.spacing_xl) as f64 * frac) as i32, ticks.join(";"),
                self.child.is_some() && !self.paused, self.fullscreen,
                self.speed, self.vol_drag.unwrap_or(self.volume), self.sub_sel.is_some(),
                self.seek_drag.map(|f| (f * 1000.0) as i32).unwrap_or(-1));
            specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&stage.0).str(stage.1).str(&stage.2)
                    .u64(stage.3 as u64).str(&stage.4).str(&stage.5)
                    .i32(stage.6).str(&stage.7).bool(stage.8).bool(stage.9)
                    .f64(stage.10).i32(stage.11).bool(stage.12).i32(stage.13);
            }));
        }
        {
            let b = Bounds::new(0, list_heading_y(&m), w, (h - list_heading_y(&m) - 34).max(0));
            let ctl = self.ctl_fp(b);
            let (pos, _) = self.position();
            let chapters: Vec<String> = self.chapters.iter()
                .map(|c| format!("{}|{}", fmt_t(c.start), c.title)).collect();
            let lists = (self.playlist.join(";"),
                self.current.map(|i| i as i64).unwrap_or(-1),
                self.recents.join(";"), chapters.join(";"),
                self.source.is_some(),
                current_chapter(&self.chapters, pos).map(|i| i as i64).unwrap_or(-1),
                self.scroll_playlist, self.scroll_recent, self.scroll_chapters);
            specs.push(base(4, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&lists.0).i64(lists.1).str(&lists.2)
                    .str(&lists.3).bool(lists.4).i64(lists.5)
                    .u64(lists.6 as u64).u64(lists.7 as u64).u64(lists.8 as u64);
            }));
        }
        {
            let b = Bounds::new(0, (h - 34).max(0), w, 34.min(h));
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

    /// v0.0.47 scene: fingerprint of the keyboard-focus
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

    fn draw_body(&mut self, ctx: cairo::Context, m: markhor_theme::Metrics, t: markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        self.hits.clear();
        {
            markhor_render::set(&ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            // v0.0.195: bounded geometry for the
            // empty state and its neighbours
            // (exact at the default 860).
            let eg = player_empty_geom(w, &m);
            let hg = header_geom(w, &m);
            let pg = path_geom(w, &m);
            let tg = transport_geom(w, &m);
            let vg = volume_geom(w, &m);
            let empty_log = format!(
                "shown={} cx={} cy={} w={} win_w={} backend_x={} path_right={} transport_right={} volume_right={} heading_max={}",
                if self.source.is_none() { 1 } else { 0 },
                eg.cx, eg.cy, eg.w, w, hg.backend_x,
                pg.add_x + pg.add_w, tg.xs[7] + tg.ws[7],
                vg.restart_x + vg.restart_w, hg.heading_max);
            if self.empty_log != empty_log {
                println!("PLAYER_EMPTY {}", empty_log);
                self.empty_log = empty_log;
            }
            markhor_appkit::heading_box(&ctx, 24, 16, hg.heading_max, &m, &t, "Player");
            markhor_render::draw_text_box(&ctx, hg.backend_x as f64, 24.0, hg.backend_w as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("Backend: {}", self.backend), false);
            markhor_appkit::text_field(&ctx, &mut self.hits, 24, 58, pg.field_w, &self.path_text, self.path_c, self.focus_path, "Path or URL (https://…)", "field:path", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, pg.open_x, 59, pg.open_w, "Open", false, "open", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, pg.add_x, 59, pg.add_w, "Add to List", false, "playlist:add", &m, &t);
            if let Some(src) = &self.source {
                let name = src.rsplit('/').next().unwrap_or(src).to_string();
                markhor_render::draw_text_box(&ctx, 24.0, 100.0, pane_w(w, 48) as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &name, false);
                let sub_label = match self.sub_sel.and_then(|i| self.subs.get(i)) {
                    Some(t) => t.label.clone(),
                    None => "Off".to_string(),
                };
                markhor_render::draw_text_box(&ctx, 24.0, 128.0, pane_w(w, 48) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &if self.backend == "none" {
                        "No player backend installed \u{2014} install mpv or ffmpeg (ffplay) to play this.".to_string()
                    } else {
                        format!("Video plays in the {} window; this is the remote. Subtitles: {} ({} tracks)", self.backend, sub_label, self.subs.len())
                    }, false);
                let (pos, dur) = self.position();
                // v0.0.63: while seek-dragging the bar +
                // clock preview the drag target; the seek
                // itself happens once, on release. Track
                // geometry from the spacing_xl token.
                let shown_pos = match self.seek_drag {
                    Some(f) if dur > 0.0 => f * dur,
                    _ => pos,
                };
                let bx = m.spacing_xl as f64;
                let bw = pane_w(w, 2 * m.spacing_xl) as f64;
                let by = 168.0;
                markhor_render::fill_rounded(&ctx, bx, by, bw, 8.0, m.radius_xs, t.colors.c(&t.colors.border));
                if dur > 0.0 {
                    let frac = match self.seek_drag {
                        Some(f) => f,
                        None => (pos / dur).clamp(0.0, 1.0),
                    };
                    markhor_render::fill_rounded(&ctx, bx, by, bw * frac, 8.0, m.radius_xs, t.colors.c(&t.colors.accent));
                    // Chapter tick marks across the seek bar.
                    for c in &self.chapters {
                        if c.start > 0.0 && c.start < dur {
                            let tx = bx + bw * (c.start / dur);
                            markhor_render::fill_rounded(&ctx, tx - 1.0, by - 2.0, 2.0, 12.0, m.radius_xs, t.colors.c(&t.colors.text));
                        }
                    }
                }
                self.hits.push_kind(m.spacing_xl, 160, pane_w(w, 2 * m.spacing_xl), 24, "seek", markhor_appkit::HitKind::DividerV);
                markhor_render::draw_text(&ctx, bx, seek_clock_y(&m), &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("{} / {}", fmt_t(shown_pos), fmt_t(dur)));
                let ty = 204 + player_d(&m) * 2;
                let vy = ty + m.button_height + 8;
                // Transport row.
                markhor_appkit::button(&ctx, &mut self.hits, tg.xs[0], ty, tg.ws[0], "|‹", false, "prev", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, tg.xs[1], ty, tg.ws[1], if self.child.is_some() && !self.paused { "Pause" } else { "Play" }, true, "playpause", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, tg.xs[2], ty, tg.ws[2], "Stop", false, "stop", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, tg.xs[3], ty, tg.ws[3], "›|", false, "next", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, tg.xs[4], ty, tg.ws[4], if self.fullscreen { "Exit Full" } else { "Fullscreen" }, self.fullscreen, "fullscreen", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, tg.xs[5], ty, tg.ws[5], &format!("Speed {}×", self.speed), false, "speed", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, tg.xs[6], ty, tg.ws[6], "‹ Chapter", false, "chapter:prev", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, tg.xs[7], ty, tg.ws[7], "Chapter ›", false, "chapter:next", &m, &t);
                // Volume + subtitles row. v0.0.64: macOS-style
                // volume slider (drag, live preview, commit on
                // release) replaces the +/- step buttons; menu
                // Volume Up/Down remain.
                let shown_vol = self.vol_drag.unwrap_or(self.volume);
                markhor_render::draw_text_box(&ctx, 24.0, (vy + 6) as f64, vg.label_max as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("Volume {}%", shown_vol), false);
                markhor_appkit::volume_slider_w(&ctx, &mut self.hits, vg.slider_x, vy, shown_vol, vg.slider_w, &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, vg.sub_x, vy, vg.sub_w, &format!("Subtitles: {}", sub_label), self.sub_sel.is_some(), "subtitles", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, vg.restart_x, vy, vg.restart_w, "Restart", false, "restart", &m, &t);
            } else {
                // v0.0.49: centred a spacing_xl higher — at
                // 210 the hint line sat on the Playlist/
                // Recent/Chapters headings (ly = 292).
                markhor_appkit::empty_state_w(&ctx, &mut self.icons, "multimedia-video-player", "No Video Open", "Open a file or URL above, or pick from Recents below.", eg.cx as f64, eg.cy as f64, eg.w as f64, &m, &t);
            }
            // Playlist / Recent / Chapters: three equal columns
            // (24px margins, 16px gutters; at 860 wide each column
            // is 260px: x = 24, 300, 576). Each column scrolls
            // independently by row offset: only visible rows are
            // painted, clipped to the column row area so nothing
            // paints over the headings or status line, and only
            // visible rows get hit rects. A scrollbar track/thumb
            // sits in the gutter, only when the list overflows.
            let ly = list_heading_y(&m);
            let g = column_geometry(w, h, m.list_row_height);
            let (col_w, row_h) = (g.col_w, g.row_h);
            let (col2_x, col3_x) = (g.xs[1], g.xs[2]);
            markhor_render::draw_text(&ctx, 24.0, ly as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), &format!("Playlist ({})", self.playlist.len()));
            markhor_render::draw_text(&ctx, col2_x as f64, ly as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "Recent");
            markhor_render::draw_text(&ctx, col3_x as f64, ly as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), &format!("Chapters ({})", self.chapters.len()));
            // Scrollbar affordance (Files/Photos token pattern:
            // spacing_sm wide, radius_xs corners, border track,
            // text_secondary thumb), in the gutter right of the
            // column so it never covers row text or hits.
            let scrollbar = |col: usize, len: usize, offset: usize| {
                if let Some((thumb_y, thumb_h)) = scrollbar_thumb(g.rows_h(), len, g.visible, offset, m.spacing_xl) {
                    let track_x = scrollbar_track_x(&g, col, w, m.spacing_xs, m.spacing_sm);
                    markhor_render::fill_rounded(&ctx, track_x as f64, g.top as f64, m.spacing_sm as f64, g.rows_h() as f64, m.radius_xs, t.colors.c(&t.colors.border).with_alpha(0.35));
                    markhor_render::fill_rounded(&ctx, track_x as f64, (g.top + thumb_y) as f64, m.spacing_sm as f64, thumb_h as f64, m.radius_xs, t.colors.c(&t.colors.text_secondary).with_alpha(0.75));
                }
            };
            if self.playlist.is_empty() {
                markhor_render::draw_text_multiline(&ctx, 24.0, (g.top + 2) as f64, (col_w - 8) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Empty — Add to List queues a file or URL", 3, false);
            }
            ctx.save().unwrap();
            ctx.rectangle(g.clip_xs[0] as f64, g.top as f64, col_w as f64, g.rows_h() as f64);
            ctx.clip();
            let range = visible_range(self.scroll_playlist, self.playlist.len(), g.visible);
            for i in range.clone() {
                let item = &self.playlist[i];
                let y = g.top + 3 + (i - range.start) as i32 * g.step;
                if self.current == Some(i) {
                    markhor_render::fill_rounded(&ctx, 16.0, y as f64 - 3.0, col_w as f64, row_h as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(0.4));
                }
                let name = item.rsplit('/').next().unwrap_or(item);
                markhor_render::draw_text_box_vcenter(&ctx, 24.0, (y - 3) as f64, (col_w - 40) as f64, row_h as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), name, false);
                markhor_render::draw_text_box_vcenter(&ctx, (24 + col_w - 34) as f64, (y - 3) as f64, 26.0, row_h as f64, &m.font_family, m.font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text_secondary), "×", true);
                self.hits.push(24 + col_w - 36, y - 3, 30, row_h, &format!("playlist:remove:{}", i));
                self.hits.push(16, y - 3, col_w - 44, row_h, &format!("playlist:play:{}", i));
            }
            ctx.restore().unwrap();
            scrollbar(0, self.playlist.len(), self.scroll_playlist);
            ctx.save().unwrap();
            ctx.rectangle(g.clip_xs[1] as f64, g.top as f64, col_w as f64, g.rows_h() as f64);
            ctx.clip();
            let range = visible_range(self.scroll_recent, self.recents.len(), g.visible);
            for i in range.clone() {
                let item = &self.recents[i];
                let y = g.top + 3 + (i - range.start) as i32 * g.step;
                let name = item.rsplit('/').next().unwrap_or(item);
                markhor_render::draw_text_box_vcenter(&ctx, col2_x as f64, (y - 3) as f64, (col_w - 16) as f64, row_h as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), name, false);
                self.hits.push(col2_x - 8, y - 3, col_w, row_h, &format!("recent:{}", i));
            }
            ctx.restore().unwrap();
            scrollbar(1, self.recents.len(), self.scroll_recent);
            // Chapters of the open source; clicking a row seeks.
            if self.chapters.is_empty() {
                let hint = if self.source.is_some() { "No chapters in this file" } else { "Open a file to see its chapters" };
                markhor_render::draw_text_multiline(&ctx, col3_x as f64, (g.top + 2) as f64, (col_w - 8) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), hint, 3, false);
            } else {
                let (pos, _) = self.position();
                let cur = current_chapter(&self.chapters, pos);
                ctx.save().unwrap();
                ctx.rectangle(g.clip_xs[2] as f64, g.top as f64, col_w as f64, g.rows_h() as f64);
                ctx.clip();
                let range = visible_range(self.scroll_chapters, self.chapters.len(), g.visible);
                for i in range.clone() {
                    let c = &self.chapters[i];
                    let y = g.top + 3 + (i - range.start) as i32 * g.step;
                    if cur == Some(i) {
                        markhor_render::fill_rounded(&ctx, (col3_x - 8) as f64, y as f64 - 3.0, col_w as f64, row_h as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(0.4));
                    }
                    let label = format!("{}  {}", fmt_t(c.start), c.title);
                    markhor_render::draw_text_box_vcenter(&ctx, col3_x as f64, (y - 3) as f64, (col_w - 16) as f64, row_h as f64, &m.font_family, m.font_size, if cur == Some(i) { markhor_render::Weight::Semibold } else { markhor_render::Weight::Normal }, t.colors.c(&t.colors.text), &label, false);
                    self.hits.push(col3_x - 8, y - 3, col_w, row_h, &format!("chapter:{}", i));
                }
                ctx.restore().unwrap();
                scrollbar(2, self.chapters.len(), self.scroll_chapters);
            }
            markhor_render::draw_text_box(&ctx, 24.0, (h - 24) as f64, pane_w(w, 48) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.status, false);
            markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        }
    }

    /// v0.0.64: commit a volume exactly once (release of a
    /// drag, plain click, or menu +/-): persist + restart in
    /// place preserving position/paused.
    fn set_volume(&mut self, v: i32) {
        self.volume = v.clamp(0, 100);
        self.save();
        println!("PLAYER_VOLUME volume={} paused={}", self.volume, self.paused);
        self.status = format!("Volume {}%", self.volume);
        self.restart_in_place();
        self.draw();
    }

    fn restart_in_place(&mut self) {
        if self.child.is_some() {
            let (pos, _) = self.position();
            let was_paused = self.paused;
            self.play(pos);
            if was_paused {
                self.toggle_pause();
            }
        }
    }

    /// v0.0.63 seek drag geometry (shared press/motion/
    /// release): track x/width from the spacing_xl token.
    fn seek_frac(&self, x: i32) -> f64 {
        let px = self.theme.metrics.spacing_xl;
        seek_frac_at_x(x, px, self.w - 2 * px)
    }

    /// Commit a seek exactly once (release of a drag, or a
    /// plain click = zero-length drag), preserving paused.
    fn seek_to(&mut self, frac: f64) {
        let (_, dur) = self.position();
        if dur > 0.0 && self.source.is_some() {
            let was_paused = self.paused;
            self.play(frac * dur);
            if was_paused {
                self.toggle_pause();
            }
            println!("PLAYER_SEEK frac={:.3} position={:.1} duration={:.1} paused={}",
                frac, frac * dur, dur, self.paused);
        }
        self.draw();
    }

    fn act(&mut self, action: &str, _click_x: i32) {
        if action == "about" {
            markhor_core::apps::launch(&["markhor-settings".into(), "--about-app".into(), "markhor-player".into()]);
            return;
        }
        if action.starts_with("edit:") {
            self.edit_action(action);
            self.draw();
            return;
        }
        if let Some(i) = action.strip_prefix("playlist:play:") {
            if let Some(src) = i.parse::<usize>().ok().and_then(|i| self.playlist.get(i).cloned()) {
                self.current = i.parse().ok();
                self.open_source(&src, true);
            }
            self.draw();
            return;
        }
        if let Some(i) = action.strip_prefix("playlist:remove:") {
            if let Ok(i) = i.parse::<usize>() {
                if i < self.playlist.len() {
                    self.playlist.remove(i);
                    self.save();
                    println!("PLAYER_PLAYLIST_REMOVE index={} remaining={}", i, self.playlist.len());
                    self.status = "Removed from playlist".into();
                }
            }
            self.draw();
            return;
        }
        if action == "chapter:prev" || action == "chapter:next" {
            self.step_chapter(if action == "chapter:next" { 1 } else { -1 });
            self.draw();
            return;
        }
        if let Some(i) = action.strip_prefix("chapter:") {
            if let Ok(i) = i.parse::<usize>() {
                self.seek_to_chapter(i);
            }
            self.draw();
            return;
        }
        if let Some(i) = action.strip_prefix("recent:") {
            if let Some(src) = i.parse::<usize>().ok().and_then(|i| self.recents.get(i).cloned()) {
                self.path_text = src.clone();
                self.path_c = self.path_text.len();
                self.open_source(&src, true);
            }
            self.draw();
            return;
        }
        match action {
            "field:path" => self.focus_path = true,
            "open" => {
                let src = self.path_text.trim().to_string();
                if src.starts_with("http://") || src.starts_with("https://") || src.starts_with("file://") {
                    self.open_source(&src, true);
                } else if std::path::Path::new(&src).is_file() {
                    self.open_source(&src, true);
                } else {
                    self.status = format!("Not a file or URL: {}", src);
                }
            }
            "playlist:add" => {
                let src = self.path_text.trim().to_string();
                if src.is_empty() {
                    self.status = "Type a path or URL first".into();
                } else {
                    if !self.playlist.contains(&src) {
                        self.playlist.push(src.clone());
                    }
                    self.save();
                    println!("PLAYER_PLAYLIST_ADD src={} playlist={}", src, self.playlist.len());
                    self.status = format!("Playlist: {} items", self.playlist.len());
                }
            }
            "playlist:clear" => {
                self.playlist.clear();
                self.current = None;
                self.save();
                self.status = "Playlist cleared".into();
            }
            "recents:clear" => {
                self.recents.clear();
                self.save();
                self.status = "Recents cleared".into();
            }
            "playpause" => {
                if self.child.is_some() {
                    self.toggle_pause();
                } else {
                    self.play(0.0);
                }
            }
            "stop" => {
                self.stop_child();
                self.status = "Stopped".into();
            }
            "restart" => self.play(0.0),
            "next" => self.step(1),
            "prev" => self.step(-1),
            "fullscreen" => {
                self.fullscreen = !self.fullscreen;
                self.save();
                println!("PLAYER_FULLSCREEN on={}", self.fullscreen);
                self.status = if self.fullscreen { "Fullscreen on (applies to playback window)".into() } else { "Fullscreen off".into() };
                self.restart_in_place();
            }
            "speed" => {
                let speeds = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
                let cur = speeds.iter().position(|x| (x - self.speed).abs() < 0.01).unwrap_or(2);
                self.speed = speeds[(cur + 1) % speeds.len()];
                self.save();
                println!("PLAYER_SPEED speed={}", self.speed);
                self.status = format!("Speed {}×", self.speed);
                self.restart_in_place();
            }
            "vol:+" | "vol:-" => {
                self.set_volume(self.volume + if action == "vol:+" { 10 } else { -10 });
            }
            "subtitles" => {
                if self.subs.is_empty() {
                    self.status = "No subtitle tracks in this file".into();
                } else {
                    self.sub_sel = next_sub_sel(self.sub_sel, self.subs.len());
                    let label = self.sub_sel.and_then(|i| self.subs.get(i)).map(|t| t.label.clone()).unwrap_or_else(|| "Off".into());
                    println!("PLAYER_SUBTITLES sel={:?} label={} backend={}", self.sub_sel, label, self.backend);
                    self.status = if self.backend == "ffplay" && self.sub_sel.is_some() {
                        format!("Subtitles {} — ffplay shows an external .srt sidecar only; mpv selects embedded tracks", label)
                    } else {
                        format!("Subtitles: {}", label)
                    };
                    self.restart_in_place();
                }
            }
            // v0.0.63/64: handled with coordinates in the
            // event loop (press starts a drag, release commits).
            "seek" | "volume" => {}
            _ => {}
        }
        self.draw();
    }

    fn open_player_menu(&mut self, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        let mut items = Vec::new();
        if self.source.is_some() {
            items.push(MenuItem::new(if self.paused { "Play" } else { "Pause" }, "ctx:playpause"));
            items.push(MenuItem::new("Stop", "ctx:stop"));
            items.push(MenuItem::new("Next", "ctx:next"));
            items.push(MenuItem::new("Previous", "ctx:prev"));
            items.push(MenuItem::new("Next Chapter", "ctx:chapter:next"));
            items.push(MenuItem::new("Previous Chapter", "ctx:chapter:prev"));
            items.push(MenuItem::separator());
            items.push(MenuItem::new("Add to Playlist", "ctx:add-list"));
            items.push(MenuItem::new("Fullscreen", "ctx:fullscreen"));
            items.push(MenuItem::new("Subtitles", "ctx:subtitles"));
            items.push(MenuItem::separator());
            items.push(MenuItem::new("Copy Source", "ctx:copy-path"));
        } else {
            items.push(MenuItem::new("Open File or URL", "ctx:open"));
        }
        self.menu.open(&self.conn, x, y, items);
        println!("PLAYER_MENU source={}", self.source.clone().unwrap_or_default());
    }

    fn player_menu_action(&mut self, action: &str) {
        match action {
            "ctx:playpause" => self.act("playpause", 0),
            "ctx:stop" => self.act("stop", 0),
            "ctx:next" => self.act("next", 0),
            "ctx:prev" => self.act("prev", 0),
            "ctx:chapter:next" => self.act("chapter:next", 0),
            "ctx:chapter:prev" => self.act("chapter:prev", 0),
            "ctx:fullscreen" => self.act("fullscreen", 0),
            "ctx:subtitles" => self.act("subtitles", 0),
            "ctx:add-list" => {
                if let Some(src) = self.source.clone() {
                    self.path_text = src;
                    self.act("playlist:add", 0);
                }
            }
            "ctx:open" => {
                self.focus_path = true;
                self.draw();
            }
            "ctx:copy-path" => {
                if let Some(src) = self.source.clone() {
                    self.clip.set_text(&self.conn, &src);
                    println!("PLAYER_COPY kind=source value={}", src);
                    self.status = "Source copied".into();
                }
            }
            _ => {}
        }
        self.draw();
    }

    fn edit_action(&mut self, action: &str) {
        if !self.focus_path {
            if action == "edit:copy" {
                if let Some(src) = &self.source {
                    self.clip.set_text(&self.conn, src);
                    self.status = "Source copied".into();
                }
            }
            return;
        }
        let sel = self.edit_anchor.map(|a| (a.min(self.path_c), a.max(self.path_c))).filter(|(a, b)| a != b);
        match action {
            "edit:select-all" => { self.edit_anchor = Some(0); self.path_c = self.path_text.len(); }
            "edit:copy" => {
                let t = match sel { Some((a, b)) => self.path_text[a..b].to_string(), None => self.path_text.clone() };
                self.clip.set_text(&self.conn, &t);
            }
            "edit:cut" => {
                let (a, b) = sel.unwrap_or((0, self.path_text.len()));
                let t = self.path_text[a..b].to_string();
                self.clip.set_text(&self.conn, &t);
                self.path_text.replace_range(a..b, "");
                self.path_c = a;
                self.edit_anchor = None;
            }
            "edit:paste" => {
                if let Some(t) = self.clip.get_text(&self.conn) {
                    let t = t.replace('\n', " ");
                    if let Some((a, b)) = sel {
                        self.path_text.replace_range(a..b, &t);
                        self.path_c = a + t.len();
                    } else {
                        self.path_text.insert_str(self.path_c, &t);
                        self.path_c += t.len();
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
                        println!("FOCUS app=player action={}", a);
                        if kind == markhor_appkit::HitKind::TextField { self.act(&a, 0); } else { self.focus_path = false; self.draw(); }
                    }
                    markhor_appkit::FocusKey::Activate(a) => {
                        println!("CONTROL_ACTIVATE app=player action={}", a);
                        self.act(&a, 0);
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
                    'o' => { self.focus_path = true; self.draw(); }
                    'a' => { self.edit_action("edit:select-all"); self.draw(); }
                    'c' => { self.edit_action("edit:copy"); self.draw(); }
                    'x' => { self.edit_action("edit:cut"); self.draw(); }
                    'v' => { self.edit_action("edit:paste"); self.draw(); }
                    'q' => { self.stop_child(); std::process::exit(0); }
                    _ => {}
                }
            }
            return;
        }
        if self.focus_path {
            if key == markhor_appkit::Key::Enter {
                self.act("open", 0);
                return;
            }
            if key == markhor_appkit::Key::Escape {
                self.focus_path = false;
                self.draw();
                return;
            }
            self.edit_anchor = None;
            if markhor_appkit::edit_line(&mut self.path_text, &mut self.path_c, &key) {
                self.draw();
            }
            return;
        }
        match key {
            markhor_appkit::Key::Char(' ') => self.act("playpause", 0),
            markhor_appkit::Key::Char('f') => self.act("fullscreen", 0),
            markhor_appkit::Key::Right => self.act("next", 0),
            markhor_appkit::Key::Left => self.act("prev", 0),
            markhor_appkit::Key::Up => self.act("vol:+", 0),
            markhor_appkit::Key::Down => self.act("vol:-", 0),
            _ => {}
        }
    }
}

fn fmt_t(s: f64) -> String {
    let s = s.max(0.0).round() as i64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn cli(args: &[String]) -> bool {
    let mut st = load_store();
    match args.get(1).map(|a| a.as_str()) {
        Some("--backend") => {
            println!("PLAYER_BACKEND {}", backend_name());
            true
        }
        Some("--add-playlist") if args.len() >= 3 => {
            for a in &args[2..] {
                if !st.playlist.contains(a) {
                    st.playlist.push(a.clone());
                }
            }
            save_store(&st);
            println!("PLAYER_PLAYLIST_OK playlist={}", st.playlist.join(","));
            true
        }
        Some("--set-speed") if args.len() == 3 => {
            st.speed = args[2].parse::<f64>().unwrap_or(1.0).clamp(0.25, 3.0);
            save_store(&st);
            println!("PLAYER_SPEED speed={}", st.speed);
            true
        }
        Some("--set-volume") if args.len() == 3 => {
            st.volume = args[2].parse::<i32>().unwrap_or(80).clamp(0, 100);
            save_store(&st);
            println!("PLAYER_VOLUME volume={}", st.volume);
            true
        }
        Some("--set-fullscreen") if args.len() == 3 => {
            st.fullscreen = args[2] == "on";
            save_store(&st);
            println!("PLAYER_FULLSCREEN on={}", st.fullscreen);
            true
        }
        Some("--subtitles") if args.len() == 3 => {
            let tracks = subtitle_tracks(&args[2]);
            for t in &tracks {
                println!("PLAYER_SUBTITLE_TRACK index={} sid={} label={}", t.stream_index, t.mpv_sid, t.label);
            }
            println!("PLAYER_SUBTITLES_OK tracks={} backend={}", tracks.len(), backend_name());
            true
        }
        Some("--chapters") if args.len() == 3 => {
            let chapters = probe_chapters(&args[2]);
            for (i, c) in chapters.iter().enumerate() {
                println!("PLAYER_CHAPTER index={} start={:.3} end={:.3} title={}", i, c.start, c.end, c.title);
            }
            println!("PLAYER_CHAPTERS_OK chapters={}", chapters.len());
            true
        }
        Some("--recents") => {
            for r in &st.recents {
                println!("PLAYER_RECENT {}", r);
            }
            println!("PLAYER_RECENTS_OK count={}", st.recents.len());
            true
        }
        _ => false,
    }
}


/// 2026-12-20 audit S13-242: at 520x380 (and 640x420) with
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
    (mix(680, 1040), mix(520, 650))
}

fn window_size() -> markhor_appkit::WindowSize {
    let (mw, mh) = window_min();
    markhor_appkit::WindowSize::new(mw, mh)
}

fn main() {
    // Stop the media child on WM_DELETE (appkit).
    markhor_appkit::manual_close();
    let args: Vec<String> = std::env::args().collect();
    if cli(&args) {
        return;
    }
    let src_arg = args.get(1).cloned().filter(|a| {
        a.starts_with("http://") || a.starts_with("https://") || a.starts_with("file://") || std::path::Path::new(a).is_file()
    });
    let (conn, win, w, h) = markhor_appkit::open_window_sized("markhor-player", "Player", "MARKHOR_PLAYER_GEOMETRY", (140, 80, 820, 540), window_size());
    let theme = LiveTheme::new();
    let backend = backend_name();
    let store = load_store();
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let mut app = Player {
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        conn,
        win,
        w,
        h,
        theme,
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        source: None,
        playlist: store.playlist,
        current: None,
        recents: store.recents,
        child: None,
        state: Arc::new(Mutex::new((0.0, 0.0))),
        paused: false,
        backend,
        speed: store.speed,
        volume: store.volume,
        fullscreen: store.fullscreen,
        subs: Vec::new(),
        sub_sel: None,
        chapters: Vec::new(),
        path_text: src_arg.clone().unwrap_or_default(),
        path_c: 0,
        focus_path: false,
        edit_anchor: None,
        status: String::new(),
        menu,
        clip,
        scene: markhor_render::scene::Scene::new(),
        hits_painted: false,
        scroll_playlist: 0,
        scroll_recent: 0,
        scroll_chapters: 0,
        last_followed_chapter: None,
        pos_base: 0.0,
        seek_drag: None,
        vol_drag: None,
        sb_drag: None,
        last_draw_s: 0,
        empty_log: String::new(),
    };
    app.path_c = app.path_text.len();
    if let Some(src) = &src_arg {
        app.open_source(src, false);
    }
    app.draw();
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![
            ("Open File or URL".into(), "open".into()),
            ("Add to Playlist".into(), "playlist:add".into()),
            ("Clear Playlist".into(), "playlist:clear".into()),
            ("Clear Recents".into(), "recents:clear".into()),
        ]),
        ("Edit".into(), vec![
            ("Cut".into(), "edit:cut".into()),
            ("Copy".into(), "edit:copy".into()),
            ("Paste".into(), "edit:paste".into()),
            ("-".into(), "-".into()),
            ("Select All".into(), "edit:select-all".into()),
        ]),
        ("View".into(), vec![("Fullscreen".into(), "fullscreen".into())]),
        ("Playback".into(), vec![
            ("Play/Pause".into(), "playpause".into()),
            ("Stop".into(), "stop".into()),
            ("Next".into(), "next".into()),
            ("Previous".into(), "prev".into()),
            ("Next Chapter".into(), "chapter:next".into()),
            ("Previous Chapter".into(), "chapter:prev".into()),
            ("-".into(), "-".into()),
            ("Playback Speed".into(), "speed".into()),
            ("Volume Up".into(), "vol:+".into()),
            ("Volume Down".into(), "vol:-".into()),
            ("Subtitles".into(), "subtitles".into()),
        ]),
        ("Help".into(), vec![("About Player".into(), "about".into())]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("PLAYER_READY backend={} playlist={} recents={}", backend, app.playlist.len(), app.recents.len());
    markhor_core::log("markhor-player", "PLAYER_READY");
    if app.source.is_some() && std::env::var("MARKHOR_PLAYER_NO_AUTOPLAY").is_err() {
        app.play(0.0);
        app.draw();
    }
    loop {
        if app.theme.poll() {
            { let (mw, mh) = window_min();
              markhor_appkit::set_size_hints(&app.conn, app.win, window_size());
              if app.w < mw || app.h < mh { let _ = app.conn.configure_window(app.win, &x11rb::protocol::xproto::ConfigureWindowAux::new().width(app.w.max(mw) as u32).height(app.h.max(mh) as u32)); } }
            app.icons.set_theme(&app.theme.theme.icon_theme.clone());
            app.draw();
        }
        if let Some(c) = &mut app.child {
            if let Ok(Some(status)) = c.try_wait() {
                app.child = None;
                app.paused = false;
                let (pos, dur) = app.position();
                if !status.success() || (dur == 0.0 && pos == 0.0) {
                    // S13-241: a backend that could not decode
                    // the source is a failure, never "Finished",
                    // and it does not auto-advance past it.
                    app.status = "Playback failed \u{2014} the file or stream could not be decoded".into();
                    println!("PLAYER_PLAYBACK_FAILED status={} pos={:.1} dur={:.1}", status, pos, dur);
                } else {
                    app.status = "Finished".into();
                    // Auto-advance within the playlist.
                    if let Some(i) = app.current {
                        if i + 1 < app.playlist.len() {
                            app.step(1);
                        }
                    }
                }
                app.draw();
            }
        }
        // Refresh progress 2x/s while playing (markhor-music
        // pattern): the seek bar advances and the chapters
        // column auto-follows chapter changes; an unchanged
        // frame still paints/presents 0 via the scene hashes.
        if app.child.is_some() {
            let now_s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64 / 500).unwrap_or(0);
            if now_s != app.last_draw_s {
                app.last_draw_s = now_s;
                app.draw();
            }
        }
        let Some(event) = markhor_appkit::poll_event(&app.conn) else {
            if markhor_appkit::take_close_request().is_some() {
                app.stop_child();
                println!("WM_DELETE_CLOSE app=player");
                std::process::exit(0);
            }
            continue;
        };
        app.clip.handle_event(&app.conn, &event);
        if app.menu.is_open() {
            match app.menu.handle_event(&app.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    app.player_menu_action(&a);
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
            app.act(&action, 0);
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
                // v0.0.66: scrollbar thumb drag scrolls live.
                if let Some((col, grab, track_y, track_h, thumb_h)) = app.sb_drag {
                    let g = column_geometry(app.w, app.h, app.theme.metrics.list_row_height);
                    let (name, offset, len) = app.column_state(col);
                    let max = max_scroll_offset(len, g.visible);
                    let next = sb_drag_offset(e.event_y as i32, grab, track_y, track_h, thumb_h, max);
                    if next != offset {
                        app.set_column_offset(col, next);
                        println!("PLAYER_SB_DRAG column={} offset={} max={}", name, next, max);
                        app.draw();
                    }
                } else if app.vol_drag.is_some() {
                    // v0.0.63/64: live drag previews (no commit).
                    let v = markhor_appkit::volume_at_x(e.event_x as i32, 110, app.theme.metrics.volume_slider_width);
                    if app.vol_drag != Some(v) {
                        app.vol_drag = Some(v);
                        println!("PLAYER_VOLUME_DRAG volume={}", v);
                        app.draw();
                    }
                } else if app.seek_drag.is_some() {
                    let frac = app.seek_frac(e.event_x as i32);
                    if app.seek_drag.map(|f| (f - frac).abs() > 0.001).unwrap_or(false) {
                        app.seek_drag = Some(frac);
                        println!("PLAYER_SEEK_DRAG frac={:.3}", frac);
                        app.draw();
                    }
                }
            }
            Event::ButtonRelease(e) => {
                // v0.0.66: release ends a scrollbar thumb drag.
                if e.detail == 1 {
                    if let Some((col, ..)) = app.sb_drag.take() {
                        let g = column_geometry(app.w, app.h, app.theme.metrics.list_row_height);
                        let (name, offset, len) = app.column_state(col);
                        println!("PLAYER_SB_DRAG_END column={} offset={} max={}",
                            name, offset, max_scroll_offset(len, g.visible));
                        app.draw();
                    }
                }
                // v0.0.63/64: commit a drag exactly once.
                if e.detail == 1 && app.vol_drag.take().is_some() {
                    let v = markhor_appkit::volume_at_x(e.event_x as i32, 110, app.theme.metrics.volume_slider_width);
                    app.set_volume(v);
                } else if e.detail == 1 && app.seek_drag.take().is_some() {
                    let frac = app.seek_frac(e.event_x as i32);
                    app.seek_to(frac);
                }
            }
            Event::ButtonPress(e) => {
                app.tracker.focused = None;
                if e.detail == 4 || e.detail == 5 {
                    // Wheel: scroll the list column under the
                    // pointer (Playlist/Recent/Chapters).
                    app.wheel(e.event_x as i32, e.event_y as i32, e.detail);
                } else if e.detail == 3 {
                    app.open_player_menu(e.root_x as i32, e.root_y as i32);
                } else if e.detail == 1 {
                    if app.scrollbar_press(e.event_x as i32, e.event_y as i32) {
                        // v0.0.66 thumb drag / track click handled.
                    } else if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                        let x = e.event_x as i32;
                        if action == "volume" {
                            let v = markhor_appkit::volume_at_x(x, 110, app.theme.metrics.volume_slider_width);
                            app.vol_drag = Some(v);
                            println!("PLAYER_VOLUME_DRAG volume={}", v);
                            app.draw();
                        } else if action == "seek" {
                            // v0.0.63: press starts a drag
                            // (a plain click is a
                            // zero-length drag and seeks
                            // on release).
                            if app.source.is_some()
                                && app.position().1 > 0.0 {
                                let frac = app.seek_frac(x);
                                app.seek_drag = Some(frac);
                                println!("PLAYER_SEEK_DRAG frac={:.3}", frac);
                                app.draw();
                            }
                        } else {
                            app.act(&action, x);
                        }
                    } else {
                        app.focus_path = false;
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

    fn ch(start: f64, title: &str) -> Chapter {
        Chapter { start, end: start + 10.0, title: title.into() }
    }

    #[test]
    fn seek_drag_frac_math() {
        assert_eq!(seek_frac_at_x(24, 24, 812), 0.0);
        assert_eq!(seek_frac_at_x(836, 24, 812), 1.0);
        assert!((seek_frac_at_x(430, 24, 812) - 0.5).abs() < 0.001);
        assert_eq!(seek_frac_at_x(0, 24, 812), 0.0);
        assert_eq!(seek_frac_at_x(5000, 24, 812), 1.0);
        assert_eq!(seek_frac_at_x(24, 24, 0), 0.0);
    }

    #[test]
    fn titled_chapters_parse() {
        let v = serde_json::json!({"chapters": [
            {"start_time": "0.000000", "end_time": "12.500000", "tags": {"title": "Intro"}},
            {"start_time": "12.500000", "end_time": "60.000000", "tags": {"title": "Main Event"}},
        ]});
        let cs = parse_chapters(&v);
        assert_eq!(cs.len(), 2);
        assert_eq!(cs[0], Chapter { start: 0.0, end: 12.5, title: "Intro".into() });
        assert_eq!(cs[1].title, "Main Event");
        assert_eq!(cs[1].end, 60.0);
    }

    #[test]
    fn untitled_chapters_fall_back_to_chapter_n() {
        let v = serde_json::json!({"chapters": [
            {"start_time": "0.000000", "end_time": "10.000000"},
            {"start_time": "10.000000", "end_time": "20.000000", "tags": {"title": "  "}},
            {"start_time": "20.000000", "end_time": "30.000000", "tags": {}},
        ]});
        let titles: Vec<String> = parse_chapters(&v).into_iter().map(|c| c.title).collect();
        assert_eq!(titles, ["Chapter 1", "Chapter 2", "Chapter 3"]);
    }

    #[test]
    fn empty_and_malformed_yield_no_chapters() {
        assert!(parse_chapters(&serde_json::json!({})).is_empty());
        assert!(parse_chapters(&serde_json::json!({"chapters": []})).is_empty());
        assert!(parse_chapters(&serde_json::json!({"chapters": "nope"})).is_empty());
        assert!(parse_chapters(&serde_json::json!(null)).is_empty());
        // Entries without a usable start are skipped, not invented.
        let v = serde_json::json!({"chapters": [
            {"end_time": "10.000000", "tags": {"title": "No start"}},
            {"start_time": "soon", "tags": {"title": "Bad start"}},
            {"start_time": "5.000000", "tags": {"title": "Kept"}},
        ]});
        let cs = parse_chapters(&v);
        assert_eq!(cs.len(), 1);
        assert_eq!(cs[0].title, "Kept");
        assert_eq!(cs[0].end, 5.0); // missing end falls back to start
    }

    #[test]
    fn chapters_sorted_by_start_with_fallback_numbering() {
        let v = serde_json::json!({"chapters": [
            {"start_time": "30.000000", "end_time": "40.000000", "tags": {"title": "Third"}},
            {"start_time": "0.000000", "end_time": "10.000000", "tags": {"title": "First"}},
            {"start_time": "10.000000", "end_time": "30.000000"},
        ]});
        let cs = parse_chapters(&v);
        let titles: Vec<&str> = cs.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["First", "Chapter 2", "Third"]);
        assert_eq!(cs[1].start, 10.0);
    }

    #[test]
    fn current_chapter_by_position() {
        let cs = vec![ch(0.0, "A"), ch(10.0, "B"), ch(25.0, "C")];
        assert_eq!(current_chapter(&cs, 0.0), Some(0));
        assert_eq!(current_chapter(&cs, 9.9), Some(0));
        assert_eq!(current_chapter(&cs, 10.0), Some(1));
        assert_eq!(current_chapter(&cs, 999.0), Some(2));
        assert_eq!(current_chapter(&[ch(5.0, "Late")], 2.0), None);
        assert_eq!(current_chapter(&[], 10.0), None);
    }

    #[test]
    fn prev_next_chapter_steps() {
        let cs = vec![ch(0.0, "A"), ch(10.0, "B"), ch(25.0, "C")];
        // Next from inside a chapter; none past the last.
        assert_eq!(chapter_step(&cs, 1.0, 1), Some(1));
        assert_eq!(chapter_step(&cs, 10.0, 1), Some(2));
        assert_eq!(chapter_step(&cs, 30.0, 1), None);
        // Prev: >3s in restarts the chapter, otherwise previous.
        assert_eq!(chapter_step(&cs, 14.0, -1), Some(1));
        assert_eq!(chapter_step(&cs, 12.0, -1), Some(0));
        assert_eq!(chapter_step(&cs, 10.0, -1), Some(0));
        assert_eq!(chapter_step(&cs, 2.0, -1), None);
        assert_eq!(chapter_step(&cs, 5.0, -1), Some(0));
        // Before the first chapter: next is the first, prev none.
        let late = vec![ch(5.0, "Late")];
        assert_eq!(chapter_step(&late, 0.0, 1), Some(0));
        assert_eq!(chapter_step(&late, 0.0, -1), None);
        assert_eq!(chapter_step(&[], 0.0, 1), None);
        assert_eq!(chapter_step(&[], 0.0, -1), None);
    }

    #[test]
    fn column_geometry_at_default_size() {
        // 860x560, default 28px rows: the pre-scroll layout.
        let g = column_geometry(860, 560, 28);
        assert_eq!(g.col_w, 260);
        assert_eq!(g.xs, [24, 300, 576]);
        assert_eq!(g.clip_xs, [16, 292, 568]);
        assert_eq!((g.top, g.bottom, g.row_h, g.step), (311, 526, 28, 30));
        assert_eq!(g.visible, 7);
        assert_eq!(g.rows_h(), 208);
        // Smaller proof geometry and a too-short window.
        assert_eq!(column_geometry(720, 420, 28).visible, 2);
        assert_eq!(column_geometry(860, 360, 28).visible, 0);
        // Row height token floor.
        assert_eq!(column_geometry(860, 560, 10).row_h, 20);
    }

    #[test]
    fn column_at_routes_wheel_by_column() {
        let g = column_geometry(860, 560, 28);
        assert_eq!(g.column_at(100, 400), Some(0));
        assert_eq!(g.column_at(400, 400), Some(1));
        assert_eq!(g.column_at(700, 400), Some(2));
        // Heading scrolls its column; gutter/status do not.
        assert_eq!(g.column_at(700, 292), Some(2));
        assert_eq!(g.column_at(284, 400), None); // gutter + scrollbar
        assert_eq!(g.column_at(700, 526), None); // status line
        assert_eq!(g.column_at(700, 200), None); // stage
    }

    #[test]
    fn scroll_offset_clamps_to_overflow() {
        assert_eq!(max_scroll_offset(20, 7), 13);
        assert_eq!(max_scroll_offset(7, 7), 0);
        assert_eq!(max_scroll_offset(3, 7), 0);
        assert_eq!(max_scroll_offset(20, 0), 0);
        assert_eq!(clamp_scroll_offset(99, 20, 7), 13);
        assert_eq!(clamp_scroll_offset(5, 20, 7), 5);
        // List shrinks under a scrolled offset (remove/clear).
        assert_eq!(clamp_scroll_offset(13, 8, 7), 1);
        assert_eq!(clamp_scroll_offset(13, 0, 7), 0);
    }

    #[test]
    fn visible_range_is_the_painted_window() {
        assert_eq!(visible_range(0, 20, 7), 0..7);
        assert_eq!(visible_range(3, 20, 7), 3..10);
        assert_eq!(visible_range(13, 20, 7), 13..20);
        // Stale offset past the end clamps to the last window.
        assert_eq!(visible_range(99, 20, 7), 13..20);
        assert_eq!(visible_range(0, 3, 7), 0..3);
        assert_eq!(visible_range(0, 0, 7), 0..0);
        assert_eq!(visible_range(2, 20, 0), 0..0);
    }

    #[test]
    fn follow_moves_only_when_current_is_out_of_view() {
        // Already visible: manual offset is preserved.
        assert_eq!(follow_offset(3, 5, 20, 7), 3);
        assert_eq!(follow_offset(3, 3, 20, 7), 3);
        assert_eq!(follow_offset(3, 9, 20, 7), 3);
        // Below the window: smallest move down.
        assert_eq!(follow_offset(0, 7, 20, 7), 1);
        assert_eq!(follow_offset(0, 19, 20, 7), 13);
        // Above the window: jump up to it.
        assert_eq!(follow_offset(13, 2, 20, 7), 2);
        // No overflow / degenerate inputs never scroll.
        assert_eq!(follow_offset(0, 2, 3, 7), 0);
        assert_eq!(follow_offset(5, 2, 20, 0), 0);
        assert_eq!(follow_offset(5, 99, 20, 7), 5);
    }

    #[test]
    fn wheel_rows_honour_scroll_tokens() {
        // Natural scrolling (scroll_factor -1): button 4 moves
        // down the list, button 5 up — the Files/Photos pattern.
        assert_eq!(wheel_rows(4, -1.0), 3);
        assert_eq!(wheel_rows(5, -1.0), -3);
        // Traditional direction inverts.
        assert_eq!(wheel_rows(4, 1.0), -3);
        assert_eq!(wheel_rows(5, 1.0), 3);
        // Speed scales, a notch still moves at least one row.
        assert_eq!(wheel_rows(4, -2.0), 6);
        assert_eq!(wheel_rows(4, -0.5), 2);
        assert_eq!(wheel_rows(4, -0.1), 1);
        assert_eq!(wheel_rows(4, 0.0), 0);
        assert_eq!(wheel_rows(1, -1.0), 0);
    }

    #[test]
    fn subtitle_sid_is_per_type_ordinal_not_stream_index() {
        // Typical mux: video 0, audio 1, subtitles 2 and 3.
        // mpv --sid must be 1 and 2; the old code passed the
        // global stream indexes 2 and 3, selecting nothing
        // (or the wrong track when more exist).
        let v = serde_json::json!({"streams": [
            {"index": 2, "codec_name": "subrip", "tags": {"language": "eng"}},
            {"index": 3, "codec_name": "subrip", "tags": {"language": "urd"}},
        ]});
        let ts = parse_subtitle_tracks(&v);
        assert_eq!(ts.len(), 2);
        assert_eq!((ts[0].stream_index, ts[0].mpv_sid, ts[0].label.as_str()), (2, 1, "eng (subrip)"));
        assert_eq!((ts[1].stream_index, ts[1].mpv_sid, ts[1].label.as_str()), (3, 2, "urd (subrip)"));
        // Untagged / missing fields fall back, sid still ordinal.
        let v = serde_json::json!({"streams": [{"index": 5}, {}]});
        let ts = parse_subtitle_tracks(&v);
        assert_eq!((ts[0].stream_index, ts[0].mpv_sid, ts[0].label.as_str()), (5, 1, "Track 1 (subtitles)"));
        assert_eq!((ts[1].stream_index, ts[1].mpv_sid), (1, 2));
        assert!(parse_subtitle_tracks(&serde_json::json!({})).is_empty());
        assert!(parse_subtitle_tracks(&serde_json::json!(null)).is_empty());
    }

    #[test]
    fn subtitle_selection_cycles_off_tracks_off() {
        assert_eq!(next_sub_sel(None, 2), Some(0));
        assert_eq!(next_sub_sel(Some(0), 2), Some(1));
        assert_eq!(next_sub_sel(Some(1), 2), None);
        assert_eq!(next_sub_sel(None, 0), None);
        assert_eq!(next_sub_sel(Some(0), 1), None);
    }

    #[test]
    fn mpv_args_carry_sid_and_ipc_socket() {
        let t = SubtitleTrack { stream_index: 3, mpv_sid: 2, label: "urd (subrip)".into() };
        let a = mpv_args(1.5, 60, true, 4.0, Some(&t), "/run/x.sock", "/v.mkv");
        assert!(a.contains(&"--sid=2".to_string()), "{a:?}");
        assert!(!a.contains(&"--sid=3".to_string()), "{a:?}");
        assert!(a.contains(&"--input-ipc-server=/run/x.sock".to_string()));
        assert!(a.contains(&"--no-terminal".to_string()));
        assert!(a.contains(&"--start=4.0".to_string()));
        assert_eq!(a.last().map(String::as_str), Some("/v.mkv"));
        let a = mpv_args(1.0, 80, false, 0.0, None, "/run/x.sock", "/v.mkv");
        assert!(a.contains(&"--sid=no".to_string()), "{a:?}");
        assert!(!a.iter().any(|x| x.starts_with("--start")), "{a:?}");
    }

    #[test]
    fn ipc_replies_parse_and_events_are_skipped() {
        assert_eq!(parse_ipc_response(r#"{"error":"success","data":1.468135,"request_id":1}"#), Some((1, 1.468135)));
        assert_eq!(parse_ipc_response(r#"{"data":12.0,"error":"success","request_id":2}"#), Some((2, 12.0)));
        // Events, errors and junk never become a position.
        assert_eq!(parse_ipc_response(r#"{"event":"playback-restart"}"#), None);
        assert_eq!(parse_ipc_response(r#"{"error":"property unavailable","request_id":1}"#), None);
        assert_eq!(parse_ipc_response("not json"), None);
        assert_eq!(ipc_request("time-pos", 1), "{\"command\":[\"get_property\",\"time-pos\"],\"request_id\":1}\n");
    }

    #[test]
    fn ffplay_status_still_parses() {
        let mut st = (0.0, 0.0);
        parse_ffplay_status("  Duration: 00:01:12.50, start: 0.000000, bitrate: 100 kb/s", &mut st);
        assert_eq!(st.1, 72.5);
        parse_ffplay_status("   3.42 A-V:  0.000 fd=   0 aq=    0KB vq=    0KB", &mut st);
        assert_eq!(st.0, 3.42);
        // Unrelated numbers do not move the position.
        parse_ffplay_status("frame=  100 fps= 25", &mut st);
        assert_eq!(st.0, 3.42);
    }

    #[test]
    fn scrollbar_thumb_only_on_overflow() {
        // 208px track, 20 rows, 7 visible, min thumb 24.
        assert_eq!(scrollbar_thumb(208, 7, 7, 0, 24), None);
        assert_eq!(scrollbar_thumb(208, 3, 7, 0, 24), None);
        assert_eq!(scrollbar_thumb(208, 20, 0, 0, 24), None);
        let (y0, h) = scrollbar_thumb(208, 20, 7, 0, 24).unwrap();
        assert_eq!((y0, h), (0, 72));
        // Bottom offset puts the thumb flush with the track end.
        let (y_end, h_end) = scrollbar_thumb(208, 20, 7, 13, 24).unwrap();
        assert_eq!(y_end + h_end, 208);
        // Huge list: thumb floors at the minimum, still in track.
        let (y, h) = scrollbar_thumb(208, 1000, 7, 993, 24).unwrap();
        assert_eq!((y, h), (184, 24));
    }

    #[test]
    fn scrollbar_drag_and_click_offsets() {
        // 860x560 columns: track y=311 h=208, 28 rows, 7
        // visible, max offset 21, thumb h=52, travel 156.
        let (ty, th, thumb_h, max) = (311, 208, 52, 21usize);
        // Grabbed 26px into the thumb at offset 0: no jump,
        // half travel (+78) is ~half the offset range, ends
        // clamp, no overflow stays 0.
        assert_eq!(sb_drag_offset(337, 26, ty, th, thumb_h, max), 0);
        assert_eq!(sb_drag_offset(415, 26, ty, th, thumb_h, max), 11);
        assert_eq!(sb_drag_offset(493, 26, ty, th, thumb_h, max), 21);
        assert_eq!(sb_drag_offset(9999, 26, ty, th, thumb_h, max), 21);
        assert_eq!(sb_drag_offset(-9999, 26, ty, th, thumb_h, max), 0);
        assert_eq!(sb_drag_offset(400, 26, ty, th, thumb_h, 0), 0);
        // Round-trip: dragging to the painted thumb position
        // returns (within a row) the offset it was painted at.
        let (thumb_y, h) = scrollbar_thumb(th, 28, 7, 11, 24).unwrap();
        assert!((sb_drag_offset(ty + thumb_y + 26, 26, ty, th, h, max) as i32 - 11).abs() <= 1);
        // Track click: page = one visible screen (7 rows),
        // position jumps proportionally.
        assert_eq!(sb_click_offset(500, ty, th, 0, max, 7, false), 7);
        assert_eq!(sb_click_offset(320, ty, th, 11, max, 7, false), 4);
        assert_eq!(sb_click_offset(415, ty, th, 0, max, 7, true), 10);
        assert_eq!(sb_click_offset(518, ty, th, 0, max, 7, false), 7);
        assert_eq!(sb_click_offset(400, ty, th, 0, 0, 7, false), 0);
        // Track x shared with painting at the default size.
        let g = column_geometry(860, 560, 28);
        assert_eq!(scrollbar_track_x(&g, 0, 860, 4, 8), 280);
        assert_eq!(scrollbar_track_x(&g, 1, 860, 4, 8), 556);
        assert_eq!(scrollbar_track_x(&g, 2, 860, 4, 8), 832);
    }
    #[test]
    fn player_empty_state_window_bounded() {
        let m = markhor_theme::Metrics::default();
        // Exact at the default 860: cx 430, box
        // 130..730; neighbours exact.
        let eg = player_empty_geom(860, &m);
        assert_eq!((eg.cx, eg.cy, eg.w), (430, 186, 600));
        assert_eq!(seek_clock_y(&m), 184.0);
        let mut big = m.clone();
        big.font_size = 17.0;
        big.heading_font_size = 19.0;
        big.small_font_size = 15.0;
        // S13-242: headings now move down with text
        // (322 at 17 pt), so the empty state keeps its
        // base centre and still clears them.
        assert_eq!(list_heading_y(&big), 322);
        assert_eq!(player_empty_geom(480, &big).cy, 186);
        assert!(seek_clock_y(&big) < 184.0);
        let hg = header_geom(860, &m);
        assert_eq!((hg.backend_x, hg.backend_w), (640, 196));
        assert_eq!(hg.heading_max, 640 - 24 - m.spacing_sm);
        let pg = path_geom(860, &m);
        assert_eq!((pg.field_w, pg.open_x, pg.open_w, pg.add_x, pg.add_w),
                   (580, 614, 104, 726, 110));
        let tg = transport_geom(860, &m);
        assert_eq!(tg.xs, vec![24, 96, 208, 300, 372, 498, 616, 728]);
        assert_eq!(tg.ws, vec![64, 104, 84, 64, 118, 110, 104, 104]);
        let vg = volume_geom(860, &m);
        assert_eq!((vg.label_max, vg.slider_x, vg.slider_w), (78, 110, 120));
        assert_eq!((vg.sub_x, vg.sub_w, vg.restart_x, vg.restart_w),
                   (240, 170, 418, 110));
        // Narrow 480: box exact-width centred,
        // every neighbour row inside the window.
        let eg = player_empty_geom(480, &m);
        assert_eq!((eg.cx, eg.cy, eg.w), (240, 186, 480));
        let pg = path_geom(480, &m);
        assert_eq!((pg.field_w, pg.open_x, pg.add_x, pg.add_x + pg.add_w),
                   (200, 234, 346, 456));
        let tg = transport_geom(480, &m);
        assert_eq!(tg.xs[7] + tg.ws[7], 456);
        let vg = volume_geom(480, &m);
        assert_eq!((vg.sub_w, vg.restart_w, vg.restart_x + vg.restart_w),
                   (127, 81, 456));
        // Invariant sweep: box and rows never
        // leave the window, widths never negative.
        for w in (0..=1200).step_by(7) {
            let eg = player_empty_geom(w, &m);
            assert!(eg.w >= 0 && eg.cx - eg.w / 2 >= 0 && eg.cx + eg.w / 2 <= w.max(0), "w={w}");
            let hg = header_geom(w, &m);
            assert!(hg.heading_max >= 0 && hg.backend_x + hg.backend_w <= w.max(0), "w={w}");
            let pg = path_geom(w, &m);
            assert!(pg.field_w >= 0 && pg.add_x + pg.add_w <= w.max(0), "w={w}");
            let tg = transport_geom(w, &m);
            assert!(tg.ws.iter().all(|&x| x >= 0));
            assert!(tg.xs[7] + tg.ws[7] <= w.max(0), "w={w}");
            let vg = volume_geom(w, &m);
            assert!(vg.slider_w >= 0 && vg.slider_x + vg.slider_w <= w.max(0), "w={w}");
            assert!(vg.restart_x + vg.restart_w <= w.max(0), "w={w}");
        }
    }

}
