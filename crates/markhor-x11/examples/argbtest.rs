// SPDX-License-Identifier: GPL-3.0-or-later
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat};
fn main() {
    let (conn, screen) = markhor_x11::connect().expect("connect");
    let root = markhor_x11::root(&conn, screen);
    let (visual, colormap) = markhor_x11::argb_visual(&conn, screen).expect("argb visual");
    let win = markhor_x11::create_argb_window(&conn, screen, root, 500, 300, 200, 100, visual, colormap,
        x11rb::protocol::xproto::EventMask::EXPOSURE, true).expect("window");
    markhor_x11::set_str_property(&conn, win, x11rb::protocol::xproto::AtomEnum::WM_NAME.into(), x11rb::protocol::xproto::AtomEnum::STRING.into(), "argb-test");
    conn.map_window(win).unwrap();
    conn.flush().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(500));
    let mut data = vec![0u8; 200 * 100 * 4];
    for y in 10..90 { for x in 10..190 { let o = (y * 200 + x) * 4; data[o] = 0; data[o + 1] = 0; data[o + 2] = 255; data[o + 3] = 255; } }
    let gc = conn.generate_id().unwrap();
    conn.create_gc(gc, win, &x11rb::protocol::xproto::CreateGCAux::new()).unwrap();
    for attempt in 0..3 {
        let r = conn.put_image(ImageFormat::Z_PIXMAP, win, gc, 200, 100, 0, 0, 0, 32, &data);
        match r {
            Ok(c) => match c.check() { Ok(()) => println!("put_image attempt {} ok", attempt), Err(e) => println!("put_image attempt {} check err: {:?}", attempt, e) },
            Err(e) => println!("put_image attempt {} send err: {:?}", attempt, e),
        }
        conn.flush().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    println!("argb-test win={:#x} done; sleeping 60s", win);
    std::thread::sleep(std::time::Duration::from_secs(60));
}
