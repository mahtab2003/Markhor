// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-calculator — Calculator for Markhor (v0.0.8 ecosystem).
//!
//! A macOS-style calculator: display with the live expression and
//! result, the standard 5x4 pad (plus a scientific row: sqrt, x²,
//! pi, parentheses, Ans = last result), full keyboard support, and a history column.
//! Evaluation is markhor_core::calc — the exact engine Moonlight uses.
//!
//! Convert mode (Ctrl/Cmd+U, Convert menu, or the panel toggle)
//! mirrors macOS Calculator's Convert menu: length, weight,
//! volume, temperature, data, time, and currency at live ECB
//! reference rates (frankfurter.dev) topped up with the
//! currencies the ECB list lacks, PKR included, from
//! open.er-api.com — cached with a fetched-at stamp and
//! labelled by source; never invented offline. Engine:
//! `convert` module.

mod convert;

use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

use markhor_appkit::{HitKind, HoverTracker, Hits};
use markhor_theme::{LiveTheme, Metrics, Theme};

// --- Scientific evaluator (v0.0.17): deg/rad trig, factorial
// postfix, log/ln/roots/powers. markhor_core::calc stays the
// Moonlight engine; Calculator needs the wider grammar.
struct P { c: Vec<char>, i: usize, deg: bool, ans: Option<f64> }
impl P {
    fn ws(&mut self){ while self.i<self.c.len() && self.c[self.i]==' ' {self.i+=1;} }
    fn peek(&mut self)->Option<char>{ self.ws(); self.c.get(self.i).copied() }
    fn expr(&mut self)->Option<f64>{ let mut v=self.term()?; loop{ match self.peek(){ Some('+')=>{self.i+=1;v+=self.term()?;} Some('-')=>{self.i+=1;v-=self.term()?;} _=>return Some(v) } } }
    fn term(&mut self)->Option<f64>{ let mut v=self.factor()?; loop{ match self.peek(){ Some('*')=>{self.i+=1;v*=self.factor()?;} Some('/')=>{self.i+=1;let d=self.factor()?; if d==0.0{return None;} v/=d;} Some('%')=>{self.i+=1;let d=self.factor()?; if d==0.0{return None;} v%=d;} Some('(')=>{v*=self.factor()?;} Some(c) if c.is_ascii_alphabetic()=>{v*=self.factor()?;} _=>return Some(v) } } } // R138 implicit multiplication: 2pi, 2(3+1), (1+1)(2+2), 3sin(30)
    fn factor(&mut self)->Option<f64>{ let b=self.postfix()?; if self.peek()==Some('^'){ self.i+=1; Some(b.powf(self.factor()?)) } else { Some(b) } }
    fn postfix(&mut self)->Option<f64>{ let mut v=self.unary()?; while self.peek()==Some('!'){ self.i+=1; if v<0.0||v.fract()!=0.0||v>170.0{return None;} v=(1..=(v as u64)).fold(1.0,|a,n|a*n as f64); } Some(v) }
    fn unary(&mut self)->Option<f64>{
        match self.peek(){
            Some('-')=>{self.i+=1;Some(-self.unary()?)}
            Some('(')=>{self.i+=1;let v=self.expr()?; if self.peek()!=Some(')'){return None;} self.i+=1;Some(v)}
            _=>{
                self.ws();
                if self.i<self.c.len() && self.c[self.i].is_ascii_alphabetic(){
                    let st=self.i; while self.i<self.c.len()&&self.c[self.i].is_ascii_alphabetic(){self.i+=1;}
                    let name:String=self.c[st..self.i].iter().collect();
                    match name.as_str(){
                        "pi"=>return Some(std::f64::consts::PI),
                        "e"=>return Some(std::f64::consts::E),
                        // Ans: the last "=" result. No result
                        // yet = invalid expression, honestly.
                        "ans"=>return self.ans,
                        _=>{
                            if self.peek()!=Some('('){return None;} self.i+=1;
                            let a=self.expr()?; if self.peek()!=Some(')'){return None;} self.i+=1;
                            let rad=if self.deg{a.to_radians()}else{a};
                            let inv=|v:f64| if self.deg{v.to_degrees()}else{v};
                            return Some(match name.as_str(){
                                "sin"=>rad.sin(),"cos"=>rad.cos(),"tan"=>rad.tan(),
                                "asin"=>inv(a.asin()),"acos"=>inv(a.acos()),"atan"=>inv(a.atan()),
                                "log"=>a.log10(),"ln"=>a.ln(),"sqrt"=>a.sqrt(),
                                "exp"=>a.exp(),"abs"=>a.abs(),_=>return None,
                            });
                        }
                    }
                }
                let st=self.i; let mut dot=false;
                while self.i<self.c.len()&&(self.c[self.i].is_ascii_digit()||self.c[self.i]=='.'){
                    if self.c[self.i]=='.'{ if dot{break;} dot=true; } self.i+=1;
                }
                if st==self.i{return None;}
                // R138: exponent notation 1.5e-3 (but a
                // bare trailing e stays Euler's number via
                // implicit multiplication: 2e = 2*e).
                if self.i<self.c.len() && (self.c[self.i]=='e'||self.c[self.i]=='E') {
                    let mut j=self.i+1;
                    if j<self.c.len() && (self.c[j]=='+'||self.c[j]=='-') { j+=1; }
                    if j<self.c.len() && self.c[j].is_ascii_digit() {
                        self.i=j;
                        while self.i<self.c.len() && self.c[self.i].is_ascii_digit() { self.i+=1; }
                    }
                }
                self.c[st..self.i].iter().collect::<String>().parse().ok()
            }
        }
    }
}
#[cfg_attr(not(test), allow(dead_code))] // exercised by unit tests
fn eval(expr:&str,deg:bool)->Option<f64>{ eval_ans(expr,deg,None) }

// --- Programmer mode (Phase 4, §6.2): integer arithmetic in
// HEX/DEC/OCT/BIN with bitwise AND/OR/XOR/NOT and shifts.
// Grammar (loosest first): | ^ & << >> + - * / % unary ~ -
// parentheses. Numbers are read in the current base.
struct ProgP { c: Vec<char>, i: usize, base: u32 }
impl ProgP {
    fn ws(&mut self) { while self.i < self.c.len() && self.c[self.i] == ' ' { self.i += 1; } }
    fn eat(&mut self, tok: &str) -> bool {
        self.ws();
        let t: Vec<char> = tok.chars().collect();
        if self.c[self.i..].starts_with(&t) { self.i += t.len(); true } else { false }
    }
    fn or(&mut self) -> Option<i64> {
        let mut v = self.xor()?;
        while self.eat("OR") || self.eat("|") { v |= self.xor()?; }
        Some(v)
    }
    fn xor(&mut self) -> Option<i64> {
        let mut v = self.and()?;
        while self.eat("XOR") || self.eat("^") { v ^= self.and()?; }
        Some(v)
    }
    fn and(&mut self) -> Option<i64> {
        let mut v = self.shift()?;
        while self.eat("AND") || self.eat("&") { v &= self.shift()?; }
        Some(v)
    }
    fn shift(&mut self) -> Option<i64> {
        let mut v = self.add()?;
        loop {
            if self.eat("<<") { v = v.checked_shl(self.add()? as u32)?; }
            else if self.eat(">>") { v = v.checked_shr(self.add()? as u32)?; }
            else { break; }
        }
        Some(v)
    }
    fn add(&mut self) -> Option<i64> {
        let mut v = self.mul()?;
        loop {
            if self.eat("+") { v = v.checked_add(self.mul()?)?; }
            else if self.eat("-") || self.eat("\u{2212}") { v = v.checked_sub(self.mul()?)?; }
            else { break; }
        }
        Some(v)
    }
    fn mul(&mut self) -> Option<i64> {
        let mut v = self.unary()?;
        loop {
            if self.eat("*") || self.eat("\u{d7}") { v = v.checked_mul(self.unary()?)?; }
            else if self.eat("/") || self.eat("\u{f7}") {
                let d = self.unary()?;
                if d == 0 { return None; }
                v = v.checked_div(d)?;
            } else if self.eat("%") {
                let d = self.unary()?;
                if d == 0 { return None; }
                v = v.checked_rem(d)?;
            } else { break; }
        }
        Some(v)
    }
    fn unary(&mut self) -> Option<i64> {
        if self.eat("NOT") || self.eat("~") { return Some(!self.unary()?); }
        if self.eat("-") || self.eat("\u{2212}") { return self.unary()?.checked_neg(); }
        self.atom()
    }
    fn atom(&mut self) -> Option<i64> {
        self.ws();
        if self.eat("(") {
            let v = self.or()?;
            if !self.eat(")") { return None; }
            return Some(v);
        }
        let start = self.i;
        while self.i < self.c.len() && self.c[self.i].is_ascii_alphanumeric() {
            self.i += 1;
        }
        if start == self.i { return None; }
        let tok: String = self.c[start..self.i].iter().collect();
        i64::from_str_radix(&tok, self.base).ok()
    }
}

fn eval_prog(expr: &str, base: u32) -> Option<i64> {
    if expr.trim().is_empty() { return None; }
    let mut p = ProgP { c: expr.chars().collect(), i: 0, base };
    let v = p.or()?;
    p.ws();
    if p.i != p.c.len() { return None; }
    Some(v)
}

fn fmt_base(v: i64, base: u32) -> String {
    if v < 0 {
        return format!("-{}", fmt_base(-v, base));
    }
    match base {
        16 => format!("{:X}", v),
        8 => format!("{:o}", v),
        2 => format!("{:b}", v),
        _ => format!("{}", v),
    }
}

fn base_name(base: u32) -> &'static str {
    match base { 16 => "HEX", 8 => "OCT", 2 => "BIN", _ => "DEC" }
}
fn eval_ans(expr:&str,deg:bool,ans:Option<f64>)->Option<f64>{
    if expr.trim().is_empty(){return None;}
    let mut p=P{c:expr.chars().collect(),i:0,deg,ans};
    let v=p.expr()?; p.ws();
    if p.i!=p.c.len()||!v.is_finite(){None}else{Some(v)}
}
fn state_path()->std::path::PathBuf{ markhor_core::config_file("calculator.toml") }

fn fmt(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        let s = format!("{:.8}", v);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// v0.0.19: shared control states. State is read against the
/// PREVIOUS frame's complete hit list (`prev`): the current
/// frame's list is still being built while drawing, so the
/// hovered button's own region is not in it yet.
#[allow(clippy::too_many_arguments)]
fn btn_dis(tr: &HoverTracker, prev: &Hits, hits: &mut Hits, ctx: &cairo::Context, x: i32, y: i32, w: i32, label: &str, active: bool, action: &str, disabled: bool, m: &Metrics, t: &Theme) {
    let mut st = tr.state(prev, action);
    st.disabled = disabled;
    markhor_appkit::button_state(ctx, hits, x, y, w, label, active, action, st, m, t);
}
/// v0.0.85: btn_dis for the compact memory row — label inset
/// is the selection_padding_x token, matching the measured
/// widths from button_width_inset.
#[allow(clippy::too_many_arguments)]
fn btn_dis_compact(tr: &HoverTracker, prev: &Hits, hits: &mut Hits, ctx: &cairo::Context, x: i32, y: i32, w: i32, label: &str, active: bool, action: &str, disabled: bool, m: &Metrics, t: &Theme) {
    let mut st = tr.state(prev, action);
    st.disabled = disabled;
    markhor_appkit::button_state_inset(ctx, hits, x, y, w, label, active, action, st, m, t, m.selection_padding_x);
}

/// v0.0.85: memory + Convert + scientific row geometry.
/// The row was six guessed literals (38/38/38/38/64/84 px)
/// and button_state ellipsises inside its insets, so at the
/// default width MC/MR/M+/M- painted as "..." and Convert
/// as "Con..." (v0.0.84 shots). Widths are now measured
/// (button_width_inset at the selection_padding_x inset —
/// the row_padding_x inset on six buttons overflows the
/// 320 px pad); this helper places them: memory cluster
/// flush left at x0, Convert + scientific flush right at
/// x1, leftover space in the middle gap. If measured widths
/// ever exceed the pad (large text scale), gaps shrink
/// first, then widths scale down proportionally — buttons
/// never overlap and the row stays inside [x0, x1].
fn mem_row_layout(widths: [i32; 6], gap: i32, x0: i32, x1: i32) -> [(i32, i32); 6] {
    let avail = (x1 - x0).max(6);
    let mut ws = widths.map(|w| w.max(1));
    let mut gaps = [gap.max(0); 5];
    let total = |ws: &[i32; 6], gaps: &[i32; 5]| ws.iter().sum::<i32>() + gaps.iter().sum::<i32>();
    if total(&ws, &gaps) > avail {
        // Shrink gaps evenly (never below 0) before touching
        // the measured label widths.
        let excess = total(&ws, &gaps) - avail;
        let per = (excess + 4) / 5;
        for g in gaps.iter_mut() { *g = (*g - per).max(0); }
    }
    if total(&ws, &gaps) > avail {
        // Still too wide: scale widths proportionally so the
        // row fits exactly; labels ellipsise inside their
        // insets rather than overlapping a neighbour.
        let sum: i32 = ws.iter().sum();
        let room = (avail - gaps.iter().sum::<i32>()).max(6);
        let mut scaled = [1i32; 6];
        let mut used = 0;
        for i in 0..6 {
            scaled[i] = ((ws[i] as i64 * room as i64) / sum.max(1) as i64).max(1) as i32;
            used += scaled[i];
        }
        // Hand back the rounding remainder, widest first.
        let mut order: Vec<usize> = (0..6).collect();
        order.sort_by_key(|&i| -ws[i]);
        let mut k = 0;
        while used < room { scaled[order[k % 6]] += 1; used += 1; k += 1; }
        ws = scaled;
    } else {
        // Leftover goes to the middle gap: memory cluster
        // left, Convert + scientific right, both flush.
        gaps[3] += avail - total(&ws, &gaps);
    }
    let mut out = [(0, 0); 6];
    let mut x = x0;
    for i in 0..6 {
        out[i] = (x, ws[i]);
        x += ws[i] + if i < 5 { gaps[i] } else { 0 };
    }
    out
}
/// v0.0.126 status-line bound. Audit: the
/// non-convert status line ("Memory <value>" after
/// M+/M-, unbounded length for large memory values)
/// painted via unbounded draw_text at (16, h - 24),
/// so a long value ran past the window edge at
/// narrow widths; the convert branch already boxed
/// the same line to w - 32. Now both branches
/// ellipsise into the width between the spacing_lg
/// margins, ink at the same origin, so a line that
/// fits paints exactly as before.
fn status_max_w(w: i32, margin: i32) -> f64 {
    (w - 2 * margin).max(0) as f64
}

/// v0.0.126 memory-label bound: the "M = <value>"
/// label at (272, 24) painted unbounded too, so the
/// same long memory value ran out of the display
/// surface (16..336) across the history column.
/// Now it ellipsises into the width left inside the
/// display after the spacing_md right inset (the
/// expression/result boxes end at the same inset),
/// ink at the same origin; the full value stays
/// recallable with MR.
fn mem_label_max_w(label_x: i32, display_right: i32, inset: i32) -> f64 {
    (display_right - inset - label_x).max(0) as f64
}

/// v0.0.205 bounded pad geometry. The main pad
/// (calculator_pad_width, 320 at x=16, 5 columns
/// of 60 + 5 gap) and the scientific pad
/// (calculator_scientific_width, 186 = 3 columns
/// of 58 + 6 gap at x=356, ending 542) were fixed
/// literals, so at narrow 480 the whole third
/// scientific column (x=484..542: tan, tan-1,
/// sqrt, 10^x, x!, Deg) sat off-window —
/// invisible and unreachable — while the second
/// column ended at 478, flush against the edge.
/// This is the single geometry function for paint,
/// hit-testing and the retained-scene node bounds:
/// at or above the full-size width (558 = margins
/// + both pads + the inter-pad gap) and whenever
/// the scientific pad is off, geometry is the old
/// exact geometry; below it both pads shrink
/// proportionally (key widths floor, the
/// scientific pad flush right at the spacing_lg
/// margin, rounding remainder into the inter-pad
/// gap), so every key stays visible and reachable
/// with no overlap. At 480: pad 270 (keys 50),
/// scientific x=308 keys 48 ending 464.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
struct CalcGeom {
    margin: i32,
    pad_w: i32,
    key_w: i32,
    sx: i32,
    sci_w: i32,
    sci_key_w: i32,
    hx: i32,
    base_pad_w: i32,
    /// History column width, 0 when the window is too
    /// narrow to carry it beside the pads.
    hist_w: i32,
    key_h: i32,
    key_pitch: i32,
    sci_key_h: i32,
    sci_pitch: i32,
}

/// Pad top (display + memory row above it) and the status
/// band kept clear below the last key row.
const PAD_TOP: i32 = 150;
const SCI_TOP: i32 = 48;
const CALC_BOTTOM: i32 = 36;

fn calc_geom(w: i32, h: i32, scientific: bool, m: &markhor_theme::Metrics) -> CalcGeom {
    // 2026-12-19 (owner QEMU test): the pads were FIXED at
    // the token widths (320 + 186, keys 48 tall at y=150)
    // inside a 700x560 / 920x560 default, so most of the
    // window — and nearly all of a maximised one — was
    // empty dark space with a tiny keypad in the corner.
    // The token widths are now the PROPORTIONS only: the
    // pads fill the window at every size, keys grow and
    // shrink with it (GNOME/macOS Calculator behaviour),
    // and the history column joins only when there is
    // real room for it beside full-size pads, at a bounded
    // width so it never becomes the empty half either.
    let margin = m.spacing_lg.max(0);
    let gap = (m.spacing_lg + m.spacing_xs).max(0);
    let base_pad = m.calculator_pad_width.max(1);
    let base_sci = m.calculator_scientific_width.max(1);
    let hist_w = if w >= if scientific { 860 } else { 640 } {
        (w / 4).clamp(200, 300)
    } else {
        0
    };
    let hist_band = if hist_w > 0 { hist_w + 18 } else { 0 };
    let avail = (w - 2 * margin - hist_band).max(1);
    let (pad_target, sci_target) = if scientific {
        let pads = (avail - gap).max(1);
        let pad = (pads as i64 * base_pad as i64 / (base_pad + base_sci) as i64) as i32;
        (pad.max(1), (pads - pad).max(1))
    } else {
        (avail, base_sci)
    };
    let key_w = ((pad_target - 20) / 5).max(1);
    let pad_w = 5 * key_w + 20;
    let sci_key_w = ((sci_target - 12) / 3).max(1);
    let sci_w = 3 * sci_key_w + 12;
    let sx = margin + pad_w + gap;
    // Six key rows fill from the pad top to the status
    // band; the scientific rows end on the same line.
    let key_pitch = ((h - CALC_BOTTOM - PAD_TOP) / 6).max(1);
    let sci_pitch = ((h - CALC_BOTTOM - SCI_TOP) / 6).max(1);
    CalcGeom {
        margin,
        pad_w,
        key_w,
        sx,
        sci_w,
        sci_key_w,
        // No history column: hx at the edge, so every
        // `w > hx + 140` history gate stays closed.
        hx: if hist_w > 0 { w - margin - hist_w } else { w },
        base_pad_w: base_pad,
        hist_w,
        key_h: (key_pitch - 5).max(1),
        key_pitch,
        sci_key_h: (sci_pitch - 8).max(1),
        sci_pitch,
    }
}

/// Key label size for a key height: labels grow with the
/// keys, bounded so a maximised pad stays a calculator
/// and not a billboard. Pure.
fn key_font(base: f64, key_h: i32) -> f64 {
    base * (key_h as f64 / 48.0).clamp(0.8, 1.7)
}

/// 2026-12-20 audit S13-134: key labels were sized from
/// the key HEIGHT only, so at large text / narrow keys
/// "sin\u{207b}\u{b9}" ellipsised to "si\u{2026}" -- a
/// calculator key you cannot read is a dead key. The
/// label now shrinks to fit its key (measured), like a
/// real calculator's printed legends.
fn key_font_fit(ctx: &cairo::Context, m: &markhor_theme::Metrics,
                label: &str, base: f64, key_w: i32) -> f64 {
    let avail = (key_w - 6).max(8) as f64;
    let (tw, _) = markhor_render::text_size(ctx, &m.font_family, base,
        markhor_render::Weight::Semibold, label);
    if tw <= avail || tw <= 0.0 { base } else { (base * avail / tw).max(8.0) }
}

/// Minimum window for the pad that is showing (S13-134):
/// scientific needs its three extra columns, and both
/// grow with the user's text size.
fn calc_min(scientific: bool) -> (i32, i32) {
    let f = markhor_theme::Theme::load().metrics().font_size;
    let t = ((f - 11.0) / 9.0).clamp(0.0, 1.0);
    let mix = |a: i32, b: i32| a + ((b - a) as f64 * t).round() as i32;
    // Round-6 font_size 20: the memory row measures
    // 365px + gaps + margins, so 400 wide scaled it
    // down to "MCMRM+M-Conv...Scien..."; and 540 tall
    // exceeds a 1024x600 work area, so the WM could
    // not fit the window above the Dock.
    if scientific { (mix(600, 800), mix(470, 505)) }
    else { (mix(340, 470), mix(470, 505)) }
}

/// Scale an x/width inside the main pad (display,
/// convert panel, memory label) by the bounded
/// pad ratio; identity at full size, so wide
/// geometry is exact.
fn pad_scale(v: i32, g: &CalcGeom) -> i32 {
    g.margin + (v - g.margin) * g.pad_w / g.base_pad_w.max(1)
}
fn pad_scale_w(v: i32, g: &CalcGeom) -> i32 {
    (v * g.pad_w / g.base_pad_w.max(1)).max(1)
}

fn tint(c: markhor_theme::Rgba, ink: markhor_theme::Rgba, a: f64) -> markhor_theme::Rgba {
    markhor_theme::Rgba(c.0 + (ink.0 - c.0) * a, c.1 + (ink.1 - c.1) * a, c.2 + (ink.2 - c.2) * a, c.3)
}

// v0.0.84: history column geometry. Rows were painted
// newest-first from y=48 at a 24 px pitch, capped at the
// newest 18 — older rows (history caps at 50) were
// unreachable. The column now scrolls in row units.
const HIST_TOP: i32 = 48;
fn hist_pitch(m: &markhor_theme::Metrics) -> i32 { m.dense_row_height }
fn hist_row_h(m: &markhor_theme::Metrics) -> i32 { m.dense_row_height - m.spacing_xs }

fn hist_hx(w: i32, scientific: bool, m: &markhor_theme::Metrics) -> i32 {
    calc_geom(w, 0, scientific, m).hx
}

fn hist_visible_rows(h: i32, m: &markhor_theme::Metrics) -> i32 {
    // Whole rows from HIST_TOP to above the Clear History
    // button (h-64). The old 18-row cap left a tall
    // window's history column half empty; the column now
    // fills the height it is given.
    ((h - 72 - HIST_TOP).max(0) / hist_pitch(m).max(1)).max(1)
}

struct HistScrollbar {
    track_x: i32,
    track_y: i32,
    track_h: i32,
    thumb_y: i32,
    thumb_h: i32,
    max_off: i32,
    page: i32,
}

fn hist_scrollbar(w: i32, h: i32, scientific: bool, total: usize, off: i32, m: &markhor_theme::Metrics) -> Option<HistScrollbar> {
    if w <= hist_hx(w, scientific, m) + 140 {
        return None;
    }
    let visible = hist_visible_rows(h, &m);
    let max_off = total as i32 - visible;
    if max_off <= 0 {
        return None;
    }
    let track_h = (visible - 1) * hist_pitch(&m) + hist_row_h(&m);
    let (thumb_y, thumb_h) = markhor_appkit::scrollbar_thumb(
        HIST_TOP, track_h, visible, max_off, off.clamp(0, max_off));
    // Thumb painted 6 px wide in the gutter right of the
    // rows (row hits end at w-16); the press is checked
    // before the row hits.
    Some(HistScrollbar {
        track_x: w - 14, track_y: HIST_TOP, track_h,
        thumb_y, thumb_h, max_off, page: visible,
    })
}

struct Calc {
    conn: markhor_appkit::Conn,
    win: Window,
    w: i32,
    h: i32,
    theme: LiveTheme,
    icons: markhor_render::IconCache,
    hits: Hits,
    prev_hits: Hits,
    tracker: HoverTracker,
    expr: String,
    just_evaluated: bool,
    history: Vec<String>,
    // v0.0.84: history column scrollbar (row units).
    hist_scroll: i32,
    // v0.0.85: last logged memory-row geometry (log on change).
    last_mem_row: String,
    // v0.0.205: last logged pad geometry (log on change).
    last_geom: String,
    // v0.0.126: logged status / memory-label geometry.
    status_log: Vec<String>,
    mem_label_log: Vec<String>,
    hist_sb_drag: Option<(i32, i32, i32, i32, i32)>,
    last_hist_scroll: std::time::Instant,
    status: String,
    // Item I1: context menu + clipboard (display / history rows).
    menu: markhor_appkit::ContextMenu,
    clip: markhor_appkit::Clipboard,
    menu_hist: Option<usize>,
    scientific: bool,
    /// Phase 4 programmer mode: side pad shows hex/bitwise
    /// keys, integer evaluation in prog_base.
    programmer: bool,
    prog_base: u32,
    deg: bool,
    memory: f64,
    /// Last "=" result, usable as `ans` in expressions
    /// (Ans key on the scientific pad, or type a-n-s).
    /// Persisted with history/memory.
    ans: Option<f64>,
    // Convert mode. conv_cat indexes convert::CATEGORIES;
    // CATEGORIES.len() is Currency. conv_units remembers the
    // (from, to) pair per category id, currency included.
    convert_mode: bool,
    conv_cat: usize,
    conv_units: std::collections::BTreeMap<String, (String, String)>,
    conv_input: String,
    conv_fresh: bool,
    fx: Option<convert::FxRates>,
    fx_fetched_at: i64,
    fx_fetching: bool,
    fx_rx: Option<std::sync::mpsc::Receiver<Option<convert::FxRates>>>,
    last_root: (i32, i32),
    scene: markhor_render::scene::Scene,
    hits_painted: bool,
}

impl Calc {
    fn result(&self) -> Option<f64> { eval_ans(&self.expr, self.deg, self.ans) }
    fn save(&self) {
        let fx = self.fx.as_ref().map(|fx| serde_json::json!({
            "date": fx.date, "extra_date": fx.extra_date,
            "fetched_at": self.fx_fetched_at, "rates": fx.rates}));
        let v = serde_json::json!({"history": self.history, "memory": self.memory, "ans": self.ans,
            "scientific": self.scientific, "deg": self.deg,
            "programmer": self.programmer, "prog_base": self.prog_base,
            "convert_mode": self.convert_mode, "conv_category": self.conv_cat_id(),
            "conv_units": self.conv_units.iter().map(|(k, (a, b))| (k.clone(), vec![a.clone(), b.clone()])).collect::<std::collections::BTreeMap<_, _>>(),
            "fx": fx});
        let _ = markhor_core::write_toml_json(&state_path(), &v);
    }

    // ---- Convert mode ----

    fn conv_is_currency(&self) -> bool { self.conv_cat >= convert::CATEGORIES.len() }
    fn conv_cat_id(&self) -> &'static str {
        convert::CATEGORIES.get(self.conv_cat).map(|c| c.id).unwrap_or("currency")
    }
    fn conv_cat_name(&self) -> &'static str {
        convert::CATEGORIES.get(self.conv_cat).map(|c| c.name).unwrap_or("Currency")
    }
    fn conv_pair(&self) -> (String, String) {
        if let Some(pair) = self.conv_units.get(self.conv_cat_id()) {
            return pair.clone();
        }
        match convert::CATEGORIES.get(self.conv_cat) {
            Some(c) => (c.default_pair.0.into(), c.default_pair.1.into()),
            None => ("USD".into(), "EUR".into()),
        }
    }
    fn conv_set_pair(&mut self, from: String, to: String) {
        self.conv_units.insert(self.conv_cat_id().to_string(), (from, to));
        self.save();
    }
    fn conv_value(&self) -> Option<f64> {
        let v: f64 = self.conv_input.parse().ok()?;
        v.is_finite().then_some(v)
    }
    fn conv_result(&self) -> Option<f64> {
        let v = self.conv_value()?;
        let (from, to) = self.conv_pair();
        if self.conv_is_currency() {
            convert::fx_convert(self.fx.as_ref()?, &from, &to, v)
        } else {
            convert::convert(&convert::CATEGORIES[self.conv_cat], &from, &to, v)
        }
    }
    fn conv_unit_name(&self, id: &str) -> String {
        if self.conv_is_currency() {
            let name = convert::currency_name(id);
            if name.is_empty() { id.to_string() } else { format!("{} — {}", id, name) }
        } else {
            convert::unit(&convert::CATEGORIES[self.conv_cat], id)
                .map(|u| u.name.to_string()).unwrap_or_else(|| id.to_string())
        }
    }
    fn conv_symbol(&self, id: &str) -> String {
        if self.conv_is_currency() {
            id.to_string()
        } else {
            convert::unit(&convert::CATEGORIES[self.conv_cat], id)
                .map(|u| u.symbol.to_string()).unwrap_or_else(|| id.to_string())
        }
    }
    fn conv_fmt(&self, v: f64) -> String {
        if self.conv_is_currency() { convert::fmt_money(v) } else { convert::fmt_value(v) }
    }
    /// One-line honesty note under the pad: the unit rate, or
    /// for currency where the rates came from and how old
    /// they are.
    fn conv_note(&self) -> String {
        let (from, to) = self.conv_pair();
        if self.conv_is_currency() {
            if self.fx_fetching {
                return "Fetching exchange rates…".into();
            }
            return match &self.fx {
                None => "No rates yet — offline? Press Refresh. Nothing is guessed.".into(),
                Some(fx) => {
                    let fetched = markhor_appkit::fmt_date(&markhor_appkit::civil_from_days(
                        self.fx_fetched_at.div_euclid(86400)));
                    let stale = markhor_appkit::now_unix() - self.fx_fetched_at > 48 * 3600;
                    // Name exactly the source(s) behind the
                    // table on screen, with their dates. An
                    // ECB-only table says PKR is unavailable
                    // rather than letting its absence from the
                    // menu look like an oversight.
                    let source = match (fx.date.is_empty(), fx.extra_date.is_empty()) {
                        (false, false) => format!(
                            "ECB {} · +open.er-api {}", fx.date, fx.extra_date),
                        (false, true) => format!("ECB rates {}{}", fx.date,
                            if fx.rate("PKR").is_none() { " · PKR unavailable" } else { "" }),
                        (true, false) => format!("open.er-api rates {}", fx.extra_date),
                        (true, true) => "Cached rates".to_string(),
                    };
                    format!("{} · fetched {}{}", source, fetched,
                        if stale { " · stale" } else { "" })
                }
            };
        }
        let cat = &convert::CATEGORIES[self.conv_cat];
        if cat.id == "temperature" {
            return "Offsets applied — 0 °C = 32 °F = 273.15 K".into();
        }
        match convert::convert(cat, &from, &to, 1.0) {
            Some(r) => format!("1 {} = {} {}", self.conv_symbol(&from),
                convert::fmt_value(r), self.conv_symbol(&to)),
            None => String::new(),
        }
    }
    fn set_convert(&mut self, on: bool) {
        self.convert_mode = on;
        if on && self.conv_input.is_empty() {
            self.conv_input = "1".into();
            self.conv_fresh = true;
        }
        if on && self.conv_is_currency() {
            self.maybe_fetch_fx(false);
        }
        self.save();
        println!("CALCULATOR_CONVERT on={} category={}", on, self.conv_cat_id());
    }
    fn set_conv_category(&mut self, id: &str) {
        self.conv_cat = convert::category_index(id).unwrap_or(convert::CATEGORIES.len());
        if self.conv_is_currency() {
            self.maybe_fetch_fx(false);
        }
        self.save();
        println!("CALCULATOR_CONVERT_CATEGORY category={}", self.conv_cat_id());
    }
    /// Fetch rates on a worker thread when missing or older
    /// than 6 h (ECB publishes once per business day);
    /// `force` is the Refresh button. A table without PKR
    /// (pre-merge cache, or open.er-api was down) also counts
    /// as stale so the fill-in is retried on entry instead of
    /// waiting out the 6 h. Cached rates stay in use while
    /// fetching and if the fetch fails.
    fn maybe_fetch_fx(&mut self, force: bool) {
        if self.fx_fetching {
            return;
        }
        let fresh = self.fx.as_ref().is_some_and(|fx| fx.rate("PKR").is_some())
            && markhor_appkit::now_unix() - self.fx_fetched_at < 6 * 3600;
        if fresh && !force {
            return;
        }
        self.fx_fetching = true;
        let (tx, rx) = std::sync::mpsc::channel();
        self.fx_rx = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(convert::fetch_fx());
        });
    }
    fn poll_fx(&mut self) {
        let Some(rx) = &self.fx_rx else { return };
        match rx.try_recv() {
            Ok(Some(fx)) => {
                println!("CALCULATOR_FX date={} extra_date={} currencies={} pkr={}",
                    if fx.date.is_empty() { "-" } else { &fx.date },
                    if fx.extra_date.is_empty() { "-" } else { &fx.extra_date },
                    fx.rates.len() + 1, fx.rate("PKR").is_some());
                self.fx = Some(fx);
                self.fx_fetched_at = markhor_appkit::now_unix();
                self.fx_fetching = false;
                self.fx_rx = None;
                self.save();
                self.draw();
            }
            Ok(None) => {
                println!("CALCULATOR_FX fetch_failed cached={}", self.fx.is_some());
                self.fx_fetching = false;
                self.fx_rx = None;
                self.status = if self.fx.is_some() {
                    "Couldn't refresh rates — showing cached".into()
                } else {
                    "Couldn't fetch rates (offline?)".into()
                };
                self.draw();
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.fx_fetching = false;
                self.fx_rx = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {}
        }
    }
    fn open_conv_menu(&mut self, kind: &str) {
        use markhor_appkit::MenuItem;
        let (from, to) = self.conv_pair();
        let items: Vec<MenuItem> = match kind {
            "cat" => {
                let mut v: Vec<MenuItem> = convert::CATEGORIES.iter()
                    .map(|c| MenuItem::checked(c.name, &format!("conv:cat:{}", c.id), c.id == self.conv_cat_id()))
                    .collect();
                v.push(MenuItem::separator());
                v.push(MenuItem::checked("Currency", "conv:cat:currency", self.conv_is_currency()));
                v
            }
            _ => {
                let current = if kind == "from" { &from } else { &to };
                let prefix = format!("conv:{}:", kind);
                if self.conv_is_currency() {
                    match &self.fx {
                        None => vec![MenuItem::disabled("Rates not loaded yet", "conv:none")],
                        Some(fx) => {
                            // codes() is majors-first, then
                            // alphabetical; partition by
                            // membership, not count — a major
                            // with no rate (PKR in an ECB-only
                            // table) must not pull the first
                            // alphabetical code into the top
                            // section.
                            let codes = fx.codes();
                            let (majors, rest): (Vec<_>, Vec<_>) = codes.iter()
                                .partition(|c| convert::MAJOR_CURRENCIES.contains(&c.as_str()));
                            let item = |code: &String| MenuItem::checked(
                                &self.conv_unit_name(code),
                                &format!("{}{}", prefix, code),
                                code == current);
                            let mut v: Vec<MenuItem> = majors.iter().copied().map(item).collect();
                            if !rest.is_empty() {
                                v.push(MenuItem::separator());
                                v.push(MenuItem::submenu("More Currencies",
                                    rest.iter().copied().map(item).collect()));
                            }
                            v
                        }
                    }
                } else {
                    convert::CATEGORIES[self.conv_cat].units.iter()
                        .map(|u| MenuItem::checked(
                            &format!("{} ({})", u.name, u.symbol),
                            &format!("{}{}", prefix, u.id),
                            u.id == current.as_str()))
                        .collect()
                }
            }
        };
        let (x, y) = self.last_root;
        self.menu.open(&self.conn, x, y, items);
        println!("CALCULATOR_MENU kind=convert-{}", kind);
    }
    fn conv_press(&mut self, key: &str) {
        match key {
            "AC" => {
                self.conv_input.clear();
                self.conv_fresh = false;
            }
            "⌫" => {
                self.conv_input.pop();
                self.conv_fresh = false;
            }
            "±" => {
                if let Some(rest) = self.conv_input.strip_prefix('-') {
                    self.conv_input = rest.to_string();
                } else if !self.conv_input.is_empty() {
                    self.conv_input = format!("-{}", self.conv_input);
                }
                self.conv_fresh = false;
            }
            "=" => {
                // Record, then chain: the result becomes the
                // new input with the units swapped.
                if let (Some(v), Some(r)) = (self.conv_value(), self.conv_result()) {
                    let (from, to) = self.conv_pair();
                    let line = format!("{} {} = {} {}",
                        self.conv_fmt(v), self.conv_symbol(&from),
                        self.conv_fmt(r), self.conv_symbol(&to));
                    self.history.push(line.clone());
                    if self.history.len() > 50 {
                        self.history.remove(0);
                    }
                    self.hist_scroll = 0;
                    self.conv_input = convert::fmt_value(r);
                    self.conv_fresh = true;
                    self.conv_set_pair(to, from);
                    println!("CALCULATOR_CONVERT_EVAL {}", line);
                }
            }
            "." => {
                if self.conv_fresh || self.conv_input.is_empty() || self.conv_input == "-" {
                    self.conv_input = if self.conv_input == "-" { "-0.".into() } else { "0.".into() };
                } else if !self.conv_input.contains('.') {
                    self.conv_input.push('.');
                }
                self.conv_fresh = false;
            }
            _ if key.chars().all(|c| c.is_ascii_digit()) && !key.is_empty() => {
                if self.conv_fresh || self.conv_input == "0" {
                    self.conv_input = key.to_string();
                } else if self.conv_input.len() < 16 {
                    self.conv_input.push_str(key);
                }
                self.conv_fresh = false;
            }
            _ => {}
        }
        self.draw();
    }
    fn act(&mut self, action: &str) {
        match action {
            "about" => { markhor_core::apps::launch(&["markhor-settings".into(), "--about-app".into(), "markhor-calculator".into()]); }
            "copy-result" => self.calc_menu_action("ctx:copy-result"),
            "paste" => { if let Some(t) = self.clip.get_text(&self.conn) {
                if self.convert_mode {
                    // Paste a plain number into the convert field.
                    let num: String = t.trim().chars()
                        .filter(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | 'e' | 'E' | '+')).collect();
                    if num.parse::<f64>().is_ok() { self.conv_input = num; self.conv_fresh = true; }
                } else {
                    let clean: String = t.chars().filter(|c| c.is_ascii_alphanumeric() || "+-*/%^().! ".contains(*c)).collect();
                    if !clean.trim().is_empty() { self.expr = clean.trim().to_string(); self.just_evaluated = false; }
                }
            } }
            "sci:toggle" => { self.scientific = !self.scientific; if !self.scientific { self.programmer = false; } self.save();
                // Grow/shrink by the scientific pad's share,
                // keeping whatever width (and history column)
                // the user had — never jump to a fixed huge
                // window.
                let (mw, mh) = calc_min(self.scientific);
                markhor_appkit::set_size_hints(&self.conn, self.win,
                    markhor_appkit::WindowSize::capped(mw, mh, 1152, 880));
                let nw = if self.scientific {
                    (self.w + 240).clamp(mw, 1152)
                } else {
                    (self.w - 240).clamp(mw, 1152)
                };
                let _ = self.conn.configure_window(self.win, &ConfigureWindowAux::new().width(nw as u32));
                self.w = nw; println!("CALCULATOR_SCIENTIFIC on={}", self.scientific); }
            "deg:toggle" => { self.deg = !self.deg; self.save(); }
            "prog:toggle" => {
                self.programmer = !self.programmer;
                if self.programmer && !self.scientific {
                    // Programmer keys live on the side pad.
                    self.act("sci:toggle");
                    self.programmer = true;
                }
                self.status = if self.programmer {
                    self.prog_readout()
                } else {
                    String::new()
                };
                self.save();
                println!("CALCULATOR_PROGRAMMER on={} base={}", self.programmer, self.prog_base);
            }
            _ if action.starts_with("prog:base:") => {
                if let Ok(b) = action.trim_start_matches("prog:base:").parse::<u32>() {
                    // Re-express the current value in the new base.
                    if let Some(v) = eval_prog(&self.expr, self.prog_base) {
                        self.expr = fmt_base(v, b);
                        self.just_evaluated = true;
                    }
                    self.prog_base = b;
                    self.status = self.prog_readout();
                    self.save();
                    println!("CALCULATOR_PROG_BASE base={}", b);
                }
            }
            "hist:clear" => { self.history.clear(); self.hist_scroll = 0; self.save(); self.status = "History cleared".into(); }
            "conv:toggle" => { let on = !self.convert_mode; self.set_convert(on); }
            "conv:cat-menu" => self.open_conv_menu("cat"),
            "conv:from-menu" => self.open_conv_menu("from"),
            "conv:to-menu" => self.open_conv_menu("to"),
            "conv:swap" => { let (a, b) = self.conv_pair(); self.conv_set_pair(b, a); }
            "conv:refresh" => self.maybe_fetch_fx(true),
            _ if action.starts_with("conv:menu:") => {
                let id = action.trim_start_matches("conv:menu:").to_string();
                if id == "off" {
                    self.set_convert(false);
                } else {
                    self.set_conv_category(&id);
                    self.set_convert(true);
                }
            }
            "mem:mc" => { self.memory = 0.0; self.save(); println!("CALCULATOR_MEMORY op=mc value=0"); }
            "mem:mr" => { self.expr = fmt(self.memory); self.just_evaluated = true; println!("CALCULATOR_MEMORY op=mr value={}", fmt(self.memory)); }
            "mem:m+" => { if let Some(v) = self.result() { self.memory += v; self.save(); self.status = format!("Memory {}", fmt(self.memory)); println!("CALCULATOR_MEMORY op=m+ value={}", fmt(self.memory)); } }
            "mem:m-" => { if let Some(v) = self.result() { self.memory -= v; self.save(); self.status = format!("Memory {}", fmt(self.memory)); println!("CALCULATOR_MEMORY op=m- value={}", fmt(self.memory)); } }
            _ => { if let Some(k) = action.strip_prefix("key:") { let k = k.to_string(); self.press(&k); } }
        }
        self.draw();
    }

    fn press(&mut self, key: &str) {
        if self.convert_mode {
            self.conv_press(key);
            return;
        }
        if self.programmer {
            self.prog_press(key);
            return;
        }
        match key {
            "AC" => {
                self.expr.clear();
                self.just_evaluated = false;
            }
            "⌫" => {
                self.expr.pop();
                self.just_evaluated = false;
            }
            "=" => {
                if let Some(v) = self.result() {
                    let line = format!("{} = {}", self.expr, fmt(v));
                    self.history.push(line.clone());
                    if self.history.len() > 50 {
                        self.history.remove(0);
                    }
                    self.hist_scroll = 0;
                    self.ans = Some(v);
                    self.expr = fmt(v);
                    self.just_evaluated = true;
                    self.save();
                    println!("CALCULATOR_EVAL expr={} result={}", line, fmt(v));
                } else if !self.expr.is_empty() {
                    self.status = "Invalid expression".into();
                }
            }
            "±" => {
                // Negate the trailing number, or wrap everything.
                if self.just_evaluated {
                    if let Some(v) = self.result() {
                        self.expr = fmt(-v);
                    }
                } else {
                    self.expr = format!("-({})", self.expr);
                }
                self.just_evaluated = false;
            }
            "%" => {
                // Percent of the current value (macOS behaviour for a
                // lone entry); inside an expression it stays modulo.
                if let Some(v) = self.result() {
                    if self.expr.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '-') {
                        self.expr = fmt(v / 100.0);
                        self.just_evaluated = true;
                    } else {
                        self.expr.push('%');
                    }
                }
            }
            "x²" => {
                if let Some(v) = self.result() {
                    self.expr = fmt(v * v);
                    self.just_evaluated = true;
                }
            }
            "x!" => { self.expr.push('!'); self.just_evaluated = false; }
            "1/x" => { if let Some(v) = self.result() { if v != 0.0 { self.expr = fmt(1.0 / v); self.just_evaluated = true; } } }
            "10^x" => { self.expr = format!("10^({})", self.expr); self.just_evaluated = false; }
            "√" => {
                self.expr.push_str("sqrt(");
                self.just_evaluated = false;
            }
            "π" => {
                if self.just_evaluated {
                    self.expr.clear();
                }
                self.expr.push_str("pi");
                self.just_evaluated = false;
            }
            "ans" => {
                if self.ans.is_none() {
                    self.status = "No answer yet — press = first".into();
                } else {
                    if self.just_evaluated {
                        self.expr.clear();
                    }
                    self.expr.push_str("ans");
                    self.just_evaluated = false;
                }
            }
            _ => {
                // Digits, dot, operators, parentheses.
                if self.just_evaluated && key.chars().all(|c| c.is_ascii_digit() || c == '.') {
                    self.expr.clear();
                }
                self.just_evaluated = false;
                self.expr.push_str(key);
            }
        }
        self.draw();
    }

    fn prog_readout(&self) -> String {
        match eval_prog(&self.expr, self.prog_base) {
            Some(v) => format!(
                "DEC {} · HEX {} · OCT {} · BIN {}",
                v,
                fmt_base(v, 16),
                fmt_base(v, 8),
                fmt_base(v, 2)
            ),
            None => format!("Programmer · {} — digits and bitwise keys", base_name(self.prog_base)),
        }
    }

    fn prog_press(&mut self, key: &str) {
        match key {
            "AC" => {
                self.expr.clear();
                self.just_evaluated = false;
            }
            "\u{232b}" => {
                // Delete a whole word operator or one char.
                for op in [" AND ", " OR ", " XOR ", "NOT ", "<<", ">>"] {
                    if self.expr.ends_with(op) {
                        self.expr.truncate(self.expr.len() - op.len());
                        self.status = self.prog_readout();
                        self.draw();
                        return;
                    }
                }
                self.expr.pop();
                self.just_evaluated = false;
            }
            "=" => {
                if let Some(v) = eval_prog(&self.expr, self.prog_base) {
                    let line = format!(
                        "{} = {} ({})",
                        self.expr,
                        fmt_base(v, self.prog_base),
                        base_name(self.prog_base)
                    );
                    self.history.push(line.clone());
                    if self.history.len() > 50 {
                        self.history.remove(0);
                    }
                    self.hist_scroll = 0;
                    self.ans = Some(v as f64);
                    self.expr = fmt_base(v, self.prog_base);
                    self.just_evaluated = true;
                    self.save();
                    println!("CALCULATOR_PROG expr={} result={}", line, v);
                } else if !self.expr.is_empty() {
                    self.status = "Invalid programmer expression".into();
                    self.draw();
                    return;
                }
            }
            "AND" | "OR" | "XOR" => {
                self.expr.push_str(&format!(" {} ", key));
                self.just_evaluated = false;
            }
            "NOT" => {
                self.expr = format!("NOT ({})", self.expr);
                self.just_evaluated = false;
            }
            "<<" | ">>" | "(" | ")" | "+" | "\u{2212}" | "\u{d7}" | "\u{f7}" | "%" | "^" => {
                self.expr.push_str(key);
                self.just_evaluated = false;
            }
            "\u{b1}" => {
                if let Some(v) = eval_prog(&self.expr, self.prog_base) {
                    self.expr = fmt_base(-v, self.prog_base);
                    self.just_evaluated = true;
                }
            }
            _ => {
                // Digits / A-F valid in the current base only.
                let up = key.to_uppercase();
                if up.len() == 1
                    && up.chars().next().map(|c| c.is_digit(self.prog_base)).unwrap_or(false)
                {
                    if self.just_evaluated {
                        self.expr.clear();
                    }
                    self.just_evaluated = false;
                    self.expr.push_str(&up);
                } else {
                    self.status = format!(
                        "{} is not available in Programmer ({}) mode",
                        key,
                        base_name(self.prog_base)
                    );
                    self.draw();
                    return;
                }
            }
        }
        self.status = self.prog_readout();
        self.draw();
    }

    fn hist_scrollbar_shown(&self, m: &Metrics) -> bool {
        match m.scrollbar_visibility.as_str() {
            "when-scrolling" => {
                self.hist_sb_drag.is_some()
                    || self.last_hist_scroll.elapsed().as_millis() < 1200
            }
            _ => true,
        }
    }

    /// v0.0.84 history scrollbar press: thumb press drags
    /// (grab offset preserved, no jump), track click
    /// pages/jumps per scrollbar_click, only while shown,
    /// checked before the history row hits.
    fn hist_scrollbar_press(&mut self, x: i32, y: i32) -> bool {
        let m = self.theme.metrics.clone();
        if !self.hist_scrollbar_shown(&m) {
            return false;
        }
        let Some(sb) = hist_scrollbar(self.w, self.h, self.scientific, self.history.len(), self.hist_scroll, &self.theme.metrics)
        else {
            return false;
        };
        if x < sb.track_x - m.spacing_xs
            || x >= self.w
            || y < sb.track_y || y >= sb.track_y + sb.track_h {
            return false;
        }
        self.last_hist_scroll = std::time::Instant::now();
        if y >= sb.thumb_y && y < sb.thumb_y + sb.thumb_h {
            self.hist_sb_drag = Some((y - sb.thumb_y, sb.track_y, sb.track_h, sb.thumb_h, sb.max_off));
            println!("CALC_HIST_SB_DRAG_BEGIN offset={} max={} grab={}",
                self.hist_scroll.clamp(0, sb.max_off), sb.max_off, y - sb.thumb_y);
        } else {
            let next = markhor_appkit::scrollbar_click_scroll(
                y, sb.track_y, sb.track_h,
                self.hist_scroll.clamp(0, sb.max_off), sb.max_off, sb.page,
                m.scrollbar_click == "position");
            self.hist_scroll = next;
            println!("CALC_HIST_SB_TRACK offset={} max={}", next, sb.max_off);
        }
        self.draw();
        true
    }

    /// v0.0.84: paint the history thumb, only while shown
    /// per scrollbar_visibility.
    fn paint_hist_scrollbar(&self, ctx: &cairo::Context, m: &Metrics, t: &Theme) {
        if self.hist_scrollbar_shown(m) {
            if let Some(sb) = hist_scrollbar(self.w, self.h, self.scientific, self.history.len(), self.hist_scroll, &self.theme.metrics) {
                markhor_render::fill_rounded(ctx, sb.track_x as f64, sb.thumb_y as f64,
                    markhor_appkit::SCROLLBAR_THUMB_W, sb.thumb_h as f64, markhor_appkit::SCROLLBAR_THUMB_W / 2.0,
                    t.colors.c(&t.colors.text_secondary).with_alpha(markhor_appkit::SCROLLBAR_THUMB_ALPHA));
            }
        }
    }

    /// v0.0.43: retained-scene draw. Nodes: backdrop /
    /// display+memory-or-convert panel / one node per pad
    /// key / scientific header + one node per scientific
    /// key / history column / status strip. Typing repaints
    /// the display node only (plus history on equals, status
    /// when it changes); hover/press/focus repaints the one
    /// key; an unchanged frame paints/presents 0.
    fn draw(&mut self) {
        use markhor_render::scene::{Bounds, NodeSpec, VersionBuilder};
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        let (w, h) = (self.w, self.h);
        let g = calc_geom(w, h, self.scientific, &m);
        let geo = format!("CALC_GEOM w={} h={} sci={} pad={} key={}x{} sx={} sci_key={} sci_end={} hx={} hist_w={} pad_bottom={}",
            w, h, self.scientific, g.pad_w, g.key_w, g.key_h, g.sx, g.sci_key_w, g.sx + g.sci_w, g.hx, g.hist_w,
            PAD_TOP + 5 * g.key_pitch + g.key_h);
        if geo != self.last_geom {
            println!("{}", geo);
            self.last_geom = geo;
        }
        let gen = self.theme.generation;
        self.prev_hits = self.hits.clone();
        let base = |id: u64, b: Bounds, extra: &dyn Fn(&mut VersionBuilder)| -> NodeSpec {
            let mut v = VersionBuilder::new();
            v.u64(gen).str(&t.mode).u64(id);
            extra(&mut v);
            NodeSpec::new(id, b, v.finish())
        };
        let mut specs: Vec<NodeSpec> = Vec::new();
        specs.push(base(1, Bounds::new(0, 0, w, h), &|_| {}));
        {
            let b = Bounds::new(0, 0, (g.margin + g.pad_w + g.margin).min(w), 150.min(h));
            let ctl = self.ctl_fp(b);
            let (expr, deg, memory, ans) = (self.expr.clone(), self.deg, self.memory, self.ans);
            let prog = (self.programmer, self.prog_base);
            let scientific = self.scientific;
            let conv = (self.convert_mode, self.conv_cat, self.conv_input.clone(),
                        self.conv_pair(), self.fx_fetching, self.fx_fetched_at,
                        self.fx.as_ref().map(|f| f.date.clone()).unwrap_or_default(),
                        self.fx.as_ref().map(|f| f.extra_date.clone()).unwrap_or_default(),
                        self.fx.as_ref().map(|f| f.rates.len()).unwrap_or(0));
            specs.push(base(2, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&expr).bool(deg).f64(memory).f64(ans.unwrap_or(f64::NAN)).bool(scientific)
                    .bool(prog.0).u64(prog.1 as u64)
                    .bool(conv.0).u64(conv.1 as u64).str(&conv.2)
                    .str(&conv.3.0).str(&conv.3.1).bool(conv.4)
                    .i64(conv.5).str(&conv.6).str(&conv.7).u64(conv.8 as u64);
            }));
        }
        // Pad keys (geometry mirrors draw_body's pad).
        let rows: [[(&str, u8, i32); 5]; 6] = [
            [("AC", 1, 1), ("\u{232b}", 1, 1), ("\u{b1}", 1, 1), ("%", 1, 1), ("\u{f7}", 2, 1)],
            [("\u{221a}", 1, 1), ("x\u{b2}", 1, 1), ("\u{3c0}", 1, 1), ("(", 1, 1), (")", 1, 1)],
            [("7", 0, 1), ("8", 0, 1), ("9", 0, 1), ("\u{d7}", 2, 1), ("^", 1, 1)],
            [("4", 0, 1), ("5", 0, 1), ("6", 0, 1), ("\u{2212}", 2, 1), ("ln", 1, 1)],
            [("1", 0, 1), ("2", 0, 1), ("3", 0, 1), ("+", 2, 1), ("e", 1, 1)],
            [("0", 0, 2), (".", 0, 1), ("=", 3, 2), ("", 9, 0), ("", 9, 0)],
        ];
        let mut kid = 100u64;
        for (r, row) in rows.iter().enumerate() {
            let mut c = 0i32;
            for (label, kind, span) in row.iter() {
                if *kind == 9 { continue; }
                let cellw = g.key_w * span + 5 * (span - 1);
                let b = Bounds::new(g.margin + c * (g.key_w + 5), PAD_TOP + r as i32 * g.key_pitch, cellw, g.key_h);
                let ctl = self.ctl_fp(b);
                let (label, convert) = (label.to_string(), self.convert_mode);
                specs.push(base(kid, b, &move |v: &mut VersionBuilder| {
                    v.u64(ctl).str(&label).bool(convert);
                }));
                kid += 1;
                c += span;
            }
        }
        if self.scientific {
            let sx = g.sx;
            let b = Bounds::new(sx, 0, g.sci_w + 18, 48);
            let ctl = self.ctl_fp(b);
            specs.push(base(200, b, &move |v: &mut VersionBuilder| { v.u64(ctl); }));
            let actions = ["sin(","cos(","tan(","asin(","acos(","atan(","log(","ln(",
                "\u{221a}","x\u{b2}","^","10^x","exp(","1/x","x!","\u{3c0}","e","deg:toggle"];
            for (i, action) in actions.iter().enumerate() {
                let b = Bounds::new(sx + (i % 3) as i32 * (g.sci_key_w + 6), SCI_TOP + (i / 3) as i32 * g.sci_pitch, g.sci_key_w, g.sci_key_h);
                let ctl = self.ctl_fp(b);
                let (action, convert, deg) = (action.to_string(), self.convert_mode, self.deg);
                let prog = (self.programmer, self.prog_base);
                specs.push(base(201 + i as u64, b, &move |v: &mut VersionBuilder| {
                    v.u64(ctl).str(&action).bool(convert).bool(deg).bool(prog.0).u64(prog.1 as u64);
                }));
            }
        }
        let hx = g.hx;
        if w > hx + 140 {
            let b = Bounds::new(hx - 8, 0, w - hx + 8, h);
            let ctl = self.ctl_fp(b);
            // v0.0.84: clamp here (and in draw_body) so a
            // clear or resize cannot strand the offset.
            let hist_max = (self.history.len() as i32 - hist_visible_rows(h, &self.theme.metrics)).max(0);
            self.hist_scroll = self.hist_scroll.clamp(0, hist_max);
            let hist_scroll = self.hist_scroll;
            let hist_sb_shown = self.hist_scrollbar_shown(&m);
            let hist_total = self.history.len();
            let history = self.history.clone();
            specs.push(base(300, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).i64(hist_scroll as i64).bool(hist_sb_shown)
                    .u64(hist_total as u64);
                for line in &history { v.str(line); }
            }));
        }
        {
            let b = Bounds::new(0, (h - 32).max(0), (g.margin + g.pad_w + g.margin).min(w), 32.min(h));
            let ctl = self.ctl_fp(b);
            let note = if self.convert_mode {
                if self.status.is_empty() { self.conv_note() } else { self.status.clone() }
            } else { self.status.clone() };
            specs.push(base(400, b, &move |v: &mut VersionBuilder| {
                v.u64(ctl).str(&note);
            }));
        }
        self.hits_painted = false;
        let bounds: std::collections::HashMap<u64, Bounds> =
            specs.iter().map(|s| (s.id, s.bounds)).collect();
        let mut scene = std::mem::take(&mut self.scene);
        // Present via changed-block diff (v0.0.38 pattern):
        // adjacent node damage would otherwise merge into
        // one bounding present (display+history on equals).
        scene.frame_present_changed_begin();
        let mut stats = scene.frame_to_surface(w, h, &specs, &mut |id, ctx, _nw, _nh| {
            self.paint_node(id, ctx, bounds[&id], &m, &t);
        });
        scene.frame_present_changed_finish(&self.conn, self.win, w, h, m.repaint_block_px, &mut stats);
        self.scene = scene;
    }

    /// Paint one scene node: run the original full-body
    /// painter clipped to the node's bounds (the v0.0.40
    /// Settings band pattern). The first node painted in a
    /// frame captures the hit list the body rebuilds; later
    /// nodes discard theirs. An unchanged frame paints no
    /// node and keeps the previous hits. Named delta: text
    /// grayscale AA on transparent retained rasters.
    fn paint_node(&mut self, id: u64, ctx: &cairo::Context, b: markhor_render::scene::Bounds, m: &Metrics, t: &Theme) {
        if id == 1 {
            markhor_render::set(ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, b.w as f64, b.h as f64);
            let _ = ctx.fill();
            return;
        }
        let mut fo = cairo::FontOptions::new().unwrap();
        fo.set_antialias(cairo::Antialias::Gray);
        ctx.set_font_options(&fo);
        ctx.save().unwrap();
        ctx.rectangle(0.0, 0.0, b.w as f64, b.h as f64);
        ctx.clip();
        ctx.translate(-b.x as f64, -b.y as f64);
        let saved = std::mem::take(&mut self.hits);
        self.draw_body(ctx.clone(), m.clone(), t.clone());
        if self.hits_painted {
            self.hits = saved;
        } else {
            self.hits_painted = true;
        }
        ctx.restore().unwrap();
    }

    /// v0.0.43 scene: fingerprint of control states (hover /
    /// pressed / focused / disabled) for hit regions from the
    /// previous frame intersecting `b`, so a hover change
    /// repaints only the node(s) containing that control.
    fn ctl_fp(&self, b: markhor_render::scene::Bounds) -> u64 {
        use markhor_render::scene::VersionBuilder;
        let mut v = VersionBuilder::new();
        for (x, y, w, h, action) in &self.prev_hits.list {
            if *x < b.x + b.w && b.x < x + w && *y < b.y + b.h && b.y < y + h {
                let st = self.tracker.state(&self.prev_hits, action);
                // Only pointer/keyboard states hash: the
                // hit list itself grows/shrinks with
                // content (a new history row) and disabled
                // flags lag one frame behind the state
                // change that caused them; both are already
                // covered by the node's own fingerprint.
                if st.hovered || st.pressed || st.focused {
                    v.str(action).bool(st.hovered).bool(st.pressed).bool(st.focused).bool(st.disabled);
                }
            }
        }
        v.finish()
    }

    fn draw_body(&mut self, ctx: cairo::Context, m: Metrics, t: Theme) {
        let (w, h) = (self.w, self.h);
        let g = calc_geom(w, h, self.scientific, &m);
        {
            markhor_render::set(&ctx, t.colors.c(&t.colors.background));
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            let pad_w = g.pad_w;
            if self.convert_mode {
                // Convert panel (macOS Convert-menu style): it
                // takes the display + memory-row space; the pad
                // below stays live for digits/./⌫/AC/±/=.
                markhor_render::fill_rounded(&ctx, 16.0, 16.0, pad_w as f64, 128.0, m.radius_xl, t.colors.c(&t.colors.surface));
                let currency = self.conv_is_currency();
                let (from, to) = self.conv_pair();
                // Category / swap / refresh / off row.
                // Measured widths (v0.0.49 pattern): guessed
                // literals ellipsised "Refresh" to "Refr...".
                let cat_w = markhor_appkit::button_width(&ctx, &format!("{} \u{25be}", self.conv_cat_name()), &m);
                // v0.0.85: measured, not guessed — "⇄ Swap" at
                // the old 64 px ellipsised inside its insets.
                let swap_w = markhor_appkit::button_width(&ctx, if currency { "⇄" } else { "⇄ Swap" }, &m);
                let cat_label = format!("{} ▾", self.conv_cat_name());
                let from_label = format!("{} ▾", if currency { from.clone() } else { self.conv_unit_name(&from) });
                let to_label = format!("{} ▾", if currency { to.clone() } else { self.conv_unit_name(&to) });
                btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, pad_scale(24, &g), 24, cat_w,
                    &cat_label, false, "conv:cat-menu", false, &m, &t);
                btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, pad_scale(28, &g) + cat_w, 24, swap_w,
                    if currency { "⇄" } else { "⇄ Swap" }, false, "conv:swap", false, &m, &t);
                let mut next_x = pad_scale(32, &g) + cat_w + swap_w;
                if currency {
                    let refresh_w = markhor_appkit::button_width(&ctx, "Refresh", &m);
                    btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, next_x, 24, refresh_w,
                        "Refresh", false, "conv:refresh", self.fx_fetching, &m, &t);
                    next_x += refresh_w + m.spacing_xs;
                }
                btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, next_x, 24, (pad_scale(328, &g) - next_x).max(1),
                    "Convert", true, "conv:toggle", false, &m, &t);
                // From field: typed value + unit selector.
                let shown_in = if self.conv_input.is_empty() { "0".to_string() } else { self.conv_input.clone() };
                markhor_render::draw_text_box(&ctx, pad_scale(28, &g) as f64, 66.0, pad_scale_w(168, &g) as f64, &m.font_family, m.font_size + 10.0, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), &shown_in, false);
                btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, pad_scale(204, &g), 62, pad_scale_w(124, &g),
                    &from_label,
                    false, "conv:from-menu", false, &m, &t);
                markhor_render::fill_rounded(&ctx, pad_scale(28, &g) as f64, 98.0, pad_scale_w(300, &g) as f64, 1.0, 0.5, t.colors.c(&t.colors.border));
                // To field: live result + unit selector. No
                // rates loaded means an honest dash, never a
                // made-up number.
                let shown_out = match self.conv_result() {
                    Some(r) => self.conv_fmt(r),
                    None => "—".to_string(),
                };
                markhor_render::draw_text_box(&ctx, pad_scale(28, &g) as f64, 106.0, pad_scale_w(168, &g) as f64, &m.font_family, m.font_size + 10.0, markhor_render::Weight::Bold, t.colors.c(&t.colors.accent), &shown_out, false);
                btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, pad_scale(204, &g), 102, pad_scale_w(124, &g),
                    &to_label,
                    false, "conv:to-menu", false, &m, &t);
            } else {
            // Display.
            markhor_render::fill_rounded(&ctx, 16.0, 16.0, pad_w as f64, 92.0, m.radius_xl, t.colors.c(&t.colors.surface));
            let shown_expr = if self.programmer {
                format!("{}  {}", base_name(self.prog_base), if self.expr.is_empty() { "0".into() } else { self.expr.clone() })
            } else if self.expr.is_empty() { "0".to_string() } else { self.expr.clone() };
            // 2026-12-30: display is right-aligned (macOS
            // Calculator) and the expression line only
            // shows when it says more than the result —
            // no duplicated "0" over "0" at rest.
            let show_expr_line = self.programmer
                || shown_expr.chars().any(|c| "+-\u{2212}\u{00d7}\u{00f7}*/^%()".contains(c));
            if show_expr_line {
                let (tw, _) = markhor_render::text_size(&ctx, &m.font_family, m.font_size + 2.0, markhor_render::Weight::Normal, &shown_expr);
                let ex = (16 + pad_w - 20) as f64 - tw.min((pad_w - 24) as f64);
                markhor_render::draw_text_box(&ctx, ex.max(28.0), 26.0, (pad_w - 24) as f64, &m.font_family, m.font_size + 2.0, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &shown_expr, false);
            }
            let result = if self.programmer {
                match eval_prog(&self.expr, self.prog_base) {
                    Some(v) => fmt_base(v, self.prog_base),
                    None => if self.expr.is_empty() { "0".into() } else { "…".into() },
                }
            } else { match self.result() {
                Some(v) => fmt(v),
                None => {
                    if self.expr.is_empty() {
                        "0".into()
                    } else {
                        "…".into()
                    }
                }
            } };
            let (rtw, _) = markhor_render::text_size(&ctx, &m.font_family, m.font_size * 2.3, markhor_render::Weight::Bold, &result);
            let rx = (16 + pad_w - 20) as f64 - rtw.min((pad_w - 24) as f64);
            markhor_render::draw_text_box(&ctx, rx.max(28.0), 52.0, (pad_w - 24) as f64, &m.font_family, m.font_size * 2.3, markhor_render::Weight::Bold, t.colors.c(&t.colors.text), &result, false);
            // Memory + Convert + scientific toggle row.
            // v0.0.85: measured widths (selection_padding_x
            // inset) placed by mem_row_layout — the old
            // guessed 38/64 px widths ellipsised MC/MR/M+/M-
            // to "..." and Convert to "Con...".
            let has_result = self.result().is_some();
            let row: [(&str, &str); 6] = [
                ("MC", "mem:mc"),
                ("MR", "mem:mr"),
                ("M+", "mem:m+"),
                ("M−", "mem:m-"),
                ("Convert", "conv:toggle"),
                (if self.scientific { "Basic" } else { "Scientific" }, "sci:toggle"),
            ];
            let widths = row.map(|(label, _)| {
                markhor_appkit::button_width_inset(&ctx, label, &m, m.selection_padding_x)
            });
            let layout = mem_row_layout(widths, m.spacing_xs, 16, 16 + pad_w);
            let geo = format!("CALC_MEM_ROW mc={},{} mr={},{} mplus={},{} mminus={},{} convert={},{} sci={},{}",
                layout[0].0, layout[0].1, layout[1].0, layout[1].1,
                layout[2].0, layout[2].1, layout[3].0, layout[3].1,
                layout[4].0, layout[4].1, layout[5].0, layout[5].1);
            if geo != self.last_mem_row {
                println!("{}", geo);
                self.last_mem_row = geo;
            }
            for (i, (label, action)) in row.iter().enumerate() {
                // Honest disabled: nothing to clear/recall when
                // memory is empty; nothing to add without a result.
                let dis = match *action {
                    "mem:mc" | "mem:mr" => self.memory == 0.0,
                    "mem:m+" | "mem:m-" => !has_result,
                    _ => false,
                };
                btn_dis_compact(&self.tracker, &self.prev_hits, &mut self.hits, &ctx,
                    layout[i].0, 114, layout[i].1, label,
                    *action == "sci:toggle" && self.scientific, action, dis, &m, &t);
            }
            if self.memory == 0.0 {
                if let Some(a) = self.ans {
                    let ans_line = format!("Ans = {}", fmt(a));
                    markhor_render::draw_text_box(&ctx, pad_scale(272, &g) as f64, 24.0, mem_label_max_w(pad_scale(272, &g), 16 + pad_w, m.spacing_md), &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.accent), &ans_line, false);
                }
            }
            if self.memory != 0.0 {
                let mem_line = format!("M = {}", fmt(self.memory));
                let (line_w, _) = markhor_render::text_size(&ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, &mem_line);
                let mem_x = pad_scale(272, &g);
                let mem_max = mem_label_max_w(mem_x, 16 + pad_w, m.spacing_md);
                let mem_log = format!("line_w={} max_w={} x={} w={} chars={}",
                    line_w.round() as i32, mem_max.round() as i32, mem_x, w,
                    mem_line.chars().count());
                if !self.mem_label_log.contains(&mem_log) {
                    println!("CALC_MEM_LABEL {}", mem_log);
                    self.mem_label_log.push(mem_log);
                }
                markhor_render::draw_text_box(&ctx, pad_scale(272, &g) as f64, 24.0, mem_max, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.accent), &mem_line, false);
            }
            } // end non-convert display + memory row
            // Pad: 5 columns x 6 rows, (label, kind, span).
            // kind: 0 digit, 1 function, 2 operator, 3 equals.
            let rows: [[(&str, u8, i32); 5]; 6] = [
                [("AC", 1, 1), ("⌫", 1, 1), ("±", 1, 1), ("%", 1, 1), ("÷", 2, 1)],
                [("√", 1, 1), ("x²", 1, 1), ("π", 1, 1), ("(", 1, 1), (")", 1, 1)],
                [("7", 0, 1), ("8", 0, 1), ("9", 0, 1), ("×", 2, 1), ("^", 1, 1)],
                [("4", 0, 1), ("5", 0, 1), ("6", 0, 1), ("−", 2, 1), ("ln", 1, 1)],
                [("1", 0, 1), ("2", 0, 1), ("3", 0, 1), ("+", 2, 1), ("e", 1, 1)],
                [("0", 0, 2), (".", 0, 1), ("=", 3, 2), ("", 9, 0), ("", 9, 0)],
            ];
            let bw = g.key_w;
            let bh = g.key_h;
            let gx = g.margin;
            let gy = PAD_TOP;
            for (r, row) in rows.iter().enumerate() {
                let mut c = 0i32;
                for (label, kind, span) in row.iter() {
                    if *kind == 9 {
                        continue;
                    }
                    let cellw = bw * span + 5 * (span - 1);
                    let x = gx + c * (bw + 5);
                    let y = gy + r as i32 * g.key_pitch;
                    let (mut bg, fg) = match kind {
                        // 2026-12-21 filled pairs (supersedes
                        // S17-012's readable_on, which put
                        // black on the orange operators and
                        // the dark-blue equals key): white ink,
                        // fill deepened to >= 4.6:1; a yellow
                        // accent keeps its fill + black ink.
                        2 => markhor_theme::filled_pair("#ff9f0a"),
                        3 => t.colors.accent_pair(),
                        1 => (t.colors.c(&t.colors.border).with_alpha(0.55), t.colors.c(&t.colors.text)),
                        _ => (t.colors.c(&t.colors.surface), t.colors.c(&t.colors.text)),
                    };
                    let action = match *label {
                        "÷" => "/",
                        "×" => "*",
                        "−" => "-",
                        "ln" => "ln(",
                        other => other,
                    };
                    // In convert mode only entry keys are live;
                    // operators/functions dim and take no hits.
                    let live = !self.convert_mode
                        || label.chars().all(|c| c.is_ascii_digit())
                        || matches!(*label, "." | "AC" | "⌫" | "±" | "=");
                    let st = self.tracker.state(&self.prev_hits, &format!("key:{}", action));
                    // Hover/pressed on a FILLED key move the
                    // fill away from its ink (darken under
                    // white, lighten under black): tinting
                    // toward the text colour lightened the
                    // blue/orange in dark mode and ate the
                    // contrast the pair just bought.
                    let shade = if matches!(*kind, 2 | 3) {
                        if fg.0 > 0.5 { markhor_theme::Rgba(0.0, 0.0, 0.0, 1.0) }
                        else { markhor_theme::Rgba(1.0, 1.0, 1.0, 1.0) }
                    } else { t.colors.c(&t.colors.text) };
                    if live && st.pressed { bg = tint(bg, shade, m.pressed_tint_alpha); }
                    else if live && st.hovered { bg = tint(bg, shade, m.hover_tint_alpha); }
                    if !live { bg = bg.with_alpha(m.disabled_alpha); }
                    markhor_render::fill_rounded(&ctx, x as f64, y as f64, cellw as f64, bh as f64, m.radius_xl, bg);
                    if live && st.focused { let (rx, ry, rw, rh, rr) = markhor_appkit::focus_ring_geom_r(x as f64, y as f64, cellw as f64, bh as f64, m.radius_xl, &m); markhor_appkit::stroke_focus_ring(&ctx, rx, ry, rw, rh, rr, &m, &t); }
                    let fg = if live { fg } else { fg.with_alpha(m.disabled_alpha) };
                    let kf = key_font_fit(&ctx, &m, label, key_font(m.font_size + 4.0, bh), cellw);
                    markhor_render::draw_text_box(&ctx, x as f64, y as f64 + (bh as f64 - kf * 1.35) / 2.0, cellw as f64, &m.font_family, kf, markhor_render::Weight::Semibold, fg, label, true);
                    if live {
                        self.hits.push(x, y, cellw, bh, &format!("key:{}", action));
                    }
                    c += span;
                }
            }
            // Scientific pad (toggle): trig/log/powers/roots.
            // Programmer mode swaps in hex/bitwise keys.
            if self.scientific {
                let sx = g.sx;
                markhor_render::draw_text(&ctx, sx as f64, 20.0, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), if self.programmer { "Programmer" } else { "Scientific" });
                let keys: [(&str,&str); 18] = if self.programmer {
                    [("A","A"),("B","B"),("C","C"),("D","D"),("E","E"),("F","F"),("AND","AND"),("OR","OR"),("XOR","XOR"),("NOT","NOT"),("<<","<<"),(">>",">>"),("HEX","prog:base:16"),("DEC","prog:base:10"),("OCT","prog:base:8"),("BIN","prog:base:2"),("(","("),(")",")")]
                } else {
                    [("sin","sin("),("cos","cos("),("tan","tan("),("sin⁻¹","asin("),("cos⁻¹","acos("),("tan⁻¹","atan("),("log","log("),("ln","ln("),("√","√"),("x²","x²"),("x^y","^"),("10^x","10^x"),("e^x","exp("),("1/x","1/x"),("x!","x!"),("π","π"),("Ans","ans"),(if self.deg {"Deg"} else {"Rad"},"deg:toggle")]
                };
                for (i,(label,action)) in keys.iter().enumerate() {
                    let x = sx + (i % 3) as i32 * (g.sci_key_w + 6);
                    let y = SCI_TOP + (i / 3) as i32 * g.sci_pitch;
                    let full = if *action == "deg:toggle" || action.starts_with("prog:") { action.to_string() } else { format!("key:{}", action) };
                    let live = !self.convert_mode;
                    let st = self.tracker.state(&self.prev_hits, &full);
                    let mut bg = t.colors.c(&t.colors.border).with_alpha(if live { 0.55 } else { 0.2 });
                    if live && st.pressed { bg = tint(bg, t.colors.c(&t.colors.text), m.pressed_tint_alpha); }
                    else if live && st.hovered { bg = tint(bg, t.colors.c(&t.colors.text), m.hover_tint_alpha); }
                    markhor_render::fill_rounded(&ctx, x as f64, y as f64, g.sci_key_w as f64, g.sci_key_h as f64, m.radius_xl, bg);
                    if live && st.focused { let (rx, ry, rw, rh, rr) = markhor_appkit::focus_ring_geom_r(x as f64, y as f64, g.sci_key_w as f64, g.sci_key_h as f64, m.radius_xl, &m); markhor_appkit::stroke_focus_ring(&ctx, rx, ry, rw, rh, rr, &m, &t); }
                    let fg = t.colors.c(&t.colors.text).with_alpha(if live { 1.0 } else { m.disabled_alpha });
                    let kf = key_font_fit(&ctx, &m, label, key_font(m.font_size + 1.0, g.sci_key_h), g.sci_key_w);
                    markhor_render::draw_text_box(&ctx, x as f64, y as f64 + (g.sci_key_h as f64 - kf * 1.35) / 2.0, g.sci_key_w as f64, &m.font_family, kf, markhor_render::Weight::Semibold, fg, label, true);
                    if live {
                        self.hits.push(x, y, g.sci_key_w, g.sci_key_h, &full);
                    }
                }
            }
            // History column.
            let hx = g.hx;
            if w > hx + 140 {
                markhor_render::draw_text(&ctx, hx as f64, 20.0, &m.font_family, m.small_font_size, markhor_render::Weight::Semibold, t.colors.c(&t.colors.text_secondary), "History");
                // v0.0.84: clamp here too so a clear or
                // resize cannot strand the offset past the
                // end; rows keep absolute history indices so
                // click-to-recall / context menu stay exact.
                let hist_max = (self.history.len() as i32 - hist_visible_rows(h, &self.theme.metrics)).max(0);
                self.hist_scroll = self.hist_scroll.clamp(0, hist_max);
                let mut y = HIST_TOP;
                let n = self.history.len();
                for (k, line) in self.history.iter().rev()
                    .skip(self.hist_scroll as usize)
                    .take(hist_visible_rows(h, &m) as usize).enumerate() {
                    let row_action = format!("hist:{}", n - 1 - self.hist_scroll as usize - k);
                    if self.tracker.state(&self.prev_hits, &row_action).hovered {
                        markhor_render::fill_rounded(&ctx, (hx - 6) as f64, y as f64, (w - hx - 4) as f64, 24.0, m.selection_radius, t.colors.c(&t.colors.selection).with_alpha(markhor_appkit::HOVER_WASH_ALPHA));
                    }
                    markhor_render::draw_text_box(&ctx, hx as f64, y as f64, (w - hx - 16) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text), line, false);
                    self.hits.push_kind(hx, y, w - hx - 16, 24, &row_action, HitKind::Plain);
                    y += hist_pitch(&m);
                    if y > h - 72 {
                        break;
                    }
                }
                self.paint_hist_scrollbar(&ctx, &m, &t);
                btn_dis(&self.tracker, &self.prev_hits, &mut self.hits, &ctx, hx, h - 64, markhor_appkit::button_width(&ctx, "Clear History", &m), "Clear History", false, "hist:clear", self.history.is_empty(), &m, &t);
                if self.history.is_empty() {
                    // Width-limited like the history rows: draw_text
                    // painted past the window edge and clipped
                    // mid-word (seen in the v0.0.14 P8 shot).
                    markhor_render::draw_text_box(&ctx, hx as f64, 48.0, (w - hx - 16) as f64, &m.font_family, m.font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), "Nothing yet — results land here.", false);
                }
            }
            if self.convert_mode {
                let note = if self.status.is_empty() { self.conv_note() } else { self.status.clone() };
                markhor_render::draw_text_box(&ctx, m.spacing_lg as f64, (h - 24) as f64, status_max_w(w, m.spacing_lg), &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &note, false);
            } else if !self.status.is_empty() {
                let (line_w, _) = markhor_render::text_size(&ctx, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, &self.status);
                let status_max = status_max_w(w, m.spacing_lg);
                let status_log = format!("line_w={} max_w={} x={} w={} chars={}",
                    line_w.round() as i32, status_max.round() as i32,
                    m.spacing_lg, w, self.status.chars().count());
                if !self.status_log.contains(&status_log) {
                    println!("CALC_STATUS {}", status_log);
                    self.status_log.push(status_log);
                }
                markhor_render::draw_text_box(&ctx, m.spacing_lg as f64, (h - 24) as f64, status_max, &m.font_family, m.small_font_size, markhor_render::Weight::Normal, t.colors.c(&t.colors.text_secondary), &self.status, false);
            }
        }
    }

    // ---- Item I1: display / history context menus ----

    fn open_display_menu(&mut self, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        let has_result = if self.convert_mode { self.conv_result().is_some() } else { self.result().is_some() };
        let has_expr = !self.convert_mode && !self.expr.is_empty();
        self.menu_hist = None;
        self.menu.open(
            &self.conn,
            x,
            y,
            vec![
                if has_result { MenuItem::new("Copy Result", "ctx:copy-result") } else { MenuItem::disabled("Copy Result", "ctx:copy-result") },
                if has_expr { MenuItem::new("Copy Expression", "ctx:copy-expr") } else { MenuItem::disabled("Copy Expression", "ctx:copy-expr") },
                MenuItem::separator(),
                MenuItem::new("Clear", "ctx:clear"),
            ],
        );
        println!("CALCULATOR_MENU kind=display");
    }

    fn open_hist_menu(&mut self, idx: usize, x: i32, y: i32) {
        use markhor_appkit::MenuItem;
        self.menu_hist = Some(idx);
        self.menu.open(&self.conn, x, y, vec![MenuItem::new("Copy", "ctx:copy-hist")]);
        println!("CALCULATOR_MENU kind=history idx={}", idx);
    }

    fn calc_menu_action(&mut self, action: &str) {
        if let Some(id) = action.strip_prefix("conv:cat:") {
            let id = id.to_string();
            self.set_conv_category(&id);
            self.draw();
            return;
        }
        if let Some(id) = action.strip_prefix("conv:from:") {
            let (_, to) = self.conv_pair();
            self.conv_set_pair(id.to_string(), to);
            self.draw();
            return;
        }
        if let Some(id) = action.strip_prefix("conv:to:") {
            let (from, _) = self.conv_pair();
            self.conv_set_pair(from, id.to_string());
            self.draw();
            return;
        }
        match action {
            "ctx:copy-result" => {
                if self.convert_mode {
                    if let Some(r) = self.conv_result() {
                        self.clip.set_text(&self.conn, &self.conv_fmt(r));
                        println!("CALCULATOR_COPY kind=convert-result value={}", self.conv_fmt(r));
                        self.status = "Result copied".into();
                    }
                } else if let Some(v) = self.result() {
                    self.clip.set_text(&self.conn, &fmt(v));
                    println!("CALCULATOR_COPY kind=result value={}", fmt(v));
                    self.status = "Result copied".into();
                }
            }
            "ctx:copy-expr" => {
                let e = self.expr.clone();
                if !e.is_empty() {
                    self.clip.set_text(&self.conn, &e);
                    println!("CALCULATOR_COPY kind=expression value={}", e);
                    self.status = "Expression copied".into();
                }
            }
            "ctx:copy-hist" => {
                if let Some(i) = self.menu_hist {
                    if let Some(line) = self.history.get(i).cloned() {
                        self.clip.set_text(&self.conn, &line);
                        println!("CALCULATOR_COPY kind=history value={}", line);
                        self.status = "History line copied".into();
                    }
                }
            }
            "ctx:clear" => self.press("AC"),
            _ => {}
        }
        self.draw();
    }

    fn key(&mut self, detail: u8, state: u16) {
        // Cmd = Super (64) or Ctrl (4), macOS shortcut mapping.
        if state & (64 | 4) != 0 {
            match markhor_appkit::decode_key(detail, 0) {
                Some(markhor_appkit::Key::Char('c')) => self.act("copy-result"),
                Some(markhor_appkit::Key::Char('v')) if !self.convert_mode => self.act("paste"),
                Some(markhor_appkit::Key::Char('k')) => self.act("key:AC"),
                Some(markhor_appkit::Key::Char('u')) => self.act("conv:toggle"),
                _ => {}
            }
            return;
        }
        if detail == 23 {
            // Tab / Shift+Tab over the pad + buttons (hit order).
            self.tracker.tab(&self.hits, state & 1 != 0);
            self.draw();
            return;
        }
        let Some(key) = markhor_appkit::decode_key(detail, state) else { return };
        if matches!(key, markhor_appkit::Key::Enter | markhor_appkit::Key::Char(' ')) {
            if let Some(action) = self.tracker.focused.clone() {
                self.act(&action);
                return;
            }
        }
        if self.convert_mode {
            // Entry keys only; '-' toggles the sign. Operators
            // and letters are inert here, not expression input.
            match key {
                markhor_appkit::Key::Char(c) if c.is_ascii_digit() || c == '.' => self.press(&c.to_string()),
                markhor_appkit::Key::Char('-') => self.press("±"),
                markhor_appkit::Key::Char('=') | markhor_appkit::Key::Enter => self.press("="),
                markhor_appkit::Key::Backspace => self.press("⌫"),
                markhor_appkit::Key::Escape => self.press("AC"),
                _ => {}
            }
            return;
        }
        match key {
            markhor_appkit::Key::Char(c) if c.is_ascii_digit() || c == '.' => self.press(&c.to_string()),
            markhor_appkit::Key::Char('+') => self.press("+"),
            markhor_appkit::Key::Char('-') => self.press("-"),
            markhor_appkit::Key::Char('*') => self.press("*"),
            markhor_appkit::Key::Char('/') => self.press("/"),
            markhor_appkit::Key::Char('%') => self.press("%"),
            markhor_appkit::Key::Char('(') => self.press("("),
            markhor_appkit::Key::Char(')') => self.press(")"),
            markhor_appkit::Key::Char('=') => self.press("="),
            markhor_appkit::Key::Enter => self.press("="),
            markhor_appkit::Key::Backspace => self.press("⌫"),
            markhor_appkit::Key::Escape => self.press("AC"),
            markhor_appkit::Key::Char('!') => self.press("x!"),
            markhor_appkit::Key::Char('^') => self.press("^"),
            markhor_appkit::Key::Char(c) if c.is_ascii_alphabetic() => self.press(&c.to_string()),
            _ => {}
        }
    }
}

fn main() {
    let saved = markhor_core::read_toml_json(&state_path());
    let programmer = saved.get("programmer").and_then(|v| v.as_bool()).unwrap_or(false);
    let scientific = saved.get("scientific").and_then(|v| v.as_bool()).unwrap_or(false) || programmer;
    // Compact like macOS Calculator (was 700/920 wide
    // with a fixed 320 px keypad — owner QEMU test).
    // Widening past 640 (860 scientific) brings the
    // history column in; the cap stops a drag turning it
    // back into an empty slab, and the layout fills
    // whatever a maximised window gives it.
    // Default size honours the large-text minimum
    // (round-6: at font_size 20 the fixed 368x512
    // default sat below calc_min's 400x540 and the
    // memory row crammed to "MCMRM+M-Conv...").
    let (min_w, min_h) = calc_min(scientific);
    let (conn, win, w, h) = markhor_appkit::open_window_sized("markhor-calculator", "Calculator", "MARKHOR_CALCULATOR_GEOMETRY", (240, 110, (if scientific { 608 } else { 368 }).max(min_w), 512.max(min_h)), markhor_appkit::WindowSize::capped(min_w, min_h, 1152, 880));
    let _ = conn.change_window_attributes(win, &ChangeWindowAttributesAux::new().event_mask(
        EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION
            | EventMask::KEY_PRESS | EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY
            | EventMask::ENTER_WINDOW | EventMask::LEAVE_WINDOW));
    let theme = LiveTheme::new();
    let (menu, clip) = markhor_appkit::menu_and_clipboard(&conn);
    let mut app = Calc {
        icons: markhor_render::IconCache::new(&theme.theme.icon_theme.clone()),
        conn,
        win,
        w,
        h,
        theme,
        hits: Hits::default(),
        prev_hits: Hits::default(),
        tracker: HoverTracker::new(),
        expr: String::new(),
        just_evaluated: false,
        hist_scroll: 0,
        last_mem_row: String::new(),
        last_geom: String::new(),
        status_log: Vec::new(),
        mem_label_log: Vec::new(),
        hist_sb_drag: None,
        last_hist_scroll: std::time::Instant::now(),
        history: saved.get("history").and_then(|v| v.as_array()).map(|a| {
            // R21: corrupt state could carry 100k history
            // rows (paint/scroll cost, re-saved forever);
            // keep the newest 50, each capped.
            let mut h: Vec<String> = a.iter().filter_map(|x| x.as_str())
                .map(|s| s.chars().take(200).collect()).collect();
            if h.len() > 50 { h.drain(..h.len() - 50); }
            h
        }).unwrap_or_default(),
        scientific,
        programmer,
        prog_base: saved.get("prog_base").and_then(|v| v.as_u64()).map(|b| b as u32).filter(|b| [2, 8, 10, 16].contains(b)).unwrap_or(16),
        deg: saved.get("deg").and_then(|v| v.as_bool()).unwrap_or(true),
        memory: saved.get("memory").and_then(|v| v.as_f64()).filter(|v| v.is_finite()).unwrap_or(0.0),
        ans: saved.get("ans").and_then(|v| v.as_f64()).filter(|v| v.is_finite()),
        status: String::new(),
        menu,
        clip,
        menu_hist: None,
        convert_mode: saved.get("convert_mode").and_then(|v| v.as_bool()).unwrap_or(false),
        conv_cat: saved.get("conv_category").and_then(|v| v.as_str())
            .map(|id| convert::category_index(id).unwrap_or(convert::CATEGORIES.len()))
            .unwrap_or(0),
        conv_units: saved.get("conv_units").and_then(|v| v.as_object())
            .map(|o| o.iter().filter_map(|(k, v)| {
                let a = v.as_array()?;
                Some((k.clone(), (a.first()?.as_str()?.to_string(), a.get(1)?.as_str()?.to_string())))
            }).collect())
            .unwrap_or_default(),
        conv_input: "1".into(),
        conv_fresh: true,
        fx: saved.get("fx").and_then(|fx| {
            let rates: std::collections::BTreeMap<String, f64> = fx.get("rates")?.as_object()?
                .iter().filter_map(|(k, v)| { let r = v.as_f64()?; (r.is_finite() && r > 0.0).then(|| (k.clone(), r)) }).collect();
            (rates.len() >= 10).then(|| convert::FxRates {
                date: fx.get("date").and_then(|d| d.as_str()).unwrap_or("").to_string(),
                // Absent in pre-merge caches: ECB-only table.
                extra_date: fx.get("extra_date").and_then(|d| d.as_str()).unwrap_or("").to_string(),
                rates,
            })
        }),
        fx_fetched_at: saved.get("fx").and_then(|fx| fx.get("fetched_at")).and_then(|v| v.as_i64()).unwrap_or(0),
        fx_fetching: false,
        fx_rx: None,
        last_root: (0, 0),
        scene: markhor_render::scene::Scene::new(),
        hits_painted: false,
    };
    if app.convert_mode && app.conv_is_currency() {
        app.maybe_fetch_fx(false);
    }
    app.draw();
    // Item N5: publish the global-menu tree to the panel.
    // App/Window menus are panel-owned; publish File/Edit/View/Help.
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("File".into(), vec![("Clear History".into(), "hist:clear".into())]),
        ("Edit".into(), vec![("Copy Result".into(), "copy-result".into()), ("Paste".into(), "paste".into()), ("Clear".into(), "key:AC".into())]),
        ("View".into(), vec![("Scientific".into(), "sci:toggle".into()), ("Programmer".into(), "prog:toggle".into()), ("Degrees/Radians".into(), "deg:toggle".into())]),
        ("Convert".into(), vec![
            ("Length".into(), "conv:menu:length".into()),
            ("Weight".into(), "conv:menu:weight".into()),
            ("Volume".into(), "conv:menu:volume".into()),
            ("Temperature".into(), "conv:menu:temperature".into()),
            ("Data".into(), "conv:menu:data".into()),
            ("Time".into(), "conv:menu:time".into()),
            ("Currency".into(), "conv:menu:currency".into()),
            ("Turn Off Conversion".into(), "conv:menu:off".into()),
        ]),
        ("Help".into(), vec![("About Calculator".into(), "about".into())]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("CALCULATOR_READY");
    markhor_core::log("markhor-calculator", "CALCULATOR_READY");
    loop {
        app.poll_fx();
        if app.theme.poll() {
            app.icons.set_theme(&app.theme.theme.icon_theme.clone());
            app.draw();
        }
        let Some(event) = markhor_appkit::poll_event(&app.conn) else { continue };
        app.clip.handle_event(&app.conn, &event);
        if app.menu.is_open() {
            match app.menu.handle_event(&app.conn, &event) {
                markhor_appkit::menu::Outcome::Action(a) => {
                    app.calc_menu_action(&a);
                    let _ = app.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Closed | markhor_appkit::menu::Outcome::Consumed => {
                    app.draw();
                    let _ = app.conn.flush();
                    continue;
                }
                markhor_appkit::menu::Outcome::Ignored => {}
            }
        }
        // Item N5: panel global-menu activation.
        if let Some(action) = markhor_appkit::appmenu::action_for(&app.conn, &menubar, &event) {
            app.act(&action);
            let _ = app.conn.flush();
            continue;
        }
        match event {
            Event::Expose(e) => {
                if e.window == app.win {
                    app.scene.note_expose(e.x as i32, e.y as i32, e.width as i32, e.height as i32);
                    if e.count == 0 {
                        app.draw();
                    }
                }
            }
            Event::ConfigureNotify(e) => {
                if e.window == app.win {
                    // v0.0.59: NW bit-gravity means a shrink sends no
                    // expose; redraw on the size change itself (the
                    // block diff presents only what moved).
                    let resized = app.w != e.width as i32 || app.h != e.height as i32;
                    app.w = e.width as i32;
                    app.h = e.height as i32;
                    if resized {
                        app.draw();
                    }
                }
            }
            Event::ButtonPress(e) => {
                app.last_root = (e.root_x as i32, e.root_y as i32);
                if e.detail == 4 || e.detail == 5 {
                    // v0.0.84: wheel over the history column
                    // only (pad/display scroll nothing),
                    // 3 rows/notch, clamped at both ends.
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    let hx = hist_hx(app.w, app.scientific, &app.theme.metrics);
                    let track_h = (hist_visible_rows(app.h, &app.theme.metrics) - 1) * hist_pitch(&app.theme.metrics) + hist_row_h(&app.theme.metrics);
                    if app.w > hx + 140 && x >= hx - 8 && y >= HIST_TOP && y < HIST_TOP + track_h {
                        let max_off = (app.history.len() as i32 - hist_visible_rows(app.h, &app.theme.metrics)).max(0);
                        let raw: f64 = if e.detail == 5 { 3.0 } else { -3.0 };
                        let delta = (raw * app.theme.metrics.scroll_factor()) as i32;
                        app.hist_scroll = (app.hist_scroll + delta).clamp(0, max_off);
                        app.last_hist_scroll = std::time::Instant::now();
                        println!("CALC_HIST_SB_SCROLL offset={} max={}", app.hist_scroll, max_off);
                        app.draw();
                    }
                } else if e.detail == 1
                    && app.hist_scrollbar_press(e.event_x as i32, e.event_y as i32) {
                    // v0.0.84: scrollbar gutter before row hits.
                } else if e.detail == 3 {
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    if let Some(action) = app.hits.at(x, y) {
                        if let Some(i) = action.strip_prefix("hist:") {
                            if let Ok(i) = i.parse::<usize>() {
                                app.open_hist_menu(i, e.root_x as i32, e.root_y as i32);
                            }
                        }
                    } else if y >= 16 && y < if app.convert_mode { 144 } else { 108 } && x >= 16 && x < 336 {
                        app.open_display_menu(e.root_x as i32, e.root_y as i32);
                    }
                } else if e.detail == 1 {
                    let (x, y) = (e.event_x as i32, e.event_y as i32);
                    app.tracker.pointer = Some((x, y));
                    match app.hits.at(x, y) {
                        // Row recall only: "hist:clear" is the
                        // Clear History button and must fall
                        // through to the press/release path
                        // (it matched this prefix and the
                        // button never fired — v0.0.84 proof).
                        Some(action) if action.starts_with("hist:") && action != "hist:clear" => {
                            // List-row selection stays on press.
                            app.status.clear();
                            if let Some(i) = action.strip_prefix("hist:").and_then(|s| s.parse::<usize>().ok()) {
                                if let Some(line) = app.history.get(i).cloned() {
                                    println!("CALCULATOR_HIST_RECALL idx={} value={}", i, line);
                                    if let Some((_, r)) = line.rsplit_once(" = ") {
                                        if app.convert_mode {
                                            // "1.61 km" -> input 1.61
                                            if let Some(num) = r.split_whitespace().next() {
                                                app.conv_input = num.to_string();
                                                app.conv_fresh = true;
                                            }
                                        } else {
                                            app.expr = r.to_string();
                                            app.just_evaluated = true;
                                        }
                                    }
                                }
                            }
                            app.draw();
                        }
                        Some(_) => {
                            // Button: record the press only; a mouse
                            // click does not take keyboard focus.
                            app.tracker.focused = None;
                            if app.tracker.on_press(&app.hits, x, y) { app.draw(); }
                        }
                        None => {}
                    }
                }
            }
            Event::ButtonRelease(e) => {
                app.last_root = (e.root_x as i32, e.root_y as i32);
                if e.detail == 1 && app.hist_sb_drag.is_some() {
                    // v0.0.84: release ends the drag wherever
                    // the pointer is.
                    let (_, _, _, _, max_off) = app.hist_sb_drag.take().unwrap();
                    app.last_hist_scroll = std::time::Instant::now();
                    println!("CALC_HIST_SB_DRAG_END offset={} max={}", app.hist_scroll, max_off);
                    app.draw();
                } else if e.detail == 1 {
                    if let Some(action) = app.tracker.on_release(&app.hits, e.event_x as i32, e.event_y as i32) {
                        println!("CONTROL_ACTIVATE app=calculator action={}", action);
                        app.status.clear();
                        app.act(&action);
                    } else {
                        app.draw();
                    }
                }
            }
            Event::MotionNotify(e) => {
                // v0.0.84: history thumb drag, live 1:1.
                if let Some((grab, track_y, track_h, thumb_h, max_off)) = app.hist_sb_drag {
                    let next = markhor_appkit::scrollbar_drag_scroll(
                        e.event_y as i32, grab, track_y, track_h, thumb_h, max_off);
                    app.last_hist_scroll = std::time::Instant::now();
                    if next != app.hist_scroll {
                        app.hist_scroll = next;
                        println!("CALC_HIST_SB_DRAG offset={} max={}", next, max_off);
                        app.draw();
                    }
                }
                let changed = app.tracker.on_motion(&app.hits, e.event_x as i32, e.event_y as i32);
                app.tracker.apply_cursor(&app.conn, app.win, &app.hits, &app.theme.theme);
                if changed { app.draw(); }
            }
            Event::LeaveNotify(e) => {
                if e.event == app.win && app.tracker.on_leave() { app.draw(); }
            }
            Event::KeyPress(e) => {
                app.status.clear();
                app.key(e.detail, u16::from(e.state));
            }
            _ => {}
        }
        let _ = app.conn.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn r138_implicit_multiplication_and_exponent() {
        assert!((eval("2pi", true).unwrap() - 2.0 * std::f64::consts::PI).abs() < 1e-12);
        assert_eq!(eval("2(3+1)", true), Some(8.0));
        assert_eq!(eval("(1+1)(2+2)", true), Some(8.0));
        assert!((eval("3sin(30)", true).unwrap() - 1.5).abs() < 1e-12);
        assert_eq!(eval("1.5e3", true), Some(1500.0));
        assert_eq!(eval("1.5e-3", true), Some(0.0015));
        assert!((eval("2e", true).unwrap() - 2.0 * std::f64::consts::E).abs() < 1e-12);
        assert_eq!(eval("2+", true), None);
    }

    #[test]
    fn hist_scrollbar_geometry_and_drag_math() {
        // 700x560 window (history shown): 18 whole rows
        // above Clear History, track
        // x=686 y=48 h=428 (dense pitch 24, row 20), page = 18
        // rows. 50 entries (the history cap) -> max offset
        // 32, thumb 428*18/50 = 154 px.
        assert_eq!(hist_visible_rows(560, &markhor_theme::Metrics::default()), 18);
        assert!(hist_scrollbar(700, 560, false, 18, 0, &markhor_theme::Metrics::default()).is_none());
        assert!(hist_scrollbar(700, 560, false, 0, 0, &markhor_theme::Metrics::default()).is_none());
        let sb = hist_scrollbar(700, 560, false, 50, 0, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!((sb.track_x, sb.track_y, sb.track_h), (686, 48, 428));
        assert_eq!((sb.thumb_y, sb.thumb_h, sb.max_off, sb.page), (48, 154, 32, 18));
        // Grab at thumb centre (grab=77): no jump, ~half
        // travel (+138) lands at offset 16, ends clamp.
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(125, 77, 48, 428, 154, 32), 0);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(262, 77, 48, 428, 154, 32), 16);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(399, 77, 48, 428, 154, 32), 32);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(9999, 77, 48, 428, 154, 32), 32);
        assert_eq!(markhor_appkit::scrollbar_drag_scroll(-9999, 77, 48, 428, 154, 32), 0);
        let end = hist_scrollbar(700, 560, false, 50, 32, &markhor_theme::Metrics::default()).unwrap();
        assert_eq!(end.thumb_y + end.thumb_h, 48 + 428);
        // Track click pages one screen, or jumps.
        assert_eq!(markhor_appkit::scrollbar_click_scroll(466, 48, 428, 16, 32, 18, false), 32);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(56, 48, 428, 32, 32, 18, false), 14);
        assert_eq!(markhor_appkit::scrollbar_click_scroll(262, 48, 428, 0, 32, 18, true), 16);
    }

    #[test]
    fn mem_row_layout_measured_widths_no_overlap() {
        // v0.0.85: measured label widths (text + 2x
        // selection_padding_x) at the default
        // font, roughly MC/MR/M+/M- ~37, Convert ~69,
        // Scientific ~77. The old guessed 38/64 px widths
        // ellipsised every memory label to "..." and Convert
        // to "Con..."; measured widths must survive layout
        // untouched, memory cluster flush left, Convert +
        // Scientific flush right at 16+320, no overlaps.
        let widths = [37, 37, 36, 40, 69, 77];
        let l = mem_row_layout(widths, 4, 16, 336);
        for i in 0..6 {
            assert_eq!(l[i].1, widths[i], "width {i} shrunk");
            if i > 0 {
                assert!(l[i].0 >= l[i - 1].0 + l[i - 1].1 + 4, "overlap at {i}");
            }
        }
        assert_eq!(l[0].0, 16);
        assert_eq!(l[5].0 + l[5].1, 336);
        // Leftover space lands in the middle gap only.
        assert_eq!(l[1].0 - (l[0].0 + l[0].1), 4);
        assert!(l[4].0 - (l[3].0 + l[3].1) > 4);
        assert_eq!(l[5].0 - (l[4].0 + l[4].1), 4);
        // Basic is narrower than Scientific: still flush.
        let l = mem_row_layout([37, 37, 36, 40, 69, 53], 4, 16, 336);
        assert_eq!(l[5].0 + l[5].1, 336);
        assert_eq!(l[5].1, 53);
        // Oversized measured widths (large text scale): gaps
        // shrink first, then widths scale — never overlap,
        // never leave [16, 336], order preserved.
        let l = mem_row_layout([60, 60, 60, 60, 100, 120], 4, 16, 336);
        assert_eq!(l[0].0, 16);
        assert_eq!(l[5].0 + l[5].1, 336);
        for i in 1..6 {
            assert!(l[i].0 >= l[i - 1].0 + l[i - 1].1, "overlap at {i}");
            assert!(l[i].1 >= 1);
        }
        // Wider buttons stay wider after scaling.
        assert!(l[5].1 > l[4].1 && l[4].1 > l[0].1);
        // Exact fit: no shrink, no extra gap.
        let l = mem_row_layout([40, 40, 40, 40, 70, 70], 4, 16, 336);
        assert_eq!(l[5].0 + l[5].1, 336);
        assert_eq!(l[4].0 - (l[3].0 + l[3].1), 4);
    }

    #[test]
    fn calc_geom_fills_the_window_at_every_size() {
        // 2026-12-19 (owner QEMU test): fixed 320 px pad in
        // a 700/920 default left most of the window empty.
        // Now the pads fill the width and the six rows fill
        // the height; history joins only with real room.
        let m = markhor_theme::Metrics::default();
        // Compact basic default 368x512: pad flush to both
        // margins, no history column, keys 63x49.
        let g = calc_geom(368, 512, false, &m);
        assert_eq!((g.pad_w, g.key_w, g.key_h, g.hist_w, g.hx), (335, 63, 49, 0, 368));
        assert!(16 + g.pad_w >= 368 - 20, "pad must reach the right margin");
        assert_eq!(PAD_TOP + 5 * g.key_pitch + g.key_h, 469);
        // Scientific default 608: both pads, still no
        // history, scientific pad flush right.
        let g = calc_geom(608, 512, true, &m);
        assert_eq!((g.pad_w, g.key_w, g.sx, g.sci_w, g.sci_key_w, g.hist_w),
                   (350, 66, 386, 204, 64, 0));
        assert!(g.sx + g.sci_w >= 608 - 20 && g.sx + g.sci_w <= 608 - 16);
        // Narrow 480 scientific (the v0.0.205 defect): every
        // key still visible, third column inside.
        let g = calc_geom(480, 512, true, &m);
        assert_eq!((g.pad_w, g.key_w, g.sx, g.sci_w, g.sci_key_w), (270, 50, 306, 156, 48));
        assert_eq!(g.sx + g.sci_w, 462);
        // Wide basic: history column bounded at 200..300,
        // pad takes the rest instead of sitting at 320.
        let g = calc_geom(700, 560, false, &m);
        assert_eq!((g.pad_w, g.hist_w, g.hx), (450, 200, 484));
        // Maximised 1280x760: no vast empty space in either
        // mode — content reaches both margins and the
        // status band.
        for sci in [false, true] {
            let g = calc_geom(1280, 760, sci, &m);
            assert_eq!(g.hist_w, 300);
            assert_eq!(g.hx + g.hist_w, 1280 - 16);
            let pads_end = if sci { g.sx + g.sci_w } else { 16 + g.pad_w };
            assert!(g.hx - pads_end <= 24, "empty band sci={sci}: {}..{}", pads_end, g.hx);
            assert!(760 - (PAD_TOP + 5 * g.key_pitch + g.key_h) <= 48);
            assert!(g.key_h >= 80, "keys grow with the window");
        }
        // Sweep: no overlap, nothing past the right margin,
        // keys keep a real hit size, history never overlaps.
        for w in 320..=1280 {
            for sci in [false, true] {
                let g = calc_geom(w, 512, sci, &m);
                assert_eq!(g.pad_w, 5 * g.key_w + 20);
                assert_eq!(g.sci_w, 3 * g.sci_key_w + 12);
                assert!(g.key_w >= 20 && g.sci_key_w >= 20, "tiny keys w={w}");
                let pads_end = if sci { g.sx + g.sci_w } else { 16 + g.pad_w };
                assert!(pads_end <= w - 16 + 4, "past edge w={w} sci={sci}");
                if g.hist_w > 0 {
                    assert!(pads_end <= g.hx, "history overlap w={w} sci={sci}");
                    assert!((200..=300).contains(&g.hist_w));
                } else {
                    assert_eq!(g.hx, w);
                    assert!(w - 16 - pads_end <= 8, "empty right band w={w} sci={sci}");
                }
                if sci {
                    assert!(g.sx >= 16 + g.pad_w, "pad overlap w={w}");
                }
            }
        }
        // Token widths are proportions: a wider scientific
        // token claims more of the same window.
        let mut m2 = markhor_theme::Metrics::default();
        m2.calculator_scientific_width = 300;
        assert!(calc_geom(608, 512, true, &m2).sci_w
                > calc_geom(608, 512, true, &m).sci_w);
        // pad_scale stays inside the pad it scales into.
        let g = calc_geom(368, 512, false, &m);
        assert!(pad_scale(328, &g) <= 16 + g.pad_w + 8);
        // Key labels grow with keys, bounded.
        assert_eq!(key_font(15.0, 48), 15.0);
        assert!(key_font(15.0, 96) > 20.0 && key_font(15.0, 400) <= 15.0 * 1.7);
        assert!(key_font(15.0, 10) >= 15.0 * 0.8);
    }

    #[test]
    fn status_and_mem_label_bound_geometry() {
        // Status line between spacing_lg=16 margins:
        // ellipsises inside the window, ending 16
        // before the right edge at any width.
        assert_eq!(status_max_w(360, 16), 328.0);
        assert_eq!(16.0 + status_max_w(360, 16), 344.0);
        assert_eq!(status_max_w(700, 16), 668.0);
        assert_eq!(16.0 + status_max_w(700, 16), 684.0);
        // Degenerate widths clamp at zero.
        assert_eq!(status_max_w(32, 16), 0.0);
        assert_eq!(status_max_w(20, 16), 0.0);
        // Memory label at x=272 inside the display
        // surface ending at 336, spacing_md=12 inset:
        // ends at 324, aligned with the expression /
        // result boxes, never leaves the display.
        assert_eq!(mem_label_max_w(272, 336, 12), 52.0);
        assert_eq!(272.0 + mem_label_max_w(272, 336, 12), 324.0);
        assert_eq!(mem_label_max_w(272, 284, 12), 0.0);
        assert_eq!(mem_label_max_w(272, 200, 12), 0.0);
    }

    #[test]
    fn ans_variable() {
        assert_eq!(eval_ans("ans*2+1", true, Some(10.0)), Some(21.0));
        assert_eq!(eval_ans("ans^2", true, Some(3.0)), Some(9.0));
        assert_eq!(eval_ans("sqrt(ans)", true, Some(16.0)), Some(4.0));
        // No answer yet: invalid, not silently zero.
        assert_eq!(eval_ans("ans+1", true, None), None);
        assert_eq!(eval("ans+1", true), None);
        // R138: ans(2) is implicit multiplication ans*(2).
        assert_eq!(eval_ans("ans(2)", true, Some(3.0)), Some(6.0));
    }

    #[test]
    fn programmer_mode_bitwise_and_bases() {
        assert_eq!(eval_prog("FF AND 0F", 16), Some(15));
        assert_eq!(eval_prog("F0 OR 0F", 16), Some(255));
        assert_eq!(eval_prog("FF XOR FF", 16), Some(0));
        assert_eq!(eval_prog("1 << 8", 10), Some(256));
        assert_eq!(eval_prog("256 >> 4", 10), Some(16));
        assert_eq!(eval_prog("NOT (0)", 10), Some(-1));
        assert_eq!(eval_prog("1010 + 101", 2), Some(15));
        assert_eq!(eval_prog("(2 + 3) * 4", 10), Some(20));
        // Precedence: AND binds tighter than OR.
        assert_eq!(eval_prog("1 OR 2 AND 0", 10), Some(1));
        // Invalid digit for base / div by zero / trailing junk.
        assert_eq!(eval_prog("12", 2), None);
        assert_eq!(eval_prog("1/0", 10), None);
        assert_eq!(eval_prog("FF +", 16), None);
        assert_eq!(fmt_base(255, 16), "FF");
        assert_eq!(fmt_base(255, 2), "11111111");
        assert_eq!(fmt_base(-10, 16), "-A");
        assert_eq!(base_name(8), "OCT");
    }
}
