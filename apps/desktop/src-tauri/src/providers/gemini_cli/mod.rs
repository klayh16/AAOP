//! Google Gemini CLI adapter (TDS §7.7): headless `-p … --output-format stream-json`, detached.
//! Written from the official docs and `packages/core/src/output/types.ts`; **not yet checked
//! against an authenticated run** (see `docs/provider-notes/gemini-cli.md`).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::common::{
    self, TEXT_CHARS, bounded_json, event, single, str_at, truncate, unknown, unparseable,
};
use super::{
    Capabilities, FinalResult, LaunchRequest, ParsedEvent, ParsedLine, ProbeResult,
    ProviderAdapter, Support,
};
use crate::domain::entities::Availability;
use crate::domain::session::Provider;
use crate::error::{AppError, AppResult};

pub const KNOWN_FLAGS: &[&str] = &[
    "--prompt",
    "--output-format",
    "--session-id",
    "--approval-mode",
    "--skip-trust",
    "--resume",
    "--model",
];
pub const REQUIRED_FLAGS: &[&str] = &["--prompt", "--output-format", "--approval-mode"];

pub struct GeminiCliAdapter;

fn capabilities(launchable: bool) -> Capabilities {
    if !launchable {
        return Capabilities::none();
    }
    Capabilities {
        launch: Support::Supported,
        stream_events: Support::Supported,
        // `--resume` takes "latest" or an index per the CLI reference; by id is not confirmed.
        resume_session: Support::Unsupported,
        list_sessions: Support::Unsupported,
        send_message_to_running_session: Support::Unsupported,
        interrupt_managed_process: Support::Supported,
        stop_external_session: Support::Unsupported,
        observe_external_sessions: Support::Unsupported,
        approval_events: Support::Unsupported,
        tool_events: Support::Supported,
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
    let help = match common::probe_output(executable, &["--help"]) {
        Ok((true, _, out)) => out,
        Ok((false, code, _)) => {
            return unavailable(
                Availability::Invalid,
                format!("`--help` failed (exit {code:?})"),
            );
        }
        Err(e) => return unavailable(Availability::Invalid, format!("`--help` failed: {e}")),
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

fn approval_mode(mode: Option<&str>) -> AppResult<&'static str> {
    match mode {
        None | Some("dontAsk" | "manual") => Ok("default"),
        Some("acceptEdits") => Ok("auto_edit"),
        Some("plan") => Ok("plan"),
        Some(other) => Err(AppError::InvalidInput(format!(
            "permission mode {other:?} is not allowed for Gemini CLI sessions"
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
                "this Gemini CLI version does not list {flag}; probe it again or update it"
            )));
        }
    }
    if request.resume_provider_session.is_some() {
        return Err(AppError::InvalidInput(
            "Gemini CLI sessions cannot be resumed from AAOP yet".into(),
        ));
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
        "--prompt".into(),
        prompt.into(),
        "--output-format".into(),
        "stream-json".into(),
        "--approval-mode".into(),
        approval_mode(request.permission_policy.mode.as_deref())?.into(),
    ];
    if has("--session-id") {
        args.extend(["--session-id".into(), request.provider_session_id.into()]);
    }
    // The task's worktree is created by AAOP; headless runs cannot answer a trust prompt.
    if has("--skip-trust") {
        args.push("--skip-trust".into());
    }
    Ok(args)
}

pub fn parse_stdout_line(line: &str) -> ParsedLine {
    let line = line.trim();
    if line.is_empty() {
        return ParsedLine::default();
    }
    let value: Value = match serde_json::from_str(line) {
        Ok(v @ Value::Object(_)) => v,
        _ => return unparseable(line),
    };
    let kind = str_at(&value, "type").unwrap_or("");
    let mut out = match kind {
        "init" => ParsedLine {
            events: vec![event(
                kind,
                "session.started",
                &format!(
                    "Session started ({})",
                    str_at(&value, "model").unwrap_or("model unknown")
                ),
                json!({ "model": value.get("model") }),
            )],
            provider_session_id: str_at(&value, "session_id").map(str::to_owned),
            model_name: str_at(&value, "model").map(str::to_owned),
            ..ParsedLine::default()
        },
        "message" => {
            let text = str_at(&value, "content").unwrap_or("");
            let event_type = match (
                str_at(&value, "role"),
                value.get("delta").and_then(Value::as_bool),
            ) {
                (Some("user"), _) => "user.prompt",
                // Streamed pieces of one answer; the whole text is in the log.
                (_, Some(true)) => "assistant.delta",
                _ => "assistant.message",
            };
            single(event(
                kind,
                event_type,
                text,
                json!({ "text": truncate(text, TEXT_CHARS) }),
            ))
        }
        "tool_use" => {
            let name = str_at(&value, "tool_name").unwrap_or("tool");
            let params = value.get("parameters").cloned().unwrap_or(Value::Null);
            let detail = ["file_path", "command", "path", "pattern", "url"]
                .iter()
                .find_map(|k| params.get(*k).and_then(Value::as_str));
            let summary = match detail {
                Some(d) => format!("{name}: {d}"),
                None => name.to_owned(),
            };
            single(event(
                kind,
                "tool.started",
                &summary,
                json!({ "tool_use_id": value.get("tool_id"), "tool_name": name, "input": bounded_json(&params) }),
            ))
        }
        "tool_result" => {
            let ok = str_at(&value, "status") == Some("success");
            let summary = if ok {
                str_at(&value, "output")
                    .unwrap_or("Tool finished")
                    .to_owned()
            } else {
                value
                    .pointer("/error/message")
                    .and_then(Value::as_str)
                    .unwrap_or("Tool failed")
                    .to_owned()
            };
            single(event(
                kind,
                if ok { "tool.completed" } else { "tool.failed" },
                &summary,
                json!({ "tool_use_id": value.get("tool_id"), "output": truncate(str_at(&value, "output").unwrap_or(""), TEXT_CHARS), "error": value.get("error") }),
            ))
        }
        "error" => {
            let message = str_at(&value, "message").unwrap_or("error");
            let event_type = if str_at(&value, "severity") == Some("warning") {
                "provider.warning"
            } else {
                "provider.error"
            };
            single(event(
                kind,
                event_type,
                message,
                json!({ "message": truncate(message, TEXT_CHARS), "severity": value.get("severity") }),
            ))
        }
        "result" => {
            let ok = str_at(&value, "status") == Some("success");
            let stats = value.get("stats").cloned().unwrap_or(Value::Null);
            let summary = if ok {
                "Run finished".to_owned()
            } else {
                format!(
                    "Run failed: {}",
                    value
                        .pointer("/error/message")
                        .and_then(Value::as_str)
                        .unwrap_or("error")
                )
            };
            ParsedLine {
                events: vec![event(
                    kind,
                    if ok {
                        "session.completed"
                    } else {
                        "session.failed"
                    },
                    &summary,
                    json!({ "stats": bounded_json(&stats), "error": value.get("error") }),
                )],
                usage: Some(
                    json!({ "tokens": stats, "estimated_cost_usd": null, "duration_ms": stats.get("duration_ms") }),
                ),
                final_result: Some(FinalResult {
                    is_error: !ok,
                    subtype: str_at(&value, "status").map(str::to_owned),
                }),
                ..ParsedLine::default()
            }
        }
        _ => unknown(kind, &value),
    };
    let at = str_at(&value, "timestamp").map(str::to_owned);
    for e in &mut out.events {
        e.occurred_at.clone_from(&at);
    }
    out
}

impl ProviderAdapter for GeminiCliAdapter {
    fn provider(&self) -> Provider {
        Provider::GeminiCli
    }

    fn display_name(&self) -> &'static str {
        "Gemini CLI"
    }

    fn candidate_paths(&self) -> Vec<PathBuf> {
        common::candidate_paths("gemini", &[])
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
        parse_stdout_line(line)
    }

    fn parse_stderr_line(&self, line: &str) -> Option<ParsedEvent> {
        common::stderr_event(line)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::task::PermissionPolicy;

    const HELP: &str = include_str!("fixtures/help-0.74.1.txt");

    fn args(mode: Option<&str>) -> AppResult<Vec<String>> {
        let policy = PermissionPolicy {
            mode: mode.map(str::to_owned),
            ..PermissionPolicy::default()
        };
        build_args(
            &LaunchRequest {
                provider_session_id: "sid-1",
                prompt: "do it",
                permission_policy: &policy,
                bridge_mcp_config: None,
                resume_provider_session: None,
                append_system_prompt: None,
                settings_file: None,
            },
            &common::listed_flags(HELP, KNOWN_FLAGS),
        )
        .map(|a| {
            a.into_iter()
                .map(|s| s.to_string_lossy().into_owned())
                .collect()
        })
    }

    #[test]
    fn the_real_help_lists_every_flag_aaop_uses_and_the_policy_maps_to_approval_modes() {
        let f = common::listed_flags(HELP, KNOWN_FLAGS);
        assert!(KNOWN_FLAGS.iter().all(|k| f[*k]), "{f:?}");
        assert_eq!(
            args(None).expect("args"),
            [
                "--prompt",
                "do it",
                "--output-format",
                "stream-json",
                "--approval-mode",
                "default",
                "--session-id",
                "sid-1",
                "--skip-trust"
            ]
        );
        assert!(
            args(Some("acceptEdits"))
                .expect("a")
                .contains(&"auto_edit".to_owned())
        );
        assert!(args(Some("plan")).expect("p").contains(&"plan".to_owned()));
        assert!(args(Some("yolo")).is_err());
        assert!(args(Some("bypassPermissions")).is_err());
    }

    #[test]
    fn a_run_built_from_the_published_schema_normalizes() {
        let fixture = include_str!("fixtures/run-from-schema.jsonl");
        let events: Vec<ParsedEvent> = fixture
            .lines()
            .flat_map(|l| parse_stdout_line(l).events)
            .collect();
        let types: Vec<&str> = events.iter().map(|e| e.event_type.as_str()).collect();
        assert_eq!(
            types,
            [
                "session.started",
                "user.prompt",
                "assistant.delta",
                "assistant.delta",
                "tool.started",
                "tool.completed",
                "tool.started",
                "tool.failed",
                "provider.warning",
                "unknown.provider_event",
                "session.completed",
            ]
        );
        assert_eq!(events[4].summary, "write_file: hello.txt");
        assert_eq!(
            events[0].occurred_at.as_deref(),
            Some("2026-12-22T04:30:00.000Z")
        );
        let init = parse_stdout_line(fixture.lines().next().expect("l"));
        assert_eq!(
            init.provider_session_id.as_deref(),
            Some("4f0b5f3e-1c2d-4e5f-8a9b-0c1d2e3f4a5b")
        );
        assert_eq!(init.model_name.as_deref(), Some("gemini-2.5-pro"));
        let result = parse_stdout_line(fixture.lines().last().expect("l"));
        assert_eq!(
            result.final_result.as_ref().map(|f| f.is_error),
            Some(false)
        );
        assert_eq!(events[9].payload["raw"]["note"], "from a newer Gemini CLI");
    }
}
