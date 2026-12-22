//! Helpers shared by provider adapters: finding executables and probing them.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::infrastructure::process::{CommandSpec, run_command};
use crate::providers::{ParsedEvent, ParsedLine};

pub const PROBE_TIMEOUT: Duration = Duration::from_secs(20);

/// Directories where CLIs are commonly installed. A GUI app does not inherit the terminal's
/// PATH, so these come first, then the inherited PATH. npm globals under nvm are included
/// (newest Node first).
pub fn install_dirs(extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    if let Some(home) = &home {
        dirs.push(home.join(".local/bin"));
    }
    dirs.extend(extra.iter().cloned());
    dirs.push(PathBuf::from("/opt/homebrew/bin"));
    dirs.push(PathBuf::from("/usr/local/bin"));
    if let Some(home) = &home
        && let Ok(entries) = std::fs::read_dir(home.join(".nvm/versions/node"))
    {
        let mut versions: Vec<PathBuf> = entries.flatten().map(|e| e.path().join("bin")).collect();
        versions.sort();
        versions.reverse();
        dirs.extend(versions);
    }
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    dirs
}

/// Existing files named `name` in the install directories, without duplicates. Paths are not
/// canonicalized: the stable launcher path survives CLI updates.
pub fn candidate_paths(name: &str, extra: &[PathBuf]) -> Vec<PathBuf> {
    let mut seen = std::collections::HashSet::new();
    install_dirs(extra)
        .into_iter()
        .map(|d| d.join(name))
        .filter(|p| p.is_file())
        .filter(|p| seen.insert(p.canonicalize().unwrap_or_else(|_| p.clone())))
        .collect()
}

/// PATH for running `executable`: its own folder first (an npm-installed CLI is a Node script
/// whose `node` sits next to it under nvm), then the usual install locations.
pub fn path_for(executable: &Path) -> OsString {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(parent) = executable.parent() {
        dirs.push(parent.to_path_buf());
    }
    if let Ok(real) = executable.canonicalize()
        && let Some(parent) = real.parent()
    {
        dirs.push(parent.to_path_buf());
    }
    for d in install_dirs(&[])
        .into_iter()
        .chain(["/usr/bin", "/bin", "/usr/sbin", "/sbin"].map(PathBuf::from))
    {
        if !dirs.contains(&d) {
            dirs.push(d);
        }
    }
    std::env::join_paths(dirs).unwrap_or_default()
}

/// Runs a short probe (`--version`, `--help`) with the executable's PATH. stdout only.
pub fn probe_output(
    executable: &Path,
    args: &[&str],
) -> Result<(bool, Option<i32>, String), String> {
    let args: Vec<OsString> = args.iter().map(OsString::from).collect();
    let path = path_for(executable);
    let out = run_command(&CommandSpec {
        executable,
        args: &args,
        cwd: None,
        env_overrides: &[("PATH".into(), path)],
        timeout: PROBE_TIMEOUT,
        capture_stderr: false,
    })
    .map_err(|e| e.to_string())?;
    if out.timed_out {
        return Err(format!(
            "did not answer within {}s",
            PROBE_TIMEOUT.as_secs()
        ));
    }
    Ok((out.success, out.exit_code, out.stdout))
}

/// The first `x.y.z` in the output.
pub fn first_semver(output: &str) -> Option<String> {
    output
        .split(|c: char| c.is_whitespace() || c == ',' || c == '(' || c == ')')
        .map(|t| t.trim_start_matches('v'))
        .find(|t| {
            let parts: Vec<&str> = t.split('.').collect();
            parts.len() >= 3
                && parts
                    .iter()
                    .take(3)
                    .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        })
        .map(str::to_owned)
}

pub fn semver(version: Option<&str>) -> Option<(u32, u32, u32)> {
    let mut parts = version?.split('.').map(|p| p.parse::<u32>().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

/// Which of `known` flags appear in `--help` output.
pub fn listed_flags(help: &str, known: &[&str]) -> BTreeMap<String, bool> {
    known
        .iter()
        .map(|flag| {
            let listed = help
                .split(|c: char| c.is_whitespace() || c == ',')
                .any(|token| {
                    token == *flag
                        || token
                            .strip_prefix(flag)
                            .is_some_and(|rest| rest.starts_with('='))
                });
            ((*flag).to_owned(), listed)
        })
        .collect()
}

// --- Parsing helpers for JSONL providers ---

pub const SUMMARY_CHARS: usize = 200;
pub const TEXT_CHARS: usize = 4_000;

pub fn truncate(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let cut: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{cut}…")
    } else {
        cut
    }
}

pub fn bounded_json(value: &Value) -> Value {
    let text = value.to_string();
    if text.len() <= TEXT_CHARS {
        value.clone()
    } else {
        json!({ "truncated": true, "excerpt": truncate(&text, TEXT_CHARS) })
    }
}

pub fn str_at<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// One event; `provider_event_type` is always recorded in the payload.
pub fn event(provider_type: &str, event_type: &str, summary: &str, payload: Value) -> ParsedEvent {
    let mut map = match payload {
        Value::Object(map) => map,
        other => {
            let mut m = Map::new();
            m.insert("value".into(), other);
            m
        }
    };
    map.insert(
        "provider_event_type".into(),
        Value::String(provider_type.to_owned()),
    );
    ParsedEvent {
        event_type: event_type.to_owned(),
        summary: truncate(summary, SUMMARY_CHARS),
        payload: Value::Object(map),
        occurred_at: None,
        provider_event_id: None,
    }
}

pub fn single(event: ParsedEvent) -> ParsedLine {
    ParsedLine {
        events: vec![event],
        ..ParsedLine::default()
    }
}

/// A line that is not a JSON object: kept as a warning with an excerpt.
pub fn unparseable(line: &str) -> ParsedLine {
    single(event(
        "",
        "provider.warning",
        "Unparseable output line",
        json!({ "reason": "invalid_json", "excerpt": truncate(line, SUMMARY_CHARS) }),
    ))
}

/// An event type the adapter does not know: kept whole (bounded) for later versions.
pub fn unknown(provider_type: &str, value: &Value) -> ParsedLine {
    single(event(
        provider_type,
        "unknown.provider_event",
        &format!("Unrecognized event: {provider_type}"),
        json!({ "raw": bounded_json(value) }),
    ))
}

/// A stderr line, kept as a warning.
pub fn stderr_event(line: &str) -> Option<ParsedEvent> {
    let line = line.trim();
    (!line.is_empty()).then(|| {
        event(
            "stderr",
            "provider.stderr",
            line,
            json!({ "text": truncate(line, TEXT_CHARS) }),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_and_flags_are_read_from_help_output() {
        assert_eq!(
            first_semver("codex-cli 0.179.0").as_deref(),
            Some("0.179.0")
        );
        assert_eq!(first_semver("0.74.1\n").as_deref(), Some("0.74.1"));
        assert_eq!(
            first_semver("2.1.354 (Claude Code)").as_deref(),
            Some("2.1.354")
        );
        assert_eq!(first_semver("no version"), None);
        let flags = listed_flags(
            "  -C, --cd <DIR>\n      --json\n",
            &["--json", "--cd", "--sandbox"],
        );
        assert!(flags["--json"]);
        assert!(flags["--cd"]);
        assert!(!flags["--sandbox"]);
    }

    #[test]
    fn the_cli_folder_comes_first_on_path() {
        let path = path_for(Path::new("/opt/tools/bin/codex"));
        let first = std::env::split_paths(&path).next().expect("dir");
        assert_eq!(first, PathBuf::from("/opt/tools/bin"));
    }
}
