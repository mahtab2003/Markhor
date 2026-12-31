// SPDX-License-Identifier: GPL-3.0-or-later
//! StatusNotifierItem host (r100fix1, owner issue: ibus /
//! KDE Connect indicator windows floating as task windows).
//!
//! The panel registers org.kde.StatusNotifierWatcher on
//! the session bus; indicator apps register their item
//! instead of opening a window. Items render in the menu
//! bar status row; click sends Activate, right-click
//! ContextMenu, per the freedesktop SNI spec. XEmbed
//! tray icons are not supported (the WM hides those
//! windows instead); SNI covers KDE Connect, blueman,
//! NetworkManager applet and most modern indicators.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub struct SniItem {
    pub service: String,
    pub path: String,
    pub id: String,
    pub title: String,
    pub icon_name: String,
}

pub type Shared = Arc<Mutex<Vec<SniItem>>>;

struct Watcher {
    items: Shared,
    hosts: Arc<Mutex<Vec<String>>>,
}

#[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
impl Watcher {
    fn register_status_notifier_item(
        &mut self,
        service: &str,
        #[zbus(header)] header: zbus::message::Header<'_>,
        #[zbus(signal_context)] ctxt: zbus::object_server::SignalContext<'_>,
    ) {
        let sender = header
            .sender()
            .map(|s| s.to_string())
            .unwrap_or_default();
        // Spec: `service` is either a bus name (item at
        // /StatusNotifierItem) or an object path on the
        // sender's connection.
        let (bus, path) = if service.starts_with('/') {
            (sender.clone(), service.to_string())
        } else {
            (service.to_string(), "/StatusNotifierItem".to_string())
        };
        let item = read_item(&bus, &path).unwrap_or(SniItem {
            service: bus.clone(),
            path: path.clone(),
            id: String::new(),
            title: String::new(),
            icon_name: String::new(),
        });
        {
            let mut items = self.items.lock().unwrap();
            items.retain(|i| !(i.service == bus && i.path == path));
            items.push(item);
        }
        println!("PANEL_SNI_REGISTER service={} path={}", bus, path);
        markhor_core::log(
            "markhor-panel",
            &format!("PANEL_SNI_REGISTER service={} path={}", bus, path),
        );
        let _ = Self::status_notifier_item_registered(&ctxt, &format!("{}{}", bus, path));
    }

    fn register_status_notifier_host(
        &mut self,
        service: &str,
        #[zbus(signal_context)] ctxt: zbus::object_server::SignalContext<'_>,
    ) {
        self.hosts.lock().unwrap().push(service.to_string());
        let _ = Self::status_notifier_host_registered(&ctxt);
    }

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> Vec<String> {
        self.items
            .lock()
            .unwrap()
            .iter()
            .map(|i| format!("{}{}", i.service, i.path))
            .collect()
    }

    #[zbus(property)]
    fn is_status_notifier_host_registered(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn protocol_version(&self) -> i32 {
        0
    }

    #[zbus(signal)]
    async fn status_notifier_item_registered(
        ctxt: &zbus::object_server::SignalContext<'_>,
        service: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_item_unregistered(
        ctxt: &zbus::object_server::SignalContext<'_>,
        service: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn status_notifier_host_registered(
        ctxt: &zbus::object_server::SignalContext<'_>,
    ) -> zbus::Result<()>;
}

fn read_item(bus: &str, path: &str) -> Option<SniItem> {
    let conn = zbus::blocking::Connection::session().ok()?;
    let proxy = zbus::blocking::Proxy::new(
        &conn,
        bus,
        path,
        "org.kde.StatusNotifierItem",
    )
    .ok()?;
    let get = |name: &str| -> String {
        proxy
            .get_property::<String>(name)
            .unwrap_or_default()
    };
    Some(SniItem {
        service: bus.to_string(),
        path: path.to_string(),
        id: get("Id"),
        title: get("Title"),
        icon_name: get("IconName"),
    })
}

/// Start the watcher thread. Returns the shared item list
/// the panel polls; empty forever when there is no
/// session bus (honest no-op, logged once).
pub fn start() -> Shared {
    let items: Shared = Arc::new(Mutex::new(Vec::new()));
    let shared = items.clone();
    std::thread::spawn(move || {
        let hosts = Arc::new(Mutex::new(Vec::new()));
        let watcher = Watcher {
            items: shared.clone(),
            hosts,
        };
        let conn = match zbus::blocking::connection::Builder::session()
            .and_then(|b| b.name("org.kde.StatusNotifierWatcher"))
            .and_then(|b| b.serve_at("/StatusNotifierWatcher", watcher))
            .and_then(|b| b.build())
        {
            Ok(c) => c,
            Err(e) => {
                println!("PANEL_SNI_UNAVAILABLE {}", e);
                markhor_core::log(
                    "markhor-panel",
                    &format!("PANEL_SNI_UNAVAILABLE {}", e),
                );
                return;
            }
        };
        println!("PANEL_SNI_WATCHER ready");
        markhor_core::log("markhor-panel", "PANEL_SNI_WATCHER ready");
        // Prune items whose bus name disappears.
        let mut known: HashMap<String, ()> = HashMap::new();
        loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let services: Vec<String> = shared
                .lock()
                .unwrap()
                .iter()
                .map(|i| i.service.clone())
                .collect();
            for svc in services {
                if known.contains_key(&svc) {
                    continue;
                }
                known.insert(svc.clone(), ());
            }
            let mut dead = Vec::new();
            for svc in known.keys() {
                let alive = zbus::blocking::Proxy::new(
                    &conn,
                    "org.freedesktop.DBus",
                    "/org/freedesktop/DBus",
                    "org.freedesktop.DBus",
                )
                .and_then(|p| {
                    p.call::<_, _, bool>("NameHasOwner", &(svc.as_str(),))
                })
                .unwrap_or(false);
                if !alive {
                    dead.push(svc.clone());
                }
            }
            if !dead.is_empty() {
                for svc in &dead {
                    known.remove(svc);
                    println!("PANEL_SNI_UNREGISTER service={}", svc);
                }
                shared
                    .lock()
                    .unwrap()
                    .retain(|i| !dead.contains(&i.service));
            }
            // Refresh titles/icons (apps change state).
            let snapshot: Vec<(String, String)> = shared
                .lock()
                .unwrap()
                .iter()
                .map(|i| (i.service.clone(), i.path.clone()))
                .collect();
            for (bus, path) in snapshot {
                if let Some(fresh) = read_item(&bus, &path) {
                    let mut items = shared.lock().unwrap();
                    if let Some(slot) = items
                        .iter_mut()
                        .find(|i| i.service == bus && i.path == path)
                    {
                        *slot = fresh;
                    }
                }
            }
        }
    });
    items
}

/// Send Activate / ContextMenu to an item (worker thread:
/// a hung indicator must never freeze the panel).
pub fn activate(item: &SniItem, x: i32, y: i32, context: bool) {
    let (bus, path) = (item.service.clone(), item.path.clone());
    std::thread::spawn(move || {
        let method = if context { "ContextMenu" } else { "Activate" };
        let result = zbus::blocking::Connection::session().and_then(|conn| {
            let proxy = zbus::blocking::Proxy::new(
                &conn,
                bus.as_str(),
                path.as_str(),
                "org.kde.StatusNotifierItem",
            )?;
            proxy.call::<_, _, ()>(method, &(x, y))
        });
        match result {
            Ok(()) => println!("PANEL_SNI_{} service={}", method.to_uppercase(), bus),
            Err(e) => println!("PANEL_SNI_{}_FAIL service={} {}", method.to_uppercase(), bus, e),
        }
    });
}
