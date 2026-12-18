// SPDX-License-Identifier: GPL-3.0-or-later
//! Proof strip for the live Calendar icon: the real IconCache
//! neighbours either side of Calendar, at magnified-Dock /
//! Markpad / Dock / Moonlight-search sizes, on light and dark
//! cards. Run from the repo root (dev icon roots), e.g.
//!   MARKHOR_CALENDAR_ICON_DATE=2027-01-01 \
//!     target/debug/examples/calendar_icon_strip out.png
//! No date env = today. Prints the painted date.

use markhor_render::{draw_text, fill_rounded, new_surface, set, IconCache, Weight};
use markhor_theme::Rgba;

fn main() {
    let out = std::env::args().nth(1).unwrap_or_else(|| "calendar-icon-strip.png".into());
    let apps = [
        ("markhor-files", "Minder"),
        ("markhor-notes", "Notes"),
        ("markhor-calendar", "Calendar"),
        ("markhor-weather", "Weather"),
        ("markhor-photos", "Photos"),
        ("markhor-settings", "Settings"),
    ];
    let sizes = [96.0f64, 60.0, 48.0, 34.0];
    let (w, h) = (820, 470);
    let mut surf = new_surface(w, h);
    {
        let ctx = cairo::Context::new(&surf).unwrap();
        set(&ctx, Rgba(0.62, 0.68, 0.78, 1.0));
        ctx.rectangle(0.0, 0.0, w as f64, h as f64);
        let _ = ctx.fill();
        let mut icons = IconCache::new("WhiteSur");
        let mut y = 24.0;
        for (i, size) in sizes.iter().enumerate() {
            // Alternate light / dark card so the white tile is
            // judged on both Dock modes.
            let dark = i % 2 == 1;
            let card_h = size + 24.0;
            fill_rounded(
                &ctx,
                90.0,
                y,
                (w - 130) as f64,
                card_h,
                18.0,
                if dark { Rgba(0.16, 0.16, 0.18, 1.0) } else { Rgba(0.94, 0.94, 0.96, 1.0) },
            );
            draw_text(&ctx, 24.0, y + card_h / 2.0 - 8.0, "Inter", 12.0, Weight::Semibold,
                      Rgba(1.0, 1.0, 1.0, 1.0), &format!("{}px", *size as i32));
            let gap = ((w - 130) as f64 - size * apps.len() as f64) / (apps.len() + 1) as f64;
            let mut x = 90.0 + gap;
            for (icon, label) in apps {
                icons.draw_icon_app(&ctx, icon, label, "", x, y + 12.0, *size);
                x += size + gap;
            }
            y += card_h + 16.0;
        }
    }
    surf.flush();
    let (y, m, d) = markhor_render::calendar_icon_date();
    println!("CALENDAR_ICON_STRIP date={y:04}-{m:02}-{d:02} out={out}");
    // BGRA -> RGBA PNG through the png crate (no cairo png feature).
    let stride = surf.stride() as usize;
    let data = surf.data().unwrap();
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for row in 0..h as usize {
        for px in 0..w as usize {
            let o = row * stride + px * 4;
            rgba.extend_from_slice(&[data[o + 2], data[o + 1], data[o], data[o + 3]]);
        }
    }
    let file = std::fs::File::create(&out).unwrap();
    let mut enc = png::Encoder::new(file, w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&rgba).unwrap();
}
