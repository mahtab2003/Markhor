// SPDX-License-Identifier: GPL-3.0-or-later
//! Login / lock screen customisation (v0.0.248, owner order).
//!
//! One config file, `~/.config/markhor/login.toml`, read by
//! markhor-lock (the screen Markhor actually owns) and written by
//! Settings -> Login Screen. Honest scope: Markhor has no
//! display-manager greeter of its own yet, so the LightDM greeter
//! shown before login is LightDM's; everything here applies to
//! the Markhor lock screen, and the Settings page says so.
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
        }
    }
}

impl LoginCfg {
    pub fn load() -> LoginCfg {
        Self::from_value(&crate::read_toml_json(&crate::config_file("login.toml")))
    }

    pub fn from_value(v: &serde_json::Value) -> LoginCfg {
        let d = LoginCfg::default();
        let s = |k: &str, dv: &str| v.get(k).and_then(|x| x.as_str()).unwrap_or(dv).to_string();
        let b = |k: &str, dv: bool| v.get(k).and_then(|x| x.as_bool()).unwrap_or(dv);
        let i = |k: &str, dv: i32| v.get(k).and_then(|x| x.as_i64()).map(|x| x as i32).unwrap_or(dv);
        let f = |k: &str, dv: f64| v.get(k).and_then(|x| x.as_f64()).unwrap_or(dv);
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
            _ => "",
        }
    }
}

/// Where everything lands, in screen pixels. Pure.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LoginLayout {
    pub box_x: i32,
    pub box_y: i32,
    pub box_w: i32,
    pub box_h: i32,
    /// Centre x of the box column.
    pub cx: f64,
    pub avatar_y: i32,
    pub greeting_y: i32,
    pub user_y: i32,
    pub pill_y: i32,
    pub pill_w: f64,
    pub clock_cx: f64,
    pub date_y: f64,
    pub clock_y: f64,
    pub logo_x: i32,
    pub logo_y: i32,
    pub power_y: i32,
}

pub fn login_layout(w: i32, h: i32, c: &LoginCfg) -> LoginLayout {
    let box_w = 380.min((w - 32).max(240));
    let pad = 28;
    // Row heights for the lock column (text ink + gap).
    let (greeting_h, user_h) = (38, 44);
    let mut inner = 0;
    if c.show_avatar { inner += c.avatar_size + 14; }
    if !c.greeting.is_empty() { inner += greeting_h; }
    if c.show_username { inner += user_h; }
    inner += 34; // password pill
    let box_h = inner + 2 * pad;
    let (mut bx, mut by) = match c.position.as_str() {
        "left" => (64, (h - box_h) / 2),
        "right" => (w - 64 - box_w, (h - box_h) / 2),
        "top" => ((w - box_w) / 2, 72),
        "bottom" => ((w - box_w) / 2, h - 72 - box_h),
        _ => ((w - box_w) / 2, (h - box_h) / 2 + 40),
    };
    bx = (bx + c.offset_x).clamp(8, (w - box_w - 8).max(8));
    by = (by + c.offset_y).clamp(8, (h - box_h - 8).max(8));
    let cx = bx as f64 + box_w as f64 / 2.0;
    let mut y = by + pad;
    let avatar_y = y;
    if c.show_avatar { y += c.avatar_size + 14; }
    let greeting_y = y;
    if !c.greeting.is_empty() { y += greeting_h; }
    let user_y = y;
    if c.show_username { y += user_h; }
    let pill_y = y;
    let (clock_cx, date_y) = match c.clock_position.as_str() {
        "above" => (cx, (by - 150).max(16) as f64),
        _ => (w as f64 / 2.0, 54.0),
    };
    let (logo_x, logo_y) = match c.logo_position.as_str() {
        "top-left" => (28, 28),
        "bottom" => ((w - c.logo_size) / 2, h - c.logo_size - 28),
        _ => ((cx - c.logo_size as f64 / 2.0) as i32, by + box_h + 24),
    };
    LoginLayout {
        box_x: bx,
        box_y: by,
        box_w,
        box_h,
        cx,
        avatar_y,
        greeting_y,
        user_y,
        pill_y,
        pill_w: (box_w - 64).clamp(200, 320) as f64,
        clock_cx,
        date_y,
        clock_y: date_y + if c.show_date { 34.0 } else { 0.0 },
        logo_x: logo_x.clamp(4, (w - c.logo_size - 4).max(4)),
        logo_y: logo_y.clamp(4, (h - c.logo_size - 4).max(4)),
        power_y: h - 64,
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
        assert_eq!(login_layout(1280, 720, &c).box_x, 64);
        c.position = "right".into();
        let r = login_layout(1280, 720, &c);
        assert_eq!(r.box_x + r.box_w, 1280 - 64);
        c.position = "bottom".into();
        let b = login_layout(1280, 720, &c);
        assert!(b.box_y + b.box_h <= 720 - 8);
        // Wild offsets never push the box off screen.
        c.offset_x = 600;
        c.offset_y = 400;
        let o = login_layout(1280, 720, &c);
        assert!(o.box_x >= 8 && o.box_x + o.box_w <= 1280 - 8);
        assert!(o.box_y >= 8 && o.box_y + o.box_h <= 720 - 8);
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
}
