//! Argument vector for a managed `claude -p` run (TDS §7.5). Never a shell string.

use std::collections::BTreeMap;
use std::ffi::OsString;

use crate::error::{AppError, AppResult};
use crate::providers::LaunchRequest;

/// Used when the task does not choose a mode: no prompts, and any tool that needs permission
/// and is not on the allow list is denied.
pub const DEFAULT_PERMISSION_MODE: &str = "dontAsk";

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
    let mode = policy.mode.as_deref().unwrap_or(DEFAULT_PERMISSION_MODE);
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
    if has("--permission-prompts") {
        args.extend(["--permission-prompts".into(), "none".into()]);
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
            },
            &flags,
        )
        .expect_err("missing flag");
        assert!(err.to_string().contains("--session-id"));
    }
}
