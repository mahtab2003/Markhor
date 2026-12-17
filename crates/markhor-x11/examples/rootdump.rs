// SPDX-License-Identifier: GPL-3.0-or-later
//! Dump the ROOT window as raw BGRA via GetImage (for standalone
//! app smokes without a compositor). Env: RD_W/RD_H (default
//! 1280x800), RD_OUT (default /tmp/rootdump.rgb).
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat};
fn main() {
    let (conn, screen) = markhor_x11::connect().expect("connect");
    let root = conn.setup().roots[screen].root;
    let w: u16 = std::env::var("RD_W").ok().and_then(|v| v.parse().ok()).unwrap_or(1280);
    let h: u16 = std::env::var("RD_H").ok().and_then(|v| v.parse().ok()).unwrap_or(800);
    let out = std::env::var("RD_OUT").unwrap_or_else(|_| "/tmp/rootdump.rgb".to_string());
    let img = conn
        .get_image(ImageFormat::Z_PIXMAP, root, 0, 0, w, h, u32::MAX)
        .unwrap()
        .reply()
        .unwrap();
    std::fs::write(&out, &img.data).unwrap();
    println!("wrote {} bytes to {}", img.data.len(), out);
}
