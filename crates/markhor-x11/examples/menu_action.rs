// SPDX-License-Identifier: GPL-3.0-or-later
//! Send a _MARKHOR_MENU_ACTION ClientMessage to a window, exactly as
//! the panel does for a global-menu click:
//!   menu_action <window-id> <menu-index> <item-index>
//! Window id accepts decimal or 0x-hex. Used by
//! scripts/menu-proof.sh (item N5) to exercise the app-side
//! dispatch deterministically.
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    ClientMessageData, ClientMessageEvent, ConnectionExt as _, EventMask, CLIENT_MESSAGE_EVENT,
};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 4 {
        eprintln!("usage: menu_action <window-id> <menu-index> <item-index>");
        std::process::exit(2);
    }
    let parse = |s: &str| -> u32 {
        if let Some(h) = s.strip_prefix("0x") {
            u32::from_str_radix(h, 16).expect("hex window id")
        } else {
            s.parse().expect("decimal id")
        }
    };
    let (win, mi, ii) = (parse(&args[1]), parse(&args[2]), parse(&args[3]));
    let (conn, _) = markhor_x11::connect().expect("connect");
    let atom = conn
        .intern_atom(false, b"_MARKHOR_MENU_ACTION")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    let ev = ClientMessageEvent {
        response_type: CLIENT_MESSAGE_EVENT,
        format: 32,
        sequence: 0,
        window: win,
        type_: atom,
        data: ClientMessageData::from([mi, ii, 0, 0, 0]),
    };
    conn.send_event(false, win, EventMask::NO_EVENT, ev)
        .unwrap()
        .check()
        .unwrap();
    conn.flush().unwrap();
    println!("MENU_ACTION_SENT win={:#x} menu={} item={}", win, mi, ii);
}
