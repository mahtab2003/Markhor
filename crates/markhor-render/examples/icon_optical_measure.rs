// SPDX-License-Identifier: GPL-3.0-or-later
//! Optical-size proof for foreign-app icons (owner r100 report:
//! "Chrome open, its icons far too big"). Draws each icon through
//! the real IconCache at a 200 px slot on transparency and
//! measures the painted bbox at three alpha thresholds: >8 (any
//! paint incl. soft shadow), >64, >160 (solid body). A full-bleed
//! foreign icon (Chrome circle) vs padded pack tiles shows up as
//! a solid-body fraction gap even when the >8 boxes match.
//!   target/debug/examples/icon_optical_measure [out.png]

use markhor_render::{new_surface, IconCache};

fn bbox(data: &[u8], stride: usize, w: i32, h: i32, thresh: u8) -> (i32, i32, i32, i32) {
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, -1, -1);
    for y in 0..h {
        for x in 0..w {
            if data[y as usize * stride + x as usize * 4 + 3] > thresh {
                x0 = x0.min(x); y0 = y0.min(y);
                x1 = x1.max(x); y1 = y1.max(y);
            }
        }
    }
    if x1 < 0 { (0, 0, 0, 0) } else { (x0, y0, x1 - x0 + 1, y1 - y0 + 1) }
}

fn main() {
    let out = std::env::args().nth(1);
    let apps = [
        ("google-chrome", "Chrome"),
        ("chromium", "Chromium"),
        ("firefox", "Firefox"),
        ("visual-studio-code", "VS Code"),
        ("markhor-files", "Minder"),
        ("markhor-settings", "Settings"),
        ("markhor-notes", "Notes"),
        ("markhor-calendar", "Calendar"),
        ("utilities-terminal", "Terminal"),
        ("preferences-system", "Prefs"),
        ("/tmp/fullbleed.png", "FullBleed"),
    ];
    let size = 200.0f64;
    let mut icons = IconCache::new("WhiteSur");
    // Strip image: all icons side by side on mid grey.
    let (sw, sh) = ((size as i32 + 16) * apps.len() as i32 + 16, size as i32 + 32);
    let mut strip = new_surface(sw, sh);
    {
        let ctx = cairo::Context::new(&strip).unwrap();
        ctx.set_source_rgb(0.55, 0.60, 0.70);
        ctx.rectangle(0.0, 0.0, sw as f64, sh as f64);
        let _ = ctx.fill();
        for (i, (icon, label)) in apps.iter().enumerate() {
            icons.draw_icon_app(&ctx, icon, label, "",
                16.0 + i as f64 * (size + 16.0), 16.0, size);
        }
    }
    for (icon, label) in apps {
        let mut surf = new_surface(size as i32, size as i32);
        {
            let ctx = cairo::Context::new(&surf).unwrap();
            icons.draw_icon_app(&ctx, icon, label, "", 0.0, 0.0, size);
        }
        surf.flush();
        let stride = surf.stride() as usize;
        let data = surf.data().unwrap();
        let mut parts = Vec::new();
        for t in [8u8, 64, 160] {
            let (x, y, w, h) = bbox(&data, stride, size as i32, size as i32, t);
            parts.push(format!("a>{t}: x{x} y{y} {w}x{h} ({:.0}% slot)",
                w as f64 / size * 100.0));
        }
        println!("ICON_MEASURE {icon:22} {}", parts.join("  "));
    }
    if let Some(out) = out {
        strip.flush();
        let stride = strip.stride() as usize;
        let data = strip.data().unwrap();
        let mut rgba = Vec::with_capacity((sw * sh * 4) as usize);
        for row in 0..sh as usize {
            for px in 0..sw as usize {
                let o = row * stride + px * 4;
                rgba.extend_from_slice(&[data[o + 2], data[o + 1], data[o], data[o + 3]]);
            }
        }
        let file = std::fs::File::create(&out).unwrap();
        let mut enc = png::Encoder::new(file, sw as u32, sh as u32);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&rgba).unwrap();
        println!("ICON_MEASURE strip={out}");
    }
}
