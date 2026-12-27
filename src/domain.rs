use std::collections::BTreeSet;
use std::fmt;
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};

/// The agent implementation that owns a conversation.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Claude,
    Codex,
    Pi,
    #[serde(rename = "opencode")]
    OpenCode,
    Cursor,
    #[serde(rename = "github_copilot")]
    GitHubCopilot,
    Antigravity,
    #[serde(rename = "mistral_vibe")]
    MistralVibe,
    #[serde(rename = "muse_code")]
    MuseCode,
    #[serde(rename = "qwen_code")]
    QwenCode,
    #[serde(rename = "kimi_code")]
    KimiCode,
    #[serde(rename = "oh_my_pi")]
    OhMyPi,
    Grok,
    #[serde(rename = "kilo_code")]
    KiloCode,
    OpenHands,
    Hermes,
    MastraCode,
    Devin,
    Terminal,
    Other(String),
}

impl Provider {
    /// Every coding harness supported by the product, in dashboard-picker order.
    pub const CODING_HARNESSES: [Self; 18] = [
        Self::Claude,
        Self::Codex,
        Self::Pi,
        Self::OpenCode,
        Self::Cursor,
        Self::GitHubCopilot,
        Self::Antigravity,
        Self::MistralVibe,
        Self::MuseCode,
        Self::QwenCode,
        Self::KimiCode,
        Self::OhMyPi,
        Self::Grok,
        Self::KiloCode,
        Self::OpenHands,
        Self::Hermes,
        Self::MastraCode,
        Self::Devin,
    ];

    pub const CODING_HARNESS_COUNT: usize = Self::CODING_HARNESSES.len();

    /// The unabbreviated product name used by public documentation.
    pub fn public_name(&self) -> &str {
        match self {
            Self::Claude => "Claude Code",
            Self::Codex => "OpenAI Codex",
            _ => self.label(),
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
            Self::Pi => "Pi",
            Self::OpenCode => "OpenCode",
            Self::Cursor => "Cursor",
            Self::GitHubCopilot => "GitHub Copilot",
            Self::Antigravity => "Antigravity",
            Self::MistralVibe => "Mistral Vibe",
            Self::MuseCode => "Muse Code",
            Self::QwenCode => "Qwen Code",
            Self::KimiCode => "Kimi Code",
            Self::OhMyPi => "Oh My Pi",
            Self::Grok => "Grok",
            Self::KiloCode => "Kilo Code",
            Self::OpenHands => "OpenHands",
            Self::Hermes => "Hermes Agent",
            Self::MastraCode => "MastraCode",
            Self::Devin => "Devin",
            Self::Terminal => "Terminal",
            Self::Other(name) => name,
        }
    }
}

impl fmt::Display for Provider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.label())
    }
}

/// A provider exposed by the new-task composer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LaunchTarget {
    pub provider: Provider,
    pub supports_model: bool,
}

/// Where the provider process is running.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Runtime {
    Host,
    Docker {
        container_id: String,
        container_name: String,
        image: String,
    },
    /// A passwordless SSH host that runs its own agentview, whose snapshot
    /// this dashboard merges. `Enter` hands the terminal to the provider's
    /// own attach or resume on that host; other control stays local.
    Ssh {
        host: String,
    },
}

/// How the provider reports the session's execution style.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    Interactive,
    Background,
    Managed,
    Unknown,
}

impl Runtime {
    pub fn label(&self) -> &str {
        match self {
            Self::Host => "host",
            Self::Docker { container_name, .. } => container_name,
            Self::Ssh { host } => host,
        }
    }
}

/// Lifecycle grouping used by the dashboard.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionState {
    ReadyForReview,
    NeedsInput,
    Working,
    Scheduled,
    Completed,
    TaskDone,
    ProjectDone,
    Unknown,
}

impl SessionState {
    pub const DISPLAY_ORDER: [Self; 8] = [
        Self::ReadyForReview,
        Self::NeedsInput,
        Self::Working,
        Self::TaskDone,
        Self::Unknown,
        Self::Completed,
        Self::Scheduled,
        Self::ProjectDone,
    ];

    pub fn heading(self) -> &'static str {
        match self {
            Self::ReadyForReview => "Ready for review",
            Self::NeedsInput => "Needs input",
            Self::Working => "Working",
            Self::Scheduled => "Scheduled",
            Self::Completed => "Idle",
            Self::TaskDone => "Task done",
            Self::ProjectDone => "Project done",
            Self::Unknown => "Unknown",
        }
    }

    /// No running turn. Completion still needs a separate message judgment.
    pub fn is_idle(self) -> bool {
        matches!(self, Self::Completed | Self::TaskDone | Self::ProjectDone)
    }

    pub fn task_finished(self) -> bool {
        matches!(self, Self::TaskDone | Self::ProjectDone)
    }
}

/// An operation the selected adapter can safely perform for a session.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    Inspect,
    Reply,
    Approve,
    Decline,
    Respond,
    Interrupt,
    Archive,
    Delete,
}

/// A provider record normalized for display and control.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct AgentSession {
    pub id: String,
    pub provider_session_id: String,
    pub provider: Provider,
    pub runtime: Runtime,
    pub kind: SessionKind,
    pub name: String,
    pub cwd: PathBuf,
    pub state: SessionState,
    pub summary: String,
    pub raw_state: Option<String>,
    /// A future follow-up is independent of the turn's current status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake: Option<crate::holds::Wake>,
    pub pid: Option<u32>,
    #[serde(default, with = "optional_system_time_millis")]
    pub started_at: Option<SystemTime>,
    #[serde(default, with = "optional_system_time_millis")]
    pub updated_at: Option<SystemTime>,
    pub pull_requests: Option<u32>,
    #[serde(default)]
    pub capabilities: BTreeSet<Capability>,
}

mod optional_system_time_millis {
    use std::time::{Duration, SystemTime};

    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S>(value: &Option<SystemTime>, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let milliseconds = value
            .and_then(|time| time.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|duration| duration.as_millis() as u64);
        serializer.serialize_some(&milliseconds)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Option<SystemTime>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let milliseconds = Option::<u64>::deserialize(deserializer)?;
        Ok(milliseconds.map(|value| SystemTime::UNIX_EPOCH + Duration::from_millis(value)))
    }
}

/// The raw state of a session whose turn started and was never ended: the
/// server lost it (a full disk, a crash) and nothing is working on it.
pub const TURN_DIED_RAW_STATE: &str = "turn interrupted";

impl AgentSession {
    /// Execution failures are not questions for the user. Keep their provider
    /// state for compatibility, but distinguish them wherever attention is shown.
    pub fn turn_failed(&self) -> bool {
        self.state == SessionState::NeedsInput
            && matches!(
                self.raw_state.as_deref(),
                Some("turn failed" | "child turn failed" | TURN_DIED_RAW_STATE)
            )
    }

    pub fn soft_attention(&self) -> bool {
        self.state == SessionState::NeedsInput
            && matches!(
                self.raw_state.as_deref(),
                Some(
                    "waiting at prompt"
                        | "turn failed"
                        | "child turn failed"
                        | TURN_DIED_RAW_STATE
                        | crate::turn_classifier::UNFINISHED_TURN
                )
            )
    }

    /// The server lost the turn: the row looks busy in a client that never saw
    /// it end, but no work is happening and it waits for a new message.
    pub fn turn_died(&self) -> bool {
        self.state == SessionState::NeedsInput
            && self.raw_state.as_deref() == Some(TURN_DIED_RAW_STATE)
    }

    /// Idle with only a future wake-up attached, rather than a live job.
    pub fn is_scheduled(&self) -> bool {
        self.state == SessionState::Scheduled
    }

    /// OpenCode stops a running turn, not its shared client. Other providers
    /// may still need to stop an idle managed transport before removing it.
    pub fn can_interrupt(&self) -> bool {
        self.capabilities.contains(&Capability::Interrupt)
            && (self.provider != Provider::OpenCode || self.state == SessionState::Working)
    }

    pub fn age(&self, now: SystemTime) -> Option<Duration> {
        now.duration_since(self.updated_at.or(self.started_at)?)
            .ok()
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
pub struct SessionSnapshot {
    pub sessions: Vec<AgentSession>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

impl SessionSnapshot {
    pub fn count(&self, state: SessionState) -> usize {
        self.sessions
            .iter()
            .filter(|session| session.state == state)
            .count()
    }

    pub fn sort_for_display(&mut self) {
        self.sessions.sort_by(|left, right| {
            left.state
                .cmp(&right.state)
                .then_with(|| right.updated_at.cmp(&left.updated_at))
                .then_with(|| left.name.cmp(&right.name))
        });
    }
}

impl AgentSession {
    /// Working only because of background work (a shell, a script, a subagent,
    /// a monitor) with no live turn of its own.
    pub fn in_background(&self) -> bool {
        self.state == SessionState::Working
            && self
                .raw_state
                .as_deref()
                .is_some_and(|raw| raw.starts_with("background: ") || raw == "background work")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_display_order_matches_dashboard_priority() {
        assert_eq!(SessionState::DISPLAY_ORDER[0], SessionState::ReadyForReview);
        assert_eq!(SessionState::DISPLAY_ORDER[4], SessionState::Unknown);
    }

    #[test]
    fn snapshot_counts_states() {
        let session = AgentSession {
            id: "claude:host:abc".into(),
            provider_session_id: "abc".into(),
            provider: Provider::Claude,
            runtime: Runtime::Host,
            kind: SessionKind::Background,
            name: "example".into(),
            cwd: PathBuf::from("/work"),
            state: SessionState::Working,
            summary: String::new(),
            wake: None,
            raw_state: Some("working".into()),
            pid: None,
            started_at: None,
            updated_at: None,
            pull_requests: None,
            capabilities: BTreeSet::new(),
        };
        let snapshot = SessionSnapshot {
            sessions: vec![session],
            warnings: vec![],
        };

        assert_eq!(snapshot.count(SessionState::Working), 1);
        assert_eq!(snapshot.count(SessionState::Completed), 0);
    }

    #[test]
    fn timestamps_serialize_as_unix_milliseconds() {
        let time = SystemTime::UNIX_EPOCH + Duration::from_millis(1_234);

        let json = serde_json::to_string(&AgentSession {
            id: "id".into(),
            provider_session_id: "id".into(),
            provider: Provider::Claude,
            runtime: Runtime::Host,
            kind: SessionKind::Background,
            name: "name".into(),
            cwd: PathBuf::from("/work"),
            state: SessionState::Working,
            summary: String::new(),
            wake: None,
            raw_state: None,
            pid: None,
            started_at: Some(time),
            updated_at: None,
            pull_requests: None,
            capabilities: BTreeSet::new(),
        })
        .unwrap();

        assert!(json.contains("\"started_at\":1234"));
        assert!(json.contains("\"updated_at\":null"));
    }

    #[test]
    fn supported_provider_names_are_stable_on_the_wire() {
        let cases = [
            (Provider::Claude, "\"claude\"", "Claude"),
            (Provider::Codex, "\"codex\"", "Codex"),
            (Provider::Pi, "\"pi\"", "Pi"),
            (Provider::OpenCode, "\"opencode\"", "OpenCode"),
            (Provider::Cursor, "\"cursor\"", "Cursor"),
            (
                Provider::GitHubCopilot,
                "\"github_copilot\"",
                "GitHub Copilot",
            ),
            (Provider::Antigravity, "\"antigravity\"", "Antigravity"),
            (Provider::MistralVibe, "\"mistral_vibe\"", "Mistral Vibe"),
            (Provider::MuseCode, "\"muse_code\"", "Muse Code"),
            (Provider::QwenCode, "\"qwen_code\"", "Qwen Code"),
            (Provider::KimiCode, "\"kimi_code\"", "Kimi Code"),
            (Provider::OhMyPi, "\"oh_my_pi\"", "Oh My Pi"),
            (Provider::Grok, "\"grok\"", "Grok"),
            (Provider::KiloCode, "\"kilo_code\"", "Kilo Code"),
            (Provider::OpenHands, "\"open_hands\"", "OpenHands"),
            (Provider::Hermes, "\"hermes\"", "Hermes Agent"),
            (Provider::MastraCode, "\"mastra_code\"", "MastraCode"),
            (Provider::Devin, "\"devin\"", "Devin"),
            (Provider::Terminal, "\"terminal\"", "Terminal"),
        ];

        for (provider, wire, label) in cases {
            assert_eq!(serde_json::to_string(&provider).unwrap(), wire);
            assert_eq!(provider.label(), label);
        }
    }
}
