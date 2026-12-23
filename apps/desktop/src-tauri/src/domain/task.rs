//! Task contract and lifecycle (TDS §5.3, §6.1, §10.1).

use serde::{Deserialize, Serialize};

use super::str_enum;

str_enum! {
    /// Task lifecycle state (TDS §6.1).
    pub enum TaskStatus {
        Draft => "draft",
        Ready => "ready",
        Queued => "queued",
        Running => "running",
        WaitingForInput => "waiting_for_input",
        WaitingForApproval => "waiting_for_approval",
        Blocked => "blocked",
        Verifying => "verifying",
        Succeeded => "succeeded",
        Failed => "failed",
        Stalled => "stalled",
        BudgetExhausted => "budget_exhausted",
        CompletedUnverified => "completed_unverified",
        AcceptedManual => "accepted_manual",
        Cancelled => "cancelled",
    }
}

str_enum! {
    pub enum TaskPhase {
        Plan => "plan",
        Investigate => "investigate",
        Implement => "implement",
        Verify => "verify",
        Deliver => "deliver",
        Unknown => "unknown",
    }
}

str_enum! {
    pub enum TaskPriority {
        Low => "low",
        Normal => "normal",
        High => "high",
    }
}

str_enum! {
    /// How an acceptance criterion is checked (TDS §10.1).
    pub enum CriterionVerification {
        Command => "command",
        Manual => "manual",
        ManualOrCommand => "manual_or_command",
    }
}

str_enum! {
    /// `integration`: the hidden task that checks a plan's branch at milestone gates (ADR-022).
    pub enum TaskKind {
        Work => "work",
        Integration => "integration",
    }
}

str_enum! {
    pub enum PermissionBridge {
        AaopMcp => "aaop_mcp",
        Static => "static",
        None => "none",
    }
}

/// Who asks for a transition. Some edges belong to the user only (retries, acceptance,
/// cancellation); others only to the runtime, so a user can never mark a task verified.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Actor {
    User,
    System,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EdgeOwner {
    User,
    System,
    /// Either side may take it (the service checks extra conditions for the user).
    Either,
}

impl TaskStatus {
    /// States in which a provider or verification process may be live.
    pub fn is_active(self) -> bool {
        matches!(
            self,
            Self::Running
                | Self::WaitingForInput
                | Self::WaitingForApproval
                | Self::Blocked
                | Self::Verifying
        )
    }

    /// Terminal for the current contract version (TDS §6.1).
    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::AcceptedManual | Self::Cancelled
        )
    }

    /// Edge table for TDS §6.1 (diagram plus the cancellation and time-budget rules).
    fn edge(self, to: TaskStatus) -> Option<EdgeOwner> {
        use EdgeOwner::{Either, System, User};
        use TaskStatus as S;
        match (self, to) {
            (from, S::Cancelled) if !from.is_terminal() => Some(User),
            // Time budget is checked in every active state.
            (from, S::BudgetExhausted) if from.is_active() => Some(System),

            (S::Draft, S::Ready) | (S::Ready, S::Draft) => Some(System),
            (S::Ready, S::Queued) => Some(User),
            (S::Queued, S::Running | S::Failed | S::Blocked) => Some(System),
            (S::Blocked, S::Queued | S::Verifying) => Some(User),
            (S::Blocked, S::Running) => Some(System),

            (
                S::Running,
                S::WaitingForApproval
                | S::WaitingForInput
                | S::Blocked
                | S::Verifying
                | S::CompletedUnverified,
            ) => Some(System),
            // The user may close a task whose primary session ended or is `unknown` after
            // checking it did not finish (TDS §12.1, added in Milestone 7).
            (S::Running, S::Failed) => Some(Either),
            (S::Running, S::Stalled) => Some(User),
            (S::WaitingForApproval, S::Running | S::Failed) => Some(System),
            (S::WaitingForInput, S::Running) => Some(System),
            // A task is a conversation (ADR-021): after a turn the user sends a follow-up or
            // finishes the task, which runs its checks.
            (S::WaitingForInput, S::Queued | S::Verifying | S::CompletedUnverified) => Some(User),

            (S::Verifying, S::Succeeded | S::Failed | S::Blocked | S::CompletedUnverified) => {
                Some(System)
            }
            (S::Verifying, S::Queued) => Some(User),

            (S::CompletedUnverified, S::AcceptedManual | S::Queued) => Some(User),
            // Check the current artifact again, or before any launch (a plan branch, ADR-022).
            (S::Ready | S::Succeeded | S::AcceptedManual, S::Verifying) => Some(User),
            // Re-run checks on the current artifact (e.g. after adding a preset or a manual fix).
            (S::CompletedUnverified | S::Failed, S::Verifying) => Some(User),
            (S::Failed | S::Stalled | S::BudgetExhausted, S::Queued) => Some(User),
            // Editing the contract invalidates success (or manual acceptance).
            (S::Succeeded | S::AcceptedManual, S::Ready | S::Draft) => Some(User),
            _ => None,
        }
    }

    pub fn can_transition_to(self, to: TaskStatus) -> bool {
        self.edge(to).is_some()
    }
}

/// Facts the caller knows about the task when it asks for a transition.
#[derive(Debug, Clone, Copy)]
pub struct TransitionContext<'a> {
    pub actor: Actor,
    pub note: Option<&'a str>,
    /// Whether the current contract is launchable (TDS §5.3).
    pub contract_launchable: bool,
    /// For cancellation from an active state: provider/verification processes are confirmed gone.
    pub processes_stopped: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TaskTransitionError {
    #[error("task cannot move from {from} to {to}")]
    NotAllowed { from: TaskStatus, to: TaskStatus },
    #[error("only the user can move a task from {from} to {to}")]
    RequiresUser { from: TaskStatus, to: TaskStatus },
    #[error("only the runtime can move a task from {from} to {to}")]
    RequiresSystem { from: TaskStatus, to: TaskStatus },
    #[error("accepting a task without verification needs a note")]
    NoteRequired,
    #[error("the task contract is not launchable")]
    ContractNotLaunchable,
    #[error("the task contract is launchable, so it cannot go back to draft")]
    ContractLaunchable,
    #[error("cancel is applied only after its processes are confirmed gone")]
    ProcessesStillRunning,
}

/// Validates one task transition against TDS §6.1.
pub fn check_transition(
    from: TaskStatus,
    to: TaskStatus,
    ctx: TransitionContext<'_>,
) -> Result<(), TaskTransitionError> {
    let owner = from
        .edge(to)
        .ok_or(TaskTransitionError::NotAllowed { from, to })?;
    match (owner, ctx.actor) {
        (EdgeOwner::User, Actor::System) => {
            return Err(TaskTransitionError::RequiresUser { from, to });
        }
        (EdgeOwner::System, Actor::User) => {
            return Err(TaskTransitionError::RequiresSystem { from, to });
        }
        _ => {}
    }
    match to {
        TaskStatus::AcceptedManual if ctx.note.is_none_or(|n| n.trim().is_empty()) => {
            Err(TaskTransitionError::NoteRequired)
        }
        TaskStatus::Ready | TaskStatus::Queued if !ctx.contract_launchable => {
            Err(TaskTransitionError::ContractNotLaunchable)
        }
        TaskStatus::Draft if ctx.contract_launchable => {
            Err(TaskTransitionError::ContractLaunchable)
        }
        TaskStatus::Cancelled if from.is_active() && !ctx.processes_stopped => {
            Err(TaskTransitionError::ProcessesStillRunning)
        }
        _ => Ok(()),
    }
}

/// Every move into `queued` is a launch and counts against `budget_max_attempts` (TDS §6.1).
/// A launch attempt counts against `budget_max_attempts`. A follow-up in the same conversation
/// (`waiting_for_input → queued`) continues the attempt; it is not a retry (ADR-021).
pub fn is_launch(from: TaskStatus, to: TaskStatus) -> bool {
    to == TaskStatus::Queued && from != TaskStatus::WaitingForInput
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AcceptanceCriterion {
    pub id: String,
    pub description: String,
    pub verification: CriterionVerification,
}

/// Permission settings used when launching sessions for this task (TDS §7.5.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PermissionPolicy {
    /// Provider permission mode, passed through as-is (validated by the adapter).
    pub mode: Option<String>,
    pub allowed_tools: Vec<String>,
    pub disallowed_tools: Vec<String>,
    pub bridge: PermissionBridge,
    /// Requests the user does not answer in time are denied (TDS §7.5.1).
    pub approval_timeout_seconds: u32,
}

pub const DEFAULT_APPROVAL_TIMEOUT_SECONDS: u32 = 600;

impl Default for PermissionPolicy {
    fn default() -> Self {
        Self {
            mode: None,
            allowed_tools: Vec::new(),
            disallowed_tools: Vec::new(),
            bridge: PermissionBridge::AaopMcp,
            approval_timeout_seconds: DEFAULT_APPROVAL_TIMEOUT_SECONDS,
        }
    }
}

/// The task contract: what the user asked for (TDS §10.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskContract {
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub objective: String,
    #[serde(default)]
    pub constraints: Vec<String>,
    #[serde(default)]
    pub acceptance_criteria: Vec<AcceptanceCriterion>,
    #[serde(default)]
    pub delivery_requirements: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ContractProblem {
    #[error("title is empty")]
    EmptyTitle,
    #[error("objective is empty")]
    EmptyObjective,
    #[error("acceptance criterion #{0} has an empty id or description")]
    IncompleteCriterion(usize),
    #[error("acceptance criterion id {0:?} is used more than once")]
    DuplicateCriterionId(String),
}

impl TaskContract {
    /// Problems that keep the contract from being launched. Empty means launchable.
    pub fn launch_problems(&self) -> Vec<ContractProblem> {
        let mut problems = Vec::new();
        if self.title.trim().is_empty() {
            problems.push(ContractProblem::EmptyTitle);
        }
        if self.objective.trim().is_empty() {
            problems.push(ContractProblem::EmptyObjective);
        }
        let mut seen = std::collections::HashSet::new();
        for (index, criterion) in self.acceptance_criteria.iter().enumerate() {
            if criterion.id.trim().is_empty() || criterion.description.trim().is_empty() {
                problems.push(ContractProblem::IncompleteCriterion(index + 1));
            } else if !seen.insert(criterion.id.trim()) {
                problems.push(ContractProblem::DuplicateCriterionId(criterion.id.clone()));
            }
        }
        problems
    }

    pub fn is_launchable(&self) -> bool {
        self.launch_problems().is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub project_id: Option<String>,
    #[serde(flatten)]
    pub contract: TaskContract,
    pub requirements_version: i64,
    pub status: TaskStatus,
    pub status_reason: Option<String>,
    pub phase: TaskPhase,
    pub priority: TaskPriority,
    pub budget_max_attempts: Option<i64>,
    pub budget_max_duration_seconds: Option<i64>,
    pub budget_max_cost_usd: Option<f64>,
    pub attempts_used: i64,
    pub base_ref: Option<String>,
    pub branch_name: Option<String>,
    pub worktree_path: Option<String>,
    pub worktree_setup_log_path: Option<String>,
    pub worktree_removed_at: Option<String>,
    pub permission_policy: PermissionPolicy,
    pub created_at: String,
    pub updated_at: String,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    /// Silence (seconds) before a stall is suggested (TDS §6.1).
    pub stall_after_seconds: i64,
    /// Set while a stall is suggested; never changes the status by itself.
    pub stall_suggested_at: Option<String>,
    pub stall_reason: Option<String>,
    pub stall_dismissed_at: Option<String>,
    pub provider: crate::domain::session::Provider,
    /// The worktree is created from this commit instead of the repository HEAD (plan steps).
    pub start_from_ref: Option<String>,
    pub kind: TaskKind,
}

/// Input for `task_create` (TDS §14.3).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewTask {
    pub project_id: Option<String>,
    #[serde(flatten)]
    pub contract: TaskContract,
    #[serde(default = "default_priority")]
    pub priority: TaskPriority,
    #[serde(default)]
    pub budget_max_attempts: Option<i64>,
    #[serde(default)]
    pub budget_max_duration_seconds: Option<i64>,
    #[serde(default)]
    pub budget_max_cost_usd: Option<f64>,
    #[serde(default)]
    pub permission_policy: PermissionPolicy,
    /// The agent CLI this task runs on (TDS §7).
    #[serde(default)]
    pub provider: crate::domain::session::Provider,
}

fn default_priority() -> TaskPriority {
    TaskPriority::Normal
}

#[cfg(test)]
mod tests {
    use super::*;
    use TaskStatus as S;

    fn ctx(actor: Actor) -> TransitionContext<'static> {
        TransitionContext {
            actor,
            note: None,
            contract_launchable: true,
            processes_stopped: true,
        }
    }

    /// Edges of TDS §6.1, written out independently of `edge()`.
    fn expected_edges() -> Vec<(TaskStatus, TaskStatus)> {
        let mut edges = vec![
            (S::Ready, S::Verifying),
            (S::Succeeded, S::Verifying),
            (S::AcceptedManual, S::Verifying),
            (S::Draft, S::Ready),
            (S::Ready, S::Draft),
            (S::Ready, S::Queued),
            (S::Queued, S::Running),
            (S::Queued, S::Failed),
            (S::Queued, S::Blocked),
            (S::Blocked, S::Queued),
            (S::Running, S::WaitingForApproval),
            (S::WaitingForApproval, S::Running),
            (S::Running, S::WaitingForInput),
            (S::WaitingForInput, S::Running),
            (S::WaitingForInput, S::Queued),
            (S::WaitingForInput, S::Verifying),
            (S::WaitingForInput, S::CompletedUnverified),
            (S::Running, S::Blocked),
            (S::Blocked, S::Running),
            (S::Running, S::Verifying),
            (S::Running, S::CompletedUnverified),
            (S::Running, S::Failed),
            (S::WaitingForApproval, S::Failed),
            (S::Running, S::Stalled),
            (S::Verifying, S::Succeeded),
            (S::Verifying, S::Failed),
            (S::Verifying, S::Blocked),
            (S::Blocked, S::Verifying),
            (S::Verifying, S::CompletedUnverified),
            (S::Verifying, S::Queued),
            (S::CompletedUnverified, S::AcceptedManual),
            (S::CompletedUnverified, S::Queued),
            (S::CompletedUnverified, S::Verifying),
            (S::Failed, S::Verifying),
            (S::Failed, S::Queued),
            (S::Stalled, S::Queued),
            (S::BudgetExhausted, S::Queued),
            (S::Succeeded, S::Ready),
            (S::Succeeded, S::Draft),
            (S::AcceptedManual, S::Ready),
            (S::AcceptedManual, S::Draft),
        ];
        for from in TaskStatus::ALL {
            if from.is_active() {
                edges.push((*from, S::BudgetExhausted));
            }
            if !matches!(from, S::Succeeded | S::AcceptedManual | S::Cancelled) {
                edges.push((*from, S::Cancelled));
            }
        }
        edges
    }

    #[test]
    fn every_pair_matches_the_spec() {
        let expected = expected_edges();
        for from in TaskStatus::ALL {
            for to in TaskStatus::ALL {
                assert_eq!(
                    from.can_transition_to(*to),
                    expected.contains(&(*from, *to)),
                    "{from} -> {to}"
                );
            }
        }
    }

    #[test]
    fn terminal_states_cannot_be_cancelled_or_reopened_by_runtime() {
        for from in [S::Succeeded, S::AcceptedManual, S::Cancelled] {
            assert!(!from.can_transition_to(S::Cancelled));
            assert!(!from.can_transition_to(S::Queued));
        }
    }

    #[test]
    fn user_cannot_mark_a_task_succeeded() {
        assert_eq!(
            check_transition(S::Verifying, S::Succeeded, ctx(Actor::User)),
            Err(TaskTransitionError::RequiresSystem {
                from: S::Verifying,
                to: S::Succeeded
            })
        );
        assert!(check_transition(S::Verifying, S::Succeeded, ctx(Actor::System)).is_ok());
    }

    #[test]
    fn retries_are_manual() {
        for from in [
            S::Failed,
            S::Stalled,
            S::BudgetExhausted,
            S::CompletedUnverified,
            S::Verifying,
        ] {
            assert_eq!(
                check_transition(from, S::Queued, ctx(Actor::System)),
                Err(TaskTransitionError::RequiresUser {
                    from,
                    to: S::Queued
                })
            );
            assert!(check_transition(from, S::Queued, ctx(Actor::User)).is_ok());
        }
    }

    #[test]
    fn accepted_manual_needs_a_note() {
        let mut c = ctx(Actor::User);
        assert_eq!(
            check_transition(S::CompletedUnverified, S::AcceptedManual, c),
            Err(TaskTransitionError::NoteRequired)
        );
        c.note = Some("   ");
        assert_eq!(
            check_transition(S::CompletedUnverified, S::AcceptedManual, c),
            Err(TaskTransitionError::NoteRequired)
        );
        c.note = Some("Checked the UI by hand");
        assert!(check_transition(S::CompletedUnverified, S::AcceptedManual, c).is_ok());
    }

    #[test]
    fn launch_needs_a_launchable_contract() {
        let mut c = ctx(Actor::User);
        c.contract_launchable = false;
        assert_eq!(
            check_transition(S::Ready, S::Queued, c),
            Err(TaskTransitionError::ContractNotLaunchable)
        );
        let mut s = ctx(Actor::System);
        s.contract_launchable = false;
        assert_eq!(
            check_transition(S::Draft, S::Ready, s),
            Err(TaskTransitionError::ContractNotLaunchable)
        );
        assert!(check_transition(S::Ready, S::Draft, s).is_ok());
        assert_eq!(
            check_transition(S::Ready, S::Draft, ctx(Actor::System)),
            Err(TaskTransitionError::ContractLaunchable)
        );
    }

    #[test]
    fn cancel_from_active_state_waits_for_process_exit() {
        let mut c = ctx(Actor::User);
        c.processes_stopped = false;
        assert_eq!(
            check_transition(S::Running, S::Cancelled, c),
            Err(TaskTransitionError::ProcessesStillRunning)
        );
        // Inactive states have nothing to wait for.
        assert!(check_transition(S::Draft, S::Cancelled, c).is_ok());
        assert!(check_transition(S::Running, S::Cancelled, ctx(Actor::User)).is_ok());
    }

    #[test]
    fn new_task_reads_frontend_json() {
        let input: NewTask = serde_json::from_value(serde_json::json!({
            "projectId": null,
            "title": "Fix login",
            "objective": "Make login work",
            "acceptanceCriteria": [
                { "id": "AC-1", "description": "Tests pass", "verification": "command" }
            ],
            "budgetMaxAttempts": 2,
            "permissionPolicy": { "allowedTools": ["Read"] }
        }))
        .expect("valid input");
        assert_eq!(input.priority, TaskPriority::Normal);
        assert_eq!(input.permission_policy.bridge, PermissionBridge::AaopMcp);
        assert_eq!(input.permission_policy.allowed_tools, ["Read"]);
        assert!(input.contract.constraints.is_empty());
        assert!(input.contract.is_launchable());
    }

    #[test]
    fn contract_problems() {
        let mut contract = TaskContract {
            title: "Fix login".into(),
            description: String::new(),
            objective: "Make login work".into(),
            constraints: vec![],
            acceptance_criteria: vec![
                AcceptanceCriterion {
                    id: "AC-1".into(),
                    description: "Tests pass".into(),
                    verification: CriterionVerification::Command,
                },
                AcceptanceCriterion {
                    id: "AC-1".into(),
                    description: "Duplicate".into(),
                    verification: CriterionVerification::Manual,
                },
            ],
            delivery_requirements: vec![],
        };
        assert_eq!(
            contract.launch_problems(),
            vec![ContractProblem::DuplicateCriterionId("AC-1".into())]
        );
        contract.acceptance_criteria.pop();
        assert!(contract.is_launchable());
        contract.objective = "  ".into();
        assert_eq!(
            contract.launch_problems(),
            vec![ContractProblem::EmptyObjective]
        );
    }
}
