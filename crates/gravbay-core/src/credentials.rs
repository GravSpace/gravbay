//! Redacted secret wrapper and OS credential store abstraction.

use std::collections::HashMap;
use std::fmt;
use std::sync::Mutex;

use zeroize::ZeroizeOnDrop;

use crate::{CoreError, CoreResult};

/// In-memory secret string that zeroes on drop and redacts `Debug`/`Display`.
#[derive(Clone, ZeroizeOnDrop)]
pub struct SecretString(String);

impl SecretString {
    /// Wrap a secret value.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Expose the secret value only at the authentication boundary.
    #[must_use]
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString([REDACTED])")
    }
}

impl fmt::Display for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// Abstraction over OS keychain storage (`keyring` in `gravbay-app`).
pub trait CredentialStore: Send + Sync {
    /// Store or overwrite a secret for `key`.
    fn set_secret(&self, key: &str, secret: &SecretString) -> CoreResult<()>;

    /// Retrieve a secret for `key`, or `Ok(None)` if not stored.
    fn get_secret(&self, key: &str) -> CoreResult<Option<SecretString>>;

    /// Remove a secret for `key` if present.
    fn delete_secret(&self, key: &str) -> CoreResult<()>;
}

/// In-memory credential store for unit tests and ephemeral sessions.
#[derive(Default)]
pub struct MemoryCredentialStore {
    entries: Mutex<HashMap<String, SecretString>>,
}

impl CredentialStore for MemoryCredentialStore {
    fn set_secret(&self, key: &str, secret: &SecretString) -> CoreResult<()> {
        let mut guard = self.entries.lock().map_err(|_| CoreError::Keychain {
            message: "in-memory credential store lock poisoned".to_string(),
        })?;
        guard.insert(key.to_string(), secret.clone());
        Ok(())
    }

    fn get_secret(&self, key: &str) -> CoreResult<Option<SecretString>> {
        let guard = self.entries.lock().map_err(|_| CoreError::Keychain {
            message: "in-memory credential store lock poisoned".to_string(),
        })?;
        Ok(guard.get(key).cloned())
    }

    fn delete_secret(&self, key: &str) -> CoreResult<()> {
        let mut guard = self.entries.lock().map_err(|_| CoreError::Keychain {
            message: "in-memory credential store lock poisoned".to_string(),
        })?;
        guard.remove(key);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{CredentialStore, MemoryCredentialStore, SecretString};

    #[test]
    fn secret_string_redacts_debug_and_display() {
        let secret = SecretString::new("super-secret-password");
        assert_eq!(format!("{secret:?}"), "SecretString([REDACTED])");
        assert_eq!(format!("{secret}"), "[REDACTED]");
        assert_eq!(secret.expose_secret(), "super-secret-password");
    }

    #[test]
    fn memory_store_roundtrip() {
        let store = MemoryCredentialStore::default();
        store
            .set_secret("sftp:prod", &SecretString::new("pw123"))
            .expect("set secret");
        assert_eq!(
            store
                .get_secret("sftp:prod")
                .expect("get secret")
                .expect("present")
                .expose_secret(),
            "pw123"
        );
        store.delete_secret("sftp:prod").expect("delete secret");
        assert!(store.get_secret("sftp:prod").expect("get").is_none());
    }
}
