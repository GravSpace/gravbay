//! Pool member connection helper supporting `ProxyJump` (`N10`) and per-member `GBE1` encryption (`N12`).

use std::collections::HashSet;
use std::sync::Arc;

use gravbay_core::{AuthMethod, Bookmark, CoreError, CoreResult, HostKeyStore, PoolMemberConfig};
use gravbay_protocols::pool::ConnectedPoolMember;
use tokio::sync::Mutex;

use crate::ops::connect_bookmark_with_chain;

const MAX_JUMP_HOPS: usize = 5;

/// Outcome of connecting pool members, allowing partial/degraded pool startup.
pub(crate) struct PoolConnectReport {
    pub(crate) connected: Vec<ConnectedPoolMember>,
    pub(crate) skipped: Vec<(String, String)>,
}

/// Resolve an ordered `ProxyJump` chain (outermost bastion first) with cycle detection.
pub(crate) fn resolve_jump_chain<'a>(
    bm: &'a Bookmark,
    all_bookmarks: &'a [Bookmark],
) -> CoreResult<Vec<&'a Bookmark>> {
    let mut visited = HashSet::new();
    visited.insert(bm.id.as_str());
    let mut chain = Vec::new();
    let mut cursor = bm.jump_bookmark_id.as_deref();
    while let Some(jid) = cursor {
        if !visited.insert(jid) {
            return Err(CoreError::Config {
                message: format!("ProxyJump cycle detected at bookmark '{jid}'"),
            });
        }
        if chain.len() >= MAX_JUMP_HOPS {
            return Err(CoreError::Config {
                message: format!("ProxyJump chain exceeds {MAX_JUMP_HOPS} hops"),
            });
        }
        let Some(jb) = all_bookmarks.iter().find(|b| b.id == jid) else {
            return Err(CoreError::Config {
                message: format!("ProxyJump bookmark '{jid}' not found"),
            });
        };
        chain.push(jb);
        cursor = jb.jump_bookmark_id.as_deref();
    }
    chain.reverse();
    Ok(chain)
}

/// Owned variant of [`resolve_jump_chain`] for async tasks spawned from the UI thread.
pub(crate) fn resolve_jump_bookmarks(
    bm: &Bookmark,
    all_bookmarks: &[Bookmark],
) -> CoreResult<Vec<Bookmark>> {
    Ok(resolve_jump_chain(bm, all_bookmarks)?
        .into_iter()
        .cloned()
        .collect())
}

/// Resolve the active tab's `ProxyJump` chain, returning an empty list if unconfigured/missing.
pub(crate) fn resolve_active_jump_chain(
    app: &crate::app::GravbayApp,
    bm: Option<&Bookmark>,
) -> Vec<Bookmark> {
    bm.and_then(|b| resolve_jump_bookmarks(b, &app.bookmarks.config.bookmarks).ok())
        .unwrap_or_default()
}

/// Resolve a bookmark's `ProxyJump` chain, emitting an error toast and notifying GPUI on failure.
pub(crate) fn resolve_jump_or_toast(
    app: &mut crate::app::GravbayApp,
    bm: &Bookmark,
    cx: &mut gpui_kit::Context<crate::app::GravbayApp>,
) -> Result<Vec<Bookmark>, String> {
    resolve_jump_bookmarks(bm, &app.bookmarks.config.bookmarks).map_err(|err| {
        let msg = err.to_string();
        app.show_toast(crate::state::Toast::error(msg.clone()));
        cx.notify();
        msg
    })
}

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

/// Connect all enabled pool members honoring chained `ProxyJump` and per-member `GBE1` encryption.
pub(crate) async fn connect_pool_members(
    member_specs: Vec<(PoolMemberConfig, Bookmark)>,
    all_bookmarks: &[Bookmark],
    host_keys: Arc<Mutex<HostKeyStore>>,
) -> CoreResult<PoolConnectReport> {
    let mut connected = Vec::new();
    let mut skipped = Vec::new();
    let mut last_err = None;
    for (cfg, bm) in member_specs {
        if !cfg.enabled {
            continue;
        }
        match connect_one_member(&cfg, &bm, all_bookmarks, Arc::clone(&host_keys)).await {
            Ok(member) => connected.push(member),
            Err(err) => {
                skipped.push((bm.name.clone(), err.to_string()));
                last_err = Some(err);
            }
        }
    }
    if connected.is_empty() {
        return Err(last_err.unwrap_or_else(|| CoreError::Config {
            message: "No enabled pool members could be connected".to_string(),
        }));
    }
    Ok(PoolConnectReport { connected, skipped })
}

async fn connect_one_member(
    cfg: &PoolMemberConfig,
    bm: &Bookmark,
    all_bookmarks: &[Bookmark],
    host_keys: Arc<Mutex<HostKeyStore>>,
) -> CoreResult<ConnectedPoolMember> {
    let jump_bms = resolve_jump_bookmarks(bm, all_bookmarks)?;
    let fs = connect_bookmark_with_chain(bm, &jump_bms, host_keys).await?;
    Ok(ConnectedPoolMember {
        config: cfg.clone(),
        label: bm.name.clone(),
        member_self_encrypted: is_member_self_encrypted(bm),
        fs,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use gravbay_core::{ProtocolKind, TelegramTarget};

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
                format: gravbay_core::TelegramFormat::Gravbay,
                gravspace_db_path: None,
            },
        );
        assert!(is_member_self_encrypted(&tg_enc));
    }

    #[test]
    fn resolves_multihop_jump_chain_and_rejects_cycles() {
        let mut a = Bookmark::new("a", "Target", ProtocolKind::Sftp, "h1", "u", AuthMethod::Password);
        let mut b = Bookmark::new("b", "Hop1", ProtocolKind::Sftp, "h2", "u", AuthMethod::Password);
        let c = Bookmark::new("c", "Bastion", ProtocolKind::Sftp, "h3", "u", AuthMethod::Password);
        a.jump_bookmark_id = Some("b".into());
        b.jump_bookmark_id = Some("c".into());
        let all = vec![a.clone(), b.clone(), c.clone()];
        let chain = resolve_jump_chain(&a, &all).expect("chain");
        let ids: Vec<&str> = chain.iter().map(|x| x.id.as_str()).collect();
        assert_eq!(ids, vec!["c", "b"]);

        let mut missing = a.clone();
        missing.jump_bookmark_id = Some("nonexistent".into());
        let err = resolve_jump_chain(&missing, &all).unwrap_err();
        assert!(err.to_string().contains("nonexistent"));

        let mut cyc = c.clone();
        cyc.jump_bookmark_id = Some("a".into());
        assert!(resolve_jump_chain(&a.clone(), &[a, b, cyc]).is_err());
    }
}
