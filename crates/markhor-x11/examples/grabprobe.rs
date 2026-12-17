// SPDX-License-Identifier: GPL-3.0-or-later
//! Isolation probe for the click-to-focus pattern: connection A is an
//! "app" window selecting ButtonPress; connection B is the "WM" that
//! holds a SYNC passive grab on it and replays. Run under Xvfb and
//! click the window with xdotool; watch which connection gets what.
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;

fn main() {
    let owner_events = std::env::var("OWNER_EVENTS").map(|v| v == "1").unwrap_or(true);
    // App connection.
    let (app, screen) = markhor_x11::connect().expect("app connect");
    let root = markhor_x11::root(&app, screen);
    let win = markhor_x11::create_window(
        &app,
        root,
        100,
        100,
        300,
        300,
        EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::EXPOSURE,
        false,
    )
    .expect("app window");
    markhor_x11::set_str_property(&app, win, AtomEnum::WM_NAME.into(), AtomEnum::STRING.into(), "grab-probe");
    let _ = app.map_window(win);
    app.flush().unwrap();
    println!("APP window={:#x}", win);

    // WM connection: sync passive grab, dwm style.
    let (wm, _s2) = markhor_x11::connect().expect("wm connect");
    // Optional: a compositor in the WM connection (redirect + overlay
    // + empty input shape), mirroring markhor-wm's comp::init.
    if std::env::var("COMP").is_ok() {
        use x11rb::protocol::composite::{self, Redirect};
        use x11rb::protocol::xfixes;
        composite::redirect_subwindows(&wm, root, Redirect::MANUAL).expect("redirect");
        let overlay = composite::get_overlay_window(&wm, root)
            .expect("overlay cookie")
            .reply()
            .expect("overlay reply")
            .overlay_win;
        if !std::env::var("NOSHAPE").is_ok() {
            // Shape BEFORE mapping (markhor-wm's comp.rs order: the
            // shape-after-map variant left the overlay swallowing
            // every pointer event, so no grab ever activated).
            let empty = wm.generate_id().expect("region id");
            xfixes::create_region(&wm, empty, &[]).expect("create region");
            xfixes::set_window_shape_region(&wm, overlay, x11rb::protocol::shape::SK::INPUT, 0, 0, empty)
                .expect("set shape");
        }
        let _ = wm.map_window(overlay);
        wm.flush().unwrap();
        println!("WM compositor on, overlay={:#x}", overlay);
    }
    // Optional: reparent the app window into a WM frame that also
    // selects ButtonPress (mirrors markhor-wm's framing).
    if std::env::var("REPARENT").is_ok() {
        let frame = markhor_x11::create_window(
            &wm,
            root,
            100,
            72,
            300,
            328,
            EventMask::BUTTON_PRESS | EventMask::STRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
            false,
        )
        .expect("frame");
        let _ = wm.reparent_window(win, frame, 0, 28);
        let _ = wm.map_window(frame);
        wm.flush().unwrap();
        println!("WM reparented app into frame={:#x}", frame);
    }
    let replay = std::env::var("REPLAY").map(|v| v != "0").unwrap_or(true);
    let nograb = std::env::var("NOGRAB").is_ok();
    if nograb {
        println!("WM no grab (shape test)");
    } else {
    let sync = std::env::var("SYNC").map(|v| v != "0").unwrap_or(true);
    let mode = if sync { GrabMode::SYNC } else { GrabMode::ASYNC };
    wm.grab_button(
        owner_events,
        win,
        EventMask::BUTTON_PRESS,
        mode,
        mode,
        0u32,
        0u32,
        ButtonIndex::M1,
        ModMask::ANY,
    )
    .expect("grab");
    wm.flush().unwrap();
    println!("WM grab placed owner_events={}", owner_events);
    }

    // Event loops on threads.
    let app_thread = std::thread::spawn(move || loop {
        match app.wait_for_event() {
            Ok(Event::ButtonPress(_)) => println!("APP got ButtonPress"),
            Ok(Event::ButtonRelease(_)) => println!("APP got ButtonRelease"),
            Ok(_) => {}
            Err(e) => {
                println!("APP connection ended: {:?}", e);
                break;
            }
        }
    });
    loop {
        match wm.wait_for_event() {
            Ok(Event::ButtonPress(e)) => {
                if nograb {
                    println!("WM got ButtonPress event={:#x} (no grab? unexpected)", e.event);
                } else if replay {
                    println!("WM got ButtonPress event={:#x}; replaying", e.event);
                    let _ = wm.allow_events(Allow::REPLAY_POINTER, Time::CURRENT_TIME);
                } else {
                    println!("WM got ButtonPress event={:#x}; NO replay (async test)", e.event);
                }
                let _ = wm.flush();
            }
            Ok(_) => {}
            Err(e) => {
                println!("WM connection ended: {:?}", e);
                break;
            }
        }
    }
    let _ = app_thread.join();
}
