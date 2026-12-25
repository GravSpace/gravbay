//! Protocol implementations behind Cargo feature flags.
//!
//! Supported features: `sftp`, `ftp` (FTP + FTPS), `webdav`, `s3` (`aws-sdk-s3`), and `telegram`.

#![deny(missing_docs)]

use std::sync::Arc;

use gravbay_core::{
    Bookmark, CoreError, CoreResult, HostKeyStore, ProtocolKind, RemoteFs, SecretString,
};

#[cfg(feature = "sftp")]
pub mod sftp;

#[cfg(feature = "ftp")]
pub mod ftp;

#[cfg(feature = "webdav")]
pub mod webdav;

#[cfg(feature = "s3")]
pub mod s3;

#[cfg(feature = "telegram")]
pub mod telegram;

/// Connect to a remote bookmark using the matching protocol backend.
pub async fn connect(
    bookmark: &Bookmark,
    secret: Option<&SecretString>,
    host_keys: Arc<tokio::sync::Mutex<HostKeyStore>>,
) -> CoreResult<Arc<dyn RemoteFs>> {
    match bookmark.protocol {
        #[cfg(feature = "sftp")]
        ProtocolKind::Sftp => {
            let client = sftp::SftpClient::connect(bookmark, secret, host_keys).await?;
            Ok(Arc::new(client))
        }
        #[cfg(feature = "ftp")]
        ProtocolKind::Ftp | ProtocolKind::Ftps => {
            let client = ftp::FtpClient::connect(bookmark, secret, host_keys).await?;
            Ok(Arc::new(client))
        }
        #[cfg(feature = "webdav")]
        ProtocolKind::WebDav => {
            let client = webdav::WebDavClient::connect(bookmark, secret).await?;
            Ok(Arc::new(client))
        }
        #[cfg(feature = "s3")]
        ProtocolKind::S3 => {
            let client = s3::S3Client::connect(bookmark, secret).await?;
            Ok(Arc::new(client))
        }
        #[cfg(feature = "telegram")]
        ProtocolKind::Telegram => {
            let client = telegram::TelegramClient::connect(bookmark, secret).await?;
            Ok(Arc::new(client))
        }
        #[allow(unreachable_patterns)]
        _ => Err(CoreError::Unsupported {
            operation: "connect",
            protocol: bookmark.protocol.display_name(),
        }),
    }
}
