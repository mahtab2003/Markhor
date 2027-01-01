// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-photos — Photos for Markhor (v0.0.8 ecosystem).
//!
//! Browses the real picture library: ~/Pictures plus folders the
//! user adds (persisted in ~/.config/markhor/photos.toml). PNGs load
//! in-process; other formats are converted once into the thumbnail
//! cache at ~/.cache/markhor/thumbs via ImageMagick when present
//! (the file's glyph is the honest fallback when it is not). The
//! grid scrolls with the shared scroll tokens; clicking a photo
//! opens the viewer (arrow keys step, "Open in Preview" hands off
//! to markhor-preview). The viewer's Edit panel applies edits (rotate /
//! centre-crop presets / free-form draggable crop / brightness /
//! contrast sliders / grayscale) in place via markhor-appkit's
//! format-preserving image_edit helper (free crop uses the same
//! ImageMagick `convert` pattern locally, since appkit has no
//! exact-rect crop); the first edit backs the original up under
//! ~/.local/share/markhor/photos-originals so Revert can restore it.
//! Every applied edit is recorded in a per-photo history
//! (~/.local/share/markhor/photos-history.json, keyed by file
//! identity — device+inode, with a SHA-256 content alias, so
//! history survives rename/move/copy; v0.0.32) with a
//! pre-apply snapshot under photos-originals/history
//! (last 10 per photo), so Undo restores the previous state
//! byte-for-byte. Brightness/contrast/grayscale preview LIVE
//! on the displayed image (v0.0.27, preview-scale: the cached
//! <=1600px surface, transformed with ImageMagick's own
//! -brightness-contrast maths so the preview matches Apply);
//! nothing is written until Apply, and closing the panel or
//! resetting reverts the display. Rotate/crop preview live
//! too (v0.0.30): the transformed image itself is shown
//! (free crop then rotate / rotate then preset centre-crop,
//! exactly Apply's order), with the crop handles on the
//! preview's edges; drags are inverse-mapped to the original
//! frame so expanding a crop past the preview still works.

use std::path::{Path, PathBuf};
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

use markhor_appkit::{decode_key, edit_line, Hits, Key};
use markhor_theme::LiveTheme;

const EXTS: &[&str] = &["png", "jpg", "jpeg", "gif", "bmp", "webp",
    // 2026-12-20 audit S13-172: camera RAW files were
    // silently invisible (302 files seeded, 301 shown, no
    // hint). They are listed now, labelled RAW, decoded
    // when ImageMagick has a delegate and honestly
    // "not supported" when it does not.
    "cr2", "cr3", "nef", "arw", "dng", "orf", "rw2", "raf", "pef", "srw"];
const RAW_EXTS: &[&str] = &["cr2", "cr3", "nef", "arw", "dng", "orf", "rw2", "raf", "pef", "srw"];

fn is_raw(p: &std::path::Path) -> bool {
    p.extension().map(|e| RAW_EXTS.contains(&e.to_string_lossy().to_lowercase().as_str()))
        .unwrap_or(false)
}

/// On-disk grid-thumbnail cache (path + mtime + size keyed,
/// like appkit's). 2026-12-20 audit S13-171: PNG/JPEG
/// thumbnails decoded the FULL image in-process on the UI
/// thread, synchronously, inside draw -- a cold scroll
/// queued wheel events for seconds. Thumbnails are now
/// made by ONE background worker into this cache; draw
/// only ever loads a ready 256 px PNG or paints a
/// placeholder, and scrolling never waits for a decode.
fn thumb_cache_path(path: &std::path::Path) -> PathBuf {
    let mut h: u64 = 1469598103934665603;
    for b in path.to_string_lossy().bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    let meta = std::fs::metadata(path).ok();
    let mtime = meta.as_ref().and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_nanos()).unwrap_or(0);
    let size = meta.map(|m| m.len()).unwrap_or(0);
    markhor_core::home_dir().join(".cache/markhor/photo-thumbs")
        .join(format!("{:x}-{}-{}.png", h, mtime, size))
}

fn spawn_thumb_worker() -> (std::sync::mpsc::Sender<PathBuf>,
                            std::sync::mpsc::Receiver<(PathBuf, bool)>) {
    let (tx, rx) = std::sync::mpsc::channel::<PathBuf>();
    let (done_tx, done_rx) = std::sync::mpsc::channel::<(PathBuf, bool)>();
    std::thread::spawn(move || {
        while let Ok(path) = rx.recv() {
            let cache = thumb_cache_path(&path);
            let ok = if cache.exists() {
                true
            } else {
                if let Some(dir) = cache.parent() { let _ = std::fs::create_dir_all(dir); }
                match markhor_appkit::load_image_cached(&path, 256) {
                    Some(surf) => {
                        let tmp = cache.with_extension(format!("tmp{}", std::process::id()));
                        let wrote = std::fs::File::create(&tmp)
                            .map(|mut f| surf.write_to_png(&mut f).is_ok()).unwrap_or(false);
                        let renamed = wrote && std::fs::rename(&tmp, &cache).is_ok();
                        if renamed {
                            // R40: photo-thumbs bounded (128 MiB).
                            if let Some(dir) = cache.parent() {
                                markhor_core::prune_cache_dir_throttled(
                                    dir, 128 * 1024 * 1024, 32);
                            }
                        }
                        renamed
                    }
                    None => false,
                }
            };
            if done_tx.send((path, ok)).is_err() { break; }
        }
    });
    (tx, done_rx)
}

fn config_path() -> PathBuf {
    markhor_core::config_file("photos.toml")
}

fn load_folders() -> Vec<PathBuf> {
    let v = markhor_core::read_toml_json(&config_path());
    let mut out: Vec<PathBuf> = Vec::new();
    if let Some(arr) = v.get("folders").and_then(|f| f.as_array()) {
        for f in arr {
            if let Some(s) = f.as_str() {
                out.push(PathBuf::from(s));
            }
        }
    }
    if out.is_empty() {
        out.push(markhor_core::home_dir().join("Pictures"));
    }
    out
}

fn save_folders(folders: &[PathBuf]) {
    let arr: Vec<serde_json::Value> = folders.iter().map(|f| serde_json::json!(f.to_string_lossy())).collect();
    let _ = markhor_core::write_toml_json(&config_path(), &serde_json::json!({ "folders": arr }));
}

#[derive(Clone)]
struct Album {
    name: String,
    photos: Vec<PathBuf>,
}

fn store_path() -> PathBuf {
    markhor_core::data_dir().join("photos.json")
}

fn load_store() -> (Vec<Album>, Vec<PathBuf>) {
    let v = markhor_appkit::load_json(&store_path());
    let mut albums = Vec::new();
    if let Some(arr) = v.get("albums").and_then(|a| a.as_array()) {
        for a in arr {
            albums.push(Album {
                name: a.get("name").and_then(|n| n.as_str()).unwrap_or("Album").to_string(),
                photos: a.get("photos").and_then(|p| p.as_array()).map(|x| x.iter().filter_map(|t| t.as_str().map(PathBuf::from)).collect()).unwrap_or_default(),
            });
        }
    }
    let favs = v.get("favourites").and_then(|a| a.as_array()).map(|x| x.iter().filter_map(|t| t.as_str().map(PathBuf::from)).collect()).unwrap_or_default();
    (albums, favs)
}

fn save_store(albums: &[Album], favs: &[PathBuf]) {
    let arr: Vec<serde_json::Value> = albums
        .iter()
        .map(|a| serde_json::json!({"name": a.name, "photos": a.photos.iter().map(|t| t.to_string_lossy()).collect::<Vec<_>>()}))
        .collect();
    markhor_appkit::save_json(&store_path(), &serde_json::json!({"albums": arr, "favourites": favs.iter().map(|t| t.to_string_lossy()).collect::<Vec<_>>()}));
}

/// (width, height, size bytes, modified "YYYY-MM-DD HH:MM") — real
/// file data; dimensions via ImageMagick identify when present,
/// else the decoded surface.
fn photo_info(path: &PathBuf) -> (i32, i32, u64, String) {
    let meta = std::fs::metadata(path).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let date = meta
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| {
            let secs = d.as_secs() as i64;
            let days = secs.div_euclid(86400);
            let rem = secs.rem_euclid(86400);
            let dt = markhor_appkit::civil_from_days(days);
            format!("{:04}-{:02}-{:02} {:02}:{:02} UTC", dt.y, dt.m, dt.d, rem / 3600, (rem % 3600) / 60)
        })
        .unwrap_or_default();
    let (mut w, mut h) = (0, 0);
    if let Ok(out) = std::process::Command::new("identify").args(["-format", "%w %h", "--"]).arg(path).output() {
        let parts: Vec<i32> = String::from_utf8_lossy(&out.stdout).split_whitespace().filter_map(|x| x.parse().ok()).collect();
        if parts.len() == 2 {
            w = parts[0];
            h = parts[1];
        }
    }
    if w == 0 {
        if let Some(img) = markhor_appkit::load_image_cached(path, 4000) {
            w = img.width();
            h = img.height();
        }
    }
    (w, h, size, date)
}

/// FNV-1a 64-bit hash (stable across runs; names revert backups).
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// Backup file name for a canonical photo path:
/// "<fnv1a64-hex of canonical path>-<filename>", so two photos
/// with the same name in different folders never collide.
fn backup_file_name(canonical: &Path) -> String {
    let name = canonical.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "photo".into());
    format!("{:016x}-{}", fnv1a64(canonical.to_string_lossy().as_bytes()), name)
}

/// Where the pre-edit original of `path` is kept:
/// data_dir()/photos-originals/<hash>-<filename>. Since
/// v0.0.32 the hash is of the file IDENTITY (device+inode)
/// when available, so the revert backup follows a rename/move
/// like the history does; the legacy path-hash name is still
/// honoured for backups taken by older versions.
fn backup_path(path: &Path) -> PathBuf {
    let dir = markhor_core::data_dir().join("photos-originals");
    match identity_key(path) {
        Some(id) => {
            // Identity hash only — embedding the filename would
            // break the lookup after a rename, which is the
            // whole point of identity keying.
            dir.join(format!("{:016x}", fnv1a64(id.as_bytes())))
        }
        None => {
            let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
            dir.join(backup_file_name(&canonical))
        }
    }
}

/// Legacy (pre-v0.0.32) path-keyed backup location.
fn legacy_backup_path(path: &Path) -> PathBuf {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    markhor_core::data_dir().join("photos-originals").join(backup_file_name(&canonical))
}

/// The backup that actually exists for `path` (identity name
/// first, then legacy), if any.
fn existing_backup(path: &Path) -> Option<PathBuf> {
    let primary = backup_path(path);
    if primary.exists() {
        return Some(primary);
    }
    let legacy = legacy_backup_path(path);
    if legacy != primary && legacy.exists() {
        return Some(legacy);
    }
    None
}

fn has_backup(path: &Path) -> bool {
    existing_backup(path).is_some()
}

/// Copy `path` to its backup location, but only if no backup
/// exists yet — the first (true) original always wins, so later
/// edits never overwrite the revert target.
fn ensure_backup(path: &Path) -> Result<PathBuf, String> {
    if let Some(existing) = existing_backup(path) {
        return Ok(existing);
    }
    let backup = backup_path(path);
    if let Some(parent) = backup.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    copy_clean(path, &backup).map_err(|e| e.to_string())?;
    Ok(backup)
}

/// Restore the backed-up original over `path` and drop the backup.
fn revert_file(path: &Path) -> Result<(), String> {
    let Some(backup) = existing_backup(path) else {
        return Err("no original backup for this photo".into());
    };
    replace_with_copy(&backup, path).map_err(|e| e.to_string())?;
    std::fs::remove_file(&backup).map_err(|e| e.to_string())?;
    Ok(())
}

/// Rotate the file itself 90 degrees clockwise, format-preserving
/// (markhor-appkit image_edit), after taking the revert backup. Recorded
/// in the edit history like a panel Apply, so it can be undone.
fn rotate_file(path: &Path) -> Result<(), String> {
    perform_recorded_edit(path, "Rotate +90°", || markhor_appkit::image_edit::rotate_image_file(path, 90))?;
    println!("PHOTOS_ROTATED path={}", path.to_string_lossy());
    Ok(())
}

/// True when the pending edit panel state would change nothing.
/// A free-crop rect covering the whole frame is not a change.
fn pending_is_default(rotate: i32, crop: Option<(u32, u32)>, crop_rect: Option<CropRect>, brightness: i32, contrast: i32, gray: bool) -> bool {
    let rect_changes = crop_rect.map(|r| !r.is_full_frame()).unwrap_or(false);
    normalize_deg(rotate) == 0 && crop.is_none() && !rect_changes && brightness == 0 && contrast == 0 && !gray
}

/// Short label for a crop choice ("Original" / "1:1" / ...).
fn crop_label(crop: Option<(u32, u32)>) -> &'static str {
    match crop {
        None => "Original",
        Some((1, 1)) => "1:1",
        Some((4, 3)) => "4:3",
        Some((16, 9)) => "16:9",
        Some(_) => "Custom",
    }
}

/// Normalise a pending rotation into (-180, 180].
fn normalize_deg(deg: i32) -> i32 {
    let d = deg.rem_euclid(360);
    if d > 180 {
        d - 360
    } else {
        d
    }
}

/// Centre-crop rectangle of `aspect` inside the displayed image
/// rect (x, y, w, h) — the Edit panel's crop overlay geometry.
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
fn centre_crop_rect(rect: (f64, f64, f64, f64), aspect: (u32, u32)) -> (f64, f64, f64, f64) {
    let (x, y, w, h) = rect;
    let target = aspect.0 as f64 / aspect.1 as f64;
    if w / h > target {
        let cw = h * target;
        (x + (w - cw) / 2.0, y, cw, h)
    } else {
        let ch = w / target;
        (x, y + (h - ch) / 2.0, w, ch)
    }
}

/// Free-form crop rectangle as fractions (0..=1) of the displayed
/// image, so it survives window resizes and maps exactly onto the
/// real pixels at Apply time via [`crop_rect_to_pixels`].
#[derive(Clone, Copy, Debug, PartialEq)]
struct CropRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

impl CropRect {
    fn is_full_frame(&self) -> bool {
        self.x <= 0.001 && self.y <= 0.001 && self.w >= 0.999 && self.h >= 0.999
    }
    /// This rect in window pixels over the displayed image rect.
    fn to_px(&self, img: (f64, f64, f64, f64)) -> (f64, f64, f64, f64) {
        (img.0 + self.x * img.2, img.1 + self.y * img.3, self.w * img.2, self.h * img.3)
    }
}

/// Clamp a crop rect inside the frame, at least `min_w`×`min_h`.
fn clamp_crop_rect(r: CropRect, min_w: f64, min_h: f64) -> CropRect {
    let w = r.w.clamp(min_w.min(1.0), 1.0);
    let h = r.h.clamp(min_h.min(1.0), 1.0);
    CropRect { x: r.x.clamp(0.0, 1.0 - w), y: r.y.clamp(0.0, 1.0 - h), w, h }
}

/// Which part of the crop overlay a press grabbed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CropHandle {
    Move,
    Nw,
    N,
    Ne,
    E,
    Se,
    S,
    Sw,
    W,
}

/// Hit-test a window point against a crop rect in window pixels:
/// corner handles first, then edge handles (within `tol` px of the
/// handle centre), then the interior (move). `None` outside.
fn crop_handle_at(rect: (f64, f64, f64, f64), px: f64, py: f64, tol: f64) -> Option<CropHandle> {
    let (x, y, w, h) = rect;
    let points = [
        (CropHandle::Nw, x, y),
        (CropHandle::Ne, x + w, y),
        (CropHandle::Se, x + w, y + h),
        (CropHandle::Sw, x, y + h),
        (CropHandle::N, x + w / 2.0, y),
        (CropHandle::S, x + w / 2.0, y + h),
        (CropHandle::W, x, y + h / 2.0),
        (CropHandle::E, x + w, y + h / 2.0),
    ];
    for (handle, hx, hy) in points {
        if (px - hx).abs() <= tol && (py - hy).abs() <= tol {
            return Some(handle);
        }
    }
    if px >= x && px <= x + w && py >= y && py <= y + h {
        return Some(CropHandle::Move);
    }
    None
}

/// Apply a drag of `dx`/`dy` (fractions of the image) to `start`
/// via `handle`, clamped to the frame with the minimum size kept:
/// resizing past the opposite edge stops at the minimum instead of
/// flipping the rect.
fn drag_crop_rect(start: CropRect, handle: CropHandle, dx: f64, dy: f64, min_w: f64, min_h: f64) -> CropRect {
    if handle == CropHandle::Move {
        return clamp_crop_rect(CropRect { x: start.x + dx, y: start.y + dy, ..start }, min_w, min_h);
    }
    let (mut left, mut right) = (start.x, start.x + start.w);
    let (mut top, mut bottom) = (start.y, start.y + start.h);
    let moves_left = matches!(handle, CropHandle::Nw | CropHandle::W | CropHandle::Sw);
    let moves_right = matches!(handle, CropHandle::Ne | CropHandle::E | CropHandle::Se);
    let moves_top = matches!(handle, CropHandle::Nw | CropHandle::N | CropHandle::Ne);
    let moves_bottom = matches!(handle, CropHandle::Sw | CropHandle::S | CropHandle::Se);
    if moves_left {
        left = (left + dx).clamp(0.0, right - min_w);
    }
    if moves_right {
        right = (right + dx).clamp(left + min_w, 1.0);
    }
    if moves_top {
        top = (top + dy).clamp(0.0, bottom - min_h);
    }
    if moves_bottom {
        bottom = (bottom + dy).clamp(top + min_h, 1.0);
    }
    clamp_crop_rect(CropRect { x: left, y: top, w: right - left, h: bottom - top }, min_w, min_h)
}

/// Rect spanned by dragging from `anchor` to `cur` (fractions),
/// minimum size enforced. Used when a drag starts outside the
/// current crop rect (or with no crop chosen) to draw a new one.
fn crop_rect_from_anchor(anchor: (f64, f64), cur: (f64, f64), min_w: f64, min_h: f64) -> CropRect {
    let x = anchor.0.min(cur.0);
    let y = anchor.1.min(cur.1);
    clamp_crop_rect(CropRect { x, y, w: (cur.0 - anchor.0).abs(), h: (cur.1 - anchor.1).abs() }, min_w, min_h)
}

/// The crop rect currently shown in the overlay, as fractions:
/// the free rect if set, else the preset's centre rect.
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
fn effective_crop_rect(preset: Option<(u32, u32)>, free: Option<CropRect>, img: (f64, f64, f64, f64)) -> Option<CropRect> {
    if let Some(r) = free {
        return Some(r);
    }
    let aspect = preset?;
    if img.2 <= 0.0 || img.3 <= 0.0 {
        return None;
    }
    let (cx, cy, cw, ch) = centre_crop_rect(img, aspect);
    Some(CropRect { x: (cx - img.0) / img.2, y: (cy - img.1) / img.3, w: cw / img.2, h: ch / img.3 })
}

/// Map a fractional crop rect onto real image pixels
/// `(x, y, w, h)`: rounded, clamped inside, at least 1×1.
fn crop_rect_to_pixels(r: CropRect, img_w: u32, img_h: u32) -> (u32, u32, u32, u32) {
    let (iw, ih) = (img_w.max(1), img_h.max(1));
    let x = ((r.x * iw as f64).round() as i64).clamp(0, iw as i64 - 1) as u32;
    let y = ((r.y * ih as f64).round() as i64).clamp(0, ih as i64 - 1) as u32;
    let w = ((r.w * iw as f64).round() as i64).clamp(1, (iw - x) as i64) as u32;
    let h = ((r.h * ih as f64).round() as i64).clamp(1, (ih - y) as i64) as u32;
    (x, y, w, h)
}

/// Largest centred crop of `w`×`h` with aspect `aw:ah` (same
/// geometry appkit applies; needed here for the history summary).
fn centre_crop_dims(w: u32, h: u32, aw: u32, ah: u32) -> (u32, u32) {
    let (cw, ch) = if (w as u64) * (ah as u64) > (h as u64) * (aw as u64) {
        (((h as u64) * (aw as u64) / (ah as u64)) as u32, h)
    } else {
        (w, ((w as u64) * (ah as u64) / (aw as u64)) as u32)
    };
    (cw.clamp(1, w.max(1)), ch.clamp(1, h.max(1)))
}

// --- Adjustment sliders -------------------------------------------------
// A slider hit rect is `button_height` tall; the knob radius is
// (button_height - 6) / 2 and the track runs between the knob
// centres at value -100 (left) and +100 (right), so the knob never
// leaves the hit rect.

fn slider_knob_radius(button_height: i32) -> f64 {
    ((button_height - 6).max(8) as f64) / 2.0
}

/// (track_x, track_w, centre_y, knob_r) for a slider hit rect.
fn slider_track(hit: (i32, i32, i32, i32), button_height: i32) -> (f64, f64, f64, f64) {
    let r = slider_knob_radius(button_height);
    (hit.0 as f64 + r, (hit.2 as f64 - 2.0 * r).max(1.0), hit.1 as f64 + button_height as f64 / 2.0, r)
}

/// Value (-100..=100) for a pointer x over the track.
fn slider_value_at(px: f64, track_x: f64, track_w: f64) -> i32 {
    let frac = ((px - track_x) / track_w.max(1.0)).clamp(0.0, 1.0);
    (-100.0 + 200.0 * frac).round() as i32
}

/// Knob centre x for a value over the track.
fn slider_x_for_value(value: i32, track_x: f64, track_w: f64) -> f64 {
    track_x + (value.clamp(-100, 100) + 100) as f64 / 200.0 * track_w
}

// --- Live adjustment preview (v0.0.27) ---------------------------------
// The pending brightness/contrast/grayscale are applied to a
// copy of the cached preview-scale surface (<=1600px, the same
// surface the viewer draws) so sliders preview live without
// touching the file. The maths matches ImageMagick's
// -brightness-contrast BxC exactly (verified against convert:
// brightness adds B% of full scale first, then contrast scales
// around mid-grey by 1/(1-C/100) for C>=0, 1+C/100 for C<0),
// so what the preview shows is what Apply writes.

fn adjust_channel(v: f64, brightness: i32, contrast: i32) -> f64 {
    let b = brightness.clamp(-100, 100) as f64;
    let c = contrast.clamp(-100, 100) as f64;
    let factor = if c >= 0.0 { 1.0 / (1.0 - c / 100.0).max(0.01) } else { 1.0 + c / 100.0 };
    ((v + b * 255.0 / 100.0 - 127.5) * factor + 127.5).clamp(0.0, 255.0)
}

/// One ARgb32 premultiplied pixel (little-endian BGRA in
/// memory) with the pending adjustment applied. Alpha is
/// preserved; colour is un-premultiplied, adjusted (and
/// greyed by Rec. 601 luma when asked), re-premultiplied.
fn adjust_pixel(px: [u8; 4], brightness: i32, contrast: i32, gray: bool) -> [u8; 4] {
    let a = px[3] as f64;
    if a <= 0.0 {
        return [0, 0, 0, 0];
    }
    let un = |v: u8| (v as f64 * 255.0 / a).min(255.0);
    let (mut r, mut g, mut b) = (un(px[2]), un(px[1]), un(px[0]));
    if gray {
        let y = 0.299 * r + 0.587 * g + 0.114 * b;
        r = y;
        g = y;
        b = y;
    }
    let re = |v: f64| (adjust_channel(v, brightness, contrast) * a / 255.0).round().clamp(0.0, 255.0) as u8;
    [re(b), re(g), re(r), px[3]]
}

/// Adjusted copy of a preview surface, or None if the source
/// cannot be read back (caller falls back to the original).
fn adjusted_preview(src: &cairo::ImageSurface, brightness: i32, contrast: i32, gray: bool) -> Option<cairo::ImageSurface> {
    let (w, h) = (src.width(), src.height());
    if w <= 0 || h <= 0 {
        return None;
    }
    let mut out = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
    {
        let ctx = cairo::Context::new(&out).ok()?;
        let _ = ctx.set_source_surface(src, 0.0, 0.0);
        let _ = ctx.paint();
    }
    out.flush();
    let stride = out.stride() as usize;
    {
        let mut data = out.data().ok()?;
        for y in 0..h as usize {
            let row = y * stride;
            for x in 0..w as usize {
                let i = row + x * 4;
                let px = [data[i], data[i + 1], data[i + 2], data[i + 3]];
                let adj = adjust_pixel(px, brightness, contrast, gray);
                data[i..i + 4].copy_from_slice(&adj);
            }
        }
    }
    out.mark_dirty();
    Some(out)
}

// --- Live rotate/crop preview (v0.0.30) --------------------------------
// The pending rotate/crop are applied to the cached preview-scale
// surface so the viewer shows the actual transformed image, in
// Apply's exact order: free crop (original orientation) then
// rotate; preset centre-crop after rotating (appkit). The crop
// handles sit on the preview's edges (the preview IS the crop
// region); pointer drags are inverse-mapped into original-frame
// fractions via pending_original_rect / preview_*_to_original.

/// Centre-crop rect as fractions for an image of `img_aspect`
/// (w/h) cropped to `aspect`.
fn centre_crop_fracs(img_aspect: f64, aspect: (u32, u32)) -> CropRect {
    let target = aspect.0 as f64 / aspect.1.max(1) as f64;
    if img_aspect > target {
        let w = (target / img_aspect).clamp(0.0, 1.0);
        CropRect { x: (1.0 - w) / 2.0, y: 0.0, w, h: 1.0 }
    } else {
        let h = (img_aspect / target).clamp(0.0, 1.0);
        CropRect { x: 0.0, y: (1.0 - h) / 2.0, w: 1.0, h }
    }
}

/// A fractional rect carried into the frame rotated `deg`
/// clockwise (multiples of 90).
fn rotate_rect_fracs(r: CropRect, deg: i32) -> CropRect {
    match deg.rem_euclid(360) {
        90 => CropRect { x: 1.0 - (r.y + r.h), y: r.x, w: r.h, h: r.w },
        180 => CropRect { x: 1.0 - (r.x + r.w), y: 1.0 - (r.y + r.h), w: r.w, h: r.h },
        270 => CropRect { x: r.y, y: 1.0 - (r.x + r.w), w: r.h, h: r.w },
        _ => r,
    }
}

/// The region of the ORIGINAL frame the pending preview shows:
/// the free rect, else the preset centre rect (computed in the
/// rotated frame, as Apply does) mapped back, else full frame.
fn pending_original_rect(rotate: i32, preset: Option<(u32, u32)>, free: Option<CropRect>, base_w: i32, base_h: i32) -> CropRect {
    if let Some(r) = free {
        return r;
    }
    if let Some(aspect) = preset {
        let (w, h) = if normalize_deg(rotate).abs() == 90 { (base_h, base_w) } else { (base_w, base_h) };
        let img_aspect = w.max(1) as f64 / h.max(1) as f64;
        return rotate_rect_fracs(centre_crop_fracs(img_aspect, aspect), -rotate);
    }
    CropRect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }
}

/// Preview-frame point (fractions, may extrapolate outside
/// 0..=1 when a handle is dragged past the preview edge) to
/// original-frame fractions, given the previewed sub-rect.
fn preview_point_to_original(u: f64, v: f64, sub: CropRect, rotate: i32) -> (f64, f64) {
    match rotate.rem_euclid(360) {
        90 => (sub.x + v * sub.w, sub.y + (1.0 - u) * sub.h),
        180 => (sub.x + (1.0 - u) * sub.w, sub.y + (1.0 - v) * sub.h),
        270 => (sub.x + (1.0 - v) * sub.w, sub.y + u * sub.h),
        _ => (sub.x + u * sub.w, sub.y + v * sub.h),
    }
}

/// Preview-frame delta (fractions) to original-frame delta.
fn preview_delta_to_original(du: f64, dv: f64, sub: CropRect, rotate: i32) -> (f64, f64) {
    match rotate.rem_euclid(360) {
        90 => (dv * sub.w, -du * sub.h),
        180 => (-du * sub.w, -dv * sub.h),
        270 => (-dv * sub.w, du * sub.h),
        _ => (du * sub.w, dv * sub.h),
    }
}

/// A crop handle grabbed on the preview's edge, as the handle
/// of the original-frame rect it moves.
fn map_handle_from_preview(handle: CropHandle, rotate: i32) -> CropHandle {
    let (dx, dy) = match handle {
        CropHandle::Nw => (-1, -1),
        CropHandle::N => (0, -1),
        CropHandle::Ne => (1, -1),
        CropHandle::E => (1, 0),
        CropHandle::Se => (1, 1),
        CropHandle::S => (0, 1),
        CropHandle::Sw => (-1, 1),
        CropHandle::W => (-1, 0),
        CropHandle::Move => return CropHandle::Move,
    };
    let (ox, oy) = match rotate.rem_euclid(360) {
        90 => (dy, -dx),
        180 => (-dx, -dy),
        270 => (-dy, dx),
        _ => (dx, dy),
    };
    match (ox, oy) {
        (-1, -1) => CropHandle::Nw,
        (0, -1) => CropHandle::N,
        (1, -1) => CropHandle::Ne,
        (1, 0) => CropHandle::E,
        (1, 1) => CropHandle::Se,
        (0, 1) => CropHandle::S,
        (-1, 1) => CropHandle::Sw,
        _ => CropHandle::W,
    }
}

fn paint_exact(ctx: &cairo::Context, src: &cairo::ImageSurface, x: f64, y: f64) {
    let pat = cairo::SurfacePattern::create(src);
    pat.set_filter(cairo::Filter::Nearest);
    ctx.save().unwrap();
    ctx.translate(x, y);
    let _ = ctx.set_source(&pat);
    let _ = ctx.paint();
    ctx.restore().unwrap();
}

/// `src` cropped to pixel rect (x, y, w, h), exact pixels.
fn crop_surface(src: &cairo::ImageSurface, px: (u32, u32, u32, u32)) -> Option<cairo::ImageSurface> {
    let out = cairo::ImageSurface::create(cairo::Format::ARgb32, px.2 as i32, px.3 as i32).ok()?;
    let ctx = cairo::Context::new(&out).ok()?;
    paint_exact(&ctx, src, -(px.0 as f64), -(px.1 as f64));
    Some(out)
}

/// `src` rotated `deg` clockwise (multiple of 90), exact pixels.
fn rotate_surface(src: &cairo::ImageSurface, deg: i32) -> Option<cairo::ImageSurface> {
    let deg = deg.rem_euclid(360);
    if deg == 0 {
        return Some(src.clone());
    }
    let (w, h) = (src.width(), src.height());
    let (ow, oh) = if deg == 180 { (w, h) } else { (h, w) };
    let out = cairo::ImageSurface::create(cairo::Format::ARgb32, ow, oh).ok()?;
    let ctx = cairo::Context::new(&out).ok()?;
    ctx.translate(ow as f64 / 2.0, oh as f64 / 2.0);
    ctx.rotate((deg as f64).to_radians());
    paint_exact(&ctx, src, -(w as f64) / 2.0, -(h as f64) / 2.0);
    Some(out)
}

/// The pending rotate/crop applied to a preview surface, in
/// Apply's order. None only if a surface cannot be created
/// (caller falls back to the untransformed image).
fn transformed_preview(src: &cairo::ImageSurface, rotate: i32, preset: Option<(u32, u32)>, free: Option<CropRect>) -> Option<cairo::ImageSurface> {
    if let Some(rect) = free.filter(|r| !r.is_full_frame()) {
        let px = crop_rect_to_pixels(rect, src.width().max(1) as u32, src.height().max(1) as u32);
        let cropped = crop_surface(src, px)?;
        return rotate_surface(&cropped, rotate);
    }
    let rotated = rotate_surface(src, rotate)?;
    if let Some(aspect) = preset {
        let (cw, ch) = centre_crop_dims(rotated.width().max(1) as u32, rotated.height().max(1) as u32, aspect.0, aspect.1);
        let x = (rotated.width() as u32).saturating_sub(cw) / 2;
        let y = (rotated.height() as u32).saturating_sub(ch) / 2;
        return crop_surface(&rotated, (x, y, cw, ch));
    }
    Some(rotated)
}

// --- Edit history -------------------------------------------------------
// Persisted at data_dir()/photos-history.json:
//   {"version":2,"photos":{"<identity key>":[
//     {"ts":<unix secs>,"summary":"Crop 800x600, Brightness +20",
//      "snapshot":"<file in photos-originals/history>"|null}]},
//    "aliases":{"<alias key>":"<identity key>", ...}}
// Entries are oldest-first in the file, shown newest-first. A
// snapshot is a byte copy of the photo taken BEFORE the edit, so
// Undo restores the exact previous state. Cap: last 10 entries
// (and snapshots) per photo; older ones are pruned on record.
//
// Identity (v0.0.32, was canonical-path keyed): the primary key
// is the file identity "id:<device>:<inode>", which survives
// rename and move within a filesystem (and hardlinks share a
// history, being the same file). Because an edit rewrites the
// content (and a copy / cross-filesystem move changes the
// inode), every record also stores aliases to the primary key:
// "content:<sha256>:<size>" of the file's CURRENT bytes after
// each edit/undo/revert, the current identity, and the legacy
// canonical path. Lookup tries identity, then content, then
// path, following aliases — so history survives rename, move,
// copy and cross-filesystem move as long as the bytes are the
// ones last recorded, and survives external edits in place
// (same inode) even though the content alias goes stale.
// What does NOT survive: a copy that is then edited elsewhere
// before Photos ever records it (new inode + new bytes = a
// different photo, honestly), and inode reuse after deletion
// (a new file reusing device+inode inherits the old history —
// the same caveat every inode-keyed store has; the content
// alias is checked first when both could match different
// records only if the identity key itself has no entries).
// Legacy v1 files (path keys, no aliases) load unchanged; the
// first lookup/record for a photo migrates its entries to the
// identity key and writes v2, keeping the path as an alias.

const HISTORY_CAP: usize = 10;

#[derive(Clone, Debug, PartialEq)]
struct HistoryEntry {
    ts: u64,
    summary: String,
    /// Snapshot file name inside the history snapshot dir, or
    /// `None` for an annotation (e.g. "Reverted to original").
    snapshot: Option<String>,
}

type HistoryStore = std::collections::BTreeMap<String, Vec<HistoryEntry>>;

/// The whole persisted history: entries by primary key plus
/// alias -> primary key.
#[derive(Clone, Debug, Default, PartialEq)]
struct HistoryDb {
    photos: HistoryStore,
    aliases: std::collections::BTreeMap<String, String>,
}

fn history_file() -> PathBuf {
    markhor_core::data_dir().join("photos-history.json")
}

fn history_snapshot_dir() -> PathBuf {
    markhor_core::data_dir().join("photos-originals").join("history")
}

/// Legacy (v1) key: canonical path.
fn history_key(path: &Path) -> String {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf()).to_string_lossy().to_string()
}

/// File identity key "id:<device>:<inode>" — stable across
/// rename/move on one filesystem, independent of name, size
/// and mtime. None when the file cannot be stat'ed.
fn identity_key(path: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt as _;
    let md = std::fs::metadata(path).ok()?;
    Some(format!("id:{}:{}", md.dev(), md.ino()))
}

/// SHA-256 (FIPS 180-4), implemented locally: the workspace
/// has no hashing crate and a content identity must not be a
/// 64-bit non-cryptographic hash two photos could collide on.
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh) =
            (h[0], h[1], h[2], h[3], h[4], h[5], h[6], h[7]);
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ (!e & g);
            let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (hi, v) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *hi = hi.wrapping_add(v);
        }
    }
    h.iter().map(|v| format!("{:08x}", v)).collect()
}

/// Content identity key "content:<sha256>:<size>" of the
/// file's current bytes. None when unreadable.
fn content_key(path: &Path) -> Option<String> {
    let data = std::fs::read(path).ok()?;
    Some(format!("content:{}:{}", sha256_hex(&data), data.len()))
}

fn now_secs() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// "YYYY-MM-DD HH:MM UTC" for a unix timestamp.
fn fmt_ts(secs: u64) -> String {
    let days = (secs / 86400) as i64;
    let rem = secs % 86400;
    let dt = markhor_appkit::civil_from_days(days);
    format!("{:04}-{:02}-{:02} {:02}:{:02} UTC", dt.y, dt.m, dt.d, rem / 3600, (rem % 3600) / 60)
}

/// Human summary of one applied edit, e.g.
/// "Crop 800x600, Brightness +20, Grayscale".
fn edit_summary(rotate: i32, crop_dims: Option<(u32, u32)>, brightness: i32, contrast: i32, gray: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let Some((cw, ch)) = crop_dims {
        parts.push(format!("Crop {}x{}", cw, ch));
    }
    if normalize_deg(rotate) != 0 {
        parts.push(format!("Rotate {:+}°", normalize_deg(rotate)));
    }
    if brightness != 0 {
        parts.push(format!("Brightness {:+}", brightness.clamp(-100, 100)));
    }
    if contrast != 0 {
        parts.push(format!("Contrast {:+}", contrast.clamp(-100, 100)));
    }
    if gray {
        parts.push("Grayscale".to_string());
    }
    if parts.is_empty() {
        "No changes".to_string()
    } else {
        parts.join(", ")
    }
}

/// v0.0.103 edit-panel History list scroll.
/// Audit: draw_edit_panel painted the newest entries
/// that fit (rev().take(show), show = fit - 1 when
/// overflowing) plus "+N earlier edits", so older edit
/// summaries were unreachable there (Undo still undoes
/// the last edit). Now every entry is listed newest
/// first in the same viewport (all rows that fit —
/// the old "+N" line's slot becomes a row), scrolling
/// in row units exactly like the v0.0.102 Files Get
/// Info Selected list: thumb painted per
/// scrollbar_visibility in the panel gutter right of
/// the rows, shared appkit scrollbar math, one
/// geometry helper for paint + hit-test, press-on-thumb
/// drag (grab offset preserved), track click
/// pages/jumps per scrollbar_click checked before the
/// other hits, wheel over the list scrolls the list
/// only, clamped at both ends, reset when the panel
/// opens or the photo/history changes. Layout is
/// identical when every entry fits (no thumb).
// v0.0.160: two small lines (summary + timestamp)
// must fit the pitch at font_size 17; the token
// pitch (30) still wins at the default size.
// 2026-12-17 (Weather spacing sweep, same defect):
// two small lines on a 30 pitch with a 14 px advance —
// points read as pixels (Inter 10 pt logical line 17).
// Real line boxes: timestamp at line+xs, pitch 44 at
// default; fewer rows fit and the rest scroll, which
// this list already does correctly.
fn hist_ts_off(m: &markhor_theme::Metrics) -> i32 { markhor_appkit::text_line_px(m.small_font_size, m.line_height_factor) + m.spacing_xs }
fn hist_pitch(m: &markhor_theme::Metrics) -> i32 { m.list_row_height.max(hist_ts_off(m) + markhor_appkit::text_line_px(m.small_font_size, m.line_height_factor) + m.spacing_xs) }

fn hist_max(total: usize, visible: i32) -> i32 {
    if visible <= 0 {
        return 0;
    }
    (total as i32 - visible).max(0)
}

struct HistScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn hist_scrollbar(list_x: i32, list_w: i32, list_y: i32, visible: i32, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<HistScrollbar> {
    let max_off = hist_max(total, visible);
    if max_off <= 0 {
        return None;
    }
    // Rows are list_x..list_x+list_w in the 260-wide
    // edit panel (16px margins); the thumb is 6 px in
    // the right gutter, same width as the other lists.
    let track_h = visible * hist_pitch(&m) - 4;
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        list_y, track_h, visible, max_off, off.clamp(0, max_off));
    Some(HistScrollbar {
        track_x: list_x + list_w + 5, track_y: list_y, track_h,
        thumb_y, thumb_h, max_off, page: visible,
    })
}

/// v0.0.107 Albums sidebar list scroll.
/// Audit: draw_grid painted album rows until y passed
/// h - 190 and broke, with no scrollbar or wheel
/// handling for the album list, so albums past the
/// fold were unselectable there (and the Folders
/// section below started at the break point, colliding
/// with the folder form at h - 150). Design choice:
/// the albums list scrolls in its own bounded viewport
/// above the Folders section rather than the whole
/// sidebar scrolling, so Library / Favourites above and
/// Folders + the folder form below stay fixed and
/// always visible. The viewport height reserves the
/// Folders section (header + every folder row) above
/// the form, so the sections below never overlap the
/// list or the form; when every album fits the
/// viewport is exactly the content height and the
/// layout is identical to before (no thumb). Pixel
/// units, clipped to the viewport, exactly like the
/// v0.0.100-106 lists: thumb painted per
/// scrollbar_visibility in the sidebar gutter right of
/// the rows, shared appkit scrollbar math, one
/// geometry helper for paint + hit-test, press-on-thumb
/// drag (grab offset preserved), track click
/// pages/jumps per scrollbar_click checked before the
/// other hits, wheel over the list scrolls the list
/// only, clamped at both ends, selecting an album
/// keeps the place and creating one scrolls to reveal
/// it (the app never opens mid-scroll).
fn album_pitch(m: &markhor_theme::Metrics) -> i32 { m.comfortable_row_height }

fn albums_content_h(total: usize, m: &markhor_theme::Metrics) -> i32 {
    total as i32 * album_pitch(&m)
}

/// Viewport height for the albums list starting at
/// `list_y` in a window `h` tall with `folders` folder
/// rows below it: the content height when it fits,
/// else the space above the folder form (footer_top,
/// h - 150 at default, higher when the v0.0.161
/// footer stacks at large text)
/// minus the Folders section reserve, floored at two
/// rows so a huge folder list (its own overflow,
/// deferred) cannot crush the albums to nothing.
fn albums_view_h(total: usize, list_y: i32, footer_top: i32, folders: usize, m: &markhor_theme::Metrics) -> i32 {
    let content = albums_content_h(total, m);
    let folders_reserve = 6 + 24 + folders as i32 * album_pitch(&m);
    let avail = footer_top - 8 - list_y - folders_reserve;
    content.min(avail.max(2 * album_pitch(&m) - 6))
}

fn albums_max(total: usize, view_h: i32, m: &markhor_theme::Metrics) -> i32 {
    (albums_content_h(total, m) - view_h).max(0)
}

struct AlbumScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn albums_scrollbar(sw: i32, list_y: i32, view_h: i32, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<AlbumScrollbar> {
    let max_off = albums_max(total, view_h, &m);
    if max_off <= 0 || view_h <= 0 {
        return None;
    }
    // Rows are 8..sw-8; the thumb is 6 px in the right
    // gutter (sw-7..sw-1), same width as the other
    // lists, so rows keep their width.
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        list_y, view_h, view_h, max_off, off.clamp(0, max_off));
    Some(AlbumScrollbar {
        track_x: sw - 7, track_y: list_y, track_h: view_h,
        thumb_y, thumb_h, max_off, page: view_h,
    })
}


/// v0.0.160: bounded Photos text (the deferred
/// Settings/Photos sweep; Photos this round).
/// Audit: 9 plain draw_text + 5 draw_text_vcenter
/// sites remained — the Library/Albums/Folders
/// sidebar headings, All Photos / Favourites rows,
/// the grid "N items" label, the favourite star in
/// its cell, the viewer back-button "Photos" label
/// and "N of M" count, the Info/Edit panel
/// headings, the Edit section labels, the history
/// timestamps and the bottom-bar Zoom label — all
/// painted unbounded, so at larger customised text
/// sizes / narrow widths they ran past the sidebar,
/// the panel or under their neighbours. Measured in
/// the proof font at font_size 17: "Photos" is 75
/// in the 90 px back button (54 for the label),
/// "Zoom 100%" 109 before the status line at +340
/// (88 available), the slideshow count 249. Now
/// every line ellipsises into a derived bound, ink
/// at the same origin, and the neighbours yield
/// instead of truncating canonical labels: the back
/// button widens for the measured label (title
/// shifts right), the status line shifts right for
/// the measured Zoom label, and the count clamps
/// right of a minimum title box on narrow windows
/// (ellipsising there instead of painting over the
/// title). Default geometry otherwise unchanged
/// (sidebar headings 184 in the 216 sidebar, rows
/// 188, back button 90 / title x=120, status
/// x=340, Info 208 in the 240 panel, Edit labels
/// 156 before the value column, timestamps 228).
struct PhotosLines {
    sidebar_head_max: f64,
    sidebar_row_max: f64,
    star_max: f64,
    back_w: i32,
    title_x: i32,
    title_max: f64,
    count_x: i32,
    count_max: f64,
    info_max: f64,
    zoom_x: i32,
    zoom_max: f64,
    status_x: i32,
    status_max: f64,
    edit_label_max: f64,
    hist_ts_max: f64,
    // v0.0.161 Edit panel reflow + grid caption /
    // sidebar-footer vertical geometry.
    edit_panel_w: i32,
    edit_pw: i32,
    edit_half: i32,
    edit_rotate_cols: i32,
    edit_undo_cols: i32,
    edit_crop_cols: i32,
    edit_crop_cell_w: i32,
    edit_value_w: i32,
    caption_cell_h: i32,
    footer_status_off: i32,
    // v0.0.202 viewer toolbar / bottom-bar
    // control geometry (proportional shrink at
    // narrow; exact full-size values otherwise).
    tb_btn: i32,
    tb_gap: i32,
    tb_x0: i32,
    minus_w: i32,
    plus_x: i32,
    plus_w: i32,
    actual_x: i32,
    actual_w: i32,
    trash_x: i32,
    trash_w: i32,
}

#[allow(clippy::too_many_arguments)]
fn photos_lines_geometry(w: i32, sw: i32, info_w: i32, actual_w: i32, trash_w: i32,
                         spacing_xs: i32, spacing_sm: i32, spacing_md: i32,
                         spacing_lg: i32, photos_label_w: i32,
                         count_w: i32, zoom_w: i32,
                         button_height: i32, rotate_need: i32, crop_need: i32,
                         undo_need: i32, value_need: i32,
                         small_font_size: f64, line_height_factor: f64,
                         text_min: i32) -> PhotosLines {
    // v0.0.202: bounded viewer bars. At narrow
    // 480 the title bound collapsed to 40, the
    // count to 24 (0 at font_size 17) and the
    // status to 0 beside the full-size back/icon
    // toolbar and bottom buttons, and the Zoom
    // label painted under Move to Trash. Now
    // title, count, Zoom and status each reserve
    // photos_viewer_text_min_width (80); when the
    // reserves no longer fit beside the full-size
    // controls, the control group shrinks
    // proportionally (back 65 + 26 px icons at
    // 480, 77 + 24 at font_size 17; bottom
    // buttons 32/32/80/97, title/count/status
    // 80/84/81). Exact at 980 and wherever the
    // reserves already fit.
    let text_min = text_min.max(0);
    let back_full = 90.max(28 + photos_label_w + spacing_md);
    let tb_full = 6 * TB_BTN + 5 * TB_GAP;
    // Toolbar group: back button + 6 icon buttons
    // (right edge inset 14, viewer_toolbar).
    let tb_avail = w - 16 - 14 - 14 - spacing_md - 14 - 2 * text_min;
    let (back_w, tb_btn, tb_gap) = if tb_avail >= back_full + tb_full {
        (back_full, TB_BTN, TB_GAP)
    } else {
        let avail = tb_avail.max(0);
        let controls = (back_full + tb_full).max(1);
        let back_w = back_full * avail / controls;
        let tb_gap = (TB_GAP * avail / controls).min(TB_GAP);
        let tb_btn = ((avail - back_w - 5 * tb_gap) / 6).max(0);
        (back_w, tb_btn, tb_gap)
    };
    let tb_x0 = w - 14 - (6 * tb_btn + 5 * tb_gap);
    let title_x = 16 + back_w + 14;
    // The count takes what is left right of the
    // reserved title (whole when it fits, as
    // before at 980), ellipsising before the
    // toolbar instead of squeezing the title.
    let count_max_i = (tb_x0 - 14 - (title_x + text_min + spacing_md))
        .clamp(0, count_w.max(0));
    let count_x = tb_x0 - 14 - count_max_i;
    // Bottom bar neighbours shift for measured
    // Actual-size / Move-to-Trash buttons (110/134
    // at the default text size).
    let zoom_x_full = 120 + actual_w + 14;
    let status_x_full = 340.max(zoom_x_full + zoom_w + spacing_sm);
    let trash_x_full = w - 16 - trash_w;
    let status_max_full = trash_x_full - spacing_sm - status_x_full;
    let (minus_w, plus_x, plus_w, actual_x, actual_w, zoom_x, zoom_max,
         status_x, status_max, trash_x, trash_w) =
        if status_max_full >= text_min
            && zoom_x_full + text_min + spacing_sm <= trash_x_full {
            (44, 68, 44, 120, actual_w, zoom_x_full,
             (status_x_full - zoom_x_full - spacing_sm).max(0),
             status_x_full, status_max_full.max(0),
             trash_x_full, trash_w)
        } else {
            let avail = (w - 16 - 8 - 8 - 14 - 2 * spacing_sm - 16
                - 2 * text_min).max(0);
            let controls = (44 + 44 + actual_w + trash_w).max(1);
            let shrink = |full: i32| (full * avail / controls).min(full).max(0);
            let minus_w = shrink(44);
            let plus_w = shrink(44);
            let actual_w = shrink(actual_w);
            let trash_w = shrink(trash_w);
            let plus_x = 16 + minus_w + 8;
            let actual_x = plus_x + plus_w + 8;
            let zoom_x = actual_x + actual_w + 14;
            let status_x = zoom_x + text_min + spacing_sm;
            let trash_x = w - 16 - trash_w;
            (minus_w, plus_x, plus_w, actual_x, actual_w, zoom_x,
             text_min, status_x,
             (trash_x - spacing_sm - status_x).max(0),
             trash_x, trash_w)
        };
    // v0.0.161: the Edit panel widens for the
    // measured half-button labels ("Rotate Right"
    // ellipsised in the fixed 110 half at
    // font_size 17) instead of truncating them;
    // crop buttons reflow 3 -> 2 -> 1 per row when
    // a third no longer fits "Original". Narrow
    // windows cap the panel leaving a minimum
    // image area (5 button heights) beside Info,
    // and Rotate/Undo stack one per row when the
    // capped half is too narrow. Default panel
    // 260 / pw 228 / half 110 / crop 3x70 unchanged.
    let gap = spacing_sm.max(0);
    let half_need = rotate_need.max(undo_need);
    let pw_needed = 228.max(2 * half_need + gap);
    let panel_cap = (w - info_w - 5 * button_height.max(0)).clamp(0, w.max(0));
    let edit_panel_w = (pw_needed + 32).min(panel_cap);
    let edit_pw = (edit_panel_w - 32).max(0);
    let edit_half = ((edit_pw - gap) / 2).max(0);
    let edit_third = ((edit_pw - 2 * gap) / 3).max(0);
    let (edit_crop_cols, edit_crop_cell_w) = if edit_third >= crop_need {
        (3, edit_third)
    } else if edit_half >= crop_need {
        (2, edit_half)
    } else {
        (1, edit_pw)
    };
    let edit_value_w = 64.max(value_need).min(edit_pw.max(64));
    PhotosLines {
        sidebar_head_max: (sw - 16 - spacing_lg).max(0) as f64,
        // v0.0.161: row bound to a spacing_xs sidebar
        // margin (192; canonical Favourites measured
        // 190 at font_size 17 in the proof font).
        sidebar_row_max: (sw - 20 - spacing_xs).max(0) as f64,
        star_max: (28 - spacing_xs).max(0) as f64,
        back_w,
        title_x,
        title_max: (count_x - spacing_md - title_x).max(0) as f64,
        count_x,
        count_max: count_max_i as f64,
        info_max: (info_w - 32).max(0) as f64,
        zoom_x,
        zoom_max: zoom_max as f64,
        status_x,
        status_max: status_max as f64,
        edit_label_max: (edit_pw - edit_value_w - spacing_sm).max(0) as f64,
        hist_ts_max: edit_pw as f64,
        edit_panel_w,
        edit_pw,
        edit_half,
        edit_rotate_cols: if edit_half >= rotate_need { 2 } else { 1 },
        edit_undo_cols: if edit_half >= undo_need { 2 } else { 1 },
        edit_crop_cols,
        edit_crop_cell_w,
        edit_value_w,
        // Caption zone below the 122 caption origin
        // grows with the small line height (148 cell
        // at default, taller at font_size 17 so the
        // caption ink keeps its clearance).
        caption_cell_h: 148.max(122 + 26.max(
            (small_font_size * line_height_factor.max(1.0)).ceil() as i32
                + spacing_md)),
        // Sidebar status (2 wrapped small lines)
        // reserves its measured height above the
        // window bottom (44 at default).
        footer_status_off: 44.max(
            (2.0 * small_font_size * line_height_factor.max(1.0)).ceil() as i32
                + spacing_sm),
        tb_btn,
        tb_gap,
        tb_x0,
        minus_w,
        plus_x,
        plus_w,
        actual_x,
        actual_w,
        trash_x,
        trash_w,
    }
}

/// v0.0.161: sidebar footer layout — the two
/// measured button columns side by side when they
/// fit the sidebar (default), stacked one per row
/// when they do not (at font_size 17 "Add Folder"
/// + "Import" measured wider than the 216 sidebar
/// and painted over the grid captions). Returns
/// (columns, content height from field top to
/// last button bottom); the footer top derives
/// from the status reserve so nothing overlaps.
/// v0.0.162: Edit panel vertical layout (narrow
/// window + font_size 17 + Info and Edit both open
/// stacked Rotate and the Edit History hint no
/// longer fit above the panel bottom, so it was
/// omitted; at wide + 17 it was already ~3 px
/// past the fold). The full content height —
/// every control row plus the History label and
/// the measured hint — is computed from the same
/// advances painting uses; when it exceeds the
/// panel area the panel switches to a compact
/// pitch (vertical gaps = spacing_xs, header
/// tightened to the Done button's bottom) so the
/// hint and every control fit whole with nothing
/// clipped. Default geometry is unchanged (the
/// normal pitch fits there). Pure: painting and
/// the PHOTOS_LINES log share it.
///
/// Label pitch in the compact tiers is measured,
/// not the small-line-height formula: at
/// font_size 17 the formula gives 21, but the
/// section labels' ink bottom (draw_text_box
/// origin + ink_y + ink_h, descenders included —
/// "History"/"Original" measure 25) runs past
/// it, so the first Crop button's accent fill
/// painted over the "Crop" label's descender
/// (owner-visible in the v0.0.162 narrow and
/// wide shots; "Rotate" was likewise tight).
/// Compact pitch = max(small line height,
/// measured label ink bottom + spacing_xs/2
/// clearance) = 27 at font_size 17. The tight
/// tier reclaims the difference from the control
/// rows instead of the labels: row height =
/// button_height - spacing_xs/2 (26 -> 24, still
/// holding the 17 px label ink centred with
/// clearance to the next row) and the header
/// offset tightens by spacing_xs (the Rotate
/// label origin moves up into the header row's
/// empty ink space — its ink top still clears
/// the Done button's bottom and the "Edit"
/// header ink). Narrow + 17 then ends exactly
/// at the bottom reserve with every label
/// clear of the control below it.
struct EditVertical {
    /// 0 normal, 1 compact, 2 tight (see below).
    compact: i32,
    start_off: i32,
    label_pitch: i32,
    /// Control row height (button_height, tight
    /// tier button_height - spacing_xs/2).
    bh: i32,
    vgap: i32,
    crop_gap: i32,
    crop_after: i32,
    slider_gap: i32,
    slider_extra: i32,
    gray_gap: i32,
    apply_gap: i32,
    undo_after: i32,
    content_end_off: i32,
    hint_fits: bool,
}

#[allow(clippy::too_many_arguments)]
fn edit_vertical(area_h: i32, bh: i32, spacing_xs: i32, spacing_sm: i32,
                 small_line_h: i32, label_pitch_normal: i32,
                 label_ink_bottom: i32,
                 rotate_cols: i32, crop_cols: i32, undo_cols: i32,
                 hint_h: i32) -> EditVertical {
    let bottom_off = area_h - 8;
    let crop_rows = (6 + crop_cols.max(1) - 1) / crop_cols.max(1);
    // Tier 1 compact: vertical gaps = spacing_xs,
    // label pitch from the measured label ink
    // bottom + spacing_xs/2 clearance (never the
    // bare small line height — see above). Tier 2
    // tight (narrow + 17, where the hint wraps to
    // 3 lines): gaps halve to spacing_xs/2, the
    // control row height drops by spacing_xs/2
    // and the header offset tightens by
    // spacing_xs — still token-derived, engaged
    // only when tier 1 still overflows.
    let build = |compact: i32| -> EditVertical {
        let xs = spacing_xs.max(0);
        let g = (xs / 2).max(1);
        let label_pitch_compact =
            small_line_h.max(label_ink_bottom.max(0) + g).max(1);
        let (start_off, label_pitch, row_bh, vgap, crop_gap, crop_after,
             slider_gap, slider_extra, gray_gap, apply_gap, undo_after) =
            if compact == 2 {
                (10 + bh + g - xs, label_pitch_compact,
                 (bh - g).max(1), g, g, g,
                 g, 0, g, g, g)
            } else if compact == 1 {
                (10 + bh + xs, label_pitch_compact, bh, xs, xs, xs,
                 xs, 0, xs, xs, xs)
            } else {
                (42, label_pitch_normal, bh, spacing_sm.max(0),
                 if crop_cols == 3 { 6 } else { xs },
                 if crop_cols == 3 { 10 } else { spacing_sm.max(0) },
                 8, 2, 8, 6,
                 if undo_cols == 2 && crop_cols == 3 { 10 }
                 else if undo_cols == 2 { spacing_sm.max(0) } else { 10 })
            };
        let bh = row_bh;
        let mut cy = start_off;
        // Rotate label + buttons.
        cy += label_pitch;
        cy += if rotate_cols == 2 { bh + vgap } else { 2 * (bh + vgap) };
        // Crop label + rows.
        cy += label_pitch;
        cy += crop_rows * bh + (crop_rows - 1) * crop_gap + crop_after;
        // Brightness / contrast label + slider rows.
        cy += 2 * (label_pitch + bh + slider_gap) + slider_extra;
        // Grayscale, Apply, Undo/Revert.
        cy += bh + gray_gap;
        cy += bh + apply_gap;
        cy += if undo_cols == 2 { bh + undo_after }
              else { 2 * bh + vgap + undo_after };
        // History label + hint.
        cy += label_pitch;
        let content_end_off = cy + hint_h.max(0);
        EditVertical { compact, start_off, label_pitch, bh, vgap, crop_gap,
                       crop_after, slider_gap, slider_extra, gray_gap,
                       apply_gap, undo_after, content_end_off,
                       hint_fits: content_end_off <= bottom_off }
    };
    let normal = build(0);
    if normal.hint_fits { return normal; }
    let compact = build(1);
    if compact.hint_fits { compact } else { build(2) }
}

/// Deepest label ink bottom (origin + ink_y +
/// ink_h, descenders included) over the Edit
/// panel's section labels (semibold small) and
/// their value labels (normal small, "Original"
/// is the deepest) — the measured floor the
/// compact label pitch must clear so no control
/// fill paints over a label. Painting and the
/// PHOTOS_LINES log share it.
fn edit_label_ink_bottom(ctx: &cairo::Context, m: &markhor_theme::Metrics) -> i32 {
    let bottom = |weight: markhor_render::Weight, text: &str| -> i32 {
        let (_, ink_y, _, ink_h, _, _, _) = markhor_render::text_ink(
            ctx, &m.font_family, m.small_font_size, weight, text);
        (ink_y + ink_h).ceil() as i32
    };
    ["Rotate", "Crop", "Brightness", "Contrast", "History"]
        .iter()
        .map(|s| bottom(markhor_render::Weight::Semibold, s))
        .chain(["Original", "+0", "0 edits"].iter()
            .map(|s| bottom(markhor_render::Weight::Normal, s)))
        .max()
        .unwrap_or(0)
}

fn photos_footer_geometry(sw: i32, col_w: i32, col2_w: i32, gap: i32,
                          field_height: i32, button_height: i32) -> (i32, i32) {
    let cols = if col_w + gap + col2_w <= sw - 24 { 2 } else { 1 };
    let rows = if cols == 2 { 2 } else { 4 };
    let content_h = field_height + gap
        + (rows - 1) * (button_height + gap) + button_height;
    (cols, content_h)
}

/// v0.0.188 Photos empty-state geometry. Audit:
/// the No Photos state used the fixed 600 px box
/// centred at (gx+w)/2 and Cannot display the
/// same box centred at area_w/2, so at narrow
/// widths both clipped past their pane (No
/// Photos at 700 wide: box 166..766 against the
/// 232..700 grid pane, over the sidebar and past
/// the window edge; Cannot display with Info +
/// Edit open at 700: box past both panels). The
/// centres were already the pane centres, so
/// default geometry is exact. Neighbour audit
/// at font_size 17 / narrow: the grid header's
/// search field kept an 80 px floor that pushed
/// it left over the title/sidebar at degenerate
/// widths and the measured Slideshow button was
/// unbounded; the sidebar row/field/button
/// widths (sw-16, sw-38, sw-24) could go
/// negative under a small sidebar token; the
/// viewer title/status bounds kept 40/60 px
/// floors that painted under their neighbours
/// when the derived bound was smaller, the
/// prev/next buttons ran past a panel-squeezed
/// image area, the Edit Done button's fixed
/// 64 px ellipsised its label at large text,
/// and the slider hit width (pw-88) could go
/// negative. Now the empty box is capped at
/// photos_empty_max_width and centred on its
/// pane, header controls bound inside the grid
/// pane, and neighbour widths clamp at 0.
/// Pure; PHOTOS_EMPTY logs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EmptyGeom {
    cx: i32,
    w: i32,
}

fn photos_empty_geom(px: i32, pw: i32,
                     m: &markhor_theme::Metrics) -> EmptyGeom {
    let pw = pw.max(0);
    EmptyGeom {
        cx: px + pw / 2,
        w: m.photos_empty_max_width.max(0).min(pw),
    }
}

/// Pane text width past a fixed inset, clamped
/// at 0 (was pw-inset, negative at degenerate
/// widths / small sidebar tokens).
fn pane_text_w(pw: i32, inset: i32) -> i32 {
    (pw - inset).max(0)
}

/// Grid-header controls (pure): the Slideshow
/// button keeps its measured width (122 floor)
/// and the search field its natural width, both
/// bounded inside the grid pane right of a
/// minimum title span (gx+80); the bound wins
/// at degenerate widths instead of the old
/// 80 px search floor pushing the field over
/// the title. Exact at default and narrow 700.
/// v0.0.198: at narrow 480 that bound left the
/// search field a 22 px sliver (17 px at
/// font_size 17, a "..." stub beside the
/// full-width Slideshow button, title
/// ellipsised to "Ph..."), so once the field
/// would fall below
/// photos_header_search_min_width the two
/// controls shrink proportionally inside the
/// pane instead (search 92 / Slideshow 52 at
/// 480, 95/49 at font_size 17; labels ellipsise
/// in-button, both reachable). Exact at every
/// width where the bounded layout already kept
/// the field usable. Returns
/// (show_w, search_w, search_x).
fn grid_header_controls(w: i32, gx: i32, show_natural: i32,
                        search_natural: i32,
                        m: &markhor_theme::Metrics) -> (i32, i32, i32) {
    let show_w = show_natural.max(0)
        .min(pane_text_w(w - 14 - 10 - (gx + 80), 0));
    let cap = pane_text_w(w - 14 - show_w - 10 - (gx + 80), 0);
    let search_w = search_natural.max(0).min(cap);
    if search_w >= m.photos_header_search_min_width.max(0) {
        return (show_w, search_w, w - 14 - show_w - 10 - search_w);
    }
    let avail = (w - 14 - (gx + 80)).max(0);
    let widths = markhor_appkit::bounded_button_row_gap(
        &[search_natural.max(0), show_natural.max(0)], avail, 10, m);
    let (search_w, show_w) = (widths[0], widths[1]);
    (show_w, search_w, w - 14 - show_w - 10 - search_w)
}

/// Viewer prev/next buttons (pure): 44 px at
/// the image area's edges, bounded inside it
/// when Info/Edit panels squeeze it (the next
/// button sat at area_w-60 unbounded, past the
/// panels / overlapping prev). Exact while
/// area_w >= 104. Returns (prev_w, next_x,
/// next_w).
fn viewer_nav_geom(area_w: i32) -> (i32, i32, i32) {
    let area_w = area_w.max(0);
    let prev_w = 44.min(pane_text_w(area_w, 16));
    let next_w = 44.min(pane_text_w(area_w, 16));
    let next_x = (area_w - 60).max(16).min(pane_text_w(area_w, next_w));
    (prev_w, next_x, next_w)
}

/// v0.0.109 grid header layout: (title max width,
/// items-label x) for the title at `gx`, the "N items"
/// label and the search field at `search_x`. Audit:
/// the title was painted unbounded by heading() and
/// the label sat at a fixed gx + 170, so a long album
/// name ran straight through the label (observed in
/// the v0.0.107 shots) and on into the search field.
/// Now the label keeps its gx + 170 home while the
/// title fits before it (short titles paint exactly
/// as before), shifts right past a longer title by
/// the spacing gap, and the title ellipsises into
/// the width left after reserving the measured label
/// plus gaps before the search field, so neither
/// ever overlaps the other or the field.
fn grid_header_layout(gx: i32, search_x: i32, title_w: f64, items_w: f64, gap: i32) -> (f64, f64) {
    // v0.0.160 narrow: when reserving the items
    // label would leave the title no readable box,
    // the label yields (bound 0 at the field) and
    // the title ellipsises into the whole span.
    // R146: at large text the title itself ("Photos"
    // at font 17) ellipsised to "Phot..." while the
    // items label kept its reserve. If the title fits
    // the whole span but not span-minus-items, the
    // label yields and the title paints whole.
    let span = (search_x - gap - gx) as f64;
    let reserve = if ((search_x - gx) as f64 - items_w - 2.0 * gap as f64) < 60.0
        || (title_w > span - items_w - gap as f64 && title_w <= span)
    {
        0.0
    } else { items_w + gap as f64 };
    let title_max = ((search_x - gap) as f64 - reserve - gx as f64).max(0.0);
    let shown_w = title_w.min(title_max);
    let items_x = if reserve == 0.0 {
        search_x as f64
    } else {
        ((gx + 170) as f64).max(gx as f64 + shown_w + gap as f64)
    };
    (title_max, items_x)
}

/// Load the history db (v1 path-keyed and v2 identity-keyed
/// files both load). A missing file is an empty db; a
/// present-but-unparseable file is `(empty, true)` so the
/// caller (save) can back the corrupt bytes up instead of
/// silently overwriting them.
fn load_history_db(file: &Path) -> (HistoryDb, bool) {
    let text = match std::fs::read_to_string(file) {
        Ok(t) => t,
        Err(_) => return (HistoryDb::default(), false),
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return (HistoryDb::default(), true);
    };
    let Some(photos) = v.get("photos").and_then(|p| p.as_object()) else {
        return (HistoryDb::default(), true);
    };
    let mut db = HistoryDb::default();
    for (key, arr) in photos {
        let mut entries = Vec::new();
        if let Some(arr) = arr.as_array() {
            for e in arr {
                let Some(summary) = e.get("summary").and_then(|s| s.as_str()) else { continue };
                entries.push(HistoryEntry {
                    ts: e.get("ts").and_then(|t| t.as_u64()).unwrap_or(0),
                    summary: summary.to_string(),
                    snapshot: e.get("snapshot").and_then(|s| s.as_str()).map(|s| s.to_string()),
                });
            }
        }
        db.photos.insert(key.clone(), entries);
    }
    if let Some(aliases) = v.get("aliases").and_then(|a| a.as_object()) {
        for (alias, primary) in aliases {
            if let Some(primary) = primary.as_str() {
                db.aliases.insert(alias.clone(), primary.to_string());
            }
        }
    }
    (db, false)
}

/// Entries-only view (tests / corrupt checks).
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
fn load_history_store(file: &Path) -> (HistoryStore, bool) {
    let (db, corrupt) = load_history_db(file);
    (db.photos, corrupt)
}

/// Save the db as v2; a corrupt existing file is first renamed
/// aside (`photos-history.json.corrupt-<secs>`) so its bytes
/// survive.
fn save_history_db(file: &Path, db: &HistoryDb) -> Result<(), String> {
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    if file.exists() && load_history_db(file).1 {
        let aside = file.with_extension(format!("json.corrupt-{}", now_secs()));
        if std::fs::rename(file, &aside).is_ok() {
            println!("PHOTOS_HISTORY_CORRUPT_BACKED_UP file={}", aside.to_string_lossy());
        }
    }
    let mut photos = serde_json::Map::new();
    for (key, entries) in &db.photos {
        let arr: Vec<serde_json::Value> = entries
            .iter()
            .map(|e| serde_json::json!({"ts": e.ts, "summary": e.summary, "snapshot": e.snapshot}))
            .collect();
        photos.insert(key.clone(), serde_json::Value::Array(arr));
    }
    let aliases: serde_json::Map<String, serde_json::Value> = db
        .aliases
        .iter()
        .map(|(a, p)| (a.clone(), serde_json::Value::String(p.clone())))
        .collect();
    let text = serde_json::to_string_pretty(
        &serde_json::json!({"version": 2, "photos": photos, "aliases": aliases}),
    )
    .map_err(|e| e.to_string())?;
    // R43: atomic — torn write lost the whole edit history.
    markhor_core::write_atomic(file, &text).map_err(|e| e.to_string())
}

/// Candidate keys for `path`, most specific first: identity,
/// content, legacy path.
fn candidate_keys(path: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(id) = identity_key(path) {
        out.push(id);
    }
    if let Some(content) = content_key(path) {
        out.push(content);
    }
    out.push(history_key(path));
    out
}

/// Resolve the primary key for `path` in `db`, migrating a
/// legacy path-keyed record to the identity key and recording
/// aliases for the photo's current identity/content/path.
/// Returns (key, changed) — `changed` means the caller should
/// persist. With `create=false` and no record anywhere, the
/// key is still the would-be primary (identity if stat-able)
/// but nothing is inserted.
fn resolve_history_key(db: &mut HistoryDb, path: &Path, create: bool) -> (String, bool) {
    let candidates = candidate_keys(path);
    let identity = identity_key(path);
    // Find an existing record: direct key first (in candidate
    // order), then through an alias.
    let mut found: Option<String> = None;
    for cand in &candidates {
        if db.photos.contains_key(cand) {
            found = Some(cand.clone());
            break;
        }
    }
    if found.is_none() {
        for cand in &candidates {
            if let Some(primary) = db.aliases.get(cand) {
                if db.photos.contains_key(primary) {
                    found = Some(primary.clone());
                    break;
                }
            }
        }
    }
    let mut changed = false;
    let key = match found {
        Some(existing) => {
            // Migrate a legacy path key to the identity key so
            // future renames hit directly. A record found via
            // content/alias under another identity (a copy)
            // keeps its primary: copies share one lineage.
            if let Some(id) = &identity {
                if existing == history_key(path) && existing != *id && !db.photos.contains_key(id) {
                    let entries = db.photos.remove(&existing).unwrap_or_default();
                    db.photos.insert(id.clone(), entries);
                    changed = true;
                    println!("PHOTOS_HISTORY_MIGRATED path={} key={}", path.to_string_lossy(), id);
                    id.clone()
                } else {
                    existing
                }
            } else {
                existing
            }
        }
        None => identity.clone().unwrap_or_else(|| history_key(path)),
    };
    if create || db.photos.contains_key(&key) {
        // Record aliases for the current state of the file so
        // the next lookup survives rename/move/copy. The
        // content alias is the post-edit bytes when called
        // from push/undo/annotate, which is exactly the state
        // a later copy would carry.
        for cand in &candidates {
            if cand != &key && db.aliases.get(cand) != Some(&key) {
                db.aliases.insert(cand.clone(), key.clone());
                changed = true;
            }
        }
    }
    (key, changed)
}

fn history_entries(file: &Path, path: &Path) -> Vec<HistoryEntry> {
    let (mut db, _) = load_history_db(file);
    let (key, changed) = resolve_history_key(&mut db, path, false);
    if changed {
        // Persist the migration/aliases so the next lookup is
        // direct; a read must not fail because the store is
        // unwritable, so this is best-effort.
        let _ = save_history_db(file, &db);
    }
    db.photos.get(&key).cloned().unwrap_or_default()
}

/// Append an entry, pruning beyond HISTORY_CAP (deleting pruned
/// snapshot files). Returns the photo's entry count. Called
/// AFTER the edit is applied, so the content alias recorded
/// is the post-edit bytes.
fn push_history(file: &Path, snap_dir: &Path, path: &Path, entry: HistoryEntry) -> Result<usize, String> {
    let (mut db, _) = load_history_db(file);
    let (key, _) = resolve_history_key(&mut db, path, true);
    let entries = db.photos.entry(key).or_default();
    entries.push(entry);
    while entries.len() > HISTORY_CAP {
        let old = entries.remove(0);
        if let Some(snap) = old.snapshot {
            let _ = std::fs::remove_file(snap_dir.join(snap));
        }
    }
    let n = entries.len();
    save_history_db(file, &db)?;
    Ok(n)
}

/// Copy `path` into the snapshot dir; returns the snapshot file
/// name. Name carries the photo identity hash + a nanosecond
/// stamp so snapshots never collide.
fn take_snapshot(snap_dir: &Path, path: &Path) -> Result<String, String> {
    std::fs::create_dir_all(snap_dir).map_err(|e| e.to_string())?;
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let id = identity_key(path).unwrap_or_else(|| history_key(path));
    let name = format!("{:016x}-{}-{}", fnv1a64(id.as_bytes()), nanos, std::process::id());
    copy_clean(path, &snap_dir.join(&name)).map_err(|e| e.to_string())?;
    Ok(name)
}

/// Undo the last recorded edit of `path`: restore its pre-apply
/// snapshot byte-for-byte and pop the entry. Fails honestly when
/// there is nothing undoable or the snapshot file is gone (the
/// entry is kept in that case, so the record is not lost).
fn undo_last_edit(file: &Path, snap_dir: &Path, path: &Path) -> Result<HistoryEntry, String> {
    let (mut db, _) = load_history_db(file);
    let (key, _) = resolve_history_key(&mut db, path, false);
    let entries = db.photos.get_mut(&key).filter(|e| !e.is_empty()).ok_or("no edits to undo")?;
    let last = entries.last().unwrap().clone();
    let snap = last.snapshot.clone().ok_or("nothing to undo (last entry is an annotation)")?;
    let snap_path = snap_dir.join(&snap);
    if !snap_path.exists() {
        return Err("undo snapshot is missing".to_string());
    }
    replace_with_copy(&snap_path, path).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&snap_path);
    entries.pop();
    // The restored bytes are the new current content: alias
    // them so a copy of the restored photo finds the history.
    let (key2, _) = resolve_history_key(&mut db, path, true);
    debug_assert_eq!(key, key2);
    save_history_db(file, &db)?;
    Ok(last)
}

/// Clear a photo's history (deleting snapshots) leaving one
/// annotation entry, e.g. after Revert. Returns entries cleared.
fn annotate_history_cleared(file: &Path, snap_dir: &Path, path: &Path, note: &str) -> Result<usize, String> {
    let (mut db, _) = load_history_db(file);
    let (key, _) = resolve_history_key(&mut db, path, true);
    let old = db.photos.remove(&key).unwrap_or_default();
    let cleared = old.len();
    for e in &old {
        if let Some(snap) = &e.snapshot {
            let _ = std::fs::remove_file(snap_dir.join(snap));
        }
    }
    db.photos.insert(key, vec![HistoryEntry { ts: now_secs(), summary: note.to_string(), snapshot: None }]);
    save_history_db(file, &db)?;
    Ok(cleared)
}

/// Run one recorded edit: revert backup (first original wins),
/// pre-apply snapshot, the edit itself, then the history entry.
/// If the edit fails the snapshot is discarded and nothing is
/// recorded; if the snapshot cannot be taken the edit is not
/// attempted, so an applied edit is always undoable. Returns the
/// photo's history entry count.
fn perform_recorded_edit(path: &Path, summary: &str, edit: impl FnOnce() -> Result<(), String>) -> Result<usize, String> {
    let backup_before = ensure_backup(path)?;
    let snap_dir = history_snapshot_dir();
    let snap = take_snapshot(&snap_dir, path).map_err(|e| format!("could not snapshot before edit: {}", e))?;
    match edit() {
        Ok(()) => {
            // The edit pipeline replaces the file (ImageMagick
            // writes a new inode), so the identity-keyed revert
            // backup taken above is named for the PRE-edit
            // identity. Re-key it to the post-edit identity or
            // Revert would orphan it (history itself survives
            // via the content alias push_history records).
            let backup_after = backup_path(path);
            if backup_before != backup_after && backup_before.exists() {
                if backup_after.exists() {
                    // A backup already keyed to this identity
                    // is the earlier original; it wins.
                    let _ = std::fs::remove_file(&backup_before);
                } else {
                    let _ = std::fs::rename(&backup_before, &backup_after);
                }
            }
            let entry = HistoryEntry { ts: now_secs(), summary: summary.to_string(), snapshot: Some(snap.clone()) };
            match push_history(&history_file(), &snap_dir, path, entry) {
                Ok(n) => {
                    println!("PHOTOS_HISTORY_RECORDED path={} entries={} summary={}", path.to_string_lossy(), n, summary);
                    Ok(n)
                }
                Err(e) => {
                    let _ = std::fs::remove_file(snap_dir.join(&snap));
                    println!("PHOTOS_HISTORY_FAIL path={} error={}", path.to_string_lossy(), e);
                    Err(format!("edit applied but history could not be recorded: {}", e))
                }
            }
        }
        Err(e) => {
            let _ = std::fs::remove_file(snap_dir.join(&snap));
            Err(e)
        }
    }
}

/// Revert to the original backup and annotate the history: prior
/// entries/snapshots are cleared (the file no longer matches
/// them) and one "Reverted to original" entry remains.
fn revert_with_history(path: &Path) -> Result<usize, String> {
    revert_file(path)?;
    annotate_history_cleared(&history_file(), &history_snapshot_dir(), path, "Reverted to original")
}

/// `convert` operation args for a free-form exact-rect crop plus
/// the other pending adjustments, in one invocation (crop in the
/// displayed/original orientation first, then rotate — the rect
/// the user dragged is on the unrotated image). Pure.
fn free_crop_args(crop_px: Option<(u32, u32, u32, u32)>, rotate: i32, brightness: i32, contrast: i32, gray: bool, ext: &str) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    if let Some((x, y, w, h)) = crop_px {
        args.push("-crop".to_string());
        args.push(format!("{}x{}+{}+{}", w, h, x, y));
        args.push("+repage".to_string());
    }
    let rotate = rotate.rem_euclid(360);
    if rotate != 0 {
        args.push("-rotate".to_string());
        args.push(rotate.to_string());
    }
    let brightness = brightness.clamp(-100, 100);
    let contrast = contrast.clamp(-100, 100);
    if brightness != 0 || contrast != 0 {
        args.push("-brightness-contrast".to_string());
        args.push(format!("{}x{}", brightness, contrast));
    }
    if gray {
        args.push("-colorspace".to_string());
        args.push("Gray".to_string());
    }
    if ext == "jpg" || ext == "jpeg" {
        args.push("-quality".to_string());
        args.push("92".to_string());
    }
    args
}

/// Apply a free-form crop edit in place, format-preserving, with
/// the same temp-file-then-rename pattern as markhor-appkit image_edit
/// (which has no exact-rect crop, hence this local version).
fn apply_free_crop_edit(path: &Path, crop_px: Option<(u32, u32, u32, u32)>, rotate: i32, brightness: i32, contrast: i32, gray: bool) -> Result<(), String> {
    const EXTS_OK: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif"];
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !EXTS_OK.contains(&ext.as_str()) {
        return Err(format!("unsupported image format{} (supported: {})", if ext.is_empty() { String::new() } else { format!(" .{}", ext) }, EXTS_OK.join(", ")));
    }
    if let Some((_, _, w, h)) = crop_px {
        if w == 0 || h == 0 {
            return Err("crop rectangle is empty".to_string());
        }
    }
    let args = free_crop_args(crop_px, rotate, brightness, contrast, gray, &ext);
    if args.is_empty() || (args.len() == 2 && args[0] == "-quality") {
        return Err("nothing to apply".to_string());
    }
    let stem = path.file_stem().map(|s| s.to_string_lossy().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "image".to_string());
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let tmp_name = format!(".{}.nxedit-{}-{}.{}", stem, std::process::id(), nanos, path.extension().map(|e| e.to_string_lossy().to_string()).unwrap_or_default());
    let tmp = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    };
    let output = std::process::Command::new("convert").arg("--").arg(path).args(&args).arg(&tmp).output();
    let output = match output {
        Ok(o) => o,
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            return Err(format!("could not run ImageMagick convert: {}", e));
        }
    };
    if !output.status.success() {
        let _ = std::fs::remove_file(&tmp);
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() { format!("ImageMagick convert failed ({})", output.status) } else { format!("ImageMagick convert failed: {}", stderr.chars().take(300).collect::<String>()) });
    }
    if std::fs::metadata(&tmp).map(|m| m.len()).unwrap_or(0) == 0 {
        let _ = std::fs::remove_file(&tmp);
        return Err("ImageMagick convert produced no output".to_string());
    }
    if let Ok(meta) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&tmp, meta.permissions());
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("could not replace {}: {}", path.display(), e));
    }
    Ok(())
}

/// First free `dir/name`, uniquified BEFORE the extension
/// ("photo 2.jpg"). The old shape appended after it
/// ("photo.jpg 2") — the import/restore landed with no
/// image extension and was invisible in Photos itself.
/// Dangling symlinks count as taken (never written through).
fn unique_photo_target(dir: &Path, name: &str) -> PathBuf {
    let taken = |p: &PathBuf| std::fs::symlink_metadata(p).is_ok();
    let first = dir.join(name);
    if !taken(&first) {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) if !s.is_empty() => (s.to_string(), format!(".{}", e)),
        _ => (name.to_string(), String::new()),
    };
    let mut i = 2;
    loop {
        let cand = dir.join(format!("{} {}{}", stem, i, ext));
        if !taken(&cand) {
            return cand;
        }
        i += 1;
    }
}

/// R160: copy that leaves no partial destination on
/// failure (disk full mid-import left a truncated photo
/// in Pictures that looked imported; restore left one
/// beside the still-trashed original). Destination is
/// always a fresh unique target at call sites.
fn copy_clean(src: &Path, dst: &Path) -> std::io::Result<u64> {
    match std::fs::copy(src, dst) {
        Ok(n) => Ok(n),
        Err(e) => {
            let _ = std::fs::remove_file(dst);
            Err(e)
        }
    }
}

/// R191: replace an EXISTING photo with a copy of `src`
/// atomically (temp sibling + rename). Revert/undo used
/// fs::copy over the original: a mid-copy failure
/// (disk full) truncated the photo itself, and the
/// backup was the only copy left.
fn replace_with_copy(src: &Path, dst: &Path) -> std::io::Result<()> {
    let tmp = dst.with_extension(format!(
        "markhor-tmp-{}", std::process::id()));
    copy_clean(src, &tmp)?;
    match std::fs::rename(&tmp, dst) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// Copy every image in `src` (non-recursive) into ~/Pictures.
fn import_folder(src: &PathBuf) -> usize {
    let dest = markhor_core::home_dir().join("Pictures");
    let _ = std::fs::create_dir_all(&dest);
    let mut n = 0;
    if let Ok(rd) = std::fs::read_dir(src) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() && p.extension().map(|x| EXTS.contains(&x.to_string_lossy().to_lowercase().as_str())).unwrap_or(false) {
                if let Some(name) = p.file_name() {
                    let target = if dest.join(name) == p {
                        p.clone()
                    } else {
                        unique_photo_target(&dest, &name.to_string_lossy())
                    };
                    if target != p && copy_clean(&p, &target).is_ok() {
                        n += 1;
                    }
                }
            }
        }
    }
    println!("PHOTOS_IMPORTED count={} from={}", n, src.to_string_lossy());
    n
}

/// Import worker: copy images with progress + cancel
/// (Phase 5 §5.3). Returns (copied, total, cancelled).
fn import_folder_progress(src: &PathBuf,
    progress: &std::sync::Arc<std::sync::Mutex<(usize, usize)>>,
    cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>) -> (usize, usize, bool) {
    let dest = markhor_core::home_dir().join("Pictures");
    let _ = std::fs::create_dir_all(&dest);
    let mut files: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(src) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() && p.extension()
                .map(|x| EXTS.contains(&x.to_string_lossy().to_lowercase().as_str()))
                .unwrap_or(false) {
                files.push(p);
            }
        }
    }
    files.sort();
    let total = files.len();
    *progress.lock().unwrap() = (0, total);
    let mut n = 0;
    for p in &files {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return (n, total, true);
        }
        if let Some(name) = p.file_name() {
            let target = if dest.join(name) == *p {
                p.clone()
            } else {
                unique_photo_target(&dest, &name.to_string_lossy())
            };
            if target != *p && copy_clean(p, &target).is_ok() {
                n += 1;
            }
        }
        progress.lock().unwrap().0 = n;
    }
    (n, total, false)
}

fn trash_files_dir() -> PathBuf {
    markhor_core::trash_dir().join("files")
}
fn trash_info_dir() -> PathBuf {
    markhor_core::trash_dir().join("info")
}

/// Images currently in Recently Deleted (system Trash).
fn trashed_photos() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(trash_files_dir()) {
        for e in rd.flatten() {
            let p = e.path();
            if p.is_file() && p.extension()
                .map(|x| EXTS.contains(&x.to_string_lossy().to_lowercase().as_str()))
                .unwrap_or(false) {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// Original path recorded in a .trashinfo file.
fn trash_original(trashed: &PathBuf) -> Option<PathBuf> {
    let name = trashed.file_name()?.to_string_lossy().to_string();
    let text = std::fs::read_to_string(
        trash_info_dir().join(format!("{}.trashinfo", name))).ok()?;
    text.lines().find_map(|l| l.strip_prefix("Path="))
        .map(|p| markhor_core::trash_path_decode(p.trim()))
}

/// Restore a trashed photo to its original folder
/// (unique name if occupied). Returns the restored path.
fn restore_trashed(trashed: &PathBuf) -> Result<PathBuf, String> {
    let original = trash_original(trashed)
        .ok_or_else(|| "No restore record for this item".to_string())?;
    let dir = original.parent().map(|d| d.to_path_buf())
        .unwrap_or_else(|| markhor_core::home_dir().join("Pictures"));
    let _ = std::fs::create_dir_all(&dir);
    let name = original.file_name().map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "photo".into());
    let target = unique_photo_target(&dir, &name);
    std::fs::rename(trashed, &target)
        .or_else(|_| copy_clean(trashed, &target)
            .map(|_| ()).and_then(|_| std::fs::remove_file(trashed)))
        .map_err(|e| format!("Restore failed: {}", e))?;
    let info_name = trashed.file_name().map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let _ = std::fs::remove_file(
        trash_info_dir().join(format!("{}.trashinfo", info_name)));
    Ok(target)
}

/// EXIF lines via ImageMagick identify (worker thread).
fn exif_lines(path: &PathBuf) -> Vec<String> {
    let fmt = "%[EXIF:Make]|%[EXIF:Model]|%[EXIF:DateTimeOriginal]|%[EXIF:ISOSpeedRatings]|%[EXIF:FNumber]|%[EXIF:ExposureTime]|%[EXIF:FocalLength]|%[EXIF:GPSLatitude]|%[EXIF:GPSLongitude]";
    let out = std::process::Command::new("identify")
        .args(["-format", fmt, "--"]).arg(path).output();
    let Ok(out) = out else { return Vec::new() };
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let parts: Vec<&str> = text.split('|').collect();
    let labels = ["Camera make", "Camera", "Taken", "ISO", "Aperture",
                  "Exposure", "Focal length", "GPS lat", "GPS lon"];
    let mut lines = Vec::new();
    for (label, value) in labels.iter().zip(parts.iter()) {
        let v = value.trim();
        if !v.is_empty() {
            lines.push(format!("{}: {}", label, v));
        }
    }
    lines
}

/// 32-bin luminance histogram of a decoded surface.
fn histogram_bins(img: &cairo::ImageSurface) -> [u32; 32] {
    let mut bins = [0u32; 32];
    let (w, h) = (img.width(), img.height());
    if w <= 0 || h <= 0 { return bins; }
    let stride = img.stride() as usize;
    // data() needs &mut in cairo-rs; clone via a copy.
    let mut copy = match cairo::ImageSurface::create(cairo::Format::ARgb32, w, h) {
        Ok(c) => c,
        Err(_) => return bins,
    };
    {
        if let Ok(ctx) = cairo::Context::new(&copy) {
            let _ = ctx.set_source_surface(img, 0.0, 0.0);
            let _ = ctx.paint();
        }
    }
    copy.flush();
    if let Ok(data) = copy.data() {
        let step = ((w * h) / 20000).max(1) as usize;
        let mut i = 0usize;
        while i < (w * h) as usize {
            let (x, y) = (i % w as usize, i / w as usize);
            let px = y * stride + x * 4;
            if px + 2 < data.len() {
                // ARGB32 little-endian: B,G,R,A
                let lum = (data[px + 2] as u32 * 3 + data[px + 1] as u32 * 6
                    + data[px] as u32) / 10;
                bins[(lum / 8).min(31) as usize] += 1;
            }
            i += step;
        }
    }
    bins
}

/// Image files named on the command line (desktop entry %F /
/// Files double-click, 2026-12-30: Music could not be opened
/// from Files and Photos had no file-arg path at all).
/// Existing files with a supported extension only; flags and
/// folders are not photos (a folder arg is handled by caller).
fn arg_photos(args: &[String]) -> Vec<PathBuf> {
    args.iter().skip(1)
        .filter(|a| !a.starts_with('-'))
        .map(PathBuf::from)
        .filter(|p| p.is_file()
            && p.extension().map(|e| EXTS.contains(&e.to_string_lossy().to_lowercase().as_str())).unwrap_or(false))
        .collect()
}

fn scan_folder(dir: &PathBuf, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 4 {
        return;
    }
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            // Never follow symlinked folders: a link to a
            // parent duplicated the library per level, a
            // link to / scanned the disk (R15 Music class).
            let is_real_dir = std::fs::symlink_metadata(&p)
                .map(|m| m.file_type().is_dir())
                .unwrap_or(false);
            if is_real_dir {
                scan_folder(&p, out, depth + 1);
            } else if p.extension().map(|e| EXTS.contains(&e.to_string_lossy().to_lowercase().as_str())).unwrap_or(false) {
                out.push(p);
            }
        }
    }
}

fn load_image(path: &PathBuf, px: i32) -> Option<cairo::ImageSurface> {
    markhor_appkit::load_image_cached(path, px)
}

/// An in-progress pointer drag in the Edit panel.
enum Drag {
    Slider { contrast: bool },
    Crop { handle: CropHandle, start: CropRect, start_x: i32, start_y: i32, img: (f64, f64, f64, f64), min_w: f64, min_h: f64, rotate: i32, sub: CropRect },
    /// Dragging out a brand-new free rect from `anchor` (fractions);
    /// only materialises after a 4px movement, so a plain click on
    /// the image changes nothing.
    NewCrop { anchor: (f64, f64), start_x: i32, start_y: i32, img: (f64, f64, f64, f64), min_w: f64, min_h: f64, active: bool, rotate: i32, sub: CropRect },
}


/// Viewer toolbar geometry (v0.0.31 T11): equal square icon
/// buttons, one row, vertically centred title/count beside
/// them. (x, icon, action, tooltip, active)
const TB_BTN: i32 = 36;
const TB_GAP: i32 = 8;
const TB_Y: i32 = 12;
const TB_ACTIONS: [&str; 6] = ["favourite", "edit-photo", "rotate", "info", "slideshow", "preview"];

fn viewer_toolbar(w: i32, btn: i32, gap: i32, fav: bool, edit_open: bool, show_info: bool, slideshow: bool) -> Vec<(i32, &'static str, &'static str, String, bool)> {
    // v0.0.202: btn/gap come from the bounded
    // lines geometry (36/8 exact, proportionally
    // shrunk at narrow so title/count reserve
    // photos_viewer_text_min_width).
    let total = 6 * btn + 5 * gap;
    let x0 = w - 14 - total;
    let items: [(&str, &str, String, bool); 6] = [
        ("star", "favourite", if fav { "Remove from Favourites".into() } else { "Add to Favourites".into() }, fav),
        ("sliders", "edit-photo", "Edit".into(), edit_open),
        ("rotate", "rotate", "Rotate".into(), false),
        ("info", "info", "Info (Cmd+I)".into(), show_info),
        (
            if slideshow { "stop" } else { "play" },
            "slideshow",
            if slideshow { "Stop Show (Space)".into() } else { "Slideshow (Space)".into() },
            slideshow,
        ),
        ("eye", "preview", "Open in Preview".into(), false),
    ];
    items
        .into_iter()
        .enumerate()
        .map(|(i, (icon, action, tip, active))| (x0 + i as i32 * (btn + gap), icon, action, tip, active))
        .collect()
}

/// Draw one toolbar icon centred in (cx, cy) at `size`.
/// Vendored Lucide glyphs where they exist (sliders-horizontal,
/// info, eye — verified in assets/glyphs/lucide); star / rotate
/// / play / stop have no vendored glyph, so they are drawn as
/// vector shapes in the same stroke style. Never text/emoji.
fn draw_toolbar_icon(glyphs: &mut markhor_render::GlyphCache, ctx: &cairo::Context, icon: &str, cx: f64, cy: f64, size: f64, col: markhor_theme::Rgba, filled: bool) {
    let glyph = match icon {
        "sliders" => Some("lucide:sliders-horizontal"),
        "info" => Some("lucide:info"),
        "eye" => Some("lucide:eye"),
        _ => None,
    };
    if let Some(g) = glyph {
        if glyphs.draw(ctx, g, cx - size / 2.0, cy - size / 2.0, size, col) {
            return;
        }
    }
    markhor_render::set(ctx, col);
    ctx.set_line_width(1.7);
    ctx.set_line_cap(cairo::LineCap::Round);
    ctx.set_line_join(cairo::LineJoin::Round);
    let r = size / 2.0;
    match icon {
        "star" => {
            ctx.new_path();
            for i in 0..10 {
                let ang = -std::f64::consts::FRAC_PI_2 + i as f64 * std::f64::consts::PI / 5.0;
                let rad = if i % 2 == 0 { r } else { r * 0.45 };
                let (x, y) = (cx + rad * ang.cos(), cy + rad * ang.sin());
                if i == 0 { ctx.move_to(x, y); } else { ctx.line_to(x, y); }
            }
            ctx.close_path();
            if filled { let _ = ctx.fill(); } else { let _ = ctx.stroke(); }
        }
        "rotate" => {
            ctx.new_path();
            ctx.arc(cx, cy, r * 0.82, -0.4, std::f64::consts::TAU - 1.1);
            let _ = ctx.stroke();
            // Arrowhead at the arc's open end (top right).
            let a = -0.4f64;
            let (ex, ey) = (cx + r * 0.82 * a.cos(), cy + r * 0.82 * a.sin());
            ctx.new_path();
            ctx.move_to(ex + 1.0, ey - r * 0.55);
            ctx.line_to(ex + r * 0.15, ey + r * 0.1);
            ctx.line_to(ex - r * 0.55, ey - r * 0.05);
            let _ = ctx.stroke();
        }
        "play" => {
            ctx.new_path();
            ctx.move_to(cx - r * 0.55, cy - r * 0.8);
            ctx.line_to(cx + r * 0.85, cy);
            ctx.line_to(cx - r * 0.55, cy + r * 0.8);
            ctx.close_path();
            let _ = ctx.fill();
        }
        "stop" => {
            markhor_render::fill_rounded(ctx, cx - r * 0.62, cy - r * 0.62, r * 1.24, r * 1.24, 2.5, col);
        }
        // Fallbacks if a vendored glyph is missing at runtime.
        "info" => {
            ctx.new_path();
            ctx.arc(cx, cy, r * 0.85, 0.0, std::f64::consts::TAU);
            let _ = ctx.stroke();
            ctx.new_path();
            ctx.move_to(cx, cy - r * 0.15);
            ctx.line_to(cx, cy + r * 0.5);
            let _ = ctx.stroke();
            ctx.new_path();
            ctx.arc(cx, cy - r * 0.45, 1.1, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
        }
        "eye" => {
            ctx.new_path();
            ctx.move_to(cx - r, cy);
            ctx.curve_to(cx - r * 0.4, cy - r * 0.95, cx + r * 0.4, cy - r * 0.95, cx + r, cy);
            ctx.curve_to(cx + r * 0.4, cy + r * 0.95, cx - r * 0.4, cy + r * 0.95, cx - r, cy);
            let _ = ctx.stroke();
            ctx.new_path();
            ctx.arc(cx, cy, r * 0.38, 0.0, std::f64::consts::TAU);
            let _ = ctx.stroke();
        }
        _ => {
            // sliders fallback: three lines with knobs
            for (i, kx) in [-0.35f64, 0.4, -0.1].iter().enumerate() {
                let y = cy + (i as f64 - 1.0) * r * 0.75;
                ctx.new_path();
                ctx.move_to(cx - r, y);
                ctx.line_to(cx + r, y);
                let _ = ctx.stroke();
                ctx.new_path();
                ctx.arc(cx + kx * r, y, r * 0.24, 0.0, std::f64::consts::TAU);
                let _ = ctx.fill();
            }
        }
    }
}

struct Photos {
    conn: markhor_appkit::Conn,
    win: Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    glyphs: markhor_render::GlyphCache,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    /// Viewer-toolbar action under the pointer (tooltip, T11).
    hover_tip: Option<String>,
    folders: Vec<PathBuf>,
    filter: Option<PathBuf>, // None = whole library
    albums: Vec<Album>,
    favourites: Vec<PathBuf>,
    album_view: Option<usize>,
    fav_view: bool,
    trash_view: bool,
    trash_count: usize,
    import_job: Option<(
        std::sync::Arc<std::sync::Mutex<(usize, usize)>>,
        std::sync::Arc<std::sync::atomic::AtomicBool>,
        std::sync::mpsc::Receiver<(usize, usize, bool)>,
    )>,
    exif_cache: std::collections::HashMap<PathBuf, Vec<String>>,
    exif_rx: Option<std::sync::mpsc::Receiver<(PathBuf, Vec<String>)>>,
    exif_tx: Option<std::sync::mpsc::Sender<(PathBuf, Vec<String>)>>,
    exif_pending: std::collections::HashSet<PathBuf>,
    confirm_delete: Option<PathBuf>,
    photos: Vec<PathBuf>,
    viewing: Option<usize>,
    actual_size: bool,
    zoom: f64, // viewer zoom factor over fit (1 = fit)
    show_info: bool,
    // Basic editing (v0.0.24): Edit panel + pending (unapplied)
    // edit state, reset when the panel opens or the photo changes.
    edit_open: bool,
    pend_rotate: i32,
    pend_crop: Option<(u32, u32)>,
    pend_crop_rect: Option<CropRect>, // free-form crop (fractions)
    pend_crop_label: String,
    pend_brightness: i32,
    pend_contrast: i32,
    pend_gray: bool,
    last_img_rect: Option<(f64, f64, f64, f64)>, // displayed (preview) image rect
    last_base_dims: (i32, i32), // untransformed preview surface dims
    drag: Option<Drag>,
    // Slider hit rects as last drawn (drag geometry), and the
    // viewed photo's history entries (refreshed when stale).
    brightness_slider_rect: Option<(i32, i32, i32, i32)>,
    contrast_slider_rect: Option<(i32, i32, i32, i32)>,
    history_entries: Vec<HistoryEntry>,
    history_for: Option<PathBuf>,
    /// v0.0.103 History list scroll (row units), its
    /// thumb drag, the last-painted list geometry and
    /// max offset, and when it last scrolled
    /// (when-scrolling bar).
    hist_scroll: i32,
    hist_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    hist_list_x: i32,
    /// v0.0.161 last-painted Edit panel width, so
    /// the crop-drag press bound shares the painted
    /// (possibly widened/capped) panel geometry.
    edit_panel_w: i32,
    hist_list_w: i32,
    hist_list_y: i32,
    hist_visible: i32,
    hist_max: i32,
    last_hist_scroll: std::time::Instant,
    /// v0.0.107 Albums sidebar list scroll (pixel
    /// units), its thumb drag, the last-painted list
    /// geometry and max offset, and when it last
    /// scrolled (when-scrolling bar).
    album_scroll: i32,
    album_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    album_list_y: i32,
    album_view_h: i32,
    album_max: i32,
    last_album_scroll: std::time::Instant,
    /// v0.0.109 last logged grid-header layout, so the
    /// header geometry logs once per change, not per
    /// repaint.
    header_log: String,
    /// v0.0.160 last logged photos-lines geometries.
    lines_log: Vec<String>,
    /// v0.0.188 deduped empty-state geometry log.
    empty_log: String,
    slideshow: bool,
    slide_at: std::time::Instant,
    scroll: i32,
    scroll_target: i32,
    last_scroll: std::time::Instant,
    sb_max: i32,
    /// v0.0.65 scrollbar as last drawn (track_x, track_y,
    /// track_h, thumb_y, thumb_h) + thumb drag in progress
    /// (grab offset, track_y, track_h, thumb_h). Photos drew
    /// a thumb with no track click and no drag before.
    sb_geom: Option<(i32, i32, i32, i32, i32)>,
    sb_drag: Option<(i32, i32, i32, i32)>,
    mem_cache: std::collections::HashMap<(PathBuf, i32), Option<cairo::ImageSurface>>,
    /// S13-171 async thumbnails: worker queue, completions,
    /// in-flight set, and a generation the grid node hashes
    /// so finished thumbnails actually repaint.
    thumb_tx: std::sync::mpsc::Sender<PathBuf>,
    thumb_rx: std::sync::mpsc::Receiver<(PathBuf, bool)>,
    thumb_pending: std::collections::HashSet<PathBuf>,
    thumb_gen: u64,
    /// Live-preview cache (v0.0.27 adjustments, v0.0.30
    /// rotate/crop): (path, pending-state key, preview
    /// surface). One entry; rebuilt when the pending state
    /// changes, dropped with the panel.
    preview_cache: Option<(PathBuf, String, cairo::ImageSurface)>,
    preview_marker: String,
    f_folder: String,
    f_folder_c: usize,
    f_search: String,
    f_search_c: usize,
    focus: u8, // 0 none, 1 folder/album field, 2 search
    edit_anchor: Option<usize>,
    clip: markhor_appkit::Clipboard,
    status: String,
    // Item I1/I3: context menu + its target photo.
    menu: markhor_appkit::ContextMenu,
    menu_photo: Option<usize>,
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
    /// v0.0.229 open panel (Import / Add Folder) — the
    /// sidebar field is album-name only now; no raw
    /// folder path is typed anywhere in Photos.
    panel: Option<markhor_appkit::OpenPanel>,
    panel_purpose: u8, // 0 import, 1 add folder
    /// R7 XDND drop target (drag photos/folders onto Photos).
    drop_target: markhor_appkit::xdnd::DropTarget,
    panel_log: String,
    hits_log: String,
}

impl Photos {
    fn save(&self) {
        save_store(&self.albums, &self.favourites);
    }

    fn poll_workers(&mut self) {
        if let Some((_, _, rx)) = &self.import_job {
            if let Ok((n, total, cancelled)) = rx.try_recv() {
                self.import_job = None;
                self.status = if cancelled {
                    format!("Import cancelled \u{2014} {} of {} copied", n, total)
                } else {
                    format!("Imported {} to ~/Pictures", markhor_core::count_noun(n, "photo", "photos"))
                };
                println!("PHOTOS_IMPORTED count={} total={} cancelled={}", n, total, cancelled);
                self.album_view = None;
                self.fav_view = false;
                self.trash_view = false;
                self.filter = None;
                self.rescan();
                self.draw();
            }
        }
        let mut exif_changed = false;
        if let Some(rx) = &self.exif_rx {
            while let Ok((path, lines)) = rx.try_recv() {
                self.exif_pending.remove(&path);
                self.exif_cache.insert(path, lines);
                exif_changed = true;
            }
        }
        if exif_changed {
            self.draw();
        }
    }

    fn ensure_exif(&mut self, path: &PathBuf) {
        if self.exif_cache.contains_key(path) || self.exif_pending.contains(path) {
            return;
        }
        self.exif_pending.insert(path.clone());
        if self.exif_tx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel();
            self.exif_tx = Some(tx);
            self.exif_rx = Some(rx);
        }
        let tx = self.exif_tx.as_ref().unwrap().clone();
        let path2 = path.clone();
        std::thread::spawn(move || {
            let lines = exif_lines(&path2);
            let _ = tx.send((path2, lines));
        });
    }

    fn rescan(&mut self) {
        let mut out = Vec::new();
        if self.trash_view {
            out = trashed_photos();
        } else if let Some(i) = self.album_view {
            if let Some(a) = self.albums.get(i) {
                out = a.photos.iter().filter(|p| p.exists()).cloned().collect();
            }
        } else if self.fav_view {
            out = self.favourites.iter().filter(|p| p.exists()).cloned().collect();
        } else {
            match &self.filter {
                None => {
                    for f in &self.folders {
                        scan_folder(f, &mut out, 0);
                    }
                }
                Some(f) => scan_folder(f, &mut out, 0),
            }
            out.sort();
            out.dedup();
        }
        let q = self.f_search.trim().to_lowercase();
        if !q.is_empty() {
            out.retain(|p| {
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default().to_lowercase();
                if name.contains(&q) {
                    return true;
                }
                // Search by date too ("2026-12-10").
                let (_, _, _, date) = photo_info(p);
                date.to_lowercase().contains(&q)
            });
        }
        self.photos = out;
        self.trash_count = trashed_photos().len();
        self.scroll = 0;
        self.scroll_target = 0;
        self.viewing = None;
        self.slideshow = false;
        self.edit_open = false;
        self.reset_pending();
    }

    fn reset_pending(&mut self) {
        self.pend_rotate = 0;
        self.pend_crop = None;
        self.pend_crop_rect = None;
        self.pend_crop_label = crop_label(None).to_string();
        self.pend_brightness = 0;
        self.pend_contrast = 0;
        self.pend_gray = false;
        self.drag = None;
    }

    fn open_edit(&mut self) {
        self.edit_open = true;
        // v0.0.103: History starts at the newest entry
        // each time the panel opens.
        self.hist_scroll = 0;
        self.hist_sb_drag = None;
        self.reset_pending();
    }

    fn hist_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.hist_sb_drag.is_some()
                    || self.last_hist_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.103 History scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track
    /// click pages/jumps per scrollbar_click, only
    /// while shown, checked before the other hits.
    /// Total is the live history length, so it is inert
    /// when the panel is closed or entries fit.
    fn hist_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if !self.edit_open || self.viewing.is_none() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.hist_scrollbar_shown(&m) {
            return false;
        }
        let Some(sb) = hist_scrollbar(
            self.hist_list_x, self.hist_list_w, self.hist_list_y,
            self.hist_visible, self.history_entries.len(), self.hist_scroll, &m) else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sb.track_x + 6 + m.spacing_xs
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_hist_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.hist_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("PHOTOS_HIST_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.hist_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.hist_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.hist_scroll = next;
            println!("PHOTOS_HIST_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    fn albums_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.album_sb_drag.is_some()
                    || self.last_album_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.107 Albums scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track
    /// click pages/jumps per scrollbar_click, only
    /// while shown, checked before the other hits.
    /// Total is the live album count, so it is inert
    /// in the viewer or when every album fits.
    fn albums_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.viewing.is_some() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.albums_scrollbar_shown(&m) {
            return false;
        }
        let Some(sb) = albums_scrollbar(
            sidebar_w(&m), self.album_list_y,
            self.album_view_h, self.albums.len(), self.album_scroll, &self.theme.metrics) else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sb.track_x + 6 + m.spacing_xs
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_album_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.album_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("PHOTOS_ALBUM_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.album_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.album_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.album_scroll = next;
            println!("PHOTOS_ALBUM_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    fn pending_default(&self) -> bool {
        pending_is_default(self.pend_rotate, self.pend_crop, self.pend_crop_rect, self.pend_brightness, self.pend_contrast, self.pend_gray)
    }

    /// Apply the pending edits to the viewed photo in place,
    /// recorded in its edit history (pre-apply snapshot for Undo).
    fn apply_edits(&mut self) {
        let Some(path) = self.viewing.and_then(|i| self.photos.get(i).cloned()) else {
            self.status = "Open a photo to edit".into();
            return;
        };
        if self.pending_default() {
            self.status = "No edits to apply".into();
            return;
        }
        let (rotate, brightness, contrast, gray) = (self.pend_rotate, self.pend_brightness, self.pend_contrast, self.pend_gray);
        let label = self.pend_crop_label.clone();
        // Real pixel dims for the summary / free-crop mapping.
        let (iw, ih, _, _) = photo_info(&path);
        let applied = if let Some(rect) = self.pend_crop_rect.filter(|r| !r.is_full_frame()) {
            if iw <= 0 || ih <= 0 {
                Err("could not read image dimensions for crop".to_string())
            } else {
                let px = crop_rect_to_pixels(rect, iw as u32, ih as u32);
                let summary = edit_summary(rotate, Some((px.2, px.3)), brightness, contrast, gray);
                perform_recorded_edit(&path, &summary, || apply_free_crop_edit(&path, Some(px), rotate, brightness, contrast, gray))
            }
        } else {
            let edit = markhor_appkit::image_edit::ImageEdit { rotate_deg: rotate, crop_aspect: self.pend_crop, brightness, contrast, grayscale: gray };
            let crop_dims = self.pend_crop.and_then(|(aw, ah)| {
                if iw <= 0 || ih <= 0 {
                    None
                } else {
                    // appkit centre-crops after rotating.
                    let (dw, dh) = if normalize_deg(rotate).abs() == 90 { (ih as u32, iw as u32) } else { (iw as u32, ih as u32) };
                    Some(centre_crop_dims(dw, dh, aw, ah))
                }
            });
            let summary = edit_summary(rotate, crop_dims, brightness, contrast, gray);
            perform_recorded_edit(&path, &summary, || markhor_appkit::image_edit::apply_image_edit(&path, &edit))
        };
        match applied {
            Ok(_) => {
                println!(
                    "PHOTOS_EDIT_APPLIED path={} rotate={} crop={} brightness={} contrast={} gray={}",
                    path.to_string_lossy(),
                    rotate,
                    label,
                    brightness,
                    contrast,
                    gray
                );
                self.mem_cache.clear();
                self.reset_pending();
                self.history_for = None;
                self.status = "Edits applied — Undo steps back, Revert restores the original".into();
            }
            Err(e) => {
                println!("PHOTOS_EDIT_FAIL path={} error={}", path.to_string_lossy(), e);
                self.status = format!("Edit failed: {}", e);
            }
        }
    }

    /// Restore the backed-up original of `path` (viewer, context
    /// menu and global menu all funnel here); the edit history is
    /// cleared to a single "Reverted to original" annotation.
    fn revert_path(&mut self, path: &PathBuf) {
        if !has_backup(path) {
            self.status = "No original backup to revert to".into();
            return;
        }
        match revert_with_history(path) {
            Ok(cleared) => {
                println!("PHOTOS_REVERTED path={} history_cleared={}", path.to_string_lossy(), cleared);
                self.mem_cache.clear();
                self.reset_pending();
                self.history_for = None;
                self.status = "Reverted to original".into();
            }
            Err(e) => {
                println!("PHOTOS_REVERT_FAIL path={} error={}", path.to_string_lossy(), e);
                self.status = format!("Revert failed: {}", e);
            }
        }
    }

    /// Undo the last recorded edit of `path` (snapshot restore).
    fn undo_path(&mut self, path: &PathBuf) {
        match undo_last_edit(&history_file(), &history_snapshot_dir(), path) {
            Ok(entry) => {
                println!("PHOTOS_HISTORY_UNDO path={} summary={}", path.to_string_lossy(), entry.summary);
                self.mem_cache.clear();
                self.reset_pending();
                self.history_for = None;
                self.status = format!("Undid: {}", entry.summary);
            }
            Err(e) => {
                println!("PHOTOS_HISTORY_UNDO_FAIL path={} error={}", path.to_string_lossy(), e);
                self.status = format!("Undo failed: {}", e);
            }
        }
    }

    // --- Edit-panel pointer drags (sliders + crop overlay) ---

    /// Minimum crop size in ORIGINAL-frame fractions: one
    /// button_height of displayed pixels (token-driven), at
    /// least 2% of the frame. The preview displays `sub` of
    /// the original (axes swapped under a quarter turn), so
    /// the pixel scale differs per axis.
    fn crop_min_fracs(&self, img: (f64, f64, f64, f64), sub: CropRect, rotate: i32) -> (f64, f64) {
        let bh = self.theme.metrics.button_height as f64;
        let (px_per_w, px_per_h) = if normalize_deg(rotate).abs() == 90 {
            (img.3 / sub.w.max(0.01), img.2 / sub.h.max(0.01))
        } else {
            (img.2 / sub.w.max(0.01), img.3 / sub.h.max(0.01))
        };
        ((bh / px_per_w.max(1.0)).clamp(0.02, 0.5), (bh / px_per_h.max(1.0)).clamp(0.02, 0.5))
    }

    fn set_slider_from_x(&mut self, contrast: bool, x: i32) {
        let rect = if contrast { self.contrast_slider_rect } else { self.brightness_slider_rect };
        if let Some(rect) = rect {
            let (track_x, track_w, _, _) = slider_track(rect, self.theme.metrics.button_height);
            let value = slider_value_at(x as f64, track_x, track_w);
            if contrast {
                self.pend_contrast = value;
            } else {
                self.pend_brightness = value;
            }
        }
    }

    /// Pointer press in the viewer: start a slider or crop drag if
    /// the press lands on one. Returns true when consumed (the
    /// caller then skips normal hit activation).
    fn begin_pointer(&mut self, x: i32, y: i32) -> bool {
        if !self.edit_open || self.viewing.is_none() {
            return false;
        }
        for (contrast, rect, action) in [
            (false, self.brightness_slider_rect, "photoedit:brightness-slider"),
            (true, self.contrast_slider_rect, "photoedit:contrast-slider"),
        ] {
            if let Some((rx, ry, rw, rh)) = rect {
                if x >= rx && x < rx + rw && y >= ry && y < ry + rh {
                    self.tracker.focused = Some(action.to_string());
                    self.drag = Some(Drag::Slider { contrast });
                    self.set_slider_from_x(contrast, x);
                    return true;
                }
            }
        }
        // Prev/next buttons keep working even over the image.
        if matches!(self.hits.at(x, y).as_deref(), Some("prev") | Some("next")) {
            return false;
        }
        // A zoomed image can extend under the panels/bottom bar;
        // crop drags only start inside the image area proper
        // (left of Edit/Info panels, between toolbar and bottom bar).
        let panel_x = self.w - self.edit_panel_w - if self.show_info { 240 } else { 0 };
        if x >= panel_x || y < 56 || y >= self.h - 52 {
            return false;
        }
        let Some(img) = self.last_img_rect else { return false };
        if (x as f64) < img.0 || (x as f64) > img.0 + img.2 || (y as f64) < img.1 || (y as f64) > img.1 + img.3 {
            return false;
        }
        // v0.0.30: the displayed image is the transformed
        // preview; its edges are the crop handles. Map the
        // grab back to the original frame.
        let rotate = self.pend_rotate;
        let sub = pending_original_rect(rotate, self.pend_crop, self.pend_crop_rect, self.last_base_dims.0, self.last_base_dims.1);
        let (min_w, min_h) = self.crop_min_fracs(img, sub, rotate);
        if self.pend_crop.is_some() || self.pend_crop_rect.is_some() {
            let tol = self.theme.metrics.button_height as f64 / 2.0;
            if let Some(handle) = crop_handle_at(img, x as f64, y as f64, tol) {
                // Grabbing a preset preview switches to Free
                // (the same region, now draggable).
                self.pend_crop = None;
                self.pend_crop_rect = Some(sub);
                self.pend_crop_label = "Free".to_string();
                let handle = map_handle_from_preview(handle, rotate);
                self.drag = Some(Drag::Crop { handle, start: sub, start_x: x, start_y: y, img, min_w, min_h, rotate, sub });
                return true;
            }
        }
        let (u, v) = (((x as f64 - img.0) / img.2).clamp(0.0, 1.0), ((y as f64 - img.1) / img.3).clamp(0.0, 1.0));
        let anchor = preview_point_to_original(u, v, sub, rotate);
        self.drag = Some(Drag::NewCrop { anchor, start_x: x, start_y: y, img, min_w, min_h, active: false, rotate, sub });
        true
    }

    fn drag_to(&mut self, x: i32, y: i32) {
        match &self.drag {
            Some(Drag::Slider { contrast }) => {
                let contrast = *contrast;
                self.set_slider_from_x(contrast, x);
            }
            Some(Drag::Crop { handle, start, start_x, start_y, img, min_w, min_h, rotate, sub }) => {
                let (handle, start, img, min_w, min_h, rotate, sub) = (*handle, *start, *img, *min_w, *min_h, *rotate, *sub);
                let du = (x - start_x) as f64 / img.2.max(1.0);
                let dv = (y - start_y) as f64 / img.3.max(1.0);
                let (dx, dy) = preview_delta_to_original(du, dv, sub, rotate);
                self.pend_crop_rect = Some(drag_crop_rect(start, handle, dx, dy, min_w, min_h));
            }
            Some(Drag::NewCrop { anchor, start_x, start_y, img, min_w, min_h, active, rotate, sub }) => {
                let (anchor, img, min_w, min_h, was_active, rotate, sub) = (*anchor, *img, *min_w, *min_h, *active, *rotate, *sub);
                let moved = (x - start_x).abs().max((y - start_y).abs());
                if was_active || moved > 4 {
                    if let Some(Drag::NewCrop { active, .. }) = &mut self.drag {
                        *active = true;
                    }
                    let (u, v) = (((x as f64 - img.0) / img.2).clamp(0.0, 1.0), ((y as f64 - img.1) / img.3).clamp(0.0, 1.0));
                    let cur = preview_point_to_original(u, v, sub, rotate);
                    self.pend_crop = None;
                    self.pend_crop_rect = Some(crop_rect_from_anchor(anchor, cur, min_w, min_h));
                    self.pend_crop_label = "Free".to_string();
                }
            }
            None => {}
        }
    }

    fn end_drag(&mut self) {
        match self.drag.take() {
            Some(Drag::Slider { contrast }) => {
                println!("PHOTOS_EDIT_SLIDER which={} value={}", if contrast { "contrast" } else { "brightness" }, if contrast { self.pend_contrast } else { self.pend_brightness });
            }
            Some(Drag::Crop { .. }) | Some(Drag::NewCrop { active: true, .. }) => {
                if let Some(r) = self.pend_crop_rect {
                    println!("PHOTOS_EDIT_CROP label=Free rect={:.3},{:.3},{:.3},{:.3}", r.x, r.y, r.w, r.h);
                }
            }
            _ => {}
        }
    }

    /// Edit-panel hit actions ("photoedit:*" — "edit:*" is the
    /// global Edit menu's clipboard namespace, see edit_action).
    fn photoedit_action(&mut self, action: &str) {
        match action {
            "photoedit:done" => {
                self.edit_open = false;
                self.reset_pending();
            }
            "photoedit:rotate-left" => self.pend_rotate = normalize_deg(self.pend_rotate - 90),
            "photoedit:rotate-right" => self.pend_rotate = normalize_deg(self.pend_rotate + 90),
            "photoedit:crop:original" => {
                self.pend_crop = None;
                self.pend_crop_rect = None;
                self.pend_crop_label = crop_label(None).to_string();
            }
            "photoedit:crop:free" => {
                // Start from the preset's centre rect when one is
                // showing, else an inset rect; keep an existing
                // free rect as-is.
                if self.pend_crop_rect.is_none() {
                    self.pend_crop_rect = Some(match self.pend_crop {
                        // The preset's region in the original
                        // frame (v0.0.30: the preview already
                        // shows it cropped).
                        Some(_) => pending_original_rect(self.pend_rotate, self.pend_crop, None, self.last_base_dims.0, self.last_base_dims.1),
                        None => CropRect { x: 0.1, y: 0.1, w: 0.8, h: 0.8 },
                    });
                }
                self.pend_crop = None;
                self.pend_crop_label = "Free".to_string();
                if let Some(r) = self.pend_crop_rect {
                    println!("PHOTOS_EDIT_CROP label=Free rect={:.3},{:.3},{:.3},{:.3}", r.x, r.y, r.w, r.h);
                }
            }
            "photoedit:crop:1x1" => {
                self.pend_crop = Some((1, 1));
                self.pend_crop_rect = None;
                self.pend_crop_label = crop_label(self.pend_crop).to_string();
            }
            "photoedit:crop:4x3" => {
                self.pend_crop = Some((4, 3));
                self.pend_crop_rect = None;
                self.pend_crop_label = crop_label(self.pend_crop).to_string();
            }
            "photoedit:crop:16x9" => {
                self.pend_crop = Some((16, 9));
                self.pend_crop_rect = None;
                self.pend_crop_label = crop_label(self.pend_crop).to_string();
            }
            "photoedit:brightness-dec" => self.pend_brightness = (self.pend_brightness - 10).clamp(-100, 100),
            "photoedit:brightness-inc" => self.pend_brightness = (self.pend_brightness + 10).clamp(-100, 100),
            "photoedit:contrast-dec" => self.pend_contrast = (self.pend_contrast - 10).clamp(-100, 100),
            "photoedit:contrast-inc" => self.pend_contrast = (self.pend_contrast + 10).clamp(-100, 100),
            "photoedit:grayscale" => self.pend_gray = !self.pend_gray,
            // Sliders are pointer/keyboard driven (begin_pointer /
            // key); Enter/Space activation via Tab focus is a no-op.
            "photoedit:brightness-slider" | "photoedit:contrast-slider" => {}
            "photoedit:apply" => self.apply_edits(),
            "photoedit:undo" => {
                if let Some(path) = self.viewing.and_then(|i| self.photos.get(i).cloned()) {
                    self.undo_path(&path);
                }
            }
            "photoedit:revert" => {
                if let Some(path) = self.viewing.and_then(|i| self.photos.get(i).cloned()) {
                    self.revert_path(&path);
                }
            }
            _ => {}
        }
    }

    fn toggle_favourite(&mut self, path: &PathBuf) {
        if self.favourites.contains(path) {
            self.favourites.retain(|p| p != path);
            self.status = "Removed from Favourites".into();
        } else {
            self.favourites.push(path.clone());
            self.status = "Added to Favourites".into();
        }
        self.save();
        println!("PHOTOS_FAVOURITE path={} favourites={}", path.to_string_lossy(), self.favourites.len());
    }

    /// Grid thumbnail WITHOUT ever decoding the source on
    /// the UI thread (S13-171): memory, then the ready
    /// on-disk 256 px PNG, else queue the worker and let
    /// the caller paint a placeholder.
    fn thumb(&mut self, path: &PathBuf) -> Option<cairo::ImageSurface> {
        let key = (path.clone(), 256);
        if let Some(v) = self.mem_cache.get(&key) {
            return v.clone();
        }
        let cache = thumb_cache_path(path);
        if cache.exists() {
            let v = std::fs::File::open(&cache).ok()
                .and_then(|mut f| cairo::ImageSurface::create_from_png(&mut f).ok());
            if self.mem_cache.len() >= 420 {
                // Bounded: drop a batch of old thumbnails
                // rather than refusing every new one.
                let old: Vec<_> = self.mem_cache.keys()
                    .filter(|(_, px)| *px == 256).take(100).cloned().collect();
                for k in old { self.mem_cache.remove(&k); }
            }
            self.mem_cache.insert(key, v.clone());
            return v;
        }
        if self.thumb_pending.insert(path.clone()) {
            let _ = self.thumb_tx.send(path.clone());
        }
        None
    }

    fn image(&mut self, path: &PathBuf, px: i32) -> Option<cairo::ImageSurface> {
        let key = (path.clone(), px);
        if let Some(v) = self.mem_cache.get(&key) {
            return v.clone();
        }
        let v = load_image(path, px);
        if self.mem_cache.len() < 300 {
            self.mem_cache.insert(key, v.clone());
        }
        v
    }

    /// v0.0.46: retained-scene draw. Grid nodes: backdrop /
    /// sidebar (library, albums, folders, folder form,
    /// status) / content (heading, search, thumbnail grid).
    /// Viewer nodes: backdrop / icon toolbar / content
    /// (image, info + edit panels, prev/next, hover tooltip)
    /// / bottom bar (zoom, status, trash). Search typing
    /// repaints the grid content only; folder-field typing
    /// the sidebar only; opening a photo repaints toolbar +
    /// content + bottom bar; zoom the content + bottom bar;
    /// an unchanged frame paints/presents 0. Unlike the
    /// plain-button apps, the viewer icon toolbar DOES
    /// render hover (tint + tooltip), so ctl_fp hashes
    /// hover for those six actions. Library scan, editing,
    /// slideshow and the store are untouched.
    fn draw(&mut self) {
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        // Refresh the edit-history cache up front (the edit
        // panel would otherwise fill it mid-paint and the
        // next frame would repaint once for no visual change).
        if self.edit_open {
            if let Some(path) = self.viewing.and_then(|i| self.photos.get(i).cloned()) {
                if self.history_for.as_ref() != Some(&path) {
                    self.history_entries = history_entries(&history_file(), &path);
                    self.history_for = Some(path);
                    // v0.0.103: changed photo/history
                    // never opens mid-scroll.
                    self.hist_scroll = 0;
                    self.hist_sb_drag = None;
                }
            }
        }
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let gen = self.theme.generation;
        let sw = sidebar_w(&m).min(w);
        let caret = markhor_appkit::caret_visible(&m, markhor_appkit::monotonic_ms());
        let viewing = self.viewing.is_some();
        let base = |id: u64, b: Bounds, extra: &dyn Fn(&mut VersionBuilder)| -> NodeSpec {
            let mut v = VersionBuilder::new();
            v.u64(gen).str(&t.mode).u64(id).bool(viewing);
            extra(&mut v);
            NodeSpec::new(id, b, v.finish())
        };
        let mut specs: Vec<NodeSpec> = Vec::new();
        // Backdrop version excludes the grid/viewer mode so
        // opening a photo does not repaint it.
        {
            let mut v = VersionBuilder::new();
            v.u64(gen).str(&t.mode).u64(1);
            specs.push(NodeSpec::new(1, Bounds::new(0, 0, w, h), v.finish()));
        }
        if !viewing {
            {
                let b = Bounds::new(0, 0, sw, h);
                let ctl = self.ctl_fp(b);
                let albums: Vec<String> = self.albums.iter()
                    .map(|a| format!("{}|{}", a.name, a.photos.len())).collect();
                let folders: Vec<String> = self.folders.iter()
                    .map(|f| f.to_string_lossy().to_string()).collect();
                let side = (self.filter.as_ref().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(),
                    self.album_view.map(|i| i as i64).unwrap_or(-1), self.fav_view,
                    self.favourites.len(), albums.join(";"), folders.join(";"),
                    self.f_folder.clone(), self.f_folder_c, self.focus == 1,
                    self.status.clone(),
                    // v0.0.107: Albums scroll offset +
                    // when-scrolling bar visibility, or
                    // the retained node never repaints
                    // on scroll (v0.0.103 lesson).
                    self.album_scroll,
                    self.albums_scrollbar_shown(&m));
                specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                    v.u64(ctl).str(&side.0).i64(side.1).bool(side.2)
                        .u64(side.3 as u64).str(&side.4).str(&side.5)
                        .str(&side.6).u64(side.7 as u64).bool(side.8)
                        .bool(caret && side.8).str(&side.9)
                        .i32(side.10).bool(side.11);
                }));
            }
            {
                let b = Bounds::new(sw, 0, (w - sw).max(0), h);
                let ctl = self.ctl_fp(b);
                let photos: Vec<String> = self.photos.iter()
                    .map(|p| p.to_string_lossy().to_string()).collect();
                let favs: Vec<String> = self.favourites.iter()
                    .map(|p| p.to_string_lossy().to_string()).collect();
                let sb_recent = m.scrollbar_visibility == "when-scrolling"
                    && self.last_scroll.elapsed().as_millis() < 1200;
                let content = (self.album_view.map(|i| i as i64).unwrap_or(-1),
                    self.album_view.and_then(|i| self.albums.get(i)).map(|a| a.name.clone()).unwrap_or_default(),
                    self.fav_view, photos.join(";"), favs.join(";"),
                    self.f_search.clone(), self.f_search_c, self.focus == 2,
                    self.scroll, sb_recent, self.thumb_gen);
                specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                    v.u64(ctl).i64(content.0).str(&content.1).bool(content.2)
                        .str(&content.3).str(&content.4).str(&content.5)
                        .u64(content.6 as u64).bool(content.7)
                        .bool(caret && content.7).i32(content.8).bool(content.9)
                        .u64(content.10);
                }));
            }
        } else {
            let idx = self.viewing.unwrap_or(0);
            let path = self.photos.get(idx).cloned().unwrap_or_default();
            let fav = self.favourites.contains(&path);
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            {
                let b = Bounds::new(0, 0, w, 56.min(h));
                let ctl = self.ctl_fp(b);
                let bar = (idx, self.photos.len(), name.clone(), fav,
                    self.edit_open, self.show_info, self.slideshow,
                    self.hover_tip.clone().unwrap_or_default());
                specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                    v.u64(ctl).u64(bar.0 as u64).u64(bar.1 as u64).str(&bar.2)
                        .bool(bar.3).bool(bar.4).bool(bar.5).bool(bar.6)
                        .str(&bar.7);
                }));
            }
            {
                let b = Bounds::new(0, 56.min(h), w, (h - 108).max(0));
                let ctl = self.ctl_fp(b);
                let history: Vec<String> = self.history_entries.iter()
                    .map(|e| format!("{:?}", e)).collect();
                let content = (path.to_string_lossy().to_string(), fav,
                    self.show_info, self.edit_open, self.pend_rotate,
                    format!("{:?}", self.pend_crop),
                    format!("{:?}", self.pend_crop_rect),
                    self.pend_crop_label.clone(), self.pend_brightness,
                    self.pend_contrast, self.pend_gray, self.zoom,
                    self.actual_size, self.slideshow,
                    self.hover_tip.clone().unwrap_or_default(),
                    history.join(";"),
                    // v0.0.103: History scroll offset +
                    // when-scrolling bar visibility, or
                    // the retained node never repaints
                    // on scroll.
                    self.hist_scroll,
                    self.hist_scrollbar_shown(&m));
                specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                    v.u64(ctl).str(&content.0).bool(content.1).bool(content.2)
                        .bool(content.3).i32(content.4).str(&content.5)
                        .str(&content.6).str(&content.7).i32(content.8)
                        .i32(content.9).bool(content.10).f64(content.11)
                        .bool(content.12).bool(content.13).str(&content.14)
                        .str(&content.15).i32(content.16).bool(content.17);
                }));
            }
            {
                let b = Bounds::new(0, (h - 52).max(0), w, 52.min(h));
                let ctl = self.ctl_fp(b);
                let bar = (self.zoom, self.actual_size, self.status.clone());
                specs.push(base(4, b, &move |v: &mut VersionBuilder| {
                    v.u64(ctl).f64(bar.0).bool(bar.1).str(&bar.2);
                }));
            }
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
        {
            let mut parts: Vec<String> = Vec::new();
            for (x, y, w, h, action) in &self.hits.list {
                if matches!(action.as_str(), "import" | "folder:add")
                    || action.starts_with("photo:")
                {
                    parts.push(format!("{}@{},{},{},{}", action, x + w / 2, y + h / 2, w, h));
                }
            }
            let line = format!("PHOTOS_HITS {}", parts.join(";"));
            if line != self.hits_log {
                self.hits_log = line.clone();
                println!("{}", line);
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

    /// v0.0.46 scene: fingerprint of the keyboard-focus
    /// ring for hit regions from the previous frame
    /// intersecting `b`, plus hover for the viewer icon
    /// toolbar actions (the one place this app renders
    /// hover: tint + tooltip), so a focus/hover change
    /// repaints only the node(s) containing that control.
    /// Hover/pressed elsewhere are not hashed: the plain
    /// appkit button/field render no hover or pressed
    /// state (measured: hashing them repainted nodes
    /// whose pixels never change).
    fn ctl_fp(&self, b: markhor_render::scene::Bounds) -> u64 {
        use markhor_render::scene::VersionBuilder;
        let mut v = VersionBuilder::new();
        for (x, y, w, h, action) in &self.hits.list {
            if *x < b.x + b.w && b.x < x + w && *y < b.y + b.h && b.y < y + h {
                let st = self.tracker.state(&self.hits, action);
                if st.focused {
                    v.str(action).bool(st.focused);
                }
                if st.hovered && TB_ACTIONS.contains(&action.as_str()) {
                    v.str(action).bool(st.hovered);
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
            self.log_photos_lines(&ctx, &m);
            if let Some(idx) = self.viewing {
                self.draw_viewer(&ctx, idx, &m, &t);
            } else {
                self.draw_grid(&ctx, &m, &t);
            }
            markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        }
    }

    /// v0.0.160: bounded-lines geometry for the
    /// current window/metrics with the given measured
    /// count/Zoom widths (canonical in the log, live
    /// in the viewer paint).
    fn lines_geometry(&self, ctx: &cairo::Context, m: &markhor_theme::Metrics, count_w: i32, zoom_w: i32) -> PhotosLines {
        let photos_w = markhor_render::text_size(ctx, &m.font_family, m.font_size,
            markhor_render::Weight::Normal, "Photos").0.ceil() as i32;
        // v0.0.161: measured Edit button needs (label
        // ink + spacing_xs insets; the label inset
        // yields below that, so ink alone is the
        // hard floor) and the value column need.
        let need = |label: &str| -> i32 {
            markhor_render::text_size(ctx, &m.font_family, m.font_size,
                markhor_render::Weight::Normal, label).0.ceil() as i32
                + 2 * m.spacing_xs.max(0)
        };
        let value_need = markhor_render::text_size(ctx, &m.font_family,
            m.small_font_size, markhor_render::Weight::Normal, "Original").0.ceil() as i32;
        photos_lines_geometry(self.w, sidebar_w(&m), 240,
            markhor_appkit::button_width(ctx, "Actual size", m).max(110),
            markhor_appkit::button_width(ctx, "Move to Trash", m).max(134),
            m.spacing_xs, m.spacing_sm, m.spacing_md, m.spacing_lg,
            photos_w, count_w, zoom_w,
            m.button_height, need("Rotate Right"), need("Original"),
            need("Undo Edit"), value_need,
            m.small_font_size, m.line_height_factor,
            m.photos_viewer_text_min_width)
    }

    /// v0.0.160: log the bounded-lines geometry with
    /// every canonical line measured, for the proof.
    fn log_photos_lines(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics) {
        let meas = |size: f64, weight: markhor_render::Weight, text: &str| -> i32 {
            markhor_render::text_size(ctx, &m.font_family, size, weight, text).0.round() as i32
        };
        let count_w = meas(m.font_size, markhor_render::Weight::Normal, "999 of 9999 \u{00b7} slideshow");
        let zoom_w = meas(m.small_font_size, markhor_render::Weight::Normal, "Zoom 100%");
        let lines = self.lines_geometry(ctx, m, count_w, zoom_w);
        // v0.0.162: Edit panel vertical layout for
        // the current window height (viewer area
        // h - 56 - 52), same computation painting
        // uses in draw_edit_panel.
        let (hint_h, hint_lines, _) = markhor_render::wrapped_text_height(ctx,
            lines.edit_pw as f64, &m.font_family, m.small_font_size,
            markhor_render::Weight::Normal,
            "No edits yet — Apply backs up the original first.", 0);
        let area_h = self.h - 56 - 52;
        let label_ink_bottom = edit_label_ink_bottom(ctx, m);
        let vert = edit_vertical(area_h, m.button_height,
            m.spacing_xs, m.spacing_sm,
            (m.small_font_size * m.line_height_factor).ceil() as i32,
            18.max((m.small_font_size * m.line_height_factor).ceil() as i32
                + m.spacing_xs),
            label_ink_bottom,
            lines.edit_rotate_cols, lines.edit_crop_cols,
            lines.edit_undo_cols, hint_h.ceil() as i32);
        let log = format!(
            "font_size_x10={} w={} sw={} head_max={} library_w={} albums_w={} folders_w={} row_max={} all_w={} fav_w={} star_max={} star_w={} back_w={} photos_w={} title_x={} title_max={} count_x={} count_max={} count_w={} info_max={} info_w={} zoom_x={} zoom_max={} zoom_w={} status_x={} status_max={} edit_label_max={} edit_w={} brightness_w={} hist_ts_max={} ts_w={} edit_panel_w={} edit_pw={} edit_half={} rotate_w={} rotate_need={} rotate_cols={} crop_w={} crop_need={} crop_cols={} crop_cell_w={} undo_w={} undo_need={} undo_cols={} value_w={} orig_small_w={} caption_cell_h={} footer_cols={} footer_h={} footer_status_off={} edit_compact={} edit_label_pitch={} edit_start_off={} edit_content_end={} edit_area_h={} edit_bottom_off={} edit_hint_h={} edit_hint_lines={} edit_hint_fits={} edit_bh={} edit_label_ink_bottom={} edit_label_clearance={} tb_btn={} tb_gap={} tb_x0={} minus_w={} plus_x={} plus_w={} actual_x={} actual_w={} trash_x={} trash_w={}",
            (m.font_size * 10.0).round() as i32, self.w, sidebar_w(&m),
            lines.sidebar_head_max.round() as i32,
            meas(m.small_font_size, markhor_render::Weight::Semibold, "Library"),
            meas(m.small_font_size, markhor_render::Weight::Semibold, "Albums"),
            meas(m.small_font_size, markhor_render::Weight::Semibold, "Folders"),
            lines.sidebar_row_max.round() as i32,
            meas(m.font_size, markhor_render::Weight::Normal, "All Photos"),
            meas(m.font_size, markhor_render::Weight::Normal, "\u{2605} Favourites (99)"),
            lines.star_max.round() as i32,
            meas(m.font_size, markhor_render::Weight::Bold, "\u{2605}"),
            lines.back_w,
            meas(m.font_size, markhor_render::Weight::Normal, "Photos"),
            lines.title_x, lines.title_max.round() as i32,
            lines.count_x, lines.count_max.round() as i32, count_w,
            lines.info_max.round() as i32,
            meas(m.font_size, markhor_render::Weight::Semibold, "Info"),
            lines.zoom_x, lines.zoom_max.round() as i32, zoom_w,
            lines.status_x, lines.status_max.round() as i32,
            lines.edit_label_max.round() as i32,
            meas(m.font_size, markhor_render::Weight::Semibold, "Edit"),
            meas(m.small_font_size, markhor_render::Weight::Semibold, "Brightness"),
            lines.hist_ts_max.round() as i32,
            meas(m.small_font_size, markhor_render::Weight::Normal, "2026-12-14 21:31"),
            lines.edit_panel_w, lines.edit_pw, lines.edit_half,
            meas(m.font_size, markhor_render::Weight::Normal, "Rotate Right"),
            meas(m.font_size, markhor_render::Weight::Normal, "Rotate Right")
                + 2 * m.spacing_xs.max(0),
            lines.edit_rotate_cols,
            meas(m.font_size, markhor_render::Weight::Normal, "Original"),
            meas(m.font_size, markhor_render::Weight::Normal, "Original")
                + 2 * m.spacing_xs.max(0),
            lines.edit_crop_cols, lines.edit_crop_cell_w,
            meas(m.font_size, markhor_render::Weight::Normal, "Undo Edit"),
            meas(m.font_size, markhor_render::Weight::Normal, "Undo Edit")
                + 2 * m.spacing_xs.max(0),
            lines.edit_undo_cols, lines.edit_value_w,
            meas(m.small_font_size, markhor_render::Weight::Normal, "Original"),
            lines.caption_cell_h,
            photos_footer_geometry(sidebar_w(&m),
                ["Add Folder", "New Album"].iter()
                    .map(|l| markhor_appkit::button_width(ctx, l, m)).max().unwrap_or(92),
                ["Import", "Remove"].iter()
                    .map(|l| markhor_appkit::button_width(ctx, l, m)).max().unwrap_or(92),
                m.spacing_sm, m.field_height, m.button_height).0,
            photos_footer_geometry(sidebar_w(&m),
                ["Add Folder", "New Album"].iter()
                    .map(|l| markhor_appkit::button_width(ctx, l, m)).max().unwrap_or(92),
                ["Import", "Remove"].iter()
                    .map(|l| markhor_appkit::button_width(ctx, l, m)).max().unwrap_or(92),
                m.spacing_sm, m.field_height, m.button_height).1,
            lines.footer_status_off,
            vert.compact, vert.label_pitch, vert.start_off,
            vert.content_end_off, area_h, area_h - 8,
            hint_h.ceil() as i32, hint_lines, vert.hint_fits as i32,
            vert.bh, label_ink_bottom,
            vert.label_pitch - label_ink_bottom,
            lines.tb_btn, lines.tb_gap, lines.tb_x0,
            lines.minus_w, lines.plus_x, lines.plus_w,
            lines.actual_x, lines.actual_w,
            lines.trash_x, lines.trash_w);
        if !self.lines_log.contains(&log) {
            println!("PHOTOS_LINES {}", log);
            self.lines_log.push(log);
        }
    }

    fn draw_grid(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        let sw = sidebar_w(&m);
        // v0.0.160: bounded sidebar/grid lines.
        let lines = self.lines_geometry(ctx, m, 0, 0);
        markhor_render::set(ctx, t.colors.c(&t.colors.surface).with_alpha(0.65));
        ctx.rectangle(0.0, 0.0, sw as f64, h as f64);
        let _ = ctx.fill();
        markhor_render::draw_text_box(ctx, 16.0, 16.0, lines.sidebar_head_max, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "Library", false);
        let mut y = 44;
        let lib_active = self.filter.is_none() && self.album_view.is_none() && !self.fav_view && !self.trash_view;
        if lib_active {
            markhor_render::fill_rounded(ctx, 8.0, y as f64, pane_text_w(sw, 16) as f64, 32.0, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
        }
        markhor_render::draw_text_box_vcenter(ctx, 20.0, y as f64, lines.sidebar_row_max, 32.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), "All Photos", false);
        self.hits.push(8, y, pane_text_w(sw, 16), 32, "filter:all");
        y += m.comfortable_row_height;
        if self.fav_view {
            markhor_render::fill_rounded(ctx, 8.0, y as f64, pane_text_w(sw, 16) as f64, 32.0, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
        }
        markhor_render::draw_text_box_vcenter(ctx, 20.0, y as f64, lines.sidebar_row_max, 32.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &format!("★ Favourites ({})", self.favourites.len()), false);
        self.hits.push(8, y, pane_text_w(sw, 16), 32, "view:favourites");
        y += m.comfortable_row_height;
        if self.trash_view {
            markhor_render::fill_rounded(ctx, 8.0, y as f64, pane_text_w(sw, 16) as f64, 32.0, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
        }
        markhor_render::draw_text_box_vcenter(ctx, 20.0, y as f64, lines.sidebar_row_max, 32.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &format!("Recently Deleted ({})", self.trash_count), false);
        self.hits.push(8, y, pane_text_w(sw, 16), 32, "view:trash");
        y += m.spacing_3xl.max(0);
        markhor_render::draw_text_box(ctx, 16.0, y as f64, lines.sidebar_head_max, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "Albums", false);
        y += m.spacing_xl;
        // v0.0.107: every album in a bounded viewport
        // above the Folders section (was: break past
        // h - 190, albums past the fold unselectable),
        // scrolling in pixel units, clipped to the
        // viewport, gutter thumb per
        // scrollbar_visibility. Identical layout when
        // every album fits (viewport = content, no
        // thumb, Folders right below as before).
        // v0.0.161: footer columns measured up front
        // so the albums viewport, folder form and
        // status share one footer geometry.
        let foot_col_w = ["Add Folder", "New Album"]
            .iter()
            .map(|l| markhor_appkit::button_width(ctx, l, m))
            .max()
            .unwrap_or(92);
        let foot_col2_w = ["Import", "Remove"]
            .iter()
            .map(|l| markhor_appkit::button_width(ctx, l, m))
            .max()
            .unwrap_or(92);
        let (foot_cols, foot_h) = photos_footer_geometry(sw, foot_col_w,
            foot_col2_w, m.spacing_sm, m.field_height, m.button_height);
        let fy = h - lines.footer_status_off - 10 - foot_h;
        let list_y = y;
        let view_h = albums_view_h(self.albums.len(), list_y, fy, self.folders.len(), &self.theme.metrics);
        self.album_list_y = list_y;
        self.album_view_h = view_h;
        self.album_max = albums_max(self.albums.len(), view_h, &self.theme.metrics);
        self.album_scroll = self.album_scroll.clamp(0, self.album_max);
        let off = self.album_scroll;
        ctx.save().unwrap();
        ctx.rectangle(0.0, list_y as f64, sw as f64, view_h.max(0) as f64);
        ctx.clip();
        for (i, a) in self.albums.iter().enumerate() {
            let ry = list_y + i as i32 * album_pitch(&m) - off;
            if ry + 32 <= list_y || ry >= list_y + view_h {
                continue;
            }
            if self.album_view == Some(i) {
                markhor_render::fill_rounded(ctx, 8.0, ry as f64, pane_text_w(sw, 16) as f64, 32.0, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
            }
            markhor_render::draw_text_box_vcenter(ctx, 20.0, ry as f64, pane_text_w(sw, 38) as f64, 32.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &format!("{} ({})", a.name, a.photos.len()), false);
            // Partially visible row hits clamp to the
            // viewport, so a clipped row never steals
            // clicks from the sections above/below.
            let hy = ry.max(list_y);
            let hh = (ry + 32).min(list_y + view_h) - hy;
            if hh > 0 {
                self.hits.push(8, hy, pane_text_w(sw, 16), hh, &format!("album:{}", i));
            }
        }
        ctx.restore().unwrap();
        if self.albums_scrollbar_shown(m) {
            if let Some(sb) = albums_scrollbar(sw, list_y, view_h, self.albums.len(), off, &self.theme.metrics) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64, markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0, t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
        y = list_y + view_h + 6;
        markhor_render::draw_text_box(ctx, 16.0, y as f64, lines.sidebar_head_max, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "Folders", false);
        y += m.spacing_xl;
        for f in &self.folders {
            let active = self.filter.as_ref() == Some(f) && self.album_view.is_none() && !self.fav_view;
            if active {
                markhor_render::fill_rounded(ctx, 8.0, y as f64, pane_text_w(sw, 16) as f64, 32.0, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
            }
            let name = f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| f.to_string_lossy().to_string());
            markhor_render::draw_text_box_vcenter(ctx, 20.0, y as f64, pane_text_w(sw, 38) as f64, 32.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &name, false);
            self.hits.push(8, y, pane_text_w(sw, 16), 32, &format!("filter:{}", f.to_string_lossy()));
            y += m.comfortable_row_height;
        }
        // Folder management. v0.0.161: two measured
        // columns when they fit the sidebar, stacked
        // full-width rows when they do not (the
        // footer top moved up by the same geometry,
        // so buttons never paint over grid captions).
        markhor_appkit::text_field(ctx, &mut self.hits, 12, fy, pane_text_w(sw, 24), &self.f_folder, self.f_folder_c, self.focus == 1, "Album name", "field:folder", m, t);
        let btn_y = fy + m.field_height + m.spacing_sm;
        let btn_pitch = m.button_height + m.spacing_sm;
        if foot_cols == 2 {
            let col2_x = 12 + foot_col_w + m.spacing_sm;
            markhor_appkit::button(ctx, &mut self.hits, 12, btn_y, foot_col_w, "Add Folder", false, "folder:add", m, t);
            markhor_appkit::button(ctx, &mut self.hits, col2_x, btn_y, foot_col2_w, "Import", false, "import", m, t);
            // R72: not live-looking when they cannot act.
            markhor_appkit::button_state(ctx, &mut self.hits, 12, btn_y + btn_pitch, foot_col_w, "New Album", false, "album:new",
                markhor_appkit::ControlState { disabled: self.f_folder.trim().is_empty(), ..Default::default() }, m, t);
            markhor_appkit::button_state(ctx, &mut self.hits, col2_x, btn_y + btn_pitch, foot_col2_w, "Remove", false, "folder:remove",
                markhor_appkit::ControlState { disabled: self.filter.is_none(), ..Default::default() }, m, t);
        } else {
            for (i, (label, action)) in [("Add Folder", "folder:add"),
                ("Import", "import"), ("New Album", "album:new"),
                ("Remove", "folder:remove")].iter().enumerate() {
                markhor_appkit::button(ctx, &mut self.hits, 12,
                    btn_y + i as i32 * btn_pitch, pane_text_w(sw, 24), label, false, action, m, t);
            }
        }
        if let Some((progress, _, _)) = &self.import_job {
            let (done, total) = *progress.lock().unwrap();
            let frac = if total > 0 { done as f64 / total as f64 } else { 0.0 };
            let py = h - lines.footer_status_off - 64;
            markhor_render::draw_text_box(ctx, 12.0, py as f64, pane_text_w(sw, 24) as f64,
                &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text), &format!("Importing {} of {}…", done, total), false);
            markhor_render::fill_rounded(ctx, 12.0, (py + 20) as f64,
                pane_text_w(sw, 24) as f64, 6.0, 3.0, t.colors.c(&t.colors.border));
            markhor_render::fill_rounded(ctx, 12.0, (py + 20) as f64,
                pane_text_w(sw, 24) as f64 * frac, 6.0, 3.0, t.colors.c(&t.colors.accent));
            markhor_appkit::button(ctx, &mut self.hits, 12, py + 32,
                pane_text_w(sw, 24), "Cancel Import", false, "import:cancel", m, t);
        }
        if !self.status.is_empty() {
            markhor_render::draw_text_multiline(ctx, 12.0, (h - lines.footer_status_off) as f64, pane_text_w(sw, 24) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.status, 2, false);
        }
        // Grid.
        let gx = sw + 16;
        let gy = 52;
        let title = if self.trash_view {
            "Recently Deleted".to_string()
        } else if let Some(i) = self.album_view {
            self.albums.get(i).map(|a| a.name.clone()).unwrap_or_else(|| "Album".into())
        } else if self.fav_view {
            "Favourites".to_string()
        } else {
            "Photos".to_string()
        };
        // v0.0.109: measured header layout (was:
        // unbounded title, label fixed at gx + 170, a
        // long album name painted through the label).
        let raw_n = self.photos.iter().filter(|p| is_raw(p)).count();
        let items = if raw_n > 0 {
            format!("{} ({} RAW)", markhor_core::count_noun(self.photos.len(), "item", "items"), raw_n)
        } else {
            markhor_core::count_noun(self.photos.len(), "item", "items")
        };
        let (title_w, _) = markhor_render::text_size(ctx, &m.font_family, m.title_font_size, markhor_render::Weight::Bold, &title);
        let (items_w, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &items);
        // v0.0.160: Slideshow sizes to its measured
        // label and the search field shifts left for
        // it (122 wide / search at w-356 by default).
        // v0.0.188: header controls bounded inside
        // the grid pane (grid_header_controls;
        // exact at default / narrow 700).
        let (show_w, search_w, search_x) = grid_header_controls(
            w, gx,
            markhor_appkit::button_width(ctx, "Slideshow", m).max(122),
            210.max(markhor_render::text_size(ctx, &m.font_family,
                m.font_size, markhor_render::Weight::Normal,
                "Search name or date").0.ceil() as i32 + 24), m);
        let (title_max, items_x) = grid_header_layout(gx, search_x, title_w, items_w, m.spacing_md);
        let header_log = format!("win_w={} title={} title_w={} title_max={} items_x={} items_w={} search_x={} search_w={} show_w={}",
            w, title, title_w.round() as i32, title_max.round() as i32,
            items_x.round() as i32, items_w.round() as i32, search_x,
            search_w, show_w);
        if header_log != self.header_log {
            println!("PHOTOS_HEADER {}", header_log);
            self.header_log = header_log;
        }
        markhor_render::draw_text_box(ctx, gx as f64, 14.0, title_max, &m.font_family, m.title_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), &title, false);
        markhor_render::draw_text_box_vcenter(ctx, items_x, 10.0, (search_x as f64 - items_x - m.spacing_md as f64).max(0.0), 28.0, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &items, false);
        markhor_appkit::text_field(ctx, &mut self.hits, search_x, 10, search_w, &self.f_search, self.f_search_c, self.focus == 2, "Search name or date", "field:search", m, t);
        markhor_appkit::button_state(ctx, &mut self.hits, w - 14 - show_w, 11, show_w, "Slideshow", false, "slideshow",
            markhor_appkit::ControlState { disabled: self.photos.is_empty(), ..Default::default() }, m, t);
        if self.photos.is_empty() {
            // v0.0.188: pane-bounded empty state
            // (photos_empty_geom; exact at 980).
            let g = photos_empty_geom(gx, w - gx, m);
            let log = format!(
                "kind=grid px={} pw={} cx={} w={} search_x={} search_w={} show_w={}",
                gx, (w - gx).max(0), g.cx, g.w, search_x, search_w, show_w);
            if log != self.empty_log {
                println!("PHOTOS_EMPTY {}", log);
                self.empty_log = log;
            }
            let (empty_title, empty_hint) = if self.trash_view {
                ("Recently Deleted is Empty",
                 "Photos you move to Trash appear here. They stay until you delete them permanently \u{2014} this system has no automatic 30-day purge.")
            } else {
                ("No Photos", "Add a folder with pictures to see them here.")
            };
            let hint_bottom = markhor_appkit::empty_state_w(ctx, &mut self.icons, "org.gnome.Loupe", empty_title, empty_hint, g.cx as f64, h as f64 / 2.0 - 44.0, g.w as f64, m, t);
            if !self.trash_view {
                // 2026-12-30: empty state carries its CTAs
                // (same wired actions as the sidebar footer).
                // R68 measured (fixed 148 truncated
                // "Import Phot…" at font_size 17).
                let bw = markhor_appkit::button_width(ctx, "Import Photos", m)
                    .max(markhor_appkit::button_width(ctx, "Add Folder", m)).max(148);
                markhor_appkit::button(ctx, &mut self.hits, g.cx - bw - 6, (hint_bottom + m.spacing_md as f64) as i32, bw, "Import Photos", true, "import", m, t);
                markhor_appkit::button(ctx, &mut self.hits, g.cx + 6, (hint_bottom + m.spacing_md as f64) as i32, bw, "Add Folder", false, "folder:add", m, t);
            }
            self.sb_max = 0;
            self.sb_geom = None;
            return;
        }
        let cell = 148;
        // v0.0.161: row pitch grows with the caption
        // line height; column pitch unchanged.
        let cell_h = lines.caption_cell_h;
        let cols = ((w - gx - 12) / cell).max(1);
        let rows_total = (self.photos.len() as i32 + cols - 1) / cols;
        let content_h = rows_total * cell_h;
        let view_h = h - gy - 8;
        let max_scroll = (content_h - view_h).max(0);
        self.sb_max = max_scroll;
        self.scroll_target = self.scroll_target.clamp(0, max_scroll);
        self.scroll = self.scroll.clamp(0, max_scroll);
        let scroll = self.scroll;
        // Snapshot the photo list: thumbnails need &mut self.
        let photos = self.photos.clone();
        // 2026-12-20 audit S13-162: the grid was NOT clipped
        // to its viewport, so a scrolled partial top row
        // painted over the header (title/search gone).
        ctx.save().unwrap();
        ctx.rectangle(gx as f64 - 8.0, gy as f64, (w - gx + 8) as f64, (h - gy) as f64);
        ctx.clip();
        for (i, p) in photos.iter().enumerate() {
            let cx = gx + (i as i32 % cols) * cell;
            let cy = gy + (i as i32 / cols) * cell_h - scroll;
            if cy + cell_h <= gy || cy >= h {
                continue;
            }
            match self.thumb(p) {
                Some(img) => {
                    let iw = img.width() as f64;
                    let ih = img.height() as f64;
                    // Fit inside the cell's image box so tall images
                    // never cover the filename label below.
                    let avail_w = (cell - 12) as f64;
                    let avail_h = (cell - 34) as f64;
                    let scale = (avail_w / iw).min(avail_h / ih).min(1.0);
                    ctx.save().unwrap();
                    ctx.translate(cx as f64 + (cell as f64 - iw * scale) / 2.0, cy as f64 + (avail_h - ih * scale) / 2.0);
                    ctx.scale(scale, scale);
                    let _ = ctx.set_source_surface(&img, 0.0, 0.0);
                    let _ = ctx.paint();
                    ctx.restore().unwrap();
                }
                None => {
                    if self.thumb_pending.contains(p) {
                        // Still decoding in the background: a
                        // quiet placeholder, never a stall.
                        markhor_render::fill_rounded(ctx, (cx + 8) as f64, (cy + 6) as f64,
                            (cell - 16) as f64, 102.0, m.control_radius,
                            t.colors.c(&t.colors.surface).with_alpha(0.8));
                    } else {
                        self.icons.draw_icon(ctx, "image", "", (cx + cell / 2 - 28) as f64, (cy + 24) as f64, 56.0);
                        if is_raw(p) {
                            markhor_render::draw_text_box(ctx, cx as f64, (cy + 88) as f64, cell as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "RAW \u{00b7} not supported", true);
                        }
                    }
                }
            }
            if self.favourites.contains(p) {
                markhor_render::draw_text_box(ctx, (cx + cell - 28) as f64, (cy + 6) as f64, lines.star_max, &m.font_family, m.font_size, markhor_render::Weight::Bold, markhor_theme::Rgba::rgb("#ff9f0a"), "★", false);
            }
            let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            markhor_render::draw_text_box(ctx, cx as f64, (cy + 122) as f64, cell as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &name, true);
            // Visible part only: a hit must never sit on
            // the header the clip just protected.
            let hy = cy.max(gy);
            let hh = (cy + cell_h).min(h) - hy;
            if hh >= 8 {
                self.hits.push(cx, hy, cell, hh, &format!("photo:{}", i));
            }
        }
        ctx.restore().unwrap();
        // Scrollbar (shared tokens). v0.0.65: geometry is
        // stored for the thumb-drag / track-click hit-test
        // (shared appkit formula, same painted thumb).
        let show_sb = max_scroll > 0
            && match m.scrollbar_visibility.as_str() {
                "when-scrolling" => self.last_scroll.elapsed().as_millis() < 1200,
                _ => true,
            };
        self.sb_geom = None;
        if show_sb {
            let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(gy, view_h, view_h, max_scroll, scroll);
            self.sb_geom = Some((w - 12, gy, view_h, thumb_y, thumb_h));
            markhor_appkit::draw_scrollbar_thumb(ctx, (w - 11) as f64, thumb_y as f64, thumb_h as f64, t);
        }
    }

    fn draw_viewer(&mut self, ctx: &cairo::Context, idx: usize, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        let Some(path) = self.photos.get(idx).cloned() else {
            self.viewing = None;
            return;
        };
        let fav = self.favourites.contains(&path);
        if self.slideshow {
            markhor_render::set(ctx, markhor_theme::Rgba::rgb("#000000"));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
        }
        // v0.0.31 T11: icon toolbar (was text buttons of
        // uneven widths on an uneven row). Equal 36x36 buttons,
        // 18px centred icons, hover tooltips (drawn last, below);
        // back button, title and count share the same 36px row
        // box so everything is vertically centred together.
        // v0.0.160: the back button widens for the
        // measured "Photos" label (75 at font_size 17,
        // button 90 -> 115, title shifts right), the
        // count clamps right of a minimum title box
        // and ellipsises before the toolbar instead of
        // painting over the title on narrow windows.
        let count = format!("{} of {}{}", idx + 1, self.photos.len(), if self.slideshow { " · slideshow" } else { "" });
        let (count_w, _) = markhor_render::text_size(ctx, &m.font_family, m.font_size, markhor_render::Weight::Normal, &count);
        let zoom_text = format!("Zoom {:.0}%", if self.actual_size { 100.0 } else { self.zoom * 100.0 });
        let (zoom_w, _) = markhor_render::text_size(ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &zoom_text);
        let lines = self.lines_geometry(ctx, m, count_w.ceil() as i32, zoom_w.ceil() as i32);
        markhor_render::fill_rounded(ctx, 16.0, TB_Y as f64, lines.back_w as f64, TB_BTN as f64, m.control_radius, t.colors.c(&t.colors.surface));
        if !self.glyphs.draw(ctx, "lucide:chevron-left", 24.0, TB_Y as f64 + 10.0, 16.0, t.colors.c(&t.colors.text)) {
            markhor_render::draw_text_box_vcenter(ctx, 20.0, TB_Y as f64, 20.0, TB_BTN as f64, &m.font_family, m.heading_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), "‹", true);
        }
        markhor_render::draw_text_box_vcenter(ctx, 44.0, TB_Y as f64, (lines.back_w - 28 - m.spacing_md).max(0) as f64, TB_BTN as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), "Photos", false);
        self.hits.push(16, TB_Y, lines.back_w, TB_BTN, "back");
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let title_col = if self.slideshow { markhor_theme::Rgba(1.0, 1.0, 1.0, 1.0) } else { t.colors.c(&t.colors.text) };
        let toolbar = viewer_toolbar(w, lines.tb_btn, lines.tb_gap, fav, self.edit_open, self.show_info, self.slideshow);
        markhor_render::draw_text_box_vcenter(ctx, lines.title_x as f64, TB_Y as f64, lines.title_max, TB_BTN as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, title_col, &name, false);
        markhor_render::draw_text_box_vcenter(ctx, lines.count_x as f64, TB_Y as f64, lines.count_max, TB_BTN as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &count, false);
        // Active tool carries its glyph: filled
        // pair, never raw accent + white (dark
        // blue 3.65:1, yellow 1.4:1). Hover stays
        // a selection wash.
        let (tool_fill, tool_ink) = t.colors.accent_pair();
        for (bx, icon, action, _tip, active) in &toolbar {
            let hovered = self.tracker.pointer.map(|(px, py)| px >= *bx && px < bx + lines.tb_btn && py >= TB_Y && py < TB_Y + TB_BTN).unwrap_or(false);
            let bg = if *active {
                tool_fill
            } else if hovered {
                t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::HOVER_WASH_ALPHA)
            } else {
                t.colors.c(&t.colors.surface)
            };
            markhor_render::fill_rounded(ctx, *bx as f64, TB_Y as f64, lines.tb_btn as f64, TB_BTN as f64, m.control_radius, bg);
            let fg = if *active { tool_ink } else { t.colors.c(&t.colors.text) };
            draw_toolbar_icon(&mut self.glyphs, ctx, icon, *bx as f64 + lines.tb_btn as f64 / 2.0, TB_Y as f64 + TB_BTN as f64 / 2.0, 18.0_f64.min(lines.tb_btn as f64), fg, fav && *action == "favourite");
            self.hits.push(*bx, TB_Y, lines.tb_btn, TB_BTN, action);
        }
        let info_w = if self.show_info { 240 } else { 0 };
        // v0.0.161: panel width from the shared
        // lines geometry (widens/caps, neighbours
        // shift); stored for the press bound.
        self.edit_panel_w = lines.edit_panel_w;
        let edit_w = if self.edit_open { lines.edit_panel_w } else { 0 };
        let area_y = 56;
        let area_h = h - area_y - 52;
        let area_w = (w - info_w - edit_w).max(0);
        let base_img = self.image(&path, 1600);
        if let Some(img) = &base_img {
            self.last_base_dims = (img.width(), img.height());
        }
        // Live preview (v0.0.27 adjustments; v0.0.30 rotate/
        // crop): while the Edit panel is open and any edit is
        // pending, draw the transformed+adjusted copy instead
        // of the file's pixels. The file on disk is untouched
        // until Apply; closing the panel reverts the display.
        let crop_pending = self.pend_crop.is_some()
            || self.pend_crop_rect.map(|r| !r.is_full_frame()).unwrap_or(false);
        let img = match base_img {
            Some(img) if self.edit_open && (crop_pending || normalize_deg(self.pend_rotate) != 0 || self.pend_brightness != 0 || self.pend_contrast != 0 || self.pend_gray) => {
                let (b, c, g) = (self.pend_brightness, self.pend_contrast, self.pend_gray);
                let rect_key = self.pend_crop_rect.map(|r| format!("{:.3},{:.3},{:.3},{:.3}", r.x, r.y, r.w, r.h)).unwrap_or_else(|| "-".to_string());
                let key = format!("brightness={} contrast={} gray={} rotate={} crop={} rect={}", b, c, g, normalize_deg(self.pend_rotate), self.pend_crop_label, rect_key);
                let hit = matches!(&self.preview_cache, Some((p, k, _)) if *p == path && *k == key);
                if !hit {
                    let transformed = transformed_preview(&img, self.pend_rotate, self.pend_crop, self.pend_crop_rect);
                    let preview = match transformed {
                        Some(t) if b != 0 || c != 0 || g => adjusted_preview(&t, b, c, g).or(Some(t)),
                        other => other,
                    };
                    self.preview_cache = preview.map(|s| (path.clone(), key.clone(), s));
                }
                if key != self.preview_marker {
                    println!("PHOTOS_PREVIEW {}", key);
                    self.preview_marker = key;
                }
                match &self.preview_cache {
                    Some((_, _, surf)) => Some(surf.clone()),
                    None => Some(img),
                }
            }
            other => {
                if !self.preview_marker.is_empty() {
                    self.preview_marker.clear();
                    self.preview_cache = None;
                }
                other
            }
        };
        match img {
            Some(img) => {
                let iw = img.width() as f64;
                let ih = img.height() as f64;
                let fit = ((area_w - 120) as f64 / iw).min(area_h as f64 / ih).min(1.0);
                let scale = if self.actual_size { 1.0 } else { fit * self.zoom };
                let disp = ((area_w as f64 - iw * scale) / 2.0, area_y as f64 + (area_h as f64 - ih * scale) / 2.0, iw * scale, ih * scale);
                self.last_img_rect = Some(disp);
                ctx.save().unwrap();
                ctx.rectangle(0.0, area_y as f64, area_w as f64, area_h as f64);
                ctx.clip();
                ctx.translate(disp.0, disp.1);
                ctx.scale(scale, scale);
                let _ = ctx.set_source_surface(&img, 0.0, 0.0);
                let _ = ctx.paint();
                ctx.restore().unwrap();
                // Crop handles on the preview's edges (v0.0.30:
                // the preview IS the cropped image, so there is
                // nothing outside to dim): accent border,
                // rule-of-thirds lines, drag handles (corner +
                // edge midpoints, button_height/2 squares).
                if self.edit_open {
                    if self.pend_crop.is_some() || self.pend_crop_rect.is_some() {
                        let eff = CropRect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
                        let (cx, cy, cw, ch) = eff.to_px(disp);
                        ctx.save().unwrap();
                        ctx.rectangle(0.0, area_y as f64, area_w as f64, area_h as f64);
                        ctx.clip();
                        let scrim = markhor_theme::Rgba(0.0, 0.0, 0.0, 0.45);
                        for (rx, ry, rw, rh) in [
                            (disp.0, disp.1, disp.2, cy - disp.1),
                            (disp.0, cy + ch, disp.2, disp.1 + disp.3 - (cy + ch)),
                            (disp.0, cy, cx - disp.0, ch),
                            (cx + cw, cy, disp.0 + disp.2 - (cx + cw), ch),
                        ] {
                            if rw > 0.0 && rh > 0.0 {
                                markhor_render::set(ctx, scrim);
                                ctx.rectangle(rx, ry, rw, rh);
                                let _ = ctx.fill();
                            }
                        }
                        let accent = t.colors.c(&t.colors.accent);
                        markhor_render::set(ctx, accent.with_alpha(0.35));
                        ctx.set_line_width(1.0);
                        for i in 1..3 {
                            let gx = cx + cw * i as f64 / 3.0;
                            ctx.move_to(gx, cy);
                            ctx.line_to(gx, cy + ch);
                            let gy = cy + ch * i as f64 / 3.0;
                            ctx.move_to(cx, gy);
                            ctx.line_to(cx + cw, gy);
                        }
                        let _ = ctx.stroke();
                        markhor_render::stroke_rounded(ctx, cx, cy, cw, ch, m.radius_xs, accent, m.focus_ring_width);
                        let hs = m.button_height as f64 / 2.0;
                        for (hx, hy) in [
                            (cx, cy),
                            (cx + cw / 2.0, cy),
                            (cx + cw, cy),
                            (cx + cw, cy + ch / 2.0),
                            (cx + cw, cy + ch),
                            (cx + cw / 2.0, cy + ch),
                            (cx, cy + ch),
                            (cx, cy + ch / 2.0),
                        ] {
                            markhor_render::fill_rounded(ctx, hx - hs / 2.0, hy - hs / 2.0, hs, hs, m.radius_xs, accent);
                            markhor_render::stroke_rounded(ctx, hx - hs / 2.0, hy - hs / 2.0, hs, hs, m.radius_xs, t.colors.c(&t.colors.surface), 1.0);
                        }
                        ctx.restore().unwrap();
                    }
                }
            }
            None => {
                self.last_img_rect = None;
                // v0.0.188: pane-bounded empty state
                // (photos_empty_geom on the image
                // area; exact at 980, bounded when
                // Info/Edit panels squeeze it).
                let g = photos_empty_geom(0, area_w, m);
                let log = format!(
                    "kind=viewer px=0 pw={} cx={} w={} info_w={} edit_w={}",
                    area_w, g.cx, g.w, info_w, edit_w);
                if log != self.empty_log {
                    println!("PHOTOS_EMPTY {}", log);
                    self.empty_log = log;
                }
                if is_raw(&path) {
                    let ext = path.extension().map(|e| e.to_string_lossy().to_uppercase()).unwrap_or_default();
                    markhor_appkit::empty_state_w(ctx, &mut self.icons, "image", "RAW photo \u{2014} not supported yet",
                        &format!("This {} file needs a camera-RAW decoder, which is not installed. The file itself is untouched; a JPEG export from your camera will open here.", ext),
                        g.cx as f64, h as f64 / 2.0, g.w as f64, m, t);
                } else {
                    markhor_appkit::empty_state_w(ctx, &mut self.icons, "image", "Cannot display this image", "The file is damaged or its format could not be decoded on this system.", g.cx as f64, h as f64 / 2.0, g.w as f64, m, t);
                }
            }
        }
        if self.show_info {
            let (iw, ih, size, date) = photo_info(&path);
            let info_x = w - edit_w - info_w;
            let ix = info_x + 16;
            markhor_render::set(ctx, t.colors.c(&t.colors.surface).with_alpha(0.8));
            ctx.rectangle(info_x as f64, area_y as f64, info_w as f64, area_h as f64);
            let _ = ctx.fill();
            markhor_render::draw_text_box(ctx, ix as f64, (area_y + 14) as f64, lines.info_max, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Info", false);
            let lines = [
                format!("Name: {}", name),
                format!("Dimensions: {} × {}", iw, ih),
                format!("Size: {:.1} KB", size as f64 / 1024.0),
                format!("Modified: {}", date),
                format!("Favourite: {}", if fav { "yes" } else { "no" }),
            ];
            let mut ly = area_y + 44;
            for line in &lines {
                // v0.0.160: advance by the wrapped
                // height actually used (34 floor keeps
                // the default pitch; a two-line wrap at
                // font_size 17 no longer overlaps the
                // next line).
                let used = markhor_render::draw_text_multiline(ctx, ix as f64, ly as f64, pane_text_w(info_w, 32) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), line, 2, false);
                ly += 34.max(used.ceil() as i32 + m.spacing_sm);
            }
            ly += markhor_render::draw_text_multiline(ctx, ix as f64, ly as f64, pane_text_w(info_w, 32) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &path.to_string_lossy(), 3, false).ceil() as i32 + 12;
            // EXIF (async) + luminance histogram.
            self.ensure_exif(&path);
            if let Some(exif) = self.exif_cache.get(&path).cloned() {
                if exif.is_empty() {
                    markhor_render::draw_text_box(ctx, ix as f64, ly as f64, pane_text_w(info_w, 32) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "No EXIF data", false);
                    ly += m.spacing_xl.max(0);
                } else {
                    for line in &exif {
                        let used = markhor_render::draw_text_multiline(ctx, ix as f64, ly as f64, pane_text_w(info_w, 32) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), line, 2, false);
                        ly += 24.max(used.ceil() as i32 + 4);
                    }
                }
            } else {
                markhor_render::draw_text_box(ctx, ix as f64, ly as f64, pane_text_w(info_w, 32) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Reading EXIF…", false);
                ly += m.spacing_xl.max(0);
            }
            if let Some(img) = self.thumb(&path) {
                let bins = histogram_bins(&img);
                let max_bin = bins.iter().max().copied().unwrap_or(1).max(1);
                ly += m.spacing_sm.max(0);
                markhor_render::draw_text_box(ctx, ix as f64, ly as f64, pane_text_w(info_w, 32) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Histogram", false);
                ly += (m.small_font_size * m.line_height_factor).ceil() as i32 + m.spacing_sm.max(0);
                let chart_w = pane_text_w(info_w, 32).max(32);
                let chart_h = 56;
                markhor_render::fill_rounded(ctx, ix as f64, ly as f64, chart_w as f64, chart_h as f64, 6.0, t.colors.c(&t.colors.surface).with_alpha(0.9));
                let bin_w = chart_w as f64 / 32.0;
                for (i, count) in bins.iter().enumerate() {
                    let bh = (*count as f64 / max_bin as f64) * (chart_h as f64 - 6.0);
                    if bh > 0.5 {
                        markhor_render::fill_rounded(ctx, ix as f64 + i as f64 * bin_w + 0.5,
                            ly as f64 + chart_h as f64 - 3.0 - bh,
                            (bin_w - 1.0).max(1.0), bh, 1.0,
                            t.colors.c(&t.colors.text_secondary).with_alpha(0.85));
                    }
                }
            }
        }
        // v0.0.188: nav buttons bounded inside the
        // image area (viewer_nav_geom).
        let (prev_w, next_x, next_w) = viewer_nav_geom(area_w);
        markhor_appkit::button(ctx, &mut self.hits, 16, h / 2 - 20, prev_w, "‹", false, "prev", m, t);
        markhor_appkit::button(ctx, &mut self.hits, next_x, h / 2 - 20, next_w, "›", false, "next", m, t);
        // Bottom bar: zoom + delete. v0.0.202:
        // positions/widths from the bounded lines
        // geometry (exact 16/68/120 full-size,
        // proportionally shrunk at narrow so Zoom
        // and status reserve their text width and
        // no label paints under Move to Trash).
        markhor_appkit::button(ctx, &mut self.hits, 16, h - 42, lines.minus_w, "−", false, "zoom:-", m, t);
        markhor_appkit::button(ctx, &mut self.hits, lines.plus_x, h - 42, lines.plus_w, "+", false, "zoom:+", m, t);
        markhor_appkit::button(ctx, &mut self.hits, lines.actual_x, h - 42, lines.actual_w.min(pane_text_w(w, 136)), if self.actual_size { "Fit" } else { "Actual size" }, false, "zoom", m, t);
        // v0.0.160: Zoom label bounded, status shifts
        // right for it (109 at font_size 17, status
        // 340 -> 361) instead of painting under it.
        markhor_render::draw_text_box(ctx, lines.zoom_x as f64, (h - 34) as f64, lines.zoom_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &zoom_text, false);
        if !self.status.is_empty() {
            markhor_render::draw_text_box(ctx, lines.status_x as f64, (h - 34) as f64, lines.status_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.status, false);
        }
        markhor_appkit::button(ctx, &mut self.hits, lines.trash_x, h - 42, lines.trash_w.min(pane_text_w(w, 32)), if self.trash_view { "Restore" } else { "Move to Trash" }, false, if self.trash_view { "trash:restore" } else { "trash" }, m, t);
        if self.edit_open {
            self.draw_edit_panel(ctx, &path, edit_w, area_y, area_h, m, t);
        }
        // Hover tooltip for the icon toolbar (v0.0.31 T11),
        // drawn last so the image/panels never cover it. Only
        // while the pointer is actually over that button.
        if let (Some(tip_action), Some((px, py))) = (self.hover_tip.clone(), self.tracker.pointer) {
            for (bx, _icon, action, tip, _active) in viewer_toolbar(w, lines.tb_btn, lines.tb_gap, fav, self.edit_open, self.show_info, self.slideshow) {
                if action == tip_action && px >= bx && px < bx + lines.tb_btn && py >= TB_Y && py < TB_Y + TB_BTN {
                    let (tw, _) = markhor_render::text_size(ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &tip);
                    let tip_w = tw + 20.0;
                    let tip_x = (bx as f64 + lines.tb_btn as f64 / 2.0 - tip_w / 2.0).clamp(8.0, (w as f64 - tip_w - 8.0).max(8.0));
                    let tip_y = TB_Y as f64 + TB_BTN as f64 + 8.0;
                    markhor_render::fill_rounded(ctx, tip_x, tip_y, tip_w, 26.0, m.control_radius, t.colors.c(&t.colors.surface));
                    markhor_render::stroke_rounded(ctx, tip_x, tip_y, tip_w, 26.0, m.control_radius, t.colors.c(&t.colors.border).with_alpha(0.9), 1.0);
                    markhor_render::draw_text_box_vcenter(ctx, tip_x, tip_y, tip_w, 26.0, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &tip, true);
                }
            }
        }
    }

    /// One adjustment slider row: [−] track [+] with the value in
    /// the label row above (drawn by the caller). The track hit
    /// rect is stored for drag geometry; it is a Button-kind hit
    /// so Tab focus reaches it (Left/Right then adjust, see key()).
    fn draw_slider(&mut self, ctx: &cairo::Context, px: i32, cy: i32, pw: i32, contrast: bool, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let bh = m.button_height;
        let (dec, inc, action) = if contrast {
            ("photoedit:contrast-dec", "photoedit:contrast-inc", "photoedit:contrast-slider")
        } else {
            ("photoedit:brightness-dec", "photoedit:brightness-inc", "photoedit:brightness-slider")
        };
        let value = if contrast { self.pend_contrast } else { self.pend_brightness };
        markhor_appkit::button(ctx, &mut self.hits, px, cy, 36, "−", false, dec, m, t);
        markhor_appkit::button(ctx, &mut self.hits, px + pw - 36, cy, 36, "+", false, inc, m, t);
        let hit = (px + 44, cy, pane_text_w(pw, 88), bh);
        if contrast {
            self.contrast_slider_rect = Some(hit);
        } else {
            self.brightness_slider_rect = Some(hit);
        }
        self.hits.push(hit.0, hit.1, hit.2, hit.3, action);
        let (track_x, track_w, centre_y, knob_r) = slider_track(hit, bh);
        let track_h = (bh as f64 / 6.0).max(4.0);
        markhor_render::fill_rounded(ctx, track_x, centre_y - track_h / 2.0, track_w, track_h, m.radius_xs, t.colors.c(&t.colors.border).with_alpha(0.6));
        let knob_x = slider_x_for_value(value, track_x, track_w);
        let zero_x = slider_x_for_value(0, track_x, track_w);
        // Filled span from the centre (0) to the knob.
        let (fx, fw) = if knob_x >= zero_x { (zero_x, knob_x - zero_x) } else { (knob_x, zero_x - knob_x) };
        if fw > 0.0 {
            markhor_render::fill_rounded(ctx, fx, centre_y - track_h / 2.0, fw, track_h, m.radius_xs, t.colors.c(&t.colors.accent));
        }
        markhor_render::fill_rounded(ctx, zero_x - 1.0, centre_y - track_h, 2.0, track_h * 2.0, m.radius_xs, t.colors.c(&t.colors.text_secondary).with_alpha(0.7));
        markhor_render::fill_rounded(ctx, knob_x - knob_r, centre_y - knob_r, knob_r * 2.0, knob_r * 2.0, knob_r, t.colors.c(&t.colors.surface));
        markhor_render::stroke_rounded(ctx, knob_x - knob_r, centre_y - knob_r, knob_r * 2.0, knob_r * 2.0, knob_r, t.colors.c(&t.colors.accent), m.focus_ring_width);
    }

    /// Edit panel (260px, right of the image; Info sits between
    /// image and Edit when both are open). Rows advance by
    /// m.button_height + fixed gaps, so every control rect is an
    /// exact function of w, area_y and the button_height token.
    /// Layout (bh = button_height, px = w-244, pw = 228):
    ///   Done        (px+164, area_y+10, 64×bh)
    ///   Rotate btns y=area_y+42+18, Crop btns +bh+8+18 (2 rows,
    ///   3 across: Original/Free/1:1, 4:3/16:9/size-text),
    ///   Brightness slider, Contrast slider (each label 18 +
    ///   row bh), Grayscale, Apply, Undo|Revert, History list
    ///   (newest first, as many 30px entries as fit).
    fn draw_edit_panel(&mut self, ctx: &cairo::Context, path: &PathBuf, edit_w: i32, area_y: i32, area_h: i32, m: &markhor_theme::Metrics, t: &markhor_theme::Theme) {
        let (w, bh) = (self.w, m.button_height);
        let x0 = w - edit_w;
        let px = x0 + 16;
        // v0.0.161: shared lines geometry — panel
        // widens for measured half labels, crop
        // reflows fewer per row, value column widens
        // for "Original"; hit rects are the painted
        // rects (appkit button registers its own).
        let lines = self.lines_geometry(ctx, m, 0, 0);
        let pw = lines.edit_pw; // 228 at the default panel width
        let half = lines.edit_half; // 110 at default
        let gap = m.spacing_sm;
        // v0.0.160: label rows advance by the small
        // line height at font_size 17 (18 floor keeps
        // the default pitch). v0.0.162: when the
        // whole panel (controls + History hint) does
        // not fit the area, edit_vertical switches
        // to the compact pitch so the hint is
        // visible and no control is clipped.
        let label_pitch_normal = 18.max((m.small_font_size * m.line_height_factor).ceil() as i32 + m.spacing_xs);
        let (hint_h, _, _) = markhor_render::wrapped_text_height(ctx, pw as f64,
            &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
            "No edits yet — Apply backs up the original first.", 0);
        let vert = edit_vertical(area_h, bh, m.spacing_xs, m.spacing_sm,
            (m.small_font_size * m.line_height_factor).ceil() as i32,
            label_pitch_normal, edit_label_ink_bottom(ctx, m),
            lines.edit_rotate_cols, lines.edit_crop_cols,
            lines.edit_undo_cols, hint_h.ceil() as i32);
        let label_pitch = vert.label_pitch;
        // Tight tier control rows are shorter than
        // the button_height token (see
        // edit_vertical); paint and register hits
        // through a metrics clone carrying that row
        // height so painted and hit rects agree.
        // The Done header button keeps the token.
        let bh = vert.bh;
        let mut m_row = m.clone();
        m_row.button_height = bh;
        if self.history_for.as_ref() != Some(path) {
            self.history_entries = history_entries(&history_file(), path);
            self.history_for = Some(path.clone());
            // v0.0.103: a changed photo (or an
            // apply/undo/revert) never opens mid-scroll.
            self.hist_scroll = 0;
            self.hist_sb_drag = None;
        }
        markhor_render::set(ctx, t.colors.c(&t.colors.surface).with_alpha(0.8));
        ctx.rectangle(x0 as f64, area_y as f64, edit_w as f64, area_h as f64);
        let _ = ctx.fill();
        // v0.0.161: clip the panel to its area so a
        // reflowed (stacked) panel at large text on a
        // short/narrow window never paints its last
        // rows over the viewer bottom bar.
        ctx.save().unwrap();
        ctx.rectangle(x0 as f64, area_y as f64, edit_w as f64, area_h as f64);
        ctx.clip();
        // v0.0.188: Done grows to its measured
        // label (64 floor, right edge exact at
        // default; the fixed 64 ellipsised at
        // font_size 17), heading ellipsises before it.
        let done_w = 64.max(markhor_appkit::button_width(ctx, "Done", m))
            .min(pw.max(0));
        markhor_render::draw_text_box(ctx, px as f64, (area_y + 14) as f64, pane_text_w(pw - done_w, m.spacing_sm) as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), "Edit", false);
        markhor_appkit::button(ctx, &mut self.hits, px + pw - done_w, area_y + 10, done_w, "Done", false, "photoedit:done", m, t);
        let label = |ctx: &cairo::Context, y: i32, text: &str| {
            // v0.0.160: bounded before the value column.
            markhor_render::draw_text_box(ctx, px as f64, y as f64, lines.edit_label_max, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), text, false);
        };
        let value_label = |ctx: &cairo::Context, y: i32, text: &str| {
            markhor_render::draw_text_box(ctx, (px + pw - lines.edit_value_w) as f64, y as f64, lines.edit_value_w as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), text, true);
        };
        // Rotate (pending angle in the label row).
        let mut cy = area_y + vert.start_off;
        label(ctx, cy, "Rotate");
        value_label(ctx, cy, &format!("{:+}°", self.pend_rotate));
        cy += label_pitch;
        if lines.edit_rotate_cols == 2 {
            markhor_appkit::button(ctx, &mut self.hits, px, cy, half, "Rotate Left", false, "photoedit:rotate-left", &m_row, t);
            markhor_appkit::button(ctx, &mut self.hits, px + half + gap, cy, pw - half - gap, "Rotate Right", false, "photoedit:rotate-right", &m_row, t);
            cy += bh + vert.vgap;
        } else {
            markhor_appkit::button(ctx, &mut self.hits, px, cy, pw, "Rotate Left", false, "photoedit:rotate-left", &m_row, t);
            markhor_appkit::button(ctx, &mut self.hits, px, cy + bh + vert.vgap, pw, "Rotate Right", false, "photoedit:rotate-right", &m_row, t);
            cy += 2 * (bh + vert.vgap);
        }
        // Crop: presets + Free; dragging the overlay also goes Free.
        label(ctx, cy, "Crop");
        value_label(ctx, cy, &self.pend_crop_label.clone());
        cy += label_pitch;
        let size_text = match self.pend_crop_rect {
            Some(r) => format!("{}% × {}%", (r.w * 100.0).round() as i32, (r.h * 100.0).round() as i32),
            None => "or drag".to_string(),
        };
        let crop_cells: [(&str, bool, &str); 5] = [
            ("Original", self.pend_crop.is_none() && self.pend_crop_rect.is_none(), "photoedit:crop:original"),
            ("Free", self.pend_crop_rect.is_some(), "photoedit:crop:free"),
            ("1:1", self.pend_crop == Some((1, 1)), "photoedit:crop:1x1"),
            ("4:3", self.pend_crop == Some((4, 3)), "photoedit:crop:4x3"),
            ("16:9", self.pend_crop == Some((16, 9)), "photoedit:crop:16x9"),
        ];
        let cols = lines.edit_crop_cols.max(1);
        let cell_w = lines.edit_crop_cell_w;
        // Reflowed crop rows take tighter gaps so the
        // extra row does not push History off-panel.
        let crop_gap = vert.crop_gap;
        let crop_after = vert.crop_after;
        for (i, (label_text, active, action)) in crop_cells.iter().enumerate() {
            let col = i as i32 % cols;
            let row = i as i32 / cols;
            let cx = px + col * (cell_w + gap);
            let cw_cell = if col == cols - 1 { pw - col * (cell_w + gap) } else { cell_w };
            markhor_appkit::button(ctx, &mut self.hits, cx, cy + row * (bh + crop_gap), cw_cell, label_text, *active, action, &m_row, t);
        }
        let size_col = 5 % cols;
        let size_row = 5 / cols;
        let size_x = px + size_col * (cell_w + gap);
        let size_w = if size_col == cols - 1 { pw - size_col * (cell_w + gap) } else { cell_w };
        markhor_render::draw_text_box_vcenter(ctx, size_x as f64, (cy + size_row * (bh + crop_gap)) as f64, size_w as f64, bh as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &size_text, true);
        let crop_rows = (6 + cols - 1) / cols;
        cy += crop_rows * bh + (crop_rows - 1) * crop_gap + crop_after;
        // Brightness / contrast sliders (steppers kept at the ends).
        for contrast in [false, true] {
            label(ctx, cy, if contrast { "Contrast" } else { "Brightness" });
            value_label(ctx, cy, &format!("{:+}", if contrast { self.pend_contrast } else { self.pend_brightness }));
            cy += label_pitch;
            self.draw_slider(ctx, px, cy, pw, contrast, &m_row, t);
            cy += bh + vert.slider_gap;
        }
        cy += vert.slider_extra;
        // Grayscale, Apply, Undo | Revert.
        markhor_appkit::button(ctx, &mut self.hits, px, cy, pw, if self.pend_gray { "Grayscale: On" } else { "Grayscale: Off" }, self.pend_gray, "photoedit:grayscale", &m_row, t);
        cy += bh + vert.gray_gap;
        markhor_appkit::button(ctx, &mut self.hits, px, cy, pw, "Apply", true, "photoedit:apply", &m_row, t);
        cy += bh + vert.apply_gap;
        let undoable = self.history_entries.last().map(|e| e.snapshot.is_some()).unwrap_or(false);
        let undo_state = markhor_appkit::ControlState { disabled: !undoable, ..Default::default() };
        let backup = has_backup(path);
        let revert_state = markhor_appkit::ControlState { disabled: !backup, ..Default::default() };
        if lines.edit_undo_cols == 2 {
            markhor_appkit::button_state(ctx, &mut self.hits, px, cy, half, "Undo Edit", false, "photoedit:undo", undo_state, &m_row, t);
            markhor_appkit::button_state(ctx, &mut self.hits, px + half + gap, cy, pw - half - gap, "Revert", false, "photoedit:revert", revert_state, &m_row, t);
            cy += bh + vert.undo_after;
        } else {
            markhor_appkit::button_state(ctx, &mut self.hits, px, cy, pw, "Undo Edit", false, "photoedit:undo", undo_state, &m_row, t);
            markhor_appkit::button_state(ctx, &mut self.hits, px, cy + bh + vert.vgap, pw, "Revert", false, "photoedit:revert", revert_state, &m_row, t);
            cy += 2 * bh + vert.vgap + vert.undo_after;
        }
        // Edit history, newest first.
        label(ctx, cy, "History");
        value_label(ctx, cy, &format!("{} edit{}", self.history_entries.len(), if self.history_entries.len() == 1 { "" } else { "s" }));
        cy += label_pitch;
        let bottom = area_y + area_h - 8;
        if self.history_entries.is_empty() {
            self.hist_max = 0;
            self.hist_visible = 0;
            // Paint the note only when it fits above
            // the panel bottom (v0.0.162 compact
            // pitch makes it fit narrow + large text
            // + Info open; the guard stays for
            // degenerate short windows, where
            // half-clipped ink is worse than omitting).
            let (note_h, _, _) = markhor_render::wrapped_text_height(ctx, pw as f64,
                &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
                "No edits yet — Apply backs up the original first.", 0);
            if cy + note_h.ceil() as i32 <= bottom {
                markhor_render::draw_text_multiline(ctx, px as f64, cy as f64, pw as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "No edits yet — Apply backs up the original first.", 0, false);
            }
        } else {
            // v0.0.103: every entry newest-first in the
            // same viewport (was rev().take(fit - 1)
            // plus "+N earlier edits"), scrolling in row
            // units with a gutter thumb; the "+N" line's
            // slot is now a row, and when every entry
            // fits the layout is unchanged (no thumb).
            let visible = ((bottom - cy) / hist_pitch(&m)).max(0);
            let total = self.history_entries.len();
            self.hist_list_x = px;
            self.hist_list_w = pw;
            self.hist_list_y = cy;
            self.hist_visible = visible;
            self.hist_max = hist_max(total, visible);
            self.hist_scroll = self.hist_scroll.clamp(0, self.hist_max);
            let off = self.hist_scroll as usize;
            let entries: Vec<HistoryEntry> = self.history_entries.iter().rev()
                .skip(off).take(visible.max(0) as usize).cloned().collect();
            for e in &entries {
                markhor_render::draw_text_box(ctx, px as f64, cy as f64, pw as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &e.summary, false);
                markhor_render::draw_text_box(ctx, px as f64, (cy + hist_ts_off(&m)) as f64, pw as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &fmt_ts(e.ts), false);
                cy += hist_pitch(&m);
            }
            if self.hist_scrollbar_shown(m) {
                if let Some(sb) = hist_scrollbar(px, pw, self.hist_list_y, visible, total, self.hist_scroll, &self.theme.metrics) {
                    markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64, markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0, t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
                }
            }
        }
        ctx.restore().unwrap();
        // Status lives in the viewer bottom bar.
    }

    // ---- Item I1/I3: photo context menu ----

    fn open_photo_menu(&mut self, idx: usize, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        self.menu_photo = Some(idx);
        let fav = self.photos.get(idx).map(|p| self.favourites.contains(p)).unwrap_or(false);
        let backup = self.photos.get(idx).map(|p| has_backup(p)).unwrap_or(false);
        let mut items = vec![
            MenuItem::new("Open in Preview", "ctx:preview"),
            MenuItem::new(if fav { "Remove from Favourites" } else { "Add to Favourites" }, "ctx:favourite"),
            MenuItem::new("Edit Photo", "ctx:edit-photo"),
            MenuItem::new("Rotate", "ctx:rotate"),
            if backup { MenuItem::new("Revert to Original", "ctx:revert") } else { MenuItem::disabled("Revert to Original", "ctx:revert") },
            if self.photos.get(idx).map(|p| history_entries(&history_file(), p).last().map(|e| e.snapshot.is_some()).unwrap_or(false)).unwrap_or(false) {
                MenuItem::new("Undo Last Edit", "ctx:undo-edit")
            } else {
                MenuItem::disabled("Undo Last Edit", "ctx:undo-edit")
            },
            MenuItem::new("Get Info", "ctx:info"),
            MenuItem::new("Slideshow from Here", "ctx:slideshow"),
        ];
        if self.albums.is_empty() {
            items.push(MenuItem::disabled("Add to Album", "ctx:none"));
        } else {
            let subs: Vec<MenuItem> = self.albums.iter().enumerate().map(|(i, a)| MenuItem::new(&a.name, &format!("ctx:album:{}", i))).collect();
            items.push(MenuItem::submenu("Add to Album", subs));
        }
        if self.album_view.is_some() {
            items.push(MenuItem::new("Remove from Album", "ctx:album-remove"));
        }
        items.push(MenuItem::new("Set as Wallpaper", "ctx:wallpaper"));
        items.push(MenuItem::new("Show in Files", "ctx:show-files"));
        items.push(MenuItem::separator());
        if self.trash_view {
            items.push(MenuItem::new("Restore", "ctx:restore"));
            items.push(MenuItem::new("Delete Permanently", "ctx:delete-permanent"));
        } else {
            items.push(MenuItem::new("Move to Trash", "ctx:trash"));
        }
        self.menu.open(&self.conn, x, y, items);
        println!("PHOTOS_MENU idx={}", idx);
    }

    fn photos_menu_action(&mut self, action: &str) {
        let Some(i) = self.menu_photo else { return };
        let Some(p) = self.photos.get(i).cloned() else { return };
        match action {
            "ctx:favourite" => {
                self.toggle_favourite(&p);
                if self.fav_view {
                    self.rescan();
                }
            }
            "ctx:rotate" => match rotate_file(&p) {
                Ok(()) => {
                    self.mem_cache.clear();
                    self.history_for = None;
                    self.status = "Rotated".into();
                }
                Err(e) => self.status = format!("Rotate failed: {}", e),
            },
            "ctx:edit-photo" => {
                self.viewing = Some(i);
                self.slideshow = false;
                self.open_edit();
            }
            "ctx:revert" => self.revert_path(&p),
            "ctx:undo-edit" => self.undo_path(&p),
            "ctx:info" => {
                self.viewing = Some(i);
                self.show_info = true;
                self.reset_pending();
            }
            "ctx:slideshow" => {
                self.viewing = Some(i);
                self.slideshow = true;
                self.slide_at = std::time::Instant::now();
                self.reset_pending();
            }
            "ctx:album-remove" => {
                if let Some(ai) = self.album_view {
                    if let Some(a) = self.albums.get_mut(ai) {
                        a.photos.retain(|x| x != &p);
                    }
                    {
                        self.save();
                        self.status = "Removed from album".into();
                        self.rescan();
                    }
                }
            }
            _ if action.starts_with("ctx:album:") => {
                if let Ok(ai) = action.trim_start_matches("ctx:album:").parse::<usize>() {
                    if let Some(a) = self.albums.get_mut(ai) {
                        if !a.photos.contains(&p) {
                            a.photos.push(p.clone());
                        }
                        let aname = a.name.clone();
                        self.save();
                        println!("PHOTOS_ALBUM_ADD album={} path={}", aname, p.to_string_lossy());
                        self.status = format!("Added to {}", aname);
                    }
                }
            }
            "ctx:preview" => {
                let sibling = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|d| d.join("markhor-preview"))).filter(|p| p.exists());
                let program = sibling.unwrap_or_else(|| PathBuf::from("markhor-preview"));
                let ok = markhor_core::apps::launch(&[program.to_string_lossy().to_string(), p.to_string_lossy().to_string()]);
                println!("PHOTOS_PREVIEW path={} ok={}", p.to_string_lossy(), ok);
                self.status = if ok { "Opened in Preview".into() } else { "Could not open Preview".into() };
            }
            "ctx:wallpaper" => {
                // v0.0.229: register (byte-exact copy into
                // the wallpapers dir; JPEG/WebP render
                // in-process) + apply to All Places via
                // the v2 store. The old code wrote the
                // absolute path to key "0" only, so other
                // Places and JPEGs silently failed while
                // the status claimed success.
                match markhor_theme::wallpaper::register_image(&p) {
                    Ok(name) => {
                        let cur = markhor_theme::wallpaper::Store::load()
                            .effective_default(&self.theme.theme);
                        let mut spec = markhor_theme::wallpaper::Spec::image(&name);
                        spec.mode = cur.mode;
                        spec.bg = cur.bg.clone();
                        match markhor_theme::wallpaper::Store::load().apply(
                            spec,
                            markhor_theme::wallpaper::Scope::AllSpaces,
                            0,
                        ) {
                            Ok(()) => {
                                let _ = markhor_ipc::call("wm", &serde_json::json!({"cmd": "reload-wallpaper"}));
                                println!("PHOTOS_WALLPAPER file={} scope=all", name);
                                self.status = "Wallpaper set for all Places".into();
                            }
                            Err(e) => self.status = format!("Wallpaper failed: {}", e),
                        }
                    }
                    Err(e) => self.status = format!("Wallpaper failed: {}", e),
                }
            }
            "ctx:show-files" => {
                if let Some(parent) = p.parent() {
                    let sibling = std::env::current_exe().ok().and_then(|exe| exe.parent().map(|d| d.join("markhor-files"))).filter(|p| p.exists());
                    let program = sibling.unwrap_or_else(|| PathBuf::from("markhor-files"));
                    let ok = markhor_core::apps::launch(&[program.to_string_lossy().to_string(), parent.to_string_lossy().to_string()]);
                    println!("PHOTOS_SHOW_FILES dir={} ok={}", parent.to_string_lossy(), ok);
                    if !ok { self.status = "Could not open Files".into(); }
                }
            }
            "ctx:restore" => {
                match restore_trashed(&p) {
                    Ok(restored) => {
                        println!("PHOTOS_RESTORE path={}", restored.to_string_lossy());
                        self.status = format!("Restored to {}", restored.to_string_lossy());
                        self.viewing = None;
                        self.rescan();
                    }
                    Err(e) => self.status = e,
                }
            }
            "ctx:delete-permanent" => {
                if self.confirm_delete.as_ref() == Some(&p) {
                    self.confirm_delete = None;
                    let info_name = p.file_name().map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let _ = std::fs::remove_file(&p);
                    let _ = std::fs::remove_file(
                        trash_info_dir().join(format!("{}.trashinfo", info_name)));
                    println!("PHOTOS_DELETE_PERMANENT path={}", p.to_string_lossy());
                    self.status = "Deleted permanently".into();
                    self.viewing = None;
                    self.rescan();
                } else {
                    self.confirm_delete = Some(p.clone());
                    self.status = "Delete permanently? Choose Delete Permanently again to confirm.".into();
                }
            }
            "ctx:trash" => {
                let home = PathBuf::from(std::env::var("HOME").unwrap_or_default());
                let files_dir = home.join(".local/share/Trash/files");
                let info_dir = home.join(".local/share/Trash/info");
                let _ = std::fs::create_dir_all(&files_dir);
                let _ = std::fs::create_dir_all(&info_dir);
                let name = p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                let mut target = files_dir.join(&name);
                let mut n = 2;
                while target.exists() {
                    target = files_dir.join(format!("{} {}", name, n));
                    n += 1;
                }
                if std::fs::rename(&p, &target).is_ok() {
                    let stamp = std::process::Command::new("date").arg("+%Y-%m-%dT%H:%M:%S").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
                    let info = format!("[Trash Info]\nPath={}\nDeletionDate={}\n", p.to_string_lossy(), stamp);
                    let _ = std::fs::write(info_dir.join(format!("{}.trashinfo", target.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default())), info);
                    for a in &mut self.albums {
                        a.photos.retain(|x| x != &p);
                    }
                    self.favourites.retain(|x| x != &p);
                    self.save();
                    println!("PHOTOS_TRASH path={}", p.to_string_lossy());
                    self.status = "Moved to Trash".into();
                    self.viewing = None;
                    self.rescan();
                }
            }
            _ => {}
        }
        self.draw();
    }

    fn open_folder_panel(&mut self, purpose: u8) {
        self.panel_purpose = purpose;
        let home = markhor_core::home_dir();
        let start = if home.join("Pictures").is_dir() {
            home.join("Pictures")
        } else {
            home
        };
        let mut spec = markhor_appkit::PanelSpec::open_file(
            if purpose == 0 { "Import Photos" } else { "Add Folder" },
            start,
        );
        spec.kind = markhor_appkit::PanelKind::OpenFolder;
        spec.extensions = markhor_theme::wallpaper::IMAGE_EXTS
            .iter()
            .map(|e| e.to_string())
            .collect();
        spec.filter_label = "Folders".into();
        spec.choose_label = if purpose == 0 { "Import" } else { "Add" }.into();
        self.panel = Some(markhor_appkit::OpenPanel::new(spec));
        self.log_panel();
    }

    fn log_panel(&mut self) {
        if let Some(panel) = &self.panel {
            let line = panel.log_line(
                self.w,
                self.h,
                &self.theme.metrics,
            );
            if line != self.panel_log {
                self.panel_log = line.clone();
                println!("PHOTOS_{}", line);
            }
        }
    }

    fn panel_outcome(&mut self, outcome: Option<markhor_appkit::PanelOutcome>) {
        match outcome {
            None => {}
            Some(markhor_appkit::PanelOutcome::Cancelled) => {
                // Cancel writes nothing: no import, no
                // folder save, status untouched.
                self.panel = None;
                println!("PHOTOS_PANEL_CANCEL purpose={}", self.panel_purpose);
            }
            Some(markhor_appkit::PanelOutcome::Chosen(path)) => {
                self.panel = None;
                if self.panel_purpose == 0 {
                    if self.import_job.is_some() {
                        self.status = "Import already running".into();
                    } else {
                        let progress = std::sync::Arc::new(
                            std::sync::Mutex::new((0usize, 0usize)));
                        let cancel = std::sync::Arc::new(
                            std::sync::atomic::AtomicBool::new(false));
                        let (tx, rx) = std::sync::mpsc::channel();
                        {
                            let (progress, cancel) = (progress.clone(), cancel.clone());
                            std::thread::spawn(move || {
                                let result = import_folder_progress(&path, &progress, &cancel);
                                let _ = tx.send(result);
                            });
                        }
                        self.import_job = Some((progress, cancel, rx));
                        self.status = "Importing…".into();
                        println!("PHOTOS_IMPORT_START");
                    }
                } else if path.is_dir() && !self.folders.contains(&path) {
                    self.folders.push(path);
                    save_folders(&self.folders);
                    self.rescan();
                    self.status = "Folder added".into();
                } else {
                    self.status = "Folder already in the library".into();
                }
            }
        }
        self.log_panel();
        self.draw();
    }

    /// R7: dropped image files add their folder to the
    /// library and open the first photo; dropped folders
    /// are added as library folders. Nothing is copied or
    /// moved (Copy negotiation), matching Music.
    fn drop_paths(&mut self, paths: Vec<std::path::PathBuf>) {
        let mut first: Option<PathBuf> = None;
        let mut added = 0usize;
        for p in &paths {
            let folder = if p.is_dir() { Some(p.clone()) }
                else if markhor_theme::wallpaper::is_image_name(&p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()) {
                    if first.is_none() { first = Some(p.clone()); }
                    p.parent().map(|d| d.to_path_buf())
                } else { None };
            if let Some(f) = folder {
                if !self.folders.contains(&f) {
                    self.folders.push(f);
                    added += 1;
                }
            }
        }
        println!("PHOTOS_XDND_DROPPED paths={} folders_added={} first={}",
            paths.len(), added,
            first.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default());
        if added == 0 && first.is_none() {
            self.status = "That drop had no photos".into();
            self.draw();
            return;
        }
        if added > 0 { save_folders(&self.folders); }
        self.album_view = None;
        self.fav_view = false;
        self.trash_view = false;
        self.filter = None;
        self.f_search.clear();
        self.f_search_c = 0;
        self.rescan();
        if let Some(f) = &first {
            self.viewing = self.photos.iter().position(|p| p == f);
        }
        self.status = if added > 0 { "Folder added from drop".into() } else { String::new() };
        self.draw();
    }

    fn act(&mut self, action: &str) {
        if action == "about" {
            markhor_core::apps::launch(&["markhor-settings".into(), "--about-app".into(), "markhor-photos".into()]);
            return;
        }
        if action.starts_with("photoedit:") {
            self.photoedit_action(action);
        } else if action == "edit-photo" {
            // Viewer toolbar / global Image menu: edit the viewed
            // photo (or open the first one from the grid).
            if self.viewing.is_none() && !self.photos.is_empty() {
                self.viewing = Some(0);
            }
            if self.viewing.is_some() {
                if self.edit_open {
                    self.edit_open = false;
                    self.reset_pending();
                } else {
                    self.open_edit();
                }
            } else {
                self.status = "No photo to edit".into();
            }
        } else if action == "revert-photo" {
            match self.viewing.and_then(|i| self.photos.get(i).cloned()) {
                Some(p) => self.revert_path(&p),
                None => self.status = "Open a photo to revert it".into(),
            }
        } else if action == "undo-edit" {
            match self.viewing.and_then(|i| self.photos.get(i).cloned()) {
                Some(p) => self.undo_path(&p),
                None => self.status = "Open a photo to undo its last edit".into(),
            }
        } else if action.starts_with("edit:") {
            self.edit_action(action);
        } else if let Some(f) = action.strip_prefix("filter:") {
            self.filter = if f == "all" { None } else { Some(PathBuf::from(f)) };
            self.album_view = None;
            self.fav_view = false;
            self.focus = 0;
            self.rescan();
        } else if let Some(i) = action.strip_prefix("album:").and_then(|s| s.parse::<usize>().ok()) {
            // Numeric only: "album:new" must reach its own
            // branch below (it was shadowed by this prefix
            // match, so New Album never fired — v0.0.46 proof
            // found it; one-line fix, as the v0.0.38 CC
            // double-toggle fix rode along with migration).
            self.album_view = Some(i);
            self.fav_view = false;
            // v0.0.107: selecting keeps the scroll place.
            println!("PHOTOS_ALBUM_VIEW index={} name={} offset={} max={}",
                i, self.albums.get(i).map(|a| a.name.as_str()).unwrap_or(""),
                self.album_scroll, self.album_max);
            self.rescan();
        } else if let Some(i) = action.strip_prefix("photo:") {
            if let Ok(i) = i.parse::<usize>() {
                self.viewing = Some(i);
                // S13-165: search/album text focus used to
                // survive into the viewer and swallow the
                // arrow keys.
                self.focus = 0;
                self.actual_size = false;
                self.zoom = 1.0;
                self.edit_open = false;
                self.reset_pending();
            }
        } else {
            match action {
                "back" => { self.viewing = None; self.slideshow = false; self.edit_open = false; self.reset_pending(); }
                "view:favourites" => {
                    self.fav_view = true;
                    self.trash_view = false;
                    self.album_view = None;
                    self.rescan();
                }
                "view:trash" => {
                    self.trash_view = true;
                    self.fav_view = false;
                    self.album_view = None;
                    self.status = "Restore returns a photo to its folder. No automatic 30-day purge on this system.".into();
                    self.rescan();
                }
                "import:cancel" => {
                    if let Some((_, cancel, _)) = &self.import_job {
                        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
                        self.status = "Cancelling import…".into();
                        println!("PHOTOS_IMPORT_CANCEL");
                    }
                }
                "trash:restore" => {
                    if let Some(p) = self.viewing.and_then(|i| self.photos.get(i).cloned()) {
                        match restore_trashed(&p) {
                            Ok(restored) => {
                                println!("PHOTOS_RESTORE path={}", restored.to_string_lossy());
                                self.status = format!("Restored to {}", restored.to_string_lossy());
                                self.viewing = None;
                                self.rescan();
                            }
                            Err(e) => self.status = e,
                        }
                    }
                }
                "field:search" => self.focus = 2,
                "slideshow" => {
                    if self.slideshow {
                        self.slideshow = false;
                    } else if !self.photos.is_empty() {
                        if self.viewing.is_none() {
                            self.viewing = Some(0);
                        }
                        self.edit_open = false;
                        self.reset_pending();
                        self.slideshow = true;
                        self.slide_at = std::time::Instant::now();
                        println!("PHOTOS_SLIDESHOW_START");
                    }
                }
                "favourite" => {
                    if let Some(p) = self.viewing.and_then(|i| self.photos.get(i).cloned()) {
                        self.toggle_favourite(&p);
                    }
                }
                "rotate" => {
                    if let Some(p) = self.viewing.and_then(|i| self.photos.get(i).cloned()) {
                        match rotate_file(&p) {
                            Ok(()) => {
                                self.mem_cache.clear();
                                self.history_for = None;
                                self.status = "Rotated".into();
                            }
                            Err(e) => self.status = format!("Rotate failed: {}", e),
                        }
                    }
                }
                "info" => self.show_info = !self.show_info,
                "zoom:+" => { self.actual_size = false; self.zoom = (self.zoom * 1.25).min(6.0); }
                "zoom:-" => { self.actual_size = false; self.zoom = (self.zoom / 1.25).max(0.2); }
                "trash" => {
                    if let Some(i) = self.viewing {
                        self.menu_photo = Some(i);
                        self.photos_menu_action("ctx:trash");
                        return;
                    }
                }
                "import" => self.open_folder_panel(0),
                "album:new" => {
                    let name = self.f_folder.trim().to_string();
                    if !name.is_empty() && !self.albums.iter().any(|a| a.name == name) {
                        self.albums.push(Album { name: name.clone(), photos: Vec::new() });
                        // v0.0.107: reveal the new album at
                        // the end of the list.
                        if self.album_view_h > 0 {
                            self.album_scroll = albums_max(self.albums.len(), self.album_view_h, &self.theme.metrics);
                            self.album_max = self.album_scroll;
                            self.last_album_scroll = std::time::Instant::now();
                            println!("PHOTOS_ALBUM_SCROLL offset={} max={} items={}",
                                self.album_scroll, self.album_max, self.albums.len());
                        }
                        self.save();
                        self.f_folder.clear();
                        self.f_folder_c = 0;
                        println!("PHOTOS_ALBUM_CREATED name={}", name);
                        self.status = format!("Album {} created", name);
                    } else {
                        self.status = "Type a new album name first".into();
                    }
                }
                "prev" => {
                    if let Some(i) = self.viewing {
                        let n = i.saturating_sub(1);
                        if n != i {
                            self.reset_pending();
                        }
                        self.viewing = Some(n);
                        println!("PHOTOS_NAV idx={} of={}", n, self.photos.len());
                    }
                }
                "next" => {
                    if let Some(i) = self.viewing {
                        let n = (i + 1).min(self.photos.len().saturating_sub(1));
                        if n != i {
                            self.reset_pending();
                        }
                        self.viewing = Some(n);
                        println!("PHOTOS_NAV idx={} of={}", n, self.photos.len());
                    }
                }
                "zoom" => self.actual_size = !self.actual_size,
                "preview" => {
                    if let Some(i) = self.viewing {
                        if let Some(p) = self.photos.get(i) {
                            let ok = markhor_core::apps::launch(&["markhor-preview".into(), p.to_string_lossy().to_string()]);
                            self.status = if ok { "Opened in Preview".into() } else { "Could not open Preview".into() };
                        }
                    }
                }
                "field:folder" => self.focus = 1,
                "folder:add" => self.open_folder_panel(1),
                "folder:remove" => {
                    if let Some(f) = self.filter.clone().or_else(|| self.folders.last().cloned()) {
                        self.folders.retain(|x| x != &f);
                        if self.folders.is_empty() {
                            self.folders.push(markhor_core::home_dir().join("Pictures"));
                        }
                        save_folders(&self.folders);
                        self.filter = None;
                        self.rescan();
                        self.status = "Folder removed".into();
                    }
                }
                _ => {}
            }
        }
        self.draw();
    }

    fn edit_action(&mut self, action: &str) {
        let (text, cursor) = match self.focus {
            1 => (&mut self.f_folder, &mut self.f_folder_c),
            2 => (&mut self.f_search, &mut self.f_search_c),
            _ => {
                if action == "edit:copy" {
                    if let Some(p) = self.viewing.and_then(|i| self.photos.get(i)) {
                        self.clip.set_text(&self.conn, &p.to_string_lossy());
                        self.status = "Photo path copied".into();
                    }
                }
                return;
            }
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
        if self.focus == 2 {
            self.rescan();
        }
    }

    fn key(&mut self, detail: u8, state: u16) {
        if self.panel.is_some() {
            if let Some(key) = decode_key(detail, state) {
                let cmd = state & 64 != 0 && state & 4 != 0;
                let m = self.theme.metrics.clone();
                let (w, h) = (self.w, self.h);
                let outcome = self
                    .panel
                    .as_mut()
                    .and_then(|p| p.key(&key, cmd, w, h, &m));
                self.panel_outcome(outcome);
            }
            return;
        }
        // Focused adjustment slider: Left/Down −1, Right/Up +1
        // (Shift = ±10), Home/End = −100/+100. Intercepted before
        // Tab traversal and the viewer's prev/next arrows.
        if self.edit_open && self.focus == 0 {
            if let Some(focused) = self.tracker.focused.clone() {
                let contrast = match focused.as_str() {
                    "photoedit:brightness-slider" => Some(false),
                    "photoedit:contrast-slider" => Some(true),
                    _ => None,
                };
                if let Some(contrast) = contrast {
                    let step = if state & 1 != 0 { 10 } else { 1 };
                    let cur = if contrast { self.pend_contrast } else { self.pend_brightness };
                    let next = match detail {
                        113 | 116 => Some((cur - step).clamp(-100, 100)), // Left / Down
                        114 | 111 => Some((cur + step).clamp(-100, 100)), // Right / Up
                        110 => Some(-100),                                // Home
                        115 => Some(100),                                 // End
                        _ => None,
                    };
                    if let Some(value) = next {
                        if contrast {
                            self.pend_contrast = value;
                        } else {
                            self.pend_brightness = value;
                        }
                        println!("PHOTOS_EDIT_SLIDER which={} value={}", if contrast { "contrast" } else { "brightness" }, value);
                        self.draw();
                        return;
                    }
                }
            }
        }
        // v0.0.20 Tab traversal across appkit controls.
        if true {
            if let Some(fk) = self.tracker.focus_key(&self.hits, detail, state) {
                match fk {
                    markhor_appkit::FocusKey::Moved(a, kind) => {
                        println!("FOCUS app=photos action={}", a);
                        if kind == markhor_appkit::HitKind::TextField { self.act(&a); } else { self.focus = 0; self.draw(); }
                    }
                    markhor_appkit::FocusKey::Activate(a) => {
                        println!("CONTROL_ACTIVATE app=photos action={}", a);
                        self.act(&a);
                    }
                }
                return;
            }
        }
        let cmd = state & 64 != 0 && state & 4 != 0; // Cmd = Super+Ctrl
        let Some(key) = decode_key(detail, state) else { return };
        if cmd {
            if let Key::Char(c) = key {
                match c.to_ascii_lowercase() {
                    'f' => { self.focus = 2; self.viewing = None; self.draw(); }
                    'a' => { self.edit_action("edit:select-all"); self.draw(); }
                    'c' => { self.edit_action("edit:copy"); self.draw(); }
                    'x' => { self.edit_action("edit:cut"); self.draw(); }
                    'v' => { self.edit_action("edit:paste"); self.draw(); }
                    'i' => self.act("info"),
                    'z' => self.act("undo-edit"),
                    'q' => std::process::exit(0),
                    _ => {}
                }
            }
            return;
        }
        // In the viewer Left/Right ALWAYS navigate: no text
        // field is visible there to own them (S13-165).
        if self.viewing.is_some() && !self.edit_open {
            match key {
                Key::Left => { self.act("prev"); return; }
                Key::Right => { self.act("next"); return; }
                _ => {}
            }
        }
        if self.focus != 0 {
            if key == Key::Enter {
                if self.focus == 1 { self.act("album:new"); } else { self.focus = 0; self.draw(); }
                return;
            }
            if key == Key::Escape {
                self.focus = 0;
                self.draw();
                return;
            }
            self.edit_anchor = None;
            let changed = if self.focus == 1 {
                edit_line(&mut self.f_folder, &mut self.f_folder_c, &key)
            } else {
                edit_line(&mut self.f_search, &mut self.f_search_c, &key)
            };
            if changed {
                if self.focus == 2 {
                    self.rescan();
                }
                self.draw();
            }
            return;
        }
        match key {
            Key::Left => self.act("prev"),
            Key::Right => self.act("next"),
            Key::Char(' ') => self.act("slideshow"),
            Key::Char('+') | Key::Char('=') => self.act("zoom:+"),
            Key::Char('-') => self.act("zoom:-"),
            Key::Delete => self.act("trash"),
            Key::Escape => {
                if self.edit_open {
                    self.edit_open = false;
                    self.reset_pending();
                    self.draw();
                } else if self.slideshow {
                    self.slideshow = false;
                    self.draw();
                } else if self.viewing.is_some() {
                    self.viewing = None;
                    self.draw();
                }
            }
            _ => {}
        }
    }
}

fn cli(args: &[String]) -> bool {
    let (mut albums, mut favs) = load_store();
    match args.get(1).map(|a| a.as_str()) {
        Some("--recently-deleted") => {
            let items = trashed_photos();
            for item in &items {
                println!("PHOTOS_TRASHED {}", item.to_string_lossy());
            }
            println!("PHOTOS_RECENTLY_DELETED_OK count={}", items.len());
            true
        }
        Some("--restore") if args.len() == 3 => {
            match restore_trashed(&PathBuf::from(&args[2])) {
                Ok(restored) => println!("PHOTOS_RESTORE_OK path={}", restored.to_string_lossy()),
                Err(e) => println!("PHOTOS_RESTORE_FAIL error={}", e),
            }
            true
        }
        Some("--create-album") if args.len() == 3 => {
            if !albums.iter().any(|a| a.name == args[2]) {
                albums.push(Album { name: args[2].clone(), photos: Vec::new() });
                save_store(&albums, &favs);
            }
            println!("PHOTOS_ALBUM_OK name={}", args[2]);
            true
        }
        Some("--add-to-album") if args.len() == 4 => {
            if let Some(a) = albums.iter_mut().find(|a| a.name == args[2]) {
                let path = PathBuf::from(&args[3]);
                if !a.photos.contains(&path) {
                    a.photos.push(path);
                }
                let n = a.photos.len();
                save_store(&albums, &favs);
                println!("PHOTOS_ALBUM_ADD_OK album={} photos={}", args[2], n);
            } else {
                println!("PHOTOS_ALBUM_ADD_FAIL");
            }
            true
        }
        Some("--remove-from-album") if args.len() == 4 => {
            if let Some(a) = albums.iter_mut().find(|a| a.name == args[2]) {
                a.photos.retain(|x| x != &PathBuf::from(&args[3]));
                save_store(&albums, &favs);
                println!("PHOTOS_ALBUM_REMOVE_OK album={}", args[2]);
            }
            true
        }
        Some("--favourite") if args.len() == 3 => {
            let path = PathBuf::from(&args[2]);
            if !favs.contains(&path) {
                favs.push(path);
            }
            save_store(&albums, &favs);
            println!("PHOTOS_FAVOURITE_OK favourites={}", favs.len());
            true
        }
        Some("--rotate") if args.len() == 3 => {
            let ok = rotate_file(&PathBuf::from(&args[2])).is_ok();
            println!("PHOTOS_ROTATE_{}", if ok { "OK" } else { "FAIL" });
            true
        }
        Some("--revert") if args.len() == 3 => {
            let path = PathBuf::from(&args[2]);
            match revert_with_history(&path) {
                Ok(cleared) => println!("PHOTOS_REVERT_OK path={} history_cleared={}", path.to_string_lossy(), cleared),
                Err(_) => println!("PHOTOS_REVERT_FAIL path={}", path.to_string_lossy()),
            }
            true
        }
        Some("--history") if args.len() == 3 => {
            let path = PathBuf::from(&args[2]);
            let entries = history_entries(&history_file(), &path);
            println!("PHOTOS_HISTORY path={} entries={}", path.to_string_lossy(), entries.len());
            for e in entries.iter().rev() {
                println!("PHOTOS_HISTORY_ENTRY ts={} time={} snapshot={} summary={}", e.ts, fmt_ts(e.ts), if e.snapshot.is_some() { "yes" } else { "no" }, e.summary);
            }
            true
        }
        Some("--undo-edit") if args.len() == 3 => {
            let path = PathBuf::from(&args[2]);
            match undo_last_edit(&history_file(), &history_snapshot_dir(), &path) {
                Ok(entry) => println!("PHOTOS_HISTORY_UNDO_OK path={} summary={}", path.to_string_lossy(), entry.summary),
                Err(e) => println!("PHOTOS_HISTORY_UNDO_FAIL path={} error={}", path.to_string_lossy(), e),
            }
            true
        }
        // Exact-pixel free crop (same recorded pipeline as the
        // panel's Free crop): --free-crop <path> <x> <y> <w> <h>.
        Some("--free-crop") if args.len() == 7 => {
            let path = PathBuf::from(&args[2]);
            let nums: Vec<u32> = args[3..7].iter().filter_map(|a| a.parse().ok()).collect();
            let (iw, ih, _, _) = photo_info(&path);
            if nums.len() != 4 || iw <= 0 || ih <= 0 || nums[2] == 0 || nums[3] == 0 || nums[0] >= iw as u32 || nums[1] >= ih as u32 {
                println!("PHOTOS_EDIT_FAIL path={} error=invalid crop rectangle", path.to_string_lossy());
            } else {
                let px = (nums[0], nums[1], nums[2].min(iw as u32 - nums[0]), nums[3].min(ih as u32 - nums[1]));
                let summary = edit_summary(0, Some((px.2, px.3)), 0, 0, false);
                match perform_recorded_edit(&path, &summary, || apply_free_crop_edit(&path, Some(px), 0, 0, 0, false)) {
                    Ok(_) => println!("PHOTOS_EDIT_APPLIED path={} rotate=0 crop=Free brightness=0 contrast=0 gray=false", path.to_string_lossy()),
                    Err(e) => println!("PHOTOS_EDIT_FAIL path={} error={}", path.to_string_lossy(), e),
                }
            }
            true
        }
        Some("--import") if args.len() == 3 => {
            let n = import_folder(&PathBuf::from(&args[2]));
            println!("PHOTOS_IMPORT_OK count={}", n);
            true
        }
        Some("--info") if args.len() == 3 => {
            let (w, h, size, date) = photo_info(&PathBuf::from(&args[2]));
            println!("PHOTOS_INFO width={} height={} size={} date={}", w, h, size, date);
            true
        }
        Some("--search") if args.len() == 3 => {
            let q = args[2].to_lowercase();
            let mut out = Vec::new();
            for f in &load_folders() {
                scan_folder(f, &mut out, 0);
            }
            let mut n = 0;
            for path in out {
                let name = path.file_name().map(|x| x.to_string_lossy().to_string()).unwrap_or_default().to_lowercase();
                let (_, _, _, date) = photo_info(&path);
                if name.contains(&q) || date.to_lowercase().contains(&q) {
                    println!("PHOTOS_SEARCH_HIT {}", path.to_string_lossy());
                    n += 1;
                }
            }
            println!("PHOTOS_SEARCH_OK hits={}", n);
            true
        }
        _ => false,
    }
}


/// 2026-12-20 audit S13-173: at 520x380 (and 640x420) with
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
    (mix(680, 1200), mix(500, 650))
}

fn window_size() -> markhor_appkit::WindowSize {
    let (mw, mh) = window_min();
    markhor_appkit::WindowSize::new(mw, mh)
}

/// S13-173/214 class: sidebar grows with text size
/// (fixed token ellipsised Favourites/collections at 20 pt).
fn sidebar_w(m: &markhor_theme::Metrics) -> i32 {
    m.photos_sidebar_width + (m.font_size - 11.0).max(0.0) as i32 * 10
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if cli(&args) {
        return;
    }
    let (conn, win, w, h) = markhor_appkit::open_window_sized("markhor-photos", "Photos", "MARKHOR_PHOTOS_GEOMETRY", (110, 70, 940, 620), window_size());
    let theme = LiveTheme::new();
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let drop_target = markhor_appkit::xdnd::DropTarget::new(&conn, win);
    let (albums, favourites) = load_store();
    let (thumb_tx, thumb_rx) = spawn_thumb_worker();
    let mut app = Photos {
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        glyphs: markhor_render::GlyphCache::new(),
        hover_tip: None,
        conn,
        win,
        w,
        h,
        theme,
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        folders: load_folders(),
        filter: None,
        albums,
        favourites,
        album_view: None,
        fav_view: false,
        trash_view: false,
        trash_count: 0,
        import_job: None,
        exif_cache: std::collections::HashMap::new(),
        exif_rx: None,
        exif_tx: None,
        exif_pending: std::collections::HashSet::new(),
        confirm_delete: None,
        photos: Vec::new(),
        viewing: None,
        actual_size: false,
        zoom: 1.0,
        show_info: false,
        edit_open: false,
        pend_rotate: 0,
        pend_crop: None,
        pend_crop_rect: None,
        pend_crop_label: crop_label(None).to_string(),
        pend_brightness: 0,
        pend_contrast: 0,
        pend_gray: false,
        last_img_rect: None,
        last_base_dims: (0, 0),
        drag: None,
        brightness_slider_rect: None,
        contrast_slider_rect: None,
        history_entries: Vec::new(),
        history_for: None,
        hist_scroll: 0,
        hist_sb_drag: None,
        hist_list_x: 0,
        edit_panel_w: 260,
        hist_list_w: 0,
        hist_list_y: 0,
        hist_visible: 0,
        hist_max: 0,
        last_hist_scroll: std::time::Instant::now(),
        album_scroll: 0,
        album_sb_drag: None,
        album_list_y: 0,
        album_view_h: 0,
        album_max: 0,
        last_album_scroll: std::time::Instant::now(),
        header_log: String::new(),
        lines_log: Vec::new(),
        empty_log: String::new(),
        slideshow: false,
        slide_at: std::time::Instant::now(),
        scroll: 0,
        scroll_target: 0,
        last_scroll: std::time::Instant::now(),
        sb_max: 0,
        sb_geom: None,
        sb_drag: None,
        mem_cache: std::collections::HashMap::new(),
        thumb_tx,
        thumb_rx,
        thumb_pending: std::collections::HashSet::new(),
        thumb_gen: 0,
        preview_cache: None,
        preview_marker: String::new(),
        f_folder: String::new(),
        f_folder_c: 0,
        f_search: String::new(),
        f_search_c: 0,
        focus: 0,
        edit_anchor: None,
        clip,
        status: String::new(),
        menu,
        menu_photo: None,
        scene: markhor_render::scene::Scene::new(),
        hits_painted: false,
        panel: None,
        drop_target,
        panel_purpose: 0,
        panel_log: String::new(),
        hits_log: String::new(),
    };
    app.rescan();
    // File arguments open in the viewer (first file shown,
    // the rest join the grid so prev/next walks them).
    let opened = arg_photos(&args);
    if !opened.is_empty() {
        println!("PHOTOS_ARG_OPEN inputs={}", opened.len());
        for p in opened.iter().rev() {
            if !app.photos.contains(p) {
                app.photos.insert(0, p.clone());
            }
        }
        app.viewing = app.photos.iter().position(|p| p == &opened[0]);
    }
    app.draw();
        // Item N5: publish the global-menu tree to the panel.
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![
            ("Import from Folder".into(), "import".into()),
            ("New Album".into(), "album:new".into()),
            ("-".into(), "-".into()),
            ("Move to Trash".into(), "trash".into()),
        ]),
        ("Edit".into(), vec![
            ("Cut".into(), "edit:cut".into()),
            ("Copy".into(), "edit:copy".into()),
            ("Paste".into(), "edit:paste".into()),
            ("-".into(), "-".into()),
            ("Select All".into(), "edit:select-all".into()),
        ]),
        ("View".into(), vec![
            ("All Photos".into(), "filter:all".into()),
            ("Favourites".into(), "view:favourites".into()),
            ("Recently Deleted".into(), "view:trash".into()),
            ("Slideshow".into(), "slideshow".into()),
            ("-".into(), "-".into()),
            ("Zoom In".into(), "zoom:+".into()),
            ("Zoom Out".into(), "zoom:-".into()),
            ("Actual Size / Fit".into(), "zoom".into()),
            ("Get Info".into(), "info".into()),
            ("Previous".into(), "prev".into()),
            ("Next".into(), "next".into()),
            ("Back".into(), "back".into()),
        ]),
        ("Image".into(), vec![
            ("Edit Photo".into(), "edit-photo".into()),
            ("Rotate".into(), "rotate".into()),
            ("Undo Last Edit".into(), "undo-edit".into()),
            ("Revert to Original".into(), "revert-photo".into()),
            ("Favourite".into(), "favourite".into()),
            ("Open in Preview".into(), "preview".into()),
        ]),
        ("Help".into(), vec![("About Photos".into(), "about".into())]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
println!("PHOTOS_READY photos={}", app.photos.len());
    markhor_core::log("markhor-photos", "PHOTOS_READY");
    loop {
        app.poll_workers();
        if app.import_job.is_some() {
            app.draw();
        }
        if app.theme.poll() {
            { let (mw, mh) = window_min();
              markhor_appkit::set_size_hints(&app.conn, app.win, window_size());
              if app.w < mw || app.h < mh { let _ = app.conn.configure_window(app.win, &x11rb::protocol::xproto::ConfigureWindowAux::new().width(app.w.max(mw) as u32).height(app.h.max(mh) as u32)); } }
            app.icons.set_theme(&app.theme.theme.icon_theme.clone());
            app.draw();
        }
        // S13-171: thumbnails that finished in the
        // background repaint the grid once per batch.
        {
            let mut arrived = 0usize;
            while let Ok((path, ok)) = app.thumb_rx.try_recv() {
                app.thumb_pending.remove(&path);
                if !ok {
                    app.mem_cache.insert((path, 256), None);
                }
                arrived += 1;
            }
            if arrived > 0 {
                app.thumb_gen = app.thumb_gen.wrapping_add(1);
                println!("PHOTOS_THUMBS arrived={} pending={}", arrived, app.thumb_pending.len());
                if app.viewing.is_none() {
                    app.draw();
                }
            }
        }
        if app.scroll != app.scroll_target {
            if app.theme.metrics.smooth_scrolling && !app.theme.metrics.reduce_motion {
                let diff = app.scroll_target - app.scroll;
                app.scroll += (diff / 3).max(diff.signum());
                if (app.scroll_target - app.scroll).abs() < 2 {
                    app.scroll = app.scroll_target;
                }
            } else {
                app.scroll = app.scroll_target;
            }
            app.draw();
        }
        if app.slideshow && app.slide_at.elapsed().as_secs() >= 3 {
            app.slide_at = std::time::Instant::now();
            if let Some(i) = app.viewing {
                app.viewing = Some((i + 1) % app.photos.len().max(1));
                app.reset_pending();
                println!("PHOTOS_SLIDESHOW_ADVANCE idx={}", app.viewing.unwrap_or(0));
            }
            app.draw();
        }
        if app.theme.metrics.scrollbar_visibility == "when-scrolling"
            && app.viewing.is_none() && app.album_max > 0
            && app.album_sb_drag.is_none()
            && app.last_album_scroll.elapsed().as_millis() >= 1200
            && app.last_album_scroll.elapsed().as_millis() < 1500
        {
            app.draw(); // Albums bar fades out
        }
        if app.theme.metrics.scrollbar_visibility == "when-scrolling"
            && app.edit_open && app.hist_max > 0
            && app.hist_sb_drag.is_none()
            && app.last_hist_scroll.elapsed().as_millis() >= 1200
            && app.last_hist_scroll.elapsed().as_millis() < 1500
        {
            app.draw(); // History bar fades out
        }
        // R7: bounded drop conversion wait.
        if app.drop_target.expire(&app.conn, app.win).is_some() {
            app.status = "Drop timed out \u{2014} the source sent no data".into();
            app.draw();
        }
        let Some(event) = markhor_appkit::poll_event(&app.conn) else { continue };
        app.clip.handle_event(&app.conn, &event);
        if let Some(drop) = app.drop_target.handle(&app.conn, app.win, &event) {
            use markhor_appkit::xdnd::DropEvent;
            match drop {
                DropEvent::Hover(on) => {
                    app.status = if on { "Drop photos or folders to add them".into() } else { String::new() };
                    println!("PHOTOS_XDND_HOVER on={}", on);
                    app.draw();
                }
                DropEvent::Dropped(paths) => app.drop_paths(paths),
                DropEvent::Failed => {
                    app.status = "That drop had no photos".into();
                    println!("PHOTOS_XDND_FINISHED success=false");
                    app.draw();
                }
            }
            let _ = app.conn.flush();
            continue;
        }
        if app.menu.is_open() {
            match app.menu.handle_event(&app.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    app.photos_menu_action(&a);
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
                if let Some((grab, ty, th, thumb_h, max_off)) = app.album_sb_drag {
                    // v0.0.107 Albums thumb drag: 1:1
                    // along the travel, grab preserved.
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, ty, th, thumb_h, max_off,
                    );
                    if next != app.album_scroll {
                        app.album_scroll = next;
                        app.last_album_scroll = std::time::Instant::now();
                        println!("PHOTOS_ALBUM_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                } else if let Some((grab, ty, th, thumb_h, max_off)) = app.hist_sb_drag {
                    // v0.0.103 History thumb drag: 1:1
                    // along the travel, grab preserved.
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, ty, th, thumb_h, max_off,
                    );
                    if next != app.hist_scroll {
                        app.hist_scroll = next;
                        app.last_hist_scroll = std::time::Instant::now();
                        println!("PHOTOS_HIST_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                } else if let Some((grab, ty, th, thumb_h)) = app.sb_drag {
                    // Scrollbar thumb drag (v0.0.65): 1:1
                    // pointer tracking, scroll + target together.
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, ty, th, thumb_h, app.sb_max,
                    );
                    if next != app.scroll {
                        app.scroll = next;
                        app.scroll_target = next;
                        app.last_scroll = std::time::Instant::now();
                        println!("PHOTOS_SB_DRAG scroll={} max={}", next, app.sb_max);
                        app.draw();
                    }
                } else if app.drag.is_some() {
                    app.drag_to(e.event_x as i32, e.event_y as i32);
                    app.draw();
                } else {
                    app.tracker.apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                    // Icon-toolbar tooltip + hover tint (T11):
                    // redraw only when the hovered button changes.
                    let hov = if app.viewing.is_some() {
                        app.hits.at(e.event_x as i32, e.event_y as i32).filter(|a| TB_ACTIONS.contains(&a.as_str()))
                    } else {
                        None
                    };
                    if hov != app.hover_tip {
                        app.hover_tip = hov;
                        app.draw();
                    }
                }
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 && app.album_sb_drag.take().is_some() {
                    println!("PHOTOS_ALBUM_SB_DRAG_END offset={} max={}", app.album_scroll, app.album_max);
                    app.draw();
                } else if e.detail == 1 && app.hist_sb_drag.take().is_some() {
                    println!("PHOTOS_HIST_SB_DRAG_END offset={} max={}", app.hist_scroll, app.hist_max);
                    app.draw();
                } else if e.detail == 1 && app.sb_drag.take().is_some() {
                    println!("PHOTOS_SB_DRAG_END scroll={} max={}", app.scroll, app.sb_max);
                    app.draw();
                } else if e.detail == 1 && app.drag.is_some() {
                    app.end_drag();
                    app.draw();
                }
            }
            Event::ButtonPress(e) => {
                if app.panel.is_some() {
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    let m = app.theme.metrics.clone();
                    let (w, h) = (app.w, app.h);
                    let outcome = app
                        .panel
                        .as_mut()
                        .and_then(|p| p.press(x, y, e.detail, w, h, &m));
                    app.panel_outcome(outcome);
                    let _ = app.conn.flush();
                    continue;
                }
                app.tracker.focused = None;
                if (e.detail == 4 || e.detail == 5) && app.viewing.is_some() && app.edit_open {
                    // v0.0.103: wheel over the History
                    // list scrolls that list only.
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    let list_h = app.hist_visible * hist_pitch(&app.theme.metrics);
                    if x >= app.hist_list_x && x < app.w
                        && y >= app.hist_list_y
                        && y < app.hist_list_y + list_h
                        && app.hist_max > 0 {
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * app.theme.metrics.scroll_factor()) as i32;
                        app.hist_scroll = (app.hist_scroll + delta).clamp(0, app.hist_max);
                        app.last_hist_scroll = std::time::Instant::now();
                        println!("PHOTOS_HIST_SCROLL offset={} max={} items={}",
                            app.hist_scroll, app.hist_max, app.history_entries.len());
                        app.draw();
                    }
                } else if (e.detail == 4 || e.detail == 5) && app.viewing.is_none()
                    && app.album_max > 0
                    && (e.event_x as i32) < sidebar_w(&app.theme.metrics)
                    && (e.event_y as i32) >= app.album_list_y
                    && (e.event_y as i32) < app.album_list_y + app.album_view_h {
                    // v0.0.107: wheel over the Albums list
                    // scrolls that list only (one row
                    // pitch per notch), clamped both ends.
                    let raw: f64 = if e.detail == 5 { 1.0 } else { -1.0 };
                    let delta = (raw * album_pitch(&app.theme.metrics) as f64
                        * app.theme.metrics.scroll_factor()) as i32;
                    app.album_scroll = (app.album_scroll + delta).clamp(0, app.album_max);
                    app.last_album_scroll = std::time::Instant::now();
                    println!("PHOTOS_ALBUM_SCROLL offset={} max={} items={}",
                        app.album_scroll, app.album_max, app.albums.len());
                    app.draw();
                } else if (e.detail == 4 || e.detail == 5) && app.viewing.is_none() {
                    let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                    let delta = (raw * 26.0 * app.theme.metrics.scroll_factor()) as i32;
                    app.scroll_target = (app.scroll_target + delta).clamp(0, app.sb_max);
                    app.last_scroll = std::time::Instant::now();
                    if !app.theme.metrics.smooth_scrolling {
                        app.scroll = app.scroll_target;
                    }
                    app.draw();
                } else if e.detail == 3 {
                    if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                        if let Some(i) = action.strip_prefix("photo:") {
                            if let Ok(i) = i.parse::<usize>() {
                                app.open_photo_menu(i, e.root_x as i32, e.root_y as i32);
                            }
                        } else if let Some(i) = app.viewing {
                            app.open_photo_menu(i, e.root_x as i32, e.root_y as i32);
                        }
                    }
                    app.draw();
                } else if e.detail == 1 {
                    // Scrollbar (v0.0.65): thumb press starts a
                    // drag (no jump), track press pages/jumps
                    // per the scrollbar_click token — before
                    // photo hits, which underlap the strip.
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    if app.hist_scrollbar_press(x, y) {
                        // consumed by the History scrollbar
                    } else if app.albums_scrollbar_press(x, y) {
                        // consumed by the Albums scrollbar
                    } else {
                    let sb_hit = if app.viewing.is_none() { app.sb_geom } else { None }
                        .filter(|&(tx, ty, th, _, _)| {
                            app.sb_max > 0 && x >= tx - 4 && x < tx + 12 && y >= ty && y < ty + th
                        });
                    if let Some((_, ty, th, thumb_y, thumb_h)) = sb_hit {
                        if y >= thumb_y && y < thumb_y + thumb_h {
                            app.sb_drag = Some((y - thumb_y, ty, th, thumb_h));
                            app.last_scroll = std::time::Instant::now();
                            println!("PHOTOS_SB_DRAG_BEGIN scroll={} max={} grab={}", app.scroll, app.sb_max, y - thumb_y);
                        } else {
                            let page = (app.h - 60).max(60);
                            app.scroll_target = markhor_appkit::scrollbar_click_scroll(
                                y, ty, th, app.scroll_target, app.sb_max, page,
                                app.theme.metrics.scrollbar_click == "position",
                            );
                            app.last_scroll = std::time::Instant::now();
                            if !app.theme.metrics.smooth_scrolling {
                                app.scroll = app.scroll_target;
                            }
                            println!("PHOTOS_SB_TRACK scroll_target={} max={}", app.scroll_target, app.sb_max);
                            app.draw();
                        }
                    } else if app.begin_pointer(e.event_x as i32, e.event_y as i32) {
                        // Edit-panel slider / crop drags consume
                        // the press before normal hit activation.
                        app.draw();
                    } else if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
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

    #[test]
    fn unique_photo_target_keeps_extension() {
        let dir = std::env::temp_dir().join(format!("markhor-photos-uniq-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(unique_photo_target(&dir, "photo.jpg"), dir.join("photo.jpg"));
        std::fs::write(dir.join("photo.jpg"), b"x").unwrap();
        assert_eq!(unique_photo_target(&dir, "photo.jpg"), dir.join("photo 2.jpg"));
        #[cfg(unix)]
        std::os::unix::fs::symlink(dir.join("nowhere.jpg"), dir.join("photo 2.jpg")).unwrap();
        #[cfg(unix)]
        assert_eq!(unique_photo_target(&dir, "photo.jpg"), dir.join("photo 3.jpg"));
        assert_eq!(
            markhor_core::trash_path_decode("/home/alex/My%20Photos/a%20b.jpg"),
            PathBuf::from("/home/alex/My Photos/a b.jpg")
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn arg_photos_filters_to_existing_images() {
        let dir = std::env::temp_dir().join(format!("markhor-photos-arg-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let img = dir.join("a.JPG");
        let txt = dir.join("b.txt");
        std::fs::write(&img, b"x").unwrap();
        std::fs::write(&txt, b"x").unwrap();
        let args = vec!["markhor-photos".into(), "--flag".into(),
            img.to_string_lossy().into(), txt.to_string_lossy().into(),
            dir.to_string_lossy().into(), "/nonexistent/c.png".into()];
        assert_eq!(arg_photos(&args), vec![img]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn viewer_toolbar_equal_buttons() {
        let tb = viewer_toolbar(980, TB_BTN, TB_GAP, false, false, false, false);
        assert_eq!(tb.len(), 6);
        // Equal size, even gaps, right edge inset 14, no overlap.
        for pair in tb.windows(2) {
            assert_eq!(pair[1].0 - pair[0].0, TB_BTN + TB_GAP);
        }
        assert_eq!(tb[5].0 + TB_BTN, 980 - 14);
        let actions: Vec<&str> = tb.iter().map(|b| b.2).collect();
        assert_eq!(actions, TB_ACTIONS.to_vec());
        // Slideshow toggles icon + tooltip.
        let tb2 = viewer_toolbar(980, TB_BTN, TB_GAP, true, false, false, true);
        assert_eq!(tb2[4].1, "stop");
        assert!(tb2[4].3.contains("Stop Show"));
        assert!(tb2[0].3.contains("Remove"));
    }

    use super::*;

    #[test]
    fn photos_lines_bound_geometry() {
        // Default 980 wide, 216 sidebar, spacing
        // xs/sm/md/lg 4/8/12/16, canonical widths at
        // the default text size (Photos 49, count 90,
        // Zoom 73): every bound/position unchanged.
        let g = photos_lines_geometry(980, 216, 240, 110, 134, 4, 8, 12, 16, 49, 90, 73, 26, 91, 68, 84, 52, 10.0, 1.35, 80);
        assert_eq!(g.sidebar_head_max, 184.0);
        assert_eq!(g.sidebar_row_max, 192.0);
        assert_eq!(g.star_max, 24.0);
        assert_eq!((g.back_w, g.title_x), (90, 120));
        assert_eq!(g.count_x, 980 - 14 - 256 - 14 - 90);
        assert_eq!(g.count_max, 90.0);
        assert_eq!(g.info_max, 208.0);
        assert_eq!((g.status_x, g.zoom_max), (340, 88.0));
        assert_eq!(g.edit_label_max, 156.0);
        assert_eq!(g.hist_ts_max, 228.0);
        // v0.0.161 defaults unchanged: panel 260,
        // crop 3 across, caption cell 148, footer
        // status reserve 44; footer two columns.
        assert_eq!((g.edit_panel_w, g.edit_pw, g.edit_half), (260, 228, 110));
        assert_eq!((g.edit_rotate_cols, g.edit_undo_cols), (2, 2));
        assert_eq!((g.edit_crop_cols, g.edit_crop_cell_w), (3, 70));
        assert_eq!(g.edit_value_w, 64);
        assert_eq!((g.caption_cell_h, g.footer_status_off), (148, 44));
        assert_eq!(photos_footer_geometry(216, 92, 72, 8, 28, 26), (2, 96));
        // font_size 17 canonical widths (Photos 75,
        // slideshow count 249, Zoom 109): back button
        // widens 90 -> 115, title shifts to 145, status
        // shifts 340 -> 361, labels fit whole.
        let g = photos_lines_geometry(980, 216, 240, 110, 134, 4, 8, 12, 16, 75, 249, 109, 26, 134, 101, 116, 88, 15.0, 1.35, 80);
        assert_eq!((g.back_w, g.title_x), (115, 145));
        assert_eq!(g.count_x, 980 - 14 - 256 - 14 - 249);
        assert_eq!(g.count_max, 249.0);
        assert!(g.title_max >= 40.0);
        assert_eq!((g.status_x, g.zoom_max), (361, 109.0));
        // v0.0.161: panel widens so the half fits
        // Rotate Right whole, crop reflows to 2 per
        // row fitting Original, value column fits,
        // caption/footer pitches grow, footer stacks.
        assert_eq!((g.edit_panel_w, g.edit_pw, g.edit_half), (308, 276, 134));
        assert!(g.edit_half >= 134 && g.edit_crop_cell_w >= 101);
        assert_eq!((g.edit_rotate_cols, g.edit_crop_cols), (2, 2));
        assert_eq!(g.edit_value_w, 88);
        assert_eq!((g.caption_cell_h, g.footer_status_off), (155, 49));
        assert_eq!(photos_footer_geometry(216, 135, 90, 8, 28, 26), (1, 164));
        // Narrow 640 at font_size 17 (v0.0.202):
        // the count ellipsises right of the
        // reserved 80 px title instead of
        // squeezing it to 40; controls stay
        // full-size because the reserves fit.
        let g = photos_lines_geometry(640, 216, 240, 110, 134, 4, 8, 12, 16, 75, 249, 109, 26, 134, 101, 116, 88, 15.0, 1.35, 80);
        assert_eq!((g.back_w, g.tb_btn, g.tb_gap), (115, TB_BTN, TB_GAP));
        assert_eq!(g.count_x, 145 + 80 + 12);
        assert_eq!(g.title_max, 80.0);
        assert_eq!(g.count_max, 119.0);
        assert_eq!(g.count_x + g.count_max as i32, 640 - 14 - 256 - 14);
        // Panel caps leaving the minimum image area
        // beside Info; Rotate stacks, crop 2 per row.
        assert_eq!(g.edit_panel_w, 640 - 240 - 5 * 26);
        assert_eq!((g.edit_rotate_cols, g.edit_crop_cols), (1, 2));
        assert!(g.edit_crop_cell_w >= 101 && g.edit_pw >= 134);
        // Degenerate 320 wide: no negative bounds.
        let g = photos_lines_geometry(320, 216, 240, 110, 134, 4, 8, 12, 16, 75, 249, 109, 26, 134, 101, 116, 88, 15.0, 1.35, 80);
        assert!(g.sidebar_head_max >= 0.0 && g.sidebar_row_max >= 0.0
            && g.star_max >= 0.0 && g.title_max >= 0.0 && g.count_max >= 0.0
            && g.info_max >= 0.0 && g.zoom_max >= 0.0 && g.status_max >= 0.0
            && g.edit_label_max >= 0.0 && g.hist_ts_max >= 0.0);
    }

    #[test]
    fn photos_viewer_bars_bounded_geometry() {
        // v0.0.202: token default and exact 980
        // geometry (full-size controls, reserves
        // already fit).
        assert_eq!(markhor_theme::Metrics::default().photos_viewer_text_min_width, 80);
        let g = photos_lines_geometry(980, 216, 240, 110, 134, 4, 8, 12, 16, 48, 159, 74, 26, 91, 68, 84, 52, 10.0, 1.35, 80);
        assert_eq!((g.back_w, g.tb_btn, g.tb_gap, g.tb_x0), (90, 36, 8, 710));
        assert_eq!((g.title_x, g.title_max, g.count_x, g.count_max), (120, 405.0, 537, 159.0));
        assert_eq!((g.minus_w, g.plus_x, g.plus_w, g.actual_x, g.actual_w), (44, 68, 44, 120, 110));
        assert_eq!((g.zoom_x, g.zoom_max, g.status_x, g.status_max), (244, 88.0, 340, 482.0));
        assert_eq!((g.trash_x, g.trash_w), (830, 134));
        // Narrow 480 default: toolbar and bottom
        // groups shrink proportionally reserving
        // title/count/Zoom/status (was title 40,
        // count 24, status 0, Zoom under Trash).
        let g = photos_lines_geometry(480, 216, 240, 110, 134, 4, 8, 12, 16, 48, 159, 74, 26, 91, 68, 84, 52, 10.0, 1.35, 80);
        assert_eq!((g.back_w, g.tb_btn, g.tb_gap, g.tb_x0), (65, 26, 5, 285));
        assert_eq!((g.title_x, g.title_max, g.count_x, g.count_max), (95, 80.0, 187, 84.0));
        assert_eq!((g.minus_w, g.plus_x, g.plus_w, g.actual_x, g.actual_w), (32, 56, 32, 96, 80));
        assert_eq!((g.zoom_x, g.zoom_max, g.status_x, g.status_max), (190, 80.0, 278, 81.0));
        assert_eq!((g.trash_x, g.trash_w), (367, 97));
        // No label paints under a neighbour and
        // every control stays inside the window.
        assert!(g.title_x as f64 + g.title_max + 12.0 <= g.count_x as f64);
        assert!(g.count_x as f64 + g.count_max + 14.0 <= g.tb_x0 as f64);
        assert_eq!(g.tb_x0 + 6 * g.tb_btn + 5 * g.tb_gap, 480 - 14);
        assert!(g.zoom_x as f64 + g.zoom_max + 8.0 <= g.status_x as f64);
        assert!(g.status_x as f64 + g.status_max + 8.0 <= g.trash_x as f64);
        assert_eq!(g.trash_x + g.trash_w, 480 - 16);
        // Narrow 480 at font_size 17 (measured
        // Actual 133 / Trash 171): back 77, icons
        // 24, bottom 27/27/82/105, same reserves
        // (was title 40, count 0, status 0).
        let g = photos_lines_geometry(480, 216, 240, 133, 171, 4, 8, 12, 16, 75, 249, 109, 26, 134, 101, 116, 88, 15.0, 1.35, 80);
        assert_eq!((g.back_w, g.tb_btn, g.tb_gap, g.tb_x0), (77, 24, 5, 297));
        assert_eq!((g.title_x, g.title_max, g.count_x, g.count_max), (107, 80.0, 199, 84.0));
        assert_eq!((g.minus_w, g.plus_x, g.plus_w, g.actual_x, g.actual_w), (27, 51, 27, 86, 82));
        assert_eq!((g.zoom_x, g.zoom_max, g.status_x, g.status_max), (182, 80.0, 270, 81.0));
        assert_eq!((g.trash_x, g.trash_w), (359, 105));
        assert!(g.zoom_x as f64 + g.zoom_max + 8.0 <= g.status_x as f64);
        assert!(g.status_x as f64 + g.status_max + 8.0 <= g.trash_x as f64);
    }

    #[test]
    fn photos_empty_and_header_geometry() {
        let m = markhor_theme::Metrics::default();
        // Default 980 wide: grid pane gx=232,
        // pw=748, the 600 px box exact, centred
        // on the pane (the old (gx+w)/2 centre
        // was already the pane centre; the width
        // was not bounded). Viewer area 980:
        // cx=490, 600 exact.
        let g = photos_empty_geom(232, 748, &m);
        assert_eq!((g.cx, g.w), (606, 600));
        let g = photos_empty_geom(0, 980, &m);
        assert_eq!((g.cx, g.w), (490, 600));
        // Narrow 700: grid pane-bounded (was box
        // 166..766 against the 232..700 pane);
        // viewer with Info+Edit open (area 152)
        // bounded inside the image area.
        let g = photos_empty_geom(232, 468, &m);
        assert_eq!((g.cx, g.w), (466, 468));
        let g = photos_empty_geom(0, 152, &m);
        assert_eq!((g.cx, g.w), (76, 152));
        // Degenerate panes clamp at 0.
        let g = photos_empty_geom(232, -50, &m);
        assert_eq!((g.cx, g.w), (232, 0));
        assert_eq!(pane_text_w(216, 38), 178);
        assert_eq!(pane_text_w(20, 38), 0);
        // Header controls exact at default
        // (Slideshow 122, search 210 at x=624)
        // and narrow 700 (search_x=344); bounded
        // at degenerate widths (no field pushed
        // left over the title span).
        assert_eq!(grid_header_controls(980, 232, 122, 210, &m),
                   (122, 210, 624));
        assert_eq!(grid_header_controls(700, 232, 122, 210, &m),
                   (122, 210, 344));
        let (show, search, x) = grid_header_controls(400, 232, 122, 210, &m);
        assert!(show >= 0 && search >= 0 && x >= 232 + 80 - search);
        assert!(x + search + 10 + show <= 400 - 14 + 10);
        // Viewer nav exact while the area affords
        // it, bounded inside a squeezed area.
        assert_eq!(viewer_nav_geom(980), (44, 920, 44));
        assert_eq!(viewer_nav_geom(152), (44, 92, 44));
        let (pw_, nx, nw) = viewer_nav_geom(80);
        assert!(pw_ >= 0 && nw >= 0 && nx + nw <= 80);
        // Invariant sweep: box inside its pane,
        // header controls inside the window, nav
        // inside the area, no negatives.
        for pw in (0..=900).step_by(7) {
            let g = photos_empty_geom(232, pw, &m);
            assert!(g.w >= 0 && g.w <= pw);
            assert!(g.cx - g.w / 2 >= 232);
            assert!(g.cx + g.w / 2 <= 232 + pw + 1);
            let (show, search, x) =
                grid_header_controls(232 + pw, 232, 122, 210, &m);
            assert!(show >= 0 && search >= 0);
            assert!(x + search + 10 + show <= 232 + pw - 14 + 10);
            let (prev_w, next_x, next_w) = viewer_nav_geom(pw);
            assert!(prev_w >= 0 && next_w >= 0);
            assert!(next_x + next_w <= pw.max(16));
        }
    }


    #[test]
    fn photos_header_narrow_bounded() {
        // v0.0.198: narrow 480 collapsed the grid
        // search field to 22 px (17 at font_size
        // 17 naturals 246/127) beside a full-width
        // Slideshow button. Now both shrink
        // proportionally inside the pane right of
        // the gx+80 title span; exact at 980/700
        // and wherever the field stayed usable.
        let m = markhor_theme::Metrics::default();
        assert_eq!(m.photos_header_search_min_width, 120);
        assert_eq!(grid_header_controls(980, 232, 122, 210, &m),
                   (122, 210, 624));
        assert_eq!(grid_header_controls(700, 232, 122, 210, &m),
                   (122, 210, 344));
        // Font_size 17 naturals at 700: field 237
        // stayed usable, geometry exact as before.
        assert_eq!(grid_header_controls(700, 232, 127, 246, &m),
                   (127, 237, 312));
        // Narrow 480: proportional, right edge
        // 466, search usable, Slideshow reachable.
        assert_eq!(grid_header_controls(480, 232, 122, 210, &m),
                   (52, 92, 312));
        assert_eq!(grid_header_controls(480, 232, 127, 246, &m),
                   (49, 95, 312));
        // Invariant sweep: controls inside the
        // window, no negatives, search never a
        // sliver while the pane can afford more.
        for w in (300..=1100).step_by(7) {
            for (show_n, search_n) in [(122, 210), (127, 246)] {
                let (show, search, x) =
                    grid_header_controls(w, 232, show_n, search_n, &m);
                assert!(show >= 0 && search >= 0, "w={w}");
                assert!(x + search + 10 + show <= w - 14 + 10, "w={w}");
                if w >= 480 {
                    assert!(search >= 90, "w={w} search={search}");
                    assert!(show >= 48, "w={w} show={show}");
                }
            }
        }
    }

    #[test]
    fn edit_vertical_compact_fits_hint() {
        // Default 980x620 viewer (area_h 512, bottom
        // off 504), normal pitch: content ends well
        // above the bottom, geometry unchanged.
        // Label ink bottom 16 at the default small
        // size (measured, descenders included).
        let g = edit_vertical(512, 26, 4, 8, 14, 18, 16, 2, 3, 2, 28);
        assert!(g.compact == 0 && g.hint_fits);
        assert_eq!((g.start_off, g.label_pitch, g.bh), (42, 18, 26));
        assert_eq!(g.content_end_off, 434);
        // Wide font_size 17 (rotate 2, crop 2,
        // label ink bottom 25 measured): compact
        // engages; the label pitch clears the ink
        // bottom by spacing_xs/2 (27, not the bare
        // 21 small line height that let the Crop
        // button fill paint over the label), row
        // height stays the token, hint fits.
        let g = edit_vertical(512, 26, 4, 8, 21, 25, 25, 2, 2, 2, 50);
        assert!(g.compact == 1 && g.hint_fits);
        assert_eq!((g.start_off, g.label_pitch, g.bh), (40, 27, 26));
        assert_eq!(g.content_end_off, 495);
        // Narrow 640 + font_size 17 + Info open
        // (Rotate stacked, crop 2, hint wraps to
        // 3 lines / 75 px in the proof font): the
        // tight tier keeps the honest 27 label
        // pitch and reclaims from the control rows
        // (26 -> 24) and header offset instead, so
        // the whole hint fits with every label
        // clear of the control below it.
        let g = edit_vertical(512, 26, 4, 8, 21, 25, 25, 1, 2, 2, 75);
        assert!(g.compact == 2 && g.hint_fits);
        assert_eq!((g.start_off, g.label_pitch, g.bh), (34, 27, 24));
        assert_eq!(g.content_end_off, 504);
        // Degenerate short area: still tight,
        // honestly reported as not fitting.
        let g = edit_vertical(300, 26, 4, 8, 21, 25, 25, 1, 2, 2, 75);
        assert!(g.compact == 2 && !g.hint_fits);
    }

    #[test]
    fn grid_header_layout_never_overlaps() {
        // gx=232, search_x=624 (980 wide), gap=12,
        // items "0 items" ~48 wide.
        // Short title: label keeps its gx + 170 home,
        // layout identical to before v0.0.109.
        let (max, x) = grid_header_layout(232, 624, 70.0, 48.0, 12);
        assert_eq!(x, 402.0);
        assert!(max > 70.0);
        // Long title past the old fixed label: label
        // shifts right past the title plus the gap.
        let (max, x) = grid_header_layout(232, 624, 220.0, 48.0, 12);
        assert_eq!(x, 232.0 + 220.0 + 12.0);
        assert!(x + 48.0 <= 624.0 - 12.0);
        assert!(max >= 220.0);
        // Very long title: ellipsised into the width
        // left after reserving label + gaps, label
        // ends a gap before the search field.
        // R146: title fits span, not span-minus-items:
        // items yields, title whole.
        let (max, _x) = grid_header_layout(292, 512, 200.0, 70.0, 12);
        assert!(max >= 200.0, "title_max {max}");
        let (max, x) = grid_header_layout(232, 624, 900.0, 48.0, 12);
        assert_eq!(max, 624.0 - 12.0 - 48.0 - 12.0 - 232.0);
        assert_eq!(x, 232.0 + max + 12.0);
        assert_eq!(x + 48.0, 624.0 - 12.0);
    }

    #[test]
    fn fnv1a64_known_vectors() {
        assert_eq!(fnv1a64(b""), 0xcbf29ce484222325);
        assert_eq!(fnv1a64(b"a"), 0xaf63dc4c8601ec8c);
    }

    #[test]
    fn backup_name_stable_and_collision_free() {
        let a = backup_file_name(Path::new("/home/u/Pictures/cat.jpg"));
        assert_eq!(a, backup_file_name(Path::new("/home/u/Pictures/cat.jpg")));
        assert!(a.ends_with("-cat.jpg"), "{}", a);
        assert_eq!(a.len(), 16 + 1 + "cat.jpg".len());
        // Same filename, different folder: different backup.
        assert_ne!(a, backup_file_name(Path::new("/home/u/Other/cat.jpg")));
    }

    #[test]
    fn pending_default_check() {
        assert!(pending_is_default(0, None, None, 0, 0, false));
        assert!(pending_is_default(360, None, None, 0, 0, false));
        assert!(!pending_is_default(90, None, None, 0, 0, false));
        assert!(!pending_is_default(0, Some((1, 1)), None, 0, 0, false));
        assert!(!pending_is_default(0, None, None, 10, 0, false));
        assert!(!pending_is_default(0, None, None, 0, -10, false));
        assert!(!pending_is_default(0, None, None, 0, 0, true));
        // Free rect: a real crop counts, full-frame does not.
        let half = CropRect { x: 0.25, y: 0.0, w: 0.5, h: 1.0 };
        assert!(!pending_is_default(0, None, Some(half), 0, 0, false));
        let full = CropRect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
        assert!(pending_is_default(0, None, Some(full), 0, 0, false));
    }

    #[test]
    fn crop_labels_and_normalize() {
        assert_eq!(crop_label(None), "Original");
        assert_eq!(crop_label(Some((1, 1))), "1:1");
        assert_eq!(crop_label(Some((4, 3))), "4:3");
        assert_eq!(crop_label(Some((16, 9))), "16:9");
        assert_eq!(normalize_deg(0), 0);
        assert_eq!(normalize_deg(90), 90);
        assert_eq!(normalize_deg(270), -90);
        assert_eq!(normalize_deg(-270), 90);
        assert_eq!(normalize_deg(360), 0);
        assert_eq!(normalize_deg(180), 180);
    }

    #[test]
    fn centre_crop_geometry() {
        // Wide image, square crop: full height, centred.
        assert_eq!(centre_crop_rect((0.0, 0.0, 200.0, 100.0), (1, 1)), (50.0, 0.0, 100.0, 100.0));
        // Tall image, 16:9 crop: full width, centred vertically.
        let (x, y, w, h) = centre_crop_rect((10.0, 20.0, 100.0, 200.0), (16, 9));
        assert_eq!((x, w), (10.0, 100.0));
        assert!((h - 56.25).abs() < 0.001);
        assert!((y - (20.0 + (200.0 - 56.25) / 2.0)).abs() < 0.001);
        // Already the target aspect: unchanged.
        assert_eq!(centre_crop_rect((5.0, 5.0, 160.0, 90.0), (16, 9)), (5.0, 5.0, 160.0, 90.0));
    }

    #[test]
    fn crop_rect_clamp_and_pixel_mapping() {
        let r = clamp_crop_rect(CropRect { x: -0.5, y: 0.9, w: 2.0, h: 0.01 }, 0.05, 0.05);
        assert_eq!(r, CropRect { x: 0.0, y: 0.9, w: 1.0, h: 0.05 });
        // Exact mapping: quarter/half rect of 800x600.
        let q = CropRect { x: 0.25, y: 0.5, w: 0.5, h: 0.25 };
        assert_eq!(crop_rect_to_pixels(q, 800, 600), (200, 300, 400, 150));
        // Rounding + clamping at the far edge, never empty.
        let edge = CropRect { x: 0.999, y: 0.0, w: 0.5, h: 1.0 };
        assert_eq!(crop_rect_to_pixels(edge, 100, 50), (99, 0, 1, 50));
        assert_eq!(crop_rect_to_pixels(CropRect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 }, 640, 480), (0, 0, 640, 480));
    }

    #[test]
    fn crop_handle_hit_testing() {
        let rect = (100.0, 100.0, 200.0, 100.0);
        assert_eq!(crop_handle_at(rect, 100.0, 100.0, 10.0), Some(CropHandle::Nw));
        assert_eq!(crop_handle_at(rect, 300.0, 200.0, 10.0), Some(CropHandle::Se));
        assert_eq!(crop_handle_at(rect, 200.0, 100.0, 10.0), Some(CropHandle::N));
        assert_eq!(crop_handle_at(rect, 300.0, 150.0, 10.0), Some(CropHandle::E));
        assert_eq!(crop_handle_at(rect, 200.0, 150.0, 10.0), Some(CropHandle::Move));
        // Just outside a corner but within tolerance: still the handle.
        assert_eq!(crop_handle_at(rect, 93.0, 93.0, 10.0), Some(CropHandle::Nw));
        assert_eq!(crop_handle_at(rect, 50.0, 50.0, 10.0), None);
        assert_eq!(crop_handle_at(rect, 200.0, 260.0, 10.0), None);
    }

    #[test]
    fn crop_drag_move_resize_and_min_size() {
        let start = CropRect { x: 0.25, y: 0.25, w: 0.5, h: 0.5 };
        // Move clamps at the frame edge.
        let moved = drag_crop_rect(start, CropHandle::Move, 0.5, -0.5, 0.05, 0.05);
        assert_eq!(moved, CropRect { x: 0.5, y: 0.0, w: 0.5, h: 0.5 });
        // SE resize grows; NW resize moves the origin.
        let grown = drag_crop_rect(start, CropHandle::Se, 0.25, 0.1, 0.05, 0.05);
        assert_eq!(grown, CropRect { x: 0.25, y: 0.25, w: 0.75, h: 0.6 });
        let shrunk = drag_crop_rect(start, CropHandle::Nw, 0.1, 0.2, 0.05, 0.05);
        assert_eq!(shrunk, CropRect { x: 0.35, y: 0.45, w: 0.4, h: 0.3 });
        // Dragging an edge past the opposite edge stops at min size.
        let minned = drag_crop_rect(start, CropHandle::E, -0.9, 0.0, 0.05, 0.05);
        assert_eq!(minned, CropRect { x: 0.25, y: 0.25, w: 0.05, h: 0.5 });
        let minned_w = drag_crop_rect(start, CropHandle::W, 0.9, 0.0, 0.05, 0.05);
        assert!((minned_w.x - 0.7).abs() < 1e-9 && (minned_w.w - 0.05).abs() < 1e-9, "{:?}", minned_w);
        // New rect from an anchor drag (either direction).
        let new = crop_rect_from_anchor((0.8, 0.7), (0.2, 0.3), 0.05, 0.05);
        assert!((new.x - 0.2).abs() < 1e-9 && (new.y - 0.3).abs() < 1e-9 && (new.w - 0.6).abs() < 1e-9 && (new.h - 0.4).abs() < 1e-9, "{:?}", new);
    }

    #[test]
    fn effective_crop_rect_preset_and_free() {
        let img = (0.0, 0.0, 200.0, 100.0);
        assert_eq!(effective_crop_rect(None, None, img), None);
        assert_eq!(effective_crop_rect(Some((1, 1)), None, img), Some(CropRect { x: 0.25, y: 0.0, w: 0.5, h: 1.0 }));
        let free = CropRect { x: 0.1, y: 0.1, w: 0.8, h: 0.8 };
        assert_eq!(effective_crop_rect(Some((1, 1)), Some(free), img), Some(free));
        assert_eq!(centre_crop_dims(1600, 1200, 16, 9), (1600, 900));
    }

    #[test]
    fn slider_value_mapping() {
        // bh=26: knob r=10, hit (780,254,140,26) -> track 790..910.
        let (tx, tw, cy, r) = slider_track((780, 254, 140, 26), 26);
        assert_eq!((tx, tw, cy, r), (790.0, 120.0, 267.0, 10.0));
        assert_eq!(slider_value_at(790.0, tx, tw), -100);
        assert_eq!(slider_value_at(850.0, tx, tw), 0);
        assert_eq!(slider_value_at(910.0, tx, tw), 100);
        assert_eq!(slider_value_at(820.0, tx, tw), -50);
        // Outside the track clamps.
        assert_eq!(slider_value_at(0.0, tx, tw), -100);
        assert_eq!(slider_value_at(5000.0, tx, tw), 100);
        // Round-trip knob position.
        assert_eq!(slider_x_for_value(0, tx, tw), 850.0);
        assert_eq!(slider_x_for_value(50, tx, tw), 880.0);
        assert_eq!(slider_value_at(slider_x_for_value(37, tx, tw), tx, tw), 37);
    }

    #[test]
    fn edit_summaries_and_timestamps() {
        assert_eq!(edit_summary(0, Some((800, 600)), 20, 0, true), "Crop 800x600, Brightness +20, Grayscale");
        assert_eq!(edit_summary(90, None, 0, -10, false), "Rotate +90°, Contrast -10");
        assert_eq!(edit_summary(-90, None, 0, 0, false), "Rotate -90°");
        assert_eq!(edit_summary(0, None, 0, 0, false), "No changes");
        assert_eq!(fmt_ts(0), "1970-01-01 00:00 UTC");
        assert_eq!(fmt_ts(1765411200), "2025-12-11 00:00 UTC");
    }

    #[test]
    fn free_crop_args_order_and_quality() {
        let args = free_crop_args(Some((10, 20, 800, 600)), 90, 20, 0, true, "jpg");
        assert_eq!(args, vec!["-crop", "800x600+10+20", "+repage", "-rotate", "90", "-brightness-contrast", "20x0", "-colorspace", "Gray", "-quality", "92"]);
        assert_eq!(free_crop_args(Some((0, 0, 10, 10)), 0, 0, 0, false, "png"), vec!["-crop", "10x10+0+0", "+repage"]);
        assert!(free_crop_args(None, 0, 0, 0, false, "png").is_empty());
    }

    fn history_tempdir(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!("markhor-photos-history-test-{}-{}-{}", std::process::id(), tag, N.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn history_store_persist_pop_and_cap() {
        let dir = history_tempdir("cap");
        let file = dir.join("photos-history.json");
        let snaps = dir.join("history");
        std::fs::create_dir_all(&snaps).unwrap();
        let photo = dir.join("cat.png");
        std::fs::write(&photo, b"v0").unwrap();
        // Missing file: empty, not corrupt.
        assert_eq!(load_history_store(&file), (HistoryStore::new(), false));
        // Push beyond the cap: oldest entries + snapshots pruned.
        for i in 0..(HISTORY_CAP + 3) {
            let snap = format!("snap-{}", i);
            std::fs::write(snaps.join(&snap), format!("v{}", i)).unwrap();
            let n = push_history(&file, &snaps, &photo, HistoryEntry { ts: 1000 + i as u64, summary: format!("Edit {}", i), snapshot: Some(snap) }).unwrap();
            assert_eq!(n, (i + 1).min(HISTORY_CAP));
        }
        let entries = history_entries(&file, &photo);
        assert_eq!(entries.len(), HISTORY_CAP);
        assert_eq!(entries.first().unwrap().summary, "Edit 3");
        assert_eq!(entries.last().unwrap().summary, format!("Edit {}", HISTORY_CAP + 2));
        assert!(!snaps.join("snap-0").exists());
        assert!(snaps.join(format!("snap-{}", HISTORY_CAP + 2)).exists());
        // Undo restores the snapshot bytes and pops.
        std::fs::write(&photo, b"edited").unwrap();
        let undone = undo_last_edit(&file, &snaps, &photo).unwrap();
        assert_eq!(undone.summary, format!("Edit {}", HISTORY_CAP + 2));
        assert_eq!(std::fs::read(&photo).unwrap(), format!("v{}", HISTORY_CAP + 2).into_bytes());
        assert_eq!(history_entries(&file, &photo).len(), HISTORY_CAP - 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_undo_failures_and_revert_annotation() {
        let dir = history_tempdir("undo");
        let file = dir.join("photos-history.json");
        let snaps = dir.join("history");
        std::fs::create_dir_all(&snaps).unwrap();
        let photo = dir.join("dog.png");
        std::fs::write(&photo, b"now").unwrap();
        // Nothing recorded: honest failure.
        assert!(undo_last_edit(&file, &snaps, &photo).is_err());
        // Missing snapshot file: failure, entry kept.
        push_history(&file, &snaps, &photo, HistoryEntry { ts: 1, summary: "Crop 1x1".into(), snapshot: Some("gone".into()) }).unwrap();
        assert!(undo_last_edit(&file, &snaps, &photo).is_err());
        assert_eq!(history_entries(&file, &photo).len(), 1);
        // Revert annotation clears entries/snapshots, leaves a note,
        // and is itself not undoable.
        std::fs::write(snaps.join("real"), b"before").unwrap();
        push_history(&file, &snaps, &photo, HistoryEntry { ts: 2, summary: "Grayscale".into(), snapshot: Some("real".into()) }).unwrap();
        let cleared = annotate_history_cleared(&file, &snaps, &photo, "Reverted to original").unwrap();
        assert_eq!(cleared, 2);
        assert!(!snaps.join("real").exists());
        let entries = history_entries(&file, &photo);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].summary, "Reverted to original");
        assert_eq!(entries[0].snapshot, None);
        assert!(undo_last_edit(&file, &snaps, &photo).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_corrupt_file_is_backed_up_not_overwritten() {
        let dir = history_tempdir("corrupt");
        let file = dir.join("photos-history.json");
        let snaps = dir.join("history");
        std::fs::create_dir_all(&snaps).unwrap();
        let photo = dir.join("bird.png");
        std::fs::write(&photo, b"x").unwrap();
        std::fs::write(&file, b"{not json").unwrap();
        let (store, corrupt) = load_history_store(&file);
        assert!(store.is_empty() && corrupt);
        assert!(history_entries(&file, &photo).is_empty());
        // Saving backs the corrupt bytes up aside first.
        push_history(&file, &snaps, &photo, HistoryEntry { ts: 5, summary: "Rotate +90°".into(), snapshot: None }).unwrap();
        let asides: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().contains("corrupt")).collect();
        assert_eq!(asides.len(), 1);
        assert_eq!(std::fs::read(asides[0].path()).unwrap(), b"{not json");
        assert_eq!(history_entries(&file, &photo).len(), 1);
        // Wrong shape (valid JSON, no photos object) is corrupt too.
        std::fs::write(&file, b"[1,2]").unwrap();
        assert!(load_history_store(&file).1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn live_preview_matches_imagemagick() {
        // Values measured against ImageMagick convert
        // -brightness-contrast on rgb(100,150,200) / (100,150,128).
        let close = |a: f64, b: f64| assert!((a - b).abs() < 0.6, "{} vs {}", a, b);
        close(adjust_channel(100.0, 50, 0), 227.5);
        close(adjust_channel(150.0, -50, 0), 22.5);
        close(adjust_channel(100.0, 0, 50), 72.5);
        close(adjust_channel(150.0, 0, 50), 172.5);
        close(adjust_channel(100.0, 0, -50), 113.75);
        close(adjust_channel(100.0, 0, 25), 90.83);
        close(adjust_channel(150.0, 0, 75), 217.5);
        close(adjust_channel(100.0, 25, 25), 175.83);
        // Identity and clamping.
        close(adjust_channel(77.0, 0, 0), 77.0);
        close(adjust_channel(250.0, 100, 100), 255.0);
        close(adjust_channel(5.0, -100, 0), 0.0);
        // Pixel: opaque BGRA in, adjusted BGRA out; alpha kept.
        assert_eq!(adjust_pixel([200, 150, 100, 255], 50, 0, false), [255, 255, 228, 255]);
        assert_eq!(adjust_pixel([200, 150, 100, 0], 50, 50, false), [0, 0, 0, 0]);
        let gray = adjust_pixel([200, 150, 100, 255], 0, 0, true);
        assert_eq!(gray[0], gray[1]);
        assert_eq!(gray[1], gray[2]);
        assert_eq!(gray[3], 255);
    }

    #[test]
    fn rotate_crop_preview_transforms_pixels() {
        // 4x2 quadrant surface: TL red, TR green, BL blue, BR white.
        let src = cairo::ImageSurface::create(cairo::Format::ARgb32, 4, 2).unwrap();
        {
            let ctx = cairo::Context::new(&src).unwrap();
            for (x, y, rgb) in [(0.0, 0.0, (1.0, 0.0, 0.0)), (2.0, 0.0, (0.0, 1.0, 0.0)), (0.0, 1.0, (0.0, 0.0, 1.0)), (2.0, 1.0, (1.0, 1.0, 1.0))] {
                ctx.set_source_rgb(rgb.0, rgb.1, rgb.2);
                ctx.rectangle(x, y, 2.0, 1.0);
                let _ = ctx.fill();
            }
        }
        let px = |surf: &mut cairo::ImageSurface, x: i32, y: i32| {
            surf.flush();
            let stride = surf.stride() as usize;
            let data = surf.data().unwrap();
            let i = y as usize * stride + x as usize * 4;
            [data[i + 2], data[i + 1], data[i]] // BGRA -> RGB
        };
        // Rotate +90 CW: 2x4, TL becomes blue (was BL), TR red.
        let mut rot = transformed_preview(&src, 90, None, None).unwrap();
        assert_eq!((rot.width(), rot.height()), (2, 4));
        assert_eq!(px(&mut rot, 0, 0), [0, 0, 255]);
        assert_eq!(px(&mut rot, 1, 0), [255, 0, 0]);
        assert_eq!(px(&mut rot, 0, 3), [255, 255, 255]);
        assert_eq!(px(&mut rot, 1, 3), [0, 255, 0]);
        // Preset 1:1 on 4x2: centre 2x2 (green/blue boundary mix:
        // left column x=1 is red over blue).
        let mut sq = transformed_preview(&src, 0, Some((1, 1)), None).unwrap();
        assert_eq!((sq.width(), sq.height()), (2, 2));
        assert_eq!(px(&mut sq, 0, 0), [255, 0, 0]);
        assert_eq!(px(&mut sq, 1, 1), [255, 255, 255]);
        // Free crop right half then rotate: crop is 2x2
        // green/white; rotated CW -> white left, green right.
        let free = CropRect { x: 0.5, y: 0.0, w: 0.5, h: 1.0 };
        let mut fc = transformed_preview(&src, 90, None, Some(free)).unwrap();
        assert_eq!((fc.width(), fc.height()), (2, 2));
        assert_eq!(px(&mut fc, 0, 0), [255, 255, 255]);
        assert_eq!(px(&mut fc, 1, 0), [0, 255, 0]);
        // Identity when nothing pending.
        let id = transformed_preview(&src, 0, None, None).unwrap();
        assert_eq!((id.width(), id.height()), (4, 2));
    }

    #[test]
    fn preview_drag_inverse_mapping() {
        // Free rect inset, no rotate: preview SE drag outward
        // expands the original rect (the v0.0.26 gesture in
        // preview geometry: du=0.125 of an 0.8-wide sub-rect
        // is +0.1 original).
        let sub = CropRect { x: 0.1, y: 0.1, w: 0.8, h: 0.8 };
        let (dx, dy) = preview_delta_to_original(0.125, 0.125, sub, 0);
        assert!((dx - 0.1).abs() < 1e-9 && (dy - 0.1).abs() < 1e-9);
        assert_eq!(map_handle_from_preview(CropHandle::Se, 0), CropHandle::Se);
        // Rotate 90 CW: preview SE is the original NE corner;
        // preview +x/+y expands original top/right.
        assert_eq!(map_handle_from_preview(CropHandle::Se, 90), CropHandle::Ne);
        assert_eq!(map_handle_from_preview(CropHandle::Nw, -90), CropHandle::Ne);
        let (dx, dy) = preview_delta_to_original(0.1, 0.2, sub, 90);
        assert!((dx - 0.16).abs() < 1e-9 && (dy + 0.08).abs() < 1e-9);
        // Point mapping round-trips the sub-rect corners.
        let full = CropRect { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
        assert_eq!(preview_point_to_original(0.0, 0.0, full, 90), (0.0, 1.0));
        assert_eq!(preview_point_to_original(1.0, 1.0, full, 90), (1.0, 0.0));
        let (px_, py_) = preview_point_to_original(0.25, 0.5, sub, 0);
        assert!((px_ - 0.3).abs() < 1e-9 && (py_ - 0.5).abs() < 1e-9);
        // Preset centre rect in the original frame: 1:1 on
        // 800x600 unrotated; rotated 90 the centre square of
        // the 600x800 frame maps back to x .125.. w .75.
        let r = pending_original_rect(0, Some((1, 1)), None, 800, 600);
        assert_eq!(r, CropRect { x: 0.125, y: 0.0, w: 0.75, h: 1.0 });
        let r = pending_original_rect(90, Some((1, 1)), None, 800, 600);
        assert!((r.x - 0.125).abs() < 1e-9 && (r.w - 0.75).abs() < 1e-9 && r.y == 0.0 && r.h == 1.0, "{r:?}");
        assert_eq!(pending_original_rect(90, None, Some(sub), 800, 600), sub);
        assert_eq!(pending_original_rect(0, None, None, 800, 600), full);
    }

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        // Multi-block (>55 bytes forces a second block).
        assert_eq!(
            sha256_hex(&vec![b'a'; 1000]),
            "41edece42d63e8d9bf515a9ba6932e1c20cbc9f5a5d134645adb5db1b9737ea3"
        );
    }

    #[test]
    fn history_survives_rename_move_and_copy() {
        let dir = history_tempdir("identity");
        let file = dir.join("photos-history.json");
        let snaps = dir.join("history");
        std::fs::create_dir_all(&snaps).unwrap();
        let photo = dir.join("cat.png");
        std::fs::write(&photo, b"original").unwrap();
        std::fs::write(snaps.join("s1"), b"original").unwrap();
        // Record an edit as perform_recorded_edit does: the file
        // already carries the post-edit bytes at push time.
        std::fs::write(&photo, b"edited-bytes").unwrap();
        push_history(&file, &snaps, &photo, HistoryEntry { ts: 1, summary: "Grayscale".into(), snapshot: Some("s1".into()) }).unwrap();
        assert_eq!(history_entries(&file, &photo).len(), 1);
        // Rename + move to another folder: same inode.
        let moved_dir = dir.join("elsewhere");
        std::fs::create_dir_all(&moved_dir).unwrap();
        let moved = moved_dir.join("renamed-cat.png");
        std::fs::rename(&photo, &moved).unwrap();
        let entries = history_entries(&file, &moved);
        assert_eq!(entries.len(), 1, "history must survive rename/move");
        assert_eq!(entries[0].summary, "Grayscale");
        // Copy: new inode, same bytes -> content alias.
        let copy = dir.join("copy.png");
        std::fs::copy(&moved, &copy).unwrap();
        assert_ne!(identity_key(&copy), identity_key(&moved));
        assert_eq!(history_entries(&file, &copy).len(), 1, "history must survive copy");
        // Undo through the moved path restores the snapshot.
        let undone = undo_last_edit(&file, &snaps, &moved).unwrap();
        assert_eq!(undone.summary, "Grayscale");
        assert_eq!(std::fs::read(&moved).unwrap(), b"original");
        assert_eq!(history_entries(&file, &moved).len(), 0);
        // A different photo with different bytes has no history.
        let other = dir.join("other.png");
        std::fs::write(&other, b"unrelated").unwrap();
        assert!(history_entries(&file, &other).is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_legacy_path_key_migrates() {
        let dir = history_tempdir("legacy");
        let file = dir.join("photos-history.json");
        let snaps = dir.join("history");
        std::fs::create_dir_all(&snaps).unwrap();
        let photo = dir.join("old.png");
        std::fs::write(&photo, b"legacy-bytes").unwrap();
        // v1 file: keyed by canonical path, no aliases.
        let legacy = serde_json::json!({"version": 1, "photos": {
            history_key(&photo): [{"ts": 7, "summary": "Crop 10x10", "snapshot": null}]
        }});
        std::fs::write(&file, legacy.to_string()).unwrap();
        let entries = history_entries(&file, &photo);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].summary, "Crop 10x10");
        // Lookup migrated it to v2 identity key + aliases.
        let text = std::fs::read_to_string(&file).unwrap();
        let v: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(v["version"], 2);
        let id = identity_key(&photo).unwrap();
        assert!(v["photos"].get(&id).is_some(), "migrated to identity key: {}", text);
        assert!(v["photos"].get(&history_key(&photo)).is_none());
        // And it now survives a rename.
        let renamed = dir.join("old-renamed.png");
        std::fs::rename(&photo, &renamed).unwrap();
        assert_eq!(history_entries(&file, &renamed).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn history_uncapped_and_scrolls() {
        // v0.0.103: entries past the old rev().take(show)
        // cap are reachable — 8 entries, 3-row viewport
        // (980x620 panel), max offset 5 puts the oldest
        // entry (newest-first index 7) in the bottom
        // row; fits -> no scrollbar.
        assert_eq!(hist_max(8, 3), 5);
        assert_eq!(hist_max(4, 3), 1);
        assert_eq!(hist_max(3, 3), 0);
        assert_eq!(hist_max(2, 3), 0);
        assert_eq!(hist_max(8, 0), 0);
        assert_eq!(hist_max(8, 3) as usize + 3 - 1, 7);
        assert!(hist_scrollbar(736, 228, 462, 3, 3, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = hist_scrollbar(736, 228, 462, 3, 8, 0, &markhor_theme::Metrics::default()).expect("scrollbar");
        assert_eq!((sb.track_x, sb.track_y, sb.track_h, sb.max_off, sb.page),
                   (969, 462, 128, 5, 3)); // 2026-12-17 pitch 44
        assert_eq!(sb.thumb_y, 462);
        let end = hist_scrollbar(736, 228, 462, 3, 8, 5, &markhor_theme::Metrics::default()).expect("scrollbar");
        assert_eq!(end.thumb_y + end.thumb_h, 462 + 128);
        // Offsets clamp at both ends in the geometry.
        let over = hist_scrollbar(736, 228, 462, 3, 8, 99, &markhor_theme::Metrics::default()).expect("scrollbar");
        assert_eq!(over.thumb_y, end.thumb_y);
        let under = hist_scrollbar(736, 228, 462, 3, 8, -3, &markhor_theme::Metrics::default()).expect("scrollbar");
        assert_eq!(under.thumb_y, 462);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            end.thumb_y + 5, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 5);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            9999, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 5);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            -9999, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 0);
    }

    #[test]
    fn albums_uncapped_and_scrolls() {
        // v0.0.107: every album is in the list (was:
        // break past h - 190). At 980x620 (footer top
        // 470 = h - 150) the list
        // starts at y=146 with 1 folder row reserved
        // below: viewport 248, 16 albums content 608,
        // max offset 360, and max + viewport reaches
        // the last album's row bottom exactly.
        assert_eq!(albums_view_h(16, 146, 470, 1, &markhor_theme::Metrics::default()), 248);
        assert_eq!(albums_max(16, 248, &markhor_theme::Metrics::default()), 360);
        assert_eq!(360 + 248, albums_content_h(16, &markhor_theme::Metrics::default()));
        // When every album fits the viewport is the
        // content height, so Folders sits right below
        // exactly as before and there is no scrollbar.
        assert_eq!(albums_view_h(3, 146, 470, 1, &markhor_theme::Metrics::default()), 3 * album_pitch(&markhor_theme::Metrics::default()));
        assert_eq!(albums_max(3, 3 * album_pitch(&markhor_theme::Metrics::default()), &markhor_theme::Metrics::default()), 0);
        assert!(albums_scrollbar(216, 146, 3 * album_pitch(&markhor_theme::Metrics::default()), 3, 0, &markhor_theme::Metrics::default()).is_none());
        assert_eq!(albums_view_h(0, 146, 470, 1, &markhor_theme::Metrics::default()), 0);
        // More folder rows shrink the viewport (the
        // Folders section reserve), never overlap it;
        // a huge folder list floors at two rows.
        assert_eq!(albums_view_h(16, 146, 470, 3, &markhor_theme::Metrics::default()), 248 - 2 * album_pitch(&markhor_theme::Metrics::default()));
        assert_eq!(albums_view_h(16, 146, 470, 40, &markhor_theme::Metrics::default()), 2 * album_pitch(&markhor_theme::Metrics::default()) - 6);
        // Thumb geometry: gutter right of the rows,
        // top at offset 0, bottom flush at max.
        let sb = albums_scrollbar(216, 146, 248, 16, 0, &markhor_theme::Metrics::default()).expect("scrollbar");
        assert_eq!((sb.track_x, sb.track_y, sb.track_h, sb.max_off, sb.page),
            (209, 146, 248, 360, 248));
        assert_eq!(sb.thumb_y, 146);
        let end = albums_scrollbar(216, 146, 248, 16, 360, &markhor_theme::Metrics::default()).expect("scrollbar");
        assert_eq!(end.thumb_y + end.thumb_h, 146 + 248);
        // Offsets clamp at both ends in the geometry.
        let over = albums_scrollbar(216, 146, 248, 16, 9999, &markhor_theme::Metrics::default()).expect("scrollbar");
        assert_eq!(over.thumb_y, end.thumb_y);
        let under = albums_scrollbar(216, 146, 248, 16, -3, &markhor_theme::Metrics::default()).expect("scrollbar");
        assert_eq!(under.thumb_y, 146);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            end.thumb_y + 5, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 360);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            9999, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 360);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(
            -9999, 5, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off), 0);
    }

    #[test]
    fn snapshot_names_unique_and_content_copied() {
        let dir = history_tempdir("snap");
        let snaps = dir.join("history");
        let photo = dir.join("fish.jpg");
        std::fs::write(&photo, b"jpeg-bytes").unwrap();
        let a = take_snapshot(&snaps, &photo).unwrap();
        let b = take_snapshot(&snaps, &photo).unwrap();
        assert_ne!(a, b);
        assert_eq!(std::fs::read(snaps.join(&a)).unwrap(), b"jpeg-bytes");
        let _ = std::fs::remove_dir_all(&dir);
    }
    #[test]
    fn histogram_and_import_progress() {
        // Solid white surface: all mass in the top bin.
        let img = cairo::ImageSurface::create(cairo::Format::ARgb32, 40, 40).unwrap();
        {
            let ctx = cairo::Context::new(&img).unwrap();
            ctx.set_source_rgb(1.0, 1.0, 1.0);
            let _ = ctx.paint();
        }
        img.flush();
        let bins = histogram_bins(&img);
        assert!(bins[31] > 0, "{bins:?}");
        assert_eq!(bins[0], 0);
        // Import progress + cancel flag honoured.
        let progress = std::sync::Arc::new(std::sync::Mutex::new((0usize, 0usize)));
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
        let (n, _total, cancelled) = import_folder_progress(
            &std::env::temp_dir(), &progress, &cancel);
        assert_eq!(n, 0);
        assert!(cancelled || _total == 0);
    }

    #[test]
    fn copy_clean_no_partial_on_failure() {
        let dir = std::env::temp_dir().join(format!("markhor-photos-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dst = dir.join("out.jpg");
        assert!(copy_clean(&dir.join("missing.jpg"), &dst).is_err());
        assert!(!dst.exists());
        std::fs::write(dir.join("in.jpg"), b"jpeg").unwrap();
        assert_eq!(copy_clean(&dir.join("in.jpg"), &dst).unwrap(), 4);
        assert_eq!(std::fs::read(&dst).unwrap(), b"jpeg");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
