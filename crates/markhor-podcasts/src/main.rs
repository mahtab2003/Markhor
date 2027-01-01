// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-podcasts — Podcasts for Markhor (v0.0.10, H1).
//!
//! RSS subscriptions with real episode lists (fetched via curl,
//! parsed from the feed XML), playback through the same ffplay
//! path as markhor-music (pause = SIGSTOP/SIGCONT, position parsed
//! from ffplay's status stream), and per-episode progress
//! persisted in podcasts.json — reopening an episode resumes
//! where it stopped. Ships with NO preloaded feeds: the empty
//! state is an "add feed" prompt, nothing invented.
//! v0.0.60: Discover — podcast directory search over the free,
//! no-key iTunes Search API (media=podcast; the same pattern
//! as Transitous/RainViewer/Open-Meteo elsewhere in Markhor).
//! Results carry real RSS feedUrls; Subscribe goes through the
//! existing validated subscribe path. The last search is
//! cached on disk with its fetched-at stamp and labelled when
//! shown offline — results are never guessed. The API base is
//! env-overridable (MARKHOR_PODCASTS_DIRECTORY_URL) so proofs run
//! against a local fixture server deterministically.
//! Headless hooks for proofs: --add-feed <url>, --episodes <url>,
//! --directory-search <term>, --subscribe <feedUrl>.

use std::io::Read as _;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::ConnectionExt as _;

use markhor_appkit::Hits;
use markhor_theme::LiveTheme;

#[derive(Clone, Default)]
struct Episode {
    title: String,
    #[allow(dead_code)] // carried data, read by tests/debug paths
    url: String,
    date: String,
    duration: f64, // seconds, 0 when the feed doesn't say
}

#[derive(Clone)]
struct Feed {
    #[allow(dead_code)] // carried data, read by tests/debug paths
    title: String,
    #[allow(dead_code)] // carried data, read by tests/debug paths
    url: String,
    episodes: Vec<Episode>,
}

/// v0.0.164: every network fetch runs on a worker
/// thread and reports back over this channel, drained
/// in the event loop. Before, episodes_all() ran curl
/// synchronously inside draw(): with a slow feed the
/// first paint blocked for the whole fetch (curl
/// --max-time 15 — the ~15 s blank Podcasts window in
/// the owner's everything-video). The shell now paints
/// immediately with an honest loading state; real
/// episodes replace it when the fetch lands. Nothing
/// is fabricated while waiting.
enum FetchMsg {
    Feed { url: String, result: Result<(String, Vec<Episode>), String> },
    Subscribe { url: String, from_discover: bool, result: Result<(String, Vec<Episode>), String> },
    Directory { term: String, result: Result<DirSearch, String> },
    Download { url: String, result: Result<std::path::PathBuf, String> },
}

/// Start a feed fetch only when the episodes are not
/// cached, not already in flight and not already
/// failed (Refresh clears cache+errors to retry).
fn should_start_feed_fetch(cached: bool, pending: bool, failed: bool) -> bool {
    !cached && !pending && !failed
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .trim()
        .to_string()
}

fn tag_text(block: &str, tag: &str) -> String {
    // Handles <tag>text</tag> and CDATA sections.
    let open = format!("<{}", tag);
    let Some(start) = block.find(&open) else { return String::new() };
    let rest = &block[start..];
    let Some(gt) = rest.find('>') else { return String::new() };
    let inner = &rest[gt + 1..];
    let close = format!("</{}>", tag);
    let Some(end) = inner.find(&close) else { return String::new() };
    let raw = &inner[..end];
    if let Some(cdata) = raw.strip_prefix("<![CDATA[").and_then(|r| r.strip_suffix("]]>")) {
        return cdata.trim().to_string();
    }
    xml_unescape(raw)
}

fn parse_duration(s: &str) -> f64 {
    let parts: Vec<f64> = s.split(':').filter_map(|p| p.trim().parse().ok()).collect();
    let v = match parts.len() {
        1 => parts[0],
        2 => parts[0] * 60.0 + parts[1],
        3 => parts[0] * 3600.0 + parts[1] * 60.0 + parts[2],
        _ => 0.0,
    };
    // R15: a feed claiming "inf"/negative duration poisoned
    // every progress fraction downstream.
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

/// Parse an RSS/Atom-ish feed document into (title, episodes).
/// Deliberately tolerant: it looks for <item> blocks and pulls
/// title / enclosure / pubDate / duration out of each.
fn parse_feed(xml: &str) -> (String, Vec<Episode>) {
    let title = tag_text(xml, "title");
    let mut episodes = Vec::new();
    for item in xml.split("<item>").skip(1) {
        let block = item.split("</item>").next().unwrap_or("");
        let mut ep = Episode {
            title: tag_text(block, "title"),
            date: tag_text(block, "pubDate"),
            duration: parse_duration(&tag_text(block, "itunes:duration")),
            ..Default::default()
        };
        // Enclosure: <enclosure url="..." .../> (single
        // quotes tolerated). R15: the URL is XML-unescaped —
        // signed CDN URLs carry &amp; in the feed, and curl
        // was handed the literal "&amp;" query, which 403s.
        if let Some(pos) = block.find("enclosure") {
            let seg = &block[pos..];
            for q in ['"', '\''] {
                if let Some(u) = seg.split(&format!("url={}", q)).nth(1) {
                    ep.url = xml_unescape(u.split(q).next().unwrap_or(""));
                    break;
                }
            }
        }
        if ep.url.is_empty() {
            ep.url = tag_text(block, "link");
        }
        if !ep.title.is_empty() && !ep.url.is_empty() {
            episodes.push(ep);
        }
    }
    (if title.is_empty() { "Untitled feed".into() } else { title }, episodes)
}

fn fetch_feed(url: &str) -> Result<(String, Vec<Episode>), String> {
    let out = Command::new("curl")
        .args(["-sL", "--max-time", "15", "-A", "Markhor markhor-podcasts", "--"])
        .arg(url)
        .output()
        .map_err(|e| format!("curl failed to start: {}", e))?;
    if !out.status.success() {
        return Err(format!("fetch failed for {}", url));
    }
    let xml = String::from_utf8_lossy(&out.stdout).to_string();
    let (title, episodes) = parse_feed(&xml);
    if episodes.is_empty() {
        return Err("feed parsed but contains no episodes with audio enclosures".into());
    }
    Ok((title, episodes))
}

// --- Store ---------------------------------------------------------------

#[derive(Clone)]
struct Sub {
    title: String,
    #[allow(dead_code)] // carried data, read by tests/debug paths
    url: String,
}

fn store_path() -> std::path::PathBuf {
    markhor_core::data_dir().join("podcasts.json")
}

#[derive(Clone)]
struct Store {
    subs: Vec<Sub>,
    progress: std::collections::HashMap<String, f64>,
    speed: f64,
    volume: i32,
    downloads: std::collections::HashMap<String, String>, // episode url -> local path
    played: Vec<String>,
}

fn load_store() -> Store {
    let v = markhor_appkit::load_json(&store_path());
    let mut st = Store { subs: Vec::new(), progress: Default::default(), speed: 1.0, volume: 80, downloads: Default::default(), played: Vec::new() };
    if let Some(arr) = v.get("feeds").and_then(|f| f.as_array()) {
        for f in arr {
            st.subs.push(Sub {
                title: f.get("title").and_then(|t| t.as_str()).unwrap_or("").to_string(),
                url: f.get("url").and_then(|t| t.as_str()).unwrap_or("").to_string(),
            });
        }
    }
    if let Some(obj) = v.get("progress").and_then(|p| p.as_object()) {
        for (k, val) in obj {
            if let Some(s) = val.as_f64() {
                st.progress.insert(k.clone(), s);
            }
        }
    }
    if let Some(sp) = v.get("speed").and_then(|x| x.as_f64()) {
        st.speed = sp.clamp(0.5, 2.0);
    }
    if let Some(vol) = v.get("volume").and_then(|x| x.as_i64()) {
        st.volume = vol.clamp(0, 100) as i32;
    }
    if let Some(obj) = v.get("downloads").and_then(|p| p.as_object()) {
        for (k, val) in obj {
            if let Some(s) = val.as_str() {
                st.downloads.insert(k.clone(), s.to_string());
            }
        }
    }
    if let Some(arr) = v.get("played").and_then(|a| a.as_array()) {
        st.played = arr.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect();
    }
    st
}

fn save_store(st: &Store) {
    let feeds: Vec<serde_json::Value> = st.subs.iter().map(|s| serde_json::json!({"title": s.title, "url": s.url})).collect();
    let prog: serde_json::Map<String, serde_json::Value> = st.progress.iter().map(|(k, v)| (k.clone(), serde_json::json!(v))).collect();
    let dl: serde_json::Map<String, serde_json::Value> = st.downloads.iter().map(|(k, v)| (k.clone(), serde_json::json!(v))).collect();
    markhor_appkit::save_json(&store_path(), &serde_json::json!({"feeds": feeds, "progress": prog, "speed": st.speed, "volume": st.volume, "downloads": dl, "played": st.played}));
}

fn downloads_dir() -> std::path::PathBuf {
    let d = markhor_core::data_dir().join("podcast-downloads");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn download_target(ep: &Episode) -> std::path::PathBuf {
    let safe: String = ep.title.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' || c == ' ' { c } else { '_' }).collect();
    let ext = ep.url.rsplit('.').next().filter(|e| e.len() <= 4 && e.chars().all(|c| c.is_alphanumeric())).unwrap_or("mp3");
    // R15: cap the stem (a 300-char title made an
    // uncreatable filename), fall back when the title
    // sanitises to nothing (was ".mp3", a hidden file),
    // and suffix a short URL hash — two episodes sharing
    // a title ("Episode 1" across shows) overwrote each
    // other's download.
    let mut stem: String = safe.trim().chars().take(80).collect();
    stem = stem.trim().to_string();
    if stem.is_empty() {
        stem = "episode".into();
    }
    let mut hash: u64 = 0xcbf29ce484222325;
    for b in ep.url.bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    downloads_dir().join(format!("{}-{:08x}.{}", stem, hash as u32, ext))
}

/// Parse a curl --progress-bar stderr chunk: last "NN.N%" wins.
fn parse_curl_progress(text: &str) -> Option<f64> {
    let mut found = None;
    for token in text.split(|c: char| c.is_whitespace() || c == '#') {
        if let Some(num) = token.strip_suffix('%') {
            if let Ok(v) = num.parse::<f64>() {
                if (0.0..=100.0).contains(&v) {
                    found = Some(v / 100.0);
                }
            }
        }
    }
    found
}

/// Download an episode with curl progress + cancel (Phase 5).
/// Writes to "<target>.part" and renames on success; cancel kills
/// curl and removes the part file. `pid_out` receives the curl pid
/// so the UI cancel button can stop it. http/https/file all work.
fn download_episode_progress(
    ep: &Episode,
    progress: &std::sync::Arc<std::sync::Mutex<f64>>,
    pid_out: &std::sync::Arc<std::sync::Mutex<Option<u32>>>,
) -> Result<std::path::PathBuf, String> {
    let path = download_target(ep);
    let part = path.with_extension(format!(
        "{}.part",
        path.extension().map(|e| e.to_string_lossy().to_string())
            .unwrap_or_else(|| "mp3".into())));
    let mut child = Command::new("curl")
        .args(["-L", "--progress-bar", "--max-time", "600", "-o"])
        .arg(&part)
        .arg("--")
        .arg(&ep.url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("curl failed to start: {}", e))?;
    *pid_out.lock().unwrap() = Some(child.id());
    if let Some(err) = child.stderr.take() {
        let progress = progress.clone();
        std::thread::spawn(move || {
            use std::io::Read as _;
            let mut err = err;
            let mut buf = [0u8; 512];
            loop {
                match err.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let text = String::from_utf8_lossy(&buf[..n]);
                        if let Some(frac) = parse_curl_progress(&text) {
                            *progress.lock().unwrap() = frac;
                        }
                    }
                }
            }
        });
    }
    let status = child.wait().map_err(|e| format!("curl wait failed: {}", e))?;
    *pid_out.lock().unwrap() = None;
    if status.success() && part.exists()
        && std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0) > 0 {
        std::fs::rename(&part, &path)
            .map_err(|e| format!("download rename failed: {}", e))?;
        *progress.lock().unwrap() = 1.0;
        println!("PODCASTS_DOWNLOADED path={}", path.to_string_lossy());
        Ok(path)
    } else {
        let _ = std::fs::remove_file(&part);
        Err(format!("download failed or cancelled for {}", ep.url))
    }
}

fn download_episode(ep: &Episode) -> Result<std::path::PathBuf, String> {
    let progress = std::sync::Arc::new(std::sync::Mutex::new(0.0));
    let pid = std::sync::Arc::new(std::sync::Mutex::new(None));
    download_episode_progress(ep, &progress, &pid)
}

/// Sleep timer choices: minutes, 0 = off, -1 = end of episode.
const SLEEP_CHOICES: [i64; 6] = [0, 5, 15, 30, 60, -1];
fn sleep_label(minutes: i64) -> String {
    match minutes {
        0 => "Sleep: Off".into(),
        -1 => "Sleep: Episode End".into(),
        m => format!("Sleep: {}m", m),
    }
}
fn sleep_next(current: i64) -> i64 {
    let i = SLEEP_CHOICES.iter().position(|x| *x == current).unwrap_or(0);
    SLEEP_CHOICES[(i + 1) % SLEEP_CHOICES.len()]
}

// --- Directory search (v0.0.60, Discover) ---------------------------------
//
// Free, no-key iTunes Search API:
//   GET {base}/search?media=podcast&entity=podcast&term=<q>&limit=<n>
// Verified live from the sandbox (2026-12-12): results[] carry
// collectionName / artistName / feedUrl (real subscribable RSS) /
// artworkUrl100 / trackCount / primaryGenreName / releaseDate.
// Entries without a feedUrl cannot be subscribed to and are
// skipped (counted, never invented). Base URL env-overridable
// for the fixture-server proof.

#[derive(Clone, Default, PartialEq, Debug)]
struct DirResult {
    title: String,
    author: String,
    genre: String,
    feed_url: String,
    artwork_url: String,
    episodes: i64, // trackCount, 0 when the directory doesn't say
    updated: String, // releaseDate (ISO), may be empty
}

#[derive(Clone, Default)]
struct DirSearch {
    term: String,
    fetched_at: i64, // unix seconds
    results: Vec<DirResult>,
    skipped: usize, // entries dropped (no feedUrl / duplicate)
    from_cache: bool,
}

fn directory_base() -> String {
    std::env::var("MARKHOR_PODCASTS_DIRECTORY_URL")
        .ok()
        .map(|s| s.trim().trim_end_matches('/').to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "https://itunes.apple.com".to_string())
}

/// Percent-encode a query value (RFC 3986 unreserved set kept).
fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// Parse an iTunes Search API response body. Skips (and counts)
/// entries with no feedUrl or no title, and duplicate feedUrls
/// (first wins). Err only when the body is not the expected
/// JSON shape at all.
fn parse_directory(body: &str) -> Result<(Vec<DirResult>, usize), String> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("directory response is not JSON: {}", e))?;
    let arr = v
        .get("results")
        .and_then(|r| r.as_array())
        .ok_or_else(|| "directory response has no results array".to_string())?;
    let mut out: Vec<DirResult> = Vec::new();
    let mut skipped = 0usize;
    for r in arr {
        let get = |k: &str| r.get(k).and_then(|x| x.as_str()).unwrap_or("").trim().to_string();
        let feed_url = get("feedUrl");
        let title = get("collectionName");
        if feed_url.is_empty() || title.is_empty() {
            skipped += 1;
            continue;
        }
        if out.iter().any(|d: &DirResult| d.feed_url == feed_url) {
            skipped += 1;
            continue;
        }
        out.push(DirResult {
            title,
            author: get("artistName"),
            genre: get("primaryGenreName"),
            feed_url,
            artwork_url: {
                let a = get("artworkUrl100");
                if a.is_empty() { get("artworkUrl600") } else { a }
            },
            episodes: r.get("trackCount").and_then(|x| x.as_i64()).unwrap_or(0),
            updated: get("releaseDate"),
        });
    }
    Ok((out, skipped))
}

fn directory_cache_path() -> std::path::PathBuf {
    markhor_core::home_dir().join(".cache/markhor/podcasts-directory.json")
}

fn directory_cache_json(s: &DirSearch) -> serde_json::Value {
    let results: Vec<serde_json::Value> = s
        .results
        .iter()
        .map(|d| {
            serde_json::json!({
                "title": d.title, "author": d.author, "genre": d.genre,
                "feed_url": d.feed_url, "artwork_url": d.artwork_url,
                "episodes": d.episodes, "updated": d.updated,
            })
        })
        .collect();
    serde_json::json!({
        "term": s.term, "fetched_at": s.fetched_at,
        "skipped": s.skipped, "results": results,
    })
}

fn parse_directory_cache(v: &serde_json::Value) -> Option<DirSearch> {
    let term = v.get("term").and_then(|t| t.as_str())?.to_string();
    let fetched_at = v.get("fetched_at").and_then(|t| t.as_i64()).unwrap_or(0);
    let arr = v.get("results").and_then(|r| r.as_array())?;
    let mut results = Vec::new();
    for r in arr {
        let get = |k: &str| r.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
        let feed_url = get("feed_url");
        if feed_url.is_empty() {
            continue;
        }
        results.push(DirResult {
            title: get("title"),
            author: get("author"),
            genre: get("genre"),
            feed_url,
            artwork_url: get("artwork_url"),
            episodes: r.get("episodes").and_then(|x| x.as_i64()).unwrap_or(0),
            updated: get("updated"),
        });
    }
    Some(DirSearch {
        term,
        fetched_at,
        results,
        skipped: v.get("skipped").and_then(|x| x.as_u64()).unwrap_or(0) as usize,
        from_cache: true,
    })
}

fn load_directory_cache() -> Option<DirSearch> {
    parse_directory_cache(&markhor_appkit::load_json(&directory_cache_path()))
}

/// Artwork disk cache: ~/.cache/markhor/podcasts-art/<hash>.<ext>.
/// Fetched best-effort in parallel at search time (short
/// timeouts); a missing file draws a placeholder tile, never a
/// guessed image. Decoding reuses markhor_appkit::load_image_cached
/// (PNG in-process, JPEG via ImageMagick when present).
fn artwork_path(url: &str) -> std::path::PathBuf {
    let mut h: u64 = 1469598103934665603;
    for b in url.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    let ext = url
        .rsplit('.')
        .next()
        .map(|e| e.split(['?', '#']).next().unwrap_or(""))
        .filter(|e| e.len() <= 4 && e.chars().all(|c| c.is_alphanumeric()))
        .unwrap_or("img");
    markhor_core::home_dir().join(format!(".cache/markhor/podcasts-art/{:x}.{}", h, ext))
}

fn fetch_artwork(results: &[DirResult]) {
    let todo: Vec<&DirResult> = results
        .iter()
        .filter(|d| !d.artwork_url.is_empty() && !artwork_path(&d.artwork_url).exists())
        .collect();
    if todo.is_empty() {
        return;
    }
    let art_dir = artwork_path(&todo[0].artwork_url)
        .parent().map(|p| p.to_path_buf());
    if let Some(parent) = &art_dir {
        let _ = std::fs::create_dir_all(parent);
    }
    std::thread::scope(|scope| {
        for d in todo {
            scope.spawn(move || {
                let path = artwork_path(&d.artwork_url);
                let tmp = path.with_extension("part");
                let ok = Command::new("curl")
                    .args(["-sL", "--max-time", "6", "-A", "Markhor markhor-podcasts", "-o"])
                    .arg(&tmp)
                    .arg("--")
                    .arg(&d.artwork_url)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                    .map(|s| s.success())
                    .unwrap_or(false);
                if ok && std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0) > 0 {
                    let _ = std::fs::rename(&tmp, &path);
                } else {
                    let _ = std::fs::remove_file(&tmp);
                }
            });
        }
    });
    // R40: artwork cache bounded (32 MiB).
    if let Some(parent) = &art_dir {
        markhor_core::prune_cache_dir(parent, 32 * 1024 * 1024);
    }
}

/// Live directory search. On success the result is written to
/// the disk cache (with fetched-at) and artwork is fetched
/// best-effort. On failure the caller decides about the cache —
/// this never fabricates results.
fn search_directory(term: &str, limit: i32) -> Result<DirSearch, String> {
    let url = format!(
        "{}/search?media=podcast&entity=podcast&term={}&limit={}",
        directory_base(),
        url_encode(term),
        limit.clamp(1, 200)
    );
    let out = Command::new("curl")
        .args(["-sL", "--max-time", "15", "-A", "Markhor markhor-podcasts", "--"])
        .arg(&url)
        .output()
        .map_err(|e| format!("curl failed to start: {}", e))?;
    if !out.status.success() {
        return Err(format!("directory search failed (network unreachable?) for \"{}\"", term));
    }
    let body = String::from_utf8_lossy(&out.stdout).to_string();
    let (results, skipped) = parse_directory(&body)?;
    let search = DirSearch {
        term: term.to_string(),
        fetched_at: markhor_appkit::now_unix(),
        results,
        skipped,
        from_cache: false,
    };
    markhor_appkit::save_json(&directory_cache_path(), &directory_cache_json(&search));
    fetch_artwork(&search.results);
    Ok(search)
}

/// Search with the honest offline fallback: live first; if the
/// live call fails and the disk cache holds this same term,
/// return the cached copy labelled from_cache. Otherwise the
/// live error stands.
fn search_directory_cached(term: &str, limit: i32) -> Result<DirSearch, String> {
    match search_directory(term, limit) {
        Ok(s) => Ok(s),
        Err(e) => match load_directory_cache() {
            Some(c) if c.term.eq_ignore_ascii_case(term) => Ok(c),
            _ => Err(e),
        },
    }
}

/// Human age for the fetched-at stamp ("just now", "5 min ago",
/// "3 h ago", "2 d ago").
fn fmt_age(fetched_at: i64, now: i64) -> String {
    let secs = (now - fetched_at).max(0);
    if secs < 60 {
        "just now".to_string()
    } else if secs < 3600 {
        format!("{} min ago", secs / 60)
    } else if secs < 86400 {
        format!("{} h ago", secs / 3600)
    } else {
        format!("{} d ago", secs / 86400)
    }
}

fn already_subscribed(subs: &[Sub], url: &str) -> bool {
    subs.iter().any(|s| s.url == url)
}

// --- Player (mirrors markhor-music's ffplay plumbing) --------------------------

struct Player {
    child: Option<Child>,
    state: Arc<Mutex<(f64, f64)>>, // (position, duration)
    current: Option<String>,       // episode url
    paused: bool,
    backend: bool,
    last_exit_ok: bool,
    started_at: Option<std::time::Instant>,
    speed: f64,
    volume: i32,
}

impl Player {
    fn new() -> Self {
        Player {
            child: None,
            state: Arc::new(Mutex::new((0.0, 0.0))),
            current: None,
            paused: false,
            last_exit_ok: true,
            started_at: None,
            speed: 1.0,
            volume: 80,
            backend: markhor_core::which("ffplay"), // PATH lookup, not an execution probe (perf 2026-12-23)
        }
    }

    /// R127: false when ffplay could not start at all;
    /// the caller must not claim playback (was: current
    /// set anyway, Pause live, finished never fired).
    fn play(&mut self, url: &str, seek: f64) -> bool {
        self.stop();
        if !self.backend {
            return false;
        }
        let mut cmd = Command::new("ffplay");
        cmd.arg("-nodisp").arg("-autoexit").arg("-loglevel").arg("info");
        cmd.arg("-volume").arg(self.volume.clamp(0, 100).to_string());
        if (self.speed - 1.0).abs() > 0.01 {
            // atempo keeps pitch; ffplay applies it to audio.
            cmd.arg("-af").arg(format!("atempo={:.2}", self.speed.clamp(0.5, 2.0)));
        }
        if seek > 0.5 {
            cmd.arg("-ss").arg(format!("{:.1}", seek));
        }
        // R15: "--" — an enclosure URL from an untrusted
        // feed must not parse as an ffplay option.
        cmd.arg("--").arg(url);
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
                                    if let Some(d) = seg.split("Duration: ").nth(1) {
                                        let d = d.trim().split(',').next().unwrap_or("");
                                        let parts: Vec<f64> = d.split(':').filter_map(|p| p.parse().ok()).collect();
                                        if parts.len() == 3 {
                                            st.1 = parts[0] * 3600.0 + parts[1] * 60.0 + parts[2];
                                        }
                                    }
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
            self.current = Some(url.to_string());
            self.paused = false;
            self.started_at = Some(std::time::Instant::now());
            let dur = self.state.lock().unwrap().1;
            *self.state.lock().unwrap() = (seek, dur);
            true
        } else {
            self.last_exit_ok = false;
            false
        }
    }

    fn stop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.paused = false;
        self.current = None;
    }

    fn toggle_pause(&mut self) {
        if let Some(c) = &self.child {
            let sig = if self.paused { "CONT" } else { "STOP" };
            let _ = Command::new("kill").arg(format!("-{}", sig)).arg(c.id().to_string()).status();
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

    fn position(&self) -> (f64, f64) {
        *self.state.lock().unwrap()
    }
}

/// v0.0.63 seek drag math (mirrors markhor-music v0.0.62): x
/// within the seek track maps to a 0..1 fraction, clamped
/// past either end.
/// R127: a player that dies at once (no audio device,
/// undecodable codec) is a failure, not a finished
/// episode — progress must survive and the queue must
/// not advance in silence (mirrors Music R53 guard).
fn playback_failed(exit_ok: bool, ran_s: f64, pos: f64, dur: f64) -> bool {
    !exit_ok || (ran_s < 1.5 && dur > 3.0 && pos < 1.0)
}

fn seek_frac_at_x(x: i32, px: i32, pw: i32) -> f64 {
    ((x - px) as f64 / pw.max(1) as f64).clamp(0.0, 1.0)
}

fn fmt_t(s: f64) -> String {
    let s = s.max(0.0).round() as i64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

struct Pods {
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
    /// v0.0.74 episode-list scrollbar thumb drag:
    /// (grab offset, track_y, track_h, thumb_h, max_off),
    /// plus the last scroll instant for the
    /// scrollbar_visibility=when-scrolling token.
    sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_scroll: std::time::Instant,
    scroll_sub: i32,
    /// v0.0.75 sidebar subscription-list scrollbar thumb
    /// drag, same shape as sb_drag, with its own last-scroll
    /// instant so the two thumbs show independently.
    sub_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_sub_scroll: std::time::Instant,
    subs: Vec<Sub>,
    progress: std::collections::HashMap<String, f64>,
    downloads: std::collections::HashMap<String, String>,
    played: Vec<String>,
    selected_feed: Option<usize>,
    feed_cache: std::collections::HashMap<String, Feed>,
    // v0.0.164 async fetch plumbing (see FetchMsg).
    fetch_tx: std::sync::mpsc::Sender<FetchMsg>,
    fetch_rx: std::sync::mpsc::Receiver<FetchMsg>,
    feed_pending: std::collections::HashSet<String>,
    feed_errors: std::collections::HashMap<String, String>,
    dir_pending_term: Option<String>,
    url_text: String,
    url_c: usize,
    f_search: String,
    f_search_c: usize,
    focus: u8, // 0 none, 1 feed url, 2 episode search, 3 directory search
    // v0.0.60 Discover (directory search).
    discover: bool,
    dir_query: String,
    dir_query_c: usize,
    dir: Option<DirSearch>,
    dir_status: String,
    dir_scroll: i32,
    /// v0.0.76 Discover results scrollbar thumb drag,
    /// same shape as sb_drag, with its own last-scroll
    /// instant so the thumbs show independently.
    dir_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_dir_scroll: std::time::Instant,
    // v0.0.116 last logged directory status geometries.
    dir_status_log: Vec<String>,
    // v0.0.190 deduped empty-state geometry log.
    empty_log: String,
    // v0.0.201 deduped player-bar geometry log.
    player_log: String,
    // v0.0.117 last logged library status geometries.
    lib_status_log: Vec<String>,
    edit_anchor: Option<usize>,
    player: Player,
    /// v0.0.63: seek-bar drag preview fraction (None = not
    /// dragging); the seek commits once, on release.
    seek_drag: Option<f64>,
    /// v0.0.64 volume-slider drag preview; commit on release.
    /// vol_slider_x is the painted track x (the right-aligned
    /// button group makes it label-measured, so paint records
    /// it for press/motion/release).
    vol_drag: Option<i32>,
    vol_slider_x: i32,
    last_saved_pos: f64,
    status: String,
    // Item I1/I3: context menu + clipboard + Play Next queue.
    menu: markhor_appkit::ContextMenu,
    clip: markhor_appkit::Clipboard,
    menu_ep: Option<Episode>,
    up_next: Vec<Episode>,
    last_episode: Option<Episode>, // R54 bar Play/replay after end
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
    download_job: Option<(String,
        std::sync::Arc<std::sync::Mutex<f64>>,
        std::sync::Arc<std::sync::Mutex<Option<u32>>>)>,
    sleep_minutes: i64,
    sleep_deadline: Option<std::time::Instant>,
}

/// v0.0.74 episode-list scrollbar. Audit: the episode
/// list offset was wheel-only (ButtonPress detail 4/5,
/// +-3 rows, clamped only at the top — scrolling down
/// ran past the end into a blank list) with no painted
/// thumb, no thumb drag and no track click. The offset
/// stays in row units (the draw loop skips that many
/// episodes), so the shared appkit scrollbar math runs
/// with view = visible rows and max = hidden rows; the
/// track spans the list viewport at the window's right
/// edge. One geometry helper shared by painting and
/// the press hit-test. (The sidebar subscription list
/// got the same treatment in v0.0.75 and Discover
/// results in v0.0.76, below.)
const LIST_TOP: i32 = 64;
fn list_row_pitch(m: &markhor_theme::Metrics) -> i32 { m.large_row_height }
const LIST_BOTTOM_GAP: i32 = 110;

/// Rows the draw loop paints: rows start at LIST_TOP and
/// stop once y passes h - LIST_BOTTOM_GAP.
fn list_visible_rows(h: i32, m: &markhor_theme::Metrics) -> i32 {
    if LIST_TOP > h - LIST_BOTTOM_GAP {
        0
    } else {
        (h - LIST_BOTTOM_GAP - LIST_TOP) / list_row_pitch(&m) + 1
    }
}

#[derive(Clone, Copy)]
struct ListScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn list_scrollbar(w: i32, h: i32, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<ListScrollbar> {
    let visible = list_visible_rows(h, &m);
    let max_off = total as i32 - visible;
    // Track spans the list viewport: first row top (ey-4)
    // down to just above the status line (h - 84).
    let track_y = LIST_TOP - 4;
    let track_h = h - 92 - track_y;
    if visible <= 0 || max_off <= 0 || track_h <= 0 {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide at the window's right edge,
    // clear of the Play buttons; the press is checked
    // before the row hits it overlaps.
    Some(ListScrollbar {
        track_x: w - 10, track_y, track_h, thumb_y, thumb_h,
        max_off, page: visible,
    })
}

/// v0.0.75 sidebar subscription-list scrollbar. Audit:
/// the sidebar offset (scroll_sub) was wheel-only
/// (ButtonPress detail 4/5, +-3 rows, clamped only at
/// the top — wheeling down ran past the end into a
/// blank sidebar) with no painted thumb, no thumb drag
/// and no track click, exactly the episode list's
/// pre-v0.0.74 state. Same pattern: offset stays in
/// row units, shared appkit scrollbar math with view =
/// visible rows and max = hidden rows, one geometry
/// helper shared by painting and the press hit-test.
/// (Discover results got the same treatment in
/// v0.0.76, below.)
const SUB_TOP: i32 = 48;
fn sub_row_pitch(m: &markhor_theme::Metrics) -> i32 { m.two_line_row_height }
const SUB_BOTTOM_GAP: i32 = 150;

/// Rows the sidebar draw loop paints: rows start at
/// SUB_TOP and stop once y passes h - SUB_BOTTOM_GAP
/// (the add-feed field sits at h - 140).
fn sub_visible_rows(h: i32, m: &markhor_theme::Metrics) -> i32 {
    let mut y = SUB_TOP;
    let mut n = 0;
    loop {
        n += 1;
        y += sub_row_pitch(&m);
        if y > h - SUB_BOTTOM_GAP {
            break;
        }
    }
    n
}

fn sub_scrollbar(sw: i32, h: i32, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<ListScrollbar> {
    let visible = sub_visible_rows(h, &m);
    let max_off = total as i32 - visible;
    // Track spans the subscription viewport: first row
    // top (SUB_TOP - 4) down to just above the add-feed
    // field (h - 146).
    let track_y = SUB_TOP - 4;
    let track_h = h - 146 - track_y;
    if visible <= 0 || max_off <= 0 || track_h <= 0 {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide at the sidebar's right
    // edge, clear of the row text; the press is checked
    // before the subscription row hits it overlaps.
    Some(ListScrollbar {
        track_x: sw - 10, track_y, track_h, thumb_y, thumb_h,
        max_off, page: visible,
    })
}

/// v0.0.76 Discover results scrollbar. Audit: the
/// Discover offset (dir_scroll) was wheel-only
/// (ButtonPress detail 4/5, +-3 rows, clamped only at
/// the top — wheeling down ran past the end into a
/// blank pane) with no painted thumb, no thumb drag
/// and no track click, the last wheel-only list in
/// Podcasts. Same pattern: offset stays in row units,
/// shared appkit scrollbar math with view = visible
/// rows and max = hidden rows, one geometry helper
/// shared by painting and the press hit-test. Row
/// height and gap come from tokens
/// (podcasts_result_row_height / spacing_sm), exactly
/// as draw_discover lays the rows out.
const DIR_TOP: i32 = 116;

/// v0.0.116 Discover directory status bound. Audit:
/// draw_discover painted the status line unbounded via
/// draw_text at (ex, 90); the cached-results line
/// carries the user's search term (and the live /
/// offline / error lines do too), so a long term ran
/// past the window edge. Now the line ellipsises into
/// the width left after the spacing_lg right margin
/// (max_w=626 at the default 920-wide window with
/// ex=278, ending 16 before the edge), ink at the
/// same top-left origin as before, so it never crosses
/// the edge at any term length and a short status
/// paints exactly as before.
fn dir_status_max_w(w: i32, ex: i32, margin: i32) -> f64 {
    (w - ex - margin).max(0) as f64
}

/// v0.0.117 library status bound. Audit: draw_body
/// painted the library status line unbounded via
/// draw_text at (sw + 28, h - 84); the fetch-error
/// line carries the feed URL ("fetch failed for
/// <url>", download errors likewise), so a long URL
/// ran past the window edge. Now the line ellipsises
/// into the width left after the spacing_lg right
/// margin (max_w=626 at the default 920-wide window
/// with sw=250, ending 16 before the edge), ink at
/// the same top-left origin as before, so it never
/// crosses the edge at any URL length and a short
/// status paints exactly as before.
fn lib_status_max_w(w: i32, x: i32, margin: i32) -> f64 {
    (w - x - margin).max(0) as f64
}


/// v0.0.190 Podcasts empty-state geometry. Audit:
/// the library states (No Subscriptions Yet /
/// Choose a Subscription / Loading Episodes /
/// Couldn't Load Feed) used the fixed 600 px box
/// centred at (sw+w)/2 and the Discover states
/// (No Results / Find Podcasts) the same box
/// centred at (ex+w)/2, so the two families
/// disagreed about the pane centre by 14 px at
/// the default 920 width (585 vs 599) and at
/// narrow 700 both clipped over the sidebar and
/// past the window edge (library box 185..785,
/// Discover 189..789, against the 278..684
/// episodes pane). Neighbour audit at
/// font_size 17 / narrow: the sidebar widths
/// (sw-16, sw-28, sw-24) could go negative under
/// a small sidebar token (and a token wider
/// than the window painted past the edge, ex
/// past w), the measured Add Feed / Unsubscribe
/// row was unbounded inside the sidebar, the
/// episode header's fixed search field (w-356,
/// 210 px) + Refresh (122 px) ran over the
/// sidebar/title below w=634 and its heading
/// bound went negative, episode row text
/// (w-ex-130) and hit widths could go negative
/// with Play fixed at 90 px, the Discover
/// heading was unbounded, its search field kept
/// an 80 px floor that pushed Search past the
/// edge at degenerate widths, result text kept
/// a 40 px floor that painted under Subscribe,
/// and the player bar's title (w-470), clock
/// (300 px), volume label and backend warning
/// (unbounded draw_text) ran under the
/// right-aligned control group at narrow widths
/// while the group itself (vol_x) could go
/// negative and the seek width (w-2*spacing_xl)
/// with it. Now every empty box is capped at
/// podcasts_empty_max_width and centred on the
/// one episodes pane (ex..w-spacing_lg, the
/// bound the status lines already use: 278..904
/// at 920, cx 591, 600 box exact; 278..684 at
/// narrow 700, cx 481, 406 box), measured
/// controls grow to their labels with floors
/// keeping default geometry, rows shrink inside
/// their pane, and neighbour widths clamp at 0.
/// Pure; PODCASTS_EMPTY logs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EmptyGeom {
    ex: i32,
    pw: i32,
    cx: i32,
    w: i32,
}

fn podcasts_empty_geom(w: i32, sw: i32,
                       m: &markhor_theme::Metrics) -> EmptyGeom {
    let ex = (sw + 28).min(w.max(0));
    let pw = (w - m.spacing_lg - ex).max(0);
    EmptyGeom {
        ex,
        pw,
        cx: ex + pw / 2,
        w: m.podcasts_empty_max_width.max(0).min(pw),
    }
}

/// Pane text width past a fixed inset, clamped
/// at 0 (was pw-inset, negative at degenerate
/// widths / small sidebar tokens).
fn pane_text_w(pw: i32, inset: i32) -> i32 {
    (pw - inset).max(0)
}

/// Episode header row (pure): title bound,
/// search field, Refresh button, right-aligned
/// ending 14 px before the edge exactly as
/// before (search w-356+210, Refresh w-136+122
/// at 920). Refresh grows to its measured label
/// (122 floor); below the pane width the row
/// shrinks inside the pane instead of running
/// over the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HeaderGeom {
    title_max: i32,
    search_x: i32,
    search_w: i32,
    refresh_x: i32,
    refresh_w: i32,
}

fn header_geom(w: i32, ex: i32, refresh_natural: i32,
               m: &markhor_theme::Metrics) -> HeaderGeom {
    let pw = (w - 14 - ex).max(0);
    let widths = markhor_appkit::bounded_button_row_gap(
        &[210 + (m.font_size-11.0).max(0.0) as i32*12, 122.max(refresh_natural.max(0))], pw, 10, m);
    let refresh_w = widths[1];
    let search_w = widths[0];
    let refresh_x = w - 14 - refresh_w;
    let search_x = refresh_x - 10 - search_w;
    HeaderGeom {
        title_max: (search_x - m.spacing_sm - ex).max(0),
        search_x,
        search_w,
        refresh_x,
        refresh_w,
    }
}

/// Player-bar control group (pure): volume
/// slider (token width) + Speed / Pause /
/// Stop, right-aligned ending 24 px before the
/// edge exactly as before. Stop grows to its
/// measured label (86 floor, Pause 90 floor as
/// before); below the window width the buttons
/// shrink inside it (the slider keeps its
/// token width while the window can afford it)
/// instead of vol_x going negative. title_max /
/// clock_max bound the left text clear of the
/// group (the old w-470 / 300 px kept as caps,
/// so default geometry is exact).
/// v0.0.201: once the title would fall below
/// podcasts_player_title_min_width (80; it was
/// 10 px at narrow 480, 0 at font_size 17) the
/// whole group — slider included — shrinks
/// proportionally in the room right of the
/// reserved title/clock, so the title stays
/// usable and the Volume label clears it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PlayerGeom {
    vol_x: i32,
    vol_w: i32,
    speed_x: i32,
    speed_w: i32,
    pause_x: i32,
    pause_w: i32,
    stop_x: i32,
    stop_w: i32,
    title_max: i32,
    clock_max: i32,
}

fn player_geom(w: i32, speed_natural: i32,
               pause_natural: i32, stop_natural: i32,
               m: &markhor_theme::Metrics) -> PlayerGeom {
    let avail = (w - 48).max(0);
    let vol_full = (m.volume_slider_width + (m.font_size-11.0).max(0.0) as i32*7).max(0).min(avail);
    let widths = markhor_appkit::bounded_button_row(
        &[speed_natural.max(0), 90.max(pause_natural.max(0)),
          86.max(stop_natural.max(0))],
        (avail - vol_full - m.spacing_sm).max(0), m);
    let (mut vol_w, mut speed_w, mut pause_w, mut stop_w) =
        (vol_full, widths[0], widths[1], widths[2]);
    let group_x = |vol_w: i32, speed_w: i32, pause_w: i32, stop_w: i32| {
        let stop_x = w - 24 - stop_w;
        let pause_x = stop_x - m.spacing_sm - pause_w;
        let speed_x = pause_x - m.spacing_sm - speed_w;
        (speed_x - m.spacing_sm - vol_w, speed_x, pause_x, stop_x)
    };
    let (mut vol_x, mut speed_x, mut pause_x, mut stop_x) =
        group_x(vol_w, speed_w, pause_w, stop_w);
    let title_min = m.podcasts_player_title_min_width.max(0);
    let left_room = (vol_x - m.spacing_xs - 24).max(0);
    if pane_text_w(w, 470).min(left_room) < title_min {
        // Reserve the title/clock; shrink the
        // whole group proportionally right of it.
        let room = (w - 24 - (24 + title_min + m.spacing_xs)).max(0);
        let shrunk = markhor_appkit::bounded_button_row(
            &[vol_full, speed_natural.max(0),
              90.max(pause_natural.max(0)),
              86.max(stop_natural.max(0))], room, m);
        (vol_w, speed_w, pause_w, stop_w) =
            (shrunk[0], shrunk[1], shrunk[2], shrunk[3]);
        (vol_x, speed_x, pause_x, stop_x) =
            group_x(vol_w, speed_w, pause_w, stop_w);
    }
    let left_room = (vol_x - m.spacing_xs - 24).max(0);
    PlayerGeom {
        vol_x,
        vol_w,
        speed_x,
        speed_w,
        pause_x,
        pause_w,
        stop_x,
        stop_w,
        title_max: pane_text_w(w, 470).min(left_room).max(
            title_min.min(left_room)),
        clock_max: 300.min(left_room).max(
            title_min.min(left_room)),
    }
}

/// Rows draw_discover paints: rows start at DIR_TOP
/// and stop once a row would pass h - 84.
fn dir_visible_rows(h: i32, row_h: i32, gap: i32) -> i32 {
    let mut ry = DIR_TOP;
    let mut n = 0;
    loop {
        if ry + row_h > h - 84 {
            break;
        }
        n += 1;
        ry += row_h + gap;
    }
    n
}

fn dir_scrollbar(w: i32, h: i32, row_h: i32, gap: i32, total: usize, off: i32) -> Option<ListScrollbar> {
    let visible = dir_visible_rows(h, row_h, gap);
    let max_off = total as i32 - visible;
    // Track spans the results viewport: first row top
    // (DIR_TOP - 4) down to just above the player bar
    // gap (h - 88).
    let track_y = DIR_TOP - 4;
    let track_h = h - 88 - track_y;
    if visible <= 0 || max_off <= 0 || track_h <= 0 {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide at the window's right
    // edge, clear of the Subscribe buttons; the press
    // is checked before the result row hits it overlaps.
    Some(ListScrollbar {
        track_x: w - 10, track_y, track_h, thumb_y, thumb_h,
        max_off, page: visible,
    })
}

impl Pods {
    fn scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.sb_drag.is_some()
                    || self.last_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.74 episode-list scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while shown,
    /// checked before the episode row hits. No scrollbar
    /// press outside the episode list (Discover / no
    /// subscription selected owns the pane then).
    fn list_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.discover || self.selected_feed.is_none() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.scrollbar_shown(&m) {
            return false;
        }
        let total = self.episodes().len();
        let Some(sb) = list_scrollbar(self.w, self.h, total, self.scroll, &self.theme.metrics)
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
            println!("PODCASTS_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.scroll = next;
            println!("PODCASTS_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    fn sidebar_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.sub_sb_drag.is_some()
                    || self.last_sub_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.75 sidebar scrollbar press: thumb press drags
    /// (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while shown,
    /// checked before the subscription row hits.
    fn sidebar_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let m = self.theme.metrics.clone();
        if !self.sidebar_scrollbar_shown(&m) {
            return false;
        }
        let sw = sidebar_w(&m).min(self.w);
        let Some(sb) = sub_scrollbar(sw, self.h, self.subs.len(), self.scroll_sub, &self.theme.metrics)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sw
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_sub_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.sub_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("PODCASTS_SUB_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.scroll_sub.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.scroll_sub.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.scroll_sub = next;
            println!("PODCASTS_SUB_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    fn dir_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.dir_sb_drag.is_some()
                    || self.last_dir_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.76 Discover scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track
    /// click pages/jumps per scrollbar_click, only
    /// while shown, checked before the result row
    /// hits. No scrollbar press outside Discover.
    fn dir_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if !self.discover {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.dir_scrollbar_shown(&m) {
            return false;
        }
        let total = self.dir.as_ref().map(|s| s.results.len()).unwrap_or(0);
        let Some(sb) = dir_scrollbar(self.w, self.h,
            m.podcasts_result_row_height, m.spacing_sm, total, self.dir_scroll)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= self.w
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_dir_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.dir_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("PODCASTS_DIR_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.dir_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.dir_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.dir_scroll = next;
            println!("PODCASTS_DIR_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    fn save(&self) {
        save_store(&Store {
            subs: self.subs.clone(),
            progress: self.progress.clone(),
            speed: self.player.speed,
            volume: self.player.volume,
            downloads: self.downloads.clone(),
            played: self.played.clone(),
        });
    }

    fn play_episode(&mut self, ep: &Episode, seek: f64) {
        self.last_episode = Some(ep.clone()); // R54
        // Prefer the downloaded copy when present.
        let src = self
            .downloads
            .get(&ep.url)
            .filter(|p| std::path::Path::new(p).exists())
            .cloned()
            .unwrap_or_else(|| ep.url.clone());
        if !self.player.play(&src, seek) {
            self.status = "Playback unavailable \u{2014} install ffmpeg (ffplay) to play episodes".into();
            println!("PODCASTS_PLAYBACK_UNAVAILABLE url={}", ep.url);
            return;
        }
        // player.current keys progress by episode URL, not path.
        self.player.current = Some(ep.url.clone());
        self.last_saved_pos = seek;
        println!("PODCASTS_PLAY url={} src={} speed={}", ep.url, src, self.player.speed);
    }

    /// Restart the current episode at `seek` keeping the
    /// paused state (ffplay restart unpauses by itself).
    fn play_episode_preserving_pause(&mut self, ep: &Episode, seek: f64) {
        let was_paused = self.player.paused;
        self.play_episode(ep, seek);
        if was_paused {
            self.player.toggle_pause();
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
        if let Some(url) = self.player.current.clone() {
            let (_, dur) = self.player.position();
            if dur > 0.0 {
                let ep = Episode { url, ..Default::default() };
                // R190: clamp off EOF (R184 class).
                let target = (frac * dur).min((dur - 0.5).max(0.0));
                self.play_episode_preserving_pause(&ep, target);
                println!("PODCASTS_SEEK frac={:.3} position={:.1} duration={:.1} paused={}",
                    frac, target, dur, self.player.paused);
            }
        }
        self.draw();
    }

    /// v0.0.64 volume slider geometry: painted track x
    /// (recorded by draw_body) + token width.
    fn volume_at(&self, x: i32) -> i32 {
        markhor_appkit::volume_at_x(x, self.vol_slider_x, self.theme.metrics.volume_slider_width)
    }

    /// Commit a volume exactly once (release of a drag,
    /// plain click, or menu +/-): persist + restart in
    /// place preserving position/paused.
    fn set_volume(&mut self, v: i32) {
        self.player.volume = v.clamp(0, 100);
        self.save();
        println!("PODCASTS_VOLUME volume={} paused={}", self.player.volume, self.player.paused);
        self.status = format!("Volume {}%", self.player.volume);
        if let Some(url) = self.player.current.clone() {
            let (pos, _) = self.player.position();
            let ep = Episode { url, ..Default::default() };
            self.play_episode_preserving_pause(&ep, pos);
        }
        self.draw();
    }

    fn episodes(&mut self) -> Vec<Episode> {
        let all = self.episodes_all();
        let q = self.f_search.trim().to_lowercase();
        if q.is_empty() {
            all
        } else {
            all.into_iter().filter(|e| e.title.to_lowercase().contains(&q)).collect()
        }
    }

    fn episodes_all(&mut self) -> Vec<Episode> {
        let Some(i) = self.selected_feed else { return Vec::new() };
        let Some(sub) = self.subs.get(i).cloned() else { return Vec::new() };
        if let Some(f) = self.feed_cache.get(&sub.url) {
            return f.episodes.clone();
        }
        // v0.0.164: never fetch on the paint path. Kick
        // off a worker once and return empty; draw()
        // shows the loading state until poll_fetch()
        // lands the real episodes (or the real error).
        if should_start_feed_fetch(
            false,
            self.feed_pending.contains(&sub.url),
            self.feed_errors.contains_key(&sub.url),
        ) {
            self.feed_pending.insert(sub.url.clone());
            println!("PODCASTS_FEED_LOADING url={}", sub.url);
            let tx = self.fetch_tx.clone();
            let url = sub.url.clone();
            std::thread::spawn(move || {
                let result = fetch_feed(&url);
                let _ = tx.send(FetchMsg::Feed { url, result });
            });
        }
        Vec::new()
    }

    /// Is the selected feed's fetch still in flight?
    fn feed_loading(&self) -> bool {
        self.selected_feed
            .and_then(|i| self.subs.get(i))
            .map(|s| self.feed_pending.contains(&s.url))
            .unwrap_or(false)
    }

    /// Drain finished fetches (event loop, every pass).
    /// Returns true when state changed and a redraw is
    /// due. Stale directory replies are dropped.
    fn poll_fetch(&mut self) -> bool {
        let mut changed = false;
        while let Ok(msg) = self.fetch_rx.try_recv() {
            changed = true;
            match msg {
                FetchMsg::Feed { url, result } => {
                    self.feed_pending.remove(&url);
                    match result {
                        Ok((title, episodes)) => {
                            println!("PODCASTS_FEED_LOADED episodes={} url={}", episodes.len(), url);
                            self.feed_errors.remove(&url);
                            self.feed_cache.insert(url.clone(), Feed { title, url, episodes });
                            if self.status.starts_with("Loading")
                                || self.status.starts_with("Refreshing") {
                                self.status.clear();
                            }
                        }
                        Err(e) => {
                            println!("PODCASTS_FEED_ERROR url={} error={}", url, e);
                            self.status = e.clone();
                            self.feed_errors.insert(url, e);
                        }
                    }
                }
                FetchMsg::Subscribe { url, from_discover, result } => {
                    match result {
                        Ok((title, episodes)) => {
                            let n = episodes.len();
                            self.feed_cache.insert(
                                url.clone(),
                                Feed { title: title.clone(), url: url.clone(), episodes },
                            );
                            if !already_subscribed(&self.subs, &url) {
                                self.subs.push(Sub { title: title.clone(), url: url.clone() });
                                self.save();
                            }
                            println!("PODCASTS_SUBSCRIBED title=\"{}\" episodes={} url={}", title, n, url);
                            if let Some(pos) = self.subs.iter().position(|s| s.url == url) {
                                self.selected_feed = Some(pos);
                            }
                            if from_discover {
                                self.dir_status = format!("Subscribed to {} ({} episodes)", title, n);
                            } else {
                                self.discover = false;
                                self.url_text.clear();
                                self.url_c = 0;
                                self.status = "Subscribed".into();
                            }
                        }
                        Err(e) => {
                            if from_discover { self.dir_status = e; } else { self.status = e; }
                        }
                    }
                }
                FetchMsg::Directory { term, result } => {
                    if self.dir_pending_term.as_deref() != Some(term.as_str()) {
                        continue;
                    }
                    self.dir_pending_term = None;
                    match result {
                        Ok(s) => {
                            let n = s.results.len();
                            self.dir_status = if s.from_cache {
                                format!(
                                    "Offline — showing cached results for \"{}\" from {} ({} results)",
                                    s.term,
                                    fmt_age(s.fetched_at, markhor_appkit::now_unix()),
                                    n
                                )
                            } else if n == 0 {
                                format!("No podcasts found for \"{}\"", s.term)
                            } else {
                                format!(
                                    "{} results for \"{}\" · fetched {}",
                                    n,
                                    s.term,
                                    fmt_age(s.fetched_at, markhor_appkit::now_unix())
                                )
                            };
                            println!(
                                "PODCASTS_DIRECTORY term=\"{}\" results={} skipped={} cached={}",
                                s.term, n, s.skipped, s.from_cache as u8
                            );
                            self.dir = Some(s);
                            self.dir_scroll = 0;
                        }
                        Err(e) => {
                            self.dir_status = e;
                            println!("PODCASTS_DIRECTORY_FAIL term=\"{}\"", term);
                        }
                    }
                }
                FetchMsg::Download { url, result } => {
                    self.download_job = None;
                    match result {
                        Ok(path) => {
                            self.downloads.insert(url, path.to_string_lossy().to_string());
                            self.save();
                            println!("PODCASTS_DOWNLOAD_OK path={}", path.to_string_lossy());
                            self.status = "Episode downloaded".into();
                        }
                        Err(e) => self.status = e,
                    }
                }
            }
        }
        changed
    }

    /// Episodes needed for painting: the list itself, or just
    /// the now-playing title lookup while in Discover. Skips
    /// the feed fetch entirely in Discover with nothing playing
    /// (and never lets a feed error overwrite Discover status).
    fn episodes_for_draw(&mut self) -> Vec<Episode> {
        if self.discover && self.player.current.is_none() {
            Vec::new()
        } else {
            self.episodes()
        }
    }

    /// The one subscribe path (add-feed form, Discover
    /// result): dedupe first, validate by really fetching
    /// the feed, then persist — v0.0.164 on a worker
    /// thread (poll_fetch completes it), so the window
    /// never freezes on a slow feed. Returns the
    /// immediate status line to show.
    fn subscribe_url(&mut self, url: &str, from_discover: bool) -> String {
        if already_subscribed(&self.subs, url) {
            println!("PODCASTS_SUBSCRIBE_ALREADY url={}", url);
            return "Already subscribed".into();
        }
        println!("PODCASTS_SUBSCRIBE_LOADING url={}", url);
        let tx = self.fetch_tx.clone();
        let url = url.to_string();
        std::thread::spawn(move || {
            let result = fetch_feed(&url);
            let _ = tx.send(FetchMsg::Subscribe { url, from_discover, result });
        });
        "Checking feed…".into()
    }

    /// Discover search button / Enter: live directory
    /// search with the labelled cache fallback —
    /// v0.0.164 on a worker thread (poll_fetch applies
    /// the result); status always states where the
    /// results came from and how old they are.
    fn run_directory_search(&mut self) {
        let term = self.dir_query.trim().to_string();
        if term.is_empty() {
            self.dir_status = "Type a search term first".into();
            return;
        }
        let limit = self.theme.metrics.podcasts_search_limit;
        self.dir_pending_term = Some(term.clone());
        self.dir_status = format!("Searching for \"{}\"…", term);
        println!("PODCASTS_DIRECTORY_LOADING term=\"{}\"", term);
        let tx = self.fetch_tx.clone();
        std::thread::spawn(move || {
            let result = search_directory_cached(&term, limit);
            let _ = tx.send(FetchMsg::Directory { term, result });
        });
    }

    // ---- Item I1/I3: episode context menu ----

    fn open_ep_menu(&mut self, ep: Episode, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        let has_progress = self.progress.get(&ep.url).copied().unwrap_or(0.0) > 5.0;
        let downloaded = self.downloads.get(&ep.url).map(|p| std::path::Path::new(p).exists()).unwrap_or(false);
        let played = self.played.contains(&ep.url);
        self.menu_ep = Some(ep);
        self.menu.open(
            &self.conn,
            x,
            y,
            vec![
                MenuItem::new("Play", "ctx:play"),
                MenuItem::new("Play Next", "ctx:play-next"),
                if downloaded { MenuItem::new("Delete Download", "ctx:delete-download") } else { MenuItem::new("Download Episode", "ctx:download") },
                MenuItem::new(if played { "Mark as Unplayed" } else { "Mark as Played" }, "ctx:played"),
                MenuItem::new("Copy Episode URL", "ctx:copy-url"),
                if has_progress { MenuItem::new("Reset Progress", "ctx:reset") } else { MenuItem::disabled("Reset Progress", "ctx:reset") },
            ],
        );
        println!("PODCASTS_MENU");
    }

    fn pods_menu_action(&mut self, action: &str) {
        let Some(ep) = self.menu_ep.clone() else { return };
        match action {
            "ctx:play" => {
                self.save_progress_now();
                let resume = self.progress.get(&ep.url).copied().unwrap_or(0.0);
                self.play_episode(&ep, resume);
            }
            "ctx:download" => {
                if self.download_job.is_some() {
                    self.status = "A download is already running".into();
                } else {
                    self.status = "Downloading episode…".into();
                    println!("PODCASTS_DOWNLOAD_LOADING url={}", ep.url);
                    let progress = std::sync::Arc::new(std::sync::Mutex::new(0.0));
                    let pid = std::sync::Arc::new(std::sync::Mutex::new(None));
                    self.download_job = Some((ep.title.clone(),
                        progress.clone(), pid.clone()));
                    let tx = self.fetch_tx.clone();
                    let ep = ep.clone();
                    std::thread::spawn(move || {
                        let result = download_episode_progress(&ep, &progress, &pid);
                        let _ = tx.send(FetchMsg::Download { url: ep.url.clone(), result });
                    });
                }
            }
            "ctx:delete-download" => {
                if let Some(path) = self.downloads.remove(&ep.url) {
                    let _ = std::fs::remove_file(&path);
                    self.save();
                    println!("PODCASTS_DOWNLOAD_DELETED path={}", path);
                    self.status = "Download deleted".into();
                }
            }
            "ctx:played" => {
                if self.played.contains(&ep.url) {
                    self.played.retain(|u| u != &ep.url);
                    self.status = "Marked as unplayed".into();
                } else {
                    self.played.push(ep.url.clone());
                    self.progress.remove(&ep.url);
                    self.status = "Marked as played".into();
                }
                self.save();
                println!("PODCASTS_PLAYED url={} played={}", ep.url, self.played.contains(&ep.url));
            }
            "ctx:play-next" => {
                self.up_next.insert(0, ep.clone());
                println!("PODCASTS_PLAY_NEXT url={}", ep.url);
                self.status = "Queued to play next".into();
            }
            "ctx:copy-url" => {
                self.clip.set_text(&self.conn, &ep.url);
                println!("PODCASTS_COPY_URL");
                self.status = "Episode URL copied".into();
            }
            "ctx:reset" => {
                self.progress.remove(&ep.url);
                self.save();
                println!("PODCASTS_RESET url={}", ep.url);
                self.status = "Progress reset".into();
            }
            _ => {}
        }
        self.draw();
    }

    fn save_progress_now(&mut self) {
        if let Some(url) = self.player.current.clone() {
            let (pos, dur) = self.player.position();
            if pos > 5.0 && (dur <= 0.0 || pos < dur - 5.0) {
                self.progress.insert(url, pos);
            } else if dur > 0.0 && pos >= dur - 5.0 {
                // Finished: clear progress so it restarts next time.
                self.progress.remove(&url);
            }
            self.save();
            self.last_saved_pos = pos;
        }
    }

    /// v0.0.47: retained-scene draw. Nodes: backdrop /
    /// sidebar (subscriptions, add-feed form) / content
    /// (heading, search, episode list, status) / player
    /// bar. Feed-URL typing repaints the sidebar only;
    /// search typing the content only; speed the player
    /// bar (+content status); playback progress the
    /// player bar only; an unchanged frame paints/
    /// presents 0. Feed fetching, playback and the store
    /// are untouched.
    fn draw(&mut self) {
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        // Fetch/cache episodes up front so the content hash
        // below (and any fetch-error status) is settled
        // before specs are built.
        let episodes = self.episodes_for_draw();
        // v0.0.74: clamp the episode-list offset so
        // filtering, unsubscribing or resizing cannot
        // strand it past the end (the wheel used to run
        // it unbounded).
        if !self.discover {
            let max_off = (episodes.len() as i32
                - list_visible_rows(h, &m)).max(0);
            self.scroll = self.scroll.clamp(0, max_off);
        }
        // v0.0.75: same clamp for the sidebar offset, so
        // unsubscribing or resizing cannot strand it past
        // the end (the wheel used to run it unbounded).
        let sub_max_off = (self.subs.len() as i32
            - sub_visible_rows(h, &m)).max(0);
        self.scroll_sub = self.scroll_sub.clamp(0, sub_max_off);
        // v0.0.76: same clamp for the Discover offset,
        // so a shorter result set or a resize cannot
        // strand it past the end.
        let dir_total = self.dir.as_ref().map(|s| s.results.len()).unwrap_or(0);
        let dir_max_off = (dir_total as i32
            - dir_visible_rows(h, m.podcasts_result_row_height, m.spacing_sm)).max(0);
        self.dir_scroll = self.dir_scroll.clamp(0, dir_max_off);
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let gen = self.theme.generation;
        let sw = sidebar_w(&m).min(w);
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
            let b = Bounds::new(0, 0, sw, (h - bar_h(&m)).max(0));
            let ctl = self.ctl_fp(b);
            let subs: Vec<String> = self.subs.iter().map(|s| s.title.clone()).collect();
            let side = (subs.join(";"),
                self.selected_feed.map(|i| i as i64).unwrap_or(-1),
                self.scroll_sub, self.url_text.clone(), self.url_c,
                self.focus == 1, self.player.backend, self.discover,
                self.sidebar_scrollbar_shown(&m));
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&side.0).i64(side.1).i32(side.2)
                    .str(&side.3).u64(side.4 as u64).bool(side.5)
                    .bool(caret && side.5).bool(side.6).bool(side.7)
                    .bool(side.8);
            }));
        }
        {
            let b = Bounds::new(sw, 0, (w - sw).max(0), (h - bar_h(&m)).max(0));
            let ctl = self.ctl_fp(b);
            let eps: Vec<String> = episodes.iter().map(|ep| {
                let played = self.progress.get(&ep.url).copied().unwrap_or(0.0);
                format!("{}|{}|{}|{:.0}|{}|{}|{}|{}", ep.title, ep.date,
                    ep.duration, played, self.played.contains(&ep.url),
                    self.downloads.get(&ep.url)
                        .map(|p| std::path::Path::new(p).exists()).unwrap_or(false),
                    self.player.current.as_deref() == Some(ep.url.as_str()),
                    self.player.paused)
            }).collect();
            // v0.0.60 Discover fingerprint: mode, query field,
            // results (with subscribed state), status, scroll.
            let dir_fp = match &self.dir {
                Some(s) => {
                    let rows: Vec<String> = s.results.iter().map(|d| {
                        format!("{}|{}|{}|{}", d.title, d.feed_url,
                            already_subscribed(&self.subs, &d.feed_url),
                            artwork_path(&d.artwork_url).exists())
                    }).collect();
                    format!("{}|{}|{}|{}", s.term, s.fetched_at, s.from_cache, rows.join(";"))
                }
                None => String::new(),
            };
            let content = (self.subs.is_empty(),
                self.selected_feed.map(|i| i as i64).unwrap_or(-1),
                self.selected_feed.and_then(|i| self.subs.get(i))
                    .map(|s| s.title.clone()).unwrap_or_default(),
                self.f_search.clone(), self.f_search_c, self.focus == 2,
                self.scroll, eps.join(";"), self.status.clone(),
                self.player.backend, self.discover,
                self.dir_query.clone(), self.dir_query_c, self.focus == 3,
                dir_fp, self.dir_status.clone(), self.dir_scroll,
                self.scrollbar_shown(&m), self.dir_scrollbar_shown(&m),
                self.feed_loading());
            specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).bool(content.0).i64(content.1).str(&content.2)
                    .str(&content.3).u64(content.4 as u64).bool(content.5)
                    .bool(caret && content.5).i32(content.6).str(&content.7)
                    .str(&content.8).bool(content.9).bool(content.10)
                    .str(&content.11).u64(content.12 as u64).bool(content.13)
                    .bool(caret && content.13).str(&content.14)
                    .str(&content.15).i32(content.16).bool(content.17)
                    .bool(content.18).bool(content.19);
            }));
        }
        {
            let b = Bounds::new(0, (h - bar_h(&m)).max(0), w, bar_h(&m).min(h));
            let ctl = self.ctl_fp(b);
            let now = match &self.player.current {
                Some(url) => episodes.iter().find(|e| &e.url == url)
                    .map(|e| e.title.clone()).unwrap_or_else(|| url.clone()),
                None => "Nothing playing".to_string(),
            };
            let (pos, dur) = self.player.position();
            // v0.0.63: while seek-dragging the bar + clock
            // preview the drag target.
            let shown_pos = match self.seek_drag {
                Some(f) if dur > 0.0 => f * dur,
                _ => pos,
            };
            let frac = if dur > 0.0 { (shown_pos / dur).clamp(0.0, 1.0) } else { 0.0 };
            let bar = (now, self.player.current.is_some(), fmt_t(shown_pos),
                fmt_t(dur), ((w - 2 * m.spacing_xl) as f64 * frac) as i32,
                self.player.speed, self.player.paused, self.player.backend,
                self.seek_drag.map(|f| (f * 1000.0) as i32).unwrap_or(-1),
                self.vol_drag.unwrap_or(self.player.volume));
            specs.push(base(4, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&bar.0).bool(bar.1).str(&bar.2).str(&bar.3)
                    .i32(bar.4).f64(bar.5).bool(bar.6).bool(bar.7).i32(bar.8).i32(bar.9);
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
        let episodes = self.episodes_for_draw();
        self.hits.clear();
        {
            markhor_render::set(&ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            // Sidebar: subscriptions + add-feed.
            // v0.0.190: clamp inside the window (a
            // sidebar token wider than the window
            // painted past the edge, ex past w).
            let sw = sidebar_w(&m).clamp(0, w.max(0));
            markhor_render::set(&ctx, t.colors.c(&t.colors.surface));
            ctx.rectangle(0.0, 0.0, sw as f64, h as f64);
            let _ = ctx.fill();
            // v0.0.60 Discover row (directory search), above the
            // subscriptions; feed rows keep their geometry.
            {
                let dh = m.list_row_height;
                // Selected sidebar rows carry their labels:
                // filled pair, never raw accent + white
                // (dark blue 3.65:1, yellow 1.4:1).
                let (row_fill, row_ink) = t.colors.accent_pair();
                if self.discover {
                    markhor_render::fill_rounded(&ctx, 8.0, 10.0, pane_text_w(sw, 16) as f64, dh as f64, m.selection_radius, row_fill);
                }
                let col = if self.discover { row_ink } else { t.colors.c(&t.colors.text) };
                markhor_render::draw_text_box_vcenter(&ctx, 16.0, 10.0, pane_text_w(sw, 28) as f64, dh as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, col, "Discover", false);
                self.hits.push(8, 10, pane_text_w(sw, 16), dh, "discover");
            }
            let mut y = SUB_TOP;
            if self.subs.is_empty() {
                // 2026-12-30: an empty sidebar says what
                // belongs here instead of blank space.
                markhor_render::draw_text_box(&ctx, 16.0, y as f64, pane_text_w(sw, 32) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "LIBRARY", false);
                markhor_render::draw_text_multiline(&ctx, 16.0, (y + 24) as f64, pane_text_w(sw, 32) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "No subscriptions yet. Discover a podcast or add a feed below.", 3, false);
            }
            let (row_fill, row_ink) = t.colors.accent_pair();
            for (i, sub) in self.subs.iter().enumerate().skip(self.scroll_sub.max(0) as usize) {
                if !self.discover && self.selected_feed == Some(i) {
                    markhor_render::fill_rounded(&ctx, 8.0, y as f64 - 4.0, pane_text_w(sw, 16) as f64, 40.0, m.selection_radius, row_fill);
                }
                let col = if !self.discover && self.selected_feed == Some(i) { row_ink } else { t.colors.c(&t.colors.text) };
                markhor_render::draw_text_box_vcenter(&ctx, 16.0, (y - 4) as f64, pane_text_w(sw, 28) as f64, 40.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, col, &sub.title, false);
                self.hits.push(8, y - 4, pane_text_w(sw, 16), 40, &format!("feed:{}", i));
                y += sub_row_pitch(&m);
                if y > h - SUB_BOTTOM_GAP {
                    break;
                }
            }
            // v0.0.75 sidebar scrollbar thumb (shared
            // geometry with the press hit-test), painted
            // over the rows only while shown.
            if self.sidebar_scrollbar_shown(&m) {
                if let Some(sb) = sub_scrollbar(sw, h, self.subs.len(), self.scroll_sub, &self.theme.metrics) {
                    markhor_render::fill_rounded(
                        &ctx,
                        sb.track_x as f64,
                        sb.thumb_y as f64,
                        6.0,
                        sb.thumb_h as f64,
                        m.radius_xs,
                        t.colors.c(&t.colors.text_secondary).with_alpha(0.7),
                    );
                }
            }
            // Sidebar bottom controls sit ABOVE the player bar
            // (bar top = h-64): they used to be at h-76/h-40,
            // inside the bar's band, so the field was cut by the
            // bar's divider and the buttons collided with the
            // bar's title (v0.0.10 screenshot audit).
            // S13-214: at large text "Add Feed" +
            // "Unsubscribe" do not fit the sidebar side by
            // side; they stack (the field moves up) instead
            // of ellipsising to "Add F\u{2026} Unsubs\u{2026}".
            let add_nat0 = markhor_appkit::button_width(&ctx, "Add Feed", &m);
            let unsub_nat0 = markhor_appkit::button_width(&ctx, "Unsubscribe", &m);
            let stack = self.selected_feed.is_some()
                && add_nat0 + m.spacing_sm + unsub_nat0 > pane_text_w(sw, 24);
            let stack_h = if stack { m.button_height + m.spacing_sm } else { 0 };
            // Grouped add-feed card behind field + buttons.
            markhor_render::fill_rounded(&ctx, 8.0, (h - bar_h(&m) - 84 - stack_h) as f64, pane_text_w(sw, 16) as f64, (80 + stack_h) as f64, 12.0, t.colors.c(&t.colors.background).with_alpha(0.65));
            markhor_appkit::text_field(&ctx, &mut self.hits, 12, h - bar_h(&m) - 76 - stack_h, pane_text_w(sw, 24), &self.url_text, self.url_c, self.focus == 1, "Feed URL (https://\u{2026})", "field:url", &m, &t);
            // v0.0.49: measured widths ("Unsubscribe"
            // ellipsised at the guessed 106).
            // v0.0.190: the row is bounded inside
            // the sidebar (measured widths ran past
            // it at large text / small token).
            let add_nat = markhor_appkit::button_width(&ctx, "Add Feed", &m);
            let unsub_nat = markhor_appkit::button_width(&ctx, "Unsubscribe", &m);
            let side_btns = if self.selected_feed.is_some() {
                markhor_appkit::bounded_button_row(
                    &[add_nat, unsub_nat], pane_text_w(sw, 24), &m)
            } else {
                markhor_appkit::bounded_button_row(
                    &[add_nat], pane_text_w(sw, 24), &m)
            };
            let add_w = side_btns[0];
            if stack {
                markhor_appkit::button(&ctx, &mut self.hits, 12, h - bar_h(&m) - 40 - stack_h, pane_text_w(sw, 24), "Add Feed", false, "addfeed", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, 12, h - bar_h(&m) - 40, pane_text_w(sw, 24), "Unsubscribe", false, "unsub", &m, &t);
            } else {
                markhor_appkit::button(&ctx, &mut self.hits, 12, h - bar_h(&m) - 40, add_w, "Add Feed", false, "addfeed", &m, &t);
                if self.selected_feed.is_some() {
                    markhor_appkit::button(&ctx, &mut self.hits, 12 + add_w + m.spacing_sm, h - bar_h(&m) - 40, side_btns[1], "Unsubscribe", false, "unsub", &m, &t);
                }
            }
            // Episodes / Discover.
            // v0.0.190: pane-bounded empty states
            // (podcasts_empty_geom; 600 box exact
            // at 920, centred on the pane).
            let eg = podcasts_empty_geom(w, sw, &m);
            let ex = eg.ex;
            let header = header_geom(w, ex,
                markhor_appkit::button_width(&ctx, "Refresh", &m), &m);
            let player_g = player_geom(w,
                markhor_appkit::button_width(&ctx, "Speed 1.5×", &m),
                markhor_appkit::button_width(&ctx, "Resume", &m),
                markhor_appkit::button_width(&ctx, "Stop", &m), &m);
            {
                let log = format!(
                    "w={} title_max={} clock_max={} vol_x={} vol_w={} speed_x={} speed_w={} pause_x={} pause_w={} stop_x={} stop_w={}",
                    w, player_g.title_max, player_g.clock_max,
                    player_g.vol_x, player_g.vol_w,
                    player_g.speed_x, player_g.speed_w,
                    player_g.pause_x, player_g.pause_w,
                    player_g.stop_x, player_g.stop_w);
                if log != self.player_log {
                    println!("PODCASTS_PLAYER {}", log);
                    self.player_log = log;
                }
            }
            let empty_shown = self.discover
                || self.subs.is_empty()
                || self.selected_feed.is_none()
                || episodes.is_empty();
            if empty_shown {
                let log = format!(
                    "ex={} pw={} cx={} w={} search_x={} search_w={} refresh_x={} refresh_w={} title_max={} vol_x={} vol_w={} speed_x={} speed_w={} pause_w={} stop_w={} player_title_max={} add_w={}",
                    eg.ex, eg.pw, eg.cx, eg.w,
                    header.search_x, header.search_w,
                    header.refresh_x, header.refresh_w,
                    header.title_max,
                    player_g.vol_x, player_g.vol_w,
                    player_g.speed_x, player_g.speed_w,
                    player_g.pause_w, player_g.stop_w,
                    player_g.title_max, add_w);
                if log != self.empty_log {
                    println!("PODCASTS_EMPTY {}", log);
                    self.empty_log = log;
                }
            }
            if self.discover {
                self.draw_discover(&ctx, &m, &t, ex);
            } else if self.subs.is_empty() {
                markhor_appkit::empty_state_w(&ctx, &mut self.icons, "podcasts", "No Subscriptions Yet", "Use Discover to search the podcast directory, or paste a podcast RSS feed URL below. Nothing is preloaded.", eg.cx as f64, h as f64 / 2.0 - 30.0, eg.w as f64, &m, &t);
            } else if self.selected_feed.is_none() {
                markhor_appkit::empty_state_w(&ctx, &mut self.icons, "podcasts", "Choose a Subscription", "Select a feed on the left to see its episodes.", eg.cx as f64, h as f64 / 2.0 - 30.0, eg.w as f64, &m, &t);
            } else {
                let title = self.selected_feed.and_then(|i| self.subs.get(i)).map(|s| s.title.clone()).unwrap_or_default();
                // v0.0.172: bounded — a long feed title
                // ellipsises clear of the search field
                // (x = w - 356) instead of running under it.
                markhor_appkit::heading_box(&ctx, ex, 16, header.title_max, &m, &t, &title);
                markhor_appkit::text_field(&ctx, &mut self.hits, header.search_x, 12, header.search_w, &self.f_search, self.f_search_c, self.focus == 2, "Search episodes", "field:search", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, header.refresh_x, 13, header.refresh_w, "Refresh", false, "refresh", &m, &t);
                if episodes.is_empty() && self.feed_loading() {
                    // v0.0.164 honest loading state: the
                    // shell is painted, the fetch is in
                    // flight, no episodes are invented.
                    // R220: skeleton rows read as a list
                    // arriving (shared loading paint).
                    markhor_render::draw_text_box(&ctx, ex as f64, (LIST_TOP + 4) as f64, eg.w as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Loading Episodes\u{2026}", false);
                    for i in 0..6 {
                        let ry = LIST_TOP + 40 + i * 56;
                        if ry + 52 > h - 48 { break; }
                        markhor_appkit::draw_skeleton_row(&ctx, ex as f64, ry as f64, eg.w as f64, &t);
                    }
                } else if episodes.is_empty() {
                    if let Some(err) = self.selected_feed.and_then(|i| self.subs.get(i)).and_then(|s| self.feed_errors.get(&s.url)).cloned() {
                        markhor_appkit::empty_state_w(&ctx, &mut self.icons, "podcasts", "Couldn't Load Feed", &err, eg.cx as f64, h as f64 / 2.0 - 30.0, eg.w as f64, &m, &t);
                    }
                }
                let mut ey = LIST_TOP;
                for (i, ep) in episodes.iter().enumerate().skip(self.scroll.max(0) as usize) {
                    let played = self.progress.get(&ep.url).copied().unwrap_or(0.0);
                    let is_current = self.player.current.as_deref() == Some(ep.url.as_str());
                    // v0.0.190: Play grows to its
                    // measured label (90 floor, right
                    // edge exact); row text bounds
                    // clear of it, widths clamp at 0.
                    let play_w = 90.max(markhor_appkit::button_width(&ctx, "Pause", &m))
                        .min(pane_text_w(w, ex));
                    let play_x = w - 28 - play_w;
                    let row_text_w = (play_x - m.spacing_md - ex).max(0);
                    if is_current {
                        markhor_render::fill_rounded(&ctx, (ex - 8) as f64, ey as f64 - 4.0, pane_text_w(w - ex, 12) as f64, (m.card_row_height - 16) as f64, m.selection_radius, t.colors.c(&t.colors.surface));
                    }
                    // S13-214: two real line bands. The title
                    // band used to be list_row_height-8 tall
                    // with the date fixed at +18, so at large
                    // text the date painted through the title.
                    let title_h = (m.font_size * m.line_height_factor).ceil() as i32;
                    let sub_h = (m.small_font_size * m.line_height_factor).ceil() as i32;
                    markhor_render::draw_text_box_vcenter(&ctx, ex as f64, (ey - 2) as f64, row_text_w as f64, title_h as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &ep.title, false);
                    let mut sub = ep.date.chars().take(16).collect::<String>();
                    if ep.duration > 0.0 {
                        sub += &format!(" · {}", fmt_t(ep.duration));
                    }
                    if self.played.contains(&ep.url) {
                        sub += " · ✓ played";
                    } else if played > 5.0 {
                        sub += &format!(" · resume at {}", fmt_t(played));
                    }
                    if self.downloads.get(&ep.url).map(|p| std::path::Path::new(p).exists()).unwrap_or(false) {
                        sub += " · downloaded";
                    }
                    markhor_render::draw_text_box_vcenter(&ctx, ex as f64, (ey - 2 + title_h) as f64, row_text_w as f64, sub_h as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &sub, false);
                    if ep.duration > 0.0 && played > 0.0 {
                        let frac = (played / ep.duration).clamp(0.0, 1.0);
                        let bar_y = ey - 2 + title_h + sub_h + 2;
                        markhor_render::fill_rounded(&ctx, ex as f64, bar_y as f64,
                            row_text_w as f64, 4.0, 2.0,
                            t.colors.c(&t.colors.border).with_alpha(0.5));
                        markhor_render::fill_rounded(&ctx, ex as f64, bar_y as f64,
                            row_text_w as f64 * frac, 4.0, 2.0,
                            t.colors.c(&t.colors.accent));
                    }
                    self.hits.push(ex - 8, ey - 4, pane_text_w(w - ex, 12), m.card_row_height - 16, &format!("eprow:{}", i));
                    markhor_appkit::button(&ctx, &mut self.hits, play_x, ey, play_w, if is_current && !self.player.paused { "Pause" } else { "Play" }, true, &format!("play:{}", i), &m, &t); // R65 play-first: episode Play is the primary action
                    ey += list_row_pitch(&m);
                    if ey > h - LIST_BOTTOM_GAP {
                        break;
                    }
                }
                // v0.0.74 episode-list scrollbar thumb
                // (shared geometry with the press
                // hit-test), painted over the rows only
                // while shown.
                if self.scrollbar_shown(&m) {
                    if let Some(sb) = list_scrollbar(w, h, episodes.len(), self.scroll, &self.theme.metrics) {
                        markhor_render::fill_rounded(
                            &ctx,
                            sb.track_x as f64,
                            sb.thumb_y as f64,
                            6.0,
                            sb.thumb_h as f64,
                            m.radius_xs,
                            t.colors.c(&t.colors.text_secondary).with_alpha(0.7),
                        );
                    }
                }
            }
            // Download progress + cancel, sleep timer (above bar).
            if let Some((title, progress, _)) = &self.download_job {
                let frac = *progress.lock().unwrap();
                let dy = h - bar_h(&m) - 44;
                markhor_render::draw_text_box(&ctx, 24.0, dy as f64,
                    (w - 220).max(80) as f64, &m.font_family, m.small_font_size,
                    markhor_render::Weight::Normal, t.colors.c(&t.colors.text),
                    &format!("Downloading {} — {:.0}%", title, frac * 100.0), false);
                markhor_render::fill_rounded(&ctx, 24.0, (dy + 20) as f64,
                    (w - 220).max(80) as f64, 6.0, 3.0,
                    t.colors.c(&t.colors.border).with_alpha(0.5));
                markhor_render::fill_rounded(&ctx, 24.0, (dy + 20) as f64,
                    (w - 220).max(80) as f64 * frac, 6.0, 3.0,
                    t.colors.c(&t.colors.accent));
                markhor_appkit::button(&ctx, &mut self.hits, w - 180, dy, 156,
                    "Cancel Download", false, "download:cancel", &m, &t);
            }
            // Player bar.
            let by = h - bar_h(&m);
            markhor_render::set(&ctx, t.colors.c(&t.colors.border));
            ctx.rectangle(0.0, by as f64, w as f64, 1.0);
            let _ = ctx.fill();
            let now = match &self.player.current {
                Some(url) => episodes.iter().find(|e| &e.url == url).map(|e| e.title.clone()).unwrap_or_else(|| url.clone()),
                None => "Nothing playing".to_string(),
            };
            self.icons.draw_icon(&ctx, "podcasts", "", 16.0, (by + 6) as f64, 48.0);
            markhor_render::draw_text_box_vcenter(&ctx, 72.0, (by + 4) as f64, (player_g.title_max - 48).max(40) as f64, 24.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &now, false);
            let (pos, dur) = self.player.position();
            // v0.0.63: while seek-dragging the clock + bar
            // preview the drag target; the seek itself
            // happens once, on release.
            let shown_pos = match self.seek_drag {
                Some(f) if dur > 0.0 => f * dur,
                _ => pos,
            };
            if self.player.current.is_some() {
                markhor_render::draw_text_box_vcenter(&ctx, 72.0, (by + 28) as f64, player_g.clock_max as f64, 18.0, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("{} / -{}", fmt_t(shown_pos), fmt_t((dur - shown_pos).max(0.0))), false);
            }
            // Seek bar across the bar's lower half (track
            // geometry from the spacing_xl token).
            let frac = match self.seek_drag {
                Some(f) => f,
                None if dur > 0.0 => (pos / dur).clamp(0.0, 1.0),
                None => 0.0,
            };
            let sx = m.spacing_xl;
            let swd = pane_text_w(w, 2 * sx);
            markhor_render::fill_rounded(&ctx, sx as f64, (h - 14) as f64, swd as f64, 6.0, m.radius_xs, t.colors.c(&t.colors.border).with_alpha(0.5));
            if frac > 0.0 {
                markhor_render::fill_rounded(&ctx, sx as f64, (h - 14) as f64, swd as f64 * frac, 6.0, m.radius_xs, t.colors.c(&t.colors.accent));
            }
            if self.player.current.is_some() {
                self.hits.push_kind(sx, h - 22, swd, 20, "seek", markhor_appkit::HitKind::DividerV);
            }
            // v0.0.49: Speed measured at its widest label
            // ("Speed 1.5×" ellipsised at the guessed 96);
            // the group stays right-aligned.
            // v0.0.190: player_geom bounds the group
            // inside the window (Stop measured, 86
            // floor); the volume label ellipsises
            // inside the slider width.
            let speed_label = format!("Speed {}×", self.player.speed);
            let shown_vol = self.vol_drag.unwrap_or(self.player.volume);
            self.vol_slider_x = player_g.vol_x;
            markhor_render::draw_text_box(&ctx, player_g.vol_x as f64, (by + 6) as f64, (player_g.speed_x - m.spacing_xs - player_g.vol_x).max(0) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("Volume {}%", shown_vol), false);
            let mut vol_m = m.clone();
            vol_m.volume_slider_width = player_g.vol_w;
            markhor_appkit::volume_slider(&ctx, &mut self.hits, player_g.vol_x, by + 20, shown_vol, &vol_m, &t);
            if player_g.vol_x > 300 {
                let sleep_text = match self.sleep_deadline {
                    Some(d) => format!("Sleep {}",
                        fmt_t(d.saturating_duration_since(std::time::Instant::now())
                            .as_secs_f64())),
                    None => sleep_label(self.sleep_minutes),
                };
                markhor_appkit::button(&ctx, &mut self.hits,
                    player_g.vol_x - 158, by + 10, 150, &sleep_text,
                    self.sleep_minutes != 0, "sleep", &m, &t);
            }
            // Transport controls are honestly disabled
            // when nothing is playing.
            let idle = self.player.current.is_none();
            let dis = markhor_appkit::ControlState { disabled: idle, ..Default::default() };
            markhor_appkit::button_state(&ctx, &mut self.hits, player_g.speed_x, by + 10, player_g.speed_w, &speed_label, false, "speed", dis, &m, &t);
            // R54: bar always offers Play (owner: no play
            // option) — replay last episode when idle.
            let can_replay = idle && self.last_episode.is_some();
            let dis_play = markhor_appkit::ControlState { disabled: idle && !can_replay, ..Default::default() };
            markhor_appkit::button_state(&ctx, &mut self.hits, player_g.pause_x, by + 10, player_g.pause_w, if can_replay { "Play" } else if self.player.paused { "Resume" } else { "Pause" }, can_replay || !idle, "pause", dis_play, &m, &t); // R65 transport is primary
            markhor_appkit::button_state(&ctx, &mut self.hits, player_g.stop_x, by + 10, player_g.stop_w, "Stop", false, "stop", dis, &m, &t);
            if !self.player.backend {
                markhor_render::draw_text_box(&ctx, 24.0, (by + 32) as f64, player_g.clock_max.max(player_g.title_max) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, markhor_theme::Rgba::rgb("#ff453a"), "No player backend — install ffmpeg (ffplay) for playback", false);
            } else if !self.status.is_empty() && !self.discover {
                // Discover has its own status line; a feed-fetch
                // error from the library must not leak into it.
                // v0.0.117: boxed status line (was unbounded
                // draw_text; a long feed URL in the fetch-error
                // line ran past the edge).
                let sx = sw + 28;
                let (line_w, _) = markhor_render::text_size(&ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &self.status);
                let status_max = lib_status_max_w(w, sx, m.spacing_lg);
                let status_log = format!("line_w={} max_w={} x={} w={} chars={}",
                    line_w.round() as i32, status_max.round() as i32, sx, w,
                    self.status.chars().count());
                if !self.lib_status_log.contains(&status_log) {
                    println!("PODCASTS_LIB_STATUS {}", status_log);
                    self.lib_status_log.push(status_log);
                }
                markhor_render::draw_text_box(&ctx, sx as f64, (h - 84) as f64, status_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.status, false);
            }
            markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        }
    }

    /// v0.0.60 Discover pane: directory search field + Search
    /// button, honest status line (source + age), result rows
    /// with artwork tile / title / author · genre · episode
    /// count, and a Subscribe button per row (disabled
    /// "Subscribed" once in the library). All geometry from
    /// theme tokens (podcasts_* + spacing/row tokens).
    fn draw_discover(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, ex: i32) {
        let (w, h) = (self.w, self.h);
        // v0.0.190: heading bounded to the pane;
        // the field/Search row shrinks inside it
        // (the 80 px field floor pushed Search
        // past the edge at degenerate widths;
        // exact while the row fits, incl. narrow
        // 700 at font_size 17).
        let eg = podcasts_empty_geom(w, ex - 28, m);
        markhor_appkit::heading_box(ctx, ex, 16, eg.pw, m, t, "Discover");
        let search_nat = markhor_appkit::button_width(ctx, "Search", m);
        let dir_row = markhor_appkit::bounded_button_row(
            &[m.podcasts_search_field_width, search_nat], eg.pw, m);
        let (field_w, search_w) = (dir_row[0], dir_row[1]);
        markhor_appkit::text_field(ctx, &mut self.hits, ex, 52, field_w, &self.dir_query, self.dir_query_c, self.focus == 3, "Search podcasts", "field:dirsearch", m, t);
        markhor_appkit::button(ctx, &mut self.hits, ex + field_w + m.spacing_sm, 53, search_w, "Search", !self.dir_query.trim().is_empty(), "dirsearch", m, t); // R65 accent once a term is typed
        let status = if self.dir_status.is_empty() {
            match &self.dir {
                Some(s) => format!(
                    "Cached results for \"{}\" from {} — search again to refresh",
                    s.term,
                    fmt_age(s.fetched_at, markhor_appkit::now_unix())
                ),
                None => "Search by title, author or topic \u{2014} no account needed.".to_string(),
            }
        } else {
            self.dir_status.clone()
        };
        // v0.0.116: boxed status line (was unbounded
        // draw_text; a long search term in the
        // cached-results line ran past the edge).
        let (line_w, _) = markhor_render::text_size(ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &status);
        let status_max = dir_status_max_w(w, ex, m.spacing_lg);
        let status_log = format!("line_w={} max_w={} x={} w={} chars={}",
            line_w.round() as i32, status_max.round() as i32, ex, w,
            status.chars().count());
        if !self.dir_status_log.contains(&status_log) {
            println!("PODCASTS_DIR_STATUS {}", status_log);
            self.dir_status_log.push(status_log);
        }
        markhor_render::draw_text_box(ctx, ex as f64, 90.0, status_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &status, false);
        let results: Vec<DirResult> = self.dir.as_ref().map(|s| s.results.clone()).unwrap_or_default();
        if results.is_empty() {
            let (title, body) = if self.dir.is_some() {
                ("No Results", "Try a different search term.")
            } else {
                ("Find Podcasts", "Search by title, author or topic, then subscribe.")
            };
            markhor_appkit::empty_state_w(ctx, &mut self.icons, "podcasts", title, body, eg.cx as f64, h as f64 / 2.0 + 20.0, eg.w as f64, m, t);
            return;
        }
        let row_h = m.podcasts_result_row_height;
        let art = m.podcasts_artwork_size.min(row_h).min(eg.pw);
        // v0.0.190: Subscribe bounded inside the
        // pane (measured width ran left of ex at
        // degenerate widths).
        let sub_w = markhor_appkit::button_width(ctx, "Subscribed", m).min(eg.pw);
        let mut ry = 116;
        for (i, d) in results.iter().enumerate().skip(self.dir_scroll.max(0) as usize) {
            if ry + row_h > h - 84 {
                break;
            }
            // Artwork tile (cached file when fetched, else a
            // placeholder tile with the title initial).
            let ax = ex as f64;
            let ay = (ry + (row_h - art) / 2) as f64;
            let drawn = if d.artwork_url.is_empty() {
                false
            } else {
                let path = artwork_path(&d.artwork_url);
                if path.exists() {
                    match markhor_appkit::load_image_cached(&path, art * 2) {
                        Some(img) => {
                            let (iw, ih) = (img.width() as f64, img.height() as f64);
                            if iw > 0.0 && ih > 0.0 {
                                let _ = ctx.save();
                                markhor_render::rounded_rect(ctx, ax, ay, art as f64, art as f64, m.radius_md);
                                ctx.clip();
                                // r100fix1: cover-crop, never stretch.
                                let sc = (art as f64 / iw)
                                    .max(art as f64 / ih);
                                ctx.translate(ax + (art as f64 - iw * sc) / 2.0,
                                              ay + (art as f64 - ih * sc) / 2.0);
                                ctx.scale(sc, sc);
                                let _ = ctx.set_source_surface(&img, 0.0, 0.0);
                                let _ = ctx.paint();
                                let _ = ctx.restore();
                                true
                            } else {
                                false
                            }
                        }
                        None => false,
                    }
                } else {
                    false
                }
            };
            if !drawn {
                markhor_render::fill_rounded(ctx, ax, ay, art as f64, art as f64, m.radius_md, t.colors.c(&t.colors.surface));
                let initial: String = d.title.chars().take(1).collect();
                markhor_render::draw_text_box_vcenter(ctx, ax, ay, art as f64, art as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), &initial, true);
            }
            let tx = ex + art + m.spacing_md;
            let btn_x = w - m.spacing_lg - sub_w;
            let text_w = (btn_x - m.spacing_md - tx).max(0) as f64;
            markhor_render::draw_text_box_vcenter(ctx, tx as f64, (ry + 4) as f64, text_w, 22.0, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &d.title, false);
            let mut sub = d.author.clone();
            if !d.genre.is_empty() {
                if !sub.is_empty() { sub += " · "; }
                sub += &d.genre;
            }
            if d.episodes > 0 {
                if !sub.is_empty() { sub += " · "; }
                sub += &format!("{} episodes", d.episodes);
            }
            if d.updated.len() >= 10 {
                if !sub.is_empty() { sub += " · "; }
                sub += &format!("updated {}", &d.updated[..10]);
            }
            markhor_render::draw_text_box_vcenter(ctx, tx as f64, (ry + 28) as f64, text_w, 18.0, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &sub, false);
            let subscribed = already_subscribed(&self.subs, &d.feed_url);
            markhor_appkit::button_state(
                ctx,
                &mut self.hits,
                btn_x,
                ry + (row_h - m.button_height) / 2,
                sub_w,
                if subscribed { "Subscribed" } else { "Subscribe" },
                false,
                &format!("dirsub:{}", i),
                markhor_appkit::ControlState { disabled: subscribed, ..Default::default() },
                m,
                t,
            );
            ry += row_h + m.spacing_sm;
        }
        // v0.0.76 Discover scrollbar thumb (shared
        // appkit math, one geometry helper for paint +
        // hit-test), only while shown per
        // scrollbar_visibility.
        if self.dir_scrollbar_shown(m) {
            if let Some(sb) = dir_scrollbar(w, h, row_h, m.spacing_sm,
                results.len(), self.dir_scroll) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64,
                    markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                    t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
    }

    fn act(&mut self, action: &str) {
        if action == "about" {
            markhor_core::apps::launch(&["markhor-settings".into(), "--about-app".into(), "markhor-podcasts".into()]);
            return;
        }
        if action.starts_with("edit:") {
            self.edit_action(action);
        } else if let Some(i) = action.strip_prefix("feed:") {
            self.selected_feed = i.parse().ok();
            self.discover = false;
            self.feed_cache.clear();
            self.feed_errors.clear();
            self.status.clear();
        } else if action == "discover" {
            self.discover = true;
            println!("PODCASTS_DISCOVER");
        } else if action == "field:dirsearch" {
            self.discover = true;
            self.focus = 3;
        } else if action == "dirsearch" {
            self.discover = true;
            self.run_directory_search();
        } else if let Some(i) = action.strip_prefix("dirsub:") {
            if let Some(d) = i
                .parse::<usize>()
                .ok()
                .and_then(|i| self.dir.as_ref().and_then(|s| s.results.get(i).cloned()))
            {
                // Completion (poll_fetch) selects the new
                // subscription so leaving Discover lands
                // on its episodes.
                self.dir_status = self.subscribe_url(&d.feed_url, true);
            }
        } else if action == "field:url" {
            self.focus = 1;
        } else if action == "field:search" {
            if self.selected_feed.is_some() {
                self.discover = false;
            }
            self.focus = 2;
        } else if action == "refresh" {
            // v0.0.164: refresh refetches on the worker;
            // the loading state shows until it lands.
            self.feed_cache.clear();
            self.feed_errors.clear();
            let _ = self.episodes_all();
            println!("PODCASTS_REFRESH_START");
            self.status = if self.feed_loading() {
                "Refreshing…".into()
            } else {
                "Nothing to refresh".into()
            };
        } else if action == "speed" {
            let speeds = [0.75, 1.0, 1.25, 1.5, 2.0];
            let cur = speeds.iter().position(|x| (x - self.player.speed).abs() < 0.01).unwrap_or(1);
            self.player.speed = speeds[(cur + 1) % speeds.len()];
            self.save();
            println!("PODCASTS_SPEED speed={}", self.player.speed);
            self.status = format!("Playback speed {}×", self.player.speed);
            if let Some(url) = self.player.current.clone() {
                let (pos, _) = self.player.position();
                let ep = Episode { url: url.clone(), ..Default::default() };
                self.play_episode_preserving_pause(&ep, pos);
            }
        } else if action == "vol:+" || action == "vol:-" {
            let d = if action == "vol:+" { 10 } else { -10 };
            self.set_volume(self.player.volume + d);
            return;
        } else if action == "seek:back" || action == "seek:fwd" {
            if let Some(url) = self.player.current.clone() {
                let (pos, dur) = self.player.position();
                let target = (pos + if action == "seek:fwd" { 30.0 } else { -30.0 }).clamp(0.0, dur.max(0.0));
                let ep = Episode { url, ..Default::default() };
                self.play_episode_preserving_pause(&ep, target);
            }
        } else if action == "download-first" {
            if let Some(ep) = self.episodes().first().cloned() {
                self.menu_ep = Some(ep);
                self.pods_menu_action("ctx:download");
                return;
            }
        } else if action == "addfeed" {
            let url = self.url_text.trim().to_string();
            if url.is_empty() {
                self.status = "Paste a feed URL first".into();
            } else {
                // Completion (poll_fetch) selects the new
                // subscription and clears the field.
                self.status = self.subscribe_url(&url, false);
            }
        } else if action == "unsub" {
            if let Some(i) = self.selected_feed.take() {
                if i < self.subs.len() {
                    let gone = self.subs.remove(i);
                    if self.player.current.is_some() {
                        self.save_progress_now();
                        self.player.stop();
                    }
                    let _ = gone;
                    self.save();
                    self.status = "Unsubscribed".into();
                }
            }
        } else if let Some(i) = action.strip_prefix("play:") {
            let episodes = self.episodes();
            if let Some(ep) = i.parse::<usize>().ok().and_then(|i| episodes.get(i)) {
                if self.player.current.as_deref() == Some(ep.url.as_str()) {
                    self.player.toggle_pause();
                } else {
                    self.save_progress_now();
                    let resume = self.progress.get(&ep.url).copied().unwrap_or(0.0);
                    let ep = ep.clone();
                    self.play_episode(&ep, resume);
                }
            }
        } else if action == "sleep" {
            self.sleep_minutes = sleep_next(self.sleep_minutes);
            self.sleep_deadline = if self.sleep_minutes > 0 {
                Some(std::time::Instant::now()
                    + std::time::Duration::from_secs(self.sleep_minutes as u64 * 60))
            } else {
                None
            };
            self.status = sleep_label(self.sleep_minutes);
            println!("PODCASTS_SLEEP minutes={}", self.sleep_minutes);
        } else if action == "download:cancel" {
            if let Some((_, _, pid)) = &self.download_job {
                if let Some(pid) = *pid.lock().unwrap() {
                    let _ = Command::new("kill")
                        .args([&pid.to_string()]).status();
                }
                self.status = "Cancelling download…".into();
                println!("PODCASTS_DOWNLOAD_CANCEL");
            }
        } else if action == "pause" {
            if self.player.current.is_none() {
                if let Some(ep) = self.last_episode.clone() {
                    self.play_episode(&ep, 0.0); // R54 replay
                }
            } else {
                self.player.toggle_pause();
            }
        } else if action == "stop" {
            self.save_progress_now();
            self.player.stop();
        }
        self.draw();
    }

    fn edit_action(&mut self, action: &str) {
        let (text, cursor) = match self.focus {
            1 => (&mut self.url_text, &mut self.url_c),
            2 => (&mut self.f_search, &mut self.f_search_c),
            3 => (&mut self.dir_query, &mut self.dir_query_c),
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
                        println!("FOCUS app=podcasts action={}", a);
                        if kind == markhor_appkit::HitKind::TextField { self.act(&a); } else { self.focus = 0; self.draw(); }
                    }
                    markhor_appkit::FocusKey::Activate(a) => {
                        println!("CONTROL_ACTIVATE app=podcasts action={}", a);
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
                    'f' => {
                        if self.discover { self.focus = 3; } else { self.focus = 2; }
                        self.draw();
                    }
                    'r' => self.act("refresh"),
                    'a' => { self.edit_action("edit:select-all"); self.draw(); }
                    'c' => { self.edit_action("edit:copy"); self.draw(); }
                    'x' => { self.edit_action("edit:cut"); self.draw(); }
                    'v' => { self.edit_action("edit:paste"); self.draw(); }
                    'q' => { self.save_progress_now(); self.player.stop(); std::process::exit(0); }
                    _ => {}
                }
            }
            return;
        }
        if self.focus != 0 {
            if key == markhor_appkit::Key::Enter {
                if self.focus == 1 {
                    self.act("addfeed");
                } else if self.focus == 3 {
                    self.act("dirsearch");
                } else {
                    self.focus = 0;
                    self.draw();
                }
                return;
            }
            if key == markhor_appkit::Key::Escape {
                self.focus = 0;
                self.draw();
                return;
            }
            self.edit_anchor = None;
            let changed = match self.focus {
                1 => markhor_appkit::edit_line(&mut self.url_text, &mut self.url_c, &key),
                3 => markhor_appkit::edit_line(&mut self.dir_query, &mut self.dir_query_c, &key),
                _ => markhor_appkit::edit_line(&mut self.f_search, &mut self.f_search_c, &key),
            };
            if changed {
                self.scroll = 0;
                self.draw();
            }
            return;
        }
        match key {
            markhor_appkit::Key::Char(' ') => self.act("pause"),
            markhor_appkit::Key::Right => self.act("seek:fwd"),
            markhor_appkit::Key::Left => self.act("seek:back"),
            _ => {}
        }
    }
}


/// 2026-12-20 audit S13-214: at 520x380 (and 640x420) with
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
    (mix(680, 1120), mix(520, 650))
}

fn window_size() -> markhor_appkit::WindowSize {
    let (mw, mh) = window_min();
    markhor_appkit::WindowSize::new(mw, mh)
}

/// S13-173/214 class: sidebar grows with text size
/// (fixed token ellipsised Favourites/collections at 20 pt).
fn sidebar_w(m: &markhor_theme::Metrics) -> i32 {
    m.podcasts_sidebar_width + (m.font_size - 11.0).max(0.0) as i32 * 8
}

fn bar_h(m: &markhor_theme::Metrics) -> i32 { 64 + (m.font_size-11.0).max(0.0) as i32 * 3 }
fn main() {
    // Stop the media child on WM_DELETE (appkit).
    markhor_appkit::manual_close();
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 3 && args[1] == "--add-feed" {
        match fetch_feed(&args[2]) {
            Ok((title, episodes)) => {
                let mut st = load_store();
                if !st.subs.iter().any(|s| s.url == args[2]) {
                    st.subs.push(Sub { title: title.clone(), url: args[2].clone() });
                    save_store(&st);
                }
                println!("PODCASTS_FEED_OK title=\"{}\" episodes={}", title, episodes.len());
            }
            Err(e) => println!("PODCASTS_FEED_FAIL {}", e),
        }
        return;
    }
    if args.len() == 3 && args[1] == "--episodes" {
        match fetch_feed(&args[2]) {
            Ok((_, episodes)) => {
                for ep in &episodes {
                    println!("{} | {}", ep.title, ep.url);
                }
                println!("PODCASTS_EPISODES_OK count={}", episodes.len());
            }
            Err(e) => println!("PODCASTS_EPISODES_FAIL {}", e),
        }
        return;
    }
    // v0.0.60 directory search + subscribe-by-feedUrl (the
    // Discover GUI's CLI parity; same code paths).
    if args.len() >= 3 && args[1] == "--directory-search" {
        let term = args[2..].join(" ");
        let limit = LiveTheme::new().metrics.podcasts_search_limit;
        match search_directory_cached(&term, limit) {
            Ok(s) => {
                for d in &s.results {
                    println!(
                        "PODCASTS_DIRECTORY_RESULT title=\"{}\" author=\"{}\" genre=\"{}\" episodes={} feed={}",
                        d.title, d.author, d.genre, d.episodes, d.feed_url
                    );
                }
                println!(
                    "PODCASTS_DIRECTORY_OK term=\"{}\" results={} skipped={} cached={}",
                    s.term,
                    s.results.len(),
                    s.skipped,
                    s.from_cache as u8
                );
            }
            Err(e) => {
                println!("PODCASTS_DIRECTORY_FAIL {}", e);
                std::process::exit(1);
            }
        }
        return;
    }
    if args.len() == 3 && args[1] == "--subscribe" {
        let mut st = load_store();
        if already_subscribed(&st.subs, &args[2]) {
            println!("PODCASTS_SUBSCRIBE_OK already=1 url={}", args[2]);
            return;
        }
        match fetch_feed(&args[2]) {
            Ok((title, episodes)) => {
                st.subs.push(Sub { title: title.clone(), url: args[2].clone() });
                save_store(&st);
                println!(
                    "PODCASTS_SUBSCRIBE_OK already=0 title=\"{}\" episodes={} url={}",
                    title,
                    episodes.len(),
                    args[2]
                );
            }
            Err(e) => {
                println!("PODCASTS_SUBSCRIBE_FAIL {}", e);
                std::process::exit(1);
            }
        }
        return;
    }
    // More headless hooks: download / mark played / speed /
    // refresh / search against a feed URL.
    if args.len() >= 3 && args[1].starts_with("--") {
        let mut st = load_store();
        match args[1].as_str() {
            "--download-episode" if args.len() == 4 => {
                match fetch_feed(&args[2]) {
                    Ok((_, eps)) => {
                        let idx: usize = args[3].parse().unwrap_or(0);
                        if let Some(ep) = eps.get(idx) {
                            match download_episode(ep) {
                                Ok(path) => {
                                    st.downloads.insert(ep.url.clone(), path.to_string_lossy().to_string());
                                    save_store(&st);
                                    println!("PODCASTS_DOWNLOAD_OK path={}", path.to_string_lossy());
                                }
                                Err(e) => println!("PODCASTS_DOWNLOAD_FAIL {}", e),
                            }
                        }
                    }
                    Err(e) => println!("PODCASTS_DOWNLOAD_FAIL {}", e),
                }
                return;
            }
            "--delete-download" if args.len() == 3 => {
                if let Some(path) = st.downloads.remove(&args[2]) {
                    let _ = std::fs::remove_file(&path);
                    save_store(&st);
                    println!("PODCASTS_DOWNLOAD_DELETED path={}", path);
                }
                return;
            }
            "--mark-played" if args.len() == 3 => {
                if !st.played.contains(&args[2]) {
                    st.played.push(args[2].clone());
                }
                st.progress.remove(&args[2]);
                save_store(&st);
                println!("PODCASTS_PLAYED_OK url={}", args[2]);
                return;
            }
            "--set-volume" if args.len() == 3 => {
                match args[2].parse::<i32>() {
                    Ok(v) => {
                        st.volume = v.clamp(0, 100);
                        save_store(&st);
                        println!("PODCASTS_VOLUME volume={}", st.volume);
                    }
                    Err(_) => {
                        println!("PODCASTS_VOLUME_FAIL bad volume {:?}", args[2]);
                        std::process::exit(1);
                    }
                }
                return;
            }
            "--set-speed" if args.len() == 3 => {
                st.speed = args[2].parse::<f64>().unwrap_or(1.0).clamp(0.5, 2.0);
                save_store(&st);
                println!("PODCASTS_SPEED speed={}", st.speed);
                return;
            }
            "--refresh" if args.len() == 3 => {
                match fetch_feed(&args[2]) {
                    Ok((title, eps)) => println!("PODCASTS_REFRESH_OK title=\"{}\" episodes={}", title, eps.len()),
                    Err(e) => println!("PODCASTS_REFRESH_FAIL {}", e),
                }
                return;
            }
            "--search" if args.len() == 4 => {
                match fetch_feed(&args[2]) {
                    Ok((_, eps)) => {
                        let q = args[3].to_lowercase();
                        let hits: Vec<_> = eps.iter().filter(|e| e.title.to_lowercase().contains(&q)).collect();
                        for e in &hits {
                            println!("PODCASTS_SEARCH_HIT {}", e.title);
                        }
                        println!("PODCASTS_SEARCH_OK hits={}", hits.len());
                    }
                    Err(e) => println!("PODCASTS_SEARCH_FAIL {}", e),
                }
                return;
            }
            _ => {}
        }
    }
    // v0.0.164 first-paint clock: window open + first
    // draw must not wait on any feed fetch.
    let paint_t0 = std::time::Instant::now();
    let (conn, win, w, h) = markhor_appkit::open_window_sized("markhor-podcasts", "Podcasts", "MARKHOR_PODCASTS_GEOMETRY", (130, 80, 880, 600), window_size());
    let (fetch_tx, fetch_rx) = std::sync::mpsc::channel::<FetchMsg>();
    let theme = LiveTheme::new();
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let store = load_store();
    let count = store.subs.len();
    let mut app = Pods {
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
        scroll_sub: 0,
        sub_sb_drag: None,
        last_sub_scroll: std::time::Instant::now(),
        subs: store.subs,
        progress: store.progress,
        downloads: store.downloads,
        played: store.played,
        selected_feed: if count > 0 { Some(0) } else { None },
        feed_cache: std::collections::HashMap::new(),
        fetch_tx,
        fetch_rx,
        feed_pending: std::collections::HashSet::new(),
        feed_errors: std::collections::HashMap::new(),
        dir_pending_term: None,
        url_text: String::new(),
        url_c: 0,
        f_search: String::new(),
        f_search_c: 0,
        // R65: first run lands in Discover with the
        // search field focused — type, Enter, subscribe.
        focus: if count == 0 { 3 } else { 0 },
        // First run (no subscriptions) opens on Discover;
        // last search restored from the disk cache, labelled.
        discover: count == 0,
        dir_query: String::new(),
        dir_query_c: 0,
        dir: load_directory_cache(),
        dir_status: String::new(),
        dir_scroll: 0,
        dir_sb_drag: None,
        last_dir_scroll: std::time::Instant::now(),
        dir_status_log: Vec::new(),
        empty_log: String::new(),
        player_log: String::new(),
        lib_status_log: Vec::new(),
        edit_anchor: None,
        player: { let mut pl = Player::new(); pl.speed = store.speed; pl.volume = store.volume; pl },
        seek_drag: None,
        vol_drag: None,
        vol_slider_x: 0,
        last_saved_pos: 0.0,
        status: String::new(),
        menu,
        clip,
        menu_ep: None,
        up_next: Vec::new(),
        last_episode: None,
        scene: markhor_render::scene::Scene::new(),
        hits_painted: false,
        download_job: None,
        sleep_minutes: 0,
        sleep_deadline: None,
    };
    app.draw();
    println!("PODCASTS_FIRST_PAINT ms={} loading={}",
        paint_t0.elapsed().as_millis(), app.feed_loading() as u8);
        // Item N5: publish the global-menu tree to the panel.
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![
            ("Add Feed".into(), "addfeed".into()),
            ("Refresh Feeds".into(), "refresh".into()),
            ("Download Episode".into(), "download-first".into()),
            ("-".into(), "-".into()),
            ("Unsubscribe".into(), "unsub".into()),
        ]),
        ("Edit".into(), vec![
            ("Cut".into(), "edit:cut".into()),
            ("Copy".into(), "edit:copy".into()),
            ("Paste".into(), "edit:paste".into()),
            ("-".into(), "-".into()),
            ("Select All".into(), "edit:select-all".into()),
        ]),
        ("View".into(), vec![
            ("Discover Podcasts".into(), "discover".into()),
            ("Search Episodes".into(), "field:search".into()),
        ]),
        ("Playback".into(), vec![
            ("Pause/Resume".into(), "pause".into()),
            ("Stop".into(), "stop".into()),
            ("-".into(), "-".into()),
            ("Seek Forward 30s".into(), "seek:fwd".into()),
            ("Seek Back 30s".into(), "seek:back".into()),
            ("Playback Speed".into(), "speed".into()),
            ("Sleep Timer".into(), "sleep".into()),
            ("Cancel Download".into(), "download:cancel".into()),
            ("Volume Up".into(), "vol:+".into()),
            ("Volume Down".into(), "vol:-".into()),
        ]),
        ("Help".into(), vec![("About Podcasts".into(), "about".into())]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
println!("PODCASTS_READY feeds={} vol_x={}", count, app.vol_slider_x);
    markhor_core::log("markhor-podcasts", "PODCASTS_READY");
    loop {
        // v0.0.164: land finished fetches and repaint.
        if app.poll_fetch() {
            app.draw();
        }
        if app.download_job.is_some() {
            app.draw();
        }
        if let Some(deadline) = app.sleep_deadline {
            if std::time::Instant::now() >= deadline {
                app.sleep_deadline = None;
                app.sleep_minutes = 0;
                if app.player.current.is_some() && !app.player.paused {
                    app.save_progress_now();
                    app.player.toggle_pause();
                }
                app.status = "Sleep timer: playback paused".into();
                println!("PODCASTS_SLEEP_FIRED");
                app.draw();
            }
        }
        if app.theme.poll() {
            { let (mw, mh) = window_min();
              markhor_appkit::set_size_hints(&app.conn, app.win, window_size());
              if app.w < mw || app.h < mh { let _ = app.conn.configure_window(app.win, &x11rb::protocol::xproto::ConfigureWindowAux::new().width(app.w.max(mw) as u32).height(app.h.max(mh) as u32)); } }
            app.icons.set_theme(&app.theme.theme.icon_theme.clone());
            app.draw();
        }
        // Playback housekeeping: persist progress ~every 5 s of
        // movement; notice natural episode end.
        if app.player.current.is_some() {
            let cur = app.player.current.clone();
            if app.player.finished() {
                let ran = app.player.started_at.map(|t| t.elapsed().as_secs_f64()).unwrap_or(99.0);
                let (pos, dur) = app.player.position();
                if playback_failed(app.player.last_exit_ok, ran, pos, dur) {
                    // R127: keep progress, do not mark played,
                    // do not advance the queue.
                    app.status = "Playback failed \u{2014} no audio output or unsupported codec".into();
                    println!("PODCASTS_PLAYBACK_FAILED ran={:.2} pos={:.1} dur={:.1} ok={}", ran, pos, dur, app.player.last_exit_ok);
                    app.draw();
                } else {
                // Episode played to the end: clear its progress so
                // it restarts next time, and persist that.
                if let Some(url) = cur {
                    app.progress.remove(&url);
                    if !app.played.contains(&url) {
                        app.played.push(url);
                    }
                }
                app.save();
                *app.player.state.lock().unwrap() = (0.0, 0.0); // R54 end reset
                if app.up_next.is_empty() { app.status = "Finished \u{2014} press Play to replay".into(); }
                if app.sleep_minutes == -1 {
                    app.sleep_minutes = 0;
                    app.status = "Sleep timer: episode finished, not advancing".into();
                    println!("PODCASTS_SLEEP_FIRED episode_end=1");
                    app.up_next.clear();
                }
                // Item I3: a queued Play Next episode starts now.
                if !app.up_next.is_empty() {
                    let next = app.up_next.remove(0);
                    println!("PODCASTS_PLAY_NEXT_CONSUMED url={}", next.url);
                    app.play_episode(&next, 0.0);
                }
                app.draw();
                }
            } else {
                let (pos, _) = app.player.position();
                if (pos - app.last_saved_pos).abs() >= 5.0 {
                    app.save_progress_now();
                    app.draw();
                }
            }
        }
        let Some(event) = markhor_appkit::poll_event(&app.conn) else {
            if markhor_appkit::take_close_request().is_some() {
                app.save_progress_now(); app.player.stop();
                println!("WM_DELETE_CLOSE app=podcasts");
                std::process::exit(0);
            }
            continue;
        };
        app.clip.handle_event(&app.conn, &event);
        if app.menu.is_open() {
            match app.menu.handle_event(&app.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    app.pods_menu_action(&a);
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
                // v0.0.74: scrollbar thumb drag scrolls
                // live 1:1 (grab offset preserved, no jump).
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_scroll = std::time::Instant::now();
                    if next != app.scroll {
                        app.scroll = next;
                        println!("PODCASTS_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                // v0.0.75: sidebar thumb drag, same live
                // 1:1 pattern as the episode list.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.sub_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_sub_scroll = std::time::Instant::now();
                    if next != app.scroll_sub {
                        app.scroll_sub = next;
                        println!("PODCASTS_SUB_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                // v0.0.76: Discover thumb drag, same live
                // 1:1 pattern as the other lists.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.dir_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_dir_scroll = std::time::Instant::now();
                    if next != app.dir_scroll {
                        app.dir_scroll = next;
                        println!("PODCASTS_DIR_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                // v0.0.63/64: live drag previews (no commit).
                if app.vol_drag.is_some() {
                    let v = app.volume_at(e.event_x as i32);
                    if app.vol_drag != Some(v) {
                        app.vol_drag = Some(v);
                        println!("PODCASTS_VOLUME_DRAG volume={}", v);
                        app.draw();
                    }
                } else if app.seek_drag.is_some() {
                    let frac = app.seek_frac(e.event_x as i32);
                    if app.seek_drag.map(|f| (f - frac).abs() > 0.001).unwrap_or(false) {
                        app.seek_drag = Some(frac);
                        println!("PODCASTS_SEEK_DRAG frac={:.3}", frac);
                        app.draw();
                    }
                }
            }
            Event::ButtonRelease(e) => {
                // v0.0.74: release ends the scrollbar drag
                // wherever the pointer is.
                if e.detail == 1 {
                    if let Some((_, _, _, _, max_off)) = app.sb_drag.take() {
                        app.last_scroll = std::time::Instant::now();
                        println!("PODCASTS_SB_DRAG_END offset={} max={}", app.scroll, max_off);
                        app.draw();
                    }
                }
                // v0.0.75: release ends the sidebar drag
                // wherever the pointer is.
                if e.detail == 1 {
                    if let Some((_, _, _, _, max_off)) = app.sub_sb_drag.take() {
                        app.last_sub_scroll = std::time::Instant::now();
                        println!("PODCASTS_SUB_SB_DRAG_END offset={} max={}", app.scroll_sub, max_off);
                        app.draw();
                    }
                }
                // v0.0.76: release ends the Discover drag
                // wherever the pointer is.
                if e.detail == 1 {
                    if let Some((_, _, _, _, max_off)) = app.dir_sb_drag.take() {
                        app.last_dir_scroll = std::time::Instant::now();
                        println!("PODCASTS_DIR_SB_DRAG_END offset={} max={}", app.dir_scroll, max_off);
                        app.draw();
                    }
                }
                // v0.0.63/64: commit a drag exactly once.
                if e.detail == 1 && app.vol_drag.take().is_some() {
                    let v = app.volume_at(e.event_x as i32);
                    app.set_volume(v);
                } else if e.detail == 1 && app.seek_drag.take().is_some() {
                    let frac = app.seek_frac(e.event_x as i32);
                    app.seek_to(frac);
                }
            }
            Event::ButtonPress(e) => {
                app.tracker.focused = None;
                if e.detail == 4 || e.detail == 5 {
                    // Wheel: 3 rows/notch, sidebar vs main list.
                    let d = markhor_appkit::wheel_delta(e.detail, 3.0, app.theme.metrics.scroll_factor());
                    if (e.event_x as i32) < sidebar_w(&app.theme.metrics) {
                        // v0.0.75: clamped at both ends (was
                        // clamped only at the top).
                        let max_off = (app.subs.len() as i32
                            - sub_visible_rows(app.h, &app.theme.metrics)).max(0);
                        app.scroll_sub = (app.scroll_sub + d).clamp(0, max_off);
                        app.last_sub_scroll = std::time::Instant::now();
                        println!("PODCASTS_SUB_SCROLL offset={} max={}", app.scroll_sub, max_off);
                    } else if app.discover {
                        // v0.0.76: clamped at both ends (was
                        // clamped only at the top).
                        let m = &app.theme.metrics;
                        let total = app.dir.as_ref().map(|s| s.results.len()).unwrap_or(0);
                        let max_off = (total as i32
                            - dir_visible_rows(app.h, m.podcasts_result_row_height, m.spacing_sm)).max(0);
                        app.dir_scroll = (app.dir_scroll + d).clamp(0, max_off);
                        app.last_dir_scroll = std::time::Instant::now();
                        println!("PODCASTS_DIR_SCROLL offset={} max={}", app.dir_scroll, max_off);
                    } else {
                        // v0.0.74: clamped at both ends (was
                        // clamped only at the top, so
                        // wheeling down ran past the end
                        // into a blank list).
                        let max_off = (app.episodes().len() as i32
                            - list_visible_rows(app.h, &app.theme.metrics)).max(0);
                        app.scroll = (app.scroll + d).clamp(0, max_off);
                        app.last_scroll = std::time::Instant::now();
                        println!("PODCASTS_SCROLL offset={} max={}", app.scroll, max_off);
                    }
                    app.draw();
                } else if e.detail == 3 {
                    if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                        let idx = action
                            .strip_prefix("eprow:")
                            .or_else(|| action.strip_prefix("play:"))
                            .and_then(|s| s.parse::<usize>().ok());
                        if let Some(i) = idx {
                            let episodes = app.episodes();
                            if let Some(ep) = episodes.get(i).cloned() {
                                app.open_ep_menu(ep, e.root_x as i32, e.root_y as i32);
                            }
                        }
                    }
                    app.draw();
                } else if e.detail == 1
                    && (app.sidebar_scrollbar_press(e.event_x as i32, e.event_y as i32)
                        || app.dir_scrollbar_press(e.event_x as i32, e.event_y as i32)
                        || app.list_scrollbar_press(e.event_x as i32, e.event_y as i32)) {
                    // v0.0.74/75/76: scrollbar gutters before row hits.
                } else if e.detail == 1 {
                    if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                        if action == "volume" {
                            let v = app.volume_at(e.event_x as i32);
                            app.vol_drag = Some(v);
                            println!("PODCASTS_VOLUME_DRAG volume={}", v);
                            app.draw();
                        } else if action == "seek" {
                            // v0.0.63: press starts a drag (a
                            // plain click is a zero-length
                            // drag and seeks on release).
                            if app.player.current.is_some()
                                && app.player.position().1 > 0.0 {
                                let frac = app.seek_frac(e.event_x as i32);
                                app.seek_drag = Some(frac);
                                println!("PODCASTS_SEEK_DRAG frac={:.3}", frac);
                                app.draw();
                            }
                        } else {
                            app.act(&action);
                        }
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
    fn r127_playback_failure_is_not_finished() {
        assert!(playback_failed(false, 30.0, 30.0, 30.0), "non-zero exit");
        assert!(playback_failed(true, 0.4, 0.0, 1800.0), "dies at once on a long episode");
        assert!(!playback_failed(true, 1800.0, 1799.0, 1800.0), "played to the end");
        assert!(!playback_failed(true, 0.4, 0.0, 2.0), "genuinely short episode");
    }

    #[test]
    fn r15_feed_amp_url_and_download_names() {
        let xml = "<rss><channel><title>Show</title><item><title>Ep 1</title>            <enclosure url=\"https://cdn.example.com/a.mp3?x=1&amp;y=2\" type=\"audio/mpeg\"/>            <itunes:duration>inf</itunes:duration></item>            <item><title>Ep 2</title><enclosure url='https://cdn.example.com/b.mp3'/></item>            </channel></rss>";
        let (_, eps) = parse_feed(xml);
        assert_eq!(eps.len(), 2);
        assert_eq!(eps[0].url, "https://cdn.example.com/a.mp3?x=1&y=2");
        assert_eq!(eps[0].duration, 0.0);
        assert_eq!(eps[1].url, "https://cdn.example.com/b.mp3");
        // Same title, different shows: distinct targets;
        // empty title: not a hidden ".mp3".
        let a = Episode { title: "Episode 1".into(), url: "https://a.example.com/1.mp3".into(), ..Default::default() };
        let b = Episode { title: "Episode 1".into(), url: "https://b.example.com/1.mp3".into(), ..Default::default() };
        assert_ne!(download_target(&a), download_target(&b));
        let c = Episode { title: "!!!".into(), url: "https://a.example.com/2.mp3".into(), ..Default::default() };
        assert!(download_target(&c).file_name().unwrap().to_string_lossy().starts_with("___-"));
        let d = Episode { title: String::new(), url: "https://a.example.com/3.mp3".into(), ..Default::default() };
        assert!(download_target(&d).file_name().unwrap().to_string_lossy().starts_with("episode-"));
    }

    // Fixture shaped like the real iTunes Search API response
    // (verified live 2026-12-12), incl. an entry with no
    // feedUrl and a duplicate feedUrl.
    const FIXTURE: &str = r#"{
      "resultCount": 4,
      "results": [
        {"collectionName": "The Rest Is History", "artistName": "Goalhanger",
         "feedUrl": "https://feeds.megaphone.fm/GLT4787413333",
         "artworkUrl100": "https://is1-ssl.mzstatic.com/image/thumb/x/100x100bb.jpg",
         "trackCount": 1033, "primaryGenreName": "History",
         "releaseDate": "2026-12-31T00:00:00Z"},
        {"collectionName": "No Feed Cast", "artistName": "Nobody",
         "trackCount": 3, "primaryGenreName": "Comedy"},
        {"collectionName": "Duplicate Cast", "artistName": "Copy",
         "feedUrl": "https://feeds.megaphone.fm/GLT4787413333",
         "trackCount": 1, "primaryGenreName": "History"},
        {"collectionName": "Sparse Cast", "feedUrl": "https://example.com/sparse.xml"}
      ]
    }"#;

    #[test]
    fn parse_directory_skips_missing_and_duplicate_feeds() {
        let (results, skipped) = parse_directory(FIXTURE).unwrap();
        assert_eq!(results.len(), 2);
        assert_eq!(skipped, 2);
        let first = &results[0];
        assert_eq!(first.title, "The Rest Is History");
        assert_eq!(first.author, "Goalhanger");
        assert_eq!(first.genre, "History");
        assert_eq!(first.episodes, 1033);
        assert_eq!(first.updated, "2026-12-31T00:00:00Z");
        assert!(first.artwork_url.ends_with("100x100bb.jpg"));
        // Sparse entry: optional fields default, never invented.
        let sparse = &results[1];
        assert_eq!(sparse.author, "");
        assert_eq!(sparse.episodes, 0);
        assert_eq!(sparse.artwork_url, "");
    }

    #[test]
    fn parse_directory_rejects_non_directory_bodies() {
        assert!(parse_directory("not json").is_err());
        assert!(parse_directory("{}").is_err());
        let (results, skipped) = parse_directory(r#"{"resultCount":0,"results":[]}"#).unwrap();
        assert!(results.is_empty());
        assert_eq!(skipped, 0);
    }

    #[test]
    fn directory_cache_round_trip() {
        let (results, skipped) = parse_directory(FIXTURE).unwrap();
        let search = DirSearch {
            term: "history".into(),
            fetched_at: 1_700_000_000,
            results,
            skipped,
            from_cache: false,
        };
        let back = parse_directory_cache(&directory_cache_json(&search)).unwrap();
        assert_eq!(back.term, "history");
        assert_eq!(back.fetched_at, 1_700_000_000);
        assert_eq!(back.skipped, 2);
        assert!(back.from_cache);
        assert_eq!(back.results, search.results);
        assert!(parse_directory_cache(&serde_json::Value::Null).is_none());
    }

    #[test]
    fn subscribe_dedupe_and_url_encoding() {
        let subs = vec![Sub { title: "A".into(), url: "https://x/feed.xml".into() }];
        assert!(already_subscribed(&subs, "https://x/feed.xml"));
        // v0.0.164 async fetch gate: start only when
        // uncached, not in flight, not failed.
        assert!(should_start_feed_fetch(false, false, false));
        assert!(!should_start_feed_fetch(true, false, false));
        assert!(!should_start_feed_fetch(false, true, false));
        assert!(!should_start_feed_fetch(false, false, true));
        assert!(!already_subscribed(&subs, "https://x/other.xml"));
        assert_eq!(url_encode("the rest is history"), "the%20rest%20is%20history");
        assert_eq!(url_encode("a+b&c=d"), "a%2Bb%26c%3Dd");
        assert_eq!(url_encode("plain-1_2.3~"), "plain-1_2.3~");
    }

    #[test]
    fn seek_drag_frac_math() {
        assert_eq!(seek_frac_at_x(24, 24, 872), 0.0);
        assert_eq!(seek_frac_at_x(896, 24, 872), 1.0);
        assert!((seek_frac_at_x(460, 24, 872) - 0.5).abs() < 0.001);
        assert_eq!(seek_frac_at_x(0, 24, 872), 0.0);
        assert_eq!(seek_frac_at_x(5000, 24, 872), 1.0);
        assert_eq!(seek_frac_at_x(24, 24, 0), 0.0);
    }

    #[test]
    fn fmt_age_labels() {
        let now = 1_700_000_000;
        assert_eq!(fmt_age(now - 10, now), "just now");
        assert_eq!(fmt_age(now - 300, now), "5 min ago");
        assert_eq!(fmt_age(now - 7200, now), "2 h ago");
        assert_eq!(fmt_age(now - 172_800, now), "2 d ago");
        assert_eq!(fmt_age(now + 60, now), "just now");
    }

    #[test]
    fn list_scrollbar_geometry_and_drag_math() {
        // 920x600 window: list top 64, 8 rows visible at
        // 54 px pitch, 28 episodes -> max offset 20 rows,
        // track 60..508, thumb h=128, page = 8 rows.
        assert_eq!(list_visible_rows(600, &markhor_theme::Metrics::default()), 8);
        assert!(list_scrollbar(920, 600, 8, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(list_scrollbar(920, 600, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = list_scrollbar(920, 600, 28, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (910, 60, 448));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (60, 128, 20, 8));
        // Grab at thumb centre (grab=64): no jump, half
        // travel (+160) lands at half the offset, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(124, 64, 60, 448, 128, 20), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(284, 64, 60, 448, 128, 20), 10);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 64, 60, 448, 128, 20), 20);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 64, 60, 448, 128, 20), 0);
        let end = list_scrollbar(920, 600, 28, 20, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 60 + 448);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(end.thumb_y + 64, 64, 60, 448, end.thumb_h, 20), 20);
        // Track click pages one viewport of rows, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(480, 60, 448, 0, 20, 8, false), 8);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(70, 60, 448, 10, 20, 8, false), 2);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(284, 60, 448, 0, 20, 8, true), 10);
    }

    #[test]
    fn sub_scrollbar_geometry_and_drag_math() {
        // 920x600 window, sidebar 250 (token): rows from
        // y=48 at 46 px pitch, 9 visible, 25 subscriptions
        // -> max offset 16 rows, track 44..454, thumb
        // h=147, page = 9 rows.
        assert_eq!(sub_visible_rows(600, &markhor_theme::Metrics::default()), 9);
        assert!(sub_scrollbar(250, 600, 9, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(sub_scrollbar(250, 600, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = sub_scrollbar(250, 600, 25, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (240, 44, 410));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (44, 147, 16, 9));
        // Grab at thumb centre (grab=73): no jump, half
        // travel (+131) lands at half the offset, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(117, 73, 44, 410, 147, 16), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(248, 73, 44, 410, 147, 16), 8);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 73, 44, 410, 147, 16), 16);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 73, 44, 410, 147, 16), 0);
        let end = sub_scrollbar(250, 600, 25, 16, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 44 + 410);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(end.thumb_y + 73, 73, 44, 410, end.thumb_h, 16), 16);
        // Track click pages one viewport of rows, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(444, 44, 410, 0, 16, 9, false), 9);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(54, 44, 410, 8, 16, 9, false), 0);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(249, 44, 410, 0, 16, 9, true), 8);
    }

    #[test]
    fn dir_status_bound_geometry() {
        // Default 920-wide window, ex=278 (sidebar 250
        // token + 28), spacing_lg=16: status line
        // ellipsises into 626, ending at 904, 16 before
        // the window edge.
        assert_eq!(dir_status_max_w(920, 278, 16), 626.0);
        assert_eq!(278.0 + dir_status_max_w(920, 278, 16), 904.0);
        // Degenerate widths clamp at zero, never
        // negative.
        assert_eq!(dir_status_max_w(294, 278, 16), 0.0);
        assert_eq!(dir_status_max_w(200, 278, 16), 0.0);
    }

    #[test]
    fn lib_status_bound_geometry() {
        // Default 920-wide window, x=278 (sidebar 250
        // token + 28), spacing_lg=16: status line
        // ellipsises into 626, ending at 904, 16 before
        // the window edge.
        assert_eq!(lib_status_max_w(920, 278, 16), 626.0);
        assert_eq!(278.0 + lib_status_max_w(920, 278, 16), 904.0);
        // Degenerate widths clamp at zero, never
        // negative.
        assert_eq!(lib_status_max_w(294, 278, 16), 0.0);
        assert_eq!(lib_status_max_w(200, 278, 16), 0.0);
    }

    #[test]
    fn dir_scrollbar_geometry_and_drag_math() {
        // 920x600 window, result rows 58 px (token) + 8
        // gap from y=116: 6 visible, 22 results -> max
        // offset 16 rows, track 112..512, thumb h=109,
        // page = 6 rows.
        assert_eq!(dir_visible_rows(600, 58, 8), 6);
        assert!(dir_scrollbar(920, 600, 58, 8, 6, 0).is_none());
        assert!(dir_scrollbar(920, 600, 58, 8, 0, 0).is_none());
        let sb = dir_scrollbar(920, 600, 58, 8, 22, 0).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (910, 112, 400));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (112, 109, 16, 6));
        // Grab at thumb centre (grab=54): no jump, half
        // travel (+145) lands at half the offset, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(166, 54, 112, 400, 109, 16), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(311, 54, 112, 400, 109, 16), 8);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 54, 112, 400, 109, 16), 16);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 54, 112, 400, 109, 16), 0);
        let end = dir_scrollbar(920, 600, 58, 8, 22, 16).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 112 + 400);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(end.thumb_y + 54, 54, 112, 400, end.thumb_h, 16), 16);
        // Track click pages one viewport of rows, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(502, 112, 400, 0, 16, 6, false), 6);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(122, 112, 400, 8, 16, 6, false), 2);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(312, 112, 400, 0, 16, 6, true), 8);
    }

    #[test]
    fn podcasts_empty_and_neighbour_geometry() {
        let m = markhor_theme::Metrics::default();
        // Default 920 wide, sidebar 250: pane
        // 278..904, cx 591, 600 box exact (library
        // centre +6, Discover -8, width exact).
        let g = podcasts_empty_geom(920, 250, &m);
        assert_eq!((g.ex, g.pw, g.cx, g.w), (278, 626, 591, 600));
        assert_eq!((g.cx - g.w / 2, g.cx + g.w / 2), (291, 891));
        // Narrow 700: pane-bounded 406 box.
        let g = podcasts_empty_geom(700, 250, &m);
        assert_eq!((g.ex, g.pw, g.cx, g.w), (278, 406, 481, 406));
        assert_eq!((g.cx - g.w / 2, g.cx + g.w / 2), (278, 684));
        // Header exact at 920 and narrow 700
        // (Refresh natural 70 < 122 floor).
        let hd = header_geom(920, 278, 70, &m);
        assert_eq!((hd.search_x, hd.search_w, hd.refresh_x, hd.refresh_w),
                   (564, 210, 784, 122));
        assert_eq!(hd.title_max, 278);
        let hd = header_geom(700, 278, 70, &m);
        assert_eq!((hd.search_x, hd.refresh_x, hd.refresh_w), (344, 564, 122));
        assert_eq!(hd.title_max, 58);
        // Degenerate header shrinks inside the pane.
        let hd = header_geom(400, 278, 70, &m);
        assert!(hd.search_x >= 278 && hd.refresh_x + hd.refresh_w <= 400);
        assert_eq!(hd.title_max, 0);
        // Player exact at 920 (speed 95, pause 75,
        // stop 55 naturals): group ends at 896,
        // title cap w-470=450 exact.
        let pg = player_geom(920, 95, 75, 55, &m);
        assert_eq!((pg.stop_x, pg.stop_w, pg.pause_w), (810, 86, 90));
        assert_eq!((pg.speed_x, pg.vol_x, pg.vol_w), (609, 481, 120));
        assert_eq!(pg.title_max, 450);
        assert_eq!(pg.clock_max, 300);
        // Narrow 700 / large labels: group inside
        // the window, title/clock clear of it.
        let pg = player_geom(700, 120, 100, 70, &m);
        assert!(pg.vol_x >= 24 && pg.stop_x + pg.stop_w == 676);
        assert!(24 + pg.title_max <= pg.vol_x - m.spacing_xs);
        assert!(24 + pg.clock_max <= pg.vol_x - m.spacing_xs);
        // Degenerate player group bounded; the
        // v0.0.201 reserve keeps the title at
        // the 80 px minimum even at 320.
        let pg = player_geom(320, 120, 100, 70, &m);
        assert!(pg.vol_x >= 24 && pg.stop_x + pg.stop_w <= 320);
        assert_eq!(pg.title_max, 80);
        // Invariant sweep: empty box inside pane,
        // header/player inside window.
        for w in (200..=1200).step_by(37) {
            let g = podcasts_empty_geom(w, 250.min(w), &m);
            assert!(g.w <= g.pw && g.cx - g.w / 2 >= g.ex
                && g.cx + g.w / 2 <= g.ex + g.pw, "w={w}");
            let hd = header_geom(w, g.ex, 90, &m);
            assert!(hd.search_x >= 0
                && hd.refresh_x + hd.refresh_w <= w, "w={w}");
            let pg = player_geom(w, 110, 95, 65, &m);
            assert!(pg.vol_x >= 0 && pg.stop_x + pg.stop_w <= w, "w={w}");
            assert!(pg.title_max >= 0 && pg.clock_max >= 0, "w={w}");
        }
        assert_eq!(pane_text_w(250, 28), 222);
        assert_eq!(pane_text_w(10, 28), 0);
    }

    #[test]
    fn podcasts_player_title_reserved_at_narrow() {
        // v0.0.201: at narrow 480 the title bound
        // was 10 px (0 at font_size 17) beside the
        // full-size group. Now below
        // podcasts_player_title_min_width (80) the
        // group shrinks proportionally right of
        // the reserved title/clock; exact at 920
        // and at the 550 boundary (title 80).
        let m = markhor_theme::Metrics::default();
        assert_eq!(m.podcasts_player_title_min_width, 80);
        let pg = player_geom(920, 94, 90, 86, &m);
        assert_eq!((pg.title_max, pg.clock_max, pg.vol_x, pg.vol_w,
                    pg.speed_w, pg.pause_w, pg.stop_w),
                   (450, 300, 482, 120, 94, 90, 86));
        let pg = player_geom(550, 94, 90, 86, &m);
        assert_eq!((pg.title_max, pg.vol_x, pg.vol_w, pg.speed_w),
                   (80, 112, 120, 94));
        // Narrow 480, default text: group
        // 100/79/74/71 right of the 80 title.
        let pg = player_geom(480, 94, 90, 86, &m);
        assert_eq!((pg.title_max, pg.clock_max, pg.vol_x, pg.vol_w,
                    pg.speed_x, pg.speed_w, pg.pause_x, pg.pause_w,
                    pg.stop_x, pg.stop_w),
                   (80, 80, 108, 100, 216, 79, 303, 74, 385, 71));
        // Narrow 480, font_size 17 naturals
        // (Speed 137, Resume 106): 87/99/76/62.
        let pg = player_geom(480, 137, 106, 86, &m);
        assert_eq!((pg.title_max, pg.clock_max, pg.vol_x, pg.vol_w,
                    pg.speed_x, pg.speed_w, pg.pause_x, pg.pause_w,
                    pg.stop_x, pg.stop_w),
                   (80, 80, 108, 87, 203, 99, 310, 76, 394, 62));
        // Invariant sweep: title/clock clear of
        // the group, group inside the window,
        // title at least the minimum from 480 up.
        for w in (200..=1200).step_by(13) {
            for (sp, pa) in [(94, 90), (137, 106)] {
                let pg = player_geom(w, sp, pa, 86, &m);
                assert!(24 + pg.title_max <= pg.vol_x - m.spacing_xs
                    || pg.title_max == 0, "w={w} {pg:?}");
                assert!(24 + pg.clock_max <= pg.vol_x - m.spacing_xs
                    || pg.clock_max == 0, "w={w} {pg:?}");
                assert!(pg.vol_x >= 0 && pg.stop_x + pg.stop_w <= w,
                    "w={w} {pg:?}");
                if w >= 480 {
                    assert!(pg.title_max >= 80, "w={w} {pg:?}");
                }
            }
        }
    }
    #[test]
    fn curl_progress_and_sleep_cycle() {
        assert!((parse_curl_progress("#### 42.5%").unwrap() - 0.425).abs() < 1e-9);
        assert_eq!(parse_curl_progress("no percent here"), None);
        assert!((parse_curl_progress("10% then 99.9%").unwrap() - 0.999).abs() < 1e-9);
        assert_eq!(sleep_next(0), 5);
        assert_eq!(sleep_next(60), -1);
        assert_eq!(sleep_next(-1), 0);
        assert_eq!(sleep_label(-1), "Sleep: Episode End");
    }

}
