//! Finding and probing the `claude` executable.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::domain::entities::Availability;
use crate::infrastructure::process::run_with_timeout;
use crate::providers::{Capabilities, ProbeResult, Support};

const PROBE_TIMEOUT: Duration = Duration::from_secs(15);

/// Flags AAOP looks for in `claude --help`. A flag that is not listed is treated as unsupported.
pub const KNOWN_FLAGS: &[&str] = &[
    "--print",
    "--output-format",
    "--verbose",
    "--session-id",
    "--resume",
    "--fork-session",
    "--permission-mode",
    "--permission-prompts",
    "--allowedTools",
    "--disallowedTools",
    "--mcp-config",
    "--append-system-prompt",
    "--settings",
];

/// Flags a managed launch needs (TDS §7.5).
pub const REQUIRED_FLAGS: &[&str] = &[
    "--print",
    "--output-format",
    "--verbose",
    "--session-id",
    "--permission-mode",
];

/// Where to look for `claude`. A GUI app does not inherit the terminal's PATH, so common install
/// locations come first, then the inherited PATH. Paths are not canonicalized: the stable
/// launcher path survives CLI updates.
pub fn candidate_paths() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(Path::new(&home).join(".local/bin"));
        dirs.push(Path::new(&home).join(".claude/local"));
    }
    dirs.push(PathBuf::from("/opt/homebrew/bin"));
    dirs.push(PathBuf::from("/usr/local/bin"));
    if let Some(path) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    let mut seen = std::collections::HashSet::new();
    dirs.into_iter()
        .map(|d| d.join("claude"))
        .filter(|p| p.is_file())
        .filter(|p| seen.insert(p.canonicalize().unwrap_or_else(|_| p.clone())))
        .collect()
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
    let version_out = match run_with_timeout(executable, &["--version"], PROBE_TIMEOUT) {
        Ok(out) if out.success => out.stdout,
        Ok(out) => {
            return unavailable(
                Availability::Invalid,
                format!("`--version` failed (exit {:?})", out.exit_code),
            );
        }
        Err(e) => return unavailable(Availability::Invalid, format!("`--version` failed: {e}")),
    };
    let help = match run_with_timeout(executable, &["--help"], PROBE_TIMEOUT) {
        Ok(out) if out.success => out.stdout,
        Ok(out) => {
            return unavailable(
                Availability::Invalid,
                format!("`--help` failed (exit {:?})", out.exit_code),
            );
        }
        Err(e) => return unavailable(Availability::Invalid, format!("`--help` failed: {e}")),
    };
    let version = parse_version(&version_out);
    let flags = parse_flags(&help);
    let missing: Vec<&str> = REQUIRED_FLAGS
        .iter()
        .copied()
        .filter(|f| !flags.get(*f).copied().unwrap_or(false))
        .collect();
    let launchable = missing.is_empty();
    ProbeResult {
        capabilities: Capabilities {
            approval_events: if launchable && bridge_supported_by(&flags, version.as_deref()) {
                Support::Supported
            } else {
                Support::Unsupported
            },
            resume_session: if launchable && resume_supported_by(&flags, version.as_deref()) {
                Support::Supported
            } else {
                Support::Unsupported
            },
            observe_external_sessions: if launchable && hooks_supported_by(version.as_deref()) {
                Support::Supported
            } else {
                Support::Unsupported
            },
            ..capabilities(launchable)
        },
        availability: if launchable {
            Availability::Available
        } else {
            Availability::Invalid
        },
        problem: (!launchable).then(|| format!("missing flags: {}", missing.join(", "))),
        version,
        flags,
    }
}

/// `2.1.353 (Claude Code)` -> `2.1.353`.
fn parse_version(output: &str) -> Option<String> {
    output
        .split_whitespace()
        .next()
        .filter(|v| v.chars().next().is_some_and(|c| c.is_ascii_digit()))
        .map(str::to_owned)
}

fn parse_flags(help: &str) -> BTreeMap<String, bool> {
    KNOWN_FLAGS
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

/// The prompt-tool contract was verified on Claude Code 2.1.353 (provider notes).
pub const BRIDGE_MIN_VERSION: (u32, u32, u32) = (2, 1, 353);
/// `-p --resume <id> --fork-session --session-id <new>` verified on this version (Milestone 7
/// spike): the fork gets the new id and keeps the conversation.
pub const RESUME_MIN_VERSION: (u32, u32, u32) = (2, 1, 354);

pub fn resume_supported_by(flags: &BTreeMap<String, bool>, version: Option<&str>) -> bool {
    ["--resume", "--fork-session"]
        .iter()
        .all(|f| flags.get(*f).copied().unwrap_or(false))
        && semver(version).is_some_and(|v| v >= RESUME_MIN_VERSION)
}

/// Observer hooks (exec form `args`, `async`) verified on this version (Milestone 6 spike).
pub const HOOKS_MIN_VERSION: (u32, u32, u32) = (2, 1, 353);

fn semver(version: Option<&str>) -> Option<(u32, u32, u32)> {
    let mut parts = version?.split('.').map(|p| p.parse::<u32>().ok());
    Some((parts.next()??, parts.next()??, parts.next()??))
}

/// Observer hooks need a version whose hook settings format AAOP has verified.
pub fn hooks_supported_by(version: Option<&str>) -> bool {
    semver(version).is_some_and(|v| v >= HOOKS_MIN_VERSION)
}

/// The permission bridge needs `--permission-prompts` and `--mcp-config` (listed in `--help`;
/// `--permission-prompt-tool` is documented but unlisted) and a verified version.
pub fn bridge_supported_by(flags: &BTreeMap<String, bool>, version: Option<&str>) -> bool {
    let listed = ["--permission-prompts", "--mcp-config"]
        .iter()
        .all(|f| flags.get(*f).copied().unwrap_or(false));
    listed && semver(version).is_some_and(|v| v >= BRIDGE_MIN_VERSION)
}

/// What AAOP can do with this installation. Resume is not implemented yet, so it is reported
/// unsupported rather than promised; approval events depend on the bridge check above.
fn capabilities(launchable: bool) -> Capabilities {
    if !launchable {
        return Capabilities::none();
    }
    Capabilities {
        launch: Support::Supported,
        stream_events: Support::Supported,
        resume_session: Support::Unsupported,
        list_sessions: Support::Unsupported,
        send_message_to_running_session: Support::Unsupported,
        interrupt_managed_process: Support::Supported,
        stop_external_session: Support::Unsupported,
        observe_external_sessions: Support::Unsupported,
        approval_events: Support::Unsupported,
        tool_events: Support::Partial,
        usage_metrics: Support::Supported,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HELP: &str = "Usage: claude [options] [command] [prompt]

Options:
  -p, --print                       Print response and exit
  --output-format <format>          Output format
  --verbose                         Override verbose mode
  --session-id <uuid>               Use a specific session ID
  -r, --resume [value]              Resume a conversation
  --permission-mode <mode>          Permission mode
  --permission-prompts <mode>       host | none
  --allowedTools, --allowed-tools <tools...>
  --mcp-config <configs...>
";

    #[test]
    fn flags_are_read_from_help() {
        let flags = parse_flags(HELP);
        assert!(flags["--print"]);
        assert!(flags["--session-id"]);
        assert!(flags["--allowedTools"]);
        assert!(flags["--resume"]);
        assert!(!flags["--disallowedTools"], "not in help => unsupported");
        // A prefix of another flag must not count.
        assert!(!parse_flags("--verbose-mode")["--verbose"]);
    }

    #[test]
    fn version_is_the_leading_number() {
        assert_eq!(
            parse_version("2.1.353 (Claude Code)\n").as_deref(),
            Some("2.1.353")
        );
        assert_eq!(parse_version("error: nope"), None);
    }

    #[test]
    fn bridge_needs_the_flags_and_a_verified_version() {
        let flags = parse_flags(HELP);
        assert!(bridge_supported_by(&flags, Some("2.1.353")));
        assert!(bridge_supported_by(&flags, Some("2.2.0")));
        assert!(!bridge_supported_by(&flags, Some("2.1.259")));
        assert!(!bridge_supported_by(&flags, None));
        let mut no_mcp = flags.clone();
        no_mcp.insert("--mcp-config".into(), false);
        assert!(!bridge_supported_by(&no_mcp, Some("2.1.353")));
    }

    #[test]
    fn missing_executable_is_reported() {
        let result = probe(Path::new("/definitely/not/claude"));
        assert_eq!(result.availability, Availability::Missing);
        assert_eq!(result.capabilities, Capabilities::none());
    }

    #[test]
    fn unlaunchable_install_has_no_capabilities() {
        assert_eq!(capabilities(false), Capabilities::none());
        assert!(capabilities(true).interrupt_managed_process.is_supported());
        assert!(!capabilities(true).resume_session.is_supported());
    }
}
