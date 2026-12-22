//! Milestone 6 integration tests: Claude Code hook events through the real helper (the app
//! binary with `--aaop-hook`) and the real socket, plus installing and removing the hooks.

use std::io::Write;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use aaop_desktop_lib::application::approvals::ApprovalService;
use aaop_desktop_lib::application::observation::{
    IntegrationAction, IntegrationState, ObservationService,
};
use aaop_desktop_lib::application::projects as project_service;
use aaop_desktop_lib::application::sessions::EventSink;
use aaop_desktop_lib::domain::entities::{AgentEvent, EventSource};
use aaop_desktop_lib::domain::session::{
    AgentSession, ControlMode, NewSession, Provider, SessionOrigin, SessionStatus,
};
use aaop_desktop_lib::domain::task::{PermissionBridge, Task};
use aaop_desktop_lib::infrastructure::database::{self, Db, events, sessions};
use aaop_desktop_lib::infrastructure::ipc::{self, IpcServer};
use serde_json::{Value, json};

const APP: &str = env!("CARGO_BIN_EXE_aaop-desktop");

struct Quiet;
impl EventSink for Quiet {
    fn session_updated(&self, _: &AgentSession) {}
    fn agent_event(&self, _: &AgentEvent) {}
    fn task_updated(&self, _: &Task) {}
}

struct Env {
    dir: tempfile::TempDir,
    repo: PathBuf,
    socket: PathBuf,
    db: Db,
    observer: Arc<ObservationService>,
    _server: IpcServer,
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
    // Socket paths are limited to 104 bytes on macOS, so stay under /tmp.
    let dir = tempfile::Builder::new()
        .prefix("aaop-ob-")
        .tempdir_in("/tmp")
        .expect("tempdir");
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).expect("repo");
    std::fs::write(repo.join("README.md"), "hi\n").expect("readme");
    for args in [
        vec!["init", "-q", "-b", "main"],
        vec!["config", "user.email", "fixture@example.invalid"],
        vec!["config", "user.name", "fixture"],
        // Ignore this machine's global excludes (Claude Code may have added its own there).
        vec!["config", "core.excludesFile", "/dev/null"],
        vec!["add", "."],
        vec!["commit", "-q", "-m", "init"],
    ] {
        git(&repo, &args);
    }
    let repo = std::fs::canonicalize(&repo).expect("canonical");
    let db = Db::new(database::open(&dir.path().join("aaop.db")).expect("db"));
    let project_id = db
        .with(|conn| project_service::add(conn, &repo.to_string_lossy()))
        .expect("project")
        .id;
    let socket = dir.path().join("ipc").join("aaop.sock");
    let observer = ObservationService::new(
        db.clone(),
        Arc::new(Quiet),
        socket.clone(),
        PathBuf::from(APP),
    );
    let approvals = ApprovalService::new(db.clone(), Arc::new(Quiet));
    let server = ipc::serve_with(&socket, approvals, Some(observer.clone() as _)).expect("ipc");
    Env {
        dir,
        repo,
        socket,
        db,
        observer,
        _server: server,
        project_id,
    }
}

impl Env {
    /// Runs the real helper the way Claude Code does: JSON on stdin, args from the settings.
    fn hook(&self, payload: &Value) -> (i32, Duration, String) {
        hook_at(&self.socket, payload)
    }

    fn sessions(&self) -> Vec<AgentSession> {
        self.db
            .with(|conn| sessions::list(conn, None, 100))
            .expect("sessions")
    }

    fn wait_events(&self, session_id: &str, n: usize) -> Vec<AgentEvent> {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let list = self
                .db
                .with(|conn| events::list_for_session(conn, session_id, 0, 1000))
                .expect("events");
            if list.len() >= n || Instant::now() > deadline {
                return list;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

fn hook_at(socket: &Path, payload: &Value) -> (i32, Duration, String) {
    let start = Instant::now();
    let mut child = Command::new(APP)
        .args(["--aaop-hook", "--socket", &socket.to_string_lossy()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("helper");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(payload.to_string().as_bytes())
        .expect("write");
    let out = child.wait_with_output().expect("wait");
    (
        out.status.code().unwrap_or(-1),
        start.elapsed(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

fn payload(event: &str, session: &str, cwd: &Path, extra: Value) -> Value {
    let mut p = json!({
        "hook_event_name": event,
        "session_id": session,
        "cwd": cwd,
        "transcript_path": "/tmp/transcript.jsonl",
    });
    if let (Some(p), Some(extra)) = (p.as_object_mut(), extra.as_object()) {
        p.extend(extra.clone());
    }
    p
}

fn wait_status(env: &Env, id: &str, want: SessionStatus) -> AgentSession {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let s = env
            .db
            .with(|conn| sessions::get(conn, id))
            .expect("session");
        if s.status == want || Instant::now() > deadline {
            return s;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn an_external_session_is_observed_but_never_controlled() {
    let env = setup();
    let cwd = env.repo.join("src");
    std::fs::create_dir(&cwd).expect("src");
    let (code, _, stdout) = env.hook(&payload(
        "SessionStart",
        "ext-1",
        &cwd,
        json!({"source": "startup"}),
    ));
    assert_eq!(code, 0);
    assert!(
        stdout.is_empty(),
        "an observer prints nothing Claude Code could read as a decision"
    );
    let session = {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            if let Some(s) = env.sessions().into_iter().next() {
                break s;
            }
            assert!(Instant::now() < deadline, "no observed session");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    assert_eq!(session.origin, SessionOrigin::Observed);
    assert_eq!(session.control_mode, ControlMode::ObserveOnly);
    assert_eq!(session.status, SessionStatus::Discovering);
    assert_eq!(session.project_id.as_deref(), Some(env.project_id.as_str()));
    assert_eq!(
        session.transcript_path.as_deref(),
        Some("/tmp/transcript.jsonl")
    );
    assert!(
        session.process_id.is_none(),
        "AAOP does not own the process"
    );

    env.hook(&payload(
        "UserPromptSubmit",
        "ext-1",
        &cwd,
        json!({"prompt": "add a test", "prompt_id": "p1"}),
    ));
    wait_status(&env, &session.id, SessionStatus::Running);
    let named = env
        .db
        .with(|conn| sessions::get(conn, &session.id))
        .expect("get");
    assert_eq!(
        named.title.as_deref(),
        Some("add a test"),
        "named after its first prompt"
    );
    env.hook(&payload("PreToolUse", "ext-1", &cwd, json!({"tool_name": "Write", "tool_use_id": "t1", "prompt_id": "p1", "tool_input": {"file_path": "a.txt"}})));
    env.hook(&payload(
        "Stop",
        "ext-1",
        &cwd,
        json!({"last_assistant_message": "Done.", "prompt_id": "p1"}),
    ));
    // Async hooks run concurrently: this tool event of the finished turn arrives after its Stop.
    env.hook(&payload("PostToolUse", "ext-1", &cwd, json!({"tool_name": "Write", "tool_use_id": "t1", "prompt_id": "p1", "tool_response": {"ok": true}})));
    env.wait_events(&session.id, 5);
    let idle = wait_status(&env, &session.id, SessionStatus::Idle);
    assert_eq!(
        idle.status,
        SessionStatus::Idle,
        "a late event of a finished turn keeps it idle"
    );
    env.hook(&payload(
        "SessionEnd",
        "ext-1",
        &cwd,
        json!({"reason": "other"}),
    ));
    let done = wait_status(&env, &session.id, SessionStatus::Completed);
    assert_eq!(done.status, SessionStatus::Completed);

    let mut list = env.wait_events(&session.id, 6);
    // Stored in arrival order; the helper's timestamp gives the order Claude Code ran them.
    list.sort_by(|a, b| a.occurred_at.cmp(&b.occurred_at));
    let kinds: Vec<&str> = list.iter().map(|e| e.event_type.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "session.started",
            "user.prompt",
            "tool.started",
            "turn.finished",
            "tool.completed",
            "session.ended"
        ]
    );
    assert!(list.iter().all(|e| e.source == EventSource::Hook));
    assert_eq!(list[2].summary, "Write: a.txt");

    // The same event delivered twice is stored once.
    env.hook(&payload("PreToolUse", "ext-1", &cwd, json!({"tool_name": "Write", "tool_use_id": "t1", "prompt_id": "p1", "tool_input": {"file_path": "a.txt"}})));
    std::thread::sleep(Duration::from_millis(500));
    let stored = env
        .db
        .with(|conn| events::list_for_session(conn, &session.id, 0, 1000))
        .expect("events");
    assert_eq!(stored.len(), 6);
    assert_eq!(env.sessions().len(), 1);
}

#[test]
fn hooks_from_a_managed_session_join_it_and_never_create_a_second_session() {
    let env = setup();
    let managed = env
        .db
        .with(|conn| {
            sessions::insert(
                conn,
                &NewSession {
                    id: "managed-1".into(),
                    provider_installation_id: None,
                    provider: Provider::ClaudeCode,
                    provider_session_id: Some("pre-assigned".into()),
                    project_id: Some(env.project_id.clone()),
                    origin: SessionOrigin::Managed,
                    control_mode: ControlMode::OwnedProcess,
                    title: Some("managed".into()),
                    executable_path_snapshot: None,
                    working_directory: Some(env.repo.to_string_lossy().into_owned()),
                    permission_bridge: PermissionBridge::None,
                    capabilities_snapshot: json!({}),
                    stdout_log_path: None,
                    stderr_log_path: None,
                },
            )
        })
        .expect("managed");
    env.hook(&payload(
        "UserPromptSubmit",
        "pre-assigned",
        &env.repo,
        json!({"prompt": "x"}),
    ));
    env.hook(&payload("Stop", "pre-assigned", &env.repo, json!({})));
    let list = env.wait_events(&managed.id, 2);
    assert_eq!(list.len(), 2);
    assert!(list.iter().all(|e| e.source == EventSource::Hook));
    let after = env
        .db
        .with(|conn| sessions::get(conn, &managed.id))
        .expect("get");
    assert_eq!(
        after.status, managed.status,
        "hooks never drive a managed session"
    );
    assert_eq!(env.sessions().len(), 1, "no observed duplicate");
}

#[test]
fn events_outside_projects_and_oversized_messages_are_dropped_and_counted() {
    let env = setup();
    env.hook(&payload(
        "SessionStart",
        "elsewhere",
        Path::new("/"),
        json!({}),
    ));
    let big = format!(
        "{{\"type\":\"observation\",\"version\":1,\"payload\":{{\"x\":\"{}\"}}}}\n",
        "y".repeat(100 * 1024)
    );
    let mut raw = UnixStream::connect(&env.socket).expect("connect");
    raw.write_all(big.as_bytes()).expect("write");
    drop(raw);
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let d = env.observer.diagnostics();
        if d.outside_projects == 1 && d.rejected == 1 {
            break;
        }
        assert!(Instant::now() < deadline, "{d:?}");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(env.sessions().is_empty());
}

#[test]
fn the_helper_returns_at_once_when_aaop_is_not_running() {
    let dir = tempfile::Builder::new()
        .prefix("aaop-ob-")
        .tempdir_in("/tmp")
        .expect("tmp");
    let socket = dir.path().join("ipc").join("aaop.sock");
    let (code, took, stdout) = hook_at(
        &socket,
        &json!({"hook_event_name": "PreToolUse", "session_id": "s", "cwd": "/"}),
    );
    assert_eq!(
        code, 0,
        "a hook failure must not change what Claude Code does"
    );
    assert!(stdout.is_empty());
    assert!(took < Duration::from_millis(1500), "took {took:?}");
    let (code, _, _) = hook_at(&socket, &json!("not an object"));
    assert_eq!(code, 0);
}

#[test]
fn install_shows_the_exact_change_keeps_user_settings_and_uninstall_restores_them() {
    let env = setup();
    let settings = env.repo.join(".claude").join("settings.local.json");
    std::fs::create_dir_all(settings.parent().expect("dir")).expect("mkdir");
    let mine = "{\n  \"model\": \"opus\",\n  \"hooks\": {\n    \"Stop\": [\n      {\n        \"hooks\": [\n          {\n            \"type\": \"command\",\n            \"command\": \"say done\"\n          }\n        ]\n      }\n    ]\n  }\n}\n";
    std::fs::write(&settings, mine).expect("write");

    let status = env.observer.status(&env.project_id).expect("status");
    // No Claude Code installation is registered in this database.
    assert_eq!(status.state, IntegrationState::Unsupported);
    assert_eq!(status.git_ignored, Some(false));
    assert!(
        env.observer
            .preview(&env.project_id, IntegrationAction::Install)
            .is_err()
    );

    env.db
        .with(|conn| {
            aaop_desktop_lib::infrastructure::database::providers::upsert(
                conn,
                Provider::ClaudeCode,
                "/usr/local/bin/claude",
                Some("2.1.354"),
                aaop_desktop_lib::domain::entities::Availability::Available,
                &json!({}),
            )
        })
        .expect("provider");
    let preview = env
        .observer
        .preview(&env.project_id, IntegrationAction::Install)
        .expect("preview");
    assert_eq!(preview.before.as_deref(), Some(mine));
    let after: Value =
        serde_json::from_str(preview.after.as_deref().expect("after")).expect("json");
    assert_eq!(after["model"], "opus");
    assert_eq!(after["hooks"]["Stop"][0]["hooks"][0]["command"], "say done");
    assert_eq!(
        after["hooks"]["PreToolUse"][0]["hooks"][0]["args"][0],
        "--aaop-hook"
    );
    assert_eq!(after["hooks"]["PreToolUse"][0]["hooks"][0]["async"], true);
    assert_eq!(
        preview.exclude_line.as_deref(),
        Some(".claude/settings.local.json")
    );
    assert_eq!(
        std::fs::read_to_string(&settings).expect("read"),
        mine,
        "preview writes nothing"
    );

    // A file changed after the preview is not overwritten.
    std::fs::write(&settings, mine.replace("opus", "sonnet")).expect("edit");
    assert!(
        env.observer
            .apply(
                &env.project_id,
                IntegrationAction::Install,
                &preview.before_hash
            )
            .is_err()
    );
    std::fs::write(&settings, mine).expect("restore");

    let status = env
        .observer
        .apply(
            &env.project_id,
            IntegrationAction::Install,
            &preview.before_hash,
        )
        .expect("apply");
    assert_eq!(status.state, IntegrationState::Installed);
    assert_eq!(
        status.git_ignored,
        Some(true),
        "excluded locally, nothing committed"
    );
    let exclude = std::fs::read_to_string(env.repo.join(".git/info/exclude")).expect("exclude");
    assert!(exclude.lines().any(|l| l == ".claude/settings.local.json"));
    let out = Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(&env.repo)
        .output()
        .expect("git");
    assert!(
        String::from_utf8_lossy(&out.stdout).trim().is_empty(),
        "the settings file stays out of Git"
    );

    let undo = env
        .observer
        .preview(&env.project_id, IntegrationAction::Uninstall)
        .expect("preview");
    env.observer
        .apply(
            &env.project_id,
            IntegrationAction::Uninstall,
            &undo.before_hash,
        )
        .expect("uninstall");
    assert_eq!(
        std::fs::read_to_string(&settings).expect("read"),
        mine,
        "byte for byte"
    );
    assert_eq!(
        env.observer.status(&env.project_id).expect("status").state,
        IntegrationState::NotInstalled
    );
    drop(env.dir);
}
