//! Unified error types for Gravbay core and protocol implementations.

use thiserror::Error;

/// Unified result alias used across Gravbay library crates.
pub type CoreResult<T> = Result<T, CoreError>;

/// Errors returned by filesystem, config, bookmark, and security operations.
#[derive(Debug, Error)]
pub enum CoreError {
    /// Target remote or local path does not exist.
    #[error("path not found: {path}. Check the path and refresh the folder.")]
    NotFound {
        /// Missing path.
        path: String,
    },

    /// Server or operating system refused access.
    #[error("permission denied for {path}. Check account permissions on the server.")]
    PermissionDenied {
        /// Restricted path.
        path: String,
    },

    /// Authentication failed (wrong password, key, passphrase, or agent).
    #[error("authentication failed for {target}: {reason}. Verify your credentials in the bookmark settings.")]
    AuthFailed {
        /// Host or bookmark label.
        target: String,
        /// Safe, non-secret explanation.
        reason: String,
    },

    /// Interactive authentication is required before the session can be used (e.g. Telegram OTP / 2FA).
    #[error("interactive sign-in required for {target}: {reason}")]
    AuthRequired {
        /// Bookmark or account label.
        target: String,
        /// Short explanation shown before launching sign-in UI.
        reason: String,
    },

    /// Server rejected the request permanently (non-transient HTTP/FTP status).
    #[error("server rejected request for {path} ({status}): {message}")]
    RemoteRejected {
        /// Protocol status code (e.g. HTTP 405, 411, 423 or FTP 550/553).
        status: u16,
        /// Target remote path.
        path: String,
        /// Safe server diagnostic text.
        message: String,
    },

    /// Remote host key does not match the stored fingerprint.
    #[error("host key changed for {host}:{port} (expected {expected}, got {actual}). Confirm identity before continuing.")]
    HostKeyMismatch {
        /// Server hostname.
        host: String,
        /// Server port.
        port: u16,
        /// Previously trusted fingerprint.
        expected: String,
        /// Newly observed fingerprint.
        actual: String,
    },

    /// Remote host key is not yet in `known_hosts`.
    #[error("unknown host key for {host}:{port} ({fingerprint}). Trust this host to continue.")]
    UnknownHostKey {
        /// Server hostname.
        host: String,
        /// Server port.
        port: u16,
        /// Observed SHA-256 fingerprint.
        fingerprint: String,
    },

    /// Network connection failed or timed out.
    #[error("connection failed: {message}. Check network access, host, and port.")]
    Connection {
        /// Diagnostic message.
        message: String,
    },

    /// Operation exceeded its configured timeout.
    #[error("operation timed out: {operation}. Check server load and retry.")]
    Timeout {
        /// Timed-out operation name.
        operation: String,
    },

    /// Supplied path failed validation.
    #[error("invalid path '{path}': {reason}.")]
    InvalidPath {
        /// Raw input path.
        path: String,
        /// Validation failure reason.
        reason: String,
    },

    /// Requested operation is not supported by this protocol.
    #[error("{operation} is not supported by {protocol}.")]
    Unsupported {
        /// Operation name.
        operation: &'static str,
        /// Protocol display name.
        protocol: &'static str,
    },

    /// Failed to access local configuration or known_hosts storage.
    #[error("configuration error: {message}.")]
    Config {
        /// Diagnostic message.
        message: String,
    },

    /// Failed to read or write the OS credential store.
    #[error("credential store error: {message}. Ensure your OS keychain is unlocked.")]
    Keychain {
        /// Safe diagnostic message (never contains secret material).
        message: String,
    },

    /// Wrapped local or network I/O error.
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

impl CoreError {
    /// Return `true` when the error is likely transient and worth retrying.
    #[must_use]
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            Self::Connection { .. } | Self::Timeout { .. } | Self::Io(_)
        )
    }
}
