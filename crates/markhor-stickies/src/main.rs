// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-stickies — Sticky Notes for Markhor (v0.0.17 F2-A).
//!
//! One override-redirect ARGB window per note on the desktop
//! layer. Everything persists in
//! ~/.local/share/markhor/stickies.json (extended compatibly):
//! text, colour, position, size, font size/family, bold/italic/
//! underline, opacity level, float-on-top, translucency and
//! collapsed state, restored at login —
//! markhor-session runs this daemon; `markhor-stickies --new` adds a note
//! (a running daemon picks it up via the store mtime poll).
//! A bare launch does the same when there are no notes yet —
//! it creates and opens one instead of exiting idle — and
//! with notes present it opens them (a second bare launch
//! while the daemon runs just re-presents them, it never
//! starts a duplicate daemon).
//! Float-on-top sets _NET_WM_STATE_ABOVE and re-raises the note
//! every second (override-redirect windows are unmanaged, so the
//! raise is what keeps it above other windows). Translucency
//! paints the note at the theme's translucency_alpha token on a
//! depth-32 window, so the compositor blends it for real.
//!
//! Interactions: click to type (Enter = newline, selection +
//! undo + clipboard work), drag the header band to move,
//! double-click the band to collapse/expand, drag the
//! bottom-right corner to resize, × closes (deletes), right-
//! click for the full menu (colour, font, bold/italic/underline,
//! opacity, float, translucent, collapse, export, print-to-file).
//! Ctrl/Cmd+B/I/U toggle bold/italic/underline on the focused note.
//!
//! Headless hooks: `--new`, `--list`, `--export <all|id> <path>`.

// Shared per-app scaffolding (copied common.rs): this
// app does not use every helper the other apps do.
#[allow(dead_code)]
mod common;

use std::collections::HashMap;

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

use common::{shortcut_letter, Field};
use markhor_theme::LiveTheme;

const COLOURS: [(&str, &str, &str); 6] = [
    // (name, body, band) — user-selectable swatch data.
    ("yellow", "#fff6bf", "#f5e79a"),
    ("pink", "#ffd6dd", "#f7b1bf"),
    ("green", "#d3f9d8", "#a9e5b1"),
    ("blue", "#d0ebff", "#a5d8ff"),
    ("purple", "#e5dbff", "#d0bfff"),
    ("grey", "#e9ecef", "#ced4da"),
];

const FONT_SIZES: [f64; 5] = [11.0, 13.0, 15.0, 18.0, 21.0];
/// User-selectable paper opacity levels (1.0 = fully opaque).
const OPACITY_LEVELS: [f64; 4] = [1.0, 0.85, 0.70, 0.55];
const BAND_H: i32 = 28; // v0.0.211 card padding: small text + 2*spacing_sm

fn colour_of(name: &str) -> (&'static str, &'static str) {
    for (n, body, band) in COLOURS {
        if n == name {
            return (body, band);
        }
    }
    (COLOURS[0].1, COLOURS[0].2)
}

#[derive(Clone)]
struct Note {
    id: String,
    text: String,
    colour: String,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    font_size: f64,      // 0 = theme font_size
    font_family: String, // "" = theme family
    bold: bool,
    italic: bool,
    underline: bool,
    /// Paper opacity 0..1; 0 = follow the legacy `translucent`
    /// bool (theme translucency_alpha when set, else opaque).
    opacity: f64,
    float: bool,
    translucent: bool,
    collapsed: bool,
    saved_h: i32,
}

impl Note {
    fn new(id: String, x: i32, y: i32) -> Note {
        Note {
            id,
            text: String::new(),
            colour: "yellow".into(),
            x,
            y,
            w: 230,
            h: 170,
            font_size: 0.0,
            font_family: String::new(),
            bold: false,
            italic: false,
            underline: false,
            opacity: 0.0,
            float: false,
            translucent: false,
            collapsed: false,
            saved_h: 170,
        }
    }
    fn display_h(&self) -> i32 {
        if self.collapsed {
            BAND_H
        } else {
            self.h
        }
    }
    /// A copy of this note under a new id, offset by
    /// spacing_xl so it does not hide the original; same
    /// text/colour/style/size, expanded (a collapsed copy
    /// would look like nothing happened).
    fn duplicated(&self, id: String, offset: i32) -> Note {
        let mut n = self.clone();
        n.id = id;
        n.x += offset;
        n.y += offset;
        n.collapsed = false;
        n
    }
}

/// Paper alpha for a note: an explicit opacity level wins;
/// opacity 0 falls back to the legacy translucent bool (theme
/// translucency_alpha when set, otherwise fully opaque).
fn resolve_alpha(opacity: f64, translucent: bool, theme_alpha: f64) -> f64 {
    if opacity > 0.0 {
        opacity.clamp(0.0, 1.0)
    } else if translucent {
        theme_alpha
    } else {
        1.0
    }
}

impl Note {
    fn alpha(&self, theme_alpha: f64) -> f64 {
        resolve_alpha(self.opacity, self.translucent, theme_alpha)
    }
    /// Set an explicit opacity level, keeping the legacy
    /// `translucent` bool in sync for older readers. 0 clears
    /// the level back to following the legacy bool as-is.
    fn set_opacity(&mut self, value: f64) {
        self.opacity = value.clamp(0.0, 1.0);
        if self.opacity > 0.0 {
            self.translucent = self.opacity < 1.0;
        }
    }
    /// Whether `level` is this note's effective opacity, for
    /// menu checkmarks. A legacy translucent note (theme alpha,
    /// no explicit level) matches no level.
    fn opacity_is(&self, level: f64) -> bool {
        if self.opacity > 0.0 {
            (self.opacity - level).abs() < 0.01
        } else {
            !self.translucent && (level - 1.0).abs() < 0.01
        }
    }
    /// Toggle one text style ("bold"/"italic"/"underline");
    /// returns false for an unknown style name.
    fn toggle_style(&mut self, style: &str) -> bool {
        match style {
            "bold" => self.bold = !self.bold,
            "italic" => self.italic = !self.italic,
            "underline" => self.underline = !self.underline,
            _ => return false,
        }
        true
    }
    fn weight(&self) -> markhor_render::Weight {
        if self.bold {
            markhor_render::Weight::Bold
        } else {
            markhor_render::Weight::Normal
        }
    }
}

fn store_path() -> std::path::PathBuf {
    markhor_core::data_dir().join("stickies.json")
}

/// Parse one stored note. Missing fields (stores written
/// before a field existed) load with defaults.
fn note_from_json(n: &serde_json::Value) -> Note {
    let g = |k: &str| n.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    // Clamp in i64 before the cast (round-6): a stored
    // w=2^40 wrapped through `as i32`/`as u16` into a
    // nonsense window size.
    let gi = |k: &str, d: i64| n.get(k).and_then(|x| x.as_i64())
        .unwrap_or(d).clamp(-4096, 8192) as i32;
    let gb = |k: &str| n.get(k).and_then(|x| x.as_bool()).unwrap_or(false);
    let h = gi("h", 170);
    Note {
        id: g("id"),
        text: g("text"),
        colour: if g("colour").is_empty() {
            "yellow".into()
        } else {
            g("colour")
        },
        x: gi("x", 120),
        y: gi("y", 120),
        w: gi("w", 230).clamp(120, 1600),
        h: h.clamp(60, 1200),
        // 0 = theme font; anything else survivable.
        font_size: n.get("font_size").and_then(|x| x.as_f64())
            .filter(|v| v.is_finite())
            .map(|v| if v <= 0.0 { 0.0 } else { v.clamp(8.0, 48.0) })
            .unwrap_or(0.0),
        font_family: g("font_family"),
        bold: gb("bold"),
        italic: gb("italic"),
        underline: gb("underline"),
        opacity: n
            .get("opacity")
            .and_then(|x| x.as_f64())
            .filter(|v| v.is_finite())
            .unwrap_or(0.0)
            .clamp(0.0, 1.0),
        float: gb("float"),
        translucent: gb("translucent"),
        collapsed: gb("collapsed"),
        saved_h: gi("saved_h", h as i64).clamp(60, 1200),
    }
}

fn note_to_json(n: &Note) -> serde_json::Value {
    serde_json::json!({
        "id": n.id, "text": n.text, "colour": n.colour,
        "x": n.x, "y": n.y, "w": n.w, "h": n.h,
        "font_size": n.font_size, "font_family": n.font_family,
        "bold": n.bold, "italic": n.italic, "underline": n.underline,
        "opacity": n.opacity,
        "float": n.float, "translucent": n.translucent,
        "collapsed": n.collapsed, "saved_h": n.saved_h,
    })
}

fn load_notes() -> Vec<Note> {
    let v = markhor_appkit::load_json(&store_path());
    let mut out = Vec::new();
    if let Some(arr) = v.get("notes").and_then(|n| n.as_array()) {
        for n in arr {
            out.push(note_from_json(n));
        }
    }
    // Duplicate/empty ids (same-ms creation in old builds,
    // hand-edited store) made windows collide in the id map
    // and delete/duplicate hit the wrong note.
    let mut seen = std::collections::HashSet::new();
    for note in out.iter_mut() {
        if note.id.is_empty() || !seen.insert(note.id.clone()) {
            note.id = new_id();
            seen.insert(note.id.clone());
        }
    }
    out
}

fn save_notes(notes: &[Note]) {
    let arr: Vec<serde_json::Value> = notes.iter().map(note_to_json).collect();
    markhor_appkit::save_json(&store_path(), &serde_json::json!({ "notes": arr }));
}

fn new_id() -> String {
    // Millis alone collided for two notes created in the
    // same millisecond (duplicate/delete then hit both).
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    format!(
        "s{}-{}-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0),
        std::process::id(),
        SEQ.fetch_add(1, Ordering::Relaxed)
    )
}

/// A stored id is untrusted input for a filename:
/// "../../x" exported outside ~/Documents. Keep only
/// [A-Za-z0-9_-], everything else becomes '-'.
fn export_file_stem(id: &str) -> String {
    let s: String = id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '-' })
        .collect();
    if s.trim_matches('-').is_empty() { "note".into() } else { s }
}

/// Keep at least a grabbable band of the note on screen
/// (a note saved on a big monitor was unreachable —
/// fully off-screen — on a smaller one).
fn clamp_on_screen(x: i32, y: i32, w: i32, sw: i32, sh: i32) -> (i32, i32) {
    let keep = 64.min(w.max(1));
    (
        x.clamp(keep - w.max(1), (sw - keep).max(0)),
        y.clamp(0, (sh - BAND_H).max(0)),
    )
}

fn export_text(notes: &[Note], which: &str) -> String {
    if which == "all" {
        notes
            .iter()
            .map(|n| n.text.clone())
            .collect::<Vec<_>>()
            .join("\n\n---\n\n")
            + "\n"
    } else {
        notes
            .iter()
            .find(|n| n.id == which)
            .map(|n| n.text.clone() + "\n")
            .unwrap_or_default()
    }
}

struct StickyWin {
    win: Window,
    editor: Field,
    drag: Option<(i32, i32, i32, i32)>,
    resize: Option<(i32, i32, i32, i32)>,
    last_click: Option<std::time::Instant>,
    /// v0.0.45: one retained scene per note window (each
    /// sticky is its own override-redirect window, so there
    /// is no shared surface to band across notes).
    scene: markhor_render::scene::Scene,
}

struct StickyNotes {
    conn: markhor_appkit::Conn,
    screen: usize,
    root: Window,
    theme: LiveTheme,
    notes: Vec<Note>,
    wins: HashMap<String, StickyWin>,
    focused: Option<String>,
    store_mtime: Option<std::time::SystemTime>,
    menu: markhor_appkit::ContextMenu,
    clip: markhor_appkit::Clipboard,
    menu_note: Option<String>,
    /// Published menu-bar tree; item order/count never changes,
    /// only ✓ checkmarks in labels, so action indices stay
    /// aligned with what the panel was given.
    menubar: markhor_appkit::appmenu::Menus,
}

impl StickyNotes {
    fn persist(&mut self) {
        save_notes(&self.notes);
        self.store_mtime = std::fs::metadata(store_path())
            .and_then(|m| m.modified())
            .ok();
    }

    fn create_win(&mut self, note: &Note) {
        let mask = EventMask::BUTTON_PRESS
            | EventMask::BUTTON_RELEASE
            | EventMask::POINTER_MOTION
            | EventMask::KEY_PRESS
            | EventMask::EXPOSURE
            | EventMask::STRUCTURE_NOTIFY;
        let dh = note.display_h();
        let win = match markhor_x11::argb_visual(&self.conn, self.screen) {
            Some((visual, colormap)) => markhor_x11::create_argb_window(
                &self.conn,
                self.screen,
                self.root,
                note.x as i16,
                note.y as i16,
                note.w as u16,
                dh as u16,
                visual,
                colormap,
                mask,
                true,
            )
            .ok(),
            None => None,
        }
        .or_else(|| {
            markhor_x11::create_window(
                &self.conn,
                self.root,
                note.x as i16,
                note.y as i16,
                note.w as u16,
                dh as u16,
                mask,
                true,
            )
            .ok()
        });
        let Some(win) = win else { return };
        markhor_x11::set_str_property(
            &self.conn,
            win,
            AtomEnum::WM_NAME.into(),
            AtomEnum::STRING.into(),
            "Sticky Note",
        );
        let class = "markhor-stickies\0markhor-stickies\0";
        markhor_x11::set_str_property(
            &self.conn,
            win,
            AtomEnum::WM_CLASS.into(),
            AtomEnum::STRING.into(),
            class,
        );
        // WM_DELETE quits Stickies cleanly; notes are already
        // persisted on every edit and return on next launch.
        markhor_appkit::advertise_wm_delete(&self.conn, win);
        let _ = self.conn.map_window(win);
        markhor_appkit::appmenu::publish(&self.conn, win, &stickies_menus(Some(note)));
        self.wins.insert(
            note.id.clone(),
            StickyWin {
                win,
                editor: Field::new(&note.text),
                drag: None,
                resize: None,
                last_click: None,
                scene: markhor_render::scene::Scene::new(),
            },
        );
        self.apply_float(note);
    }

    fn apply_float(&self, note: &Note) {
        let Some(sw) = self.wins.get(&note.id) else {
            return;
        };
        // _NET_WM_STATE_ABOVE for any WM/tool that reads it, plus
        // an immediate raise; the 1 s tick re-raises floaters.
        if let Ok(cookie) = self.conn.intern_atom(false, b"_NET_WM_STATE") {
            if let Ok(reply) = cookie.reply() {
                let state_atom = reply.atom;
                if let Ok(cookie2) = self.conn.intern_atom(false, b"_NET_WM_STATE_ABOVE") {
                    if let Ok(reply2) = cookie2.reply() {
                        let values: &[u32] = if note.float { &[reply2.atom] } else { &[] };
                        let _ = self.conn.change_property32(
                            PropMode::REPLACE,
                            sw.win,
                            state_atom,
                            AtomEnum::ATOM,
                            values,
                        );
                    }
                }
            }
        }
        if note.float {
            let _ = self.conn.configure_window(
                sw.win,
                &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
            );
        }
        let _ = self.conn.flush();
    }

    /// v0.0.45: retained-scene draw, one scene per note
    /// window. Nodes: transparent backdrop / header band /
    /// note body (absent while collapsed, when the window is
    /// exactly the band). Typing, cursor and selection repaint
    /// the body only; float/collapse-title repaint the band
    /// only; colour/opacity repaint band + body; an unchanged
    /// frame (e.g. re-clicking the already-focused note)
    /// paints/presents 0. Persistence is untouched.
    ///
    /// No ctl_fp/hits capture (the v0.0.44 pattern's other
    /// half): this app has no Hits list, HoverTracker, hover/
    /// pressed rendering or focus ring — hit testing is
    /// coordinate arithmetic in the ButtonPress handler — so
    /// there is nothing to fingerprint or capture. The only
    /// focus-dependent pixels are the caret, hashed via
    /// `focused` in the body version; the caret is drawn
    /// steady (no blink phase in draw_wrapped), so no
    /// caret_visible term belongs in the version.
    fn draw_note(&mut self, id: &str) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let Some(note) = self.notes.iter().find(|n| n.id == id).cloned() else {
            return;
        };
        let Some(sw) = self.wins.get(id) else { return };
        let win = sw.win;
        let editor = sw.editor.clone();
        let focused = self.focused.as_deref() == Some(id);
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let gen = self.theme.generation;
        let (w, h) = (note.w, note.display_h());
        // Alpha applies to the paper/band only; text and glyphs
        // stay opaque so the note remains readable (the legacy
        // translucent behaviour).
        let alpha = note.alpha(m.effective_translucency_alpha());
        // 2026-12-20 audit S13-246: compositor-off (XRDP,
        // the owner's test path) a depth-32 alpha window has
        // nothing to blend with, so a translucent note was
        // muddy opaque olive. Like the shell's backdrop
        // slices, paint the real wallpaper region under the
        // note first and the paper alpha over it -- the
        // wallpaper shows through for real. (A note dragged
        // over another WINDOW still shows wallpaper, not
        // that window: true blending needs the compositor,
        // and comp-on keeps the real thing untouched.)
        let backdrop: Option<(Option<std::path::PathBuf>, i32, i32)> =
            if alpha < 0.999 && markhor_x11::comp_off(&self.conn, self.root) {
                let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
                Some((markhor_theme::desktop_wallpaper_path(&t), sw as i32, sh as i32))
            } else {
                None
            };
        let backdrop_sig = backdrop.as_ref().map(|(p, sw, sh)| format!(
            "{}|{}x{}|{},{}", p.as_deref().map(|p| p.to_string_lossy().to_string())
                .unwrap_or_default(), sw, sh, note.x, note.y)).unwrap_or_default();
        let fallback = t.colors.c(&t.colors.wallpaper_fallback);
        let base = |nid: u64, b: Bounds, extra: &dyn Fn(&mut VersionBuilder)| -> NodeSpec {
            let mut v = VersionBuilder::new();
            v.u64(gen).str(&t.mode).u64(nid);
            extra(&mut v);
            NodeSpec::new(nid, b, v.finish())
        };
        let mut specs: Vec<NodeSpec> = Vec::new();
        specs.push(base(1, Bounds::new(0, 0, w, h), &|_| {}));
        {
            let b = Bounds::new(0, 0, w, BAND_H.min(h));
            // The band shows the first line only while
            // collapsed; typing in an expanded note must not
            // repaint it.
            let title = if note.collapsed {
                note.text.lines().next().unwrap_or("").trim().to_string()
            } else {
                String::new()
            };
            let band_state = (note.colour.clone(), alpha, note.float, note.collapsed, title,
                backdrop_sig.clone());
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.str(&band_state.0).f64(band_state.1).bool(band_state.2)
                    .bool(band_state.3).str(&band_state.4).str(&band_state.5);
            }));
        }
        if h > BAND_H {
            let b = Bounds::new(0, BAND_H, w, h - BAND_H);
            let body_state = (
                note.colour.clone(),
                alpha,
                editor.text.clone(),
                editor.cursor,
                format!("{:?}", editor.sel()),
                focused,
                note.font_size,
                note.font_family.clone(),
                note.bold,
                note.italic,
                note.underline,
                backdrop_sig.clone(),
            );
            specs.push(base(3, b, &move |v: &mut VersionBuilder| {
                v.str(&body_state.0).f64(body_state.1).str(&body_state.2)
                    .u64(body_state.3 as u64).str(&body_state.4).bool(body_state.5)
                    .f64(body_state.6).str(&body_state.7).bool(body_state.8)
                    .bool(body_state.9).bool(body_state.10).str(&body_state.11);
            }));
        }
        let bounds: std::collections::HashMap<u64, Bounds> =
            specs.iter().map(|s| (s.id, s.bounds)).collect();
        let mut scene = std::mem::take(&mut self.wins.get_mut(id).unwrap().scene);
        // Present via changed-block diff (v0.0.38 pattern):
        // adjacent node damage would otherwise merge into
        // one bounding present.
        scene.frame_present_changed_begin();
        let mut stats = scene.frame_to_surface(w, h, &specs, &mut |nid, ctx, _nw, _nh| {
            Self::paint_node(nid, ctx, bounds[&nid], &note, &editor, focused, &m, &backdrop, fallback);
        });
        scene.frame_present_changed_finish(&self.conn, win, w, h, m.repaint_block_px, &mut stats);
        if let Some(sw) = self.wins.get_mut(id) {
            sw.scene = scene;
        }
    }

    /// Paint one scene node: run the original full-body
    /// painter clipped to the node's bounds (the v0.0.40
    /// Settings band pattern). The backdrop node paints
    /// nothing — a fresh raster is transparent, and filling
    /// it (as opaque apps do) would kill the note's paper
    /// alpha/translucency on this ARGB window; the band and
    /// body nodes paint the paper themselves, in disjoint
    /// bands, so alpha never double-applies. Named delta:
    /// text grayscale AA on transparent retained rasters.
    fn paint_node(
        nid: u64,
        ctx: &cairo::Context,
        b: markhor_render::scene::Bounds,
        note: &Note,
        editor: &Field,
        focused: bool,
        m: &markhor_theme::Metrics,
        backdrop: &Option<(Option<std::path::PathBuf>, i32, i32)>,
        fallback: markhor_theme::Rgba,
    ) {
        if nid == 1 {
            return;
        }
        let mut fo = cairo::FontOptions::new().unwrap();
        fo.set_antialias(cairo::Antialias::Gray);
        ctx.set_font_options(&fo);
        ctx.save().unwrap();
        ctx.rectangle(0.0, 0.0, b.w as f64, b.h as f64);
        ctx.clip();
        ctx.translate(-b.x as f64, -b.y as f64);
        Self::draw_body(ctx.clone(), note, editor, focused, m, backdrop, fallback);
        ctx.restore().unwrap();
    }

    fn draw_body(
        ctx: cairo::Context,
        note: &Note,
        editor: &Field,
        focused: bool,
        m: &markhor_theme::Metrics,
        backdrop: &Option<(Option<std::path::PathBuf>, i32, i32)>,
        fallback: markhor_theme::Rgba,
    ) {
        let (body, band) = colour_of(&note.colour);
        let (w, h) = (note.w, note.display_h());
        let alpha = note.alpha(m.effective_translucency_alpha());
        {
            // Start transparent so translucency blends for real.
            ctx.set_operator(cairo::Operator::Clear);
            ctx.paint().unwrap();
            ctx.set_operator(cairo::Operator::Over);
            if let Some((path, sw, sh)) = backdrop {
                // S13-246 comp-off backdrop slice (see
                // draw_note); solid/gradient wallpapers get
                // the fallback colour, never black.
                markhor_render::set(&ctx, fallback);
                ctx.rectangle(0.0, 0.0, w as f64, h as f64);
                let _ = ctx.fill();
                if let Some(p) = path {
                    markhor_render::paint_wallpaper_region(
                        &ctx, p, *sw, *sh, note.x, note.y, w, h);
                }
            }
            markhor_render::set(&ctx, markhor_theme::Rgba::rgb(body).with_alpha(alpha));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            markhor_render::set(&ctx, markhor_theme::Rgba::rgb(band).with_alpha(alpha));
            ctx.rectangle(0.0, 0.0, w as f64, BAND_H as f64);
            let _ = ctx.fill();
            // Band glyphs: close ×, float pin dot, collapse chevron.
            markhor_render::draw_text(
                &ctx,
                (w - 18) as f64,
                3.0,
                &m.font_family,
                12.0,
                markhor_render::Weight::Bold,
                markhor_theme::Rgba::rgb("#5c5142"),
                "×",
            );
            if note.float {
                ctx.new_path();
                ctx.arc(12.0, 10.0, 4.0, 0.0, std::f64::consts::TAU);
                markhor_render::set(&ctx, markhor_theme::Rgba::rgb("#5c5142"));
                let _ = ctx.fill();
                ctx.rectangle(11.2, 13.0, 1.6, 5.0);
                let _ = ctx.fill();
            }
            let title = note.text.lines().next().unwrap_or("").trim();
            if note.collapsed && !title.is_empty() {
                markhor_render::draw_text_box_vcenter(
                    &ctx,
                    24.0,
                    0.0,
                    (w - 48) as f64,
                    BAND_H as f64,
                    &m.font_family,
                    m.small_font_size,
                    markhor_render::Weight::Semibold,
                    markhor_theme::Rgba::rgb("#5c5142"),
                    title,
                    false,
                );
            }
            if !note.collapsed {
                let family = if note.font_family.is_empty() {
                    m.font_family.clone()
                } else {
                    note.font_family.clone()
                };
                let size = if note.font_size > 0.0 {
                    note.font_size
                } else {
                    m.font_size
                };
                ctx.save().unwrap();
                ctx.rectangle(
                    6.0,
                    (BAND_H + 4) as f64,
                    (w - 12) as f64,
                    (h - BAND_H - 8) as f64,
                );
                ctx.clip();
                if editor.text.is_empty() {
                    draw_styled_text(
                        &ctx,
                        10.0,
                        (BAND_H + 8) as f64,
                        &family,
                        size,
                        note,
                        markhor_theme::Rgba::rgb("#8a7f5c"),
                        "Type a note…",
                    );
                } else {
                    draw_wrapped(
                        &ctx,
                        editor,
                        focused,
                        10.0,
                        (BAND_H + 8) as f64,
                        (w - 20) as f64,
                        &family,
                        size,
                        note,
                    );
                }
                // Resize grip.
                markhor_render::set(&ctx, markhor_theme::Rgba::rgb("#5c5142").with_alpha(0.5));
                for i in 0..3 {
                    let off = (i * 4) as f64;
                    ctx.move_to(w as f64 - 4.0 - off, h as f64 - 4.0);
                    ctx.line_to(w as f64 - 4.0, h as f64 - 4.0 - off);
                    ctx.set_line_width(1.2);
                    let _ = ctx.stroke();
                }
                ctx.restore().unwrap();
            }
        }
    }

    fn sync_windows(&mut self) {
        let (sw, sh) = markhor_x11::screen_size(&self.conn, self.screen);
        for note in self.notes.iter_mut() {
            let (x, y) = clamp_on_screen(note.x, note.y, note.w, sw as i32, sh as i32);
            note.x = x;
            note.y = y;
        }
        let ids: Vec<String> = self.notes.iter().map(|n| n.id.clone()).collect();
        for note in self.notes.clone() {
            if !self.wins.contains_key(&note.id) {
                self.create_win(&note);
                self.draw_note(&note.id);
            } else {
                // Apply geometry/state from the store (external
                // edits, collapse toggles).
                let win = self.wins[&note.id].win;
                let _ = self.conn.configure_window(
                    win,
                    &ConfigureWindowAux::new()
                        .x(note.x)
                        .y(note.y)
                        .width(note.w as u32)
                        .height(note.display_h() as u32),
                );
                self.apply_float(&note);
                self.draw_note(&note.id);
            }
        }
        let stale: Vec<String> = self
            .wins
            .keys()
            .filter(|id| !ids.contains(id))
            .cloned()
            .collect();
        for id in stale {
            if let Some(sw) = self.wins.remove(&id) {
                let _ = self.conn.destroy_window(sw.win);
            }
            if self.focused.as_deref() == Some(id.as_str()) {
                self.focused = None;
            }
        }
        let _ = self.conn.flush();
    }

    fn note_id_for_window(&self, win: Window) -> Option<String> {
        self.wins
            .iter()
            .find(|(_, sw)| sw.win == win)
            .map(|(id, _)| id.clone())
    }

    /// v0.0.49: move keyboard focus to `id`, repainting the
    /// previously focused note as well as the new one. The
    /// caret is focus-dependent pixels hashed via `focused`,
    /// but every focus-change path used to repaint only the
    /// newly focused note, leaving a stale caret in the
    /// previously focused one.
    fn set_focus(&mut self, id: &str) {
        let prev = self.focused.clone();
        self.focused = Some(id.to_string());
        if let Some(prev) = prev {
            if prev != id {
                self.draw_note(&prev);
            }
        }
        self.draw_note(id);
    }

    fn add_note(&mut self) {
        let n = self.notes.len() as i32;
        let note = Note::new(new_id(), 140 + (n % 6) * 36, 140 + (n % 6) * 36);
        let id = note.id.clone();
        self.notes.push(note);
        self.persist();
        self.sync_windows();
        self.set_focus(&id);
        println!("STICKIES_NEW total={}", self.notes.len());
    }

    fn duplicate_note(&mut self, id: &str) {
        let Some(src) = self.notes.iter().find(|n| n.id == id).cloned() else {
            return;
        };
        let copy = src.duplicated(new_id(), self.theme.metrics.spacing_xl);
        let new_id = copy.id.clone();
        self.notes.push(copy);
        self.persist();
        self.sync_windows();
        self.set_focus(&new_id);
        println!("STICKIES_DUPLICATE id={} dest={}", id, new_id);
    }

    fn delete_note(&mut self, id: &str) {
        self.notes.retain(|n| n.id != id);
        self.persist();
        self.sync_windows();
        println!("STICKIES_DELETE id={}", id);
    }

    fn export_note(&mut self, id: &str, print: bool) {
        let dir = markhor_core::home_dir().join("Documents");
        let _ = std::fs::create_dir_all(&dir);
        let name = if print {
            format!("sticky-print-{}.txt", export_file_stem(id))
        } else {
            format!("sticky-{}.txt", export_file_stem(id))
        };
        let path = dir.join(name);
        match std::fs::write(&path, export_text(&self.notes, id)) {
            Ok(_) => println!("STICKIES_EXPORT id={} path={}", id, path.display()),
            Err(e) => println!("STICKIES_EXPORT_ERROR {}", e),
        }
    }
}

/// Draw one line of note body text in the note's style: bold
/// via the render weight, italic via a cairo shear (oblique,
/// same 0.18 as markhor-notes draw_styled_line, anchored at the
/// baseline so caret/selection measurement stays aligned),
/// underline as a rule under the measured line segment.
#[allow(clippy::too_many_arguments)]
fn draw_styled_text(
    ctx: &cairo::Context,
    x: f64,
    y: f64,
    family: &str,
    size: f64,
    note: &Note,
    colour: markhor_theme::Rgba,
    line: &str,
) {
    if line.is_empty() {
        return;
    }
    let weight = note.weight();
    if note.italic {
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
        markhor_render::draw_text(ctx, x, y, family, size, weight, colour, line);
        ctx.restore().unwrap();
    } else {
        markhor_render::draw_text(ctx, x, y, family, size, weight, colour, line);
    }
    if note.underline {
        let (wpx, _) = markhor_render::text_size(ctx, family, size, weight, line);
        let (_, _, _, _, baseline, _, _) = markhor_render::text_ink(ctx, family, size, weight, line);
        markhor_render::set(ctx, colour);
        ctx.rectangle(x, y + baseline + 1.5, wpx, 1.2);
        let _ = ctx.fill();
    }
}

/// Wrapped text with selection band + caret, byte-exact. All
/// measurement (wrap, selection, caret) uses the note's styled
/// weight so bold text wraps and tracks exactly as drawn.
#[allow(clippy::too_many_arguments)]
fn draw_wrapped(
    ctx: &cairo::Context,
    editor: &Field,
    focused: bool,
    x: f64,
    y: f64,
    max_w: f64,
    family: &str,
    size: f64,
    note: &Note,
) {
    let weight = note.weight();
    let text = &editor.text;
    let line_h = size + 6.0;
    // Build wrapped lines: (byte_start, line).
    let mut lines: Vec<(usize, String)> = Vec::new();
    let mut offset = 0usize;
    for logical in text.split('\n') {
        let start = offset;
        offset += logical.len() + 1;
        if logical.is_empty() {
            lines.push((start, String::new()));
            continue;
        }
        let mut cur = String::new();
        let mut cur_start = start;
        let mut pos = 0usize;
        for part in logical.split_inclusive(' ') {
            let cand = format!("{}{}", cur, part);
            let (wpx, _) = markhor_render::text_size(ctx, family, size, weight, &cand);
            if wpx > max_w && !cur.trim().is_empty() {
                lines.push((cur_start, cur.trim_end().to_string()));
                cur = part.trim_start().to_string();
                cur_start = start + pos + (part.len() - part.trim_start().len());
            } else {
                if cur.is_empty() {
                    cur_start = start + pos;
                }
                cur = cand;
            }
            pos += part.len();
        }
        lines.push((cur_start, cur.trim_end().to_string()));
    }
    let mut ly = y;
    for (start, line) in &lines {
        if let Some((slo, shi)) = editor.sel() {
            let lend = start + line.len();
            if shi > *start && slo < lend {
                let a = slo.max(*start);
                let b = shi.min(lend);
                let (bw, _) = markhor_render::text_size(ctx, family, size, weight, &text[*start..a]);
                let (sw, _) = markhor_render::text_size(ctx, family, size, weight, &text[a..b]);
                markhor_render::set(ctx, markhor_theme::Rgba::rgb("#0a84ff").with_alpha(0.35));
                ctx.rectangle(x + bw, ly + 1.0, sw.max(2.0), size + 4.0);
                let _ = ctx.fill();
            }
        }
        draw_styled_text(
            ctx,
            x,
            ly,
            family,
            size,
            note,
            markhor_theme::Rgba::rgb("#33302a"),
            line,
        );
        if focused && editor.cursor >= *start && editor.cursor <= start + line.len() {
            let (bw, _) =
                markhor_render::text_size(ctx, family, size, weight, &text[*start..editor.cursor]);
            markhor_render::set(ctx, markhor_theme::Rgba::rgb("#33302a"));
            ctx.rectangle(x + bw + 1.0, ly + 2.0, 1.6, size + 4.0);
            let _ = ctx.fill();
        }
        ly += line_h;
    }
}

/// Menu-bar tree. The appmenu protocol is flat label/action
/// pairs (no checked flag or submenus), so check state is a
/// " ✓" label suffix for the target note and the opacity
/// levels are flattened into the Format menu; the context
/// menu carries the real checked items + Opacity submenu.
/// Item order/count is constant regardless of check state.
fn stickies_menus(note: Option<&Note>) -> markhor_appkit::appmenu::Menus {
    let check = markhor_appkit::checked_label; // R257
    let mut format = vec![
        (
            check("Bold", note.map(|n| n.bold).unwrap_or(false)),
            "style:bold".into(),
        ),
        (
            check("Italic", note.map(|n| n.italic).unwrap_or(false)),
            "style:italic".into(),
        ),
        (
            check("Underline", note.map(|n| n.underline).unwrap_or(false)),
            "style:underline".into(),
        ),
        ("-".into(), "".into()),
    ];
    for level in OPACITY_LEVELS {
        format.push((
            check(
                &format!("Opacity {}%", (level * 100.0).round() as i32),
                note.map(|n| n.opacity_is(level)).unwrap_or(false),
            ),
            format!("opacity:{}", level),
        ));
    }
    vec![
        (
            "File".into(),
            vec![
                ("New Note".into(), "new".into()),
                ("Duplicate Note".into(), "duplicate".into()),
                ("-".into(), "".into()),
                ("Export Note".into(), "export".into()),
                ("Export All Notes".into(), "export-all".into()),
                ("Print to File…".into(), "print".into()),
                ("-".into(), "".into()),
                ("Close Note".into(), "close".into()),
            ],
        ),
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
            ],
        ),
        ("Format".into(), format),
        (
            "View".into(),
            vec![
                (
                    check("Float on Top", note.map(|n| n.float).unwrap_or(false)),
                    "float".into(),
                ),
                (
                    check(
                        "Translucent",
                        note.map(|n| n.translucent || (n.opacity > 0.0 && n.opacity < 1.0))
                            .unwrap_or(false),
                    ),
                    "translucent".into(),
                ),
                ("Collapse".into(), "collapse".into()),
                ("-".into(), "".into()),
                ("Bigger Text".into(), "font:bigger".into()),
                ("Smaller Text".into(), "font:smaller".into()),
                ("Font: Default".into(), "font-family:".into()),
                ("Font: Serif".into(), "font-family:serif".into()),
                ("Font: Monospace".into(), "font-family:monospace".into()),
            ],
        ),
        (
            "Help".into(),
            vec![("About Sticky Notes".into(), "about".into())],
        ),
    ]
}

impl StickyNotes {
    fn target_id(&self) -> Option<String> {
        self.menu_note
            .clone()
            .or_else(|| self.focused.clone())
            .or_else(|| self.notes.first().map(|n| n.id.clone()))
    }

    /// Republish the menu bar with checkmarks for the current
    /// target note (focus/style/opacity may have changed).
    fn refresh_menus(&mut self) {
        let target = self.target_id();
        let note = target
            .as_ref()
            .and_then(|id| self.notes.iter().find(|n| &n.id == id));
        self.menubar = stickies_menus(note);
        let wins: Vec<Window> = self.wins.values().map(|sw| sw.win).collect();
        for win in wins {
            markhor_appkit::appmenu::publish(&self.conn, win, &self.menubar);
        }
    }

    /// Menu-bar + context-menu actions on the target note.
    fn action(&mut self, action: &str) {
        match action {
            "new" => {
                self.add_note();
                return;
            }
            "about" => {
                markhor_core::apps::launch(&[
                    "markhor-settings".into(),
                    "--about-app".into(),
                    "markhor-stickies".into(),
                ]);
                return;
            }
            "export-all" => {
                let dir = markhor_core::home_dir().join("Documents");
                let _ = std::fs::create_dir_all(&dir);
                let path = dir.join("stickies.txt");
                if std::fs::write(&path, export_text(&self.notes, "all")).is_ok() {
                    println!("STICKIES_EXPORT_ALL path={}", path.display());
                }
                return;
            }
            _ => {}
        }
        let Some(id) = self.target_id() else { return };
        match action {
            "duplicate" => self.duplicate_note(&id),
            "close" | "delete" => self.delete_note(&id),
            "export" => self.export_note(&id, false),
            "print" => self.export_note(&id, true),
            "float" => {
                if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                    n.float = !n.float;
                    println!("STICKIES_FLOAT id={} float={}", id, n.float);
                }
                self.persist();
                if let Some(n) = self.notes.iter().find(|n| n.id == id).cloned() {
                    self.apply_float(&n);
                }
                self.draw_note(&id);
            }
            "translucent" => {
                if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                    // Toggle the *effective* translucency: an
                    // explicit opacity level is cleared so the
                    // legacy bool (theme alpha / opaque) decides.
                    let on = n.translucent || (n.opacity > 0.0 && n.opacity < 1.0);
                    n.opacity = 0.0;
                    n.translucent = !on;
                    println!(
                        "STICKIES_TRANSLUCENT id={} translucent={}",
                        id, n.translucent
                    );
                }
                self.persist();
                self.draw_note(&id);
            }
            "style:bold" | "style:italic" | "style:underline" => {
                let style = &action["style:".len()..];
                if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                    n.toggle_style(style);
                    println!(
                        "STICKIES_STYLE id={} bold={} italic={} underline={}",
                        id, n.bold, n.italic, n.underline
                    );
                }
                self.persist();
                self.draw_note(&id);
            }
            "collapse" => {
                if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                    if n.collapsed {
                        n.collapsed = false;
                        n.h = n.saved_h.max(60);
                    } else {
                        n.saved_h = n.h;
                        n.collapsed = true;
                    }
                    println!("STICKIES_COLLAPSE id={} collapsed={}", id, n.collapsed);
                }
                self.persist();
                self.sync_windows();
            }
            "font:bigger" | "font:smaller" => {
                let cur = self
                    .notes
                    .iter()
                    .find(|n| n.id == id)
                    .map(|n| {
                        if n.font_size > 0.0 {
                            n.font_size
                        } else {
                            self.theme.metrics.font_size
                        }
                    })
                    .unwrap_or(13.0);
                let pos = FONT_SIZES
                    .iter()
                    .position(|s| (*s - cur).abs() < 0.6)
                    .unwrap_or(1);
                let next = if action == "font:bigger" {
                    FONT_SIZES[(pos + 1).min(FONT_SIZES.len() - 1)]
                } else {
                    FONT_SIZES[pos.saturating_sub(1)]
                };
                if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                    n.font_size = next;
                }
                self.persist();
                self.draw_note(&id);
            }
            _ => {
                if let Some(value) = action.strip_prefix("opacity:") {
                    if let Ok(value) = value.parse::<f64>() {
                        if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                            n.set_opacity(value);
                            println!("STICKIES_OPACITY id={} opacity={}", id, n.opacity);
                        }
                        self.persist();
                        self.draw_note(&id);
                    }
                } else if let Some(colour) = action.strip_prefix("colour:") {
                    if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                        n.colour = colour.to_string();
                    }
                    self.persist();
                    self.draw_note(&id);
                    println!("STICKIES_COLOUR id={} colour={}", id, colour);
                } else if let Some(size) = action.strip_prefix("font-size:") {
                    if let Ok(size) = size.parse::<f64>() {
                        if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                            n.font_size = size;
                        }
                        self.persist();
                        self.draw_note(&id);
                    }
                } else if let Some(family) = action.strip_prefix("font-family:") {
                    if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                        n.font_family = family.to_string();
                    }
                    self.persist();
                    self.draw_note(&id);
                    println!("STICKIES_FONT id={} family={}", id, family);
                } else if action.starts_with("edit:") {
                    let prev = self.focused.clone();
                    self.focused = Some(id.clone());
                    if let Some(prev) = prev {
                        if prev != id {
                            self.draw_note(&prev);
                        }
                    }
                    let mut changed = false;
                    if let Some(sw) = self.wins.get_mut(&id) {
                        changed = sw.editor.edit_action(action, &self.clip, &self.conn);
                    }
                    if changed {
                        self.sync_text(&id);
                    }
                    self.draw_note(&id);
                }
            }
        }
    }

    fn sync_text(&mut self, id: &str) {
        if let Some(sw) = self.wins.get(id) {
            let text = sw.editor.text.clone();
            if let Some(n) = self.notes.iter_mut().find(|n| n.id == id) {
                n.text = text;
            }
        }
        self.persist();
    }

    fn open_note_menu(&mut self, id: &str, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        let Some(note) = self.notes.iter().find(|n| n.id == id).cloned() else {
            return;
        };
        self.menu_note = Some(id.to_string());
        self.set_focus(id);
        let colours: Vec<MenuItem> = COLOURS
            .iter()
            .map(|(name, _, _)| {
                MenuItem::checked(name, &format!("colour:{}", name), *name == note.colour)
            })
            .collect();
        let cur_size = if note.font_size > 0.0 {
            note.font_size
        } else {
            self.theme.metrics.font_size
        };
        let sizes: Vec<MenuItem> = FONT_SIZES
            .iter()
            .map(|s| {
                MenuItem::checked(
                    &format!("{} pt", *s as i32),
                    &format!("font-size:{}", s),
                    (*s - cur_size).abs() < 0.6,
                )
            })
            .collect();
        let families: Vec<MenuItem> = [
            ("", "Default"),
            ("serif", "Serif"),
            ("monospace", "Monospace"),
        ]
        .iter()
        .map(|(fam, label)| {
            MenuItem::checked(
                label,
                &format!("font-family:{}", fam),
                note.font_family == *fam,
            )
        })
        .collect();
        let opacities: Vec<MenuItem> = OPACITY_LEVELS
            .iter()
            .map(|level| {
                MenuItem::checked(
                    &format!("{}%", (level * 100.0).round() as i32),
                    &format!("opacity:{}", level),
                    note.opacity_is(*level),
                )
            })
            .collect();
        let has_sel = self
            .wins
            .get(id)
            .map(|sw| sw.editor.sel().is_some())
            .unwrap_or(false);
        self.menu.open(
            &self.conn,
            x,
            y,
            vec![
                MenuItem::new("New Note", "new"),
                MenuItem::new("Duplicate Note", "duplicate"),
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
                MenuItem::new("Paste", "edit:paste"),
                MenuItem::new("Select All", "edit:select-all"),
                MenuItem::separator(),
                MenuItem::submenu("Colour", colours),
                MenuItem::submenu("Font Size", sizes),
                MenuItem::submenu("Font", families),
                MenuItem::separator(),
                MenuItem::checked("Bold", "style:bold", note.bold),
                MenuItem::checked("Italic", "style:italic", note.italic),
                MenuItem::checked("Underline", "style:underline", note.underline),
                MenuItem::submenu("Opacity", opacities),
                MenuItem::separator(),
                MenuItem::checked("Float on Top", "float", note.float),
                MenuItem::checked(
                    "Translucent",
                    "translucent",
                    note.translucent || (note.opacity > 0.0 && note.opacity < 1.0),
                ),
                MenuItem::new(
                    if note.collapsed { "Expand" } else { "Collapse" },
                    "collapse",
                ),
                MenuItem::separator(),
                MenuItem::new("Export Note", "export"),
                MenuItem::new("Print to File…", "print"),
                MenuItem::separator(),
                MenuItem::new("Delete Note", "delete"),
            ],
        );
        println!("STICKIES_MENU id={}", id);
    }
}

/// What a launch should do about notes, decided purely so
/// the bare-launch rule is testable: --new always adds;
/// bare adds only when the store is empty (otherwise it
/// opens what exists); a running daemon owns the windows,
/// so a second launch only touches the store.
#[derive(Debug, PartialEq, Eq)]
enum LaunchAction {
    /// Add a note to the store; the running daemon opens it.
    AddViaDaemon,
    /// Notes already open in the daemon; re-present them.
    OpenViaDaemon,
    /// Become the daemon, creating a first note.
    StartWithNewNote,
    /// Become the daemon, opening the stored notes.
    StartWithStoredNotes,
}

fn launch_action(want_new: bool, notes: usize, daemon_alive: bool) -> LaunchAction {
    match (daemon_alive, want_new || notes == 0) {
        (true, true) => LaunchAction::AddViaDaemon,
        (true, false) => LaunchAction::OpenViaDaemon,
        (false, true) if notes == 0 => LaunchAction::StartWithNewNote,
        (false, _) => LaunchAction::StartWithStoredNotes,
    }
}

/// Is another stickies daemon already running (lock file
/// pid alive and not us)?
fn daemon_alive() -> bool {
    let lock = markhor_core::runtime_dir().join("stickies.lock");
    let Ok(pid_text) = std::fs::read_to_string(&lock) else { return false };
    let Ok(pid) = pid_text.trim().parse::<i32>() else { return false };
    pid > 0 && pid != std::process::id() as i32
        && std::process::Command::new("kill")
            .args(["-0", &pid.to_string()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
}

/// Append one fresh note to the store; returns the total.
fn add_note_to_store() -> usize {
    let mut notes = load_notes();
    let n = notes.len() as i32;
    notes.push(Note::new(new_id(), 140 + (n % 6) * 36, 140 + (n % 6) * 36));
    save_notes(&notes);
    notes.len()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--list") {
        let notes = load_notes();
        for n in &notes {
            println!(
                "{} | colour={} float={} translucent={} collapsed={} font_size={} font_family={} bold={} italic={} underline={} opacity={} | {}",
                n.id, n.colour, n.float, n.translucent, n.collapsed, n.font_size, n.font_family,
                n.bold, n.italic, n.underline, n.opacity,
                n.text.lines().next().unwrap_or("")
            );
        }
        println!("STICKIES_LIST_OK notes={}", notes.len());
        return;
    }
    if args.len() == 4 && args[1] == "--export" {
        let notes = load_notes();
        match std::fs::write(&args[3], export_text(&notes, &args[2])) {
            Ok(_) => println!("STICKIES_EXPORT_OK which={} path={}", args[2], args[3]),
            Err(e) => println!("STICKIES_EXPORT_ERROR {}", e),
        }
        return;
    }
    // Bare launch == --new when there is nothing to open
    // (2027-01-02 sweep: bare launch printed
    // STICKIES_IDLE_EXIT and showed no note at all). With
    // notes stored, bare launch opens them; it never adds
    // a duplicate note and never starts a second daemon.
    let want_new = args.iter().any(|a| a == "--new");
    let stored = load_notes();
    match launch_action(want_new, stored.len(), daemon_alive()) {
        LaunchAction::AddViaDaemon => {
            let total = add_note_to_store();
            println!("STICKY_ADDED total={}", total);
            println!("STICKIES_OPEN total={}", total);
            return;
        }
        LaunchAction::OpenViaDaemon => {
            // Poke the store mtime: the daemon's poll picks
            // it up and re-presents every note window.
            save_notes(&stored);
            println!("STICKIES_OPEN total={}", stored.len());
            return;
        }
        LaunchAction::StartWithNewNote | LaunchAction::StartWithStoredNotes => {}
    }
    let (conn, screen) = markhor_x11::connect().expect("connect to X server");
    let root = markhor_x11::root(&conn, screen);
    let lock = markhor_core::runtime_dir().join("stickies.lock");
    let _ = std::fs::write(&lock, std::process::id().to_string());
    let theme = LiveTheme::new();
    let menu = markhor_appkit::context_menu(&conn, screen);
    let clip = markhor_appkit::Clipboard::new(&conn, screen, root).expect("clipboard helper");
    let mut notes = load_notes();
    // Bare (or --new) launch with an empty store: create
    // the first note here, in the daemon, and open it —
    // never exit idle with nothing on screen.
    let mut created_id: Option<String> = None;
    if notes.is_empty() {
        let note = Note::new(new_id(), 140, 140);
        created_id = Some(note.id.clone());
        notes.push(note);
        save_notes(&notes);
        println!("STICKY_ADDED total={}", notes.len());
    } else if want_new {
        let n = notes.len() as i32;
        let note = Note::new(new_id(), 140 + (n % 6) * 36, 140 + (n % 6) * 36);
        created_id = Some(note.id.clone());
        notes.push(note);
        save_notes(&notes);
        println!("STICKY_ADDED total={}", notes.len());
    }
    let count = notes.len();
    let mut app = StickyNotes {
        conn,
        screen,
        root,
        theme,
        menubar: stickies_menus(notes.first()),
        notes,
        wins: HashMap::new(),
        focused: None,
        store_mtime: std::fs::metadata(store_path())
            .and_then(|m| m.modified())
            .ok(),
        menu,
        clip,
        menu_note: None,
    };
    app.sync_windows();
    if let Some(id) = &created_id {
        app.set_focus(id);
    }
    println!("STICKIES_READY notes={}", count);
    markhor_core::log("markhor-stickies", "STICKIES_READY");
    let mut last_poll = std::time::Instant::now();
    loop {
        if app.theme.poll() {
            let ids: Vec<String> = app.wins.keys().cloned().collect();
            for id in ids {
                app.draw_note(&id);
            }
        }
        if last_poll.elapsed().as_millis() > 1000 {
            last_poll = std::time::Instant::now();
            // Keep floaters above everything else.
            for note in app.notes.clone() {
                if note.float {
                    app.apply_float(&note);
                }
            }
            let mtime = std::fs::metadata(store_path())
                .and_then(|m| m.modified())
                .ok();
            if mtime != app.store_mtime {
                app.store_mtime = mtime;
                let fresh = load_notes();
                // Keep local text of the focused note.
                let focused_text = app.focused.as_ref().and_then(|id| {
                    app.wins
                        .get(id)
                        .map(|sw| (id.clone(), sw.editor.text.clone()))
                });
                app.notes = fresh;
                if let Some((id, text)) = focused_text {
                    if let Some(n) = app.notes.iter_mut().find(|n| n.id == id) {
                        n.text = text;
                    }
                }
                // Refresh editors of unfocused notes from disk.
                for note in app.notes.clone() {
                    if app.focused.as_deref() != Some(note.id.as_str()) {
                        if let Some(sw) = app.wins.get_mut(&note.id) {
                            if sw.editor.text != note.text {
                                sw.editor.set(&note.text);
                            }
                        }
                    }
                }
                app.sync_windows();
                app.refresh_menus();
            }
        }
        let Some(event) = markhor_appkit::poll_event(&app.conn) else {
            continue;
        };
        app.clip.handle_event(&app.conn, &event);
        if app.menu.is_open() {
            match app.menu.handle_event(&app.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    app.action(&a);
                    app.refresh_menus();
                    let _ = app.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Closed | markhor_appkit::menu::Outcome::Consumed => {
                    let _ = app.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Ignored => {}
            }
        }
        if let Some(action) = markhor_appkit::appmenu::action_for(&app.conn, &app.menubar, &event) {
            app.action(&action);
            app.refresh_menus();
            let _ = app.conn.flush();
            continue;
        }
        match event {
            Event::Expose(e) => {
                if let Some(id) = app.note_id_for_window(e.window) {
                    if let Some(sw) = app.wins.get_mut(&id) {
                        sw.scene.note_expose(e.x as i32, e.y as i32, e.width as i32, e.height as i32);
                    }
                    app.draw_note(&id);
                }
            }
            Event::ConfigureNotify(e) => {
                if let Some(id) = app.note_id_for_window(e.window) {
                    let mut resized = false;
                    if let Some(n) = app.notes.iter_mut().find(|n| n.id == id) {
                        n.x = e.x as i32;
                        n.y = e.y as i32;
                        resized = n.w != e.width as i32
                            || (!n.collapsed && n.h != e.height as i32);
                        n.w = e.width as i32;
                        if !n.collapsed {
                            n.h = e.height as i32;
                        }
                    }
                    if resized {
                        app.draw_note(&id);
                    }
                }
            }
            Event::ButtonPress(e) => {
                let Some(id) = app.note_id_for_window(e.event) else {
                    continue;
                };
                if e.detail == 3 {
                    app.open_note_menu(&id, e.root_x as i32, e.root_y as i32);
                    let _ = app.conn.flush();
                    continue;
                }
                if e.detail != 1 {
                    continue;
                }
                let (mx, my) = (e.event_x as i32, e.event_y as i32);
                let note = app.notes.iter().find(|n| n.id == id).cloned();
                let Some(note) = note else { continue };
                // v0.0.49: repaint the previously focused
                // note too (stale caret), via set_focus; the
                // body-click path below redraws this note
                // again after cursor placement.
                app.set_focus(&id);
                app.menu_note = Some(id.clone());
                app.refresh_menus();
                let win = app.wins[&id].win;
                let _ = app
                    .conn
                    .set_input_focus(InputFocus::POINTER_ROOT, win, Time::CURRENT_TIME);
                let _ = app
                    .conn
                    .configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE));
                if my <= BAND_H && mx >= note.w - 24 {
                    app.delete_note(&id);
                    continue;
                }
                if my <= BAND_H {
                    let now = std::time::Instant::now();
                    let dbl = app.wins[&id]
                        .last_click
                        .map(|t| now.duration_since(t).as_millis() < 350)
                        .unwrap_or(false);
                    if let Some(sw) = app.wins.get_mut(&id) {
                        sw.last_click = Some(now);
                        sw.drag = Some((e.root_x as i32, e.root_y as i32, note.x, note.y));
                    }
                    if dbl {
                        if let Some(sw) = app.wins.get_mut(&id) {
                            sw.drag = None;
                        }
                        app.action("collapse");
                    }
                    continue;
                }
                // Resize grip.
                if !note.collapsed && mx >= note.w - 18 && my >= note.h - 18 {
                    if let Some(sw) = app.wins.get_mut(&id) {
                        sw.resize = Some((e.root_x as i32, e.root_y as i32, note.w, note.h));
                    }
                    continue;
                }
                app.draw_note(&id);
            }
            Event::MotionNotify(e) => {
                let Some(id) = app.note_id_for_window(e.event) else {
                    continue;
                };
                let drag = app.wins.get(&id).and_then(|sw| sw.drag);
                let resize = app.wins.get(&id).and_then(|sw| sw.resize);
                if let Some((sx, sy, nx0, ny0)) = drag {
                    let nx = nx0 + (e.root_x as i32 - sx);
                    let ny = ny0 + (e.root_y as i32 - sy);
                    let win = app.wins[&id].win;
                    let _ = app
                        .conn
                        .configure_window(win, &ConfigureWindowAux::new().x(nx).y(ny));
                    let translucent = app.notes.iter_mut().find(|n| n.id == id)
                        .map(|n| {
                            n.x = nx;
                            n.y = ny;
                            n.translucent || (n.opacity > 0.0 && n.opacity < 1.0)
                        }).unwrap_or(false);
                    if translucent {
                        // The comp-off wallpaper slice is
                        // position-true, so it moves too.
                        app.draw_note(&id);
                    }
                    let _ = app.conn.flush();
                } else if let Some((sx, sy, w0, h0)) = resize {
                    let nw = (w0 + (e.root_x as i32 - sx)).max(140);
                    let nh = (h0 + (e.root_y as i32 - sy)).max(70);
                    let win = app.wins[&id].win;
                    let _ = app.conn.configure_window(
                        win,
                        &ConfigureWindowAux::new().width(nw as u32).height(nh as u32),
                    );
                    if let Some(n) = app.notes.iter_mut().find(|n| n.id == id) {
                        n.w = nw;
                        n.h = nh;
                        n.saved_h = nh;
                    }
                    app.draw_note(&id);
                    let _ = app.conn.flush();
                }
            }
            Event::ButtonRelease(e) => {
                let Some(id) = app.note_id_for_window(e.event) else {
                    continue;
                };
                if e.detail == 1 {
                    let was = app
                        .wins
                        .get_mut(&id)
                        .map(|sw| {
                            let d = sw.drag.take().is_some();
                            let r = sw.resize.take().is_some();
                            d || r
                        })
                        .unwrap_or(false);
                    if was {
                        app.persist();
                    }
                }
            }
            Event::KeyPress(e) => {
                let Some(id) = app
                    .note_id_for_window(e.event)
                    .or_else(|| app.focused.clone())
                else {
                    continue;
                };
                if app.focused.as_deref() != Some(id.as_str()) {
                    continue;
                }
                app.menu_note = Some(id.clone());
                let state = u16::from(e.state);
                let Some(key) = markhor_appkit::decode_key(e.detail, state) else {
                    continue;
                };
                if let Some(letter) = shortcut_letter(state, &key) {
                    match (letter, common::shift_held(state)) {
                        ('b', _) => app.action("style:bold"),
                        ('i', _) => app.action("style:italic"),
                        ('u', _) => app.action("style:underline"),
                        ('n', _) => app.action("new"),
                        ('w', _) => app.action("close"),
                        ('e', _) => app.action("export"),
                        ('m', _) => app.action("collapse"),
                        ('f', true) => app.action("float"),
                        ('x', _) => app.action("edit:cut"),
                        ('c', _) => app.action("edit:copy"),
                        ('v', _) => app.action("edit:paste"),
                        ('a', _) => app.action("edit:select-all"),
                        ('z', false) => app.action("edit:undo"),
                        ('z', true) => app.action("edit:redo"),
                        _ => {}
                    }
                    app.refresh_menus();
                    let _ = app.conn.flush();
                    continue;
                }
                if state & (4 | 64) != 0 {
                    match key {
                        markhor_appkit::Key::Char('=') | markhor_appkit::Key::Char('+') => {
                            app.action("font:bigger")
                        }
                        markhor_appkit::Key::Char('-') => app.action("font:smaller"),
                        _ => {}
                    }
                    let _ = app.conn.flush();
                    continue;
                }
                let mut changed = false;
                if let Some(sw) = app.wins.get_mut(&id) {
                    changed = sw.editor.key(&key, common::shift_held(state));
                }
                if changed {
                    app.sync_text(&id);
                }
                app.draw_note(&id);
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
    fn bare_launch_creates_or_opens_never_idle_exits() {
        // Bare + empty store, no daemon: create + open.
        assert_eq!(launch_action(false, 0, false), LaunchAction::StartWithNewNote);
        // Bare + stored notes: open them, add nothing.
        assert_eq!(launch_action(false, 3, false), LaunchAction::StartWithStoredNotes);
        // Bare + empty store, daemon running: daemon opens a new one.
        assert_eq!(launch_action(false, 0, true), LaunchAction::AddViaDaemon);
        // Bare + notes, daemon running: re-present, no duplicate daemon/note.
        assert_eq!(launch_action(false, 3, true), LaunchAction::OpenViaDaemon);
        // --new always adds exactly one.
        assert_eq!(launch_action(true, 0, false), LaunchAction::StartWithNewNote);
        assert_eq!(launch_action(true, 3, false), LaunchAction::StartWithStoredNotes);
        assert_eq!(launch_action(true, 3, true), LaunchAction::AddViaDaemon);
    }

    #[test]
    fn export_stem_sanitised_and_clamp_on_screen() {
        assert_eq!(export_file_stem("../../etc/passwd"), "------etc-passwd");
        assert_eq!(export_file_stem("s123-4"), "s123-4");
        assert_eq!(export_file_stem(".."), "note");
        assert_ne!(new_id(), new_id());
        // Fully off right/bottom on 1280x800 -> band visible.
        assert_eq!(clamp_on_screen(5000, 5000, 230, 1280, 800), (1216, 772));
        assert_eq!(clamp_on_screen(-5000, -10, 230, 1280, 800), (-166, 0));
        assert_eq!(clamp_on_screen(100, 100, 230, 1280, 800), (100, 100));
    }

    #[test]
    fn export_all_joins_notes() {
        let mut a = Note::new("a".into(), 0, 0);
        a.text = "one".into();
        let mut b = Note::new("b".into(), 0, 0);
        b.text = "two".into();
        let out = export_text(&[a, b], "all");
        assert!(out.contains("one"));
        assert!(out.contains("two"));
    }

    #[test]
    fn style_and_opacity_round_trip_through_store_json() {
        let mut n = Note::new("a".into(), 10, 20);
        n.text = "styled".into();
        n.bold = true;
        n.italic = true;
        n.underline = false;
        n.set_opacity(0.7);
        let v = note_to_json(&n);
        assert_eq!(v["bold"], true);
        assert_eq!(v["italic"], true);
        assert_eq!(v["underline"], false);
        assert_eq!(v["opacity"], 0.7);
        // Legacy bool kept in sync for older readers.
        assert_eq!(v["translucent"], true);
        let back = note_from_json(&v);
        assert!(back.bold && back.italic && !back.underline);
        assert_eq!(back.opacity, 0.7);
        assert!(back.translucent);
        assert_eq!(back.text, "styled");
    }

    #[test]
    fn legacy_store_without_style_fields_loads_defaults() {
        let v = serde_json::json!({
            "id": "old", "text": "hi", "colour": "pink",
            "x": 1, "y": 2, "w": 230, "h": 170,
            "font_size": 0.0, "font_family": "",
            "float": true, "translucent": true,
            "collapsed": false, "saved_h": 170,
        });
        let n = note_from_json(&v);
        assert!(!n.bold && !n.italic && !n.underline);
        assert_eq!(n.opacity, 0.0);
        assert!(n.translucent && n.float);
        // Legacy translucent still resolves via the theme alpha.
        assert_eq!(n.alpha(0.72), 0.72);
    }

    #[test]
    fn opacity_alpha_resolution() {
        // Explicit level wins over the legacy bool either way.
        assert_eq!(resolve_alpha(0.55, false, 0.72), 0.55);
        assert_eq!(resolve_alpha(1.0, true, 0.72), 1.0);
        // 0 = follow legacy: theme alpha when translucent.
        assert_eq!(resolve_alpha(0.0, true, 0.72), 0.72);
        assert_eq!(resolve_alpha(0.0, false, 0.72), 1.0);
        // Out-of-range stored values clamp.
        assert_eq!(resolve_alpha(1.5, false, 0.72), 1.0);
    }

    #[test]
    fn set_opacity_syncs_translucent_and_checks() {
        let mut n = Note::new("a".into(), 0, 0);
        assert!(n.opacity_is(1.0));
        assert!(!n.opacity_is(0.85));
        n.set_opacity(0.85);
        assert!(n.translucent);
        assert!(n.opacity_is(0.85));
        assert!(!n.opacity_is(1.0));
        n.set_opacity(1.0);
        assert!(!n.translucent);
        assert!(n.opacity_is(1.0));
        // Legacy translucent matches no explicit level.
        n.opacity = 0.0;
        n.translucent = true;
        for level in OPACITY_LEVELS {
            assert!(!n.opacity_is(level));
        }
    }

    #[test]
    fn toggle_style_flips_only_named_style() {
        let mut n = Note::new("a".into(), 0, 0);
        assert!(n.toggle_style("bold"));
        assert!(n.toggle_style("underline"));
        assert!(n.bold && !n.italic && n.underline);
        assert!(n.toggle_style("bold"));
        assert!(!n.bold);
        assert!(!n.toggle_style("strikethrough"));
    }

    #[test]
    fn menubar_format_checks_follow_note() {
        let mut n = Note::new("a".into(), 0, 0);
        n.bold = true;
        n.set_opacity(0.7);
        let menus = stickies_menus(Some(&n));
        let format = &menus.iter().find(|(t, _)| t == "Format").unwrap().1;
        let label = |action: &str| {
            format
                .iter()
                .find(|(_, a)| a == action)
                .map(|(l, _)| l.clone())
                .unwrap()
        };
        assert_eq!(label("style:bold"), "Bold ✓");
        assert_eq!(label("style:italic"), "Italic");
        assert_eq!(label("opacity:0.7"), "Opacity 70% ✓");
        assert_eq!(label("opacity:1"), "Opacity 100%");
    }

    #[test]
    fn collapsed_height_is_band() {
        let mut n = Note::new("a".into(), 0, 0);
        assert_eq!(n.display_h(), 170);
        n.collapsed = true;
        assert_eq!(n.display_h(), BAND_H);
    }

    #[test]
    fn duplicated_note_copies_style_and_offsets() {
        let mut n = Note::new("a".into(), 100, 120);
        n.text = "hello".into();
        n.colour = "pink".into();
        n.bold = true;
        n.collapsed = true;
        n.saved_h = 200;
        let c = n.duplicated("b".into(), 24);
        assert_eq!(c.id, "b");
        assert_eq!((c.x, c.y), (124, 144));
        assert_eq!(c.text, "hello");
        assert_eq!(c.colour, "pink");
        assert!(c.bold);
        assert!(!c.collapsed);
        assert_eq!(c.saved_h, 200);
    }
}
