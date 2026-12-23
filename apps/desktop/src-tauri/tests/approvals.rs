//! Milestone 4 integration tests: the permission bridge end to end with the fake provider (acting
//! as Claude Code), the real helper (the app binary in helper mode) and the real socket.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use aaop_desktop_lib::application::approvals::{ApprovalService, UserChoice};
use aaop_desktop_lib::application::projects as project_service;
use aaop_desktop_lib::application::sessions::{BridgeSettings, EventSink, LaunchInput, Supervisor};
use aaop_desktop_lib::domain::entities::{
    AgentEvent, Approval, ApprovalScope, ApprovalStatus, DecisionSource,
};
use aaop_desktop_lib::domain::session::{AgentSession, Provider, SessionStatus};
use aaop_desktop_lib::domain::task::{
    NewTask, PermissionPolicy, Task, TaskContract, TaskPriority, TaskStatus,
};
use aaop_desktop_lib::infrastructure::database::approvals::{self, ApprovalFilter};
use aaop_desktop_lib::infrastructure::database::{self, Db, events, providers, sessions, tasks};
use aaop_desktop_lib::infrastructure::ipc::{self, IpcServer};
use aaop_desktop_lib::providers::ProviderAdapter;
use aaop_desktop_lib::providers::claude_code::ClaudeCodeAdapter;
use aaop_desktop_lib::providers::claude_code::permission_mcp::{
    TIMEOUT_MESSAGE, UNAVAILABLE_MESSAGE,
};

const FAKE: &str = env!("CARGO_BIN_EXE_aaop-fake-provider");
const APP: &str = env!("CARGO_BIN_EXE_aaop-desktop");
const TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Default)]
struct Collect {
    approvals: Mutex<Vec<(String, ApprovalStatus, bool)>>,
}
impl EventSink for Collect {
    fn session_updated(&self, _: &AgentSession) {}
    fn agent_event(&self, _: &AgentEvent) {}
    fn task_updated(&self, _: &Task) {}
    fn approval_updated(&self, a: &Approval, new_request: bool) {
        self.approvals
            .lock()
            .expect("lock")
            .push((a.id.clone(), a.status, new_request));
    }
}

struct Env {
    _dir: tempfile::TempDir,
    data: PathBuf,
    socket: PathBuf,
    db: Db,
    sink: Arc<Collect>,
    sup: Arc<Supervisor>,
    service: Arc<ApprovalService>,
    server: Option<IpcServer>,
    project_id: String,
    installation_id: String,
}

/// `serve_ipc = false` simulates AAOP being closed: nobody listens on the socket.
fn setup(serve_ipc: bool) -> Env {
    // Socket paths are limited to 104 bytes on macOS, so stay under /tmp.
    let dir = tempfile::Builder::new()
        .prefix("aaop-it-")
        .tempdir_in("/tmp")
        .expect("tempdir");
    let data = dir.path().join("d");
    let project_dir = dir.path().join("p");
    std::fs::create_dir_all(&project_dir).expect("project");
    let socket = data.join("ipc").join("aaop.sock");
    let db = Db::new(database::open(&dir.path().join("aaop.db")).expect("db"));
    let (project_id, installation_id) = db
        .with(|conn| {
            let project = project_service::add(conn, &project_dir.to_string_lossy())?;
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
    let sink = Arc::new(Collect::default());
    let service = ApprovalService::new(db.clone(), sink.clone());
    let server = serve_ipc.then(|| ipc::serve(&socket, service.clone()).expect("ipc"));
    let sup = Supervisor::with_bridge(
        db.clone(),
        sink.clone(),
        &data,
        BridgeSettings {
            socket: socket.clone(),
            helper_executable: PathBuf::from(APP),
        },
    );
    Env {
        _dir: dir,
        data,
        socket,
        db,
        sink,
        sup,
        service,
        server,
        project_id,
        installation_id,
    }
}

impl Env {
    fn task(&self, objective: &str, timeout_seconds: u32) -> String {
        // Through the repository: the API would refuse a timeout this short.
        self.db
            .with(|conn| {
                tasks::insert(
                    conn,
                    &NewTask {
                        project_id: Some(self.project_id.clone()),
                        contract: TaskContract {
                            title: "Needs permission".into(),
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
                        permission_policy: PermissionPolicy {
                            approval_timeout_seconds: timeout_seconds,
                            ..PermissionPolicy::default()
                        },
                        provider: aaop_desktop_lib::domain::session::Provider::ClaudeCode,
                    },
                )
            })
            .expect("task")
            .id
    }

    fn launch(&self, task_id: &str) -> AgentSession {
        self.sup
            .launch(LaunchInput {
                project_id: self.project_id.clone(),
                task_id: Some(task_id.into()),
                prompt: String::new(),
                installation_id: Some(self.installation_id.clone()),
                resume: false,
            })
            .expect("launch")
    }

    fn approvals(&self) -> Vec<Approval> {
        self.db
            .with(|conn| approvals::list(conn, &ApprovalFilter::default(), 50))
            .expect("approvals")
    }

    fn wait_pending(&self, n: usize) -> Vec<Approval> {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let pending: Vec<Approval> = self
                .approvals()
                .into_iter()
                .filter(|a| a.status == ApprovalStatus::Pending)
                .collect();
            if pending.len() >= n {
                return pending;
            }
            assert!(Instant::now() < deadline, "no pending approval");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn session(&self, id: &str) -> AgentSession {
        self.db
            .with(|conn| sessions::get(conn, id))
            .expect("session")
    }

    fn wait_session_done(&self, id: &str) -> AgentSession {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let s = self.session(id);
            if s.status.is_terminal() && !self.sup.is_watching(id) {
                return s;
            }
            assert!(Instant::now() < deadline, "session is {:?}", s.status);
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn tool_results(&self, session_id: &str) -> Vec<AgentEvent> {
        self.db
            .with(|conn| events::list_for_session(conn, session_id, 0, 1000))
            .expect("events")
            .into_iter()
            .filter(|e| e.event_type == "tool.completed" || e.event_type == "tool.failed")
            .collect()
    }

    fn worktree(&self, session: &AgentSession) -> PathBuf {
        PathBuf::from(session.working_directory.clone().expect("cwd"))
    }
}

#[test]
fn allow_reaches_the_agent_and_the_session_waits_meanwhile() {
    let env = setup(true);
    let task_id = env.task("scenario=ok ask=Bash", 60);
    let launched = env.launch(&task_id);
    assert_eq!(
        launched.permission_bridge,
        aaop_desktop_lib::domain::task::PermissionBridge::AaopMcp
    );
    let mcp = std::fs::read_to_string(
        env.data
            .join("sessions")
            .join(&launched.id)
            .join("mcp.json"),
    )
    .expect("mcp.json");
    assert!(mcp.contains("--aaop-permission-mcp"));

    let pending = env.wait_pending(1);
    let a = &pending[0];
    assert_eq!(a.tool_name.as_deref(), Some("Bash"));
    assert_eq!(a.operation_payload["input"]["command"], "touch asked1.txt");
    assert_eq!(a.task_id.as_deref(), Some(task_id.as_str()));
    assert_eq!(
        env.session(&launched.id).status,
        SessionStatus::WaitingForApproval
    );
    let task = env.db.with(|c| tasks::get(c, &task_id)).expect("task");
    assert_eq!(task.status, TaskStatus::WaitingForApproval);

    let decided = env
        .service
        .decide(&a.id, UserChoice::Allow, ApprovalScope::Once, None)
        .expect("allow");
    assert_eq!(decided.decision_source, Some(DecisionSource::User));
    let done = env.wait_session_done(&launched.id);
    assert_eq!(done.status, SessionStatus::Completed);
    assert!(
        env.worktree(&done).join("asked1.txt").is_file(),
        "the allowed command ran"
    );
    assert_eq!(
        env.tool_results(&launched.id)[0].event_type,
        "tool.completed"
    );
    let task = env.db.with(|c| tasks::get(c, &task_id)).expect("task");
    assert_eq!(
        task.status,
        TaskStatus::WaitingForInput,
        "the turn ended; the user decides next"
    );
    assert!(
        env.sink
            .approvals
            .lock()
            .expect("lock")
            .iter()
            .any(|(_, s, new)| *s == ApprovalStatus::Pending && *new)
    );
}

#[test]
fn deny_message_reaches_the_agent() {
    let env = setup(true);
    let task_id = env.task("scenario=ok ask=Bash", 60);
    let launched = env.launch(&task_id);
    let a = env.wait_pending(1).remove(0);
    env.service
        .decide(
            &a.id,
            UserChoice::Deny,
            ApprovalScope::Session,
            Some("Do not touch files."),
        )
        .expect("deny");
    let done = env.wait_session_done(&launched.id);
    assert!(!env.worktree(&done).join("asked1.txt").exists());
    let result = &env.tool_results(&launched.id)[0];
    assert_eq!(result.event_type, "tool.failed");
    assert!(result.summary.contains("Do not touch files."));
    let stored = env.approvals().remove(0);
    assert_eq!(stored.status, ApprovalStatus::Rejected);
    assert_eq!(
        stored.scope,
        ApprovalScope::Once,
        "a denial never covers the session"
    );
}

#[test]
fn no_decision_in_time_is_a_recorded_deny() {
    let env = setup(true);
    let task_id = env.task("scenario=ok ask=Bash", 3);
    let launched = env.launch(&task_id);
    env.wait_pending(1);
    let done = env.wait_session_done(&launched.id);
    assert_eq!(done.status, SessionStatus::Completed);
    assert!(
        env.tool_results(&launched.id)[0]
            .summary
            .contains(TIMEOUT_MESSAGE)
    );
    assert_eq!(
        env.service.expire_due().expect("sweep"),
        0,
        "the session end already closed it"
    );
    let stored = env.approvals().remove(0);
    assert!(
        matches!(
            stored.status,
            ApprovalStatus::Expired | ApprovalStatus::Cancelled
        ),
        "{:?}",
        stored.status
    );
}

#[test]
fn timeout_expires_the_request_and_resumes_the_session_at_once() {
    let env = setup(true);
    let task_id = env.task("scenario=ok ask=Bash hold=2500", 2);
    let launched = env.launch(&task_id);
    env.wait_pending(1);
    let deadline = Instant::now() + TIMEOUT;
    let stored = loop {
        let a = env.approvals().remove(0);
        if a.status != ApprovalStatus::Pending {
            break a;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(stored.status, ApprovalStatus::Expired);
    assert_eq!(stored.decision_source, Some(DecisionSource::Timeout));
    // The agent is still finishing (hold=2500): it is running again, not paused.
    assert_eq!(env.session(&launched.id).status, SessionStatus::Running);
    env.wait_session_done(&launched.id);
}

#[test]
fn sweeper_expires_requests_left_over_from_a_previous_run() {
    let env = setup(true);
    let task_id = env.task("scenario=hang ask=Bash", 60);
    let launched = env.launch(&task_id);
    let a = env.wait_pending(1).remove(0);
    // Pretend the deadline passed while AAOP was closed.
    env.db
        .with(|conn| {
            conn.execute(
                "UPDATE approvals SET timeout_at = '2000-01-01T00:00:00.000Z' WHERE id = ?1",
                [&a.id],
            )?;
            Ok(())
        })
        .expect("backdate");
    assert_eq!(env.service.expire_due().expect("sweep"), 1);
    assert_eq!(env.approvals().remove(0).status, ApprovalStatus::Expired);
    assert_eq!(env.session(&launched.id).status, SessionStatus::Running);
    let task = env.db.with(|c| tasks::get(c, &task_id)).expect("task");
    assert_eq!(task.status, TaskStatus::Running);
    // The helper still holds the call until its own deadline; stop the session to end the test.
    env.sup.interrupt(&launched.id).expect("stop");
    let done = env.wait_session_done(&launched.id);
    assert_eq!(done.status, SessionStatus::Interrupted);
}

#[test]
fn with_aaop_closed_the_request_is_denied_at_once_and_recorded_after_restart() {
    let env = setup(false);
    let task_id = env.task("scenario=ok ask=Bash", 60);
    let started = Instant::now();
    let launched = env.launch(&task_id);
    let done = env.wait_session_done(&launched.id);
    assert!(
        started.elapsed() < Duration::from_secs(15),
        "denied, not hung"
    );
    assert_eq!(done.status, SessionStatus::Completed);
    assert!(
        env.tool_results(&launched.id)[0]
            .summary
            .contains(UNAVAILABLE_MESSAGE)
    );
    // The watcher saw the denial in the log and recorded it.
    let recorded = env.approvals();
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].status, ApprovalStatus::Rejected);
    assert_eq!(
        recorded[0].decision_source,
        Some(DecisionSource::AppUnavailable)
    );
    assert_eq!(recorded[0].tool_name.as_deref(), Some("Bash"));
    assert_eq!(
        recorded[0].operation_payload["input"]["command"],
        "touch asked1.txt"
    );
}

#[test]
fn restart_while_waiting_reconnects_without_a_second_approval() {
    let mut env = setup(true);
    let task_id = env.task("scenario=ok ask=Bash", 60);
    let launched = env.launch(&task_id);
    let first = env.wait_pending(1).remove(0);

    // "Quit" AAOP: the listener and its connections go away; the helper keeps retrying.
    env.server.take().expect("server").stop();
    std::thread::sleep(Duration::from_millis(800));
    // "Reopen" AAOP.
    let service = ApprovalService::new(env.db.clone(), env.sink.clone());
    let _server = ipc::serve(&env.socket, service.clone()).expect("ipc again");
    std::thread::sleep(Duration::from_millis(1_500));
    assert_eq!(env.approvals().len(), 1, "same request id, same approval");

    service
        .decide(&first.id, UserChoice::Allow, ApprovalScope::Once, None)
        .expect("allow");
    let done = env.wait_session_done(&launched.id);
    assert!(env.worktree(&done).join("asked1.txt").is_file());
}

#[test]
fn allow_for_session_covers_later_calls_of_the_same_tool() {
    let env = setup(true);
    let task_id = env.task("scenario=ok ask=Bash asks=2", 60);
    let launched = env.launch(&task_id);
    let a = env.wait_pending(1).remove(0);
    env.service
        .decide(&a.id, UserChoice::Allow, ApprovalScope::Session, None)
        .expect("allow");
    let done = env.wait_session_done(&launched.id);
    let cwd = env.worktree(&done);
    assert!(cwd.join("asked1.txt").is_file() && cwd.join("asked2.txt").is_file());
    let all = env.approvals();
    assert_eq!(all.len(), 2);
    assert!(
        all.iter()
            .any(|x| x.decision_source == Some(DecisionSource::Policy))
    );
    assert_eq!(
        all.iter()
            .filter(|x| x.decision_source == Some(DecisionSource::User))
            .count(),
        1
    );
}

#[test]
fn denial_while_closed_is_recorded_when_the_session_already_ended_at_restart() {
    let env = setup(false);
    let task_id = env.task("scenario=ok ask=Bash", 60);
    let launched = env.launch(&task_id);
    // AAOP "quits" right away: no watcher sees the denial while it happens.
    env.sup.detach_all();
    let deadline = Instant::now() + TIMEOUT;
    let pid = launched.process_id.expect("pid");
    let identity = aaop_desktop_lib::infrastructure::process::ProcessIdentity::from_record(
        pid,
        env.session(&launched.id).process_started_at.as_deref(),
    )
    .expect("identity");
    while aaop_desktop_lib::infrastructure::process::is_alive(identity) {
        assert!(Instant::now() < deadline, "fake did not finish");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(env.approvals().is_empty());
    // "Reopen" AAOP: startup reconciliation reads the log.
    let sup = Supervisor::new(env.db.clone(), env.sink.clone(), &env.data);
    sup.recover().expect("recover");
    let recorded = env.approvals();
    assert_eq!(recorded.len(), 1);
    assert_eq!(
        recorded[0].decision_source,
        Some(DecisionSource::AppUnavailable)
    );
    assert_eq!(env.session(&launched.id).status, SessionStatus::Completed);
}

#[test]
fn low_mode_allows_a_safe_request_without_the_user() {
    use aaop_desktop_lib::domain::approval_rules::AutoMode;
    use aaop_desktop_lib::infrastructure::database::approval_rules;
    let env = setup(true);
    env.db
        .with(|conn| approval_rules::set_auto_mode(conn, &env.project_id, AutoMode::Low))
        .expect("mode");
    let task_id = env.task("scenario=ok ask=Bash", 60);
    let launched = env.launch(&task_id);
    let done = env.wait_session_done(&launched.id);
    assert!(env.worktree(&done).join("asked1.txt").is_file());
    let all = env.approvals();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].status, ApprovalStatus::Approved);
    assert_eq!(all[0].decision_source, Some(DecisionSource::Auto));
    assert!(
        all[0]
            .decision_note
            .as_deref()
            .unwrap_or("")
            .starts_with("Allowed automatically")
    );
}

#[test]
fn an_always_ask_rule_keeps_the_request_for_the_user() {
    use aaop_desktop_lib::domain::approval_rules::{AutoMode, RuleKind};
    use aaop_desktop_lib::domain::entities::RiskLevel;
    use aaop_desktop_lib::infrastructure::database::approval_rules;
    let env = setup(true);
    env.db
        .with(|conn| {
            approval_rules::set_auto_mode(conn, &env.project_id, AutoMode::Low)?;
            approval_rules::add(conn, None, RuleKind::Ask, "touch*", Some("test"))?;
            Ok(())
        })
        .expect("rules");
    let task_id = env.task("scenario=ok ask=Bash", 60);
    let launched = env.launch(&task_id);
    let a = env.wait_pending(1).remove(0);
    assert_eq!(a.risk_level, RiskLevel::High);
    env.service
        .decide(&a.id, UserChoice::Allow, ApprovalScope::Once, None)
        .expect("allow");
    env.wait_session_done(&launched.id);
}
