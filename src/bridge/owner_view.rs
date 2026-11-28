//! Paired OpenCode review rows. No desktop snapshots, filters, or presentation state.
use super::contract::{DashboardCategory as Category, OwnerScope, OwnerSession, OwnerView};
use crate::directory_groups::DirectoryGroups;
use crate::domain::{AgentSession, SessionKind, SessionSnapshot, SessionState};
use crate::session_tree::raw_opencode_id;
use anyhow::Result;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::time::{SystemTime, UNIX_EPOCH};

const RECENT_IDLE_LIMIT: usize = 100;
const MAX_BYTES: usize = 100_000;

pub(super) fn capture(
    discovery: &SessionSnapshot,
    groups: &DirectoryGroups,
    paused: Option<&BTreeMap<String, u64>>,
    parents: Option<&HashMap<String, String>>,
) -> Result<OwnerView> {
    let captured_at = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
    let mut result = OwnerView {
        scope: OwnerScope::PairedOwner,
        version: 1,
        capture_id: format!("owner:{}:{captured_at}", std::process::id()),
        captured_at,
        partial: !discovery.warnings.is_empty(),
        sessions: Vec::new(),
    };
    // A wake on a parent must not shelve a live child that needs attention.
    let mut active_ancestors = BTreeSet::new();
    if let Some(parents) = parents {
        for row in &discovery.sessions {
            if !matches!(row.state, SessionState::Working | SessionState::NeedsInput) {
                continue;
            }
            let mut next = raw_opencode_id(&row.id);
            for _ in 0..64 {
                let Some(parent) = next.and_then(|id| parents.get(id)) else {
                    break;
                };
                if !active_ancestors.insert(parent.as_str()) {
                    break;
                }
                next = Some(parent.as_str());
            }
        }
    }
    let mut rows: Vec<_> = discovery.sessions.iter().collect();
    rows.sort_by_key(|row| {
        (
            row.state.is_idle(),
            Reverse(row.updated_at),
            row.id.as_str(),
        )
    });
    let mut recent_idle = 0;
    let mut bytes = serde_json::to_vec(&result)?.len();
    for session in rows {
        let is_paused = paused.is_some_and(|ids| ids.contains_key(&session.id));
        if !is_paused && session.state.is_idle() && session.kind != SessionKind::Managed {
            if recent_idle == RECENT_IDLE_LIMIT {
                continue;
            }
            recent_idle += 1;
        }
        if !session.cwd.is_absolute() {
            continue;
        }
        let category = if is_paused {
            Category::Paused
        } else {
            category(session, &active_ancestors)
        };
        let path = groups.path(&session.cwd).map_or_else(
            || crate::app::project_group_path(&session.cwd),
            std::path::Path::to_path_buf,
        );
        let row = OwnerSession {
            id: session.id.clone(),
            session_id: session.provider_session_id.clone(),
            title: session.name.chars().take(1000).collect(),
            provider: session.provider.label().into(),
            directory: session.cwd.to_string_lossy().into_owned(),
            directory_id: format!("cwd:{}", path.display()),
            directory_path: path.to_string_lossy().into_owned(),
            directory_label: groups
                .label(&path)
                .map_or_else(|| crate::app::abbreviate_home(&path), str::to_owned),
            category,
        };
        let row_bytes = serde_json::to_vec(&row)?.len() + 1;
        if result.sessions.len() == 1000 || bytes + row_bytes > MAX_BYTES {
            result.partial = true;
            break;
        }
        bytes += row_bytes;
        result.sessions.push(row);
    }
    Ok(result)
}

fn category(session: &AgentSession, active_ancestors: &BTreeSet<&str>) -> Category {
    match session.state {
        SessionState::NeedsInput => Category::NeedsInput,
        SessionState::Working => Category::Working,
        SessionState::TaskDone => Category::TaskDone,
        SessionState::ProjectDone => Category::ProjectDone,
        SessionState::Completed => Category::Idle,
        SessionState::ReadyForReview => Category::ReadyForReview,
        SessionState::Scheduled
            if raw_opencode_id(&session.id).is_some_and(|id| active_ancestors.contains(id)) =>
        {
            Category::Idle
        }
        SessionState::Scheduled => Category::Scheduled,
        SessionState::Unknown => Category::Unknown,
    }
}
