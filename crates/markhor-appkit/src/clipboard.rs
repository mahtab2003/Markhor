// SPDX-License-Identifier: GPL-3.0-or-later
//! Minimal ICCCM clipboard for the ecosystem apps (item I1):
//! the apps previously had NO copy/paste at all. `Clipboard`
//! owns an unmapped helper window; `set_text` takes CLIPBOARD
//! ownership and answers SelectionRequest events (hosts route
//! events through `handle_event`); `get_text` performs a
//! conversion request and pumps events briefly until the
//! SelectionNotify arrives. Serves UTF8_STRING,
//! text/plain;charset=utf-8, text/plain and STRING (Latin-1,
//! lossy), file lists and image/png; payloads over the XDND
//! INCR threshold are served incrementally (R7: a large
//! copied note or PNG previously went out as one giant
//! property, which foreign apps refuse/truncate).
//!
//! Also here: `TextEdit`, the selection model the context
//! menus (and future shift-selection) operate on — text +
//! cursor + anchor, with cut/copy/paste/select-all semantics
//! the menu actions call.

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

type Conn = x11rb::rust_connection::RustConnection;

pub struct Clipboard {
    win: Window,
    clipboard: Atom,
    utf8: Atom,
    targets: Atom,
    prop: Atom,
    text: std::cell::RefCell<String>,
    /// R10 PRIMARY selection (middle-click paste): separate
    /// payload + ownership from CLIPBOARD, text targets only.
    /// Selecting text in a foreign app and middle-clicking a
    /// Markhor editor did nothing; Markhor selections were
    /// likewise invisible to foreign middle-click paste.
    primary_text: std::cell::RefCell<String>,
    /// S12-003: file selection (cut, paths), served as
    /// text/uri-list + x-special/gnome-copied-files so
    /// foreign file managers can paste Markhor files.
    files: std::cell::RefCell<Option<(bool, Vec<std::path::PathBuf>)>>,
    uri_list: Atom,
    gnome_files: Atom,
    /// S12-003 image leg: PNG bytes served as image/png
    /// (a single copied .png file, or set_image_png), so a
    /// foreign GTK app can paste the picture itself, not
    /// only its path; get_image_png reads a foreign one.
    image_png: std::cell::RefCell<Option<Vec<u8>>>,
    png: Atom,
    text_plain_utf8: Atom,
    text_plain: Atom,
    incr: Atom,
    /// R7 INCR sends in flight: (requestor, property, target,
    /// sender). Driven by PropertyNotify(Delete) on the
    /// requestor's property, exactly like the Files XDND
    /// source. Bounded: a requestor that never deletes just
    /// leaves one entry until the next set_* clears them.
    incr_sends: std::cell::RefCell<Vec<(Window, Atom, Atom, crate::xdnd::IncrSender)>>,
}

/// STRING is Latin-1 by definition: serving UTF-8 bytes under
/// it gave foreign legacy apps mojibake. Lossy-map to Latin-1.
pub fn latin1_encode(text: &str) -> Vec<u8> {
    text.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }).collect()
}
pub fn latin1_decode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| *b as char).collect()
}

fn intern(conn: &Conn, name: &[u8]) -> Atom {
    conn.intern_atom(false, name).ok().and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0)
}

impl Clipboard {
    pub fn new(conn: &Conn, _screen: usize, root: Window) -> Option<Clipboard> {
        let win = markhor_x11::create_window(conn, root, -10, -10, 1, 1, EventMask::PROPERTY_CHANGE, false).ok()?;
        Some(Clipboard {
            win,
            clipboard: intern(conn, b"CLIPBOARD"),
            utf8: intern(conn, b"UTF8_STRING"),
            targets: intern(conn, b"TARGETS"),
            prop: intern(conn, b"MARKHOR_CLIP_TEXT"),
            text: std::cell::RefCell::new(String::new()),
            primary_text: std::cell::RefCell::new(String::new()),
            files: std::cell::RefCell::new(None),
            uri_list: intern(conn, b"text/uri-list"),
            gnome_files: intern(conn, b"x-special/gnome-copied-files"),
            image_png: std::cell::RefCell::new(None),
            png: intern(conn, b"image/png"),
            text_plain_utf8: intern(conn, b"text/plain;charset=utf-8"),
            text_plain: intern(conn, b"text/plain"),
            incr: intern(conn, b"INCR"),
            incr_sends: std::cell::RefCell::new(Vec::new()),
        })
    }

    pub fn window(&self) -> Window {
        self.win
    }

    /// R27: atoms the watcher needs to classify a TARGETS
    /// list it already fetched (one conversion, not three).
    pub fn file_image_atoms(&self) -> [Atom; 3] {
        [self.uri_list, self.gnome_files, self.png]
    }

    /// R27: get_text with a TARGETS list the caller already
    /// has — the clipboard watcher polled has_files_or_image
    /// (TARGETS) + get_text (TARGETS + UTF8) = 3 selection
    /// conversions against the owner app every 750 ms,
    /// forever, even when nothing changed.
    pub fn get_text_with_targets(&self, conn: &Conn,
                                 targets: Option<&[Atom]>)
        -> Option<String>
    {
        if self.owner(conn) == 0 { return None; }
        let has = |a: Atom| targets.map(|t| t.contains(&a));
        for target in [self.utf8, self.text_plain_utf8, self.text_plain] {
            if has(target) == Some(false) { continue; }
            if let Some(t) = self.get_target(conn, target) {
                return Some(t);
            }
            if targets.is_none() { return None; }
        }
        if has(u32::from(AtomEnum::STRING)) == Some(true) {
            if let Some(b) = self.get_target_bytes(conn, u32::from(AtomEnum::STRING)) {
                return Some(latin1_decode(&b));
            }
        }
        None
    }

    /// Current CLIPBOARD owner window (0 = nobody). Cheap
    /// round-trip; lets callers tell "foreign app holds
    /// something" from "clipboard is empty" (R7 stale-paste
    /// guard in Minder).
    pub fn owner(&self, conn: &Conn) -> Window {
        conn.get_selection_owner(self.clipboard).ok()
            .and_then(|c| c.reply().ok()).map(|r| r.owner).unwrap_or(0)
    }

    /// TARGETS the current owner offers, if it answers.
    pub fn targets(&self, conn: &Conn) -> Option<Vec<Atom>> {
        let bytes = self.get_target_bytes(conn, self.targets)?;
        Some(bytes.chunks_exact(4)
            .map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]]))
            .filter(|a| *a != 0).collect())
    }

    /// Does the clipboard offer files or an image (what
    /// Minder can paste)? One TARGETS conversion.
    pub fn has_files_or_image(&self, conn: &Conn) -> bool {
        if self.owner(conn) == 0 { return false; }
        match self.targets(conn) {
            Some(t) => t.contains(&self.uri_list)
                || t.contains(&self.gnome_files)
                || t.contains(&self.png),
            // Owner won't list targets: assume pasteable so
            // the menu does not grey out a real foreign copy.
            None => true,
        }
    }

    /// Consume the clipboard (a completed cut-paste): if we
    /// own it, relinquish; if a foreign app owns the cut,
    /// take ownership empty so no app can paste the moved
    /// files a second time from stale paths.
    pub fn consume(&self, conn: &Conn) {
        self.text.borrow_mut().clear();
        *self.files.borrow_mut() = None;
        *self.image_png.borrow_mut() = None;
        self.incr_sends.borrow_mut().clear();
        if self.owner(conn) == self.win {
            let _ = conn.set_selection_owner(0u32, self.clipboard, Time::CURRENT_TIME);
        } else {
            let _ = conn.set_selection_owner(self.win, self.clipboard, Time::CURRENT_TIME);
        }
        let _ = conn.flush();
    }

    pub fn set_text(&self, conn: &Conn, text: &str) {
        self.incr_sends.borrow_mut().clear();
        *self.files.borrow_mut() = None;
        *self.image_png.borrow_mut() = None;
        *self.text.borrow_mut() = text.to_string();
        let _ = conn.set_selection_owner(self.win, self.clipboard, Time::CURRENT_TIME);
        let _ = conn.flush();
    }

    /// Own PRIMARY with `text` (a selection, not a copy:
    /// CLIPBOARD is untouched, as in every X11 toolkit).
    pub fn set_primary_text(&self, conn: &Conn, text: &str) {
        if text.is_empty() { return; }
        *self.primary_text.borrow_mut() = text.to_string();
        let _ = conn.set_selection_owner(self.win, u32::from(AtomEnum::PRIMARY), Time::CURRENT_TIME);
        let _ = conn.flush();
    }

    /// Fetch PRIMARY text from any owner (foreign selection
    /// or our own). None when nobody owns it / no text target.
    pub fn get_primary_text(&self, conn: &Conn) -> Option<String> {
        let primary = u32::from(AtomEnum::PRIMARY);
        let owner = conn.get_selection_owner(primary).ok()
            .and_then(|c| c.reply().ok()).map(|r| r.owner).unwrap_or(0);
        if owner == 0 { return None; }
        if owner == self.win {
            let t = self.primary_text.borrow().clone();
            return if t.is_empty() { None } else { Some(t) };
        }
        for target in [self.utf8, self.text_plain_utf8, self.text_plain] {
            if let Some(bytes) = self.get_selection_bytes(conn, primary, target) {
                if let Ok(t) = String::from_utf8(bytes) {
                    if !t.is_empty() { return Some(t); }
                }
            }
        }
        self.get_selection_bytes(conn, primary, u32::from(AtomEnum::STRING))
            .map(|b| latin1_decode(&b)).filter(|t| !t.is_empty())
    }

    /// Own CLIPBOARD as a FILE selection (S12-003). Foreign
    /// apps get text/uri-list, GNOME-family managers also
    /// x-special/gnome-copied-files (which carries cut vs
    /// copy), text targets get the plain path list.
    /// Minder wiring: call this instead of (or beside) the
    /// private files-clipboard.json on copy/cut, and
    /// `get_files` on paste — see fixes-C coordinate note.
    pub fn set_files(&self, conn: &Conn, cut: bool,
                     paths: &[std::path::PathBuf]) {
        self.incr_sends.borrow_mut().clear();
        *self.text.borrow_mut() = crate::xdnd::format_plain(paths);
        *self.files.borrow_mut() = Some((cut, paths.to_vec()));
        // One copied PNG also serves image/png (capped: a
        // clipboard payload, not a file transfer channel).
        *self.image_png.borrow_mut() = if paths.len() == 1
            && paths[0].extension().map(|e| e.eq_ignore_ascii_case("png")).unwrap_or(false)
        {
            std::fs::read(&paths[0]).ok()
                .filter(|b| b.len() <= 32 * 1024 * 1024
                    && b.starts_with(b"\x89PNG\r\n\x1a\n"))
        } else { None };
        let _ = conn.set_selection_owner(self.win, self.clipboard, Time::CURRENT_TIME);
        let _ = conn.flush();
    }

    fn get_target(&self, conn: &Conn, target: Atom) -> Option<String> {
        String::from_utf8(self.get_target_bytes(conn, target)?).ok()
    }

    fn get_target_bytes(&self, conn: &Conn, target: Atom) -> Option<Vec<u8>> {
        self.get_selection_bytes(conn, self.clipboard, target)
    }

    fn get_selection_bytes(&self, conn: &Conn, selection: Atom, target: Atom) -> Option<Vec<u8>> {
        let _ = conn.convert_selection(self.win, selection, target, self.prop, Time::CURRENT_TIME);
        let _ = conn.flush();
        let start = std::time::Instant::now();
        while start.elapsed().as_millis() < 400 {
            match conn.poll_for_event() {
                Ok(Some(ev)) => {
                    if self.handle_event(conn, &ev) { continue; }
                    if let Event::SelectionNotify(e) = ev {
                        if e.requestor != self.win || e.property == 0 {
                            return None;
                        }
                        // 16M u32 words = 64 MiB ceiling (image/png).
                        let reply = conn.get_property(false, self.win, self.prop, AtomEnum::ANY, 0, 16_000_000).ok()?.reply().ok()?;
                        if reply.type_ != intern(conn, b"INCR") {
                            let _ = conn.delete_property(self.win, self.prop);
                            return Some(reply.value);
                        }
                        // ICCCM INCR: a foreign GTK owner serves a
                        // large image/png in chunks. Deleting the
                        // property starts the transfer; each chunk
                        // lands as PropertyNotify(NewValue) on our
                        // helper, we read+delete it, a zero-length
                        // chunk ends it. (Measured 2026-12-23: an
                        // 800x600 noisy PNG from GtkClipboard.)
                        let _ = conn.delete_property(self.win, self.prop);
                        let _ = conn.flush();
                        let mut out: Vec<u8> = Vec::new();
                        let incr_start = std::time::Instant::now();
                        while incr_start.elapsed().as_millis() < 5000 {
                            match conn.poll_for_event() {
                                Ok(Some(ev)) => {
                                    if self.handle_event(conn, &ev) { continue; }
                                    if let Event::PropertyNotify(e) = ev {
                                        if e.window != self.win || e.atom != self.prop
                                            || e.state != Property::NEW_VALUE { continue; }
                                        let chunk = conn.get_property(true, self.win, self.prop, AtomEnum::ANY, 0, 16_000_000).ok()?.reply().ok()?;
                                        if chunk.value.is_empty() {
                                            return Some(out);
                                        }
                                        out.extend_from_slice(&chunk.value);
                                        if out.len() > 64 * 1024 * 1024 { return None; }
                                    }
                                }
                                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(5)),
                                Err(_) => return None,
                            }
                        }
                        return None;
                    }
                }
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(10)),
                Err(_) => return None,
            }
        }
        None
    }

    /// Files on CLIPBOARD from ANY owner: gnome format
    /// first (it knows cut), then uri-list (copy). None
    /// when the clipboard holds text/image/nothing.
    pub fn get_files(&self, conn: &Conn)
        -> Option<(bool, Vec<std::path::PathBuf>)>
    {
        if self.owner(conn) == 0 { return None; }
        // One TARGETS probe picks the format instead of up
        // to two refused conversions (each a 400 ms wait on
        // a hung owner).
        let targets = self.targets(conn);
        let want_gnome = targets.as_ref()
            .map(|t| t.contains(&self.gnome_files)).unwrap_or(true);
        let want_uri = targets.as_ref()
            .map(|t| t.contains(&self.uri_list)).unwrap_or(true);
        if want_gnome {
            if let Some(t) = self.get_target(conn, self.gnome_files) {
                if let Some((cut, paths)) = crate::xdnd::parse_gnome(&t) {
                    if !paths.is_empty() { return Some((cut, paths)); }
                }
            }
        }
        if !want_uri { return None; }
        let t = self.get_target(conn, self.uri_list)?;
        let paths = crate::xdnd::parse_uri_list(&t);
        if paths.is_empty() { None } else { Some((false, paths)) }
    }

    /// Own CLIPBOARD as a PNG image (image/png only).
    pub fn set_image_png(&self, conn: &Conn, bytes: Vec<u8>) {
        self.incr_sends.borrow_mut().clear();
        *self.text.borrow_mut() = String::new();
        *self.files.borrow_mut() = None;
        *self.image_png.borrow_mut() = Some(bytes);
        let _ = conn.set_selection_owner(self.win, self.clipboard, Time::CURRENT_TIME);
        let _ = conn.flush();
    }

    /// PNG bytes on CLIPBOARD from ANY owner (a foreign GTK
    /// app's copied picture). None when it holds no image.
    pub fn get_image_png(&self, conn: &Conn) -> Option<Vec<u8>> {
        self.get_target_bytes(conn, self.png)
            .filter(|b| b.starts_with(b"\x89PNG\r\n\x1a\n"))
    }

    /// Answer SelectionRequest events for our helper window.
    /// Returns true when the event was ours. Also drives
    /// INCR sends (PropertyNotify Delete on a requestor).
    pub fn handle_event(&self, conn: &Conn, event: &Event) -> bool {
        if let Event::PropertyNotify(e) = event {
            if e.state == Property::DELETE {
                let mut sends = self.incr_sends.borrow_mut();
                if let Some(i) = sends.iter().position(|(w, p, _, _)| *w == e.window && *p == e.atom) {
                    let chunk = sends[i].3.next_chunk();
                    let (req, prop, target) = (sends[i].0, sends[i].1, sends[i].2);
                    match chunk {
                        Some(bytes) => {
                            let done = bytes.is_empty();
                            let _ = conn.change_property(PropMode::REPLACE, req, prop, target, 8, bytes.len() as u32, &bytes);
                            let _ = conn.flush();
                            if done { sends.remove(i); }
                        }
                        None => { sends.remove(i); }
                    }
                    return true;
                }
            }
            return false;
        }
        if let Event::SelectionRequest(e) = event {
            if e.owner != self.win {
                return false;
            }
            // Build payload first (no borrow held across X calls).
            enum Serve { Targets(Vec<Atom>), Bytes(Vec<u8>), Refuse }
            // R10: PRIMARY serves only its own text payload;
            // CLIPBOARD keeps files/image/text as before.
            let is_primary = e.selection == u32::from(AtomEnum::PRIMARY);
            let payload = if is_primary { self.primary_text.borrow().clone() }
                          else { self.text.borrow().clone() };
            let has_text = !payload.is_empty();
            let serve = if e.target == self.targets {
                let mut list = vec![self.targets];
                if has_text {
                    list.extend([self.utf8, self.text_plain_utf8, self.text_plain,
                                 u32::from(AtomEnum::STRING)]);
                }
                if !is_primary && self.files.borrow().is_some() {
                    list.push(self.uri_list);
                    list.push(self.gnome_files);
                }
                if !is_primary && self.image_png.borrow().is_some() {
                    list.push(self.png);
                }
                Serve::Targets(list)
            } else if is_primary && e.target != self.utf8
                && e.target != self.text_plain_utf8
                && e.target != self.text_plain
                && e.target != u32::from(AtomEnum::STRING) {
                Serve::Refuse
            } else if e.target == self.png {
                match &*self.image_png.borrow() {
                    Some(bytes) => Serve::Bytes(bytes.clone()),
                    None => Serve::Refuse,
                }
            } else if e.target == self.uri_list || e.target == self.gnome_files {
                match &*self.files.borrow() {
                    Some((cut, paths)) => Serve::Bytes(if e.target == self.gnome_files {
                        crate::xdnd::format_gnome(*cut, paths)
                    } else {
                        crate::xdnd::format_uri_list(paths)
                    }.into_bytes()),
                    None => Serve::Refuse,
                }
            } else if e.target == self.utf8 || e.target == self.text_plain_utf8
                || e.target == self.text_plain {
                if has_text { Serve::Bytes(payload.clone().into_bytes()) }
                else { Serve::Refuse }
            } else if e.target == u32::from(AtomEnum::STRING) {
                if has_text { Serve::Bytes(latin1_encode(&payload)) }
                else { Serve::Refuse }
            } else {
                Serve::Refuse
            };
            let mut prop = e.property;
            match serve {
                Serve::Targets(list) => {
                    let atoms: Vec<u8> = list.iter().flat_map(|a| a.to_ne_bytes()).collect();
                    let _ = conn.change_property(PropMode::REPLACE, e.requestor, e.property, AtomEnum::ATOM, 32, list.len() as u32, &atoms);
                }
                Serve::Bytes(bytes) if crate::xdnd::needs_incr(bytes.len()) => {
                    // R7 INCR: header first; chunks follow each
                    // PropertyNotify(Delete) from the requestor.
                    let _ = conn.change_window_attributes(e.requestor,
                        &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE));
                    let _ = conn.change_property(PropMode::REPLACE, e.requestor, e.property,
                        self.incr, 32, 1, &(bytes.len() as u32).to_ne_bytes());
                    let mut sends = self.incr_sends.borrow_mut();
                    sends.retain(|(w, p, _, _)| !(*w == e.requestor && *p == e.property));
                    if sends.len() >= 8 { sends.remove(0); }
                    sends.push((e.requestor, e.property, e.target,
                                crate::xdnd::IncrSender::new(bytes)));
                }
                Serve::Bytes(bytes) => {
                    let _ = conn.change_property(PropMode::REPLACE, e.requestor, e.property, e.target, 8, bytes.len() as u32, &bytes);
                }
                Serve::Refuse => prop = 0,
            }
            let notify = SelectionNotifyEvent {
                response_type: SELECTION_NOTIFY_EVENT,
                sequence: 0,
                time: e.time,
                requestor: e.requestor,
                selection: e.selection,
                target: e.target,
                property: prop,
            };
            let _ = conn.send_event(false, e.requestor, EventMask::NO_EVENT, notify);
            let _ = conn.flush();
            return true;
        }
        if let Event::SelectionClear(e) = event {
            if e.selection == u32::from(AtomEnum::PRIMARY) && e.owner == self.win {
                self.primary_text.borrow_mut().clear();
                return true;
            }
            if e.selection == self.clipboard && e.owner == self.win {
                self.text.borrow_mut().clear();
                *self.files.borrow_mut() = None;
                *self.image_png.borrow_mut() = None;
                self.incr_sends.borrow_mut().clear();
            }
            return e.selection == self.clipboard;
        }
        false
    }

    /// Fetch the current CLIPBOARD text (from any owner,
    /// including ourselves). Pumps events for up to ~400 ms;
    /// SelectionRequests aimed at us are answered on the way.
    pub fn get_text(&self, conn: &Conn) -> Option<String> {
        if self.owner(conn) == 0 { return None; }
        // Pick the best offered text target from TARGETS:
        // UTF8_STRING, then text/plain;charset=utf-8 /
        // text/plain (some Qt/Electron owners offer only
        // those), then STRING decoded as Latin-1 (legacy
        // owners). Without TARGETS, UTF8_STRING only, so a
        // hung owner costs one wait, not three.
        let targets = self.targets(conn);
        self.get_text_with_targets(conn, targets.as_deref())
    }
}

/// Text + cursor + selection anchor for single/multi-line
/// fields. All indices are CHAR indices (matching edit_line).
#[derive(Clone, Debug, Default)]
pub struct TextEdit {
    pub text: String,
    pub cursor: usize,
    pub anchor: Option<usize>,
    /// S12-013: undo/redo snapshots (text, cursor). The
    /// shared model had neither, so every field built on
    /// it lost work on a stray select-all + type.
    undo_stack: Vec<(String, usize)>,
    redo_stack: Vec<(String, usize)>,
}

/// Word boundary before char index `i` (skip spaces, then
/// the word). Pure, char indices like the rest of TextEdit.
pub fn word_left(text: &str, i: usize) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let mut j = i.min(chars.len());
    while j > 0 && chars[j - 1].is_whitespace() { j -= 1; }
    while j > 0 && !chars[j - 1].is_whitespace() { j -= 1; }
    j
}

/// Word boundary after char index `i`.
pub fn word_right(text: &str, i: usize) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let mut j = i.min(chars.len());
    while j < chars.len() && chars[j].is_whitespace() { j += 1; }
    while j < chars.len() && !chars[j].is_whitespace() { j += 1; }
    j
}

impl TextEdit {
    pub fn new(text: &str) -> Self {
        let n = text.chars().count();
        TextEdit { text: text.to_string(), cursor: n, anchor: None, undo_stack: Vec::new(), redo_stack: Vec::new() }
    }
    pub fn selection(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        if a == self.cursor {
            return None;
        }
        Some((a.min(self.cursor), a.max(self.cursor)))
    }
    pub fn selected_text(&self) -> String {
        match self.selection() {
            Some((lo, hi)) => self.text.chars().skip(lo).take(hi - lo).collect(),
            None => String::new(),
        }
    }
    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.text.chars().count();
    }
    fn checkpoint(&mut self) {
        if self.undo_stack.last().map(|(t, _)| t.as_str())
            == Some(self.text.as_str()) { return; }
        self.undo_stack.push((self.text.clone(), self.cursor));
        if self.undo_stack.len() > 100 { self.undo_stack.remove(0); }
        self.redo_stack.clear();
    }
    pub fn can_undo(&self) -> bool { !self.undo_stack.is_empty() }
    pub fn can_redo(&self) -> bool { !self.redo_stack.is_empty() }
    pub fn undo(&mut self) -> bool {
        let Some((text, cursor)) = self.undo_stack.pop() else { return false };
        self.redo_stack.push((std::mem::replace(&mut self.text, text), self.cursor));
        self.cursor = cursor.min(self.text.chars().count());
        self.anchor = None;
        true
    }
    pub fn redo(&mut self) -> bool {
        let Some((text, cursor)) = self.redo_stack.pop() else { return false };
        self.undo_stack.push((std::mem::replace(&mut self.text, text), self.cursor));
        self.cursor = cursor.min(self.text.chars().count());
        self.anchor = None;
        true
    }
    /// Ctrl+Left/Right: move by word, optionally extending
    /// the selection (Shift).
    pub fn move_word(&mut self, forward: bool, extend: bool) {
        if extend && self.anchor.is_none() { self.anchor = Some(self.cursor); }
        self.cursor = if forward {
            word_right(&self.text, self.cursor)
        } else {
            word_left(&self.text, self.cursor)
        };
        if !extend { self.anchor = None; }
    }
    /// Ctrl+Backspace / Ctrl+Delete.
    pub fn delete_word(&mut self, forward: bool) -> bool {
        if self.selection().is_some() { return self.delete_selection(); }
        let to = if forward {
            word_right(&self.text, self.cursor)
        } else {
            word_left(&self.text, self.cursor)
        };
        if to == self.cursor { return false; }
        self.checkpoint();
        let (lo, hi) = (to.min(self.cursor), to.max(self.cursor));
        self.text = self.text.chars().enumerate()
            .filter(|(i, _)| *i < lo || *i >= hi)
            .map(|(_, c)| c).collect();
        self.cursor = lo;
        true
    }
    pub fn delete_selection(&mut self) -> bool {
        let Some((lo, hi)) = self.selection() else { return false };
        self.checkpoint();
        let kept: String = self.text.chars().enumerate().filter(|(i, _)| *i < lo || *i >= hi).map(|(_, c)| c).collect();
        self.text = kept;
        self.cursor = lo;
        self.anchor = None;
        true
    }
    /// Keyboard editing in the char-index model (hosts call
    /// this for every decoded key that is not Enter/Escape,
    /// which keep their host meaning). Returns true when the
    /// text changed.
    pub fn handle_key(&mut self, key: &crate::Key) -> bool {
        use crate::Key;
        match key {
            Key::Char(c) => {
                self.insert_text(&c.to_string());
                true
            }
            Key::Backspace => {
                if self.delete_selection() {
                    return true;
                }
                if self.cursor > 0 {
                    self.checkpoint();
                    self.cursor -= 1;
                    let pos = self.cursor;
                    self.cursor = pos;
                    // Delete the char now at the cursor.
                    let kept: String = self.text.chars().enumerate().filter(|(i, _)| *i != pos).map(|(_, c)| c).collect();
                    self.text = kept;
                    true
                } else {
                    false
                }
            }
            Key::Delete => {
                if self.delete_selection() {
                    return true;
                }
                let n = self.text.chars().count();
                if self.cursor < n {
                    self.checkpoint();
                    let pos = self.cursor;
                    let kept: String = self.text.chars().enumerate().filter(|(i, _)| *i != pos).map(|(_, c)| c).collect();
                    self.text = kept;
                    true
                } else {
                    false
                }
            }
            Key::Left => {
                if self.cursor > 0 {
                    self.checkpoint();
                    self.cursor -= 1;
                }
                self.anchor = None;
                false
            }
            Key::Right => {
                if self.cursor < self.text.chars().count() {
                    self.cursor += 1;
                }
                self.anchor = None;
                false
            }
            Key::Home => {
                self.cursor = 0;
                self.anchor = None;
                false
            }
            Key::End => {
                self.cursor = self.text.chars().count();
                self.anchor = None;
                false
            }
            _ => false,
        }
    }

    pub fn insert_text(&mut self, s: &str) {
        if s.is_empty() { return; }
        self.checkpoint();
        // Raw selection removal: delete_selection would
        // checkpoint again (guarded, but keep it obvious).
        if let Some((lo, hi)) = self.selection() {
            self.text = self.text.chars().enumerate()
                .filter(|(i, _)| *i < lo || *i >= hi)
                .map(|(_, c)| c).collect();
            self.cursor = lo;
            self.anchor = None;
        }
        let mut chars: Vec<char> = self.text.chars().collect();
        let pos = self.cursor.min(chars.len());
        for (i, c) in s.chars().enumerate() {
            chars.insert(pos + i, c);
        }
        self.cursor = pos + s.chars().count();
        self.text = chars.into_iter().collect();
        self.anchor = None;
    }
    /// The standard edit-menu items for this field (item I1):
    /// Paste is the only item whose enabled state depends on
    /// the outside world; the host passes the clipboard probe.
    pub fn edit_menu_items(&self, clipboard_has_text: bool) -> Vec<crate::menu::MenuItem> {
        let has_sel = self.selection().is_some();
        vec![
            if self.can_undo() { crate::menu::MenuItem::new("Undo", "edit:undo") } else { crate::menu::MenuItem::disabled("Undo", "edit:undo") },
            if self.can_redo() { crate::menu::MenuItem::new("Redo", "edit:redo") } else { crate::menu::MenuItem::disabled("Redo", "edit:redo") },
            crate::menu::MenuItem::separator(),
            if has_sel { crate::menu::MenuItem::new("Cut", "edit:cut") } else { crate::menu::MenuItem::disabled("Cut", "edit:cut") },
            if has_sel { crate::menu::MenuItem::new("Copy", "edit:copy") } else { crate::menu::MenuItem::disabled("Copy", "edit:copy") },
            if clipboard_has_text { crate::menu::MenuItem::new("Paste", "edit:paste") } else { crate::menu::MenuItem::disabled("Paste", "edit:paste") },
            crate::menu::MenuItem::separator(),
            crate::menu::MenuItem::new("Select All", "edit:select-all"),
        ]
    }
    /// Apply an edit-menu action. Returns true when the text
    /// changed (host should redraw + persist).
    pub fn apply_edit_action(&mut self, action: &str, clip: &Clipboard, conn: &Conn) -> bool {
        match action {
            "edit:cut" => {
                let sel = self.selected_text();
                if sel.is_empty() {
                    return false;
                }
                clip.set_text(conn, &sel);
                self.delete_selection();
                true
            }
            "edit:copy" => {
                let sel = self.selected_text();
                if !sel.is_empty() {
                    clip.set_text(conn, &sel);
                }
                false
            }
            "edit:paste" => match clip.get_text(conn) {
                Some(t) if !t.is_empty() => {
                    self.insert_text(&t.replace('\n', " "));
                    true
                }
                _ => false,
            },
            "edit:undo" => self.undo(),
            "edit:redo" => self.redo(),
            "edit:select-all" => {
                self.select_all();
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn latin1_string_target() {
        assert_eq!(latin1_encode("café — x"), b"caf\xe9 ? x".to_vec());
        assert_eq!(latin1_decode(b"caf\xe9"), "café");
        assert_eq!(latin1_decode(&latin1_encode("plain")), "plain");
    }
    #[test]
    fn undo_redo_and_word_ops() {
        let mut e = TextEdit::new("hello brave world");
        e.select_all();
        e.insert_text("x");
        assert_eq!(e.text, "x");
        assert!(e.undo());
        assert_eq!(e.text, "hello brave world");
        assert!(e.redo());
        assert_eq!(e.text, "x");
        let mut e = TextEdit::new("hello brave world");
        e.move_word(false, false);
        assert_eq!(e.cursor, 12);
        assert!(e.delete_word(true));
        assert_eq!(e.text, "hello brave ");
        assert!(e.undo());
        assert_eq!(e.text, "hello brave world");
        assert_eq!(word_left("a  b", 4), 3);
        assert_eq!(word_right("a  b", 1), 4);
    }
}
