// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-polkit-agent pure logic (v0.0.230, owner round 2
//! slice 7): the polkit-agent-helper-1 line protocol,
//! identity expansion from passwd/group, sheet geometry
//! from theme tokens, and the failure-shake curve.
//!
//! Security contract (audit C §5): this agent NEVER
//! verifies a password itself and never decides success.
//! The password is relayed only to polkit's setuid
//! helper, which does PAM as root and reports to polkitd
//! with the challenge cookie. Nothing here logs, stores
//! or compares passwords; buffers are zeroed best-effort
//! after use.

use std::collections::HashMap;
use std::path::PathBuf;

/// One line of the polkit-agent-helper-1 stdout protocol.
/// The helper prints `KEYWORD <text>` lines while PAM
/// converses, then a bare `SUCCESS` or `FAILURE`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperLine {
    /// PAM asks for a secret (password): reply one line on
    /// the helper's stdin. Text is the PAM prompt.
    PromptEchoOff(String),
    /// PAM asks for a visible response (rare: OTP, user
    /// name confirmation). Reply one line on stdin.
    PromptEchoOn(String),
    /// PAM error message to show inline.
    ErrorMsg(String),
    /// PAM informational text to show inline.
    TextInfo(String),
    /// Authentication succeeded; the helper has already
    /// reported to polkitd with the cookie.
    Success,
    /// Authentication failed; the agent may retry with a
    /// fresh helper and the same cookie.
    Failure,
    /// Anything else. Never interpreted as success.
    Unknown(String),
}

/// Parse one helper stdout line (trailing CR/LF tolerated).
/// Pure; the exact spellings are polkit's documented agent
/// helper protocol, verified live on the test VPS
/// (polkit 124) in the v0.0.230 proof.
pub fn parse_helper_line(line: &str) -> HelperLine {
    let line = line.trim_end_matches(['\r', '\n']);
    let (keyword, rest) = match line.split_once(' ') {
        Some((k, r)) => (k, r),
        None => (line, ""),
    };
    match keyword {
        "PAM_PROMPT_ECHO_OFF" => HelperLine::PromptEchoOff(rest.to_string()),
        "PAM_PROMPT_ECHO_ON" => HelperLine::PromptEchoOn(rest.to_string()),
        "PAM_ERROR_MSG" => HelperLine::ErrorMsg(rest.to_string()),
        "PAM_TEXT_INFO" => HelperLine::TextInfo(rest.to_string()),
        "SUCCESS" if rest.is_empty() => HelperLine::Success,
        "FAILURE" if rest.is_empty() => HelperLine::Failure,
        _ => HelperLine::Unknown(line.to_string()),
    }
}

/// Placeholder/label for a PAM prompt: "Password: " ->
/// "Password". Empty prompts fall back by echo mode.
pub fn clean_prompt(prompt: &str, echo_off: bool) -> String {
    let p = prompt.trim().trim_end_matches(':').trim();
    if p.is_empty() {
        if echo_off { "Password".into() } else { "Response".into() }
    } else {
        p.to_string()
    }
}

/// The message the sheet shows: polkit's friendly action
/// message, with the `polkit.message` detail override
/// winning when the requesting service supplied one.
pub fn display_message(message: &str, details: &HashMap<String, String>) -> String {
    if let Some(m) = details.get("polkit.message") {
        if !m.trim().is_empty() {
            return m.clone();
        }
    }
    if message.trim().is_empty() {
        "Authentication is required".into()
    } else {
        message.to_string()
    }
}

/// One selectable identity on the sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub username: String,
    pub full_name: String,
    pub home: PathBuf,
    /// Avatar image file when one exists (~/.face,
    /// AccountsService icon); None = initials disc.
    pub avatar: Option<PathBuf>,
}

impl Identity {
    /// Initial for the fallback avatar disc.
    pub fn initial(&self) -> String {
        self.full_name
            .chars()
            .next()
            .unwrap_or('?')
            .to_uppercase()
            .collect()
    }
    /// Caption under the name: the username, only when it
    /// adds information beyond the full name.
    pub fn caption(&self) -> Option<&str> {
        // Case-only difference (GECOS "Ubuntu" for user
        // ubuntu) adds nothing under the name.
        if self.full_name.eq_ignore_ascii_case(&self.username) {
            None
        } else {
            Some(&self.username)
        }
    }
}

/// passwd entry: (uid, username, full name from GECOS, home).
pub type PasswdEntry = (u32, String, String, PathBuf);

/// Parse /etc/passwd text. Pure.
pub fn parse_passwd(text: &str) -> Vec<PasswdEntry> {
    let mut out = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split(':').collect();
        if f.len() < 6 {
            continue;
        }
        let Ok(uid) = f[2].parse::<u32>() else { continue };
        let gecos_name = f[4].split(',').next().unwrap_or("").trim();
        let full = if gecos_name.is_empty() {
            f[0].to_string()
        } else {
            gecos_name.to_string()
        };
        out.push((uid, f[0].to_string(), full, PathBuf::from(f[5])));
    }
    out
}

/// group entry: (gid, name, member usernames).
pub type GroupEntry = (u32, String, Vec<String>);

/// Parse /etc/group text. Pure.
pub fn parse_group(text: &str) -> Vec<GroupEntry> {
    let mut out = Vec::new();
    for line in text.lines() {
        let f: Vec<&str> = line.split(':').collect();
        if f.len() < 4 {
            continue;
        }
        let Ok(gid) = f[2].parse::<u32>() else { continue };
        let members = f[3]
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        out.push((gid, f[0].to_string(), members));
    }
    out
}

/// Expand polkit's identity list — ("unix-user", uid) and
/// ("unix-group", gid) pairs — into selectable users.
/// Group identities expand to their members (the helper
/// needs a username); duplicates collapse; unknown
/// uid/gid entries are dropped rather than shown as
/// unusable rows. The current user sorts first when
/// present (macOS preselects you), otherwise polkit's
/// order stands. Pure.
pub fn expand_identities(
    raw: &[(String, u32)],
    passwd: &[PasswdEntry],
    groups: &[GroupEntry],
    current_user: &str,
) -> Vec<Identity> {
    let by_uid: HashMap<u32, &PasswdEntry> =
        passwd.iter().map(|e| (e.0, e)).collect();
    let by_name: HashMap<&str, &PasswdEntry> =
        passwd.iter().map(|e| (e.1.as_str(), e)).collect();
    let mut out: Vec<Identity> = Vec::new();
    let push = |e: &PasswdEntry, out: &mut Vec<Identity>| {
        if !out.iter().any(|i: &Identity| i.username == e.1) {
            out.push(Identity {
                username: e.1.clone(),
                full_name: e.2.clone(),
                home: e.3.clone(),
                avatar: None,
            });
        }
    };
    for (kind, id) in raw {
        match kind.as_str() {
            "unix-user" => {
                if let Some(e) = by_uid.get(id) {
                    push(e, &mut out);
                }
            }
            "unix-group" => {
                if let Some(g) = groups.iter().find(|g| g.0 == *id) {
                    for member in &g.2 {
                        if let Some(e) = by_name.get(member.as_str()) {
                            push(e, &mut out);
                        }
                    }
                    // The group's primary members (passwd
                    // gid == this gid) are not listed in
                    // /etc/group; polkit's own admin-group
                    // handling has the same shape, and the
                    // members list is what lxpolkit shows.
                }
            }
            _ => {}
        }
    }
    if let Some(pos) = out.iter().position(|i| i.username == current_user) {
        if pos > 0 {
            let me = out.remove(pos);
            out.insert(0, me);
        }
    }
    out
}

/// Avatar file candidates for a user, most specific
/// first. Existence is checked by the caller.
pub fn avatar_candidates(home: &std::path::Path, username: &str) -> Vec<PathBuf> {
    vec![
        home.join(".face"),
        home.join(".face.icon"),
        PathBuf::from(format!("/var/lib/AccountsService/icons/{username}")),
    ]
}

/// Best-effort zeroing of a secret buffer: overwrite the
/// bytes before dropping so the password does not linger
/// in freed heap. (Copies made by the allocator or the
/// kernel pipe are outside our reach — stated honestly.)
pub fn zeroize(s: &mut String) {
    // SAFETY: overwriting with ASCII NUL keeps the buffer
    // valid UTF-8; length is unchanged until clear().
    unsafe {
        for b in s.as_bytes_mut() {
            *b = 0;
        }
    }
    s.clear();
}

/// Failure shake: horizontal offset (px) at `elapsed_ms`
/// into a `duration_ms` shake of `amplitude` px. Damped
/// sine, exactly 0 at both ends; Reduce Motion (or a
/// zero duration) means no movement at all. Pure.
pub fn shake_offset(
    elapsed_ms: u64,
    duration_ms: u64,
    amplitude: i32,
    reduce_motion: bool,
) -> i32 {
    if reduce_motion || duration_ms == 0 || elapsed_ms >= duration_ms {
        return 0;
    }
    let t = elapsed_ms as f64 / duration_ms as f64;
    let decay = 1.0 - t;
    let wave = (t * std::f64::consts::TAU * 3.0).sin();
    (amplitude as f64 * decay * wave).round() as i32
}

/// Sheet geometry, all token-derived. Rects are
/// (x, y, w, h) in sheet coordinates; the window adds
/// the popup margin around them when composited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SheetGeom {
    pub w: i32,
    pub h: i32,
    pub pad: i32,
    pub icon: (i32, i32, i32),
    pub message: (i32, i32, i32, i32),
    pub action_caption: (i32, i32, i32, i32),
    pub identity_block: (i32, i32, i32, i32),
    /// Visible identity rows (picker layout, count > 1).
    pub identity_rows_visible: usize,
    pub field: (i32, i32, i32, i32),
    pub error_line: (i32, i32, i32, i32),
    pub cancel_btn: (i32, i32, i32, i32),
    pub auth_btn: (i32, i32, i32, i32),
}

/// Lay out the sheet. `message_h` is the measured wrapped
/// height of the friendly message; button widths are
/// measured by the caller (appkit button_width). One
/// identity gets the centred avatar/name block; several
/// get picker rows (capped, scrollable). The error line
/// is always reserved so a failure message never makes
/// the sheet jump. Pure.
pub fn sheet_geometry(
    m: &markhor_theme::Metrics,
    screen_w: i32,
    message_h: i32,
    identity_count: usize,
    username_caption: bool,
    cancel_w: i32,
    auth_w: i32,
) -> SheetGeom {
    let pad = m.spacing_xl;
    let w = m
        .auth_sheet_width
        .min(screen_w - 2 * m.spacing_xl)
        .max(2 * pad + m.form_field_min_width);
    let caption_h =
        (m.caption_font_size * m.line_height_factor).ceil() as i32;
    let icon_d = m.auth_icon_size;
    let icon = ((w - icon_d) / 2, pad, icon_d);
    let message_y = pad + icon_d + m.spacing_md;
    let message = (pad, message_y, w - 2 * pad, message_h.max(caption_h));
    let caption_y = message_y + message.3 + m.spacing_xs;
    let action_caption = (pad, caption_y, w - 2 * pad, caption_h);
    let identity_y = caption_y + caption_h + m.spacing_lg;
    let (identity_h, rows_visible) = if identity_count > 1 {
        let rows = identity_count.min(5);
        (rows as i32 * m.comfortable_row_height, rows)
    } else {
        let name_h =
            (m.heading_font_size * m.line_height_factor).ceil() as i32;
        let mut block_h =
            m.contacts_avatar_detail_size + m.spacing_sm + name_h;
        if username_caption {
            block_h += m.spacing_xs + caption_h;
        }
        (block_h, 1)
    };
    let identity_block = (pad, identity_y, w - 2 * pad, identity_h);
    let field_y = identity_y + identity_h + m.spacing_lg;
    let field = (pad, field_y, w - 2 * pad, m.field_height);
    let error_y = field_y + m.field_height + m.spacing_xs;
    let error_line = (pad, error_y, w - 2 * pad, caption_h);
    let buttons_y = error_y + caption_h + m.spacing_md;
    let auth_btn = (
        w - pad - auth_w,
        buttons_y,
        auth_w,
        m.button_height,
    );
    let cancel_btn = (
        auth_btn.0 - m.spacing_sm - cancel_w,
        buttons_y,
        cancel_w,
        m.button_height,
    );
    SheetGeom {
        w,
        h: buttons_y + m.button_height + pad,
        pad,
        icon,
        message,
        action_caption,
        identity_block,
        identity_rows_visible: rows_visible,
        field,
        error_line,
        cancel_btn,
        auth_btn,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helper_protocol_lines() {
        assert_eq!(
            parse_helper_line("PAM_PROMPT_ECHO_OFF Password: "),
            HelperLine::PromptEchoOff("Password: ".into())
        );
        assert_eq!(
            parse_helper_line("PAM_PROMPT_ECHO_ON One-time code:"),
            HelperLine::PromptEchoOn("One-time code:".into())
        );
        assert_eq!(
            parse_helper_line("PAM_ERROR_MSG Sorry, try again."),
            HelperLine::ErrorMsg("Sorry, try again.".into())
        );
        assert_eq!(
            parse_helper_line("PAM_TEXT_INFO Enter the code from your token"),
            HelperLine::TextInfo("Enter the code from your token".into())
        );
        assert_eq!(parse_helper_line("SUCCESS"), HelperLine::Success);
        assert_eq!(parse_helper_line("FAILURE\n"), HelperLine::Failure);
        assert_eq!(parse_helper_line("FAILURE\r\n"), HelperLine::Failure);
        // A bare keyword with no prompt text still prompts.
        assert_eq!(
            parse_helper_line("PAM_PROMPT_ECHO_OFF"),
            HelperLine::PromptEchoOff(String::new())
        );
        // Nothing unexpected is ever read as success.
        assert!(matches!(
            parse_helper_line("SUCCESS extra"),
            HelperLine::Unknown(_)
        ));
        assert!(matches!(parse_helper_line(""), HelperLine::Unknown(_)));
        assert!(matches!(
            parse_helper_line("password accepted"),
            HelperLine::Unknown(_)
        ));
    }

    #[test]
    fn prompt_cleaning() {
        assert_eq!(clean_prompt("Password: ", true), "Password");
        assert_eq!(clean_prompt("", true), "Password");
        assert_eq!(clean_prompt("", false), "Response");
        assert_eq!(
            clean_prompt("One-time code:", false),
            "One-time code"
        );
    }

    #[test]
    fn message_override_wins() {
        let mut details = HashMap::new();
        assert_eq!(
            display_message("Authentication is required to x", &details),
            "Authentication is required to x"
        );
        details.insert(
            "polkit.message".into(),
            "Custom friendly text".into(),
        );
        assert_eq!(
            display_message("Authentication is required to x", &details),
            "Custom friendly text"
        );
        assert_eq!(
            display_message("", &HashMap::new()),
            "Authentication is required"
        );
    }

    const PASSWD: &str = "\
root:x:0:0:root:/root:/bin/bash
ubuntu:x:1001:1001:Ubuntu:/home/ubuntu:/bin/bash
markhor:x:1002:1002::/home/markhor:/bin/bash
mahtab:x:1003:1003:Mahtab Hassan,Room 1:/home/mahtab:/bin/bash
";
    const GROUP: &str = "\
sudo:x:27:ubuntu,mahtab
adm:x:4:ubuntu
empty:x:999:
";

    #[test]
    fn identity_expansion() {
        let passwd = parse_passwd(PASSWD);
        let groups = parse_group(GROUP);
        // Single admin user (the timedate1 case).
        let ids = expand_identities(
            &[("unix-user".into(), 1001)],
            &passwd,
            &groups,
            "markhor",
        );
        assert_eq!(ids.len(), 1);
        assert_eq!(ids[0].username, "ubuntu");
        assert_eq!(ids[0].full_name, "Ubuntu");
        assert_eq!(ids[0].caption(), None);
        // Group expands to members; current user first;
        // GECOS full name wins over username.
        let ids = expand_identities(
            &[("unix-group".into(), 27)],
            &passwd,
            &groups,
            "mahtab",
        );
        assert_eq!(
            ids.iter().map(|i| i.username.as_str()).collect::<Vec<_>>(),
            vec!["mahtab", "ubuntu"]
        );
        assert_eq!(ids[0].full_name, "Mahtab Hassan");
        assert_eq!(ids[0].caption(), Some("mahtab"));
        assert_eq!(ids[0].initial(), "M");
        // Duplicates collapse; unknown ids drop.
        let ids = expand_identities(
            &[
                ("unix-user".into(), 1001),
                ("unix-group".into(), 4),
                ("unix-user".into(), 4242),
                ("unix-group".into(), 999),
                ("unix-netgroup".into(), 1),
            ],
            &passwd,
            &groups,
            "markhor",
        );
        assert_eq!(ids.len(), 1);
        assert_eq!(ids[0].username, "ubuntu");
        // Empty GECOS falls back to the username.
        let ids = expand_identities(
            &[("unix-user".into(), 1002)],
            &passwd,
            &groups,
            "markhor",
        );
        assert_eq!(ids[0].full_name, "markhor");
    }

    #[test]
    fn zeroize_clears() {
        let mut s = String::from("secret-value");
        zeroize(&mut s);
        assert!(s.is_empty());
    }

    #[test]
    fn shake_curve() {
        assert_eq!(shake_offset(0, 400, 12, false), 0);
        assert_eq!(shake_offset(400, 400, 12, false), 0);
        assert_eq!(shake_offset(999, 400, 12, false), 0);
        // Reduce Motion: never moves.
        for t in (0..400).step_by(16) {
            assert_eq!(shake_offset(t, 400, 12, true), 0);
        }
        // It does move, both ways, inside the amplitude.
        let offs: Vec<i32> = (0..400)
            .step_by(8)
            .map(|t| shake_offset(t, 400, 12, false))
            .collect();
        assert!(offs.iter().any(|o| *o > 4));
        assert!(offs.iter().any(|o| *o < -4));
        assert!(offs.iter().all(|o| o.abs() <= 12));
    }

    #[test]
    fn sheet_geometry_tokens() {
        let m = markhor_theme::Metrics::default();
        let g = sheet_geometry(&m, 1280, 36, 1, false, 84, 120);
        assert_eq!(g.w, m.auth_sheet_width);
        assert_eq!(g.pad, m.spacing_xl);
        assert_eq!(g.icon.2, m.auth_icon_size);
        assert_eq!(g.icon.1, m.spacing_xl);
        // Message/field/buttons keep the pad inset.
        assert_eq!(g.message.0, m.spacing_xl);
        assert_eq!(g.field.0, m.spacing_xl);
        assert_eq!(g.field.2, g.w - 2 * m.spacing_xl);
        assert_eq!(g.auth_btn.0 + g.auth_btn.2, g.w - m.spacing_xl);
        assert_eq!(
            g.auth_btn.0 - (g.cancel_btn.0 + g.cancel_btn.2),
            m.spacing_sm
        );
        // Bottom inset equals the top pad.
        assert_eq!(g.h - (g.auth_btn.1 + g.auth_btn.3), m.spacing_xl);
        assert_eq!(g.field.3, m.field_height);
        assert_eq!(g.auth_btn.3, m.button_height);
        // Picker layout: rows of comfortable height, capped.
        let g3 = sheet_geometry(&m, 1280, 36, 3, true, 84, 120);
        assert_eq!(g3.identity_rows_visible, 3);
        assert_eq!(
            g3.identity_block.3,
            3 * m.comfortable_row_height
        );
        let g9 = sheet_geometry(&m, 1280, 36, 9, true, 84, 120);
        assert_eq!(g9.identity_rows_visible, 5);
        // Narrow screen clamps the sheet inside the margins.
        let gn = sheet_geometry(&m, 360, 36, 1, false, 84, 120);
        assert!(gn.w <= 360 - 2 * m.spacing_xl);
        assert!(gn.field.2 >= m.form_field_min_width);
    }

    #[test]
    fn sheet_geometry_font17_grows() {
        let mut m = markhor_theme::Metrics::default();
        m.font_size = 17.0;
        markhor_theme::derive_text_roles(&mut m, &[]);
        let g = sheet_geometry(&m, 1280, 54, 1, true, 100, 140);
        // Wider sheet, taller controls at large text.
        assert_eq!(g.w, 436);
        assert!(g.field.3 > markhor_theme::Metrics::default().field_height);
        assert_eq!(g.h - (g.auth_btn.1 + g.auth_btn.3), g.pad);
    }
}
