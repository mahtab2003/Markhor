// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-mail — Markhor Mail (R82, own app; R72 gap).
//!
//! Honest basic mail, no fake data:
//! - Local mail is real: Maildir (~/Maildir, ~/.maildir)
//!   and mbox (~/mbox, /var/mail/$USER) plus .eml files in
//!   ~/.local/share/markhor/mail are parsed (headers,
//!   folded lines, base64/quoted-printable bodies).
//! - IMAP is real but basic: account setup page (host,
//!   port, user; password is session-only, NEVER written
//!   to disk), fetch runs on a worker thread through
//!   `openssl s_client` (TLS) — LOGIN, SELECT INBOX,
//!   FETCH last 30 headers+body start. No IDLE, no
//!   folders beyond INBOX, no OAuth (app passwords work).
//! - Compose saves real .eml drafts; Send attempts SMTP
//!   over TLS (openssl s_client, AUTH LOGIN) when an SMTP
//!   host + session password exist, and says plainly
//!   when it cannot. Nothing is invented offline.

use std::io::{Read, Write};
use std::sync::mpsc::{channel, Receiver, Sender};

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;

use markhor_appkit::{Hits, Key};
use markhor_theme::LiveTheme;

#[derive(Clone, Default)]
struct Message {
    from: String,
    to: String,
    subject: String,
    date: String,
    body: String,
    source: String,
    /// r100fix1 three-pane: mailbox, read state and the
    /// local file (Delete moves it to Trash for real).
    mailbox: String,
    read: bool,
    path: Option<std::path::PathBuf>,
}

#[derive(Clone, Default)]
struct Account {
    name: String,
    email: String,
    imap_host: String,
    imap_port: String,
    imap_user: String,
    smtp_host: String,
    smtp_port: String,
}

fn account_path() -> std::path::PathBuf {
    markhor_core::config_file("mail.toml")
}
fn load_account() -> Account {
    let v = markhor_core::read_toml_json(&account_path());
    let g = |k: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string();
    Account {
        name: g("name"), email: g("email"), imap_host: g("imap_host"),
        imap_port: if g("imap_port").is_empty() { "993".into() } else { g("imap_port") },
        imap_user: g("imap_user"), smtp_host: g("smtp_host"),
        smtp_port: if g("smtp_port").is_empty() { "465".into() } else { g("smtp_port") },
    }
}
fn save_account(a: &Account) {
    // Password deliberately absent: session-only.
    let _ = markhor_core::write_toml_json(&account_path(), &serde_json::json!({
        "name": a.name, "email": a.email, "imap_host": a.imap_host,
        "imap_port": a.imap_port, "imap_user": a.imap_user,
        "smtp_host": a.smtp_host, "smtp_port": a.smtp_port,
    }));
}

/// `header_q`: RFC 2047 Q-encoding turns '_' into space;
/// body quoted-printable must NOT (hello_world stayed
/// hello world before R132).
fn decode_qp(s: &str) -> String { decode_qp_mode(s, false) }
fn decode_qp_mode(s: &str, header_q: bool) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'=' && i + 2 < bytes.len() {
            if bytes[i + 1] == b'\n' { i += 2; continue; }
            if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                out.push(v);
                i += 3;
                continue;
            }
        }
        if header_q && bytes[i] == b'_' { out.push(b' '); } else { out.push(bytes[i]); }
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn decode_b64(s: &str) -> Vec<u8> {
    let table: Vec<u8> = (0..256).map(|i| {
        match i as u8 {
            b'A'..=b'Z' => i as u8 - b'A',
            b'a'..=b'z' => i as u8 - b'a' + 26,
            b'0'..=b'9' => i as u8 - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => 255,
        }
    }).collect();
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0;
    for &c in s.as_bytes() {
        if c == b'=' { break; }
        let v = table[c as usize];
        if v == 255 { continue; }
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    out
}
fn encode_b64(data: &[u8]) -> String {
    const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        out.push(T[(b[0] >> 2) as usize] as char);
        out.push(T[(((b[0] & 3) << 4) | (b[1] >> 4)) as usize] as char);
        out.push(if chunk.len() > 1 { T[(((b[1] & 15) << 2) | (b[2] >> 6)) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[(b[2] & 63) as usize] as char } else { '=' });
    }
    out
}

/// Decode an RFC 2047 encoded-word header (basic).
fn decode_header(s: &str) -> String {
    let mut out = s.to_string();
    while let Some(start) = out.find("=?") {
        let Some(end) = out[start..].find("?=").map(|e| start + e + 2) else { break };
        let word = out[start..end].to_string();
        let parts: Vec<&str> = word.trim_start_matches("=?").trim_end_matches("?=").splitn(3, '?').collect();
        let decoded = if parts.len() == 3 {
            if parts[1].eq_ignore_ascii_case("B") {
                String::from_utf8_lossy(&decode_b64(parts[2])).to_string()
            } else {
                decode_qp_mode(parts[2], true)
            }
        } else {
            word.clone()
        };
        out = format!("{}{}{}", &out[..start], decoded, &out[end..]);
    }
    out
}

fn parse_message(raw: &str, source: &str) -> Message {
    let (head, body) = match raw.split_once("\n\n").or_else(|| raw.split_once("\r\n\r\n")) {
        Some((h, b)) => (h.to_string(), b.to_string()),
        None => (raw.to_string(), String::new()),
    };
    let mut unfolded = String::new();
    for line in head.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            unfolded.push(' ');
            unfolded.push_str(line.trim());
        } else {
            unfolded.push('\n');
            unfolded.push_str(line);
        }
    }
    let get = |name: &str| -> String {
        for line in unfolded.lines() {
            if let Some((k, v)) = line.split_once(':') {
                if k.trim().eq_ignore_ascii_case(name) {
                    return decode_header(v.trim());
                }
            }
        }
        String::new()
    };
    let mut encoding = get("Content-Transfer-Encoding").to_lowercase();
    let ctype = get("Content-Type").to_lowercase();
    let mut text = body;
    if ctype.contains("multipart/") {
        // First text/plain part, crudely but honestly.
        // R132: the PART's own Content-Transfer-Encoding
        // decides decoding (top-level is usually 7bit, so
        // a base64/QP part showed as raw gibberish).
        if let Some(pos) = text.to_lowercase().find("text/plain") {
            let rest = &text[pos..];
            if let Some((part_head, part)) = rest.split_once("\n\n").or_else(|| rest.split_once("\r\n\r\n")) {
                for line in part_head.lines() {
                    if let Some((k, v)) = line.split_once(':') {
                        if k.trim().eq_ignore_ascii_case("Content-Transfer-Encoding") {
                            encoding = v.trim().to_lowercase();
                        }
                    }
                }
                text = part.lines()
                    .take_while(|l| !l.starts_with("--"))
                    .collect::<Vec<_>>().join("\n");
            }
        }
    }
    let text = if encoding.contains("base64") {
        String::from_utf8_lossy(&decode_b64(&text)).to_string()
    } else if encoding.contains("quoted-printable") {
        decode_qp(&text)
    } else {
        text
    };
    Message {
        from: {
            let f = get("From");
            if f.is_empty() { "(unknown sender)".into() } else { f }
        },
        subject: {
            let s = get("Subject");
            if s.is_empty() { "(no subject)".into() } else { s }
        },
        to: get("To"),
        date: get("Date"),
        body: text.trim().chars().take(20000).collect(),
        source: source.to_string(),
        mailbox: "Inbox".into(),
        read: false,
        path: None,
    }
}

/// "Tue, 31 Dec 2026 19:31:00 +0500" -> "31 Dec".
fn short_date(date: &str) -> String {
    let parts: Vec<&str> = date.split_whitespace().collect();
    for win in parts.windows(2) {
        if win[0].chars().all(|c| c.is_ascii_digit())
            && win[1].len() == 3
            && win[1].chars().all(|c| c.is_ascii_alphabetic())
        {
            return format!("{} {}", win[0], win[1]);
        }
    }
    date.chars().take(10).collect()
}

fn load_local() -> Vec<Message> {
    let home = markhor_core::home_dir();
    let mut out = Vec::new();
    let mut dirs = vec![
        home.join("Maildir/cur"), home.join("Maildir/new"),
        home.join(".maildir/cur"), home.join(".maildir/new"),
        home.join(".local/share/markhor/mail"),
    ];
    dirs.push(home.join(".local/share/markhor/mail/trash"));
    for dir in dirs.drain(..) {
        if let Ok(rd) = std::fs::read_dir(&dir) {
            let mut files: Vec<_> = rd.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
            files.sort();
            for f in files.into_iter().rev().take(200) {
                if let Ok(raw) = std::fs::read_to_string(&f) {
                    let name = f.file_name().map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_default();
                    let mut msg = parse_message(&raw, "Local");
                    msg.mailbox = if dir.ends_with("trash") {
                        "Trash".into()
                    } else if name.starts_with("draft-") {
                        "Drafts".into()
                    } else if name.starts_with("sent-") {
                        "Sent".into()
                    } else {
                        "Inbox".into()
                    };
                    msg.read = dir.to_string_lossy().contains("/cur");
                    msg.path = Some(f);
                    out.push(msg);
                }
            }
        }
    }
    for mbox in [home.join("mbox"), std::path::PathBuf::from(format!("/var/mail/{}", std::env::var("USER").unwrap_or_default()))] {
        if let Ok(raw) = std::fs::read_to_string(&mbox) {
            for chunk in raw.split("\nFrom ").skip(1).take(100) {
                let chunk = match chunk.split_once('\n') {
                    Some((_, rest)) => rest,
                    None => chunk,
                };
                out.push(parse_message(chunk, "Local mbox"));
            }
        }
    }
    out
}

/// IMAP fetch on a worker thread via openssl s_client.
/// Returns messages or an honest error string.
fn imap_fetch(acct: Account, password: String, tx: Sender<Result<Vec<Message>, String>>) {
    std::thread::spawn(move || {
        let result = (|| -> Result<Vec<Message>, String> {
            if acct.imap_host.is_empty() || acct.imap_user.is_empty() {
                return Err("Set up your account first (IMAP host and user).".into());
            }
            if password.is_empty() {
                return Err("Enter your password on the account page (kept for this session only).".into());
            }
            let mut child = std::process::Command::new("openssl")
                .args(["s_client", "-connect", &format!("{}:{}", acct.imap_host, acct.imap_port),
                       "-quiet", "-crlf"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("openssl unavailable: {}", e))?;
            let mut stdin = child.stdin.take().unwrap();
            let mut stdout = child.stdout.take().unwrap();
            let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
            let cmds = format!(
                "a1 LOGIN \"{}\" \"{}\"\r\na2 SELECT INBOX\r\na3 FETCH 1:* (BODY.PEEK[HEADER.FIELDS (FROM SUBJECT DATE)] BODY.PEEK[TEXT]<0.3000>)\r\na4 LOGOUT\r\n",
                esc(&acct.imap_user), esc(&password));
            let writer = std::thread::spawn(move || {
                let _ = stdin.write_all(cmds.as_bytes());
                let _ = stdin.flush();
                std::thread::sleep(std::time::Duration::from_secs(20));
                drop(stdin);
            });
            let mut raw = String::new();
            let mut buf = [0u8; 8192];
            let start = std::time::Instant::now();
            loop {
                match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        raw.push_str(&String::from_utf8_lossy(&buf[..n]));
                        if raw.contains("a4 OK") || raw.contains("a1 NO") || raw.contains("a1 BAD") {
                            break;
                        }
                        if raw.len() > 4_000_000 { break; }
                    }
                    Err(_) => break,
                }
                if start.elapsed().as_secs() > 25 { break; }
            }
            let _ = child.kill();
            drop(writer);
            if raw.contains("a1 NO") || raw.contains("a1 BAD") {
                return Err("IMAP login refused — check user/password (app password may be required).".into());
            }
            if !raw.contains("a1 OK") {
                return Err(format!("Could not reach {}:{} — check host/port/network.", acct.imap_host, acct.imap_port));
            }
            // Split FETCH responses crudely: each * n FETCH block.
            let mut msgs = Vec::new();
            for block in raw.split(" FETCH ").skip(1) {
                let head_start = block.find("From:").or_else(|| block.find("from:"));
                if let Some(hs) = head_start {
                    let slice = &block[hs..];
                    let msg = parse_message(slice, "IMAP");
                    if msg.subject != "(no subject)" || msg.from != "(unknown sender)" {
                        msgs.push(msg);
                    }
                }
                if msgs.len() >= 50 { break; }
            }
            msgs.reverse();
            Ok(msgs)
        })();
        let _ = tx.send(result);
    });
}

/// RFC 5321 transparency: every line starting with '.'
/// gets one extra dot, including the first body line
/// (a lone "." first line ended DATA early before R132).
fn smtp_dot_stuff(body: &str) -> String {
    let stuffed = body.replace("\n.", "\n..");
    if stuffed.starts_with('.') { format!(".{}", stuffed) } else { stuffed }
}

fn smtp_send(acct: Account, password: String, to: String, subject: String, body: String,
             tx: Sender<Result<String, String>>) {
    std::thread::spawn(move || {
        let result = (|| -> Result<String, String> {
            if acct.smtp_host.is_empty() {
                return Err("No SMTP host set — draft saved locally instead.".into());
            }
            if password.is_empty() {
                return Err("Enter your password on the account page to send.".into());
            }
            let mut child = std::process::Command::new("openssl")
                .args(["s_client", "-connect", &format!("{}:{}", acct.smtp_host, acct.smtp_port),
                       "-quiet", "-crlf"])
                .stdin(std::process::Stdio::piped())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .map_err(|e| format!("openssl unavailable: {}", e))?;
            let mut stdin = child.stdin.take().unwrap();
            let mut stdout = child.stdout.take().unwrap();
            let from = if acct.email.is_empty() { acct.imap_user.clone() } else { acct.email.clone() };
            let cmds = format!(
                "EHLO markhor\r\nAUTH LOGIN\r\n{}\r\n{}\r\nMAIL FROM:<{}>\r\nRCPT TO:<{}>\r\nDATA\r\nFrom: {}\r\nTo: {}\r\nSubject: {}\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n{}\r\n.\r\nQUIT\r\n",
                encode_b64(acct.imap_user.as_bytes()), encode_b64(password.as_bytes()),
                from, to, from, to, subject, smtp_dot_stuff(&body));
            let writer = std::thread::spawn(move || {
                let _ = stdin.write_all(cmds.as_bytes());
                std::thread::sleep(std::time::Duration::from_secs(15));
                drop(stdin);
            });
            let mut raw = String::new();
            let mut buf = [0u8; 4096];
            let start = std::time::Instant::now();
            loop {
                match stdout.read(&mut buf) {
                    Ok(0) => break,
                    Ok(n) => {
                        raw.push_str(&String::from_utf8_lossy(&buf[..n]));
                        if raw.contains("250 ") && raw.matches("250").count() >= 3 { break; }
                        if raw.contains("535") || raw.contains("550") { break; }
                    }
                    Err(_) => break,
                }
                if start.elapsed().as_secs() > 20 { break; }
            }
            let _ = child.kill();
            drop(writer);
            if raw.contains("535") {
                Err("SMTP login refused — check password/app password.".into())
            } else if raw.contains("250") {
                Ok(format!("Sent to {}", to))
            } else {
                Err(format!("SMTP server did not accept the message ({}). Draft kept.", acct.smtp_host))
            }
        })();
        let _ = tx.send(result);
    });
}

// ---------- UI ----------

#[derive(PartialEq, Clone, Copy)]
enum Page { Inbox, Account, Compose }

struct App {
    conn: markhor_x11::Conn,
    win: u32,
    w: i32,
    h: i32,
    theme: LiveTheme,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    page: Page,
    mailbox: String,
    messages: Vec<Message>,
    selected: usize,
    list_scroll: usize,
    status: String,
    acct: Account,
    password: String,
    fields: Vec<(String, usize)>, // account form values+cursors
    focus: Option<usize>,
    compose: Vec<(String, usize)>, // to, subject, body
    search: String,
    search_c: usize,
    busy: bool,
    fetch_rx: Option<Receiver<Result<Vec<Message>, String>>>,
    send_rx: Option<Receiver<Result<String, String>>>,
    dirty: bool,
}

const ACCOUNT_LABELS: [&str; 8] = [
    "Your name", "Email address", "IMAP host", "IMAP port",
    "IMAP user", "Password (session only)", "SMTP host", "SMTP port",
];

impl App {
    fn sync_fields(&mut self) {
        let vals = [
            self.acct.name.clone(), self.acct.email.clone(), self.acct.imap_host.clone(),
            self.acct.imap_port.clone(), self.acct.imap_user.clone(), self.password.clone(),
            self.acct.smtp_host.clone(), self.acct.smtp_port.clone(),
        ];
        self.fields = vals.into_iter().map(|v| { let c = v.len(); (v, c) }).collect();
    }
    fn apply_fields(&mut self) {
        let g = |i: usize| self.fields.get(i).map(|f| f.0.clone()).unwrap_or_default();
        self.acct = Account {
            name: g(0), email: g(1), imap_host: g(2),
            imap_port: if g(3).is_empty() { "993".into() } else { g(3) },
            imap_user: g(4), smtp_host: g(6),
            smtp_port: if g(7).is_empty() { "465".into() } else { g(7) },
        };
        self.password = g(5);
        save_account(&self.acct);
    }
    fn refresh(&mut self) {
        let local = load_local();
        let n = local.len();
        if !local.is_empty() {
            self.messages = local;
            self.selected = 0;
        }
        if !self.acct.imap_host.is_empty() {
            let (tx, rx) = channel();
            self.fetch_rx = Some(rx);
            self.busy = true;
            self.status = "Fetching from IMAP…".into();
            imap_fetch(self.acct.clone(), self.password.clone(), tx);
        } else {
            self.status = if n == 0 {
                "No local mail found. Add an account to fetch IMAP mail.".into()
            } else {
                format!("{} local message(s).", n)
            };
        }
        self.dirty = true;
    }
    fn poll_workers(&mut self) {
        if let Some(rx) = &self.fetch_rx {
            if let Ok(result) = rx.try_recv() {
                self.busy = false;
                self.fetch_rx = None;
                match result {
                    Ok(msgs) => {
                        self.status = format!("{} message(s) from IMAP.", msgs.len());
                        if !msgs.is_empty() {
                            self.messages = msgs;
                            self.selected = 0;
                        }
                        self.page = Page::Inbox;
                    }
                    Err(e) => self.status = e,
                }
                self.dirty = true;
            }
        }
        if let Some(rx) = &self.send_rx {
            if let Ok(result) = rx.try_recv() {
                self.busy = false;
                self.send_rx = None;
                match result {
                    Ok(s) => { self.status = s; self.page = Page::Inbox; }
                    Err(e) => self.status = e,
                }
                self.dirty = true;
            }
        }
    }
    fn save_draft(&mut self) -> String {
        let dir = markhor_core::home_dir().join(".local/share/markhor/mail");
        let _ = std::fs::create_dir_all(&dir);
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let path = dir.join(format!("draft-{}.eml", stamp));
        let content = format!(
            "From: {} <{}>\nTo: {}\nSubject: {}\nContent-Type: text/plain; charset=utf-8\n\n{}\n",
            self.acct.name, self.acct.email,
            self.compose[0].0, self.compose[1].0, self.compose[2].0);
        match std::fs::write(&path, content) {
            Ok(()) => format!("Draft saved: {}", path.display()),
            Err(e) => format!("Could not save draft: {}", e),
        }
    }

    fn draw(&mut self) {
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w.max(50), self.h.max(50));
        let surf = markhor_render::new_surface(w, h);
        let ctx = cairo::Context::new(&surf).unwrap();
        self.hits.clear();
        markhor_render::set(&ctx, t.colors.c(&t.colors.background));
        ctx.rectangle(0.0, 0.0, w as f64, h as f64);
        let _ = ctx.fill();
        // r100fix1 toolbar: grouped like macOS Mail —
        // Get Mail | Compose | Reply Forward Delete
        // (disabled with no selection) | Account, search
        // stays over the message list.
        let pad = m.spacing_lg;
        markhor_appkit::heading_box(&ctx, pad, 14, 200, &m, &t, "Mail");
        let has_sel = self.messages.get(self.selected)
            .map(|msg| msg.mailbox == self.mailbox).unwrap_or(false);
        let mut bx = w - pad;
        macro_rules! toolbar {
            ($label:expr, $action:expr, $active:expr, $disabled:expr) => {{
                let bw = markhor_appkit::button_width(&ctx, $label, &m);
                bx -= bw;
                let state = markhor_appkit::ControlState {
                    disabled: $disabled, ..Default::default() };
                markhor_appkit::button_state(&ctx, &mut self.hits, bx, 12,
                    bw, $label, $active, $action, state, &m, &t);
                bx -= m.spacing_sm;
            }};
        }
        match self.page {
            Page::Inbox => {
                toolbar!("Account", "account", false, false);
                bx -= m.spacing_md;
                toolbar!("Delete", "delete", false, !has_sel);
                toolbar!("Forward", "forward", false, !has_sel);
                toolbar!("Reply", "reply", false, !has_sel);
                bx -= m.spacing_md;
                toolbar!("Compose", "compose", true, false);
                toolbar!("Get Mail", "refresh", false, false);
            }
            Page::Account => {
                toolbar!("Save & Fetch", "savefetch", true, false);
                toolbar!("Inbox", "inbox", false, false);
            }
            Page::Compose => {
                toolbar!("Send", "send", true, false);
                toolbar!("Save Draft", "draft", false, false);
                toolbar!("Inbox", "inbox", false, false);
            }
        }
        let top = 56;
        match self.page {
            Page::Inbox => self.draw_inbox(&ctx, &m, &t, pad, top, w, h),
            Page::Account => self.draw_account(&ctx, &m, &t, pad, top, w, h),
            Page::Compose => self.draw_compose(&ctx, &m, &t, pad, top, w, h),
        }
        // Status line, contained.
        markhor_render::draw_text_box(&ctx, pad as f64, (h - 26) as f64, (w - pad * 2) as f64,
            &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary),
            if self.busy { "Working…" } else { &self.status }, false);
        drop(ctx);
        let mut surf = surf;
        markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
        self.dirty = false;
    }

    fn draw_inbox(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, pad: i32, top: i32, w: i32, h: i32) {
        // r100fix1 three-pane (macOS Mail shape): mailbox
        // sidebar | message list | reading pane, spacing
        // tokens between panes, dividers, counts, unread
        // dots, date + snippet rows.
        let side_w = 180.min((w / 4).max(140));
        let list_w = (w / 3).clamp(260, 380)
            .min((w - side_w - pad * 2 - 240).max(200));
        // Sidebar.
        markhor_render::draw_text_box(ctx, pad as f64, top as f64,
            side_w as f64, &m.font_family, m.small_font_size,
            markhor_render::Weight::Semibold,
            t.colors.c(&t.colors.text_secondary), "FAVOURITES", false);
        let mut sy = top + m.spacing_xl;
        for name in ["Inbox", "Drafts", "Sent", "Trash"] {
            let count = self.messages.iter()
                .filter(|msg| msg.mailbox == name).count();
            let unread = self.messages.iter()
                .filter(|msg| msg.mailbox == name && !msg.read).count();
            if self.mailbox == name {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(ctx, (pad - 6) as f64,
                    sy as f64, (side_w + 6) as f64, m.sidebar_row_height as f64,
                    m.selection_radius, fill.with_alpha(0.22));
            }
            markhor_render::draw_text_box_vcenter(ctx, pad as f64,
                sy as f64, (side_w - 44) as f64, m.sidebar_row_height as f64,
                &m.font_family, m.font_size,
                if unread > 0 { markhor_render::Weight::Semibold }
                else { markhor_render::Weight::Normal },
                t.colors.c(&t.colors.text), name, false);
            if count > 0 {
                markhor_render::draw_text_box_vcenter(ctx,
                    (pad + side_w - 40) as f64, sy as f64, 34.0, m.sidebar_row_height as f64,
                    &m.font_family, m.small_font_size,
                    markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary),
                    &count.to_string(), false);
            }
            self.hits.push(pad - 6, sy, side_w + 6, m.sidebar_row_height,
                           &format!("mailbox:{}", name));
            sy += m.sidebar_row_height + m.spacing_xs;
        }
        sy += m.spacing_md;
        markhor_render::draw_text_box(ctx, pad as f64, sy as f64,
            side_w as f64, &m.font_family, m.small_font_size,
            markhor_render::Weight::Semibold,
            t.colors.c(&t.colors.text_secondary), "ACCOUNT", false);
        sy += m.spacing_xl;
        markhor_render::draw_text_box(ctx, pad as f64, sy as f64,
            side_w as f64, &m.font_family, m.font_size,
            markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text),
            if self.acct.email.is_empty() { "Local mail" }
            else { &self.acct.email }, false);
        // Divider.
        let div_x = pad + side_w + m.spacing_md;
        markhor_render::set(ctx,
            t.colors.c(&t.colors.border).with_alpha(0.6));
        ctx.rectangle(div_x as f64, top as f64, 1.0,
                      (h - top - 36) as f64);
        let _ = ctx.fill();
        // Message list.
        let lx = div_x + m.spacing_md;
        markhor_appkit::text_field(ctx, &mut self.hits, lx, top, list_w,
            &self.search, self.search_c, self.focus == Some(100),
            "Search mail", "field:search", m, t);
        let q = self.search.to_lowercase();
        let visible: Vec<usize> = self.messages.iter().enumerate()
            .filter(|(_, msg)| msg.mailbox == self.mailbox)
            .filter(|(_, msg)| q.is_empty()
                || msg.from.to_lowercase().contains(&q)
                || msg.subject.to_lowercase().contains(&q)
                || msg.body.to_lowercase().contains(&q))
            .map(|(i, _)| i).collect();
        let row_h = 64;
        let list_top = top + m.field_height + m.spacing_sm;
        let rows = ((h - list_top - 36) / row_h).max(1) as usize;
        self.list_scroll = self.list_scroll.min(visible.len().saturating_sub(1));
        if visible.is_empty() {
            markhor_render::draw_text_multiline(ctx, lx as f64,
                list_top as f64, list_w as f64,
                &m.font_family, m.font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                if self.messages.is_empty() {
                    "No mail yet.\n\nAdd your account (Account button) to fetch IMAP mail, or local Maildir/mbox mail will appear here."
                } else { "No messages here." },
                6, false);
        }
        for (vi, &i) in visible.iter().skip(self.list_scroll).take(rows).enumerate() {
            let y = list_top + vi as i32 * row_h;
            let msg = &self.messages[i];
            if i == self.selected {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(ctx, lx as f64, y as f64,
                    list_w as f64, (row_h - m.spacing_xs) as f64,
                    m.selection_radius, fill.with_alpha(0.25));
            }
            if !msg.read {
                ctx.new_path();
                ctx.arc((lx + 10) as f64, (y + 16) as f64, 4.0,
                        0.0, std::f64::consts::TAU);
                markhor_render::set(ctx, t.colors.c(&t.colors.accent));
                let _ = ctx.fill();
            }
            markhor_render::draw_text_box(ctx, (lx + 22) as f64,
                (y + 4) as f64, (list_w - 110) as f64,
                &m.font_family, m.font_size,
                markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text), &msg.from, false);
            markhor_render::draw_text_box(ctx,
                (lx + list_w - 86) as f64, (y + 6) as f64, 76.0,
                &m.font_family, m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                &short_date(&msg.date), false);
            markhor_render::draw_text_box(ctx, (lx + 22) as f64,
                (y + 24) as f64, (list_w - 32) as f64,
                &m.font_family, m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text), &msg.subject, false);
            let snippet: String = msg.body.split_whitespace()
                .take(14).collect::<Vec<_>>().join(" ");
            markhor_render::draw_text_box(ctx, (lx + 22) as f64,
                (y + 42) as f64, (list_w - 32) as f64,
                &m.font_family, m.small_font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                &snippet, false);
            self.hits.push(lx, y, list_w, row_h - m.spacing_xs,
                           &format!("msg:{}", i));
        }
        // Reading pane.
        let px = lx + list_w + m.spacing_lg;
        let pw = (w - px - pad).max(120);
        markhor_render::set(ctx,
            t.colors.c(&t.colors.border).with_alpha(0.6));
        ctx.rectangle((px - m.spacing_sm) as f64, top as f64, 1.0,
                      (h - top - 36) as f64);
        let _ = ctx.fill();
        if let Some(msg) = self.messages.get(self.selected)
            .filter(|msg| msg.mailbox == self.mailbox)
        {
            markhor_render::draw_text_box(ctx, px as f64, top as f64,
                pw as f64, &m.font_family, m.heading_font_size,
                markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text), &msg.subject, false);
            let mut hy = top + 32;
            for (label, value) in [("From", &msg.from),
                                   ("To", &msg.to),
                                   ("Date", &msg.date)] {
                if value.is_empty() { continue; }
                markhor_render::draw_text_box(ctx, px as f64,
                    hy as f64, 44.0, &m.font_family,
                    m.small_font_size, markhor_render::Weight::Semibold,
                    t.colors.c(&t.colors.text_secondary), label, false);
                markhor_render::draw_text_box(ctx, (px + 48) as f64,
                    hy as f64, (pw - 48) as f64, &m.font_family,
                    m.small_font_size, markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text), value, false);
                hy += 18;
            }
            hy += m.spacing_sm;
            markhor_render::set(ctx,
                t.colors.c(&t.colors.border).with_alpha(0.6));
            ctx.rectangle(px as f64, hy as f64, pw as f64, 1.0);
            let _ = ctx.fill();
            let body_lines = ((h - hy - 48) / 18).max(1);
            markhor_render::draw_text_multiline(ctx, px as f64,
                (hy + m.spacing_md) as f64, pw as f64,
                &m.font_family, m.font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text), &msg.body,
                body_lines, false);
        } else {
            markhor_render::draw_text_multiline(ctx, px as f64,
                (top + 40) as f64, pw as f64,
                &m.font_family, m.font_size,
                markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary),
                "Select a message to read it here.", 2, false);
        }
    }

    fn draw_account(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, pad: i32, top: i32, w: i32, h: i32) {
        // R122 large-text: intro height follows wrapped lines
        // (fixed 64 overlapped "Your name" at 17pt), Presets
        // button is measured (fixed 76 ellipsised to
        // "Pres..."), and when eight stacked rows cannot fit
        // above the status line the form pairs into two
        // columns instead of running under it.
        let label_h = (m.small_font_size * m.line_height_factor).ceil() as i32 + m.spacing_xs;
        let row_h = label_h + m.field_height + m.spacing_sm;
        let intro = "IMAP over TLS (usually port 993). Your password is kept only for this session and never written to disk. Gmail/iCloud need an app password.";
        let single_w = (w - pad * 2).min(560);
        let cpl = ((single_w as f64) / (m.font_size * 0.48)).max(20.0);
        let intro_lines = ((intro.len() as f64) / cpl).ceil().clamp(1.0, 5.0) as i32;
        let intro_h = intro_lines * (m.font_size * m.line_height_factor).ceil() as i32 + m.spacing_md;
        let two_col = top + intro_h + row_h * 8 > h - 36 && w >= 760;
        let total_w = if two_col { (w - pad * 2).min(760) } else { single_w };
        let col_x = pad + ((w - pad * 2 - total_w) / 2).max(0);
        let gap = m.spacing_lg;
        let field_w = if two_col { (total_w - gap) / 2 } else { total_w };
        markhor_render::draw_text_multiline(ctx, col_x as f64, top as f64, total_w as f64,
            &m.font_family, m.font_size, markhor_render::Weight::Normal,
            t.colors.c(&t.colors.text_secondary), intro, intro_lines, false);
        let preset_w = markhor_appkit::button_width(ctx, "Presets \u{25be}", m);
        for (i, label) in ACCOUNT_LABELS.iter().enumerate() {
            let (cx, row) = if two_col {
                (col_x + (i % 2) as i32 * (field_w + gap), (i / 2) as i32)
            } else { (col_x, i as i32) };
            let mut y = top + intro_h + row * row_h;
            markhor_render::draw_text_box(ctx, cx as f64, y as f64, field_w as f64,
                &m.font_family, m.small_font_size, markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text_secondary), label, false);
            y += label_h;
            let (val, cur) = self.fields.get(i).cloned().unwrap_or_default();
            let shown = if i == 5 { "\u{2022}".repeat(val.chars().count()) } else { val };
            let fw = if i == 3 || i == 7 { field_w - preset_w - m.spacing_sm } else { field_w };
            markhor_appkit::text_field(ctx, &mut self.hits, cx, y, fw,
                &shown, cur.min(shown.len()), self.focus == Some(i), label,
                &format!("field:{}", i), m, t);
            if i == 3 || i == 7 {
                markhor_appkit::button(ctx, &mut self.hits,
                    cx + fw + m.spacing_sm, y, preset_w,
                    "Presets \u{25be}", false,
                    &format!("port-preset:{}", i), m, t);
            }
        }
    }

    fn draw_compose(&mut self, ctx: &cairo::Context, m: &markhor_theme::Metrics, t: &markhor_theme::Theme, pad: i32, top: i32, w: i32, h: i32) {
        let col_w = w - pad * 2;
        let labels = ["To", "Subject", "Message"];
        let mut y = top;
        for i in 0..3 {
            markhor_render::draw_text_box(ctx, pad as f64, y as f64, col_w as f64,
                &m.font_family, m.small_font_size, markhor_render::Weight::Semibold,
                t.colors.c(&t.colors.text_secondary), labels[i], false);
            y += (m.small_font_size * m.line_height_factor).ceil() as i32 + m.spacing_xs;
            let (val, cur) = self.compose.get(i).cloned().unwrap_or_default();
            if i < 2 {
                markhor_appkit::text_field(ctx, &mut self.hits, pad, y, col_w,
                    &val, cur, self.focus == Some(200 + i), labels[i],
                    &format!("field:{}", 200 + i), m, t);
                y += m.field_height + m.spacing_md;
            } else {
                // Body: plain contained multiline area.
                let bh = (h - y - 44).max(60);
                markhor_render::fill_rounded(ctx, pad as f64, y as f64, col_w as f64, bh as f64,
                    m.control_radius, t.colors.c(&t.colors.surface));
                markhor_render::stroke_rounded(ctx, pad as f64 + 0.5, y as f64 + 0.5,
                    (col_w - 1) as f64, (bh - 1) as f64, m.control_radius,
                    t.colors.c(&t.colors.border).with_alpha(0.55), 1.0);
                let lines = (bh / 18).max(1);
                markhor_render::draw_text_multiline(ctx, (pad + 10) as f64, (y + 8) as f64,
                    (col_w - 20) as f64, &m.font_family, m.font_size,
                    markhor_render::Weight::Normal, t.colors.c(&t.colors.text),
                    if val.is_empty() { "Write your message…" } else { &val }, lines, false);
                self.hits.push(pad, y, col_w, bh, "field:202");
            }
        }
    }

    fn act(&mut self, action: &str) {
        match action {
            "inbox" => { self.page = Page::Inbox; self.focus = None; }
            "account" => { self.sync_fields(); self.page = Page::Account; self.focus = Some(0); }
            "compose" => {
                if self.compose.iter().all(|f| f.0.is_empty()) {
                    self.compose = vec![(String::new(), 0), (String::new(), 0), (String::new(), 0)];
                }
                self.page = Page::Compose;
                self.focus = Some(200);
            }
            "refresh" => self.refresh(),
            "savefetch" => {
                self.apply_fields();
                self.page = Page::Inbox;
                self.refresh();
            }
            "draft" => {
                self.status = self.save_draft();
            }
            "send" => {
                let draft = self.save_draft();
                let (tx, rx) = channel();
                self.send_rx = Some(rx);
                self.busy = true;
                self.status = format!("Sending… ({})", draft);
                smtp_send(self.acct.clone(), self.password.clone(),
                    self.compose[0].0.clone(), self.compose[1].0.clone(),
                    self.compose[2].0.clone(), tx);
            }
            a if a.starts_with("mailbox:") => {
                self.mailbox = a["mailbox:".len()..].to_string();
                self.list_scroll = 0;
                if let Some(i) = self.messages.iter()
                    .position(|msg| msg.mailbox == self.mailbox)
                {
                    self.selected = i;
                }
                println!("MAIL_MAILBOX {}", self.mailbox);
            }
            "reply" | "forward" => {
                if let Some(msg) = self.messages.get(self.selected).cloned() {
                    let reply = action == "reply";
                    let to = if reply { msg.from.clone() } else { String::new() };
                    let subject = if reply {
                        if msg.subject.starts_with("Re:") {
                            msg.subject.clone()
                        } else {
                            format!("Re: {}", msg.subject)
                        }
                    } else {
                        format!("Fwd: {}", msg.subject)
                    };
                    let quoted = msg.body.lines()
                        .map(|l| format!("> {}", l))
                        .collect::<Vec<_>>().join("\n");
                    let body = format!(
                        "\n\nOn {} {} wrote:\n{}",
                        msg.date, msg.from, quoted);
                    self.compose = vec![
                        (to.clone(), to.len()),
                        (subject.clone(), subject.len()),
                        (body.clone(), 0),
                    ];
                    self.page = Page::Compose;
                    self.focus = Some(if reply { 202 } else { 200 });
                    println!("MAIL_{} subject={:?}",
                        if reply { "REPLY" } else { "FORWARD" }, subject);
                }
            }
            "delete" => {
                if let Some(msg) = self.messages.get(self.selected).cloned() {
                    match &msg.path {
                        Some(path) if msg.mailbox != "Trash" => {
                            let trash = markhor_core::home_dir()
                                .join(".local/share/markhor/mail/trash");
                            let _ = std::fs::create_dir_all(&trash);
                            let name = path.file_name()
                                .map(|n| n.to_os_string())
                                .unwrap_or_default();
                            match std::fs::rename(path, trash.join(&name)) {
                                Ok(()) => {
                                    self.messages[self.selected].mailbox =
                                        "Trash".into();
                                    self.messages[self.selected].path =
                                        Some(trash.join(&name));
                                    self.status =
                                        "Moved to Trash.".into();
                                    println!("MAIL_DELETE trash {:?}", name);
                                }
                                Err(e) => {
                                    self.status = format!(
                                        "Could not move to Trash: {}", e);
                                }
                            }
                        }
                        Some(path) => {
                            match std::fs::remove_file(path) {
                                Ok(()) => {
                                    self.messages.remove(self.selected);
                                    self.selected = self.selected
                                        .min(self.messages.len()
                                            .saturating_sub(1));
                                    self.status = "Deleted.".into();
                                    println!("MAIL_DELETE permanent");
                                }
                                Err(e) => {
                                    self.status = format!(
                                        "Could not delete: {}", e);
                                }
                            }
                        }
                        None => {
                            self.status = "IMAP delete is not supported yet — delete it in your provider's webmail.".into();
                            println!("MAIL_DELETE imap-unsupported");
                        }
                    }
                }
            }
            a if a.starts_with("msg:") => {
                if let Ok(i) = a[4..].parse::<usize>() {
                    self.selected = i;
                    if let Some(msg) = self.messages.get_mut(i) {
                        msg.read = true;
                    }
                }
            }
            a if a.starts_with("port-preset:") => {
                if let Ok(i) = a["port-preset:".len()..].parse::<usize>() {
                    let presets: &[&str] = if i == 3 {
                        &["993", "143"]
                    } else {
                        &["465", "587", "25"]
                    };
                    if let Some(f) = self.fields.get_mut(i) {
                        let cur = presets.iter()
                            .position(|p| *p == f.0).unwrap_or(usize::MAX);
                        let next = presets[(cur.wrapping_add(1)) % presets.len()];
                        f.0 = next.to_string();
                        f.1 = f.0.len();
                        self.status = format!("Port preset: {}", next);
                    }
                }
            }
            a if a.starts_with("field:") => {
                if let Ok(i) = a[6..].parse::<usize>() {
                    self.focus = Some(i);
                }
            }
            _ => {}
        }
        self.dirty = true;
    }

    fn key(&mut self, key: Key) {
        match key {
            Key::Tab => {
                let order: Vec<usize> = match self.page {
                    Page::Account => (0..8).collect(),
                    Page::Compose => vec![200, 201, 202],
                    Page::Inbox => vec![100],
                };
                let cur = self.focus.and_then(|f| order.iter().position(|&x| x == f)).unwrap_or(0);
                self.focus = Some(order[(cur + 1) % order.len()]);
            }
            Key::Up if self.page == Page::Inbox && self.focus != Some(100) => {
                self.selected = self.selected.saturating_sub(1);
            }
            Key::Down if self.page == Page::Inbox && self.focus != Some(100) => {
                if self.selected + 1 < self.messages.len() { self.selected += 1; }
            }
            Key::Enter if self.page == Page::Compose && self.focus == Some(202) => {
                let (text, cur) = &mut self.compose[2];
                text.insert(*cur, '\n');
                *cur += 1;
            }
            _ => {
                match self.focus {
                    Some(100) => {
                        markhor_appkit::edit_line(&mut self.search, &mut self.search_c, &key);
                    }
                    Some(i) if i < 8 => {
                        if let Some((text, cur)) = self.fields.get_mut(i) {
                            markhor_appkit::edit_line(text, cur, &key);
                        }
                    }
                    Some(i) if (200..203).contains(&i) => {
                        if let Some((text, cur)) = self.compose.get_mut(i - 200) {
                            markhor_appkit::edit_line(text, cur, &key);
                        }
                    }
                    _ => {}
                }
            }
        }
        self.dirty = true;
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-mail [mailto:address]");
        return;
    }
    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-mail", "Mail", "MARKHOR_MAIL_GEOMETRY",
        (150, 70, 980, 620),
        markhor_appkit::WindowSize { min: (640, 420), max: None },
    );
    let theme = LiveTheme::new();
    let acct = load_account();
    let mut app = App {
        conn, win, w, h, theme, hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        page: Page::Inbox, mailbox: "Inbox".into(), messages: Vec::new(), selected: 0, list_scroll: 0,
        status: String::new(), acct, password: String::new(),
        fields: Vec::new(), focus: None,
        compose: vec![(String::new(), 0), (String::new(), 0), (String::new(), 0)],
        search: String::new(), search_c: 0, busy: false,
        fetch_rx: None, send_rx: None, dirty: true,
    };
    app.sync_fields();
    if let Some(to) = args.get(1).and_then(|a| a.strip_prefix("mailto:")) {
        app.compose[0] = (to.to_string(), to.len());
        app.page = Page::Compose;
        app.focus = Some(201);
    } else if app.acct.imap_host.is_empty() && load_local().is_empty() {
        // First run: dedicated setup page, obvious next click.
        app.page = Page::Account;
        app.focus = Some(0);
        app.status = "Welcome to Mail — add your account, or local mail will appear in the inbox.".into();
    } else {
        app.refresh();
    }
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![
            ("New Message".into(), "compose".into()),
            ("Reply".into(), "reply".into()),
            ("Forward".into(), "forward".into()),
            ("Delete".into(), "delete".into()),
            ("Get Mail".into(), "refresh".into()),
            ("Account Settings".into(), "account".into()),
        ]),
        ("View".into(), vec![("Inbox".into(), "inbox".into())]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("MAIL_READY page={:?} messages={}", app.page as u8, app.messages.len());
    markhor_core::log("markhor-mail", "MAIL_READY");
    app.draw();
    loop {
        if app.theme.poll() { app.dirty = true; }
        app.poll_workers();
        if let Some(event) = markhor_appkit::poll_event(&app.conn) {
            if let Some(action) = markhor_appkit::appmenu::action_for(&app.conn, &menubar, &event) {
                app.act(&action);
            }
            match event {
                Event::Expose(e) => {
                    if e.window == app.win && e.count == 0 { app.dirty = true; }
                }
                Event::ConfigureNotify(e) => {
                    if e.window == app.win && (app.w != e.width as i32 || app.h != e.height as i32) {
                        app.w = e.width as i32;
                        app.h = e.height as i32;
                        app.dirty = true;
                    }
                }
                Event::MotionNotify(e) => {
                    app.tracker.pointer = Some((e.event_x as i32, e.event_y as i32));
                    app.tracker.apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                }
                Event::ButtonPress(e) => {
                    if e.detail == 4 || e.detail == 5 {
                        if app.page == Page::Inbox {
                            if e.detail == 4 {
                                app.list_scroll = app.list_scroll.saturating_sub(1);
                            } else if app.list_scroll + 1 < app.messages.len() {
                                app.list_scroll += 1;
                            }
                            app.dirty = true;
                        }
                    } else if e.detail == 1 {
                        if let Some(action) = app.hits.at(e.event_x as i32, e.event_y as i32) {
                            app.act(&action);
                        }
                    }
                }
                Event::KeyPress(e) => {
                    if let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state)) {
                        app.key(key);
                    }
                }
                _ => {}
            }
        }
        if app.dirty {
            app.draw();
        }
        let _ = app.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r132_qp_underscore_multipart_encoding_dotstuff() {
        assert_eq!(decode_qp("hello_world caf=C3=A9"), "hello_world café");
        assert_eq!(decode_header("=?UTF-8?Q?hello_world?="), "hello world");
        let raw = "From: a@b.c\nSubject: s\nContent-Type: multipart/alternative; boundary=BB\nContent-Transfer-Encoding: 7bit\n\n--BB\nContent-Type: text/plain; charset=utf-8\nContent-Transfer-Encoding: base64\n\nSGVsbG8sIG11bHRpcGFydCE=\n--BB--\n";
        assert_eq!(parse_message(raw, "IMAP").body, "Hello, multipart!");
        assert_eq!(smtp_dot_stuff(".\n.next\nplain"), "..\n..next\nplain");
    }

    #[test]
    fn parse_plain_message() {
        let m = parse_message("From: Alex <alex@example.com>\nSubject: Hello\nDate: Thu, 31 Dec 2026\n\nBody line\n", "Local");
        assert_eq!(m.from, "Alex <alex@example.com>");
        assert_eq!(m.subject, "Hello");
        assert_eq!(m.body, "Body line");
    }

    #[test]
    fn parse_folded_and_encoded() {
        let m = parse_message("From: a@b.c\nSubject: =?UTF-8?B?SGVsbG8=?=\n long subject\n\nx", "Local");
        assert!(m.subject.contains("Hello"));
        assert!(m.subject.contains("long subject"));
    }

    #[test]
    fn parse_base64_body() {
        let m = parse_message("From: a@b.c\nSubject: s\nContent-Transfer-Encoding: base64\n\nSGVsbG8sIG1haWwh", "IMAP");
        assert_eq!(m.body, "Hello, mail!");
    }

    #[test]
    fn b64_roundtrip() {
        assert_eq!(decode_b64(&encode_b64(b"markhor mail")), b"markhor mail");
    }

    #[test]
    fn qp_decode() {
        assert_eq!(decode_qp("caf=C3=A9"), "café");
    }
}
