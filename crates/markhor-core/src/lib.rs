// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-core: shared paths, logging, errors and hardware probes for Markhor.

use std::path::PathBuf;

pub mod calc;
pub mod i18n;
pub mod clipboard;
pub mod login;
pub mod names;
pub mod widgets;

pub type MarkhorResult<T> = Result<T, String>;

/// User-facing / package version: the single source is the
/// repo-root VERSION file (0.1.4.1, 2026-12-24). Cargo semver
/// cannot express the four-part 0.1.4.1-style small steps the
/// owner chose (dpkg ordering 0.1.4 < 0.1.4.1 < 0.1.4.2 < 0.1.5
/// verified), so Cargo.toml stays at the 0.1.4 semver base and
/// VERSION is consumed here, by scripts/package.sh and by the
/// version test below — one file to bump per release.
pub const DISPLAY_VERSION: &str = include_str!("../../../VERSION");

pub fn version() -> &'static str {
    DISPLAY_VERSION.trim()
}

pub fn display_version(v: &str) -> &str {
    v.strip_suffix(".0").unwrap_or(v)
}

/// Night Mode display values (Control Hub toggle, v0.0.213;
/// session login re-apply, v0.0.217). Shared here — the one crate
/// both markhor-control and markhor-session already depend on — so the
/// toggle and the login re-apply can never diverge: warm gamma
/// + slightly lowered brightness when on, neutral when off.
pub const NIGHT_MODE_GAMMA: &str = "1.0:0.85:0.68";
pub const NIGHT_MODE_BRIGHTNESS: &str = "0.95";
pub const NEUTRAL_GAMMA: &str = "1.0:1.0:1.0";
pub const NEUTRAL_BRIGHTNESS: &str = "1.0";

/// ~/.config/markhor (honours $XDG_CONFIG_HOME).
pub fn config_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            let mut h = home_dir();
            h.push(".config");
            h
        });
    let old = base.join(LEGACY_NAME);
    let mut d = base;
    d.push("markhor");
    ensure_dir_once(&d, Some((&old, true)));
    d
}

/// Create a Markhor directory (and run its one-time legacy
/// migration) at most once per process per path.
/// config_dir()/data_dir() sit under every config read and
/// under LiveTheme::poll, which every app and shell surface
/// calls each loop iteration: measured 296 mkdir + marker
/// stats in 3 s of an idle Calculator (strace,
/// 2026-12-19), a syscall storm on exactly the low-spec
/// machines that feel it. Keyed by path, so a changed
/// $HOME/$XDG_* (tests, proofs) still gets its own setup.
fn ensure_dir_once(dir: &std::path::Path, legacy: Option<(&std::path::Path, bool)>) {
    static DONE: std::sync::Mutex<Option<std::collections::HashSet<std::path::PathBuf>>> =
        std::sync::Mutex::new(None);
    {
        let mut done = DONE.lock().unwrap_or_else(|e| e.into_inner());
        let set = done.get_or_insert_with(Default::default);
        if !set.insert(dir.to_path_buf()) {
            return;
        }
    }
    let _ = std::fs::create_dir_all(dir);
    // R34: Markhor's own config/data dirs hold clipboard
    // history, notification bodies and session state;
    // the default umask left them 0755 (world-readable
    // listings + 0644 files). Owner-only, like the
    // secrets store already was. Best-effort: a dir owned
    // by someone else just fails the chmod.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(
            dir, std::fs::Permissions::from_mode(0o700));
    }
    if let Some((old, rewrite)) = legacy {
        migrate_legacy_dir(old, dir, rewrite);
    }
}

pub fn config_file(name: &str) -> PathBuf {
    let mut p = config_dir();
    p.push(name);
    p
}

/// Directory for IPC sockets: $XDG_RUNTIME_DIR/markhor or /tmp/markhor-$USER.
pub fn runtime_dir() -> PathBuf {
    let mut d = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(format!(
                "/tmp/markhor-{}",
                std::env::var("USER").unwrap_or_else(|_| "user".into())
            ))
        });
    d.push("markhor");
    ensure_dir_once(&d, None);
    d
}

/// Freedesktop Trash directory: $XDG_DATA_HOME/Trash when
/// XDG_DATA_HOME is absolute (what gio/other desktops use),
/// else ~/.local/share/Trash. R12: the Dock hardcoded
/// $HOME/.local/share/Trash from a raw HOME read — a relative
/// or empty HOME made Empty Trash operate on a cwd-relative
/// path, and an XDG_DATA_HOME user got a second, invisible
/// Trash no other app shared. One helper for every caller.
pub fn trash_dir() -> PathBuf {
    match std::env::var("XDG_DATA_HOME") {
        Ok(d) if PathBuf::from(&d).is_absolute() => PathBuf::from(d).join("Trash"),
        _ => home_dir().join(".local/share/Trash"),
    }
}

/// "1 song" / "2 songs" / "0 songs" (R46: Music's status
/// read "Library: 1 songs"; the same bare-plural format sat
/// in Minder, Photos and Player). One helper so counts
/// never disagree with their noun again.
/// R158: multi-term search shared by Calendar,
/// Reminders and Contacts — every whitespace term must
/// appear in some field (whole-phrase contains missed
/// "dentist friday" for title/location split across
/// fields). A leading '+' or '#' on a term is optional
/// (phone country code / reminder tag). Empty query
/// matches everything. Case-insensitive.
pub fn multi_term_match(fields: &[&str], query: &str) -> bool {
    let lowered: Vec<String> = fields.iter().map(|f| f.to_lowercase()).collect();
    query.split_whitespace().all(|term| {
        let t = term.to_lowercase();
        let bare = t.trim_start_matches(['+', '#']);
        lowered.iter().any(|f| f.contains(&t) || f.contains(bare))
    })
}

/// R255 global number grouping: thousands separators
/// everywhere a count is shown (Finder/Photos show
/// "5,000 items", never "5000 items"). One helper;
/// count_noun — already the shared count spelling in
/// Files, Music, Photos, Contacts, Calendar — uses it,
/// so every count surface groups at once.
pub fn fmt_grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// R264 global dimensions: one "W \u{00d7} H" spelling,
/// grouped (screenshot selection, Photos/Preview info,
/// open panel, Settings wallpaper caption each
/// hand-wrote it; "2480" ungrouped beside R255 counts).
pub fn fmt_dimensions(w: u64, h: u64) -> String {
    format!("{} \u{00d7} {}", fmt_grouped(w), fmt_grouped(h))
}

pub fn count_noun(n: impl TryInto<u64>, singular: &str, plural: &str) -> String {
    let n = n.try_into().unwrap_or(u64::MAX);
    format!("{} {}", fmt_grouped(n), if n == 1 { singular } else { plural })
}

/// Standard user folders a fresh profile expects (R47:
/// on a profile with no Documents/Downloads/… — a new
/// Markhor OS user, or Markhor beside a minimal install
/// where xdg-user-dirs never ran — Minder's sidebar
/// favourites were dead clicks with no feedback, Music
/// had no library folder, screenshots had nowhere to
/// land). The session creates these once, on first run
/// only, so folders a user later deletes stay deleted.
/// `user_dirs_text` is ~/.config/user-dirs.dirs when it
/// exists: XDG_*_DIR entries (\"$HOME/…\" or absolute)
/// win over the English defaults, matching what
/// xdg-user-dirs-update would have created. Returns the
/// directories actually created.
pub fn ensure_user_dirs(home: &std::path::Path, user_dirs_text: Option<&str>) -> Vec<PathBuf> {
    let keys = [
        ("XDG_DESKTOP_DIR", "Desktop"),
        ("XDG_DOCUMENTS_DIR", "Documents"),
        ("XDG_DOWNLOAD_DIR", "Downloads"),
        ("XDG_PICTURES_DIR", "Pictures"),
        ("XDG_MUSIC_DIR", "Music"),
        ("XDG_VIDEOS_DIR", "Videos"),
    ];
    let mut created = Vec::new();
    for (key, default) in keys {
        let mut dir = home.join(default);
        if let Some(text) = user_dirs_text {
            for line in text.lines() {
                let line = line.trim();
                if let Some(rest) = line.strip_prefix(key).and_then(|r| r.strip_prefix('=')) {
                    let v = rest.trim().trim_matches('"');
                    if let Some(rel) = v.strip_prefix("$HOME/") {
                        if !rel.is_empty() && !rel.contains("..") {
                            dir = home.join(rel);
                        }
                    } else if std::path::Path::new(v).is_absolute() {
                        dir = PathBuf::from(v);
                    }
                }
            }
        }
        // Never create home itself or anything outside it
        // from a relative trick; absolute user-dirs entries
        // are the user's own declaration and are honoured.
        if dir != home && !dir.exists() && std::fs::create_dir_all(&dir).is_ok() {
            created.push(dir);
        }
    }
    created
}

/// Decode a freedesktop .trashinfo `Path=` value
/// (percent-encoded; gio writes %20 for spaces). Shared so
/// every app restores to the same original path — Photos
/// read it raw and restored into a literal "%20" folder.
pub fn trash_path_decode(s: &str) -> PathBuf {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(v) = u8::from_str_radix(hex, 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    PathBuf::from(String::from_utf8_lossy(&out).into_owned())
}

pub fn data_dir() -> PathBuf {
    let home = home_dir();
    let old = home.join(".local/share").join(LEGACY_NAME);
    let mut h = home;
    h.push(".local/share/markhor");
    ensure_dir_once(&h, Some((&old, false)));
    h
}

/// The pre-rename project directory name (v0.0.247). This is the
/// ONE place the old name lives in code, so an existing install's
/// config and data are found and copied across.
pub const LEGACY_NAME: &str = "nxdesk";

/// One-time COPY migration from the pre-rename directory
/// (v0.0.247, owner order): every file that does not already
/// exist under the new name is copied across (never moved, never
/// deleted, never overwriting anything the user already has in
/// the new directory), then a marker stops it running again.
/// File names carrying the old brand are renamed on the copy
/// (e.g. a notes `.nx-meta.json` becomes `.markhor-meta.json`).
/// With `rewrite_config` (the config directory only) TOML/JSON
/// text has old binary/package names rewritten so dock pins,
/// session components, plugin commands and paths keep working;
/// user data (notes, photos metadata, ...) is copied verbatim.
pub fn migrate_legacy_dir(old: &std::path::Path, new: &std::path::Path, rewrite_config: bool) {
    let marker = new.join(".migrated-from-legacy");
    if marker.exists() || !old.is_dir() {
        return;
    }
    fn renamed(name: &str) -> String {
        let n = name.replace("nxdesk", "markhor").replace("nxctl", "markhorctl");
        if let Some(r) = n.strip_prefix("nx-") {
            format!("markhor-{r}")
        } else if let Some(r) = n.strip_prefix(".nx-") {
            format!(".markhor-{r}")
        } else {
            n
        }
    }
    // R43: returns false on any failure so the marker is
    // only written for a complete copy — a partial
    // migration used to be marked done and never retried.
    // Symlinks are never followed (a linked dir would copy
    // from outside the legacy tree) and a pre-existing
    // destination symlink is never written through
    // (dst.exists() is false for a dangling link).
    fn walk(old: &std::path::Path, new: &std::path::Path, rewrite: bool, renamed: &dyn Fn(&str) -> String) -> bool {
        let Ok(entries) = std::fs::read_dir(old) else { return false };
        let mut ok = true;
        for e in entries {
            let Ok(e) = e else { ok = false; continue };
            let src = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            let dst = new.join(renamed(&name));
            let Ok(ft) = e.file_type() else { ok = false; continue };
            if ft.is_symlink() {
                continue;
            } else if ft.is_dir() {
                if std::fs::symlink_metadata(&dst)
                    .map(|m| m.file_type().is_symlink()).unwrap_or(false)
                {
                    continue;
                }
                if std::fs::create_dir_all(&dst).is_err() { ok = false; continue; }
                ok &= walk(&src, &dst, rewrite, renamed);
            } else if ft.is_file()
                && std::fs::symlink_metadata(&dst).is_err()
            {
                let is_config = name.ends_with(".toml") || name.ends_with(".json") || name.ends_with(".conf");
                if rewrite && is_config {
                    if let Ok(text) = std::fs::read_to_string(&src) {
                        let text = text
                            .replace("nxDesk", "Markhor")
                            .replace("nxdesk", "markhor")
                            .replace("nxctl", "markhorctl")
                            .replace("\"nx-", "\"markhor-")
                            .replace("'nx-", "'markhor-")
                            .replace("/nx-", "/markhor-")
                            .replace(" nx-", " markhor-")
                            .replace("=nx-", "=markhor-")
                            .replace("[nx-", "[markhor-");
                        ok &= write_atomic(&dst, &text).is_ok();
                        continue;
                    }
                }
                ok &= std::fs::copy(&src, &dst).is_ok();
            }
        }
        ok
    }
    if walk(old, new, rewrite_config, &renamed) {
        let _ = std::fs::write(&marker, "copied from the pre-rename directory; the old copy was left untouched\n");
    }
}

pub fn home_dir() -> PathBuf {
    // Round-6 audit: an empty or relative $HOME (a broken
    // session environment, a proof harness typo) made every
    // config/data path relative to the process cwd, so each
    // component read/wrote a different "home" depending on
    // where it was launched from. Only an absolute HOME is
    // honoured; anything else falls back like an unset one.
    match std::env::var("HOME") {
        Ok(h) if PathBuf::from(&h).is_absolute() => PathBuf::from(h),
        _ => PathBuf::from("/root"),
    }
}

/// R283 global path display: home-relative paths read
/// "~/Documents" in status lines (macOS Finder style),
/// never the full "/home/<user>/Documents" that Files,
/// Calendar, Contacts and TextEdit each printed raw.
/// Outside home (or home itself edge) stays absolute;
/// a sibling sharing the home prefix string
/// ("/home/alex2") is NOT shortened.
pub fn display_path(path: &std::path::Path) -> String {
    display_path_in(path, &home_dir())
}
pub fn display_path_in(path: &std::path::Path, home: &std::path::Path) -> String {
    if path == home { return "~".into(); }
    match path.strip_prefix(home) {
        Ok(rest) if !rest.as_os_str().is_empty() =>
            format!("~/{}", rest.to_string_lossy()),
        _ => path.to_string_lossy().into_owned(),
    }
}

pub fn log(component: &str, msg: &str) {
    eprintln!("[{}] {}", component, msg);
}

/// Default bound for a probe/helper subprocess (2026-12-29
/// hang-resilience round): nmcli/bluetoothctl/pactl/xfconf-query
/// and friends talk to D-Bus daemons that can wedge; an
/// unbounded `.output()` on one of them used to be able to
/// stall session start / a Settings paint forever. Every
/// blocking subprocess in core/session goes through
/// `run_command_timeout` (or a spawn, which never waits).
pub const COMMAND_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

/// Run `cmd` to completion, capturing stdout+stderr, killing
/// it after `timeout`. Reader threads drain both pipes while
/// we poll, so a chatty child cannot deadlock on a full pipe
/// buffer (the naive poll-then-wait_with_output shape can).
/// Timeout is an io error of kind TimedOut naming the bound;
/// callers already treat any Err as "probe unavailable".
pub fn run_command_timeout(
    cmd: &mut std::process::Command,
    timeout: std::time::Duration,
) -> std::io::Result<std::process::Output> {
    run_command_timeout_input(cmd, timeout, None)
}

/// `run_command_timeout` with a small stdin script
/// (batch A: bluetoothctl is a session shell — `select
/// <adapter>` only sticks inside one process, so power
/// on a chosen adapter must be `select …\npower on\n`
/// in a single invocation; separate argv calls silently
/// act on the default controller, or none). Input is
/// written on a thread and closed, so a child that
/// never reads cannot block the caller.
pub fn run_command_timeout_input(
    cmd: &mut std::process::Command,
    timeout: std::time::Duration,
    input: Option<&[u8]>,
) -> std::io::Result<std::process::Output> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    cmd.stdin(if input.is_some() {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        // Own process group: on timeout the whole tree dies.
        // Killing only the direct child left grandchildren
        // (sh -c 'sleep …', dbus helpers) holding the pipes,
        // and joining the reader threads then blocked for
        // the grandchild's whole lifetime (proved by test).
        .process_group(0);
    let mut child = cmd.spawn()?;
    if let (Some(bytes), Some(mut stdin)) = (input, child.stdin.take()) {
        let bytes = bytes.to_vec();
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = stdin.write_all(&bytes);
            // Dropping stdin closes it: the session
            // shell sees EOF and exits after its script.
        });
    }
    let pid = child.id() as i32;
    let (tx, rx) = std::sync::mpsc::channel::<(bool, Vec<u8>)>();
    let pipes: [(bool, Option<Box<dyn Read + Send>>); 2] = [
        (true, child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>)),
        (false, child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)),
    ];
    for (is_out, pipe) in pipes {
        let tx = tx.clone();
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut buf);
            }
            let _ = tx.send((is_out, buf));
        });
    }
    drop(tx);
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        match child.try_wait()? {
            Some(st) => break st,
            None => {
                if std::time::Instant::now() >= deadline {
                    // SIGKILL the group, reap the child, and
                    // return WITHOUT joining readers: a
                    // grandchild that escaped the group could
                    // still hold a pipe, and the caller must
                    // never wait on it.
                    extern "C" { fn kill(pid: i32, sig: i32) -> i32; }
                    unsafe { kill(-pid, 9); }
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        format!("command timed out after {}ms", timeout.as_millis()),
                    ));
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
        }
    };
    // Collect pipes with a short grace: a backgrounded
    // grandchild inheriting stdout must not hang us either.
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    for _ in 0..2 {
        match rx.recv_timeout(std::time::Duration::from_millis(500)) {
            Ok((true, buf)) => stdout = buf,
            Ok((false, buf)) => stderr = buf,
            Err(_) => break,
        }
    }
    Ok(std::process::Output { status, stdout, stderr })
}

/// Convenience: program + args, bounded by COMMAND_TIMEOUT.
pub fn command_output_timeout(
    program: &str,
    args: &[&str],
) -> std::io::Result<std::process::Output> {
    run_command_timeout(
        std::process::Command::new(program).args(args),
        COMMAND_TIMEOUT,
    )
}

/// A shipped asset group directory ("terminal", "shell", ...):
/// the installed package data first, then the repo assets next to
/// the running executable / cwd (development), mirroring the
/// icon/glyph resolution order.
pub fn asset_dir(group: &str) -> Option<PathBuf> {
    let installed = PathBuf::from(format!("/usr/share/markhor/{}", group));
    if installed.is_dir() {
        return Some(installed);
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent().and_then(|p| p.parent()).and_then(|p| p.parent()) {
            let cand = dir.join("assets").join(group);
            if cand.is_dir() {
                return Some(cand);
            }
        }
    }
    let cwd = PathBuf::from("assets").join(group);
    if cwd.is_dir() {
        return Some(cwd);
    }
    None
}

/// One xfconf property for the xfce4-terminal channel.
#[derive(Debug, Clone, PartialEq)]
pub struct XfconfProp {
    pub name: &'static str,
    pub ty: &'static str, // "string" | "bool" | "int" | "double"
    pub value: String,
}

/// Map a rendered terminalrc template to xfconf properties
/// (v0.0.54). xfce4-terminal >= 1.1 reads preferences from the
/// xfconf channel "xfce4-terminal" (kebab-case property names,
/// enum values as ints) and ignores terminalrc entirely — proven
/// against 1.1.3: the shipped profile (colours, font, hidden
/// menubar) never applied, and new tabs ran a plain shell. The
/// template stays the single source; unknown keys are skipped.
pub fn terminal_xfconf_props(rendered: &str, tab_command: &str) -> Vec<XfconfProp> {
    let mut props = Vec::new();
    let mut push = |name: &'static str, ty: &'static str, value: String| {
        props.push(XfconfProp { name, ty, value });
    };
    for line in rendered.lines() {
        let line = line.trim();
        let Some((key, value)) = line.split_once('=') else { continue };
        let value = value.trim();
        match key.trim() {
            "ColorForeground" => push("color-foreground", "string", value.into()),
            "ColorBackground" => push("color-background", "string", value.into()),
            "ColorCursor" => push("color-cursor", "string", value.into()),
            "Font" => push("font-name", "string", value.into()),
            "BackgroundMode" => push(
                "background-mode",
                "int",
                if value.contains("TRANSPARENT") { "2".into() } else { "0".into() },
            ),
            "BackgroundDarkness" => push("background-darkness", "double", value.into()),
            "MiscCursorBlinks" => push(
                "misc-cursor-blinks",
                "bool",
                if value.eq_ignore_ascii_case("true") { "true".into() } else { "false".into() },
            ),
            "CursorShape" => push(
                "misc-cursor-shape",
                "int",
                if value.contains("IBEAM") {
                    "1".into()
                } else if value.contains("UNDERLINE") {
                    "2".into()
                } else {
                    "0".into()
                },
            ),
            "ScrollingLines" => push("scrolling-lines", "int", value.into()),
            "MiscMenubarDefault" => push(
                "misc-menubar-default",
                "bool",
                if value.eq_ignore_ascii_case("true") { "true".into() } else { "false".into() },
            ),
            "MiscToolbarDefault" => push(
                "misc-toolbar-default",
                "bool",
                if value.eq_ignore_ascii_case("true") { "true".into() } else { "false".into() },
            ),
            _ => {}
        }
    }
    // New tabs (Ctrl+Shift+T) run the same split-capable shell as
    // the first tab (v0.0.54): xfce4-terminal's custom command is
    // what a new tab executes; --tab-shell honours the --plain /
    // MARKHOR_TERMINAL_NO_TMUX opt-out via the window's environment.
    push("run-custom-command", "bool", "true".into());
    push("custom-command", "string", tab_command.into());
    props
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Merge `props` into an xfconf per-channel XML document,
/// preserving properties we do not own (the user's other
/// xfce4-terminal preferences survive a profile apply).
pub fn merge_xfconf_xml(existing: &str, props: &[XfconfProp]) -> String {
    let owned: Vec<&str> = props.iter().map(|p| p.name).collect();
    let mut kept: Vec<String> = Vec::new();
    for line in existing.lines() {
        let t = line.trim();
        if t.starts_with("<property name=\"") {
            let name = t
                .strip_prefix("<property name=\"")
                .and_then(|r| r.split('"').next())
                .unwrap_or("");
            if !owned.contains(&name) {
                kept.push(format!("  {}", t));
            }
        }
    }
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\n<channel name=\"xfce4-terminal\" version=\"1.0\">\n",
    );
    // Managed marker (2026-12-29): proves a later login may
    // re-apply over this channel; a channel without it is the
    // user's own XFCE setup and is never overwritten.
    out.push_str(&format!("  <!-- {} -->\n", TERMINAL_MANAGED_MARKER));
    for line in kept {
        out.push_str(&line);
        out.push('\n');
    }
    for p in props {
        out.push_str(&format!(
            "  <property name=\"{}\" type=\"{}\" value=\"{}\"/>\n",
            p.name,
            p.ty,
            xml_escape(&p.value)
        ));
    }
    out.push_str("</channel>\n");
    out
}

/// Marker written into every terminal config file Markhor
/// creates/replaces (terminalrc comment, xfconf XML comment).
/// Its presence is the ONLY proof a file is Markhor-managed
/// and may be re-applied over at login (2026-12-29 owner
/// defect: Markhor overwrote his existing XFCE terminal
/// setup at every login). Files written by older builds have
/// no marker and are therefore treated as the user's own —
/// preserved, never touched again without explicit opt-in.
pub const TERMINAL_MANAGED_MARKER: &str = "markhor-managed-terminal-profile v1";

/// Whether the terminal profile may be written at all, and
/// why. `PreserveExisting` is the default for any account
/// that already has a terminalrc and/or an xfce4-terminal
/// xfconf channel without our marker: that is the user's
/// own XFCE setup, and Markhor leaves it byte-for-byte
/// untouched (no terminalrc, no xfconf, no gtk.css block,
/// no live xfconf-query).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalProfileDecision {
    /// Neither terminalrc nor the xfconf channel exists:
    /// a fresh account, safe to create the profile.
    Fresh,
    /// Explicit opt-in: `apply_profile = true` in Markhor's
    /// own terminal.toml (set by a Settings action).
    OptIn,
    /// Existing file(s) carry our managed marker.
    Managed,
    /// Existing unmarked user config: never overwrite.
    PreserveExisting,
}

fn terminal_paths(
    home: &std::path::Path,
    xdg_config: &std::path::Path,
) -> (PathBuf, PathBuf, PathBuf) {
    (
        home.join(".config/xfce4/terminal/terminalrc"),
        xdg_config.join("xfce4/xfconf/xfce-perchannel-xml/xfce4-terminal.xml"),
        home.join(".config/gtk-3.0/gtk.css"),
    )
}

fn xdg_config_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home_dir().join(".config"))
}

/// Explicit opt-in token: terminal.toml `apply_profile = true`.
/// Absent/false/unreadable is NOT consent.
pub fn terminal_profile_opt_in() -> bool {
    read_toml_json(&config_file("terminal.toml"))
        .get("apply_profile")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

/// Pure decision over explicit paths (unit-tested).
pub fn terminal_profile_decision_in(
    home: &std::path::Path,
    xdg_config: &std::path::Path,
    opt_in: bool,
) -> TerminalProfileDecision {
    if opt_in {
        return TerminalProfileDecision::OptIn;
    }
    let (terminalrc, xml, _) = terminal_paths(home, xdg_config);
    let state = |path: &std::path::Path| -> Option<bool> {
        // None = absent, Some(true) = managed, Some(false) = user's.
        std::fs::read_to_string(path)
            .ok()
            .map(|text| text.contains(TERMINAL_MANAGED_MARKER))
    };
    match (state(&terminalrc), state(&xml)) {
        (None, None) => TerminalProfileDecision::Fresh,
        // One managed file + the other absent: ours to maintain.
        (Some(true), None) | (None, Some(true)) | (Some(true), Some(true)) => {
            TerminalProfileDecision::Managed
        }
        // Any unmarked existing file is the user's setup.
        _ => TerminalProfileDecision::PreserveExisting,
    }
}

/// Decision for this account right now (session logging).
pub fn terminal_profile_decision() -> TerminalProfileDecision {
    terminal_profile_decision_in(&home_dir(), &xdg_config_dir(), terminal_profile_opt_in())
}

/// First-time timestamped backup of a file we are about to
/// replace/modify: `<name>.<epoch-secs>.markhor-backup`
/// beside the original. Only the FIRST backup is ever made
/// (a later opt-in re-apply must not bury the original user
/// config under newer copies, and the pristine copy is the
/// one that matters). Returns the backup path when made.
fn backup_once(path: &std::path::Path) -> Option<PathBuf> {
    if !path.is_file() {
        return None;
    }
    let parent = path.parent()?;
    let name = path.file_name()?.to_string_lossy().into_owned();
    let prefix = format!("{}.", name);
    if let Ok(entries) = std::fs::read_dir(parent) {
        for e in entries.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if n.starts_with(&prefix) && n.ends_with(".markhor-backup") {
                return None; // first backup already exists
            }
        }
    }
    let epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let dest = parent.join(format!("{}.{}.markhor-backup", name, epoch));
    std::fs::copy(path, &dest).ok().map(|_| dest)
}

/// Apply the mac-style terminal profile — ONLY when
/// `terminal_profile_decision` allows it (fresh account,
/// explicit `apply_profile = true` opt-in in terminal.toml,
/// or files already carrying our managed marker). An
/// existing unmarked terminalrc / xfconf channel is the
/// user's own XFCE setup and is left completely untouched:
/// this function returns "" and writes nothing (2026-12-29
/// owner defect — it previously overwrote all three files
/// at every login). Any existing file an allowed apply does
/// replace/modify first gets a one-time timestamped
/// `.markhor-backup`. gtk.css only ever gains/updates the
/// marked block, under the same decision. Live xfconf-query
/// sets are timeout-bounded with an overall deadline so a
/// wedged xfconfd cannot stall login. Returns the profile
/// applied, or "" when preserved / template missing.
pub fn apply_terminal_profile(
    profile: &str,
    font_family: &str,
    font_size: f64,
    darkness: f64,
    cursor_blink: bool,
    pad_px: i32,
    show_menubar: bool,
) -> String {
    let Some(dir) = asset_dir("terminal") else { return String::new() };
    apply_terminal_profile_in(
        &home_dir(),
        &xdg_config_dir(),
        &dir,
        terminal_profile_opt_in(),
        std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some(),
        profile,
        font_family,
        font_size,
        darkness,
        cursor_blink,
        pad_px,
        show_menubar,
    )
}

/// Path-explicit core of `apply_terminal_profile` (tests).
#[allow(clippy::too_many_arguments)]
pub fn apply_terminal_profile_in(
    home: &std::path::Path,
    xdg_config: &std::path::Path,
    asset_terminal_dir: &std::path::Path,
    opt_in: bool,
    live_xfconf: bool,
    profile: &str,
    font_family: &str,
    font_size: f64,
    darkness: f64,
    cursor_blink: bool,
    pad_px: i32,
    show_menubar: bool,
) -> String {
    // 2026-12-30 (owner: Markhor must never overwrite his
    // Xfce/GTK/Qt/terminal config): ONLY an explicit
    // opt-in writes these files. Fresh/Managed used to
    // write too — a profile created on a fresh account
    // still lands in ~/.config/xfce4 + gtk-3.0 and then
    // styles his later Xfce session, which is exactly
    // the cross-session pollution he ordered removed.
    // Theme application is session-scoped (XSETTINGS +
    // Markhor's own theme dir); the terminal profile is
    // the one deliberate exception, behind consent.
    if !opt_in {
        return String::new();
    }
    let tmpl_path = asset_terminal_dir.join(format!("{}.terminalrc", profile));
    let Ok(tmpl) = std::fs::read_to_string(&tmpl_path) else { return String::new() };
    let rendered = format!(
        "# {}\n# Written by Markhor only on a fresh account, explicit\n\
         # terminal.toml apply_profile=true opt-in, or over this\n\
         # marked file. Delete the marker line to take the file\n\
         # back: Markhor will then never overwrite it.\n{}",
        TERMINAL_MANAGED_MARKER,
        tmpl.replace("%FONT%", &format!("{} {}", font_family, font_size as i32))
            .replace("%DARKNESS%", &format!("{:.3}", darkness.clamp(0.30, 1.0)))
            .replace("%BLINK%", if cursor_blink { "TRUE" } else { "FALSE" })
            .replace("%MENUBAR%", if show_menubar { "TRUE" } else { "FALSE" })
    );
    let (terminalrc, xml_path, css_path) = terminal_paths(home, xdg_config);
    if let Some(parent) = terminalrc.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    backup_once(&terminalrc);
    if std::fs::write(&terminalrc, &rendered).is_err() {
        return String::new();
    }
    // xfconf channel (xfce4-terminal >= 1.1). The tab command
    // points at the installed launcher, or the dev-tree one.
    let installed = PathBuf::from("/usr/bin/markhor-terminal");
    let launcher = if installed.is_file() {
        installed
    } else {
        let cand = asset_terminal_dir.join("markhor-terminal");
        if cand.is_absolute() {
            cand
        } else {
            std::env::current_dir()
                .map(|cwd| cwd.join(&cand))
                .unwrap_or(cand)
        }
    };
    let tab_command = format!("{} --tab-shell", launcher.display());
    let props = terminal_xfconf_props(&rendered, &tab_command);
    if let Some(parent) = xml_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    backup_once(&xml_path);
    let existing = std::fs::read_to_string(&xml_path).unwrap_or_default();
    let _ = std::fs::write(&xml_path, merge_xfconf_xml(&existing, &props));
    // Live-apply through xfconf-query when a session bus exists
    // (it dbus-activates xfconfd; without a bus it would only
    // fail, and the XML above covers the next xfconfd start).
    // Bounded per call AND overall: a wedged xfconfd costs at
    // most ~3 s of the login side thread, never a hang.
    if live_xfconf {
        let deadline = std::time::Instant::now() + COMMAND_TIMEOUT;
        for p in &props {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                log("markhor-core", "TERMINAL_XFCONF_LIVE_TIMEOUT remaining props skipped (XML written)");
                break;
            }
            let _ = run_command_timeout(
                std::process::Command::new("xfconf-query").args([
                    "-c",
                    "xfce4-terminal",
                    "-p",
                    &format!("/{}", p.name),
                    "-n",
                    "-t",
                    p.ty,
                    "-s",
                    &p.value,
                ]),
                remaining.min(std::time::Duration::from_millis(500)),
            );
        }
    }
    // Padding: a marked block inside the user's gtk.css (created
    // when absent; only the marked block is ever rewritten, and
    // only under the same fresh/opt-in/managed decision above).
    if let Some(parent) = css_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let block = format!(
        "/* markhor-terminal begin */\nvte-terminal, .terminal-screen {{ padding: {}px; }}\n/* markhor-terminal end */\n",
        pad_px.max(0)
    );
    let existing = std::fs::read_to_string(&css_path).unwrap_or_default();
    let next = if let (Some(a), Some(b)) = (existing.find("/* markhor-terminal begin */"), existing.find("/* markhor-terminal end */")) {
        let end = b + "/* markhor-terminal end */".len();
        format!("{}{}{}", &existing[..a], block.trim_end(), &existing[end..])
    } else if existing.is_empty() {
        block.clone()
    } else {
        format!("{}\n{}", existing.trim_end(), block)
    };
    if next != existing {
        backup_once(&css_path);
        let _ = std::fs::write(&css_path, next);
    }
    profile.to_string()
}

/// The terminal font family: JetBrains Mono when fontconfig has
/// it, else DejaVu Sans Mono (H2's font stack).
pub fn terminal_font_family() -> String {
    // Font-dir filename scan, never an fc-list fork dumping
    // every installed font (2026-12-24 perf round: this ran
    // at session start and on Settings terminal apply).
    fn has_jetbrains(dir: &std::path::Path, depth: u32) -> bool {
        let Ok(rd) = std::fs::read_dir(dir) else { return false };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_lowercase();
            if name.contains("jetbrains") && name.contains("mono") {
                return true;
            }
            if depth > 0 && e.path().is_dir() && has_jetbrains(&e.path(), depth - 1) {
                return true;
            }
        }
        false
    }
    let mut roots = vec![
        std::path::PathBuf::from("/usr/share/fonts"),
        std::path::PathBuf::from("/usr/local/share/fonts"),
    ];
    if let Ok(home) = std::env::var("HOME") {
        roots.push(std::path::PathBuf::from(&home).join(".local/share/fonts"));
        roots.push(std::path::PathBuf::from(&home).join(".fonts"));
    }
    let has_jb = roots.iter().any(|r| has_jetbrains(r, 3));
    if has_jb {
        "JetBrains Mono".to_string()
    } else {
        "DejaVu Sans Mono".to_string()
    }
}

/// Read a TOML file into a serde_json::Value (empty object when missing/bad).
/// Menu-bar clock format token (panel.toml clock_24h,
/// default 24-hour). S14-243: saver, desktop widgets and
/// Clock read the SAME token the panel does, so flipping
/// Settings > Date & Time changes every clock, not one.
pub fn clock_24h() -> bool {
    clock_24h_setting().unwrap_or(true)
}

/// The explicit Settings > Date & Time choice, or None
/// when the user has never made one (S14-243: the lock
/// screen follows this when present and keeps its own
/// login.toml clock_format only until then).
pub fn clock_24h_setting() -> Option<bool> {
    read_toml_json(&config_file("panel.toml"))
        .get("clock_24h").and_then(|v| v.as_bool())
}

/// `date` format for the chosen clock (HH:MM or h:MM AM).
pub fn clock_date_fmt() -> &'static str {
    if clock_24h() { "+%H:%M" } else { "+%-I:%M %p" }
}

/// Format h/mi(/s) in the chosen clock format.
pub fn fmt_clock(h: u32, mi: u32, sec: Option<u32>) -> String {
    fmt_clock_as(h, mi, sec, clock_24h())
}

pub fn fmt_clock_as(h: u32, mi: u32, sec: Option<u32>, h24: bool) -> String {
    let secs = sec.map(|s| format!(":{s:02}")).unwrap_or_default();
    if h24 {
        // Zero-padded like the menu bar's +%H:%M and the
        // alarm store's HH:MM (S14-243).
        format!("{h:02}:{mi:02}{secs}")
    } else {
        let ampm = if h % 24 < 12 { "AM" } else { "PM" };
        let h12 = match h % 12 { 0 => 12, x => x };
        format!("{h12}:{mi:02}{secs} {ampm}")
    }
}

/// One TOML value as JSON, or None when JSON cannot
/// represent it. Round-6 audit: `font_size = inf` (or
/// `nan`) is valid TOML, but serde_json refuses non-finite
/// floats, so converting the whole table failed and the
/// ENTIRE file read as {} — every other setting silently
/// reverted, and the next Settings toggle rewrote the
/// file with only its own key, wiping the rest for good
/// (no .corrupt copy either: the file parsed fine).
/// Convert value by value: a non-finite float drops only
/// itself (its consumer falls back to the default for
/// that one token), datetimes become their ISO string,
/// and every sibling key survives.
fn toml_value_to_json(v: &toml::Value) -> Option<serde_json::Value> {
    match v {
        toml::Value::String(s) => Some(serde_json::Value::String(s.clone())),
        toml::Value::Integer(i) => Some(serde_json::json!(*i)),
        toml::Value::Float(f) => {
            if f.is_finite() {
                serde_json::Number::from_f64(*f).map(serde_json::Value::Number)
            } else {
                None
            }
        }
        toml::Value::Boolean(b) => Some(serde_json::Value::Bool(*b)),
        toml::Value::Datetime(d) => {
            Some(serde_json::Value::String(d.to_string()))
        }
        toml::Value::Array(a) => Some(serde_json::Value::Array(
            a.iter().filter_map(toml_value_to_json).collect())),
        toml::Value::Table(t) => Some(serde_json::Value::Object(
            t.iter()
                .filter_map(|(k, v)| {
                    toml_value_to_json(v).map(|j| (k.clone(), j))
                })
                .collect())),
    }
}

/// TOML text as a JSON object ({} when unparseable).
/// Shared by read_toml_json and markhor-theme's theme
/// merge, which had the same whole-file-loss shape.
pub fn toml_text_to_json(text: &str) -> Option<serde_json::Value> {
    let t = text.parse::<toml::Table>().ok()?;
    toml_value_to_json(&toml::Value::Table(t))
}

pub fn read_toml_json(path: &std::path::Path) -> serde_json::Value {
    // A config is a few KB; a multi-MB file at this path is
    // not a config (a stray copy, a log redirect). Reading
    // and parsing it on every consumer's poll would stall
    // the shell, so treat it as unreadable instead.
    if std::fs::metadata(path).map(|md| md.len()).unwrap_or(0)
        > 4 * 1024 * 1024
    {
        // R149: oversized read as {} with no preservation,
        // so the next read-modify-write wiped it silently
        // (same loss the corrupt path prevents). Move it
        // aside by rename — no multi-MB copy on a poll
        // path — to the first free .corrupt slot.
        preserve_oversized(path);
        return serde_json::json!({});
    }
    match std::fs::read(path) {
        Ok(bytes) => match String::from_utf8(bytes) {
            Ok(text) => match toml_text_to_json(&text) {
                Some(v) => v,
                None => {
                    // Corruption tolerance (round-3 audit): a
                    // hand-edited or torn config used to read as
                    // {} and the next read-modify-write toggle
                    // silently wiped every other key. Preserve
                    // the original beside it (once per content)
                    // so the user's settings are recoverable,
                    // then fall back to defaults.
                    preserve_corrupt(path, &text);
                    serde_json::json!({})
                }
            },
            Err(e) => {
                // Not UTF-8 at all (binary junk at the config
                // path): same preservation, byte for byte,
                // before any writer replaces it.
                preserve_corrupt_bytes(path, e.as_bytes());
                serde_json::json!({})
            }
        },
        Err(_) => serde_json::json!({}),
    }
}

/// Copy a corrupt config to `<name>.corrupt` (or
/// `.corrupt-1`, `-2`, ... when a different corrupt copy
/// already sits there). Best effort; never overwrites a
/// previous preserved copy.
/// Public for markhor-appkit's JSON stores (round-4 audit:
/// a torn calendar/reminders/contacts store read as empty
/// and the next save wiped it; same preservation as config).
pub fn preserve_corrupt(path: &std::path::Path, text: &str) {
    if text.trim().is_empty() { return; }
    preserve_corrupt_bytes(path, text.as_bytes());
}

/// Byte twin of [`preserve_corrupt`] for a config that is
/// not even UTF-8.
pub fn preserve_corrupt_bytes(path: &std::path::Path, bytes: &[u8]) {
    if bytes.iter().all(|b| b.is_ascii_whitespace()) { return; }
    for n in 0..16 {
        let suffix = if n == 0 { "corrupt".to_string() }
            else { format!("corrupt-{}", n) };
        let mut name = path.file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_else(|| "config".into());
        name.push('.');
        name.push_str(&suffix);
        let dest = path.with_file_name(name);
        match std::fs::read(&dest) {
            Ok(existing) if existing == bytes => return,
            Ok(_) => continue,
            Err(_) => {
                let _ = std::fs::write(&dest, bytes);
                return;
            }
        }
    }
}

/// Move an oversized config aside to `<name>.corrupt`
/// (first free slot), never overwriting a preserved
/// copy. Best effort.
fn preserve_oversized(path: &std::path::Path) {
    for n in 0..16 {
        let suffix = if n == 0 { "corrupt".to_string() }
            else { format!("corrupt-{}", n) };
        let mut name = path.file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_else(|| "config".into());
        name.push('.');
        name.push_str(&suffix);
        let dest = path.with_file_name(name);
        if !dest.exists() {
            let _ = std::fs::rename(path, &dest);
            return;
        }
    }
}

/// Atomic file replace: unique temp in the same
/// directory, write + fsync, rename over the target.
/// A crash or a second writer can never leave a torn
/// file, and concurrent writers never share a temp name.
pub fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    write_atomic_mode(path, text, None)
}

/// write_atomic with an explicit mode for sensitive
/// contents (notification history: message bodies/OTPs
/// were 0644). `None` keeps the replaced file's mode.
pub fn write_atomic_mode(
    path: &std::path::Path, text: &str, mode: Option<u32>,
) -> std::io::Result<()> {
    write_atomic_bytes_mode(path, text.as_bytes(), mode)
}

/// Byte twin of [`write_atomic`] (config backup/restore
/// copies binary files too, e.g. wallpaper images).
pub fn write_atomic_bytes(
    path: &std::path::Path, bytes: &[u8],
) -> std::io::Result<()> {
    write_atomic_bytes_mode(path, bytes, None)
}

pub fn write_atomic_bytes_mode(
    path: &std::path::Path, bytes: &[u8], mode: Option<u32>,
) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    static SEQ: std::sync::atomic::AtomicU64 =
        std::sync::atomic::AtomicU64::new(0);
    // R34: the temp name is predictable (pid+seq) and
    // File::create follows symlinks — a pre-planted
    // symlink at the temp path wrote through to its
    // target. create_new refuses anything pre-existing;
    // retry with the next seq on collision.
    let mut tmp = path.to_path_buf();
    let mut f = None;
    for _ in 0..16 {
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos()).unwrap_or(0);
        tmp = path.with_extension(format!(
            "tmp-{}-{}-{}", std::process::id(), seq, nanos));
        match std::fs::OpenOptions::new()
            .write(true).create_new(true).open(&tmp)
        {
            Ok(file) => { f = Some(file); break; }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    let mut f = f.ok_or_else(|| std::io::Error::new(
        std::io::ErrorKind::AlreadyExists, "atomic temp name collision"))?;
    let result = (|| -> std::io::Result<()> {
        f.write_all(bytes)?;
        // Round-6 audit: the rename replaced the file with
        // the temp's default 0644, silently dropping a
        // user's chmod 600 on a config. Carry the replaced
        // file's permissions over (explicit mode wins).
        #[cfg(unix)]
        if let Some(m) = mode {
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(std::fs::Permissions::from_mode(m));
        } else if let Ok(md) = std::fs::metadata(path) {
            let _ = f.set_permissions(md.permissions());
        }
        #[cfg(not(unix))]
        if let Ok(md) = std::fs::metadata(path) {
            let _ = f.set_permissions(md.permissions());
        }
        f.sync_all()?;
        drop(f);
        std::fs::rename(&tmp, path)?;
        // Fsync the directory so the rename itself survives
        // a power cut, not just the file contents.
        if let Some(parent) = path.parent() {
            if let Ok(d) = std::fs::File::open(parent) {
                let _ = d.sync_all();
            }
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// R40: bound a disk cache directory. Evict oldest-mtime
/// regular files (recursively, never following symlinked
/// dirs — eviction must not delete outside the cache)
/// until total size is at or under `cap_bytes`. Returns
/// (before, after) byte totals. Maps tiles already had
/// this logic privately; thumbs/photo-thumbs/podcast
/// art/PDF renders grew without bound (one file per
/// source path+mtime+size, forever).
pub fn prune_cache_dir(dir: &std::path::Path, cap_bytes: u64) -> (u64, u64) {
    let mut files: Vec<(std::path::PathBuf, u64, std::time::SystemTime)> =
        Vec::new();
    let mut total = 0u64;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        if let Ok(rd) = std::fs::read_dir(&d) {
            for e in rd.flatten() {
                let is_real_dir =
                    e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                if is_real_dir {
                    stack.push(e.path());
                } else if e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                    if let Ok(md) = e.metadata() {
                        total += md.len();
                        files.push((e.path(), md.len(),
                            md.modified().unwrap_or(std::time::UNIX_EPOCH)));
                    }
                }
            }
        }
    }
    let before = total;
    files.sort_by_key(|f| f.2);
    for (path, len, _) in files {
        if total <= cap_bytes {
            break;
        }
        if std::fs::remove_file(&path).is_ok() {
            total -= len;
        }
    }
    (before, total)
}

/// Throttled prune for cache-write paths: scanning the
/// directory on every write is O(n) per thumbnail
/// (O(n^2) over a library import). Prune on 1 of every
/// `every` calls per process; the cap is a bound, not
/// an exact quota, so overshoot by <every> files.
pub fn prune_cache_dir_throttled(dir: &std::path::Path, cap_bytes: u64,
                                 every: u64) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static CALLS: AtomicU64 = AtomicU64::new(0);
    let n = CALLS.fetch_add(1, Ordering::Relaxed);
    if every <= 1 || n % every == 0 {
        prune_cache_dir(dir, cap_bytes);
    }
}

/// Write a JSON value as TOML (best effort; used for component config files
/// whose schema is flat tables of scalars / string arrays).
pub fn write_toml_json(path: &std::path::Path, value: &serde_json::Value) -> std::io::Result<()> {
    // TOML has no null: a single null-valued key (an unset Option,
    // e.g. the Dock's icon_size) used to fail the whole table
    // conversion, and unwrap_or_default silently wrote an EMPTY
    // file — wiping the component's config on disk (found by the
    // v0.0.14 P7 pin proof: save_cfg emptied dock.toml, so the P3
    // autohide edit then silently no-opped). Drop nulls instead.
    let mut value = value.clone();
    if let Some(obj) = value.as_object_mut() {
        obj.retain(|_, v| !v.is_null());
    }
    // A value TOML cannot represent (nested null, mixed
    // array) is an error, never an empty file: writing
    // "" here wiped the whole config (round-3 audit).
    let table: toml::Table = serde_json::from_value(value)
        .map_err(|e| std::io::Error::new(
            std::io::ErrorKind::InvalidData, e.to_string()))?;
    let text = toml::to_string_pretty(&table)
        .map_err(|e| std::io::Error::new(
            std::io::ErrorKind::InvalidData, e.to_string()))?;
    // Round-4: most callers `let _ =` this; a read-only
    // config dir made every toggle look applied until it
    // reverted at restart. At least leave a log line.
    write_atomic(path, &text).map_err(|e| {
        eprintln!("[markhor-core] config write {} failed: {}", path.display(), e);
        e
    })
}

/// Hardware probes: honest Available / Unavailable answers, never faked.
pub mod probe {
    use serde_json::{json, Value};
    use std::path::Path;

    #[derive(Debug, Clone)]
    pub enum Probe {
        Available(Value),
        Unavailable(String),
    }

    impl Probe {
        pub fn available(&self) -> bool {
            matches!(self, Probe::Available(_))
        }
        pub fn to_json(&self, name: &str) -> Value {
            match self {
                Probe::Available(v) => json!({"name": name, "state": "available", "detail": v}),
                Probe::Unavailable(r) => {
                    json!({"name": name, "state": "unavailable", "reason": r})
                }
            }
        }
    }

    fn read_trim(p: &Path) -> String {
        std::fs::read_to_string(p).unwrap_or_default().trim().to_string()
    }

    fn cmd_exists(name: &str) -> bool {
        // PATH lookup, never a `which` fork (2026-12-24 perf
        // round: panel startup forked which 10x).
        crate::which(name)
    }

    fn system_bus_present() -> bool {
        Path::new("/run/dbus/system_bus_socket").exists()
    }

    // ---- Battery ------------------------------------------------------------
    // Item J1: /sys/class/power_supply/* (type/capacity/status),
    // readable inside a proot when /sys is bound. The detail
    // names the exact device + source so labels stay truthful.

    pub fn battery() -> Probe {
        battery_at(Path::new("/sys/class/power_supply"))
    }

    pub fn battery_at(dir: &Path) -> Probe {
        // R38: aggregate ALL batteries (dual-battery
        // laptops reported only whichever readdir yielded
        // first — panel %, low-power automation and About
        // all read this). Percent is energy-weighted when
        // every battery reports energy_now/full, else
        // charge-weighted, else the mean capacity; clamped
        // 0..=100 (sysfs capacity can read 101+ briefly).
        // No readable capacity anywhere = percent -1
        // (unknown, never invented). Status precedence:
        // Discharging > Charging > Not charging > Full.
        let mut batts: Vec<std::path::PathBuf> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let p = e.path();
                if read_trim(&p.join("type")) == "Battery" {
                    batts.push(p);
                }
            }
        }
        if batts.is_empty() {
            return Probe::Unavailable(
                "no battery device in /sys/class/power_supply".into());
        }
        batts.sort();
        let read_i = |p: &Path, n: &str| -> Option<i64> {
            read_trim(&p.join(n)).parse::<i64>().ok()
        };
        let weighted = |now: &str, full: &str| -> Option<i64> {
            let (mut n_sum, mut f_sum) = (0i64, 0i64);
            for p in &batts {
                n_sum += read_i(p, now)?;
                f_sum += read_i(p, full)?;
            }
            if f_sum > 0 { Some(n_sum * 100 / f_sum) } else { None }
        };
        let capacities: Vec<i64> = batts.iter()
            .filter_map(|p| read_i(p, "capacity")).collect();
        let percent = weighted("energy_now", "energy_full")
            .or_else(|| weighted("charge_now", "charge_full"))
            .or_else(|| if capacities.is_empty() { None } else {
                Some(capacities.iter().sum::<i64>()
                    / capacities.len() as i64)
            })
            .map(|p| p.clamp(0, 100))
            .unwrap_or(-1);
        let statuses: Vec<String> = batts.iter()
            .map(|p| read_trim(&p.join("status"))).collect();
        let status = ["Discharging", "Charging", "Not charging", "Full"]
            .iter()
            .find(|want| statuses.iter().any(|s| s == *want))
            .map(|s| s.to_string())
            .unwrap_or_else(|| statuses.first().cloned().unwrap_or_default());
        let name = batts[0].file_name().unwrap_or_default()
            .to_string_lossy().to_string();
        Probe::Available(json!({
            "percent": percent,
            "status": status,
            "device": name,
            "devices": batts.len(),
            "source": format!("/sys/class/power_supply/{}", name),
        }))
    }

    // ---- Backlight ----------------------------------------------------------
    // Item J1: real current % always; the slider may only act
    // when the brightness file is writable by THIS user —
    // otherwise the label says "controlled by host" (proot:
    // /sys is bound read-only for brightness).

    pub fn backlight() -> Probe {
        backlight_at(Path::new("/sys/class/backlight"))
    }

    pub fn backlight_at(dir: &Path) -> Probe {
        if let Ok(mut entries) = std::fs::read_dir(dir) {
            if let Some(e) = entries.next().and_then(|e| e.ok()) {
                let p = e.path();
                let cur: i64 = read_trim(&p.join("brightness")).parse().unwrap_or(-1);
                let max: i64 = read_trim(&p.join("max_brightness")).parse().unwrap_or(-1);
                let percent = if cur >= 0 && max > 0 { cur * 100 / max } else { -1 };
                // Writability probe: opening O_WRONLY changes
                // nothing; it only proves the access check the
                // kernel would apply to a real write.
                let writable = std::fs::OpenOptions::new().write(true).open(p.join("brightness")).is_ok();
                let name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                return Probe::Available(json!({
                    "device": name,
                    "brightness": cur,
                    "max": max,
                    "percent": percent,
                    "writable": writable,
                    "note": if writable { "" } else { "controlled by host" },
                    "source": format!("/sys/class/backlight/{}", name),
                }));
            }
        }
        Probe::Unavailable("no backlight device in /sys/class/backlight".into())
    }

    // ---- Wi-Fi --------------------------------------------------------------
    // Item J1: probe ALL realistic sources before declaring
    // absence — NetworkManager (only when a system bus exists),
    // /proc/net/wireless, /sys/class/net/*/wireless + operstate,
    // and `iw` for the SSID. Without a manager the interface is
    // reported as host-managed; control is never claimed.

    /// Parse /proc/net/wireless: (interface, link quality) rows.
    pub fn parse_wireless(text: &str) -> Vec<(String, f64)> {
        let mut out = Vec::new();
        for line in text.lines().skip(2) {
            let Some((iface, rest)) = line.split_once(':') else { continue };
            let iface = iface.trim().to_string();
            if iface.is_empty() {
                continue;
            }
            let link: f64 = rest.split_whitespace().nth(1).and_then(|s| s.trim_end_matches('.').parse().ok()).unwrap_or(0.0);
            out.push((iface, link));
        }
        out
    }

    pub fn wifi() -> Probe {
        wifi_at(Path::new("/sys/class/net"), Path::new("/proc/net/wireless"))
    }

    /// Parse `nmcli -t -f DEVICE,TYPE,STATE,CONNECTION
    /// device status` rows: (device, type, state, conn).
    /// Pure. r300fix: the panel icon derived "connected"
    /// only from `iw` SSID, so without iw (not in package
    /// Recommends) a connected Wi-Fi showed slashed-off.
    pub fn parse_nmcli_device_status(text: &str)
        -> Vec<(String, String, String, String)> {
        text.lines().filter_map(|l| {
            let f = crate::hw::split_nmcli_terse(l);
            if f.len() < 4 || f[0].is_empty() { return None; }
            Some((f[0].clone(), f[1].clone(), f[2].clone(), f[3].clone()))
        }).collect()
    }

    pub fn wifi_at(sys_net: &Path, proc_wireless: &Path) -> Probe {
        let mut ifaces: Vec<String> = Vec::new();
        if let Ok(text) = std::fs::read_to_string(proc_wireless) {
            for (name, _) in parse_wireless(&text) {
                if !ifaces.contains(&name) {
                    ifaces.push(name);
                }
            }
        }
        if let Ok(entries) = std::fs::read_dir(sys_net) {
            for e in entries.flatten() {
                if e.path().join("wireless").exists() {
                    let n = e.file_name().to_string_lossy().to_string();
                    if !ifaces.contains(&n) {
                        ifaces.push(n);
                    }
                }
            }
        }
        if ifaces.is_empty() {
            return Probe::Unavailable("no wireless interface in /proc/net/wireless or /sys/class/net".into());
        }
        // NetworkManager first (r300fix): STATE+CONNECTION
        // is the truth for connected/SSID, no iw needed.
        let mut managed = "host".to_string();
        let mut nm: Vec<(String, String, String, String)> = Vec::new();
        if system_bus_present() && cmd_exists("nmcli") {
            if let Ok(out) = crate::command_output_timeout("nmcli",
                &["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "device", "status"]) {
                nm = parse_nmcli_device_status(
                    &String::from_utf8_lossy(&out.stdout));
                if nm.iter().any(|(d, _, _, _)| ifaces.contains(d)) {
                    managed = "NetworkManager".to_string();
                }
            }
        }
        // Prefer the connected wifi iface, then any NM wifi
        // iface, then the first sysfs iface.
        let pick = nm.iter()
            .find(|(d, ty, st, _)| ty == "wifi" && st == "connected"
                && ifaces.contains(d))
            .or_else(|| nm.iter().find(|(d, ty, _, _)| ty == "wifi"
                && ifaces.contains(d)));
        let iface = pick.map(|(d, _, _, _)| d.clone())
            .unwrap_or_else(|| ifaces[0].clone());
        let nm_row = nm.iter().find(|(d, _, _, _)| *d == iface);
        let connected_nm = nm_row
            .map(|(_, _, st, _)| st == "connected").unwrap_or(false);
        let mut ssid = nm_row
            .filter(|(_, _, st, c)| st == "connected" && c != "--")
            .map(|(_, _, _, c)| c.clone()).unwrap_or_default();
        // iw fallback (host-managed / no NM).
        if ssid.is_empty() && cmd_exists("iw") {
            if let Ok(out) = crate::command_output_timeout("iw", &["dev", &iface, "info"]) {
                for line in String::from_utf8_lossy(&out.stdout).lines() {
                    if let Some(v) = line.trim().strip_prefix("ssid ") {
                        ssid = v.trim().to_string();
                    }
                }
            }
        }
        let operstate = read_trim(&sys_net.join(&iface).join("operstate"));
        let connected = connected_nm || !ssid.is_empty()
            || operstate == "up";
        // Radio state: NM unavailable/unmanaged rows and
        // operstate down read as off only when NM says so.
        let nm_state = nm_row.map(|(_, _, st, _)| st.clone())
            .unwrap_or_default();
        let radio_on = !(nm_state == "unavailable"
            || nm_state == "unmanaged" && operstate == "down");
        Probe::Available(json!({
            "interface": iface,
            "state": if !nm_state.is_empty() { nm_state }
                else if operstate.is_empty() { "unknown".to_string() }
                else { operstate },
            "manager": managed,
            "ssid": ssid,
            "connected": connected,
            "radio_on": radio_on,
            "source": "/proc/net/wireless + /sys/class/net + nmcli",
        }))
    }

    // ---- Bluetooth ----------------------------------------------------------
    // Item J1: /sys/class/bluetooth controllers first; powered
    // state from bluetoothctl only when a system bus exists;
    // otherwise the controller is host-managed.

    pub fn bluetooth() -> Probe {
        bluetooth_at(Path::new("/sys/class/bluetooth"))
    }

    pub fn bluetooth_at(sys_bt: &Path) -> Probe {
        let mut controllers: Vec<String> = Vec::new();
        if let Ok(entries) = std::fs::read_dir(sys_bt) {
            for e in entries.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if n.starts_with("hci") {
                    controllers.push(n);
                }
            }
        }
        controllers.sort();
        if let Some(first) = controllers.into_iter().next() {
            let mut powered: Option<bool> = None;
            let mut connected = false;
            if system_bus_present() && cmd_exists("bluetoothctl") {
                // r300fix: ask THIS controller (multi-adapter
                // machines: bare `show` reports the default,
                // sysfs picked hci0 — icon disagreed).
                let addr = read_trim(&sys_bt.join(&first).join("address"));
                let args: Vec<&str> = if addr.is_empty() {
                    vec!["show"]
                } else { vec!["show", &addr] };
                if let Ok(out) = crate::command_output_timeout("bluetoothctl", &args) {
                    let text = String::from_utf8_lossy(&out.stdout);
                    if text.contains("Powered: yes") {
                        powered = Some(true);
                    } else if text.contains("Powered: no") {
                        powered = Some(false);
                    }
                }
                // A connected device means Bluetooth is in
                // use even if a stale powered read says no
                // (Control Hub already treated it so; the
                // panel icon did not).
                if let Ok(out) = crate::command_output_timeout(
                    "bluetoothctl", &["devices", "Connected"]) {
                    connected = String::from_utf8_lossy(&out.stdout)
                        .lines().any(|l| l.starts_with("Device "));
                }
            }
            return Probe::Available(json!({
                "controller": first,
                "powered": powered,
                "connected": connected,
                "manager": if powered.is_some() { "bluetoothd" } else { "host" },
                "source": "/sys/class/bluetooth",
            }));
        }
        if cmd_exists("bluetoothctl") || cmd_exists("hciconfig") {
            Probe::Unavailable("no Bluetooth controller in /sys/class/bluetooth (Bluetooth tools are installed)".into())
        } else {
            Probe::Unavailable("no Bluetooth controller present".into())
        }
    }

    // ---- Sound --------------------------------------------------------------
    // Item J1: PulseAudio/PipeWire via pactl (or the runtime
    // socket when pactl is absent), then ALSA cards + amixer,
    // else the honest shared-with-session answer.

    /// First `[NN%]` percentage in `amixer get` output.
    pub fn parse_amixer(text: &str) -> Option<i64> {
        for token in text.split(|c: char| c == '[' || c == ']') {
            if let Some(p) = token.strip_suffix('%') {
                if let Ok(v) = p.trim().parse::<i64>() {
                    return Some(v);
                }
            }
        }
        None
    }

    /// Card short names from /proc/asound/cards content.
    pub fn parse_asound_cards(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        for line in text.lines() {
            if let Some((_, rest)) = line.split_once("]:") {
                let name = rest.trim().split_whitespace().next().unwrap_or("").to_string();
                if !name.is_empty() {
                    out.push(name);
                }
            }
        }
        out
    }

    pub fn sound() -> Probe {
        sound_at(Path::new("/proc/asound/cards"))
    }

    pub fn sound_at(asound_cards: &Path) -> Probe {
        if cmd_exists("pactl") {
            if let Ok(out) = crate::command_output_timeout(
                "pactl",
                &["get-sink-volume", "@DEFAULT_SINK@"],
            ) {
                if out.status.success() {
                    return Probe::Available(json!({
                        "backend": "PulseAudio/PipeWire",
                        "volume_raw": String::from_utf8_lossy(&out.stdout).trim(),
                        "source": "pactl",
                    }));
                }
            }
            return Probe::Unavailable("pactl present but audio server not responding".into());
        }
        // Pulse socket shared into the session (the proot case)
        // but no pactl to control it with.
        let pulse_socket = std::env::var("PULSE_SERVER").is_ok()
            || std::env::var("XDG_RUNTIME_DIR").map(|d| Path::new(&d).join("pulse/native").exists()).unwrap_or(false);
        if pulse_socket {
            return Probe::Available(json!({
                "backend": "PulseAudio/PipeWire (socket shared with this session; pactl not installed)",
                "volume_raw": "",
                "source": "pulse runtime socket",
            }));
        }
        if let Ok(text) = std::fs::read_to_string(asound_cards) {
            let cards = parse_asound_cards(&text);
            if !cards.is_empty() {
                let vol = if cmd_exists("amixer") {
                    crate::command_output_timeout("amixer", &["get", "Master"])
                        .ok()
                        .and_then(|o| parse_amixer(&String::from_utf8_lossy(&o.stdout)))
                } else {
                    None
                };
                return Probe::Available(json!({
                    "backend": "ALSA",
                    "cards": cards,
                    "volume_percent": vol,
                    "volume_raw": vol.map(|v| format!("{}%", v)).unwrap_or_default(),
                    "source": "/proc/asound/cards",
                }));
            }
        }
        Probe::Unavailable("No audio device shared with this session".into())
    }

    pub fn all() -> Value {
        json!({
            "battery": battery().to_json("battery"),
            "backlight": backlight().to_json("backlight"),
            "wifi": wifi().to_json("wifi"),
            "bluetooth": bluetooth().to_json("bluetooth"),
            "sound": sound().to_json("sound"),
        })
    }

    /// Item J2: one diagnosable line per hardware feature for
    /// the session log — what was found, via which source, or
    /// why not.
    pub fn summary_lines() -> Vec<String> {
        let fmt = |name: &str, p: Probe| -> String {
            match p {
                Probe::Available(v) => {
                    let src = v.get("source").and_then(|s| s.as_str()).unwrap_or("probe");
                    let extra = match name {
                        "battery" => format!(" {}% ({})", v.get("percent").and_then(|x| x.as_i64()).unwrap_or(-1), v.get("status").and_then(|x| x.as_str()).unwrap_or("?")),
                        "backlight" => format!(" {}%{}", v.get("percent").and_then(|x| x.as_i64()).unwrap_or(-1), if v.get("writable").and_then(|x| x.as_bool()).unwrap_or(false) { "" } else { " (controlled by host)" }),
                        "wifi" => format!(" {} state={} managed={}", v.get("interface").and_then(|x| x.as_str()).unwrap_or("?"), v.get("state").and_then(|x| x.as_str()).unwrap_or("?"), v.get("manager").and_then(|x| x.as_str()).unwrap_or("?")),
                        "bluetooth" => format!(" {} managed={}", v.get("controller").and_then(|x| x.as_str()).unwrap_or("?"), v.get("manager").and_then(|x| x.as_str()).unwrap_or("?")),
                        "sound" => format!(" backend={}", v.get("backend").and_then(|x| x.as_str()).unwrap_or("?")),
                        _ => String::new(),
                    };
                    format!("HW {}: available via {}{}", name, src, extra)
                }
                Probe::Unavailable(r) => format!("HW {}: unavailable — {}", name, r),
            }
        };
        vec![
            fmt("battery", battery()),
            fmt("backlight", backlight()),
            fmt("wifi", wifi()),
            fmt("bluetooth", bluetooth()),
            fmt("sound", sound()),
        ]
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::path::PathBuf;

        fn fixture_dir(tag: &str) -> PathBuf {
            let d = std::env::temp_dir().join(format!("nxprobe-{}-{}", tag, std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            d
        }

        #[test]
        fn wireless_parser_reads_interfaces() {
            let text = "Inter-| sta-|   Quality        |   Discarded packets               | Missed | WE\n face | tus | link level noise |  nwid  crypt   frag  retry   misc | beacon | 22\n wlan0: 0000   70.  -39.  -256        0      0      0      0      0        0\n";
            let rows = parse_wireless(text);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].0, "wlan0");
            assert_eq!(rows[0].1, 70.0);
        }

        #[test]
        fn amixer_parser_reads_percent() {
            let text = "Simple mixer control 'Master',0\n  Front Left: Playback 65536 [100%] [on]\n";
            assert_eq!(parse_amixer(text), Some(100));
            assert_eq!(parse_amixer("no levels here"), None);
        }

        #[test]
        fn asound_cards_parser_reads_names() {
            let text = " 0 [PCH            ]: HDA-Intel - HDA Intel PCH\n                      HDA Intel PCH at 0xf000\n";
            assert_eq!(parse_asound_cards(text), vec!["HDA-Intel".to_string()]);
        }

        #[test]
        fn battery_fixture_reports_percent_and_status() {
            let root = fixture_dir("battery");
            let bat = root.join("BAT0");
            std::fs::create_dir_all(&bat).unwrap();
            std::fs::write(bat.join("type"), "Battery\n").unwrap();
            std::fs::write(bat.join("capacity"), "54\n").unwrap();
            std::fs::write(bat.join("status"), "Discharging\n").unwrap();
            match battery_at(&root) {
                Probe::Available(v) => {
                    assert_eq!(v.get("percent").and_then(|x| x.as_i64()), Some(54));
                    assert_eq!(v.get("status").and_then(|x| x.as_str()), Some("Discharging"));
                    assert_eq!(v.get("device").and_then(|x| x.as_str()), Some("BAT0"));
                }
                other => panic!("expected Available, got {:?}", other),
            }
            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn battery_fixture_aggregates_dual_battery() {
            // R38: BAT0 30/100 Wh + BAT1 90/100 Wh = 60%
            // energy-weighted (mean capacity would be 60
            // here too, so make capacities disagree: the
            // weighted value must win). One discharging +
            // one full = Discharging.
            let root = fixture_dir("battery-dual");
            for (name, cap, now, full, status) in [
                ("BAT0", "10", "30000000", "100000000", "Discharging"),
                ("BAT1", "90", "90000000", "100000000", "Full"),
            ] {
                let bat = root.join(name);
                std::fs::create_dir_all(&bat).unwrap();
                std::fs::write(bat.join("type"), "Battery\n").unwrap();
                std::fs::write(bat.join("capacity"), cap).unwrap();
                std::fs::write(bat.join("energy_now"), now).unwrap();
                std::fs::write(bat.join("energy_full"), full).unwrap();
                std::fs::write(bat.join("status"), status).unwrap();
            }
            match battery_at(&root) {
                Probe::Available(v) => {
                    assert_eq!(v.get("percent").and_then(|x| x.as_i64()), Some(60));
                    assert_eq!(v.get("status").and_then(|x| x.as_str()), Some("Discharging"));
                    assert_eq!(v.get("devices").and_then(|x| x.as_u64()), Some(2));
                }
                other => panic!("expected Available, got {:?}", other),
            }
            // Capacity over 100 clamps; unreadable = -1.
            std::fs::write(root.join("BAT0/capacity"), "104").unwrap();
            std::fs::remove_file(root.join("BAT0/energy_now")).unwrap();
            std::fs::remove_file(root.join("BAT1/energy_now")).unwrap();
            std::fs::write(root.join("BAT1/capacity"), "100").unwrap();
            match battery_at(&root) {
                Probe::Available(v) => assert_eq!(
                    v.get("percent").and_then(|x| x.as_i64()), Some(100)),
                other => panic!("expected Available, got {:?}", other),
            }
            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn backlight_fixture_reports_percent() {
            let root = fixture_dir("backlight");
            let dev = root.join("intel_backlight");
            std::fs::create_dir_all(&dev).unwrap();
            std::fs::write(dev.join("brightness"), "400\n").unwrap();
            std::fs::write(dev.join("max_brightness"), "1000\n").unwrap();
            match backlight_at(&root) {
                Probe::Available(v) => {
                    assert_eq!(v.get("percent").and_then(|x| x.as_i64()), Some(40));
                    assert_eq!(v.get("brightness").and_then(|x| x.as_i64()), Some(400));
                }
                other => panic!("expected Available, got {:?}", other),
            }
            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        fn nmcli_device_status_connected_ssid() {
            // r300fix: connected Wi-Fi must read connected
            // from NM alone (no iw on the machine).
            let rows = parse_nmcli_device_status(
                "wlan0:wifi:connected:Home\\:Net\neth0:ethernet:unavailable:--\nwlan1:wifi:disconnected:--\n");
            assert_eq!(rows.len(), 3);
            assert_eq!(rows[0].2, "connected");
            assert_eq!(rows[0].3, "Home:Net");
            assert_eq!(rows[2].3, "--");
        }

        #[test]
        fn wifi_fixture_reports_host_managed_interface() {
            // No system bus in the test environment: the
            // interface must come back host-managed, never
            // "no Wi-Fi".
            let root = fixture_dir("wifi");
            let net = root.join("net");
            let wlan = net.join("wlan0");
            std::fs::create_dir_all(wlan.join("wireless")).unwrap();
            std::fs::write(wlan.join("operstate"), "up\n").unwrap();
            let procw = root.join("wireless");
            std::fs::write(&procw, "Inter-| sta-|   Quality\n face | tus | link\n wlan0: 0000   70.  -39.  -256 0 0 0 0 0 0\n").unwrap();
            match wifi_at(&net, &procw) {
                Probe::Available(v) => {
                    assert_eq!(v.get("interface").and_then(|x| x.as_str()), Some("wlan0"));
                    assert_eq!(v.get("state").and_then(|x| x.as_str()), Some("up"));
                    assert_eq!(v.get("connected").and_then(|x| x.as_bool()), Some(true));
                }
                other => panic!("expected Available, got {:?}", other),
            }
            let _ = std::fs::remove_dir_all(&root);
        }
    }
}

/// v0.0.213 hardware control backends (owner: top-bar/CC
/// were read-only). Real commands only: nmcli, bluetoothctl,
/// pactl/amixer, backlight sysfs / sim fixture helper.
/// Every failure returns the backend's own error text.
pub mod hw {
    #[derive(Debug, Clone)]
    pub struct WifiNetwork { pub ssid: String, pub signal: i32, pub security: String, pub active: bool }
    #[derive(Debug, Clone)]
    pub struct BtDevice {
        /// Friendly primary name ("Unknown device" when
        /// BlueZ only knows the MAC — v0.0.228 audit C §3).
        pub name: String,
        pub mac: String,
        pub connected: bool,
        pub paired: bool,
        /// Friendly kind from the BlueZ Icon class
        /// ("Headphones"…), empty when unknown.
        pub kind: String,
        /// v0.0.231: BlueZ Trusted flag (auto-connect
        /// without asking) from `bluetoothctl info`.
        pub trusted: bool,
        /// v0.0.231: battery % when the device reports
        /// one ("Battery Percentage: 0x50 (80)"), else
        /// None — never invented.
        pub battery: Option<i32>,
    }

    fn run(cmd: &str, args: &[&str]) -> Result<String, String> {
        // Bounded (2026-12-29): nmcli/bluetoothctl/pactl talk
        // to daemons that can wedge; 10 s covers a wifi scan
        // or connect without ever hanging the caller forever.
        match crate::run_command_timeout(
            std::process::Command::new(cmd).args(args),
            std::time::Duration::from_secs(10),
        ) {
            Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).trim().to_string()),
            // R34: args.join put the Wi-Fi password (the
            // arg after "password") into the error string
            // shown in the UI and logs. Redact it.
            Ok(o) => Err(format!("{} {} failed: {}", cmd,
                redact_args(args),
                String::from_utf8_lossy(&o.stderr).trim().chars().take(160).collect::<String>())),
            Err(e) => Err(format!("{} not available: {}", cmd, e)),
        }
    }
    fn exists(cmd: &str) -> bool {
        crate::which(cmd)
    }

    /// Args for an error message, with the value after a
    /// "password" keyword masked. Pure.
    pub fn redact_args(args: &[&str]) -> String {
        let mut out: Vec<&str> = Vec::with_capacity(args.len());
        let mut mask_next = false;
        for a in args {
            if mask_next {
                out.push("***");
                mask_next = false;
            } else {
                out.push(a);
                mask_next = *a == "password";
            }
        }
        out.join(" ")
    }

    /// Split one `nmcli -t` line: fields are colon
    /// separated and literal `:` / `\` inside a field
    /// (an SSID like "Cafe:5G") are backslash-escaped.
    /// R39: core used a naive splitn, so the panel menu
    /// showed a truncated SSID, signal 0 and shifted
    /// security for such networks while Settings (which
    /// had this parser) showed them correctly. One
    /// parser in core now; Settings delegates. Pure.
    pub fn split_nmcli_terse(line: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    if let Some(n) = chars.next() { cur.push(n); }
                }
                ':' => { out.push(std::mem::take(&mut cur)); }
                _ => cur.push(c),
            }
        }
        out.push(cur);
        out
    }

    /// Parse `nmcli -t -f ACTIVE,SSID,SIGNAL,SECURITY
    /// device wifi list`. Pure.
    pub fn parse_wifi_list(text: &str) -> Vec<WifiNetwork> {
        let mut v: Vec<WifiNetwork> = text.lines().filter_map(|l| {
            let f = split_nmcli_terse(l);
            if f.len() < 4 || f[1].is_empty() { return None; }
            Some(WifiNetwork { active: f[0] == "yes", ssid: f[1].clone(),
                signal: f[2].parse().unwrap_or(0), security: f[3].clone() })
        }).collect();
        v.sort_by(|a, b| b.signal.cmp(&a.signal));
        v.dedup_by(|a, b| a.ssid == b.ssid);
        v
    }

    pub fn wifi_list() -> Vec<WifiNetwork> {
        if exists("nmcli") {
            if let Ok(out) = run("nmcli", &["-t", "-f", "ACTIVE,SSID,SIGNAL,SECURITY", "device", "wifi", "list"]) {
                let v = parse_wifi_list(&out);
                if !v.is_empty() { return v; }
            }
        }
        // iw scan fallback (simulated hwsim AP has no NM).
        if exists("iw") {
            if let Ok(devs) = run("iw", &["dev"]) {
                for line in devs.lines() {
                    if let Some(iface) = line.trim().strip_prefix("Interface ") {
                        if let Ok(scan) = run("iw", &["dev", iface.trim(), "scan"]) {
                            return parse_iw_scan(&scan);
                        }
                    }
                }
            }
        }
        Vec::new()
    }

    pub fn parse_iw_scan(text: &str) -> Vec<WifiNetwork> {
        let mut out = Vec::new();
        let mut ssid = String::new(); let mut signal = 0i32; let mut sec = String::new();
        for line in text.lines() {
            let t = line.trim();
            if t.starts_with("BSS ") {
                if !ssid.is_empty() { out.push(WifiNetwork { ssid: std::mem::take(&mut ssid), signal, security: std::mem::take(&mut sec), active: false }); }
                signal = 0;
            } else if let Some(s) = t.strip_prefix("SSID: ") { ssid = s.to_string(); }
            else if let Some(s) = t.strip_prefix("signal: ") {
                let dbm: f64 = s.split_whitespace().next().and_then(|x| x.parse().ok()).unwrap_or(-90.0);
                signal = ((dbm + 90.0) * 100.0 / 60.0).clamp(0.0, 100.0) as i32;
            } else if t.contains("RSN:") || t.contains("WPA:") { sec = "WPA".into(); }
        }
        if !ssid.is_empty() { out.push(WifiNetwork { ssid, signal, security: sec, active: false }); }
        out.sort_by(|a, b| b.signal.cmp(&a.signal));
        out.dedup_by(|a, b| a.ssid == b.ssid);
        out
    }

    pub fn wifi_set_enabled(on: bool) -> Result<String, String> {
        if exists("nmcli") { return run("nmcli", &["radio", "wifi", if on { "on" } else { "off" }]); }
        if exists("rfkill") { return run("rfkill", &[if on { "unblock" } else { "block" }, "wifi"]); }
        Err("no NetworkManager/rfkill to control Wi-Fi".into())
    }
    pub fn wifi_connect(ssid: &str, password: Option<&str>) -> Result<String, String> {
        if exists("nmcli") {
            let mut args = vec!["device", "wifi", "connect", ssid];
            if let Some(p) = password { args.push("password"); args.push(p); }
            return run("nmcli", &args);
        }
        Err("no NetworkManager to join Wi-Fi (host-managed interface)".into())
    }
    pub fn wifi_disconnect() -> Result<String, String> {
        if exists("nmcli") {
            let devs = run("nmcli", &["-t", "-f", "DEVICE,TYPE,STATE", "device", "status"])?;
            for l in devs.lines() {
                let f = split_nmcli_terse(l);
                if f.len() >= 3 && f[1] == "wifi" && f[2].starts_with("connected") {
                    return run("nmcli", &["device", "disconnect", &f[0]]);
                }
            }
            return Err("no connected Wi-Fi device".into());
        }
        Err("no NetworkManager to disconnect Wi-Fi".into())
    }

    /// bluetoothctl is an interactive shell in a trench
    /// coat: it prints "Failed to set power on:
    /// org.bluez.Error.Failed" and still exits 0, so an
    /// exit-code check alone reported success while the
    /// radio stayed off (owner: "bluetoothctl power on
    /// failed on my hardware" with no honest state).
    /// Every bt_* command now reads its output. Pure.
    pub fn bt_output_failed(out: &str) -> bool {
        let low = out.to_lowercase();
        low.contains("failed to")
            || low.contains("failed:")
            || low.contains("no default controller")
            || low.contains("no controller")
            || low.contains("not available")
            || low.contains("not powered")
            || low.contains("org.bluez.error")
            || low.contains("access denied")
            || low.contains("accessdenied")
            || low.contains("notauthorized")
            || low.contains("not authorized")
            || low.contains("not authorised")
            || low.contains("permission denied")
            || low.contains("authentication is required")
            || low.contains("authentication required")
            || low.contains("invalid argument")
            || low.contains("does not exist")
            || low.contains("no agent")
    }

    /// Is this refusal a permissions refusal (D-Bus
    /// policy / polkit / BlueZ NotAuthorized), as
    /// opposed to a radio state? The spellings matter:
    /// gdbus prints `org.freedesktop.DBus.Error.
    /// AccessDenied`, bluetoothctl prints
    /// `org.bluez.Error.NotAuthorized` or "Access
    /// denied", polkit prints "Authentication is
    /// required" — none of the no-space forms matched
    /// the old "access denied" check, so a permission
    /// refusal fell through to the generic "service
    /// refused" sentence with no fix named (owner
    /// r300fix3: "Bluetooth backend refuses likely
    /// permissions"). Pure.
    pub fn bt_is_not_authorized(out: &str) -> bool {
        let low = out.to_lowercase();
        low.contains("notauthorized")
            || low.contains("not authorized")
            || low.contains("not authorised")
            || low.contains("accessdenied")
            || low.contains("access denied")
            || low.contains("permission denied")
            || low.contains("operation not permitted")
            || low.contains("authentication is required")
            || low.contains("authentication required")
            || low.contains("policykit")
            || low.contains("polkit")
    }

    /// Does a group list (`id -Gn` / `groups` output,
    /// space-separated) include the `bluetooth` group?
    /// On Debian the BlueZ D-Bus policy grants adapter
    /// control to that group; without it bluetoothctl
    /// can list devices but power/pair are refused.
    /// Pure.
    pub fn bt_groups_include_bluetooth(groups: &str) -> bool {
        groups.split_whitespace().any(|g| g == "bluetooth")
    }

    /// The exact fix for a permission refusal, given
    /// whether the account is in the `bluetooth`
    /// group (None = could not be read). Names the
    /// command an administrator runs and the re-login
    /// group membership needs; never raw error names.
    /// Pure.
    pub fn bt_permission_advice(in_group: Option<bool>,
                                user: &str) -> String {
        let who = if user.trim().is_empty() {
            "your account".to_string()
        } else {
            format!("the account '{}'", user.trim())
        };
        match in_group {
            Some(false) => format!(
                "the system refused permission — {} is not \
                 in the 'bluetooth' group, which BlueZ \
                 requires to control the adapter. An \
                 administrator can fix it with: sudo \
                 usermod -aG bluetooth {} — then log out \
                 and back in (or restart) and try again",
                who,
                if user.trim().is_empty() { "<user>" }
                else { user.trim() }),
            Some(true) => format!(
                "the system refused permission even though \
                 {} is in the 'bluetooth' group — group \
                 membership only applies from login, so log \
                 out and back in (or restart); if it still \
                 refuses, restart the Bluetooth service \
                 (sudo systemctl restart bluetooth)",
                who),
            None => "the system refused permission — BlueZ \
                 usually requires the account to be in the \
                 'bluetooth' group. An administrator can \
                 add it with: sudo usermod -aG bluetooth \
                 <user> — then log out and back in (or \
                 restart) and try again".to_string(),
        }
    }

    /// bt_error_human with the permission branch
    /// resolved against the account's real group
    /// membership. Pure.
    pub fn bt_error_human_ctx(what: &str, out: &str,
                              in_group: Option<bool>,
                              user: &str) -> String {
        if bt_is_not_authorized(out) {
            return format!("{} could not be completed — {}.",
                what, bt_permission_advice(in_group, user));
        }
        bt_error_human(what, out)
    }

    /// Live permission context: current account name
    /// and whether its session groups include
    /// `bluetooth` (`id -Gn` reads the session's real
    /// groups, so a just-added membership that has
    /// not been picked up by a re-login correctly
    /// reads as absent).
    fn bt_permission_context() -> (Option<bool>, String) {
        let user = std::env::var("USER").unwrap_or_default();
        let groups = run("id", &["-Gn"]).ok();
        (groups.as_deref().map(bt_groups_include_bluetooth), user)
    }

    /// Humanise a bt failure, resolving a permission
    /// refusal against the live account/groups.
    fn bt_humanize(what: &str, out: &str) -> String {
        if bt_is_not_authorized(out) {
            let (in_group, user) = bt_permission_context();
            bt_error_human_ctx(what, out, in_group, &user)
        } else {
            bt_error_human(what, out)
        }
    }

    /// One bluetoothctl command with output checked;
    /// failures come back as a plain sentence a person
    /// can act on, never raw BlueZ error names. Pure
    /// mapping, unit-tested.
    pub fn bt_error_human(what: &str, out: &str) -> String {
        let low = out.to_lowercase();
        let reason = if low.contains("hard blocked")
            || low.contains("hardware switch")
        {
            "the radio is switched off in hardware — check the \
             wireless switch or function key, then try again"
        } else if low.contains("no default controller")
            || low.contains("no controller")
            || low.contains("not available")
            || low.contains("does not exist")
        {
            "no Bluetooth adapter was found"
        } else if low.contains("blocked")
            || low.contains("rfkill")
        {
            "the radio is blocked — turn off airplane mode, \
             then try again"
        } else if bt_is_not_authorized(out)
            || low.contains("permission")
        {
            // No live context here; bt_humanize resolves
            // the group-specific fix. This fallback still
            // names the group, never a vague policy.
            "the system refused permission — BlueZ usually \
             requires the account to be in the 'bluetooth' \
             group (sudo usermod -aG bluetooth <user>), \
             then log out and back in and try again"
        } else if low.contains("notready")
            || low.contains("not ready")
            || low.contains("not powered")
        {
            "the adapter is not ready yet — wait a moment and try again"
        } else if low.contains("authentication")
            || low.contains("pairing")
        {
            "pairing was refused — put the device in pairing mode and try again"
        } else if low.contains("timeout")
            || low.contains("timed out")
        {
            "the device did not answer — make sure it is on and nearby"
        } else if low.contains("alreadyexists")
            || low.contains("already exists")
        {
            "the device is already known"
        } else if low.contains("dbus")
            || low.contains("d-bus")
            || low.contains("service")
        {
            "the Bluetooth service is not responding — restart \
             the computer or the Bluetooth service, then try again"
        } else {
            "the Bluetooth service refused the request"
        };
        format!("{} could not be completed — {}.", what, reason)
    }

    fn bt_run(what: &str, args: &[&str]) -> Result<String, String> {
        match run("bluetoothctl", args) {
            Ok(out) if bt_output_failed(&out) => {
                Err(bt_humanize(what, &out))
            }
            Ok(out) => Ok(out),
            Err(e) => Err(bt_humanize(what, &e)),
        }
    }

    /// One bluetoothctl *session*: several commands in
    /// a single process, with a pairing agent registered
    /// (`--agent NoInputNoOutput` — without an agent,
    /// pair/power on some BlueZ builds fails with
    /// "No agent registered" / authentication refused).
    /// This is the only way `select <adapter>` means
    /// anything: it is session state, so the old
    /// separate `bluetoothctl power on` acted on
    /// whatever the default controller was — on the
    /// owner's laptop apparently none/the wrong one,
    /// while paired devices still listed.
    fn bt_session(what: &str, script: &str) -> Result<String, String> {
        let mut cmd = std::process::Command::new("bluetoothctl");
        cmd.args(["--agent", "NoInputNoOutput"]);
        match crate::run_command_timeout_input(
            &mut cmd, std::time::Duration::from_secs(15),
            Some(script.as_bytes()),
        ) {
            Ok(o) => {
                let out = format!("{}\n{}",
                    String::from_utf8_lossy(&o.stdout),
                    String::from_utf8_lossy(&o.stderr));
                let out = out.trim().to_string();
                if bt_output_failed(&out) {
                    Err(bt_humanize(what, &out))
                } else {
                    Ok(out)
                }
            }
            Err(e) => Err(bt_humanize(what, &e.to_string())),
        }
    }

    /// The session script that powers one named adapter.
    /// Pure, so the select-then-power order is tested.
    pub fn bt_power_script(adapter: &str, on: bool) -> String {
        format!("select {}\npower {}\nquit\n",
            adapter, if on { "on" } else { "off" })
    }

    /// Adapter addresses from `bluetoothctl list`
    /// ("Controller AA:BB:.. name"). Pure.
    pub fn parse_bt_controllers(text: &str) -> Vec<String> {
        text.lines().filter_map(|l| {
            let mut it = l.split_whitespace();
            if it.next() == Some("Controller") {
                it.next().map(|a| a.to_string())
            } else { None }
        }).collect()
    }

    /// rfkill state for Bluetooth from `rfkill list
    /// bluetooth`: (soft_blocked, hard_blocked). Pure.
    /// A hard block can only be cleared by the hardware
    /// switch; a soft block by `rfkill unblock`.
    pub fn parse_rfkill_blocked(text: &str) -> (bool, bool) {
        let mut soft = false;
        let mut hard = false;
        for line in text.lines() {
            let l = line.trim().to_lowercase();
            if l.starts_with("soft blocked:") {
                soft = soft || l.ends_with("yes");
            } else if l.starts_with("hard blocked:") {
                hard = hard || l.ends_with("yes");
            }
        }
        (soft, hard)
    }

    fn bt_rfkill_blocked() -> (bool, bool) {
        if !exists("rfkill") { return (false, false); }
        run("rfkill", &["list", "bluetooth"])
            .map(|o| parse_rfkill_blocked(&o))
            .unwrap_or((false, false))
    }

    /// Is this adapter powered, per `bluetoothctl show
    /// <adapter>` (or the default adapter when empty)?
    fn bt_powered_now(adapter: &str) -> Option<bool> {
        let out = if adapter.is_empty() {
            run("bluetoothctl", &["show"]).ok()?
        } else {
            run("bluetoothctl", &["show", adapter]).ok()?
        };
        if bt_output_failed(&out) { return None; }
        if out.contains("Powered: yes") { Some(true) }
        else if out.contains("Powered: no") { Some(false) }
        else { None }
    }

    fn bt_any_powered(adapters: &[String], on: bool) -> bool {
        if adapters.is_empty() {
            return bt_powered_now("") == Some(on);
        }
        adapters.iter().any(|a| bt_powered_now(a) == Some(on))
    }

    /// Power on/off that actually lands on real
    /// hardware, in order:
    /// 1. rfkill: a hard block is reported as the
    ///    hardware switch it is; a soft block is
    ///    unblocked and re-read (unblock can be refused
    ///    by policy — that is said, not hidden).
    /// 2. Per adapter: one bluetoothctl session with an
    ///    agent, `select <adapter>` then `power on`,
    ///    output parsed (exit code is always 0), then
    ///    readback per adapter with a short settle wait.
    /// 3. Plain `bluetoothctl power on` (default
    ///    controller), then Adapter1.Powered over D-Bus
    ///    per hci adapter.
    /// Success is only claimed on readback.
    pub fn bt_set_power(on: bool) -> Result<String, String> {
        let what = if on { "Turning Bluetooth on" }
            else { "Turning Bluetooth off" };
        if !exists("bluetoothctl") {
            return Err(bt_error_human(what, "not available"));
        }
        if on {
            let (soft, hard) = bt_rfkill_blocked();
            if hard {
                return Err(bt_error_human(what, "hard blocked"));
            }
            if soft {
                // Unblock as the user is the legitimate
                // path; capture WHY it refused instead of
                // discarding it — a permission refusal
                // here (rfkill device owned by root /
                // policy) is a different fix from
                // airplane mode.
                let unblock_err = run("rfkill",
                    &["unblock", "bluetooth"]).err();
                let (still_soft, still_hard) = bt_rfkill_blocked();
                if still_hard {
                    return Err(bt_error_human(what, "hard blocked"));
                }
                if still_soft {
                    if let Some(e) = unblock_err.as_deref()
                        .filter(|e| bt_is_not_authorized(e))
                    {
                        return Err(bt_humanize(what, e));
                    }
                    return Err(format!(
                        "{} could not be completed — the radio \
                         is blocked and the system would not \
                         unblock it. Turn off airplane mode, \
                         then try again.", what));
                }
            }
        }
        let adapters = run("bluetoothctl", &["list"])
            .map(|o| parse_bt_controllers(&o))
            .unwrap_or_default();
        // `list` empty is not proof there is no radio:
        // some BlueZ builds only answer `show` for the
        // default controller. Try the default path
        // below before declaring no adapter; sysfs
        // distinguishes missing hardware from a dead
        // bluetoothd in the final error.
        let sysfs_present = std::fs::read_dir("/sys/class/bluetooth")
            .map(|mut d| d.next().is_some())
            .unwrap_or(false);
        let mut last_err: Option<String> = None;
        // A permission refusal is the actionable
        // diagnosis; a later generic failure from
        // another path must not overwrite it.
        let mut auth_err: Option<String> = None;
        let mut note_err = |e: String,
                            last: &mut Option<String>,
                            auth: &mut Option<String>| {
            if e.contains("refused permission") {
                *auth = Some(e.clone());
            }
            *last = Some(e);
        };
        for adapter in &adapters {
            match bt_session(what, &bt_power_script(adapter, on)) {
                Ok(_) => {}
                Err(e) => note_err(e, &mut last_err, &mut auth_err),
            }
            // Power-up is asynchronous on real radios.
            for _ in 0..5 {
                if bt_powered_now(adapter) == Some(on) {
                    return Ok(if on { "Bluetooth on".into() }
                              else { "Bluetooth off".into() });
                }
                std::thread::sleep(
                    std::time::Duration::from_millis(200));
            }
        }
        // Default-controller path (also the only path
        // when `list` was empty but sysfs has an hci).
        match bt_run(what, &["power", if on { "on" } else { "off" }]) {
            Ok(_) => {}
            Err(e) => note_err(e, &mut last_err, &mut auth_err),
        }
        if bt_any_powered(&adapters, on) {
            return Ok(if on { "Bluetooth on".into() }
                      else { "Bluetooth off".into() });
        }
        // D-Bus fallback, one call per adapter.
        if exists("gdbus") {
            let mut hcis: Vec<String> = Vec::new();
            if let Ok(rd) = std::fs::read_dir("/sys/class/bluetooth") {
                for e in rd.flatten() {
                    let n = e.file_name().to_string_lossy().to_string();
                    if n.starts_with("hci") { hcis.push(n); }
                }
            }
            hcis.sort();
            for hci in &hcis {
                let path = format!("/org/bluez/{}", hci);
                // Capture the D-Bus refusal: this is the
                // path that prints AccessDenied /
                // NotAuthorized when the account lacks
                // the bluetooth group, and discarding it
                // left only a generic "refused" (r300fix3).
                if let Err(e) = run("gdbus", &[
                    "call", "--system", "--dest", "org.bluez",
                    "--object-path", &path,
                    "--method", "org.freedesktop.DBus.Properties.Set",
                    "org.bluez.Adapter1", "Powered",
                    if on { "<true>" } else { "<false>" },
                ]) {
                    note_err(bt_humanize(what, &e),
                        &mut last_err, &mut auth_err);
                }
            }
            for _ in 0..5 {
                if bt_any_powered(&adapters, on) {
                    return Ok(if on { "Bluetooth on".into() }
                              else { "Bluetooth off".into() });
                }
                std::thread::sleep(
                    std::time::Duration::from_millis(200));
            }
        }
        Err(auth_err.or(last_err).unwrap_or_else(|| bt_error_human(what,
            if adapters.is_empty() && !sysfs_present {
                "no controller"
            } else if on { "blocked" } else { "failed to" })))
    }

    /// Is this string a MAC address in any spelling
    /// BlueZ uses (AA:BB:…, AA-BB-…, AA_BB_…, bare hex)?
    /// Pure.
    pub fn is_mac_like(text: &str) -> bool {
        let t = text.trim();
        let hex: String = t.chars()
            .filter(|c| *c != ':' && *c != '-' && *c != '_')
            .collect();
        hex.len() == 12
            && hex.chars().all(|c| c.is_ascii_hexdigit())
            && t.chars().all(|c| c.is_ascii_hexdigit()
                || c == ':' || c == '-' || c == '_')
    }

    /// Human primary name for a Bluetooth device —
    /// NEVER a MAC address (owner item 1: MACs in the
    /// device list). BlueZ hands back the MAC as the
    /// "name" for unnamed devices, sometimes dashed,
    /// sometimes with the MAC appended to a real name.
    /// Unnamed devices are named by kind when known
    /// ("Bluetooth headphones"), else "Unknown device".
    /// Pure.
    pub fn bt_device_display_name(raw: &str, mac: &str, kind: &str)
        -> String
    {
        // Drop any MAC-like token (the device's own or
        // any other) from the name.
        let kept: Vec<&str> = raw.split_whitespace()
            .filter(|tok| !is_mac_like(tok.trim_matches(
                |c| c == '(' || c == ')' || c == ',')))
            .collect();
        let name = kept.join(" ");
        let name = name.trim().trim_matches(|c| c == '-' || c == '·')
            .trim().to_string();
        if !name.is_empty()
            && !name.eq_ignore_ascii_case(mac)
            && !is_mac_like(&name)
        {
            return name;
        }
        if kind.trim().is_empty() {
            "Unknown device".to_string()
        } else {
            format!("Bluetooth {}", kind.trim().to_lowercase())
        }
    }

    /// One device from a `bluetoothctl devices` line
    /// plus its `bluetoothctl info` text. Alias (the
    /// name a person gave it) wins over Name, which
    /// wins over the list name. Pure — Settings and
    /// core share this so the two lists cannot drift.
    pub fn parse_bt_device(list_line: &str, info: &str)
        -> Option<BtDevice>
    {
        let parts: Vec<&str> = list_line.splitn(3, ' ').collect();
        if parts.len() < 3 || parts[0] != "Device" {
            return None;
        }
        let mac = parts[1].trim().to_string();
        if mac.is_empty() { return None; }
        let field = |key: &str| -> String {
            info.lines()
                .find_map(|l| l.trim().strip_prefix(key))
                .map(|v| v.trim().to_string())
                .unwrap_or_default()
        };
        let kind = crate::names::bt_kind_friendly(&field("Icon:"));
        let alias = field("Alias:");
        let info_name = field("Name:");
        let raw = if !alias.is_empty() && !is_mac_like(&alias) {
            alias
        } else if !info_name.is_empty() && !is_mac_like(&info_name) {
            info_name
        } else {
            parts[2].trim().to_string()
        };
        Some(BtDevice {
            name: bt_device_display_name(&raw, &mac, &kind),
            mac,
            connected: info.contains("Connected: yes"),
            paired: info.contains("Paired: yes"),
            kind,
            trusted: info.contains("Trusted: yes"),
            battery: parse_bt_battery(info),
        })
    }

    pub fn bt_devices() -> Vec<BtDevice> {
        let mut out = Vec::new();
        if let Ok(list) = run("bluetoothctl", &["devices"]) {
            for l in list.lines() {
                let parts: Vec<&str> = l.splitn(3, ' ').collect();
                if parts.len() < 3 || parts[0] != "Device" { continue; }
                let mac = parts[1].to_string();
                let info = run("bluetoothctl", &["info", &mac])
                    .unwrap_or_default();
                if let Some(d) = parse_bt_device(l, &info) {
                    out.push(d);
                }
            }
        }
        out
    }
    pub fn bt_connect(mac: &str) -> Result<String, String> {
        bt_run("Connecting", &["connect", mac])
    }
    pub fn bt_disconnect(mac: &str) -> Result<String, String> {
        bt_run("Disconnecting", &["disconnect", mac])
    }
    pub fn bt_pair(mac: &str) -> Result<String, String> {
        // Pairing needs a registered agent in the same
        // session, or BlueZ refuses authentication.
        bt_session("Pairing", &format!("pair {}\nquit\n", mac))
    }
    /// Connect the way a person means it: an unpaired
    /// device pairs and is trusted first, then connects
    /// (one button, not Pair-then-Trust-then-Connect).
    pub fn bt_connect_full(mac: &str, paired: bool)
        -> Result<String, String>
    {
        if !paired {
            bt_pair(mac)?;
            let _ = bt_set_trusted(mac, true);
        }
        bt_connect(mac)
    }
    /// v0.0.231 Bluetooth depth (audit C §1b): trust,
    /// forget, discoverable/pairable, timed scan.
    pub fn bt_set_trusted(mac: &str, on: bool) -> Result<String, String> {
        bt_run(if on { "Trusting the device" }
               else { "Untrusting the device" },
               &[if on { "trust" } else { "untrust" }, mac])
    }
    pub fn bt_forget(mac: &str) -> Result<String, String> {
        bt_run("Forgetting the device", &["remove", mac])
    }
    pub fn bt_set_discoverable(on: bool) -> Result<String, String> {
        bt_run("Changing discoverability",
               &["discoverable", if on { "on" } else { "off" }])
    }
    pub fn bt_set_pairable(on: bool) -> Result<String, String> {
        bt_run("Changing pairing",
               &["pairable", if on { "on" } else { "off" }])
    }
    /// Timed discovery: blocks for `secs` (callers run
    /// this on a worker thread — Settings async dispatch).
    pub fn bt_scan(secs: u32) -> Result<String, String> {
        // Output-checked like every bt command: a scan
        // with the radio off prints failure, exits 0.
        bt_run("Scanning for devices",
               &["--timeout", &secs.to_string(), "scan", "on"])
    }
    /// "Battery Percentage: 0x50 (80)" -> 80. Pure.
    pub fn parse_bt_battery(info: &str) -> Option<i32> {
        for line in info.lines() {
            if let Some(rest) = line.trim().strip_prefix("Battery Percentage:") {
                if let Some(open) = rest.rfind('(') {
                    let num: String = rest[open + 1..].chars()
                        .take_while(|c| c.is_ascii_digit()).collect();
                    if let Ok(n) = num.parse::<i32>() {
                        return Some(n.clamp(0, 100));
                    }
                }
            }
        }
        None
    }
    /// Adapter flags from `bluetoothctl show`:
    /// (powered, discoverable, pairable, alias). Pure.
    pub fn parse_bt_adapter(show: &str)
        -> (Option<bool>, Option<bool>, Option<bool>, String)
    {
        let flag = |key: &str| -> Option<bool> {
            show.lines().find_map(|l| {
                l.trim().strip_prefix(key).map(|v| v.trim() == "yes")
            })
        };
        let alias = show.lines()
            .find_map(|l| l.trim().strip_prefix("Alias:"))
            .map(|v| v.trim().to_string()).unwrap_or_default();
        (flag("Powered:"), flag("Discoverable:"),
         flag("Pairable:"), alias)
    }

    pub fn sound_volume() -> Option<i32> {
        if exists("pactl") {
            let out = run("pactl", &["get-sink-volume", "@DEFAULT_SINK@"]).ok()?;
            return parse_percent(&out);
        }
        if exists("amixer") {
            let out = run("amixer", &["get", "Master"]).ok()?;
            return parse_percent(&out);
        }
        None
    }
    /// Loudest channel percent in pactl/amixer volume
    /// text. R39: this returned the FIRST channel, so
    /// with balance applied the panel/Settings volume
    /// showed the quieter (left) channel and
    /// sound_set_balance used it as the base volume —
    /// every balance adjustment ratcheted the actual
    /// volume down. balance_volumes keeps the louder
    /// channel at the volume, so max is the volume.
    pub fn parse_percent(text: &str) -> Option<i32> {
        let mut best: Option<i32> = None;
        for tok in text.split(|c: char| !c.is_ascii_digit() && c != '%') {
            if let Some(v) = tok.strip_suffix('%') {
                if let Ok(n) = v.parse::<i32>() {
                    best = Some(best.map_or(n, |b: i32| b.max(n)));
                }
            }
        }
        best.map(|n| n.clamp(0, 150))
    }
    /// Speaker glyph by level (owner item 11): muted
    /// or zero is the mute glyph, then one wave at low
    /// volume, two at mid, the full glyph high. Pure;
    /// panel, Settings, Control Hub and the OSD all
    /// read this one mapping.
    pub fn volume_glyph(volume: Option<i32>, muted: bool) -> &'static str {
        match volume {
            _ if muted => "lucide:volume-x",
            None => "lucide:volume-2",
            Some(v) if v <= 0 => "lucide:volume-x",
            Some(v) if v <= 33 => "lucide:volume-1",
            Some(v) if v <= 66 => "lucide:volume-2",
            Some(_) => "markhor:volume-3",
        }
    }
    /// Wave count for drawn (non-glyph) speakers: the
    /// OSD draws its own arcs. 0 = mute cross.
    pub fn volume_waves(volume: Option<i32>, muted: bool) -> i32 {
        match volume {
            _ if muted => 0,
            None => 2,
            Some(v) if v <= 0 => 0,
            Some(v) if v <= 33 => 1,
            Some(v) if v <= 66 => 2,
            Some(_) => 3,
        }
    }

    pub fn sound_set_volume(pct: i32) -> Result<String, String> {
        let pct = pct.clamp(0, 100);
        if exists("pactl") { return run("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &format!("{}%", pct)]); }
        if exists("amixer") { return run("amixer", &["set", "Master", &format!("{}%", pct)]); }
        Err("no pactl/amixer to set volume".into())
    }
    pub fn sound_muted() -> bool {
        run("pactl", &["get-sink-mute", "@DEFAULT_SINK@"]).map(|s| s.contains("yes")).unwrap_or(false)
    }
    pub fn sound_set_mute(on: bool) -> Result<String, String> {
        if exists("pactl") { return run("pactl", &["set-sink-mute", "@DEFAULT_SINK@", if on { "1" } else { "0" }]); }
        if exists("amixer") { return run("amixer", &["set", "Master", if on { "mute" } else { "unmute" }]); }
        Err("no pactl/amixer to mute".into())
    }
    /// (sink name, friendly description, is-default).
    /// v0.0.228: description from `pactl list sinks`
    /// (Description + active Port, e.g. "Built-in Audio
    /// Analog Stereo · Headphones") instead of the raw
    /// alsa_output.… name; short-list fallback prettifies.
    pub fn sound_sinks() -> Vec<(String, String, bool)> {
        let default = run("pactl", &["get-default-sink"]).unwrap_or_default();
        if let Ok(long) = run("pactl", &["list", "sinks"]) {
            let parsed = crate::names::parse_pactl_sinks(&long);
            if !parsed.is_empty() {
                return parsed.into_iter().map(|(name, desc, port)| {
                    let label = if port.is_empty() {
                        desc
                    } else {
                        format!("{} · {}", desc, port)
                    };
                    let is_default = name == default;
                    (name, label, is_default)
                }).collect();
            }
        }
        let mut out = Vec::new();
        if let Ok(list) = run("pactl", &["list", "short", "sinks"]) {
            for l in list.lines() {
                let f: Vec<&str> = l.split('\t').collect();
                if f.len() >= 2 {
                    out.push((f[1].to_string(),
                        crate::names::audio_desc_friendly(&crate::names::sink_friendly_name(f[1])),
                        f[1] == default));
                }
            }
        }
        out
    }
    pub fn sound_set_sink(name: &str) -> Result<String, String> {
        run("pactl", &["set-default-sink", name])
    }

    /// v0.0.231 Sound depth (audit C §1b): input
    /// devices, ports, balance, per-app volume.
    /// One pactl device (sink or source) with ports.
    #[derive(Debug, Clone)]
    pub struct SoundDevice {
        pub name: String,
        pub desc: String,
        pub is_default: bool,
        /// (port id, friendly description, available)
        pub ports: Vec<(String, String, bool)>,
        pub active_port: String,
        /// Channel volumes % (front-left, front-right…)
        pub channels: Vec<i32>,
        pub muted: bool,
    }
    /// Parse `pactl list sinks|sources`. Pure. Monitor
    /// sources are kept (caller filters .monitor).
    pub fn parse_pactl_devices(text: &str, default_name: &str)
        -> Vec<SoundDevice>
    {
        let mut out: Vec<SoundDevice> = Vec::new();
        let mut cur: Option<SoundDevice> = None;
        let mut in_ports = false;
        for line in text.lines() {
            let t = line.trim();
            if t.starts_with("Sink #") || t.starts_with("Source #") {
                if let Some(d) = cur.take() {
                    if !d.name.is_empty() { out.push(d); }
                }
                cur = Some(SoundDevice {
                    name: String::new(), desc: String::new(),
                    is_default: false, ports: Vec::new(),
                    active_port: String::new(), channels: Vec::new(),
                    muted: false,
                });
                in_ports = false;
                continue;
            }
            let Some(d) = cur.as_mut() else { continue };
            if let Some(v) = t.strip_prefix("Name: ") {
                d.name = v.trim().to_string();
                d.is_default = d.name == default_name;
                in_ports = false;
            } else if let Some(v) = t.strip_prefix("Description: ") {
                d.desc = crate::names::audio_desc_friendly(v.trim());
                in_ports = false;
            } else if let Some(v) = t.strip_prefix("Mute: ") {
                d.muted = v.trim() == "yes";
                in_ports = false;
            } else if t.starts_with("Volume:") && !t.contains("Base Volume") {
                d.channels = t.split('/')
                    .filter_map(|seg| seg.trim().strip_suffix('%')
                        .and_then(|n| n.trim().parse::<i32>().ok()))
                    .collect();
                in_ports = false;
            } else if t == "Ports:" {
                in_ports = true;
            } else if let Some(v) = t.strip_prefix("Active Port: ") {
                d.active_port = v.trim().to_string();
                in_ports = false;
            } else if in_ports {
                // "analog-output-speaker: Speakers
                //  (priority: 10000, available)" /
                // "(priority: 9000, not available)"
                if let Some((port, rest)) = t.split_once(": ") {
                    // PulseAudio AND PipeWire metadata forms
                    // (names::pactl_port_label).
                    let (desc, avail) = crate::names::pactl_port_label(rest);
                    d.ports.push((port.trim().to_string(), desc, avail));
                }
            }
        }
        if let Some(d) = cur.take() {
            if !d.name.is_empty() { out.push(d); }
        }
        for d in &mut out {
            if d.desc.is_empty() {
                d.desc = crate::names::sink_friendly_name(&d.name);
            }
        }
        out
    }
    pub fn sound_devices(sources: bool) -> Vec<SoundDevice> {
        let (list, def) = if sources {
            ("sources", "get-default-source")
        } else {
            ("sinks", "get-default-sink")
        };
        let default = run("pactl", &[def]).unwrap_or_default();
        let long = run("pactl", &["list", list]).unwrap_or_default();
        let mut devs = parse_pactl_devices(&long, &default);
        if sources {
            devs.retain(|d| !d.name.ends_with(".monitor"));
        }
        devs
    }
    pub fn sound_set_source(name: &str) -> Result<String, String> {
        run("pactl", &["set-default-source", name])
    }
    pub fn sound_set_port(sink: bool, device: &str, port: &str)
        -> Result<String, String>
    {
        run("pactl", &[if sink { "set-sink-port" } else { "set-source-port" },
                       device, port])
    }
    /// The real microphone source name. The commonest
    /// "mic not working" on PipeWire/PulseAudio: the
    /// default source is a sink MONITOR (what the
    /// speakers play), so level/mute controls moved a
    /// monitor and recordings were silence. When the
    /// default is a monitor (or unset), the first real
    /// input source wins. Pure choice over the short
    /// source list; unit-tested.
    pub fn pick_mic_source(default: &str, short_sources: &str)
        -> Option<String>
    {
        let names: Vec<String> = short_sources.lines()
            .filter_map(|l| l.split('\t').nth(1)
                .map(|n| n.trim().to_string()))
            .filter(|n| !n.is_empty())
            .collect();
        if !default.is_empty()
            && !default.ends_with(".monitor")
            && names.iter().any(|n| n == default)
        {
            return Some(default.to_string());
        }
        names.into_iter().find(|n| !n.ends_with(".monitor"))
    }

    /// Resolve + (when the default was wrong) repair
    /// the default source, returning the mic to drive.
    fn mic_source() -> Option<String> {
        if !exists("pactl") { return None; }
        let default = run("pactl", &["get-default-source"])
            .unwrap_or_default();
        let short = run("pactl", &["list", "short", "sources"])
            .unwrap_or_default();
        let pick = pick_mic_source(default.trim(), &short)?;
        if pick != default.trim() {
            // Make the real mic the default so every
            // app records from it, not the monitor.
            let _ = run("pactl", &["set-default-source", &pick]);
        }
        Some(pick)
    }

    pub fn sound_input_volume() -> Option<i32> {
        if let Some(src) = mic_source() {
            let out = run("pactl", &["get-source-volume", &src]).ok()?;
            return parse_percent(&out);
        }
        if exists("amixer") {
            let out = run("amixer", &["get", "Capture"]).ok()?;
            return parse_percent(&out);
        }
        None
    }
    pub fn sound_set_input_volume(pct: i32) -> Result<String, String> {
        let pct = pct.clamp(0, 100);
        if let Some(src) = mic_source() {
            // Raising the level unmutes: a muted mic at
            // 80% that stays silent reads as broken.
            if pct > 0 {
                let _ = run("pactl", &["set-source-mute", &src, "0"]);
            }
            return run("pactl", &["set-source-volume", &src,
                                   &format!("{}%", pct)]);
        }
        if exists("amixer") {
            if pct > 0 {
                let _ = run("amixer", &["set", "Capture", "cap"]);
            }
            return run("amixer", &["set", "Capture",
                                    &format!("{}%", pct)]);
        }
        Err("no microphone control available (no PulseAudio/PipeWire or ALSA capture)".into())
    }
    pub fn sound_input_muted() -> bool {
        if let Some(src) = mic_source() {
            return run("pactl", &["get-source-mute", &src])
                .map(|s| s.contains("yes")).unwrap_or(false);
        }
        if exists("amixer") {
            // ALSA capture off reads "[off]" on the
            // Capture line.
            return run("amixer", &["get", "Capture"])
                .map(|s| s.contains("[off]")).unwrap_or(false);
        }
        false
    }
    pub fn sound_set_input_mute(on: bool) -> Result<String, String> {
        if let Some(src) = mic_source() {
            return run("pactl", &["set-source-mute", &src,
                                   if on { "1" } else { "0" }]);
        }
        if exists("amixer") {
            return run("amixer", &["set", "Capture",
                                    if on { "nocap" } else { "cap" }]);
        }
        Err("no microphone control available (no PulseAudio/PipeWire or ALSA capture)".into())
    }
    /// Friendly name of the mic actually in use, for
    /// honest state display. Empty when none.
    /// Raw device name of the real microphone (for
    /// parecord --device), None when there is none.
    pub fn mic_device() -> Option<String> { mic_source() }

    pub fn sound_input_name() -> String {
        let Some(src) = mic_source() else { return String::new() };
        sound_devices(true).into_iter()
            .find(|d| d.name == src)
            .map(|d| d.desc)
            .unwrap_or_else(|| crate::names::sink_friendly_name(&src))
    }
    /// Balance -100 (full left) .. 100 (full right)
    /// from the default sink's channel volumes. Pure
    /// given channels; None when <2 channels.
    pub fn balance_from_channels(ch: &[i32]) -> Option<i32> {
        if ch.len() < 2 { return None; }
        let (l, r) = (ch[0].max(0), ch[1].max(0));
        if l == 0 && r == 0 { return Some(0); }
        let max = l.max(r) as f64;
        Some((((r as f64 - l as f64) / max) * 100.0).round() as i32)
    }
    /// Set balance keeping the louder channel at the
    /// current volume. Pure argv builder.
    pub fn balance_volumes(volume: i32, balance: i32) -> (i32, i32) {
        let b = balance.clamp(-100, 100);
        let v = volume.clamp(0, 100);
        if b >= 0 {
            ((v as f64 * (100 - b) as f64 / 100.0).round() as i32, v)
        } else {
            (v, (v as f64 * (100 + b) as f64 / 100.0).round() as i32)
        }
    }
    pub fn sound_set_balance(balance: i32) -> Result<String, String> {
        let vol = sound_volume().unwrap_or(50);
        let (l, r) = balance_volumes(vol, balance);
        run("pactl", &["set-sink-volume", "@DEFAULT_SINK@",
                       &format!("{}%", l), &format!("{}%", r)])
    }
    /// One playing app stream (`pactl list sink-inputs`).
    #[derive(Debug, Clone)]
    pub struct SoundApp {
        pub id: String,
        pub app: String,
        pub volume: i32,
        pub muted: bool,
    }
    /// Parse `pactl list sink-inputs`. Pure.
    pub fn parse_sink_inputs(text: &str) -> Vec<SoundApp> {
        let mut out = Vec::new();
        let mut cur: Option<SoundApp> = None;
        for line in text.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("Sink Input #") {
                if let Some(a) = cur.take() { out.push(a); }
                cur = Some(SoundApp {
                    id: rest.trim().to_string(),
                    app: String::new(), volume: 100, muted: false,
                });
                continue;
            }
            let Some(a) = cur.as_mut() else { continue };
            if let Some(v) = t.strip_prefix("Mute: ") {
                a.muted = v.trim() == "yes";
            } else if t.starts_with("Volume:") {
                if let Some(p) = parse_percent(t) { a.volume = p; }
            } else if let Some(v) = t.strip_prefix("application.name = ") {
                a.app = v.trim().trim_matches('"').to_string();
            } else if a.app.is_empty() {
                if let Some(v) = t.strip_prefix("media.name = ") {
                    a.app = v.trim().trim_matches('"').to_string();
                }
            }
        }
        if let Some(a) = cur.take() { out.push(a); }
        for a in &mut out {
            if a.app.is_empty() { a.app = "Playing app".into(); }
        }
        out
    }
    pub fn sound_apps() -> Vec<SoundApp> {
        let long = run("pactl", &["list", "sink-inputs"]).unwrap_or_default();
        parse_sink_inputs(&long)
    }
    pub fn sound_set_app_volume(id: &str, pct: i32) -> Result<String, String> {
        run("pactl", &["set-sink-input-volume", id,
                       &format!("{}%", pct.clamp(0, 100))])
    }
    pub fn sound_set_app_mute(id: &str, on: bool) -> Result<String, String> {
        run("pactl", &["set-sink-input-mute", id, if on { "1" } else { "0" }])
    }

    pub fn brightness_pct() -> Option<i32> {
        if let Ok(v) = run("markhor-sim-brightness", &["get"]) {
            if let Some(p) = parse_percent(&v) { return Some(p); }
            if let Ok(n) = v.trim().parse::<i32>() { return Some(n.clamp(0, 100)); }
        }
        let dir = std::path::Path::new("/sys/class/backlight");
        for e in std::fs::read_dir(dir).ok()?.flatten() {
            let cur: i64 = std::fs::read_to_string(e.path().join("brightness")).unwrap_or_default().trim().parse().unwrap_or(-1);
            let max: i64 = std::fs::read_to_string(e.path().join("max_brightness")).unwrap_or_default().trim().parse().unwrap_or(-1);
            if cur >= 0 && max > 0 { return Some((cur * 100 / max) as i32); }
        }
        None
    }
    pub fn brightness_set(pct: i32) -> Result<String, String> {
        let pct = pct.clamp(1, 100);
        if exists("markhor-sim-brightness") {
            return run("markhor-sim-brightness", &["set", &pct.to_string()]);
        }
        let dir = std::path::Path::new("/sys/class/backlight");
        if let Ok(entries) = std::fs::read_dir(dir) {
            for e in entries.flatten() {
                let max: i64 = std::fs::read_to_string(e.path().join("max_brightness")).unwrap_or_default().trim().parse().unwrap_or(0);
                if max > 0 {
                    let val = (max * pct as i64 / 100).max(1);
                    return std::fs::write(e.path().join("brightness"), val.to_string())
                        .map(|_| format!("brightness {}%", pct))
                        .map_err(|err| format!("backlight not writable ({}); needs admin/backlight group", err));
                }
            }
        }
        Err("no backlight device".into())
    }
}
pub use hw::{balance_from_channels, balance_volumes, bt_connect, bt_connect_full,
    bt_devices, bt_disconnect,
    bt_device_display_name, bt_forget, bt_pair, bt_scan,
    bt_set_discoverable, bt_set_pairable, parse_bt_device,
    bt_set_power, bt_set_trusted, brightness_pct, brightness_set,
    parse_bt_adapter, sound_apps, sound_devices, sound_input_muted,
    mic_device, sound_input_name, volume_glyph, volume_waves,
    sound_input_volume, sound_muted, sound_set_app_mute, sound_set_app_volume,
    sound_set_balance, sound_set_input_mute, sound_set_input_volume,
    sound_set_mute, sound_set_port, sound_set_sink, sound_set_source,
    sound_set_volume, sound_sinks, sound_volume, wifi_connect, wifi_disconnect,
    wifi_list, wifi_set_enabled, BtDevice, SoundApp, SoundDevice, WifiNetwork};

/// .desktop application entries, shared by the dock, launcher and files.
pub mod apps {
    #[derive(Debug, Clone)]
    pub struct AppEntry {
        pub id: String, // desktop file stem, e.g. "firefox"
        pub name: String,
        pub comment: String,
        pub exec: Vec<String>,
        pub icon: String,
        pub categories: String,
        /// Terminal=true: the program is a TUI and must be
        /// launched inside a terminal emulator (v0.0.12 item N3 —
        /// htop is the canonical case; ignoring this flag made
        /// such apps "not open" from the Dock/Markpad).
        pub terminal: bool,
        /// TryExec=: the binary that must exist for the entry to
        /// be launchable at all.
        pub try_exec: Option<String>,
        /// Path=: working directory for the launch.
        pub workdir: Option<String>,
        /// Absolute path of the .desktop file (the %k code).
        pub desktop_file: String,
        /// StartupWMClass=: the WM_CLASS this app's windows
        /// carry when it differs from the desktop id / Exec
        /// basename (markhor-terminal's windows are xfce4-terminal's;
        /// v0.0.54 — without honouring this the menu bar named
        /// the window after the system Xfce Terminal entry).
        pub startup_wm_class: Option<String>,
        /// MimeType= list (v0.0.155 Default Apps picker
        /// candidates; Files Open With already read these
        /// from the raw file).
        pub mime_types: Vec<String>,
        /// OnlyShowIn= / NotShowIn= desktop names. Parsed
        /// since the 2026-12-19 Markpad audit: autostart
        /// honoured these (v0.0.233) but the app scanner
        /// never did, so a `OnlyShowIn=KDE;` System
        /// Settings and every `OnlyShowIn=XFCE;` settings
        /// dialog showed up in Markpad/Moonlight/Dock
        /// search on a Markhor session. Filtering happens
        /// in `scan`, not in the parser, so Files Open
        /// With (parse_desktop_pub) still sees a handler
        /// the user explicitly picks a file for.
        pub only_show_in: Vec<String>,
        pub not_show_in: Vec<String>,
        /// DBusActivatable=true (2026-12-30 owner verdict:
        /// opening apps "often doesn't load at all"): the
        /// spec launch route is org.freedesktop.Application
        /// .Activate on the session bus, NOT the Exec line —
        /// GNOME Software/Text Editor/gedit declare it, and
        /// running their Exec directly can exit 0 having
        /// only forwarded to a service that never shows a
        /// window when no session bus activation happened.
        pub dbus_activatable: bool,
    }

    impl AppEntry {
        /// Minimal entry for call sites that only carry an argv
        /// (Dock special pins, recents reconstruction fills the
        /// rest from the fields it stored).
        pub fn simple(id: &str, name: &str, exec: Vec<String>, icon: &str, categories: &str) -> AppEntry {
            AppEntry {
                id: id.to_string(),
                name: name.to_string(),
                comment: String::new(),
                exec,
                icon: icon.to_string(),
                categories: categories.to_string(),
                terminal: false,
                try_exec: None,
                workdir: None,
                desktop_file: String::new(),
                startup_wm_class: None,
                mime_types: Vec::new(),
                only_show_in: Vec::new(),
                not_show_in: Vec::new(),
                dbus_activatable: false,
            }
        }

        /// Desktop Entry spec visibility for a session
        /// whose $XDG_CURRENT_DESKTOP is `desktops`
        /// (colon list, in order): the first name that
        /// appears in either list decides — in
        /// OnlyShowIn shows, in NotShowIn hides — and
        /// with no match the default is shown unless
        /// OnlyShowIn is present. Note the entry the
        /// owner photographed, "KDE System Settings"
        /// (kdesystemsettings.desktop), is
        /// `NotShowIn=KDE;` — deliberately shown on
        /// every desktop EXCEPT KDE — so no correct
        /// spec filter hides it; keeping it out of
        /// Markhor OS is an image/package choice.
        pub fn shown_in(&self, desktops: &[String]) -> bool {
            for d in desktops {
                if self.only_show_in.iter().any(|x| x == d) {
                    return true;
                }
                if self.not_show_in.iter().any(|x| x == d) {
                    return false;
                }
            }
            self.only_show_in.is_empty()
        }
    }

    /// $XDG_CURRENT_DESKTOP as its colon-separated list
    /// (markhor-session sets it to "Markhor"). Unset or
    /// empty — a component started outside the session —
    /// still answers as Markhor: this scanner only ever
    /// feeds Markhor surfaces, and treating "unknown" as
    /// "show everything" is what put foreign settings
    /// dialogs in Markpad.
    pub fn current_desktops() -> Vec<String> {
        let list: Vec<String> = std::env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .split(':')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if list.is_empty() { vec!["Markhor".to_string()] } else { list }
    }

    /// Tokenise an Exec= line per the Desktop Entry spec:
    /// arguments are split on unquoted whitespace, double quotes
    /// group, and a backslash escapes the next character (the
    /// g_shell_parse_argv behaviour real desktops follow).
    /// r300fix batch2: single quotes group too. Debian's
    /// im-launch autostart entry is
    /// `Exec=sh -c 'if [ ... ]; then exec ... im-launch true; fi'`
    /// — splitting on the spaces inside the single-quoted
    /// script handed sh the fragment `'if` and every login
    /// raised "Could not open sh — Syntax error". Real
    /// desktops (glib) honour single quotes here; inside
    /// them everything is literal, as in shell.
    pub fn tokenise_exec(raw: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut cur = String::new();
        let mut quote: Option<char> = None;
        let mut has = false;
        let mut chars = raw.chars();
        while let Some(c) = chars.next() {
            match (quote, c) {
                (Some('\''), '\'') => { quote = None; has = true; }
                (Some('\''), c) => { cur.push(c); has = true; }
                (Some('"'), '"') => { quote = None; has = true; }
                (_, '\\') if quote != Some('\'') => match chars.next() {
                    Some(n) => {
                        cur.push(n);
                        has = true;
                    }
                    None => {}
                },
                (None, '"') => { quote = Some('"'); has = true; }
                (None, '\'') => { quote = Some('\''); has = true; }
                (None, c) if c.is_whitespace() => {
                    if has {
                        out.push(std::mem::take(&mut cur));
                        has = false;
                    }
                }
                (_, c) => {
                    cur.push(c);
                    has = true;
                }
            }
        }
        if has {
            out.push(cur);
        }
        out
    }

    /// Expand the field codes in an entry's Exec per the spec:
    /// %f/%F files, %u/%U urls, %i → "--icon <Icon>", %c → the
    /// app name, %k → the .desktop path, %% → a literal %.
    /// Deprecated codes (%d %D %n %N %v %m) are dropped. When
    /// files are supplied but the Exec has no file code, they
    /// are appended (the behaviour every launcher user expects).
    pub fn expand_exec(entry: &AppEntry, files: &[String], urls: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut saw_file_code = false;
        for tok in &entry.exec {
            match tok.as_str() {
                "%f" => {
                    saw_file_code = true;
                    if let Some(f) = files.first() {
                        out.push(f.clone());
                    }
                }
                "%F" => {
                    saw_file_code = true;
                    out.extend(files.iter().cloned());
                }
                "%u" => {
                    saw_file_code = true;
                    if let Some(u) = urls.first().or(files.first()) {
                        out.push(u.clone());
                    }
                }
                "%U" => {
                    saw_file_code = true;
                    out.extend(urls.iter().cloned());
                    if urls.is_empty() {
                        out.extend(files.iter().cloned());
                    }
                }
                "%i" => {
                    if !entry.icon.is_empty() {
                        out.push("--icon".into());
                        out.push(entry.icon.clone());
                    }
                }
                "%c" => out.push(entry.name.clone()),
                "%k" => {
                    if !entry.desktop_file.is_empty() {
                        out.push(entry.desktop_file.clone());
                    }
                }
                "%d" | "%D" | "%n" | "%N" | "%v" | "%m" => {}
                _ => {
                    // In-token substitution for the codes the spec
                    // allows inside an argument (%c, %k, %%).
                    if tok.contains('%') {
                        let s = tok
                            .replace("%%", "\u{1}")
                            .replace("%c", &entry.name)
                            .replace("%k", &entry.desktop_file)
                            .replace('\u{1}', "%");
                        out.push(s);
                    } else {
                        out.push(tok.clone());
                    }
                }
            }
        }
        if !saw_file_code && !files.is_empty() {
            out.extend(files.iter().cloned());
        }
        out
    }

    /// True when `cmd` resolves on PATH (or is an existing path).
    pub fn exe_exists(cmd: &str) -> bool {
        if cmd.contains('/') {
            return std::path::Path::new(cmd).exists();
        }
        std::env::var_os("PATH")
            .map(|paths| {
                std::env::split_paths(&paths).any(|p| {
                    let cand = p.join(cmd);
                    cand.is_file()
                })
            })
            .unwrap_or(false)
    }

    /// Wrap an argv in the session's terminal emulator for a
    /// Terminal=true entry: the first available of
    /// xfce4-terminal / kgx / xterm / gnome-terminal. The
    /// terminal's own profile (applied by markhor-session /
    /// Settings) styles the window either way.
    ///
    /// xfce4-terminal takes `-x`, never `-e` (2026-12-19
    /// Markpad audit, proved live): its `-e/--command`
    /// consumes ONE string, so the rest of the argv is
    /// parsed as xfce4-terminal's own options and the
    /// launch dies (`xfce4-terminal -e sh -c ...` ->
    /// `Unknown option "-c"`, exit 1, no window). Bare
    /// `htop` happened to work, which hid it; every
    /// Terminal=true entry with a flag (`vim %F` style,
    /// `htop --delay=5`, Settings' admin tools) failed
    /// silently. `-x/--execute` runs the remainder of
    /// the command line as argv, which is what an Exec
    /// line is. xterm's `-e` and gnome-terminal's `--`
    /// already take argv.
    pub fn terminal_wrap(argv: &[String]) -> Option<Vec<String>> {
        if argv.is_empty() {
            return None;
        }
        for (term, flag) in [("xfce4-terminal", "-x"), ("kgx", "-e"), ("xterm", "-e"), ("gnome-terminal", "--")] {
            if exe_exists(term) {
                let mut out = vec![term.to_string(), flag.to_string()];
                out.extend(argv.iter().cloned());
                return Some(out);
            }
        }
        None
    }

    /// Surface a launch failure where the user can see it: the
    /// session log (via the caller's component name) plus a real
    /// desktop notification through notify-send (markhor-notify
    /// records it in history). Silent failure is the defect
    /// item N3 exists to kill.
    /// Watch a just-spawned app for an early death
    /// (2026-12-30 owner verdict (1): double-click "often
    /// doesn't load at all"). spawn() succeeding only means
    /// fork+exec worked; the app can still die in its first
    /// seconds (missing library, bad config, no session
    /// bus) and stderr went to /dev/null, so the click
    /// looked dead with no error anywhere. The watcher
    /// drains stderr (capped tail kept, pipe never fills)
    /// and, on a non-zero exit within 4 s, surfaces the
    /// last stderr line via log + notification. Exit 0
    /// early is NOT a failure: single-instance apps
    /// (Firefox, GTK GApplication) forward to the running
    /// instance and exit 0. The thread also reaps the
    /// child, so launches stop leaving zombies in the
    /// Dock/launcher for the session's lifetime.
    /// Pure: is this an early-death launch failure worth
    /// surfacing? Non-zero exit inside the window only;
    /// exit 0 early is single-instance forwarding.
    pub fn early_launch_failure(elapsed_secs: f64, success: bool) -> bool {
        elapsed_secs < 4.0 && !success
    }

    fn watch_launch(
        mut child: std::process::Child,
        component: String,
        name: String,
        notify: bool,
    ) {
        std::thread::spawn(move || {
            let started = std::time::Instant::now();
            // Drain stderr on its own thread into a shared
            // tail. Round-4 audit: the old shape read stderr
            // to EOF *before* wait(), so an app that died at
            // once but left a grandchild holding the pipe
            // (daemonising helpers, shell wrappers) was only
            // noticed when the pipe closed — by then the 4 s
            // early window had passed and the failure was
            // never reported. Exit time is what counts.
            let tail = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
            if let Some(mut err) = child.stderr.take() {
                let tail = tail.clone();
                std::thread::spawn(move || {
                    use std::io::Read;
                    let mut buf = [0u8; 4096];
                    loop {
                        match err.read(&mut buf) {
                            Ok(0) | Err(_) => break,
                            Ok(n) => {
                                let mut t = tail.lock().unwrap();
                                t.push_str(&String::from_utf8_lossy(&buf[..n]));
                                if t.len() > 4096 {
                                    let cut = t.len() - 4096;
                                    t.drain(..cut);
                                }
                            }
                        }
                    }
                });
            }
            let status = loop {
                match child.try_wait() {
                    Ok(Some(st)) => break Ok(st),
                    Ok(None) => std::thread::sleep(
                        std::time::Duration::from_millis(50)),
                    Err(e) => break Err(e),
                }
            };
            let elapsed = started.elapsed().as_secs_f64();
            if let Ok(st) = status {
                if early_launch_failure(elapsed, st.success()) {
                    // Brief grace for the drain thread to
                    // deliver the last stderr line.
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    let tail = tail.lock().unwrap().clone();
                    let last = tail.lines().rev()
                        .find(|l| !l.trim().is_empty())
                        .unwrap_or("exited immediately")
                        .trim().chars().take(240).collect::<String>();
                    if notify {
                        report_launch_failure(&component, &name,
                            &format!("{} ({})", last, st));
                    } else {
                        // Autostart helper: log the raw
                        // reason, never a login notification
                        // with shell text in it.
                        crate::log(&component, &format!(
                            "LAUNCH_FAIL app={} error={} ({})",
                            name, last, st));
                    }
                }
            }
        });
    }

    /// Spawn argv with stderr piped into watch_launch.
    /// Returns the pid; spawn errors are the caller's to
    /// report (they are synchronous and exact).
    fn spawn_watched(
        argv: &[String],
        workdir: Option<&str>,
        component: &str,
        name: &str,
    ) -> Result<u32, String> {
        spawn_watched_notify(argv, workdir, component, name, true)
    }

    fn spawn_watched_notify(
        argv: &[String],
        workdir: Option<&str>,
        component: &str,
        name: &str,
        notify: bool,
    ) -> Result<u32, String> {
        let mut cmd = std::process::Command::new(&argv[0]);
        cmd.args(&argv[1..])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());
        if let Some(wd) = workdir {
            if !wd.is_empty() {
                cmd.current_dir(wd);
            }
        }
        let child = cmd.spawn()
            .map_err(|e| format!("{}: {}", argv[0], e))?;
        let pid = child.id();
        watch_launch(child, component.to_string(), name.to_string(), notify);
        Ok(pid)
    }

    /// D-Bus activation argv for a DBusActivatable entry:
    /// org.freedesktop.Application.Activate (or Open with
    /// files) on the bus name = desktop id, object path =
    /// id with dots as slashes. Pure, unit-tested.
    pub fn dbus_activate_argv(id: &str, files: &[String]) -> Vec<String> {
        let path = format!("/{}", id.replace('.', "/").replace('-', "_"));
        if files.is_empty() {
            vec!["gdbus".into(), "call".into(), "--session".into(),
                 "--dest".into(), id.to_string(),
                 "--object-path".into(), path,
                 "--method".into(),
                 "org.freedesktop.Application.Activate".into(),
                 "{}".into()]
        } else {
            let uris = files.iter()
                .map(|f| format!("'{}'", f.replace('\'', "%27")))
                .collect::<Vec<_>>().join(", ");
            vec!["gdbus".into(), "call".into(), "--session".into(),
                 "--dest".into(), id.to_string(),
                 "--object-path".into(), path,
                 "--method".into(),
                 "org.freedesktop.Application.Open".into(),
                 format!("[{}]", uris), "{}".into()]
        }
    }

    pub fn report_launch_failure(component: &str, name: &str, err: &str) {
        // r300fix batch2: the raw reason (shell syntax
        // errors, library paths, argv) goes to the log
        // only — the notification a person reads is a
        // plain sentence, never raw command output.
        crate::log(component, &format!("LAUNCH_FAIL app={} error={}", name, err));
        let _ = std::process::Command::new("notify-send")
            .args(["-a", "Markhor", &format!("Could not open {}", name),
                   "It may not be installed, or it stopped while starting."])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
    }

    /// Launch a .desktop entry the way the spec intends
    /// (v0.0.12 item N3): TryExec honoured, field codes
    /// expanded, Terminal=true wrapped in a terminal, Path=
    /// honoured. Every failure is reported (log + notification)
    /// and returned; success logs LAUNCH_OK with the pid.
    pub fn launch_entry(
        entry: &AppEntry,
        files: &[String],
        urls: &[String],
        component: &str,
    ) -> Result<u32, String> {
        let attempt = (|| -> Result<u32, String> {
            if let Some(t) = &entry.try_exec {
                if !exe_exists(t) {
                    return Err(format!("TryExec {} is not installed", t));
                }
            }
            let argv = expand_exec(entry, files, urls);
            if argv.is_empty() {
                return Err("empty Exec line".into());
            }
            if !exe_exists(&argv[0]) {
                return Err(format!("{}: No such file or directory (os error 2)", argv[0]));
            }
            // DBusActivatable: activate over the session
            // bus when gdbus + a bus exist; the watcher
            // reports a failed activation (gdbus exits
            // non-zero with the reason on stderr) instead
            // of the old silent Exec no-op. No bus/gdbus
            // falls back to the Exec line.
            if entry.dbus_activatable && !entry.terminal
                && exe_exists("gdbus")
                && std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some()
            {
                let argv = dbus_activate_argv(&entry.id, files);
                return spawn_watched(&argv, None, component, &entry.name);
            }
            let argv = if entry.terminal {
                terminal_wrap(&argv)
                    .ok_or_else(|| "no terminal emulator available for a Terminal=true app".to_string())?
            } else {
                argv
            };
            spawn_watched(&argv, entry.workdir.as_deref(),
                          component, &entry.name)
        })();
        match attempt {
            Ok(pid) => {
                crate::log(component, &format!("LAUNCH_OK app={} pid={}", entry.name, pid));
                Ok(pid)
            }
            Err(e) => {
                report_launch_failure(component, &entry.name, &e);
                Err(e)
            }
        }
    }

    /// Public handle for other components (markhor-files' Open With
    /// submenu needs to parse .desktop files it found by their
    /// MimeType= lines).
    pub fn parse_desktop_pub(path: &std::path::Path) -> Option<AppEntry> {
        parse_desktop(path)
    }

    fn parse_desktop(path: &std::path::Path) -> Option<AppEntry> {
        parse_desktop_flagged(path).and_then(|(app, hidden)| if hidden { None } else { Some(app) })
    }

    /// parse_desktop that also reports Hidden=/NoDisplay=
    /// instead of dropping the entry — the Dock needs those
    /// identities to keep background windows (ibus, indicator
    /// helpers: NoDisplay entries) out of its running tiles
    /// (2026-12-28 real-HW defect).
    fn parse_desktop_flagged(path: &std::path::Path) -> Option<(AppEntry, bool)> {
        let text = std::fs::read_to_string(path).ok()?;
        let (mut name, mut exec, mut icon, mut cats) = (None, None, None, String::new());
        let (mut comment, mut terminal, mut try_exec, mut workdir) =
            (String::new(), false, None, None);
        let mut startup_wm_class = None;
        let mut hidden = false;
        let mut mime_types: Vec<String> = Vec::new();
        let (mut only_show_in, mut not_show_in) = (Vec::new(), Vec::new());
        let mut dbus_activatable = false;
        let list = |v: &str| -> Vec<String> {
            v.split(';').map(|x| x.trim().to_string())
                .filter(|x| !x.is_empty()).collect()
        };
        let mut in_entry = false;
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('[') {
                in_entry = line == "[Desktop Entry]";
                continue;
            }
            if !in_entry || line.starts_with('#') {
                continue;
            }
            // 2026-12-19 Markpad audit: split key/value
            // properly instead of matching whole lines.
            // The old parser only recognised the exact
            // strings "Terminal=true" / "NoDisplay=true" /
            // "Hidden=true", so the spec-legal (and
            // hand-edited-file common) "NoDisplay = true"
            // or "Terminal = true" was silently ignored —
            // a hidden entry shown, a TUI launched with no
            // terminal. Localised keys (Name[ur]=) keep
            // their bracket and never match the plain key.
            let Some((key, v)) = line.split_once('=') else { continue };
            let (key, v) = (key.trim(), v.trim());
            match key {
                "Name" if name.is_none() => name = Some(v.to_string()),
                "Exec" if exec.is_none() => exec = Some(v.to_string()),
                "Icon" if icon.is_none() => icon = Some(v.to_string()),
                "Categories" => cats = v.to_string(),
                "Comment" if comment.is_empty() => comment = v.to_string(),
                "Terminal" => terminal = v == "true",
                "TryExec" if try_exec.is_none() => try_exec = Some(v.to_string()),
                "Path" if workdir.is_none() => workdir = Some(v.to_string()),
                "StartupWMClass" if startup_wm_class.is_none() => {
                    startup_wm_class = Some(v.to_string())
                }
                "MimeType" => mime_types = list(v),
                "DBusActivatable" => dbus_activatable = v == "true",
                "OnlyShowIn" => only_show_in = list(v),
                "NotShowIn" => not_show_in = list(v),
                "Hidden" | "NoDisplay" if v == "true" => hidden = true,
                "Type" if v != "Application" => return None,
                _ => {}
            }
        }
        // v0.0.12 item N3: the Exec line is tokenised per spec
        // (quotes honoured) and field codes are KEPT — they are
        // expanded at launch time by expand_exec, with the
        // entry's files/urls. (The old parser deleted every
        // %-token and ignored Terminal=/TryExec=/Path=.)
        let exec_clean = tokenise_exec(&exec?);
        if exec_clean.is_empty() {
            return None;
        }
        Some((AppEntry {
            id: path.file_stem()?.to_string_lossy().to_string(),
            name: name?,
            comment,
            exec: exec_clean,
            icon: icon.unwrap_or_default(),
            categories: cats,
            terminal,
            try_exec,
            workdir,
            desktop_file: path.to_string_lossy().to_string(),
            startup_wm_class,
            mime_types,
            only_show_in,
            not_show_in,
            dbus_activatable,
        }, hidden))
    }

    /// ~/.config/mimeapps.list path for a home dir.
    pub fn mimeapps_path_in(home: &std::path::Path) -> std::path::PathBuf {
        home.join(".config/mimeapps.list")
    }

    /// Default app desktop-id for a mime type from
    /// mimeapps.list [Default Applications] (v0.0.155;
    /// same file/format markhor-files Open With reads).
    pub fn default_app_id_in(path: &std::path::Path, mime: &str) -> Option<String> {
        let text = std::fs::read_to_string(path).ok()?;
        let mut in_section = false;
        for line in text.lines() {
            let l = line.trim();
            if l.starts_with('[') {
                in_section = l == "[Default Applications]";
            } else if in_section {
                if let Some((k, v)) = l.split_once('=') {
                    if k.trim() == mime {
                        return v.trim().trim_end_matches(';')
                            .split(';').next().map(|s| s.to_string());
                    }
                }
            }
        }
        None
    }

    /// Persist default app for several mime types at once,
    /// preserving other sections/keys (v0.0.155 Default
    /// Apps picker writes a whole category, e.g. browser =
    /// http+https+text/html).
    pub fn set_default_apps_in(
        path: &std::path::Path, mimes: &[&str], desktop_id: &str,
    ) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let existing = std::fs::read_to_string(path).unwrap_or_default();
        let mut out: Vec<String> = Vec::new();
        let mut in_section = false;
        let mut saw_section = false;
        let mut pending: Vec<&str> = mimes.to_vec();
        for line in existing.lines() {
            let l = line.trim();
            if l.starts_with('[') {
                if in_section {
                    for mime in pending.drain(..) {
                        out.push(format!("{}={};", mime, desktop_id));
                    }
                }
                in_section = l == "[Default Applications]";
                if in_section { saw_section = true; }
                out.push(line.to_string());
            } else if in_section
                && pending.iter().any(|mime| l.split('=').next().map(|k| k.trim()) == Some(mime))
            {
                let mime = l.split('=').next().unwrap().trim();
                out.push(format!("{}={};", mime, desktop_id));
                pending.retain(|m| *m != mime);
            } else {
                out.push(line.to_string());
            }
        }
        if !saw_section {
            out.push("[Default Applications]".into());
        }
        for mime in pending {
            out.push(format!("{}={};", mime, desktop_id));
        }
        std::fs::write(path, out.join("\n") + "\n")
    }

    /// Recently launched apps, most recent first (for the Dock's
    /// recents section, v0.0.9). Stored as JSON in the data dir;
    /// written by record_recent on every launch from the launcher
    /// or the Dock.
    pub fn recents() -> Vec<AppEntry> {
        let path = crate::data_dir().join("recent-apps.json");
        let Ok(text) = std::fs::read_to_string(&path) else { return Vec::new() };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
        let Some(arr) = v.as_array() else { return Vec::new() };
        arr.iter()
            .filter_map(|o| {
                let mut e = AppEntry::simple(
                    o.get("id")?.as_str()?,
                    o.get("name")?.as_str()?,
                    o.get("exec")?
                        .as_array()?
                        .iter()
                        .filter_map(|e| e.as_str().map(|s| s.to_string()))
                        .collect(),
                    o.get("icon").and_then(|i| i.as_str()).unwrap_or(""),
                    o.get("categories").and_then(|i| i.as_str()).unwrap_or(""),
                );
                e.terminal = o.get("terminal").and_then(|t| t.as_bool()).unwrap_or(false);
                Some(e)
            })
            .collect()
    }

    /// Record a launch at the head of the recents list (deduped by
    /// id, capped at 10).
    pub fn record_recent(app: &AppEntry) {
        let mut list = recents();
        list.retain(|a| a.id != app.id);
        list.insert(0, app.clone());
        list.truncate(10);
        let arr: Vec<serde_json::Value> = list
            .iter()
            .map(|a| {
                serde_json::json!({
                    "id": a.id,
                    "name": a.name,
                    "exec": a.exec,
                    "icon": a.icon,
                    "categories": a.categories,
                    "terminal": a.terminal,
                })
            })
            .collect();
        let path = crate::data_dir().join("recent-apps.json");
        let _ = std::fs::write(path, serde_json::Value::Array(arr).to_string());
    }

    /// Directories `scan` reads, user dir first.
    /// The one application-directory list (R46): Markpad,
    /// Minder Open With and Store all read this, so an app
    /// visible in one is visible in every surface.
    pub fn application_dirs() -> Vec<std::path::PathBuf> {
        scan_dirs()
    }

    fn scan_dirs() -> Vec<std::path::PathBuf> {
        scan_dirs_from(
            &crate::home_dir(),
            std::env::var("XDG_DATA_HOME").ok().as_deref(),
            std::env::var("XDG_DATA_DIRS").ok().as_deref(),
        )
    }

    /// R46: app discovery ignored XDG_DATA_HOME /
    /// XDG_DATA_DIRS entirely and read a raw $HOME, so apps
    /// installed under a custom prefix, Flatpak exports
    /// (which arrive via XDG_DATA_DIRS), Nix or /opt never
    /// appeared in Markpad/Moonlight, and a relative HOME
    /// scanned a cwd-relative dir. Spec order now: user
    /// data home, then each XDG_DATA_DIRS entry (default
    /// /usr/local/share:/usr/share — note /usr/local wins
    /// over /usr, the old order had it backwards).
    /// Relative entries are invalid per spec and skipped;
    /// duplicates collapse keeping first (highest) place.
    pub(crate) fn scan_dirs_from(
        home: &std::path::Path,
        data_home: Option<&str>,
        data_dirs: Option<&str>,
    ) -> Vec<std::path::PathBuf> {
        let mut dirs: Vec<std::path::PathBuf> = Vec::new();
        let push = |d: std::path::PathBuf, dirs: &mut Vec<std::path::PathBuf>| {
            if d.is_absolute() && !dirs.contains(&d) {
                dirs.push(d);
            }
        };
        match data_home {
            Some(d) if !d.is_empty() => {
                push(std::path::PathBuf::from(d).join("applications"), &mut dirs)
            }
            _ => push(home.join(".local/share/applications"), &mut dirs),
        }
        let list = data_dirs.filter(|d| !d.is_empty())
            .unwrap_or("/usr/local/share:/usr/share");
        for entry in list.split(':') {
            if !entry.is_empty() {
                push(std::path::PathBuf::from(entry).join("applications"), &mut dirs);
            }
        }
        dirs
    }

    /// Cheap fingerprint of everything `scan` would read: each
    /// .desktop file's path, length and mtime. Lets a long-lived
    /// caller (Markpad/Moonlight) notice an install, removal or
    /// edit immediately instead of serving a TTL-stale app list —
    /// a newly installed app must appear the next time Markpad
    /// opens, not up to a minute later (v0.0.56).
    pub fn scan_stamp() -> u64 {
        scan_stamp_in(&scan_dirs())
    }

    pub(crate) fn scan_stamp_in(dirs: &[std::path::PathBuf]) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut entries: Vec<(std::path::PathBuf, u64, i64, u32)> = Vec::new();
        for dir in dirs {
            if let Ok(rd) = std::fs::read_dir(dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.extension().map(|x| x == "desktop").unwrap_or(false) {
                        if let Ok(md) = e.metadata() {
                            let (secs, nanos) = md
                                .modified()
                                .ok()
                                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                .map(|d| (d.as_secs() as i64, d.subsec_nanos()))
                                .unwrap_or((0, 0));
                            entries.push((p, md.len(), secs, nanos));
                        }
                    }
                }
            }
        }
        entries.sort();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        entries.hash(&mut h);
        h.finish()
    }

    /// All applications this session should show, user dir
    /// first, de-duplicated by id.
    pub fn scan() -> Vec<AppEntry> {
        scan_in(&scan_dirs(), &current_desktops())
    }

    /// Identities (desktop id, StartupWMClass, Exec basename)
    /// of Hidden=/NoDisplay= entries, for callers that must
    /// recognise a running window as background-only. XDG
    /// shadowing honoured the same way as `scan`: the first
    /// dir claiming an id decides, so a visible user copy
    /// un-hides a system NoDisplay entry and vice versa.
    pub fn hidden_identities() -> Vec<String> {
        hidden_identities_in(&scan_dirs())
    }

    pub(crate) fn hidden_identities_in(dirs: &[std::path::PathBuf]) -> Vec<String> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for dir in dirs {
            if let Ok(entries) = std::fs::read_dir(dir) {
                let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
                paths.sort();
                for p in paths {
                    if !p.extension().map(|e| e == "desktop").unwrap_or(false) {
                        continue;
                    }
                    let Some(id) = p.file_stem().map(|x| x.to_string_lossy().to_string())
                    else { continue };
                    if !seen.insert(id) {
                        continue;
                    }
                    if let Some((app, true)) = parse_desktop_flagged(&p) {
                        out.push(app.id.clone());
                        if let Some(wm) = &app.startup_wm_class {
                            out.push(wm.clone());
                        }
                        if let Some(exe) = app.exec.first() {
                            out.push(exe.rsplit('/').next().unwrap_or(exe).to_string());
                        }
                    }
                }
            }
        }
        out
    }

    /// `scan` over explicit dirs/desktops (unit tests).
    ///
    /// 2026-12-19 Markpad audit, three filters the scanner
    /// was missing while autostart had them:
    ///   * OnlyShowIn/NotShowIn against the session desktop
    ///     (a `OnlyShowIn=KDE;` System Settings and the
    ///     `OnlyShowIn=XFCE;` settings dialogs were listed
    ///     in Markpad on Markhor);
    ///   * TryExec: the spec's own "this entry cannot run
    ///     here" declaration. It was checked only at launch,
    ///     so the grid offered apps whose binary is gone
    ///     and the click produced an error notification.
    ///     A missing Exec with NO TryExec still shows, as in
    ///     GNOME/KDE: the package did not declare a probe,
    ///     the binary may be on a path this process does not
    ///     see, and launch_entry already fails loudly;
    ///   * shadowing: the id is claimed BEFORE parsing, so
    ///     a user copy that is Hidden/NoDisplay/malformed
    ///     actually hides the system entry it overrides
    ///     (XDG precedence). Before, parse returned None,
    ///     the id stayed unclaimed, and the system copy
    ///     the user had just hidden came straight back.
    pub(crate) fn scan_in(dirs: &[std::path::PathBuf], desktops: &[String]) -> Vec<AppEntry> {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for dir in dirs {
            if let Ok(entries) = std::fs::read_dir(dir) {
                let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
                paths.sort();
                for p in paths {
                    if !p.extension().map(|e| e == "desktop").unwrap_or(false) {
                        continue;
                    }
                    let Some(id) = p.file_stem().map(|x| x.to_string_lossy().to_string())
                    else { continue };
                    if !seen.insert(id) {
                        continue;
                    }
                    if let Some(app) = parse_desktop(&p) {
                        if app.shown_in(desktops)
                            && app.try_exec.as_deref().map(exe_exists).unwrap_or(true)
                        {
                            out.push(app);
                        }
                    }
                }
            }
        }
        out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
        out
    }

    /// Normalise an identifier for fuzzy equality: lowercase,
    /// alphanumerics only ("Xfce4-terminal", "org.xfce.terminal" and
    /// "xfce4_terminal" all collapse to comparable forms).
    fn norm_id(s: &str) -> String {
        s.chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .flat_map(|c| c.to_lowercase())
            .collect()
    }

    /// Resolve a window's WM_CLASS (instance, class) to the display
    /// Name= of its .desktop entry — what the menu bar should show
    /// (v0.0.7: the panel used to print the raw class, e.g.
    /// "Xfce4-terminal"). Matching, strongest first:
    ///   0. StartupWMClass == class or instance (the freedesktop
    ///      declaration; markhor-terminal declares xfce4-terminal, so
    ///      its windows are "Terminal", not the system entry's
    ///      "Xfce Terminal" — v0.0.54);
    ///   1. desktop id == class or instance (normalised);
    ///   2. desktop id's last dotted segment == class/instance
    ///      (org.xfce.terminal vs class "terminal");
    ///   3. Exec basename == class/instance (xfce4-terminal);
    ///   4. Exec basename or id with a release suffix stripped
    ///      (firefox-esr vs class "Firefox").
    /// Returns None when nothing matches; callers fall back to a
    /// prettified class name.
    pub fn display_name_for_class(apps: &[AppEntry], instance: &str, class: &str) -> Option<String> {
        let keys: Vec<String> = [class, instance]
            .iter()
            .map(|k| norm_id(k))
            .filter(|k| !k.is_empty())
            .collect();
        if keys.is_empty() {
            return None;
        }
        let has = |cand: &str| -> bool {
            let n = norm_id(cand);
            !n.is_empty() && keys.iter().any(|k| *k == n)
        };
        for a in apps {
            if let Some(wm) = &a.startup_wm_class {
                if has(wm) {
                    return Some(a.name.clone());
                }
            }
        }
        for a in apps {
            if has(&a.id) {
                return Some(a.name.clone());
            }
        }
        for a in apps {
            if let Some(seg) = a.id.rsplit('.').next() {
                if has(seg) {
                    return Some(a.name.clone());
                }
            }
        }
        for a in apps {
            if let Some(exe) = a.exec.first() {
                let base = exe.rsplit('/').next().unwrap_or(exe);
                if has(base) {
                    return Some(a.name.clone());
                }
            }
        }
        for a in apps {
            let mut cands: Vec<String> = Vec::new();
            if let Some(exe) = a.exec.first() {
                cands.push(exe.rsplit('/').next().unwrap_or(exe).to_string());
            }
            cands.push(a.id.clone());
            for cand in cands {
                let stem = cand
                    .split(['-', '_'])
                    .next()
                    .unwrap_or(&cand)
                    .to_string();
                if has(&stem) {
                    return Some(a.name.clone());
                }
            }
        }
        None
    }

    /// Last-resort display name from a raw WM_CLASS string: separators
    /// become spaces and each word is capitalised
    /// ("xfce4-terminal" -> "Xfce4 Terminal", "markhor-settings" ->
    /// "Markhor Settings"). Used only when no .desktop entry matches.
    pub fn prettify_class(class: &str) -> String {
        let words: Vec<String> = class
            .split(['-', '_', ' '])
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut chars = w.chars();
                match chars.next() {
                    Some(first) => {
                        first.to_uppercase().collect::<String>() + chars.as_str()
                    }
                    None => String::new(),
                }
            })
            .collect();
        if words.is_empty() {
            "App".into()
        } else {
            words.join(" ")
        }
    }

    /// Spawn an application's Exec line (detached).
    /// Early non-zero exit is surfaced by watch_launch
    /// (log + notification) — a raw argv has no display
    /// name, so the program basename stands in.
    pub fn launch(exec: &[String]) -> bool {
        if exec.is_empty() {
            return false;
        }
        let name = exec[0].rsplit('/').next().unwrap_or(&exec[0]).to_string();
        launch_named(exec, &name, true)
    }

    /// Launch with a human display name. `notify=false`
    /// is the login-autostart path: a helper that fails
    /// at login is logged with its real reason but does
    /// not raise a notification every single login
    /// (owner: the im-launch shell error in Notice
    /// Center EVERY LOGIN).
    pub fn launch_named(exec: &[String], name: &str, notify: bool) -> bool {
        if exec.is_empty() {
            return false;
        }
        match spawn_watched_notify(exec, None, "markhor-launch", name, notify) {
            Ok(pid) => {
                crate::log("markhor-launch",
                    &format!("LAUNCH_OK app={} pid={}", name, pid));
                true
            }
            Err(e) => {
                if notify {
                    report_launch_failure("markhor-launch", name, &e);
                } else {
                    crate::log("markhor-launch", &format!(
                        "LAUNCH_FAIL app={} error={}", name, e));
                }
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r300fix_batch2_bt_mic_volume() {
        // bluetoothctl exits 0 while printing failure.
        assert!(hw::bt_output_failed(
            "Failed to set power on: org.bluez.Error.Failed"));
        assert!(hw::bt_output_failed("No default controller available"));
        assert!(!hw::bt_output_failed("Changing power on succeeded"));
        let e = hw::bt_error_human("Turning Bluetooth on",
            "Failed to set power on: org.bluez.Error.Blocked");
        assert!(e.contains("blocked"), "{e}");
        assert!(!e.contains("org.bluez"), "{e}");
        assert_eq!(hw::parse_bt_controllers(
            "Controller 5C:F3:70:AA:10:01 markhor-demo\n\
             Controller 00:11:22:33:44:55 dongle\n"),
            vec!["5C:F3:70:AA:10:01", "00:11:22:33:44:55"]);
        // Batch A: select-then-power in ONE session,
        // rfkill parsing, human errors, MAC-free names.
        assert_eq!(hw::bt_power_script("5C:F3:70:AA:10:01", true),
                   "select 5C:F3:70:AA:10:01\npower on\nquit\n");
        assert_eq!(hw::parse_rfkill_blocked(
            "2: hci0: Bluetooth\n\tSoft blocked: yes\n\
             \tHard blocked: no\n"), (true, false));
        assert_eq!(hw::parse_rfkill_blocked(
            "2: hci0: Bluetooth\n\tSoft blocked: no\n\
             \tHard blocked: yes\n"), (false, true));
        assert!(hw::bt_output_failed(
            "Failed to connect: org.bluez.Error.NotReady"));
        assert!(hw::bt_output_failed("No agent registered"));
        let e = hw::bt_error_human("Turning Bluetooth on", "hard blocked");
        assert!(e.contains("hardware"), "{e}");
        let e = hw::bt_error_human("Turning Bluetooth on",
            "Failed: Access denied");
        assert!(!e.contains("Access denied"), "{e}");
        // r300fix3 permissions: the no-space D-Bus /
        // BlueZ / polkit spellings are detected, map to
        // the exact group fix, and never leak raw names.
        for raw in [
            "Failed to set power on: org.bluez.Error.NotAuthorized",
            "Error: GDBus.Error:org.freedesktop.DBus.Error.AccessDenied: Connection is not allowed",
            "Authentication is required to change Bluetooth state",
            "rfkill: cannot open /dev/rfkill: Permission denied",
        ] {
            assert!(hw::bt_is_not_authorized(raw), "{raw}");
            assert!(hw::bt_output_failed(raw), "{raw}");
            let e = hw::bt_error_human_ctx("Turning Bluetooth on",
                raw, Some(false), "alex");
            assert!(e.contains("usermod -aG bluetooth alex"), "{e}");
            assert!(e.contains("log out"), "{e}");
            assert!(!e.contains("org.bluez"), "{e}");
            assert!(!e.contains("AccessDenied"), "{e}");
            assert!(!e.contains("NotAuthorized"), "{e}");
        }
        // Already in the group: re-login / service
        // restart is the fix, not another usermod.
        let e = hw::bt_error_human_ctx("Turning Bluetooth on",
            "org.bluez.Error.NotAuthorized", Some(true), "alex");
        assert!(e.contains("log out and back in"), "{e}");
        assert!(e.contains("systemctl restart bluetooth"), "{e}");
        assert!(!e.contains("usermod"), "{e}");
        // Unknown membership still names the group fix.
        let e = hw::bt_error_human_ctx("Turning Bluetooth on",
            "AccessDenied", None, "");
        assert!(e.contains("usermod -aG bluetooth"), "{e}");
        // Non-permission failures keep their own mapping.
        assert!(!hw::bt_is_not_authorized(
            "Failed to set power on: org.bluez.Error.Blocked"));
        assert!(hw::bt_groups_include_bluetooth(
            "alex sudo audio bluetooth plugdev"));
        assert!(!hw::bt_groups_include_bluetooth(
            "alex sudo audio plugdev"));
        assert!(!hw::bt_groups_include_bluetooth(
            "alex bluetoothx"));
        assert!(hw::is_mac_like("41:42:0A:11:22:33"));
        assert!(hw::is_mac_like("41-42-0A-11-22-33"));
        assert!(hw::is_mac_like("41420A112233"));
        assert!(!hw::is_mac_like("Alex Headphones"));
        assert_eq!(hw::bt_device_display_name(
            "41-42-0A-77-88-99", "41:42:0A:77:88:99", ""),
            "Unknown device");
        assert_eq!(hw::bt_device_display_name(
            "41:42:0A:77:88:99", "41:42:0A:77:88:99", "Headphones"),
            "Bluetooth headphones");
        assert_eq!(hw::bt_device_display_name(
            "Alex Headphones 41:42:0A:11:22:33",
            "41:42:0A:11:22:33", "Headphones"),
            "Alex Headphones");
        let d = hw::parse_bt_device(
            "Device 41:42:0A:77:88:99 41-42-0A-77-88-99",
            "\tAlias: 41-42-0A-77-88-99\n\tPaired: no\n\
             \tConnected: no\n\tIcon: audio-headphones\n").unwrap();
        assert_eq!(d.name, "Bluetooth headphones");
        assert!(!d.name.contains("41"));
        let d = hw::parse_bt_device(
            "Device 41:42:0A:11:22:33 WH-1000XM5",
            "\tName: WH-1000XM5\n\tAlias: Alex Headphones\n\
             \tPaired: yes\n\tConnected: yes\n\tTrusted: yes\n\
             \tIcon: audio-headphones\n").unwrap();
        assert_eq!(d.name, "Alex Headphones");
        assert!(d.connected && d.paired && d.trusted);
        // Mic: a monitor default is replaced by the
        // first real source; a real default is kept.
        let short = "51\talsa_input.pci.analog-stereo\tmodule\t\
                     s16le\tRUNNING\n\
                     52\talsa_output.pci.analog-stereo.monitor\t\
                     module\ts16le\tIDLE\n";
        assert_eq!(hw::pick_mic_source(
            "alsa_output.pci.analog-stereo.monitor", short).as_deref(),
            Some("alsa_input.pci.analog-stereo"));
        assert_eq!(hw::pick_mic_source(
            "alsa_input.pci.analog-stereo", short).as_deref(),
            Some("alsa_input.pci.analog-stereo"));
        assert_eq!(hw::pick_mic_source("", ""), None);
        // Volume waves: 0/mute, low, mid, high.
        assert_eq!(hw::volume_glyph(Some(0), false), "lucide:volume-x");
        assert_eq!(hw::volume_glyph(Some(80), true), "lucide:volume-x");
        assert_eq!(hw::volume_glyph(Some(20), false), "lucide:volume-1");
        assert_eq!(hw::volume_glyph(Some(50), false), "lucide:volume-2");
        assert_eq!(hw::volume_glyph(Some(90), false), "markhor:volume-3");
        assert_eq!(hw::volume_waves(Some(0), false), 0);
        assert_eq!(hw::volume_waves(Some(20), false), 1);
        assert_eq!(hw::volume_waves(Some(50), false), 2);
        assert_eq!(hw::volume_waves(Some(90), false), 3);
    }

    #[test]
    fn r34_redaction_and_atomic_tmp_symlink() {
        assert_eq!(
            hw::redact_args(&["device", "wifi", "connect", "Home",
                             "password", "hunter2"]),
            "device wifi connect Home password ***");
        // Pre-planted symlink at a predictable temp name
        // must not be written through.
        let dir = std::env::temp_dir().join(format!(
            "markhor-r34-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let victim = dir.join("victim.txt");
        std::fs::write(&victim, "original").unwrap();
        let path = dir.join("cfg.toml");
        // A symlink AT the destination is replaced by the
        // rename, never written through; the temp name is
        // unpredictable (pid+seq+nanos) and create_new.
        #[cfg(unix)]
        std::os::unix::fs::symlink(&victim, &path).unwrap();
        write_atomic_mode(&path, "secret", Some(0o600)).unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "original");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "secret");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap()
                .permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn config_dir_ends_with_markhor() {
        assert!(config_dir().ends_with("markhor"));
    }

    #[test]
    fn toml_roundtrip() {
        let dir = std::env::temp_dir().join("nxcore-test.toml");
        write_toml_json(&dir, &serde_json::json!({"a": 1, "b": "x"})).unwrap();
        let v = read_toml_json(&dir);
        assert_eq!(v["a"], 1);
        assert_eq!(v["b"], "x");
        let _ = std::fs::remove_file(dir);
    }

    #[test]
    fn corrupt_config_preserved_and_write_is_atomic() {
        let dir = std::env::temp_dir().join(format!(
            "markhor-corrupt-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dock.toml");
        std::fs::write(&path, "icon_size = [unclosed\n").unwrap();
        assert_eq!(read_toml_json(&path), serde_json::json!({}));
        let saved = std::fs::read_to_string(dir.join("dock.toml.corrupt"))
            .unwrap();
        assert!(saved.contains("unclosed"), "original preserved");
        // A later different corruption does not clobber it.
        std::fs::write(&path, "other = = bad\n").unwrap();
        let _ = read_toml_json(&path);
        assert!(std::fs::read_to_string(dir.join("dock.toml.corrupt"))
            .unwrap().contains("unclosed"));
        assert!(dir.join("dock.toml.corrupt-1").exists());
        // Unrepresentable value errors and leaves file intact.
        std::fs::write(&path, "keep = 1\n").unwrap();
        assert!(write_toml_json(&path,
            &serde_json::json!({"a": {"b": null}})).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "keep = 1\n");
        // No temp debris after a good write.
        write_toml_json(&path, &serde_json::json!({"a": 2})).unwrap();
        assert_eq!(read_toml_json(&path)["a"], 2);
        let debris: Vec<_> = std::fs::read_dir(&dir).unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().contains("tmp-"))
            .collect();
        assert!(debris.is_empty(), "temp files left: {:?}", debris);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn oversized_config_moved_aside_not_wiped() {
        // R149: >4 MiB at a config path reads as {} but
        // is preserved by rename, not wiped by next write.
        let dir = std::env::temp_dir().join(format!(
            "markhor-oversized-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("dock.toml");
        let f = std::fs::File::create(&path).unwrap();
        f.set_len(5 * 1024 * 1024).unwrap();
        drop(f);
        assert_eq!(read_toml_json(&path), serde_json::json!({}));
        assert!(!path.exists(), "moved aside");
        assert_eq!(std::fs::metadata(dir.join("dock.toml.corrupt"))
            .unwrap().len(), 5 * 1024 * 1024);
        write_toml_json(&path, &serde_json::json!({"a": 1})).unwrap();
        assert_eq!(read_toml_json(&path)["a"], 1);
        assert!(dir.join("dock.toml.corrupt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn write_atomic_readonly_missing_and_permissions() {
        // Round-6: read-only config dir errors honestly
        // (no fake success), a deleted parent is
        // recreated, and chmod 600 survives the rename.
        let dir = std::env::temp_dir().join(format!(
            "markhor-atomic-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let nested = dir.join("gone/deeper/cfg.toml");
        write_atomic(&nested, "a = 1\n").unwrap();
        assert_eq!(std::fs::read_to_string(&nested).unwrap(), "a = 1\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&nested,
                std::fs::Permissions::from_mode(0o600)).unwrap();
            write_atomic(&nested, "a = 2\n").unwrap();
            let mode = std::fs::metadata(&nested).unwrap()
                .permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
            // Root ignores mode bits; only assert the
            // error where it can actually happen. R12: check
            // the real euid, not $USER — this VM runs tests
            // as uid 0 with USER set to a normal name, so the
            // old guard asserted an error root never gets.
            let euid_root = std::fs::read_to_string("/proc/self/status")
                .map(|t| t.lines().any(|l| l.starts_with("Uid:")
                    && l.split_whitespace().nth(1) == Some("0")))
                .unwrap_or(false);
            if !euid_root {
                let parent = nested.parent().unwrap();
                std::fs::set_permissions(parent,
                    std::fs::Permissions::from_mode(0o500)).unwrap();
                assert!(write_atomic(&nested, "a = 3\n").is_err());
                std::fs::set_permissions(parent,
                    std::fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn non_finite_toml_value_drops_only_itself() {
        // Round-6: font_size = inf is valid TOML but not
        // JSON; the whole file used to read as {} and the
        // next toggle wiped every sibling key.
        let dir = std::env::temp_dir().join(format!(
            "markhor-inf-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("metrics.toml");
        std::fs::write(&path,
            "font_size = inf\npanel_height = 30\n\
             animation_scale = nan\nwhen = 2026-12-30T10:00:00Z\n\
             [nested]\nalpha = -inf\nkeep = 7\n").unwrap();
        let v = read_toml_json(&path);
        assert_eq!(v["panel_height"], 30, "sibling survives: {v}");
        assert!(v.get("font_size").is_none(), "inf dropped: {v}");
        assert!(v.get("animation_scale").is_none(), "nan dropped: {v}");
        assert_eq!(v["nested"]["keep"], 7);
        assert!(v["nested"].get("alpha").is_none());
        assert_eq!(v["when"], "2026-12-30T10:00:00Z");
        // Non-UTF8 junk is preserved byte-for-byte.
        std::fs::write(&path, [0xff, 0xfe, 0x00, 0x01]).unwrap();
        assert_eq!(read_toml_json(&path), serde_json::json!({}));
        assert_eq!(std::fs::read(dir.join("metrics.toml.corrupt")).unwrap(),
                   vec![0xff, 0xfe, 0x00, 0x01]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn r39_nmcli_escaped_ssid_and_balanced_volume() {
        // SSID with escaped colon/backslash (nmcli -t
        // shape): naive split truncated it and shifted
        // signal/security.
        let nets = hw::parse_wifi_list(
            "yes:Cafe\\:5G:72:WPA2\nno:Home\\\\Net:40:WPA2\nno::90:WPA2\n");
        assert_eq!(nets.len(), 2);
        assert_eq!(nets[0].ssid, "Cafe:5G");
        assert_eq!(nets[0].signal, 72);
        assert_eq!(nets[0].security, "WPA2");
        assert!(nets[0].active);
        assert_eq!(nets[1].ssid, "Home\\Net");
        // Balanced volume: loudest channel is the volume
        // (was first/left channel — balance ratcheted
        // volume down on every adjustment).
        assert_eq!(hw::parse_percent(
            "Volume: front-left: 16384 /  25% / -36.12 dB,   front-right: 32768 /  50% / -18.06 dB"),
            Some(50));
        assert_eq!(hw::parse_percent("Mono: Playback 75 [75%] [on]"), Some(75));
        assert_eq!(hw::parse_percent("no percent here"), None);
    }

    #[test]
    fn prune_cache_dir_evicts_oldest_and_skips_symlinks() {
        // R40: bounded caches. Oldest mtime evicted first;
        // a symlinked dir inside the cache is never
        // followed (its target survives).
        let root = std::env::temp_dir().join(format!(
            "markhor-prune-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cache = root.join("cache");
        let outside = root.join("outside");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("keep.bin"), vec![7u8; 500]).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, cache.join("link")).unwrap();
        for (name, age_secs) in [("old.bin", 300), ("mid.bin", 200), ("new.bin", 100)] {
            let f = cache.join(name);
            std::fs::write(&f, vec![1u8; 100]).unwrap();
            let t = std::time::SystemTime::now()
                - std::time::Duration::from_secs(age_secs);
            let file = std::fs::File::options().write(true).open(&f).unwrap();
            file.set_modified(t).unwrap();
        }
        let (before, after) = prune_cache_dir(&cache, 150);
        assert_eq!((before, after), (300, 100));
        assert!(!cache.join("old.bin").exists());
        assert!(!cache.join("mid.bin").exists());
        assert!(cache.join("new.bin").exists());
        assert!(outside.join("keep.bin").exists(),
            "symlink target must survive eviction");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn probes_never_panic() {
        let _ = probe::all();
    }

    #[test]
    fn v231_bt_and_sound_parsers() {
        // Bluetooth battery + adapter flags.
        assert_eq!(hw::parse_bt_battery(
            "Device AA:BB\n\tBattery Percentage: 0x50 (80)\n"), Some(80));
        assert_eq!(hw::parse_bt_battery("Device AA:BB\n"), None);
        let (p, d, pa, alias) = hw::parse_bt_adapter(
            "Controller AA:BB (public)\n\tAlias: markhor-demo\n\tPowered: yes\n\tDiscoverable: no\n\tPairable: yes\n");
        assert_eq!((p, d, pa), (Some(true), Some(false), Some(true)));
        assert_eq!(alias, "markhor-demo");
        // pactl devices: ports, channels, mute, default.
        let sinks = hw::parse_pactl_devices(
            "Sink #1\n\tName: alsa_output.pci.analog-stereo\n\tDescription: Built-in Audio Analog Stereo\n\tMute: no\n\tVolume: front-left: 32768 /  50% / -18.06 dB,   front-right: 16384 /  25% / -36.12 dB\n\tPorts:\n\t\tanalog-output-speaker: Speakers (priority: 10000, available)\n\t\tanalog-output-headphones: Headphones (priority: 9000, not available)\n\tActive Port: analog-output-speaker\n",
            "alsa_output.pci.analog-stereo");
        assert_eq!(sinks.len(), 1);
        assert!(sinks[0].is_default);
        assert_eq!(sinks[0].channels, vec![50, 25]);
        assert_eq!(sinks[0].ports.len(), 2);
        assert!(sinks[0].ports[0].2 && !sinks[0].ports[1].2);
        assert_eq!(hw::balance_from_channels(&[50, 25]), Some(-50));
        assert_eq!(hw::balance_from_channels(&[50]), None);
        assert_eq!(hw::balance_volumes(50, -50), (50, 25));
        assert_eq!(hw::balance_volumes(50, 100), (0, 50));
        // Per-app streams.
        let apps = hw::parse_sink_inputs(
            "Sink Input #42\n\tMute: no\n\tVolume: front-left: 65536 / 100% / 0.00 dB\n\tProperties:\n\t\tapplication.name = \"Firefox\"\nSink Input #43\n\tMute: yes\n\tVolume: front-left: 32768 /  50% / -18.06 dB\n");
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].app, "Firefox");
        assert_eq!(apps[0].volume, 100);
        assert!(apps[1].muted);
        assert_eq!(apps[1].app, "Playing app");
    }

    #[test]
    fn scan_stamp_tracks_install_edit_and_removal() {
        let dir = std::env::temp_dir().join(format!("nxcore-stamp-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let dirs = vec![dir.clone()];
        let empty = apps::scan_stamp_in(&dirs);
        assert_eq!(empty, apps::scan_stamp_in(&dirs), "stable when unchanged");
        let f = dir.join("newapp.desktop");
        std::fs::write(&f, "[Desktop Entry]\nName=New\n").unwrap();
        let installed = apps::scan_stamp_in(&dirs);
        assert_ne!(installed, empty, "install must change the stamp");
        std::fs::write(&f, "[Desktop Entry]\nName=Renamed Longer\n").unwrap();
        assert_ne!(apps::scan_stamp_in(&dirs), installed, "edit must change the stamp");
        std::fs::remove_file(&f).unwrap();
        assert_eq!(apps::scan_stamp_in(&dirs), empty, "removal restores the stamp");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn local_parts_and_which() {
        // Epoch in UTC terms: parts must be a sane date in any
        // TZ (1969-12-31 .. 1970-01-01) with a valid weekday.
        let p = local_time_parts_at(0).expect("localtime_r(0)");
        assert!((1969..=1970).contains(&p.y), "{p:?}");
        assert!((1..=12).contains(&p.m) && (1..=31).contains(&p.d));
        assert!(p.h < 24 && p.mi < 60 && p.s < 61 && p.wday < 7);
        // Now: minutes agree with parts.
        let now = local_time_parts().expect("now");
        assert_eq!(local_minutes(), Some(now.h as i64 * 60 + now.mi as i64));
        assert!(which("sh"), "sh is on PATH");
        assert!(!which("markhor-no-such-binary-xyz"));
        assert!(which("/bin/sh"));
        assert!(!which("/bin/markhor-no-such-binary-xyz"));
    }

    fn entry(id: &str, name: &str, exec: &str) -> apps::AppEntry {
        apps::AppEntry::simple(id, name, vec![exec.into()], "", "")
    }

    #[test]
    fn display_name_resolves_desktop_names() {
        let apps = vec![
            entry("org.xfce.terminal", "Xfce Terminal", "xfce4-terminal"),
            entry("firefox-esr", "Firefox Web Browser", "firefox-esr"),
            entry("org.xfce.mousepad", "Mousepad", "mousepad"),
            entry("markhor-settings", "System Settings", "markhor-settings"),
        ];
        // Exec-basename match (the panel's original bug: raw class shown).
        assert_eq!(
            apps::display_name_for_class(&apps, "xfce4-terminal", "Xfce4-terminal"),
            Some("Xfce Terminal".into())
        );
        // Suffix-stripped match (firefox-esr vs class Firefox).
        assert_eq!(
            apps::display_name_for_class(&apps, "firefox", "Firefox"),
            Some("Firefox Web Browser".into())
        );
        // Dotted-id last segment match.
        assert_eq!(
            apps::display_name_for_class(&apps, "mousepad", "Mousepad"),
            Some("Mousepad".into())
        );
        // Direct id match.
        assert_eq!(
            apps::display_name_for_class(&apps, "markhor-settings", "Settings"),
            Some("System Settings".into())
        );
        // No match -> None (caller prettifies).
        assert_eq!(apps::display_name_for_class(&apps, "unknown", "Unknown"), None);
        assert_eq!(apps::display_name_for_class(&apps, "", ""), None);
        // StartupWMClass beats the system entry's Exec match
        // (v0.0.54: markhor-terminal windows are "Terminal").
        let mut markhor_term = entry("markhor-terminal", "Terminal", "markhor-terminal");
        markhor_term.startup_wm_class = Some("xfce4-terminal".into());
        let apps2 = vec![
            entry("org.xfce.terminal", "Xfce Terminal", "xfce4-terminal"),
            markhor_term,
        ];
        assert_eq!(
            apps::display_name_for_class(&apps2, "xfce4-terminal", "Xfce4-terminal"),
            Some("Terminal".into())
        );
    }

    #[test]
    fn terminal_xfconf_props_map_template() {
        let rendered = "[Configuration]\nColorForeground=#f5f5f7\nColorBackground=#000000\n\
            Font=DejaVu Sans Mono 12\nBackgroundMode=TERMINAL_BACKGROUND_TRANSPARENT\n\
            BackgroundDarkness=0.720\nMiscCursorBlinks=TRUE\n\
            CursorShape=TERMINAL_CURSOR_SHAPE_IBEAM\nScrollingLines=10000\n\
            MiscMenubarDefault=FALSE\nMiscToolbarDefault=FALSE\nUnknownKey=x\n";
        let props = terminal_xfconf_props(rendered, "/usr/bin/markhor-terminal --tab-shell");
        let get = |n: &str| props.iter().find(|p| p.name == n).map(|p| (p.ty, p.value.as_str()));
        assert_eq!(get("color-foreground"), Some(("string", "#f5f5f7")));
        assert_eq!(get("font-name"), Some(("string", "DejaVu Sans Mono 12")));
        assert_eq!(get("background-mode"), Some(("int", "2")));
        assert_eq!(get("background-darkness"), Some(("double", "0.720")));
        assert_eq!(get("misc-cursor-blinks"), Some(("bool", "true")));
        assert_eq!(get("misc-cursor-shape"), Some(("int", "1")));
        assert_eq!(get("scrolling-lines"), Some(("int", "10000")));
        assert_eq!(get("misc-menubar-default"), Some(("bool", "false")));
        assert_eq!(get("run-custom-command"), Some(("bool", "true")));
        assert_eq!(
            get("custom-command"),
            Some(("string", "/usr/bin/markhor-terminal --tab-shell"))
        );
        assert_eq!(props.len(), 12);
    }

    #[test]
    fn merge_xfconf_xml_preserves_unknown_props() {
        let existing = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\n\
            <channel name=\"xfce4-terminal\" version=\"1.0\">\n  \
            <property name=\"misc-menubar-default\" type=\"bool\" value=\"true\"/>\n  \
            <property name=\"color-palette\" type=\"string\" value=\"#000;#fff\"/>\n</channel>\n";
        let props = vec![XfconfProp {
            name: "misc-menubar-default",
            ty: "bool",
            value: "false".into(),
        }];
        let merged = merge_xfconf_xml(existing, &props);
        assert!(merged.contains("color-palette"), "unknown prop kept: {merged}");
        assert!(merged.contains(
            "<property name=\"misc-menubar-default\" type=\"bool\" value=\"false\"/>"
        ));
        assert!(!merged.contains("value=\"true\""), "stale value replaced: {merged}");
        // Empty existing file still yields a valid channel doc.
        let fresh = merge_xfconf_xml("", &props);
        assert!(fresh.contains("<channel name=\"xfce4-terminal\""));
    }

    // 2026-12-29 owner defect: Markhor overwrote his existing
    // XFCE terminal setup at every login. The profile may now
    // only land on a fresh account, explicit opt-in, or over
    // our own marked files; anything else is byte-preserved.
    fn terminal_fixture(tag: &str) -> (PathBuf, PathBuf, PathBuf) {
        let root = std::env::temp_dir().join(format!(
            "markhor-terminal-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let home = root.join("home");
        let assets = root.join("assets");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&assets).unwrap();
        std::fs::write(assets.join("pro.terminalrc"),
            "[Configuration]\nColorForeground=#f5f5f7\nFont=%FONT%\n\
             BackgroundDarkness=%DARKNESS%\nMiscCursorBlinks=%BLINK%\n\
             MiscMenubarDefault=%MENUBAR%\n").unwrap();
        (root, home, assets)
    }

    fn apply_in(home: &std::path::Path, assets: &std::path::Path, opt_in: bool) -> String {
        apply_terminal_profile_in(
            home, &home.join(".config"), assets, opt_in, false,
            "pro", "DejaVu Sans Mono", 12.0, 0.72, true, 10, false)
    }

    #[test]
    fn terminal_existing_user_config_untouched() {
        let (root, home, assets) = terminal_fixture("preserve");
        let (rc, xml, css) = terminal_paths(&home, &home.join(".config"));
        std::fs::create_dir_all(rc.parent().unwrap()).unwrap();
        std::fs::create_dir_all(xml.parent().unwrap()).unwrap();
        std::fs::create_dir_all(css.parent().unwrap()).unwrap();
        std::fs::write(&rc, "[Configuration]\nColorForeground=#mine\n").unwrap();
        std::fs::write(&xml, "<channel name=\"xfce4-terminal\"><property name=\"color-foreground\" type=\"string\" value=\"#mine\"/></channel>\n").unwrap();
        std::fs::write(&css, "/* my css */\n").unwrap();
        assert_eq!(terminal_profile_decision_in(&home, &home.join(".config"), false),
                   TerminalProfileDecision::PreserveExisting);
        assert_eq!(apply_in(&home, &assets, false), "", "preserved = nothing applied");
        assert_eq!(std::fs::read_to_string(&rc).unwrap(),
                   "[Configuration]\nColorForeground=#mine\n", "terminalrc byte-identical");
        assert!(std::fs::read_to_string(&xml).unwrap().contains("#mine"),
                "xfconf channel untouched");
        assert_eq!(std::fs::read_to_string(&css).unwrap(), "/* my css */\n",
                   "gtk.css untouched, no marked block appended");
        // Only ONE of the pair existing is still the user's setup:
        // xfconf-only (xfce4-terminal >= 1.1) must not gain a
        // terminalrc, and terminalrc-only must not gain xfconf.
        std::fs::remove_file(&rc).unwrap();
        assert_eq!(apply_in(&home, &assets, false), "");
        assert!(!rc.exists(), "no terminalrc created over xfconf-only setup");
        std::fs::remove_file(&xml).unwrap();
        std::fs::write(&rc, "[Configuration]\nColorForeground=#mine\n").unwrap();
        assert_eq!(apply_in(&home, &assets, false), "");
        assert!(!xml.exists(), "no xfconf created over terminalrc-only setup");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn terminal_fresh_account_gets_profile_then_managed() {
        let (root, home, assets) = terminal_fixture("fresh");
        let (rc, xml, css) = terminal_paths(&home, &home.join(".config"));
        assert_eq!(terminal_profile_decision_in(&home, &home.join(".config"), false),
                   TerminalProfileDecision::Fresh);
        // 2026-12-30: fresh is NOT consent — no opt-in, no
        // writes into xfce/gtk config at all.
        assert_eq!(apply_in(&home, &assets, false), "");
        assert!(!rc.exists() && !xml.exists() && !css.exists(),
                "no cross-session config created without opt-in");
        assert_eq!(apply_in(&home, &assets, true), "pro");
        let rc_text = std::fs::read_to_string(&rc).unwrap();
        assert!(rc_text.contains(TERMINAL_MANAGED_MARKER), "marker written: {rc_text}");
        assert!(rc_text.contains("Font=DejaVu Sans Mono 12"));
        assert!(std::fs::read_to_string(&xml).unwrap().contains(TERMINAL_MANAGED_MARKER));
        assert!(std::fs::read_to_string(&css).unwrap().contains("markhor-terminal begin"));
        // Second login: managed files may be re-applied (new pad),
        // gtk.css keeps exactly one marked block.
        assert_eq!(terminal_profile_decision_in(&home, &home.join(".config"), false),
                   TerminalProfileDecision::Managed);
        assert_eq!(apply_terminal_profile_in(
            &home, &home.join(".config"), &assets, true, false,
            "pro", "DejaVu Sans Mono", 12.0, 0.72, true, 4, false), "pro");
        let css_text = std::fs::read_to_string(&css).unwrap();
        assert_eq!(css_text.matches("markhor-terminal begin").count(), 1);
        assert!(css_text.contains("padding: 4px"), "{css_text}");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn terminal_opt_in_applies_with_first_time_backup() {
        let (root, home, assets) = terminal_fixture("optin");
        let (rc, xml, css) = terminal_paths(&home, &home.join(".config"));
        std::fs::create_dir_all(rc.parent().unwrap()).unwrap();
        std::fs::create_dir_all(xml.parent().unwrap()).unwrap();
        std::fs::create_dir_all(css.parent().unwrap()).unwrap();
        std::fs::write(&rc, "USER-RC\n").unwrap();
        std::fs::write(&xml, "USER-XML\n").unwrap();
        std::fs::write(&css, "/* mine */\n").unwrap();
        assert_eq!(apply_in(&home, &assets, true), "pro", "opt-in applies");
        assert!(std::fs::read_to_string(&rc).unwrap().contains(TERMINAL_MANAGED_MARKER));
        let backups = |path: &std::path::Path| -> Vec<String> {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            std::fs::read_dir(path.parent().unwrap()).unwrap().flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.starts_with(&format!("{name}.")) && n.ends_with(".markhor-backup"))
                .collect()
        };
        for (path, original) in [(&rc, "USER-RC\n"), (&xml, "USER-XML\n"), (&css, "/* mine */\n")] {
            let b = backups(path);
            assert_eq!(b.len(), 1, "one timestamped backup for {path:?}: {b:?}");
            assert_eq!(std::fs::read_to_string(path.parent().unwrap().join(&b[0])).unwrap(),
                       original, "backup holds the user's original");
        }
        // User gtk.css content survives beside the marked block.
        assert!(std::fs::read_to_string(&css).unwrap().contains("/* mine */"));
        // Re-apply under opt-in: still exactly one backup each
        // (the pristine original is never buried).
        assert_eq!(apply_in(&home, &assets, true), "pro");
        assert_eq!(backups(&rc).len(), 1);
        assert_eq!(backups(&xml).len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn dbus_activate_argv_shapes() {
        let a = apps::dbus_activate_argv("org.gnome.Software", &[]);
        assert_eq!(a[4], "org.gnome.Software");
        assert_eq!(a[6], "/org/gnome/Software");
        assert!(a[8].ends_with(".Activate"));
        let o = apps::dbus_activate_argv("org.gnome.TextEditor",
            &["file:///tmp/a b.txt".to_string()]);
        assert!(o[8].ends_with(".Open"));
        assert_eq!(o[9], "['file:///tmp/a b.txt']");
    }

    #[test]
    fn command_timeout_kills_hung_child_and_captures_output() {
        let out = command_output_timeout("sh", &["-c", "printf hi; printf err >&2"]).unwrap();
        assert_eq!(out.stdout, b"hi");
        assert_eq!(out.stderr, b"err");
        let t0 = std::time::Instant::now();
        let err = run_command_timeout(
            std::process::Command::new("sh").args(["-c", "sleep 30"]),
            std::time::Duration::from_millis(200),
        ).unwrap_err();
        assert_eq!(err.kind(), std::io::ErrorKind::TimedOut);
        assert!(t0.elapsed() < std::time::Duration::from_secs(5),
                "hung child killed promptly, took {:?}", t0.elapsed());
    }

    #[test]
    fn tokenise_exec_honours_quotes() {
        assert_eq!(
            apps::tokenise_exec("foo --opt \"two words\" 'single' bar\\ baz"),
            vec!["foo", "--opt", "two words", "single", "bar baz"]
        );
        // r300fix batch2: the Debian im-launch autostart
        // shape — the whole single-quoted script is ONE
        // argument to sh -c, $vars and ; intact.
        assert_eq!(
            apps::tokenise_exec(
                "sh -c 'if [ x\"$XDG_SESSION_TYPE\" = xwayland ]; \
                 then exec env IM_CONFIG_CHECK_ENV=1 im-launch true; fi'"),
            vec!["sh", "-c",
                 "if [ x\"$XDG_SESSION_TYPE\" = xwayland ]; \
                  then exec env IM_CONFIG_CHECK_ENV=1 im-launch true; fi"]
        );
        assert_eq!(apps::tokenise_exec("  htop  "), vec!["htop"]);
        assert_eq!(apps::tokenise_exec(""), Vec::<String>::new());
    }

    #[test]
    fn expand_exec_field_codes() {
        let mut e = entry("vim", "Vim", "vim");
        e.exec = vec!["vim".into(), "%F".into()];
        e.terminal = true;
        assert_eq!(
            apps::expand_exec(&e, &["a.txt".into(), "b.txt".into()], &[]),
            vec!["vim", "a.txt", "b.txt"]
        );
        // %i expands to --icon <Icon>; %c to the name; %% literal.
        let mut g = entry("gvim", "GVim", "gvim");
        g.exec = vec!["gvim".into(), "%i".into(), "--title=%c".into(), "100%%".into()];
        g.icon = "gvim".into();
        assert_eq!(
            apps::expand_exec(&g, &[], &[]),
            vec!["gvim", "--icon", "gvim", "--title=GVim", "100%"]
        );
        // No file code + files supplied -> appended.
        let h = entry("mousepad", "Mousepad", "mousepad");
        assert_eq!(
            apps::expand_exec(&h, &["x.md".into()], &[]),
            vec!["mousepad", "x.md"]
        );
        // Deprecated codes vanish.
        let mut d = entry("old", "Old", "old");
        d.exec = vec!["old".into(), "%d".into(), "%v".into()];
        assert_eq!(apps::expand_exec(&d, &[], &[]), vec!["old"]);
    }

    #[test]
    fn parse_desktop_reads_terminal_tryexec() {
        let dir = std::env::temp_dir().join("nxcore-parse-test");
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("htop.desktop");
        std::fs::write(
            &p,
            "[Desktop Entry]\nName=Htop\nComment=System monitor\nExec=htop %u\nIcon=htop\nTerminal=true\nTryExec=htop\nCategories=System;\n",
        )
        .unwrap();
        let e = apps::parse_desktop_pub(&p).expect("entry parses");
        assert!(e.terminal);
        assert_eq!(e.try_exec.as_deref(), Some("htop"));
        assert_eq!(e.comment, "System monitor");
        assert_eq!(e.exec, vec!["htop", "%u"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 2026-12-19 Markpad audit: OnlyShowIn/NotShowIn,
    /// TryExec and user shadowing, against the real
    /// entries from the owner's QEMU screenshot.
    #[test]
    fn early_launch_failure_window() {
        assert!(apps::early_launch_failure(0.2, false));
        assert!(apps::early_launch_failure(3.9, false));
        assert!(!apps::early_launch_failure(0.2, true),
            "exit 0 early = single-instance forwarding");
        assert!(!apps::early_launch_failure(4.0, false));
        assert!(!apps::early_launch_failure(30.0, false),
            "a later crash is not a launch failure");
    }

    #[test]
    fn scan_filters_foreign_and_unlaunchable_entries() {
        let base = std::env::temp_dir().join(format!("markhor-scan-test-{}", std::process::id()));
        let (user, sys) = (base.join("user"), base.join("sys"));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&user).unwrap();
        std::fs::create_dir_all(&sys).unwrap();
        let put = |dir: &std::path::Path, f: &str, body: &str| {
            std::fs::write(dir.join(f), body).unwrap();
        };
        let app = |name: &str, extra: &str| format!(
            "[Desktop Entry]\nType=Application\nName={}\nExec=/bin/true\nIcon=x\n{}\n", name, extra);
        // systemsettings.desktop (KDE) and an XFCE settings dialog.
        put(&sys, "org.kde.systemsettings.desktop", &app("System Settings", "OnlyShowIn=KDE;"));
        put(&sys, "xfce4-settings.desktop", &app("Xfce Settings", "OnlyShowIn=XFCE;"));
        // kdesystemsettings.desktop is NotShowIn=KDE; — shown
        // everywhere else BY DESIGN. The filter must not
        // pretend otherwise (that is an OS image choice).
        put(&sys, "kdesystemsettings.desktop", &app("KDE System Settings", "NotShowIn=KDE;"));
        put(&sys, "markhor-only.desktop", &app("Markhor Only", "OnlyShowIn=Markhor;"));
        put(&sys, "not-markhor.desktop", &app("Not Markhor", "NotShowIn=Markhor;"));
        put(&sys, "gone.desktop", &app("Gone", "TryExec=markhor-no-such-binary-xyz"));
        put(&sys, "here.desktop", &app("Here", "TryExec=/bin/true"));
        // ImageMagick's display-im6.q16: a plain visible
        // Application, no NoDisplay. Shown, honestly.
        put(&sys, "display.desktop", &app("ImageMagick (color depth=q16)", "Categories=Graphics;"));
        // Spacing the old whole-line parser missed.
        put(&sys, "spaced-hidden.desktop", &app("Spaced Hidden", "NoDisplay = true"));
        put(&sys, "spaced-tui.desktop", &app("Spaced TUI", "Terminal = true"));
        // User Hidden copy shadows the system entry.
        put(&sys, "shadowed.desktop", &app("Shadowed", ""));
        put(&user, "shadowed.desktop", &app("Shadowed", "Hidden=true"));
        // A missing Exec with no TryExec still shows (GNOME/KDE
        // behaviour; launch_entry fails loudly).
        put(&sys, "broken.desktop",
            "[Desktop Entry]\nType=Application\nName=Broken\nExec=/nonexistent/binary-xyz\n");
        let got = apps::scan_in(&[user, sys], &["Markhor".to_string()]);
        let names: Vec<&str> = got.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, vec![
            "Broken", "Here", "ImageMagick (color depth=q16)",
            "KDE System Settings", "Markhor Only", "Spaced TUI",
        ], "scan kept {:?}", names);
        assert!(got.iter().find(|a| a.name == "Spaced TUI").unwrap().terminal);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn hidden_identities_report_nodisplay_with_shadowing() {
        // Dock background filter: NoDisplay/Hidden entries
        // report id + StartupWMClass + exec basename; a
        // visible user copy un-hides the system entry.
        let base = std::env::temp_dir().join(format!("markhor-hidden-test-{}", std::process::id()));
        let (user, sys) = (base.join("user"), base.join("sys"));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&user).unwrap();
        std::fs::create_dir_all(&sys).unwrap();
        let put = |dir: &std::path::Path, f: &str, body: &str| {
            std::fs::write(dir.join(f), body).unwrap();
        };
        put(&sys, "ibus-setup.desktop",
            "[Desktop Entry]\nType=Application\nName=IBus\nExec=/usr/bin/ibus-daemon\nStartupWMClass=Ibus\nNoDisplay=true\n");
        put(&sys, "visible.desktop",
            "[Desktop Entry]\nType=Application\nName=Visible\nExec=visible\n");
        put(&sys, "unhidden.desktop",
            "[Desktop Entry]\nType=Application\nName=Unhidden\nExec=unhidden\nNoDisplay=true\n");
        put(&user, "unhidden.desktop",
            "[Desktop Entry]\nType=Application\nName=Unhidden\nExec=unhidden\n");
        let got = apps::hidden_identities_in(&[user, sys]);
        assert!(got.iter().any(|i| i == "ibus-setup"), "{got:?}");
        assert!(got.iter().any(|i| i == "Ibus"), "{got:?}");
        assert!(got.iter().any(|i| i == "ibus-daemon"), "{got:?}");
        assert!(!got.iter().any(|i| i == "visible"), "{got:?}");
        assert!(!got.iter().any(|i| i == "unhidden"), "{got:?}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn scan_dirs_honour_xdg_and_count_noun_pluralises() {
        let home = std::path::Path::new("/home/alex");
        // Defaults: user first, /usr/local before /usr.
        assert_eq!(apps::scan_dirs_from(home, None, None), vec![
            std::path::PathBuf::from("/home/alex/.local/share/applications"),
            std::path::PathBuf::from("/usr/local/share/applications"),
            std::path::PathBuf::from("/usr/share/applications"),
        ]);
        // Custom prefix + Flatpak-style export dir appear;
        // relative and duplicate entries drop.
        assert_eq!(apps::scan_dirs_from(
            home, Some("/data/home"),
            Some("/opt/apps/share:relative:/opt/apps/share:/var/lib/flatpak/exports/share"),
        ), vec![
            std::path::PathBuf::from("/data/home/applications"),
            std::path::PathBuf::from("/opt/apps/share/applications"),
            std::path::PathBuf::from("/var/lib/flatpak/exports/share/applications"),
        ]);
        // Relative XDG_DATA_HOME is invalid: no cwd-relative
        // scan dir may result.
        assert!(apps::scan_dirs_from(home, Some("rel"), None)
            .iter().all(|d| d.is_absolute()));
        assert_eq!(crate::count_noun(0, "song", "songs"), "0 songs");
        // R283 display_path
        let home = std::path::Path::new("/home/alex");
        assert_eq!(crate::display_path_in(std::path::Path::new("/home/alex/Documents/a.txt"), home), "~/Documents/a.txt");
        assert_eq!(crate::display_path_in(home, home), "~");
        assert_eq!(crate::display_path_in(std::path::Path::new("/home/alex2/x"), home), "/home/alex2/x");
        assert_eq!(crate::display_path_in(std::path::Path::new("/etc/hosts"), home), "/etc/hosts");
        assert_eq!(crate::count_noun(5000, "item", "items"), "5,000 items");
        assert_eq!(crate::fmt_grouped(1_234_567), "1,234,567");
        assert_eq!(crate::fmt_grouped(999), "999");
        assert_eq!(crate::fmt_dimensions(2480, 3508), "2,480 \u{00d7} 3,508");
        assert_eq!(crate::count_noun(1, "song", "songs"), "1 song");
        assert_eq!(crate::count_noun(2, "item", "items"), "2 items");
    }

    #[test]
    fn ensure_user_dirs_creates_defaults_and_honours_user_dirs() {
        let base = std::env::temp_dir().join(format!("markhor-userdirs-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let made = crate::ensure_user_dirs(&base, None);
        assert_eq!(made.len(), 6);
        for d in ["Desktop", "Documents", "Downloads", "Pictures", "Music", "Videos"] {
            assert!(base.join(d).is_dir(), "{d}");
        }
        // Second call creates nothing (deleted folders are
        // the session's first-run-only concern, and existing
        // ones are never recreated/touched).
        assert!(crate::ensure_user_dirs(&base, None).is_empty());
        // user-dirs.dirs wins, including a localised name.
        let base2 = base.join("home2");
        std::fs::create_dir_all(&base2).unwrap();
        let text = "XDG_DOCUMENTS_DIR=\"$HOME/Documentos\"\nXDG_DOWNLOAD_DIR=\"$HOME\"\n";
        crate::ensure_user_dirs(&base2, Some(text));
        assert!(base2.join("Documentos").is_dir());
        assert!(!base2.join("Documents").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn shown_in_follows_the_spec_order() {
        let mut e = apps::AppEntry::simple("x", "X", vec!["true".into()], "", "");
        assert!(e.shown_in(&["Markhor".into()]));
        e.only_show_in = vec!["KDE".into()];
        assert!(!e.shown_in(&["Markhor".into()]));
        assert!(e.shown_in(&["KDE".into()]));
        // First matching name in the colon list decides.
        e.not_show_in = vec!["Markhor".into()];
        assert!(!e.shown_in(&["Markhor".into(), "KDE".into()]));
        assert!(e.shown_in(&["KDE".into(), "Markhor".into()]));
        e.only_show_in.clear();
        assert!(e.shown_in(&["KDE".into()]));
    }

    #[test]
    fn terminal_wrap_keeps_the_whole_argv() {
        // xfce4-terminal -e eats one string and rejects the
        // rest as its own options (proved live 2026-12-19);
        // whatever emulator this machine has, the argv must
        // survive intact at the end of the wrapped command.
        if let Some(w) = apps::terminal_wrap(&["htop".into(), "--delay=5".into()]) {
            assert_eq!(&w[w.len() - 2..], ["htop", "--delay=5"]);
            if w[0] == "xfce4-terminal" {
                assert_eq!(w[1], "-x");
            }
        }
        assert!(apps::terminal_wrap(&[]).is_none());
    }

    #[test]
    fn custom_keybindings_parse_and_conflicts_safe() {
        let text = "terminal = \"none\"\n[[binding]]\nkeys = \"Super+e\"\naction = \"command:markhor-files\"\n[[binding]]\nkeys = \"ctrl+alt+m\"\naction = \"mission-control\"\n[[binding]]\nkeys = \"bogus+\"\naction = \"command:x\"\n[[binding]]\nkeys = \"super+x\"\n";
        let got = keybinds::parse_custom(text);
        assert_eq!(got, vec![
            ("command:markhor-files".to_string(), "Super+e".to_string()),
            ("mission-control".to_string(), "ctrl+alt+m".to_string()),
        ]);
        // Settings editor format [[custom]] must parse too
        // (integration 2026-12-30: formats differed).
        let text2 = "[[custom]]\nkeys = \"ctrl+alt+b\"\naction = \"command\"\ncommand = \"firefox --new-window\"\nlabel = \"Browser\"\n[[custom]]\nkeys = \"super+f\"\naction = \"files\"\nlabel = \"Files\"\n";
        assert_eq!(keybinds::parse_custom(text2), vec![
            ("command:firefox --new-window".to_string(), "ctrl+alt+b".to_string()),
            ("files".to_string(), "super+f".to_string()),
        ]);
        // Round-1: quoted commands, trailing comments and
        // literal strings survive parsing intact; duplicate
        // commands / second chords are both kept, in order.
        let text3 = "[[custom]]\nkeys = \"ctrl+alt+b\" # browser\naction = \"command\"\ncommand = \"echo \\\"hi there\\\"\"\n[[custom]]\nkeys = 'ctrl+alt+n'\naction = \"command\"\ncommand = \"echo \\\"hi there\\\"\"\n[[custom]]\nkeys = \"ctrl+alt+e\"\naction = \"files\"\ncommand = \"\"\n";
        assert_eq!(keybinds::parse_custom(text3), vec![
            ("command:echo \"hi there\"".to_string(), "ctrl+alt+b".to_string()),
            ("command:echo \"hi there\"".to_string(), "ctrl+alt+n".to_string()),
            ("files".to_string(), "ctrl+alt+e".to_string()),
        ]);
        assert_eq!(keybinds::toml_string("\"a\\\\b\" # c").as_deref(), Some("a\\b"));
        assert_eq!(keybinds::toml_string("not-a-string"), None);
    }

    #[test]
    fn prettify_class_names() {
        assert_eq!(apps::prettify_class("xfce4-terminal"), "Xfce4 Terminal");
        assert_eq!(apps::prettify_class("markhor-settings"), "Markhor Settings");
        assert_eq!(apps::prettify_class("firefox"), "Firefox");
        assert_eq!(apps::prettify_class(""), "App");
    }
}

/// Global keyboard shortcuts (v0.0.12 item N8). Bindings live in
/// `~/.config/markhor/keybindings.toml` as `action = "ctrl+alt+t"`
/// lines, are edited from Settings -> Keyboard -> Shortcuts, and
/// are grabbed globally by markhor-wm, which re-reads the file when it
/// changes. The macOS mapping is documented in
/// docs/FEATURE-MATRIX.md: Cmd maps to Ctrl for app-style
/// shortcuts (Moonlight Cmd+Space -> Ctrl+Space) and to Super
/// where the gesture is a system one (Markpad); the rest follow
/// macOS where X11 allows (Mission Deck Ctrl+Up, Places
/// Ctrl+1..4, screenshots Cmd+Shift+3/4 -> Ctrl+Shift+3/4).
pub mod keybinds {
    /// (action id, Settings label, default binding).
    pub const ACTIONS: &[(&str, &str, &str)] = &[
        ("launchpad", "Markpad", "super+space"),
        ("spotlight", "Moonlight", "ctrl+space"),
        ("mission-control", "Mission Deck", "ctrl+up"),
        ("app-expose", "App Exposé", "ctrl+down"),
        ("show-desktop", "Show Desktop", "super+d"),
        ("stage-manager", "Stage Manager", "ctrl+alt+s"),
        ("control-center", "Control Hub", "super+c"),
        ("space-prev", "Previous Place", "ctrl+left"),
        ("space-next", "Next Place", "ctrl+right"),
        ("lock", "Lock Screen", "ctrl+alt+l"),
        ("screenshot-full", "Screenshot (full screen)", "ctrl+shift+3"),
        ("screenshot-region", "Screenshot (region)", "ctrl+shift+4"),
        ("terminal", "Open Terminal", "ctrl+alt+t"),
        ("files", "Open Files", "super+e"),
        ("tile-left", "Tile Window Left", "ctrl+alt+left"),
        ("tile-right", "Tile Window Right", "ctrl+alt+right"),
        // R5 keyboard-only round: minimise had NO shortcut
        // (macOS Cmd+M), tiling was left/right only, and
        // neither the Dock nor the menu bar could be reached
        // without the pointer (macOS Ctrl+F3 / Ctrl+F2).
        ("tile-top", "Tile Window Top", "ctrl+alt+up"),
        ("tile-bottom", "Tile Window Bottom", "ctrl+alt+down"),
        ("minimise", "Minimise Window", "super+m"),
        ("focus-dock", "Move Focus to Dock", "ctrl+f3"),
        ("focus-menubar", "Move Focus to Menu Bar", "ctrl+f2"),
        ("maximise", "Zoom Window", "ctrl+alt+return"),
        ("space-1", "Switch to Place 1", "ctrl+1"),
        ("space-2", "Switch to Place 2", "ctrl+2"),
        ("space-3", "Switch to Place 3", "ctrl+3"),
        ("space-4", "Switch to Place 4", "ctrl+4"),
        ("close-window", "Close Window", "alt+f4"),
        ("switch-window", "Switch Window", "alt+tab"),
        ("switch-window-back", "Switch Window (reverse)", "alt+shift+tab"),
    ];

    pub const MOD_SHIFT: u16 = 1;
    pub const MOD_CTRL: u16 = 4;
    pub const MOD_ALT: u16 = 8;
    pub const MOD_SUPER: u16 = 64;
    /// Masks that count when matching (NumLock/CapsLock ignored:
    /// grabs are registered with those variants folded in).
    pub const MOD_RELEVANT: u16 = MOD_SHIFT | MOD_CTRL | MOD_ALT | MOD_SUPER;

    fn named_keysym(name: &str) -> Option<u32> {
        Some(match name {
            "space" => 0x20,
            "return" | "enter" => 0xff0d,
            "escape" | "esc" => 0xff1b,
            "tab" => 0xff09,
            "left" => 0xff51,
            "up" => 0xff52,
            "right" => 0xff53,
            "down" => 0xff54,
            "minus" => 0x2d,
            "equal" => 0x3d,
            "comma" => 0x2c,
            "period" => 0x2e,
            "slash" => 0x2f,
            "backslash" => 0x5c,
            "semicolon" => 0x3b,
            "apostrophe" => 0x27,
            "bracketleft" => 0x5b,
            "bracketright" => 0x5d,
            "grave" => 0x60,
            // R31: navigation/editing keys Settings capture
            // could not name (format returned None, so the
            // chord was refused as unusable).
            "home" => 0xff50,
            "end" => 0xff57,
            "prior" | "pageup" | "page_up" => 0xff55,
            "next" | "pagedown" | "page_down" => 0xff56,
            "delete" | "del" => 0xffff,
            "insert" | "ins" => 0xff63,
            "print" | "printscreen" => 0xff61,
            "pause" => 0xff13,
            "menu" => 0xff67,
            "backspace" => 0xff08,
            _ => {
                if let Some(rest) = name.strip_prefix('f') {
                    if let Ok(n) = rest.parse::<u32>() {
                        if (1..=24).contains(&n) {
                            return Some(0xffbd + n);
                        }
                    }
                }
                if name.len() == 1 {
                    let c = name.chars().next().unwrap();
                    if c.is_ascii_alphanumeric() {
                        return Some(c as u32);
                    }
                }
                return None;
            }
        })
    }

    fn keysym_name(ks: u32) -> Option<String> {
        Some(match ks {
            0x20 => "space".into(),
            0xff0d => "return".into(),
            0xff1b => "escape".into(),
            0xff09 => "tab".into(),
            0xff51 => "left".into(),
            0xff52 => "up".into(),
            0xff53 => "right".into(),
            0xff54 => "down".into(),
            0x2d => "minus".into(),
            0x3d => "equal".into(),
            0x2c => "comma".into(),
            0x2e => "period".into(),
            0x2f => "slash".into(),
            0x5c => "backslash".into(),
            0x3b => "semicolon".into(),
            0x27 => "apostrophe".into(),
            0x5b => "bracketleft".into(),
            0x5d => "bracketright".into(),
            0x60 => "grave".into(),
            0xff50 => "home".into(),
            0xff57 => "end".into(),
            0xff55 => "prior".into(),
            0xff56 => "next".into(),
            0xffff => "delete".into(),
            0xff63 => "insert".into(),
            0xff61 => "print".into(),
            0xff13 => "pause".into(),
            0xff67 => "menu".into(),
            0xff08 => "backspace".into(),
            // F1..F12 are 0xffbe..=0xffc9, F13..F24
            // 0xffca..=0xffd5 (keysymdef.h, contiguous).
            0xffbe..=0xffd5 => format!("f{}", ks - 0xffbd),
            0x21..=0x7e => ((ks as u8) as char).to_string(),
            _ => return None,
        })
    }

    /// Parse "ctrl+alt+t" -> (modifier mask, keysym).
    pub fn parse_binding(s: &str) -> Option<(u16, u32)> {
        let mut mods: u16 = 0;
        let mut key: Option<u32> = None;
        for part in s.split('+') {
            let p = part.trim().to_ascii_lowercase();
            match p.as_str() {
                "ctrl" | "control" => mods |= MOD_CTRL,
                "alt" | "opt" | "option" => mods |= MOD_ALT,
                "shift" => mods |= MOD_SHIFT,
                "super" | "cmd" | "command" | "meta" | "win" => mods |= MOD_SUPER,
                "" => return None,
                _ => {
                    if key.is_some() {
                        return None;
                    }
                    key = Some(named_keysym(&p)?);
                }
            }
        }
        let k = key?;
        // R31: a chord with no Ctrl/Alt/Super is grabbed
        // globally by the WM, so a hand-written "t" or
        // "shift+t" stole that key from every app (Settings
        // capture already refused these; the file path did
        // not). Function keys alone stay legal, matching
        // the capture rule.
        let is_fn = (0xffbe..=0xffd5).contains(&k);
        if mods & (MOD_CTRL | MOD_ALT | MOD_SUPER) == 0 && !is_fn {
            return None;
        }
        Some((mods, k))
    }

    /// Inverse of parse_binding, for display and for writing the
    /// file from a captured key event in Settings.
    pub fn format_binding(mods: u16, keysym: u32) -> Option<String> {
        let mut parts: Vec<&str> = Vec::new();
        if mods & MOD_CTRL != 0 {
            parts.push("ctrl");
        }
        if mods & MOD_ALT != 0 {
            parts.push("alt");
        }
        if mods & MOD_SHIFT != 0 {
            parts.push("shift");
        }
        if mods & MOD_SUPER != 0 {
            parts.push("super");
        }
        // R31: was Box::leak per call (a leak in a
        // long-lived Settings/WM process, however small).
        let mut out = parts.join("+");
        if !out.is_empty() { out.push('+'); }
        out.push_str(&keysym_name(keysym)?);
        Some(out)
    }

    pub fn default_for(action: &str) -> Option<&'static str> {
        ACTIONS.iter().find(|a| a.0 == action).map(|a| a.2)
    }

    /// Parse one TOML string value (basic "..." with
    /// escapes, or literal '...'), ignoring a trailing
    /// comment. Round-1 refinement: the old
    /// trim_matches('"') mangled commands containing
    /// quotes (`echo "hi"` kept its backslashes, a
    /// trailing `# comment` became part of the chord)
    /// and stripped leading/trailing quote characters
    /// that belonged to the command itself.
    pub fn toml_string(v: &str) -> Option<String> {
        let v = v.trim();
        let mut chars = v.chars();
        match chars.next()? {
            '"' => {
                let mut out = String::new();
                let mut it = chars;
                loop {
                    match it.next()? {
                        '"' => return Some(out),
                        '\\' => match it.next()? {
                            'n' => out.push('\n'),
                            't' => out.push('\t'),
                            'r' => out.push('\r'),
                            '"' => out.push('"'),
                            '\\' => out.push('\\'),
                            other => { out.push('\\'); out.push(other); }
                        },
                        c => out.push(c),
                    }
                }
            }
            '\'' => {
                let end = v[1..].find('\'')?;
                Some(v[1..1 + end].to_string())
            }
            _ => None,
        }
    }

    /// Parse the free-form custom bindings (2026-12-30,
    /// owner item 25): any number of
    ///   [[binding]]
    ///   keys = "Super+e"
    ///   action = "command:markhor-files"   (or a named
    ///   WM action id from ACTIONS, e.g. "mission-control")
    /// Returns (action, keys) pairs in file order. Malformed
    /// entries are skipped, never fatal; a chord that another
    /// binding owns is resolved by the WM (first wins, logged
    /// + notified), so conflicts cannot crash anything.
    pub fn parse_custom(text: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut keys: Option<String> = None;
        let mut action: Option<String> = None;
        let mut command: Option<String> = None;
        // Settings writes [[custom]] keys/action/command/label
        // (action="command" + separate command=, or a builtin
        // action id); hand-written [[binding]] uses
        // action="command:<cmd>". Accept BOTH (2026-12-30
        // integration: the two agents' formats differed and
        // Settings-added shortcuts silently never fired).
        let flush = |keys: &mut Option<String>, action: &mut Option<String>,
                         command: &mut Option<String>, out: &mut Vec<(String, String)>| {
            let (k, a, c) = (keys.take(), action.take(), command.take());
            if let (Some(k), Some(a)) = (k, a) {
                let a = if a == "command" {
                    match c { Some(cmd) if !cmd.is_empty() => format!("command:{}", cmd),
                              _ => return }
                } else { a };
                if parse_binding(&k).is_some() && !a.is_empty() {
                    out.push((a, k));
                }
            }
        };
        for line in text.lines() {
            let line = line.trim();
            if line == "[[binding]]" || line == "[[custom]]" {
                flush(&mut keys, &mut action, &mut command, &mut out);
                continue;
            }
            if line.starts_with('[') {
                flush(&mut keys, &mut action, &mut command, &mut out);
                continue;
            }
            if let Some((k, v)) = line.split_once('=') {
                let Some(val) = toml_string(v) else { continue };
                match k.trim() {
                    "keys" | "key" | "binding" => keys = Some(val),
                    "action" => action = Some(val),
                    "command" => {
                        // [[binding]] command = "x" is the whole
                        // action; [[custom]] command = "x" pairs
                        // with action = "command" (flush joins).
                        if action.as_deref() == Some("command") || action.is_none() && command.is_none() {
                            command = Some(val);
                            if action.is_none() { action = Some("command".into()); }
                        }
                    }
                    _ => {}
                }
            }
        }
        flush(&mut keys, &mut action, &mut command, &mut out);
        out
    }

    /// Effective bindings as an ordered list, duplicates
    /// preserved (round-1 refinement, proved live in
    /// Xvfb): a custom second chord for a system action
    /// must ADD to its default chord, not replace it,
    /// and two chords for the same command must both
    /// fire. The old BTreeMap load() collapsed both
    /// cases to the last entry, so Settings' "add a
    /// second chord" silently killed the first.
    /// Order: builtin defaults (file overrides applied,
    /// `action = "none"`/"" unbinds), then custom
    /// entries in file order. The WM resolves chord
    /// conflicts first-wins in this order, logged.
    pub fn load_all() -> Vec<(String, String)> {
        let mut builtin: std::collections::BTreeMap<String, String> = ACTIONS
            .iter()
            .map(|a| (a.0.to_string(), a.2.to_string()))
            .collect();
        let mut custom: Vec<(String, String)> = Vec::new();
        if let Ok(text) = std::fs::read_to_string(crate::config_file("keybindings.toml")) {
            let mut in_custom = false;
            for line in text.lines() {
                let line = line.trim();
                if line.starts_with('[') {
                    in_custom = line == "[[binding]]" || line == "[[custom]]";
                    continue;
                }
                if in_custom || line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    let key = k.trim().to_string();
                    let Some(val) = toml_string(v) else { continue };
                    if builtin.contains_key(&key) {
                        if val.is_empty() || val.eq_ignore_ascii_case("none") {
                            builtin.remove(&key);
                        } else if parse_binding(&val).is_some() {
                            builtin.insert(key, val);
                        }
                    }
                }
            }
            custom = parse_custom(&text);
        }
        // Builtins in ACTIONS order (deterministic
        // conflict resolution), customs in file order.
        let mut out: Vec<(String, String)> = ACTIONS
            .iter()
            .filter_map(|a| builtin.get(a.0).map(|k| (a.0.to_string(), k.clone())))
            .collect();
        out.extend(custom);
        out
    }

    /// Effective bindings as a map (last chord per
    /// action). Prefer load_all() wherever duplicates
    /// matter (the WM grab table, conflict checks).
    pub fn load() -> std::collections::BTreeMap<String, String> {
        load_all().into_iter().collect()
    }

    /// Action already owning this chord, if any (S15-021).
    pub fn conflict_for(all: &std::collections::BTreeMap<String, String>, action: &str, binding: &str) -> Option<String> {
        let want = parse_binding(binding)?;
        all.iter().find(|(a, b)| a.as_str() != action && parse_binding(b) == Some(want)).map(|(a, _)| a.clone())
    }

    /// Persist one binding (Settings capture path).
    pub fn set(action: &str, binding: &str) -> Result<(), String> {
        if parse_binding(binding).is_none() {
            return Err(format!("invalid binding: {}", binding));
        }
        let mut all = load();
        // S15-021: refuse a chord another action owns, by name.
        if let Some(other) = conflict_for(&all, action, binding) {
            return Err(format!("{} is already used by {} -- rebind that shortcut first", binding,
                ACTIONS.iter().find(|a| a.0 == other).map(|a| a.1).unwrap_or(&other)));
        }
        all.insert(action.to_string(), binding.to_string());
        write_all(&all)
    }

    pub fn reset_all() -> Result<(), String> {
        let all: std::collections::BTreeMap<String, String> = ACTIONS
            .iter()
            .map(|a| (a.0.to_string(), a.2.to_string()))
            .collect();
        write_all(&all)
    }

    fn write_all(all: &std::collections::BTreeMap<String, String>) -> Result<(), String> {
        let mut text = String::from("# Markhor global shortcuts — edited by Settings -> Keyboard -> Shortcuts.\n");
        // Every builtin is written explicitly: a missing
        // line means "default" on the next load, so an
        // unbound action written as absent resurrected
        // its default chord after any later edit
        // (round-1 refinement). Empty = unbound.
        for (action, _, _) in ACTIONS {
            let v = all.get(*action).map(|s| s.as_str()).unwrap_or("");
            text.push_str(&format!("{} = \"{}\"\n", action, v));
        }
        // Preserve the user's custom [[binding]] entries: a
        // Settings capture must never erase hand-written
        // command bindings (owner item 25).
        if let Ok(old) = std::fs::read_to_string(crate::config_file("keybindings.toml")) {
            let mut keep = false;
            for line in old.lines() {
                if line.trim() == "[[binding]]" || line.trim() == "[[custom]]" {
                    keep = true;
                } else if line.trim().starts_with('[') {
                    keep = false;
                }
                if keep {
                    text.push_str(line);
                    text.push('\n');
                }
            }
        }
        // Atomic (round-6): a torn keybindings.toml reads
        // as defaults + no customs; the rename also
        // recreates a config dir deleted mid-session.
        crate::write_atomic(&crate::config_file("keybindings.toml"), &text)
            .map_err(|e| format!("writing keybindings.toml: {}", e))
    }

    /// File mtime for change polling (markhor-wm live reload).
    pub fn mtime() -> Option<std::time::SystemTime> {
        std::fs::metadata(crate::config_file("keybindings.toml"))
            .and_then(|m| m.modified())
            .ok()
    }
}


/// Trackpad gesture settings that X11/libinput can really
/// honour (mac-resemblance batch 9). The Xorg libinput
/// driver exposes click method, scroll method/button,
/// middle emulation, disable-while-typing, tap-and-drag,
/// drag lock and left-handed mode as xinput properties.
/// It does NOT deliver macOS-style 3/4-finger swipe or
/// pinch gestures to an X11 window manager, so Markhor
/// does not pretend those exist: the keyboard equivalents
/// above (Mission Deck/App Exposé/Places/Show Desktop/
/// Stage Manager/Control Hub) cover those actions.
pub mod trackpad {
    /// (mouse.toml key, Settings label, xinput property,
    /// accepted values). Values are the exact strings
    /// written to mouse.toml and passed to xinput.
    pub const CHOICES: &[(&str, &str, &str, &[&str])] = &[
        ("click_method", "Click method",
         "libinput Click Method Enabled",
         &["button-areas", "clickfinger"]),
        ("scroll_method", "Scroll method",
         "libinput Scroll Method Enabled",
         &["two-finger", "edge", "button"]),
    ];

    pub const TOGGLES: &[(&str, &str, &str)] = &[
        ("middle_emulation", "Middle-button emulation",
         "libinput Middle Emulation Enabled"),
        ("disable_while_typing", "Disable while typing",
         "libinput Disable While Typing Enabled"),
        ("tap_drag", "Tap and drag",
         "libinput Tapping Drag Enabled"),
        ("drag_lock", "Drag lock",
         "libinput Tapping Drag Lock Enabled"),
        ("left_handed", "Left-handed",
         "libinput Left Handed Enabled"),
    ];

    pub fn choice_valid(key: &str, value: &str) -> bool {
        CHOICES.iter().any(|(k, _, _, values)|
            *k == key && values.contains(&value))
    }

    /// xinput value vector for a choice. Click method is
    /// (button-areas, clickfinger); scroll method is
    /// (two-finger, edge, button). None for invalid input,
    /// so a hand-edited mouse.toml can never inject an
    /// arbitrary xinput argument.
    pub fn choice_values(key: &str, value: &str) -> Option<Vec<&'static str>> {
        match (key, value) {
            ("click_method", "button-areas") => Some(vec!["1", "0"]),
            ("click_method", "clickfinger") => Some(vec!["0", "1"]),
            ("scroll_method", "two-finger") => Some(vec!["1", "0", "0"]),
            ("scroll_method", "edge") => Some(vec!["0", "1", "0"]),
            ("scroll_method", "button") => Some(vec!["0", "0", "1"]),
            _ => None,
        }
    }

    /// Parse an enabled-vector property value back to the
    /// stored choice. All-zero means the driver reports no
    /// method enabled; that is None, not a guessed default.
    pub fn parse_choice(key: &str, value: &str) -> Option<&'static str> {
        let bits: Vec<bool> = value.split(',')
            .map(|v| v.trim() == "1").collect();
        match (key, bits.as_slice()) {
            ("click_method", [true, false]) => Some("button-areas"),
            ("click_method", [false, true]) => Some("clickfinger"),
            ("scroll_method", [true, false, false]) => Some("two-finger"),
            ("scroll_method", [false, true, false]) => Some("edge"),
            ("scroll_method", [false, false, true]) => Some("button"),
            _ => None,
        }
    }

    pub fn toggle_property(key: &str) -> Option<&'static str> {
        TOGGLES.iter().find(|(k, _, _)| *k == key).map(|(_, _, p)| *p)
    }
}

// ---- v0.0.232 Settings depth wave 2 shared helpers ----
// Pure decision/argv builders shared by markhor-settings (live
// apply), markhor-session (login re-apply / low-power watcher)
// and markhor-notify (Focus schedule), so the three can never
// drift on token names or property spellings.

/// Focus schedule active at `minutes` past local midnight?
/// Start inclusive, end exclusive; start > end wraps past
/// midnight (22:00-07:00); start == end = never (a zero
/// window, not all day). Pure.
pub fn focus_schedule_active(enabled: bool, start_min: i64,
                             end_min: i64, minutes: i64) -> bool {
    if !enabled { return false; }
    let (s, e, m) = (start_min.rem_euclid(1440),
                     end_min.rem_euclid(1440),
                     minutes.rem_euclid(1440));
    if s == e { false }
    else if s < e { m >= s && m < e }
    else { m >= s || m < e }
}

/// Focus modes (mac-resemblance batch 4): notify.toml
/// `focus_mode` is one of these ids or "" (off). Each mode
/// silences banners except critical urgency and apps in its
/// allow list (`focus_allow_<id>` array in notify.toml).
/// "dnd" is the classic Do Not Disturb (allow list normally
/// empty); work/personal/sleep are named modes with their
/// own allow lists. The legacy `dnd` bool stays in sync for
/// older readers (true exactly when mode == "dnd").
pub const FOCUS_MODES: &[(&str, &str, &str)] = &[
    ("dnd", "Do Not Disturb", "Silence all notifications"),
    ("work", "Work", "Only allowed apps break through"),
    ("personal", "Personal", "Only allowed apps break through"),
    ("sleep", "Sleep", "Only allowed apps break through"),
];

/// R8 first-run defaults: a fresh profile used to default
/// saver AND idle-lock to Never (0), so a new install
/// never locked. Absent key = these defaults; an explicit
/// 0 in lock.toml still means Never (user's choice wins).
pub const DEFAULT_SAVER_IDLE_MINUTES: f64 = 5.0;
pub const DEFAULT_LOCK_IDLE_MINUTES: f64 = 15.0;

pub fn lock_idle_minutes(v: &serde_json::Value) -> f64 {
    v.get("lock_idle_minutes").and_then(|x| x.as_f64())
        .filter(|n| n.is_finite()).unwrap_or(DEFAULT_LOCK_IDLE_MINUTES)
}
pub fn saver_idle_minutes(v: &serde_json::Value) -> f64 {
    v.get("saver_idle_minutes").and_then(|x| x.as_f64())
        .filter(|n| n.is_finite()).unwrap_or(DEFAULT_SAVER_IDLE_MINUTES)
}

pub fn focus_mode_label(id: &str) -> Option<&'static str> {
    FOCUS_MODES.iter().find(|(m, _, _)| *m == id).map(|(_, l, _)| *l)
}

/// Should a banner be held under this Focus mode? Critical
/// urgency always breaks through; allowed apps (case-
/// insensitive) break through; no/unknown mode holds nothing.
/// Weather forecast cache slug, shared by markhor-weather
/// (writer) and markhor-widgets (reader). R18 added lat/lon
/// to the writer only, so the Weather widget silently read
/// a cache file that no longer existed and showed its empty
/// state forever (R25).
pub fn weather_cache_slug(name: &str, lat: f64, lon: f64) -> String {
    let slug: String = name.chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    format!("{}-{:.3}-{:.3}", slug, lat, lon)
}

pub fn focus_holds(mode: &str, app: &str, urgency: u8, allow: &[String]) -> bool {
    if urgency >= 2 || focus_mode_label(mode).is_none() {
        return false;
    }
    !allow.iter().any(|a| a.eq_ignore_ascii_case(app))
}

/// UI sounds (mac-resemblance batch 6). Original synthesized
/// WAVs in assets/sounds, installed to
/// /usr/share/markhor/sounds. Both toggles default OFF
/// (sound.toml `ui_sounds`, `startup_chime`): silence is the
/// default and the setting is respected exactly — no sound
/// plays unless the user opted in. Playback via the first
/// available of paplay/pw-play/aplay; absence is a logged
/// no-op, never an error path.
pub const UI_SOUNDS: &[&str] = &["click", "pop", "trash", "screenshot", "error", "startup"];

pub fn sound_enabled(key: &str) -> bool {
    read_toml_json(&config_file("sound.toml"))
        .get(key)
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
}

pub fn ui_sound_path(name: &str) -> Option<std::path::PathBuf> {
    if !UI_SOUNDS.contains(&name) {
        return None;
    }
    let mut dirs = Vec::new();
    if let Ok(d) = std::env::var("MARKHOR_SOUNDS_DIR") {
        dirs.push(std::path::PathBuf::from(d));
    }
    dirs.push(std::path::PathBuf::from("/usr/share/markhor/sounds"));
    dirs.push(data_dir().join("sounds"));
    dirs.into_iter()
        .map(|d| d.join(format!("{}.wav", name)))
        .find(|p| p.is_file())
}

/// Play a UI sound if enabled. `startup` is gated by the
/// startup_chime toggle, everything else by ui_sounds.
/// Returns true when a player was spawned.
pub fn play_ui_sound(name: &str) -> bool {
    let key = if name == "startup" { "startup_chime" } else { "ui_sounds" };
    if !sound_enabled(key) {
        return false;
    }
    let Some(path) = ui_sound_path(name) else {
        log("markhor-core", &format!("UI_SOUND missing={}", name));
        return false;
    };
    for player in ["paplay", "pw-play", "aplay"] {
        if which(player) {
            let ok = std::process::Command::new(player)
                .arg(&path)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .is_ok();
            log("markhor-core", &format!("UI_SOUND played={} via={}", name, player));
            return ok;
        }
    }
    log("markhor-core", &format!("UI_SOUND no-player={}", name));
    false
}

/// Local wall-clock parts, in-process via libc `localtime_r`
/// (honours TZ and DST exactly like the `date` subprocess this
/// replaces — perf round 2026-12-23: the panel forked `date`
/// every 30 ms loop pass, 33 forks/s forever, and Clock /
/// Calendar / widgets forked it per paint; on the owner's
/// 2-core box that churn alone was a visible slice of idle).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalParts {
    pub y: i32,
    pub m: u32,
    pub d: u32,
    pub h: u32,
    pub mi: u32,
    pub s: u32,
    /// 0 = Monday .. 6 = Sunday.
    pub wday: usize,
}

pub fn local_time_parts() -> Option<LocalParts> {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    local_time_parts_at(secs)
}

pub fn local_time_parts_at(secs: i64) -> Option<LocalParts> {
    #[repr(C)]
    struct Tm {
        tm_sec: i32, tm_min: i32, tm_hour: i32, tm_mday: i32, tm_mon: i32,
        tm_year: i32, tm_wday: i32, tm_yday: i32, tm_isdst: i32,
        tm_gmtoff: i64, tm_zone: *const std::ffi::c_char,
    }
    extern "C" { fn localtime_r(timep: *const i64, result: *mut Tm) -> *mut Tm; }
    let mut tm = Tm {
        tm_sec: 0, tm_min: 0, tm_hour: 0, tm_mday: 0, tm_mon: 0,
        tm_year: 0, tm_wday: 0, tm_yday: 0, tm_isdst: 0,
        tm_gmtoff: 0, tm_zone: std::ptr::null(),
    };
    if unsafe { localtime_r(&secs, &mut tm).is_null() } {
        return None;
    }
    Some(LocalParts {
        y: tm.tm_year + 1900,
        m: (tm.tm_mon + 1).clamp(1, 12) as u32,
        d: tm.tm_mday.clamp(1, 31) as u32,
        h: tm.tm_hour.clamp(0, 23) as u32,
        mi: tm.tm_min.clamp(0, 59) as u32,
        s: tm.tm_sec.clamp(0, 60) as u32,
        // tm_wday: 0 = Sunday; convert to Monday-first.
        wday: ((tm.tm_wday + 6) % 7) as usize,
    })
}

/// Local minutes past midnight (notification / page paint paths).
pub fn local_minutes() -> Option<i64> {
    let p = local_time_parts()?;
    Some(p.h as i64 * 60 + p.mi as i64)
}

/// Is `cmd` an executable on PATH? A PATH lookup, never an
/// execution probe — perf round 2026-12-23 measured
/// `ffplay -version` at ~300 ms wall, paid before first paint
/// by Music, Podcasts and Player (which probed twice) just to
/// learn the backend exists. A present-but-broken binary now
/// fails at play time, where the error is reported, instead
/// of taxing every launch.
pub fn which(cmd: &str) -> bool {
    use std::os::unix::fs::PermissionsExt;
    if cmd.contains('/') {
        return std::fs::metadata(cmd)
            .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false);
    }
    let Some(path) = std::env::var_os("PATH") else { return false };
    std::env::split_paths(&path).any(|dir| {
        let p = dir.join(cmd);
        std::fs::metadata(&p)
            .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    })
}

/// Caps Lock keycode from `xmodmap -pke` output
/// ("keycode  66 = Caps_Lock NoSymbol Caps_Lock"). Pure.
pub fn caps_keycode(pke: &str) -> Option<u32> {
    for line in pke.lines() {
        let mut it = line.split_whitespace();
        if it.next() == Some("keycode") {
            if let Some(code) = it.next().and_then(|c| c.parse::<u32>().ok()) {
                if line.split('=').nth(1)
                    .map(|r| r.split_whitespace().any(|k| k == "Caps_Lock"))
                    .unwrap_or(false)
                {
                    return Some(code);
                }
            }
        }
    }
    None
}

/// xmodmap -e expressions for a Caps Lock remap choice.
/// Always restores Caps_Lock first so switching choices
/// (or back to "none") never stacks. Unknown = None.
/// Pure given the keycode.
pub fn caps_remap_exprs(choice: &str, keycode: u32) -> Option<Vec<String>> {
    let restore = vec![
        format!("keycode {} = Caps_Lock", keycode),
        "clear Lock".to_string(),
        "add Lock = Caps_Lock".to_string(),
    ];
    let mut out = restore;
    match choice {
        "none" => {}
        "control" => {
            out.push("clear Lock".into());
            out.push(format!("keycode {} = Control_L", keycode));
            out.push("add Control = Control_L Control_R".into());
        }
        "escape" => {
            out.push("clear Lock".into());
            out.push(format!("keycode {} = Escape", keycode));
        }
        "super" => {
            out.push("clear Lock".into());
            out.push(format!("keycode {} = Super_L", keycode));
            out.push("add Mod4 = Super_L Super_R".into());
        }
        _ => return None,
    }
    Some(out)
}

/// Friendly label for a Caps remap choice. Pure.
pub fn caps_remap_friendly(choice: &str) -> &'static str {
    match choice {
        "control" => "Control",
        "escape" => "Escape",
        "super" => "Super (Command)",
        _ => "Caps Lock",
    }
}

/// Low-power automation decision: switch to power-saver
/// once when discharging at/below threshold; re-arm when
/// charging or recovered above threshold+5. Pure:
/// (should_switch_now, new_latched).
pub fn low_power_decision(enabled: bool, percent: i64,
                          discharging: bool, threshold: i64,
                          latched: bool) -> (bool, bool) {
    if !enabled { return (false, false); }
    if !discharging || percent > threshold + 5 {
        return (false, false);
    }
    if discharging && percent <= threshold && !latched {
        return (true, true);
    }
    (false, latched)
}

#[cfg(test)]
mod v232_tests {
    use super::*;

    #[test]
    fn focus_schedule_windows() {
        assert!(focus_schedule_active(true, 22*60, 7*60, 23*60));
        assert!(focus_schedule_active(true, 22*60, 7*60, 6*60));
        assert!(!focus_schedule_active(true, 22*60, 7*60, 12*60));
        assert!(focus_schedule_active(true, 9*60, 17*60, 9*60));
        assert!(!focus_schedule_active(true, 9*60, 17*60, 17*60));
        assert!(!focus_schedule_active(true, 9*60, 9*60, 9*60));
        assert!(!focus_schedule_active(false, 0, 1439, 600));
    }

    #[test]
    fn focus_modes_hold_and_allow() {
        let allow = vec!["Calendar".to_string()];
        assert!(focus_holds("work", "Chat", 1, &allow));
        assert!(!focus_holds("work", "calendar", 1, &allow));
        assert!(!focus_holds("work", "Chat", 2, &allow)); // critical breaks through
        assert!(focus_holds("dnd", "Chat", 1, &[]));
        assert!(!focus_holds("", "Chat", 1, &[]));
        assert!(!focus_holds("bogus", "Chat", 1, &[]));
        assert_eq!(focus_mode_label("sleep"), Some("Sleep"));
        assert_eq!(focus_mode_label(""), None);
    }

    #[test]
    fn ui_sounds_default_off_and_names_checked() {
        // Unknown names never resolve to a path.
        assert!(ui_sound_path("bogus").is_none());
        assert!(ui_sound_path("../etc/passwd").is_none());
        assert!(UI_SOUNDS.contains(&"startup"));
    }

    #[test]
    fn caps_remap_exprs_restore_first() {
        let pke = "keycode  66 = Caps_Lock NoSymbol Caps_Lock\n\
                   keycode  37 = Control_L NoSymbol Control_L\n";
        assert_eq!(caps_keycode(pke), Some(66));
        assert_eq!(caps_keycode("keycode 37 = Control_L"), None);
        let e = caps_remap_exprs("control", 66).unwrap();
        assert_eq!(e[0], "keycode 66 = Caps_Lock");
        assert!(e.iter().any(|x| x == "keycode 66 = Control_L"));
        assert_eq!(caps_remap_exprs("none", 66).unwrap().len(), 3);
        assert!(caps_remap_exprs("banana", 66).is_none());
    }

    #[test]
    fn low_power_latches_and_rearms() {
        assert_eq!(low_power_decision(true, 18, true, 20, false), (true, true));
        assert_eq!(low_power_decision(true, 18, true, 20, true), (false, true));
        assert_eq!(low_power_decision(true, 18, false, 20, true), (false, false));
        assert_eq!(low_power_decision(true, 30, true, 20, true), (false, false));
        assert_eq!(low_power_decision(false, 5, true, 20, false), (false, false));
    }
}

#[cfg(test)]
mod keybind_tests {
    use super::keybinds::*;

    #[test]
    fn parse_and_format_round_trip() {
        for (_, _, dflt) in ACTIONS {
            let (mods, ks) = parse_binding(dflt).unwrap_or_else(|| panic!("default parses: {}", dflt));
            let back = format_binding(mods, ks).expect("formats back");
            assert_eq!(&back, dflt, "round trip for {}", dflt);
        }
        assert_eq!(parse_binding("ctrl+alt+t"), Some((12, 't' as u32)));
        assert_eq!(parse_binding("super+space"), Some((64, 0x20)));
        assert_eq!(parse_binding("alt+f4"), Some((8, 0xffc1)));
        assert_eq!(parse_binding("ctrl+shift+3"), Some((5, '3' as u32)));
        assert_eq!(parse_binding("ctrl+banana"), None);
        assert_eq!(parse_binding("ctrl+"), None);
        assert_eq!(parse_binding("a+b"), None);
        // R31: plain/shift-only chords would be grabbed
        // globally and steal typing; F-keys alone are fine.
        assert_eq!(parse_binding("t"), None);
        assert_eq!(parse_binding("shift+t"), None);
        assert_eq!(parse_binding("escape"), None);
        assert_eq!(parse_binding("f5"), Some((0, 0xffc2)));
        assert_eq!(parse_binding("shift+f5"), Some((1, 0xffc2)));
        // R31: navigation keys + F13..F24 round-trip.
        for b in ["ctrl+home", "ctrl+end", "ctrl+prior",
                  "ctrl+next", "ctrl+delete", "ctrl+insert",
                  "ctrl+f13", "ctrl+f24"] {
            let (m, ks) = parse_binding(b).unwrap_or_else(|| panic!("parses: {}", b));
            assert_eq!(format_binding(m, ks).as_deref(), Some(b));
        }
    }

    #[test]
    fn gesture_keyboard_equivalents_have_unique_defaults() {
        let mut seen = std::collections::BTreeMap::new();
        for (action, _, binding) in ACTIONS {
            let parsed = parse_binding(binding).unwrap();
            assert!(seen.insert(parsed, *action).is_none(),
                "duplicate default {} for {}", binding, action);
        }
        for action in ["app-expose", "show-desktop", "stage-manager",
                       "control-center", "space-prev", "space-next",
                       "tile-top", "tile-bottom", "minimise",
                       "focus-dock", "focus-menubar"] {
            assert!(default_for(action).is_some(), "missing {}", action);
        }
    }

    #[test]
    fn trackpad_libinput_choices_round_trip() {
        use super::trackpad::*;
        assert_eq!(choice_values("click_method", "clickfinger"),
                   Some(vec!["0", "1"]));
        assert_eq!(parse_choice("click_method", "0, 1"),
                   Some("clickfinger"));
        assert_eq!(choice_values("scroll_method", "edge"),
                   Some(vec!["0", "1", "0"]));
        assert_eq!(parse_choice("scroll_method", "0, 1, 0"),
                   Some("edge"));
        assert_eq!(parse_choice("scroll_method", "0, 0, 0"), None);
        assert_eq!(choice_values("scroll_method", "banana"), None);
        assert!(!choice_valid("click_method", "banana"));
        assert_eq!(toggle_property("tap_drag"),
                   Some("libinput Tapping Drag Enabled"));
        assert_eq!(toggle_property("pinch"), None);
    }

    #[test]
    fn defaults_cover_every_action() {
        let all = load_defaults_only();
        assert_eq!(all.len(), ACTIONS.len());
    }

    fn load_defaults_only() -> std::collections::BTreeMap<String, String> {
        ACTIONS.iter().map(|a| (a.0.to_string(), a.2.to_string())).collect()
    }

    #[test]
    fn mimeapps_default_roundtrip_preserves_other_keys() {
        // v0.0.155 Default Apps picker backend.
        let dir = std::env::temp_dir().join(format!("markhor-mimeapps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = crate::apps::mimeapps_path_in(&dir);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "[Added Associations]\ntext/plain=old.desktop;\n").unwrap();
        crate::apps::set_default_apps_in(&path,
            &["x-scheme-handler/http", "x-scheme-handler/https", "text/html"],
            "firefox.desktop").unwrap();
        assert_eq!(crate::apps::default_app_id_in(&path, "x-scheme-handler/http").as_deref(),
            Some("firefox.desktop"));
        assert_eq!(crate::apps::default_app_id_in(&path, "text/html").as_deref(),
            Some("firefox.desktop"));
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("[Added Associations]"), "other section preserved: {text}");
        assert!(text.contains("text/plain=old.desktop;"));
        // Re-pick replaces, does not duplicate.
        crate::apps::set_default_apps_in(&path, &["text/html"], "markhor-preview.desktop").unwrap();
        assert_eq!(crate::apps::default_app_id_in(&path, "text/html").as_deref(),
            Some("markhor-preview.desktop"));
        assert_eq!(std::fs::read_to_string(&path).unwrap()
            .matches("text/html=").count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn legacy_migration_copies_rewrites_and_never_overwrites() {
        let root = std::env::temp_dir().join(format!("markhor-migrate-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let old = root.join("nxdesk");
        let new = root.join("markhor");
        std::fs::create_dir_all(old.join("sub")).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(old.join("dock.toml"), "pinned = [\"nx-files\", \"nxdesk\"]\nicon_size = 56\n").unwrap();
        std::fs::write(old.join("theme.toml"), "mode = \"dark\"\n").unwrap();
        std::fs::write(old.join("sub/.nx-meta.json"), "{}").unwrap();
        std::fs::write(new.join("theme.toml"), "mode = \"light\"\n").unwrap();
        crate::migrate_legacy_dir(&old, &new, true);
        let dock = std::fs::read_to_string(new.join("dock.toml")).unwrap();
        assert!(dock.contains("markhor-files") && dock.contains("icon_size = 56"), "{dock}");
        assert!(!dock.contains("nx-") && !dock.contains("nxdesk"), "{dock}");
        assert!(std::fs::read_to_string(new.join("theme.toml")).unwrap().contains("light"),
            "existing new config must never be overwritten");
        assert!(new.join("sub/.markhor-meta.json").exists());
        assert!(old.join("dock.toml").exists(), "old copy left untouched");
        assert!(new.join(".migrated-from-legacy").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn r43_migration_never_follows_symlinks() {
        let root = std::env::temp_dir().join(format!("markhor-migrate-r43-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let old = root.join("nxdesk");
        let new = root.join("markhor");
        let outside = root.join("outside");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::create_dir_all(&new).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(outside.join("secret.toml"), "x = 1\n").unwrap();
        std::fs::write(old.join("real.toml"), "y = 2\n").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, old.join("linked")).unwrap();
            std::os::unix::fs::symlink(outside.join("secret.toml"), old.join("link.toml")).unwrap();
            // Dangling destination symlink must not be
            // written through.
            std::os::unix::fs::symlink(root.join("victim.toml"), new.join("real.toml")).unwrap();
        }
        crate::migrate_legacy_dir(&old, &new, true);
        assert!(!new.join("linked").exists(), "linked dir not copied");
        assert!(!new.join("link.toml").exists(), "linked file not copied");
        assert!(!root.join("victim.toml").exists(), "dangling dst symlink not written through");
        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod version_tests {
    #[test]
    fn display_version_scheme() {
        assert_eq!(crate::display_version("0.1.0"), "0.1");
        assert_eq!(crate::display_version("0.1.1"), "0.1.1");
        assert_eq!(crate::display_version("0.2.0"), "0.2");
        assert_eq!(crate::version(), "0.1.4.1");
    }
}

#[cfg(test)]
mod clock_format_tests {
    #[test]
    fn twelve_and_twenty_four_hour() {
        assert_eq!(super::fmt_clock_as(0, 5, None, true), "00:05");
        assert_eq!(super::fmt_clock_as(7, 30, None, true), "07:30");
        assert_eq!(super::fmt_clock_as(0, 5, None, false), "12:05 AM");
        assert_eq!(super::fmt_clock_as(12, 0, Some(9), false), "12:00:09 PM");
        assert_eq!(super::fmt_clock_as(18, 42, None, false), "6:42 PM");
        assert_eq!(super::fmt_clock_as(18, 42, None, true), "18:42");
    }
}

#[cfg(test)]
mod multi_term_tests {
    #[test]
    fn terms_may_split_across_fields() {
        assert!(super::multi_term_match(&["Dentist", "Clinic"], "dentist clinic"));
        assert!(super::multi_term_match(&["Dentist"], ""));
        assert!(!super::multi_term_match(&["Dentist"], "dentist friday"));
        assert!(super::multi_term_match(&["work"], "#work"));
        assert!(super::multi_term_match(&["92300123"], "+92 300"));
    }
}
