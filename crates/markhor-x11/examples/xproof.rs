// SPDX-License-Identifier: GPL-3.0-or-later
//! xproof — minimal xdotool/xprop subset for the proof gates,
//! used when the sandbox lacks those tools (rootfs reset before
//! the apt replay restores them). Dispatches on argv[0]: symlink
//! it as `xdotool` and `xprop`. Real XTest fake input, real
//! property reads — same semantics the scripts rely on, nothing
//! simulated. Supported:
//!   xdotool search --name PAT | --class PAT
//!   xdotool windowactivate|windowfocus|windowclose WID
//!   xdotool mousemove X Y [click|mousedown|mouseup N]...
//!   xdotool click|mousedown|mouseup N
//!   xdotool key [--repeat N] KEY...   (Tab, shift+Tab, Return,
//!     Escape, space, BackSpace, Delete, arrows, Home, End,
//!     ctrl+X, super+X, alt+X, F1-F12, single chars)
//!   xdotool type TEXT
//!   xdotool getwindowgeometry [--shell] WID
//!   xprop -root PROP... | -id WID PROP... | -name NAME PROP...
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{Atom, AtomEnum, ConnectionExt as _, EventMask, PropMode};
use x11rb::protocol::xtest::ConnectionExt as _;

type Conn = markhor_x11::Conn;

fn root_of(conn: &Conn) -> u32 {
    conn.setup().roots[0].root
}

fn get_prop(conn: &Conn, win: u32, name: &str) -> Option<(Atom, u8, Vec<u8>)> {
    let atom = conn.intern_atom(false, name.as_bytes()).ok()?.reply().ok()?.atom;
    let r = conn
        .get_property(false, win, atom, AtomEnum::ANY, 0, 1 << 20)
        .ok()?
        .reply()
        .ok()?;
    if r.type_ == 0 {
        return None;
    }
    Some((r.type_, r.format, r.value))
}

fn prop_string(conn: &Conn, win: u32, name: &str) -> Option<String> {
    get_prop(conn, win, name).map(|(_, _, v)| {
        String::from_utf8_lossy(&v).trim_end_matches('\0').to_string()
    })
}

fn all_windows(conn: &Conn, win: u32, out: &mut Vec<u32>) {
    out.push(win);
    if let Ok(c) = conn.query_tree(win) {
        if let Ok(r) = c.reply() {
            for ch in r.children {
                all_windows(conn, ch, out);
            }
        }
    }
}

/// Regex-lite: ^anchor, $anchor, else substring (what the
/// scripts use).
fn matches(pat: &str, text: &str) -> bool {
    let (mut p, mut a_start, mut a_end) = (pat, false, false);
    if let Some(s) = p.strip_prefix('^') {
        p = s;
        a_start = true;
    }
    if let Some(s) = p.strip_suffix('$') {
        p = s;
        a_end = true;
    }
    match (a_start, a_end) {
        (true, true) => text == p,
        (true, false) => text.starts_with(p),
        (false, true) => text.ends_with(p),
        (false, false) => text.contains(p),
    }
}

fn fake(conn: &Conn, kind: u8, detail: u8, x: i16, y: i16) {
    let root = root_of(conn);
    let _ = conn.xtest_fake_input(kind, detail, 0, root, x, y, 0);
    let _ = conn.flush();
}

fn pointer_xy(conn: &Conn) -> (i16, i16) {
    conn.query_pointer(root_of(conn))
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| (r.root_x, r.root_y))
        .unwrap_or((0, 0))
}

fn keycode_for(key: &str) -> Option<(u8, bool)> {
    // (evdev keycode, needs shift) — inverse of markhor-appkit decode.
    let named: &[(&str, u8)] = &[
        ("Escape", 9), ("BackSpace", 22), ("Tab", 23), ("Return", 36),
        ("space", 65), ("Left", 113), ("Right", 114), ("Up", 111),
        ("Down", 116), ("Delete", 119), ("Home", 110), ("End", 115),
        ("Page_Up", 112), ("Page_Down", 117), ("minus", 20), ("equal", 21),
        ("comma", 59), ("period", 60), ("slash", 61), ("semicolon", 47),
        ("apostrophe", 48), ("bracketleft", 34), ("bracketright", 35),
        ("backslash", 51), ("grave", 49),
    ];
    if let Some((_, c)) = named.iter().find(|(n, _)| *n == key) {
        return Some((*c, false));
    }
    if let Some(n) = key.strip_prefix('F').and_then(|s| s.parse::<u8>().ok()) {
        if (1..=12).contains(&n) {
            return Some((66 + n, false)); // F1=67
        }
    }
    let mut chars = key.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        for (row, base) in [("qwertyuiop", 24u8), ("asdfghjkl", 38), ("zxcvbnm", 52)] {
            if let Some(i) = row.find(c.to_ascii_lowercase()) {
                return Some((base + i as u8, c.is_ascii_uppercase()));
            }
        }
        if let Some(i) = "1234567890".find(c) {
            return Some((10 + i as u8, false));
        }
        let shifted = "!@#$%^&*()_+{}|:\"<>?~";
        let plain = "1234567890-=[]\\;',./`";
        if let Some(i) = shifted.find(c) {
            let p = plain.chars().nth(i).unwrap();
            return keycode_for(&p.to_string()).map(|(code, _)| (code, true));
        }
        return match c {
            ' ' => Some((65, false)),
            '-' => Some((20, false)),
            '=' => Some((21, false)),
            ',' => Some((59, false)),
            '.' => Some((60, false)),
            '/' => Some((61, false)),
            ';' => Some((47, false)),
            '\'' => Some((48, false)),
            '[' => Some((34, false)),
            ']' => Some((35, false)),
            '\\' => Some((51, false)),
            '`' => Some((49, false)),
            _ => None,
        };
    }
    None
}

fn send_key(conn: &Conn, spec: &str) {
    let mut mods: Vec<u8> = Vec::new();
    let mut key = spec;
    loop {
        if let Some(rest) = key.strip_prefix("shift+") {
            mods.push(50);
            key = rest;
        } else if let Some(rest) = key.strip_prefix("ctrl+") {
            mods.push(37);
            key = rest;
        } else if let Some(rest) = key.strip_prefix("alt+") {
            mods.push(64);
            key = rest;
        } else if let Some(rest) = key.strip_prefix("super+") {
            mods.push(133);
            key = rest;
        } else {
            break;
        }
    }
    let Some((code, shift)) = keycode_for(key) else {
        eprintln!("xproof: unknown key {spec}");
        std::process::exit(1);
    };
    if shift && !mods.contains(&50) {
        mods.push(50);
    }
    let (x, y) = pointer_xy(conn);
    for m in &mods {
        fake(conn, 2, *m, x, y);
    }
    fake(conn, 2, code, x, y);
    std::thread::sleep(std::time::Duration::from_millis(30));
    fake(conn, 3, code, x, y);
    for m in mods.iter().rev() {
        fake(conn, 3, *m, x, y);
    }
    std::thread::sleep(std::time::Duration::from_millis(30));
}

fn xdotool(conn: &Conn, args: &[String]) {
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "search" => {
                let (mut name, mut class) = (None, None);
                i += 1;
                while i < args.len() {
                    match args[i].as_str() {
                        "--name" => {
                            name = args.get(i + 1).cloned();
                            i += 2;
                        }
                        "--class" => {
                            class = args.get(i + 1).cloned();
                            i += 2;
                        }
                        _ => i += 1,
                    }
                }
                let mut wins = Vec::new();
                all_windows(conn, root_of(conn), &mut wins);
                let mut found = false;
                for w in wins {
                    let hit = if let Some(pat) = &name {
                        let n = prop_string(conn, w, "_NET_WM_NAME")
                            .or_else(|| prop_string(conn, w, "WM_NAME"))
                            .unwrap_or_default();
                        matches(pat, &n)
                    } else if let Some(pat) = &class {
                        let c = prop_string(conn, w, "WM_CLASS").unwrap_or_default();
                        c.split('\0').any(|part| matches(pat, part))
                    } else {
                        false
                    };
                    if hit {
                        println!("{w}");
                        found = true;
                    }
                }
                if !found {
                    std::process::exit(1);
                }
            }
            "windowactivate" | "windowfocus" => {
                let wid: u32 = args[i + 1].parse().unwrap_or(0);
                let _ = conn.set_input_focus(x11rb::protocol::xproto::InputFocus::PARENT, wid, 0u32);
                let _ = conn.flush();
                i += 2;
            }
            "windowclose" => {
                let wid: u32 = args[i + 1].parse().unwrap_or(0);
                let wm_protocols = conn.intern_atom(false, b"WM_PROTOCOLS").unwrap().reply().unwrap().atom;
                let wm_delete = conn.intern_atom(false, b"WM_DELETE_WINDOW").unwrap().reply().unwrap().atom;
                let ev = x11rb::protocol::xproto::ClientMessageEvent {
                    response_type: 33,
                    format: 32,
                    sequence: 0,
                    window: wid,
                    type_: wm_protocols,
                    data: x11rb::protocol::xproto::ClientMessageData::from([wm_delete, 0, 0, 0, 0]),
                };
                let _ = conn.send_event(false, wid, EventMask::NO_EVENT, ev);
                let _ = conn.flush();
                i += 2;
            }
            "mousemove" => {
                let x: i32 = args[i + 1].parse().unwrap_or(0);
                let y: i32 = args[i + 2].parse().unwrap_or(0);
                // Warp alone generates the MotionNotify; an XTest
                // fake motion with detail 0 is RELATIVE and would
                // throw the pointer out of the window.
                let _ = conn.warp_pointer(0u32, root_of(conn), 0, 0, 0, 0, x as i16, y as i16);
                let _ = conn.flush();
                std::thread::sleep(std::time::Duration::from_millis(30));
                i += 3;
            }
            "click" | "mousedown" | "mouseup" => {
                let btn: u8 = args[i + 1].parse().unwrap_or(1);
                let (x, y) = pointer_xy(conn);
                if args[i] != "mouseup" {
                    fake(conn, 4, btn, x, y);
                    std::thread::sleep(std::time::Duration::from_millis(60));
                }
                if args[i] != "mousedown" {
                    std::thread::sleep(std::time::Duration::from_millis(40));
                    fake(conn, 5, btn, x, y);
                }
                i += 2;
            }
            "keydown" | "keyup" => {
                let code = match args[i + 1].as_str() {
                    "ctrl" | "Control" => 37,
                    "shift" | "Shift" => 50,
                    "alt" | "Alt" => 64,
                    "super" | "Super" => 133,
                    other => keycode_for(other).map(|(c, _)| c).unwrap_or(0),
                };
                let (x, y) = pointer_xy(conn);
                fake(conn, if args[i] == "keydown" { 2 } else { 3 }, code, x, y);
                i += 2;
            }
            "key" => {
                i += 1;
                let mut repeat = 1;
                if args.get(i).map(|s| s.as_str()) == Some("--repeat") {
                    repeat = args[i + 1].parse().unwrap_or(1);
                    i += 2;
                }
                while i < args.len() {
                    for _ in 0..repeat {
                        send_key(conn, &args[i]);
                    }
                    i += 1;
                }
            }
            "type" => {
                i += 1;
                if args.get(i).map(|s| s.as_str()) == Some("--delay") {
                    i += 2;
                }
                for c in args[i].chars() {
                    send_key(conn, &c.to_string());
                }
                i += 1;
            }
            "getwindowgeometry" => {
                let mut shell = false;
                i += 1;
                if args.get(i).map(|s| s.as_str()) == Some("--shell") {
                    shell = true;
                    i += 1;
                }
                let wid: u32 = args[i].parse().unwrap_or(0);
                let g = conn.get_geometry(wid).unwrap().reply().unwrap();
                let t = conn
                    .translate_coordinates(wid, root_of(conn), 0, 0)
                    .unwrap()
                    .reply()
                    .unwrap();
                if shell {
                    println!("WINDOW={wid}");
                    println!("X={}", t.dst_x);
                    println!("Y={}", t.dst_y);
                    println!("WIDTH={}", g.width);
                    println!("HEIGHT={}", g.height);
                    println!("SCREEN=0");
                } else {
                    println!("Window {wid}");
                    println!("  Position: {},{} (screen: 0)", t.dst_x, t.dst_y);
                    println!("  Geometry: {}x{}", g.width, g.height);
                }
                i += 1;
            }
            other => {
                eprintln!("xproof: unsupported xdotool command {other}");
                std::process::exit(1);
            }
        }
    }
}

fn atom_name(conn: &Conn, atom: Atom) -> String {
    conn.get_atom_name(atom)
        .ok()
        .and_then(|c| c.reply().ok())
        .map(|r| String::from_utf8_lossy(&r.name).to_string())
        .unwrap_or_else(|| format!("{atom}"))
}

fn xprop(conn: &Conn, args: &[String]) {
    let mut win = root_of(conn);
    let mut props: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-root" => i += 1,
            "-id" => {
                let v = &args[i + 1];
                win = if let Some(hex) = v.strip_prefix("0x") {
                    u32::from_str_radix(hex, 16).unwrap_or(0)
                } else {
                    v.parse().unwrap_or(0)
                };
                i += 2;
            }
            "-name" => {
                let name = args[i + 1].clone();
                let mut wins = Vec::new();
                all_windows(conn, root_of(conn), &mut wins);
                win = wins
                    .into_iter()
                    .find(|w| {
                        prop_string(conn, *w, "_NET_WM_NAME")
                            .or_else(|| prop_string(conn, *w, "WM_NAME"))
                            .map(|n| matches(&name, &n))
                            .unwrap_or(false)
                    })
                    .unwrap_or(0);
                i += 2;
            }
            other => {
                props.push(other.to_string());
                i += 1;
            }
        }
    }
    for prop in &props {
        match get_prop(conn, win, prop) {
            None => println!("{prop}:  not found."),
            Some((type_, format, value)) => {
                let tname = atom_name(conn, type_);
                if format == 8 {
                    let s = String::from_utf8_lossy(&value).to_string();
                    let parts: Vec<String> = s
                        .trim_end_matches('\0')
                        .split('\0')
                        .map(|p| format!("\"{p}\""))
                        .collect();
                    println!("{prop}({tname}) = {}", parts.join(", "));
                } else if format == 32 {
                    let vals: Vec<String> = value
                        .chunks_exact(4)
                        .map(|c| {
                            let v = u32::from_le_bytes([c[0], c[1], c[2], c[3]]);
                            if tname == "WINDOW" || prop.contains("WINDOW") || prop.contains("OVERLAY") {
                                format!("0x{v:x}")
                            } else {
                                format!("{v}")
                            }
                        })
                        .collect();
                    println!("{prop}({tname}) = {}", vals.join(", "));
                } else {
                    println!("{prop}({tname}) = {:?}", value);
                }
            }
        }
    }
    let _ = PropMode::REPLACE; // (keep import used across feature sets)
}

fn main() {
    let argv: Vec<String> = std::env::args().collect();
    let prog = argv
        .first()
        .map(|s| s.rsplit('/').next().unwrap_or(s).to_string())
        .unwrap_or_default();
    let (conn, _) = markhor_x11::connect().expect("connect to X server");
    if prog.contains("xprop") {
        xprop(&conn, &argv[1..]);
    } else if prog == "xwininfo" {
        // Subset: -root -tree | -id WID (geometry lines scripts parse).
        let mut wins = Vec::new();
        all_windows(&conn, root_of(&conn), &mut wins);
        if argv.iter().any(|a| a == "-tree") {
            for w in wins {
                let name = prop_string(&conn, w, "_NET_WM_NAME")
                    .or_else(|| prop_string(&conn, w, "WM_NAME"))
                    .unwrap_or_else(|| "(has no name)".to_string());
                let class = prop_string(&conn, w, "WM_CLASS").unwrap_or_default();
                if let Ok(g) = conn.get_geometry(w).map(|c| c.reply()) {
                    if let Ok(g) = g {
                        // Real xwininfo: 0x.. "name": ("class") WxH+X+Y
                        // (scripts regex the `"name": ()` form too).
                        let cls = class.split('\0').next().unwrap_or("");
                        if cls.is_empty() || cls == name {
                            println!("     0x{w:x} \"{name}\": ()  {}x{}+{}+{}", g.width, g.height, g.x, g.y);
                        } else {
                            println!("     0x{w:x} \"{name}\": (\"{cls}\")  {}x{}+{}+{}", g.width, g.height, g.x, g.y);
                        }
                    }
                }
            }
        } else if let Some(pos) = argv.iter().position(|a| a == "-id") {
            let v = &argv[pos + 1];
            let wid: u32 = if let Some(hex) = v.strip_prefix("0x") {
                u32::from_str_radix(hex, 16).unwrap_or(0)
            } else {
                v.parse().unwrap_or(0)
            };
            let g = conn.get_geometry(wid).unwrap().reply().unwrap();
            println!("xwininfo: Window id: 0x{wid:x}");
            println!("  Absolute upper-left X:  {}", g.x);
            println!("  Absolute upper-left Y:  {}", g.y);
            println!("  Width: {}", g.width);
            println!("  Height: {}", g.height);
        }
    } else if prog == "import" {
        // ImageMagick `import -window root out.png` subset.
        let out = argv.last().cloned().unwrap_or_default();
        let root = root_of(&conn);
        let g = conn.get_geometry(root).unwrap().reply().unwrap();
        let img = conn
            .get_image(
                x11rb::protocol::xproto::ImageFormat::Z_PIXMAP,
                root,
                0,
                0,
                g.width,
                g.height,
                u32::MAX,
            )
            .unwrap()
            .reply()
            .unwrap();
        // BGRX -> RGB
        let mut rgb = Vec::with_capacity((g.width as usize) * (g.height as usize) * 3);
        for px in img.data.chunks_exact(4) {
            rgb.extend_from_slice(&[px[2], px[1], px[0]]);
        }
        let file = std::fs::File::create(&out).expect("create png");
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), g.width as u32, g.height as u32);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&rgb).unwrap();
    } else {
        xdotool(&conn, &argv[1..]);
    }
    let _ = conn.flush();
}
