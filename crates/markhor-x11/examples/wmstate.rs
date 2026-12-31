// SPDX-License-Identifier: GPL-3.0-or-later
//! wmstate — send _NET_WM_STATE ADD for maximise or
//! fullscreen to the first client window whose WM_CLASS
//! contains the given substring (R88).
//! Usage: wmstate <class-substr> <max|full|clear>
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let needle = a.get(1).cloned().unwrap_or_default();
    let mode = a.get(2).cloned().unwrap_or_else(|| "max".into());
    let (conn, screen) = markhor_x11::connect().expect("connect");
    let root = markhor_x11::root(&conn, screen);
    let atoms = markhor_x11::Atoms::load(&conn).expect("atoms");
    let clients = markhor_x11::get_cardinals(&conn, root, atoms.net_client_list);
    let mut target = 0u32;
    for w in clients {
        let class = markhor_x11::window_class(&conn, w);
        if class.0.contains(&needle) || class.1.contains(&needle) {
            target = w;
            break;
        }
    }
    if target == 0 {
        println!("WMSTATE_NOWIN {}", needle);
        return;
    }
    let (action, a1, a2) = match mode.as_str() {
        "full" => (1u32, atoms.net_wm_state_fullscreen, 0),
        "clear" => (0u32, atoms.net_wm_state_maximized_horz, atoms.net_wm_state_maximized_vert),
        _ => (1u32, atoms.net_wm_state_maximized_horz, atoms.net_wm_state_maximized_vert),
    };
    let msg = ClientMessageEvent {
        response_type: CLIENT_MESSAGE_EVENT,
        format: 32,
        sequence: 0,
        window: target,
        type_: atoms.net_wm_state,
        data: [action, a1, a2, 1, 0].into(),
    };
    let mask = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
    let _ = conn.send_event(false, root, mask, msg);
    let _ = conn.flush();
    println!("WMSTATE {} {} win={:#x}", needle, mode, target);
}
