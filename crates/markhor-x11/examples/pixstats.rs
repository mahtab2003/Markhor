// SPDX-License-Identifier: GPL-3.0-or-later
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat};
use std::collections::HashMap;
fn main() {
    let win: u32 = u32::from_str_radix(std::env::args().nth(1).unwrap().trim_start_matches("0x"), 16).unwrap();
    let (conn, _) = markhor_x11::connect().expect("connect");
    let g = conn.get_geometry(win).unwrap().reply().unwrap();
    let img = conn.get_image(ImageFormat::Z_PIXMAP, win, 0, 0, g.width, g.height, u32::MAX).unwrap().reply().unwrap();
    let mut counts: HashMap<u32, u32> = HashMap::new();
    for i in (0..img.data.len()).step_by(4) {
        let v = u32::from_le_bytes(img.data[i..i + 4].try_into().unwrap());
        *counts.entry(v).or_default() += 1;
    }
    let mut v: Vec<_> = counts.into_iter().collect();
    v.sort_by_key(|(_, c)| std::cmp::Reverse(*c));
    for (px, c) in v.iter().take(6) { println!("{:#010x} x{}", px, c); }
}
