// SPDX-License-Identifier: GPL-3.0-or-later
//! Minimal ICCCM clipboard for the ecosystem apps (item I1):
//! the apps previously had NO copy/paste at all. `Clipboard`
//! owns an unmapped helper window; `set_text` takes CLIPBOARD
//! ownership and answers SelectionRequest events (hosts route
//! events through `handle_event`); `get_text` performs a
//! conversion request and pumps events briefly until the
//! SelectionNotify arrives. Text-only (UTF8_STRING/STRING),
//! which is all the DE's own fields need.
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
}

fn intern(conn: &Conn, name: &[u8]) -> Atom {
    conn.intern_atom(false, name).ok().and_then(|c| c.reply().ok()).map(|r| r.atom).unwrap_or(0)
}

impl Clipboard {
    pub fn new(conn: &Conn, screen: usize, root: Window) -> Option<Clipboard> {
        let win = markhor_x11::create_window(conn, root, -10, -10, 1, 1, EventMask::NO_EVENT, false).ok()?;
        Some(Clipboard {
            win,
            clipboard: intern(conn, b"CLIPBOARD"),
            utf8: intern(conn, b"UTF8_STRING"),
            targets: intern(conn, b"TARGETS"),
            prop: intern(conn, b"MARKHOR_CLIP_TEXT"),
            text: std::cell::RefCell::new(String::new()),
        })
    }

    pub fn window(&self) -> Window {
        self.win
    }

    pub fn set_text(&self, conn: &Conn, text: &str) {
        *self.text.borrow_mut() = text.to_string();
        let _ = conn.set_selection_owner(self.win, self.clipboard, Time::CURRENT_TIME);
        let _ = conn.flush();
    }

    /// Answer SelectionRequest events for our helper window.
    /// Returns true when the event was ours.
    pub fn handle_event(&self, conn: &Conn, event: &Event) -> bool {
        if let Event::SelectionRequest(e) = event {
            if e.owner != self.win {
                return false;
            }
            let mut prop = e.property;
            if e.target == self.targets {
                let atoms: Vec<u8> = [self.targets, self.utf8, u32::from(AtomEnum::STRING)]
                    .iter()
                    .flat_map(|a| a.to_ne_bytes())
                    .collect();
                let _ = conn.change_property(PropMode::REPLACE, e.requestor, e.property, AtomEnum::ATOM, 32, 3, &atoms);
            } else if e.target == self.utf8 || e.target == u32::from(AtomEnum::STRING) {
                let text = self.text.borrow();
                let _ = conn.change_property(PropMode::REPLACE, e.requestor, e.property, e.target, 8, text.len() as u32, text.as_bytes());
            } else {
                prop = 0; // refuse unsupported targets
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
            if e.selection == self.clipboard {
                self.text.borrow_mut().clear();
            }
            return true;
        }
        false
    }

    /// Fetch the current CLIPBOARD text (from any owner,
    /// including ourselves). Pumps events for up to ~400 ms;
    /// SelectionRequests aimed at us are answered on the way.
    pub fn get_text(&self, conn: &Conn) -> Option<String> {
        let _ = conn.convert_selection(self.win, self.clipboard, self.utf8, self.prop, Time::CURRENT_TIME);
        let _ = conn.flush();
        let start = std::time::Instant::now();
        while start.elapsed().as_millis() < 400 {
            match conn.poll_for_event() {
                Ok(Some(ev)) => {
                    if self.handle_event(conn, &ev) {
                        continue;
                    }
                    if let Event::SelectionNotify(e) = ev {
                        if e.requestor != self.win || e.property == 0 {
                            return None;
                        }
                        let reply = conn.get_property(false, self.win, self.prop, AtomEnum::ANY, 0, 1_000_000).ok()?.reply().ok()?;
                        let _ = conn.delete_property(self.win, self.prop);
                        return String::from_utf8(reply.value).ok();
                    }
                }
                Ok(None) => std::thread::sleep(std::time::Duration::from_millis(10)),
                Err(_) => return None,
            }
        }
        None
    }
}

/// Text + cursor + selection anchor for single/multi-line
/// fields. All indices are CHAR indices (matching edit_line).
#[derive(Clone, Debug, Default)]
pub struct TextEdit {
    pub text: String,
    pub cursor: usize,
    pub anchor: Option<usize>,
}

impl TextEdit {
    pub fn new(text: &str) -> Self {
        let n = text.chars().count();
        TextEdit { text: text.to_string(), cursor: n, anchor: None }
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
    pub fn delete_selection(&mut self) -> bool {
        let Some((lo, hi)) = self.selection() else { return false };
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
        self.delete_selection();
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
            "edit:select-all" => {
                self.select_all();
                false
            }
            _ => false,
        }
    }
}
