//! MTProto member management, invite links, and role updates for Telegram Drive.

use std::collections::HashMap;

use grammers_client::Client;
use grammers_mtsender::InvocationError;
use grammers_session::types::PeerRef;
use grammers_tl_types as tl;
use gravbay_core::{
    CoreError, CoreResult, MemberRole, RemoteAccessSnapshot, RemoteAccessSummary,
    RemoteInviteLink, RemoteMember,
};

use super::target::{map_write_err, AccessRole, TargetKind};
use super::transfer::with_flood_wait;

const MAX_MEMBERS_FETCH: i32 = 100;
const MAX_INVITES_FETCH: i32 = 20;

/// Build a concise UI access summary for the connected Telegram target.
pub(super) fn build_access_summary(
    target_kind: TargetKind,
    role: AccessRole,
    display_id: Option<i64>,
) -> RemoteAccessSummary {
    RemoteAccessSummary {
        role_label: role.display_label().to_string(),
        target_kind: target_kind.display_label().to_string(),
        target_id: display_id.map(|id| id.to_string()),
        can_manage_members: role.can_manage_manifest() && target_kind.supports_members(),
        is_saved_messages: !target_kind.supports_members(),
        manifest_note: Some(
            "gravbay_index.db.gz is the pinned remote folder index — do not delete it."
                .to_string(),
        ),
        oplog_pending: None,
    }
}

fn input_channel(peer: PeerRef) -> CoreResult<tl::enums::InputChannel> {
    let channel_id = peer.id.bare_id().ok_or(CoreError::Unsupported {
        operation: "member access",
        protocol: "Telegram",
    })?;
    Ok(tl::types::InputChannel {
        channel_id,
        access_hash: peer.auth.hash(),
    }
    .into())
}

fn input_user(user_id: i64, access_hash: Option<i64>) -> CoreResult<tl::enums::InputUser> {
    let hash = access_hash.ok_or_else(|| CoreError::Connection {
        message: "Missing Telegram user access hash; refresh the member list first.".to_string(),
    })?;
    Ok(tl::types::InputUser {
        user_id,
        access_hash: hash,
    }
    .into())
}

fn map_member_err(context: &str, err: InvocationError) -> CoreError {
    if let InvocationError::Rpc(ref rpc) = err {
        let msg = match rpc.name.as_str() {
            "USER_PRIVACY_RESTRICTED" => {
                "This user's privacy settings block direct invites. Share a private invite link instead."
            }
            "USER_ALREADY_PARTICIPANT" => "User is already a member of this storage target.",
            "USERNAME_NOT_OCCUPIED" => "Telegram username not found.",
            "USERNAME_INVALID" => "Invalid Telegram username.",
            "USERS_TOO_MUCH" => "Member limit reached for this Telegram chat.",
            "ADMINS_TOO_MUCH" => "Admin limit reached for this Telegram channel.",
            "USER_NOT_MUTUAL_CONTACT" => {
                "Telegram requires mutual contact to add this user. Share a private invite link instead."
            }
            _ => return map_write_err(context, err),
        };
        return CoreError::Connection {
            message: msg.to_string(),
        };
    }
    map_write_err(context, err)
}

fn normalize_username(raw: &str) -> CoreResult<String> {
    let trimmed = raw.trim().trim_start_matches('@');
    if trimmed.is_empty() || trimmed.len() < 3 {
        return Err(CoreError::Config {
            message: "Enter a valid Telegram @username.".to_string(),
        });
    }
    Ok(trimmed.to_string())
}

fn user_display(u: &tl::types::User) -> (String, Option<String>, Option<i64>) {
    let first = u.first_name.as_deref().unwrap_or("").trim();
    let last = u.last_name.as_deref().unwrap_or("").trim();
    let full = format!("{first} {last}").trim().to_string();
    let name = if !full.is_empty() {
        full
    } else if let Some(un) = u.username.as_deref().filter(|s| !s.is_empty()) {
        format!("@{un}")
    } else {
        format!("User {}", u.id)
    };
    (name, u.username.clone(), u.access_hash)
}

fn participant_role(p: &tl::enums::ChannelParticipant, target_kind: TargetKind) -> (i64, MemberRole) {
    match p {
        tl::enums::ChannelParticipant::Creator(c) => (c.user_id, MemberRole::Owner),
        tl::enums::ChannelParticipant::Admin(a) => {
            let role = match &a.admin_rights {
                tl::enums::ChatAdminRights::Rights(r)
                    if r.pin_messages && r.delete_messages && (target_kind != TargetKind::BroadcastChannel || r.edit_messages) =>
                {
                    MemberRole::Admin
                }
                tl::enums::ChatAdminRights::Rights(r) if r.post_messages || r.edit_messages => {
                    MemberRole::Contributor
                }
                _ => MemberRole::ReadOnly,
            };
            (a.user_id, role)
        }
        tl::enums::ChannelParticipant::Banned(b) => {
            let uid = match &b.peer {
                tl::enums::Peer::User(u) => u.user_id,
                _ => 0,
            };
            let restricted = match &b.banned_rights {
                tl::enums::ChatBannedRights::Rights(r) => r.send_messages || r.send_media,
            };
            let role = if restricted {
                MemberRole::ReadOnly
            } else {
                MemberRole::Contributor
            };
            (uid, role)
        }
        tl::enums::ChannelParticipant::Participant(m) => {
            let role = if target_kind == TargetKind::BroadcastChannel {
                MemberRole::ReadOnly
            } else {
                MemberRole::Contributor
            };
            (m.user_id, role)
        }
        tl::enums::ChannelParticipant::ParticipantSelf(m) => {
            let role = if target_kind == TargetKind::BroadcastChannel {
                MemberRole::ReadOnly
            } else {
                MemberRole::Contributor
            };
            (m.user_id, role)
        }
        tl::enums::ChannelParticipant::Left(_) => (0, MemberRole::ReadOnly),
    }
}

fn banned_rights(read_only: bool) -> tl::enums::ChatBannedRights {
    tl::types::ChatBannedRights {
        view_messages: false,
        send_messages: read_only,
        send_media: read_only,
        send_stickers: read_only,
        send_gifs: read_only,
        send_games: read_only,
        send_inline: read_only,
        embed_links: read_only,
        send_polls: read_only,
        change_info: true,
        invite_users: read_only,
        pin_messages: true,
        manage_topics: true,
        send_photos: read_only,
        send_videos: read_only,
        send_roundvideos: read_only,
        send_audios: read_only,
        send_voices: read_only,
        send_docs: read_only,
        send_plain: read_only,
        edit_rank: true,
        manage_linked_peers: true,
        send_reactions: read_only,
        until_date: 0,
    }
    .into()
}

fn admin_rights(allow_post: bool) -> tl::enums::ChatAdminRights {
    tl::types::ChatAdminRights {
        change_info: false,
        post_messages: allow_post,
        edit_messages: false,
        delete_messages: false,
        ban_users: false,
        invite_users: false,
        pin_messages: false,
        add_admins: false,
        anonymous: false,
        manage_call: false,
        other: false,
        manage_topics: false,
        post_stories: false,
        edit_stories: false,
        delete_stories: false,
        manage_direct_messages: false,
        manage_ranks: false,
        manage_linked_peers: false,
        manage_welcome_messages: false,
    }
    .into()
}

fn map_invite(inv: tl::enums::ExportedChatInvite) -> Option<RemoteInviteLink> {
    let tl::enums::ExportedChatInvite::ChatInviteExported(x) = inv else {
        return None;
    };
    Some(RemoteInviteLink {
        link: x.link,
        title: x.title,
        usage: x.usage.unwrap_or(0),
        usage_limit: x.usage_limit,
        revoked: x.revoked,
    })
}

/// Fetch members, active invite links, and default group upload policy.
pub(super) async fn load_access_snapshot(
    client: &Client,
    peer: PeerRef,
    target_kind: TargetKind,
    role: AccessRole,
    self_user_id: Option<i64>,
    display_id: Option<i64>,
) -> CoreResult<RemoteAccessSnapshot> {
    let summary = build_access_summary(target_kind, role, display_id);
    if !target_kind.supports_members() {
        return Ok(RemoteAccessSnapshot {
            summary,
            members: Vec::new(),
            invites: Vec::new(),
            default_read_only: false,
            can_toggle_default_upload: false,
        });
    }

    let channel = input_channel(peer)?;
    let req = tl::functions::channels::GetParticipants {
        channel: channel.clone(),
        filter: tl::enums::ChannelParticipantsFilter::ChannelParticipantsRecent,
        offset: 0,
        limit: MAX_MEMBERS_FETCH,
        hash: 0,
    };
    let mut members = Vec::new();
    match with_flood_wait(|| client.invoke(&req)).await {
        Ok(tl::enums::channels::ChannelParticipants::Participants(res)) => {
            let users: HashMap<i64, (String, Option<String>, Option<i64>)> = res
                .users
                .into_iter()
                .filter_map(|u| match u {
                    tl::enums::User::User(user) => Some((user.id, user_display(&user))),
                    tl::enums::User::Empty(_) => None,
                })
                .collect();
            for p in res.participants {
                let (uid, mrole) = participant_role(&p, target_kind);
                if uid == 0 {
                    continue;
                }
                let (display_name, username, access_hash) = users
                    .get(&uid)
                    .cloned()
                    .unwrap_or_else(|| (format!("User {uid}"), None, None));
                members.push(RemoteMember {
                    user_id: uid,
                    access_hash,
                    display_name,
                    username,
                    role: mrole,
                    is_self: self_user_id == Some(uid),
                });
            }
        }
        Ok(_) => {}
        Err(err) if summary.can_manage_members => return Err(err),
        Err(_) => {}
    }

    let mut invites = Vec::new();
    if summary.can_manage_members {
        let req_inv = tl::functions::messages::GetExportedChatInvites {
            revoked: false,
            peer: peer.into(),
            admin_id: tl::enums::InputUser::UserSelf,
            offset_date: None,
            offset_link: None,
            limit: MAX_INVITES_FETCH,
        };
        if let Ok(tl::enums::messages::ExportedChatInvites::Invites(res)) =
            with_flood_wait(|| client.invoke(&req_inv)).await
        {
            invites = res.invites.into_iter().filter_map(map_invite).collect();
        }
    }

    let mut default_read_only = false;
    let can_toggle_default_upload =
        summary.can_manage_members && target_kind == TargetKind::Megagroup;
    if can_toggle_default_upload {
        let ch_req = tl::functions::channels::GetChannels {
            id: vec![channel],
        };
        if let Ok(tl::enums::messages::Chats::Chats(chats)) =
            with_flood_wait(|| client.invoke(&ch_req)).await
        {
            if let Some(tl::enums::Chat::Channel(ch)) = chats.chats.first() {
                if let Some(tl::enums::ChatBannedRights::Rights(r)) = &ch.default_banned_rights {
                    default_read_only = r.send_messages || r.send_media;
                }
            }
        }
    }

    Ok(RemoteAccessSnapshot {
        summary,
        members,
        invites,
        default_read_only,
        can_toggle_default_upload,
    })
}

/// Export a new private invite link for the Telegram storage target.
pub(super) async fn create_invite_link(
    client: &Client,
    peer: PeerRef,
    title: Option<String>,
) -> CoreResult<RemoteInviteLink> {
    let req = tl::functions::messages::ExportChatInvite {
        legacy_revoke_permanent: false,
        request_needed: false,
        peer: peer.into(),
        expire_date: None,
        usage_limit: None,
        title: title.filter(|t| !t.trim().is_empty()),
        subscription_pricing: None,
    };
    let res = client
        .invoke(&req)
        .await
        .map_err(|e| map_member_err("create invite link", e))?;
    map_invite(res).ok_or_else(|| CoreError::Connection {
        message: "Telegram returned an unsupported invite link type.".to_string(),
    })
}

/// Revoke an active exported invite link.
pub(super) async fn revoke_invite_link(client: &Client, peer: PeerRef, link: &str) -> CoreResult<()> {
    let req = tl::functions::messages::DeleteExportedChatInvite {
        peer: peer.into(),
        link: link.to_string(),
    };
    client
        .invoke(&req)
        .await
        .map_err(|e| map_member_err("revoke invite link", e))?;
    Ok(())
}

/// Resolve `@username` and invite that user into the channel/supergroup.
pub(super) async fn invite_member_by_username(
    client: &Client,
    peer: PeerRef,
    username: &str,
) -> CoreResult<()> {
    let clean = normalize_username(username)?;
    let resolve = tl::functions::contacts::ResolveUsername {
        username: clean,
        referer: None,
    };
    let resolved = client
        .invoke(&resolve)
        .await
        .map_err(|e| map_member_err("resolve username", e))?;
    let tl::enums::contacts::ResolvedPeer::Peer(rp) = resolved;
    let user = rp
        .users
        .into_iter()
        .find_map(|u| match u {
            tl::enums::User::User(user) => Some(user),
            tl::enums::User::Empty(_) => None,
        })
        .ok_or_else(|| CoreError::NotFound {
            path: format!("@{username}"),
        })?;
    let target_user = input_user(user.id, user.access_hash)?;
    let invite = tl::functions::channels::InviteToChannel {
        channel: input_channel(peer)?,
        users: vec![target_user],
    };
    client
        .invoke(&invite)
        .await
        .map_err(|e| map_member_err("invite member", e))?;
    Ok(())
}

/// Promote or restrict a member between `Contributor` and `ReadOnly`.
pub(super) async fn set_member_role(
    client: &Client,
    peer: PeerRef,
    target_kind: TargetKind,
    user_id: i64,
    access_hash: Option<i64>,
    role: MemberRole,
) -> CoreResult<()> {
    let allow_upload = matches!(role, MemberRole::Contributor);
    let channel = input_channel(peer)?;
    if target_kind == TargetKind::BroadcastChannel {
        let req = tl::functions::channels::EditAdmin {
            channel,
            user_id: input_user(user_id, access_hash)?,
            admin_rights: admin_rights(allow_upload),
            rank: allow_upload.then(|| "Contributor".to_string()),
        };
        client
            .invoke(&req)
            .await
            .map_err(|e| map_member_err("edit member role", e))?;
    } else {
        let hash = access_hash.ok_or_else(|| CoreError::Connection {
            message: "Missing Telegram user access hash; refresh the member list first."
                .to_string(),
        })?;
        let req = tl::functions::channels::EditBanned {
            channel,
            participant: tl::types::InputPeerUser {
                user_id,
                access_hash: hash,
            }
            .into(),
            banned_rights: banned_rights(!allow_upload),
        };
        client
            .invoke(&req)
            .await
            .map_err(|e| map_member_err("edit member permissions", e))?;
    }
    Ok(())
}

/// Toggle default send/upload rights for all regular members in a megagroup.
pub(super) async fn set_default_upload(
    client: &Client,
    peer: PeerRef,
    allow_upload: bool,
) -> CoreResult<()> {
    let req = tl::functions::messages::EditChatDefaultBannedRights {
        peer: peer.into(),
        banned_rights: banned_rights(!allow_upload),
    };
    client
        .invoke(&req)
        .await
        .map_err(|e| map_member_err("default upload policy", e))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_username_and_rejects_empty() {
        assert_eq!(normalize_username(" @alice_dev ").ok().as_deref(), Some("alice_dev"));
        assert!(normalize_username("  @ ").is_err());
        assert!(normalize_username("ab").is_err());
    }

    #[test]
    fn maps_participant_roles_for_broadcast_and_group() {
        let regular = tl::enums::ChannelParticipant::Participant(tl::types::ChannelParticipant {
            user_id: 7,
            date: 0,
            subscription_until_date: None,
            rank: None,
        });
        assert_eq!(participant_role(&regular, TargetKind::BroadcastChannel), (7, MemberRole::ReadOnly));
        assert_eq!(participant_role(&regular, TargetKind::Megagroup), (7, MemberRole::Contributor));
    }
}
