// SPDX-License-Identifier: GPL-3.0-or-later
//! Local clipboard history + sync-message codec
//! (mac-resemblance batch 10).
//!
//! Honest scope: Markhor has no phone companion app, no
//! pairing flow and no network transport, so there is no
//! phone clipboard sync and no phone notifications. What
//! is real here is:
//!   * a local, text-only clipboard history store with
//!     privacy limits (off-switch, pause, clear, entry and
//!     byte caps, owner-only file permissions), and
//!   * a versioned JSON message codec for a future sync
//!     transport, with strict validation. The codec is
//!     exercised by tests and by a local file export/import
//!     path in markhor-clipboard; it is not a network
//!     protocol and nothing here talks to a phone.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const MAX_ENTRIES: usize = 50;
pub const MAX_ENTRY_BYTES: usize = 64 * 1024;
pub const SYNC_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub text: String,
    /// Unix seconds when first recorded / last re-copied.
    pub at: i64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct History {
    /// Newest first.
    pub entries: Vec<Entry>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Config {
    pub enabled: bool,
    pub paused: bool,
    pub max_entries: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self { enabled: true, paused: false, max_entries: MAX_ENTRIES }
    }
}

impl Config {
    pub fn load() -> Self {
        let v = crate::read_toml_json(&crate::config_file("clipboard.toml"));
        Self {
            enabled: v.get("history_enabled").and_then(|x| x.as_bool()).unwrap_or(true),
            paused: v.get("history_paused").and_then(|x| x.as_bool()).unwrap_or(false),
            max_entries: v.get("max_entries")
                .and_then(|x| x.as_u64())
                .map(|n| (n as usize).clamp(1, MAX_ENTRIES))
                .unwrap_or(MAX_ENTRIES),
        }
    }

    pub fn recording(&self) -> bool {
        self.enabled && !self.paused
    }
}

pub fn history_path() -> PathBuf {
    crate::data_dir().join("clipboard-history.json")
}

impl History {
    pub fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<History>(&text).ok())
            .map(|mut h| {
                h.sanitize(MAX_ENTRIES);
                h
            })
            .unwrap_or_default()
    }

    pub fn load() -> Self {
        Self::load_from(&history_path())
    }

    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".into());
        // Write-then-rename so a crash cannot leave a torn
        // history file; permissions are owner-only because
        // clipboard text is sensitive by default.
        // Unique temp per writer (round-3 audit): the
        // watcher and a Settings clear could share
        // history.json.tmp and rename each other's torn
        // file. Created 0600 from the first byte — the
        // old write-then-chmod left a world-readable
        // window for clipboard text.
        use std::io::Write;
        static SEQ: std::sync::atomic::AtomicU64 =
            std::sync::atomic::AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let tmp = path.with_extension(format!(
            "json.tmp-{}-{}", std::process::id(), seq));
        let result = (|| -> std::io::Result<()> {
            let mut opts = std::fs::OpenOptions::new();
            opts.write(true).create_new(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                opts.mode(0o600);
            }
            let mut f = opts.open(&tmp)?;
            f.write_all(text.as_bytes())?;
            f.sync_all()?;
            drop(f);
            std::fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result
    }

    pub fn save(&self) -> std::io::Result<()> {
        self.save_to(&history_path())
    }

    fn sanitize(&mut self, max_entries: usize) {
        let mut seen = std::collections::HashSet::new();
        self.entries.retain(|e| {
            !e.text.trim().is_empty()
                && e.text.len() <= MAX_ENTRY_BYTES
                && !e.text.contains('\0')
                && seen.insert(e.text.clone())
        });
        self.entries.truncate(max_entries.clamp(1, MAX_ENTRIES));
    }

    /// Record copied text. Returns true when the history
    /// changed. Empty/whitespace, NUL-bearing and oversized
    /// text are never stored; re-copying an existing entry
    /// moves it to the front instead of duplicating it.
    pub fn record(&mut self, text: &str, at: i64, max_entries: usize) -> bool {
        if text.trim().is_empty()
            || text.len() > MAX_ENTRY_BYTES
            || text.contains('\0')
        {
            return false;
        }
        if let Some(pos) = self.entries.iter().position(|e| e.text == text) {
            if pos == 0 {
                return false;
            }
            let mut entry = self.entries.remove(pos);
            entry.at = at;
            self.entries.insert(0, entry);
            return true;
        }
        self.entries.insert(0, Entry { text: text.to_string(), at });
        self.entries.truncate(max_entries.clamp(1, MAX_ENTRIES));
        true
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Case-insensitive substring search, newest first.
    pub fn search<'a>(&'a self, query: &str, limit: usize) -> Vec<&'a Entry> {
        let q = query.trim().to_lowercase();
        self.entries
            .iter()
            .filter(|e| q.is_empty() || e.text.to_lowercase().contains(&q))
            .take(limit)
            .collect()
    }
}

/// One-line preview for Moonlight/Settings lists.
pub fn preview(text: &str, max_chars: usize) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= max_chars {
        one_line
    } else {
        let cut: String = one_line.chars().take(max_chars.saturating_sub(1)).collect();
        format!("{}…", cut.trim_end())
    }
}

/// Versioned sync message. This is a codec only: a future
/// transport would still need pairing, authentication,
/// encryption and a companion app, none of which exist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SyncMessage {
    pub version: u32,
    pub kind: String, // "clipboard-text" | "notification"
    pub at: i64,
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub app: String,
}

impl SyncMessage {
    pub fn clipboard_text(text: &str, at: i64) -> Option<Self> {
        let msg = Self {
            version: SYNC_VERSION,
            kind: "clipboard-text".into(),
            at,
            text: text.to_string(),
            title: String::new(),
            app: String::new(),
        };
        msg.validate().ok().map(|_| msg)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != SYNC_VERSION {
            return Err(format!("unsupported sync version {}", self.version));
        }
        if !matches!(self.kind.as_str(), "clipboard-text" | "notification") {
            return Err(format!("unsupported sync kind {:?}", self.kind));
        }
        if self.text.trim().is_empty()
            || self.text.len() > MAX_ENTRY_BYTES
            || self.text.contains('\0')
        {
            return Err("sync text empty, oversized or NUL-bearing".into());
        }
        if self.title.len() > 512 || self.app.len() > 128 {
            return Err("sync title/app too long".into());
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<String, String> {
        self.validate()?;
        serde_json::to_string(self).map_err(|e| e.to_string())
    }

    pub fn decode(text: &str) -> Result<Self, String> {
        if text.len() > MAX_ENTRY_BYTES + 4096 {
            return Err("sync message too large".into());
        }
        let msg: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        msg.validate()?;
        Ok(msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_dedupes_caps_and_rejects_unsafe() {
        let mut h = History::default();
        assert!(h.record("alpha", 1, 3));
        assert!(h.record("beta", 2, 3));
        assert!(!h.record("beta", 3, 3), "front re-copy is a no-op");
        assert!(h.record("alpha", 4, 3), "older entry moves to front");
        assert_eq!(h.entries[0].text, "alpha");
        assert_eq!(h.entries[0].at, 4);
        assert_eq!(h.entries.len(), 2);
        assert!(h.record("gamma", 5, 3));
        assert!(h.record("delta", 6, 3));
        assert_eq!(h.entries.len(), 3);
        assert_eq!(h.entries[2].text, "alpha");
        assert!(!h.record("   ", 7, 3));
        assert!(!h.record("bad\0text", 7, 3));
        assert!(!h.record(&"x".repeat(MAX_ENTRY_BYTES + 1), 7, 3));
        assert_eq!(h.search("ALP", 10).len(), 1);
        h.clear();
        assert!(h.entries.is_empty());
    }

    #[test]
    fn history_file_round_trip_owner_only() {
        let dir = std::env::temp_dir()
            .join(format!("markhor-clipboard-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("history.json");
        let mut h = History::default();
        h.record("secret-ish text", 10, MAX_ENTRIES);
        h.save_to(&path).unwrap();
        assert_eq!(History::load_from(&path), h);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn sync_codec_validates_strictly() {
        let msg = SyncMessage::clipboard_text("hello", 42).unwrap();
        let wire = msg.encode().unwrap();
        assert_eq!(SyncMessage::decode(&wire).unwrap(), msg);
        assert!(SyncMessage::clipboard_text("  ", 1).is_none());
        assert!(SyncMessage::decode(
            r#"{"version":99,"kind":"clipboard-text","at":1,"text":"x"}"#
        ).is_err());
        assert!(SyncMessage::decode(
            r#"{"version":1,"kind":"phone-pair","at":1,"text":"x"}"#
        ).is_err());
        assert!(SyncMessage::decode("not json").is_err());
    }

    #[test]
    fn preview_is_one_line_and_bounded() {
        assert_eq!(preview("a\n b\t c", 20), "a b c");
        assert_eq!(preview("abcdefghij", 5), "abcd…");
    }
}
