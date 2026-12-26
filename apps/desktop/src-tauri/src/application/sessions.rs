//! Managed session lifecycle (TDS §6.2, §8, §12): launch detached, watch the logs, finalize
//! from evidence, interrupt by process group and re-attach after an app restart.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

use rusqlite::Connection;
use serde::Deserialize;
use serde_json::json;

use crate::application::worktrees;
use crate::domain::entities::Project;
use crate::domain::entities::{AgentEvent, Approval, Availability, EventSource, NewAgentEvent};
use crate::domain::new_id;
use crate::domain::session::{
    AgentSession, ControlMode, NewSession, Provider, SessionOrigin, SessionRole, SessionStatus,
};
use crate::domain::task::{Actor, PermissionBridge, Task, TaskStatus};
use crate::error::{AppError, AppResult};
use crate::infrastructure::database::ingest::{IngestBatch, SessionProjection, ingest_batch};
use crate::infrastructure::database::tasks::TransitionRequest;
use crate::infrastructure::database::{Db, events, projects, providers, sessions, tasks};
use crate::infrastructure::process::{
    self, ExitSlot, ProcessIdentity, ProcessLaunchSpec, StopOutcome,
};
use crate::infrastructure::tailer;
use crate::providers::claude_code::permission_mcp;
use crate::providers::{LaunchRequest, ProbeResult, adapter_for};

const POLL_INTERVAL: Duration = Duration::from_millis(200);
const STOP_GRACE: Duration = Duration::from_secs(5);

/// Where session changes go after they are committed (the UI, or a test collector).
pub trait EventSink: Send + Sync + 'static {
    fn session_updated(&self, session: &AgentSession);
    fn agent_event(&self, event: &AgentEvent);
    fn task_updated(&self, task: &Task);
    /// `new_request` is true when a request just started waiting for the user.
    fn approval_updated(&self, _approval: &Approval, _new_request: bool) {}
    /// Verification runs of this task changed.
    fn verification_updated(&self, _task_id: &str) {}
    /// A plan, its milestones or its steps changed (ADR-022).
    fn plan_updated(&self, _plan_id: &str) {}
    /// A request is still waiting and will be denied soon unless the user answers.
    fn approval_reminder(&self, _approval: &Approval) {}
}

/// Where the permission helper connects, and the binary that runs it (ADR-016, ADR-018).
#[derive(Debug, Clone)]
pub struct BridgeSettings {
    pub socket: PathBuf,
    pub helper_executable: PathBuf,
}

pub fn bridge_supported(probe: &ProbeResult) -> bool {
    crate::providers::claude_code::bridge_supported_by(&probe.flags, probe.version.as_deref())
}

/// Input for `session_launch` (TDS §14.4).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchInput {
    pub project_id: String,
    #[serde(default)]
    pub task_id: Option<String>,
    /// Optional for task launches: the task contract is used when empty.
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub installation_id: Option<String>,
    /// Continue the task's previous primary session (`--resume`, TDS §12.3) instead of starting
    /// fresh from the checkpoint. `prompt` is then the follow-up instruction.
    #[serde(default)]
    pub resume: bool,
}

/// What a plan's planning agent changes about a launch (ADR-022).
#[derive(Debug, Clone, Default)]
pub struct LaunchOptions {
    /// Replaces the task's permission policy.
    pub policy: Option<crate::domain::task::PermissionPolicy>,
    /// Replaces the project root for a session without a task.
    pub working_dir: Option<PathBuf>,
    /// For a session without a task: continue this earlier session's conversation.
    pub resume_session_id: Option<String>,
    /// The session's title; otherwise the task's title, or the prompt's first line.
    pub title: Option<String>,
}

struct Watch {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

pub struct Supervisor {
    db: Db,
    sink: Arc<dyn EventSink>,
    data_dir: PathBuf,
    sessions_dir: PathBuf,
    bridge: Option<BridgeSettings>,
    verifier: std::sync::OnceLock<Arc<crate::application::verification::VerificationService>>,
    watches: Mutex<HashMap<String, Watch>>,
}

impl Supervisor {
    pub fn new(db: Db, sink: Arc<dyn EventSink>, data_dir: &Path) -> Arc<Self> {
        Arc::new(Self {
            db,
            sink,
            data_dir: data_dir.to_path_buf(),
            sessions_dir: data_dir.join("sessions"),
            bridge: None,
            verifier: std::sync::OnceLock::new(),
            watches: Mutex::new(HashMap::new()),
        })
    }

    /// Same as `new`, with the permission bridge enabled (ADR-014).
    pub fn with_bridge(
        db: Db,
        sink: Arc<dyn EventSink>,
        data_dir: &Path,
        bridge: BridgeSettings,
    ) -> Arc<Self> {
        Arc::new(Self {
            db,
            sink,
            data_dir: data_dir.to_path_buf(),
            sessions_dir: data_dir.join("sessions"),
            bridge: Some(bridge),
            verifier: std::sync::OnceLock::new(),
            watches: Mutex::new(HashMap::new()),
        })
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

    /// Lets the supervisor start verification when a primary session completes.
    pub fn set_verifier(
        &self,
        verifier: Arc<crate::application::verification::VerificationService>,
    ) {
        let _ = self.verifier.set(verifier);
    }

    /// The session a resume continues: the task's previous primary session, if the provider
    /// can resume, the session has a provider id and has ended, and its folder still exists.
    fn resume_target(
        &self,
        task: &Task,
        project: &Project,
        probe: &ProbeResult,
    ) -> AppResult<AgentSession> {
        if !probe.capabilities.resume_session.is_supported() {
            return Err(AppError::ProviderUnavailable(format!(
                "{} cannot resume a session from AAOP in this version; start fresh from the checkpoint",
                adapter_for(task.provider).map_or("This provider", |a| a.display_name())
            )));
        }
        let previous =
            self.db
                .with(|conn| match sessions::primary_session_id(conn, &task.id)? {
                    Some(id) => Ok(Some(sessions::get(conn, &id)?)),
                    None => Ok(None),
                })?;
        let Some(previous) = previous else {
            return Err(AppError::InvalidInput(
                "the task has no previous session to continue".into(),
            ));
        };
        if previous.provider_session_id.is_none() || previous.origin != SessionOrigin::Managed {
            return Err(AppError::InvalidInput(
                "the previous session cannot be continued".into(),
            ));
        }
        if !previous.status.is_terminal() && previous.status != SessionStatus::Unknown {
            return Err(AppError::InvalidInput(
                "the previous session is still running".into(),
            ));
        }
        if project.is_git {
            let present = task.worktree_removed_at.is_none()
                && task
                    .worktree_path
                    .as_deref()
                    .is_some_and(|p| Path::new(p).is_dir());
            if !present {
                return Err(AppError::InvalidInput(
                    "the task's worktree was removed, so the previous conversation's files are gone; start fresh".into(),
                ));
            }
        }
        Ok(previous)
    }

    fn after_task_change(&self, task: &Task) {
        self.sink.task_updated(task);
        if task.status == TaskStatus::Verifying
            && let Some(verifier) = self.verifier.get()
        {
            verifier.start_after_session(&task.id);
        }
    }

    /// Persists the session, then spawns the provider detached (TDS §8.1, §15.7).
    pub fn launch(self: &Arc<Self>, input: LaunchInput) -> AppResult<AgentSession> {
        self.launch_with(input, LaunchOptions::default())
    }

    /// Like `launch`, with the options a plan's planning agent needs (ADR-022).
    pub fn launch_with(
        self: &Arc<Self>,
        input: LaunchInput,
        options: LaunchOptions,
    ) -> AppResult<AgentSession> {
        let LaunchOptions {
            policy,
            working_dir,
            resume_session_id,
            title: title_override,
        } = options;
        let (project, task, installation) = self.db.with(|conn| {
            let project = projects::get(conn, &input.project_id)?;
            let task = input
                .task_id
                .as_deref()
                .map(|id| tasks::get(conn, id))
                .transpose()?;
            // The task's provider decides which CLI runs it (TDS §7).
            let wanted = task.as_ref().map_or(Provider::ClaudeCode, |t| t.provider);
            let installation = match &input.installation_id {
                Some(id) => providers::get(conn, id)?,
                None => providers::list(conn)?
                    .into_iter()
                    .find(|i| i.provider == wanted && i.availability == Availability::Available)
                    .ok_or_else(|| {
                        AppError::ProviderUnavailable(format!(
                            "no usable {} installation; run provider detection in Settings",
                            adapter_for(wanted).map_or("provider", |a| a.display_name())
                        ))
                    })?,
            };
            if let Some(task) = &task
                && installation.provider != task.provider
            {
                return Err(AppError::InvalidInput(format!(
                    "the task runs on {}, not on this installation",
                    adapter_for(task.provider).map_or("another provider", |a| a.display_name())
                )));
            }
            Ok((project, task, installation))
        })?;
        if let Some(task) = &task {
            let waiting = self.db.with(|conn| {
                Ok(
                    crate::infrastructure::database::plans::step_for_task(conn, &task.id)?
                        .is_some_and(|s| s.status == crate::domain::plan::StepStatus::Pending),
                )
            })?;
            if waiting {
                return Err(AppError::InvalidInput(
                    "this plan step starts when its plan reaches it".into(),
                ));
            }
        }
        if let Some(task) = &task
            && task.project_id.as_deref() != Some(project.id.as_str())
        {
            return Err(AppError::InvalidInput(
                "the task belongs to a different project".into(),
            ));
        }
        if installation.availability != Availability::Available {
            return Err(AppError::ProviderUnavailable(format!(
                "{} is not available",
                installation.executable_path
            )));
        }
        let adapter = adapter_for(installation.provider).ok_or_else(|| {
            AppError::ProviderUnavailable(format!("{} is not supported", installation.provider))
        })?;
        let probe: ProbeResult = serde_json::from_value(installation.capabilities.clone())
            .map_err(|_| {
                AppError::ProviderUnavailable(
                    "the installation has no probe data; run provider detection again".into(),
                )
            })?;

        let policy = policy.unwrap_or_else(|| {
            task.as_ref()
                .map(|t| t.permission_policy.clone())
                .unwrap_or_default()
        });
        let (prompt, resume_from) = if let Some(previous_id) = &resume_session_id {
            // A session without a task continues its own conversation (a plan discussion).
            if task.is_some() {
                return Err(AppError::Internal(
                    "a task resumes its primary session".into(),
                ));
            }
            if !probe.capabilities.resume_session.is_supported() {
                return Err(AppError::ProviderUnavailable(
                    "this provider cannot resume a session from AAOP".into(),
                ));
            }
            let previous = self.db.with(|conn| sessions::get(conn, previous_id))?;
            if previous.provider_session_id.is_none()
                || previous.origin != SessionOrigin::Managed
                || !previous.status.is_terminal()
            {
                return Err(AppError::InvalidInput(
                    "the previous conversation cannot be continued".into(),
                ));
            }
            (input.prompt.clone(), Some(previous))
        } else if input.resume {
            let task = task.as_ref().ok_or_else(|| {
                AppError::InvalidInput("only a task's session can be resumed".into())
            })?;
            let previous = self.resume_target(task, &project, &probe)?;
            let follow_up = match input.prompt.trim() {
                "" => "Continue the task from where you stopped.",
                p => p,
            };
            (
                format!(
                    "{follow_up}\n{}",
                    crate::providers::claude_code::checkpoint_block::instruction()
                ),
                Some(previous),
            )
        } else {
            let checkpoint = match &task {
                Some(t) => self.db.with(|conn| {
                    crate::infrastructure::database::checkpoints::latest(conn, &t.id)
                })?,
                None => None,
            };
            let prompt = match (&task, input.prompt.trim()) {
                (_, p) if !p.is_empty() => p.to_owned(),
                (Some(task), _) => self
                    .db
                    .with(|conn| task_prompt(conn, task, checkpoint.as_ref()))?,
                (None, _) => return Err(AppError::InvalidInput("the prompt is empty".into())),
            };
            (prompt, None)
        };
        let provider_session_id = uuid::Uuid::new_v4().to_string();
        let session_id = new_id();
        let dir = self.sessions_dir.join(&session_id);
        // The permission bridge needs AAOP's socket, a task policy that asks for it, and a CLI
        // version where the prompt-tool contract was verified (ADR-014).
        let bridge = match &self.bridge {
            Some(b)
                if installation.provider == Provider::ClaudeCode
                    && policy.bridge == PermissionBridge::AaopMcp
                    && bridge_supported(&probe) =>
            {
                Some(b.clone())
            }
            _ => None,
        };
        // Agents that ask AAOP get a short note steering them toward commands AAOP can read.
        let guidance = bridge.is_some()
            && self
                .db
                .with(|conn| projects::agent_guidance(conn, &input.project_id))
                .unwrap_or(true);
        // The shell sandbox (ADR-027): only with the bridge, which AAOP needs to keep deciding,
        // and only when the CLI lists `--settings`.
        let sandbox = if bridge.is_some() && probe.flags.get("--settings").copied().unwrap_or(false)
        {
            self.db
                .with(|conn| projects::sandbox(conn, &input.project_id))
                .ok()
                .filter(|s| s.enabled)
        } else {
            None
        };
        let settings_path = dir.join("settings.json");
        let mcp_config_path = dir.join("mcp.json");
        let timeout_secs = u64::from(policy.approval_timeout_seconds.clamp(1, 3600));
        let args = adapter.build_launch_args(
            &LaunchRequest {
                provider_session_id: &provider_session_id,
                prompt: &prompt,
                permission_policy: &policy,
                bridge_mcp_config: bridge.as_ref().map(|_| mcp_config_path.as_path()),
                resume_provider_session: resume_from
                    .as_ref()
                    .and_then(|s| s.provider_session_id.as_deref()),
                append_system_prompt: guidance
                    .then_some(crate::providers::claude_code::guidance::GUIDANCE),
                settings_file: sandbox.as_ref().map(|_| settings_path.as_path()),
            },
            &probe.flags,
        )?;

        // Where the agent runs: the task's own worktree in a Git project (ADR-013), otherwise
        // the project root, which only one session may use at a time.
        if working_dir.is_some() && task.is_some() {
            return Err(AppError::Internal(
                "a task session runs in the task's worktree".into(),
            ));
        }
        let in_place = !(task.is_some() && project.is_git) && working_dir.is_none();
        if in_place {
            self.db.with(|conn| ensure_root_free(conn, &project))?;
        }
        let mut env = launch_env();
        // A Node-based CLI needs its own folder (where `node` sits under nvm) on PATH.
        env.retain(|(k, _)| k != "PATH");
        env.push((
            "PATH".into(),
            crate::providers::common::path_for(Path::new(&installation.executable_path)),
        ));
        if bridge.is_some() {
            // Claude Code must keep waiting while the user decides (verified up to 11 minutes).
            env.push((
                "MCP_TOOL_TIMEOUT".into(),
                ((timeout_secs + 60) * 1000).to_string().into(),
            ));
        }

        // 1. Queue the task (a launch attempt), then prepare its worktree before any spawn.
        let mut cwd = working_dir.unwrap_or_else(|| PathBuf::from(&project.root_path));
        if let Some(task) = &task {
            let queued = self.db.with(|conn| {
                tasks::transition(conn, &task.id, &user_request(TaskStatus::Queued, None))
            })?;
            self.sink.task_updated(&queued);
            if project.is_git {
                let rerun = task.status == TaskStatus::Blocked;
                match worktrees::prepare_for_launch(
                    &self.db,
                    &self.data_dir,
                    &project,
                    &queued,
                    rerun,
                    &env,
                ) {
                    Ok(path) => cwd = path,
                    Err(error) => {
                        // The agent is not launched; the setup log stays on the task.
                        let note = format!("worktree_setup_failed: {error}");
                        let blocked = self.db.with(|conn| {
                            tasks::transition(
                                conn,
                                &task.id,
                                &system_request(TaskStatus::Blocked, Some(&note)),
                            )
                        })?;
                        self.sink.task_updated(&blocked);
                        return Err(error);
                    }
                }
            }
        }

        std::fs::create_dir_all(&dir)
            .map_err(|e| AppError::Process(format!("cannot create session folder: {e}")))?;
        if let Some(b) = &bridge {
            let doc = permission_mcp::mcp_config(
                &path_string(&b.helper_executable),
                &permission_mcp::HelperConfig {
                    socket: b.socket.clone(),
                    session_id: session_id.clone(),
                    timeout: Duration::from_secs(timeout_secs),
                },
            );
            std::fs::write(&mcp_config_path, doc.to_string())
                .map_err(|e| AppError::Process(format!("cannot write the MCP config: {e}")))?;
        }
        if let Some(settings) = &sandbox {
            std::fs::write(
                &settings_path,
                projects::sandbox_settings_document(settings).to_string(),
            )
            .map_err(|e| AppError::Process(format!("cannot write the sandbox settings: {e}")))?;
        }
        let permission_bridge = if bridge.is_some() {
            PermissionBridge::AaopMcp
        } else {
            PermissionBridge::Static
        };
        let stdout_file = dir.join("stdout.log");
        let stderr_file = dir.join("stderr.log");
        let title = title_override
            .or_else(|| task.as_ref().map(|t| t.contract.title.clone()))
            .unwrap_or_else(|| session_title(&prompt));
        let cwd_text = path_string(&cwd);

        // 2. Persist first, so every start attempt leaves a record.
        let inserted = self.db.with(|conn| {
            if in_place {
                // Checked again inside the write, so two launches cannot both pass.
                ensure_root_free(conn, &project)?;
            }
            let session = sessions::insert(
                conn,
                &NewSession {
                    id: session_id.clone(),
                    provider_installation_id: Some(installation.id.clone()),
                    provider: installation.provider,
                    // Pre-assigned when the CLI takes `--session-id`; otherwise it comes from
                    // the provider's first event.
                    provider_session_id: adapter
                        .preassigns_session_id()
                        .then(|| provider_session_id.clone()),
                    project_id: Some(project.id.clone()),
                    origin: SessionOrigin::Managed,
                    control_mode: ControlMode::OwnedProcess,
                    title: Some(title.clone()),
                    executable_path_snapshot: Some(installation.executable_path.clone()),
                    working_directory: Some(cwd_text.clone()),
                    permission_bridge,
                    capabilities_snapshot: serde_json::to_value(&probe.capabilities)
                        .map_err(|e| AppError::Internal(e.to_string()))?,
                    stdout_log_path: Some(path_string(&stdout_file)),
                    stderr_log_path: Some(path_string(&stderr_file)),
                },
            )?;
            if sandbox.is_some() {
                conn.execute(
                    "UPDATE agent_sessions SET sandboxed = 1 WHERE id = ?1",
                    [&session.id],
                )?;
            }
            if let Some(previous) = &resume_from {
                conn.execute(
                    "UPDATE agent_sessions SET resumed_from_session_id = ?2 WHERE id = ?1",
                    rusqlite::params![session.id, previous.id],
                )?;
            }
            if let Some(task) = &task {
                sessions::link_to_task(conn, &task.id, &session.id, SessionRole::Primary)?;
            }
            sessions::get(conn, &session.id)
        });
        let session = match inserted {
            Ok(session) => session,
            Err(error) => {
                if let Some(task) = &task {
                    self.fail_task(&task.id, &error.to_string());
                }
                return Err(error);
            }
        };

        // 3. Spawn.
        let spec = ProcessLaunchSpec {
            executable: PathBuf::from(&installation.executable_path),
            args,
            cwd,
            env_overrides: env,
            stdout_file,
            stderr_file,
        };
        let spawned = match process::spawn_detached(&spec) {
            Ok(spawned) => spawned,
            Err(error) => {
                let reason = error.to_string();
                let out = self.db.with(|conn| {
                    set_status(conn, &session.id, SessionStatus::Failed, &reason, None)
                })?;
                self.sink.session_updated(&out);
                if let Some(task) = &task {
                    self.fail_task(&task.id, &reason);
                }
                return Err(error);
            }
        };

        // 4. Record the process identity right away.
        let (session, running) = self.db.with(|conn| {
            let out = ingest_batch(
                conn,
                &session.id,
                &IngestBatch {
                    events: vec![app_event(
                        &session,
                        "session.started",
                        "Process launched",
                        json!({
                            "pid": spawned.identity.pid,
                            "executable": installation.executable_path,
                            "cwd": cwd_text,
                        }),
                    )],
                    offsets: None,
                    projection: SessionProjection {
                        process_id: Some(i64::from(spawned.identity.pid)),
                        process_group_id: Some(i64::from(spawned.process_group_id)),
                        process_started_at: spawned.identity.started_at_rfc3339(),
                        ..SessionProjection::default()
                    },
                },
            )?;
            let running = match &task {
                Some(task) => Some(tasks::transition(
                    conn,
                    &task.id,
                    &system_request(TaskStatus::Running, None),
                )?),
                None => None,
            };
            Ok((out.session, running))
        })?;
        self.sink.session_updated(&session);
        if let Some(task) = &running {
            self.sink.task_updated(task);
        }
        // A fresh launch emits everything, including the launch event above.
        self.watch(&session.id, Some(spawned.exit), spawned.identity, 0);
        Ok(session)
    }

    /// `queued -> failed` after a launch that never produced a process.
    fn fail_task(&self, task_id: &str, reason: &str) {
        let failed = self.db.with(|conn| {
            tasks::transition(
                conn,
                task_id,
                &system_request(TaskStatus::Failed, Some(reason)),
            )
        });
        if let Ok(task) = failed {
            self.sink.task_updated(&task);
        }
    }

    /// Stops a managed session by process group (TDS §12.2). The session becomes `interrupted`
    /// only once the watcher sees the process gone.
    pub fn interrupt(self: &Arc<Self>, session_id: &str) -> AppResult<AgentSession> {
        let session = self.db.with(|conn| sessions::get(conn, session_id))?;
        if session.control_mode != ControlMode::OwnedProcess {
            return Err(AppError::InvalidInput(
                "AAOP does not control this session".into(),
            ));
        }
        if !matches!(
            session.status,
            SessionStatus::Running | SessionStatus::WaitingForApproval
        ) {
            return Err(AppError::InvalidInput(format!(
                "the session is {} and cannot be stopped",
                session.status
            )));
        }
        let (Some(pid), Some(pgid)) = (session.process_id, session.process_group_id) else {
            return Err(AppError::InvalidInput(
                "the process has not been recorded yet".into(),
            ));
        };
        let identity = ProcessIdentity::from_record(pid, session.process_started_at.as_deref())
            .ok_or_else(|| AppError::Internal("invalid process record".into()))?;
        let session = self.db.with(|conn| {
            set_status(
                conn,
                session_id,
                SessionStatus::Interrupting,
                "stop requested by user",
                None,
            )
        })?;
        self.sink.session_updated(&session);

        // Never signal a reused PID: the leader must still be the process we launched.
        let outcome = if process::is_alive(identity) {
            let group = u32::try_from(pgid).map_err(|_| AppError::Internal("bad pgid".into()))?;
            process::stop_group(group, STOP_GRACE)?
        } else {
            StopOutcome::AlreadyGone
        };
        self.db.with(|conn| {
            ingest_batch(
                conn,
                session_id,
                &IngestBatch {
                    events: vec![app_event(
                        &session,
                        "session.interrupted",
                        &format!("Stop requested ({})", outcome.as_str()),
                        json!({ "method": outcome.as_str() }),
                    )],
                    ..IngestBatch::default()
                },
            )
        })?;
        if outcome == StopOutcome::StillRunning {
            return Err(AppError::Process(
                "the process group did not exit after SIGKILL".into(),
            ));
        }
        // Make sure a watcher exists (e.g. if this session was never re-attached).
        if !self.is_watching(session_id) {
            self.watch(
                session_id,
                None,
                identity,
                current_seq(&self.db, session_id),
            );
        }
        self.db.with(|conn| sessions::get(conn, session_id))
    }

    /// Startup reconciliation for managed sessions (TDS §12.1, Milestone 2 scope).
    /// A user decision on a task (stall, close after checking), announced like any change.
    pub fn decide(&self, work: impl FnOnce(&mut Connection) -> AppResult<Task>) -> AppResult<Task> {
        let task = self.db.with(work)?;
        self.after_task_change(&task);
        Ok(task)
    }

    /// The next turn of a task's conversation (ADR-021). With a provider that can resume, the
    /// previous conversation continues; otherwise a new conversation starts from the task and
    /// its checkpoint, with the request added.
    pub fn follow_up(self: &Arc<Self>, task_id: &str, message: &str) -> AppResult<AgentSession> {
        let message = message.trim();
        if message.is_empty() {
            return Err(AppError::InvalidInput(
                "write what the agent should do next".into(),
            ));
        }
        let status = self.db.with(|conn| Ok(tasks::get(conn, task_id)?.status))?;
        if status != TaskStatus::WaitingForInput {
            return Err(AppError::InvalidInput(
                "a follow-up can be sent when the agent has finished its turn".into(),
            ));
        }
        self.continue_with(task_id, message)
    }

    /// Starts the next turn of a task that is not running: resumes its conversation when the
    /// provider can, otherwise starts over from the contract and checkpoint with `message` added.
    pub fn continue_with(
        self: &Arc<Self>,
        task_id: &str,
        message: &str,
    ) -> AppResult<AgentSession> {
        let (task, can_resume, checkpoint) = self.db.with(|conn| {
            let task = tasks::get(conn, task_id)?;
            let can_resume = can_resume(conn, &task)?;
            let checkpoint = crate::infrastructure::database::checkpoints::latest(conn, task_id)?;
            Ok((task, can_resume, checkpoint))
        })?;
        let project_id = task
            .project_id
            .clone()
            .ok_or_else(|| AppError::InvalidInput("the task has no project".into()))?;
        let prompt = if can_resume {
            message.to_owned()
        } else {
            format!(
                "{}\nFollow-up request from the user:\n{message}\n",
                self.db
                    .with(|conn| task_prompt(conn, &task, checkpoint.as_ref()))?
            )
        };
        self.launch(LaunchInput {
            project_id,
            task_id: Some(task.id),
            prompt,
            installation_id: None,
            resume: can_resume,
        })
    }

    /// The user ends the conversation: checks run if the project has presets (TDS §11).
    pub fn finish(&self, task_id: &str) -> AppResult<Task> {
        self.finish_with_note(task_id, "finished by you")
    }

    /// Like `finish`, saying who finished the task (a plan's orchestrator does it for the turns
    /// it started).
    pub fn finish_with_note(&self, task_id: &str, note: &str) -> AppResult<Task> {
        let task = self.db.with(|conn| {
            let task = tasks::get(conn, task_id)?;
            if task.status != TaskStatus::WaitingForInput {
                return Err(AppError::InvalidInput(
                    "a task can be finished when the agent is waiting for you".into(),
                ));
            }
            let has_presets = match &task.project_id {
                Some(pid) => {
                    !crate::infrastructure::database::verification::list_commands(conn, pid)?
                        .is_empty()
                }
                None => false,
            };
            let to = if has_presets {
                TaskStatus::Verifying
            } else {
                TaskStatus::CompletedUnverified
            };
            tasks::transition(conn, task_id, &user_request(to, Some(note)))
        })?;
        self.after_task_change(&task);
        Ok(task)
    }

    /// Suggests or withdraws stalls; run periodically.
    pub fn sweep_stalls(&self) -> AppResult<usize> {
        crate::application::stalls::sweep(&self.db, self.sink.as_ref())
    }

    pub fn recover(self: &Arc<Self>) -> AppResult<usize> {
        let active = self.db.with(|conn| sessions::list_active_managed(conn))?;
        let count = active.len();
        for session in active {
            let identity = session.process_id.and_then(|pid| {
                ProcessIdentity::from_record(pid, session.process_started_at.as_deref())
            });
            // The same process only if PID, start time and process group all match: a PID alone
            // may have been reused (TDS §12.1).
            let group = session
                .process_id
                .and_then(|pid| u32::try_from(pid).ok())
                .and_then(process::group_of);
            let group_matches = match (session.process_group_id, group) {
                (Some(recorded), Some(now)) => i64::from(now) == recorded,
                (None, _) => true,
                (Some(_), None) => false,
            };
            let has_start = session.process_started_at.is_some();
            let alive = identity.is_some_and(process::is_alive) && has_start && group_matches;
            let action = if alive {
                "reattached"
            } else {
                "finalized_from_log"
            };
            self.db.with(|conn| {
                ingest_batch(
                    conn,
                    &session.id,
                    &IngestBatch {
                        events: vec![NewAgentEvent {
                            source: EventSource::Recovery,
                            ..app_event(
                                &session,
                                "recovery.reconciled",
                                &format!(
                                    "App restarted: process {}",
                                    if alive { "still running" } else { "gone" }
                                ),
                                json!({
                                    "prior_status": session.status,
                                    "observed": if alive { "alive" } else { "gone" },
                                    "evidence": {
                                        "pid": session.process_id,
                                        "recorded_start": session.process_started_at,
                                        "recorded_process_group": session.process_group_id,
                                        "process_group_now": group,
                                        "stdout_offset": session.stdout_offset,
                                        "stderr_offset": session.stderr_offset,
                                    },
                                    "action": action,
                                }),
                            )
                        }],
                        ..IngestBatch::default()
                    },
                )
            })?;
            match identity {
                Some(identity) if alive => {
                    self.watch(
                        &session.id,
                        None,
                        identity,
                        current_seq(&self.db, &session.id),
                    );
                }
                _ => {
                    let adapter = adapter_for(session.provider);
                    self.db.with(|conn| {
                        if let Some(adapter) = adapter {
                            tailer::drain_session(conn, &session.id, adapter)?;
                        }
                        // Requests denied while AAOP was closed are only in the log (idempotent).
                        let logged = events::list_for_session(conn, &session.id, 0, 10_000)?;
                        for approval in crate::application::approvals::record_unavailable_denials(
                            conn,
                            &session.id,
                            &logged,
                        )? {
                            self.sink.approval_updated(&approval, false);
                        }
                        let (out, task) = finalize(
                            conn,
                            &session.id,
                            ExitInfo::Unknown("exit status unavailable after an app restart"),
                        )?;
                        self.sink.session_updated(&out);
                        if let Some(task) = task {
                            self.after_task_change(&task);
                        }
                        Ok(())
                    })?;
                }
            }
        }
        self.rescue_unknown()?;
        Ok(count)
    }

    /// Sessions decided `unknown` while part of their log was still unread (an app restart, a
    /// final line longer than one chunk): read the rest now and decide again from the evidence.
    /// A final result moves them to completed or failed (TDS §6.2); nothing found leaves them.
    fn rescue_unknown(&self) -> AppResult<()> {
        let stuck: Vec<AgentSession> = self
            .db
            .with(|conn| sessions::list_unknown_managed(conn))?
            .into_iter()
            .filter(tailer::has_unread_output)
            .collect();
        for session in stuck {
            let Some(adapter) = adapter_for(session.provider) else {
                continue;
            };
            let result = self.db.with(|conn| {
                tailer::drain_session(conn, &session.id, adapter)?;
                finalize(
                    conn,
                    &session.id,
                    ExitInfo::Unknown("exit status unavailable after an app restart"),
                )
            });
            match result {
                Ok((out, task)) => {
                    self.sink.session_updated(&out);
                    if let Some(task) = task {
                        self.after_task_change(&task);
                    }
                }
                Err(e) => eprintln!("AAOP could not re-read session {}: {e}", session.id),
            }
        }
        Ok(())
    }

    pub fn is_watching(&self, session_id: &str) -> bool {
        self.watches
            .lock()
            .map(|w| w.get(session_id).is_some_and(|w| !w.thread.is_finished()))
            .unwrap_or(false)
    }

    /// Stops all watcher threads without touching the processes (used on app exit and in tests
    /// to simulate a quit). Sessions keep running.
    pub fn detach_all(&self) {
        let watches: Vec<Watch> = match self.watches.lock() {
            Ok(mut w) => w.drain().map(|(_, v)| v).collect(),
            Err(_) => return,
        };
        for watch in watches {
            watch.stop.store(true, Ordering::SeqCst);
            let _ = watch.thread.join();
        }
    }

    /// Starts the watcher thread. Events after `emitted_up_to` are sent to the sink.
    fn watch(
        self: &Arc<Self>,
        session_id: &str,
        exit: Option<ExitSlot>,
        identity: ProcessIdentity,
        emitted_up_to: i64,
    ) {
        let stop = Arc::new(AtomicBool::new(false));
        let me = Arc::clone(self);
        let id = session_id.to_owned();
        let stop_flag = Arc::clone(&stop);
        let thread = std::thread::spawn(move || {
            me.run_watch(&id, exit, identity, emitted_up_to, &stop_flag);
        });
        if let Ok(mut watches) = self.watches.lock() {
            watches.insert(session_id.to_owned(), Watch { stop, thread });
        }
    }

    fn run_watch(
        &self,
        session_id: &str,
        exit: Option<ExitSlot>,
        identity: ProcessIdentity,
        emitted_up_to: i64,
        stop: &AtomicBool,
    ) {
        let Ok(session) = self.db.with(|conn| sessions::get(conn, session_id)) else {
            return;
        };
        let Some(adapter) = adapter_for(session.provider) else {
            return;
        };
        let mut last_seq = emitted_up_to;
        loop {
            if stop.load(Ordering::SeqCst) {
                return;
            }
            // Read the exit state before the logs: once the process is gone, everything it wrote
            // is on disk, so the final pass below cannot miss output.
            let exited: Option<ExitInfo> = match &exit {
                Some(slot) => slot.lock().ok().and_then(|g| *g).map(ExitInfo::Code),
                None => (!process::is_alive(identity)).then_some(ExitInfo::Unknown(
                    "exit status unavailable after an app restart",
                )),
            };
            let final_pass = exited.is_some();
            let result = self.db.with(|conn| {
                // Once the process is gone, read everything it left, not just one more chunk.
                let polled = if final_pass {
                    tailer::drain_session(conn, session_id, adapter)?
                } else {
                    tailer::poll_session(conn, session_id, adapter, false)?
                };
                let finished = match exited {
                    Some(info) => Some(finalize(conn, session_id, info)?),
                    None => None,
                };
                let limit = if final_pass { 100_000 } else { 1_000 };
                let new_events = events::list_for_session(conn, session_id, last_seq, limit)?;
                let denied = crate::application::approvals::record_unavailable_denials(
                    conn,
                    session_id,
                    &new_events,
                )?;
                // The same tool call over and over suggests a stall (TDS §6.1).
                let stalled = if new_events.iter().any(|e| e.event_type == "tool.started") {
                    crate::application::stalls::check_repetition(conn, session_id)?
                } else {
                    None
                };
                Ok((
                    polled.map(|o| o.session),
                    finished,
                    new_events,
                    denied,
                    stalled,
                ))
            });
            match result {
                Ok((polled, finished, new_events, denied, stalled)) => {
                    if let Some(task) = &stalled {
                        self.sink.task_updated(task);
                    }
                    for approval in &denied {
                        self.sink.approval_updated(approval, false);
                    }
                    for event in &new_events {
                        last_seq = last_seq.max(event.sequence_no.unwrap_or(last_seq));
                        self.sink.agent_event(event);
                    }
                    let (finished, task) = match finished {
                        Some((session, task)) => (Some(session), task),
                        None => (None, None),
                    };
                    if let Some(session) = finished.or(polled) {
                        self.sink.session_updated(&session);
                    }
                    if let Some(task) = task {
                        self.after_task_change(&task);
                    }
                    if final_pass {
                        return;
                    }
                }
                // A failed poll is retried; it never crashes the supervisor (TDS §15.7).
                Err(error) => eprintln!("AAOP tailer error for session {session_id}: {error}"),
            }
            std::thread::sleep(POLL_INTERVAL);
        }
    }
}

fn current_seq(db: &Db, session_id: &str) -> i64 {
    db.with(|conn| events::max_sequence_no(conn, session_id))
        .unwrap_or(0)
}

/// What is known about how the process ended.
#[derive(Debug, Clone, Copy)]
enum ExitInfo {
    /// Reaped by AAOP; `None` means it was killed by a signal.
    Code(Option<i32>),
    Unknown(&'static str),
}

/// Decides the session outcome from evidence once the process is gone (TDS §6.2, §8.2), then
/// moves the primary task. Never infers success without the provider's final result.
fn finalize(
    conn: &mut Connection,
    session_id: &str,
    exit: ExitInfo,
) -> AppResult<(AgentSession, Option<Task>)> {
    if sessions::get(conn, session_id)?.status.is_terminal() {
        return Ok((sessions::get(conn, session_id)?, None));
    }
    // Pending requests can no longer be answered; this also leaves `waiting_for_approval`.
    crate::application::approvals::cancel_for_ended_session(conn, session_id)?;
    let session = sessions::get(conn, session_id)?;
    let result = events::final_result(conn, session_id)?;
    let exit_code = match exit {
        ExitInfo::Code(code) => code,
        ExitInfo::Unknown(_) => None,
    };
    use SessionStatus as S;
    let (status, reason): (SessionStatus, String) = match (session.status, result, exit) {
        (S::Interrupting, Some(true), _) => {
            (S::Completed, "finished before the stop took effect".into())
        }
        (S::Interrupting, _, _) => (S::Interrupted, "stopped by user".into()),
        (_, Some(true), _) => (S::Completed, "provider reported success".into()),
        (_, Some(false), _) => (S::Failed, "provider reported an error".into()),
        (_, None, ExitInfo::Code(Some(code))) if code != 0 => (
            S::Failed,
            format!("exited with code {code} without a final result"),
        ),
        (_, None, ExitInfo::Code(None)) => (
            S::Failed,
            "killed by a signal without a final result".into(),
        ),
        (_, None, ExitInfo::Code(Some(_))) => (S::Unknown, "exited without a final result".into()),
        (_, None, ExitInfo::Unknown(why)) => (S::Unknown, format!("no final result; {why}")),
    };
    if session.status == S::Unknown && status == S::Unknown {
        return Ok((session, None));
    }
    let out = set_status(conn, session_id, status, &reason, exit_code)?;

    let mut changed_task = None;
    if let Some(task_id) = sessions::primary_task_id(conn, session_id)? {
        let task = tasks::get(conn, &task_id)?;
        // What this run established, for the next session (TDS §5.12). A failure here must not
        // change the session or task outcome.
        if let Err(e) = crate::application::checkpoints::record_after_session(conn, &task, &out) {
            eprintln!("AAOP could not record a checkpoint for task {task_id}: {e}");
        }
        // A task is a conversation (ADR-021): a finished or stopped turn hands the task back
        // to the user, who sends a follow-up or finishes it (and only then do checks run).
        let next = match status {
            S::Completed => Some(system_request(
                TaskStatus::WaitingForInput,
                Some("Turn finished; send a follow-up or finish the task."),
            )),
            S::Failed => Some(system_request(TaskStatus::Failed, Some(&reason))),
            S::Interrupted => Some(system_request(
                TaskStatus::WaitingForInput,
                Some("Turn stopped by you; send a follow-up or finish the task."),
            )),
            _ => None,
        };
        if let Some(request) = next
            && matches!(
                task.status,
                TaskStatus::Running | TaskStatus::WaitingForApproval
            )
        {
            changed_task = Some(tasks::transition(conn, &task_id, &request)?);
        }
    }
    Ok((out, changed_task))
}

fn set_status(
    conn: &mut Connection,
    session_id: &str,
    status: SessionStatus,
    reason: &str,
    exit_code: Option<i32>,
) -> AppResult<AgentSession> {
    Ok(ingest_batch(
        conn,
        session_id,
        &IngestBatch {
            events: vec![],
            offsets: None,
            projection: SessionProjection {
                status: Some(status),
                status_reason: Some(reason.to_owned()),
                exit_code: exit_code.map(i64::from),
                ..SessionProjection::default()
            },
        },
    )?
    .session)
}

fn app_event(
    session: &AgentSession,
    event_type: &str,
    summary: &str,
    payload: serde_json::Value,
) -> NewAgentEvent {
    NewAgentEvent {
        task_id: None,
        provider: session.provider,
        provider_event_id: None,
        event_type: event_type.into(),
        source: EventSource::App,
        occurred_at: None,
        summary: summary.into(),
        payload,
        raw_payload_ref: None,
        dedupe_key: None,
    }
}

/// Whether the task's provider can continue a previous conversation (`--resume`).
pub fn can_resume(conn: &Connection, task: &Task) -> AppResult<bool> {
    Ok(providers::list(conn)?.into_iter().any(|i| {
        i.provider == task.provider
            && i.availability == Availability::Available
            && i.capabilities.pointer("/capabilities/resume_session") == Some(&json!("supported"))
    }))
}

pub(crate) fn user_request(to: TaskStatus, note: Option<&str>) -> TransitionRequest {
    TransitionRequest {
        to,
        actor: Actor::User,
        note: note.map(str::to_owned),
        processes_stopped: true,
    }
}

pub(crate) fn system_request(to: TaskStatus, note: Option<&str>) -> TransitionRequest {
    TransitionRequest {
        to,
        actor: Actor::System,
        note: note.map(str::to_owned),
        processes_stopped: true,
    }
}

/// The prompt for a fresh session of `task`: its contract, its checkpoint and, for a plan step,
/// where the step sits in the plan (ADR-022).
pub fn task_prompt(
    conn: &rusqlite::Connection,
    task: &Task,
    checkpoint: Option<&crate::domain::entities::Checkpoint>,
) -> AppResult<String> {
    let plan = crate::application::plans::prompt_context(conn, &task.id)?;
    Ok(compose_prompt_with(
        &task.contract,
        checkpoint,
        plan.as_deref(),
    ))
}

/// The prompt for a task launch: the contract, stated plainly (TDS §10.3, minimal form). The
/// task form previews exactly this text.
pub fn compose_prompt(
    c: &crate::domain::task::TaskContract,
    checkpoint: Option<&crate::domain::entities::Checkpoint>,
) -> String {
    compose_prompt_with(c, checkpoint, None)
}

fn compose_prompt_with(
    c: &crate::domain::task::TaskContract,
    checkpoint: Option<&crate::domain::entities::Checkpoint>,
    plan_context: Option<&str>,
) -> String {
    let mut prompt = format!("Task: {}\n\nObjective:\n{}\n", c.title, c.objective);
    if !c.description.trim().is_empty() {
        prompt.push_str(&format!("\nContext:\n{}\n", c.description));
    }
    let list = |title: &str, items: Vec<String>, out: &mut String| {
        if !items.is_empty() {
            out.push_str(&format!("\n{title}:\n"));
            for item in items {
                out.push_str(&format!("- {item}\n"));
            }
        }
    };
    list("Constraints", c.constraints.clone(), &mut prompt);
    list(
        "Acceptance criteria",
        c.acceptance_criteria
            .iter()
            .map(|a| format!("{}: {}", a.id, a.description))
            .collect(),
        &mut prompt,
    );
    list(
        "When you finish",
        c.delivery_requirements.clone(),
        &mut prompt,
    );
    if let Some(plan_context) = plan_context {
        prompt.push_str(plan_context);
    }
    // A relaunch starts from what is known, never from the previous transcript (TDS §10.3).
    if let Some(checkpoint) = checkpoint {
        prompt.push_str(&crate::application::checkpoints::prompt_section(checkpoint));
    }
    prompt.push_str(&crate::providers::claude_code::checkpoint_block::instruction());
    prompt
}

/// PATH for the provider. A GUI app starts with a minimal PATH; Claude Code runs git, node and
/// other tools, so the usual install locations are appended. Other variables are inherited.
pub(crate) fn launch_env() -> Vec<(OsString, OsString)> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    let mut extra: Vec<PathBuf> = Vec::new();
    if let Some(home) = std::env::var_os("HOME") {
        extra.push(Path::new(&home).join(".local/bin"));
    }
    extra.extend(
        [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
        ]
        .into_iter()
        .map(PathBuf::from),
    );
    for dir in extra {
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    match std::env::join_paths(dirs) {
        Ok(path) => vec![("PATH".into(), path)],
        Err(_) => vec![],
    }
}

/// Sessions that run in the project root (no worktree) may not overlap (TDS §19 M3).
fn ensure_root_free(conn: &Connection, project: &Project) -> AppResult<()> {
    let busy: i64 = conn.query_row(
        "SELECT COUNT(*) FROM agent_sessions
         WHERE project_id = ?1 AND working_directory = ?2
           AND status IN ('starting', 'running', 'waiting_for_input', 'waiting_for_approval', 'interrupting')",
        rusqlite::params![project.id, project.root_path],
        |row| row.get(0),
    )?;
    if busy > 0 {
        let why = if project.is_git {
            "a session is already running in the project folder; sessions without a task share it, so only one can run at a time. Launch from a task to get its own worktree"
        } else {
            "a session is already running in this project; it is not a Git repository, so sessions cannot be isolated and only one can run at a time"
        };
        return Err(AppError::ProjectBusy(why.into()));
    }
    Ok(())
}

/// First line of the prompt, at most 120 characters.
fn session_title(prompt: &str) -> String {
    let line = prompt
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    let mut title: String = line.chars().take(120).collect();
    if line.chars().count() > 120 {
        title.push('…');
    }
    title
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod prompt_tests {
    use super::compose_prompt;
    use crate::domain::entities::{Checkpoint, CheckpointEntry, CheckpointSource};
    use crate::domain::task::{
        AcceptanceCriterion, CriterionVerification, TaskContract, TaskPhase,
    };

    fn contract() -> TaskContract {
        TaskContract {
            title: "Add a Contact section".into(),
            description: String::new(),
            objective: "Add a Contact section to the home page.".into(),
            constraints: vec!["Do not add dependencies".into()],
            acceptance_criteria: vec![AcceptanceCriterion {
                id: "AC-1".into(),
                description: "The section shows on the home page".into(),
                verification: CriterionVerification::Manual,
            }],
            delivery_requirements: vec![],
        }
    }

    #[test]
    fn the_prompt_states_the_contract_and_asks_for_a_checkpoint() {
        let p = compose_prompt(&contract(), None);
        assert!(p.starts_with(
            "Task: Add a Contact section\n\nObjective:\nAdd a Contact section to the home page.\n"
        ));
        assert!(p.contains("\nConstraints:\n- Do not add dependencies\n"));
        assert!(p.contains("\nAcceptance criteria:\n- AC-1: The section shows on the home page\n"));
        assert!(p.contains("aaop_checkpoint"));
        assert!(!p.contains("Where the previous attempt left off"));
        assert!(
            !p.contains("When you finish"),
            "empty sections are left out"
        );
    }

    #[test]
    fn a_relaunch_adds_the_checkpoint() {
        let cp = Checkpoint {
            id: "c".into(),
            task_id: "t".into(),
            version: 1,
            phase: TaskPhase::Unknown,
            confirmed: vec![CheckpointEntry {
                text: "layout done".into(),
                source: CheckpointSource::User,
            }],
            rejected_hypotheses: vec![],
            next_steps: vec![],
            unverified: vec![],
            artifact_refs: vec![],
            contract_version: 1,
            created_at: String::new(),
        };
        let p = compose_prompt(&contract(), Some(&cp));
        assert!(p.contains("Where the previous attempt left off"));
        assert!(p.contains("- layout done\n"));
    }
}
