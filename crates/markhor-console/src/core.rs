// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-console core — log parsing, filtering and
//! file tailing. Pure where possible so the parsers are
//! unit-testable without a journal.

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Debug = 0,
    Info = 1,
    Warn = 2,
    Error = 3,
}

impl Level {
    pub fn label(&self) -> &'static str {
        match self {
            Level::Debug => "Debug",
            Level::Info => "Info",
            Level::Warn => "Warning",
            Level::Error => "Error",
        }
    }
    /// syslog priority 0..7 -> level (0-3 err, 4 warn,
    /// 5-6 info, 7 debug).
    pub fn from_priority(p: i64) -> Level {
        match p {
            i64::MIN..=3 => Level::Error,
            4 => Level::Warn,
            5 | 6 => Level::Info,
            _ => Level::Debug,
        }
    }
    pub fn from_text(text: &str) -> Level {
        let t = text.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| t.contains(w));
        if has(&["error", "fatal", "panic", "critical", "failed", "failure", "segfault", "denied"]) {
            Level::Error
        } else if has(&["warn", "deprecated", "timeout", "retry", "unable"]) {
            Level::Warn
        } else if has(&["debug", "trace"]) {
            Level::Debug
        } else {
            Level::Info
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LogLine {
    pub time: String,
    pub level: Level,
    pub source: String,
    pub message: String,
    pub raw: String,
    /// Consecutive identical lines collapsed into this row
    /// (r300fix5: a crash-looping process flooded System Log
    /// with the same coredump line every second; one row
    /// with a ×N badge stays readable, count stays honest).
    pub repeat: usize,
}

/// One display line from a possibly-multiline journal
/// message: systemd-coredump MESSAGE carries a whole stack
/// trace; drawn raw into a 24 px row it stacked garbled
/// over neighbouring rows (owner photo). Flatten controls
/// to spaces, collapse blanks, cap length (the full text
/// stays in `raw` for export).
pub fn flatten_message(message: &str) -> String {
    let mut out = String::with_capacity(message.len().min(600));
    let mut last_space = true;
    for ch in message.chars() {
        if out.len() >= 600 {
            out.push('…');
            break;
        }
        if ch.is_control() || ch == ' ' {
            if !last_space {
                out.push(' ');
                last_space = true;
            }
        } else {
            out.push(ch);
            last_space = false;
        }
    }
    out.trim_end().to_string()
}

/// Seconds-of-day -> "HH:MM:SS".
pub fn fmt_hms(epoch_secs: i64) -> String {
    let s = epoch_secs.rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", s / 3600, (s % 3600) / 60, s % 60)
}

/// One `journalctl -o json` line. `tz_offset_secs` shifts
/// the UTC realtime stamp to local wall time.
pub fn parse_journal_json(line: &str, tz_offset_secs: i64) -> Option<LogLine> {
    let v: serde_json::Value = serde_json::from_str(line).ok()?;
    let message = match v.get("MESSAGE") {
        Some(serde_json::Value::String(s)) => s.clone(),
        // journald encodes non-UTF8 messages as byte arrays.
        Some(serde_json::Value::Array(a)) => {
            let bytes: Vec<u8> = a.iter().filter_map(|x| x.as_u64().map(|n| n as u8)).collect();
            String::from_utf8_lossy(&bytes).to_string()
        }
        _ => return None,
    };
    let priority = v
        .get("PRIORITY")
        .and_then(|x| x.as_str().and_then(|t| t.parse::<i64>().ok()).or_else(|| x.as_i64()))
        .unwrap_or(6);
    let source = ["_COMM", "SYSLOG_IDENTIFIER", "_SYSTEMD_UNIT", "_EXE"]
        .iter()
        .find_map(|k| v.get(k).and_then(|x| x.as_str()))
        .unwrap_or("system")
        .rsplit('/')
        .next()
        .unwrap_or("system")
        .to_string();
    let time = v
        .get("__REALTIME_TIMESTAMP")
        .and_then(|x| x.as_str().and_then(|t| t.parse::<i64>().ok()).or_else(|| x.as_i64()))
        .map(|us| fmt_hms(us / 1_000_000 + tz_offset_secs))
        .unwrap_or_default();
    Some(LogLine {
        time,
        level: Level::from_priority(priority),
        source,
        message: flatten_message(&message),
        raw: line.to_string(),
        repeat: 1,
    })
}

/// A plain log-file line: syslog ("Jan  2 18:33:59 host
/// app[1]: msg"), ISO ("2027-01-02T18:33:59 …"), kernel
/// ("[  123.456] msg") or bare text.
pub fn parse_plain_line(line: &str, fallback_source: &str) -> LogLine {
    let raw = line.trim_end().to_string();
    let mut time = String::new();
    let mut rest = raw.as_str();
    let bytes = raw.as_bytes();
    if raw.len() > 19 && bytes.get(4) == Some(&b'-') && bytes.get(7) == Some(&b'-') {
        // ISO date, then T/space, then HH:MM:SS.
        if let Some(t) = raw.get(11..19) {
            if t.as_bytes().get(2) == Some(&b':') {
                time = t.to_string();
                rest = raw[19..].trim_start_matches(['.', 'Z', ' ']);
                // Skip a fractional/zone tail up to a space.
                if rest.starts_with(|c: char| c.is_ascii_digit() || c == '+' || c == '-') {
                    if let Some(sp) = rest.find(' ') {
                        rest = rest[sp..].trim_start();
                    }
                }
            }
        }
    } else if raw.len() > 15
        && raw[..3].chars().all(|c| c.is_ascii_alphabetic())
        && raw.as_bytes().get(9) == Some(&b':')
        && raw.as_bytes().get(12) == Some(&b':')
    {
        // Syslog: "Jan  2 18:33:59 …"
        time = raw[7..15].to_string();
        rest = raw[15..].trim_start();
        // Drop the hostname token.
        if let Some(sp) = rest.find(' ') {
            rest = rest[sp..].trim_start();
        }
    } else if raw.starts_with('[') {
        if let Some(end) = raw.find(']') {
            time = raw[1..end].trim().to_string();
            rest = raw[end + 1..].trim_start();
        }
    }
    // "app[pid]: message" / "app: message" source split,
    // only when the head looks like an identifier.
    let (source, message) = match rest.split_once(": ") {
        Some((head, msg))
            if !head.is_empty()
                && head.len() <= 40
                && head.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '[' | ']' | '/' | ' ')) =>
        {
            let src = head.split('[').next().unwrap_or(head).trim().to_string();
            (src, msg.to_string())
        }
        _ => (fallback_source.to_string(), rest.to_string()),
    };
    LogLine {
        level: Level::from_text(&message),
        time,
        source,
        message: flatten_message(&message),
        raw,
        repeat: 1,
    }
}

pub fn matches(line: &LogLine, query: &str, min_level: Level) -> bool {
    if line.level < min_level {
        return false;
    }
    let q = query.trim().to_ascii_lowercase();
    q.is_empty()
        || line.message.to_ascii_lowercase().contains(&q)
        || line.source.to_ascii_lowercase().contains(&q)
}

pub fn export_text(lines: &[LogLine]) -> String {
    let mut out = String::new();
    for l in lines {
        out.push_str(&format!(
            "{} {:<7} {}: {}{}\n",
            if l.time.is_empty() { "--:--:--" } else { &l.time },
            l.level.label(),
            l.source,
            l.message,
            if l.repeat > 1 { format!(" (×{})", l.repeat) } else { String::new() }
        ));
    }
    out
}

/// Last `max_lines` lines of a file, reading at most
/// `max_bytes` from the end (logs can be gigabytes).
pub fn tail_file(path: &std::path::Path, max_lines: usize, max_bytes: u64) -> Result<Vec<String>, String> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path)
        .map_err(|e| format!("Cannot open {}: {}", path.display(), e))?;
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(max_bytes);
    f.seek(SeekFrom::Start(start)).map_err(|e| e.to_string())?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = text.lines().map(|l| l.to_string()).collect();
    if start > 0 && !lines.is_empty() {
        lines.remove(0); // partial first line
    }
    if lines.len() > max_lines {
        lines.drain(..lines.len() - max_lines);
    }
    Ok(lines)
}

/// Incremental file tail: returns lines appended since
/// `offset`, handling truncation/rotation (size shrinks)
/// and a trailing partial line (held back until complete).
pub fn poll_file(path: &std::path::Path, offset: &mut u64) -> Vec<String> {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len < *offset {
        *offset = 0; // rotated/truncated
    }
    if len == *offset {
        return Vec::new();
    }
    if f.seek(SeekFrom::Start(*offset)).is_err() {
        return Vec::new();
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&buf);
    match text.rfind('\n') {
        Some(last) => {
            *offset += (last + 1) as u64;
            text[..last].lines().map(|l| l.to_string()).collect()
        }
        None => Vec::new(), // no complete line yet
    }
}

/// (pid, comm) for running processes, sorted by comm —
/// the process-stream picker. Reads /proc.
pub fn list_processes() -> Vec<(i32, String)> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir("/proc") {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if let Ok(pid) = name.parse::<i32>() {
                if let Ok(comm) = std::fs::read_to_string(e.path().join("comm")) {
                    out.push((pid, comm.trim().to_string()));
                }
            }
        }
    }
    out.sort_by(|a, b| a.1.to_ascii_lowercase().cmp(&b.1.to_ascii_lowercase()).then(a.0.cmp(&b.0)));
    out
}

/// Log files under a directory (usually /var/log): regular
/// files, newest first, with readability. Compressed
/// rotations are skipped — Console shows live logs.
pub fn list_log_files(dir: &std::path::Path) -> Vec<(std::path::PathBuf, bool)> {
    let mut out: Vec<(std::path::PathBuf, bool, std::time::SystemTime)> = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir) {
        for e in rd.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if name.ends_with(".gz") || name.ends_with(".xz") || name.ends_with(".zst")
                || name.ends_with(".1") || name.contains(".log.") {
                continue;
            }
            if let Ok(md) = e.metadata() {
                if md.is_file() {
                    let readable = std::fs::File::open(&p).is_ok();
                    out.push((p, readable, md.modified().unwrap_or(std::time::SystemTime::UNIX_EPOCH)));
                }
            }
        }
    }
    out.sort_by(|a, b| b.2.cmp(&a.2));
    out.into_iter().map(|(p, r, _)| (p, r)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_json_parsing() {
        let l = parse_journal_json(
            r#"{"MESSAGE":"Started Daily apt download activities.","PRIORITY":"6","_COMM":"systemd","__REALTIME_TIMESTAMP":"1767371639000000"}"#,
            0,
        )
        .unwrap();
        assert_eq!(l.level, Level::Info);
        assert_eq!(l.source, "systemd");
        assert!(l.message.starts_with("Started"));
        assert_eq!(l.time.len(), 8);
        let err = parse_journal_json(
            r#"{"MESSAGE":"Failed to start foo.service","PRIORITY":"3","SYSLOG_IDENTIFIER":"systemd"}"#,
            0,
        )
        .unwrap();
        assert_eq!(err.level, Level::Error);
        // Byte-array message (non-UTF8 journal entry).
        let bytes = parse_journal_json(r#"{"MESSAGE":[104,105],"PRIORITY":"7"}"#, 0).unwrap();
        assert_eq!(bytes.message, "hi");
        assert_eq!(bytes.level, Level::Debug);
        assert!(parse_journal_json("not json", 0).is_none());
        assert!(parse_journal_json(r#"{"PRIORITY":"6"}"#, 0).is_none());
        assert_eq!(fmt_hms(0), "00:00:00");
        assert_eq!(fmt_hms(86_399), "23:59:59");
        assert_eq!(fmt_hms(-1), "23:59:59");
    }

    #[test]
    fn multiline_journal_message_flattens() {
        // Owner Console photo: coredump stack trace stacked
        // garbled over neighbouring rows.
        let l = parse_journal_json(
            r#"{"MESSAGE":"Process 42 (wmctrl) dumped core.\nStack trace:\n#0 libc\n#1 main","PRIORITY":"3","_COMM":"systemd-coredump"}"#,
            0,
        )
        .unwrap();
        assert!(!l.message.contains('\n'), "message must be one line: {:?}", l.message);
        assert!(l.message.starts_with("Process 42 (wmctrl) dumped core. Stack trace:"));
        assert_eq!(flatten_message("a\t\tb\r\n\n c  "), "a b c");
        assert!(flatten_message(&"x".repeat(5000)).chars().count() <= 601);
    }

    #[test]
    fn plain_line_parsing() {
        let l = parse_plain_line("Jan  2 18:33:59 myhost sshd[1234]: Accepted publickey for demo", "auth.log");
        assert_eq!(l.time, "18:33:59");
        assert_eq!(l.source, "sshd");
        assert!(l.message.starts_with("Accepted"));
        let iso = parse_plain_line("2027-01-02T18:33:59.123+05:00 app: warning: disk almost full", "x");
        assert_eq!(iso.time, "18:33:59");
        assert_eq!(iso.level, Level::Warn);
        let kern = parse_plain_line("[  123.456789] EXT4-fs error (device sda1): failed", "kern.log");
        assert_eq!(kern.level, Level::Error);
        let bare = parse_plain_line("just a message", "app.log");
        assert_eq!(bare.source, "app.log");
        assert_eq!(bare.level, Level::Info);
    }

    #[test]
    fn filtering_and_export() {
        let lines = vec![
            parse_plain_line("app: all good", "x"),
            parse_plain_line("app: error: boom", "x"),
            parse_plain_line("other: warning: slow", "x"),
        ];
        assert_eq!(lines.iter().filter(|l| matches(l, "", Level::Debug)).count(), 3);
        assert_eq!(lines.iter().filter(|l| matches(l, "", Level::Warn)).count(), 2);
        assert_eq!(lines.iter().filter(|l| matches(l, "BOOM", Level::Debug)).count(), 1);
        assert_eq!(lines.iter().filter(|l| matches(l, "other", Level::Debug)).count(), 1);
        let text = export_text(&lines);
        assert!(text.contains("Error"));
        assert_eq!(text.lines().count(), 3);
    }

    #[test]
    fn tail_and_poll() {
        let dir = std::env::temp_dir().join(format!("markhor-console-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("app.log");
        std::fs::write(&p, "one\ntwo\nthree\n").unwrap();
        assert_eq!(tail_file(&p, 2, 1 << 20).unwrap(), vec!["two", "three"]);
        let mut offset = std::fs::metadata(&p).unwrap().len();
        assert!(poll_file(&p, &mut offset).is_empty());
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().append(true).open(&p).unwrap();
        writeln!(f, "four").unwrap();
        write!(f, "partial").unwrap();
        drop(f);
        assert_eq!(poll_file(&p, &mut offset), vec!["four"]);
        // Truncation resets.
        std::fs::write(&p, "new\n").unwrap();
        assert_eq!(poll_file(&p, &mut offset), vec!["new"]);
        assert!(tail_file(&dir.join("missing.log"), 10, 1024).is_err());
        let procs = list_processes();
        assert!(procs.iter().any(|(pid, _)| *pid == std::process::id() as i32));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
