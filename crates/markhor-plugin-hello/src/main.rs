// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-plugin-hello — the example Markhor plugin. A plugin is any
//! separate process listed in ~/.config/markhor/plugins.toml; the
//! session supervises it and gives it MARKHOR_PLUGIN_NAME. This one
//! registers with the session over IPC and stays alive, re-registering
//! if the session restarts. Real plugins can expose their own IPC
//! sockets the same way (see docs/DEVELOPMENT.md).

fn main() {
    let name = std::env::var("MARKHOR_PLUGIN_NAME").unwrap_or_else(|_| "hello".into());
    loop {
        match markhor_ipc::call("session", &serde_json::json!({"cmd": "register-plugin", "name": name})) {
            Ok(_) => {
                println!("PLUGIN_REGISTERED name={}", name);
                markhor_core::log("markhor-plugin-hello", &format!("PLUGIN_REGISTERED name={}", name));
                break;
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(500)),
        }
    }
    // Stay alive (supervised); re-register periodically in case the
    // session restarted and lost the registry.
    loop {
        std::thread::sleep(std::time::Duration::from_secs(30));
        let _ = markhor_ipc::call("session", &serde_json::json!({"cmd": "register-plugin", "name": name}));
    }
}
