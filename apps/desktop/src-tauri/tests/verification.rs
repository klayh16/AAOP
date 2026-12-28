//! Milestone 5 integration tests: presets run on the task's worktree, results are bound to the
//! artifact fingerprint, and the task verdict comes from evidence only.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aaop_desktop_lib::application::sessions::{EventSink, LaunchInput, Supervisor};
use aaop_desktop_lib::application::verification::VerificationService;
use aaop_desktop_lib::application::{projects as project_service, tasks as task_service};
use aaop_desktop_lib::domain::entities::{
    AgentEvent, VerificationCommandInput, VerificationStatus,
};
use aaop_desktop_lib::domain::session::{AgentSession, Provider};
use aaop_desktop_lib::domain::task::{
    NewTask, PermissionPolicy, Task, TaskContract, TaskPriority, TaskStatus,
};
use aaop_desktop_lib::infrastructure::database::{self, Db, providers, tasks, verification};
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
    db: Db,
    sup: Arc<Supervisor>,
    verifier: Arc<VerificationService>,
    project_id: String,
    installation_id: String,
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git");
    assert!(out.status.success(), "git {args:?}");
}

fn setup() -> Env {
    let dir = tempfile::tempdir().expect("tempdir");
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).expect("repo");
    std::fs::write(repo.join("README.md"), "hello\n").expect("readme");
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.email", "fixture@example.invalid"],
        vec!["config", "user.name", "fixture"],
        vec!["config", "commit.gpgsign", "false"],
        vec!["add", "."],
        vec!["commit", "-q", "-m", "init"],
    ] {
        git(&repo, &args);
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
                &serde_json::to_value(&probe).expect("probe"),
            )?;
            Ok((project.id, installation.id))
        })
        .expect("seed");
    let data = dir.path().join("data");
    let sup = Supervisor::new(db.clone(), Arc::new(Quiet), &data);
    let verifier = VerificationService::new(db.clone(), Arc::new(Quiet), &data);
    sup.set_verifier(verifier.clone());
    Env {
        _dir: dir,
        db,
        sup,
        verifier,
        project_id,
        installation_id,
    }
}

impl Env {
    fn preset(&self, name: &str, exe: &str, args: &[&str], timeout: i64) -> String {
        self.db
            .with(|conn| {
                verification::save_command(
                    conn,
                    &self.project_id,
                    &VerificationCommandInput {
                        id: None,
                        name: name.into(),
                        executable: exe.into(),
                        args: args.iter().map(|a| (*a).to_owned()).collect(),
                        relative_cwd: ".".into(),
                        timeout_seconds: timeout,
                        required: true,
                        run_at: Default::default(),
                    },
                )
            })
            .expect("preset")
            .id
    }

    fn run_task(&self, objective: &str) -> String {
        let id = self
            .db
            .with(|conn| {
                task_service::create(
                    conn,
                    NewTask {
                        project_id: Some(self.project_id.clone()),
                        contract: TaskContract {
                            title: "Checked task".into(),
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
            .id;
        self.sup
            .launch(LaunchInput {
                project_id: self.project_id.clone(),
                task_id: Some(id.clone()),
                prompt: String::new(),
                installation_id: Some(self.installation_id.clone()),
                resume: false,
            })
            .expect("launch");
        id
    }

    fn task(&self, id: &str) -> Task {
        self.db.with(|conn| tasks::get(conn, id)).expect("task")
    }

    /// Waits until the task leaves running/verifying and verification is idle.
    fn settle(&self, id: &str) -> Task {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let t = self.task(id);
            // Tasks are conversations (ADR-021): these tests finish after the first turn.
            if t.status == TaskStatus::WaitingForInput {
                self.sup.finish(id).expect("finish");
                continue;
            }
            if !matches!(
                t.status,
                TaskStatus::Queued | TaskStatus::Running | TaskStatus::Verifying
            ) && !self.verifier.is_running(id)
            {
                return t;
            }
            assert!(Instant::now() < deadline, "task stuck in {:?}", t.status);
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn worktree(&self, id: &str) -> PathBuf {
        PathBuf::from(self.task(id).worktree_path.expect("worktree"))
    }
}

#[test]
fn passing_checks_succeed_and_become_stale_when_files_change() {
    let env = setup();
    env.preset("exists", "test", &["-f", "made.txt"], 30);
    let id = env.run_task("scenario=ok write=made.txt");
    let task = env.settle(&id);
    assert_eq!(
        task.status,
        TaskStatus::Succeeded,
        "{:?}",
        task.status_reason
    );

    let view = env.verifier.view(&id).expect("view");
    assert_eq!(view.latest.len(), 1);
    let run = &view.latest[0];
    assert_eq!(run.run.status, VerificationStatus::Passed);
    assert!(!run.stale);
    assert_eq!(run.run.artifact_fingerprint, view.current_fingerprint);
    assert_eq!(
        run.run.artifact_fingerprint,
        run.run.artifact_fingerprint_after
    );

    // An untracked file is part of the artifact: the pass is now history, not evidence.
    std::fs::write(env.worktree(&id).join("extra.txt"), "x").expect("extra");
    let view = env.verifier.view(&id).expect("view");
    assert!(view.latest[0].stale);
    assert_ne!(
        view.current_fingerprint,
        view.latest[0].run.artifact_fingerprint
    );
}

#[test]
fn failing_check_fails_the_task() {
    let env = setup();
    env.preset("exists", "test", &["-f", "missing.txt"], 30);
    let id = env.run_task("scenario=ok");
    let task = env.settle(&id);
    assert_eq!(task.status, TaskStatus::Failed);
    assert!(task.status_reason.unwrap_or_default().contains("exists"));
}

#[test]
fn a_check_that_changes_files_is_not_evidence() {
    let env = setup();
    env.preset("formatter", "touch", &["formatted.txt"], 30);
    let id = env.run_task("scenario=ok");
    let task = env.settle(&id);
    assert_eq!(task.status, TaskStatus::CompletedUnverified);
    let view = env.verifier.view(&id).expect("view");
    assert_eq!(
        view.latest[0].run.status,
        VerificationStatus::MutatedArtifact
    );
    assert!(
        !view.latest[0].stale,
        "no evidence, so not stale: its status already says so"
    );
    assert_ne!(
        view.latest[0].run.artifact_fingerprint,
        view.latest[0].run.artifact_fingerprint_after
    );
}

#[test]
fn environment_failure_blocks_and_a_fixed_preset_can_rerun() {
    let env = setup();
    let preset = env.preset("tests", "definitely-not-a-real-tool", &[], 30);
    let id = env.run_task("scenario=ok");
    let task = env.settle(&id);
    assert_eq!(
        task.status,
        TaskStatus::Blocked,
        "environment, not test failure"
    );
    assert_eq!(
        env.verifier.view(&id).expect("view").latest[0].run.status,
        VerificationStatus::EnvironmentFailure
    );

    env.db
        .with(|conn| {
            verification::save_command(
                conn,
                &env.project_id,
                &VerificationCommandInput {
                    id: Some(preset.clone()),
                    name: "tests".into(),
                    executable: "true".into(),
                    args: vec![],
                    relative_cwd: ".".into(),
                    timeout_seconds: 30,
                    required: true,
                    run_at: Default::default(),
                },
            )
        })
        .expect("fix");
    env.verifier.start(&id).expect("rerun from blocked");
    assert_eq!(env.settle(&id).status, TaskStatus::Succeeded);
}

#[test]
fn timeout_fails_and_cancel_leaves_the_task_unverified() {
    let env = setup();
    env.preset("slow", "sleep", &["5"], 1);
    let id = env.run_task("scenario=ok");
    let task = env.settle(&id);
    assert_eq!(task.status, TaskStatus::Failed);
    assert_eq!(
        env.verifier.view(&id).expect("view").latest[0].run.status,
        VerificationStatus::TimedOut
    );

    // Make the preset long and cancel a re-run (failed -> verifying is a user re-run).
    env.db
        .with(|conn| {
            conn.execute("UPDATE project_verification_commands SET timeout_seconds = 60, argv_json = '[\"30\"]'", [])?;
            Ok(())
        })
        .expect("slower");
    env.verifier.start(&id).expect("rerun");
    std::thread::sleep(Duration::from_millis(500));
    env.verifier.cancel(&id).expect("cancel");
    let task = env.settle(&id);
    assert_eq!(task.status, TaskStatus::CompletedUnverified);
    assert_eq!(
        env.verifier.view(&id).expect("view").latest[0].run.status,
        VerificationStatus::Cancelled
    );
}

#[test]
fn without_presets_the_task_is_completed_unverified_and_can_be_accepted_with_a_note() {
    let env = setup();
    let id = env.run_task("scenario=ok");
    assert_eq!(env.settle(&id).status, TaskStatus::CompletedUnverified);
    assert!(env.verifier.start(&id).is_err(), "nothing to run");
    use aaop_desktop_lib::domain::task::Actor;
    use aaop_desktop_lib::infrastructure::database::tasks::TransitionRequest;
    let accept = |note: Option<&str>| {
        env.db.with(|conn| {
            tasks::transition(
                conn,
                &id,
                &TransitionRequest {
                    to: TaskStatus::AcceptedManual,
                    actor: Actor::User,
                    note: note.map(str::to_owned),
                    processes_stopped: true,
                },
            )
        })
    };
    assert!(accept(Some("  ")).is_err(), "a note is required");
    let accepted = accept(Some("Checked the change by hand")).expect("accept");
    assert_eq!(accepted.status, TaskStatus::AcceptedManual);
}
