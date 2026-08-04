use crate::{EventId, PaneId, SessionId, WorkUnitId};
use bitflags::bitflags;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::{cmp::Ordering, collections::BTreeMap, path::PathBuf};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct WorkUnit {
    pub id: WorkUnitId,
    pub title: String,
    pub repository_root: Option<PathBuf>,
    pub worktree_root: PathBuf,
    pub branch: Option<String>,
    #[serde(default)]
    pub dirty_files: usize,
    pub pull_request: Option<PullRequestContext>,
    pub session_ids: Vec<SessionId>,
    pub layout: LayoutNode,
    pub memory_refs: Vec<MemoryReference>,
    pub last_focused_at: DateTime<Utc>,
    pub pinned: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct PullRequestContext {
    pub number: u64,
    pub url: String,
    pub title: String,
    pub checks: CheckState,
    pub review: ReviewState,
    pub mergeable: Option<bool>,
    pub refreshed_at: DateTime<Utc>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
    Unknown,
    Pending,
    Passing,
    Failing,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewState {
    Unknown,
    Draft,
    ReviewRequired,
    ChangesRequested,
    Approved,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct MemoryReference {
    pub path: PathBuf,
    pub heading: String,
    pub excerpt: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub id: SessionId,
    pub work_unit_id: WorkUnitId,
    pub parent_session_id: Option<SessionId>,
    pub provider: Provider,
    pub label: String,
    pub command: Vec<String>,
    pub profile: Option<String>,
    pub cwd: PathBuf,
    pub process: Option<ProcessIdentity>,
    pub conversation_id: Option<String>,
    pub terminal_id: PaneId,
    pub restart_policy: RestartPolicy,
    pub state: SessionState,
    pub visibility: Visibility,
    pub last_summary: Option<String>,
    pub last_state_change: DateTime<Utc>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Codex,
    Claude,
    Generic,
    Ssh,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub started_at: DateTime<Utc>,
    pub executable: PathBuf,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Focus,
    Utility,
    Detached,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    Starting,
    Running,
    WaitingInput,
    WaitingApproval,
    Blocked,
    Idle,
    CompletedUnseen,
    Failed,
    Disconnected,
    Restarting,
    Stopped,
}

impl SessionState {
    pub fn requires_human(self) -> bool {
        matches!(self, Self::WaitingInput | Self::WaitingApproval)
    }

    pub fn attention_priority(self) -> Option<u8> {
        match self {
            Self::WaitingApproval | Self::WaitingInput => Some(0),
            Self::Failed | Self::Restarting => Some(1),
            Self::Blocked | Self::Disconnected => Some(2),
            Self::CompletedUnseen => Some(3),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RestartPolicy {
    Never,
    ResumeOnLogin,
    RestartOnFailure { max_attempts: u16, backoff_ms: u64 },
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum LayoutNode {
    Terminal {
        pane_id: PaneId,
        session_id: SessionId,
    },
    Split {
        axis: SplitAxis,
        ratio_per_mille: u16,
        first: Box<LayoutNode>,
        second: Box<LayoutNode>,
    },
    Tabs {
        active: usize,
        children: Vec<LayoutNode>,
    },
    UtilityDock {
        width_px: u16,
        children: Vec<LayoutNode>,
    },
    CollapsedStrip {
        pane_id: PaneId,
        session_id: SessionId,
        edge: DockEdge,
    },
    Empty,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitAxis {
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DockEdge {
    Top,
    Right,
    Bottom,
    Left,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AgentEvent {
    pub id: EventId,
    pub provider_event_id: Option<String>,
    pub session_id: SessionId,
    pub state: SessionState,
    pub summary: String,
    pub urgency: Urgency,
    pub occurred_at: DateTime<Utc>,
    pub interaction: Option<InteractionRequest>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Urgency {
    Normal,
    Important,
    Critical,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum InteractionRequest {
    Approval {
        command: Option<String>,
        reason: String,
    },
    Question {
        prompt: String,
        choices: Vec<String>,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AttentionItem {
    pub session_id: SessionId,
    pub work_unit_id: WorkUnitId,
    pub state: SessionState,
    pub waiting_since: DateTime<Utc>,
    pub last_focused_at: DateTime<Utc>,
}

impl Ord for AttentionItem {
    fn cmp(&self, other: &Self) -> Ordering {
        self.state
            .attention_priority()
            .cmp(&other.state.attention_priority())
            .then_with(|| self.waiting_since.cmp(&other.waiting_since))
            .then_with(|| other.last_focused_at.cmp(&self.last_focused_at))
            .then_with(|| self.session_id.cmp(&other.session_id))
    }
}

impl PartialOrd for AttentionItem {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

bitflags! {
    #[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
    pub struct AdapterCapabilities: u16 {
        const DISCOVER = 1 << 0;
        const LAUNCH = 1 << 1;
        const RESUME = 1 << 2;
        const STRUCTURED_EVENTS = 1 << 3;
        const APPROVALS = 1 << 4;
        const INTERRUPT = 1 << 5;
        const SAFE_LIVE_ATTACH = 1 << 6;
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ChildSessionAggregate {
    pub parent_id: SessionId,
    pub total: usize,
    pub by_state: BTreeMap<String, usize>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct DiscoveredConversation {
    pub provider: Provider,
    pub conversation_id: String,
    pub title: String,
    pub cwd: PathBuf,
    pub updated_at: DateTime<Utc>,
    pub live_state: Option<SessionState>,
    pub safe_live_attach: bool,
    pub resume_command: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attention_is_ordered_by_priority_then_age() {
        let now = Utc::now();
        let base = AttentionItem {
            session_id: SessionId::new(),
            work_unit_id: WorkUnitId::new(),
            state: SessionState::WaitingInput,
            waiting_since: now,
            last_focused_at: now,
        };
        let mut old = base.clone();
        old.session_id = SessionId::new();
        old.waiting_since = now - chrono::Duration::minutes(5);
        let mut failed = base.clone();
        failed.session_id = SessionId::new();
        failed.state = SessionState::Failed;

        let mut items = [failed, base, old];
        items.sort();
        assert_eq!(items[0].waiting_since, now - chrono::Duration::minutes(5));
        assert_eq!(items[2].state, SessionState::Failed);
    }
}
