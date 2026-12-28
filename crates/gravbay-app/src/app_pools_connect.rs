//! Pool member connection helper supporting `ProxyJump` (`N10`) and per-member `GBE1` encryption (`N12`).

use std::sync::Arc;

use gravbay_core::{
    AuthMethod, Bookmark, CoreResult, CredentialStore, HostKeyStore, PoolMemberConfig,
    ProtocolKind,
};
use gravbay_protocols::pool::ConnectedPoolMember;
use tokio::sync::Mutex;

use crate::keyring_store::KeyringStore;
use crate::ops::lookup_connect_secret;

/// Return `true` when a pool member already encrypts payloads on its own backend.
pub(crate) fn is_member_self_encrypted(bm: &Bookmark) -> bool {
    bm.encrypt_files
        || matches!(
            bm.auth,
            AuthMethod::Telegram {
                encrypt_files: true,
                ..
            }
        )
}

/// Connect all enabled pool members honoring `jump_bookmark_id` and `bm.encrypt_files`.
pub(crate) async fn connect_pool_members(
    member_specs: Vec<(PoolMemberConfig, Bookmark)>,
    all_bookmarks: &[Bookmark],
    host_keys: Arc<Mutex<HostKeyStore>>,
) -> CoreResult<Vec<ConnectedPoolMember>> {
    let mut connected = Vec::new();
    for (cfg, bm) in member_specs {
        if !cfg.enabled {
            continue;
        }
        let secret = lookup_connect_secret(&bm)?;
        let jump_bm = bm
            .jump_bookmark_id
            .as_deref()
            .and_then(|jid| all_bookmarks.iter().find(|b| b.id == jid));
        let jump_secret = match jump_bm {
            Some(jb) => lookup_connect_secret(jb).ok().flatten(),
            None => None,
        };
        let enc_pass = if bm.encrypt_files && bm.protocol != ProtocolKind::Telegram {
            KeyringStore.get_secret(&bm.encryption_keychain_key())?
        } else {
            None
        };
        let jump_arg = jump_bm.map(|jb| (jb, jump_secret.as_ref()));
        let fs = gravbay_protocols::connect_with_options(
            &bm,
            secret.as_ref(),
            Arc::clone(&host_keys),
            jump_arg,
            enc_pass.as_ref(),
        )
        .await?;
        let self_enc = is_member_self_encrypted(&bm);
        connected.push(ConnectedPoolMember {
            config: cfg,
            label: bm.name,
            member_self_encrypted: self_enc,
            fs,
        });
    }
    Ok(connected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravbay_core::TelegramTarget;

    #[test]
    fn detects_self_encrypted_members_across_protocols() {
        let mut s3 = Bookmark::new(
            "1",
            "S3",
            ProtocolKind::S3,
            "s3.amazonaws.com",
            "",
            AuthMethod::S3AccessKey {
                access_key_id: "AKIAEXAMPLE".into(),
            },
        );
        assert!(!is_member_self_encrypted(&s3));
        s3.encrypt_files = true;
        assert!(is_member_self_encrypted(&s3));

        let tg_enc = Bookmark::new(
            "2",
            "TG",
            ProtocolKind::Telegram,
            "api.telegram.org",
            "",
            AuthMethod::Telegram {
                api_id: 1,
                target: TelegramTarget::SavedMessages,
                chat_id: None,
                encrypt_files: true,
                use_topics: false,
            },
        );
        assert!(is_member_self_encrypted(&tg_enc));
    }
}
