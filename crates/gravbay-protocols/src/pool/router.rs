//! Pure upload placement router implementing 9Drive's three routing policies.

use std::collections::HashMap;

use gravbay_core::RoutingPolicy;

use super::ConnectedPoolMember;

/// Choose the target member index for an upload of `expected_size` bytes.
///
/// Returns `(member_index, next_rr_cursor)`. Members without a configured `quota_limit_bytes`
/// are treated as unlimited/unknown and remain eligible unless disabled or read-only.
pub fn select_member(
    policy: RoutingPolicy,
    members: &[ConnectedPoolMember],
    usage_by_id: &HashMap<String, (u64, u64)>,
    expected_size: u64,
    rr_cursor: usize,
) -> Option<(usize, usize)> {
    let mut eligible: Vec<usize> = members
        .iter()
        .enumerate()
        .filter(|(_, m)| {
            if !m.config.enabled || !m.fs.capabilities().supports_write {
                return false;
            }
            if let Some(limit) = m.config.quota_limit_bytes {
                let used = usage_by_id
                    .get(&m.config.bookmark_id)
                    .map(|(b, _)| *b)
                    .unwrap_or(0);
                return limit.saturating_sub(used) >= expected_size;
            }
            true
        })
        .map(|(idx, _)| idx)
        .collect();

    if eligible.is_empty() {
        return None;
    }

    eligible.sort_by_key(|&idx| (members[idx].config.priority, idx));

    match policy {
        RoutingPolicy::PriorityOrder => Some((eligible[0], rr_cursor)),
        RoutingPolicy::RoundRobin => {
            let pick = eligible[rr_cursor % eligible.len()];
            let next = rr_cursor.wrapping_add(1) % eligible.len();
            Some((pick, next))
        }
        RoutingPolicy::MostAvailable => {
            // Prefer members with an explicit/known free space; break ties (or unlimited) by priority.
            let mut best = eligible[0];
            let mut best_key = availability_rank(&members[best], usage_by_id);
            for &idx in &eligible[1..] {
                let rank = availability_rank(&members[idx], usage_by_id);
                if rank > best_key {
                    best = idx;
                    best_key = rank;
                }
            }
            Some((best, rr_cursor))
        }
    }
}

fn availability_rank(
    member: &ConnectedPoolMember,
    usage_by_id: &HashMap<String, (u64, u64)>,
) -> (u8, u64, std::cmp::Reverse<u32>) {
    let used = usage_by_id
        .get(&member.config.bookmark_id)
        .map(|(b, _)| *b)
        .unwrap_or(0);
    match member.config.quota_limit_bytes {
        Some(limit) => (1, limit.saturating_sub(used), std::cmp::Reverse(member.config.priority)),
        None => (0, 0, std::cmp::Reverse(member.config.priority)),
    }
}
