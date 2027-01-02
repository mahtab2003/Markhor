// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-search — Moonlight's brain: one query in, ranked results out.
//! Providers: applications (.desktop), calculator (a real recursive
//! descent evaluator, not eval), unit conversion, files (a bounded
//! walk of the home directory, by name AND by text content),
//! dictionary definitions, and system actions (lock, sleep, empty
//! trash, appearance, Do Not Disturb, screenshot, settings).
//! Pure and unit-tested; the UI lives in markhor-launcher's
//! Moonlight mode, which also executes the action results.

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ResultItem {
    pub kind: String, // "app" | "calc" | "convert" | "file" | "define" | "action" | "clipboard"
    pub title: String,
    pub subtitle: String,
    /// What to do on activation: for apps, the argv joined with
    /// U+001F separators; for files, an absolute path; empty for
    /// informational results.
    pub action: String,
}

// --- Calculator --------------------------------------------------------------

/// Moonlight calculator gate: a real expression (at least 3 chars
/// with an operator) evaluated by the shared engine in
/// markhor_core::calc — the same code markhor-calculator runs, so Moonlight
/// and the Calculator app always agree.
pub fn calculate(expr: &str) -> Option<f64> {
    let expr = expr.trim();
    // "15% of 200" / "15 percent of 200" (Spotlight-style).
    let lower = expr.to_lowercase();
    for sep in ["% of ", " percent of "] {
        if let Some((a, b)) = lower.split_once(sep) {
            let pct: f64 = a.trim().parse().ok()?;
            let base = markhor_core::calc::calculate(b.trim())?;
            return Some(pct / 100.0 * base);
        }
    }
    if expr.len() < 3 || !expr.chars().any(|c| "+-*/%^".contains(c)) {
        // Bare function calls ("sqrt(2)", "log(100)") are calc too.
        let fns = ["sqrt(", "sin(", "cos(", "tan(", "log(", "ln(", "abs(", "exp("];
        if !fns.iter().any(|f| lower.starts_with(f)) {
            return None;
        }
    }
    markhor_core::calc::calculate(expr)
}

pub fn format_number(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        let s = format!("{:.6}", v);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

// --- Unit conversion -----------------------------------------------------------

/// (unit, kind, factor to the kind's base unit). Temperature is special.
const UNITS: &[(&str, &str, f64)] = &[
    ("mm", "length", 0.001),
    ("cm", "length", 0.01),
    ("m", "length", 1.0),
    ("km", "length", 1000.0),
    ("in", "length", 0.0254),
    ("ft", "length", 0.3048),
    ("yd", "length", 0.9144),
    ("mi", "length", 1609.344),
    ("g", "weight", 1.0),
    ("kg", "weight", 1000.0),
    ("lb", "weight", 453.59237),
    ("oz", "weight", 28.349523125),
    ("ml", "volume", 1.0),
    ("l", "volume", 1000.0),
    ("gal", "volume", 3785.411784),
    ("kb", "data", 1e3),
    ("mb", "data", 1e6),
    ("gb", "data", 1e9),
    ("tb", "data", 1e12),
    ("kib", "data", 1024.0),
    ("mib", "data", 1048576.0),
    ("gib", "data", 1073741824.0),
    ("s", "time", 1.0),
    ("min", "time", 60.0),
    ("h", "time", 3600.0),
    ("mph", "speed", 0.44704),
    ("kmh", "speed", 1000.0 / 3600.0),
    ("ms", "speed", 1.0),
    ("sqm", "area", 1.0),
    ("sqft", "area", 0.09290304),
    ("acre", "area", 4046.8564224),
    ("ha", "area", 10000.0),
    ("j", "energy", 1.0),
    ("kj", "energy", 1000.0),
    ("cal", "energy", 4.184),
    ("kcal", "energy", 4184.0),
    ("kwh", "energy", 3600000.0),
    ("w", "power", 1.0),
    ("kw", "power", 1000.0),
    ("hp", "power", 745.699872),
];

/// Long-form unit names -> canonical UNITS key (temperature
/// included). "5 feet to metres" and "72 fahrenheit in celsius"
/// work, not only the abbreviations.
fn unit_alias(u: &str) -> &str {
    match u {
        "millimetre" | "millimetres" | "millimeter" | "millimeters" => "mm",
        "centimetre" | "centimetres" | "centimeter" | "centimeters" => "cm",
        "metre" | "metres" | "meter" | "meters" => "m",
        "kilometre" | "kilometres" | "kilometer" | "kilometers" => "km",
        "inch" | "inches" => "in",
        "foot" | "feet" => "ft",
        "yard" | "yards" => "yd",
        "mile" | "miles" => "mi",
        "gram" | "grams" => "g",
        "kilogram" | "kilograms" | "kilo" | "kilos" => "kg",
        "pound" | "pounds" | "lbs" => "lb",
        "ounce" | "ounces" => "oz",
        "millilitre" | "millilitres" | "milliliter" | "milliliters" => "ml",
        "litre" | "litres" | "liter" | "liters" => "l",
        "gallon" | "gallons" => "gal",
        "second" | "seconds" | "sec" | "secs" => "s",
        "minute" | "minutes" | "mins" => "min",
        "hour" | "hours" | "hr" | "hrs" => "h",
        "celsius" | "centigrade" => "c",
        "fahrenheit" => "f",
        "kelvin" => "k",
        "km/h" | "kph" => "kmh",
        "m/s" => "ms",
        "acres" => "acre",
        "hectare" | "hectares" => "ha",
        "joule" | "joules" => "j",
        "calorie" | "calories" => "cal",
        "watt" | "watts" => "w",
        "kilowatt" | "kilowatts" => "kw",
        other => other,
    }
}

fn convert_temperature(v: f64, from: &str, to: &str) -> Option<f64> {
    let celsius = match from {
        "c" => v,
        "f" => (v - 32.0) * 5.0 / 9.0,
        "k" => v - 273.15,
        _ => return None,
    };
    Some(match to {
        "c" => celsius,
        "f" => celsius * 9.0 / 5.0 + 32.0,
        "k" => celsius + 273.15,
        _ => return None,
    })
}

/// Parse "10 km to mi" / "72 f to c" style queries.
pub fn convert(query: &str) -> Option<(f64, String, f64, String)> {
    let q = query.trim().to_lowercase();
    let (lhs, rhs) = q.split_once(" to ").or_else(|| q.split_once(" in "))?;
    let mut parts = lhs.split_whitespace();
    let value: f64 = parts.next()?.parse().ok()?;
    let from = unit_alias(parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let to = unit_alias(rhs.trim());
    if ["c", "f", "k"].contains(&from) && ["c", "f", "k"].contains(&to) {
        return convert_temperature(value, from, to).map(|r| (value, from.to_string(), r, to.to_string()));
    }
    let fu = UNITS.iter().find(|(n, _, _)| *n == from)?;
    let tu = UNITS.iter().find(|(n, _, _)| *n == to)?;
    if fu.1 != tu.1 {
        return None;
    }
    Some((value, from.to_string(), value * fu.2 / tu.2, to.to_string()))
}

// --- Files ---------------------------------------------------------------------

/// Match quality for ranking (2026-12-20 audit S6-020: "ma"
/// ranked ImageMagick before Maps because results were in
/// scan order). Lower is better: 0 exact, 1 prefix, 2 a word
/// inside the name starts with the query, 3 plain substring.
/// None = no match. Ties break on shorter name, then
/// alphabetically, so ranking is deterministic.
pub fn match_rank(name: &str, ql: &str) -> Option<(u8, usize, String)> {
    let n = name.to_lowercase();
    // R163 multi-term: every term must appear, in any
    // order ("report 2026" finds "2026 report.pdf").
    let terms: Vec<&str> = ql.split_whitespace().collect();
    if terms.is_empty() || !terms.iter().all(|t| n.contains(t)) {
        return None;
    }
    let words: Vec<&str> = n.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty()).collect();
    let class = if n == ql {
        0
    } else if n.starts_with(ql) {
        1
    } else if terms.iter().all(|t| words.iter().any(|w| w.starts_with(t))) {
        2
    } else {
        3
    };
    Some((class, n.chars().count(), n))
}

/// Bounded filename search under `base` (skips hidden dirs and
/// common build/cache dirs; hidden FILES in visible dirs are
/// excluded too — audit cross-note). Case-insensitive
/// substring match, ranked by match_rank (S6-020): the walk
/// collects well past `limit` before ranking, so a prefix hit
/// found late still beats an early substring hit.
pub fn search_files(base: &std::path::Path, query: &str, limit: usize) -> Vec<std::path::PathBuf> {
    search_files_deadline(base, query, limit, None).0
}

/// §5.3/§6.1: the file walk is cancellable by deadline —
/// Moonlight's first results must land < 50 ms and typing
/// must never block on a home-directory scan. Returns
/// (hits, truncated): truncated means the deadline cut the
/// walk, stated honestly instead of pretending completeness.
pub fn search_files_deadline(
    base: &std::path::Path,
    query: &str,
    limit: usize,
    deadline: Option<std::time::Instant>,
) -> (Vec<std::path::PathBuf>, bool) {
    let q = query.to_lowercase();
    let mut out: Vec<std::path::PathBuf> = Vec::new();
    let mut stack = vec![base.to_path_buf()];
    let mut visited = 0usize;
    let mut truncated = false;
    while let Some(dir) = stack.pop() {
        if out.len() >= 500 || visited > 20000 {
            // R24: cap cut the walk — say so (search_tree
            // already did; this path claimed completeness).
            truncated = true;
            break;
        }
        if let Some(d) = deadline {
            if std::time::Instant::now() >= d {
                truncated = true;
                break;
            }
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            visited += 1;
            // R24: one huge directory must not blow the
            // deadline — check inside the entry loop too.
            if visited % 1024 == 0 {
                if visited > 20000
                    || deadline.map(|d| std::time::Instant::now() >= d).unwrap_or(false)
                {
                    truncated = true;
                    break;
                }
            }
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir {
                if !name.starts_with('.') && !["target", "node_modules", ".git"].contains(&name.as_str()) {
                    stack.push(path);
                }
            } else if !name.starts_with('.') && match_rank(&name, &q).is_some() {
                out.push(path);
            }
        }
    }
    // R173: cached keys — the comparator recomputed
    // match_rank (allocating) O(n log n) times.
    out.sort_by_cached_key(|p| {
        (match_rank(&p.file_name().unwrap_or_default().to_string_lossy(), &q)
            .unwrap_or((9, 0, String::new())), p.clone())
    });
    out.truncate(limit);
    (out, truncated)
}

/// Minder recursive search (owner verdict 2026-12-30 #16):
/// like search_files_deadline but FOLDERS match too (the old
/// walk only ever matched files, so a folder whose name
/// matched the query never appeared and could not be opened
/// from results), and hidden entries follow the caller's
/// show-hidden setting instead of being unconditionally
/// excluded. Symlinks are not descended (cycle safety);
/// build/cache dirs are skipped unless hidden files are
/// shown AND the dir is not a known build dir. Ranked by
/// match_rank, folders first within a rank. Returns
/// (hits, truncated-by-deadline-or-cap).
pub fn search_tree(
    base: &std::path::Path,
    query: &str,
    limit: usize,
    show_hidden: bool,
    deadline: Option<std::time::Instant>,
) -> (Vec<std::path::PathBuf>, bool) {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (Vec::new(), false);
    }
    let mut out: Vec<std::path::PathBuf> = Vec::new();
    let mut stack = vec![base.to_path_buf()];
    let mut visited = 0usize;
    let mut truncated = false;
    while let Some(dir) = stack.pop() {
        if out.len() >= 1000 || visited > 60000 {
            truncated = true;
            break;
        }
        if let Some(d) = deadline {
            if std::time::Instant::now() >= d {
                truncated = true;
                break;
            }
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            visited += 1;
            let name = entry.file_name().to_string_lossy().to_string();
            let hidden = name.starts_with('.') && name.len() > 1;
            if hidden && !show_hidden {
                continue;
            }
            let path = entry.path();
            let ft = entry.file_type().ok();
            let is_dir = ft.map(|t| t.is_dir()).unwrap_or(false);
            let is_symlink = ft.map(|t| t.is_symlink()).unwrap_or(false);
            if match_rank(&name, &q).is_some() {
                out.push(path.clone());
            }
            if is_dir && !is_symlink
                && !["target", "node_modules", ".git"].contains(&name.as_str())
            {
                stack.push(path);
            }
        }
    }
    // R173: cached keys — comparator also called
    // Path::is_dir() (a stat syscall) per comparison.
    out.sort_by_cached_key(|p| {
        (match_rank(&p.file_name().unwrap_or_default().to_string_lossy(), &q)
            .unwrap_or((9, 0, String::new())),
         std::cmp::Reverse(p.is_dir()), p.clone())
    });
    if out.len() > limit {
        truncated = true;
    }
    out.truncate(limit);
    (out, truncated)
}

/// Notes search (2026-12-20 audit S6-016): notes are Markdown
/// under ~/.local/share/markhor/notes (folders = subdirs,
/// dot-dirs are app state). Match the file/title name OR the
/// note CONTENT (bounded read), name hits first. Returns
/// (path, content_snippet) — the snippet is the matching line
/// trimmed, empty for a pure name hit, so Moonlight can show
/// why a content hit matched. Recently Deleted (a dot-dir in
/// the store, or a "trash" folder) is never surfaced.
pub fn search_notes(base: &std::path::Path, query: &str, limit: usize) -> Vec<(std::path::PathBuf, String)> {
    let ql = query.to_lowercase();
    let mut name_hits: Vec<(std::path::PathBuf, String)> = Vec::new();
    let mut body_hits: Vec<(std::path::PathBuf, String)> = Vec::new();
    let mut stack = vec![base.to_path_buf()];
    let mut visited = 0usize;
    while let Some(dir) = stack.pop() {
        if visited > 5000 {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            visited += 1;
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                if !name.starts_with('.') && !name.eq_ignore_ascii_case("trash") {
                    stack.push(path);
                }
                continue;
            }
            if name.starts_with('.') || !(name.ends_with(".md") || name.ends_with(".txt")) {
                continue;
            }
            if name.to_lowercase().contains(&ql) {
                name_hits.push((path, String::new()));
                continue;
            }
            // Bounded content read: a note is text; 256 KiB is
            // far past any real note and caps a pathological file.
            let Ok(bytes) = std::fs::read(&path) else { continue };
            let text = String::from_utf8_lossy(&bytes[..bytes.len().min(256 * 1024)]);
            if let Some(line) = text.lines().find(|l| l.to_lowercase().contains(&ql)) {
                let line = line.trim().trim_start_matches('#').trim();
                let snippet: String = line.chars().take(80).collect();
                body_hits.push((path, snippet));
            }
        }
    }
    name_hits.sort();
    body_hits.sort();
    name_hits.extend(body_hits);
    name_hits.truncate(limit);
    name_hits
}

/// Moonlight contacts match (v0.0.98): every contact in the
/// store is scanned, in store order, matched
/// case-insensitively (`ql` is the lowercased query). The
/// store's real schema (markhor-contacts) is first/last plus
/// legacy name/phone/email mirrors that save_store keeps
/// in sync; a record carrying only first/last (or only a
/// phones[] entry) must still be found and titled, so the
/// joined first+last name is matched alongside the legacy
/// name and the first phones[] entry backs the subtitle.
fn search_contacts(arr: &[serde_json::Value], ql: &str) -> Vec<ResultItem> {
    let mut out = Vec::new();
    for c in arr {
        let g = |k: &str| c.get(k).and_then(|n| n.as_str()).unwrap_or("");
        let joined = format!("{} {}", g("first"), g("last")).trim().to_string();
        let legacy = g("name");
        // "(no name)" is what save_store writes for a nameless
        // contact; it is a placeholder, not a searchable name.
        let title = if !legacy.is_empty() && legacy != "(no name)" {
            legacy.to_string()
        } else {
            joined.clone()
        };
        if title.is_empty() {
            continue;
        }
        if match_rank(&title, ql).is_some() || match_rank(&joined, ql).is_some() {
            let phone = if !g("phone").is_empty() {
                g("phone").to_string()
            } else {
                c.get("phones")
                    .and_then(|p| p.as_array())
                    .and_then(|a| a.first())
                    .and_then(|p| p.as_str())
                    .unwrap_or("")
                    .to_string()
            };
            out.push(ResultItem {
                kind: "app".into(),
                title,
                subtitle: if phone.is_empty() {
                    "Contacts".into()
                } else {
                    format!("Contacts · {}", phone)
                },
                action: "markhor-contacts".into(),
            });
        }
    }
    out
}

// --- File content search -------------------------------------------------------

/// Extensions Moonlight reads for content search. Bounded hard:
/// <=512 KiB per file, <=4000 files visited, <=200 content reads,
/// hidden/build dirs skipped, NUL byte = binary = skipped. This
/// is a live bounded scan, not an index daemon — stated honestly
/// in docs/MAC-RESEMBLANCE.md; on a huge home it favours recent
/// stack order and caps rather than hanging the query.
const CONTENT_EXTS: &[&str] = &[
    "txt", "md", "markdown", "rs", "py", "js", "ts", "json", "toml", "yaml", "yml",
    "html", "css", "csv", "log", "sh", "c", "h", "cpp", "java", "go", "rb", "php",
    "xml", "ini", "cfg", "conf", "tex", "org", "rst",
];

pub fn search_content(base: &std::path::Path, query: &str, limit: usize) -> Vec<(std::path::PathBuf, String)> {
    let ql = query.to_lowercase();
    if ql.len() < 3 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut stack = vec![base.to_path_buf()];
    let (mut visited, mut reads) = (0usize, 0usize);
    while let Some(dir) = stack.pop() {
        if visited > 4000 || reads >= 200 || out.len() >= limit {
            break;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            visited += 1;
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                if !name.starts_with('.') && !["target", "node_modules", ".git"].contains(&name.as_str()) {
                    stack.push(path);
                }
                continue;
            }
            if name.starts_with('.') {
                continue;
            }
            let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !CONTENT_EXTS.contains(&ext.as_str()) {
                continue;
            }
            if entry.metadata().map(|m| m.len()).unwrap_or(u64::MAX) > 512 * 1024 {
                continue;
            }
            reads += 1;
            let Ok(bytes) = std::fs::read(&path) else { continue };
            if bytes.iter().take(4096).any(|b| *b == 0) {
                continue;
            }
            let text = String::from_utf8_lossy(&bytes);
            if let Some(line) = text.lines().find(|l| l.to_lowercase().contains(&ql)) {
                let snippet: String = line.trim().chars().take(80).collect();
                out.push((path, snippet));
                if out.len() >= limit {
                    break;
                }
            }
        }
    }
    out
}

// --- Dictionary ------------------------------------------------------------------

const DICTIONARY: &str = include_str!("dictionary.tsv");

fn dictionary_lookup(word: &str, extra: &str) -> Option<String> {
    // User entries (extra) win over the built-in lexicon.
    for src in [extra, DICTIONARY] {
        for line in src.lines() {
            if line.starts_with('#') {
                continue;
            }
            if let Some((w, def)) = line.split_once('\t') {
                if w.trim().eq_ignore_ascii_case(word) {
                    return Some(def.trim().to_string());
                }
            }
        }
    }
    None
}

/// "define serendipity", "serendipity definition", or a bare
/// single word present in the dictionary. Returns (word, def).
pub fn define(query: &str, home: &std::path::Path) -> Option<(String, String)> {
    let q = query.trim().to_lowercase();
    let word = if let Some(w) = q.strip_prefix("define ") {
        w.trim()
    } else if let Some(w) = q.strip_suffix(" definition") {
        w.trim()
    } else if !q.contains(char::is_whitespace) && q.chars().all(|c| c.is_alphabetic() || c == '-') {
        q.as_str()
    } else {
        return None;
    };
    if word.len() < 3 {
        return None;
    }
    let extra = std::fs::read_to_string(home.join(".local/share/markhor/dictionary.tsv")).unwrap_or_default();
    dictionary_lookup(word, &extra).map(|d| (word.to_string(), d))
}

// --- System actions ---------------------------------------------------------------

/// (id, title, subtitle, keywords). Activation is executed by
/// markhor-launcher (kind == "action", action == id); every id
/// maps to a real Markhor mechanism there, none is decorative.
pub const ACTIONS: &[(&str, &str, &str, &str)] = &[
    ("lock", "Lock Screen", "Action · markhor-lock", "lock screen secure"),
    ("sleep", "Sleep", "Action · suspend this computer", "sleep suspend standby"),
    ("empty-trash", "Empty Trash", "Action · permanently delete trashed items", "empty trash bin delete"),
    ("dark-mode", "Dark Mode", "Action · switch appearance", "dark mode appearance night"),
    ("light-mode", "Light Mode", "Action · switch appearance", "light mode appearance day"),
    ("dnd", "Do Not Disturb", "Action · toggle notification silencing", "do not disturb dnd focus silence notifications"),
    ("screenshot", "Take Screenshot", "Action · markhor-screenshot", "screenshot capture screen picture"),
    ("settings", "Open Settings", "Action · Markhor Settings", "settings preferences system"),
    ("mission-deck", "Mission Deck", "Action · show all windows", "mission deck control windows overview expose"),
];

pub fn search_actions(query: &str) -> Vec<ResultItem> {
    let ql = query.trim().to_lowercase();
    if ql.len() < 3 {
        return Vec::new();
    }
    ACTIONS
        .iter()
        .filter(|(_, title, _, kw)| {
            title.to_lowercase().contains(&ql)
                || kw.split_whitespace().any(|w| w.starts_with(&ql))
                || ql.split_whitespace().all(|w| kw.contains(w) || title.to_lowercase().contains(w))
        })
        .map(|(id, title, sub, _)| ResultItem {
            kind: "action".into(),
            title: title.to_string(),
            subtitle: sub.to_string(),
            action: id.to_string(),
        })
        .collect()
}


/// §6.1 Spotlight Settings group: settings pages are
/// first-class results deep-linking via
/// `markhor-settings --page <id>` (the same route the Dock
/// and panel already use). Ids are the Settings crate's
/// page ids; titles/keywords are search surface only.
pub const SETTINGS_PAGES: &[(&str, &str, &str)] = &[
    ("appearance", "Appearance", "dark light accent theme highlight"),
    ("wallpaper", "Wallpaper", "background desktop picture"),
    ("desktop-dock", "Desktop & Dock", "dock magnification autohide minimise genie"),
    ("panel-items", "Menu Bar", "panel clock status items"),
    ("notifications", "Notifications", "banners alerts notice center"),
    ("focus", "Focus", "do not disturb dnd schedule"),
    ("network", "Wi-Fi", "wifi wireless network internet"),
    ("bluetooth", "Bluetooth", "pairing devices"),
    ("sound", "Sound", "volume output input speakers microphone"),
    ("battery", "Battery", "power charge energy"),
    ("displays", "Displays", "monitor resolution brightness scale"),
    ("keyboard", "Keyboard", "shortcuts typing"),
    ("mouse", "Mouse & Trackpad", "pointer scroll speed"),
    ("accessibility", "Accessibility", "reduce motion contrast zoom voice"),
    ("privacy", "Privacy & Security", "permissions lock"),
    ("users", "Users", "accounts login"),
    ("general", "General", "about software update storage"),
];

pub fn search_settings(query: &str) -> Vec<ResultItem> {
    let ql = query.trim().to_lowercase();
    if ql.len() < 2 {
        return Vec::new();
    }
    let mut ranked: Vec<((u8, usize, String), &(&str, &str, &str))> = SETTINGS_PAGES
        .iter()
        .filter_map(|page| {
            match_rank(page.1, &ql)
                .or_else(|| page.2.split_whitespace()
                    .any(|w| w.starts_with(&ql))
                    .then_some((3, 0, page.1.to_lowercase())))
                .map(|r| (r, page))
        })
        .collect();
    ranked.sort_by(|a, b| a.0.cmp(&b.0));
    ranked.into_iter().take(3).map(|(_, (id, title, _))| ResultItem {
        kind: "settings".into(),
        title: title.to_string(),
        subtitle: "Settings".into(),
        action: format!("settings:{}", id),
    }).collect()
}

// --- Web search ------------------------------------------------------------------

/// Percent-encode a query for a search URL (RFC 3986
/// unreserved set passes through; space is %20, never +,
/// so a literal + in the query survives the round trip).
pub fn url_encode(q: &str) -> String {
    let mut out = String::new();
    for b in q.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// Spotlight's web fallback: always offered for a real
/// query (ranked last, so local hits win), opening the
/// default browser via xdg-open in the launcher. No
/// network request is made by search itself.
pub fn web_result(query: &str) -> Option<ResultItem> {
    let q = query.trim();
    if q.chars().count() < 3 {
        return None;
    }
    Some(ResultItem {
        kind: "web".into(),
        title: format!("Search the web for \"{}\"", q),
        subtitle: "Web \u{b7} DuckDuckGo".into(),
        action: format!("https://duckduckgo.com/?q={}", url_encode(q)),
    })
}

// --- Combined search -------------------------------------------------------------

pub fn search(query: &str, apps: &[markhor_core::apps::AppEntry], home: &std::path::Path) -> Vec<ResultItem> {
    search_deadline(query, apps, home, None).0
}

/// Deadline-bounded combined search (§6.1): cheap providers
/// (calc, actions, settings, apps) always run; the file
/// walk honours the deadline and reports truncation.
pub fn search_deadline(
    query: &str,
    apps: &[markhor_core::apps::AppEntry],
    home: &std::path::Path,
    deadline: Option<std::time::Instant>,
) -> (Vec<ResultItem>, bool) {
    let q = query.trim();
    let mut out = Vec::new();
    if q.is_empty() {
        return (out, false);
    }
    // Moonlight category toggles (search.toml, Settings → Moonlight;
    // v0.0.9): read live per query so flips apply without a restart.
    let toggles = markhor_core::read_toml_json(&markhor_core::config_file("search.toml"));
    let on = |k: &str| toggles.get(k).and_then(|v| v.as_bool()).unwrap_or(true);
    let (want_apps, want_files, want_calc) = (on("apps"), on("files"), on("calculator"));
    let (want_define, want_actions) = (on("dictionary"), on("actions"));
    let want_clipboard = on("clipboard");
    if want_calc {
        if let Some(v) = calculate(q) {
            out.push(ResultItem {
                kind: "calc".into(),
                title: format!("= {}", format_number(v)),
                subtitle: q.to_string(),
                action: String::new(),
            });
        }
        if let Some((v, from, r, to)) = convert(q) {
            out.push(ResultItem {
                kind: "convert".into(),
                title: format!("{} {} = {} {}", format_number(v), from, format_number(r), to),
                subtitle: "Unit conversion".into(),
                action: String::new(),
            });
        }
    }
    let ql = q.to_lowercase();
    // Top-hit ranking: an exact/prefix app match outranks
    // dictionary/action/settings noise (typing "clock"
    // must put Clock first, not its definition); weaker
    // app matches keep the grouped order below.
    let ranked_apps: Vec<((u8, usize, String), &markhor_core::apps::AppEntry)> = if want_apps {
        let mut r: Vec<_> = apps.iter()
            .filter_map(|a| match_rank(&a.name, &ql).map(|rk| (rk, a))).collect();
        r.sort_by(|a, b| a.0.cmp(&b.0));
        r
    } else { Vec::new() };
    let app_is_top = ranked_apps.first().map(|(r, _)| r.0 <= 1).unwrap_or(false);
    let mut mid: Vec<ResultItem> = Vec::new();
    if want_define {
        if let Some((word, def)) = define(q, home) {
            mid.push(ResultItem {
                kind: "define".into(),
                title: word,
                subtitle: def,
                action: String::new(),
            });
        }
    }
    if want_actions {
        mid.extend(search_actions(q).into_iter().take(3));
    }
    // §6.1 Settings group (deep-links to the page).
    mid.extend(search_settings(q));
    if !app_is_top {
        out.extend(mid.drain(..));
    }
    // Batch 10 local clipboard history. Explicit queries
    // ("clipboard", "clip …", "paste …") list recent
    // entries; other queries match entry text. Activation
    // copies the entry back (launcher kind == "clipboard").
    // History recording itself is privacy-gated in
    // clipboard.toml; this only reads what was recorded.
    if want_clipboard {
        let explicit = ql == "clipboard" || ql == "paste"
            || ql.starts_with("clipboard ")
            || ql.starts_with("clip ")
            || ql.starts_with("paste ");
        let needle = if explicit {
            ql.trim_start_matches("clipboard")
                .trim_start_matches("clip")
                .trim_start_matches("paste")
                .trim()
        } else {
            ql.as_str()
        };
        if explicit || q.len() >= 3 {
            let history = markhor_core::clipboard::History::load();
            for entry in history.search(needle, if explicit { 8 } else { 3 }) {
                out.push(ResultItem {
                    kind: "clipboard".into(),
                    title: markhor_core::clipboard::preview(&entry.text, 72),
                    subtitle: "Clipboard history · Enter copies".into(),
                    action: entry.text.clone(),
                });
            }
        }
    }
    if want_apps {
        // S6-020: rank ALL matching apps (exact/prefix/word/
        // substring), never scan order; cap apps at 6 on their
        // own (a calc result used to eat an app slot).
        for (_, app) in ranked_apps.into_iter().take(6) {
            out.push(ResultItem {
                kind: "app".into(),
                title: app.name.clone(),
                subtitle: "Application".into(),
                // v0.0.12 item N3: the action carries the .desktop id;
                // the launcher resolves it back to the full entry and
                // launches THAT (field codes, Terminal=, TryExec=).
                action: format!("appid:{}", app.id),
            });
        }
    }
    out.extend(mid);
    if q.len() >= 2 && want_files {
        // Notes live under ~/.local/share (a hidden path the
        // general walk skips); index the notes store explicitly so
        // Moonlight finds notes by their file/title name.
        let notes_dir = home.join(".local/share/markhor/notes");
        if notes_dir.is_dir() {
            for (path, snippet) in search_notes(&notes_dir, q, 3) {
                out.push(ResultItem {
                    kind: "file".into(),
                    title: path.file_stem().unwrap_or_default().to_string_lossy().to_string(),
                    subtitle: if snippet.is_empty() {
                        "Notes".into()
                    } else {
                        format!("Notes · {}", snippet)
                    },
                    action: path.to_string_lossy().to_string(),
                });
            }
        }
        // Contacts (v0.0.10): names from the Contacts store;
        // activation opens the Contacts app. v0.0.98: scan
        // EVERY contact (was .take(50) before the filter, so
        // a contact past the 50th was never found) and match
        // case-insensitively (was the raw query against the
        // lowercased name, so a capitalised query missed).
        let contacts_path = home.join(".local/share/markhor/contacts.json");
        if let Ok(text) = std::fs::read_to_string(&contacts_path) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(arr) = v.get("contacts").and_then(|c| c.as_array()) {
                    out.extend(search_contacts(arr, &ql));
                }
            }
        }
        let (named, truncated) = search_files_deadline(home, q, 5, deadline);
        let named_paths: Vec<String> = named.iter().map(|p| p.to_string_lossy().to_string()).collect();
        for path in named {
            out.push(ResultItem {
                kind: "file".into(),
                title: path.file_name().unwrap_or_default().to_string_lossy().to_string(),
                subtitle: path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                action: path.to_string_lossy().to_string(),
            });
        }
        // Content hits (bounded scan) after name hits, deduped.
        // Skipped when the deadline already cut the name walk:
        // first results on time beat complete results late.
        let content = if truncated { Vec::new() } else { search_content(home, q, 4) };
        for (path, snippet) in content {
            let ps = path.to_string_lossy().to_string();
            if named_paths.contains(&ps) {
                continue;
            }
            out.push(ResultItem {
                kind: "file".into(),
                title: path.file_name().unwrap_or_default().to_string_lossy().to_string(),
                subtitle: format!("Contents · {}", snippet),
                action: ps,
            });
        }
        if on("web") {
            if let Some(w) = web_result(q) { out.push(w); }
        }
        return (out, truncated);
    }
    if on("web") {
        if let Some(w) = web_result(q) { out.push(w); }
    }
    (out, false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calc_basics() {
        assert_eq!(calculate("2+3*4"), Some(14.0));
        assert_eq!(calculate("(2+3)*4"), Some(20.0));
        assert_eq!(calculate("2^10"), Some(1024.0));
        assert_eq!(calculate("10/4"), Some(2.5));
        assert_eq!(calculate("-3+5"), Some(2.0));
        assert_eq!(calculate("1/0"), None);
        assert_eq!(calculate("hello"), None);
        assert_eq!(calculate("42"), None); // no operator: not a calc query
        assert_eq!(calculate("2+"), None);
        assert_eq!(calculate("2+a"), None);
    }

    #[test]
    fn conversions() {
        let (_, _, r, _) = convert("10 km to mi").unwrap();
        assert!((r - 6.21371).abs() < 0.001);
        let (_, _, r, _) = convert("100 c to f").unwrap();
        assert_eq!(r, 212.0);
        let (_, _, r, _) = convert("1 h to min").unwrap();
        assert_eq!(r, 60.0);
        assert!(convert("10 km to kg").is_none());
        assert!(convert("ten km to mi").is_none());
    }

    #[test]
    fn file_search_finds() {
        let dir = std::env::temp_dir().join("markhor-search-test");
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("Moonlight Notes.txt"), b"x").unwrap();
        let hits = search_files(&dir, "moonlight", 5);
        assert_eq!(hits.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn ranking_prefix_beats_substring() {
        // S6-020: "ma" must put Maps/Markhor Store before ImageMagick.
        let mut names = vec!["ImageMagick", "Markhor Store", "Maps", "Ma", "Disk Manager"];
        names.sort_by_key(|n| match_rank(n, "ma").unwrap());
        assert_eq!(names, vec!["Ma", "Maps", "Markhor Store", "Disk Manager", "ImageMagick"]);
        assert!(match_rank("Clock", "ma").is_none());
        // R163 multi-term, any order.
        assert!(match_rank("2026 report.pdf", "report 2026").is_some());
        assert!(match_rank("2026 report.pdf", "report 2027").is_none());
        assert_eq!(match_rank("2026 report.pdf", "rep 2026").unwrap().0, 2);
    }

    #[test]
    fn notes_content_search() {
        // S6-016: a word only in the note body must be found,
        // name hits first, trash/dot-dirs never.
        let dir = std::env::temp_dir().join(format!("markhor-notes-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Work")).unwrap();
        std::fs::create_dir_all(dir.join(".trash")).unwrap();
        std::fs::write(dir.join("zebra-ideas.md"), "# Ideas\nthe secretcontentword lives here\n").unwrap();
        std::fs::write(dir.join("Work/secretcontentword-plan.md"), "plain").unwrap();
        std::fs::write(dir.join(".trash/gone.md"), "secretcontentword").unwrap();
        let hits = search_notes(&dir, "secretcontentword", 5);
        assert_eq!(hits.len(), 2, "{hits:?}");
        assert!(hits[0].0.ends_with("secretcontentword-plan.md")); // name first
        assert!(hits[1].0.ends_with("zebra-ideas.md"));
        assert!(hits[1].1.contains("secretcontentword"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn percent_of_and_bare_function_calc() {
        assert_eq!(calculate("15% of 200"), Some(30.0));
        assert_eq!(calculate("20 percent of 50"), Some(10.0));
        assert_eq!(calculate("sqrt(144)"), Some(12.0));
    }

    #[test]
    fn unit_aliases_and_in_separator() {
        let (_, from, r, to) = convert("5 feet to metres").unwrap();
        assert_eq!((from.as_str(), to.as_str()), ("ft", "m"));
        assert!((r - 1.524).abs() < 0.001);
        let (_, _, r, _) = convert("72 fahrenheit in celsius").unwrap();
        assert!((r - 22.222).abs() < 0.01);
        let (_, _, r, _) = convert("60 mph to kmh").unwrap();
        assert!((r - 96.56).abs() < 0.1);
    }

    #[test]
    fn content_search_finds_body_text() {
        let dir = std::env::temp_dir().join(format!("markhor-content-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("sub/report.txt"), "line one\nthe quixoticneedle is here\n").unwrap();
        std::fs::write(dir.join("blob.bin"), b"quixoticneedle\0binary").unwrap();
        std::fs::write(dir.join(".hidden.txt"), "quixoticneedle").unwrap();
        let hits = search_content(&dir, "quixoticneedle", 4);
        assert_eq!(hits.len(), 1, "{hits:?}");
        assert!(hits[0].1.contains("quixoticneedle"));
        assert!(search_content(&dir, "qu", 4).is_empty()); // <3 chars: no scan
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dictionary_builtin_user_override_and_forms() {
        let dir = std::env::temp_dir().join(format!("markhor-dict-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join(".local/share/markhor")).unwrap();
        let (w, d) = define("define serendipity", &dir).unwrap();
        assert_eq!(w, "serendipity");
        assert!(d.contains("by chance"));
        assert!(define("ephemeral definition", &dir).is_some());
        assert!(define("serendipity", &dir).is_some());
        assert!(define("define zzznotaword", &dir).is_none());
        assert!(define("two words here", &dir).is_none());
        std::fs::write(dir.join(".local/share/markhor/dictionary.tsv"),
                       "serendipity\tcustom user definition\nflurbo\ta made-up test word\n").unwrap();
        assert_eq!(define("serendipity", &dir).unwrap().1, "custom user definition");
        assert!(define("define flurbo", &dir).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn actions_match_by_title_and_keyword() {
        assert!(search_actions("lock").iter().any(|r| r.action == "lock"));
        assert!(search_actions("empty trash").iter().any(|r| r.action == "empty-trash"));
        assert!(search_actions("dark").iter().any(|r| r.action == "dark-mode"));
        assert!(search_actions("zz").is_empty());
        assert!(search_actions("zzzznope").is_empty());
    }

    #[test]
    fn contacts_past_fifty_and_case_insensitive() {
        // v0.0.98: the old scan stopped at the 50th contact
        // before filtering and matched the raw query against
        // the lowercased name. Seed 60 contacts with the
        // target last (position 61), stored first/last-only
        // with a phones[] entry (no legacy name/phone), and
        // find it with a capitalised query.
        let mut arr: Vec<serde_json::Value> = (1..=60)
            .map(|i| serde_json::json!({"name": format!("Filler Person {:02}", i),
                                        "phone": "000"}))
            .collect();
        arr.push(serde_json::json!({"first": "Zqxwtarget", "last": "Person",
                                     "phones": ["555-0198"]}));
        let hits = search_contacts(&arr, &"ZQXWTARGET".to_lowercase());
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Zqxwtarget Person");
        assert_eq!(hits[0].subtitle, "Contacts · 555-0198");
        assert_eq!(hits[0].action, "markhor-contacts");
        // Every filler is reachable too, in store order.
        let all = search_contacts(&arr, "person");
        assert_eq!(all.len(), 61);
        assert_eq!(all[60].title, "Zqxwtarget Person");
        // A nameless placeholder record never matches.
        let none = search_contacts(
            &[serde_json::json!({"name": "(no name)", "first": "", "last": ""})],
            "no name",
        );
        assert!(none.is_empty());
    }

    #[test]
    fn settings_results_deep_link_and_deadline_truncates() {
        let hits = search_settings("dock");
        assert!(hits.iter().any(|h| h.action == "settings:desktop-dock"), "{hits:?}");
        assert!(search_settings("wifi").iter().any(|h| h.action == "settings:network"));
        assert!(search_settings("x").is_empty());
        // An already-expired deadline truncates the walk and
        // says so; cheap providers still answer.
        let home = std::env::temp_dir();
        let (out, truncated) = search_deadline(
            "dock", &[], &home,
            Some(std::time::Instant::now() - std::time::Duration::from_millis(1)));
        assert!(truncated);
        assert!(out.iter().any(|r| r.kind == "settings"));
        // No deadline, small tree: not truncated. (R24:
        // this walked the whole of /tmp, which now exceeds
        // the 20k visited cap — truncated was honest.)
        let small = std::env::temp_dir().join(format!("markhor-search-small-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&small);
        std::fs::create_dir_all(&small).unwrap();
        let (_, truncated) = search_files_deadline(&small, "zzz-no-match", 5, None);
        assert!(!truncated);
        let _ = std::fs::remove_dir_all(&small);
    }

    #[test]
    fn web_result_last_and_encoded() {
        let w = web_result("rust & cargo + tips").unwrap();
        assert_eq!(w.kind, "web");
        assert_eq!(w.action, "https://duckduckgo.com/?q=rust%20%26%20cargo%20%2B%20tips");
        assert!(web_result("ab").is_none());
        // Combined: web is last, local calc still first.
        let home = std::env::temp_dir();
        let (out, _) = search_deadline("2+3", &[], &home, None);
        assert_eq!(out.first().map(|r| r.kind.as_str()), Some("calc"));
        assert_eq!(out.last().map(|r| r.kind.as_str()), Some("web"));
        let (out, _) = search_deadline("clock", &[], &home, None);
        assert!(out.iter().any(|r| r.kind == "web"), "{out:?}");
    }

    #[test]
    fn search_tree_matches_folders_and_nested_files() {
        // Owner #16: recursive Minder search must surface a
        // matching FOLDER (old search_files never did) and
        // deeply nested files; hidden follows the toggle.
        let dir = std::env::temp_dir().join(format!("markhor-tree-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Projects/Deep/Nested")).unwrap();
        std::fs::create_dir_all(dir.join("zebra-folder")).unwrap();
        std::fs::create_dir_all(dir.join(".hidden-dir")).unwrap();
        std::fs::write(dir.join("Projects/Deep/Nested/zebra-report.txt"), "x").unwrap();
        std::fs::write(dir.join("zebra-folder/inside.txt"), "x").unwrap();
        std::fs::write(dir.join(".zebra-hidden.txt"), "x").unwrap();
        std::fs::write(dir.join(".hidden-dir/zebra-in-hidden.txt"), "x").unwrap();
        let (hits, truncated) = search_tree(&dir, "zebra", 50, false, None);
        assert!(!truncated);
        assert!(hits.contains(&dir.join("zebra-folder")), "{hits:?}");
        assert!(hits.contains(&dir.join("Projects/Deep/Nested/zebra-report.txt")), "{hits:?}");
        assert!(!hits.iter().any(|p| p.to_string_lossy().contains("hidden")), "{hits:?}");
        let (hits, _) = search_tree(&dir, "zebra", 50, true, None);
        assert!(hits.contains(&dir.join(".zebra-hidden.txt")), "{hits:?}");
        assert!(hits.contains(&dir.join(".hidden-dir/zebra-in-hidden.txt")), "{hits:?}");
        // Case-insensitive, empty query is no search.
        assert!(!search_tree(&dir, "ZEBRA", 50, false, None).0.is_empty());
        assert!(search_tree(&dir, "  ", 50, false, None).0.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
