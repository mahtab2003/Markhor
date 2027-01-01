// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-weather — Weather for Markhor (v0.0.8 ecosystem).
//!
//! Forecasts from Open-Meteo (no API key): geocoding search for
//! adding places, forecast fetch on a background thread. Locations
//! persist in ~/.config/markhor/weather.toml; the last good forecast
//! per place is cached in ~/.cache/markhor/weather-<place>.json, so
//! offline the app shows the cached data labelled with its age —
//! and with no cache it shows a designed offline state, never
//! invented numbers.
//!
//! v0.0.34: precipitation radar map (RainViewer public tiles,
//! no key, over OpenStreetMap base tiles — both cached on disk,
//! honest offline state) and severe-weather alerts where a real
//! free feed exists: the US National Weather Service
//! (api.weather.gov, no key) for US places. Open-Meteo has no
//! alert feed and there is no free global one, so outside NWS
//! coverage the app says so instead of inventing alerts.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

use markhor_appkit::{decode_key, edit_line, fmt_date, Hits, Key};
use markhor_theme::LiveTheme;

#[derive(Clone)]
struct Place {
    name: String,
    lat: f64,
    lon: f64,
}

fn config_path() -> PathBuf {
    markhor_core::config_file("weather.toml")
}

fn load_places() -> (Vec<Place>, bool) {
    let v = markhor_core::read_toml_json(&config_path());
    let mut out = Vec::new();
    if let Some(arr) = v.get("locations").and_then(|l| l.as_array()) {
        for l in arr {
            if let (Some(n), Some(lat), Some(lon)) = (
                l.get("name").and_then(|x| x.as_str()),
                l.get("lat").and_then(|x| x.as_f64()),
                l.get("lon").and_then(|x| x.as_f64()),
            ) {
                if lat.is_finite()
                    && lon.is_finite()
                    && (-90.0..=90.0).contains(&lat)
                    && (-180.0..=180.0).contains(&lon)
                    && !out.iter().any(|p: &Place| p.name == n && p.lat == lat && p.lon == lon)
                {
                    out.push(Place { name: n.to_string(), lat, lon });
                }
            }
        }
    }
    // No hard-coded home city (2026-12-19 audit: every fresh
    // profile opened on the same baked-in city). No location
    // until the user adds one — the empty state says so. IP
    // geolocation was rejected: it phones a third party with
    // the user's address and is wrong on VPNs.
    let fahrenheit = v.get("fahrenheit").and_then(|x| x.as_bool()).unwrap_or(false);
    (out, fahrenheit)
}

fn save_places(places: &[Place], fahrenheit: bool) {
    let v = serde_json::json!({
        "locations": places.iter().map(|p| serde_json::json!({"name": p.name, "lat": p.lat, "lon": p.lon})).collect::<Vec<_>>(),
        "fahrenheit": fahrenheit,
    });
    let _ = markhor_core::write_toml_json(&config_path(), &v);
}

fn place_slug(place: &Place) -> String {
    // Shared with the Weather widget reader (R25).
    markhor_core::weather_cache_slug(&place.name, place.lat, place.lon)
}

fn cache_path(place: &Place) -> PathBuf {
    let dir = markhor_core::home_dir().join(".cache/markhor");
    let _ = std::fs::create_dir_all(&dir);
    dir.join(format!("weather-{}.json", place_slug(place)))
}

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

fn http_get(url: &str) -> Option<String> {
    let out = std::process::Command::new("curl")
        .args(["-fsS", "--max-time", "10", "--", url])
        .output()
        .ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        None
    }
}

fn fetch_forecast(place: &Place) -> Option<serde_json::Value> {
    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={}&longitude={}&current=temperature_2m,relative_humidity_2m,apparent_temperature,weather_code,wind_speed_10m,pressure_msl&hourly=temperature_2m,apparent_temperature,weather_code,precipitation_probability,precipitation,wind_speed_10m,relative_humidity_2m,is_day&daily=weather_code,temperature_2m_max,temperature_2m_min,sunrise,sunset,uv_index_max,precipitation_probability_max&forecast_days=10&timezone=auto",
        place.lat, place.lon
    );
    let text = http_get(&url)?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let mut wrapped = serde_json::json!({ "fetched_at": markhor_appkit::now_unix(), "data": v });
    let _ = &wrapped;
    markhor_appkit::save_json(&cache_path(place), &wrapped);
    Some(std::mem::take(wrapped.get_mut("data").unwrap()))
}

/// 2026-12-20 audit S13-188 (RELEASE BLOCKER): the action
/// dispatch matched `strip_prefix("place:")` before the
/// exact-match block, so "place:add" was swallowed, "add"
/// failed the usize parse, and Search / Enter / the menu
/// were all dead -- a fresh user could add NO location.
/// Only a NUMERIC suffix is a place selection.
fn place_index(action: &str) -> Option<usize> {
    action.strip_prefix("place:")?.parse::<usize>().ok()
}

fn geocode_multi(query: &str) -> Vec<Place> {
    // Percent-encode properly: unicode city names (Lahore
    // in Urdu script, São Paulo) went out raw / mangled.
    let url = format!("https://geocoding-api.open-meteo.com/v1/search?name={}&count=5", url_encode(query.trim()));
    let Some(text) = http_get(&url) else { return Vec::new() };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    v.get("results").and_then(|r| r.as_array()).map(|arr| arr.iter().filter_map(|r| Some(Place {
        name: format!("{}, {}", r.get("name")?.as_str()?, r.get("country").and_then(|c| c.as_str()).unwrap_or("")),
        lat: r.get("latitude")?.as_f64()?, lon: r.get("longitude")?.as_f64()?,
    })).collect()).unwrap_or_default()
}
#[allow(dead_code)]
fn geocode(query: &str) -> Option<Place> {
    let url = format!(
        "https://geocoding-api.open-meteo.com/v1/search?name={}&count=1",
        url_encode(query.trim())
    );
    let text = http_get(&url)?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let r = v.get("results")?.as_array()?.first()?;
    Some(Place {
        name: format!(
            "{}, {}",
            r.get("name")?.as_str()?,
            r.get("country").and_then(|c| c.as_str()).unwrap_or("")
        ),
        lat: r.get("latitude")?.as_f64()?,
        lon: r.get("longitude")?.as_f64()?,
    })
}

/// WMO weather code -> (label, icon in the vendored themes).
fn wmo(code: i64) -> (&'static str, &'static str) {
    match code {
        0 => ("Clear sky", "weather-clear"),
        1 => ("Mainly clear", "weather-few-clouds"),
        2 => ("Partly cloudy", "weather-few-clouds"),
        3 => ("Overcast", "weather-clouds"),
        45 | 48 => ("Fog", "weather-fog"),
        51 | 53 | 55 => ("Drizzle", "weather-showers"),
        56 | 57 => ("Freezing drizzle", "weather-freezing-rain"),
        61 | 63 | 65 => ("Rain", "weather-showers"),
        66 | 67 => ("Freezing rain", "weather-freezing-rain"),
        71 | 73 | 75 | 77 => ("Snow", "weather-snow"),
        80 | 81 | 82 => ("Rain showers", "weather-showers"),
        85 | 86 => ("Snow showers", "weather-snow"),
        95 => ("Thunderstorm", "weather-storm"),
        96 | 99 => ("Thunderstorm with hail", "weather-storm"),
        _ => ("—", "weather-few-clouds"),
    }
}

/// One hour of the hourly forecast, parsed from the Open-Meteo
/// `hourly` block. Optional fields are `None` when the source data
/// lacks them (e.g. a cache written before they were fetched) —
/// the UI shows an em dash for those, never an invented value.
#[derive(Clone, Debug, PartialEq)]
struct HourEntry {
    time: String,
    temp: f64,
    feels: Option<f64>,
    code: i64,
    precip_prob: Option<i64>,
    precip_mm: Option<f64>,
    wind: Option<f64>,
    humidity: Option<i64>,
}

/// Parse up to 24 hourly entries starting at the place's current
/// hour. The start is the entry whose "YYYY-MM-DDTHH" prefix
/// matches `current.time` — that timestamp is already in the
/// place's timezone (`timezone=auto`), so this is correct even
/// when the place is in a different timezone from this machine.
/// Only when `current.time` is absent do we fall back to the
/// local hour as an index (the old behaviour); a present but
/// unmatched `current.time` falls back to the first entry.
fn hourly_entries(data: &serde_json::Value) -> Vec<HourEntry> {
    let hourly = &data["hourly"];
    let Some(times) = hourly["time"].as_array() else { return Vec::new() };
    if times.is_empty() {
        return Vec::new();
    }
    let start = match data["current"]["time"].as_str() {
        Some(cur) => {
            let prefix = cur.get(..13);
            prefix
                .and_then(|p| times.iter().position(|t| t.as_str().and_then(|s| s.get(..13)) == Some(p)))
                .unwrap_or(0)
        }
        None => (markhor_appkit::now_local().h as usize).min(times.len()),
    };
    let f64_at = |key: &str, i: usize| hourly[key].as_array().and_then(|a| a.get(i)).and_then(|v| v.as_f64());
    let i64_at = |key: &str, i: usize| f64_at(key, i).map(|v| v.round() as i64);
    (start..times.len().min(start + 24))
        .filter_map(|i| {
            Some(HourEntry {
                time: times[i].as_str()?.to_string(),
                // R128: a null/missing temperature is no
                // data, not an invented 0 degrees.
                temp: f64_at("temperature_2m", i)?,
                feels: f64_at("apparent_temperature", i),
                code: i64_at("weather_code", i).unwrap_or(-1),
                precip_prob: i64_at("precipitation_probability", i),
                precip_mm: f64_at("precipitation", i),
                wind: f64_at("wind_speed_10m", i),
                humidity: i64_at("relative_humidity_2m", i),
            })
        })
        .collect()
}

/// How many hour cells fit in a main-pane width of `pw` on
/// the one spacing scale (owner verdict 2026-12-30: boxes
/// had no spacing — cells touched): 20px ‹ / › buttons, a
/// 12px gap after each button and between every cell card,
/// cells at least 64px wide.
fn hourly_capacity(pw: i32) -> usize {
    let avail = pw - 40 - 24;
    (((avail + 12) / 76).max(1)) as usize
}

/// Detail-card columns for a pane width: three across when
/// the pane can afford them beside the hero (each card
/// >= 128px, 16px gaps), two otherwise, none when narrow.
fn card_cols(pw: i32) -> i32 {
    if pw >= 680 { 3 } else if pw > 556 { 2 } else { 0 }
}


/// Slippy-map fractional tile coordinates for a place at zoom z
/// (the centre of the radar view is the place itself).
fn tile_xy(lat: f64, lon: f64, z: i32) -> (f64, f64) {
    let n = 2f64.powi(z);
    let x = (lon + 180.0) / 360.0 * n;
    let lat_r = lat.clamp(-85.05, 85.05).to_radians();
    let y = (1.0 - (lat_r.tan() + 1.0 / lat_r.cos()).ln() / std::f64::consts::PI) / 2.0 * n;
    (x, y)
}

/// Parse the RainViewer public index: (tile host, past frames
/// as (unix time, path) oldest first).
fn parse_rainviewer(v: &serde_json::Value) -> Option<(String, Vec<(i64, String)>)> {
    let host = v.get("host")?.as_str()?.to_string();
    // Host/frame come from a network response (and a cache
    // file): only an https host + absolute frame paths may
    // reach curl, never an option-shaped string.
    if !host.starts_with("https://") || host.chars().any(|c| c.is_whitespace()) {
        return None;
    }
    let frames: Vec<(i64, String)> = v
        .get("radar")?
        .get("past")?
        .as_array()?
        .iter()
        .filter_map(|f| {
            let path = f.get("path")?.as_str()?;
            if !path.starts_with('/') || path.contains("..") {
                return None;
            }
            Some((f.get("time")?.as_i64()?, path.to_string()))
        })
        .collect();
    if frames.is_empty() {
        None
    } else {
        Some((host, frames))
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Alert {
    event: String,
    headline: String,
    severity: String,
}

/// Does the free alert feed we have (US National Weather
/// Service) cover this place? Rough bounding boxes for CONUS,
/// Alaska, Hawaii and Puerto Rico; the API itself is the final
/// arbiter (a 400 there becomes the honest no-feed state).
fn nws_covers(lat: f64, lon: f64) -> bool {
    (18.0..=72.0).contains(&lat) && (-172.0..=-66.0).contains(&lon)
}

/// Parse an api.weather.gov alerts GeoJSON response.
fn parse_nws(v: &serde_json::Value) -> Vec<Alert> {
    v.get("features")
        .and_then(|f| f.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|f| {
                    let p = f.get("properties")?;
                    Some(Alert {
                        event: p.get("event")?.as_str()?.to_string(),
                        headline: p.get("headline").and_then(|h| h.as_str()).unwrap_or("").to_string(),
                        severity: p.get("severity").and_then(|h| h.as_str()).unwrap_or("").to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// "HH:MM UTC" label for a radar frame's unix time.
fn frame_time_label(unix: i64) -> String {
    let secs = unix.rem_euclid(86400);
    format!("{:02}:{:02} UTC", secs / 3600, (secs % 3600) / 60)
}

fn radar_cache_dir() -> PathBuf {
    let d = markhor_core::home_dir().join(".cache/markhor/weather-radar");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn frame_slug(path: &str) -> String {
    path.chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect()
}

/// Cached RainViewer index (host + frames + fetched_at), so the
/// radar still opens offline with the last known frames/tiles.
fn load_frames_cache() -> Option<(String, Vec<(i64, String)>, i64)> {
    let v = markhor_appkit::load_json(&radar_cache_dir().join("frames.json"));
    let host = v.get("host")?.as_str()?.to_string();
    let frames: Vec<(i64, String)> = v
        .get("frames")?
        .as_array()?
        .iter()
        .filter_map(|f| Some((f.get(0)?.as_i64()?, f.get(1)?.as_str()?.to_string())))
        .collect();
    if frames.is_empty() {
        return None;
    }
    Some((host, frames, v.get("fetched_at").and_then(|x| x.as_i64()).unwrap_or(0)))
}

fn fetch_frames() -> Option<(String, Vec<(i64, String)>)> {
    let text = http_get("https://api.rainviewer.com/public/weather-maps.json")?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let (host, frames) = parse_rainviewer(&v)?;
    let wrapped = serde_json::json!({
        "fetched_at": markhor_appkit::now_unix(),
        "host": host,
        "frames": frames.iter().map(|(t, p)| serde_json::json!([t, p])).collect::<Vec<_>>(),
    });
    markhor_appkit::save_json(&radar_cache_dir().join("frames.json"), &wrapped);
    // Prune cached tiles of frames that have aged out of the
    // index, so the radar cache cannot grow without bound.
    let keep: Vec<String> = frames.iter().map(|(_, p)| frame_slug(p)).collect();
    if let Ok(rd) = std::fs::read_dir(radar_cache_dir().join("radar")) {
        for e in rd.flatten() {
            if !keep.contains(&e.file_name().to_string_lossy().to_string()) {
                let _ = std::fs::remove_dir_all(e.path());
            }
        }
    }
    Some((host, frames))
}

#[derive(Clone, Debug, PartialEq)]
enum AlertsState {
    Unknown,
    Loading,
    List(Vec<Alert>),
    /// No free alert feed covers this place (named, not faked).
    NoFeed,
    Unavailable,
}

fn alerts_cache_path(place: &Place) -> PathBuf {
    radar_cache_dir().join(format!("alerts-{}.json", place_slug(place)))
}

/// Fetch NWS alerts for a place (US only). Returns None on
/// network/HTTP failure (incl. the API's 400 outside coverage,
/// which the caller distinguishes via nws_covers).
fn fetch_alerts(place: &Place) -> Option<Vec<Alert>> {
    let url = format!("https://api.weather.gov/alerts/active?point={:.4},{:.4}", place.lat, place.lon);
    let out = std::process::Command::new("curl")
        .args(["-fsS", "--max-time", "10", "-A", "Markhor markhor-weather", "--", &url])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(&String::from_utf8_lossy(&out.stdout)).ok()?;
    let alerts = parse_nws(&v);
    let wrapped = serde_json::json!({
        "fetched_at": markhor_appkit::now_unix(),
        "alerts": alerts.iter().map(|a| serde_json::json!({"event": a.event, "headline": a.headline, "severity": a.severity})).collect::<Vec<_>>(),
    });
    markhor_appkit::save_json(&alerts_cache_path(place), &wrapped);
    Some(alerts)
}

fn load_alerts_cache(place: &Place) -> Option<Vec<Alert>> {
    let v = markhor_appkit::load_json(&alerts_cache_path(place));
    let arr = v.get("alerts")?.as_array()?;
    Some(
        arr.iter()
            .filter_map(|a| {
                Some(Alert {
                    event: a.get("event")?.as_str()?.to_string(),
                    headline: a.get("headline").and_then(|h| h.as_str()).unwrap_or("").to_string(),
                    severity: a.get("severity").and_then(|h| h.as_str()).unwrap_or("").to_string(),
                })
            })
            .collect(),
    )
}

/// Radar tile identity: (is_radar_overlay, z, x, y, frame path).
type TileKey = (bool, i32, i32, i32, String);

enum RadarMsg {
    Frames(Option<(String, Vec<(i64, String)>)>),
    Tile(TileKey, bool),
    Alerts(usize, AlertsState),
}

enum FetchResult {
    Live(usize, serde_json::Value),
    Failed(usize),
}

struct Weather {
    conn: markhor_appkit::Conn,
    win: Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    places: Vec<Place>,
    selected: usize,
    data: Option<serde_json::Value>,
    data_from_cache: bool,
    loading: bool,
    rx: Receiver<FetchResult>,
    tx: Sender<FetchResult>,
    f_add: String,
    f_add_c: usize,
    focus_add: bool,
    status: String,
    // v0.0.122 last logged status-line geometries.
    status_log: Vec<String>,
    // v0.0.123 last logged alerts-strip line geometries.
    alerts_log: Vec<String>,
    // v0.0.124 last logged radar frame-label geometries.
    frame_log: Vec<String>,
    // v0.0.157 last logged weather-lines geometries.
    lines_log: Vec<String>,
    // v0.0.189 deduped empty-state geometry log.
    empty_log: String,
    // Item I1: context menu (place rows).
    menu: markhor_appkit::ContextMenu,
    menu_place: Option<usize>,
    fahrenheit: bool,
    // Hourly strip: first visible entry, selected entry (both
    // indices into hourly_entries), and whether the one-per-load
    // WEATHER_HOURLY line has been printed for the current data.
    hourly_offset: usize,
    hourly_selected: usize,
    hourly_printed: bool,
    // v0.0.86: 10-Day Forecast list scrollbar (row units).
    daily_scroll: i32,
    daily_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_daily_scroll: std::time::Instant,
    // v0.0.87: Locations sidebar list scrollbar (row units).
    places_scroll: i32,
    places_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_places_scroll: std::time::Instant,
    // v0.0.88: radar alerts strip scrollbar (row units).
    alerts_scroll: i32,
    alerts_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_alerts_scroll: std::time::Instant,
    results: Vec<Place>,
    clip: markhor_appkit::Clipboard,
    // v0.0.34 radar view.
    view_radar: bool,
    radar_zoom: i32, // 0 = theme token default, set on first open
    radar_host: String,
    radar_frames: Vec<(i64, String)>,
    radar_frame: usize,
    radar_loading: bool,
    radar_note: String,
    tiles: std::collections::HashMap<TileKey, Option<cairo::ImageSurface>>,
    tiles_pending: std::collections::HashSet<TileKey>,
    alerts: AlertsState,
    alerts_place: Option<usize>,
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
    rrx: Receiver<RadarMsg>,
    rtx: Sender<RadarMsg>,
}

/// v0.0.86 10-Day Forecast list scrollbar. Audit: daily
/// rows were painted from y=372 at a 24 px pitch and
/// truncated at the fold — 8 of 10 days reachable in the
/// default 900x600 window, days 9-10 unreachable by any
/// means (no offset, no wheel, no thumb) without resizing
/// taller, unlike macOS. The list now genuinely scrolls
/// in row units with the shared appkit scrollbar math,
/// one geometry helper shared by painting and the press
/// hit-test, mirroring the Clock lists (v0.0.81-83). A
/// fetch/place change resets the offset to Today.
// v0.0.161: daily rows top is derived (daily_top,
/// 372 at default) — no fixed DAILY_TOP.
// v0.0.160: pitch grows with the text size
// (dense_row_height 24 at default, 27 at
// font_size 17) so daily rows are not tight
// against the next row's ink at larger sizes.
// 2026-12-17: the line term is a real pixel line
// (text_line_px) — at font_size 17 the old points-as-
// pixels term (23+4) lost to the 30 token and rows of
// 24 px ink sat 6 px apart; now pitch 35 there. The
// default is unchanged (list token 30, ink gap 16 px
// measured in the owner's screenshot — not the defect).
fn daily_pitch(m: &markhor_theme::Metrics) -> i32 { m.list_row_height.max(markhor_appkit::text_line_px(m.font_size, m.line_height_factor) + m.spacing_xs) }
fn daily_row_h(m: &markhor_theme::Metrics) -> i32 { daily_pitch(m) - m.spacing_xs }

/// v0.0.207: top of the bottom status band (the
/// retained-scene status node). One geometry for
/// the content node, the status node, the status
/// text and the daily-row bound, so they can
/// never disagree about where the band starts.
fn status_band_top(h: i32, m: &markhor_theme::Metrics) -> i32 {
    (h - m.weather_status_band_height.clamp(0, h.max(0))).max(0)
}

fn daily_visible_rows(w: i32, h: i32, m: &markhor_theme::Metrics) -> i32 {
    // v0.0.207: painted rows end above the status
    // band. Before, rows painted while the next
    // top stayed <= h-44: at h=560 the last row
    // (y=516 default, y=512 at font_size 17)
    // crossed the band top (524), overlapped the
    // status text at large text, and its slice
    // inside the band node stayed stale under
    // Radar. Row ink bound is pitch - spacing_xs
    // (covers the 24 px icon at y-4). Exact at
    // h=600 default: 8 rows.
    let row_bound = daily_pitch(m) - m.spacing_xs;
    let last_top = status_band_top(h, m) - row_bound;
    let daily_top = daily_top_w(w, m);
    // 2026-12-17: 0, not a forced 1, when even the
    // first row would cross the band (short window at
    // large text after the cards grew) — a half-clipped
    // row over the status line is worse than none, and
    // growing the window brings the list back.
    if daily_top > last_top { return 0; }
    (last_top - daily_top) / daily_pitch(m) + 1
}

struct DailyScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn daily_scrollbar(w: i32, h: i32, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<DailyScrollbar> {
    let visible = daily_visible_rows(w, h, &m);
    let max_off = total as i32 - visible;
    if max_off <= 0 || visible <= 0 {
        return None;
    }
    let track_h = (visible - 1) * daily_pitch(&m) + daily_row_h(&m);
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        daily_top_w(w, m), track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide in the gutter right of the
    // rows (the temperature column ends at w-24); the
    // press is checked before the control hits.
    Some(DailyScrollbar {
        track_x: w - 14, track_y: daily_top_w(w, m), track_h,
        thumb_y, thumb_h, max_off, page: visible,
    })
}

/// v0.0.87 Locations sidebar list scrollbar. Audit: place
/// rows were painted from y=44 at a 36 px pitch with no
/// break, offset, wheel or thumb, so at the default
/// 900x600 the 13th place (y=476) painted over the Add
/// location label/field (fy=h-108=492) and its row hits
/// overlapped the field/Search hits; further places ran
/// off the window entirely. The list now genuinely
/// scrolls in row units with the shared appkit scrollbar
/// math, one geometry helper shared by painting and the
/// press hit-test, mirroring the daily list (v0.0.86) and
/// the Podcasts sidebar (v0.0.75). Rows keep absolute
/// indices, so selection, reorder and remove stay correct
/// when scrolled, and only the visible rows paint/hit, so
/// they can never cover the Add location block.
const PLACES_TOP: i32 = 44;
fn places_pitch(m: &markhor_theme::Metrics) -> i32 { m.comfortable_row_height + m.spacing_xs }
fn places_row_h(m: &markhor_theme::Metrics) -> i32 { m.comfortable_row_height - m.spacing_xs }

fn places_visible_rows(h: i32, m: &markhor_theme::Metrics) -> i32 {
    // Rows fully above the Add location block (label at
    // fy=h-108, with an 8 px gap): y=44, 80, ... while
    // y+30 <= h-116. At 900x600 that is 12 rows (last
    // y=440, bottom 470); the 13th used to paint at 476.
    ((addloc_top(h, m) - 8 - PLACES_TOP - places_row_h(&m)).max(0) / places_pitch(&m) + 1).max(1)
}

struct PlacesScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn places_scrollbar(sw: i32, h: i32, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<PlacesScrollbar> {
    let visible = places_visible_rows(h, &m);
    let max_off = total as i32 - visible;
    if max_off <= 0 {
        return None;
    }
    let track_h = (visible - 1) * places_pitch(&m) + places_row_h(&m);
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        PLACES_TOP, track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide at the sidebar's right edge,
    // clear of the remove hit (which ends at sw-14); the
    // press is checked before the row/control hits.
    Some(PlacesScrollbar {
        track_x: sw - 10, track_y: PLACES_TOP, track_h,
        thumb_y, thumb_h, max_off, page: visible,
    })
}

/// v0.0.88 radar alerts strip scrollbar. Audit: the strip
/// painted the first 2 active NWS alerts plus a "+n more"
/// line with no offset, wheel or thumb, so every further
/// alert was unreachable. Geometry (verified): the strip
/// is bottom-anchored under the radar controls and
/// attribution — map_y=58, map_h=h-208 (min 120), controls
/// cy=map_y+map_h+10, strip top ay=cy+56 (=h-84 at the
/// default 900x600: 516), 2 rows of 22 px at a 26 px pitch
/// ending at h-36, exactly above the status line (h-24);
/// a taller window grows the map, not the strip, so 2 rows
/// stay visible and the rest scroll in row units with the
/// shared appkit scrollbar math, one geometry helper
/// shared by painting and the press hit-test, mirroring
/// the daily/Locations lists (v0.0.86/87). The thumb sits
/// in a 14 px gutter at the strip's right edge (rows
/// shrink clear of it when it is present), so it obscures
/// neither alert text nor the controls/attribution above
/// or the status line below. A place change / new alert
/// list resets the offset; resize clamps it.
fn alerts_pitch(m: &markhor_theme::Metrics) -> i32 { m.dense_row_height }
fn alerts_row_h(m: &markhor_theme::Metrics) -> i32 { m.dense_row_height - m.spacing_xs }
const ALERTS_VISIBLE: i32 = 2;

fn alerts_top(h: i32) -> i32 {
    // Mirrors draw_radar: map_y=58, map_h=(h-208).max(120),
    // controls cy=map_y+map_h+10, strip ay=cy+56.
    58 + (h - 208).max(120) + 10 + 56
}

fn alerts_total(alerts: &AlertsState) -> usize {
    match alerts {
        AlertsState::List(a) => a.len(),
        _ => 0,
    }
}

struct AlertsScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn alerts_scrollbar(px: i32, pw: i32, h: i32, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<AlertsScrollbar> {
    let max_off = total as i32 - ALERTS_VISIBLE;
    if max_off <= 0 {
        return None;
    }
    let track_y = alerts_top(h);
    let track_h = (ALERTS_VISIBLE - 1) * alerts_pitch(&m) + alerts_row_h(&m);
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, ALERTS_VISIBLE, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide in the gutter right of the
    // rows (which shrink by 14 px when it is present); the
    // press is checked before the control hits.
    Some(AlertsScrollbar {
        track_x: px + pw - 10, track_y, track_h,
        thumb_y, thumb_h, max_off, page: ALERTS_VISIBLE,
    })
}

/// v0.0.122 status-line bound. Audit: the status
/// line painted unbounded via draw_text at
/// (px, h - 24); the offline cached-forecast
/// line carries the selected place name
/// ("Offline — cached forecast for <name>"), so
/// a long name ran past the window edge. Now
/// the line ellipsises into the width left
/// after the spacing_lg right margin
/// (max_w=618 at the default 900-wide window
/// with px=266, ending 16 before the edge),
/// ink at the same origin as before, so it
/// never crosses the edge at any name length
/// and a short status paints exactly as
/// before.
fn status_max_w(w: i32, px: i32, margin: i32) -> f64 {
    (w - px - margin).max(0) as f64
}

/// v0.0.123 radar alerts-strip fixed-line bound.
/// Audit: the strip's fixed lines (no-alerts /
/// no-feed / checking / unavailable, longest
/// 79 chars) painted unbounded via draw_text at
/// (px, ay), so at narrow widths they ran past
/// the window edge. Now each line ellipsises
/// into the strip width pw (the same width the
/// alert rows and attribution already use;
/// pw=610 at the default 900-wide window with
/// px=266, ending 24 before the edge; pw=350
/// at 640 wide), ink at the same origin, so a
/// line that fits paints exactly as before.
fn alerts_line_max_w(pw: i32) -> f64 {
    pw.max(0) as f64
}

/// v0.0.124 radar frame-label bound. Audit: the
/// controls-row frame label (longest form
/// "Precipitation radar · HH:MM UTC (latest)",
/// 40 chars) painted unbounded via draw_text at
/// (px + 88, cy + 6), while the zoom-out button
/// starts at px + pw - 84; at narrow widths the
/// label ran under the zoom buttons (at 640 wide,
/// px=266, pw=350: label x=354, zoom-out x=532,
/// only 178 px between them). Now the label
/// ellipsises into the width left before the
/// zoom-out button after the spacing_sm gap
/// (max_w=170 at 640 wide, ending 8 before the
/// button; max_w=430 at the default 900-wide
/// window), ink at the same origin, so a label
/// that fits paints exactly as before.
fn frame_label_max_w(label_x: i32, zoom_x: i32, gap: i32) -> f64 {
    (zoom_x - gap - label_x).max(0) as f64
}

/// v0.0.157 weather-lines bounds: the last plain
/// unbounded draw_text sites in markhor-weather.
/// Audit: sidebar headings ("Locations" /
/// "Add location" at x=16), the fetching line,
/// hero temp/label/details (x=px+100/102), detail
/// card key/value (x=gx+10 in a 152 card), the
/// Hourly/Next-24/No-hourly/10-Day headings
/// (x=px) and the map-tiles line (x=px+10)
/// painted unbounded, so at larger customised
/// text sizes / narrow widths they ran past the
/// window edge, the hero label (longest WMO
/// label "Thunderstorm with hail") ran under
/// the detail cards, and card text ran past the
/// card edge. Now every line ellipsises into a
/// derived bound, ink at the same origin:
/// sidebar headings into the sidebar less the
/// spacing_lg right margin (206 at the default
/// 238 sidebar); main-pane headings and the
/// fetching line into pw (610 at the default
/// 900-wide window, ending 24 before the edge);
/// the map-tiles line into pw less its 10 px
/// insets; card key/value into the card less
/// its 10 px insets (132 in a 152 card). The
/// hero lines end a spacing_sm gap before the
/// detail cards (temp 186 / label 184 at
/// default); when the measured label needs more
/// room the cards yield right and shrink (never
/// below 110 wide) instead of truncating the
/// canonical label, and with no cards shown
/// (pw <= 556, the existing gx > px + 240 rule)
/// the hero lines bound at the pane edge.
/// Default geometry is unchanged: cards at
/// px+294, 152 wide. The same pass derives the
/// vertical pitches from the font tokens (hero
/// label/details below the 3.4x temp, Next-24
/// below Hourly, card height/value offset, the
/// Add-location field below its heading) so at
/// font_size 17 those lines no longer overlap;
/// every derived y equals the old fixed y at
/// the default text size. The hero temp size
/// caps at 40 (37.4 at default): its ink is
/// ~1.5x the size, so uncapped at font_size 17
/// (57.8) it painted over the label below.
struct WeatherLines {
    sidebar_max: f64,
    main_max: f64,
    hero_temp_max: f64,
    hero_label_max: f64,
    cards_shown: bool,
    cards_x_off: i32,
    card_w: i32,
    card_text_max: f64,
    map_max: f64,
    label_y: i32,
    details_y: i32,
    hourly_y: i32,
    next_y: i32,
    card_h: i32,
    card_value_off: i32,
    cards_top: i32,
    cards_header_y: i32,
    card_cols: i32,
    summary_y: i32,
    addloc_off: i32,
    hero_temp_size: f64,
    // v0.0.161 vertical chain below Next-24 and
    // the Add-location block.
    strip_y: i32,
    strip_h: i32,
    strip_icon_off: i32,
    strip_temp_off: i32,
    strip_precip_off: i32,
    detail_y: i32,
    daily_heading_y: i32,
    daily_top: i32,
    addloc_search_off: i32,
    addloc_block_h: i32,
}

/// v0.0.161: the forecast vertical chain derived
/// from the font tokens (was fixed strip 226..314,
/// detail 320, daily heading 346 / rows 372 and
/// Add-location fy=h-108, so at font_size 17 the
/// Next-24 line painted under the hourly heading
/// and over the Now cell, the precip line fell
/// below the strip, and the Add-location label
/// overlapped its field). Every derived y equals
/// the old fixed y at the default text size;
/// painting, the daily/places scrollbars and the
/// press/wheel bounds share this one chain.
struct WeatherVertical {
    label_y: i32,
    details_y: i32,
    hourly_y: i32,
    next_y: i32,
    strip_y: i32,
    strip_h: i32,
    strip_icon_off: i32,
    strip_temp_off: i32,
    strip_precip_off: i32,
    detail_y: i32,
    daily_heading_y: i32,
    daily_top: i32,
    card_h: i32,
    card_value_off: i32,
    cards_top: i32,
    cards_header_y: i32,
    summary_y: i32,
    addloc_off: i32,
    addloc_search_off: i32,
    addloc_block_h: i32,
    hero_temp_size: f64,
}

#[allow(clippy::too_many_arguments)]
fn weather_vertical(font_size: f64, small_font_size: f64,
                    line_height_factor: f64, spacing_xs: i32,
                    spacing_sm: i32, spacing_md: i32, spacing_lg: i32,
                    spacing_xl: i32,
                    field_height: i32, button_height: i32,
                    card_rows: i32) -> WeatherVertical {
    // 2026-12-17 (owner: "too small space between lines
    // and in cards like humidity and other stats padding
    // bottom is too small"): every stacked advance below
    // is a real PIXEL line (markhor_appkit::text_line_px).
    // Before, point sizes were read as pixels (font_ceil
    // 11, size*lhf 15) while Inter 11 pt paints a 19 px
    // logical line: stat-card ink measured 10 px top /
    // 2 px between lines / 4 px bottom, Hourly->Next-24
    // 3 px. Cards grow 41 -> 58 and the chain reflows
    // under them instead of the strip painting through
    // the bottom card row; the daily list keeps its
    // scrollbar (5 rows at 900x600, was 6 — the price of
    // the spacing, stated plainly).
    let font_line = markhor_appkit::text_line_px(font_size, line_height_factor);
    let small_line = markhor_appkit::text_line_px(small_font_size, line_height_factor);
    let hero_temp_size = (font_size * 3.4).min(40.0);
    let label_y = ((66.0 + hero_temp_size * 1.5 + spacing_xs as f64).ceil() as i32).max(130);
    let details_y = label_y + font_line + spacing_xs;
    // Shared two-line card (appkit), not a local copy.
    let card = markhor_appkit::two_line_card_geom_for(
        font_size, small_font_size, line_height_factor,
        spacing_xs, spacing_sm, 0);
    // One spacing scale (owner verdict 2026-12-30: the
    // boxes/elements had NO spacing): 16px between card
    // rows/columns and between sections, 12px between
    // hourly cells, section headers outside their cards.
    // Large text keeps the tighter chain — its line boxes
    // already carry the air, and the 10-day list must not
    // fall off the bottom (S13-195).
    let big = font_size > 14.0;
    let card_gap = if big { spacing_sm } else { spacing_lg };
    let section_gap = if big { spacing_sm } else { spacing_lg };
    // "Conditions" header outside the card grid when the
    // grid is two rows (three columns); a three-row grid
    // starts straight below the header buttons so the
    // daily list keeps its rows at the default height.
    let cards_header_y = 16 + button_height + spacing_md;
    let cards_top = if card_rows <= 2 && !big {
        cards_header_y + font_line + spacing_sm
    } else {
        16 + button_height + spacing_sm
    };
    let rows = card_rows.clamp(1, 3);
    let cards_end = cards_top + rows * card.height + (rows - 1) * card_gap;
    // Strip below the cards AND below the hero text with
    // its heading block, whichever is lower; the
    // Hourly/Next-24 headings anchor directly above the
    // strip (left of the bottom card row, never under
    // its ink: heading ~120 px, cards start px+294).
    let heading_block = font_line + spacing_xs + small_line + spacing_sm;
    // S13-195: at 20 pt the generous chain pushed the
    // whole 10-day list below the status band (heading
    // only, no rows). Large text keeps real line boxes
    // but drops the decorative air between blocks.
    let summary_y = details_y + font_line + spacing_xs;
    let strip_y = (cards_end + if big { spacing_xs } else { section_gap })
        .max(if big {
            details_y + font_line + spacing_sm + heading_block
        } else {
            summary_y + font_line + spacing_xl + heading_block
        });
    let next_y = strip_y - (small_line + spacing_sm);
    let hourly_y = next_y - (font_line + spacing_xs);
    // Strip cell: label at spacing_sm (paint agrees),
    // icon, temp, precip each on a full line box.
    let strip_icon_off = spacing_sm + small_line;
    let strip_temp_off = strip_icon_off + if big { 20 } else { 28 } + spacing_xs;
    let strip_precip_off = strip_temp_off + font_line;
    let strip_h = strip_precip_off + small_line + spacing_xs;
    let detail_y = strip_y + strip_h + if big { spacing_sm } else { spacing_md };
    let daily_heading_y = detail_y + font_line + section_gap;
    let daily_top = daily_heading_y + font_line + if big { spacing_xs } else { spacing_md };
    let addloc_off = small_line + spacing_sm;
    let addloc_search_off = addloc_off + field_height + spacing_sm;
    WeatherVertical {
        label_y, details_y, hourly_y, next_y, strip_y, strip_h,
        strip_icon_off, strip_temp_off, strip_precip_off, detail_y,
        daily_heading_y, daily_top,
        card_h: card.height,
        card_value_off: card.value_off,
        cards_top,
        cards_header_y,
        summary_y,
        addloc_off, addloc_search_off,
        addloc_block_h: addloc_search_off + button_height + spacing_xl,
        hero_temp_size,
    }
}

fn weather_vertical_m(m: &markhor_theme::Metrics) -> WeatherVertical {
    weather_vertical(m.font_size, m.small_font_size, m.line_height_factor,
        m.spacing_xs, m.spacing_sm, m.spacing_md, m.spacing_lg,
        m.spacing_xl, m.field_height, m.button_height, 3)
}

/// Daily rows top for a window width — the card grid is
/// two rows at wide widths, three below, so the chain
/// (and the scrollbar/wheel/paint sharing it) is
/// width-aware. Narrow (cards hidden) sizes as three
/// rows, exactly the old chain.
fn daily_top_w(w: i32, m: &markhor_theme::Metrics) -> i32 {
    let pw = w - (weather_sidebar_w(w, m) + 28) - 24;
    let rows = match card_cols(pw) { 3 => 2, _ => 3 };
    weather_vertical(m.font_size, m.small_font_size, m.line_height_factor,
        m.spacing_xs, m.spacing_sm, m.spacing_md, m.spacing_lg,
        m.spacing_xl, m.field_height, m.button_height, rows).daily_top
}

/// Add-location label top (h-108 at default; the
/// block grows upward at large text).
fn addloc_top(h: i32, m: &markhor_theme::Metrics) -> i32 {
    h - weather_vertical_m(m).addloc_block_h
}

#[allow(clippy::too_many_arguments)]
fn weather_lines_geometry(sw: i32, pw: i32, label_w: i32,
                          spacing_xs: i32, spacing_sm: i32,
                          spacing_md: i32, spacing_lg: i32,
                          font_size: f64, small_font_size: f64,
                          line_height_factor: f64, spacing_xl: i32,
                          field_height: i32, button_height: i32) -> WeatherLines {
    let cols = card_cols(pw);
    let cards_shown = cols > 0;
    // Card grid on the spacing scale: 16px column gaps,
    // cards 152px (2-col) / ~132px (3-col) at the default
    // pane, hero keeps a 16px gap before the grid.
    let grid_w = if cols == 3 { 3 * 132 + 2 * spacing_lg } else { 2 * 152 + spacing_lg };
    let mut cards_x_off = pw - grid_w;
    if cards_shown {
        // Cards yield for the measured hero label,
        // shrinking to a 110 floor, before the
        // label itself ellipsises.
        let want = 102 + label_w + spacing_lg;
        let cap = (pw - cols * 110 - (cols - 1) * spacing_lg).max(cards_x_off);
        cards_x_off = cards_x_off.max(want.min(cap));
    }
    let card_w = if cards_shown {
        (pw - cards_x_off - (cols - 1) * spacing_lg) / cols
    } else {
        152
    };
    let hero_right = if cards_shown {
        cards_x_off - spacing_lg
    } else {
        pw + (24 - spacing_lg).max(0)
    };
    let rows = if cols == 3 { 2 } else { 3 };
    let v = weather_vertical(font_size, small_font_size, line_height_factor,
        spacing_xs, spacing_sm, spacing_md, spacing_lg, spacing_xl,
        field_height, button_height, rows);
    WeatherLines {
        label_y: v.label_y,
        details_y: v.details_y,
        hourly_y: v.hourly_y,
        next_y: v.next_y,
        card_h: v.card_h,
        card_value_off: v.card_value_off,
        cards_top: v.cards_top,
        cards_header_y: v.cards_header_y,
        card_cols: cols,
        summary_y: v.summary_y,
        addloc_off: v.addloc_off,
        hero_temp_size: v.hero_temp_size,
        strip_y: v.strip_y,
        strip_h: v.strip_h,
        strip_icon_off: v.strip_icon_off,
        strip_temp_off: v.strip_temp_off,
        strip_precip_off: v.strip_precip_off,
        detail_y: v.detail_y,
        daily_heading_y: v.daily_heading_y,
        daily_top: v.daily_top,
        addloc_search_off: v.addloc_search_off,
        addloc_block_h: v.addloc_block_h,
        sidebar_max: (sw - 16 - spacing_lg).max(0) as f64,
        main_max: pw.max(0) as f64,
        hero_temp_max: (hero_right - 100).max(0) as f64,
        hero_label_max: (hero_right - 102).max(0) as f64,
        cards_shown,
        cards_x_off,
        card_w,
        card_text_max: (card_w - 2 * spacing_lg).max(0) as f64,
        map_max: (pw - 20).max(0) as f64,
    }
}


/// v0.0.160: Weather header buttons + daily rows
/// (the v0.0.157 honest limit, closed with the
/// Settings/Photos sweep). Audit: Forecast/Radar/
/// Refresh ellipsised in fixed 84/80/96 widths at
/// font_size 17 (measured 91/63/82, "Loading…" 105,
/// plus row_padding_x insets), and the daily rows
/// were tight: "Wednesday" 126 semibold painted
/// under the icon at +118, the condition label
/// bounded at a fixed 200 (longest WMO label 251)
/// and the temperatures 142 in a 130 box. Now the
/// header buttons size to their measured canonical
/// label plus insets, right-anchored with the units
/// button and place title yielding left, and the
/// daily columns shift uniformly for the measured
/// day/temperature widths with the condition label
/// bounding before the temperature column. Default
/// geometry unchanged (buttons 84/80/68/96 at
/// w-372/w-282/w-196/w-120, day 110, icon +118,
/// label +150, temperatures 130 at pw-130; only
/// the label bound widens 200 -> 318, ink
/// unchanged).
struct WeatherHeaderDaily {
    forecast_x: i32,
    forecast_w: i32,
    radar_x: i32,
    radar_w: i32,
    units_x: i32,
    units_w: i32,
    refresh_x: i32,
    refresh_w: i32,
    daily_day_max: f64,
    daily_icon_off: i32,
    daily_label_off: i32,
    daily_label_max: f64,
    daily_temps_off: i32,
    daily_temps_max: f64,
}

#[allow(clippy::too_many_arguments)]
fn weather_header_daily_geometry(w: i32, pw: i32, spacing_md: i32,
                                 row_padding_x: i32, forecast_w: i32,
                                 radar_w: i32, loading_w: i32,
                                 units_w: i32,
                                 day_w: i32, temps_w: i32) -> WeatherHeaderDaily {
    let pad = 2 * row_padding_x.max(0);
    let mut refresh_w = 96.max(loading_w + pad);
    let mut radar_w = 80.max(radar_w + pad);
    let mut forecast_w = 84.max(forecast_w + pad);
    // v0.0.189: the units button grows to its
    // measured label too (68 floor, exact at
    // default / font_size 17).
    let mut units_w = 68.max(units_w + pad);
    // Narrow: the button row ellipsises inside the
    // main pane instead of painting under the
    // sidebar (640 wide at font_size 17).
    // 12px gaps between header buttons (spacing scale);
    // degenerate panes shrink the gaps with the buttons
    // so the row never paints left over the sidebar.
    let gap = 12.min((pw.max(0) / 4).max(0));
    let mut excess = forecast_w + radar_w + units_w + refresh_w + 3 * gap - pw;
    for (btn, floor) in [(&mut forecast_w, 64), (&mut radar_w, 56),
                         (&mut refresh_w, 72)] {
        if excess <= 0 { break; }
        let cut = excess.min((*btn - floor).max(0));
        *btn -= cut;
        excess -= cut;
    }
    // v0.0.189 degenerate: the floors above still
    // total 280 px, so below pw=280 the row painted
    // left over the sidebar. Shrink all four
    // proportionally inside the pane instead
    // (exact geometry while pw >= 280).
    if excess > 0 {
        let room = (pw - 3 * gap).max(0);
        let widths = [forecast_w, radar_w, units_w, refresh_w];
        let total: i32 = widths.iter().sum();
        let mut out: Vec<i32> = widths.iter()
            .map(|x| (*x as i64 * room as i64 / total.max(1) as i64) as i32)
            .collect();
        let mut rem = room - out.iter().sum::<i32>();
        let mut order: Vec<usize> = (0..4).collect();
        order.sort_by_key(|&i| -widths[i]);
        let mut k = 0;
        while rem > 0 {
            out[order[k % 4]] += 1;
            rem -= 1;
            k += 1;
        }
        forecast_w = out[0];
        radar_w = out[1];
        units_w = out[2];
        refresh_w = out[3];
    }
    let refresh_x = w - 24 - refresh_w;
    let units_x = refresh_x - gap - units_w;
    let radar_x = units_x - gap - radar_w;
    let forecast_x = radar_x - gap - forecast_w;
    // v0.0.189: daily columns cap inside the pane
    // (day/temps floors painted past it and the
    // temps offset went negative below pw=130;
    // exact while pw >= 130).
    let pw = pw.max(0);
    let mut day_max = 110.max(day_w).min(pw);
    let mut temps_max = 130.max(temps_w).min(pw);
    // v0.0.206: below the full-size pane the day
    // column yields (floor 56) so the condition
    // label keeps a real 56 px bound and the
    // temperatures stay whole right of it —
    // before, temps_off fell to 60 at pw=190,
    // painting the temperatures over the day
    // label and icon with label_max=0. Exact
    // while the label bound already reaches 56
    // (pw >= 356 at the default text size).
    let label_min = 56;
    let need = day_max + 40 + spacing_md + label_min + temps_max - pw;
    if need > 0 {
        let cut = need.min((day_max - 56).max(0));
        day_max -= cut;
        let rest = need - cut;
        if rest > 0 {
            temps_max = (temps_max - rest).max(0);
        }
    }
    let icon_off = (day_max + 8).min(pw);
    let label_off = (icon_off + 24 + 8).min(pw);
    let temps_off = pw - temps_max;
    WeatherHeaderDaily {
        forecast_x, forecast_w, radar_x, radar_w, units_x, units_w,
        refresh_x, refresh_w,
        daily_day_max: day_max as f64,
        daily_icon_off: icon_off,
        daily_label_off: label_off,
        daily_label_max: (temps_off - label_off - spacing_md).max(0) as f64,
        daily_temps_off: temps_off,
        daily_temps_max: temps_max as f64,
    }
}

/// v0.0.189 Weather empty-state geometry. Audit:
/// the No forecast available state used the fixed
/// 600 px box centred at (px+w)/2, so it sat 12 px
/// right of the pane centre at the default 900
/// width (box 283..883 against the 266..876 pane)
/// and at narrow 700 clipped over the sidebar and
/// past the window edge (box 183..783 against the
/// 266..676 pane); the Retry button shared the
/// off-centre (px+w)/2 centre at a fixed 100 px,
/// and at font_size 17 its fixed y painted over
/// the hint's second wrapped line.
/// Neighbour audit at font_size 17 / narrow: the
/// header button floors totalled 280 px and
/// painted over the sidebar below pw=280, the
/// units button's fixed 68 px ellipsised its
/// label at very large text, the sidebar
/// row/field/button widths (sw-16, sw-122,
/// sw-112, sw-24) could go negative under a small
/// sidebar token, the radar controls overlapped
/// below pw=162 and its text widths (pw-32, pw,
/// row_w-20) could go negative, and the forecast
/// detail/hourly/daily widths (pw, cell_w,
/// day/temps floors) were unbounded below
/// pw=130. Now the empty box is capped at
/// weather_empty_max_width and centred on the
/// pane, Retry grows to its measured label
/// (100 floor) bounded inside the pane, and
/// neighbour widths clamp at 0. Pure;
/// WEATHER_EMPTY logs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EmptyGeom {
    cx: i32,
    w: i32,
    retry_x: i32,
    retry_w: i32,
    retry_y: i32,
}

fn weather_empty_geom(px: i32, pw: i32, retry_natural: i32,
                      hint_w: i32, h: i32,
                      m: &markhor_theme::Metrics) -> EmptyGeom {
    let pw = pw.max(0);
    let cx = px + pw / 2;
    let w = m.weather_empty_max_width.max(0).min(pw);
    let retry_w = 100.max(retry_natural.max(0)).min(pw);
    // Retry sits below the hint (1 line while it
    // fits the box, else the 2-line wrap), never
    // over it; the old h/2+92 home is exact at
    // the default text size.
    let title_y = h / 2 - 20 + 36 + m.spacing_md;
    let hint_y = title_y
        + markhor_render::line_height(m, m.heading_font_size).ceil() as i32
        + m.spacing_xs;
    let hint_lines = if hint_w.max(0) <= w { 1 } else { 2 };
    let hint_bottom = hint_y + hint_lines
        * markhor_render::line_height(m, m.font_size).ceil() as i32;
    EmptyGeom {
        cx,
        w,
        retry_x: cx - retry_w / 2,
        retry_w,
        retry_y: (h / 2 + 92).max(hint_bottom + m.spacing_md),
    }
}

/// Pane text width past a fixed inset, clamped
/// at 0 (was pw-inset, negative at degenerate
/// widths / small sidebar tokens).
fn pane_text_w(pw: i32, inset: i32) -> i32 {
    (pw - inset).max(0)
}

/// v0.0.206: the single Weather sidebar width.
/// The sidebar was fixed 238 everywhere, so at
/// narrow 480 the forecast pane was pw=190:
/// hero temperature bound 98 < measured 135
/// ("1...") and 10-day temperatures at +60
/// over the day label/icon. Now the sidebar
/// shrinks 1:1 below the main-pane reserve
/// (weather_main_min_width) to
/// weather_sidebar_min_width: sw=120, px=148,
/// pw=308 at 480; exact 238 at w >= 598.
/// Paint, scene bounds, hits, scrollbars and
/// wheel all take this one fn.
fn weather_sidebar_w(w: i32, m: &markhor_theme::Metrics) -> i32 {
    let reserve = m.weather_main_min_width.max(0) + 52;
    (m.weather_sidebar_width + (m.font_size-11.0).max(0.0) as i32 * 12)
        .min((w - reserve).max(m.weather_sidebar_min_width.max(0)))
        .clamp(0, w.max(0))
}

/// v0.0.206: Locations row geometry (name box
/// + up/down/remove controls). Exact natural
/// geometry while sw >= 162 (name box >= 40);
/// below it the name keeps 40 and the three
/// controls compress equally inside the row
/// instead of painting over the name (at
/// sw=120: name 40, controls 16 at
/// 60/78/96, ending at sw-8).
struct PlaceRow {
    name_w: i32,
    up_x: i32,
    down_x: i32,
    remove_x: i32,
    ctl_w: i32,
    remove_w: i32,
    place_w: i32,
}

fn place_row_geom(sw: i32) -> PlaceRow {
    if sw >= 162 {
        return PlaceRow {
            name_w: pane_text_w(sw, 122),
            up_x: sw - 102,
            down_x: sw - 76,
            remove_x: sw - 44,
            ctl_w: 24,
            remove_w: 30,
            place_w: pane_text_w(sw, 112),
        };
    }
    let name_w = 40.min((sw - 26).max(0));
    let up_x = 18 + name_w + 2;
    let ctl_w = ((sw - 8 - up_x - 4) / 3).clamp(0, 24);
    PlaceRow {
        name_w,
        up_x,
        down_x: up_x + ctl_w + 2,
        remove_x: up_x + 2 * (ctl_w + 2),
        ctl_w,
        remove_w: ctl_w,
        place_w: name_w + 10,
    }
}

/// Radar controls row (pure, offsets from px):
/// frame prev/next, frame label, zoom out/in.
/// Exact while pw >= 162; below that the four
/// 36 px buttons overlapped each other, so they
/// shrink inside the pane and the label yields.
/// Returns offsets/widths + the label bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RadarControls {
    prev_w: i32,
    next_x: i32,
    next_w: i32,
    label_x: i32,
    label_max: i32,
    zoom_out_x: i32,
    zoom_w: i32,
    zoom_in_x: i32,
}

fn radar_controls_geom(pw: i32, gap: i32) -> RadarControls {
    let pw = pw.max(0);
    if pw >= 162 {
        RadarControls {
            prev_w: 36,
            next_x: 42,
            next_w: 36,
            label_x: 88,
            label_max: frame_label_max_w(88, pw - 84, gap) as i32,
            zoom_out_x: pw - 84,
            zoom_w: 36,
            zoom_in_x: pw - 42,
        }
    } else {
        let btn = ((pw - 18) / 4).clamp(0, 36);
        RadarControls {
            prev_w: btn,
            next_x: btn + 6,
            next_w: btn,
            label_x: 2 * btn + 12,
            label_max: 0,
            zoom_out_x: 2 * btn + 12,
            zoom_w: btn,
            zoom_in_x: 3 * btn + 18,
        }
    }
}

impl Weather {
    fn temp(&self, c: f64) -> String {
        if self.fahrenheit { format!("{:.0}°F", c * 9.0 / 5.0 + 32.0) } else { format!("{:.0}°C", c) }
    }
    /// R128: missing API value shows a dash, never 0.
    fn temp_opt(&self, c: Option<f64>) -> String {
        c.map(|v| self.temp(v)).unwrap_or_else(|| "\u{2014}".into())
    }
    /// v0.0.86: days the daily list can show (capped at 10,
    /// as painted).
    fn daily_total(&self) -> usize {
        self.data.as_ref()
            .and_then(|d| d["daily"]["temperature_2m_max"].as_array())
            .map(|a| a.len().min(10))
            .unwrap_or(0)
    }

    fn daily_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.daily_sb_drag.is_some()
                    || self.last_daily_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.86 daily scrollbar press: thumb press drags
    /// (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while shown
    /// and only on the Forecast view, checked before the
    /// control hits.
    fn daily_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.view_radar {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.daily_scrollbar_shown(&m) {
            return false;
        }
        let Some(sb) = daily_scrollbar(self.w, self.h, self.daily_total(), self.daily_scroll, &self.theme.metrics)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= self.w
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_daily_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.daily_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("WEATHER_DAILY_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.daily_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.daily_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.daily_scroll = next;
            println!("WEATHER_DAILY_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.86: paint the daily thumb, only while shown
    /// per scrollbar_visibility.
    fn paint_daily_scrollbar(&self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        if self.daily_scrollbar_shown(m) {
            if let Some(sb) = daily_scrollbar(self.w, self.h, self.daily_total(), self.daily_scroll, &self.theme.metrics) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64,
                    markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                    t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
    }

    fn places_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.places_sb_drag.is_some()
                    || self.last_places_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.87 Locations scrollbar press: thumb press drags
    /// (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while shown,
    /// checked before the row/control hits.
    fn places_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let m = self.theme.metrics.clone();
        if !self.places_scrollbar_shown(&m) {
            return false;
        }
        let sw = weather_sidebar_w(self.w, &m);
        let Some(sb) = places_scrollbar(sw, self.h, self.places.len(), self.places_scroll, &self.theme.metrics)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sw
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_places_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.places_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("WEATHER_LOCATIONS_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.places_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.places_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.places_scroll = next;
            println!("WEATHER_LOCATIONS_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.87: paint the Locations thumb, only while shown
    /// per scrollbar_visibility.
    fn paint_places_scrollbar(&self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        if self.places_scrollbar_shown(m) {
            let sw = weather_sidebar_w(self.w, &m);
            if let Some(sb) = places_scrollbar(sw, self.h, self.places.len(), self.places_scroll, &self.theme.metrics) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64,
                    markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                    t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
    }

    fn alerts_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.alerts_sb_drag.is_some()
                    || self.last_alerts_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.88 alerts strip scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while shown
    /// and only on the Radar view, checked before the
    /// control hits.
    fn alerts_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if !self.view_radar {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.alerts_scrollbar_shown(&m) {
            return false;
        }
        let px = weather_sidebar_w(self.w, &m) + 28;
        let pw = self.w - px - 24;
        let Some(sb) = alerts_scrollbar(px, pw, self.h, alerts_total(&self.alerts), self.alerts_scroll, &self.theme.metrics)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= px + pw
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_alerts_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.alerts_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("WEATHER_ALERTS_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.alerts_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.alerts_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.alerts_scroll = next;
            println!("WEATHER_ALERTS_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.88: paint the alerts thumb, only while shown
    /// per scrollbar_visibility.
    fn paint_alerts_scrollbar(&self, ctx: &cairo::Context, px: i32, pw: i32, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        if self.alerts_scrollbar_shown(m) {
            if let Some(sb) = alerts_scrollbar(px, pw, self.h, alerts_total(&self.alerts), self.alerts_scroll, &self.theme.metrics) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64,
                    markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                    t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
    }

    fn start_fetch(&mut self) {
        if self.places.get(self.selected).is_none() {
            self.loading = false;
            self.data = None;
            return;
        }
        // A fetch (incl. place change, which clears data first)
        // restarts the hourly strip at Now. The print flag is
        // cleared here when there is no data to print yet, and by
        // the load paths when new data actually lands — so a
        // refresh over existing data never re-prints the old data.
        self.hourly_offset = 0;
        self.hourly_selected = 0;
        // v0.0.86: the daily list restarts at Today too.
        self.daily_scroll = 0;
        if self.data.is_none() {
            self.hourly_printed = false;
        }
        if std::env::var("MARKHOR_WEATHER_OFFLINE").is_ok() {
            self.loading = false;
            self.load_cache();
            if self.data.is_some() { self.status = format!("Offline — cached forecast for {}", self.places[self.selected].name); }
            println!("WEATHER_OFFLINE data={}", self.data.is_some());
            return;
        }
        self.loading = true;
        let place = self.places[self.selected].clone();
        let idx = self.selected;
        let tx = self.tx.clone();
        std::thread::spawn(move || match fetch_forecast(&place) {
            Some(v) => {
                let _ = tx.send(FetchResult::Live(idx, v));
            }
            None => {
                let _ = tx.send(FetchResult::Failed(idx));
            }
        });
    }

    fn load_cache(&mut self) {
        if self.places.get(self.selected).is_none() { self.data = None; return; }
        let place = &self.places[self.selected];
        let v = markhor_appkit::load_json(&cache_path(place));
        if let Some(d) = v.get("data") {
            self.data = Some(d.clone());
            self.data_from_cache = true;
            self.hourly_printed = false;
            let at = v.get("fetched_at").and_then(|x| x.as_i64()).unwrap_or(0);
            let age_min = ((markhor_appkit::now_unix() - at) / 60).max(0);
            self.status = format!("Offline — showing cached data from {} min ago", age_min);
        } else {
            self.data = None;
            self.status = "Couldn't reach Open-Meteo and no cached data yet".into();
        }
    }


    /// Open/refresh the radar view: fetch the RainViewer frame
    /// index and (for US places) NWS alerts on worker threads;
    /// offline, fall back to the cached index/alerts and say so.
    fn start_radar(&mut self) {
        if self.places.get(self.selected).is_none() { return; }
        // v0.0.88: a place change / refresh restarts the
        // alerts strip at the first alert.
        self.alerts_scroll = 0;
        let offline = std::env::var("MARKHOR_WEATHER_OFFLINE").is_ok();
        if self.radar_frames.is_empty() || !offline {
            if offline {
                match load_frames_cache() {
                    Some((host, frames, at)) => {
                        self.radar_host = host;
                        self.radar_frame = frames.len() - 1;
                        self.radar_frames = frames;
                        let age_min = ((markhor_appkit::now_unix() - at) / 60).max(0);
                        self.radar_note = format!("Offline — cached radar index from {} min ago", age_min);
                    }
                    None => self.radar_note = "Offline and no cached radar yet".into(),
                }
                println!("WEATHER_RADAR_OFFLINE frames={}", self.radar_frames.len());
            } else {
                self.radar_loading = true;
                let tx = self.rtx.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(RadarMsg::Frames(fetch_frames()));
                });
            }
        }
        // Alerts for the selected place.
        let place = self.places[self.selected].clone();
        if !nws_covers(place.lat, place.lon) {
            self.alerts = AlertsState::NoFeed;
            self.alerts_place = Some(self.selected);
            println!("WEATHER_ALERTS_NO_FEED place={}", place.name);
        } else if offline {
            self.alerts = match load_alerts_cache(&place) {
                Some(a) => {
                    println!("WEATHER_ALERTS count={} offline=true", a.len());
                    AlertsState::List(a)
                }
                None => AlertsState::Unavailable,
            };
            self.alerts_place = Some(self.selected);
        } else {
            self.alerts = AlertsState::Loading;
            let idx = self.selected;
            let tx = self.rtx.clone();
            std::thread::spawn(move || {
                let state = match fetch_alerts(&place) {
                    Some(a) => AlertsState::List(a),
                    None => match load_alerts_cache(&place) {
                        Some(a) => AlertsState::List(a),
                        None => AlertsState::Unavailable,
                    },
                };
                let _ = tx.send(RadarMsg::Alerts(idx, state));
            });
        }
    }

    fn tile_cache_path(&self, key: &TileKey) -> PathBuf {
        let (is_radar, z, x, y, frame) = key;
        if *is_radar {
            radar_cache_dir().join("radar").join(frame_slug(frame)).join(z.to_string()).join(x.to_string()).join(format!("{}.png", y))
        } else {
            radar_cache_dir().join("osm").join(z.to_string()).join(x.to_string()).join(format!("{}.png", y))
        }
    }

    /// Ensure a tile surface is loaded or on its way. Cached
    /// tiles load synchronously; missing ones fetch on a worker
    /// thread (PNG magic checked before caching, so an error
    /// page can never become a "tile"). Offline: honest None.
    fn ensure_tile(&mut self, key: TileKey) {
        // R9 bound: radar tiles retained without limit.
        if self.tiles.len() >= 256 {
            self.tiles.clear();
        }
        if self.tiles.contains_key(&key) || self.tiles_pending.contains(&key) {
            return;
        }
        let path = self.tile_cache_path(&key);
        if path.exists() {
            let surf = std::fs::File::open(&path).ok().and_then(|mut f| cairo::ImageSurface::create_from_png(&mut f).ok());
            self.tiles.insert(key, surf);
            return;
        }
        if std::env::var("MARKHOR_WEATHER_OFFLINE").is_ok() {
            self.tiles.insert(key, None);
            return;
        }
        let (is_radar, z, x, y, frame) = &key;
        let url = if *is_radar {
            format!("{}{}/256/{}/{}/{}/2/1_1.png", self.radar_host, frame, z, x, y)
        } else {
            format!("https://tile.openstreetmap.org/{}/{}/{}.png", z, x, y)
        };
        self.tiles_pending.insert(key.clone());
        let tx = self.rtx.clone();
        std::thread::spawn(move || {
            let ok = (|| -> bool {
                if let Some(dir) = path.parent() {
                    let _ = std::fs::create_dir_all(dir);
                }
                let tmp = path.with_extension("png.tmp");
                let status = std::process::Command::new("curl")
                    .args(["-fsS", "--max-time", "10", "-A", "Markhor markhor-weather (OpenStreetMap/RainViewer tile client)", "-o"])
                    .arg(&tmp)
                    .arg("--")
                    .arg(&url)
                    .status();
                let magic_ok = std::fs::read(&tmp).map(|b| b.starts_with(b"\x89PNG")).unwrap_or(false);
                if status.map(|s| s.success()).unwrap_or(false) && magic_ok {
                    std::fs::rename(&tmp, &path).is_ok()
                } else {
                    let _ = std::fs::remove_file(&tmp);
                    false
                }
            })();
            let _ = tx.send(RadarMsg::Tile(key, ok));
        });
    }

    /// v0.0.123: boxed alerts-strip fixed line
    /// (was unbounded draw_text at px, ay).
    fn draw_alerts_line(&mut self, ctx: &cairo::Context, px: i32, pw: i32, ay: i32, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, line: &str) {
        let (linew, _) = markhor_render::text_size(ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, line);
        let line_max = alerts_line_max_w(pw);
        let log = format!("line_w={} max_w={} x={} w={} chars={}",
            linew.round() as i32, line_max.round() as i32, px, self.w,
            line.chars().count());
        if !self.alerts_log.contains(&log) {
            println!("WEATHER_ALERTS_LINE {}", log);
            self.alerts_log.push(log);
        }
        markhor_render::draw_text_box(ctx, px as f64, ay as f64, line_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), line, false);
    }

    fn draw_radar(&mut self, ctx: &cairo::Context, px: i32, pw: i32, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        if self.radar_zoom == 0 {
            self.radar_zoom = m.weather_radar_zoom.clamp(3, 12);
        }
        let Some(place) = self.places.get(self.selected).cloned() else { return };
        let map_y = 58;
        let map_h = (self.h - map_y - 150).max(120);
        // Map frame.
        markhor_render::fill_rounded(ctx, px as f64, map_y as f64, pw as f64, map_h as f64, m.radius_md, t.colors.c(&t.colors.surface).with_alpha(0.7));
        if self.radar_frames.is_empty() {
            let (title, hint) = if self.radar_loading {
                ("Loading precipitation radar…", "Fetching the latest RainViewer frames.")
            } else {
                ("Radar unavailable", "Couldn't reach RainViewer and no cached radar yet. Press Refresh to retry.")
            };
            markhor_render::draw_text_box(ctx, px as f64 + 16.0, (map_y + map_h / 2 - 24) as f64, pane_text_w(pw, 32) as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), title, true);
            markhor_render::draw_text_box(ctx, px as f64 + 16.0, (map_y + map_h / 2) as f64, pane_text_w(pw, 32) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), hint, true);
        } else {
            let z = self.radar_zoom;
            let frame_path = self.radar_frames[self.radar_frame].1.clone();
            let (fx, fy) = tile_xy(place.lat, place.lon, z);
            let cx = px as f64 + pw as f64 / 2.0;
            let cy = map_y as f64 + map_h as f64 / 2.0;
            let n = 1i32 << z;
            let tx0 = (fx - pw as f64 / 512.0).floor() as i32;
            let tx1 = (fx + pw as f64 / 512.0).floor() as i32;
            let ty0 = (fy - map_h as f64 / 512.0).floor() as i32;
            let ty1 = (fy + map_h as f64 / 512.0).floor() as i32;
            // Request everything the view needs (base + overlay).
            // RainViewer's free radar tiles stop at zoom 7 (above
            // that the service returns a "Zoom Level Not
            // Supported" image, verified live), so the overlay
            // is fetched at min(zoom, 7) and scaled up over the
            // sharper base map when the user zooms further.
            let rz = z.min(7);
            let rscale = 2f64.powi(z - rz);
            let (rfx, rfy) = tile_xy(place.lat, place.lon, rz);
            let rn = 1i32 << rz;
            let rtx0 = (rfx - pw as f64 / (512.0 * rscale)).floor() as i32;
            let rtx1 = (rfx + pw as f64 / (512.0 * rscale)).floor() as i32;
            let rty0 = (rfy - map_h as f64 / (512.0 * rscale)).floor() as i32;
            let rty1 = (rfy + map_h as f64 / (512.0 * rscale)).floor() as i32;
            let mut keys = Vec::new();
            for ty in ty0..=ty1 {
                if ty < 0 || ty >= n {
                    continue;
                }
                for tx in tx0..=tx1 {
                    keys.push((false, z, tx.rem_euclid(n), ty, String::new()));
                }
            }
            for ty in rty0..=rty1 {
                if ty < 0 || ty >= rn {
                    continue;
                }
                for tx in rtx0..=rtx1 {
                    keys.push((true, rz, tx.rem_euclid(rn), ty, frame_path.clone()));
                }
            }
            for k in &keys {
                self.ensure_tile(k.clone());
            }
            ctx.save().unwrap();
            markhor_render::rounded_rect(ctx, px as f64, map_y as f64, pw as f64, map_h as f64, m.radius_md);
            ctx.clip();
            let mut missing = 0usize;
            for ty in ty0..=ty1 {
                if ty < 0 || ty >= n {
                    continue;
                }
                for tx in tx0..=tx1 {
                    let key: TileKey = (false, z, tx.rem_euclid(n), ty, String::new());
                    let sx = cx + (tx as f64 - fx) * 256.0;
                    let sy = cy + (ty as f64 - fy) * 256.0;
                    match self.tiles.get(&key) {
                        Some(Some(surf)) => {
                            let _ = ctx.set_source_surface(surf, sx, sy);
                            let _ = ctx.paint();
                        }
                        Some(None) => missing += 1,
                        None => {}
                    }
                }
            }
            for ty in rty0..=rty1 {
                if ty < 0 || ty >= rn {
                    continue;
                }
                for tx in rtx0..=rtx1 {
                    let key: TileKey = (true, rz, tx.rem_euclid(rn), ty, frame_path.clone());
                    if let Some(Some(surf)) = self.tiles.get(&key) {
                        let sx = cx + (tx as f64 - rfx) * 256.0 * rscale;
                        let sy = cy + (ty as f64 - rfy) * 256.0 * rscale;
                        ctx.save().unwrap();
                        ctx.translate(sx, sy);
                        ctx.scale(rscale, rscale);
                        let _ = ctx.set_source_surface(surf, 0.0, 0.0);
                        let _ = ctx.paint_with_alpha(m.weather_radar_opacity);
                        ctx.restore().unwrap();
                    }
                }
            }
            // Place marker: accent dot, white ring, name chip.
            markhor_render::set(ctx, markhor_theme::Rgba::rgb("#ffffff"));
            ctx.arc(cx, cy, 7.0, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
            markhor_render::set(ctx, t.colors.c(&t.colors.accent));
            ctx.arc(cx, cy, 5.0, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
            ctx.restore().unwrap();
            if missing > 0 {
                markhor_render::draw_text_box(ctx, (px + 10) as f64, (map_y + map_h - 22) as f64, weather_lines_geometry(weather_sidebar_w(self.w, m), pw, 0, m.spacing_xs, m.spacing_sm, m.spacing_md, m.spacing_lg, m.font_size, m.small_font_size, m.line_height_factor, m.spacing_xl, m.field_height, m.button_height).map_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Some map tiles unavailable offline", false);
            }
        }
        // Controls row: frame step + time, zoom, attribution.
        // v0.0.189: bounded inside the pane
        // (radar_controls_geom; exact at pw >= 162).
        let cy = map_y + map_h + 10;
        let ctl = radar_controls_geom(pw, m.spacing_sm);
        markhor_appkit::button(ctx, &mut self.hits, px, cy, ctl.prev_w, "‹", false, "radar:frame-prev", m, t);
        markhor_appkit::button(ctx, &mut self.hits, px + ctl.next_x, cy, ctl.next_w, "›", false, "radar:frame-next", m, t);
        let frame_label = if self.radar_frames.is_empty() {
            "No radar frame".to_string()
        } else {
            let (time, _) = self.radar_frames[self.radar_frame];
            let latest = if self.radar_frame + 1 == self.radar_frames.len() { " (latest)" } else { "" };
            format!("Precipitation radar · {}{}", frame_time_label(time), latest)
        };
        // v0.0.124: boxed frame label (was unbounded
        // draw_text at px + 88, running under the
        // zoom buttons at narrow widths).
        let (linew, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, &frame_label);
        let frame_max = ctl.label_max as f64;
        let frame_log = format!("line_w={} max_w={} x={} w={} chars={}",
            linew.round() as i32, frame_max.round() as i32, px + ctl.label_x, self.w,
            frame_label.chars().count());
        if !self.frame_log.contains(&frame_log) {
            println!("WEATHER_FRAME_LABEL {}", frame_log);
            self.frame_log.push(frame_log);
        }
        markhor_render::draw_text_box(ctx, (px + ctl.label_x) as f64, (cy + 6) as f64, frame_max, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &frame_label, false);
        markhor_appkit::button(ctx, &mut self.hits, px + ctl.zoom_out_x, cy, ctl.zoom_w, "−", false, "radar:zoom-out", m, t);
        markhor_appkit::button(ctx, &mut self.hits, px + ctl.zoom_in_x, cy, ctl.zoom_w, "+", false, "radar:zoom-in", m, t);
        markhor_render::draw_text_box(ctx, px as f64, (cy + 34) as f64, pw.max(0) as f64, &m.font_family, m.caption_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "© OpenStreetMap contributors · Radar: RainViewer", false);
        // Alerts strip (real feed or honest no-feed, never faked).
        // v0.0.88: 2 rows visible, the rest scroll (thumb in
        // the right gutter, rows shrink clear of it); every
        // active alert is reachable, no "+n more" dead end.
        let ay = alerts_top(self.h);
        debug_assert_eq!(ay, cy + 56);
        match &self.alerts {
            AlertsState::List(alerts) if !alerts.is_empty() => {
                let max_off = (alerts.len() as i32 - ALERTS_VISIBLE).max(0);
                self.alerts_scroll = self.alerts_scroll.clamp(0, max_off);
                let row_w = if max_off > 0 { pane_text_w(pw, 14) } else { pw.max(0) };
                let first = self.alerts_scroll as usize;
                for (i, a) in alerts.iter().skip(first).take(ALERTS_VISIBLE as usize).enumerate() {
                    markhor_render::fill_rounded(ctx, px as f64, (ay + i as i32 * alerts_pitch(&m)) as f64, row_w as f64, alerts_row_h(&m) as f64, m.radius_sm, markhor_theme::Rgba::rgb("#ff9f0a").with_alpha(0.25));
                    let line = if a.headline.is_empty() { a.event.clone() } else { format!("{} — {}", a.event, a.headline) };
                    markhor_render::draw_text_box(ctx, (px + 10) as f64, (ay + i as i32 * alerts_pitch(&m) + 4) as f64, pane_text_w(row_w, 20) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &line, false);
                }
                self.paint_alerts_scrollbar(ctx, px, pw, m, t);
            }
            AlertsState::List(_) => {
                self.draw_alerts_line(ctx, px, pw, ay, m, t, "No active severe-weather alerts (National Weather Service)");
            }
            AlertsState::NoFeed => {
                self.draw_alerts_line(ctx, px, pw, ay, m, t, "Severe-weather alerts: no free feed covers this region (NWS covers the US only)");
            }
            AlertsState::Loading | AlertsState::Unknown => {
                self.draw_alerts_line(ctx, px, pw, ay, m, t, "Checking severe-weather alerts…");
            }
            AlertsState::Unavailable => {
                self.draw_alerts_line(ctx, px, pw, ay, m, t, "Severe-weather alerts unavailable (couldn't reach the National Weather Service)");
            }
        }
        if !self.radar_note.is_empty() {
            self.status = self.radar_note.clone();
        }
    }

    /// v0.0.44: retained-scene draw. Nodes: backdrop /
    /// sidebar / header / forecast-or-radar content /
    /// status. Typing a place name repaints the sidebar
    /// only; a forecast landing repaints content (+header/
    /// status as they change); an unchanged frame
    /// paints/presents 0. Open-Meteo fetch, radar tiles
    /// and NWS alerts are untouched.
    fn draw(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        let gen = self.theme.generation;
        let sw = weather_sidebar_w(w, &m);
        let caret = markhor_appkit::caret_visible(&m, markhor_appkit::monotonic_ms());
        let today = markhor_appkit::now_local().date;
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
            let places: Vec<String> = self.places.iter()
                .map(|p| format!("{}|{}|{}", p.name, p.lat, p.lon)).collect();
            let results: Vec<String> = self.results.iter()
                .map(|p| format!("{}|{}|{}", p.name, p.lat, p.lon)).collect();
            // v0.0.87: clamp here (and in draw_body) so a
            // resize or removal cannot strand the Locations
            // offset past the end.
            let places_max = (self.places.len() as i32 - places_visible_rows(h, &m)).max(0);
            self.places_scroll = self.places_scroll.clamp(0, places_max);
            let places_scroll = self.places_scroll;
            let places_sb_shown = self.places_scrollbar_shown(&m);
            let places_total = self.places.len();
            let side = (places.join(";"), self.selected, self.f_add.clone(),
                self.f_add_c, self.focus_add, results.join(";"));
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&side.0).u64(side.1 as u64).str(&side.2)
                    .u64(side.3 as u64).bool(side.4).bool(caret && side.4).str(&side.5)
                    .i64(places_scroll as i64).bool(places_sb_shown)
                    .u64(places_total as u64);
            }));
        }
        {
            let b = Bounds::new(sw, 0, (w - sw).max(0), 56.min(h));
            let ctl = self.ctl_fp(b);
            let head = (self.places.get(self.selected).map(|p| p.name.clone()).unwrap_or_default(),
                self.loading, self.fahrenheit, self.view_radar);
            specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&head.0).bool(head.1).bool(head.2).bool(head.3);
            }));
        }
        {
            let b = Bounds::new(sw, 56.min(h), (w - sw).max(0), (status_band_top(h, &m) - 56).max(0));
            let ctl = self.ctl_fp(b);
            let mut tiles: Vec<String> = self.tiles.iter()
                .map(|(k, v)| format!("{:?}={}", k, v.is_some())).collect();
            tiles.sort();
            let place = self.places.get(self.selected)
                .map(|p| format!("{}|{}|{}", p.name, p.lat, p.lon)).unwrap_or_default();
            // v0.0.86: clamp here (and in draw_forecast) so
            // a fetch or resize cannot strand the daily
            // offset past the end.
            let daily_max = (self.daily_total() as i32 - daily_visible_rows(self.w, h, &self.theme.metrics)).max(0);
            self.daily_scroll = self.daily_scroll.clamp(0, daily_max);
            let daily_scroll = self.daily_scroll;
            let daily_sb_shown = self.daily_scrollbar_shown(&m);
            let daily_total = self.daily_total();
            // v0.0.88: clamp here (and in draw_radar) so a
            // resize or a shorter alert list cannot strand
            // the alerts offset past the end.
            let alerts_max = (alerts_total(&self.alerts) as i32 - ALERTS_VISIBLE).max(0);
            self.alerts_scroll = self.alerts_scroll.clamp(0, alerts_max);
            let alerts_scroll = self.alerts_scroll;
            let alerts_sb_shown = self.alerts_scrollbar_shown(&m);
            let alerts_total_n = alerts_total(&self.alerts);
            let content = (self.data.as_ref().map(|d| d.to_string()).unwrap_or_default(),
                self.data_from_cache, self.loading, self.view_radar, self.fahrenheit,
                self.hourly_offset, self.hourly_selected, place,
                self.radar_zoom, self.radar_frame, self.radar_loading,
                self.radar_note.clone(), format!("{:?}", self.radar_frames),
                tiles.join(";"), format!("{:?}", self.alerts), fmt_date(&today));
            specs.push(base(4, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&content.0).bool(content.1).bool(content.2)
                    .bool(content.3).bool(content.4).u64(content.5 as u64)
                    .u64(content.6 as u64).str(&content.7).i32(content.8)
                    .u64(content.9 as u64).bool(content.10).str(&content.11)
                    .str(&content.12).str(&content.13).str(&content.14).str(&content.15)
                    .i64(daily_scroll as i64).bool(daily_sb_shown)
                    .u64(daily_total as u64)
                    .i64(alerts_scroll as i64).bool(alerts_sb_shown)
                    .u64(alerts_total_n as u64);
            }));
        }
        {
            let band_top = status_band_top(h, &m);
            let b = Bounds::new(sw, band_top, (w - sw).max(0), (h - band_top).max(0));
            let ctl = self.ctl_fp(b);
            // draw_radar mirrors radar_note into status; hash
            // both so the strip repaints when either changes.
            // v0.0.207: hash the view too — the band retained
            // a stale forecast daily-row slice under Radar
            // when the status text itself did not change.
            let status = (self.status.clone(), self.radar_note.clone(), self.view_radar);
            specs.push(base(5, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&status.0).str(&status.1).bool(status.2);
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

    /// v0.0.44 scene: fingerprint of the keyboard-focus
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
            // Sidebar: places.
            // v0.0.189: clamp inside the window (a
            // sidebar token wider than the window
            // painted past the edge, pw negative).
            let sw = weather_sidebar_w(w, &m);
            // v0.0.157: bounded sidebar/main lines
            // (was unbounded draw_text).
            let lines = weather_lines_geometry(sw, w - (sw + 28) - 24, 0,
                m.spacing_xs, m.spacing_sm, m.spacing_md, m.spacing_lg,
                m.font_size, m.small_font_size, m.line_height_factor,
                m.spacing_xl, m.field_height, m.button_height);
            markhor_render::set(&ctx, t.colors.c(&t.colors.surface).with_alpha(0.65));
            ctx.rectangle(0.0, 0.0, sw as f64, h as f64);
            let _ = ctx.fill();
            markhor_render::draw_text_box(&ctx, 16.0, 16.0, lines.sidebar_max, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "Locations", false);
            if self.places.is_empty() {
                // Empty sidebar says what belongs here instead
                // of a blank column (round-2 audit).
                markhor_render::draw_text_multiline(&ctx, 16.0, 44.0,
                    lines.sidebar_max, &m.font_family, m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    "No locations yet. Search for your city.", 2, false);
            }
            // v0.0.87: only the visible rows paint/hit (never
            // over the Add location block below); indices stay
            // absolute so selection/reorder/remove are correct
            // when scrolled. Clamp here too (see draw()).
            let places_max = (self.places.len() as i32 - places_visible_rows(h, &m)).max(0);
            self.places_scroll = self.places_scroll.clamp(0, places_max);
            let places_first = self.places_scroll as usize;
            let places_last = (places_first + places_visible_rows(h, &m) as usize)
                .min(self.places.len());
            let row = place_row_geom(sw);
            let mut y = PLACES_TOP;
            for (i, p) in self.places.iter().enumerate()
                .skip(places_first).take(places_last - places_first) {
                // 2026-12-17 proof: bubble/hits are the row
                // height (was fixed 30, large-text name ink
                // spilled below the selection) and every
                // line is ink-centred in it.
                let rh = places_row_h(&m);
                if i == self.selected {
                    markhor_render::fill_rounded(&ctx, 8.0, y as f64, pane_text_w(sw, 16) as f64, rh as f64, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
                }
                markhor_render::draw_text_box_vcenter(&ctx, 18.0, y as f64, row.name_w as f64, rh as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &p.name, false);
                markhor_render::draw_text_box_vcenter(&ctx, (row.up_x + 2) as f64, y as f64, (row.ctl_w - 2).max(0) as f64, rh as f64, &m.font_family, m.caption_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text_secondary), "↑", true);
                self.hits.push(row.up_x, y, row.ctl_w, rh, &format!("place:up:{}", i));
                markhor_render::draw_text_box_vcenter(&ctx, (row.down_x + 2) as f64, y as f64, (row.ctl_w - 2).max(0) as f64, rh as f64, &m.font_family, m.caption_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text_secondary), "↓", true);
                self.hits.push(row.down_x, y, row.ctl_w, rh, &format!("place:down:{}", i));
                markhor_render::draw_text_box_vcenter(&ctx, (row.remove_x + 2) as f64, y as f64, (row.ctl_w - 2).max(0) as f64, rh as f64, &m.font_family, m.font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text_secondary), "×", true);
                self.hits.push(row.remove_x, y, row.remove_w, rh, &format!("place:remove:{}", i));
                self.hits.push(8, y, row.place_w, rh, &format!("place:{}", i));
                y += places_pitch(&m);
            }
            self.paint_places_scrollbar(&ctx, &m, &t);
            // R66: with no places the search lives in the
            // main pane (below), not duplicated here.
            if !self.places.is_empty() {
            let fy = h - lines.addloc_block_h;
            markhor_render::draw_text_box(&ctx, 16.0, fy as f64, lines.sidebar_max, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "Add location", false);
            markhor_appkit::text_field(&ctx, &mut self.hits, 12, fy + lines.addloc_off, pane_text_w(sw, 24), &self.f_add, self.f_add_c, self.focus_add, "City name", "field:add", &m, &t);
            markhor_appkit::button_state(&ctx, &mut self.hits, 12, fy + lines.addloc_search_off, pane_text_w(sw, 24), "Search", !self.f_add.trim().is_empty(), "place:add",
                markhor_appkit::ControlState { disabled: self.f_add.trim().is_empty(), ..Default::default() }, &m, &t);
            for (i, r) in self.results.iter().enumerate() {
                let ry = fy - 36 - i as i32 * 32;
                if ry < 60 { break; }
                markhor_appkit::button(&ctx, &mut self.hits, 12, ry, pane_text_w(sw, 24), &r.name, false, &format!("result:{}", i), &m, &t);
            }
            }
            // Main.
            let px = sw + 28;
            let pw = w - px - 24;
            let Some(place) = self.places.get(self.selected).cloned() else {
                // Fresh profile: no location yet, honestly.
                let g = weather_empty_geom(px, pw, 0,
                    markhor_render::text_size(&ctx, &m.font_family, m.font_size,
                        markhor_render::Weight::Normal,
                        "Search for your city under Add location and click a result.").0.ceil() as i32,
                    h, &m);
                if self.empty_log != "no-location" {
                    println!("WEATHER_NO_LOCATION places=0");
                    self.empty_log = "no-location".into();
                }
                let hint_bottom = markhor_appkit::empty_state_w(&ctx, &mut self.icons, "markhor-weather",
                    "No location yet",
                    "Search for your city and click a result. Markhor does not guess where you live.",
                    g.cx as f64, h as f64 / 2.0 - 70.0, g.w as f64, &m, &t);
                // R66 redesign: the search itself is the
                // empty state's primary action, centred in
                // the main pane with results under it —
                // was a CTA that only focused a distant
                // sidebar-bottom field.
                let form_w = g.w.clamp(240, 420).min(pw.max(0));
                let form_x = g.cx - form_w / 2;
                let form_y = hint_bottom as i32 + m.spacing_lg;
                let search_w = markhor_appkit::button_width(&ctx, "Search", &m).max(84);
                markhor_appkit::text_field(&ctx, &mut self.hits, form_x, form_y,
                    (form_w - search_w - m.spacing_sm).max(80),
                    &self.f_add, self.f_add_c, self.focus_add,
                    "City name", "field:add", &m, &t);
                markhor_appkit::button_state(&ctx, &mut self.hits,
                    form_x + form_w - search_w, form_y + 1, search_w,
                    "Search", !self.f_add.trim().is_empty(), "place:add",
                    markhor_appkit::ControlState { disabled: self.f_add.trim().is_empty(), ..Default::default() }, &m, &t);
                for (i, r) in self.results.iter().enumerate() {
                    let ry = form_y + m.field_height + m.spacing_sm + i as i32 * 36;
                    if ry + 32 > h - m.spacing_lg { break; }
                    markhor_appkit::button(&ctx, &mut self.hits, form_x, ry,
                        form_w, &r.name, false, &format!("result:{}", i), &m, &t);
                }
                if !self.status.is_empty() {
                    markhor_render::draw_text_box_vcenter(&ctx, px as f64, status_band_top(h, &m) as f64, status_max_w(w, px, m.spacing_lg), m.weather_status_band_height.clamp(0, h.max(0)) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.status, false);
                }
                markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
                return;
            };
            // v0.0.160: header buttons sized to their
            // measured canonical labels, right-anchored;
            // the place title bounds before them.
            let meas = |text: &str| -> i32 {
                markhor_render::text_size(&ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, text).0.ceil() as i32
            };
            let header = weather_header_daily_geometry(w, pw, m.spacing_md,
                m.row_padding_x, meas("Forecast"), meas("Radar"),
                meas("Loading…"), meas("°F"), 0, 0);
            markhor_render::draw_text_box(&ctx, px as f64, 16.0, (header.forecast_x - m.spacing_md - px).max(0) as f64, &m.font_family, m.title_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), &place.name, false);
            markhor_appkit::button(&ctx, &mut self.hits, header.refresh_x, 16, header.refresh_w, if self.loading { "Loading…" } else { "Refresh" }, false, "refresh", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, header.units_x, 16, header.units_w, if self.fahrenheit { "°F" } else { "°C" }, false, "units:toggle", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, header.forecast_x, 16, header.forecast_w, "Forecast", !self.view_radar, "view:forecast", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, header.radar_x, 16, header.radar_w, "Radar", self.view_radar, "view:radar", &m, &t);
            if self.view_radar {
                self.draw_radar(&ctx, px, pw, &m, &t);
            } else if self.loading && self.data.is_none() {
                markhor_render::draw_text_box(&ctx, px as f64, 90.0, lines.main_max, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Fetching the latest forecast from Open-Meteo…", false);
            } else if let Some(data) = self.data.clone() {
                self.draw_forecast(&ctx, &data, px, pw, &m, &t);
            } else {
                // v0.0.189: pane-bounded empty state
                // (weather_empty_geom; 600 box exact
                // at 900, centre on the pane).
                let hint = "Offline or Open-Meteo unreachable — no invented numbers. Press Retry.";
                let g = weather_empty_geom(px, pw,
                    markhor_appkit::button_width(&ctx, "Retry", &m),
                    markhor_render::text_size(&ctx, &m.font_family, m.font_size,
                        markhor_render::Weight::Normal, hint).0.ceil() as i32,
                    h, &m);
                let log = format!(
                    "px={} pw={} cx={} w={} retry_x={} retry_w={} retry_y={} forecast_x={} forecast_w={} radar_w={} units_w={} refresh_w={}",
                    px, pw.max(0), g.cx, g.w, g.retry_x, g.retry_w, g.retry_y,
                    header.forecast_x, header.forecast_w,
                    header.radar_w, header.units_w, header.refresh_w);
                if log != self.empty_log {
                    println!("WEATHER_EMPTY {}", log);
                    self.empty_log = log;
                }
                markhor_appkit::empty_state_w(&ctx, &mut self.icons, "markhor-weather", "No forecast available", hint, g.cx as f64, h as f64 / 2.0 - 20.0, g.w as f64, &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, g.retry_x, g.retry_y, g.retry_w, "Retry", true, "refresh", &m, &t);
            }
            if !self.status.is_empty() {
                // v0.0.122: boxed status line (was
                // unbounded; a long place name in
                // the offline line ran past the
                // edge).
                let (linew, _) = markhor_render::text_size(&ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &self.status);
                let status_max = status_max_w(w, px, m.spacing_lg);
                let status_log = format!("line_w={} max_w={} x={} w={} chars={}",
                    linew.round() as i32, status_max.round() as i32, px, w,
                    self.status.chars().count());
                if !self.status_log.contains(&status_log) {
                    println!("WEATHER_STATUS {}", status_log);
                    self.status_log.push(status_log);
                }
                // 2026-12-17: ink-centred in the band (was
                // band_top + band/3, large-text descenders
                // clipped at the window bottom).
                markhor_render::draw_text_box_vcenter(&ctx, px as f64, status_band_top(h, &m) as f64, status_max, m.weather_status_band_height.clamp(0, h.max(0)) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.status, false);
            }
            markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        }
    }

    /// v0.0.157: log the weather-lines geometry
    /// with every canonical line measured (incl.
    /// the fetching / map-tiles / no-hourly lines
    /// this view cannot show), for the proof.
    fn log_weather_lines(&mut self, ctx: &cairo::Context, px: i32, pw: i32, lines: &WeatherLines, m: &markhor_theme::Metrics) {
        let meas = |size: f64, weight: markhor_render::Weight, text: &str| -> i32 {
            markhor_render::text_size(ctx, &m.font_family, size, weight, text).0.round() as i32
        };
        // v0.0.160 header/daily geometry, canonical
        // labels measured.
        let hd = weather_header_daily_geometry(self.w, pw, m.spacing_md,
            m.row_padding_x,
            meas(m.font_size, markhor_render::Weight::Normal, "Forecast"),
            meas(m.font_size, markhor_render::Weight::Normal, "Radar"),
            meas(m.font_size, markhor_render::Weight::Normal, "Loading…"),
            meas(m.font_size, markhor_render::Weight::Normal, "°F"),
            meas(m.font_size, markhor_render::Weight::Semibold, "Wednesday"),
            meas(m.font_size, markhor_render::Weight::Normal, "104°F / 104°F"));
        let log = format!(
            "font_size_x10={} w={} sw={} place_name_w={} place_ctl_w={} px={} pw={} sidebar_max={} locations_w={} addloc_w={} main_max={} fetch_w={} hourly_w={} next24_w={} nohourly_w={} tenday_w={} hero_temp_max={} hero_temp_w={} hero_label_max={} hero_label_w={} feels_w={} cards_x_off={} card_w={} card_text_max={} card_key_w={} card_val_w={} map_max={} map_w={} label_y={} details_y={} hourly_y={} next_y={} card_h={} card_value_off={} addloc_off={} forecast_x={} forecast_btn_w={} forecast_w={} radar_btn_w={} radar_w={} units_btn_w={} refresh_btn_w={} loading_w={} daily_day_max={} wed_w={} daily_icon_off={} daily_label_off={} daily_label_max={} daily_temps_off={} daily_temps_max={} daily_temps_w={} daily_pitch={} strip_y={} strip_h={} precip_off={} detail_y={} daily_heading_y={} daily_top={} addloc_search_off={} addloc_block_h={} status_top={} daily_visible={} daily_last_bottom={} card_gap={} hourly_gap={} card_pad={} section_gap={} header_gap=12 cols={}",
            (m.font_size * 10.0).round() as i32, self.w, weather_sidebar_w(self.w, m), place_row_geom(weather_sidebar_w(self.w, m)).name_w, place_row_geom(weather_sidebar_w(self.w, m)).ctl_w, px, pw,
            lines.sidebar_max.round() as i32,
            meas(m.small_font_size, markhor_render::Weight::Semibold, "Locations"),
            meas(m.small_font_size, markhor_render::Weight::Semibold, "Add location"),
            lines.main_max.round() as i32,
            meas(m.font_size, markhor_render::Weight::Normal, "Fetching the latest forecast from Open-Meteo…"),
            meas(m.font_size, markhor_render::Weight::Semibold, "Hourly Forecast"),
            meas(m.small_font_size, markhor_render::Weight::Normal, "Next 24 hours"),
            meas(m.font_size, markhor_render::Weight::Normal, "No hourly forecast in this data"),
            meas(m.font_size, markhor_render::Weight::Semibold, "10-Day Forecast"),
            lines.hero_temp_max.round() as i32,
            meas(lines.hero_temp_size, markhor_render::Weight::Bold, "104°F"),
            lines.hero_label_max.round() as i32,
            meas(m.font_size, markhor_render::Weight::Normal, "Thunderstorm with hail"),
            meas(m.font_size, markhor_render::Weight::Normal, "Feels like 104°F"),
            lines.cards_x_off, lines.card_w,
            lines.card_text_max.round() as i32,
            meas(m.small_font_size, markhor_render::Weight::Semibold, "Humidity"),
            meas(m.font_size, markhor_render::Weight::Semibold, "1015 hPa"),
            lines.map_max.round() as i32,
            meas(m.small_font_size, markhor_render::Weight::Normal, "Some map tiles unavailable offline"),
            lines.label_y, lines.details_y, lines.hourly_y, lines.next_y,
            lines.card_h, lines.card_value_off, lines.addloc_off,
            hd.forecast_x, hd.forecast_w,
            meas(m.font_size, markhor_render::Weight::Normal, "Forecast"),
            hd.radar_w,
            meas(m.font_size, markhor_render::Weight::Normal, "Radar"),
            hd.units_w,
            hd.refresh_w,
            meas(m.font_size, markhor_render::Weight::Normal, "Loading…"),
            hd.daily_day_max.round() as i32,
            meas(m.font_size, markhor_render::Weight::Semibold, "Wednesday"),
            hd.daily_icon_off, hd.daily_label_off,
            hd.daily_label_max.round() as i32,
            hd.daily_temps_off, hd.daily_temps_max.round() as i32,
            meas(m.font_size, markhor_render::Weight::Normal, "104°F / 104°F"),
            daily_pitch(m),
            lines.strip_y, lines.strip_h, lines.strip_precip_off,
            lines.detail_y, lines.daily_heading_y, lines.daily_top,
            lines.addloc_search_off, lines.addloc_block_h,
            status_band_top(self.h, m),
            daily_visible_rows(self.w, self.h, m),
            lines.daily_top + (daily_visible_rows(self.w, self.h, m) - 1) * daily_pitch(m)
                + daily_pitch(m) - m.spacing_xs,
            m.spacing_lg, m.spacing_md, m.spacing_lg, m.spacing_lg, lines.card_cols);
        if !self.lines_log.contains(&log) {
            println!("WEATHER_LINES {}", log);
            self.lines_log.push(log);
        }
    }

    fn draw_forecast(&mut self, ctx: &cairo::Context, data: &serde_json::Value, px: i32, pw: i32, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let cur = &data["current"];
        let temp = cur["temperature_2m"].as_f64();
        let code = cur["weather_code"].as_i64().unwrap_or(-1);
        let (label, icon) = wmo(code);
        self.icons.draw_icon(ctx, icon, "", px as f64, 64.0, 84.0);
        // v0.0.157: bounded hero lines; the detail
        // cards yield/shrink for the measured label
        // (was unbounded draw_text running under
        // the cards at larger text sizes).
        let (label_w, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, label);
        let lines = weather_lines_geometry(weather_sidebar_w(self.w, m), pw, label_w.round() as i32, m.spacing_xs, m.spacing_sm, m.spacing_md, m.spacing_lg, m.font_size, m.small_font_size, m.line_height_factor, m.spacing_xl, m.field_height, m.button_height);
        self.log_weather_lines(ctx, px, pw, &lines, m);
        markhor_render::draw_text_box(ctx, (px + 100) as f64, 66.0, lines.hero_temp_max, &m.font_family, lines.hero_temp_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), &self.temp_opt(temp), false);
        markhor_render::draw_text_box(ctx, (px + 102) as f64, lines.label_y as f64, lines.hero_label_max, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), label, false);
        let details = format!("Feels like {}", self.temp_opt(cur["apparent_temperature"].as_f64()));
        markhor_render::draw_text_box(ctx, (px + 102) as f64, lines.details_y as f64, lines.hero_label_max, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &details, false);
        // Hero summary from real fields only: today's
        // high/low and rain chance; a missing field drops
        // its segment instead of inventing a value.
        let mut summary_parts: Vec<String> = Vec::new();
        if let (Some(hi), Some(lo)) = (
            data["daily"]["temperature_2m_max"][0].as_f64(),
            data["daily"]["temperature_2m_min"][0].as_f64(),
        ) {
            summary_parts.push(format!("H {} · L {}", self.temp(hi), self.temp(lo)));
        }
        if let Some(rain) = data["daily"]["precipitation_probability_max"][0].as_i64() {
            summary_parts.push(format!("Rain {}%", rain));
        }
        if !summary_parts.is_empty() && m.font_size <= 14.0 {
            markhor_render::draw_text_box(ctx, (px + 102) as f64, lines.summary_y as f64, lines.hero_label_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &summary_parts.join("  ·  "), false);
        }
        if lines.cards_shown && lines.card_cols == 3 {
            markhor_render::draw_text_box(ctx, (px + lines.cards_x_off) as f64, lines.cards_header_y as f64, (pw - lines.cards_x_off).max(0) as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Conditions", false);
        }
        // Details grid (real fields; missing = em dash, never invented).
        let sunrise = data["daily"]["sunrise"][0].as_str().and_then(|s| s.get(11..16)).unwrap_or("—").to_string();
        let sunset = data["daily"]["sunset"][0].as_str().and_then(|s| s.get(11..16)).unwrap_or("—").to_string();
        let uv = data["daily"]["uv_index_max"][0].as_f64().map(|v| format!("{:.1}", v)).unwrap_or_else(|| "—".into());
        let pressure = cur["pressure_msl"].as_f64().map(|v| format!("{:.0} hPa", v)).unwrap_or_else(|| "—".into());
        let grid = [("Humidity", format!("{}%", cur["relative_humidity_2m"].as_i64().unwrap_or(0))),
            ("Wind", format!("{:.0} km/h", cur["wind_speed_10m"].as_f64().unwrap_or(0.0))),
            ("UV Index", uv), ("Pressure", pressure),
            ("Sunrise", sunrise), ("Sunset", sunset)];
        for (i, (k, v)) in grid.iter().enumerate() {
            // 2026-12-17: grid top/gap from the vertical
            // chain (cards_top, spacing_sm rows); the
            // strip below is derived from this grid's
            // bottom, so they can never overlap.
            let cols = lines.card_cols.max(1);
            let gx = px + lines.cards_x_off + (i as i32 % cols) * (lines.card_w + m.spacing_lg);
            let gy = lines.cards_top + (i as i32 / cols) * (lines.card_h + if m.font_size > 14.0 { m.spacing_sm } else { m.spacing_lg });
            if lines.cards_shown {
                markhor_render::fill_rounded(ctx, gx as f64, gy as f64, lines.card_w as f64, lines.card_h as f64, m.radius_md, t.colors.c(&t.colors.surface).with_alpha(0.7));
                markhor_render::draw_text_box(ctx, (gx + m.spacing_lg) as f64, (gy + m.spacing_sm) as f64, lines.card_text_max, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), k, false);
                markhor_render::draw_text_box(ctx, (gx + m.spacing_lg) as f64, (gy + lines.card_value_off) as f64, lines.card_text_max, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), v, false);
            }
        }
        // Hourly forecast: next 24 hours from the place's current
        // hour, as a scrollable strip of hour cells. Layout (all
        // y absolute): heading 186, subline 204, strip 226..314,
        // detail line 320, daily heading 346 — at the default
        // 900x600 that leaves the daily list 8 rows above the
        // status line, more when the window is taller; the
        // rest scroll (v0.0.86).
        let entries = hourly_entries(data);
        if !self.hourly_printed {
            println!("WEATHER_HOURLY count={} first={}", entries.len(), entries.first().map(|e| e.time.as_str()).unwrap_or("-"));
            self.hourly_printed = true;
        }
        markhor_render::draw_text_box(ctx, px as f64, lines.hourly_y as f64, lines.main_max, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Hourly Forecast", false);
        markhor_render::draw_text_box(ctx, px as f64, lines.next_y as f64, lines.main_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Next 24 hours", false);
        let strip_y = lines.strip_y;
        let strip_h = lines.strip_h;
        if entries.is_empty() {
            markhor_render::draw_text_box(ctx, px as f64, (strip_y + 8) as f64, lines.main_max, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "No hourly forecast in this data", false);
        } else {
            let capacity = hourly_capacity(pw);
            let max_offset = entries.len().saturating_sub(capacity.min(entries.len()));
            self.hourly_offset = self.hourly_offset.min(max_offset);
            self.hourly_selected = self.hourly_selected.min(entries.len() - 1);
            // ‹ › buttons at the strip ends (20px wide, full strip
            // height); cells fill the space between the 4px gaps.
            // v0.0.189: strip buttons/cells bounded
            // inside the pane (next sat at px+pw-20
            // unbounded, cell_w went negative below
            // pw=48; exact while pw >= 48).
            let strip_btn_w = 20.min(pw.max(0));
            for (bx, glyph, action, enabled) in [
                (px, "‹", "hourly:prev", self.hourly_offset > 0),
                (px + pw.max(0) - strip_btn_w, "›", "hourly:next", self.hourly_offset < max_offset),
            ] {
                markhor_render::fill_rounded(ctx, bx as f64, strip_y as f64, strip_btn_w as f64, strip_h as f64, m.selection_radius, t.colors.c(&t.colors.surface).with_alpha(0.7));
                let fg = if enabled { t.colors.c(&t.colors.text) } else { t.colors.c(&t.colors.text_secondary) };
                markhor_render::draw_text_box_vcenter(ctx, bx as f64, strip_y as f64, strip_btn_w as f64, strip_h as f64, &m.font_family, m.font_size, markhor_render::Weight::Bold, fg, glyph, true);
                self.hits.push(bx, strip_y, strip_btn_w, strip_h, action);
            }
            // Each hour is its own card, 12px from its
            // neighbours and from the ‹ › buttons.
            let avail = pane_text_w(pw, 40 + 24);
            let cell_w = (avail - (capacity as i32 - 1) * m.spacing_md) / capacity as i32;
            let shown = capacity.min(entries.len() - self.hourly_offset);
            for k in 0..shown {
                let i = self.hourly_offset + k;
                let e = &entries[i];
                let cx = px + 32.min(pw.max(0)) + k as i32 * (cell_w + m.spacing_md);
                let cell_fill = if i == self.hourly_selected {
                    t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA)
                } else {
                    t.colors.c(&t.colors.surface).with_alpha(0.7)
                };
                markhor_render::fill_rounded(ctx, cx as f64, strip_y as f64, cell_w.max(0) as f64, strip_h as f64, m.radius_md, cell_fill);
                let hour = e.time.get(11..13).unwrap_or("--");
                let label = if i == 0 { "Now".to_string() } else { format!("{}:00", hour) };
                markhor_render::draw_text_box(ctx, cx as f64, (strip_y + m.spacing_sm) as f64, cell_w as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &label, true);
                let (_, ic) = wmo(e.code);
                let icon_w = 28.min(cell_w.max(0));
                self.icons.draw_icon(ctx, ic, "", (cx + (cell_w.max(0) - icon_w) / 2) as f64, (strip_y + lines.strip_icon_off) as f64, icon_w as f64);
                markhor_render::draw_text_box(ctx, cx as f64, (strip_y + lines.strip_temp_off) as f64, cell_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &self.temp(e.temp), true);
                // Precipitation probability: accent "40%" when
                // present and > 0, an em dash otherwise (0 or
                // missing — e.g. an old cache — alike).
                let (precip, precip_fg) = match e.precip_prob {
                    Some(p) if p > 0 => (format!("{}%", p), t.colors.c(&t.colors.accent)),
                    _ => ("—".to_string(), t.colors.c(&t.colors.text_secondary)),
                };
                markhor_render::draw_text_box(ctx, cx as f64, (strip_y + lines.strip_precip_off) as f64, cell_w as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, precip_fg, &precip, true);
                self.hits.push(cx, strip_y, cell_w, strip_h, &format!("hourly:{}", i));
            }
            // Detail line for the selected hour; em dash for any
            // field the data does not carry.
            let e = &entries[self.hourly_selected];
            let detail = format!(
                "{}:00 · Feels like {} · Wind {} · Humidity {} · Precipitation {} ({})",
                e.time.get(11..13).unwrap_or("--"),
                e.feels.map(|v| self.temp(v)).unwrap_or_else(|| "—".into()),
                e.wind.map(|v| format!("{:.0} km/h", v)).unwrap_or_else(|| "—".into()),
                e.humidity.map(|v| format!("{}%", v)).unwrap_or_else(|| "—".into()),
                e.precip_mm.map(|v| format!("{:.1} mm", v)).unwrap_or_else(|| "—".into()),
                e.precip_prob.map(|v| format!("{}%", v)).unwrap_or_else(|| "—".into()),
            );
            markhor_render::draw_text_box(ctx, px as f64, lines.detail_y as f64, pw.max(0) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &detail, false);
        }
        // Daily list.
        let dmax = data["daily"]["temperature_2m_max"].as_array().cloned().unwrap_or_default();
        let dmin = data["daily"]["temperature_2m_min"].as_array().cloned().unwrap_or_default();
        let dcodes = data["daily"]["weather_code"].as_array().cloned().unwrap_or_default();
        let dtimes = data["daily"]["time"].as_array().cloned().unwrap_or_default();
        let mut y = lines.daily_heading_y;
        markhor_render::draw_text_box(ctx, px as f64, y as f64, lines.main_max, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "10-Day Forecast", false);
        y = lines.daily_top;
        // v0.0.86: clamp here too so a fetch or resize
        // cannot strand the offset past the end; rows keep
        // absolute indices so weekday names stay correct.
        let daily_total = dmax.len().min(10);
        let daily_max = (daily_total as i32 - daily_visible_rows(self.w, self.h, &self.theme.metrics)).max(0);
        self.daily_scroll = self.daily_scroll.clamp(0, daily_max);
        let today = markhor_appkit::now_local().date;
        // v0.0.160: daily columns shift uniformly for
        // the measured canonical day/temperature
        // widths; the condition label bounds before
        // the temperature column (see geometry fn).
        let daily = weather_header_daily_geometry(self.w, pw, m.spacing_md,
            m.row_padding_x, 0, 0, 0, 0,
            markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Semibold, "Wednesday").0.ceil() as i32,
            markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, "104°F / 104°F").0.ceil() as i32);
        // v0.0.207: paint exactly the bounded visible
        // count (daily_visible_rows), so no row can
        // cross into the status band; the rest scroll.
        let daily_last = (self.daily_scroll as usize
            + daily_visible_rows(self.w, self.h, &self.theme.metrics) as usize)
            .min(daily_total);
        // The 10-day rows live in one card (heading
        // outside it), inset 16px, hairlines between
        // rows; the scrollbar gutter stays clear.
        let daily_card_y = lines.daily_top - m.spacing_md;
        let daily_card_h = (status_band_top(self.h, m) - m.spacing_sm - daily_card_y).max(0);
        markhor_render::fill_rounded(ctx, px as f64, daily_card_y as f64, (pw - m.spacing_sm).max(0) as f64, daily_card_h as f64, m.radius_md, t.colors.c(&t.colors.surface).with_alpha(0.7));
        // Week temperature range for the per-day bars.
        let week_lo = dmin.iter().take(10).filter_map(|v| v.as_f64()).fold(f64::INFINITY, f64::min);
        let week_hi = dmax.iter().take(10).filter_map(|v| v.as_f64()).fold(f64::NEG_INFINITY, f64::max);
        let week_span = (week_hi - week_lo).max(1.0);
        let bar_w = 72i32;
        let bar_x = px + daily.daily_temps_off - bar_w - m.spacing_lg;
        let show_bar = bar_x > px + daily.daily_label_off + 48;
        for i in (self.daily_scroll as usize)..daily_last {
            let (lbl, ic) = wmo(dcodes.get(i).and_then(|c| c.as_i64()).unwrap_or(0));
            let day_name = if i == 0 {
                "Today".to_string()
            } else {
                let d = markhor_appkit::civil_from_days(markhor_appkit::days_from_civil(today.y, today.m, today.d) + i as i64);
                markhor_appkit::WEEKDAYS[markhor_appkit::weekday(d.y, d.m, d.d)].to_string()
            };
            let _ = dtimes;
            let inset = m.spacing_lg;
            markhor_render::draw_text_box(ctx, (px + inset) as f64, y as f64, (daily.daily_day_max - inset as f64).max(0.0), &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &day_name, false);
            self.icons.draw_icon(ctx, ic, "", (px + inset + daily.daily_icon_off) as f64, (y - 4) as f64, 24.0);
            let label_max = if show_bar {
                ((bar_x - m.spacing_md) - (px + inset + daily.daily_label_off)).max(0) as f64
            } else {
                daily.daily_label_max
            };
            markhor_render::draw_text_box(ctx, (px + inset + daily.daily_label_off) as f64, y as f64, label_max, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), lbl, false);
            if show_bar {
                let lo = dmin.get(i).and_then(|v| v.as_f64()).unwrap_or(week_lo);
                let hi = dmax.get(i).and_then(|v| v.as_f64()).unwrap_or(week_hi);
                let bx = bar_x as f64 + (lo - week_lo) / week_span * bar_w as f64;
                let bw = (((hi - lo) / week_span) * bar_w as f64).max(6.0);
                markhor_render::fill_rounded(ctx, bar_x as f64, (y + 7) as f64, bar_w as f64, 5.0, 2.5, t.colors.c(&t.colors.text_secondary).with_alpha(0.18));
                markhor_render::fill_rounded(ctx, bx, (y + 7) as f64, bw, 5.0, 2.5, t.colors.c(&t.colors.accent).with_alpha(0.75));
            }
            markhor_render::draw_text_box(ctx, (px + daily.daily_temps_off - inset) as f64, y as f64, daily.daily_temps_max, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &format!("{} / {}", self.temp_opt(dmin.get(i).and_then(|v| v.as_f64())), self.temp_opt(dmax.get(i).and_then(|v| v.as_f64()))), false);
            if i + 1 < daily_last {
                markhor_render::fill_rounded(ctx, (px + inset) as f64, (y + daily_pitch(&m) - 5) as f64, (pw - m.spacing_sm - 2 * inset).max(0) as f64, 1.0, 0.5, t.colors.c(&t.colors.text_secondary).with_alpha(0.14));
            }
            y += daily_pitch(&m);
        }
        self.paint_daily_scrollbar(ctx, m, t);
    }

    fn act(&mut self, action: &str) {
        if action == "about" {
            markhor_core::apps::launch(&["markhor-settings".into(), "--about-app".into(), "markhor-weather".into()]);
            return;
        }
        if action == "view:radar" || action == "view:forecast" {
            self.view_radar = action == "view:radar";
            println!("WEATHER_VIEW radar={}", self.view_radar);
            if self.view_radar {
                self.start_radar();
            }
        } else if action == "radar:zoom-in" || action == "radar:zoom-out" {
            if self.radar_zoom == 0 {
                self.radar_zoom = self.theme.metrics.weather_radar_zoom.clamp(3, 12);
            }
            self.radar_zoom = (self.radar_zoom + if action == "radar:zoom-in" { 1 } else { -1 }).clamp(3, 12);
            println!("WEATHER_RADAR_ZOOM zoom={}", self.radar_zoom);
        } else if action == "radar:frame-prev" || action == "radar:frame-next" {
            if !self.radar_frames.is_empty() {
                self.radar_frame = if action == "radar:frame-prev" {
                    self.radar_frame.saturating_sub(1)
                } else {
                    (self.radar_frame + 1).min(self.radar_frames.len() - 1)
                };
                println!("WEATHER_RADAR_FRAME index={} time={}", self.radar_frame, self.radar_frames[self.radar_frame].0);
            }
        } else if action == "hourly:prev" || action == "hourly:next" {
            let count = self.data.as_ref().map(|d| hourly_entries(d).len()).unwrap_or(0);
            let pw = self.w - (weather_sidebar_w(self.w, &self.theme.metrics) + 28) - 24;
            let capacity = hourly_capacity(pw);
            let max_offset = count.saturating_sub(capacity.min(count));
            self.hourly_offset = if action == "hourly:prev" {
                self.hourly_offset.saturating_sub(6)
            } else {
                (self.hourly_offset + 6).min(max_offset)
            };
            println!("WEATHER_HOURLY_OFFSET offset={} selected={}", self.hourly_offset, self.hourly_selected);
        } else if let Some(i) = action.strip_prefix("hourly:").and_then(|s| s.parse::<usize>().ok()) {
            let entries = self.data.as_ref().map(|d| hourly_entries(d)).unwrap_or_default();
            if let Some(e) = entries.get(i) {
                self.hourly_selected = i;
                println!("WEATHER_HOURLY_SELECT index={} time={}", i, e.time);
            }
        } else if action == "units:toggle" {
            self.fahrenheit = !self.fahrenheit;
            save_places(&self.places, self.fahrenheit);
            println!("WEATHER_UNITS fahrenheit={}", self.fahrenheit);
        } else if action == "copy-summary" {
            let Some(place) = self.places.get(self.selected) else { self.draw(); return };
            let text = format!("{} {}", place.name, self.data.as_ref().map(|d| self.temp_opt(d["current"]["temperature_2m"].as_f64())).unwrap_or_default());
            self.clip.set_text(&self.conn, &text);
            self.status = "Summary copied".into();
        } else if let Some(i) = action.strip_prefix("result:").and_then(|s| s.parse::<usize>().ok()) {
            if let Some(p) = self.results.get(i).cloned() {
                self.places.push(p);
                self.selected = self.places.len() - 1;
                // v0.0.87: scroll the new place into view.
                self.places_scroll = (self.places.len() as i32
                    - places_visible_rows(self.h, &self.theme.metrics)).max(0);
                self.results.clear();
                save_places(&self.places, self.fahrenheit);
                self.data = None;
                self.start_fetch();
            }
        } else if let Some(i) = action.strip_prefix("place:up:").and_then(|s| s.parse::<usize>().ok()) {
            if i > 0 && i < self.places.len() {
                self.places.swap(i, i - 1);
                if self.selected == i { self.selected = i - 1; } else if self.selected == i - 1 { self.selected = i; }
                save_places(&self.places, self.fahrenheit);
                println!("WEATHER_REORDER order={}", self.places.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(","));
            }
        } else if let Some(i) = action.strip_prefix("place:down:").and_then(|s| s.parse::<usize>().ok()) {
            if i + 1 < self.places.len() {
                self.places.swap(i, i + 1);
                if self.selected == i { self.selected = i + 1; } else if self.selected == i + 1 { self.selected = i; }
                save_places(&self.places, self.fahrenheit);
                println!("WEATHER_REORDER order={}", self.places.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(","));
            }
        } else if let Some(i) = action.strip_prefix("place:remove:") {
            if let Ok(i) = i.parse::<usize>() {
                // The LAST location can go too (audit
                // S13-188): the app returns to its honest
                // "No location yet" empty state.
                if i < self.places.len() {
                    let gone = self.places.remove(i);
                    // Keep the selection on the same place
                    // (absolute indices shift under it); the
                    // scroll offset is clamped in draw().
                    if i < self.selected {
                        self.selected -= 1;
                    } else if self.selected >= self.places.len() {
                        self.selected = self.places.len().saturating_sub(1);
                    }
                    save_places(&self.places, self.fahrenheit);
                    self.data = None;
                    self.results.clear();
                    self.status = format!("Removed {}", gone.name);
                    println!("WEATHER_REMOVE name={} places={}", gone.name, self.places.len());
                    self.start_fetch();
                }
            }
        } else if let Some(i) = place_index(action) {
            if i != self.selected && i < self.places.len() {
                self.selected = i;
                self.data = None;
                self.status.clear();
                self.start_fetch();
                if self.view_radar {
                    self.start_radar();
                }
            }
        } else {
            match action {
                "refresh" => {
                    self.status.clear();
                    self.radar_note.clear();
                    self.start_fetch();
                    if self.view_radar {
                        self.start_radar();
                    }
                }
                "field:add" => self.focus_add = true,
                "place:add" => {
                    let q = self.f_add.trim().to_string();
                    if !q.is_empty() {
                        self.results = geocode_multi(&q);
                        println!("WEATHER_SEARCH query={} results={}", q, self.results.len());
                        self.status = if self.results.is_empty() {
                            format!("No results for {} (offline, or no match)", q)
                        } else {
                            format!("{} result(s) for {} — click one to add", self.results.len(), q)
                        };
                    }
                }
                _ => {}
            }
        }
        self.draw();
    }

    // ---- Item I1: place row context menu ----

    fn open_place_menu(&mut self, i: usize, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        if i >= self.places.len() {
            return;
        }
        self.menu_place = Some(i);
        let mut items = vec![MenuItem::new("Refresh", "ctx:refresh"), MenuItem::new("Move Up", "ctx:up"), MenuItem::new("Move Down", "ctx:down")];
        items.push(MenuItem::separator());
        items.push(MenuItem::new("Remove Location", "ctx:remove"));
        self.menu.open(&self.conn, x, y, items);
        println!("WEATHER_MENU idx={}", i);
    }

    fn weather_menu_action(&mut self, action: &str) {
        println!("WEATHER_MENU_ACTION action={}", action);
        match action {
            "ctx:refresh" => {
                if let Some(i) = self.menu_place {
                    if i != self.selected {
                        self.selected = i;
                        self.data = None;
                        self.status.clear();
                    }
                    self.start_fetch();
                }
            }
            "ctx:up" => { if let Some(i) = self.menu_place { self.act(&format!("place:up:{}", i)); } }
            "ctx:down" => { if let Some(i) = self.menu_place { self.act(&format!("place:down:{}", i)); } }
            "ctx:remove" => {
                if let Some(i) = self.menu_place {
                    self.act(&format!("place:remove:{}", i));
                }
            }
            _ => {}
        }
        self.draw();
    }

    fn key(&mut self, detail: u8, state: u16) {
        // v0.0.20 Tab traversal across appkit controls.
        if true {
            if let Some(fk) = self.tracker.focus_key(&self.hits, detail, state) {
                match fk {
                    markhor_appkit::FocusKey::Moved(a, kind) => {
                        println!("FOCUS app=weather action={}", a);
                        if kind == markhor_appkit::HitKind::TextField { self.act(&a); } else { self.focus_add = false; self.draw(); }
                    }
                    markhor_appkit::FocusKey::Activate(a) => {
                        println!("CONTROL_ACTIVATE app=weather action={}", a);
                        self.act(&a);
                    }
                }
                return;
            }
        }
        if state & (64 | 4) != 0 {
            match decode_key(detail, 0) {
                Some(Key::Char('r')) => self.act("refresh"),
                Some(Key::Char('c')) => self.act("copy-summary"),
                Some(Key::Char('u')) => self.act("units:toggle"),
                Some(Key::Char('m')) => self.act(if self.view_radar { "view:forecast" } else { "view:radar" }),
                _ => {}
            }
            return;
        }
        if !self.focus_add {
            return;
        }
        let Some(key) = decode_key(detail, state) else { return };
        if key == Key::Enter {
            self.act("place:add");
            return;
        }
        if edit_line(&mut self.f_add, &mut self.f_add_c, &key) {
            self.draw();
        }
    }
}

fn cli(args: &[String]) -> bool {
    match args.get(1).map(|a| a.as_str()) {
        Some("--radar-info") => {
            // Latest RainViewer frame index (real fetch).
            match fetch_frames() {
                Some((host, frames)) => {
                    let (time, path) = frames.last().unwrap();
                    println!("WEATHER_RADAR_OK host={} frames={} latest_time={} latest_path={}", host, frames.len(), time, path);
                }
                None => println!("WEATHER_RADAR_FAIL"),
            }
            true
        }
        Some("--alerts") if args.len() == 4 => {
            let (lat, lon) = (args[2].parse::<f64>().unwrap_or(0.0), args[3].parse::<f64>().unwrap_or(0.0));
            if !nws_covers(lat, lon) {
                println!("WEATHER_ALERTS_NO_FEED lat={} lon={}", lat, lon);
            } else {
                let place = Place { name: "cli".into(), lat, lon };
                match fetch_alerts(&place) {
                    Some(alerts) => {
                        for a in &alerts {
                            println!("WEATHER_ALERT event={} severity={}", a.event, a.severity);
                        }
                        println!("WEATHER_ALERTS_OK count={}", alerts.len());
                    }
                    None => println!("WEATHER_ALERTS_FAIL"),
                }
            }
            true
        }
        Some("--tile") if args.len() == 5 => {
            let (lat, lon, z) = (args[2].parse::<f64>().unwrap_or(0.0), args[3].parse::<f64>().unwrap_or(0.0), args[4].parse::<i32>().unwrap_or(7));
            let (x, y) = tile_xy(lat, lon, z);
            println!("WEATHER_TILE_OK z={} x={} y={}", z, x.floor() as i32, y.floor() as i32);
            true
        }
        _ => false,
    }
}


/// 2026-12-20 audit S13-195: at 520x380 (and 640x420) with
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
    (mix(680, 1120), mix(540, 660))
}

fn window_size() -> markhor_appkit::WindowSize {
    let (mw, mh) = window_min();
    markhor_appkit::WindowSize::new(mw, mh)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if cli(&args) {
        return;
    }
    let (conn, win, w, h) = markhor_appkit::open_window_sized("markhor-weather", "Weather", "MARKHOR_WEATHER_GEOMETRY", (120, 60, 980, 660), window_size());
    let theme = LiveTheme::new();
    let (tx, rx) = std::sync::mpsc::channel();
    let (rtx, rrx) = std::sync::mpsc::channel();
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let (places, fahrenheit) = load_places();
    let no_places = places.is_empty();
    let mut app = Weather {
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        conn,
        win,
        w,
        h,
        theme,
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        places,
        fahrenheit,
        hourly_offset: 0,
        hourly_selected: 0,
        hourly_printed: false,
        daily_scroll: 0,
        daily_sb_drag: None,
        last_daily_scroll: std::time::Instant::now(),
        places_scroll: 0,
        places_sb_drag: None,
        last_places_scroll: std::time::Instant::now(),
        alerts_scroll: 0,
        alerts_sb_drag: None,
        last_alerts_scroll: std::time::Instant::now(),
        results: Vec::new(),
        clip,
        selected: 0,
        data: None,
        data_from_cache: false,
        loading: false,
        rx,
        tx,
        f_add: String::new(),
        f_add_c: 0,
        focus_add: no_places, // R66 type immediately
        status: String::new(),
        status_log: Vec::new(),
        alerts_log: Vec::new(),
        frame_log: Vec::new(),
        lines_log: Vec::new(),
        empty_log: String::new(),
        menu,
        menu_place: None,
        view_radar: std::env::var("MARKHOR_WEATHER_RADAR").is_ok(),
        radar_zoom: 0,
        radar_host: String::new(),
        radar_frames: Vec::new(),
        radar_frame: 0,
        radar_loading: false,
        radar_note: String::new(),
        tiles: std::collections::HashMap::new(),
        tiles_pending: std::collections::HashSet::new(),
        alerts: AlertsState::Unknown,
        alerts_place: None,
        rrx,
        rtx,
        scene: markhor_render::scene::Scene::new(),
        hits_painted: false,
    };
    if app.view_radar {
        app.start_radar();
    }
    app.start_fetch();
    app.draw();
    // Item N5: publish the global-menu tree to the panel.
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![("Refresh".into(), "refresh".into()), ("Search Place".into(), "place:add".into())]),
        ("Edit".into(), vec![("Copy Summary".into(), "copy-summary".into())]),
        ("View".into(), vec![("Forecast".into(), "view:forecast".into()), ("Precipitation Radar".into(), "view:radar".into()), ("Toggle °C/°F".into(), "units:toggle".into()), ("Hourly: Next".into(), "hourly:next".into()), ("Hourly: Previous".into(), "hourly:prev".into())]),
        ("Help".into(), vec![("About Weather".into(), "about".into())]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("WEATHER_READY locations={}", app.places.len());
    markhor_core::log("markhor-weather", "WEATHER_READY");
    loop {
        if app.theme.poll() {
            { let (mw, mh) = window_min();
              markhor_appkit::set_size_hints(&app.conn, app.win, window_size());
              if app.w < mw || app.h < mh { let _ = app.conn.configure_window(app.win, &x11rb::protocol::xproto::ConfigureWindowAux::new().width(app.w.max(mw) as u32).height(app.h.max(mh) as u32)); } }
            app.icons.set_theme(&app.theme.theme.icon_theme.clone());
            app.draw();
        }
        while let Ok(msg) = app.rx.try_recv() {
            match msg {
                FetchResult::Live(idx, v) => {
                    if idx == app.selected {
                        app.data = Some(v);
                        app.data_from_cache = false;
                        app.hourly_printed = false;
                        app.loading = false;
                        app.status = "Live from Open-Meteo".into();
                    }
                }
                FetchResult::Failed(idx) => {
                    if idx == app.selected {
                        app.loading = false;
                        app.load_cache();
                    }
                }
            }
            app.draw();
        }
        while let Ok(msg) = app.rrx.try_recv() {
            match msg {
                RadarMsg::Frames(Some((host, frames))) => {
                    app.radar_host = host;
                    app.radar_frame = frames.len() - 1;
                    println!("WEATHER_RADAR frames={} latest={}", frames.len(), frames.last().map(|f| f.0).unwrap_or(0));
                    app.radar_frames = frames;
                    app.radar_loading = false;
                    app.radar_note.clear();
                }
                RadarMsg::Frames(None) => {
                    app.radar_loading = false;
                    if app.radar_frames.is_empty() {
                        if let Some((host, frames, at)) = load_frames_cache() {
                            app.radar_host = host;
                            app.radar_frame = frames.len() - 1;
                            app.radar_frames = frames;
                            let age_min = ((markhor_appkit::now_unix() - at) / 60).max(0);
                            app.radar_note = format!("Offline — cached radar index from {} min ago", age_min);
                        } else {
                            app.radar_note = "Couldn't reach RainViewer and no cached radar yet".into();
                        }
                    }
                    println!("WEATHER_RADAR_FETCH_FAILED frames={}", app.radar_frames.len());
                }
                RadarMsg::Tile(key, ok) => {
                    app.tiles_pending.remove(&key);
                    let path = app.tile_cache_path(&key);
                    let surf = if ok {
                        std::fs::File::open(&path).ok().and_then(|mut f| cairo::ImageSurface::create_from_png(&mut f).ok())
                    } else {
                        None
                    };
                    app.tiles.insert(key, surf);
                }
                RadarMsg::Alerts(idx, state) => {
                    if idx == app.selected {
                        if let AlertsState::List(a) = &state {
                            println!("WEATHER_ALERTS count={}", a.len());
                        }
                        app.alerts = state;
                        app.alerts_place = Some(idx);
                        // v0.0.88: a fresh alert list restarts
                        // the strip at the first alert.
                        app.alerts_scroll = 0;
                    }
                }
            }
            app.draw();
        }
        let Some(event) = markhor_appkit::poll_event(&app.conn) else { continue };
        app.clip.handle_event(&app.conn, &event);
        if app.menu.is_open() {
            match app.menu.handle_event(&app.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    app.weather_menu_action(&a);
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
                // v0.0.87: Locations thumb drag, live 1:1.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.places_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_places_scroll = std::time::Instant::now();
                    if next != app.places_scroll {
                        app.places_scroll = next;
                        println!("WEATHER_LOCATIONS_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                // v0.0.86: daily thumb drag, live 1:1.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.daily_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_daily_scroll = std::time::Instant::now();
                    if next != app.daily_scroll {
                        app.daily_scroll = next;
                        println!("WEATHER_DAILY_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                // v0.0.88: alerts thumb drag, live 1:1.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.alerts_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_alerts_scroll = std::time::Instant::now();
                    if next != app.alerts_scroll {
                        app.alerts_scroll = next;
                        println!("WEATHER_ALERTS_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                app.tracker.pointer = Some((e.event_x as i32, e.event_y as i32));
                app.tracker.busy = app.loading;
                app.tracker.apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 && app.alerts_sb_drag.is_some() {
                    // v0.0.88: release ends the drag wherever
                    // the pointer is.
                    let (_, _, _, _, max_off) = app.alerts_sb_drag.take().unwrap();
                    app.last_alerts_scroll = std::time::Instant::now();
                    println!("WEATHER_ALERTS_SB_DRAG_END offset={} max={}", app.alerts_scroll, max_off);
                    app.draw();
                }
                if e.detail == 1 && app.places_sb_drag.is_some() {
                    // v0.0.87: release ends the drag wherever
                    // the pointer is.
                    let (_, _, _, _, max_off) = app.places_sb_drag.take().unwrap();
                    app.last_places_scroll = std::time::Instant::now();
                    println!("WEATHER_LOCATIONS_SB_DRAG_END offset={} max={}", app.places_scroll, max_off);
                    app.draw();
                }
                if e.detail == 1 && app.daily_sb_drag.is_some() {
                    // v0.0.86: release ends the drag wherever
                    // the pointer is.
                    let (_, _, _, _, max_off) = app.daily_sb_drag.take().unwrap();
                    app.last_daily_scroll = std::time::Instant::now();
                    println!("WEATHER_DAILY_SB_DRAG_END offset={} max={}", app.daily_scroll, max_off);
                    app.draw();
                }
            }
            Event::ButtonPress(e) => {
                app.tracker.focused = None;
                if e.detail == 4 || e.detail == 5 {
                    // v0.0.87: wheel over the Locations list
                    // only scrolls places; v0.0.86: wheel over
                    // the 10-Day list only scrolls days
                    // (header/hourly/Add location scroll
                    // nothing), 3 rows/notch via scroll_factor,
                    // clamped at both ends.
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    let sw = weather_sidebar_w(app.w, &app.theme.metrics);
                    let places_track_h = (places_visible_rows(app.h, &app.theme.metrics) - 1) * places_pitch(&app.theme.metrics)
                        + places_row_h(&app.theme.metrics);
                    if x < sw && y >= PLACES_TOP && y < PLACES_TOP + places_track_h {
                        let max_off = (app.places.len() as i32
                            - places_visible_rows(app.h, &app.theme.metrics)).max(0);
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * app.theme.metrics.scroll_factor()) as i32;
                        app.places_scroll = (app.places_scroll + delta).clamp(0, max_off);
                        app.last_places_scroll = std::time::Instant::now();
                        println!("WEATHER_LOCATIONS_SCROLL offset={} max={}", app.places_scroll, max_off);
                        app.draw();
                    }
                    // v0.0.88: wheel over the alerts strip
                    // only scrolls alerts (map/controls/
                    // attribution/status scroll nothing).
                    let apx = weather_sidebar_w(app.w, &app.theme.metrics) + 28;
                    let apw = app.w - apx - 24;
                    let atop = alerts_top(app.h);
                    let atrack_h = (ALERTS_VISIBLE - 1) * alerts_pitch(&app.theme.metrics) + alerts_row_h(&app.theme.metrics);
                    if app.view_radar && x >= apx && x < apx + apw
                        && y >= atop && y < atop + atrack_h {
                        let max_off = (alerts_total(&app.alerts) as i32
                            - ALERTS_VISIBLE).max(0);
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * app.theme.metrics.scroll_factor()) as i32;
                        app.alerts_scroll = (app.alerts_scroll + delta).clamp(0, max_off);
                        app.last_alerts_scroll = std::time::Instant::now();
                        println!("WEATHER_ALERTS_SCROLL offset={} max={}", app.alerts_scroll, max_off);
                        app.draw();
                    }
                    let px = weather_sidebar_w(app.w, &app.theme.metrics) + 28;
                    let track_h = (daily_visible_rows(app.w, app.h, &app.theme.metrics) - 1) * daily_pitch(&app.theme.metrics) + daily_row_h(&app.theme.metrics);
                    if !app.view_radar && x >= px && y >= daily_top_w(app.w, &app.theme.metrics) && y < daily_top_w(app.w, &app.theme.metrics) + track_h {
                        let max_off = (app.daily_total() as i32 - daily_visible_rows(app.w, app.h, &app.theme.metrics)).max(0);
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * app.theme.metrics.scroll_factor()) as i32;
                        app.daily_scroll = (app.daily_scroll + delta).clamp(0, max_off);
                        app.last_daily_scroll = std::time::Instant::now();
                        println!("WEATHER_DAILY_SCROLL offset={} max={}", app.daily_scroll, max_off);
                        app.draw();
                    }
                } else if e.detail == 1
                    && app.places_scrollbar_press(e.event_x as i32, e.event_y as i32) {
                    // v0.0.87: Locations gutter before row hits.
                } else if e.detail == 1
                    && app.daily_scrollbar_press(e.event_x as i32, e.event_y as i32) {
                    // v0.0.86: scrollbar gutter before control hits.
                } else if e.detail == 1
                    && app.alerts_scrollbar_press(e.event_x as i32, e.event_y as i32) {
                    // v0.0.88: alerts gutter before control hits.
                } else if e.detail == 3 {
                    if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                        if let Some(i) = action.strip_prefix("place:remove:").or_else(|| action.strip_prefix("place:up:")).or_else(|| action.strip_prefix("place:down:")).or_else(|| action.strip_prefix("place:")) {
                            if let Ok(i) = i.parse::<usize>() {
                                app.open_place_menu(i, e.root_x as i32, e.root_y as i32);
                            }
                        }
                    }
                } else if e.detail == 1 {
                    if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                        app.act(&action);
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
    fn place_slug_and_geocode_encoding() {
        let a = Place { name: "Lahore, Pakistan".into(), lat: 31.55, lon: 74.34 };
        let b = Place { name: "Lahore Pakistan".into(), lat: 31.55, lon: 74.34 };
        let c = Place { name: "Lahore, Pakistan".into(), lat: 0.0, lon: 0.0 };
        assert_ne!(place_slug(&a), place_slug(&c));
        assert_eq!(url_encode("São Paulo"), "S%C3%A3o%20Paulo");
        let _ = b;
        let bad = serde_json::json!({"host": "-o/tmp/x", "radar": {"past": [{"time": 1, "path": "/v2/radar/1"}]}});
        assert!(parse_rainviewer(&bad).is_none());
    }

    #[test]
    fn place_add_is_not_a_place_index() {
        // S13-188: "place:add" must reach the add handler.
        assert_eq!(place_index("place:add"), None);
        assert_eq!(place_index("place:remove:1"), None);
        assert_eq!(place_index("place:up:1"), None);
        assert_eq!(place_index("place:0"), Some(0));
        assert_eq!(place_index("place:12"), Some(12));
        assert_eq!(place_index("refresh"), None);
    }

    /// Synthetic forecast: `n` hourly entries from 2026-12-01T00:00,
    /// temperature == entry index so the start offset is visible.
    /// `full` adds the optional hourly arrays; without it this is
    /// the shape of an old cache (temperature + code only).
    fn synthetic(current_time: Option<&str>, n: usize, full: bool) -> serde_json::Value {
        let times: Vec<String> = (0..n)
            .map(|i| format!("2026-12-{:02}T{:02}:00", 1 + i / 24, i % 24))
            .collect();
        let mut hourly = serde_json::json!({
            "time": times,
            "temperature_2m": (0..n).map(|i| i as f64).collect::<Vec<_>>(),
            "weather_code": vec![61; n],
        });
        if full {
            hourly["apparent_temperature"] = serde_json::json!((0..n).map(|i| i as f64 - 1.5).collect::<Vec<_>>());
            hourly["precipitation_probability"] = serde_json::json!(vec![40; n]);
            hourly["precipitation"] = serde_json::json!(vec![0.2; n]);
            hourly["wind_speed_10m"] = serde_json::json!(vec![12.0; n]);
            hourly["relative_humidity_2m"] = serde_json::json!(vec![55; n]);
            hourly["is_day"] = serde_json::json!(vec![1; n]);
        }
        let mut data = serde_json::json!({ "hourly": hourly });
        if let Some(cur) = current_time {
            data["current"] = serde_json::json!({ "time": cur });
        }
        data
    }

    #[test]
    fn starts_at_current_hour_in_place_timezone() {
        // current.time is the place's local time (timezone=auto);
        // the strip must start there whatever this machine's
        // local hour is — the old code indexed by local hour.
        let data = synthetic(Some("2026-12-01T14:37"), 72, true);
        let entries = hourly_entries(&data);
        assert_eq!(entries[0].time, "2026-12-01T14:00");
        assert_eq!(entries[0].temp, 14.0);
        assert_eq!(entries[1].time, "2026-12-01T15:00");
        // Optional fields are carried through.
        assert_eq!(entries[0].feels, Some(12.5));
        assert_eq!(entries[0].code, 61);
        assert_eq!(entries[0].precip_prob, Some(40));
        assert_eq!(entries[0].precip_mm, Some(0.2));
        assert_eq!(entries[0].wind, Some(12.0));
        assert_eq!(entries[0].humidity, Some(55));
    }

    #[test]
    fn r128_null_temperature_is_not_zero_degrees() {
        let mut data = synthetic(Some("2026-12-01T00:05"), 4, false);
        data["hourly"]["temperature_2m"] = serde_json::json!([null, 5.0, null, 7.0]);
        data["hourly"]["weather_code"] = serde_json::json!([61, null, 61, 3]);
        let entries = hourly_entries(&data);
        assert_eq!(entries.len(), 2, "null-temp hours dropped, not shown as 0");
        assert_eq!(entries[0].temp, 5.0);
        assert_eq!(entries[0].code, -1, "missing code is unknown, not Clear");
        assert_eq!(wmo(entries[0].code).0, "—");
    }

    #[test]
    fn caps_at_24_entries() {
        let data = synthetic(Some("2026-12-01T00:05"), 240, true);
        let entries = hourly_entries(&data);
        assert_eq!(entries.len(), 24);
        assert_eq!(entries[23].time, "2026-12-01T23:00");
        // Fewer remaining than 24 returns what is there.
        let data = synthetic(Some("2026-12-01T20:05"), 24, true);
        assert_eq!(hourly_entries(&data).len(), 4);
    }

    #[test]
    fn missing_optional_fields_are_none() {
        // Old-cache shape: no apparent/precip/wind/humidity arrays.
        let data = synthetic(Some("2026-12-01T09:12"), 48, false);
        let entries = hourly_entries(&data);
        assert_eq!(entries.len(), 24);
        assert_eq!(entries[0].time, "2026-12-01T09:00");
        assert_eq!(entries[0].temp, 9.0);
        assert_eq!(entries[0].feels, None);
        assert_eq!(entries[0].precip_prob, None);
        assert_eq!(entries[0].precip_mm, None);
        assert_eq!(entries[0].wind, None);
        assert_eq!(entries[0].humidity, None);
    }

    #[test]
    fn empty_hourly_is_empty() {
        assert!(hourly_entries(&serde_json::json!({})).is_empty());
        assert!(hourly_entries(&synthetic(Some("2026-12-01T09:12"), 0, true)).is_empty());
        assert!(hourly_entries(&serde_json::json!({
            "current": { "time": "2026-12-01T09:12" },
            "hourly": { "time": [], "temperature_2m": [] }
        }))
        .is_empty());
    }

    #[test]
    fn absent_current_time_falls_back_to_local_hour() {
        let data = synthetic(None, 48, true);
        let entries = hourly_entries(&data);
        let expect = format!("T{:02}:00", markhor_appkit::now_local().h);
        assert!(entries[0].time.ends_with(&expect), "first={} expect suffix {}", entries[0].time, expect);
    }

    #[test]
    fn unmatched_current_time_falls_back_to_first() {
        let data = synthetic(Some("2027-01-01T09:12"), 48, true);
        let entries = hourly_entries(&data);
        assert_eq!(entries[0].time, "2026-12-01T00:00");
    }

    #[test]
    fn radar_tile_coords_centre_on_place() {
        // Lahore at the default zoom 7 sits in tile (90, 52);
        // New York in (37, 48) — slippy-map reference values.
        let (x, y) = tile_xy(31.558, 74.35071, 7);
        assert_eq!((x.floor() as i32, y.floor() as i32), (90, 52));
        let (x, y) = tile_xy(40.7128, -74.0060, 7);
        assert_eq!((x.floor() as i32, y.floor() as i32), (37, 48));
        // Equator/prime meridian is the centre tile boundary.
        let (x, y) = tile_xy(0.0, 0.0, 1);
        assert!((x - 1.0).abs() < 1e-9 && (y - 1.0).abs() < 1e-9);
    }

    #[test]
    fn rainviewer_index_parses_and_rejects_empty() {
        let v = serde_json::json!({
            "host": "https://tilecache.rainviewer.com",
            "radar": {"past": [
                {"time": 1700000000, "path": "/v2/radar/aaa"},
                {"time": 1700000600, "path": "/v2/radar/bbb"}
            ]}
        });
        let (host, frames) = parse_rainviewer(&v).unwrap();
        assert_eq!(host, "https://tilecache.rainviewer.com");
        assert_eq!(frames.len(), 2);
        assert_eq!(frames[1], (1700000600, "/v2/radar/bbb".to_string()));
        assert!(parse_rainviewer(&serde_json::json!({"host": "h", "radar": {"past": []}})).is_none());
        assert!(parse_rainviewer(&serde_json::json!({})).is_none());
    }

    #[test]
    fn nws_alerts_parse_and_coverage_is_honest() {
        let v = serde_json::json!({
            "type": "FeatureCollection",
            "features": [{
                "properties": {"event": "Winter Storm Warning", "headline": "Winter Storm Warning issued", "severity": "Severe"}
            }, {
                "properties": {"event": "Wind Advisory"}
            }]
        });
        let alerts = parse_nws(&v);
        assert_eq!(alerts.len(), 2);
        assert_eq!(alerts[0].event, "Winter Storm Warning");
        assert_eq!(alerts[0].severity, "Severe");
        assert_eq!(alerts[1].headline, "");
        assert!(parse_nws(&serde_json::json!({"features": []})).is_empty());
        // Lahore is outside the only free feed we have; NYC inside.
        assert!(!nws_covers(31.558, 74.35071));
        assert!(nws_covers(40.7128, -74.0060));
        assert!(!nws_covers(51.5074, -0.1278)); // London: no feed either
    }

    #[test]
    fn frame_time_label_is_utc() {
        assert_eq!(frame_time_label(0), "00:00 UTC");
        assert_eq!(frame_time_label(3661), "01:01 UTC");
        assert_eq!(frame_time_label(86399), "23:59 UTC");
    }

    #[test]
    fn daily_scrollbar_geometry_and_drag_math() {
        // Default 900x600 window: 8 visible rows, track
        // x=886 y=372 h=188, page = 8 rows. 10 days ->
        // max offset 2, thumb 188*8/10 = 150 px.
        // 2026-12-30 spacing scale: 16px card/section
        // gaps + hero summary push daily_top to 452 at
        // 900 wide (2-col grid); default window is now
        // 980x660 (3-col, 5 rows). Rows scroll.
        assert_eq!(daily_visible_rows(900, 600, &markhor_theme::Metrics::default()), 3);
        assert_eq!(daily_visible_rows(900, 648, &markhor_theme::Metrics::default()), 5);
        assert_eq!(daily_visible_rows(980, 660, &markhor_theme::Metrics::default()), 5);
        assert!(daily_scrollbar(900, 648, 5, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(daily_scrollbar(900, 600, 3, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(daily_scrollbar(900, 600, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = daily_scrollbar(900, 600, 10, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (886, 452, 86));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (452, 28, 7, 3));
        // Grab at thumb centre (grab=75): no jump, half
        // travel (+19) lands at offset 1, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(447, 75, 372, 188, 150, 2), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(466, 75, 372, 188, 150, 2), 1);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(485, 75, 372, 188, 150, 2), 2);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 75, 372, 188, 150, 2), 2);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 75, 372, 188, 150, 2), 0);
        let end = daily_scrollbar(900, 600, 10, 7, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 452 + 86);
        // Track click pages one screen, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(552, 372, 188, 1, 2, 8, false), 2);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(380, 372, 188, 2, 2, 8, false), 0);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(466, 372, 188, 0, 2, 8, true), 1);
    }

    #[test]
    fn daily_rows_end_above_status_band() {
        // v0.0.207: at h=560 the old loop painted a
        // 7th row at y=516 crossing the status band
        // top (524); now 6 rows, last bottom 512.
        // Exact at the default h=600 (8 rows).
        let m = markhor_theme::Metrics::default();
        assert_eq!(status_band_top(560, &m), 524);
        assert_eq!(status_band_top(600, &m), 564);
        assert_eq!(daily_visible_rows(900, 560, &m), 2);
        assert_eq!(daily_visible_rows(900, 600, &m), 3);
        let last_bottom = |h: i32, m: &markhor_theme::Metrics| {
            daily_top_w(900, m) + (daily_visible_rows(900, h, m) - 1) * daily_pitch(m)
                + daily_pitch(m) - m.spacing_xs
        };
        assert_eq!(last_bottom(560, &m), 508);
        assert!(last_bottom(560, &m) <= status_band_top(560, &m));
        assert!(last_bottom(600, &m) <= status_band_top(600, &m));
        // Scrollbar agrees: 10 days at h=560 scroll
        // by 4 so the bounded-out row is reachable.
        let sb = daily_scrollbar(920, 560, 10, 0, &m).unwrap();
        assert_eq!((sb.max_off, sb.page), (8, 2));
        assert!(sb.track_y + sb.track_h <= status_band_top(560, &m));
        // font_size 17: the old loop painted 7
        // rows at h=600, the 7th crossing the band
        // top (564) into the status text; now 6.
        let mut m17 = markhor_theme::Metrics::default();
        m17.font_size = 17.0;
        assert_eq!(daily_visible_rows(900, 600, &m17), 3); // S13-195: large text drops decorative air, one more row
        assert!(last_bottom(600, &m17) <= status_band_top(600, &m17));
        assert!(last_bottom(560, &m17) <= status_band_top(560, &m17));
        // Token-driven: a taller band reserves more.
        let mut tall = markhor_theme::Metrics::default();
        tall.weather_status_band_height = 84;
        assert_eq!(status_band_top(560, &tall), 476);
        assert!(daily_visible_rows(900, 560, &tall) < daily_visible_rows(900, 560, &m));
        assert!(last_bottom(560, &tall) <= status_band_top(560, &tall));
    }

    #[test]
    fn places_scrollbar_geometry_and_drag_math() {
        // Default 900x600 window, sidebar 238: 11 visible
        // rows (comfortable pitch 38) above the Add
        // location block, track x=228 y=44 h=414, page
        // = 11 rows. 15 places -> max offset 4, thumb
        // 414*11/15 = 303 px.
        // 2026-12-30: pitch 42 (comfortable + spacing_xs)
        // so rows breathe; 10 visible at h=600.
        assert_eq!(places_visible_rows(600, &markhor_theme::Metrics::default()), 10);
        assert_eq!(places_visible_rows(700, &markhor_theme::Metrics::default()), 12);
        assert!(places_scrollbar(238, 700, 12, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(places_scrollbar(238, 600, 10, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(places_scrollbar(238, 600, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = places_scrollbar(238, 600, 15, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (228, 44, 412));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (44, 274, 5, 10));
        // Grab at thumb centre (grab=170): no jump, +29 px
        // (a third of the 86 px travel) lands at offset 1,
        // full travel at the end, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(195, 151, 44, 414, 303, 4), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(223, 151, 44, 414, 303, 4), 1);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(306, 151, 44, 414, 303, 4), 4);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 151, 44, 414, 303, 4), 4);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 151, 44, 414, 303, 4), 0);
        let end = places_scrollbar(238, 600, 15, 5, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 44 + 412);
        // Track click pages one screen, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(448, 44, 414, 1, 4, 11, false), 4);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(60, 44, 414, 4, 4, 11, false), 0);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(251, 44, 414, 0, 4, 11, true), 2);
    }

    #[test]
    fn alerts_scrollbar_geometry_and_drag_math() {
        // Default 900x600 window: strip top 516 (=h-84,
        // under the controls/attribution), 2 visible rows
        // ending at 564, clear of the status line (576);
        // a taller window grows the map, not the strip.
        // px=266, pw=610 -> track x=866 y=516 h=48,
        // page = 2 rows. 7 alerts -> max offset 5, thumb
        // floored at 28 px, travel 20.
        assert_eq!(alerts_top(600), 516);
        assert_eq!(alerts_top(700), 616);
        assert!(alerts_scrollbar(266, 610, 600, 2, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(alerts_scrollbar(266, 610, 600, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = alerts_scrollbar(266, 610, 600, 7, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (866, 516, 44));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (516, 28, 5, 2));
        // Grab at thumb centre (grab=14): no jump, +6 px
        // lands at offset 2, full travel at the end (last
        // alert visible), ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(530, 14, 516, 44, 28, 5), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(536, 14, 516, 44, 28, 5), 2);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(546, 14, 516, 44, 28, 5), 5);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 14, 516, 44, 28, 5), 5);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 14, 516, 44, 28, 5), 0);
        let end = alerts_scrollbar(266, 610, 600, 7, 5, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 516 + 44);
        // Track click pages one screen (2 rows), or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(554, 516, 44, 2, 5, 2, false), 4);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(558, 516, 44, 4, 5, 2, false), 5);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(520, 516, 44, 5, 5, 2, false), 3);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(538, 516, 44, 0, 5, 2, true), 2);
    }

    #[test]
    fn status_bound_geometry() {
        // Default 900-wide window, px=266 (sidebar
        // 238 + 28), spacing_lg=16: status
        // ellipsises into 618 from x=266, ending
        // at 884, 16 before the edge.
        assert_eq!(status_max_w(900, 266, 16), 618.0);
        assert_eq!(266.0 + status_max_w(900, 266, 16), 884.0);
        // Narrow 640-wide window: 358 from x=266.
        assert_eq!(status_max_w(640, 266, 16), 358.0);
        // Degenerate widths clamp at zero, never
        // negative.
        assert_eq!(status_max_w(282, 266, 16), 0.0);
        assert_eq!(status_max_w(200, 266, 16), 0.0);
    }

    #[test]
    fn alerts_line_bound_geometry() {
        // Default 900-wide window, px=266,
        // pw=610: the fixed line ellipsises into
        // the strip width, ending at 876, 24
        // before the edge.
        assert_eq!(alerts_line_max_w(610), 610.0);
        assert_eq!(266.0 + alerts_line_max_w(610), 876.0);
        // Narrow 640-wide window: pw=350.
        assert_eq!(alerts_line_max_w(350), 350.0);
        // Degenerate widths clamp at zero, never
        // negative.
        assert_eq!(alerts_line_max_w(0), 0.0);
        assert_eq!(alerts_line_max_w(-40), 0.0);
    }

    #[test]
    fn frame_label_bound_geometry() {
        // Default 900-wide window, px=266, pw=610:
        // label x=354, zoom-out x=792, spacing_sm=8,
        // so the label ellipsises into 430, ending
        // at 784, 8 before the zoom-out button.
        assert_eq!(frame_label_max_w(354, 792, 8), 430.0);
        assert_eq!(354.0 + frame_label_max_w(354, 792, 8), 784.0);
        // Narrow 640-wide window, pw=350: zoom-out
        // x=532, so 170 from x=354, ending at 524.
        assert_eq!(frame_label_max_w(354, 532, 8), 170.0);
        assert_eq!(354.0 + frame_label_max_w(354, 532, 8), 524.0);
        // Degenerate widths clamp at zero, never
        // negative.
        assert_eq!(frame_label_max_w(354, 362, 8), 0.0);
        assert_eq!(frame_label_max_w(354, 300, 8), 0.0);
    }

    #[test]
    fn weather_header_daily_geometry_bounds() {
        // Default 900 wide, pw=610, canonical widths
        // at the default text size (Forecast 58, Radar
        // 41, Loading 68, Wednesday 82, temps 92):
        // header and daily geometry unchanged.
        let g = weather_header_daily_geometry(900, 610, 12, 10, 58, 41, 68, 25, 82, 92);
        assert_eq!((g.forecast_x, g.forecast_w), (900 - 388, 84));
        assert_eq!((g.radar_x, g.radar_w), (900 - 292, 80));
        assert_eq!(g.units_x, 900 - 200);
        assert_eq!((g.refresh_x, g.refresh_w), (900 - 120, 96));
        assert_eq!(g.daily_day_max, 110.0);
        assert_eq!((g.daily_icon_off, g.daily_label_off), (118, 150));
        assert_eq!(g.daily_label_max, 318.0);
        assert_eq!((g.daily_temps_off, g.daily_temps_max), (480, 130.0));
        assert_eq!(daily_pitch(&markhor_theme::Metrics::default()), 30);
        // font_size 17 canonical widths (Forecast 91,
        // Radar 63, Loading 105, Wednesday 126, temps
        // 142): buttons size to label + insets,
        // right-anchored; daily columns shift, the
        // 251 condition label fits its bound.
        let g = weather_header_daily_geometry(900, 610, 12, 10, 91, 63, 105, 39, 126, 142);
        assert_eq!((g.forecast_w, g.radar_w, g.refresh_w), (111, 83, 125));
        assert_eq!(g.refresh_x + g.refresh_w, 900 - 24);
        assert!(g.forecast_x < g.radar_x && g.radar_x < g.units_x
            && g.units_x < g.refresh_x);
        assert_eq!(g.daily_day_max, 126.0);
        assert_eq!((g.daily_icon_off, g.daily_label_off), (134, 166));
        assert_eq!((g.daily_temps_off, g.daily_temps_max), (468, 142.0));
        assert_eq!(g.daily_label_max, 290.0);
        assert!(251.0 <= g.daily_label_max);
        let mut m17 = markhor_theme::Metrics::default();
        m17.font_size = 17.0;
        assert_eq!(daily_pitch(&m17), 35);
        // v0.0.207: 6, not 7 — the 7th row crossed
        // the status band (see band test).
        assert_eq!(daily_visible_rows(900, 600, &m17), 3); // S13-195: large text drops decorative air, one more row
        // Narrow 640, pw=350: daily label ellipsises,
        // bounds never negative.
        let g = weather_header_daily_geometry(640, 350, 12, 10, 91, 63, 105, 39, 126, 142);
        assert!(g.daily_label_max >= 0.0 && g.daily_label_max < 251.0);
        assert_eq!(g.daily_temps_off + g.daily_temps_max as i32, 350);
    }

    #[test]
    fn weather_narrow_sidebar_geometry() {
        // v0.0.206: sidebar shrinks below the
        // main-pane reserve, exact at wide.
        let m = markhor_theme::Metrics::default();
        assert_eq!(weather_sidebar_w(920, &m), 238);
        assert_eq!(weather_sidebar_w(598, &m), 238);
        assert_eq!(weather_sidebar_w(480, &m), 120);
        // Narrow 480: px=148, pw=308. Daily day
        // column yields so the condition label
        // keeps 56 and temperatures stay whole
        // right of it, no overlap (was temps at
        // +60 over the day label at pw=190).
        let g = weather_header_daily_geometry(480, 308, 12, 10, 58, 41, 68, 25, 82, 92);
        assert_eq!(g.daily_day_max, 70.0);
        assert_eq!((g.daily_icon_off, g.daily_label_off), (78, 110));
        assert_eq!(g.daily_label_max, 56.0);
        assert_eq!((g.daily_temps_off, g.daily_temps_max), (178, 130.0));
        assert!(g.daily_label_off + g.daily_label_max as i32 + 12
            <= g.daily_temps_off);
        // font_size 17 canonical widths at pw=308.
        let g = weather_header_daily_geometry(480, 308, 12, 10, 91, 63, 105, 39, 126, 142);
        assert_eq!(g.daily_day_max, 58.0);
        assert_eq!((g.daily_icon_off, g.daily_label_off), (66, 98));
        assert_eq!(g.daily_label_max, 56.0);
        assert_eq!((g.daily_temps_off, g.daily_temps_max), (166, 142.0));
        // Hero temperature bound covers the
        // measured 135/145 at pw=308 (was 98).
        let g = weather_lines_geometry(120, 308, 162, 4, 8, 12, 16, 11.0, 10.0, 1.35, 24, 28, 26);
        assert_eq!(g.sidebar_max, 88.0);
        assert_eq!(g.hero_temp_max, 216.0);
        assert!(g.hero_temp_max >= 145.0 && !g.cards_shown);
        // Locations row: exact wide, compressed
        // controls clear of the 40 px name narrow.
        let r = place_row_geom(238);
        assert_eq!((r.name_w, r.up_x, r.down_x, r.remove_x, r.ctl_w, r.remove_w, r.place_w),
                   (116, 136, 162, 194, 24, 30, 126));
        let r = place_row_geom(120);
        assert_eq!((r.name_w, r.up_x, r.down_x, r.remove_x, r.ctl_w, r.remove_w, r.place_w),
                   (40, 60, 78, 96, 16, 16, 50));
        assert!(18 + r.name_w < r.up_x && r.remove_x + r.remove_w <= 120 - 8);
    }

    #[test]
    fn weather_lines_bound_geometry() {
        // Default 900-wide window: sidebar 238,
        // px=266, pw=610, spacing 8/12/16, short
        // label. Sidebar headings bound at 206,
        // main lines at pw=610 (ending 876, 24
        // before the edge), cards unchanged at
        // px+294 / 152 wide, hero temp 186 and
        // label 184 ending a spacing_sm gap
        // before the cards, card text 134, map
        // line 590.
        let g = weather_lines_geometry(238, 610, 68, 4, 8, 12, 16, 11.0, 10.0, 1.35, 24, 28, 26);
        assert_eq!(g.sidebar_max, 206.0);
        assert_eq!(g.main_max, 610.0);
        assert!(g.cards_shown);
        assert_eq!((g.cards_x_off, g.card_w), (290, 152));
        assert_eq!(g.hero_temp_max, 174.0);
        assert_eq!(g.hero_label_max, 172.0);
        assert_eq!(g.card_text_max, 120.0);
        assert_eq!(g.map_max, 590.0);
        // 2026-12-17 spacing chain (real pixel lines
        // 20/18): cards 50..240, headings anchored
        // above the strip at 252, daily rows 412.
        // Invariants the owner screenshot violated:
        // strip clears the card grid, every advance
        // covers a full line box.
        assert_eq!((g.label_y, g.details_y, g.hourly_y, g.next_y),
                   (130, 154, 222, 246));
        assert_eq!((g.card_h, g.card_value_off, g.addloc_off),
                   (58, 30, 26));
        assert_eq!(g.cards_top, 50);
        assert!(g.strip_y >= g.cards_top + 3 * g.card_h + 2 * 16 + 16);
        assert!(g.next_y - g.hourly_y >= 20 && g.details_y - g.label_y >= 20);
        assert_eq!((g.strip_y, g.strip_h, g.strip_precip_off), (272, 100, 78));
        assert_eq!((g.detail_y, g.daily_heading_y, g.daily_top), (384, 420, 452));
        assert_eq!((g.addloc_search_off, g.addloc_block_h), (62, 112));
        // font_size 17 longest label (measured
        // 251 px): cards yield right and shrink
        // instead of truncating it — label bound
        // covers the measured width, cards stay
        // >= 110 and inside pw; vertical pitches
        // grow so hero/card/heading lines clear.
        let g = weather_lines_geometry(238, 610, 251, 4, 8, 12, 16, 17.0, 15.0, 1.35, 24, 28, 26);
        assert_eq!(g.cards_x_off, 369);
        assert_eq!(g.card_w, 112);
        assert_eq!(g.hero_label_max, 251.0);
        assert!(g.card_w >= 110);
        assert!(g.cards_x_off + 2 * g.card_w + 16 <= 610);
        assert_eq!(g.card_text_max, 80.0);
        assert_eq!((g.label_y, g.details_y, g.hourly_y, g.next_y),
                   (130, 165, 234, 269));
        assert_eq!(g.hero_temp_size, 40.0);
        assert_eq!((g.card_h, g.card_value_off, g.addloc_off),
                   (78, 39, 35));
        assert!(g.strip_y >= g.cards_top + 3 * g.card_h + 2 * 8 + 4);
        // v0.0.161: strip/detail/daily shift down,
        // precip stays inside the strip, Add-location
        // block grows upward.
        assert_eq!((g.strip_y, g.strip_h, g.strip_precip_off), (304, 121, 90));
        assert_eq!((g.detail_y, g.daily_heading_y, g.daily_top), (433, 472, 507));
        assert_eq!((g.addloc_search_off, g.addloc_block_h), (71, 121));
        // A label wider than the yield cap
        // ellipsises: cards floor at 110.
        let g = weather_lines_geometry(238, 610, 400, 4, 8, 12, 16, 17.0, 15.0, 1.35, 24, 28, 26);
        assert_eq!(g.card_w, 110);
        assert_eq!(g.cards_x_off, 374);
        assert_eq!(g.hero_label_max, 256.0);
        // Narrow 640-wide window, pw=350: no
        // cards (existing rule), hero lines bound
        // a spacing_lg margin before the edge
        // (258/256, covering the 251 label at
        // font_size 17), main lines at 350.
        let g = weather_lines_geometry(238, 350, 251, 4, 8, 12, 16, 17.0, 15.0, 1.35, 24, 28, 26);
        assert!(!g.cards_shown);
        assert_eq!(g.main_max, 350.0);
        assert_eq!(g.hero_temp_max, 258.0);
        assert_eq!(g.hero_label_max, 256.0);
        assert_eq!(g.map_max, 330.0);
        // Degenerate 320-wide window, pw=30:
        // bounds clamp at zero, never negative.
        let g = weather_lines_geometry(238, 30, 251, 4, 8, 12, 16, 17.0, 15.0, 1.35, 24, 28, 26);
        assert_eq!(g.main_max, 30.0);
        assert_eq!(g.hero_temp_max, 0.0);
        assert_eq!(g.hero_label_max, 0.0);
        assert_eq!(g.map_max, 10.0);
        assert_eq!(g.sidebar_max, 206.0);
    }

    #[test]
    fn weather_empty_and_neighbour_geometry() {
        let m = markhor_theme::Metrics::default();
        // Default 900 wide: px=266, pw=610, the
        // 600 px box exact, centred on the pane
        // (cx=571; the old (px+w)/2 centre was
        // 583, box 283..883 past the 266..876
        // pane). Retry 100 floor centred too.
        let g = weather_empty_geom(266, 610, 60, 500, 600, &m);
        assert_eq!((g.cx, g.w, g.retry_x, g.retry_w, g.retry_y),
                   (571, 600, 521, 100, 392));
        // Narrow 700: pane-bounded (was box
        // 183..783 against the 266..676 pane).
        let g = weather_empty_geom(266, 410, 60, 770, 600, &m);
        assert_eq!((g.cx, g.w, g.retry_x, g.retry_w), (471, 410, 421, 100));
        // font_size 17: the hint wraps to 2 lines
        // and Retry drops below it (was painting
        // over the second line at y=392).
        let mut m17 = markhor_theme::Metrics::default();
        m17.font_size = 17.0;
        m17.heading_font_size = 19.0;
        let g = weather_empty_geom(266, 410, 60, 770, 600, &m17);
        assert_eq!(g.retry_y, 416);
        // Retry grows to a measured label, bounded
        // by the pane; degenerate panes clamp at 0.
        let g = weather_empty_geom(266, 410, 150, 770, 600, &m);
        assert_eq!((g.retry_x, g.retry_w), (396, 150));
        let g = weather_empty_geom(266, 80, 150, 770, 600, &m);
        assert_eq!((g.cx, g.w, g.retry_x, g.retry_w), (306, 80, 266, 80));
        let g = weather_empty_geom(266, -50, 60, 500, 600, &m);
        assert_eq!((g.cx, g.w, g.retry_x, g.retry_w), (266, 0, 266, 0));
        assert_eq!(pane_text_w(238, 122), 116);
        assert_eq!(pane_text_w(100, 122), 0);
        // Header exact at default and narrow 700 /
        // font_size 17 (111/83/68/125, forecast_x
        // 269 at 700); degenerate pw=210 shrinks
        // inside the pane (was forecast_x=196 over
        // the sidebar at 500 wide).
        let g = weather_header_daily_geometry(900, 610, 12, 10, 58, 41, 68, 25, 82, 92);
        assert_eq!((g.forecast_x, g.units_x, g.units_w), (512, 700, 68));
        let g = weather_header_daily_geometry(700, 410, 12, 10, 91, 63, 105, 39, 126, 142);
        assert_eq!((g.forecast_x, g.forecast_w, g.radar_w, g.units_w, g.refresh_w),
                   (266, 98, 83, 68, 125));
        let g = weather_header_daily_geometry(500, 210, 12, 10, 91, 63, 105, 39, 126, 142);
        assert!(g.forecast_x >= 266, "{}", g.forecast_x);
        assert_eq!(g.forecast_w + g.radar_w + g.units_w + g.refresh_w + 36, 210);
        assert!(g.forecast_w > 0 && g.radar_w > 0 && g.units_w > 0 && g.refresh_w > 0);
        // Daily columns cap inside a degenerate
        // pane (v0.0.206: day yields to its 56
        // floor and temps yield after it instead
        // of painting over the day label).
        let g = weather_header_daily_geometry(400, 110, 12, 10, 58, 41, 68, 25, 126, 142);
        assert_eq!(g.daily_day_max, 56.0);
        assert_eq!((g.daily_temps_off, g.daily_temps_max), (110, 0.0));
        assert!(g.daily_label_off <= 110 && g.daily_label_max >= 0.0);
        // Radar controls exact at default/narrow,
        // bounded (no overlap) when degenerate.
        let c = radar_controls_geom(610, 8);
        assert_eq!((c.prev_w, c.next_x, c.label_x, c.label_max, c.zoom_out_x, c.zoom_in_x),
                   (36, 42, 88, 430, 526, 568));
        let c = radar_controls_geom(410, 8);
        assert_eq!((c.label_max, c.zoom_out_x, c.zoom_in_x), (230, 326, 368));
        let c = radar_controls_geom(100, 8);
        assert!(c.prev_w >= 0 && c.next_x + c.next_w <= c.zoom_out_x);
        assert!(c.zoom_in_x + c.zoom_w <= 100);
        // Invariant sweep: empty box + Retry inside
        // the pane, header row inside the pane,
        // radar controls ordered and inside, no
        // negative widths.
        for pw in (0..=900).step_by(7) {
            let g = weather_empty_geom(266, pw, 150, 770, 600, &m);
            assert!(g.w >= 0 && g.w <= pw.max(0));
            assert!(g.cx - g.w / 2 >= 266);
            assert!(g.cx + g.w / 2 <= 266 + pw.max(0) + 1);
            assert!(g.retry_w >= 0 && g.retry_x >= 266);
            assert!(g.retry_x + g.retry_w <= 266 + pw.max(0) + 1);
            let h = weather_header_daily_geometry(266 + pw + 24, pw, 12, 10,
                                                  91, 63, 105, 39, 126, 142);
            assert!(h.forecast_w >= 0 && h.radar_w >= 0
                && h.units_w >= 0 && h.refresh_w >= 0);
            if pw >= 20 {
                assert!(h.forecast_x >= 266, "pw={} x={}", pw, h.forecast_x);
                assert_eq!(h.refresh_x + h.refresh_w, 266 + pw);
            }
            assert!(h.daily_day_max >= 0.0 && h.daily_temps_max >= 0.0);
            assert!(h.daily_temps_off >= 0);
            let c = radar_controls_geom(pw, 8);
            assert!(c.prev_w >= 0 && c.next_w >= 0 && c.zoom_w >= 0);
            assert!(c.next_x + c.next_w <= c.zoom_out_x + 36);
            if pw >= 18 {
                assert!(c.zoom_in_x + c.zoom_w <= pw.max(162).min(pw) + 36);
            }
        }
    }
}
