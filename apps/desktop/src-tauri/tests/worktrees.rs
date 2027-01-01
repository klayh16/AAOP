//! Milestone 3 integration tests: per-task worktrees, the setup preset, the in-place session
//! rule and the task diff, with real git and the fake provider (TDS ADR-013, §19 M3).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aaop_desktop_lib::application::sessions::{EventSink, LaunchInput, Supervisor};
use aaop_desktop_lib::application::{
    projects as project_service, tasks as task_service, worktrees,
};
use aaop_desktop_lib::domain::entities::{AgentEvent, SetupCommand, WorktreeSetup};
use aaop_desktop_lib::domain::session::{AgentSession, Provider, SessionStatus};
use aaop_desktop_lib::domain::task::{
    NewTask, PermissionPolicy, Task, TaskContract, TaskPriority, TaskStatus,
};
use aaop_desktop_lib::infrastructure::database::{self, Db, projects, providers, queries, tasks};
use aaop_desktop_lib::providers::ProviderAdapter;
use aaop_desktop_lib::providers::claude_code::ClaudeCodeAdapter;

const FAKE: &str = env!("CARGO_BIN_EXE_aaop-fake-provider");
const TIMEOUT: Duration = Duration::from_secs(30);

struct Quiet;
impl EventSink for Quiet {
    fn session_updated(&self, _: &AgentSession) {}
    fn agent_event(&self, _: &AgentEvent) {}
    fn task_updated(&self, _: &Task) {}
}

struct Env {
    _dir: tempfile::TempDir,
    repo: PathBuf,
    db: Db,
    sup: Arc<Supervisor>,
    project_id: String,
    installation_id: String,
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn setup(with_git: bool) -> Env {
    let dir = tempfile::tempdir().expect("tempdir");
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).expect("repo dir");
    std::fs::write(repo.join("README.md"), "hello\n").expect("readme");
    std::fs::write(repo.join(".env"), "API_TOKEN=do-not-log-me\n").expect("env");
    if with_git {
        std::fs::write(repo.join(".gitignore"), ".env\n").expect("gitignore");
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.email", "fixture@example.invalid"]);
        git(&repo, &["config", "user.name", "fixture"]);
        git(&repo, &["config", "commit.gpgsign", "false"]);
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "init"]);
    }
    let db = Db::new(database::open(&dir.path().join("aaop.db")).expect("db"));
    let (project_id, installation_id) = db
        .with(|conn| {
            let project = project_service::add(conn, &repo.to_string_lossy())?;
            let probe = ClaudeCodeAdapter.probe(Path::new(FAKE));
            let installation = providers::upsert(
                conn,
                Provider::ClaudeCode,
                FAKE,
                probe.version.as_deref(),
                probe.availability,
                &serde_json::to_value(&probe).expect("probe json"),
            )?;
            Ok((project.id, installation.id))
        })
        .expect("seed");
    let sup = Supervisor::new(db.clone(), Arc::new(Quiet), &dir.path().join("data"));
    Env {
        _dir: dir,
        repo,
        db,
        sup,
        project_id,
        installation_id,
    }
}

impl Env {
    fn set_preset(&self, setup: WorktreeSetup) {
        self.db
            .with(|conn| projects::set_worktree_setup(conn, &self.project_id, &setup))
            .expect("preset");
    }

    fn task(&self, title: &str, objective: &str) -> String {
        self.db
            .with(|conn| {
                task_service::create(
                    conn,
                    NewTask {
                        project_id: Some(self.project_id.clone()),
                        contract: TaskContract {
                            title: title.into(),
                            description: String::new(),
                            objective: objective.into(),
                            constraints: vec![],
                            acceptance_criteria: vec![],
                            delivery_requirements: vec![],
                        },
                        priority: TaskPriority::Normal,
                        budget_max_attempts: None,
                        budget_max_duration_seconds: None,
                        budget_max_cost_usd: None,
                        permission_policy: PermissionPolicy::default(),
                        provider: aaop_desktop_lib::domain::session::Provider::ClaudeCode,
                    },
                )
            })
            .expect("task")
            .id
    }

    fn launch(
        &self,
        task_id: Option<&str>,
        prompt: &str,
    ) -> Result<AgentSession, aaop_desktop_lib::error::AppError> {
        self.sup.launch(LaunchInput {
            project_id: self.project_id.clone(),
            task_id: task_id.map(str::to_owned),
            prompt: prompt.into(),
            installation_id: Some(self.installation_id.clone()),
            resume: false,
        })
    }

    fn get_task(&self, id: &str) -> Task {
        self.db.with(|conn| tasks::get(conn, id)).expect("task")
    }

    fn wait_task(&self, id: &str, status: TaskStatus) -> Task {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let t = self.get_task(id);
            if t.status == status {
                return t;
            }
            // Tasks are conversations (ADR-021): finish after the turn when a later state is wanted.
            if t.status == TaskStatus::WaitingForInput {
                self.sup.finish(id).expect("finish");
                continue;
            }
            assert!(
                Instant::now() < deadline,
                "task is {:?} ({:?})",
                t.status,
                t.status_reason
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn sessions_count(&self) -> usize {
        self.db
            .with(|conn| queries::session_items(conn, &queries::SessionFilter::default(), 100))
            .expect("sessions")
            .len()
    }
}

fn preset_copy_env_and_run(cmd: &str, args: &[&str]) -> WorktreeSetup {
    WorktreeSetup {
        copy_files: vec![".env".into()],
        setup_commands: vec![SetupCommand {
            executable: cmd.into(),
            args: args.iter().map(|a| (*a).to_owned()).collect(),
        }],
        timeout_seconds: 60,
    }
}

#[test]
fn two_tasks_in_one_repo_run_in_separate_worktrees() {
    let env = setup(true);
    env.set_preset(preset_copy_env_and_run("git", &["status", "--short"]));
    let a = env.task("Write A", "scenario=ok write=a.txt hold=400");
    let b = env.task("Write B", "scenario=ok write=b.txt hold=400");
    let sa = env.launch(Some(&a), "").expect("launch a");
    let sb = env
        .launch(Some(&b), "")
        .expect("launch b, at the same time");

    let ta = env.wait_task(&a, TaskStatus::CompletedUnverified);
    let tb = env.wait_task(&b, TaskStatus::CompletedUnverified);
    let wa = PathBuf::from(ta.worktree_path.clone().expect("worktree a"));
    let wb = PathBuf::from(tb.worktree_path.clone().expect("worktree b"));
    assert_ne!(wa, wb);
    assert_eq!(
        sa.working_directory.as_deref(),
        Some(wa.to_string_lossy().as_ref())
    );
    assert_eq!(
        sb.working_directory.as_deref(),
        Some(wb.to_string_lossy().as_ref())
    );
    assert!(
        ta.branch_name
            .as_deref()
            .unwrap_or("")
            .starts_with("aaop/write-a-")
    );
    assert_eq!(ta.base_ref, tb.base_ref);

    // Each agent wrote only into its own worktree; the main checkout is untouched.
    assert!(wa.join("a.txt").is_file() && !wa.join("b.txt").exists());
    assert!(wb.join("b.txt").is_file() && !wb.join("a.txt").exists());
    assert!(!env.repo.join("a.txt").exists() && !env.repo.join("b.txt").exists());
    // The preset copied .env before the agent started; the command ran.
    assert!(wa.join(".env").is_file() && wb.join(".env").is_file());
    let log = std::fs::read_to_string(ta.worktree_setup_log_path.clone().expect("log path"))
        .expect("log");
    assert!(log.contains("Copied .env"), "{log}");
    assert!(log.contains("$ git status --short"), "{log}");
    assert!(
        !log.contains("do-not-log-me"),
        "copied file contents are never logged"
    );

    // Diff: the untracked file only, and no commit anywhere.
    let diff = worktrees::diff(&ta).expect("diff");
    let paths: Vec<&str> = diff.files.iter().map(|f| f.path.as_str()).collect();
    assert_eq!(paths, ["a.txt"]);
    assert_eq!(diff.files[0].status, "untracked");
    assert!(diff.patch.contains("+written by session"));
    assert_eq!(
        git(&env.repo, &["rev-list", "--count", "--all"]).trim(),
        "1"
    );
}

#[test]
fn failing_setup_blocks_the_task_without_launching() {
    let env = setup(true);
    env.set_preset(preset_copy_env_and_run("false", &[]));
    let id = env.task("Blocked task", "scenario=ok");
    let err = env.launch(Some(&id), "").expect_err("setup fails");
    assert_eq!(err.code(), "worktree_setup_failed");
    let task = env.get_task(&id);
    assert_eq!(task.status, TaskStatus::Blocked);
    assert!(
        task.status_reason
            .as_deref()
            .unwrap_or("")
            .contains("worktree_setup_failed")
    );
    assert_eq!(env.sessions_count(), 0, "the agent is not launched");
    let log =
        std::fs::read_to_string(task.worktree_setup_log_path.clone().expect("log")).expect("log");
    assert!(log.contains("exited with code 1"), "{log}");

    // Fix the preset and relaunch: the setup runs again in the same worktree.
    env.set_preset(preset_copy_env_and_run("true", &[]));
    env.launch(Some(&id), "").expect("relaunch");
    let done = env.wait_task(&id, TaskStatus::CompletedUnverified);
    assert_eq!(done.worktree_path, task.worktree_path);
    assert_eq!(done.attempts_used, 2);
}

#[test]
fn non_git_project_allows_one_session_at_a_time() {
    let env = setup(false);
    let first = env.task("First", "scenario=hang");
    let second = env.task("Second", "scenario=ok");
    let running = env.launch(Some(&first), "").expect("first");
    let err = env
        .launch(Some(&second), "")
        .expect_err("second is refused");
    assert_eq!(err.code(), "project_busy");
    assert!(err.to_string().contains("not a Git repository"));
    assert_eq!(
        env.get_task(&second).status,
        TaskStatus::Ready,
        "the refused task is untouched"
    );
    assert!(
        env.get_task(&first).worktree_path.is_none(),
        "no worktree outside Git"
    );

    let deadline = Instant::now() + TIMEOUT;
    while env
        .db
        .with(|c| aaop_desktop_lib::infrastructure::database::sessions::get(c, &running.id))
        .expect("s")
        .status
        != SessionStatus::Running
    {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(50));
    }
    env.sup.interrupt(&running.id).expect("stop");
    // A stopped turn hands the task back to the user (ADR-021); the folder is free again.
    let deadline = Instant::now() + TIMEOUT;
    while env.get_task(&first).status != TaskStatus::WaitingForInput {
        assert!(
            Instant::now() < deadline,
            "{:?}",
            env.get_task(&first).status
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    env.launch(Some(&second), "").expect("free again");
    env.wait_task(&second, TaskStatus::CompletedUnverified);
}

#[test]
fn removing_a_worktree_needs_confirmation_for_changes_and_keeps_the_branch() {
    let env = setup(true);
    let id = env.task("Leave changes", "scenario=ok write=left.txt");
    env.launch(Some(&id), "").expect("launch");
    let task = env.wait_task(&id, TaskStatus::CompletedUnverified);
    let project = env
        .db
        .with(|c| projects::get(c, &env.project_id))
        .expect("project");

    let err = worktrees::remove(&env.db, &project, &task, false).expect_err("dirty");
    assert_eq!(err.code(), "worktree_dirty");
    let removed = worktrees::remove(&env.db, &project, &task, true).expect("forced");
    assert!(removed.worktree_removed_at.is_some());
    assert!(!Path::new(task.worktree_path.as_deref().expect("path")).exists());
    let branch = task.branch_name.clone().expect("branch");
    assert!(
        !git(&env.repo, &["branch", "--list", &branch])
            .trim()
            .is_empty(),
        "branch kept"
    );
    assert!(worktrees::diff(&removed).is_err());
}

#[test]
fn unassigned_sessions_in_a_git_project_share_the_root_one_at_a_time() {
    let env = setup(true);
    let first = env.launch(None, "scenario=hang").expect("first");
    assert_eq!(
        first.working_directory.as_deref(),
        Some(
            env.repo
                .canonicalize()
                .expect("canonical")
                .to_string_lossy()
                .as_ref()
        )
    );
    let err = env.launch(None, "scenario=ok").expect_err("busy");
    assert_eq!(err.code(), "project_busy");
    // A task still runs, in its own worktree.
    let id = env.task("Isolated", "scenario=ok");
    env.launch(Some(&id), "").expect("task launch");
    env.wait_task(&id, TaskStatus::CompletedUnverified);
    let deadline = Instant::now() + TIMEOUT;
    while env
        .db
        .with(|c| aaop_desktop_lib::infrastructure::database::sessions::get(c, &first.id))
        .expect("s")
        .status
        != SessionStatus::Running
    {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(50));
    }
    env.sup.interrupt(&first.id).expect("stop");
}

#[test]
fn finished_clean_worktrees_are_safe_to_clean_up_and_others_are_skipped() {
    let env = setup(true);
    let clean = env.task("Clean", "scenario=ok");
    let dirty = env.task("Dirty", "scenario=ok write=left.txt");
    let open = env.task("Open", "scenario=ok");
    for id in [&clean, &dirty, &open] {
        env.launch(Some(id), "").expect("launch");
        env.wait_task(id, TaskStatus::CompletedUnverified);
    }
    env.db
        .with(|c| {
            c.execute(
                "UPDATE tasks SET status = 'succeeded' WHERE id IN (?1, ?2)",
                [&clean, &dirty],
            )?;
            Ok(())
        })
        .expect("finish");
    let clean_path = env
        .db
        .with(|c| tasks::get(c, &clean))
        .expect("task")
        .worktree_path
        .expect("path");
    std::fs::write(Path::new(&clean_path).join("big.bin"), vec![0u8; 200_000]).expect("big");
    git(Path::new(&clean_path), &["add", "big.bin"]);
    git(Path::new(&clean_path), &["commit", "-q", "-m", "big"]);

    let report = worktrees::report(&env.db, &env.project_id).expect("report");
    let by = |id: &str| {
        report
            .iter()
            .find(|w| w.task_id == id)
            .expect("listed")
            .clone()
    };
    let c = by(&clean);
    assert!(c.safe, "{c:?}");
    assert!(c.size_bytes.unwrap_or(0) >= 200_000, "{c:?}");
    let d = by(&dirty);
    assert!(!d.safe && d.changes > 0, "{d:?}");
    assert!(d.reason.unwrap_or_default().contains("uncommitted"));
    let o = by(&open);
    assert_eq!(o.reason.as_deref(), Some("not accepted yet"));

    let project = env
        .db
        .with(|c| projects::get(c, &env.project_id))
        .expect("project");
    // The plan branch's worktree is never removed through here.
    env.db
        .with(|c| {
            c.execute(
                "UPDATE tasks SET kind = 'integration' WHERE id = ?1",
                [&open],
            )?;
            Ok(())
        })
        .expect("kind");
    let out = worktrees::remove_many(
        &env.db,
        &project,
        &[clean.clone(), dirty.clone(), open.clone()],
        false,
    )
    .expect("remove");
    assert_eq!(out.removed, std::slice::from_ref(&clean));
    let reasons: Vec<_> = out
        .skipped
        .iter()
        .map(|s| (s.task_id.as_str(), s.reason.clone()))
        .collect();
    assert!(
        reasons
            .iter()
            .any(|(id, r)| *id == dirty && r.contains("uncommitted")),
        "{reasons:?}"
    );
    assert!(
        reasons
            .iter()
            .any(|(id, r)| *id == open && r.contains("plan branch")),
        "{reasons:?}"
    );
    assert!(!Path::new(&clean_path).exists());
    let branch = env
        .db
        .with(|c| tasks::get(c, &clean))
        .expect("task")
        .branch_name
        .expect("branch");
    assert!(
        !git(&env.repo, &["branch", "--list", &branch])
            .trim()
            .is_empty(),
        "branch kept"
    );
    let after = worktrees::report(&env.db, &env.project_id).expect("report");
    assert!(
        after.iter().all(|w| w.task_id != clean),
        "removed ones leave the list"
    );
}

#[test]
fn a_branch_with_commits_of_its_own_is_kept() {
    let env = setup(true);
    let id = env.task("Own commit", "scenario=ok write=mine.txt");
    env.launch(Some(&id), "").expect("launch");
    let task = env.wait_task(&id, TaskStatus::CompletedUnverified);
    let wt = PathBuf::from(task.worktree_path.clone().expect("path"));
    git(&wt, &["add", "mine.txt"]);
    git(
        &wt,
        &[
            "-c",
            "user.email=t@l",
            "-c",
            "user.name=t",
            "commit",
            "-q",
            "-m",
            "mine",
        ],
    );
    env.db
        .with(|c| {
            c.execute("UPDATE tasks SET status = 'succeeded' WHERE id = ?1", [&id])?;
            Ok(())
        })
        .expect("finish");
    let report = worktrees::report(&env.db, &env.project_id).expect("report");
    let w = report.iter().find(|w| w.task_id == id).expect("listed");
    assert_eq!(w.unique_commits, Some(1));
    assert!(w.safe && !w.branch_deletable, "{w:?}");
    let project = env
        .db
        .with(|c| projects::get(c, &env.project_id))
        .expect("project");
    let out =
        worktrees::remove_many(&env.db, &project, std::slice::from_ref(&id), true).expect("remove");
    assert_eq!(out.removed, std::slice::from_ref(&id));
    assert!(
        out.branches_deleted.is_empty(),
        "its own commit keeps the branch"
    );
    let branch = task.branch_name.expect("branch");
    assert!(
        !git(&env.repo, &["branch", "--list", &branch])
            .trim()
            .is_empty()
    );
}

#[test]
fn a_task_launched_again_after_its_worktree_went_carries_on_from_its_branch() {
    let env = setup(true);
    let id = env.task("Again", "scenario=ok write=first.txt");
    env.launch(Some(&id), "").expect("launch");
    let task = env.wait_task(&id, TaskStatus::CompletedUnverified);
    let wt = PathBuf::from(task.worktree_path.clone().expect("path"));
    git(&wt, &["add", "first.txt"]);
    git(
        &wt,
        &[
            "-c",
            "user.email=t@l",
            "-c",
            "user.name=t",
            "commit",
            "-q",
            "-m",
            "first",
        ],
    );
    let project = env
        .db
        .with(|c| projects::get(c, &env.project_id))
        .expect("project");
    let removed = worktrees::remove(&env.db, &project, &task, false).expect("remove");
    assert!(removed.worktree_removed_at.is_some());
    env.db
        .with(|c| {
            c.execute("UPDATE tasks SET status = 'failed' WHERE id = ?1", [&id])?;
            Ok(())
        })
        .expect("retryable");
    env.launch(Some(&id), "scenario=ok").expect("launch again");
    let again = env.wait_task(&id, TaskStatus::CompletedUnverified);
    let wt2 = PathBuf::from(again.worktree_path.clone().expect("path"));
    assert!(
        wt2.join("first.txt").exists(),
        "the earlier commit is there"
    );
    assert_eq!(again.branch_name, task.branch_name);
    assert_eq!(again.base_ref, task.base_ref, "the original base is kept");
}
