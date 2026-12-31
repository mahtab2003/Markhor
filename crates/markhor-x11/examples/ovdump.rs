// SPDX-License-Identifier: GPL-3.0-or-later
//! Dump the compositor overlay as a raw RGB file via GetImage.
//! Env: OV_ID (default 0x3f), OV_W/OV_H (default 1280x800),
//! OV_OUT (default /tmp/wp-ovdump.rgb). xwd mis-parses the 24bpp
//! overlay XWD (bpp=24 vs bpl=5120), painting transparent margins
//! black in the PNG; this GetImage path is the true content.
use x11rb::connection::Connection as _;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, ImageFormat};
fn main() {
    let (conn, screen) = markhor_x11::connect().expect("connect");
    // R81: resolve the overlay from the root property when
    // OV_ID is unset, so capture needs no xprop (absent in
    // minimal proof environments — every shot failed).
    let ov: u32 = std::env::var("OV_ID")
        .ok()
        .and_then(|v| u32::from_str_radix(v.trim_start_matches("0x"), 16).ok())
        .unwrap_or_else(|| {
            let root = conn.setup().roots[screen].root;
            let atom = conn
                .intern_atom(false, b"_MARKHOR_COMPOSITOR_OVERLAY")
                .unwrap()
                .reply()
                .unwrap()
                .atom;
            let prop = conn
                .get_property(false, root, atom, AtomEnum::WINDOW, 0, 1)
                .unwrap()
                .reply()
                .unwrap();
            prop.value32()
                .and_then(|mut it| it.next())
                .expect("no compositor overlay property")
        });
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
