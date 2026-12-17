// SPDX-License-Identifier: GPL-3.0-or-later
use x11rb::protocol::render::{self, PictType};
fn main() {
    let (conn, _) = markhor_x11::connect().expect("connect");
    println!("find(32,true) = {:?}", markhor_x11::find_pict_format(&conn, 32, true));
    println!("find(32,false) = {:?}", markhor_x11::find_pict_format(&conn, 32, false));
    println!("find(24,false) = {:?}", markhor_x11::find_pict_format(&conn, 24, false));
    let formats = render::query_pict_formats(&conn).unwrap().reply().unwrap();
    for f in &formats.formats {
        if f.type_ == PictType::DIRECT && f.depth == 32 {
            println!("id={} alpha_mask={:#x} shift={} red_mask={:#x} shift={} green_mask={:#x} shift={} blue_mask={:#x} shift={}",
                f.id, f.direct.alpha_mask, f.direct.alpha_shift, f.direct.red_mask, f.direct.red_shift,
                f.direct.green_mask, f.direct.green_shift, f.direct.blue_mask, f.direct.blue_shift);
        }
    }
}
