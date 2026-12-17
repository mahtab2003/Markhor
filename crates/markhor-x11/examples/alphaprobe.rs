// SPDX-License-Identifier: GPL-3.0-or-later
//! Print raw 32-bit pixels of a window (default: first arg window id, hex).
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, GetImageReply, ImageFormat};
fn main() {
    let win: u32 = u32::from_str_radix(std::env::args().nth(1).unwrap().trim_start_matches("0x"), 16).unwrap();
    let (conn, _) = markhor_x11::connect().expect("connect");
    let g = conn.get_geometry(win).unwrap().reply().unwrap();
    println!("win={:#x} {}x{} depth={}", win, g.width, g.height, g.depth);
    let img: GetImageReply = conn.get_image(ImageFormat::Z_PIXMAP, win, 0, 0, g.width, g.height, u32::MAX).unwrap().reply().unwrap();
    let px = |x: u16, y: u16| -> u32 {
        let off = ((y as usize) * (g.width as usize) + (x as usize)) * 4;
        u32::from_le_bytes(img.data[off..off + 4].try_into().unwrap())
    };
    for (x, y) in [(0, 0), (2, 2), (10, 2), (100, 2), (100, 50), (10, 10)] {
        println!("({},{}) = {:#010x}", x, y, px(x, y));
    }
}
