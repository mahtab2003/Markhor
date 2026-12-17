// SPDX-License-Identifier: GPL-3.0-or-later
//! Dump one window's pixmap as raw BGRA via GetImage (alpha
//! preserved, so proofs can measure opaque content):
//!   windump <window-id> <out> [w h]
//! Window id accepts decimal or 0x-hex; w/h default to the
//! window's own geometry. Used by scripts/dock-align-proof.sh.
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() < 3 {
        eprintln!("usage: windump <window-id> <out> [w h]");
        std::process::exit(2);
    }
    let win = if let Some(h) = args[1].strip_prefix("0x") {
        u32::from_str_radix(h, 16).expect("hex window id")
    } else {
        args[1].parse().expect("decimal window id")
    };
    let (conn, _) = markhor_x11::connect().expect("connect");
    let geom = conn.get_geometry(win).unwrap().reply().unwrap();
    let w: u16 = args.get(3).and_then(|v| v.parse().ok()).unwrap_or(geom.width);
    let h: u16 = args.get(4).and_then(|v| v.parse().ok()).unwrap_or(geom.height);
    let img = conn
        .get_image(ImageFormat::Z_PIXMAP, win, 0, 0, w, h, u32::MAX)
        .unwrap()
        .reply()
        .unwrap();
    std::fs::write(&args[2], &img.data).unwrap();
    println!("WINDUMP win={:#x} {}x{} bytes={}", win, w, h, img.data.len());
}
