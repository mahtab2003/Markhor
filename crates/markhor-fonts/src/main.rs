// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-fonts — Font Book for Markhor.
//!
//! Browser over the machine's real fontconfig data (All / User /
//! System / Favourites collections; favourites persist): families
//! grouped with their styles (fc-list) and a pangram preview at
//! several sizes rendered in the selected family. User fonts can
//! be validated, installed into ~/.local/share/fonts and removed
//! again (GUI buttons/menus and the --validate/--install/--remove/
//! --list CLI); system fonts are never touched. Validation is by
//! content — sfnt/WOFF magic bytes plus fontconfig acceptance via
//! fc-query — never by filename extension alone.

use std::collections::BTreeMap;

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::ConnectionExt as _;

use markhor_appkit::Hits;
use markhor_theme::LiveTheme;

#[derive(Clone)]
struct Family {
    name: String,
    styles: Vec<String>,
    files: Vec<String>,
    foundry: String,
    user: bool,
    /// Phase 4: user font moved to fonts-disabled/ —
    /// fontconfig does not scan it, so the family is off
    /// everywhere until re-enabled here.
    disabled: bool,
}

/// Favourite families persist in fonts.toml
/// ({"favourites": [names]}), like Calculator's state.
fn favourites_path() -> std::path::PathBuf {
    markhor_core::config_file("fonts.toml")
}

fn load_favourites() -> Vec<String> {
    markhor_core::read_toml_json(&favourites_path())
        .get("favourites")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

fn save_favourites(favs: &[String]) {
    let _ = markhor_core::write_toml_json(
        &favourites_path(),
        &serde_json::json!({"favourites": favs}),
    );
}

/// Toggle `name` in the favourites list; returns the new
/// state. Pure for tests.
fn toggle_favourite(favs: &mut Vec<String>, name: &str) -> bool {
    if let Some(pos) = favs.iter().position(|f| f == name) {
        favs.remove(pos);
        false
    } else {
        favs.push(name.to_string());
        true
    }
}

fn user_fonts_dir() -> std::path::PathBuf {
    let d = markhor_core::home_dir().join(".local/share/fonts");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn disabled_fonts_dir() -> std::path::PathBuf {
    let d = markhor_core::home_dir().join(".local/share/fonts-disabled");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Phase 4 duplicate detection (§6.2): a family installed
/// both as a user font and a system font (or with more
/// files than styles) has duplicate copies; fontconfig
/// picks one unpredictably, so say so in the info line.
fn duplicate_note(fam: &Family, user_dir: &std::path::Path) -> Option<String> {
    let user_files = user_files_of(&fam.files, user_dir).len();
    let other = fam.files.len().saturating_sub(user_files);
    if user_files > 0 && other > 0 {
        Some(format!(
            "Duplicate: {} user + {} system cop{}",
            user_files,
            other,
            if other == 1 { "y" } else { "ies" }
        ))
    } else if fam.files.len() > fam.styles.len() && fam.styles.len() > 0 {
        Some(format!(
            "Duplicate: {} files for {} style{}",
            fam.files.len(),
            fam.styles.len(),
            if fam.styles.len() == 1 { "" } else { "s" }
        ))
    } else {
        None
    }
}

/// Move a user family's files between the fonts dir and
/// fonts-disabled/ (enable/disable). Returns files moved.
/// System fonts are never touched: only files already in
/// one of the two user dirs move.
fn set_font_enabled_in(
    fam: &Family,
    enable: bool,
    user_dir: &std::path::Path,
    disabled_dir: &std::path::Path,
) -> usize {
    let (from, to) = if enable {
        (disabled_dir, user_dir)
    } else {
        (user_dir, disabled_dir)
    };
    let _ = std::fs::create_dir_all(to);
    let mut n = 0;
    for f in &fam.files {
        let path = std::path::Path::new(f);
        if !is_user_font_path(path, from) {
            continue;
        }
        if let Some(name) = path.file_name() {
            let dest = to.join(name);
            // Never overwrite a different font already in
            // the target dir (rename replaces silently).
            if std::fs::symlink_metadata(&dest).is_ok() {
                println!("FONTS_SKIP_EXISTS path={}", dest.display());
                continue;
            }
            if std::fs::rename(path, &dest)
                .or_else(|_| std::fs::copy(path, &dest).and_then(|_| std::fs::remove_file(path)))
                .is_ok()
            {
                n += 1;
                println!(
                    "FONTS_{} path={}",
                    if enable { "ENABLED" } else { "DISABLED" },
                    dest.display()
                );
            }
        }
    }
    n
}

fn load_fonts() -> Vec<Family> {
    let out = std::process::Command::new("fc-list")
        .args(["--format", "%{family}|%{style}|%{file}|%{foundry}\n"])
        .output();
    let user_dir = user_fonts_dir();
    let mut map: BTreeMap<String, Family> = BTreeMap::new();
    if let Ok(o) = out {
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            let parts: Vec<&str> = line.split('|').collect();
            if parts.len() < 3 {
                continue;
            }
            // fc-list families can carry comma-separated
            // fallbacks; the first name is the family's own.
            let fam = parts[0].split(',').next().unwrap_or(parts[0]).trim().to_string();
            if fam.is_empty() {
                continue;
            }
            let file = parts[2].trim().to_string();
            let entry = map.entry(fam.clone()).or_insert_with(|| Family {
                name: fam,
                styles: Vec::new(),
                files: Vec::new(),
                foundry: String::new(),
                user: false,
                disabled: false,
            });
            for st in parts[1].split(',') {
                let st = st.trim().to_string();
                if !st.is_empty() && !entry.styles.contains(&st) {
                    entry.styles.push(st);
                }
            }
            if !file.is_empty() && !entry.files.contains(&file) {
                entry.files.push(file.clone());
            }
            if is_user_font_path(std::path::Path::new(&file), &user_dir) {
                entry.user = true;
            }
            if parts.len() > 3 && entry.foundry.is_empty() {
                entry.foundry = parts[3].trim().to_string();
            }
        }
    }
    // Phase 4: disabled user fonts are invisible to
    // fc-list; enumerate fonts-disabled/ directly so they
    // can be seen and re-enabled (Disabled collection).
    let disabled_dir = disabled_fonts_dir();
    if let Ok(rd) = std::fs::read_dir(&disabled_dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Ok(info) = validate_font(&path) else { continue };
            let file = path.to_string_lossy().to_string();
            let entry = map.entry(info.family.clone()).or_insert_with(|| Family {
                name: info.family.clone(),
                styles: Vec::new(),
                files: Vec::new(),
                foundry: String::new(),
                user: true,
                disabled: true,
            });
            if !info.style.is_empty() && !entry.styles.contains(&info.style) {
                entry.styles.push(info.style);
            }
            if !entry.files.contains(&file) {
                entry.files.push(file);
            }
            entry.user = true;
            // Only "disabled" when no enabled copy exists:
            // a family with a system copy + a disabled user
            // copy is still usable everywhere.
            let has_enabled = entry.files.iter().any(|f| {
                !std::path::Path::new(f).starts_with(&disabled_dir)
            });
            entry.disabled = !has_enabled;
        }
    }
    map.into_values().collect()
}

/// What fc-query reports about a validated font file.
#[derive(Clone, Debug)]
struct FontInfo {
    family: String,
    style: String,
    format: String,
    /// Container kind from the magic bytes ("TrueType", "OpenType/CFF",
    /// "TrueType Collection", "WOFF", "WOFF2").
    kind: &'static str,
}

/// Recognise a font container by its first four bytes. The filename
/// extension is deliberately not consulted: a text file renamed
/// .ttf is not a font, and a real font named .txt still is one
/// (fontconfig content-scans the user fonts dir either way).
fn font_magic(head: &[u8]) -> Option<&'static str> {
    if head.len() < 4 {
        return None;
    }
    match &head[..4] {
        [0x00, 0x01, 0x00, 0x00] | b"true" => Some("TrueType"),
        b"OTTO" => Some("OpenType/CFF"),
        b"ttcf" => Some("TrueType Collection"),
        b"wOFF" => Some("WOFF"),
        b"wOF2" => Some("WOFF2"),
        _ => None,
    }
}

/// Validate a font file by content: magic bytes first, then real
/// fontconfig acceptance via `fc-query` (which rejects corrupt and
/// truncated files whose header alone looks right, and formats
/// fontconfig cannot use such as WOFF). On success returns the
/// family/style/format fontconfig itself reports.
fn validate_font(path: &std::path::Path) -> Result<FontInfo, String> {
    use std::io::Read as _;
    if !path.is_file() {
        return Err(format!("no such file: {}", path.display()));
    }
    let mut head = [0u8; 4];
    let read = std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    if read < 4 {
        return Err(format!("truncated file ({} bytes), not a font: {}", read, path.display()));
    }
    let kind = font_magic(&head).ok_or_else(|| {
        format!(
            "not a font file (bad magic {:02x} {:02x} {:02x} {:02x}): {}",
            head[0], head[1], head[2], head[3],
            path.display()
        )
    })?;
    let out = std::process::Command::new("fc-query")
        .args(["--format", "%{family}|%{style}|%{fontformat}\n", "--"])
        .arg(path)
        .output()
        .map_err(|e| format!("cannot validate: fc-query unavailable ({})", e))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        let why = why.lines().next().unwrap_or("").trim();
        return Err(format!(
            "fontconfig rejects this {} file{}: {}",
            kind,
            if why.is_empty() { String::new() } else { format!(" ({})", why) },
            path.display()
        ));
    }
    let line = String::from_utf8_lossy(&out.stdout);
    let parts: Vec<&str> = line.trim().split('|').collect();
    let family = parts.first().map(|f| f.split(',').next().unwrap_or(f).trim().to_string()).unwrap_or_default();
    if family.is_empty() {
        return Err(format!("fontconfig reports no family for: {}", path.display()));
    }
    Ok(FontInfo {
        family,
        style: parts.get(1).map(|s| s.split(',').next().unwrap_or(s).trim().to_string()).unwrap_or_default(),
        format: parts.get(2).map(|s| s.trim().to_string()).unwrap_or_default(),
        kind,
    })
}

/// True when `path` lives in the user fonts dir (lexically, or after
/// resolving symlinks on both sides so a symlinked $HOME still
/// matches the paths fontconfig reports). This is the guard that
/// keeps removal away from system fonts.
fn is_user_font_path(path: &std::path::Path, user_dir: &std::path::Path) -> bool {
    // Canonical only: the lexical check accepted
    // ~/.local/share/fonts/../../Documents/x, and the CLI
    // remover then deleted an arbitrary user file. A
    // symlink inside the fonts dir pointing out also
    // resolves outside and is refused for removal (the
    // link itself can be removed in Minder).
    if let (Ok(p), Ok(d)) = (std::fs::canonicalize(path), std::fs::canonicalize(user_dir)) {
        return p != d && p.starts_with(&d);
    }
    // Nonexistent path (classification only; removal will
    // fail on its own): compare lexically NORMALISED paths,
    // so fonts/../secret resolves outside and is refused.
    fn normalize(p: &std::path::Path) -> std::path::PathBuf {
        let mut out = std::path::PathBuf::new();
        for c in p.components() {
            match c {
                std::path::Component::CurDir => {}
                std::path::Component::ParentDir => {
                    out.pop();
                }
                other => out.push(other.as_os_str()),
            }
        }
        out
    }
    let (p, d) = (normalize(path), normalize(user_dir));
    p != d && p.starts_with(&d)
}

/// The subset of a family's files that are user-installed.
fn user_files_of<'a>(files: &'a [String], user_dir: &std::path::Path) -> Vec<&'a String> {
    files.iter().filter(|f| is_user_font_path(std::path::Path::new(f), user_dir)).collect()
}

fn refresh_cache(user_dir: &std::path::Path) -> bool {
    // Phase 4 §5.3: fc-cache can stall on a huge font dir;
    // bound it at 5 s instead of hanging the window.
    let mut child = match std::process::Command::new("fc-cache")
        .arg("-f")
        .arg(user_dir)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return false,
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        match child.try_wait() {
            Ok(Some(s)) => return s.success(),
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// Install a font file for the current user: validate by content
/// first (a rejected file never lands in ~/.local/share/fonts),
/// then copy in and refresh the fontconfig cache. Installing a
/// file whose name already exists in the user dir overwrites it
/// (reinstall/update) and reports `replaced`; a source already in
/// the user dir is refused instead of being copied onto itself.
fn install_font(src: &std::path::Path) -> Result<(std::path::PathBuf, FontInfo, bool), String> {
    let info = validate_font(src)?;
    let user_dir = user_fonts_dir();
    if is_user_font_path(src, &user_dir) {
        return Err(format!("already in the user fonts directory: {}", src.display()));
    }
    let dest = user_dir.join(src.file_name().ok_or("bad name")?);
    let replaced = dest.exists();
    // Copy via a staging name so a failed copy never leaves a
    // partial font at the destination.
    let staging = user_dir.join(format!(".markhor-fonts-install-{}.tmp", std::process::id()));
    if let Err(e) = std::fs::copy(src, &staging).and_then(|_| std::fs::rename(&staging, &dest)) {
        let _ = std::fs::remove_file(&staging);
        return Err(format!("cannot install to {}: {}", dest.display(), e));
    }
    let cache = refresh_cache(&user_dir);
    println!(
        "FONTS_INSTALLED path={} replaced={} cache={} family={:?}",
        dest.to_string_lossy(),
        replaced,
        if cache { "ok" } else { "failed" },
        info.family
    );
    Ok((dest, info, replaced))
}

/// Remove a family's user-installed files (system fonts are
/// never touched). Returns how many files were removed.
fn remove_user_font(family: &Family) -> usize {
    let user_dir = user_fonts_dir();
    let mut n = 0;
    for f in user_files_of(&family.files, &user_dir) {
        if std::fs::remove_file(f).is_ok() {
            n += 1;
            println!("FONTS_REMOVED path={}", f);
        }
    }
    if n > 0 {
        refresh_cache(&user_dir);
    }
    n
}

/// CLI/GUI removal by family name or by file. A file argument must
/// resolve inside the user fonts dir; a family must have user
/// files. Anything else — above all a system font — fails and
/// touches nothing. Returns (files removed, was-family-lookup).
fn remove_font_target(target: &str) -> Result<(usize, bool), String> {
    let user_dir = user_fonts_dir();
    let as_path = std::path::PathBuf::from(target);
    // A bare filename that exists in the user dir is a file target;
    // anything containing a path separator is one too.
    let file_candidate = if target.contains('/') {
        Some(as_path.clone())
    } else if user_dir.join(target).is_file() {
        Some(user_dir.join(target))
    } else {
        None
    };
    if let Some(path) = file_candidate {
        if !is_user_font_path(&path, &user_dir) {
            return Err(format!(
                "refusing to remove non-user font (system fonts are never touched): {}",
                path.display()
            ));
        }
        if !path.is_file() {
            return Err(format!("no such user font file: {}", path.display()));
        }
        std::fs::remove_file(&path).map_err(|e| format!("cannot remove {}: {}", path.display(), e))?;
        println!("FONTS_REMOVED path={}", path.display());
        refresh_cache(&user_dir);
        return Ok((1, false));
    }
    let families = load_fonts();
    let fam = families
        .iter()
        .find(|f| f.name == target)
        .or_else(|| families.iter().find(|f| f.name.eq_ignore_ascii_case(target)))
        .ok_or_else(|| format!("no such font family or user font file: {}", target))?;
    if user_files_of(&fam.files, &user_dir).is_empty() {
        return Err(format!(
            "{} is a system font; refusing to remove it (only user fonts in {} can be removed)",
            fam.name,
            user_dir.display()
        ));
    }
    let n = remove_user_font(fam);
    if n == 0 {
        return Err(format!("could not remove any user font files for {}", fam.name));
    }
    Ok((n, true))
}

struct Fonts {
    conn: markhor_appkit::Conn,
    win: x11rb::protocol::xproto::Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    families: Vec<Family>,
    selected: usize, // index into families
    scroll: i32,
    /// v0.0.77 family-list scrollbar thumb drag:
    /// (grab offset, track_y, track_h, thumb_h, max_off),
    /// same shape as the other apps' sb_drag, plus the
    /// last-scroll instant for scrollbar_visibility.
    sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_scroll: std::time::Instant,
    collection: u8, // 0 all, 1 user, 2 system, 3 favourites, 4 disabled
    favourites: Vec<String>,
    f_search: String,
    f_search_c: usize,
    f_preview: String,
    f_preview_c: usize,
    f_install: String,
    f_install_c: usize,
    focus: u8, // 0 none, 1 search, 2 preview, 3 install
    edit_anchor: Option<usize>,
    preview_size: f64,
    status: String,
    // Item I1: context menu + clipboard (family list).
    menu: markhor_appkit::ContextMenu,
    clip: markhor_appkit::Clipboard,
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
    empty_log: String,
}

/// v0.0.77 family-list scrollbar. Audit: the family
/// list offset (scroll) was wheel-only (ButtonPress
/// detail 4/5, +-3 rows, clamped only at the top —
/// wheeling down ran past the end, draw() clamped the
/// painted start but the offset itself kept growing)
/// with no painted thumb, no thumb drag and no track
/// click, and the wheel scrolled the list from
/// anywhere in the window, preview pane included.
/// Same pattern as Podcasts v0.0.74-76: offset stays
/// in row units, shared appkit scrollbar math with
/// view = visible rows and max = hidden rows, one
/// geometry helper shared by painting and the press
/// hit-test. (Voice Notes and Store remain wheel-only,
/// named not hidden.)
fn list_row_pitch(m: &markhor_theme::Metrics) -> i32 { m.list_row_height }
const LIST_BOTTOM_GAP: i32 = 16;

/// v0.0.210: the single Collections-row top.
/// The rows were fixed at y=42 under the
/// "Collections" heading at y=14, so at
/// font_size 17 the All Fonts pill (top
/// y=38) sliced the heading glyph bottoms
/// (ink rel 21..37+ cut at 38; default ink
/// 19..29, 8 px clear). The top is now the
/// fonts_collections_top token bounded below
/// by the heading line height
/// (font_size x line_height_factor) plus
/// spacing_sm and the 4 px pill offset:
/// default reserve 41, so 42 exact; font17
/// top=49, pill top 45. Paint, hits,
/// scrollbar, wheel and key handlers all
/// take this one fn (via list_top).
const HEADING_Y: i32 = 14;
const COLLECTION_PILL_OFFSET: i32 = 4;

fn collections_top(m: &markhor_theme::Metrics) -> i32 {
    let heading_h = (m.font_size.max(0.0)
        * m.line_height_factor.max(0.0)).ceil() as i32;
    m.fonts_collections_top.max(
        HEADING_Y + heading_h
            + m.spacing_sm.max(0)
            + COLLECTION_PILL_OFFSET)
}

/// Family-list top: collections rows (All / User /
/// System / Favourites / Disabled), then the search field
/// (42 + 5x30 + 46 = 238 at defaults).
fn list_top(m: &markhor_theme::Metrics) -> i32 {
    collections_top(m) + 5 * list_row_pitch(m) + 46
}

fn list_visible_rows(h: i32, m: &markhor_theme::Metrics) -> i32 {
    ((h - list_top(m) - LIST_BOTTOM_GAP) / list_row_pitch(&m)).max(1)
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

fn list_scrollbar(sw: i32, h: i32, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<ListScrollbar> {
    let visible = list_visible_rows(h, &m);
    let max_off = total as i32 - visible;
    // Track spans the list viewport: first row top
    // (list_top - 4) down to the list's bottom gap.
    let track_y = list_top(m) - 4;
    let track_h = h - LIST_BOTTOM_GAP - track_y;
    if max_off <= 0 || track_h <= 0 {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide at the sidebar's right
    // edge; the press is checked before the family
    // row hits it overlaps.
    Some(ListScrollbar {
        track_x: (sw - 10).max(0), track_y, track_h, thumb_y, thumb_h,
        max_off, page: visible,
    })
}

/// v0.0.191 bounded Fonts geometry. Audit: the
/// No Fonts Found state used the fixed 600 px
/// box centred at (px+w)/2, so it sat 12 px
/// right of the preview-pane centre at the
/// default 940 width (box 309..909 against the
/// 278..916 pane) and at narrow 700 clipped
/// over the sidebar and past the window edge
/// (box 189..789 against the 278..676 pane).
/// Neighbour audit at font_size 17 / narrow:
/// the sidebar token was unclamped (a token
/// wider than the window painted past the
/// edge) and its widths (sw-16, sw-28, sw-24,
/// sw-32) could go negative under a small
/// token, the Collections heading was
/// unbounded, the preview pane width
/// (w-px-24) and every width derived from it
/// (heading/info/file/preview/specimen/counts/
/// status) could go negative, the Size label
/// was unbounded against a slider fixed at
/// px+90 with width pw-90 (negative below
/// pw=90) whose knob painted 8 px past the
/// pane at full size, and the install row's
/// field (pw-320) went negative below pw=320
/// while Validate/Install Font/Remove kept
/// fixed 84/104/108 px widths that painted
/// over the sidebar and ellipsised their
/// labels at large text. Now the empty box is
/// capped at fonts_empty_max_width and centred
/// on the preview pane (278..916 at 940, cx
/// 597, 600 box exact; 278..676 at narrow
/// 700, cx 477, 398 box), the install buttons
/// grow to measured labels (84/104/108 floors,
/// exact at 940 and narrow 700) and the row
/// shrinks inside the pane, the slider starts
/// after its measured label (90 floor) with
/// its knob inside the pane, and neighbour
/// widths clamp at 0; the styles/info line
/// ellipsises on one line (its second wrapped
/// line painted over the file path at large
/// text) and specimen rows keep wholly clear
/// of the install strip. Pure; FONTS_EMPTY logs
/// it (shown=1 only when no family is
/// selected, i.e. fontconfig reported none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EmptyGeom { px: i32, pw: i32, cx: i32, w: i32 }

/// v0.0.208: the single Fonts sidebar width.
/// The sidebar was fixed 250 everywhere, so at
/// narrow 480 the preview pane was pw=178: the
/// install path field collapsed to field_w=0
/// (invisible, zero-width hit) and the
/// Validate/Install Font/Remove buttons
/// ellipsised. Now the sidebar shrinks 1:1
/// below the preview-pane reserve
/// (fonts_preview_min_width) to
/// fonts_sidebar_min_width: sw=120, px=148,
/// pw=308 at 480; exact 250 at w >= 610.
/// Paint, hits, scrollbars and wheel all take
/// this one fn.
fn sidebar_w(w: i32, m: &markhor_theme::Metrics) -> i32 {
    let reserve = m.fonts_preview_min_width.max(0) + 52;
    (m.fonts_sidebar_width + (m.font_size-11.0).max(0.0) as i32 * 8)
        .min((w - reserve).max(m.fonts_sidebar_min_width.max(0)))
        .clamp(0, w.max(0))
}

fn fonts_empty_geom(w: i32, sw: i32,
                    m: &markhor_theme::Metrics) -> EmptyGeom {
    let px = (sw + 28).min(w.max(0));
    let pw = (w - 24 - px).max(0);
    EmptyGeom {
        px,
        pw,
        cx: px + pw / 2,
        w: m.fonts_empty_max_width.max(0).min(pw),
    }
}

/// Pane text width past a fixed inset, clamped
/// at 0 (was pw-inset, negative at degenerate
/// widths / small sidebar tokens).
fn pane_text_w(pw: i32, inset: i32) -> i32 {
    (pw - inset).max(0)
}

/// Install row (pure): field + Validate /
/// Install Font / Remove, right-aligned ending
/// at px+pw exactly as before (field pw-320,
/// buttons 84/104/108 with 8 px gaps at 940
/// and narrow 700). Buttons grow to measured
/// labels (floors above); below the pane width
/// the row shrinks inside the pane instead of
/// the field going negative and the buttons
/// painting over the sidebar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct InstallGeom {
    field_x: i32, field_w: i32,
    validate_x: i32, validate_w: i32,
    install_x: i32, install_w: i32,
    remove_x: i32, remove_w: i32,
}

fn install_geom(px: i32, pw: i32, validate_natural: i32,
                install_natural: i32, remove_natural: i32,
                m: &markhor_theme::Metrics) -> InstallGeom {
    let pw = pw.max(0);
    // Gaps shrink with a degenerate pane so the
    // sequential positions never pass px+pw.
    let gap = 8.min(pw / 3);
    // v0.0.208: the field keeps a minimum
    // natural width (fonts_install_field_min_
    // width) instead of collapsing to 0 below
    // pw=320; the bounded row shrinks field and
    // buttons proportionally inside the pane.
    // Exact while pw-320 >= the minimum
    // (pw >= 416 at defaults).
    let widths = markhor_appkit::bounded_button_row_gap(
        &[pane_text_w(pw, 320)
            .max(m.fonts_install_field_min_width.max(0)),
          84.max(validate_natural.max(0)),
          104.max(install_natural.max(0)),
          108.max(remove_natural.max(0))],
        pw, gap, m);
    let (field_w, validate_w, install_w, remove_w) =
        (widths[0], widths[1], widths[2], widths[3]);
    let field_x = px;
    let validate_x = field_x + field_w + gap;
    let install_x = validate_x + validate_w + gap;
    let remove_x = install_x + install_w + gap;
    InstallGeom {
        field_x, field_w, validate_x, validate_w,
        install_x, install_w, remove_x, remove_w,
    }
}

/// Size label + slider (pure): label bound,
/// slider x/width. The slider starts after the
/// measured label (90 px floor, exact at 940
/// and narrow 700 while the label fits) and
/// stays inside the pane; the knob centre
/// clamps so the 16 px knob never paints past
/// either end (was 8 px past the pane at full
/// size).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SliderGeom { label_max: i32, slider_x: i32, slider_w: i32 }

fn slider_geom(px: i32, pw: i32, label_natural: i32,
               m: &markhor_theme::Metrics) -> SliderGeom {
    let pw = pw.max(0);
    let offset = 90.max(label_natural.max(0) + m.spacing_sm)
        .min(pw);
    SliderGeom {
        label_max: pane_text_w(offset, m.spacing_sm),
        slider_x: px + offset,
        slider_w: pw - offset,
    }
}

fn slider_knob_x(g: &SliderGeom, frac: f64) -> f64 {
    let x = g.slider_x as f64
        + g.slider_w as f64 * frac.clamp(0.0, 1.0);
    if g.slider_w >= 16 {
        x.clamp(g.slider_x as f64 + 8.0,
                (g.slider_x + g.slider_w) as f64 - 8.0)
    } else {
        g.slider_x as f64 + g.slider_w as f64 / 2.0
    }
}

impl Fonts {
    fn scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.sb_drag.is_some()
                    || self.last_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.77 family-list scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track
    /// click pages/jumps per scrollbar_click, only
    /// while shown, checked before the family row hits.
    fn scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let m = self.theme.metrics.clone();
        if !self.scrollbar_shown(&m) {
            return false;
        }
        let total = self.visible().len();
        let Some(sb) = list_scrollbar(sidebar_w(self.w, &m), self.h, total, self.scroll, &self.theme.metrics)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sidebar_w(self.w, &m)
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("FONTS_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.scroll = next;
            println!("FONTS_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// Indices into families passing collection + search.
    fn visible(&self) -> Vec<usize> {
        let q = self.f_search.trim().to_lowercase();
        self.families
            .iter()
            .enumerate()
            .filter(|(_, f)| match self.collection {
                1 => f.user,
                2 => !f.user,
                3 => self.favourites.contains(&f.name),
                4 => f.disabled,
                _ => true,
            })
            .filter(|(_, f)| q.is_empty() || f.name.to_lowercase().contains(&q) || f.styles.iter().any(|s| s.to_lowercase().contains(&q)))
            .map(|(i, _)| i)
            .collect()
    }

    /// v0.0.45: retained-scene draw. Nodes: backdrop /
    /// sidebar (collections + search + family list) /
    /// preview (heading, preview field, size slider,
    /// specimen) / install strip (install field, Validate/
    /// Install/Remove, counts, status). Typing preview
    /// text or moving the size slider repaints the preview
    /// only; typing an install path repaints the strip
    /// only; selecting a family repaints sidebar + preview
    /// (+ strip when the Remove button's active state or
    /// the counts change); an unchanged frame paints/
    /// presents 0. fc-list enumeration, validation and
    /// install/remove are untouched.
    fn draw(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        // v0.0.77: clamp the offset itself (not just the
        // painted start), so filtering, installing or
        // resizing cannot strand it past the end.
        let max_off = (self.visible().len() as i32 - list_visible_rows(self.h, &self.theme.metrics)).max(0);
        self.scroll = self.scroll.clamp(0, max_off);
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        let gen = self.theme.generation;
        let sw = sidebar_w(w, &m);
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
            // Collection counts, the filtered row list and
            // the empty message all derive from the family
            // set + collection + search text.
            let fams: Vec<String> = self.families.iter()
                .map(|f| format!("{}|{}|{}", f.name, f.user, f.styles.join(","))).collect();
            let side = (fams.join(";"), self.collection, self.selected, self.scroll,
                self.f_search.clone(), self.f_search_c, self.focus == 1,
                self.scrollbar_shown(&m), self.favourites.join(";"));
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&side.0).u64(side.1 as u64).u64(side.2 as u64)
                    .i32(side.3).str(&side.4).u64(side.5 as u64).bool(side.6)
                    .bool(caret && side.6).bool(side.7).str(&side.8);
            }));
        }
        {
            // Preview band stops 4px above the install row
            // (body: field at h-104) so the strip below
            // holds that row's focus ring (inset + width).
            let b = Bounds::new(sw, 0, (w - sw).max(0), (h - 108).max(0));
            let ctl = self.ctl_fp(b);
            let fam = self.families.get(self.selected)
                .map(|f| format!("{}|{}|{}|{}|{}", f.name, f.styles.join(","),
                    f.files.join(","), f.foundry, f.user))
                .unwrap_or_default();
            let prev = (fam, self.f_preview.clone(), self.f_preview_c,
                self.focus == 2, self.preview_size);
            specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&prev.0).str(&prev.1).u64(prev.2 as u64)
                    .bool(prev.3).bool(caret && prev.3).f64(prev.4);
            }));
        }
        {
            let b = Bounds::new(sw, (h - 108).max(0), (w - sw).max(0), 108.min(h));
            let ctl = self.ctl_fp(b);
            // Remove is accent-active only for a user font;
            // the counts line tracks the filtered list.
            let sel = self.families.get(self.selected);
            let strip = (self.f_install.clone(), self.f_install_c, self.focus == 3,
                self.status.clone(), self.families.len(), self.visible().len(),
                sel.is_some(), sel.map(|f| f.user).unwrap_or(false));
            specs.push(base(4, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&strip.0).u64(strip.1 as u64).bool(strip.2)
                    .bool(caret && strip.2).str(&strip.3).u64(strip.4 as u64)
                    .u64(strip.5 as u64).bool(strip.6).bool(strip.7);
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

    /// v0.0.45 scene: fingerprint of the keyboard-focus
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
            // Sidebar: collections + search + family list.
            let sw = sidebar_w(w, &m);
            markhor_render::set(&ctx, t.colors.c(&t.colors.surface));
            ctx.rectangle(0.0, 0.0, sw as f64, h as f64);
            let _ = ctx.fill();
            markhor_render::draw_text_box(&ctx, 16.0, HEADING_Y as f64, pane_text_w(sw, 32) as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "Collections", false);
            let user_n = self.families.iter().filter(|f| f.user).count();
            let mut y = collections_top(&m);
            let fav_n = self.families.iter().filter(|f| self.favourites.contains(&f.name)).count();
            let dis_n = self.families.iter().filter(|f| f.disabled).count();
            for (coll, label) in [(0u8, format!("All Fonts ({})", self.families.len())), (1, format!("User Fonts ({})", user_n)), (2, format!("System Fonts ({})", self.families.len() - user_n)), (3, format!("Favourites ({})", fav_n)), (4, format!("Disabled ({})", dis_n))] {
                if self.collection == coll {
                    markhor_appkit::draw_sidebar_row_bubble(&ctx, sw, y - COLLECTION_PILL_OFFSET, m.list_row_height - 4, &m, &t);
                }
                markhor_render::draw_text_box_vcenter(&ctx, markhor_appkit::sidebar_row_geom(sw, y, m.list_row_height - 4, &m).label_x, (y - COLLECTION_PILL_OFFSET) as f64, pane_text_w(sw, 28) as f64, (m.list_row_height - 4) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &label, false);
                self.hits.push(8, y - COLLECTION_PILL_OFFSET, pane_text_w(sw, 16), m.list_row_height - 4, &format!("collection:{}", coll));
                y += m.list_row_height;
            }
            markhor_appkit::search_field(&ctx, &mut self.hits, 12, y + 6, pane_text_w(sw, 24), &self.f_search, self.f_search_c, self.focus == 1, "Search fonts", "field:search", Some("search:clear"), &m, &t);
            let list_y = y + 46;
            debug_assert_eq!(list_y, list_top(&m));
            let visible = self.visible();
            let row_h = list_row_pitch(&m);
            let rows = list_visible_rows(h, &m);
            let start = self.scroll.max(0).min((visible.len() as i32 - rows).max(0));
            let mut ry = list_y;
            // Selected family carries its name: filled
            // pair, never raw accent + white (dark
            // blue 3.65:1, yellow 1.4:1).
            let (row_fill, row_ink) = t.colors.accent_pair();
            for &i in visible.iter().skip(start as usize).take(rows as usize) {
                let fam = &self.families[i];
                if i == self.selected {
                    markhor_render::fill_rounded(&ctx, 8.0, ry as f64 - 4.0, pane_text_w(sw, 16) as f64, (m.list_row_height - 4) as f64, m.selection_radius, row_fill);
                }
                let col = if i == self.selected { row_ink } else { t.colors.c(&t.colors.text) };
                let label = match (self.favourites.contains(&fam.name), fam.user, fam.disabled) {
                    (_, _, true) => format!("{} (disabled)", fam.name),
                    (true, true, false) => format!("★ {} (user)", fam.name),
                    (true, false, false) => format!("★ {}", fam.name),
                    (false, true, false) => format!("{} (user)", fam.name),
                    (false, false, false) => fam.name.clone(),
                };
                markhor_render::draw_text_box_vcenter_highlighted(&ctx, 16.0, (ry - 4) as f64, pane_text_w(sw, 28) as f64, (m.list_row_height - 4) as f64, &fam.name, m.font_size, markhor_render::Weight::Normal, col, t.colors.c(&t.colors.accent).with_alpha(0.35), &label, &self.f_search);
                self.hits.push(8, ry - 4, pane_text_w(sw, 16), m.list_row_height - 4, &format!("fam:{}", i));
                ry += row_h;
            }
            if visible.is_empty() {
                markhor_render::draw_text_multiline(&ctx, 16.0, list_y as f64, pane_text_w(sw, 32) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), if self.collection == 3 && self.f_search.trim().is_empty() { "No favourites yet. Right-click a family and choose Add to Favourites." } else { "No fonts match. Install a font file below or clear the search." }, 3, false);
            }
            // v0.0.77 family-list scrollbar thumb (shared
            // appkit math, one geometry helper for paint +
            // hit-test), only while shown per
            // scrollbar_visibility.
            if self.scrollbar_shown(&m) {
                if let Some(sb) = list_scrollbar(sw, h, visible.len(), self.scroll, &self.theme.metrics) {
                    markhor_render::fill_rounded(&ctx, sb.track_x as f64, sb.thumb_y as f64,
                        6.0_f64.min(pane_text_w(sw, sb.track_x) as f64),
                        sb.thumb_h as f64, m.radius_xs,
                        t.colors.c(&t.colors.text_secondary).with_alpha(0.7));
                }
            }
            // Preview pane (v0.0.191: pane-bounded
            // empty geometry; FONTS_EMPTY logs it
            // deduped, shown=1 only in the No Fonts
            // Found state).
            let eg = fonts_empty_geom(w, sw, &m);
            let (px, pw) = (eg.px, eg.pw);
            let install_g = install_geom(px, pw,
                markhor_appkit::button_width(&ctx, "Validate", &m),
                markhor_appkit::button_width(&ctx, "Install Font", &m),
                markhor_appkit::button_width(&ctx, "Remove", &m), &m);
            let size_label = format!("Size {:.0}pt", self.preview_size);
            let (size_label_w, _) = markhor_render::text_size(
                &ctx, &m.font_family, m.small_font_size,
                markhor_render::Weight::Normal, &size_label);
            let slider_g = slider_geom(px, pw,
                size_label_w.ceil() as i32, &m);
            {
                let log = format!(
                    "shown={} px={} pw={} cx={} w={} field_x={} field_w={} validate_x={} validate_w={} install_x={} install_w={} remove_x={} remove_w={} label_max={} slider_x={} slider_w={} coll_top={} list_top={}",
                    if self.families.get(self.selected).is_none() { 1 } else { 0 },
                    eg.px, eg.pw, eg.cx, eg.w,
                    install_g.field_x, install_g.field_w,
                    install_g.validate_x, install_g.validate_w,
                    install_g.install_x, install_g.install_w,
                    install_g.remove_x, install_g.remove_w,
                    slider_g.label_max, slider_g.slider_x,
                    slider_g.slider_w,
                    collections_top(&m), list_top(&m));
                if log != self.empty_log {
                    println!("FONTS_EMPTY {}", log);
                    self.empty_log = log;
                }
            }
            if let Some(fam) = self.families.get(self.selected).cloned() {
                // v0.0.172: bounded to the preview pane
                // width — a long family name ellipsises
                // instead of running past the pane edge.
                markhor_appkit::heading_box(&ctx, px, 16, pw, &m, &t, &fam.name);
                let mut info = fam.styles.join(", ");
                if !fam.foundry.is_empty() {
                    info += &format!(" · Foundry: {}", fam.foundry);
                }
                info += if fam.disabled {
                    " · Disabled (not available to apps)"
                } else if fam.user {
                    " · User font"
                } else {
                    " · System font"
                };
                if let Some(note) = duplicate_note(&fam, &user_fonts_dir()) {
                    info += &format!(" · {}", note);
                }
                // One line: a second wrapped line at
                // large text painted over the file
                // path at fixed y=84 (v0.0.191 proof
                // capture); ellipsise inside pw.
                // S13-231: rows stack by their real heights;
                // fixed tops let the 20 pt field sit on the
                // slider and the preview on the install row.
                let d = (m.font_size - 11.0).max(0.0) as i32;
                let info_y = 52 + d;
                let path_y = info_y + 32 + d;
                let field_y = path_y + 24 + d;
                let slider_y = field_y + m.field_height + 12;
                let preview_y = slider_y + 34;
                markhor_render::draw_text_multiline(&ctx, px as f64, info_y as f64, pw as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &info, 1, false);
                if let Some(file) = fam.files.first() {
                    markhor_render::draw_text_box(&ctx, px as f64, path_y as f64, pw as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), file, false);
                }
                // Editable preview text + size slider.
                markhor_appkit::text_field(&ctx, &mut self.hits, px, field_y, pw, &self.f_preview, self.f_preview_c, self.focus == 2, "Preview text", "field:preview", &m, &t);
                markhor_render::draw_text_box(&ctx, px as f64, (slider_y + 4) as f64, slider_g.label_max as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &size_label, false);
                let slider_x = slider_g.slider_x;
                let slider_w = slider_g.slider_w;
                markhor_render::fill_rounded(&ctx, slider_x as f64, slider_y as f64, slider_w as f64, 6.0, m.radius_xs, t.colors.c(&t.colors.border).with_alpha(0.6));
                let frac = ((self.preview_size - 10.0) / 86.0).clamp(0.0, 1.0);
                markhor_render::fill_rounded(&ctx, slider_x as f64, slider_y as f64, slider_w as f64 * frac, 6.0, m.radius_xs, t.colors.c(&t.colors.accent));
                let knob_x = slider_knob_x(&slider_g, frac);
                markhor_render::fill_rounded(&ctx, knob_x - 8.0, (slider_y - 7) as f64, 16.0, 20.0, m.radius_md, t.colors.c(&t.colors.surface));
                markhor_render::stroke_rounded(&ctx, knob_x - 8.0, (slider_y - 7) as f64, 16.0, 20.0, m.radius_md, t.colors.c(&t.colors.border), 1.0);
                self.hits.push_kind(slider_x, slider_y - 10, slider_w, 26, "size-slider", markhor_appkit::HitKind::Slider);
                let preview = if self.f_preview.trim().is_empty() { "The quick brown fox jumps over the lazy dog".to_string() } else { self.f_preview.clone() };
                let _ = ctx.save();
                ctx.rectangle(px as f64, preview_y as f64, pw as f64,
                    ((h - 116) - preview_y).max(0) as f64);
                ctx.clip();
                let preview_h = markhor_render::draw_text_multiline(&ctx, px as f64, preview_y as f64, pw as f64, &fam.name, self.preview_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), &preview, 3, false);
                // Specimen rows start below the ACTUAL wrapped preview
                // height (a mono face wraps the pangram to 3 lines;
                // the old fixed 3.1x-size offset overlapped them).
                let mut py = preview_y as f64 + preview_h + 18.0;
                for size in [12.0, 18.0, 24.0] {
                    // Whole row clear of the install
                    // strip (field at h-104), not just
                    // its top (v0.0.191 proof capture:
                    // a large preview pushed the first
                    // specimen row over the strip).
                    if py + size * 1.45 + 8.0 > h as f64 - 116.0 {
                        break;
                    }
                    markhor_render::draw_text_box(&ctx, px as f64, py, pw as f64, &fam.name, size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), "ABCDEFGHIJKLMNOPQRSTUVWXYZ abcdefghijklmnopqrstuvwxyz 0123456789", false);
                    py += size * 1.45 + 8.0;
                }
                let _ = ctx.restore();
                // Validate / install / remove row.
                markhor_appkit::text_field(&ctx, &mut self.hits, install_g.field_x, h - 104, install_g.field_w, &self.f_install, self.f_install_c, self.focus == 3, "/path/to/font.ttf", "field:install", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, install_g.validate_x, h - 103, install_g.validate_w, "Validate", false, "validate", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, install_g.install_x, h - 103, install_g.install_w, "Install Font", false, "install", &m, &t);
                markhor_appkit::button(&ctx, &mut self.hits, install_g.remove_x, h - 103, install_g.remove_w, "Remove", fam.user, "remove", &m, &t);
                markhor_render::draw_text_box(&ctx, px as f64, (h - 64) as f64, pw as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("{} families · {} shown", self.families.len(), visible.len()), false);
                if !self.status.is_empty() {
                    markhor_render::draw_text_box(&ctx, px as f64, (h - 40) as f64, pw as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.status, false);
                }
            } else {
                markhor_appkit::empty_state_w(&ctx, &mut self.icons, "fonts", "No Fonts Found", "fontconfig reported no families on this machine.", eg.cx as f64, h as f64 / 2.0, eg.w as f64, &m, &t);
            }
            markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        }
    }

    fn act(&mut self, action: &str, click_x: i32) {
        if action == "about" {
            markhor_core::apps::launch(&["markhor-settings".into(), "--about-app".into(), "markhor-fonts".into()]);
            return;
        }
        if action.starts_with("edit:") {
            self.edit_action(action);
            self.draw();
            return;
        }
        if let Some(i) = action.strip_prefix("fam:") {
            self.selected = i.parse().unwrap_or(0);
        } else if let Some(c) = action.strip_prefix("collection:") {
            self.collection = c.parse().unwrap_or(0);
            self.scroll = 0;
            if let Some(first) = self.visible().first() {
                self.selected = *first;
            }
        } else {
            match action {
                "field:search" => self.focus = 1,
                "search:clear" => { self.f_search.clear(); self.f_search_c = 0; self.focus = 1; }
                "field:preview" => self.focus = 2,
                "field:install" => self.focus = 3,
                "size-slider" => {
                    let m = self.theme.metrics.clone();
                    let eg = fonts_empty_geom(self.w,
                        sidebar_w(self.w, &m), &m);
                    // Label natural unknown here; the
                    // 90 px floor offset matches paint
                    // while the label fits (large text
                    // may shift paint a few px; the
                    // click fraction stays bounded).
                    let g = slider_geom(eg.px, eg.pw, 0, &m);
                    let frac = if g.slider_w > 0 {
                        ((click_x - g.slider_x) as f64
                            / g.slider_w as f64).clamp(0.0, 1.0)
                    } else { 0.0 };
                    self.preview_size = (10.0 + frac * 86.0).round();
                    println!("FONTS_PREVIEW_SIZE size={}", self.preview_size);
                }
                "size:+" => self.preview_size = (self.preview_size + 4.0).min(96.0),
                "size:-" => self.preview_size = (self.preview_size - 4.0).max(10.0),
                "validate" => {
                    let src = std::path::PathBuf::from(self.f_install.trim());
                    if self.f_install.trim().is_empty() {
                        self.status = "Enter a font file path to validate".into();
                    } else {
                        match validate_font(&src) {
                            Ok(info) => {
                                println!("FONTS_VALIDATE_OK path={} family={:?} style={:?} format={} kind={}", src.display(), info.family, info.style, info.format, info.kind);
                                self.status = format!("Valid {} font: {} ({})", info.kind, info.family, info.style);
                            }
                            Err(e) => {
                                println!("FONTS_VALIDATE_FAIL {}", e);
                                self.status = format!("Invalid font: {}", e);
                            }
                        }
                    }
                }
                "install" => {
                    let src = std::path::PathBuf::from(self.f_install.trim());
                    if self.f_install.trim().is_empty() {
                        self.status = "Enter a font file path to install".into();
                    } else {
                        match install_font(&src) {
                            Ok((dest, info, replaced)) => {
                                self.status = format!(
                                    "Installed {} → {}{}",
                                    info.family,
                                    dest.to_string_lossy(),
                                    if replaced { " (replaced existing file)" } else { "" }
                                );
                                self.families = load_fonts();
                                self.collection = 1;
                                // Select the family just installed.
                                if let Some(i) = self.families.iter().position(|f| f.user && f.name == info.family) {
                                    self.selected = i;
                                } else if let Some(first) = self.visible().first() {
                                    self.selected = *first;
                                }
                            }
                            Err(e) => self.status = format!("Install failed: {}", e),
                        }
                    }
                }
                "remove" => {
                    if let Some(fam) = self.families.get(self.selected).cloned() {
                        if !fam.user {
                            self.status = format!("{} is a system font and cannot be removed here", fam.name);
                        } else {
                            let n = remove_user_font(&fam);
                            self.status = if n > 0 {
                                format!("Removed {} user font file(s) for {}", n, fam.name)
                            } else {
                                format!("No user font files could be removed for {}", fam.name)
                            };
                            self.families = load_fonts();
                            if self.selected >= self.families.len() {
                                self.selected = self.families.len().saturating_sub(1);
                            }
                        }
                    }
                }
                "toggle-enable" => {
                    if let Some(fam) = self.families.get(self.selected).cloned() {
                        if !fam.user {
                            self.status = format!(
                                "{} is a system font; only user fonts can be disabled here",
                                fam.name
                            );
                        } else {
                            let enable = fam.disabled;
                            let n = set_font_enabled_in(
                                &fam,
                                enable,
                                &user_fonts_dir(),
                                &disabled_fonts_dir(),
                            );
                            if n > 0 {
                                refresh_cache(&user_fonts_dir());
                                self.status = format!(
                                    "{} {} ({} file{})",
                                    fam.name,
                                    if enable { "enabled" } else { "disabled" },
                                    n,
                                    if n == 1 { "" } else { "s" }
                                );
                                self.families = load_fonts();
                                if let Some(i) = self.families.iter().position(|f| f.name == fam.name) {
                                    self.selected = i;
                                }
                            } else {
                                self.status = format!("Could not {} {}", if enable { "enable" } else { "disable" }, fam.name);
                            }
                        }
                    }
                }
                "toggle-favourite" => {
                    if let Some(fam) = self.families.get(self.selected).cloned() {
                        let on = toggle_favourite(&mut self.favourites, &fam.name);
                        save_favourites(&self.favourites);
                        self.status = if on {
                            format!("{} added to Favourites", fam.name)
                        } else {
                            format!("{} removed from Favourites", fam.name)
                        };
                        println!("FONTS_FAVOURITE family={} on={}", fam.name, on);
                        // Leaving the Favourites collection
                        // empty-handed: keep selection sane.
                        if self.collection == 3 {
                            if let Some(first) = self.visible().first() {
                                if !self.visible().contains(&self.selected) {
                                    self.selected = *first;
                                }
                            }
                        }
                    }
                }
                "copy-family" => {
                    if let Some(fam) = self.families.get(self.selected) {
                        self.clip.set_text(&self.conn, &fam.name);
                        println!("FONTS_COPY kind=family value={}", fam.name);
                        self.status = "Family name copied".into();
                    }
                }
                _ => {}
            }
        }
        self.draw();
    }

    fn edit_action(&mut self, action: &str) {
        let (text, cursor) = match self.focus {
            1 => (&mut self.f_search, &mut self.f_search_c),
            2 => (&mut self.f_preview, &mut self.f_preview_c),
            3 => (&mut self.f_install, &mut self.f_install_c),
            _ => {
                if action == "edit:copy" {
                    self.act("copy-family", 0);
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
        if self.focus == 1 {
            self.scroll = 0;
        }
    }

    fn key(&mut self, detail: u8, state: u16) {
        // v0.0.20 Tab traversal across appkit controls.
        if true {
            if let Some(fk) = self.tracker.focus_key(&self.hits, detail, state) {
                match fk {
                    markhor_appkit::FocusKey::Moved(a, kind) => {
                        println!("FOCUS app=fonts action={}", a);
                        if kind == markhor_appkit::HitKind::TextField { self.act(&a, 0); } else { self.focus = 0; self.draw(); }
                    }
                    markhor_appkit::FocusKey::Activate(a) => {
                        println!("CONTROL_ACTIVATE app=fonts action={}", a);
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
                    'f' => { self.focus = 1; self.draw(); }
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
                if self.focus == 3 {
                    self.act("install", 0);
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
                1 => markhor_appkit::edit_line(&mut self.f_search, &mut self.f_search_c, &key),
                2 => markhor_appkit::edit_line(&mut self.f_preview, &mut self.f_preview_c, &key),
                _ => markhor_appkit::edit_line(&mut self.f_install, &mut self.f_install_c, &key),
            };
            if changed {
                if self.focus == 1 {
                    self.scroll = 0;
                    if let Some(first) = self.visible().first() {
                        self.selected = *first;
                    }
                }
                self.draw();
            }
            return;
        }
        use markhor_appkit::Key;
        match key {
            Key::Down | Key::Up => {
                let visible = self.visible();
                if let Some(pos) = visible.iter().position(|i| *i == self.selected) {
                    let next = if key == Key::Down { (pos + 1).min(visible.len().saturating_sub(1)) } else { pos.saturating_sub(1) };
                    self.selected = visible[next];
                    // v0.0.77: follow with the real visible
                    // row count (was a literal 10, so the
                    // selection could walk off the painted
                    // list in a taller window).
                    let rows = list_visible_rows(self.h, &self.theme.metrics);
                    if next as i32 >= self.scroll + rows {
                        self.scroll = next as i32 - rows + 1;
                    }
                    if (next as i32) < self.scroll {
                        self.scroll = next as i32;
                    }
                    self.last_scroll = std::time::Instant::now();
                }
                self.draw();
            }
            Key::Char('+') | Key::Char('=') => self.act("size:+", 0),
            Key::Char('-') => self.act("size:-", 0),
            _ => {}
        }
    }
}

const USAGE: &str = "usage: markhor-fonts [--validate <file> | --install <file> | \
    --remove <family-or-user-file> | --list | --list-user | \
    --search <text> | --info <family>]  (no arguments: GUI)";

/// CLI mode. Returns the process exit code when the arguments are a
/// CLI invocation, or None to launch the GUI (no arguments).
/// Exit codes: 0 success (FONTS_*_OK), 1 failure (FONTS_*_FAIL,
/// nothing installed/removed), 2 usage error.
fn cli(args: &[String]) -> Option<i32> {
    let cmd = args.get(1).map(|a| a.as_str());
    let arg = args.get(2).map(|a| a.as_str());
    let arity_ok = |want: usize| args.len() == want;
    match cmd {
        None => None,
        Some("--help") | Some("-h") if arity_ok(2) => {
            println!("{}", USAGE);
            Some(0)
        }
        Some("--validate") if arity_ok(3) => {
            let path = std::path::PathBuf::from(arg.unwrap());
            match validate_font(&path) {
                Ok(info) => {
                    println!(
                        "FONTS_VALIDATE_OK path={} family={:?} style={:?} format={} kind={}",
                        path.display(), info.family, info.style, info.format, info.kind
                    );
                    Some(0)
                }
                Err(e) => {
                    println!("FONTS_VALIDATE_FAIL {}", e);
                    Some(1)
                }
            }
        }
        Some("--install") if arity_ok(3) => {
            match install_font(&std::path::PathBuf::from(arg.unwrap())) {
                Ok((dest, info, replaced)) => {
                    println!("FONTS_INSTALL_OK path={} replaced={} family={:?}", dest.to_string_lossy(), replaced, info.family);
                    Some(0)
                }
                Err(e) => {
                    println!("FONTS_INSTALL_FAIL {}", e);
                    Some(1)
                }
            }
        }
        Some("--remove") if arity_ok(3) => {
            // By family name or by user-font file; system fonts
            // fail honestly and nothing is touched.
            match remove_font_target(arg.unwrap()) {
                Ok((n, by_family)) => {
                    if by_family {
                        println!("FONTS_REMOVE_OK family={} removed={}", arg.unwrap(), n);
                    } else {
                        println!("FONTS_REMOVE_OK file={} removed={}", arg.unwrap(), n);
                    }
                    Some(0)
                }
                Err(e) => {
                    println!("FONTS_REMOVE_FAIL {}", e);
                    Some(1)
                }
            }
        }
        Some("--list") if arity_ok(2) => {
            let families = load_fonts();
            let user = families.iter().filter(|f| f.user).count();
            for f in &families {
                println!("FONTS_FAMILY user={} styles={} name={}", f.user, f.styles.len(), f.name);
            }
            println!("FONTS_LIST_OK count={} user={}", families.len(), user);
            Some(0)
        }
        Some("--list-user") if arity_ok(2) => {
            let families = load_fonts();
            let user: Vec<_> = families.iter().filter(|f| f.user).collect();
            for f in &user {
                println!("FONTS_USER_FAMILY {}", f.name);
            }
            println!("FONTS_LIST_USER_OK count={}", user.len());
            Some(0)
        }
        Some("--search") if arity_ok(3) => {
            let q = arg.unwrap().to_lowercase();
            let families = load_fonts();
            let hits: Vec<_> = families.iter().filter(|f| f.name.to_lowercase().contains(&q)).collect();
            for f in &hits {
                println!("FONTS_SEARCH_HIT {}", f.name);
            }
            println!("FONTS_SEARCH_OK hits={}", hits.len());
            Some(0)
        }
        Some("--info") if arity_ok(3) => {
            let families = load_fonts();
            match families.iter().find(|f| f.name == arg.unwrap()) {
                Some(f) => {
                    println!("FONTS_INFO family={} styles={} foundry={} user={} files={}", f.name, f.styles.join(","), f.foundry, f.user, f.files.join(","));
                    Some(0)
                }
                None => {
                    println!("FONTS_INFO_FAIL no such family: {}", arg.unwrap());
                    Some(1)
                }
            }
        }
        Some(other) => {
            println!("FONTS_USAGE_FAIL unknown or malformed argument: {}", other);
            println!("{}", USAGE);
            Some(2)
        }
    }
}


/// 2026-12-20 audit S13-231: at 520x380 (and 640x420) with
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
    markhor_appkit::scaled_window_min(f, (680, 1140), (520, 650))
}

fn window_size() -> markhor_appkit::WindowSize {
    let (mw, mh) = window_min();
    markhor_appkit::WindowSize::new(mw, mh)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if let Some(code) = cli(&args) {
        std::process::exit(code);
    }
    let (conn, win, w, h) = markhor_appkit::open_window_sized("markhor-fonts", "Fonts", "MARKHOR_FONTS_GEOMETRY", (140, 80, 880, 600), window_size());
    let theme = LiveTheme::new();
    // First paint before fc-list (perf 2026-12-23: fc-list
    // measured ~120 ms; the window + chrome appear at once
    // and the family list lands a beat later, before READY).
    let families: Vec<Family> = Vec::new();
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let mut app = Fonts {
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        conn,
        win,
        w,
        h,
        theme,
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        families,
        selected: 0,
        scroll: 0,
        sb_drag: None,
        last_scroll: std::time::Instant::now(),
        collection: 0,
        favourites: load_favourites(),
        f_search: String::new(),
        f_search_c: 0,
        f_preview: "The quick brown fox jumps over the lazy dog".to_string(),
        f_preview_c: 43,
        f_install: String::new(),
        f_install_c: 0,
        focus: 0,
        edit_anchor: None,
        preview_size: 36.0,
        status: String::new(),
        menu,
        clip,
        scene: markhor_render::scene::Scene::new(),
        hits_painted: false,
        empty_log: String::new(),
    };
    app.draw();
    app.families = load_fonts();
    let count = app.families.len();
    app.draw();
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![
            ("Validate Font File".into(), "validate".into()),
            ("Install Font".into(), "install".into()),
            ("Remove User Font".into(), "remove".into()),
            ("Enable/Disable Font".into(), "toggle-enable".into()),
        ]),
        ("Edit".into(), vec![
            ("Cut".into(), "edit:cut".into()),
            ("Copy".into(), "edit:copy".into()),
            ("Paste".into(), "edit:paste".into()),
            ("-".into(), "-".into()),
            ("Select All".into(), "edit:select-all".into()),
        ]),
        ("View".into(), vec![
            ("All Fonts".into(), "collection:0".into()),
            ("User Fonts".into(), "collection:1".into()),
            ("System Fonts".into(), "collection:2".into()),
            ("Disabled Fonts".into(), "collection:4".into()),
            ("-".into(), "-".into()),
            ("Bigger Preview".into(), "size:+".into()),
            ("Smaller Preview".into(), "size:-".into()),
            ("Search Fonts".into(), "field:search".into()),
        ]),
        ("Help".into(), vec![("About Font Book".into(), "about".into())]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("FONTS_READY families={}", count);
    markhor_core::log("markhor-fonts", "FONTS_READY");
    loop {
        if app.theme.poll() {
            { let (mw, mh) = window_min();
              markhor_appkit::set_size_hints(&app.conn, app.win, window_size());
              if app.w < mw || app.h < mh { let _ = app.conn.configure_window(app.win, &x11rb::protocol::xproto::ConfigureWindowAux::new().width(app.w.max(mw) as u32).height(app.h.max(mh) as u32)); } }
            app.icons.set_theme(&app.theme.theme.icon_theme.clone());
            app.draw();
        }
        let Some(event) = markhor_appkit::poll_event(&app.conn) else { continue };
        app.clip.handle_event(&app.conn, &event);
        if app.menu.is_open() {
            match app.menu.handle_event(&app.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    match a.as_str() {
                        "ctx:toggle-favourite" => app.act("toggle-favourite", 0),
                        "ctx:copy-family" => app.act("copy-family", 0),
                        "ctx:copy-file" => {
                            if let Some(file) = app.families.get(app.selected).and_then(|f| f.files.first().cloned()) {
                                app.clip.set_text(&app.conn, &file);
                                println!("FONTS_COPY kind=file value={}", file);
                                app.status = "Font file path copied".into();
                            }
                            app.draw();
                        }
                        "ctx:remove" => app.act("remove", 0),
                        "ctx:toggle-enable" => app.act("toggle-enable", 0),
                        "ctx:validate" => {
                            if let Some(file) = app.families.get(app.selected).and_then(|f| f.files.first().cloned()) {
                                match validate_font(std::path::Path::new(&file)) {
                                    Ok(info) => {
                                        println!("FONTS_VALIDATE_OK path={} family={:?}", file, info.family);
                                        app.status = format!("Valid {} font: {} ({})", info.kind, info.family, info.style);
                                    }
                                    Err(e) => {
                                        println!("FONTS_VALIDATE_FAIL {}", e);
                                        app.status = format!("Invalid font: {}", e);
                                    }
                                }
                            }
                            app.draw();
                        }
                        "ctx:reveal" => {
                            if let Some(dir) = app.families.get(app.selected).and_then(|f| f.files.first()).and_then(|f| std::path::PathBuf::from(f).parent().map(|d| d.to_path_buf())) {
                                app.status = if markhor_core::apps::launch(&["markhor-files".into(), dir.to_string_lossy().to_string()]) {
                                    format!("Opened {} in Files", dir.display())
                                } else {
                                    "Could not open Files".into()
                                };
                            }
                            app.draw();
                        }
                        _ => app.draw(),
                    }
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
                // v0.0.77: family-list thumb drag, live 1:1.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_scroll = std::time::Instant::now();
                    if next != app.scroll {
                        app.scroll = next;
                        println!("FONTS_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
            }
            Event::ButtonRelease(e) => {
                // v0.0.77: release ends the drag wherever
                // the pointer is.
                if e.detail == 1 {
                    if let Some((_, _, _, _, max_off)) = app.sb_drag.take() {
                        app.last_scroll = std::time::Instant::now();
                        println!("FONTS_SB_DRAG_END offset={} max={}", app.scroll, max_off);
                        app.draw();
                    }
                }
            }
            Event::ButtonPress(e) => {
                app.tracker.focused = None;
                if e.detail == 4 || e.detail == 5 {
                    // v0.0.77: wheel over the sidebar only
                    // (was anywhere in the window, preview
                    // included), clamped at both ends (was
                    // clamped only at the top).
                    if (e.event_x as i32) < sidebar_w(app.w, &app.theme.metrics) {
                        let d = markhor_appkit::wheel_delta(e.detail, 3.0, app.theme.metrics.scroll_factor());
                        let max_off = (app.visible().len() as i32
                            - list_visible_rows(app.h, &app.theme.metrics)).max(0);
                        app.scroll = (app.scroll + d).clamp(0, max_off);
                        app.last_scroll = std::time::Instant::now();
                        println!("FONTS_SCROLL offset={} max={}", app.scroll, max_off);
                        app.draw();
                    }
                } else if e.detail == 3 {
                    if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                        if let Some(i) = action.strip_prefix("fam:") {
                            if let Ok(i) = i.parse::<usize>() {
                                app.selected = i;
                                app.draw();
                                let user = app.families.get(i).map(|f| f.user).unwrap_or(false);
                                let is_fav = app.families.get(i).map(|f| app.favourites.contains(&f.name)).unwrap_or(false);
                                let mut items = vec![
                                    markhor_appkit::MenuItem::new(if is_fav { "Remove from Favourites" } else { "Add to Favourites" }, "ctx:toggle-favourite"),
                                    markhor_appkit::MenuItem::new("Copy Family Name", "ctx:copy-family"),
                                    markhor_appkit::MenuItem::new("Copy File Path", "ctx:copy-file"),
                                    markhor_appkit::MenuItem::new("Show in Files", "ctx:reveal"),
                                    markhor_appkit::MenuItem::new("Validate Font File", "ctx:validate"),
                                ];
                                if user {
                                    let disabled = app.families.get(i).map(|f| f.disabled).unwrap_or(false);
                                    items.push(markhor_appkit::MenuItem::separator());
                                    items.push(markhor_appkit::MenuItem::new(
                                        if disabled { "Enable Font" } else { "Disable Font" },
                                        "ctx:toggle-enable",
                                    ));
                                    items.push(markhor_appkit::MenuItem::new("Remove User Font", "ctx:remove"));
                                }
                                app.menu.open(&app.conn, e.root_x as i32, e.root_y as i32, items);
                                println!("FONTS_MENU idx={}", i);
                            }
                        }
                    }
                } else if e.detail == 1
                    && app.scrollbar_press(e.event_x as i32, e.event_y as i32) {
                    // v0.0.77: scrollbar gutter before row hits.
                } else if e.detail == 1 {
                    let x = e.event_x as i32;
                    if let Some(action) = app.hits.at(x, e.event_y as i32) {
                        app.act(&action, x);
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
    fn user_font_path_rejects_traversal() {
        let base = std::env::temp_dir().join(format!("markhor-fonts-trav-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let fonts = base.join("fonts");
        std::fs::create_dir_all(&fonts).unwrap();
        std::fs::write(fonts.join("a.ttf"), b"x").unwrap();
        std::fs::write(base.join("secret.txt"), b"x").unwrap();
        assert!(is_user_font_path(&fonts.join("a.ttf"), &fonts));
        assert!(!is_user_font_path(&fonts.join("../secret.txt"), &fonts));
        assert!(!is_user_font_path(&base.join("secret.txt"), &fonts));
        assert!(!is_user_font_path(&fonts, &fonts));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn magic_recognises_real_containers() {
        assert_eq!(font_magic(&[0x00, 0x01, 0x00, 0x00]), Some("TrueType"));
        assert_eq!(font_magic(b"true"), Some("TrueType"));
        assert_eq!(font_magic(b"OTTO"), Some("OpenType/CFF"));
        assert_eq!(font_magic(b"ttcf"), Some("TrueType Collection"));
        assert_eq!(font_magic(b"wOFF"), Some("WOFF"));
        assert_eq!(font_magic(b"wOF2"), Some("WOFF2"));
    }

    #[test]
    fn magic_rejects_text_and_short_input() {
        assert_eq!(font_magic(b"hell"), None);
        assert_eq!(font_magic(b"<!DO"), None);
        assert_eq!(font_magic(&[0x00, 0x01]), None);
        assert_eq!(font_magic(&[]), None);
    }

    fn temp_file(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("markhor-fonts-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn validate_rejects_text_renamed_ttf() {
        let p = temp_file("fake.ttf", b"hello, definitely not a font");
        let err = validate_font(&p).unwrap_err();
        assert!(err.contains("not a font file"), "{}", err);
    }

    #[test]
    fn validate_rejects_truncated_and_missing() {
        let p = temp_file("tiny.ttf", &[0x00, 0x01]);
        assert!(validate_font(&p).unwrap_err().contains("truncated"));
        // Valid magic but no font tables behind it: fc-query must
        // reject it (or be unavailable, which is also an error).
        let mut bytes = vec![0x00, 0x01, 0x00, 0x00];
        bytes.resize(512, 0);
        let p = temp_file("hollow.ttf", &bytes);
        assert!(validate_font(&p).is_err());
        assert!(validate_font(std::path::Path::new("/nonexistent/no.ttf")).is_err());
    }

    #[test]
    fn validate_accepts_real_font_regardless_of_extension() {
        // Copy a real system font to a .txt name: content, not the
        // extension, decides. Skipped where fontconfig has no fonts
        // or fc-query is unavailable.
        let Some(src) = load_fonts().iter().flat_map(|f| f.files.iter()).find(|f| f.ends_with(".ttf")).cloned() else {
            return;
        };
        let bytes = std::fs::read(&src).unwrap();
        let p = temp_file("real-font.txt", &bytes);
        match validate_font(&p) {
            Ok(info) => assert!(!info.family.is_empty()),
            Err(e) if e.contains("fc-query unavailable") => {}
            Err(e) => panic!("real font rejected: {}", e),
        }
    }

    #[test]
    fn list_scrollbar_geometry_and_drag_math() {
        // 940x600 window, sidebar 250 (token), rows from
        // y=238 (five collections incl. Disabled) at 30 px
        // pitch: 11 visible, 29 families -> max offset 18
        // rows, track 234..584, thumb h=132, page = 11 rows.
        assert_eq!(list_visible_rows(600, &markhor_theme::Metrics::default()), 11);
        assert!(list_scrollbar(250, 600, 11, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(list_scrollbar(250, 600, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = list_scrollbar(250, 600, 29, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (240, 234, 350));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (234, 132, 18, 11));
        // Grab at thumb centre (grab=78): no jump, half
        // travel (+111) lands near half the offset, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(282, 78, 204, 380, 157, 17), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(393, 78, 204, 380, 157, 17), 8);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 78, 204, 380, 157, 17), 17);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 78, 204, 380, 157, 17), 0);
        let end = list_scrollbar(250, 600, 29, 18, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 234 + 350);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(end.thumb_y + 78, 78, 204, 380, end.thumb_h, 17), 17);
        // Track click pages one viewport of rows, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(580, 204, 380, 0, 17, 12, false), 12);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(214, 204, 380, 17, 17, 12, false), 5);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(394, 204, 380, 0, 17, 12, true), 8);
    }

    #[test]
    fn collections_top_heading_reserve() {
        // Default: reserve 14+ceil(11x1.35)+8+4
        // = 41, so the token floor keeps the old
        // geometry exact (top 42, pill top 38,
        // list top 238 with five collections,
        // 11 rows at h=600).
        let m = markhor_theme::Metrics::default();
        assert_eq!(collections_top(&m), 42);
        assert_eq!(list_top(&m), 238);
        assert_eq!(list_visible_rows(600, &m), 11);
        // font_size 17: reserve 14+ceil(17x1.35)
        // +8+4 = 49; pill top 45 clears the
        // heading line box (14..37) by spacing_sm.
        let mut big = m.clone();
        big.font_size = 17.0;
        assert_eq!(collections_top(&big), 49);
        assert_eq!(collections_top(&big)
            - COLLECTION_PILL_OFFSET, 45);
        assert_eq!(list_top(&big), 245);
        assert_eq!(list_visible_rows(600, &big), 11);
        // A larger token is honoured; a smaller
        // one cannot reintroduce the overlap.
        let mut custom = m.clone();
        custom.fonts_collections_top = 60;
        assert_eq!(collections_top(&custom), 60);
        custom.fonts_collections_top = 10;
        assert_eq!(collections_top(&custom), 41);
        // Degenerate font metrics fall back to
        // the token floor, never negative.
        let mut degen = m.clone();
        degen.font_size = 0.0;
        degen.line_height_factor = 0.0;
        degen.spacing_sm = -5;
        assert_eq!(collections_top(&degen), 42);
    }

    #[test]
    fn fonts_empty_and_neighbour_geometry() {
        let m = markhor_theme::Metrics::default();
        // Default 940 wide, sidebar 250: pane
        // 278..916, cx 597, 600 box exact (centre
        // moved 12 px left, width exact).
        let g = fonts_empty_geom(940, 250, &m);
        assert_eq!((g.px, g.pw, g.cx, g.w), (278, 638, 597, 600));
        assert_eq!((g.cx - g.w / 2, g.cx + g.w / 2), (297, 897));
        // Narrow 700: pane-bounded 398 box.
        let g = fonts_empty_geom(700, 250, &m);
        assert_eq!((g.px, g.pw, g.cx, g.w), (278, 398, 477, 398));
        assert_eq!((g.cx - g.w / 2, g.cx + g.w / 2), (278, 676));
        // Install row exact at 940 and narrow 700
        // (naturals below the 84/104/108 floors).
        let ig = install_geom(278, 638, 70, 90, 60, &m);
        assert_eq!((ig.field_x, ig.field_w), (278, 318));
        assert_eq!((ig.validate_x, ig.validate_w), (604, 84));
        assert_eq!((ig.install_x, ig.install_w), (696, 104));
        assert_eq!((ig.remove_x, ig.remove_w), (808, 108));
        // v0.0.208: at pw=398 the field natural
        // is the 96 floor (was pw-320=78), so the
        // bounded row gives it 91 and the buttons
        // shrink slightly; the row still ends at
        // the pane edge.
        let ig = install_geom(278, 398, 70, 90, 60, &m);
        assert_eq!((ig.field_w, ig.validate_x), (91, 377));
        assert_eq!(ig.remove_x + ig.remove_w, 676);
        // Large labels grow, row stays in pane.
        let ig = install_geom(278, 398, 110, 140, 120, &m);
        assert!(ig.field_x >= 278
            && ig.remove_x + ig.remove_w <= 676);
        assert!(ig.field_w >= 0 && ig.validate_w > 0);
        // Degenerate install row bounded.
        let ig = install_geom(278, 100, 110, 140, 120, &m);
        assert!(ig.field_x >= 278
            && ig.remove_x + ig.remove_w <= 378);
        let ig = install_geom(278, -50, 110, 140, 120, &m);
        assert_eq!((ig.field_w, ig.validate_w,
                    ig.install_w, ig.remove_w), (0, 0, 0, 0));
        // Slider exact while the label fits the
        // 90 px floor; measured label pushes it;
        // degenerate pane bounded; knob inside.
        let sg = slider_geom(278, 638, 55, &m);
        assert_eq!((sg.slider_x, sg.slider_w), (368, 548));
        assert_eq!(sg.label_max, 90 - m.spacing_sm);
        let sg = slider_geom(278, 398, 100, &m);
        assert_eq!(sg.slider_x, 278 + 100 + m.spacing_sm);
        assert_eq!(sg.slider_x + sg.slider_w, 676);
        let sg = slider_geom(278, 40, 100, &m);
        assert_eq!((sg.slider_x, sg.slider_w), (318, 0));
        let sg = slider_geom(278, 638, 55, &m);
        assert_eq!(slider_knob_x(&sg, 0.0), 376.0);
        assert_eq!(slider_knob_x(&sg, 1.0), 908.0);
        // Invariant sweep: empty box inside pane,
        // install/slider inside pane.
        for w in (200..=1200).step_by(37) {
            let g = fonts_empty_geom(w, sidebar_w(w, &m), &m);
            assert!(g.w <= g.pw && g.cx - g.w / 2 >= g.px
                && g.cx + g.w / 2 <= g.px + g.pw, "w={w}");
            let ig = install_geom(g.px, g.pw, 110, 140, 120, &m);
            assert!(ig.field_x >= g.px
                && ig.remove_x + ig.remove_w <= g.px + g.pw,
                "w={w}");
            let sg = slider_geom(g.px, g.pw, 100, &m);
            assert!(sg.slider_x >= g.px
                && sg.slider_x + sg.slider_w <= g.px + g.pw,
                "w={w}");
            assert!(sg.label_max >= 0, "w={w}");
        }
        assert_eq!(sidebar_w(940, &m), 250);
        assert_eq!(sidebar_w(100, &m), 100);
        assert_eq!(pane_text_w(250, 28), 222);
        assert_eq!(pane_text_w(10, 28), 0);
    }

    #[test]
    fn fonts_narrow_sidebar_reserve_and_field_floor() {
        let m = markhor_theme::Metrics::default();
        // Wide exact: sidebar 250 at 920 and at
        // the 610 reserve threshold; 1:1 shrink
        // below it to the 120 minimum at 480.
        assert_eq!(sidebar_w(920, &m), 250);
        assert_eq!(sidebar_w(610, &m), 250);
        assert_eq!(sidebar_w(609, &m), 249);
        assert_eq!(sidebar_w(480, &m), 120);
        assert_eq!(sidebar_w(100, &m), 100);
        // Narrow 480 pane: px=148, pw=308 (was
        // px=278, pw=178 with field_w=0).
        let g = fonts_empty_geom(480, sidebar_w(480, &m), &m);
        assert_eq!((g.px, g.pw, g.cx, g.w), (148, 308, 302, 308));
        // Install row at narrow: the field is a
        // real, clickable 69 px (was 0) and the
        // row ends exactly at the pane edge.
        let ig = install_geom(g.px, g.pw, 70, 90, 60, &m);
        assert_eq!((ig.field_x, ig.field_w), (148, 69));
        assert_eq!((ig.validate_x, ig.validate_w), (225, 60));
        assert_eq!((ig.install_x, ig.install_w), (293, 76));
        assert_eq!((ig.remove_x, ig.remove_w), (377, 79));
        assert_eq!(ig.remove_x + ig.remove_w, 456);
        // Wide 920 install row exact (field
        // pw-320=298, buttons at their floors).
        let g = fonts_empty_geom(920, sidebar_w(920, &m), &m);
        assert_eq!((g.px, g.pw), (278, 618));
        let ig = install_geom(g.px, g.pw, 70, 90, 60, &m);
        assert_eq!((ig.field_w, ig.validate_w,
                    ig.install_w, ig.remove_w),
                   (298, 84, 104, 108));
        // Custom tokens are honoured: a smaller
        // reserve keeps the full sidebar at 480,
        // a zero field floor restores pw-320.
        let mut m2 = m.clone();
        m2.fonts_preview_min_width = 0;
        assert_eq!(sidebar_w(480, &m2), 250);
        m2.fonts_install_field_min_width = 0;
        let ig = install_geom(278, 178, 70, 90, 60, &m2);
        assert_eq!(ig.field_w, 0);
    }

    #[test]
    fn remove_guard_only_allows_user_dir() {
        let user = std::path::Path::new("/home/u/.local/share/fonts");
        assert!(is_user_font_path(std::path::Path::new("/home/u/.local/share/fonts/A.ttf"), user));
        assert!(is_user_font_path(std::path::Path::new("/home/u/.local/share/fonts/sub/A.ttf"), user));
        assert!(!is_user_font_path(std::path::Path::new("/usr/share/fonts/A.ttf"), user));
        // Prefix lookalike must not pass (component-wise check).
        assert!(!is_user_font_path(std::path::Path::new("/home/u/.local/share/fonts-evil/A.ttf"), user));
        let files = vec![
            "/usr/share/fonts/Sys.ttf".to_string(),
            "/home/u/.local/share/fonts/Mine.ttf".to_string(),
        ];
        assert_eq!(user_files_of(&files, user), vec![&files[1]]);
        assert!(user_files_of(&files[..1], user).is_empty());
    }

    #[test]
    fn favourite_toggle() {
        let mut favs: Vec<String> = Vec::new();
        assert!(toggle_favourite(&mut favs, "Inter"));
        assert!(toggle_favourite(&mut favs, "DejaVu Sans"));
        assert_eq!(favs, vec!["Inter".to_string(), "DejaVu Sans".to_string()]);
        assert!(!toggle_favourite(&mut favs, "Inter"));
        assert_eq!(favs, vec!["DejaVu Sans".to_string()]);
    }

    #[test]
    fn enable_disable_moves_user_files_only() {
        let base = std::env::temp_dir().join(format!("markhor-fonts-enable-{}", std::process::id()));
        let user = base.join("fonts");
        let dis = base.join("fonts-disabled");
        std::fs::create_dir_all(&user).unwrap();
        std::fs::create_dir_all(&dis).unwrap();
        std::fs::write(user.join("Demo.ttf"), b"x").unwrap();
        let fam = Family {
            name: "Demo".into(),
            styles: vec!["Regular".into()],
            files: vec![
                user.join("Demo.ttf").to_string_lossy().to_string(),
                "/usr/share/fonts/Demo.ttf".into(),
            ],
            foundry: String::new(),
            user: true,
            disabled: false,
        };
        // Disable: user file moves, system file untouched.
        assert_eq!(set_font_enabled_in(&fam, false, &user, &dis), 1);
        assert!(dis.join("Demo.ttf").is_file());
        assert!(!user.join("Demo.ttf").exists());
        // Duplicate note: user + system copies.
        assert!(duplicate_note(&fam, &user).unwrap().contains("Duplicate"));
        // Enable: moves back.
        let fam2 = Family {
            files: vec![dis.join("Demo.ttf").to_string_lossy().to_string()],
            disabled: true,
            ..fam
        };
        assert_eq!(set_font_enabled_in(&fam2, true, &user, &dis), 1);
        assert!(user.join("Demo.ttf").is_file());
        let _ = std::fs::remove_dir_all(&base);
    }
}
