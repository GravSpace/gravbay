//! Portable `gravbay-pool-key:v1:...` unlock bundle for the shared Storage Pool group key.

use std::fmt;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::{CoreError, CoreResult, PoolEncryptionMode, SecretString};

/// Prefix identifying an encoded Storage Pool group unlock bundle.
pub const POOL_SHARE_BUNDLE_PREFIX: &str = "gravbay-pool-key:v1:";

const BUNDLE_VERSION: u8 = 1;

/// Shareable/backup bundle containing the Storage Pool group encryption mode and shared passphrase.
#[derive(Clone)]
pub struct PoolShareBundle {
    /// Group encryption mode (`ContentOnly` or `ContentAndNames`).
    pub mode: PoolEncryptionMode,
    /// Shared `GBE1` passphrase stored in the OS keychain (`pool_group:enc`).
    pub key: SecretString,
}

impl fmt::Debug for PoolShareBundle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PoolShareBundle")
            .field("mode", &self.mode)
            .field("key", &self.key)
            .finish()
    }
}

#[derive(Serialize)]
struct PoolBundlePayload<'a> {
    v: u8,
    mode: PoolEncryptionMode,
    key: &'a str,
}

#[derive(Deserialize)]
struct PoolBundlePayloadOwned {
    v: u8,
    mode: PoolEncryptionMode,
    key: String,
}

impl PoolShareBundle {
    /// Encode this bundle as a single-line `gravbay-pool-key:v1:<base64url>` string.
    ///
    /// # Errors
    /// Returns an error if the passphrase is empty or encryption mode is `Off`.
    pub fn encode(&self) -> CoreResult<String> {
        let key_str = self.key.expose_secret();
        if key_str.is_empty() {
            return Err(CoreError::Config {
                message: "Pool group encryption passphrase cannot be empty.".to_string(),
            });
        }
        if !self.mode.is_enabled() {
            return Err(CoreError::Config {
                message: "Enable pool encryption before exporting an unlock bundle.".to_string(),
            });
        }
        let payload = PoolBundlePayload {
            v: BUNDLE_VERSION,
            mode: self.mode,
            key: key_str,
        };
        let json = serde_json::to_vec(&payload).map_err(|err| CoreError::Config {
            message: format!("Failed to encode pool unlock bundle: {err}"),
        })?;
        Ok(format!(
            "{POOL_SHARE_BUNDLE_PREFIX}{}",
            URL_SAFE_NO_PAD.encode(json)
        ))
    }

    /// Decode a `gravbay-pool-key:v1:<base64url>` string without leaking secrets in errors.
    ///
    /// # Errors
    /// Returns a sanitized error if prefix, base64, JSON, version, mode, or key is invalid.
    pub fn decode(raw: &str) -> CoreResult<Self> {
        let trimmed = raw.trim();
        let Some(encoded) = trimmed.strip_prefix(POOL_SHARE_BUNDLE_PREFIX) else {
            return Err(CoreError::Config {
                message: "Invalid pool unlock bundle format (expected gravbay-pool-key:v1:...)."
                    .to_string(),
            });
        };
        let bytes = URL_SAFE_NO_PAD
            .decode(encoded.trim())
            .map_err(|_| CoreError::Config {
                message: "Invalid pool unlock bundle encoding.".to_string(),
            })?;
        let payload: PoolBundlePayloadOwned =
            serde_json::from_slice(&bytes).map_err(|_| CoreError::Config {
                message: "Invalid pool unlock bundle payload.".to_string(),
            })?;
        if payload.v != BUNDLE_VERSION {
            return Err(CoreError::Config {
                message: format!("Unsupported pool unlock bundle version: {}.", payload.v),
            });
        }
        if !payload.mode.is_enabled() {
            return Err(CoreError::Config {
                message: "Pool unlock bundle has encryption disabled.".to_string(),
            });
        }
        if payload.key.is_empty() {
            return Err(CoreError::Config {
                message: "Pool unlock bundle does not contain a passphrase.".to_string(),
            });
        }
        Ok(Self {
            mode: payload.mode,
            key: SecretString::new(payload.key),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_pool_share_bundle_and_redacts_debug() {
        let bundle = PoolShareBundle {
            mode: PoolEncryptionMode::ContentAndNames,
            key: SecretString::new("pool-master-secret!"),
        };
        let encoded = bundle.encode().expect("encode");
        assert!(encoded.starts_with(POOL_SHARE_BUNDLE_PREFIX));
        assert!(!encoded.contains("pool-master-secret"));
        assert!(!format!("{bundle:?}").contains("pool-master-secret"));

        let decoded = PoolShareBundle::decode(&format!(" {encoded}\n")).expect("decode");
        assert_eq!(decoded.mode, PoolEncryptionMode::ContentAndNames);
        assert_eq!(decoded.key.expose_secret(), "pool-master-secret!");
    }

    #[test]
    fn rejects_invalid_or_off_bundle() {
        assert!(PoolShareBundle::decode("bad-prefix").is_err());
        let off = PoolShareBundle {
            mode: PoolEncryptionMode::Off,
            key: SecretString::new("secret"),
        };
        assert!(off.encode().is_err());
    }
}
