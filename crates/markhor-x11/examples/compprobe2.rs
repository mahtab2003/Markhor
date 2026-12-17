// SPDX-License-Identifier: GPL-3.0-or-later
//! Composite the argb-test window's pixmap OVER the real compositor overlay
//! (0x3f), then read back the overlay region. If margins go black here,
//! the destination (overlay window) is the difference.
use x11rb::connection::Connection;
use x11rb::protocol::composite::{self, ConnectionExt as _};
use x11rb::protocol::render::{self, ConnectionExt as _, PictOp};
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat};
fn main() {
    let win: u32 = 0x1000001;
    let (conn, screen) = markhor_x11::connect().expect("connect");
    let fmt = markhor_x11::find_pict_format(&conn, 32, true).unwrap();
    let pix = conn.generate_id().unwrap();
    composite::name_window_pixmap(&conn, win, pix).unwrap();
    let pic: render::Picture = conn.generate_id().unwrap();
    render::create_picture(&conn, pic, pix, fmt, &render::CreatePictureAux::new()).unwrap();
    // destination: the overlay window itself, format 24.
    let ov: u32 = 0x3f;
    let dstfmt = markhor_x11::find_pict_format(&conn, 24, false).unwrap();
    let dstpic: render::Picture = conn.generate_id().unwrap();
    render::create_picture(&conn, dstpic, ov, dstfmt, &render::CreatePictureAux::new()).unwrap();
    render::composite(&conn, PictOp::OVER, pic, render::Picture::from(0u32), dstpic, 0, 0, 0, 0, 500, 300, 200, 100).unwrap();
    conn.flush().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(300));
    let img = conn.get_image(ImageFormat::Z_PIXMAP, ov, 500, 300, 200, 100, u32::MAX).unwrap().reply().unwrap();
    let px = |x: u16, y: u16| -> u32 {
        let off = ((y as usize) * 200 + (x as usize)) * 4;
        u32::from_le_bytes(img.data[off..off + 4].try_into().unwrap())
    };
    println!("margin (2,2) = {:#010x}", px(2, 2));
    println!("card (100,50) = {:#010x}", px(100, 50));
}
