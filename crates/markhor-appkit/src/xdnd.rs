// SPDX-License-Identifier: GPL-3.0-or-later
//! XDND (X Drag and Drop) protocol v5 support (v0.0.21): the
//! shared atoms, ClientMessage constructors, target discovery
//! and the pure payload helpers (text/uri-list,
//! x-special/gnome-copied-files, text/plain path lists) that
//! markhor-files uses for cross-window file drags. The state
//! machines (source drag, target hover/drop) live in the host
//! app, which owns the event loop; everything here is either
//! pure or a single X request, mirroring clipboard.rs.
//!
//! Protocol summary (freedesktop XDND spec v5):
//! - A drop target advertises `XdndAware = 5` on its window.
//! - The source finds the aware window under the pointer
//!   (walking the query_pointer child chain, so WM frames in
//!   between are transparent), then sends XdndEnter (offered
//!   types), XdndPosition (root coords + proposed action) as
//!   the pointer moves, and XdndLeave / XdndDrop at the end.
//! - The target answers XdndStatus (accept? + negotiated
//!   action); on XdndDrop it converts the `XdndSelection`
//!   selection to one of the offered types, performs the
//!   transfer, and answers XdndFinished (success + the action
//!   actually performed).
//! - MOVE convention: the target COPIES the data; the source
//!   deletes the originals only after XdndFinished reports
//!   success with the move action. A target that performed a
//!   copy (or a no-op) must report copy, never move, or the
//!   source would delete the only copy.

use std::path::{Path, PathBuf};

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::wrapper::ConnectionExt as _;

type Conn = markhor_x11::Conn;

/// The XDND protocol version this implementation speaks.
pub const XDND_VERSION: u32 = 5;

/// A negotiated/proposed XDND action (XdndAction* atoms).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Copy,
    Move,
    Link,
    Ask,
    Private,
}

impl Action {
    pub fn name(self) -> &'static str {
        match self {
            Action::Copy => "copy",
            Action::Move => "move",
            Action::Link => "link",
            Action::Ask => "ask",
            Action::Private => "private",
        }
    }
    pub fn is_copy(self) -> bool {
        self == Action::Copy
    }
}

/// The action a cross-window drag proposes for a modifier
/// state mask (X11 state bits: Ctrl=4, Mod1/Alt=8,
/// Mod4/Super=64). Minder analogue: a plain cross-window drag
/// copies (Minder copies between volumes/windows by default
/// here), holding Cmd moves — Cmd is Super on Markhor, and
/// Ctrl is accepted as the same chord everywhere else in
/// Files, so either proposes MOVE. Alt/Option is the explicit
/// copy modifier (as it already is for intra-window drags)
/// and wins if both are held.
pub fn action_from_modifiers(state: u16) -> Action {
    if state & 8 != 0 {
        Action::Copy // Alt/Option: explicit copy
    } else if state & 4 != 0 || state & 64 != 0 {
        Action::Move // Ctrl or Super (Cmd): move
    } else {
        Action::Copy // cross-window default
    }
}

/// The action a drag over the DESKTOP background proposes
/// (v0.0.32): the desktop is a same-volume Minder destination,
/// so a plain drag MOVES into ~/Desktop and Alt/Option copies
/// (intra-window semantics), unlike the cross-window copy
/// default above. Ctrl/Super also moves.
pub fn action_for_desktop(state: u16) -> Action {
    if state & 8 != 0 {
        Action::Copy // Alt/Option: explicit copy
    } else {
        Action::Move
    }
}

/// Target-side negotiation: honour a proposed move (the source
/// will delete originals after Finished), and answer copy for
/// everything else (copy/link/ask/private/no proposal) — a
/// file manager can always copy files, and reporting copy
/// keeps the source from deleting anything.
pub fn negotiate(proposed: Option<Action>) -> Action {
    match proposed {
        Some(Action::Move) => Action::Move,
        _ => Action::Copy,
    }
}

// --- Payload helpers (pure, unit-tested) ---------------------------

fn pct_encode_byte(b: u8, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push('%');
    out.push(HEX[(b >> 4) as usize] as char);
    out.push(HEX[(b & 0xf) as usize] as char);
}

/// Bytes allowed literally in a file:// URI path: RFC 3986
/// pchar (unreserved / sub-delims / ":" / "@") plus "/".
/// Everything else (space, '#', '?', '%', controls, non-ASCII
/// UTF-8 bytes, ...) is percent-encoded.
fn uri_byte_literal(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'-' | b'.' | b'_' | b'~' | b'/' | b':' | b'@' | b'!' | b'$' | b'&' | b'\''
                | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'='
        )
}

/// `file://` URI for an absolute path, percent-encoded.
/// Relative paths are made absolute against "/"-joining only
/// in the sense that a leading "/" is added if missing —
/// callers pass absolute paths (Files always does).
pub fn uri_encode_path(path: &Path) -> String {
    use std::os::unix::ffi::OsStrExt as _;
    let bytes = path.as_os_str().as_bytes();
    let mut out = String::from("file://");
    if !bytes.starts_with(b"/") {
        out.push('/');
    }
    for &b in bytes {
        if uri_byte_literal(b) {
            out.push(b as char);
        } else {
            pct_encode_byte(b, &mut out);
        }
    }
    out
}

fn pct_decode(s: &str) -> Option<Vec<u8>> {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hi = char::from(*bytes.get(i + 1)?).to_digit(16)?;
            let lo = char::from(*bytes.get(i + 2)?).to_digit(16)?;
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            // '+' is a literal plus in a URI path, not a space.
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(out)
}

/// Parse one `file://` URI back to a local path. Accepts an
/// empty or `localhost` host (and the `file:/path` short
/// form); a URI naming another host is not a local file and
/// is rejected. Malformed percent-escapes reject the URI.
pub fn uri_decode_to_path(uri: &str) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt as _;
    let uri = uri.trim();
    let rest = uri.strip_prefix("file://").or_else(|| uri.strip_prefix("file:"))?;
    let path_part = if rest.starts_with('/') {
        rest
    } else {
        // host/path form: only localhost is local.
        let (host, tail) = rest.split_once('/')?;
        if !host.is_empty() && !host.eq_ignore_ascii_case("localhost") {
            return None;
        }
        // Re-attach the leading slash split_once consumed.
        return pct_decode(&format!("/{}", tail))
            .map(|b| PathBuf::from(std::ffi::OsStr::from_bytes(&b)));
    };
    // A fragment/query is not part of the path; sources that
    // percent-encode correctly never send raw '#'/'?' here.
    let path_part = path_part.split(['#', '?']).next().unwrap_or(path_part);
    pct_decode(path_part).map(|b| PathBuf::from(std::ffi::OsStr::from_bytes(&b)))
}

/// text/uri-list payload: one URI per line, CRLF line endings
/// (RFC 2483), trailing CRLF included.
pub fn format_uri_list(paths: &[PathBuf]) -> String {
    let mut out = String::new();
    for p in paths {
        out.push_str(&uri_encode_path(p));
        out.push_str("\r\n");
    }
    out
}

/// Parse a text/uri-list payload. Comment lines ('#') and
/// blank lines are ignored; non-file URIs are skipped. A bare
/// absolute path line is also accepted (some sources send
/// plain paths under a uri-list type; accepting them is
/// harmless for a local file manager).
pub fn parse_uri_list(text: &str) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(p) = uri_decode_to_path(line) {
            out.push(p);
        } else if line.starts_with('/') {
            out.push(PathBuf::from(line));
        }
    }
    out
}

/// x-special/gnome-copied-files payload: "copy" or "cut" on
/// the first line, then one file:// URI per line (LF).
pub fn format_gnome(cut: bool, paths: &[PathBuf]) -> String {
    let mut out = String::from(if cut { "cut\n" } else { "copy\n" });
    for p in paths {
        out.push_str(&uri_encode_path(p));
        out.push('\n');
    }
    out
}

/// Parse x-special/gnome-copied-files: (cut, paths).
pub fn parse_gnome(text: &str) -> Option<(bool, Vec<PathBuf>)> {
    let mut lines = text.lines();
    let cut = match lines.next()?.trim() {
        "copy" => false,
        "cut" => true,
        _ => return None,
    };
    let rest: Vec<&str> = lines.collect();
    Some((cut, parse_uri_list(&rest.join("\n"))))
}

/// text/plain payload: one absolute path per line.
pub fn format_plain(paths: &[PathBuf]) -> String {
    let mut out = String::new();
    for p in paths {
        out.push_str(&p.to_string_lossy());
        out.push('\n');
    }
    out
}

// --- INCR incremental transfer (v0.0.35) ---------------------------
//
// ICCCM INCR: a selection payload too large for one property is
// transferred in chunks. The owner first sets the requestor's
// property to type INCR (format 32, value = lower-bound size)
// and sends SelectionNotify; the requestor deletes that
// property to signal readiness, the owner then sets one chunk
// (type = the requested target, format 8), the requestor reads
// AND deletes it, and so on until a zero-length chunk ends the
// transfer. Both directions are implemented: Files/desktop as
// target (receiver below) and Files as source (sender below).

/// Payloads larger than this are served via INCR instead of a
/// single property (well under typical X max-request limits).
pub const INCR_THRESHOLD: usize = 64 * 1024;
/// One INCR chunk.
pub const INCR_CHUNK: usize = 32 * 1024;
/// Hard cap on an assembled INCR payload: a uri-list beyond
/// this is refused, never buffered without bound.
pub const INCR_MAX: usize = 16 * 1024 * 1024;

pub fn needs_incr(len: usize) -> bool {
    len > INCR_THRESHOLD
}

/// Target-side INCR receiver: feed chunks as they arrive; a
/// zero-length chunk completes the transfer.
#[derive(Debug, Default)]
pub struct IncrReceiver {
    buf: Vec<u8>,
    pub chunks: usize,
}

impl IncrReceiver {
    pub fn new() -> Self {
        Self::default()
    }
    /// Returns Ok(Some(bytes)) on the terminating empty chunk,
    /// Ok(None) while more chunks are expected, Err when the
    /// assembled payload would exceed INCR_MAX.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Option<Vec<u8>>, String> {
        if chunk.is_empty() {
            return Ok(Some(std::mem::take(&mut self.buf)));
        }
        if self.buf.len() + chunk.len() > INCR_MAX {
            return Err(format!("INCR payload exceeds {} bytes", INCR_MAX));
        }
        self.buf.extend_from_slice(chunk);
        self.chunks += 1;
        Ok(None)
    }
    pub fn len(&self) -> usize {
        self.buf.len()
    }
}

/// Source-side INCR sender: yields successive chunks, then one
/// terminating empty chunk, then None.
#[derive(Debug)]
pub struct IncrSender {
    data: Vec<u8>,
    offset: usize,
    sent_empty: bool,
    pub chunks: usize,
}

impl IncrSender {
    pub fn new(data: Vec<u8>) -> Self {
        Self { data, offset: 0, sent_empty: false, chunks: 0 }
    }
    pub fn total(&self) -> usize {
        self.data.len()
    }
    pub fn next_chunk(&mut self) -> Option<Vec<u8>> {
        if self.offset < self.data.len() {
            let end = (self.offset + INCR_CHUNK).min(self.data.len());
            let chunk = self.data[self.offset..end].to_vec();
            self.offset = end;
            self.chunks += 1;
            Some(chunk)
        } else if !self.sent_empty {
            self.sent_empty = true;
            Some(Vec::new())
        } else {
            None
        }
    }
    pub fn done(&self) -> bool {
        self.sent_empty
    }
}

// --- Atoms ----------------------------------------------------------

/// Every atom the XDND exchange needs, interned once.
#[derive(Clone, Copy, Debug)]
pub struct Atoms {
    pub aware: Atom,
    pub enter: Atom,
    pub position: Atom,
    pub status: Atom,
    pub leave: Atom,
    pub drop: Atom,
    pub finished: Atom,
    pub selection: Atom,
    pub type_list: Atom,
    pub action_copy: Atom,
    pub action_move: Atom,
    pub action_link: Atom,
    pub action_ask: Atom,
    pub action_private: Atom,
    pub uri_list: Atom,
    pub gnome_copied_files: Atom,
    pub text_plain_utf8: Atom,
    pub text_plain: Atom,
    pub utf8_string: Atom,
    pub targets: Atom,
    pub incr: Atom,
    pub net_wm_window_type: Atom,
    pub net_wm_window_type_desktop: Atom,
}

fn intern(conn: &Conn, name: &[u8]) -> Atom {
    conn.intern_atom(false, name)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| r.atom)
        .unwrap_or(0)
}

impl Atoms {
    pub fn load(conn: &Conn) -> Atoms {
        Atoms {
            aware: intern(conn, b"XdndAware"),
            enter: intern(conn, b"XdndEnter"),
            position: intern(conn, b"XdndPosition"),
            status: intern(conn, b"XdndStatus"),
            leave: intern(conn, b"XdndLeave"),
            drop: intern(conn, b"XdndDrop"),
            finished: intern(conn, b"XdndFinished"),
            selection: intern(conn, b"XdndSelection"),
            type_list: intern(conn, b"XdndTypeList"),
            action_copy: intern(conn, b"XdndActionCopy"),
            action_move: intern(conn, b"XdndActionMove"),
            action_link: intern(conn, b"XdndActionLink"),
            action_ask: intern(conn, b"XdndActionAsk"),
            action_private: intern(conn, b"XdndActionPrivate"),
            uri_list: intern(conn, b"text/uri-list"),
            gnome_copied_files: intern(conn, b"x-special/gnome-copied-files"),
            text_plain_utf8: intern(conn, b"text/plain;charset=utf-8"),
            text_plain: intern(conn, b"text/plain"),
            utf8_string: intern(conn, b"UTF8_STRING"),
            targets: intern(conn, b"TARGETS"),
            incr: intern(conn, b"INCR"),
            net_wm_window_type: intern(conn, b"_NET_WM_WINDOW_TYPE"),
            net_wm_window_type_desktop: intern(conn, b"_NET_WM_WINDOW_TYPE_DESKTOP"),
        }
    }

    pub fn action_atom(&self, action: Action) -> Atom {
        match action {
            Action::Copy => self.action_copy,
            Action::Move => self.action_move,
            Action::Link => self.action_link,
            Action::Ask => self.action_ask,
            Action::Private => self.action_private,
        }
    }

    pub fn action_of(&self, atom: Atom) -> Option<Action> {
        if atom == 0 {
            None
        } else if atom == self.action_copy {
            Some(Action::Copy)
        } else if atom == self.action_move {
            Some(Action::Move)
        } else if atom == self.action_link {
            Some(Action::Link)
        } else if atom == self.action_ask {
            Some(Action::Ask)
        } else if atom == self.action_private {
            Some(Action::Private)
        } else {
            None
        }
    }

    /// Types offered as a drag source, most-preferred first.
    /// Exactly three, so they fit in the XdndEnter message
    /// itself and no XdndTypeList property is needed.
    pub fn offered_types(&self) -> [Atom; 3] {
        [self.uri_list, self.gnome_copied_files, self.text_plain_utf8]
    }

    /// Can we consume this type as a drop target?
    pub fn is_supported_type(&self, atom: Atom) -> bool {
        atom != 0 && (atom == self.uri_list || atom == self.gnome_copied_files)
    }

    /// The type to request on drop: text/uri-list first,
    /// x-special/gnome-copied-files second.
    pub fn choose_type(&self, offered: &[Atom]) -> Option<Atom> {
        if offered.contains(&self.uri_list) {
            Some(self.uri_list)
        } else if offered.contains(&self.gnome_copied_files) {
            Some(self.gnome_copied_files)
        } else {
            None
        }
    }

    /// Short name for markers/logs.
    pub fn type_name(&self, atom: Atom) -> &'static str {
        if atom == self.uri_list {
            "text/uri-list"
        } else if atom == self.gnome_copied_files {
            "x-special/gnome-copied-files"
        } else if atom == self.text_plain_utf8 {
            "text/plain;charset=utf-8"
        } else if atom == self.text_plain {
            "text/plain"
        } else {
            "other"
        }
    }
}

// --- X requests -----------------------------------------------------

/// Advertise this window as an XDND v5 drop target. The
/// property type is ATOM per the spec, format 32, value the
/// protocol version.
pub fn set_aware(conn: &Conn, win: Window, atoms: &Atoms) {
    let _ = conn.change_property32(
        PropMode::REPLACE,
        win,
        atoms.aware,
        AtomEnum::ATOM,
        &[XDND_VERSION],
    );
    let _ = conn.flush();
}

/// The XdndAware version a window advertises, if any.
pub fn aware_version(conn: &Conn, win: Window, atoms: &Atoms) -> Option<u32> {
    if win == 0 {
        return None;
    }
    let reply = conn
        .get_property(false, win, atoms.aware, AtomEnum::ANY, 0, 4)
        .ok()?
        .reply()
        .ok()?;
    if reply.format != 32 {
        return None;
    }
    let version = reply.value32()?.next();
    version.filter(|v| *v >= 1)
}

/// Find the XdndAware window under the pointer. Walks the
/// query_pointer child chain from the root (WM frame -> client
/// -> subwindow ...), then searches it deepest-first so an
/// aware subwindow wins over its aware ancestor. `own` is the
/// dragging app's own window: if the pointer is over it (or a
/// descendant), there is no external target — intra-window
/// drag logic owns that case. `ignore` (the drag ghost) is
/// skipped if it somehow appears in the chain; the ghost also
/// has an empty input shape, so it normally never does.
pub fn find_target(
    conn: &Conn,
    root: Window,
    own: Window,
    ignore: Option<Window>,
    atoms: &Atoms,
) -> Option<(Window, u32)> {
    let mut chain: Vec<Window> = Vec::new();
    let mut cur = conn.query_pointer(root).ok()?.reply().ok()?.child;
    while cur != 0 && chain.len() < 16 {
        chain.push(cur);
        let next = conn.query_pointer(cur).ok()?.reply().ok()?.child;
        if next == 0 || next == cur {
            break;
        }
        cur = next;
    }
    if chain.contains(&own) {
        return None;
    }
    for &win in chain.iter().rev() {
        if Some(win) == ignore {
            continue;
        }
        if let Some(version) = aware_version(conn, win, atoms) {
            return Some((win, version.min(XDND_VERSION)));
        }
    }
    // v0.0.32 desktop drop target: the pointer directly over
    // the root window (empty child chain — no panel, Dock,
    // widget or app window under it) means the desktop
    // background itself. markhor-wm advertises XdndAware on the
    // root, so the desktop is the target; a non-aware window
    // under the pointer (panel/Dock) still rejects, because
    // the chain is non-empty there.
    if chain.is_empty() {
        if let Some(version) = aware_version(conn, root, atoms) {
            return Some((root, version.min(XDND_VERSION)));
        }
    }
    None
}

// --- Desktop transfer (v0.0.32) ------------------------------------
//
// The WM's desktop drop target copies `paths` into ~/Desktop
// and reports the performed action; per the XDND convention a
// reported MOVE makes the source delete the originals, so the
// net effect is a move (same- or cross-filesystem) while the
// data is never deleted before the copy lands.

/// A name that does not collide in `dir`: "x", "x copy",
/// "x copy 2", ... (Minder's duplicate naming).
pub fn unique_name(dir: &Path, name: &str) -> String {
    if !dir.join(name).exists() && !dir.join(name).is_symlink() {
        return name.to_string();
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
        _ => (name.to_string(), String::new()),
    };
    let mut n = 1;
    loop {
        let cand = if n == 1 {
            format!("{} copy{}", stem, ext)
        } else {
            format!("{} copy {}{}", stem, n, ext)
        };
        if !dir.join(&cand).exists() && !dir.join(&cand).is_symlink() {
            return cand;
        }
        n += 1;
    }
}

/// Recursive copy (files, directories, symlinks recreated as
/// links rather than followed).
pub fn copy_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    let md = std::fs::symlink_metadata(src)?;
    if md.file_type().is_symlink() {
        let target = std::fs::read_link(src)?;
        std::os::unix::fs::symlink(&target, dst)
    } else if md.is_dir() {
        std::fs::create_dir_all(dst)?;
        for e in std::fs::read_dir(src)?.flatten() {
            copy_recursive(&e.path(), &dst.join(e.file_name()))?;
        }
        Ok(())
    } else {
        std::fs::copy(src, dst).map(|_| ())
    }
}

/// Copy `paths` into `dest` for a desktop drop. Returns
/// (success, action performed, items transferred).
///
/// Semantics: an item already in `dest` under a MOVE is a
/// no-op and forces the performed action to Copy (reporting
/// move would make the source delete the only copy); under a
/// COPY (Alt-drag) it duplicates with keep-both naming, as
/// Minder does within one folder. A folder dropped into
/// itself/descendant refuses the whole drop. Collisions keep
/// both. Partial copy failures report failure with the items
/// that did land counted; the performed action is then Copy
/// so no original is deleted on a partial transfer.
pub fn transfer_to_dir(paths: Vec<PathBuf>, dest: &Path, action: Action) -> (bool, Action, usize) {
    let paths: Vec<PathBuf> = dedupe_paths(paths
        .into_iter()
        .filter(|p| p.exists() || p.is_symlink())
        .collect());
    if paths.is_empty() || !dest.is_dir() {
        return (false, Action::Copy, 0);
    }
    for src in &paths {
        if dest == src || (src.is_dir() && !src.is_symlink() && is_within(src, dest)) {
            return (false, Action::Copy, 0);
        }
    }
    let already: Vec<bool> = paths.iter().map(|p| p.parent() == Some(dest)).collect();
    if action == Action::Move && already.iter().all(|a| *a) {
        return (true, Action::Copy, 0);
    }
    let mut done = 0usize;
    let mut failed = false;
    for (src, is_already) in paths.iter().zip(already.iter()) {
        if *is_already && action == Action::Move {
            continue;
        }
        let name = src
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.is_empty() {
            failed = true;
            continue;
        }
        let target = dest.join(unique_name(dest, &name));
        match copy_recursive(src, &target) {
            Ok(()) => done += 1,
            Err(_) => failed = true,
        }
    }
    if done == 0 {
        return (false, Action::Copy, 0);
    }
    let performed = if failed || (action == Action::Move && already.iter().any(|a| *a)) {
        Action::Copy
    } else {
        action
    };
    (!failed, performed, done)
}

/// Is `win` a desktop-type window (_NET_WM_WINDOW_TYPE
/// contains _NET_WM_WINDOW_TYPE_DESKTOP)? The markhor-wm desktop
/// drop window is one; Files uses this to propose desktop
/// (move/Alt-copy) semantics instead of cross-window ones.
pub fn is_desktop_window(conn: &Conn, win: Window, atoms: &Atoms) -> bool {
    if win == 0 {
        return false;
    }
    conn.get_property(false, win, atoms.net_wm_window_type, AtomEnum::ANY, 0, 16)
        .ok()
        .and_then(|c| c.reply().ok())
        .and_then(|r| r.value32().map(|v| v.collect::<Vec<u32>>()))
        .map(|types| types.contains(&atoms.net_wm_window_type_desktop))
        .unwrap_or(false)
}

/// Send one XDND ClientMessage (format 32) to `dest`.
pub fn send_message(conn: &Conn, dest: Window, type_atom: Atom, data: [u32; 5]) {
    if dest == 0 || type_atom == 0 {
        return;
    }
    let event = ClientMessageEvent {
        response_type: CLIENT_MESSAGE_EVENT,
        format: 32,
        sequence: 0,
        window: dest,
        type_: type_atom,
        data: ClientMessageData::from(data),
    };
    let _ = conn.send_event(false, dest, EventMask::NO_EVENT, event);
    let _ = conn.flush();
}

/// XdndEnter: source window, version in the top byte of
/// data[1] (bit 0 = "more than 3 types, see XdndTypeList" —
/// we offer exactly 3, so it stays clear), then the types.
pub fn send_enter(conn: &Conn, atoms: &Atoms, source: Window, target: Window, version: u32) {
    let types = atoms.offered_types();
    send_message(
        conn,
        target,
        atoms.enter,
        [source, version.min(XDND_VERSION) << 24, types[0], types[1], types[2]],
    );
}

/// XdndPosition: root coordinates packed (x<<16)|y, the event
/// timestamp, and the proposed action.
pub fn send_position(
    conn: &Conn,
    atoms: &Atoms,
    source: Window,
    target: Window,
    root_x: i32,
    root_y: i32,
    time: u32,
    proposed: Action,
) {
    let packed = (((root_x as u32) & 0xffff) << 16) | ((root_y as u32) & 0xffff);
    send_message(
        conn,
        target,
        atoms.position,
        [source, 0, packed, time, atoms.action_atom(proposed)],
    );
}

/// XdndStatus (target -> source): accept flag (bit 0) plus
/// "send me position messages" (bit 1, so the source keeps
/// reporting motion instead of waiting for the pointer to
/// leave the rectangle), an empty rectangle, and the
/// negotiated action (0 when rejecting).
pub fn send_status(
    conn: &Conn,
    atoms: &Atoms,
    target: Window,
    source: Window,
    accept: bool,
    action: Action,
) {
    let flags = if accept { 0b11 } else { 0b10 };
    send_message(
        conn,
        source,
        atoms.status,
        [
            target,
            flags,
            0,
            0,
            if accept { atoms.action_atom(action) } else { 0 },
        ],
    );
}

pub fn send_leave(conn: &Conn, atoms: &Atoms, source: Window, target: Window) {
    send_message(conn, target, atoms.leave, [source, 0, 0, 0, 0]);
}

/// XdndDrop: source window + the release timestamp (the
/// target uses it for the XdndSelection conversion).
pub fn send_drop(conn: &Conn, atoms: &Atoms, source: Window, target: Window, time: u32) {
    send_message(conn, target, atoms.drop, [source, 0, time, 0, 0]);
}

/// XdndFinished (target -> source): success flag + the action
/// actually performed (v5; sent as 0 to older sources, which
/// assume the negotiated action).
pub fn send_finished(
    conn: &Conn,
    atoms: &Atoms,
    target: Window,
    source: Window,
    version: u32,
    success: bool,
    performed: Action,
) {
    send_message(
        conn,
        source,
        atoms.finished,
        [
            target,
            success as u32,
            if version >= 5 { atoms.action_atom(performed) } else { 0 },
            0,
            0,
        ],
    );
}

/// The offered types from an XdndEnter message: the three in
/// the message, or the source's XdndTypeList property when
/// the "more than 3" flag is set.
pub fn enter_types(conn: &Conn, atoms: &Atoms, source: Window, data: &[u32; 5]) -> Vec<Atom> {
    if data[1] & 1 != 0 {
        if let Ok(cookie) = conn.get_property(false, source, atoms.type_list, AtomEnum::ANY, 0, 1024)
        {
            if let Ok(reply) = cookie.reply() {
                if let Some(values) = reply.value32() {
                    let types: Vec<Atom> = values.filter(|a| *a != 0).collect();
                    if !types.is_empty() {
                        return types;
                    }
                }
            }
        }
    }
    data[2..5].iter().copied().filter(|a| *a != 0).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uri_roundtrip_plain_and_special() {
        for p in [
            "/home/user/Documents/report.txt",
            "/home/user/My Files/a b#c?.txt",
            "/tmp/100% done/+plus&semi;colon.txt",
            "/tmp/ünïcode/文件.txt",
            "/",
        ] {
            let uri = uri_encode_path(Path::new(p));
            assert!(uri.starts_with("file:///"), "{}", uri);
            assert!(!uri.contains(' '), "{}", uri);
            assert_eq!(uri_decode_to_path(&uri), Some(PathBuf::from(p)), "{}", uri);
        }
        assert_eq!(
            uri_encode_path(Path::new("/tmp/a b.txt")),
            "file:///tmp/a%20b.txt"
        );
    }

    #[test]
    fn uri_decode_hosts_and_malformed() {
        assert_eq!(
            uri_decode_to_path("file://localhost/tmp/x.txt"),
            Some(PathBuf::from("/tmp/x.txt"))
        );
        assert_eq!(uri_decode_to_path("file:/tmp/x.txt"), Some(PathBuf::from("/tmp/x.txt")));
        assert_eq!(uri_decode_to_path("file://otherhost/tmp/x.txt"), None);
        assert_eq!(uri_decode_to_path("https://example.com/x"), None);
        assert_eq!(uri_decode_to_path("file:///tmp/%zz.txt"), None);
        assert_eq!(uri_decode_to_path("file:///tmp/%2.txt"), None);
        // '+' stays a plus, it is not a space in a URI path.
        assert_eq!(
            uri_decode_to_path("file:///tmp/a+b.txt"),
            Some(PathBuf::from("/tmp/a+b.txt"))
        );
    }

    #[test]
    fn uri_list_format_and_parse() {
        let paths = vec![PathBuf::from("/tmp/a b.txt"), PathBuf::from("/tmp/c.txt")];
        let text = format_uri_list(&paths);
        assert_eq!(text, "file:///tmp/a%20b.txt\r\nfile:///tmp/c.txt\r\n");
        assert_eq!(parse_uri_list(&text), paths);
        // Comments, blanks, foreign schemes and LF-only endings.
        let mixed = "# comment\r\n\r\nfile:///tmp/c.txt\nhttps://x/y\n/tmp/plain.txt\n";
        assert_eq!(
            parse_uri_list(mixed),
            vec![PathBuf::from("/tmp/c.txt"), PathBuf::from("/tmp/plain.txt")]
        );
        assert!(parse_uri_list("").is_empty());
    }

    #[test]
    fn gnome_format_and_parse() {
        let paths = vec![PathBuf::from("/tmp/a.txt")];
        assert_eq!(format_gnome(false, &paths), "copy\nfile:///tmp/a.txt\n");
        assert_eq!(format_gnome(true, &paths), "cut\nfile:///tmp/a.txt\n");
        assert_eq!(parse_gnome("cut\nfile:///tmp/a.txt\n"), Some((true, paths.clone())));
        assert_eq!(parse_gnome("copy\nfile:///tmp/a.txt"), Some((false, paths)));
        assert_eq!(parse_gnome("bogus\nfile:///tmp/a.txt"), None);
        assert_eq!(parse_gnome(""), None);
    }

    #[test]
    fn plain_format() {
        assert_eq!(
            format_plain(&[PathBuf::from("/tmp/a.txt"), PathBuf::from("/tmp/b c.txt")]),
            "/tmp/a.txt\n/tmp/b c.txt\n"
        );
    }

    #[test]
    fn modifier_action_choice() {
        assert_eq!(action_from_modifiers(0), Action::Copy);
        assert_eq!(action_from_modifiers(256), Action::Copy); // Button1 held
        assert_eq!(action_from_modifiers(8), Action::Copy); // Alt
        assert_eq!(action_from_modifiers(4), Action::Move); // Ctrl
        assert_eq!(action_from_modifiers(64), Action::Move); // Super/Cmd
        assert_eq!(action_from_modifiers(4 | 8), Action::Copy); // Alt wins
        assert_eq!(action_from_modifiers(1), Action::Copy); // Shift alone
    }

    #[test]
    fn desktop_modifier_action_choice() {
        // Plain desktop drag moves; Alt copies; Ctrl/Super move.
        assert_eq!(action_for_desktop(0), Action::Move);
        assert_eq!(action_for_desktop(256), Action::Move);
        assert_eq!(action_for_desktop(8), Action::Copy);
        assert_eq!(action_for_desktop(4), Action::Move);
        assert_eq!(action_for_desktop(64), Action::Move);
        assert_eq!(action_for_desktop(4 | 8), Action::Copy);
    }

    fn transfer_tempdir(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "markhor-xdnd-transfer-test-{}-{}-{}",
            std::process::id(),
            tag,
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn desktop_transfer_move_copy_and_already() {
        let base = transfer_tempdir("basic");
        let src = base.join("src");
        let desk = base.join("Desktop");
        std::fs::create_dir_all(&src).unwrap();
        std::fs::create_dir_all(&desk).unwrap();
        std::fs::write(src.join("a.txt"), "a").unwrap();
        std::fs::write(desk.join("here.txt"), "here").unwrap();
        // Move: lands in Desktop, performed=move (source deletes).
        let (ok, performed, n) = transfer_to_dir(vec![src.join("a.txt")], &desk, Action::Move);
        assert!(ok && performed == Action::Move && n == 1);
        assert_eq!(std::fs::read_to_string(desk.join("a.txt")).unwrap(), "a");
        // Move of an item already on the Desktop: no-op, and
        // performed must be copy so the source keeps it.
        let (ok, performed, n) = transfer_to_dir(vec![desk.join("here.txt")], &desk, Action::Move);
        assert!(ok && performed == Action::Copy && n == 0);
        assert!(!desk.join("here copy.txt").exists());
        // Alt-copy of an item already on the Desktop duplicates.
        let (ok, performed, n) = transfer_to_dir(vec![desk.join("here.txt")], &desk, Action::Copy);
        assert!(ok && performed == Action::Copy && n == 1);
        assert_eq!(std::fs::read_to_string(desk.join("here copy.txt")).unwrap(), "here");
        // Collision keeps both.
        std::fs::write(src.join("here.txt"), "other").unwrap();
        let (ok, _, n) = transfer_to_dir(vec![src.join("here.txt")], &desk, Action::Copy);
        assert!(ok && n == 1);
        assert_eq!(std::fs::read_to_string(desk.join("here.txt")).unwrap(), "here");
        assert_eq!(std::fs::read_to_string(desk.join("here copy 2.txt")).unwrap(), "other");
        // Mixed already + new under move: performed copy (the
        // already-here original must survive source deletion).
        std::fs::write(src.join("b.txt"), "b").unwrap();
        let (ok, performed, n) =
            transfer_to_dir(vec![desk.join("here.txt"), src.join("b.txt")], &desk, Action::Move);
        assert!(ok && performed == Action::Copy && n == 1);
        assert!(desk.join("b.txt").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn desktop_transfer_refusals_and_dirs() {
        let base = transfer_tempdir("dirs");
        let desk = base.join("Desktop");
        std::fs::create_dir_all(desk.join("sub")).unwrap();
        std::fs::write(desk.join("sub").join("x.txt"), "x").unwrap();
        // Folder into its own descendant refuses.
        let (ok, _, n) = transfer_to_dir(vec![base.clone()], &desk, Action::Move);
        assert!(!ok && n == 0);
        // Missing paths / missing dest refuse honestly.
        assert_eq!(transfer_to_dir(vec![base.join("nope")], &desk, Action::Copy), (false, Action::Copy, 0));
        assert_eq!(
            transfer_to_dir(vec![desk.join("sub")], &base.join("gone"), Action::Copy),
            (false, Action::Copy, 0)
        );
        // Directory tree copies recursively.
        let other = base.join("other");
        std::fs::create_dir_all(&other).unwrap();
        let (ok, performed, n) = transfer_to_dir(vec![desk.join("sub")], &other, Action::Move);
        assert!(ok && performed == Action::Move && n == 1);
        assert_eq!(std::fs::read_to_string(other.join("sub").join("x.txt")).unwrap(), "x");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn incr_sender_receiver_roundtrip() {
        // 200 KiB payload: over threshold, multiple chunks.
        let data: Vec<u8> = (0..200 * 1024).map(|i| (i % 251) as u8).collect();
        assert!(needs_incr(data.len()));
        assert!(!needs_incr(INCR_THRESHOLD));
        let mut sender = IncrSender::new(data.clone());
        assert_eq!(sender.total(), data.len());
        let mut receiver = IncrReceiver::new();
        let mut assembled = None;
        while let Some(chunk) = sender.next_chunk() {
            assert!(chunk.len() <= INCR_CHUNK);
            if let Some(done) = receiver.push(&chunk).unwrap() {
                assembled = Some(done);
            }
        }
        assert!(sender.done());
        assert!(sender.chunks >= 7, "chunks={}", sender.chunks);
        assert_eq!(receiver.chunks, sender.chunks);
        assert_eq!(assembled.unwrap(), data);
        // Exact-multiple payload still terminates with empty chunk.
        let mut s2 = IncrSender::new(vec![7u8; INCR_CHUNK * 2]);
        assert_eq!(s2.next_chunk().unwrap().len(), INCR_CHUNK);
        assert_eq!(s2.next_chunk().unwrap().len(), INCR_CHUNK);
        assert_eq!(s2.next_chunk().unwrap().len(), 0);
        assert!(s2.next_chunk().is_none());
    }

    #[test]
    fn incr_receiver_cap_and_empty() {
        let mut r = IncrReceiver::new();
        assert_eq!(r.push(&[]).unwrap(), Some(Vec::new()));
        let big = vec![0u8; INCR_CHUNK];
        let mut err = None;
        for _ in 0..(INCR_MAX / INCR_CHUNK + 2) {
            if let Err(e) = r.push(&big) {
                err = Some(e);
                break;
            }
        }
        assert!(err.is_some(), "cap must refuse");
        assert!(r.len() <= INCR_MAX);
    }

    #[test]
    fn negotiation() {
        assert_eq!(negotiate(Some(Action::Move)), Action::Move);
        assert_eq!(negotiate(Some(Action::Copy)), Action::Copy);
        assert_eq!(negotiate(Some(Action::Link)), Action::Copy);
        assert_eq!(negotiate(Some(Action::Ask)), Action::Copy);
        assert_eq!(negotiate(None), Action::Copy);
    }
}

// --- Generic drop target (R7) --------------------------------------
//
// Music/Dock/Files/WM each hand-rolled the target state
// machine; Player, Photos and Preview had none, so dragging
// a video/photo/document onto them did nothing (the source
// showed "cannot drop"). This is the shared machine for
// reference-style targets: it always negotiates Copy (the
// app references/opens the files, never moves them, so the
// source must not delete originals) and yields the dropped
// paths once the payload (INCR included) has arrived.

#[derive(Debug, PartialEq)]
pub enum DropEvent {
    /// Pointer entered/left with a supported type.
    Hover(bool),
    /// Drop payload arrived: local paths (may be empty when
    /// the drop carried no local files).
    Dropped(Vec<PathBuf>),
    /// Drop refused/failed (unsupported, refused, timeout is
    /// the host's tick via `expire`).
    Failed,
}

pub struct DropTarget {
    pub atoms: Atoms,
    hover: Option<(Window, u32, Vec<Atom>)>,
    pending: Option<(Window, u32, Atom, std::time::Instant)>,
    incr: Option<IncrReceiver>,
}

impl DropTarget {
    pub fn new(conn: &Conn, win: Window) -> DropTarget {
        let atoms = Atoms::load(conn);
        set_aware(conn, win, &atoms);
        DropTarget { atoms, hover: None, pending: None, incr: None }
    }

    pub fn hovering(&self) -> bool { self.hover.is_some() }

    /// Bounded wait: a source that never answers the
    /// conversion must not wedge the target. Hosts call
    /// this from their tick; returns Failed once.
    pub fn expire(&mut self, conn: &Conn, win: Window) -> Option<DropEvent> {
        let (_, _, _, deadline) = self.pending?;
        if std::time::Instant::now() < deadline { return None; }
        let (source, version, _, _) = self.pending.take().unwrap();
        self.incr = None;
        send_finished(conn, &self.atoms, win, source, version, false, Action::Copy);
        Some(DropEvent::Failed)
    }

    /// Route one X event. None = not ours.
    pub fn handle(&mut self, conn: &Conn, win: Window,
                  event: &x11rb::protocol::Event) -> Option<DropEvent> {
        use x11rb::protocol::Event;
        let atoms = self.atoms;
        match event {
            Event::ClientMessage(e) if e.type_ == atoms.enter => {
                let data = e.data.as_data32();
                let version = match data[1] >> 24 { 0 => 1, v => v.min(XDND_VERSION) };
                let types = enter_types(conn, &atoms, data[0], &data);
                let ok = atoms.choose_type(&types).is_some();
                self.hover = if ok { Some((data[0], version, types)) } else { None };
                Some(DropEvent::Hover(ok))
            }
            Event::ClientMessage(e) if e.type_ == atoms.position => {
                let data = e.data.as_data32();
                let accept = self.hover.as_ref()
                    .map(|h| h.0 == data[0]).unwrap_or(false);
                send_status(conn, &atoms, win, data[0], accept, Action::Copy);
                None
            }
            Event::ClientMessage(e) if e.type_ == atoms.leave => {
                if self.hover.as_ref().map(|h| h.0 == e.data.as_data32()[0]).unwrap_or(false) {
                    self.hover = None;
                    return Some(DropEvent::Hover(false));
                }
                None
            }
            Event::ClientMessage(e) if e.type_ == atoms.drop => {
                let data = e.data.as_data32();
                let hover = if self.hover.as_ref().map(|h| h.0 == data[0]).unwrap_or(false) {
                    self.hover.take()
                } else { None };
                match hover {
                    Some((source, version, types)) => {
                        let chosen = atoms.choose_type(&types).unwrap();
                        self.pending = Some((source, version, chosen,
                            std::time::Instant::now() + std::time::Duration::from_secs(15)));
                        let _ = conn.convert_selection(win, atoms.selection, chosen, atoms.selection, data[2]);
                        let _ = conn.flush();
                        None
                    }
                    None => {
                        send_finished(conn, &atoms, win, data[0], XDND_VERSION, false, Action::Copy);
                        Some(DropEvent::Failed)
                    }
                }
            }
            Event::SelectionNotify(e) if e.selection == atoms.selection && e.requestor == win => {
                let (source, version, chosen, _) = self.pending?;
                if e.property == 0 {
                    self.pending = None;
                    send_finished(conn, &atoms, win, source, version, false, Action::Copy);
                    return Some(DropEvent::Failed);
                }
                let reply = conn.get_property(false, win, e.property, AtomEnum::ANY, 0, 4_000_000)
                    .ok().and_then(|c| c.reply().ok());
                let Some(reply) = reply else {
                    self.pending = None;
                    send_finished(conn, &atoms, win, source, version, false, Action::Copy);
                    return Some(DropEvent::Failed);
                };
                if reply.type_ == atoms.incr {
                    self.incr = Some(IncrReceiver::new());
                    if let Some(p) = &mut self.pending {
                        p.3 = std::time::Instant::now() + std::time::Duration::from_secs(30);
                    }
                    let _ = conn.delete_property(win, e.property);
                    let _ = conn.flush();
                    return None;
                }
                let _ = conn.delete_property(win, e.property);
                let _ = conn.flush();
                self.pending = None;
                Some(self.finish(conn, win, source, version, chosen, &reply.value))
            }
            Event::PropertyNotify(e) if e.window == win
                && e.state == Property::NEW_VALUE
                && e.atom == atoms.selection
                && self.incr.is_some() => {
                let reply = conn.get_property(true, win, e.atom, AtomEnum::ANY, 0, 4_000_000)
                    .ok().and_then(|c| c.reply().ok());
                let _ = conn.flush();
                let chunk = reply.map(|r| r.value).unwrap_or_default();
                match self.incr.as_mut().map(|r| r.push(&chunk)) {
                    Some(Ok(Some(bytes))) => {
                        self.incr = None;
                        let (source, version, chosen, _) = self.pending.take()?;
                        Some(self.finish(conn, win, source, version, chosen, &bytes))
                    }
                    Some(Ok(None)) => {
                        if let Some(p) = &mut self.pending {
                            p.3 = std::time::Instant::now() + std::time::Duration::from_secs(30);
                        }
                        None
                    }
                    _ => {
                        self.incr = None;
                        if let Some((source, version, _, _)) = self.pending.take() {
                            send_finished(conn, &atoms, win, source, version, false, Action::Copy);
                        }
                        Some(DropEvent::Failed)
                    }
                }
            }
            _ => None,
        }
    }

    fn finish(&self, conn: &Conn, win: Window, source: Window,
              version: u32, chosen: Atom, bytes: &[u8]) -> DropEvent {
        let text = String::from_utf8_lossy(bytes);
        let paths = if chosen == self.atoms.gnome_copied_files {
            parse_gnome(&text).map(|(_, p)| p).unwrap_or_default()
        } else {
            parse_uri_list(&text)
        };
        let paths: Vec<PathBuf> = paths.into_iter()
            .filter(|p| std::fs::symlink_metadata(p).is_ok()).collect();
        send_finished(conn, &self.atoms, win, source, version,
                      !paths.is_empty(), Action::Copy);
        if paths.is_empty() { DropEvent::Failed } else { DropEvent::Dropped(paths) }
    }
}

/// R7: canonical descendant guard shared by paste/drop
/// transfers. Textual starts_with is bypassed when the
/// destination is a symlink into the source folder, which
/// made copy_recursive chase its own output. Canonicalise
/// both sides when possible.
pub fn is_within(src: &Path, dest: &Path) -> bool {
    if dest == src || dest.starts_with(src) { return true; }
    if let (Ok(s), Ok(d)) = (src.canonicalize(), dest.canonicalize()) {
        return d == s || d.starts_with(&s);
    }
    false
}

/// R7: dedupe a transfer list, dropping exact repeats and
/// children of a listed folder (copying/moving the parent
/// already carries them; the child entry then fails or
/// duplicates). Order preserved.
pub fn dedupe_paths(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for p in paths {
        if out.contains(&p) { continue; }
        if out.iter().any(|q| p != *q && p.starts_with(q)
            && q.is_dir() && !q.is_symlink()) { continue; }
        out.retain(|q| !(q.starts_with(&p) && p.is_dir() && !p.is_symlink()));
        out.push(p);
    }
    out
}

#[cfg(test)]
mod r7_tests {
    use super::*;
    #[test]
    fn dedupe_and_within() {
        let base = transfer_tempdir_pub("dedupe");
        std::fs::create_dir_all(base.join("a/b")).unwrap();
        std::fs::write(base.join("a/f.txt"), "x").unwrap();
        std::fs::write(base.join("g.txt"), "y").unwrap();
        let out = dedupe_paths(vec![
            base.join("a/f.txt"), base.join("a"), base.join("a"),
            base.join("g.txt"), base.join("g.txt")]);
        assert_eq!(out, vec![base.join("a"), base.join("g.txt")]);
        assert!(is_within(&base.join("a"), &base.join("a/b")));
        assert!(is_within(&base.join("a"), &base.join("a")));
        assert!(!is_within(&base.join("a"), &base.join("g.txt")));
        // Symlinked destination into the source is within.
        #[cfg(unix)]
        {
            let link = base.join("link");
            std::os::unix::fs::symlink(base.join("a/b"), &link).unwrap();
            assert!(is_within(&base.join("a"), &link));
        }
        let _ = std::fs::remove_dir_all(&base);
    }
    fn transfer_tempdir_pub(tag: &str) -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(1000);
        let dir = std::env::temp_dir().join(format!(
            "markhor-xdnd-r7-{}-{}-{}", std::process::id(), tag,
            N.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
}
