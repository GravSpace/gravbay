//! Portable `gravbay-key:v1:...` unlock bundle for sharing Telegram Drive encryption keys.

use std::fmt;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use serde::{Deserialize, Serialize};

use crate::{CoreError, CoreResult, SecretString, TelegramFormat, TelegramTarget};

/// Prefix identifying an encoded Telegram Drive unlock bundle.
pub const SHARE_BUNDLE_PREFIX: &str = "gravbay-key:v1:";

/// Alias prefix for unlock bundles targeting `storage-object` (`gravspace`) drives.
pub const GRAVSPACE_SHARE_BUNDLE_PREFIX: &str = "gravspace-key:v1:";

/// Current schema version for [`TelegramShareBundle`].
const BUNDLE_VERSION: u8 = 1;

/// Shareable Telegram Drive target metadata paired with its encryption passphrase.
///
/// The wrapped passphrase uses [`SecretString`] so `Debug` and `Display` never leak it.
#[derive(Clone)]
pub struct TelegramShareBundle {
    /// Target chat type (`Channel` or `Supergroup`).
    pub target: TelegramTarget,
    /// Optional Telegram peer ID string (e.g. `"-1006041034640"`).
    pub chat_id: Option<String>,
    /// Whether the Supergroup maps top-level folders to Forum Topics.
    pub use_topics: bool,
    /// Wire/index format (`Gravbay` or `Gravspace`).
    pub format: TelegramFormat,
    /// Optional `storage-object` `telegram.db` path hint (for `Gravspace` decryption).
    pub gravspace_db_path: Option<String>,
    /// Shared encryption passphrase stored in each member's OS keychain.
    pub key: SecretString,
}

impl fmt::Debug for TelegramShareBundle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TelegramShareBundle")
            .field("target", &self.target)
            .field("chat_id", &self.chat_id)
            .field("use_topics", &self.use_topics)
            .field("format", &self.format)
            .field("gravspace_db_path", &self.gravspace_db_path)
            .field("key", &self.key)
            .finish()
    }
}

#[derive(Serialize, Deserialize)]
struct BundlePayload<'a> {
    v: u8,
    target: &'a str,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    topics: bool,
    #[serde(default, skip_serializing_if = "is_gravbay_format")]
    format: TelegramFormat,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    db_path: Option<String>,
    key: String,
}

#[derive(Deserialize)]
struct BundlePayloadOwned {
    v: u8,
    target: String,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    topics: bool,
    #[serde(default)]
    format: Option<TelegramFormat>,
    #[serde(default)]
    db_path: Option<String>,
    key: String,
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn is_gravbay_format(v: &TelegramFormat) -> bool {
    *v == TelegramFormat::Gravbay
}

impl TelegramShareBundle {
    /// Encode this bundle as a single-line `gravbay-key:v1:<base64url>` string.
    ///
    /// # Errors
    /// Returns an error if the passphrase is empty or JSON serialization fails.
    pub fn encode(&self) -> CoreResult<String> {
        let key_str = self.key.expose_secret();
        if key_str.is_empty() {
            return Err(CoreError::Config {
                message: "Encryption unlock key cannot be empty.".to_string(),
            });
        }
        let target = match self.target {
            TelegramTarget::Supergroup => "supergroup",
            TelegramTarget::Channel => "channel",
            TelegramTarget::SavedMessages => {
                return Err(CoreError::Config {
                    message: "Saved Messages cannot be shared with other members.".to_string(),
                });
            }
        };
        let id = self
            .chat_id
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let db_path = self
            .gravspace_db_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToOwned::to_owned);
        let payload = BundlePayload {
            v: BUNDLE_VERSION,
            target,
            id,
            topics: self.target == TelegramTarget::Supergroup && self.use_topics,
            format: self.format,
            db_path,
            key: key_str.to_string(),
        };
        let prefix = if self.format == TelegramFormat::Gravspace {
            GRAVSPACE_SHARE_BUNDLE_PREFIX
        } else {
            SHARE_BUNDLE_PREFIX
        };
        let json = serde_json::to_vec(&payload).map_err(|err| CoreError::Config {
            message: format!("Failed to encode unlock bundle: {err}"),
        })?;
        Ok(format!("{prefix}{}", URL_SAFE_NO_PAD.encode(json)))
    }

    /// Decode a `gravbay-key:v1:...` or `gravspace-key:v1:...` string without leaking secrets.
    ///
    /// # Errors
    /// Returns a sanitized error if the prefix, base64, JSON schema, version, or key is invalid.
    pub fn decode(raw: &str) -> CoreResult<Self> {
        let trimmed = raw.trim();
        let (encoded, default_fmt) = if let Some(rest) = trimmed.strip_prefix(SHARE_BUNDLE_PREFIX) {
            (rest, TelegramFormat::Gravbay)
        } else if let Some(rest) = trimmed.strip_prefix(GRAVSPACE_SHARE_BUNDLE_PREFIX) {
            (rest, TelegramFormat::Gravspace)
        } else {
            return Err(CoreError::Config {
                message: "Invalid unlock bundle format (expected gravbay-key:v1:... or gravspace-key:v1:...).".to_string(),
            });
        };
        let bytes = URL_SAFE_NO_PAD
            .decode(encoded.trim())
            .map_err(|_| CoreError::Config {
                message: "Invalid unlock bundle encoding.".to_string(),
            })?;
        let payload: BundlePayloadOwned =
            serde_json::from_slice(&bytes).map_err(|_| CoreError::Config {
                message: "Invalid unlock bundle payload.".to_string(),
            })?;
        if payload.v != BUNDLE_VERSION {
            return Err(CoreError::Config {
                message: format!("Unsupported unlock bundle version: {}.", payload.v),
            });
        }
        let target = match payload.target.as_str() {
            "channel" => TelegramTarget::Channel,
            "supergroup" => TelegramTarget::Supergroup,
            _ => {
                return Err(CoreError::Config {
                    message: "Unsupported target type in unlock bundle.".to_string(),
                });
            }
        };
        if payload.key.is_empty() {
            return Err(CoreError::Config {
                message: "Unlock bundle does not contain an encryption key.".to_string(),
            });
        }
        let chat_id = payload
            .id
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        let gravspace_db_path = payload
            .db_path
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        Ok(Self {
            target,
            chat_id,
            use_topics: target == TelegramTarget::Supergroup && payload.topics,
            format: payload.format.unwrap_or(default_fmt),
            gravspace_db_path,
            key: SecretString::new(payload.key),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_channel_and_supergroup_bundles() {
        let ch = TelegramShareBundle {
            target: TelegramTarget::Channel,
            chat_id: Some("-1006041034640".to_string()),
            use_topics: true,
            format: TelegramFormat::Gravbay,
            gravspace_db_path: None,
            key: SecretString::new("s3cr3t-pass-!@#"),
        };
        let encoded = ch.encode().expect("encode channel");
        assert!(encoded.starts_with(SHARE_BUNDLE_PREFIX));
        assert!(!encoded.contains("s3cr3t-pass"));

        let decoded = TelegramShareBundle::decode(&format!("  {encoded}\n")).expect("decode");
        assert_eq!(decoded.target, TelegramTarget::Channel);
        assert_eq!(decoded.chat_id.as_deref(), Some("-1006041034640"));
        assert!(!decoded.use_topics);
        assert_eq!(decoded.format, TelegramFormat::Gravbay);
        assert_eq!(decoded.key.expose_secret(), "s3cr3t-pass-!@#");
        assert!(!format!("{decoded:?}").contains("s3cr3t-pass"));

        let sg = TelegramShareBundle {
            target: TelegramTarget::Supergroup,
            chat_id: Some("-100999".to_string()),
            use_topics: true,
            format: TelegramFormat::Gravspace,
            gravspace_db_path: Some("/tmp/telegram.db".to_string()),
            key: SecretString::new("group-key"),
        };
        let enc_sg = sg.encode().expect("enc");
        assert!(enc_sg.starts_with(GRAVSPACE_SHARE_BUNDLE_PREFIX));
        let dec_sg = TelegramShareBundle::decode(&enc_sg).expect("dec");
        assert_eq!(dec_sg.target, TelegramTarget::Supergroup);
        assert!(dec_sg.use_topics);
        assert_eq!(dec_sg.format, TelegramFormat::Gravspace);
        assert_eq!(dec_sg.gravspace_db_path.as_deref(), Some("/tmp/telegram.db"));
        assert_eq!(dec_sg.key.expose_secret(), "group-key");
    }

    #[test]
    fn rejects_invalid_and_redacts_errors() {
        assert!(TelegramShareBundle::decode("plain-secret-xyz").is_err());
        let bad_b64 = TelegramShareBundle::decode("gravbay-key:v1:!!!notbase64!!!");
        assert!(bad_b64.is_err());
        let bad_ver = URL_SAFE_NO_PAD.encode(br#"{"v":2,"target":"channel","key":"leak-me"}"#);
        let err = TelegramShareBundle::decode(&format!("{SHARE_BUNDLE_PREFIX}{bad_ver}"))
            .expect_err("must reject v2");
        assert!(!err.to_string().contains("leak-me"));

        let empty_key = URL_SAFE_NO_PAD.encode(br#"{"v":1,"target":"channel","key":""}"#);
        assert!(TelegramShareBundle::decode(&format!("{SHARE_BUNDLE_PREFIX}{empty_key}")).is_err());

        let saved = TelegramShareBundle {
            target: TelegramTarget::SavedMessages,
            chat_id: None,
            use_topics: false,
            format: TelegramFormat::Gravbay,
            gravspace_db_path: None,
            key: SecretString::new("abc"),
        };
        assert!(saved.encode().is_err());
    }
}
