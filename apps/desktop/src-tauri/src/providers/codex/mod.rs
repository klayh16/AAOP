//! OpenAI Codex CLI adapter (TDS §7.6, ADR-020): `codex exec --json`, detached like every
//! managed session. Written from the official docs and `codex-rs/exec/src/exec_events.rs`;
//! **not yet checked against an authenticated run** (see `docs/provider-notes/codex.md`).

mod parser;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::common;
use super::{
    Capabilities, LaunchRequest, ParsedEvent, ParsedLine, ProbeResult, ProviderAdapter, Support,
};
use crate::domain::entities::Availability;
use crate::domain::session::Provider;
use crate::error::{AppError, AppResult};

/// Flags looked for in `codex exec --help`.
pub const KNOWN_FLAGS: &[&str] = &[
    "--json",
    "--cd",
    "--sandbox",
    "--skip-git-repo-check",
    "--model",
    "--config",
];
pub const REQUIRED_FLAGS: &[&str] = &["--json", "--sandbox"];

pub struct CodexAdapter;

fn capabilities(launchable: bool) -> Capabilities {
    if !launchable {
        return Capabilities::none();
    }
    Capabilities {
        launch: Support::Supported,
        stream_events: Support::Supported,
        // `codex exec resume` is documented, but its JSON output is not verified yet.
        resume_session: Support::Unsupported,
        list_sessions: Support::Unsupported,
        send_message_to_running_session: Support::Unsupported,
        interrupt_managed_process: Support::Supported,
        stop_external_session: Support::Unsupported,
        observe_external_sessions: Support::Unsupported,
        // Interactive approvals need the app-server, which cannot be detached (ADR-020).
        approval_events: Support::Unsupported,
        tool_events: Support::Partial,
        usage_metrics: Support::Supported,
    }
}

pub fn probe(executable: &Path) -> ProbeResult {
    let unavailable = |availability, problem: String| ProbeResult {
        version: None,
        availability,
        flags: BTreeMap::new(),
        capabilities: Capabilities::none(),
        problem: Some(problem),
    };
    if !executable.is_file() {
        return unavailable(
            Availability::Missing,
            format!("{} does not exist", executable.display()),
        );
    }
    let version = match common::probe_output(executable, &["--version"]) {
        Ok((true, _, out)) => common::first_semver(&out),
        Ok((false, code, _)) => {
            return unavailable(
                Availability::Invalid,
                format!("`--version` failed (exit {code:?})"),
            );
        }
        Err(e) => return unavailable(Availability::Invalid, format!("`--version` failed: {e}")),
    };
    let help = match common::probe_output(executable, &["exec", "--help"]) {
        Ok((true, _, out)) => out,
        Ok((false, code, _)) => {
            return unavailable(
                Availability::Invalid,
                format!("`exec --help` failed (exit {code:?})"),
            );
        }
        Err(e) => return unavailable(Availability::Invalid, format!("`exec --help` failed: {e}")),
    };
    let flags = common::listed_flags(&help, KNOWN_FLAGS);
    let missing: Vec<&str> = REQUIRED_FLAGS
        .iter()
        .copied()
        .filter(|f| !flags.get(*f).copied().unwrap_or(false))
        .collect();
    let launchable = missing.is_empty();
    ProbeResult {
        version,
        availability: if launchable {
            Availability::Available
        } else {
            Availability::Invalid
        },
        capabilities: capabilities(launchable),
        problem: (!launchable).then(|| format!("missing flags: {}", missing.join(", "))),
        flags,
    }
}

/// Sandbox for the task's permission mode. Codex never asks in `exec`; the sandbox is the
/// boundary, and the workspace is the task's own worktree.
fn sandbox(mode: Option<&str>) -> AppResult<&'static str> {
    match mode {
        None | Some("dontAsk" | "acceptEdits" | "manual" | "auto") => Ok("workspace-write"),
        Some("plan") => Ok("read-only"),
        Some(other) => Err(AppError::InvalidInput(format!(
            "permission mode {other:?} is not allowed for Codex sessions"
        ))),
    }
}

pub fn build_args(
    request: &LaunchRequest<'_>,
    flags: &BTreeMap<String, bool>,
) -> AppResult<Vec<OsString>> {
    let has = |flag: &str| flags.get(flag).copied().unwrap_or(false);
    for flag in REQUIRED_FLAGS {
        if !has(flag) {
            return Err(AppError::InvalidInput(format!(
                "this Codex version does not list {flag}; probe it again or update it"
            )));
        }
    }
    let prompt = request.prompt.trim();
    if prompt.is_empty() {
        return Err(AppError::InvalidInput("the prompt is empty".into()));
    }
    if prompt.starts_with('-') {
        return Err(AppError::InvalidInput(
            "the prompt cannot start with '-'".into(),
        ));
    }
    let mut args: Vec<OsString> = vec![
        "exec".into(),
        "--json".into(),
        "--sandbox".into(),
        sandbox(request.permission_policy.mode.as_deref())?.into(),
    ];
    // `exec` cannot show an approval prompt. With a user config that asks a human, Codex
    // 0.179.0 warns and suggests this override (seen in a real run); the sandbox is the boundary.
    if has("--config") {
        args.extend(["--config".into(), "approval_policy=\"never\"".into()]);
    }
    // AAOP runs Codex in its worktree or, for non-Git projects, in place.
    if has("--skip-git-repo-check") {
        args.push("--skip-git-repo-check".into());
    }
    if let Some(previous) = request.resume_provider_session {
        // Options go before `resume`, which then takes the session id and the follow-up.
        args.extend(["resume".into(), previous.into()]);
    }
    args.push(prompt.into());
    Ok(args)
}

impl ProviderAdapter for CodexAdapter {
    fn provider(&self) -> Provider {
        Provider::Codex
    }

    fn display_name(&self) -> &'static str {
        "Codex"
    }

    fn candidate_paths(&self) -> Vec<PathBuf> {
        common::candidate_paths("codex", &[])
    }

    fn preassigns_session_id(&self) -> bool {
        false
    }

    fn verified_live(&self) -> bool {
        false
    }

    fn probe(&self, executable: &Path) -> ProbeResult {
        probe(executable)
    }

    fn build_launch_args(
        &self,
        request: &LaunchRequest<'_>,
        flags: &BTreeMap<String, bool>,
    ) -> AppResult<Vec<OsString>> {
        build_args(request, flags)
    }

    fn parse_stdout_line(&self, line: &str) -> ParsedLine {
        parser::parse_stdout_line(line)
    }

    fn parse_stderr_line(&self, line: &str) -> Option<ParsedEvent> {
        common::stderr_event(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::task::PermissionPolicy;

    /// Real `codex exec --help` (0.179.0), first lines of each option kept.
    const HELP: &str = include_str!("fixtures/exec-help-0.179.0.txt");

    fn flags() -> BTreeMap<String, bool> {
        common::listed_flags(HELP, KNOWN_FLAGS)
    }

    fn args(mode: Option<&str>, resume: Option<&str>) -> AppResult<Vec<String>> {
        let policy = PermissionPolicy {
            mode: mode.map(str::to_owned),
            ..PermissionPolicy::default()
        };
        build_args(
            &LaunchRequest {
                provider_session_id: "ignored",
                prompt: "do it",
                permission_policy: &policy,
                bridge_mcp_config: None,
                resume_provider_session: resume,
                append_system_prompt: None,
                settings_file: None,
            },
            &flags(),
        )
        .map(|a| {
            a.into_iter()
                .map(|s| s.to_string_lossy().into_owned())
                .collect()
        })
    }

    #[test]
    fn the_real_help_lists_every_flag_aaop_uses() {
        let f = flags();
        assert!(KNOWN_FLAGS.iter().all(|k| f[*k]), "{f:?}");
    }

    #[test]
    fn launch_args_map_the_policy_to_a_sandbox_and_never_bypass_it() {
        assert_eq!(
            args(None, None).expect("args"),
            [
                "exec",
                "--json",
                "--sandbox",
                "workspace-write",
                "--config",
                "approval_policy=\"never\"",
                "--skip-git-repo-check",
                "do it"
            ]
        );
        assert!(
            args(Some("plan"), None)
                .expect("plan")
                .contains(&"read-only".to_owned())
        );
        assert!(args(Some("bypassPermissions"), None).is_err());
        assert!(
            !args(None, None)
                .expect("args")
                .iter()
                .any(|a| a.contains("dangerously"))
        );
        let resumed = args(None, Some("thread-1")).expect("resume");
        assert_eq!(
            &resumed[resumed.len() - 3..],
            ["resume", "thread-1", "do it"]
        );
    }

    #[test]
    fn a_version_without_json_output_is_refused() {
        let mut f = flags();
        f.insert("--json".into(), false);
        let policy = PermissionPolicy::default();
        let req = LaunchRequest {
            provider_session_id: "x",
            prompt: "p",
            permission_policy: &policy,
            bridge_mcp_config: None,
            resume_provider_session: None,
            append_system_prompt: None,
            settings_file: None,
        };
        assert!(build_args(&req, &f).is_err());
    }
}
