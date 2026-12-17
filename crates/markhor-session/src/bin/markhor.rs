// SPDX-License-Identifier: GPL-3.0-or-later
//! `markhor` — the session entry point referenced by the xsessions file.
//! `markhor start` execs markhor-session; `markhor version` prints the version.

use std::os::unix::process::CommandExt;

fn main() {
    let arg = std::env::args().nth(1).unwrap_or_else(|| "start".into());
    match arg.as_str() {
        "version" | "--version" | "-V" => {
            println!("markhor {}", markhor_core::version());
        }
        "start" => {
            let err = std::process::Command::new("markhor-session").exec();
            eprintln!("[markhor] failed to exec markhor-session: {}", err);
            std::process::exit(1);
        }
        other => {
            eprintln!("markhor: unknown command '{}' (use: start | version)", other);
            std::process::exit(2);
        }
    }
}
