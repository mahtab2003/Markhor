// SPDX-License-Identifier: GPL-3.0-or-later
//! v0.0.229 (owner round 2 slice 6, audit E1.7): the
//! macOS-style open/save panel, one reusable component
//! in markhor-appkit. Before this, own-image wallpaper
//! selection, Photos import and Theme Editor
//! import/export were raw typed path fields — no
//! browsing, no thumbnails, no search.
//!
//! Host contract: the panel is an overlay card painted
//! over the host window (like the Settings selection
//! modal). The host forwards press/wheel/key while it
//! is open and acts on [`Outcome`]. The panel itself
//! writes nothing (except an explicit New Folder), so
//! Cancel is byte-exact for every host config file.
//! Geometry is one pure function shared by paint and
//! press, so the two can never disagree.

use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::{edit_line, Key, Metrics, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelKind {
    /// Choose one existing file.
    OpenFile,
    /// Choose a folder (the current folder, or a
    /// selected subfolder).
    OpenFolder,
    /// Choose a destination path (folder + name field).
    SaveFile,
}

#[derive(Debug, Clone)]
pub struct PanelSpec {
    pub title: String,
    pub kind: PanelKind,
    /// Lowercase extensions without dot; empty = all
    /// files selectable. Non-matching files are greyed,
    /// not hidden (macOS behaviour); folders always
    /// navigable.
    pub extensions: Vec<String>,
    pub filter_label: String,
    pub start_dir: PathBuf,
    pub choose_label: String,
    /// SaveFile: initial file name.
    pub save_name: String,
    /// Extra sidebar place shown first (e.g. Wallpapers).
    pub extra_place: Option<(String, PathBuf)>,
    /// S16-005: Ctrl/Shift multi-selection (portal
    /// `multiple`). The outcome stays Chosen(first) for
    /// existing hosts; multi hosts read `selected_paths()`.
    pub multiple: bool,
    /// Start with dotfiles shown (Ctrl+H / Hidden button
    /// toggles either way, S12-005).
    pub show_hidden: bool,
}

/// Pack icon candidates for a file extension (S16-014:
/// the panel painted a "TXT" letter tile although the
/// pack ships real mime icons). First that resolves wins.
pub fn mime_icon_candidates(ext: &str) -> &'static [&'static str] {
    // r300fix3: proper theme mimetype names first (the
    // old table asked for application-zip/text-plain,
    // which WhiteSur/MacTahoe do not ship, so .zip/.txt
    // fell to a custom stretched page tile). A name a
    // user theme lacks redirects in IconCache to that
    // theme's generic for the kind.
    match ext {
        "txt" | "md" | "log" | "text" => &["text-x-generic", "text-plain"],
        "pdf" => &["application-pdf", "text-x-generic"],
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "bmp" =>
            &["image-x-generic", "image"],
        "mp3" | "flac" | "ogg" | "wav" | "m4a" | "opus" | "aac" =>
            &["audio-x-generic"],
        "mp4" | "mkv" | "webm" | "mov" | "avi" => &["video-x-generic"],
        "zip" => &["application-x-zip", "application-x-archive"],
        "tar" | "gz" | "xz" | "7z" | "rar" =>
            &["application-x-archive", "package-x-generic"],
        "iso" | "dmg" | "img" => &["application-x-cd-image"],
        "html" | "htm" => &["text-html", "text-x-generic"],
        "rs" | "py" | "js" | "ts" | "c" | "h" | "cpp" | "sh" | "toml"
        | "json" | "css" => &["text-x-generic"],
        "doc" | "docx" | "odt" | "rtf" => &["x-office-document"],
        "xls" | "xlsx" | "ods" | "csv" => &["x-office-spreadsheet"],
        "ppt" | "pptx" | "odp" => &["x-office-presentation"],
        "deb" => &["application-x-deb", "package-x-generic"],
        "rpm" => &["application-x-rpm", "package-x-generic"],
        "appimage" => &["application-vnd.appimage",
                         "application-x-executable"],
        "" => &["text-x-generic"],
        _ => &["text-x-generic", "unknown"],
    }
}

impl PanelSpec {
    pub fn open_file(title: &str, start_dir: PathBuf) -> PanelSpec {
        PanelSpec {
            title: title.to_string(),
            kind: PanelKind::OpenFile,
            extensions: Vec::new(),
            filter_label: "All files".into(),
            start_dir,
            choose_label: "Choose".into(),
            save_name: String::new(),
            extra_place: None,
            multiple: false,
            show_hidden: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Chosen(PathBuf),
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    Grid,
    List,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Focus {
    Search,
    List,
    SaveName,
}

#[derive(Debug, Clone)]
struct Entry {
    path: PathBuf,
    name: String,
    is_dir: bool,
    size: u64,
    modified: Option<i64>,
    selectable: bool,
}

/// r100fix1 sidebar place: label + real path (shown
/// under the label) + section ("Favourites" /
/// "Locations" for Computer + mounted storage).
#[derive(Debug, Clone)]
struct Place {
    label: String,
    path: PathBuf,
    section: &'static str,
}

pub struct OpenPanel {
    spec: PanelSpec,
    dir: PathBuf,
    entries: Vec<Entry>,
    sel: Option<usize>,
    search: String,
    search_c: usize,
    save_name: String,
    save_c: usize,
    focus: Focus,
    view: View,
    scroll: i32,
    places: Vec<Place>,
    /// r100fix1 async scan: entries stream in from a
    /// worker; the UI never blocks on a folder read
    /// (owner: opening a media folder hung the player).
    scan_rx: Option<std::sync::mpsc::Receiver<(u64, Vec<Entry>, bool)>>,
    scan_gen: u64,
    scanning: bool,
    /// Async image thumbnails (decode off the paint path).
    thumb_rx: Option<std::sync::mpsc::Receiver<(PathBuf, Option<(i32, i32, i32, Vec<u8>)>)>>,
    thumb_tx: Option<std::sync::mpsc::Sender<PathBuf>>,
    thumb_pending: std::collections::HashSet<PathBuf>,
    last_click: Option<(PathBuf, Instant)>,
    thumbs: std::collections::HashMap<PathBuf, Option<cairo::ImageSurface>>,
    pub status: String,
    marked: Vec<PathBuf>,
    show_hidden: bool,
    ctrl: bool,
    shift: bool,
    /// S12-006: save target awaiting Replace/Cancel.
    confirm_overwrite: Option<PathBuf>,
    icons: Option<markhor_render::IconCache>,
    /// Own-window host (portal): card fills the window.
    pub standalone: bool,
}

type Rect = (i32, i32, i32, i32);

fn in_rect(r: Rect, x: i32, y: i32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

/// Panel card geometry. Pure given window + metrics;
/// paint and press share it.
struct Geom {
    card: Rect,
    title: Rect,
    search: Rect,
    sidebar: Rect,
    crumbs: Rect,
    view_grid: Rect,
    view_list: Rect,
    hidden_btn: Rect,
    main: Rect,
    preview: Option<Rect>,
    filter_label: Rect,
    save_field: Option<Rect>,
    new_folder: Rect,
    cancel: Rect,
    choose: Rect,
}

fn geometry_in(win_w: i32, win_h: i32, m: &Metrics, save: bool, standalone: bool) -> Geom {
    let pad = m.card_padding.max(8);
    let gap = m.spacing_sm.max(4);
    let ctrl = m.settings_control_height.max(18);
    let (card_w, card_h) = if standalone {
        (win_w.max(1), win_h.max(1))
    } else {
        (880.min((win_w - 2 * m.spacing_xl).max(320)).min(win_w.max(1)),
         580.min((win_h - 2 * m.spacing_xl).max(340)).min(win_h.max(1)))
    };
    let card_x = ((win_w - card_w) / 2).max(0);
    let card_y = ((win_h - card_h) / 2).max(0);
    let inner_x = card_x + pad;
    let inner_w = (card_w - 2 * pad).max(0);
    let mut y = card_y + pad;
    let search_w = 220.min(inner_w / 2).max(120);
    let title = (inner_x, y, (inner_w - search_w - gap).max(0), ctrl);
    let search = (inner_x + inner_w - search_w, y, search_w, ctrl);
    y += ctrl + gap;
    let footer_y = card_y + card_h - pad - ctrl;
    // r300fix5: gap above Cancel/Choose = pad (below), was spacing_sm.
    let body_h = (footer_y - pad - y).max(0);
    let sidebar_w = 150.min(inner_w / 3).max(96);
    let sidebar = (inner_x, y, sidebar_w, body_h);
    let preview_w = if card_w >= 680 { 184 } else { 0 };
    let main_x = inner_x + sidebar_w + gap;
    let main_w = (inner_w - sidebar_w - gap - if preview_w > 0 { preview_w + gap } else { 0 }).max(0);
    // Grid / List / Hidden (S12-005: hidden files had no
    // control at all; Ctrl+H typed "h" into search).
    let crumbs = (main_x, y, (main_w - 2 * 56 - 72 - 2 * gap).max(0), ctrl);
    let view_grid = (main_x + main_w - 2 * 56 - 72 - 2 * gap, y, 56, ctrl);
    let view_list = (view_grid.0 + 56 + gap, y, 56, ctrl);
    let hidden_btn = (main_x + main_w - 72, y, 72, ctrl);
    let main = (main_x, y + ctrl + gap, main_w, (body_h - ctrl - gap).max(0));
    let preview = if preview_w > 0 {
        Some((main_x + main_w + gap, y, preview_w, body_h))
    } else {
        None
    };
    let btn_w = 110.min((inner_w - gap) / 2).max(64);
    let choose = (inner_x + inner_w - btn_w, footer_y, btn_w, ctrl);
    let cancel = (choose.0 - gap - btn_w, footer_y, btn_w, ctrl);
    let nf_w = ((m.font_size * 7.5) as i32).clamp(110, 160).min(inner_w / 3).max(64);
    let new_folder = (inner_x, footer_y, nf_w, ctrl);
    let (filter_label, save_field) = if save {
        let fx = new_folder.0 + new_folder.2 + gap;
        let fw = (cancel.0 - gap - fx).max(0);
        ((fx, footer_y, 0, ctrl), Some((fx, footer_y, fw, ctrl)))
    } else {
        let fx = new_folder.0 + new_folder.2 + gap;
        ((fx, footer_y, (cancel.0 - gap - fx).max(0), ctrl), None)
    };
    Geom {
        card: (card_x, card_y, card_w, card_h),
        title,
        search,
        sidebar,
        crumbs,
        view_grid,
        view_list,
        hidden_btn,
        main,
        preview,
        filter_label,
        save_field,
        new_folder,
        cancel,
        choose,
    }
}

const CELL_W: i32 = 108;
const CELL_H: i32 = 100;

fn grid_cols(main_w: i32) -> i32 {
    (main_w / CELL_W).max(1)
}

fn entry_rect(geom: &Geom, view: View, index: usize, scroll: i32, m: &Metrics) -> Rect {
    let (mx, my, mw, _) = geom.main;
    match view {
        View::Grid => {
            let cols = grid_cols(mw);
            let col = index as i32 % cols;
            let row = index as i32 / cols;
            (
                mx + col * CELL_W,
                my + row * CELL_H - scroll,
                CELL_W - m.spacing_sm,
                CELL_H - m.spacing_sm,
            )
        }
        View::List => {
            let row_h = m.list_row_height.max(24);
            (mx, my + index as i32 * row_h - scroll, mw, row_h - 2)
        }
    }
}

fn content_height(geom: &Geom, view: View, count: usize, m: &Metrics) -> i32 {
    match view {
        View::Grid => {
            let cols = grid_cols(geom.main.2);
            ((count as i32 + cols - 1) / cols) * CELL_H
        }
        View::List => count as i32 * m.list_row_height.max(24),
    }
}

fn home() -> PathBuf {
    markhor_core::home_dir()
}

fn default_places(extra: &Option<(String, PathBuf)>) -> Vec<Place> {
    let h = home();
    let mut out: Vec<Place> = Vec::new();
    let push = |out: &mut Vec<Place>, label: &str, path: PathBuf,
                    section: &'static str| {
        if !out.iter().any(|q| q.path == path) {
            out.push(Place {
                label: label.to_string(),
                path,
                section,
            });
        }
    };
    if let Some((label, path)) = extra {
        push(&mut out, label, path.clone(), "Favourites");
    }
    // r100fix1: Music/Videos were missing (owner: media
    // open modal had no way to reach media folders).
    for (label, sub) in [
        ("Home", ""),
        ("Desktop", "Desktop"),
        ("Documents", "Documents"),
        ("Downloads", "Downloads"),
        ("Pictures", "Pictures"),
        ("Music", "Music"),
        ("Videos", "Videos"),
    ] {
        let p = if sub.is_empty() { h.clone() } else { h.join(sub) };
        if p.is_dir() {
            push(&mut out, label, p, "Favourites");
        }
    }
    // Locations: the whole computer + mounted/external
    // storage (owner: no external folders / additional
    // storage selection at all).
    push(&mut out, "Computer", PathBuf::from("/"), "Locations");
    let mounts = std::fs::read_to_string("/proc/mounts")
        .unwrap_or_default();
    for (label, path) in mount_places(&mounts) {
        if path.is_dir() {
            push(&mut out, &label, path, "Locations");
        }
    }
    out
}

/// Mounted-storage places from /proc/mounts text: user
/// mounts (/media, /run/media, /mnt) and other real
/// filesystems, never pseudo/system mounts. Pure.
fn mount_places(mounts: &str) -> Vec<(String, PathBuf)> {
    const REAL_FS: &[&str] = &[
        "ext2", "ext3", "ext4", "btrfs", "xfs", "f2fs", "vfat",
        "exfat", "ntfs", "ntfs3", "iso9660", "udf", "zfs",
    ];
    const SKIP: &[&str] = &[
        "/", "/boot", "/boot/efi", "/efi", "/home",
    ];
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    for line in mounts.lines() {
        let mut parts = line.split_whitespace();
        let (_dev, mount, fstype) =
            match (parts.next(), parts.next(), parts.next()) {
                (Some(d), Some(m), Some(f)) => (d, m, f),
                _ => continue,
            };
        // /proc/mounts octal-escapes spaces etc.
        let mount = mount.replace("\\040", " ")
            .replace("\\011", "\t").replace("\\134", "\\");
        let user_mount = mount.starts_with("/media/")
            || mount.starts_with("/run/media/")
            || mount.starts_with("/mnt/");
        if !user_mount && !REAL_FS.contains(&fstype) {
            continue;
        }
        if SKIP.contains(&mount.as_str())
            || mount.starts_with("/snap/")
            || mount.starts_with("/var/lib/")
        {
            continue;
        }
        let path = PathBuf::from(&mount);
        if out.iter().any(|(_, q)| q == &path) {
            continue;
        }
        let label = path.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| mount.clone());
        out.push((label, path));
    }
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

impl OpenPanel {
    pub fn new(spec: PanelSpec) -> OpenPanel {
        let dir = if spec.start_dir.is_dir() {
            spec.start_dir.clone()
        } else {
            home()
        };
        let places = default_places(&spec.extra_place);
        let save_name = spec.save_name.clone();
        let save_c = save_name.len();
        let focus = if spec.kind == PanelKind::SaveFile {
            Focus::SaveName
        } else {
            Focus::List
        };
        let mut panel = OpenPanel {
            spec,
            dir,
            entries: Vec::new(),
            sel: None,
            search: String::new(),
            search_c: 0,
            save_name,
            save_c,
            focus,
            view: View::Grid,
            scroll: 0,
            places,
            scan_rx: None,
            scan_gen: 0,
            scanning: false,
            thumb_rx: None,
            thumb_tx: None,
            thumb_pending: std::collections::HashSet::new(),
            last_click: None,
            thumbs: std::collections::HashMap::new(),
            status: String::new(),
            marked: Vec::new(),
            show_hidden: false,
            ctrl: false,
            shift: false,
            confirm_overwrite: None,
            icons: None,
            standalone: false,
        };
        panel.show_hidden = panel.spec.show_hidden;
        panel.rescan();
        panel
    }

    pub fn title(&self) -> &str {
        &self.spec.title
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Host forwards the event modifier state before
    /// press/key (Ctrl/Shift click, Ctrl+H, Ctrl+A).
    pub fn set_modifiers(&mut self, ctrl: bool, shift: bool) {
        self.ctrl = ctrl;
        self.shift = shift;
    }

    /// Every chosen path (multi-selection, or the single
    /// selection). Portal hosts read this after Chosen.
    pub fn selected_paths(&self) -> Vec<PathBuf> {
        if !self.marked.is_empty() {
            return self.marked.clone();
        }
        self.selected().map(|e| vec![e.path.clone()]).unwrap_or_default()
    }

    pub fn show_hidden(&self) -> bool { self.show_hidden }

    /// Paths for a Chosen outcome: the marked set when the
    /// chosen path is part of it, else just that path (a
    /// save target is never the list selection).
    pub fn chosen_paths(&self, first: &Path) -> Vec<PathBuf> {
        if self.marked.iter().any(|q| q == first) {
            self.marked.clone()
        } else {
            vec![first.to_path_buf()]
        }
    }

    fn toggle_hidden(&mut self) {
        self.show_hidden = !self.show_hidden;
        self.marked.clear();
        self.rescan();
    }

    /// r100fix1: folder scan on a worker thread,
    /// entries streaming in chunks. The old rescan
    /// stat'ed every entry on the UI thread (following
    /// symlinks) — a big media folder or a slow
    /// external drive froze the host app, then the
    /// grid painted thousands of cells. Now the panel
    /// paints immediately ("Reading folder…"), entries
    /// appear as they arrive, and selection/playback
    /// work as soon as the first chunk lands.
    fn rescan(&mut self) {
        self.scan_gen = self.scan_gen.wrapping_add(1);
        let gen = self.scan_gen;
        self.entries.clear();
        self.scroll = 0;
        self.sel = None;
        self.scanning = true;
        let (tx, rx) = std::sync::mpsc::channel();
        self.scan_rx = Some(rx);
        let dir = self.dir.clone();
        let q = self.search.trim().to_lowercase();
        let show_hidden = self.show_hidden;
        let kind = self.spec.kind;
        let extensions = self.spec.extensions.clone();
        std::thread::spawn(move || {
            let selectable = |path: &Path, is_dir: bool| -> bool {
                if is_dir {
                    return true;
                }
                match kind {
                    PanelKind::OpenFolder => false,
                    _ => {
                        if extensions.is_empty() {
                            return true;
                        }
                        let ext = path.extension()
                            .map(|e| e.to_string_lossy().to_lowercase())
                            .unwrap_or_default();
                        extensions.iter().any(|e| e == &ext)
                    }
                }
            };
            let make = |path: PathBuf| -> Option<Entry> {
                // symlink_metadata first: never block on a
                // dead symlink target / slow mount stat.
                let meta = std::fs::symlink_metadata(&path).ok()?;
                let name = path.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                if name.starts_with('.') && !show_hidden {
                    return None;
                }
                let is_dir = if meta.file_type().is_symlink() {
                    path.is_dir()
                } else {
                    meta.is_dir()
                };
                Some(Entry {
                    selectable: selectable(&path, is_dir),
                    path,
                    name,
                    is_dir,
                    size: meta.len(),
                    modified: meta.modified().ok()
                        .and_then(|t| t.duration_since(
                            std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64),
                })
            };
            let mut chunk: Vec<Entry> = Vec::new();
            let mut sent = 0usize;
            if q.is_empty() {
                if let Ok(rd) = std::fs::read_dir(&dir) {
                    for e in rd.flatten() {
                        if let Some(entry) = make(e.path()) {
                            chunk.push(entry);
                            if chunk.len() >= 128 {
                                sent += chunk.len();
                                let _ = tx.send((gen,
                                    std::mem::take(&mut chunk), false));
                            }
                        }
                    }
                }
            } else {
                fn walk(
                    dir: &Path, q: &str, depth: i32,
                    show_hidden: bool,
                    make: &dyn Fn(PathBuf) -> Option<Entry>,
                    chunk: &mut Vec<Entry>,
                    tx: &std::sync::mpsc::Sender<(u64, Vec<Entry>, bool)>,
                    gen: u64, sent: &mut usize,
                ) {
                    if depth < 0 || *sent + chunk.len() >= 500 {
                        return;
                    }
                    if let Ok(rd) = std::fs::read_dir(dir) {
                        for e in rd.flatten() {
                            let p = e.path();
                            let name = e.file_name()
                                .to_string_lossy().to_string();
                            if name.starts_with('.') && !show_hidden {
                                continue;
                            }
                            if name.to_lowercase().contains(q) {
                                if let Some(entry) = make(p.clone()) {
                                    chunk.push(entry);
                                    if chunk.len() >= 128 {
                                        *sent += chunk.len();
                                        let _ = tx.send((gen,
                                            std::mem::take(chunk),
                                            false));
                                    }
                                }
                            }
                            if p.is_dir() {
                                walk(&p, q, depth - 1, show_hidden,
                                     make, chunk, tx, gen, sent);
                            }
                            if *sent + chunk.len() >= 500 {
                                return;
                            }
                        }
                    }
                }
                walk(&dir, &q, 3, show_hidden, &make, &mut chunk,
                     &tx, gen, &mut sent);
            }
            let _ = tx.send((gen, chunk, true));
        });
        // First chunk usually lands within a frame for a
        // local folder; drain without blocking so small
        // folders behave exactly as before.
        self.poll_scan();
    }

    /// Drain streamed scan chunks + decoded thumbs.
    /// Returns true when anything changed (host should
    /// repaint). Called from paint/press/key; hosts
    /// with a tick loop may also call it directly.
    pub fn poll(&mut self) -> bool {
        let mut changed = self.poll_scan();
        if let Some(rx) = &self.thumb_rx {
            while let Ok((path, pixels)) = rx.try_recv() {
                self.thumb_pending.remove(&path);
                // Rebuild the surface on this thread
                // (cairo surfaces are not Send).
                let surf = pixels.and_then(|(w, h, stride, data)| {
                    cairo::ImageSurface::create_for_data(
                        data, cairo::Format::ARgb32, w, h, stride)
                        .ok()
                });
                self.thumbs.insert(path, surf);
                changed = true;
            }
        }
        changed
    }

    /// True while a scan or thumbnail decode is in
    /// flight — hosts tick/repaint while this holds.
    pub fn needs_tick(&self) -> bool {
        self.scanning || !self.thumb_pending.is_empty()
    }

    fn poll_scan(&mut self) -> bool {
        let mut changed = false;
        let mut done = false;
        if let Some(rx) = &self.scan_rx {
            while let Ok((gen, mut chunk, is_done)) = rx.try_recv() {
                if gen != self.scan_gen {
                    continue;
                }
                self.entries.append(&mut chunk);
                changed = true;
                if is_done {
                    done = true;
                }
            }
        }
        if changed {
            self.entries.sort_by(|a, b| {
                b.is_dir.cmp(&a.is_dir).then_with(|| {
                    a.name.to_lowercase()
                        .cmp(&b.name.to_lowercase())
                })
            });
            if self.sel.is_none() {
                self.sel = self.entries.iter()
                    .position(|e| e.selectable);
            }
        }
        if done {
            self.scanning = false;
            self.scan_rx = None;
            changed = true;
        }
        changed
    }

    fn navigate(&mut self, dir: PathBuf) {
        if dir.is_dir() {
            self.dir = dir;
            self.marked.clear();
            self.search.clear();
            self.search_c = 0;
            self.rescan();
        }
    }

    fn selected(&self) -> Option<&Entry> {
        self.sel.and_then(|i| self.entries.get(i))
    }

    fn can_choose(&self) -> bool {
        match self.spec.kind {
            PanelKind::OpenFile => !self.marked.is_empty() || self
                .selected()
                .map(|e| !e.is_dir && e.selectable)
                .unwrap_or(false),
            PanelKind::OpenFolder => true,
            PanelKind::SaveFile => !self.save_name.trim().is_empty(),
        }
    }

    fn choose(&mut self) -> Option<Outcome> {
        match self.spec.kind {
            PanelKind::OpenFile => {
                if let Some(first) = self.marked.first() {
                    return Some(Outcome::Chosen(first.clone()));
                }
                self.selected()
                    .filter(|e| !e.is_dir && e.selectable)
                    .map(|e| Outcome::Chosen(e.path.clone()))
            }
            PanelKind::OpenFolder => {
                let target = self
                    .selected()
                    .filter(|e| e.is_dir)
                    .map(|e| e.path.clone())
                    .unwrap_or_else(|| self.dir.clone());
                Some(Outcome::Chosen(target))
            }
            PanelKind::SaveFile => {
                let name = self.save_name.trim();
                if name.is_empty() {
                    return None;
                }
                let mut path = self.dir.join(name);
                if path.extension().is_none() {
                    if let Some(ext) = self.spec.extensions.first() {
                        path.set_extension(ext);
                    }
                }
                // S12-006/S16-006: an existing target is
                // NEVER returned silently — Replace must be
                // chosen in the confirmation card first.
                if path.exists() {
                    self.confirm_overwrite = Some(path);
                    return None;
                }
                Some(Outcome::Chosen(path))
            }
        }
    }

    /// Confirmation card + button rects, shared by paint
    /// and press.
    fn confirm_rects(&self, win_w: i32, win_h: i32, m: &Metrics)
        -> (Rect, Rect, Rect)
    {
        let w = 400.min((win_w - 32).max(240));
        let h = m.card_padding * 2
            + markhor_render::line_height(m, m.heading_font_size) as i32
            + m.spacing_sm
            + 3 * markhor_render::line_height(m, m.font_size) as i32
            + m.spacing_md + m.button_height;
        let c = ((win_w - w) / 2, (win_h - h) / 2, w, h);
        let by = c.1 + c.3 - m.card_padding - m.button_height;
        let replace = (c.0 + c.2 - m.card_padding - 110, by, 110, m.button_height);
        let cancel = (replace.0 - m.spacing_sm - 110, by, 110, m.button_height);
        (c, cancel, replace)
    }

    fn activate_selected(&mut self) -> Option<Outcome> {
        let entry = self.selected()?.clone();
        if entry.is_dir {
            if self.spec.kind == PanelKind::SaveFile {
                self.navigate(entry.path);
                None
            } else if self.spec.kind == PanelKind::OpenFolder {
                // Single activation selects; Choose (or
                // double-click) confirms. Enter on a
                // folder navigates into it (macOS).
                self.navigate(entry.path);
                None
            } else {
                self.navigate(entry.path);
                None
            }
        } else if entry.selectable {
            if self.spec.kind == PanelKind::SaveFile {
                self.save_name = entry.name.clone();
                self.save_c = self.save_name.len();
                None
            } else {
                self.choose()
            }
        } else {
            None
        }
    }

    fn ensure_visible(&mut self, win_w: i32, win_h: i32, m: &Metrics) {
        let geom = geometry_in(win_w, win_h, m, self.spec.kind == PanelKind::SaveFile, self.standalone);
        let Some(sel) = self.sel else { return };
        let r = entry_rect(&geom, self.view, sel, 0, m);
        let top = r.1 - geom.main.1;
        let bottom = top + r.3;
        if top < self.scroll {
            self.scroll = top;
        } else if bottom > self.scroll + geom.main.3 {
            self.scroll = bottom - geom.main.3;
        }
        let max = (content_height(&geom, self.view, self.entries.len(), m) - geom.main.3).max(0);
        self.scroll = self.scroll.clamp(0, max);
    }

    fn move_sel(&mut self, delta: i32, win_w: i32, win_h: i32, m: &Metrics) {
        if self.entries.is_empty() {
            return;
        }
        let cur = self.sel.unwrap_or(0) as i32;
        let next = (cur + delta).clamp(0, self.entries.len() as i32 - 1);
        self.sel = Some(next as usize);
        self.ensure_visible(win_w, win_h, m);
    }

    /// Press routing. detail: 1 = click, 4/5 = wheel.
    /// Returns an outcome when the panel closes.
    pub fn press(
        &mut self,
        x: i32,
        y: i32,
        detail: u8,
        win_w: i32,
        win_h: i32,
        m: &Metrics,
    ) -> Option<Outcome> {
        self.poll();
        let geom = geometry_in(win_w, win_h, m, self.spec.kind == PanelKind::SaveFile, self.standalone);
        if detail == 4 || detail == 5 {
            if in_rect(geom.main, x, y) {
                let step = crate::wheel_delta(detail, 48.0, m.scroll_factor());
                let max = (content_height(&geom, self.view, self.entries.len(), m)
                    - geom.main.3)
                    .max(0);
                self.scroll = (self.scroll + step).clamp(0, max);
            }
            return None;
        }
        if detail != 1 {
            return None;
        }
        if let Some(path) = self.confirm_overwrite.clone() {
            let (_, cancel, replace) = self.confirm_rects(win_w, win_h, m);
            if in_rect(replace, x, y) {
                self.confirm_overwrite = None;
                return Some(Outcome::Chosen(path));
            }
            if in_rect(cancel, x, y) {
                self.confirm_overwrite = None;
            }
            return None; // modal: nothing behind it acts
        }
        if !in_rect(geom.card, x, y) {
            return Some(Outcome::Cancelled);
        }
        if in_rect(geom.cancel, x, y) {
            return Some(Outcome::Cancelled);
        }
        if in_rect(geom.choose, x, y) {
            if self.can_choose() {
                return self.choose();
            }
            self.status = match self.spec.kind {
                PanelKind::SaveFile => "Type a file name first".into(),
                PanelKind::OpenFile => "Select a file first".into(),
                PanelKind::OpenFolder => String::new(),
            };
            return None;
        }
        if in_rect(geom.new_folder, x, y) {
            self.new_folder();
            return None;
        }
        if in_rect(geom.search, x, y) {
            self.focus = Focus::Search;
            return None;
        }
        if let Some(r) = geom.save_field {
            if in_rect(r, x, y) {
                self.focus = Focus::SaveName;
                return None;
            }
        }
        if in_rect(geom.view_grid, x, y) {
            self.view = View::Grid;
            self.scroll = 0;
            return None;
        }
        if in_rect(geom.view_list, x, y) {
            self.view = View::List;
            self.scroll = 0;
            return None;
        }
        if in_rect(geom.hidden_btn, x, y) {
            self.toggle_hidden();
            return None;
        }
        // Sidebar places (section headings + two-line
        // rows; paint uses the same layout).
        for (r, idx) in self.place_rows(&geom, m) {
            if let Some(i) = idx {
                if in_rect(r, x, y) {
                    let path = self.places[i].path.clone();
                    self.navigate(path);
                    return None;
                }
            }
        }
        // Breadcrumb segments.
        for (r, path) in self.crumb_rects(&geom, m) {
            if in_rect(r, x, y) {
                self.navigate(path);
                return None;
            }
        }
        // Entries.
        if in_rect(geom.main, x, y) {
            self.focus = Focus::List;
            for i in 0..self.entries.len() {
                let r = entry_rect(&geom, self.view, i, self.scroll, m);
                if r.1 + r.3 < geom.main.1 || r.1 > geom.main.1 + geom.main.3 {
                    continue;
                }
                if in_rect(r, x, y) {
                    let entry = self.entries[i].clone();
                    let now = Instant::now();
                    let double = self
                        .last_click
                        .as_ref()
                        .map(|(p, at)| {
                            p == &entry.path
                                && now.duration_since(*at).as_millis() < 450
                        })
                        .unwrap_or(false);
                    // S16-005 multi-selection: Ctrl toggles,
                    // Shift ranges from the old selection,
                    // a plain click starts a fresh set.
                    if self.spec.multiple && (self.ctrl || self.shift)
                        && entry.selectable
                        && (self.spec.kind != PanelKind::OpenFile || !entry.is_dir)
                    {
                        if self.shift {
                            let from = self.sel.unwrap_or(i);
                            let (lo, hi) = (from.min(i), from.max(i));
                            self.marked = self.entries[lo..=hi].iter()
                                .filter(|e| e.selectable
                                    && (self.spec.kind != PanelKind::OpenFile || !e.is_dir))
                                .map(|e| e.path.clone()).collect();
                        } else if let Some(pos) =
                            self.marked.iter().position(|q| q == &entry.path)
                        {
                            self.marked.remove(pos);
                        } else {
                            if self.marked.is_empty() {
                                if let Some(cur) = self.selected() {
                                    if cur.selectable && !cur.is_dir {
                                        self.marked.push(cur.path.clone());
                                    }
                                }
                            }
                            if !self.marked.contains(&entry.path) {
                                self.marked.push(entry.path.clone());
                            }
                        }
                        self.sel = Some(i);
                        self.last_click = None;
                        return None;
                    }
                    if self.spec.multiple { self.marked.clear(); }
                    self.sel = Some(i);
                    self.last_click = Some((entry.path.clone(), now));
                    if double {
                        if entry.is_dir {
                            if self.spec.kind == PanelKind::OpenFolder {
                                return Some(Outcome::Chosen(entry.path));
                            }
                            self.navigate(entry.path);
                            return None;
                        }
                        return self.activate_selected();
                    }
                    if self.spec.kind == PanelKind::SaveFile && !entry.is_dir && entry.selectable {
                        self.save_name = entry.name.clone();
                        self.save_c = self.save_name.len();
                    }
                    return None;
                }
            }
        }
        None
    }

    fn new_folder(&mut self) {
        let mut name = "untitled folder".to_string();
        let mut n = 2;
        while self.dir.join(&name).exists() {
            name = format!("untitled folder {}", n);
            n += 1;
        }
        match std::fs::create_dir(self.dir.join(&name)) {
            Ok(()) => {
                self.status = format!("Created {}", name);
                self.rescan();
                self.sel = self.entries.iter().position(|e| e.name == name);
            }
            Err(e) => self.status = format!("Could not create folder: {}", e),
        }
    }

    fn crumb_rects(&self, geom: &Geom, m: &Metrics) -> Vec<(Rect, PathBuf)> {
        // Ancestors from root to current dir; segment
        // widths from name length (paint ellipsises
        // inside the same rects, so press == paint).
        let mut chain: Vec<PathBuf> = Vec::new();
        let mut cur: Option<&Path> = Some(&self.dir);
        while let Some(p) = cur {
            chain.push(p.to_path_buf());
            cur = p.parent();
        }
        chain.reverse();
        // Keep the last segments that fit.
        let char_w = (m.font_size * 0.74).max(5.0);
        let seg_w = |p: &Path| -> i32 {
            let label = crumb_label(p);
            (label.chars().count() as f64 * char_w) as i32 + 2 * m.spacing_sm + 26
        };
        let mut start = 0;
        while start + 1 < chain.len()
            && chain.iter().skip(start).map(|p| seg_w(p)).sum::<i32>() > geom.crumbs.2
        {
            start += 1;
        }
        let mut out = Vec::new();
        let mut x = geom.crumbs.0;
        for p in chain.iter().skip(start) {
            let w = seg_w(p).min(geom.crumbs.0 + geom.crumbs.2 - x);
            if w <= 0 {
                break;
            }
            out.push(((x, geom.crumbs.1, w, geom.crumbs.3), p.clone()));
            x += w;
        }
        out
    }

    /// Key routing. `cmd` = Cmd/Super modifier held
    /// (Cmd+Up = parent folder).
    pub fn key(
        &mut self,
        key: &Key,
        cmd: bool,
        win_w: i32,
        win_h: i32,
        m: &Metrics,
    ) -> Option<Outcome> {
        let geom = geometry_in(win_w, win_h, m, self.spec.kind == PanelKind::SaveFile, self.standalone);
        let cols = match self.view {
            View::Grid => grid_cols(geom.main.2),
            View::List => 1,
        };
        if let Some(path) = self.confirm_overwrite.clone() {
            return match key {
                Key::Enter => {
                    self.confirm_overwrite = None;
                    Some(Outcome::Chosen(path))
                }
                Key::Escape => {
                    self.confirm_overwrite = None;
                    None
                }
                _ => None,
            };
        }
        if self.ctrl || cmd {
            if let Key::Char(c) = key {
                match c.to_ascii_lowercase() {
                    'h' => { self.toggle_hidden(); return None; }
                    'l' => {
                        // Go to folder: type a path in the
                        // search field, Enter navigates.
                        self.focus = Focus::Search;
                        self.search = self.dir.to_string_lossy()
                            .to_string();
                        self.search_c = self.search.len();
                        return None;
                    }
                    'a' if self.spec.multiple => {
                        self.marked = self.entries.iter()
                            .filter(|e| e.selectable
                                && (self.spec.kind != PanelKind::OpenFile || !e.is_dir))
                            .map(|e| e.path.clone()).collect();
                        return None;
                    }
                    _ => {}
                }
            }
        }
        match key {
            Key::Escape => return Some(Outcome::Cancelled),
            Key::Enter => {
                if self.focus == Focus::Search
                    && self.search.trim_start().starts_with('/')
                {
                    let target = PathBuf::from(
                        self.search.trim().to_string());
                    if target.is_dir() {
                        self.focus = Focus::List;
                        self.navigate(target);
                        return None;
                    }
                    self.status = format!(
                        "No such folder: {}", self.search.trim());
                    return None;
                }
                if self.focus == Focus::SaveName || !self.marked.is_empty() {
                    return self.choose();
                }
                if let Some(out) = self.activate_selected() {
                    return Some(out);
                }
                if self.can_choose() && self.spec.kind != PanelKind::OpenFile {
                    return self.choose();
                }
                return None;
            }
            Key::Tab => {
                self.focus = match self.focus {
                    Focus::List => Focus::Search,
                    Focus::Search => {
                        if self.spec.kind == PanelKind::SaveFile {
                            Focus::SaveName
                        } else {
                            Focus::List
                        }
                    }
                    Focus::SaveName => Focus::List,
                };
                return None;
            }
            Key::Up if cmd => {
                if let Some(parent) = self.dir.parent().map(|p| p.to_path_buf()) {
                    self.navigate(parent);
                }
                return None;
            }
            Key::Left => {
                if self.focus == Focus::List {
                    self.move_sel(-1, win_w, win_h, m);
                    return None;
                }
            }
            Key::Right => {
                if self.focus == Focus::List {
                    self.move_sel(1, win_w, win_h, m);
                    return None;
                }
            }
            Key::Up => {
                if self.focus == Focus::List {
                    self.move_sel(-cols, win_w, win_h, m);
                    return None;
                }
            }
            Key::Down => {
                if self.focus == Focus::List {
                    self.move_sel(cols, win_w, win_h, m);
                    return None;
                }
            }
            Key::PageUp => {
                self.move_sel(-cols * 4, win_w, win_h, m);
                return None;
            }
            Key::PageDown => {
                self.move_sel(cols * 4, win_w, win_h, m);
                return None;
            }
            Key::Home => {
                if self.focus == Focus::List {
                    self.sel = Some(0);
                    self.scroll = 0;
                    return None;
                }
            }
            Key::End => {
                if self.focus == Focus::List && !self.entries.is_empty() {
                    self.sel = Some(self.entries.len() - 1);
                    self.ensure_visible(win_w, win_h, m);
                    return None;
                }
            }
            _ => {}
        }
        // Text editing for the focused field; typing in
        // the list starts a search (type-ahead).
        match self.focus {
            Focus::Search => {
                if edit_line(&mut self.search, &mut self.search_c, key) {
                    self.rescan();
                }
            }
            Focus::SaveName => {
                edit_line(&mut self.save_name, &mut self.save_c, key);
            }
            Focus::List => {
                if let Key::Char(c) = key {
                    if *c != ' ' {
                        self.focus = Focus::Search;
                        self.search = c.to_string();
                        self.search_c = self.search.len();
                        self.rescan();
                    }
                } else if *key == Key::Backspace {
                    if let Some(parent) = self.dir.parent().map(|p| p.to_path_buf()) {
                        self.navigate(parent);
                    }
                }
            }
        }
        None
    }

    /// One-line geometry/state log for proofs (real
    /// click coordinates come from here, never guessed).
    pub fn log_line(&self, win_w: i32, win_h: i32, m: &Metrics) -> String {
        let geom = geometry_in(win_w, win_h, m, self.spec.kind == PanelKind::SaveFile, self.standalone);
        let sel = self.selected().map(|e| e.name.clone()).unwrap_or_default();
        let first = if self.entries.is_empty() {
            (0, 0, 0, 0)
        } else {
            entry_rect(&geom, self.view, 0, self.scroll, m)
        };
        let places: Vec<String> = self
            .place_rows(&geom, m)
            .iter()
            .filter_map(|(r, idx)| idx.map(|i| (r, i)))
            .map(|(r, i)| {
                format!(
                    "{}@{},{}",
                    self.places[i].label.replace(' ', "_"),
                    r.0 + r.2 / 2,
                    r.1 + r.3 / 2
                )
            })
            .collect();
        format!(
            "OPEN_PANEL title={:?} dir={} entries={} sel={:?} view={} search={:?} scroll={} \
             card={},{},{},{} search_xy={},{} choose_xy={},{} cancel_xy={},{} \
             grid_xy={},{} list_xy={},{} first_xy={},{} places={} hidden={} hidden_xy={},{} marked={} confirm={}",
            self.spec.title,
            self.dir.display(),
            self.entries.len(),
            sel,
            match self.view { View::Grid => "grid", View::List => "list" },
            self.search,
            self.scroll,
            geom.card.0, geom.card.1, geom.card.2, geom.card.3,
            geom.search.0 + geom.search.2 / 2, geom.search.1 + geom.search.3 / 2,
            geom.choose.0 + geom.choose.2 / 2, geom.choose.1 + geom.choose.3 / 2,
            geom.cancel.0 + geom.cancel.2 / 2, geom.cancel.1 + geom.cancel.3 / 2,
            geom.view_grid.0 + geom.view_grid.2 / 2, geom.view_grid.1 + geom.view_grid.3 / 2,
            geom.view_list.0 + geom.view_list.2 / 2, geom.view_list.1 + geom.view_list.3 / 2,
            first.0 + first.2 / 2, first.1 + first.3 / 2,
            places.join(";"),
            self.show_hidden,
            geom.hidden_btn.0 + geom.hidden_btn.2 / 2,
            geom.hidden_btn.1 + geom.hidden_btn.3 / 2,
            self.marked.len(),
            self.confirm_overwrite.as_ref()
                .map(|p| p.display().to_string()).unwrap_or_default()
        )
    }

    fn thumb(&mut self, path: &Path) -> Option<cairo::ImageSurface> {
        if let Some(hit) = self.thumbs.get(path) {
            return hit.clone();
        }
        // r100fix1: decode on a worker, never on the
        // paint path (a folder of large photos froze
        // the panel). Placeholder icon paints meanwhile;
        // the thumb swaps in when poll() drains it.
        if self.thumb_pending.insert(path.to_path_buf()) {
            if self.thumb_tx.is_none() {
                let (req_tx, req_rx) =
                    std::sync::mpsc::channel::<PathBuf>();
                let (res_tx, res_rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    while let Ok(p) = req_rx.recv() {
                        let pixels = crate::load_image_cached(&p, 192)
                            .and_then(|mut surf| {
                                surf.flush();
                                let (w, h, stride) = (surf.width(),
                                    surf.height(), surf.stride());
                                surf.data().ok()
                                    .map(|d| (w, h, stride, d.to_vec()))
                            });
                        if res_tx.send((p, pixels)).is_err() {
                            break;
                        }
                    }
                });
                self.thumb_tx = Some(req_tx);
                self.thumb_rx = Some(res_rx);
            }
            if let Some(tx) = &self.thumb_tx {
                let _ = tx.send(path.to_path_buf());
            }
        }
        None
    }

    /// Paint the overlay over the whole host window.
    pub fn paint(&mut self, ctx: &cairo::Context, win_w: i32, win_h: i32, m: &Metrics, t: &Theme) {
        self.poll();
        let geom = geometry_in(win_w, win_h, m, self.spec.kind == PanelKind::SaveFile, self.standalone);
        let pad = m.card_padding.max(8);
        // Scrim + card (standalone: surface only). Shared
        // black scrim, never colors.text (near-white in
        // dark mode, the 2026-12-21 grey-slab defect).
        if self.standalone {
            markhor_render::set(ctx, t.colors.c(&t.colors.surface));
            ctx.rectangle(0.0, 0.0, win_w as f64, win_h as f64);
            let _ = ctx.fill();
        } else {
            markhor_render::paint_scrim(ctx, 0.0, 0.0,
                win_w as f64, win_h as f64);
        }
        markhor_render::fill_rounded(
            ctx,
            geom.card.0 as f64,
            geom.card.1 as f64,
            geom.card.2 as f64,
            geom.card.3 as f64,
            m.card_radius,
            t.colors.c(&t.colors.surface),
        );
        if !self.standalone {
            // Standalone the card IS the (WM-framed) window:
            // its own edge stroke would double-border.
            markhor_render::stroke_rounded(
                ctx,
                geom.card.0 as f64,
                geom.card.1 as f64,
                geom.card.2 as f64,
                geom.card.3 as f64,
                m.card_radius,
                t.colors.c(&t.colors.border),
                1.0,
            );
        }
        // Title + search.
        markhor_render::draw_text_box_vcenter(
            ctx,
            geom.title.0 as f64,
            geom.title.1 as f64,
            geom.title.2 as f64,
            geom.title.3 as f64,
            &m.font_family,
            m.heading_font_size,
            markhor_render::Weight::Bold,
            t.colors.c(&t.colors.text),
            &self.spec.title,
            false,
        );
        let mut hits = crate::Hits::default();
        crate::search_field(
            ctx,
            &mut hits,
            geom.search.0,
            geom.search.1,
            geom.search.2,
            &self.search.clone(),
            self.search_c,
            self.focus == Focus::Search,
            "Search",
            "panel:search",
            None, // paint-only hits; no dead clear disc
            m,
            t,
        );
        // Sidebar places.
        markhor_render::fill_rounded(
            ctx,
            geom.sidebar.0 as f64,
            geom.sidebar.1 as f64,
            geom.sidebar.2 as f64,
            geom.sidebar.3 as f64,
            m.radius_md,
            t.colors.c(&t.colors.background),
        );
        // r100fix1: Favourites + Locations sections,
        // each place two-line (label + path).
        for (r, idx) in self.place_rows(&geom, m) {
            if r.1 + r.3 > geom.sidebar.1 + geom.sidebar.3 {
                break;
            }
            if let Some(i) = idx {
                let place = self.places[i].clone();
                let active = self.dir == place.path;
                if active {
                    markhor_render::fill_rounded(
                        ctx,
                        (geom.sidebar.0 + m.spacing_xs) as f64,
                        r.1 as f64,
                        (geom.sidebar.2 - 2 * m.spacing_xs) as f64,
                        r.3 as f64,
                        m.selection_radius,
                        t.colors.c(&t.colors.selection)
                            .with_alpha(0.35),
                    );
                }
                // r300fix3: offsets from place_row_geom
                // (line-height derived, fits the row);
                // path home-folded + middle-truncated to
                // the sidebar width so it can neither
                // overlap the next label nor hide its
                // distinguishing tail behind an ellipsis.
                let (_, label_dy, path_dy) = place_row_geom(m);
                let text_w = (geom.sidebar.2 - 2 * m.spacing_md).max(0) as f64;
                markhor_render::draw_text_box(
                    ctx,
                    (geom.sidebar.0 + m.spacing_md) as f64,
                    (r.1 + label_dy) as f64,
                    text_w,
                    &m.font_family,
                    m.font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text),
                    &place.label,
                    false,
                );
                let path_text = truncate_middle(
                    &display_path(&place.path),
                    text_w,
                    &|txt| markhor_render::text_size(
                        ctx, &m.font_family, m.small_font_size,
                        markhor_render::Weight::Normal, txt).0,
                );
                markhor_render::draw_text_box(
                    ctx,
                    (geom.sidebar.0 + m.spacing_md) as f64,
                    (r.1 + path_dy) as f64,
                    text_w,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    &path_text,
                    false,
                );
            }
        }
        // Section headings (painted from the same rows).
        {
            let mut section = "";
            let rows = self.place_rows(&geom, m);
            for (j, (r, idx)) in rows.iter().enumerate() {
                if idx.is_none() {
                    // Next place row names the section.
                    let name = rows[j + 1..].iter()
                        .find_map(|(_, i)| *i)
                        .map(|i| self.places[i].section)
                        .unwrap_or("");
                    if name != section {
                        section = name;
                        markhor_render::draw_text_box(
                            ctx,
                            (geom.sidebar.0 + m.spacing_md) as f64,
                            (r.1 + m.spacing_xs) as f64,
                            (geom.sidebar.2 - 2 * m.spacing_md) as f64,
                            &m.font_family,
                            m.small_font_size,
                            markhor_render::Weight::Semibold,
                            t.colors.c(&t.colors.text_secondary),
                            name,
                            false,
                        );
                    }
                }
            }
        }
        // Breadcrumbs + view toggle.
        for (r, path) in self.crumb_rects(&geom, m) {
            let label = crumb_label(&path);
            let active = path == self.dir;
            markhor_render::fill_rounded(
                ctx,
                r.0 as f64,
                r.1 as f64,
                (r.2 - 4) as f64,
                r.3 as f64,
                m.control_radius,
                if active {
                    t.colors.c(&t.colors.selection).with_alpha(crate::SELECTED_WASH_ALPHA)
                } else {
                    t.colors.c(&t.colors.background)
                },
            );
            crate::draw_crumb_label(ctx, (r.0 + m.spacing_sm) as f64,
                r.1 as f64, (r.2 - 4 - 2 * m.spacing_sm) as f64,
                r.3 as f64, &label, active, m, t);
        }
        for (r, label, active) in [
            (geom.view_grid, "Grid", self.view == View::Grid),
            (geom.view_list, "List", self.view == View::List),
            (geom.hidden_btn, "Hidden", self.show_hidden),
        ] {
            crate::button(ctx, &mut hits, r.0, r.1, r.2, label, active, "panel:view", m, t);
        }
        // Entries, clipped to main.
        let _ = ctx.save();
        ctx.rectangle(
            geom.main.0 as f64,
            geom.main.1 as f64,
            geom.main.2 as f64,
            geom.main.3 as f64,
        );
        ctx.clip();
        if self.entries.is_empty() {
            markhor_render::draw_text_box(
                ctx,
                geom.main.0 as f64,
                (geom.main.1 + m.spacing_lg) as f64,
                geom.main.2 as f64,
                &m.font_family,
                m.font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                if self.scanning {
                    "Reading folder\u{2026}"
                } else if self.search.is_empty() {
                    "This folder is empty."
                } else {
                    "No matches in this folder or its subfolders."
                },
                true,
            );
        }
        let entries = self.entries.clone();
        for (i, entry) in entries.iter().enumerate() {
            let r = entry_rect(&geom, self.view, i, self.scroll, m);
            if r.1 + r.3 < geom.main.1 || r.1 > geom.main.1 + geom.main.3 {
                continue;
            }
            let chosen = self.sel == Some(i) || self.marked.contains(&entry.path);
            self.paint_entry(ctx, entry, r, chosen, m, t);
        }
        let _ = ctx.restore();
        // Scrollbar thumb.
        let max_scroll =
            (content_height(&geom, self.view, self.entries.len(), m) - geom.main.3).max(0);
        if max_scroll > 0 {
            let (thumb_y, thumb_h) = crate::scrollbar_thumb(
                geom.main.1,
                geom.main.3,
                geom.main.3,
                max_scroll,
                self.scroll,
            );
            markhor_render::fill_rounded(
                ctx,
                (geom.main.0 + geom.main.2 - 6) as f64,
                thumb_y as f64,
                6.0,
                thumb_h as f64,
                m.radius_xs,
                t.colors.c(&t.colors.text_secondary).with_alpha(0.7),
            );
        }
        // Preview pane.
        if let Some(pr) = geom.preview {
            self.paint_preview(ctx, pr, m, t);
        }
        // Footer.
        crate::button(
            ctx,
            &mut hits,
            geom.new_folder.0,
            geom.new_folder.1,
            geom.new_folder.2,
            "New Folder",
            false,
            "panel:new-folder",
            m,
            t,
        );
        if let Some(r) = geom.save_field {
            let name = self.save_name.clone();
            crate::text_field(
                ctx,
                &mut hits,
                r.0,
                r.1,
                r.2,
                &name,
                self.save_c,
                self.focus == Focus::SaveName,
                "File name",
                "panel:save-name",
                m,
                t,
            );
        } else {
            let label = if self.status.is_empty() {
                self.spec.filter_label.clone()
            } else {
                self.status.clone()
            };
            markhor_render::draw_text_box_vcenter(
                ctx,
                geom.filter_label.0 as f64,
                geom.filter_label.1 as f64,
                geom.filter_label.2 as f64,
                geom.filter_label.3 as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                &label,
                false,
            );
        }
        crate::button(
            ctx,
            &mut hits,
            geom.cancel.0,
            geom.cancel.1,
            geom.cancel.2,
            "Cancel",
            false,
            "panel:cancel",
            m,
            t,
        );
        let choose_state = crate::ControlState {
            disabled: !self.can_choose(),
            ..Default::default()
        };
        crate::button_state(
            ctx,
            &mut hits,
            geom.choose.0,
            geom.choose.1,
            geom.choose.2,
            &self.spec.choose_label.clone(),
            true,
            "panel:choose",
            choose_state,
            m,
            t,
        );
        let _ = pad;
        // S12-006 overwrite confirmation, modal over the card.
        if let Some(path) = self.confirm_overwrite.clone() {
            let (c, cancel, replace) = self.confirm_rects(win_w, win_h, m);
            markhor_render::paint_scrim(ctx, 0.0, 0.0,
                win_w as f64, win_h as f64);
            markhor_render::fill_rounded(ctx, c.0 as f64, c.1 as f64,
                c.2 as f64, c.3 as f64, m.card_radius,
                t.colors.c(&t.colors.surface));
            markhor_render::stroke_rounded(ctx, c.0 as f64, c.1 as f64,
                c.2 as f64, c.3 as f64, m.card_radius,
                t.colors.c(&t.colors.border), 1.0);
            let name = path.file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            let x = c.0 + m.card_padding;
            let cw = c.2 - 2 * m.card_padding;
            markhor_render::draw_text_box(ctx, x as f64,
                (c.1 + m.card_padding) as f64, cw as f64,
                &m.font_family, m.heading_font_size,
                markhor_render::Weight::Bold,
                t.colors.c(&t.colors.text),
                &format!("\u{201c}{}\u{201d} already exists", name), false);
            markhor_render::draw_text_multiline(ctx, x as f64,
                (c.1 + m.card_padding
                    + markhor_render::line_height(m, m.heading_font_size) as i32
                    + m.spacing_sm) as f64, cw as f64,
                &m.font_family, m.font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "A file with that name is already in this folder. Replacing it overwrites its current contents.",
                3, false);
            crate::button(ctx, &mut hits, cancel.0, cancel.1, cancel.2,
                "Cancel", false, "panel:overwrite-cancel", m, t);
            crate::button(ctx, &mut hits, replace.0, replace.1, replace.2,
                "Replace", true, "panel:overwrite-replace", m, t);
        }
    }

    /// Sidebar layout shared by paint/press/log:
    /// (rect, Some(place index)) for place rows,
    /// (rect, None) for section headings. Rows are
    /// two-line: label + real path (r100fix1 — the
    /// owner could not see where a place pointed).
    fn place_rows(&self, geom: &Geom, m: &Metrics)
        -> Vec<(Rect, Option<usize>)>
    {
        let head_h = (markhor_render::line_height(m, m.small_font_size).ceil() as i32
            + 2 * m.spacing_xs.max(4)).max(20);
        let (row_h, _, _) = place_row_geom(m);
        let mut out = Vec::new();
        let mut y = geom.sidebar.1 + m.spacing_xs;
        let mut section = "";
        for (i, place) in self.places.iter().enumerate() {
            if place.section != section {
                section = place.section;
                out.push(((geom.sidebar.0, y, geom.sidebar.2, head_h),
                          None));
                y += head_h;
            }
            out.push(((geom.sidebar.0, y, geom.sidebar.2, row_h - 2),
                      Some(i)));
            y += row_h;
            if y > geom.sidebar.1 + geom.sidebar.3 {
                break;
            }
        }
        out
    }

    fn paint_entry(
        &mut self,
        ctx: &cairo::Context,
        entry: &Entry,
        r: Rect,
        selected: bool,
        m: &Metrics,
        t: &Theme,
    ) {
        let dim = if entry.selectable || entry.is_dir {
            1.0
        } else {
            m.disabled_alpha
        };
        if selected {
            markhor_render::fill_rounded(
                ctx,
                r.0 as f64,
                r.1 as f64,
                r.2 as f64,
                r.3 as f64,
                m.selection_radius,
                t.colors.c(&t.colors.selection).with_alpha(crate::SELECTED_WASH_ALPHA),
            );
        }
        let text_col = t.colors.c(&t.colors.text).with_alpha(dim);
        match self.view {
            View::Grid => {
                let thumb_h = r.3 - m.list_row_height.max(20) - m.spacing_xs;
                let thumb = (r.0 + m.spacing_xs, r.1 + m.spacing_xs, r.2 - 2 * m.spacing_xs, thumb_h);
                self.paint_thumb(ctx, entry, thumb, dim, m, t);
                markhor_render::draw_text_box(
                    ctx,
                    r.0 as f64,
                    (r.1 + r.3 - m.list_row_height.max(20)) as f64,
                    r.2 as f64,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Normal,
                    text_col,
                    &entry.name,
                    true,
                );
            }
            View::List => {
                let icon = (r.0 + m.spacing_sm, r.1 + 3, 34, (r.3 - 6).max(10));
                self.paint_thumb(ctx, entry, icon, dim, m, t);
                let name_x = r.0 + 34 + 2 * m.spacing_sm;
                let meta = if entry.is_dir {
                    "Folder".to_string()
                } else {
                    markhor_core::names::fmt_storage_bytes(entry.size)
                };
                let meta_w = 90;
                markhor_render::draw_text_box_vcenter(
                    ctx,
                    name_x as f64,
                    r.1 as f64,
                    (r.2 - (name_x - r.0) - meta_w - m.spacing_sm).max(0) as f64,
                    r.3 as f64,
                    &m.font_family,
                    m.font_size,
                    markhor_render::Weight::Normal,
                    text_col,
                    &entry.name,
                    false,
                );
                markhor_render::draw_text_box_vcenter(
                    ctx,
                    (r.0 + r.2 - meta_w - m.spacing_sm) as f64,
                    r.1 as f64,
                    meta_w as f64,
                    r.3 as f64,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary).with_alpha(dim),
                    &meta,
                    false,
                );
            }
        }
    }

    fn paint_thumb(
        &mut self,
        ctx: &cairo::Context,
        entry: &Entry,
        r: Rect,
        dim: f64,
        m: &Metrics,
        t: &Theme,
    ) {
        // r300fix3: every non-thumbnail visual is the
        // THEME icon in a square contain-fit slot centred
        // in the (often wide) thumb box. The old custom
        // fallbacks — a hand-drawn folder glyph and a
        // generic page tile with the extension as text —
        // filled the whole rect, so in grid/preview they
        // stretched wide and in list rows squashed flat.
        // A themed name missing from the user's pack
        // redirects inside IconCache to that theme's
        // generic for the kind (inode-directory/folder,
        // text-x-generic, ...); no custom tile remains.
        let draw_square = |icons: &mut markhor_render::IconCache,
                           ctx: &cairo::Context, name: &str| {
            let size = (r.2.min(r.3)).max(1) as f64;
            let x = r.0 as f64 + (r.2 as f64 - size) / 2.0;
            let y = r.1 as f64 + (r.3 as f64 - size) / 2.0;
            let _ = ctx.save();
            if dim < 1.0 {
                ctx.push_group();
                icons.draw_icon(ctx, name, "", x, y, size);
                let _ = ctx.pop_group_to_source();
                let _ = ctx.paint_with_alpha(dim);
            } else {
                icons.draw_icon(ctx, name, "", x, y, size);
            }
            let _ = ctx.restore();
        };
        if entry.is_dir {
            let icons = self.icons.get_or_insert_with(||
                markhor_render::IconCache::new(&t.icon_theme));
            draw_square(icons, ctx, "folder");
            return;
        }
        if markhor_theme::wallpaper::is_image_name(&entry.name) {
            if let Some(surf) = self.thumb(&entry.path.clone()) {
                let (iw, ih) = (surf.width() as f64, surf.height() as f64);
                if iw >= 1.0 && ih >= 1.0 {
                    // Fit inside the thumb box (whole
                    // image visible — a thumbnail must
                    // not mislead about aspect).
                    let s = (r.2 as f64 / iw).min(r.3 as f64 / ih);
                    let (dw, dh) = (iw * s, ih * s);
                    let dx = r.0 as f64 + (r.2 as f64 - dw) / 2.0;
                    let dy = r.1 as f64 + (r.3 as f64 - dh) / 2.0;
                    let _ = ctx.save();
                    markhor_render::rounded_rect(ctx, dx, dy, dw, dh, m.radius_sm);
                    ctx.clip();
                    ctx.translate(dx, dy);
                    ctx.scale(s, s);
                    let _ = ctx.set_source_surface(&surf, 0.0, 0.0);
                    let _ = ctx.paint_with_alpha(dim);
                    let _ = ctx.restore();
                    return;
                }
            }
        }
        let ext = entry.path.extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let icons = self.icons.get_or_insert_with(||
            markhor_render::IconCache::new(&t.icon_theme));
        // First candidate that resolves; if none does,
        // draw the first anyway so IconCache redirects
        // to the theme generic for its kind.
        let cands = mime_icon_candidates(&ext);
        let name = cands.iter().copied()
            .find(|cand| icons.lookup(cand).is_some())
            .unwrap_or(cands[0]);
        draw_square(icons, ctx, name);
    }

    fn paint_preview(&mut self, ctx: &cairo::Context, pr: Rect, m: &Metrics, t: &Theme) {
        markhor_render::fill_rounded(
            ctx,
            pr.0 as f64,
            pr.1 as f64,
            pr.2 as f64,
            pr.3 as f64,
            m.radius_md,
            t.colors.c(&t.colors.background),
        );
        let pad = m.spacing_md;
        let Some(entry) = self.selected().cloned() else {
            markhor_render::draw_text_box(
                ctx,
                (pr.0 + pad) as f64,
                (pr.1 + pad) as f64,
                (pr.2 - 2 * pad) as f64,
                &m.font_family,
                m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "No selection",
                true,
            );
            return;
        };
        let img_box = (pr.0 + pad, pr.1 + pad, pr.2 - 2 * pad, 150.min(pr.3 / 2));
        if entry.is_dir {
            // Folder glyph centred at a sane size, not
            // stretched over the whole preview box.
            let fw = 96.min(img_box.2);
            let fh = 72.min(img_box.3);
            let fb = (
                img_box.0 + (img_box.2 - fw) / 2,
                img_box.1 + (img_box.3 - fh) / 2,
                fw,
                fh,
            );
            self.paint_thumb(ctx, &entry, fb, 1.0, m, t);
        } else {
            self.paint_thumb(ctx, &entry, img_box, 1.0, m, t);
        }
        let mut y = img_box.1 + img_box.3 + m.spacing_md;
        let line = |ctx: &cairo::Context, y: i32, text: &str, bold: bool| {
            markhor_render::draw_text_box(
                ctx,
                (pr.0 + pad) as f64,
                y as f64,
                (pr.2 - 2 * pad) as f64,
                &m.font_family,
                m.small_font_size,
                if bold {
                    markhor_render::Weight::Semibold
                } else {
                    markhor_render::Weight::Normal
                },
                t.colors.c(if bold { &t.colors.text } else { &t.colors.text_secondary }),
                text,
                true,
            );
        };
        // r300fix3: line advance from the actual line
        // height + a spacing gap (not list_row_height,
        // which could crowd/overlap lines when tokens
        // diverge), path home-folded + middle-truncated
        // to the pane, and no line paints past the
        // preview's bottom padding.
        let line_h = markhor_render::line_height(m, m.small_font_size).ceil() as i32;
        let advance = line_h + m.spacing_sm.max(4);
        let bottom = pr.1 + pr.3 - pad;
        let put = |y: &mut i32, text: &str, bold: bool| {
            if *y + line_h <= bottom {
                line(ctx, *y, text, bold);
            }
            *y += advance;
        };
        put(&mut y, &entry.name, true);
        // r100fix1: where this actually lives.
        let path_text = truncate_middle(
            &display_path(&entry.path),
            (pr.2 - 2 * pad).max(0) as f64,
            &|txt| markhor_render::text_size(
                ctx, &m.font_family, m.small_font_size,
                markhor_render::Weight::Normal, txt).0,
        );
        put(&mut y, &path_text, false);
        if entry.is_dir {
            put(&mut y, "Folder", false);
        } else {
            if let Some((w, h)) = markhor_render::image_dimensions(&entry.path) {
                put(&mut y, &format!("{} pixels",
                    markhor_core::fmt_dimensions(w.max(0) as u64, h.max(0) as u64)), false);
            }
            put(&mut y,
                &markhor_core::names::fmt_storage_bytes(entry.size), false);
        }
        if let Some(ts) = entry.modified {
            let days = ts.div_euclid(86400);
            let date = crate::civil_from_days(days);
            put(&mut y,
                &format!("Modified {:04}-{:02}-{:02}", date.y, date.m, date.d),
                false);
        }
    }
}

/// Two-line sidebar place geometry (r300fix3, owner
/// photo: the path under each place label overlapped
/// the next label). Row height and both line offsets
/// derive from the actual line heights, shared by
/// paint and press through place_rows: label ink,
/// a 2 px gap, path ink, and padding all fit inside
/// the row at any font/metric combination — the old
/// fixed sidebar_row_height+14 row with the path at
/// +3+list_row_height overflowed its row whenever
/// those tokens diverged. Returns (row_h, label_dy,
/// path_dy); the painted rect is row_h-2 (inter-row
/// gap), and both lines end above it.
/// Pure.
fn place_row_geom(m: &Metrics) -> (i32, i32, i32) {
    let label_h = markhor_render::line_height(m, m.font_size).ceil() as i32;
    let path_h = markhor_render::line_height(m, m.small_font_size).ceil() as i32;
    let pad_y = m.spacing_xs.max(4);
    let gap = 2;
    let content_h = pad_y + label_h + gap + path_h + pad_y;
    // A roomier sidebar token still wins, with the
    // two-line block centred in the extra space.
    let row_h = content_h.max(m.sidebar_row_height.max(24) + 14);
    let top = (row_h - 2 - content_h).max(0) / 2;
    (row_h, top + pad_y, top + pad_y + label_h + gap)
}

/// Path as shown in the sidebar/preview: home folded
/// to `~` so the distinguishing tail survives.
fn display_path(path: &Path) -> String {
    let h = home();
    match path.strip_prefix(&h) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~/{}", rest.to_string_lossy()),
        Err(_) => path.to_string_lossy().to_string(),
    }
}

/// Middle-truncate `text` to `max_w` (measured by
/// `measure`), keeping the head and — more of — the
/// tail: a path ellipsised at the end hides exactly
/// the folder name the user is checking, which is
/// how sidebar paths read as overlapping labels.
/// Pure given the measure.
fn truncate_middle(
    text: &str,
    max_w: f64,
    measure: &dyn Fn(&str) -> f64,
) -> String {
    if max_w <= 0.0 || measure(text) <= max_w {
        return text.to_string();
    }
    let chars: Vec<char> = text.chars().collect();
    let build = |keep: usize| -> String {
        let head = keep * 2 / 5;
        let tail = keep - head;
        let mut out: String = chars[..head].iter().collect();
        out.push('\u{2026}');
        out.extend(chars[chars.len() - tail..].iter());
        out
    };
    // Largest keep that fits (monotone in keep).
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi + 1) / 2;
        if measure(&build(mid)) <= max_w {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    build(lo)
}

fn crumb_label(path: &Path) -> String {
    if path == home() {
        return "Home".to_string();
    }
    match path.file_name() {
        Some(n) => n.to_string_lossy().to_string(),
        None => "/".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(tag: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!("markhor-panel-test-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("sub")).unwrap();
        std::fs::write(base.join("alpha.jpg"), b"\xff\xd8\xff").unwrap();
        std::fs::write(base.join("beta.png"), b"\x89PNG").unwrap();
        std::fs::write(base.join("notes.txt"), b"hi").unwrap();
        std::fs::write(base.join("sub/gamma.jpg"), b"\xff\xd8\xff").unwrap();
        base
    }

    fn drain(panel: &mut OpenPanel) {
        for _ in 0..200 {
            panel.poll();
            if !panel.scanning {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panel.poll();
    }

    #[test]
    fn place_rows_path_never_overlaps_next_label() {
        // r300fix3 owner photo: sidebar path overlapped
        // the next place label. At defaults and at
        // divergent font/row tokens, both lines fit
        // inside the painted row with a gap between
        // them and clearance before the next row.
        for (font, small, sidebar, list) in [
            (11.0, 10.0, 32, 30),
            (15.0, 13.0, 24, 40),
            (20.0, 18.0, 24, 24),
            (11.0, 10.0, 64, 18),
        ] {
            let mut m = Metrics::default();
            m.font_size = font;
            m.small_font_size = small;
            m.sidebar_row_height = sidebar;
            m.list_row_height = list;
            let (row_h, label_dy, path_dy) = place_row_geom(&m);
            let label_h = markhor_render::line_height(&m, font).ceil() as i32;
            let path_h = markhor_render::line_height(&m, small).ceil() as i32;
            assert!(label_dy + label_h < path_dy,
                "label/path overlap font={font}");
            assert!(path_dy + path_h <= row_h - 2,
                "path escapes row font={font} sidebar={sidebar}: {} > {}",
                path_dy + path_h, row_h - 2);
            // Next row's label starts a full row later.
            assert!(path_dy + path_h < row_h + label_dy);
        }
        // Middle truncation keeps the tail (the folder
        // being checked) and fits the measured width.
        let measure = |t: &str| t.chars().count() as f64 * 6.0;
        let out = truncate_middle("~/very/long/path/to/Videos", 90.0, &measure);
        assert!(measure(&out) <= 90.0, "{out}");
        assert!(out.ends_with("Videos"), "{out}");
        assert!(out.contains('\u{2026}'), "{out}");
        assert_eq!(truncate_middle("~/Videos", 900.0, &measure), "~/Videos");
        // Mime candidates ask for names the packs ship.
        assert_eq!(mime_icon_candidates("zip")[0], "application-x-zip");
        assert_eq!(mime_icon_candidates("deb")[0], "application-x-deb");
        assert_eq!(mime_icon_candidates("qqq")[0], "text-x-generic");
    }

    #[test]
    fn mount_places_filters_system_mounts() {
        let mounts = "proc /proc proc rw 0 0\n\
            /dev/sda1 / ext4 rw 0 0\n\
            /dev/sdb1 /media/alex/USB\\040DISK vfat rw 0 0\n\
            /dev/sdc1 /mnt/data ext4 rw 0 0\n\
            tmpfs /run/user/1000 tmpfs rw 0 0\n\
            /dev/sdd1 /home ext4 rw 0 0\n\
            /dev/sde1 /srv/media ntfs3 rw 0 0\n";
        let places = mount_places(mounts);
        let paths: Vec<String> = places.iter()
            .map(|(_, p)| p.to_string_lossy().to_string()).collect();
        assert_eq!(paths, vec![
            "/media/alex/USB DISK", "/mnt/data", "/srv/media"]);
        assert_eq!(places[0].0, "USB DISK");
    }

    #[test]
    fn panel_filter_search_and_choose() {
        let base = fixture("filter");
        let m = Metrics::default();
        let mut spec = PanelSpec::open_file("Choose", base.clone());
        spec.extensions = vec!["jpg".into(), "png".into()];
        let mut panel = OpenPanel::new(spec);
        drain(&mut panel);
        // Folder first, then images; txt greyed.
        assert_eq!(panel.entries.len(), 4);
        assert!(panel.entries[0].is_dir);
        let txt = panel.entries.iter().find(|e| e.name == "notes.txt").unwrap();
        assert!(!txt.selectable);
        // Search recurses into subfolders.
        panel.key(&Key::Char('g'), false, 980, 620, &m);
        drain(&mut panel);
        assert!(panel.entries.iter().any(|e| e.name == "gamma.jpg"));
        panel.key(&Key::Escape, false, 980, 620, &m);
        // Fresh panel: keyboard down + enter chooses a file.
        let mut spec = PanelSpec::open_file("Choose", base.clone());
        spec.extensions = vec!["jpg".into(), "png".into()];
        let mut panel = OpenPanel::new(spec);
        drain(&mut panel);
        panel.key(&Key::Right, false, 980, 620, &m);
        let out = panel.key(&Key::Enter, false, 980, 620, &m);
        assert!(matches!(out, Some(Outcome::Chosen(_))));
        // Cancel writes nothing and returns Cancelled.
        let out = panel.press(2, 2, 1, 980, 620, &m);
        assert_eq!(out, Some(Outcome::Cancelled));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn panel_save_name_and_folder_kind() {
        let base = fixture("save");
        let m = Metrics::default();
        let mut spec = PanelSpec::open_file("Export", base.clone());
        spec.kind = PanelKind::SaveFile;
        spec.extensions = vec!["toml".into()];
        spec.save_name = "my-theme".into();
        let mut panel = OpenPanel::new(spec);
        assert_eq!(
            panel.choose(),
            Some(Outcome::Chosen(base.join("my-theme.toml")))
        );
        let mut spec = PanelSpec::open_file("Import", base.clone());
        spec.kind = PanelKind::OpenFolder;
        let panel = OpenPanel::new(spec);
        // No folder selected beyond the first entry
        // (sub): choose returns it; with selection on a
        // file it would return the current folder.
        assert!(panel.can_choose());
        let _ = m;
        let _ = std::fs::remove_dir_all(&base);
    }
    #[test]
    fn hidden_multiple_and_overwrite() {
        let base = fixture("multi");
        std::fs::write(base.join(".secret.txt"), b"x").unwrap();
        let m = Metrics::default();
        let mut spec = PanelSpec::open_file("Open", base.clone());
        spec.multiple = true;
        let mut panel = OpenPanel::new(spec);
        drain(&mut panel);
        assert!(!panel.entries.iter().any(|e| e.name.starts_with('.')));
        panel.set_modifiers(true, false);
        panel.key(&Key::Char('h'), false, 980, 620, &m);
        drain(&mut panel);
        assert!(panel.show_hidden());
        assert!(panel.entries.iter().any(|e| e.name == ".secret.txt"));
        assert!(panel.search.is_empty(), "Ctrl+H must not type");
        // Ctrl+A marks every selectable file, not the folder.
        panel.key(&Key::Char('a'), false, 980, 620, &m);
        assert!(panel.selected_paths().len() >= 4);
        assert!(panel.selected_paths().iter().all(|q| q.is_file()));
        // Overwrite: existing target confirms, Esc backs out,
        // Enter on the card replaces.
        let mut spec = PanelSpec::open_file("Save", base.clone());
        spec.kind = PanelKind::SaveFile;
        spec.save_name = "notes.txt".into();
        let mut panel = OpenPanel::new(spec);
        assert_eq!(panel.key(&Key::Enter, false, 980, 620, &m), None);
        assert!(panel.confirm_overwrite.is_some());
        assert_eq!(panel.key(&Key::Escape, false, 980, 620, &m), None);
        assert!(panel.confirm_overwrite.is_none());
        assert_eq!(panel.key(&Key::Enter, false, 980, 620, &m), None);
        assert_eq!(panel.key(&Key::Enter, false, 980, 620, &m),
            Some(Outcome::Chosen(base.join("notes.txt"))));
        // Directory kind returns a folder, never a file.
        let mut spec = PanelSpec::open_file("Folder", base.clone());
        spec.kind = PanelKind::OpenFolder;
        let mut panel = OpenPanel::new(spec);
        drain(&mut panel);
        match panel.choose() {
            Some(Outcome::Chosen(q)) => assert!(q.is_dir()),
            other => panic!("{:?}", other),
        }
        let _ = std::fs::remove_dir_all(&base);
    }
}
