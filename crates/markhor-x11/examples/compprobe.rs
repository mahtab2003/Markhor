// SPDX-License-Identifier: GPL-3.0-or-later
//! Composite the clock widget's named pixmap OVER a red pixmap; read back margins.
use x11rb::connection::Connection;
use x11rb::protocol::composite::{self, ConnectionExt as _};
use x11rb::protocol::render::{self, ConnectionExt as _, PictOp};
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat};
fn main() {
    let win: u32 = 0xE00001;
    let (conn, screen) = markhor_x11::connect().expect("connect");
    let root = markhor_x11::root(&conn, screen);
    let fmt = markhor_x11::find_pict_format(&conn, 32, true).unwrap();
    let pix = conn.generate_id().unwrap();
    composite::name_window_pixmap(&conn, win, pix).unwrap();
    let pic = conn.generate_id().unwrap();
    render::create_picture(&conn, render::Picture::from(pic), pix, fmt, &render::CreatePictureAux::new()).unwrap();
    // destination: 248x104 depth-24 pixmap, filled red via a GC.
    let dst = conn.generate_id().unwrap();
    conn.create_pixmap(24, dst, root, 248, 104).unwrap();
    let gc = conn.generate_id().unwrap();
    conn.create_gc(gc, dst, &x11rb::protocol::xproto::CreateGCAux::new().foreground(0xFF0000)).unwrap();
    conn.poly_fill_rectangle(dst, gc, &[x11rb::protocol::xproto::Rectangle { x: 0, y: 0, width: 248, height: 104 }]).unwrap();
    let dstfmt = markhor_x11::find_pict_format(&conn, 24, false).unwrap();
    let dstpic = conn.generate_id().unwrap();
    render::create_picture(&conn, render::Picture::from(dstpic), dst, dstfmt, &render::CreatePictureAux::new()).unwrap();
    render::composite(&conn, PictOp::OVER, render::Picture::from(pic), render::Picture::from(0u32), render::Picture::from(dstpic), 0, 0, 0, 0, 0, 0, 248, 104).unwrap();
    conn.flush().unwrap();
    let img = conn.get_image(ImageFormat::Z_PIXMAP, dst, 0, 0, 248, 104, u32::MAX).unwrap().reply().unwrap();
    let px = |x: u16, y: u16| -> u32 {
        let off = ((y as usize) * 248 + (x as usize)) * 4;
        u32::from_le_bytes(img.data[off..off + 4].try_into().unwrap())
    };
    println!("margin (2,2) = {:#010x} (want ~red 0x00ff0000 darkened by shadow)", px(2, 2));
    println!("margin (100,2) = {:#010x}", px(100, 2));
    println!("card (100,50) = {:#010x} (want whitish)", px(100, 50));
    println!("margin (2,50) = {:#010x}", px(2, 50));
}
