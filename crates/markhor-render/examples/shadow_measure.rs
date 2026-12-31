// SPDX-License-Identifier: GPL-3.0-or-later
//! Shadow proof (owner r100: "shadow still big black box").
//! Paints draw_shadow for a widget-size card and a Dock-size
//! card on white, prints the alpha profile across the top
//! edge and the corner diagonal, and writes a strip PNG.
//!   target/debug/examples/shadow_measure [out.png]

use markhor_render::{draw_shadow, fill_rounded, new_surface};
use markhor_theme::{Metrics, Rgba};

fn main() {
    let out = std::env::args().nth(1);
    let m = Metrics::default();
    println!("SHADOW tokens radius={} alpha={} offset_y={}",
        m.shadow_radius, m.shadow_alpha, m.shadow_offset_y);
    for (label, cw, ch, r) in [("widget", 300, 90, 18.0), ("dock", 420, 68, 22.0),
                               ("window", 920, 640, 12.0), ("menu", 240, 300, 12.0)] {
        let pad = 80;
        let (w, h) = (cw + pad * 2, ch + pad * 2);
        let mut surf = new_surface(w, h);
        {
            let ctx = cairo::Context::new(&surf).unwrap();
            ctx.set_source_rgb(1.0, 1.0, 1.0);
            ctx.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = ctx.fill();
            draw_shadow(&ctx, &m, pad as f64, pad as f64, cw as f64, ch as f64, r);
            fill_rounded(&ctx, pad as f64, pad as f64, cw as f64, ch as f64, r,
                Rgba(0.95, 0.95, 0.97, 1.0));
        }
        surf.flush();
        let stride = surf.stride() as usize;
        let data = surf.data().unwrap();
        let dark = |x: i32, y: i32| -> i32 {
            255 - data[y as usize * stride + x as usize * 4 + 2] as i32
        };
        // Profile above the top edge centre: darkness vs distance.
        let cx = pad + cw / 2;
        let prof: Vec<String> = [0, 2, 4, 6, 8, 12, 16, 24, 32, 48, 64]
            .iter().map(|d| format!("-{d}px:{}", dark(cx, pad - 1 - d))).collect();
        // Corner diagonal (45 degrees out from corner).
        let diag: Vec<String> = [0, 4, 8, 12, 16, 24, 32, 48]
            .iter().map(|d| format!("-{d}:{}", dark(pad - d, pad - d))).collect();
        // Below bottom edge (offset side).
        let below: Vec<String> = [0, 4, 8, 12, 16, 24, 32, 48, 64]
            .iter().map(|d| format!("+{d}px:{}", dark(cx, pad + ch + d))).collect();
        println!("SHADOW {label} {cw}x{ch} top[{}] corner[{}] below[{}]",
            prof.join(" "), diag.join(" "), below.join(" "));
        if let Some(out) = &out {
            let path = out.replace(".png", &format!("-{label}.png"));
            let mut rgba = Vec::with_capacity((w * h * 4) as usize);
            for row in 0..h as usize {
                for px in 0..w as usize {
                    let o = row * stride + px * 4;
                    rgba.extend_from_slice(&[data[o + 2], data[o + 1], data[o], 255]);
                }
            }
            let file = std::fs::File::create(&path).unwrap();
            let mut enc = png::Encoder::new(file, w as u32, h as u32);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(&rgba).unwrap();
        }
    }
}
