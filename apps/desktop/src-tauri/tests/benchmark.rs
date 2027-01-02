//! Benchmark runner (docs/benchmark.md, next-phase §1.3). Not a test: it is `#[ignore]`d and
//! does nothing unless `AAOP_BENCH_PROVIDER` is set, so `cargo test` never runs it by accident.
//! `benchmark/run.sh` is the way to call it.
//!
//! It drives AAOP headlessly through the same services the app wires up in `lib.rs`
//! (Supervisor with the permission bridge, ApprovalService over the IPC socket,
//! VerificationService, PlanService). Each benchmark task becomes its own project (a fixture
//! repository made by the task's `setup.sh`) and a one-step plan; the step's check is the task's
//! hidden `check.py`, kept outside the repository. The runner stands in for the user: it answers
//! approvals by policy and stops when the step needs a person (checked and waiting to merge, or
//! needs_you/with_you/conflict). Metrics come afterwards from the run's SQLite file
//! (`benchmark/metrics.py`); this file only writes `manifest.json`.
//!
//! Environment:
//! - `AAOP_BENCH_PROVIDER`: `fake` (the test double, no cost) or `claude` (real Claude Code).
//! - `AAOP_BENCH_RUN_DIR`: a new, empty folder under `/tmp/aaop-bench-` (the run's data dir).
//! - `AAOP_BENCH_TASKS_DIR`: defaults to `benchmark/tasks` in this repository.
//! - `AAOP_BENCH_ONLY`: comma-separated task ids to run (default: all).
//! - `AAOP_BENCH_APPROVALS`: `allow` (default) or `deny`, the runner's answer to every approval.
//! - `AAOP_BENCH_TASK_TIMEOUT`: seconds per task (default 60 fake, 1200 claude).
//! - `AAOP_BENCH_RETRIES`: the plan's automatic retries (default 2, AAOP's default).
//! - `AAOP_BENCH_REVIEW`: `1` turns the reviewer agent on (default off: it doubles the cost).
//! - `claude` only: `AAOP_BENCH_CONFIRM_SPEND=yes` is required, and `AAOP_BENCH_CLAUDE` may give
//!   the executable (default: `claude` found on `PATH`).

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aaop_desktop_lib::application::approvals::{ApprovalService, UserChoice};
use aaop_desktop_lib::application::plans::{PlanDetail, PlanService};
use aaop_desktop_lib::application::projects as project_service;
use aaop_desktop_lib::application::sessions::{BridgeSettings, EventSink, Supervisor};
use aaop_desktop_lib::application::verification::VerificationService;
use aaop_desktop_lib::domain::entities::{
    AgentEvent, Approval, ApprovalScope, ApprovalStatus, VerificationCommandInput,
};
use aaop_desktop_lib::domain::plan::{
    Criterion, CriterionCheck, MilestoneOutline, NewPlan, PlanOutline, PlanStatus, StepOutline,
    StepStatus,
};
use aaop_desktop_lib::domain::session::{AgentSession, Provider};
use aaop_desktop_lib::domain::task::Task;
use aaop_desktop_lib::infrastructure::database::approvals::{self as approval_db, ApprovalFilter};
use aaop_desktop_lib::infrastructure::database::{self, Db, providers, verification};
use aaop_desktop_lib::infrastructure::ipc;
use aaop_desktop_lib::providers::adapter_for;
use serde_json::{Value, json};

/// The app binary, which Claude Code runs as the permission helper (ADR-019).
const APP: &str = env!("CARGO_BIN_EXE_aaop-desktop");
/// Only built with `--features fake-provider`.
const FAKE: Option<&str> = option_env!("CARGO_BIN_EXE_aaop-fake-provider");
const RUN_DIR_PREFIX: &str = "/tmp/aaop-bench-";
const POLL: Duration = Duration::from_millis(200);

struct Quiet;
impl EventSink for Quiet {
    fn session_updated(&self, _: &AgentSession) {}
    fn agent_event(&self, _: &AgentEvent) {}
    fn task_updated(&self, _: &Task) {}
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Fake,
    Claude,
}

struct Settings {
    mode: Mode,
    run_dir: PathBuf,
    tasks_dir: PathBuf,
    only: Option<Vec<String>>,
    approvals: UserChoice,
    timeout: Duration,
    retries: i64,
    review: bool,
}

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn settings() -> Option<Settings> {
    let mode = match env("AAOP_BENCH_PROVIDER")?.as_str() {
        "fake" => Mode::Fake,
        "claude" => Mode::Claude,
        other => panic!("AAOP_BENCH_PROVIDER must be fake or claude, not {other:?}"),
    };
    if mode == Mode::Claude {
        assert_eq!(
            env("AAOP_BENCH_CONFIRM_SPEND").as_deref(),
            Some("yes"),
            "a claude run spends real usage: set AAOP_BENCH_CONFIRM_SPEND=yes to go ahead"
        );
    }
    let run_dir = PathBuf::from(env("AAOP_BENCH_RUN_DIR").expect("AAOP_BENCH_RUN_DIR is required"));
    let text = run_dir.to_string_lossy().into_owned();
    assert!(
        text.starts_with(RUN_DIR_PREFIX) && !text.contains(".."),
        "the run folder must be under {RUN_DIR_PREFIX}*, not {text}"
    );
    if run_dir.exists() {
        let empty = std::fs::read_dir(&run_dir)
            .expect("read run dir")
            .next()
            .is_none();
        assert!(empty, "{text} is not empty: every run needs a new folder");
    }
    let tasks_dir = env("AAOP_BENCH_TASKS_DIR").map_or_else(
        || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../benchmark/tasks"),
        PathBuf::from,
    );
    let approvals = match env("AAOP_BENCH_APPROVALS").as_deref() {
        None | Some("allow") => UserChoice::Allow,
        Some("deny") => UserChoice::Deny,
        Some(other) => panic!("AAOP_BENCH_APPROVALS must be allow or deny, not {other:?}"),
    };
    let default_timeout = if mode == Mode::Fake { 60 } else { 1200 };
    Some(Settings {
        mode,
        run_dir,
        tasks_dir,
        only: env("AAOP_BENCH_ONLY").map(|v| v.split(',').map(|s| s.trim().to_owned()).collect()),
        approvals,
        timeout: Duration::from_secs(env("AAOP_BENCH_TASK_TIMEOUT").map_or(default_timeout, |v| {
            v.parse().expect("AAOP_BENCH_TASK_TIMEOUT: seconds")
        })),
        retries: env("AAOP_BENCH_RETRIES").map_or(2, |v| v.parse().expect("AAOP_BENCH_RETRIES")),
        review: env("AAOP_BENCH_REVIEW").as_deref() == Some("1"),
    })
}

/// `claude` on `PATH`, looked up without a shell.
fn find_on_path(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
}

fn provider_executable(mode: Mode) -> PathBuf {
    match mode {
        Mode::Fake => PathBuf::from(
            FAKE.expect("the fake provider needs: cargo test --features fake-provider"),
        ),
        Mode::Claude => env("AAOP_BENCH_CLAUDE")
            .map(PathBuf::from)
            .or_else(|| find_on_path("claude"))
            .expect("claude not found: set AAOP_BENCH_CLAUDE"),
    }
}

/// One task's `task.json`.
struct BenchTask {
    dir: PathBuf,
    id: String,
    spec: Value,
}

impl BenchTask {
    fn str(&self, key: &str) -> String {
        self.spec[key]
            .as_str()
            .unwrap_or_else(|| panic!("{}: task.json needs {key}", self.id))
            .to_owned()
    }

    fn list(&self, key: &str) -> Vec<String> {
        self.spec[key]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default()
    }
}

fn load_tasks(s: &Settings) -> Vec<BenchTask> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&s.tasks_dir)
        .unwrap_or_else(|e| panic!("{}: {e}", s.tasks_dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.join("task.json").is_file())
        .collect();
    dirs.sort();
    dirs.into_iter()
        .map(|dir| {
            let text = std::fs::read_to_string(dir.join("task.json")).expect("task.json");
            let spec: Value = serde_json::from_str(&text).expect("task.json is JSON");
            let id = spec["id"].as_str().expect("task id").to_owned();
            BenchTask { dir, id, spec }
        })
        .filter(|t| s.mode == Mode::Fake || t.spec["fake_only"] != json!(true))
        .filter(|t| s.only.as_ref().is_none_or(|only| only.contains(&t.id)))
        .collect()
}

fn run(program: &str, args: &[&Path], cwd: &Path) {
    let out = Command::new(program)
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap_or_else(|e| panic!("{program}: {e}"));
    assert!(
        out.status.success(),
        "{program} {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

struct Harness {
    db: Db,
    plans: Arc<PlanService>,
    verifier: Arc<VerificationService>,
    approvals: Arc<ApprovalService>,
    sup: Arc<Supervisor>,
    _server: ipc::IpcServer,
}

fn harness(run_dir: &Path, provider_exe: &Path) -> Harness {
    let data = run_dir.join("d");
    std::fs::create_dir_all(&data).expect("data dir");
    let db = Db::new(database::open(&data.join("aaop.db")).expect("db"));
    let probe = adapter_for(Provider::ClaudeCode)
        .expect("adapter")
        .probe(provider_exe);
    db.with(|conn| {
        providers::upsert(
            conn,
            Provider::ClaudeCode,
            &provider_exe.to_string_lossy(),
            probe.version.as_deref(),
            probe.availability,
            &serde_json::to_value(&probe).expect("probe json"),
        )
    })
    .expect("installation");
    // Wired as in lib.rs: approvals arrive over the socket through the app binary as helper.
    let sink: Arc<dyn EventSink> = Arc::new(Quiet);
    let approvals = ApprovalService::new(db.clone(), Arc::clone(&sink));
    let socket = data.join("ipc").join("aaop.sock");
    let server = ipc::serve(&socket, Arc::clone(&approvals) as _).expect("ipc socket");
    let sup = Supervisor::with_bridge(
        db.clone(),
        Arc::clone(&sink),
        &data,
        BridgeSettings {
            socket,
            helper_executable: PathBuf::from(APP),
        },
    );
    let verifier = VerificationService::new(db.clone(), Arc::clone(&sink), &data);
    sup.set_verifier(Arc::clone(&verifier));
    let plans = PlanService::new(db.clone(), Arc::clone(&sup), sink, &data);
    plans.set_verifier(Arc::clone(&verifier));
    Harness {
        db,
        plans,
        verifier,
        approvals,
        sup,
        _server: server,
    }
}

/// The outcome the runner saw; everything else is read from the database later.
struct Outcome {
    plan_id: String,
    step_status: StepStatus,
    timed_out: bool,
    runner_seconds: f64,
    approvals_answered: usize,
}

impl Harness {
    fn pending_approvals(&self, task_id: &str) -> Vec<Approval> {
        self.db
            .with(|conn| {
                approval_db::list(
                    conn,
                    &ApprovalFilter {
                        statuses: vec![ApprovalStatus::Pending],
                        task_id: Some(task_id.to_owned()),
                        ..ApprovalFilter::default()
                    },
                    50,
                )
            })
            .expect("approvals")
    }

    fn run_task(&self, s: &Settings, task: &BenchTask) -> Outcome {
        let repo = s.run_dir.join("repos").join(&task.id);
        std::fs::create_dir_all(repo.parent().expect("repos")).expect("repos dir");
        run("bash", &[&task.dir.join("setup.sh"), &repo], &task.dir);

        // The check stays outside the repository so the agent cannot change it.
        let check = &task.spec["check"];
        let check_dir = s.run_dir.join("checks").join(&task.id);
        std::fs::create_dir_all(&check_dir).expect("checks dir");
        let script = check["script"].as_str().expect("check.script");
        let check_path = check_dir.join(script);
        std::fs::copy(task.dir.join(script), &check_path).expect("copy check");

        let project_id = self
            .db
            .with(|conn| project_service::add(conn, &repo.to_string_lossy()))
            .expect("project")
            .id;
        self.db
            .with(|conn| {
                verification::save_command(
                    conn,
                    &project_id,
                    &VerificationCommandInput {
                        id: None,
                        name: "benchmark check".into(),
                        executable: check["executable"].as_str().expect("executable").into(),
                        args: vec![check_path.to_string_lossy().into_owned()],
                        relative_cwd: ".".into(),
                        timeout_seconds: check["timeout_seconds"].as_i64().unwrap_or(300),
                        required: true,
                        run_at: Default::default(),
                    },
                )
            })
            .expect("preset");

        let mut objective = task.str("objective");
        if s.mode == Mode::Fake
            && let Some(hint) = task.spec["fake_hint"].as_str()
        {
            // The fake provider reads its scenario from the prompt.
            objective = format!("{objective}\n\n{hint}");
        }
        let plan_id = self
            .plans
            .create(NewPlan {
                project_id,
                title: task.str("title"),
                documents: Vec::new(),
                brief: task.str("description"),
                provider: Provider::ClaudeCode,
                max_parallel: 1,
                max_auto_retries: s.retries,
                review_enabled: s.review,
                auto_accept_unchecked: false,
                auto_merge: false,
                final_review: true,
            })
            .expect("plan")
            .id;
        let outline = PlanOutline {
            milestones: vec![MilestoneOutline {
                name: "Benchmark".into(),
                checklist: Vec::new(),
                steps: vec![StepOutline {
                    key: "task".into(),
                    title: task.str("title"),
                    objective,
                    sections: Vec::new(),
                    constraints: task.list("constraints"),
                    acceptance_criteria: task
                        .list("acceptance_criteria")
                        .into_iter()
                        .map(|c| Criterion::new(c, CriterionCheck::Test))
                        .collect(),
                    depends_on: Vec::new(),
                }],
            }],
        };
        let saved = self
            .plans
            .save_outline(&plan_id, &outline)
            .expect("outline");
        assert!(saved.problems.is_empty(), "{:?}", saved.problems);

        let started = Instant::now();
        self.plans.approve(&plan_id).expect("start plan");
        let mut answered = 0;
        let (status, timed_out) = loop {
            // What the app's background loop does every few seconds.
            self.plans.reconcile(&plan_id).expect("reconcile");
            self.approvals.expire_due().expect("expire approvals");
            self.sup.sweep_stalls().expect("stalls");
            let d = self.plans.detail(&plan_id).expect("detail");
            let step = d.steps.first().expect("one step");
            if let Some(task_id) = step.task_id.as_deref() {
                for a in self.pending_approvals(task_id) {
                    self.approvals
                        .decide(
                            &a.id,
                            s.approvals,
                            ApprovalScope::Once,
                            Some("benchmark runner"),
                        )
                        .expect("decide");
                    answered += 1;
                }
            }
            let verifying = step
                .task_id
                .as_deref()
                .is_some_and(|t| self.verifier.is_running(t));
            if needs_person(&d) && !verifying {
                break (step.status, false);
            }
            if started.elapsed() > s.timeout {
                let status = step.status;
                self.plans.cancel(&plan_id).expect("cancel after timeout");
                break (status, true);
            }
            std::thread::sleep(POLL);
        };
        Outcome {
            plan_id,
            step_status: status,
            timed_out,
            runner_seconds: started.elapsed().as_secs_f64(),
            approvals_answered: answered,
        }
    }
}

/// The step waits for a person: a headless run ends here.
fn needs_person(d: &PlanDetail) -> bool {
    d.plan.status != PlanStatus::Active
        || d.steps.iter().all(|s| {
            matches!(
                s.status,
                StepStatus::AwaitingMerge
                    | StepStatus::NeedsYou
                    | StepStatus::WithYou
                    | StepStatus::Conflict
                    | StepStatus::Merged
                    | StepStatus::Skipped
                    | StepStatus::Cancelled
            )
        })
}

#[test]
#[ignore = "benchmark runner: use benchmark/run.sh"]
fn benchmark() {
    let Some(s) = settings() else {
        eprintln!("AAOP_BENCH_PROVIDER is not set: nothing to run (see docs/benchmark.md)");
        return;
    };
    let tasks = load_tasks(&s);
    assert!(!tasks.is_empty(), "no tasks in {}", s.tasks_dir.display());
    let exe = provider_executable(s.mode);
    let h = harness(&s.run_dir, &exe);
    let mut results = Vec::new();
    for task in &tasks {
        eprintln!("benchmark: {} ...", task.id);
        let o = h.run_task(&s, task);
        eprintln!(
            "benchmark: {} -> {} in {:.1}s{}",
            task.id,
            o.step_status.as_str(),
            o.runner_seconds,
            if o.timed_out { " (timed out)" } else { "" }
        );
        results.push(json!({
            "task": task.id,
            "title": task.str("title"),
            "fake_only": task.spec["fake_only"] == json!(true),
            "plan_id": o.plan_id,
            "final_step_status": o.step_status.as_str(),
            "timed_out": o.timed_out,
            "runner_seconds": o.runner_seconds,
            "approvals_answered_by_runner": o.approvals_answered,
        }));
    }
    let manifest = json!({
        "schema_version": 1,
        "provider": if s.mode == Mode::Fake { "fake" } else { "claude" },
        "provider_executable": exe.to_string_lossy(),
        "approval_policy": if s.approvals == UserChoice::Allow { "allow" } else { "deny" },
        "max_auto_retries": s.retries,
        "review_enabled": s.review,
        "task_timeout_seconds": s.timeout.as_secs(),
        "database": s.run_dir.join("d").join("aaop.db").to_string_lossy(),
        "tasks": results,
    });
    std::fs::write(
        s.run_dir.join("manifest.json"),
        serde_json::to_string_pretty(&manifest).expect("manifest json"),
    )
    .expect("write manifest");
}
