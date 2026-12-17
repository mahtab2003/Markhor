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
    let mut push = |e: &str, exts: &mut Vec<String>| {
        let e = e.to_lowercase();
        if !e.is_empty() && e != "*" && !exts.contains(&e) {
            exts.push(e);
        }
    };
    for (_, rules) in filters {
        for (kind, pat) in rules {
            match kind {
                0 => {
                    if let Some(ext) = pat.rsplit('.').next() {
                        if pat.contains('.') {
                            push(ext, &mut exts);
                        }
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
            return h.clone();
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
pub fn nm_prompt_label(
    connection: &HashMap<String, HashMap<String, zbus::zvariant::OwnedValue>>,
    setting_name: &str,
) -> String {
    if let Some(wifi) = connection.get("802-11-wireless") {
        if let Some(ssid) = wifi.get("ssid") {
            if let Ok(bytes) = <Vec<u8>>::try_from(ssid.clone()) {
                let s = String::from_utf8_lossy(&bytes).to_string();
                if !s.is_empty() {
                    return s;
                }
            }
        }
    }
    if let Some(conn) = connection.get("connection") {
        if let Some(id) = conn.get("id") {
            if let Ok(s) = <String>::try_from(id.clone()) {
                if !s.is_empty() {
                    return s;
                }
            }
        }
    }
    setting_name.to_string()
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
}
