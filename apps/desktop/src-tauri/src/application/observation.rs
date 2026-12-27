//! Claude Code external observation (TDS §7.5, §1.5, §6.2): installs observer hooks with the
//! user's consent, receives hook events from the helper and records them.
//!
//! Observation is not control. A session first seen through hooks is `observed` /
//! `observe_only`: AAOP shows it but never offers to stop, resume or steer it. Hook events from a
//! session AAOP launched itself are attached to that managed session and never change its state.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::application::sessions::EventSink;
use crate::domain::entities::{EventSource, NewAgentEvent, Project};
use crate::domain::new_id;
use crate::domain::session::{
    AgentSession, ControlMode, NewSession, Provider, SessionOrigin, SessionStatus,
};
use crate::domain::task::PermissionBridge;
use crate::error::{AppError, AppResult};
use crate::infrastructure::claude_settings::{self, InstallState};
use crate::infrastructure::database::ingest::{IngestBatch, SessionProjection, ingest_batch};
use crate::infrastructure::database::{Db, events, projects, providers, sessions};
use crate::infrastructure::git;
use crate::infrastructure::ipc::{Observation, ObservationHandler};
use crate::providers::claude_code::{hook_helper, hooks_supported_by};

/// A `running` observed session silent this long in the middle of a turn becomes `unknown`.
pub const SILENCE_MID_TURN: Duration = Duration::from_secs(10 * 60);
/// Token bucket per provider session.
const RATE_PER_SECOND: f64 = 20.0;
const BURST: f64 = 200.0;
const DROP_WARNING_EVERY: Duration = Duration::from_secs(60);

#[derive(Debug, Default)]
struct Counters {
    received: AtomicU64,
    rate_limited: AtomicU64,
    outside_projects: AtomicU64,
    rejected: AtomicU64,
    invalid: AtomicU64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ObservationDiagnostics {
    pub received: u64,
    pub rate_limited: u64,
    pub outside_projects: u64,
    pub rejected: u64,
    pub invalid: u64,
}

struct Bucket {
    tokens: f64,
    at: Instant,
    dropped: u64,
    warned_at: Option<Instant>,
}

impl Bucket {
    fn take(&mut self, now: Instant) -> bool {
        let elapsed = now.duration_since(self.at).as_secs_f64();
        self.tokens = (self.tokens + elapsed * RATE_PER_SECOND).min(BURST);
        self.at = now;
        if self.tokens >= 1.0 {
            self.tokens -= 1.0;
            true
        } else {
            false
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationAction {
    Install,
    Uninstall,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IntegrationState {
    NotInstalled,
    Installed,
    NeedsRepair,
    Unsupported,
    SettingsInvalid,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrationStatus {
    pub state: IntegrationState,
    pub settings_path: String,
    /// Why the state is unsupported or the file cannot be changed.
    pub problem: Option<String>,
    pub git_ignored: Option<bool>,
}

/// Exactly what applying an action would change.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrationPreview {
    pub action: IntegrationAction,
    pub settings_path: String,
    /// `None` when the file does not exist (before) or would be removed (after).
    pub before: Option<String>,
    pub after: Option<String>,
    pub before_hash: String,
    /// The line added to `.git/info/exclude`, with that file's path, when the settings file is
    /// not ignored by Git yet.
    pub exclude_path: Option<String>,
    pub exclude_line: Option<String>,
    pub changes: bool,
}

pub struct ObservationService {
    db: Db,
    sink: Arc<dyn EventSink>,
    socket: PathBuf,
    executable: PathBuf,
    buckets: Mutex<HashMap<String, Bucket>>,
    /// Last finished `prompt_id` per provider session. Async hooks run concurrently, so a tool
    /// event of a finished turn can arrive after its `Stop`; it must not reopen the turn.
    finished_turns: Mutex<HashMap<String, String>>,
    counters: Counters,
}

/// Normalized meaning of one hook event.
struct Normalized {
    event_type: &'static str,
    summary: String,
    /// Target state for an observed session.
    target: Option<SessionStatus>,
    key_part: String,
}

fn text(payload: &Value, key: &str) -> Option<String> {
    payload.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn short(s: &str, max: usize) -> String {
    let line = s.lines().next().unwrap_or("").trim();
    if line.chars().count() > max {
        format!("{}…", line.chars().take(max).collect::<String>())
    } else {
        line.to_owned()
    }
}

fn tool_target(payload: &Value) -> String {
    let input = payload.get("tool_input");
    let detail = [
        "file_path",
        "command",
        "pattern",
        "url",
        "path",
        "description",
    ]
    .iter()
    .find_map(|k| input.and_then(|i| i.get(*k)).and_then(Value::as_str));
    match (text(payload, "tool_name"), detail) {
        (Some(tool), Some(d)) => format!("{tool}: {}", short(d, 120)),
        (Some(tool), None) => tool,
        _ => "tool".into(),
    }
}

fn digest(payload: &Value) -> String {
    use sha2::{Digest, Sha256};
    let bytes = serde_json::to_vec(payload).unwrap_or_default();
    crate::infrastructure::fingerprint::hex(&Sha256::digest(bytes))[..16].to_owned()
}

fn normalize(payload: &Value) -> Normalized {
    use SessionStatus as S;
    let event = text(payload, "hook_event_name").unwrap_or_default();
    let tool_use = text(payload, "tool_use_id");
    let key = |part: &str| tool_use.clone().unwrap_or_else(|| part.to_owned());
    let hash = digest(payload);
    match event.as_str() {
        "SessionStart" => Normalized {
            event_type: "session.started",
            summary: format!(
                "Session started ({})",
                text(payload, "source").unwrap_or_else(|| "startup".into())
            ),
            target: None,
            key_part: hash,
        },
        "UserPromptSubmit" => Normalized {
            event_type: "user.prompt",
            summary: format!(
                "Prompt: {}",
                short(&text(payload, "prompt").unwrap_or_default(), 160)
            ),
            target: Some(S::Running),
            key_part: text(payload, "prompt_id").unwrap_or(hash),
        },
        "PreToolUse" => Normalized {
            event_type: "tool.started",
            summary: tool_target(payload),
            target: Some(S::Running),
            key_part: key(&hash),
        },
        "PostToolUse" => Normalized {
            event_type: "tool.completed",
            summary: tool_target(payload),
            target: Some(S::Running),
            key_part: key(&hash),
        },
        "PostToolUseFailure" => Normalized {
            event_type: "tool.failed",
            summary: tool_target(payload),
            target: Some(S::Running),
            key_part: key(&hash),
        },
        "Notification" => Normalized {
            event_type: "provider.notification",
            summary: short(
                &text(payload, "message").unwrap_or_else(|| "Notification".into()),
                160,
            ),
            target: None,
            key_part: hash,
        },
        "SubagentStop" => Normalized {
            event_type: "subagent.finished",
            summary: "Subagent finished".into(),
            target: Some(S::Running),
            key_part: hash,
        },
        "Stop" => Normalized {
            event_type: "turn.finished",
            summary: match text(payload, "last_assistant_message") {
                Some(m) if !m.trim().is_empty() => format!("Turn finished: {}", short(&m, 160)),
                _ => "Turn finished".into(),
            },
            target: Some(S::Idle),
            key_part: hash,
        },
        "SessionEnd" => Normalized {
            event_type: "session.ended",
            summary: format!(
                "Session ended ({})",
                text(payload, "reason").unwrap_or_else(|| "other".into())
            ),
            target: Some(S::Completed),
            key_part: hash,
        },
        _ => Normalized {
            event_type: "unknown.provider_event",
            summary: format!("Hook event {event}"),
            target: None,
            key_part: hash,
        },
    }
}

/// The deepest project whose root contains `cwd`.
fn project_for(projects: &[Project], cwd: &Path) -> Option<Project> {
    let cwd = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    projects
        .iter()
        .filter(|p| cwd.starts_with(&p.root_path))
        .max_by_key(|p| p.root_path.len())
        .cloned()
}

fn find_by_provider_session(
    conn: &Connection,
    provider_session_id: &str,
) -> AppResult<Option<AgentSession>> {
    let id: Option<String> = conn
        .query_row(
            "SELECT id FROM agent_sessions WHERE provider = 'claude_code'
               AND provider_session_id = ?1
             ORDER BY origin = 'managed' DESC, created_at DESC LIMIT 1",
            [provider_session_id],
            |r| r.get(0),
        )
        .optional()?;
    id.map(|id| sessions::get(conn, &id)).transpose()
}

impl ObservationService {
    pub fn new(
        db: Db,
        sink: Arc<dyn EventSink>,
        socket: PathBuf,
        executable: PathBuf,
    ) -> Arc<Self> {
        Arc::new(Self {
            db,
            sink,
            socket,
            executable,
            buckets: Mutex::new(HashMap::new()),
            finished_turns: Mutex::new(HashMap::new()),
            counters: Counters::default(),
        })
    }

    pub fn diagnostics(&self) -> ObservationDiagnostics {
        let c = &self.counters;
        ObservationDiagnostics {
            received: c.received.load(Ordering::Relaxed),
            rate_limited: c.rate_limited.load(Ordering::Relaxed),
            outside_projects: c.outside_projects.load(Ordering::Relaxed),
            rejected: c.rejected.load(Ordering::Relaxed),
            invalid: c.invalid.load(Ordering::Relaxed),
        }
    }

    /// `Ok(None)` when the event passes; `Ok(Some(n))` when it is dropped and a warning for
    /// `n` dropped events is due.
    fn rate_limit(&self, key: &str, now: Instant) -> Result<(), Option<u64>> {
        let Ok(mut buckets) = self.buckets.lock() else {
            return Ok(());
        };
        let bucket = buckets.entry(key.to_owned()).or_insert(Bucket {
            tokens: BURST,
            at: now,
            dropped: 0,
            warned_at: None,
        });
        if bucket.take(now) {
            return Ok(());
        }
        bucket.dropped += 1;
        let due = bucket
            .warned_at
            .is_none_or(|t| now.duration_since(t) >= DROP_WARNING_EVERY);
        if due {
            bucket.warned_at = Some(now);
            let n = bucket.dropped;
            bucket.dropped = 0;
            Err(Some(n))
        } else {
            Err(None)
        }
    }

    /// Records one hook payload. Errors are reported to the caller; the helper never sees them.
    pub fn record(&self, payload: Value) -> AppResult<()> {
        self.counters.received.fetch_add(1, Ordering::Relaxed);
        let (Some(provider_session), Some(cwd)) =
            (text(&payload, "session_id"), text(&payload, "cwd"))
        else {
            self.counters.invalid.fetch_add(1, Ordering::Relaxed);
            return Ok(());
        };
        let dropped_warning = match self.rate_limit(&provider_session, Instant::now()) {
            Ok(()) => None,
            Err(warning) => {
                self.counters.rate_limited.fetch_add(1, Ordering::Relaxed);
                match warning {
                    Some(n) => Some(n),
                    None => return Ok(()),
                }
            }
        };
        let mut normalized = normalize(&payload);
        if let (Some(prompt), Ok(mut finished)) =
            (text(&payload, "prompt_id"), self.finished_turns.lock())
        {
            let event = text(&payload, "hook_event_name").unwrap_or_default();
            if event == "Stop" {
                finished.insert(provider_session.clone(), prompt);
            } else if finished.get(&provider_session) == Some(&prompt)
                && normalized.target == Some(SessionStatus::Running)
                && event != "UserPromptSubmit"
            {
                // Late event of a turn that already finished: record it, keep the state.
                normalized.target = None;
            }
        }
        let outcome = self.db.with(|conn| {
            let existing = find_by_provider_session(conn, &provider_session)?;
            let session = match existing {
                Some(s) => s,
                None => {
                    // A dropped event never creates a session.
                    if dropped_warning.is_some() {
                        return Ok(None);
                    }
                    let all = projects::list(conn, false)?;
                    let Some(project) = project_for(&all, Path::new(&cwd)) else {
                        self.counters
                            .outside_projects
                            .fetch_add(1, Ordering::Relaxed);
                        return Ok(None);
                    };
                    self.create_observed(conn, &project, &provider_session, &cwd, &payload)?
                }
            };
            // Named after its first prompt once one is seen (SessionStart arrives first).
            if session.origin == SessionOrigin::Observed
                && let Some(prompt) = text(&payload, "prompt").map(|p| short(&p, 80)).filter(|p| !p.is_empty())
            {
                conn.execute(
                    "UPDATE agent_sessions SET title = ?2 WHERE id = ?1 AND title LIKE 'Claude Code in %'",
                    params![session.id, prompt],
                )?;
            }
            let task_id = sessions::primary_task_id(conn, &session.id)?;
            let event = match dropped_warning {
                Some(n) => NewAgentEvent {
                    task_id: task_id.clone(),
                    provider: Provider::ClaudeCode,
                    provider_event_id: None,
                    event_type: "provider.warning".into(),
                    source: EventSource::App,
                    occurred_at: None,
                    summary: format!("{n} hook events dropped (rate limit)"),
                    payload: json!({ "dropped": n }),
                    raw_payload_ref: None,
                    dedupe_key: None,
                },
                None => NewAgentEvent {
                    task_id,
                    provider: Provider::ClaudeCode,
                    provider_event_id: text(&payload, "tool_use_id"),
                    event_type: normalized.event_type.into(),
                    source: EventSource::Hook,
                    occurred_at: text(&payload, "aaop_observed_at")
                        .or_else(|| Some(crate::domain::now_utc())),
                    summary: normalized.summary.clone(),
                    payload: payload.clone(),
                    raw_payload_ref: None,
                    dedupe_key: Some(format!(
                        "hook:{provider_session}:{}:{}",
                        text(&payload, "hook_event_name").unwrap_or_default(),
                        normalized.key_part
                    )),
                },
            };
            // Managed sessions are driven by their process and stdout, never by hooks.
            let observed = session.origin != SessionOrigin::Managed;
            let status = normalized
                .target
                .filter(|to| observed && dropped_warning.is_none() && *to != session.status)
                .filter(|to| session.status.can_transition_to(*to, session.origin));
            let last_seq = events::max_sequence_no(conn, &session.id)?;
            let outcome = ingest_batch(
                conn,
                &session.id,
                &IngestBatch {
                    events: vec![event],
                    offsets: None,
                    projection: SessionProjection {
                        status,
                        status_reason: status.map(|s| match s {
                            SessionStatus::Idle => {
                                "turn finished; waiting for the next prompt".into()
                            }
                            SessionStatus::Completed => "session ended".into(),
                            _ => "observed through hooks".into(),
                        }),
                        model_name: if observed {
                            text(&payload, "model")
                        } else {
                            None
                        },
                        ..SessionProjection::default()
                    },
                },
            )?;
            let new_events = events::list_for_session(conn, &session.id, last_seq, 10)?;
            Ok(Some((outcome.session, new_events)))
        })?;
        if let Some((session, new_events)) = outcome {
            self.sink.session_updated(&session);
            for e in &new_events {
                self.sink.agent_event(e);
            }
        }
        Ok(())
    }

    fn create_observed(
        &self,
        conn: &Connection,
        project: &Project,
        provider_session: &str,
        cwd: &str,
        payload: &Value,
    ) -> AppResult<AgentSession> {
        let installation = providers::list(conn)?
            .into_iter()
            .find(|i| i.provider == Provider::ClaudeCode);
        let title = text(payload, "prompt")
            .map(|p| short(&p, 80))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| format!("Claude Code in {}", project.name));
        let session = sessions::insert(
            conn,
            &NewSession {
                id: new_id(),
                provider_installation_id: installation.map(|i| i.id),
                provider: Provider::ClaudeCode,
                provider_session_id: Some(provider_session.to_owned()),
                project_id: Some(project.id.clone()),
                origin: SessionOrigin::Observed,
                control_mode: ControlMode::ObserveOnly,
                title: Some(title),
                executable_path_snapshot: None,
                working_directory: Some(cwd.to_owned()),
                permission_bridge: PermissionBridge::None,
                capabilities_snapshot: json!({ "observeOnly": true, "source": "hooks" }),
                stdout_log_path: None,
                stderr_log_path: None,
            },
        )?;
        if let Some(transcript) = text(payload, "transcript_path") {
            conn.execute(
                "UPDATE agent_sessions SET transcript_path = ?2 WHERE id = ?1",
                params![session.id, transcript],
            )?;
        }
        sessions::get(conn, &session.id)
    }

    /// Observed sessions silent in the middle of a turn become `unknown` (TDS §6.2). `idle`
    /// sessions are left alone however long they are quiet.
    pub fn mark_silent(&self) -> AppResult<usize> {
        let cutoff = chrono::Utc::now()
            - chrono::Duration::from_std(SILENCE_MID_TURN)
                .unwrap_or_else(|_| chrono::Duration::minutes(10));
        let cutoff = cutoff.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let changed = self.db.with(|conn| {
            let ids: Vec<String> = {
                let mut stmt = conn.prepare(
                    "SELECT id FROM agent_sessions WHERE origin = 'observed' AND status = 'running'
                       AND COALESCE(last_activity_at, created_at) < ?1",
                )?;
                let rows = stmt.query_map([&cutoff], |r| r.get(0))?;
                rows.collect::<Result<_, _>>()?
            };
            let mut out = Vec::new();
            for id in ids {
                let outcome = ingest_batch(
                    conn,
                    &id,
                    &IngestBatch {
                        events: vec![],
                        offsets: None,
                        projection: SessionProjection {
                            status: Some(SessionStatus::Unknown),
                            status_reason: Some(
                                "No hook events for 10 minutes in the middle of a turn; AAOP cannot see the process.".into(),
                            ),
                            ..SessionProjection::default()
                        },
                    },
                )?;
                out.push(outcome.session);
            }
            Ok(out)
        })?;
        for s in &changed {
            self.sink.session_updated(s);
        }
        Ok(changed.len())
    }

    // --- Integration (installing the hooks) ---

    fn expected_handler(&self) -> Value {
        claude_settings::handler(
            &self.executable.to_string_lossy(),
            &hook_helper::args_for(&self.socket),
        )
    }

    fn supported(&self) -> AppResult<Result<(), String>> {
        let installs = self.db.with(|c| providers::list(c))?;
        let claude = installs.iter().find(|i| i.provider == Provider::ClaudeCode);
        Ok(match claude {
            None => Err("Claude Code was not found on this computer.".into()),
            Some(i) if !hooks_supported_by(i.version.as_deref()) => Err(format!(
                "Claude Code {} is older than the version AAOP has verified hooks with (2.1.353).",
                i.version.as_deref().unwrap_or("of unknown version")
            )),
            Some(_) => Ok(()),
        })
    }

    fn root(&self, project_id: &str) -> AppResult<(Project, PathBuf)> {
        let project = self.db.with(|conn| projects::get(conn, project_id))?;
        let root = PathBuf::from(&project.root_path);
        Ok((project, root))
    }

    fn git_ignored(project: &Project, root: &Path) -> Option<bool> {
        if !project.is_git {
            return None;
        }
        git::is_ignored(root, claude_settings::SETTINGS_RELATIVE).ok()
    }

    pub fn status(&self, project_id: &str) -> AppResult<IntegrationStatus> {
        let (project, root) = self.root(project_id)?;
        let settings_path = claude_settings::path_in(&root)
            .to_string_lossy()
            .into_owned();
        let git_ignored = Self::git_ignored(&project, &root);
        let text = claude_settings::read(&root)?;
        let parsed = claude_settings::parse(text.as_deref());
        let (state, problem) = match (&parsed, self.supported()?) {
            (Err(e), _) => (IntegrationState::SettingsInvalid, Some(e.clone())),
            (Ok(v), support) => {
                match (claude_settings::state(v, &self.expected_handler()), support) {
                    (InstallState::Installed, _) => (IntegrationState::Installed, None),
                    (InstallState::NeedsRepair, _) => (IntegrationState::NeedsRepair, None),
                    (InstallState::NotInstalled, Err(reason)) => {
                        (IntegrationState::Unsupported, Some(reason))
                    }
                    (InstallState::NotInstalled, Ok(())) => (IntegrationState::NotInstalled, None),
                }
            }
        };
        Ok(IntegrationStatus {
            state,
            settings_path,
            problem,
            git_ignored,
        })
    }

    pub fn preview(
        &self,
        project_id: &str,
        action: IntegrationAction,
    ) -> AppResult<IntegrationPreview> {
        let (project, root) = self.root(project_id)?;
        let before = claude_settings::read(&root)?;
        let mut value = claude_settings::parse(before.as_deref()).map_err(|e| {
            AppError::InvalidInput(format!(
                "{} cannot be changed: {e}. Fix or remove it first.",
                claude_settings::SETTINGS_RELATIVE
            ))
        })?;
        let after = match action {
            IntegrationAction::Install => {
                if let Err(reason) = self.supported()? {
                    return Err(AppError::InvalidInput(reason));
                }
                claude_settings::install(&mut value, &self.expected_handler())?;
                Some(claude_settings::render(&value)?)
            }
            IntegrationAction::Uninstall => {
                if claude_settings::remove_ours(&mut value) {
                    if value.as_object().is_some_and(serde_json::Map::is_empty) {
                        None
                    } else {
                        Some(claude_settings::render(&value)?)
                    }
                } else {
                    before.clone()
                }
            }
        };
        let (exclude_path, exclude_line) = if action == IntegrationAction::Install
            && Self::git_ignored(&project, &root) == Some(false)
        {
            (
                git::exclude_file(&root)
                    .ok()
                    .map(|p| p.to_string_lossy().into_owned()),
                Some(claude_settings::EXCLUDE_LINE.to_owned()),
            )
        } else {
            (None, None)
        };
        Ok(IntegrationPreview {
            action,
            settings_path: claude_settings::path_in(&root)
                .to_string_lossy()
                .into_owned(),
            changes: after != before || exclude_line.is_some(),
            before_hash: claude_settings::hash(before.as_deref()),
            before,
            after,
            exclude_path,
            exclude_line,
        })
    }

    /// Applies what [`preview`](Self::preview) showed, only if the file has not changed since.
    pub fn apply(
        &self,
        project_id: &str,
        action: IntegrationAction,
        expected_before_hash: &str,
    ) -> AppResult<IntegrationStatus> {
        let preview = self.preview(project_id, action)?;
        if preview.before_hash != expected_before_hash {
            return Err(AppError::InvalidInput(format!(
                "{} changed since the preview. Review the change again.",
                claude_settings::SETTINGS_RELATIVE
            )));
        }
        let (_, root) = self.root(project_id)?;
        if preview.after != preview.before {
            claude_settings::write(&root, preview.after.as_deref())?;
        }
        if let (Some(path), Some(line)) = (&preview.exclude_path, &preview.exclude_line) {
            let path = PathBuf::from(path);
            let current = std::fs::read_to_string(&path).unwrap_or_default();
            if !current.lines().any(|l| l.trim() == line) {
                if let Some(dir) = path.parent() {
                    std::fs::create_dir_all(dir).map_err(|e| {
                        AppError::Internal(format!("create {}: {e}", dir.display()))
                    })?;
                }
                let sep = if current.is_empty() || current.ends_with('\n') {
                    ""
                } else {
                    "\n"
                };
                std::fs::write(&path, format!("{current}{sep}{line}\n"))
                    .map_err(|e| AppError::Internal(format!("write {}: {e}", path.display())))?;
            }
        }
        self.status(project_id)
    }
}

impl ObservationHandler for ObservationService {
    fn observe(&self, observation: Observation) {
        if let Err(e) = self.record(observation.payload) {
            eprintln!("AAOP: could not record a hook event: {e}");
        }
    }

    fn rejected(&self, _reason: &'static str) {
        self.counters.rejected.fetch_add(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hook_events_normalize_to_timeline_events() {
        let n = normalize(
            &json!({"hook_event_name": "PreToolUse", "tool_name": "Write",
            "tool_input": {"file_path": "/r/x.txt"}, "tool_use_id": "toolu_1"}),
        );
        assert_eq!(n.event_type, "tool.started");
        assert_eq!(n.summary, "Write: /r/x.txt");
        assert_eq!(n.key_part, "toolu_1");
        assert_eq!(
            normalize(&json!({"hook_event_name": "Stop"})).target,
            Some(SessionStatus::Idle)
        );
        assert_eq!(
            normalize(&json!({"hook_event_name": "SessionEnd", "reason": "other"})).summary,
            "Session ended (other)"
        );
        assert_eq!(
            normalize(&json!({"hook_event_name": "Odd"})).event_type,
            "unknown.provider_event"
        );
    }

    #[test]
    fn rate_limit_allows_a_burst_then_drops_and_warns_once_a_minute() {
        let mut b = Bucket {
            tokens: BURST,
            at: Instant::now(),
            dropped: 0,
            warned_at: None,
        };
        let now = b.at;
        let passed = (0..300).filter(|_| b.take(now)).count();
        assert_eq!(passed, BURST as usize);
        assert!(b.take(now + Duration::from_millis(100)), "refills at 20/s");
    }

    #[test]
    fn deepest_project_contains_the_cwd() {
        let p = |id: &str, root: &str| Project {
            id: id.into(),
            name: id.into(),
            root_path: root.into(),
            display_path: root.into(),
            is_git: true,
            git_remote_url: None,
            default_branch: None,
            created_at: String::new(),
            updated_at: String::new(),
            archived_at: None,
            pinned_at: None,
            last_activity_at: None,
        };
        let all = [
            p("outer", "/nonexistent/work"),
            p("inner", "/nonexistent/work/app"),
        ];
        assert_eq!(
            project_for(&all, Path::new("/nonexistent/work/app/src")).map(|p| p.id),
            Some("inner".into())
        );
        assert_eq!(
            project_for(&all, Path::new("/nonexistent/workshop")).map(|p| p.id),
            None
        );
    }
}
