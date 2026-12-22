//! Milestone 2 integration tests: real detached processes (the fake provider), real log files,
//! real SQLite. TDS §17.2.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aaop_desktop_lib::application::sessions::{EventSink, LaunchInput, Supervisor};
use aaop_desktop_lib::application::{projects as project_service, tasks as task_service};
use aaop_desktop_lib::domain::entities::{AgentEvent, EventSource};
use aaop_desktop_lib::domain::session::{AgentSession, Provider, SessionStatus};
use aaop_desktop_lib::domain::task::{
    NewTask, PermissionPolicy, Task, TaskContract, TaskPriority, TaskStatus,
};
use aaop_desktop_lib::infrastructure::database::{self, Db, events, providers, sessions, tasks};
use aaop_desktop_lib::infrastructure::process::{self, ProcessIdentity};
use aaop_desktop_lib::providers::ProviderAdapter;
use aaop_desktop_lib::providers::claude_code::ClaudeCodeAdapter;

const FAKE: &str = env!("CARGO_BIN_EXE_aaop-fake-provider");
const TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Default)]
struct Collect {
    events: Mutex<Vec<AgentEvent>>,
    tasks: Mutex<Vec<(String, TaskStatus)>>,
    updates: Mutex<usize>,
}

impl EventSink for Collect {
    fn session_updated(&self, _: &AgentSession) {
        *self.updates.lock().expect("lock") += 1;
    }
    fn agent_event(&self, event: &AgentEvent) {
        self.events.lock().expect("lock").push(event.clone());
    }
    fn task_updated(&self, task: &Task) {
        self.tasks
            .lock()
            .expect("lock")
            .push((task.id.clone(), task.status));
    }
}

struct Env {
    dir: tempfile::TempDir,
    db: Db,
    sink: Arc<Collect>,
    sup: Arc<Supervisor>,
    project_id: String,
    installation_id: String,
}

fn setup() -> Env {
    setup_with_executable(Path::new(FAKE))
}

fn setup_with_executable(executable: &Path) -> Env {
    let dir = tempfile::tempdir().expect("tempdir");
    let project_dir = dir.path().join("project");
    std::fs::create_dir(&project_dir).expect("project dir");
    let db = Db::new(database::open(&dir.path().join("aaop.db")).expect("db"));
    let (project_id, installation_id) = db
        .with(|conn| {
            let project = project_service::add(conn, &project_dir.to_string_lossy())?;
            let probe = ClaudeCodeAdapter.probe(Path::new(FAKE));
            let installation = providers::upsert(
                conn,
                Provider::ClaudeCode,
                &executable.to_string_lossy(),
                probe.version.as_deref(),
                probe.availability,
                &serde_json::to_value(&probe).expect("probe json"),
            )?;
            Ok((project.id, installation.id))
        })
        .expect("seed");
    let sink = Arc::new(Collect::default());
    let sup = Supervisor::new(db.clone(), sink.clone(), dir.path());
    Env {
        dir,
        db,
        sink,
        sup,
        project_id,
        installation_id,
    }
}

impl Env {
    fn launch(&self, prompt: &str, task_id: Option<&str>) -> AgentSession {
        self.sup
            .launch(LaunchInput {
                project_id: self.project_id.clone(),
                task_id: task_id.map(str::to_owned),
                prompt: prompt.into(),
                installation_id: Some(self.installation_id.clone()),
                resume: false,
            })
            .expect("launch")
    }

    fn session(&self, id: &str) -> AgentSession {
        self.db
            .with(|conn| sessions::get(conn, id))
            .expect("session")
    }

    fn wait_for(&self, id: &str, done: impl Fn(&AgentSession) -> bool) -> AgentSession {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let s = self.session(id);
            if done(&s) {
                return s;
            }
            assert!(
                Instant::now() < deadline,
                "timed out; session is {:?}: {:?}",
                s.status,
                s.status_reason
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn wait_terminal(&self, id: &str) -> AgentSession {
        let s = self.wait_for(id, |s| {
            s.status.is_terminal() || s.status == SessionStatus::Unknown
        });
        // The watcher may still be emitting its last batch.
        let deadline = Instant::now() + TIMEOUT;
        while self.sup.is_watching(id) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
        }
        s
    }

    fn events(&self, id: &str) -> Vec<AgentEvent> {
        self.db
            .with(|conn| events::list_for_session(conn, id, 0, 10_000))
            .expect("events")
    }

    fn task(&self, objective: &str) -> String {
        self.db
            .with(|conn| {
                task_service::create(
                    conn,
                    NewTask {
                        project_id: Some(self.project_id.clone()),
                        contract: TaskContract {
                            title: "Fake task".into(),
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
}

fn types(events: &[AgentEvent]) -> Vec<&str> {
    events.iter().map(|e| e.event_type.as_str()).collect()
}

fn stdout_len(session: &AgentSession) -> i64 {
    let path = PathBuf::from(session.stdout_log_path.as_deref().expect("stdout path"));
    i64::try_from(std::fs::metadata(path).expect("stdout file").len()).expect("len")
}

fn assert_contiguous(events: &[AgentEvent]) {
    let seqs: Vec<i64> = events.iter().map(|e| e.sequence_no.expect("seq")).collect();
    let expected: Vec<i64> = (1..=i64::try_from(seqs.len()).expect("len")).collect();
    assert_eq!(
        seqs, expected,
        "sequence numbers must have no gaps or repeats"
    );
}

#[test]
fn successful_run_is_ingested_and_completed() {
    let env = setup();
    let launched = env.launch("scenario=ok", None);
    assert_eq!(launched.status, SessionStatus::Starting);
    assert!(launched.process_id.is_some());
    assert_eq!(launched.process_id, launched.process_group_id);

    let done = env.wait_terminal(&launched.id);
    assert_eq!(
        done.status,
        SessionStatus::Completed,
        "{:?}",
        done.status_reason
    );
    assert_eq!(done.exit_code, Some(0));
    assert_eq!(done.model_name.as_deref(), Some("fake-model"));
    assert!(done.ended_at.is_some());
    assert_eq!(done.stdout_offset, stdout_len(&done));

    let events = env.events(&done.id);
    assert_eq!(
        types(&events),
        [
            "session.started",
            "session.started",
            "tool.started",
            "tool.completed",
            "unknown.provider_event",
            "assistant.message",
            "session.completed",
        ]
    );
    assert_eq!(events[0].source, EventSource::App);
    assert_contiguous(&events);
    assert_eq!(env.sink.events.lock().expect("lock").len(), events.len());
    assert!(*env.sink.updates.lock().expect("lock") >= 2);
}

#[test]
fn task_launch_drives_the_task() {
    let env = setup();
    let task_id = env.task("scenario=ok do the thing");
    let launched = env.launch("", Some(&task_id));
    let running = env.db.with(|c| tasks::get(c, &task_id)).expect("task");
    assert!(
        matches!(
            running.status,
            TaskStatus::Running | TaskStatus::CompletedUnverified
        ),
        "{:?}",
        running.status
    );
    env.wait_terminal(&launched.id);
    let task = env.db.with(|c| tasks::get(c, &task_id)).expect("task");
    assert_eq!(
        task.status,
        TaskStatus::WaitingForInput,
        "no verification presets yet"
    );
    assert_eq!(task.attempts_used, 1);
    let events = env.events(&launched.id);
    assert!(
        events
            .iter()
            .skip(1)
            .all(|e| e.task_id.as_deref() == Some(task_id.as_str()))
    );
}

#[test]
fn provider_error_and_crash_are_failures() {
    let env = setup();
    // Sessions without a task share the project folder, so they run one after another.
    let error = env.launch("scenario=error_result", None);
    let error = env.wait_terminal(&error.id);
    let crash = env.launch("scenario=crash", None);
    let crash = env.wait_terminal(&crash.id);
    assert_eq!(error.status, SessionStatus::Failed);
    assert_eq!(error.exit_code, Some(1));
    assert_eq!(crash.status, SessionStatus::Failed);
    assert_eq!(crash.exit_code, Some(3));
    assert!(
        crash
            .status_reason
            .as_deref()
            .unwrap_or("")
            .contains("code 3")
    );
}

#[test]
fn malformed_stderr_partial_and_duplicate_lines() {
    let env = setup();
    let mut ids: Vec<String> = Vec::new();
    for scenario in ["malformed", "stderr", "partial", "duplicate"] {
        let id = env.launch(&format!("scenario={scenario}"), None).id;
        let s = env.wait_terminal(&id);
        assert_eq!(s.status, SessionStatus::Completed, "{:?}", s.status_reason);
        ids.push(id);
    }
    let malformed = env.events(&ids[0]);
    assert!(malformed.iter().any(|e| e.event_type == "provider.warning"));
    assert!(malformed.iter().any(|e| e.summary == "still here"));

    let stderr = env.events(&ids[1]);
    assert_eq!(
        stderr
            .iter()
            .filter(|e| e.source == EventSource::Stderr)
            .count(),
        2
    );

    let partial = env.events(&ids[2]);
    assert_eq!(
        partial.iter().filter(|e| e.summary == "split line").count(),
        1
    );

    let duplicate = env.events(&ids[3]);
    assert_eq!(
        duplicate
            .iter()
            .filter(|e| e.summary == "said twice")
            .count(),
        1
    );
    for id in &ids {
        assert_contiguous(&env.events(id));
    }
}

#[test]
fn interrupt_stops_the_process_group() {
    let env = setup();
    let task_id = env.task("scenario=hang wait forever");
    let launched = env.launch("", Some(&task_id));
    env.wait_for(&launched.id, |s| s.status == SessionStatus::Running);
    let pgid = u32::try_from(launched.process_group_id.expect("pgid")).expect("u32");
    assert!(process::group_exists(pgid));

    env.sup.interrupt(&launched.id).expect("interrupt");
    let done = env.wait_terminal(&launched.id);
    assert_eq!(done.status, SessionStatus::Interrupted);
    assert!(!process::group_exists(pgid), "process group must be gone");
    let events = env.events(&done.id);
    let stop = events
        .iter()
        .find(|e| e.event_type == "session.interrupted")
        .expect("stop event");
    assert_eq!(stop.payload["method"], "graceful");
    let task = env.db.with(|c| tasks::get(c, &task_id)).expect("task");
    assert_eq!(
        task.status,
        TaskStatus::WaitingForInput,
        "a stopped turn hands the task back (ADR-021)"
    );

    // A finished session cannot be stopped again.
    assert_eq!(
        env.sup.interrupt(&done.id).expect_err("again").code(),
        "invalid_input"
    );
}

#[test]
fn restart_while_running_reattaches_without_gaps_or_duplicates() {
    let env = setup();
    let launched = env.launch("scenario=slow count=15 delay=80", None);
    env.wait_for(&launched.id, |s| s.status == SessionStatus::Running);
    std::thread::sleep(Duration::from_millis(300));

    // "Quit" the app: watchers stop, the provider keeps writing.
    env.sup.detach_all();
    let before = env.events(&launched.id).len();
    std::thread::sleep(Duration::from_millis(400));
    let identity = ProcessIdentity::from_record(
        launched.process_id.expect("pid"),
        env.session(&launched.id).process_started_at.as_deref(),
    )
    .expect("identity");
    assert!(process::is_alive(identity), "the provider outlives the app");
    assert_eq!(
        env.events(&launched.id).len(),
        before,
        "nothing is ingested while detached"
    );

    // "Reopen" the app.
    let sink = Arc::new(Collect::default());
    let sup = Supervisor::new(env.db.clone(), sink, env.dir.path());
    assert_eq!(sup.recover().expect("recover"), 1);
    let deadline = Instant::now() + TIMEOUT;
    let done = loop {
        let s = env.session(&launched.id);
        if s.status.is_terminal() && !sup.is_watching(&launched.id) {
            break s;
        }
        assert!(Instant::now() < deadline, "timed out: {:?}", s.status);
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(
        done.status,
        SessionStatus::Completed,
        "{:?}",
        done.status_reason
    );
    assert_eq!(done.exit_code, None, "exit code is unknown after a restart");
    assert_eq!(done.stdout_offset, stdout_len(&done));

    let events = env.events(&launched.id);
    assert_contiguous(&events);
    let messages = events
        .iter()
        .filter(|e| e.event_type == "assistant.message")
        .count();
    assert_eq!(messages, 15, "every message exactly once");
    let recovery = events
        .iter()
        .find(|e| e.event_type == "recovery.reconciled")
        .expect("recovery event");
    assert_eq!(recovery.payload["action"], "reattached");
}

#[test]
fn restart_after_the_process_ended_finalizes_from_the_log() {
    let env = setup();
    let launched = env.launch("scenario=slow count=3 delay=150", None);
    env.wait_for(&launched.id, |s| s.status == SessionStatus::Running);
    env.sup.detach_all();
    let identity = ProcessIdentity::from_record(
        launched.process_id.expect("pid"),
        env.session(&launched.id).process_started_at.as_deref(),
    )
    .expect("identity");
    let deadline = Instant::now() + TIMEOUT;
    while process::is_alive(identity) {
        assert!(Instant::now() < deadline, "fake did not exit");
        std::thread::sleep(Duration::from_millis(50));
    }

    let sup = Supervisor::new(env.db.clone(), Arc::new(Collect::default()), env.dir.path());
    sup.recover().expect("recover");
    let done = env.session(&launched.id);
    assert_eq!(done.status, SessionStatus::Completed);
    let events = env.events(&launched.id);
    assert_contiguous(&events);
    assert_eq!(
        events
            .iter()
            .filter(|e| e.event_type == "assistant.message")
            .count(),
        3
    );
    let recovery = events
        .iter()
        .find(|e| e.event_type == "recovery.reconciled")
        .expect("recovery event");
    assert_eq!(recovery.payload["action"], "finalized_from_log");
}

#[test]
fn spawn_failure_is_recorded_as_a_failed_session() {
    let env = setup_with_executable(Path::new("/definitely/not/claude"));
    let err = env
        .sup
        .launch(LaunchInput {
            project_id: env.project_id.clone(),
            task_id: None,
            prompt: "hello".into(),
            installation_id: Some(env.installation_id.clone()),
            resume: false,
        })
        .expect_err("spawn must fail");
    assert_eq!(err.code(), "process_error");
    let recorded = env
        .db
        .with(|conn| sessions::list(conn, None, 10))
        .expect("list");
    assert_eq!(recorded.len(), 1, "the attempt is recorded before spawning");
    assert_eq!(recorded[0].status, SessionStatus::Failed);
}

#[test]
fn bad_input_is_rejected_before_anything_is_recorded() {
    let env = setup();
    for prompt in ["", "--dangerous", "scenario=ok"] {
        let input = LaunchInput {
            project_id: if prompt == "scenario=ok" {
                "missing".into()
            } else {
                env.project_id.clone()
            },
            task_id: None,
            prompt: prompt.into(),
            installation_id: Some(env.installation_id.clone()),
            resume: false,
        };
        assert!(env.sup.launch(input).is_err(), "{prompt:?}");
    }
    let recorded = env
        .db
        .with(|conn| sessions::list(conn, None, 10))
        .expect("list");
    assert!(recorded.is_empty());
}
