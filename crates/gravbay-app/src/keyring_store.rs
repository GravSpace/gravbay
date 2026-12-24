//! OS keychain implementation backed by `keyring`.

use gravbay_core::{CoreError, CoreResult, CredentialStore, SecretString};
use keyring::Entry;

const SERVICE_NAME: &str = "io.gravbay.desktop";

/// Credential store persisting secrets in Keychain / Secret Service / Windows Credential Manager.
#[allow(dead_code)]
#[derive(Debug, Default, Clone, Copy)]
pub struct KeyringStore;

impl KeyringStore {
    fn entry(key: &str) -> CoreResult<Entry> {
        Entry::new(SERVICE_NAME, key).map_err(|err| CoreError::Keychain {
            message: err.to_string(),
        })
    }
}

impl CredentialStore for KeyringStore {
    fn set_secret(&self, key: &str, secret: &SecretString) -> CoreResult<()> {
        Self::entry(key)?
            .set_password(secret.expose_secret())
            .map_err(|err| CoreError::Keychain {
                message: err.to_string(),
            })
    }

    fn get_secret(&self, key: &str) -> CoreResult<Option<SecretString>> {
        match Self::entry(key)?.get_password() {
            Ok(password) => Ok(Some(SecretString::new(password))),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(CoreError::Keychain {
                message: err.to_string(),
            }),
        }
    }

    fn delete_secret(&self, key: &str) -> CoreResult<()> {
        match Self::entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(CoreError::Keychain {
                message: err.to_string(),
            }),
        }
    }
}
