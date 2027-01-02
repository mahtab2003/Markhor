// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-player — Player for Markhor.
//!
//! Deliberately simple (owner, batch C): one window, an
//! Open control at the top, the video stage, and one
//! translucent floating control bar at the bottom —
//! play/pause, seek + time, volume/mute, fullscreen.
//! No Recent, no Up Next/playlist, no extra panels.
//! A file opens via Open (shared file panel), drag-drop,
//! or argv and plays immediately. Fullscreen is true
//! fullscreen of this window with the bar auto-hiding
//! after 3 s without pointer movement (pointer/click
//! brings it back; Esc/F exits). Clicking the video
//! toggles pause (double-click: fullscreen); Space/K,
//! arrows/J/L, M, F and Esc drive playback.
//!
//! Backends render into the stage: mpv via `--wid`
//! embedding (OSC/bindings off), ffplay by adopting its
//! SDL window into the stage (found by _NET_WM_PID;
//! markhor-wm holds it unmapped pre-map via
//! _MARKHOR_ADOPT_WINDOW so it never flashes separate).
//! An input-only overlay above the stage routes
//! clicks/wheel here, never to the backend; the bar
//! lives in its own ARGB child above the video so it
//! floats over the picture. Under mpv controls are live
//! JSON IPC on the running process; ffplay has no
//! control channel, so pause is SIGSTOP/SIGCONT and
//! seek/volume restart ffplay at the current position,
//! preserving paused. Position/duration come from
//! ffplay's status stream or the mpv IPC socket.
//! Probing (size/codecs/tags/artwork) runs on a worker
//! thread; the UI never waits on ffprobe.

use std::io::{BufRead as _, Read as _, Write as _};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::ConnectionExt as _;

use markhor_appkit::Hits;
use markhor_theme::LiveTheme;

/// Persisted preferences only: volume/mute/fullscreen.
/// (Batch C: no recents/playlist/resume state at all;
/// older player.json keys are simply ignored on load.)
#[derive(Clone, Default)]
struct Store {
    volume: i32,
    muted: bool,
    fullscreen: bool,
}

fn store_path() -> std::path::PathBuf {
    markhor_core::data_dir().join("player.json")
}

/// Normalise a source as it enters Player (r300fix
/// batch1): file:// URIs (Files/other apps hand these
/// over) become plain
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
    Store {
        volume: v.get("volume").and_then(|x| x.as_i64()).unwrap_or(80).clamp(0, 100) as i32,
        muted: v.get("muted").and_then(|x| x.as_bool()).unwrap_or(false),
        fullscreen: v.get("fullscreen").and_then(|x| x.as_bool()).unwrap_or(false),
    }
}

fn save_store(st: &Store) {
    markhor_appkit::save_json(&store_path(), &serde_json::json!({
        "volume": st.volume, "muted": st.muted, "fullscreen": st.fullscreen,
    }));
}

fn which(cmd: &str) -> bool {
    // PATH lookup, never an execution probe: ffplay -version
    // measured ~300 ms wall before first paint (perf
    // 2026-12-23), and this probed mpv AND ffplay.
    markhor_core::which(cmd)
}

/// Backend: mpv when present (live IPC controls), else
/// ffplay (restart-in-place controls). MARKHOR_PLAYER_BACKEND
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
/// JSON document into media facts. An attached-picture
/// stream (album cover) is not video.
fn parse_probe(v: &serde_json::Value) -> MediaInfo {
    let streams = v.get("streams").and_then(|s| s.as_array()).cloned().unwrap_or_default();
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
    MediaInfo {
        has_video, title: tag("title"), artist: tag("artist"),
        album: tag("album"), duration, artwork: None,
        width: dim(video_stream, "width"),
        height: dim(video_stream, "height"),
        video_codec: codec(video_stream),
        audio_codec: codec(audio_stream),
    }
}

struct ProbeResult {
    src: String,
    media: MediaInfo,
}

/// Probe worker body (thread): streams/format in one
/// ffprobe, embedded cover art extracted to the cache
/// for audio-only files. Local files only for artwork.
fn probe_all(src: &str) -> ProbeResult {
    let out = Command::new("ffprobe")
        .args(["-v", "quiet", "-print_format", "json", "-show_streams", "-show_format", "--"])
        .arg(src).output();
    let mut media = match out {
        Ok(o) => parse_probe(&serde_json::from_slice::<serde_json::Value>(&o.stdout)
            .unwrap_or(serde_json::Value::Null)),
        Err(_) => MediaInfo::default(),
    };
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
    ProbeResult { src: src.to_string(), media }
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

/// The mpv command line (without argv[0]). `--wid` embeds
/// mpv's video into our stage child window; `--osc=no` and
/// `--input-default-bindings=no` keep mpv's own controls
/// out — this window's bar is the only one. `--sid=no`:
/// no subtitle UI in the simple player, so none show.
/// `--vo=gpu,x11` is load-bearing: with the default VO, a
/// machine where the GPU context fails (Xvfb, RDP, no
/// DRI3 — measured 2026-12-26, mpv 0.37) falls back
/// through VOs and the fallback window is a separate
/// top-level window, --wid ignored. `--no-terminal`
/// silences mpv's status line, so position/duration are
/// read over the JSON IPC socket at `ipc_path`.
/// Fullscreen is this window's state, never the backend's.
fn mpv_args(volume: i32, wid: u32, seek: f64, ipc_path: &str, src: &str) -> Vec<String> {
    let mut a = vec![
        "--no-terminal".to_string(),
        format!("--wid={}", wid),
        "--osc=no".to_string(),
        "--input-default-bindings=no".to_string(),
        "--force-window=yes".to_string(),
        "--vo=gpu,x11".to_string(),
        // Hardware decode when the machine has it
        // (auto-safe falls back cleanly), all-core
        // software decode otherwise, generous cache so a
        // slow disk/USB source does not stutter.
        "--hwdec=auto-safe".to_string(),
        "--vd-lavc-threads=0".to_string(),
        "--cache=yes".to_string(),
        "--demuxer-max-bytes=64MiB".to_string(),
        "--demuxer-readahead-secs=20".to_string(),
        "--framedrop=vo".to_string(),
        format!("--input-ipc-server={}", ipc_path),
        format!("--volume={}", volume),
        "--sid=no".to_string(),
    ];
    if seek > 0.5 {
        a.push(format!("--start={:.1}", seek));
    }
    // "--": a source named like an mpv option must stay a
    // source, never become a flag.
    a.push("--".to_string());
    a.push(src.to_string());
    a
}

/// The ffplay command line (without argv[0]). ffplay has
/// no embed option and ignores SDL_WINDOWID (measured
/// 2026-12-24, ffplay 9.1), so it starts at the stage size
/// borderless and its window is adopted into the stage by
/// _NET_WM_PID (see Player::try_embed).
fn ffplay_args(volume: i32, seek: f64, stage_w: i32, stage_h: i32, src: &str) -> Vec<String> {
    let mut a = vec![
        "-autoexit".to_string(), "-loglevel".to_string(), "info".to_string(),
        "-noborder".to_string(),
        "-x".to_string(), stage_w.max(1).to_string(),
        "-y".to_string(), stage_h.max(1).to_string(),
        "-window_title".to_string(), "Player".to_string(),
        "-threads".to_string(), "0".to_string(),
        "-framedrop".to_string(),
    ];
    if seek > 0.5 {
        a.push("-ss".to_string());
        a.push(format!("{:.1}", seek));
    }
    a.push("-volume".to_string());
    a.push(volume.clamp(0, 100).to_string());
    // Accurate seek: ffplay -ss alone lands on the previous
    // keyframe, so trim/atrim discard the keyframe-to-target
    // span and reset timestamps; the status clock is then
    // relative and position() adds pos_base = seek.
    if seek > 0.5 {
        a.push("-vf".to_string());
        a.push(format!("trim=start={:.3},setpts=PTS-STARTPTS", seek));
        a.push("-af".to_string());
        a.push(format!("atrim=start={:.3},asetpts=PTS-STARTPTS", seek));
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
/// typed exactly as mpv expects (pause/mute booleans).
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
/// `rx` (seek/volume/mute/pause — the running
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





fn player_d(m: &markhor_theme::Metrics) -> i32 { (m.font_size - 11.0).max(0.0) as i32 }

/// Simple layout (batch C): slim header with the Open
/// control (windowed only), the stage, a slim status
/// strip (windowed only), and ONE translucent floating
/// control bar over the stage bottom — seek+time row,
/// then play/pause, volume, fullscreen. The bar floats
/// OVER the video in both modes (its own ARGB child),
/// so the stage/video never resize when it hides.
/// Fullscreen drops header+status; the stage is the
/// whole window and the bar auto-hides. Pure; painting,
/// hits, stage windows and scene hashes all read this
/// one geometry.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Layout {
    stage_x: i32, stage_y: i32, stage_w: i32, stage_h: i32,
    bar_x: i32, bar_y: i32, bar_w: i32, bar_h: i32,
    seek_y: i32, transport_y: i32,
    chrome: bool,
}

fn player_layout(w: i32, h: i32, m: &markhor_theme::Metrics,
                 fullscreen: bool) -> Layout {
    let (w, h) = (w.max(0), h.max(0));
    let bh = m.button_height.max(20);
    let chrome = !fullscreen;
    let stage_x = if chrome { 24.min(w) } else { 0 };
    let stage_y = if chrome { 52 + player_d(m) * 2 } else { 0 };
    let stage_w = (w - if chrome { 48 } else { 0 }).max(0);
    // Fullscreen has NO status strip — it stayed painted
    // under the video while the bar auto-hid, so
    // fullscreen never read as fullscreen (owner verdict).
    let status_h = if chrome { 34 } else { 0 };
    let stage_h = (h - stage_y - status_h).max(80);
    // Seek row (10..34) + transport row + bottom padding.
    let bar_h = 34 + bh + 10;
    // Centred pill, QuickTime-width cap, floating over
    // the stage bottom in both modes.
    let bar_w = (stage_w - 32).max(0).min(880);
    let bar_x = (stage_x + (stage_w - bar_w) / 2).clamp(0, w);
    let bar_y = (stage_y + stage_h - bar_h - 12).max(stage_y);
    Layout {
        stage_x, stage_y, stage_w, stage_h,
        bar_x, bar_y, bar_w, bar_h,
        seek_y: bar_y + 10,
        transport_y: bar_y + 34,
        chrome,
    }
}

/// Rect the backend video child window occupies: the
/// whole stage. The translucent bar floats over its
/// bottom strip (bar child window above the video), so
/// reserving a strip would shrink the picture and leave
/// a permanent band.
fn video_rect(l: &Layout) -> (i32, i32, i32, i32) {
    (l.stage_x, l.stage_y, l.stage_w, l.stage_h.max(40))
}

/// Seek track inside the floating bar: elapsed label
/// left (56), remaining/total right (100).
fn seek_track(l: &Layout) -> (i32, i32) {
    (l.bar_x + 68, (l.bar_w - 68 - 112).max(0))
}

/// v0.0.63 seek drag math (mirrors markhor-music v0.0.62): x
/// within the seek track maps to a 0..1 fraction, clamped
/// past either end.
fn seek_frac_at_x(x: i32, px: i32, pw: i32) -> f64 {
    ((x - px) as f64 / pw.max(1) as f64).clamp(0.0, 1.0)
}


/// Empty-state geometry: centred in the stage, capped
/// at player_empty_max_width. Pure; PLAYER_EMPTY logs it
/// (shown=1 only with no source open).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EmptyGeom { cx: i32, cy: i32, w: i32 }

fn player_empty_geom(w: i32, h: i32, m: &markhor_theme::Metrics) -> EmptyGeom {
    // Centred in the stage: the empty state sits where the
    // video will, bounded by the stage width.
    let l = player_layout(w, h, m, false);
    EmptyGeom {
        cx: l.stage_x + l.stage_w / 2,
        cy: l.stage_y + l.stage_h / 2,
        w: m.player_empty_max_width.max(0).min(l.stage_w),
    }
}

/// Width past a fixed inset, clamped at 0.
fn pane_w(pw: i32, inset: i32) -> i32 { (pw - inset).max(0) }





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

/// Floating-bar transport row (batch C minimal):
/// play/pause, mute, volume slider, fullscreen. Spare
/// width goes to the volume slider, which pushes
/// fullscreen to the bar's right edge. Segments shrink
/// proportionally when narrow. Index 2 is the slider.
fn bar_geom(l: &Layout, m: &markhor_theme::Metrics) -> RowGeom {
    let natural = [52, 40, 140, 44];
    let start = (l.bar_x + 12).min(l.bar_x + l.bar_w);
    let right = (l.bar_x + l.bar_w - 12).max(start).min(l.bar_x + l.bar_w);
    let mut ws = markhor_appkit::bounded_button_row_gap(&natural, right - start, 8, m);
    let used: i32 = ws.iter().sum::<i32>() + 8 * (ws.len() as i32 - 1);
    let extra = (right - start) - used;
    if extra > 0 && ws.len() > 2 {
        ws[2] += extra;
    }
    let mut xs = Vec::with_capacity(natural.len());
    let mut x = start;
    for &bw in &ws { xs.push(x.min(right)); x += bw + 8; }
    RowGeom { xs, ws }
}

/// Header: the single Open control, right-aligned on
/// the title line.
fn header_actions_geom(w: i32, m: &markhor_theme::Metrics) -> RowGeom {
    let natural = [96 + player_d(m) * 4];
    let total = markhor_appkit::toolbar_row_total(&natural, m);
    bounded_row(w, (w - 24 - total).max(24), w - 24, &natural,
        markhor_appkit::toolbar_gap(m), m)
}

/// One transport icon button on the dark control bar:

/// Transport button that can be inert: dimmed ink and a
/// disabled hit while no media is loaded.
#[allow(clippy::too_many_arguments)]
fn icon_button_enabled(ctx: &cairo::Context, hits: &mut Hits, x: i32, y: i32, w: i32, h: i32,
               glyph: &str, active: bool, action: &str, enabled: bool,
               state: (bool, bool), _m: &markhor_theme::Metrics) {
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
        "fullscreen" => {
            ctx.set_line_width(2.0);
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                ctx.move_to(cx + sx * 3.0, cy + sy * 8.0);
                ctx.line_to(cx + sx * 8.0, cy + sy * 8.0);
                ctx.line_to(cx + sx * 8.0, cy + sy * 3.0);
            }
            let _ = ctx.stroke();
        }
        _ => {}
    }
    if enabled {
        hits.push(x, y, w, h, action);
    } else {
        hits.push_disabled(x, y, w, h, action);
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
    child: Option<Child>,
    state: Arc<Mutex<(f64, f64)>>,
    paused: bool,
    backend: &'static str,
    volume: i32,
    muted: bool,
    fullscreen: bool,
    /// Stage child window the backend renders into, and
    /// the input-only overlay above it that routes clicks
    /// and wheel to this app (never to the backend).
    video_win: x11rb::protocol::xproto::Window,
    overlay_win: x11rb::protocol::xproto::Window,
    /// ARGB child carrying the floating control bar
    /// above the video child (the parent painting sits
    /// UNDER the video, so a parent-painted bar was
    /// covered by the picture).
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
    media: MediaInfo,
    buffered: Arc<Mutex<f64>>,
    indicator: Option<(String, std::time::Instant)>,
    last_pointer: std::time::Instant,
    bar_was_visible: bool,
    /// XFixes cursor currently hidden (fullscreen idle).
    cursor_hidden: bool,
    probe_rx: Option<std::sync::mpsc::Receiver<ProbeResult>>,
    last_pos_seen: (f64, std::time::Instant),
    stalled: bool,
    status: String,
    menu: markhor_appkit::ContextMenu,
    clip: markhor_appkit::Clipboard,
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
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
            volume: self.volume,
            muted: self.muted,
            fullscreen: self.fullscreen,
        });
    }

    fn layout(&self) -> Layout {
        player_layout(self.w, self.h, &self.theme.metrics, self.fullscreen)
    }

    /// Backend child rect: the stage aspect-fit to the
    /// probed media size, centred. ffplay/SDL keeps the
    /// media aspect by resizing its window; handing it
    /// the full wide-but-short rect made it grow past
    /// the stage over the bar (2026-12-30).
    fn fitted_video_rect(&self) -> (i32, i32, i32, i32) {
        let (vx, vy, vw, vh) = video_rect(&self.layout());
        fit_rect(vx, vy, vw, vh, self.media.width, self.media.height)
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
        // Floating bar child: the translucent bar + seek
        // indicator float OVER the video in both modes,
        // so they live in their own ARGB child above the
        // overlay.
        let l = self.layout();
        let show_bar = self.bar_visible()
            && self.source.is_some()
            && self.panel.is_none();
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
        // the backend window stays unmapped. The open
        // panel is painted in-window, so the embedded
        // backend window must hide while it is up — it
        // covered the panel (proof screenshot).
        if self.child.is_some() && self.media.has_video
            && self.panel.is_none() {
            let _ = self.conn.map_window(self.video_win);
            let _ = self.conn.map_window(self.overlay_win);
            let _ = self.conn.configure_window(self.overlay_win,
                &ConfigureWindowAux::new().stack_mode(x11rb::protocol::xproto::StackMode::ABOVE));
        } else {
            let _ = self.conn.unmap_window(self.overlay_win);
            let _ = self.conn.unmap_window(self.video_win);
        }
        // Bar above overlay: bar clicks must land on the
        // bar, not fall through to stage play/pause.
        if show_bar {
            let _ = self.conn.configure_window(self.bar_win,
                &ConfigureWindowAux::new().stack_mode(x11rb::protocol::xproto::StackMode::ABOVE));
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
        // Windowed the bar is always there; fullscreen
        // auto-hides it after 3 s without pointer
        // movement. Any pointer motion/click refreshes
        // last_pointer (overlay selects POINTER_MOTION
        // too — motion over the video itself counts).
        // Nothing loaded: no bar at all — a row of
        // disabled-grey controls over the empty state
        // reads broken.
        if self.source.is_none() {
            return false;
        }
        self.layout().chrome
            || self.child.is_none() || self.paused || self.seek_drag.is_some()
            || self.stalled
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



    /// Poll the probe worker channel. Called every loop
    /// tick; never blocks.
    fn poll_workers(&mut self) {
        if let Some(rx) = &self.probe_rx {
            if let Ok(r) = rx.try_recv() {
                self.probe_rx = None;
                if self.source.as_deref() == Some(r.src.as_str()) {
                    self.media = r.media;
                    println!("PLAYER_PROBE src={} has_video={} size={}x{} vcodec={} acodec={} artwork={}",
                        r.src, self.media.has_video, self.media.width, self.media.height,
                        self.media.video_codec, self.media.audio_codec,
                        self.media.artwork.is_some());
                    self.sync_stage_windows();
                    self.draw();
                }
            }
        }
    }




    /// Open one source and (usually) play it from the
    /// start. Every entry path — top Open panel, drag-
    /// drop, argv — funnels here; file:// and ~/ are
    /// normalised so the missing-file check, ffprobe and
    /// both backends see one form.
    fn open_source(&mut self, src: &str, autoplay: bool) {
        let normalized = normalize_source(src);
        let src = normalized.as_str();
        self.source = Some(src.to_string());
        // Streams/tags/artwork probe on a worker thread:
        // opening never waits on ffprobe.
        self.media = MediaInfo::default();
        self.stalled = false;
        {
            let (tx, rx) = std::sync::mpsc::channel();
            self.probe_rx = Some(rx);
            let src2 = src.to_string();
            std::thread::spawn(move || {
                let _ = tx.send(probe_all(&src2));
            });
        }
        *self.state.lock().unwrap() = (0.0, 0.0);
        *self.buffered.lock().unwrap() = 0.0;
        self.pos_base = 0.0;
        println!("PLAYER_OPEN src={} backend={}", src, self.backend);
        if autoplay {
            self.play(0.0);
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
            let mut c = Command::new("mpv");
            c.args(mpv_args(vol, self.video_win, seek, &path.to_string_lossy(), &src));
            ipc_path = Some(path);
            c
        } else {
            let mut c = Command::new("ffplay");
            let (_, _, vw, vh) = self.fitted_video_rect();
            c.args(ffplay_args(vol, seek, vw, vh, &src));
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
            self.status = format!("Playing via {} — Space pause, F fullscreen, M mute", self.backend);
            println!("PLAYER_PLAY src={} backend={} pid={} volume={} muted={} fullscreen={} stage={}x{} fitted={}x{} media={}x{} wid={:#x}", src, self.backend, pid, self.volume, self.muted, self.fullscreen, video_rect(&l).2, video_rect(&l).3, self.fitted_video_rect().2, self.fitted_video_rect().3, self.media.width, self.media.height, self.video_win);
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





    /// Retained-scene draw. Nodes: backdrop / header
    /// (title + Open) / stage (backdrop, empty state or
    /// artwork, floating bar) / status. The video itself
    /// is a child window above the stage backdrop; the
    /// parent never paints frames. Playback progress
    /// repaints the stage node only; an unchanged frame
    /// paints/presents 0. The translucent bar is then
    /// repainted into its ARGB child so it composites
    /// over the video.
    fn draw(&mut self) {
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let gen = self.theme.generation;
        let base = |id: u64, b: Bounds, extra: &dyn Fn(&mut VersionBuilder)| -> NodeSpec {
            let mut v = VersionBuilder::new();
            v.u64(gen).str(&t.mode).u64(id);
            extra(&mut v);
            NodeSpec::new(id, b, v.finish())
        };
        let l = self.layout();
        let header_h = if l.chrome { l.stage_y } else { 0 };
        let status_h = if l.chrome { 34 } else { 0 };
        let mut specs: Vec<NodeSpec> = Vec::new();
        specs.push(base(1, Bounds::new(0, 0, w, h), &|_| {}));
        {
            let b = Bounds::new(0, 0, w, header_h.min(h));
            let ctl = self.ctl_fp(b);
            let head = (self.source.clone().unwrap_or_default(),
                self.media.title.clone(), self.fullscreen);
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&head.0).str(&head.1).bool(head.2);
            }));
        }
        {
            let b = Bounds::new(0, header_h, w,
                (h - status_h - header_h).max(0));
            let ctl = self.ctl_fp(b);
            let (pos, dur) = self.position();
            // While seek-dragging the bar + clock preview
            // the drag target.
            let shown_pos = match self.seek_drag {
                Some(f) if dur > 0.0 => f * dur,
                _ => pos,
            };
            let frac = if dur > 0.0 { (shown_pos / dur).clamp(0.0, 1.0) } else { 0.0 };
            let buffered = if self.backend == "ffplay"
                && self.source.as_deref().map(|x| !x.contains("://")).unwrap_or(false) {
                dur // local file: fully available
            } else { *self.buffered.lock().unwrap() };
            let stage = format!(
                "src={} backend={} pos={} dur={} px={} playing={} fs={} vol={} seekdrag={} muted={} stage_h={} child={} paused={} buf={:.3} bar={} ind={} stall={} video={} art={:?} title={} artist={}",
                self.source.clone().unwrap_or_default(), self.backend,
                fmt_t(shown_pos), fmt_t(dur),
                (seek_track(&l).1 as f64 * frac) as i32,
                self.child.is_some() && !self.paused, self.fullscreen,
                self.vol_drag.unwrap_or(self.volume),
                self.seek_drag.map(|f| (f * 1000.0) as i32).unwrap_or(-1),
                self.muted, l.stage_h, self.child.is_some(), self.paused,
                buffered_frac(pos, buffered, dur), self.bar_visible(),
                self.indicator.as_ref().map(|(t, _)| t.as_str()).unwrap_or(""),
                self.stalled, self.media.has_video,
                self.media.artwork.as_ref().map(|p| p.to_string_lossy().to_string()),
                self.media.title, self.media.artist);
            specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&stage);
            }));
        }
        {
            let b = Bounds::new(0, (h - status_h).max(0), w, status_h.min(h));
            let ctl = self.ctl_fp(b);
            let status = format!("{}|{}|{}|{}x{}|{}|{}|{}|{}",
                self.status, self.fullscreen, self.backend,
                self.media.width, self.media.height,
                self.media.video_codec, self.media.audio_codec,
                self.volume, self.muted);
            specs.push(base(5, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&status);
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
        // Present via changed-block diff: adjacent node
        // damage would otherwise merge into one bounding
        // present.
        scene.frame_present_changed_begin();
        let mut stats = scene.frame_to_surface(w, h, &specs, &mut |id, ctx, _nw, _nh| {
            self.paint_node(id, ctx, bounds[&id], &m, &t);
        });
        scene.frame_present_changed_finish(&self.conn, self.win, w, h, m.repaint_block_px, &mut stats);
        self.scene = scene;
        // Floating bar: repaint the bar child (bar +
        // indicator only, transparent elsewhere) so it
        // composites over the video in both modes.
        if self.bar_visible() && self.source.is_some()
            && self.panel.is_none() {
            let (bx, by, bw, bh) = self.bar_window_rect();
            if bw > 0 && bh > 0 {
                let mut surf = markhor_render::new_surface(bw, bh);
                {
                    let ctx = cairo::Context::new(&surf).unwrap();
                    let mut fo = cairo::FontOptions::new().unwrap();
                    fo.set_antialias(cairo::Antialias::Gray);
                    ctx.set_font_options(&fo);
                    ctx.translate(-bx as f64, -by as f64);
                    // Bar paint rebuilds hits without the
                    // header/status; keep the full hit list
                    // from the parent paint (Open must stay
                    // clickable windowed).
                    let saved_hits = std::mem::take(&mut self.hits);
                    self.painting_bar = true;
                    self.draw_body(ctx, m.clone(), t.clone());
                    self.painting_bar = false;
                    self.hits = saved_hits;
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
            // Bar child surface: transparent outside the
            // pill/indicator so the video shows through
            // the translucent bar. Parent: black in
            // fullscreen, theme background windowed.
            if self.painting_bar {
                ctx.set_operator(cairo::Operator::Clear);
                let _ = ctx.paint();
                ctx.set_operator(cairo::Operator::Over);
            } else {
                if self.fullscreen {
                    ctx.set_source_rgb(0.0, 0.0, 0.0);
                } else {
                    markhor_render::set(&ctx, t.colors.c(&t.colors.background));
                }
                ctx.rectangle(0.0, 0.0, w as f64, h as f64);
                let _ = ctx.fill();
            }
            let eg = player_empty_geom(w, h, &m);
            let bg = bar_geom(&l, &m);
            let empty_log = format!(
                "shown={} cx={} cy={} w={} win_w={} bar={},{},{}x{} stage={},{},{}x{} fullscreen={}",
                if self.source.is_none() && l.chrome { 1 } else { 0 },
                eg.cx, eg.cy, eg.w, w,
                l.bar_x, l.bar_y, l.bar_w, l.bar_h,
                l.stage_x, l.stage_y, l.stage_w, l.stage_h, self.fullscreen);
            if self.empty_log != empty_log {
                println!("PLAYER_EMPTY {}", empty_log);
                self.empty_log = empty_log;
            }
            if l.chrome && !self.painting_bar {
                // Header: media title left, the single
                // Open control right. Nothing else.
                let name = if !self.media.title.is_empty() {
                    self.media.title.clone()
                } else {
                    self.source.as_deref().map(|src| src.rsplit('/').next().unwrap_or(src).to_string())
                        .unwrap_or_default()
                };
                let hag = header_actions_geom(w, &m);
                markhor_render::draw_text_box(&ctx, 24.0, 18.0,
                    pane_w(hag.xs[0], 24 + 12) as f64, &m.font_family, m.heading_font_size,
                    markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &name, false);
                markhor_appkit::button_state(&ctx, &mut self.hits, hag.xs[0], 12, hag.ws[0], "Open\u{2026}", false, "open:file", markhor_appkit::ControlState { hovered: st("open:file", &self.tracker, &hovered_action).0, pressed: st("open:file", &self.tracker, &hovered_action).1, ..Default::default() }, &m, &t);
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
                // Clean empty state: plain window surface,
                // no grey box/border (batch C).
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
                    // One icon, one calm heading, one muted
                    // hint. Open lives at the top; no
                    // buttons or boxes in the stage.
                    let cy = l.stage_y as f64 + l.stage_h as f64 / 2.0 - 56.0;
                    markhor_appkit::empty_state_w(&ctx, &mut self.icons,
                        "multimedia-video-player",
                        "No video open",
                        "Use Open above, or drop a video file here.",
                        eg.cx as f64, cy, eg.w as f64, &m, &t);
                } else if self.source.is_some() && l.chrome {
                    // Ready/stopped state: the loaded title
                    // is the content, one quiet Play pill.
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
                    let hint = "Ready to play".to_string();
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
                    markhor_theme::Rgba(0.10, 0.10, 0.12, 0.82));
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
                    let frac = match self.seek_drag {
                        Some(f) => f,
                        None => (pos / dur).clamp(0.0, 1.0),
                    };
                    markhor_render::fill_rounded(&ctx, bx as f64, by as f64,
                        bw as f64 * frac, 6.0, 3.0, t.colors.c(&t.colors.accent));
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
                // Transport row (batch C minimal):
                // play/pause, mute, volume, fullscreen.
                let ty = l.transport_y;
                let bh = m.button_height.max(20);
                let shown_vol = self.vol_drag.unwrap_or(self.volume);
                let playing = self.child.is_some() && !self.paused;
                let loaded = self.source.is_some();
                icon_button_enabled(&ctx, &mut self.hits, bg.xs[0], ty, bg.ws[0], bh, if playing { "pause" } else { "play" }, loaded, "playpause", loaded, st("playpause", &self.tracker, &hovered_action), &m);
                icon_button_enabled(&ctx, &mut self.hits, bg.xs[1], ty, bg.ws[1], bh, if self.muted { "mute" } else { "speaker" }, self.muted, "mute", loaded, st("mute", &self.tracker, &hovered_action), &m);
                markhor_appkit::volume_slider_w(&ctx, &mut self.hits, bg.xs[2], ty, shown_vol, bg.ws[2], &m, &t);
                icon_button_enabled(&ctx, &mut self.hits, bg.xs[3], ty, bg.ws[3], bh, "fullscreen", self.fullscreen, "fullscreen", loaded, st("fullscreen", &self.tracker, &hovered_action), &m);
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
            // Status strip (windowed only): status left,
            // backend/media/volume facts right. Fullscreen
            // paints none of it — controls auto-hide means
            // ALL of them.
            let status_h = 34;
            let status_top = h - status_h;
            if l.chrome && !self.painting_bar {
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
            facts.push(if self.muted { "Muted".into() }
                else { format!("Vol {}%", self.volume) });
            let facts_text = facts.join("  \u{b7}  ");
            let facts_w = markhor_render::text_size(&ctx, &m.font_family,
                m.small_font_size, markhor_render::Weight::Normal, &facts_text).0;
            let facts_x = (w as f64 - 24.0 - facts_w).max(24.0);
            if l.chrome && !self.painting_bar {
                markhor_render::draw_text_box(&ctx, 24.0, status_y as f64,
                    (facts_x - 36.0).max(0.0), &m.font_family, m.small_font_size,
                    markhor_render::Weight::Normal, status_color, &self.status, false);
                if facts_x > 60.0 {
                    markhor_render::draw_text_box(&ctx, facts_x, status_y as f64,
                        facts_w, &m.font_family, m.small_font_size,
                        markhor_render::Weight::Normal, status_color, &facts_text, false);
                }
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

    /// Open the shared appkit file panel (single file:
    /// choosing one plays it immediately).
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
        spec.multiple = false;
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
                self.panel = None;
                let src = first.to_string_lossy().to_string();
                println!("PLAYER_PANEL_CHOSEN src={}", src);
                self.open_source(&src, true);
                self.draw();
            }
        }
    }

    /// Expand files/folders to sorted media paths
    /// (folders shallow), shared by drop + folder argv.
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

    /// Files dropped on Player: the first media file
    /// plays (folders contribute their media files,
    /// shallow). Non-media drops are refused in status,
    /// never silently swallowed.
    fn drop_paths(&mut self, paths: Vec<std::path::PathBuf>) {
        let media = Self::expand_media_paths(&paths);
        println!("PLAYER_XDND_DROPPED paths={} media={}", paths.len(), media.len());
        if media.is_empty() {
            self.status = "That drop had no media files".into();
            self.draw();
            return;
        }
        self.open_source(&media[0].clone(), true);
        self.draw();
    }

    fn copy_source(&mut self) {
        if let Some(src) = self.source.clone() {
            self.clip.set_text(&self.conn, &src);
            println!("PLAYER_COPY kind=source value={}", src);
            self.status = "Source copied".into();
        }
    }

    /// The whole action surface of the simple player:
    /// Open, play/pause, restart, fullscreen, mute,
    /// seek/volume steps. (Seek/volume slider drags are
    /// handled with coordinates in the event loop.)
    fn act(&mut self, action: &str) {
        match action {
            "about" => {
                markhor_core::apps::launch(&["markhor-settings".into(),
                    "--about-app".into(), "markhor-player".into()]);
                return;
            }
            "open:file" => { self.open_file_panel(); return; }
            "playpause" => {
                if self.child.is_some() {
                    self.toggle_pause();
                } else if self.source.is_some() {
                    self.play(0.0);
                }
            }
            "restart" => self.play(0.0),
            "fullscreen" => {
                let on = !self.fullscreen;
                self.set_fullscreen(on);
            }
            "mute" => self.toggle_mute(),
            "seek:fwd" => self.seek_by(10.0),
            "seek:back" => self.seek_by(-10.0),
            "vol:+" => self.set_volume(self.volume + 10),
            "vol:-" => self.set_volume(self.volume - 10),
            "edit:copy" => self.copy_source(),
            "seek" | "volume" => {}
            _ => {}
        }
        self.draw();
    }

    fn open_player_menu(&mut self, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        let mut items = vec![MenuItem::new("Open\u{2026}", "ctx:open")];
        if self.source.is_some() {
            items.push(MenuItem::separator());
            items.push(MenuItem::new(
                markhor_appkit::play_pause_label(true, self.paused), "ctx:playpause"));
            items.push(MenuItem::new("Restart", "ctx:restart"));
            items.push(MenuItem::new("Seek Forward 10s", "ctx:seek:fwd"));
            items.push(MenuItem::new("Seek Back 10s", "ctx:seek:back"));
            items.push(MenuItem::separator());
            items.push(MenuItem::new(
                if self.muted { "Unmute" } else { "Mute" }, "ctx:mute"));
            items.push(MenuItem::new("Fullscreen", "ctx:fullscreen"));
            items.push(MenuItem::separator());
            items.push(MenuItem::new("Copy Source", "ctx:copy-path"));
        }
        self.menu.open(&self.conn, x, y, items);
        println!("PLAYER_MENU source={}", self.source.clone().unwrap_or_default());
    }

    fn player_menu_action(&mut self, action: &str) {
        match action {
            "ctx:open" => self.open_file_panel(),
            "ctx:copy-path" => { self.copy_source(); self.draw(); }
            _ => {
                if let Some(a) = action.strip_prefix("ctx:") {
                    self.act(a);
                }
            }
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
        // Tab traversal across appkit controls.
        if let Some(fk) = self.tracker.focus_key(&self.hits, detail, state) {
            match fk {
                markhor_appkit::FocusKey::Moved(a, _kind) => {
                    println!("FOCUS app=player action={}", a);
                    self.draw();
                }
                markhor_appkit::FocusKey::Activate(a) => {
                    println!("CONTROL_ACTIVATE app=player action={}", a);
                    self.act(&a);
                }
            }
            return;
        }
        let cmd = state & 64 != 0 && state & 4 != 0; // Cmd = Super+Ctrl
        let Some(key) = markhor_appkit::decode_key(detail, state) else { return };
        if cmd {
            if let markhor_appkit::Key::Char(c) = key {
                match c.to_ascii_lowercase() {
                    'o' => self.open_file_panel(),
                    'c' => { self.copy_source(); self.draw(); }
                    'q' => { self.stop_child(); std::process::exit(0); }
                    _ => {}
                }
            }
            return;
        }
        // Space/K play-pause, arrows seek 5s (Shift 30s),
        // J/L seek 10s, M mute, F fullscreen, Esc leaves
        // fullscreen, Up/Down volume.
        let step = if state & 1 != 0 { 30.0 } else { 5.0 };
        match key {
            markhor_appkit::Key::Char(' ') | markhor_appkit::Key::Char('k') => self.act("playpause"),
            markhor_appkit::Key::Char('f') => self.act("fullscreen"),
            markhor_appkit::Key::Char('m') => self.act("mute"),
            markhor_appkit::Key::Char('j') => self.seek_by(-10.0),
            markhor_appkit::Key::Char('l') => self.seek_by(10.0),
            markhor_appkit::Key::Right => self.seek_by(step),
            markhor_appkit::Key::Left => self.seek_by(-step),
            markhor_appkit::Key::Up => self.act("vol:+"),
            markhor_appkit::Key::Down => self.act("vol:-"),
            markhor_appkit::Key::Escape if self.fullscreen => self.set_fullscreen(false),
            _ => {}
        }
    }
}

fn fmt_t(s: f64) -> String { markhor_appkit::fmt_duration(s) } // R254

/// Headless preference probes (proof/scripts): backend,
/// volume, fullscreen. Anything else is a media source
/// for the window (argv file plays immediately).
fn cli(args: &[String]) -> bool {
    let mut st = load_store();
    match args.get(1).map(|a| a.as_str()) {
        Some("--backend") => {
            println!("PLAYER_BACKEND {}", backend_name());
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
    // A folder argument opens its first media file
    // (sorted), like a drop.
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
    let stage0 = player_layout(w, h, &theme.metrics, false);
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
    // Floating-bar child: ARGB so the translucent pill's
    // rounded corners + shadow composite over the video;
    // shaped to the pill comp-off. Unmapped until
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
        child: None,
        state: Arc::new(Mutex::new((0.0, 0.0))),
        paused: false,
        backend,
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
        media: MediaInfo::default(),
        buffered: Arc::new(Mutex::new(0.0)),
        indicator: None,
        last_pointer: std::time::Instant::now(),
        bar_was_visible: true,
        cursor_hidden: false,
        probe_rx: None,
        last_pos_seen: (0.0, std::time::Instant::now()),
        stalled: false,
        status: String::new(),
        menu,
        clip,
        scene: markhor_render::scene::Scene::new(),
        hits_painted: false,
        pos_base: 0.0,
        seek_drag: None,
        vol_drag: None,
        last_draw_s: 0,
        empty_log: String::new(),
        panel: None,
        drop_target,
    };
    if let Some(src) = &src_arg {
        app.open_source(src, false);
    } else if let Some(first) = folder_media.first() {
        println!("PLAYER_FOLDER_OPEN count={} first={}", folder_media.len(), first);
        app.open_source(&first.clone(), false);
    }
    // Plain launch: clean empty state (no restore of a
    // previous title — batch C simple player).
    app.draw();
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![
            ("Open\u{2026}".into(), "open:file".into()),
        ]),
        ("Edit".into(), vec![
            ("Copy Source".into(), "edit:copy".into()),
        ]),
        ("View".into(), vec![
            ("Fullscreen".into(), "fullscreen".into()),
        ]),
        ("Playback".into(), vec![
            ("Play/Pause".into(), "playpause".into()),
            ("Restart".into(), "restart".into()),
            ("-".into(), "-".into()),
            ("Seek Forward 10s".into(), "seek:fwd".into()),
            ("Seek Back 10s".into(), "seek:back".into()),
            ("Volume Up".into(), "vol:+".into()),
            ("Volume Down".into(), "vol:-".into()),
            ("Mute".into(), "mute".into()),
        ]),
        ("Help".into(), vec![("About Player".into(), "about".into())]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("PLAYER_READY backend={}", backend);
    markhor_core::log("markhor-player", "PLAYER_READY");
    // An explicitly opened file/folder plays at once.
    if app.source.is_some()
        && std::env::var("MARKHOR_PLAYER_NO_AUTOPLAY").is_err() {
        app.play(0.0);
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
                    // A backend that could not decode the
                    // source is a failure, never "Finished".
                    app.status = "Playback failed \u{2014} the file or stream could not be decoded".into();
                    println!("PLAYER_PLAYBACK_FAILED status={} pos={:.1} dur={:.1}", status, pos, dur);
                } else {
                    app.status = "Finished".into();
                }
                app.draw();
            }
        }
        // Refresh progress 2x/s while playing: the seek
        // bar advances; an unchanged frame still
        // paints/presents 0 via the scene hashes.
        {
            let now_s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64 / 500).unwrap_or(0);
            if now_s != app.last_draw_s {
                app.last_draw_s = now_s;
                // Stall watchdog: position frozen >3 s
                // while playing degrades to a status; the
                // window stays responsive, Restart live.
                if app.child.is_some() {
                    let (pos, _) = app.position();
                    if (pos - app.last_pos_seen.0).abs() > 0.05 {
                        app.last_pos_seen = (pos, std::time::Instant::now());
                        app.stalled = false;
                    } else if is_stalled(true, app.paused,
                        app.last_pos_seen.1.elapsed().as_secs_f64()) && !app.stalled {
                        app.stalled = true;
                        app.status = "Backend stalled \u{2014} controls are live; Restart from the menu".into();
                        println!("PLAYER_STALL backend={} position={:.1}", app.backend, pos);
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
                if app.child.is_some()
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
                if app.vol_drag.is_some() {
                    // Live drag previews (no commit).
                    let v = { let g = bar_geom(&app.layout(), &app.theme.metrics); markhor_appkit::volume_at_x(mx, g.xs[2], g.ws[2]) };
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
                // Commit a drag exactly once.
                if e.detail == 1 && app.vol_drag.take().is_some() {
                    let v = { let g = bar_geom(&app.layout(), &app.theme.metrics); markhor_appkit::volume_at_x(e.event_x as i32, g.xs[2], g.ws[2]) };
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
                            app.act("fullscreen");
                        } else {
                            println!("PLAYER_STAGE_CLICK");
                            app.act("playpause");
                        }
                    }
                    3 => app.open_player_menu(e.root_x as i32, e.root_y as i32),
                    4 => app.act("vol:+"),
                    5 => app.act("vol:-"),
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
                if e.detail == 4 {
                    app.act("vol:+");
                } else if e.detail == 5 {
                    app.act("vol:-");
                } else if e.detail == 3 {
                    app.open_player_menu(e.root_x as i32, e.root_y as i32);
                } else if e.detail == 1 {
                    if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                        let x = e.event_x as i32;
                        if action == "volume" {
                            let v = { let g = bar_geom(&app.layout(), &app.theme.metrics); markhor_appkit::volume_at_x(x, g.xs[2], g.ws[2]) };
                            app.vol_drag = Some(v);
                            println!("PLAYER_VOLUME_DRAG volume={}", v);
                            app.draw();
                        } else if action == "seek" {
                            // Press starts a drag (a plain
                            // click is a zero-length drag
                            // and seeks on release).
                            if app.source.is_some()
                                && app.position().1 > 0.0 {
                                let frac = app.seek_frac(x);
                                app.seek_drag = Some(frac);
                                println!("PLAYER_SEEK_DRAG frac={:.3}", frac);
                                app.draw();
                            }
                        } else {
                            app.act(&action);
                        }
                    } else {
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
    fn backend_args_dashdash_before_source() {
        let m = mpv_args(80, 42, 0.0, "/tmp/s.sock", "--script=/tmp/evil.lua");
        assert_eq!(m[m.len() - 2], "--");
        assert_eq!(m[m.len() - 1], "--script=/tmp/evil.lua");
        let f = ffplay_args(80, 0.0, 640, 360, "-volume");
        assert_eq!(f[f.len() - 2], "--");
        assert_eq!(f[f.len() - 1], "-volume");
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
    fn mpv_args_embed_ipc_no_subs() {
        let a = mpv_args(60, 0x1234, 4.0, "/run/x.sock", "/v.mkv");
        assert!(a.contains(&"--input-ipc-server=/run/x.sock".to_string()));
        assert!(a.contains(&"--no-terminal".to_string()));
        assert!(a.contains(&"--start=4.0".to_string()));
        assert!(a.contains(&"--wid=4660".to_string()), "{a:?}");
        assert!(a.contains(&"--osc=no".to_string()), "{a:?}");
        assert!(a.contains(&"--input-default-bindings=no".to_string()), "{a:?}");
        // Explicit VO fallback list: default-VO fallback
        // loses --wid embedding (measured mpv 0.37/Xvfb).
        assert!(a.contains(&"--vo=gpu,x11".to_string()), "{a:?}");
        assert!(a.contains(&"--hwdec=auto-safe".to_string()), "{a:?}");
        // Simple player: no subtitle UI, none shown.
        assert!(a.contains(&"--sid=no".to_string()), "{a:?}");
        assert!(!a.iter().any(|x| x.contains("fullscreen")), "{a:?}");
        assert_eq!(a.last().map(String::as_str), Some("/v.mkv"));
        let a = mpv_args(80, 0x1234, 0.0, "/run/x.sock", "/v.mkv");
        assert!(!a.iter().any(|x| x.starts_with("--start")), "{a:?}");
    }

    #[test]
    fn ffplay_args_stage_sized_no_fullscreen() {
        let a = ffplay_args(80, 0.0, 892, 654, "/v.mp4");
        assert!(a.windows(2).any(|w| w == ["-x", "892"]), "{a:?}");
        assert!(a.windows(2).any(|w| w == ["-y", "654"]), "{a:?}");
        assert!(a.contains(&"-noborder".to_string()), "{a:?}");
        assert!(a.windows(2).any(|w| w == ["-threads", "0"]), "{a:?}");
        assert!(a.contains(&"-framedrop".to_string()), "{a:?}");
        assert!(!a.contains(&"-fs".to_string()), "{a:?}");
        assert!(!a.iter().any(|x| x.contains("trim=")), "{a:?}");
        assert_eq!(a.last().map(String::as_str), Some("/v.mp4"));
        // Accurate seek: trim/atrim to the target.
        let a = ffplay_args(0, 12.0, 892, 654, "/v.mp4");
        assert!(a.windows(2).any(|w| w == ["-ss", "12.0"]), "{a:?}");
        assert!(a.windows(2).any(|w| w == ["-volume", "0"]), "{a:?}");
        let vf = a.windows(2).find(|w| w[0] == "-vf").map(|w| w[1].clone()).unwrap();
        assert!(vf.contains("trim=start=12.000"), "{vf}");
        let af = a.windows(2).find(|w| w[0] == "-af").map(|w| w[1].clone()).unwrap();
        assert!(af.contains("atrim=start=12.000"), "{af}");
    }

    #[test]
    fn mute_and_seek_by_math() {
        assert_eq!(effective_volume(80, false), 80);
        assert_eq!(effective_volume(80, true), 0);
        assert_eq!(effective_volume(140, false), 100);
        assert_eq!(seek_target(10.0, 5.0, 120.0), 15.0);
        assert_eq!(seek_target(10.0, -30.0, 120.0), 0.0);
        assert_eq!(seek_target(118.0, 30.0, 120.0), 119.5);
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
        assert_eq!(normalize_source("file:///tmp/%D8%A7.mp4"), "/tmp/\u{627}.mp4");
        assert_eq!(percent_decode("/tmp/100%.mp4"), "/tmp/100%.mp4");
    }

    #[test]
    fn simple_layout_header_stage_floating_bar() {
        let m = markhor_theme::Metrics::default();
        // Default window: header, stage filling down to
        // the status strip (no lists), centred bar pill
        // floating over the stage bottom.
        let l = player_layout(940, 740, &m, false);
        assert_eq!((l.stage_x, l.stage_y, l.stage_w), (24, 52, 892));
        assert_eq!(l.stage_y + l.stage_h, 740 - 34);
        assert!(l.chrome);
        assert_eq!(video_rect(&l), (l.stage_x, l.stage_y, l.stage_w, l.stage_h));
        assert!(l.bar_w <= 880);
        assert_eq!(l.bar_x + l.bar_w / 2, l.stage_x + l.stage_w / 2);
        assert!(l.bar_y + l.bar_h <= l.stage_y + l.stage_h - 12 + 1, "{l:?}");
        assert!(l.seek_y > l.bar_y && l.transport_y > l.seek_y);
        assert!(l.transport_y + m.button_height <= l.bar_y + l.bar_h);
        // Bar segments: play, mute, volume slider,
        // fullscreen at the right edge.
        let bg = bar_geom(&l, &m);
        assert_eq!(bg.xs.len(), 4);
        assert!(bg.ws[2] > 140, "spare width to volume slider {bg:?}");
        assert_eq!(bg.xs[3] + bg.ws[3], l.bar_x + l.bar_w - 12);
        // Header: single Open at the right edge.
        let hag = header_actions_geom(940, &m);
        assert_eq!(hag.xs.len(), 1);
        assert_eq!(hag.xs[0] + hag.ws[0], 916);
        // Fullscreen: no chrome, stage is the WHOLE
        // window, bar a centred pill over it.
        let f = player_layout(1280, 720, &m, true);
        assert_eq!((f.stage_x, f.stage_y, f.stage_w, f.stage_h), (0, 0, 1280, 720));
        assert!(!f.chrome);
        assert_eq!(video_rect(&f), (0, 0, 1280, 720));
        assert!(f.bar_y + f.bar_h <= 720, "{f:?}");
        assert!(f.bar_w <= 880 && f.bar_x > 0, "{f:?}");
        assert_eq!(f.bar_x + f.bar_w / 2, 640);
        // Sweep: bar inside stage, segments inside bar.
        for w in (480..=1600).step_by(40) {
            for h in (420..=1000).step_by(40) {
                for fs in [false, true] {
                    let l = player_layout(w, h, &m, fs);
                    assert!(l.stage_x >= 0 && l.stage_x + l.stage_w <= w, "{w}x{h} {l:?}");
                    assert!(l.bar_x >= l.stage_x
                        && l.bar_x + l.bar_w <= l.stage_x + l.stage_w, "{w}x{h} {l:?}");
                    assert!(l.seek_y >= l.bar_y && l.transport_y > l.seek_y, "{w}x{h} {l:?}");
                    let bg = bar_geom(&l, &m);
                    assert!(bg.ws.iter().all(|&x| x >= 0));
                    assert!(bg.xs[3] + bg.ws[3] <= l.bar_x + l.bar_w, "{w}x{h} {bg:?}");
                }
            }
        }
        // Seek track leaves room for elapsed + remaining.
        let (bx, bw) = seek_track(&l);
        assert_eq!(bx, l.bar_x + 68);
        assert_eq!(bx + bw + 112, l.bar_x + l.bar_w);
    }

    #[test]
    fn probe_parse_media_facts() {
        let v = serde_json::json!({
            "streams": [
                {"index": 0, "codec_type": "video", "codec_name": "h264",
                 "width": 1280, "height": 720},
                {"index": 1, "codec_type": "audio", "codec_name": "aac", "channels": 2},
                {"index": 2, "codec_type": "subtitle", "codec_name": "subrip"},
            ],
            "format": {"duration": "120.5", "tags": {"title": "Film", "artist": "A"}}
        });
        let media = parse_probe(&v);
        assert!(media.has_video);
        assert_eq!((media.width, media.height), (1280, 720));
        assert_eq!(media.video_codec, "h264");
        assert_eq!(media.audio_codec, "aac");
        assert_eq!((media.title.as_str(), media.duration), ("Film", 120.5));
        // Attached cover art is not video (audio-only view).
        let v = serde_json::json!({"streams": [
            {"index": 0, "codec_type": "audio", "codec_name": "mp3", "channels": 2},
            {"index": 1, "codec_type": "video", "codec_name": "mjpeg",
             "disposition": {"attached_pic": 1}},
        ], "format": {"tags": {"title": "Song", "artist": "Singer", "album": "LP"}}});
        let media = parse_probe(&v);
        assert!(!media.has_video);
        assert_eq!(media.album, "LP");
    }

    #[test]
    fn buffered_and_stall_rules() {
        assert_eq!(buffered_frac(30.0, 90.0, 120.0), 0.75);
        assert_eq!(buffered_frac(60.0, 30.0, 120.0), 0.5);
        assert_eq!(buffered_frac(0.0, 0.0, 0.0), 0.0);
        assert!(is_stalled(true, false, 3.5));
        assert!(!is_stalled(true, true, 30.0));
        assert!(!is_stalled(false, false, 30.0));
        assert!(!is_stalled(true, false, 1.0));
    }

    #[test]
    fn ipc_replies_parse_and_events_are_skipped() {
        assert_eq!(parse_ipc_response(r#"{"error":"success","data":1.468135,"request_id":1}"#), Some((1, 1.468135)));
        assert_eq!(parse_ipc_response(r#"{"data":12.0,"error":"success","request_id":2}"#), Some((2, 12.0)));
        assert_eq!(parse_ipc_response(r#"{"event":"playback-restart"}"#), None);
        assert_eq!(parse_ipc_response(r#"{"error":"property unavailable","request_id":1}"#), None);
        assert_eq!(parse_ipc_response("not json"), None);
        assert_eq!(ipc_request("time-pos", 1), "{\"command\":[\"get_property\",\"time-pos\"],\"request_id\":1}\n");
    }

    #[test]
    fn mpv_live_commands_wire_shape() {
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
        assert_eq!(mpv_seek_command(-3.0)[1], 0.0);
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
        parse_ffplay_status("frame=  100 fps= 25", &mut st);
        assert_eq!(st.0, 3.42);
    }

    #[test]
    fn player_empty_state_window_bounded() {
        let m = markhor_theme::Metrics::default();
        let eg = player_empty_geom(940, 740, &m);
        assert_eq!(eg.cx, 470);
        assert_eq!(eg.w, 600);
        let l = player_layout(940, 740, &m, false);
        assert!(eg.cy > l.stage_y && eg.cy < l.stage_y + l.stage_h, "{eg:?} {l:?}");
        // Large text: stage moves down, empty state stays inside.
        let mut big = m.clone();
        big.font_size = 17.0;
        let l = player_layout(940, 740, &big, false);
        let eg = player_empty_geom(940, 740, &big);
        assert!(eg.cy > l.stage_y && eg.cy < l.stage_y + l.stage_h, "{eg:?} {l:?}");
        // Narrow: bounded by the stage; sweep never leaves window.
        let eg = player_empty_geom(480, 580, &m);
        assert_eq!((eg.cx, eg.w), (240, 432));
        for w in (0..=1200).step_by(7) {
            let eg = player_empty_geom(w, 740, &m);
            let l = player_layout(w, 740, &m, false);
            assert!(eg.w >= 0 && eg.cx - eg.w / 2 >= l.stage_x - 1
                && eg.cx + eg.w / 2 <= l.stage_x + l.stage_w + 1, "w={w}");
            let bg = bar_geom(&l, &m);
            assert!(bg.ws.iter().all(|&x| x >= 0));
            assert!(bg.xs[3] + bg.ws[3] <= w.max(0), "w={w}");
            let hag = header_actions_geom(w, &m);
            assert!(hag.ws.iter().all(|&x| x >= 0));
            assert!(hag.xs[0] + hag.ws[0] <= w.max(0), "w={w}");
        }
    }

    #[test]
    fn fit_rect_aspect_fits_and_centres() {
        assert_eq!(fit_rect(24, 112, 1032, 332, 1280, 720), (245, 112, 590, 332));
        assert_eq!(fit_rect(0, 0, 800, 600, 720, 1280), (231, 0, 338, 600));
        assert_eq!(fit_rect(10, 20, 640, 360, 1280, 720), (10, 20, 640, 360));
        assert_eq!(fit_rect(10, 20, 640, 360, 0, 0), (10, 20, 640, 360));
        assert_eq!(fit_rect(0, 0, 0, 100, 1280, 720), (0, 0, 0, 100));
    }
}
