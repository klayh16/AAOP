//! Milestone 7 integration tests: checkpoints, fresh relaunch and resume, stall suggestions and
//! recovery when the evidence is incomplete (TDS §5.12, §6.1, §12).

use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aaop_desktop_lib::application::checkpoints::{self, CheckpointEdit};
use aaop_desktop_lib::application::sessions::{EventSink, LaunchInput, Supervisor};
use aaop_desktop_lib::application::stalls;
use aaop_desktop_lib::application::{projects as project_service, tasks as task_service};
use aaop_desktop_lib::domain::entities::{AgentEvent, CheckpointSource};
use aaop_desktop_lib::domain::session::{AgentSession, Provider, SessionStatus};
use aaop_desktop_lib::domain::task::{
    NewTask, PermissionPolicy, Task, TaskContract, TaskPriority, TaskStatus,
};
use aaop_desktop_lib::infrastructure::database::{
    self, Db, checkpoints as repo, events, providers, sessions, tasks,
};
use aaop_desktop_lib::infrastructure::process;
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
    dir: tempfile::TempDir,
    db: Db,
    sup: Arc<Supervisor>,
    project_id: String,
    installation_id: String,
}

fn setup() -> Env {
    let dir = tempfile::tempdir().expect("tempdir");
    let project_dir = dir.path().join("project");
    std::fs::create_dir(&project_dir).expect("project");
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
    let sup = Supervisor::new(db.clone(), Arc::new(Quiet), dir.path());
    Env {
        dir,
        db,
        sup,
        project_id,
        installation_id,
    }
}

impl Env {
    fn task(&self, objective: &str) -> String {
        self.db
            .with(|conn| {
                task_service::create(
                    conn,
                    NewTask {
                        project_id: Some(self.project_id.clone()),
                        contract: TaskContract {
                            title: "Recovery task".into(),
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
        task_id: &str,
        prompt: &str,
        resume: bool,
    ) -> aaop_desktop_lib::error::AppResult<AgentSession> {
        self.sup.launch(LaunchInput {
            project_id: self.project_id.clone(),
            task_id: Some(task_id.to_owned()),
            prompt: prompt.into(),
            installation_id: Some(self.installation_id.clone()),
            resume,
        })
    }

    fn task_now(&self, id: &str) -> Task {
        self.db.with(|conn| tasks::get(conn, id)).expect("task")
    }

    fn session(&self, id: &str) -> AgentSession {
        self.db
            .with(|conn| sessions::get(conn, id))
            .expect("session")
    }

    fn wait<T>(&self, mut f: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(v) = f() {
                return v;
            }
            assert!(Instant::now() < deadline, "timed out");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn settle(&self, task_id: &str) -> Task {
        self.wait(|| {
            let t = self.task_now(task_id);
            // Tasks are conversations (ADR-021): these tests finish after the turn.
            if t.status == TaskStatus::WaitingForInput {
                self.sup.finish(task_id).expect("finish");
                return None;
            }
            (!matches!(
                t.status,
                TaskStatus::Queued | TaskStatus::Running | TaskStatus::Verifying
            ))
            .then_some(t)
        })
    }
}

fn argv_file(tag: &str) -> (String, std::path::PathBuf) {
    let name = format!("aaop-m7-{tag}-{}.txt", uuid_like());
    let path = std::env::temp_dir().join(&name);
    (name, path)
}

fn uuid_like() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    format!("{}-{nanos}", std::process::id())
}

#[test]
fn a_finished_run_leaves_a_checkpoint_the_next_fresh_session_reads() {
    let env = setup();
    let id = env.task("scenario=checkpoint");
    env.launch(&id, "", false).expect("launch");
    assert_eq!(env.settle(&id).status, TaskStatus::CompletedUnverified);

    let cp = env
        .db
        .with(|conn| repo::latest(conn, &id))
        .expect("latest")
        .expect("checkpoint");
    assert_eq!(cp.version, 1);
    assert!(cp.confirmed.iter().any(
        |e| e.source == CheckpointSource::App && e.text.starts_with("Last session: completed")
    ));
    let agent: Vec<&str> = cp
        .confirmed
        .iter()
        .filter(|e| e.source == CheckpointSource::Agent)
        .map(|e| e.text.as_str())
        .collect();
    assert_eq!(agent, ["parser handles empty input"]);
    assert_eq!(cp.rejected_hypotheses[0].text, "the cache is stale");
    assert_eq!(cp.next_steps[0].text, "add a test for unicode");
    assert_eq!(cp.unverified[0].text, "is the limit 10 or 20?");
    assert!(cp.artifact_refs.iter().any(|r| r.starts_with("session:")));

    // The user confirms the agent's claim and adds a note: a new version, sources honest.
    let mut edit = CheckpointEdit {
        confirmed: cp.confirmed.clone(),
        rejected_hypotheses: cp.rejected_hypotheses.clone(),
        next_steps: cp.next_steps.clone(),
        unverified: vec![],
    };
    for e in &mut edit.confirmed {
        if e.source == CheckpointSource::Agent {
            e.source = CheckpointSource::User;
        }
    }
    edit.next_steps
        .push(aaop_desktop_lib::domain::entities::CheckpointEntry {
            text: "keep the API stable".into(),
            source: CheckpointSource::App, // a client cannot invent app facts
        });
    let task = env.task_now(&id);
    let v2 = env
        .db
        .with(|conn| checkpoints::save_user(conn, &task, 1, &edit))
        .expect("save");
    assert_eq!(v2.version, 2);
    assert!(
        v2.confirmed
            .iter()
            .any(|e| e.text == "parser handles empty input" && e.source == CheckpointSource::User)
    );
    assert_eq!(
        v2.next_steps.last().expect("note").source,
        CheckpointSource::User
    );
    let stale = env
        .db
        .with(|conn| checkpoints::save_user(conn, &task, 1, &edit));
    assert!(matches!(
        stale,
        Err(aaop_desktop_lib::error::AppError::Conflict(_))
    ));

    // Launch again, fresh: the prompt carries the checkpoint, not the transcript.
    let (name, path) = argv_file("fresh");
    env.db
        .with(|conn| {
            conn.execute(
                "UPDATE tasks SET objective = ?2 WHERE id = ?1",
                rusqlite::params![id, format!("scenario=ok argv={name}")],
            )?;
            Ok(())
        })
        .expect("objective");
    env.launch(&id, "", false).expect("relaunch");
    env.settle(&id);
    let argv = std::fs::read_to_string(&path).expect("argv");
    let _ = std::fs::remove_file(&path);
    assert!(argv.contains("Where the previous attempt left off"));
    assert!(
        argv.contains("- parser handles empty input\n"),
        "confirmed by the user, no unverified label"
    );
    assert!(argv.contains("- the cache is stale (unverified, reported by the previous agent)"));
    assert!(argv.contains("aaop_checkpoint"), "asks for the next report");
    assert!(!argv.contains("--resume"));
    assert!(
        !argv.contains("Done."),
        "the previous transcript is not sent"
    );
}

#[test]
fn resume_continues_the_previous_conversation_under_a_new_id() {
    let env = setup();
    let id = env.task("scenario=ok");
    assert!(
        env.launch(&id, "go on", true).is_err(),
        "nothing to resume yet"
    );
    let first = env.launch(&id, "", false).expect("launch");
    env.settle(&id);
    let previous = env.session(&first.id);

    let (name, path) = argv_file("resume");
    let resumed = env
        .launch(&id, &format!("Now add the docs. argv={name}"), true)
        .expect("resume");
    env.settle(&id);
    let argv = std::fs::read_to_string(&path).expect("argv");
    let _ = std::fs::remove_file(&path);
    let lines: Vec<&str> = argv.lines().collect();
    let at = lines
        .iter()
        .position(|l| *l == "--resume")
        .expect("--resume");
    assert_eq!(
        lines[at + 1],
        previous
            .provider_session_id
            .as_deref()
            .expect("provider id")
    );
    assert_eq!(lines[at + 2], "--fork-session");
    let resumed = env.session(&resumed.id);
    assert_ne!(
        resumed.provider_session_id, previous.provider_session_id,
        "the fork has its own id"
    );
    assert_eq!(
        resumed.resumed_from_session_id.as_deref(),
        Some(previous.id.as_str())
    );
    assert!(argv.contains("Now add the docs."));
    assert_eq!(env.task_now(&id).attempts_used, 2, "a resume is an attempt");
}

#[test]
fn the_same_tool_call_three_times_suggests_a_stall_without_changing_the_task() {
    let env = setup();
    let id = env.task("scenario=repeat");
    let s = env.launch(&id, "", false).expect("launch");
    let task = env.wait(|| {
        let t = env.task_now(&id);
        t.stall_suggested_at.is_some().then_some(t)
    });
    assert_eq!(task.status, TaskStatus::Running, "suggested, not applied");
    assert_eq!(task.stall_reason.as_deref(), Some(stalls::REASON_REPEAT));
    let task_events = env
        .db
        .with(|conn| tasks::list_events(conn, &id))
        .expect("events");
    assert!(
        task_events
            .iter()
            .any(|e| e.event_type == "task.stall_suggested")
    );

    let stalled = env
        .sup
        .decide(|conn| stalls::mark_stalled(conn, &id))
        .expect("mark");
    assert_eq!(stalled.status, TaskStatus::Stalled);
    assert!(stalled.stall_suggested_at.is_none());
    env.sup.interrupt(&s.id).expect("stop");
}

#[test]
fn silence_suggests_a_stall_that_activity_or_dismissal_withdraws() {
    let env = setup();
    let id = env.task("scenario=hang");
    let s = env.launch(&id, "", false).expect("launch");
    env.wait(|| (env.session(&s.id).status == SessionStatus::Running).then_some(()));
    assert_eq!(
        env.sup.sweep_stalls().expect("sweep"),
        0,
        "not quiet long enough"
    );

    // Ten minutes of silence, by moving the last event back in time.
    let back = |secs: i64| {
        let t = (chrono::Utc::now() - chrono::Duration::seconds(secs))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        env.db
            .with(|conn| {
                conn.execute(
                    "UPDATE agent_sessions SET last_activity_at = ?2 WHERE id = ?1",
                    rusqlite::params![s.id, t],
                )?;
                Ok(())
            })
            .expect("backdate");
    };
    back(601);
    assert_eq!(env.sup.sweep_stalls().expect("sweep"), 1);
    let t = env.task_now(&id);
    assert_eq!(t.stall_reason.as_deref(), Some(stalls::REASON_SILENCE));
    assert_eq!(t.status, TaskStatus::Running);

    let dismissed = env
        .sup
        .decide(|conn| stalls::dismiss(conn, &id))
        .expect("dismiss");
    assert!(dismissed.stall_suggested_at.is_none());
    env.sup.sweep_stalls().expect("sweep");
    assert!(
        env.task_now(&id).stall_suggested_at.is_none(),
        "not again right after a dismissal"
    );
    env.sup.interrupt(&s.id).expect("stop");
}

#[test]
fn a_reused_pid_is_not_trusted_and_the_user_can_close_the_task_after_checking() {
    let env = setup();
    let id = env.task("scenario=hang");
    let s = env.launch(&id, "", false).expect("launch");
    let running = env.wait(|| {
        let s = env.session(&s.id);
        (s.status == SessionStatus::Running && s.process_group_id.is_some()).then_some(s)
    });
    // "Kill" AAOP, and pretend the PID now belongs to another process group.
    env.sup.detach_all();
    env.db
        .with(|conn| {
            conn.execute(
                "UPDATE agent_sessions SET process_group_id = 1 WHERE id = ?1",
                [&s.id],
            )?;
            Ok(())
        })
        .expect("tamper");
    let sup = Supervisor::new(env.db.clone(), Arc::new(Quiet), env.dir.path());
    sup.recover().expect("recover");
    let after = env.session(&s.id);
    assert_eq!(
        after.status,
        SessionStatus::Unknown,
        "never completed from silence: {:?}",
        after.status_reason
    );
    assert!(
        !sup.is_watching(&s.id),
        "not re-attached to a process it cannot prove is its own"
    );
    let evidence = env
        .db
        .with(|conn| events::list_for_session(conn, &s.id, 0, 1000))
        .expect("events");
    let reconciled = evidence
        .iter()
        .find(|e| e.event_type == "recovery.reconciled")
        .expect("reconciled");
    assert_eq!(reconciled.payload["observed"], "gone");
    assert_eq!(reconciled.payload["evidence"]["recorded_process_group"], 1);
    assert_eq!(
        env.task_now(&id).status,
        TaskStatus::Running,
        "the task waits for evidence or the user"
    );

    assert!(
        env.sup
            .decide(|conn| stalls::mark_failed_after_check(conn, &id, " "))
            .is_err(),
        "a note is required"
    );
    let failed = env
        .sup
        .decide(|conn| {
            stalls::mark_failed_after_check(
                conn,
                &id,
                "the process was gone and nothing was written",
            )
        })
        .expect("close");
    assert_eq!(failed.status, TaskStatus::Failed);

    let group = u32::try_from(running.process_group_id.expect("pgid")).expect("u32");
    let _ = process::signal_group(group, nix::sys::signal::Signal::SIGKILL);
}

#[test]
fn a_partial_last_line_from_a_dead_provider_is_kept_without_crashing() {
    let env = setup();
    let id = env.task("scenario=hang");
    let s = env.launch(&id, "", false).expect("launch");
    let running = env.wait(|| {
        let s = env.session(&s.id);
        (s.status == SessionStatus::Running).then_some(s)
    });
    env.sup.detach_all();
    let group = u32::try_from(running.process_group_id.expect("pgid")).expect("u32");
    process::signal_group(group, nix::sys::signal::Signal::SIGKILL).expect("kill");
    env.wait(|| (!process::group_exists(group)).then_some(()));
    let mut log = std::fs::OpenOptions::new()
        .append(true)
        .open(running.stdout_log_path.as_deref().expect("log"))
        .expect("open");
    log.write_all(br#"{"type":"assistant","message":{"role":"assis"#)
        .expect("partial");
    drop(log);

    let sup = Supervisor::new(env.db.clone(), Arc::new(Quiet), env.dir.path());
    sup.recover().expect("recover");
    let after = env.session(&s.id);
    assert_eq!(
        after.status,
        SessionStatus::Unknown,
        "{:?}",
        after.status_reason
    );
    let stored = env
        .db
        .with(|conn| events::list_for_session(conn, &s.id, 0, 1000))
        .expect("events");
    assert!(stored.iter().any(|e| e.event_type == "session.started"));
    assert!(
        stored.iter().any(|e| e.event_type == "unknown.provider_event" || e.event_type == "provider.warning"),
        "the cut line is kept as an unparsed event: {:?}",
        stored.iter().map(|e| e.event_type.as_str()).collect::<Vec<_>>()
    );
}

/// Kills the provider behind AAOP's back and returns its stdout log path.
fn kill_detached(env: &Env, id: &str) -> (String, std::path::PathBuf) {
    let s = env.launch(id, "", false).expect("launch");
    let running = env.wait(|| {
        let s = env.session(&s.id);
        (s.status == SessionStatus::Running).then_some(s)
    });
    env.sup.detach_all();
    let group = u32::try_from(running.process_group_id.expect("pgid")).expect("u32");
    process::signal_group(group, nix::sys::signal::Signal::SIGKILL).expect("kill");
    env.wait(|| (!process::group_exists(group)).then_some(()));
    (
        s.id,
        std::path::PathBuf::from(running.stdout_log_path.expect("log")),
    )
}

/// An image read back as base64 on one line longer than a tailer chunk, then the final result.
fn append_big_line_then_result(log: &std::path::Path) {
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(log)
        .expect("open");
    let huge = format!(
        "{{\"type\":\"user\",\"message\":{{\"content\":\"{}\"}}}}\n",
        "A".repeat(1_600_000)
    );
    f.write_all(huge.as_bytes()).expect("huge");
    f.write_all(
        br#"{"type":"result","subtype":"success","is_error":false,"result":"Written, but none of it has been run.","session_id":"x"}
"#,
    )
    .expect("result");
}

#[test]
fn a_final_result_after_a_huge_line_is_read_when_the_provider_died_while_aaop_was_closed() {
    let env = setup();
    let id = env.task("scenario=hang");
    let (session_id, log) = kill_detached(&env, &id);
    append_big_line_then_result(&log);

    let sup = Supervisor::new(env.db.clone(), Arc::new(Quiet), env.dir.path());
    sup.recover().expect("recover");
    let after = env.session(&session_id);
    assert_eq!(
        after.status,
        SessionStatus::Completed,
        "{:?}",
        after.status_reason
    );
    assert_eq!(env.task_now(&id).status, TaskStatus::WaitingForInput);
}

#[test]
fn a_session_left_unknown_with_unread_log_is_decided_on_the_next_start() {
    let env = setup();
    let id = env.task("scenario=hang");
    let (session_id, log) = kill_detached(&env, &id);
    // First restart: nothing more in the log yet, so AAOP cannot decide.
    Supervisor::new(env.db.clone(), Arc::new(Quiet), env.dir.path())
        .recover()
        .expect("recover");
    assert_eq!(env.session(&session_id).status, SessionStatus::Unknown);
    assert_eq!(env.task_now(&id).status, TaskStatus::Running);
    // The provider's last output reaches the file later (or was never fully read).
    append_big_line_then_result(&log);

    let sup = Supervisor::new(env.db.clone(), Arc::new(Quiet), env.dir.path());
    sup.recover().expect("recover again");
    let after = env.session(&session_id);
    assert_eq!(
        after.status,
        SessionStatus::Completed,
        "{:?}",
        after.status_reason
    );
    assert_eq!(env.task_now(&id).status, TaskStatus::WaitingForInput);
    // Nothing left to read: another start changes nothing.
    sup.recover().expect("recover a third time");
    assert_eq!(env.session(&session_id).status, SessionStatus::Completed);
}
