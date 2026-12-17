// SPDX-License-Identifier: GPL-3.0-or-later
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat};
fn px(conn: &impl Connection, ov: u32, x: i16, y: i16, w: u16, h: u16) -> Vec<u32> {
    let img = conn.get_image(ImageFormat::Z_PIXMAP, ov, x, y, w, h, u32::MAX).unwrap().reply().unwrap();
    img.data.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect()
}
fn main() {
    let (conn, _) = markhor_x11::connect().expect("connect");
    let ov: u32 = 0x3f;
    let a = px(&conn, ov, 1018, 162, 1, 1);
    println!("1x1 at (1018,162): {:#010x}", a[0]);
    let b = px(&conn, ov, 1016, 160, 248, 232);
    let m = b[2 * 248 + 2];
    println!("248x232 region, margin (1018,162): {:#010x}", m);
    let c = px(&conn, ov, 0, 0, 1280, 800);
    let m2 = c[162 * 1280 + 1018];
    println!("fullscreen, margin (1018,162): {:#010x}", m2);
    println!("fullscreen, card (1100,250): {:#010x}", c[250 * 1280 + 1100]);
}
