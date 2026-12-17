// SPDX-License-Identifier: GPL-3.0-or-later
//! idleprobe — print the X server's ms_since_user_input twice, 2 s
//! apart, to prove the MIT-SCREEN-SAVER QueryInfo path works on this
//! server (used by the markhor-session idle watcher, v0.0.9).
use x11rb::connection::Connection;
use x11rb::protocol::screensaver::ConnectionExt as _;

fn main() {
    let (conn, screen) = x11rb::connect(None).expect("connect");
    let root = conn.setup().roots[screen].root;
    for i in 0..2 {
        let info = conn
            .screensaver_query_info(root)
            .expect("query_info cookie")
            .reply()
            .expect("query_info reply");
        println!("IDLEPROBE try={} idle_ms={}", i, info.ms_since_user_input);
        if i == 0 {
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    }
}
