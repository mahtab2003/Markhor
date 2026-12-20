// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-search — Moonlight's brain: one query in, ranked results out.
//! Providers: applications (.desktop), calculator (a real recursive
//! descent evaluator, not eval), unit conversion, and files (a bounded
//! walk of the home directory). Pure and unit-tested; the UI lives in
//! markhor-launcher's Moonlight mode.

use serde::Serialize;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ResultItem {
    pub kind: String, // "app" | "calc" | "convert" | "file"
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
    if expr.len() < 3 || !expr.chars().any(|c| "+-*/%^".contains(c)) {
        return None;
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
];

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
    let (lhs, rhs) = q.split_once(" to ")?;
    let mut parts = lhs.split_whitespace();
    let value: f64 = parts.next()?.parse().ok()?;
    let from = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let to = rhs.trim();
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
    if !n.contains(ql) {
        return None;
    }
    let class = if n == ql {
        0
    } else if n.starts_with(ql) {
        1
    } else if n.split(|c: char| !c.is_alphanumeric()).any(|w| !w.is_empty() && w.starts_with(ql)) {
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
    let q = query.to_lowercase();
    let mut out: Vec<std::path::PathBuf> = Vec::new();
    let mut stack = vec![base.to_path_buf()];
    let mut visited = 0usize;
    while let Some(dir) = stack.pop() {
        if out.len() >= 500 || visited > 20000 {
            break;
        }
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(_) => continue,
        };
        for entry in entries.flatten() {
            visited += 1;
            let name = entry.file_name().to_string_lossy().to_string();
            let path = entry.path();
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            if is_dir {
                if !name.starts_with('.') && !["target", "node_modules", ".git"].contains(&name.as_str()) {
                    stack.push(path);
                }
            } else if !name.starts_with('.') && name.to_lowercase().contains(&q) {
                out.push(path);
            }
        }
    }
    out.sort_by(|a, b| {
        let key = |p: &std::path::PathBuf| {
            match_rank(&p.file_name().unwrap_or_default().to_string_lossy(), &q)
                .unwrap_or((9, 0, String::new()))
        };
        key(a).cmp(&key(b)).then_with(|| a.cmp(b))
    });
    out.truncate(limit);
    out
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
        if title.to_lowercase().contains(ql) || joined.to_lowercase().contains(ql) {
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

// --- Combined search -------------------------------------------------------------

pub fn search(query: &str, apps: &[markhor_core::apps::AppEntry], home: &std::path::Path) -> Vec<ResultItem> {
    let q = query.trim();
    let mut out = Vec::new();
    if q.is_empty() {
        return out;
    }
    // Moonlight category toggles (search.toml, Settings → Moonlight;
    // v0.0.9): read live per query so flips apply without a restart.
    let toggles = markhor_core::read_toml_json(&markhor_core::config_file("search.toml"));
    let on = |k: &str| toggles.get(k).and_then(|v| v.as_bool()).unwrap_or(true);
    let (want_apps, want_files, want_calc) = (on("apps"), on("files"), on("calculator"));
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
    if want_apps {
        // S6-020: rank ALL matching apps (exact/prefix/word/
        // substring), never scan order; cap apps at 6 on their
        // own (a calc result used to eat an app slot).
        let mut ranked: Vec<((u8, usize, String), &markhor_core::apps::AppEntry)> = apps
            .iter()
            .filter_map(|a| match_rank(&a.name, &ql).map(|r| (r, a)))
            .collect();
        ranked.sort_by(|a, b| a.0.cmp(&b.0));
        for (_, app) in ranked.into_iter().take(6) {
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
        for path in search_files(home, q, 5) {
            out.push(ResultItem {
                kind: "file".into(),
                title: path.file_name().unwrap_or_default().to_string_lossy().to_string(),
                subtitle: path.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                action: path.to_string_lossy().to_string(),
            });
        }
    }
    out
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
}
