// SPDX-License-Identifier: GPL-3.0-or-later
//! pointersweep — evenly paced synthetic pointer motion for
//! motion/perf proofs (v0.1.4). Uneven synthetic steps read as
//! stutter that is not in the product, so steps are scheduled
//! against a monotonic clock, never sleep-per-step drift.
//! Usage: pointersweep X0 X1 Y DURATION_MS HZ [PASSES]
//! Sweeps X0->X1 (and back on even passes) at height Y,
//! DURATION_MS per pass, one XTest motion per 1/HZ second.
//! Prints the achieved step count and wall time.
use x11rb::connection::Connection;
use x11rb::protocol::xtest::ConnectionExt as _;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let n = |i: usize, d: f64| a.get(i).and_then(|s| s.parse().ok()).unwrap_or(d);
    let (x0, x1, y) = (n(1, 0.0), n(2, 0.0), n(3, 0.0));
    let dur_ms = n(4, 2000.0).max(1.0);
    let hz = n(5, 120.0).clamp(1.0, 1000.0);
    let passes = n(6, 1.0) as i32;
    let (conn, screen) = markhor_x11::connect().expect("connect");
    let root = markhor_x11::root(&conn, screen);
    let steps = ((dur_ms / 1000.0) * hz).round().max(1.0) as i32;
    let start = std::time::Instant::now();
    let mut sent = 0;
    for pass in 0..passes.max(1) {
        let (from, to) = if pass % 2 == 0 { (x0, x1) } else { (x1, x0) };
        let t0 = std::time::Instant::now();
        for i in 0..=steps {
            let due = std::time::Duration::from_secs_f64(dur_ms / 1000.0 * i as f64 / steps as f64);
            if let Some(wait) = due.checked_sub(t0.elapsed()) {
                std::thread::sleep(wait);
            }
            let x = from + (to - from) * i as f64 / steps as f64;
            // 6 = MotionNotify
            let _ = conn.xtest_fake_input(6, 0, 0, root, x.round() as i16, y.round() as i16, 0);
            let _ = conn.flush();
            sent += 1;
        }
    }
    println!("SWEEP sent={} wall_ms={} hz={} passes={}", sent, start.elapsed().as_millis(), hz, passes);
}
