// SPDX-License-Identifier: GPL-3.0-or-later
//! Dump the compositor overlay as a raw RGB file via GetImage.
//! Env: OV_ID (default 0x3f), OV_W/OV_H (default 1280x800),
//! OV_OUT (default /tmp/wp-ovdump.rgb). xwd mis-parses the 24bpp
//! overlay XWD (bpp=24 vs bpl=5120), painting transparent margins
//! black in the PNG; this GetImage path is the true content.
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat};
fn main() {
    let (conn, _) = markhor_x11::connect().expect("connect");
    let ov: u32 = std::env::var("OV_ID")
        .ok()
        .and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok())
        .unwrap_or(0x3f);
    let w: u16 = std::env::var("OV_W").ok().and_then(|v| v.parse().ok()).unwrap_or(1280);
    let h: u16 = std::env::var("OV_H").ok().and_then(|v| v.parse().ok()).unwrap_or(800);
    let out = std::env::var("OV_OUT").unwrap_or_else(|_| "/tmp/wp-ovdump.rgb".to_string());
    let img = conn
        .get_image(ImageFormat::Z_PIXMAP, ov, 0, 0, w, h, u32::MAX)
        .unwrap()
        .reply()
        .unwrap();
    std::fs::write(&out, &img.data).unwrap();
    println!("wrote {} bytes to {}", img.data.len(), out);
}
