//! Password manager with optional master-password encryption (AES-256-GCM + Argon2id).

use std::path::PathBuf;

use aes_gcm::aead::{Aead, KeyInit, OsRng, rand_core::RngCore};
use aes_gcm::{Aes256Gcm, Nonce};
use serde::{Deserialize, Serialize};

use crate::settings::Settings;

const MAGIC_PLAIN: &[u8; 8] = b"SZPWM0\x00\x00";
const MAGIC_ENC: &[u8; 8] = b"SZPWM1\x00\x00";

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct PasswordEntry {
    #[serde(default)]
    pub display: String,
    pub password: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Vault {
    #[serde(default)]
    pub entries: Vec<PasswordEntry>,
    /// True when the file on disk is encrypted with a master password.
    #[serde(skip)]
    pub encrypted: bool,
}

impl Vault {
    pub fn path() -> PathBuf {
        Settings::config_dir().join("passwords.dat")
    }

    /// Load without decrypting; returns (vault, needs_master).
    pub fn load() -> (Vault, bool) {
        let Ok(bytes) = std::fs::read(Self::path()) else {
            return (Vault::default(), false);
        };
        if bytes.len() > 8 && &bytes[..8] == MAGIC_ENC {
            return (Vault { entries: Vec::new(), encrypted: true }, true);
        }
        if bytes.len() > 8 && &bytes[..8] == MAGIC_PLAIN {
            if let Ok(v) = serde_json::from_slice::<Vec<PasswordEntry>>(&bytes[8..]) {
                return (Vault { entries: v, encrypted: false }, false);
            }
        }
        // Tolerate a legacy plain JSON file.
        if let Ok(v) = serde_json::from_slice::<Vec<PasswordEntry>>(&bytes) {
            return (Vault { entries: v, encrypted: false }, false);
        }
        (Vault::default(), false)
    }

    /// Decrypt with the master password.
    pub fn unlock(master: &str) -> Option<Vault> {
        let bytes = std::fs::read(Self::path()).ok()?;
        if bytes.len() < 8 + 16 + 12 + 16 || &bytes[..8] != MAGIC_ENC {
            return None;
        }
        let salt = &bytes[8..24];
        let nonce = &bytes[24..36];
        let ct = &bytes[36..];
        let key = derive_key(master, salt)?;
        let cipher = Aes256Gcm::new_from_slice(&key).ok()?;
        let plain = cipher.decrypt(Nonce::from_slice(nonce), ct).ok()?;
        let entries: Vec<PasswordEntry> = serde_json::from_slice(&plain).ok()?;
        Some(Vault {
            entries,
            encrypted: true,
        })
    }

    pub fn save(&self, master: Option<&str>) {
        let dir = Settings::config_dir();
        let _ = std::fs::create_dir_all(&dir);
        let json = serde_json::to_vec(&self.entries).unwrap_or_default();
        let bytes = match master.filter(|m| !m.is_empty()) {
            Some(m) => {
                let mut salt = [0u8; 16];
                let mut nonce = [0u8; 12];
                OsRng.fill_bytes(&mut salt);
                OsRng.fill_bytes(&mut nonce);
                let Some(key) = derive_key(m, &salt) else { return };
                let Ok(cipher) = Aes256Gcm::new_from_slice(&key) else {
                    return;
                };
                let Ok(ct) = cipher.encrypt(Nonce::from_slice(&nonce), json.as_slice()) else {
                    return;
                };
                let mut out = Vec::with_capacity(8 + 16 + 12 + ct.len());
                out.extend_from_slice(MAGIC_ENC);
                out.extend_from_slice(&salt);
                out.extend_from_slice(&nonce);
                out.extend_from_slice(&ct);
                out
            }
            None => {
                let mut out = Vec::with_capacity(8 + json.len());
                out.extend_from_slice(MAGIC_PLAIN);
                out.extend_from_slice(&json);
                out
            }
        };
        let tmp = dir.join("passwords.dat.tmp");
        if std::fs::write(&tmp, &bytes).is_ok() {
            let _ = std::fs::rename(&tmp, Self::path());
        }
    }

    pub fn add(&mut self, password: String, display: String) {
        self.entries.push(PasswordEntry { display, password });
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.entries.len() {
            self.entries.remove(index);
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

fn derive_key(password: &str, salt: &[u8]) -> Option<[u8; 32]> {
    let mut key = [0u8; 32];
    argon2::Argon2::default()
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .ok()?;
    Some(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_derivation_is_stable() {
        let a = derive_key("secret", b"0123456789abcdef").unwrap();
        let b = derive_key("secret", b"0123456789abcdef").unwrap();
        assert_eq!(a, b);
        let c = derive_key("other", b"0123456789abcdef").unwrap();
        assert_ne!(a, c);
    }
}
