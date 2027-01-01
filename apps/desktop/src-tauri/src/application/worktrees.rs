//! Per-task Git worktrees and the project's setup preset (TDS §5.3, ADR-013).

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use rusqlite::params;
use serde_json::json;

use crate::domain::entities::{Project, WorktreeSetup};
use crate::domain::now_utc;
use crate::domain::task::Task;
use crate::error::{AppError, AppResult};
use crate::infrastructure::database::{Db, projects, tasks};
use crate::infrastructure::git;
use crate::infrastructure::process::{CommandSpec, run_command};

/// Output kept in the setup log per stream and command.
const LOG_TAIL: usize = 16 * 1024;

/// Rejects anything but plain relative paths, and commands without an executable.
pub fn validate_setup(setup: &WorktreeSetup) -> AppResult<()> {
    for path in &setup.copy_files {
        relative_path(path)?;
    }
    for command in &setup.setup_commands {
        if command.executable.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "a setup command has no executable".into(),
            ));
        }
        if command.executable.contains(char::is_whitespace)
            && !Path::new(&command.executable).is_absolute()
        {
            return Err(AppError::InvalidInput(format!(
                "{:?} looks like a shell command; give the executable and its arguments separately",
                command.executable
            )));
        }
    }
    if !(1..=3600).contains(&setup.timeout_seconds) {
        return Err(AppError::InvalidInput(
            "the timeout must be between 1 and 3600 seconds".into(),
        ));
    }
    Ok(())
}

pub(crate) fn relative_path(path: &str) -> AppResult<PathBuf> {
    let candidate = Path::new(path.trim());
    let ok = !path.trim().is_empty()
        && candidate
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if ok {
        Ok(candidate.to_path_buf())
    } else {
        Err(AppError::InvalidInput(format!(
            "{path:?} must be a path inside the project, like .env or config/local.json"
        )))
    }
}

/// `fix-login-test` from a task title; ASCII only, at most 32 characters.
pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
        if out.len() >= 32 {
            break;
        }
    }
    let out = out.trim_end_matches('-').to_owned();
    if out.is_empty() { "task".into() } else { out }
}

/// The last 6 hex digits of an id (UUIDv7 starts with the timestamp, so the tail varies more).
pub(crate) fn short_id(id: &str) -> String {
    let hex: String = id.chars().filter(char::is_ascii_hexdigit).collect();
    hex[hex.len().saturating_sub(6)..].to_owned()
}

/// Returns the directory the agent runs in. On the first launch it creates the worktree and
/// branch from the current HEAD; when the setup has not succeeded yet (`rerun_setup`) it applies
/// the project's preset. Fails with `SetupFailed` and leaves the log path on the task.
pub fn prepare_for_launch(
    db: &Db,
    data_dir: &Path,
    project: &Project,
    task: &Task,
    rerun_setup: bool,
    env: &[(std::ffi::OsString, std::ffi::OsString)],
) -> AppResult<PathBuf> {
    let root = PathBuf::from(&project.root_path);
    if let (Some(path), None) = (&task.worktree_path, &task.worktree_removed_at)
        && Path::new(path).is_dir()
        && !rerun_setup
    {
        return Ok(PathBuf::from(path));
    }
    let setup = db.with(|conn| projects::get_worktree_setup(conn, &project.id))?;
    let log_path = data_dir.join("setup-logs").join(format!("{}.log", task.id));
    if let Some(parent) = log_path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| AppError::Internal(format!("cannot create log folder: {e}")))?;
    }
    let mut log = SetupLog::open(&log_path)?;

    let worktree = match (&task.worktree_path, &task.worktree_removed_at) {
        (Some(path), None) if Path::new(path).is_dir() => PathBuf::from(path),
        _ => {
            let name = format!("{}-{}", slug(&task.contract.title), short_id(&task.id));
            let branch = format!("aaop/{name}");
            // A worktree removed earlier may have left its branch: carry on from it, with the
            // task's original base (ADR-030).
            let reuse = git::branch_exists(&root, &branch)?;
            let base = match (
                &task.start_from_ref,
                reuse.then_some(()).and(task.base_ref.as_ref()),
            ) {
                (_, Some(original)) => original.clone(),
                (Some(commit), None) => commit.clone(),
                (None, None) => git::head(&root)?,
            };
            let path = data_dir
                .join("worktrees")
                .join(short_id(&project.id))
                .join(&name);
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    AppError::Internal(format!("cannot create worktree folder: {e}"))
                })?;
            }
            log.line(&format!(
                "Creating worktree {} on branch {branch} from {base}",
                path.display()
            ));
            let created = if reuse {
                log.line(&format!("Branch {branch} exists; checking it out again."));
                git::worktree_add_existing(&root, &path, &branch)
            } else {
                git::worktree_add(&root, &path, &branch, &base)
            };
            if let Err(e) = created {
                log.line(&format!("FAILED: {e}"));
                record(db, task, &log_path)?;
                return Err(AppError::SetupFailed(format!(
                    "could not create the worktree: {e}"
                )));
            }
            let path_text = path.to_string_lossy().into_owned();
            db.with(|conn| {
                conn.execute(
                    "UPDATE tasks SET base_ref = ?2, branch_name = ?3, worktree_path = ?4,
                        worktree_removed_at = NULL, worktree_setup_log_path = ?5, updated_at = ?6
                     WHERE id = ?1",
                    params![
                        task.id,
                        base,
                        branch,
                        path_text,
                        log_path.to_string_lossy(),
                        now_utc()
                    ],
                )?;
                tasks::append_event(
                    conn,
                    &task.id,
                    "task.worktree_created",
                    &json!({ "base_ref": base, "branch": branch, "path": path_text }),
                    &now_utc(),
                )
            })?;
            path
        }
    };

    if let Err(e) = apply_setup(&setup, &root, &worktree, &mut log, env) {
        log.line(&format!("FAILED: {e}"));
        record(db, task, &log_path)?;
        return Err(AppError::SetupFailed(e.to_string()));
    }
    log.line("Setup finished.");
    record(db, task, &log_path)?;
    Ok(worktree)
}

fn record(db: &Db, task: &Task, log_path: &Path) -> AppResult<()> {
    db.with(|conn| {
        conn.execute(
            "UPDATE tasks SET worktree_setup_log_path = ?2, updated_at = ?3 WHERE id = ?1",
            params![task.id, log_path.to_string_lossy(), now_utc()],
        )?;
        Ok(())
    })
}

fn apply_setup(
    setup: &WorktreeSetup,
    root: &Path,
    worktree: &Path,
    log: &mut SetupLog,
    env: &[(std::ffi::OsString, std::ffi::OsString)],
) -> AppResult<()> {
    validate_setup(setup)?;
    let canonical_root = root
        .canonicalize()
        .map_err(|e| AppError::SetupFailed(format!("project root unavailable: {e}")))?;
    for rel in &setup.copy_files {
        let rel = relative_path(rel)?;
        let source = canonical_root.join(&rel).canonicalize().map_err(|_| {
            AppError::SetupFailed(format!("{} does not exist in the project", rel.display()))
        })?;
        // A symlink must not lead outside the project.
        if !source.starts_with(&canonical_root) || !source.is_file() {
            return Err(AppError::SetupFailed(format!(
                "{} is not a file inside the project",
                rel.display()
            )));
        }
        let target = worktree.join(&rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                AppError::SetupFailed(format!("cannot create {}: {e}", parent.display()))
            })?;
        }
        let bytes = std::fs::copy(&source, &target)
            .map_err(|e| AppError::SetupFailed(format!("cannot copy {}: {e}", rel.display())))?;
        // Names and sizes only: copied files often hold secrets.
        log.line(&format!("Copied {} ({bytes} bytes)", rel.display()));
    }
    let timeout = Duration::from_secs(u64::try_from(setup.timeout_seconds).unwrap_or(900));
    for command in &setup.setup_commands {
        let executable = resolve_executable(&command.executable, env).ok_or_else(|| {
            AppError::SetupFailed(format!("{} was not found", command.executable))
        })?;
        log.line(&format!(
            "$ {} {}",
            command.executable,
            command.args.join(" ")
        ));
        let args: Vec<std::ffi::OsString> = command.args.iter().map(Into::into).collect();
        let out = run_command(&CommandSpec {
            executable: &executable,
            args: &args,
            cwd: Some(worktree),
            env_overrides: env,
            timeout,
            capture_stderr: true,
        })?;
        log.block(&out.stdout);
        log.block(&out.stderr);
        if out.timed_out {
            return Err(AppError::SetupFailed(format!(
                "{} did not finish within {}s",
                command.executable, setup.timeout_seconds
            )));
        }
        if !out.success {
            return Err(AppError::SetupFailed(format!(
                "{} exited with code {}",
                command.executable,
                out.exit_code.map_or("unknown".into(), |c| c.to_string())
            )));
        }
        log.line("exit 0");
    }
    Ok(())
}

/// An absolute path as given, otherwise the first match on the launch PATH.
pub(crate) fn resolve_executable(
    name: &str,
    env: &[(std::ffi::OsString, std::ffi::OsString)],
) -> Option<PathBuf> {
    let candidate = Path::new(name);
    if candidate.is_absolute() {
        return candidate.is_file().then(|| candidate.to_path_buf());
    }
    let path = env
        .iter()
        .find(|(k, _)| k == "PATH")
        .map(|(_, v)| v.clone())
        .or_else(|| std::env::var_os("PATH"))?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

/// Removes the worktree after the user confirmed. The branch is kept (TDS ADR-013).
pub fn remove(db: &Db, project: &Project, task: &Task, force: bool) -> AppResult<Task> {
    remove_with(db, project, task, force, false).map(|(task, _)| task)
}

/// Where else a task's branch's commits may live: its base and, for a plan step, the plan
/// branch (ADR-030).
fn elsewhere(db: &Db, task: &Task) -> AppResult<Vec<String>> {
    let mut out: Vec<String> = task.base_ref.iter().cloned().collect();
    let plan_branch = db.with(|conn| {
        let Some(step) = crate::infrastructure::database::plans::step_for_task(conn, &task.id)?
        else {
            return Ok(None);
        };
        Ok(crate::infrastructure::database::plans::get(conn, &step.plan_id)?.branch_name)
    })?;
    out.extend(plan_branch);
    Ok(out)
}

/// Commits only on the task's branch; `None` when it has no branch or Git cannot tell.
fn branch_unique(db: &Db, project: &Project, task: &Task) -> Option<usize> {
    let branch = task.branch_name.as_deref()?;
    let others = elsewhere(db, task).ok()?;
    let others: Vec<&str> = others.iter().map(String::as_str).collect();
    git::unique_commits(Path::new(&project.root_path), branch, &others).ok()
}

/// As `remove`, and when `delete_branch` also deletes the task's branch if it holds nothing
/// that its base or the plan branch does not (ADR-030). Returns whether the branch went.
pub fn remove_with(
    db: &Db,
    project: &Project,
    task: &Task,
    force: bool,
    delete_branch: bool,
) -> AppResult<(Task, bool)> {
    let (Some(path), None) = (&task.worktree_path, &task.worktree_removed_at) else {
        return Err(AppError::InvalidInput("this task has no worktree".into()));
    };
    if task.status.is_active() || task.status == crate::domain::task::TaskStatus::Queued {
        return Err(AppError::InvalidInput(
            "stop the task before removing its worktree".into(),
        ));
    }
    let path = PathBuf::from(path);
    if path.is_dir() {
        let changes = git::changes_without_caches(&path)?;
        if changes > 0 && !force {
            return Err(AppError::WorktreeDirty(format!(
                "the worktree has {changes} uncommitted change(s); they would be lost"
            )));
        }
        // Caches do not count as changes, but Git still sees them: remove with force once the
        // user's own changes were checked.
        git::worktree_remove(Path::new(&project.root_path), &path, true)?;
    }
    let branch_deleted = match task.branch_name.as_deref() {
        Some(branch) if delete_branch && branch_unique(db, project, task) == Some(0) => {
            git::delete_branch(Path::new(&project.root_path), branch).is_ok()
        }
        _ => false,
    };
    let task = db.with(|conn| {
        let now = now_utc();
        conn.execute(
            "UPDATE tasks SET worktree_removed_at = ?2, updated_at = ?2 WHERE id = ?1",
            params![task.id, now],
        )?;
        tasks::append_event(
            conn,
            &task.id,
            "task.worktree_removed",
            &json!({
                "path": path.to_string_lossy(),
                "forced": force,
                "branch": task.branch_name,
                "branch_deleted": branch_deleted,
            }),
            &now,
        )?;
        tasks::get(conn, &task.id)
    })?;
    Ok((task, branch_deleted))
}

/// A task worktree as the project's Worktrees table shows it (ADR-013).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeInfo {
    pub task_id: String,
    /// Bytes on disk; `None` when it could not be measured in time.
    pub size_bytes: Option<u64>,
    /// Uncommitted changes (`git status` lines).
    pub changes: usize,
    /// Finished, merged if it is a plan step, and nothing uncommitted: it can go.
    pub safe: bool,
    /// Why it is not safe, when it is not.
    pub reason: Option<String>,
    /// Commits only on the task's branch (not in its base or the plan branch).
    pub unique_commits: Option<usize>,
    /// The branch holds nothing found nowhere else, so it can go with the worktree.
    pub branch_deletable: bool,
}

/// What removing several worktrees did.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoveReport {
    pub removed: Vec<String>,
    /// Tasks whose branch was deleted too.
    pub branches_deleted: Vec<String>,
    pub skipped: Vec<SkippedWorktree>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedWorktree {
    pub task_id: String,
    pub reason: String,
}

/// The size of a folder, files only, without following symlinks; `None` past the deadline.
pub fn folder_size(root: &Path, deadline: std::time::Instant) -> Option<u64> {
    let mut total = 0u64;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        if std::time::Instant::now() > deadline {
            return None;
        }
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let kind = meta.file_type();
            if kind.is_symlink() {
                continue;
            } else if kind.is_dir() {
                stack.push(entry.path());
            } else {
                total += meta.len();
            }
        }
    }
    Some(total)
}

/// Task states after which a worktree is no longer needed.
fn finished(status: crate::domain::task::TaskStatus) -> bool {
    use crate::domain::task::TaskStatus as S;
    matches!(status, S::Succeeded | S::AcceptedManual | S::Cancelled)
}

/// The project's task worktrees that are still on disk, with size and whether removing them
/// loses nothing. The plan branch's worktree (an `integration` task) is never listed.
pub fn report(db: &Db, project_id: &str) -> AppResult<Vec<WorktreeInfo>> {
    let project = db.with(|conn| projects::get(conn, project_id))?;
    let rows = db.with(|conn| {
        let mut stmt = conn.prepare(
            "SELECT id FROM tasks WHERE project_id = ?1 AND kind = 'work'
               AND worktree_path IS NOT NULL AND worktree_removed_at IS NULL
             ORDER BY created_at DESC",
        )?;
        let ids = stmt
            .query_map([project_id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut out = Vec::new();
        for id in ids {
            let task = tasks::get(conn, &id)?;
            let step = crate::infrastructure::database::plans::step_for_task(conn, &id)?;
            out.push((task, step.map(|s| s.status)));
        }
        Ok(out)
    })?;
    let deadline = std::time::Instant::now() + Duration::from_secs(20);
    Ok(rows
        .into_iter()
        .map(|(task, step)| {
            let path = PathBuf::from(task.worktree_path.clone().unwrap_or_default());
            let on_disk = path.is_dir();
            let changes = if on_disk {
                git::changes_without_caches(&path).unwrap_or(0)
            } else {
                0
            };
            let unique_commits = branch_unique(db, &project, &task);
            let size_bytes = if on_disk {
                folder_size(&path, deadline)
            } else {
                Some(0)
            };
            let reason = if task.status.is_active()
                || task.status == crate::domain::task::TaskStatus::Queued
            {
                Some("still running".to_owned())
            } else if !finished(task.status) {
                Some("not accepted yet".to_owned())
            } else if step.is_some_and(|s| !s.is_settled()) {
                Some("plan step not merged".to_owned())
            } else if changes > 0 {
                Some(format!("{changes} uncommitted change(s)"))
            } else {
                None
            };
            WorktreeInfo {
                task_id: task.id,
                size_bytes,
                changes,
                safe: reason.is_none(),
                reason,
                unique_commits,
                branch_deletable: unique_commits == Some(0),
            }
        })
        .collect())
}

/// Removes several worktrees, never forcing: one with changes, or a task still running, is
/// skipped with its reason. The plan branch's worktree is refused.
pub fn remove_many(
    db: &Db,
    project: &Project,
    task_ids: &[String],
    delete_branches: bool,
) -> AppResult<RemoveReport> {
    let mut out = RemoveReport::default();
    for id in task_ids {
        let task = db.with(|conn| tasks::get(conn, id));
        let outcome = match task {
            Ok(task) if task.project_id.as_deref() != Some(project.id.as_str()) => {
                Err("not a task of this project".to_owned())
            }
            Ok(task) if task.kind != crate::domain::task::TaskKind::Work => {
                Err("the plan branch's worktree is kept".to_owned())
            }
            Ok(task) => remove_with(db, project, &task, false, delete_branches)
                .map(|(_, deleted)| deleted)
                .map_err(|e| e.to_string()),
            Err(e) => Err(e.to_string()),
        };
        match outcome {
            Ok(deleted) => {
                out.removed.push(id.clone());
                if deleted {
                    out.branches_deleted.push(id.clone());
                }
            }
            Err(reason) => out.skipped.push(SkippedWorktree {
                task_id: id.clone(),
                reason,
            }),
        }
    }
    Ok(out)
}

/// Working-tree diff of the task against its base (TDS §5.9). Nothing is committed.
pub fn diff(task: &Task) -> AppResult<git::Diff> {
    match (
        &task.worktree_path,
        &task.base_ref,
        &task.worktree_removed_at,
    ) {
        (Some(path), Some(base), None) if Path::new(path).is_dir() => {
            git::diff(Path::new(path), base)
        }
        (_, _, Some(_)) => Err(AppError::InvalidInput("the worktree was removed".into())),
        _ => Err(AppError::InvalidInput(
            "this task has no worktree yet (it has not been launched in a Git project)".into(),
        )),
    }
}

struct SetupLog(std::fs::File);

impl SetupLog {
    fn open(path: &Path) -> AppResult<Self> {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map(Self)
            .map_err(|e| AppError::Internal(format!("cannot open setup log: {e}")))
    }

    fn line(&mut self, text: &str) {
        let _ = writeln!(self.0, "[{}] {text}", now_utc());
    }

    fn block(&mut self, text: &str) {
        let text = text.trim_end();
        if text.is_empty() {
            return;
        }
        let start = text.len().saturating_sub(LOG_TAIL);
        let start = (start..text.len())
            .find(|i| text.is_char_boundary(*i))
            .unwrap_or(0);
        if start > 0 {
            let _ = writeln!(self.0, "… (earlier output cut)");
        }
        let _ = writeln!(self.0, "{}", &text[start..]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::entities::SetupCommand;

    #[test]
    fn copy_paths_must_stay_inside_the_project() {
        for bad in ["../x", "/etc/passwd", "a/../../b", "", "  "] {
            let setup = WorktreeSetup {
                copy_files: vec![bad.into()],
                ..WorktreeSetup::default()
            };
            assert_eq!(
                validate_setup(&setup).expect_err(bad).code(),
                "invalid_input",
                "{bad:?}"
            );
        }
        let ok = WorktreeSetup {
            copy_files: vec![".env".into(), "config/local.json".into(), "./x".into()],
            setup_commands: vec![SetupCommand {
                executable: "pnpm".into(),
                args: vec!["install".into()],
            }],
            timeout_seconds: 600,
        };
        assert!(validate_setup(&ok).is_ok());
    }

    #[test]
    fn shell_strings_and_bad_timeouts_are_rejected() {
        let shell = WorktreeSetup {
            setup_commands: vec![SetupCommand {
                executable: "pnpm install && rm -rf /".into(),
                args: vec![],
            }],
            ..WorktreeSetup::default()
        };
        assert!(validate_setup(&shell).is_err());
        let timeout = WorktreeSetup {
            timeout_seconds: 0,
            ..WorktreeSetup::default()
        };
        assert!(validate_setup(&timeout).is_err());
    }

    #[test]
    fn slugs_are_short_and_safe() {
        assert_eq!(slug("Fix the login test!"), "fix-the-login-test");
        assert_eq!(slug("Đổi tên ✨"), "i-t-n");
        assert_eq!(slug("!!!"), "task");
        assert!(slug(&"a".repeat(100)).len() <= 32);
        assert_eq!(short_id("01a29840-1908-732a-8215-2616507e325d"), "7e325d");
    }
}
