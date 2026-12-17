// Diagnostic: print the currently displayed pointer cursor image
// (XFixesGetCursorImage) — size, hotspot, and a pixel hash, so a
// proof can show a cursor-theme/size change really changed the
// cursor on screen. Usage: cursorprobe (reads DISPLAY).
use x11rb::connection::Connection;
use x11rb::protocol::xfixes;

fn main() {
    let (conn, _) = x11rb::connect(None).unwrap();
    let _ = xfixes::query_version(&conn, 5, 0);
    let cookie = xfixes::get_cursor_image(&conn).expect("send failed");
    let r = cookie.reply().expect("reply failed");
    let mut sum: u64 = 0;
    let mut opaque: u64 = 0;
    for px in &r.cursor_image {
        sum = sum.wrapping_add(*px as u64);
        if (*px >> 24) > 0 {
            opaque += 1;
        }
    }
    println!(
        "CURSOR w={} h={} xhot={} yhot={} opaque={} hash={:016x}",
        r.width, r.height, r.xhot, r.yhot, opaque, sum
    );
}
