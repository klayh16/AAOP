//! Phase 1 / Phase 6 invariants: AAOP stops at the worst moments and recovers correctly
//! (TDS §6.2, §12.1; ADR-022/024/030; docs/roadmap/next-phase.md "App crash during start,
//! retry, review, verification, merge or approval").
//!
//! A restart drops every service and builds new ones over the same database and data folder,
//! then runs the startup work `lib.rs` runs: `adopt_merged_snapshots`, `VerificationService::
//! recover`, `Supervisor::recover`, then the sweeps and `reconcile_all`. Agents keep running
//! across a restart (they are detached), like in the app.
//!
//! Where the fake provider cannot stop at an exact moment, the test sets that moment up in the
//! database (or in git) directly and says so.
//!
//! Self-contained on purpose: the helpers are copied from `tests/plans.rs`, `tests/recovery.rs`
//! and `tests/approvals.rs`.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aaop_desktop_lib::application::approvals::ApprovalService;
use aaop_desktop_lib::application::plans::{PlanDetail, PlanService};
use aaop_desktop_lib::application::projects as project_service;
use aaop_desktop_lib::application::sessions::{BridgeSettings, EventSink, LaunchInput, Supervisor};
use aaop_desktop_lib::application::verification::VerificationService;
use aaop_desktop_lib::domain::entities::{
    AgentEvent, ApprovalStatus, DecisionSource, VerificationCommandInput, VerificationStatus,
};
use aaop_desktop_lib::domain::plan::{
    MilestoneOutline, NewPlan, PlanOutline, PlanStatus, StepOutline, StepStatus,
};
use aaop_desktop_lib::domain::session::{AgentSession, Provider, SessionStatus};
use aaop_desktop_lib::domain::task::{
    NewTask, PermissionPolicy, Task, TaskContract, TaskPriority, TaskStatus,
};
use aaop_desktop_lib::infrastructure::database::approvals::{self, ApprovalFilter};
use aaop_desktop_lib::infrastructure::database::{
    self, Db, events, providers, sessions, tasks, verification,
};
use aaop_desktop_lib::infrastructure::ipc::{self, IpcServer};
use aaop_desktop_lib::infrastructure::{git as aaop_git, process};
use aaop_desktop_lib::providers::adapter_for;

const FAKE: &str = env!("CARGO_BIN_EXE_aaop-fake-provider");
const APP: &str = env!("CARGO_BIN_EXE_aaop-desktop");
const TIMEOUT: Duration = Duration::from_secs(25);

struct Quiet;
impl EventSink for Quiet {
    fn session_updated(&self, _: &AgentSession) {}
    fn agent_event(&self, _: &AgentEvent) {}
    fn task_updated(&self, _: &Task) {}
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .expect("git");
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn wait<T>(what: &str, mut f: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(v) = f() {
            return v;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Kills the process groups of every live session this test's database recorded, when the
/// recorded PID and start time still match (never a reused PID).
fn kill_recorded_sessions(db: &Db) {
    let rows: Vec<(i64, Option<String>, Option<i64>)> = db
        .with(|c| {
            let mut stmt = c.prepare(
                "SELECT process_id, process_started_at, process_group_id FROM agent_sessions
                  WHERE process_id IS NOT NULL",
            )?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .unwrap_or_default();
    for (pid, started, group) in rows {
        let alive = process::ProcessIdentity::from_record(pid, started.as_deref())
            .is_some_and(process::is_alive);
        if let (true, Some(group)) = (alive, group.and_then(|g| u32::try_from(g).ok())) {
            let _ = process::signal_group(group, nix::sys::signal::Signal::SIGKILL);
        }
    }
}

/// Kills one session's provider behind AAOP's back (AAOP is "closed") and waits until it is gone.
fn kill_session(db: &Db, session_id: &str) {
    let s = db.with(|c| sessions::get(c, session_id)).expect("session");
    let group = u32::try_from(s.process_group_id.expect("pgid")).expect("u32");
    process::signal_group(group, nix::sys::signal::Signal::SIGKILL).expect("kill");
    wait("the provider to exit", || {
        (!process::group_exists(group)).then_some(())
    });
}

// ---------------------------------------------------------------------------------------------
// Plan environment
// ---------------------------------------------------------------------------------------------

struct Services {
    sup: Arc<Supervisor>,
    verifier: Arc<VerificationService>,
    plans: Arc<PlanService>,
}

/// `with_verifier = false` builds services whose checks never start: the moment between "the
/// agent finished" and "the checks ran".
fn services(db: &Db, data: &Path, with_verifier: bool) -> Services {
    let sup = Supervisor::new(db.clone(), Arc::new(Quiet), data);
    let verifier = VerificationService::new(db.clone(), Arc::new(Quiet), data);
    let plans = PlanService::new(db.clone(), Arc::clone(&sup), Arc::new(Quiet), data);
    if with_verifier {
        sup.set_verifier(verifier.clone());
        plans.set_verifier(verifier.clone());
    }
    Services {
        sup,
        verifier,
        plans,
    }
}

struct Env {
    dir: tempfile::TempDir,
    db: Db,
    s: Services,
    project_id: String,
    repo: PathBuf,
    /// What the last restart's `adopt_merged_snapshots` returned.
    adopted_at_restart: usize,
}

impl Drop for Env {
    fn drop(&mut self) {
        self.s.sup.detach_all();
        kill_recorded_sessions(&self.db);
    }
}

fn setup(check: &[&str]) -> Env {
    setup_with(check, true)
}

fn setup_with(check: &[&str], with_verifier: bool) -> Env {
    let dir = tempfile::tempdir().expect("tmp");
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo).expect("repo");
    std::fs::write(repo.join("README.md"), "hi\n").expect("readme");
    std::fs::write(repo.join("DESIGN.md"), "# Design\n").expect("design");
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["config", "user.email", "fixture@example.invalid"]);
    git(&repo, &["config", "user.name", "fixture"]);
    git(&repo, &["config", "core.excludesFile", "/dev/null"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    let db = Db::new(database::open(&dir.path().join("aaop.db")).expect("db"));
    let project_id = db
        .with(|conn| project_service::add(conn, &repo.to_string_lossy()))
        .expect("project")
        .id;
    let probe = adapter_for(Provider::ClaudeCode)
        .expect("adapter")
        .probe(Path::new(FAKE));
    db.with(|conn| {
        providers::upsert(
            conn,
            Provider::ClaudeCode,
            FAKE,
            probe.version.as_deref(),
            probe.availability,
            &serde_json::to_value(&probe).expect("json"),
        )
    })
    .expect("installation");
    if !check.is_empty() {
        db.with(|conn| {
            verification::save_command(
                conn,
                &project_id,
                &VerificationCommandInput {
                    id: None,
                    name: "check".into(),
                    executable: check[0].into(),
                    args: check[1..].iter().map(|a| (*a).to_owned()).collect(),
                    relative_cwd: ".".into(),
                    timeout_seconds: 30,
                    required: true,
                    run_at: Default::default(),
                },
            )
        })
        .expect("preset");
    }
    let s = services(&db, &dir.path().join("data"), with_verifier);
    Env {
        dir,
        db,
        s,
        project_id,
        repo,
        adopted_at_restart: 0,
    }
}

fn step(key: &str, objective: &str, deps: &[&str]) -> StepOutline {
    StepOutline {
        key: key.into(),
        title: format!("Step {key}"),
        objective: objective.into(),
        sections: vec!["§1".into()],
        acceptance_criteria: vec![format!("{key} is done").as_str().into()],
        depends_on: deps.iter().map(|d| (*d).to_owned()).collect(),
        ..StepOutline::default()
    }
}

fn outline(milestones: Vec<(&str, Vec<StepOutline>)>) -> PlanOutline {
    PlanOutline {
        milestones: milestones
            .into_iter()
            .map(|(name, steps)| MilestoneOutline {
                name: name.into(),
                checklist: Vec::new(),
                steps,
            })
            .collect(),
    }
}

/// A comparable picture of everything a restart must not change on its own.
#[derive(Debug, PartialEq)]
struct StepPicture {
    key: String,
    status: StepStatus,
    reason: Option<String>,
    retries: i64,
    review: Option<serde_json::Value>,
    task_status: Option<TaskStatus>,
    attempts: i64,
    sessions: Vec<(String, SessionStatus)>,
    runs: Vec<(String, VerificationStatus)>,
}

impl Env {
    fn plan_with(&self, max_parallel: i64, retries: i64, review: bool, auto_merge: bool) -> String {
        self.s
            .plans
            .create(NewPlan {
                project_id: self.project_id.clone(),
                title: "Build it".into(),
                documents: vec![self.repo.join("DESIGN.md").to_string_lossy().into_owned()],
                brief: String::new(),
                provider: Provider::ClaudeCode,
                max_parallel,
                max_auto_retries: retries,
                review_enabled: review,
                auto_accept_unchecked: true,
                auto_merge,
                final_review: true,
            })
            .expect("plan")
            .id
    }

    fn start(&self, plan: &str, o: &PlanOutline) -> PlanDetail {
        let saved = self.s.plans.save_outline(plan, o).expect("save");
        assert!(saved.problems.is_empty(), "{:?}", saved.problems);
        self.s.plans.approve(plan).expect("approve")
    }

    fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    /// AAOP quits (or crashes) and opens again on the same data (see the module comment).
    fn restart(&mut self) {
        self.restart_ordered(false);
    }

    /// `reconcile_first`: the orchestrator thread wins the race against the recovery thread
    /// (both start together in `lib.rs`).
    fn restart_ordered(&mut self, reconcile_first: bool) {
        self.s.sup.detach_all();
        self.s = services(&self.db, &self.data(), true);
        self.adopted_at_restart = self.s.plans.adopt_merged_snapshots().expect("adopt");
        if reconcile_first {
            self.s.plans.reconcile_all().expect("reconcile first");
        }
        self.s.verifier.recover().expect("verification recovery");
        self.s.sup.recover().expect("session recovery");
        self.s.sup.sweep_stalls().expect("stall sweep");
        self.s.plans.reconcile_all().expect("reconcile");
    }

    fn detail(&self, id: &str) -> PlanDetail {
        self.s.plans.detail(id).expect("detail")
    }

    fn step_of(&self, plan: &str, key: &str) -> aaop_desktop_lib::domain::plan::PlanStep {
        self.detail(plan)
            .steps
            .into_iter()
            .find(|s| s.key == key)
            .expect("step")
    }

    fn task(&self, plan: &str, key: &str) -> Task {
        let id = self.step_of(plan, key).task_id.expect("task");
        self.db.with(|c| tasks::get(c, &id)).expect("task")
    }

    fn session(&self, id: &str) -> AgentSession {
        self.db.with(|c| sessions::get(c, id)).expect("session")
    }

    fn task_sessions(&self, task_id: &str) -> Vec<(String, SessionStatus)> {
        let ids: Vec<String> = self
            .db
            .with(|c| {
                let mut stmt = c.prepare(
                    "SELECT ts.session_id FROM task_sessions ts
                       JOIN agent_sessions s ON s.id = ts.session_id
                      WHERE ts.task_id = ?1 ORDER BY s.created_at, s.id",
                )?;
                let rows = stmt.query_map([task_id], |r| r.get::<_, String>(0))?;
                Ok(rows.collect::<Result<Vec<_>, _>>()?)
            })
            .expect("task sessions");
        ids.into_iter()
            .map(|id| {
                let status = self.session(&id).status;
                (id, status)
            })
            .collect()
    }

    /// Reviewer sessions that ran in the step's worktree.
    fn reviewers(&self, plan: &str, key: &str) -> usize {
        let worktree = self.task(plan, key).worktree_path.expect("worktree");
        self.db
            .with(|c| {
                Ok(c.query_row(
                    "SELECT COUNT(*) FROM agent_sessions
                      WHERE title LIKE 'Review:%' AND working_directory = ?1",
                    [&worktree],
                    |r| r.get::<_, i64>(0),
                )?)
            })
            .expect("reviewers") as usize
    }

    fn runs(&self, task_id: &str) -> Vec<(String, VerificationStatus)> {
        let mut runs: Vec<(String, VerificationStatus)> = self
            .db
            .with(|c| verification::list_runs(c, task_id))
            .expect("runs")
            .into_iter()
            .map(|r| (r.id, r.status))
            .collect();
        runs.sort_by(|a, b| a.0.cmp(&b.0));
        runs
    }

    fn passed_runs(&self, task_id: &str) -> usize {
        self.runs(task_id)
            .iter()
            .filter(|(_, s)| *s == VerificationStatus::Passed)
            .count()
    }

    /// Commits on the plan branch whose subject is the step's merge.
    fn merges_of(&self, plan: &str, key: &str) -> usize {
        let branch = self.detail(plan).plan.branch_name.expect("branch");
        let wanted = format!("Merge plan step {key}:");
        git(&self.repo, &["log", "--format=%s", &branch])
            .lines()
            .filter(|l| l.starts_with(&wanted))
            .count()
    }

    fn picture(&self, plan: &str) -> Vec<StepPicture> {
        self.detail(plan)
            .steps
            .into_iter()
            .map(|s| {
                let task = s
                    .task_id
                    .as_deref()
                    .map(|id| self.db.with(|c| tasks::get(c, id)).expect("task"));
                StepPicture {
                    key: s.key.clone(),
                    status: s.status,
                    reason: s.status_reason.clone(),
                    retries: s.auto_retries_used,
                    review: s.review.clone(),
                    task_status: task.as_ref().map(|t| t.status),
                    attempts: task.as_ref().map_or(0, |t| t.attempts_used),
                    sessions: task
                        .as_ref()
                        .map(|t| self.task_sessions(&t.id))
                        .unwrap_or_default(),
                    runs: task.as_ref().map(|t| self.runs(&t.id)).unwrap_or_default(),
                }
            })
            .collect()
    }

    fn verifying(&self, d: &PlanDetail) -> bool {
        d.steps
            .iter()
            .filter_map(|s| s.task_id.as_deref())
            .any(|t| self.s.verifier.is_running(t))
    }

    /// Runs the orchestrator until `done` holds and no checks are running.
    fn until(&self, plan: &str, what: &str, done: impl Fn(&PlanDetail) -> bool) -> PlanDetail {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            self.s.plans.reconcile(plan).expect("reconcile");
            let d = self.detail(plan);
            if done(&d) && !self.verifying(&d) {
                return d;
            }
            assert!(
                Instant::now() < deadline,
                "waiting for {what}: plan {:?} ({:?}), steps {:?}",
                d.plan.status,
                d.plan.status_reason,
                d.steps
                    .iter()
                    .map(|s| (s.key.clone(), s.status, s.status_reason.clone()))
                    .collect::<Vec<_>>()
            );
            std::thread::sleep(Duration::from_millis(60));
        }
    }

    /// Reconciles a few times without waiting for anything: what the orchestrator thread does
    /// over the first seconds after a start.
    fn reconcile_a_few(&self, plan: &str) {
        for _ in 0..4 {
            self.s.plans.reconcile(plan).expect("reconcile");
            std::thread::sleep(Duration::from_millis(60));
        }
    }

    /// Polls the database only (no orchestrator) until the step's task is in `want`.
    fn task_reaches(&self, plan: &str, key: &str, want: &[TaskStatus]) -> Task {
        wait(&format!("task of {key} in {want:?}"), || {
            let t = self.task(plan, key);
            want.contains(&t.status).then_some(t)
        })
    }

    fn running_session(&self, session_id: &str) -> AgentSession {
        wait("a running session with a process group", || {
            let s = self.session(session_id);
            (s.status == SessionStatus::Running && s.process_group_id.is_some()).then_some(s)
        })
    }

    fn orchestrated(&self, plan: &str, key: &str) -> String {
        self.step_of(plan, key)
            .orchestrated_session_id
            .expect("orchestrated session")
    }
}

fn status_of(d: &PlanDetail, key: &str) -> StepStatus {
    d.steps.iter().find(|s| s.key == key).expect("step").status
}

// ---------------------------------------------------------------------------------------------
// 1. Restart while a step's agent runs
// ---------------------------------------------------------------------------------------------

#[test]
fn restart_while_a_step_agent_runs_reattaches_and_never_launches_it_again() {
    let mut env = setup(&["true"]);
    let id = env.plan_with(1, 0, false, false);
    env.start(
        &id,
        &outline(vec![(
            "M1",
            vec![step("a", "scenario=slow count=40 delay=100", &[])],
        )]),
    );
    let session_id = env.orchestrated(&id, "a");
    env.running_session(&session_id);

    env.restart();
    let after = env.session(&session_id);
    assert!(
        !after.status.is_terminal(),
        "a live agent is not decided at restart: {:?} ({:?})",
        after.status,
        after.status_reason
    );
    assert!(env.s.sup.is_watching(&session_id), "re-attached");
    let reconciled = env
        .db
        .with(|c| events::list_for_session(c, &session_id, 0, 10_000))
        .expect("events")
        .into_iter()
        .filter(|e| e.event_type == "recovery.reconciled")
        .collect::<Vec<_>>();
    assert_eq!(reconciled.len(), 1);
    assert_eq!(reconciled[0].payload["observed"], "alive");

    env.reconcile_a_few(&id);
    let task = env.task(&id, "a");
    assert_eq!(status_of(&env.detail(&id), "a"), StepStatus::Running);
    assert_eq!(env.task_sessions(&task.id).len(), 1, "not launched again");

    let d = env.until(&id, "a checked", |d| {
        status_of(d, "a") == StepStatus::AwaitingMerge
    });
    assert_eq!(status_of(&d, "a"), StepStatus::AwaitingMerge);
    let task = env.task(&id, "a");
    assert_eq!(task.status, TaskStatus::Succeeded);
    assert_eq!(task.attempts_used, 1);
    assert_eq!(env.task_sessions(&task.id).len(), 1);
    assert_eq!(env.passed_runs(&task.id), 1, "the checks ran once");
}

#[test]
fn a_step_agent_that_dies_while_aaop_is_closed_is_unknown_and_never_succeeds() {
    let mut env = setup(&["true"]);
    let id = env.plan_with(1, 2, false, false);
    env.start(
        &id,
        &outline(vec![("M1", vec![step("a", "scenario=hang", &[])])]),
    );
    let session_id = env.orchestrated(&id, "a");
    env.running_session(&session_id);
    // AAOP is closed; the agent dies meanwhile without a final result.
    env.s.sup.detach_all();
    kill_session(&env.db, &session_id);

    env.restart();
    let after = env.session(&session_id);
    assert_eq!(
        after.status,
        SessionStatus::Unknown,
        "never completed from silence: {:?}",
        after.status_reason
    );
    env.reconcile_a_few(&id);
    let task = env.task(&id, "a");
    assert_eq!(
        task.status,
        TaskStatus::Running,
        "waits for evidence or the user"
    );
    let d = env.detail(&id);
    let a = d.steps.iter().find(|s| s.key == "a").expect("a");
    assert_eq!(a.status, StepStatus::Running, "{:?}", a.status_reason);
    assert_eq!(a.auto_retries_used, 0, "an unknown outcome spends no retry");
    assert_eq!(env.task_sessions(&task.id).len(), 1, "not launched again");
    assert!(
        env.runs(&task.id).is_empty(),
        "no checks on an unknown outcome"
    );
}

// ---------------------------------------------------------------------------------------------
// 2. Restart between "agent finished" and "checks ran", and while checks run
// ---------------------------------------------------------------------------------------------

#[test]
fn restart_after_the_agent_finished_but_before_the_checks_runs_them_once() {
    let mut env = setup(&["true"]);
    let id = env.plan_with(1, 0, false, false);
    env.start(
        &id,
        &outline(vec![(
            "M1",
            vec![step("a", "scenario=ok write=a.txt", &[])],
        )]),
    );
    // The turn ends while the orchestrator has not pressed Finish yet (no reconcile here).
    let task = env.task_reaches(&id, "a", &[TaskStatus::WaitingForInput]);
    assert!(env.runs(&task.id).is_empty());

    env.restart();
    env.until(&id, "a checked", |d| {
        status_of(d, "a") == StepStatus::AwaitingMerge
    });
    env.reconcile_a_few(&id);
    let task = env.task(&id, "a");
    assert_eq!(task.status, TaskStatus::Succeeded);
    assert_eq!(env.runs(&task.id).len(), 1, "the checks ran exactly once");
    assert_eq!(env.passed_runs(&task.id), 1);
    assert_eq!(env.task_sessions(&task.id).len(), 1);
}

/// Sets up "the checks were running when AAOP stopped": the first services have no verifier, so
/// Finish moves the task to `verifying` and nothing runs; a run row in `running` is then written
/// directly (the fake cannot pause a check mid-run without a shell).
fn checks_interrupted(env: &Env, plan: &str) -> Task {
    env.task_reaches(plan, "a", &[TaskStatus::WaitingForInput]);
    env.s.plans.reconcile(plan).expect("finish");
    let task = env.task_reaches(plan, "a", &[TaskStatus::Verifying]);
    env.db
        .with(|c| {
            let preset = verification::list_commands(c, &env.project_id)?.remove(0);
            let run = verification::insert_run(
                c,
                &task.id,
                Some(&env.project_id),
                &preset,
                task.worktree_path.as_deref().unwrap_or(""),
            )?;
            verification::mark_running(c, &run.id, "fingerprint-before-the-crash", "", "")?;
            Ok(())
        })
        .expect("a run in progress");
    task
}

#[test]
fn restart_while_checks_run_never_reports_success_from_the_interrupted_run() {
    let mut env = setup_with(&["true"], false);
    let id = env.plan_with(1, 0, false, false);
    env.start(
        &id,
        &outline(vec![(
            "M1",
            vec![step("a", "scenario=ok write=a.txt", &[])],
        )]),
    );
    let task = checks_interrupted(&env, &id);

    env.restart();
    let interrupted = env.runs(&task.id);
    assert_eq!(interrupted.len(), 1);
    assert_eq!(
        interrupted[0].1,
        VerificationStatus::Cancelled,
        "an interrupted run is never trusted"
    );
    env.until(&id, "a settles", |d| {
        status_of(d, "a") != StepStatus::Running
    });
    env.reconcile_a_few(&id);
    let a = env.step_of(&id, "a");
    let task = env.task(&id, "a");
    let mergeable = matches!(a.status, StepStatus::AwaitingMerge | StepStatus::Merged)
        || matches!(
            task.status,
            TaskStatus::Succeeded | TaskStatus::AcceptedManual
        );
    assert!(
        !mergeable || env.passed_runs(&task.id) > 0,
        "success without a passing run: step {:?} ({:?}), task {:?}",
        a.status,
        a.status_reason,
        task.status
    );
    assert_eq!(
        env.task_sessions(&task.id).len(),
        1,
        "the agent is not re-run"
    );
}

#[test]
#[ignore = "defect: checks interrupted by a restart are never re-run; the plan step says it finished without checks"]
fn restart_while_checks_run_runs_the_checks_again() {
    let mut env = setup_with(&["true"], false);
    let id = env.plan_with(1, 0, false, false);
    env.start(
        &id,
        &outline(vec![(
            "M1",
            vec![step("a", "scenario=ok write=a.txt", &[])],
        )]),
    );
    let task = checks_interrupted(&env, &id);

    env.restart();
    let d = env.until(&id, "a settles", |d| {
        status_of(d, "a") != StepStatus::Running
    });
    let a = d.steps.iter().find(|s| s.key == "a").expect("a");
    assert_eq!(
        a.status,
        StepStatus::AwaitingMerge,
        "the project has checks, so they run again: {:?}",
        a.status_reason
    );
    assert_eq!(env.passed_runs(&task.id), 1);
}

#[test]
#[ignore = "defect: after checks are interrupted by a restart, a reviewer approval makes AAOP accept the step as if the project had no checks"]
fn restart_while_checks_run_is_not_accepted_as_unchecked_after_a_review() {
    let mut env = setup_with(&["true"], false);
    // Reviewer on, accept-unchecked on (the default): the path that turns a lost check into a
    // mergeable step.
    let id = env.plan_with(1, 0, true, false);
    env.start(
        &id,
        &outline(vec![(
            "M1",
            vec![step("a", "scenario=ok write=a.txt review=approve", &[])],
        )]),
    );
    let task = checks_interrupted(&env, &id);

    env.restart();
    env.until(&id, "a settles", |d| {
        !matches!(
            status_of(d, "a"),
            StepStatus::Running | StepStatus::Reviewing
        )
    });
    env.reconcile_a_few(&id);
    let a = env.step_of(&id, "a");
    let task = env.db.with(|c| tasks::get(c, &task.id)).expect("task");
    assert!(
        env.passed_runs(&task.id) > 0 || task.status != TaskStatus::AcceptedManual,
        "accepted without any passing check: step {:?} ({:?}), task {:?} ({:?})",
        a.status,
        a.status_reason,
        task.status,
        task.status_reason
    );
}

// ---------------------------------------------------------------------------------------------
// 3. Restart while the reviewer runs, and after its verdict before the merge
// ---------------------------------------------------------------------------------------------

#[test]
fn restart_while_the_reviewer_runs_reads_its_verdict_and_starts_no_second_reviewer() {
    let mut env = setup(&["true"]);
    let id = env.plan_with(1, 0, true, false);
    env.start(
        &id,
        &outline(vec![(
            "M1",
            vec![step("a", "scenario=ok write=a.txt review=approve", &[])],
        )]),
    );
    env.until(&id, "the reviewer starts", |d| {
        status_of(d, "a") == StepStatus::Reviewing
    });
    // The fake reviewer answers at once, so it may finish before or after AAOP "closes"; either
    // way its verdict is read after the restart (see the gaps in the report).
    env.restart();
    let d = env.until(&id, "a reviewed", |d| {
        status_of(d, "a") == StepStatus::AwaitingMerge
    });
    env.reconcile_a_few(&id);
    let a = d.steps.iter().find(|s| s.key == "a").expect("a");
    assert_eq!(env.reviewers(&id, "a"), 1, "no second reviewer");
    assert_eq!(a.review.as_ref().expect("review")["verdict"], "approve");
    let task = env.task(&id, "a");
    assert_eq!(env.task_sessions(&task.id).len(), 1);
    assert_eq!(env.passed_runs(&task.id), 1);
}

#[test]
fn restart_after_the_verdict_but_before_the_merge_keeps_the_step_waiting_and_merges_once() {
    let mut env = setup(&["true"]);
    let id = env.plan_with(1, 0, true, false);
    env.start(
        &id,
        &outline(vec![(
            "M1",
            vec![step("a", "scenario=ok write=a.txt review=approve", &[])],
        )]),
    );
    env.until(&id, "a reviewed", |d| {
        status_of(d, "a") == StepStatus::AwaitingMerge
    });
    let before = env.picture(&id);

    env.restart();
    env.reconcile_a_few(&id);
    assert_eq!(env.picture(&id), before, "nothing moves by itself");
    assert_eq!(env.reviewers(&id, "a"), 1);

    let step_id = env.step_of(&id, "a").id;
    env.s.plans.merge_step(&step_id).expect("merge");
    assert_eq!(env.step_of(&id, "a").status, StepStatus::Merged);
    assert_eq!(env.merges_of(&id, "a"), 1);
}

// ---------------------------------------------------------------------------------------------
// 4. Restart during or just after a merge
// ---------------------------------------------------------------------------------------------

#[test]
fn restart_just_after_a_merge_keeps_one_merge_and_adoption_is_idempotent() {
    let mut env = setup(&["true"]);
    let id = env.plan_with(1, 0, false, false);
    env.start(
        &id,
        &outline(vec![
            ("M1", vec![step("a", "scenario=ok write=a.txt", &[])]),
            ("M2", vec![step("b", "scenario=ok write=b.txt", &["a"])]),
        ]),
    );
    env.until(&id, "a checked", |d| {
        status_of(d, "a") == StepStatus::AwaitingMerge
    });
    let step_id = env.step_of(&id, "a").id;
    env.s.plans.merge_step(&step_id).expect("merge");

    env.restart();
    assert_eq!(
        env.adopted_at_restart, 0,
        "the merge already moved the branch"
    );
    assert_eq!(env.s.plans.adopt_merged_snapshots().expect("again"), 0);
    let d = env.until(&id, "milestone review", |d| {
        d.plan.status == PlanStatus::MilestoneReview
    });
    assert_eq!(status_of(&d, "a"), StepStatus::Merged);
    assert_eq!(env.merges_of(&id, "a"), 1);
    assert!(
        env.s.plans.merge_step(&step_id).is_err(),
        "a merged step cannot be merged again"
    );
    assert_eq!(env.merges_of(&id, "a"), 1);

    // The crash came after the merge was recorded but before the step's branch moved (ADR-030):
    // the next start moves it, once.
    let task = env.task(&id, "a");
    let wt = PathBuf::from(task.worktree_path.clone().expect("worktree"));
    let branch = task.branch_name.clone().expect("branch");
    let snapshot = env.step_of(&id, "a").snapshot_commit.expect("snapshot");
    git(
        &wt,
        &[
            "update-ref",
            &format!("refs/heads/{branch}"),
            &format!("{snapshot}^"),
        ],
    );
    git(&wt, &["reset", "-q"]);
    env.restart();
    assert_eq!(env.adopted_at_restart, 1);
    env.restart();
    assert_eq!(env.adopted_at_restart, 0, "idempotent");
    assert_eq!(git(&wt, &["rev-parse", "HEAD"]), snapshot);
    assert_eq!(git(&wt, &["status", "--porcelain"]), "");
    assert_eq!(env.merges_of(&id, "a"), 1);
    assert_eq!(env.step_of(&id, "a").status, StepStatus::Merged);
}

/// The merge commit is on the plan branch but AAOP stopped before recording it: the git half of
/// `merge_step` is replayed with AAOP's own git functions, the database is left as it was. The
/// snapshot is dated a minute back, as it would be when the app restarts later.
fn merge_in_git_only(env: &Env, plan: &str, key: &str) {
    let task = env.task(plan, key);
    let step = env.step_of(plan, key);
    let wt = PathBuf::from(task.worktree_path.expect("worktree"));
    let plan_tree = PathBuf::from(env.detail(plan).plan.worktree_path.expect("plan tree"));
    let tree = aaop_git::worktree_tree(&wt).expect("tree");
    let head = git(&wt, &["rev-parse", "HEAD"]);
    let earlier = (chrono::Utc::now() - chrono::Duration::seconds(60)).to_rfc3339();
    let out = Command::new("git")
        .args(["commit-tree", &tree, "-p", &head, "-m", &step.title])
        .current_dir(&wt)
        .env("GIT_AUTHOR_DATE", &earlier)
        .env("GIT_COMMITTER_DATE", &earlier)
        .output()
        .expect("commit-tree");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let snapshot = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let outcome = aaop_git::merge_no_ff(
        &plan_tree,
        &snapshot,
        &format!("Merge plan step {}: {}", step.key, step.title),
    )
    .expect("merge");
    assert!(matches!(outcome, aaop_git::MergeOutcome::Merged(_)));
}

#[test]
#[ignore = "defect: a merge made in git but not yet recorded when AAOP stops is merged a second time after the restart"]
fn restart_between_the_git_merge_and_recording_it_does_not_merge_twice() {
    let mut env = setup(&["true"]);
    let id = env.plan_with(1, 0, false, false);
    env.start(
        &id,
        &outline(vec![(
            "M1",
            vec![step("a", "scenario=ok write=a.txt", &[])],
        )]),
    );
    env.until(&id, "a checked", |d| {
        status_of(d, "a") == StepStatus::AwaitingMerge
    });
    merge_in_git_only(&env, &id, "a");
    assert_eq!(env.merges_of(&id, "a"), 1);

    env.restart();
    // The step still reads "awaiting merge", so the user presses Merge (Merge automatically
    // would do the same on its own).
    let step_id = env.step_of(&id, "a").id;
    let merged = env.s.plans.merge_step(&step_id);
    assert_eq!(
        env.merges_of(&id, "a"),
        1,
        "the plan branch has the step's merge once (merge_step returned {:?})",
        merged.as_ref().map(|d| status_of(d, "a"))
    );
    assert_eq!(env.step_of(&id, "a").status, StepStatus::Merged);
}

#[test]
#[ignore = "defect: a restart between the merge and the handoff commit leaves the plan branch without the step's handoff note for good"]
fn restart_before_the_handoff_note_is_committed_commits_it_later() {
    let mut env = setup(&["true"]);
    let id = env.plan_with(1, 0, false, false);
    env.start(
        &id,
        &outline(vec![(
            "M1",
            vec![step("a", "scenario=ok write=a.txt", &[])],
        )]),
    );
    env.until(&id, "a checked", |d| {
        status_of(d, "a") == StepStatus::AwaitingMerge
    });
    let step_id = env.step_of(&id, "a").id;
    env.s.plans.merge_step(&step_id).expect("merge");
    // The moment: the merge is recorded, the handoff commit never happened. Undo that commit.
    let plan_tree = PathBuf::from(env.detail(&id).plan.worktree_path.expect("plan tree"));
    assert_eq!(git(&plan_tree, &["log", "-1", "--format=%s"]), "Handoff: a");
    git(&plan_tree, &["reset", "-q", "--hard", "HEAD^"]);

    env.restart();
    env.until(&id, "milestone review", |d| {
        d.plan.status == PlanStatus::MilestoneReview
    });
    assert!(
        plan_tree.join("docs/plan/handoffs/a.md").is_file(),
        "the handoff note reaches the plan branch after the restart"
    );
}

// ---------------------------------------------------------------------------------------------
// 5. Restart during an automatic retry after a failed check
// ---------------------------------------------------------------------------------------------

fn retry_plan(env: &Env) -> String {
    let id = env.plan_with(1, 2, false, false);
    env.start(
        &id,
        &outline(vec![(
            "M1",
            vec![step("a", "scenario=ok write_on_retry=ok.txt", &[])],
        )]),
    );
    id
}

#[test]
fn restart_after_a_failed_check_but_before_the_retry_retries_exactly_once() {
    let mut env = setup(&["test", "-f", "ok.txt"]);
    let id = retry_plan(&env);
    // Press Finish once; then only watch the database: the checks fail with no orchestrator
    // around to start the retry.
    env.task_reaches(&id, "a", &[TaskStatus::WaitingForInput]);
    env.s.plans.reconcile(&id).expect("finish");
    let failed = env.task_reaches(&id, "a", &[TaskStatus::Failed]);
    wait("the checks to end", || {
        (!env.s.verifier.is_running(&failed.id)).then_some(())
    });
    assert_eq!(env.step_of(&id, "a").auto_retries_used, 0);

    env.restart();
    env.until(&id, "a passes after one retry", |d| {
        status_of(d, "a") == StepStatus::AwaitingMerge
    });
    env.reconcile_a_few(&id);
    let a = env.step_of(&id, "a");
    assert_eq!(a.auto_retries_used, 1, "not double-counted");
    let task = env.task(&id, "a");
    assert_eq!(
        env.task_sessions(&task.id).len(),
        2,
        "one first run, one retry"
    );
    assert_eq!(task.attempts_used, 2);
    assert_eq!(task.status, TaskStatus::Succeeded);
}

#[test]
fn restart_while_the_retry_runs_counts_it_once_and_does_not_launch_it_again() {
    let mut env = setup(&["test", "-f", "ok.txt"]);
    let id = retry_plan(&env);
    env.until(&id, "the retry starts", |d| {
        d.steps
            .iter()
            .any(|s| s.key == "a" && s.auto_retries_used == 1 && s.status == StepStatus::Running)
    });
    env.restart();
    env.until(&id, "a passes after the retry", |d| {
        status_of(d, "a") == StepStatus::AwaitingMerge
    });
    env.reconcile_a_few(&id);
    let a = env.step_of(&id, "a");
    assert_eq!(a.auto_retries_used, 1);
    let task = env.task(&id, "a");
    assert_eq!(env.task_sessions(&task.id).len(), 2);
    assert_eq!(task.status, TaskStatus::Succeeded);
}

#[test]
fn restart_after_the_retry_launched_but_before_it_was_counted_launches_nothing_more() {
    let mut env = setup(&["test", "-f", "ok.txt"]);
    let id = retry_plan(&env);
    env.until(&id, "the retry starts", |d| {
        d.steps
            .iter()
            .any(|s| s.key == "a" && s.auto_retries_used == 1 && s.status == StepStatus::Running)
    });
    // The moment inside `restart_step`: `continue_with` launched the retry, the step row was not
    // updated yet (count, orchestrated session). Set up directly in the database.
    let task = env.task(&id, "a");
    let sessions_now = env.task_sessions(&task.id);
    assert_eq!(sessions_now.len(), 2);
    let first = sessions_now[0].0.clone();
    let step_id = env.step_of(&id, "a").id;
    env.db
        .with(|c| {
            c.execute(
                "UPDATE plan_steps SET auto_retries_used = 0, orchestrated_session_id = ?2,
                    status_reason = NULL WHERE id = ?1",
                rusqlite::params![step_id, first],
            )?;
            Ok(())
        })
        .expect("the moment");

    env.restart();
    env.until(&id, "a settles", |d| {
        status_of(d, "a") != StepStatus::Running
    });
    env.reconcile_a_few(&id);
    let a = env.step_of(&id, "a");
    let task = env.task(&id, "a");
    assert_eq!(
        env.task_sessions(&task.id).len(),
        2,
        "the retry is not launched a second time: step {:?} ({:?})",
        a.status,
        a.status_reason
    );
    assert!(a.auto_retries_used <= 1);
    if a.status == StepStatus::AwaitingMerge {
        assert!(
            env.passed_runs(&task.id) > 0,
            "no success without a passing run"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// 6. Restart while an approval is pending
// ---------------------------------------------------------------------------------------------

struct ApprovalEnv {
    dir: tempfile::TempDir,
    db: Db,
    sup: Arc<Supervisor>,
    service: Arc<ApprovalService>,
    server: Option<IpcServer>,
    project_id: String,
    installation_id: String,
}

impl Drop for ApprovalEnv {
    fn drop(&mut self) {
        self.sup.detach_all();
        kill_recorded_sessions(&self.db);
        if let Some(server) = self.server.take() {
            server.stop();
        }
    }
}

impl ApprovalEnv {
    fn socket(&self) -> PathBuf {
        self.dir.path().join("d").join("ipc").join("aaop.sock")
    }

    fn bridge(db: &Db, data: &Path, socket: &Path) -> Arc<Supervisor> {
        Supervisor::with_bridge(
            db.clone(),
            Arc::new(Quiet),
            data,
            BridgeSettings {
                socket: socket.to_path_buf(),
                helper_executable: PathBuf::from(APP),
            },
        )
    }

    fn new() -> Self {
        // Socket paths are limited to 104 bytes on macOS, so stay under /tmp.
        let dir = tempfile::Builder::new()
            .prefix("aaop-inv-")
            .tempdir_in("/tmp")
            .expect("tempdir");
        let project_dir = dir.path().join("p");
        std::fs::create_dir_all(&project_dir).expect("project");
        let db = Db::new(database::open(&dir.path().join("aaop.db")).expect("db"));
        let probe = adapter_for(Provider::ClaudeCode)
            .expect("adapter")
            .probe(Path::new(FAKE));
        let (project_id, installation_id) = db
            .with(|conn| {
                let project = project_service::add(conn, &project_dir.to_string_lossy())?;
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
        let data = dir.path().join("d");
        let socket = data.join("ipc").join("aaop.sock");
        let service = ApprovalService::new(db.clone(), Arc::new(Quiet));
        let server = ipc::serve(&socket, service.clone()).expect("ipc");
        let sup = Self::bridge(&db, &data, &socket);
        Self {
            dir,
            db,
            sup,
            service,
            server: Some(server),
            project_id,
            installation_id,
        }
    }

    fn launch(&self, objective: &str, timeout_seconds: u32) -> (String, AgentSession) {
        let task_id = self
            .db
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
                        provider: Provider::ClaudeCode,
                    },
                )
            })
            .expect("task")
            .id;
        let session = self
            .sup
            .launch(LaunchInput {
                project_id: self.project_id.clone(),
                task_id: Some(task_id.clone()),
                prompt: String::new(),
                installation_id: Some(self.installation_id.clone()),
                resume: false,
            })
            .expect("launch");
        (task_id, session)
    }

    fn approvals(&self) -> Vec<aaop_desktop_lib::domain::entities::Approval> {
        self.db
            .with(|conn| approvals::list(conn, &ApprovalFilter::default(), 50))
            .expect("approvals")
    }

    fn pending(&self) -> aaop_desktop_lib::domain::entities::Approval {
        wait("a pending approval", || {
            self.approvals()
                .into_iter()
                .find(|a| a.status == ApprovalStatus::Pending)
        })
    }

    fn session(&self, id: &str) -> AgentSession {
        self.db.with(|c| sessions::get(c, id)).expect("session")
    }

    /// AAOP quits and opens again: listener, watchers and services are new; the startup sweeps
    /// run once.
    fn restart(&mut self) {
        if let Some(server) = self.server.take() {
            server.stop();
        }
        self.sup.detach_all();
        let data = self.dir.path().join("d");
        let socket = self.socket();
        self.service = ApprovalService::new(self.db.clone(), Arc::new(Quiet));
        self.server = Some(ipc::serve(&socket, self.service.clone()).expect("ipc again"));
        self.sup = Self::bridge(&self.db, &data, &socket);
        self.sup.recover().expect("recover");
        self.service.expire_due().expect("expire");
        self.service.remind_due().expect("remind");
        self.sup.sweep_stalls().expect("stalls");
    }
}

#[test]
#[ignore = "suspected defect: after an agent is killed while waiting for approval, the next session's approval request never arrives in the same process (passes when run alone)"]
fn restart_with_a_pending_approval_keeps_it_pending_until_its_timeout_never_approved() {
    let mut env = ApprovalEnv::new();
    let (task_id, session) = env.launch("scenario=hang ask=Bash", 60);
    let pending = env.pending();
    wait("the session to wait for approval", || {
        (env.session(&session.id).status == SessionStatus::WaitingForApproval).then_some(())
    });

    for _ in 0..3 {
        env.restart();
        let all = env.approvals();
        assert_eq!(all.len(), 1, "the same approval, not a new one");
        assert_eq!(all[0].id, pending.id);
        assert_eq!(
            all[0].status,
            ApprovalStatus::Pending,
            "never decided by a restart"
        );
        assert_eq!(
            env.session(&session.id).status,
            SessionStatus::WaitingForApproval
        );
        assert!(env.sup.is_watching(&session.id));
        let task = env.db.with(|c| tasks::get(c, &task_id)).expect("task");
        assert_eq!(task.status, TaskStatus::WaitingForApproval);
    }

    // The deadline passes while AAOP is closed: the next start expires it, as a denial.
    env.db
        .with(|conn| {
            conn.execute(
                "UPDATE approvals SET timeout_at = '2000-01-01T00:00:00.000Z' WHERE id = ?1",
                [&pending.id],
            )?;
            Ok(())
        })
        .expect("backdate");
    env.restart();
    let a = env.approvals().remove(0);
    assert_eq!(a.status, ApprovalStatus::Expired);
    assert_eq!(a.decision_source, Some(DecisionSource::Timeout));
    env.restart();
    assert_eq!(env.approvals().remove(0).status, ApprovalStatus::Expired);
}

#[test]
#[ignore = "suspected defect: the approval request never arrives when another approval test ran earlier (same process, or tests/approvals.rs in the same cargo run); passes alone"]
fn a_pending_approval_whose_agent_died_while_aaop_was_closed_is_cancelled_not_approved() {
    let mut env = ApprovalEnv::new();
    let (task_id, session) = env.launch("scenario=hang ask=Bash", 60);
    let pending = env.pending();
    wait("the session to wait for approval", || {
        (env.session(&session.id).status == SessionStatus::WaitingForApproval).then_some(())
    });
    env.sup.detach_all();
    kill_session(&env.db, &session.id);

    env.restart();
    let a = env
        .db
        .with(|c| approvals::get(c, &pending.id))
        .expect("approval");
    assert_eq!(a.status, ApprovalStatus::Cancelled, "{:?}", a.decision_note);
    assert_ne!(a.decision_source, Some(DecisionSource::User));
    let s = env.session(&session.id);
    assert_eq!(s.status, SessionStatus::Unknown, "{:?}", s.status_reason);
    let task = env.db.with(|c| tasks::get(c, &task_id)).expect("task");
    assert!(
        !matches!(
            task.status,
            TaskStatus::Succeeded | TaskStatus::AcceptedManual | TaskStatus::CompletedUnverified
        ),
        "{:?}",
        task.status
    );
    env.restart();
    assert_eq!(
        env.db
            .with(|c| approvals::get(c, &pending.id))
            .expect("approval")
            .status,
        ApprovalStatus::Cancelled
    );
}

// ---------------------------------------------------------------------------------------------
// 7. Repeated restarts converge
// ---------------------------------------------------------------------------------------------

#[test]
fn three_restarts_in_a_row_converge_to_the_same_state() {
    let mut env = setup(&["true"]);
    let id = env.plan_with(3, 2, true, false);
    env.start(
        &id,
        &outline(vec![(
            "M1",
            vec![
                // Still working at every restart.
                step("live", "scenario=hang", &[]),
                // Reviewed and waiting for the merge.
                step("done", "scenario=ok write=done.txt review=approve", &[]),
                // Died while AAOP was closed: unknown.
                step("dead", "scenario=hang", &[]),
            ],
        )]),
    );
    env.until(&id, "done is reviewed", |d| {
        status_of(d, "done") == StepStatus::AwaitingMerge
    });
    let live = env.orchestrated(&id, "live");
    let dead = env.orchestrated(&id, "dead");
    env.running_session(&live);
    env.running_session(&dead);
    env.s.sup.detach_all();
    kill_session(&env.db, &dead);

    let mut pictures = Vec::new();
    for round in 0..3 {
        // The last start lets the orchestrator run before recovery (the two startup threads race).
        env.restart_ordered(round == 2);
        env.reconcile_a_few(&id);
        assert!(
            env.s.sup.is_watching(&live),
            "round {round}: live re-attached"
        );
        pictures.push((env.picture(&id), env.detail(&id).plan.status));
    }
    assert_eq!(pictures[0], pictures[1]);
    assert_eq!(pictures[1], pictures[2]);
    let (steps, plan_status) = &pictures[2];
    assert_eq!(*plan_status, PlanStatus::Active);
    let by_key = |k: &str| steps.iter().find(|s| s.key == k).expect("step");
    assert_eq!(by_key("live").status, StepStatus::Running);
    assert_eq!(by_key("live").sessions.len(), 1);
    assert_eq!(by_key("live").sessions[0].1, SessionStatus::Running);
    assert_eq!(by_key("dead").status, StepStatus::Running);
    assert_eq!(
        by_key("dead").sessions,
        vec![(dead.clone(), SessionStatus::Unknown)]
    );
    assert_eq!(by_key("dead").retries, 0);
    assert_eq!(by_key("done").status, StepStatus::AwaitingMerge);
    assert_eq!(by_key("done").runs.len(), 1);
    assert_eq!(env.reviewers(&id, "done"), 1);
    let reconciled = env
        .db
        .with(|c| events::list_for_session(c, &live, 0, 10_000))
        .expect("events")
        .into_iter()
        .filter(|e| e.event_type == "recovery.reconciled")
        .count();
    assert_eq!(reconciled, 3, "one reconciliation record per start");
}
