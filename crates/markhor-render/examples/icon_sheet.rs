// SPDX-License-Identifier: GPL-3.0-or-later
//! r300fix5 native-icon proof: every own app icon through the
//! real IconCache (pack equivalent first) on dark + light
//! bands, one grid — style/size consistency is visible at a
//! glance. Usage: icon_sheet [out.png]

use markhor_render::{new_surface, IconCache};

fn main() {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "icon-sheet.png".into());
    let apps = [
        "markhor-files", "markhor-settings", "markhor-terminal",
        "markhor-mail", "markhor-store", "markhor-calendar",
        "markhor-maps", "markhor-podcasts", "markhor-screenshot",
        "markhor-preview", "markhor-notes", "markhor-reminders",
        "markhor-voicememos", "markhor-player", "markhor-music",
        "markhor-fonts", "markhor-clock", "markhor-photos",
        "markhor-calculator", "markhor-contacts", "markhor-dictionary",
        "markhor-books", "markhor-grapher", "markhor-chess",
        "markhor-freeboard", "markhor-photobooth", "markhor-disks",
        "markhor-console", "markhor-timevault", "markhor-passwords",
        "markhor-wallet", "markhor-home", "markhor-shortcuts",
        "markhor-voyager", "markhor-activity", "markhor-textedit",
        "markhor-stickies",
    ];
    let cols = 10;
    let cell = 96;
    let rows = (apps.len() + cols - 1) / cols;
    let (w, h) = (cols * cell, rows * cell * 2);
    let mut surf = new_surface(w as i32, h as i32);
    let ctx = cairo::Context::new(&surf).unwrap();
    // Dark band top, light band bottom: icons must read on both.
    ctx.set_source_rgb(0.11, 0.11, 0.12);
    ctx.rectangle(0.0, 0.0, w as f64, (h / 2) as f64);
    let _ = ctx.fill();
    ctx.set_source_rgb(0.96, 0.96, 0.97);
    ctx.rectangle(0.0, (h / 2) as f64, w as f64, (h / 2) as f64);
    let _ = ctx.fill();
    let mut icons = IconCache::new("WhiteSur");
    for (i, name) in apps.iter().enumerate() {
        let x = (i % cols) * cell + 16;
        let y = (i / cols) * cell + 16;
        icons.draw_icon(&ctx, name, name, x as f64, y as f64, 64.0);
        icons.draw_icon(
            &ctx, name, name, x as f64, (y + h / 2) as f64, 64.0,
        );
    }
    drop(ctx);
    surf.flush();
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
    println!("wrote {out} {}x{}", w, h);
}
