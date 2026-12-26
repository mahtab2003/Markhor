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
        std::fs::write(path, wire).map_err(|e| e.to_string())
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
    loop {
        // Drain our own selection events so requests aimed
        // at the helper window never pile up.
        while let Ok(Some(ev)) = conn.poll_for_event() {
            clip.handle_event(&conn, &ev);
        }
        let cfg = markhor_core::clipboard::Config::load();
        if cfg.recording() {
            if let Some(text) = clip.get_text(&conn) {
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
        } else {
            // Paused/disabled: forget the current selection
            // so resuming does not record stale text that
            // was copied while paused.
            last_seen = clip.get_text(&conn);
        }
        std::thread::sleep(std::time::Duration::from_millis(750));
    }
}
