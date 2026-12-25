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
