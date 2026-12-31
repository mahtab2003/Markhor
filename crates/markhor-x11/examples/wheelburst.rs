// SPDX-License-Identifier: GPL-3.0-or-later
//! wheelburst — paced synthetic wheel events for scroll
//! perf proofs (R84). Usage: wheelburst X Y BUTTON COUNT HZ
//! BUTTON 4 = up, 5 = down. Steps scheduled against a
//! monotonic clock like pointersweep.
use x11rb::connection::Connection;
use x11rb::protocol::xtest::ConnectionExt as _;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n = |i: usize, d: f64| a.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
    let (x, y) = (n(1, 640.0) as i16, n(2, 400.0) as i16);
    let button = n(3, 5.0) as u8;
    let count = n(4, 60.0) as i32;
    let hz = n(5, 60.0).clamp(1.0, 1000.0);
    let (conn, screen) = markhor_x11::connect().expect("connect");
    let root = markhor_x11::root(&conn, screen);
    // Park the pointer first so wheel lands on the target.
    let _ = conn.xtest_fake_input(6, 0, 0, root, x, y, 0);
    let _ = conn.flush();
    std::thread::sleep(std::time::Duration::from_millis(150));
    let start = std::time::Instant::now();
    for i in 0..count.max(1) {
        let due = std::time::Duration::from_secs_f64(i as f64 / hz);
        if let Some(wait) = due.checked_sub(start.elapsed()) {
            std::thread::sleep(wait);
        }
        // 4 = ButtonPress, 5 = ButtonRelease (detail = button)
        let _ = conn.xtest_fake_input(4, button, 0, root, x, y, 0);
        let _ = conn.xtest_fake_input(5, button, 0, root, x, y, 0);
        let _ = conn.flush();
    }
    println!("WHEEL sent={} wall_ms={} hz={}", count, start.elapsed().as_millis(), hz);
}
