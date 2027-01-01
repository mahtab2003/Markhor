// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-notes — Notes for Markhor (v0.0.17 F2-A).
//!
//! Real notes as Markdown files under ~/.local/share/markhor/notes/.
//! Folders are subdirectories and may nest to any depth (a note's
//! relpath is e.g. "Work/Projects/idea.md"); Recently Deleted is
//! the hidden `.trash` subdirectory; pin state, creation times
//! and the sort order live in `.markhor-meta.json` beside them
//! (compatible extension: pre-v0.0.17 notes at the root keep
//! working untouched, and
//! Moonlight still indexes the tree). Formatting is Markdown —
//! **bold**, *italic*, #/##/### headings, "- " bullets,
//! "- [ ]" checklists, pipe tables ("| a | b |" plus a
//! "|---|---|" separator row, rendered as a real grid) and
//! image lines ("![alt](path)", local path absolute or
//! relative to the note's folder / the notes dir, rendered
//! inline with the alt text as caption) — stored in the file
//! and rendered styled (markers hidden). Editing autosaves
//! (debounced). Table cells and image lines are edited as
//! their raw Markdown line; clicking one places the cursor
//! in that line (by column for tables).
//!
//! Headless hooks (proof scripts): `--list` prints
//! "relpath | title | pinned" lines; `--export <path> [substr]`
//! exports the first note whose relpath/title contains substr
//! (.txt strips Markdown markers, .md is verbatim).

mod common;

use std::path::PathBuf;
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

use common::{draw_dialog, shortcut_letter, Dialog, Field};
use markhor_appkit::{decode_key, Hits, Key};
use markhor_theme::LiveTheme;

/// Editor line height (v0.0.31 T8): ~1.45x the body font size
/// so lines/paragraphs breathe (was a flat 21px regardless
/// of font size, and blank lines added no extra paragraph
/// gap at all). Uses the line_height_factor token, floored
/// at 1.45 for prose.
fn line_h(m: &markhor_theme::Metrics) -> f64 {
    // Editor prose breathes more than list rows: at least
    // 1.45x, or the theme's line_height_factor if larger.
    (m.font_size + 1.0) * m.line_height_factor.max(1.45)
}

/// Extra gap a blank (paragraph-separating) line adds beyond
/// one line height: the paragraph_spacing token (8px default)
/// plus a little, since a blank line in Notes is a paragraph
/// break, not just stacked info lines.
fn paragraph_gap(m: &markhor_theme::Metrics) -> f64 {
    m.paragraph_spacing.max(0) as f64 + 4.0
}
const HEADING_GAP: f64 = 6.0;

/// Cumulative y offset of each display line (v0.0.31 T8).
/// Shared by drawing and click hit-testing so the two can
/// never disagree about where a line sits. Table rows get
/// `table_row_h`, the separator row zero height (it is not
/// drawn), and image lines the scaled image height plus
/// caption/gap (or one placeholder line when the file is
/// missing) — so clicks below a table/image still land on
/// the right line. `ew` is the editor text width; image
/// dimensions come through `cache` (decoded once per
/// path+mtime, never per frame).
fn line_offsets(
    lines: &[(usize, String)],
    text: &str,
    m: &markhor_theme::Metrics,
    ew: f64,
    note_dir: &std::path::Path,
    notes_root: &std::path::Path,
    cache: &mut ImageCache,
) -> Vec<f64> {
    let lh = line_h(m);
    let kinds = classify_display(lines, text);
    let mut out = Vec::with_capacity(lines.len());
    let mut y = 0.0;
    for (i, (start, line)) in lines.iter().enumerate() {
        out.push(y);
        let at_start = *start == 0 || text.as_bytes().get(start - 1) == Some(&b'\n');
        y += match &kinds[i] {
            LineKind::TableSeparator => 0.0,
            LineKind::TableHeader { last, .. } | LineKind::TableRow { last, .. } => {
                table_row_h(m) + if *last { m.paragraph_spacing.max(0) as f64 } else { 0.0 }
            }
            LineKind::Image { alt, path } => {
                let resolved = resolve_image_path(path, note_dir, notes_root);
                image_block_h(cache.dims(&resolved), alt, ew, m)
            }
            LineKind::Normal => {
                if i == 0 {
                    // Title line (font+5 bold) plus breathing room.
                    (m.font_size + 5.0) * 1.45 + 8.0
                } else if line.trim().is_empty() {
                    lh + paragraph_gap(m)
                } else if at_start
                    && (line.starts_with("# ")
                        || line.starts_with("## ")
                        || line.starts_with("### "))
                {
                    lh + HEADING_GAP
                } else {
                    lh
                }
            }
        };
    }
    out
}

/// Classify display lines (from `wrap_lines`) by block kind.
/// Only lines at a logical-line start can open a table/image
/// block, so a wrapped prose continuation that happens to
/// start with '|' never becomes a table.
fn classify_display(lines: &[(usize, String)], text: &str) -> Vec<LineKind> {
    let input: Vec<(&str, bool)> = lines
        .iter()
        .map(|(start, line)| {
            (
                line.as_str(),
                *start == 0 || text.as_bytes().get(start - 1) == Some(&b'\n'),
            )
        })
        .collect();
    classify_lines(&input)
}

// ---- tables & images (Markdown blocks) ----

#[derive(Clone, Copy, Debug, PartialEq)]
enum Align {
    Left,
    Center,
    Right,
}

/// One table cell: display text (trimmed, `\|` unescaped)
/// plus the byte range of the trimmed content in the raw
/// line, so click/caret mapping can address the raw text.
#[derive(Clone, Debug, PartialEq)]
struct TableCell {
    text: String,
    start: usize,
    end: usize,
}

/// Split a Markdown table row into cells. Outer pipes are
/// optional ("a | b" works) but a single cell needs both
/// ("| a |"); `\|` is a literal pipe inside a cell. Returns
/// None when the line has no pipe at all — callers treat
/// that (and any malformed row) as plain text.
fn parse_table_row(line: &str) -> Option<Vec<TableCell>> {
    if !line.contains('|') {
        return None;
    }
    let bytes = line.as_bytes();
    let mut parts: Vec<(usize, usize)> = Vec::new();
    let mut seg_start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'\\' && bytes.get(i + 1) == Some(&b'|') {
            i += 2;
            continue;
        }
        if bytes[i] == b'|' {
            parts.push((seg_start, i));
            seg_start = i + 1;
        }
        i += 1;
    }
    parts.push((seg_start, line.len()));
    // Drop the empty edge segments left by outer pipes.
    if parts.len() > 1
        && line[parts[0].0..parts[0].1].trim().is_empty()
        && line.trim_start().starts_with('|')
    {
        parts.remove(0);
    }
    if parts.len() > 1 {
        let last = *parts.last().unwrap();
        let trimmed = line.trim_end();
        if line[last.0..last.1].trim().is_empty()
            && trimmed.ends_with('|')
            && !trimmed.ends_with("\\|")
        {
            parts.pop();
        }
    }
    if parts.is_empty() {
        return None;
    }
    let t = line.trim();
    if parts.len() == 1 && !(t.starts_with('|') && t.ends_with('|') && t.len() > 1) {
        return None;
    }
    Some(
        parts
            .into_iter()
            .map(|(s, e)| {
                let raw = &line[s..e];
                let lead = raw.len() - raw.trim_start().len();
                let cell = raw.trim();
                TableCell {
                    text: cell.replace("\\|", "|"),
                    start: s + lead,
                    end: s + lead + cell.len(),
                }
            })
            .collect(),
    )
}

/// A separator row ("| --- | :---: | ---: |"): every cell is
/// dashes with optional alignment colons. Returns the
/// per-column alignment, or None for any other row.
fn parse_separator_row(line: &str) -> Option<Vec<Align>> {
    let cells = parse_table_row(line)?;
    let mut out = Vec::with_capacity(cells.len());
    for cell in &cells {
        let s = cell.text.trim();
        let left = s.starts_with(':');
        let right = s.len() > 1 && s.ends_with(':');
        let core = s.trim_matches(':');
        if core.is_empty() || !core.chars().all(|c| c == '-') {
            return None;
        }
        out.push(match (left, right) {
            (true, true) => Align::Center,
            (false, true) => Align::Right,
            _ => Align::Left,
        });
    }
    Some(out)
}

/// An image line: the whole (trimmed) line is
/// `![alt](path)`, `![alt](<path with spaces>)`, optionally
/// followed by a quoted title. Anything else on the line
/// makes it plain text, not an image.
fn parse_image_line(line: &str) -> Option<(String, String)> {
    let rest = line.trim().strip_prefix("![")?;
    let close = rest.find("](")?;
    let alt = &rest[..close];
    let inner = rest[close + 2..].strip_suffix(')')?.trim();
    let path = if let Some(angle) = inner.strip_prefix('<') {
        let end = angle.find('>')?;
        let tail = angle[end + 1..].trim();
        if !tail.is_empty() && !(tail.starts_with('"') && tail.ends_with('"') && tail.len() >= 2) {
            return None;
        }
        &angle[..end]
    } else {
        let mut split = inner.splitn(2, char::is_whitespace);
        let p = split.next()?;
        if let Some(title) = split.next() {
            let title = title.trim();
            if !(title.starts_with('"') && title.ends_with('"') && title.len() >= 2) {
                return None;
            }
        }
        p
    };
    if path.is_empty() {
        None
    } else {
        Some((alt.to_string(), path.to_string()))
    }
}

/// What a display/logical line renders as. `last` marks the
/// final row of a table (it carries the paragraph gap after
/// the block); `zebra` alternates body-row fills.
#[derive(Clone, Debug, PartialEq)]
enum LineKind {
    Normal,
    Image { alt: String, path: String },
    TableHeader { aligns: Vec<Align>, last: bool },
    TableSeparator,
    TableRow { aligns: Vec<Align>, zebra: bool, last: bool },
}

/// Classify lines into blocks. Input is (line, at_logical_start).
/// Line 0 is the note title and never opens a block. A table
/// needs a header row immediately followed by a separator row
/// with the same cell count; body rows follow until a blank
/// or non-row line. Anything malformed stays Normal (plain
/// text) — a lone "| a | b |" or a separator without a header
/// renders exactly as typed.
fn classify_lines(lines: &[(&str, bool)]) -> Vec<LineKind> {
    let mut kinds = vec![LineKind::Normal; lines.len()];
    let mut i = 1usize;
    while i < lines.len() {
        if !lines[i].1 {
            i += 1;
            continue;
        }
        if let Some((alt, path)) = parse_image_line(lines[i].0) {
            kinds[i] = LineKind::Image { alt, path };
            i += 1;
            continue;
        }
        if i + 1 < lines.len() && lines[i + 1].1 {
            if let (Some(header), Some(aligns)) = (
                parse_table_row(lines[i].0),
                parse_separator_row(lines[i + 1].0),
            ) {
                if header.len() == aligns.len() && parse_separator_row(lines[i].0).is_none() {
                    let mut rows = Vec::new();
                    let mut j = i + 2;
                    while j < lines.len()
                        && lines[j].1
                        && parse_table_row(lines[j].0).is_some()
                        && parse_separator_row(lines[j].0).is_none()
                    {
                        rows.push(j);
                        j += 1;
                    }
                    kinds[i] = LineKind::TableHeader {
                        aligns: aligns.clone(),
                        last: rows.is_empty(),
                    };
                    kinds[i + 1] = LineKind::TableSeparator;
                    for (idx, &r) in rows.iter().enumerate() {
                        kinds[r] = LineKind::TableRow {
                            aligns: aligns.clone(),
                            zebra: idx % 2 == 1,
                            last: idx + 1 == rows.len(),
                        };
                    }
                    i = j;
                    continue;
                }
            }
        }
        i += 1;
    }
    kinds
}

/// Table row height: one editor line plus the row_padding_y
/// token above and below.
fn table_row_h(m: &markhor_theme::Metrics) -> f64 {
    line_h(m) + 2.0 * m.row_padding_y.max(0) as f64
}

/// Caption (image alt text) line height, from the caption
/// font token at the editor's prose line factor.
fn caption_h(m: &markhor_theme::Metrics) -> f64 {
    (m.caption_font_size + 1.0) * m.line_height_factor.max(1.45)
}

/// Inline image height cap: sixteen prose lines (~280px at
/// the 11pt base), so a tall photo never swallows the note.
fn image_max_h(m: &markhor_theme::Metrics) -> f64 {
    line_h(m) * 16.0
}

/// Display size of an image: scaled to the editor width,
/// height capped by `image_max_h` (aspect kept either way).
fn image_display_size(iw: f64, ih: f64, ew: f64, m: &markhor_theme::Metrics) -> (f64, f64) {
    if iw <= 0.0 || ih <= 0.0 || ew <= 0.0 {
        return (0.0, 0.0);
    }
    let scale = (ew / iw).min(image_max_h(m) / ih);
    (iw * scale, ih * scale)
}

/// Height an image line occupies: image + caption (when alt
/// text is present) + paragraph gap; a missing/unreadable
/// file is one placeholder line + gap.
fn image_block_h(dims: Option<(f64, f64)>, alt: &str, ew: f64, m: &markhor_theme::Metrics) -> f64 {
    let gap = m.paragraph_spacing.max(0) as f64;
    match dims {
        Some((iw, ih)) => {
            let (_, dh) = image_display_size(iw, ih, ew, m);
            dh + if alt.trim().is_empty() { 0.0 } else { caption_h(m) } + gap
        }
        None => line_h(m) + gap,
    }
}

/// Resolve an image path from the Markdown: `~/` expands to
/// home, absolute paths stand, relative paths try the note's
/// own folder first, then the notes dir root.
fn resolve_image_path(
    path: &str,
    note_dir: &std::path::Path,
    notes_root: &std::path::Path,
) -> PathBuf {
    if let Some(rest) = path.strip_prefix("~/") {
        return markhor_core::home_dir().join(rest);
    }
    let p = PathBuf::from(path);
    if p.is_absolute() {
        return p;
    }
    let in_note = note_dir.join(&p);
    if in_note.exists() {
        return in_note;
    }
    let in_root = notes_root.join(&p);
    if in_root.exists() {
        return in_root;
    }
    in_note
}

/// Decoded-image cache keyed by resolved path + (mtime, size),
/// so redraws never re-decode and an edited/replaced file is
/// picked up. Misses are cached too (keyed the same way, so a
/// file that appears later still loads). Bounded to a handful
/// of surfaces; oldest evicted first. Decoding itself is
/// markhor-appkit's loader (PNG directly, JPEG/etc. via its cached
/// conversion), bounded to 2048px like Preview.
struct ImageCache {
    map: std::collections::HashMap<PathBuf, (u128, u64, Option<cairo::ImageSurface>)>,
    order: std::collections::VecDeque<PathBuf>,
}

impl ImageCache {
    fn new() -> ImageCache {
        ImageCache {
            map: std::collections::HashMap::new(),
            order: std::collections::VecDeque::new(),
        }
    }

    fn get(&mut self, path: &std::path::Path) -> Option<cairo::ImageSurface> {
        let meta = std::fs::metadata(path).ok();
        let mtime = meta
            .as_ref()
            .and_then(|md| md.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let size = meta.as_ref().map(|md| md.len()).unwrap_or(0);
        if let Some((mt, sz, surf)) = self.map.get(path) {
            if *mt == mtime && *sz == size {
                return surf.clone();
            }
        }
        let surf = if meta.is_some() {
            markhor_appkit::load_image_cached(path, 2048)
        } else {
            None
        };
        if !self.map.contains_key(path) {
            self.order.push_back(path.to_path_buf());
            while self.order.len() > 8 {
                if let Some(old) = self.order.pop_front() {
                    self.map.remove(&old);
                }
            }
        }
        self.map
            .insert(path.to_path_buf(), (mtime, size, surf.clone()));
        surf
    }

    fn dims(&mut self, path: &std::path::Path) -> Option<(f64, f64)> {
        self.get(path)
            .map(|s| (s.width() as f64, s.height() as f64))
    }
}

/// Column widths from cell content (header measured semibold,
/// body normal, inline markers hidden), each cell padded by
/// row_padding_x on both sides. When the table is wider than
/// the editor, columns shrink proportionally to fit exactly.
fn table_column_widths(
    ctx: &cairo::Context,
    rows: &[Vec<TableCell>],
    ew: f64,
    m: &markhor_theme::Metrics,
) -> Vec<f64> {
    let n = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    let pad = m.row_padding_x.max(0) as f64;
    let mut widths = vec![2.0 * pad + m.font_size; n];
    for (ri, row) in rows.iter().enumerate() {
        let weight = if ri == 0 {
            markhor_render::Weight::Semibold
        } else {
            markhor_render::Weight::Normal
        };
        for (ci, cell) in row.iter().enumerate() {
            let (tw, _) = markhor_render::text_size(
                ctx,
                &m.font_family,
                m.font_size + 1.0,
                weight,
                &display_text(&cell.text),
            );
            widths[ci] = widths[ci].max(tw + 2.0 * pad);
        }
    }
    let total: f64 = widths.iter().sum();
    if total > ew && total > 0.0 {
        for w in widths.iter_mut() {
            *w *= ew / total;
        }
    }
    widths
}

/// Per-line column widths for every table block in the note,
/// keyed by display-line index (header and body rows share
/// one width set). Shared by drawing and click mapping.
fn table_widths_by_line(
    ctx: &cairo::Context,
    lines: &[(usize, String)],
    kinds: &[LineKind],
    ew: f64,
    m: &markhor_theme::Metrics,
) -> std::collections::HashMap<usize, Vec<f64>> {
    let mut out = std::collections::HashMap::new();
    let mut i = 0usize;
    while i < lines.len() {
        if matches!(kinds[i], LineKind::TableHeader { .. }) {
            let mut idxs = vec![i];
            let mut j = i + 2;
            while j < lines.len() && matches!(kinds[j], LineKind::TableRow { .. }) {
                idxs.push(j);
                j += 1;
            }
            let rows: Vec<Vec<TableCell>> = idxs
                .iter()
                .map(|&k| parse_table_row(&lines[k].1).unwrap_or_default())
                .collect();
            let widths = table_column_widths(ctx, &rows, ew, m);
            for k in idxs {
                out.insert(k, widths.clone());
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// X of cell text inside its column, honouring alignment and
/// the row_padding_x inset; over-wide text pins to the left
/// inset and clips at the column edge.
fn cell_text_x(cx: f64, col_w: f64, text_w: f64, align: Align, pad: f64) -> f64 {
    let lo = cx + pad.min(col_w / 2.0);
    let want = match align {
        Align::Left => cx + pad,
        Align::Center => cx + (col_w - text_w) / 2.0,
        Align::Right => cx + col_w - pad - text_w,
    };
    want.max(lo).min((cx + col_w - pad).max(lo))
}

const TRASH: &str = ".trash";

#[derive(Clone)]
struct NoteMeta {
    rel: String, // "Work/Projects/name.md", "Folder/name.md" or "name.md"
    title: String,
    preview: String,
    body_lower: String,
    mtime: u64,
    created: u64,
    pinned: bool,
}

impl NoteMeta {
    /// Full parent folder path ("Work/Projects"), or None at root.
    fn folder(&self) -> Option<&str> {
        folder_of_rel(&self.rel)
    }
}

/// Parent folder path of a note relpath: "Work/Projects/idea.md"
/// -> Some("Work/Projects"); a root note -> None.
fn folder_of_rel(rel: &str) -> Option<&str> {
    rel.rsplit_once('/')
        .map(|(f, _)| f)
        .filter(|f| !f.is_empty())
}

/// Last component of a folder path ("Work/Projects" -> "Projects").
fn folder_leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Sidebar indent level: top-level folders are 0, each nesting
/// level adds one.
fn folder_depth(path: &str) -> usize {
    path.matches('/').count()
}

/// A single folder name (one path component), trimmed. Rejects
/// empty names, names containing '/' (nesting is created via
/// "New Subfolder", never typed as a path) and dot-names (hidden
/// dirs such as `.trash` are internal).
fn valid_folder_name(name: &str) -> Option<String> {
    let name = name.trim();
    if name.is_empty() || name.contains('/') || name.starts_with('.') {
        None
    } else {
        Some(name.to_string())
    }
}

/// A whole folder path is valid when every component is a valid
/// single name (so no empty, "." or ".." components either).
fn valid_folder_path(path: &str) -> bool {
    !path.is_empty() && path.split('/').all(|c| valid_folder_name(c).is_some())
}

/// Path of a new folder: at the root, or inside `parent`.
fn join_folder(parent: Option<&str>, name: &str) -> Option<String> {
    let name = valid_folder_name(name)?;
    match parent {
        None => Some(name),
        Some(p) if valid_folder_path(p) => Some(format!("{}/{}", p, name)),
        Some(_) => None,
    }
}

/// Where renaming folder `old` to the single name `new_name`
/// lands: same parent, new leaf. None when the name is invalid,
/// unchanged, or would put the folder inside its own subtree.
fn rename_target(old: &str, new_name: &str) -> Option<String> {
    if !valid_folder_path(old) {
        return None;
    }
    let target = join_folder(folder_of_rel(old), new_name)?;
    if target == old || target.starts_with(&format!("{}/", old)) {
        None
    } else {
        Some(target)
    }
}

/// Rewrite `path` (a note relpath or a folder path) when folder
/// `old` becomes `new`: exact match and descendants move, a
/// merely prefix-sharing sibling ("Workshop" vs "Work") does not.
fn rewrite_folder_prefix(path: &str, old: &str, new: &str) -> Option<String> {
    if path == old {
        Some(new.to_string())
    } else {
        path.strip_prefix(&format!("{}/", old))
            .map(|rest| format!("{}/{}", new, rest))
    }
}

/// Is `path` (a note relpath or folder path) the folder itself
/// or inside one of its subfolders?
fn in_folder_tree(path: &str, folder: &str) -> bool {
    path == folder || path.starts_with(&format!("{}/", folder))
}

/// Tree order for the sidebar / move menus: a folder is followed
/// by its whole subtree before the next sibling. Comparing
/// component-wise (not as one string) keeps "Work/Projects"
/// grouped under "Work" ahead of a sibling like "Work-Other",
/// where plain string order would interleave them ('-' < '/').
fn sort_folders_tree(folders: &mut [String]) {
    folders.sort_by(|a, b| a.split('/').cmp(b.split('/')));
}

/// True when anything occupies `path`, including a dangling
/// symlink (`exists()` follows the link and reports false, so
/// a "free" candidate could be written through to its target
/// outside the notes tree).
fn path_taken(path: &std::path::Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}

/// Any regular file / symlink left under `dir` (empty
/// subdirectories do not count)?
fn dir_has_files(dir: &std::path::Path) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else { return false };
    for e in rd.flatten() {
        match e.file_type() {
            Ok(t) if t.is_dir() => {
                if dir_has_files(&e.path()) { return true; }
            }
            Ok(_) => return true,
            Err(_) => return true,
        }
    }
    false
}

/// R157: multi-term note search — every term must
/// appear in title or body (whole-phrase contains meant
/// "shopping friday" missed a note titled "Friday"
/// listing shopping, and a spaces-only query matched
/// almost everything). Inputs pre-lowercased. Pure.
fn note_search_match(title_lower: &str, body_lower: &str, query_lower: &str) -> bool {
    query_lower.split_whitespace()
        .all(|t| title_lower.contains(t) || body_lower.contains(t))
}

fn notes_dir() -> PathBuf {
    let d = markhor_core::data_dir().join("notes");
    let _ = std::fs::create_dir_all(&d);
    d
}

fn meta_path() -> PathBuf {
    notes_dir().join(".markhor-meta.json")
}

#[derive(Clone, Default)]
struct Meta {
    pinned: Vec<String>,
    created: std::collections::HashMap<String, u64>,
    sort: String, // edited | created | title
}

fn load_meta() -> Meta {
    let v = markhor_appkit::load_json(&meta_path());
    let mut m = Meta {
        sort: "edited".into(),
        ..Default::default()
    };
    if let Some(a) = v.get("pinned").and_then(|p| p.as_array()) {
        m.pinned = a
            .iter()
            .filter_map(|x| x.as_str().map(|s| s.to_string()))
            .collect();
    }
    if let Some(o) = v.get("created").and_then(|p| p.as_object()) {
        for (k, val) in o {
            if let Some(n) = val.as_u64() {
                m.created.insert(k.clone(), n);
            }
        }
    }
    if let Some(s) = v.get("sort").and_then(|p| p.as_str()) {
        m.sort = s.to_string();
    }
    m
}

fn save_meta(m: &Meta) {
    let created: serde_json::Map<String, serde_json::Value> = m
        .created
        .iter()
        .map(|(k, v)| (k.clone(), serde_json::json!(v)))
        .collect();
    markhor_appkit::save_json(
        &meta_path(),
        &serde_json::json!({"pinned": m.pinned, "created": created, "sort": m.sort}),
    );
}

/// All folders under `root`, recursively, as relpaths
/// ("Work", "Work/Projects", ...) in sidebar tree order.
/// Dot-directories (`.trash` and friends) are skipped at any
/// depth, and symlinked directories are never followed, so a
/// symlink loop cannot hang discovery.
fn walk_folders(root: &std::path::Path) -> Vec<String> {
    fn walk(dir: &std::path::Path, prefix: &str, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            // DirEntry::file_type does not follow symlinks, so a
            // symlinked dir reports as a symlink, not a dir.
            if !e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                continue;
            }
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') {
                continue;
            }
            let rel = format!("{}{}", prefix, name);
            out.push(rel.clone());
            walk(&e.path(), &format!("{}/", rel), out);
        }
    }
    let mut out = Vec::new();
    walk(root, "", &mut out);
    sort_folders_tree(&mut out);
    out
}

fn list_folders() -> Vec<String> {
    walk_folders(&notes_dir())
}

/// Scan one directory recursively: notes in subfolders get
/// relpaths like "Work/Projects/idea.md". Dot-directories are
/// skipped at any depth (so the root scan never descends into
/// `.trash`) and symlinked directories are not followed.
/// R131: title is the first NON-EMPTY line (a note
/// starting with a blank line showed "Untitled" with
/// its real title as the preview); preview is the next
/// non-empty line after it.
fn note_title_preview(text: &str) -> (String, String) {
    let mut lines = text.lines().map(|l| l.trim().trim_start_matches('#').trim()).filter(|l| !l.is_empty());
    let title = lines.next().unwrap_or("").to_string();
    let preview = lines.next().unwrap_or("").to_string();
    (if title.is_empty() { "Untitled".into() } else { title }, preview)
}

fn scan_dir(dir: &PathBuf, prefix: &str, meta: &Meta, out: &mut Vec<NoteMeta>) {
    if let Ok(rd) = std::fs::read_dir(dir) {
        let mut entries: Vec<_> = rd.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let p = e.path();
            let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir {
                let name = e.file_name().to_string_lossy().to_string();
                if !name.starts_with('.') {
                    scan_dir(&p, &format!("{}{}/", prefix, name), meta, out);
                }
            } else if p.extension().map(|x| x.eq_ignore_ascii_case("md")).unwrap_or(false) && !p.is_dir() {
                let rel = format!("{}{}", prefix, e.file_name().to_string_lossy());
                let text = std::fs::read_to_string(&p).unwrap_or_default();
                let (title, preview) = note_title_preview(&text);
                let mtime = e
                    .metadata()
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                out.push(NoteMeta {
                    created: meta.created.get(&rel).copied().unwrap_or(mtime),
                    pinned: meta.pinned.contains(&rel),
                    body_lower: text.to_lowercase(),
                    rel,
                    title,
                    preview,
                    mtime,
                });
            }
        }
    }
}

fn scan_notes_in(root: &PathBuf, meta: &Meta) -> Vec<NoteMeta> {
    let mut out = Vec::new();
    scan_dir(root, "", meta, &mut out);
    sort_notes(&mut out, &meta.sort);
    out
}

fn scan_notes(meta: &Meta) -> Vec<NoteMeta> {
    scan_notes_in(&notes_dir(), meta)
}

fn scan_trash(meta: &Meta) -> Vec<NoteMeta> {
    let mut out = Vec::new();
    scan_dir(
        &notes_dir().join(TRASH),
        &format!("{}/", TRASH),
        meta,
        &mut out,
    );
    out.sort_by(|a, b| b.mtime.cmp(&a.mtime));
    out
}

fn sort_notes(notes: &mut Vec<NoteMeta>, sort: &str) {
    notes.sort_by(|a, b| {
        b.pinned.cmp(&a.pinned).then(match sort {
            "created" => b.created.cmp(&a.created),
            "title" => a.title.to_lowercase().cmp(&b.title.to_lowercase()),
            _ => b.mtime.cmp(&a.mtime),
        })
    });
}

/// Duplicate target relpath: "Work/idea.md" ->
/// "Work/idea copy.md", then "idea copy 2.md", ... —
/// first name `exists` rejects. Pure for tests.
fn duplicate_rel(rel: &str, exists: impl Fn(&str) -> bool) -> String {
    let (dir, file) = match rel.rsplit_once('/') {
        Some((d, f)) => (format!("{}/", d), f),
        None => (String::new(), rel),
    };
    let stem = file.strip_suffix(".md").unwrap_or(file);
    // Duplicating a copy keeps one " copy" suffix:
    // "idea copy" -> "idea copy 2", not "idea copy copy".
    let base = stem.strip_suffix(" copy").unwrap_or(stem);
    let mut n = 1;
    loop {
        let name = if n == 1 {
            format!("{}{} copy.md", dir, base)
        } else {
            format!("{}{} copy {}.md", dir, base, n)
        };
        if !exists(&name) {
            return name;
        }
        n += 1;
    }
}

/// Strip Markdown markers for .txt export / plain rendering.
/// Tables become "cell | cell" lines (separator dropped),
/// image lines become "[Image: alt]".
fn strip_markdown(text: &str) -> String {
    let raw_lines: Vec<&str> = text.lines().collect();
    let kinds = classify_lines(
        &raw_lines
            .iter()
            .map(|l| (*l, true))
            .collect::<Vec<(&str, bool)>>(),
    );
    let mut out = Vec::new();
    for (line, kind) in raw_lines.iter().zip(kinds.iter()) {
        match kind {
            LineKind::TableSeparator => continue,
            LineKind::TableHeader { .. } | LineKind::TableRow { .. } => {
                let cells = parse_table_row(line).unwrap_or_default();
                out.push(
                    cells
                        .iter()
                        .map(|c| display_text(&c.text))
                        .collect::<Vec<String>>()
                        .join(" | "),
                );
            }
            LineKind::Image { alt, path } => {
                if alt.trim().is_empty() {
                    out.push(format!("[Image: {}]", path));
                } else {
                    out.push(format!("[Image: {}]", alt));
                }
            }
            LineKind::Normal => {
                let l = line.trim_start();
                let l = l.trim_start_matches('#').trim_start();
                let l = if let Some(rest) = l.strip_prefix("- [ ] ") {
                    format!("☐ {}", rest)
                } else if let Some(rest) = l
                    .strip_prefix("- [x] ")
                    .or_else(|| l.strip_prefix("- [X] "))
                {
                    format!("☑ {}", rest)
                } else {
                    l.to_string()
                };
                out.push(l.replace("**", "").replace('*', ""));
            }
        }
    }
    out.join("\n") + "\n"
}

/// Sidebar preview text for one raw line: tables read as
/// "cell | cell", images as "[Image: alt]", everything else
/// with inline markers hidden.
fn preview_text(line: &str) -> String {
    if let Some((alt, path)) = parse_image_line(line) {
        return if alt.trim().is_empty() {
            format!("[Image: {}]", path)
        } else {
            format!("[Image: {}]", alt)
        };
    }
    if parse_separator_row(line).is_some() {
        return "Table".to_string();
    }
    if line.trim_start().starts_with('|') {
        if let Some(cells) = parse_table_row(line) {
            return cells
                .iter()
                .map(|c| display_text(&c.text))
                .collect::<Vec<String>>()
                .join(" | ");
        }
    }
    display_text(line)
}

fn export_note(rel: &str, dest: &PathBuf) -> Result<String, String> {
    let text = std::fs::read_to_string(notes_dir().join(rel)).map_err(|e| e.to_string())?;
    let body = if dest.extension().map(|x| x == "txt").unwrap_or(false) {
        strip_markdown(&text)
    } else {
        text
    };
    if let Some(p) = dest.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    if std::fs::symlink_metadata(dest).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
        return Err("export destination is a symlink; refusing to write through it".into());
    }
    markhor_core::write_atomic(dest, &body).map_err(|e| e.to_string())?; // R189 atomic export
    Ok(dest.to_string_lossy().to_string())
}

/// Word-wrap into display lines (byte_start, text); byte starts
/// point into `text` so cursor math stays exact.
fn wrap_lines(
    ctx: &cairo::Context,
    text: &str,
    max_w: f64,
    font: &str,
    size: f64,
) -> Vec<(usize, String)> {
    let logical_lines: Vec<&str> = text.split('\n').collect();
    let kinds = classify_lines(
        &logical_lines
            .iter()
            .map(|l| (*l, true))
            .collect::<Vec<(&str, bool)>>(),
    );
    let mut out: Vec<(usize, String)> = Vec::new();
    let mut offset = 0usize;
    for (li, logical) in logical_lines.iter().enumerate() {
        let logical = *logical;
        let line_start = offset;
        offset += logical.len() + 1;
        // Table rows and image lines are single display lines:
        // wrapping them would split the block the grid/image
        // renderer (and click mapping) addresses as one row.
        if kinds[li] != LineKind::Normal {
            out.push((line_start, logical.to_string()));
            continue;
        }
        if logical.is_empty() {
            out.push((line_start, String::new()));
            continue;
        }
        let mut segs: Vec<(usize, &str)> = Vec::new();
        let mut pos = 0usize;
        for part in logical.split_inclusive(' ') {
            segs.push((pos, part));
            pos += part.len();
        }
        let mut cur = String::new();
        let mut cur_start = line_start;
        for (p, word) in segs {
            let cand = format!("{}{}", cur, word);
            let (wpx, _) = markhor_render::text_size(ctx, font, size, markhor_render::Weight::Normal, &cand);
            if wpx > max_w && !cur.trim().is_empty() {
                out.push((cur_start, cur.trim_end().to_string()));
                cur = word.trim_start().to_string();
                cur_start = line_start + p + (word.len() - word.trim_start().len());
            } else {
                if cur.is_empty() {
                    cur_start = line_start + p;
                }
                cur = cand;
            }
        }
        out.push((cur_start, cur.trim_end().to_string()));
    }
    out
}

/// Inline segments of a raw line: (display text, bold, italic).
/// **bold** and *italic* markers are hidden in display.
fn inline_segments(raw: &str) -> Vec<(String, bool, bool)> {
    let mut out: Vec<(String, bool, bool)> = Vec::new();
    let mut rest = raw;
    let mut bold = false;
    let mut italic = false;
    while !rest.is_empty() {
        if let Some(r) = rest.strip_prefix("**") {
            bold = !bold;
            rest = r;
        } else if let Some(r) = rest.strip_prefix('*') {
            italic = !italic;
            rest = r;
        } else {
            let end = rest.find('*').unwrap_or(rest.len());
            let (chunk, r) = rest.split_at(end);
            if !chunk.is_empty() {
                out.push((chunk.to_string(), bold, italic));
            }
            rest = r;
        }
    }
    if out.is_empty() {
        out.push((String::new(), false, false));
    }
    out
}

/// Display text of a raw fragment (markers stripped).
fn display_text(raw: &str) -> String {
    inline_segments(raw)
        .into_iter()
        .map(|(s, _, _)| s)
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
enum Filter {
    All,
    Folder(String),
    Trash,
    /// Phase 4 smart folders (§6.2): "pinned" |
    /// "checklists" | "recent" (edited in the last 7 days).
    Smart(&'static str),
}

/// Smart-folder predicate. Pure for tests.
fn smart_match(kind: &str, n: &NoteMeta, now: u64) -> bool {
    match kind {
        "pinned" => n.pinned,
        "checklists" => n.body_lower.contains("- [ ]") || n.body_lower.contains("- [x]"),
        "recent" => n.mtime + 7 * 24 * 3600 >= now,
        _ => false,
    }
}

const SMART_FOLDERS: [(&str, &str); 3] = [
    ("pinned", "Pinned"),
    ("checklists", "With Checklists"),
    ("recent", "Recently Edited"),
];

struct Notes {
    conn: markhor_appkit::Conn,
    win: Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    meta: Meta,
    notes: Vec<NoteMeta>,
    trash: Vec<NoteMeta>,
    folders: Vec<String>,
    filter: Filter,
    selected: Option<String>, // rel
    editor: Field,
    query: Field,
    focus_editor: bool,
    dirty_since: Option<std::time::Instant>,
    /// Round-4 audit: the selected note exists but could
    /// not be read (permission denied, invalid UTF-8,
    /// vanished mid-scan). The editor shows empty; saving
    /// that empty/fragment over the original would destroy
    /// it, so save_now refuses while this is set.
    load_error: Option<String>,
    status: String,
    scroll: i32,
    /// Wheel/scrollbar scrolling is free; only typing and
    /// cursor keys re-follow the cursor (audit S13-089: draw
    /// clamped scroll to the cursor, so the wheel stuck).
    follow_cursor: bool,
    editor_top: i32,
    editor_max_scroll: i32,
    editor_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    list_scroll: i32,
    /// v0.0.71 notes-list scrollbar thumb drag:
    /// (grab offset, track_y, track_h, thumb_h, max_off),
    /// plus the last scroll instant for the
    /// scrollbar_visibility=when-scrolling token.
    sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_scroll: std::time::Instant,
    /// v0.0.169 folder-tree scroll state (px offset,
    /// thumb drag tuple, last-scroll instant for the
    /// scrollbar_visibility token, deduped geometry log).
    folder_scroll: i32,
    folder_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_folder_scroll: std::time::Instant,
    folder_log: String,
    /// v0.0.187 deduped empty-state / toolbar
    /// geometry logs.
    empty_log: String,
    toolbar_log: String,
    menu: markhor_appkit::ContextMenu,
    clip: markhor_appkit::Clipboard,
    menu_rel: Option<String>,
    menu_folder: Option<String>,
    dialog: Option<Dialog>,
    image_cache: ImageCache,
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
}

/// v0.0.71 notes-list scrollbar. Audit: the list offset
/// was wheel-only (ButtonPress detail 4/5, +-3 rows,
/// clamped only at the top — scrolling down ran past the
/// end into a blank list) with no painted thumb, no thumb
/// drag and no track click. Every other list got this in
/// v0.0.65-v0.0.70; the Notes list is next. The offset
/// stays in row units (the draw loop skips that many
/// notes), so the shared appkit scrollbar math runs with
/// view = visible rows and max = hidden rows; the track
/// spans the list viewport. One geometry helper shared by
/// painting and the press hit-test.
fn list_row_pitch(m: &markhor_theme::Metrics) -> i32 { m.card_row_height }
const LIST_CARD_H: i32 = 56;

/// v0.0.169 folder-tree scroll. Audit: the folder rows
/// (All Notes, one per folder, Recently Deleted) painted
/// unbounded from y=78 at 34 px pitch and pushed the
/// notes list down with them, so at client h~572 about
/// nine folders put list_top past h-110: zero notes
/// painted, folder rows ran over the New Note row, and
/// their hits overlapped the bottom buttons. A wheel
/// anywhere in the sidebar scrolled the notes list.
/// Now the tree scrolls in px inside a capped viewport
/// (folder_geom, the v0.0.166-v0.0.168 sidebar pattern):
/// the viewport takes at most half the space between
/// the tree top and the notes-list foot (h-110) after
/// the divider/sort header, so the notes list always
/// keeps the other half; shared appkit scrollbar math,
/// gutter thumb per scrollbar_visibility, thumb drag
/// (grab offset preserved), track click per
/// scrollbar_click, wheel over the tree scrolls the
/// tree only (3 row pitches per notch via
/// scroll_factor, natural default; wheel elsewhere in
/// the sidebar keeps scrolling the notes list),
/// PageUp/PageDown page the tree (Up/Down/Home/End
/// keep their editor/search meaning; a dialog owns
/// keys first), creating or selecting a folder reveals
/// its row, hits register only the visible part of a
/// row, clamped at both ends, the retained-scene
/// fingerprint carries the offset + bar visibility.
/// Row pitch is list_row_height + spacing_xs (34 at
/// defaults, the old advance) and the row height is
/// list_row_height; default geometry is unchanged
/// when the tree fits the cap (no thumb, list_top as
/// before). NOTES_FOLDERS logs the geometry.
fn folder_pitch(m: &markhor_theme::Metrics) -> i32 { m.list_row_height + m.spacing_xs.max(0) }
/// Search field + Folders header baseline (existing
/// geometry); the tree starts spacing_xl below it.
const FOLDER_HEADER_Y: i32 = 54;
/// R20 large text: the search field grows with font_size
/// (field_height 28 -> 37 at font 20) but the header sat at
/// a fixed 54, so the New Folder button (y-6) painted over
/// the field and the Folders heading (font-20 screenshot).
/// Header baseline clears field bottom + spacing_xs + the
/// button's 6px lift; 54 exactly at defaults.
fn folder_header_y(m: &markhor_theme::Metrics) -> i32 {
    FOLDER_HEADER_Y.max(14 + m.field_height + m.spacing_xs.max(0) + 6)
}
/// Tree top: below the header, and below the New Folder
/// button's bottom (button_height grows with text too —
/// at font 20 it overlapped the All Notes row). Both
/// terms are 78 at defaults.
fn folder_tree_top(m: &markhor_theme::Metrics) -> i32 {
    let y = folder_header_y(m);
    (y + m.spacing_xl).max(y - 6 + m.button_height + m.spacing_xs.max(0))
}
/// Divider lead + gap + sort label between the tree
/// viewport and the first note row (6 + 10 + 22,
/// existing geometry).
/// v0.0.227: divider gap spacing_sm + 1px rule +
/// spacing_sm + dense_row_height sort-label pitch
/// (was off-scale 6/10/22 literals totalling 38).
/// folder_geom adds the live token sum; this const
/// is the default-font value for reference/tests.
const NOTES_HEADER_H: i32 = 41;

#[derive(Clone, Copy)]
struct FolderGeom {
    top: i32,
    view_h: i32,
    content_h: i32,
    max_off: i32,
    track_x: i32,
    thumb_y: i32,
    thumb_h: i32,
    page: i32,
    list_top: i32,
    rows: usize,
}

fn notes_header_h(m: &markhor_theme::Metrics) -> i32 {
    debug_assert_eq!(NOTES_HEADER_H, 41);
    m.spacing_sm + 1 + m.spacing_sm + m.dense_row_height
}

fn folder_geom(sw: i32, h: i32, folders: usize, off: i32, m: &markhor_theme::Metrics) -> FolderGeom {
    // All Notes + smart folders + folders + Recently Deleted.
    let rows = folders + 2 + SMART_FOLDERS.len();
    let top = folder_tree_top(m);
    let content_h = rows as i32 * folder_pitch(m);
    // Half the space above the notes-list foot, after
    // the divider/sort header, caps the tree; the
    // notes list keeps the other half. At least one
    // row pitch shows however short the window is.
    let header_h = notes_header_h(m);
    let avail = (h - 110) - top - header_h;
    let cap = (avail / 2).max(folder_pitch(m).min(content_h));
    let view_h = content_h.min(cap).max(0);
    let max_off = (content_h - view_h).max(0);
    let (thumb_y, thumb_h) = if max_off > 0 && view_h > 0 {
        markhor_appkit::scrollbar_thumb(top, view_h, view_h, max_off, off.clamp(0, max_off))
    } else {
        (top, 0)
    };
    FolderGeom {
        top,
        view_h,
        content_h,
        max_off,
        // Thumb painted 6 px wide at the sidebar's
        // right edge, like the notes-list thumb: 6 px
        // thumb + spacing_xs inset (R36: was the literal
        // sw - 10, which also failed audit-spacing.py —
        // folder_geom referenced no token directly).
        track_x: sw - 6 - m.spacing_xs.max(0),
        thumb_y,
        thumb_h,
        page: view_h,
        list_top: top + view_h + header_h,
        rows,
    }
}

/// Offset that reveals folder row `idx` (All Notes is
/// 0, folders follow, Recently Deleted is last):
/// scrolls the minimum amount, clamped.
fn folder_reveal(idx: usize, folders: usize, h: i32, off: i32, m: &markhor_theme::Metrics) -> i32 {
    let g = folder_geom(0, h, folders, off, m);
    let row_top = idx as i32 * folder_pitch(m);
    let row_bottom = row_top + folder_pitch(m);
    let mut next = off.clamp(0, g.max_off);
    if row_top < next {
        next = row_top;
    } else if row_bottom > next + g.view_h {
        next = row_bottom - g.view_h;
    }
    next.clamp(0, g.max_off)
}

/// Y of the first note row: below the (capped) folder
/// viewport plus the divider/sort header. With few
/// folders this is exactly the old unbounded value.
/// Mirrors draw_body, which asserts it.
fn list_top_y(h: i32, folders: usize, m: &markhor_theme::Metrics) -> i32 {
    folder_geom(0, h, folders, 0, m).list_top
}

/// Rows the draw loop paints: rows start at list_top and
/// stop once y passes h - 110 (above the New Note row).
/// PINNED/NOTES headers (18 px, only when pinned notes
/// are in view) can shift this by a row at some heights;
/// the offset clamp still keeps the last note reachable
/// because headers vanish once pinned rows scroll past.
fn list_visible_rows(h: i32, folders: usize, m: &markhor_theme::Metrics) -> i32 {
    let top = list_top_y(h, folders, m);
    if top > h - 110 {
        0
    } else {
        (h - 110 - top) / list_row_pitch(&m) + 1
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

fn list_scrollbar(sw: i32, h: i32, folders: usize, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<ListScrollbar> {
    let visible = list_visible_rows(h, folders, m);
    let max_off = total as i32 - visible;
    let track_y = list_top_y(h, folders, m);
    // Track ends where the last card can end (h - 110 +
    // card height), clear of the New Note button row.
    let track_h = h - 110 + LIST_CARD_H - track_y;
    if visible <= 0 || max_off <= 0 || track_h <= 0 {
        return None;
    }
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        track_y, track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide at the sidebar's right edge,
    // ending clear of the 1 px sidebar border.
    Some(ListScrollbar {
        track_x: sw - 6 - m.spacing_xs.max(0), track_y, track_h, thumb_y, thumb_h,
        max_off, page: visible,
    })
}

impl Notes {
    fn scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.sb_drag.is_some()
                    || self.last_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.71 notes-list scrollbar press: thumb press
    /// drags (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while shown,
    /// checked before the note row hits. No divider drag
    /// in Notes (fixed token sidebar width); a modal
    /// dialog owns the whole window, so no press then.
    fn list_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.dialog.is_some() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.scrollbar_shown(&m) {
            return false;
        }
        let sw = notes_sidebar_w(self.w, &m);
        let Some(sb) = list_scrollbar(
            sw, self.h, self.folders.len(), self.visible().len(), self.list_scroll, &m)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= sw
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("NOTES_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.list_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.list_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.list_scroll = next;
            println!("NOTES_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    fn folder_scrollbar_shown(&self, m: &markhor_theme::Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.folder_sb_drag.is_some()
                    || self.last_folder_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    fn folder_geom_now(&self) -> FolderGeom {
        let m = &self.theme.metrics;
        folder_geom(
            notes_sidebar_w(self.w, m),
            self.h,
            self.folders.len(),
            self.folder_scroll,
            m,
        )
    }

    /// Scroll the folder tree by `delta` px, clamped;
    /// logs the offset so proofs can assert reachability.
    fn folder_scroll_by(&mut self, delta: i32) {
        let g = self.folder_geom_now();
        self.folder_scroll = (self.folder_scroll + delta).clamp(0, g.max_off);
        self.last_folder_scroll = std::time::Instant::now();
        println!("NOTES_FOLDER_SCROLL offset={} max={}", self.folder_scroll, g.max_off);
    }

    /// v0.0.169 folder-tree scrollbar press: thumb press
    /// drags (grab offset preserved), track click
    /// pages/jumps per scrollbar_click, only while
    /// shown, checked before the folder row hits; a
    /// modal dialog owns the whole window.
    fn folder_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.dialog.is_some() {
            return false;
        }
        let m = self.theme.metrics.clone();
        if !self.folder_scrollbar_shown(&m) {
            return false;
        }
        let sw = notes_sidebar_w(self.w, &m);
        let g = self.folder_geom_now();
        if g.max_off <= 0
            || x < g.track_x - m.spacing_xs
            || x >= sw
            || y < g.top
            || y >= g.top + g.view_h
        {
            return false;
        }
        self.last_folder_scroll = std::time::Instant::now();
        if y >= g.thumb_y && y < g.thumb_y + g.thumb_h {
            self.folder_sb_drag =
                Some((y - g.thumb_y, g.top, g.view_h, g.thumb_h, g.max_off));
            println!(
                "NOTES_FOLDER_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.folder_scroll.clamp(0, g.max_off),
                g.max_off,
                y - g.thumb_y
            );
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y,
                g.top,
                g.view_h,
                self.folder_scroll.clamp(0, g.max_off),
                g.max_off,
                g.page,
                m.scrollbar_click == "position",
            );
            self.folder_scroll = next;
            println!("NOTES_FOLDER_SB_TRACK offset={} max={}", next, g.max_off);
        }
        self.draw();
        true
    }

    /// Reveal the selected filter's folder row (create /
    /// select can land past the fold).
    fn reveal_filter(&mut self) {
        let idx = match &self.filter {
            Filter::All => 0,
            Filter::Smart(kind) => {
                1 + SMART_FOLDERS.iter().position(|(k, _)| k == kind).unwrap_or(0)
            }
            Filter::Trash => self.folders.len() + 1 + SMART_FOLDERS.len(),
            Filter::Folder(f) => match self.folders.iter().position(|x| x == f) {
                Some(i) => i + 1 + SMART_FOLDERS.len(),
                None => return,
            },
        };
        let m = self.theme.metrics.clone();
        let next = folder_reveal(idx, self.folders.len(), self.h, self.folder_scroll, &m);
        if next != self.folder_scroll {
            self.folder_scroll = next;
            self.last_folder_scroll = std::time::Instant::now();
            println!("NOTES_FOLDER_REVEAL index={} offset={}", idx, next);
        }
    }

    fn refresh(&mut self) {
        self.folders = list_folders();
        self.notes = scan_notes(&self.meta);
        self.trash = scan_trash(&self.meta);
    }

    fn visible(&self) -> Vec<NoteMeta> {
        let q = self.query.text.to_lowercase();
        // A folder filter shows the notes directly in that folder
        // (macOS Notes behaviour: subfolder notes live under their
        // own sidebar row; All Notes and search cover everything).
        let base: Vec<NoteMeta> = match &self.filter {
            Filter::All => self.notes.clone(),
            Filter::Folder(f) => self
                .notes
                .iter()
                .filter(|n| n.folder() == Some(f.as_str()))
                .cloned()
                .collect(),
            Filter::Trash => self.trash.clone(),
            Filter::Smart(kind) => {
                let now = markhor_appkit::now_unix().max(0) as u64;
                self.notes
                    .iter()
                    .filter(|n| smart_match(kind, n, now))
                    .cloned()
                    .collect()
            }
        };
        // Search is global (title + body) except in Recently
        // Deleted, where it searches the trash.
        let pool = if q.trim().is_empty() {
            base
        } else if self.filter == Filter::Trash {
            self.trash.clone()
        } else {
            self.notes.clone()
        };
        pool.into_iter()
            .filter(|n| note_search_match(
                &n.title.to_lowercase(), &n.body_lower, &q))
            .collect()
    }

    fn load_selected(&mut self) {
        self.load_error = None;
        let text = match &self.selected {
            None => String::new(),
            Some(rel) => match std::fs::read_to_string(notes_dir().join(rel)) {
                Ok(t) => t,
                Err(e) => {
                    // Never present an unreadable note as an
                    // empty one (round-4): typing + autosave
                    // would overwrite the original with the
                    // fragment. Name it, block saving.
                    self.load_error = Some(e.to_string());
                    self.status = format!(
                        "Could not read this note ({}) \u{2014} editing is blocked so the original is not overwritten", e);
                    println!("NOTES_LOAD_ERROR rel={} err={}", rel, e);
                    String::new()
                }
            },
        };
        self.editor.set(&text);
        self.editor.cursor = 0;
        self.scroll = 0;
        self.follow_cursor = true;
        self.dirty_since = None;
    }

    /// Returns true when the editor contents are safely on
    /// disk (or there is nothing to save). On failure the
    /// note stays dirty, the status names the error, and
    /// callers must not claim "Saved" or close over it —
    /// the old shape cleared dirty on a failed write
    /// (disk full / permission denied) and the text was
    /// silently gone at the next selection change.
    fn save_now(&mut self) -> bool {
        let Some(rel) = self.selected.clone() else { return true };
        if self.dirty_since.is_none() {
            return true;
        }
        if self.load_error.is_some() {
            return false;
        }
        match markhor_core::write_atomic(&notes_dir().join(&rel), &self.editor.text) {
            Ok(()) => {
                self.dirty_since = None;
                self.refresh();
                true
            }
            Err(e) => {
                let msg = format!("Could not save this note: {}", e);
                if self.status != msg {
                    println!("NOTES_SAVE_ERROR rel={} err={}", rel, e);
                }
                self.status = msg;
                // Stay dirty; autosave retries (a freed disk
                // or fixed permission then just works).
                self.dirty_since = Some(std::time::Instant::now());
                false
            }
        }
    }

    fn select(&mut self, rel: Option<String>) {
        // A failed save keeps the dirty text in the editor:
        // switching away would discard it silently.
        if !self.save_now() {
            return;
        }
        self.selected = rel;
        self.load_selected();
    }

    fn new_note(&mut self) {
        if !self.save_now() {
            return;
        }
        let folder = match &self.filter {
            Filter::Folder(f) => Some(f.clone()),
            _ => None,
        };
        let dir = match &folder {
            Some(f) => notes_dir().join(f),
            None => notes_dir(),
        };
        let _ = std::fs::create_dir_all(&dir);
        let mut n = 1;
        let (path, rel) = loop {
            let name = format!("untitled-{}.md", n);
            let candidate = dir.join(&name);
            if !path_taken(&candidate) {
                let rel = match &folder {
                    Some(f) => format!("{}/{}", f, name),
                    None => name,
                };
                break (candidate, rel);
            }
            n += 1;
        };
        // Empty: the first thing typed becomes the title
        // (prefilled "Untitled Note" made every title that).
        if let Err(e) = std::fs::write(&path, "") {
            self.status = format!("Could not create a note: {}", e);
            println!("NOTES_NEW_ERROR path={} err={}", path.display(), e);
            return;
        }
        self.meta
            .created
            .insert(rel.clone(), markhor_appkit::now_unix().max(0) as u64);
        save_meta(&self.meta);
        self.refresh();
        self.selected = Some(rel);
        self.load_selected();
        self.focus_editor = true;
        self.editor.cursor = 0;
        self.follow_cursor = true;
        self.status = "New note — type a title".into();
        println!("NOTES_NEW rel={}", self.selected.as_deref().unwrap_or(""));
    }

    fn toggle_pin(&mut self, rel: &str) {
        if let Some(pos) = self.meta.pinned.iter().position(|p| p == rel) {
            self.meta.pinned.remove(pos);
            self.status = "Note unpinned".into();
        } else {
            self.meta.pinned.push(rel.to_string());
            self.status = "Note pinned".into();
        }
        save_meta(&self.meta);
        self.refresh();
        println!(
            "NOTES_PIN rel={} pinned={}",
            rel,
            self.meta.pinned.contains(&rel.to_string())
        );
    }

    /// Duplicate a note in place (same folder, " copy"
    /// name, fresh created time; pin state not copied —
    /// macOS duplicates unpinned). Selects the copy.
    fn duplicate_note(&mut self, rel: &str) {
        if !self.save_now() {
            return;
        }
        let src = notes_dir().join(rel);
        let Ok(text) = std::fs::read_to_string(&src) else {
            self.status = "Could not read that note".into();
            return;
        };
        let dest_rel = duplicate_rel(rel, |c| path_taken(&notes_dir().join(c)));
        if markhor_core::write_atomic(&notes_dir().join(&dest_rel), &text).is_err() { // R189
            self.status = "Could not duplicate that note".into();
            return;
        }
        self.meta.created.insert(
            dest_rel.clone(),
            markhor_appkit::now_unix().max(0) as u64,
        );
        save_meta(&self.meta);
        self.refresh();
        self.selected = Some(dest_rel.clone());
        self.load_selected();
        self.focus_editor = true;
        self.status = "Note duplicated".into();
        println!("NOTES_DUPLICATE rel={} dest={}", rel, dest_rel);
    }

    fn delete_note(&mut self, rel: &str) -> bool {
        if !self.save_now() {
            return false;
        }
        let trash_dir = notes_dir().join(TRASH);
        let _ = std::fs::create_dir_all(&trash_dir);
        let base = rel.rsplit('/').next().unwrap_or(rel).to_string();
        let mut dest = trash_dir.join(&base);
        let mut n = 1;
        while path_taken(&dest) {
            dest = trash_dir.join(format!("{}-{}.md", base.trim_end_matches(".md"), n));
            n += 1;
        }
        let moved = match std::fs::rename(notes_dir().join(rel), &dest) {
            Ok(()) => {
                self.meta.pinned.retain(|p| p != rel);
                let dest_rel = format!("{}/{}", TRASH, dest.file_name().unwrap().to_string_lossy());
                save_meta(&self.meta);
                self.status = "Moved to Recently Deleted".into();
                println!("NOTES_TRASH rel={} dest={}", rel, dest_rel);
                true
            }
            Err(e) => {
                self.status = format!("Could not move note to Recently Deleted: {}", e);
                println!("NOTES_TRASH_ERROR rel={} err={}", rel, e);
                false
            }
        };
        self.refresh();
        if moved && self.selected.as_deref() == Some(rel) {
            self.selected = self.visible().first().map(|n| n.rel.clone());
            self.load_selected();
        }
        moved
    }

    fn restore_note(&mut self, rel: &str) {
        let base = rel.rsplit('/').next().unwrap_or(rel).to_string();
        let mut dest = notes_dir().join(&base);
        let mut n = 1;
        while path_taken(&dest) {
            dest = notes_dir().join(format!("{}-{}.md", base.trim_end_matches(".md"), n));
            n += 1;
        }
        match std::fs::rename(notes_dir().join(rel), &dest) {
            Ok(()) => {
                self.status = "Note restored".into();
                println!("NOTES_RESTORE rel={}", rel);
            }
            Err(e) => {
                self.status = format!("Could not restore note: {}", e);
                println!("NOTES_RESTORE_ERROR rel={} err={}", rel, e);
                self.refresh();
                return;
            }
        }
        self.refresh();
        self.selected = self.visible().first().map(|n| n.rel.clone());
        self.load_selected();
    }

    fn delete_forever(&mut self, rel: &str) {
        match std::fs::remove_file(notes_dir().join(rel)) {
            Ok(()) => self.status = "Note deleted permanently".into(),
            Err(e) => {
                self.status = format!("Could not delete note: {}", e);
                println!("NOTES_DELETE_ERROR rel={} err={}", rel, e);
                self.refresh();
                return;
            }
        }
        self.refresh();
        self.selected = self.visible().first().map(|n| n.rel.clone());
        self.load_selected();
    }

    fn move_note(&mut self, rel: &str, folder: Option<&str>) {
        if !self.save_now() {
            return;
        }
        let base = rel.rsplit('/').next().unwrap_or(rel).to_string();
        let dir = match folder {
            Some(f) => notes_dir().join(f),
            None => notes_dir(),
        };
        let _ = std::fs::create_dir_all(&dir);
        let mut dest = dir.join(&base);
        let mut n = 1;
        while path_taken(&dest) && dest != notes_dir().join(rel) {
            dest = dir.join(format!("{}-{}.md", base.trim_end_matches(".md"), n));
            n += 1;
        }
        if dest == notes_dir().join(rel) {
            return;
        }
        if std::fs::rename(notes_dir().join(rel), &dest).is_ok() {
            let new_rel = match folder {
                Some(f) => format!("{}/{}", f, dest.file_name().unwrap().to_string_lossy()),
                None => dest.file_name().unwrap().to_string_lossy().to_string(),
            };
            for p in self.meta.pinned.iter_mut() {
                if p == rel {
                    *p = new_rel.clone();
                }
            }
            if let Some(c) = self.meta.created.remove(rel) {
                self.meta.created.insert(new_rel.clone(), c);
            }
            save_meta(&self.meta);
            self.status = match folder {
                Some(f) => format!("Moved to {}", f),
                None => "Moved to Notes".into(),
            };
            println!("NOTES_MOVE rel={} to={}", rel, new_rel);
            self.refresh();
            self.selected = Some(new_rel);
            self.load_selected();
        }
    }

    /// Create a folder at the top level (`parent` None, the
    /// "New Folder" button) or inside `parent` ("New Subfolder"
    /// on a folder's context menu). The typed name is a single
    /// component: '/' and leading '.' are rejected.
    fn create_folder(&mut self, parent: Option<&str>, name: &str) {
        let Some(path) = join_folder(parent, name) else {
            self.status = "Folder needs a name (no '/' or leading '.')".into();
            return;
        };
        if path_taken(&notes_dir().join(&path)) {
            self.status = format!("Folder {} already exists", path);
            return;
        }
        if std::fs::create_dir_all(notes_dir().join(&path)).is_err() {
            self.status = format!("Could not create folder {}", path);
            return;
        }
        self.refresh();
        self.filter = Filter::Folder(path.clone());
        // v0.0.169: the new folder can sort past the
        // fold; reveal its row.
        self.reveal_filter();
        self.status = format!("Folder {} created", path);
        println!("NOTES_FOLDER_NEW name={}", path);
        self.publish_menus();
    }

    /// Rename folder `old` (a full path) to the single name
    /// `new_name`, keeping its parent: renaming "Work/Projects"
    /// to "Archive" gives "Work/Archive", subtree and all.
    fn rename_folder(&mut self, old: &str, new_name: &str) {
        if !self.save_now() {
            return;
        }
        let Some(new) = rename_target(old, new_name) else {
            self.status = "Cannot rename to that name".into();
            return;
        };
        if path_taken(&notes_dir().join(&new)) {
            self.status = format!("Folder {} already exists", new);
            return;
        }
        if std::fs::rename(notes_dir().join(old), notes_dir().join(&new)).is_err() {
            self.status = format!("Could not rename folder {}", old);
            self.refresh();
            return;
        }
        for p in self.meta.pinned.iter_mut() {
            if let Some(rewritten) = rewrite_folder_prefix(p, old, &new) {
                *p = rewritten;
            }
        }
        let keys: Vec<String> = self
            .meta
            .created
            .keys()
            .filter(|k| rewrite_folder_prefix(k, old, &new).is_some())
            .cloned()
            .collect();
        for k in keys {
            if let Some(v) = self.meta.created.remove(&k) {
                let rewritten = rewrite_folder_prefix(&k, old, &new).unwrap();
                self.meta.created.insert(rewritten, v);
            }
        }
        save_meta(&self.meta);
        if let Filter::Folder(f) = &self.filter {
            if let Some(rewritten) = rewrite_folder_prefix(f, old, &new) {
                self.filter = Filter::Folder(rewritten);
            }
        }
        if let Some(sel) = &self.selected {
            if let Some(rewritten) = rewrite_folder_prefix(sel, old, &new) {
                self.selected = Some(rewritten);
            }
        }
        self.status = format!("Folder renamed to {}", new);
        println!("NOTES_FOLDER_RENAME {} -> {}", old, new);
        self.refresh();
        self.publish_menus();
    }

    fn delete_folder(&mut self, name: &str) {
        if !valid_folder_path(name) {
            return;
        }
        // macOS: deleting a folder sends its notes — including
        // every subfolder's notes — to Recently Deleted, and the
        // whole subtree goes away.
        let keep = self.selected.clone();
        let notes: Vec<String> = self
            .notes
            .iter()
            .filter(|n| in_folder_tree(&n.rel, name))
            .map(|n| n.rel.clone())
            .collect();
        let mut all_moved = true;
        for rel in &notes {
            if !self.delete_note(rel) {
                all_moved = false;
            }
            self.selected = keep.clone();
        }
        // Only an emptied subtree is removed. A note that
        // failed to move, or any non-note file (an image, an
        // attachment), keeps the folder: remove_dir_all here
        // permanently deleted both while claiming the notes
        // were safely in Recently Deleted.
        let folder_path = notes_dir().join(name);
        let kept_files = !all_moved || dir_has_files(&folder_path);
        if !kept_files {
            let _ = std::fs::remove_dir_all(&folder_path);
        }
        if let Filter::Folder(f) = &self.filter {
            if in_folder_tree(f, name) {
                self.filter = Filter::All;
            }
        }
        self.status = if kept_files {
            format!(
                "Folder {} kept: notes moved to Recently Deleted, other files remain",
                name
            )
        } else {
            format!("Folder {} deleted (notes in Recently Deleted)", name)
        };
        println!("NOTES_FOLDER_DELETE name={}", name);
        self.refresh();
        // Keep the selection when it survived outside the subtree.
        let keep_alive = keep
            .as_ref()
            .map(|rel| {
                self.notes
                    .iter()
                    .chain(self.trash.iter())
                    .any(|n| &n.rel == rel)
            })
            .unwrap_or(false);
        if keep_alive {
            self.selected = keep;
        } else {
            self.selected = self.visible().first().map(|n| n.rel.clone());
            self.load_selected();
        }
        self.publish_menus();
    }

    fn export_selected(&mut self, ext: &str) {
        if !self.save_now() {
            return;
        }
        let Some(rel) = self.selected.clone() else {
            self.status = "No note selected".into();
            return;
        };
        let title = self
            .notes
            .iter()
            .chain(self.trash.iter())
            .find(|n| n.rel == rel)
            .map(|n| n.title.clone())
            .unwrap_or_else(|| "note".into());
        let dest =
            markhor_core::home_dir()
                .join("Documents")
                .join(format!("{}.{}", common::slug(&title), ext));
        match export_note(&rel, &dest) {
            Ok(p) => {
                self.status = format!("Exported to {}", p);
                println!("NOTES_EXPORT rel={} path={}", rel, p);
            }
            Err(e) => self.status = format!("Export failed: {}", e),
        }
    }

    // ---- formatting ----

    fn wrap_selection(&mut self, marker: &str) {
        if self.selected.is_none() {
            return;
        }
        let (lo, hi) = match self.editor.sel() {
            Some(r) => r,
            None => {
                // No selection: wrap the word at the cursor, or
                // insert an empty pair and place the cursor in it.
                let text = &self.editor.text;
                let mut lo = self.editor.cursor;
                while lo > 0
                    && !text[..lo]
                        .chars()
                        .last()
                        .map(|c| c.is_whitespace())
                        .unwrap_or(true)
                {
                    lo -= text[..lo].chars().last().unwrap().len_utf8();
                }
                let mut hi = self.editor.cursor;
                while hi < text.len()
                    && !text[hi..]
                        .chars()
                        .next()
                        .map(|c| c.is_whitespace())
                        .unwrap_or(true)
                {
                    hi += text[hi..].chars().next().unwrap().len_utf8();
                }
                (lo, hi)
            }
        };
        let inner = self.editor.text[lo..hi].to_string();
        // Toggle off when already wrapped.
        let before = &self.editor.text[..lo];
        let after = &self.editor.text[hi..];
        if before.ends_with(marker) && after.starts_with(marker) {
            self.editor.anchor = Some(lo - marker.len());
            self.editor.cursor = hi + marker.len();
            self.editor.insert(&inner);
        } else {
            self.editor.anchor = Some(lo);
            self.editor.cursor = hi;
            self.editor
                .insert(&format!("{}{}{}", marker, inner, marker));
        }
        self.dirty_since = Some(std::time::Instant::now());
        self.focus_editor = true;
    }

    fn line_prefix_toggle(&mut self, prefix: &str) {
        if self.selected.is_none() {
            return;
        }
        let text = self.editor.text.clone();
        let ls = text[..self.editor.cursor]
            .rfind('\n')
            .map(|i| i + 1)
            .unwrap_or(0);
        let le = text[self.editor.cursor..]
            .find('\n')
            .map(|i| self.editor.cursor + i)
            .unwrap_or(text.len());
        let line = &text[ls..le];
        let new_line = if let Some(rest) = line.strip_prefix(prefix) {
            rest.to_string()
        } else if prefix == "## " && line.starts_with("# ") {
            format!("## {}", &line[2..])
        } else if prefix.starts_with("- [")
            && (line.starts_with("- [ ] ") || line.starts_with("- [x] "))
        {
            line[6..].to_string()
        } else if prefix == "- " && line.starts_with("- [") {
            format!("- {}", &line[6..])
        } else {
            // Replace an existing heading marker when applying one.
            let stripped = line.trim_start_matches('#');
            let stripped = if line.starts_with('#') {
                stripped.trim_start()
            } else {
                line
            };
            format!("{}{}", prefix, stripped)
        };
        self.editor.anchor = Some(ls);
        self.editor.cursor = le;
        let col = self.editor.cursor;
        self.editor.insert(&new_line);
        self.editor.cursor = (ls + new_line.len()).min(col + prefix.len());
        self.dirty_since = Some(std::time::Instant::now());
        self.focus_editor = true;
    }

    fn toggle_checklist_at(&mut self, byte: usize) {
        // byte = start of the logical line in the text.
        let text = self.editor.text.clone();
        if text[byte..].starts_with("- [ ] ") {
            self.editor.anchor = Some(byte);
            self.editor.cursor = byte + 6;
            self.editor.insert("- [x] ");
        } else if text[byte..].starts_with("- [x] ") || text[byte..].starts_with("- [X] ") {
            self.editor.anchor = Some(byte);
            self.editor.cursor = byte + 6;
            self.editor.insert("- [ ] ");
        } else {
            return;
        }
        self.dirty_since = Some(std::time::Instant::now());
        println!("NOTES_CHECKLIST_TOGGLE at={}", byte);
    }

    /// Directory relative image paths resolve against first:
    /// the selected note's own folder (notes root at top level).
    fn note_dir(&self) -> PathBuf {
        match self.selected.as_deref().and_then(folder_of_rel) {
            Some(f) => notes_dir().join(f),
            None => notes_dir(),
        }
    }

    /// Insert a block (table template / image line) on its own
    /// lines at the cursor, replacing any selection. A block
    /// never lands on the title line: inserting from the title
    /// moves to the end of that line first. Returns the byte
    /// offset where the block starts.
    fn insert_block(&mut self, block: &str) -> usize {
        let lo = self
            .editor
            .sel()
            .map(|(lo, _)| lo)
            .unwrap_or(self.editor.cursor);
        if !self.editor.text[..lo].contains('\n') {
            // Cursor/selection is in the title line.
            if self.editor.text.is_empty() {
                self.editor.anchor = None;
                self.editor.cursor = 0;
                let s = format!("Untitled Note\n{}", block);
                self.editor.insert(&s);
                self.dirty_since = Some(std::time::Instant::now());
                self.focus_editor = true;
                return "Untitled Note\n".len();
            }
            let eol = self.editor.text.find('\n').unwrap_or(self.editor.text.len());
            self.editor.anchor = None;
            self.editor.cursor = eol;
        }
        let cur = self.editor.cursor;
        let before_nl = cur > 0 && !self.editor.text[..cur].ends_with('\n');
        // Always end the block with a newline (unless one is
        // already there) so typing afterwards starts a fresh
        // line instead of appending to the block's last line.
        let after_nl = cur >= self.editor.text.len()
            || !self.editor.text[cur..].starts_with('\n');
        let mut s = String::new();
        if before_nl {
            s.push('\n');
        }
        let block_start = cur + s.len();
        s.push_str(block);
        if after_nl {
            s.push('\n');
        }
        self.editor.insert(&s);
        self.dirty_since = Some(std::time::Instant::now());
        self.focus_editor = true;
        block_start
    }

    fn insert_table(&mut self) {
        if self.selected.is_none() {
            return;
        }
        let start = self.insert_block("| Column 1 | Column 2 |\n| --- | --- |\n| Cell | Cell |");
        // Select the first header cell so typing replaces it.
        self.editor.anchor = Some(start + 2);
        self.editor.cursor = start + 2 + "Column 1".len();
        self.status = "Table inserted".into();
        println!("NOTES_TABLE_INSERT at={}", start);
    }

    fn insert_image(&mut self, path: &str) {
        if self.selected.is_none() {
            return;
        }
        let path = path.trim();
        if path.is_empty() {
            self.status = "Image needs a path".into();
            return;
        }
        let alt = std::path::Path::new(path)
            .file_stem()
            .map(|s| s.to_string_lossy().replace(['[', ']'], ""))
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| "image".to_string());
        let shown = if path.contains(char::is_whitespace) {
            format!("<{}>", path)
        } else {
            path.to_string()
        };
        let start = self.insert_block(&format!("![{}]({})", alt, shown));
        self.status = "Image inserted".into();
        println!("NOTES_IMAGE_INSERT at={} path={}", start, path);
    }

    fn word_count(&self) -> (usize, usize) {
        (
            self.editor.text.split_whitespace().count(),
            self.editor.text.chars().count(),
        )
    }
}


/// v0.0.187 Notes empty-state geometry. Audit:
/// the No Notes state used the fixed 600 px box
/// centred at (sw+w)/2, so at narrow widths it
/// clipped past the editor pane (at 700 wide:
/// box 200..800 against the 300..700 pane, over
/// the sidebar and past the window edge). The
/// centre itself was the pane centre, so the
/// default 980 geometry is exact. Neighbour
/// audit at font_size 17 / narrow: the format
/// toolbar's eight fixed buttons (610 px with
/// gaps) ran past the window at 700 wide (the
/// last buttons unreachable) and their labels
/// ellipsised at large text, the Folders /
/// sort / PINNED / NOTES headings were
/// unbounded draw_text, the New Folder and
/// sidebar-footer buttons ellipsised their
/// labels at large text, and the search /
/// folder / note-row / list-empty / editor /
/// status text and hit widths (sw-28, sw-16,
/// sw-tx-20, sw-40, sw-32, ew, ew+16) could go
/// negative at degenerate widths. Now the empty
/// box is capped at notes_empty_max_width and
/// centred on the pane, the toolbar/footer
/// buttons grow to their measured labels
/// (floors keep default geometry) and shrink
/// inside their pane (bounded_button_row_gap),
/// headings ellipsise inside the sidebar, and
/// text/hit widths clamp at 0. Pure;
/// NOTES_EMPTY / NOTES_TOOLBAR log it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct EmptyGeom {
    cx: i32,
    w: i32,
}

fn notes_empty_geom(px: i32, pw: i32,
                    m: &markhor_theme::Metrics) -> EmptyGeom {
    let pw = pw.max(0);
    EmptyGeom {
        cx: px + pw / 2,
        w: m.notes_empty_max_width.max(0).min(pw),
    }
}

/// Pane text width past a fixed inset, clamped at
/// 0 (was pw-inset, negative at degenerate widths).
fn pane_text_w(pw: i32, inset: i32) -> i32 {
    (pw - inset).max(0)
}

/// v0.0.204 bounded sidebar width: the one
/// geometry fn for paint and hits. The fixed
/// notes_sidebar_width (300) left ew=124 at
/// narrow 480, so the 8 format buttons
/// shrank to 3-13 px (every label "...",
/// B/I hits 3-4 px, bounded but unusable).
/// Now the editor reserve
/// (notes_editor_min_width, 304, plus the
/// 28+28 editor insets) is honoured first:
/// below w=660 the sidebar shrinks 1:1 so
/// ew stays 304, never past
/// notes_sidebar_min_width (120, reached
/// exactly at 480). At/above 660 the old
/// width is exact (980: sw=300, ew=624,
/// toolbar total 610). A sidebar minimum
/// above the reserve wins (explicit user
/// floor); editor_min 0 restores the fixed
/// sidebar. Pure; NOTES_TOOLBAR logs sw.
fn notes_sidebar_w(w: i32, m: &markhor_theme::Metrics) -> i32 {
    let w = w.max(0);
    let reserve = w - 56 - m.notes_editor_min_width.max(0);
    let floor = m.notes_sidebar_min_width.max(0).min(w);
    m.notes_sidebar_width.max(0)
        .min(reserve.max(floor))
        .min(w)
}

/// Format-toolbar natural widths (pure half):
/// each button keeps its old fixed width as a
/// floor and grows to its measured label width,
/// so default geometry is exact and large text
/// never ellipsises while the pane can afford
/// it. bounded_button_row_gap then shrinks the
/// row inside the editor width at narrow widths.
/// Wrap toolbar buttons into rows at natural width instead
/// of shrinking labels to "Hea…/Che…" (audit S13-091).
fn toolbar_rows(widths: &[i32], ew: i32, gap: i32) -> Vec<Vec<usize>> {
    let mut rows: Vec<Vec<usize>> = Vec::new();
    let mut row: Vec<usize> = Vec::new();
    let mut x = 0;
    for (i, w) in widths.iter().enumerate() {
        let w = (*w).min(ew.max(0));
        if !row.is_empty() && x + gap + w > ew {
            rows.push(std::mem::take(&mut row));
            x = 0;
        }
        if !row.is_empty() { x += gap; }
        x += w;
        row.push(i);
    }
    if !row.is_empty() { rows.push(row); }
    if rows.is_empty() { rows.push(Vec::new()); }
    rows
}

/// Largest editor scroll (line units) that still shows the
/// last line at the bottom of the viewport.
fn editor_max_scroll(offsets: &[f64], view_h: f64) -> usize {
    if offsets.is_empty() { return 0; }
    let last = *offsets.last().unwrap();
    offsets.iter().position(|o| last - o <= view_h).unwrap_or(offsets.len() - 1)
}

/// Free vs cursor-following scroll, pure for tests.
fn resolve_editor_scroll(scroll: usize, cursor_line: usize, follow: bool,
                         offsets: &[f64], view_h: f64, line: f64) -> usize {
    let max = editor_max_scroll(offsets, view_h);
    if !follow { return scroll.min(max); }
    let mut sc = scroll.min(offsets.len().saturating_sub(1));
    if cursor_line < sc { sc = cursor_line; }
    while sc < cursor_line && offsets.get(cursor_line).copied().unwrap_or(0.0)
        - offsets.get(sc).copied().unwrap_or(0.0) > view_h - line {
        sc += 1;
    }
    sc
}

fn toolbar_natural(floors: &[i32], measured: &[i32]) -> Vec<i32> {
    floors.iter().zip(measured.iter())
        .map(|(f, m)| (*f).max(*m).max(0)).collect()
}

impl Notes {
    /// v0.0.43: retained-scene draw. Nodes: backdrop /
    /// sidebar (search, folders, note list) / editor pane
    /// (toolbar + text, one node this tranche) / status
    /// strip / modal dialog overlay when open. Typing
    /// repaints editor + status only; selection repaints
    /// sidebar + editor; search typing repaints sidebar;
    /// an unchanged frame paints/presents 0.
    fn draw(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        let gen = self.theme.generation;
        let sw = notes_sidebar_w(w, &m);
        // v0.0.71: clamp the list offset so deletions,
        // filtering or resizing cannot strand it past the
        // end (the wheel used to run it unbounded).
        let max_off = (self.visible().len() as i32
            - list_visible_rows(h, self.folders.len(), &self.theme.metrics)).max(0);
        self.list_scroll = self.list_scroll.clamp(0, max_off);
        // v0.0.169: clamp the folder-tree offset the
        // same way (deletions/resizing cannot strand it).
        let folder_max = folder_geom(sw, h, self.folders.len(), self.folder_scroll, &m).max_off;
        self.folder_scroll = self.folder_scroll.clamp(0, folder_max);
        let base = |id: u64, b: Bounds, extra: &dyn Fn(&mut VersionBuilder)| -> NodeSpec {
            let mut v = VersionBuilder::new();
            v.u64(gen).str(&t.mode).u64(id);
            extra(&mut v);
            NodeSpec::new(id, b, v.finish())
        };
        let caret = (!self.focus_editor || self.dialog.is_some())
            && markhor_appkit::caret_visible(&m, markhor_appkit::monotonic_ms());
        let focused = self.tracker.focused.clone().unwrap_or_default();
        let mut specs: Vec<NodeSpec> = Vec::new();
        specs.push(base(1, Bounds::new(0, 0, w, h), &|_| {}));
        {
            let b = Bounds::new(0, 0, sw, h);
            let ctl = self.ctl_fp(b);
            let mut meta: Vec<String> = Vec::new();
            for n in self.notes.iter().chain(self.trash.iter()) {
                meta.push(format!("{}|{}|{}|{}|{}", n.rel, n.title, n.preview, n.mtime, n.pinned));
            }
            let side = (self.query.text.clone(), self.query.cursor, self.query.sel(),
                self.focus_editor, format!("{:?}", self.filter), self.folders.clone(),
                self.selected.clone().unwrap_or_default(), self.list_scroll,
                self.meta.sort.clone(), focused.clone(), self.scrollbar_shown(&m),
                self.folder_scroll, self.folder_scrollbar_shown(&m));
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&side.0).u64(side.1 as u64);
                match side.2 { Some((a, b2)) => { v.u64(a as u64).u64(b2 as u64); } None => { v.i64(-1); } }
                v.bool(side.3).str(&side.4);
                for f in &side.5 { v.str(f); }
                v.str(&side.6).i32(side.7).str(&side.8).str(&side.9).bool(caret).bool(side.10)
                    .i32(side.11).bool(side.12);
                for line in &meta { v.str(line); }
            }));
        }
        {
            let b = Bounds::new(sw, 0, (w - sw).max(0), (h - 36).max(0));
            let ctl = self.ctl_fp(b);
            let pinned = self.selected.as_ref()
                .and_then(|rel| self.notes.iter().find(|n| &n.rel == rel))
                .map(|n| n.pinned).unwrap_or(false);
            let ed = (self.selected.clone().unwrap_or_default(), self.editor.text.clone(),
                self.editor.cursor, self.editor.sel(), self.focus_editor, self.scroll,
                pinned, focused.clone());
            specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&ed.0).str(&ed.1).u64(ed.2 as u64);
                match ed.3 { Some((a, b2)) => { v.u64(a as u64).u64(b2 as u64); } None => { v.i64(-1); } }
                v.bool(ed.4).i32(ed.5).bool(ed.6).str(&ed.7);
            }));
        }
        {
            let b = Bounds::new(sw, (h - 36).max(0), (w - sw).max(0), 36.min(h));
            let ctl = self.ctl_fp(b);
            let st = (self.selected.is_some(), self.dirty_since.is_some(),
                self.status.clone(), self.editor.text.clone());
            specs.push(base(4, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).bool(st.0).bool(st.1).str(&st.2).str(&st.3);
            }));
        }
        if let Some(dlg) = &self.dialog {
            let b = Bounds::new(0, 0, w, h);
            let ctl = self.ctl_fp(b);
            let d = (dlg.title.clone(), dlg.message.clone(), dlg.ok_label.clone(),
                dlg.field.as_ref().map(|f| (f.text.clone(), f.cursor, f.sel())),
                focused.clone());
            specs.push(base(5, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&d.0).str(&d.1).str(&d.2);
                match &d.3 {
                    Some((text, cursor, sel)) => {
                        v.str(text).u64(*cursor as u64);
                        match sel { Some((a, b2)) => { v.u64(*a as u64).u64(*b2 as u64); } None => { v.i64(-1); } }
                    }
                    None => { v.i64(-1); }
                }
                v.str(&d.4).bool(caret);
            }));
        }
        self.hits_painted = false;
        let bounds: std::collections::HashMap<u64, Bounds> =
            specs.iter().map(|s| (s.id, s.bounds)).collect();
        let mut scene = std::mem::take(&mut self.scene);
        // Present via changed-block diff (v0.0.38 pattern):
        // adjacent node damage would otherwise merge into
        // one bounding present (display+history on equals).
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

    /// v0.0.43 scene: fingerprint of control states (hover /
    /// pressed / focused / disabled) for hit regions from the
    /// previous frame intersecting `b`, so a hover change
    /// repaints only the node(s) containing that control.
    fn ctl_fp(&self, b: markhor_render::scene::Bounds) -> u64 {
        use markhor_render::scene::VersionBuilder;
        let mut v = VersionBuilder::new();
        for (x, y, w, h, action) in &self.hits.list {
            if *x < b.x + b.w && b.x < x + w && *y < b.y + b.h && b.y < y + h {
                let st = self.tracker.state(&self.hits, action);
                // Only pointer/keyboard states hash: the
                // hit list itself grows/shrinks with
                // content (a new history row) and disabled
                // flags lag one frame behind the state
                // change that caused them; both are already
                // covered by the node's own fingerprint.
                if st.hovered || st.pressed || st.focused {
                    v.str(action).bool(st.hovered).bool(st.pressed).bool(st.focused).bool(st.disabled);
                }
            }
        }
        v.finish()
    }

    fn draw_body(&mut self, ctx: cairo::Context, m: markhor_theme::Metrics, t: markhor_theme::Theme) {
        let (w, h) = (self.w, self.h);
        {
            markhor_render::set(&ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            // Sidebar.
            let sw = notes_sidebar_w(w, &m);
            markhor_render::set(&ctx, t.colors.c(&t.colors.surface).with_alpha(0.65));
            ctx.rectangle(0.0, 0.0, sw as f64, h as f64);
            let _ = ctx.fill();
            markhor_render::set(&ctx, t.colors.c(&t.colors.border).with_alpha(0.7));
            ctx.rectangle((sw - 1) as f64, 0.0, 1.0, h as f64);
            let _ = ctx.fill();
            markhor_appkit::search_field(
                &ctx, &mut self.hits, 14, 14, pane_text_w(sw, 28),
                &self.query.text, self.query.cursor,
                !self.focus_editor, "Search notes",
                "field:search", Some("field:search:clear"), &m, &t);
            // Folders.
            let mut y = folder_header_y(&m);
            // v0.0.187: New Folder grows to its
            // measured label (110 floor, right edge
            // sw-14 exact at default); the heading
            // ellipsises before it.
            let nf_w = 110.max(markhor_appkit::button_width(&ctx, "New Folder", &m))
                .min(pane_text_w(sw, 28));
            let nf_x = sw - 14 - nf_w;
            markhor_render::draw_text_box(
                &ctx,
                16.0,
                y as f64,
                pane_text_w(nf_x - 16, m.spacing_sm) as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text_secondary),
                "Folders",
                false,
            );
            markhor_appkit::button(
                &ctx,
                &mut self.hits,
                nf_x,
                y - 6,
                nf_w,
                "New Folder",
                false,
                "folder:new",
                &m,
                &t,
            );
            y = folder_tree_top(&m);
            // v0.0.169: the tree scrolls in px inside its
            // capped viewport (folder_geom), clipped;
            // rows outside are skipped, partial rows at
            // the edges clip, and hits register only the
            // visible part so Tab/clicks never land on a
            // row that is not painted. When the tree fits
            // the cap every row paints exactly where it
            // did before (no thumb).
            let fg = folder_geom(sw, h, self.folders.len(), self.folder_scroll, &m);
            debug_assert_eq!(y, fg.top);
            let folder_off = self.folder_scroll.clamp(0, fg.max_off);
            let log = format!(
                "folders={} rows={} top={} view_h={} content_h={} max_off={} offset={} thumb_y={} thumb_h={} track_x={} list_top={}",
                self.folders.len(), fg.rows, fg.top, fg.view_h, fg.content_h,
                fg.max_off, folder_off, fg.thumb_y, fg.thumb_h, fg.track_x, fg.list_top);
            if log != self.folder_log {
                println!("NOTES_FOLDERS {}", log);
                self.folder_log = log;
            }
            // Folder tree: self.folders is already in tree order
            // (parent, then its subtree); rows show the leaf name
            // indented by depth. The count is the notes directly
            // in that folder — matching what selecting the row
            // lists, and how macOS Notes counts (subfolder notes
            // count on their own row; All Notes is the total).
            let mut folder_rows: Vec<(String, String, usize, usize)> =
                vec![("all".into(), "All Notes".into(), self.notes.len(), 0)];
            {
                let now = markhor_appkit::now_unix().max(0) as u64;
                for (kind, label) in SMART_FOLDERS {
                    let count = self.notes.iter().filter(|n| smart_match(kind, n, now)).count();
                    folder_rows.push((format!("smart:{}", kind), label.into(), count, 0));
                }
            }
            for f in &self.folders {
                let count = self
                    .notes
                    .iter()
                    .filter(|n| n.folder() == Some(f.as_str()))
                    .count();
                folder_rows.push((
                    format!("folder:{}", f),
                    folder_leaf(f).to_string(),
                    count,
                    folder_depth(f),
                ));
            }
            folder_rows.push((
                "trash".into(),
                "Recently Deleted".into(),
                self.trash.len(),
                0,
            ));
            ctx.save().unwrap();
            ctx.rectangle(0.0, fg.top as f64, sw as f64, fg.view_h as f64);
            ctx.clip();
            for (i, (id, label, count, depth)) in folder_rows.iter().enumerate() {
                let y = fg.top - folder_off + i as i32 * folder_pitch(&m);
                if y + m.list_row_height <= fg.top || y >= fg.top + fg.view_h {
                    continue;
                }
                let active = match (&self.filter, id.as_str()) {
                    (Filter::All, "all") => true,
                    (Filter::Trash, "trash") => true,
                    (Filter::Smart(kind), _) => id == &format!("smart:{}", kind),
                    (Filter::Folder(f), _) => id == &format!("folder:{}", f),
                    _ => false,
                };
                if active {
                    markhor_render::fill_rounded(
                        &ctx,
                        8.0,
                        y as f64,
                        pane_text_w(sw, 16) as f64,
                        m.list_row_height as f64,
                        m.selection_radius,
                        t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA),
                    );
                }
                // Indent subfolders by one spacing step per level,
                // from the same base inset as the top-level rows.
                // Text inset 12 from the bubble edge (v0.0.31).
                let label_x = 20.0 + (*depth as i32 * m.spacing_md) as f64;
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    label_x,
                    y as f64,
                    ((sw - 60) as f64 - label_x).max(0.0),
                    m.list_row_height as f64,
                    &m.font_family,
                    m.font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text),
                    label,
                    false,
                );
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    (sw - 60) as f64,
                    y as f64,
                    40.0,
                    m.list_row_height as f64,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    &count.to_string(),
                    true,
                );
                // Visible-part hit only.
                let hy = y.max(fg.top);
                let vh = (y + m.list_row_height).min(fg.top + fg.view_h) - hy;
                if vh >= m.spacing_sm {
                    self.hits.push(8, hy, pane_text_w(sw, 16), vh, &format!("filter:{}", id));
                }
            }
            ctx.restore().unwrap();
            // v0.0.169 folder-tree scrollbar thumb (shared
            // geometry with the press hit-test).
            if fg.max_off > 0 && self.folder_scrollbar_shown(&m) {
                markhor_render::fill_rounded(
                    &ctx,
                    fg.track_x as f64,
                    fg.thumb_y as f64,
                    6.0,
                    fg.thumb_h as f64,
                    m.radius_xs,
                    t.colors.c(&t.colors.text_secondary).with_alpha(0.7),
                );
            }
            let mut y = fg.top + fg.view_h;
            y += m.spacing_sm;
            markhor_render::set(&ctx, t.colors.c(&t.colors.border).with_alpha(0.7));
            ctx.rectangle(14.0, y as f64, pane_text_w(sw, 28) as f64, 1.0);
            let _ = ctx.fill();
            y += 1 + m.spacing_sm;
            let sort_label = match self.meta.sort.as_str() {
                "created" => "by Date Created",
                "title" => "by Title",
                _ => "by Date Edited",
            };
            markhor_render::draw_text_box(
                &ctx,
                16.0,
                y as f64,
                pane_text_w(sw, 32) as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text_secondary),
                &format!("Notes {}", sort_label),
                false,
            );
            y += m.dense_row_height;
            // Notes list.
            let list = self.visible();
            let list_top = y;
            debug_assert_eq!(list_top, list_top_y(h, self.folders.len(), &m));
            let mut shown_pinned_header = false;
            let mut shown_notes_header = false;
            let mut idx = 0usize;
            for note in &list {
                if idx < self.list_scroll.max(0) as usize {
                    idx += 1;
                    continue;
                }
                idx += 1;
                if note.pinned && !shown_pinned_header && self.filter != Filter::Trash {
                    markhor_render::draw_text_box(
                        &ctx,
                        16.0,
                        y as f64,
                        pane_text_w(sw, 32) as f64,
                        &m.font_family,
                        m.small_font_size,
                        markhor_render::Weight::Semibold,
                        t.colors.c(&t.colors.text_secondary),
                        "PINNED",
                        false,
                    );
                    y += m.spacing_lg + m.spacing_xs;
                    shown_pinned_header = true;
                }
                if !note.pinned && shown_pinned_header && !shown_notes_header {
                    markhor_render::draw_text_box(
                        &ctx,
                        16.0,
                        y as f64,
                        pane_text_w(sw, 32) as f64,
                        &m.font_family,
                        m.small_font_size,
                        markhor_render::Weight::Semibold,
                        t.colors.c(&t.colors.text_secondary),
                        "NOTES",
                        false,
                    );
                    y += m.spacing_lg + m.spacing_xs;
                    shown_notes_header = true;
                }
                if y > h - 110 {
                    break;
                }
                let active = self.selected.as_deref() == Some(note.rel.as_str());
                if active {
                    markhor_render::fill_rounded(
                        &ctx,
                        8.0,
                        y as f64,
                        pane_text_w(sw, 16) as f64,
                        (m.card_row_height - 8) as f64,
                        m.selection_radius,
                        t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA),
                    );
                }
                if note.pinned {
                    // Pin glyph: accent dot + stem (drawn, no emoji).
                    ctx.new_path();
                    ctx.arc(18.0, (y + 15) as f64, 3.5, 0.0, std::f64::consts::TAU);
                    markhor_render::set(&ctx, t.colors.c(&t.colors.accent));
                    let _ = ctx.fill();
                    ctx.rectangle(17.2, (y + 18) as f64, 1.6, 6.0);
                    let _ = ctx.fill();
                }
                let tx = if note.pinned { 28 } else { 20 };
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    tx as f64,
                    (y + m.spacing_sm) as f64,
                    pane_text_w(sw - tx, 20) as f64,
                    (m.list_row_height - 6) as f64,
                    &m.font_family,
                    m.font_size,
                    markhor_render::Weight::Semibold,
                    t.colors.c(&t.colors.text),
                    &note.title,
                    false,
                );
                let dt = markhor_appkit::civil_from_days((note.mtime / 86400) as i64);
                let folder_tag = note
                    .folder()
                    .map(|f| format!("{} · ", f))
                    .unwrap_or_default();
                let when = format!(
                    "{:04}-{:02}-{:02}  {}{}",
                    dt.y,
                    dt.m,
                    dt.d,
                    folder_tag,
                    preview_text(&note.preview)
                );
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    20.0,
                    (y + m.spacing_sm + m.list_row_height - 6) as f64,
                    pane_text_w(sw, 40) as f64,
                    (m.dense_row_height) as f64,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    &when,
                    false,
                );
                self.hits
                    .push(8, y, pane_text_w(sw, 16), m.card_row_height - 8, &format!("note:{}", note.rel));
                y += list_row_pitch(&m);
            }
            if list.is_empty() {
                let (title, hint) = if self.filter == Filter::Trash {
                    (
                        "No Recently Deleted",
                        "Deleted notes stay here until you delete them forever.",
                    )
                } else if !self.query.text.is_empty() {
                    ("No Results", "No note title or body matches your search.")
                } else {
                    ("No Notes", "Your notes will appear here.")
                };
                markhor_render::draw_text_multiline(
                    &ctx,
                    16.0,
                    (list_top + 8) as f64,
                    pane_text_w(sw, 32) as f64,
                    &m.font_family,
                    m.font_size,
                    markhor_render::Weight::Semibold,
                    t.colors.c(&t.colors.text_secondary),
                    title,
                    1,
                    false,
                );
                markhor_render::draw_text_multiline(
                    &ctx,
                    16.0,
                    (list_top + 32) as f64,
                    pane_text_w(sw, 32) as f64,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    hint,
                    3,
                    false,
                );
            }
            // v0.0.187: footer buttons grow to
            // their measured labels (floors keep
            // 14/132 exact at default) and shrink
            // inside the sidebar instead of
            // ellipsising / running past it.
            let second: Option<(&str, &str, i32)> =
                if self.filter == Filter::Trash && !self.trash.is_empty() {
                    Some(("Empty Recently Deleted", "trash:empty", 154))
                } else if self.filter != Filter::Trash && self.selected.is_some() {
                    Some(("Delete", "delete", 110))
                } else {
                    None
                };
            let mut foot_floors = vec![110];
            let mut foot_measured =
                vec![markhor_appkit::button_width(&ctx, "New Note", &m)];
            if let Some((label, _, floor)) = second {
                foot_floors.push(floor);
                foot_measured.push(markhor_appkit::button_width(&ctx, label, &m));
            }
            let foot = markhor_appkit::bounded_button_row_gap(
                &toolbar_natural(&foot_floors, &foot_measured),
                pane_text_w(sw, 28), m.spacing_sm, &m);
            markhor_appkit::button(
                &ctx, &mut self.hits, 14, h - 40, foot[0],
                "New Note", true, "new", &m, &t,
            );
            if let Some((label, action, _)) = second {
                markhor_appkit::button(
                    &ctx, &mut self.hits,
                    14 + foot[0] + m.spacing_sm, h - 40, foot[1],
                    label, false, action, &m, &t,
                );
            }
            // v0.0.71 notes-list scrollbar thumb (shared
            // geometry with the press hit-test), painted
            // over the rows only while shown.
            if self.scrollbar_shown(&m) {
                if let Some(sb) = list_scrollbar(
                    sw, h, self.folders.len(), list.len(), self.list_scroll, &m)
                {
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
            // Editor pane.
            let ex = sw + 28;
            let ew = (w - ex - 28).max(0);
            // v0.0.187 toolbar geometry, computed
            // in both branches so NOTES_TOOLBAR
            // logs the bound even on the empty
            // state: measured floors, shrunk
            // inside ew (exact 610 at default).
            let tools: [(&str, &str, i32); 8] = [
                ("B", "fmt:bold", 34),
                ("I", "fmt:italic", 34),
                ("Heading", "fmt:heading", 94),
                ("Checklist", "fmt:checklist", 104),
                ("Bullet", "fmt:bullet", 78),
                ("Table", "fmt:table", 70),
                ("Pin", "pin", 58),
                ("Export", "export:md", 82),
            ];
            let tool_floors: Vec<i32> =
                tools.iter().map(|x| x.2).collect();
            let tool_measured: Vec<i32> = tools.iter()
                .map(|x| markhor_appkit::button_width(&ctx, x.0, &m))
                .collect();
            // Measured label widths (old fixed floors wasted
            // ~90 px and forced a third row at 640 px).
            let _ = &tool_floors;
            let tool_widths: Vec<i32> = tool_measured.iter()
                .map(|w| (*w).max(34).min(ew.max(0))).collect();
            let tool_rows = toolbar_rows(&tool_widths, ew, m.spacing_sm);
            let tool_total: i32 = tool_widths.iter().sum::<i32>()
                + m.spacing_sm.max(0) * (tools.len() as i32 - 1);
            let tlog = format!(
                "sw={} ew={} total={} rows={} widths={}",
                sw, ew, tool_total, tool_rows.len(),
                tool_widths.iter().map(|x| x.to_string())
                    .collect::<Vec<_>>().join(","));
            if tlog != self.toolbar_log {
                println!("NOTES_TOOLBAR {}", tlog);
                self.toolbar_log = tlog;
            }
            if self.selected.is_none() {
                // v0.0.187: pane-bounded empty state
                // (notes_empty_geom; exact at 980).
                let g = notes_empty_geom(sw, w - sw, &m);
                let log = format!(
                    "px={} pw={} cx={} w={} ew={} toolbar_total={}",
                    sw, (w - sw).max(0), g.cx, g.w, ew, tool_total);
                if log != self.empty_log {
                    println!("NOTES_EMPTY {}", log);
                    self.empty_log = log;
                }
                let hint_bottom = markhor_appkit::empty_state_w(
                    &ctx,
                    &mut self.icons,
                    "accessories-text-editor",
                    "No Notes",
                    "Write your first note \u{2014} it saves as you type.",
                    g.cx as f64,
                    h as f64 / 2.0 - 44.0,
                    g.w as f64,
                    &m,
                    &t,
                );
                // 2026-12-30 substance pass: the empty state
                // carries its own CTA (same wired "new"
                // action as the sidebar button), centred on
                // the 16/20 spacing scale under the hint.
                let cta_w = markhor_appkit::button_width(&ctx, "+  New Note", &m).max(148);
                // Below the measured hint, not h/2+52: at
                // font_size 20 the fixed offset painted the
                // button over the hint text (round-6).
                markhor_appkit::button(
                    &ctx, &mut self.hits,
                    g.cx - cta_w / 2,
                    hint_bottom as i32 + m.spacing_md, cta_w,
                    "+  New Note", true, "new", &m, &t,
                );
            } else {
                // Format toolbar: natural widths, wrapping to a
                // second row rather than clipping labels.
                for (r, row) in tool_rows.iter().enumerate() {
                    let mut bx = ex;
                    let by = 14 + r as i32 * (m.button_height + 8);
                    for &i in row {
                        let (label, action, _) = tools[i];
                        markhor_appkit::button(&ctx, &mut self.hits, bx, by,
                            tool_widths[i], label, false, action, &m, &t);
                        bx += tool_widths[i] + m.spacing_sm;
                    }
                }
                let ey = 14 + tool_rows.len() as i32 * m.button_height
                    + (tool_rows.len() as i32 - 1).max(0) * 8 + 18;
                self.editor_top = ey;
                let lines = wrap_lines(
                    &ctx,
                    &self.editor.text,
                    ew as f64,
                    &m.font_family,
                    m.font_size + 1.0,
                );
                let kinds = classify_display(&lines, &self.editor.text);
                let table_widths =
                    table_widths_by_line(&ctx, &lines, &kinds, ew as f64, &m);
                let note_dir = self.note_dir();
                let notes_root = notes_dir();
                let offsets = line_offsets(
                    &lines,
                    &self.editor.text,
                    &m,
                    ew as f64,
                    &note_dir,
                    &notes_root,
                    &mut self.image_cache,
                );
                let cursor_line = lines
                    .iter()
                    .rposition(|(start, line)| {
                        *start <= self.editor.cursor && self.editor.cursor <= start + line.len()
                    })
                    .unwrap_or(0);
                // Height-aware scroll-to-cursor: table rows and
                // images are taller than one prose line, so a
                // line-count window would leave the cursor
                // below the fold.
                let view_h = (h - ey - 44) as f64;
                self.editor_max_scroll = editor_max_scroll(&offsets, view_h) as i32;
                let scroll = resolve_editor_scroll(self.scroll.max(0) as usize,
                    cursor_line, self.follow_cursor, &offsets, view_h, line_h(&m));
                self.scroll = scroll as i32;
                // Logical-line starts, for checklist hits + prefixes.
                // Line y positions come from line_offsets (shared
                // with editor_click): 1.45x line height, extra
                // paragraph/heading gaps (v0.0.31 T8).
                let base_off = offsets.get(scroll).copied().unwrap_or(0.0);
                // Clip to the editor pane so a partially
                // scrolled image/table cannot paint over the
                // toolbar or status line.
                // Editor hit FIRST: hits.at() searches in reverse,
                // so checkbox hits pushed during the line loop win
                // (audit S13-085: editor pushed last ate every tick).
                self.hits.push(ex - 8, ey - 8, (ew + 16).max(0), (h - ey - 36).max(0), "editor");
                if self.editor.text.is_empty() {
                    markhor_render::draw_text_box(&ctx, ex as f64, ey as f64, ew as f64, &m.font_family, m.font_size + 6.0, markhor_render::Weight::Bold, t.colors.c(&t.colors.text_secondary).with_alpha(0.55), "Title", false);
                }
                ctx.save().unwrap();
                ctx.rectangle((ex - 8) as f64, (ey - 8) as f64, (ew + 16).max(0) as f64, (h - ey - 36).max(0) as f64);
                ctx.clip();
                for (vi, (start, line)) in lines.iter().enumerate().skip(scroll) {
                    let ly = ey as f64 + offsets[vi] - base_off;
                    if ly > (h - 44) as f64 {
                        break;
                    }
                    // Table / image blocks render as blocks, not
                    // styled text; selection overlays the block
                    // and the caret maps into the raw line.
                    if kinds[vi] != LineKind::Normal {
                        let sel_hit = self
                            .editor
                            .sel()
                            .map(|(slo, shi)| shi > *start && slo < start + line.len())
                            .unwrap_or(false);
                        match &kinds[vi] {
                            LineKind::TableSeparator => {
                                // Zero height, never drawn as raw
                                // text; a caret on the boundary
                                // shows the cursor is in the raw
                                // separator line.
                                if self.focus_editor && vi == cursor_line {
                                    markhor_render::set(&ctx, t.colors.c(&t.colors.accent));
                                    ctx.rectangle(
                                        ex as f64,
                                        ly - (m.font_size + 1.0) / 2.0,
                                        1.8,
                                        m.font_size + 7.0,
                                    );
                                    let _ = ctx.fill();
                                }
                            }
                            LineKind::TableHeader { aligns, .. }
                            | LineKind::TableRow { aligns, .. } => {
                                let header =
                                    matches!(kinds[vi], LineKind::TableHeader { .. });
                                let zebra = matches!(
                                    kinds[vi],
                                    LineKind::TableRow { zebra: true, .. }
                                );
                                let widths = table_widths
                                    .get(&vi)
                                    .cloned()
                                    .unwrap_or_default();
                                let total_w: f64 = widths.iter().sum();
                                draw_table_row(
                                    &ctx, ex as f64, ly, &widths, aligns, header, zebra,
                                    line, &m, &t,
                                );
                                if sel_hit {
                                    markhor_render::set(
                                        &ctx,
                                        t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA),
                                    );
                                    ctx.rectangle(
                                        ex as f64,
                                        ly,
                                        total_w,
                                        table_row_h(&m),
                                    );
                                    let _ = ctx.fill();
                                }
                                if self.focus_editor && vi == cursor_line {
                                    let cx = table_caret_x(
                                        &ctx,
                                        ex as f64,
                                        line,
                                        &widths,
                                        aligns,
                                        header,
                                        self.editor.cursor.saturating_sub(*start),
                                        &m,
                                    );
                                    markhor_render::set(&ctx, t.colors.c(&t.colors.accent));
                                    ctx.rectangle(
                                        cx,
                                        ly + m.row_padding_y.max(0) as f64,
                                        1.8,
                                        m.font_size + 7.0,
                                    );
                                    let _ = ctx.fill();
                                }
                            }
                            LineKind::Image { alt, path } => {
                                let resolved =
                                    resolve_image_path(path, &note_dir, &notes_root);
                                match self.image_cache.get(&resolved) {
                                    Some(surf) => {
                                        let (dw, dh) = image_display_size(
                                            surf.width() as f64,
                                            surf.height() as f64,
                                            ew as f64,
                                            &m,
                                        );
                                        ctx.save().unwrap();
                                        markhor_render::rounded_rect(
                                            &ctx,
                                            ex as f64,
                                            ly,
                                            dw,
                                            dh,
                                            m.radius_md,
                                        );
                                        ctx.clip();
                                        ctx.translate(ex as f64, ly);
                                        ctx.scale(
                                            dw / surf.width() as f64,
                                            dh / surf.height() as f64,
                                        );
                                        let _ = ctx.set_source_surface(&surf, 0.0, 0.0);
                                        let _ = ctx.paint();
                                        ctx.restore().unwrap();
                                        markhor_render::stroke_rounded(
                                            &ctx,
                                            ex as f64,
                                            ly,
                                            dw,
                                            dh,
                                            m.radius_md,
                                            t.colors.c(&t.colors.border).with_alpha(0.7),
                                            1.0,
                                        );
                                        if !alt.trim().is_empty() {
                                            markhor_render::draw_text_box(
                                                &ctx,
                                                ex as f64,
                                                ly + dh + 2.0,
                                                ew as f64,
                                                &m.font_family,
                                                m.caption_font_size,
                                                markhor_render::Weight::Normal,
                                                t.colors.c(&t.colors.text_secondary),
                                                alt,
                                                false,
                                            );
                                        }
                                        if sel_hit {
                                            markhor_render::set(
                                                &ctx,
                                                t.colors
                                                    .c(&t.colors.selection)
                                                    .with_alpha(0.4),
                                            );
                                            ctx.rectangle(ex as f64, ly, dw, dh);
                                            let _ = ctx.fill();
                                        }
                                        if self.focus_editor && vi == cursor_line {
                                            let cx = if self.editor.cursor
                                                <= start + line.len() / 2
                                            {
                                                ex as f64
                                            } else {
                                                ex as f64 + dw
                                            };
                                            markhor_render::set(
                                                &ctx,
                                                t.colors.c(&t.colors.accent),
                                            );
                                            ctx.rectangle(cx, ly, 1.8, dh.min(line_h(&m)));
                                            let _ = ctx.fill();
                                        }
                                    }
                                    None => {
                                        // Honest placeholder text, not
                                        // a broken-image box.
                                        markhor_render::draw_text_box(
                                            &ctx,
                                            ex as f64,
                                            ly,
                                            ew as f64,
                                            &m.font_family,
                                            m.font_size + 1.0,
                                            markhor_render::Weight::Normal,
                                            t.colors.c(&t.colors.text_secondary),
                                            &format!("Image not found: {}", path),
                                            false,
                                        );
                                        if self.focus_editor && vi == cursor_line {
                                            markhor_render::set(
                                                &ctx,
                                                t.colors.c(&t.colors.accent),
                                            );
                                            ctx.rectangle(
                                                ex as f64,
                                                ly + 2.0,
                                                1.8,
                                                m.font_size + 7.0,
                                            );
                                            let _ = ctx.fill();
                                        }
                                    }
                                }
                            }
                            LineKind::Normal => unreachable!(),
                        }
                        continue;
                    }
                    let at_logical_start =
                        *start == 0 || self.editor.text.as_bytes().get(start - 1) == Some(&b'\n');
                    let (size, weight, strip, indent, checkbox) =
                        line_style(line, vi == 0, at_logical_start, &m);
                    let disp_raw = &line[strip.min(line.len())..];
                    // Checkbox.
                    if let Some(checked) = checkbox {
                        let bx2 = ex as f64;
                        let by2 = ly + ((line_h(&m) - 15.0) / 2.0).max(1.0);
                        markhor_render::stroke_rounded(
                            &ctx,
                            bx2,
                            by2,
                            15.0,
                            15.0,
                            7.5,
                            t.colors.c(&t.colors.text_secondary),
                            1.4,
                        );
                        if checked {
                            // Checkmark on the accent: filled
                            // pair, not raw accent + white.
                            let (box_fill, box_ink) = t.colors.accent_pair();
                            ctx.new_path();
                            ctx.arc(bx2 + 7.5, by2 + 7.5, 7.5, 0.0, std::f64::consts::TAU);
                            markhor_render::set(&ctx, box_fill);
                            let _ = ctx.fill();
                            markhor_render::draw_text_box_vcenter(
                                &ctx,
                                bx2,
                                by2,
                                15.0,
                                15.0,
                                &m.font_family,
                                10.0,
                                markhor_render::Weight::Bold,
                                box_ink,
                                "✓",
                                true,
                            );
                        }
                        self.hits
                            .push(ex - 4, ly as i32, 24, line_h(&m) as i32, &format!("check:{}", start));
                    }
                    let text_col = if checkbox == Some(true) {
                        t.colors.c(&t.colors.text_secondary)
                    } else {
                        t.colors.c(&t.colors.text)
                    };
                    // Selection band (under text would need a
                    // second pass; overlay with alpha reads fine).
                    draw_styled_line(
                        &ctx,
                        (ex + indent) as f64,
                        ly,
                        &m.font_family,
                        size,
                        weight,
                        text_col,
                        disp_raw,
                    );
                    if let Some((slo, shi)) = self.editor.sel() {
                        let lstart = *start;
                        let lend = start + line.len();
                        if shi > lstart && slo < lend {
                            let a = slo.max(lstart);
                            let b = shi.min(lend);
                            let seg_before = &self.editor.text[lstart..a];
                            let seg = &self.editor.text[a..b];
                            let before_disp = display_text(
                                seg_before.get(strip.min(seg_before.len())..).unwrap_or(""),
                            );
                            let (bw2, _) = markhor_render::text_size(
                                &ctx,
                                &m.font_family,
                                size,
                                weight,
                                &before_disp,
                            );
                            let (sw2, _) = markhor_render::text_size(
                                &ctx,
                                &m.font_family,
                                size,
                                weight,
                                &display_text(seg),
                            );
                            markhor_render::set(&ctx, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::SELECTED_WASH_ALPHA));
                            ctx.rectangle(
                                (ex + indent) as f64 + bw2,
                                ly + 1.0,
                                sw2.max(2.0),
                                (line_h(&m) - 3.0).max(size + 4.0),
                            );
                            let _ = ctx.fill();
                        }
                    }
                    if self.focus_editor && vi == cursor_line {
                        let before_raw =
                            &self.editor.text[*start..self.editor.cursor.min(start + line.len())];
                        let before = display_text(
                            before_raw.get(strip.min(before_raw.len())..).unwrap_or(""),
                        );
                        let (bw2, _) =
                            markhor_render::text_size(&ctx, &m.font_family, size, weight, &before);
                        markhor_render::set(&ctx, t.colors.c(&t.colors.accent));
                        ctx.rectangle((ex + indent) as f64 + bw2 + 1.0, ly + 2.0, 1.8, size + 6.0);
                        let _ = ctx.fill();
                    }
                }
                ctx.restore().unwrap();
                // Editor scrollbar (there was none).
                if self.editor_max_scroll > 0 {
                    let track_h = (h - ey - 44).max(0);
                    let view_units = ((track_h as f64 / line_h(&m)).ceil() as i32).max(1);
                    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
                        ey, track_h, view_units, self.editor_max_scroll, self.scroll);
                    markhor_render::fill_rounded(&ctx, (w - 14) as f64, thumb_y as f64, 6.0,
                        thumb_h as f64, m.radius_xs, t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
                }
            }
            let (words, chars) = self.word_count();
            let saved = if self.load_error.is_some() {
                "Read-only (load failed)"
            } else if self.dirty_since.is_some() {
                "Saving…"
            } else {
                "Saved"
            };
            let status = if self.selected.is_some() {
                format!(
                    "{} · {} words · {} characters · {}",
                    saved, words, chars, self.status
                )
            } else {
                self.status.clone()
            };
            markhor_render::draw_text_box(
                &ctx,
                ex as f64,
                (h - 28) as f64,
                ew as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                &status,
                false,
            );
            if let Some(dlg) = &self.dialog {
                draw_dialog(&ctx, &mut self.hits, w, h, dlg, &m, &t);
            }
            markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        }
    }
}

/// (font size, weight, raw prefix bytes to hide, indent px, checkbox state)
fn line_style(
    line: &str,
    is_first: bool,
    at_start: bool,
    m: &markhor_theme::Metrics,
) -> (f64, markhor_render::Weight, usize, i32, Option<bool>) {
    if is_first {
        let strip = line.len() - line.trim_start_matches('#').trim_start().len();
        return (m.font_size + 5.0, markhor_render::Weight::Bold, strip, 0, None);
    }
    if at_start {
        if let Some(rest) = line.strip_prefix("### ") {
            return (
                m.font_size + 1.0,
                markhor_render::Weight::Semibold,
                line.len() - rest.len(),
                0,
                None,
            );
        }
        if let Some(rest) = line.strip_prefix("## ") {
            return (
                m.font_size + 3.0,
                markhor_render::Weight::Bold,
                line.len() - rest.len(),
                0,
                None,
            );
        }
        if let Some(rest) = line.strip_prefix("# ") {
            return (
                m.font_size + 5.0,
                markhor_render::Weight::Bold,
                line.len() - rest.len(),
                0,
                None,
            );
        }
        if line.starts_with("- [ ] ") {
            return (
                m.font_size + 1.0,
                markhor_render::Weight::Normal,
                6,
                24,
                Some(false),
            );
        }
        if line.starts_with("- [x] ") || line.starts_with("- [X] ") {
            return (
                m.font_size + 1.0,
                markhor_render::Weight::Normal,
                6,
                24,
                Some(true),
            );
        }
        if line.starts_with("- ") {
            return (m.font_size + 1.0, markhor_render::Weight::Normal, 0, 0, None);
        }
    }
    (m.font_size + 1.0, markhor_render::Weight::Normal, 0, 0, None)
}

/// Draw one line with **bold** / *italic* segments. Italic is a
/// real oblique (cairo shear), since markhor-render has no slant axis.
fn draw_styled_line(
    ctx: &cairo::Context,
    x: f64,
    y: f64,
    font: &str,
    size: f64,
    base: markhor_render::Weight,
    col: markhor_theme::Rgba,
    raw: &str,
) {
    // Bullet marker renders as a bullet glyph.
    let raw = if let Some(rest) = raw.strip_prefix("- ") {
        // Draw bullet separately, then the rest.
        markhor_render::draw_text(ctx, x + 4.0, y, font, size, base, col, "•");
        return draw_styled_line(ctx, x + 20.0, y, font, size, base, col, rest);
    } else {
        raw
    };
    let mut cx = x;
    for (seg, bold, italic) in inline_segments(raw) {
        if seg.is_empty() {
            continue;
        }
        let weight = if bold { markhor_render::Weight::Bold } else { base };
        let (seg_w, _) = markhor_render::text_size(ctx, font, size, weight, &seg);
        if italic {
            ctx.save().unwrap();
            let shear = 0.18;
            ctx.transform(cairo::Matrix::new(
                1.0,
                0.0,
                -shear,
                1.0,
                shear * (y + size),
                0.0,
            ));
            markhor_render::draw_text(ctx, cx, y, font, size, weight, col, &seg);
            ctx.restore().unwrap();
        } else {
            markhor_render::draw_text(ctx, cx, y, font, size, weight, col, &seg);
        }
        cx += seg_w;
    }
}

/// Draw one table row as a grid row: header fill from the
/// selection token, zebra body rows from the surface token
/// (both alpha washes over the editor background, so they
/// read correctly in light and dark themes), 1px borders
/// from the border token, header text semibold, cell text
/// clipped to its column with inline bold/italic honoured.
#[allow(clippy::too_many_arguments)]
fn draw_table_row(
    ctx: &cairo::Context,
    x: f64,
    y: f64,
    widths: &[f64],
    aligns: &[Align],
    header: bool,
    zebra: bool,
    line: &str,
    m: &markhor_theme::Metrics,
    t: &markhor_theme::Theme,
) {
    let row_h = table_row_h(m);
    let total: f64 = widths.iter().sum();
    let fill = if header {
        Some(t.colors.c(&t.colors.selection).with_alpha(0.28))
    } else if zebra {
        Some(t.colors.c(&t.colors.surface).with_alpha(0.55))
    } else {
        None
    };
    if let Some(c) = fill {
        markhor_render::set(ctx, c);
        ctx.rectangle(x, y, total, row_h);
        let _ = ctx.fill();
    }
    let cells = parse_table_row(line).unwrap_or_default();
    let pad = m.row_padding_x.max(0) as f64;
    let size = m.font_size + 1.0;
    let weight = if header {
        markhor_render::Weight::Semibold
    } else {
        markhor_render::Weight::Normal
    };
    let mut cx = x;
    for (ci, col_w) in widths.iter().enumerate() {
        if let Some(cell) = cells.get(ci) {
            let disp = display_text(&cell.text);
            let (tw, _) = markhor_render::text_size(ctx, &m.font_family, size, weight, &disp);
            let align = aligns.get(ci).copied().unwrap_or(Align::Left);
            let tx = cell_text_x(cx, *col_w, tw, align, pad);
            ctx.save().unwrap();
            ctx.rectangle(cx, y, *col_w, row_h);
            ctx.clip();
            draw_styled_line(
                ctx,
                tx,
                y + m.row_padding_y.max(0) as f64,
                &m.font_family,
                size,
                weight,
                t.colors.c(&t.colors.text),
                &cell.text,
            );
            ctx.restore().unwrap();
        }
        cx += col_w;
    }
    // Grid lines: top edge on the header, bottom edge and
    // column dividers on every row.
    markhor_render::set(ctx, t.colors.c(&t.colors.border).with_alpha(0.7));
    if header {
        ctx.rectangle(x, y, total, 1.0);
        let _ = ctx.fill();
    }
    ctx.rectangle(x, y + row_h - 1.0, total, 1.0);
    let _ = ctx.fill();
    let mut bx = x;
    for col_w in widths {
        ctx.rectangle(bx, y, 1.0, row_h);
        let _ = ctx.fill();
        bx += col_w;
    }
    ctx.rectangle(x + total - 1.0, y, 1.0, row_h);
    let _ = ctx.fill();
}

/// Caret x for a byte offset inside a raw table line: the
/// column holding that offset, plus the measured display
/// width of the cell text before it (markers hidden).
fn table_caret_x(
    ctx: &cairo::Context,
    x: f64,
    line: &str,
    widths: &[f64],
    aligns: &[Align],
    header: bool,
    byte_in_line: usize,
    m: &markhor_theme::Metrics,
) -> f64 {
    let cells = parse_table_row(line).unwrap_or_default();
    if cells.is_empty() || widths.is_empty() {
        return x;
    }
    let ci = cells
        .iter()
        .position(|c| byte_in_line <= c.end)
        .unwrap_or(cells.len() - 1)
        .min(widths.len() - 1);
    let cell = &cells[ci];
    let cx = x + widths[..ci].iter().sum::<f64>();
    let size = m.font_size + 1.0;
    let weight = if header {
        markhor_render::Weight::Semibold
    } else {
        markhor_render::Weight::Normal
    };
    let (tw, _) = markhor_render::text_size(
        ctx,
        &m.font_family,
        size,
        weight,
        &display_text(&cell.text),
    );
    let align = aligns.get(ci).copied().unwrap_or(Align::Left);
    let tx = cell_text_x(cx, widths[ci], tw, align, m.row_padding_x.max(0) as f64);
    let upto = byte_in_line.clamp(cell.start, cell.end);
    let prefix = display_text(&line[cell.start..upto]);
    let (pw, _) = markhor_render::text_size(ctx, &m.font_family, size, weight, &prefix);
    (tx + pw).min(cx + widths[ci] - 1.0)
}

impl Notes {
    fn menubar(&self) -> markhor_appkit::appmenu::Menus {
        let mut file = vec![
            ("New Note".into(), "new".into()),
            ("New Folder".into(), "folder:new".into()),
        ];
        if let Filter::Folder(f) = &self.filter {
            file.push((format!("New Subfolder in {}", f), "folder:new-sub".into()));
        }
        file.extend([
            ("-".into(), "".into()),
            ("Export as Markdown".into(), "export:md".into()),
            ("Export as Text".into(), "export:txt".into()),
            ("-".into(), "".into()),
            ("Pin/Unpin Note".into(), "pin".into()),
        ]);
        // Full paths, so nested folders are unambiguous
        // ("Move to Work/Projects", not just "Projects").
        for f in &self.folders {
            file.push((format!("Move to {}", f), format!("move:{}", f)));
        }
        file.push(("Move to Notes (root)".into(), "move:".into()));
        file.push(("-".into(), "".into()));
        file.push(("Delete Note".into(), "delete".into()));
        file.push(("Restore Note".into(), "restore".into()));
        file.push(("Delete Forever".into(), "delete-forever".into()));
        vec![
            ("File".into(), file),
            (
                "Edit".into(),
                vec![
                    ("Undo".into(), "edit:undo".into()),
                    ("Redo".into(), "edit:redo".into()),
                    ("-".into(), "".into()),
                    ("Cut".into(), "edit:cut".into()),
                    ("Copy".into(), "edit:copy".into()),
                    ("Paste".into(), "edit:paste".into()),
                    ("Select All".into(), "edit:select-all".into()),
                    ("-".into(), "".into()),
                    ("Find".into(), "find".into()),
                ],
            ),
            (
                "Format".into(),
                vec![
                    ("Bold".into(), "fmt:bold".into()),
                    ("Italic".into(), "fmt:italic".into()),
                    ("Heading".into(), "fmt:heading".into()),
                    ("Checklist".into(), "fmt:checklist".into()),
                    ("Bulleted List".into(), "fmt:bullet".into()),
                    ("-".into(), "".into()),
                    ("Table".into(), "fmt:table".into()),
                    ("Image\u{2026}".into(), "fmt:image".into()),
                ],
            ),
            (
                "View".into(),
                vec![
                    ("Sort by Date Edited".into(), "sort:edited".into()),
                    ("Sort by Date Created".into(), "sort:created".into()),
                    ("Sort by Title".into(), "sort:title".into()),
                    ("-".into(), "".into()),
                    ("All Notes".into(), "filter:all".into()),
                    ("Pinned".into(), "filter:smart:pinned".into()),
                    ("With Checklists".into(), "filter:smart:checklists".into()),
                    ("Recently Edited".into(), "filter:smart:recent".into()),
                    ("Recently Deleted".into(), "filter:trash".into()),
                ],
            ),
            ("Help".into(), vec![("About Notes".into(), "about".into())]),
        ]
    }

    fn publish_menus(&self) {
        // S5-012 real enabled state. Called every loop tick;
        // appkit dedupes unchanged trees.
        let sel = self.selected.is_some();
        let in_trash = self.filter == Filter::Trash
            || self.selected.as_ref()
                .map(|r| r.starts_with(&format!("{}/", TRASH)))
                .unwrap_or(false);
        let field = if self.focus_editor { &self.editor } else { &self.query };
        let (can_undo, can_redo, has_sel, has_text) =
            (field.can_undo(), field.can_redo(), field.sel().is_some(),
             !field.text.is_empty());
        markhor_appkit::appmenu::publish_state(&self.conn, self.win,
            &self.menubar(), &|a| match a {
                "export:md" | "export:txt" | "delete" => sel,
                "pin" => sel && !in_trash,
                "restore" | "delete-forever" => sel && in_trash,
                "edit:undo" => can_undo,
                "edit:redo" => can_redo,
                "edit:cut" | "edit:copy" => has_sel,
                "edit:select-all" => has_text,
                a if a.starts_with("move:") => sel && !in_trash,
                a if a.starts_with("fmt:") => sel && !in_trash,
                _ => true,
            });
    }

    fn focused_field_edit(&mut self, action: &str) {
        if self.focus_editor {
            match action {
                "edit:copy" => println!("NOTES_COPY"),
                "edit:paste" => println!("NOTES_PASTE"),
                "edit:cut" => println!("NOTES_CUT"),
                _ => {}
            }
            if self.editor.edit_action(action, &self.clip, &self.conn) {
                self.dirty_since = Some(std::time::Instant::now());
            }
        } else {
            self.query.edit_action(action, &self.clip, &self.conn);
        }
    }

    fn dialog_ok(&mut self) {
        let Some(dlg) = self.dialog.take() else {
            return;
        };
        let value = dlg
            .field
            .as_ref()
            .map(|f| f.text.clone())
            .unwrap_or_default();
        match dlg.kind.as_str() {
            "folder:new" => self.create_folder(None, &value),
            "folder:new-sub" => {
                if let Some(parent) = self.menu_folder.clone() {
                    self.create_folder(Some(&parent), &value);
                }
            }
            "folder:rename" => {
                if let Some(old) = self.menu_folder.clone() {
                    self.rename_folder(&old, &value);
                }
            }
            "fmt:image-insert" => self.insert_image(&value),
            "folder:delete" => {
                if let Some(name) = self.menu_folder.clone() {
                    self.delete_folder(&name);
                }
            }
            "note:delete-forever" => {
                if let Some(rel) = self.selected.clone() {
                    self.delete_forever(&rel);
                }
            }
            "trash:empty" => {
                for n in self.trash.clone() {
                    let _ = std::fs::remove_file(notes_dir().join(&n.rel));
                }
                self.refresh();
                self.selected = None;
                self.load_selected();
                self.status = "Recently Deleted emptied".into();
                println!("NOTES_TRASH_EMPTY");
            }
            _ => {}
        }
        self.draw();
    }

    fn act(&mut self, action: &str) {
        if self.dialog.is_some() {
            match action {
                "dlg:ok" => self.dialog_ok(),
                "dlg:cancel" => {
                    self.dialog = None;
                    self.draw();
                }
                _ => {}
            }
            return;
        }
        match action {
            "about" => {
                markhor_core::apps::launch(&[
                    "markhor-settings".into(),
                    "--about-app".into(),
                    "markhor-notes".into(),
                ]);
                return;
            }
            "new" => self.new_note(),
            "delete" => {
                if let Some(rel) = self.selected.clone() {
                    if self.filter == Filter::Trash {
                        self.dialog = Some(Dialog::confirm(
                            "Delete Forever?",
                            "This note will be permanently deleted. This cannot be undone.",
                            "note:delete-forever",
                            "Delete",
                        ));
                    } else {
                        self.delete_note(&rel);
                    }
                }
            }
            "restore" => {
                if let Some(rel) = self.selected.clone() {
                    if rel.starts_with(&format!("{}/", TRASH)) {
                        self.restore_note(&rel);
                    } else {
                        self.status = "Only Recently Deleted notes can be restored".into();
                    }
                }
            }
            "delete-forever" => {
                if self
                    .selected
                    .as_ref()
                    .map(|r| r.starts_with(&format!("{}/", TRASH)))
                    .unwrap_or(false)
                {
                    self.dialog = Some(Dialog::confirm(
                        "Delete Forever?",
                        "This note will be permanently deleted. This cannot be undone.",
                        "note:delete-forever",
                        "Delete",
                    ));
                } else {
                    self.status = "Delete Forever applies in Recently Deleted".into();
                }
            }
            "trash:empty" => {
                self.dialog = Some(Dialog::confirm(
                    "Empty Recently Deleted?",
                    "All notes in Recently Deleted will be permanently deleted.",
                    "trash:empty",
                    "Empty",
                ));
            }
            "pin" => {
                if let Some(rel) = self.selected.clone() {
                    if !rel.starts_with(&format!("{}/", TRASH)) {
                        self.toggle_pin(&rel);
                    }
                }
            }
            "folder:new" => {
                self.dialog = Some(Dialog::prompt(
                    "New Folder",
                    "Folder name:",
                    "",
                    "folder:new",
                ));
            }
            "folder:new-sub" => {
                if let Filter::Folder(f) = &self.filter {
                    self.menu_folder = Some(f.clone());
                    self.dialog = Some(Dialog::prompt(
                        "New Subfolder",
                        &format!("Subfolder name (inside {}):", f),
                        "",
                        "folder:new-sub",
                    ));
                }
            }
            "field:search:clear" => {
                self.query.text.clear();
                self.query.cursor = 0;
                self.query.anchor = None;
                self.focus_editor = false;
            }
            "find" | "field:search" => self.focus_editor = false,
            "editor" => self.focus_editor = true,
            "fmt:bold" => self.wrap_selection("**"),
            "fmt:italic" => self.wrap_selection("*"),
            "fmt:heading" => self.line_prefix_toggle("## "),
            "fmt:checklist" => self.line_prefix_toggle("- [ ] "),
            "fmt:bullet" => self.line_prefix_toggle("- "),
            "fmt:table" => self.insert_table(),
            "fmt:image" => {
                if self.selected.is_some() {
                    self.dialog = Some(Dialog::prompt(
                        "Insert Image",
                        "Image path (absolute, or relative to this note):",
                        "",
                        "fmt:image-insert",
                    ));
                } else {
                    self.status = "No note selected".into();
                }
            }
            _ => {
                if let Some(ext) = action.strip_prefix("export:") {
                    self.export_selected(ext);
                } else if let Some(sort) = action.strip_prefix("sort:") {
                    self.meta.sort = sort.to_string();
                    save_meta(&self.meta);
                    self.refresh();
                    self.status = format!("Sorted by {}", sort);
                } else if let Some(f) = action.strip_prefix("move:") {
                    if let Some(rel) = self.selected.clone() {
                        self.move_note(&rel, if f.is_empty() { None } else { Some(f) });
                    }
                } else if let Some(id) = action.strip_prefix("filter:") {
                    self.save_now();
                    self.filter = match id {
                        "all" => Filter::All,
                        "trash" => Filter::Trash,
                        "smart:pinned" => Filter::Smart("pinned"),
                        "smart:checklists" => Filter::Smart("checklists"),
                        "smart:recent" => Filter::Smart("recent"),
                        _ => match id.strip_prefix("folder:") {
                            Some(f) => Filter::Folder(f.to_string()),
                            None => Filter::All,
                        },
                    };
                    self.list_scroll = 0;
                    // v0.0.169: selecting a folder (menu /
                    // row) reveals its tree row.
                    self.reveal_filter();
                    self.selected = self.visible().first().map(|n| n.rel.clone());
                    self.load_selected();
                } else if let Some(rel) = action.strip_prefix("note:") {
                    let rel = rel.to_string();
                    self.select(Some(rel));
                    self.focus_editor = true;
                } else if let Some(at) = action.strip_prefix("check:") {
                    if let Ok(at) = at.parse::<usize>() {
                        self.toggle_checklist_at(at);
                    }
                } else if action.starts_with("edit:") {
                    self.focused_field_edit(action);
                }
            }
        }
        self.draw();
    }

    // ---- context menus ----

    fn open_note_menu(&mut self, rel: &str, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        self.menu_rel = Some(rel.to_string());
        let in_trash = rel.starts_with(&format!("{}/", TRASH));
        let pinned = self.meta.pinned.contains(&rel.to_string());
        // Full folder paths in tree order, so a nested target
        // reads "Work/Projects", never an ambiguous leaf alone.
        let mut move_items: Vec<MenuItem> = self
            .folders
            .iter()
            .map(|f| MenuItem::new(f, &format!("ctx:move:{}", f)))
            .collect();
        move_items.push(MenuItem::new("Notes (root)", "ctx:move:"));
        let items = if in_trash {
            vec![
                MenuItem::new("Restore", "ctx:restore"),
                MenuItem::separator(),
                MenuItem::new("Delete Forever", "ctx:delete-forever"),
            ]
        } else {
            vec![
                MenuItem::new("Open", "ctx:open"),
                MenuItem::new("Duplicate Note", "ctx:duplicate"),
                MenuItem::new(if pinned { "Unpin Note" } else { "Pin Note" }, "ctx:pin"),
                MenuItem::submenu("Move to", move_items),
                MenuItem::submenu(
                    "Export",
                    vec![
                        MenuItem::new("Markdown (.md)", "ctx:export:md"),
                        MenuItem::new("Text (.txt)", "ctx:export:txt"),
                    ],
                ),
                MenuItem::separator(),
                MenuItem::new("Delete Note", "ctx:delete"),
            ]
        };
        self.menu.open(&self.conn, x, y, items);
        println!("NOTES_MENU_NOTE rel={}", rel);
    }

    fn open_folder_menu(&mut self, folder: &str, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        self.menu_folder = Some(folder.to_string());
        self.menu.open(
            &self.conn,
            x,
            y,
            vec![
                MenuItem::new("New Note in Folder", "ctx:folder-new-note"),
                MenuItem::new("New Subfolder", "ctx:folder-new-sub"),
                MenuItem::new("Rename Folder", "ctx:folder-rename"),
                MenuItem::separator(),
                MenuItem::new("Delete Folder", "ctx:folder-delete"),
            ],
        );
        println!("NOTES_MENU_FOLDER name={}", folder);
    }

    fn open_editor_menu(&mut self, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        let has_sel = self.editor.sel().is_some();
        let has_clip = self
            .clip
            .get_text(&self.conn)
            .map(|t| !t.is_empty())
            .unwrap_or(false);
        let items = vec![
            if self.editor.can_undo() {
                MenuItem::new("Undo", "edit:undo")
            } else {
                MenuItem::disabled("Undo", "edit:undo")
            },
            MenuItem::separator(),
            if has_sel {
                MenuItem::new("Cut", "edit:cut")
            } else {
                MenuItem::disabled("Cut", "edit:cut")
            },
            if has_sel {
                MenuItem::new("Copy", "edit:copy")
            } else {
                MenuItem::disabled("Copy", "edit:copy")
            },
            if has_clip {
                MenuItem::new("Paste", "edit:paste")
            } else {
                MenuItem::disabled("Paste", "edit:paste")
            },
            MenuItem::new("Select All", "edit:select-all"),
            MenuItem::separator(),
            MenuItem::submenu(
                "Format",
                vec![
                    MenuItem::new("Bold", "fmt:bold"),
                    MenuItem::new("Italic", "fmt:italic"),
                    MenuItem::new("Heading", "fmt:heading"),
                    MenuItem::new("Checklist", "fmt:checklist"),
                    MenuItem::new("Bulleted List", "fmt:bullet"),
                    MenuItem::separator(),
                    MenuItem::new("Table", "fmt:table"),
                    MenuItem::new("Image\u{2026}", "fmt:image"),
                ],
            ),
        ];
        self.menu.open(&self.conn, x, y, items);
        println!("NOTES_MENU_EDITOR");
    }

    fn menu_action(&mut self, action: &str) {
        match action {
            "ctx:open" => {
                self.focus_editor = true;
                self.draw();
            }
            "ctx:duplicate" => {
                if let Some(rel) = self.menu_rel.clone() {
                    self.duplicate_note(&rel);
                }
                self.draw();
            }
            "ctx:pin" => {
                if let Some(rel) = self.menu_rel.clone() {
                    self.toggle_pin(&rel);
                }
                self.draw();
            }
            "ctx:delete" => {
                if let Some(rel) = self.menu_rel.clone() {
                    self.delete_note(&rel);
                }
                self.draw();
            }
            "ctx:restore" => {
                if let Some(rel) = self.menu_rel.clone() {
                    self.restore_note(&rel);
                }
                self.draw();
            }
            "ctx:delete-forever" => self.act("delete-forever"),
            "ctx:folder-new-note" => {
                if let Some(f) = self.menu_folder.clone() {
                    self.filter = Filter::Folder(f);
                    self.reveal_filter();
                    self.new_note();
                }
                self.draw();
            }
            "ctx:folder-new-sub" => {
                let parent = self.menu_folder.clone().unwrap_or_default();
                self.dialog = Some(Dialog::prompt(
                    "New Subfolder",
                    &format!("Subfolder name (inside {}):", parent),
                    "",
                    "folder:new-sub",
                ));
                self.draw();
            }
            "ctx:folder-rename" => {
                // Rename edits the leaf name only; the folder
                // keeps its parent (and its whole subtree).
                let old = self.menu_folder.clone().unwrap_or_default();
                self.dialog = Some(Dialog::prompt(
                    "Rename Folder",
                    &format!("New name for \"{}\":", old),
                    folder_leaf(&old),
                    "folder:rename",
                ));
                self.draw();
            }
            "ctx:folder-delete" => {
                let name = self.menu_folder.clone().unwrap_or_default();
                let has_sub = self
                    .folders
                    .iter()
                    .any(|f| f != &name && in_folder_tree(f, &name));
                let message = if has_sub {
                    format!(
                        "Folder \"{}\" and its subfolders will be deleted and all their notes moved to Recently Deleted.",
                        name
                    )
                } else {
                    format!(
                        "Folder \"{}\" will be deleted and its notes moved to Recently Deleted.",
                        name
                    )
                };
                self.dialog = Some(Dialog::confirm(
                    "Delete Folder?",
                    &message,
                    "folder:delete",
                    "Delete",
                ));
                self.draw();
            }
            _ => {
                if let Some(f) = action.strip_prefix("ctx:move:") {
                    if let Some(rel) = self.menu_rel.clone() {
                        self.move_note(&rel, if f.is_empty() { None } else { Some(f) });
                    }
                    self.draw();
                } else if let Some(ext) = action.strip_prefix("ctx:export:") {
                    self.export_selected(ext);
                    self.draw();
                } else {
                    self.act(action);
                }
            }
        }
    }

    fn editor_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        if self.selected.is_none() || self.editor_max_scroll <= 0 { return false; }
        let m = self.theme.metrics.clone();
        let ey = self.editor_top;
        let track_h = (self.h - ey - 44).max(0);
        if x < self.w - 20 || y < ey || y >= ey + track_h { return false; }
        let view_units = ((track_h as f64 / line_h(&m)).ceil() as i32).max(1);
        let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
            ey, track_h, view_units, self.editor_max_scroll, self.scroll);
        self.follow_cursor = false;
        if y >= thumb_y && y < thumb_y + thumb_h {
            self.editor_sb_drag = Some((y - thumb_y, ey, track_h, thumb_h, self.editor_max_scroll));
        } else {
            self.scroll = markhor_appkit::scrollbar_click_scroll(
                y, ey, track_h, self.scroll, self.editor_max_scroll, view_units,
                m.scrollbar_click == "position");
        }
        println!("NOTES_EDITOR_SCROLL offset={} max={}", self.scroll, self.editor_max_scroll);
        self.draw();
        true
    }

    fn editor_click(&mut self, x: i32, y: i32) {
        let m = self.theme.metrics.clone();
        let sw = notes_sidebar_w(self.w, &m);
        let ex = sw + 28;
        let ew = (self.w - ex - 28).max(0);
        let ey = self.editor_top;
        let surface = markhor_render::new_surface(4, 4);
        let ctx = cairo::Context::new(&surface).unwrap();
        let lines = wrap_lines(
            &ctx,
            &self.editor.text,
            ew as f64,
            &m.font_family,
            m.font_size + 1.0,
        );
        let rel = (y - ey) as f64;
        // Same line_offsets geometry as drawing (v0.0.31 T8):
        // the clicked row is the last line whose offset (relative
        // to the scrolled-to line) is at or above the pointer.
        // Table rows and image lines carry their real heights
        // here too, so clicks below a block stay aligned.
        let kinds = classify_display(&lines, &self.editor.text);
        let note_dir = self.note_dir();
        let notes_root = notes_dir();
        let offsets = line_offsets(
            &lines,
            &self.editor.text,
            &m,
            ew as f64,
            &note_dir,
            &notes_root,
            &mut self.image_cache,
        );
        let base_off = offsets.get(self.scroll.max(0) as usize).copied().unwrap_or(0.0);
        let row = offsets
            .iter()
            .rposition(|o| o - base_off <= rel)
            .map(|i| i as i32)
            .unwrap_or(self.scroll);
        if row < 0 {
            self.editor.cursor = 0;
            return;
        }
        let Some((start, line)) = lines.get(row as usize) else {
            self.editor.cursor = self.editor.text.len();
            return;
        };
        // Block lines: clicking places the cursor in the raw
        // Markdown line — by column/cell for a table, before
        // or after the image line by half for an image.
        match &kinds[row as usize] {
            LineKind::TableSeparator => {
                self.editor.cursor = *start;
                self.editor.anchor = None;
                return;
            }
            LineKind::Image { path, .. } => {
                let resolved = resolve_image_path(path, &note_dir, &notes_root);
                let dw = self
                    .image_cache
                    .dims(&resolved)
                    .map(|(iw, ih)| image_display_size(iw, ih, ew as f64, &m).0)
                    .unwrap_or(ew as f64);
                self.editor.cursor = if (x - ex) as f64 <= dw / 2.0 {
                    *start
                } else {
                    start + line.len()
                };
                self.editor.anchor = None;
                return;
            }
            LineKind::TableHeader { aligns, .. } | LineKind::TableRow { aligns, .. } => {
                let header = matches!(kinds[row as usize], LineKind::TableHeader { .. });
                let widths = table_widths_by_line(&ctx, &lines, &kinds, ew as f64, &m)
                    .get(&(row as usize))
                    .cloned()
                    .unwrap_or_default();
                let cells = parse_table_row(line).unwrap_or_default();
                let rel_x = (x - ex) as f64;
                let total: f64 = widths.iter().sum();
                if rel_x >= total || cells.is_empty() || widths.is_empty() {
                    self.editor.cursor = start + line.len();
                    self.editor.anchor = None;
                    return;
                }
                let mut cx = 0.0;
                let mut ci = widths.len() - 1;
                for (i, w) in widths.iter().enumerate() {
                    if rel_x < cx + w {
                        ci = i;
                        break;
                    }
                    cx += w;
                }
                let Some(cell) = cells.get(ci) else {
                    self.editor.cursor = start + line.len();
                    self.editor.anchor = None;
                    return;
                };
                let size = m.font_size + 1.0;
                let weight = if header {
                    markhor_render::Weight::Semibold
                } else {
                    markhor_render::Weight::Normal
                };
                let (tw, _) = markhor_render::text_size(
                    &ctx,
                    &m.font_family,
                    size,
                    weight,
                    &display_text(&cell.text),
                );
                let align = aligns.get(ci).copied().unwrap_or(Align::Left);
                let tx = cell_text_x(cx, widths[ci], tw, align, m.row_padding_x.max(0) as f64);
                let target = rel_x - tx;
                let mut best = cell.start;
                let mut best_d = f64::MAX;
                for i in cell.start..=cell.end {
                    if !line.is_char_boundary(i) {
                        continue;
                    }
                    let disp = display_text(&line[cell.start..i]);
                    let (bw, _) =
                        markhor_render::text_size(&ctx, &m.font_family, size, weight, &disp);
                    let d = (bw - target).abs();
                    if d < best_d {
                        best_d = d;
                        best = i;
                    }
                }
                self.editor.cursor = start + best;
                self.editor.anchor = None;
                return;
            }
            LineKind::Normal => {}
        }
        let at_start = *start == 0 || self.editor.text.as_bytes().get(start - 1) == Some(&b'\n');
        let (size, weight, strip, indent, _) = line_style(line, row == 0, at_start, &m);
        let target = (x - ex - indent) as f64;
        let mut best = strip.min(line.len());
        let mut best_d = f64::MAX;
        for i in strip.min(line.len())..=line.len() {
            if !line.is_char_boundary(i) {
                continue;
            }
            let disp = display_text(&line[strip.min(line.len())..i]);
            let (bw, _) = markhor_render::text_size(&ctx, &m.font_family, size, weight, &disp);
            let d = (bw - target).abs();
            if d < best_d {
                best_d = d;
                best = i;
            }
        }
        self.editor.cursor = start + best;
        self.editor.anchor = None;
    }

    fn key(&mut self, detail: u8, state: u16) {
        // v0.0.169: PageUp/PageDown page the folder
        // tree by one viewport. They had no meaning in
        // Notes before (decode_key does not map them);
        // Up/Down/Home/End keep their editor/search
        // meaning and a dialog owns keys first.
        if self.dialog.is_none() && (detail == 112 || detail == 117)
            && self.focus_editor && self.selected.is_some() {
            let page = (((self.h - self.editor_top - 44) as f64 / line_h(&self.theme.metrics)) as i32).max(1);
            self.follow_cursor = false;
            self.scroll = (self.scroll + if detail == 117 { page } else { -page })
                .clamp(0, self.editor_max_scroll);
            println!("NOTES_EDITOR_SCROLL offset={} max={}", self.scroll, self.editor_max_scroll);
            self.draw();
            return;
        }
        if self.dialog.is_none() && (detail == 112 || detail == 117) {
            let page = self.folder_geom_now().page;
            self.folder_scroll_by(if detail == 117 { page } else { -page });
            self.draw();
            return;
        }
        // v0.0.20 Tab traversal across appkit controls.
        if self.dialog.is_none() {
            if let Some(fk) = self.tracker.focus_key(&self.hits, detail, state) {
                match fk {
                    markhor_appkit::FocusKey::Moved(a, kind) => {
                        println!("FOCUS app=notes action={}", a);
                        if kind == markhor_appkit::HitKind::TextField { self.act(&a); } else { self.focus_editor = false; self.draw(); }
                    }
                    markhor_appkit::FocusKey::Activate(a) => {
                        println!("CONTROL_ACTIVATE app=notes action={}", a);
                        self.act(&a);
                    }
                }
                return;
            }
        }
        let Some(key) = decode_key(detail, state) else {
            return;
        };
        // Dialog first.
        if self.dialog.is_some() {
            match key {
                Key::Enter => self.dialog_ok(),
                Key::Escape => {
                    self.dialog = None;
                    self.draw();
                }
                _ => {
                    if let Some(letter) = shortcut_letter(state, &key) {
                        if let Some(dlg) = &mut self.dialog {
                            if let Some(f) = &mut dlg.field {
                                f.edit_action(
                                    &format!(
                                        "edit:{}",
                                        match letter {
                                            'x' => "cut",
                                            'c' => "copy",
                                            'v' => "paste",
                                            'a' => "select-all",
                                            'z' =>
                                                if common::shift_held(state) {
                                                    "redo"
                                                } else {
                                                    "undo"
                                                },
                                            _ => return,
                                        }
                                    ),
                                    &self.clip,
                                    &self.conn,
                                );
                            }
                        }
                    } else if let Some(dlg) = &mut self.dialog {
                        if let Some(f) = &mut dlg.field {
                            f.key(&key, common::shift_held(state));
                        }
                    }
                    self.draw();
                }
            }
            return;
        }
        if (state & (4 | 64)) != 0 && self.focus_editor && matches!(key, Key::Home | Key::End) {
            // Document start/end, not line start/end.
            if common::shift_held(state) && self.editor.anchor.is_none() {
                self.editor.anchor = Some(self.editor.cursor);
            } else if !common::shift_held(state) {
                self.editor.anchor = None;
            }
            self.editor.cursor = if key == Key::Home { 0 } else { self.editor.text.len() };
            self.follow_cursor = true;
            self.draw();
            return;
        }
        // Cmd/Ctrl shortcuts (both, macOS behaviour).
        if let Some(letter) = shortcut_letter(state, &key) {
            let shift = common::shift_held(state);
            match (letter, shift) {
                ('n', false) => self.act("new"),
                ('n', true) => self.act("folder:new"),
                ('f', _) => {
                    self.focus_editor = false;
                    self.query.select_all();
                    self.draw();
                }
                ('b', _) => self.act("fmt:bold"),
                ('i', _) => self.act("fmt:italic"),
                ('l', true) => self.act("fmt:checklist"),
                ('p', true) => self.act("pin"),
                ('e', _) => self.act("export:md"),
                ('s', _) => {
                    self.dirty_since =
                        Some(std::time::Instant::now() - std::time::Duration::from_millis(600));
                    if self.save_now() {
                        self.status = "Saved".into();
                    }
                    self.draw();
                }
                ('x', _) => {
                    self.focused_field_edit("edit:cut");
                    self.draw();
                }
                ('c', _) => {
                    self.focused_field_edit("edit:copy");
                    self.draw();
                }
                ('v', _) => {
                    self.focused_field_edit("edit:paste");
                    self.draw();
                }
                ('a', _) => {
                    self.focused_field_edit("edit:select-all");
                    self.draw();
                }
                ('z', false) => {
                    self.focused_field_edit("edit:undo");
                    self.draw();
                }
                ('z', true) => {
                    self.focused_field_edit("edit:redo");
                    self.draw();
                }
                _ => {}
            }
            return;
        }
        if (state & (4 | 64)) != 0 && key == Key::Delete {
            self.act("delete");
            return;
        }
        if !self.focus_editor {
            match key {
                Key::Enter => {
                    if let Some(first) = self.visible().first() {
                        let rel = first.rel.clone();
                        self.select(Some(rel));
                        self.focus_editor = true;
                    }
                }
                Key::Escape => {
                    self.query.set("");
                    self.focus_editor = true;
                }
                _ => {
                    self.query.key(&key, common::shift_held(state));
                }
            }
            self.draw();
            return;
        }
        if self.selected.is_none() {
            return;
        }
        // Enter continues a checklist / bullet list.
        if key == Key::Enter {
            let text = self.editor.text.clone();
            let ls = text[..self.editor.cursor]
                .rfind('\n')
                .map(|i| i + 1)
                .unwrap_or(0);
            let line = &text[ls..self.editor.cursor];
            let cont = if line.starts_with("- [ ] ")
                || line.starts_with("- [x] ")
                || line.starts_with("- [X] ")
            {
                if line.trim() == "- [ ]" || line.trim() == "- [x]" {
                    None
                } else {
                    Some("- [ ] ")
                }
            } else if line.starts_with("- ") && line.trim() != "-" {
                Some("- ")
            } else {
                None
            };
            match cont {
                Some(prefix) => self.editor.insert(&format!("\n{}", prefix)),
                None => {
                    self.editor.key(&key, false);
                }
            }
            self.follow_cursor = true;
            self.dirty_since = Some(std::time::Instant::now());
            self.draw();
            return;
        }
        if key == Key::Escape {
            self.focus_editor = false;
            self.draw();
            return;
        }
        self.follow_cursor = true;
        if self.editor.key(&key, common::shift_held(state)) {
            self.dirty_since = Some(std::time::Instant::now());
        }
        self.draw();
    }
}

fn main() {
    // Debounced save must flush on WM_DELETE (appkit).
    markhor_appkit::manual_close();
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 2 && args[1] == "--list" {
        let meta = load_meta();
        for n in scan_notes(&meta) {
            println!("{} | {} | pinned={}", n.rel, n.title, n.pinned);
        }
        for n in scan_trash(&meta) {
            println!("{} | {} | trash", n.rel, n.title);
        }
        println!("NOTES_LIST_OK");
        return;
    }
    if args.len() >= 3 && args[1] == "--export" {
        let meta = load_meta();
        let substr = args.get(3).map(|s| s.to_lowercase()).unwrap_or_default();
        let found = scan_notes(&meta).into_iter().find(|n| {
            substr.is_empty()
                || n.rel.to_lowercase().contains(&substr)
                || n.title.to_lowercase().contains(&substr)
        });
        match found {
            Some(n) => match export_note(&n.rel, &PathBuf::from(&args[2])) {
                Ok(p) => println!("NOTES_EXPORT_OK rel={} path={}", n.rel, p),
                Err(e) => println!("NOTES_EXPORT_ERROR {}", e),
            },
            None => println!("NOTES_EXPORT_ERROR no matching note"),
        }
        return;
    }

    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-notes",
        "Notes",
        "MARKHOR_NOTES_GEOMETRY",
        (120, 70, 900, 600),
        markhor_appkit::WindowSize::new(480, 360),
    );
    let theme = LiveTheme::new();
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let meta = load_meta();
    let mut app = Notes {
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        conn,
        win,
        w,
        h,
        theme,
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        notes: scan_notes(&meta),
        trash: scan_trash(&meta),
        folders: list_folders(),
        meta,
        filter: Filter::All,
        selected: None,
        editor: Field::default(),
        query: Field::default(),
        focus_editor: false,
        dirty_since: None,
        load_error: None,
        status: String::new(),
        scroll: 0,
        follow_cursor: true,
        editor_top: 58,
        editor_max_scroll: 0,
        editor_sb_drag: None,
        list_scroll: 0,
        sb_drag: None,
        last_scroll: std::time::Instant::now(),
        folder_scroll: 0,
        folder_sb_drag: None,
        last_folder_scroll: std::time::Instant::now(),
        folder_log: String::new(),
        empty_log: String::new(),
        toolbar_log: String::new(),
        menu,
        clip,
        menu_rel: None,
        menu_folder: None,
        dialog: None,
        image_cache: ImageCache::new(),
    scene: markhor_render::scene::Scene::new(),
    hits_painted: false,
    };
    app.selected = app.notes.first().map(|n| n.rel.clone());
    app.load_selected();
    app.draw();
    app.publish_menus();
    println!(
        "NOTES_READY notes={} folders={}",
        app.notes.len(),
        app.folders.len()
    );
    markhor_core::log("markhor-notes", "NOTES_READY");
    loop {
        app.publish_menus(); // state-fresh; appkit dedupes
        if app.theme.poll() {
            app.icons.set_theme(&app.theme.theme.icon_theme.clone());
            app.draw();
        }
        if let Some(t) = app.dirty_since {
            if t.elapsed().as_millis() > 500 {
                app.save_now();
                app.draw();
            }
        }
        let Some(event) = markhor_appkit::poll_event(&app.conn) else {
            if markhor_appkit::take_close_request().is_some() {
                if app.save_now() || app.load_error.is_some() {
                    println!("WM_DELETE_CLOSE app=notes saved=true");
                    std::process::exit(0);
                }
                // Save failed: stay open with the error in
                // the status bar instead of discarding text.
                println!("WM_DELETE_CLOSE app=notes saved=false staying-open");
                app.draw();
            }
            continue;
        };
        app.clip.handle_event(&app.conn, &event);
        if app.menu.is_open() {
            match app.menu.handle_event(&app.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    app.menu_action(&a);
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
        let menubar = app.menubar();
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
                // v0.0.71: scrollbar thumb drag scrolls live
                // 1:1 (grab offset preserved, no jump).
                // v0.0.169: folder-tree thumb drag, same
                // 1:1 grab-offset math.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.folder_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_folder_scroll = std::time::Instant::now();
                    if next != app.folder_scroll {
                        app.folder_scroll = next;
                        println!("NOTES_FOLDER_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.editor_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    if next != app.scroll {
                        app.scroll = next;
                        println!("NOTES_EDITOR_SCROLL offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_scroll = std::time::Instant::now();
                    if next != app.list_scroll {
                        app.list_scroll = next;
                        println!("NOTES_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
            }
            Event::ButtonRelease(e) => {
                if e.detail == 1 {
                    if let Some((_, _, _, _, max_off)) = app.folder_sb_drag.take() {
                        app.last_folder_scroll = std::time::Instant::now();
                        println!("NOTES_FOLDER_SB_DRAG_END offset={} max={}", app.folder_scroll, max_off);
                        app.draw();
                    }
                    let _ = app.editor_sb_drag.take();
                    if let Some((_, _, _, _, max_off)) = app.sb_drag.take() {
                        app.last_scroll = std::time::Instant::now();
                        println!("NOTES_SB_DRAG_END offset={} max={}", app.list_scroll, max_off);
                        app.draw();
                    }
                }
            }
            Event::ButtonPress(e) => {
                app.tracker.focused = None;
                let (x, y) = (e.event_x as i32, e.event_y as i32);
                if e.detail == 4 || e.detail == 5 {
                    let d = markhor_appkit::wheel_delta(e.detail, 3.0, app.theme.metrics.scroll_factor());
                    // v0.0.169: wheel over the folder tree
                    // scrolls the tree only (3 row pitches
                    // per notch via scroll_factor, natural
                    // default); wheel elsewhere in the
                    // sidebar keeps scrolling the notes
                    // list, and a dialog owns the window.
                    let fm = app.theme.metrics.clone();
                    let fg = app.folder_geom_now();
                    if app.dialog.is_none()
                        && x < notes_sidebar_w(app.w, &fm)
                        && y >= fg.top
                        && y < fg.top + fg.view_h
                        && fg.max_off > 0
                    {
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * folder_pitch(&fm) as f64
                            * fm.scroll_factor()) as i32;
                        app.folder_scroll_by(delta);
                    } else if x < notes_sidebar_w(app.w, &app.theme.metrics) {
                        // v0.0.71: clamped at both ends (was
                        // clamped only at the top, so wheeling
                        // down ran past the end).
                        let max_off = (app.visible().len() as i32
                            - list_visible_rows(app.h, app.folders.len(), &app.theme.metrics)).max(0);
                        app.list_scroll = (app.list_scroll + d).clamp(0, max_off);
                        app.last_scroll = std::time::Instant::now();
                        println!("NOTES_SCROLL offset={} max={}", app.list_scroll, max_off);
                    } else {
                        app.follow_cursor = false;
                        app.scroll = (app.scroll + d).clamp(0, app.editor_max_scroll);
                        println!("NOTES_EDITOR_SCROLL offset={} max={}", app.scroll, app.editor_max_scroll);
                    }
                    app.draw();
                } else if e.detail == 2 {
                    // R10 PRIMARY: middle-click in the editor
                    // pastes the current X selection at the
                    // click point (select in a terminal/browser,
                    // middle-click here). No selection = no-op,
                    // never a CLIPBOARD fallback surprise.
                    if app.hits.at(x, y).as_deref() == Some("editor") && app.dialog.is_none() {
                        if let Some(t) = app.clip.get_primary_text(&app.conn) {
                            app.focus_editor = true;
                            app.editor_click(x, y);
                            app.editor.insert(&t);
                            app.dirty_since = Some(std::time::Instant::now());
                            app.follow_cursor = true;
                            println!("NOTES_PRIMARY_PASTE bytes={}", t.len());
                            app.draw();
                        }
                    }
                } else if e.detail == 3 {
                    if let Some(action) = app.hits.at(x, y) {
                        if let Some(rel) = action.strip_prefix("note:") {
                            let rel = rel.to_string();
                            app.select(Some(rel.clone()));
                            app.open_note_menu(&rel, e.root_x as i32, e.root_y as i32);
                        } else if let Some(id) = action.strip_prefix("filter:folder:") {
                            let f = id.to_string();
                            app.open_folder_menu(&f, e.root_x as i32, e.root_y as i32);
                        } else if action == "editor" {
                            app.focus_editor = true;
                            // v0.0.31: right-click must not clear an
                            // existing selection (macOS keeps it so
                            // Copy/Cut in the menu stay enabled).
                            if app.editor.sel().is_none() {
                                app.editor_click(x, y);
                            }
                            app.open_editor_menu(e.root_x as i32, e.root_y as i32);
                        }
                    }
                    app.draw();
                } else if e.detail == 1 && app.editor_scrollbar_press(x, y) {
                } else if e.detail == 1 && app.folder_scrollbar_press(x, y) {
                    // v0.0.169: folder-tree gutter first.
                } else if e.detail == 1 && app.list_scrollbar_press(x, y) {
                    // v0.0.71: scrollbar gutter before row hits.
                } else if e.detail == 1 {
                    if let Some(action) = app.hits.at(x, y) {
                        if action == "editor" {
                            app.focus_editor = true;
                            app.editor_click(x, y);
                            app.draw();
                        } else {
                            app.act(&action);
                        }
                    }
                }
            }
            Event::KeyPress(e) => {
                app.key(e.detail, u16::from(e.state));
                // R10 PRIMARY: a live editor selection owns
                // PRIMARY (foreign middle-click paste), like
                // every X11 toolkit; CLIPBOARD untouched.
                if let Some((lo, hi)) = app.editor.sel() {
                    if let Some(sel) = app.editor.text.get(lo..hi) {
                        if !sel.is_empty() {
                            let sel = sel.to_string();
                            app.clip.set_primary_text(&app.conn, &sel);
                        }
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
    fn r131_title_is_first_nonempty_line() {
        assert_eq!(note_title_preview("\n\n# Real Title\nbody line\n"),
            ("Real Title".to_string(), "body line".to_string()));
        assert_eq!(note_title_preview(""), ("Untitled".to_string(), String::new()));
        assert_eq!(note_title_preview("Only\n"), ("Only".to_string(), String::new()));
    }

    #[test]
    fn line_offsets_paragraph_and_heading_gaps() {
        let m = markhor_theme::Metrics::default();
        let text = "Title\nfirst\n\nsecond\n# Head\nbody";
        let lines: Vec<(usize, String)> = {
            let mut off = 0;
            text.split('\n')
                .map(|l| {
                    let s = off;
                    off += l.len() + 1;
                    (s, l.to_string())
                })
                .collect()
        };
        let mut cache = ImageCache::new();
        let dir = std::env::temp_dir();
        let offs = line_offsets(&lines, text, &m, 600.0, &dir, &dir, &mut cache);
        let lh = line_h(&m);
        assert!(lh >= (m.font_size + 1.0) * 1.45 - 0.01, "line height >=1.45x, got {}", lh);
        // Title advance > one line; normal line = lh; blank
        // line = lh + paragraph gap; heading = lh + heading gap.
        assert!(offs[1] - offs[0] > lh);
        assert!((offs[2] - offs[1] - lh).abs() < 0.01);
        assert!((offs[3] - offs[2] - (lh + paragraph_gap(&m))).abs() < 0.01);
        assert!((offs[4] - offs[3] - lh).abs() < 0.01);
        assert!((offs[5] - offs[4] - (lh + HEADING_GAP)).abs() < 0.01);
    }

    #[test]
    fn inline_formatting_segments() {
        let segs = inline_segments("a **bold** and *it* end");
        assert_eq!(display_text("a **bold** and *it* end"), "a bold and it end");
        assert!(segs.iter().any(|(s, b, _)| s == "bold" && *b));
        assert!(segs.iter().any(|(s, _, i)| s == "it" && *i));
    }

    #[test]
    fn strip_markdown_for_txt() {
        let out = strip_markdown("# Title\n- [ ] task\n- [x] done\n**bold**\n");
        assert!(out.contains("Title"));
        assert!(out.contains("☐ task"));
        assert!(out.contains("☑ done"));
        assert!(out.contains("bold"));
        assert!(!out.contains("**"));
    }

    #[test]
    fn sort_pinned_first_then_title() {
        let mk = |title: &str, pinned: bool| NoteMeta {
            rel: format!("{}.md", title),
            title: title.into(),
            preview: String::new(),
            body_lower: String::new(),
            mtime: 0,
            created: 0,
            pinned,
        };
        let mut v = vec![mk("banana", false), mk("Apple", false), mk("zebra", true)];
        sort_notes(&mut v, "title");
        assert_eq!(v[0].title, "zebra");
        assert_eq!(v[1].title, "Apple");
    }

    #[test]
    fn folder_of_relpath_is_full_parent() {
        assert_eq!(folder_of_rel("idea.md"), None);
        assert_eq!(folder_of_rel("Work/idea.md"), Some("Work"));
        assert_eq!(
            folder_of_rel("Work/Projects/idea.md"),
            Some("Work/Projects")
        );
        assert_eq!(folder_leaf("Work/Projects"), "Projects");
        assert_eq!(folder_leaf("Work"), "Work");
        assert_eq!(folder_depth("Work"), 0);
        assert_eq!(folder_depth("Work/Projects/Deep"), 2);
    }

    #[test]
    fn folder_tree_order_groups_subtrees() {
        let mut v: Vec<String> = [
            "Zoo",
            "Work/Zoo",
            "Work-Other",
            "Work/Projects/Deep",
            "Work",
            "Work/Projects",
            "Home",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        sort_folders_tree(&mut v);
        assert_eq!(
            v,
            [
                "Home",
                "Work",
                "Work/Projects",
                "Work/Projects/Deep",
                "Work/Zoo",
                "Work-Other",
                "Zoo"
            ]
        );
    }

    #[test]
    fn folder_names_reject_paths_and_dot_names() {
        assert_eq!(valid_folder_name(" Projects "), Some("Projects".into()));
        assert_eq!(valid_folder_name(""), None);
        assert_eq!(valid_folder_name("a/b"), None);
        assert_eq!(valid_folder_name(".hidden"), None);
        assert_eq!(valid_folder_name(".."), None);
        assert_eq!(join_folder(None, "Work"), Some("Work".into()));
        assert_eq!(
            join_folder(Some("Work/Projects"), "Deep"),
            Some("Work/Projects/Deep".into())
        );
        assert_eq!(join_folder(Some("Work"), "a/b"), None);
        assert_eq!(join_folder(Some(".trash"), "x"), None);
        assert_eq!(join_folder(Some("Work/../etc"), "x"), None);
    }

    #[test]
    fn rename_keeps_parent_and_rejects_bad_targets() {
        assert_eq!(rename_target("Work", "Job"), Some("Job".into()));
        assert_eq!(
            rename_target("Work/Projects", "Archive"),
            Some("Work/Archive".into())
        );
        assert_eq!(rename_target("Work/Projects", "Projects"), None);
        assert_eq!(rename_target("Work/Projects", "a/b"), None);
        assert_eq!(rename_target("Work/Projects", ".hidden"), None);
        assert_eq!(rename_target(".trash", "x"), None);
    }

    #[test]
    fn rename_prefix_rewrite_is_component_exact() {
        assert_eq!(
            rewrite_folder_prefix("Work/Projects/idea.md", "Work", "Job"),
            Some("Job/Projects/idea.md".into())
        );
        assert_eq!(
            rewrite_folder_prefix("Work/Projects", "Work/Projects", "Work/Archive"),
            Some("Work/Archive".into())
        );
        // A sibling sharing a string prefix is not a descendant.
        assert_eq!(
            rewrite_folder_prefix("Workshop/idea.md", "Work", "Job"),
            None
        );
        assert!(in_folder_tree("Work/Projects/idea.md", "Work"));
        assert!(in_folder_tree("Work", "Work"));
        assert!(!in_folder_tree("Workshop/idea.md", "Work"));
    }

    #[test]
    fn recursive_discovery_and_scan_skip_dot_dirs_and_symlinks() {
        let root =
            std::env::temp_dir().join(format!("markhor-notes-nested-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in ["Work/Projects/Deep", "Home", ".trash", "Work/.hidden"] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        for (rel, title) in [
            ("root.md", "Root"),
            ("Work/work.md", "Work note"),
            ("Work/Projects/idea.md", "Idea"),
            ("Work/Projects/Deep/deep.md", "Deep"),
            (".trash/gone.md", "Gone"),
            ("Work/.hidden/secret.md", "Secret"),
        ] {
            std::fs::write(root.join(rel), format!("{}\nbody\n", title)).unwrap();
        }
        // A symlink loop back to the root must not be followed.
        #[cfg(unix)]
        std::os::unix::fs::symlink(&root, root.join("Work/loop")).unwrap();

        assert_eq!(
            walk_folders(&root),
            ["Home", "Work", "Work/Projects", "Work/Projects/Deep"]
        );
        let meta = Meta {
            sort: "title".into(),
            ..Default::default()
        };
        let rels: Vec<String> = scan_notes_in(&root, &meta)
            .iter()
            .map(|n| n.rel.clone())
            .collect();
        assert_eq!(
            rels,
            [
                "Work/Projects/Deep/deep.md",
                "Work/Projects/idea.md",
                "root.md",
                "Work/work.md"
            ]
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dangling_symlink_counts_as_taken_and_files_block_folder_removal() {
        let root = std::env::temp_dir()
            .join(format!("markhor-notes-taken-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("F/sub")).unwrap();
        assert!(!dir_has_files(&root));
        std::fs::write(root.join("F/sub/pic.png"), b"x").unwrap();
        assert!(dir_has_files(&root));
        #[cfg(unix)]
        {
            let link = root.join("untitled-1.md");
            std::os::unix::fs::symlink(root.join("nowhere.md"), &link).unwrap();
            assert!(!link.exists(), "dangling link: exists() lies");
            assert!(path_taken(&link));
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    fn kinds_of(text: &str) -> Vec<LineKind> {
        classify_lines(
            &text
                .lines()
                .map(|l| (l, true))
                .collect::<Vec<(&str, bool)>>(),
        )
    }

    #[test]
    fn table_row_and_separator_parse() {
        let cells = parse_table_row("| Name | **Age** | City |").unwrap();
        assert_eq!(
            cells.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(),
            ["Name", "**Age**", "City"]
        );
        // Byte ranges address the trimmed raw content.
        let line = "| Name | **Age** | City |";
        assert_eq!(&line[cells[1].start..cells[1].end], "**Age**");
        // Outer pipes optional; escaped pipe stays in the cell.
        let cells = parse_table_row("a \\| b | c").unwrap();
        assert_eq!(cells.len(), 2);
        assert_eq!(cells[0].text, "a | b");
        // No pipe / single bare cell: not a row.
        assert!(parse_table_row("plain text").is_none());
        assert!(parse_table_row("a |").is_none());
        assert!(parse_table_row("| a |").is_some());
        assert_eq!(
            parse_separator_row("| --- | :---: | ---: |"),
            Some(vec![Align::Left, Align::Center, Align::Right])
        );
        assert_eq!(parse_separator_row("| - |"), Some(vec![Align::Left]));
        assert!(parse_separator_row("| --- | nope |").is_none());
        assert!(parse_separator_row("---").is_none());
        assert!(parse_separator_row("| Name | Age |").is_none());
    }

    #[test]
    fn table_classification_and_malformed_fallback() {
        let kinds = kinds_of(
            "Title\n| A | B |\n| --- | ---: |\n| 1 | 2 |\n| 3 | 4 |\n\nafter",
        );
        assert_eq!(kinds[0], LineKind::Normal);
        assert!(matches!(kinds[1], LineKind::TableHeader { last: false, .. }));
        assert_eq!(kinds[2], LineKind::TableSeparator);
        assert!(matches!(
            kinds[3],
            LineKind::TableRow { zebra: false, last: false, .. }
        ));
        assert!(matches!(
            kinds[4],
            LineKind::TableRow { zebra: true, last: true, .. }
        ));
        assert_eq!(kinds[5], LineKind::Normal);
        assert_eq!(kinds[6], LineKind::Normal);
        // Header-only table: header carries the trailing gap.
        let kinds = kinds_of("Title\n| A |\n| --- |\ntext");
        assert!(matches!(kinds[1], LineKind::TableHeader { last: true, .. }));
        // Malformed: separator cell count mismatch, lone row,
        // lone separator, table on the title line — all plain.
        for text in [
            "Title\n| A | B |\n| --- |\n| 1 | 2 |",
            "Title\n| A | B |\njust text",
            "Title\n| --- | --- |\n| 1 | 2 |",
            "| A | B |\n| --- | --- |\n| 1 | 2 |",
        ] {
            assert!(
                kinds_of(text).iter().all(|k| *k == LineKind::Normal),
                "should stay plain: {:?}",
                text
            );
        }
        // A body row with fewer cells still belongs (padded).
        let kinds = kinds_of("Title\n| A | B |\n| --- | --- |\n| only |");
        assert!(matches!(kinds[3], LineKind::TableRow { last: true, .. }));
    }

    #[test]
    fn image_line_parse() {
        assert_eq!(
            parse_image_line("![a cat](/home/u/cat.png)"),
            Some(("a cat".into(), "/home/u/cat.png".into()))
        );
        assert_eq!(
            parse_image_line("  ![](pic.jpg)  "),
            Some(("".into(), "pic.jpg".into()))
        );
        assert_eq!(
            parse_image_line("![x](<my pic.png>)"),
            Some(("x".into(), "my pic.png".into()))
        );
        assert_eq!(
            parse_image_line("![x](pic.png \"a title\")"),
            Some(("x".into(), "pic.png".into()))
        );
        // Extra text / empty path / not an image: plain text.
        assert!(parse_image_line("see ![x](pic.png) here").is_none());
        assert!(parse_image_line("![x]()").is_none());
        assert!(parse_image_line("[x](pic.png)").is_none());
        assert!(parse_image_line("![x](pic.png) trailing").is_none());
        let kinds = kinds_of("Title\n![cat](cat.png)\ntext");
        assert_eq!(
            kinds[1],
            LineKind::Image { alt: "cat".into(), path: "cat.png".into() }
        );
    }

    #[test]
    fn strip_markdown_tables_and_images() {
        let out = strip_markdown(
            "Title\n| Name | **Age** |\n| --- | ---: |\n| Ana | 3 |\n\n![a cat](cat.png)\n![](dog.jpg)\n",
        );
        assert!(out.contains("Name | Age"), "got: {}", out);
        assert!(out.contains("Ana | 3"), "got: {}", out);
        assert!(!out.contains("---"), "separator dropped: {}", out);
        assert!(out.contains("[Image: a cat]"), "got: {}", out);
        assert!(out.contains("[Image: dog.jpg]"), "got: {}", out);
    }

    #[test]
    fn table_and_image_line_heights() {
        let m = markhor_theme::Metrics::default();
        let text = "Title\n| A | B |\n| --- | --- |\n| 1 | 2 |\n![gone](no-such-image-xyz.png)\nafter";
        let lines: Vec<(usize, String)> = {
            let mut off = 0;
            text.split('\n')
                .map(|l| {
                    let s = off;
                    off += l.len() + 1;
                    (s, l.to_string())
                })
                .collect()
        };
        let mut cache = ImageCache::new();
        let dir = std::env::temp_dir();
        let offs = line_offsets(&lines, text, &m, 600.0, &dir, &dir, &mut cache);
        // Header row = table_row_h; separator = 0; body row =
        // table_row_h + paragraph gap (last row).
        assert!((offs[2] - offs[1] - table_row_h(&markhor_theme::Metrics::default())).abs() < 0.01);
        assert!((offs[3] - offs[2]).abs() < 0.01, "separator zero height");
        let gap = m.paragraph_spacing.max(0) as f64;
        assert!((offs[4] - offs[3] - (table_row_h(&markhor_theme::Metrics::default()) + gap)).abs() < 0.01);
        // Missing image = one placeholder line + gap.
        assert!((offs[5] - offs[4] - (line_h(&m) + gap)).abs() < 0.01);
        // Image display size: width-scaled, height capped.
        let (dw, dh) = image_display_size(1200.0, 600.0, 600.0, &m);
        assert!(dw <= 600.0 && dh <= image_max_h(&m) + 0.01);
        assert!((dw / dh - 2.0).abs() < 0.01, "aspect kept");
        let (dw, dh) = image_display_size(400.0, 4000.0, 600.0, &m);
        assert!(dh <= image_max_h(&m) + 0.01 && dw < 600.0);
        // Caption adds height only when alt text exists.
        assert!(
            image_block_h(Some((100.0, 100.0)), "cat", 600.0, &m)
                > image_block_h(Some((100.0, 100.0)), "", 600.0, &m)
        );
    }

    #[test]
    fn table_column_widths_cap_to_editor() {
        let m = markhor_theme::Metrics::default();
        let surface = markhor_render::new_surface(4, 4);
        let ctx = cairo::Context::new(&surface).unwrap();
        let rows = vec![
            parse_table_row("| Short | A very long header cell here |").unwrap(),
            parse_table_row("| x | y |").unwrap(),
        ];
        let widths = table_column_widths(&ctx, &rows, 600.0, &m);
        assert_eq!(widths.len(), 2);
        assert!(widths[1] > widths[0], "content-sized: {:?}", widths);
        assert!(widths.iter().sum::<f64>() <= 600.0);
        // Narrow editor: proportional shrink to fit exactly.
        let widths = table_column_widths(&ctx, &rows, 120.0, &m);
        assert!(widths.iter().sum::<f64>() <= 120.01, "{:?}", widths);
        assert!(widths[1] > widths[0]);
    }

    #[test]
    fn list_scrollbar_geometry_and_drag_math() {
        // 300x600 sidebar, no folders: All + 3 smart +
        // Recently Deleted = 5 tree rows, list top 289,
        // 4 rows visible at 64 px pitch, 20 notes ->
        // max offset 16 rows, track 289..546, thumb
        // h=51, page = 4.
        assert_eq!(list_top_y(600, 0, &markhor_theme::Metrics::default()), 289);
        assert_eq!(list_visible_rows(600, 0, &markhor_theme::Metrics::default()), 4);
        assert!(list_scrollbar(300, 600, 0, 4, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(list_scrollbar(300, 600, 0, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = list_scrollbar(300, 600, 0, 20, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (290, 289, 257));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (289, 51, 16, 4));
        // Folders push the list down: 2 folders -> top 304,
        // 3 visible rows, max offset 17.
        let sb2 = list_scrollbar(300, 600, 2, 20, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb2.track_y, sb2.max_off, sb2.page), (304, 17, 3));
        // Grab at thumb centre (grab=45): no jump, half
        // travel (+136) lands at half the offset, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(229, 45, 184, 362, 90, 15), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(365, 45, 184, 362, 90, 15), 8);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 45, 184, 362, 90, 15), 15);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 45, 184, 362, 90, 15), 0);
        let end = list_scrollbar(300, 600, 0, 20, 16, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 289 + 257);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(end.thumb_y + 25, 25, 289, 257, end.thumb_h, 16), 16);
        // Track click pages one viewport of rows, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(530, 184, 362, 0, 15, 5, false), 5);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(200, 184, 362, 8, 15, 5, false), 3);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(365, 184, 362, 0, 15, 5, true), 7);
    }

    #[test]
    fn folder_tree_scroll_geometry() {
        let m = markhor_theme::Metrics::default();
        // 14 folders at client h 572: 19 rows (All + 3
        // smart + 14 + Recently Deleted), content 646,
        // viewport capped at half the space above the
        // list foot (171), notes list keeps 3 rows.
        let g = folder_geom(300, 572, 14, 0, &m);
        assert_eq!((g.top, g.view_h, g.content_h, g.max_off), (78, 171, 646, 475));
        assert_eq!((g.rows, g.list_top, g.track_x, g.page), (19, 290, 290, 171));
        assert_eq!(list_visible_rows(572, 14, &m), 3);
        assert_eq!(g.thumb_y, 78);
        assert!(g.thumb_h >= 28 && g.thumb_h < 171);
        let end = folder_geom(300, 572, 14, 475, &m);
        assert_eq!(end.thumb_y + end.thumb_h, 78 + 171);
        // Offsets clamp for the thumb.
        assert_eq!(folder_geom(300, 572, 14, 9999, &m).thumb_y, end.thumb_y);
        assert_eq!(folder_geom(300, 572, 14, -50, &m).thumb_y, 78);
        // 3 folders = 8 rows (272 > cap 171): capped
        // viewport with thumb, same list_top.
        let fit = folder_geom(300, 572, 3, 0, &m);
        assert_eq!((fit.view_h, fit.max_off, fit.list_top), (171, 101, 290));
        assert!(fit.thumb_h > 0);
        assert_eq!(list_top_y(572, 2, &m), 290);
        // Shared drag/track math reaches both ends and
        // pages one viewport.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 10, 78, 173, g.thumb_h, 371), 371);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 10, 78, 173, g.thumb_h, 371), 0);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(240, 78, 173, 0, 371, 173, false), 173);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(85, 78, 173, 371, 371, 173, false), 198);
    }

    #[test]
    fn notes_empty_and_toolbar_geometry() {
        let m = markhor_theme::Metrics::default();
        // Default 980 wide: px=300, pw=680, the
        // 600 px box exact, centred on the pane
        // (the old (sw+w)/2 centre was already
        // the pane centre; the width was not
        // bounded).
        let g = notes_empty_geom(300, 680, &m);
        assert_eq!((g.cx, g.w), (640, 600));
        // Narrow 700: pane-bounded (was box
        // 200..800 against the 300..700 pane).
        let g = notes_empty_geom(300, 400, &m);
        assert_eq!((g.cx, g.w), (500, 400));
        // Degenerate panes clamp at 0.
        let g = notes_empty_geom(300, -50, &m);
        assert_eq!((g.cx, g.w), (300, 0));
        assert_eq!(pane_text_w(300, 28), 272);
        assert_eq!(pane_text_w(20, 28), 0);
        // Toolbar natural widths: floors exact
        // when measured labels fit, grown when
        // they do not.
        let floors = [34, 34, 94, 104, 78, 70, 58, 82];
        assert_eq!(toolbar_natural(&floors, &[20; 8]), floors.to_vec());
        let grown = toolbar_natural(&floors,
            &[20, 20, 120, 20, 20, 20, 20, 20]);
        assert_eq!(grown[2], 120);
        // Exact at the default editor width
        // (610 with spacing_sm gaps <= ew 624);
        // bounded inside narrow ew 344.
        let exact = markhor_appkit::bounded_button_row_gap(
            &floors, 624, m.spacing_sm, &m);
        assert_eq!(exact, floors.to_vec());
        assert_eq!(exact.iter().sum::<i32>() + 8 * 7, 610);
        let narrow = markhor_appkit::bounded_button_row_gap(
            &floors, 344, m.spacing_sm, &m);
        assert!(narrow.iter().all(|x| *x >= 0));
        assert_eq!(narrow.iter().sum::<i32>() + 8 * 7, 344);
        // Invariant sweep: box inside the pane,
        // toolbar inside ew, no negatives.
        for pw in (0..=900).step_by(7) {
            let g = notes_empty_geom(300, pw, &m);
            assert!(g.w >= 0 && g.w <= pw);
            assert!(g.cx - g.w / 2 >= 300);
            assert!(g.cx + g.w / 2 <= 300 + pw + 1);
            let ew = (pw - 56).max(0);
            let row = markhor_appkit::bounded_button_row_gap(
                &floors, ew, m.spacing_sm, &m);
            assert!(row.iter().all(|x| *x >= 0));
            if ew >= 56 {
                assert!(row.iter().sum::<i32>() + 8 * 7 <= ew);
            }
        }
    }

    #[test]
    fn notes_sidebar_shrink_toolbar_geometry() {
        // v0.0.204: fixed 300 sidebar left
        // ew=124 at 480; format buttons
        // 4,4,12,13,9,8,7,11 default and
        // 3,3,13,13,10,9,6,11 at font_size
        // 17 (v0.0.203 audit). The editor
        // reserve (304) shrinks the sidebar
        // 1:1 below 660, floor 120 at 480.
        let m = markhor_theme::Metrics::default();
        let floors = [34, 34, 94, 104, 78, 70, 58, 82];
        // Wide 980 exact: sw=300, ew=624,
        // toolbar natural total 610.
        assert_eq!(notes_sidebar_w(980, &m), 264); // R110
        let ew = 980 - notes_sidebar_w(980, &m) - 56;
        assert_eq!(ew, 660);
        let exact = markhor_appkit::bounded_button_row_gap(
            &floors, ew, m.spacing_sm, &m);
        assert_eq!(exact, floors.to_vec());
        assert_eq!(exact.iter().sum::<i32>() + 8 * 7, 610);
        // Reserve boundary: 660 still exact,
        // 659 shrinks by 1, ew held at 304.
        assert_eq!(notes_sidebar_w(624, &m), 264); // R110 boundary
        assert_eq!(notes_sidebar_w(623, &m), 263);
        assert_eq!(623 - notes_sidebar_w(623, &m) - 56, 304);
        // Narrow 480: sidebar floor 120,
        // ew=304 (was 124), default toolbar
        // bounded exact, every button a real
        // hit width, row ends at w-28.
        assert_eq!(notes_sidebar_w(480, &m), 120);
        let ew = 480 - notes_sidebar_w(480, &m) - 56;
        assert_eq!(ew, 304);
        let narrow = markhor_appkit::bounded_button_row_gap(
            &floors, ew, m.spacing_sm, &m);
        assert_eq!(narrow, vec![15, 15, 43, 47, 35, 31, 25, 37]);
        assert_eq!(narrow.iter().sum::<i32>() + 8 * 7, 304);
        // font_size 17: measured labels grow
        // past the floors (audit-implied
        // naturals); still bounded in ew=304
        // with every hit >= 10 px (was 3-13).
        let large = [34, 34, 147, 147, 113, 102, 68, 124];
        let row = markhor_appkit::bounded_button_row_gap(
            &large, ew, m.spacing_sm, &m);
        assert_eq!(row, vec![10, 10, 48, 48, 37, 33, 22, 40]);
        assert!(row.iter().all(|x| *x >= 10));
        // No overlap, nothing past the right
        // inset, at both font sizes.
        for row in [&narrow, &row] {
            let mut bx = notes_sidebar_w(480, &m) + 28;
            for wd in row.iter() {
                assert!(*wd > 0 && bx + wd <= 480 - 28);
                bx += wd + m.spacing_sm;
            }
            assert_eq!(bx - m.spacing_sm, 480 - 28);
        }
        // Degenerate widths clamp; an explicit
        // sidebar floor above the reserve wins;
        // editor_min 0 restores the fixed 300.
        assert_eq!(notes_sidebar_w(200, &m), 120);
        assert_eq!(notes_sidebar_w(100, &m), 100);
        assert_eq!(notes_sidebar_w(0, &m), 0);
        let mut m2 = m.clone();
        m2.notes_sidebar_min_width = 400;
        assert_eq!(notes_sidebar_w(480, &m2), 264); // R110
        assert_eq!(notes_sidebar_w(980, &m2), 264); // R110
        let mut m3 = m.clone();
        m3.notes_editor_min_width = 0;
        assert_eq!(notes_sidebar_w(480, &m3), 264); // R110
        // Sweep: sidebar inside the window,
        // ew never below the reserve while
        // the sidebar can still shrink.
        for w in (0..=1100).step_by(7) {
            let sw = notes_sidebar_w(w, &m);
            assert!(sw >= 0 && sw <= w.max(0) && sw <= 264);
            if (480..=624).contains(&w) {
                assert_eq!(w - sw - 56, 304);
            }
        }
    }

    #[test]
    fn folder_reveal_clamp() {
        let m = markhor_theme::Metrics::default();
        // Recently Deleted (idx 18: All + 3 smart + 14
        // folders + trash) from the top: revealed at max
        // offset; All Notes back to 0.
        assert_eq!(folder_reveal(18, 14, 572, 0, &m), 475);
        assert_eq!(folder_reveal(0, 14, 572, 475, &m), 0);
        // Last folder (idx 17, the create case): slot
        // 578..612 revealed with minimum scroll.
        assert_eq!(folder_reveal(17, 14, 572, 0, &m), 441);
        // Already visible: offset unchanged.
        assert_eq!(folder_reveal(2, 14, 572, 0, &m), 0);
        assert_eq!(folder_reveal(5, 14, 572, 100, &m), 100);
        // Just past the fold: minimum scroll.
        assert_eq!(folder_reveal(5, 14, 572, 0, &m), 33);
        // Fits: always 0.
        assert_eq!(folder_reveal(4, 3, 572, 0, &m), 0);
    }
    #[test]
    fn audit_d_editor_scroll_toolbar_and_checkbox_hits() {
        // 120 lines, 20 px each, 400 px viewport.
        let offsets: Vec<f64> = (0..120).map(|i| i as f64 * 20.0).collect();
        let max = editor_max_scroll(&offsets, 400.0);
        assert!(max > 90, "max={}", max);
        // Free scrolling passes the cursor at line 0.
        assert_eq!(resolve_editor_scroll(80, 0, false, &offsets, 400.0, 20.0), 80);
        assert_eq!(resolve_editor_scroll(999, 0, false, &offsets, 400.0, 20.0), max);
        // Following brings a far cursor into view.
        let sc = resolve_editor_scroll(0, 119, true, &offsets, 400.0, 20.0);
        assert!(offsets[119] - offsets[sc] <= 400.0);
        assert_eq!(resolve_editor_scroll(80, 0, true, &offsets, 400.0, 20.0), 0);
        // Toolbar wraps whole, never shrinks.
        let widths = [34, 34, 120, 140, 100, 90, 70, 110];
        let rows = toolbar_rows(&widths, 360, 8);
        assert!(rows.len() >= 2);
        assert_eq!(rows.iter().flatten().count(), 8);
        for row in &rows {
            let total: i32 = row.iter().map(|i| widths[*i]).sum::<i32>()
                + 8 * (row.len() as i32 - 1).max(0);
            assert!(total <= 360, "row {:?} = {}", row, total);
        }
        assert_eq!(toolbar_rows(&widths, 900, 8).len(), 1);
        // Hit order: editor first, checkbox later => checkbox wins.
        let mut hits = Hits::default();
        hits.push(0, 0, 500, 500, "editor");
        hits.push(10, 10, 24, 20, "check:42");
        assert_eq!(hits.at(15, 15).as_deref(), Some("check:42"));
        assert_eq!(hits.at(200, 200).as_deref(), Some("editor"));
    }

    #[test]
    fn duplicate_rel_naming() {
        let none = |_: &str| false;
        assert_eq!(duplicate_rel("idea.md", none), "idea copy.md");
        assert_eq!(duplicate_rel("Work/Projects/idea.md", none), "Work/Projects/idea copy.md");
        let taken = ["idea copy.md", "idea copy 2.md"];
        assert_eq!(
            duplicate_rel("idea.md", |c| taken.contains(&c)),
            "idea copy 3.md"
        );
        // Duplicating the copy numbers it, no "copy copy".
        assert_eq!(duplicate_rel("idea copy.md", |c| c == "idea copy.md"), "idea copy 2.md");
    }

    #[test]
    fn smart_folder_predicates() {
        let mk = |pinned: bool, body: &str, mtime: u64| NoteMeta {
            rel: "n.md".into(),
            title: "N".into(),
            preview: String::new(),
            body_lower: body.into(),
            mtime,
            created: 0,
            pinned,
        };
        let now = 1_800_000_000u64;
        assert!(smart_match("pinned", &mk(true, "", 0), now));
        assert!(!smart_match("pinned", &mk(false, "", 0), now));
        assert!(smart_match("checklists", &mk(false, "- [ ] milk", 0), now));
        assert!(smart_match("checklists", &mk(false, "- [x] done", 0), now));
        assert!(!smart_match("checklists", &mk(false, "plain", 0), now));
        assert!(smart_match("recent", &mk(false, "", now - 3600), now));
        assert!(!smart_match("recent", &mk(false, "", now - 8 * 24 * 3600), now));
    }

    #[test]
    fn note_search_multi_term() {
        assert!(note_search_match("friday", "shopping list", "shopping friday"));
        assert!(note_search_match("friday", "shopping list", "  "));
        assert!(!note_search_match("friday", "shopping list", "shopping monday"));
    }
}
