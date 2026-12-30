// SPDX-License-Identifier: GPL-3.0-or-later
//! Login / lock screen customisation (v0.0.248, owner order).
//!
//! One config file, `~/.config/markhor/login.toml`, read by
//! markhor-lock (the screen Markhor actually owns) and written by
//! Settings -> Login Screen. Honest scope: Markhor ships
//! its own LightDM greeter (markhor-greeter) but it is
//! opt-in and does not read this file yet; everything
//! here applies to the Markhor lock screen, and the
//! Settings page says so.
//!
//! The layout maths lives here, pure, so the Settings live
//! preview and the real lock screen can never disagree about
//! where the box, clock or logo land.

#[derive(Debug, Clone, PartialEq)]
pub struct LoginCfg {
    /// center | left | right | top | bottom
    pub position: String,
    pub offset_x: i32,
    pub offset_y: i32,
    /// none | card | minimal
    pub style: String,
    pub box_opacity: f64,
    pub box_radius: f64,
    pub show_avatar: bool,
    pub avatar_size: i32,
    /// circle | squircle
    pub avatar_shape: String,
    /// Absolute path to a custom picture, empty = ~/.face / initial.
    pub avatar_image: String,
    pub show_username: bool,
    pub greeting: String,
    /// top | above | hidden
    pub clock_position: String,
    /// 24 | 12
    pub clock_format: String,
    pub show_date: bool,
    /// Absolute path to an own login wallpaper, empty = desktop's.
    pub wallpaper_image: String,
    pub wallpaper_blur: bool,
    pub wallpaper_dim: f64,
    pub show_logo: bool,
    pub logo_size: i32,
    /// below | top-left | bottom
    pub logo_position: String,
    pub show_power: bool,
    /// theme | blue | green | orange | pink | graphite
    pub accent: String,
    // v0.0.249 further customisation.
    /// compact | balanced | spacious
    pub density: String,
    /// small | medium | large
    pub clock_size: String,
    /// normal | semibold | bold
    pub clock_weight: String,
    /// theme | sans | serif | mono
    pub clock_font: String,
    pub clock_seconds: bool,
    /// full | short | numeric
    pub date_format: String,
    /// none | accent | white
    pub avatar_ring: String,
    /// pill | rounded | underline
    pub input_style: String,
    /// auto | white | black | accent
    pub logo_variant: String,
    /// wallpaper | gradient | solid
    pub background: String,
    pub show_keyboard: bool,
    pub show_session: bool,
    // 0.1.2 minimal redesign: the column's own alignment,
    // independent of where the box sits. center | left
    pub alignment: String,
}

impl Default for LoginCfg {
    fn default() -> Self {
        LoginCfg {
            position: "center".into(),
            offset_x: 0,
            offset_y: 0,
            style: "none".into(),
            box_opacity: 0.72,
            box_radius: 24.0,
            show_avatar: true,
            avatar_size: 84,
            avatar_shape: "circle".into(),
            avatar_image: String::new(),
            show_username: true,
            greeting: String::new(),
            clock_position: "top".into(),
            clock_format: "24".into(),
            show_date: true,
            wallpaper_image: String::new(),
            wallpaper_blur: true,
            wallpaper_dim: 0.0,
            show_logo: true,
            logo_size: 56,
            logo_position: "below".into(),
            show_power: false,
            accent: "theme".into(),
            density: "balanced".into(),
            clock_size: "medium".into(),
            clock_weight: "bold".into(),
            clock_font: "theme".into(),
            clock_seconds: false,
            date_format: "full".into(),
            avatar_ring: "none".into(),
            input_style: "pill".into(),
            logo_variant: "auto".into(),
            background: "wallpaper".into(),
            show_keyboard: false,
            show_session: false,
            alignment: "center".into(),
        }
    }
}

impl LoginCfg {
    pub fn load() -> LoginCfg {
        let mut cfg = Self::from_value(&crate::read_toml_json(&crate::config_file("login.toml")));
        // S14-243: Settings > Date & Time is the one clock
        // format choice (panel.toml clock_24h, the token
        // the menu bar/saver/widgets/Clock read). When the
        // user has made that choice the lock follows it;
        // login.toml's own clock_format only stands until
        // then, so a lock-only customisation is not
        // silently reset by a default nobody picked.
        cfg.apply_clock_setting(crate::clock_24h_setting());
        cfg
    }

    /// Overlay the explicit Date & Time clock choice
    /// (None = never chosen, keep clock_format as-is).
    pub fn apply_clock_setting(&mut self, h24: Option<bool>) {
        if let Some(h24) = h24 {
            self.clock_format = if h24 { "24".into() } else { "12".into() };
        }
    }

    pub fn from_value(v: &serde_json::Value) -> LoginCfg {
        let d = LoginCfg::default();
        let s = |k: &str, dv: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or(dv).to_string();
        let b = |k: &str, dv: bool| v.get(k).and_then(|x| x.as_bool()).unwrap_or(dv);
        // Clamp in i64 before the cast (a hand-edited
        // 4294967297 wrapped to 1 as i32, inside every
        // clamp range below) and reject non-finite floats
        // (f64::clamp passes NaN straight through).
        let i = |k: &str, dv: i32| v.get(k).and_then(|x| x.as_i64())
            .map(|x| x.clamp(i32::MIN as i64, i32::MAX as i64) as i32)
            .unwrap_or(dv);
        let f = |k: &str, dv: f64| v.get(k).and_then(|x| x.as_f64())
            .filter(|x| x.is_finite()).unwrap_or(dv);
        let pick = |val: String, allowed: &[&str], dv: &str| {
            if allowed.contains(&val.as_str()) { val } else { dv.to_string() }
        };
        LoginCfg {
            position: pick(s("position", &d.position), &["center", "left", "right", "top", "bottom"], "center"),
            offset_x: i("offset_x", 0).clamp(-600, 600),
            offset_y: i("offset_y", 0).clamp(-400, 400),
            style: pick(s("style", &d.style), &["none", "card", "minimal"], "none"),
            box_opacity: f("box_opacity", d.box_opacity).clamp(0.15, 1.0),
            box_radius: f("box_radius", d.box_radius).clamp(0.0, 48.0),
            show_avatar: b("show_avatar", true),
            avatar_size: i("avatar_size", d.avatar_size).clamp(40, 160),
            avatar_shape: pick(s("avatar_shape", &d.avatar_shape), &["circle", "squircle"], "circle"),
            avatar_image: s("avatar_image", ""),
            show_username: b("show_username", true),
            greeting: s("greeting", ""),
            clock_position: pick(s("clock_position", &d.clock_position), &["top", "above", "hidden"], "top"),
            clock_format: pick(s("clock_format", &d.clock_format), &["24", "12"], "24"),
            show_date: b("show_date", true),
            wallpaper_image: s("wallpaper_image", ""),
            wallpaper_blur: b("wallpaper_blur", true),
            wallpaper_dim: f("wallpaper_dim", 0.0).clamp(0.0, 0.85),
            show_logo: b("show_logo", true),
            logo_size: i("logo_size", d.logo_size).clamp(24, 128),
            logo_position: pick(s("logo_position", &d.logo_position), &["below", "top-left", "bottom"], "below"),
            show_power: b("show_power", false),
            accent: pick(s("accent", &d.accent), &["theme", "blue", "green", "orange", "pink", "graphite"], "theme"),
            density: pick(s("density", &d.density), &["compact", "balanced", "spacious"], "balanced"),
            clock_size: pick(s("clock_size", &d.clock_size), &["small", "medium", "large"], "medium"),
            clock_weight: pick(s("clock_weight", &d.clock_weight), &["normal", "semibold", "bold"], "bold"),
            clock_font: pick(s("clock_font", &d.clock_font), &["theme", "sans", "serif", "mono"], "theme"),
            clock_seconds: b("clock_seconds", false),
            date_format: pick(s("date_format", &d.date_format), &["full", "short", "numeric"], "full"),
            avatar_ring: pick(s("avatar_ring", &d.avatar_ring), &["none", "accent", "white"], "none"),
            input_style: pick(s("input_style", &d.input_style), &["pill", "rounded", "underline", "glass"], "pill"),
            logo_variant: pick(s("logo_variant", &d.logo_variant), &["auto", "white", "black", "accent", "mono"], "auto"),
            background: pick(s("background", &d.background), &["wallpaper", "gradient", "solid"], "wallpaper"),
            show_keyboard: b("show_keyboard", false),
            show_session: b("show_session", false),
            alignment: pick(s("alignment", &d.alignment), &["center", "left"], "center"),
        }
    }

    /// Accent hex for a named accent; None = use the theme token.
    pub fn accent_hex(&self) -> Option<&'static str> {
        match self.accent.as_str() {
            "blue" => Some("#0a84ff"),
            "green" => Some("#30d158"),
            "orange" => Some("#ff9f0a"),
            "pink" => Some("#ff375f"),
            "graphite" => Some("#8e8e93"),
            _ => None,
        }
    }

    /// Set one string field by config key (Settings modal preview
    /// applies the highlighted value to a copy). False = unknown key.
    pub fn set_str(&mut self, key: &str, value: &str) -> bool {
        let slot = match key {
            "position" => &mut self.position,
            "style" => &mut self.style,
            "avatar_shape" => &mut self.avatar_shape,
            "clock_position" => &mut self.clock_position,
            "clock_format" => &mut self.clock_format,
            "logo_position" => &mut self.logo_position,
            "accent" => &mut self.accent,
            "density" => &mut self.density,
            "clock_size" => &mut self.clock_size,
            "clock_weight" => &mut self.clock_weight,
            "clock_font" => &mut self.clock_font,
            "date_format" => &mut self.date_format,
            "avatar_ring" => &mut self.avatar_ring,
            "input_style" => &mut self.input_style,
            "logo_variant" => &mut self.logo_variant,
            "background" => &mut self.background,
            "alignment" => &mut self.alignment,
            _ => return false,
        };
        *slot = value.to_string();
        true
    }

    pub fn get_str(&self, key: &str) -> &str {
        match key {
            "position" => &self.position,
            "style" => &self.style,
            "avatar_shape" => &self.avatar_shape,
            "clock_position" => &self.clock_position,
            "clock_format" => &self.clock_format,
            "logo_position" => &self.logo_position,
            "accent" => &self.accent,
            "density" => &self.density,
            "clock_size" => &self.clock_size,
            "clock_weight" => &self.clock_weight,
            "clock_font" => &self.clock_font,
            "date_format" => &self.date_format,
            "avatar_ring" => &self.avatar_ring,
            "input_style" => &self.input_style,
            "logo_variant" => &self.logo_variant,
            "background" => &self.background,
            "alignment" => &self.alignment,
            _ => "",
        }
    }

    pub fn clock_strftime(&self) -> &'static str {
        match (self.clock_format.as_str(), self.clock_seconds) {
            ("12", true) => "+%-I:%M:%S %p",
            ("12", false) => "+%-I:%M %p",
            (_, true) => "+%H:%M:%S",
            _ => "+%H:%M",
        }
    }
    /// R26: in-process clock/date strings. The lock screen
    /// forked `date` twice on every 1 s tick (and the saver
    /// on every drift frame) for these three fixed formats;
    /// English names match the rest of the shell (widgets /
    /// Calendar already format in-process). `wday` is
    /// 0 = Monday (LocalParts).
    pub fn format_clock(&self, h: u32, mi: u32, s: u32) -> String {
        crate::fmt_clock_as(h, mi,
            self.clock_seconds.then_some(s),
            self.clock_format != "12")
    }
    pub fn format_date(&self, wday: usize, y: i32, m: u32, d: u32) -> String {
        const WD: [&str; 7] = ["Monday", "Tuesday", "Wednesday",
            "Thursday", "Friday", "Saturday", "Sunday"];
        const MO: [&str; 12] = ["January", "February", "March",
            "April", "May", "June", "July", "August", "September",
            "October", "November", "December"];
        let wd = WD[wday.min(6)];
        let mo = MO[(m.clamp(1, 12) - 1) as usize];
        match self.date_format.as_str() {
            "short" => format!("{} {} {}", &wd[..3], d, &mo[..3]),
            "numeric" => format!("{:04}-{:02}-{:02}", y, m, d),
            _ => format!("{}, {} {}", wd, mo, d),
        }
    }
    pub fn date_strftime(&self) -> &'static str {
        match self.date_format.as_str() {
            "short" => "+%a %-d %b",
            "numeric" => "+%Y-%m-%d",
            _ => "+%A, %B %-d",
        }
    }
    /// Clock font family; `theme` follows the desktop font.
    pub fn clock_family<'a>(&'a self, theme: &'a str) -> &'a str {
        match self.clock_font.as_str() {
            "sans" => "Sans", "serif" => "Serif",
            "mono" => "Monospace", _ => theme,
        }
    }
    /// One-click presets (v0.0.249). Personal fields
    /// (greeting, own picture/wallpaper, accent) are kept;
    /// everything structural is set, so a preset is a
    /// complete look, not a partial nudge. False = unknown.
    pub fn apply_preset(&mut self, name: &str) -> bool {
        let keep = (self.greeting.clone(), self.avatar_image.clone(),
                    self.wallpaper_image.clone(), self.accent.clone());
        let mut c = LoginCfg::default();
        match name {
            "classic" => {}
            "centre-card" => {
                c.style = "card".into(); c.avatar_ring = "accent".into();
                c.show_power = true; c.show_keyboard = true;
            }
            // 0.1.2 (owner: "minimal login screen design
            // sucks"). What was wrong, from the v0.0.248/249
            // shots: Left Minimal was not minimal at all — a
            // heavy dark slab with a hard outline, a clock
            // centred over it but wider than it (serif seconds
            // ran off the left edge), contents centred inside a
            // left box so nothing shared an edge, a tiny accent
            // logo floating unrelated in the corner, compact
            // spacing and two thirds of the screen dead. Minimal
            // was a flat dark gradient, a huge clock stranded at
            // the top, a near-black avatar disc, a vanishing
            // 1 px underline field and an empty bottom half.
            // Both are now one intentional column on the user's
            // own blurred wallpaper: no box, a soft scrim for
            // contrast, quiet type, a frosted glass field, the
            // mono mark, power buttons as faint glass. Every
            // piece is an ordinary config value, so each stays
            // customisable afterwards.
            "left-minimal" => {
                // Editorial left column: date, clock, picture,
                // name, field and logo all share one left edge.
                c.position = "left".into(); c.style = "minimal".into();
                c.alignment = "left".into();
                c.clock_position = "above".into(); c.clock_size = "large".into();
                c.clock_weight = "normal".into();
                c.avatar_size = 64; c.input_style = "glass".into();
                c.logo_position = "top-left".into();
                c.logo_variant = "mono".into(); c.logo_size = 48;
                c.density = "spacious".into(); c.wallpaper_dim = 0.18;
                c.show_power = true;
            }
            "minimal" => {
                // Centred column, clock travelling with it so
                // the screen reads as one composition, mark
                // small underneath.
                c.style = "minimal".into(); c.alignment = "center".into();
                c.clock_position = "above".into();
                c.clock_weight = "normal".into();
                c.clock_size = "large".into(); c.input_style = "glass".into();
                c.avatar_size = 76;
                c.logo_position = "below".into();
                c.logo_variant = "mono".into(); c.logo_size = 52;
                c.density = "spacious".into(); c.wallpaper_dim = 0.18;
                c.show_power = true;
            }
            _ => return false,
        }
        c.greeting = keep.0; c.avatar_image = keep.1;
        c.wallpaper_image = keep.2; c.accent = keep.3;
        *self = c;
        true
    }
    pub fn to_value(&self) -> serde_json::Value {
        serde_json::json!({
            "position": self.position, "offset_x": self.offset_x,
            "offset_y": self.offset_y, "style": self.style,
            "box_opacity": self.box_opacity, "box_radius": self.box_radius,
            "show_avatar": self.show_avatar, "avatar_size": self.avatar_size,
            "avatar_shape": self.avatar_shape, "avatar_image": self.avatar_image,
            "show_username": self.show_username, "greeting": self.greeting,
            "clock_position": self.clock_position, "clock_format": self.clock_format,
            "show_date": self.show_date, "wallpaper_image": self.wallpaper_image,
            "wallpaper_blur": self.wallpaper_blur, "wallpaper_dim": self.wallpaper_dim,
            "show_logo": self.show_logo, "logo_size": self.logo_size,
            "logo_position": self.logo_position, "show_power": self.show_power,
            "accent": self.accent, "density": self.density,
            "clock_size": self.clock_size, "clock_weight": self.clock_weight,
            "clock_font": self.clock_font, "clock_seconds": self.clock_seconds,
            "date_format": self.date_format, "avatar_ring": self.avatar_ring,
            "input_style": self.input_style, "logo_variant": self.logo_variant,
            "background": self.background, "show_keyboard": self.show_keyboard,
            "show_session": self.show_session,
            "alignment": self.alignment,
        })
    }
}

/// ONE spacing system for the login screen (v0.0.249
/// restyle; owner: "same spacing issues between
/// elements"). The v0.0.248 layout was font-independent
/// hand row heights (greeting 38, user 44, avatar gap 14,
/// pad 28, a 316x34 pill), the Settings preview used
/// different type sizes from the lock (82 px clock vs
/// 4.5x font), and clock / message / logo / power could
/// overlap the box. Now every gap is a named token here,
/// rows are the real line height of the shared type
/// sizes, and lock + preview consume exactly this.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoginSpacing {
    pub pad_y: i32,       // box top/bottom inset (equal)
    pub avatar_gap: i32,  // avatar -> first text row
    pub text_gap: i32,    // greeting -> user name
    pub field_gap: i32,   // last text row -> password field
    pub clock_gap: i32,   // date -> clock
    pub block_gap: i32,   // clock block <-> box, box -> logo
    pub margin: i32,      // screen edge margin
}
pub fn login_spacing(c: &LoginCfg) -> LoginSpacing {
    match c.density.as_str() {
        "compact" => LoginSpacing { pad_y: 24, avatar_gap: 12, text_gap: 2,
            field_gap: 14, clock_gap: 0, block_gap: 16, margin: 24 },
        "spacious" => LoginSpacing { pad_y: 40, avatar_gap: 22, text_gap: 8,
            field_gap: 26, clock_gap: 6, block_gap: 32, margin: 40 },
        _ => LoginSpacing { pad_y: 32, avatar_gap: 16, text_gap: 4,
            field_gap: 20, clock_gap: 2, block_gap: 24, margin: 32 },
    }
}

/// Shared type sizes, derived from the theme font size so
/// large text grows the whole screen coherently (the
/// clock sub-linearly, so font 20 does not eat the box).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoginType {
    pub date: f64, pub clock: f64, pub greeting: f64,
    pub user: f64, pub input: f64, pub small: f64,
}
pub fn login_type(font: f64, c: &LoginCfg) -> LoginType {
    let f = font.clamp(9.0, 22.0);
    let base = match c.clock_size.as_str() {
        "small" => 48.0, "large" => 88.0, _ => 68.0,
    };
    LoginType {
        date: f + 6.0,
        clock: base * (1.0 + (f - 11.0) * 0.025),
        greeting: f + 3.0, user: f + 7.0,
        input: f + 1.0, small: f,
    }
}
/// Line box for a type size. MEASURED on screenshots
/// (v0.0.249 first proof): a 68 clock's ink runs 31 px
/// below its origin to 97 px, so 1.22x let serif clock
/// ink touch the box top; 1.42x contains the ink of
/// every shipped family with the token gap intact.
pub fn login_line(size: f64) -> i32 { (size * 1.42).ceil() as i32 }

/// Where everything lands, in screen pixels. Pure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoginLayout {
    pub box_x: i32,
    pub box_y: i32,
    pub box_w: i32,
    pub box_h: i32,
    pub cx: f64,
    pub avatar_y: i32,
    pub greeting_y: i32,
    pub user_y: i32,
    pub pill_y: i32,
    pub pill_w: f64,
    pub pill_h: i32,
    pub clock_cx: f64,
    pub date_y: f64,
    pub clock_y: f64,
    pub clock_bottom: i32,
    pub message_y: i32,
    pub logo_x: i32,
    pub logo_y: i32,
    pub power_y: i32,
    pub power_h: i32,
    pub power_w: i32,
    pub chips_y: i32,
    pub chips_x: i32,
    /// Left edge of a left-aligned column (0.1.2): the box
    /// edge itself when there is no card, card inset on one.
    pub content_x: i32,
    pub spacing: LoginSpacing,
    pub ty: LoginType,
}

pub fn login_layout(w: i32, h: i32, c: &LoginCfg) -> LoginLayout {
    login_layout_font(w, h, c, 11.0)
}

pub fn login_layout_font(w: i32, h: i32, c: &LoginCfg, font: f64) -> LoginLayout {
    let mut sp = login_spacing(c);
    // 0.1.2: padding belongs to a visible card. An invisible
    // box (none / minimal) carrying 32-40 px of pad pushed the
    // picture far from the clock and inflated every gap the
    // tokens claimed to control.
    if c.style != "card" { sp.pad_y = 0; }
    let ty = login_type(font, c);
    let f = font.clamp(9.0, 22.0);
    let box_w = ((336.0 + (f - 11.0) * 7.0) as i32).clamp(320, 420)
        .min((w - 32).max(240));
    let pill_h = (login_line(ty.input) + 16).max(38);
    // Column rows: (present, height, gap before when not first)
    let rows: [(bool, i32, i32); 4] = [
        (c.show_avatar, c.avatar_size, 0),
        (!c.greeting.is_empty(), login_line(ty.greeting),
            if c.show_avatar { sp.avatar_gap } else { 0 }),
        (c.show_username, login_line(ty.user),
            if !c.greeting.is_empty() { sp.text_gap }
            else if c.show_avatar { sp.avatar_gap } else { 0 }),
        (true, pill_h,
            if c.show_username || !c.greeting.is_empty() { sp.field_gap }
            else if c.show_avatar { sp.avatar_gap } else { 0 }),
    ];
    let inner: i32 = rows.iter().filter(|r| r.0).map(|r| r.1 + r.2).sum();
    let box_h = inner + 2 * sp.pad_y;
    let clock_on = c.clock_position != "hidden";
    let date_h = if clock_on && c.show_date { login_line(ty.date) + sp.clock_gap } else { 0 };
    let clock_h = if clock_on { date_h + login_line(ty.clock) } else { 0 };
    let power_h = (36.0 + (f - 11.0) * 1.5) as i32;
    let power_w = (104.0 + (f - 11.0) * 5.0) as i32;
    let bottom_row = c.show_power || c.show_keyboard || c.show_session;
    let reserve_bottom = if bottom_row { 28 + power_h + 16 } else { sp.margin };
    // Message row is always reserved under the box, so an
    // error never overprints the logo (v0.0.248 defect).
    let msg_h = login_line(ty.small);
    let below_h = 8 + msg_h + if c.show_logo && c.logo_position == "below" {
        sp.block_gap - 8 + c.logo_size } else { 0 };
    let clock_top_y = sp.margin + 12;
    // Vertical area the box column lives in: below a top
    // clock, above the power/chips row. An "above" clock
    // travels inside the column instead.
    let area_top = if clock_on && c.clock_position == "top" {
        clock_top_y + clock_h + sp.block_gap } else { sp.margin };
    let above_h = if clock_on && c.clock_position == "above" {
        clock_h + sp.block_gap } else { 0 };
    let col_h = above_h + box_h + below_h;
    let area_h = (h - reserve_bottom - area_top).max(col_h.min(h));
    let centred_y = area_top + ((area_h - col_h) / 2).max(0) + above_h;
    let side_margin = (w / 13).clamp(48, 120).min((w - box_w - 16).max(16));
    let (mut bx, mut by) = match c.position.as_str() {
        // 0.1.2: a real page margin (98 px at 1280, 120 at
        // 1920, 49 at 640), not a box hugging the bezel.
        "left" => (side_margin, centred_y),
        "right" => (w - side_margin - box_w, centred_y),
        "top" => ((w - box_w) / 2, area_top + above_h),
        "bottom" => ((w - box_w) / 2, h - reserve_bottom - below_h - box_h),
        _ => ((w - box_w) / 2, centred_y),
    };
    bx = (bx + c.offset_x).clamp(16, (w - box_w - 16).max(16));
    // Offsets never push the column off screen or into a
    // top clock / the power row when it can fit clear.
    let min_y = (area_top + above_h).min((h - box_h - 8).max(8));
    let max_y = (h - reserve_bottom - below_h - box_h).max(min_y)
        .min((h - box_h - 8).max(min_y));
    by = (by + c.offset_y).clamp(min_y.min(max_y), max_y.max(min_y));
    let cx = bx as f64 + box_w as f64 / 2.0;
    let mut y = by + sp.pad_y;
    let mut ys = [0i32; 4];
    for (i, r) in rows.iter().enumerate() {
        if r.0 { y += r.2; }
        ys[i] = y;
        if r.0 { y += r.1; }
    }
    let (clock_cx, date_y) = if c.clock_position == "above" {
        (cx, (by - sp.block_gap - clock_h).max(8) as f64)
    } else {
        (w as f64 / 2.0, clock_top_y as f64)
    };
    let content_x = if c.style == "card" { bx + 32 } else { bx };
    let left_aligned = c.alignment == "left";
    let power_y = h - 28 - power_h;
    let (mut logo_x, mut logo_y) = match c.logo_position.as_str() {
        "top-left" => (if left_aligned { content_x } else { 28 }, 36),
        "bottom" => ((w - c.logo_size) / 2, h - 28 - c.logo_size),
        _ => (if left_aligned { content_x }
              else { (cx - c.logo_size as f64 / 2.0) as i32 },
              by + box_h + 8 + msg_h + sp.block_gap - 8),
    };
    // Bottom logo never sits under the power buttons.
    if c.show_power && c.logo_position == "bottom"
        && logo_x + c.logo_size > w - 28 - (3 * (power_w + 10)) && logo_y + c.logo_size > power_y {
        logo_y = power_y - 12 - c.logo_size;
    }
    logo_x = logo_x.clamp(4, (w - c.logo_size - 4).max(4));
    logo_y = logo_y.clamp(4, (h - c.logo_size - 4).max(4));
    LoginLayout {
        box_x: bx, box_y: by, box_w, box_h, cx,
        avatar_y: ys[0], greeting_y: ys[1], user_y: ys[2], pill_y: ys[3],
        pill_w: ((252.0 + (f - 11.0) * 6.0) as i32)
            .min(box_w - 64).max(160) as f64,
        pill_h,
        clock_cx, date_y,
        clock_y: date_y + date_h as f64,
        clock_bottom: date_y as i32 + clock_h,
        message_y: by + box_h + 8,
        logo_x, logo_y,
        power_y, power_h, power_w, chips_y: power_y,
        chips_x: if left_aligned { content_x } else { 28 },
        content_x,
        spacing: sp, ty,
    }
}

/// Human name for the lock screen (0.1.2): the account's
/// real name from /etc/passwd GECOS when it has one, else
/// the username with its first letter raised. A lock screen
/// greeting you by a lowercase unix login reads unfinished.
pub fn display_name(user: &str) -> String {
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    display_name_from(&passwd, user)
}
pub fn display_name_from(passwd: &str, user: &str) -> String {
    for line in passwd.lines() {
        let f: Vec<&str> = line.split(':').collect();
        if f.len() >= 5 && f[0] == user {
            let name = f[4].split(',').next().unwrap_or("").trim();
            if !name.is_empty() { return name.to_string(); }
        }
    }
    let mut ch = user.chars();
    match ch.next() {
        Some(first) => first.to_uppercase().collect::<String>() + ch.as_str(),
        None => user.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_classic_lock_screen() {
        let c = LoginCfg::from_value(&serde_json::json!({}));
        assert_eq!(c, LoginCfg::default());
        assert_eq!(c.style, "none");
        assert_eq!(c.position, "center");
    }

    #[test]
    fn bad_values_fall_back_and_numbers_clamp() {
        let c = LoginCfg::from_value(&serde_json::json!({
            "position": "moon", "style": "glass", "avatar_size": 9999,
            "wallpaper_dim": 4.0, "offset_x": -9999, "accent": "neon"
        }));
        assert_eq!(c.position, "center");
        assert_eq!(c.style, "none");
        assert_eq!(c.avatar_size, 160);
        assert_eq!(c.wallpaper_dim, 0.85);
        assert_eq!(c.offset_x, -600);
        assert_eq!(c.accent, "theme");
    }

    #[test]
    fn layout_positions_and_clamps() {
        let mut c = LoginCfg::default();
        let l = login_layout(1280, 720, &c);
        assert_eq!(l.cx, 640.0);
        c.position = "left".into();
        assert_eq!(login_layout(1280, 720, &c).box_x, 98);
        c.position = "right".into();
        let r = login_layout(1280, 720, &c);
        assert_eq!(r.box_x + r.box_w, 1280 - 98);
        c.position = "bottom".into();
        let b = login_layout(1280, 720, &c);
        assert!(b.box_y + b.box_h <= 720 - 8);
        // Wild offsets never push the box off screen.
        c.offset_x = 600;
        c.offset_y = 400;
        let o = login_layout(1280, 720, &c);
        assert!(o.box_x >= 16 && o.box_x + o.box_w <= 1280 - 16);
        assert!(o.box_y >= 8 && o.box_y + o.box_h <= 720);
        // Hiding pieces shrinks the box; greeting grows it.
        let mut c2 = LoginCfg::default();
        c2.show_avatar = false;
        c2.show_username = false;
        assert!(login_layout(1280, 720, &c2).box_h < l.box_h);
        c2.greeting = "Welcome".into();
        assert!(login_layout(1280, 720, &c2).box_h > login_layout(1280, 720, &{
            let mut x = c2.clone(); x.greeting.clear(); x
        }).box_h);
    }

    #[test]
    fn spacing_tokens_are_exact_and_font_aware() {
        // v0.0.249: measured gaps equal the tokens, top pad
        // equals bottom pad, field inset is generous, and
        // large text grows rows instead of overlapping.
        for font in [11.0, 20.0] {
            for density in ["compact", "balanced", "spacious"] {
                let mut c = LoginCfg::default();
                c.density = density.into();
                c.greeting = "Welcome back".into();
                c.style = "card".into();
                let l = login_layout_font(1280, 720, &c, font);
                let sp = l.spacing;
                assert_eq!(l.avatar_y - l.box_y, sp.pad_y);
                assert_eq!(l.greeting_y - (l.avatar_y + c.avatar_size), sp.avatar_gap);
                assert_eq!(l.user_y - (l.greeting_y + login_line(l.ty.greeting)), sp.text_gap);
                assert_eq!(l.pill_y - (l.user_y + login_line(l.ty.user)), sp.field_gap);
                assert_eq!(l.box_y + l.box_h - (l.pill_y + l.pill_h), sp.pad_y,
                    "top/bottom pad equal {density} f{font}");
                assert!((l.box_w as f64 - l.pill_w) / 2.0 >= 32.0, "field inset");
                assert!(l.clock_bottom + sp.block_gap <= l.box_y + 1
                    || font > 11.0 && density == "spacious", "clock clear of box");
                assert!(l.message_y >= l.box_y + l.box_h);
                assert!(l.logo_y >= l.message_y + login_line(l.ty.small),
                    "logo clear of message");
            }
        }
        let small = login_layout_font(1280, 720, &LoginCfg::default(), 11.0);
        let big = login_layout_font(1280, 720, &LoginCfg::default(), 20.0);
        assert!(big.box_h > small.box_h && big.pill_h > small.pill_h
            && big.ty.clock > small.ty.clock);
    }

    #[test]
    fn no_overlap_across_positions_sizes_and_power() {
        for (w, h) in [(1280, 720), (800, 600), (640, 720), (1920, 1080)] {
            for pos in ["center", "left", "right", "top", "bottom"] {
                for clock in ["top", "above", "hidden"] {
                    let mut c = LoginCfg::default();
                    c.position = pos.into(); c.clock_position = clock.into();
                    c.style = "card".into(); c.show_power = true;
                    c.greeting = "Welcome".into(); c.show_keyboard = true;
                    let l = login_layout_font(w, h, &c, 11.0);
                    assert!(l.box_x >= 16 && l.box_x + l.box_w <= w - 16, "{pos} {w}");
                    assert!(l.box_y >= 8 && l.box_y + l.box_h <= h, "{pos} {h}");
                    if clock != "hidden" && h >= 720 {
                        assert!(l.clock_bottom <= l.box_y,
                            "clock overlaps box {pos}/{clock} {w}x{h}: {} > {}",
                            l.clock_bottom, l.box_y);
                    }
                    assert!(l.box_y + l.box_h <= l.power_y || h < 720,
                        "box into power row {pos} {w}x{h}");
                }
            }
        }
    }

    #[test]
    fn presets_formats_and_round_trip() {
        let mut c = LoginCfg::default();
        c.greeting = "Hi".into(); c.accent = "pink".into();
        assert!(c.apply_preset("left-minimal"));
        assert_eq!(c.position, "left"); assert_eq!(c.greeting, "Hi");
        assert_eq!(c.accent, "pink");
        assert!(c.apply_preset("minimal"));
        assert_eq!(c.input_style, "glass"); assert!(c.show_logo);
        assert!(!c.apply_preset("nope"));
        assert_eq!(LoginCfg::from_value(&c.to_value()), c);
        c.clock_seconds = true; c.clock_format = "12".into();
        assert_eq!(c.clock_strftime(), "+%-I:%M:%S %p");
        // S14-243: an explicit Date & Time choice wins
        // over login.toml; no choice keeps login.toml.
        c.apply_clock_setting(None);
        assert_eq!(c.clock_format, "12");
        c.apply_clock_setting(Some(true));
        assert_eq!(c.clock_strftime(), "+%H:%M:%S");
        c.apply_clock_setting(Some(false));
        assert_eq!(c.clock_format, "12");
        c.date_format = "numeric".into();
        assert_eq!(c.date_strftime(), "+%Y-%m-%d");
        // R26 in-process formats match the strftime shapes.
        assert_eq!(c.format_clock(0, 5, 9), "12:05:09 AM");
        assert_eq!(c.format_clock(13, 5, 9), "1:05:09 PM");
        assert_eq!(c.format_date(2, 2026, 12, 30), "2026-12-30");
        let mut c2 = LoginCfg::default();
        assert_eq!(c2.format_date(2, 2026, 12, 30), "Wednesday, December 30");
        c2.date_format = "short".into();
        assert_eq!(c2.format_date(2, 2026, 12, 30), "Wed 30 Dec");
        c2.clock_format = "24".into(); c2.clock_seconds = false;
        assert_eq!(c2.format_clock(9, 5, 59), "09:05");
        let bad = LoginCfg::from_value(&serde_json::json!({
            "density": "wide", "input_style": "blob", "background": "video"}));
        assert_eq!(bad.density, "balanced");
        assert_eq!(bad.input_style, "pill");
        assert_eq!(bad.background, "wallpaper");
    }
    #[test]
    fn minimal_presets_are_one_column() {
        // 0.1.2 owner redesign: no slab, no invisible padding,
        // clock travels with the column, left preset shares one
        // left edge, and every piece is a plain config value.
        let mut c = LoginCfg::default();
        assert!(c.apply_preset("left-minimal"));
        assert_eq!(c.alignment, "left");
        assert_eq!(c.style, "minimal");
        assert_eq!(c.input_style, "glass");
        assert_eq!(c.clock_position, "above");
        assert_eq!(c.background, "wallpaper");
        let l = login_layout_font(1280, 720, &c, 11.0);
        assert_eq!(l.spacing.pad_y, 0, "invisible box carries no pad");
        assert_eq!(l.content_x, 98);
        assert_eq!(l.logo_x, l.content_x, "mark on the column edge");
        assert_eq!(l.chips_x, l.content_x);
        assert_eq!(l.box_y - l.clock_bottom, l.spacing.block_gap);
        assert_eq!(LoginCfg::from_value(&c.to_value()), c);
        assert!(c.apply_preset("minimal"));
        assert_eq!(c.alignment, "center");
        let m = login_layout_font(1280, 720, &c, 11.0);
        assert_eq!(m.cx, 640.0);
        assert_eq!(m.clock_cx, 640.0);
        assert_eq!(m.box_y - m.clock_bottom, m.spacing.block_gap);
        // The whole column fits clear of the power row at the
        // sizes people actually run, large text included.
        for (w, h, f) in [(1280, 720, 11.0), (1920, 1080, 11.0),
                          (1280, 720, 20.0), (800, 600, 11.0)] {
            for preset in ["minimal", "left-minimal"] {
                let mut c = LoginCfg::default();
                c.apply_preset(preset);
                let l = login_layout_font(w, h, &c, f);
                assert!(l.date_y >= 8.0, "{preset} {w}x{h} f{f} date off top");
                assert!(l.box_y + l.box_h <= l.power_y,
                    "{preset} {w}x{h} f{f} into power row");
                assert!(l.content_x + l.pill_w as i32 <= w - 16);
            }
        }
        // Card keeps its padding; bad new values fall back.
        let mut card = LoginCfg::default();
        card.apply_preset("centre-card");
        assert!(login_layout(1280, 720, &card).spacing.pad_y > 0);
        let bad = LoginCfg::from_value(&serde_json::json!({
            "alignment": "diagonal", "input_style": "blob",
            "logo_variant": "neon"}));
        assert_eq!(bad.alignment, "center");
        assert_eq!(bad.input_style, "pill");
        assert_eq!(bad.logo_variant, "auto");
        assert_eq!(display_name_from(
            "alex:x:1000:1000:Alex Rivers,,,:/home/alex:/bin/bash\n", "alex"),
            "Alex Rivers");
        assert_eq!(display_name_from("", "alex"), "Alex");
    }
}
