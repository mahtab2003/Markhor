// SPDX-License-Identifier: GPL-3.0-or-later
//! End-to-end Secret Service round-trip on a private
//! session bus: the exact calls libsecret/secret-tool
//! make (OpenSession plain, CreateCollection via Prompt,
//! CreateItem, SearchItems, GetSecrets, Lock, Unlock via
//! Prompt, Delete), plus restart persistence and the
//! no-plaintext-on-disk check. secret-tool itself is not
//! installed in the build VM; scripts/secrets-proof.sh
//! drives the same flow with gdbus and uses secret-tool
//! when present.

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader};
use std::os::unix::fs::PermissionsExt as _;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

const DEST: &str = "org.freedesktop.secrets";
const SVC: &str = "/org/freedesktop/secrets";

struct Harness {
    bus: Child,
    daemon: Option<Child>,
    addr: String,
    dir: std::path::PathBuf,
    keyring: std::path::PathBuf,
}

impl Drop for Harness {
    fn drop(&mut self) {
        if let Some(mut d) = self.daemon.take() {
            let _ = d.kill();
            let _ = d.wait();
        }
        let _ = self.bus.kill();
        let _ = self.bus.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Harness {
    fn start_daemon(&mut self) {
        let daemon = Command::new(env!("CARGO_BIN_EXE_markhor-secrets"))
            .env("DBUS_SESSION_BUS_ADDRESS", &self.addr)
            .env("MARKHOR_SECRETS_FILE", &self.keyring)
            // Prompt command stands in for the password
            // sheet: stdout last line is the password.
            .env("MARKHOR_SECRETS_PROMPT_CMD", "printf 'test-keyring-pw\\n'")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn markhor-secrets");
        self.daemon = Some(daemon);
    }
    fn stop_daemon(&mut self) {
        if let Some(mut d) = self.daemon.take() {
            let _ = d.kill();
            let _ = d.wait();
        }
    }
}

fn call(
    conn: &zbus::blocking::Connection,
    path: &str,
    iface: &str,
    method: &str,
    body: &(impl serde::Serialize + zbus::zvariant::Type),
) -> zbus::Result<zbus::Message> {
    conn.call_method(Some(DEST), path, Some(iface), method, body)
}

fn wait_for<T, F: FnMut() -> Option<T>>(what: &str, mut f: F) -> T {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "timeout waiting for {}", what);
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn secret_service_round_trip_on_session_bus() {
    let dir = std::env::temp_dir().join(format!(
        "markhor-secrets-dbus-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let keyring = dir.join("keyring.json");

    let mut bus = Command::new("dbus-daemon")
        .args(["--session", "--print-address=1", "--print-pid=1", "--nofork"])
        .stdout(Stdio::piped())
        .spawn()
        .expect("dbus-daemon present");
    let mut lines = BufReader::new(bus.stdout.take().unwrap()).lines();
    let addr = lines.next().unwrap().unwrap();
    let _pid = lines.next().unwrap().unwrap();

    let mut h = Harness { bus, daemon: None, addr: addr.clone(), dir, keyring: keyring.clone() };
    h.start_daemon();
    let conn = zbus::blocking::connection::Builder::address(addr.as_str())
        .unwrap()
        .build()
        .expect("client connection");

    // Wait for the name to be owned.
    wait_for("org.freedesktop.secrets name", || {
        call(&conn, SVC, "org.freedesktop.Secret.Service", "ReadAlias", &("default",))
            .ok()
    });

    // OpenSession: plain works, DH is refused honestly.
    let msg = call(&conn, SVC, "org.freedesktop.Secret.Service", "OpenSession",
        &("plain", Value::from(""))).unwrap();
    let (_out, session): (OwnedValue, OwnedObjectPath) =
        msg.body().deserialize().unwrap();
    assert!(session.as_str().starts_with("/org/freedesktop/secrets/session/"));
    let dh = call(&conn, SVC, "org.freedesktop.Secret.Service", "OpenSession",
        &("dh-ietf1024-sha256-aes128-cbc-pkcs7", Value::from(vec![0u8; 8])));
    assert!(dh.is_err(), "DH session must be refused, not faked");

    // CreateCollection on a fresh keyring goes through a
    // Prompt (set + confirm password via prompt command).
    let mut props: HashMap<String, OwnedValue> = HashMap::new();
    props.insert(
        "org.freedesktop.Secret.Collection.Label".into(),
        OwnedValue::try_from(Value::from("Work")).unwrap(),
    );
    let msg = call(&conn, SVC, "org.freedesktop.Secret.Service",
        "CreateCollection", &(props, "work")).unwrap();
    let (coll, prompt): (OwnedObjectPath, OwnedObjectPath) =
        msg.body().deserialize().unwrap();
    assert_eq!(coll.as_str(), "/");
    assert!(prompt.as_str().contains("/prompt/"), "prompt: {}", prompt);
    call(&conn, prompt.as_str(), "org.freedesktop.Secret.Prompt",
        "Prompt", &("",)).unwrap();
    let coll = wait_for("work collection after prompt", || {
        let m = call(&conn, SVC, "org.freedesktop.Secret.Service",
            "ReadAlias", &("work",)).ok()?;
        let p: OwnedObjectPath = m.body().deserialize().ok()?;
        if p.as_str() == "/" { None } else { Some(p) }
    });
    // Default Login collection was created with the keyring.
    let msg = call(&conn, SVC, "org.freedesktop.Secret.Service",
        "ReadAlias", &("default",)).unwrap();
    let default_coll: OwnedObjectPath = msg.body().deserialize().unwrap();
    assert_ne!(default_coll.as_str(), "/");

    // CreateItem + SearchItems + GetSecrets.
    let mut iprops: HashMap<String, OwnedValue> = HashMap::new();
    iprops.insert("org.freedesktop.Secret.Item.Label".into(),
        OwnedValue::try_from(Value::from("Mail password")).unwrap());
    let mut attrs: HashMap<String, String> = HashMap::new();
    attrs.insert("service".into(), "mail".into());
    attrs.insert("user".into(), "alex".into());
    iprops.insert("org.freedesktop.Secret.Item.Attributes".into(),
        OwnedValue::try_from(Value::from(attrs.clone())).unwrap());
    let secret = (session.clone(), Vec::<u8>::new(),
        b"s3cr3t-mail-pw".to_vec(), "text/plain".to_string());
    let msg = call(&conn, coll.as_str(), "org.freedesktop.Secret.Collection",
        "CreateItem", &(iprops, secret, true)).unwrap();
    let (item, prompt): (OwnedObjectPath, OwnedObjectPath) =
        msg.body().deserialize().unwrap();
    assert_eq!(prompt.as_str(), "/");
    assert!(item.as_str().starts_with(coll.as_str()));

    let msg = call(&conn, SVC, "org.freedesktop.Secret.Service",
        "SearchItems", &(attrs.clone(),)).unwrap();
    let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
        msg.body().deserialize().unwrap();
    assert_eq!(unlocked, vec![item.clone()]);
    assert!(locked.is_empty());

    let msg = call(&conn, SVC, "org.freedesktop.Secret.Service",
        "GetSecrets", &(vec![item.clone()], session.clone())).unwrap();
    let secrets: HashMap<OwnedObjectPath,
        (OwnedObjectPath, Vec<u8>, Vec<u8>, String)> =
        msg.body().deserialize().unwrap();
    assert_eq!(secrets[&item].2, b"s3cr3t-mail-pw");

    // Item properties.
    let msg = call(&conn, item.as_str(), "org.freedesktop.DBus.Properties",
        "Get", &("org.freedesktop.Secret.Item", "Label")).unwrap();
    let label: OwnedValue = msg.body().deserialize().unwrap();
    assert_eq!(String::try_from(label).unwrap(), "Mail password");

    // No plaintext secret/password on disk; mode 0600.
    let on_disk = std::fs::read_to_string(&keyring).unwrap();
    assert!(!on_disk.contains("s3cr3t-mail-pw"));
    assert!(!on_disk.contains("test-keyring-pw"));
    let mode = std::fs::metadata(&keyring).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    // Lock: search reports locked, GetSecrets is refused.
    call(&conn, SVC, "org.freedesktop.Secret.Service", "Lock",
        &(vec![coll.clone()],)).unwrap();
    let msg = call(&conn, SVC, "org.freedesktop.Secret.Service",
        "SearchItems", &(attrs.clone(),)).unwrap();
    let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
        msg.body().deserialize().unwrap();
    assert!(unlocked.is_empty());
    assert_eq!(locked, vec![item.clone()]);
    let refused = call(&conn, SVC, "org.freedesktop.Secret.Service",
        "GetSecrets", &(vec![item.clone()], session.clone()));
    assert!(refused.is_err(), "locked GetSecrets must fail");

    // Unlock via Prompt, then the secret reads again.
    let msg = call(&conn, SVC, "org.freedesktop.Secret.Service", "Unlock",
        &(vec![item.clone()],)).unwrap();
    let (_u, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) =
        msg.body().deserialize().unwrap();
    assert!(prompt.as_str().contains("/prompt/"));
    call(&conn, prompt.as_str(), "org.freedesktop.Secret.Prompt",
        "Prompt", &("",)).unwrap();
    wait_for("unlocked search", || {
        let m = call(&conn, SVC, "org.freedesktop.Secret.Service",
            "SearchItems", &(attrs.clone(),)).ok()?;
        let (u, _l): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
            m.body().deserialize().ok()?;
        if u.is_empty() { None } else { Some(()) }
    });

    // Restart: locked again, secret persists after unlock.
    h.stop_daemon();
    std::thread::sleep(Duration::from_millis(300));
    h.start_daemon();
    wait_for("daemon restart", || {
        call(&conn, SVC, "org.freedesktop.Secret.Service", "ReadAlias",
            &("work",)).ok()
    });
    let msg = call(&conn, SVC, "org.freedesktop.Secret.Service",
        "SearchItems", &(attrs.clone(),)).unwrap();
    let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
        msg.body().deserialize().unwrap();
    assert!(unlocked.is_empty() && locked == vec![item.clone()]);
    let msg = call(&conn, SVC, "org.freedesktop.Secret.Service", "Unlock",
        &(vec![coll.clone()],)).unwrap();
    let (_u, prompt): (Vec<OwnedObjectPath>, OwnedObjectPath) =
        msg.body().deserialize().unwrap();
    call(&conn, prompt.as_str(), "org.freedesktop.Secret.Prompt",
        "Prompt", &("",)).unwrap();
    // New session after restart.
    let msg = call(&conn, SVC, "org.freedesktop.Secret.Service", "OpenSession",
        &("plain", Value::from(""))).unwrap();
    let (_o, session2): (OwnedValue, OwnedObjectPath) =
        msg.body().deserialize().unwrap();
    let value = wait_for("secret after restart+unlock", || {
        let m = call(&conn, item.as_str(), "org.freedesktop.Secret.Item",
            "GetSecret", &(session2.clone(),)).ok()?;
        let s: (OwnedObjectPath, Vec<u8>, Vec<u8>, String) =
            m.body().deserialize().ok()?;
        Some(s.2)
    });
    assert_eq!(value, b"s3cr3t-mail-pw");

    // Delete item and collection.
    call(&conn, item.as_str(), "org.freedesktop.Secret.Item", "Delete",
        &()).unwrap();
    let msg = call(&conn, SVC, "org.freedesktop.Secret.Service",
        "SearchItems", &(attrs,)).unwrap();
    let (unlocked, locked): (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) =
        msg.body().deserialize().unwrap();
    assert!(unlocked.is_empty() && locked.is_empty());
    call(&conn, coll.as_str(), "org.freedesktop.Secret.Collection",
        "Delete", &()).unwrap();
    let msg = call(&conn, SVC, "org.freedesktop.Secret.Service",
        "ReadAlias", &("work",)).unwrap();
    let gone: OwnedObjectPath = msg.body().deserialize().unwrap();
    assert_eq!(gone.as_str(), "/");
}
