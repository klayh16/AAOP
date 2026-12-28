//! Remaining domain entities (TDS §5.2, §5.4, §5.7–§5.12).

use serde::{Deserialize, Serialize};

use super::session::Provider;
use super::str_enum;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    /// Canonical absolute path; used as the process working directory, never as shell text.
    pub root_path: String,
    /// The path as the user entered it.
    pub display_path: String,
    pub is_git: bool,
    pub git_remote_url: Option<String>,
    pub default_branch: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub archived_at: Option<String>,
    /// When the user pinned it; pinned projects come first (at most three).
    pub pinned_at: Option<String>,
    /// The latest change to one of its tasks or sessions.
    pub last_activity_at: Option<String>,
}

str_enum! {
    pub enum Availability {
        Available => "available",
        Missing => "missing",
        Invalid => "invalid",
        NeedsAuth => "needs_auth",
        Unknown => "unknown",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInstallation {
    pub id: String,
    pub provider: Provider,
    pub executable_path: String,
    pub version: Option<String>,
    pub availability: Availability,
    pub capabilities: serde_json::Value,
    pub last_probed_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

str_enum! {
    pub enum EventSource {
        Stdout => "stdout",
        Stderr => "stderr",
        Hook => "hook",
        App => "app",
        ProviderApi => "provider_api",
        Recovery => "recovery",
        Verification => "verification",
    }
}

/// An event as produced by a parser or service, before it is stored.
#[derive(Debug, Clone, PartialEq)]
pub struct NewAgentEvent {
    pub task_id: Option<String>,
    pub provider: Provider,
    pub provider_event_id: Option<String>,
    /// Normalized type such as `tool.started`; unknown provider events use `unknown.provider_event`.
    pub event_type: String,
    pub source: EventSource,
    pub occurred_at: Option<String>,
    pub summary: String,
    pub payload: serde_json::Value,
    pub raw_payload_ref: Option<String>,
    /// Events with a key already stored are skipped, so re-reading a log range is harmless.
    pub dedupe_key: Option<String>,
}

/// Stored, append-only event (TDS §5.7, DTO shape §14.8).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentEvent {
    pub schema_version: u32,
    pub id: String,
    pub session_id: Option<String>,
    pub task_id: Option<String>,
    pub provider: Provider,
    pub provider_event_id: Option<String>,
    pub event_type: String,
    pub source: EventSource,
    pub occurred_at: Option<String>,
    pub received_at: String,
    pub sequence_no: Option<i64>,
    pub summary: String,
    pub payload: serde_json::Value,
    pub raw_payload_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskEvent {
    pub id: String,
    pub task_id: String,
    pub event_type: String,
    pub occurred_at: String,
    pub payload: serde_json::Value,
}

str_enum! {
    pub enum ArtifactKind {
        File => "file",
        Diff => "diff",
        Commit => "commit",
        Branch => "branch",
        PullRequest => "pull_request",
        TestReport => "test_report",
        Log => "log",
        Screenshot => "screenshot",
        Other => "other",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Artifact {
    pub id: String,
    pub task_id: String,
    pub session_id: Option<String>,
    pub kind: ArtifactKind,
    pub name: String,
    pub uri_or_path: String,
    pub version_fingerprint: Option<String>,
    pub metadata: serde_json::Value,
    pub created_at: String,
}

str_enum! {
    pub enum VerificationStatus {
        Queued => "queued",
        Running => "running",
        Passed => "passed",
        Failed => "failed",
        EnvironmentFailure => "environment_failure",
        TimedOut => "timed_out",
        Cancelled => "cancelled",
        MutatedArtifact => "mutated_artifact",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationRun {
    pub id: String,
    pub task_id: String,
    pub project_id: Option<String>,
    pub command_id: Option<String>,
    pub command_name: String,
    pub argv: Vec<String>,
    pub working_directory: String,
    pub artifact_fingerprint: Option<String>,
    pub artifact_fingerprint_after: Option<String>,
    pub status: VerificationStatus,
    pub exit_code: Option<i64>,
    pub stdout_log_path: Option<String>,
    pub stderr_log_path: Option<String>,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    pub summary: Option<String>,
}

str_enum! {
    pub enum OperationType {
        ProviderToolPermission => "provider_tool_permission",
        RunCommand => "run_command",
        ModifySettings => "modify_settings",
        InstallHook => "install_hook",
        CreateWorktree => "create_worktree",
        RemoveWorktree => "remove_worktree",
        Commit => "commit",
        Push => "push",
        Merge => "merge",
        Release => "release",
        Other => "other",
    }
}

str_enum! {
    pub enum RiskLevel {
        Low => "low",
        Medium => "medium",
        High => "high",
        Critical => "critical",
    }
}

str_enum! {
    pub enum ApprovalStatus {
        Pending => "pending",
        Approved => "approved",
        Rejected => "rejected",
        Expired => "expired",
        Cancelled => "cancelled",
    }
}

str_enum! {
    pub enum ApprovalScope {
        Once => "once",
        Session => "session",
    }
}

str_enum! {
    pub enum DecisionSource {
        User => "user",
        Timeout => "timeout",
        AppUnavailable => "app_unavailable",
        Policy => "policy",
        Auto => "auto",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Approval {
    pub id: String,
    pub task_id: Option<String>,
    pub session_id: Option<String>,
    pub tool_name: Option<String>,
    pub scope: ApprovalScope,
    /// For `provider_tool_permission`, the provider's `tool_use_id`.
    pub request_id: Option<String>,
    pub operation_type: OperationType,
    pub operation_payload: serde_json::Value,
    pub artifact_fingerprint: Option<String>,
    pub evidence_refs: Vec<String>,
    pub risk_level: RiskLevel,
    pub status: ApprovalStatus,
    pub requested_at: String,
    pub timeout_at: Option<String>,
    pub decided_at: Option<String>,
    pub decision_source: Option<DecisionSource>,
    pub decision_note: Option<String>,
}

str_enum! {
    /// Where a checkpoint entry came from (TDS §5.12).
    pub enum CheckpointSource {
        App => "app",
        Agent => "agent",
        User => "user",
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointEntry {
    pub text: String,
    pub source: CheckpointSource,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Checkpoint {
    pub id: String,
    pub task_id: String,
    pub version: i64,
    pub phase: super::task::TaskPhase,
    pub confirmed: Vec<CheckpointEntry>,
    pub rejected_hypotheses: Vec<CheckpointEntry>,
    pub next_steps: Vec<CheckpointEntry>,
    pub unverified: Vec<CheckpointEntry>,
    pub artifact_refs: Vec<String>,
    pub contract_version: i64,
    pub created_at: String,
}

/// One worktree setup command: executable + argv, run in the new worktree (ADR-013).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SetupCommand {
    pub executable: String,
    #[serde(default)]
    pub args: Vec<String>,
}

/// Per-project preset applied to every new task worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeSetup {
    /// Paths relative to the project root, copied into the worktree (e.g. `.env`).
    #[serde(default)]
    pub copy_files: Vec<String>,
    #[serde(default)]
    pub setup_commands: Vec<SetupCommand>,
    /// Per command.
    #[serde(default = "default_setup_timeout")]
    pub timeout_seconds: i64,
}

fn default_setup_timeout() -> i64 {
    900
}

impl Default for WorktreeSetup {
    fn default() -> Self {
        Self {
            copy_files: Vec::new(),
            setup_commands: Vec::new(),
            timeout_seconds: default_setup_timeout(),
        }
    }
}

/// A project verification preset (TDS §11.2): executable and argv, never a shell line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationCommand {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub executable: String,
    pub args: Vec<String>,
    /// Relative to the task worktree (or project root); `.` by default.
    pub relative_cwd: String,
    pub timeout_seconds: i64,
    /// Only required presets decide whether a task succeeded.
    pub required: bool,
    /// At every step, or only at plan milestone gates.
    pub run_at: RunAt,
    pub created_at: String,
    pub updated_at: String,
}

/// Input for creating or editing a preset; `id` is `None` for a new one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationCommandInput {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    pub executable: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default = "default_cwd")]
    pub relative_cwd: String,
    #[serde(default = "default_verification_timeout")]
    pub timeout_seconds: i64,
    #[serde(default = "default_required")]
    pub required: bool,
    #[serde(default)]
    pub run_at: RunAt,
}

str_enum! {
    /// When a preset runs (ADR-028). Plan steps run only `every_step` presets; the plan branch
    /// at a milestone gate, and tasks outside plans, run all of them.
    pub enum RunAt {
        EveryStep => "every_step",
        MilestoneGate => "milestone_gate",
    }
}

// `str_enum!` takes no variant attributes, so `#[default]` cannot be derived.
#[allow(clippy::derivable_impls)]
impl Default for RunAt {
    fn default() -> Self {
        RunAt::EveryStep
    }
}

fn default_cwd() -> String {
    ".".into()
}
fn default_verification_timeout() -> i64 {
    600
}
fn default_required() -> bool {
    true
}
