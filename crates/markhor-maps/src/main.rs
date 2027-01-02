// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-maps — Maps for Markhor (v0.0.10, H1).
//!
//! An OpenStreetMap tile viewer: pan (drag or arrows), zoom,
//! place search via Nominatim, and centre pins. Tiles cache
//! under ~/.cache/markhor/tiles with a hard size cap
//! (maps.toml cache_mb, default 64) enforced by evicting the
//! oldest tiles. Without a network the cached area still
//! renders and missing tiles draw as an honest offline
//! placeholder — never a fake map.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::ConnectionExt as _;

use markhor_appkit::Hits;
use markhor_theme::LiveTheme;

const TILE: f64 = 256.0;

fn tiles_dir() -> std::path::PathBuf {
    let d = markhor_core::home_dir().join(".cache/markhor/tiles");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn cache_cap_bytes() -> u64 {
    let mb = markhor_core::read_toml_json(&markhor_core::config_file("maps.toml"))
        .get("cache_mb")
        .and_then(|v| v.as_i64())
        .unwrap_or(64);
    (mb.clamp(1, 8192) as u64) * 1024 * 1024
}

/// Evict oldest-mtime tile files until the directory is at or
/// under `cap` bytes. Returns (before, after) byte totals.
/// (R40: shared core implementation.)
fn enforce_cap(dir: &std::path::Path, cap: u64) -> (u64, u64) {
    markhor_core::prune_cache_dir(dir, cap)
}

fn tile_path_t(kind: &str, z: i32, x: i32, y: i32) -> std::path::PathBuf {
    let base = if kind == "satellite" { tiles_dir().join("sat") } else { tiles_dir() };
    base.join(z.to_string()).join(x.to_string()).join(format!("{}.png", y))
}

fn tile_url(kind: &str, z: i32, x: i32, y: i32) -> String {
    if kind == "satellite" {
        format!("https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{}/{}/{}", z, y, x)
    } else {
        format!("https://tile.openstreetmap.org/{}/{}/{}.png", z, x, y)
    }
}

/// curl argv for one tile fetch. `-o <tmp>` MUST come before
/// `--`: everything after `--` is a URL, so the old order
/// (`-- <url> -o <tmp>`) made curl write the PNG to stdout
/// (443 KB of raw tile bytes in the app log, measured
/// 2027-01-02), then fail fetching "-o" and the tmp path as
/// URLs — every tile "failed" and nothing was ever cached.
/// The URL stays last, after `--`, so a tile coordinate can
/// never be read as an option.
fn tile_curl_args(kind: &str, z: i32, x: i32, y: i32, tmp: &std::path::Path) -> Vec<String> {
    vec![
        "-sf".into(),
        "--connect-timeout".into(), "5".into(),
        "--max-time".into(), "10".into(),
        // OSM tile policy: a UA that identifies the app.
        "-A".into(),
        format!("Markhor/{} markhor-maps (OpenStreetMap tile client)", markhor_core::version()),
        "-o".into(), tmp.to_string_lossy().into_owned(),
        "--".into(), tile_url(kind, z, x, y),
    ]
}

/// Only real PNG/JPEG bytes may land in (or stay in) the
/// tile cache — an HTTP error page or a truncated write
/// must never be served as a tile.
fn valid_tile_bytes(b: &[u8]) -> bool {
    b.len() > 100 && (b.starts_with(&[0x89, b'P', b'N', b'G']) || b.starts_with(&[0xFF, 0xD8, 0xFF]))
}

fn cached_tile_ok(path: &std::path::Path) -> bool {
    use std::io::Read as _;
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let mut head = [0u8; 8];
    let n = f.read(&mut head).unwrap_or(0);
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    len > 100 && n >= 4 && (head.starts_with(&[0x89, b'P', b'N', b'G']) || head.starts_with(&[0xFF, 0xD8, 0xFF]))
}

fn lon_to_world_x(lon: f64, z: i32) -> f64 {
    let lon = if lon.is_finite() { lon.clamp(-180.0, 180.0) } else { 0.0 };
    (lon + 180.0) / 360.0 * (1i64 << z.clamp(0, 22)) as f64 * TILE
}

fn lat_to_world_y(lat: f64, z: i32) -> f64 {
    // Mercator diverges at the poles: lat=90 gave inf/NaN
    // tile coordinates.
    let lat = if lat.is_finite() { lat.clamp(-85.05, 85.05) } else { 0.0 };
    let r = lat.to_radians();
    (1.0 - (r.tan() + 1.0 / r.cos()).ln() / std::f64::consts::PI) / 2.0 * (1i64 << z.clamp(0, 22)) as f64 * TILE
}

fn world_x_to_lon(x: f64, z: i32) -> f64 {
    x / TILE / (1i64 << z.clamp(0, 22)) as f64 * 360.0 - 180.0
}

fn world_y_to_lat(y: f64, z: i32) -> f64 {
    let n = std::f64::consts::PI * (1.0 - 2.0 * y / TILE / (1i64 << z.clamp(0, 22)) as f64);
    n.sinh().atan().to_degrees()
}

fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => out.push(b as char),
            b' ' => out.push_str("%20"),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}


// --- Transit directions via Transitous/MOTIS (v0.0.35) -----------
//
// Free, no-key public transit routing (api.transitous.org,
// verified live from the sandbox: Berlin Hauptbahnhof ->
// Hackescher Markt returns real S-Bahn itineraries; Lahore
// returns an empty itinerary list — no feed coverage there).
// Results are cached on disk as an offline fallback (labelled
// cached, with the fetch time); no-coverage and offline states
// are stated honestly, never faked.

#[derive(Clone, Debug)]
struct TransitRoute {
    points: Vec<(f64, f64)>,
    minutes: f64,
    transfers: i64,
    steps: Vec<String>,
}

/// Decode an encoded polyline (Google/MOTIS format).
fn decode_polyline(encoded: &str, precision: i32) -> Vec<(f64, f64)> {
    let factor = 10f64.powi(precision.clamp(0, 9));
    let bytes = encoded.as_bytes();
    let (mut idx, mut lat, mut lon) = (0usize, 0i64, 0i64);
    let mut out = Vec::new();
    let read_delta = |bytes: &[u8], idx: &mut usize| -> Option<i64> {
        let (mut result, mut shift) = (0i64, 0u32);
        loop {
            let b = *bytes.get(*idx)? as i64;
            *idx += 1;
            if b < 63 {
                return None;
            }
            result |= (b - 63 & 0x1f) << shift;
            shift += 5;
            if b - 63 < 0x20 {
                break;
            }
            if shift > 60 {
                return None;
            }
        }
        Some(if result & 1 != 0 { !(result >> 1) } else { result >> 1 })
    };
    while idx < bytes.len() {
        let Some(dlat) = read_delta(bytes, &mut idx) else { break };
        let Some(dlon) = read_delta(bytes, &mut idx) else { break };
        lat += dlat;
        lon += dlon;
        out.push((lat as f64 / factor, lon as f64 / factor));
    }
    out
}

fn iso_hhmm(iso: &str) -> String {
    // "2026-12-11T17:21:00Z" -> "17:21Z". get() not slicing:
    // a non-ASCII server string panicked on the byte index.
    match iso.get(11..16) {
        Some(hhmm) if hhmm.chars().all(|c| c.is_ascii_digit() || c == ':') => {
            format!("{}Z", hhmm)
        }
        _ => iso.to_string(),
    }
}

/// Parse a Transitous /api/v1/plan response. Err("no-coverage")
/// when the feed returns no itinerary for the area.
fn parse_transitous(v: &serde_json::Value) -> Result<TransitRoute, String> {
    let itineraries = v["itineraries"].as_array().cloned().unwrap_or_default();
    // Prefer the first itinerary with a real transit leg.
    let itin = itineraries.iter()
        .find(|it| it["legs"].as_array().map(|legs| legs.iter().any(|l| l["mode"].as_str() != Some("WALK"))).unwrap_or(false))
        .or_else(|| itineraries.first())
        .ok_or_else(|| "no-coverage".to_string())?;
    let minutes = itin["duration"].as_f64().unwrap_or(0.0) / 60.0;
    let transfers = itin["transfers"].as_i64().unwrap_or(0);
    let mut steps = vec![format!("{:.0} min by transit · {} transfer{} (Transitous)",
        minutes, transfers, if transfers == 1 { "" } else { "s" })];
    let mut points: Vec<(f64, f64)> = Vec::new();
    if let Some(legs) = itin["legs"].as_array() {
        for leg in legs {
            let mode = leg["mode"].as_str().unwrap_or("");
            let from = leg["from"]["name"].as_str().unwrap_or("");
            let to = leg["to"]["name"].as_str().unwrap_or("");
            let leg_min = leg["duration"].as_f64().unwrap_or(0.0) / 60.0;
            if mode == "WALK" {
                steps.push(format!("Walk to {} ({:.0} min)", if to == "END" { "destination" } else { to }, leg_min));
            } else {
                let route = leg["routeShortName"].as_str()
                    .or_else(|| leg["displayName"].as_str())
                    .unwrap_or(mode);
                let dep = iso_hhmm(leg["from"]["departure"].as_str().unwrap_or(""));
                steps.push(format!("{} {} {} → {} ({:.0} min)", route, dep, from, to, leg_min));
            }
            if let Some(enc) = leg["legGeometry"]["points"].as_str() {
                let precision = leg["legGeometry"]["precision"].as_i64().unwrap_or(7) as i32;
                points.extend(decode_polyline(enc, precision));
            } else if let (Some(la), Some(lo)) = (leg["from"]["lat"].as_f64(), leg["from"]["lon"].as_f64()) {
                points.push((la, lo));
            }
        }
    }
    if steps.len() < 2 {
        return Err("no-coverage".into());
    }
    Ok(TransitRoute { points, minutes, transfers, steps })
}

fn transit_cache_file() -> std::path::PathBuf {
    markhor_core::data_dir().join("maps-transit-cache.json")
}

fn transit_cache_key(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> String {
    format!("{:.4},{:.4}->{:.4},{:.4}", lat1, lon1, lat2, lon2)
}

/// Live transit query with disk-cache offline fallback.
/// Returns (route, cached_epoch) — cached_epoch Some when the
/// live feed failed and a cached itinerary was used.
fn fetch_transit(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> Result<(TransitRoute, Option<u64>), String> {
    let url = format!("https://api.transitous.org/api/v1/plan?fromPlace={},{}&toPlace={},{}",
        lat1, lon1, lat2, lon2);
    let out = std::process::Command::new("curl")
        .args(["-sf", "--max-time", "10", "-A", "Markhor markhor-maps (Transitous transit directions)"])
        .arg("--").arg(&url)
        .output();
    let live = (|| -> Result<TransitRoute, String> {
        let o = out.map_err(|e| format!("curl: {}", e))?;
        if !o.status.success() {
            return Err(format!("Transitous HTTP/curl status {}", o.status));
        }
        let v: serde_json::Value = serde_json::from_slice(&o.stdout).map_err(|e| format!("Transitous JSON: {}", e))?;
        parse_transitous(&v)
    })();
    match live {
        Ok(route) => {
            // Cache for offline repeat queries (time-sensitive:
            // labelled with fetch epoch when served from cache).
            let epoch = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
            let mut cache = markhor_appkit::load_json(&transit_cache_file());
            if let Some(obj) = cache.as_object_mut() {
                obj.insert(transit_cache_key(lat1, lon1, lat2, lon2), serde_json::json!({
                    "epoch": epoch, "minutes": route.minutes, "transfers": route.transfers,
                    "steps": route.steps,
                    "points": route.points.iter().map(|(a, b)| serde_json::json!([a, b])).collect::<Vec<_>>(),
                }));
                markhor_appkit::save_json(&transit_cache_file(), &cache);
            }
            Ok((route, None))
        }
        Err(e) if e == "no-coverage" => Err(e),
        Err(e) => {
            let cache = markhor_appkit::load_json(&transit_cache_file());
            if let Some(hit) = cache.get(&transit_cache_key(lat1, lon1, lat2, lon2)) {
                let route = TransitRoute {
                    points: hit["points"].as_array().map(|a| a.iter().filter_map(|p| Some((p[0].as_f64()?, p[1].as_f64()?))).collect()).unwrap_or_default(),
                    minutes: hit["minutes"].as_f64().unwrap_or(0.0),
                    transfers: hit["transfers"].as_i64().unwrap_or(0),
                    steps: hit["steps"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default(),
                };
                if !route.steps.is_empty() {
                    return Ok((route, hit["epoch"].as_u64()));
                }
            }
            Err(e)
        }
    }
}

/// Parse an OSRM driving-route response into (points, km,
/// minutes, steps). v0.0.93: EVERY manoeuvre step of EVERY
/// leg is retained — the old fetch kept only summary + the
/// first 5 steps of leg 0 (`.take(5)`), so a long drive's
/// later manoeuvres were discarded before the scrolling
/// steps viewport (v0.0.90) ever saw them, and the
/// manoeuvre modifier (left/right/…) and step distance
/// were dropped too. Steps scroll in the existing 8-step
/// viewport, so retaining all of them costs no layout.
fn parse_osrm_route(v: &serde_json::Value)
    -> Result<(Vec<(f64, f64)>, f64, f64, Vec<String>), String>
{
    if v["code"].as_str() != Some("Ok") {
        return Err(format!("OSRM code {}", v["code"].as_str().unwrap_or("?")));
    }
    let route = v["routes"].as_array().and_then(|a| a.first()).ok_or("OSRM: no route")?;
    let pts: Vec<(f64, f64)> = route["geometry"]["coordinates"].as_array()
        .map(|cs| cs.iter().filter_map(|c| Some((c[1].as_f64()?, c[0].as_f64()?))).collect())
        .unwrap_or_default();
    if pts.len() < 2 { return Err("OSRM: empty geometry".into()); }
    let dist = route["distance"].as_f64().unwrap_or(0.0) / 1000.0;
    let dur = route["duration"].as_f64().unwrap_or(0.0) / 60.0;
    let mut steps = vec![format!("{:.1} km · {:.0} min by car (OSRM)", dist, dur)];
    if let Some(legs) = route["legs"].as_array() {
        for leg in legs {
            if let Some(ss) = leg["steps"].as_array() {
                for st in ss {
                    let mut parts: Vec<String> = Vec::new();
                    parts.push(st["maneuver"]["type"].as_str().unwrap_or("continue").to_string());
                    if let Some(m) = st["maneuver"]["modifier"].as_str() {
                        if !m.is_empty() { parts.push(m.to_string()); }
                    }
                    let name = st["name"].as_str().unwrap_or("");
                    if !name.is_empty() { parts.push(name.to_string()); }
                    let mut step = parts.join(" ");
                    let metres = st["distance"].as_f64().unwrap_or(0.0);
                    if metres >= 1000.0 {
                        step.push_str(&format!(" · {:.1} km", metres / 1000.0));
                    } else if metres > 0.0 {
                        step.push_str(&format!(" · {:.0} m", metres));
                    }
                    steps.push(step);
                }
            }
        }
    }
    Ok((pts, dist, dur, steps))
}

/// v0.0.21: search/directions run on a worker thread (curl can
/// take seconds; the UI must not freeze). Results arrive here.
enum NetResult {
    Route(Result<(Vec<(f64, f64)>, f64, f64, Vec<String>), String>),
    Transit(Result<(TransitRoute, Option<u64>), String>),
    Search(Result<(f64, f64, String), String>),
}

/// v0.0.89 Favourite Places panel scrollbar. Audit: the
/// panel painted every pin row and its height grew with the
/// pin count (44 + pins*34 + steps*22 from y=96), so at the
/// default 980x640 the 14th pin already pushed the panel
/// over the status pill (top h-28) and further pins painted
/// off the window with unreachable go/remove hits. Now the
/// panel is capped so its bottom stays at or above h-36
/// (8 px clear of the status pill): rows that fit paint/hit
/// (13 at 640 with no route steps, 8 with 8 steps, 15 at
/// 700), the rest scroll in row units with the shared
/// appkit scrollbar math, one favs_scrollbar geometry
/// helper shared by painting and the press hit-test,
/// mirroring the Weather lists (v0.0.86-88). The thumb sits
/// in the panel's right edge (track x = panel right - 10,
/// 6 px wide, clear of the remove hit which ends at 298);
/// label/remove geometry is unchanged. Wheel over the row
/// viewport scrolls pins instead of zooming the map (wheel
/// elsewhere still zooms). Adding a pin/favourite scrolls
/// it into view; removal, Clear Pins, route steps arriving
/// and resize clamp the offset so it cannot strand. Route
/// steps scroll the same way since v0.0.90 (below).
const FAVS_PANEL_X: i32 = 12;
const FAVS_PANEL_Y: i32 = 96; // map_y (52) + 44
const FAVS_ROW_TOP: i32 = 126; // first row hit y (text y 128 - 2)
fn favs_pitch(m: &markhor_theme::Metrics) -> i32 { m.sidebar_row_height }
fn favs_row_h(m: &markhor_theme::Metrics) -> i32 { m.sidebar_row_height - m.spacing_xs }
/// v0.0.90 route-steps viewport: 8 steps paint at a time
/// (the old hard cap), the rest scroll in step units.
const STEPS_VISIBLE: i32 = 8;
fn steps_pitch(m: &markhor_theme::Metrics) -> i32 { m.dense_row_height }

/// v0.0.196: panel width capped to the window
/// (12 px margins both sides); exact 300/410
/// at the default 980 width, 410 at narrow
/// 480, shrinking below 434 wide so the panel
/// and its scrollbar track never cross the
/// edge.
fn favs_panel_w(win_w: i32, steps: usize) -> i32 {
    let natural = if steps == 0 { 300 } else { 410 };
    natural.min((win_w - 2 * FAVS_PANEL_X).max(0))
}

/// v0.0.196 pin-row geometry inside the
/// bounded panel: label box and remove hit.
/// Exact at the default panel (label 24/210,
/// remove 262/36); below that the remove hit
/// stays inside the panel and the label
/// ellipsises clear of it.
fn fav_row_geom(panel_w: i32) -> (i32, i32) {
    let remove_x = 262.min(FAVS_PANEL_X + panel_w - 38).max(FAVS_PANEL_X);
    let label_w = 210.min(remove_x - 24 - 8).max(0);
    (label_w, remove_x)
}

fn favs_visible_rows(h: i32, steps: usize, m: &markhor_theme::Metrics) -> i32 {
    // Panel height is 44 + rows*34 + min(steps,8)*22 and
    // its bottom must stay <= h-36, clear of the status
    // pill (top h-28). At 980x640: 13 rows, no steps.
    let steps_h = steps.min(STEPS_VISIBLE as usize) as i32 * steps_pitch(&m);
    ((h - 36 - FAVS_PANEL_Y - 44 - steps_h) / favs_pitch(&m)).max(1)
}

fn favs_max_off(h: i32, total: usize, steps: usize, m: &markhor_theme::Metrics) -> i32 {
    (total as i32 - favs_visible_rows(h, steps, &m)).max(0)
}

struct FavsScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn favs_scrollbar(win_w: i32, h: i32, total: usize, steps: usize, off: i32, m: &markhor_theme::Metrics) -> Option<FavsScrollbar> {
    let visible = favs_visible_rows(h, steps, &m);
    let max_off = total as i32 - visible;
    if max_off <= 0 {
        return None;
    }
    let track_h = (visible - 1) * favs_pitch(&m) + favs_row_h(&m);
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        FAVS_ROW_TOP, track_h, visible, max_off, off.clamp(0, max_off));
    Some(FavsScrollbar {
        track_x: FAVS_PANEL_X + favs_panel_w(win_w, steps) - 10,
        track_y: FAVS_ROW_TOP, track_h,
        thumb_y, thumb_h, max_off, page: visible,
    })
}

/// v0.0.90 route-steps scrollbar geometry, same pattern as
/// favs_scrollbar: track in the panel's right edge below the
/// pin rows (clear of the favs thumb, which ends above the
/// steps area, and of step text, which ends at panel x+398),
/// one helper shared by painting and the press hit-test.
/// None when every step fits (short lists paint no thumb).
fn steps_top(h: i32, pins: usize, steps: usize, m: &markhor_theme::Metrics) -> i32 {
    let visible = favs_visible_rows(h, steps, &m);
    let slot = if pins == 0 { 1 } else { pins.min(visible as usize) as i32 };
    // First step text y: map_y (52) + 84 + slot*34.
    136 + slot * favs_pitch(&m)
}

fn steps_max_off(total: usize, _m: &markhor_theme::Metrics) -> i32 {
    (total as i32 - STEPS_VISIBLE).max(0)
}

fn steps_scrollbar(win_w: i32, h: i32, pins: usize, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<FavsScrollbar> {
    let max_off = steps_max_off(total, &m);
    if max_off <= 0 {
        return None;
    }
    let track_y = steps_top(h, pins, total, m);
    let track_h = STEPS_VISIBLE * steps_pitch(&m);
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, STEPS_VISIBLE, max_off, off.clamp(0, max_off));
    Some(FavsScrollbar {
        track_x: FAVS_PANEL_X + favs_panel_w(win_w, total) - 10,
        track_y, track_h,
        thumb_y, thumb_h, max_off, page: STEPS_VISIBLE,
    })
}

/// v0.0.118 status-strip bound. Audit: the status
/// strip painted unbounded — pill width was measured
/// text + 16 at x=8 (text at 16, h-22) and the line
/// carries the search query / found place name
/// ("Searching for <q>…", cached/live place name,
/// "Favourite saved: <label>"), so a long query/name
/// ran the pill and ink past the window edge. Now the
/// text ellipsises into the width left after the
/// spacing_lg right margin and the pill's own 8+8
/// padding (text max_w=940 at the default 980-wide
/// window, pill capped at 956 ending 16 before the
/// edge), ink at the same origin as before, so it
/// never crosses the edge at any name length and a
/// short status paints exactly as before.
fn status_strip_max_w(w: i32, margin: i32) -> f64 {
    (w - 8 - margin - 16).max(0) as f64
}

/// v0.0.196 bounded-geometry pass. Audit at
/// narrow 480 / font_size 17: the toolbar
/// search field (12..312) and Search button
/// (320..404) overlapped the right-anchored
/// zoom/Drop Pin/Clear Pins group; the second
/// row's backing pill was a fixed 792 px
/// (8..800) with Directions/My Location/
/// Transit painted and hit-tested past the
/// edge; the Favourite Places empty line
/// painted unbounded; the loading veil card
/// forced a 280 px minimum past very narrow
/// edges and the partial-load pill centred
/// unbounded. Now every row is bounded:
/// exact at the default 980 width, shrinking
/// proportionally inside the window below
/// that (labels ellipsise in-button), widths
/// clamp at 0. Pure; MAPS_GEOM logs it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RowGeom { xs: Vec<i32>, ws: Vec<i32> }

impl RowGeom {
    fn right(&self) -> i32 {
        match (self.xs.last(), self.ws.last()) {
            (Some(x), Some(w)) => x + w,
            _ => 0,
        }
    }
}

/// Toolbar row: search field, Search, zoom
/// out/in, Drop Pin, Clear Pins (the last two
/// measured). Exact while the natural row
/// fits (field 12/300, Search 320/84, right
/// group anchored at w-12); below that all
/// six shrink proportionally from x=12 with
/// spacing_sm gaps, right edge at w-12.
fn toolbar_geom(w: i32, drop_w: i32, clear_w: i32,
                m: &markhor_theme::Metrics) -> RowGeom {
    let w = w.max(0);
    let gap = m.spacing_sm.max(0);
    // S13-204: fixed widths ellipsised Search/actions at
    // 20 pt even in a wide window; they grow with text.
    let d = (m.font_size - 11.0).max(0.0) as i32;
    let natural = [(300 - d * 6).max(180), 84 + d * 7, 40 + d * 2, 40 + d * 2, drop_w.max(0), clear_w.max(0)];
    let total: i32 = natural.iter().sum::<i32>() + gap * 5;
    if total <= (w - 24).max(0) {
        let clear_x = w - 12 - natural[5];
        let drop_x = clear_x - gap - natural[4];
        RowGeom {
            xs: vec![12, 12 + natural[0] + gap, drop_x - (natural[2] + gap) - (natural[3] + gap), drop_x - (natural[3] + gap),
                     drop_x, clear_x],
            ws: natural.to_vec(),
        }
    } else {
        let ws = markhor_appkit::bounded_button_row_gap(
            &natural, (w - 24).max(0), gap, m);
        let mut xs = Vec::with_capacity(ws.len());
        let mut x = 12.min(w);
        for &bw in &ws { xs.push(x.min(w)); x += bw + gap; }
        RowGeom { xs, ws }
    }
}

/// Actions row: Favourite, Places, map type,
/// Directions, My Location, Transit on a
/// backing pill capped at maps_actions_max_width
/// and the window. Exact at 980 (xs 12..672,
/// pill 8/792); below that the buttons shrink
/// proportionally inside w-24 and the pill
/// follows them inside the window.
fn actions_geom(w: i32, m: &markhor_theme::Metrics) -> (RowGeom, i32) {
    let w = w.max(0);
    let gap = m.spacing_sm.max(0);
    let d = (m.font_size - 11.0).max(0.0) as i32;
    let natural = [120 + d * 9, 110 + d * 8, 130 + d * 8, 120 + d * 9, 140 + d * 9, 120 + d * 7];
    let cap = m.maps_actions_max_width.max(0) + d * 55;
    let avail = (w - 24).max(0).min((cap - 12).max(0));
    let ws = markhor_appkit::bounded_button_row_gap(&natural, avail, gap, m);
    let mut xs = Vec::with_capacity(ws.len());
    let mut x = 12.min(w);
    for &bw in &ws { xs.push(x.min(w)); x += bw + gap; }
    let row = RowGeom { xs, ws };
    let pill_w = (row.right() + 8 - 8)
        .min(cap)
        .min((w - 16).max(0)).max(0);
    (row, pill_w)
}

/// Loading veil card width: exact 440 at the
/// default 980 (432 at narrow 480), capped by
/// the spacing_xl margins so it never crosses
/// the window edge (the old 280 px floor did
/// below 328 wide).
fn veil_card_w(w: i32, m: &markhor_theme::Metrics) -> f64 {
    ((w - 2 * m.spacing_xl.max(0)).max(0)).min(440) as f64
}

/// Veil card height: exact 196 (228 with the
/// Retry button) at default text; grows at
/// large text so the two-line caption clears
/// the spinner/progress row (seen overlapping
/// at font_size 17 in the v0.0.196 captures).
fn veil_card_h(retry: bool, m: &markhor_theme::Metrics) -> f64 {
    let base: f64 = if retry { 228.0 } else { 196.0 };
    // Caption top is card_y+108 (pin disc +
    // title above it); spinner row top is
    // card_h-38, Retry top card_h-52.
    let caption_bottom = 108.0
        + 2.0 * markhor_render::line_height(m, m.caption_font_size + 1.0);
    let need = caption_bottom + m.spacing_md.max(0) as f64
        + if retry { 52.0 } else { 38.0 };
    base.max(need.ceil())
}

/// Partial-load pill width: measured label +
/// spinner room, capped inside the window.
fn loading_pill_w(w: i32, label_w: f64) -> f64 {
    (label_w + 52.0).min((w - 32).max(0) as f64).max(0.0)
}

/// What the partial-tile pill must say, if anything
/// (2026-12-19 audit: 3 of 12 tiles loaded, the rest a
/// white grid, and once the fetches settled NO message at
/// all — the pill only existed while loading). Returns
/// (label, offer_retry). No tiles at all is the full veil's
/// job, not the pill's.
fn tile_notice(loaded: usize, total: usize, loading: usize, failed: usize) -> Option<(String, bool)> {
    if loaded == 0 || total == 0 {
        return None;
    }
    if loading > 0 && failed > 0 {
        Some((format!("Loading tiles… {loaded} of {total} · {failed} couldn't load"), false))
    } else if loading > 0 {
        Some((format!("Loading tiles… {loaded} of {total}"), false))
    } else if failed > 0 {
        Some((format!("{failed} of {total} tiles couldn't load — check your connection"), true))
    } else {
        None
    }
}

#[derive(Clone)]
struct Pin {
    lat: f64,
    lon: f64,
    label: String,
}

struct Maps {
    conn: markhor_appkit::Conn,
    win: x11rb::protocol::xproto::Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    lat: f64,
    lon: f64,
    zoom: i32,
    pins: Vec<Pin>,
    query: String,
    query_c: usize,
    focus_search: bool,
    status: String,
    drag: Option<(i32, i32, f64, f64)>, // start x, y, centre world x, y
    inflight: Arc<Mutex<HashSet<(i32, i32, i32)>>>,
    failed: Arc<Mutex<HashSet<(i32, i32, i32)>>>,
    dirty: Arc<AtomicBool>,
    tile_surfaces: std::collections::HashMap<(i32, i32, i32), Option<cairo::ImageSurface>>,
    // Item I1: context menu + clipboard (map area).
    menu: markhor_appkit::ContextMenu,
    clip: markhor_appkit::Clipboard,
    menu_lat: f64,
    menu_lon: f64,
    map_type: String, // "standard" | "satellite" (Esri World Imagery tiles)
    route: Vec<(f64, f64)>,
    route_steps: Vec<String>,
    show_favs: bool,
    /// v0.0.89: Favourite Places row offset + thumb drag
    /// (grab, track_y, track_h, thumb_h, max_off).
    favs_scroll: i32,
    favs_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_favs_scroll: std::time::Instant,
    /// v0.0.90: route-steps offset + thumb drag, same shape.
    steps_scroll: i32,
    steps_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_steps_scroll: std::time::Instant,
    /// v0.0.19 (A12): loading veil currently shown (full card
    /// when no tiles yet, small pill while some are loading) —
    /// MAPS_VEIL logs once per show, on the false→true edge.
    veil_shown: bool,
    veil_tick: std::time::Instant,
    net_rx: std::sync::mpsc::Receiver<NetResult>,
    net_tx: std::sync::mpsc::Sender<NetResult>,
    net_busy: bool,
    /// Last (loaded,total) tile counts logged, so MAPS_TILES
    /// logs on change to a settled state, not every frame.
    tiles_logged: (usize, usize),
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
    /// Tile counts + spinner phase for the frame being
    /// painted (computed in draw(), read by draw_body()).
    tiles_frame: (usize, usize, usize, usize),
    spinner_phase: f64,
    // v0.0.118 last logged status-strip geometries.
    status_log: Vec<String>,
    // v0.0.196 last logged bounded geometries.
    geom_log: Vec<String>,
}

impl Maps {
    fn clamp_favs_scroll(&mut self) {
        let max_off = favs_max_off(self.h, self.pins.len(), self.route_steps.len(), &self.theme.metrics);
        self.favs_scroll = self.favs_scroll.clamp(0, max_off);
    }

    fn favs_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.favs_sb_drag.is_some()
                    || self.last_favs_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.89 Favourite Places scrollbar press: thumb
    /// press drags (grab offset preserved, no jump), track
    /// click pages/jumps per scrollbar_click, only while
    /// the panel is open and the thumb shown, checked
    /// before the row/control hits.
    fn favs_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if !self.show_favs {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.favs_scrollbar_shown(&m) {
            return false;
        }
        let Some(sb) = favs_scrollbar(
            self.w, self.h, self.pins.len(), self.route_steps.len(), self.favs_scroll, &m)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= FAVS_PANEL_X + favs_panel_w(self.w, self.route_steps.len())
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_favs_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.favs_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("MAPS_FAVS_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.favs_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.favs_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.favs_scroll = next;
            println!("MAPS_FAVS_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.89: paint the Favourite Places thumb, only
    /// while shown per scrollbar_visibility.
    fn paint_favs_scrollbar(&self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        if self.favs_scrollbar_shown(m) {
            if let Some(sb) = favs_scrollbar(
                self.w, self.h, self.pins.len(), self.route_steps.len(), self.favs_scroll, &m) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64,
                    markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                    t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
    }

    fn clamp_steps_scroll(&mut self) {
        self.steps_scroll = self.steps_scroll.clamp(0, steps_max_off(self.route_steps.len(), &self.theme.metrics));
    }

    fn steps_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.steps_sb_drag.is_some()
                    || self.last_steps_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.90 route-steps scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while the panel
    /// is open and the thumb shown, checked before the
    /// row/control hits.
    fn steps_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if !self.show_favs {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.steps_scrollbar_shown(&m) {
            return false;
        }
        let Some(sb) = steps_scrollbar(
            self.w, self.h, self.pins.len(), self.route_steps.len(), self.steps_scroll, &m)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= FAVS_PANEL_X + favs_panel_w(self.w, self.route_steps.len())
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_steps_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.steps_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("MAPS_STEPS_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.steps_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.steps_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.steps_scroll = next;
            println!("MAPS_STEPS_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.90: paint the route-steps thumb, only while
    /// shown per scrollbar_visibility.
    fn paint_steps_scrollbar(&self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        if self.steps_scrollbar_shown(m) {
            if let Some(sb) = steps_scrollbar(
                self.w, self.h, self.pins.len(), self.route_steps.len(), self.steps_scroll, &m) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64,
                    markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                    t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
    }

    fn save_state(&self) {
        let pins: Vec<serde_json::Value> = self
            .pins
            .iter()
            .map(|p| serde_json::json!({"lat": p.lat, "lon": p.lon, "label": p.label}))
            .collect();
        markhor_appkit::save_json(
            &markhor_core::data_dir().join("maps.json"),
            &serde_json::json!({"lat": self.lat, "lon": self.lon, "zoom": self.zoom, "pins": pins,
                "favourites": self.pins.iter().map(|p| serde_json::json!({"lat": p.lat, "lon": p.lon, "label": p.label})).collect::<Vec<_>>(),
                "map_type": self.map_type}),
        );
    }

    fn request_tile(&mut self, z: i32, x: i32, y: i32) {
        let key = (z, x, y);
        if self.tile_surfaces.contains_key(&key) {
            return;
        }
        // R9 bound: panning retained every tile surface
        // (256x256 each) for the process lifetime.
        if self.tile_surfaces.len() >= 384 {
            self.tile_surfaces.clear();
        }
        let path = tile_path_t(&self.map_type.clone(), z, x, y);
        let kind = self.map_type.clone();
        if path.exists() {
            // A corrupt/truncated cache entry (interrupted
            // write, an error page from an older build) used
            // to insert a permanent None placeholder: the
            // tile counted as neither loading nor failed, so
            // no retry was ever offered. Evict and refetch.
            if cached_tile_ok(&path) {
                if let Some(surf) = markhor_appkit::load_image_cached(&path, 256) {
                    self.tile_surfaces.insert(key, Some(surf));
                    return;
                }
            }
            let _ = std::fs::remove_file(&path);
        }
        if self.failed.lock().unwrap().contains(&key) {
            self.tile_surfaces.insert(key, None);
            return;
        }
        {
            let mut inf = self.inflight.lock().unwrap();
            if inf.contains(&key) {
                return;
            }
            inf.insert(key);
        }
        // Placeholder while fetching so we don't respawn.
        self.tile_surfaces.insert(key, None);
        let inflight = self.inflight.clone();
        let failed = self.failed.clone();
        let dirty = self.dirty.clone();
        std::thread::spawn(move || {
            let _ = std::fs::create_dir_all(path.parent().unwrap());
            let tmp = path.with_extension("png.part");
            // -f: an HTTP error (403/404/5xx) must fail the fetch,
            // never be cached as a "tile". The magic check below
            // is the second line: only real PNG/JPEG bytes land
            // in the cache (v0.0.21 live-tile proof found the old
            // size-only check would cache an error page >100 B).
            // stdout/stderr are nulled as well as -o: tile
            // bytes must never reach the app log, whatever
            // curl decides to print.
            let ok = std::process::Command::new("curl")
                .args(tile_curl_args(&kind, z, x, y, &tmp))
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
                && std::fs::read(&tmp).map(|b| valid_tile_bytes(&b)).unwrap_or(false);
            if ok {
                let _ = std::fs::rename(&tmp, &path);
                enforce_cap(&tiles_dir(), cache_cap_bytes());
            } else {
                let _ = std::fs::remove_file(&tmp);
                failed.lock().unwrap().insert(key);
            }
            inflight.lock().unwrap().remove(&key);
            dirty.store(true, Ordering::SeqCst);
        });
    }

    fn draw(&mut self) {
        self.clamp_favs_scroll();
        self.clamp_steps_scroll();
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        // Map area below the toolbar.
        let map_y = 52;
        let map_h = h - map_y;
        let cx = lon_to_world_x(self.lon, self.zoom);
        let cy = lat_to_world_y(self.lat, self.zoom);
        // Request the tiles the view needs.
        let x0 = ((cx - w as f64 / 2.0) / TILE).floor() as i32;
        let x1 = ((cx + w as f64 / 2.0) / TILE).floor() as i32;
        let y0 = ((cy - map_h as f64 / 2.0) / TILE).floor() as i32;
        let y1 = ((cy + map_h as f64 / 2.0) / TILE).floor() as i32;
        let n = 1 << self.zoom;
        for ty in y0..=y1 {
            for tx in x0..=x1 {
                if tx >= 0 && tx < n && ty >= 0 && ty < n {
                    self.request_tile(self.zoom, tx, ty);
                }
            }
        }
        // v0.0.19 (A12) veil state for this frame: how many of
        // the needed tiles are loaded / in flight / failed.
        let (mut tiles_total, mut tiles_loaded, mut tiles_loading, mut tiles_failed) = (0usize, 0usize, 0usize, 0usize);
        {
            let inflight = self.inflight.lock().unwrap();
            let failed = self.failed.lock().unwrap();
            for ty in y0..=y1 {
                for tx in x0..=x1 {
                    if tx < 0 || tx >= n || ty < 0 || ty >= n {
                        continue;
                    }
                    tiles_total += 1;
                    let key = (self.zoom, tx, ty);
                    if matches!(self.tile_surfaces.get(&key), Some(Some(_))) {
                        tiles_loaded += 1;
                    } else if inflight.contains(&key) {
                        tiles_loading += 1;
                    } else if failed.contains(&key) {
                        tiles_failed += 1;
                    }
                }
            }
        }
        let veil_visible = tiles_loaded == 0 || tiles_loading > 0;
        if veil_visible && !self.veil_shown {
            println!("MAPS_VEIL shown");
            markhor_core::log("markhor-maps", "MAPS_VEIL shown");
        }
        self.veil_shown = veil_visible;
        if tiles_loading == 0 && tiles_total > 0 && self.tiles_logged != (tiles_loaded, tiles_total) {
            self.tiles_logged = (tiles_loaded, tiles_total);
            println!("MAPS_TILES loaded={} total={} failed={}", tiles_loaded, tiles_total, tiles_failed);
            markhor_core::log("markhor-maps", &format!("MAPS_TILES loaded={} total={} failed={}", tiles_loaded, tiles_total, tiles_failed));
        }
        self.tiles_frame = (tiles_total, tiles_loaded, tiles_loading, tiles_failed);
        self.spinner_phase = if m.reduce_motion {
            0.0
        } else {
            (std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() % 900)
                .unwrap_or(0) as f64
                / 900.0)
                * std::f64::consts::TAU
        };
        // v0.0.46: retained-scene draw. Nodes: backdrop /
        // toolbar (search + zoom/pin buttons) / map (tiles,
        // pins, route, veil, second toolbar row, favourites
        // panel, status pill). Search typing repaints the
        // toolbar only; pan/zoom/pin/favourite repaints the
        // map only; an unchanged frame paints/presents 0.
        // Tile fetching, veil logging and save_state above/
        // elsewhere are untouched.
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
            let b = Bounds::new(0, 0, w, map_y.min(h));
            let ctl = self.ctl_fp(b);
            let bar = (self.query.clone(), self.query_c, self.focus_search);
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&bar.0).u64(bar.1 as u64).bool(bar.2)
                    .bool(caret && bar.2);
            }));
        }
        {
            let b = Bounds::new(0, map_y.min(h), w, (h - map_y).max(0));
            let ctl = self.ctl_fp(b);
            let mut tiles: Vec<String> = self.tile_surfaces.iter()
                .map(|(k, v)| format!("{:?}={}", k, v.is_some())).collect();
            tiles.sort();
            let pins: Vec<String> = self.pins.iter()
                .map(|p| format!("{}|{}|{}", p.lat, p.lon, p.label)).collect();
            let map = (self.lat, self.lon, self.zoom, pins.join(";"),
                self.map_type.clone(), self.show_favs,
                format!("{:?}", self.route), self.route_steps.join(";"),
                self.status.clone(), tiles.join(";"), self.tiles_frame,
                if tiles_loading > 0 { self.spinner_phase } else { 0.0 },
                self.favs_scroll, self.favs_scrollbar_shown(&m),
                self.steps_scroll, self.steps_scrollbar_shown(&m));
            specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).f64(map.0).f64(map.1).i32(map.2).str(&map.3)
                    .str(&map.4).bool(map.5).str(&map.6).str(&map.7)
                    .str(&map.8).str(&map.9)
                    .u64(map.10.0 as u64).u64(map.10.1 as u64)
                    .u64(map.10.2 as u64).u64(map.10.3 as u64).f64(map.11)
                    .i32(map.12).bool(map.13).i32(map.14).bool(map.15);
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

    fn draw_body(&mut self, ctx: cairo::Context, m: markhor_theme::Metrics, t: markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        let map_y = 52;
        let map_h = h - map_y;
        let cx = lon_to_world_x(self.lon, self.zoom);
        let cy = lat_to_world_y(self.lat, self.zoom);
        let x0 = ((cx - w as f64 / 2.0) / TILE).floor() as i32;
        let x1 = ((cx + w as f64 / 2.0) / TILE).floor() as i32;
        let y0 = ((cy - map_h as f64 / 2.0) / TILE).floor() as i32;
        let y1 = ((cy + map_h as f64 / 2.0) / TILE).floor() as i32;
        let n = 1 << self.zoom;
        let (tiles_total, tiles_loaded, tiles_loading, tiles_failed) = self.tiles_frame;
        self.hits.clear();
        // Map pan area first (toolbar hits register later and win
        // the reverse search): Drag kind = move cursor, and it
        // makes the ButtonPress maparea branch reachable.
        self.hits.push_kind(0, map_y, w, (h - map_y).max(0), "maparea", markhor_appkit::HitKind::Drag);
        {
            markhor_render::set(&ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            // Tiles (clipped to the map area).
            ctx.save().unwrap();
            ctx.rectangle(0.0, map_y as f64, w as f64, map_h as f64);
            ctx.clip();
            let failed_tiles = self.failed.lock().unwrap().clone();
            let mut any_tile = false;
            for ty in y0..=y1 {
                for tx in x0..=x1 {
                    if tx < 0 || tx >= n || ty < 0 || ty >= n {
                        continue;
                    }
                    let dx = tx as f64 * TILE - cx + w as f64 / 2.0;
                    let dy = ty as f64 * TILE - cy + map_h as f64 / 2.0 + map_y as f64;
                    match self.tile_surfaces.get(&(self.zoom, tx, ty)) {
                        Some(Some(img)) => {
                            let _ = ctx.set_source_surface(img, dx, dy);
                            let _ = ctx.paint();
                            any_tile = true;
                        }
                        _ if tiles_loaded == 0 => {
                            // No tiles at all: the designed veil
                            // below covers the map area instead of
                            // the old white placeholder grid.
                        }
                        _ => {
                            // Missing tile: a muted wash, never
                            // blank white (which reads as a broken
                            // window), and a failed tile says so.
                            // S13-204: a 14% wash over the dark
                            // background read as a black broken
                            // rectangle; solid surface + a label.
                            markhor_render::set(&ctx, t.colors.c(&t.colors.surface));
                            ctx.rectangle(dx, dy, TILE, TILE);
                            let _ = ctx.fill();
                            markhor_render::stroke_rounded(&ctx, dx + 0.5, dy + 0.5, TILE - 1.0, TILE - 1.0, 0.0, t.colors.c(&t.colors.border), 1.0);
                            markhor_render::draw_text_box(&ctx, dx + 8.0, dy + TILE / 2.0 - 8.0, TILE - 16.0, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), if failed_tiles.contains(&(self.zoom, tx, ty)) { "Tile unavailable" } else { "Loading tile\u{2026}" }, true);
                        }
                    }
                }
            }
            // Pins.
            for pin in &self.pins {
                let px = lon_to_world_x(pin.lon, self.zoom) - cx + w as f64 / 2.0;
                let py = lat_to_world_y(pin.lat, self.zoom) - cy + map_h as f64 / 2.0 + map_y as f64;
                if px >= -20.0 && px <= w as f64 + 20.0 && py >= map_y as f64 - 30.0 && py <= h as f64 + 10.0 {
                    markhor_appkit::draw_map_pin(&ctx, px, py + 4.0,
                        markhor_theme::Rgba::rgb("#ff3b30"),
                        markhor_theme::Rgba(1.0, 1.0, 1.0, 1.0));
                }
            }
            // OSRM route line.
            if self.route.len() > 1 {
                markhor_render::set(&ctx, t.colors.c(&t.colors.accent));
                ctx.set_line_width(4.0);
                for (i, (la, lo)) in self.route.iter().enumerate() {
                    let px = lon_to_world_x(*lo, self.zoom) - cx + w as f64 / 2.0;
                    let py = lat_to_world_y(*la, self.zoom) - cy + map_h as f64 / 2.0 + map_y as f64;
                    if i == 0 { ctx.move_to(px, py); } else { ctx.line_to(px, py); }
                }
                let _ = ctx.stroke();
            }
            // v0.0.19 (A12) designed loading veil. No tiles yet:
            // a centred card (pin glyph, caption, spinner +
            // progress while loading; honest offline caption when
            // fetches failed) over a plain surface — never the
            // white placeholder grid. Some tiles present: only a
            // small loading pill, loaded tiles stay visible.
            let spinner_phase = self.spinner_phase;
            let draw_spinner = |ctx: &cairo::Context, cx: f64, cy: f64, r: f64| {
                markhor_appkit::draw_spinner(ctx, cx, cy, r, spinner_phase, &t);
            };
            if !any_tile {
                markhor_render::set(&ctx, t.colors.c(&t.colors.surface));
                ctx.rectangle(0.0, map_y as f64, w as f64, map_h as f64);
                let _ = ctx.fill();
                let card_w = veil_card_w(w, &m);
                // Taller when the Retry button shows, so it never
                // overlaps the caption's second line (v0.0.21 shot).
                let card_h = veil_card_h(tiles_loading == 0 && tiles_failed > 0, &m);
                let card_x = (w as f64 - card_w) / 2.0;
                let card_y = map_y as f64 + (map_h as f64 - card_h) / 2.0;
                markhor_render::draw_shadow(&ctx, &m, card_x, card_y, card_w, card_h, m.card_radius);
                markhor_appkit::draw_card(&ctx, card_x, card_y, card_w, card_h, &m, &t);
                // Map-pin glyph in an accent disc (vector, no assets).
                let (px, py) = (w as f64 / 2.0, card_y + m.spacing_xl as f64 + 22.0);
                ctx.arc(px, py, 22.0, 0.0, std::f64::consts::TAU);
                markhor_render::set(&ctx, t.colors.c(&t.colors.accent).with_alpha(0.16));
                let _ = ctx.fill();
                markhor_appkit::draw_map_pin(&ctx, px, py + 13.0,
                    t.colors.c(&t.colors.accent),
                    t.colors.c(&t.colors.background));
                let loading = tiles_loading > 0;
                let title = if loading { "Loading map tiles" } else { "No map tiles for this area yet" };
                markhor_render::draw_text_box(&ctx, card_x + m.spacing_lg as f64, py + 34.0, (card_w - 2.0 * m.spacing_lg as f64).max(0.0), &m.font_family, m.heading_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), title, true);
                let caption = if loading {
                    "Tiles download from OpenStreetMap when a connection is available; cached areas work offline."
                } else if tiles_failed > 0 {
                    "Tiles couldn't be downloaded for this area — cached areas still work offline."
                } else {
                    "Tiles download from OpenStreetMap when a connection is available; cached areas work offline."
                };
                markhor_render::draw_text_multiline(&ctx, card_x + m.spacing_lg as f64, py + 62.0, (card_w - 2.0 * m.spacing_lg as f64).max(0.0), &m.font_family, m.caption_font_size + 1.0, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), caption, 2, true);
                if !loading && tiles_failed > 0 {
                    // Honest retry: failed tiles are not retried
                    // silently forever; the user asks again.
                    let retry_w = 120.min((w - 24).max(0));
                    markhor_appkit::button(&ctx, &mut self.hits, ((w - retry_w) / 2).max(0), (card_y + card_h - 52.0) as i32, retry_w, "Retry", true, "tiles:retry", &m, &t);
                }
                if loading {
                    // Spinner + honest progress (loaded / needed).
                    draw_spinner(&ctx, px - 52.0, card_y + card_h - 30.0, 8.0);
                    markhor_render::draw_text_box(&ctx, px - 36.0, card_y + card_h - 38.0, (card_x + card_w - m.spacing_lg as f64 - (px - 36.0)).max(0.0), &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("{} of {} tiles", tiles_loaded, tiles_total), false);
                    let bar_w = (card_w - 2.0 * m.spacing_lg as f64).max(0.0);
                    let bar_x = card_x + m.spacing_lg as f64;
                    let bar_y = card_y + card_h - 14.0;
                    markhor_render::fill_rounded(&ctx, bar_x, bar_y, bar_w, 4.0, m.radius_xs / 2.0, t.colors.c(&t.colors.border).with_alpha(0.6));
                    if tiles_total > 0 && tiles_loaded > 0 {
                        markhor_render::fill_rounded(&ctx, bar_x, bar_y, bar_w * tiles_loaded as f64 / tiles_total as f64, 4.0, m.radius_xs / 2.0, t.colors.c(&t.colors.accent));
                    }
                }
            } else if let Some((label, retry)) = tile_notice(tiles_loaded, tiles_total, tiles_loading, tiles_failed) {
                // Partial load or partial failure: small pill
                // only — loaded tiles underneath stay fully
                // visible, and a settled failure offers Retry
                // instead of silently leaving gaps.
                let (tw, _) = markhor_render::text_size(&ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &label);
                let retry_w = if retry { markhor_appkit::button_width(&ctx, "Retry", &m) } else { 0 };
                let pill_w = loading_pill_w(w, tw + if retry { retry_w as f64 + 12.0 } else { 0.0 });
                let pill_h = (m.button_height + 10) as f64;
                let pill_x = (w as f64 - pill_w) / 2.0;
                // S13-204: sit clear ABOVE the status pill
                // (they overlapped at large text).
                let status_h = markhor_appkit::text_line_px(m.small_font_size, m.line_height_factor) + 2 * m.spacing_xs;
                let pill_y = h as f64 - 6.0 - status_h as f64 - 8.0 - pill_h;
                markhor_render::fill_rounded(&ctx, pill_x, pill_y, pill_w, pill_h, pill_h / 2.0, t.colors.c(&t.colors.background).with_alpha(0.96));
                markhor_render::stroke_rounded(&ctx, pill_x, pill_y, pill_w, pill_h, pill_h / 2.0, t.colors.c(&t.colors.border).with_alpha(0.6), 1.0);
                if tiles_loading > 0 {
                    draw_spinner(&ctx, pill_x + 18.0, pill_y + pill_h / 2.0, 7.0);
                }
                markhor_render::draw_text_box_vcenter(&ctx, pill_x + 32.0, pill_y, (pill_w - 40.0 - if retry { retry_w as f64 + 8.0 } else { 0.0 }).max(0.0), pill_h, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &label, false);
                if retry {
                    markhor_appkit::button(&ctx, &mut self.hits, (pill_x + pill_w - retry_w as f64 - 6.0) as i32, (pill_y + 5.0) as i32, retry_w, "Retry", true, "tiles:retry", &m, &t);
                }
            }
            ctx.restore().unwrap();
            // Toolbar (v0.0.196 bounded: exact at
            // 980, proportional shrink inside the
            // window below that; Drop/Clear widths
            // measured, v0.0.49).
            let clear_w = markhor_appkit::button_width(&ctx, "Clear Pins", &m);
            let drop_w = markhor_appkit::button_width(&ctx, "Drop Pin", &m);
            let tb = toolbar_geom(w, drop_w, clear_w, &m);
            markhor_appkit::search_field(&ctx, &mut self.hits, tb.xs[0], 12, tb.ws[0], &self.query, self.query_c, self.focus_search, "Search places", "field:search", Some("search:clear"), &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, tb.xs[1], 12, tb.ws[1], "Search", false, "search", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, tb.xs[2], 12, tb.ws[2], "−", false, "zoomout", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, tb.xs[3], 12, tb.ws[3], "+", false, "zoomin", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, tb.xs[4], 12, tb.ws[4], "Drop Pin", false, "pin", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, tb.xs[5], 12, tb.ws[5], "Clear Pins", false, "clearpins", &m, &t);
            // Second toolbar row: favourites, map
            // type, directions, location (bounded
            // by maps_actions_max_width + window).
            let (ac, pill_w) = actions_geom(w, &m);
            markhor_render::fill_rounded(&ctx, 8.0, (map_y + 4) as f64, pill_w as f64, (m.button_height + 8) as f64, m.radius_lg, t.colors.c(&t.colors.background).with_alpha(0.92));
            markhor_appkit::button(&ctx, &mut self.hits, ac.xs[0], map_y + 8, ac.ws[0], "★ Favourite", false, "fav:add", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, ac.xs[1], map_y + 8, ac.ws[1], if self.show_favs { "Hide Places" } else { "Places" }, self.show_favs, "fav:list", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, ac.xs[2], map_y + 8, ac.ws[2], if self.map_type == "satellite" { "Satellite" } else { "Standard" }, self.map_type == "satellite", "maptype", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, ac.xs[3], map_y + 8, ac.ws[3], "Directions", false, "directions", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, ac.xs[4], map_y + 8, ac.ws[4], "My Location", false, "mylocation", &m, &t);
            markhor_appkit::button(&ctx, &mut self.hits, ac.xs[5], map_y + 8, ac.ws[5], "Transit", false, "transit", &m, &t);
            // v0.0.196 geometry log, once per
            // distinct layout (proof gate).
            let geom_log = format!(
                "win_w={} field_x={} field_w={} search_x={} search_w={} zoomout_x={} clear_right={} actions_right={} pill_right={} panel_w={} panel_steps_w={} card_w={}",
                w, tb.xs[0], tb.ws[0], tb.xs[1], tb.ws[1], tb.xs[2],
                tb.right(), ac.right(), 8 + pill_w,
                favs_panel_w(w, 0), favs_panel_w(w, 1),
                veil_card_w(w, &m) as i32);
            if !self.geom_log.contains(&geom_log) {
                println!("MAPS_GEOM {}", geom_log);
                self.geom_log.push(geom_log);
            }
            if self.show_favs {
                // v0.0.89: capped panel, scrolling pin rows
                // (absolute indices, so go/remove stay
                // correct when scrolled); identical layout
                // when every pin fits.
                self.clamp_favs_scroll();
                self.clamp_steps_scroll();
                let pw2 = favs_panel_w(w, self.route_steps.len());
                let visible = favs_visible_rows(h, self.route_steps.len(), &self.theme.metrics);
                let slot = if self.pins.is_empty() { 1 }
                    else { self.pins.len().min(visible as usize) };
                markhor_render::fill_rounded(&ctx, 12.0, (map_y + 44) as f64, pw2 as f64, (44 + slot as i32 * 34 + self.route_steps.len().min(STEPS_VISIBLE as usize) as i32 * steps_pitch(&m)) as f64, m.card_radius, t.colors.c(&t.colors.background).with_alpha(0.96));
                markhor_appkit::draw_section_header(&ctx, 24.0, (map_y + 52) as f64, (pw2 - 24).max(0) as f64, "Favourite Places", &m, &t);
                if self.pins.is_empty() {
                    markhor_render::draw_text_box(&ctx, 24.0, (map_y + 78) as f64, (pw2 - 24).max(0) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "None yet — ★ Favourite saves the centre.", false);
                }
                let first = self.favs_scroll as usize;
                let last = (first + visible as usize).min(self.pins.len());
                for (vis_i, i) in (first..last).enumerate() {
                    let label = self.pins[i].label.clone();
                    let ry = map_y + 76 + vis_i as i32 * 34;
                    let (label_w, remove_x) = fav_row_geom(pw2);
                    markhor_render::draw_text_box(&ctx, 24.0, ry as f64, label_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &label, false);
                    self.hits.push(16, ry - 2, 220.min(remove_x - 22).max(0), 28, &format!("fav:go:{}", i));
                    markhor_render::draw_text_box(&ctx, (remove_x + 6) as f64, ry as f64, 28.0, &m.font_family, m.font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text_secondary), "×", true);
                    self.hits.push(remove_x, ry - 2, 36, 28, &format!("fav:remove:{}", i));
                }
                // v0.0.90: steps scroll in step units past
                // the 8-step viewport; short lists unchanged.
                let sy = map_y + 84 + slot as i32 * 34;
                let sfirst = self.steps_scroll as usize;
                for (i, step) in self.route_steps.iter().skip(sfirst)
                    .take(STEPS_VISIBLE as usize).enumerate() {
                    markhor_render::draw_text_box(&ctx, 24.0, (sy + i as i32 * steps_pitch(&m)) as f64, (pw2 - 24).max(0) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), step, false);
                }
                self.paint_favs_scrollbar(&ctx, &m, &t);
                self.paint_steps_scrollbar(&ctx, &m, &t);
            }
            // Status strip (on a pill so it stays readable over tiles).
            // v0.0.118: boxed strip (was unbounded; a long
            // search query / place name ran past the edge).
            let status_text = format!("{} · z{} · {} · {}", markhor_appkit::fmt_coord(self.lat, self.lon), self.zoom, markhor_core::count_noun(self.pins.len(), "pin", "pins"), self.status);
            let (stw, _) = markhor_render::text_size(&ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &status_text);
            let status_max = status_strip_max_w(w, m.spacing_lg);
            let status_log = format!("line_w={} max_w={} x=16 w={} chars={}",
                stw.round() as i32, status_max.round() as i32, w,
                status_text.chars().count());
            if !self.status_log.contains(&status_log) {
                println!("MAPS_STATUS {}", status_log);
                self.status_log.push(status_log);
            }
            // 2026-12-17 (Weather spacing sweep): the pill
            // sized its line as points-as-pixels (10) and
            // top-anchored the text, so ink sat ~10 px
            // from the top and ~6 from the bottom. Real
            // pixel line + ink-centred = balanced.
            let pill_h = markhor_appkit::text_line_px(m.small_font_size, m.line_height_factor) + 2 * m.spacing_xs;
            markhor_render::fill_rounded(&ctx, 8.0, (h - 6 - pill_h) as f64, stw.min(status_max) + 16.0, pill_h as f64, m.radius_lg, t.colors.c(&t.colors.background).with_alpha(0.92));
            markhor_render::draw_text_box_vcenter(&ctx, 16.0, (h - 6 - pill_h) as f64, status_max, pill_h as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &status_text, false);
            // Tile attribution (OSM/Esri terms), bottom-right
            // on its own pill; hidden only when it would
            // collide with the status pill at narrow widths.
            let attribution = if self.map_type == "satellite" {
                "Imagery © Esri"
            } else {
                "© OpenStreetMap contributors"
            };
            let (aw, _) = markhor_render::text_size(&ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, attribution);
            let attr_x = w as f64 - 8.0 - (aw + 16.0);
            if attr_x > 8.0 + stw.min(status_max) + 16.0 + m.spacing_sm as f64 {
                markhor_render::fill_rounded(&ctx, attr_x, (h - 6 - pill_h) as f64, aw + 16.0, pill_h as f64, m.radius_lg, t.colors.c(&t.colors.background).with_alpha(0.92));
                markhor_render::draw_text_box_vcenter(&ctx, attr_x + 8.0, (h - 6 - pill_h) as f64, aw, pill_h as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), attribution, false);
            }
            markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        }
    }

    fn do_directions(&mut self) {
        // Honest OSRM routing: centre -> last pin/favourite.
        // v0.0.21: on a worker thread; result via NetResult.
        let Some(dest) = self.pins.last().cloned() else {
            self.status = "Drop a pin or favourite first — Directions routes centre → pin".into();
            self.draw(); return;
        };
        if self.net_busy { return; }
        self.net_busy = true;
        self.status = "Routing via OSRM…".into(); self.draw();
        let (lon, lat) = (self.lon, self.lat);
        let tx = self.net_tx.clone();
        std::thread::spawn(move || {
            let url = format!("https://router.project-osrm.org/route/v1/driving/{},{};{},{}?overview=full&geometries=geojson&steps=true",
                lon, lat, dest.lon, dest.lat);
            let out = std::process::Command::new("curl").args(["-sf", "--max-time", "10", "-A", "Markhor markhor-maps (OSRM directions)", "--"]).arg(&url).output();
            let res = (|| -> Result<(Vec<(f64, f64)>, f64, f64, Vec<String>), String> {
                let o = out.map_err(|e| format!("curl: {}", e))?;
                if !o.status.success() { return Err(format!("OSRM HTTP/curl status {}", o.status)); }
                let v: serde_json::Value = serde_json::from_slice(&o.stdout).map_err(|e| format!("OSRM JSON: {}", e))?;
                parse_osrm_route(&v)
            })();
            let _ = tx.send(NetResult::Route(res));
        });
    }

    fn do_transit(&mut self) {
        // Real transit routing centre -> last pin via Transitous.
        let Some(dest) = self.pins.last().cloned() else {
            self.status = "Drop a pin or favourite first — Transit routes centre → pin".into();
            self.draw(); return;
        };
        if self.net_busy { return; }
        self.net_busy = true;
        self.status = "Routing by transit (Transitous)…".into(); self.draw();
        let (lat, lon) = (self.lat, self.lon);
        let tx = self.net_tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(NetResult::Transit(fetch_transit(lat, lon, dest.lat, dest.lon)));
        });
    }

    fn do_search(&mut self) {
        let q = self.query.trim().to_string();
        if q.is_empty() || self.net_busy {
            return;
        }
        // Cached Nominatim results (offline repeat searches work).
        let cache_file = markhor_core::data_dir().join("maps-search-cache.json");
        let cache = markhor_appkit::load_json(&cache_file);
        if let Some(hit) = cache.get(&q.to_lowercase()).cloned() {
            if let (Some(lat), Some(lon)) = (hit["lat"].as_f64(), hit["lon"].as_f64()) {
                self.lat = lat; self.lon = lon;
                self.tile_surfaces.clear(); self.failed.lock().unwrap().clear();
                self.status = format!("{} (cached)", hit["name"].as_str().unwrap_or("Found"));
                println!("MAPS_SEARCH q={} lat={:.4} lon={:.4} cached=1", q, lat, lon);
                self.save_state(); self.draw(); return;
            }
        }
        self.net_busy = true;
        self.status = format!("Searching for {}…", q);
        self.draw();
        let tx = self.net_tx.clone();
        std::thread::spawn(move || {
            let url = format!("https://nominatim.openstreetmap.org/search?format=json&limit=1&q={}", url_encode(&q));
            let out = std::process::Command::new("curl")
                .args(["-sf", "--max-time", "10", "-A", "Markhor markhor-maps (Nominatim search)", "--"])
                .arg(&url)
                .output();
            let res = (|| -> Result<(f64, f64, String), String> {
                let o = out.map_err(|e| format!("curl: {}", e))?;
                if !o.status.success() { return Err(format!("Nominatim HTTP/curl status {}", o.status)); }
                let v: serde_json::Value = serde_json::from_slice(&o.stdout).map_err(|e| format!("Nominatim JSON: {}", e))?;
                let first = v.as_array().and_then(|a| a.first()).ok_or("no match")?;
                let lat: f64 = first["lat"].as_str().and_then(|s| s.parse().ok()).ok_or("bad lat")?;
                let lon: f64 = first["lon"].as_str().and_then(|s| s.parse().ok()).ok_or("bad lon")?;
                let name = first["display_name"].as_str().unwrap_or("Found").chars().take(80).collect::<String>();
                Ok((lat, lon, name))
            })();
            // Cache live hits for offline repeat searches.
            if let Ok((lat, lon, name)) = &res {
                let cache_file = markhor_core::data_dir().join("maps-search-cache.json");
                let mut cache = markhor_appkit::load_json(&cache_file);
                if let Some(obj) = cache.as_object_mut() {
                    obj.insert(q.to_lowercase(), serde_json::json!({"lat": lat, "lon": lon, "name": name}));
                    markhor_appkit::save_json(&cache_file, &cache);
                }
            }
            let _ = tx.send(NetResult::Search(res));
        });
    }

    /// Apply a finished search/directions result (event loop).
    fn poll_net(&mut self) {
        while let Ok(res) = self.net_rx.try_recv() {
            self.net_busy = false;
            match res {
                NetResult::Route(Ok((pts, dist, dur, steps))) => {
                    self.route = pts;
                    self.route_steps = steps;
                    self.steps_scroll = 0;
                    self.show_favs = true;
                    self.status = format!("Route: {:.1} km, {:.0} min", dist, dur);
                    println!("MAPS_ROUTE points={} km={:.1} min={:.0} steps={}", self.route.len(), dist, dur, self.route_steps.len());
                    println!("MAPS_ROUTE_STEPS total={} max_off={}", self.route_steps.len(), steps_max_off(self.route_steps.len(), &self.theme.metrics));
                    markhor_core::log("markhor-maps", &format!("MAPS_ROUTE points={} km={:.1}", self.route.len(), dist));
                }
                NetResult::Transit(Ok((route, cached))) => {
                    self.route = route.points.clone();
                    self.route_steps = route.steps.clone();
                    self.steps_scroll = 0;
                    self.show_favs = true;
                    self.status = match cached {
                        Some(epoch) => format!("Transit (cached, fetched epoch {}): {:.0} min, {} transfers — live feed unreachable", epoch, route.minutes, route.transfers),
                        None => format!("Transit: {:.0} min, {} transfers", route.minutes, route.transfers),
                    };
                    println!("MAPS_TRANSIT points={} min={:.0} transfers={} cached={} steps={}",
                        route.points.len(), route.minutes, route.transfers, cached.is_some() as u8, route.steps.len());
                    markhor_core::log("markhor-maps", &format!("MAPS_TRANSIT min={:.0} transfers={}", route.minutes, route.transfers));
                }
                NetResult::Transit(Err(e)) if e == "no-coverage" => {
                    self.route_steps = vec!["No transit coverage here — the Transitous feed has no itinerary for this area.".into()];
                    self.steps_scroll = 0;
                    self.show_favs = true;
                    self.status = "No transit coverage for this area (Transitous)".into();
                    println!("MAPS_TRANSIT_NO_COVERAGE");
                    markhor_core::log("markhor-maps", "MAPS_TRANSIT_NO_COVERAGE");
                }
                NetResult::Transit(Err(e)) => {
                    self.status = "Transit unavailable (no connection, and no cached itinerary) — nothing faked".into();
                    println!("MAPS_TRANSIT_FAIL {}", e);
                    markhor_core::log("markhor-maps", &format!("MAPS_TRANSIT_FAIL {}", e));
                }
                NetResult::Route(Err(e)) => {
                    self.status = "Directions unavailable (no connection, or no route) — nothing faked".into();
                    println!("MAPS_ROUTE_FAIL {}", e);
                    markhor_core::log("markhor-maps", &format!("MAPS_ROUTE_FAIL {}", e));
                }
                NetResult::Search(Ok((lat, lon, name))) => {
                    self.lat = lat; self.lon = lon;
                    self.tile_surfaces.clear(); self.failed.lock().unwrap().clear();
                    self.status = name;
                    println!("MAPS_SEARCH lat={:.4} lon={:.4} cached=0", lat, lon);
                    self.save_state();
                }
                NetResult::Search(Err(e)) => {
                    self.status = "Search failed (no connection, or no match)".into();
                    println!("MAPS_SEARCH_FAIL {}", e);
                }
            }
            self.draw();
        }
    }

    fn act(&mut self, action: &str) {
        if action == "about" {
            markhor_core::apps::launch(&["markhor-settings".into(), "--about-app".into(), "markhor-maps".into()]);
            return;
        }
        if let Some(i) = action.strip_prefix("fav:go:").and_then(|s| s.parse::<usize>().ok()) {
            if let Some(pin) = self.pins.get(i).cloned() { self.lat = pin.lat; self.lon = pin.lon; self.tile_surfaces.clear(); self.failed.lock().unwrap().clear(); self.save_state(); }
            self.draw(); return;
        }
        if let Some(i) = action.strip_prefix("fav:remove:").and_then(|s| s.parse::<usize>().ok()) {
            if i < self.pins.len() { self.pins.remove(i); self.save_state(); self.status = "Favourite removed".into(); }
            self.draw(); return;
        }
        match action {
            "field:search" => {
                self.focus_search = true;
            }
            "search:clear" => { self.query.clear(); self.query_c = 0; self.focus_search = true; }
            "pin:at" => {
                let (lat, lon) = (self.menu_lat, self.menu_lon);
                self.pins.push(Pin { lat, lon, label: markhor_appkit::fmt_coord(lat, lon) });
                self.favs_scroll = favs_max_off(self.h, self.pins.len(), self.route_steps.len(), &self.theme.metrics);
                self.status = "Pin dropped".into();
                self.save_state();
                println!("MAPS_PIN_ADD lat={:.4} lon={:.4}", lat, lon);
            }
            "search" => self.do_search(),
            "zoomin" => {
                if self.zoom < 18 {
                    self.zoom += 1;
                    self.tile_surfaces.clear();
                    self.failed.lock().unwrap().clear();
                    self.save_state();
                }
            }
            "zoomout" => {
                if self.zoom > 2 {
                    self.zoom -= 1;
                    self.tile_surfaces.clear();
                    self.failed.lock().unwrap().clear();
                    self.save_state();
                }
            }
            "pin" => {
                let label = markhor_appkit::fmt_coord(self.lat, self.lon);
                self.pins.push(Pin { lat: self.lat, lon: self.lon, label });
                self.favs_scroll = favs_max_off(self.h, self.pins.len(), self.route_steps.len(), &self.theme.metrics);
                self.status = "Pin dropped at the centre".into();
                self.save_state();
            }
            "clearpins" => {
                self.pins.clear();
                self.favs_scroll = 0;
                self.status = "Pins cleared".into();
                self.save_state();
            }
            "fav:add" => {
                let label = if self.query.trim().is_empty() { markhor_appkit::fmt_coord(self.lat, self.lon) } else { self.query.trim().to_string() };
                self.pins.push(Pin { lat: self.lat, lon: self.lon, label: label.clone() });
                self.show_favs = true;
                self.favs_scroll = favs_max_off(self.h, self.pins.len(), self.route_steps.len(), &self.theme.metrics);
                self.status = format!("Favourite saved: {}", label);
                self.save_state();
                println!("MAPS_FAV_ADD label={} lat={:.4} lon={:.4}", label, self.lat, self.lon);
            }
            "fav:list" => { self.show_favs = !self.show_favs; }
            "maptype" => {
                self.map_type = if self.map_type == "satellite" { "standard".into() } else { "satellite".into() };
                self.tile_surfaces.clear(); self.failed.lock().unwrap().clear();
                self.status = format!("Map type: {}", self.map_type);
                self.save_state();
                println!("MAPS_TYPE {}", self.map_type);
            }
            "directions" => { self.do_directions(); return; }
            "transit" => { self.do_transit(); return; }
            "tiles:retry" => {
                self.failed.lock().unwrap().clear();
                self.tile_surfaces.retain(|_, v| v.is_some());
                self.tiles_logged = (usize::MAX, usize::MAX);
                self.status = "Retrying tiles…".into();
                println!("MAPS_TILES_RETRY");
            }
            "mylocation" => {
                // No GPS/GeoClue source is wired on Markhor yet.
                self.status = "Current location unavailable: no location service on this machine".into();
                println!("MAPS_LOCATION unavailable");
            }
            "copy-coords" => {
                let text = markhor_appkit::fmt_coord(self.lat, self.lon);
                self.clip.set_text(&self.conn, &text);
                self.status = "Coordinates copied".into();
            }
            _ => {}
        }
        self.draw();
    }
    /// Map click (window coords) -> geographic coords, the
    /// inverse of the tile/pin projection in draw().
    fn point_to_latlon(&self, x: i32, y: i32) -> (f64, f64) {
        let map_y = 52;
        let map_h = self.h - map_y;
        let cx = lon_to_world_x(self.lon, self.zoom);
        let cy = lat_to_world_y(self.lat, self.zoom);
        let lon = world_x_to_lon(cx + (x as f64 - self.w as f64 / 2.0), self.zoom);
        let lat = world_y_to_lat(cy + (y as f64 - map_y as f64 - map_h as f64 / 2.0), self.zoom);
        (lat, lon)
    }

    // ---- Item I1: map-area context menu ----

    fn open_map_menu(&mut self, x: i32, y: i32, rx: i32, ry: i32) {
        use markhor_appkit::MenuItem;
        let (lat, lon) = self.point_to_latlon(x, y);
        self.menu_lat = lat;
        self.menu_lon = lon;
        let mut items = vec![
            MenuItem::new("Add Pin Here", "ctx:pin-at"),
            MenuItem::new("Save as Favourite", "ctx:fav-at"),
            MenuItem::new("Copy Coordinates", "ctx:copy-coords"),
            MenuItem::new("Directions to Here", "ctx:directions"),
        ];
        if !self.pins.is_empty() {
            items.push(MenuItem::separator());
            items.push(MenuItem::new("Clear Pins", "ctx:clearpins"));
        }
        self.menu.open(&self.conn, rx, ry, items);
        println!("MAPS_MENU lat={:.4} lon={:.4}", lat, lon);
    }

    fn maps_menu_action(&mut self, action: &str) {
        match action {
            "ctx:pin-at" => self.act("pin:at"),
            "ctx:fav-at" => { self.act("pin:at"); self.show_favs = true; }
            "ctx:directions" => { self.act("pin:at"); self.act("directions"); }
            "ctx:copy-coords" => {
                let text = markhor_appkit::fmt_coord(self.menu_lat, self.menu_lon);
                self.clip.set_text(&self.conn, &text);
                println!("MAPS_COPY kind=coords value={}", text);
                self.status = "Coordinates copied".into();
            }
            "ctx:clearpins" => self.act("clearpins"),
            _ => {}
        }
        self.draw();
    }
}


/// 2026-12-20 audit S13-204: at 520x380 (and 640x420) with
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
    markhor_appkit::scaled_window_min(f, (680, 1060), (500, 640))
}

fn window_size() -> markhor_appkit::WindowSize {
    let (mw, mh) = window_min();
    markhor_appkit::WindowSize::new(mw, mh)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 2 && args[1] == "--selftest" {
        // Cache-cap proof on a scratch dir (no network, no GUI).
        let dir = std::env::temp_dir().join("nxmaps-selftest");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(dir.join("12/0"));
        for i in 0..10 {
            std::fs::write(dir.join("12/0").join(format!("{}.png", i)), vec![7u8; 100_000]).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let (before, after) = enforce_cap(&dir, 450_000);
        let _ = std::fs::remove_dir_all(&dir);
        if before >= 1_000_000 && after <= 450_000 {
            println!("MAPS_CAP_OK before={} after={} cap=450000", before, after);
        } else {
            println!("MAPS_CAP_FAIL before={} after={}", before, after);
        }
        return;
    }
    if args.len() == 6 && args[1] == "--transit" {
        let vals: Vec<f64> = args[2..6].iter().map(|a| a.parse().unwrap_or(f64::NAN)).collect();
        if vals.iter().any(|v| !v.is_finite()) {
            println!("MAPS_TRANSIT_FAIL bad coordinates");
            std::process::exit(1);
        }
        match fetch_transit(vals[0], vals[1], vals[2], vals[3]) {
            Ok((route, cached)) => {
                for step in &route.steps {
                    println!("MAPS_TRANSIT_STEP {}", step);
                }
                println!("MAPS_TRANSIT_OK points={} min={:.0} transfers={} cached={}",
                    route.points.len(), route.minutes, route.transfers, cached.is_some() as u8);
            }
            Err(e) if e == "no-coverage" => {
                println!("MAPS_TRANSIT_NO_COVERAGE");
            }
            Err(e) => {
                println!("MAPS_TRANSIT_FAIL {}", e);
                std::process::exit(1);
            }
        }
        return;
    }
    let (conn, win, w, h) = markhor_appkit::open_window_sized("markhor-maps", "Maps", "MARKHOR_MAPS_GEOMETRY", (120, 70, 940, 620), window_size());
    let theme = LiveTheme::new();
    let state = markhor_appkit::load_json(&markhor_core::data_dir().join("maps.json"));
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let pins = state
        .get("pins")
        .and_then(|p| p.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    Some(Pin {
                        lat: p.get("lat")?.as_f64()?,
                        lon: p.get("lon")?.as_f64()?,
                        label: p.get("label").and_then(|l| l.as_str()).unwrap_or("").to_string(),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    let (net_tx, net_rx) = std::sync::mpsc::channel::<NetResult>();
    let mut app = Maps {
        conn,
        win,
        w,
        h,
        theme,
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        // Clamped (round-6): zoom feeds `1 << zoom` —
        // a hand-edited 100 panicked debug / wrapped
        // release tile math; inf lat/lon made NaN tiles.
        lat: state.get("lat").and_then(|v| v.as_f64())
            .filter(|v| v.is_finite()).unwrap_or(31.55)
            .clamp(-85.0, 85.0),
        lon: state.get("lon").and_then(|v| v.as_f64())
            .filter(|v| v.is_finite()).unwrap_or(74.34)
            .clamp(-180.0, 180.0),
        zoom: state.get("zoom").and_then(|v| v.as_i64())
            .unwrap_or(12).clamp(2, 18) as i32,
        pins,
        query: String::new(),
        query_c: 0,
        focus_search: false,
        status: String::new(),
        drag: None,
        inflight: Arc::new(Mutex::new(HashSet::new())),
        failed: Arc::new(Mutex::new(HashSet::new())),
        dirty: Arc::new(AtomicBool::new(false)),
        tile_surfaces: std::collections::HashMap::new(),
        menu,
        clip,
        menu_lat: 0.0,
        menu_lon: 0.0,
        map_type: state.get("map_type").and_then(|v| v.as_str()).unwrap_or("standard").to_string(),
        route: Vec::new(),
        route_steps: Vec::new(),
        show_favs: false,
        favs_scroll: 0,
        favs_sb_drag: None,
        last_favs_scroll: std::time::Instant::now(),
        steps_scroll: 0,
        steps_sb_drag: None,
        last_steps_scroll: std::time::Instant::now(),
        veil_shown: false,
        veil_tick: std::time::Instant::now(),
        net_rx,
        net_tx,
        net_busy: false,
        tiles_logged: (usize::MAX, usize::MAX),
        scene: markhor_render::scene::Scene::new(),
        hits_painted: false,
        tiles_frame: (0, 0, 0, 0),
        spinner_phase: 0.0,
        status_log: Vec::new(),
        geom_log: Vec::new(),
    };
    app.draw();
        // Item N5: publish the global-menu tree to the panel.
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![("Search".into(), "search".into()), ("Save Favourite".into(), "fav:add".into()), ("Directions".into(), "directions".into()), ("Transit Directions".into(), "transit".into())]),
        ("Edit".into(), vec![("Copy Coordinates".into(), "copy-coords".into()), ("Clear Pins".into(), "clearpins".into())]),
        ("View".into(), vec![("Zoom In".into(), "zoomin".into()), ("Zoom Out".into(), "zoomout".into()), ("Toggle Map Type".into(), "maptype".into()), ("Favourite Places".into(), "fav:list".into())]),
        ("Help".into(), vec![("About Maps".into(), "about".into())]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
println!("MAPS_READY");
    markhor_core::log("markhor-maps", "MAPS_READY");
    loop {
        if app.theme.poll() {
            { let (mw, mh) = window_min();
              markhor_appkit::set_size_hints(&app.conn, app.win, window_size());
              if app.w < mw || app.h < mh { let _ = app.conn.configure_window(app.win, &x11rb::protocol::xproto::ConfigureWindowAux::new().width(app.w.max(mw) as u32).height(app.h.max(mh) as u32)); } }
            app.draw();
        }
        // Veil spinner animation while tiles are in flight
        // (static under Reduce Motion; draw() picks the phase).
        if app.veil_shown
            && !app.theme.metrics.reduce_motion
            && !app.inflight.lock().unwrap().is_empty()
            && app.veil_tick.elapsed().as_millis() >= 120
        {
            app.veil_tick = std::time::Instant::now();
            app.draw();
        }
        app.poll_net();
        if app.dirty.swap(false, Ordering::SeqCst) {
            // A fetch finished: drop placeholders so cached tiles load.
            app.tile_surfaces.retain(|_, v| v.is_some());
            app.draw();
        }
        let Some(event) = markhor_appkit::poll_event(&app.conn) else { continue };
        app.clip.handle_event(&app.conn, &event);
        if app.menu.is_open() {
            match app.menu.handle_event(&app.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    app.maps_menu_action(&a);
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
                app.tracker.focused = None;
                if e.detail == 3 {
                    let (mx, my) = (e.event_x as i32, e.event_y as i32);
                    if my > 52 {
                        app.open_map_menu(mx, my, e.root_x as i32, e.root_y as i32);
                    }
                } else if e.detail == 4 || e.detail == 5 {
                    // v0.0.89: wheel over the Favourite
                    // Places row viewport scrolls pins
                    // (3 rows/notch via scroll_factor,
                    // clamped at both ends); wheel anywhere
                    // else still zooms the map.
                    let (mx, my) = (e.event_x as i32, e.event_y as i32);
                    let visible = favs_visible_rows(app.h, app.route_steps.len(), &app.theme.metrics);
                    let track_h = (visible - 1) * favs_pitch(&app.theme.metrics) + favs_row_h(&app.theme.metrics);
                    let steps_y = steps_top(app.h, app.pins.len(), app.route_steps.len(), &app.theme.metrics);
                    if app.show_favs
                        && steps_max_off(app.route_steps.len(), &app.theme.metrics) > 0
                        && mx >= FAVS_PANEL_X
                        && mx < FAVS_PANEL_X + favs_panel_w(app.w, app.route_steps.len())
                        && my >= steps_y && my < steps_y + STEPS_VISIBLE * steps_pitch(&app.theme.metrics) {
                        // v0.0.90: wheel over the steps area
                        // scrolls steps, not pins or zoom.
                        let max_off = steps_max_off(app.route_steps.len(), &app.theme.metrics);
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * app.theme.metrics.scroll_factor()) as i32;
                        app.steps_scroll = (app.steps_scroll + delta).clamp(0, max_off);
                        app.last_steps_scroll = std::time::Instant::now();
                        println!("MAPS_STEPS_SCROLL offset={} max={}", app.steps_scroll, max_off);
                        app.draw();
                    } else if app.show_favs
                        && mx >= FAVS_PANEL_X
                        && mx < FAVS_PANEL_X + favs_panel_w(app.w, app.route_steps.len())
                        && my >= FAVS_ROW_TOP && my < FAVS_ROW_TOP + track_h {
                        let max_off = favs_max_off(
                            app.h, app.pins.len(), app.route_steps.len(), &app.theme.metrics);
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * app.theme.metrics.scroll_factor()) as i32;
                        app.favs_scroll = (app.favs_scroll + delta).clamp(0, max_off);
                        app.last_favs_scroll = std::time::Instant::now();
                        println!("MAPS_FAVS_SCROLL offset={} max={}", app.favs_scroll, max_off);
                        app.draw();
                    } else {
                        // Wheel = zoom.
                        app.act(if e.detail == 4 { "zoomin" } else { "zoomout" });
                    }
                } else if e.detail == 1
                    && (app.steps_scrollbar_press(e.event_x as i32, e.event_y as i32)
                        || app.favs_scrollbar_press(e.event_x as i32, e.event_y as i32)) {
                    // v0.0.89/90: panel gutters before row hits.
                } else if e.detail == 1 {
                    let (mx, my) = (e.event_x as i32, e.event_y as i32);
                    if my > 52 {
                        if let Some(action) = app.hits.at(mx, my) {
                            if action != "maparea" { app.act(&action); }
                            else { app.drag = Some((mx, my, lon_to_world_x(app.lon, app.zoom), lat_to_world_y(app.lat, app.zoom))); }
                        }
                    } else if let Some(action) = app.hits.at(mx, my) {
                        if action != "maparea" {
                            app.act(&action);
                        }
                    }
                }
            }
            Event::MotionNotify(e) => {
                // v0.0.89: Favourite Places thumb drag, live 1:1.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.favs_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_favs_scroll = std::time::Instant::now();
                    if next != app.favs_scroll {
                        app.favs_scroll = next;
                        println!("MAPS_FAVS_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                // v0.0.90: route-steps thumb drag, live 1:1.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.steps_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_steps_scroll = std::time::Instant::now();
                    if next != app.steps_scroll {
                        app.steps_scroll = next;
                        println!("MAPS_STEPS_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                app.tracker.pointer = Some((e.event_x as i32, e.event_y as i32));
                app.tracker.busy = app.net_busy || !app.inflight.lock().map(|g| g.is_empty()).unwrap_or(true);
                app.tracker.apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                if let Some((sx, sy, wx, wy)) = app.drag {
                    let dx = (e.event_x as i32 - sx) as f64;
                    let dy = (e.event_y as i32 - sy) as f64;
                    app.lon = world_x_to_lon(wx - dx, app.zoom);
                    app.lat = world_y_to_lat(wy - dy, app.zoom);
                    app.draw();
                }
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 && app.steps_sb_drag.is_some() {
                    let (_, _, _, _, max_off) = app.steps_sb_drag.take().unwrap();
                    app.last_steps_scroll = std::time::Instant::now();
                    println!("MAPS_STEPS_SB_DRAG_END offset={} max={}", app.steps_scroll, max_off);
                    app.draw();
                } else if e.detail == 1 && app.favs_sb_drag.is_some() {
                    // v0.0.89: release ends the drag wherever
                    // the pointer is.
                    let (_, _, _, _, max_off) = app.favs_sb_drag.take().unwrap();
                    app.last_favs_scroll = std::time::Instant::now();
                    println!("MAPS_FAVS_SB_DRAG_END offset={} max={}", app.favs_scroll, max_off);
                    app.draw();
                } else if e.detail == 1 && app.drag.take().is_some() {
                    app.save_state();
                    app.draw();
                }
            }
            Event::KeyPress(e) => {
                if let Some(fk) = app.tracker.focus_key(&app.hits, e.detail, u16::from(e.state)) {
                    match fk {
                        markhor_appkit::FocusKey::Moved(a, kind) => {
                            println!("FOCUS app=maps action={}", a);
                            if kind == markhor_appkit::HitKind::TextField { app.act(&a); } else { app.focus_search = false; app.draw(); }
                        }
                        markhor_appkit::FocusKey::Activate(a) => {
                            println!("CONTROL_ACTIVATE app=maps action={}", a);
                            app.act(&a);
                        }
                    }
                } else if u16::from(e.state) & (64 | 4) != 0 {
                    match markhor_appkit::decode_key(e.detail, 0) {
                        Some(markhor_appkit::Key::Char('c')) => app.act("copy-coords"),
                        Some(markhor_appkit::Key::Char('f')) => { app.focus_search = true; app.draw(); }
                        Some(markhor_appkit::Key::Char('d')) => app.act("fav:add"),
                        _ => {}
                    }
                } else if !app.focus_search {
                    // Zoom/pan keyboard (macOS Maps arrows/+/-).
                    let step = 120.0 / (1 << app.zoom) as f64 * 10.0;
                    match markhor_appkit::decode_key(e.detail, u16::from(e.state)) {
                        Some(markhor_appkit::Key::Left) => { app.lon -= step; app.save_state(); app.draw(); }
                        Some(markhor_appkit::Key::Right) => { app.lon += step; app.save_state(); app.draw(); }
                        Some(markhor_appkit::Key::Up) => { app.lat += step * 0.7; app.save_state(); app.draw(); }
                        Some(markhor_appkit::Key::Down) => { app.lat -= step * 0.7; app.save_state(); app.draw(); }
                        Some(markhor_appkit::Key::Char('+')) | Some(markhor_appkit::Key::Char('=')) => app.act("zoomin"),
                        Some(markhor_appkit::Key::Char('-')) => app.act("zoomout"),
                        _ => {}
                    }
                } else if app.focus_search {
                    let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state)) else { continue };
                    if key == markhor_appkit::Key::Enter {
                        app.do_search();
                    } else if markhor_appkit::edit_line(&mut app.query, &mut app.query_c, &key) {
                        app.draw();
                    }
                }
            }
            _ => {}
        }
        let _ = app.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tile_curl_args_output_before_double_dash() {
        // Regression (2027-01-02): `-o` after `--` is a URL,
        // so curl dumped PNG bytes to stdout and every tile
        // failed. -o must precede --, URL must be last.
        let args = tile_curl_args("standard", 12, 2910, 1735, std::path::Path::new("/tmp/t.png.part"));
        let o = args.iter().position(|a| a == "-o").unwrap();
        let dd = args.iter().position(|a| a == "--").unwrap();
        assert!(o < dd, "args={args:?}");
        assert_eq!(args[o + 1], "/tmp/t.png.part");
        assert_eq!(args.last().unwrap(), "https://tile.openstreetmap.org/12/2910/1735.png");
        assert!(args.iter().any(|a| a.contains("markhor-maps")));
        let sat = tile_curl_args("satellite", 12, 2910, 1735, std::path::Path::new("/tmp/t.png.part"));
        assert!(sat.last().unwrap().ends_with("/tile/12/1735/2910"), "sat={sat:?}");
        assert!(valid_tile_bytes(&[&[0x89, b'P', b'N', b'G'][..], &[0u8; 200][..]].concat()));
        assert!(!valid_tile_bytes(b"<html>403 Forbidden</html>"));
        assert!(!valid_tile_bytes(&[0x89, b'P', b'N', b'G']));
    }

    #[test]
    fn mercator_poles_and_iso_unicode_safe() {
        assert!(lat_to_world_y(90.0, 10).is_finite());
        assert!(lat_to_world_y(f64::NAN, 10).is_finite());
        assert!(lon_to_world_x(9999.0, 10).is_finite());
        assert_eq!(iso_hhmm("2026-12-11T17:21:00Z"), "17:21Z");
        assert_eq!(iso_hhmm("éééééééééééé"), "éééééééééééé");
        assert!(decode_polyline("\u{1}\u{2}", 7).is_empty());
    }

    #[test]
    fn polyline_decode_known() {
        // Canonical Google example, precision 5.
        let pts = decode_polyline("_p~iF~ps|U_ulLnnqC_mqNvxq`@", 5);
        assert_eq!(pts.len(), 3);
        assert!((pts[0].0 - 38.5).abs() < 1e-4 && (pts[0].1 + 120.2).abs() < 1e-4);
        assert!((pts[1].0 - 40.7).abs() < 1e-4 && (pts[1].1 + 120.95).abs() < 1e-4);
        assert!((pts[2].0 - 43.252).abs() < 1e-4 && (pts[2].1 + 126.453).abs() < 1e-4);
        assert!(decode_polyline("", 7).is_empty());
    }

    #[test]
    fn transitous_parse_itinerary() {
        let v: serde_json::Value = serde_json::json!({
            "itineraries": [{
                "duration": 780, "transfers": 0,
                "legs": [
                    {"mode": "WALK", "duration": 120,
                     "from": {"name": "START", "lat": 52.525, "lon": 13.369},
                     "to": {"name": "S+U Berlin Hauptbahnhof"}},
                    {"mode": "METRO", "duration": 240, "routeShortName": "S5",
                     "from": {"name": "S+U Berlin Hauptbahnhof", "departure": "2026-12-11T17:21:00Z", "lat": 52.5251, "lon": 13.3694},
                     "to": {"name": "S Hackescher Markt (Berlin)"},
                     "legGeometry": {"points": "_p~iF~ps|U", "precision": 5}},
                    {"mode": "WALK", "duration": 420,
                     "from": {"name": "S Hackescher Markt (Berlin)"},
                     "to": {"name": "END"}}
                ]
            }]
        });
        let r = parse_transitous(&v).unwrap();
        assert_eq!(r.minutes, 13.0);
        assert_eq!(r.transfers, 0);
        assert!(r.steps[0].contains("13 min by transit"), "{}", r.steps[0]);
        assert!(r.steps[1].contains("Walk to S+U Berlin Hauptbahnhof"), "{}", r.steps[1]);
        assert!(r.steps[2].contains("S5 17:21Z"), "{}", r.steps[2]);
        assert!(r.steps[3].contains("Walk to destination"), "{}", r.steps[3]);
        assert!(!r.points.is_empty());
    }

    #[test]
    fn favs_scrollbar_geometry_and_drag_math() {
        // Visible rows: panel bottom capped at h-36.
        assert_eq!(favs_visible_rows(640, 0, &markhor_theme::Metrics::default()), 14);
        assert_eq!(favs_visible_rows(700, 0, &markhor_theme::Metrics::default()), 16);
        assert_eq!(favs_visible_rows(640, 8, &markhor_theme::Metrics::default()), 8);
        assert_eq!(favs_visible_rows(640, 20, &markhor_theme::Metrics::default()), 8);
        assert_eq!(favs_visible_rows(200, 0, &markhor_theme::Metrics::default()), 1);
        // No overflow, no thumb.
        assert!(favs_scrollbar(980, 640, 14, 0, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(favs_scrollbar(980, 700, 16, 0, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(favs_scrollbar(980, 640, 0, 0, 0, &markhor_theme::Metrics::default()).is_none());
        // 20 pins at the default 980x640: 14 visible
        // (sidebar pitch 32), max offset 6, track x=302
        // y=126 h=444, thumb h=310.
        let sb = favs_scrollbar(980, 640, 20, 0, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (302, 126, 444));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (126, 310, 6, 14));
        // End offset: thumb bottom flush with the track.
        let end = favs_scrollbar(980, 640, 20, 0, 6, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 126 + 444);
        // Dragging the thumb centre (281) down 67 px lands
        // on offset 3, grab offset preserved.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            281 + 67, 155, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 3);
        // Route steps widen the panel; the track follows.
        let wide = favs_scrollbar(980, 640, 20, 3, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(wide.track_x, 412);
        assert_eq!(favs_max_off(640, 20, 0, &markhor_theme::Metrics::default()), 6);
        assert_eq!(favs_max_off(640, 5, 0, &markhor_theme::Metrics::default()), 0);
    }

    #[test]
    fn steps_scrollbar_geometry_and_drag_math() {
        // Short lists fit: no thumb, no offset.
        assert_eq!(steps_max_off(0, &markhor_theme::Metrics::default()), 0);
        assert_eq!(steps_max_off(8, &markhor_theme::Metrics::default()), 0);
        assert!(steps_scrollbar(980, 640, 20, 8, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(steps_scrollbar(980, 640, 0, 3, 0, &markhor_theme::Metrics::default()).is_none());
        // 14 steps, 20 pins at 980x640: 8 pin rows visible,
        // steps top y=392, track x=412 h=192, thumb h=109,
        // max offset 6, page 8; clear of the favs track
        // and the status pill (612).
        let sb = steps_scrollbar(980, 640, 20, 14, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (412, 392, 192));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (392, 109, 6, 8));
        let favs = favs_scrollbar(980, 640, 20, 14, 0, &markhor_theme::Metrics::default()).unwrap();
        assert!(favs.track_y + favs.track_h < sb.track_y);
        assert!(sb.track_y + sb.track_h < 640 - 28);
        // End offset: thumb bottom flush with the track, and
        // an out-of-range offset clamps to the same geometry.
        let end = steps_scrollbar(980, 640, 20, 14, 6, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 392 + 192);
        assert_eq!(steps_scrollbar(980, 640, 20, 14, 99, &markhor_theme::Metrics::default()).unwrap().thumb_y, end.thumb_y);
        // Dragging the thumb centre (446) down 41 px lands on
        // offset 3, grab offset preserved; extremes clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            446 + 41, 54, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 3);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            9999, 50, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 6);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            -9999, 50, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 0);
        // Few pins: steps sit directly under the pin slot.
        assert_eq!(steps_top(640, 3, 14, &markhor_theme::Metrics::default()), 136 + 3 * 32);
        assert_eq!(steps_top(640, 0, 14, &markhor_theme::Metrics::default()), 136 + 32);
        // Taller window: more pin rows, steps move down but
        // stay clear of the status pill.
        let tall = steps_scrollbar(980, 760, 20, 14, 6, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(tall.track_y, 136 + 12 * 32);
        assert!(tall.track_y + tall.track_h <= 760 - 36);
    }

    #[test]
    fn osrm_parse_retains_every_step() {
        // v0.0.93: summary + all 20 manoeuvres across two
        // legs survive the parse (the old .take(5) on leg 0
        // discarded everything past the 5th), with modifier
        // and distance kept, so the scrolling steps viewport
        // can reach the final manoeuvre.
        let mk = |i: usize| serde_json::json!({
            "maneuver": {"type": if i == 0 { "depart" } else if i == 19 { "arrive" } else { "turn" },
                         "modifier": if i % 2 == 0 { "left" } else { "right" }},
            "name": format!("Road{:02}", i),
            "distance": if i == 19 { 0.0 } else if i == 3 { 2400.0 } else { 400.0 },
        });
        let v = serde_json::json!({
            "code": "Ok",
            "routes": [{
                "distance": 42300.0, "duration": 3600.0,
                "geometry": {"coordinates": [[74.34, 31.55], [74.36, 31.57]]},
                "legs": [
                    {"steps": (0..12).map(mk).collect::<Vec<_>>()},
                    {"steps": (12..20).map(mk).collect::<Vec<_>>()},
                ],
            }],
        });
        let (pts, dist, dur, steps) = parse_osrm_route(&v).unwrap();
        assert_eq!(pts.len(), 2);
        assert!((dist - 42.3).abs() < 1e-9 && (dur - 60.0).abs() < 1e-9);
        assert_eq!(steps.len(), 21, "{steps:?}");
        assert!(steps[0].contains("42.3 km · 60 min by car (OSRM)"), "{}", steps[0]);
        assert_eq!(steps[1], "depart left Road00 · 400 m");
        assert_eq!(steps[4], "turn right Road03 · 2.4 km");
        // Past the old cap and into the second leg.
        assert_eq!(steps[13], "turn left Road12 · 400 m");
        assert_eq!(steps[20], "arrive right Road19");
        // The retained list overflows the 8-step viewport and
        // the end offset shows the final manoeuvre in full.
        assert_eq!(steps_max_off(steps.len(), &markhor_theme::Metrics::default()), 13);
        assert!(steps_scrollbar(980, 640, 20, steps.len(), 13, &markhor_theme::Metrics::default()).is_some());
        // Error shapes stay honest.
        assert!(parse_osrm_route(&serde_json::json!({"code": "NoRoute"})).is_err());
        assert!(parse_osrm_route(&serde_json::json!({"code": "Ok", "routes": []})).is_err());
    }

    #[test]
    fn status_strip_bound_geometry() {
        // Default 980-wide window, spacing_lg=16: text
        // ellipsises into 940, pill capped at 956 from
        // x=8, ending at 964, 16 before the edge.
        assert_eq!(status_strip_max_w(980, 16), 940.0);
        assert_eq!(8.0 + status_strip_max_w(980, 16) + 16.0, 964.0);
        // Degenerate widths clamp at zero, never
        // negative.
        assert_eq!(status_strip_max_w(40, 16), 0.0);
        assert_eq!(status_strip_max_w(20, 16), 0.0);
    }

    #[test]
    fn maps_bounded_geometry() {
        let m = markhor_theme::Metrics::default();
        // Exact default 980 geometry (measured
        // Drop/Clear widths at default text):
        // field 12/300, Search 320/84, right
        // group anchored at 968.
        let tb = toolbar_geom(980, 72, 82, &m);
        assert_eq!(tb.xs, vec![12, 320, 710, 758, 806, 886]);
        assert_eq!(tb.ws, vec![300, 84, 40, 40, 72, 82]);
        assert_eq!(tb.right(), 968);
        let (ac, pill) = actions_geom(980, &m);
        assert_eq!(ac.xs, vec![12, 140, 258, 396, 524, 672]);
        assert_eq!(ac.ws, vec![120, 110, 130, 120, 140, 120]);
        assert_eq!((ac.right(), pill), (792, 792));
        assert_eq!(favs_panel_w(980, 0), 300);
        assert_eq!(favs_panel_w(980, 3), 410);
        assert_eq!(fav_row_geom(300), (210, 262));
        assert_eq!(fav_row_geom(410), (210, 262));
        assert_eq!(veil_card_w(980, &m), 440.0);
        // Narrow 480, large-text measured widths:
        // both rows shrink inside 12..468, no
        // overlap, pill inside the window.
        let tb = toolbar_geom(480, 98, 114, &m);
        assert_eq!(tb.xs, vec![12, 157, 216, 272, 328, 397]);
        assert_eq!(tb.ws, vec![137, 51, 48, 48, 61, 71]);
        assert_eq!(tb.right(), 468);
        let (ac, pill) = actions_geom(480, &m);
        assert_eq!(ac.xs, vec![12, 88, 157, 239, 314, 401]);
        assert_eq!(ac.ws, vec![68, 61, 74, 67, 79, 67]);
        assert_eq!((ac.right(), pill), (468, 464));
        assert_eq!(favs_panel_w(480, 0), 300);
        assert_eq!(favs_panel_w(480, 3), 410);
        assert_eq!(veil_card_w(480, &m), 432.0);
        assert_eq!(veil_card_h(false, &m), 196.0);
        assert_eq!(veil_card_h(true, &m), 228.0);
        // font_size 17 derives caption 15: the
        // card grows so the caption clears the
        // spinner row; Retry variant unchanged.
        let mut big = m.clone();
        big.caption_font_size = 15.0;
        assert_eq!(veil_card_h(false, &big), 202.0);
        assert_eq!(veil_card_h(true, &big), 228.0);
        // Below the panel natural width the panel,
        // label and remove hit stay inside.
        assert_eq!(favs_panel_w(400, 3), 376);
        assert_eq!(favs_panel_w(300, 0), 276);
        let (label_w, remove_x) = fav_row_geom(276);
        assert_eq!((label_w, remove_x), (210, 250));
        assert!(remove_x + 36 <= 12 + 276);
        // Veil card / loading pill caps.
        assert_eq!(veil_card_w(300, &m), 252.0);
        assert_eq!(loading_pill_w(980, 120.0), 172.0);
        assert_eq!(loading_pill_w(200, 400.0), 168.0);
        // Invariant sweep: every control inside
        // the window, no overlaps, widths >= 0,
        // at default and large-text measured
        // widths.
        for w in (240..=1280).step_by(40) {
            for (drop_w, clear_w) in [(72, 82), (98, 114)] {
                let tb = toolbar_geom(w, drop_w, clear_w, &m);
                let (ac, pill) = actions_geom(w, &m);
                for row in [&tb, &ac] {
                    for i in 0..row.xs.len() {
                        assert!(row.xs[i] >= 0 && row.ws[i] >= 0, "w={w} {row:?}");
                        assert!(row.xs[i] + row.ws[i] <= w, "w={w} {row:?}");
                        if i > 0 {
                            assert!(row.xs[i] >= row.xs[i - 1] + row.ws[i - 1],
                                "w={w} {row:?}");
                        }
                    }
                }
                assert!(8 + pill <= w, "w={w} pill={pill}");
                assert!(12 + favs_panel_w(w, 3) <= w, "w={w}");
                assert!(veil_card_w(w, &m) <= w as f64, "w={w}");
            }
        }
        // Degenerate widths clamp, never negative.
        for w in [0, 20, 60] {
            let tb = toolbar_geom(w, 72, 82, &m);
            assert!(tb.ws.iter().all(|&x| x >= 0));
            assert!(actions_geom(w, &m).1 >= 0);
            assert!(favs_panel_w(w, 3) >= 0);
            assert!(veil_card_w(w, &m) >= 0.0);
        }
    }

    #[test]
    fn transitous_no_coverage() {
        let v: serde_json::Value = serde_json::json!({"itineraries": [], "direct": []});
        assert_eq!(parse_transitous(&v).unwrap_err(), "no-coverage");
        assert_eq!(iso_hhmm("2026-12-11T17:21:00Z"), "17:21Z");
        assert_eq!(transit_cache_key(52.525, 13.369, 52.52, 13.405), "52.5250,13.3690->52.5200,13.4050");
    }
}

#[cfg(test)]
mod tile_notice_tests {
    #[test]
    fn settled_partial_failure_is_never_silent() {
        // The audit shot: 3 of 12, rest failed, nothing loading.
        let (label, retry) = super::tile_notice(3, 12, 0, 9).unwrap();
        assert!(label.contains("9 of 12"), "{label}");
        assert!(retry);
        assert_eq!(super::tile_notice(3, 12, 9, 0).unwrap().1, false);
        assert!(super::tile_notice(3, 12, 5, 4).unwrap().0.contains("couldn't load"));
        assert_eq!(super::tile_notice(12, 12, 0, 0), None);
        assert_eq!(super::tile_notice(0, 12, 0, 12), None); // full veil
    }
}
