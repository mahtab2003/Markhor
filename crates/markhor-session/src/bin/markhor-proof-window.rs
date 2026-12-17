// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-proof-window: Phase 0 test component. Maps one plain window titled
//! "Markhor Phase 0" and stays alive until killed. Used by the Phase 0
//! session/supervisor proofs (the shell's own test client — real-app
//! acceptance is a separate, later gate).

use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::*;
use x11rb::wrapper::ConnectionExt as _;

fn main() {
    let (conn, screen) = markhor_x11::connect().expect("connect");
    let root = markhor_x11::root(&conn, screen);
    let atoms = markhor_x11::Atoms::load(&conn).expect("atoms");
    let win = markhor_x11::create_window(
        &conn,
        root,
        40,
        40,
        320,
        200,
        EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY,
        false,
    )
    .expect("create window");
    markhor_x11::set_str_property(&conn, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "Markhor Phase 0");
    markhor_x11::set_str_property(&conn, win, atoms.net_wm_name, atoms.utf8_string, "Markhor Phase 0");
    conn.map_window(win).unwrap();
    conn.flush().unwrap();
    println!("PROOF_WINDOW_MAPPED id={}", win);
    loop {
        match conn.wait_for_event() {
            Ok(Event::DestroyNotify(_)) => break,
            Ok(_) => continue,
            Err(_) => break,
        }
    }
}
