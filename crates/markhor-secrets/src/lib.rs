// SPDX-License-Identifier: GPL-3.0-or-later
//! markhor-secrets store: Markhor's own Secret Service
//! keyring (org.freedesktop.secrets), replacing the
//! suppressed gnome-keyring autostart.
//!
//! At-rest format (one JSON file, mode 0600 in a 0700 dir):
//! a plaintext *index* (collection/item labels, attributes,
//! timestamps, aliases — the same metadata gnome-keyring
//! leaves readable, and what lets SearchItems report locked
//! matches so clients know to ask for Unlock) plus one
//! AEAD ciphertext holding every secret value. The index
//! and KDF parameters are the AEAD additional data, so
//! tampering with the index makes decryption fail instead
//! of silently re-pointing a secret at another query.
//! Key: Argon2id(password, salt) -> XChaCha20-Poly1305.
//! Secret values and the derived key live in memory only
//! while unlocked and are zeroized on Lock.
//!
//! Honest limits: one password unlocks every collection
//! (no per-collection passwords); attributes/labels are
//! readable by anyone who can read the 0600 file (same
//! trade-off as gnome-keyring); no migration/import of an
//! existing gnome-keyring or KWallet store.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use chacha20poly1305::aead::{Aead as _, KeyInit as _, OsRng, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use zeroize::Zeroize as _;

pub const FORMAT: &str = "markhor-keyring";
pub const FORMAT_VERSION: u32 = 1;
/// Argon2id parameters for new keyrings: 32 MiB, t=3,
/// p=1 — above OWASP's minimum, still tolerable on the
/// 2-core / 956 MB reference box. Stored in the file so
/// they can be raised later without a format break.
pub const KDF_M_KIB: u32 = 32 * 1024;
pub const KDF_T: u32 = 3;
pub const KDF_P: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemMeta {
    pub id: String,
    pub label: String,
    pub attributes: BTreeMap<String, String>,
    /// Secret content type (org.freedesktop.Secret.Item.Type).
    pub content_type: String,
    pub created: u64,
    pub modified: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CollectionMeta {
    pub id: String,
    pub label: String,
    pub created: u64,
    pub modified: u64,
    pub items: Vec<ItemMeta>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Index {
    pub collections: Vec<CollectionMeta>,
    /// alias -> collection id ("default", "login", ...).
    pub aliases: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct KdfParams {
    algo: String,
    m_kib: u32,
    t: u32,
    p: u32,
    salt_hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Envelope {
    format: String,
    version: u32,
    kdf: KdfParams,
    nonce_hex: String,
    index: Index,
    ciphertext_hex: String,
}

#[derive(Debug, PartialEq)]
pub enum StoreError {
    Io(String),
    Corrupt(String),
    /// Wrong password, or the file/index was tampered with
    /// (AEAD verification failed — deliberately the same
    /// answer, so the file is not an oracle).
    BadPassword,
    Locked,
    NoSuchCollection,
    NoSuchItem,
    /// File exists with group/other access bits set.
    InsecurePermissions(u32),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Io(e) => write!(f, "keyring io: {}", e),
            StoreError::Corrupt(e) => write!(f, "keyring corrupt: {}", e),
            StoreError::BadPassword => write!(f, "wrong keyring password"),
            StoreError::Locked => write!(f, "keyring is locked"),
            StoreError::NoSuchCollection => write!(f, "no such collection"),
            StoreError::NoSuchItem => write!(f, "no such item"),
            StoreError::InsecurePermissions(m) => write!(
                f, "keyring file mode {:o} is group/other accessible; chmod 600 it", m),
        }
    }
}
impl std::error::Error for StoreError {}

type R<T> = Result<T, StoreError>;

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn random_bytes(n: usize) -> Vec<u8> {
    use chacha20poly1305::aead::rand_core::RngCore as _;
    let mut v = vec![0u8; n];
    OsRng.fill_bytes(&mut v);
    v
}

fn new_id(prefix: &str) -> String {
    format!("{}{}", prefix, hex_encode(&random_bytes(8)))
}

pub fn hex_encode(b: &[u8]) -> String {
    b.iter().map(|x| format!("{:02x}", x)).collect()
}

pub fn hex_decode(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}

fn derive_key(password: &[u8], kdf: &KdfParams) -> R<[u8; 32]> {
    // Cap stored parameters: a crafted file must not turn
    // unlock into a memory/CPU denial of service.
    if kdf.algo != "argon2id"
        || !(8 * 1024..=256 * 1024).contains(&kdf.m_kib)
        || !(1..=10).contains(&kdf.t)
        || !(1..=4).contains(&kdf.p)
    {
        return Err(StoreError::Corrupt("kdf parameters out of range".into()));
    }
    let salt = hex_decode(&kdf.salt_hex)
        .filter(|s| s.len() >= 16)
        .ok_or_else(|| StoreError::Corrupt("bad salt".into()))?;
    let params = argon2::Params::new(kdf.m_kib, kdf.t, kdf.p, Some(32))
        .map_err(|e| StoreError::Corrupt(e.to_string()))?;
    let ctx = argon2::Argon2::new(
        argon2::Algorithm::Argon2id,
        argon2::Version::V0x13,
        params,
    );
    let mut key = [0u8; 32];
    ctx.hash_password_into(password, &salt, &mut key)
        .map_err(|e| StoreError::Corrupt(e.to_string()))?;
    Ok(key)
}

/// Additional authenticated data: everything in the file
/// except nonce/ciphertext, canonically serialised.
fn aad(version: u32, kdf: &KdfParams, index: &Index) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "format": FORMAT, "version": version, "kdf": kdf, "index": index,
    }))
    .unwrap_or_default()
}

pub struct Store {
    path: PathBuf,
    index: Index,
    kdf: Option<KdfParams>,
    /// Ciphertext as loaded (kept so a locked store can be
    /// unlocked later without re-reading the file).
    envelope: Option<Envelope>,
    key: Option<[u8; 32]>,
    /// item id -> secret bytes; only while unlocked.
    secrets: Option<BTreeMap<String, Vec<u8>>>,
    pub last_activity: std::time::Instant,
}

impl Drop for Store {
    fn drop(&mut self) {
        self.lock();
    }
}

impl Store {
    /// Load the index (locked). A missing file is a fresh,
    /// not-yet-created keyring: the first unlock password
    /// becomes its password and a default "Login"
    /// collection is created, mirroring gnome-keyring.
    pub fn load(path: PathBuf) -> R<Store> {
        let mut store = Store {
            path,
            index: Index::default(),
            kdf: None,
            envelope: None,
            key: None,
            secrets: None,
            last_activity: std::time::Instant::now(),
        };
        if !store.path.exists() {
            return Ok(store);
        }
        let mode = std::fs::metadata(&store.path)
            .map_err(|e| StoreError::Io(e.to_string()))?
            .permissions()
            .mode()
            & 0o777;
        if mode & 0o077 != 0 {
            return Err(StoreError::InsecurePermissions(mode));
        }
        let text = std::fs::read_to_string(&store.path)
            .map_err(|e| StoreError::Io(e.to_string()))?;
        let env: Envelope = serde_json::from_str(&text)
            .map_err(|e| StoreError::Corrupt(e.to_string()))?;
        if env.format != FORMAT || env.version != FORMAT_VERSION {
            return Err(StoreError::Corrupt("unknown format/version".into()));
        }
        store.index = env.index.clone();
        store.kdf = Some(env.kdf.clone());
        store.envelope = Some(env);
        Ok(store)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn exists(&self) -> bool {
        self.envelope.is_some()
    }
    pub fn is_unlocked(&self) -> bool {
        self.key.is_some()
    }
    pub fn index(&self) -> &Index {
        &self.index
    }

    /// Unlock with `password`. On a fresh keyring this
    /// creates the file (password becomes the keyring
    /// password) with a default Login collection.
    pub fn unlock(&mut self, password: &str) -> R<()> {
        if password.is_empty() {
            return Err(StoreError::BadPassword);
        }
        self.last_activity = std::time::Instant::now();
        if self.is_unlocked() {
            return Ok(());
        }
        match self.envelope.clone() {
            None => {
                let kdf = KdfParams {
                    algo: "argon2id".into(),
                    m_kib: KDF_M_KIB,
                    t: KDF_T,
                    p: KDF_P,
                    salt_hex: hex_encode(&random_bytes(16)),
                };
                let mut key = derive_key(password.as_bytes(), &kdf)?;
                self.kdf = Some(kdf);
                self.key = Some(key);
                key.zeroize();
                self.secrets = Some(BTreeMap::new());
                if self.index.collections.is_empty() {
                    let id = self.create_collection_inner("Login", "default")?;
                    self.index
                        .aliases
                        .insert("login".to_string(), id);
                }
                self.save()
            }
            Some(env) => {
                let mut key = derive_key(password.as_bytes(), &env.kdf)?;
                let nonce = hex_decode(&env.nonce_hex)
                    .filter(|n| n.len() == 24)
                    .ok_or_else(|| StoreError::Corrupt("bad nonce".into()))?;
                let ct = hex_decode(&env.ciphertext_hex)
                    .ok_or_else(|| StoreError::Corrupt("bad ciphertext".into()))?;
                let cipher = XChaCha20Poly1305::new((&key).into());
                let plain = cipher.decrypt(
                    XNonce::from_slice(&nonce),
                    Payload {
                        msg: &ct,
                        aad: &aad(env.version, &env.kdf, &env.index),
                    },
                );
                let mut plain = match plain {
                    Ok(p) => p,
                    Err(_) => {
                        key.zeroize();
                        return Err(StoreError::BadPassword);
                    }
                };
                let map: BTreeMap<String, String> =
                    serde_json::from_slice(&plain)
                        .map_err(|e| StoreError::Corrupt(e.to_string()))?;
                plain.zeroize();
                let mut secrets = BTreeMap::new();
                for (id, hex) in map {
                    let bytes = hex_decode(&hex)
                        .ok_or_else(|| StoreError::Corrupt("bad secret".into()))?;
                    secrets.insert(id, bytes);
                }
                self.key = Some(key);
                key.zeroize();
                self.secrets = Some(secrets);
                Ok(())
            }
        }
    }

    /// Change the keyring password: verify the old one by
    /// unlocking, then re-key (fresh salt) and re-encrypt.
    /// The daemon must not be running concurrently (the
    /// CLI says so); there is no D-Bus method for this,
    /// matching gnome-keyring's local-only password change.
    pub fn change_password(&mut self, old: &str, new: &str) -> R<()> {
        if new.is_empty() {
            return Err(StoreError::BadPassword);
        }
        self.lock();
        self.unlock(old)?;
        let kdf = KdfParams {
            algo: "argon2id".into(),
            m_kib: KDF_M_KIB,
            t: KDF_T,
            p: KDF_P,
            salt_hex: hex_encode(&random_bytes(16)),
        };
        let mut key = derive_key(new.as_bytes(), &kdf)?;
        if let Some(mut old_key) = self.key.replace(key) {
            old_key.zeroize();
        }
        key.zeroize();
        self.kdf = Some(kdf);
        self.save()
    }

    /// Lock: zeroize key and every secret in memory. The
    /// plaintext index stays (it is on disk anyway).
    pub fn lock(&mut self) {
        if let Some(mut k) = self.key.take() {
            k.zeroize();
        }
        if let Some(mut map) = self.secrets.take() {
            for (_, v) in map.iter_mut() {
                v.zeroize();
            }
        }
    }

    /// Re-encrypt and atomically replace the file
    /// (tmp in same dir, 0600, fsync, rename, fsync dir).
    pub fn save(&mut self) -> R<()> {
        let key = self.key.ok_or(StoreError::Locked)?;
        let kdf = self
            .kdf
            .clone()
            .ok_or_else(|| StoreError::Corrupt("no kdf".into()))?;
        let secrets = self.secrets.as_ref().ok_or(StoreError::Locked)?;
        let hexmap: BTreeMap<&String, String> = secrets
            .iter()
            .map(|(id, v)| (id, hex_encode(v)))
            .collect();
        let mut plain = serde_json::to_vec(&hexmap)
            .map_err(|e| StoreError::Corrupt(e.to_string()))?;
        let nonce = random_bytes(24);
        let cipher = XChaCha20Poly1305::new((&key).into());
        let ct = cipher
            .encrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: &plain,
                    aad: &aad(FORMAT_VERSION, &kdf, &self.index),
                },
            )
            .map_err(|_| StoreError::Corrupt("encrypt failed".into()))?;
        plain.zeroize();
        let env = Envelope {
            format: FORMAT.into(),
            version: FORMAT_VERSION,
            kdf,
            nonce_hex: hex_encode(&nonce),
            index: self.index.clone(),
            ciphertext_hex: hex_encode(&ct),
        };
        let text = serde_json::to_string(&env)
            .map_err(|e| StoreError::Corrupt(e.to_string()))?;
        let dir = self
            .path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        std::fs::create_dir_all(&dir).map_err(|e| StoreError::Io(e.to_string()))?;
        let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
        let tmp = dir.join(format!(".keyring.tmp.{}", std::process::id()));
        {
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)
                .map_err(|e| StoreError::Io(e.to_string()))?;
            f.write_all(text.as_bytes())
                .and_then(|_| f.sync_all())
                .map_err(|e| StoreError::Io(e.to_string()))?;
        }
        std::fs::rename(&tmp, &self.path).map_err(|e| StoreError::Io(e.to_string()))?;
        let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600));
        if let Ok(d) = std::fs::File::open(&dir) {
            let _ = d.sync_all();
        }
        self.envelope = Some(env);
        self.last_activity = std::time::Instant::now();
        Ok(())
    }

    fn require_unlocked(&self) -> R<()> {
        if self.is_unlocked() {
            Ok(())
        } else {
            Err(StoreError::Locked)
        }
    }

    pub fn collection(&self, id: &str) -> Option<&CollectionMeta> {
        self.index.collections.iter().find(|c| c.id == id)
    }
    pub fn item(&self, coll: &str, item: &str) -> Option<&ItemMeta> {
        self.collection(coll)?.items.iter().find(|i| i.id == item)
    }
    pub fn find_item(&self, item: &str) -> Option<(&CollectionMeta, &ItemMeta)> {
        self.index.collections.iter().find_map(|c| {
            c.items
                .iter()
                .find(|i| i.id == item)
                .map(|i| (c, i))
        })
    }
    pub fn read_alias(&self, alias: &str) -> Option<String> {
        self.index.aliases.get(alias).cloned()
    }

    fn create_collection_inner(&mut self, label: &str, alias: &str) -> R<String> {
        let id = new_id("c");
        let t = now();
        self.index.collections.push(CollectionMeta {
            id: id.clone(),
            label: if label.is_empty() { "Keyring".into() } else { label.into() },
            created: t,
            modified: t,
            items: Vec::new(),
        });
        if !alias.is_empty() {
            self.index.aliases.insert(alias.to_string(), id.clone());
        }
        Ok(id)
    }

    pub fn create_collection(&mut self, label: &str, alias: &str) -> R<String> {
        self.require_unlocked()?;
        let id = self.create_collection_inner(label, alias)?;
        self.save()?;
        Ok(id)
    }

    pub fn set_alias(&mut self, alias: &str, coll: Option<&str>) -> R<()> {
        self.require_unlocked()?;
        match coll {
            Some(id) => {
                if self.collection(id).is_none() {
                    return Err(StoreError::NoSuchCollection);
                }
                self.index.aliases.insert(alias.to_string(), id.to_string());
            }
            None => {
                self.index.aliases.remove(alias);
            }
        }
        self.save()
    }

    pub fn delete_collection(&mut self, id: &str) -> R<Vec<String>> {
        self.require_unlocked()?;
        let pos = self
            .index
            .collections
            .iter()
            .position(|c| c.id == id)
            .ok_or(StoreError::NoSuchCollection)?;
        let coll = self.index.collections.remove(pos);
        let item_ids: Vec<String> = coll.items.iter().map(|i| i.id.clone()).collect();
        if let Some(map) = self.secrets.as_mut() {
            for iid in &item_ids {
                if let Some(mut v) = map.remove(iid) {
                    v.zeroize();
                }
            }
        }
        self.index.aliases.retain(|_, v| v != id);
        self.save()?;
        Ok(item_ids)
    }

    pub fn set_collection_label(&mut self, id: &str, label: &str) -> R<()> {
        self.require_unlocked()?;
        let c = self
            .index
            .collections
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or(StoreError::NoSuchCollection)?;
        c.label = label.to_string();
        c.modified = now();
        self.save()
    }

    /// Create (or with `replace`, update the item in this
    /// collection whose attributes match exactly).
    pub fn create_item(
        &mut self,
        coll_id: &str,
        label: &str,
        attributes: BTreeMap<String, String>,
        content_type: &str,
        secret: Vec<u8>,
        replace: bool,
    ) -> R<String> {
        self.require_unlocked()?;
        let t = now();
        let existing = if replace {
            self.collection(coll_id).and_then(|c| {
                c.items
                    .iter()
                    .find(|i| i.attributes == attributes)
                    .map(|i| i.id.clone())
            })
        } else {
            None
        };
        let item_id = match existing {
            Some(id) => {
                let c = self
                    .index
                    .collections
                    .iter_mut()
                    .find(|c| c.id == coll_id)
                    .ok_or(StoreError::NoSuchCollection)?;
                let it = c
                    .items
                    .iter_mut()
                    .find(|i| i.id == id)
                    .ok_or(StoreError::NoSuchItem)?;
                it.label = label.to_string();
                it.content_type = content_type.to_string();
                it.modified = t;
                c.modified = t;
                id
            }
            None => {
                let id = new_id("i");
                let c = self
                    .index
                    .collections
                    .iter_mut()
                    .find(|c| c.id == coll_id)
                    .ok_or(StoreError::NoSuchCollection)?;
                c.items.push(ItemMeta {
                    id: id.clone(),
                    label: label.to_string(),
                    attributes,
                    content_type: content_type.to_string(),
                    created: t,
                    modified: t,
                });
                c.modified = t;
                id
            }
        };
        if let Some(map) = self.secrets.as_mut() {
            if let Some(mut old) = map.insert(item_id.clone(), secret) {
                old.zeroize();
            }
        }
        self.save()?;
        Ok(item_id)
    }

    pub fn delete_item(&mut self, coll_id: &str, item_id: &str) -> R<()> {
        self.require_unlocked()?;
        let c = self
            .index
            .collections
            .iter_mut()
            .find(|c| c.id == coll_id)
            .ok_or(StoreError::NoSuchCollection)?;
        let pos = c
            .items
            .iter()
            .position(|i| i.id == item_id)
            .ok_or(StoreError::NoSuchItem)?;
        c.items.remove(pos);
        c.modified = now();
        if let Some(map) = self.secrets.as_mut() {
            if let Some(mut v) = map.remove(item_id) {
                v.zeroize();
            }
        }
        self.save()
    }

    pub fn set_item_label(&mut self, coll: &str, item: &str, label: &str) -> R<()> {
        self.require_unlocked()?;
        let it = self.item_mut(coll, item)?;
        it.label = label.to_string();
        it.modified = now();
        self.save()
    }
    pub fn set_item_attributes(
        &mut self,
        coll: &str,
        item: &str,
        attrs: BTreeMap<String, String>,
    ) -> R<()> {
        self.require_unlocked()?;
        let it = self.item_mut(coll, item)?;
        it.attributes = attrs;
        it.modified = now();
        self.save()
    }
    pub fn set_item_type(&mut self, coll: &str, item: &str, ty: &str) -> R<()> {
        self.require_unlocked()?;
        let it = self.item_mut(coll, item)?;
        it.content_type = ty.to_string();
        it.modified = now();
        self.save()
    }
    fn item_mut(&mut self, coll: &str, item: &str) -> R<&mut ItemMeta> {
        self.index
            .collections
            .iter_mut()
            .find(|c| c.id == coll)
            .ok_or(StoreError::NoSuchCollection)?
            .items
            .iter_mut()
            .find(|i| i.id == item)
            .ok_or(StoreError::NoSuchItem)
    }

    pub fn get_secret(&mut self, item_id: &str) -> R<Vec<u8>> {
        self.require_unlocked()?;
        self.last_activity = std::time::Instant::now();
        self.secrets
            .as_ref()
            .and_then(|m| m.get(item_id).cloned())
            .ok_or(StoreError::NoSuchItem)
    }

    pub fn set_secret(&mut self, item_id: &str, secret: Vec<u8>) -> R<()> {
        self.require_unlocked()?;
        if self.find_item(item_id).is_none() {
            return Err(StoreError::NoSuchItem);
        }
        if let Some(map) = self.secrets.as_mut() {
            if let Some(mut old) = map.insert(item_id.to_string(), secret) {
                old.zeroize();
            }
        }
        self.save()
    }

    /// Exact-match attribute search (empty query matches
    /// all). Works while locked, from the plaintext index.
    pub fn search(
        &self,
        attrs: &BTreeMap<String, String>,
        only_collection: Option<&str>,
    ) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for c in &self.index.collections {
            if let Some(only) = only_collection {
                if c.id != only {
                    continue;
                }
            }
            for i in &c.items {
                if attrs.iter().all(|(k, v)| i.attributes.get(k) == Some(v)) {
                    out.push((c.id.clone(), i.id.clone()));
                }
            }
        }
        out
    }
}

/// Default keyring location: $MARKHOR_SECRETS_FILE, else
/// $XDG_DATA_HOME/markhor/keyring.json, else
/// ~/.local/share/markhor/keyring.json.
pub fn default_path() -> PathBuf {
    if let Ok(p) = std::env::var("MARKHOR_SECRETS_FILE") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    if let Ok(d) = std::env::var("XDG_DATA_HOME") {
        if !d.is_empty() {
            return PathBuf::from(d).join("markhor").join("keyring.json");
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/root".into());
    PathBuf::from(home)
        .join(".local/share/markhor/keyring.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_store(name: &str) -> (PathBuf, Store) {
        let dir = std::env::temp_dir().join(format!(
            "markhor-secrets-test-{}-{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("keyring.json");
        let store = Store::load(path.clone()).unwrap();
        (path, store)
    }

    #[test]
    fn create_store_search_lock_unlock_round_trip() {
        let (path, mut s) = tmp_store("roundtrip");
        assert!(!s.exists() && !s.is_unlocked());
        s.unlock("correct horse").unwrap();
        assert!(s.exists() && s.is_unlocked());
        let login = s.read_alias("default").expect("default alias");
        assert_eq!(s.collection(&login).unwrap().label, "Login");
        let mut attrs = BTreeMap::new();
        attrs.insert("service".into(), "mail".into());
        attrs.insert("user".into(), "alex".into());
        let item = s.create_item(&login, "Mail", attrs.clone(),
            "text/plain", b"hunter2-secret".to_vec(), true).unwrap();
        assert_eq!(s.get_secret(&item).unwrap(), b"hunter2-secret");
        assert_eq!(s.search(&attrs, None).len(), 1);
        // No plaintext secret (or password) on disk, 0600.
        let on_disk = std::fs::read_to_string(&path).unwrap();
        assert!(!on_disk.contains("hunter2-secret"));
        assert!(!on_disk.contains("correct horse"));
        assert!(!on_disk.contains(&hex_encode(b"hunter2-secret")));
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        // Locked: search still finds it, secret refused.
        s.lock();
        assert_eq!(s.search(&attrs, None).len(), 1);
        assert_eq!(s.get_secret(&item), Err(StoreError::Locked));
        // Wrong password rejected, right one works after reload.
        let mut s2 = Store::load(path.clone()).unwrap();
        assert_eq!(s2.unlock("wrong"), Err(StoreError::BadPassword));
        s2.unlock("correct horse").unwrap();
        assert_eq!(s2.get_secret(&item).unwrap(), b"hunter2-secret");
        // Replace by identical attributes updates in place.
        let item2 = s2.create_item(&login, "Mail 2", attrs,
            "text/plain", b"new-secret".to_vec(), true).unwrap();
        assert_eq!(item, item2);
        assert_eq!(s2.get_secret(&item).unwrap(), b"new-secret");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn tampered_index_fails_unlock() {
        let (path, mut s) = tmp_store("tamper");
        s.unlock("pw123456").unwrap();
        let login = s.read_alias("default").unwrap();
        let mut attrs = BTreeMap::new();
        attrs.insert("service".into(), "bank".into());
        s.create_item(&login, "Bank", attrs, "text/plain",
            b"vault-code".to_vec(), false).unwrap();
        drop(s);
        // Attacker re-points the item at another service.
        let text = std::fs::read_to_string(&path).unwrap()
            .replace("\"bank\"", "\"evil\"");
        std::fs::write(&path, text).unwrap();
        let mut s2 = Store::load(path.clone()).unwrap();
        assert_eq!(s2.unlock("pw123456"), Err(StoreError::BadPassword));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn insecure_permissions_refused() {
        let (path, mut s) = tmp_store("perms");
        s.unlock("pw123456").unwrap();
        drop(s);
        std::fs::set_permissions(&path,
            std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(Store::load(path.clone()),
            Err(StoreError::InsecurePermissions(0o644))));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn change_password_rekeys() {
        let (path, mut s) = tmp_store("chpw");
        s.unlock("old-password").unwrap();
        let login = s.read_alias("default").unwrap();
        let item = s.create_item(&login, "Mail", BTreeMap::new(),
            "text/plain", b"mail-secret".to_vec(), false).unwrap();
        s.lock();
        assert_eq!(s.change_password("wrong", "new-password"),
            Err(StoreError::BadPassword));
        s.change_password("old-password", "new-password").unwrap();
        s.lock();
        let mut s2 = Store::load(path.clone()).unwrap();
        assert_eq!(s2.unlock("old-password"), Err(StoreError::BadPassword));
        s2.unlock("new-password").unwrap();
        assert_eq!(s2.get_secret(&item).unwrap(), b"mail-secret");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn collections_aliases_and_delete() {
        let (path, mut s) = tmp_store("colls");
        s.unlock("pw123456").unwrap();
        let work = s.create_collection("Work", "work").unwrap();
        assert_eq!(s.read_alias("work").as_deref(), Some(work.as_str()));
        let item = s.create_item(&work, "VPN", BTreeMap::new(),
            "text/plain", b"vpn-secret".to_vec(), false).unwrap();
        s.delete_collection(&work).unwrap();
        assert!(s.read_alias("work").is_none());
        assert_eq!(s.get_secret(&item), Err(StoreError::NoSuchItem));
        s.lock();
        assert_eq!(s.create_collection("X", ""),
            Err(StoreError::Locked));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }
}
