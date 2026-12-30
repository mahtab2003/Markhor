// SPDX-License-Identifier: GPL-3.0-or-later
//! markhorctl — command-line control for a running Markhor session.
//!
//!   markhorctl wm tile left|right|minimise|zoom|fullscreen|close|mission-control|stage-manager
//!   markhorctl wm space <n>|space-next|space-prev
//!   markhorctl notify center|clear
//!   markhorctl launcher launchpad|spotlight|hide
//!   markhorctl theme get|set-mode <light|dark|auto>|set-accent <#rrggbb>
//!   markhorctl session status|logout
//!   markhorctl probes

fn usage() -> ! {
    eprintln!("usage: markhorctl <wm|notify|launcher|theme|session|probes|version> ...");
    eprintln!("  wm tile left|right|top|bottom|minimise|zoom|fullscreen|close|mission-control|stage-manager|space <n>|space-next|space-prev");
    eprintln!("  theme get|set-mode <light|dark|auto>|set-accent <#rrggbb>");
    std::process::exit(2);
}

/// R32: arguments were passed through unvalidated —
/// `theme set-mode darkk` (and the documented but
/// nonexistent `high-contrast`) silently switched to
/// Light while printing ok, `wm space banana` jumped to
/// Place 1, `set-accent red` saved a non-colour. A CLI
/// must refuse what it cannot do, by name.
fn valid_mode(m: &str) -> bool { matches!(m, "light" | "dark" | "auto") }
fn valid_accent(h: &str) -> bool {
    h.len() == 7 && h.starts_with('#')
        && h[1..].chars().all(|c| c.is_ascii_hexdigit())
}
fn valid_tile(s: &str) -> bool {
    matches!(s, "left" | "right" | "top" | "bottom")
}

fn print(resp: Result<serde_json::Value, std::io::Error>) {
    match resp {
        Ok(v) => {
            println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
            if v.get("ok").and_then(|o| o.as_bool()) == Some(false) { std::process::exit(1); } // S1-023
        }
        Err(e) => {
            eprintln!("markhorctl: component not reachable: {}", e);
            std::process::exit(1);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |i: usize| args.get(i).map(|s| s.as_str());
    match (get(0), get(1)) {
        (Some("wm"), Some(cmd)) => {
            let req = match cmd {
                "tile" => {
                    let side = get(2).unwrap_or_else(|| usage());
                    if !valid_tile(side) {
                        eprintln!("markhorctl: tile side must be left|right|top|bottom, got {:?}", side);
                        std::process::exit(2);
                    }
                    serde_json::json!({"cmd": "tile", "side": side})
                }
                "space" => {
                    let idx: u32 = get(2).and_then(|s| s.parse().ok())
                        .unwrap_or_else(|| usage());
                    serde_json::json!({"cmd": "space", "index": idx})
                }
                "minimise" | "zoom" | "fullscreen" | "close"
                | "mission-control" | "stage-manager"
                | "space-next" | "space-prev" | "show-desktop" => {
                    serde_json::json!({"cmd": cmd})
                }
                other => {
                    eprintln!("markhorctl: unknown wm command {:?}", other);
                    usage();
                }
            };
            print(markhor_ipc::call("wm", &req));
        }
        (Some("notify"), Some("center")) => {
            print(markhor_ipc::call("notify", &serde_json::json!({"cmd": "toggle-center"})));
        }
        (Some("notify"), Some("clear")) => {
            print(markhor_ipc::call("notify", &serde_json::json!({"cmd": "clear-history"})));
        }
        (Some("launcher"), Some(cmd @ ("launchpad" | "spotlight" | "hide"))) => {
            print(markhor_ipc::call("launcher", &serde_json::json!({"cmd": cmd})));
        }
        (Some("theme"), Some("get")) => {
            let t = markhor_theme::Theme::load();
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "name": t.name, "mode": t.mode, "accent": t.colors.accent,
                    "icon_theme": t.icon_theme, "cursor_theme": t.cursor_theme,
                    "wallpaper": markhor_theme::wallpaper::Store::load().effective_default(&t).label(),
                }))
                .unwrap_or_default()
            );
        }
        (Some("theme"), Some("set-mode")) => {
            let mode = get(2).unwrap_or_else(|| usage());
            if !valid_mode(mode) {
                eprintln!("markhorctl: mode must be light|dark|auto, got {:?}", mode);
                std::process::exit(2);
            }
            match markhor_theme::Theme::set_mode(mode) {
                Ok(()) => println!("{}", serde_json::json!({"ok": true, "mode": mode})),
                Err(e) => {
                    eprintln!("markhorctl: {}", e);
                    std::process::exit(1);
                }
            }
        }
        (Some("theme"), Some("set-accent")) => {
            let hex = get(2).unwrap_or_else(|| usage());
            if !valid_accent(hex) {
                eprintln!("markhorctl: accent must be #rrggbb, got {:?}", hex);
                std::process::exit(2);
            }
            let mut t = markhor_theme::Theme::load();
            t.colors.accent = hex.to_string();
            t.colors.selection = hex.to_string();
            match t.save() {
                Ok(()) => println!("{}", serde_json::json!({"ok": true, "accent": hex})),
                Err(e) => {
                    eprintln!("markhorctl: {}", e);
                    std::process::exit(1);
                }
            }
        }
        (Some("session"), Some(cmd @ ("status" | "logout"))) => {
            let confirmed = args.iter().any(|a| a == "--yes" || a == "yes");
            print(markhor_ipc::call("session", &serde_json::json!({"cmd": cmd, "confirmed": confirmed})));
        }
        (Some("iconcheck"), Some(root)) => {
            // Item N4 clean-root gate: resolve every .desktop
            // icon in an unpacked package root with ONLY that
            // root's paths visible to the resolver
            // (MARKHOR_ICON_ROOT). Any entry that would fall to the
            // letter tile fails the check.
            std::env::set_var("MARKHOR_ICON_ROOT", root);
            let dir = format!("{}/usr/share/applications", root);
            let mut cache = markhor_render::IconCache::new("WhiteSur");
            let mut paths: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
                .map(|rd| rd.flatten().map(|e| e.path()).collect())
                .unwrap_or_default();
            paths.retain(|p| p.extension().map(|e| e == "desktop").unwrap_or(false));
            paths.sort();
            let (mut checked, mut failed) = (0u32, 0u32);
            for p in &paths {
                let Some(app) = markhor_core::apps::parse_desktop_pub(p) else { continue };
                checked += 1;
                let direct = cache.lookup(&app.icon).is_some();
                let resolved = direct || cache.lookup_app(&app.icon, &app.categories).is_some();
                let how = if direct {
                    "image"
                } else if resolved {
                    "category"
                } else {
                    "TILE"
                };
                println!("ICONCHECK {} icon={} -> {}", app.id, app.icon, how);
                if !resolved {
                    failed += 1;
                }
            }
            if failed == 0 && checked > 0 {
                println!("ICON_CLEANROOT_OK count={}", checked);
            } else {
                println!("ICON_CLEANROOT_FAIL checked={} failed={}", checked, failed);
                std::process::exit(1);
            }
        }
        (Some("probes"), _) => {
            println!(
                "{}",
                serde_json::to_string_pretty(&markhor_core::probe::all()).unwrap_or_default()
            );
        }
        (Some("version" | "--version" | "-V"), _) => {
            println!("markhorctl {} (Markhor)", markhor_core::version());
        }
        (Some("--help" | "-h" | "help"), _) | (None, _) => {
            println!("markhorctl {} (Markhor)", markhor_core::version());
            println!("usage: markhorctl <wm|notify|launcher|theme|session|probes|version> ...");
            println!("  wm tile left|right|top|bottom|minimise|zoom|fullscreen|close|mission-control|stage-manager|space <n>|space-next|space-prev");
            println!("  theme get|set-mode <light|dark|auto>|set-accent <#rrggbb>");
        }
        _ => {
            eprintln!("markhorctl: unknown command");
            usage();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn argument_validation() {
        assert!(valid_mode("dark") && valid_mode("auto"));
        assert!(!valid_mode("darkk") && !valid_mode("high-contrast"));
        assert!(valid_accent("#0071e3") && valid_accent("#ABCDEF"));
        assert!(!valid_accent("red") && !valid_accent("#fff")
            && !valid_accent("#0071e3;rm") && !valid_accent("0071e3"));
        assert!(valid_tile("left") && !valid_tile("banana"));
    }
}
