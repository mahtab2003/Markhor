// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-portal pure helpers (v0.0.233, audit E2.2/E2e):
//! portal option parsing, file URI conversion, Settings
//! appearance values and NM secret-key selection. Split
//! from main.rs so they are unit-testable without a bus.

use std::collections::HashMap;
use std::path::PathBuf;

/// Path -> file:// URI with percent-encoding of the
/// bytes that would break URI parsing.
pub fn path_to_uri(path: &std::path::Path) -> String {
    let mut out = String::from("file://");
    for b in path.to_string_lossy().bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9'
            | b'/' | b'-' | b'.' | b'_' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

/// Extensions one glob names, or nothing when the glob
/// is not a plain extension list ("*", "*.*", "README*",
/// ranges) — nothing means the panel greys nothing for
/// that rule, never that it refuses a file.
///
/// 2026-12-19 toolkit audit #5: Firefox sends
/// "*.[hH][tT][mM][lL]" and the old parser took the text
/// after the last dot verbatim, so the chooser looked for
/// extension "[hh][tt][mm][ll]" and Choose stayed dead
/// for page.html. Character classes (case pairs), braces
/// ("*.{png,jpg}") and plain globs all parse here.
pub fn glob_extensions(pat: &str) -> Vec<String> {
    glob_extensions_depth(pat, 0)
}

fn glob_extensions_depth(pat: &str, depth: usize) -> Vec<String> {
    // R27: nested braces recursed per brace — a portal
    // client sending "*.{{{{…}}}}" overflowed the stack.
    if depth > 4 || pat.len() > 512 {
        return Vec::new();
    }
    let pat = pat.trim();
    // One brace group: *.{png,jpg} / *.{[pP][nN][gG],jpg}
    if let (Some(o), Some(c)) = (pat.find('{'), pat.rfind('}')) {
        if o < c {
            let mut out = Vec::new();
            for alt in pat[o + 1..c].split(',') {
                let expanded = format!("{}{}{}", &pat[..o], alt.trim(), &pat[c + 1..]);
                for e in glob_extensions_depth(&expanded, depth + 1) {
                    if !out.contains(&e) { out.push(e); }
                }
            }
            return out;
        }
    }
    let Some((_, suffix)) = pat.rsplit_once('.') else { return Vec::new() };
    if suffix.is_empty() || suffix.contains(['*', '?', '/']) {
        return Vec::new();
    }
    // Decode [hH] -> h. A class only counts when every
    // member is the same letter (case pair) or a single
    // char; [a-z], [^x], [jp] are real alternatives an
    // extension list cannot say, so the rule yields
    // nothing instead of a wrong extension.
    let mut ext = String::new();
    let mut chars = suffix.chars();
    while let Some(ch) = chars.next() {
        if ch == '[' {
            let mut cls = String::new();
            let mut closed = false;
            for d in chars.by_ref() {
                if d == ']' { closed = true; break; }
                cls.push(d);
            }
            if !closed || cls.is_empty() || cls.starts_with(['^', '!'])
                || cls.contains('-') {
                return Vec::new();
            }
            let lower: Vec<char> = cls.chars()
                .flat_map(|c| c.to_lowercase()).collect();
            if lower.iter().any(|c| *c != lower[0]) {
                return Vec::new();
            }
            ext.push(lower[0]);
        } else if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' || ch == '+' {
            ext.extend(ch.to_lowercase());
        } else {
            return Vec::new();
        }
    }
    if ext.is_empty() { Vec::new() } else { vec![ext] }
}

/// Extensions from portal filters a(sa(us)): type 0 is a
/// glob ("*.png"), type 1 a MIME type ("image/png").
/// MIME families map to the common extensions the open
/// panel can grey by; unknown types yield nothing (the
/// panel then shows all files selectable — never hide
/// files the app might accept).
pub fn filter_extensions(
    filters: &[(String, Vec<(u32, String)>)],
) -> Vec<String> {
    let mut exts: Vec<String> = Vec::new();
    let push = |e: &str, exts: &mut Vec<String>| {
        let e = e.to_lowercase();
        if !e.is_empty() && e != "*" && !exts.contains(&e) {
            exts.push(e);
        }
    };
    // R27: bound client-supplied filter volume.
    for (_, rules) in filters.iter().take(64) {
        for (kind, pat) in rules.iter().take(64) {
            match kind {
                0 => {
                    for ext in glob_extensions(pat) {
                        push(&ext, &mut exts);
                    }
                }
                1 => {
                    let known: &[&str] = match pat.as_str() {
                        "image/png" => &["png"],
                        "image/jpeg" => &["jpg", "jpeg"],
                        "image/gif" => &["gif"],
                        "image/webp" => &["webp"],
                        "image/svg+xml" => &["svg"],
                        "image/*" => &["png", "jpg", "jpeg", "gif",
                            "webp", "svg", "bmp"],
                        "application/pdf" => &["pdf"],
                        "text/plain" => &["txt", "md"],
                        "audio/*" => &["mp3", "flac", "ogg", "wav", "m4a"],
                        "video/*" => &["mp4", "mkv", "webm", "mov"],
                        _ => &[],
                    };
                    for e in known {
                        push(e, &mut exts);
                    }
                }
                _ => {}
            }
        }
    }
    exts.truncate(64);
    exts
}

/// org.freedesktop.appearance color-scheme: 1 = prefer
/// dark, 2 = prefer light (0 = no preference, unused —
/// Markhor always has a mode).
pub fn color_scheme(mode: &str) -> u32 {
    if mode == "light" { 2 } else { 1 }
}

/// Accent as portal accent-color (r,g,b in 0..1).
pub fn accent_rgb(hex: &str) -> (f64, f64, f64) {
    let c = markhor_theme::Rgba::rgb(hex);
    (c.0, c.1, c.2)
}

/// Which secret key NM wants back for a setting: the
/// first hint when given, else the well-known key for
/// the setting name.
pub fn secret_key(setting_name: &str, hints: &[String]) -> String {
    if let Some(h) = hints.first() {
        if !h.is_empty() {
            return h.chars().take(128).collect();
        }
    }
    match setting_name {
        "802-11-wireless-security" => "psk".into(),
        "802-1x" => "password".into(),
        "vpn" => "password".into(),
        "pppoe" => "password".into(),
        other => other.to_string(),
    }
}

/// Human label for an NM GetSecrets prompt from the
/// connection dict: SSID (802-11-wireless ssid ay) wins,
/// then connection id, then the setting name.
fn cap_label(s: String) -> String {
    // R27: SSID / connection id are attacker-adjacent
    // strings shown in a sheet title and logged.
    s.chars().take(64)
        .map(|c| if c.is_control() { ' ' } else { c }).collect()
}

pub fn nm_prompt_label(
    connection: &HashMap<String, HashMap<String, zbus::zvariant::OwnedValue>>,
    setting_name: &str,
) -> String {
    if let Some(wifi) = connection.get("802-11-wireless") {
        if let Some(ssid) = wifi.get("ssid") {
            if let Ok(bytes) = <Vec<u8>>::try_from(ssid.clone()) {
                let s = String::from_utf8_lossy(&bytes).to_string();
                if !s.is_empty() {
                    return cap_label(s);
                }
            }
        }
    }
    if let Some(conn) = connection.get("connection") {
        if let Some(id) = conn.get("id") {
            if let Ok(s) = <String>::try_from(id.clone()) {
                if !s.is_empty() {
                    return cap_label(s);
                }
            }
        }
    }
    cap_label(setting_name.to_string())
}

pub fn home_dir() -> PathBuf {
    std::env::var("HOME").map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_encoding() {
        assert_eq!(path_to_uri(std::path::Path::new("/home/a/My Doc#.png")),
            "file:///home/a/My%20Doc%23.png");
        assert_eq!(path_to_uri(std::path::Path::new("/tmp/x.txt")),
            "file:///tmp/x.txt");
    }

    #[test]
    fn filters_to_extensions() {
        let f = vec![
            ("Images".to_string(), vec![
                (0, "*.png".to_string()), (1, "image/jpeg".to_string())]),
            ("All".to_string(), vec![(0, "*".to_string())]),
        ];
        assert_eq!(filter_extensions(&f), vec!["png", "jpg", "jpeg"]);
    }

    #[test]
    fn firefox_globs_parse_to_real_extensions() {
        // The exact shapes Firefox 162 sent in the audit.
        assert_eq!(glob_extensions("*.[hH][tT][mM][lL]"), vec!["html"]);
        assert_eq!(glob_extensions("*.[hH][tT][mM]"), vec!["htm"]);
        assert_eq!(glob_extensions("*.[pP][nN][gG]"), vec!["png"]);
        assert_eq!(glob_extensions("*.[jJ][pP][eE][gG]"), vec!["jpeg"]);
        assert_eq!(glob_extensions("*.[sS][vV][gG]"), vec!["svg"]);
        assert_eq!(glob_extensions("*.PDF"), vec!["pdf"]);
        assert_eq!(glob_extensions("*.{png,jpg,[gG][iI][fF]}"),
            vec!["png", "jpg", "gif"]);
        assert_eq!(glob_extensions("*.tar.gz"), vec!["gz"]);
        // Not extension lists: yield nothing, never garbage.
        for g in ["*", "*.*", "README*", "*.[a-z]ng", "*.p?g",
                  "*.[jp]ng", "*.[^p]ng", "", "*."] {
            assert!(glob_extensions(g).is_empty(), "{}", g);
        }
        let f = vec![
            ("Web Pages".to_string(), vec![
                (0, "*.[hH][tT][mM][lL]".to_string()),
                (0, "*.[hH][tT][mM]".to_string())]),
            ("All Files".to_string(), vec![(0, "*.*".to_string())]),
        ];
        assert_eq!(filter_extensions(&f), vec!["html", "htm"]);
    }

    #[test]
    fn appearance_values() {
        assert_eq!(color_scheme("dark"), 1);
        assert_eq!(color_scheme("light"), 2);
        let (r, g, b) = accent_rgb("#0071e3");
        assert!(r < 0.01 && (g - 0.44).abs() < 0.02 && b > 0.85);
    }

    #[test]
    fn secret_keys() {
        assert_eq!(secret_key("802-11-wireless-security", &[]), "psk");
        assert_eq!(secret_key("vpn", &["token".into()]), "token");
    }

    #[test]
    fn r27_glob_recursion_and_filter_volume_bounded() {
        let deep = format!("*.{}png{}", "{".repeat(500), "}".repeat(500));
        assert!(glob_extensions(&deep).is_empty());
        assert_eq!(glob_extensions("*.{png,jpg}"), vec!["png", "jpg"]);
        let many: Vec<(String, Vec<(u32, String)>)> = (0..500)
            .map(|i| (format!("f{i}"), vec![(0, format!("*.e{i}"))]))
            .collect();
        assert!(filter_extensions(&many).len() <= 64);
    }
}
