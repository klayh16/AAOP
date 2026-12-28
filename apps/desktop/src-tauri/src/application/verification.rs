//! Verification (TDS §11): run the project's presets on the task's artifact, bind each result to
//! the artifact fingerprint, and decide the task outcome from evidence only (§11.1).

use std::collections::HashMap;
use std::fs::File;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nix::sys::signal::Signal;
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::json;

use crate::application::sessions::{EventSink, launch_env};
use crate::application::worktrees::{relative_path, resolve_executable};
use crate::domain::entities::{
    ArtifactKind, EventSource, Project, RunAt, VerificationCommand, VerificationCommandInput,
    VerificationRun, VerificationStatus,
};
use crate::domain::session::Provider;
use crate::domain::task::{Actor, Task, TaskStatus};
use crate::domain::{new_id, now_utc};
use crate::error::{AppError, AppResult};
use crate::infrastructure::database::tasks::{self, TransitionRequest};
use crate::infrastructure::database::{Db, projects, verification};
use crate::infrastructure::fingerprint::{self, Fingerprint};
use crate::infrastructure::process::signal_group;

/// Rejects shell strings, paths leaving the project and silly timeouts.
pub fn validate_input(input: &VerificationCommandInput) -> AppResult<()> {
    if input.name.trim().is_empty() {
        return Err(AppError::InvalidInput("the preset needs a name".into()));
    }
    let exe = input.executable.trim();
    if exe.is_empty() {
        return Err(AppError::InvalidInput(
            "the preset needs an executable".into(),
        ));
    }
    if exe.contains(char::is_whitespace) && !Path::new(exe).is_absolute() {
        return Err(AppError::InvalidInput(format!(
            "{exe:?} looks like a shell command; give the executable and its arguments separately"
        )));
    }
    if ["sudo", "doas", "su"].contains(&exe) {
        return Err(AppError::InvalidInput(
            "verification never runs with elevated privileges".into(),
        ));
    }
    relative_path(&input.relative_cwd)?;
    if !(1..=3600).contains(&input.timeout_seconds) {
        return Err(AppError::InvalidInput(
            "the timeout must be between 1 and 3600 seconds".into(),
        ));
    }
    Ok(())
}

/// The folder whose content is the task's artifact.
pub fn artifact_root(project: &Project, task: &Task) -> AppResult<PathBuf> {
    if project.is_git {
        match (&task.worktree_path, &task.worktree_removed_at) {
            (Some(path), None) if Path::new(path).is_dir() => Ok(PathBuf::from(path)),
            (_, Some(_)) => Err(AppError::InvalidInput(
                "the task's worktree was removed".into(),
            )),
            _ => Err(AppError::InvalidInput(
                "the task has no worktree yet; launch it first".into(),
            )),
        }
    } else {
        Ok(PathBuf::from(&project.root_path))
    }
}

pub fn fingerprint_of(project: &Project, root: &Path) -> AppResult<Fingerprint> {
    if project.is_git {
        fingerprint::of_git_worktree(root)
    } else {
        fingerprint::of_folder(root)
    }
}

/// What the task detail shows (TDS §11.4: a pass is only evidence for its fingerprint).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VerificationView {
    pub presets: Vec<VerificationCommand>,
    /// Latest run per preset, newest first, with staleness.
    pub latest: Vec<RunView>,
    pub history: Vec<VerificationRun>,
    pub current_fingerprint: Option<String>,
    /// Why the current fingerprint could not be computed, if it could not.
    pub fingerprint_problem: Option<String>,
    pub running: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunView {
    #[serde(flatten)]
    pub run: VerificationRun,
    /// The artifact changed since this run: it is history, not current evidence.
    pub stale: bool,
}

pub struct VerificationService {
    db: Db,
    sink: Arc<dyn EventSink>,
    logs_dir: PathBuf,
    /// Cancel flags of tasks being verified.
    running: Mutex<HashMap<String, Arc<AtomicBool>>>,
}

impl VerificationService {
    pub fn new(db: Db, sink: Arc<dyn EventSink>, data_dir: &Path) -> Arc<Self> {
        Arc::new(Self {
            db,
            sink,
            logs_dir: data_dir.join("verification"),
            running: Mutex::new(HashMap::new()),
        })
    }

    pub fn is_running(&self, task_id: &str) -> bool {
        self.running
            .lock()
            .map(|r| r.contains_key(task_id))
            .unwrap_or(false)
    }

    /// The user asks to (re)run the checks (TDS §6.1: blocked/completed_unverified/failed →
    /// verifying). Returns once the task is verifying; the runs happen in the background.
    pub fn start(self: &Arc<Self>, task_id: &str) -> AppResult<Task> {
        let (task, project, presets) = self.load(task_id)?;
        if presets.is_empty() {
            return Err(AppError::InvalidInput(
                "this project has no verification presets".into(),
            ));
        }
        artifact_root(&project, &task)?;
        if self.is_running(task_id) {
            return Err(AppError::InvalidInput(
                "verification is already running".into(),
            ));
        }
        let task = self.db.with(|conn| {
            tasks::transition(
                conn,
                task_id,
                &TransitionRequest {
                    to: TaskStatus::Verifying,
                    actor: Actor::User,
                    note: None,
                    processes_stopped: true,
                },
            )
        })?;
        self.sink.task_updated(&task);
        self.spawn(task_id);
        Ok(task)
    }

    /// Accept a task without automatic evidence; the note is required (TDS §6.1).
    pub fn accept_manual(&self, task_id: &str, note: String) -> AppResult<Task> {
        let task = self.db.with(|conn| {
            tasks::transition(
                conn,
                task_id,
                &TransitionRequest {
                    to: TaskStatus::AcceptedManual,
                    actor: Actor::User,
                    note: Some(note),
                    processes_stopped: true,
                },
            )
        })?;
        self.sink.task_updated(&task);
        Ok(task)
    }

    /// The runtime already moved the task to `verifying` (primary session completed).
    pub fn start_after_session(self: &Arc<Self>, task_id: &str) {
        self.spawn(task_id);
    }

    pub fn cancel(&self, task_id: &str) -> AppResult<()> {
        let flag = self
            .running
            .lock()
            .ok()
            .and_then(|r| r.get(task_id).cloned())
            .ok_or_else(|| {
                AppError::InvalidInput("no verification is running for this task".into())
            })?;
        flag.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Runs that were in progress when AAOP quit cannot be trusted; tasks left `verifying` go
    /// back to `completed_unverified` (§12.1: never guess an outcome).
    pub fn recover(&self) -> AppResult<()> {
        let tasks = self.db.with(|conn| {
            conn.execute(
                "UPDATE verification_runs SET status = 'cancelled', ended_at = ?1,
                    summary = 'Interrupted by an app restart.'
                 WHERE status IN ('queued', 'running')",
                params![now_utc()],
            )?;
            let ids: Vec<String> = conn
                .prepare("SELECT id FROM tasks WHERE status = 'verifying'")?
                .query_map([], |r| r.get(0))?
                .collect::<Result<_, _>>()?;
            let mut out = Vec::new();
            for id in ids {
                out.push(tasks::transition(
                    conn,
                    &id,
                    &system(
                        TaskStatus::CompletedUnverified,
                        "Verification was interrupted by an app restart; run it again.",
                    ),
                )?);
            }
            Ok(out)
        })?;
        for task in tasks {
            self.sink.task_updated(&task);
        }
        Ok(())
    }

    pub fn view(&self, task_id: &str) -> AppResult<VerificationView> {
        let (task, project, presets) = self.load(task_id)?;
        let (current, problem) =
            match artifact_root(&project, &task).and_then(|root| fingerprint_of(&project, &root)) {
                Ok(fp) => (Some(fp.value), None),
                Err(e) => (None, Some(e.to_string())),
            };
        let (latest, history) = self.db.with(|conn| {
            Ok((
                verification::latest_runs(conn, task_id)?,
                verification::list_runs(conn, task_id)?,
            ))
        })?;
        let latest = latest
            .into_iter()
            .map(|run| RunView {
                stale: is_stale(&run, current.as_deref()),
                run,
            })
            .collect();
        Ok(VerificationView {
            presets,
            latest,
            history,
            current_fingerprint: current,
            fingerprint_problem: problem,
            running: self.is_running(task_id),
        })
    }

    fn load(&self, task_id: &str) -> AppResult<(Task, Project, Vec<VerificationCommand>)> {
        self.db.with(|conn| {
            let task = tasks::get(conn, task_id)?;
            let project_id = task
                .project_id
                .clone()
                .ok_or_else(|| AppError::InvalidInput("the task has no project".into()))?;
            let project = projects::get(conn, &project_id)?;
            let mut presets = verification::list_commands(conn, &project_id)?;
            // A plan step runs only the quick presets; slow ones (end-to-end) wait for the
            // milestone gate, where the plan branch runs them all (ADR-028).
            if crate::infrastructure::database::plans::step_for_task(conn, task_id)?.is_some() {
                presets.retain(|p| p.run_at == RunAt::EveryStep);
            }
            Ok((task, project, presets))
        })
    }

    fn spawn(self: &Arc<Self>, task_id: &str) {
        let flag = Arc::new(AtomicBool::new(false));
        if let Ok(mut running) = self.running.lock() {
            running.insert(task_id.to_owned(), Arc::clone(&flag));
        }
        let me = Arc::clone(self);
        let id = task_id.to_owned();
        std::thread::spawn(move || {
            if let Err(e) = me.run_all(&id, &flag) {
                eprintln!("AAOP verification failed for task {id}: {e}");
                let _ = me.finish_task(
                    &id,
                    system(
                        TaskStatus::CompletedUnverified,
                        &format!("Verification could not run: {e}"),
                    ),
                );
            }
            if let Ok(mut running) = me.running.lock() {
                running.remove(&id);
            }
            me.sink.verification_updated(&id);
        });
    }

    fn run_all(&self, task_id: &str, cancel: &AtomicBool) -> AppResult<()> {
        let (task, project, presets) = self.load(task_id)?;
        let root = artifact_root(&project, &task)?;
        let mut runs = Vec::new();
        for preset in &presets {
            if cancel.load(Ordering::SeqCst) {
                break;
            }
            let run = self.run_one(&task, &project, &root, preset, cancel)?;
            self.sink.verification_updated(task_id);
            runs.push(run);
        }
        let final_fp = fingerprint_of(&project, &root).ok();
        if let Some(fp) = &final_fp {
            self.db
                .with(|conn| record_artifact(conn, &task, &root, fp))?;
        }
        let request = if cancel.load(Ordering::SeqCst) {
            system(
                TaskStatus::CompletedUnverified,
                "Verification was cancelled.",
            )
        } else {
            evaluate(&presets, &runs, final_fp.as_ref().map(|f| f.value.as_str()))
        };
        self.finish_task(task_id, request)
    }

    fn finish_task(&self, task_id: &str, request: TransitionRequest) -> AppResult<()> {
        let task = self.db.with(|conn| {
            let current = tasks::get(conn, task_id)?;
            if current.status != TaskStatus::Verifying {
                return Ok(None); // cancelled by the user meanwhile
            }
            let event = match request.to {
                TaskStatus::Succeeded => "task.verification_passed",
                TaskStatus::Failed => "task.verification_failed",
                _ => "task.verification_finished",
            };
            let task = tasks::transition(conn, task_id, &request)?;
            let verdict = format!(
                "{} ({})",
                request.to,
                request.note.as_deref().unwrap_or("no details")
            );
            let runs: Vec<String> = verification::latest_runs(conn, task_id)?
                .into_iter()
                .map(|r| r.id)
                .collect();
            if let Err(e) =
                crate::application::checkpoints::record_verification(conn, &task, &verdict, &runs)
            {
                eprintln!("AAOP could not record the verdict in the checkpoint: {e}");
            }
            tasks::append_event(
                conn,
                task_id,
                event,
                &json!({ "to": request.to, "reason": request.note }),
                &now_utc(),
            )?;
            Ok(Some(task))
        })?;
        if let Some(task) = task {
            self.sink.task_updated(&task);
        }
        Ok(())
    }

    fn run_one(
        &self,
        task: &Task,
        project: &Project,
        root: &Path,
        preset: &VerificationCommand,
        cancel: &AtomicBool,
    ) -> AppResult<VerificationRun> {
        let run = self.db.with(|conn| {
            verification::insert_run(
                conn,
                &task.id,
                Some(&project.id),
                preset,
                &root.to_string_lossy(),
            )
        })?;
        self.sink.verification_updated(&task.id);
        let finish = |status: VerificationStatus,
                      exit: Option<i64>,
                      after: Option<&str>,
                      summary: &str| {
            self.db.with(|conn| {
                let done = verification::finish_run(conn, &run.id, status, exit, after, summary)?;
                append_event(
                    conn,
                    task,
                    "verification.completed",
                    &format!("{}: {}", preset.name, summary),
                    json!({ "run_id": done.id, "command": preset.name, "status": status, "exit_code": exit }),
                )?;
                Ok(done)
            })
        };

        // The working folder must stay inside the artifact (§11.3).
        let cwd = root.join(relative_path(&preset.relative_cwd)?);
        let canonical_root = root
            .canonicalize()
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let cwd = match cwd.canonicalize() {
            Ok(c) if c.starts_with(&canonical_root) => c,
            Ok(_) => {
                return finish(
                    VerificationStatus::EnvironmentFailure,
                    None,
                    None,
                    "the working folder is outside the task's files",
                );
            }
            Err(_) => {
                return finish(
                    VerificationStatus::EnvironmentFailure,
                    None,
                    None,
                    &format!("folder {} does not exist", preset.relative_cwd),
                );
            }
        };
        let env = launch_env();
        let Some(executable) = resolve_executable(&preset.executable, &env) else {
            return finish(
                VerificationStatus::EnvironmentFailure,
                None,
                None,
                &format!("{} was not found", preset.executable),
            );
        };

        let before = fingerprint_of(project, root)?;
        let dir = self.logs_dir.join(&run.id);
        std::fs::create_dir_all(&dir)
            .map_err(|e| AppError::Internal(format!("log folder: {e}")))?;
        let (out_path, err_path) = (dir.join("stdout.log"), dir.join("stderr.log"));
        self.db.with(|conn| {
            verification::mark_running(
                conn,
                &run.id,
                &before.value,
                &out_path.to_string_lossy(),
                &err_path.to_string_lossy(),
            )?;
            append_event(
                conn,
                task,
                "verification.started",
                &format!("{} started", preset.name),
                json!({ "run_id": run.id, "command": preset.name, "fingerprint": before.value }),
            )
        })?;
        self.sink.verification_updated(&task.id);

        let started = Instant::now();
        let mut command = Command::new(&executable);
        command
            .args(&preset.args)
            .current_dir(&cwd)
            .stdin(Stdio::null())
            .stdout(File::create(&out_path).map_err(|e| AppError::Internal(e.to_string()))?)
            .stderr(File::create(&err_path).map_err(|e| AppError::Internal(e.to_string()))?)
            .process_group(0);
        for (k, v) in &env {
            command.env(k, v);
        }
        let mut child = match command.spawn() {
            Ok(child) => child,
            Err(e) => {
                return finish(
                    VerificationStatus::EnvironmentFailure,
                    None,
                    None,
                    &format!("could not start {}: {e}", preset.executable),
                );
            }
        };
        let pgid = child.id();
        let deadline =
            started + Duration::from_secs(u64::try_from(preset.timeout_seconds).unwrap_or(600));
        let (exit, stopped): (Option<i32>, Option<VerificationStatus>) = loop {
            match child.try_wait() {
                Ok(Some(status)) => break (status.code(), None),
                Ok(None) => {
                    let why = if cancel.load(Ordering::SeqCst) {
                        Some(VerificationStatus::Cancelled)
                    } else if Instant::now() >= deadline {
                        Some(VerificationStatus::TimedOut)
                    } else {
                        None
                    };
                    if let Some(why) = why {
                        let _ = signal_group(pgid, Signal::SIGKILL);
                        let _ = child.wait();
                        break (None, Some(why));
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(e) => return Err(AppError::Process(format!("wait failed: {e}"))),
            }
        };
        let took = format!("{:.1}s", started.elapsed().as_secs_f64());
        let after = fingerprint_of(project, root).ok();
        let after_value = after.as_ref().map(|f| f.value.clone());
        let changed = after_value.as_deref() != Some(before.value.as_str());
        let (status, summary) = match (stopped, exit) {
            (Some(VerificationStatus::Cancelled), _) => (
                VerificationStatus::Cancelled,
                format!("cancelled after {took}"),
            ),
            (Some(_), _) => (
                VerificationStatus::TimedOut,
                format!("did not finish within {}s", preset.timeout_seconds),
            ),
            // Changing the files under test invalidates the evidence, whatever the exit code.
            (None, _) if changed => (
                VerificationStatus::MutatedArtifact,
                format!(
                    "changed files while running (exit {}); not evidence",
                    exit.map_or("?".into(), |c| c.to_string())
                ),
            ),
            (None, Some(0)) => (VerificationStatus::Passed, format!("exit 0 in {took}")),
            (None, Some(code)) => (VerificationStatus::Failed, format!("exit {code} in {took}")),
            (None, None) => (
                VerificationStatus::Failed,
                format!("killed by a signal after {took}"),
            ),
        };
        finish(
            status,
            exit.map(i64::from),
            after_value.as_deref(),
            &summary,
        )
    }
}

fn system(to: TaskStatus, note: &str) -> TransitionRequest {
    TransitionRequest {
        to,
        actor: Actor::System,
        note: Some(note.to_owned()),
        processes_stopped: true,
    }
}

/// The task verdict from one batch of runs (TDS §6.1, §11.1). Success needs every required
/// preset to pass on one and the same fingerprint, which is still the current one.
pub fn evaluate(
    presets: &[VerificationCommand],
    runs: &[VerificationRun],
    current: Option<&str>,
) -> TransitionRequest {
    let required: Vec<&VerificationCommand> = presets.iter().filter(|p| p.required).collect();
    if required.is_empty() {
        return system(
            TaskStatus::CompletedUnverified,
            "No preset is required, so nothing proves the task done.",
        );
    }
    let run_of = |p: &VerificationCommand| {
        runs.iter()
            .find(|r| r.command_id.as_deref() == Some(p.id.as_str()))
    };
    let mut passed_on = Vec::new();
    for preset in &required {
        let Some(run) = run_of(preset) else {
            return system(
                TaskStatus::CompletedUnverified,
                &format!("{} did not run.", preset.name),
            );
        };
        match run.status {
            VerificationStatus::EnvironmentFailure => {
                return system(
                    TaskStatus::Blocked,
                    &format!(
                        "Verification environment failure in {}: {}",
                        preset.name,
                        run.summary.as_deref().unwrap_or("")
                    ),
                );
            }
            VerificationStatus::Failed | VerificationStatus::TimedOut => {
                return system(
                    TaskStatus::Failed,
                    &format!(
                        "{} {}",
                        preset.name,
                        run.summary.as_deref().unwrap_or("failed")
                    ),
                );
            }
            VerificationStatus::Passed => passed_on.push(run.artifact_fingerprint.clone()),
            _ => {
                return system(
                    TaskStatus::CompletedUnverified,
                    &format!(
                        "{}: {}",
                        preset.name,
                        run.summary.as_deref().unwrap_or("no valid evidence")
                    ),
                );
            }
        }
    }
    let first = passed_on.first().cloned().flatten();
    let same = passed_on.iter().all(|fp| fp.is_some() && *fp == first);
    if same && first.as_deref() == current {
        system(
            TaskStatus::Succeeded,
            "All required checks passed on the current files.",
        )
    } else {
        system(
            TaskStatus::CompletedUnverified,
            "The files changed between checks; the passes are not evidence for one version.",
        )
    }
}

fn append_event(
    conn: &Connection,
    task: &Task,
    event_type: &str,
    summary: &str,
    payload: serde_json::Value,
) -> AppResult<()> {
    conn.execute(
        "INSERT INTO agent_events (id, session_id, task_id, provider, event_type, source,
            received_at, summary, payload_json)
         VALUES (?1, NULL, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            new_id(),
            task.id,
            Provider::System,
            event_type,
            EventSource::Verification,
            now_utc(),
            summary,
            payload.to_string()
        ],
    )?;
    Ok(())
}

/// The diff artifact under test, with the fingerprint it was verified at (TDS §5.9).
fn record_artifact(conn: &Connection, task: &Task, root: &Path, fp: &Fingerprint) -> AppResult<()> {
    conn.execute(
        "INSERT INTO artifacts (id, task_id, kind, name, uri_or_path, version_fingerprint,
            metadata_json, created_at)
         VALUES (?1, ?2, ?3, 'working tree diff', ?4, ?5, ?6, ?7)",
        params![
            new_id(),
            task.id,
            ArtifactKind::Diff,
            root.to_string_lossy(),
            fp.value,
            json!({ "head": fp.head, "diff_hash": fp.diff_hash, "untracked_files": fp.untracked.len(), "partial": fp.partial }).to_string(),
            now_utc()
        ],
    )?;
    Ok(())
}

/// A result is stale when it was evidence about other files than the current ones. Runs that
/// never produced evidence (mutated, cancelled, environment failure) are not "stale": their own
/// status already says they prove nothing.
pub fn is_stale(run: &VerificationRun, current: Option<&str>) -> bool {
    use VerificationStatus as V;
    if !matches!(run.status, V::Passed | V::Failed | V::TimedOut) {
        return false;
    }
    match (current, run.artifact_fingerprint.as_deref()) {
        (Some(now), Some(then)) => now != then,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(id: &str, required: bool) -> VerificationCommand {
        VerificationCommand {
            id: id.into(),
            project_id: "p".into(),
            name: id.into(),
            executable: "true".into(),
            args: vec![],
            relative_cwd: ".".into(),
            timeout_seconds: 60,
            required,
            run_at: RunAt::EveryStep,
            created_at: String::new(),
            updated_at: String::new(),
        }
    }

    fn run(id: &str, status: VerificationStatus, fp: &str) -> VerificationRun {
        VerificationRun {
            id: format!("r-{id}"),
            task_id: "t".into(),
            project_id: None,
            command_id: Some(id.into()),
            command_name: id.into(),
            argv: vec![],
            working_directory: "/w".into(),
            artifact_fingerprint: Some(fp.into()),
            artifact_fingerprint_after: Some(fp.into()),
            status,
            exit_code: None,
            stdout_log_path: None,
            stderr_log_path: None,
            started_at: None,
            ended_at: None,
            summary: Some("x".into()),
        }
    }

    #[test]
    fn verdicts_come_from_required_evidence_only() {
        use VerificationStatus as V;
        let presets = [preset("tests", true), preset("lint", false)];
        let ok = [
            run("tests", V::Passed, "fp1"),
            run("lint", V::Failed, "fp1"),
        ];
        assert_eq!(
            evaluate(&presets, &ok, Some("fp1")).to,
            TaskStatus::Succeeded,
            "optional failures do not block"
        );
        assert_eq!(
            evaluate(&presets, &ok, Some("fp2")).to,
            TaskStatus::CompletedUnverified,
            "stale pass"
        );
        assert_eq!(
            evaluate(&presets, &[run("tests", V::Failed, "fp1")], Some("fp1")).to,
            TaskStatus::Failed
        );
        assert_eq!(
            evaluate(&presets, &[run("tests", V::TimedOut, "fp1")], Some("fp1")).to,
            TaskStatus::Failed
        );
        assert_eq!(
            evaluate(
                &presets,
                &[run("tests", V::EnvironmentFailure, "fp1")],
                Some("fp1")
            )
            .to,
            TaskStatus::Blocked
        );
        assert_eq!(
            evaluate(
                &presets,
                &[run("tests", V::MutatedArtifact, "fp1")],
                Some("fp1")
            )
            .to,
            TaskStatus::CompletedUnverified
        );
        assert_eq!(
            evaluate(&presets, &[], Some("fp1")).to,
            TaskStatus::CompletedUnverified
        );
        assert_eq!(
            evaluate(&[preset("lint", false)], &[], None).to,
            TaskStatus::CompletedUnverified
        );
        let two = [preset("a", true), preset("b", true)];
        let drift = [run("a", V::Passed, "fp1"), run("b", V::Passed, "fp2")];
        assert_eq!(
            evaluate(&two, &drift, Some("fp2")).to,
            TaskStatus::CompletedUnverified,
            "passes on different files"
        );
    }

    #[test]
    fn presets_are_validated() {
        let ok = VerificationCommandInput {
            id: None,
            name: "tests".into(),
            executable: "pnpm".into(),
            args: vec!["test".into()],
            relative_cwd: "packages/web".into(),
            timeout_seconds: 600,
            required: true,
            run_at: RunAt::EveryStep,
        };
        assert!(validate_input(&ok).is_ok());
        for bad in [
            VerificationCommandInput {
                executable: "pnpm test && rm -rf /".into(),
                ..ok.clone()
            },
            VerificationCommandInput {
                executable: "sudo".into(),
                ..ok.clone()
            },
            VerificationCommandInput {
                relative_cwd: "../other".into(),
                ..ok.clone()
            },
            VerificationCommandInput {
                timeout_seconds: 0,
                ..ok.clone()
            },
            VerificationCommandInput {
                name: " ".into(),
                ..ok.clone()
            },
        ] {
            assert_eq!(
                validate_input(&bad).expect_err("invalid").code(),
                "invalid_input",
                "{bad:?}"
            );
        }
    }
}
