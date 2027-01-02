// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-grapher — Grapher for Markhor.
//!
//! Plot several equations y = f(x) at once: sin/cos/tan and
//! inverses, log/ln/log2, sqrt, abs, exp, floor/ceil/round,
//! powers, factorial, implicit multiplication (2x, 3sin(x)),
//! pi/e/tau. Pan by dragging, zoom with the wheel, numeric
//! derivative and definite integral (Simpson), roots, a
//! table of values, and PNG export to ~/Pictures.

use x11rb::connection::Connection as _;
use x11rb::protocol::Event;

use markhor_appkit::{Hits, Key};
use markhor_render::Weight;
use markhor_theme::{LiveTheme, Rgba};

#[derive(Clone, Debug, PartialEq)]
enum Expr {
    Num(f64),
    X,
    Neg(Box<Expr>),
    Add(Box<Expr>, Box<Expr>),
    Sub(Box<Expr>, Box<Expr>),
    Mul(Box<Expr>, Box<Expr>),
    Div(Box<Expr>, Box<Expr>),
    Pow(Box<Expr>, Box<Expr>),
    Fact(Box<Expr>),
    Func(&'static str, Box<Expr>),
}

const FUNCS: &[&str] = &[
    "sin", "cos", "tan", "asin", "acos", "atan", "sinh", "cosh", "tanh",
    "log", "ln", "log2", "sqrt", "abs", "exp", "floor", "ceil", "round",
];

struct Parser { c: Vec<char>, i: usize }

impl Parser {
    fn ws(&mut self) {
        while self.i < self.c.len() && self.c[self.i] == ' ' { self.i += 1; }
    }
    fn peek(&mut self) -> Option<char> { self.ws(); self.c.get(self.i).copied() }
    fn eat(&mut self, ch: char) -> bool {
        if self.peek() == Some(ch) { self.i += 1; true } else { false }
    }
    fn expr(&mut self) -> Result<Expr, String> {
        let mut v = self.term()?;
        loop {
            if self.eat('+') {
                v = Expr::Add(Box::new(v), Box::new(self.term()?));
            } else if self.eat('-') {
                v = Expr::Sub(Box::new(v), Box::new(self.term()?));
            } else {
                return Ok(v);
            }
        }
    }
    fn term(&mut self) -> Result<Expr, String> {
        let mut v = self.factor()?;
        loop {
            if self.eat('*') {
                v = Expr::Mul(Box::new(v), Box::new(self.factor()?));
            } else if self.eat('/') {
                v = Expr::Div(Box::new(v), Box::new(self.factor()?));
            } else if self.peek() == Some('(')
                || self.peek().map(|c| c.is_ascii_alphabetic()).unwrap_or(false)
            {
                v = Expr::Mul(Box::new(v), Box::new(self.factor()?));
            } else {
                return Ok(v);
            }
        }
    }
    fn factor(&mut self) -> Result<Expr, String> {
        // Unary minus binds looser than ^ : -x^2 = -(x^2).
        if self.eat('-') { return Ok(Expr::Neg(Box::new(self.factor()?))); }
        if self.eat('+') { return self.factor(); }
        let base = self.postfix()?;
        if self.eat('^') {
            let exp = self.factor()?;
            Ok(Expr::Pow(Box::new(base), Box::new(exp)))
        } else {
            Ok(base)
        }
    }
    fn postfix(&mut self) -> Result<Expr, String> {
        let mut v = self.atom()?;
        while self.eat('!') { v = Expr::Fact(Box::new(v)); }
        Ok(v)
    }
    fn atom(&mut self) -> Result<Expr, String> {
        self.ws();
        match self.c.get(self.i).copied() {
            None => Err("unexpected end of expression".into()),
            Some('(') => {
                self.i += 1;
                let v = self.expr()?;
                if !self.eat(')') { return Err("missing closing parenthesis".into()); }
                Ok(v)
            }
            Some(c) if c.is_ascii_digit() || c == '.' => {
                let start = self.i;
                let mut dot = false;
                while self.i < self.c.len()
                    && (self.c[self.i].is_ascii_digit() || self.c[self.i] == '.')
                {
                    if self.c[self.i] == '.' {
                        if dot { break; }
                        dot = true;
                    }
                    self.i += 1;
                }
                if self.i < self.c.len() && (self.c[self.i] == 'e' || self.c[self.i] == 'E') {
                    let mut j = self.i + 1;
                    if j < self.c.len() && (self.c[j] == '+' || self.c[j] == '-') { j += 1; }
                    if j < self.c.len() && self.c[j].is_ascii_digit() {
                        self.i = j;
                        while self.i < self.c.len() && self.c[self.i].is_ascii_digit() {
                            self.i += 1;
                        }
                    }
                }
                let text: String = self.c[start..self.i].iter().collect();
                text.parse::<f64>().map(Expr::Num)
                    .map_err(|_| format!("bad number {}", text))
            }
            Some(c) if c.is_ascii_alphabetic() => {
                let start = self.i;
                while self.i < self.c.len() && self.c[self.i].is_ascii_alphanumeric() {
                    self.i += 1;
                }
                let name: String = self.c[start..self.i].iter().collect::<String>().to_lowercase();
                match name.as_str() {
                    "x" => Ok(Expr::X),
                    "pi" => Ok(Expr::Num(std::f64::consts::PI)),
                    "tau" => Ok(Expr::Num(std::f64::consts::TAU)),
                    "e" => Ok(Expr::Num(std::f64::consts::E)),
                    _ => {
                        let Some(func) = FUNCS.iter().find(|f| **f == name) else {
                            return Err(format!("unknown name \u{201c}{}\u{201d}", name));
                        };
                        if !self.eat('(') {
                            return Err(format!("{} needs parentheses, like {}(x)", name, name));
                        }
                        let arg = self.expr()?;
                        if !self.eat(')') { return Err("missing closing parenthesis".into()); }
                        Ok(Expr::Func(func, Box::new(arg)))
                    }
                }
            }
            Some(c) => Err(format!("unexpected \u{201c}{}\u{201d}", c)),
        }
    }
}

fn parse(text: &str) -> Result<Expr, String> {
    let mut s = text.trim().to_string();
    if let Some(eq) = s.find('=') {
        let lhs = s[..eq].trim().to_lowercase();
        if lhs == "y" || lhs == "f(x)" || lhs == "f" {
            s = s[eq + 1..].trim().to_string();
        }
    }
    if s.is_empty() { return Err("empty equation".into()); }
    let s = s.replace('\u{d7}', "*").replace('\u{f7}', "/").replace('\u{2212}', "-")
        .replace('\u{3c0}', "pi").replace('\u{221a}', "sqrt");
    let mut p = Parser { c: s.chars().collect(), i: 0 };
    let v = p.expr()?;
    p.ws();
    if p.i < p.c.len() {
        return Err(format!("unexpected \u{201c}{}\u{201d} at position {}", p.c[p.i], p.i + 1));
    }
    Ok(v)
}

fn eval(e: &Expr, x: f64) -> f64 {
    match e {
        Expr::Num(n) => *n,
        Expr::X => x,
        Expr::Neg(a) => -eval(a, x),
        Expr::Add(a, b) => eval(a, x) + eval(b, x),
        Expr::Sub(a, b) => eval(a, x) - eval(b, x),
        Expr::Mul(a, b) => eval(a, x) * eval(b, x),
        Expr::Div(a, b) => eval(a, x) / eval(b, x),
        Expr::Pow(a, b) => eval(a, x).powf(eval(b, x)),
        Expr::Fact(a) => {
            let v = eval(a, x);
            if v < 0.0 || v.fract() != 0.0 || v > 170.0 {
                f64::NAN
            } else {
                (1..=(v as u64)).fold(1.0, |acc, n| acc * n as f64)
            }
        }
        Expr::Func(name, a) => {
            let v = eval(a, x);
            match *name {
                "sin" => v.sin(), "cos" => v.cos(), "tan" => v.tan(),
                "asin" => v.asin(), "acos" => v.acos(), "atan" => v.atan(),
                "sinh" => v.sinh(), "cosh" => v.cosh(), "tanh" => v.tanh(),
                "log" => v.log10(), "ln" => v.ln(), "log2" => v.log2(),
                "sqrt" => v.sqrt(), "abs" => v.abs(), "exp" => v.exp(),
                "floor" => v.floor(), "ceil" => v.ceil(), "round" => v.round(),
                _ => f64::NAN,
            }
        }
    }
}

fn derivative(e: &Expr, x: f64) -> f64 {
    let h = 1e-6 * (1.0 + x.abs());
    (eval(e, x + h) - eval(e, x - h)) / (2.0 * h)
}

fn integral(e: &Expr, a: f64, b: f64) -> f64 {
    if a == b { return 0.0; }
    let n = 2000usize;
    let h = (b - a) / n as f64;
    let mut sum = eval(e, a) + eval(e, b);
    for i in 1..n {
        let coeff = if i % 2 == 1 { 4.0 } else { 2.0 };
        sum += coeff * eval(e, a + i as f64 * h);
    }
    sum * h / 3.0
}

fn roots(e: &Expr, a: f64, b: f64) -> Vec<f64> {
    let mut out = Vec::new();
    let steps = 800;
    let mut prev_x = a;
    let mut prev_y = eval(e, a);
    for i in 1..=steps {
        let x = a + (b - a) * i as f64 / steps as f64;
        let y = eval(e, x);
        if y == 0.0 && x > a {
            out.push(x);
        } else if prev_y.is_finite() && y.is_finite() && prev_y * y < 0.0 {
            let (mut lo, mut hi) = (prev_x, x);
            for _ in 0..60 {
                let mid = (lo + hi) / 2.0;
                if eval(e, lo) * eval(e, mid) <= 0.0 { hi = mid; } else { lo = mid; }
            }
            out.push((lo + hi) / 2.0);
        }
        prev_x = x;
        prev_y = y;
    }
    out
}

fn nice_step(span: f64, target_lines: f64) -> f64 {
    if !(span > 0.0) || !span.is_finite() { return 1.0; }
    let raw = span / target_lines.max(1.0);
    let mag = 10f64.powf(raw.log10().floor());
    for mult in [1.0, 2.0, 5.0, 10.0] {
        if raw <= mult * mag { return mult * mag; }
    }
    10.0 * mag
}

fn fmt_num(v: f64) -> String {
    if !v.is_finite() { return "—".into(); }
    if v == 0.0 { return "0".into(); }
    let a = v.abs();
    if a >= 100000.0 || a < 0.0001 {
        format!("{:.4e}", v)
    } else {
        let s = format!("{:.6}", v);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn fmt_tick(v: f64, step: f64) -> String {
    if v.abs() < step * 0.001 { return "0".into(); }
    let decimals = if step >= 1.0 { 0 } else { (-step.log10()).ceil() as usize };
    format!("{:.*}", decimals.min(6), v)
}

const PALETTE: &[&str] = &[
    "#7d3ff2", "#ff7a1a", "#0a84ff", "#30d158",
    "#ff375f", "#64d2ff", "#ffd60a", "#bf5af2",
];

#[derive(Clone)]
struct Equation {
    text: String,
    expr: Option<Expr>,
    error: String,
    visible: bool,
    colour: usize,
}

impl Equation {
    fn new(text: &str, colour: usize) -> Equation {
        let mut e = Equation {
            text: text.to_string(), expr: None, error: String::new(),
            visible: true, colour,
        };
        e.reparse();
        e
    }
    fn reparse(&mut self) {
        match parse(&self.text) {
            Ok(expr) => { self.expr = Some(expr); self.error.clear(); }
            Err(err) => { self.expr = None; self.error = err; }
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Inspector { Values, Table }

fn store_path() -> std::path::PathBuf {
    markhor_core::data_dir().join("grapher.json")
}

struct App {
    conn: markhor_x11::Conn,
    win: u32,
    w: i32,
    h: i32,
    theme: LiveTheme,
    hits: Hits,
    tracker: markhor_appkit::HoverTracker,
    equations: Vec<Equation>,
    selected: usize,
    edit: String,
    edit_c: usize,
    edit_focus: bool,
    xmin: f64,
    xmax: f64,
    ymin: f64,
    ymax: f64,
    inspector: Inspector,
    probe_x: f64,
    int_a: f64,
    int_b: f64,
    drag: Option<(i32, i32, f64, f64, f64, f64)>,
    plot_rect: (i32, i32, i32, i32),
    status: String,
    dirty: bool,
}

impl App {
    fn save(&self) {
        let v = serde_json::json!({
            "equations": self.equations.iter().map(|e| serde_json::json!({
                "text": e.text, "visible": e.visible, "colour": e.colour,
            })).collect::<Vec<_>>(),
            "view": [self.xmin, self.xmax, self.ymin, self.ymax],
            "probe_x": self.probe_x, "int_a": self.int_a, "int_b": self.int_b,
        });
        markhor_appkit::save_json(&store_path(), &v);
    }

    fn select(&mut self, idx: usize) {
        if idx < self.equations.len() {
            self.selected = idx;
            self.edit = self.equations[idx].text.clone();
            self.edit_c = self.edit.len();
        }
    }

    fn commit_edit(&mut self) {
        if let Some(eq) = self.equations.get_mut(self.selected) {
            eq.text = self.edit.trim().to_string();
            eq.reparse();
            self.status = if eq.error.is_empty() {
                format!("Plotting y = {}", eq.text.trim_start_matches("y =").trim())
            } else {
                format!("Equation error: {}", eq.error)
            };
        }
        self.save();
        self.dirty = true;
    }

    fn reset_view(&mut self) {
        self.xmin = -10.0; self.xmax = 10.0;
        self.ymin = -6.0; self.ymax = 6.0;
        self.save();
    }

    fn zoom(&mut self, factor: f64, cx_frac: f64, cy_frac: f64) {
        let cx = self.xmin + (self.xmax - self.xmin) * cx_frac;
        let cy = self.ymax - (self.ymax - self.ymin) * cy_frac;
        let xspan = ((self.xmax - self.xmin) * factor).clamp(1e-9, 1e9);
        let yspan = ((self.ymax - self.ymin) * factor).clamp(1e-9, 1e9);
        self.xmin = cx - xspan * cx_frac;
        self.xmax = self.xmin + xspan;
        self.ymax = cy + yspan * cy_frac;
        self.ymin = self.ymax - yspan;
        self.dirty = true;
    }

    fn export_png(&mut self) {
        let (pw, ph) = (1400, 900);
        let surf = markhor_render::new_surface(pw, ph);
        let ctx = cairo::Context::new(&surf).unwrap();
        markhor_render::set(&ctx, Rgba(1.0, 1.0, 1.0, 1.0));
        ctx.rectangle(0.0, 0.0, pw as f64, ph as f64);
        let _ = ctx.fill();
        let m = self.theme.metrics.clone();
        let t = self.theme.theme.clone();
        self.paint_plot(&ctx, 70, 60, pw - 140, ph - 150, &m, &t, true);
        let mut ly = 24.0;
        for eq in self.equations.iter().filter(|e| e.visible && e.expr.is_some()) {
            let col = Rgba::rgb(PALETTE[eq.colour % PALETTE.len()]);
            markhor_render::set(&ctx, col);
            ctx.rectangle(70.0, ly - 9.0, 26.0, 4.0);
            let _ = ctx.fill();
            markhor_render::draw_text_box(
                &ctx, 104.0, ly - 14.0, (pw - 180) as f64, &m.font_family,
                15.0, Weight::Semibold, Rgba(0.1, 0.1, 0.1, 1.0),
                &format!("y = {}", eq.text.trim().trim_start_matches("y =").trim()), false,
            );
            ly += 22.0;
        }
        drop(ctx);
        let dir = markhor_core::home_dir().join("Pictures");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("grapher-{}.png", markhor_appkit::now_unix()));
        let result = std::fs::File::create(&path)
            .and_then(|mut f| surf.write_to_png(&mut f).map_err(std::io::Error::other));
        self.status = match result {
            Ok(()) => format!("Exported {}", markhor_core::display_path(&path)),
            Err(e) => format!("Export failed: {}", e),
        };
        println!("GRAPHER_EXPORT {}", path.display());
        self.dirty = true;
    }

    fn act(&mut self, action: &str) {
        match action {
            "eq:add" => {
                if self.equations.len() < 12 {
                    let colour = self.equations.len() % PALETTE.len();
                    self.equations.push(Equation::new("x", colour));
                    let idx = self.equations.len() - 1;
                    self.select(idx);
                    self.edit_focus = true;
                    self.save();
                } else {
                    self.status = "At most 12 equations".into();
                }
            }
            "eq:remove" => {
                if self.equations.len() > 1 && self.selected < self.equations.len() {
                    self.equations.remove(self.selected);
                    let idx = self.selected.min(self.equations.len() - 1);
                    self.select(idx);
                    self.save();
                }
            }
            "field:eq" => self.edit_focus = true,
            "eq:clear" => {
                self.edit.clear();
                self.edit_c = 0;
                self.edit_focus = true;
            }
            "view:reset" => self.reset_view(),
            "view:zin" => self.zoom(0.7, 0.5, 0.5),
            "view:zout" => self.zoom(1.45, 0.5, 0.5),
            "export" => self.export_png(),
            "insp:values" => self.inspector = Inspector::Values,
            "insp:table" => self.inspector = Inspector::Table,
            "probe:-" => self.probe_x -= 0.5,
            "probe:+" => self.probe_x += 0.5,
            "inta:-" => self.int_a -= 0.5,
            "inta:+" => self.int_a += 0.5,
            "intb:-" => self.int_b -= 0.5,
            "intb:+" => self.int_b += 0.5,
            a if a.starts_with("eq:sel:") => {
                if let Ok(i) = a[7..].parse::<usize>() {
                    self.select(i);
                    self.edit_focus = false;
                }
            }
            a if a.starts_with("eq:vis:") => {
                if let Ok(i) = a[7..].parse::<usize>() {
                    if let Some(eq) = self.equations.get_mut(i) {
                        eq.visible = !eq.visible;
                    }
                    self.save();
                }
            }
            a if a.starts_with("eq:col:") => {
                if let Ok(i) = a[7..].parse::<usize>() {
                    if let Some(eq) = self.equations.get_mut(i) {
                        eq.colour = (eq.colour + 1) % PALETTE.len();
                    }
                    self.save();
                }
            }
            _ => {}
        }
        self.dirty = true;
    }

    fn paint_plot(
        &self, ctx: &cairo::Context, x: i32, y: i32, w: i32, h: i32,
        m: &markhor_theme::Metrics, t: &markhor_theme::Theme, for_export: bool,
    ) {
        let secondary = if for_export { Rgba(0.45, 0.45, 0.45, 1.0) }
            else { t.colors.c(&t.colors.text_secondary) };
        let grid = if for_export { Rgba(0.88, 0.88, 0.9, 1.0) }
            else { t.colors.c(&t.colors.border).with_alpha(0.35) };
        let to_px = |vx: f64| x as f64 + (vx - self.xmin) / (self.xmax - self.xmin) * w as f64;
        let to_py = |vy: f64| y as f64 + (self.ymax - vy) / (self.ymax - self.ymin) * h as f64;

        let _ = ctx.save();
        ctx.rectangle(x as f64, y as f64, w as f64, h as f64);
        ctx.clip();
        let xstep = nice_step(self.xmax - self.xmin, (w / 90).max(4) as f64);
        let ystep = nice_step(self.ymax - self.ymin, (h / 70).max(4) as f64);
        ctx.set_line_width(1.0);
        let mut gx = (self.xmin / xstep).ceil() * xstep;
        while gx <= self.xmax {
            let px = to_px(gx);
            markhor_render::set(ctx, if gx.abs() < xstep * 0.001 { secondary.with_alpha(0.8) } else { grid });
            ctx.new_path();
            ctx.move_to(px, y as f64);
            ctx.line_to(px, (y + h) as f64);
            let _ = ctx.stroke();
            gx += xstep;
        }
        let mut gy = (self.ymin / ystep).ceil() * ystep;
        while gy <= self.ymax {
            let py = to_py(gy);
            markhor_render::set(ctx, if gy.abs() < ystep * 0.001 { secondary.with_alpha(0.8) } else { grid });
            ctx.new_path();
            ctx.move_to(x as f64, py);
            ctx.line_to((x + w) as f64, py);
            let _ = ctx.stroke();
            gy += ystep;
        }
        if let Some(eq) = self.equations.get(self.selected) {
            if eq.visible {
                if let Some(expr) = &eq.expr {
                    let (a, b) = (self.int_a.min(self.int_b), self.int_a.max(self.int_b));
                    let col = Rgba::rgb(PALETTE[eq.colour % PALETTE.len()]);
                    markhor_render::set(ctx, col.with_alpha(0.16));
                    ctx.new_path();
                    let steps = 160;
                    ctx.move_to(to_px(a), to_py(0.0));
                    for i in 0..=steps {
                        let vx = a + (b - a) * i as f64 / steps as f64;
                        let vy = eval(expr, vx);
                        if vy.is_finite() {
                            ctx.line_to(to_px(vx), to_py(vy.clamp(self.ymin, self.ymax)));
                        }
                    }
                    ctx.line_to(to_px(b), to_py(0.0));
                    ctx.close_path();
                    let _ = ctx.fill();
                }
            }
        }
        for eq in self.equations.iter().filter(|e| e.visible) {
            let Some(expr) = &eq.expr else { continue };
            let col = Rgba::rgb(PALETTE[eq.colour % PALETTE.len()]);
            markhor_render::set(ctx, col);
            ctx.set_line_width(2.4);
            ctx.set_line_cap(cairo::LineCap::Round);
            ctx.set_line_join(cairo::LineJoin::Round);
            let samples = (w * 2).clamp(200, 2400);
            let mut pen = false;
            let mut prev_py = 0.0;
            ctx.new_path();
            for i in 0..=samples {
                let vx = self.xmin + (self.xmax - self.xmin) * i as f64 / samples as f64;
                let vy = eval(expr, vx);
                if !vy.is_finite() {
                    pen = false;
                    continue;
                }
                let px = to_px(vx);
                let py = to_py(vy);
                let clamped = py.clamp(y as f64 - h as f64, (y + h) as f64 + h as f64);
                if !pen || (py - prev_py).abs() > h as f64 * 1.5 {
                    ctx.move_to(px, clamped);
                    pen = true;
                } else {
                    ctx.line_to(px, clamped);
                }
                prev_py = py;
            }
            let _ = ctx.stroke();
        }
        if let Some(eq) = self.equations.get(self.selected) {
            if let Some(expr) = &eq.expr {
                let vy = eval(expr, self.probe_x);
                if vy.is_finite() && self.probe_x >= self.xmin && self.probe_x <= self.xmax {
                    let (px, py) = (to_px(self.probe_x), to_py(vy));
                    if py >= y as f64 && py <= (y + h) as f64 {
                        let col = Rgba::rgb(PALETTE[eq.colour % PALETTE.len()]);
                        markhor_render::set(ctx, col.with_alpha(0.5));
                        ctx.set_line_width(1.0);
                        ctx.new_path();
                        ctx.move_to(px, y as f64);
                        ctx.line_to(px, (y + h) as f64);
                        let _ = ctx.stroke();
                        markhor_render::set(ctx, col);
                        ctx.new_path();
                        ctx.arc(px, py, 5.0, 0.0, std::f64::consts::TAU);
                        let _ = ctx.fill();
                        markhor_render::set(ctx, Rgba(1.0, 1.0, 1.0, 1.0));
                        ctx.new_path();
                        ctx.arc(px, py, 2.2, 0.0, std::f64::consts::TAU);
                        let _ = ctx.fill();
                    }
                }
            }
        }
        let _ = ctx.restore();

        let label_y = if self.ymin <= 0.0 && self.ymax >= 0.0 {
            to_py(0.0) + 4.0
        } else {
            (y + h) as f64 - 16.0
        };
        let mut gx = (self.xmin / xstep).ceil() * xstep;
        while gx <= self.xmax {
            if gx.abs() >= xstep * 0.001 {
                markhor_render::draw_text_box(
                    ctx, to_px(gx) - 30.0, label_y, 60.0, &m.font_family,
                    m.small_font_size, Weight::Normal, secondary,
                    &fmt_tick(gx, xstep), true,
                );
            }
            gx += xstep;
        }
        let label_x = if self.xmin <= 0.0 && self.xmax >= 0.0 {
            to_px(0.0) + 5.0
        } else {
            x as f64 + 5.0
        };
        let mut gy = (self.ymin / ystep).ceil() * ystep;
        while gy <= self.ymax {
            if gy.abs() >= ystep * 0.001 {
                markhor_render::draw_text_box(
                    ctx, label_x, to_py(gy) - 8.0, 56.0, &m.font_family,
                    m.small_font_size, Weight::Normal, secondary,
                    &fmt_tick(gy, ystep), false,
                );
            }
            gy += ystep;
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
        let pad = m.spacing_lg;
        let ink = t.colors.c(&t.colors.text);
        let secondary = t.colors.c(&t.colors.text_secondary);
        let accent = t.colors.c(&t.colors.accent);

        let panel_w = (w / 3).clamp(260, 340).min(w - 380).max(230);
        markhor_render::set(&ctx, t.colors.c(&t.colors.surface).with_alpha(0.55));
        ctx.rectangle(0.0, 0.0, panel_w as f64, h as f64);
        let _ = ctx.fill();
        markhor_appkit::draw_hairline_v(&ctx, panel_w as f64, 0.0, h as f64, &t);

        markhor_appkit::heading_box(&ctx, pad, 14, panel_w - pad - 100, &m, &t, "Grapher");
        icon_button(&ctx, &mut self.hits, panel_w - pad - 28, 10, "eq:add", &t, |c, cx, cy, col| draw_plus(c, cx, cy, col));
        icon_button(&ctx, &mut self.hits, panel_w - pad - 64, 10, "export", &t, |c, cx, cy, col| draw_share(c, cx, cy, col));
        icon_button(&ctx, &mut self.hits, panel_w - pad - 100, 10, "view:reset", &t, |c, cx, cy, col| draw_target(c, cx, cy, col));

        let mut y = 52;
        let row_h = 34;
        for (i, eq) in self.equations.iter().enumerate() {
            if y + row_h > h - 270 { break; }
            if i == self.selected {
                let (fill, _) = t.colors.accent_pair();
                markhor_render::fill_rounded(
                    &ctx, m.spacing_sm as f64, y as f64,
                    (panel_w - m.spacing_sm * 2) as f64, (row_h - 2) as f64,
                    m.selection_radius, fill.with_alpha(0.22),
                );
            }
            let col = Rgba::rgb(PALETTE[eq.colour % PALETTE.len()]);
            markhor_render::set(&ctx, if eq.visible { col } else { col.with_alpha(0.3) });
            ctx.new_path();
            ctx.arc((pad + 8) as f64, (y + row_h / 2) as f64, 7.0, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
            self.hits.push(pad - 4, y, 26, row_h, &format!("eq:col:{}", i));
            let label = format!("y = {}", eq.text.trim().trim_start_matches("y =").trim());
            markhor_render::draw_text_box_vcenter(
                &ctx, (pad + 24) as f64, y as f64, (panel_w - pad - 92) as f64,
                row_h as f64, &m.font_family, m.font_size,
                if i == self.selected { Weight::Semibold } else { Weight::Normal },
                if eq.error.is_empty() { ink } else { markhor_appkit::error_ink(&t) },
                &label, false,
            );
            self.hits.push(pad + 22, y, panel_w - pad - 90, row_h, &format!("eq:sel:{}", i));
            draw_eye(&ctx, (panel_w - pad - 42) as f64, (y + row_h / 2) as f64, eq.visible, secondary);
            self.hits.push(panel_w - pad - 56, y, 28, row_h, &format!("eq:vis:{}", i));
            y += row_h + 2;
        }

        y += m.spacing_sm;
        markhor_appkit::draw_section_header(&ctx, pad as f64, y as f64, (panel_w - pad * 2) as f64, "EQUATION  (Enter to plot)", &m, &t);
        y += 20;
        markhor_appkit::search_field(
            &ctx, &mut self.hits, pad, y, panel_w - pad * 2 - 36,
            &self.edit, self.edit_c, self.edit_focus,
            "sin(x) + x/2", "field:eq", Some("eq:clear"), &m, &t,
        );
        icon_button(&ctx, &mut self.hits, panel_w - pad - 28, y + 2, "eq:remove", &t, |c, cx, cy, col| draw_trash(c, cx, cy, col));
        y += m.field_height + 6;
        if let Some(eq) = self.equations.get(self.selected) {
            if !eq.error.is_empty() {
                markhor_render::draw_text_multiline(
                    &ctx, pad as f64, y as f64, (panel_w - pad * 2) as f64,
                    &m.font_family, m.small_font_size, Weight::Normal,
                    markhor_appkit::error_ink(&t), &eq.error, 2, false,
                );
                y += 30;
            }
        }
        markhor_render::draw_text_multiline(
            &ctx, pad as f64, y as f64, (panel_w - pad * 2) as f64,
            &m.font_family, m.small_font_size, Weight::Normal, secondary,
            "sin cos tan log ln sqrt abs exp · ^ power · 2x implicit · pi e tau", 2, false,
        );
        y += 34;

        let tab_w = (panel_w - pad * 2 - m.spacing_sm) / 2;
        for (i, (label, action, active)) in [
            ("Values", "insp:values", self.inspector == Inspector::Values),
            ("Table", "insp:table", self.inspector == Inspector::Table),
        ].iter().enumerate() {
            let tx = pad + i as i32 * (tab_w + m.spacing_sm);
            markhor_render::fill_rounded(
                &ctx, tx as f64, y as f64, tab_w as f64, 26.0, 13.0,
                if *active { accent.with_alpha(0.22) } else { t.colors.c(&t.colors.surface).with_alpha(0.7) },
            );
            markhor_render::draw_text_box_vcenter(
                &ctx, tx as f64, y as f64, tab_w as f64, 26.0, &m.font_family,
                m.font_size, if *active { Weight::Semibold } else { Weight::Normal },
                ink, label, true,
            );
            self.hits.push(tx, y, tab_w, 26, action);
        }
        y += 26 + m.spacing_md;

        let sel_expr = self.equations.get(self.selected).and_then(|e| e.expr.clone());
        match self.inspector {
            Inspector::Values => {
                y = stepper_row(&ctx, &mut self.hits, pad, y, panel_w, "x =", self.probe_x, "probe", &m, &t);
                if let Some(expr) = &sel_expr {
                    for (label, value) in [
                        ("f(x)", eval(expr, self.probe_x)),
                        ("f\u{2032}(x) derivative", derivative(expr, self.probe_x)),
                    ] {
                        markhor_render::draw_text_box_vcenter(
                            &ctx, pad as f64, y as f64, (panel_w - pad * 2 - 110) as f64, 24.0,
                            &m.font_family, m.font_size, Weight::Normal, secondary, label, false,
                        );
                        markhor_render::draw_text_box_vcenter(
                            &ctx, (panel_w - pad - 110) as f64, y as f64, 110.0, 24.0,
                            &m.font_family, m.font_size, Weight::Semibold, ink, &fmt_num(value), false,
                        );
                        y += 24;
                    }
                    let found = roots(expr, self.xmin, self.xmax);
                    let roots_text = if found.is_empty() {
                        "none in view".to_string()
                    } else {
                        found.iter().take(4).map(|r| fmt_num(*r)).collect::<Vec<_>>().join(", ")
                    };
                    markhor_render::draw_text_box_vcenter(
                        &ctx, pad as f64, y as f64, 70.0, 24.0, &m.font_family,
                        m.font_size, Weight::Normal, secondary, "roots", false,
                    );
                    markhor_render::draw_text_box_vcenter(
                        &ctx, (pad + 70) as f64, y as f64, (panel_w - pad * 2 - 70) as f64, 24.0,
                        &m.font_family, m.font_size, Weight::Semibold, ink, &roots_text, false,
                    );
                    y += 30;
                    markhor_appkit::draw_section_header(&ctx, pad as f64, y as f64, (panel_w - pad * 2) as f64, "DEFINITE INTEGRAL  \u{222b} f(x) dx", &m, &t);
                    y += 20;
                    y = stepper_row(&ctx, &mut self.hits, pad, y, panel_w, "from a =", self.int_a, "inta", &m, &t);
                    y = stepper_row(&ctx, &mut self.hits, pad, y, panel_w, "to b =", self.int_b, "intb", &m, &t);
                    let value = integral(expr, self.int_a, self.int_b);
                    markhor_render::draw_text_box_vcenter(
                        &ctx, pad as f64, y as f64, 90.0, 26.0, &m.font_family,
                        m.font_size, Weight::Normal, secondary, "integral", false,
                    );
                    markhor_render::draw_text_box_vcenter(
                        &ctx, (pad + 90) as f64, y as f64, (panel_w - pad * 2 - 90) as f64, 26.0,
                        &m.font_family, m.font_size + 2.0, Weight::Bold, accent, &fmt_num(value), false,
                    );
                } else {
                    markhor_render::draw_text_multiline(
                        &ctx, pad as f64, y as f64, (panel_w - pad * 2) as f64,
                        &m.font_family, m.font_size, Weight::Normal, secondary,
                        "Fix the equation to see values.", 2, false,
                    );
                }
            }
            Inspector::Table => {
                if let Some(expr) = &sel_expr {
                    markhor_render::draw_text_box_vcenter(
                        &ctx, pad as f64, y as f64, 90.0, 22.0, &m.font_family,
                        m.small_font_size, Weight::Semibold, secondary, "x", false,
                    );
                    markhor_render::draw_text_box_vcenter(
                        &ctx, (pad + 100) as f64, y as f64, (panel_w - pad * 2 - 100) as f64, 22.0,
                        &m.font_family, m.small_font_size, Weight::Semibold, secondary, "f(x)", false,
                    );
                    y += 24;
                    let step = nice_step(self.xmax - self.xmin, 10.0);
                    let mut vx = (self.xmin / step).ceil() * step;
                    let mut n = 0;
                    while vx <= self.xmax && y < h - 44 && n < 24 {
                        if n % 2 == 1 {
                            if let Some(z) = markhor_appkit::table_row_fill(false, true, &t) {
                                markhor_render::fill_rounded(&ctx, pad as f64, y as f64,
                                    (panel_w - pad * 2) as f64, 22.0, m.selection_radius, z);
                            }
                        }
                        markhor_render::draw_text_box_vcenter(
                            &ctx, (pad + 6) as f64, y as f64, 90.0, 22.0, &m.font_family,
                            m.font_size, Weight::Normal, ink, &fmt_tick(vx, step), false,
                        );
                        markhor_render::draw_text_box_vcenter(
                            &ctx, (pad + 100) as f64, y as f64, (panel_w - pad * 2 - 100) as f64, 22.0,
                            &m.font_family, m.font_size, Weight::Normal, ink, &fmt_num(eval(expr, vx)), false,
                        );
                        y += 23;
                        vx += step;
                        n += 1;
                    }
                }
            }
        }

        let px = panel_w + m.spacing_md;
        let py = m.spacing_md;
        let pw = (w - px - m.spacing_md).max(120);
        let ph = (h - py - 40).max(120);
        self.plot_rect = (px, py, pw, ph);
        markhor_render::fill_rounded(
            &ctx, px as f64, py as f64, pw as f64, ph as f64, m.card_radius,
            t.colors.c(&t.colors.surface).with_alpha(0.65),
        );
        self.paint_plot(&ctx, px + 8, py + 8, pw - 16, ph - 16, &m, &t, false);
        icon_button(&ctx, &mut self.hits, w - m.spacing_md - 28, py + 10, "view:zin", &t, |c, cx, cy, col| draw_magnifier(c, cx, cy, col, true));
        icon_button(&ctx, &mut self.hits, w - m.spacing_md - 64, py + 10, "view:zout", &t, |c, cx, cy, col| draw_magnifier(c, cx, cy, col, false));

        markhor_appkit::draw_focus_ring(&ctx, &self.hits, self.tracker.focused.as_deref(), &m, &t);
        let default_status = format!(
            "x {} to {} · y {} to {} · drag to pan, wheel to zoom",
            fmt_num(self.xmin), fmt_num(self.xmax), fmt_num(self.ymin), fmt_num(self.ymax)
        );
        markhor_appkit::draw_status_line(
            &ctx, pad as f64, (h - markhor_appkit::STATUS_LINE_BOTTOM) as f64,
            (w - pad * 2) as f64,
            if self.status.is_empty() { &default_status } else { &self.status },
            &m, &t,
        );
        drop(ctx);
        let mut surf = surf;
        markhor_render::present(&self.conn, self.win, &mut surf, 0, 0);
        self.dirty = false;
    }
}

fn stepper_row(
    ctx: &cairo::Context, hits: &mut Hits, pad: i32, y: i32, panel_w: i32,
    label: &str, value: f64, prefix: &str,
    m: &markhor_theme::Metrics, t: &markhor_theme::Theme,
) -> i32 {
    let ink = t.colors.c(&t.colors.text);
    let secondary = t.colors.c(&t.colors.text_secondary);
    markhor_render::draw_text_box_vcenter(
        ctx, pad as f64, y as f64, 90.0, 26.0, &m.font_family,
        m.font_size, Weight::Normal, secondary, label, false,
    );
    let bx = panel_w - pad - 28;
    icon_button(ctx, hits, bx, y, &format!("{}:+", prefix), t, |c, cx, cy, col| draw_plus(c, cx, cy, col));
    icon_button(ctx, hits, bx - 36, y, &format!("{}:-", prefix), t, |c, cx, cy, col| draw_minus(c, cx, cy, col));
    markhor_render::draw_text_box_vcenter(
        ctx, (pad + 90) as f64, y as f64, (bx - 36 - pad - 96) as f64, 26.0,
        &m.font_family, m.font_size, Weight::Semibold, ink, &fmt_num(value), false,
    );
    y + 30
}

fn icon_button<F: FnOnce(&cairo::Context, f64, f64, Rgba)>(
    ctx: &cairo::Context, hits: &mut Hits, x: i32, y: i32, action: &str,
    t: &markhor_theme::Theme, draw: F,
) {
    let ink = t.colors.c(&t.colors.text_secondary);
    markhor_render::fill_rounded(ctx, x as f64, y as f64, 28.0, 28.0, 14.0,
        t.colors.c(&t.colors.surface).with_alpha(0.85));
    draw(ctx, x as f64 + 14.0, y as f64 + 14.0, ink);
    hits.push(x, y, 28, 28, action);
}

fn stroke_icon(ctx: &cairo::Context, col: Rgba) {
    markhor_render::set(ctx, col);
    ctx.set_line_width(1.9);
    ctx.set_line_cap(cairo::LineCap::Round);
    ctx.set_line_join(cairo::LineJoin::Round);
}

fn draw_plus(ctx: &cairo::Context, cx: f64, cy: f64, col: Rgba) {
    stroke_icon(ctx, col);
    ctx.new_path();
    ctx.move_to(cx - 7.0, cy);
    ctx.line_to(cx + 7.0, cy);
    ctx.move_to(cx, cy - 7.0);
    ctx.line_to(cx, cy + 7.0);
    let _ = ctx.stroke();
}

fn draw_minus(ctx: &cairo::Context, cx: f64, cy: f64, col: Rgba) {
    stroke_icon(ctx, col);
    ctx.new_path();
    ctx.move_to(cx - 7.0, cy);
    ctx.line_to(cx + 7.0, cy);
    let _ = ctx.stroke();
}

fn draw_share(ctx: &cairo::Context, cx: f64, cy: f64, col: Rgba) {
    stroke_icon(ctx, col);
    ctx.new_path();
    ctx.move_to(cx, cy - 9.0);
    ctx.line_to(cx, cy + 4.0);
    ctx.move_to(cx - 5.0, cy - 4.0);
    ctx.line_to(cx, cy - 9.0);
    ctx.line_to(cx + 5.0, cy - 4.0);
    let _ = ctx.stroke();
    ctx.new_path();
    ctx.move_to(cx - 8.0, cy - 1.0);
    ctx.line_to(cx - 8.0, cy + 9.0);
    ctx.line_to(cx + 8.0, cy + 9.0);
    ctx.line_to(cx + 8.0, cy - 1.0);
    let _ = ctx.stroke();
}

fn draw_target(ctx: &cairo::Context, cx: f64, cy: f64, col: Rgba) {
    stroke_icon(ctx, col);
    for r in [8.5, 4.5] {
        ctx.new_path();
        ctx.arc(cx, cy, r, 0.0, std::f64::consts::TAU);
        let _ = ctx.stroke();
    }
    markhor_render::set(ctx, col);
    ctx.new_path();
    ctx.arc(cx, cy, 1.8, 0.0, std::f64::consts::TAU);
    let _ = ctx.fill();
}

fn draw_trash(ctx: &cairo::Context, cx: f64, cy: f64, col: Rgba) {
    stroke_icon(ctx, col);
    ctx.new_path();
    ctx.move_to(cx - 8.0, cy - 6.0);
    ctx.line_to(cx + 8.0, cy - 6.0);
    ctx.move_to(cx - 3.0, cy - 6.0);
    ctx.line_to(cx - 3.0, cy - 9.0);
    ctx.line_to(cx + 3.0, cy - 9.0);
    ctx.line_to(cx + 3.0, cy - 6.0);
    ctx.move_to(cx - 6.0, cy - 6.0);
    ctx.line_to(cx - 5.0, cy + 9.0);
    ctx.line_to(cx + 5.0, cy + 9.0);
    ctx.line_to(cx + 6.0, cy - 6.0);
    let _ = ctx.stroke();
}

fn draw_eye(ctx: &cairo::Context, cx: f64, cy: f64, visible: bool, col: Rgba) {
    stroke_icon(ctx, if visible { col } else { col.with_alpha(0.4) });
    ctx.new_path();
    ctx.move_to(cx - 10.0, cy);
    ctx.curve_to(cx - 4.0, cy - 7.0, cx + 4.0, cy - 7.0, cx + 10.0, cy);
    ctx.curve_to(cx + 4.0, cy + 7.0, cx - 4.0, cy + 7.0, cx - 10.0, cy);
    let _ = ctx.stroke();
    if visible {
        markhor_render::set(ctx, col);
        ctx.new_path();
        ctx.arc(cx, cy, 3.0, 0.0, std::f64::consts::TAU);
        let _ = ctx.fill();
    } else {
        ctx.new_path();
        ctx.move_to(cx - 8.0, cy + 8.0);
        ctx.line_to(cx + 8.0, cy - 8.0);
        let _ = ctx.stroke();
    }
}

fn draw_magnifier(ctx: &cairo::Context, cx: f64, cy: f64, col: Rgba, plus: bool) {
    stroke_icon(ctx, col);
    ctx.new_path();
    ctx.arc(cx - 2.0, cy - 2.0, 6.5, 0.0, std::f64::consts::TAU);
    let _ = ctx.stroke();
    ctx.new_path();
    ctx.move_to(cx + 3.0, cy + 3.0);
    ctx.line_to(cx + 8.5, cy + 8.5);
    let _ = ctx.stroke();
    ctx.new_path();
    ctx.move_to(cx - 5.5, cy - 2.0);
    ctx.line_to(cx + 1.5, cy - 2.0);
    if plus {
        ctx.move_to(cx - 2.0, cy - 5.5);
        ctx.line_to(cx - 2.0, cy + 1.5);
    }
    let _ = ctx.stroke();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("Usage: markhor-grapher [equation]");
        return;
    }
    let store = markhor_appkit::load_json(&store_path());
    let mut equations: Vec<Equation> = store.get("equations")
        .and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|e| {
            let text = e.get("text")?.as_str()?;
            let colour = e.get("colour").and_then(|c| c.as_u64()).unwrap_or(0) as usize;
            let mut eq = Equation::new(text, colour);
            eq.visible = e.get("visible").and_then(|v| v.as_bool()).unwrap_or(true);
            Some(eq)
        }).collect())
        .unwrap_or_default();
    if equations.is_empty() {
        equations = vec![
            Equation::new("sin(x)", 0),
            Equation::new("x^2/8 - 2", 1),
            Equation::new("cos(x) + x/4", 2),
        ];
    }
    if let Some(arg) = args.get(1) {
        equations.insert(0, Equation::new(arg, 0));
    }
    let view: Vec<f64> = store.get("view").and_then(|v| v.as_array())
        .map(|a| a.iter().filter_map(|v| v.as_f64()).collect())
        .unwrap_or_default();
    let (xmin, xmax, ymin, ymax) = if view.len() == 4 && view[1] > view[0] && view[3] > view[2] {
        (view[0], view[1], view[2], view[3])
    } else {
        (-10.0, 10.0, -6.0, 6.0)
    };
    let num = |key: &str, fallback: f64| store.get(key).and_then(|v| v.as_f64()).unwrap_or(fallback);

    let (conn, win, w, h) = markhor_appkit::open_window_sized(
        "markhor-grapher", "Grapher", "MARKHOR_GRAPHER_GEOMETRY",
        (150, 70, 1020, 660),
        markhor_appkit::WindowSize { min: (780, 500), max: None },
    );
    let mut app = App {
        conn, win, w, h,
        theme: LiveTheme::new(),
        hits: Hits::default(),
        tracker: markhor_appkit::HoverTracker::new(),
        equations,
        selected: 0,
        edit: String::new(),
        edit_c: 0,
        edit_focus: false,
        xmin, xmax, ymin, ymax,
        inspector: Inspector::Values,
        probe_x: num("probe_x", 1.0),
        int_a: num("int_a", 0.0),
        int_b: num("int_b", 3.14159),
        drag: None,
        plot_rect: (0, 0, 0, 0),
        status: String::new(),
        dirty: true,
    };
    app.select(0);
    let menubar: markhor_appkit::appmenu::Menus = vec![
        ("Equation".into(), vec![
            ("Add Equation".into(), "eq:add".into()),
            ("Remove Equation".into(), "eq:remove".into()),
            ("Export PNG".into(), "export".into()),
        ]),
        ("View".into(), vec![
            ("Reset View".into(), "view:reset".into()),
            ("Zoom In".into(), "view:zin".into()),
            ("Zoom Out".into(), "view:zout".into()),
            ("Values".into(), "insp:values".into()),
            ("Table".into(), "insp:table".into()),
        ]),
    ];
    markhor_appkit::appmenu::publish(&app.conn, app.win, &menubar);
    println!("GRAPHER_READY equations={}", app.equations.len());
    markhor_core::log("markhor-grapher", "GRAPHER_READY");
    app.draw();
    loop {
        if app.theme.poll() { app.dirty = true; }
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
                    if let Some((sx, sy, xmin, xmax, ymin, ymax)) = app.drag {
                        let (_, _, pw, ph) = app.plot_rect;
                        let dx = (e.event_x as i32 - sx) as f64 / pw.max(1) as f64 * (xmax - xmin);
                        let dy = (e.event_y as i32 - sy) as f64 / ph.max(1) as f64 * (ymax - ymin);
                        app.xmin = xmin - dx;
                        app.xmax = xmax - dx;
                        app.ymin = ymin + dy;
                        app.ymax = ymax + dy;
                        app.dirty = true;
                    }
                }
                Event::ButtonRelease(e) => {
                    if e.detail == 1 && app.drag.take().is_some() { app.save(); }
                }
                Event::ButtonPress(e) => {
                    let (ex, ey) = (e.event_x as i32, e.event_y as i32);
                    let (px, py, pw, ph) = app.plot_rect;
                    let in_plot = ex >= px && ex < px + pw && ey >= py && ey < py + ph;
                    if e.detail == 4 || e.detail == 5 {
                        if in_plot {
                            let fx = (ex - px) as f64 / pw.max(1) as f64;
                            let fy = (ey - py) as f64 / ph.max(1) as f64;
                            app.zoom(if e.detail == 4 { 0.85 } else { 1.18 }, fx, fy);
                            app.save();
                        }
                    } else if e.detail == 1 {
                        if let Some(action) = app.hits.at(ex, ey) {
                            if !action.starts_with("field:") { app.edit_focus = false; }
                            app.act(&action);
                        } else if in_plot {
                            app.drag = Some((ex, ey, app.xmin, app.xmax, app.ymin, app.ymax));
                            app.edit_focus = false;
                        }
                    }
                }
                Event::KeyPress(e) => {
                    if let Some(fk) = app.tracker.focus_key(&app.hits, e.detail, u16::from(e.state)) {
                        match fk {
                            markhor_appkit::FocusKey::Moved(a, kind) => {
                                app.edit_focus = kind == markhor_appkit::HitKind::TextField;
                                println!("GRAPHER_FOCUS {}", a);
                            }
                            markhor_appkit::FocusKey::Activate(a) => app.act(&a),
                        }
                        app.dirty = true;
                    } else if let Some(key) = markhor_appkit::decode_key(e.detail, u16::from(e.state)) {
                        match key {
                            Key::Enter if app.edit_focus => app.commit_edit(),
                            Key::Escape => {
                                app.edit_focus = false;
                                app.select(app.selected);
                                app.dirty = true;
                            }
                            Key::Left if !app.edit_focus => {
                                let s = (app.xmax - app.xmin) * 0.1;
                                app.xmin -= s; app.xmax -= s; app.dirty = true;
                            }
                            Key::Right if !app.edit_focus => {
                                let s = (app.xmax - app.xmin) * 0.1;
                                app.xmin += s; app.xmax += s; app.dirty = true;
                            }
                            Key::Up if !app.edit_focus => {
                                let s = (app.ymax - app.ymin) * 0.1;
                                app.ymin += s; app.ymax += s; app.dirty = true;
                            }
                            Key::Down if !app.edit_focus => {
                                let s = (app.ymax - app.ymin) * 0.1;
                                app.ymin -= s; app.ymax -= s; app.dirty = true;
                            }
                            Key::Char('+') | Key::Char('=') if !app.edit_focus => app.zoom(0.8, 0.5, 0.5),
                            Key::Char('-') if !app.edit_focus => app.zoom(1.25, 0.5, 0.5),
                            Key::Char('0') if !app.edit_focus => app.act("view:reset"),
                            _ if app.edit_focus => {
                                markhor_appkit::edit_line(&mut app.edit, &mut app.edit_c, &key);
                                if parse(&app.edit).is_ok() {
                                    if let Some(eq) = app.equations.get_mut(app.selected) {
                                        eq.text = app.edit.clone();
                                        eq.reparse();
                                    }
                                }
                                app.dirty = true;
                            }
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        if app.dirty { app.draw(); }
        let _ = app.conn.flush();
        std::thread::sleep(std::time::Duration::from_millis(30));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(text: &str, x: f64) -> f64 { eval(&parse(text).unwrap(), x) }

    #[test]
    fn parser_arithmetic_and_precedence() {
        assert!((ev("2+3*4", 0.0) - 14.0).abs() < 1e-9);
        assert!((ev("(2+3)*4", 0.0) - 20.0).abs() < 1e-9);
        assert!((ev("2^3^2", 0.0) - 512.0).abs() < 1e-9);
        assert!((ev("-x^2", 3.0) + 9.0).abs() < 1e-9);
        assert!((ev("2x + 3(x-1)", 2.0) - 7.0).abs() < 1e-9);
        assert!((ev("y = x^2", 4.0) - 16.0).abs() < 1e-9);
        assert!((ev("f(x) = 2x", 5.0) - 10.0).abs() < 1e-9);
        assert!((ev("3!", 0.0) - 6.0).abs() < 1e-9);
        assert!((ev("1.5e2", 0.0) - 150.0).abs() < 1e-9);
    }

    #[test]
    fn parser_functions_and_constants() {
        assert!((ev("sin(pi/2)", 0.0) - 1.0).abs() < 1e-9);
        assert!((ev("log(1000)", 0.0) - 3.0).abs() < 1e-9);
        assert!((ev("ln(e)", 0.0) - 1.0).abs() < 1e-9);
        assert!((ev("sqrt(x)", 16.0) - 4.0).abs() < 1e-9);
        assert!((ev("abs(x)", -3.0) - 3.0).abs() < 1e-9);
        assert!((ev("3sin(x)", std::f64::consts::FRAC_PI_2) - 3.0).abs() < 1e-9);
        assert!(parse("sin x").is_err());
        assert!(parse("foo(x)").is_err());
        assert!(parse("x +").is_err());
        assert!(parse("").is_err());
        assert!(parse("(x").is_err());
    }

    #[test]
    fn derivative_and_integral_match_calculus() {
        let e = parse("x^2").unwrap();
        assert!((derivative(&e, 3.0) - 6.0).abs() < 1e-4);
        assert!((integral(&e, 0.0, 1.0) - 1.0 / 3.0).abs() < 1e-6);
        let s = parse("sin(x)").unwrap();
        assert!((integral(&s, 0.0, std::f64::consts::PI) - 2.0).abs() < 1e-6);
        assert!((derivative(&s, 0.0) - 1.0).abs() < 1e-5);
        assert!((integral(&e, 1.0, 0.0) + 1.0 / 3.0).abs() < 1e-6);
    }

    #[test]
    fn roots_and_grid_steps() {
        let e = parse("x^2 - 4").unwrap();
        let r = roots(&e, -10.0, 10.0);
        assert_eq!(r.len(), 2);
        assert!((r[0] + 2.0).abs() < 1e-6 && (r[1] - 2.0).abs() < 1e-6);
        assert_eq!(nice_step(20.0, 10.0), 2.0);
        assert_eq!(nice_step(1.0, 10.0), 0.1);
        assert_eq!(nice_step(0.0, 10.0), 1.0);
        assert_eq!(fmt_tick(2.0, 2.0), "2");
        assert_eq!(fmt_tick(0.5, 0.5), "0.5");
        assert_eq!(fmt_num(f64::NAN), "—");
    }
}
