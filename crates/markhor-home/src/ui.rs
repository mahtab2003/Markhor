// SPDX-License-Identifier: GPL-3.0-or-later
//! Small shared-design UI helpers (duplicated per new
//! crate, which must each build standalone): vector
//! toolbar icons — icons, not labelled buttons, per the
//! macOS toolbar idiom — plus form-row geometry that
//! cannot overflow its pane.

use markhor_appkit::Hits;
use markhor_theme::{Metrics, Rgba, Theme};

#[derive(Clone, Copy, PartialEq)]
#[allow(dead_code)] // shared icon set; each app uses a subset
pub enum Icon {
    Plus,
    Trash,
    Copy,
    Eye,
    EyeOff,
    Lock,
    Key,
    Refresh,
    Download,
    Upload,
    Check,
    Cross,
    Pencil,
    ChevronR,
    Star,
    Home,
    Bulb,
    Play,
    Clock,
    Ticket,
    Card,
    Thermometer,
    Sensor,
    Switch,
    Fan,
    Shield,
    Minus,
    Search,
    Bell,
    Room,
}

fn line(ctx: &cairo::Context, x1: f64, y1: f64, x2: f64, y2: f64) {
    ctx.new_path();
    ctx.move_to(x1, y1);
    ctx.line_to(x2, y2);
    let _ = ctx.stroke();
}

/// Draw `icon` centred in a `s`×`s` box at (x,y).
pub fn draw_icon(ctx: &cairo::Context, icon: Icon, x: f64, y: f64, s: f64, ink: Rgba) {
    markhor_render::set(ctx, ink);
    ctx.set_line_width((s * 0.09).max(1.3));
    ctx.set_line_cap(cairo::LineCap::Round);
    ctx.set_line_join(cairo::LineJoin::Round);
    let (cx, cy) = (x + s / 2.0, y + s / 2.0);
    let r = s * 0.32;
    match icon {
        Icon::Plus => {
            line(ctx, cx - r, cy, cx + r, cy);
            line(ctx, cx, cy - r, cx, cy + r);
        }
        Icon::Minus => line(ctx, cx - r, cy, cx + r, cy),
        Icon::Cross => {
            line(ctx, cx - r * 0.8, cy - r * 0.8, cx + r * 0.8, cy + r * 0.8);
            line(ctx, cx + r * 0.8, cy - r * 0.8, cx - r * 0.8, cy + r * 0.8);
        }
        Icon::Check => {
            ctx.new_path();
            ctx.move_to(cx - r, cy);
            ctx.line_to(cx - r * 0.3, cy + r * 0.75);
            ctx.line_to(cx + r, cy - r * 0.8);
            let _ = ctx.stroke();
        }
        Icon::ChevronR => {
            ctx.new_path();
            ctx.move_to(cx - r * 0.45, cy - r);
            ctx.line_to(cx + r * 0.55, cy);
            ctx.line_to(cx - r * 0.45, cy + r);
            let _ = ctx.stroke();
        }
        Icon::Trash => {
            line(ctx, cx - r * 1.05, cy - r * 0.75, cx + r * 1.05, cy - r * 0.75);
            line(ctx, cx - r * 0.4, cy - r * 1.15, cx + r * 0.4, cy - r * 1.15);
            ctx.new_path();
            ctx.move_to(cx - r * 0.8, cy - r * 0.75);
            ctx.line_to(cx - r * 0.62, cy + r * 1.05);
            ctx.line_to(cx + r * 0.62, cy + r * 1.05);
            ctx.line_to(cx + r * 0.8, cy - r * 0.75);
            let _ = ctx.stroke();
            line(ctx, cx, cy - r * 0.25, cx, cy + r * 0.6);
        }
        Icon::Copy => {
            markhor_render::stroke_rounded(ctx, cx - r * 0.95, cy - r * 0.55, r * 1.35, r * 1.6, 2.5, ink, (s * 0.09).max(1.3));
            ctx.new_path();
            ctx.move_to(cx - r * 0.25, cy - r * 0.55);
            ctx.line_to(cx - r * 0.25, cy - r * 1.05);
            ctx.line_to(cx + r * 0.95, cy - r * 1.05);
            ctx.line_to(cx + r * 0.95, cy + r * 0.55);
            ctx.line_to(cx + r * 0.4, cy + r * 0.55);
            let _ = ctx.stroke();
        }
        Icon::Eye | Icon::EyeOff => {
            ctx.new_path();
            ctx.move_to(cx - r * 1.2, cy);
            ctx.curve_to(cx - r * 0.5, cy - r * 1.05, cx + r * 0.5, cy - r * 1.05, cx + r * 1.2, cy);
            ctx.curve_to(cx + r * 0.5, cy + r * 1.05, cx - r * 0.5, cy + r * 1.05, cx - r * 1.2, cy);
            let _ = ctx.stroke();
            ctx.new_path();
            ctx.arc(cx, cy, r * 0.38, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
            if icon == Icon::EyeOff {
                line(ctx, cx - r * 1.15, cy + r * 1.1, cx + r * 1.15, cy - r * 1.1);
            }
        }
        Icon::Lock => {
            markhor_render::stroke_rounded(ctx, cx - r * 0.9, cy - r * 0.15, r * 1.8, r * 1.35, 3.0, ink, (s * 0.09).max(1.3));
            ctx.new_path();
            ctx.arc(cx, cy - r * 0.15, r * 0.58, std::f64::consts::PI, std::f64::consts::TAU);
            let _ = ctx.stroke();
            ctx.new_path();
            ctx.arc(cx, cy + r * 0.5, r * 0.17, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
        }
        Icon::Key => {
            ctx.new_path();
            ctx.arc(cx - r * 0.45, cy + r * 0.45, r * 0.62, 0.0, std::f64::consts::TAU);
            let _ = ctx.stroke();
            line(ctx, cx - r * 0.02, cy + r * 0.02, cx + r * 1.05, cy - r * 1.05);
            line(ctx, cx + r * 0.62, cy - r * 0.62, cx + r * 1.05, cy - r * 0.25);
            line(ctx, cx + r * 0.3, cy - r * 0.3, cx + r * 0.68, cy + r * 0.05);
        }
        Icon::Refresh => {
            ctx.new_path();
            ctx.arc(cx, cy, r * 0.95, -0.5, std::f64::consts::TAU - 1.15);
            let _ = ctx.stroke();
            let (ax, ay) = (cx + r * 0.95 * (-0.5f64).cos(), cy + r * 0.95 * (-0.5f64).sin());
            ctx.new_path();
            ctx.move_to(ax - r * 0.55, ay - r * 0.05);
            ctx.line_to(ax + r * 0.12, ay - r * 0.12);
            ctx.line_to(ax - r * 0.05, ay + r * 0.6);
            let _ = ctx.stroke();
        }
        Icon::Download | Icon::Upload => {
            let down = icon == Icon::Download;
            let (y1, y2) = if down { (cy - r * 1.05, cy + r * 0.55) } else { (cy + r * 0.55, cy - r * 1.05) };
            line(ctx, cx, y1, cx, y2);
            let dir = if down { 1.0 } else { -1.0 };
            ctx.new_path();
            ctx.move_to(cx - r * 0.55, y2 - dir * r * 0.55);
            ctx.line_to(cx, y2);
            ctx.line_to(cx + r * 0.55, y2 - dir * r * 0.55);
            let _ = ctx.stroke();
            line(ctx, cx - r, cy + r * 1.05, cx + r, cy + r * 1.05);
        }
        Icon::Pencil => {
            ctx.new_path();
            ctx.move_to(cx - r, cy + r);
            ctx.line_to(cx - r * 0.75, cy + r * 0.25);
            ctx.line_to(cx + r * 0.55, cy - r * 1.05);
            ctx.line_to(cx + r * 1.05, cy - r * 0.55);
            ctx.line_to(cx - r * 0.25, cy + r * 0.75);
            ctx.close_path();
            let _ = ctx.stroke();
        }
        Icon::Star => {
            ctx.new_path();
            for i in 0..10 {
                let ang = -std::f64::consts::FRAC_PI_2 + i as f64 * std::f64::consts::PI / 5.0;
                let rad = if i % 2 == 0 { r * 1.15 } else { r * 0.5 };
                let (px, py) = (cx + rad * ang.cos(), cy + rad * ang.sin());
                if i == 0 { ctx.move_to(px, py); } else { ctx.line_to(px, py); }
            }
            ctx.close_path();
            let _ = ctx.fill();
        }
        Icon::Home | Icon::Room => {
            ctx.new_path();
            ctx.move_to(cx - r * 1.15, cy - r * 0.05);
            ctx.line_to(cx, cy - r * 1.1);
            ctx.line_to(cx + r * 1.15, cy - r * 0.05);
            let _ = ctx.stroke();
            ctx.new_path();
            ctx.move_to(cx - r * 0.8, cy - r * 0.35);
            ctx.line_to(cx - r * 0.8, cy + r * 1.05);
            ctx.line_to(cx + r * 0.8, cy + r * 1.05);
            ctx.line_to(cx + r * 0.8, cy - r * 0.35);
            let _ = ctx.stroke();
            if icon == Icon::Home {
                ctx.new_path();
                ctx.arc(cx, cy + r * 0.35, r * 0.22, 0.0, std::f64::consts::TAU);
                let _ = ctx.fill();
            }
        }
        Icon::Bulb => {
            ctx.new_path();
            ctx.arc(cx, cy - r * 0.25, r * 0.85, 0.0, std::f64::consts::TAU);
            let _ = ctx.stroke();
            line(ctx, cx - r * 0.35, cy + r * 0.85, cx + r * 0.35, cy + r * 0.85);
            line(ctx, cx - r * 0.28, cy + r * 1.15, cx + r * 0.28, cy + r * 1.15);
        }
        Icon::Play => {
            ctx.new_path();
            ctx.move_to(cx - r * 0.6, cy - r);
            ctx.line_to(cx + r * 0.95, cy);
            ctx.line_to(cx - r * 0.6, cy + r);
            ctx.close_path();
            let _ = ctx.fill();
        }
        Icon::Clock => {
            ctx.new_path();
            ctx.arc(cx, cy, r * 1.05, 0.0, std::f64::consts::TAU);
            let _ = ctx.stroke();
            line(ctx, cx, cy, cx, cy - r * 0.65);
            line(ctx, cx, cy, cx + r * 0.5, cy + r * 0.25);
        }
        Icon::Ticket => {
            markhor_render::stroke_rounded(ctx, cx - r * 1.25, cy - r * 0.75, r * 2.5, r * 1.5, 3.0, ink, (s * 0.09).max(1.3));
            line(ctx, cx + r * 0.45, cy - r * 0.75, cx + r * 0.45, cy + r * 0.75);
        }
        Icon::Card => {
            markhor_render::stroke_rounded(ctx, cx - r * 1.25, cy - r * 0.85, r * 2.5, r * 1.7, 3.0, ink, (s * 0.09).max(1.3));
            line(ctx, cx - r * 1.25, cy - r * 0.3, cx + r * 1.25, cy - r * 0.3);
        }
        Icon::Thermometer => {
            ctx.new_path();
            ctx.arc(cx, cy + r * 0.75, r * 0.5, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
            markhor_render::stroke_rounded(ctx, cx - r * 0.28, cy - r * 1.15, r * 0.56, r * 1.7, r * 0.28, ink, (s * 0.09).max(1.3));
        }
        Icon::Sensor => {
            ctx.new_path();
            ctx.arc(cx, cy, r * 0.28, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
            for rad in [0.7, 1.1] {
                ctx.new_path();
                ctx.arc(cx, cy, r * rad, -2.35, -0.79);
                let _ = ctx.stroke();
                ctx.new_path();
                ctx.arc(cx, cy, r * rad, 0.79, 2.35);
                let _ = ctx.stroke();
            }
        }
        Icon::Switch => {
            markhor_render::stroke_rounded(ctx, cx - r * 1.15, cy - r * 0.62, r * 2.3, r * 1.24, r * 0.62, ink, (s * 0.09).max(1.3));
            ctx.new_path();
            ctx.arc(cx + r * 0.55, cy, r * 0.42, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
        }
        Icon::Fan => {
            for i in 0..3 {
                let ang = i as f64 * std::f64::consts::TAU / 3.0 - 1.57;
                ctx.new_path();
                ctx.arc(cx + r * 0.55 * ang.cos(), cy + r * 0.55 * ang.sin(), r * 0.52, 0.0, std::f64::consts::TAU);
                let _ = ctx.stroke();
            }
            ctx.new_path();
            ctx.arc(cx, cy, r * 0.2, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
        }
        Icon::Shield => {
            ctx.new_path();
            ctx.move_to(cx, cy - r * 1.15);
            ctx.line_to(cx + r * 0.95, cy - r * 0.75);
            ctx.line_to(cx + r * 0.95, cy + r * 0.15);
            ctx.curve_to(cx + r * 0.95, cy + r * 0.8, cx + r * 0.45, cy + r * 1.05, cx, cy + r * 1.2);
            ctx.curve_to(cx - r * 0.45, cy + r * 1.05, cx - r * 0.95, cy + r * 0.8, cx - r * 0.95, cy + r * 0.15);
            ctx.line_to(cx - r * 0.95, cy - r * 0.75);
            ctx.close_path();
            let _ = ctx.stroke();
        }
        Icon::Search => markhor_appkit::draw_search_magnifier(ctx, cx - 1.0, cy - 1.0, r * 0.75, ink),
        Icon::Bell => {
            ctx.new_path();
            ctx.arc(cx, cy - r * 0.1, r * 0.8, std::f64::consts::PI, std::f64::consts::TAU);
            ctx.line_to(cx + r * 0.95, cy + r * 0.75);
            ctx.line_to(cx - r * 0.95, cy + r * 0.75);
            ctx.close_path();
            let _ = ctx.stroke();
            ctx.new_path();
            ctx.arc(cx, cy + r * 1.0, r * 0.22, 0.0, std::f64::consts::TAU);
            let _ = ctx.fill();
        }
    }
    ctx.new_path();
}

/// 30×30 icon toolbar button (hover wash, accent when
/// active, faded + inert when disabled). Returns width.
#[allow(clippy::too_many_arguments)]
pub fn icon_button(
    ctx: &cairo::Context,
    hits: &mut Hits,
    x: i32,
    y: i32,
    icon: Icon,
    action: &str,
    active: bool,
    disabled: bool,
    hovered: Option<&str>,
    m: &Metrics,
    t: &Theme,
) -> i32 {
    let s = 30;
    if active {
        let (fill, _) = t.colors.accent_pair();
        markhor_render::fill_rounded(ctx, x as f64, y as f64, s as f64, s as f64, m.control_radius, fill);
    } else if hovered == Some(action) && !disabled {
        markhor_render::fill_rounded(
            ctx, x as f64, y as f64, s as f64, s as f64, m.control_radius,
            t.colors.c(&t.colors.text).with_alpha(0.10),
        );
    }
    let mut ink = if active {
        t.colors.accent_pair().1
    } else {
        t.colors.c(&t.colors.text_secondary)
    };
    if disabled {
        ink = ink.with_alpha(m.disabled_alpha);
        hits.push_disabled(x, y, s, s, action);
    } else {
        hits.push(x, y, s, s, action);
    }
    draw_icon(ctx, icon, x as f64 + 5.0, y as f64 + 5.0, 20.0, ink);
    s
}

/// Initial-letter disc for list rows (macOS Contacts idiom).
#[allow(dead_code)] // shared helper; subset used per app
pub fn initial_disc(ctx: &cairo::Context, x: f64, y: f64, d: f64, label: &str, seed: usize, m: &Metrics) {
    const PALETTE: [&str; 6] = ["#0a84ff", "#bf5af2", "#ff9f0a", "#30d158", "#ff375f", "#64d2ff"];
    let col = Rgba::rgb(PALETTE[seed % PALETTE.len()]);
    ctx.new_path();
    ctx.arc(x + d / 2.0, y + d / 2.0, d / 2.0, 0.0, std::f64::consts::TAU);
    markhor_render::set(ctx, col);
    let _ = ctx.fill();
    let ch = label.chars().next().unwrap_or('?').to_uppercase().to_string();
    markhor_render::draw_text_box_vcenter(
        ctx, x, y, d, d, &m.font_family, d * 0.44,
        markhor_render::Weight::Semibold, Rgba::rgb("#ffffff"), &ch, true,
    );
}
