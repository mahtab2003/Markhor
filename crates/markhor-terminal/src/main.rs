// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-terminal — Markhor's own Terminal (R81).
//!
//! Replaces the xfce4-terminal wrapper script (own-apps
//! mandate, amendment 2): a real PTY per tab (openpty +
//! setsid + controlling tty), a VT parser (SGR incl.
//! 256-colour/truecolour, alt screen, scroll regions,
//! bracketed paste, OSC title), 5000-line scrollback,
//! mouse selection -> clipboard + primary, Ctrl+Shift
//! C/V/T/W, wheel scrollback, resize -> TIOCSWINSZ.
//! Mac-like: slim tab bar, profile colours follow the
//! desktop theme (Basic light / Pro dark) or terminal.toml
//! `profile`, shell from terminal.toml `shell` else the
//! styled zsh/bash. No Xfce config is read or written.
//! Honest gaps: no split panes (tabs instead; --split
//! opens a second tab), no sixel/kitty graphics, wide
//! CJK glyphs render single-cell.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::os::unix::io::FromRawFd;

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;

use markhor_appkit::{Hits, Key};
use markhor_theme::LiveTheme;

// ---------- VT core (pure, unit-tested) ----------

#[derive(Clone, Copy, PartialEq, Debug)]
struct Cell {
    ch: char,
    fg: u32, // 0xRRGGBB, u32::MAX = default
    bg: u32,
    bold: bool,
    dim: bool,
    reverse: bool,
}
impl Default for Cell {
    fn default() -> Self {
        Cell { ch: ' ', fg: u32::MAX, bg: u32::MAX, bold: false, dim: false, reverse: false }
    }
}

const PALETTE: [u32; 16] = [
    0x1d1d1f, 0xc0392b, 0x27ae60, 0xb7950b, 0x2471a3, 0x8e44ad, 0x148f77, 0xd5d8dc,
    0x616a6b, 0xec7063, 0x58d68d, 0xf7dc6f, 0x5dade2, 0xbb8fce, 0x48c9b0, 0xfbfbfd,
];

fn color256(n: u32) -> u32 {
    if n < 16 {
        return PALETTE[n as usize];
    }
    if n >= 232 {
        let v = 8 + (n - 232) * 10;
        return (v << 16) | (v << 8) | v;
    }
    let n = n - 16;
    let f = |v: u32| if v == 0 { 0 } else { 55 + v * 40 };
    (f(n / 36) << 16) | (f((n / 6) % 6) << 8) | f(n % 6)
}

struct Term {
    cols: usize,
    rows: usize,
    grid: Vec<Vec<Cell>>,
    alt: Option<Vec<Vec<Cell>>>,
    scrollback: VecDeque<Vec<Cell>>,
    cx: usize,
    cy: usize,
    saved: (usize, usize),
    cur: Cell,
    wrap_pending: bool,
    scroll_top: usize,
    scroll_bot: usize,
    cursor_visible: bool,
    bracketed_paste: bool,
    /// R133: DECCKM application cursor keys (?1 / ESC =).
    app_cursor: bool,
    title: String,
    // parser state
    state: u8, // 0 ground 1 esc 2 csi 3 osc 4 charset
    params: Vec<i64>,
    param_buf: String,
    private: bool,
    osc_buf: Vec<u8>,
    utf8: Vec<u8>,
}

impl Term {
    fn new(cols: usize, rows: usize) -> Term {
        Term {
            cols: cols.max(1),
            rows: rows.max(1),
            grid: vec![vec![Cell::default(); cols.max(1)]; rows.max(1)],
            alt: None,
            scrollback: VecDeque::new(),
            cx: 0,
            cy: 0,
            saved: (0, 0),
            cur: Cell::default(),
            wrap_pending: false,
            scroll_top: 0,
            scroll_bot: rows.saturating_sub(1),
            cursor_visible: true,
            bracketed_paste: false,
            app_cursor: false,
            title: String::new(),
            state: 0,
            params: Vec::new(),
            param_buf: String::new(),
            private: false,
            osc_buf: Vec::new(),
            utf8: Vec::new(),
        }
    }

    fn resize(&mut self, cols: usize, rows: usize) {
        let (cols, rows) = (cols.max(1), rows.max(1));
        if cols == self.cols && rows == self.rows {
            return;
        }
        let mut g = vec![vec![Cell::default(); cols]; rows];
        for y in 0..rows.min(self.rows) {
            for x in 0..cols.min(self.cols) {
                g[y][x] = self.grid[y][x];
            }
        }
        self.grid = g;
        if let Some(alt) = &mut self.alt {
            let mut a = vec![vec![Cell::default(); cols]; rows];
            for y in 0..rows.min(alt.len()) {
                for x in 0..cols.min(alt[y].len()) {
                    a[y][x] = alt[y][x];
                }
            }
            *alt = a;
        }
        self.cols = cols;
        self.rows = rows;
        self.cx = self.cx.min(cols - 1);
        self.cy = self.cy.min(rows - 1);
        self.scroll_top = 0;
        self.scroll_bot = rows - 1;
        self.wrap_pending = false;
    }

    fn scroll_up(&mut self, n: usize) {
        for _ in 0..n {
            if self.scroll_top == 0 && self.alt.is_none() {
                let line = self.grid[0].clone();
                self.scrollback.push_back(line);
                while self.scrollback.len() > 5000 {
                    self.scrollback.pop_front();
                }
            }
            for y in self.scroll_top..self.scroll_bot {
                self.grid[y] = self.grid[y + 1].clone();
            }
            self.grid[self.scroll_bot] = vec![Cell::default(); self.cols];
        }
    }

    fn scroll_down(&mut self, n: usize) {
        for _ in 0..n {
            for y in (self.scroll_top + 1..=self.scroll_bot).rev() {
                self.grid[y] = self.grid[y - 1].clone();
            }
            self.grid[self.scroll_top] = vec![Cell::default(); self.cols];
        }
    }

    fn newline(&mut self) {
        if self.cy == self.scroll_bot {
            self.scroll_up(1);
        } else if self.cy + 1 < self.rows {
            self.cy += 1;
        }
        self.wrap_pending = false;
    }

    fn put_char(&mut self, ch: char) {
        if self.wrap_pending {
            self.cx = 0;
            self.newline();
        }
        if self.cx >= self.cols {
            self.cx = self.cols - 1;
        }
        let mut cell = self.cur;
        cell.ch = ch;
        self.grid[self.cy][self.cx] = cell;
        if self.cx + 1 >= self.cols {
            self.wrap_pending = true;
        } else {
            self.cx += CELL_STEP;
        }
    }

    fn sgr(&mut self) {
        let params = if self.params.is_empty() { vec![0] } else { self.params.clone() };
        let mut i = 0;
        while i < params.len() {
            let p = params[i];
            match p {
                0 => self.cur = Cell::default(),
                1 => self.cur.bold = true,
                2 => self.cur.dim = true,
                7 => self.cur.reverse = true,
                22 => { self.cur.bold = false; self.cur.dim = false; }
                27 => self.cur.reverse = false,
                30..=37 => self.cur.fg = PALETTE[(p - 30) as usize],
                39 => self.cur.fg = u32::MAX,
                40..=47 => self.cur.bg = PALETTE[(p - 40) as usize],
                49 => self.cur.bg = u32::MAX,
                90..=97 => self.cur.fg = PALETTE[(p - 90 + 8) as usize],
                100..=107 => self.cur.bg = PALETTE[(p - 100 + 8) as usize],
                38 | 48 => {
                    let is_fg = p == 38;
                    if i + 2 < params.len() && params[i + 1] == 5 {
                        let c = color256(params[i + 2].clamp(0, 255) as u32);
                        if is_fg { self.cur.fg = c } else { self.cur.bg = c }
                        i += 2;
                    } else if i + 4 < params.len() && params[i + 1] == 2 {
                        let c = ((params[i + 2].clamp(0, 255) as u32) << 16)
                            | ((params[i + 3].clamp(0, 255) as u32) << 8)
                            | (params[i + 4].clamp(0, 255) as u32);
                        if is_fg { self.cur.fg = c } else { self.cur.bg = c }
                        i += 4;
                    }
                }
                _ => {}
            }
            i += 1;
        }
    }

    fn param(&self, idx: usize, default: i64) -> i64 {
        match self.params.get(idx) {
            Some(&v) if v > 0 => v,
            _ => default,
        }
    }

    fn csi(&mut self, fin: u8) {
        if self.private {
            let set = fin == b'h';
            for &p in &self.params.clone() {
                match p {
                    25 => self.cursor_visible = set,
                    1049 | 47 | 1047 => {
                        if set && self.alt.is_none() {
                            self.saved = (self.cx, self.cy);
                            self.alt = Some(std::mem::replace(
                                &mut self.grid,
                                vec![vec![Cell::default(); self.cols]; self.rows],
                            ));
                        } else if !set {
                            if let Some(main) = self.alt.take() {
                                self.grid = main;
                                self.cx = self.saved.0.min(self.cols - 1);
                                self.cy = self.saved.1.min(self.rows - 1);
                            }
                        }
                    }
                    2004 => self.bracketed_paste = set,
                    1 => self.app_cursor = set,
                    _ => {}
                }
            }
            return;
        }
        match fin {
            b'A' => self.cy = self.cy.saturating_sub(self.param(0, 1) as usize),
            b'B' => self.cy = (self.cy + self.param(0, 1) as usize).min(self.rows - 1),
            b'C' | b'a' => self.cx = (self.cx + self.param(0, 1) as usize).min(self.cols - 1),
            b'D' => self.cx = self.cx.saturating_sub(self.param(0, 1) as usize),
            b'E' => { self.cy = (self.cy + self.param(0, 1) as usize).min(self.rows - 1); self.cx = 0; }
            b'F' => { self.cy = self.cy.saturating_sub(self.param(0, 1) as usize); self.cx = 0; }
            b'G' | b'`' => self.cx = (self.param(0, 1) as usize - 1).min(self.cols - 1),
            b'd' => self.cy = (self.param(0, 1) as usize - 1).min(self.rows - 1),
            b'H' | b'f' => {
                self.cy = (self.param(0, 1) as usize - 1).min(self.rows - 1);
                self.cx = (self.param(1, 1) as usize - 1).min(self.cols - 1);
            }
            b'J' => match self.params.first().copied().unwrap_or(0) {
                0 => {
                    for x in self.cx..self.cols { self.grid[self.cy][x] = Cell::default(); }
                    for y in self.cy + 1..self.rows { self.grid[y] = vec![Cell::default(); self.cols]; }
                }
                1 => {
                    for y in 0..self.cy { self.grid[y] = vec![Cell::default(); self.cols]; }
                    for x in 0..=self.cx.min(self.cols - 1) { self.grid[self.cy][x] = Cell::default(); }
                }
                _ => {
                    self.grid = vec![vec![Cell::default(); self.cols]; self.rows];
                    if self.params.first() == Some(&3) { self.scrollback.clear(); }
                }
            },
            b'K' => match self.params.first().copied().unwrap_or(0) {
                0 => for x in self.cx..self.cols { self.grid[self.cy][x] = Cell::default(); },
                1 => for x in 0..=self.cx.min(self.cols - 1) { self.grid[self.cy][x] = Cell::default(); },
                _ => self.grid[self.cy] = vec![Cell::default(); self.cols],
            },
            b'L' => {
                let n = self.param(0, 1) as usize;
                if self.cy >= self.scroll_top && self.cy <= self.scroll_bot {
                    for _ in 0..n.min(self.scroll_bot - self.cy + 1) {
                        for y in (self.cy + 1..=self.scroll_bot).rev() {
                            self.grid[y] = self.grid[y - 1].clone();
                        }
                        self.grid[self.cy] = vec![Cell::default(); self.cols];
                    }
                }
            }
            b'M' => {
                let n = self.param(0, 1) as usize;
                if self.cy >= self.scroll_top && self.cy <= self.scroll_bot {
                    for _ in 0..n.min(self.scroll_bot - self.cy + 1) {
                        for y in self.cy..self.scroll_bot {
                            self.grid[y] = self.grid[y + 1].clone();
                        }
                        self.grid[self.scroll_bot] = vec![Cell::default(); self.cols];
                    }
                }
            }
            b'P' => {
                let n = (self.param(0, 1) as usize).min(self.cols - self.cx);
                for x in self.cx..self.cols - n {
                    self.grid[self.cy][x] = self.grid[self.cy][x + n];
                }
                for x in self.cols - n..self.cols { self.grid[self.cy][x] = Cell::default(); }
            }
            b'@' => {
                let n = (self.param(0, 1) as usize).min(self.cols - self.cx);
                for x in (self.cx + n..self.cols).rev() {
                    self.grid[self.cy][x] = self.grid[self.cy][x - n];
                }
                for x in self.cx..self.cx + n { self.grid[self.cy][x] = Cell::default(); }
            }
            b'X' => {
                let n = (self.param(0, 1) as usize).min(self.cols - self.cx);
                for x in self.cx..self.cx + n { self.grid[self.cy][x] = Cell::default(); }
            }
            b'S' => self.scroll_up(self.param(0, 1) as usize),
            b'T' => self.scroll_down(self.param(0, 1) as usize),
            b'r' => {
                self.scroll_top = (self.param(0, 1) as usize - 1).min(self.rows - 1);
                self.scroll_bot = (self.param(1, self.rows as i64) as usize - 1).min(self.rows - 1);
                if self.scroll_bot < self.scroll_top { self.scroll_bot = self.scroll_top; }
                self.cx = 0;
                self.cy = 0;
            }
            b'm' => self.sgr(),
            b's' => self.saved = (self.cx, self.cy),
            b'u' => {
                self.cx = self.saved.0.min(self.cols - 1);
                self.cy = self.saved.1.min(self.rows - 1);
            }
            _ => {}
        }
        self.wrap_pending = false;
    }

    fn feed(&mut self, bytes: &[u8]) {
        for &b in bytes {
            match self.state {
                1 => {
                    // ESC
                    self.state = 0;
                    match b {
                        b'[' => { self.state = 2; self.params.clear(); self.param_buf.clear(); self.private = false; }
                        b']' => { self.state = 3; self.osc_buf.clear(); }
                        b'(' | b')' | b'*' | b'+' | b'#' => self.state = 4,
                        b'=' => self.app_cursor = true,
                        b'>' => self.app_cursor = false,
                        b'7' => self.saved = (self.cx, self.cy),
                        b'8' => {
                            self.cx = self.saved.0.min(self.cols - 1);
                            self.cy = self.saved.1.min(self.rows - 1);
                        }
                        b'D' => self.newline(),
                        b'E' => { self.cx = 0; self.newline(); }
                        b'M' => {
                            if self.cy == self.scroll_top { self.scroll_down(1); }
                            else { self.cy = self.cy.saturating_sub(1); }
                        }
                        b'c' => {
                            self.grid = vec![vec![Cell::default(); self.cols]; self.rows];
                            self.cx = 0; self.cy = 0; self.cur = Cell::default();
                        }
                        _ => {}
                    }
                }
                2 => {
                    // CSI
                    if b == b'?' && self.param_buf.is_empty() {
                        self.private = true;
                    } else if (0x30..=0x3b).contains(&b) {
                        self.param_buf.push(b as char);
                    } else if (0x40..=0x7e).contains(&b) {
                        // R133: colon sub-parameters
                        // (38:2::r:g:b, 38:5:n) flatten to
                        // the semicolon form SGR expects;
                        // empty sub-fields are dropped.
                        self.params = self.param_buf.split(';')
                            .flat_map(|s| s.split(':').filter(|x| !x.is_empty())
                                .map(|x| x.parse::<i64>().unwrap_or(0)).collect::<Vec<_>>())
                            .collect();
                        if self.param_buf.is_empty() { self.params.clear(); }
                        self.csi(b);
                        self.state = 0;
                    }
                    // intermediate bytes (0x20-0x2f) ignored
                }
                3 => {
                    // OSC, ends BEL or ESC \
                    if b == 0x07 {
                        self.osc_done();
                        self.state = 0;
                    } else if b == 0x1b {
                        self.osc_done();
                        self.state = 1;
                    } else if self.osc_buf.len() < 512 {
                        self.osc_buf.push(b);
                    }
                }
                4 => self.state = 0, // charset designate: one byte
                _ => match b {
                    0x1b => self.state = 1,
                    b'\n' | 0x0b | 0x0c => self.newline(),
                    b'\r' => { self.cx = 0; self.wrap_pending = false; }
                    0x08 => { self.cx = self.cx.saturating_sub(1); self.wrap_pending = false; }
                    b'\t' => {
                        self.cx = ((self.cx / 8 + 1) * 8).min(self.cols - 1);
                        self.wrap_pending = false;
                    }
                    0x07 | 0x00 | 0x0e | 0x0f => {}
                    _ => {
                        if b < 0x80 {
                            if b >= 0x20 { self.put_char(b as char); }
                        } else {
                            self.utf8.push(b);
                            if let Ok(s) = std::str::from_utf8(&self.utf8) {
                                if let Some(ch) = s.chars().next() {
                                    self.put_char(ch);
                                }
                                self.utf8.clear();
                            } else if self.utf8.len() >= 4 {
                                self.utf8.clear();
                                self.put_char('\u{fffd}');
                            }
                        }
                    }
                },
            }
        }
    }

    fn osc_done(&mut self) {
        let s = String::from_utf8_lossy(&self.osc_buf).to_string();
        if let Some((code, rest)) = s.split_once(';') {
            if code == "0" || code == "2" {
                self.title = rest.chars().take(80).collect();
            }
        }
    }

    fn line_text(&self, cells: &[Cell]) -> String {
        cells.iter().map(|c| c.ch).collect::<String>().trim_end().to_string()
    }
}

// ---------- PTY ----------

struct Pty {
    master: std::fs::File,
    pid: i32,
}

fn spawn_shell(cols: u16, rows: u16, workdir: Option<&str>) -> Option<Pty> {
    let cfg = markhor_core::read_toml_json(&markhor_core::config_file("terminal.toml"));
    let user_shell = cfg.get("shell").and_then(|v| v.as_str()).map(String::from);
    let (prog, args): (String, Vec<String>) = if let Some(s) = user_shell.filter(|s| std::path::Path::new(s).exists()) {
        let base = std::path::Path::new(&s).file_name().unwrap_or_default().to_string_lossy().to_string();
        if ["bash", "zsh", "fish"].contains(&base.as_str()) {
            (s, vec!["-i".into()])
        } else {
            (s, vec![])
        }
    } else if std::path::Path::new("/usr/bin/zsh").exists() || std::path::Path::new("/bin/zsh").exists() {
        ("zsh".into(), vec!["-i".into()])
    } else {
        ("bash".into(), vec!["-i".into()])
    };
    unsafe {
        let mut master: libc::c_int = -1;
        let mut slave: libc::c_int = -1;
        let mut ws: libc::winsize = std::mem::zeroed();
        ws.ws_col = cols;
        ws.ws_row = rows;
        if libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), &ws) != 0 {
            return None;
        }
        let pid = libc::fork();
        if pid == 0 {
            // Child: new session, slave = controlling tty + stdio.
            libc::setsid();
            libc::ioctl(slave, libc::TIOCSCTTY, 0);
            libc::dup2(slave, 0);
            libc::dup2(slave, 1);
            libc::dup2(slave, 2);
            if slave > 2 { libc::close(slave); }
            libc::close(master);
            if let Some(dir) = workdir {
                if let Ok(c) = std::ffi::CString::new(dir) {
                    libc::chdir(c.as_ptr());
                }
            }
            std::env::set_var("TERM", "xterm-256color");
            std::env::set_var("COLORTERM", "truecolor");
            let cprog = std::ffi::CString::new(prog.clone()).unwrap();
            let mut cargs: Vec<std::ffi::CString> = vec![cprog.clone()];
            for a in &args {
                cargs.push(std::ffi::CString::new(a.clone()).unwrap());
            }
            let mut ptrs: Vec<*const libc::c_char> = cargs.iter().map(|c| c.as_ptr()).collect();
            ptrs.push(std::ptr::null());
            libc::execvp(cprog.as_ptr(), ptrs.as_ptr());
            libc::_exit(127);
        }
        libc::close(slave);
        if pid < 0 {
            libc::close(master);
            return None;
        }
        let flags = libc::fcntl(master, libc::F_GETFL);
        libc::fcntl(master, libc::F_SETFL, flags | libc::O_NONBLOCK);
        Some(Pty { master: std::fs::File::from_raw_fd(master), pid })
    }
}

fn pty_resize(pty: &Pty, cols: u16, rows: u16) {
    use std::os::unix::io::AsRawFd;
    unsafe {
        let mut ws: libc::winsize = std::mem::zeroed();
        ws.ws_col = cols;
        ws.ws_row = rows;
        libc::ioctl(pty.master.as_raw_fd(), libc::TIOCSWINSZ, &ws);
    }
}

// ---------- App ----------

struct Tab {
    term: Term,
    pty: Pty,
    scroll: usize, // lines above bottom (scrollback view)
    dead: bool,
}

struct App {
    conn: markhor_x11::Conn,
    win: u32,
    w: i32,
    h: i32,
    theme: LiveTheme,
    hits: Hits,
    tabs: Vec<Tab>,
    active: usize,
    workdir: Option<String>,
    sel: Option<((usize, usize), (usize, usize))>, // (col,line-in-view)
    sel_anchor: Option<(usize, usize)>,
    clip: markhor_appkit::clipboard::Clipboard,
    dirty: bool,
}

const TAB_H: i32 = 34;
/// One terminal cell step (grid advance, not spacing).
const CELL_STEP: usize = 1;
const PAD: i32 = 10;

impl App {
    fn cell_size(&self) -> (f64, f64) {
        let surf = markhor_render::new_surface(8, 8);
        let ctx = cairo::Context::new(&surf).unwrap();
        let (cw, _) = markhor_render::text_size(&ctx, &markhor_core::terminal_font_family(), 13.0, markhor_render::Weight::Normal, "M");
        (cw.max(6.0), 17.0)
    }
    fn grid_size(&self) -> (usize, usize) {
        let (cw, ch) = self.cell_size();
        let cols = (((self.w - PAD * 2) as f64) / cw).floor().max(10.0) as usize;
        let rows = (((self.h - TAB_H - PAD) as f64) / ch).floor().max(3.0) as usize;
        (cols, rows)
    }
    fn profile(&self) -> (u32, u32) {
        // (fg, bg) Basic light / Pro dark, terminal.toml wins.
        let cfg = markhor_core::read_toml_json(&markhor_core::config_file("terminal.toml"));
        let prof = cfg.get("profile").and_then(|v| v.as_str()).map(String::from)
            .unwrap_or_else(|| if self.theme.theme.mode == "light" { "basic".into() } else { "pro".into() });
        if prof == "basic" { (0x1d1d1f, 0xfbfbfd) } else { (0xf5f5f7, 0x141419) }
    }
    fn new_tab(&mut self) {
        let (cols, rows) = self.grid_size();
        if let Some(pty) = spawn_shell(cols as u16, rows as u16, self.workdir.as_deref()) {
            self.tabs.push(Tab { term: Term::new(cols, rows), pty, scroll: 0, dead: false });
            self.active = self.tabs.len() - 1;
            println!("TERMINAL_TAB tabs={} cols={} rows={}", self.tabs.len(), cols, rows);
        }
        self.dirty = true;
    }
    fn close_tab(&mut self, idx: usize) {
        if idx >= self.tabs.len() { return; }
        let tab = self.tabs.remove(idx);
        unsafe { libc::kill(tab.pty.pid, libc::SIGHUP); }
        if self.tabs.is_empty() {
            std::process::exit(0);
        }
        self.active = self.active.min(self.tabs.len() - 1);
        self.dirty = true;
    }
    fn pump(&mut self) {
        for tab in &mut self.tabs {
            let mut buf = [0u8; 65536];
            loop {
                match tab.pty.master.read(&mut buf) {
                    Ok(0) => { tab.dead = true; break; }
                    Ok(n) => {
                        tab.term.feed(&buf[..n]);
                        if tab.scroll == 0 { self.dirty = true; }
                        if n < buf.len() { break; }
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => break,
                    Err(_) => { tab.dead = true; break; }
                }
            }
        }
        if self.tabs.get(self.active).map(|t| t.dead).unwrap_or(false) {
            // Shell exited: close that tab (Mac Terminal
            // closes the window when the shell exits).
            let idx = self.active;
            self.close_tab(idx);
        }
    }
    fn write_active(&mut self, bytes: &[u8]) {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            let _ = tab.pty.master.write_all(bytes);
            tab.scroll = 0;
            self.dirty = true;
        }
    }
    fn view_lines(&self, tab: &Tab) -> Vec<Vec<Cell>> {
        // scrollback tail + grid, windowed by tab.scroll
        let rows = tab.term.rows;
        let total = tab.term.scrollback.len() + rows;
        let end = total.saturating_sub(tab.scroll.min(tab.term.scrollback.len()));
        let start = end.saturating_sub(rows);
        let mut out = Vec::new();
        for i in start..end {
            if i < tab.term.scrollback.len() {
                out.push(tab.term.scrollback[i].clone());
            } else {
                out.push(tab.term.grid[i - tab.term.scrollback.len()].clone());
            }
        }
        while out.len() < rows { out.push(vec![Cell::default(); tab.term.cols]); }
        out
    }
    fn draw(&mut self) {
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w.max(50), self.h.max(50));
        let surf = markhor_render::new_surface(w, h);
        let ctx = cairo::Context::new(&surf).unwrap();
        self.hits.clear();
        let (fg_def, bg_def) = self.profile();
        let rgb = |c: u32| markhor_theme::Rgba::rgb(&format!("#{:06x}", c));
        // Tab bar (Mac-like, theme surface).
        markhor_render::set(&ctx, t.colors.c(&t.colors.surface));
        ctx.rectangle(0.0, 0.0, w as f64, TAB_H as f64);
        let _ = ctx.fill();
        let tab_w = ((w - 44) / (self.tabs.len().max(1) as i32)).clamp(90, 220);
        for (i, tab) in self.tabs.iter().enumerate() {
            let x = 8 + i as i32 * tab_w;
            if i == self.active {
                markhor_render::fill_rounded(&ctx, x as f64, 5.0, (tab_w - 6) as f64, (TAB_H - 10) as f64, m.radius_sm, t.colors.c(&t.colors.selection).with_alpha(0.5));
            }
            let label = if tab.term.title.is_empty() {
                format!("Shell {}", i + 1)
            } else {
                tab.term.title.clone()
            };
            markhor_render::draw_text_box_vcenter(&ctx, (x + 10) as f64, 5.0, (tab_w - 34) as f64, (TAB_H - 10) as f64,
                &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text), &label, false);
            self.hits.push(x, 5, tab_w - 30, TAB_H - 10, &format!("tab:{}", i));
            markhor_render::draw_text_box_vcenter(&ctx, (x + tab_w - 26) as f64, 5.0, 18.0, (TAB_H - 10) as f64,
                &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text_secondary), "×", true);
            self.hits.push(x + tab_w - 28, 5, 22, TAB_H - 10, &format!("close:{}", i));
        }
        let plus_x = 8 + self.tabs.len() as i32 * tab_w;
        if plus_x + 32 < w {
            markhor_render::draw_text_box_vcenter(&ctx, plus_x as f64, 5.0, 30.0, (TAB_H - 10) as f64,
                &m.font_family, m.font_size + 5.0, markhor_render::Weight::Normal,
                t.colors.c(&t.colors.text), "+", true);
            self.hits.push(plus_x, 5, 30, TAB_H - 10, "newtab");
        }
        // Terminal body.
        markhor_render::set(&ctx, rgb(bg_def));
        ctx.rectangle(0.0, TAB_H as f64, w as f64, (h - TAB_H) as f64);
        let _ = ctx.fill();
        let (cw, ch) = self.cell_size();
        // R201: glyph origin from measured ink, centred in
        // the cell. The old fixed y+13 top-left put 13pt
        // ink ~18px into a 17px cell, so text sat a row
        // below its background/selection/cursor rects
        // (cursor block floated above the prompt line).
        let glyph_dy = {
            let (_, ink_y, _, ink_h, _, _, _) = markhor_render::text_ink(
                &ctx, &markhor_core::terminal_font_family(), 13.0,
                markhor_render::Weight::Normal, "Ag");
            (ch - ink_h) / 2.0 - ink_y
        };
        if let Some(tab) = self.tabs.get(self.active) {
            let lines = self.view_lines(tab);
            let font = markhor_core::terminal_font_family();
            for (row, cells) in lines.iter().enumerate() {
                let y = TAB_H as f64 + 4.0 + row as f64 * ch;
                // Background runs.
                let mut x = 0usize;
                while x < cells.len() {
                    let cell = cells[x];
                    let bg = if cell.reverse {
                        if cell.fg == u32::MAX { fg_def } else { cell.fg }
                    } else if cell.bg == u32::MAX { bg_def } else { cell.bg };
                    if bg != bg_def {
                        let start = x;
                        while x < cells.len() {
                            let c2 = cells[x];
                            let bg2 = if c2.reverse {
                                if c2.fg == u32::MAX { fg_def } else { c2.fg }
                            } else if c2.bg == u32::MAX { bg_def } else { c2.bg };
                            if bg2 != bg { break; }
                            x += CELL_STEP;
                        }
                        markhor_render::set(&ctx, rgb(bg));
                        ctx.rectangle(PAD as f64 + start as f64 * cw, y, (x - start) as f64 * cw, ch);
                        let _ = ctx.fill();
                    } else {
                        x += CELL_STEP;
                    }
                }
                // Selection.
                if let Some(((sx, sy), (ex, ey))) = self.sel {
                    let ((sx, sy), (ex, ey)) = if (sy, sx) <= (ey, ex) { ((sx, sy), (ex, ey)) } else { ((ex, ey), (sx, sy)) };
                    if row >= sy && row <= ey {
                        let a = if row == sy { sx } else { 0 };
                        let b = if row == ey { ex } else { cells.len().saturating_sub(1) };
                        let (fill, _) = t.colors.accent_pair();
                        markhor_render::set(&ctx, fill.with_alpha(0.35));
                        ctx.rectangle(PAD as f64 + a as f64 * cw, y, (b + 1 - a) as f64 * cw, ch);
                        let _ = ctx.fill();
                    }
                }
                // Glyph runs by style.
                let mut run = String::new();
                let mut run_x = 0usize;
                let mut run_style: Option<(u32, bool, bool)> = None;
                let flush = |ctx: &cairo::Context, run: &str, run_x: usize, style: (u32, bool, bool), y: f64| {
                    if run.trim().is_empty() { return; }
                    let mut col = rgb(style.0);
                    if style.2 { col = col.with_alpha(0.6); }
                    markhor_render::draw_text(ctx, PAD as f64 + run_x as f64 * cw, y + glyph_dy,
                        &font, 13.0,
                        if style.1 { markhor_render::Weight::Bold } else { markhor_render::Weight::Normal },
                        col, run);
                };
                for (col_i, cell) in cells.iter().enumerate() {
                    let fg = if cell.reverse {
                        if cell.bg == u32::MAX { bg_def } else { cell.bg }
                    } else if cell.fg == u32::MAX { fg_def } else { cell.fg };
                    let style = (fg, cell.bold, cell.dim);
                    if run_style != Some(style) {
                        if let Some(s) = run_style { flush(&ctx, &run, run_x, s, y); }
                        run.clear();
                        run_x = col_i;
                        run_style = Some(style);
                    }
                    run.push(cell.ch);
                }
                if let Some(s) = run_style { flush(&ctx, &run, run_x, s, y); }
            }
            // Cursor (only at bottom view).
            if tab.scroll == 0 && tab.term.cursor_visible {
                let cx = PAD as f64 + tab.term.cx as f64 * cw;
                let cy = TAB_H as f64 + 4.0 + tab.term.cy as f64 * ch;
                markhor_render::set(&ctx, rgb(fg_def).with_alpha(0.55));
                ctx.rectangle(cx, cy, cw, ch);
                let _ = ctx.fill();
            }
            if tab.scroll > 0 {
                let label = format!("↑ {} lines — type or scroll to return", tab.scroll);
                markhor_render::draw_text_box(&ctx, PAD as f64, (h - 22) as f64, (w - PAD * 2) as f64,
                    &m.font_family, m.small_font_size, markhor_render::Weight::Normal,
                    t.colors.c(&t.colors.text_secondary), &label, false);
            }
        }
        // The cairo Context must die before present():
        // surface.data() fails while another reference
        // lives, and present() then silently no-ops
        // (blank window, R81 first screenshot).
        drop(ctx);
        let mut surf = surf;
        markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
        self.dirty = false;
    }
    fn cell_at(&self, x: i32, y: i32) -> (usize, usize) {
        let (cw, ch) = self.cell_size();
        let col = (((x - PAD) as f64) / cw).floor().max(0.0) as usize;
        let row = (((y - TAB_H - 4) as f64) / ch).floor().max(0.0) as usize;
        (col, row)
    }
    fn selection_text(&self) -> String {
        let (Some(((sx, sy), (ex, ey))), Some(tab)) = (self.sel, self.tabs.get(self.active)) else {
            return String::new();
        };
        let ((sx, sy), (ex, ey)) = if (sy, sx) <= (ey, ex) { ((sx, sy), (ex, ey)) } else { ((ex, ey), (sx, sy)) };
        let lines = self.view_lines(tab);
        let mut out = Vec::new();
        for row in sy..=ey.min(lines.len().saturating_sub(1)) {
            let cells = &lines[row];
            let a = if row == sy { sx.min(cells.len()) } else { 0 };
            let b = if row == ey { (ex + 1).min(cells.len()) } else { cells.len() };
            out.push(tab.term.line_text(&cells[a..b.max(a)]));
        }
        out.join("\n")
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut workdir: Option<String> = None;
    let mut extra_tabs = 0usize;
    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                println!("Usage: markhor-terminal [--split|--split-vertical] [--plain] [--working-directory=DIR] [FOLDER|FILE]");
                println!("Markhor's own terminal: tabs (Ctrl+Shift+T), copy/paste (Ctrl+Shift+C/V), scrollback (wheel).");
                return;
            }
            // Split panes are not implemented; a split request
            // opens a second tab instead of failing (stated gap).
            "--split" | "--split-horizontal" | "--split-vertical" => extra_tabs += 1,
            "--plain" | "--no-tmux" | "--tab-shell" => {}
            "--working-directory" => {
                i += 1;
                if i < args.len() { workdir = Some(args[i].clone()); }
            }
            a if a.starts_with("--working-directory=") => {
                workdir = Some(a["--working-directory=".len()..].to_string());
            }
            a if !a.starts_with('-') => {
                let p = std::path::Path::new(a);
                if p.is_dir() {
                    workdir = Some(a.to_string());
                } else if p.is_file() {
                    workdir = p.parent().map(|d| d.to_string_lossy().to_string());
                } else {
                    eprintln!("markhor-terminal: no such file or folder: {}", a);
                    std::process::exit(2);
                }
            }
            a => {
                eprintln!("markhor-terminal: unknown option: {} (try --help)", a);
                std::process::exit(2);
            }
        }
        i += 1;
    }
    if let Some(dir) = &workdir {
        if !std::path::Path::new(dir).is_dir() {
            eprintln!("markhor-terminal: no such folder: {}", dir);
            std::process::exit(2);
        }
    }
    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-terminal", "Terminal", "MARKHOR_TERMINAL_GEOMETRY",
        (180, 90, 920, 580),
        markhor_appkit::WindowSize { min: (420, 280), max: None },
    );
    let theme = LiveTheme::new();
    let (_menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let mut app = App {
        conn, win, w, h, theme, hits: Hits::default(),
        tabs: Vec::new(), active: 0, workdir, sel: None, sel_anchor: None,
        clip, dirty: true,
    };
    app.new_tab();
    for _ in 0..extra_tabs { app.new_tab(); }
    if app.tabs.is_empty() {
        eprintln!("markhor-terminal: could not open a PTY");
        std::process::exit(1);
    }
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("Shell".into(), vec![
            ("New Tab".into(), "newtab".into()),
            ("Close Tab".into(), "closetab".into()),
        ]),
        ("Edit".into(), vec![
            ("Copy".into(), "copy".into()),
            ("Paste".into(), "paste".into()),
            ("Select All".into(), "selectall".into()),
        ]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("TERMINAL_READY tabs={}", app.tabs.len());
    markhor_core::log("markhor-terminal", "TERMINAL_READY");
    app.draw();
    loop {
        if app.theme.poll() { app.dirty = true; }
        app.pump();
        if let Some(event) = markhor_appkit::poll_event(&app.conn) {
            app.clip.handle_event(&app.conn, &event);
            if let Some(action) = markhor_appkit::appmenu::action_for(&app.conn, &menubar, &event) {
                match action.as_str() {
                    "newtab" => app.new_tab(),
                    "closetab" => { let a = app.active; app.close_tab(a); }
                    "copy" => {
                        let text = app.selection_text();
                        if !text.is_empty() { app.clip.set_text(&app.conn, &text); }
                    }
                    "paste" => {
                        if let Some(text) = app.clip.get_text(&app.conn) {
                            paste(&mut app, &text);
                        }
                    }
                    "selectall" => {
                        if let Some(tab) = app.tabs.get(app.active) {
                            app.sel = Some(((0, 0), (tab.term.cols - 1, tab.term.rows - 1)));
                            app.dirty = true;
                        }
                    }
                    _ => {}
                }
            }
            match event {
                Event::Expose(e) => {
                    if e.window == app.win && e.count == 0 { app.dirty = true; }
                }
                Event::ConfigureNotify(e) => {
                    if e.window == app.win && (app.w != e.width as i32 || app.h != e.height as i32) {
                        app.w = e.width as i32;
                        app.h = e.height as i32;
                        let (cols, rows) = app.grid_size();
                        for tab in &mut app.tabs {
                            tab.term.resize(cols, rows);
                            pty_resize(&tab.pty, cols as u16, rows as u16);
                        }
                        app.dirty = true;
                    }
                }
                Event::ButtonPress(e) => {
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    match e.detail {
                        4 | 5 => {
                            if let Some(tab) = app.tabs.get_mut(app.active) {
                                let max = tab.term.scrollback.len();
                                if e.detail == 4 {
                                    tab.scroll = (tab.scroll + 3).min(max);
                                } else {
                                    tab.scroll = tab.scroll.saturating_sub(3);
                                }
                                app.dirty = true;
                            }
                        }
                        2 => {
                            if let Some(text) = app.clip.get_primary_text(&app.conn) {
                                paste(&mut app, &text);
                            }
                        }
                        1 => {
                            if let Some(action) = app.hits.at(x, y) {
                                if action == "newtab" {
                                    app.new_tab();
                                } else if let Some(n) = action.strip_prefix("tab:") {
                                    if let Ok(n) = n.parse::<usize>() {
                                        app.active = n.min(app.tabs.len().saturating_sub(1));
                                        app.sel = None;
                                        app.dirty = true;
                                    }
                                } else if let Some(n) = action.strip_prefix("close:") {
                                    if let Ok(n) = n.parse::<usize>() {
                                        app.close_tab(n);
                                    }
                                }
                            } else if y > TAB_H {
                                let cell = app.cell_at(x, y);
                                app.sel_anchor = Some(cell);
                                app.sel = Some((cell, cell));
                                app.dirty = true;
                            }
                        }
                        _ => {}
                    }
                }
                Event::MotionNotify(e) => {
                    if let Some(anchor) = app.sel_anchor {
                        if u16::from(e.state) & 0x100 != 0 {
                            let cell = app.cell_at(e.event_x as i32, e.event_y as i32);
                            app.sel = Some((anchor, cell));
                            app.dirty = true;
                        }
                    }
                }
                Event::ButtonRelease(e) => {
                    if e.detail == 1 && app.sel_anchor.take().is_some() {
                        let text = app.selection_text();
                        if !text.is_empty() {
                            app.clip.set_text(&app.conn, &text);
                            app.clip.set_primary_text(&app.conn, &text);
                            println!("TERMINAL_COPY chars={}", text.len());
                        }
                    }
                }
                Event::KeyPress(e) => {
                    let state = u16::from(e.state);
                    let ctrl = state & 4 != 0;
                    let shift = state & 1 != 0;
                    let alt = state & 8 != 0;
                    let key = markhor_appkit::decode_key(e.detail, state);
                    if ctrl && shift {
                        match key {
                            Some(Key::Char('C')) => {
                                let text = app.selection_text();
                                if !text.is_empty() { app.clip.set_text(&app.conn, &text); }
                                continue;
                            }
                            Some(Key::Char('V')) => {
                                if let Some(text) = app.clip.get_text(&app.conn) {
                                    paste(&mut app, &text);
                                }
                                continue;
                            }
                            Some(Key::Char('T')) => { app.new_tab(); continue; }
                            Some(Key::Char('W')) => { let a = app.active; app.close_tab(a); continue; }
                            _ => {}
                        }
                    }
                    if ctrl {
                        match key {
                            Some(Key::PageUp) => {
                                if app.active > 0 { app.active -= 1; app.dirty = true; }
                                continue;
                            }
                            Some(Key::PageDown) => {
                                if app.active + 1 < app.tabs.len() { app.active += 1; app.dirty = true; }
                                continue;
                            }
                            Some(Key::Char(c)) if c.is_ascii_alphabetic() => {
                                let b = (c.to_ascii_lowercase() as u8) - b'a' + 1;
                                app.write_active(&[b]);
                                continue;
                            }
                            Some(Key::Char('[')) => { app.write_active(&[0x1b]); continue; }
                            Some(Key::Char(']')) => { app.write_active(&[0x1d]); continue; }
                            Some(Key::Char('\\')) => { app.write_active(&[0x1c]); continue; }
                            _ => {}
                        }
                    }
                    let app_cursor = app.tabs.get(app.active).map(|t| t.term.app_cursor).unwrap_or(false);
                    let bytes: Vec<u8> = match key {
                        Some(Key::Char(c)) => {
                            let mut v = Vec::new();
                            if alt { v.push(0x1b); }
                            let mut buf = [0u8; 4];
                            v.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                            v
                        }
                        Some(Key::Enter) => vec![b'\r'],
                        Some(Key::Backspace) => vec![0x7f],
                        Some(Key::Escape) => vec![0x1b],
                        Some(Key::Tab) => vec![b'\t'],
                        Some(Key::Up) => if app_cursor { b"\x1bOA".to_vec() } else { b"\x1b[A".to_vec() },
                        Some(Key::Down) => if app_cursor { b"\x1bOB".to_vec() } else { b"\x1b[B".to_vec() },
                        Some(Key::Right) => if app_cursor { b"\x1bOC".to_vec() } else { b"\x1b[C".to_vec() },
                        Some(Key::Left) => if app_cursor { b"\x1bOD".to_vec() } else { b"\x1b[D".to_vec() },
                        Some(Key::Home) => if app_cursor { b"\x1bOH".to_vec() } else { b"\x1b[H".to_vec() },
                        Some(Key::End) => if app_cursor { b"\x1bOF".to_vec() } else { b"\x1b[F".to_vec() },
                        Some(Key::Delete) => b"\x1b[3~".to_vec(),
                        Some(Key::PageUp) => b"\x1b[5~".to_vec(),
                        Some(Key::PageDown) => b"\x1b[6~".to_vec(),
                        _ => Vec::new(),
                    };
                    if !bytes.is_empty() {
                        app.sel = None;
                        app.write_active(&bytes);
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

fn paste(app: &mut App, text: &str) {
    let bracketed = app.tabs.get(app.active).map(|t| t.term.bracketed_paste).unwrap_or(false);
    let clean: String = text.chars().filter(|c| *c != '\x1b').collect();
    if bracketed {
        app.write_active(format!("\x1b[200~{}\x1b[201~", clean.replace('\n', "\r")).as_bytes());
    } else {
        app.write_active(clean.replace('\n', "\r").as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r133_app_cursor_and_colon_sgr() {
        let mut t = Term::new(10, 3);
        assert!(!t.app_cursor);
        t.feed(b"\x1b[?1h");
        assert!(t.app_cursor, "DECCKM set");
        t.feed(b"\x1b[?1l");
        assert!(!t.app_cursor, "DECCKM reset");
        t.feed(b"\x1b=");
        assert!(t.app_cursor, "DECKPAM");
        t.feed(b"\x1b>");
        assert!(!t.app_cursor, "DECKPNM");
        t.feed(b"\x1b[38:2::255:0:0mX");
        assert_eq!(t.grid[0][0].fg, 0xff0000, "colon truecolour");
        t.feed(b"\x1b[48:5:196mY");
        assert_eq!(t.grid[0][1].bg, color256(196), "colon 256-colour");
    }

    #[test]
    fn plain_text_and_newline() {
        let mut t = Term::new(10, 3);
        t.feed(b"hi\r\nbye");
        assert_eq!(t.line_text(&t.grid[0]), "hi");
        assert_eq!(t.line_text(&t.grid[1]), "bye");
        assert_eq!((t.cx, t.cy), (3, 1));
    }

    #[test]
    fn sgr_colours_and_reset() {
        let mut t = Term::new(10, 2);
        t.feed(b"\x1b[1;31mX\x1b[0mY\x1b[38;5;196mZ\x1b[48;2;1;2;3mW");
        assert!(t.grid[0][0].bold);
        assert_eq!(t.grid[0][0].fg, PALETTE[1]);
        assert_eq!(t.grid[0][1].fg, u32::MAX);
        assert_eq!(t.grid[0][2].fg, color256(196));
        assert_eq!(t.grid[0][3].bg, 0x010203);
    }

    #[test]
    fn cursor_and_erase() {
        let mut t = Term::new(10, 3);
        t.feed(b"abcdef\x1b[2D\x1b[K");
        assert_eq!(t.line_text(&t.grid[0]), "abcd");
        t.feed(b"\x1b[2;3HX");
        assert_eq!(t.grid[1][2].ch, 'X');
    }

    #[test]
    fn scrollback_collects() {
        let mut t = Term::new(5, 2);
        t.feed(b"one\r\ntwo\r\nthree");
        assert_eq!(t.scrollback.len(), 1);
        assert_eq!(t.line_text(&t.scrollback[0]), "one");
        assert_eq!(t.line_text(&t.grid[1]), "three");
    }

    #[test]
    fn alt_screen_restores() {
        let mut t = Term::new(10, 2);
        t.feed(b"main\x1b[?1049hALT\x1b[?1049l");
        assert_eq!(t.line_text(&t.grid[0]), "main");
    }

    #[test]
    fn wrap_and_osc_title() {
        let mut t = Term::new(3, 2);
        t.feed(b"\x1b]0;my title\x07abcd");
        assert_eq!(t.title, "my title");
        assert_eq!(t.line_text(&t.grid[0]), "abc");
        assert_eq!(t.line_text(&t.grid[1]), "d");
    }

    #[test]
    fn resize_clamps_cursor() {
        let mut t = Term::new(10, 5);
        t.feed(b"\x1b[5;10H");
        t.resize(4, 2);
        assert_eq!((t.cx, t.cy), (3, 1));
        assert_eq!(t.grid.len(), 2);
    }
}
