//! Interactive Telegram MTProto login modal state (Phone -> OTP -> optional 2FA).

use gravbay_core::Bookmark;

/// Active step inside the Telegram Drive sign-in dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TelegramAuthStep {
    /// Entering international phone number (`+62...`).
    Phone,
    /// Entering the login code sent by Telegram.
    Code,
    /// Entering optional 2FA cloud password.
    Password2Fa,
}

/// Transient dialog state for Telegram sign-in (secrets are never persisted).
#[derive(Debug, Clone)]
pub struct TelegramAuthDraft {
    pub bookmark: Bookmark,
    pub step: TelegramAuthStep,
    pub busy: bool,
    pub error: Option<String>,
}

impl TelegramAuthDraft {
    pub fn new(bookmark: Bookmark) -> Self {
        Self {
            bookmark,
            step: TelegramAuthStep::Phone,
            busy: false,
            error: None,
        }
    }

    pub fn step_index(&self) -> usize {
        match self.step {
            TelegramAuthStep::Phone => 1,
            TelegramAuthStep::Code => 2,
            TelegramAuthStep::Password2Fa => 3,
        }
    }
}

/// Interactive state for the Telegram Manage Access dialog.
#[derive(Debug, Clone)]
pub struct TelegramAccessDraft {
    pub bookmark_id: String,
    pub bookmark_name: String,
    pub target: gravbay_core::TelegramTarget,
    pub encrypt_files: bool,
    pub use_topics: bool,
    pub loading: bool,
    pub busy: bool,
    pub error: Option<String>,
    pub snapshot: Option<gravbay_core::RemoteAccessSnapshot>,
    /// Transient unlocked passphrase kept only while revealed (zeroized on drop/hide).
    pub revealed_key: Option<gravbay_core::SecretString>,
    /// Monotonic token invalidating older 15s auto-hide timers.
    pub reveal_gen: u64,
    /// True when `encrypt_files` is enabled but no passphrase was found in the OS keychain.
    pub key_missing: bool,
}

impl TelegramAccessDraft {
    pub fn new(
        bookmark_id: String,
        bookmark_name: String,
        target: gravbay_core::TelegramTarget,
        encrypt_files: bool,
        use_topics: bool,
    ) -> Self {
        Self {
            bookmark_id,
            bookmark_name,
            target,
            encrypt_files,
            use_topics,
            loading: true,
            busy: false,
            error: None,
            snapshot: None,
            revealed_key: None,
            reveal_gen: 0,
            key_missing: false,
        }
    }

    /// Clear any revealed encryption key from transient modal state and advance the timer token.
    pub fn hide_key(&mut self) {
        self.revealed_key = None;
        self.reveal_gen = self.reveal_gen.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hide_key_clears_secret_and_advances_generation() {
        let mut d = TelegramAccessDraft::new(
            "id".into(),
            "Drive".into(),
            gravbay_core::TelegramTarget::Channel,
            true,
            false,
        );
        d.revealed_key = Some(gravbay_core::SecretString::new("my-secret-pass"));
        let g0 = d.reveal_gen;
        assert!(!format!("{d:?}").contains("my-secret-pass"));
        d.hide_key();
        assert!(d.revealed_key.is_none());
        assert_eq!(d.reveal_gen, g0 + 1);
    }
}
