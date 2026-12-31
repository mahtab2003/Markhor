// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-clipboard — local clipboard history watcher
//! (mac-resemblance batch 10).
//!
//! Polls the X11 CLIPBOARD selection for TEXT changes and
//! records them in the local history store
//! (markhor_core::clipboard), honouring clipboard.toml
//! (history_enabled / history_paused / max_entries) live.
//! A dedicated process is deliberate: reading the selection
//! pumps X events, and doing that inside the launcher or
//! notify daemon would steal their events.
//!
//! Honest scope: this is LOCAL history only. There is no
//! phone companion app, pairing, network transport or
//! phone-notification channel. `--export`/`--import` move
//! one validated sync-codec message through a local file,
//! which is the real, testable seam a future transport
//! would use — nothing here talks to a phone.

use x11rb::connection::Connection as _;

/// §6.1: password-manager entries are excluded from history
/// by hint. X11 has no sensitivity hint on the selection
/// itself, so the hint is the selection OWNER's identity:
/// known password managers / keyrings never get recorded.
/// Matched on normalised WM_CLASS class/instance.
fn is_sensitive_owner(class: &str, instance: &str) -> bool {
    const MANAGERS: &[&str] = &[
        "keepass", "keepassxc", "bitwarden", "1password",
        "onepassword", "lastpass", "dashlane", "enpass",
        "gnomekeyring", "seahorse", "kwallet", "passmenu",
        "authenticator", "protonpass", "nordpass",
    ];
    [class, instance].iter().any(|raw| {
        let norm: String = raw.chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .map(|c| c.to_ascii_lowercase())
            .collect();
        MANAGERS.iter().any(|m| norm.contains(m))
    })
}

/// R165: owner cache validity. XIDs are reused: a
/// password manager window can inherit the XID of a
/// closed ordinary app (or vice versa), so the cached
/// sensitive verdict is only valid for the same
/// (owner, instance, class) triple, re-read each poll
/// (one get_property per 750 ms).
fn owner_cache_valid(cached: Option<&(u32, String, String)>,
                     owner: u32, instance: &str, class: &str) -> bool {
    matches!(cached, Some((o, i, c))
        if *o == owner && i == instance && c == class)
}

/// R27: config cached by (mtime, len) — Config::load read
/// + parsed clipboard.toml on every 750 ms poll.
fn config_cached(
    cache: &mut Option<((std::time::SystemTime, u64),
                         markhor_core::clipboard::Config)>,
) -> markhor_core::clipboard::Config {
    let path = markhor_core::config_file("clipboard.toml");
    let stamp = std::fs::metadata(&path).ok()
        .and_then(|m| m.modified().ok().map(|t| (t, m.len())));
    if let (Some(stamp), Some((old, cfg))) = (stamp, cache.as_ref()) {
        if *old == stamp {
            return cfg.clone();
        }
    }
    let cfg = markhor_core::clipboard::Config::load();
    if let Some(stamp) = stamp {
        *cache = Some((stamp, cfg.clone()));
    }
    cfg
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn export(path: &str) -> i32 {
    let history = markhor_core::clipboard::History::load();
    let Some(entry) = history.entries.first() else {
        eprintln!("CLIPBOARD_EXPORT_EMPTY no history entries");
        return 1;
    };
    let Some(msg) = markhor_core::clipboard::SyncMessage::clipboard_text(
        &entry.text, entry.at) else {
        eprintln!("CLIPBOARD_EXPORT_FAIL entry not exportable");
        return 1;
    };
    match msg.encode().and_then(|wire| {
        markhor_core::write_atomic(std::path::Path::new(path), &wire).map_err(|e| e.to_string())
    }) {
        Ok(()) => {
            println!("CLIPBOARD_EXPORT_OK path={} bytes={}", path, entry.text.len());
            0
        }
        Err(e) => {
            eprintln!("CLIPBOARD_EXPORT_FAIL {}", e);
            1
        }
    }
}

fn import(path: &str) -> i32 {
    let wire = match std::fs::read_to_string(path) {
        Ok(w) => w,
        Err(e) => {
            eprintln!("CLIPBOARD_IMPORT_FAIL {}", e);
            return 1;
        }
    };
    match markhor_core::clipboard::SyncMessage::decode(&wire) {
        Ok(msg) if msg.kind == "clipboard-text" => {
            let cfg = markhor_core::clipboard::Config::load();
            if !cfg.recording() {
                eprintln!("CLIPBOARD_IMPORT_SKIP history disabled/paused");
                return 1;
            }
            let mut history = markhor_core::clipboard::History::load();
            if history.record(&msg.text, now_secs(), cfg.max_entries) {
                if let Err(e) = history.save() {
                    eprintln!("CLIPBOARD_IMPORT_FAIL {}", e);
                    return 1;
                }
            }
            println!("CLIPBOARD_IMPORT_OK bytes={}", msg.text.len());
            0
        }
        Ok(msg) => {
            eprintln!("CLIPBOARD_IMPORT_SKIP kind={} not clipboard text", msg.kind);
            1
        }
        Err(e) => {
            eprintln!("CLIPBOARD_IMPORT_FAIL {}", e);
            1
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(|s| s.as_str()) {
        Some("--export") => {
            std::process::exit(args.get(2).map(|p| export(p)).unwrap_or(2));
        }
        Some("--import") => {
            std::process::exit(args.get(2).map(|p| import(p)).unwrap_or(2));
        }
        Some("--clear") => {
            let mut history = markhor_core::clipboard::History::load();
            history.clear();
            match history.save() {
                Ok(()) => println!("CLIPBOARD_CLEARED"),
                Err(e) => {
                    eprintln!("CLIPBOARD_CLEAR_FAIL {}", e);
                    std::process::exit(1);
                }
            }
            return;
        }
        _ => {}
    }

    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(e) => {
            markhor_core::log("markhor-clipboard",
                &format!("connect failed: {}", e));
            std::process::exit(1);
        }
    };
    let root = markhor_x11::root(&conn, screen);
    let Some(clip) = markhor_appkit::Clipboard::new(&conn, screen, root) else {
        markhor_core::log("markhor-clipboard", "clipboard helper window failed");
        std::process::exit(1);
    };
    println!("CLIPBOARD_WATCHER_READY");
    markhor_core::log("markhor-clipboard", "CLIPBOARD_WATCHER_READY");

    let mut last_seen: Option<String> = None;
    let mut last_sensitive = false;
    // R27: owner-keyed caches. The old poll ran three
    // selection conversions (TARGETS for files/image,
    // TARGETS again + UTF8 in get_text), an intern_atom
    // and a window_class lookup against the owner app
    // every 750 ms forever. Now: TARGETS + class once per
    // owner change, one text conversion per poll (a
    // same-owner re-copy is only visible that way), config
    // by mtime.
    let mut cfg_cache = None;
    let mut owner_cache: Option<((u32, String, String), bool, Option<Vec<u32>>)> = None;
    loop {
        // Drain our own selection events so requests aimed
        // at the helper window never pile up.
        while let Ok(Some(ev)) = conn.poll_for_event() {
            clip.handle_event(&conn, &ev);
        }
        let cfg = config_cached(&mut cfg_cache);
        let owner = clip.owner(&conn);
        // R7 preservation: X11 clipboard dies with its
        // owner. Copy text, close the app, paste failed
        // even though this watcher held the text. When the
        // owner vanishes and the last copy was ordinary
        // text (never a password manager's, never while
        // history is paused/disabled), take ownership so
        // paste keeps working. Files/images are not
        // preserved (Minder's JSON covers files).
        if owner == 0 {
            owner_cache = None;
            if cfg.recording() && !last_sensitive {
                if let Some(text) = last_seen.clone().filter(|t| !t.is_empty()) {
                    clip.set_text(&conn, &text);
                    println!("CLIPBOARD_PRESERVED bytes={}", text.len());
                    markhor_core::log("markhor-clipboard",
                        &format!("CLIPBOARD_PRESERVED bytes={}", text.len()));
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(750));
            continue;
        }
        let (instance, class) = markhor_x11::window_class(&conn, owner);
        if !owner_cache_valid(
            owner_cache.as_ref().map(|(k, _, _)| k), owner, &instance, &class) {
            let sensitive = is_sensitive_owner(&class, &instance);
            let targets = if owner == clip.window() {
                None // our own preserved text: plain text
            } else {
                clip.targets(&conn)
            };
            owner_cache = Some(((owner, instance, class), sensitive, targets));
        }
        let (_, sensitive, targets) = owner_cache.clone().unwrap();
        // R7: a file/image copy also offers a text target
        // (the path list); recording that polluted history
        // with paths and preserved them as "text". An owner
        // that won't list TARGETS is assumed text (as
        // has_files_or_image assumed pasteable).
        let file_or_image = targets.as_ref().map(|t| {
            clip.file_image_atoms().iter().any(|a| t.contains(a))
        }).unwrap_or(false);
        if file_or_image {
            last_seen = None;
            last_sensitive = false;
        } else if sensitive {
            last_sensitive = true;
            last_seen = clip.get_text_with_targets(&conn, targets.as_deref());
        } else if cfg.recording() {
            last_sensitive = false;
            match clip.get_text_with_targets(&conn, targets.as_deref()) {
                // Owner holds no text (consumed cut, empty
                // copy): forget, never resurrect stale text.
                None => last_seen = None,
                Some(text) => {
                if last_seen.as_deref() != Some(text.as_str()) {
                    last_seen = Some(text.clone());
                    let mut history =
                        markhor_core::clipboard::History::load();
                    if history.record(&text, now_secs(), cfg.max_entries) {
                        match history.save() {
                            Ok(()) => println!(
                                "CLIPBOARD_RECORDED bytes={} entries={}",
                                text.len(), history.entries.len()),
                            Err(e) => markhor_core::log(
                                "markhor-clipboard",
                                &format!("CLIPBOARD_SAVE_FAIL {}", e)),
                        }
                    }
                }
                }
            }
        } else {
            // Paused/disabled: forget the current selection
            // so resuming does not record stale text that
            // was copied while paused.
            last_sensitive = false;
            last_seen = clip.get_text_with_targets(&conn, targets.as_deref());
        }
        std::thread::sleep(std::time::Duration::from_millis(750));
    }
}

#[cfg(test)]
mod tests {
    use super::{is_sensitive_owner, owner_cache_valid};

    #[test]
    fn password_managers_excluded_others_recorded() {
        assert!(is_sensitive_owner("KeePassXC", "keepassxc"));
        assert!(is_sensitive_owner("Bitwarden", "bitwarden"));
        assert!(is_sensitive_owner("1Password", "1password"));
        assert!(is_sensitive_owner("org.gnome.Seahorse", "seahorse"));
        assert!(!is_sensitive_owner("Markpad", "markhor-notes"));
        assert!(!is_sensitive_owner("Firefox", "Navigator"));
        assert!(!is_sensitive_owner("", ""));
    }

    #[test]
    fn owner_cache_rejects_xid_reuse() {
        let cached = (42u32, "navigator".to_string(), "Firefox".to_string());
        assert!(owner_cache_valid(Some(&cached), 42, "navigator", "Firefox"));
        // Same XID, new owner app: verdict must not carry.
        assert!(!owner_cache_valid(Some(&cached), 42, "keepassxc", "KeePassXC"));
        assert!(!owner_cache_valid(None, 42, "navigator", "Firefox"));
    }
}
