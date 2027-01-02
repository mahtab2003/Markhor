// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-player — Player for Markhor.
//!
//! A QuickTime-style video player with ONE window (owner
//! verdict 2026-12-24: integrated controls, not a separate
//! playback window). The video stage is a child window of
//! this window and every control — play/pause, seek bar +
//! clock, volume/mute, fullscreen, open file/URL, playlist,
//! recents, chapters, subtitles, speed — lives in this
//! Phase 5 (2026-12-29): floating control bar over the
//! stage bottom (auto-hides while playing, pointer
//! reveals), buffered range + elapsed/remaining times,
//! seek indicator, audio-track selection, PiP compact
//! always-on-top mode, Up Next list toggle, per-file
//! resume positions, trim in/out with async export +
//! cancel, audio-only artwork view, output-device
//! picker, and a backend stall watchdog that degrades
//! to a status + Restart instead of a frozen window.
//! Probing (streams/chapters/tags/artwork) runs on a
//! worker thread; the UI never waits on ffprobe.
//! window around it. Clicking the video toggles pause
//! (double-click: fullscreen); Space/K, arrows/J/L, M, F
//! and Esc drive playback from the keyboard.
//!
//! Backends render into the stage: mpv via its documented
//! `--wid` embedding (OSC and mpv key bindings off, so our
//! controls are the only ones), ffplay by reparenting its
//! SDL window into the stage (SDL_WINDOWID and
//! SDL_VIDEO_WINDOW_POS are both ignored by ffplay 9.1 —
//! measured 2026-12-24/26 — so the window is found by
//! _NET_WM_PID and adopted). Before ffplay is spawned its
//! pid is published in the root property
//! _MARKHOR_ADOPT_WINDOW=[pid, player-window]; markhor-wm
//! holds that window UNMAPPED at MapRequest (pre-map
//! adoption), so on the Markhor desktop it is never visible
//! as a separate window — it first appears inside the
//! stage. Under a foreign WM there is no hold: the window
//! is unmapped on sight and reparented on the next event
//! tick, so a brief separate-window flash remains possible
//! there (honest limit; ffplay offers no embed/hide flag).
//! An input-only overlay above the stage routes
//! clicks/wheel to this app, never to the backend.
//! Under mpv every control is LIVE over the JSON IPC
//! socket — pause, seek, volume, mute, speed and subtitle
//! selection are set_property/seek commands on the running
//! process, never a restart. ffplay has no control channel,
//! so there pause is SIGSTOP/SIGCONT (like markhor-music)
//! and seek/volume/speed/subtitle restart ffplay at the
//! current position, preserving paused (documented
//! fallback, logged as PLAYER_RESTART_IN_PLACE). Position
//! and duration come from ffplay's status stream, or —
//! under mpv, whose --no-terminal silences that stream
//! entirely — from the same IPC socket (get_property
//! time-pos / duration).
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
    muted: bool,
    fullscreen: bool,
    /// Per-file resume positions: (source, position s,
    /// duration s), most recent first, capped.
    positions: Vec<(String, f64, f64)>,
    show_lists: bool,
    aspect: String,
}

/// r100fix1 aspect-ratio modes (owner: aspect ratio
/// could not be changed). Original/Fit keep the media
/// aspect inside the stage; Fill crops to the stage;
/// Stretch distorts to the stage; fixed ratios force
/// that display aspect.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum AspectMode {
    Original,
    Fit,
    Fill,
    Stretch,
    Ratio16x9,
    Ratio4x3,
    Ratio21x9,
}
impl AspectMode {
    const ALL: [AspectMode; 7] = [
        AspectMode::Original, AspectMode::Fit, AspectMode::Fill,
        AspectMode::Stretch, AspectMode::Ratio16x9,
        AspectMode::Ratio4x3, AspectMode::Ratio21x9,
    ];
    fn key(self) -> &'static str {
        match self {
            AspectMode::Original => "original",
            AspectMode::Fit => "fit",
            AspectMode::Fill => "fill",
            AspectMode::Stretch => "stretch",
            AspectMode::Ratio16x9 => "16:9",
            AspectMode::Ratio4x3 => "4:3",
            AspectMode::Ratio21x9 => "21:9",
        }
    }
    fn label(self) -> &'static str {
        match self {
            AspectMode::Original => "Original",
            AspectMode::Fit => "Fit",
            AspectMode::Fill => "Fill",
            AspectMode::Stretch => "Stretch",
            AspectMode::Ratio16x9 => "16:9",
            AspectMode::Ratio4x3 => "4:3",
            AspectMode::Ratio21x9 => "21:9",
        }
    }
    fn from_key(k: &str) -> AspectMode {
        AspectMode::ALL.iter().copied()
            .find(|m| m.key() == k).unwrap_or(AspectMode::Original)
    }
    /// Forced display aspect, when the mode has one.
    fn ratio(self) -> Option<f64> {
        match self {
            AspectMode::Ratio16x9 => Some(16.0 / 9.0),
            AspectMode::Ratio4x3 => Some(4.0 / 3.0),
            AspectMode::Ratio21x9 => Some(21.0 / 9.0),
            _ => None,
        }
    }
}

/// mpv live commands for an aspect mode. Pure.
fn mpv_aspect_commands(mode: AspectMode) -> Vec<serde_json::Value> {
    let (override_v, panscan, keep) = match mode {
        AspectMode::Original | AspectMode::Fit => {
            (serde_json::json!("no"), 0.0, true)
        }
        AspectMode::Fill => (serde_json::json!("no"), 1.0, true),
        AspectMode::Stretch => (serde_json::json!("no"), 0.0, false),
        AspectMode::Ratio16x9 => (serde_json::json!(16.0 / 9.0), 0.0, true),
        AspectMode::Ratio4x3 => (serde_json::json!(4.0 / 3.0), 0.0, true),
        AspectMode::Ratio21x9 => (serde_json::json!(21.0 / 9.0), 0.0, true),
    };
    vec![
        serde_json::json!(["set_property", "video-aspect-override", override_v]),
        serde_json::json!(["set_property", "panscan", panscan]),
        serde_json::json!(["set_property", "keepaspect", keep]),
    ]
}

/// ffplay -vf aspect filter for a mode (stage aspect
/// for fill/stretch). None = no filter. Pure.
fn ffplay_aspect_filter(mode: AspectMode, stage_w: i32, stage_h: i32)
    -> Option<String>
{
    match mode {
        AspectMode::Original | AspectMode::Fit => None,
        AspectMode::Ratio16x9 => Some("setdar=16/9".into()),
        AspectMode::Ratio4x3 => Some("setdar=4/3".into()),
        AspectMode::Ratio21x9 => Some("setdar=21/9".into()),
        AspectMode::Stretch => Some(format!(
            "scale={}:{},setsar=1",
            stage_w.max(2), stage_h.max(2))),
        AspectMode::Fill => Some(format!(
            "scale={}:{}:force_original_aspect_ratio=increase,             crop={}:{},setsar=1",
            stage_w.max(2), stage_h.max(2),
            stage_w.max(2), stage_h.max(2))),
    }
}

fn store_path() -> std::path::PathBuf {
    markhor_core::data_dir().join("player.json")
}

/// Normalise a source as it enters Player (r300fix
/// batch1): file:// URIs (Files/other apps hand these
/// over, and older recents may store them) become plain
/// paths — percent-decoded — so the missing-file check,
/// ffprobe and both backends all see one form; a leading
/// ~/ expands. http(s) URLs pass through untouched.
/// Pure apart from the HOME lookup for ~/.
fn normalize_source(src: &str) -> String {
    let src = src.trim();
    if let Some(rest) = src.strip_prefix("file://") {
        let path = if let Some(p) = rest.strip_prefix("localhost") {
            p
        } else if rest.starts_with('/') {
            rest
        } else {
            // file://host/path — only local paths are
            // playable here; keep the path part.
            match rest.find('/') {
                Some(i) => &rest[i..],
                None => rest,
            }
        };
        return percent_decode(path);
    }
    if let Some(rest) = src.strip_prefix("~/") {
        if let Ok(home) = std::env::var("HOME") {
            return format!("{}/{}", home.trim_end_matches('/'), rest);
        }
    }
    src.to_string()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |b: u8| -> Option<u8> {
                match b {
                    b'0'..=b'9' => Some(b - b'0'),
                    b'a'..=b'f' => Some(b - b'a' + 10),
                    b'A'..=b'F' => Some(b - b'A' + 10),
                    _ => None,
                }
            };
            if let (Some(hi), Some(lo)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push(hi * 16 + lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn load_store() -> Store {
    let v = markhor_appkit::load_json(&store_path());
    let arr = |k: &str| v.get(k).and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(normalize_source)).collect()).unwrap_or_default();
    Store {
        recents: arr("recents"),
        playlist: arr("playlist"),
        speed: v.get("speed").and_then(|x| x.as_f64()).unwrap_or(1.0).clamp(0.25, 3.0),
        volume: v.get("volume").and_then(|x| x.as_i64()).unwrap_or(80).clamp(0, 100) as i32,
        muted: v.get("muted").and_then(|x| x.as_bool()).unwrap_or(false),
        fullscreen: v.get("fullscreen").and_then(|x| x.as_bool()).unwrap_or(false),
        positions: v.get("positions").and_then(|a| a.as_array()).map(|a| a.iter().filter_map(|e| {
            let src = e.get("src")?.as_str()?.to_string();
            let pos = e.get("pos")?.as_f64()?;
            let dur = e.get("dur").and_then(|d| d.as_f64()).unwrap_or(0.0);
            Some((src, pos, dur))
        }).collect()).unwrap_or_default(),
        show_lists: v.get("show_lists").and_then(|x| x.as_bool()).unwrap_or(false), // R54 progressive disclosure: stage first, lists on demand
        aspect: v.get("aspect").and_then(|x| x.as_str()).unwrap_or("original").to_string(),
    }
}

fn save_store(st: &Store) {
    markhor_appkit::save_json(&store_path(), &serde_json::json!({
        "recents": st.recents, "playlist": st.playlist, "speed": st.speed,
        "volume": st.volume, "muted": st.muted, "fullscreen": st.fullscreen,
        "positions": st.positions.iter().map(|(src, pos, dur)|
            serde_json::json!({"src": src, "pos": pos, "dur": dur})).collect::<Vec<_>>(),
        "show_lists": st.show_lists, "aspect": st.aspect,
    }));
}

fn which(cmd: &str) -> bool {
    // PATH lookup, never an execution probe: ffplay -version
    // measured ~300 ms wall before first paint (perf
    // 2026-12-23), and this probed mpv AND ffplay.
    markhor_core::which(cmd)
}

/// Backend: mpv when present (live IPC controls, embedded
/// subtitle selection), else ffplay (external .srt sidecar
/// only, restart-in-place controls). MARKHOR_PLAYER_BACKEND
/// =mpv|ffplay forces a backend when it is installed (the
/// proof script drives both paths on one machine); an
/// unavailable forced backend falls through to detection,
/// never to a spawn that cannot work.
fn backend_name() -> &'static str {
    match std::env::var("MARKHOR_PLAYER_BACKEND").ok().as_deref() {
        Some("mpv") if which("mpv") => return "mpv",
        Some("ffplay") if which("ffplay") => return "ffplay",
        _ => {}
    }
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

/// Subtitle streams of a source via ffprobe (empty when the
/// file has none, ffprobe is missing, or it cannot be probed).
fn subtitle_tracks(src: &str) -> Vec<SubtitleTrack> {
    let out = Command::new("ffprobe")
        .args(["-v", "quiet", "-print_format", "json", "-show_streams", "-select_streams", "s", "--"])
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

/// One embedded audio stream; same two-number rule as
/// subtitles (global stream index for ffplay -ast,
/// per-type ordinal for mpv --aid).
#[derive(Clone, Debug, PartialEq)]
struct AudioTrack {
    stream_index: i64,
    mpv_aid: i64,
    label: String,
}

fn parse_audio_tracks(v: &serde_json::Value) -> Vec<AudioTrack> {
    let Some(arr) = v.get("streams").and_then(|s| s.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .filter(|st| st.get("codec_type").and_then(|t| t.as_str()) == Some("audio"))
        .enumerate()
        .map(|(n, st)| {
            let stream_index = st.get("index").and_then(|i| i.as_i64()).unwrap_or(n as i64);
            let lang = st.get("tags").and_then(|t| t.get("language")).and_then(|l| l.as_str()).unwrap_or("");
            let title = st.get("tags").and_then(|t| t.get("title")).and_then(|l| l.as_str()).unwrap_or("");
            let codec = st.get("codec_name").and_then(|c| c.as_str()).unwrap_or("audio");
            let ch = st.get("channels").and_then(|c| c.as_i64()).unwrap_or(0);
            let base = if !title.is_empty() { title.to_string() }
                else if !lang.is_empty() { lang.to_string() }
                else { format!("Track {}", n + 1) };
            AudioTrack {
                stream_index,
                mpv_aid: n as i64 + 1,
                label: if ch > 0 { format!("{} ({}, {}ch)", base, codec, ch) }
                       else { format!("{} ({})", base, codec) },
            }
        })
        .collect()
}

/// What the probe worker learned about a source.
#[derive(Clone, Debug)]
struct MediaInfo {
    has_video: bool,
    title: String,
    artist: String,
    album: String,
    #[allow(dead_code)] // carried data, read by tests/debug paths
    duration: f64,
    artwork: Option<std::path::PathBuf>,
    /// Probed video size/codecs (0/empty until the probe
    /// lands): the stage child is aspect-fit to these, so
    /// ffplay/SDL cannot resize itself past the stage
    /// (owner verdict 2026-12-30: video covered the
    /// control bar and lists).
    width: i32,
    height: i32,
    video_codec: String,
    audio_codec: String,
}
impl Default for MediaInfo {
    fn default() -> Self {
        MediaInfo { has_video: true, title: String::new(), artist: String::new(),
                    album: String::new(), duration: 0.0, artwork: None,
                    width: 0, height: 0,
                    video_codec: String::new(), audio_codec: String::new() }
    }
}

/// Aspect-fit `media_w x media_h` inside a container rect,
/// centred. Unknown/degenerate media size falls back to
/// the whole container. Pure.
fn fit_rect(cx: i32, cy: i32, cw: i32, ch: i32, media_w: i32, media_h: i32) -> (i32, i32, i32, i32) {
    if cw <= 0 || ch <= 0 {
        return (cx, cy, cw.max(0), ch.max(0));
    }
    if media_w <= 0 || media_h <= 0 {
        return (cx, cy, cw, ch);
    }
    let scale = (cw as f64 / media_w as f64).min(ch as f64 / media_h as f64);
    let w = ((media_w as f64 * scale).round() as i32).clamp(1, cw);
    let h = ((media_h as f64 * scale).round() as i32).clamp(1, ch);
    (cx + (cw - w) / 2, cy + (ch - h) / 2, w, h)
}

/// Pure parse of one ffprobe `-show_streams -show_format`
/// JSON document into (subtitles, audio, media). An
/// attached-picture stream (album cover) is not video.
fn parse_probe(v: &serde_json::Value) -> (Vec<SubtitleTrack>, Vec<AudioTrack>, MediaInfo) {
    let streams = v.get("streams").and_then(|s| s.as_array()).cloned().unwrap_or_default();
    let sub_doc = serde_json::json!({"streams": streams.iter()
        .filter(|st| st.get("codec_type").and_then(|t| t.as_str()) == Some("subtitle"))
        .cloned().collect::<Vec<_>>()});
    let subs = parse_subtitle_tracks(&sub_doc);
    let audio = parse_audio_tracks(v);
    let video_stream = streams.iter().find(|st| {
        st.get("codec_type").and_then(|t| t.as_str()) == Some("video")
            && st.get("disposition").and_then(|d| d.get("attached_pic"))
                .and_then(|a| a.as_i64()).unwrap_or(0) == 0
    });
    let has_video = video_stream.is_some();
    let dim = |st: Option<&serde_json::Value>, k: &str| -> i32 {
        st.and_then(|s| s.get(k)).and_then(|x| x.as_i64()).unwrap_or(0) as i32
    };
    let codec = |st: Option<&serde_json::Value>| -> String {
        st.and_then(|s| s.get("codec_name")).and_then(|x| x.as_str())
            .unwrap_or("").to_string()
    };
    let audio_stream = streams.iter()
        .find(|st| st.get("codec_type").and_then(|t| t.as_str()) == Some("audio"));
    let fmt = v.get("format");
    let tag = |k: &str| fmt.and_then(|f| f.get("tags")).and_then(|t| t.get(k))
        .and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
    let duration = fmt.and_then(|f| f.get("duration"))
        .and_then(|d| d.as_f64().or_else(|| d.as_str().and_then(|s| s.parse().ok())))
        .unwrap_or(0.0);
    (subs, audio, MediaInfo {
        has_video, title: tag("title"), artist: tag("artist"),
        album: tag("album"), duration, artwork: None,
        width: dim(video_stream, "width"),
        height: dim(video_stream, "height"),
        video_codec: codec(video_stream),
        audio_codec: codec(audio_stream),
    })
}

struct ProbeResult {
    src: String,
    subs: Vec<SubtitleTrack>,
    chapters: Vec<Chapter>,
    audio: Vec<AudioTrack>,
    media: MediaInfo,
}

/// Probe worker body (thread): streams/format in one
/// ffprobe, chapters in another, embedded cover art
/// extracted to the cache for audio-only files. Local
/// files only for artwork; URLs probe metadata only.
fn probe_all(src: &str) -> ProbeResult {
    let out = Command::new("ffprobe")
        .args(["-v", "quiet", "-print_format", "json", "-show_streams", "-show_format", "--"])
        .arg(src).output();
    let (subs, audio, mut media) = match out {
        Ok(o) => parse_probe(&serde_json::from_slice::<serde_json::Value>(&o.stdout)
            .unwrap_or(serde_json::Value::Null)),
        Err(_) => (Vec::new(), Vec::new(), MediaInfo::default()),
    };
    let chapters = probe_chapters(src);
    if !media.has_video && !src.contains("://") {
        let dir = markhor_core::data_dir().join("player-art");
        let _ = std::fs::create_dir_all(&dir);
        let mut hash: u64 = 0xcbf29ce484222325;
        for b in src.bytes() { hash = (hash ^ b as u64).wrapping_mul(0x100000001b3); }
        let art = dir.join(format!("{:016x}.png", hash));
        if !art.exists() {
            let _ = Command::new("ffmpeg")
                .args(["-y", "-loglevel", "error", "-i"]).arg(src)
                .args(["-map", "0:v:0", "-frames:v", "1", "-vf", "scale=480:-1"])
                .arg(&art)
                .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
                .status();
        }
        if art.exists() && std::fs::metadata(&art).map(|m| m.len() > 0).unwrap_or(false) {
            media.artwork = Some(art);
        }
    }
    ProbeResult { src: src.to_string(), subs, chapters, audio, media }
}

/// Resume is offered only well into a file and not at
/// its tail (a finished file restarts from 0).
fn resume_valid(pos: f64, dur: f64) -> bool {
    pos > 10.0 && (dur <= 0.0 || pos < dur - 10.0)
}

/// Trim range validation (pure): both points set, in
/// order, at least half a second, inside the media.
fn trim_range(start: Option<f64>, end: Option<f64>, dur: f64) -> Result<(f64, f64), String> {
    let (Some(a), Some(b)) = (start, end) else {
        return Err("Set trim In and Out points first (I / O)".into());
    };
    if b - a < 0.5 {
        return Err("Trim selection is too short".into());
    }
    if a < 0.0 || (dur > 0.0 && b > dur + 0.5) {
        return Err("Trim points are outside the media".into());
    }
    Ok((a, if dur > 0.0 { b.min(dur) } else { b }))
}

/// First free `<stem>-trim[-N].<ext>` name in `dir`.
fn trim_export_target(dir: &std::path::Path, src: &str) -> std::path::PathBuf {
    let p = std::path::Path::new(src);
    let stem = p.file_stem().map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "media".into());
    let ext = p.extension().map(|e| e.to_string_lossy().to_string())
        .filter(|e| !e.is_empty()).unwrap_or_else(|| "mp4".into());
    let mut cand = dir.join(format!("{}-trim.{}", stem, ext));
    let mut n = 2;
    // R15: symlink_metadata — a dangling symlink at the
    // target name was overwritten through the link.
    while std::fs::symlink_metadata(&cand).is_ok() {
        cand = dir.join(format!("{}-trim-{}.{}", stem, n, ext));
        n += 1;
    }
    cand
}

/// Stall rule (pure): playing, unpaused, position has
/// not advanced for over 3 s while the backend lives.
fn is_stalled(playing: bool, paused: bool, idle_secs: f64) -> bool {
    playing && !paused && idle_secs > 3.0
}

/// Buffered fraction for the scrubber (pure, clamped;
/// never behind the played fraction).
fn buffered_frac(pos: f64, buffered: f64, dur: f64) -> f64 {
    if dur <= 0.0 { return 0.0; }
    (buffered / dur).clamp((pos / dur).clamp(0.0, 1.0), 1.0)
}

/// Parse `pactl list short sinks` + default sink name.
fn parse_sinks(list: &str, default: &str) -> (Vec<String>, String) {
    let sinks: Vec<String> = list.lines()
        .filter_map(|l| l.split_whitespace().nth(1).map(|s| s.to_string()))
        .collect();
    (sinks, default.trim().to_string())
}

/// Short human label for a sink name.
fn sink_label(name: &str) -> String {
    if name.is_empty() { return "System".into(); }
    let tail = name.rsplit('.').next().unwrap_or(name);
    tail.replace('_', " ")
}

/// The mpv command line (without argv[0]). `--wid` embeds
/// mpv's video into our stage child window (the documented
/// embedding interface); `--osc=no` and
/// `--input-default-bindings=no` keep mpv's own controls
/// out — this window's controls are the only ones.
/// `--force-window=yes` gives audio-only files a stage
/// surface too. `--vo=gpu,x11` is load-bearing: with the
/// default VO, a machine where the GPU context fails
/// (Xvfb, RDP, no DRI3 — measured 2026-12-26, mpv 0.37)
/// falls back through VOs and the fallback window is a
/// separate top-level window, --wid ignored. The explicit
/// list keeps GPU rendering where it works and embeds via
/// the x11 VO where it does not. `--sid` carries the
/// per-type mpv track ID;
/// `--no-terminal` silences mpv's terminal status line
/// completely, so position/duration are read over the JSON
/// IPC socket at `ipc_path` instead of being parsed from
/// stderr (which stays empty under mpv). Fullscreen is
/// this window's state, never the backend's.
fn mpv_args(speed: f64, volume: i32, wid: u32, seek: f64, sub: Option<&SubtitleTrack>, audio: Option<&AudioTrack>, ipc_path: &str, aspect: AspectMode, src: &str) -> Vec<String> {
    let mut a = vec![
        "--no-terminal".to_string(),
        format!("--wid={}", wid),
        "--osc=no".to_string(),
        "--input-default-bindings=no".to_string(),
        "--force-window=yes".to_string(),
        "--vo=gpu,x11".to_string(),
        // r100fix1 codec/perf (owner: codecs slow,
        // processing slowly, looks bad): hardware
        // decode when the machine has it (auto-safe
        // falls back cleanly), all-core software
        // decode otherwise, generous cache so a slow
        // disk/USB source does not stutter, and
        // frame-drop only as a last resort.
        "--hwdec=auto-safe".to_string(),
        "--vd-lavc-threads=0".to_string(),
        "--cache=yes".to_string(),
        "--demuxer-max-bytes=64MiB".to_string(),
        "--demuxer-readahead-secs=20".to_string(),
        "--framedrop=vo".to_string(),
        format!("--input-ipc-server={}", ipc_path),
        format!("--speed={}", speed),
        format!("--volume={}", volume),
    ];
    if seek > 0.5 {
        a.push(format!("--start={:.1}", seek));
    }
    match sub {
        Some(t) => a.push(format!("--sid={}", t.mpv_sid)),
        None => a.push("--sid=no".to_string()),
    }
    if let Some(t) = audio {
        a.push(format!("--aid={}", t.mpv_aid));
    }
    match aspect {
        AspectMode::Fill => a.push("--panscan=1".to_string()),
        AspectMode::Stretch => a.push("--keepaspect=no".to_string()),
        m => {
            if let Some(r) = m.ratio() {
                a.push(format!("--video-aspect-override={:.6}", r));
            }
        }
    }
    // R15: "--" — a source named like an mpv option
    // (--script=..., --input-ipc-server=...) must stay a
    // source, never become a flag.
    a.push("--".to_string());
    a.push(src.to_string());
    a
}

/// The ffplay command line (without argv[0]). ffplay has
/// no embed option and ignores SDL_WINDOWID (measured
/// 2026-12-24, ffplay 9.1), so it starts at the stage size
/// borderless and its window is adopted into the stage by
/// _NET_WM_PID (see Player::try_embed). `-x/-y` only set
/// the initial size; later stage resizes configure the
/// adopted window and SDL scales the video (letterboxed).
fn ffplay_args(speed: f64, volume: i32, seek: f64, stage_w: i32, stage_h: i32, srt_sidecar: Option<&str>, audio: Option<&AudioTrack>, aspect: AspectMode, src: &str) -> Vec<String> {
    let mut a = vec![
        "-autoexit".to_string(), "-loglevel".to_string(), "info".to_string(),
        "-noborder".to_string(),
        "-x".to_string(), stage_w.max(1).to_string(),
        "-y".to_string(), stage_h.max(1).to_string(),
        "-window_title".to_string(), "Player".to_string(),
        // r100fix1 codec/perf: all-core decode +
        // framedrop so a slow codec degrades to
        // dropped frames, never a frozen stage.
        "-threads".to_string(), "0".to_string(),
        "-framedrop".to_string(),
    ];
    if seek > 0.5 {
        a.push("-ss".to_string());
        a.push(format!("{:.1}", seek));
    }
    a.push("-volume".to_string());
    a.push(volume.clamp(0, 100).to_string());
    // R114 accurate seek: ffplay -ss alone lands on the
    // previous keyframe (measured: -ss 15 on a 10s-GOP file
    // plays from 9.89, -ss 9.9 from 0), so every seek and
    // every restart-in-place (mute/volume/speed) replayed
    // up to a GOP. trim/atrim discard the keyframe-to-target
    // span and reset timestamps; the status clock is then
    // relative and position() adds pos_base = seek.
    // Composition order: subtitles first (absolute cue
    // times), then trim, then aspect, then speed setpts on
    // the reset clock. Audio: atrim then atempo.
    let mut vf: Vec<String> = Vec::new();
    if let Some(srt) = srt_sidecar {
        vf.push(format!("subtitles={}", srt.replace(':', "\\:")));
    }
    let mut af: Vec<String> = Vec::new();
    if seek > 0.5 {
        vf.push(format!("trim=start={:.3},setpts=PTS-STARTPTS", seek));
        af.push(format!("atrim=start={:.3},asetpts=PTS-STARTPTS", seek));
    }
    if let Some(f) = ffplay_aspect_filter(aspect, stage_w, stage_h) {
        vf.push(f);
    }
    if (speed - 1.0).abs() > 0.01 {
        vf.push(format!("setpts=PTS/{:.2}", speed));
        af.push(format!("atempo={:.2}", speed.clamp(0.5, 2.0)));
    }
    if !vf.is_empty() {
        a.push("-vf".to_string());
        a.push(vf.join(","));
    }
    if !af.is_empty() {
        a.push("-af".to_string());
        a.push(af.join(","));
    }
    if let Some(t) = audio {
        // ffplay -ast takes the global stream index.
        a.push("-ast".to_string());
        a.push(t.stream_index.to_string());
    }
    a.push("--".to_string());
    a.push(src.to_string());
    a
}

/// Volume actually sent to the backend: mute wins, the
/// slider value is kept for unmute.
fn effective_volume(volume: i32, muted: bool) -> i32 {
    if muted { 0 } else { volume.clamp(0, 100) }
}

/// Seek-by-seconds target, clamped inside the media (a
/// forward seek past the end lands just before it, never
/// past it, so the backend does not instantly finish).
fn seek_target(pos: f64, delta: f64, dur: f64) -> f64 {
    if dur <= 0.0 {
        return (pos + delta).max(0.0);
    }
    (pos + delta).clamp(0.0, (dur - 0.5).max(0.0))
}

/// Which root child is the backend's window: the one whose
/// _NET_WM_PID is the spawned child pid. Pure selection so
/// the adoption rule is testable without an X server.
fn embed_candidate<'a>(windows: &'a [(u32, Option<u32>)], pid: u32) -> Option<u32> {
    windows.iter().find(|(_, p)| *p == Some(pid)).map(|(w, _)| *w)
}

/// One JSON IPC get_property request line. request_id 1 is
/// time-pos, 2 is duration (see parse_ipc_response); live
/// control commands use ids >= 100 (see ipc_command_line).
fn ipc_request(prop: &str, request_id: i64) -> String {
    format!("{{\"command\":[\"get_property\",\"{}\"],\"request_id\":{}}}\n", prop, request_id)
}

/// One live-control JSON IPC command line: `command` is the
/// mpv command array (["seek", 42.0, "absolute+exact"],
/// ["set_property", "volume", 60], ...). Built through
/// serde_json so strings/bools/numbers are escaped and
/// typed exactly as mpv expects (sid takes a number or
/// the string "no"; pause/mute take booleans).
fn ipc_command_line(command: serde_json::Value, request_id: i64) -> String {
    let mut line = serde_json::json!({"command": command, "request_id": request_id}).to_string();
    line.push('\n');
    line
}

/// mpv command arrays for every live control. Pure, so the
/// exact wire shape is unit-tested without mpv installed.
fn mpv_seek_command(target: f64) -> serde_json::Value {
    serde_json::json!(["seek", target.max(0.0), "absolute+exact"])
}
fn mpv_pause_command(paused: bool) -> serde_json::Value {
    serde_json::json!(["set_property", "pause", paused])
}
fn mpv_volume_command(volume: i32) -> serde_json::Value {
    serde_json::json!(["set_property", "volume", volume.clamp(0, 100)])
}
fn mpv_mute_command(muted: bool) -> serde_json::Value {
    serde_json::json!(["set_property", "mute", muted])
}
fn mpv_speed_command(speed: f64) -> serde_json::Value {
    serde_json::json!(["set_property", "speed", speed.clamp(0.25, 3.0)])
}
fn mpv_aid_command(sel: &AudioTrack) -> serde_json::Value {
    serde_json::json!(["set_property", "aid", sel.mpv_aid])
}
fn mpv_sid_command(sel: Option<&SubtitleTrack>) -> serde_json::Value {
    match sel {
        Some(t) => serde_json::json!(["set_property", "sid", t.mpv_sid]),
        None => serde_json::json!(["set_property", "sid", "no"]),
    }
}

/// Parse one JSON IPC reply line into (request_id, ok) for
/// live-control commands (ids >= 100). Events and the
/// position replies (ids 1/2) yield None here.
fn parse_ipc_command_reply(line: &str) -> Option<(i64, bool)> {
    let v: serde_json::Value = serde_json::from_str(line.trim()).ok()?;
    let id = v.get("request_id").and_then(|i| i.as_i64())?;
    if id < 100 {
        return None;
    }
    Some((id, v.get("error").and_then(|e| e.as_str()) == Some("success")))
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

/// mpv JSON IPC thread: owns the socket, polls
/// time-pos/duration into the shared state, and writes
/// live-control command lines queued by the UI thread on
/// `rx` (seek/volume/mute/speed/sid/pause — the running
/// mpv applies them, no restart). Command replies are
/// logged as PLAYER_IPC_OK/PLAYER_IPC_ERR with their
/// request_id so a proof can tell "queued" from "applied".
/// Connect retries cover mpv still starting. The thread
/// ends when mpv exits (EOF), the socket fails, or the UI
/// drops the sender (stop/new source); it removes the
/// socket file on the way out.
fn spawn_mpv_ipc(ipc_path: std::path::PathBuf, state: Arc<Mutex<(f64, f64)>>,
                 buffered: Arc<Mutex<f64>>,
                 rx: std::sync::mpsc::Receiver<String>) {
    std::thread::spawn(move || {
        let mut stream = None;
        for _ in 0..50 {
            match std::os::unix::net::UnixStream::connect(&ipc_path) {
                Ok(s) => { stream = Some(s); break; }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
            }
        }
        if let Some(stream) = stream {
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_millis(50)));
            let mut writer = match stream.try_clone() { Ok(w) => w, Err(_) => return };
            let mut reader = std::io::BufReader::new(stream);
            let mut line = String::new();
            let mut next_poll = std::time::Instant::now();
            'outer: loop {
                // Drain queued live-control commands first:
                // a seek must not wait behind a position poll.
                loop {
                    match rx.try_recv() {
                        Ok(cmd) => {
                            if writer.write_all(cmd.as_bytes()).is_err() {
                                break 'outer;
                            }
                        }
                        Err(std::sync::mpsc::TryRecvError::Empty) => break,
                        Err(std::sync::mpsc::TryRecvError::Disconnected) => break 'outer,
                    }
                }
                if std::time::Instant::now() >= next_poll {
                    next_poll = std::time::Instant::now()
                        + std::time::Duration::from_millis(250);
                    if writer.write_all(ipc_request("time-pos", 1).as_bytes()).is_err()
                        || writer.write_all(ipc_request("duration", 2).as_bytes()).is_err()
                        || writer.write_all(ipc_request("demuxer-cache-time", 3).as_bytes()).is_err() {
                        break;
                    }
                }
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) => break, // mpv exited
                    Ok(_) => {
                        if let Some((id, val)) = parse_ipc_response(&line) {
                            let mut st = state.lock().unwrap();
                            if id == 1 && val >= 0.0 { st.0 = val; }
                            if id == 2 && val > 0.0 { st.1 = val; }
                            if id == 3 && val >= 0.0 { *buffered.lock().unwrap() = val; }
                        } else if let Some((id, ok)) = parse_ipc_command_reply(&line) {
                            println!("PLAYER_IPC_{} id={}", if ok { "OK" } else { "ERR" }, id);
                        }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut => {}
                    Err(_) => break,
                }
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
        .args(["-v", "quiet", "-print_format", "json", "-show_chapters", "--"])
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

fn player_d(m: &markhor_theme::Metrics) -> i32 { (m.font_size - 11.0).max(0.0) as i32 }

/// Phase 5 layout: slim header (title/path/name +
/// List/Trim/Output actions), the stage, and a FLOATING
/// control bar rounded over the stage's bottom strip.
/// The backend child window occupies the stage above the
/// bar reserve, so the bar is never covered by video and
/// showing/hiding it never resizes the video (no flash).
/// Fullscreen and PiP drop header + lists; the bar stays.
/// Lists (Up Next / Recent / Chapters) toggle below the
/// stage; hiding them grows the stage. Trim mode adds a
/// second bar row. Pure; painting, hits, stage windows
/// and scene hashes all read this one geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    stage_x: i32, stage_y: i32, stage_w: i32, stage_h: i32,
    bar_x: i32, bar_y: i32, bar_w: i32, bar_h: i32,
    seek_y: i32, transport_y: i32, trim_y: i32, lists_y: i32,
    chrome: bool,
}

fn player_layout(w: i32, h: i32, m: &markhor_theme::Metrics,
                 fullscreen: bool, pip: bool, show_lists: bool, trim: bool) -> Layout {
    let (w, h) = (w.max(0), h.max(0));
    let bh = m.button_height.max(20);
    let chrome = !fullscreen && !pip;
    let stage_x = if chrome { 24.min(w) } else { 0 };
    let stage_y = if chrome { 52 + player_d(m) * 2 } else { 0 }; // R89 one header row
    let stage_w = (w - if chrome { 48 } else { 0 }).max(0);
    // r300fix batch1: fullscreen/PiP have NO status
    // strip — it stayed painted under the video while
    // the transport bar auto-hid, so fullscreen never
    // read as fullscreen (owner hardware verdict).
    let status_h = if chrome { 34 } else { 0 };
    let lists_h = if chrome && show_lists { 168 } else { 0 };
    let stage_h = (h - stage_y - lists_h - status_h).max(80);
    let bar_h = bh + 64 + if trim { bh + 8 } else { 0 };
    // Fullscreen bar is a centred QuickTime-width pill
    // floating over the video, not a full-width strip.
    let bar_w = if chrome {
        (stage_w - 32).max(0)
    } else {
        (stage_w - 32).max(0).min(880)
    };
    let bar_x = (stage_x + (stage_w - bar_w) / 2).clamp(0, w);
    let bar_y = (stage_y + stage_h - bar_h - 12).max(stage_y);
    Layout {
        stage_x, stage_y, stage_w, stage_h,
        bar_x, bar_y, bar_w, bar_h,
        seek_y: bar_y + 12,
        transport_y: bar_y + 44,
        trim_y: bar_y + 44 + bh + 8,
        lists_y: stage_y + stage_h + 8,
        chrome,
    }
}

/// Rect the backend video child window occupies.
/// Windowed: the stage above the floating-bar reserve
/// (bar never covers video). Fullscreen/PiP: the WHOLE
/// stage — the bar floats over the video and auto-hides,
/// so reserving its strip left a permanent black band
/// and shrank the picture (r300fix batch1).
fn video_rect(l: &Layout) -> (i32, i32, i32, i32) {
    if l.chrome {
        (l.stage_x, l.stage_y, l.stage_w,
         (l.stage_h - l.bar_h - 24).max(40))
    } else {
        (l.stage_x, l.stage_y, l.stage_w, l.stage_h.max(40))
    }
}

/// Seek track inside the floating bar: elapsed label
/// left (56), remaining/total right (100).
fn seek_track(l: &Layout) -> (i32, i32) {
    (l.bar_x + 68, (l.bar_w - 68 - 112).max(0))
}

/// Geometry of the three list columns, shared by painting, the
/// wheel handler and the scene-version hash so they can never
/// disagree. Columns: 24px margins, 16px gutters, rows
/// starting 22px below the heading (the layout's lists_y)
/// with the row rect 3px above the text baseline.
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

fn column_geometry(w: i32, h: i32, row_h: i32, heading_y: i32) -> ColumnGeometry {
    let col_w = ((w - 48 - 32) / 3).max(80);
    let col2_x = 24 + col_w + 16;
    let col3_x = col2_x + col_w + 16;
    let row_h = row_h.max(20);
    let step = row_h + 2;
    let top = heading_y + 22 - 3;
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


/// Bounded Player geometry (v0.0.195 neighbour audit,
/// kept): the empty-state box is capped at
/// player_empty_max_width and centred in the stage, the
/// heading ellipsises clear of a boxed Backend label, the
/// path row keeps its buttons inside the window while the
/// field shrinks, transport and volume rows shrink
/// proportionally inside the window, and neighbour widths
/// clamp at 0. Pure; PLAYER_EMPTY logs it (shown=1 only
/// with no source open).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EmptyGeom { cx: i32, cy: i32, w: i32 }

fn player_empty_geom(w: i32, h: i32, m: &markhor_theme::Metrics) -> EmptyGeom {
    // Centred in the stage: the empty state sits where the
    // video will, bounded by the stage width.
    let l = player_layout(w, h, m, false, false, true, false);
    EmptyGeom {
        cx: l.stage_x + l.stage_w / 2,
        cy: l.stage_y + l.stage_h / 2,
        w: m.player_empty_max_width.max(0).min(l.stage_w),
    }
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
               gap: i32, m: &markhor_theme::Metrics) -> RowGeom {
    let w = w.max(0);
    let start = start.clamp(0, w);
    let right = right_cap.min(pane_w(w, 24)).max(start);
    let gap = gap.max(0);
    let ws = markhor_appkit::bounded_button_row_gap(natural, right - start, gap, m);
    let mut xs = Vec::with_capacity(natural.len());
    let mut x = start;
    for &bw in &ws { xs.push(x.min(w)); x += bw + gap; }
    RowGeom { xs, ws }
}

/// Floating-bar control row segments (8 px gaps,
/// shrink proportionally when narrow) — VLC-style icon
/// transport (owner verdict 2026-12-30: not text boxes):
/// prev, play/pause, next, stop, speed, subtitles (CC),
/// audio track, mute, volume slider, playlist, PiP,
/// fullscreen. Segment 8 is the slider, the rest are
/// icon buttons (speed carries its value as text).
fn bar_geom(l: &Layout, m: &markhor_theme::Metrics) -> RowGeom {
    let d = player_d(m);
    // Aspect segment fits "Original" whole (it painted
    // "Origi…" at 52 px — r300fix batch1 screenshot).
    let natural = [40, 52, 40, 40, 56 + d * 4, 44, 44, 76 + d * 4, 40,
                   90, 40, 44, 44];
    let start = (l.bar_x + 12).min(l.bar_x + l.bar_w);
    let right = (l.bar_x + l.bar_w - 12).max(start).min(l.bar_x + l.bar_w);
    let mut ws = markhor_appkit::bounded_button_row_gap(&natural, right - start, 8, m);
    // Spare bar width goes to the volume slider so the
    // transport row spans the bar instead of huddling left.
    let used: i32 = ws.iter().sum::<i32>() + 8 * (ws.len() as i32 - 1);
    let extra = (right - start) - used;
    if extra > 0 && ws.len() > 9 {
        ws[9] += extra;
    }
    let mut xs = Vec::with_capacity(natural.len());
    let mut x = start;
    for &bw in &ws { xs.push(x.min(right)); x += bw + 8; }
    RowGeom { xs, ws }
}

/// Header toolbar row (Open File, Up Next toggle, Trim,
/// Output), right-aligned on the name line.
fn header_actions_geom(w: i32, m: &markhor_theme::Metrics) -> RowGeom {
    let d = player_d(m);
    let natural = [104 + d * 4, 96 + d * 4, 84 + d * 4, 64 + d * 4, 168 + d * 8];
    // R216: shared toolbar gap (was hard-coded 8).
    let total = markhor_appkit::toolbar_row_total(&natural, m);
    bounded_row(w, (w - 24 - total).max(24), w - 24, &natural,
        markhor_appkit::toolbar_gap(m), m)
}

/// One transport icon button on the dark control bar:
/// rounded chip + vector glyph (play/pause/prev/next/
/// stop/speaker/list/PiP/fullscreen/CC/audio), or a short
/// text label for the speed value. Registers its hit.
#[allow(clippy::too_many_arguments)]
fn icon_button(ctx: &cairo::Context, hits: &mut Hits, x: i32, y: i32, w: i32, h: i32,
               glyph: &str, active: bool, action: &str,
               state: (bool, bool), m: &markhor_theme::Metrics) {
    icon_button_enabled(ctx, hits, x, y, w, h, glyph, active, action, true, state, m);
}

/// Transport button that can be inert: dimmed chip/ink and a
/// disabled hit while no media is loaded (round-2 audit:
/// the whole VLC bar looked live over "No Video Open", Play
/// accent-filled).
#[allow(clippy::too_many_arguments)]
fn icon_button_enabled(ctx: &cairo::Context, hits: &mut Hits, x: i32, y: i32, w: i32, h: i32,
               glyph: &str, active: bool, action: &str, enabled: bool,
               state: (bool, bool), m: &markhor_theme::Metrics) {
    if w <= 0 || h <= 0 { return; }
    let (hovered, pressed) = state;
    let dim = if enabled { 1.0 } else { 0.38 };
    let ink = markhor_theme::Rgba(0.93, 0.93, 0.96, dim);
    // r300fix icon-first (VLC/QuickTime): no chip/border
    // at rest; background appears on hover, stronger on
    // press; active keeps an accent wash + dot below.
    if enabled && (pressed || hovered || active) {
        let fill = if pressed {
            markhor_theme::Rgba(1.0, 1.0, 1.0, 0.30)
        } else if hovered {
            markhor_theme::Rgba(1.0, 1.0, 1.0, 0.16)
        } else {
            markhor_theme::Rgba(0.35, 0.55, 0.95, 0.45)
        };
        markhor_render::fill_rounded(ctx, x as f64 + 1.0, y as f64 + 1.0,
            w as f64 - 2.0, h as f64 - 2.0, 7.0, fill);
    }
    if active && enabled {
        markhor_render::fill_rounded(ctx,
            x as f64 + w as f64 / 2.0 - 2.0, y as f64 + h as f64 - 4.0,
            4.0, 4.0, 2.0, markhor_theme::Rgba(0.45, 0.65, 1.0, 1.0));
    }
    let cx = x as f64 + w as f64 / 2.0;
    let cy = y as f64 + h as f64 / 2.0;
    markhor_render::set(ctx, ink);
    let tri = |ctx: &cairo::Context, cx: f64, cy: f64, r: f64, dir: f64| {
        ctx.move_to(cx - dir * r * 0.7, cy - r);
        ctx.line_to(cx + dir * r, cy);
        ctx.line_to(cx - dir * r * 0.7, cy + r);
        ctx.close_path();
        let _ = ctx.fill();
    };
    match glyph {
        "play" => tri(ctx, cx + 1.0, cy, 7.0, 1.0),
        "pause" => {
            ctx.rectangle(cx - 6.0, cy - 7.0, 4.5, 14.0);
            ctx.rectangle(cx + 1.5, cy - 7.0, 4.5, 14.0);
            let _ = ctx.fill();
        }
        "prev" => {
            ctx.rectangle(cx - 8.0, cy - 7.0, 3.0, 14.0);
            let _ = ctx.fill();
            tri(ctx, cx + 3.0, cy, 7.0, -1.0);
        }
        "next" => {
            tri(ctx, cx - 3.0, cy, 7.0, 1.0);
            ctx.rectangle(cx + 5.0, cy - 7.0, 3.0, 14.0);
            let _ = ctx.fill();
        }
        "stop" => {
            ctx.rectangle(cx - 6.0, cy - 6.0, 12.0, 12.0);
            let _ = ctx.fill();
        }
        "speaker" | "mute" => {
            ctx.move_to(cx - 8.0, cy - 3.0);
            ctx.line_to(cx - 4.0, cy - 3.0);
            ctx.line_to(cx + 1.0, cy - 8.0);
            ctx.line_to(cx + 1.0, cy + 8.0);
            ctx.line_to(cx - 4.0, cy + 3.0);
            ctx.line_to(cx - 8.0, cy + 3.0);
            ctx.close_path();
            let _ = ctx.fill();
            ctx.set_line_width(1.8);
            if glyph == "mute" {
                ctx.move_to(cx + 4.0, cy - 4.0);
                ctx.line_to(cx + 9.0, cy + 4.0);
                ctx.move_to(cx + 9.0, cy - 4.0);
                ctx.line_to(cx + 4.0, cy + 4.0);
                let _ = ctx.stroke();
            } else {
                ctx.arc(cx + 3.0, cy, 5.0, -0.9, 0.9);
                let _ = ctx.stroke();
                ctx.arc(cx + 3.0, cy, 8.0, -0.9, 0.9);
                let _ = ctx.stroke();
            }
        }
        "list" => {
            for i in 0..3 {
                let ly = cy - 6.0 + i as f64 * 6.0;
                ctx.rectangle(cx - 8.0, ly - 1.0, 3.0, 2.0);
                ctx.rectangle(cx - 3.0, ly - 1.0, 11.0, 2.0);
            }
            let _ = ctx.fill();
        }
        "pip" => {
            ctx.set_line_width(1.8);
            ctx.rectangle(cx - 9.0, cy - 7.0, 18.0, 14.0);
            let _ = ctx.stroke();
            ctx.rectangle(cx + 1.0, cy + 1.0, 6.0, 4.0);
            let _ = ctx.fill();
        }
        "fullscreen" => {
            ctx.set_line_width(2.0);
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                ctx.move_to(cx + sx * 3.0, cy + sy * 8.0);
                ctx.line_to(cx + sx * 8.0, cy + sy * 8.0);
                ctx.line_to(cx + sx * 8.0, cy + sy * 3.0);
            }
            let _ = ctx.stroke();
        }
        "cc" => {
            markhor_render::draw_text_box_vcenter(ctx, x as f64, y as f64,
                w as f64, h as f64, &m.font_family, m.small_font_size,
                markhor_render::Weight::Bold, ink, "CC", true);
        }
        "audio" => {
            // Music note: stem + flag + head.
            ctx.rectangle(cx + 3.0, cy - 8.0, 2.0, 13.0);
            let _ = ctx.fill();
            ctx.move_to(cx + 3.0, cy - 8.0);
            ctx.line_to(cx + 9.0, cy - 5.0);
            ctx.line_to(cx + 9.0, cy - 1.0);
            ctx.line_to(cx + 3.0, cy - 4.0);
            ctx.close_path();
            let _ = ctx.fill();
            ctx.arc(cx - 1.0, cy + 6.0, 4.0, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
        }
        label => {
            markhor_render::draw_text_box_vcenter(ctx, x as f64, y as f64,
                w as f64, h as f64, &m.font_family, m.small_font_size,
                markhor_render::Weight::Semibold, ink, label, true);
        }
    }
    if enabled {
        hits.push(x, y, w, h, action);
    } else {
        hits.push_disabled(x, y, w, h, action);
    }
}

struct ExportJob {
    progress: Arc<Mutex<f64>>,
    pid: Arc<Mutex<Option<u32>>>,
    rx: std::sync::mpsc::Receiver<Result<std::path::PathBuf, String>>,
    #[allow(dead_code)] // carried data, read by tests/debug paths
    out: std::path::PathBuf,
}

enum OutputMsg {
    Sinks(Vec<String>, String),
    #[allow(dead_code)] // carried data, read by tests/debug paths
    Status(String),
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
    muted: bool,
    fullscreen: bool,
    aspect: AspectMode,
    /// Stage child window the backend renders into, and
    /// the input-only overlay above it that routes clicks
    /// and wheel to this app (never to the backend).
    video_win: x11rb::protocol::xproto::Window,
    overlay_win: x11rb::protocol::xproto::Window,
    /// ARGB child carrying the floating control bar in
    /// fullscreen/PiP, above the video child (the parent
    /// painting sits UNDER the video, so a parent-painted
    /// bar was covered by the picture — r300fix batch1).
    bar_win: x11rb::protocol::xproto::Window,
    /// True while draw_body paints into bar_win's surface
    /// (bar + indicator only, transparent elsewhere).
    painting_bar: bool,
    /// ffplay's adopted window (child of video_win), once
    /// reparented; mpv creates its own under video_win.
    embedded: Option<x11rb::protocol::xproto::Window>,
    /// ffplay pid + adoption deadline + spawn instant +
    /// earliest adoption instant while its window has not
    /// appeared yet. The last is normally the spawn
    /// instant; MARKHOR_PLAYER_EMBED_DELAY_MS pushes it out
    /// so the proof can deterministically exercise the WM
    /// pre-map hold instead of racing it.
    pending_embed: Option<(u32, std::time::Instant, std::time::Instant, std::time::Instant)>,
    pid_atom: Option<x11rb::protocol::xproto::Atom>,
    adopt_atom: Option<x11rb::protocol::xproto::Atom>,
    /// Live-control queue into the mpv IPC thread (None
    /// under ffplay, or after the thread died — controls
    /// then fall back to restart-in-place).
    mpv_tx: Option<std::sync::mpsc::Sender<String>>,
    /// Next IPC request_id for live commands (>= 100).
    mpv_seq: i64,
    last_stage_click: Option<std::time::Instant>,
    /// Window geometry before a no-WM fullscreen fallback.
    fs_restore: Option<(i32, i32, i32, i32)>,
    subs: Vec<SubtitleTrack>,
    sub_sel: Option<usize>, // index into subs; None = off
    audio: Vec<AudioTrack>,
    audio_sel: Option<usize>,
    media: MediaInfo,
    buffered: Arc<Mutex<f64>>,
    positions: Vec<(String, f64, f64)>,
    show_lists: bool,
    pip: bool,
    pip_restore: Option<(i32, i32, i32, i32)>,
    indicator: Option<(String, std::time::Instant)>,
    last_pointer: std::time::Instant,
    bar_was_visible: bool,
    /// XFixes cursor currently hidden (fullscreen idle).
    cursor_hidden: bool,
    trim_mode: bool,
    trim_in: Option<f64>,
    trim_out: Option<f64>,
    export: Option<ExportJob>,
    probe_rx: Option<std::sync::mpsc::Receiver<ProbeResult>>,
    output_rx: Option<std::sync::mpsc::Receiver<OutputMsg>>,
    sinks: Vec<String>,
    sink_current: String,
    last_pos_seen: (f64, std::time::Instant),
    stalled: bool,
    chapters: Vec<Chapter>,
    path_text: String,
    path_c: usize,
    focus_path: bool,
    /// R89: path/URL entry is a dedicated modal opened
    /// from the single header row.
    url_modal: bool,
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
    /// Seek base added to the backend clock in position().
    /// R114: ffplay seek uses trim/atrim (see ffplay_args),
    /// which resets timestamps, so its status clock is
    /// relative to the seek target and position() adds
    /// pos_base = seek. mpv IPC time-pos is absolute:
    /// base 0 there.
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
    /// Shared appkit Open File panel (2026-12-30).
    panel: Option<markhor_appkit::OpenPanel>,
    /// R7 XDND drop target (drag media files onto Player).
    drop_target: markhor_appkit::xdnd::DropTarget,
}

impl Player {
    fn save(&self) {
        save_store(&Store {
            recents: self.recents.clone(),
            playlist: self.playlist.clone(),
            speed: self.speed,
            aspect: self.aspect.key().to_string(),
            volume: self.volume,
            muted: self.muted,
            fullscreen: self.fullscreen,
            positions: self.positions.clone(),
            show_lists: self.show_lists,
        });
    }

    fn layout(&self) -> Layout {
        player_layout(self.w, self.h, &self.theme.metrics, self.fullscreen, self.pip, self.show_lists, self.trim_mode)
    }

    /// Backend child rect: the video rect aspect-fit to
    /// the probed media size, centred. ffplay/SDL keeps
    /// the media aspect by resizing its window; handing
    /// it the full wide-but-short rect made it grow past
    /// the stage over the bar/lists (2026-12-30).
    fn fitted_video_rect(&self) -> (i32, i32, i32, i32) {
        let (vx, vy, vw, vh) = video_rect(&self.layout());
        match self.aspect {
            // Fill/Stretch use the whole stage; the
            // backend crops/distorts inside it.
            AspectMode::Fill | AspectMode::Stretch => (vx, vy, vw, vh),
            m => match m.ratio() {
                Some(r) => fit_rect(vx, vy, vw, vh,
                                    (r * 1000.0) as i32, 1000),
                None => fit_rect(vx, vy, vw, vh,
                                 self.media.width, self.media.height),
            },
        }
    }

    fn columns(&self) -> ColumnGeometry {
        column_geometry(self.w, self.h, self.theme.metrics.list_row_height, self.layout().lists_y)
    }

    /// Geometry of the floating-bar child window: the
    /// bar pill plus 56 px above it for the seek
    /// indicator. Window coordinates.
    fn bar_window_rect(&self) -> (i32, i32, i32, i32) {
        let l = self.layout();
        let top = (l.bar_y - 56).max(0);
        (l.bar_x, top, l.bar_w, l.bar_y + l.bar_h - top)
    }

    /// Place/map the stage child windows for the current
    /// layout and playback state. The stage is mapped only
    /// while a backend is running (its video fills it);
    /// stopped, the parent paints the black stage + hint.
    /// The overlay is raised above the video so clicks and
    /// wheel land here, not in mpv/ffplay.
    fn sync_stage_windows(&mut self) {
        use x11rb::protocol::xproto::ConfigureWindowAux;
        let (vx, vy, vw, vh) = self.fitted_video_rect();
        let aux = ConfigureWindowAux::new()
            .x(vx).y(vy)
            .width(vw.max(1) as u32).height(vh.max(1) as u32);
        let _ = self.conn.configure_window(self.video_win, &aux);
        let _ = self.conn.configure_window(self.overlay_win, &aux);
        // Floating bar child (fullscreen/PiP only): the
        // bar + seek indicator float OVER the video, so
        // they live in their own ARGB child above the
        // overlay. Windowed, the parent paints the bar
        // below the video reserve as before.
        let l = self.layout();
        let show_bar = !l.chrome && self.bar_visible()
            && self.source.is_some()
            && self.panel.is_none() && !self.url_modal;
        if show_bar {
            let (bx, by, bw, bh) = self.bar_window_rect();
            let _ = self.conn.configure_window(self.bar_win,
                &ConfigureWindowAux::new().x(bx).y(by)
                    .width(bw.max(1) as u32).height(bh.max(1) as u32));
            let root = self.conn.setup().roots[0].root;
            if markhor_x11::comp_off(&self.conn, root) {
                // No alpha without a compositor: shape to
                // the pill so corners show video, not black.
                markhor_render::shape_window_rounded(&self.conn, self.bar_win,
                    0, l.bar_y - by, bw, l.bar_h, 16.0);
            } else {
                markhor_render::clear_window_shape(&self.conn, self.bar_win);
            }
            let _ = self.conn.map_window(self.bar_win);
            let _ = self.conn.configure_window(self.bar_win,
                &ConfigureWindowAux::new().stack_mode(x11rb::protocol::xproto::StackMode::ABOVE));
        } else {
            let _ = self.conn.unmap_window(self.bar_win);
        }
        if let Some(ew) = self.embedded {
            let _ = self.conn.configure_window(ew, &ConfigureWindowAux::new()
                .x(0).y(0)
                .width(vw.max(1) as u32).height(vh.max(1) as u32));
        }
        // Audio-only: the parent paints the artwork view;
        // the backend window stays unmapped.
        // r100fix1: the open panel is painted in-window, so
        // the embedded backend window must hide while it is
        // up — it covered the panel (proof screenshot).
        // R114: same for the Open Path/URL modal — it was
        // painted under the embedded ffplay window, so its
        // field was unclickable and typed paths fell through
        // to playback shortcuts (proof: t/m/f/l in the path
        // toggled trim/mute/fullscreen/seek).
        if self.child.is_some() && self.media.has_video
            && self.panel.is_none() && !self.url_modal {
            let _ = self.conn.map_window(self.video_win);
            let _ = self.conn.map_window(self.overlay_win);
            let _ = self.conn.configure_window(self.overlay_win,
                &ConfigureWindowAux::new().stack_mode(x11rb::protocol::xproto::StackMode::ABOVE));
        } else {
            let _ = self.conn.unmap_window(self.overlay_win);
            let _ = self.conn.unmap_window(self.video_win);
        }
        let _ = self.conn.flush();
    }

    /// _MARKHOR_ADOPT_WINDOW root property: [ffplay_pid,
    /// player_window]. Set the instant ffplay is spawned —
    /// before SDL creates its window — so markhor-wm can
    /// hold that window unmapped at MapRequest (pre-map
    /// adoption: it is never visible as a separate window).
    /// Cleared on adoption, failure, stop and child exit.
    fn adopt_atom(&mut self) -> u32 {
        match self.adopt_atom {
            Some(a) => a,
            None => {
                let a = self.conn.intern_atom(false, b"_MARKHOR_ADOPT_WINDOW")
                    .ok().and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0);
                self.adopt_atom = Some(a);
                a
            }
        }
    }
    fn publish_adopt(&mut self, pid: u32) {
        let atom = self.adopt_atom();
        if atom != 0 {
            let root = self.conn.setup().roots[0].root;
            markhor_x11::set_cardinal(&self.conn, root, atom, &[pid, self.win]);
            let _ = self.conn.flush();
            println!("PLAYER_ADOPT_PUBLISH pid={} player={:#x}", pid, self.win);
        }
    }
    fn clear_adopt(&mut self) {
        let atom = self.adopt_atom();
        if atom != 0 {
            let root = self.conn.setup().roots[0].root;
            let _ = self.conn.delete_property(root, atom);
            let _ = self.conn.flush();
        }
    }

    /// Adopt ffplay's window into the stage. ffplay ignores
    /// SDL_WINDOWID/SDL_VIDEO_WINDOW_POS (measured), so its
    /// window is found by _NET_WM_PID and reparented; until
    /// it appears this retries each event-loop tick. The
    /// scan covers root children AND their children: under
    /// markhor-wm the pre-map hold keeps it an unmapped root
    /// child, but a foreign WM (or a lost race) frames it
    /// first, making it a grandchild inside a frame. On
    /// sight it is unmapped BEFORE reparenting (hide until
    /// reparent), then configured to the stage and mapped
    /// inside it. `was_mapped` in the log is the flash
    /// evidence: false = held pre-map, never seen separate.
    /// If it never appears, playback honestly continues in
    /// ffplay's own window and the status says so.
    fn try_embed(&mut self) {
        let Some((pid, deadline, started, not_before)) = self.pending_embed else { return };
        if std::time::Instant::now() < not_before {
            return;
        }
        if self.child.is_none() {
            self.pending_embed = None;
            self.clear_adopt();
            return;
        }
        let root = self.conn.setup().roots[0].root;
        let atom = match self.pid_atom {
            Some(a) => a,
            None => {
                let a = self.conn.intern_atom(false, b"_NET_WM_PID")
                    .ok().and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0);
                self.pid_atom = Some(a);
                a
            }
        };
        let mut windows: Vec<(u32, Option<u32>)> = Vec::new();
        if atom != 0 {
            let pid_of = |conn: &markhor_appkit::Conn, w: u32| {
                conn.get_property(false, w, atom,
                        x11rb::protocol::xproto::AtomEnum::CARDINAL, 0, 1)
                    .ok().and_then(|c| c.reply().ok())
                    .and_then(|r| r.value32().and_then(|mut v| v.next()))
            };
            if let Ok(tree) = self.conn.query_tree(root) {
                if let Ok(tree) = tree.reply() {
                    for w in tree.children {
                        if w == self.win {
                            continue;
                        }
                        windows.push((w, pid_of(&self.conn, w)));
                        if let Ok(sub) = self.conn.query_tree(w) {
                            if let Ok(sub) = sub.reply() {
                                for g in sub.children {
                                    if g != self.video_win && g != self.overlay_win {
                                        windows.push((g, pid_of(&self.conn, g)));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        if let Some(ew) = embed_candidate(&windows, pid) {
            let was_mapped = self.conn.get_window_attributes(ew)
                .ok().and_then(|c| c.reply().ok())
                .map(|a| a.map_state != x11rb::protocol::xproto::MapState::UNMAPPED)
                .unwrap_or(false);
            let l = self.layout();
            // Hide first, then reparent: between the two the
            // window is nowhere on screen.
            let _ = self.conn.unmap_window(ew);
            let _ = self.conn.reparent_window(ew, self.video_win, 0, 0);
            let (_, _, vw, vh) = self.fitted_video_rect();
            let _ = self.conn.configure_window(ew,
                &x11rb::protocol::xproto::ConfigureWindowAux::new()
                    .x(0).y(0)
                    .width(vw.max(1) as u32).height(vh.max(1) as u32));
            let _ = self.conn.map_window(ew);
            let _ = self.conn.flush();
            self.embedded = Some(ew);
            self.pending_embed = None;
            self.clear_adopt();
            self.sync_stage_windows();
            println!("PLAYER_EMBED backend=ffplay win={:#x} stage={}x{} was_mapped={} delay_ms={}",
                ew, l.stage_w, l.stage_h, was_mapped, started.elapsed().as_millis());
            return;
        }
        if std::time::Instant::now() > deadline {
            self.pending_embed = None;
            self.clear_adopt();
            self.status = "Playing in ffplay's own window — embedding failed".into();
            println!("PLAYER_EMBED_FAILED backend=ffplay pid={}", pid);
            self.draw();
        }
    }

    /// Queue one live-control command to the running mpv.
    /// True only when mpv is the backend, a child is
    /// running, and the IPC thread accepted the line —
    /// callers fall back to restart-in-place on false, so a
    /// dead IPC channel degrades to the old behaviour
    /// instead of silently dropping the control.
    fn mpv_live(&mut self, label: &str, command: serde_json::Value) -> bool {
        if self.backend != "mpv" || self.child.is_none() {
            return false;
        }
        let Some(tx) = &self.mpv_tx else { return false };
        self.mpv_seq += 1;
        let id = self.mpv_seq;
        if tx.send(ipc_command_line(command, id)).is_ok() {
            let pid = self.child.as_ref().map(|c| c.id()).unwrap_or(0);
            println!("PLAYER_LIVE backend=mpv action={} id={} pid={}", label, id, pid);
            true
        } else {
            self.mpv_tx = None;
            println!("PLAYER_LIVE_FAILED backend=mpv action={} (IPC thread gone, restarting)", label);
            false
        }
    }

    /// Seek the running backend to an absolute position:
    /// live IPC seek under mpv (same process, paused state
    /// untouched), restart-at-position under ffplay. From
    /// stopped, starts playback at the target.
    fn seek_absolute(&mut self, target: f64) {
        if self.child.is_some() && self.mpv_live("seek", mpv_seek_command(target)) {
            // Optimistic position; the IPC poll confirms it
            // within 250 ms and corrects any keyframe snap.
            let dur = self.state.lock().unwrap().1;
            *self.state.lock().unwrap() = (target, dur);
            return;
        }
        let was_paused = self.paused;
        self.play(target);
        if was_paused {
            self.toggle_pause();
        }
    }

    /// Fullscreen is THIS window's state (EWMH request to
    /// the WM; markhor-wm honours it). With no WM (bare
    /// Xvfb) fall back to sizing the window to the screen
    /// and restoring the old geometry on exit. The backend
    /// is never restarted: the stage simply grows.
    fn set_fullscreen(&mut self, on: bool) {
        if self.fullscreen == on {
            return;
        }
        self.fullscreen = on;
        self.save();
        let root = self.conn.setup().roots[0].root;
        let atom = |name: &[u8]| self.conn.intern_atom(false, name)
            .ok().and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0);
        let wm_check = atom(b"_NET_SUPPORTING_WM_CHECK");
        let has_wm = wm_check != 0 && self.conn.get_property(false, root, wm_check,
                x11rb::protocol::xproto::AtomEnum::WINDOW, 0, 1)
            .ok().and_then(|c| c.reply().ok())
            .map(|r| r.value_len > 0).unwrap_or(false);
        if has_wm {
            let state = atom(b"_NET_WM_STATE");
            let fs = atom(b"_NET_WM_STATE_FULLSCREEN");
            if state != 0 && fs != 0 {
                let ev = x11rb::protocol::xproto::ClientMessageEvent::new(
                    32, self.win, state,
                    [if on { 1 } else { 0 }, fs, 0, 1, 0]);
                let _ = self.conn.send_event(false, root,
                    x11rb::protocol::xproto::EventMask::SUBSTRUCTURE_REDIRECT
                        | x11rb::protocol::xproto::EventMask::SUBSTRUCTURE_NOTIFY,
                    ev);
            }
        } else if on {
            if let Ok(g) = self.conn.get_geometry(self.win) {
                if let Ok(g) = g.reply() {
                    self.fs_restore = Some((g.x as i32, g.y as i32, g.width as i32, g.height as i32));
                }
            }
            let (sw, sh) = self.conn.get_geometry(root)
                .ok().and_then(|c| c.reply().ok())
                .map(|g| (g.width as u32, g.height as u32)).unwrap_or((1280, 720));
            let _ = self.conn.configure_window(self.win,
                &x11rb::protocol::xproto::ConfigureWindowAux::new()
                    .x(0).y(0).width(sw).height(sh));
            self.w = sw as i32;
            self.h = sh as i32;
        } else if let Some((x, y, w, h)) = self.fs_restore.take() {
            let _ = self.conn.configure_window(self.win,
                &x11rb::protocol::xproto::ConfigureWindowAux::new()
                    .x(x).y(y).width(w.max(1) as u32).height(h.max(1) as u32));
            self.w = w;
            self.h = h;
        }
        println!("PLAYER_FULLSCREEN on={} wm={}", on, has_wm);
        self.status = if on { "Fullscreen — Esc or F to exit".into() } else { "Fullscreen off".into() };
        // Controls show on entry, then auto-hide on the
        // normal 3 s pointer-idle clock.
        self.last_pointer = std::time::Instant::now();
        self.sync_cursor();
        self.sync_stage_windows();
        self.draw();
    }

    fn bar_visible(&self) -> bool {
        // Windowed (chrome) the transport bar is always
        // there, VLC-style; only fullscreen/PiP auto-hide
        // it after 3 s without pointer movement. Any
        // pointer motion/click refreshes last_pointer
        // (overlay selects POINTER_MOTION too — motion
        // over the video itself must count, r300fix).
        // Nothing loaded: no bar at all (QuickTime) —
        // a full row of disabled-grey controls over the
        // empty state was the r300 verdict look.
        if self.source.is_none() {
            return false;
        }
        self.layout().chrome
            || self.child.is_none() || self.paused || self.seek_drag.is_some()
            || self.trim_mode || self.stalled
            || self.last_pointer.elapsed() < std::time::Duration::from_secs(3)
    }

    /// Hide the pointer with the controls in fullscreen
    /// (QuickTime behaviour), show it again the moment
    /// controls return. XFixes hide/show is per-window
    /// and counted, so only flip on a real change.
    fn sync_cursor(&mut self) {
        let want_hidden = self.fullscreen && self.child.is_some()
            && !self.paused && !self.bar_visible();
        if want_hidden == self.cursor_hidden {
            return;
        }
        self.cursor_hidden = want_hidden;
        use x11rb::protocol::xfixes::ConnectionExt as _;
        let _ = self.conn.xfixes_query_version(5, 0);
        for win in [self.win, self.overlay_win] {
            if want_hidden {
                let _ = self.conn.xfixes_hide_cursor(win);
            } else {
                let _ = self.conn.xfixes_show_cursor(win);
            }
        }
        println!("PLAYER_CURSOR hidden={}", want_hidden);
        let _ = self.conn.flush();
    }

    fn show_indicator(&mut self, text: String) {
        self.indicator = Some((text, std::time::Instant::now()));
    }

    /// Persist the current position for resume (or clear
    /// it when effectively finished).
    fn remember_position(&mut self) {
        let Some(src) = self.source.clone() else { return };
        let (pos, dur) = self.position();
        self.positions.retain(|(s, _, _)| s != &src);
        if resume_valid(pos, dur) {
            self.positions.insert(0, (src, pos, dur));
            self.positions.truncate(50);
        }
        self.save();
    }

    fn resume_for(&self, src: &str) -> f64 {
        self.positions.iter().find(|(s, _, _)| s == src)
            .map(|(_, pos, dur)| if resume_valid(*pos, *dur) { *pos } else { 0.0 })
            .unwrap_or(0.0)
    }

    /// Poll worker channels (probe / trim export /
    /// output picker). Called every loop tick; never
    /// blocks.
    fn poll_workers(&mut self) {
        if let Some(rx) = &self.probe_rx {
            if let Ok(r) = rx.try_recv() {
                self.probe_rx = None;
                if self.source.as_deref() == Some(r.src.as_str()) {
                    self.subs = r.subs;
                    self.chapters = r.chapters;
                    self.audio = r.audio;
                    if self.audio_sel.map(|i| i >= self.audio.len()).unwrap_or(false) {
                        self.audio_sel = None;
                    }
                    self.media = r.media;
                    println!("PLAYER_PROBE src={} subtitles={} audio={} chapters={} has_video={} size={}x{} vcodec={} acodec={} artwork={}",
                        r.src, self.subs.len(), self.audio.len(), self.chapters.len(),
                        self.media.has_video, self.media.width, self.media.height,
                        self.media.video_codec, self.media.audio_codec,
                        self.media.artwork.is_some());
                    self.sync_stage_windows();
                    self.draw();
                }
            }
        }
        if let Some(job) = &self.export {
            if let Ok(result) = job.rx.try_recv() {
                self.export = None;
                match result {
                    Ok(path) => {
                        self.status = format!("Trim exported to {}", path.to_string_lossy());
                        println!("PLAYER_TRIM_EXPORTED path={}", path.to_string_lossy());
                    }
                    Err(e) => {
                        self.status = format!("Trim export failed: {}", e);
                        println!("PLAYER_TRIM_EXPORT_FAIL error={}", e);
                    }
                }
                self.draw();
            }
        }
        let mut output_changed = false;
        if let Some(rx) = &self.output_rx {
            while let Ok(msg) = rx.try_recv() {
                match msg {
                    OutputMsg::Sinks(sinks, current) => {
                        self.sinks = sinks;
                        self.sink_current = current;
                        println!("PLAYER_OUTPUT sinks={} current={}", self.sinks.len(), self.sink_current);
                    }
                    OutputMsg::Status(text) => {
                        self.status = text;
                    }
                }
                output_changed = true;
            }
        }
        if output_changed {
            self.draw();
        }
    }

    fn fetch_outputs(&mut self) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.output_rx = Some(rx);
        std::thread::spawn(move || {
            let list = Command::new("pactl").args(["list", "short", "sinks"]).output()
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
            let default = Command::new("pactl").args(["get-default-sink"]).output()
                .map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
            let (sinks, current) = parse_sinks(&list, &default);
            let _ = tx.send(OutputMsg::Sinks(sinks, current));
        });
    }

    fn cycle_output(&mut self) {
        if self.sinks.is_empty() {
            self.status = "No audio outputs found (PulseAudio/PipeWire not answering)".into();
            self.fetch_outputs();
            return;
        }
        let cur = self.sinks.iter().position(|s| s == &self.sink_current).unwrap_or(0);
        let next = self.sinks[(cur + 1) % self.sinks.len()].clone();
        self.sink_current = next.clone();
        self.status = format!("Audio output: {}", sink_label(&next));
        println!("PLAYER_OUTPUT_SET sink={}", next);
        std::thread::spawn(move || {
            let _ = Command::new("pactl").args(["set-default-sink", &next])
                .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
        });
    }

    fn set_pip(&mut self, on: bool) {
        if self.pip == on { return; }
        self.pip = on;
        let root = self.conn.setup().roots[0].root;
        let atom = |name: &[u8]| self.conn.intern_atom(false, name)
            .ok().and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0);
        let (state, above) = (atom(b"_NET_WM_STATE"), atom(b"_NET_WM_STATE_ABOVE"));
        if state != 0 && above != 0 {
            let ev = x11rb::protocol::xproto::ClientMessageEvent::new(
                32, self.win, state, [if on { 1 } else { 0 }, above, 0, 1, 0]);
            let _ = self.conn.send_event(false, root,
                x11rb::protocol::xproto::EventMask::SUBSTRUCTURE_REDIRECT
                    | x11rb::protocol::xproto::EventMask::SUBSTRUCTURE_NOTIFY, ev);
        }
        if on {
            if let Ok(g) = self.conn.get_geometry(self.win) {
                if let Ok(g) = g.reply() {
                    self.pip_restore = Some((g.x as i32, g.y as i32, g.width as i32, g.height as i32));
                }
            }
            let _ = self.conn.configure_window(self.win,
                &x11rb::protocol::xproto::ConfigureWindowAux::new()
                    .width(520).height(340));
            self.w = 520; self.h = 340;
            self.status = "Picture in Picture — PiP button or menu to restore".into();
        } else if let Some((x, y, w, h)) = self.pip_restore.take() {
            let _ = self.conn.configure_window(self.win,
                &x11rb::protocol::xproto::ConfigureWindowAux::new()
                    .x(x).y(y).width(w.max(1) as u32).height(h.max(1) as u32));
            self.w = w; self.h = h;
            self.status = "Picture in Picture off".into();
        }
        println!("PLAYER_PIP on={}", on);
        self.sync_stage_windows();
        self.draw();
    }

    fn start_trim_export(&mut self) {
        let Some(src) = self.source.clone() else {
            self.status = "Open a file first".into(); return;
        };
        if self.export.is_some() {
            self.status = "Trim export already running".into(); return;
        }
        let (_, dur) = self.position();
        let (a, b) = match trim_range(self.trim_in, self.trim_out, dur) {
            Ok(r) => r,
            Err(e) => { self.status = e; return; }
        };
        let dir = markhor_core::home_dir().join("Videos");
        let _ = std::fs::create_dir_all(&dir);
        let out = trim_export_target(&dir, &src);
        let progress = Arc::new(Mutex::new(0.0f64));
        let pid = Arc::new(Mutex::new(None));
        let (tx, rx) = std::sync::mpsc::channel();
        {
            let (progress, pid, out2) = (progress.clone(), pid.clone(), out.clone());
            std::thread::spawn(move || {
                let result = (|| -> Result<std::path::PathBuf, String> {
                    let mut child = Command::new("ffmpeg")
                        .args(["-y", "-loglevel", "error", "-nostats",
                               "-progress", "pipe:1",
                               "-ss", &format!("{:.3}", a),
                               "-to", &format!("{:.3}", b),
                               "-i", &src, "-c", "copy"])
                        .arg(&out2)
                        .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())
                        .spawn().map_err(|e| format!("ffmpeg failed to start: {}", e))?;
                    *pid.lock().unwrap() = Some(child.id());
                    if let Some(stdout) = child.stdout.take() {
                        let reader = std::io::BufReader::new(stdout);
                        for line in reader.lines() {
                            let Ok(line) = line else { break };
                            if let Some(v) = line.strip_prefix("out_time_ms=") {
                                if let Ok(us) = v.trim().parse::<f64>() {
                                    *progress.lock().unwrap() =
                                        (us / 1_000_000.0 / (b - a)).clamp(0.0, 1.0);
                                }
                            }
                        }
                    }
                    let status = child.wait().map_err(|e| e.to_string())?;
                    if status.success()
                        && std::fs::metadata(&out2).map(|m| m.len() > 0).unwrap_or(false) {
                        Ok(out2.clone())
                    } else {
                        let _ = std::fs::remove_file(&out2);
                        Err("ffmpeg could not export that range (cancelled, or codec copy unsupported)".into())
                    }
                })();
                let _ = tx.send(result);
            });
        }
        println!("PLAYER_TRIM_EXPORT start={:.2} end={:.2} out={}", a, b, out.to_string_lossy());
        self.status = format!("Exporting trim {} – {}…", fmt_t(a), fmt_t(b));
        self.export = Some(ExportJob { progress, pid, rx, out });
    }

    fn cancel_trim_export(&mut self) {
        if let Some(job) = &self.export {
            if let Some(pid) = *job.pid.lock().unwrap() {
                let _ = Command::new("kill").arg(pid.to_string()).status();
                println!("PLAYER_TRIM_EXPORT_CANCEL pid={}", pid);
                self.status = "Cancelling trim export…".into();
            }
        }
    }

    fn open_source(&mut self, src: &str, autoplay: bool) {
        // One canonical form for every entry path
        // (argv, panel, drop, Recent/Up Next click,
        // typed path/URL): file:// and ~/ resolved here.
        let normalized = normalize_source(src);
        let src = normalized.as_str();
        // Remember where the previous source stopped.
        if self.source.as_deref() != Some(src) {
            self.remember_position();
        }
        self.source = Some(src.to_string());
        self.path_text = src.to_string();
        self.path_c = self.path_text.len();
        // Streams/chapters/tags/artwork probe on a worker
        // thread (Phase 5 §5.3): opening never waits on
        // ffprobe, least of all for a URL.
        self.subs = Vec::new();
        self.sub_sel = None;
        self.audio = Vec::new();
        self.audio_sel = None;
        self.chapters = Vec::new();
        self.media = MediaInfo::default();
        self.trim_in = None;
        self.trim_out = None;
        self.stalled = false;
        {
            let (tx, rx) = std::sync::mpsc::channel();
            self.probe_rx = Some(rx);
            let src2 = src.to_string();
            std::thread::spawn(move || {
                let _ = tx.send(probe_all(&src2));
            });
        }
        self.scroll_chapters = 0;
        self.last_followed_chapter = None;
        self.scroll_recent = 0;
        *self.state.lock().unwrap() = (0.0, 0.0);
        *self.buffered.lock().unwrap() = 0.0;
        self.pos_base = 0.0;
        self.recents.retain(|r| r != src);
        self.recents.insert(0, src.to_string());
        self.recents.truncate(10);
        if let Some(i) = self.playlist.iter().position(|p| p == src) {
            self.current = Some(i);
        }
        self.save();
        let resume = self.resume_for(src);
        println!("PLAYER_OPEN src={} backend={} resume={:.1}", src, self.backend, resume);
        if autoplay {
            self.play(resume);
            if resume > 0.0 && self.child.is_some() {
                self.status = format!("Resumed at {} — Restart plays from the beginning", fmt_t(resume));
                self.show_indicator(format!("Resumed {}", fmt_t(resume)));
            }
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

    /// Seek to chapter `i` (live IPC seek under mpv,
    /// restart-at-position under ffplay — same mechanism
    /// as the seek bar).
    fn seek_to_chapter(&mut self, i: usize) {
        let Some(c) = self.chapters.get(i).cloned() else { return };
        // An explicit chapter step/click always brings the
        // target into view immediately, even when it is the
        // chapter already playing. Record it as followed so
        // the position stream restarting at the seek point
        // cannot bounce the list back to chapter 0.
        self.last_followed_chapter = Some(i);
        let g = self.columns();
        if g.visible > 0 {
            let next = follow_offset(self.scroll_chapters, i, self.chapters.len(), g.visible);
            if next != self.scroll_chapters {
                self.scroll_chapters = next;
                println!("PLAYER_SCROLL column=chapters offset={} max={} visible={} total={} reason=follow chapter={}",
                    next, max_scroll_offset(self.chapters.len(), g.visible), g.visible, self.chapters.len(), i);
            }
        }
        println!("PLAYER_CHAPTER index={} start={:.3} title={}", i, c.start, c.title);
        self.seek_absolute(c.start);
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
        // Missing-file check only: probing is async now,
        // and a backend that cannot decode reports through
        // its exit (PLAYER_PLAYBACK_FAILED), never a hang.
        if !src.contains("://") && !std::path::Path::new(&src).exists() {
            let name = std::path::Path::new(&src).file_name()
                .map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| src.clone());
            self.status = format!("{} is missing \u{2014} the file was moved or deleted", name);
            println!("PLAYER_UNPLAYABLE src={} reason=missing", src);
            return;
        }
        // Integrated stage: map it before spawning so the
        // backend's first frame lands inside this window.
        let l = self.layout();
        let vol = effective_volume(self.volume, self.muted);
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
            let audio = self.audio_sel.and_then(|i| self.audio.get(i));
            c.args(mpv_args(self.speed, vol, self.video_win, seek, sub, audio, &path.to_string_lossy(), self.aspect, &src));
            ipc_path = Some(path);
            c
        } else {
            let sidecar = if self.sub_sel.is_some() {
                let p = std::path::PathBuf::from(&src).with_extension("srt");
                if p.exists() { Some(p.to_string_lossy().to_string()) } else { None }
            } else { None };
            let mut c = Command::new("ffplay");
            let (_, _, vw, vh) = self.fitted_video_rect();
            let audio = self.audio_sel.and_then(|i| self.audio.get(i));
            c.args(ffplay_args(self.speed, vol, seek, vw, vh, sidecar.as_deref(), audio, self.aspect, &src));
            c
        };
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        // Round-4: spawn failure (backend removed or made
        // non-executable after the startup probe, resource
        // exhaustion) was silent — status kept claiming the
        // previous state. Name it and stay stopped.
        let spawned = cmd.spawn();
        if let Err(e) = &spawned {
            self.status = format!("Could not start {}: {}", self.backend, e);
            println!("PLAYER_SPAWN_FAILED backend={} err={}", self.backend, e);
            self.paused = false;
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
                let (tx, rx) = std::sync::mpsc::channel::<String>();
                spawn_mpv_ipc(path, self.state.clone(), self.buffered.clone(), rx);
                self.mpv_tx = Some(tx);
                self.mpv_seq = 100;
            }
            let pid = child.id();
            self.child = Some(child);
            self.paused = false;
            // mpv embeds itself via --wid; ffplay's window
            // is adopted by try_embed on the next ticks.
            // Publish the adoption pid NOW, before SDL can
            // create/map its window, so markhor-wm holds it
            // unmapped (pre-map adoption, no separate flash).
            self.embedded = None;
            if self.backend == "ffplay" {
                self.publish_adopt(pid);
                let now = std::time::Instant::now();
                let delay_ms: u64 = std::env::var("MARKHOR_PLAYER_EMBED_DELAY_MS")
                    .ok().and_then(|v| v.parse().ok()).unwrap_or(0);
                self.pending_embed = Some((pid,
                    now + std::time::Duration::from_secs(5), now,
                    now + std::time::Duration::from_millis(delay_ms)));
            } else {
                self.pending_embed = None;
            }
            self.sync_stage_windows();
            self.try_embed();
            let dur = self.state.lock().unwrap().1;
            if self.backend == "ffplay" && seek > 0.5 {
                self.pos_base = seek;
                *self.state.lock().unwrap() = (0.0, dur);
            } else {
                self.pos_base = 0.0;
                *self.state.lock().unwrap() = (seek, dur);
            }
            // (ffplay seek <= 0.5: no -ss/trim, clock absolute
            // from ~0, state seeded with seek above.)
            self.stalled = false;
            self.last_pos_seen = (seek, std::time::Instant::now());
            let up_next = self.current.and_then(|i| self.playlist.get(i + 1))
                .map(|n| format!(" \u{00b7} Up Next: {}", n.rsplit('/').next().unwrap_or(n)))
                .unwrap_or_default();
            self.status = format!("Playing via {} — Space pause, F fullscreen, M mute{}", self.backend, up_next);
            let sid = self.sub_sel.and_then(|i| self.subs.get(i)).map(|t| t.mpv_sid.to_string()).unwrap_or_else(|| "no".into());
            println!("PLAYER_PLAY src={} backend={} pid={} sid={} speed={} volume={} muted={} fullscreen={} stage={}x{} fitted={}x{} media={}x{} wid={:#x}", src, self.backend, pid, sid, self.speed, self.volume, self.muted, self.fullscreen, video_rect(&l).2, video_rect(&l).3, self.fitted_video_rect().2, self.fitted_video_rect().3, self.media.width, self.media.height, self.video_win);
        }
    }

    fn stop_child(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.paused = false;
        self.embedded = None;
        self.pending_embed = None;
        // Dropping the sender ends the IPC thread (it
        // removes the socket file); clearing the adoption
        // property releases any WM pre-map hold.
        self.mpv_tx = None;
        self.clear_adopt();
        self.sync_stage_windows();
    }

    fn toggle_pause(&mut self) {
        if self.child.is_some() {
            let want = !self.paused;
            // mpv: live pause property (the process keeps
            // running, IPC stays responsive, position holds).
            // ffplay: SIGSTOP/SIGCONT, its only pause.
            if !self.mpv_live("pause", mpv_pause_command(want)) {
                if let Some(c) = &self.child {
                    let sig = if want { "STOP" } else { "CONT" };
                    let _ = Command::new("kill").arg(format!("-{}", sig)).arg(c.id().to_string()).status();
                }
            }
            self.paused = want;
            if want { self.remember_position(); }
            let (pos, dur) = self.position();
            self.status = if self.paused {
                format!("Paused at {} / {}", fmt_t(pos), fmt_t(dur))
            } else {
                "Playing".into()
            };
            let pid = self.child.as_ref().map(|c| c.id()).unwrap_or(0);
            println!("PLAYER_PAUSE paused={} position={:.1} backend={} pid={}", self.paused, pos, self.backend, pid);
        }
    }

    /// Seek by seconds (arrow keys, J/L, menu), preserving
    /// paused; from stopped it starts playback at the target.
    fn seek_by(&mut self, delta: f64) {
        if self.source.is_none() {
            self.status = "Open a file first".into();
            return;
        }
        let (pos, dur) = self.position();
        let target = seek_target(pos, delta, dur);
        self.seek_absolute(target);
        self.show_indicator(format!("{} {:+.0}s \u{00b7} {}",
            if delta >= 0.0 { "\u{23e9}" } else { "\u{23ea}" }, delta, fmt_t(target)));
        println!("PLAYER_SEEK_BY delta={:.0} position={:.1} duration={:.1} paused={}", delta, target, dur, self.paused);
        self.draw();
    }

    fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        self.save();
        println!("PLAYER_MUTE muted={} volume={}", self.muted, self.volume);
        self.status = if self.muted { "Muted".into() } else { format!("Volume {}%", self.volume) };
        if !self.mpv_live("mute", mpv_mute_command(self.muted)) {
            self.restart_in_place();
        }
        self.draw();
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
        let g = self.columns();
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
        if !self.layout().chrome || !self.show_lists { return; }
        let g = self.columns();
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
        if !self.layout().chrome || !self.show_lists { return false; }
        let m = self.theme.metrics.clone();
        let g = self.columns();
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

    /// Retained-scene draw. Nodes: backdrop / header
    /// (title, backend, path field, Open/Add, name line) /
    /// stage+controls (video stage backdrop, seek bar +
    /// clock, transport, volume/mute) / lists (playlist,
    /// recents, chapters) / status. The video itself is a
    /// child window above the stage backdrop; the parent
    /// never paints frames. Path typing repaints the
    /// header only; playback progress the stage node only;
    /// an unchanged frame paints/presents 0.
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
        let l = self.layout();
        let header_h = if l.chrome { l.stage_y } else { 0 };
        let status_h = if l.chrome { 34 } else { 20 };
        let mut specs: Vec<NodeSpec> = Vec::new();
        specs.push(base(1, Bounds::new(0, 0, w, h), &|_| {}));
        {
            let b = Bounds::new(0, 0, w, header_h.min(h));
            let ctl = self.ctl_fp(b);
            let sub_label = match self.sub_sel.and_then(|i| self.subs.get(i)) {
                Some(t) => t.label.clone(),
                None => "Off".to_string(),
            };
            let head = (self.backend, self.path_text.clone(), self.path_c, self.focus_path,
                self.fullscreen, self.source.clone().unwrap_or_default(), sub_label, self.subs.len());
            let head_extra = format!("lists={} trim={} sink={} pip={} urlmodal={}",
                self.show_lists, self.trim_mode, self.sink_current, self.pip, self.url_modal);
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(head.0).str(&head.1).u64(head.2 as u64)
                    .bool(head.3).bool(caret && head.3).bool(head.4)
                    .str(&head.5).str(&head.6).u64(head.7 as u64).str(&head_extra);
            }));
        }
        {
            let b = Bounds::new(0, header_h, w, (l.lists_y - header_h).max(0));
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
                (seek_track(&l).1 as f64 * frac) as i32, ticks.join(";"),
                self.child.is_some() && !self.paused, self.fullscreen,
                self.speed, self.vol_drag.unwrap_or(self.volume), self.sub_sel.is_some(),
                self.seek_drag.map(|f| (f * 1000.0) as i32).unwrap_or(-1),
                self.muted, l.stage_h, self.child.is_some(), self.paused);
            let buffered = if self.backend == "ffplay"
                && self.source.as_deref().map(|x| !x.contains("://")).unwrap_or(false) {
                dur // local file: fully available
            } else { *self.buffered.lock().unwrap() };
            let stage_extra = format!(
                "buf={:.3} audio={:?}/{} pip={} bar={} trim={}/{:?}/{:?} ind={} stall={} video={} art={:?} title={} artist={} exp={}",
                buffered_frac(pos, buffered, dur), self.audio_sel, self.audio.len(),
                self.pip, self.bar_visible(), self.trim_mode, self.trim_in, self.trim_out,
                self.indicator.as_ref().map(|(t, _)| t.as_str()).unwrap_or(""),
                self.stalled, self.media.has_video,
                self.media.artwork.as_ref().map(|p| p.to_string_lossy().to_string()),
                self.media.title, self.media.artist,
                self.export.as_ref().map(|j| (*j.progress.lock().unwrap() * 100.0) as i32).unwrap_or(-1));
            specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&stage.0).str(stage.1).str(&stage.2)
                    .u64(stage.3 as u64).str(&stage.4).str(&stage.5)
                    .i32(stage.6).str(&stage.7).bool(stage.8).bool(stage.9)
                    .f64(stage.10).i32(stage.11).bool(stage.12).i32(stage.13)
                    .bool(stage.14).i32(stage.15).bool(stage.16).bool(stage.17)
                    .str(&stage_extra);
            }));
        }
        {
            let b = Bounds::new(0, l.lists_y, w, if l.chrome && self.show_lists { (h - status_h - l.lists_y).max(0) } else { 0 });
            let ctl = self.ctl_fp(b);
            let (pos, _) = self.position();
            let chapters: Vec<String> = self.chapters.iter()
                .map(|c| format!("{}|{}", fmt_t(c.start), c.title)).collect();
            let lists = (self.playlist.join(";"),
                self.current.map(|i| i as i64).unwrap_or(-1),
                self.recents.join(";"), chapters.join(";"),
                self.source.is_some(),
                current_chapter(&self.chapters, pos).map(|i| i as i64).unwrap_or(-1),
                self.scroll_playlist, self.scroll_recent, self.scroll_chapters, self.fullscreen);
            specs.push(base(4, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&lists.0).i64(lists.1).str(&lists.2)
                    .str(&lists.3).bool(lists.4).i64(lists.5)
                    .u64(lists.6 as u64).u64(lists.7 as u64).u64(lists.8 as u64)
                    .bool(lists.9);
            }));
        }
        {
            let b = Bounds::new(0, (h - status_h).max(0), w, status_h.min(h));
            let ctl = self.ctl_fp(b);
            let status = (self.status.clone(), self.fullscreen,
                self.backend, self.media.width, self.media.height,
                self.media.video_codec.clone(), self.media.audio_codec.clone(),
                self.speed, self.volume, self.muted,
                self.current, self.playlist.len());
            specs.push(base(5, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&status.0).bool(status.1).str(status.2)
                    .i32(status.3).i32(status.4).str(&status.5).str(&status.6)
                    .f64(status.7).i32(status.8).bool(status.9)
                    .i64(status.10.map(|i| i as i64).unwrap_or(-1))
                    .u64(status.11 as u64);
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
        // Fullscreen/PiP floating bar: repaint the bar
        // child (bar + indicator only, transparent
        // elsewhere) so it composites over the video.
        let l = self.layout();
        if !l.chrome && self.bar_visible() && self.source.is_some()
            && self.panel.is_none() && !self.url_modal {
            let (bx, by, bw, bh) = self.bar_window_rect();
            if bw > 0 && bh > 0 {
                let mut surf = markhor_render::new_surface(bw, bh);
                {
                    let ctx = cairo::Context::new(&surf).unwrap();
                    let mut fo = cairo::FontOptions::new().unwrap();
                    fo.set_antialias(cairo::Antialias::Gray);
                    ctx.set_font_options(&fo);
                    ctx.translate(-bx as f64, -by as f64);
                    self.painting_bar = true;
                    self.draw_body(ctx, m.clone(), t.clone());
                    self.painting_bar = false;
                }
                surf.flush();
                markhor_render::present(&self.conn, self.bar_win, &mut surf, 0, 0);
                let _ = self.conn.flush();
            }
        }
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

    /// v0.0.47 scene: fingerprint of the keyboard-focus
    /// ring + hover/pressed wash for hit regions from
    /// the previous frame intersecting `b`, so a state
    /// change repaints only the node(s) containing that
    /// control (r300fix: transport/header now render
    /// hover/pressed backgrounds).
    fn ctl_fp(&self, b: markhor_render::scene::Bounds) -> u64 {
        use markhor_render::scene::VersionBuilder;
        let mut v = VersionBuilder::new();
        for (x, y, w, h, action) in &self.hits.list {
            if *x < b.x + b.w && b.x < x + w && *y < b.y + b.h && b.y < y + h {
                let st = self.tracker.state(&self.hits, action);
                if st.focused || st.hovered || st.pressed {
                    v.str(action).bool(st.focused)
                        .bool(st.hovered).bool(st.pressed);
                }
            }
        }
        v.finish()
    }

    fn draw_body(&mut self, ctx: cairo::Context, m: markhor_theme::Metrics, t: markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        let l = self.layout();
        // r300fix: hover/pressed from previous frame hits
        // (hits are rebuilt below).
        let hovered_action = self.tracker.hovered(&self.hits);
        let st = |a: &str, tr: &markhor_appkit::HoverTracker,
                  hov: &Option<String>| -> (bool, bool) {
            (hov.as_deref() == Some(a),
             tr.is_pressed(a) && hov.as_deref() == Some(a))
        };
        let _ = &st;
        self.hits.clear();
        {
            // Fullscreen: black everywhere, stage + control
            // bar + status only. Normal: theme background.
            if self.fullscreen {
                ctx.set_source_rgb(0.0, 0.0, 0.0);
            } else {
                markhor_render::set(&ctx, t.colors.c(&t.colors.background));
            }
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            let eg = player_empty_geom(w, h, &m);
            let hg = header_geom(w, &m);
            let pg = path_geom(w, &m);
            let bg = bar_geom(&l, &m);
            let empty_log = format!(
                "shown={} cx={} cy={} w={} win_w={} backend_x={} path_right={} bar={},{},{}x{} heading_max={} stage={},{},{}x{} fullscreen={} pip={}",
                if self.source.is_none() && l.chrome { 1 } else { 0 },
                eg.cx, eg.cy, eg.w, w, hg.backend_x,
                pg.add_x + pg.add_w, l.bar_x, l.bar_y, l.bar_w, l.bar_h,
                hg.heading_max,
                l.stage_x, l.stage_y, l.stage_w, l.stage_h, self.fullscreen, self.pip);
            if self.empty_log != empty_log {
                println!("PLAYER_EMPTY {}", empty_log);
                self.empty_log = empty_log;
            }
            let sub_label = match self.sub_sel.and_then(|i| self.subs.get(i)) {
                Some(t) => t.label.clone(),
                None => "Off".to_string(),
            };
            let audio_label = match self.audio_sel.and_then(|i| self.audio.get(i)) {
                Some(t) => t.label.clone(),
                None => self.audio.first().map(|t| t.label.clone())
                    .unwrap_or_else(|| "Default".to_string()),
            };
            if l.chrome {
                // No in-window "Player" heading (round-3):
                // the title bar already says it, and the
                // name line below carries the media title.
                // The reclaimed 28 px goes to the stage.
                let _ = hg.backend_x;
                let _ = pg;
                // R89 single header row: title left, actions
                // right; path/URL entry in its modal.
                let name = if !self.media.title.is_empty() {
                    self.media.title.clone()
                } else {
                    self.source.as_deref().map(|src| src.rsplit('/').next().unwrap_or(src).to_string())
                        // Empty state already says it in the
                        // stage; don't duplicate the heading.
                        .unwrap_or_default()
                };
                let hag = header_actions_geom(w, &m);
                markhor_render::draw_text_box(&ctx, 24.0, 18.0,
                    pane_w(hag.xs[0], 24 + 12) as f64, &m.font_family, m.heading_font_size,
                    markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &name, false);
                let ay = 12;
                markhor_appkit::button_state(&ctx, &mut self.hits, hag.xs[0], ay, hag.ws[0], "Open File\u{2026}", false, "open:file", markhor_appkit::ControlState { hovered: st("open:file", &self.tracker, &hovered_action).0, pressed: st("open:file", &self.tracker, &hovered_action).1, ..Default::default() }, &m, &t);
                markhor_appkit::button_state(&ctx, &mut self.hits, hag.xs[1], ay, hag.ws[1], "Open URL\u{2026}", false, "urlmodal:open", markhor_appkit::ControlState { hovered: st("urlmodal:open", &self.tracker, &hovered_action).0, pressed: st("urlmodal:open", &self.tracker, &hovered_action).1, ..Default::default() }, &m, &t);
                markhor_appkit::button_state(&ctx, &mut self.hits, hag.xs[2], ay, hag.ws[2], "Up Next", self.show_lists, "lists", markhor_appkit::ControlState { hovered: st("lists", &self.tracker, &hovered_action).0, pressed: st("lists", &self.tracker, &hovered_action).1, ..Default::default() }, &m, &t);
                markhor_appkit::button_state(&ctx, &mut self.hits, hag.xs[3], ay, hag.ws[3], "Trim", self.trim_mode, "trim",
                    markhor_appkit::ControlState { disabled: self.source.is_none(), hovered: st("trim", &self.tracker, &hovered_action).0, pressed: st("trim", &self.tracker, &hovered_action).1, ..Default::default() }, &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, hag.xs[4], ay, hag.ws[4],
                    &format!("Output: {}", sink_label(&self.sink_current)), false, "output", &m, &t);
            }
            // ---- Stage backdrop (backend child covers the
            // video rect while playing; audio-only paints
            // the artwork view here) ----
            // With media loaded the stage is dark
            // (QuickTime/VLC). With NOTHING loaded it is a
            // calm theme surface like Weather's empty
            // state (owner quality bar, r300fix batch1) —
            // a black void + big blue button read broken.
            if self.painting_bar {
                // Bar child surface stays transparent
                // outside the pill/indicator.
            } else if self.source.is_none() && l.chrome {
                markhor_render::fill_rounded(&ctx, l.stage_x as f64, l.stage_y as f64,
                    l.stage_w as f64, l.stage_h as f64, m.radius_md,
                    t.colors.c(&t.colors.surface).with_alpha(0.55));
                markhor_render::stroke_rounded(&ctx, l.stage_x as f64 + 0.5, l.stage_y as f64 + 0.5,
                    l.stage_w as f64 - 1.0, l.stage_h as f64 - 1.0, m.radius_md,
                    t.colors.c(&t.colors.border).with_alpha(0.5), 1.0);
            } else {
                ctx.set_source_rgb(0.05, 0.05, 0.07);
                ctx.rectangle(l.stage_x as f64, l.stage_y as f64, l.stage_w as f64, l.stage_h as f64);
                let _ = ctx.fill();
            }
            let (vx, vy, vw, vh) = video_rect(&l);
            if !self.painting_bar && self.source.is_some() && !self.media.has_video {
                // Artwork audio view: cover art contain-fit,
                // title / artist / album under it.
                let art_size = (vh - 96).clamp(80, 300);
                let ax = vx + (vw - art_size) / 2;
                let ay = vy + ((vh - art_size - 84) / 2).max(8);
                markhor_render::fill_rounded(&ctx, ax as f64, ay as f64,
                    art_size as f64, art_size as f64, 12.0,
                    t.colors.c(&t.colors.surface).with_alpha(0.25));
                let mut painted = false;
                if let Some(art) = &self.media.artwork {
                    if let Some(img) = markhor_appkit::load_image_cached(art, art_size) {
                        let (iw, ih) = (img.width() as f64, img.height() as f64);
                        if iw > 0.0 && ih > 0.0 {
                            let scale = (art_size as f64 / iw).min(art_size as f64 / ih);
                            ctx.save().unwrap();
                            ctx.translate(ax as f64 + (art_size as f64 - iw * scale) / 2.0,
                                          ay as f64 + (art_size as f64 - ih * scale) / 2.0);
                            ctx.scale(scale, scale);
                            let _ = ctx.set_source_surface(&img, 0.0, 0.0);
                            let _ = ctx.paint();
                            ctx.restore().unwrap();
                            painted = true;
                        }
                    }
                }
                if !painted {
                    self.icons.draw_icon(&ctx, "audio-x-generic", "",
                        (ax + art_size / 2 - 48) as f64, (ay + art_size / 2 - 48) as f64, 96.0);
                }
                let title = if !self.media.title.is_empty() { self.media.title.clone() }
                    else { self.source.as_deref().unwrap_or("")
                        .rsplit('/').next().unwrap_or("").to_string() };
                markhor_render::draw_text_box(&ctx, vx as f64, (ay + art_size + 16) as f64,
                    vw as f64, &m.font_family, m.heading_font_size,
                    markhor_render::Weight::Semibold,
                    markhor_theme::Rgba(0.92, 0.92, 0.95, 1.0), &title, true);
                let sub = [self.media.artist.as_str(), self.media.album.as_str()]
                    .iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join(" \u{00b7} ");
                if !sub.is_empty() {
                    markhor_render::draw_text_box(&ctx, vx as f64, (ay + art_size + 44) as f64,
                        vw as f64, &m.font_family, m.font_size,
                        markhor_render::Weight::Normal,
                        markhor_theme::Rgba(0.75, 0.75, 0.8, 1.0), &sub, true);
                }
            } else if !self.painting_bar && self.child.is_none() {
                if self.source.is_none() && l.chrome {
                    // Weather-quality empty state (owner
                    // bar, r300fix batch1): shared
                    // empty_state_w — one icon, one calm
                    // heading, one muted hint — and SUBTLE
                    // outlined actions, never a big blue
                    // primary button. No transport bar
                    // either (bar_visible is false with no
                    // source): nothing here is disabled-grey.
                    let cy = l.stage_y as f64 + l.stage_h as f64 / 2.0 - 56.0;
                    let below = markhor_appkit::empty_state_w(&ctx, &mut self.icons,
                        "multimedia-video-player",
                        "No video open",
                        "Open a video file, drop one here, or pick a title from Up Next.",
                        eg.cx as f64, cy, eg.w as f64, &m, &t);
                    let by = below as i32 + m.spacing_lg;
                    if by + m.button_height.max(20) <= l.stage_y + l.stage_h - 8 {
                        let bw = 132;
                        markhor_appkit::button_state(&ctx, &mut self.hits,
                            eg.cx - bw - 6, by, bw, "Open File\u{2026}", false, "open:file",
                            markhor_appkit::ControlState { hovered: st("open:file", &self.tracker, &hovered_action).0, pressed: st("open:file", &self.tracker, &hovered_action).1, ..Default::default() }, &m, &t);
                        markhor_appkit::button_state(&ctx, &mut self.hits,
                            eg.cx + 6, by, bw, "Open URL\u{2026}", false, "urlmodal:open",
                            markhor_appkit::ControlState { hovered: st("urlmodal:open", &self.tracker, &hovered_action).0, pressed: st("urlmodal:open", &self.tracker, &hovered_action).1, ..Default::default() }, &m, &t);
                    }
                } else if self.source.is_some() && l.chrome {
                    // Ready/stopped state: the loaded title
                    // is the content, one quiet Play pill.
                    // (Launch restores the last title here
                    // instead of "No Video Open" over a
                    // populated Up Next/Recent.)
                    let name = if !self.media.title.is_empty() {
                        self.media.title.clone()
                    } else {
                        self.source.as_deref().unwrap_or("")
                            .rsplit('/').next().unwrap_or("").to_string()
                    };
                    let cy = l.stage_y + l.stage_h / 2;
                    self.icons.draw_icon(&ctx, "multimedia-video-player", "",
                        (eg.cx - 32) as f64, (cy - 104) as f64, 64.0);
                    markhor_render::draw_text_box(&ctx, (eg.cx - eg.w / 2) as f64,
                        (cy - 24) as f64, eg.w as f64, &m.font_family,
                        m.heading_font_size, markhor_render::Weight::Semibold,
                        markhor_theme::Rgba(0.93, 0.93, 0.96, 1.0), &name, true);
                    let resume = self.source.as_deref()
                        .map(|s| self.resume_for(s)).unwrap_or(0.0);
                    let hint = if resume > 0.0 {
                        format!("Resume at {} \u{00b7} Restart plays from the beginning", fmt_t(resume))
                    } else {
                        "Ready to play".to_string()
                    };
                    markhor_render::draw_text_box(&ctx, (eg.cx - eg.w / 2) as f64,
                        (cy + 6) as f64, eg.w as f64, &m.font_family,
                        m.font_size, markhor_render::Weight::Normal,
                        markhor_theme::Rgba(0.72, 0.72, 0.78, 1.0), &hint, true);
                    let (pw, ph) = (120, m.button_height.max(20) + 8);
                    let (px, py) = (eg.cx - pw / 2, cy + 40);
                    if py + ph <= l.bar_y - 8 {
                        let hovered = hovered_action.as_deref() == Some("playpause");
                        markhor_render::fill_rounded(&ctx, px as f64, py as f64,
                            pw as f64, ph as f64, ph as f64 / 2.0,
                            markhor_theme::Rgba(1.0, 1.0, 1.0, if hovered { 0.24 } else { 0.14 }));
                        markhor_render::stroke_rounded(&ctx, px as f64 + 0.5, py as f64 + 0.5,
                            pw as f64 - 1.0, ph as f64 - 1.0, ph as f64 / 2.0,
                            markhor_theme::Rgba(1.0, 1.0, 1.0, 0.28), 1.0);
                        markhor_render::draw_text_box_vcenter(&ctx, px as f64, py as f64,
                            pw as f64, ph as f64, &m.font_family, m.font_size,
                            markhor_render::Weight::Semibold,
                            markhor_theme::Rgba(0.95, 0.95, 0.97, 1.0),
                            "\u{25b6}  Play", true);
                        self.hits.push(px, py, pw, ph, "playpause");
                    }
                } else {
                    let label = if self.source.is_some() { "Stopped \u{2014} press Play" } else { "No video open" };
                    markhor_render::draw_text_box(&ctx, vx as f64, (vy + vh / 2 - 10) as f64, vw as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, markhor_theme::Rgba(0.85, 0.85, 0.88, 1.0), label, true);
                }
            }
            // ---- Floating control bar ----
            let (pos, dur) = self.position();
            let shown_pos = match self.seek_drag {
                Some(f) if dur > 0.0 => f * dur,
                _ => pos,
            };
            if self.bar_visible() {
                // Shadow + translucent dark pill (both themes:
                // video chrome is dark, ink is light).
                // R69: shared blurred shadow (was a hard
                // offset slab, alpha .35, visible box edge
                // under the floating bar in both themes).
                markhor_render::draw_shadow(&ctx, &m, l.bar_x as f64,
                    l.bar_y as f64, l.bar_w as f64, l.bar_h as f64, 16.0);
                markhor_render::fill_rounded(&ctx, l.bar_x as f64, l.bar_y as f64,
                    l.bar_w as f64, l.bar_h as f64, 16.0,
                    markhor_theme::Rgba(0.10, 0.10, 0.12, 0.94));
                markhor_render::stroke_rounded(&ctx, l.bar_x as f64 + 0.5, l.bar_y as f64 + 0.5,
                    l.bar_w as f64 - 1.0, l.bar_h as f64 - 1.0, 16.0,
                    markhor_theme::Rgba(1.0, 1.0, 1.0, 0.18), 1.0);
                let ink = markhor_theme::Rgba(0.92, 0.92, 0.95, 1.0);
                let ink2 = markhor_theme::Rgba(0.75, 0.75, 0.8, 1.0);
                // Scrubber: buffered range under played range.
                let (bx, bw) = seek_track(&l);
                let by = l.seek_y + 6;
                markhor_render::draw_text_box(&ctx, (l.bar_x + 12) as f64, (l.seek_y + 2) as f64,
                    52.0, &m.font_family, m.small_font_size,
                    markhor_render::Weight::Normal, ink2, &fmt_t(shown_pos), false);
                let remain = if dur > 0.0 {
                    format!("-{} / {}", fmt_t((dur - shown_pos).max(0.0)), fmt_t(dur))
                } else { "--:--".to_string() };
                markhor_render::draw_text_box(&ctx, (bx + bw + 8) as f64, (l.seek_y + 2) as f64,
                    100.0, &m.font_family, m.small_font_size,
                    markhor_render::Weight::Normal, ink2, &remain, false);
                markhor_render::fill_rounded(&ctx, bx as f64, by as f64, bw as f64, 6.0, 3.0,
                    markhor_theme::Rgba(1.0, 1.0, 1.0, 0.22));
                if dur > 0.0 {
                    let buffered = if self.backend == "ffplay"
                        && self.source.as_deref().map(|x| !x.contains("://")).unwrap_or(false) {
                        dur
                    } else { *self.buffered.lock().unwrap() };
                    let bfrac = buffered_frac(pos, buffered, dur);
                    if bfrac > 0.0 {
                        markhor_render::fill_rounded(&ctx, bx as f64, by as f64,
                            bw as f64 * bfrac, 6.0, 3.0,
                            markhor_theme::Rgba(1.0, 1.0, 1.0, 0.45));
                    }
                    // Trim selection shading + handles.
                    if let (Some(a), Some(b)) = (self.trim_in, self.trim_out) {
                        let x1 = bx as f64 + bw as f64 * (a / dur).clamp(0.0, 1.0);
                        let x2 = bx as f64 + bw as f64 * (b / dur).clamp(0.0, 1.0);
                        markhor_render::fill_rounded(&ctx, x1, by as f64 - 3.0,
                            (x2 - x1).max(2.0), 12.0, 3.0,
                            t.colors.c(&t.colors.accent).with_alpha(0.35));
                    }
                    for point in [self.trim_in, self.trim_out].into_iter().flatten() {
                        let tx = bx as f64 + bw as f64 * (point / dur).clamp(0.0, 1.0);
                        markhor_render::fill_rounded(&ctx, tx - 1.5, by as f64 - 4.0, 3.0, 14.0, 1.5,
                            t.colors.c(&t.colors.accent));
                    }
                    let frac = match self.seek_drag {
                        Some(f) => f,
                        None => (pos / dur).clamp(0.0, 1.0),
                    };
                    markhor_render::fill_rounded(&ctx, bx as f64, by as f64,
                        bw as f64 * frac, 6.0, 3.0, t.colors.c(&t.colors.accent));
                    for c in &self.chapters {
                        if c.start > 0.0 && c.start < dur {
                            let tx = bx as f64 + bw as f64 * (c.start / dur);
                            markhor_render::fill_rounded(&ctx, tx - 1.0, by as f64 - 2.0, 2.0, 10.0, 1.0, ink);
                        }
                    }
                    // Knob.
                    let kx = bx as f64 + bw as f64 * frac;
                    markhor_render::fill_rounded(&ctx, kx - 6.0, by as f64 - 3.0, 12.0, 12.0, 6.0, ink);
                    // Scrub tooltip: target time above the knob.
                    if self.seek_drag.is_some() {
                        let label = fmt_t(shown_pos);
                        let (tw, th) = markhor_appkit::tooltip_size(&ctx, &label, &m);
                        let tx = (kx - tw / 2.0).clamp(l.bar_x as f64 + 4.0,
                            ((l.bar_x + l.bar_w) as f64 - tw - 4.0).max(l.bar_x as f64 + 4.0));
                        markhor_appkit::draw_tooltip_on_dark(&ctx, tx,
                            l.bar_y as f64 - th - 8.0, &label, &m, &t);
                    }
                }
                if self.source.is_some() {
                    self.hits.push_kind(bx, l.seek_y - 4, bw, 24, "seek", markhor_appkit::HitKind::Slider);
                }
                // Transport row: VLC-style icon buttons
                // (vector glyphs, not text boxes).
                let ty = l.transport_y;
                let bh = m.button_height.max(20);
                let shown_vol = self.vol_drag.unwrap_or(self.volume);
                let playing = self.child.is_some() && !self.paused;
                let _ = (&sub_label, &audio_label);
                let loaded = self.source.is_some();
                icon_button_enabled(&ctx, &mut self.hits, bg.xs[0], ty, bg.ws[0], bh, "prev", false, "prev", loaded, st("prev", &self.tracker, &hovered_action), &m);
                icon_button_enabled(&ctx, &mut self.hits, bg.xs[1], ty, bg.ws[1], bh, if playing { "pause" } else { "play" }, loaded, "playpause", loaded, st("playpause", &self.tracker, &hovered_action), &m);
                icon_button_enabled(&ctx, &mut self.hits, bg.xs[2], ty, bg.ws[2], bh, "next", false, "next", loaded, st("next", &self.tracker, &hovered_action), &m);
                icon_button_enabled(&ctx, &mut self.hits, bg.xs[3], ty, bg.ws[3], bh, "stop", false, "stop", loaded, st("stop", &self.tracker, &hovered_action), &m);
                icon_button(&ctx, &mut self.hits, bg.xs[4], ty, bg.ws[4], bh, &format!("{}\u{d7}", self.speed), (self.speed - 1.0).abs() > 0.01, "menu:speed", st("menu:speed", &self.tracker, &hovered_action), &m);
                icon_button_enabled(&ctx, &mut self.hits, bg.xs[5], ty, bg.ws[5], bh, "cc", self.sub_sel.is_some(), "menu:subtitles", loaded, st("menu:subtitles", &self.tracker, &hovered_action), &m);
                icon_button_enabled(&ctx, &mut self.hits, bg.xs[6], ty, bg.ws[6], bh, "audio", self.audio_sel.is_some(), "menu:audio", loaded, st("menu:audio", &self.tracker, &hovered_action), &m);
                icon_button_enabled(&ctx, &mut self.hits, bg.xs[7], ty, bg.ws[7], bh, self.aspect.label(), self.aspect != AspectMode::Original, "menu:aspect", loaded, st("menu:aspect", &self.tracker, &hovered_action), &m);
                icon_button(&ctx, &mut self.hits, bg.xs[8], ty, bg.ws[8], bh, if self.muted { "mute" } else { "speaker" }, self.muted, "mute", st("mute", &self.tracker, &hovered_action), &m);
                markhor_appkit::volume_slider_w(&ctx, &mut self.hits, bg.xs[9], ty, shown_vol, bg.ws[9], &m, &t);
                icon_button(&ctx, &mut self.hits, bg.xs[10], ty, bg.ws[10], bh, "list", self.show_lists, "lists", st("lists", &self.tracker, &hovered_action), &m);
                icon_button_enabled(&ctx, &mut self.hits, bg.xs[11], ty, bg.ws[11], bh, "pip", self.pip, "pip", loaded, st("pip", &self.tracker, &hovered_action), &m);
                icon_button_enabled(&ctx, &mut self.hits, bg.xs[12], ty, bg.ws[12], bh, "fullscreen", self.fullscreen, "fullscreen", loaded, st("fullscreen", &self.tracker, &hovered_action), &m);
                if self.trim_mode {
                    let row = bounded_row(w, l.bar_x + 12, l.bar_x + l.bar_w - 12,
                        &[76, 76, 120, 76, 220], m.spacing_sm, &m);
                    let tty = l.trim_y;
                    markhor_appkit::button(&ctx, &mut self.hits, row.xs[0], tty, row.ws[0],
                        &format!("In {}", self.trim_in.map(fmt_t).unwrap_or_else(|| "--:--".into())), self.trim_in.is_some(), "trim:in", &m, &t);
                    markhor_appkit::button(&ctx, &mut self.hits, row.xs[1], tty, row.ws[1],
                        &format!("Out {}", self.trim_out.map(fmt_t).unwrap_or_else(|| "--:--".into())), self.trim_out.is_some(), "trim:out", &m, &t);
                    if let Some(job) = &self.export {
                        let pct = (*job.progress.lock().unwrap() * 100.0).round() as i32;
                        markhor_appkit::button(&ctx, &mut self.hits, row.xs[2], tty, row.ws[2],
                            &format!("Exporting {}%", pct), true, "trim:cancel", &m, &t);
                        markhor_render::draw_text_box_vcenter(&ctx, row.xs[3] as f64, tty as f64,
                            (row.ws[3] + row.ws[4]) as f64, m.button_height.max(20) as f64,
                            &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
                            ink2, "Tap Exporting to cancel", false);
                    } else {
                        markhor_appkit::button(&ctx, &mut self.hits, row.xs[2], tty, row.ws[2], "Export Trim", false, "trim:export", &m, &t);
                        markhor_appkit::button(&ctx, &mut self.hits, row.xs[3], tty, row.ws[3], "Clear", false, "trim:clear", &m, &t);
                        let range = match (self.trim_in, self.trim_out) {
                            (Some(a), Some(b)) if b > a => format!("{} selected \u{2192} ~/Videos", fmt_t(b - a)),
                            _ => "I / O set points at the playhead".to_string(),
                        };
                        markhor_render::draw_text_box_vcenter(&ctx, row.xs[4] as f64, tty as f64,
                            row.ws[4] as f64, m.button_height.max(20) as f64,
                            &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
                            ink2, &range, false);
                    }
                }
            }
            // Seek indicator pill above the bar.
            if let Some((text, at)) = &self.indicator {
                if at.elapsed() < std::time::Duration::from_millis(900) {
                    let tw = 220.0;
                    let tx = (l.bar_x + l.bar_w / 2) as f64 - tw / 2.0;
                    let ty2 = (l.bar_y - 48).max(l.stage_y + 8) as f64;
                    markhor_render::fill_rounded(&ctx, tx, ty2, tw, 36.0, 18.0,
                        markhor_theme::Rgba(0.10, 0.10, 0.12, 0.88));
                    markhor_render::draw_text_box_vcenter(&ctx, tx, ty2, tw, 36.0,
                        &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold,
                        markhor_theme::Rgba(0.95, 0.95, 0.97, 1.0), text, true);
                }
            }
            if l.chrome && self.show_lists {
            // Up Next / Recent / Chapters: three equal columns
            // (24px margins, 16px gutters; at 860 wide each column
            // is 260px: x = 24, 300, 576). Each column scrolls
            // independently by row offset: only visible rows are
            // painted, clipped to the column row area so nothing
            // paints over the headings or status line, and only
            // visible rows get hit rects. A scrollbar track/thumb
            // sits in the gutter, only when the list overflows.
            let ly = l.lists_y;
            let g = self.columns();
            let (col_w, row_h) = (g.col_w, g.row_h);
            let (col2_x, col3_x) = (g.xs[1], g.xs[2]);
            // No grey boxes (r300fix batch1, Weather bar):
            // columns sit directly on the window surface,
            // separated by hairlines; only hovered/selected
            // rows carry a wash.
            for c in 1..3 {
                let dx = (g.clip_xs[c] - 8) as f64;
                markhor_render::fill_rounded(&ctx, dx, (ly - 8) as f64,
                    1.0, (g.bottom - ly + 8).max(0) as f64, 0.5,
                    t.colors.c(&t.colors.border).with_alpha(0.45));
            }
            let row_wash = |ctx: &cairo::Context, x: i32, y: i32, action: &str, selected: bool| {
                let hovered = hovered_action.as_deref() == Some(action);
                if selected {
                    markhor_render::fill_rounded(ctx, x as f64, y as f64 - 3.0, col_w as f64, row_h as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
                } else if hovered {
                    markhor_render::fill_rounded(ctx, x as f64, y as f64 - 3.0, col_w as f64, row_h as f64, m.selection_radius, t.colors.c(&t.colors.text).with_alpha(0.07));
                }
            };
            markhor_render::draw_text(&ctx, 24.0, ly as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), &format!("Up Next ({})", self.playlist.len()));
            markhor_render::draw_text(&ctx, col2_x as f64, ly as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "Recent");
            markhor_render::draw_text(&ctx, col3_x as f64, ly as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), &format!("Chapters ({})", self.chapters.len()));
            // Scrollbar affordance (Files/Photos token pattern:
            // spacing_sm wide, radius_xs corners, border track,
            // text_secondary thumb), in the gutter right of the
            // column so it never covers row text or hits.
            let scrollbar = |col: usize, len: usize, offset: usize| {
                if let Some((thumb_y, thumb_h)) = scrollbar_thumb(g.rows_h(), len, g.visible, offset, m.spacing_xl) {
                    let track_x = scrollbar_track_x(&g, col, w, m.spacing_xs, m.spacing_sm);
                    markhor_render::fill_rounded(&ctx, track_x as f64 + 1.0, g.top as f64, markhor_appkit::SCROLLBAR_THUMB_W, g.rows_h() as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0, t.colors.c(&t.colors.border).with_alpha(0.35));
                    markhor_appkit::draw_scrollbar_thumb(&ctx, track_x as f64 + 1.0, (g.top + thumb_y) as f64, thumb_h as f64, &t);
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
                row_wash(&ctx, 16, y, &format!("playlist:play:{}", i), self.current == Some(i));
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
                row_wash(&ctx, col2_x - 8, y, &format!("recent:{}", i),
                    self.source.as_deref() == Some(item.as_str()));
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
                    row_wash(&ctx, col3_x - 8, y, &format!("chapter:{}", i), cur == Some(i));
                    let label = format!("{}  {}", fmt_t(c.start), c.title);
                    markhor_render::draw_text_box_vcenter(&ctx, col3_x as f64, (y - 3) as f64, (col_w - 16) as f64, row_h as f64, &m.font_family, m.font_size, if cur == Some(i) { markhor_render::Weight::Semibold } else { markhor_render::Weight::Normal }, t.colors.c(&t.colors.text), &label, false);
                    self.hits.push(col3_x - 8, y - 3, col_w, row_h, &format!("chapter:{}", i));
                }
                ctx.restore().unwrap();
                scrollbar(2, self.chapters.len(), self.scroll_chapters);
            }
            }
            // Status bar (windowed only): strip + left
            // status, right-hand backend / media / speed /
            // volume / playlist facts (real probed values
            // only). Fullscreen/PiP paint none of it —
            // controls auto-hide means ALL of them
            // (r300fix batch1).
            let status_h = 34;
            let status_top = h - status_h;
            if l.chrome {
                markhor_render::fill_rounded(&ctx, 0.0, status_top as f64,
                    w as f64, status_h as f64, 0.0,
                    t.colors.c(&t.colors.surface).with_alpha(0.85));
                markhor_render::fill_rounded(&ctx, 0.0, status_top as f64,
                    w as f64, 1.0, 0.5,
                    t.colors.c(&t.colors.text_secondary).with_alpha(0.18));
            }
            let status_y = h - 24;
            let status_color = t.colors.c(&t.colors.text_secondary);
            let mut facts: Vec<String> = vec![self.backend.to_string()];
            if self.media.width > 0 && self.media.height > 0 {
                facts.push(format!("{}x{}", self.media.width, self.media.height));
            }
            if !self.media.video_codec.is_empty() {
                facts.push(self.media.video_codec.clone());
            }
            if !self.media.audio_codec.is_empty() {
                facts.push(self.media.audio_codec.clone());
            }
            facts.push(format!("{}\u{d7}", self.speed));
            facts.push(if self.muted { "Muted".into() }
                else { format!("Vol {}%", self.volume) });
            if !self.playlist.is_empty() {
                facts.push(match self.current {
                    Some(i) => format!("{}/{}", i + 1, self.playlist.len()),
                    None => format!("{} queued", self.playlist.len()),
                });
            }
            let facts_text = facts.join("  \u{b7}  ");
            let facts_w = markhor_render::text_size(&ctx, &m.font_family,
                m.small_font_size, markhor_render::Weight::Normal, &facts_text).0;
            let facts_x = (w as f64 - 24.0 - facts_w).max(24.0);
            if l.chrome {
                markhor_render::draw_text_box(&ctx, 24.0, status_y as f64,
                    (facts_x - 36.0).max(0.0), &m.font_family, m.small_font_size,
                    markhor_render::Weight::Normal, status_color, &self.status, false);
                if facts_x > 60.0 {
                    markhor_render::draw_text_box(&ctx, facts_x, status_y as f64,
                        facts_w, &m.font_family, m.small_font_size,
                        markhor_render::Weight::Normal, status_color, &facts_text, false);
                }
            }
            if self.url_modal && !self.painting_bar {
                self.hits.clear();
                markhor_render::paint_scrim(&ctx, 0.0, 0.0, w as f64, h as f64);
                let g = markhor_appkit::modal_geom(w, h, 460, 280, 176);
                let (cx, cy, cw, ch) = (g.cx, g.cy, g.cw, g.ch);
                markhor_appkit::draw_card(&ctx, cx as f64, cy as f64, cw as f64, ch as f64, &m, &t);
                markhor_render::draw_text_box(&ctx, (cx + 20) as f64, (cy + 16) as f64, (cw - 40) as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Open Path or URL", false);
                markhor_appkit::text_field(&ctx, &mut self.hits, cx + 20, cy + 56, cw - 40, &self.path_text, self.path_c, self.focus_path, "Path or URL (https://\u{2026})", "field:path", &m, &t);
                let bw = (cw - 56) / 3;
                markhor_appkit::button(&ctx, &mut self.hits, cx + 20, cy + ch - 52, bw, "Cancel", false, "urlmodal:cancel", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, cx + 28 + bw, cy + ch - 52, bw, "Add to List", false, "playlist:add", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, cx + 36 + bw * 2, cy + ch - 52, bw, "Open", true, "open", &m, &t);
            }
            markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        }
    }

    /// v0.0.64: commit a volume exactly once (release of a
    /// drag, plain click, or menu +/-): persist, then apply
    /// live under mpv (volume + unmute on the running
    /// process) or restart in place under ffplay.
    fn set_volume(&mut self, v: i32) {
        self.volume = v.clamp(0, 100);
        self.muted = false;
        self.save();
        println!("PLAYER_VOLUME volume={} paused={}", self.volume, self.paused);
        self.status = format!("Volume {}%", self.volume);
        let live = self.mpv_live("volume", mpv_volume_command(self.volume))
            && self.mpv_live("mute", mpv_mute_command(false));
        if !live {
            self.restart_in_place();
        }
        self.draw();
    }

    /// ffplay fallback (and mpv IPC-dead fallback): restart
    /// the backend at the current position, preserving
    /// paused. Logged so proofs can assert it does NOT
    /// happen under a healthy mpv.
    fn restart_in_place(&mut self) {
        if self.child.is_some() {
            let (pos, _) = self.position();
            let was_paused = self.paused;
            println!("PLAYER_RESTART_IN_PLACE backend={} position={:.1} paused={}",
                self.backend, pos, was_paused);
            self.play(pos);
            if was_paused {
                self.toggle_pause();
            }
        }
    }

    /// Seek drag geometry (shared press/motion/release):
    /// the seek_track rect (clock box excluded).
    fn seek_frac(&self, x: i32) -> f64 {
        let (px, pw) = seek_track(&self.layout());
        seek_frac_at_x(x, px, pw)
    }

    /// Commit a seek exactly once (release of a drag, or a
    /// plain click = zero-length drag), preserving paused.
    fn seek_to(&mut self, frac: f64) {
        let (_, dur) = self.position();
        if dur > 0.0 && self.source.is_some() {
            // R184: far-right scrubber click sought to
            // exactly dur -> EOF/auto-advance; delta
            // seeks already clamp to dur-0.5. Same here.
            let target = seek_target(0.0, frac * dur, dur);
            self.seek_absolute(target);
            self.show_indicator(fmt_t(target));
            println!("PLAYER_SEEK frac={:.3} position={:.1} duration={:.1} paused={}",
                frac, target, dur, self.paused);
        }
        self.draw();
    }

    /// Open the shared appkit panel (multi-select: all
    /// chosen join the playlist, the first plays).
    fn open_file_panel(&mut self) {
        let home = markhor_core::home_dir();
        let start = ["Videos", "Downloads"].iter()
            .map(|d| home.join(d)).find(|d| d.is_dir())
            .unwrap_or(home);
        let mut spec = markhor_appkit::PanelSpec::open_file("Open Media File", start);
        spec.extensions = ["mp4", "mkv", "webm", "mov", "avi", "mpeg", "mpg",
            "ogv", "m4v", "mp3", "flac", "ogg", "wav", "m4a"]
            .iter().map(|e| e.to_string()).collect();
        spec.filter_label = "Video and audio files".into();
        spec.choose_label = "Open".into();
        spec.multiple = true;
        self.panel = Some(markhor_appkit::OpenPanel::new(spec));
        println!("PLAYER_PANEL_OPEN");
        self.sync_stage_windows();
        self.draw();
    }

    fn panel_outcome(&mut self, outcome: Option<markhor_appkit::PanelOutcome>) {
        match outcome {
            None => { self.draw(); }
            Some(markhor_appkit::PanelOutcome::Cancelled) => {
                self.panel = None;
                println!("PLAYER_PANEL_CANCEL");
                self.sync_stage_windows();
                self.draw();
            }
            Some(markhor_appkit::PanelOutcome::Chosen(first)) => {
                let paths = self.panel.as_ref()
                    .map(|p| p.chosen_paths(&first))
                    .unwrap_or_else(|| vec![first]);
                self.panel = None;
                let mut first_src: Option<String> = None;
                let mut seen: std::collections::HashSet<String> =
                    self.playlist.iter().cloned().collect();
                for path in &paths {
                    let src = path.to_string_lossy().to_string();
                    if seen.insert(src.clone()) {
                        self.playlist.push(src.clone());
                    }
                    if first_src.is_none() {
                        first_src = Some(src);
                    }
                }
                println!("PLAYER_PANEL_CHOSEN count={} playlist={}",
                    paths.len(), self.playlist.len());
                if let Some(src) = first_src {
                    self.current = self.playlist.iter().position(|x| x == &src);
                    self.path_text = src.clone();
                    self.path_c = self.path_text.len();
                    self.save();
                    self.open_source(&src, true);
                }
                self.draw();
            }
        }
    }

    /// R9: expand files/folders to sorted media paths
    /// (folders shallow), shared by drop + CLI folder arg
    /// (a folder argument was silently ignored before).
    fn expand_media_paths(paths: &[std::path::PathBuf]) -> Vec<String> {
        const EXTS: &[&str] = &["mp4","mkv","webm","mov","avi","mpeg","mpg",
            "ogv","m4v","mp3","flac","ogg","wav","m4a"];
        let is_media = |p: &std::path::Path| p.extension()
            .map(|e| EXTS.iter().any(|x| e.eq_ignore_ascii_case(x))).unwrap_or(false);
        let mut media: Vec<String> = Vec::new();
        for p in paths {
            if p.is_dir() {
                if let Ok(rd) = std::fs::read_dir(p) {
                    let mut inner: Vec<_> = rd.flatten().map(|e| e.path())
                        .filter(|q| q.is_file() && is_media(q)).collect();
                    inner.sort();
                    media.extend(inner.iter().map(|q| q.to_string_lossy().to_string()));
                }
            } else if is_media(p) {
                media.push(p.to_string_lossy().to_string());
            }
        }
        media
    }

    /// R7: files dropped on Player join the playlist and
    /// the first plays (folders contribute their media
    /// files, shallow). Non-media drops are refused in
    /// status, never silently swallowed.
    fn drop_paths(&mut self, paths: Vec<std::path::PathBuf>) {
        let media = Self::expand_media_paths(&paths);
        println!("PLAYER_XDND_DROPPED paths={} media={}", paths.len(), media.len());
        if media.is_empty() {
            self.status = "That drop had no media files".into();
            self.draw();
            return;
        }
        // R9: set dedup (contains-per-item was O(n^2)
        // queueing a large folder).
        let mut seen: std::collections::HashSet<String> =
            self.playlist.iter().cloned().collect();
        for src in &media {
            if seen.insert(src.clone()) { self.playlist.push(src.clone()); }
        }
        let first = media[0].clone();
        self.current = self.playlist.iter().position(|x| x == &first);
        self.path_text = first.clone();
        self.path_c = self.path_text.len();
        self.save();
        self.open_source(&first, true);
        self.draw();
    }

    /// Speed / subtitle / audio-track menus anchored at
    /// the transport button (click_x is window-local).
    fn open_track_menu(&mut self, kind: &str, click_x: i32) {
        use markhor_appkit::MenuItem;
        let items: Vec<MenuItem> = match kind {
            "speed" => [0.5, 0.75, 1.0, 1.25, 1.5, 2.0].iter().map(|v| {
                let mark = if (v - self.speed).abs() < 0.01 { "\u{2713} " } else { "" };
                MenuItem::new(&format!("{}{}\u{d7}", mark, v),
                    &format!("set-speed:{}", v))
            }).collect(),
            "aspect" => AspectMode::ALL.iter().map(|m| {
                let mark = if *m == self.aspect { "\u{2713} " } else { "" };
                MenuItem::new(&format!("{}{}", mark, m.label()),
                    &format!("set-aspect:{}", m.key()))
            }).collect(),
            "subtitles" => {
                let mut v = vec![MenuItem::new(
                    if self.sub_sel.is_none() { "\u{2713} Off" } else { "Off" },
                    "set-sub:off")];
                for (i, t) in self.subs.iter().enumerate() {
                    let mark = if self.sub_sel == Some(i) { "\u{2713} " } else { "" };
                    v.push(MenuItem::new(&format!("{}{}", mark, t.label),
                        &format!("set-sub:{}", i)));
                }
                if self.subs.is_empty() {
                    v.push(MenuItem::new("No subtitle tracks in this file", "menu:none"));
                }
                v
            }
            _ => {
                if self.audio.is_empty() {
                    vec![MenuItem::new("No audio tracks probed yet", "menu:none")]
                } else {
                    self.audio.iter().enumerate().map(|(i, t)| {
                        let mark = if self.audio_sel == Some(i) { "\u{2713} " } else { "" };
                        MenuItem::new(&format!("{}{}", mark, t.label),
                            &format!("set-audio:{}", i))
                    }).collect()
                }
            }
        };
        let root = self.conn.setup().roots[0].root;
        let bar_top = self.layout().transport_y;
        let (rx, ry) = self.conn
            .translate_coordinates(self.win, root, click_x as i16, bar_top as i16)
            .ok().and_then(|c| c.reply().ok())
            .map(|r| (r.dst_x as i32, r.dst_y as i32))
            .unwrap_or((click_x, bar_top));
        println!("PLAYER_TRACK_MENU kind={} items={}", kind, items.len());
        self.menu.open(&self.conn, rx, ry, items);
    }

    fn set_aspect(&mut self, mode: AspectMode) {
        self.aspect = mode;
        self.save();
        println!("PLAYER_ASPECT mode={} backend={}", mode.key(), self.backend);
        self.status = format!("Aspect ratio: {}", mode.label());
        self.sync_stage_windows();
        if self.child.is_some() {
            let mut live = self.backend == "mpv";
            if live {
                for cmd in mpv_aspect_commands(mode) {
                    if !self.mpv_live("aspect", cmd) {
                        live = false;
                        break;
                    }
                }
            }
            if !live {
                self.restart_in_place();
            }
        }
        self.draw();
    }

    fn set_speed(&mut self, v: f64) {
        self.speed = v;
        self.save();
        println!("PLAYER_SPEED speed={}", self.speed);
        self.status = format!("Speed {}\u{d7}", self.speed);
        if !self.mpv_live("speed", mpv_speed_command(self.speed)) {
            self.restart_in_place();
        }
    }

    fn act(&mut self, action: &str, click_x: i32) {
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
        if action == "open:file" {
            self.open_file_panel();
            return;
        }
        if let Some(kind) = action.strip_prefix("menu:") {
            if kind != "none" {
                self.open_track_menu(kind, click_x);
            }
            self.draw();
            return;
        }
        if let Some(v) = action.strip_prefix("set-speed:") {
            if let Ok(v) = v.parse::<f64>() {
                self.set_speed(v);
            }
            self.draw();
            return;
        }
        if let Some(v) = action.strip_prefix("set-aspect:") {
            self.set_aspect(AspectMode::from_key(v));
            return;
        }
        if let Some(v) = action.strip_prefix("set-sub:") {
            self.sub_sel = if v == "off" { None } else { v.parse::<usize>().ok() };
            let label = self.sub_sel.and_then(|i| self.subs.get(i))
                .map(|t| t.label.clone()).unwrap_or_else(|| "Off".into());
            println!("PLAYER_SUBTITLES sel={:?} label={} backend={}", self.sub_sel, label, self.backend);
            self.status = format!("Subtitles: {}", label);
            let track = self.sub_sel.and_then(|i| self.subs.get(i)).cloned();
            if !self.mpv_live("sid", mpv_sid_command(track.as_ref())) {
                self.restart_in_place();
            }
            self.draw();
            return;
        }
        if let Some(v) = action.strip_prefix("set-audio:") {
            if let Some(i) = v.parse::<usize>().ok().filter(|i| *i < self.audio.len()) {
                self.audio_sel = Some(i);
                let track = self.audio[i].clone();
                println!("PLAYER_AUDIO sel={} label={} backend={}", i, track.label, self.backend);
                self.status = format!("Audio: {}", track.label);
                if !self.mpv_live("aid", mpv_aid_command(&track)) {
                    self.restart_in_place();
                }
            }
            self.draw();
            return;
        }
        match action {
            "field:path" => self.focus_path = true,
            "urlmodal:open" => { self.url_modal = true; self.focus_path = true; self.sync_stage_windows(); }
            "urlmodal:cancel" => { self.url_modal = false; self.focus_path = false; self.sync_stage_windows(); }
            "open" => {
                self.url_modal = false;
                self.sync_stage_windows();
                let src = normalize_source(&self.path_text);
                if src.starts_with("http://") || src.starts_with("https://") {
                    self.open_source(&src, true);
                } else if std::path::Path::new(&src).is_file() {
                    self.open_source(&src, true);
                } else {
                    self.status = format!("Not a file or URL: {}", src);
                }
            }
            "playlist:add" => {
                let src = normalize_source(&self.path_text);
                if src.is_empty() {
                    self.status = "Type a path or URL first".into();
                } else {
                    if !self.playlist.contains(&src) {
                        self.playlist.push(src.clone());
                    }
                    self.save();
                    println!("PLAYER_PLAYLIST_ADD src={} playlist={}", src, self.playlist.len());
                    self.status = format!("Playlist: {}", markhor_core::count_noun(self.playlist.len(), "item", "items"));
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
                    let resume = self.source.as_deref().map(|s| self.resume_for(s)).unwrap_or(0.0);
                    self.play(resume);
                }
            }
            "stop" => {
                self.remember_position();
                self.stop_child();
                self.status = "Stopped".into();
            }
            "restart" => {
                if let Some(src) = self.source.clone() {
                    self.positions.retain(|(s, _, _)| s != &src);
                    self.save();
                }
                self.play(0.0);
            }
            "next" => self.step(1),
            "prev" => self.step(-1),
            "fullscreen" => {
                // This window goes fullscreen; the embedded
                // stage grows with it, backend untouched.
                let on = !self.fullscreen;
                self.set_fullscreen(on);
            }
            "mute" => self.toggle_mute(),
            "pip" => { let on = !self.pip; self.set_pip(on); }
            "lists" => {
                self.show_lists = !self.show_lists;
                self.save();
                println!("PLAYER_LISTS show={}", self.show_lists);
                self.status = if self.show_lists { "Up Next shown".into() } else { "Up Next hidden".into() };
                self.sync_stage_windows();
            }
            "output" => self.cycle_output(),
            "audio" => {
                if self.audio.len() < 2 {
                    self.status = if self.audio.is_empty() {
                        "No audio tracks probed yet".into()
                    } else {
                        format!("One audio track: {}", self.audio[0].label)
                    };
                } else {
                    let next = self.audio_sel.map(|i| (i + 1) % self.audio.len()).unwrap_or(1 % self.audio.len());
                    self.audio_sel = Some(next);
                    let track = self.audio[next].clone();
                    println!("PLAYER_AUDIO sel={} label={} backend={}", next, track.label, self.backend);
                    self.status = format!("Audio: {}", track.label);
                    if !self.mpv_live("aid", mpv_aid_command(&track)) {
                        self.restart_in_place();
                    }
                }
            }
            "trim" => {
                self.trim_mode = !self.trim_mode;
                println!("PLAYER_TRIM_MODE on={}", self.trim_mode);
                self.status = if self.trim_mode {
                    "Trim: I sets In, O sets Out, then Export Trim".into()
                } else { "Trim off".into() };
                self.sync_stage_windows();
            }
            "trim:in" => {
                let (pos, _) = self.position();
                self.trim_in = Some(pos);
                if self.trim_out.map(|o| o <= pos).unwrap_or(false) { self.trim_out = None; }
                println!("PLAYER_TRIM_IN at={:.2}", pos);
                self.status = format!("Trim In {}", fmt_t(pos));
                self.show_indicator(format!("Trim In {}", fmt_t(pos)));
            }
            "trim:out" => {
                let (pos, _) = self.position();
                self.trim_out = Some(pos);
                println!("PLAYER_TRIM_OUT at={:.2}", pos);
                self.status = format!("Trim Out {}", fmt_t(pos));
                self.show_indicator(format!("Trim Out {}", fmt_t(pos)));
            }
            "trim:export" => self.start_trim_export(),
            "trim:cancel" => self.cancel_trim_export(),
            "trim:clear" => {
                self.trim_in = None;
                self.trim_out = None;
                self.status = "Trim points cleared".into();
            }
            "seek:fwd" => self.seek_by(10.0),
            "seek:back" => self.seek_by(-10.0),
            "speed" => {
                let speeds = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
                let cur = speeds.iter().position(|x| (x - self.speed).abs() < 0.01).unwrap_or(2);
                self.speed = speeds[(cur + 1) % speeds.len()];
                self.save();
                println!("PLAYER_SPEED speed={}", self.speed);
                self.status = format!("Speed {}×", self.speed);
                if !self.mpv_live("speed", mpv_speed_command(self.speed)) {
                    self.restart_in_place();
                }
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
                    let track = self.sub_sel.and_then(|i| self.subs.get(i)).cloned();
                    if !self.mpv_live("sid", mpv_sid_command(track.as_ref())) {
                        self.restart_in_place();
                    }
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
            items.push(MenuItem::new(markhor_appkit::play_pause_label(true, self.paused), "ctx:playpause"));
            items.push(MenuItem::new("Stop", "ctx:stop"));
            items.push(MenuItem::new("Next", "ctx:next"));
            items.push(MenuItem::new("Previous", "ctx:prev"));
            items.push(MenuItem::new("Next Chapter", "ctx:chapter:next"));
            items.push(MenuItem::new("Previous Chapter", "ctx:chapter:prev"));
            items.push(MenuItem::separator());
            items.push(MenuItem::new("Add to Playlist", "ctx:add-list"));
            items.push(MenuItem::new(if self.muted { "Unmute" } else { "Mute" }, "ctx:mute"));
            items.push(MenuItem::new("Seek Forward 10s", "ctx:seek:fwd"));
            items.push(MenuItem::new("Seek Back 10s", "ctx:seek:back"));
            items.push(MenuItem::new("Fullscreen", "ctx:fullscreen"));
            items.push(MenuItem::new("Picture in Picture", "ctx:pip"));
            items.push(MenuItem::new("Up Next List", "ctx:lists"));
            items.push(MenuItem::new("Subtitles", "ctx:subtitles"));
            items.push(MenuItem::new("Audio Track", "ctx:audio"));
            items.push(MenuItem::new("Audio Output", "ctx:output"));
            items.push(MenuItem::separator());
            items.push(MenuItem::new("Trim Mode", "ctx:trim"));
            items.push(MenuItem::new("Set Trim In (I)", "ctx:trim:in"));
            items.push(MenuItem::new("Set Trim Out (O)", "ctx:trim:out"));
            items.push(MenuItem::new("Export Trim", "ctx:trim:export"));
            items.push(MenuItem::new("Restart from Beginning", "ctx:restart"));
            items.push(MenuItem::separator());
            items.push(MenuItem::new("Copy Source", "ctx:copy-path"));
        } else {
            items.push(MenuItem::new("Open File\u{2026}", "ctx:open"));
        }
        self.menu.open(&self.conn, x, y, items);
        println!("PLAYER_MENU source={}", self.source.clone().unwrap_or_default());
    }

    fn player_menu_action(&mut self, action: &str) {
        if action.starts_with("set-") || action.starts_with("menu:") {
            self.act(action, 0);
            self.draw();
            return;
        }
        match action {
            "ctx:playpause" => self.act("playpause", 0),
            "ctx:stop" => self.act("stop", 0),
            "ctx:next" => self.act("next", 0),
            "ctx:prev" => self.act("prev", 0),
            "ctx:chapter:next" => self.act("chapter:next", 0),
            "ctx:chapter:prev" => self.act("chapter:prev", 0),
            "ctx:fullscreen" => self.act("fullscreen", 0),
            "ctx:mute" => self.act("mute", 0),
            "ctx:seek:fwd" => self.act("seek:fwd", 0),
            "ctx:seek:back" => self.act("seek:back", 0),
            "ctx:subtitles" => self.act("subtitles", 0),
            "ctx:pip" => self.act("pip", 0),
            "ctx:lists" => self.act("lists", 0),
            "ctx:audio" => self.act("audio", 0),
            "ctx:output" => self.act("output", 0),
            "ctx:trim" => self.act("trim", 0),
            "ctx:trim:in" => self.act("trim:in", 0),
            "ctx:trim:out" => self.act("trim:out", 0),
            "ctx:trim:export" => self.act("trim:export", 0),
            "ctx:restart" => self.act("restart", 0),
            "ctx:add-list" => {
                if let Some(src) = self.source.clone() {
                    self.path_text = src;
                    self.act("playlist:add", 0);
                }
            }
            "ctx:open" => {
                self.open_file_panel();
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
                    'o' => { self.open_file_panel(); }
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
        // Integrated-player keys (QuickTime/VLC shape):
        // Space/K play-pause, arrows seek 5s (Shift 30s),
        // J/L seek 10s, M mute, F fullscreen, Esc leaves
        // fullscreen, N/P next/previous, Up/Down volume.
        let step = if state & 1 != 0 { 30.0 } else { 5.0 };
        match key {
            markhor_appkit::Key::Char(' ') | markhor_appkit::Key::Char('k') => self.act("playpause", 0),
            markhor_appkit::Key::Char('f') => self.act("fullscreen", 0),
            markhor_appkit::Key::Char('m') => self.act("mute", 0),
            markhor_appkit::Key::Char('j') => self.seek_by(-10.0),
            markhor_appkit::Key::Char('l') => self.seek_by(10.0),
            markhor_appkit::Key::Char('n') => self.act("next", 0),
            markhor_appkit::Key::Char('i') => self.act("trim:in", 0),
            markhor_appkit::Key::Char('o') => self.act("trim:out", 0),
            markhor_appkit::Key::Char('t') => self.act("trim", 0),
            markhor_appkit::Key::Char('u') => self.act("lists", 0),
            markhor_appkit::Key::Char('a') => self.act("audio", 0),
            markhor_appkit::Key::Char('p') => self.act("prev", 0),
            markhor_appkit::Key::Right => self.seek_by(step),
            markhor_appkit::Key::Left => self.seek_by(-step),
            markhor_appkit::Key::Up => self.act("vol:+", 0),
            markhor_appkit::Key::Down => self.act("vol:-", 0),
            markhor_appkit::Key::Escape if self.fullscreen => self.set_fullscreen(false),
            _ => {}
        }
    }
}

fn fmt_t(s: f64) -> String { markhor_appkit::fmt_duration(s) } // R254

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
        Some("--audio-tracks") if args.len() == 3 => {
            let r = probe_all(&args[2]);
            for t in &r.audio {
                println!("PLAYER_AUDIO_TRACK index={} aid={} label={}", t.stream_index, t.mpv_aid, t.label);
            }
            println!("PLAYER_AUDIO_OK tracks={} has_video={} title={} artist={}",
                r.audio.len(), r.media.has_video, r.media.title, r.media.artist);
            true
        }
        Some("--resume") if args.len() == 3 => {
            let pos = st.positions.iter().find(|(s, _, _)| s == &args[2])
                .map(|(_, pos, dur)| if resume_valid(*pos, *dur) { *pos } else { 0.0 })
                .unwrap_or(0.0);
            println!("PLAYER_RESUME src={} position={:.1}", args[2], pos);
            true
        }
        Some("--set-resume") if args.len() == 4 => {
            let pos: f64 = args[3].parse().unwrap_or(0.0);
            st.positions.retain(|(s, _, _)| s != &args[2]);
            if pos > 0.0 { st.positions.insert(0, (args[2].clone(), pos, 0.0)); }
            save_store(&st);
            println!("PLAYER_RESUME_SET src={} position={:.1}", args[2], pos);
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
    markhor_appkit::scaled_window_min(f, (700, 1060), (580, 700))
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
    let src_arg = args.get(1).map(|a| normalize_source(a)).filter(|a| {
        a.starts_with("http://") || a.starts_with("https://") || std::path::Path::new(a).is_file()
    });
    // R9: a folder argument queues its media (sorted)
    // and opens the first, like a drop — it was
    // silently ignored, leaving an empty Up Next.
    let folder_media: Vec<String> = match args.get(1) {
        Some(a) if std::path::Path::new(a).is_dir() => {
            Player::expand_media_paths(&[std::path::PathBuf::from(a)])
        }
        _ => Vec::new(),
    };
    let (conn, win, w, h) = markhor_appkit::open_window_sized("markhor-player", "Player", "MARKHOR_PLAYER_GEOMETRY", (110, 50, 940, 740), window_size());
    let theme = LiveTheme::new();
    let backend = backend_name();
    let store = load_store();
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let drop_target = markhor_appkit::xdnd::DropTarget::new(&conn, win);
    // Integrated stage: video child window + input-only
    // overlay above it, both unmapped until playback.
    let stage0 = player_layout(w, h, &theme.metrics, false, false, store.show_lists, false);
    let video_win = markhor_x11::create_window_bg(&conn, win,
        stage0.stage_x as i16, stage0.stage_y as i16,
        stage0.stage_w.max(1) as u16, stage0.stage_h.max(1) as u16,
        x11rb::protocol::xproto::EventMask::NO_EVENT, false, Some(0))
        .expect("player stage window");
    let overlay_win = {
        let id = conn.generate_id().expect("overlay id");
        let aux = x11rb::protocol::xproto::CreateWindowAux::new()
            .event_mask(x11rb::protocol::xproto::EventMask::BUTTON_PRESS
                | x11rb::protocol::xproto::EventMask::BUTTON_RELEASE
                // Motion over the video must refresh the
                // fullscreen controls/cursor auto-hide
                // clock directly (r300fix batch1).
                | x11rb::protocol::xproto::EventMask::POINTER_MOTION
                | x11rb::protocol::xproto::EventMask::KEY_PRESS);
        conn.create_window(0, id, win,
            stage0.stage_x as i16, stage0.stage_y as i16,
            stage0.stage_w.max(1) as u16, stage0.stage_h.max(1) as u16,
            0, x11rb::protocol::xproto::WindowClass::INPUT_ONLY, 0, &aux)
            .expect("player overlay window");
        id
    };
    // Floating-bar child (fullscreen/PiP): ARGB so the
    // pill's rounded corners + shadow composite over the
    // video; shaped to the pill comp-off. Unmapped until
    // sync_stage_windows shows it.
    let bar_win = {
        let mask = x11rb::protocol::xproto::EventMask::BUTTON_PRESS
            | x11rb::protocol::xproto::EventMask::BUTTON_RELEASE
            | x11rb::protocol::xproto::EventMask::POINTER_MOTION
            | x11rb::protocol::xproto::EventMask::EXPOSURE;
        match markhor_x11::argb_visual(&conn, 0) {
            Some((visual, colormap)) => markhor_x11::create_argb_window(
                &conn, 0, win, 0, 0, 16, 16, visual, colormap, mask, false)
                .expect("player bar window"),
            None => markhor_x11::create_window_bg(&conn, win, 0, 0, 16, 16,
                mask, false, Some(0)).expect("player bar window"),
        }
    };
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
        aspect: AspectMode::from_key(&store.aspect),
        volume: store.volume,
        muted: store.muted,
        // Fullscreen is a live window state, never restored
        // at launch (the stored flag is kept for compat).
        fullscreen: false,
        video_win,
        overlay_win,
        bar_win,
        painting_bar: false,
        embedded: None,
        pending_embed: None,
        pid_atom: None,
        adopt_atom: None,
        mpv_tx: None,
        mpv_seq: 100,
        last_stage_click: None,
        fs_restore: None,
        subs: Vec::new(),
        sub_sel: None,
        audio: Vec::new(),
        audio_sel: None,
        media: MediaInfo::default(),
        buffered: Arc::new(Mutex::new(0.0)),
        positions: store.positions.clone(),
        show_lists: store.show_lists,
        pip: false,
        pip_restore: None,
        indicator: None,
        last_pointer: std::time::Instant::now(),
        bar_was_visible: true,
        cursor_hidden: false,
        trim_mode: false,
        trim_in: None,
        trim_out: None,
        export: None,
        probe_rx: None,
        output_rx: None,
        sinks: Vec::new(),
        sink_current: String::new(),
        last_pos_seen: (0.0, std::time::Instant::now()),
        stalled: false,
        chapters: Vec::new(),
        path_text: src_arg.clone().unwrap_or_default(),
        path_c: 0,
        focus_path: false,
        url_modal: false,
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
        panel: None,
        drop_target,
    };
    app.path_c = app.path_text.len();
    app.fetch_outputs();
    if let Some(src) = &src_arg {
        app.open_source(src, false);
    } else if !folder_media.is_empty() {
        let mut seen: std::collections::HashSet<String> =
            app.playlist.iter().cloned().collect();
        for src in &folder_media {
            if seen.insert(src.clone()) {
                app.playlist.push(src.clone());
            }
        }
        let first = folder_media[0].clone();
        app.current = app.playlist.iter().position(|x| x == &first);
        app.path_text = first.clone();
        app.path_c = app.path_text.len();
        app.status = format!("Queued {} from folder", folder_media.len());
        println!("PLAYER_FOLDER_QUEUED count={} playlist={}",
            folder_media.len(), app.playlist.len());
        app.save();
        app.open_source(&first, false);
    } else {
        // r300fix batch1 (owner: "No Video Open though
        // the file is in Up Next/Recent"): a plain launch
        // restores the last title ready to play — most
        // recent first, then the head of Up Next — when
        // it still exists. No autoplay: Play (or the
        // row click) starts it, resume position kept.
        let restore = app.recents.iter().chain(app.playlist.iter())
            .find(|s| s.contains("://")
                || std::path::Path::new(s.as_str()).is_file())
            .cloned();
        if let Some(src) = restore {
            println!("PLAYER_RESTORE src={}", src);
            app.open_source(&src, false);
            app.status = "Ready \u{2014} press Play".into();
        }
    }
    app.draw();
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![
            ("Open File\u{2026}".into(), "open:file".into()),
            ("Open URL".into(), "open".into()),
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
        ("View".into(), vec![
            ("Fullscreen".into(), "fullscreen".into()),
            ("Picture in Picture".into(), "pip".into()),
            ("Up Next List".into(), "lists".into()),
            ("Trim Mode".into(), "trim".into()),
        ]),
        ("Playback".into(), vec![
            ("Play/Pause".into(), "playpause".into()),
            ("Stop".into(), "stop".into()),
            ("Next".into(), "next".into()),
            ("Previous".into(), "prev".into()),
            ("Next Chapter".into(), "chapter:next".into()),
            ("Previous Chapter".into(), "chapter:prev".into()),
            ("-".into(), "-".into()),
            ("Playback Speed".into(), "speed".into()),
            ("Seek Forward 10s".into(), "seek:fwd".into()),
            ("Seek Back 10s".into(), "seek:back".into()),
            ("Volume Up".into(), "vol:+".into()),
            ("Volume Down".into(), "vol:-".into()),
            ("Mute".into(), "mute".into()),
            ("Subtitles".into(), "subtitles".into()),
            ("Audio Track".into(), "audio".into()),
            ("Audio Output".into(), "output".into()),
            ("Set Trim In".into(), "trim:in".into()),
            ("Set Trim Out".into(), "trim:out".into()),
            ("Export Trim".into(), "trim:export".into()),
            ("Restart from Beginning".into(), "restart".into()),
        ]),
        ("Help".into(), vec![("About Player".into(), "about".into())]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("PLAYER_READY backend={} playlist={} recents={}", backend, app.playlist.len(), app.recents.len());
    markhor_core::log("markhor-player", "PLAYER_READY");
    // Autoplay only an explicitly opened file/folder;
    // a restored last title waits for Play.
    if app.source.is_some()
        && (src_arg.is_some() || !folder_media.is_empty())
        && std::env::var("MARKHOR_PLAYER_NO_AUTOPLAY").is_err() {
        let resume = app.source.as_deref().map(|s| app.resume_for(s)).unwrap_or(0.0);
        app.play(resume);
        if resume > 0.0 && app.child.is_some() {
            app.status = format!("Resumed at {} \u{2014} Restart plays from the beginning", fmt_t(resume));
        }
        app.draw();
    }
    loop {
        app.try_embed();
        app.poll_workers();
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
                app.embedded = None;
                app.pending_embed = None;
                app.mpv_tx = None;
                app.clear_adopt();
                app.sync_stage_windows();
                let (pos, dur) = app.position();
                if !status.success() || (dur == 0.0 && pos == 0.0) {
                    // S13-241: a backend that could not decode
                    // the source is a failure, never "Finished",
                    // and it does not auto-advance past it.
                    app.status = "Playback failed \u{2014} the file or stream could not be decoded".into();
                    println!("PLAYER_PLAYBACK_FAILED status={} pos={:.1} dur={:.1}", status, pos, dur);
                } else {
                    app.status = "Finished".into();
                    if let Some(src) = app.source.clone() {
                        app.positions.retain(|(s, _, _)| s != &src);
                        app.save();
                    }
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
        {
            let now_s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64 / 500).unwrap_or(0);
            if now_s != app.last_draw_s {
                app.last_draw_s = now_s;
                // Stall watchdog: position frozen >3 s
                // while playing degrades to a status; the
                // window stays responsive, Restart/Stop live.
                if app.child.is_some() {
                    let (pos, _) = app.position();
                    if (pos - app.last_pos_seen.0).abs() > 0.05 {
                        app.last_pos_seen = (pos, std::time::Instant::now());
                        app.stalled = false;
                    } else if is_stalled(true, app.paused,
                        app.last_pos_seen.1.elapsed().as_secs_f64()) && !app.stalled {
                        app.stalled = true;
                        app.status = "Backend stalled \u{2014} controls are live; Restart or Stop".into();
                        println!("PLAYER_STALL backend={} position={:.1}", app.backend, pos);
                    }
                    if now_s % 10 == 0 && !app.paused {
                        app.remember_position();
                    }
                }
                let bar_now = app.bar_visible();
                app.sync_cursor();
                if bar_now != app.bar_was_visible {
                    // Overlay shrinks/grows with the bar
                    // (fullscreen bar clicks must land).
                    app.sync_stage_windows();
                    println!("PLAYER_CONTROLS visible={} fullscreen={}", bar_now, app.fullscreen);
                }
                if app.child.is_some() || app.export.is_some()
                    || bar_now != app.bar_was_visible
                    || app.indicator.as_ref().map(|(_, at)| at.elapsed() < std::time::Duration::from_millis(1200)).unwrap_or(false) {
                    app.draw();
                }
                app.bar_was_visible = bar_now;
            }
        }
        // r100fix1: open-panel async scan/thumbs need
        // repaints while they stream in.
        if app.panel.as_ref().map(|p| p.needs_tick()).unwrap_or(false) {
            app.draw();
        }
        // R7: bounded drop conversion wait.
        if app.drop_target.expire(&app.conn, app.win).is_some() {
            app.status = "Drop timed out \u{2014} the source sent no data".into();
            app.draw();
        }
        let Some(event) = markhor_appkit::poll_event(&app.conn) else {
            if markhor_appkit::take_close_request().is_some() {
                app.remember_position();
                app.stop_child();
                println!("WM_DELETE_CLOSE app=player");
                std::process::exit(0);
            }
            continue;
        };
        app.clip.handle_event(&app.conn, &event);
        if let Some(drop) = app.drop_target.handle(&app.conn, app.win, &event) {
            use markhor_appkit::xdnd::DropEvent;
            match drop {
                DropEvent::Hover(on) => {
                    app.status = if on { "Drop media files to play them".into() } else { String::new() };
                    println!("PLAYER_XDND_HOVER on={}", on);
                    app.draw();
                }
                DropEvent::Dropped(paths) => app.drop_paths(paths),
                DropEvent::Failed => {
                    app.status = "That drop had no media files".into();
                    println!("PLAYER_XDND_FINISHED success=false");
                    app.draw();
                }
            }
            let _ = app.conn.flush();
            continue;
        }
        if app.panel.is_some() {
            match &event {
                Event::ButtonPress(e) => {
                    let m = app.theme.metrics.clone();
                    let (w, h) = (app.w, app.h);
                    if let Some(panel) = &mut app.panel {
                        panel.set_modifiers(u16::from(e.state) & 4 != 0,
                            u16::from(e.state) & 1 != 0);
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
                    app.scene.note_expose(e.x as i32, e.y as i32,
                        e.width as i32, e.height as i32);
                    if e.count == 0 { app.draw(); }
                    let _ = app.conn.flush();
                    continue;
                }
                Event::ConfigureNotify(e) if e.window == app.win => {
                    app.w = e.width as i32;
                    app.h = e.height as i32;
                    app.sync_stage_windows();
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
                } else if e.window == app.bar_win && e.count == 0 {
                    app.draw();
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
                        // Stage + embedded video follow the
                        // window (backend scales/letterboxes).
                        app.sync_stage_windows();
                        app.draw();
                    }
                }
            }
            Event::MotionNotify(e) => {
                // Overlay/bar motion is child-relative;
                // hits/tracker live in window coordinates.
                let (mx, my) = if e.event == app.overlay_win {
                    let (vx, vy, _, _) = app.fitted_video_rect();
                    (e.event_x as i32 + vx, e.event_y as i32 + vy)
                } else if e.event == app.bar_win {
                    let (bx, by, _, _) = app.bar_window_rect();
                    (e.event_x as i32 + bx, e.event_y as i32 + by)
                } else {
                    (e.event_x as i32, e.event_y as i32)
                };
                let hover_changed = app.tracker.on_motion(
                    &app.hits, mx, my);
                let was_visible = app.bar_visible();
                app.last_pointer = std::time::Instant::now();
                app.sync_cursor();
                if !was_visible {
                    app.sync_stage_windows();
                    println!("PLAYER_CONTROLS visible=true fullscreen={}", app.fullscreen);
                }
                if !was_visible || hover_changed { app.draw(); }
                app.tracker.apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                // v0.0.66: scrollbar thumb drag scrolls live.
                if let Some((col, grab, track_y, track_h, thumb_h)) = app.sb_drag {
                    let g = app.columns();
                    let (name, offset, len) = app.column_state(col);
                    let max = max_scroll_offset(len, g.visible);
                    let next = sb_drag_offset(my, grab, track_y, track_h, thumb_h, max);
                    if next != offset {
                        app.set_column_offset(col, next);
                        println!("PLAYER_SB_DRAG column={} offset={} max={}", name, next, max);
                        app.draw();
                    }
                } else if app.vol_drag.is_some() {
                    // v0.0.63/64: live drag previews (no commit).
                    let v = { let g = bar_geom(&app.layout(), &app.theme.metrics); markhor_appkit::volume_at_x(mx, g.xs[9], g.ws[9]) };
                    if app.vol_drag != Some(v) {
                        app.vol_drag = Some(v);
                        println!("PLAYER_VOLUME_DRAG volume={}", v);
                        app.draw();
                    }
                } else if app.seek_drag.is_some() {
                    let frac = app.seek_frac(mx);
                    if app.seek_drag.map(|f| (f - frac).abs() > 0.001).unwrap_or(false) {
                        app.seek_drag = Some(frac);
                        println!("PLAYER_SEEK_DRAG frac={:.3}", frac);
                        app.draw();
                    }
                }
            }
            Event::ButtonRelease(mut e) => {
                if e.event == app.bar_win {
                    let (bx, by, _, _) = app.bar_window_rect();
                    e.event_x += bx as i16;
                    e.event_y += by as i16;
                }
                // v0.0.66: release ends a scrollbar thumb drag.
                if e.detail == 1 {
                    if let Some((col, ..)) = app.sb_drag.take() {
                        let g = app.columns();
                        let (name, offset, len) = app.column_state(col);
                        println!("PLAYER_SB_DRAG_END column={} offset={} max={}",
                            name, offset, max_scroll_offset(len, g.visible));
                        app.draw();
                    }
                }
                // v0.0.63/64: commit a drag exactly once.
                if e.detail == 1 && app.vol_drag.take().is_some() {
                    let v = { let g = bar_geom(&app.layout(), &app.theme.metrics); markhor_appkit::volume_at_x(e.event_x as i32, g.xs[9], g.ws[9]) };
                    app.set_volume(v);
                } else if e.detail == 1 && app.seek_drag.take().is_some() {
                    let frac = app.seek_frac(e.event_x as i32);
                    app.seek_to(frac);
                }
            }
            Event::ButtonPress(e) if e.event == app.overlay_win || e.event == app.video_win => {
                // Clicks on the video land here (input-only
                // overlay), never in the backend: click =
                // play/pause, double-click = fullscreen,
                // right-click = menu, wheel = volume.
                let _ = app.conn.set_input_focus(
                    x11rb::protocol::xproto::InputFocus::PARENT, app.win,
                    x11rb::CURRENT_TIME);
                app.focus_path = false;
                // A click is pointer activity: controls +
                // cursor come back with it (r300fix).
                app.last_pointer = std::time::Instant::now();
                app.sync_cursor();
                app.sync_stage_windows();
                match e.detail {
                    1 => {
                        let now = std::time::Instant::now();
                        let double = app.last_stage_click
                            .map(|t| now.duration_since(t).as_millis() < 400)
                            .unwrap_or(false);
                        app.last_stage_click = Some(now);
                        if double {
                            app.last_stage_click = None;
                            println!("PLAYER_STAGE_DOUBLE_CLICK");
                            app.act("fullscreen", 0);
                        } else {
                            println!("PLAYER_STAGE_CLICK");
                            app.act("playpause", 0);
                        }
                    }
                    3 => app.open_player_menu(e.root_x as i32, e.root_y as i32),
                    4 => app.act("vol:+", 0),
                    5 => app.act("vol:-", 0),
                    _ => {}
                }
            }
            Event::ButtonPress(mut e) => {
                // Bar-child clicks are bar-relative.
                if e.event == app.bar_win {
                    let (bx, by, _, _) = app.bar_window_rect();
                    e.event_x += bx as i16;
                    e.event_y += by as i16;
                    app.last_pointer = std::time::Instant::now();
                }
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
                            let v = { let g = bar_geom(&app.layout(), &app.theme.metrics); markhor_appkit::volume_at_x(x, g.xs[9], g.ws[9]) };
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

    #[test]
    fn r15_backend_args_dashdash_before_source() {
        let m = mpv_args(1.0, 80, 42, 0.0, None, None, "/tmp/s.sock", AspectMode::Original, "--script=/tmp/evil.lua");
        assert_eq!(m[m.len() - 2], "--");
        assert_eq!(m[m.len() - 1], "--script=/tmp/evil.lua");
        let f = ffplay_args(1.0, 80, 0.0, 640, 360, None, None, AspectMode::Original, "-volume");
        assert_eq!(f[f.len() - 2], "--");
        assert_eq!(f[f.len() - 1], "-volume");
    }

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
        // 940x740 default window, 28px rows, lists heading
        // from the integrated layout (below stage+controls).
        let m = markhor_theme::Metrics::default();
        let l = player_layout(940, 740, &m, false, false, true, false);
        assert_eq!(l.lists_y, 546);
        let g = column_geometry(940, 740, 28, l.lists_y);
        assert_eq!(g.col_w, 286);
        assert_eq!(g.xs, [24, 326, 628]);
        assert_eq!(g.clip_xs, [16, 318, 620]);
        assert_eq!((g.top, g.bottom, g.row_h, g.step), (565, 706, 28, 30));
        assert_eq!(g.visible, 4);
        assert_eq!(g.rows_h(), 118);
        // Minimum window still shows list rows; a too-short
        // window shows none rather than overlapping controls.
        let l = player_layout(700, 580, &m, false, false, true, false);
        assert_eq!(column_geometry(700, 580, 28, l.lists_y).visible, 4);
        // Row height token floor.
        assert_eq!(column_geometry(940, 740, 10, 548).row_h, 20);
    }

    #[test]
    fn column_at_routes_wheel_by_column() {
        let g = column_geometry(940, 740, 28, 548);
        assert_eq!(g.column_at(100, 600), Some(0));
        assert_eq!(g.column_at(400, 600), Some(1));
        assert_eq!(g.column_at(700, 600), Some(2));
        // Heading scrolls its column; gutter/status do not.
        assert_eq!(g.column_at(700, 548), Some(2));
        assert_eq!(g.column_at(310, 600), None); // gutter + scrollbar
        assert_eq!(g.column_at(700, 706), None); // status line
        assert_eq!(g.column_at(700, 300), None); // video stage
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
        let a = mpv_args(1.5, 60, 0x1234, 4.0, Some(&t), None, "/run/x.sock", AspectMode::Fill, "/v.mkv");
        assert!(a.contains(&"--sid=2".to_string()), "{a:?}");
        assert!(!a.contains(&"--sid=3".to_string()), "{a:?}");
        assert!(a.contains(&"--input-ipc-server=/run/x.sock".to_string()));
        assert!(a.contains(&"--no-terminal".to_string()));
        assert!(a.contains(&"--start=4.0".to_string()));
        // Integrated stage: embedded via --wid, mpv's own
        // OSC/bindings off, never backend fullscreen.
        assert!(a.contains(&"--wid=4660".to_string()), "{a:?}");
        assert!(a.contains(&"--osc=no".to_string()), "{a:?}");
        assert!(a.contains(&"--input-default-bindings=no".to_string()), "{a:?}");
        // Explicit VO fallback list: default-VO fallback
        // loses --wid embedding (measured mpv 0.37/Xvfb).
        assert!(a.contains(&"--vo=gpu,x11".to_string()), "{a:?}");
        // r100fix1 codec/perf + aspect initial state.
        assert!(a.contains(&"--hwdec=auto-safe".to_string()), "{a:?}");
        assert!(a.contains(&"--vd-lavc-threads=0".to_string()), "{a:?}");
        assert!(a.contains(&"--panscan=1".to_string()), "{a:?}");
        assert!(!a.iter().any(|x| x.contains("fullscreen")), "{a:?}");
        assert_eq!(a.last().map(String::as_str), Some("/v.mkv"));
        let a = mpv_args(1.0, 80, 0x1234, 0.0, None, None, "/run/x.sock", AspectMode::Ratio4x3, "/v.mkv");
        assert!(a.contains(&"--sid=no".to_string()), "{a:?}");
        assert!(a.iter().any(|x| x.starts_with("--video-aspect-override=1.333")), "{a:?}");
        assert!(!a.iter().any(|x| x.starts_with("--start")), "{a:?}");
    }

    #[test]
    fn ffplay_args_stage_sized_no_fullscreen() {
        let a = ffplay_args(1.0, 80, 0.0, 892, 310, None, None, AspectMode::Ratio16x9, "/v.mp4");
        assert!(a.windows(2).any(|w| w == ["-x", "892"]), "{a:?}");
        assert!(a.windows(2).any(|w| w == ["-y", "310"]), "{a:?}");
        assert!(a.contains(&"-noborder".to_string()), "{a:?}");
        assert!(a.windows(2).any(|w| w == ["-threads", "0"]), "{a:?}");
        assert!(a.contains(&"-framedrop".to_string()), "{a:?}");
        assert!(a.iter().any(|x| x.contains("setdar=16/9")), "{a:?}");
        assert!(!a.contains(&"-fs".to_string()), "{a:?}");
        assert_eq!(a.last().map(String::as_str), Some("/v.mp4"));
        // Seek + mute volume + speed filters + srt sidecar.
        let a = ffplay_args(1.5, 0, 12.0, 892, 310, Some("/v.srt"), None, AspectMode::Stretch, "/v.mp4");
        assert!(a.windows(2).any(|w| w == ["-ss", "12.0"]), "{a:?}");
        assert!(a.windows(2).any(|w| w == ["-volume", "0"]), "{a:?}");
        assert!(a.iter().any(|x| x.contains("subtitles=")), "{a:?}");
        assert_eq!(a.iter().filter(|x| *x == "-vf").count(), 1, "{a:?}");
        // Stretch composes with subtitles in one chain.
        assert!(a.iter().any(|x| x.contains("scale=892:310")
            && x.contains("subtitles=")), "{a:?}");
        // R114 accurate seek: trim/atrim to the target,
        // subtitles burned before trim (absolute cues),
        // speed setpts after the timestamp reset.
        let vf = a.windows(2).find(|w| w[0] == "-vf").map(|w| w[1].clone()).unwrap();
        assert!(vf.contains("trim=start=12.000"), "{vf}");
        assert!(vf.find("subtitles=").unwrap() < vf.find("trim=").unwrap(), "{vf}");
        assert!(vf.find("trim=").unwrap() < vf.find("setpts=PTS/1.50").unwrap(), "{vf}");
        let af = a.windows(2).find(|w| w[0] == "-af").map(|w| w[1].clone()).unwrap();
        assert!(af.contains("atrim=start=12.000"), "{af}");
        assert!(af.find("atrim=").unwrap() < af.find("atempo=").unwrap(), "{af}");
        // No seek: no trim.
        let a = ffplay_args(1.0, 80, 0.0, 892, 310, None, None, AspectMode::Original, "/v.mp4");
        assert!(!a.iter().any(|x| x.contains("trim=")), "{a:?}");
    }

    #[test]
    fn mute_and_seek_by_math() {
        assert_eq!(effective_volume(80, false), 80);
        assert_eq!(effective_volume(80, true), 0);
        assert_eq!(effective_volume(140, false), 100);
        assert_eq!(seek_target(10.0, 5.0, 120.0), 15.0);
        assert_eq!(seek_target(10.0, -30.0, 120.0), 0.0);
        assert_eq!(seek_target(118.0, 30.0, 120.0), 119.5);
        // R184 scrubber far-right: frac 1.0 clamps off EOF.
        assert_eq!(seek_target(0.0, 120.0, 120.0), 119.5);
        assert_eq!(seek_target(10.0, 5.0, 0.0), 15.0);
    }

    #[test]
    fn embed_candidate_matches_child_pid_only() {
        let wins = [(0x100, Some(111)), (0x200, None), (0x300, Some(222))];
        assert_eq!(embed_candidate(&wins, 222), Some(0x300));
        assert_eq!(embed_candidate(&wins, 999), None);
        assert_eq!(embed_candidate(&[], 222), None);
    }

    #[test]
    fn normalize_source_file_uri_and_home() {
        assert_eq!(normalize_source("file:///home/alex/Videos/a%20b.mp4"),
                   "/home/alex/Videos/a b.mp4");
        assert_eq!(normalize_source("file://localhost/home/alex/x.mkv"),
                   "/home/alex/x.mkv");
        assert_eq!(normalize_source("https://example.com/v.mp4"),
                   "https://example.com/v.mp4");
        assert_eq!(normalize_source("  /home/alex/x.mp4  "), "/home/alex/x.mp4");
        // Percent-decoding is UTF-8 safe and leaves a
        // stray % alone.
        assert_eq!(normalize_source("file:///tmp/%D8%A7.mp4"), "/tmp/\u{627}.mp4");
        assert_eq!(percent_decode("/tmp/100%.mp4"), "/tmp/100%.mp4");
    }

    #[test]
    fn floating_bar_layout_stage_lists_stack() {
        let m = markhor_theme::Metrics::default();
        // Default window: slim header, stage with the
        // floating bar over its bottom strip, lists below.
        let l = player_layout(940, 740, &m, false, false, true, false);
        assert_eq!((l.stage_x, l.stage_y, l.stage_w, l.stage_h), (24, 52, 892, 486));
        assert_eq!((l.bar_x, l.bar_w), (40, 860));
        assert!(l.bar_y + l.bar_h <= l.stage_y + l.stage_h - 12 + 1, "{l:?}");
        assert!(l.seek_y > l.bar_y && l.transport_y > l.seek_y);
        assert!(l.transport_y + m.button_height <= l.bar_y + l.bar_h);
        assert_eq!(l.lists_y, 546);
        // Video rect sits above the bar reserve.
        let (_, vy, _, vh) = video_rect(&l);
        assert!(vy + vh <= l.bar_y, "{l:?}");
        // Hiding lists grows the stage; trim grows the bar.
        assert!(player_layout(940, 740, &m, false, false, false, false).stage_h > l.stage_h);
        assert!(player_layout(940, 740, &m, false, false, true, true).bar_h > l.bar_h);
        // Taller window: the stage grows first.
        assert!(player_layout(940, 940, &m, false, false, true, false).stage_h > l.stage_h);
        // Fullscreen + PiP: no chrome, stage fills the
        // WHOLE window (no status strip), video rect is
        // the full stage (bar floats over it), and the
        // bar is a centred pill, not a full-width strip.
        for (fs, pip) in [(true, false), (false, true)] {
            let f = player_layout(1280, 720, &m, fs, pip, true, false);
            assert_eq!((f.stage_x, f.stage_y, f.stage_w, f.stage_h), (0, 0, 1280, 720));
            assert!(!f.chrome);
            assert_eq!(video_rect(&f), (0, 0, 1280, 720));
            assert!(f.bar_y + f.bar_h <= 720, "{f:?}");
            assert!(f.bar_w <= 880 && f.bar_x > 0, "{f:?}");
            assert_eq!(f.bar_x + f.bar_w / 2, 640);
        }
        // Sweep: bar inside stage, rows inside bar.
        for w in (480..=1600).step_by(40) {
            for h in (420..=1000).step_by(40) {
                for (fs, pip, lists, trim) in
                    [(false, false, true, false), (true, false, true, true),
                     (false, true, false, false)] {
                    let l = player_layout(w, h, &m, fs, pip, lists, trim);
                    assert!(l.stage_x >= 0 && l.stage_x + l.stage_w <= w, "{w}x{h} {l:?}");
                    assert!(l.bar_x >= l.stage_x && l.bar_x + l.bar_w <= l.stage_x + l.stage_w, "{w}x{h} {l:?}");
                    assert!(l.seek_y >= l.bar_y && l.transport_y > l.seek_y, "{w}x{h} {l:?}");
                    let bg = bar_geom(&l, &m);
                    assert!(bg.ws.iter().all(|&x| x >= 0));
                    assert!(bg.xs[12] + bg.ws[12] <= l.bar_x + l.bar_w, "{w}x{h} {bg:?}");
                }
            }
        }
        // Seek track leaves room for elapsed + remaining.
        let (bx, bw) = seek_track(&l);
        assert_eq!((bx, bw), (108, 680));
    }

    #[test]
    fn audio_tracks_and_probe_parse() {
        let v = serde_json::json!({
            "streams": [
                {"index": 0, "codec_type": "video", "codec_name": "h264"},
                {"index": 1, "codec_type": "audio", "codec_name": "aac", "channels": 2,
                 "tags": {"language": "eng"}},
                {"index": 2, "codec_type": "audio", "codec_name": "ac3", "channels": 6,
                 "tags": {"language": "urd", "title": "Commentary"}},
                {"index": 3, "codec_type": "subtitle", "codec_name": "subrip",
                 "tags": {"language": "eng"}},
            ],
            "format": {"duration": "120.5", "tags": {"title": "Film", "artist": "A"}}
        });
        let (subs, audio, media) = parse_probe(&v);
        assert_eq!(subs.len(), 1);
        assert_eq!(audio.len(), 2);
        assert_eq!((audio[0].stream_index, audio[0].mpv_aid), (1, 1));
        assert_eq!((audio[1].stream_index, audio[1].mpv_aid), (2, 2));
        assert!(audio[1].label.contains("Commentary"));
        assert!(media.has_video);
        assert_eq!((media.title.as_str(), media.duration), ("Film", 120.5));
        // Attached cover art is not video (audio-only view).
        let v = serde_json::json!({"streams": [
            {"index": 0, "codec_type": "audio", "codec_name": "mp3", "channels": 2},
            {"index": 1, "codec_type": "video", "codec_name": "mjpeg",
             "disposition": {"attached_pic": 1}},
        ], "format": {"tags": {"title": "Song", "artist": "Singer", "album": "LP"}}});
        let (_, audio, media) = parse_probe(&v);
        assert_eq!(audio.len(), 1);
        assert!(!media.has_video);
        assert_eq!(media.album, "LP");
        assert_eq!(mpv_aid_command(&audio[0]),
            serde_json::json!(["set_property", "aid", 1]));
    }

    #[test]
    fn resume_trim_buffered_stall_rules() {
        assert!(!resume_valid(5.0, 120.0));
        assert!(resume_valid(60.0, 120.0));
        assert!(!resume_valid(115.0, 120.0));
        assert!(resume_valid(60.0, 0.0));
        assert_eq!(trim_range(Some(10.0), Some(40.0), 120.0), Ok((10.0, 40.0)));
        assert!(trim_range(None, Some(40.0), 120.0).is_err());
        assert!(trim_range(Some(40.0), Some(10.0), 120.0).is_err());
        assert!(trim_range(Some(10.0), Some(10.2), 120.0).is_err());
        assert_eq!(trim_range(Some(10.0), Some(130.0), 120.0), Err("Trim points are outside the media".into()));
        assert_eq!(buffered_frac(30.0, 90.0, 120.0), 0.75);
        assert_eq!(buffered_frac(60.0, 30.0, 120.0), 0.5); // never behind played
        assert_eq!(buffered_frac(0.0, 0.0, 0.0), 0.0);
        assert!(is_stalled(true, false, 3.5));
        assert!(!is_stalled(true, true, 30.0));
        assert!(!is_stalled(false, false, 30.0));
        assert!(!is_stalled(true, false, 1.0));
        let dir = std::env::temp_dir();
        let t = trim_export_target(&dir, "/v/My Film.mkv");
        assert!(t.to_string_lossy().ends_with("My Film-trim.mkv"), "{t:?}");
        let (sinks, cur) = parse_sinks(
            "53\talsa_output.pci.analog-stereo\tPipeWire\ts16le\n54\tbluez_output.AA\tPipeWire\ts16le\n",
            "alsa_output.pci.analog-stereo\n");
        assert_eq!(sinks.len(), 2);
        assert_eq!(cur, "alsa_output.pci.analog-stereo");
        assert_eq!(sink_label(""), "System");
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
    fn mpv_live_commands_wire_shape() {
        // Every live control is one JSON line mpv applies to
        // the RUNNING process (no restart): exact command
        // arrays, typed values (bool pause/mute, numeric
        // sid, string "no"), request_id >= 100.
        let line = ipc_command_line(mpv_seek_command(42.5), 101);
        let v: serde_json::Value = serde_json::from_str(&line).unwrap();
        assert_eq!(v["command"], serde_json::json!(["seek", 42.5, "absolute+exact"]));
        assert_eq!(v["request_id"], 101);
        assert!(line.ends_with('\n'));
        assert_eq!(mpv_pause_command(true),
            serde_json::json!(["set_property", "pause", true]));
        assert_eq!(mpv_volume_command(140),
            serde_json::json!(["set_property", "volume", 100]));
        assert_eq!(mpv_mute_command(true),
            serde_json::json!(["set_property", "mute", true]));
        assert_eq!(mpv_speed_command(1.25),
            serde_json::json!(["set_property", "speed", 1.25]));
        let t = SubtitleTrack { stream_index: 3, mpv_sid: 2, label: "urd (subrip)".into() };
        assert_eq!(mpv_sid_command(Some(&t)),
            serde_json::json!(["set_property", "sid", 2]));
        assert_eq!(mpv_sid_command(None),
            serde_json::json!(["set_property", "sid", "no"]));
        // Negative seek targets clamp to 0, never error mpv.
        assert_eq!(mpv_seek_command(-3.0)[1], 0.0);
        // Reply parsing: command ids only, ok vs error,
        // position replies and events are not command acks.
        assert_eq!(parse_ipc_command_reply(
            r#"{"error":"success","request_id":101}"#), Some((101, true)));
        assert_eq!(parse_ipc_command_reply(
            r#"{"error":"invalid parameter","request_id":102}"#), Some((102, false)));
        assert_eq!(parse_ipc_command_reply(
            r#"{"error":"success","data":1.5,"request_id":1}"#), None);
        assert_eq!(parse_ipc_command_reply(
            r#"{"event":"seek"}"#), None);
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
        let g = column_geometry(940, 740, 28, 548);
        assert_eq!(scrollbar_track_x(&g, 0, 940, 4, 8), 306);
        assert_eq!(scrollbar_track_x(&g, 1, 940, 4, 8), 608);
        assert_eq!(scrollbar_track_x(&g, 2, 940, 4, 8), 910);
    }
    #[test]
    fn player_empty_state_window_bounded() {
        let m = markhor_theme::Metrics::default();
        // Empty state centred in the stage at default size.
        let eg = player_empty_geom(940, 740, &m);
        assert_eq!((eg.cx, eg.cy, eg.w), (470, 295, 600)); // R89 single header row
        let mut big = m.clone();
        big.font_size = 17.0;
        big.heading_font_size = 19.0;
        big.small_font_size = 15.0;
        // Large text: stage moves down, empty state stays
        // inside it.
        let l = player_layout(940, 740, &big, false, false, true, false);
        let eg = player_empty_geom(940, 740, &big);
        assert!(eg.cy > l.stage_y && eg.cy < l.stage_y + l.stage_h, "{eg:?} {l:?}");
        let hg = header_geom(860, &m);
        assert_eq!((hg.backend_x, hg.backend_w), (640, 196));
        assert_eq!(hg.heading_max, 640 - 24 - m.spacing_sm);
        let pg = path_geom(860, &m);
        assert_eq!((pg.field_w, pg.open_x, pg.open_w, pg.add_x, pg.add_w),
                   (580, 614, 104, 726, 110));
        // Floating bar row exact at default size.
        let l = player_layout(940, 740, &m, false, false, true, false);
        let bg = bar_geom(&l, &m);
        assert_eq!(bg.xs.len(), 13);
        assert!(bg.xs[12] + bg.ws[12] <= l.bar_x + l.bar_w - 12 + 1, "{bg:?}");
        assert!(bg.ws[9] > 0); // volume slider segment
        let hag = header_actions_geom(940, &m);
        assert_eq!(hag.xs[4] + hag.ws[4], 916);
        // Narrow 480: empty box bounded by the stage.
        let eg = player_empty_geom(480, 580, &m);
        assert_eq!((eg.cx, eg.w), (240, 432));
        let pg = path_geom(480, &m);
        assert_eq!((pg.field_w, pg.open_x, pg.add_x, pg.add_x + pg.add_w),
                   (200, 234, 346, 456));
        // Invariant sweep: box and rows never leave the
        // window, widths never negative.
        for w in (0..=1200).step_by(7) {
            let eg = player_empty_geom(w, 740, &m);
            let l = player_layout(w, 740, &m, false, false, true, false);
            assert!(eg.w >= 0 && eg.cx - eg.w / 2 >= l.stage_x - 1
                && eg.cx + eg.w / 2 <= l.stage_x + l.stage_w + 1, "w={w}");
            let hg = header_geom(w, &m);
            assert!(hg.heading_max >= 0 && hg.backend_x + hg.backend_w <= w.max(0), "w={w}");
            let pg = path_geom(w, &m);
            assert!(pg.field_w >= 0 && pg.add_x + pg.add_w <= w.max(0), "w={w}");
            let bg = bar_geom(&l, &m);
            assert!(bg.ws.iter().all(|&x| x >= 0));
            assert!(bg.xs[12] + bg.ws[12] <= w.max(0), "w={w}");
            let hag = header_actions_geom(w, &m);
            assert!(hag.ws.iter().all(|&x| x >= 0));
            assert!(hag.xs[3] + hag.ws[3] <= w.max(0), "w={w}");
        }
    }

    #[test]
    fn fit_rect_aspect_fits_and_centres() {
        // 16:9 in the wide-but-short stage rect that made
        // ffplay overflow over the bar (2026-12-30).
        assert_eq!(fit_rect(24, 112, 1032, 332, 1280, 720), (245, 112, 590, 332));
        // Portrait media pillarboxes.
        assert_eq!(fit_rect(0, 0, 800, 600, 720, 1280), (231, 0, 338, 600));
        // Exact fit and unknown size fall back whole.
        assert_eq!(fit_rect(10, 20, 640, 360, 1280, 720), (10, 20, 640, 360));
        assert_eq!(fit_rect(10, 20, 640, 360, 0, 0), (10, 20, 640, 360));
        assert_eq!(fit_rect(0, 0, 0, 100, 1280, 720), (0, 0, 0, 100));
    }

    #[test]
    fn probe_parses_dimensions_and_codecs() {
        let v = serde_json::json!({
            "streams": [
                {"index": 0, "codec_type": "video", "codec_name": "h264",
                 "width": 1280, "height": 720},
                {"index": 1, "codec_type": "audio", "codec_name": "aac", "channels": 2},
            ],
            "format": {"duration": "40.0", "tags": {"title": "Demo Reel"}}
        });
        let (_, _, media) = parse_probe(&v);
        assert_eq!((media.width, media.height), (1280, 720));
        assert_eq!(media.video_codec, "h264");
        assert_eq!(media.audio_codec, "aac");
        assert!(media.has_video);
    }

}
