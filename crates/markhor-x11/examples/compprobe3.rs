// SPDX-License-Identifier: GPL-3.0-or-later
//! Replicate paint() step by step on the live overlay (0x3f) and read back
//! after each step: (a) OVER widget with clip set, (b) SRC bg then OVER.
use x11rb::connection::Connection;
use x11rb::protocol::composite::{self, ConnectionExt as _};
use x11rb::protocol::render::{self, ConnectionExt as _, PictOp};
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat, Rectangle};
fn read_back(conn: &impl Connection, ov: u32, x: i16, y: i16) -> u32 {
    let img = conn.get_image(ImageFormat::Z_PIXMAP, ov, x, y, 1, 1, u32::MAX).unwrap().reply().unwrap();
    u32::from_le_bytes(img.data[0..4].try_into().unwrap())
}
fn main() {
    let win: u32 = 0xE00003; // calendar widget
    let (conn, _) = markhor_x11::connect().expect("connect");
    let fmt = markhor_x11::find_pict_format(&conn, 32, true).unwrap();
    let pix = conn.generate_id().unwrap();
    composite::name_window_pixmap(&conn, win, pix).unwrap();
    let pic: render::Picture = conn.generate_id().unwrap();
    render::create_picture(&conn, pic, pix, fmt, &render::CreatePictureAux::new()).unwrap();
    let ov: u32 = 0x3f;
    let dstfmt = markhor_x11::find_pict_format(&conn, 24, false).unwrap();
    let dstpic: render::Picture = conn.generate_id().unwrap();
    render::create_picture(&conn, dstpic, ov, dstfmt, &render::CreatePictureAux::new()).unwrap();
    // Step A: set a clip rect covering the widget, then OVER it.
    let rects = [Rectangle { x: 1016, y: 160, width: 248, height: 232 }];
    render::set_picture_clip_rectangles(&conn, dstpic, 0, 0, &rects).unwrap();
    render::composite(&conn, PictOp::OVER, pic, render::Picture::from(0u32), dstpic, 0, 0, 0, 0, 1016, 160, 248, 232).unwrap();
    conn.flush().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    println!("after clipped OVER: margin(1018,162)={:#010x} card(1100,250)={:#010x}",
        read_back(&conn, ov, 1018, 162), read_back(&conn, ov, 1100, 250));
    // Step B: reset clip, SRC a solid blue over the widget rect via a temp pixmap, then OVER again.
    render::set_picture_clip_rectangles(&conn, dstpic, 0, 0, &[]).unwrap();
    let bgpix = conn.generate_id().unwrap();
    conn.create_pixmap(24, bgpix, ov, 248, 232).unwrap();
    let bgp: render::Picture = conn.generate_id().unwrap();
    render::create_picture(&conn, bgp, bgpix, dstfmt, &render::CreatePictureAux::new()).unwrap();
    // fill blue with a GC on the pixmap
    let gc = conn.generate_id().unwrap();
    conn.create_gc(gc, bgpix, &x11rb::protocol::xproto::CreateGCAux::new().foreground(0x0000FF)).unwrap();
    conn.poly_fill_rectangle(bgpix, gc, &[Rectangle { x: 0, y: 0, width: 248, height: 232 }]).unwrap();
    render::set_picture_clip_rectangles(&conn, dstpic, 0, 0, &rects).unwrap();
    render::composite(&conn, PictOp::SRC, bgp, render::Picture::from(0u32), dstpic, 0, 0, 0, 0, 1016, 160, 248, 232).unwrap();
    render::composite(&conn, PictOp::OVER, pic, render::Picture::from(0u32), dstpic, 0, 0, 0, 0, 1016, 160, 248, 232).unwrap();
    conn.flush().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(200));
    println!("after SRC-blue + OVER: margin(1018,162)={:#010x} card(1100,250)={:#010x}",
        read_back(&conn, ov, 1018, 162), read_back(&conn, ov, 1100, 250));
}
