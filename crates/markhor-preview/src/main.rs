// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-preview — Preview for Markhor (v0.0.8 ecosystem): the image
//! and PDF viewer Files opens by default.
//!
//! Images decode through the shared cache (PNG in-process, other
//! formats via ImageMagick). PDFs render page-by-page with
//! pdftoppm into the cache; without pdftoppm the app shows the
//! honest unsupported state. Zoom: fit / actual / + / − with drag
//! panning when zoomed; ←/→ step through sibling images (or PDF
//! pages).
//! Phase 5: Quick Peek mode (`--quick-peek <path>`: centred
//! overlay-sized window, Space/Esc closes, arrows step
//! siblings) for images, PDF, text, folders, audio (inline
//! transport) and video (hands to Player, stated); Preview
//! itself opens text/folder/media/other files with an honest
//! summary pane; markup gains sticky notes; PDF render,
//! unlock, search and export run on worker threads with a
//! loading state instead of blocking the UI (§5.3).

use std::path::PathBuf;
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

use markhor_appkit::{empty_state_w, HitKind, HoverTracker, Hits};

mod pdf_rotate;
use markhor_theme::{LiveTheme, Metrics, Theme};

const IMG_EXTS: &[&str] = &["png", "jpg", "jpeg", "gif", "bmp", "webp"];

fn is_image(p: &PathBuf) -> bool {
    p.extension().map(|e| IMG_EXTS.contains(&e.to_string_lossy().to_lowercase().as_str())).unwrap_or(false)
}

fn is_pdf(p: &PathBuf) -> bool {
    p.extension().map(|e| e.to_string_lossy().to_lowercase() == "pdf").unwrap_or(false)
}

const TEXT_EXTS: &[&str] = &["txt", "md", "log", "rs", "py", "js", "ts", "json",
    "toml", "yaml", "yml", "ini", "cfg", "sh", "c", "h", "cpp", "html", "css", "csv"];
const AUDIO_EXTS: &[&str] = &["mp3", "ogg", "flac", "wav", "m4a", "opus", "aac"];
const VIDEO_EXTS: &[&str] = &["mp4", "mkv", "webm", "mov", "avi", "m4v"];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum DocKind { Image, Pdf, Text, Folder, Audio, Video, Other }

fn doc_kind(path: &PathBuf) -> DocKind {
    if path.is_dir() { return DocKind::Folder; }
    if is_pdf(path) { return DocKind::Pdf; }
    if is_image(path) { return DocKind::Image; }
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if TEXT_EXTS.contains(&ext.as_str()) { DocKind::Text }
    else if AUDIO_EXTS.contains(&ext.as_str()) { DocKind::Audio }
    else if VIDEO_EXTS.contains(&ext.as_str()) { DocKind::Video }
    else { DocKind::Other }
}

fn kind_name(k: DocKind) -> &'static str {
    match k {
        DocKind::Image => "image", DocKind::Pdf => "pdf",
        DocKind::Text => "text", DocKind::Folder => "folder",
        DocKind::Audio => "audio", DocKind::Video => "video",
        DocKind::Other => "file",
    }
}

/// Text peek content: capped read, lossy UTF-8, lines.
fn read_text_peek(path: &PathBuf) -> Vec<String> {
    use std::io::Read as _;
    let mut buf = Vec::new();
    if let Ok(f) = std::fs::File::open(path) {
        let _ = f.take(256 * 1024).read_to_end(&mut buf);
    }
    String::from_utf8_lossy(&buf).lines().map(|l| l.to_string()).collect()
}

/// Folder summary lines (pure apart from the listing):
/// counts, total size of direct files, entry names.
fn folder_summary(path: &PathBuf) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let (mut files, mut dirs, mut bytes) = (0usize, 0usize, 0u64);
    if let Ok(rd) = std::fs::read_dir(path) {
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                dirs += 1;
                names.push(format!("{}/", name));
            } else {
                files += 1;
                bytes += e.metadata().map(|m| m.len()).unwrap_or(0);
                names.push(name);
            }
        }
    }
    names.sort_by(|a, b| natural_cmp(a, b));
    let mut out = vec![
        format!("{}, {}, {} in this folder",
            markhor_core::count_noun(files, "file", "files"), markhor_core::count_noun(dirs, "folder", "folders"), markhor_core::names::fmt_storage_bytes(bytes)),
        String::new(),
    ];
    out.extend(names.into_iter().take(300));
    out
}

/// Other-file summary: real metadata only.
fn file_summary(path: &PathBuf) -> Vec<String> {
    let meta = std::fs::metadata(path).ok();
    let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    vec![
        format!("Size: {}", markhor_core::names::fmt_storage_bytes(size)),
        format!("Type: {}", path.extension()
            .map(|e| e.to_string_lossy().to_uppercase())
            .unwrap_or_else(|| "unknown".into())),
        format!("Path: {}", path.to_string_lossy()),
        String::new(),
        "Preview cannot display this format. Open it in Files to choose an app.".into(),
    ]
}

/// Case-insensitive text search: 1-based line numbers.
fn text_search(lines: &[String], query: &str) -> Vec<usize> {
    let q = query.to_lowercase();
    if q.is_empty() { return Vec::new(); }
    lines.iter().enumerate()
        .filter(|(_, l)| l.to_lowercase().contains(&q))
        .map(|(i, _)| i + 1).collect()
}

/// R137: natural order for sibling stepping (img2
/// before img10, as in Minder R135 / Finder).
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering::*;
    let (a, b) = (a.as_bytes(), b.as_bytes());
    let (mut i, mut j) = (0usize, 0usize);
    while i < a.len() && j < b.len() {
        if a[i].is_ascii_digit() && b[j].is_ascii_digit() {
            let (si, sj) = (i, j);
            while i < a.len() && a[i].is_ascii_digit() { i += 1; }
            while j < b.len() && b[j].is_ascii_digit() { j += 1; }
            let na = std::str::from_utf8(&a[si..i]).unwrap_or("").trim_start_matches('0');
            let nb = std::str::from_utf8(&b[sj..j]).unwrap_or("").trim_start_matches('0');
            match na.len().cmp(&nb.len()).then_with(|| na.cmp(nb)) {
                Equal => continue,
                ord => return ord,
            }
        }
        match a[i].to_ascii_lowercase().cmp(&b[j].to_ascii_lowercase()) {
            Equal => { i += 1; j += 1; }
            ord => return ord,
        }
    }
    (a.len() - i).cmp(&(b.len() - j))
}

fn siblings(path: &PathBuf) -> Vec<PathBuf> {
    let Some(dir) = path.parent() else { return vec![path.clone()] };
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            if is_image(&p) {
                out.push(p);
            }
        }
    }
    out.sort_by(|a, b| natural_cmp(
        &a.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
        &b.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
    if out.is_empty() {
        out.push(path.clone());
    }
    out
}

/// Render a PDF's pages to cached PNGs with pdftoppm; returns the
/// page images (empty when pdftoppm is unavailable or fails).
fn pdf_pages(path: &PathBuf) -> Vec<PathBuf> {
    pdf_pages_pw(path, None)
}

/// As pdf_pages, with an unlock password held in RAM only
/// (2026-12-20 audit S13-185: encrypted PDFs showed the
/// same empty state as corrupt ones, with no way in). The
/// password itself never touches disk; the render-cache
/// key carries only a hash of it so locked/unlocked
/// renders can never be confused.
fn pdf_pages_pw(path: &PathBuf, password: Option<&str>) -> Vec<PathBuf> {
    let mut h: u64 = 1469598103934665603;
    // Key on path + size + mtime: after a saved page rotation
    // (v0.0.34) the file changes under the same path and the
    // cached renders must not be reused.
    let stamp = std::fs::metadata(path)
        .map(|md| {
            let mt = md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            format!("{}:{}", md.len(), mt.map(|d| d.as_nanos()).unwrap_or(0))
        })
        .unwrap_or_default();
    let pw_tag = password.map(|pw| {
        let mut x: u64 = 1469598103934665603;
        for b in pw.bytes() { x ^= b as u64; x = x.wrapping_mul(1099511628211); }
        format!("pw{:x}", x)
    }).unwrap_or_default();
    for b in format!("{}|{}|{}", path.to_string_lossy(), stamp, pw_tag).bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(1099511628211);
    }
    let dir = markhor_core::home_dir().join(".cache/markhor/pdf");
    let _ = std::fs::create_dir_all(&dir);
    let prefix = dir.join(format!("{:x}", h));
    // v0.0.125: pdftoppm zero-pads the page suffix to
    // the page-count width ("-01.png" for 10+ pages,
    // "-001.png" for 100+), so probing only "-1.png"
    // found zero pages for every 10+-page PDF.
    let first = page_render_path(&dir, h, 1);
    if first.is_none() {
        let mut cmd = std::process::Command::new("pdftoppm");
        cmd.arg("-png").arg("-r").arg("110");
        if let Some(pw) = password {
            cmd.arg("-upw").arg(pw);
        }
        let _ = cmd.arg("--").arg(path).arg(&prefix).status();
        // R40: PDF render cache bounded (128 MiB). Prune
        // after rendering; the just-rendered pages are
        // newest, so eviction takes older documents.
        markhor_core::prune_cache_dir_throttled(
            &dir, 128 * 1024 * 1024, 8);
    }
    let mut out = Vec::new();
    for n in 1..=200 {
        match page_render_path(&dir, h, n) {
            Some(p) => out.push(p),
            None => break,
        }
    }
    out
}

/// v0.0.125: the cached render for page `n`, probing
/// pdftoppm's zero-padded suffixes as well as the
/// plain one (see pdf_pages).
fn page_render_path(dir: &std::path::Path, h: u64, n: usize) -> Option<PathBuf> {
    for cand in [
        format!("{:x}-{}.png", h, n),
        format!("{:x}-{:02}.png", h, n),
        format!("{:x}-{:03}.png", h, n),
    ] {
        let p = dir.join(cand);
        // A zero-byte render (killed mid-render) must not
        // pin the cache to a blank page forever.
        if p.metadata().map(|m| m.len() > 0).unwrap_or(false) {
            return Some(p);
        }
    }
    None
}

/// Why a PDF produced no pages (2026-12-20 audit
/// S13-185: corrupt AND encrypted files both claimed
/// "pdftoppm is not available" while it was installed
/// and rendering valid PDFs). "missing-tool" only when
/// pdftoppm really cannot be spawned; "encrypted" when
/// poppler says so; otherwise the file is damaged or
/// not a PDF at all.
fn pdf_problem(path: &PathBuf) -> &'static str {
    if std::process::Command::new("pdftoppm").arg("-v")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null()).status().is_err() {
        return "missing-tool";
    }
    let out = std::process::Command::new("pdfinfo").arg("--").arg(path).output();
    if let Ok(o) = out {
        let text = format!("{}{}", String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)).to_lowercase();
        if text.contains("incorrect password") || text.contains("encrypted:     yes")
            || text.contains("encrypted: yes") || text.contains("password") {
            return "encrypted";
        }
    }
    // pdfinfo missing or terse: the trailer of an encrypted
    // PDF names /Encrypt; a truncated/garbage file does not.
    if let Ok(bytes) = std::fs::read(path) {
        let tail = &bytes[bytes.len().saturating_sub(65536)..];
        if tail.windows(8).any(|w| w == b"/Encrypt") {
            return "encrypted";
        }
    }
    "corrupt"
}


fn pdf_text_pages_pw(path: &PathBuf, password: Option<&str>) -> Vec<String> {
    let mut cmd = std::process::Command::new("pdftotext");
    cmd.arg("-layout");
    if let Some(pw) = password { cmd.arg("-upw").arg(pw); }
    let out = cmd.arg("--").arg(path).arg("-").output();
    match out {
        Ok(o) if o.status.success() => {
            let text = String::from_utf8_lossy(&o.stdout).to_string();
            let mut pages: Vec<String> = text.split('\u{c}').map(|p| p.to_string()).collect();
            if pages.last().map(|p| p.trim().is_empty()).unwrap_or(false) {
                pages.pop();
            }
            pages
        }
        _ => Vec::new(),
    }
}

/// Pages (1-based) whose text contains the query.
fn pdf_search(path: &PathBuf, query: &str) -> Vec<usize> {
    pdf_search_pw(path, query, None)
}

fn pdf_search_pw(path: &PathBuf, query: &str, password: Option<&str>) -> Vec<usize> {
    let q = query.to_lowercase();
    pdf_text_pages_pw(path, password)
        .iter()
        .enumerate()
        .filter(|(_, p)| p.to_lowercase().contains(&q))
        .map(|(i, _)| i + 1)
        .collect()
}

/// Word boxes for the query, per page, as FRACTIONS of the
/// page (page, x, y, w, h) from `pdftotext -bbox`
/// (2026-12-20 audit S13-177: search computed 12 hits and
/// showed the user nothing -- no count, no highlight).
/// A word matches when it contains any query token,
/// case-insensitively, punctuation trimmed.
fn pdf_search_boxes(path: &PathBuf, query: &str, password: Option<&str>)
    -> Vec<(usize, f64, f64, f64, f64)> {
    let tokens: Vec<String> = query.to_lowercase().split_whitespace()
        .map(|t| t.trim_matches(|c: char| !c.is_alphanumeric()).to_string())
        .filter(|t| !t.is_empty()).collect();
    if tokens.is_empty() { return Vec::new(); }
    let mut cmd = std::process::Command::new("pdftotext");
    cmd.arg("-bbox");
    if let Some(pw) = password { cmd.arg("-upw").arg(pw); }
    let Ok(out) = cmd.arg("--").arg(path).arg("-").output() else { return Vec::new() };
    let xml = String::from_utf8_lossy(&out.stdout);
    parse_bbox_boxes(&xml, &tokens)
}

/// Pure half of pdf_search_boxes (unit-tested).
fn parse_bbox_boxes(xml: &str, tokens: &[String]) -> Vec<(usize, f64, f64, f64, f64)> {
    let attr = |tag: &str, name: &str| -> Option<f64> {
        let at = tag.find(&format!("{}=\"", name))? + name.len() + 2;
        tag[at..].split('"').next()?.parse().ok()
    };
    let mut boxes = Vec::new();
    let (mut page, mut pw, mut ph) = (0usize, 0.0f64, 0.0f64);
    for line in xml.lines() {
        let l = line.trim();
        if l.starts_with("<page ") {
            page += 1;
            pw = attr(l, "width").unwrap_or(0.0);
            ph = attr(l, "height").unwrap_or(0.0);
        } else if l.starts_with("<word ") && page > 0 && pw > 0.0 && ph > 0.0 {
            let Some(gt) = l.find('>') else { continue };
            let word = l[gt + 1..].split('<').next().unwrap_or("")
                .replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">");
            let bare = word.to_lowercase();
            let bare = bare.trim_matches(|c: char| !c.is_alphanumeric());
            if tokens.iter().any(|t| bare.contains(t.as_str())) {
                if let (Some(x0), Some(y0), Some(x1), Some(y1)) =
                    (attr(l, "xMin"), attr(l, "yMin"), attr(l, "xMax"), attr(l, "yMax")) {
                    boxes.push((page, x0 / pw, y0 / ph, (x1 - x0) / pw, (y1 - y0) / ph));
                }
            }
        }
    }
    boxes
}

/// Save an annotated copy: page/image surface + ops -> PNG next
/// to the source ("<stem>-annotated.png").
fn save_annotated(surface: &cairo::ImageSurface, ops: &[DrawOp], source: &PathBuf, font: &str) -> Option<PathBuf> {
    let (iw, ih) = (surface.width(), surface.height());
    let out = cairo::ImageSurface::create(cairo::Format::ARgb32, iw, ih).ok()?;
    {
        let ctx = cairo::Context::new(&out).ok()?;
        markhor_render::set(&ctx, markhor_theme::Rgba::rgb("#ffffff"));
        ctx.rectangle(0.0, 0.0, iw as f64, ih as f64);
        let _ = ctx.fill();
        let _ = ctx.set_source_surface(surface, 0.0, 0.0);
        let _ = ctx.paint();
        paint_ops(&ctx, ops, font);
    }
    out.flush();
    let stem = source.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "document".into());
    let dir = source.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| markhor_core::home_dir());
    // Never silently overwrite an earlier annotated copy
    // (or write through a dangling symlink).
    let mut path = dir.join(format!("{}-annotated.png", stem));
    let mut n = 2;
    while std::fs::symlink_metadata(&path).is_ok() {
        path = dir.join(format!("{}-annotated {}.png", stem, n));
        n += 1;
    }
    let mut f = std::fs::File::create(&path).ok()?;
    out.write_to_png(&mut f).ok()?;
    println!("PREVIEW_ANNOTATED_SAVED path={}", path.to_string_lossy());
    Some(path)
}

#[derive(Clone)]
enum DrawOp {
    Pen(Vec<(f64, f64)>),
    Highlight(f64, f64, f64, f64),
    /// Sticky note at page coordinates (markup note tool).
    Note(f64, f64, String),
}

fn paint_ops(ctx: &cairo::Context, ops: &[DrawOp], font: &str) {
    for op in ops {
        match op {
            DrawOp::Pen(pts) => {
                markhor_render::set(ctx, markhor_theme::Rgba::rgb("#ff3b30"));
                ctx.set_line_width(3.0);
                if let Some((fx, fy)) = pts.first() {
                    ctx.move_to(*fx, *fy);
                    for (x, y) in pts.iter().skip(1) {
                        ctx.line_to(*x, *y);
                    }
                    let _ = ctx.stroke();
                }
            }
            DrawOp::Highlight(x, y, w, h) => {
                markhor_render::set(ctx, markhor_theme::Rgba::rgb("#ffd60a").with_alpha(0.45));
                ctx.rectangle(*x, *y, *w, *h);
                let _ = ctx.fill();
            }
            DrawOp::Note(x, y, text) => {
                markhor_render::fill_rounded(ctx, *x, *y, 180.0, 64.0, 8.0,
                    markhor_theme::Rgba::rgb("#fff3a3"));
                markhor_render::stroke_rounded(ctx, *x, *y, 180.0, 64.0, 8.0,
                    markhor_theme::Rgba::rgb("#d9b800"), 1.0);
                markhor_render::draw_text_multiline(ctx, x + 10.0, y + 8.0, 160.0,
                    font, 13.0, markhor_render::Weight::Normal,
                    markhor_theme::Rgba::rgb("#3a3200"), text, 3, false);
            }
        }
    }
}

/// Export as PDF into ~/Documents (image via ImageMagick; a PDF
/// source is copied). Returns the output path.
///
/// 2026-12-20 audit S13-181 (DATA LOSS, release blocker):
/// the output was always ~/Documents/{stem}.pdf, so
/// exporting a PDF that already LIVED in ~/Documents ran
/// fs::copy(source, source), truncated it to 0 bytes, and
/// reported success because the empty file existed. Now
/// the output is a name that is neither the source nor
/// any existing file ("{stem}.pdf", then "{stem}
/// exported.pdf", "{stem} exported 2.pdf", ...), and a
/// PDF copy must come back byte-for-byte the source size
/// or the export fails and the partial output is removed.
fn export_pdf(source: &PathBuf) -> Option<PathBuf> {
    let docs = markhor_core::home_dir().join("Documents");
    let _ = std::fs::create_dir_all(&docs);
    let stem = source.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "document".into());
    let out = export_pdf_target(&docs, &stem, source);
    let src_len = std::fs::metadata(source).map(|m| m.len()).unwrap_or(0);
    let ok = if is_pdf(source) {
        std::fs::copy(source, &out).map(|n| n == src_len && n > 0).unwrap_or(false)
    } else {
        std::process::Command::new("convert").arg("--").arg(source).arg(&out).status().map(|s| s.success()).unwrap_or(false)
            && std::fs::metadata(&out).map(|m| m.len() > 0).unwrap_or(false)
    };
    if ok {
        println!("PREVIEW_EXPORTED_PDF path={} bytes={}",
            out.to_string_lossy(),
            std::fs::metadata(&out).map(|m| m.len()).unwrap_or(0));
        Some(out)
    } else {
        // Never leave a 0-byte "export" behind to be
        // mistaken for the document.
        let _ = std::fs::remove_file(&out);
        println!("PREVIEW_EXPORT_FAIL source={}", source.to_string_lossy());
        None
    }
}

/// First free export name in `docs` that is not `source`
/// itself (compared canonicalised where possible, so a
/// symlinked or differently-spelled path to the same
/// file is still recognised). Pure apart from existence
/// checks; unit-tested.
fn export_pdf_target(docs: &std::path::Path, stem: &str, source: &std::path::Path) -> PathBuf {
    let src_canon = std::fs::canonicalize(source).unwrap_or_else(|_| source.to_path_buf());
    let same = |c: &PathBuf| {
        std::fs::canonicalize(c).unwrap_or_else(|_| c.clone()) == src_canon
    };
    let mut cand = docs.join(format!("{}.pdf", stem));
    let mut n = 1usize;
    while cand.exists() || same(&cand) {
        cand = if n == 1 {
            docs.join(format!("{} exported.pdf", stem))
        } else {
            docs.join(format!("{} exported {}.pdf", stem, n))
        };
        n += 1;
    }
    cand
}

/// v0.0.19: shared control states, read against the PREVIOUS
/// frame's complete hit list (the current one is still being
/// built while drawing).
#[allow(clippy::too_many_arguments)]
fn btn_dis(tr: &HoverTracker, prev: &Hits, hits: &mut Hits, ctx: &cairo::Context, x: i32, y: i32, w: i32, label: &str, active: bool, action: &str, disabled: bool, m: &Metrics, t: &Theme) {
    let mut st = tr.state(prev, action);
    st.disabled = disabled;
    markhor_appkit::button_state(ctx, hits, x, y, w, label, active, action, st, m, t);
}
#[allow(clippy::too_many_arguments)]
fn btn(tr: &HoverTracker, prev: &Hits, hits: &mut Hits, ctx: &cairo::Context, x: i32, y: i32, w: i32, label: &str, active: bool, action: &str, m: &Metrics, t: &Theme) {
    btn_dis(tr, prev, hits, ctx, x, y, w, label, active, action, false, m, t);
}
#[allow(clippy::too_many_arguments)]
fn field(tr: &HoverTracker, prev: &Hits, hits: &mut Hits, ctx: &cairo::Context, x: i32, y: i32, w: i32, text: &str, cursor: usize, focused: bool, placeholder: &str, action: &str, m: &Metrics, t: &Theme) {
    let mut st = tr.state(prev, action);
    let focused = focused || st.focused;
    st.focused = focused;
    // r300fix batch3: search fields wear the magnifier.
    if action == "field:search" {
        markhor_appkit::search_field_state(ctx, hits, x, y, w, text, cursor, focused, placeholder, action, Some("search:clear"), st, m, t);
    } else {
        markhor_appkit::text_field_state(ctx, hits, x, y, w, text, cursor, focused, placeholder, action, st, m, t);
    }
}

/// v0.0.125 search-hits line bound. Audit: the
/// toolbar row-2 "Found on page(s) ..." line (the
/// full hit list, unbounded length) painted via
/// unbounded draw_text at (330, 54), while the
/// Annotate tool row is right-aligned ending at
/// w - 10, so a long hit list ran under the tool
/// buttons and past the window edge. Now the line
/// ellipsises into the width left before the tool
/// row after the spacing_sm gap, ink at the same
/// origin, so a line that fits paints exactly as
/// before; the status line already carries the
/// full list boxed at the window foot.
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
fn search_hits_max_w(hits_x: i32, tools_x: i32, gap: i32) -> f64 {
    (tools_x - gap - hits_x).max(0) as f64
}

/// v0.0.193 bounded Preview geometry. Audit:
/// the Cannot display / Cannot render empty
/// state used the fixed 600 px box centred on
/// the canvas, so at narrow 700 with the
/// sidebar shown (canvas 150..700) the box ran
/// 125..725 and the canvas clip cut the hint
/// at both edges (at the default 860 the old
/// centre already was the canvas centre, cx
/// 505, box 205..805 inside 150..860).
/// Neighbour audit at font_size 17 / narrow:
/// the sidebar token was unclamped in the
/// paint path (a token wider than the window
/// made the canvas width negative; draw()
/// already clamped it), thumbnail/label/hit
/// widths (side_w-16, side_w-36) could go
/// negative under a small token, the sidebar
/// scrollbar track sat at side_w-10 (6 px
/// thumb past a tiny sidebar), the canvas fit
/// width (canvas_w-32) and status width
/// (w-32) could go negative, toolbar row 1's
/// right cluster (fixed x from w-420) painted
/// over the name/page field at narrow widths,
/// and row 2's measured tool row painted over
/// the search field/button. Now the empty box
/// is capped at preview_empty_max_width and
/// centred on the canvas pane (150..860 at
/// 860, cx 505, 600 box exact; 150..700 at
/// narrow 700, cx 425, 550 box; sidebar hidden
/// at 700, cx 350, 600 exact), both toolbar
/// rows shrink inside the window clear of
/// their left block (exact at 860), and
/// neighbour widths clamp at 0. Pure;
/// PREVIEW_EMPTY logs it (shown=1 only in the
/// empty state).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EmptyGeom { side_w: i32, canvas_x: i32, canvas_w: i32, cx: i32, w: i32 }

fn preview_empty_geom(w: i32, sidebar: bool, m: &Metrics) -> EmptyGeom {
    let side_w = if sidebar {
        m.preview_sidebar_width.clamp(0, w.max(0))
    } else {
        0
    };
    let canvas_w = (w - side_w).max(0);
    EmptyGeom {
        side_w,
        canvas_x: side_w,
        canvas_w,
        cx: side_w + canvas_w / 2,
        w: m.preview_empty_max_width.max(0).min(canvas_w),
    }
}

/// Persistent document info for the status line (shown
/// whenever no transient status message is up): page /
/// image position, pixel dimensions, effective zoom and
/// file size — the macOS Preview titlebar/status facts.
/// `scale` is the canvas scale (1.0 = actual size).
/// Pure for tests.
fn info_line(idx: usize, total: usize, is_pdf: bool, dims: Option<(i32, i32)>, scale: f64, zoom: f64, bytes: u64) -> String {
    let mut parts: Vec<String> = Vec::new();
    if total > 0 {
        parts.push(if is_pdf {
            markhor_appkit::fmt_index_of("Page", idx, total)
        } else if total > 1 {
            markhor_appkit::fmt_index_of("Image", idx, total)
        } else {
            "Image".to_string()
        });
    }
    if let Some((w, h)) = dims {
        if w > 0 && h > 0 {
            parts.push(format!("{} px", markhor_core::fmt_dimensions(w as u64, h as u64)));
        }
    }
    if scale > 0.0 {
        let mode = if zoom == 0.0 { " (Fit)" } else if zoom == 1.0 { " (Actual Size)" } else { "" };
        parts.push(format!("{}{}", markhor_appkit::fmt_zoom(scale), mode));
    }
    if bytes > 0 {
        parts.push(markhor_core::names::fmt_storage_bytes(bytes)); // R252/R255
    }
    parts.join(" \u{00b7} ")
}

/// Pane width past a fixed inset, clamped at 0.
fn pane_w(pw: i32, inset: i32) -> i32 {
    (pw - inset).max(0)
}

/// Toolbar row 1 (pure): name / page field /
/// "of N" on the left, the Fit..next cluster
/// right-aligned ending at w-10. The cluster
/// keeps its natural widths and irregular
/// gaps while they fit clear of the left
/// block (exact at the default 860: cluster
/// x 440..850); below that the widths shrink
/// (bounded_button_row_gap, gaps preserved)
/// so the cluster starts clear of the left
/// block instead of painting over it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row1Geom {
    name_w: i32,
    field_x: i32,
    field_w: i32,
    of_x: i32,
    of_max: i32,
    xs: Vec<i32>,
    ws: Vec<i32>,
}

const ROW1_GAPS: [i32; 6] = [6, 6, 6, 12, 8, 6];

fn row1_geom(w: i32, m: &Metrics) -> Row1Geom {
    let w = w.max(0);
    let d = (m.font_size - 11.0).max(0.0) as i32;
    let name_w = (240 + d * 8).min(pane_w(w, 16));
    let field_x = (16 + name_w + 8).min(w);
    let field_w = (64 + d * 3).min(pane_w(w, field_x));
    let of_x = (field_x + field_w + 6).min(w);
    // Left block reserve: "of N" ink at font_size
    // 17 plus a spacing_sm gap before the cluster.
    let left_end = (of_x + 44 + d * 5 + m.spacing_sm).min(w);
    let gaps: i32 = ROW1_GAPS.iter().sum();
    let avail = pane_w(w, 10 + left_end);
    let natural = [52+d*4, 62+d*6, 40+d*2, 40+d*2, 84+d*8, 44+d*2, 44+d*2];
    let ws = markhor_appkit::bounded_button_row_gap(
        &natural, (avail - gaps).max(0), 0, m);
    let total: i32 = ws.iter().sum::<i32>() + gaps;
    let start = (w - 10 - total).max(left_end).min(w);
    let mut xs = Vec::with_capacity(7);
    let mut x = start;
    for i in 0..7 {
        xs.push(x.min(w));
        x += ws[i] + ROW1_GAPS.get(i).copied().unwrap_or(0);
    }
    Row1Geom {
        name_w,
        field_x,
        field_w,
        of_x,
        of_max: (start - m.spacing_sm - of_x).max(0),
        xs,
        ws,
    }
}

/// Toolbar row 2 (pure): search field + Search
/// button on the left, the measured tool row
/// (Annotate/Highlight/Crop/rotate/rotate/Save
/// Annotated) right-aligned ending at w-10
/// with spacing_sm gaps. Exact while the
/// measured widths fit clear of the Search
/// button (the default 860); below that the
/// widths shrink inside the remaining room
/// instead of painting over the search block.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row2Geom {
    field_w: i32,
    search_x: i32,
    search_w: i32,
    xs: Vec<i32>,
    ws: Vec<i32>,
}

fn row2_geom(w: i32, natural: &[i32], m: &Metrics) -> Row2Geom {
    let w = w.max(0);
    let d = (m.font_size - 11.0).max(0.0) as i32;
    let field_w = (220 + d * 8).min(pane_w(w, 16));
    let search_x = (16 + field_w + 8).min(w);
    let search_w = (76 + d * 7).min(pane_w(w, search_x + 10));
    let left_end = (search_x + search_w + m.spacing_sm).min(w);
    // R216: shared toolbar gap, right edge at the
    // toolbar_padding token (was spacing_sm / w-10).
    let gap = markhor_appkit::toolbar_gap(m);
    let pad = markhor_appkit::toolbar_padding(m);
    let gaps = gap * (natural.len().saturating_sub(1) as i32);
    let avail = pane_w(w, pad + left_end);
    let ws = markhor_appkit::bounded_button_row_gap(
        natural, (avail - gaps).max(0), 0, m);
    let total: i32 = ws.iter().sum::<i32>() + gaps;
    let start = (w - pad - total).max(left_end).min(w);
    let mut xs = Vec::with_capacity(natural.len());
    let mut x = start;
    for i in 0..natural.len() {
        xs.push(x.min(w));
        x += ws[i] + gap;
    }
    Row2Geom { field_w, search_x, search_w, xs, ws }
}

/// v0.0.168 thumbnail sidebar scroll. Audit: the
/// sidebar loop broke at `sy > h - 120` with a 112 px
/// step from y=98, so at client h~572 exactly four
/// thumbnails painted and pages beyond the fourth
/// were unreachable via thumbnails (no scroll, no
/// wheel handling at all). Now the thumbnail strip
/// scrolls in px, clipped to the sidebar viewport
/// (the v0.0.166/v0.0.167 sidebar_geom pattern):
/// shared appkit scrollbar math, gutter thumb per
/// scrollbar_visibility, thumb drag (grab offset
/// preserved), track click per scrollbar_click,
/// wheel over the sidebar scrolls the strip only
/// (3 thumbnail steps per notch via scroll_factor,
/// natural default; the canvas is untouched),
/// Up/Down/Home/End scroll it too (Left/Right and
/// PageUp/PageDown keep their page-step meaning),
/// changing page reveals its thumbnail, hits
/// register only the visible part of a card,
/// clamped at both ends, the retained-scene
/// fingerprint carries the offset + bar visibility.
/// Default geometry is unchanged when the strip fits
/// (no thumb): first card at area_y+6, 104 px tall,
/// 112 px step, as before.
const THUMB_TOP_PAD: i32 = 6;
const THUMB_CARD_H: i32 = 104;
const THUMB_STEP: i32 = 112;

#[derive(Clone, Copy)]
struct ThumbGeom {
    top: i32,
    view_h: i32,
    content_h: i32,
    max_off: i32,
    track_x: i32,
    thumb_y: i32,
    thumb_h: i32,
    page: i32,
}

fn thumb_geom(side_w: i32, area_y: i32, area_h: i32, n: usize, off: i32) -> ThumbGeom {
    let view_h = area_h.max(0);
    let content_h = if n == 0 {
        0
    } else {
        THUMB_TOP_PAD + (n as i32 - 1) * THUMB_STEP + THUMB_CARD_H + THUMB_TOP_PAD
    };
    let max_off = (content_h - view_h).max(0);
    let (thumb_y, thumb_h) = if max_off > 0 && view_h > 0 {
        markhor_appkit::scrollbar_thumb(area_y, view_h, view_h, max_off, off.clamp(0, max_off))
    } else {
        (area_y, 0)
    };
    ThumbGeom {
        top: area_y,
        view_h,
        content_h,
        max_off,
        // Thumb painted 6 px wide at the sidebar's
        // right edge, like the other gutter thumbs.
        track_x: (side_w - 10).clamp(0, pane_w(side_w, 6)),
        thumb_y,
        thumb_h,
        page: view_h,
    }
}

/// Offset that reveals thumbnail `idx` (page change
/// can land past the fold): scrolls the minimum
/// amount, clamped.
fn thumb_reveal(idx: usize, n: usize, area_h: i32, off: i32) -> i32 {
    let g = thumb_geom(0, 0, area_h, n, off);
    let card_top = THUMB_TOP_PAD + idx as i32 * THUMB_STEP;
    let card_bottom = card_top + THUMB_CARD_H;
    let mut next = off.clamp(0, g.max_off);
    if card_top - THUMB_TOP_PAD < next {
        next = card_top - THUMB_TOP_PAD;
    } else if card_bottom + THUMB_TOP_PAD > next + g.view_h {
        next = card_bottom + THUMB_TOP_PAD - g.view_h;
    }
    next.clamp(0, g.max_off)
}

enum WorkerMsg {
    PdfPages { source: PathBuf, pages: Vec<PathBuf>, problem: String, unlock: bool },
    Search { query: String, hits: Vec<usize>, boxes: Vec<(usize, f64, f64, f64, f64)> },
    Exported(Option<PathBuf>),
}

struct Preview {
    conn: markhor_appkit::Conn,
    win: Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    hits: Hits,
    prev_hits: Hits,
    tracker: HoverTracker,
    control_press: bool,
    last_caret_draw: std::time::Instant,
    files: Vec<PathBuf>, // images: siblings; pdf: page PNGs
    is_pdf_doc: bool,
    source: PathBuf,
    idx: usize,
    zoom: f64, // 0 = fit, 1 = actual, else explicit factor over fit
    pan: (f64, f64),
    dragging: Option<(i32, i32, f64, f64)>,
    surface_cache: std::collections::HashMap<PathBuf, Option<cairo::ImageSurface>>,
    sidebar: bool,
    tool: u8,      // 0 pan, 1 pen, 2 highlight, 3 crop
    ops: std::collections::HashMap<usize, Vec<DrawOp>>,
    current_op: Option<DrawOp>,
    crop_rect: Option<(f64, f64, f64, f64)>, // image coords
    transform: (f64, f64, f64),              // ox, oy, scale of last draw
    f_page: String,
    f_page_c: usize,
    f_search: String,
    f_search_c: usize,
    focus: u8, // 0 none, 1 page, 2 search
    edit_anchor: Option<usize>,
    search_hits: Vec<usize>,
    #[allow(dead_code)] // carried data, read by tests/debug paths
    search_hits_log: Vec<String>,
    // 2026-12-20 audit S13-177/S13-185: a visible search
    // bar + on-page highlights, and an honest PDF state
    // ("", "corrupt", "encrypted", "missing-tool") with a
    // password prompt. The password lives in RAM only.
    search_active: bool,
    search_query: String,
    search_boxes: Vec<(usize, f64, f64, f64, f64)>,
    pdf_state: String,
    pdf_password: Option<String>,
    f_password: String,
    f_password_c: usize,
    status: String,
    // Item I1: context menu + clipboard (canvas).
    menu: markhor_appkit::ContextMenu,
    clip: markhor_appkit::Clipboard,
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
    // v0.0.168 thumbnail sidebar scroll state.
    side_scroll: i32,
    side_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_side_scroll: std::time::Instant,
    side_log: String,
    // v0.0.193 empty-state geometry log dedupe.
    empty_log: String,
    // v0.0.233: own CUPS print sheet overlay (was
    // blind lp to the default queue).
    print_sheet: Option<markhor_appkit::PrintSheet>,
    // Phase 5: kind, Quick Peek, async workers, note
    // tool, audio transport.
    kind: DocKind,
    quick_peek: bool,
    peek_files: Vec<PathBuf>,
    text_lines: Vec<String>,
    text_scroll: i32,
    loading: bool,
    worker_rx: Option<std::sync::mpsc::Receiver<WorkerMsg>>,
    worker_tx: Option<std::sync::mpsc::Sender<WorkerMsg>>,
    f_note: String,
    f_note_c: usize,
    note_at: Option<(f64, f64)>,
    audio_child: Option<std::process::Child>,
    audio_paused: bool,
    audio_state: std::sync::Arc<std::sync::Mutex<(f64, f64)>>,
    // 2026-12-19: launched from the apps grid with no
    // file (Exec=markhor-preview %F) it printed a usage
    // line and exited — "some applications not working".
    // It now opens on a real empty state with this panel.
    panel: Option<markhor_appkit::OpenPanel>,
    /// R7 XDND drop target (drag a document onto Preview).
    drop_target: markhor_appkit::xdnd::DropTarget,
}

impl Preview {
    /// Status-line info for the current page/image, with
    /// the effective canvas scale recomputed exactly as
    /// the canvas painter derives it.
    fn document_info(&mut self, m: &Metrics) -> String {
        let dims = self.current_surface().map(|s| (s.width(), s.height()));
        let eg = preview_empty_geom(self.w, self.sidebar, m);
        let area_h = (self.h - 88 - 34).max(0);
        let scale = match dims {
            Some((iw, ih)) if iw > 0 && ih > 0 => {
                let fit = (pane_w(eg.canvas_w, 32) as f64 / iw as f64)
                    .min(area_h as f64 / ih as f64).min(1.0).max(0.0);
                if self.zoom == 0.0 { fit } else if self.zoom == 1.0 { 1.0 } else { fit * self.zoom }
            }
            _ => 0.0,
        };
        let bytes = if self.is_pdf_doc {
            std::fs::metadata(&self.source).map(|md| md.len()).unwrap_or(0)
        } else {
            self.files.get(self.idx)
                .and_then(|f| std::fs::metadata(f).ok())
                .map(|md| md.len()).unwrap_or(0)
        };
        if matches!(self.kind, DocKind::Image | DocKind::Pdf) {
            info_line(self.idx, self.files.len(), self.is_pdf_doc, dims, scale, self.zoom, bytes)
        } else {
            let label = match self.kind {
                DocKind::Text => "Text", DocKind::Folder => "Folder",
                DocKind::Audio => "Audio", DocKind::Video => "Video",
                _ => "File",
            };
            let size = std::fs::metadata(&self.source).map(|md| md.len()).unwrap_or(0);
            if size > 0 && self.kind != DocKind::Folder {
                format!("{} \u{00b7} {}", label,
                    markhor_core::names::fmt_storage_bytes(size))
            } else {
                label.to_string()
            }
        }
    }

    fn current_surface(&mut self) -> Option<cairo::ImageSurface> {
        if !matches!(self.kind, DocKind::Image | DocKind::Pdf) {
            return None;
        }
        let p = self.files.get(self.idx)?.clone();
        if let Some(v) = self.surface_cache.get(&p) {
            return v.clone();
        }
        let v = if self.is_pdf_doc {
            std::fs::File::open(&p).ok().and_then(|mut f| cairo::ImageSurface::create_from_png(&mut f).ok())
        } else {
            markhor_appkit::load_image_cached(&p, 2400)
        };
        // R9 bound: full-size surfaces, browsing a large
        // folder retained every image for the process
        // lifetime (memory grew without limit).
        if self.surface_cache.len() >= 12 {
            self.surface_cache.clear();
        }
        self.surface_cache.insert(p, v.clone());
        v
    }

    /// v0.0.47: retained-scene draw. Nodes: backdrop /
    /// toolbar (both rows) / sidebar (thumbnails) /
    /// canvas (image/page, annotations, crop) / status.
    /// Page/search typing repaints the toolbar only;
    /// zoom the toolbar + canvas; page change toolbar +
    /// sidebar + canvas; hover/pressed the node holding
    /// the control; an unchanged frame paints/presents 0.
    /// Rendering, annotation, rotate-save and search are
    /// untouched.
    fn poll_workers(&mut self) {
        let mut msgs = Vec::new();
        if let Some(rx) = &self.worker_rx {
            while let Ok(msg) = rx.try_recv() {
                msgs.push(msg);
            }
        }
        {
            for msg in msgs {
                match msg {
                    WorkerMsg::PdfPages { source, pages, problem, unlock } => {
                        if source == self.source {
                            self.loading = false;
                            if unlock && pages.is_empty() {
                                self.status = "That password did not open this PDF".into();
                                println!("PREVIEW_UNLOCK_FAIL");
                            } else {
                                self.files = pages;
                                self.idx = 0;
                                self.pdf_state = problem;
                                self.surface_cache.clear();
                                if unlock {
                                    self.f_password.clear();
                                    self.f_password_c = 0;
                                    self.focus = 0;
                                    self.status = format!("Unlocked \u{2014} {}", markhor_core::count_noun(self.files.len(), "page", "pages"));
                                    println!("PREVIEW_UNLOCK_OK pages={}", self.files.len());
                                } else {
                                    println!("PREVIEW_PDF_LOADED pages={} state={}",
                                        self.files.len(), self.pdf_state);
                                }
                            }
                        }
                    }
                    WorkerMsg::Search { query, hits, boxes } => {
                        self.loading = false;
                        self.search_hits = hits;
                        self.search_boxes = boxes;
                        self.search_query = query.clone();
                        self.search_active = true;
                        if let Some(first) = self.search_hits.first() {
                            self.goto_page(first - 1);
                            self.status = format!("{} found on page(s) {}", query,
                                self.search_hits.iter().map(|p| p.to_string())
                                    .collect::<Vec<_>>().join(", "));
                        } else {
                            self.status = format!("No matches for {}", query);
                        }
                        println!("PREVIEW_SEARCH query={} hits={:?} boxes={}",
                            query, self.search_hits, self.search_boxes.len());
                    }
                    WorkerMsg::Exported(result) => {
                        self.loading = false;
                        match result {
                            Some(path) => self.status = format!("Exported {}", path.to_string_lossy()),
                            None => self.status = "Export failed (ImageMagick convert needed for images)".into(),
                        }
                    }
                }
                self.draw();
            }
        }
        // Audio child finished?
        if let Some(child) = &mut self.audio_child {
            if let Ok(Some(_)) = child.try_wait() {
                self.audio_child = None;
                self.audio_paused = false;
                self.status = "Finished".into();
                self.draw();
            }
        }
    }

    fn worker_channel(&mut self) -> std::sync::mpsc::Sender<WorkerMsg> {
        if self.worker_tx.is_none() {
            let (tx, rx) = std::sync::mpsc::channel::<WorkerMsg>();
            self.worker_tx = Some(tx);
            self.worker_rx = Some(rx);
        }
        self.worker_tx.as_ref().unwrap().clone()
    }

    fn load_pdf_async(&mut self, unlock_pw: Option<String>) {
        self.loading = true;
        self.status = "Rendering PDF\u{2026}".into();
        let tx = self.worker_channel();
        let source = self.source.clone();
        std::thread::spawn(move || {
            let pages = pdf_pages_pw(&source, unlock_pw.as_deref());
            let problem = if pages.is_empty() {
                pdf_problem(&source).to_string()
            } else { String::new() };
            let _ = tx.send(WorkerMsg::PdfPages {
                source, pages, problem, unlock: unlock_pw.is_some(),
            });
        });
    }

    fn audio_toggle(&mut self) {
        if let Some(child) = &self.audio_child {
            let want_pause = !self.audio_paused;
            let sig = if want_pause { "-STOP" } else { "-CONT" };
            let _ = std::process::Command::new("kill")
                .args([sig, &child.id().to_string()]).status();
            self.audio_paused = want_pause;
            self.status = if want_pause { "Paused".into() } else { "Playing".into() };
            println!("PREVIEW_AUDIO paused={}", want_pause);
            return;
        }
        let path = self.source.clone();
        *self.audio_state.lock().unwrap() = (0.0, 0.0);
        let spawned = std::process::Command::new("ffplay")
            .args(["-nodisp", "-autoexit", "-loglevel", "info", "--"])
            .arg(&path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped())
            .spawn();
        match spawned {
            Ok(mut child) => {
                if let Some(err) = child.stderr.take() {
                    let state = self.audio_state.clone();
                    std::thread::spawn(move || {
                        use std::io::Read as _;
                        let mut err = err;
                        let mut buf = [0u8; 2048];
                        let mut text = String::new();
                        loop {
                            match err.read(&mut buf) {
                                Ok(0) | Err(_) => break,
                                Ok(n) => {
                                    text.push_str(&String::from_utf8_lossy(&buf[..n]));
                                    if text.len() > 4096 {
                                        text = text.split(['\r', '\n']).last().unwrap_or("").to_string();
                                    }
                                    let mut st = state.lock().unwrap();
                                    for seg in text.split(['\r', '\n']) {
                                        if let Some(d) = seg.split("Duration: ").nth(1) {
                                            let parts: Vec<f64> = d.trim().split(',')
                                                .next().unwrap_or("").split(':')
                                                .filter_map(|x| x.parse().ok()).collect();
                                            if parts.len() == 3 {
                                                st.1 = parts[0] * 3600.0 + parts[1] * 60.0 + parts[2];
                                            }
                                        }
                                        let first = seg.trim_start().split(' ').next().unwrap_or("");
                                        if let Ok(v) = first.parse::<f64>() {
                                            if v >= 0.0 && seg.contains("aq=") { st.0 = v; }
                                        }
                                    }
                                }
                            }
                        }
                    });
                }
                self.audio_child = Some(child);
                self.audio_paused = false;
                self.status = "Playing".into();
                println!("PREVIEW_AUDIO play path={}", path.to_string_lossy());
            }
            Err(_) => {
                self.status = "No player backend \u{2014} install ffmpeg (ffplay)".into();
            }
        }
    }

    fn audio_stop(&mut self) {
        if let Some(mut child) = self.audio_child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.audio_paused = false;
        *self.audio_state.lock().unwrap() = (0.0, 0.0);
    }

    fn draw(&mut self) {
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        // Control states are read against the previous
        // frame's complete hit list (as before); clone it
        // so an unchanged frame keeps its hits for clicks.
        self.prev_hits = self.hits.clone();
        // Warm the surface cache so the canvas hash below
        // is settled within the frame.
        let _ = self.current_surface();
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let gen = self.theme.generation;
        let area_y = 88;
        let area_h = (h - area_y - 34).max(0);
        let side_w = if self.sidebar { m.preview_sidebar_width.min(w) } else { 0 };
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
            let b = Bounds::new(0, 0, w, area_y.min(h));
            let ctl = self.ctl_fp(b);
            let name = self.source.file_name()
                .map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            let hits: Vec<String> = self.search_hits.iter().map(|p| p.to_string()).collect();
            let tool = (name, self.files.len(), self.idx,
                self.f_page.clone(), self.f_page_c, self.focus == 1,
                self.zoom, self.sidebar, self.tool,
                self.f_search.clone(), self.f_search_c, self.focus == 2 || self.focus == 4,
                hits.join(","), self.ops.get(&self.idx).map(|o| o.is_empty()).unwrap_or(true));
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&tool.0).u64(tool.1 as u64).u64(tool.2 as u64)
                    .str(&tool.3).u64(tool.4 as u64).bool(tool.5)
                    .bool(caret && tool.5).f64(tool.6).bool(tool.7)
                    .u64(tool.8 as u64).str(&tool.9).u64(tool.10 as u64)
                    .bool(tool.11).bool(caret && tool.11).str(&tool.12)
                    .bool(tool.13);
            }));
        }
        {
            let b = Bounds::new(0, area_y, side_w, area_h);
            let ctl = self.ctl_fp(b);
            let files: Vec<String> = self.files.iter()
                .map(|f| f.to_string_lossy().to_string()).collect();
            let side = (self.sidebar, self.idx, files.join(";"), self.is_pdf_doc,
                self.side_scroll, self.sidebar_scrollbar_shown(&m));
            specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).bool(side.0).u64(side.1 as u64).str(&side.2).bool(side.3)
                    .i32(side.4).bool(side.5);
            }));
        }
        {
            let b = Bounds::new(side_w, area_y, (w - side_w).max(0), area_h);
            let ctl = self.ctl_fp(b);
            let op_sig = |op: &DrawOp| match op {
                DrawOp::Pen(pts) => format!("pen{}:{:?}", pts.len(), pts.last()),
                DrawOp::Highlight(x, y, ow, oh) => format!("hl{x:.0},{y:.0},{ow:.0},{oh:.0}"),
                DrawOp::Note(x, y, t) => format!("note{x:.0},{y:.0}:{t}"),
            };
            let ops: Vec<String> = self.ops.get(&self.idx)
                .map(|os| os.iter().map(op_sig).collect()).unwrap_or_default();
            let canvas = (self.idx,
                self.files.get(self.idx).map(|f| f.to_string_lossy().to_string()).unwrap_or_default(),
                self.zoom, self.pan.0, self.pan.1, self.sidebar,
                self.is_pdf_doc, ops.join(";"),
                self.current_op.as_ref().map(op_sig).unwrap_or_default(),
                format!("{:?}", self.crop_rect),
                self.print_sheet.as_ref().map(|p| format!(
                    "{}|{}|{}|{:?}|{}", p.selected, p.copies,
                    p.pages, p.chosen, p.status))
                    .unwrap_or_default(),
                format!("search={}|{}|{:?}|{} pdf={}|{}|{}",
                    self.search_active, self.search_query, self.search_hits,
                    self.search_boxes.len(), self.pdf_state,
                    self.f_password.chars().count(), self.focus),
                format!("kind={} peek={} loading={} lines={} tscroll={} note={:?}|{} audio={}|{}|{:.0}",
                    kind_name(self.kind), self.quick_peek, self.loading,
                    self.text_lines.len(), self.text_scroll, self.note_at,
                    self.f_note, self.audio_child.is_some(), self.audio_paused,
                    self.audio_state.lock().unwrap().0));
            specs.push(base(4, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).u64(canvas.0 as u64).str(&canvas.1).f64(canvas.2)
                    .f64(canvas.3).f64(canvas.4).bool(canvas.5).bool(canvas.6)
                    .str(&canvas.7).str(&canvas.8).str(&canvas.9)
                    .str(&canvas.10).str(&canvas.11).str(&canvas.12);
            }));
        }
        {
            let b = Bounds::new(0, (h - 34).max(0), w, 34.min(h));
            let ctl = self.ctl_fp(b);
            let status = self.status.clone();
            // Info line inputs (page/dims/zoom/size) so the
            // status node repaints when they change even
            // with no transient status up.
            let dims = self.files.get(self.idx)
                .and_then(|f| self.surface_cache.get(f))
                .and_then(|o| o.as_ref())
                .map(|s| (s.width(), s.height()))
                .unwrap_or((0, 0));
            let info = (self.idx, self.files.len(), self.is_pdf_doc,
                dims, self.zoom, self.sidebar,
                std::fs::metadata(if self.is_pdf_doc { &self.source } else { self.files.get(self.idx).unwrap_or(&self.source) })
                    .map(|md| md.len()).unwrap_or(0));
            specs.push(base(5, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&status).u64(info.0 as u64).u64(info.1 as u64)
                    .bool(info.2).i32(info.3.0).i32(info.3.1).f64(info.4)
                    .bool(info.5).u64(info.6);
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

    /// v0.0.47 scene: fingerprint of the rendered control
    /// states for hit regions from the previous frame
    /// intersecting `b`. Unlike the plain-button apps,
    /// Preview renders hover/pressed (button_state /
    /// text_field_state, thumbnail tint), so those are
    /// hashed alongside the keyboard-focus ring, as
    /// Photos hashes its viewer-toolbar hover.
    fn ctl_fp(&self, b: markhor_render::scene::Bounds) -> u64 {
        use markhor_render::scene::VersionBuilder;
        let mut v = VersionBuilder::new();
        for (x, y, w, h, action) in &self.prev_hits.list {
            if *x < b.x + b.w && b.x < x + w && *y < b.y + b.h && b.y < y + h {
                let st = self.tracker.state(&self.prev_hits, action);
                if st.hovered || st.pressed || st.focused {
                    v.str(action).bool(st.hovered).bool(st.pressed).bool(st.focused);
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
            if self.source.as_os_str().is_empty() {
                // No document: a real start screen, not a
                // dead toolbar over "1 of 0".
                markhor_render::draw_text_box(&ctx, 20.0, 16.0, (w - 40).max(0) as f64, &m.font_family, m.title_font_size, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), "Preview", false);
                markhor_render::draw_text_box(&ctx, 20.0, 48.0, (w - 40).max(0) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "View, annotate and print images and PDFs.", false);
                let hint_bottom = empty_state_w(&ctx, &mut self.icons, "eog", "No document open",
                    "Open an image or a PDF to view, annotate and print it.",
                    w as f64 / 2.0, h as f64 / 2.0 - 24.0,
                    (w - 64).clamp(0, 600) as f64, &m, &t);
                let bw = markhor_appkit::button_width(&ctx, "Open…", &m).max(120);
                btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx,
                    (w - bw) / 2, (hint_bottom + m.spacing_md as f64) as i32, bw, "Open\u{2026}", true, "open-file", &m, &t);
                // R72: supported formats as a plain
                // caption (pills read as clickable).
                markhor_render::draw_text_box_vcenter(&ctx, 16.0, hint_bottom + m.spacing_md as f64 + 52.0,
                    pane_w(w, 32) as f64, 26.0, &m.font_family, m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    "Supports PDF, PNG, JPEG, GIF, WebP and BMP", true);
                if !self.status.is_empty() {
                    markhor_render::draw_text_box(&ctx, 16.0, (h - 24) as f64, pane_w(w, 32) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.status, false);
                }
                return;
            }
            // Toolbar row 1: name, page field, zoom, nav.
            // v0.0.49: toolbar title follows the current
            // page/file (it stayed on the opened file while
            // paging through siblings); a PDF keeps its
            // document name (pages are renders of it).
            let name = if self.is_pdf_doc {
                self.source.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
            } else {
                self.files.get(self.idx).and_then(|f| f.file_name()).map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| self.source.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())
            };
            // v0.0.193: both toolbar rows bounded
            // inside the window (row1_geom/row2_geom;
            // exact at the default 860).
            let r1 = row1_geom(w, &m);
            markhor_render::draw_text_box(&ctx, 16.0, 16.0, r1.name_w as f64, &m.font_family, m.font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text), &name, false);
            if self.files.is_empty() {
                // Never "1 of 0" (S13-185).
                markhor_render::draw_text_box(&ctx, r1.field_x as f64, 18.0, (r1.field_w + 60) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "No pages", false);
            } else {
                field(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, r1.field_x, 10, r1.field_w, &self.f_page, self.f_page_c, self.focus == 1, &format!("{}", self.idx + 1), "field:page", &m, &t);
                markhor_render::draw_text_box(&ctx, r1.of_x as f64, 18.0, r1.of_max as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &format!("of {}", self.files.len()), false);
            }
            btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, r1.xs[0], 10, r1.ws[0], "Fit", self.zoom == 0.0, "zoom:fit", &m, &t);
            btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, r1.xs[1], 10, r1.ws[1], "100%", self.zoom == 1.0, "zoom:100", &m, &t);
            btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, r1.xs[2], 10, r1.ws[2], "−", false, "zoom:-", &m, &t);
            btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, r1.xs[3], 10, r1.ws[3], "+", false, "zoom:+", &m, &t);
            btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, r1.xs[4], 10, r1.ws[4], "Sidebar", self.sidebar, "sidebar", &m, &t);
            btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, r1.xs[5], 10, r1.ws[5], "‹", false, "prev", self.idx == 0, &m, &t);
            btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, r1.xs[6], 10, r1.ws[6], "›", false, "next", self.idx + 1 >= self.files.len(), &m, &t);
            // Toolbar row 2: search + tools.
            // v0.0.49: tool row laid out right-aligned from
            // measured label widths ("Annotate" and "Save
            // Annotated" ellipsised at the guessed widths).
            // v0.0.125: laid out before the search-hits
            // line so that line can be bounded clear of it.
            let ann_w = markhor_appkit::button_width(&ctx, "Annotate", &m);
            let hi_w = markhor_appkit::button_width(&ctx, "Highlight", &m);
            let crop_w = markhor_appkit::button_width(&ctx, "Crop", &m);
            let note_w = markhor_appkit::button_width(&ctx, "Note", &m);
            let save_w = markhor_appkit::button_width(&ctx, "Save Annotated", &m);
            let gap = m.spacing_sm;
            let r2 = row2_geom(w, &[ann_w, hi_w, crop_w, note_w, 36, 36, save_w], &m);
            let tx = r2.xs[0];
            field(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, 16, 46, r2.field_w, &self.f_search, self.f_search_c, self.focus == 2, "Search in document", "field:search", &m, &t);
            btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, r2.search_x, 47, r2.search_w, "Search", false, "search", self.f_search.trim().is_empty(), &m, &t);
            // 2026-12-20 audit S13-177: the hits line used to
            // be squeezed into the ~47 px left in this row and
            // ellipsised to nothing. Results now get their own
            // full-width bar over the canvas (below), with the
            // count, the pages, Next Match, and on-page
            // highlights.
            let _ = (tx, gap);
            btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, r2.xs[0], 47, r2.ws[0], "Annotate", self.tool == 1, "tool:pen", &m, &t);
            btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, r2.xs[1], 47, r2.ws[1], "Highlight", self.tool == 2, "tool:highlight", &m, &t);
            btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, r2.xs[2], 47, r2.ws[2], "Crop", self.tool == 3, "tool:crop", &m, &t);
            btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, r2.xs[3], 47, r2.ws[3], "Note", self.tool == 4, "tool:note", &m, &t);
            // Rotate Left / Right: narrow glyph buttons in the
            // old Rotate slot (no tooltips; the menus and the
            // status line carry the meaning).
            btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, r2.xs[4], 47, r2.ws[4], "⟲", false, "rotate-ccw", &m, &t);
            btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, r2.xs[5], 47, r2.ws[5], "⟳", false, "rotate", &m, &t);
            btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, r2.xs[6], 47, r2.ws[6], "Save Annotated", false, "save-annotated", self.ops.get(&self.idx).map(|o| o.is_empty()).unwrap_or(true), &m, &t);
            let area_y = 88;
            let area_h = (h - area_y - 34).max(0);
            let eg = preview_empty_geom(w, self.sidebar, &m);
            let side_w = eg.side_w;
            {
                let shown = self.current_surface().is_none();
                let log = format!(
                    "shown={} side_w={} canvas_x={} canvas_w={} cx={} w={} win_w={} row1_x={} row1_right={} tools_x={} tools_right={} sb_x={} sb_w={}",
                    shown as u8, eg.side_w, eg.canvas_x, eg.canvas_w,
                    eg.cx, eg.w, w, r1.xs[0], r1.xs[6] + r1.ws[6],
                    r2.xs[0], r2.xs[6] + r2.ws[6], r1.xs[4], r1.ws[4]);
                if log != self.empty_log {
                    println!("PREVIEW_EMPTY {}", log);
                    self.empty_log = log;
                }
            }
            // Sidebar: page thumbnails / sibling list.
            // v0.0.168: the strip scrolls in px, clipped
            // to the viewport (thumb_geom); cards outside
            // are skipped, partial cards at the edges
            // clip, and hits register only the visible
            // part so Tab/clicks never land on a card
            // that is not painted. At offset 0 with the
            // strip fitting, every card paints exactly
            // where it did before (no thumb).
            if self.sidebar {
                markhor_render::set(&ctx, t.colors.c(&t.colors.surface).with_alpha(0.7));
                ctx.rectangle(0.0, area_y as f64, side_w as f64, area_h as f64);
                let _ = ctx.fill();
                let files = self.files.clone();
                let tg = thumb_geom(side_w, area_y, area_h, files.len(), self.side_scroll);
                let side_off = self.side_scroll.clamp(0, tg.max_off);
                let log = format!(
                    "pages={} top={} view_h={} content_h={} max_off={} offset={} thumb_y={} thumb_h={} track_x={} idx={}",
                    files.len(), tg.top, tg.view_h, tg.content_h, tg.max_off,
                    side_off, tg.thumb_y, tg.thumb_h, tg.track_x, self.idx);
                if log != self.side_log {
                    println!("PREVIEW_SIDEBAR {}", log);
                    self.side_log = log;
                }
                ctx.save().unwrap();
                ctx.rectangle(0.0, area_y as f64, side_w as f64, area_h as f64);
                ctx.clip();
                for (i, f) in files.iter().enumerate() {
                    let sy = area_y + THUMB_TOP_PAD + 4 - side_off + i as i32 * THUMB_STEP;
                    if sy + THUMB_CARD_H - 4 <= area_y || sy - 4 >= area_y + area_h {
                        continue;
                    }
                    let thumb_st = self.tracker.state(&self.prev_hits, &format!("goto:{}", i));
                    if i == self.idx {
                        markhor_render::fill_rounded(&ctx, 8.0, sy as f64 - 4.0, pane_w(side_w, 16) as f64, 104.0, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
                    } else if thumb_st.hovered || thumb_st.pressed {
                        markhor_render::fill_rounded(&ctx, 8.0, sy as f64 - 4.0, pane_w(side_w, 16) as f64, 104.0, m.selection_radius, markhor_appkit::hover_wash(thumb_st, &t).unwrap_or_else(|| t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::HOVER_WASH_ALPHA)));
                    }
                    // Thumbnail from the surface cache (small).
                    let thumb = if self.is_pdf_doc {
                        std::fs::File::open(f).ok().and_then(|mut fh| cairo::ImageSurface::create_from_png(&mut fh).ok())
                    } else {
                        markhor_appkit::load_image_cached(f, 256)
                    };
                    if let Some(img) = thumb {
                        let iw = img.width() as f64;
                        let ih = img.height() as f64;
                        let scale = (pane_w(side_w, 36) as f64 / iw).min(76.0 / ih).max(0.0);
                        ctx.save().unwrap();
                        ctx.translate((side_w as f64 - iw * scale) / 2.0, sy as f64 + (76.0 - ih * scale) / 2.0);
                        ctx.scale(scale, scale);
                        let _ = ctx.set_source_surface(&img, 0.0, 0.0);
                        let _ = ctx.paint();
                        ctx.restore().unwrap();
                    }
                    let label = if self.is_pdf_doc {
                        format!("Page {}", i + 1)
                    } else {
                        f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
                    };
                    markhor_render::draw_text_box(&ctx, 8.0, (sy + 80) as f64, pane_w(side_w, 16) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &label, true);
                    // Visible-part hit only.
                    let hy = (sy - 4).max(area_y);
                    let vh = (sy - 4 + THUMB_CARD_H).min(area_y + area_h) - hy;
                    if vh >= m.spacing_sm {
                        self.hits.push_kind(8, hy, pane_w(side_w, 16), vh, &format!("goto:{}", i), HitKind::Plain);
                    }
                }
                ctx.restore().unwrap();
                // v0.0.168 sidebar scrollbar thumb (shared
                // geometry with the press hit-test).
                if tg.max_off > 0 && self.sidebar_scrollbar_shown(&m) {
                    markhor_render::fill_rounded(
                        &ctx,
                        tg.track_x as f64,
                        tg.thumb_y as f64,
                        6.0,
                        tg.thumb_h as f64,
                        m.radius_xs,
                        t.colors.c(&t.colors.text_secondary).with_alpha(0.7),
                    );
                }
            }
            // Canvas. Clip to the canvas area: a zoomed
            // image larger than the canvas used to paint
            // over the toolbar and sidebar (pre-existing;
            // found by the v0.0.47 proof screenshots).
            let canvas_x = eg.canvas_x;
            let canvas_w = eg.canvas_w;
            ctx.save().unwrap();
            ctx.rectangle(canvas_x as f64, area_y as f64, canvas_w as f64, area_h as f64);
            ctx.clip();
            match self.current_surface() {
                Some(img) => {
                    let iw = img.width() as f64;
                    let ih = img.height() as f64;
                    let (dw, dh) = (iw, ih);
                    let fit = (pane_w(canvas_w, 32) as f64 / dw).min(area_h as f64 / dh).min(1.0).max(0.0);
                    let scale = if self.zoom == 0.0 { fit } else if self.zoom == 1.0 { 1.0 } else { fit * self.zoom };
                    let ox = canvas_x as f64 + (canvas_w as f64 - dw * scale) / 2.0 + self.pan.0;
                    let oy = area_y as f64 + (area_h as f64 - dh * scale) / 2.0 + self.pan.1;
                    self.transform = (ox, oy, scale);
                    ctx.save().unwrap();
                    ctx.rectangle(ox, oy, dw * scale, dh * scale);
                    ctx.clip();
                    markhor_render::set(&ctx, markhor_theme::Rgba::rgb("#ffffff"));
                    ctx.rectangle(ox, oy, dw * scale, dh * scale);
                    let _ = ctx.fill();
                    ctx.restore().unwrap();
                    ctx.save().unwrap();
                    ctx.translate(ox, oy);
                    ctx.scale(scale, scale);
                    let _ = ctx.set_source_surface(&img, 0.0, 0.0);
                    let _ = ctx.paint();
                    // Search highlights (S13-177): real word
                    // boxes from pdftotext -bbox, in page
                    // fractions, so they track zoom/pan.
                    if self.search_active {
                        markhor_render::set(&ctx, markhor_theme::Rgba::rgb("#ffd60a").with_alpha(0.55));
                        for (pg, bx, by, bw, bh) in &self.search_boxes {
                            if *pg == self.idx + 1 {
                                ctx.rectangle(bx * dw - 2.0, by * dh - 1.0,
                                    bw * dw + 4.0, bh * dh + 2.0);
                                let _ = ctx.fill();
                            }
                        }
                    }
                    // Annotation ops in displayed-page coordinates:
                    // pdftoppm applies the page /Rotate, and PDF
                    // rotation itself is saved to the file
                    // (v0.0.34), so what is annotated is what is
                    // saved — no separate view rotation exists.
                    if let Some(ops) = self.ops.get(&self.idx) {
                        paint_ops(&ctx, ops, &m.font_family);
                    }
                    if let Some(op) = &self.current_op {
                        paint_ops(&ctx, std::slice::from_ref(op), &m.font_family);
                    }
                    if let Some((cx, cy, cw, ch)) = self.crop_rect {
                        markhor_render::set(&ctx, t.colors.c(&t.colors.accent));
                        ctx.set_line_width(2.0 / scale.max(0.1));
                        ctx.rectangle(cx, cy, cw, ch);
                        let _ = ctx.stroke();
                    }
                    ctx.restore().unwrap();
                }
                None => {
                    if self.loading {
                        empty_state_w(&ctx, &mut self.icons, "eog", "Loading\u{2026}",
                            "Rendering in the background \u{2014} the window stays responsive.",
                            eg.cx as f64, h as f64 / 2.0 - 30.0, eg.w as f64, &m, &t);
                    } else if matches!(self.kind, DocKind::Text | DocKind::Folder | DocKind::Other) {
                        // Text / folder / other summary pane.
                        let px = canvas_x + 24;
                        let pw = pane_w(canvas_w, 48);
                        markhor_render::fill_rounded(&ctx, px as f64, (area_y + 16) as f64,
                            pw as f64, (area_h - 32).max(0) as f64, 10.0,
                            t.colors.c(&t.colors.surface).with_alpha(0.7));
                        let line_h = 20;
                        let visible = ((area_h - 64).max(0) / line_h).max(0) as usize;
                        let start = (self.text_scroll.max(0) as usize)
                            .min(self.text_lines.len().saturating_sub(1));
                        for (i, line) in self.text_lines.iter().skip(start).take(visible).enumerate() {
                            let lineno = start + i + 1;
                            let hit = self.search_active && self.search_hits.contains(&lineno);
                            if hit {
                                markhor_render::fill_rounded(&ctx, (px + 8) as f64,
                                    (area_y + 28 + i as i32 * line_h) as f64,
                                    pane_w(pw, 16) as f64, line_h as f64, 4.0,
                                    markhor_theme::Rgba::rgb("#ffd60a").with_alpha(0.45));
                            }
                            markhor_render::draw_text_box(&ctx, (px + 16) as f64,
                                (area_y + 30 + i as i32 * line_h) as f64,
                                pane_w(pw, 32) as f64, &m.font_family, m.font_size,
                                markhor_render::Weight::Normal,
                                t.colors.c(&t.colors.text), line, false);
                        }
                        if self.kind == DocKind::Other {
                            btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx,
                                px + 16, area_y + area_h - 56, 160, "Open in Files", true,
                                "open-files", &m, &t);
                        }
                    } else if matches!(self.kind, DocKind::Audio | DocKind::Video) {
                        let (title, hint) = if self.kind == DocKind::Audio {
                            ("Audio", "Play here, or open in Player for the full controls.")
                        } else {
                            ("Video", "Video plays in Player (floating controls, PiP, trim).")
                        };
                        empty_state_w(&ctx, &mut self.icons,
                            if self.kind == DocKind::Audio { "audio-x-generic" } else { "multimedia-video-player" },
                            title, hint, eg.cx as f64, h as f64 / 2.0 - 60.0, eg.w as f64, &m, &t);
                        let by = h / 2 + 40;
                        if self.kind == DocKind::Audio {
                            let (pos, dur) = *self.audio_state.lock().unwrap();
                            let label = if self.audio_child.is_some() && !self.audio_paused {
                                "Pause"
                            } else { "Play" };
                            btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx,
                                eg.cx - 170, by, 120, label, true, "audio:toggle", &m, &t);
                            btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, &ctx,
                                eg.cx - 40, by, 100, "Stop", false, "audio:stop",
                                self.audio_child.is_none(), &m, &t);
                            btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx,
                                eg.cx + 70, by, 140, "Open in Player", false, "open-player", &m, &t);
                            if dur > 0.0 {
                                let bw = 340.min(pane_w(canvas_w, 80));
                                let bx = eg.cx - bw / 2;
                                markhor_render::fill_rounded(&ctx, bx as f64, (by + 48) as f64,
                                    bw as f64, 6.0, markhor_appkit::pill_radius(6.0), t.colors.c(&t.colors.border));
                                markhor_render::fill_rounded(&ctx, bx as f64, (by + 48) as f64,
                                    bw as f64 * (pos / dur).clamp(0.0, 1.0), 6.0, markhor_appkit::pill_radius(6.0),
                                    t.colors.c(&t.colors.accent));
                                markhor_render::draw_text_box(&ctx, bx as f64, (by + 60) as f64,
                                    bw as f64, &m.font_family, m.small_font_size,
                                    markhor_render::Weight::Normal,
                                    t.colors.c(&t.colors.text_secondary),
                                    &format!("{}:{:02} / {}:{:02}",
                                        pos as i64 / 60, pos as i64 % 60,
                                        dur as i64 / 60, dur as i64 % 60), true);
                            }
                        } else {
                            btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx,
                                eg.cx - 90, by, 180, "Open in Player", true, "open-player", &m, &t);
                        }
                    } else {
                    // S13-185: say WHICH problem it is. Only a
                    // genuinely missing pdftoppm blames the tool.
                    let (title, hint) = if !self.is_pdf_doc {
                        ("Cannot display this image", "The format could not be decoded on this system.")
                    } else {
                        match self.pdf_state.as_str() {
                            "encrypted" => ("This PDF is password-protected",
                                "Enter its password below to open it. The password is kept in memory only."),
                            "missing-tool" => ("Cannot render this PDF",
                                "pdftoppm (poppler-utils) is not installed on this system."),
                            _ => ("This PDF cannot be opened",
                                "The file is damaged or is not really a PDF. Nothing was changed."),
                        }
                    };
                    empty_state_w(&ctx, &mut self.icons, "eog", title, hint, eg.cx as f64, h as f64 / 2.0 - 30.0, eg.w as f64, &m, &t);
                    if self.is_pdf_doc && self.pdf_state == "encrypted" {
                        let fw = 260.min(pane_w(canvas_w, 160)).max(120);
                        let fx = eg.cx - (fw + 110) / 2;
                        let fy = h / 2 + 60;
                        let masked = "\u{2022}".repeat(self.f_password.chars().count());
                        field(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, fx, fy, fw, &masked, masked.len(), self.focus == 3, "Password", "field:password", &m, &t);
                        btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, fx + fw + 10, fy + 1, 100, "Unlock", true, "pdf:unlock", &m, &t);
                    }
                    }
                }
            }
            ctx.restore().unwrap();
            if self.note_at.is_some() {
                let (bx, by, bw) = (canvas_x + 12, area_y + area_h - 52, canvas_w - 24);
                if bw > 200 {
                    markhor_render::fill_rounded(&ctx, bx as f64, by as f64, bw as f64, 42.0,
                        m.control_radius, t.colors.c(&t.colors.surface));
                    markhor_render::stroke_rounded(&ctx, bx as f64, by as f64, bw as f64, 42.0,
                        m.control_radius, t.colors.c(&t.colors.border), 1.0);
                    field(&self.tracker, &self.prev_hits, &mut self.hits, &ctx,
                        bx + 10, by + 7, bw - 130, &self.f_note, self.f_note_c,
                        self.focus == 4, "Note text, Enter to place", "field:note", &m, &t);
                    btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx,
                        bx + bw - 110, by + 8, 100, "Place Note", true, "note:commit", &m, &t);
                }
            }
            // S13-177 search results bar: full canvas width,
            // count + pages + Next Match / Clear, sized from
            // the text so 20 pt cannot clip it.
            if self.search_active && canvas_w > 80 {
                let bar_h = (m.font_size * 1.5) as i32 + 18;
                let (bx, by, bw) = (canvas_x + 12, area_y + 10, canvas_w - 24);
                markhor_render::fill_rounded(&ctx, bx as f64, by as f64, bw as f64, bar_h as f64, m.control_radius, t.colors.c(&t.colors.surface));
                markhor_render::stroke_rounded(&ctx, bx as f64, by as f64, bw as f64, bar_h as f64, m.control_radius, t.colors.c(&t.colors.border), 1.0);
                let clear_w = markhor_appkit::button_width(&ctx, "Clear", &m);
                let next_w = markhor_appkit::button_width(&ctx, "Next Match", &m);
                let clear_x = bx + bw - clear_w - 10;
                let next_x = clear_x - next_w - m.spacing_sm;
                let label = if self.search_hits.is_empty() {
                    format!("No matches for \"{}\"", self.search_query)
                } else {
                    format!("{} page{} match \"{}\" \u{2014} pages {}",
                        self.search_hits.len(),
                        if self.search_hits.len() == 1 { "" } else { "s" },
                        self.search_query,
                        self.search_hits.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(", "))
                };
                markhor_render::draw_text_box_vcenter(&ctx, (bx + 14) as f64, by as f64,
                    (next_x - bx - 24).max(0) as f64, bar_h as f64, &m.font_family,
                    m.font_size, markhor_render::Weight::Semibold,
                    t.colors.c(&t.colors.text), &label, false);
                let btn_y = by + (bar_h - m.button_height) / 2;
                btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, next_x, btn_y, next_w, "Next Match", false, "search:next", self.search_hits.is_empty(), &m, &t);
                btn(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, clear_x, btn_y, clear_w, "Clear", false, "search:clear", &m, &t);
            }
            {
                // Transient status wins; otherwise the
                // persistent document info line.
                let line = if self.status.is_empty() {
                    self.document_info(&m)
                } else {
                    self.status.clone()
                };
                if !line.is_empty() {
                    markhor_render::draw_text_box(&ctx, 16.0, (h - 24) as f64, pane_w(w, 32) as f64, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &line, false);
                }
            }
            if let Some(sheet) = &mut self.print_sheet {
                let side_w = if self.sidebar {
                    m.preview_sidebar_width.min(w)
                } else { 0 };
                sheet.paint_in(&ctx,
                    (side_w, 88, (w - side_w).max(0),
                     (h - 88 - 34).max(0)), &m, &t);
            }
        }
    }

    fn sidebar_scrollbar_shown(&self, m: &Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.side_sb_drag.is_some()
                    || self.last_side_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    fn sidebar_geom_now(&self) -> ThumbGeom {
        let m = &self.theme.metrics;
        let side_w = if self.sidebar { m.preview_sidebar_width.min(self.w) } else { 0 };
        thumb_geom(side_w, 88, (self.h - 88 - 34).max(0), self.files.len(), self.side_scroll)
    }

    /// Scroll the thumbnail strip by `delta` px,
    /// clamped; logs the offset so proofs can assert
    /// reachability.
    fn sidebar_scroll_by(&mut self, delta: i32) {
        let g = self.sidebar_geom_now();
        self.side_scroll = (self.side_scroll + delta).clamp(0, g.max_off);
        self.last_side_scroll = std::time::Instant::now();
        println!("PREVIEW_SIDE_SCROLL offset={} max={}", self.side_scroll, g.max_off);
    }

    /// v0.0.168 sidebar scrollbar press: thumb drag
    /// with grab offset preserved, track click per
    /// scrollbar_click, only while shown, checked
    /// before the thumbnail hits.
    fn sidebar_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if !self.sidebar {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.sidebar_scrollbar_shown(&m) {
            return false;
        }
        let g = self.sidebar_geom_now();
        let side_w = m.preview_sidebar_width.min(self.w);
        if g.max_off <= 0
            || x < g.track_x - m.spacing_xs
            || x >= side_w
            || y < g.top || y >= g.top + g.view_h {
            return false;
        }
        self.last_side_scroll = std::time::Instant::now();
        if y >= g.thumb_y && y < g.thumb_y + g.thumb_h {
            self.side_sb_drag =
                Some((y - g.thumb_y, g.top, g.view_h, g.thumb_h, g.max_off));
            println!("PREVIEW_SIDE_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.side_scroll.clamp(0, g.max_off), g.max_off, y - g.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, g.top, g.view_h,
                self.side_scroll.clamp(0, g.max_off), g.max_off, g.page,
                m.scrollbar_click == "position");
            self.side_scroll = next;
            println!("PREVIEW_SIDE_SB_TRACK offset={} max={}", next, g.max_off);
        }
        self.draw();
        true
    }

    fn goto_page(&mut self, i: usize) {
        if i < self.files.len() {
            self.idx = i;
            // v0.0.168: reveal the new page's thumbnail.
            let area_h = (self.h - 88 - 34).max(0);
            let next = thumb_reveal(i, self.files.len(), area_h, self.side_scroll);
            if next != self.side_scroll {
                self.side_scroll = next;
                self.last_side_scroll = std::time::Instant::now();
                println!("PREVIEW_SIDE_REVEAL index={} offset={}", i, next);
            }
            self.pan = (0.0, 0.0);
            self.crop_rect = None;
            println!("PREVIEW_PAGE page={} of={}", i + 1, self.files.len());
        }
    }

    /// Rotate Right (+90) / Left (-90). Images are really rotated
    /// on disk, format preserved (markhor-appkit image_edit). A PDF's
    /// current page is rotated and SAVED into the document
    /// (v0.0.34, macOS Preview behaviour: the current/selected
    /// page rotates, the change persists) via an incremental
    /// update of the page /Rotate entry; encrypted/signed PDFs
    /// are refused honestly in the status line.
    fn rotate_current(&mut self, degrees: i32) {
        if self.is_pdf_doc {
            let page = self.idx + 1;
            match pdf_rotate::rotate_page(&self.source, page, degrees) {
                Ok(r) => {
                    // Re-render from the changed file (cache key
                    // includes size+mtime) and drop annotation /
                    // crop coordinates taken against the old
                    // orientation of this page.
                    self.surface_cache.clear();
                    self.load_pdf_async(self.pdf_password.clone());
                    self.ops.remove(&self.idx);
                    self.crop_rect = None;
                    self.current_op = None;
                    self.pan = (0.0, 0.0);
                    println!("PREVIEW_PDF_ROTATE_SAVED page={} rotate={} pages={}", r.page, r.rotate, r.pages);
                    self.status = format!("Rotated page {} {} and saved (now {}°)", r.page, if degrees > 0 { "right" } else { "left" }, r.rotate);
                }
                Err(e) => {
                    println!("PREVIEW_PDF_ROTATE_FAIL page={}", page);
                    self.status = format!("Rotate not saved: {}", e);
                }
            }
            return;
        }
        let path = self.current_path();
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        match markhor_appkit::image_edit::rotate_image_file(&path, degrees) {
            Ok(()) => {
                // The pixels changed under us: drop the cached
                // surface, and any crop/annotation coordinates
                // taken against the old orientation.
                self.surface_cache.remove(&path);
                self.pan = (0.0, 0.0);
                self.crop_rect = None;
                self.current_op = None;
                self.ops.remove(&self.idx);
                println!("PREVIEW_ROTATE_SAVED deg={} path={}", degrees, path.to_string_lossy());
                self.status = format!("Rotated {} and saved {}", if degrees > 0 { "right" } else { "left" }, name);
            }
            Err(e) => {
                println!("PREVIEW_ROTATE_FAIL deg={} path={}", degrees, path.to_string_lossy());
                self.status = format!("Rotate failed: {}", e);
            }
        }
    }

    fn open_panel(&mut self) {
        let home = markhor_core::home_dir();
        let start = ["Documents", "Pictures"].iter()
            .map(|d| home.join(d)).find(|d| d.is_dir())
            .unwrap_or(home);
        let mut spec = markhor_appkit::PanelSpec::open_file("Open", start);
        spec.extensions = IMG_EXTS.iter().chain(TEXT_EXTS).chain(AUDIO_EXTS)
            .chain(VIDEO_EXTS).map(|e| e.to_string())
            .chain(std::iter::once("pdf".to_string())).collect();
        spec.filter_label = "Images, PDFs, text and media".into();
        spec.choose_label = "Open".into();
        self.panel = Some(markhor_appkit::OpenPanel::new(spec));
        println!("PREVIEW_PANEL_OPEN");
        self.draw();
    }

    fn panel_outcome(&mut self, outcome: Option<markhor_appkit::PanelOutcome>) {
        match outcome {
            None => {}
            Some(markhor_appkit::PanelOutcome::Cancelled) => {
                self.panel = None;
                println!("PREVIEW_PANEL_CANCEL");
            }
            Some(markhor_appkit::PanelOutcome::Chosen(path)) => {
                self.panel = None;
                self.load_document(path);
            }
        }
        self.draw();
    }

    /// Swap the whole document in place (panel open);
    /// per-document state never leaks across files.
    fn load_document(&mut self, path: PathBuf) {
        self.audio_stop();
        self.kind = doc_kind(&path);
        self.source = path.clone();
        let (files, is_pdf_doc, idx) = match self.kind {
            DocKind::Pdf => (Vec::new(), true, 0),
            DocKind::Image => {
                let sibs = siblings(&path);
                let idx = sibs.iter().position(|p| p == &path).unwrap_or(0);
                (sibs, false, idx)
            }
            _ => (vec![path.clone()], false, 0),
        };
        self.text_lines = match self.kind {
            DocKind::Text => read_text_peek(&path),
            DocKind::Folder => folder_summary(&path),
            DocKind::Other => file_summary(&path),
            _ => Vec::new(),
        };
        self.text_scroll = 0;
        self.files = files;
        self.is_pdf_doc = is_pdf_doc;
        self.idx = idx;
        self.sidebar = !self.quick_peek
            && matches!(self.kind, DocKind::Image | DocKind::Pdf);
        self.zoom = 0.0;
        self.pan = (0.0, 0.0);
        self.tool = 0;
        self.ops.clear();
        self.current_op = None;
        self.crop_rect = None;
        self.surface_cache.clear();
        self.search_hits.clear();
        self.search_active = false;
        self.search_query.clear();
        self.search_boxes.clear();
        self.pdf_password = None;
        self.f_password.clear();
        self.f_password_c = 0;
        self.pdf_state = String::new();
        self.loading = false;
        self.f_search.clear();
        self.f_search_c = 0;
        self.f_page.clear();
        self.f_page_c = 0;
        self.focus = 0;
        self.status.clear();
        self.side_scroll = thumb_reveal(self.idx, self.files.len(),
            (self.h - 88 - 34).max(0), 0);
        let title = path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| "Preview".into());
        markhor_x11::set_str_property(&self.conn, self.win,
            AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), &title);
        if let Ok(atoms) = markhor_x11::Atoms::load(&self.conn) {
            markhor_x11::set_str_property(&self.conn, self.win,
                atoms.net_wm_name, atoms.utf8_string, &title);
        }
        println!("PREVIEW_OPENED file={} kind={} items={}",
            path.display(), kind_name(self.kind), self.files.len());
        if self.kind == DocKind::Pdf {
            self.load_pdf_async(None);
        }
    }

    fn act(&mut self, action: &str) {
        if action == "about" {
            markhor_core::apps::launch(&["markhor-settings".into(), "--about-app".into(), "markhor-preview".into()]);
            return;
        }
        if action == "open-file" {
            self.open_panel();
            return;
        }
        if self.source.as_os_str().is_empty() {
            // Menu actions with no document open the
            // panel instead of acting on nothing.
            if !action.starts_with("edit:") {
                self.open_panel();
            }
            return;
        }
        if action.starts_with("edit:") {
            self.edit_action(action);
            self.draw();
            return;
        }
        if let Some(i) = action.strip_prefix("goto:") {
            if let Ok(i) = i.parse::<usize>() {
                self.goto_page(i);
            }
            self.draw();
            return;
        }
        match action {
            "prev" => {
                if self.quick_peek && !self.peek_files.is_empty() {
                    let cur = self.peek_files.iter().position(|p| p == &self.source).unwrap_or(0);
                    let prev = self.peek_files[cur.saturating_sub(1)].clone();
                    self.load_document(prev);
                } else if self.kind == DocKind::Text {
                    self.text_scroll = (self.text_scroll - 20).max(0);
                } else {
                    self.goto_page(self.idx.saturating_sub(1));
                }
            }
            "next" => {
                if self.quick_peek && !self.peek_files.is_empty() {
                    let cur = self.peek_files.iter().position(|p| p == &self.source).unwrap_or(0);
                    let next = self.peek_files[(cur + 1).min(self.peek_files.len() - 1)].clone();
                    self.load_document(next);
                } else if self.kind == DocKind::Text {
                    self.text_scroll += 20;
                } else {
                    self.goto_page((self.idx + 1).min(self.files.len().saturating_sub(1)));
                }
            }
            "zoom:fit" => {
                self.zoom = 0.0;
                self.pan = (0.0, 0.0);
            }
            "zoom:100" => {
                self.zoom = 1.0;
                self.pan = (0.0, 0.0);
            }
            "zoom:+" => {
                self.zoom = if self.zoom == 0.0 { 1.5 } else if self.zoom == 1.0 { 2.0 } else { (self.zoom * 1.25).min(6.0) };
            }
            "zoom:-" => {
                self.zoom = if self.zoom == 0.0 { 0.75 } else if self.zoom == 1.0 { 0.75 } else { (self.zoom / 1.25).max(0.2) };
            }
            "sidebar" => self.sidebar = !self.sidebar,
            "field:page" => { self.focus = 1; self.tracker.focused = Some(action.into()); }
            "field:search" => { self.focus = 2; self.tracker.focused = Some(action.into()); }
            "search:clear" => { self.f_search.clear(); self.f_search_c = 0; self.focus = 2; }
            "page:go" => {
                if let Ok(n) = self.f_page.trim().parse::<usize>() {
                    if n >= 1 && n <= self.files.len() {
                        self.goto_page(n - 1);
                        self.status = format!("Page {}", n);
                    } else {
                        self.status = format!("Page must be 1-{}", self.files.len());
                    }
                }
                self.focus = 0;
            }
            "search" => {
                let q = self.f_search.trim().to_string();
                if q.is_empty() {
                    self.status = "Type a search term".into();
                } else if self.kind == DocKind::Text {
                    let hits = text_search(&self.text_lines, &q);
                    self.search_query = q.clone();
                    self.search_active = true;
                    self.search_hits = hits;
                    if let Some(first) = self.search_hits.first() {
                        self.text_scroll = (*first as i32 - 2).max(0);
                        self.status = format!("{} on line(s) {}", q,
                            self.search_hits.iter().take(12).map(|p| p.to_string())
                                .collect::<Vec<_>>().join(", "));
                    } else {
                        self.status = format!("No matches for {}", q);
                    }
                    println!("PREVIEW_TEXT_SEARCH query={} hits={:?}", q, self.search_hits);
                } else if self.is_pdf_doc {
                    self.loading = true;
                    self.status = "Searching\u{2026}".into();
                    let tx = self.worker_channel();
                    let (source, pw) = (self.source.clone(), self.pdf_password.clone());
                    std::thread::spawn(move || {
                        let hits = pdf_search_pw(&source, &q, pw.as_deref());
                        let boxes = pdf_search_boxes(&source, &q, pw.as_deref());
                        let _ = tx.send(WorkerMsg::Search { query: q, hits, boxes });
                    });
                } else {
                    self.status = "Text search needs a PDF or text document".into();
                }
            }
            "search:next" => {
                if self.kind == DocKind::Text && !self.search_hits.is_empty() {
                    let cur = self.text_scroll + 2;
                    let next = self.search_hits.iter().copied()
                        .find(|p| *p as i32 > cur).unwrap_or(self.search_hits[0]);
                    self.text_scroll = (next as i32 - 2).max(0);
                    self.status = format!("Match on line {}", next);
                } else if !self.search_hits.is_empty() {
                    let cur = self.idx + 1;
                    let next = self.search_hits.iter().copied().find(|p| *p > cur)
                        .unwrap_or(self.search_hits[0]);
                    self.goto_page(next - 1);
                    self.status = format!("Match on page {} of {}", next, self.files.len());
                    println!("PREVIEW_SEARCH_NEXT page={}", next);
                }
            }
            "search:clear" => {
                self.search_active = false;
                self.search_hits.clear();
                self.search_boxes.clear();
                self.search_query.clear();
                self.status.clear();
            }
            "field:password" => { self.focus = 3; self.tracker.focused = Some(action.into()); }
            "pdf:unlock" => {
                let pw = self.f_password.clone();
                if pw.is_empty() {
                    self.status = "Type the PDF password first".into();
                } else {
                    self.pdf_password = Some(pw.clone());
                    self.load_pdf_async(Some(pw));
                }
            }
            "tool:note" => {
                self.tool = if self.tool == 4 { 0 } else { 4 };
                self.status = "Click the page to place a note".into();
            }
            "note:commit" => {
                if let Some((x, y)) = self.note_at.take() {
                    let text = self.f_note.trim().to_string();
                    if !text.is_empty() {
                        self.ops.entry(self.idx).or_default()
                            .push(DrawOp::Note(x, y, text));
                        println!("PREVIEW_NOTE page={}", self.idx + 1);
                        self.status = "Note added \u{2014} Save Annotated keeps it".into();
                    }
                }
                self.f_note.clear();
                self.f_note_c = 0;
                self.focus = 0;
            }
            "field:note" => { self.focus = 4; self.tracker.focused = Some(action.into()); }
            "audio:toggle" => self.audio_toggle(),
            "audio:stop" => { self.audio_stop(); self.status = "Stopped".into(); }
            "open-player" => {
                markhor_core::apps::launch(&["markhor-player".into(),
                    self.source.to_string_lossy().to_string()]);
                self.status = "Opened in Player".into();
            }
            "open-files" => {
                let dir = if self.kind == DocKind::Folder {
                    self.source.clone()
                } else {
                    self.source.parent().map(|d| d.to_path_buf())
                        .unwrap_or_else(|| markhor_core::home_dir())
                };
                markhor_core::apps::launch(&["markhor-files".into(),
                    dir.to_string_lossy().to_string()]);
                self.status = "Opened in Files".into();
            }
            "peek:close" => std::process::exit(0),
            "tool:pen" => self.tool = if self.tool == 1 { 0 } else { 1 },
            "tool:highlight" => self.tool = if self.tool == 2 { 0 } else { 2 },
            "tool:crop" => {
                self.tool = if self.tool == 3 { 0 } else { 3 };
                self.status = "Drag a crop rectangle on the image".into();
            }
            "rotate" => self.rotate_current(90),
            "rotate-ccw" => self.rotate_current(-90),
            "save-annotated" => {
                if let Some(surf) = self.current_surface() {
                    let ops = self.ops.get(&self.idx).cloned().unwrap_or_default();
                    if ops.is_empty() {
                        self.status = "Draw with Annotate or Highlight first".into();
                    } else {
                        match save_annotated(&surf, &ops, &self.current_path(), &self.theme.metrics.font_family.clone()) {
                            Some(path) => self.status = format!("Saved {}", path.to_string_lossy()),
                            None => self.status = "Could not save annotated copy".into(),
                        }
                    }
                }
            }
            "crop:apply" => {
                if let (Some(surf), Some((cx, cy, cw, ch))) = (self.current_surface(), self.crop_rect) {
                    let (cw, ch) = (cw.abs() as i32, ch.abs() as i32);
                    if cw > 4 && ch > 4 {
                        if let Ok(out) = cairo::ImageSurface::create(cairo::Format::ARgb32, cw, ch) {
                            let ctx = cairo::Context::new(&out).unwrap();
                            let _ = ctx.set_source_surface(&surf, -cx.min(cx + self.crop_rect.unwrap().2), -cy.min(cy + self.crop_rect.unwrap().3));
                            let _ = ctx.paint();
                            drop(ctx);
                            out.flush();
                            let stem = self.source.file_stem().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "image".into());
                            let dir = self.source.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| markhor_core::home_dir());
                            let path = dir.join(format!("{}-cropped.png", stem));
                            if let Ok(mut f) = std::fs::File::create(&path) {
                                let _ = out.write_to_png(&mut f);
                                println!("PREVIEW_CROPPED path={} width={} height={}", path.to_string_lossy(), cw, ch);
                                self.status = format!("Saved crop {}", path.to_string_lossy());
                            }
                        }
                    }
                    self.crop_rect = None;
                    self.tool = 0;
                }
            }
            "export-pdf" => {
                self.loading = true;
                self.status = "Exporting\u{2026}".into();
                let tx = self.worker_channel();
                let source = self.source.clone();
                std::thread::spawn(move || {
                    let _ = tx.send(WorkerMsg::Exported(export_pdf(&source)));
                });
            }
            "print" => {
                // v0.0.233: own print sheet (printer,
                // copies, pages, colour/duplex) — never
                // blind lp. No printer = sheet says so.
                let sheet = markhor_appkit::PrintSheet::collect(
                    self.current_path());
                println!("PREVIEW_PRINT_SHEET {}", sheet.log_line());
                self.print_sheet = Some(sheet);
            }
            _ => {}
        }
        self.draw();
    }

    fn edit_action(&mut self, action: &str) {
        let (text, cursor) = match self.focus {
            1 => (&mut self.f_page, &mut self.f_page_c),
            2 => (&mut self.f_search, &mut self.f_search_c),
            _ => {
                if action == "edit:copy" {
                    let p = self.current_path();
                    self.clip.set_text(&self.conn, &p.to_string_lossy());
                    self.status = "File path copied".into();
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
    }

    // ---- Item I1: canvas context menu ----

    fn current_path(&self) -> PathBuf {
        if self.is_pdf_doc {
            self.source.clone()
        } else {
            self.files.get(self.idx).cloned().unwrap_or_else(|| self.source.clone())
        }
    }

    fn open_canvas_menu(&mut self, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        let mut items = vec![
            MenuItem::new("Annotate", "ctx:pen"),
            MenuItem::new("Highlight", "ctx:highlight"),
            MenuItem::new("Crop", "ctx:crop"),
            MenuItem::new("Rotate Right", "ctx:rotate"),
            MenuItem::new("Rotate Left", "ctx:rotate-ccw"),
            MenuItem::new("Save Annotated Copy", "ctx:save-annotated"),
            MenuItem::separator(),
            MenuItem::new("Export as PDF", "ctx:export-pdf"),
            MenuItem::new("Print", "ctx:print"),
            MenuItem::separator(),
            MenuItem::new("Copy File Path", "ctx:copy-path"),
            MenuItem::new("Open in Files", "ctx:reveal"),
        ];
        if self.files.len() > 1 {
            items.push(MenuItem::separator());
            if self.idx > 0 {
                items.push(MenuItem::new("Previous Document", "ctx:prev"));
            }
            if self.idx + 1 < self.files.len() {
                items.push(MenuItem::new("Next Document", "ctx:next"));
            }
        }
        self.menu.open(&self.conn, x, y, items);
        println!("PREVIEW_MENU file={}", self.current_path().display());
    }

    fn preview_menu_action(&mut self, action: &str) {
        match action {
            "ctx:copy-path" => {
                let p = self.current_path();
                self.clip.set_text(&self.conn, &p.to_string_lossy());
                println!("PREVIEW_COPY kind=path value={}", p.display());
                self.status = "File path copied".into();
            }
            "ctx:reveal" => {
                let p = self.current_path();
                let dir = p.parent().map(|d| d.to_path_buf()).unwrap_or_else(|| std::path::PathBuf::from("/"));
                match std::process::Command::new("markhor-files").arg(&dir).spawn() {
                    Ok(_) => {
                        println!("PREVIEW_REVEAL dir={}", dir.display());
                        self.status = format!("Opened {} in Files", dir.display());
                    }
                    Err(e) => self.status = format!("Could not open Files: {}", e),
                }
            }
            "ctx:prev" => self.act("prev"),
            "ctx:next" => self.act("next"),
            "ctx:pen" => self.act("tool:pen"),
            "ctx:highlight" => self.act("tool:highlight"),
            "ctx:crop" => self.act("tool:crop"),
            "ctx:rotate" => self.act("rotate"),
            "ctx:rotate-ccw" => self.act("rotate-ccw"),
            "ctx:save-annotated" => self.act("save-annotated"),
            "ctx:export-pdf" => self.act("export-pdf"),
            "ctx:print" => self.act("print"),
            _ => {}
        }
        self.draw();
    }

    fn print_sheet_outcome(&mut self,
                           outcome: markhor_appkit::SheetOutcome<()>) {
        match outcome {
            markhor_appkit::SheetOutcome::Done(()) => {
                if let Some(sheet) = &mut self.print_sheet {
                    match sheet.print() {
                        Ok(msg) => {
                            println!("PREVIEW_PRINT {}", msg);
                            self.status = msg;
                            self.print_sheet = None;
                        }
                        Err(msg) => sheet.status = msg,
                    }
                }
            }
            markhor_appkit::SheetOutcome::Cancelled => {
                println!("PREVIEW_PRINT_CANCELLED");
                self.print_sheet = None;
            }
            markhor_appkit::SheetOutcome::Pending => {}
        }
        self.draw();
    }

    fn key(&mut self, detail: u8, state: u16) {
        // Ctrl OR Cmd (Super+Ctrl): Ctrl alone used to fall
        // through to text editing, so Ctrl+A typed 'a' into
        // the page field and Ctrl+P did nothing (S13-176/182).
        let cmd = state & 4 != 0;
        let Some(key) = markhor_appkit::decode_key(detail, state) else { return };
        if self.panel.is_some() {
            let cmd = state & 64 != 0 && state & 4 != 0;
            let m = self.theme.metrics.clone();
            let (w, h) = (self.w, self.h);
            let outcome = self.panel.as_mut()
                .and_then(|p| p.key(&key, cmd, w, h, &m));
            self.panel_outcome(outcome);
            return;
        }
        if self.print_sheet.is_some() {
            let outcome = self.print_sheet.as_mut().unwrap().key(&key);
            self.print_sheet_outcome(outcome);
            return;
        }
        if cmd {
            if let markhor_appkit::Key::Char(c) = key {
                match c.to_ascii_lowercase() {
                    'f' => { self.focus = 2; self.tracker.focused = Some("field:search".into()); self.draw(); }
                    'a' => { self.edit_action("edit:select-all"); self.draw(); }
                    'c' => { self.edit_action("edit:copy"); self.draw(); }
                    'x' => { self.edit_action("edit:cut"); self.draw(); }
                    'v' => { self.edit_action("edit:paste"); self.draw(); }
                    's' => self.act("save-annotated"),
                    'p' => self.act("print"),
                    'r' => self.act("rotate"),
                    'l' => self.act("rotate-ccw"),
                    '0' => self.act("zoom:fit"),
                    '1' => self.act("zoom:100"),
                    'q' => std::process::exit(0),
                    _ => {}
                }
            }
            return;
        }
        if detail == 23 {
            if let Some(action) = self.tracker.tab(&self.hits, state & 1 != 0) {
                self.focus = match action.as_str() {
                    "field:page" => 1,
                    "field:search" => 2,
                    "field:password" => 3,
                    "field:note" => 4,
                    _ => 0,
                };
            }
            self.draw();
            return;
        }
        if matches!(key, markhor_appkit::Key::Enter | markhor_appkit::Key::Char(' ')) && self.focus == 0 {
            if let Some(action) = self.tracker.focused.clone() {
                if !action.starts_with("field:") {
                    self.act(&action);
                    return;
                }
            }
        }
        if self.focus != 0 {
            if key == markhor_appkit::Key::Enter {
                match self.focus { 1 => self.act("page:go"), 3 => self.act("pdf:unlock"),
                    4 => self.act("note:commit"), _ => self.act("search") }
                return;
            }
            if key == markhor_appkit::Key::Escape {
                self.focus = 0;
                self.tracker.focused = None;
                self.draw();
                return;
            }
            self.edit_anchor = None;
            let changed = match self.focus {
                1 => markhor_appkit::edit_line(&mut self.f_page, &mut self.f_page_c, &key),
                3 => markhor_appkit::edit_line(&mut self.f_password, &mut self.f_password_c, &key),
                4 => markhor_appkit::edit_line(&mut self.f_note, &mut self.f_note_c, &key),
                _ => markhor_appkit::edit_line(&mut self.f_search, &mut self.f_search_c, &key),
            };
            if changed {
                self.draw();
            }
            return;
        }
        if self.quick_peek && detail == 65 {
            // Space closes Quick Peek (Finder behaviour),
            // unless audio is playing: then it pauses.
            if self.kind == DocKind::Audio && self.audio_child.is_some() {
                self.act("audio:toggle");
            } else {
                std::process::exit(0);
            }
            return;
        }
        match detail {
            113 => self.act("prev"),  // Left
            114 => self.act("next"),  // Right
            112 => self.act("prev"),  // PageUp
            117 => self.act("next"),  // PageDown
            // v0.0.168: Up/Down/Home/End scroll the
            // thumbnail strip (Left/Right/PageUp/
            // PageDown keep page-step meaning).
            111 => {
                if matches!(self.kind, DocKind::Text | DocKind::Folder | DocKind::Other) {
                    self.text_scroll = (self.text_scroll - 3).max(0);
                } else {
                    self.sidebar_scroll_by(-THUMB_STEP);
                }
                self.draw();
            }
            116 => {
                if matches!(self.kind, DocKind::Text | DocKind::Folder | DocKind::Other) {
                    self.text_scroll += 3;
                } else {
                    self.sidebar_scroll_by(THUMB_STEP);
                }
                self.draw();
            }
            110 => { self.sidebar_scroll_by(-i32::MAX / 2); self.draw(); }
            115 => { self.sidebar_scroll_by(i32::MAX / 2); self.draw(); }
            21 => self.act("zoom:+"), // =
            20 => self.act("zoom:-"), // -
            19 => self.act("zoom:100"),
            9 => {
                if self.quick_peek && self.tool == 0 {
                    std::process::exit(0);
                }
                self.tool = 0;
                self.crop_rect = None;
                self.note_at = None;
                self.draw();
            }
            _ => {}
        }
    }

    /// Window coords -> image coords via the last draw transform
    /// (displayed-page coordinates; see draw()).
    fn to_image(&self, x: i32, y: i32) -> (f64, f64) {
        let (ox, oy, scale) = self.transform;
        ((x as f64 - ox) / scale.max(0.01), (y as f64 - oy) / scale.max(0.01))
    }
}

fn cli(args: &[String]) -> bool {
    match args.get(1).map(|a| a.as_str()) {
        Some("--kind") if args.len() == 3 => {
            let path = PathBuf::from(&args[2]);
            println!("PREVIEW_KIND kind={} path={}", kind_name(doc_kind(&path)), path.display());
            true
        }
        Some("--pages") if args.len() == 3 => {
            let path = PathBuf::from(&args[2]);
            let n = if is_pdf(&path) { pdf_pages(&path).len() } else { 1 };
            println!("PREVIEW_PAGES_OK pages={}", n);
            true
        }
        Some("--pdf-state") if args.len() == 3 => {
            let path = PathBuf::from(&args[2]);
            let n = pdf_pages(&path).len();
            println!("PREVIEW_PDF_STATE pages={} state={}", n,
                if n > 0 { "ok" } else { pdf_problem(&path) });
            true
        }
        Some("--search") if args.len() == 4 => {
            let hits = pdf_search(&PathBuf::from(&args[2]), &args[3]);
            println!("PREVIEW_SEARCH_OK hits={:?}", hits);
            true
        }
        Some("--annotate-box") if args.len() == 7 => {
            // --annotate-box <file> <x> <y> <w> <h>: highlight box
            // saved to <stem>-annotated.png (same save path as UI).
            let path = PathBuf::from(&args[2]);
            let nums: Vec<f64> = args[3..].iter().filter_map(|a| a.parse().ok()).collect();
            let surf = if is_pdf(&path) {
                pdf_pages(&path).first().and_then(|p| std::fs::File::open(p).ok()).and_then(|mut f| cairo::ImageSurface::create_from_png(&mut f).ok())
            } else {
                markhor_appkit::load_image_cached(&path, 2400)
            };
            match (surf, nums.len()) {
                (Some(surf), 4) => {
                    let ops = vec![
                        DrawOp::Highlight(nums[0], nums[1], nums[2], nums[3]),
                        DrawOp::Pen(vec![(nums[0], nums[1]), (nums[0] + nums[2], nums[1] + nums[3])]),
                    ];
                    match save_annotated(&surf, &ops, &path, "Sans") {
                        Some(out) => println!("PREVIEW_ANNOTATE_OK path={}", out.to_string_lossy()),
                        None => println!("PREVIEW_ANNOTATE_FAIL"),
                    }
                }
                _ => println!("PREVIEW_ANNOTATE_FAIL"),
            }
            true
        }
        Some("--export-pdf") if args.len() == 3 => {
            match export_pdf(&PathBuf::from(&args[2])) {
                Some(out) => println!("PREVIEW_EXPORT_OK path={}", out.to_string_lossy()),
                None => println!("PREVIEW_EXPORT_FAIL"),
            }
            true
        }
        Some("--pdf-rotations") if args.len() == 3 => {
            // Effective /Rotate per page, in order.
            match pdf_rotate::page_rotations(&PathBuf::from(&args[2])) {
                Ok(rots) => println!("PREVIEW_PDF_ROTATIONS_OK rotations={:?}", rots),
                Err(e) => {
                    eprintln!("markhor-preview: {}", e);
                    println!("PREVIEW_PDF_ROTATIONS_FAIL");
                }
            }
            true
        }
        Some(flag @ ("--rotate" | "--rotate-ccw")) if args.len() == 3 || args.len() == 4 => {
            // Rotate in place: an image file format-preservingly
            // (markhor-appkit image_edit), or a PDF page (default page
            // 1, optional 4th arg) saved into the document
            // (v0.0.34). --rotate is clockwise, --rotate-ccw
            // counter-clockwise.
            let path = PathBuf::from(&args[2]);
            let degrees = if flag == "--rotate-ccw" { -90 } else { 90 };
            if is_pdf(&path) {
                let page: usize = args.get(3).and_then(|a| a.parse().ok()).unwrap_or(1);
                match pdf_rotate::rotate_page(&path, page, degrees) {
                    Ok(r) => println!("PREVIEW_PDF_ROTATE_OK page={} rotate={} pages={}", r.page, r.rotate, r.pages),
                    Err(e) => {
                        eprintln!("markhor-preview: pdf rotate failed: {}", e);
                        println!("PREVIEW_PDF_ROTATE_FAIL");
                    }
                }
            } else {
                match markhor_appkit::image_edit::rotate_image_file(&path, degrees) {
                    Ok(()) => println!("PREVIEW_ROTATE_OK"),
                    Err(e) => {
                        eprintln!("markhor-preview: rotate failed: {}", e);
                        println!("PREVIEW_ROTATE_FAIL");
                    }
                }
            }
            true
        }
        _ => false,
    }
}


/// 2026-12-20 audit S13-186: at 520x380 (and 640x420) with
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
    markhor_appkit::scaled_window_min(f, (680, 1180), (500, 650))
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
    let quick_peek = matches!(args.get(1).map(|a| a.as_str()),
        Some("--quick-peek") | Some("--peek"));
    let arg = if quick_peek {
        args.get(2).map(PathBuf::from)
    } else {
        args.get(1).map(PathBuf::from)
    };
    // No file (apps grid) or a vanished file: open the
    // start screen, never exit silently.
    let missing = arg.as_ref().filter(|p| !p.exists()).cloned();
    let path = arg.filter(|p| p.exists()).unwrap_or_default();
    // Initial document loads through load_document below
    // (async PDF render); start empty here.
    let (files, is_pdf_doc, idx) = (Vec::new(), is_pdf(&path), 0);
    let doc_title = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "Preview".into());
    let doc_title = if quick_peek { format!("Quick Peek \u{2014} {}", doc_title) } else { doc_title };
    let (conn, win, w, h) = if quick_peek {
        markhor_appkit::open_window_sized("markhor-preview", &doc_title,
            "MARKHOR_QUICKPEEK_GEOMETRY", (240, 120, 720, 520), window_size())
    } else {
        markhor_appkit::open_window_sized("markhor-preview", &doc_title, "MARKHOR_PREVIEW_GEOMETRY", (160, 80, 860, 600), window_size())
    };
    let _ = conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().event_mask(
        EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION
            | EventMask::KEY_PRESS | EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY
            | EventMask::ENTER_WINDOW | EventMask::LEAVE_WINDOW));
    let theme = LiveTheme::new();
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let drop_target = markhor_appkit::xdnd::DropTarget::new(&conn, win);
    let pdf_state0 = String::new();
    let mut app = Preview {
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        conn,
        win,
        w,
        h,
        theme,
        hits: Hits::default(),
        prev_hits: Hits::default(),
        tracker: HoverTracker::new(),
        control_press: false,
        last_caret_draw: std::time::Instant::now(),
        files,
        is_pdf_doc,
        source: path.clone(),
        idx,
        zoom: 0.0,
        pan: (0.0, 0.0),
        dragging: None,
        surface_cache: std::collections::HashMap::new(),
        sidebar: !path.as_os_str().is_empty(),
        tool: 0,
        ops: std::collections::HashMap::new(),
        current_op: None,
        crop_rect: None,
        transform: (0.0, 0.0, 1.0),
        f_page: String::new(),
        f_page_c: 0,
        f_search: String::new(),
        f_search_c: 0,
        focus: 0,
        edit_anchor: None,
        search_hits: Vec::new(),
        search_hits_log: Vec::new(),
        search_active: false,
        search_query: String::new(),
        search_boxes: Vec::new(),
        pdf_state: pdf_state0,
        pdf_password: None,
        f_password: String::new(),
        f_password_c: 0,
        status: missing.map(|p| format!(
            "{} could not be found", p.display())).unwrap_or_default(),
        menu,
        clip,
        scene: markhor_render::scene::Scene::new(),
        hits_painted: false,
        side_scroll: 0,
        side_sb_drag: None,
        last_side_scroll: std::time::Instant::now(),
        side_log: String::new(),
        empty_log: String::new(),
        print_sheet: None,
        panel: None,
        drop_target,
        kind: doc_kind(&path),
        quick_peek,
        peek_files: Vec::new(),
        text_lines: Vec::new(),
        text_scroll: 0,
        loading: false,
        worker_rx: None,
        worker_tx: None,
        f_note: String::new(),
        f_note_c: 0,
        note_at: None,
        audio_child: None,
        audio_paused: false,
        audio_state: std::sync::Arc::new(std::sync::Mutex::new((0.0, 0.0))),
    };
    if !path.as_os_str().is_empty() {
        if quick_peek {
            // Siblings of every kind for arrow stepping.
            if let Some(dir) = path.parent() {
                let mut all: Vec<PathBuf> = std::fs::read_dir(dir)
                    .map(|rd| rd.flatten().map(|e| e.path())
                        .filter(|p| p.is_file()).collect())
                    .unwrap_or_default();
                all.sort();
                app.peek_files = all;
            }
        }
        app.load_document(path.clone());
    }
    // v0.0.168: an image opened deep in its sibling
    // list starts with its thumbnail revealed.
    app.side_scroll = thumb_reveal(app.idx, app.files.len(), (app.h - 88 - 34).max(0), 0);
    app.draw();
    // Item N5: publish the global-menu tree to the panel.
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![
            ("Open…".into(), "open-file".into()),
            ("-".into(), "-".into()),
            ("Save Annotated Copy".into(), "save-annotated".into()),
            ("Export as PDF".into(), "export-pdf".into()),
            ("Print".into(), "print".into()),
        ]),
        ("Edit".into(), vec![
            ("Cut".into(), "edit:cut".into()),
            ("Copy".into(), "edit:copy".into()),
            ("Paste".into(), "edit:paste".into()),
            ("-".into(), "-".into()),
            ("Select All".into(), "edit:select-all".into()),
            ("Find".into(), "field:search".into()),
        ]),
        ("View".into(), vec![
            ("Sidebar".into(), "sidebar".into()),
            ("Previous Page".into(), "prev".into()),
            ("Next Page".into(), "next".into()),
            ("-".into(), "-".into()),
            ("Zoom to Fit".into(), "zoom:fit".into()),
            ("Actual Size".into(), "zoom:100".into()),
            ("Zoom In".into(), "zoom:+".into()),
            ("Zoom Out".into(), "zoom:-".into()),
        ]),
        ("Tools".into(), vec![
            ("Annotate".into(), "tool:pen".into()),
            ("Highlight".into(), "tool:highlight".into()),
            ("Crop".into(), "tool:crop".into()),
            ("Note".into(), "tool:note".into()),
            ("Rotate Right".into(), "rotate".into()),
            ("Rotate Left".into(), "rotate-ccw".into()),
        ]),
        ("Help".into(), vec![("About Preview".into(), "about".into())]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!(
        "PREVIEW_READY file={} kind={} items={}",
        path.display(),
        kind_name(app.kind),
        app.files.len()
    );
    markhor_core::log("markhor-preview", "PREVIEW_READY");
    loop {
        app.poll_workers();
        if app.audio_child.is_some() && !app.audio_paused {
            app.draw();
        }
        if app.theme.poll() {
            { let (mw, mh) = window_min();
              markhor_appkit::set_size_hints(&app.conn, app.win, window_size());
              if app.w < mw || app.h < mh { let _ = app.conn.configure_window(app.win, &x11rb::protocol::xproto::ConfigureWindowAux::new().width(app.w.max(mw) as u32).height(app.h.max(mh) as u32)); } }
            app.icons.set_theme(&app.theme.theme.icon_theme.clone());
            app.draw();
        }
        // Caret blink: redraw at most every caret_blink_ms/2
        // while a field is focused (poll loop sleeps 20 ms).
        let blink = app.theme.metrics.caret_blink_ms;
        if app.focus != 0 && blink > 0 && app.last_caret_draw.elapsed() >= std::time::Duration::from_millis((blink / 2).max(1)) {
            app.last_caret_draw = std::time::Instant::now();
            app.draw();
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
                    app.status = if on { "Drop a file to open it".into() } else { String::new() };
                    println!("PREVIEW_XDND_HOVER on={}", on);
                    app.draw();
                }
                DropEvent::Dropped(paths) => {
                    if let Some(first) = paths.into_iter().next() {
                        println!("PREVIEW_XDND_DROPPED path={}", first.to_string_lossy());
                        app.panel = None;
                        app.load_document(first);
                    }
                    app.draw();
                }
                DropEvent::Failed => {
                    app.status = "That drop had no local files".into();
                    println!("PREVIEW_XDND_FINISHED success=false");
                    app.draw();
                }
            }
            let _ = app.conn.flush();
            continue;
        }
        if app.menu.is_open() {
            match app.menu.handle_event(&app.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    app.preview_menu_action(&a);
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
                if app.panel.is_some() && e.detail != 1 {
                    let m = app.theme.metrics.clone();
                    let (w, h) = (app.w, app.h);
                    let outcome = app.panel.as_mut().and_then(|p| p.press(
                        e.event_x as i32, e.event_y as i32, e.detail, w, h, &m));
                    app.panel_outcome(outcome);
                    let _ = app.conn.flush();
                    continue;
                }
                if e.detail == 4 || e.detail == 5 {
                    // v0.0.168: wheel over the sidebar
                    // scrolls the thumbnail strip only
                    // (3 thumbnail steps per notch via
                    // scroll_factor, clamped); wheel
                    // over the canvas keeps doing
                    // nothing, as before.
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    let side_w = app.theme.metrics.preview_sidebar_width.min(app.w);
                    if matches!(app.kind, DocKind::Text | DocKind::Folder | DocKind::Other)
                        && y >= 88 && y < app.h - 34 {
                        let delta = markhor_appkit::wheel_delta(e.detail, 3.0, app.theme.metrics.scroll_factor());
                        app.text_scroll = (app.text_scroll + delta).max(0);
                        app.draw();
                    } else if app.sidebar && x < side_w && y >= 88 && y < app.h - 34 {
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * THUMB_STEP as f64
                            * app.theme.metrics.scroll_factor()) as i32;
                        app.sidebar_scroll_by(delta);
                        app.draw();
                    }
                } else if e.detail == 3 {
                    if (e.event_y as i32) > 88 {
                        app.open_canvas_menu(e.root_x as i32, e.root_y as i32);
                    }
                } else if e.detail == 1 {
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    if app.panel.is_some() {
                        let m = app.theme.metrics.clone();
                        let (w, h) = (app.w, app.h);
                        let outcome = app.panel.as_mut()
                            .and_then(|p| p.press(x, y, e.detail, w, h, &m));
                        app.panel_outcome(outcome);
                        let _ = app.conn.flush();
                        continue;
                    }
                    if app.print_sheet.is_some() {
                        let outcome = app.print_sheet.as_mut()
                            .unwrap().press(x, y);
                        app.print_sheet_outcome(outcome);
                        let _ = app.conn.flush();
                        continue;
                    }
                    app.tracker.pointer = Some((x, y));
                    // v0.0.168: the sidebar scrollbar owns
                    // its gutter before thumbnail hits.
                    if app.sidebar_scrollbar_press(x, y) {
                        let _ = app.conn.flush();
                        continue;
                    }
                    if let Some(action) = app.hits.at(x, y) {
                        if action.starts_with("goto:") {
                            // Sidebar selection stays on press.
                            app.act(&action);
                        } else {
                            if !action.starts_with("field:") { app.tracker.focused = None; }
                            app.control_press = app.tracker.on_press(&app.hits, x, y);
                            if app.control_press { app.draw(); }
                        }
                    } else if y > 88 {
                        app.focus = 0;
                        app.tracker.focused = None;
                        match app.tool {
                            1 => {
                                let p = app.to_image(x, y);
                                app.current_op = Some(DrawOp::Pen(vec![p]));
                            }
                            2 => {
                                let (ix, iy) = app.to_image(x, y);
                                app.current_op = Some(DrawOp::Highlight(ix, iy, 0.0, 0.0));
                                app.dragging = Some((x, y, ix, iy));
                            }
                            3 => {
                                let (ix, iy) = app.to_image(x, y);
                                app.crop_rect = Some((ix, iy, 0.0, 0.0));
                                app.dragging = Some((x, y, ix, iy));
                            }
                            4 => {
                                let p = app.to_image(x, y);
                                app.note_at = Some(p);
                                app.focus = 4;
                                app.tracker.focused = Some("field:note".into());
                                app.draw();
                            }
                            _ => app.dragging = Some((x, y, app.pan.0, app.pan.1)),
                        }
                    }
                }
            }
            Event::MotionNotify(e) => {
                // v0.0.168 sidebar thumb drag: 1:1 along
                // the travel, grab offset preserved.
                if let Some((grab, ty, th, thumb_h, max_off)) = app.side_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, ty, th, thumb_h, max_off);
                    if next != app.side_scroll {
                        app.side_scroll = next;
                        app.last_side_scroll = std::time::Instant::now();
                        println!("PREVIEW_SIDE_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                    let _ = app.conn.flush();
                    continue;
                }
                let (x, y) = (e.event_x as i32, e.event_y as i32);
                let hover_changed = app.tracker.on_motion(&app.hits, x, y);
                app.tracker.apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                if hover_changed && app.dragging.is_none() && app.current_op.is_none() {
                    app.draw();
                }
                let img_pt = app.to_image(x, y);
                match app.tool {
                    1 => {
                        if let Some(DrawOp::Pen(pts)) = &mut app.current_op {
                            pts.push(img_pt);
                            app.draw();
                        }
                    }
                    2 => {
                        if let (Some(DrawOp::Highlight(hx, hy, hw, hh)), Some((_, _, sx, sy))) = (&mut app.current_op, app.dragging) {
                            let (ix, iy) = img_pt;
                            *hx = sx.min(ix);
                            *hy = sy.min(iy);
                            *hw = (ix - sx).abs();
                            *hh = (iy - sy).abs();
                            app.draw();
                        }
                    }
                    3 => {
                        if let (Some((cx, cy, cw, ch)), Some((_, _, sx, sy))) = (&mut app.crop_rect, app.dragging) {
                            let (ix, iy) = img_pt;
                            *cx = sx;
                            *cy = sy;
                            *cw = ix - sx;
                            *ch = iy - sy;
                            app.draw();
                        }
                    }
                    _ => {
                        if let Some((sx, sy, px, py)) = app.dragging {
                            app.pan = (px + (x - sx) as f64, py + (y - sy) as f64);
                            app.draw();
                        }
                    }
                }
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 && app.side_sb_drag.take().is_some() {
                    let g = app.sidebar_geom_now();
                    println!("PREVIEW_SIDE_SB_DRAG_END offset={} max={}",
                        app.side_scroll.clamp(0, g.max_off), g.max_off);
                    app.draw();
                    let _ = app.conn.flush();
                    continue;
                }
                if e.detail == 1 && app.control_press {
                    app.control_press = false;
                    if let Some(action) = app.tracker.on_release(&app.hits, e.event_x as i32, e.event_y as i32) {
                        println!("CONTROL_ACTIVATE app=preview action={}", action);
                        app.act(&action);
                    } else {
                        app.draw();
                    }
                    let _ = app.conn.flush();
                    continue;
                }
                if let Some(op) = app.current_op.take() {
                    let keep = match &op {
                        DrawOp::Pen(pts) => pts.len() > 1,
                        DrawOp::Highlight(_, _, w, h) => *w > 4.0 && *h > 4.0,
                        DrawOp::Note(_, _, t) => !t.is_empty(),
                    };
                    if keep {
                        app.ops.entry(app.idx).or_default().push(op);
                        println!("PREVIEW_ANNOTATE_OP page={}", app.idx + 1);
                    }
                }
                if app.tool == 3 && app.crop_rect.map(|(_, _, w, h)| w.abs() > 4.0 && h.abs() > 4.0).unwrap_or(false) {
                    app.act("crop:apply");
                }
                app.dragging = None;
                app.draw();
            }
            Event::LeaveNotify(e) => {
                if e.event == app.win && app.tracker.on_leave() { app.draw(); }
            }
            Event::KeyPress(e) => app.key(e.detail, u16::from(e.state)),
            _ => {}
        }
        let _ = app.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::{doc_kind, natural_cmp, export_pdf_target, folder_summary, info_line, pane_w, parse_bbox_boxes, preview_empty_geom, row1_geom, row2_geom, search_hits_max_w, text_search, thumb_geom, thumb_reveal, DocKind};

    #[test]
    fn r137_sibling_natural_order() {
        use std::cmp::Ordering::*;
        assert_eq!(natural_cmp("img2.png", "img10.png"), Less);
        assert_eq!(natural_cmp("IMG2.png", "img10.png"), Less);
        assert_eq!(natural_cmp("a.png", "b.png"), Less);
    }

    #[test]
    fn export_target_never_the_source_or_an_existing_file() {
        // S13-181 data loss: a PDF in ~/Documents exported
        // onto itself and was truncated to 0 bytes.
        let dir = std::env::temp_dir().join(format!("markhor-preview-export-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let src = dir.join("audit-12.pdf");
        std::fs::write(&src, b"%PDF-1.4 real bytes").unwrap();
        let t = export_pdf_target(&dir, "audit-12", &src);
        assert_ne!(t, src);
        assert_eq!(t.file_name().unwrap(), "audit-12 exported.pdf");
        std::fs::write(&t, b"x").unwrap();
        let t2 = export_pdf_target(&dir, "audit-12", &src);
        assert_eq!(t2.file_name().unwrap(), "audit-12 exported 2.pdf");
        // A source elsewhere with a free name keeps it.
        let other = dir.join("elsewhere.png");
        assert_eq!(export_pdf_target(&dir, "photo", &other).file_name().unwrap(), "photo.pdf");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bbox_boxes_are_page_fractions() {
        let xml = "<page width=\"612.000000\" height=\"792.000000\">\n<word xMin=\"61.2\" yMin=\"79.2\" xMax=\"122.4\" yMax=\"95.04\">needleword</word>\n<word xMin=\"10\" yMin=\"10\" xMax=\"20\" yMax=\"20\">other</word>\n</page>\n<page width=\"612\" height=\"792\">\n<word xMin=\"306\" yMin=\"396\" xMax=\"367.2\" yMax=\"411.84\">Needleword,</word>";
        let b = parse_bbox_boxes(xml, &["needleword".to_string()]);
        assert_eq!(b.len(), 2);
        assert_eq!(b[0].0, 1);
        assert!((b[0].1 - 0.1).abs() < 0.001 && (b[0].2 - 0.1).abs() < 0.001);
        assert_eq!(b[1].0, 2);
        assert!((b[1].1 - 0.5).abs() < 0.001);
    }

    #[test]
    fn search_hits_bound_geometry() {
        // Hits line at x=330, spacing_sm=8: it
        // ellipsises into the width before the tool
        // row, ending 8 before Annotate.
        assert_eq!(search_hits_max_w(330, 418, 8), 80.0);
        assert_eq!(330.0 + search_hits_max_w(330, 418, 8), 410.0);
        // Wide window, tool row further right: more room.
        assert_eq!(search_hits_max_w(330, 798, 8), 460.0);
        assert_eq!(330.0 + search_hits_max_w(330, 798, 8), 790.0);
        // Degenerate widths clamp at zero, never negative.
        assert_eq!(search_hits_max_w(330, 338, 8), 0.0);
        assert_eq!(search_hits_max_w(330, 200, 8), 0.0);
    }

#[test]
    fn preview_empty_and_toolbar_geometry() {
        let m = markhor_theme::Metrics::default();
        // Default 860, sidebar shown: exact old
        // centre/box (canvas 150..860, cx 505).
        let g = preview_empty_geom(860, true, &m);
        assert_eq!((g.side_w, g.canvas_x, g.canvas_w, g.cx, g.w),
                   (150, 150, 710, 505, 600));
        // Narrow 700, sidebar shown: pane-bounded.
        let g = preview_empty_geom(700, true, &m);
        assert_eq!((g.side_w, g.canvas_x, g.canvas_w, g.cx, g.w),
                   (150, 150, 550, 425, 550));
        // Sidebar hidden at 700: 600 box exact.
        let g = preview_empty_geom(700, false, &m);
        assert_eq!((g.side_w, g.canvas_x, g.canvas_w, g.cx, g.w),
                   (0, 0, 700, 350, 600));
        // Row 1 exact at 860, bounded clear of the
        // left block at narrow 700.
        let r = row1_geom(860, &m);
        assert_eq!(r.xs, vec![440, 498, 566, 612, 664, 756, 806]);
        assert_eq!(r.ws, vec![52, 62, 40, 40, 84, 44, 44]);
        assert_eq!((r.name_w, r.field_x, r.field_w, r.of_x),
                   (240, 264, 64, 334));
        let r = row1_geom(700, &m);
        assert_eq!(r.xs[0], 386);
        assert_eq!(r.xs[6] + r.ws[6], 690);
        assert!(r.ws.iter().all(|&x| x > 0));
        // Row 2 exact with measured widths at 860,
        // bounded clear of Search at narrow 700.
        // Seven tools now (Note added Phase 5): row
        // shrinks to fit clear of Search, ends at w-10.
        let natural = [95, 95, 60, 60, 36, 36, 130];
        let r = row2_geom(860, &natural, &m);
        assert_eq!(r.xs.len(), 7);
        assert!(r.xs[0] >= 328, "{r:?}");
        assert_eq!(r.xs[6] + r.ws[6], 844);
        assert_eq!((r.field_w, r.search_x, r.search_w), (220, 244, 76));
        let r = row2_geom(700, &natural, &m);
        assert_eq!(r.xs[6] + r.ws[6], 684);
        assert!(r.ws.iter().all(|&x| x > 0));
        // Invariant sweep: empty box inside the
        // canvas, toolbar rows inside the window
        // and clear of their left blocks.
        for w in (0..=1200).step_by(7) {
            for sidebar in [true, false] {
                let g = preview_empty_geom(w, sidebar, &m);
                assert!(g.w >= 0 && g.w <= g.canvas_w, "{w} {g:?}");
                assert!(g.cx - g.w / 2 >= g.canvas_x, "{w} {g:?}");
                assert!(g.cx + g.w / 2 <= g.canvas_x + g.canvas_w,
                        "{w} {g:?}");
            }
            let r = row1_geom(w, &m);
            assert!(r.ws.iter().all(|&x| x >= 0), "{w} {r:?}");
            if w >= 500 {
                assert!(r.xs[0] >= r.of_x + 44, "{w} {r:?}");
                assert_eq!(r.xs[6] + r.ws[6], w - 10, "{w} {r:?}");
            }
            let r = row2_geom(w, &natural, &m);
            assert!(r.ws.iter().all(|&x| x >= 0), "{w} {r:?}");
            if w >= 500 {
                assert!(r.xs[0] >= r.search_x + r.search_w, "{w} {r:?}");
                assert_eq!(r.xs[6] + r.ws[6], w - 16, "{w} {r:?}");
            }
            assert_eq!(pane_w(w, 32), (w - 32).max(0));
        }
        // Scrollbar track inside a tiny sidebar.
        assert_eq!(thumb_geom(150, 88, 450, 12, 0).track_x, 140);
        assert_eq!(thumb_geom(8, 88, 450, 12, 0).track_x, 0);
        assert_eq!(thumb_geom(0, 88, 450, 12, 0).track_x, 0);
    }

    #[test]
    fn thumb_sidebar_scroll_geometry() {
        // 12 pages at client h 572 (area 88..538,
        // view 450): content overflows, thumb inside
        // the track, bottom-aligned at max offset.
        let g = thumb_geom(150, 88, 450, 12, 0);
        assert_eq!(g.content_h, 1348);
        assert_eq!(g.max_off, 898);
        assert_eq!(g.thumb_y, 88);
        assert!(g.thumb_h >= 28 && g.thumb_h < 450);
        let end = thumb_geom(150, 88, 450, 12, 898);
        assert_eq!(end.thumb_y + end.thumb_h, 88 + 450);
        // Offsets clamp for the thumb.
        assert_eq!(thumb_geom(150, 88, 450, 12, 9999).thumb_y, end.thumb_y);
        assert_eq!(thumb_geom(150, 88, 450, 12, -50).thumb_y, 88);
        // Fits (3 pages): no overflow, no thumb,
        // default geometry unchanged. (4 pages
        // overflow by the 2 px of bottom padding.)
        assert_eq!(thumb_geom(150, 88, 450, 4, 0).max_off, 2);
        let fit = thumb_geom(150, 88, 450, 3, 0);
        assert_eq!(fit.max_off, 0);
        assert_eq!(fit.thumb_h, 0);
        assert_eq!(thumb_geom(150, 88, 450, 0, 0).content_h, 0);
        // Shared drag/track math reaches both ends.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 10, 88, 450, g.thumb_h, 898), 898);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 10, 88, 450, g.thumb_h, 898), 0);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(530, 88, 450, 0, 898, 450, false), 450);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(95, 88, 450, 898, 898, 450, false), 448);
    }

    #[test]
    fn thumb_reveal_clamp() {
        // Page 12 (idx 11) from the top: revealed at
        // max offset, card fully inside the viewport.
        assert_eq!(thumb_reveal(11, 12, 450, 0), 898);
        // Page 1 from the bottom: back to 0.
        assert_eq!(thumb_reveal(0, 12, 450, 898), 0);
        // Already visible: offset unchanged.
        assert_eq!(thumb_reveal(2, 12, 450, 0), 0);
        assert_eq!(thumb_reveal(5, 12, 450, 300), 300);
        // Just past the fold: minimum scroll.
        let off = thumb_reveal(4, 12, 450, 0);
        assert!(off > 0 && off < 224, "{off}");
        // Fits: always 0.
        assert_eq!(thumb_reveal(2, 3, 450, 0), 0);
    }

    #[test]
    fn page_render_path_padded_suffixes() {
        // pdftoppm pads to the page-count width:
        // a 12-page PDF renders "-01.png" .. "-12.png",
        // which the old "-1.png" probe never found.
        let dir = std::env::temp_dir().join(format!("markhor-preview-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("abc-01.png"), b"x").unwrap();
        std::fs::write(dir.join("abc-12.png"), b"x").unwrap();
        std::fs::write(dir.join("def-001.png"), b"x").unwrap();
        std::fs::write(dir.join("123-1.png"), b"x").unwrap();
        assert_eq!(super::page_render_path(&dir, 0xabc, 1), Some(dir.join("abc-01.png")));
        assert_eq!(super::page_render_path(&dir, 0xabc, 12), Some(dir.join("abc-12.png")));
        assert_eq!(super::page_render_path(&dir, 0xdef, 1), Some(dir.join("def-001.png")));
        assert_eq!(super::page_render_path(&dir, 0x123, 1), Some(dir.join("123-1.png")));
        assert_eq!(super::page_render_path(&dir, 0x9, 1), None);
        assert_eq!(super::page_render_path(&dir, 0xabc, 2), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn document_info_line() {
        assert_eq!(
            info_line(2, 12, true, Some((2480, 3508)), 0.87, 0.0, 1_234_567),
            "Page 3 of 12 \u{00b7} 2,480 \u{00d7} 3,508 px \u{00b7} 87% (Fit) \u{00b7} 1.2 MB"
        );
        assert_eq!(
            info_line(0, 1, false, Some((800, 600)), 1.0, 1.0, 45_000),
            "Image \u{00b7} 800 \u{00d7} 600 px \u{00b7} 100% (Actual Size) \u{00b7} 45 KB"
        );
        assert_eq!(
            info_line(1, 5, false, None, 2.5, 2.5, 0),
            "Image 2 of 5 \u{00b7} 250%"
        );
        assert_eq!(info_line(0, 0, true, None, 0.0, 0.0, 0), "");
    }
    #[test]
    fn doc_kinds_and_text_search() {
        use std::path::PathBuf;
        assert_eq!(doc_kind(&PathBuf::from("/x/a.pdf")), DocKind::Pdf);
        assert_eq!(doc_kind(&PathBuf::from("/x/a.JPG")), DocKind::Image);
        assert_eq!(doc_kind(&PathBuf::from("/x/notes.md")), DocKind::Text);
        assert_eq!(doc_kind(&PathBuf::from("/x/song.flac")), DocKind::Audio);
        assert_eq!(doc_kind(&PathBuf::from("/x/clip.mkv")), DocKind::Video);
        assert_eq!(doc_kind(&PathBuf::from("/x/blob.bin")), DocKind::Other);
        assert_eq!(doc_kind(&std::env::temp_dir()), DocKind::Folder);
        let lines: Vec<String> = ["Hello world", "nothing", "say HELLO again"]
            .iter().map(|s| s.to_string()).collect();
        assert_eq!(text_search(&lines, "hello"), vec![1, 3]);
        assert!(text_search(&lines, "").is_empty());
        assert!(text_search(&lines, "zzz").is_empty());
        let summary = folder_summary(&std::env::temp_dir());
        assert!(summary[0].contains("file"), "{summary:?}"); // singular "1 file" is valid too
    }

}
