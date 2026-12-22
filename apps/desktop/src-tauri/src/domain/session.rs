//! Agent session lifecycle (TDS §5.5, §6.2).

use serde::{Deserialize, Serialize};

use super::str_enum;
use super::task::PermissionBridge;

str_enum! {
    pub enum Provider {
        ClaudeCode => "claude_code",
        Codex => "codex",
        GeminiCli => "gemini_cli",
        System => "system",
    }
}
/// Tasks created before Milestone 8, and tasks that do not choose, run on Claude Code.
impl Default for Provider {
    fn default() -> Self {
        Self::ClaudeCode
    }
}

str_enum! {
    pub enum SessionOrigin {
        Managed => "managed",
        Observed => "observed",
        Imported => "imported",
    }
}

str_enum! {
    pub enum ControlMode {
        OwnedProcess => "owned_process",
        ProviderApi => "provider_api",
        ObserveOnly => "observe_only",
    }
}

str_enum! {
    /// Session state (TDS §6.2).
    pub enum SessionStatus {
        Discovering => "discovering",
        Starting => "starting",
        Running => "running",
        WaitingForInput => "waiting_for_input",
        WaitingForApproval => "waiting_for_approval",
        Idle => "idle",
        Interrupting => "interrupting",
        Interrupted => "interrupted",
        Completed => "completed",
        Failed => "failed",
        Unknown => "unknown",
    }
}

str_enum! {
    pub enum SessionRole {
        Primary => "primary",
        Investigation => "investigation",
        Implementation => "implementation",
        Review => "review",
        Verification => "verification",
        Other => "other",
    }
}

impl SessionOrigin {
    /// The state a new session row starts in.
    pub fn initial_status(self) -> SessionStatus {
        match self {
            Self::Managed => SessionStatus::Starting,
            Self::Observed | Self::Imported => SessionStatus::Discovering,
        }
    }
}

impl SessionStatus {
    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Failed | Self::Interrupted)
    }

    /// Edges of the two diagrams in TDS §6.2. Imported sessions follow the observed rules:
    /// AAOP does not control them either.
    pub fn can_transition_to(self, to: SessionStatus, origin: SessionOrigin) -> bool {
        use SessionStatus as S;
        match origin {
            SessionOrigin::Managed => matches!(
                (self, to),
                (S::Starting, S::Running | S::Failed | S::Unknown)
                    | (
                        S::Running,
                        S::WaitingForApproval
                            | S::Interrupting
                            | S::Completed
                            | S::Failed
                            | S::Unknown
                    )
                    | (
                        S::WaitingForApproval,
                        S::Running | S::Interrupting | S::Unknown
                    )
                    | (S::Interrupting, S::Interrupted | S::Completed)
                    | (S::Unknown, S::Running | S::Completed | S::Failed)
            ),
            SessionOrigin::Observed | SessionOrigin::Imported => matches!(
                (self, to),
                (S::Discovering, S::Running | S::Idle | S::Completed)
                    | (S::Running, S::Idle | S::Unknown | S::Completed)
                    | (S::Idle, S::Running | S::Completed)
                    | (S::Unknown, S::Running | S::Idle | S::Completed)
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{origin} session cannot move from {from} to {to}")]
pub struct SessionTransitionError {
    pub origin: SessionOrigin,
    pub from: SessionStatus,
    pub to: SessionStatus,
}

pub fn check_transition(
    origin: SessionOrigin,
    from: SessionStatus,
    to: SessionStatus,
) -> Result<(), SessionTransitionError> {
    if from.can_transition_to(to, origin) {
        Ok(())
    } else {
        Err(SessionTransitionError { origin, from, to })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSession {
    pub id: String,
    pub provider_installation_id: Option<String>,
    pub provider: Provider,
    pub provider_session_id: Option<String>,
    pub project_id: Option<String>,
    pub origin: SessionOrigin,
    pub control_mode: ControlMode,
    /// First line of the prompt or the task title, for lists.
    pub title: Option<String>,
    pub status: SessionStatus,
    pub status_reason: Option<String>,
    pub executable_path_snapshot: Option<String>,
    pub working_directory: Option<String>,
    pub process_id: Option<i64>,
    pub process_group_id: Option<i64>,
    pub process_started_at: Option<String>,
    pub stdout_offset: i64,
    pub stderr_offset: i64,
    pub permission_bridge: PermissionBridge,
    pub started_at: Option<String>,
    pub last_activity_at: Option<String>,
    pub ended_at: Option<String>,
    pub exit_code: Option<i64>,
    pub model_name: Option<String>,
    pub usage: Option<serde_json::Value>,
    pub capabilities_snapshot: serde_json::Value,
    pub stdout_log_path: Option<String>,
    pub stderr_log_path: Option<String>,
    pub transcript_path: Option<String>,
    /// Set when this session continues another one's conversation (`--resume`, TDS §12.3).
    pub resumed_from_session_id: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// What a caller knows when it creates a session row (before any process is spawned).
#[derive(Debug, Clone, PartialEq)]
pub struct NewSession {
    /// Pre-assigned so it can be passed to the provider (`--session-id`).
    pub id: String,
    pub provider_installation_id: Option<String>,
    pub provider: Provider,
    pub provider_session_id: Option<String>,
    pub project_id: Option<String>,
    pub origin: SessionOrigin,
    pub control_mode: ControlMode,
    pub title: Option<String>,
    pub executable_path_snapshot: Option<String>,
    pub working_directory: Option<String>,
    pub permission_bridge: PermissionBridge,
    pub capabilities_snapshot: serde_json::Value,
    pub stdout_log_path: Option<String>,
    pub stderr_log_path: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use SessionStatus as S;

    fn managed_edges() -> Vec<(SessionStatus, SessionStatus)> {
        vec![
            (S::Starting, S::Running),
            (S::Starting, S::Failed),
            (S::Running, S::WaitingForApproval),
            (S::WaitingForApproval, S::Running),
            (S::Running, S::Interrupting),
            (S::WaitingForApproval, S::Interrupting),
            (S::Interrupting, S::Interrupted),
            (S::Interrupting, S::Completed),
            (S::Running, S::Completed),
            (S::Running, S::Failed),
            (S::Running, S::Unknown),
            (S::Starting, S::Unknown),
            (S::WaitingForApproval, S::Unknown),
            (S::Unknown, S::Running),
            (S::Unknown, S::Completed),
            (S::Unknown, S::Failed),
        ]
    }

    fn observed_edges() -> Vec<(SessionStatus, SessionStatus)> {
        vec![
            (S::Discovering, S::Running),
            // Hooks installed mid-session: the first event seen can end a turn or the session.
            (S::Discovering, S::Idle),
            (S::Discovering, S::Completed),
            (S::Unknown, S::Idle),
            (S::Running, S::Idle),
            (S::Idle, S::Running),
            (S::Running, S::Unknown),
            (S::Unknown, S::Running),
            (S::Unknown, S::Completed),
            (S::Idle, S::Completed),
            (S::Running, S::Completed),
        ]
    }

    #[test]
    fn every_pair_matches_the_spec() {
        for (origin, expected) in [
            (SessionOrigin::Managed, managed_edges()),
            (SessionOrigin::Observed, observed_edges()),
            (SessionOrigin::Imported, observed_edges()),
        ] {
            for from in SessionStatus::ALL {
                for to in SessionStatus::ALL {
                    assert_eq!(
                        from.can_transition_to(*to, origin),
                        expected.contains(&(*from, *to)),
                        "{origin}: {from} -> {to}"
                    );
                }
            }
        }
    }

    #[test]
    fn observed_sessions_never_interrupt_and_silence_is_not_completion() {
        for from in SessionStatus::ALL {
            assert!(!from.can_transition_to(S::Interrupting, SessionOrigin::Observed));
        }
        // An idle observed session stays idle: there is no idle -> unknown edge.
        assert!(!S::Idle.can_transition_to(S::Unknown, SessionOrigin::Observed));
    }

    #[test]
    fn managed_sessions_do_not_use_idle_and_terminal_states_are_final() {
        for from in SessionStatus::ALL {
            assert!(!from.can_transition_to(S::Idle, SessionOrigin::Managed));
            if from.is_terminal() {
                for to in SessionStatus::ALL {
                    assert!(!from.can_transition_to(*to, SessionOrigin::Managed));
                }
            }
        }
    }
}
