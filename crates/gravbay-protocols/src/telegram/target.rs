//! Telegram target resolution (`Channel`, `Group`/megagroup, `SavedMessages`)
//! and effective member role detection for non-admin permissions.

use grammers_client::peer::Peer;
use grammers_client::Client;
use grammers_mtsender::InvocationError;
use grammers_session::types::{PeerAuth, PeerId, PeerRef};
use grammers_tl_types as tl;
use gravbay_core::{CoreError, CoreResult, TelegramTarget};

use super::auth::map_inv_err;
use super::transfer::with_flood_wait;

pub(super) const DEFAULT_CHANNEL_TITLE: &str = "Gravbay Drive";

/// Kind of Telegram storage target detected after resolving a peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TargetKind {
    BroadcastChannel,
    Megagroup,
    BasicGroup,
    SavedMessages,
}

impl TargetKind {
    pub(super) const fn display_label(self) -> &'static str {
        match self {
            Self::BroadcastChannel => "Broadcast Channel",
            Self::Megagroup => "Supergroup",
            Self::BasicGroup => "Group",
            Self::SavedMessages => "Saved Messages",
        }
    }

    pub(super) const fn supports_members(self) -> bool {
        !matches!(self, Self::SavedMessages)
    }
}

/// Effective write/management capability of the logged-in user in a Telegram target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AccessRole {
    /// Saved Messages owner, channel/group creator, or admin who can edit/delete/pin manifest.
    OwnerOrAdmin,
    /// Permitted uploader without manifest-pinning rights (megagroup member allowed to send
    /// media, or limited broadcast-channel admin with `post_messages` only).
    Contributor { self_user_id: i64 },
    /// Broadcast channel subscriber or restricted group member (download/preview only).
    ReadOnlyMember,
}

impl AccessRole {
    pub(super) const fn can_write(self) -> bool {
        matches!(self, Self::OwnerOrAdmin | Self::Contributor { .. })
    }

    pub(super) const fn can_manage_manifest(self) -> bool {
        matches!(self, Self::OwnerOrAdmin)
    }

    pub(super) fn can_delete_part(self, sender_id: Option<i64>, unmanaged: bool) -> bool {
        match self {
            Self::OwnerOrAdmin => true,
            Self::Contributor { self_user_id } => {
                !unmanaged && self_user_id != 0 && sender_id == Some(self_user_id)
            }
            Self::ReadOnlyMember => false,
        }
    }

    pub(super) const fn self_user_id(self) -> Option<i64> {
        match self {
            Self::Contributor { self_user_id } if self_user_id != 0 => Some(self_user_id),
            _ => None,
        }
    }

    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::OwnerOrAdmin => "owner_admin",
            Self::Contributor { .. } => "contributor",
            Self::ReadOnlyMember => "read_only",
        }
    }

    pub(super) const fn display_label(self) -> &'static str {
        match self {
            Self::OwnerOrAdmin => "Admin",
            Self::Contributor { .. } => "Contributor",
            Self::ReadOnlyMember => "Read-only",
        }
    }
}

/// Resolved destination peer, role, and stable local cache namespace key.
pub(super) struct ResolvedTarget {
    pub(super) peer: PeerRef,
    pub(super) role: AccessRole,
    pub(super) target_kind: TargetKind,
    pub(super) target_key: String,
    pub(super) display_id: Option<i64>,
    pub(super) self_user_id: Option<i64>,
    pub(super) is_forum: bool,
}

/// Resolve Saved Messages or a private channel/megagroup (never auto-creating when `chat_id` is set).
pub(super) async fn resolve_target(
    client: &Client,
    target: TelegramTarget,
    chat_id: Option<i64>,
) -> CoreResult<ResolvedTarget> {
    let me = with_flood_wait(|| client.get_me()).await?;
    let self_user_id = me.id().bare_id();

    if target == TelegramTarget::SavedMessages {
        let peer = me.to_ref().await.ok().flatten().unwrap_or(PeerRef {
            id: PeerId::self_user(),
            auth: PeerAuth::default(),
        });
        let key = format!("saved:{}", self_user_id.unwrap_or(0));
        return Ok(ResolvedTarget {
            peer,
            role: AccessRole::OwnerOrAdmin,
            target_kind: TargetKind::SavedMessages,
            target_key: key,
            display_id: self_user_id,
            self_user_id,
            is_forum: false,
        });
    }

    let mut dialogs = client.iter_dialogs();
    while let Some(dialog) = dialogs.next().await.map_err(map_inv_err)? {
        let matched = match dialog.peer() {
            Peer::Channel(ch) => peer_matches(ch.id(), chat_id, Some(ch.title())),
            Peer::Group(g) => peer_matches(g.id(), chat_id, g.title()),
            Peer::User(_) | Peer::Community(_) => false,
        };
        if !matched {
            continue;
        }
        let peer_ref = dialog.peer_ref();
        let role = detect_peer_role(dialog.peer(), self_user_id.unwrap_or(0));
        let target_kind = detect_target_kind(dialog.peer());
        let display_id = peer_ref.id.bot_api_dialog_id().or_else(|| peer_ref.id.bare_id());
        let key = format!("peer:{}", peer_ref.id.bot_api_dialog_id().unwrap_or(0));
        let is_forum = detect_is_forum(dialog.peer());
        return Ok(ResolvedTarget {
            peer: peer_ref,
            role,
            target_kind,
            target_key: key,
            display_id,
            self_user_id,
            is_forum,
        });
    }

    if chat_id.is_some() {
        return Err(CoreError::NotFound {
            path: format!("Telegram channel {:?}", chat_id),
        });
    }

    let is_megagroup = target == TelegramTarget::Supergroup;
    let created = create_default_channel(client, is_megagroup).await?;
    let display_id = created.id.bot_api_dialog_id().or_else(|| created.id.bare_id());
    let key = format!("peer:{}", created.id.bot_api_dialog_id().unwrap_or(0));
    Ok(ResolvedTarget {
        peer: created,
        role: AccessRole::OwnerOrAdmin,
        target_kind: if is_megagroup {
            TargetKind::Megagroup
        } else {
            TargetKind::BroadcastChannel
        },
        target_key: key,
        display_id,
        self_user_id,
        is_forum: false,
    })
}

fn detect_is_forum(peer: &Peer) -> bool {
    match peer {
        Peer::Group(g) => matches!(&g.raw, tl::enums::Chat::Channel(ch) if ch.forum),
        _ => false,
    }
}

fn detect_target_kind(peer: &Peer) -> TargetKind {
    match peer {
        Peer::User(_) => TargetKind::SavedMessages,
        Peer::Channel(_) => TargetKind::BroadcastChannel,
        Peer::Group(g) => match &g.raw {
            tl::enums::Chat::Channel(_) => TargetKind::Megagroup,
            _ => TargetKind::BasicGroup,
        },
        Peer::Community(_) => TargetKind::BroadcastChannel,
    }
}

fn peer_matches(peer_id: PeerId, target_id: Option<i64>, title: Option<&str>) -> bool {
    if let Some(id) = target_id {
        peer_id.bare_id() == Some(id.abs()) || peer_id.bot_api_dialog_id() == Some(id)
    } else {
        title.is_some_and(|t| t.eq_ignore_ascii_case(DEFAULT_CHANNEL_TITLE))
    }
}

fn detect_peer_role(peer: &Peer, self_user_id: i64) -> AccessRole {
    match peer {
        Peer::User(_) => AccessRole::OwnerOrAdmin,
        Peer::Channel(ch) => match &ch.raw.admin_rights {
            _ if ch.raw.creator => AccessRole::OwnerOrAdmin,
            Some(tl::enums::ChatAdminRights::Rights(r)) => {
                if r.pin_messages && r.edit_messages && r.delete_messages {
                    AccessRole::OwnerOrAdmin
                } else if r.post_messages {
                    AccessRole::Contributor { self_user_id }
                } else {
                    AccessRole::ReadOnlyMember
                }
            }
            None => AccessRole::ReadOnlyMember,
        },
        Peer::Group(g) => detect_group_role(&g.raw, self_user_id),
        Peer::Community(_) => AccessRole::ReadOnlyMember,
    }
}

fn detect_group_role(raw: &tl::enums::Chat, self_user_id: i64) -> AccessRole {
    match raw {
        tl::enums::Chat::Channel(ch) => {
            if ch.creator {
                return AccessRole::OwnerOrAdmin;
            }
            if let Some(tl::enums::ChatAdminRights::Rights(r)) = &ch.admin_rights {
                if r.pin_messages && r.delete_messages {
                    return AccessRole::OwnerOrAdmin;
                }
                if r.post_messages || r.edit_messages {
                    return AccessRole::Contributor { self_user_id };
                }
            }
            let blocked_send = match &ch.banned_rights {
                Some(tl::enums::ChatBannedRights::Rights(b)) => b.send_messages || b.send_media,
                None => false,
            } || match &ch.default_banned_rights {
                Some(tl::enums::ChatBannedRights::Rights(b)) => b.send_messages || b.send_media,
                None => false,
            };
            if blocked_send {
                AccessRole::ReadOnlyMember
            } else {
                AccessRole::Contributor { self_user_id }
            }
        }
        tl::enums::Chat::Chat(basic) => {
            if basic.creator {
                AccessRole::OwnerOrAdmin
            } else {
                AccessRole::Contributor { self_user_id }
            }
        }
        _ => AccessRole::ReadOnlyMember,
    }
}

async fn create_default_channel(client: &Client, is_megagroup: bool) -> CoreResult<PeerRef> {
    let req = tl::functions::channels::CreateChannel {
        broadcast: !is_megagroup,
        megagroup: is_megagroup,
        for_import: false,
        forum: false,
        title: DEFAULT_CHANNEL_TITLE.to_string(),
        about: "Gravbay cloud storage drive (managed automatically)".to_string(),
        geo_point: None,
        address: None,
        ttl_period: None,
    };
    let updates = with_flood_wait(|| client.invoke(&req)).await?;
    let chats = match updates {
        tl::enums::Updates::Updates(u) => u.chats,
        tl::enums::Updates::Combined(u) => u.chats,
        _ => Vec::new(),
    };
    for chat in chats {
        if let tl::enums::Chat::Channel(ch) = chat {
            if let (Some(id), Some(access_hash)) = (PeerId::channel(ch.id), ch.access_hash) {
                return Ok(PeerRef {
                    id,
                    auth: PeerAuth::from_hash(access_hash),
                });
            }
        }
    }
    Err(CoreError::Connection {
        message: "Telegram created channel but returned no access hash".to_string(),
    })
}

/// Convert permission-related Telegram RPC errors into `CoreError::PermissionDenied`
/// so read-only/contributor denials do not falsely mark the session disconnected.
pub(super) fn map_write_err(path: &str, err: InvocationError) -> CoreError {
    if let InvocationError::Rpc(ref rpc) = err {
        if matches!(
            rpc.name.as_str(),
            "CHAT_ADMIN_REQUIRED"
                | "CHAT_WRITE_FORBIDDEN"
                | "MESSAGE_DELETE_FORBIDDEN"
                | "MESSAGE_EDIT_TIME_EXPIRED"
        ) {
            return CoreError::PermissionDenied {
                path: path.to_string(),
            };
        }
    }
    map_inv_err(err)
}

#[cfg(test)]
mod tests {
    use super::AccessRole;

    #[test]
    fn role_capability_matrix_matches_policy() {
        let owner = AccessRole::OwnerOrAdmin;
        assert!(owner.can_write());
        assert!(owner.can_manage_manifest());
        assert!(owner.can_delete_part(Some(10), true));

        let contrib = AccessRole::Contributor { self_user_id: 42 };
        assert!(contrib.can_write());
        assert!(!contrib.can_manage_manifest());
        assert!(contrib.can_delete_part(Some(42), false));
        assert!(!contrib.can_delete_part(Some(99), false));
        assert!(!contrib.can_delete_part(Some(42), true));

        let ro = AccessRole::ReadOnlyMember;
        assert!(!ro.can_write());
        assert!(!ro.can_manage_manifest());
        assert!(!ro.can_delete_part(Some(42), false));
    }
}
