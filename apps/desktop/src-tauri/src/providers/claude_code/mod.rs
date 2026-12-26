//! Claude Code adapter (TDS §7.5). Verified against CLI 2.1.353; see
//! `docs/provider-notes/claude-code.md`.

/// Shared with the other providers; kept here so existing paths keep working.
pub use super::checkpoint_block;
pub mod guidance;
pub mod hook_helper;
mod launch;
mod parser;
pub mod permission_mcp;
mod probe;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::Path;

use super::{LaunchRequest, ParsedEvent, ParsedLine, ProbeResult, ProviderAdapter};
use crate::domain::session::Provider;
use crate::error::AppResult;

pub use probe::{
    BRIDGE_MIN_VERSION, HOOKS_MIN_VERSION, bridge_supported_by, candidate_paths, hooks_supported_by,
};

pub struct ClaudeCodeAdapter;

impl ProviderAdapter for ClaudeCodeAdapter {
    fn provider(&self) -> Provider {
        Provider::ClaudeCode
    }

    fn display_name(&self) -> &'static str {
        "Claude Code"
    }

    fn candidate_paths(&self) -> Vec<std::path::PathBuf> {
        probe::candidate_paths()
    }

    fn probe(&self, executable: &Path) -> ProbeResult {
        probe::probe(executable)
    }

    fn build_launch_args(
        &self,
        request: &LaunchRequest<'_>,
        flags: &BTreeMap<String, bool>,
    ) -> AppResult<Vec<OsString>> {
        launch::build_args(request, flags)
    }

    fn parse_stdout_line(&self, line: &str) -> ParsedLine {
        parser::parse_stdout_line(line)
    }

    fn parse_stderr_line(&self, line: &str) -> Option<ParsedEvent> {
        parser::parse_stderr_line(line)
    }
}
