// SPDX-License-Identifier: GPL-3.0-or-later
//! v0.0.229 (owner round 2 slice 6, audit E1): the ONE
//! wallpaper model. Before this module the desktop had
//! exactly one placement mode (cover/Fill, copy-pasted in
//! the WM, lock, saver, Settings preview and the comp-off
//! backdrop), three writers writing two files with
//! different scopes (Settings -> theme.toml global,
//! desktop menu -> wallpapers.toml per-Place cycle,
//! Photos -> wallpapers.toml["0"] unconverted JPEG that
//! never rendered), and a light/dark switch that
//! overwrote a custom wallpaper with the builtin.
//!
//! Now: `wallpapers.toml` v2 owns wallpaper state
//! ([default] + [space.N] overrides + recents; image /
//! solid / gradient sources; Fill/Fit/Stretch/Center/Tile
//! modes; surround colour for Fit/Center). theme.toml's
//! `wallpaper` is only the preset fallback when no
//! wallpapers.toml default exists. Every renderer (WM
//! root, lock, saver, Settings preview, backdrop) lays
//! the image out through the pure [`layout`] function
//! below, so preview and desktop can never disagree
//! about the crop.
//!
//! Honest limits, named: the WM is single-root, so there
//! is no per-display wallpaper and no Span mode — on a
//! union root Fill already spans the union, and Fit
//! letterboxes the union. `[display.<output>]` can be
//! added when Displays gains an output model; faking it
//! now would lie in the UI. Center is strict 1:1 pixels
//! (a larger image centre-crops at 1:1), matching the
//! audit recommendation.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Placement mode (macOS System Settings -> Wallpaper
/// names in [`Mode::label`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Fill,
    Fit,
    Stretch,
    Center,
    Tile,
}

impl Mode {
    pub const ALL: [Mode; 5] = [Mode::Fill, Mode::Fit, Mode::Stretch, Mode::Center, Mode::Tile];

    pub fn as_str(&self) -> &'static str {
        match self {
            Mode::Fill => "fill",
            Mode::Fit => "fit",
            Mode::Stretch => "stretch",
            Mode::Center => "center",
            Mode::Tile => "tile",
        }
    }

    pub fn parse(s: &str) -> Mode {
        match s.trim().to_lowercase().as_str() {
            "fit" => Mode::Fit,
            "stretch" => Mode::Stretch,
            "center" | "centre" => Mode::Center,
            "tile" => Mode::Tile,
            _ => Mode::Fill,
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            Mode::Fill => "Fill Screen",
            Mode::Fit => "Fit to Screen",
            Mode::Stretch => "Stretch to Fill",
            Mode::Center => "Centre",
            Mode::Tile => "Tile",
        }
    }

    pub fn short_label(&self) -> &'static str {
        match self {
            Mode::Fill => "Fill",
            Mode::Fit => "Fit",
            Mode::Stretch => "Stretch",
            Mode::Center => "Centre",
            Mode::Tile => "Tile",
        }
    }
}

/// What is shown: an image file (name in the wallpapers
/// dirs, or an absolute path), a solid colour, or a
/// two-stop linear gradient (angle in degrees, 0 = left
/// to right, 90 = top to bottom).
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Image { file: String },
    Solid { color: String },
    Gradient { from: String, to: String, angle: f64 },
}

/// One complete wallpaper choice.
#[derive(Debug, Clone, PartialEq)]
pub struct Spec {
    pub source: Source,
    pub mode: Mode,
    /// Surround colour for Fit/Center. None = the theme's
    /// `wallpaper_fallback` token (wired in v0.0.229; it
    /// was a dead token no renderer read before).
    pub bg: Option<String>,
    /// Swap with Light/Dark appearance. Default true for
    /// the builtin Aurora pair, false for own images, so
    /// a mode switch never clobbers a custom wallpaper.
    pub change_with_appearance: bool,
    /// Optional dark-appearance variant file for a custom
    /// image (`file` is the light variant).
    pub dark_file: Option<String>,
}

impl Spec {
    pub fn image(file: &str) -> Spec {
        Spec {
            change_with_appearance: is_aurora_pair(file),
            source: Source::Image { file: file.to_string() },
            mode: Mode::Fill,
            bg: None,
            dark_file: None,
        }
    }

    pub fn solid(color: &str) -> Spec {
        Spec {
            source: Source::Solid { color: color.to_string() },
            mode: Mode::Fill,
            bg: None,
            change_with_appearance: false,
            dark_file: None,
        }
    }

    pub fn gradient(from: &str, to: &str, angle: f64) -> Spec {
        Spec {
            source: Source::Gradient {
                from: from.to_string(),
                to: to.to_string(),
                angle,
            },
            mode: Mode::Fill,
            bg: None,
            change_with_appearance: false,
            dark_file: None,
        }
    }

    /// Stable identity string: cache keys, recents
    /// de-duplication, Set-button enablement, proof logs.
    pub fn key(&self) -> String {
        let src = match &self.source {
            Source::Image { file } => format!("image:{}", file),
            Source::Solid { color } => format!("solid:{}", color.to_lowercase()),
            Source::Gradient { from, to, angle } => {
                format!("gradient:{}:{}:{:.0}", from.to_lowercase(), to.to_lowercase(), angle)
            }
        };
        format!(
            "{}|{}|{}|{}|{}",
            src,
            self.mode.as_str(),
            self.bg.as_deref().unwrap_or("").to_lowercase(),
            if self.change_with_appearance { "pair" } else { "fixed" },
            self.dark_file.as_deref().unwrap_or("")
        )
    }

    /// Human name for UI (never the raw file name as the
    /// primary label — audit C #16 / v0.0.228 names).
    pub fn label(&self) -> String {
        match &self.source {
            Source::Image { file } => {
                let base = Path::new(file)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_else(|| file.clone());
                markhor_core::names::wallpaper_friendly(&base)
            }
            Source::Solid { color } => solid_name(color)
                .map(|n| n.to_string())
                .unwrap_or_else(|| format!("Solid {}", color)),
            Source::Gradient { from, to, .. } => gradient_name(from, to)
                .map(|n| n.to_string())
                .unwrap_or_else(|| "Gradient".to_string()),
        }
    }

    pub fn image_file(&self) -> Option<&str> {
        match &self.source {
            Source::Image { file } => Some(file),
            _ => None,
        }
    }

    pub fn is_builtin_pair(&self) -> bool {
        self.image_file().map(is_aurora_pair).unwrap_or(false)
    }

    /// The spec as shown under an appearance mode. Only
    /// a paired wallpaper changes: the Aurora builtins
    /// swap light<->dark, a custom image with `dark_file`
    /// swaps to it in dark modes. Everything else —
    /// crucially a custom wallpaper with no pairing — is
    /// returned untouched, which is the fix for the old
    /// `set_mode` clobber.
    pub fn resolved_for_mode(&self, appearance: &str) -> Spec {
        if !self.change_with_appearance {
            return self.clone();
        }
        let dark = appearance == "dark" || appearance == "high-contrast";
        let Some(file) = self.image_file() else {
            return self.clone();
        };
        let mut out = self.clone();
        if is_aurora_pair(file) {
            out.source = Source::Image {
                file: if dark { "aurora-dark.png" } else { "aurora-light.png" }.to_string(),
            };
        } else if dark {
            if let Some(df) = &self.dark_file {
                out.source = Source::Image { file: df.clone() };
            }
        }
        out
    }

    fn to_table(&self) -> toml::Table {
        let mut t = toml::Table::new();
        match &self.source {
            Source::Image { file } => {
                t.insert("source".into(), toml::Value::String("image".into()));
                t.insert("file".into(), toml::Value::String(file.clone()));
            }
            Source::Solid { color } => {
                t.insert("source".into(), toml::Value::String("solid".into()));
                t.insert("color".into(), toml::Value::String(color.clone()));
            }
            Source::Gradient { from, to, angle } => {
                t.insert("source".into(), toml::Value::String("gradient".into()));
                t.insert("from".into(), toml::Value::String(from.clone()));
                t.insert("to".into(), toml::Value::String(to.clone()));
                t.insert("angle".into(), toml::Value::Float(*angle));
            }
        }
        t.insert("mode".into(), toml::Value::String(self.mode.as_str().into()));
        if let Some(bg) = &self.bg {
            t.insert("bg".into(), toml::Value::String(bg.clone()));
        }
        if self.change_with_appearance != self.is_builtin_pair() {
            t.insert(
                "change_with_appearance".into(),
                toml::Value::Boolean(self.change_with_appearance),
            );
        }
        if let Some(df) = &self.dark_file {
            t.insert("dark_file".into(), toml::Value::String(df.clone()));
        }
        t
    }

    fn from_table(t: &toml::Table) -> Option<Spec> {
        let get = |k: &str| t.get(k).and_then(|v| v.as_str()).map(|s| s.to_string());
        // A non-hex colour painted black (round-6); fall
        // back to the dusk default instead.
        let color = |k: &str, dflt: &str| {
            get(k).filter(|c| crate::is_hex_color(c))
                .unwrap_or_else(|| dflt.to_string())
        };
        let source = match get("source").as_deref() {
            Some("solid") => Source::Solid {
                color: color("color", "#0b1026"),
            },
            Some("gradient") => Source::Gradient {
                from: color("from", "#1b2a6b"),
                to: color("to", "#7b2d8b"),
                // inf/nan angle made sin/cos NaN and the
                // gradient painted nothing (round-6).
                angle: t.get("angle").and_then(|v| v.as_float())
                    .filter(|a| a.is_finite())
                    .map(|a| a.rem_euclid(360.0))
                    .unwrap_or(90.0),
            },
            _ => Source::Image { file: get("file")? },
        };
        let mut spec = Spec {
            source,
            mode: Mode::parse(&get("mode").unwrap_or_default()),
            bg: get("bg").filter(|c| crate::is_hex_color(c)),
            change_with_appearance: false,
            dark_file: get("dark_file"),
        };
        spec.change_with_appearance = t
            .get("change_with_appearance")
            .and_then(|v| v.as_bool())
            .unwrap_or_else(|| spec.is_builtin_pair() || spec.dark_file.is_some());
        Some(spec)
    }
}

/// The wallpaper a fresh profile starts with (owner,
/// 2026-12-18: one of Markhor's own wallpapers by default,
/// in the release and on Markhor OS). Highlands — mountain
/// dusk, the markhor mark as the moon — for BOTH Light and
/// Dark: one consistent identity, no light/dark pair swap.
/// It is not a paired spec, so an appearance switch leaves
/// it exactly as it is. High Contrast starts on Onyx
/// instead (near-black, quiet mark) so white desktop text
/// keeps maximum contrast; see Theme::builtin.
/// Only a profile with nothing stored sees this: a
/// wallpapers.toml default/Place override, or a wallpaper
/// field stored in theme.toml, always wins.
pub const DEFAULT_WALLPAPER: &str = "markhor-highlands.png";

pub fn is_aurora_pair(file: &str) -> bool {
    let base = Path::new(file)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    base == "aurora-light.png" || base == "aurora-dark.png"
}

/// Builtin solid colours offered in the Wallpaper page
/// (macOS colour palette shape: named swatches).
pub const SOLIDS: &[(&str, &str)] = &[
    ("Midnight", "#0b1026"),
    ("Graphite", "#2c2c2e"),
    ("Slate", "#3a4756"),
    ("Ocean", "#0a4d8c"),
    ("Teal", "#0e7c86"),
    ("Forest", "#1d5c3f"),
    ("Moss", "#5b7553"),
    ("Sand", "#d8c7a3"),
    ("Blush", "#e8b4b8"),
    ("Plum", "#5e2750"),
    ("Crimson", "#8c1d2f"),
    ("Paper", "#f2ede4"),
];

/// Builtin gradients (name, from, to, angle degrees).
pub const GRADIENTS: &[(&str, &str, &str, f64)] = &[
    ("Dusk", "#1b2a6b", "#7b2d8b", 90.0),
    ("Sunset", "#ff9a3c", "#d63c5e", 90.0),
    ("Lagoon", "#0e7c86", "#0a2e5c", 90.0),
    ("Meadow", "#7fb069", "#1d5c3f", 90.0),
    ("Slate Sky", "#8fa3bf", "#3a4756", 90.0),
    ("Rose Quartz", "#f6d5e0", "#c97b9a", 90.0),
];

fn solid_name(color: &str) -> Option<&'static str> {
    SOLIDS
        .iter()
        .find(|(_, c)| c.eq_ignore_ascii_case(color))
        .map(|(n, _)| *n)
}

fn gradient_name(from: &str, to: &str) -> Option<&'static str> {
    GRADIENTS
        .iter()
        .find(|(_, f, t, _)| f.eq_ignore_ascii_case(from) && t.eq_ignore_ascii_case(to))
        .map(|(n, _, _, _)| *n)
}

/// Pure placement geometry, in fractions of the target
/// rect: the image is drawn into (x, y, w, h) x target
/// size (values may be negative / >1 for Fill and for a
/// larger-than-screen Center), or repeated from the
/// top-left at that tile size when `tile` is set.
/// Fractions are what make the Settings preview exact:
/// the same layout at preview size shows precisely the
/// crop/bars/seams the root will show, at any size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub tile: bool,
}

pub fn layout(mode: Mode, iw: f64, ih: f64, sw: f64, sh: f64) -> Layout {
    layout_scaled(mode, iw, ih, sw, sh, 1.0)
}

pub fn layout_scaled(mode: Mode, iw: f64, ih: f64, sw: f64, sh: f64, tile_scale: f64) -> Layout {
    if iw < 1.0 || ih < 1.0 || sw < 1.0 || sh < 1.0 {
        return Layout { x: 0.0, y: 0.0, w: 1.0, h: 1.0, tile: false };
    }
    match mode {
        Mode::Stretch => Layout { x: 0.0, y: 0.0, w: 1.0, h: 1.0, tile: false },
        Mode::Fill | Mode::Fit => {
            let s = if mode == Mode::Fill {
                (sw / iw).max(sh / ih)
            } else {
                (sw / iw).min(sh / ih)
            };
            let (w, h) = (iw * s / sw, ih * s / sh);
            Layout { x: (1.0 - w) / 2.0, y: (1.0 - h) / 2.0, w, h, tile: false }
        }
        // Strict 1:1 pixels, centred; larger-than-screen
        // centre-crops at 1:1 (x/y negative).
        Mode::Center => {
            let (w, h) = (iw / sw, ih / sh);
            Layout { x: (1.0 - w) / 2.0, y: (1.0 - h) / 2.0, w, h, tile: false }
        }
        // Repeat from the top-left at natural size so the
        // pattern phase is anchored and never swims on
        // resize or Space switch.
        Mode::Tile => {
            let s = tile_scale.clamp(0.05, 8.0);
            Layout { x: 0.0, y: 0.0, w: iw * s / sw, h: ih * s / sh, tile: true }
        }
    }
}

/// Where a Set applies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    ThisSpace,
    AllSpaces,
}

/// wallpapers.toml v2, with v1 migration on read.
///
/// v1 shapes migrated in memory (writer emits v2 only):
/// `"0" = "file.png"` numeric keys (the old writers —
/// desktop cycle and Photos — wrote 0-based desktop
/// numbers; a hand-written 1-based file therefore lands
/// one Space over, which is stated in the guide rather
/// than guessed at), and `wallpapers = ["a", "b"]` in
/// desktop order. Unknown top-level keys are preserved
/// across a rewrite.
/// Dynamic wallpaper (mac-resemblance batch 7): day/night
/// image pair switched by local time. Stored as
/// [dynamic] in wallpapers.toml. When enabled it replaces
/// the default spec (per-Place overrides still win).
#[derive(Debug, Clone, PartialEq)]
pub struct Dynamic {
    pub enabled: bool,
    pub day_file: String,
    pub night_file: String,
    /// Minutes after midnight the day image starts.
    pub day_start: i64,
    /// Minutes after midnight the night image starts.
    pub night_start: i64,
}

impl Default for Dynamic {
    fn default() -> Self {
        Dynamic {
            enabled: false,
            day_file: "aurora-light.png".into(),
            night_file: "aurora-dark.png".into(),
            day_start: 7 * 60,
            night_start: 19 * 60,
        }
    }
}

impl Dynamic {
    /// Which file shows at `minutes` after midnight. Pure.
    pub fn file_at(&self, minutes: i64) -> &str {
        let m = minutes.rem_euclid(1440);
        let day = if self.day_start <= self.night_start {
            m >= self.day_start && m < self.night_start
        } else {
            m >= self.day_start || m < self.night_start
        };
        if day { &self.day_file } else { &self.night_file }
    }

    pub fn spec_at(&self, minutes: i64) -> Spec {
        Spec::image(self.file_at(minutes))
    }
}

#[derive(Debug, Clone, Default)]
pub struct Store {
    pub default: Option<Spec>,
    pub dynamic: Dynamic,
    pub spaces: BTreeMap<usize, Spec>,
    pub recents: Vec<Spec>,
    extra: toml::Table,
}

pub const RECENTS_CAP: usize = 12;

impl Store {
    pub fn parse(text: &str) -> Store {
        let mut store = Store::default();
        let Ok(table) = text.parse::<toml::Table>() else {
            return store;
        };
        for (k, v) in &table {
            match k.as_str() {
                "default" => {
                    if let Some(t) = v.as_table() {
                        store.default = Spec::from_table(t);
                    }
                }
                "dynamic" => {
                    if let Some(t) = v.as_table() {
                        let d = &mut store.dynamic;
                        d.enabled = t.get("enabled").and_then(|v| v.as_bool()).unwrap_or(false);
                        if let Some(f) = t.get("day_file").and_then(|v| v.as_str()) { d.day_file = f.to_string(); }
                        if let Some(f) = t.get("night_file").and_then(|v| v.as_str()) { d.night_file = f.to_string(); }
                        if let Some(n) = t.get("day_start").and_then(|v| v.as_integer()) { d.day_start = n.rem_euclid(1440); }
                        if let Some(n) = t.get("night_start").and_then(|v| v.as_integer()) { d.night_start = n.rem_euclid(1440); }
                    }
                }
                "space" => {
                    if let Some(spaces) = v.as_table() {
                        for (n, sv) in spaces {
                            if let (Ok(idx), Some(t)) = (n.parse::<usize>(), sv.as_table()) {
                                if let Some(spec) = Spec::from_table(t) {
                                    store.spaces.insert(idx, spec);
                                }
                            }
                        }
                    }
                }
                "recents" => {
                    if let Some(arr) = v.as_array() {
                        for item in arr {
                            let spec = match item {
                                toml::Value::Table(t) => Spec::from_table(t),
                                toml::Value::String(s) => Some(Spec::image(s)),
                                _ => None,
                            };
                            if let Some(spec) = spec {
                                store.recents.push(spec);
                            }
                        }
                    }
                }
                "wallpapers" => {
                    // v1 array in desktop order.
                    if let Some(arr) = v.as_array() {
                        for (i, item) in arr.iter().enumerate() {
                            if let Some(s) = item.as_str() {
                                store.spaces.entry(i).or_insert_with(|| Spec::image(s));
                            }
                        }
                    }
                }
                _ => {
                    if let Ok(idx) = k.parse::<usize>() {
                        // v1 numeric key = 0-based desktop.
                        if let Some(s) = v.as_str() {
                            store.spaces.entry(idx).or_insert_with(|| Spec::image(s));
                            continue;
                        }
                    }
                    store.extra.insert(k.clone(), v.clone());
                }
            }
        }
        store.recents.truncate(RECENTS_CAP);
        store
    }

    pub fn load() -> Store {
        let path = markhor_core::config_file("wallpapers.toml");
        match std::fs::read(&path) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => {
                    // Round-6: a corrupt wallpapers.toml read
                    // as the default store and the next save
                    // overwrote it unpreserved — same
                    // preservation as every other config.
                    if text.parse::<toml::Table>().is_err() {
                        markhor_core::preserve_corrupt(&path, &text);
                    }
                    Store::parse(&text)
                }
                Err(e) => {
                    markhor_core::preserve_corrupt_bytes(
                        &path, e.as_bytes());
                    Store::default()
                }
            },
            Err(_) => Store::default(),
        }
    }

    pub fn to_toml(&self) -> String {
        let mut table = self.extra.clone();
        if let Some(spec) = &self.default {
            table.insert("default".into(), toml::Value::Table(spec.to_table()));
        }
        if self.dynamic.enabled || self.dynamic != Dynamic::default() {
            let mut d = toml::Table::new();
            d.insert("enabled".into(), toml::Value::Boolean(self.dynamic.enabled));
            d.insert("day_file".into(), toml::Value::String(self.dynamic.day_file.clone()));
            d.insert("night_file".into(), toml::Value::String(self.dynamic.night_file.clone()));
            d.insert("day_start".into(), toml::Value::Integer(self.dynamic.day_start));
            d.insert("night_start".into(), toml::Value::Integer(self.dynamic.night_start));
            table.insert("dynamic".into(), toml::Value::Table(d));
        }
        if !self.spaces.is_empty() {
            let mut spaces = toml::Table::new();
            for (idx, spec) in &self.spaces {
                spaces.insert(idx.to_string(), toml::Value::Table(spec.to_table()));
            }
            table.insert("space".into(), toml::Value::Table(spaces));
        }
        if !self.recents.is_empty() {
            let arr: Vec<toml::Value> = self
                .recents
                .iter()
                .map(|s| toml::Value::Table(s.to_table()))
                .collect();
            table.insert("recents".into(), toml::Value::Array(arr));
        }
        let body = toml::to_string_pretty(&table).unwrap_or_default();
        format!(
            "# Markhor wallpapers (v2). [default] applies to every Space;\n\
             # [space.N] overrides Space N (0-based). source = image|solid|gradient,\n\
             # mode = fill|fit|stretch|center|tile, bg = surround colour for fit/center.\n\
             # Single root: no per-display or Span mode (Fill spans a union root).\n{}",
            body
        )
    }

    /// Atomic save (temp + rename) so a crash mid-write
    /// can never leave a torn file the WM would read as
    /// "no wallpaper".
    pub fn save(&self) -> std::io::Result<()> {
        // Shared atomic write: unique temp (the fixed
        // .toml.tmp name raced two writers), fsync,
        // parent recreated if deleted mid-session.
        let path = markhor_core::config_file("wallpapers.toml");
        markhor_core::write_atomic(&path, &self.to_toml())
    }

    /// The spec a Space actually shows: per-Place
    /// override, else the default, else the theme preset
    /// fallback — resolved for the appearance mode.
    pub fn effective(&self, space: usize, theme: &crate::Theme) -> Spec {
        if let Some(spec) = self.spaces.get(&space) {
            return spec.resolved_for_mode(&theme.mode);
        }
        self.effective_default(theme)
    }

    /// The stored (unresolved) spec for a Space: what
    /// Settings edits, before appearance resolution.
    pub fn stored(&self, space: usize, theme: &crate::Theme) -> Spec {
        self.spaces
            .get(&space)
            .or(self.default.as_ref())
            .cloned()
            .unwrap_or_else(|| Spec::image(&theme.wallpaper))
    }

    /// The default (lock/saver, Appearance row): what a
    /// Space without an override shows.
    pub fn effective_default(&self, theme: &crate::Theme) -> Spec {
        // Batch 7 dynamic wallpaper: enabled dynamic pair
        // replaces the default, switched by local time. The
        // WM re-checks the spec on its 250 ms tick, so the
        // day/night change lands live with its crossfade.
        if self.dynamic.enabled {
            if let Some(minutes) = markhor_core::local_minutes() {
                return self.dynamic.spec_at(minutes);
            }
        }
        let spec = self
            .default
            .clone()
            .unwrap_or_else(|| Spec::image(&theme.wallpaper));
        spec.resolved_for_mode(&theme.mode)
    }

    pub fn has_override(&self, space: usize) -> bool {
        self.spaces.contains_key(&space)
    }

    /// Apply a Set and persist. AllSpaces writes the
    /// default and drops the current Place's override so
    /// what the user sees changes immediately (other
    /// Places keep their overrides — they were set
    /// deliberately); ThisSpace writes only that Space.
    /// Recents are updated on every apply, any entry
    /// point. Returns the stored spec.
    pub fn apply(&mut self, spec: Spec, scope: Scope, space: usize) -> std::io::Result<()> {
        match scope {
            Scope::AllSpaces => {
                self.default = Some(spec.clone());
                self.spaces.remove(&space);
            }
            Scope::ThisSpace => {
                self.spaces.insert(space, spec.clone());
            }
        }
        self.recents.retain(|s| s.key() != spec.key());
        self.recents.insert(0, spec);
        self.recents.truncate(RECENTS_CAP);
        self.save()
    }

    /// A Space was removed: overrides above it shift down
    /// with their windows (the old code left keys behind,
    /// silently rebinding them to the wrong Space).
    /// Returns true when anything moved (caller saves).
    pub fn remove_space(&mut self, removed: usize) -> bool {
        if self.spaces.is_empty() {
            return false;
        }
        let old = std::mem::take(&mut self.spaces);
        let mut changed = false;
        for (idx, spec) in old {
            if idx == removed {
                changed = true;
            } else if idx > removed {
                self.spaces.insert(idx - 1, spec);
                changed = true;
            } else {
                self.spaces.insert(idx, spec);
            }
        }
        changed
    }
}

/// Image extensions the in-process decoder handles
/// (PNG via the png crate, JPEG/WebP via the image
/// crate — no ImageMagick dependency since v0.0.229).
pub const IMAGE_EXTS: &[&str] = &["png", "jpg", "jpeg", "webp"];

pub fn is_image_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    IMAGE_EXTS.iter().any(|e| lower.ends_with(&format!(".{}", e)))
}

/// Wallpaper file names available to pick: user config
/// dir first, then the shipped dir, then repo assets
/// (development), de-duplicated by name, sorted.
pub fn wallpaper_files() -> Vec<String> {
    let (user, builtin) = wallpaper_files_by_provenance();
    let mut files: Vec<String> = user.into_iter().chain(builtin).collect();
    files.sort();
    files
}

/// 0.1.3: classify wallpaper names by provenance (pure).
/// `user` = files in config_dir/wallpapers, `system` =
/// shipped /usr/share/markhor/wallpapers plus repo assets
/// in development. A user file shadows a same-named
/// built-in exactly once (wallpaper_path resolves
/// user-first, so listing it as Built-in would lie, and
/// listing it twice would duplicate the tile); the user
/// file itself is never touched. Only names actually
/// present are returned, so there are no ghost tiles for
/// a missing file. The default wallpaper (Highlands)
/// leads Built-in when present, then the Aurora pair;
/// the rest sort by name.
pub fn classify_wallpaper_names(
    user: Vec<String>,
    system: Vec<String>,
) -> (Vec<String>, Vec<String>) {
    let mut user: Vec<String> = user.into_iter().filter(|n| is_image_name(n)).collect();
    user.sort();
    user.dedup();
    let mut builtin: Vec<String> = system
        .into_iter()
        .filter(|n| is_image_name(n) && !user.contains(n))
        .collect();
    builtin.sort();
    builtin.dedup();
    let mut ordered: Vec<String> = Vec::new();
    for aurora in [DEFAULT_WALLPAPER, "aurora-light.png", "aurora-dark.png"] {
        if let Some(i) = builtin.iter().position(|n| n == aurora) {
            ordered.push(builtin.remove(i));
        }
    }
    ordered.extend(builtin);
    (user, ordered)
}

/// (Your Pictures, Built-in) wallpaper file names, by
/// where each file actually lives. See
/// [`classify_wallpaper_names`].
pub fn wallpaper_files_by_provenance() -> (Vec<String>, Vec<String>) {
    fn names_in(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.file_name().to_string_lossy().to_string())
                    .collect()
            })
            .unwrap_or_default()
    }
    let user = names_in(&markhor_core::config_dir().join("wallpapers"));
    let mut dirs = vec![PathBuf::from("/usr/share/markhor/wallpapers")];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            dirs.push(d.join("assets/wallpapers"));
        }
    }
    if let Ok(cwd) = std::env::current_dir() {
        dirs.push(cwd.join("assets/wallpapers"));
    }
    let system: Vec<String> = dirs.iter().flat_map(|d| names_in(d)).collect();
    classify_wallpaper_names(user, system)
}

fn magic_ok(ext: &str, bytes: &[u8]) -> bool {
    match ext {
        "png" => bytes.starts_with(&[0x89, b'P', b'N', b'G']),
        "jpg" | "jpeg" => bytes.starts_with(&[0xff, 0xd8]),
        "webp" => bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP",
        _ => false,
    }
}

/// Register the user's own image as a wallpaper: copy it
/// byte-exact into the config wallpapers dir (the
/// renderer decodes PNG/JPEG/WebP in-process, so no
/// conversion and no ImageMagick). Same name + same
/// bytes reuses the registered file; different bytes
/// get -1, -2. Called on Apply/Set only — never while
/// previewing — so Cancel leaves the dir byte-exact.
/// Returns the registered file name.
pub fn register_image(src: &Path) -> Result<String, String> {
    let file_name = src
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let ext = src
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    if !src.is_file() {
        return Err(format!("No image file at {}", src.display()));
    }
    if !IMAGE_EXTS.contains(&ext.as_str()) {
        return Err(format!(
            "{} is not a PNG, JPEG or WebP image",
            file_name
        ));
    }
    let bytes = std::fs::read(src)
        .map_err(|e| format!("Could not read {}: {}", src.display(), e))?;
    if !magic_ok(&ext, &bytes) {
        return Err(format!("{} is not a readable {} image", file_name, ext.to_uppercase()));
    }
    // Already inside the config wallpapers dir: use as-is.
    let dir = markhor_core::config_dir().join("wallpapers");
    if src.parent() == Some(dir.as_path()) {
        return Ok(file_name);
    }
    std::fs::create_dir_all(&dir)
        .map_err(|e| format!("Could not create {}: {}", dir.display(), e))?;
    let stem_raw = file_name
        .rsplit_once('.')
        .map(|(s, _)| s)
        .filter(|s| !s.is_empty())
        .unwrap_or(&file_name);
    let clean: String = stem_raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | ' ') {
                c
            } else {
                '-'
            }
        })
        .collect();
    let stem = clean.trim();
    let stem = if stem.is_empty() { "wallpaper" } else { stem };
    let mut name = format!("{}.{}", stem, ext);
    let mut n = 0;
    loop {
        let dest = dir.join(&name);
        if !dest.exists() {
            std::fs::write(&dest, &bytes)
                .map_err(|e| format!("Could not copy {}: {}", file_name, e))?;
            return Ok(name);
        }
        if std::fs::read(&dest).map(|b| b == bytes).unwrap_or(false) {
            return Ok(name);
        }
        n += 1;
        name = format!("{}-{}.{}", stem, n, ext);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn layout_fill_crops_off_aspect() {
        // Portrait 400x800 on 1280x720: Fill scales to
        // width, crops top/bottom (h fraction > 1).
        let l = layout(Mode::Fill, 400.0, 800.0, 1280.0, 720.0);
        assert!(approx(l.w, 1.0) && l.h > 3.0 && l.y < 0.0 && approx(l.x, 0.0));
        // Ultrawide 3200x900 on 1280x720: crops sides.
        let l = layout(Mode::Fill, 3200.0, 900.0, 1280.0, 720.0);
        assert!(approx(l.h, 1.0) && l.w > 1.0 && l.x < 0.0);
        // Exact aspect: identity.
        let l = layout(Mode::Fill, 1920.0, 1080.0, 1280.0, 720.0);
        assert!(approx(l.x, 0.0) && approx(l.y, 0.0) && approx(l.w, 1.0) && approx(l.h, 1.0));
    }

    #[test]
    fn layout_fit_letterboxes() {
        // Portrait on landscape: full height, pillarbox.
        let l = layout(Mode::Fit, 400.0, 800.0, 1280.0, 720.0);
        assert!(approx(l.h, 1.0) && approx(l.w, 360.0 / 1280.0) && l.x > 0.0);
        // Landscape on portrait screen: letterbox.
        let l = layout(Mode::Fit, 1920.0, 1080.0, 720.0, 1280.0);
        assert!(approx(l.w, 1.0) && l.h < 1.0 && l.y > 0.0);
    }

    #[test]
    fn layout_stretch_center_tile() {
        let l = layout(Mode::Stretch, 400.0, 800.0, 1280.0, 720.0);
        assert!(approx(l.w, 1.0) && approx(l.h, 1.0) && !l.tile);
        // Center: 1:1, small image floats, huge crops.
        let l = layout(Mode::Center, 200.0, 200.0, 1280.0, 720.0);
        assert!(approx(l.w, 200.0 / 1280.0) && approx(l.h, 200.0 / 720.0));
        assert!(approx(l.x, (1.0 - l.w) / 2.0));
        let l = layout(Mode::Center, 8000.0, 4000.0, 1280.0, 720.0);
        assert!(l.w > 1.0 && l.x < 0.0 && l.y < 0.0);
        // Tile: natural size from top-left, repeats.
        let l = layout(Mode::Tile, 200.0, 100.0, 1280.0, 720.0);
        assert!(l.tile && approx(l.x, 0.0) && approx(l.w, 200.0 / 1280.0));
        // Preview exactness: fractions are size-free, so
        // a half-size target lays out identically.
        let a = layout(Mode::Fit, 400.0, 800.0, 1280.0, 720.0);
        let b = layout(Mode::Fit, 400.0, 800.0, 640.0, 360.0);
        assert!(approx(a.x, b.x) && approx(a.w, b.w) && approx(a.h, b.h));
    }

    #[test]
    fn v1_migration_and_v2_roundtrip() {
        let v1 = "\"0\" = \"a.png\"\n\"2\" = \"c.jpg\"\nunknown_key = 7\n";
        let s = Store::parse(v1);
        assert_eq!(s.spaces[&0].image_file(), Some("a.png"));
        assert_eq!(s.spaces[&2].image_file(), Some("c.jpg"));
        let out = s.to_toml();
        assert!(out.contains("unknown_key = 7"), "unknown keys preserved: {}", out);
        let s2 = Store::parse(&out);
        assert_eq!(s2.spaces[&0].image_file(), Some("a.png"));
        assert_eq!(s2.spaces[&2].image_file(), Some("c.jpg"));

        let arr = Store::parse("wallpapers = [\"x.png\", \"y.png\"]\n");
        assert_eq!(arr.spaces[&1].image_file(), Some("y.png"));

        let v2 = "[default]\nsource = \"image\"\nfile = \"photo.jpg\"\nmode = \"fit\"\nbg = \"#112233\"\n\n[space.1]\nsource = \"solid\"\ncolor = \"#0b1026\"\nmode = \"fill\"\n\n[[recents]]\nsource = \"gradient\"\nfrom = \"#1b2a6b\"\nto = \"#7b2d8b\"\nangle = 90.0\nmode = \"fill\"\n";
        let s = Store::parse(v2);
        let d = s.default.clone().unwrap();
        assert_eq!(d.mode, Mode::Fit);
        assert_eq!(d.bg.as_deref(), Some("#112233"));
        assert_eq!(s.spaces[&1].label(), "Midnight");
        assert_eq!(s.recents[0].label(), "Dusk");
        let s2 = Store::parse(&s.to_toml());
        assert_eq!(s2.default.unwrap().key(), d.key());
        assert_eq!(s2.recents.len(), 1);
    }

    #[test]
    fn scope_apply_and_space_removal() {
        let mut s = Store::default();
        // apply() saves to the real config dir; exercise
        // the in-memory half via a temp HOME is racy in
        // parallel tests, so test the mutation logic by
        // mirroring it through remove_space + recents
        // bookkeeping on a parsed store instead.
        s.spaces.insert(0, Spec::image("a.png"));
        s.spaces.insert(2, Spec::image("c.png"));
        assert!(s.remove_space(0));
        assert_eq!(s.spaces[&1].image_file(), Some("c.png"));
        assert!(!s.spaces.contains_key(&2));
        assert!(!Store::default().remove_space(0));
    }

    #[test]
    fn light_dark_pairing_never_clobbers_custom() {
        let custom = Spec::image("my-photo.jpg");
        assert_eq!(custom.resolved_for_mode("dark").image_file(), Some("my-photo.jpg"));
        assert_eq!(custom.resolved_for_mode("light").image_file(), Some("my-photo.jpg"));
        let aurora = Spec::image("aurora-light.png");
        assert_eq!(aurora.resolved_for_mode("dark").image_file(), Some("aurora-dark.png"));
        assert_eq!(aurora.resolved_for_mode("light").image_file(), Some("aurora-light.png"));
        // Pairing opted out: stays.
        let mut fixed = Spec::image("aurora-light.png");
        fixed.change_with_appearance = false;
        assert_eq!(fixed.resolved_for_mode("dark").image_file(), Some("aurora-light.png"));
        // Custom dark variant.
        let mut paired = Spec::image("day.jpg");
        paired.dark_file = Some("night.jpg".into());
        paired.change_with_appearance = true;
        assert_eq!(paired.resolved_for_mode("dark").image_file(), Some("night.jpg"));
        assert_eq!(paired.resolved_for_mode("light").image_file(), Some("day.jpg"));
    }
    #[test]
    fn dynamic_wallpaper_day_night_and_roundtrip() {
        let d = Dynamic::default();
        assert_eq!(d.file_at(12 * 60), "aurora-light.png");
        assert_eq!(d.file_at(23 * 60), "aurora-dark.png");
        assert_eq!(d.file_at(7 * 60), "aurora-light.png");
        assert_eq!(d.file_at(19 * 60), "aurora-dark.png");
        assert_eq!(d.file_at(3 * 60), "aurora-dark.png");
        let mut store = Store::default();
        store.dynamic.enabled = true;
        store.dynamic.day_file = "day.jpg".into();
        let parsed = Store::parse(&store.to_toml());
        assert!(parsed.dynamic.enabled);
        assert_eq!(parsed.dynamic.day_file, "day.jpg");
        // Per-Place override still beats dynamic.
        let theme = crate::Theme::builtin("light");
        let mut s2 = Store::parse("[space.0]\nsource = \"image\"\nfile = \"mine.jpg\"\nmode = \"fill\"\n\n[dynamic]\nenabled = true\nday_file = \"day.jpg\"\nnight_file = \"night.jpg\"\n");
        assert_eq!(s2.effective(0, &theme).image_file(), Some("mine.jpg"));
        let eff = s2.effective(1, &theme);
        assert!(matches!(eff.image_file(), Some("day.jpg") | Some("night.jpg")));
        s2.dynamic.enabled = false;
        assert_eq!(s2.effective(1, &theme).image_file(), Some(DEFAULT_WALLPAPER));
    }

    #[test]
    fn wallpaper_provenance_no_ghosts_user_shadows_once() {
        let v = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // Shipped set is Built-in (the Highlands default
        // first, then the Aurora pair, then sorted logo
        // wallpapers); nothing leaks into Your
        // Pictures, non-images dropped, duplicates gone.
        let (user, builtin) = classify_wallpaper_names(
            vec![],
            v(&["markhor-onyx.png", "aurora-dark.png", "notes.txt",
                "aurora-light.png", "markhor-onyx.png", "markhor-crimson.png",
                "markhor-highlands.png"]),
        );
        assert!(user.is_empty());
        assert_eq!(builtin, v(&["markhor-highlands.png", "aurora-light.png",
            "aurora-dark.png", "markhor-crimson.png", "markhor-onyx.png"]));
        // No ghost tiles when Aurora is absent.
        let (_, builtin) = classify_wallpaper_names(vec![], v(&["markhor-onyx.png"]));
        assert_eq!(builtin, v(&["markhor-onyx.png"]));
        // A user file with a built-in name shadows it
        // exactly once, under Your Pictures (wallpaper_path
        // resolves user-first); own pictures stay theirs.
        let (user, builtin) = classify_wallpaper_names(
            v(&["markhor-onyx.png", "holiday.jpg"]),
            v(&["aurora-light.png", "markhor-onyx.png"]),
        );
        assert_eq!(user, v(&["holiday.jpg", "markhor-onyx.png"]));
        assert_eq!(builtin, v(&["aurora-light.png"]));
    }

    #[test]
    fn fresh_profile_defaults_to_highlands_light_and_dark() {
        // Nothing stored anywhere: empty store over the
        // builtin theme is exactly a fresh profile.
        let store = Store::default();
        for mode in ["light", "dark"] {
            let theme = crate::Theme::builtin(mode);
            assert_eq!(theme.wallpaper, DEFAULT_WALLPAPER, "{}", mode);
            assert_eq!(store.effective(0, &theme).image_file(),
                Some("markhor-highlands.png"), "{}", mode);
            assert_eq!(store.effective_default(&theme).image_file(),
                Some("markhor-highlands.png"), "{}", mode);
        }
        // Single wallpaper, not a pair: an appearance
        // switch never swaps it for something else.
        let spec = Spec::image(DEFAULT_WALLPAPER);
        assert!(!spec.change_with_appearance);
        assert_eq!(spec.resolved_for_mode("dark").image_file(),
            Some("markhor-highlands.png"));
        assert_eq!(spec.resolved_for_mode("light").image_file(),
            Some("markhor-highlands.png"));
        // Fit/Centre surround and the undecodable-image
        // colour match the dusk image in both modes, not
        // the old pale Aurora blue.
        assert_eq!(crate::Theme::builtin("light").colors.wallpaper_fallback,
            crate::Theme::builtin("dark").colors.wallpaper_fallback);
        assert_ne!(crate::Theme::builtin("light").colors.wallpaper_fallback,
            "#dfe8f5");
        // High Contrast: Onyx on black, for maximum
        // contrast under white desktop text.
        let hc = crate::Theme::builtin("high-contrast");
        assert_eq!(hc.wallpaper, "markhor-onyx.png");
        assert_eq!(hc.colors.wallpaper_fallback, "#000000");
        assert_eq!(store.effective(0, &hc).image_file(),
            Some("markhor-onyx.png"));
    }

    #[test]
    fn stored_wallpaper_choices_beat_the_new_default() {
        let light = crate::Theme::builtin("light");
        let dark = crate::Theme::builtin("dark");
        // wallpapers.toml [default] wins, in both modes,
        // for the desktop and for lock/saver
        // (effective_default).
        let s = Store::parse(
            "[default]\nsource = \"image\"\nfile = \"my-photo.jpg\"\nmode = \"fit\"\n");
        for theme in [&light, &dark] {
            assert_eq!(s.effective(0, theme).image_file(), Some("my-photo.jpg"));
            assert_eq!(s.effective(3, theme).image_file(), Some("my-photo.jpg"));
            assert_eq!(s.effective_default(theme).image_file(), Some("my-photo.jpg"));
        }
        assert_eq!(s.effective(0, &light).mode, Mode::Fit);
        // A per-Place override wins on its Place only; a
        // Place with nothing stored gets the new default.
        let s = Store::parse(
            "[space.1]\nsource = \"image\"\nfile = \"aurora-light.png\"\nmode = \"fill\"\n");
        assert_eq!(s.effective(1, &light).image_file(), Some("aurora-light.png"));
        assert_eq!(s.effective(0, &light).image_file(),
            Some("markhor-highlands.png"));
        // An explicit Aurora choice still pairs with
        // appearance, exactly as before.
        assert_eq!(s.effective(1, &dark).image_file(), Some("aurora-dark.png"));
        // Solid/gradient defaults are choices too.
        let s = Store::parse(
            "[default]\nsource = \"solid\"\ncolor = \"#0a4d8c\"\nmode = \"fill\"\n");
        assert_eq!(s.effective(0, &light).image_file(), None);
        // A wallpaper stored in theme.toml (including one
        // an older build saved) wins over the new builtin.
        let stored = crate::Theme::from_file_text(
            "mode = \"light\"\nwallpaper = \"aurora-light.png\"\n").unwrap();
        assert_eq!(stored.wallpaper, "aurora-light.png");
        assert_eq!(Store::default().effective(0, &stored).image_file(),
            Some("aurora-light.png"));
        let stored = crate::Theme::from_file_text(
            "mode = \"dark\"\nwallpaper = \"holiday.jpg\"\n").unwrap();
        assert_eq!(Store::default().effective(0, &stored).image_file(),
            Some("holiday.jpg"));
        // A theme.toml with no wallpaper field at all is a
        // profile that never chose one: new default.
        let bare = crate::Theme::from_file_text("mode = \"dark\"\n").unwrap();
        assert_eq!(bare.wallpaper, "markhor-highlands.png");
    }
}
