// SPDX-License-Identifier: GPL-3.0-or-later
//! Voyager pure model: address-bar normalisation, bookmark /
//! history store (hand-rolled JSON, zero crate deps), start page.

use std::path::PathBuf;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub title: String,
    pub url: String,
    pub ts: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Store {
    pub bookmarks: Vec<Entry>,
    pub history: Vec<Entry>,
    pub downloads: Vec<Entry>,
    pub font_size: i32,
}

pub fn config_path() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(".config"));
    base.join("markhor/voyager.json")
}

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn downloads_dir() -> PathBuf {
    let d = home().join("Downloads");
    let _ = std::fs::create_dir_all(&d);
    d
}

/// Address bar input -> loadable URI. Domains get https://,
/// localhost / IPs / file paths work, anything else is a search.
pub fn normalize(input: &str) -> String {
    let s = input.trim();
    if s.is_empty() || s == "voyager://start" || s == "voyager://start/" || s == "about:start" {
        return "voyager://start".into();
    }
    if s.contains("://") || s.starts_with("about:") || s.starts_with("data:") {
        return s.to_string();
    }
    if let Some(rest) = s.strip_prefix("~/") {
        return format!("file://{}/{}", home().display(), rest);
    }
    if s.starts_with('/') {
        return format!("file://{}", s);
    }
    let host = s.split('/').next().unwrap_or(s);
    let host_no_port = host.split(':').next().unwrap_or(host);
    let domain_like = !s.contains(' ')
        && (host_no_port == "localhost"
            || (host_no_port.contains('.')
                && host_no_port
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".-".contains(c))
                && host_no_port
                    .rsplit('.')
                    .next()
                    .map(|t| t.len() >= 2 && t.chars().all(|c| c.is_ascii_alphabetic()))
                    .unwrap_or(false)));
    if domain_like {
        let scheme = if host_no_port == "localhost" {
            "http"
        } else {
            "https"
        };
        return format!("{}://{}", scheme, s);
    }
    format!("https://duckduckgo.com/?q={}", url_encode(s))
}

pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

pub fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    rest.split('/')
        .next()
        .unwrap_or(rest)
        .trim_start_matches("www.")
        .to_string()
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn entries_json(list: &[Entry]) -> String {
    let items: Vec<String> = list
        .iter()
        .map(|e| {
            format!(
                "{{\"title\":\"{}\",\"url\":\"{}\",\"ts\":{}}}",
                esc(&e.title),
                esc(&e.url),
                e.ts
            )
        })
        .collect();
    format!("[{}]", items.join(","))
}

impl Store {
    pub fn to_json(&self) -> String {
        format!(
            "{{\"app\":\"markhor-voyager\",\"version\":1,\"font_size\":{},\"bookmarks\":{},\"history\":{},\"downloads\":{}}}",
            if self.font_size > 0 { self.font_size } else { 16 },
            entries_json(&self.bookmarks),
            entries_json(&self.history),
            entries_json(&self.downloads)
        )
    }

    pub fn from_json(text: &str) -> Store {
        Store {
            bookmarks: parse_entries(text, "bookmarks"),
            history: parse_entries(text, "history"),
            downloads: parse_entries(text, "downloads"),
            font_size: parse_int(text, "font_size").unwrap_or(16).clamp(10, 32),
        }
    }

    pub fn load() -> Store {
        match std::fs::read_to_string(config_path()) {
            Ok(t) => Store::from_json(&t),
            Err(_) => Store {
                font_size: 16,
                ..Default::default()
            },
        }
    }

    pub fn save(&self) {
        let path = config_path();
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        // Atomic-ish: write temp in same dir, rename.
        let tmp = path.with_extension("json.tmp");
        if std::fs::write(&tmp, self.to_json()).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    pub fn is_bookmarked(&self, url: &str) -> bool {
        self.bookmarks.iter().any(|b| b.url == url)
    }

    /// Toggle bookmark; returns true when now bookmarked.
    pub fn toggle_bookmark(&mut self, title: &str, url: &str) -> bool {
        if let Some(i) = self.bookmarks.iter().position(|b| b.url == url) {
            self.bookmarks.remove(i);
            false
        } else {
            self.bookmarks.push(Entry {
                title: if title.is_empty() {
                    host_of(url)
                } else {
                    title.into()
                },
                url: url.into(),
                ts: now(),
            });
            true
        }
    }

    pub fn record_history(&mut self, title: &str, url: &str) {
        if url.is_empty() || url.starts_with("about:") || url.starts_with("voyager:") {
            return;
        }
        self.history.retain(|h| h.url != url);
        self.history.insert(
            0,
            Entry {
                title: if title.is_empty() {
                    let h = host_of(url);
                    if h.is_empty() {
                        url.into()
                    } else {
                        h
                    }
                } else {
                    title.into()
                },
                url: url.into(),
                ts: now(),
            },
        );
        self.history.truncate(500);
    }

    pub fn record_download(&mut self, name: &str, path: &str) {
        self.downloads.insert(
            0,
            Entry {
                title: name.into(),
                url: path.into(),
                ts: now(),
            },
        );
        self.downloads.truncate(100);
    }
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn parse_int(text: &str, key: &str) -> Option<i32> {
    let pat = format!("\"{}\":", key);
    let start = text.find(&pat)? + pat.len();
    let num: String = text[start..]
        .chars()
        .skip_while(|c| c.is_whitespace())
        .take_while(|c| c.is_ascii_digit() || *c == '-')
        .collect();
    num.parse().ok()
}

/// Extract one `"key":[{...},...]` array from our own JSON.
/// String-aware scanner (handles escapes), tolerant of damage.
fn parse_entries(text: &str, key: &str) -> Vec<Entry> {
    let pat = format!("\"{}\":[", key);
    let Some(start) = text.find(&pat) else {
        return Vec::new();
    };
    let mut i = start + pat.len();
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    while i < bytes.len() {
        // Skip separators/whitespace; ']' ends the array.
        while i < bytes.len() && (bytes[i] as char).is_whitespace()
            || i < bytes.len() && bytes[i] == b','
        {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] == b']' {
            break;
        }
        if bytes[i] != b'{' {
            break;
        }
        // Find matching '}' respecting strings.
        let obj_start = i;
        let mut depth = 0i32;
        let mut in_str = false;
        let mut escaped = false;
        while i < bytes.len() {
            let c = bytes[i] as char;
            if in_str {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    in_str = false;
                }
            } else {
                match c {
                    '"' => in_str = true,
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            i += 1;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        let obj = &text[obj_start..i.min(text.len())];
        if let (Some(title), Some(url)) = (parse_string(obj, "title"), parse_string(obj, "url")) {
            out.push(Entry {
                title,
                url,
                ts: parse_int(obj, "ts").unwrap_or(0) as i64,
            });
        }
    }
    out
}

fn parse_string(obj: &str, key: &str) -> Option<String> {
    let pat = format!("\"{}\":\"", key);
    let start = obj.find(&pat)? + pat.len();
    let mut out = String::new();
    let mut chars = obj[start..].chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    if let Ok(v) = u32::from_str_radix(&hex, 16) {
                        if let Some(ch) = char::from_u32(v) {
                            out.push(ch);
                        }
                    }
                }
                other => out.push(other),
            },
            c => out.push(c),
        }
    }
    None
}

pub fn default_favourites() -> Vec<Entry> {
    [
        ("Markhor", "https://markhor.nxtsdev.com"),
        ("Wikipedia", "https://en.wikipedia.org"),
        ("DuckDuckGo", "https://duckduckgo.com"),
        ("GitHub", "https://github.com"),
        ("OpenStreetMap", "https://www.openstreetmap.org"),
        ("Example", "https://example.org"),
    ]
    .iter()
    .map(|(t, u)| Entry {
        title: t.to_string(),
        url: u.to_string(),
        ts: 0,
    })
    .collect()
}

fn html_esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

const TILE_COLORS: &[&str] = &[
    "#0a84ff", "#bf5af2", "#ff375f", "#ff9f0a", "#30d158", "#64d2ff", "#5e5ce6", "#ffd60a",
];

/// Safari-style start page: Favourites tiles (bookmarks first,
/// defaults when empty) + recent history list.
pub fn start_page_html(store: &Store, private: bool) -> String {
    let favs: Vec<Entry> = if store.bookmarks.is_empty() {
        default_favourites()
    } else {
        store.bookmarks.iter().take(12).cloned().collect()
    };
    let mut tiles = String::new();
    for (i, f) in favs.iter().enumerate() {
        let letter = f
            .title
            .chars()
            .next()
            .unwrap_or('•')
            .to_uppercase()
            .to_string();
        tiles.push_str(&format!(
            "<a class=tile href=\"{}\"><span class=disc style=\"background:{}\">{}</span><span class=name>{}</span><span class=host>{}</span></a>",
            html_esc(&f.url), TILE_COLORS[i % TILE_COLORS.len()],
            html_esc(&letter), html_esc(&f.title), html_esc(&host_of(&f.url))
        ));
    }
    let mut recent = String::new();
    if !private && !store.history.is_empty() {
        recent.push_str("<h2>Recently Visited</h2><ul>");
        for h in store.history.iter().take(8) {
            recent.push_str(&format!(
                "<li><a href=\"{}\">{}</a> <span>{}</span></li>",
                html_esc(&h.url),
                html_esc(&h.title),
                html_esc(&host_of(&h.url))
            ));
        }
        recent.push_str("</ul>");
    }
    let priv_note = if private {
        "<p class=priv>Private browsing: pages in this tab are not added to history and use an ephemeral session.</p>"
    } else {
        ""
    };
    format!(
        "<!doctype html><html><head><meta charset=utf-8><title>Start Page</title><style>\
         body{{font-family:-apple-system,'Segoe UI',sans-serif;background:#f5f5f7;color:#1d1d1f;margin:0;padding:48px}}\
         h1{{font-size:34px;margin:0 0 4px}} h2{{font-size:20px;margin:36px 0 12px}}\
         .sub{{color:#6e6e73;margin:0 0 28px}} .grid{{display:flex;flex-wrap:wrap;gap:18px}}\
         .tile{{width:128px;padding:18px 8px 14px;background:#fff;border-radius:16px;text-align:center;\
         text-decoration:none;color:#1d1d1f;box-shadow:0 1px 4px rgba(0,0,0,.08)}}\
         .tile:hover{{box-shadow:0 4px 14px rgba(0,0,0,.14)}}\
         .disc{{display:flex;align-items:center;justify-content:center;width:56px;height:56px;margin:0 auto 10px;\
         border-radius:16px;color:#fff;font-size:26px;font-weight:700}}\
         .name{{display:block;font-weight:600;font-size:14px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}}\
         .host{{display:block;color:#6e6e73;font-size:12px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}}\
         ul{{list-style:none;padding:0}} li{{padding:7px 0;border-bottom:1px solid #e3e3e6}}\
         li a{{color:#0066cc;text-decoration:none;font-weight:600}} li span{{color:#6e6e73;font-size:13px}}\
         .priv{{background:#1d1d1f;color:#fff;border-radius:12px;padding:12px 16px;max-width:640px}}\
         @media (prefers-color-scheme:dark){{body{{background:#1c1c1e;color:#f5f5f7}}.tile{{background:#2c2c2e;color:#f5f5f7}}li{{border-color:#3a3a3c}}}}\
         </style></head><body><h1>Start Page</h1><p class=sub>Favourites</p>{}\
         <div class=grid>{}</div>{}</body></html>",
        priv_note, tiles, recent
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_address_bar() {
        assert_eq!(normalize("example.org"), "https://example.org");
        assert_eq!(
            normalize("www.example.org/path?q=1"),
            "https://www.example.org/path?q=1"
        );
        assert_eq!(normalize("https://example.org"), "https://example.org");
        assert_eq!(normalize("file:///tmp/x.html"), "file:///tmp/x.html");
        assert_eq!(normalize("/tmp/x.html"), "file:///tmp/x.html");
        assert_eq!(normalize("localhost:8080"), "http://localhost:8080");
        assert_eq!(normalize(""), "voyager://start");
        assert_eq!(normalize("voyager://start"), "voyager://start");
        assert_eq!(
            normalize("how to tie shoes"),
            "https://duckduckgo.com/?q=how%20to%20tie%20shoes"
        );
        assert_eq!(normalize("markhor"), "https://duckduckgo.com/?q=markhor");
    }

    #[test]
    fn store_json_round_trip_with_escapes() {
        let mut s = Store {
            font_size: 18,
            ..Default::default()
        };
        s.bookmarks.push(Entry {
            title: "A \"quoted\" \\ title\nline".into(),
            url: "https://example.org/?a=1&b=2".into(),
            ts: 42,
        });
        s.record_history("Example", "https://example.org");
        s.record_download("file.zip", "/home/u/Downloads/file.zip");
        let back = Store::from_json(&s.to_json());
        assert_eq!(back, s);
        // Damage tolerance.
        assert_eq!(Store::from_json("garbage").bookmarks.len(), 0);
        assert_eq!(Store::from_json("").font_size, 16);
    }

    #[test]
    fn bookmark_toggle_and_history_dedupe() {
        let mut s = Store::default();
        assert!(s.toggle_bookmark("Ex", "https://example.org"));
        assert!(s.is_bookmarked("https://example.org"));
        assert!(!s.toggle_bookmark("Ex", "https://example.org"));
        s.record_history("One", "https://a.example");
        s.record_history("Two", "https://b.example");
        s.record_history("One again", "https://a.example");
        assert_eq!(s.history.len(), 2);
        assert_eq!(s.history[0].title, "One again");
        s.record_history("Start", "voyager://start");
        assert_eq!(s.history.len(), 2);
    }

    #[test]
    fn start_page_tiles_and_escaping() {
        let mut s = Store::default();
        let html = start_page_html(&s, false);
        assert!(html.contains("Favourites") && html.contains("tile"));
        assert!(html.contains("https://example.org"));
        s.bookmarks.push(Entry {
            title: "<script>x</script>".into(),
            url: "https://example.org".into(),
            ts: 0,
        });
        let html = start_page_html(&s, true);
        assert!(!html.contains("<script>x"));
        assert!(html.contains("Private browsing"));
    }
}
