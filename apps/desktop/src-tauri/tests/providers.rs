//! Milestone 8 integration tests: Codex and Gemini CLI sessions go through the same supervisor,
//! verification, recovery and checkpoints as Claude Code (fake CLIs speaking the published
//! schemas; see `docs/provider-notes/`).

use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aaop_desktop_lib::application::sessions::{EventSink, LaunchInput, Supervisor};
use aaop_desktop_lib::application::verification::VerificationService;
use aaop_desktop_lib::application::{projects as project_service, tasks as task_service};
use aaop_desktop_lib::domain::entities::{AgentEvent, VerificationCommandInput};
use aaop_desktop_lib::domain::session::{AgentSession, Provider, SessionStatus};
use aaop_desktop_lib::domain::task::{
    NewTask, PermissionPolicy, Task, TaskContract, TaskPriority, TaskStatus,
};
use aaop_desktop_lib::infrastructure::database::{
    self, Db, checkpoints, events, providers, sessions, tasks, verification,
};
use aaop_desktop_lib::providers::adapter_for;

const FAKE_CODEX: &str = env!("CARGO_BIN_EXE_aaop-fake-codex");
const FAKE_GEMINI: &str = env!("CARGO_BIN_EXE_aaop-fake-gemini");
const TIMEOUT: Duration = Duration::from_secs(30);

struct Quiet;
impl EventSink for Quiet {
    fn session_updated(&self, _: &AgentSession) {}
    fn agent_event(&self, _: &AgentEvent) {}
    fn task_updated(&self, _: &Task) {}
}

struct Env {
    dir: tempfile::TempDir,
    db: Db,
    sup: Arc<Supervisor>,
    verifier: Arc<VerificationService>,
    project_id: String,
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
        git(&repo, &args);
    }
    let db = Db::new(database::open(&dir.path().join("aaop.db")).expect("db"));
    let project_id = db
        .with(|conn| project_service::add(conn, &repo.to_string_lossy()))
        .expect("project")
        .id;
    for (provider, exe) in [
        (Provider::Codex, FAKE_CODEX),
        (Provider::GeminiCli, FAKE_GEMINI),
    ] {
        let probe = adapter_for(provider)
            .expect("adapter")
            .probe(Path::new(exe));
        assert_eq!(
            probe.availability,
            aaop_desktop_lib::domain::entities::Availability::Available,
            "{provider}: {:?}",
            probe.problem
        );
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
        dir,
        db,
        sup,
        verifier,
        project_id,
    }
}

impl Env {
    fn task(&self, provider: Provider, objective: &str) -> String {
        self.db
            .with(|conn| {
                task_service::create(
                    conn,
                    NewTask {
                        project_id: Some(self.project_id.clone()),
                        contract: TaskContract {
                            title: format!("{provider} task"),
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
                        provider,
                    },
                )
            })
            .expect("task")
            .id
    }

    fn launch(&self, task: &str, resume: bool) -> aaop_desktop_lib::error::AppResult<AgentSession> {
        self.sup.launch(LaunchInput {
            project_id: self.project_id.clone(),
            task_id: Some(task.into()),
            prompt: String::new(),
            installation_id: None,
            resume,
        })
    }

    fn settle(&self, id: &str) -> Task {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let t = self.db.with(|conn| tasks::get(conn, id)).expect("task");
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
            assert!(Instant::now() < deadline, "stuck in {:?}", t.status);
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn session(&self, id: &str) -> AgentSession {
        self.db
            .with(|conn| sessions::get(conn, id))
            .expect("session")
    }

    fn events(&self, id: &str) -> Vec<AgentEvent> {
        self.db
            .with(|conn| events::list_for_session(conn, id, 0, 1000))
            .expect("events")
    }

    fn preset(&self) {
        self.db
            .with(|conn| {
                verification::save_command(
                    conn,
                    &self.project_id,
                    &VerificationCommandInput {
                        id: None,
                        name: "made".into(),
                        executable: "test".into(),
                        args: vec!["-f".into(), "made.txt".into()],
                        relative_cwd: ".".into(),
                        timeout_seconds: 30,
                        required: true,
                        run_at: Default::default(),
                    },
                )
            })
            .expect("preset");
    }
}

#[test]
fn codex_and_gemini_tasks_run_verify_and_leave_a_checkpoint_like_claude() {
    let env = setup();
    env.preset();
    for provider in [Provider::Codex, Provider::GeminiCli] {
        let id = env.task(provider, "scenario=ok write=made.txt");
        let s = env.launch(&id, false).expect("launch");
        let task = env.settle(&id);
        assert_eq!(
            task.status,
            TaskStatus::Succeeded,
            "{provider}: {:?}",
            task.status_reason
        );
        let session = env.session(&s.id);
        assert_eq!(session.provider, provider);
        assert_eq!(session.status, SessionStatus::Completed);
        assert!(
            session.provider_session_id.is_some(),
            "{provider}: id from the first event or pre-assigned"
        );
        let kinds: Vec<String> = env
            .events(&s.id)
            .into_iter()
            .map(|e| e.event_type)
            .collect();
        assert!(
            kinds.contains(&"session.started".to_owned()),
            "{provider}: {kinds:?}"
        );
        assert!(
            kinds.iter().any(|k| k == "tool.completed"),
            "{provider}: {kinds:?}"
        );
        assert!(kinds.contains(&"session.completed".to_owned()));
        let cp = env
            .db
            .with(|conn| checkpoints::latest(conn, &id))
            .expect("cp")
            .expect("checkpoint");
        assert!(
            cp.confirmed
                .iter()
                .any(|e| e.text.starts_with("Last session: completed")),
            "{provider}"
        );
        assert!(
            cp.confirmed
                .iter()
                .any(|e| e.text.starts_with("Verification: succeeded")),
            "{provider}"
        );
    }
    // Codex reports its checkpoint block in the final agent message.
    let codex_task = env
        .db
        .with(|conn| tasks::list(conn, &Default::default()))
        .expect("tasks")
        .into_iter()
        .find(|t| t.provider == Provider::Codex)
        .expect("codex task");
    let cp = env
        .db
        .with(|conn| checkpoints::latest(conn, &codex_task.id))
        .expect("cp")
        .expect("checkpoint");
    assert!(cp.confirmed.iter().any(|e| e.text == "codex did it"));
}

#[test]
fn provider_failures_and_missing_logins_fail_with_the_reason() {
    let env = setup();
    for (provider, scenario) in [
        (Provider::Codex, "error"),
        (Provider::Codex, "crash"),
        (Provider::Codex, "not_logged_in"),
        (Provider::GeminiCli, "error"),
        (Provider::GeminiCli, "crash"),
        (Provider::GeminiCli, "not_logged_in"),
    ] {
        let id = env.task(provider, &format!("scenario={scenario}"));
        let s = env.launch(&id, false).expect("launch");
        let task = env.settle(&id);
        assert_eq!(task.status, TaskStatus::Failed, "{provider} {scenario}");
        let session = env.session(&s.id);
        assert_eq!(
            session.status,
            SessionStatus::Failed,
            "{provider} {scenario}: {:?}",
            session.status_reason
        );
        if scenario == "not_logged_in" {
            let all: String = env
                .events(&s.id)
                .iter()
                .map(|e| e.summary.clone())
                .collect::<Vec<_>>()
                .join(" | ");
            let hint = if provider == Provider::Codex {
                "could not be refreshed"
            } else {
                "Auth method"
            };
            assert!(
                all.contains(hint),
                "{provider}: the reason reaches the timeline: {all}"
            );
        }
    }
}

#[test]
fn a_codex_session_survives_an_app_restart_and_resume_is_refused_honestly() {
    let env = setup();
    let id = env.task(Provider::Codex, "scenario=hang");
    let s = env.launch(&id, false).expect("launch");
    let deadline = Instant::now() + TIMEOUT;
    while env.session(&s.id).status != SessionStatus::Running {
        assert!(Instant::now() < deadline, "never running");
        std::thread::sleep(Duration::from_millis(50));
    }
    env.sup.detach_all();
    let sup = Supervisor::new(
        env.db.clone(),
        Arc::new(Quiet),
        &env.dir.path().join("data"),
    );
    assert_eq!(sup.recover().expect("recover"), 1);
    assert!(sup.is_watching(&s.id), "re-attached to the Codex process");
    assert!(
        env.session(&s.id).provider_session_id.is_some(),
        "thread id read from thread.started"
    );
    sup.interrupt(&s.id).expect("stop");
    let deadline = Instant::now() + TIMEOUT;
    while !env.session(&s.id).status.is_terminal() {
        assert!(Instant::now() < deadline, "not stopped");
        std::thread::sleep(Duration::from_millis(50));
    }
    // Resume is documented for Codex but not verified, so AAOP does not offer it.
    let err = env.launch(&id, true).expect_err("resume refused");
    assert!(err.to_string().contains("Codex cannot resume"), "{err}");
}

#[test]
fn a_task_cannot_run_on_another_providers_installation() {
    let env = setup();
    let id = env.task(Provider::GeminiCli, "scenario=ok");
    let codex = env
        .db
        .with(|conn| providers::list(conn))
        .expect("list")
        .into_iter()
        .find(|i| i.provider == Provider::Codex)
        .expect("codex");
    let err = env
        .sup
        .launch(LaunchInput {
            project_id: env.project_id.clone(),
            task_id: Some(id),
            prompt: String::new(),
            installation_id: Some(codex.id),
            resume: false,
        })
        .expect_err("mismatch");
    assert!(err.to_string().contains("runs on Gemini CLI"), "{err}");
}
