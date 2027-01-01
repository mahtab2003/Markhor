// SPDX-License-Identifier: GPL-3.0-or-later
//! v0.0.17 F2-A shared per-app scaffolding (copied into each of
//! the five apps this workstream owns, since markhor-appkit is owned
//! by another workstream): a text field with selection + undo,
//! Cmd/Ctrl shortcut decoding, in-window prompt/confirm dialogs,
//! and the user-selectable colour swatch data. All visual values
//! come from markhor-theme tokens; the swatch hexes are user data
//! (the colour a calendar/list/sticky *is*), like the Settings
//! accent palette, not theme values.

use markhor_appkit::{Hits, Key};
use markhor_theme::{Metrics, Theme};

/// User-selectable colour swatches (name, hex). Stored by name in
/// each app's store so a future palette change re-skins old data.
#[allow(dead_code)]
pub const SWATCHES: [(&str, &str); 8] = [
    ("red", "#ff453a"),
    ("orange", "#ff9f0a"),
    ("yellow", "#ffd60a"),
    ("green", "#30d158"),
    ("teal", "#64d2ff"),
    ("blue", "#0a84ff"),
    ("purple", "#bf5af2"),
    ("pink", "#ff375f"),
];

#[allow(dead_code)]
pub fn swatch_hex(name: &str) -> &'static str {
    SWATCHES
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, h)| *h)
        .unwrap_or(SWATCHES[5].1)
}

#[allow(dead_code)]
pub fn swatch_rgba(name: &str) -> markhor_theme::Rgba {
    markhor_theme::Rgba::rgb(swatch_hex(name))
}

/// Cmd (Super/Mod4) and Ctrl both act as the macOS Command key.
/// Returns the lowercase letter for a Cmd/Ctrl+letter press.
pub fn shortcut_letter(state: u16, key: &Key) -> Option<char> {
    let ctrl = state & 4 != 0;
    let sup = state & 64 != 0;
    if !(ctrl || sup) {
        return None;
    }
    match key {
        Key::Char(c) if c.is_ascii_alphabetic() => Some(c.to_ascii_lowercase()),
        _ => None,
    }
}

pub fn shift_held(state: u16) -> bool {
    state & 1 != 0
}

/// A single-line (or, with `multiline`, multi-line) editable
/// text with a byte cursor, a selection anchor, and undo/redo
/// stacks. Snapshot coalescing: consecutive typing within
/// 900 ms is one undo step, like macOS.
#[derive(Clone)]
pub struct Field {
    pub text: String,
    pub cursor: usize,
    pub anchor: Option<usize>,
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
    last_snap: Option<std::time::Instant>,
    last_was_typing: bool,
}

impl Default for Field {
    fn default() -> Self {
        Field::new("")
    }
}

impl Field {
    pub fn new(text: &str) -> Field {
        Field {
            text: text.to_string(),
            cursor: text.len(),
            anchor: None,
            undo: Vec::new(),
            redo: Vec::new(),
            last_snap: None,
            last_was_typing: false,
        }
    }

    pub fn set(&mut self, text: &str) {
        *self = Field::new(text);
    }

    pub fn sel(&self) -> Option<(usize, usize)> {
        let a = self.anchor?;
        if a == self.cursor {
            None
        } else {
            Some((a.min(self.cursor), a.max(self.cursor)))
        }
    }

    fn snap(&mut self, typing: bool) {
        let now = std::time::Instant::now();
        let coalesce = typing
            && self.last_was_typing
            && self
                .last_snap
                .map(|t| now.duration_since(t).as_millis() < 900)
                .unwrap_or(false);
        if !coalesce {
            self.undo.push((self.text.clone(), self.cursor));
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last_snap = Some(now);
        self.last_was_typing = typing;
    }

    fn delete_sel_raw(&mut self) -> bool {
        // 2026-12-20 audit (Calendar Ctrl+F dropped the
        // first typed character): select_all() on an EMPTY
        // field leaves anchor=Some(0) with cursor 0, so
        // sel() is None here -- but the anchor must still
        // die, or the first inserted character becomes a
        // 1-char selection that the SECOND keystroke then
        // deletes ("Dentist" -> "entist").
        let Some((lo, hi)) = self.sel() else {
            self.anchor = None;
            return false;
        };
        self.text.drain(lo..hi);
        self.cursor = lo;
        self.anchor = None;
        true
    }

    /// Insert text replacing any selection (one undo step).
    pub fn insert(&mut self, s: &str) {
        self.snap(false);
        self.delete_sel_raw();
        self.text.insert_str(self.cursor, s);
        self.cursor += s.len();
    }

    pub fn select_all(&mut self) {
        self.anchor = Some(0);
        self.cursor = self.text.len();
    }

    pub fn undo(&mut self) -> bool {
        let Some((text, cursor)) = self.undo.pop() else {
            return false;
        };
        self.redo.push((self.text.clone(), self.cursor));
        self.text = text;
        self.cursor = cursor.min(self.text.len());
        self.anchor = None;
        self.last_was_typing = false;
        true
    }

    pub fn redo(&mut self) -> bool {
        let Some((text, cursor)) = self.redo.pop() else {
            return false;
        };
        self.undo.push((self.text.clone(), self.cursor));
        self.text = text;
        self.cursor = cursor.min(self.text.len());
        self.anchor = None;
        self.last_was_typing = false;
        true
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// Edit-menu actions: edit:cut/copy/paste/select-all/undo/redo.
    /// Returns true when the text changed.
    pub fn edit_action(
        &mut self,
        action: &str,
        clip: &markhor_appkit::Clipboard,
        conn: &markhor_appkit::Conn,
    ) -> bool {
        match action {
            "edit:cut" => {
                let Some((lo, hi)) = self.sel() else {
                    return false;
                };
                let s = self.text[lo..hi].to_string();
                clip.set_text(conn, &s);
                self.snap(false);
                self.delete_sel_raw();
                true
            }
            "edit:copy" => {
                if let Some((lo, hi)) = self.sel() {
                    let s = self.text[lo..hi].to_string();
                    clip.set_text(conn, &s);
                }
                false
            }
            "edit:paste" => match clip.get_text(conn) {
                Some(t) if !t.is_empty() => {
                    self.insert(&t);
                    true
                }
                _ => false,
            },
            "edit:select-all" => {
                self.select_all();
                false
            }
            "edit:undo" => self.undo(),
            "edit:redo" => self.redo(),
            _ => false,
        }
    }

    fn prev_char(&self, pos: usize) -> usize {
        self.text[..pos]
            .chars()
            .last()
            .map(|c| pos - c.len_utf8())
            .unwrap_or(0)
    }
    fn next_char(&self, pos: usize) -> usize {
        self.text[pos..]
            .chars()
            .next()
            .map(|c| pos + c.len_utf8())
            .unwrap_or(pos)
    }
    fn line_start(&self, pos: usize) -> usize {
        self.text[..pos].rfind('\n').map(|i| i + 1).unwrap_or(0)
    }
    fn line_end(&self, pos: usize) -> usize {
        self.text[pos..]
            .find('\n')
            .map(|i| pos + i)
            .unwrap_or(self.text.len())
    }

    /// Keyboard editing. `shift` extends the selection on cursor
    /// keys. Returns true when the text changed (cursor-only
    /// moves return false; hosts redraw regardless).
    pub fn key(&mut self, key: &Key, shift: bool) -> bool {
        match key {
            Key::Char(c) => {
                self.snap(true);
                self.delete_sel_raw();
                self.text.insert(self.cursor, *c);
                self.cursor += c.len_utf8();
                true
            }
            Key::Enter => {
                self.insert("\n");
                true
            }
            Key::Tab => {
                self.insert("  ");
                true
            }
            Key::Backspace => {
                if self.sel().is_some() {
                    self.snap(false);
                    self.delete_sel_raw();
                    true
                } else if self.cursor > 0 {
                    self.snap(false);
                    let p = self.prev_char(self.cursor);
                    self.text.drain(p..self.cursor);
                    self.cursor = p;
                    true
                } else {
                    false
                }
            }
            Key::Delete => {
                if self.sel().is_some() {
                    self.snap(false);
                    self.delete_sel_raw();
                    true
                } else if self.cursor < self.text.len() {
                    self.snap(false);
                    let n = self.next_char(self.cursor);
                    self.text.drain(self.cursor..n);
                    true
                } else {
                    false
                }
            }
            Key::Left | Key::Right | Key::Home | Key::End | Key::Up | Key::Down => {
                if shift && self.anchor.is_none() {
                    self.anchor = Some(self.cursor);
                }
                let target = match key {
                    Key::Left => {
                        if !shift {
                            if let Some((lo, _)) = self.sel() {
                                lo
                            } else {
                                self.prev_char(self.cursor)
                            }
                        } else {
                            self.prev_char(self.cursor)
                        }
                    }
                    Key::Right => {
                        if !shift {
                            if let Some((_, hi)) = self.sel() {
                                hi
                            } else {
                                self.next_char(self.cursor)
                            }
                        } else {
                            self.next_char(self.cursor)
                        }
                    }
                    Key::Home => self.line_start(self.cursor),
                    Key::End => self.line_end(self.cursor),
                    Key::Up => {
                        let ls = self.line_start(self.cursor);
                        if ls == 0 {
                            0
                        } else {
                            let col = self.cursor - ls;
                            let prev_end = ls - 1;
                            let prev_start = self.line_start(prev_end);
                            (prev_start + col).min(prev_end)
                        }
                    }
                    _ => {
                        // Down
                        let le = self.line_end(self.cursor);
                        if le >= self.text.len() {
                            self.text.len()
                        } else {
                            let col = self.cursor - self.line_start(self.cursor);
                            let ns = le + 1;
                            (ns + col).min(self.line_end(ns))
                        }
                    }
                };
                // Keep the cursor on a char boundary.
                let mut t = target.min(self.text.len());
                while t > 0 && !self.text.is_char_boundary(t) {
                    t -= 1;
                }
                self.cursor = t;
                if !shift {
                    self.anchor = None;
                }
                false
            }
            Key::Escape => false,
            // v0.0.224: page keys scroll views, not text.
            Key::PageUp | Key::PageDown | Key::Menu => false,
        }
    }
}

/// Draw a Field as a one-line text field with a selection
/// highlight (markhor_appkit::text_field draws text+caret; the
/// selection band is overlaid from the same measurements).
#[allow(clippy::too_many_arguments)]
pub fn draw_field(
    ctx: &cairo::Context,
    hits: &mut Hits,
    x: i32,
    y: i32,
    w: i32,
    field: &Field,
    focused: bool,
    placeholder: &str,
    action: &str,
    m: &Metrics,
    t: &Theme,
) {
    markhor_appkit::text_field(
        ctx,
        hits,
        x,
        y,
        w,
        &field.text,
        field.cursor,
        focused,
        placeholder,
        action,
        m,
        t,
    );
    if let Some((lo, hi)) = field.sel() {
        let size = m.font_size;
        let before = &field.text[..field.cursor.min(field.text.len())];
        let (bw, _) =
            markhor_render::text_size(ctx, &m.font_family, size, markhor_render::Weight::Normal, before);
        let (lw, _) = markhor_render::text_size(
            ctx,
            &m.font_family,
            size,
            markhor_render::Weight::Normal,
            &field.text[..lo],
        );
        let (hw, _) = markhor_render::text_size(
            ctx,
            &m.font_family,
            size,
            markhor_render::Weight::Normal,
            &field.text[..hi],
        );
        let (band_x, band_y, band_w, band_h, _scroll) =
            markhor_appkit::text_field_selection_band(x, y, w, lw, hw, bw, m);
        ctx.save().unwrap();
        ctx.rectangle(x as f64, y as f64, w as f64, m.field_height as f64);
        ctx.clip();
        markhor_render::set(ctx, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::TEXT_SELECTION_ALPHA));
        ctx.rectangle(band_x, band_y, band_w, band_h);
        let _ = ctx.fill();
        ctx.restore().unwrap();
    }
}

/// In-window modal: a text prompt (rename/new…) or a confirm.
/// `kind` is an opaque action string the host dispatches on OK.
pub struct Dialog {
    pub title: String,
    pub message: String,
    pub kind: String,
    pub field: Option<Field>,
    pub ok_label: String,
}

impl Dialog {
    pub fn prompt(title: &str, label: &str, initial: &str, kind: &str) -> Dialog {
        Dialog {
            title: title.into(),
            message: label.into(),
            kind: kind.into(),
            field: Some(Field::new(initial)),
            ok_label: "OK".into(),
        }
    }
    pub fn confirm(title: &str, message: &str, kind: &str, ok_label: &str) -> Dialog {
        Dialog {
            title: title.into(),
            message: message.into(),
            kind: kind.into(),
            field: None,
            ok_label: ok_label.into(),
        }
    }
}

/// v0.0.166 dialog geometry: the modal is sized to its
/// measured content instead of the old fixed 380x150/168
/// box whose message ellipsised after 2 lines (a confirm
/// carrying a long list name truncated). Width grows to
/// the widest of title / message / prompt-field ink and
/// the measured Cancel/OK buttons, capped inside the
/// window (spacing_lg margins); the message then wraps
/// at that width and the height grows by its wrapped
/// height, capped inside the window the same way. Only
/// a message that cannot fit even the capped box
/// ellipsises (msg_max_lines > 0 then). Short dialogs
/// keep the exact old geometry. All margins/gaps are
/// spacing tokens; the 20 px content inset and the
/// title/message offsets are the established dialog
/// layout, unchanged.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DialogGeom {
    pub dx: i32,
    pub dy: i32,
    pub dw: i32,
    pub dh: i32,
    pub inner_w: i32,
    pub msg_w: i32,
    pub msg_h: i32,
    pub msg_lines: i32,
    /// 0 = unlimited (message fits whole); >0 only when
    /// the capped height forces an ellipsis.
    pub msg_max_lines: i32,
    pub field_y: i32,
    pub buttons_y: i32,
    pub cancel_x: i32,
    pub cancel_w: i32,
    pub ok_x: i32,
    pub ok_w: i32,
}

const DLG_INSET: i32 = 20;
const DLG_TITLE_Y: i32 = 16;
const DLG_MSG_Y: i32 = 46;

/// Pure sizing from measured ink widths (ceil px) and
/// the message line height; dialog_geometry measures
/// and then corrects msg_h/dh with the real wrapped
/// height at the chosen width.
#[allow(clippy::too_many_arguments)]
pub fn dialog_size(
    w: i32,
    h: i32,
    has_field: bool,
    title_w: i32,
    msg_w: i32,
    msg_line_h: i32,
    field_w: i32,
    cancel_label_w: i32,
    ok_label_w: i32,
    m: &Metrics,
) -> DialogGeom {
    let gap = m.spacing_sm.max(0);
    let cancel_w = 100.max(cancel_label_w.max(0));
    let ok_w = 92.max(ok_label_w.max(0));
    let inner_need = (380 - 2 * DLG_INSET)
        .max(title_w.max(0))
        .max(msg_w.max(0))
        .max(field_w.max(0))
        .max(cancel_w + gap + ok_w);
    let dw_cap = (w - 2 * m.spacing_lg.max(0)).max(120);
    let dw = (inner_need + 2 * DLG_INSET).min(dw_cap);
    let inner_w = (dw - 2 * DLG_INSET).max(40);
    // Buttons shrink only in a degenerate capped window
    // so both always stay inside the content inset.
    let (cancel_w, ok_w) = if cancel_w + gap + ok_w > inner_w {
        let avail = (inner_w - gap).max(40);
        let ok = ok_w.min(avail / 2).max(20);
        ((avail - ok).max(20), ok)
    } else {
        (cancel_w, ok_w)
    };
    let line_h = msg_line_h.max(1);
    let lines = ((msg_w.max(0) + inner_w - 1) / inner_w).max(1);
    let mut g = DialogGeom {
        dx: (w - dw) / 2,
        dy: 0,
        dw,
        dh: 0,
        inner_w,
        msg_w: msg_w.max(0),
        msg_h: lines * line_h,
        msg_lines: lines,
        msg_max_lines: 0,
        field_y: 0,
        buttons_y: 0,
        cancel_x: 0,
        cancel_w,
        ok_x: 0,
        ok_w,
    };
    dialog_finish(&mut g, w, h, has_field, line_h, m);
    g
}

/// Place field/buttons/bottom from g.msg_h (shared by
/// the estimate above and the measured correction).
fn dialog_finish(g: &mut DialogGeom, w: i32, h: i32, has_field: bool, line_h: i32, m: &Metrics) {
    let gap = m.spacing_sm.max(0);
    let old_dh = if has_field { 168 } else { 150 };
    let msg_bottom = DLG_MSG_Y + g.msg_h;
    g.field_y = if has_field {
        78.max(msg_bottom + gap)
    } else {
        0
    };
    let content_bottom = if has_field {
        g.field_y + m.field_height.max(0)
    } else {
        msg_bottom
    };
    // Buttons keep the old bottom-anchored row unless
    // the content pushes them down (spacing_lg clear).
    let buttons_y = (old_dh - 44).max(content_bottom + m.spacing_lg.max(0));
    let dh_cap = (h - 2 * m.spacing_lg.max(0)).max(80);
    let mut dh = buttons_y + 44;
    if dh > dh_cap {
        // Capped: shrink the message area (it ellipsises
        // past msg_max_lines) so field/buttons stay in.
        dh = dh_cap;
        let buttons_y = dh - 44;
        let avail = if has_field {
            buttons_y - m.spacing_lg.max(0) - m.field_height.max(0) - gap - DLG_MSG_Y
        } else {
            buttons_y - m.spacing_lg.max(0) - DLG_MSG_Y
        };
        let fit_lines = (avail / line_h.max(1)).max(1);
        if fit_lines < g.msg_lines {
            g.msg_max_lines = fit_lines;
            g.msg_h = fit_lines * line_h.max(1);
        }
        g.field_y = if has_field {
            DLG_MSG_Y + g.msg_h + gap
        } else {
            0
        };
        g.buttons_y = buttons_y;
    } else {
        g.buttons_y = buttons_y;
    }
    g.dh = dh;
    g.dx = (w - g.dw) / 2;
    g.dy = ((h - dh) / 3).clamp(
        m.spacing_sm.max(0),
        (h - dh - m.spacing_sm.max(0)).max(m.spacing_sm.max(0)),
    );
    g.ok_x = g.dw - DLG_INSET - g.ok_w;
    g.cancel_x = g.ok_x - gap - g.cancel_w;
}

/// Measured geometry for `dlg` in a w x h window.
pub fn dialog_geometry(
    ctx: &cairo::Context,
    w: i32,
    h: i32,
    dlg: &Dialog,
    m: &Metrics,
) -> DialogGeom {
    let ink = |size: f64, weight: markhor_render::Weight, s: &str| {
        markhor_render::text_size(ctx, &m.font_family, size, weight, s)
    };
    let title_w = ink(m.heading_font_size, markhor_render::Weight::Semibold, &dlg.title)
        .0
        .ceil() as i32;
    let (msg_wf, _) = ink(m.font_size, markhor_render::Weight::Normal, &dlg.message);
    let line_h = ink(m.font_size, markhor_render::Weight::Normal, "Ag").1.ceil() as i32;
    let field_w = dlg
        .field
        .as_ref()
        .map(|f| {
            ink(m.font_size, markhor_render::Weight::Normal, &f.text).0.ceil() as i32
                + 2 * m.row_padding_x.max(0)
                + m.spacing_xs.max(0)
        })
        .unwrap_or(0);
    let mut g = dialog_size(
        w,
        h,
        dlg.field.is_some(),
        title_w,
        msg_wf.ceil() as i32,
        line_h,
        field_w,
        markhor_appkit::button_width(ctx, "Cancel", m),
        markhor_appkit::button_width(ctx, &dlg.ok_label, m),
        m,
    );
    // Word wrap can need a line more than the width
    // estimate; grow to the real wrapped height.
    let (wrapped_h, lines, _) = markhor_render::wrapped_text_height(
        ctx,
        g.inner_w as f64,
        &m.font_family,
        m.font_size,
        markhor_render::Weight::Normal,
        &dlg.message,
        0,
    );
    g.msg_lines = lines.max(1);
    g.msg_h = (wrapped_h.ceil() as i32).max(line_h);
    dialog_finish(&mut g, w, h, dlg.field.is_some(), line_h, m);
    g
}

/// Draw the modal over the window; registers dlg:ok / dlg:cancel
/// / dlg:field hits. Call last in draw() so hits win.
pub fn draw_dialog(
    ctx: &cairo::Context,
    hits: &mut Hits,
    w: i32,
    h: i32,
    dlg: &Dialog,
    m: &Metrics,
    t: &Theme,
) {
    markhor_render::set(
        ctx,
        t.colors
            .c(&t.colors.shadow)
            .with_alpha(m.mc_dim_alpha + 0.15),
    );
    ctx.rectangle(0.0, 0.0, w as f64, h as f64);
    let _ = ctx.fill();
    let g = dialog_geometry(ctx, w, h, dlg, m);
    let (dx, dy, dw, dh) = (g.dx, g.dy, g.dw, g.dh);
    markhor_render::fill_rounded(
        ctx,
        dx as f64,
        dy as f64,
        dw as f64,
        dh as f64,
        m.window_radius,
        t.colors.c(&t.colors.menu_background)
            .with_alpha(m.popup_card_alpha(false)),
    );
    markhor_render::stroke_rounded(
        ctx,
        dx as f64,
        dy as f64,
        dw as f64,
        dh as f64,
        m.window_radius,
        t.colors.c(&t.colors.border),
        1.0,
    );
    markhor_render::draw_text_box(
        ctx,
        (dx + DLG_INSET) as f64,
        (dy + DLG_TITLE_Y) as f64,
        g.inner_w as f64,
        &m.font_family,
        m.heading_font_size,
        markhor_render::Weight::Semibold,
        t.colors.c(&t.colors.text),
        &dlg.title,
        false,
    );
    markhor_render::draw_text_multiline(
        ctx,
        (dx + DLG_INSET) as f64,
        (dy + DLG_MSG_Y) as f64,
        g.inner_w as f64,
        &m.font_family,
        m.font_size,
        markhor_render::Weight::Normal,
        t.colors.c(&t.colors.text_secondary),
        &dlg.message,
        g.msg_max_lines,
        false,
    );
    if let Some(f) = &dlg.field {
        draw_field(
            ctx,
            hits,
            dx + DLG_INSET,
            dy + g.field_y,
            g.inner_w,
            f,
            true,
            "",
            "dlg:field",
            m,
            t,
        );
    }
    let by = dy + g.buttons_y;
    markhor_appkit::button(
        ctx,
        hits,
        dx + g.cancel_x,
        by,
        g.cancel_w,
        "Cancel",
        false,
        "dlg:cancel",
        m,
        t,
    );
    markhor_appkit::button(
        ctx,
        hits,
        dx + g.ok_x,
        by,
        g.ok_w,
        &dlg.ok_label,
        true,
        "dlg:ok",
        m,
        t,
    );
}

/// Slug for filenames: lowercase alnum + dashes.
pub fn slug(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out = out.trim_matches('-').to_string();
    if out.is_empty() {
        "untitled".into()
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_selection_and_undo() {
        let mut f = Field::new("hello world");
        f.select_all();
        assert_eq!(f.sel(), Some((0, 11)));
        f.insert("bye");
        assert_eq!(f.text, "bye");
        assert!(f.undo());
        assert_eq!(f.text, "hello world");
        assert!(f.redo());
        assert_eq!(f.text, "bye");
        // Shift+Left extends selection.
        let mut g = Field::new("abc");
        g.key(&Key::Left, true);
        g.key(&Key::Left, true);
        assert_eq!(g.sel(), Some((1, 3)));
        g.key(&Key::Backspace, false);
        assert_eq!(g.text, "a");
    }

    #[test]
    fn select_all_on_empty_keeps_first_typed_char() {
        // 2026-12-20 audit S13-098: Ctrl+F (select_all on an
        // empty query) then typing lost the first character.
        let mut f = Field::new("");
        f.select_all();
        for c in "Dentist".chars() { f.key(&Key::Char(c), c.is_uppercase()); }
        assert_eq!(f.text, "Dentist");
        // Same through insert() (paste path).
        let mut g = Field::new("");
        g.select_all();
        g.insert("A");
        g.key(&Key::Char('b'), false);
        assert_eq!(g.text, "Ab");
    }

    #[test]
    fn shortcut_needs_cmd_or_ctrl() {
        assert_eq!(shortcut_letter(0, &Key::Char('n')), None);
        assert_eq!(shortcut_letter(4, &Key::Char('n')), Some('n'));
        assert_eq!(shortcut_letter(64, &Key::Char('N')), Some('n'));
        assert_eq!(shortcut_letter(64 | 1, &Key::Char('Z')), Some('z'));
    }

    #[test]
    fn dialog_size_short_keeps_old_geometry() {
        let m = Metrics::default();
        // Short confirm/prompt: exact pre-v0.0.166 box,
        // buttons and field row.
        let g = dialog_size(900, 572, false, 90, 200, 18, 0, 70, 60, &m);
        assert_eq!((g.dw, g.dh, g.dx, g.dy), (380, 150, 260, 140));
        assert_eq!((g.cancel_x, g.cancel_w, g.ok_x, g.ok_w), (160, 100, 268, 92));
        assert_eq!(g.msg_max_lines, 0);
        let g = dialog_size(900, 572, true, 80, 70, 18, 0, 70, 40, &m);
        assert_eq!((g.dw, g.dh, g.field_y, g.buttons_y), (380, 168, 78, 124));
    }

    #[test]
    fn dialog_size_grows_to_long_message_and_wraps_at_cap() {
        let m = Metrics::default();
        // Long list name in the message (700 px ink at
        // font_size 17): the dialog widens so it fits on
        // one line whole, buttons sized to their labels.
        let g = dialog_size(900, 572, false, 110, 700, 24, 0, 90, 95, &m);
        assert_eq!((g.dw, g.inner_w, g.msg_lines, g.msg_max_lines), (740, 700, 1, 0));
        assert_eq!(g.dh, 150);
        assert_eq!((g.cancel_w, g.ok_w), (100, 95));
        assert_eq!(g.ok_x + g.ok_w, g.dw - 20);
        assert!(g.cancel_x >= 20);
        // Wider than the window cap: width caps inside
        // the window, the message wraps and the height
        // grows so every line fits (no ellipsis).
        let g = dialog_size(640, 572, false, 110, 1500, 24, 0, 90, 95, &m);
        assert_eq!(g.dw, 640 - 2 * m.spacing_lg);
        assert_eq!(g.msg_lines, 3);
        assert_eq!(g.msg_max_lines, 0);
        assert_eq!(g.dh, 46 + 3 * 24 + m.spacing_lg + 44);
        assert!(g.dy + g.dh <= 572 - m.spacing_sm);
        // Prompt with a long initial field value widens
        // the same way; field/buttons stay inside.
        let g = dialog_size(900, 572, true, 110, 80, 24, 620, 90, 40, &m);
        assert_eq!((g.dw, g.inner_w), (660, 620));
        assert_eq!((g.field_y, g.dh), (78, 168));
        // Degenerate short window: height caps inside
        // the window and only then does the message
        // ellipsise; buttons remain inside the box.
        let g = dialog_size(640, 220, false, 110, 3000, 24, 0, 90, 95, &m);
        assert_eq!(g.dh, 220 - 2 * m.spacing_lg);
        assert!(g.msg_max_lines > 0 && g.msg_max_lines < g.msg_lines);
        assert!(g.buttons_y + m.button_height < g.dh);
        assert!(g.dy >= m.spacing_sm && g.dy + g.dh <= 220 - m.spacing_sm);
    }
}
