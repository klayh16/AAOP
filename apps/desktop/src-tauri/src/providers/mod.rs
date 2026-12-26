//! Provider adapter boundary (TDS §7). Nothing outside `providers::<name>` knows a provider's
//! flags or event schema.

pub mod checkpoint_block;
pub mod claude_code;
pub mod codex;
pub mod common;
pub mod gemini_cli;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::domain::entities::Availability;
use crate::domain::session::Provider;
use crate::domain::str_enum;
use crate::domain::task::PermissionPolicy;
use crate::error::AppResult;

str_enum! {
    /// Graded support (TDS §7.2). Unknown is never treated as supported.
    pub enum Support {
        Supported => "supported",
        Partial => "partial",
        Unsupported => "unsupported",
        Unknown => "unknown",
    }
}

impl Support {
    pub fn is_supported(self) -> bool {
        self == Self::Supported
    }
}

/// Capability snapshot stored on installations and sessions (TDS §7.2). Keys are snake_case
/// so the UI can check `interrupt_managed_process` etc. directly.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Capabilities {
    pub launch: Support,
    pub stream_events: Support,
    pub resume_session: Support,
    pub list_sessions: Support,
    pub send_message_to_running_session: Support,
    pub interrupt_managed_process: Support,
    pub stop_external_session: Support,
    pub observe_external_sessions: Support,
    pub approval_events: Support,
    pub tool_events: Support,
    pub usage_metrics: Support,
}

impl Capabilities {
    pub fn none() -> Self {
        Self {
            launch: Support::Unsupported,
            stream_events: Support::Unsupported,
            resume_session: Support::Unsupported,
            list_sessions: Support::Unsupported,
            send_message_to_running_session: Support::Unsupported,
            interrupt_managed_process: Support::Unsupported,
            stop_external_session: Support::Unsupported,
            observe_external_sessions: Support::Unsupported,
            approval_events: Support::Unsupported,
            tool_events: Support::Unsupported,
            usage_metrics: Support::Unsupported,
        }
    }
}

/// What a probe of one executable found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProbeResult {
    pub version: Option<String>,
    pub availability: Availability,
    /// Flag name (e.g. `--session-id`) -> listed in `--help`.
    pub flags: BTreeMap<String, bool>,
    pub capabilities: Capabilities,
    /// Why the installation is not usable, if it is not.
    pub problem: Option<String>,
}

/// Inputs for one managed launch.
#[derive(Debug, Clone)]
pub struct LaunchRequest<'a> {
    /// Pre-assigned provider session id (`--session-id`).
    pub provider_session_id: &'a str,
    pub prompt: &'a str,
    pub permission_policy: &'a PermissionPolicy,
    /// Per-session MCP config for the permission bridge; `None` launches with static permissions.
    pub bridge_mcp_config: Option<&'a std::path::Path>,
    /// Continue this provider session's conversation under the new id (`--resume <id>
    /// --fork-session`, verified on 2.1.354; TDS §12.3).
    pub resume_provider_session: Option<&'a str>,
    /// Added to the provider's system prompt when it supports that (`--append-system-prompt`).
    pub append_system_prompt: Option<&'a str>,
    /// A per-session settings file (`--settings`), used for the shell sandbox (ADR-027).
    pub settings_file: Option<&'a std::path::Path>,
}

/// One normalized event produced from one provider line.
#[derive(Debug, Clone, PartialEq)]
pub struct ParsedEvent {
    pub event_type: String,
    pub summary: String,
    pub payload: serde_json::Value,
    pub occurred_at: Option<String>,
    pub provider_event_id: Option<String>,
}

/// The provider's own end-of-turn report.
#[derive(Debug, Clone, PartialEq)]
pub struct FinalResult {
    pub is_error: bool,
    pub subtype: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedLine {
    pub events: Vec<ParsedEvent>,
    pub provider_session_id: Option<String>,
    pub model_name: Option<String>,
    pub usage: Option<serde_json::Value>,
    pub final_result: Option<FinalResult>,
}

pub trait ProviderAdapter: Send + Sync {
    fn provider(&self) -> Provider;

    /// Shown in the UI.
    fn display_name(&self) -> &'static str;

    /// Where to look for the executable, best first.
    fn candidate_paths(&self) -> Vec<std::path::PathBuf>;

    /// Whether AAOP chooses the provider session id before launch (`--session-id`). When it
    /// does not, the id comes from the provider's first event.
    fn preassigns_session_id(&self) -> bool {
        true
    }

    /// False until the adapter has been checked against a real, authenticated run; the UI
    /// labels such providers experimental.
    fn verified_live(&self) -> bool {
        true
    }

    /// Runs the executable's version/help probes. Never fails: problems become availability.
    fn probe(&self, executable: &Path) -> ProbeResult;

    /// Arguments for a managed, non-interactive launch. Fails if a required flag is missing
    /// from the probed flag set.
    fn build_launch_args(
        &self,
        request: &LaunchRequest<'_>,
        flags: &BTreeMap<String, bool>,
    ) -> AppResult<Vec<OsString>>;

    fn parse_stdout_line(&self, line: &str) -> ParsedLine;

    fn parse_stderr_line(&self, line: &str) -> Option<ParsedEvent>;
}

/// Provider registry (TDS §7).
pub fn adapter_for(provider: Provider) -> Option<&'static dyn ProviderAdapter> {
    match provider {
        Provider::ClaudeCode => Some(&claude_code::ClaudeCodeAdapter),
        Provider::Codex => Some(&codex::CodexAdapter),
        Provider::GeminiCli => Some(&gemini_cli::GeminiCliAdapter),
        Provider::System => None,
    }
}

/// Every provider AAOP can launch, in display order.
pub fn all_adapters() -> [&'static dyn ProviderAdapter; 3] {
    [
        &claude_code::ClaudeCodeAdapter,
        &codex::CodexAdapter,
        &gemini_cli::GeminiCliAdapter,
    ]
}
