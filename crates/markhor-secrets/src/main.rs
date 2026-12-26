// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-secrets: Markhor's own Secret Service daemon
//! (org.freedesktop.secrets on the session bus), the
//! gnome-keyring replacement the session previously had to
//! suppress autostart for without a substitute.
//!
//! Implemented subset (freedesktop Secret Service API):
//! Service OpenSession("plain")/SearchItems/Unlock/Lock/
//! GetSecrets/CreateCollection/ReadAlias/SetAlias +
//! Collections property and Collection* signals;
//! Collection SearchItems/CreateItem/Delete + Items/Label/
//! Locked/Created/Modified; Item Delete/GetSecret/
//! SetSecret + Locked/Attributes/Label/Created/Modified/
//! Type; Session Close; Prompt Prompt/Dismiss/Completed.
//! That is the surface libsecret/secret-tool and typical
//! apps (browsers, mail, NM) use.
//!
//! Unlock: password prompt sheet (markhor-portal
//! --password, mac-style) driven through the Prompt
//! object; or a password fed at startup on stdin
//! (MARKHOR_SECRETS_UNLOCK_STDIN=1 — the PAM/greeter
//! integration point: a PAM module or session script can
//! pipe the login password, never via argv) or, for
//! tests/headless only, MARKHOR_SECRETS_PASSWORD.
//! MARKHOR_SECRETS_PROMPT_CMD overrides the prompt
//! command (stdout last line = password; tests).
//!
//! Honest limits: "dh-ietf1024-sha256-aes128-cbc-pkcs7"
//! sessions are refused (plain only — the session bus is
//! already same-user; clients that insist on DH, e.g.
//! python-secretstorage defaults, will not connect);
//! one password unlocks all collections; no import of
//! gnome-keyring/KWallet stores; no D-Bus activation file
//! is shipped because gnome-keyring owns that path in
//! /usr/share/dbus-1/services (dpkg file conflict) —
//! markhor-session starts this daemon first instead, and
//! docs/SECRET-SERVICE-AND-GREETER.md gives the optional
//! user-level activation override. Secrets are never
//! logged; log lines carry event codes and counts only.

use std::collections::{BTreeMap, HashSet};
use std::io::Read as _;
use std::sync::{Arc, Mutex};

use markhor_secrets::{default_path, Store, StoreError};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zeroize::Zeroize as _;

const SERVICE_PATH: &str = "/org/freedesktop/secrets";

#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.freedesktop.Secret.Error")]
enum SecretError {
    #[zbus(error)]
    ZBus(zbus::Error),
    IsLocked(String),
    NoSession(String),
    NoSuchObject(String),
    AlreadyExists(String),
}

impl From<StoreError> for SecretError {
    fn from(e: StoreError) -> Self {
        match e {
            StoreError::Locked => SecretError::IsLocked("keyring is locked".into()),
            StoreError::NoSuchCollection | StoreError::NoSuchItem => {
                SecretError::NoSuchObject("no such object".into())
            }
            other => SecretError::ZBus(zbus::Error::Failure(other.to_string())),
        }
    }
}

type SecretTuple = (OwnedObjectPath, Vec<u8>, Vec<u8>, String);
type Props = std::collections::HashMap<String, OwnedValue>;

fn coll_path(id: &str) -> String {
    format!("{}/collection/{}", SERVICE_PATH, id)
}
fn item_path(coll: &str, item: &str) -> String {
    format!("{}/collection/{}/{}", SERVICE_PATH, coll, item)
}
fn alias_path(alias: &str) -> String {
    format!("{}/aliases/{}", SERVICE_PATH, alias)
}
fn root_path() -> OwnedObjectPath {
    OwnedObjectPath::try_from("/").unwrap()
}
fn op(p: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(p).unwrap_or_else(|_| root_path())
}
fn ov<T>(v: T) -> OwnedValue
where
    Value<'static>: From<T>,
{
    OwnedValue::try_from(Value::from(v)).expect("owned value")
}

struct Shared {
    store: Mutex<Store>,
    conn: Mutex<Option<zbus::blocking::Connection>>,
    sessions: Mutex<HashSet<String>>,
    next_id: Mutex<u64>,
}

impl Shared {
    fn next(&self, prefix: &str) -> String {
        let mut n = self.next_id.lock().unwrap();
        *n += 1;
        format!("{}{}", prefix, *n)
    }
    fn conn(&self) -> Option<zbus::blocking::Connection> {
        self.conn.lock().unwrap().clone()
    }
    fn emit(&self, path: &str, iface: &str, signal: &str, body: &(bool, OwnedValue)) {
        if let Some(conn) = self.conn() {
            let _ = conn.emit_signal(None::<&str>, path, iface, signal, body);
        }
    }
    fn emit_path(&self, path: &str, iface: &str, signal: &str, arg: &str) {
        if let Some(conn) = self.conn() {
            let _ = conn.emit_signal(None::<&str>, path, iface, signal, &op(arg));
        }
    }
}

fn log(msg: &str) {
    println!("{}", msg);
    markhor_core::log("markhor-secrets", msg);
}

// ---- Object registration -------------------------------------------

fn register_collection(shared: &Arc<Shared>, coll_id: &str) {
    if let Some(conn) = shared.conn() {
        let obj = CollectionObj {
            shared: shared.clone(),
            id: coll_id.to_string(),
        };
        let _ = conn.object_server().at(coll_path(coll_id), obj);
    }
}
fn register_item(shared: &Arc<Shared>, coll_id: &str, item_id: &str) {
    if let Some(conn) = shared.conn() {
        let obj = ItemObj {
            shared: shared.clone(),
            coll: coll_id.to_string(),
            id: item_id.to_string(),
        };
        let _ = conn.object_server().at(item_path(coll_id, item_id), obj);
    }
}
fn register_alias(shared: &Arc<Shared>, alias: &str, coll_id: &str) {
    if !alias.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || alias.is_empty() {
        return;
    }
    if let Some(conn) = shared.conn() {
        let obj = CollectionObj {
            shared: shared.clone(),
            id: coll_id.to_string(),
        };
        let _ = conn.object_server().at(alias_path(alias), obj);
    }
}
fn unregister<T: zbus::object_server::Interface>(shared: &Arc<Shared>, path: &str) {
    if let Some(conn) = shared.conn() {
        let _ = conn.object_server().remove::<T, _>(path);
    }
}
fn register_all(shared: &Arc<Shared>) {
    let (colls, aliases) = {
        let store = shared.store.lock().unwrap();
        let colls: Vec<(String, Vec<String>)> = store
            .index()
            .collections
            .iter()
            .map(|c| (c.id.clone(), c.items.iter().map(|i| i.id.clone()).collect()))
            .collect();
        (colls, store.index().aliases.clone())
    };
    for (cid, items) in &colls {
        register_collection(shared, cid);
        for iid in items {
            register_item(shared, cid, iid);
        }
    }
    for (alias, cid) in &aliases {
        register_alias(shared, alias, cid);
    }
}

// ---- Password prompt ------------------------------------------------

/// Ask for a password. Returns None on cancel/failure.
/// The password travels only through the child's stdout
/// pipe; it is never logged or put in argv.
fn prompt_password(title: &str, body: &str, confirm_label: &str) -> Option<String> {
    if let Ok(cmd) = std::env::var("MARKHOR_SECRETS_PROMPT_CMD") {
        if !cmd.is_empty() {
            let out = std::process::Command::new("sh")
                .arg("-c")
                .arg(&cmd)
                .env("MARKHOR_PROMPT_TITLE", title)
                .env("MARKHOR_PROMPT_BODY", body)
                .stdin(std::process::Stdio::null())
                .output()
                .ok()?;
            if !out.status.success() {
                return None;
            }
            let text = String::from_utf8_lossy(&out.stdout);
            return text
                .lines()
                .map(|l| l.trim_end_matches(['\r', '\n']).to_string())
                .filter(|l| !l.is_empty())
                .last();
        }
    }
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("markhor-portal")))
        .filter(|p| p.exists())
        .unwrap_or_else(|| std::path::PathBuf::from("markhor-portal"));
    let out = std::process::Command::new(exe)
        .args(["--password", title, body, confirm_label])
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&out.stdout);
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("SHEET_RESULT ") {
            if v == "cancelled" {
                return None;
            }
            return Some(v.to_string());
        }
    }
    None
}

/// Prompt until unlocked (or cancelled). Fresh keyring:
/// set + confirm. Existing: up to 3 attempts.
fn prompt_unlock(shared: &Arc<Shared>) -> bool {
    {
        let store = shared.store.lock().unwrap();
        if store.is_unlocked() {
            return true;
        }
    }
    let fresh = !shared.store.lock().unwrap().exists();
    if fresh {
        let Some(mut pw) = prompt_password(
            "Create Keyring Password",
            "Choose a password for your Markhor keyring. Apps will store secrets in it.",
            "Create",
        ) else {
            log("SECRETS_PROMPT cancelled create");
            return false;
        };
        let confirm = prompt_password(
            "Confirm Keyring Password",
            "Enter the new keyring password again.",
            "Create",
        );
        let ok = confirm.as_deref() == Some(pw.as_str()) && !pw.is_empty();
        if ok {
            let r = shared.store.lock().unwrap().unlock(&pw);
            pw.zeroize();
            match r {
                Ok(()) => {
                    register_all(shared);
                    log("SECRETS_CREATED unlocked");
                    return true;
                }
                Err(e) => log(&format!("SECRETS_CREATE_FAIL {}", e)),
            }
        } else {
            pw.zeroize();
            log("SECRETS_PROMPT confirm-mismatch");
        }
        return false;
    }
    for attempt in 1..=3 {
        let Some(mut pw) = prompt_password(
            "Unlock Keyring",
            "An application wants to access your Markhor keyring.",
            "Unlock",
        ) else {
            log("SECRETS_PROMPT cancelled unlock");
            return false;
        };
        let r = shared.store.lock().unwrap().unlock(&pw);
        pw.zeroize();
        match r {
            Ok(()) => {
                log("SECRETS_UNLOCKED via=prompt");
                return true;
            }
            Err(StoreError::BadPassword) => {
                log(&format!("SECRETS_UNLOCK_FAIL attempt={}", attempt));
            }
            Err(e) => {
                log(&format!("SECRETS_UNLOCK_FAIL {}", e));
                return false;
            }
        }
    }
    false
}

// ---- Prompt object ---------------------------------------------------

enum PromptAction {
    Unlock,
    CreateCollection { label: String, alias: String },
    CreateItem {
        coll: String,
        label: String,
        attrs: BTreeMap<String, String>,
        ctype: String,
        secret: Vec<u8>,
        replace: bool,
    },
    DeleteCollection { id: String },
    DeleteItem { coll: String, id: String },
}

struct PromptObj {
    shared: Arc<Shared>,
    path: String,
    action: Arc<Mutex<Option<PromptAction>>>,
    dismissed: Arc<Mutex<bool>>,
}

impl PromptObj {
    fn complete(&self, dismissed: bool, result: OwnedValue) {
        self.shared.emit(
            &self.path,
            "org.freedesktop.Secret.Prompt",
            "Completed",
            &(dismissed, result),
        );
        unregister::<PromptObj>(&self.shared, &self.path);
    }
    fn run(&self) {
        let action = self.action.lock().unwrap().take();
        let Some(action) = action else {
            self.complete(true, ov(root_path()));
            return;
        };
        if !prompt_unlock(&self.shared) || *self.dismissed.lock().unwrap() {
            self.complete(true, ov(root_path()));
            return;
        }
        match action {
            PromptAction::Unlock => {
                let paths: Vec<OwnedObjectPath> = {
                    let store = self.shared.store.lock().unwrap();
                    store
                        .index()
                        .collections
                        .iter()
                        .map(|c| op(&coll_path(&c.id)))
                        .collect()
                };
                self.complete(false, ov(paths));
            }
            PromptAction::CreateCollection { label, alias } => {
                let r = self
                    .shared
                    .store
                    .lock()
                    .unwrap()
                    .create_collection(&label, &alias);
                match r {
                    Ok(id) => {
                        register_collection(&self.shared, &id);
                        if !alias.is_empty() {
                            register_alias(&self.shared, &alias, &id);
                        }
                        self.shared.emit_path(
                            SERVICE_PATH,
                            "org.freedesktop.Secret.Service",
                            "CollectionCreated",
                            &coll_path(&id),
                        );
                        self.complete(false, ov(op(&coll_path(&id))));
                    }
                    Err(_) => self.complete(true, ov(root_path())),
                }
            }
            PromptAction::CreateItem {
                coll,
                label,
                attrs,
                ctype,
                mut secret,
                replace,
            } => {
                let r = self.shared.store.lock().unwrap().create_item(
                    &coll,
                    &label,
                    attrs,
                    &ctype,
                    std::mem::take(&mut secret),
                    replace,
                );
                secret.zeroize();
                match r {
                    Ok(id) => {
                        register_item(&self.shared, &coll, &id);
                        self.shared.emit_path(
                            &coll_path(&coll),
                            "org.freedesktop.Secret.Collection",
                            "ItemCreated",
                            &item_path(&coll, &id),
                        );
                        self.complete(false, ov(op(&item_path(&coll, &id))));
                    }
                    Err(_) => self.complete(true, ov(root_path())),
                }
            }
            PromptAction::DeleteCollection { id } => {
                let items = self
                    .shared
                    .store
                    .lock()
                    .unwrap()
                    .delete_collection(&id)
                    .unwrap_or_default();
                for iid in &items {
                    unregister::<ItemObj>(&self.shared, &item_path(&id, iid));
                }
                unregister::<CollectionObj>(&self.shared, &coll_path(&id));
                self.shared.emit_path(
                    SERVICE_PATH,
                    "org.freedesktop.Secret.Service",
                    "CollectionDeleted",
                    &coll_path(&id),
                );
                self.complete(false, ov(root_path()));
            }
            PromptAction::DeleteItem { coll, id } => {
                let _ = self.shared.store.lock().unwrap().delete_item(&coll, &id);
                unregister::<ItemObj>(&self.shared, &item_path(&coll, &id));
                self.shared.emit_path(
                    &coll_path(&coll),
                    "org.freedesktop.Secret.Collection",
                    "ItemDeleted",
                    &item_path(&coll, &id),
                );
                self.complete(false, ov(root_path()));
            }
        }
    }
}

#[zbus::interface(name = "org.freedesktop.Secret.Prompt")]
impl PromptObj {
    fn prompt(&self, _window_id: &str) {
        // Run in a thread: the sheet blocks until the user
        // answers, and Dismiss/other calls must stay live.
        // The action is moved out by run() via a second
        // PromptObj sharing the same state is not possible,
        // so run inline on a scoped copy of the fields.
        let obj = PromptObj {
            shared: self.shared.clone(),
            path: self.path.clone(),
            action: self.action.clone(),
            dismissed: self.dismissed.clone(),
        };
        std::thread::spawn(move || obj.run());
    }
    fn dismiss(&self) {
        *self.dismissed.lock().unwrap() = true;
        self.complete(true, ov(root_path()));
    }
    #[zbus(signal)]
    async fn completed(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        dismissed: bool,
        result: Value<'_>,
    ) -> zbus::Result<()>;
}

fn make_prompt(shared: &Arc<Shared>, action: PromptAction) -> OwnedObjectPath {
    let path = format!("{}/prompt/{}", SERVICE_PATH, shared.next("p"));
    if let Some(conn) = shared.conn() {
        let obj = PromptObj {
            shared: shared.clone(),
            path: path.clone(),
            action: Arc::new(Mutex::new(Some(action))),
            dismissed: Arc::new(Mutex::new(false)),
        };
        if conn.object_server().at(path.clone(), obj).is_ok() {
            return op(&path);
        }
    }
    root_path()
}

// ---- Session object ---------------------------------------------------

struct SessionObj {
    shared: Arc<Shared>,
    path: String,
}

#[zbus::interface(name = "org.freedesktop.Secret.Session")]
impl SessionObj {
    fn close(&self) {
        self.shared.sessions.lock().unwrap().remove(&self.path);
        unregister::<SessionObj>(&self.shared, &self.path);
    }
}

// ---- Item object -------------------------------------------------------

struct ItemObj {
    shared: Arc<Shared>,
    coll: String,
    id: String,
}

impl ItemObj {
    fn meta(&self) -> Option<markhor_secrets::ItemMeta> {
        self.shared
            .store
            .lock()
            .unwrap()
            .item(&self.coll, &self.id)
            .cloned()
    }
}

#[zbus::interface(name = "org.freedesktop.Secret.Item")]
impl ItemObj {
    fn delete(&self) -> Result<OwnedObjectPath, SecretError> {
        let unlocked = self.shared.store.lock().unwrap().is_unlocked();
        if !unlocked {
            return Ok(make_prompt(
                &self.shared,
                PromptAction::DeleteItem {
                    coll: self.coll.clone(),
                    id: self.id.clone(),
                },
            ));
        }
        self.shared
            .store
            .lock()
            .unwrap()
            .delete_item(&self.coll, &self.id)?;
        unregister::<ItemObj>(&self.shared, &item_path(&self.coll, &self.id));
        self.shared.emit_path(
            &coll_path(&self.coll),
            "org.freedesktop.Secret.Collection",
            "ItemDeleted",
            &item_path(&self.coll, &self.id),
        );
        Ok(root_path())
    }
    fn get_secret(&self, session: OwnedObjectPath) -> Result<SecretTuple, SecretError> {
        check_session(&self.shared, session.as_str())?;
        let mut store = self.shared.store.lock().unwrap();
        let value = store.get_secret(&self.id)?;
        let ctype = store
            .item(&self.coll, &self.id)
            .map(|i| i.content_type.clone())
            .unwrap_or_else(|| "text/plain".into());
        Ok((session, Vec::new(), value, ctype))
    }
    fn set_secret(&self, secret: SecretTuple) -> Result<(), SecretError> {
        check_session(&self.shared, secret.0.as_str())?;
        self.shared
            .store
            .lock()
            .unwrap()
            .set_secret(&self.id, secret.2)?;
        self.shared.emit_path(
            &coll_path(&self.coll),
            "org.freedesktop.Secret.Collection",
            "ItemChanged",
            &item_path(&self.coll, &self.id),
        );
        Ok(())
    }
    #[zbus(property)]
    fn locked(&self) -> bool {
        !self.shared.store.lock().unwrap().is_unlocked()
    }
    #[zbus(property)]
    fn attributes(&self) -> std::collections::HashMap<String, String> {
        self.meta()
            .map(|m| m.attributes.into_iter().collect())
            .unwrap_or_default()
    }
    #[zbus(property)]
    fn set_attributes(
        &self,
        value: std::collections::HashMap<String, String>,
    ) -> Result<(), zbus::fdo::Error> {
        self.shared.store.lock().unwrap().set_item_attributes(
            &self.coll,
            &self.id,
            value.into_iter().collect(),
        ).map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }
    #[zbus(property)]
    fn label(&self) -> String {
        self.meta().map(|m| m.label).unwrap_or_default()
    }
    #[zbus(property)]
    fn set_label(&self, value: String) -> Result<(), zbus::fdo::Error> {
        self.shared
            .store
            .lock()
            .unwrap()
            .set_item_label(&self.coll, &self.id, &value)
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }
    #[zbus(property)]
    fn created(&self) -> u64 {
        self.meta().map(|m| m.created).unwrap_or(0)
    }
    #[zbus(property)]
    fn modified(&self) -> u64 {
        self.meta().map(|m| m.modified).unwrap_or(0)
    }
    #[zbus(property, name = "Type")]
    fn type_(&self) -> String {
        self.meta()
            .map(|m| m.content_type)
            .unwrap_or_else(|| "text/plain".into())
    }
    #[zbus(property, name = "Type")]
    fn set_type(&self, value: String) -> Result<(), zbus::fdo::Error> {
        self.shared
            .store
            .lock()
            .unwrap()
            .set_item_type(&self.coll, &self.id, &value)
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))
    }
}

fn check_session(shared: &Arc<Shared>, session: &str) -> Result<(), SecretError> {
    if shared.sessions.lock().unwrap().contains(session) {
        Ok(())
    } else {
        Err(SecretError::NoSession("no such session".into()))
    }
}

// ---- Collection object --------------------------------------------------

struct CollectionObj {
    shared: Arc<Shared>,
    id: String,
}

fn prop_string(props: &Props, key: &str) -> Option<String> {
    props
        .get(key)
        .and_then(|v| String::try_from(v.clone()).ok())
}

#[zbus::interface(name = "org.freedesktop.Secret.Collection")]
impl CollectionObj {
    fn search_items(
        &self,
        attributes: std::collections::HashMap<String, String>,
    ) -> Vec<OwnedObjectPath> {
        let attrs: BTreeMap<String, String> = attributes.into_iter().collect();
        self.shared
            .store
            .lock()
            .unwrap()
            .search(&attrs, Some(&self.id))
            .iter()
            .map(|(c, i)| op(&item_path(c, i)))
            .collect()
    }
    fn create_item(
        &self,
        properties: Props,
        secret: SecretTuple,
        replace: bool,
    ) -> Result<(OwnedObjectPath, OwnedObjectPath), SecretError> {
        check_session(&self.shared, secret.0.as_str())?;
        let label = prop_string(&properties, "org.freedesktop.Secret.Item.Label")
            .unwrap_or_default();
        let attrs: BTreeMap<String, String> = properties
            .get("org.freedesktop.Secret.Item.Attributes")
            .and_then(|v| {
                std::collections::HashMap::<String, String>::try_from(v.clone()).ok()
            })
            .map(|m| m.into_iter().collect())
            .unwrap_or_default();
        let ctype = if secret.3.is_empty() {
            "text/plain".to_string()
        } else {
            secret.3.clone()
        };
        let unlocked = self.shared.store.lock().unwrap().is_unlocked();
        if !unlocked {
            let prompt = make_prompt(
                &self.shared,
                PromptAction::CreateItem {
                    coll: self.id.clone(),
                    label,
                    attrs,
                    ctype,
                    secret: secret.2,
                    replace,
                },
            );
            return Ok((root_path(), prompt));
        }
        let id = self.shared.store.lock().unwrap().create_item(
            &self.id,
            &label,
            attrs,
            &ctype,
            secret.2,
            replace,
        )?;
        register_item(&self.shared, &self.id, &id);
        self.shared.emit_path(
            &coll_path(&self.id),
            "org.freedesktop.Secret.Collection",
            "ItemCreated",
            &item_path(&self.id, &id),
        );
        Ok((op(&item_path(&self.id, &id)), root_path()))
    }
    fn delete(&self) -> Result<OwnedObjectPath, SecretError> {
        let unlocked = self.shared.store.lock().unwrap().is_unlocked();
        if !unlocked {
            return Ok(make_prompt(
                &self.shared,
                PromptAction::DeleteCollection { id: self.id.clone() },
            ));
        }
        let items = self
            .shared
            .store
            .lock()
            .unwrap()
            .delete_collection(&self.id)?;
        for iid in &items {
            unregister::<ItemObj>(&self.shared, &item_path(&self.id, iid));
        }
        unregister::<CollectionObj>(&self.shared, &coll_path(&self.id));
        self.shared.emit_path(
            SERVICE_PATH,
            "org.freedesktop.Secret.Service",
            "CollectionDeleted",
            &coll_path(&self.id),
        );
        Ok(root_path())
    }
    #[zbus(property)]
    fn items(&self) -> Vec<OwnedObjectPath> {
        let store = self.shared.store.lock().unwrap();
        store
            .collection(&self.id)
            .map(|c| {
                c.items
                    .iter()
                    .map(|i| op(&item_path(&self.id, &i.id)))
                    .collect()
            })
            .unwrap_or_default()
    }
    #[zbus(property)]
    fn label(&self) -> String {
        let store = self.shared.store.lock().unwrap();
        store
            .collection(&self.id)
            .map(|c| c.label.clone())
            .unwrap_or_default()
    }
    #[zbus(property)]
    fn set_label(&self, value: String) -> Result<(), zbus::fdo::Error> {
        self.shared
            .store
            .lock()
            .unwrap()
            .set_collection_label(&self.id, &value)
            .map_err(|e| zbus::fdo::Error::Failed(e.to_string()))?;
        self.shared.emit_path(
            SERVICE_PATH,
            "org.freedesktop.Secret.Service",
            "CollectionChanged",
            &coll_path(&self.id),
        );
        Ok(())
    }
    #[zbus(property)]
    fn locked(&self) -> bool {
        !self.shared.store.lock().unwrap().is_unlocked()
    }
    #[zbus(property)]
    fn created(&self) -> u64 {
        let store = self.shared.store.lock().unwrap();
        store.collection(&self.id).map(|c| c.created).unwrap_or(0)
    }
    #[zbus(property)]
    fn modified(&self) -> u64 {
        let store = self.shared.store.lock().unwrap();
        store.collection(&self.id).map(|c| c.modified).unwrap_or(0)
    }
    #[zbus(signal)]
    async fn item_created(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        item: OwnedObjectPath,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn item_deleted(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        item: OwnedObjectPath,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn item_changed(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        item: OwnedObjectPath,
    ) -> zbus::Result<()>;
}

// ---- Service object ------------------------------------------------------

struct ServiceObj {
    shared: Arc<Shared>,
}

/// Resolve an object path argument to (collection, item?)
/// ids, accepting collection, item and alias paths.
fn resolve(store: &Store, path: &str) -> Option<(String, Option<String>)> {
    if let Some(rest) = path.strip_prefix(&format!("{}/collection/", SERVICE_PATH)) {
        let mut parts = rest.split('/');
        let coll = parts.next()?.to_string();
        if store.collection(&coll).is_none() {
            return None;
        }
        return Some((coll, parts.next().map(|s| s.to_string())));
    }
    if let Some(alias) = path.strip_prefix(&format!("{}/aliases/", SERVICE_PATH)) {
        return store.read_alias(alias).map(|c| (c, None));
    }
    None
}

#[zbus::interface(name = "org.freedesktop.Secret.Service")]
impl ServiceObj {
    fn open_session(
        &self,
        algorithm: &str,
        _input: OwnedValue,
    ) -> Result<(OwnedValue, OwnedObjectPath), SecretError> {
        if algorithm != "plain" {
            return Err(SecretError::ZBus(zbus::Error::Failure(format!(
                "unsupported session algorithm: {} (plain only)",
                algorithm
            ))));
        }
        let path = format!("{}/session/{}", SERVICE_PATH, self.shared.next("s"));
        if let Some(conn) = self.shared.conn() {
            let obj = SessionObj {
                shared: self.shared.clone(),
                path: path.clone(),
            };
            conn.object_server()
                .at(path.clone(), obj)
                .map_err(|e| SecretError::ZBus(e))?;
        }
        self.shared.sessions.lock().unwrap().insert(path.clone());
        Ok((ov(String::new()), op(&path)))
    }
    fn create_collection(
        &self,
        properties: Props,
        alias: &str,
    ) -> Result<(OwnedObjectPath, OwnedObjectPath), SecretError> {
        let label = prop_string(&properties, "org.freedesktop.Secret.Collection.Label")
            .unwrap_or_default();
        // Existing alias: gnome-keyring returns the existing
        // collection instead of making a second one.
        if !alias.is_empty() {
            let existing = self.shared.store.lock().unwrap().read_alias(alias);
            if let Some(id) = existing {
                return Ok((op(&coll_path(&id)), root_path()));
            }
        }
        let unlocked = self.shared.store.lock().unwrap().is_unlocked();
        if !unlocked {
            let prompt = make_prompt(
                &self.shared,
                PromptAction::CreateCollection {
                    label,
                    alias: alias.to_string(),
                },
            );
            return Ok((root_path(), prompt));
        }
        let id = self
            .shared
            .store
            .lock()
            .unwrap()
            .create_collection(&label, alias)?;
        register_collection(&self.shared, &id);
        if !alias.is_empty() {
            register_alias(&self.shared, alias, &id);
        }
        self.shared.emit_path(
            SERVICE_PATH,
            "org.freedesktop.Secret.Service",
            "CollectionCreated",
            &coll_path(&id),
        );
        Ok((op(&coll_path(&id)), root_path()))
    }
    fn search_items(
        &self,
        attributes: std::collections::HashMap<String, String>,
    ) -> (Vec<OwnedObjectPath>, Vec<OwnedObjectPath>) {
        let attrs: BTreeMap<String, String> = attributes.into_iter().collect();
        let store = self.shared.store.lock().unwrap();
        let found: Vec<OwnedObjectPath> = store
            .search(&attrs, None)
            .iter()
            .map(|(c, i)| op(&item_path(c, i)))
            .collect();
        if store.is_unlocked() {
            (found, Vec::new())
        } else {
            (Vec::new(), found)
        }
    }
    fn unlock(
        &self,
        objects: Vec<OwnedObjectPath>,
    ) -> (Vec<OwnedObjectPath>, OwnedObjectPath) {
        let unlocked = self.shared.store.lock().unwrap().is_unlocked();
        if unlocked {
            return (objects, root_path());
        }
        let prompt = make_prompt(&self.shared, PromptAction::Unlock);
        (Vec::new(), prompt)
    }
    fn lock(
        &self,
        objects: Vec<OwnedObjectPath>,
    ) -> (Vec<OwnedObjectPath>, OwnedObjectPath) {
        // One password for the whole keyring: locking any
        // object locks everything (documented limit).
        self.shared.store.lock().unwrap().lock();
        log("SECRETS_LOCKED via=dbus");
        (objects, root_path())
    }
    fn get_secrets(
        &self,
        items: Vec<OwnedObjectPath>,
        session: OwnedObjectPath,
    ) -> Result<std::collections::HashMap<OwnedObjectPath, SecretTuple>, SecretError> {
        check_session(&self.shared, session.as_str())?;
        let mut out = std::collections::HashMap::new();
        let mut store = self.shared.store.lock().unwrap();
        if !store.is_unlocked() {
            return Err(SecretError::IsLocked("keyring is locked".into()));
        }
        for path in items {
            if let Some((coll, Some(item))) = resolve(&store, path.as_str()) {
                if let Ok(value) = store.get_secret(&item) {
                    let ctype = store
                        .item(&coll, &item)
                        .map(|i| i.content_type.clone())
                        .unwrap_or_else(|| "text/plain".into());
                    out.insert(path, (session.clone(), Vec::new(), value, ctype));
                }
            }
        }
        Ok(out)
    }
    fn read_alias(&self, name: &str) -> OwnedObjectPath {
        match self.shared.store.lock().unwrap().read_alias(name) {
            Some(id) => op(&coll_path(&id)),
            None => root_path(),
        }
    }
    fn set_alias(
        &self,
        name: &str,
        collection: OwnedObjectPath,
    ) -> Result<(), SecretError> {
        let target = if collection.as_str() == "/" {
            None
        } else {
            Some(
                resolve(&self.shared.store.lock().unwrap(), collection.as_str())
                    .map(|(c, _)| c)
                    .ok_or_else(|| {
                        SecretError::NoSuchObject("no such collection".into())
                    })?,
            )
        };
        self.shared
            .store
            .lock()
            .unwrap()
            .set_alias(name, target.as_deref())?;
        unregister::<CollectionObj>(&self.shared, &alias_path(name));
        if let Some(id) = target {
            register_alias(&self.shared, name, &id);
        }
        Ok(())
    }
    #[zbus(property)]
    fn collections(&self) -> Vec<OwnedObjectPath> {
        self.shared
            .store
            .lock()
            .unwrap()
            .index()
            .collections
            .iter()
            .map(|c| op(&coll_path(&c.id)))
            .collect()
    }
    #[zbus(signal)]
    async fn collection_created(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        collection: OwnedObjectPath,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn collection_deleted(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        collection: OwnedObjectPath,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    async fn collection_changed(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        collection: OwnedObjectPath,
    ) -> zbus::Result<()>;
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--help" || a == "-h") {
        println!("markhor-secrets — Markhor Secret Service daemon (org.freedesktop.secrets)");
        println!("  (no args)   serve on the session bus");
        println!("  --check     print keyring status (no secrets) and exit");
        println!("  --change-password  read old/new/confirm lines from stdin");
        println!("                     (stop the daemon/session first)");
        println!("Env: MARKHOR_SECRETS_FILE, MARKHOR_SECRETS_UNLOCK_STDIN=1,");
        println!("     MARKHOR_SECRETS_PASSWORD (tests/headless),");
        println!("     MARKHOR_SECRETS_PROMPT_CMD, MARKHOR_SECRETS_AUTOLOCK_SECS");
        return;
    }
    let path = default_path();
    let mut store = match Store::load(path.clone()) {
        Ok(s) => s,
        Err(e) => {
            log(&format!("SECRETS_FAIL load {}", e));
            std::process::exit(1);
        }
    };
    if args.iter().any(|a| a == "--change-password") {
        let mut buf = String::new();
        let _ = std::io::stdin().read_to_string(&mut buf);
        let mut lines = buf.lines();
        let old = lines.next().unwrap_or("").to_string();
        let new = lines.next().unwrap_or("").to_string();
        let confirm = lines.next().unwrap_or("").to_string();
        buf.zeroize();
        if new.is_empty() || new != confirm {
            println!("SECRETS_CHANGE_PASSWORD_FAIL confirm-mismatch");
            std::process::exit(1);
        }
        match store.change_password(&old, &new) {
            Ok(()) => println!("SECRETS_CHANGE_PASSWORD_OK"),
            Err(e) => {
                println!("SECRETS_CHANGE_PASSWORD_FAIL {}", e);
                std::process::exit(1);
            }
        }
        return;
    }
    if args.iter().any(|a| a == "--check") {
        let items: usize = store.index().collections.iter().map(|c| c.items.len()).sum();
        println!(
            "SECRETS_CHECK exists={} collections={} items={} file={}",
            store.exists(),
            store.index().collections.len(),
            items,
            path.display()
        );
        return;
    }
    // Startup unlock feeds (PAM/greeter integration point,
    // tests). Password never via argv, never logged.
    let mut startup_pw: Option<String> = None;
    if std::env::var("MARKHOR_SECRETS_UNLOCK_STDIN").is_ok() {
        let mut buf = String::new();
        if std::io::stdin().read_to_string(&mut buf).is_ok() {
            let line = buf.lines().next().unwrap_or("").to_string();
            buf.zeroize();
            if !line.is_empty() {
                startup_pw = Some(line);
            }
        }
    } else if let Ok(pw) = std::env::var("MARKHOR_SECRETS_PASSWORD") {
        if !pw.is_empty() {
            log("SECRETS_ENV_UNLOCK warning=password-from-environment");
            startup_pw = Some(pw);
        }
    }
    if let Some(mut pw) = startup_pw {
        match store.unlock(&pw) {
            Ok(()) => log("SECRETS_UNLOCKED via=startup-feed"),
            Err(e) => log(&format!("SECRETS_STARTUP_UNLOCK_FAIL {}", e)),
        }
        pw.zeroize();
    }

    let shared = Arc::new(Shared {
        store: Mutex::new(store),
        conn: Mutex::new(None),
        sessions: Mutex::new(HashSet::new()),
        next_id: Mutex::new(0),
    });
    let conn = zbus::blocking::connection::Builder::session()
        .and_then(|b| b.name("org.freedesktop.secrets"))
        .and_then(|b| {
            b.serve_at(
                SERVICE_PATH,
                ServiceObj {
                    shared: shared.clone(),
                },
            )
        })
        .and_then(|b| b.build());
    let conn = match conn {
        Ok(c) => c,
        Err(e) => {
            // Usually gnome-keyring already owns the name.
            log(&format!("SECRETS_FAIL bus {}", e));
            std::process::exit(1);
        }
    };
    *shared.conn.lock().unwrap() = Some(conn);
    register_all(&shared);
    {
        let store = shared.store.lock().unwrap();
        let items: usize = store.index().collections.iter().map(|c| c.items.len()).sum();
        log(&format!(
            "SECRETS_READY name=org.freedesktop.secrets exists={} unlocked={} collections={} items={}",
            store.exists(),
            store.is_unlocked(),
            store.index().collections.len(),
            items
        ));
    }
    // Optional idle auto-lock.
    let autolock: u64 = std::env::var("MARKHOR_SECRETS_AUTOLOCK_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    loop {
        std::thread::sleep(std::time::Duration::from_secs(5));
        if autolock > 0 {
            let mut store = shared.store.lock().unwrap();
            if store.is_unlocked()
                && store.last_activity.elapsed().as_secs() >= autolock
            {
                store.lock();
                log("SECRETS_LOCKED via=autolock");
            }
        }
    }
}
