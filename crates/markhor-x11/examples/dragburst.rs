// SPDX-License-Identifier: GPL-3.0-or-later
//! dragburst — paced synthetic window drag (R85):
//! press at (X,Y), sweep to (X+DX,Y+DY) and back at HZ,
//! release. Usage: dragburst X Y DX DY DURATION_MS HZ
use x11rb::connection::Connection;
use x11rb::protocol::xtest::ConnectionExt as _;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n = |i: usize, d: f64| a.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
    let (x, y, dx, dy) = (n(1, 640.0), n(2, 100.0), n(3, 200.0), n(4, 0.0));
    let dur_ms = n(5, 2000.0).max(1.0);
    let hz = n(6, 120.0).clamp(1.0, 1000.0);
    let (conn, screen) = markhor_x11::connect().expect("connect");
    let root = markhor_x11::root(&conn, screen);
    let _ = conn.xtest_fake_input(6, 0, 0, root, x as i16, y as i16, 0);
    let _ = conn.flush();
    std::thread::sleep(std::time::Duration::from_millis(200));
    let _ = conn.xtest_fake_input(4, 1, 0, root, x as i16, y as i16, 0);
    let _ = conn.flush();
    std::thread::sleep(std::time::Duration::from_millis(100));
    let steps = ((dur_ms / 1000.0) * hz).round().max(1.0) as i32;
    let start = std::time::Instant::now();
    for pass in 0..2 {
        let t0 = std::time::Instant::now();
        for i in 0..=steps {
            let due = std::time::Duration::from_secs_f64(dur_ms / 1000.0 * i as f64 / steps as f64);
            if let Some(wait) = due.checked_sub(t0.elapsed()) {
                std::thread::sleep(wait);
            }
            let f = i as f64 / steps as f64;
            let f = if pass == 0 { f } else { 1.0 - f };
            let px = x + dx * f;
            let py = y + dy * f;
            let _ = conn.xtest_fake_input(6, 0, 0, root, px.round() as i16, py.round() as i16, 0);
            let _ = conn.flush();
        }
    }
    let _ = conn.xtest_fake_input(5, 1, 0, root, x as i16, y as i16, 0);
    let _ = conn.flush();
    println!("DRAG wall_ms={} hz={} steps={}", start.elapsed().as_millis(), hz, steps * 2);
}
