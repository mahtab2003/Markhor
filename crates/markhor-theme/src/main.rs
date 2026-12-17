// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-theme daemon: owns the _XSETTINGS_S0 selection and publishes the
//! active theme to GTK applications (theme name, font, icon theme, cursor
//! theme + size, double-click time, animations on/off, scrollbar
//! behaviour, dark preference).
//! When theme.toml changes on disk the settings blob is
//! republished with a bumped serial, so running GTK apps update
//! live — this is the mechanism the Settings appearance page drives.

use markhor_theme::Theme;

/// v0.0.233: regenerate the token GTK theme files
/// (audit E2.3). Parse-gated inside install_gtk_theme;
/// a failure keeps the previous files and is logged,
/// never fatal to the XSETTINGS daemon.
fn regen_gtk(theme: &Theme) {
    if let Ok(home) = std::env::var("HOME") {
        let m = theme.metrics();
        match markhor_theme::gtk::install_gtk_theme(
            std::path::Path::new(&home), theme, &m)
        {
            Ok(line) => {
                markhor_core::log("markhor-theme", &line);
                println!("{}", line);
            }
            Err(e) => {
                markhor_core::log("markhor-theme",
                    &format!("GTK_THEME_FAIL {} (previous files kept)", e));
                println!("GTK_THEME_FAIL {}", e);
            }
        }
    }
}
use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;

fn main() {
    let (conn, screen) = match markhor_x11::connect() {
        Ok(v) => v,
        Err(e) => {
            markhor_core::log("markhor-theme", &format!("connect failed: {}", e));
            std::process::exit(1);
        }
    };
    let root = markhor_x11::root(&conn, screen);
    let sel_atom = conn
        .intern_atom(false, b"_XSETTINGS_S0")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    let settings_atom = conn
        .intern_atom(false, b"_XSETTINGS_SETTINGS")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    let manager_atom = conn
        .intern_atom(false, b"MANAGER")
        .unwrap()
        .reply()
        .unwrap()
        .atom;

    let owner = conn.generate_id().unwrap();
    conn.create_window(
        0,
        owner,
        root,
        -100,
        -100,
        1,
        1,
        0,
        WindowClass::INPUT_OUTPUT,
        0,
        &CreateWindowAux::new().override_redirect(1),
    )
    .unwrap();
    conn.set_selection_owner(owner, sel_atom, Time::CURRENT_TIME)
        .unwrap();

    let mut serial = 1u32;
    let mut theme = Theme::load();
    regen_gtk(&theme);
    let blob = markhor_theme::xsettings_blob(&theme, serial);
    conn.change_property(PropMode::REPLACE, owner, settings_atom, settings_atom, 8, blob.len() as u32, &blob)
        .unwrap();
    // Announce MANAGER client message on root.
    let ev = ClientMessageEvent::new(
        32,
        root,
        manager_atom,
        [0, sel_atom, owner, 0, 0],
    );
    conn.send_event(false, root, EventMask::STRUCTURE_NOTIFY, ev).unwrap();
    conn.flush().unwrap();
    markhor_core::log(
        "markhor-theme",
        &format!("XSETTINGS_OK owner={} theme={}", owner, markhor_theme::gtk::effective_gtk_theme(&theme, &theme.metrics())),
    );
    println!("XSETTINGS_OK owner={}", owner);

    // Poll theme.toml AND metrics.toml for changes; republish on
    // change (font size lives in metrics.toml and must reach running
    // GTK applications live).
    let path = markhor_core::config_file("theme.toml");
    let mpath = markhor_core::config_file("metrics.toml");
    let mut last = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
    let mut mlast = std::fs::metadata(&mpath).and_then(|m| m.modified()).ok();
    loop {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let now = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        let mnow = std::fs::metadata(&mpath).and_then(|m| m.modified()).ok();
        if now != last || mnow != mlast {
            last = now;
            mlast = mnow;
            serial += 1;
            theme = Theme::load();
            regen_gtk(&theme);
            let blob = markhor_theme::xsettings_blob(&theme, serial);
            let _ = conn.change_property(
                PropMode::REPLACE,
                owner,
                settings_atom,
                settings_atom,
                8,
                blob.len() as u32,
                &blob,
            );
            let _ = conn.flush();
            markhor_core::log(
                "markhor-theme",
                &format!("XSETTINGS_UPDATED serial={} theme={}", serial, markhor_theme::gtk::effective_gtk_theme(&theme, &theme.metrics())),
            );
            println!("XSETTINGS_UPDATED serial={}", serial);
        }
    }
}
