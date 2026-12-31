// SPDX-License-Identifier: GPL-3.0-or-later
//! keyburst — synthetic keys by keysym name (R87):
//! keyburst Tab Tab Return Escape ctrl+q alt+Tab ...
//! Resolves keysyms through the server keymap, presses
//! with xtest, 120ms apart. Also click:X,Y and move:X,Y.
use x11rb::connection::Connection;
use x11rb::protocol::xproto::ConnectionExt as _;
use x11rb::protocol::xtest::ConnectionExt as _;

fn keysym(name: &str) -> Option<u32> {
    Some(match name {
        "Tab" => 0xff09, "Return" => 0xff0d, "Escape" => 0xff1b,
        "space" => 0x20, "BackSpace" => 0xff08, "Delete" => 0xffff,
        "Up" => 0xff52, "Down" => 0xff54, "Left" => 0xff51, "Right" => 0xff53,
        "Home" => 0xff50, "End" => 0xff57, "Prior" => 0xff55, "Next" => 0xff56,
        "F1" => 0xffbe, "F11" => 0xffc8, "F12" => 0xffc9,
        "Super_L" => 0xffeb, "Alt_L" => 0xffe9, "Control_L" => 0xffe3,
        "Shift_L" => 0xffe1,
        s if s.len() == 1 => s.chars().next().unwrap() as u32,
        _ => return None,
    })
}

fn main() {
    let (conn, screen) = markhor_x11::connect().expect("connect");
    let root = markhor_x11::root(&conn, screen);
    let setup = conn.setup();
    let (min, max) = (setup.min_keycode, setup.max_keycode);
    let map = conn.get_keyboard_mapping(min, max - min + 1).unwrap().reply().unwrap();
    let per = map.keysyms_per_keycode as usize;
    let code_for = |sym: u32| -> Option<u8> {
        for (i, chunk) in map.keysyms.chunks(per).enumerate() {
            if chunk.contains(&sym) {
                return Some(min + i as u8);
            }
        }
        None
    };
    let press = |code: u8, down: bool| {
        let _ = conn.xtest_fake_input(if down { 2 } else { 3 }, code, 0, root, 0, 0, 0);
        let _ = conn.flush();
    };
    for arg in std::env::args().skip(1) {
        if let Some(rest) = arg.strip_prefix("click:") {
            let mut it = rest.split(',');
            let x: i16 = it.next().unwrap_or("0").parse().unwrap_or(0);
            let y: i16 = it.next().unwrap_or("0").parse().unwrap_or(0);
            let _ = conn.xtest_fake_input(6, 0, 0, root, x, y, 0);
            let _ = conn.xtest_fake_input(4, 1, 0, root, x, y, 0);
            let _ = conn.flush();
            std::thread::sleep(std::time::Duration::from_millis(90));
            let _ = conn.xtest_fake_input(5, 1, 0, root, x, y, 0);
            let _ = conn.flush();
        } else if let Some(rest) = arg.strip_prefix("move:") {
            let mut it = rest.split(',');
            let x: i16 = it.next().unwrap_or("0").parse().unwrap_or(0);
            let y: i16 = it.next().unwrap_or("0").parse().unwrap_or(0);
            let _ = conn.xtest_fake_input(6, 0, 0, root, x, y, 0);
            let _ = conn.flush();
        } else if let Some(rest) = arg.strip_prefix("sleep:") {
            let ms: u64 = rest.parse().unwrap_or(200);
            std::thread::sleep(std::time::Duration::from_millis(ms));
        } else {
            // combo: ctrl+shift+t / alt+Tab / plain
            let parts: Vec<&str> = arg.split('+').collect();
            let mut mods: Vec<u8> = Vec::new();
            for p in &parts[..parts.len().saturating_sub(1)] {
                let sym = match *p {
                    "ctrl" => 0xffe3, "alt" => 0xffe9,
                    "shift" => 0xffe1, "super" => 0xffeb,
                    _ => continue,
                };
                if let Some(c) = code_for(sym) { mods.push(c); }
            }
            let key = parts[parts.len() - 1];
            if let Some(sym) = keysym(key) {
                if let Some(code) = code_for(sym) {
                    for m in &mods { press(*m, true); }
                    press(code, true);
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    press(code, false);
                    for m in mods.iter().rev() { press(*m, false); }
                    println!("KEY {}", arg);
                } else {
                    println!("KEY_NOMAP {}", arg);
                }
            } else {
                println!("KEY_UNKNOWN {}", arg);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(140));
    }
}
