// SPDX-License-Identifier: GPL-3.0-or-later
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;

fn main() {
    let (conn, screen) = markhor_x11::connect().expect("connect");
    let root = markhor_x11::root(&conn, screen);
    println!("root = {:#x}", root);
    let tree = conn.query_tree(root).expect("send").reply().expect("reply");
    println!("{} children", tree.children.len());
    for child in &tree.children {
        let geo = markhor_x11::geometry(&conn, *child);
        let attrs = conn
            .get_window_attributes(*child)
            .map_err(|e| format!("send {:?}", e))
            .and_then(|c| c.reply().map_err(|e| format!("reply {:?}", e)));
        println!(
            "child {:#x} geo={:?} attrs={:?}",
            child,
            geo.map(|g| (g.x, g.y, g.width, g.height, g.depth)),
            attrs.map(|a| a.map_state)
        );
    }
}
