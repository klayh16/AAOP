//! Argument vector for a managed `claude -p` run (TDS §7.5). Never a shell string.

use std::collections::BTreeMap;
use std::ffi::OsString;

use crate::error::{AppError, AppResult};
use crate::providers::LaunchRequest;

/// Used when the task does not choose a mode: no prompts, and any tool that needs permission
/// and is not on the allow list is denied.
pub const DEFAULT_PERMISSION_MODE: &str = "dontAsk";
/// With the permission bridge: ask (through AAOP) for anything the allow list does not cover.
pub const BRIDGE_PERMISSION_MODE: &str = "manual";

/// Modes AAOP accepts in Milestone 2. `bypassPermissions` needs an explicit per-task choice with
/// a warning (TDS §7.5), which has no UI yet, so it is refused.
const ALLOWED_MODES: &[&str] = &["dontAsk", "acceptEdits", "manual", "plan", "auto"];

pub fn build_args(
    request: &LaunchRequest<'_>,
    flags: &BTreeMap<String, bool>,
) -> AppResult<Vec<OsString>> {
    let has = |flag: &str| flags.get(flag).copied().unwrap_or(false);
    for flag in super::probe::REQUIRED_FLAGS {
        if !has(flag) {
            return Err(AppError::InvalidInput(format!(
                "this Claude Code version does not list {flag}; probe it again or update it"
            )));
        }
    }

    let prompt = request.prompt.trim();
    if prompt.is_empty() {
        return Err(AppError::InvalidInput("the prompt is empty".into()));
    }
    // A leading dash would be read as an option, not as the prompt.
    if prompt.starts_with('-') {
        return Err(AppError::InvalidInput(
            "the prompt cannot start with '-'".into(),
        ));
    }

    let policy = request.permission_policy;
    // With the bridge, anything not allowed is asked in AAOP; without it, it is denied.
    let default_mode = if request.bridge_mcp_config.is_some() {
        BRIDGE_PERMISSION_MODE
    } else {
        DEFAULT_PERMISSION_MODE
    };
    let mode = policy.mode.as_deref().unwrap_or(default_mode);
    if !ALLOWED_MODES.contains(&mode) {
        return Err(AppError::InvalidInput(format!(
            "permission mode {mode:?} is not allowed for managed sessions"
        )));
    }

    let mut args: Vec<OsString> = vec![
        "-p".into(),
        prompt.into(),
        "--output-format".into(),
        "stream-json".into(),
        "--verbose".into(),
        "--session-id".into(),
        request.provider_session_id.into(),
        "--permission-mode".into(),
        mode.into(),
    ];
    // Static permissions only in Milestone 2: no prompts at all (the bridge comes in M4).
    match request.bridge_mcp_config {
        // Permission bridge (ADR-014): prompts go to the AAOP helper.
        Some(config) => {
            for flag in ["--permission-prompts", "--mcp-config"] {
                if !has(flag) {
                    return Err(AppError::InvalidInput(format!(
                        "the permission bridge needs {flag}, which this Claude Code version does not list"
                    )));
                }
            }
            args.extend([
                "--permission-prompts".into(),
                "host".into(),
                "--permission-prompt-tool".into(),
                super::permission_mcp::PROMPT_TOOL.into(),
                "--mcp-config".into(),
                config.as_os_str().to_owned(),
            ]);
        }
        // Static permissions: no prompts at all.
        None if has("--permission-prompts") => {
            args.extend(["--permission-prompts".into(), "none".into()]);
        }
        None => {}
    }
    for (flag, tools) in [
        ("--allowedTools", &policy.allowed_tools),
        ("--disallowedTools", &policy.disallowed_tools),
    ] {
        let tools: Vec<&String> = tools.iter().filter(|t| !t.trim().is_empty()).collect();
        if tools.is_empty() {
            continue;
        }
        if !has(flag) {
            return Err(AppError::InvalidInput(format!(
                "this Claude Code version does not list {flag}"
            )));
        }
        args.push(flag.into());
        args.extend(tools.into_iter().map(OsString::from));
    }
    if let Some(previous) = request.resume_provider_session {
        for flag in ["--resume", "--fork-session"] {
            if !has(flag) {
                return Err(AppError::InvalidInput(format!(
                    "resuming needs {flag}, which this Claude Code version does not list"
                )));
            }
        }
        // `--session-id` above names the fork; the conversation comes from `previous`.
        args.extend(["--resume".into(), previous.into(), "--fork-session".into()]);
    }
    // Advice only; an older CLI without the flag simply runs without it.
    if let Some(note) = request
        .append_system_prompt
        .filter(|n| !n.trim().is_empty())
        && has("--append-system-prompt")
    {
        args.extend(["--append-system-prompt".into(), note.into()]);
    }
    // The shell sandbox (ADR-027). Without the flag the session must not claim a sandbox,
    // so the caller checks support before asking for it.
    if let Some(settings) = request.settings_file {
        if !has("--settings") {
            return Err(AppError::InvalidInput(
                "the sandboxed shell needs --settings, which this Claude Code version does not list"
                    .into(),
            ));
        }
        args.extend(["--settings".into(), settings.as_os_str().to_owned()]);
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::task::PermissionPolicy;

    fn all_flags() -> BTreeMap<String, bool> {
        super::super::probe::KNOWN_FLAGS
            .iter()
            .map(|f| ((*f).to_owned(), true))
            .collect()
    }

    fn args(policy: &PermissionPolicy, prompt: &str) -> AppResult<Vec<String>> {
        build_args(
            &LaunchRequest {
                provider_session_id: "11111111-2222-4333-8444-555555555555",
                prompt,
                permission_policy: policy,
                bridge_mcp_config: None,
                resume_provider_session: None,
                append_system_prompt: None,
                settings_file: None,
            },
            &all_flags(),
        )
        .map(|a| {
            a.into_iter()
                .map(|s| s.into_string().expect("utf8"))
                .collect()
        })
    }

    #[test]
    fn guidance_is_appended_only_when_the_cli_lists_the_flag() {
        let policy = PermissionPolicy::default();
        let request = |note| LaunchRequest {
            provider_session_id: "11111111-2222-4333-8444-555555555555",
            prompt: "Fix it",
            permission_policy: &policy,
            bridge_mcp_config: None,
            resume_provider_session: None,
            append_system_prompt: note,
            settings_file: None,
        };
        let with = build_args(
            &request(Some(super::super::guidance::GUIDANCE)),
            &all_flags(),
        )
        .expect("args");
        let at = with
            .iter()
            .position(|a| a == "--append-system-prompt")
            .expect("flag");
        assert_eq!(
            with[at + 1].to_str(),
            Some(super::super::guidance::GUIDANCE)
        );
        let mut older = all_flags();
        older.insert("--append-system-prompt".into(), false);
        let without = build_args(&request(Some("note")), &older).expect("args");
        assert!(!without.iter().any(|a| a == "--append-system-prompt"));
        let none = build_args(&request(None), &all_flags()).expect("args");
        assert!(!none.iter().any(|a| a == "--append-system-prompt"));
    }

    #[test]
    fn the_sandbox_settings_file_is_passed_only_when_listed() {
        let policy = PermissionPolicy::default();
        let file = std::path::Path::new("/data/sessions/s1/settings.json");
        let request = LaunchRequest {
            provider_session_id: "11111111-2222-4333-8444-555555555555",
            prompt: "Fix it",
            permission_policy: &policy,
            bridge_mcp_config: None,
            resume_provider_session: None,
            append_system_prompt: None,
            settings_file: Some(file),
        };
        let args = build_args(&request, &all_flags()).expect("args");
        let at = args.iter().position(|a| a == "--settings").expect("flag");
        assert_eq!(args[at + 1].to_str(), file.to_str());
        let mut older = all_flags();
        older.insert("--settings".into(), false);
        assert!(
            build_args(&request, &older).is_err(),
            "never claims a sandbox it cannot set"
        );
    }

    #[test]
    fn default_launch_is_headless_stream_json_without_prompts() {
        let a = args(&PermissionPolicy::default(), "Fix the login test").expect("args");
        assert_eq!(
            a,
            [
                "-p",
                "Fix the login test",
                "--output-format",
                "stream-json",
                "--verbose",
                "--session-id",
                "11111111-2222-4333-8444-555555555555",
                "--permission-mode",
                "dontAsk",
                "--permission-prompts",
                "none",
            ]
        );
    }

    #[test]
    fn bridge_launch_asks_through_aaop() {
        let config = std::path::Path::new("/tmp/s/mcp.json");
        let a: Vec<String> = build_args(
            &LaunchRequest {
                provider_session_id: "id",
                prompt: "go",
                permission_policy: &PermissionPolicy::default(),
                bridge_mcp_config: Some(config),
                resume_provider_session: None,
                append_system_prompt: None,
                settings_file: None,
            },
            &all_flags(),
        )
        .expect("args")
        .into_iter()
        .map(|s| s.into_string().expect("utf8"))
        .collect();
        let tail: Vec<&str> = a.iter().skip(7).map(String::as_str).collect();
        assert_eq!(
            tail,
            [
                "--permission-mode",
                "manual",
                "--permission-prompts",
                "host",
                "--permission-prompt-tool",
                "mcp__aaop__approve",
                "--mcp-config",
                "/tmp/s/mcp.json",
            ]
        );
        let mut old = all_flags();
        old.insert("--mcp-config".into(), false);
        assert!(
            build_args(
                &LaunchRequest {
                    provider_session_id: "id",
                    prompt: "go",
                    permission_policy: &PermissionPolicy::default(),
                    bridge_mcp_config: Some(config),
                    resume_provider_session: None,
                    append_system_prompt: None,
                    settings_file: None,
                },
                &old,
            )
            .is_err()
        );
    }

    #[test]
    fn prompt_is_one_argument_even_with_shell_characters() {
        let a = args(&PermissionPolicy::default(), "echo hi; rm -rf / && $(x)").expect("args");
        assert_eq!(a[1], "echo hi; rm -rf / && $(x)");
    }

    #[test]
    fn tool_lists_are_passed_as_separate_arguments() {
        let policy = PermissionPolicy {
            allowed_tools: vec!["Read".into(), "Bash(git status:*)".into(), " ".into()],
            disallowed_tools: vec!["WebFetch".into()],
            ..PermissionPolicy::default()
        };
        let a = args(&policy, "go").expect("args");
        let tail = &a[a.len() - 5..];
        assert_eq!(
            tail,
            [
                "--allowedTools",
                "Read",
                "Bash(git status:*)",
                "--disallowedTools",
                "WebFetch"
            ]
        );
    }

    #[test]
    fn bypass_permissions_and_unknown_modes_are_refused() {
        for mode in ["bypassPermissions", "yolo"] {
            let policy = PermissionPolicy {
                mode: Some(mode.into()),
                ..PermissionPolicy::default()
            };
            assert_eq!(args(&policy, "go").expect_err(mode).code(), "invalid_input");
        }
    }

    #[test]
    fn empty_or_dash_prompts_are_refused() {
        for prompt in ["", "   ", "--help"] {
            assert!(
                args(&PermissionPolicy::default(), prompt).is_err(),
                "{prompt:?}"
            );
        }
    }

    #[test]
    fn missing_required_flag_is_refused() {
        let mut flags = all_flags();
        flags.insert("--session-id".into(), false);
        let err = build_args(
            &LaunchRequest {
                provider_session_id: "x",
                prompt: "go",
                permission_policy: &PermissionPolicy::default(),
                bridge_mcp_config: None,
                resume_provider_session: None,
                append_system_prompt: None,
                settings_file: None,
            },
            &flags,
        )
        .expect_err("missing flag");
        assert!(err.to_string().contains("--session-id"));
    }

    #[test]
    fn resume_forks_the_previous_conversation_under_the_new_id() {
        let policy = PermissionPolicy::default();
        let out: Vec<String> = build_args(
            &LaunchRequest {
                provider_session_id: "new-id",
                prompt: "continue",
                permission_policy: &policy,
                bridge_mcp_config: None,
                resume_provider_session: Some("old-id"),
                append_system_prompt: None,
                settings_file: None,
            },
            &all_flags(),
        )
        .expect("args")
        .into_iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
        let at = out.iter().position(|a| a == "--resume").expect("--resume");
        assert_eq!(&out[at..at + 3], ["--resume", "old-id", "--fork-session"]);
        let sid = out
            .iter()
            .position(|a| a == "--session-id")
            .expect("--session-id");
        assert_eq!(out[sid + 1], "new-id");
        let mut missing = all_flags();
        missing.remove("--fork-session");
        assert!(
            build_args(
                &LaunchRequest {
                    provider_session_id: "n",
                    prompt: "c",
                    permission_policy: &policy,
                    bridge_mcp_config: None,
                    resume_provider_session: Some("o"),
                    append_system_prompt: None,
                    settings_file: None,
                },
                &missing,
            )
            .is_err()
        );
    }
}
