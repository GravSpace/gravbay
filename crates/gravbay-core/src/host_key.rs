//! Local `known_hosts` fingerprint store for Trust-On-First-Use (TOFU) verification.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{AppConfig, CoreError, CoreResult};

/// Verification outcome for a remote host's public key or certificate fingerprint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostKeyStatus {
    /// Fingerprint matches the previously trusted record.
    Trusted,
    /// Host has not been seen before; prompt the user before trusting.
    Unknown {
        /// Newly observed SHA-256 fingerprint.
        fingerprint: String,
    },
    /// Fingerprint differs from the stored record; block until confirmed.
    Mismatch {
        /// Previously trusted fingerprint.
        expected: String,
        /// Newly observed fingerprint.
        actual: String,
    },
}

/// Format raw key bytes as an OpenSSH-style `SHA256:...` fingerprint.
#[must_use]
pub fn format_sha256_fingerprint(key_bytes: &[u8]) -> String {
    let digest = Sha256::digest(key_bytes);
    format!("SHA256:{}", STANDARD_NO_PAD.encode(digest))
}

/// Persisted mapping of `host:port` to trusted SHA-256 fingerprint strings.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HostKeyStore {
    hosts: BTreeMap<String, String>,
}

impl HostKeyStore {
    /// Default storage path next to `config.toml`.
    pub fn default_path() -> CoreResult<PathBuf> {
        Ok(AppConfig::config_dir()?.join("known_hosts.toml"))
    }

    /// Load trusted host keys from `path`, returning an empty store if missing.
    pub fn load_from(path: &Path) -> CoreResult<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path).map_err(|err| CoreError::Config {
            message: format!("failed to read {}: {err}", path.display()),
        })?;
        toml::from_str(&raw).map_err(|err| CoreError::Config {
            message: format!("failed to parse {}: {err}", path.display()),
        })
    }

    /// Save trusted host keys to `path`.
    pub fn save_to(&self, path: &Path) -> CoreResult<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|err| CoreError::Config {
                message: format!("failed to create {}: {err}", parent.display()),
            })?;
        }
        let encoded = toml::to_string_pretty(self).map_err(|err| CoreError::Config {
            message: format!("failed to encode known_hosts: {err}"),
        })?;
        fs::write(path, encoded).map_err(|err| CoreError::Config {
            message: format!("failed to write {}: {err}", path.display()),
        })
    }

    /// Verify a host's fingerprint against stored entries.
    #[must_use]
    pub fn verify(&self, host: &str, port: u16, fingerprint: &str) -> HostKeyStatus {
        let key = endpoint_key(host, port);
        match self.hosts.get(&key) {
            None => HostKeyStatus::Unknown {
                fingerprint: fingerprint.to_string(),
            },
            Some(expected) if expected == fingerprint => HostKeyStatus::Trusted,
            Some(expected) => HostKeyStatus::Mismatch {
                expected: expected.clone(),
                actual: fingerprint.to_string(),
            },
        }
    }

    /// Trust and record a host's SHA-256 fingerprint.
    pub fn trust(&mut self, host: &str, port: u16, fingerprint: impl Into<String>) {
        self.hosts
            .insert(endpoint_key(host, port), fingerprint.into());
    }

    /// List all stored `(host:port, fingerprint)` entries sorted by endpoint.
    #[must_use]
    pub fn entries(&self) -> Vec<(String, String)> {
        self.hosts
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// Remove a previously trusted `host:port` record. Returns `true` if removed.
    pub fn remove(&mut self, endpoint: &str) -> bool {
        self.hosts.remove(endpoint).is_some()
    }
}

fn endpoint_key(host: &str, port: u16) -> String {
    format!("{}:{}", host.trim().to_lowercase(), port)
}

#[cfg(test)]
mod tests {
    use super::{format_sha256_fingerprint, HostKeyStatus, HostKeyStore};

    #[test]
    fn tofu_transitions_unknown_to_trusted_to_mismatch() {
        let mut store = HostKeyStore::default();
        let fp1 = format_sha256_fingerprint(b"key-one");
        let fp2 = format_sha256_fingerprint(b"key-two");

        assert_eq!(
            store.verify("prod.example", 22, &fp1),
            HostKeyStatus::Unknown {
                fingerprint: fp1.clone()
            }
        );

        store.trust("prod.example", 22, fp1.clone());
        assert_eq!(
            store.verify("PROD.EXAMPLE", 22, &fp1),
            HostKeyStatus::Trusted
        );
        assert_eq!(
            store.verify("prod.example", 22, &fp2),
            HostKeyStatus::Mismatch {
                expected: fp1,
                actual: fp2,
            }
        );
    }
}
