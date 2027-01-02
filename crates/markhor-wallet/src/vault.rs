// SPDX-License-Identifier: GPL-3.0-or-later
//! Encrypted-at-rest vault envelope, shared design with
//! markhor-wallet (duplicated per crate: no new shared
//! crate was authorised, and each app must build alone).
//!
//! Design — same audited primitives and parameters as
//! markhor-secrets (inspected first; its Store API is a
//! Secret Service keyring with a plaintext index, which
//! is the wrong shape for a passwords vault, so the
//! primitives are reused, not the API):
//!   key = Argon2id(password, 16-byte random salt,
//!                  m=32 MiB, t=3, p=1)  [OWASP-strong]
//!   body = XChaCha20-Poly1305(key, 24-byte random
//!          nonce, plaintext, AAD = format+version+KDF)
//! The WHOLE payload (titles, usernames, everything) is
//! inside the ciphertext — unlike markhor-secrets there
//! is no plaintext index, so a copied vault file reveals
//! only its size and KDF parameters. Files are written
//! 0600 in a 0700 directory, atomically (tmp + rename).
//! Wrong password and tampering are indistinguishable
//! (AEAD failure), so the file is not an oracle.
//!
//! Honest limits: no protection while unlocked (malware
//! as the same user can read process memory / the X11
//! clipboard); no secure enclave / TPM binding; the
//! master password is the only factor; forgotten =
//! unrecoverable, by design. Key material is zeroized
//! on lock/drop; plaintext entry Strings are cleared on
//! lock but Rust String reallocations during editing
//! may leave copies in freed heap — best effort, stated.

use std::io::Write as _;
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};

use chacha20poly1305::aead::{Aead as _, KeyInit as _, OsRng, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use zeroize::Zeroize as _;

pub const FORMAT_VERSION: u32 = 1;
pub const KDF_M_KIB: u32 = 32 * 1024;
pub const KDF_T: u32 = 3;
pub const KDF_P: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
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
    ciphertext_hex: String,
}

#[derive(Debug, PartialEq)]
pub enum VaultError {
    Io(String),
    Corrupt(String),
    /// Wrong password OR tampered file (same answer).
    BadPassword,
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VaultError::Io(e) => write!(f, "vault io: {}", e),
            VaultError::Corrupt(e) => write!(f, "vault corrupt: {}", e),
            VaultError::BadPassword => write!(f, "wrong master password"),
        }
    }
}
impl std::error::Error for VaultError {}
pub type R<T> = Result<T, VaultError>;

pub fn random_bytes(n: usize) -> Vec<u8> {
    use chacha20poly1305::aead::rand_core::RngCore as _;
    let mut v = vec![0u8; n];
    OsRng.fill_bytes(&mut v);
    v
}

pub fn new_id() -> String {
    hex_encode(&random_bytes(8))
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
        return Err(VaultError::Corrupt("kdf parameters out of range".into()));
    }
    let salt = hex_decode(&kdf.salt_hex)
        .filter(|s| s.len() >= 16)
        .ok_or_else(|| VaultError::Corrupt("bad salt".into()))?;
    let params = argon2::Params::new(kdf.m_kib, kdf.t, kdf.p, Some(32))
        .map_err(|e| VaultError::Corrupt(e.to_string()))?;
    let ctx = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut key = [0u8; 32];
    ctx.hash_password_into(password, &salt, &mut key)
        .map_err(|e| VaultError::Corrupt(e.to_string()))?;
    Ok(key)
}

fn aad(format: &str, version: u32, kdf: &KdfParams) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "format": format, "version": version, "kdf": kdf,
    }))
    .unwrap_or_default()
}

/// Encrypt `plaintext` under `password`; returns the
/// envelope JSON text. Fresh salt+nonce every save, so
/// two saves of identical data share no bytes.
pub fn encrypt(format: &str, password: &[u8], plaintext: &[u8]) -> R<String> {
    encrypt_params(format, password, plaintext, KDF_M_KIB, KDF_T, KDF_P)
}

fn encrypt_params(
    format: &str,
    password: &[u8],
    plaintext: &[u8],
    m_kib: u32,
    t: u32,
    p: u32,
) -> R<String> {
    let kdf = KdfParams {
        algo: "argon2id".into(),
        m_kib,
        t,
        p,
        salt_hex: hex_encode(&random_bytes(16)),
    };
    let mut key = derive_key(password, &kdf)?;
    let nonce = random_bytes(24);
    let cipher = XChaCha20Poly1305::new((&key).into());
    let ct = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload { msg: plaintext, aad: &aad(format, FORMAT_VERSION, &kdf) },
        )
        .map_err(|_| VaultError::Corrupt("encrypt failed".into()));
    key.zeroize();
    let env = Envelope {
        format: format.into(),
        version: FORMAT_VERSION,
        kdf,
        nonce_hex: hex_encode(&nonce),
        ciphertext_hex: hex_encode(&ct?),
    };
    serde_json::to_string_pretty(&env).map_err(|e| VaultError::Corrupt(e.to_string()))
}

pub fn decrypt(format: &str, password: &[u8], text: &str) -> R<Vec<u8>> {
    let env: Envelope =
        serde_json::from_str(text).map_err(|e| VaultError::Corrupt(e.to_string()))?;
    if env.format != format || env.version != FORMAT_VERSION {
        return Err(VaultError::Corrupt(format!(
            "not a {} v{} vault",
            format, FORMAT_VERSION
        )));
    }
    let nonce = hex_decode(&env.nonce_hex)
        .filter(|n| n.len() == 24)
        .ok_or_else(|| VaultError::Corrupt("bad nonce".into()))?;
    let ct = hex_decode(&env.ciphertext_hex)
        .ok_or_else(|| VaultError::Corrupt("bad ciphertext".into()))?;
    let mut key = derive_key(password, &env.kdf)?;
    let cipher = XChaCha20Poly1305::new((&key).into());
    let pt = cipher
        .decrypt(
            XNonce::from_slice(&nonce),
            Payload { msg: &ct, aad: &aad(format, env.version, &env.kdf) },
        )
        .map_err(|_| VaultError::BadPassword);
    key.zeroize();
    pt
}

/// Atomic 0600 write in a 0700 directory.
pub fn save_file(path: &Path, text: &str) -> R<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| VaultError::Io(e.to_string()))?;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700));
    }
    let tmp: PathBuf = path.with_extension("tmp");
    {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| VaultError::Io(e.to_string()))?;
        f.write_all(text.as_bytes())
            .map_err(|e| VaultError::Io(e.to_string()))?;
        f.sync_all().map_err(|e| VaultError::Io(e.to_string()))?;
    }
    std::fs::rename(&tmp, path).map_err(|e| VaultError::Io(e.to_string()))?;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
    Ok(())
}

pub fn load_file(path: &Path) -> R<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(VaultError::Io(e.to_string())),
    }
}

/// Default per-app data path under XDG_DATA_HOME.
pub fn data_path(app: &str, file: &str) -> PathBuf {
    if let Ok(x) = std::env::var("XDG_DATA_HOME") {
        if !x.is_empty() {
            return PathBuf::from(x).join(app).join(file);
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
    PathBuf::from(home).join(".local/share").join(app).join(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Fast KDF for tests only (floor of the accepted range).
    fn enc(pw: &[u8], pt: &[u8]) -> String {
        encrypt_params("markhor-test", pw, pt, 8 * 1024, 1, 1).unwrap()
    }

    #[test]
    fn roundtrip_and_no_plaintext_leak() {
        let env = enc(b"correct horse", b"{\"site\":\"example.com\",\"pw\":\"hunter2\"}");
        assert!(!env.contains("example.com") && !env.contains("hunter2"));
        let pt = decrypt("markhor-test", b"correct horse", &env).unwrap();
        assert_eq!(pt, b"{\"site\":\"example.com\",\"pw\":\"hunter2\"}");
    }

    #[test]
    fn wrong_password_and_tamper_fail_same_way() {
        let env = enc(b"right", b"secret");
        assert_eq!(decrypt("markhor-test", b"wrong", &env), Err(VaultError::BadPassword));
        // Flip a ciphertext hex digit.
        let mut v: serde_json::Value = serde_json::from_str(&env).unwrap();
        let ct = v["ciphertext_hex"].as_str().unwrap().to_string();
        let flipped = format!("{}{}", if ct.starts_with('0') { "1" } else { "0" }, &ct[1..]);
        v["ciphertext_hex"] = serde_json::json!(flipped);
        assert_eq!(
            decrypt("markhor-test", b"right", &v.to_string()),
            Err(VaultError::BadPassword)
        );
        // Tamper with KDF params (AAD covers them).
        let mut v2: serde_json::Value = serde_json::from_str(&env).unwrap();
        v2["kdf"]["t"] = serde_json::json!(2);
        assert_eq!(
            decrypt("markhor-test", b"right", &v2.to_string()),
            Err(VaultError::BadPassword)
        );
        // Wrong app format is rejected, not decrypted.
        assert!(matches!(
            decrypt("markhor-other", b"right", &env),
            Err(VaultError::Corrupt(_))
        ));
    }

    #[test]
    fn fresh_salt_and_nonce_each_save() {
        assert_ne!(enc(b"pw", b"same"), enc(b"pw", b"same"));
    }

    #[test]
    fn hostile_kdf_params_capped() {
        let env = enc(b"pw", b"x");
        let mut v: serde_json::Value = serde_json::from_str(&env).unwrap();
        v["kdf"]["m_kib"] = serde_json::json!(u32::MAX);
        assert!(matches!(
            decrypt("markhor-test", b"pw", &v.to_string()),
            Err(VaultError::Corrupt(_))
        ));
    }

    #[test]
    fn save_load_0600() {
        let dir = std::env::temp_dir().join(format!("markhor-vault-test-{}", std::process::id()));
        let path = dir.join("vault.json");
        save_file(&path, "hello").unwrap();
        assert_eq!(load_file(&path).unwrap().as_deref(), Some("hello"));
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
