//! A task is a conversation (ADR-021): each turn ends in `waiting_for_input`; the user sends a
//! follow-up (resumed conversation, not an extra attempt) or finishes the task, which runs its
//! checks.

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aaop_desktop_lib::application::sessions::{EventSink, LaunchInput, Supervisor};
use aaop_desktop_lib::application::verification::VerificationService;
use aaop_desktop_lib::application::{projects as project_service, tasks as task_service};
use aaop_desktop_lib::domain::entities::{AgentEvent, VerificationCommandInput};
use aaop_desktop_lib::domain::session::{AgentSession, Provider};
use aaop_desktop_lib::domain::task::{
    NewTask, PermissionPolicy, Task, TaskContract, TaskPriority, TaskStatus,
};
use aaop_desktop_lib::infrastructure::database::{
    self, Db, providers, sessions, tasks, verification,
};
use aaop_desktop_lib::providers::adapter_for;

const FAKE: &str = env!("CARGO_BIN_EXE_aaop-fake-provider");
const FAKE_CODEX: &str = env!("CARGO_BIN_EXE_aaop-fake-codex");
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
}

fn setup() -> Env {
    let dir = tempfile::tempdir().expect("tmp");
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).expect("repo");
    std::fs::write(repo.join("README.md"), "hi\n").expect("readme");
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.email", "fixture@example.invalid"],
        vec!["config", "user.name", "fixture"],
        vec!["add", "."],
        vec!["commit", "-q", "-m", "init"],
    ] {
        let out = Command::new("git")
            .args(&args)
            .current_dir(&repo)
            .output()
            .expect("git");
        assert!(out.status.success());
    }
    let db = Db::new(database::open(&dir.path().join("aaop.db")).expect("db"));
    let project_id = db
        .with(|conn| project_service::add(conn, &repo.to_string_lossy()))
        .expect("project")
        .id;
    for (provider, exe) in [(Provider::ClaudeCode, FAKE), (Provider::Codex, FAKE_CODEX)] {
        let probe = adapter_for(provider)
            .expect("adapter")
            .probe(Path::new(exe));
        db.with(|conn| {
            providers::upsert(
                conn,
                provider,
                exe,
                probe.version.as_deref(),
                probe.availability,
                &serde_json::to_value(&probe).expect("json"),
            )
        })
        .expect("installation");
    }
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
    }
}

impl Env {
    fn task(&self, provider: Provider, objective: &str, max_attempts: Option<i64>) -> String {
        self.db
            .with(|conn| {
                task_service::create(
                    conn,
                    NewTask {
                        project_id: Some(self.project_id.clone()),
                        contract: TaskContract {
                            title: "Conversation".into(),
                            description: String::new(),
                            objective: objective.into(),
                            constraints: vec![],
                            acceptance_criteria: vec![],
                            delivery_requirements: vec![],
                        },
                        priority: TaskPriority::Normal,
                        budget_max_attempts: max_attempts,
                        budget_max_duration_seconds: None,
                        budget_max_cost_usd: None,
                        permission_policy: PermissionPolicy::default(),
                        provider,
                    },
                )
            })
            .expect("task")
            .id
    }

    fn launch(&self, id: &str) {
        self.sup
            .launch(LaunchInput {
                project_id: self.project_id.clone(),
                task_id: Some(id.into()),
                prompt: String::new(),
                installation_id: None,
                resume: false,
            })
            .expect("launch");
    }

    fn get(&self, id: &str) -> Task {
        self.db.with(|conn| tasks::get(conn, id)).expect("task")
    }

    fn wait_for(&self, id: &str, want: TaskStatus) -> Task {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let t = self.get(id);
            if t.status == want && !self.verifier.is_running(id) {
                return t;
            }
            assert!(
                Instant::now() < deadline,
                "task is {:?} ({:?}), want {want:?}",
                t.status,
                t.status_reason
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn sessions(&self, id: &str) -> Vec<String> {
        self.db
            .with(|conn| {
                let mut stmt = conn.prepare(
                    "SELECT session_id FROM task_sessions WHERE task_id = ?1 ORDER BY linked_at",
                )?;
                let rows = stmt.query_map([id], |r| r.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .expect("sessions")
    }
}

fn argv_name(tag: &str) -> (String, std::path::PathBuf) {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let name = format!("aaop-conv-{tag}-{}-{nanos}.txt", std::process::id());
    let path = std::env::temp_dir().join(&name);
    (name, path)
}

#[test]
fn a_turn_waits_for_the_user_a_follow_up_resumes_and_finish_runs_the_checks() {
    let env = setup();
    env.db
        .with(|conn| {
            verification::save_command(
                conn,
                &env.project_id,
                &VerificationCommandInput {
                    id: None,
                    name: "second".into(),
                    executable: "test".into(),
                    args: vec!["-f".into(), "second.txt".into()],
                    relative_cwd: ".".into(),
                    timeout_seconds: 30,
                    required: true,
                    run_at: Default::default(),
                },
            )
        })
        .expect("preset");
    let id = env.task(Provider::ClaudeCode, "scenario=ok write=first.txt", Some(1));
    env.launch(&id);
    let after_first = env.wait_for(&id, TaskStatus::WaitingForInput);
    assert_eq!(after_first.attempts_used, 1);
    assert!(env.sup.finish("missing").is_err());

    // Follow-up: the same conversation, under a new session; not an extra attempt.
    assert!(
        env.sup.follow_up(&id, "  ").is_err(),
        "a follow-up needs words"
    );
    let first_id = env.sessions(&id)[0].clone();
    let first = env
        .db
        .with(|conn| sessions::get(conn, &first_id))
        .expect("first");
    let (name, path) = argv_name("follow");
    env.sup
        .follow_up(
            &id,
            &format!("Now the second file. scenario=ok write=second.txt argv={name}"),
        )
        .expect("follow up");
    assert!(
        env.sup.follow_up(&id, "again").is_err(),
        "only when the agent waits for you"
    );
    let after_second = env.wait_for(&id, TaskStatus::WaitingForInput);
    assert_eq!(
        after_second.attempts_used, 1,
        "a follow-up continues the attempt (max 1 still allows it)"
    );
    let argv = std::fs::read_to_string(&path).expect("argv");
    let _ = std::fs::remove_file(&path);
    let lines: Vec<&str> = argv.lines().collect();
    let at = lines
        .iter()
        .position(|l| *l == "--resume")
        .expect("--resume");
    assert_eq!(
        lines[at + 1],
        first.provider_session_id.as_deref().expect("id")
    );
    assert_eq!(lines[at + 2], "--fork-session");
    assert_eq!(env.sessions(&id).len(), 2);

    // Finish: the checks decide.
    let finished = env.sup.finish(&id).expect("finish");
    assert_eq!(finished.status, TaskStatus::Verifying);
    assert_eq!(
        env.wait_for(&id, TaskStatus::Succeeded).status,
        TaskStatus::Succeeded
    );
    assert!(env.sup.finish(&id).is_err(), "nothing to finish any more");
}

#[test]
fn without_presets_finish_leaves_the_task_unverified() {
    let env = setup();
    let id = env.task(Provider::ClaudeCode, "scenario=ok", None);
    env.launch(&id);
    env.wait_for(&id, TaskStatus::WaitingForInput);
    assert_eq!(
        env.sup.finish(&id).expect("finish").status,
        TaskStatus::CompletedUnverified
    );
}

#[test]
fn a_provider_that_cannot_resume_starts_over_from_the_checkpoint_with_the_request() {
    let env = setup();
    let id = env.task(Provider::Codex, "scenario=ok", None);
    env.launch(&id);
    env.wait_for(&id, TaskStatus::WaitingForInput);
    let (name, path) = argv_name("codex");
    env.sup
        .follow_up(&id, &format!("Add tests too. argv={name}"))
        .expect("follow up");
    env.wait_for(&id, TaskStatus::WaitingForInput);
    let argv = std::fs::read_to_string(&path).expect("argv");
    let _ = std::fs::remove_file(&path);
    assert!(!argv.contains("\nresume\n"), "no resume for Codex yet");
    assert!(
        argv.contains("Where the previous attempt left off"),
        "the checkpoint carries the context"
    );
    assert!(argv.contains("Follow-up request from the user:\nAdd tests too."));
}
