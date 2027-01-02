//! Ordering invariants of plan orchestration (ADR-022, ADR-024, ADR-028, ADR-031), checked at
//! every sample while a plan runs, not only at the end:
//!
//! 1. A step gets an agent session only once every step it depends on is merged (or skipped),
//!    across milestones, after a reopening and for the fix step of "Request changes".
//! 2. A step never has two live sessions, and without retries or a reviewer it gets exactly one,
//!    even when `reconcile` is called from several threads at once.
//! 3. A new step starts only while fewer than `max_parallel` steps are live.
//! 4. After `cancel` returns nothing new starts and the running agents are stopped.
//! 5. A paused plan starts nothing new; resuming carries on.
//!
//! A sampler thread reads the plan's steps, dependencies and sessions in one database call
//! every few milliseconds (an atomic snapshot: the connection is behind one mutex).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use aaop_desktop_lib::application::plans::{PlanDetail, PlanService};
use aaop_desktop_lib::application::projects as project_service;
use aaop_desktop_lib::application::sessions::{EventSink, Supervisor};
use aaop_desktop_lib::application::verification::VerificationService;
use aaop_desktop_lib::domain::entities::{AgentEvent, VerificationCommandInput};
use aaop_desktop_lib::domain::plan::{
    MilestoneOutline, NewPlan, PlanOutline, PlanSettings, PlanStatus, StepOutline, StepStatus,
};
use aaop_desktop_lib::domain::session::{AgentSession, Provider};
use aaop_desktop_lib::domain::task::{Task, TaskStatus};
use aaop_desktop_lib::infrastructure::database::{self, Db, providers, tasks, verification};
use aaop_desktop_lib::providers::adapter_for;

const FAKE: &str = env!("CARGO_BIN_EXE_aaop-fake-provider");
const TIMEOUT: Duration = Duration::from_secs(25);
const SAMPLE_EVERY: Duration = Duration::from_millis(3);

// ---------------------------------------------------------------------------------------------
// Fixture (copied from tests/plans.rs so this file stands alone)

struct Quiet;
impl EventSink for Quiet {
    fn session_updated(&self, _: &AgentSession) {}
    fn agent_event(&self, _: &AgentEvent) {}
    fn task_updated(&self, _: &Task) {}
}

struct Env {
    _dir: tempfile::TempDir,
    db: Db,
    verifier: Arc<VerificationService>,
    plans: Arc<PlanService>,
    project_id: String,
    repo: PathBuf,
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

fn setup() -> Env {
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
    db.with(|conn| {
        verification::save_command(
            conn,
            &project_id,
            &VerificationCommandInput {
                id: None,
                name: "check".into(),
                executable: "true".into(),
                args: Vec::new(),
                relative_cwd: ".".into(),
                timeout_seconds: 30,
                required: true,
                run_at: Default::default(),
            },
        )
    })
    .expect("preset");
    let data = dir.path().join("data");
    let sup = Supervisor::new(db.clone(), Arc::new(Quiet), &data);
    let verifier = VerificationService::new(db.clone(), Arc::new(Quiet), &data);
    sup.set_verifier(verifier.clone());
    let plans = PlanService::new(db.clone(), Arc::clone(&sup), Arc::new(Quiet), &data);
    plans.set_verifier(verifier.clone());
    Env {
        _dir: dir,
        db,
        verifier,
        plans,
        project_id,
        repo,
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

/// No reviewer and no retries, so every step gets exactly one agent session.
fn settings(parallel: i64, auto_merge: bool, final_review: bool) -> PlanSettings {
    PlanSettings {
        max_parallel: parallel,
        max_auto_retries: 0,
        review_enabled: false,
        auto_accept_unchecked: true,
        auto_merge,
        final_review,
    }
}

impl Env {
    fn plan(&self, settings: &PlanSettings) -> String {
        let id = self
            .plans
            .create(NewPlan {
                project_id: self.project_id.clone(),
                title: "Build it".into(),
                documents: vec![self.repo.join("DESIGN.md").to_string_lossy().into_owned()],
                brief: String::new(),
                provider: Provider::ClaudeCode,
                max_parallel: settings.max_parallel,
                max_auto_retries: settings.max_auto_retries,
                review_enabled: settings.review_enabled,
                auto_accept_unchecked: settings.auto_accept_unchecked,
                auto_merge: settings.auto_merge,
                final_review: settings.final_review,
            })
            .expect("plan")
            .id;
        // `create` may not take every setting; make sure they hold.
        self.plans.update_settings(&id, settings).expect("settings");
        id
    }

    fn detail(&self, id: &str) -> PlanDetail {
        self.plans.detail(id).expect("detail")
    }

    fn step_id(&self, id: &str, key: &str) -> String {
        self.detail(id)
            .steps
            .into_iter()
            .find(|s| s.key == key)
            .expect("step")
            .id
    }

    fn task(&self, plan: &str, key: &str) -> Task {
        let task_id = self
            .detail(plan)
            .steps
            .into_iter()
            .find(|s| s.key == key)
            .and_then(|s| s.task_id)
            .expect("task");
        self.db.with(|c| tasks::get(c, &task_id)).expect("task")
    }

    fn verifying(&self, d: &PlanDetail) -> bool {
        d.steps
            .iter()
            .filter_map(|s| s.task_id.as_deref())
            .any(|t| self.verifier.is_running(t))
    }

    /// Runs the orchestrator until `done` holds; `act` plays the user at every turn.
    fn drive(
        &self,
        plan: &str,
        what: &str,
        done: impl Fn(&PlanDetail) -> bool,
        mut act: impl FnMut(&Env, &PlanDetail),
    ) -> PlanDetail {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            self.plans.reconcile(plan).expect("reconcile");
            let d = self.detail(plan);
            if done(&d) && !self.verifying(&d) {
                return d;
            }
            act(self, &d);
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
            std::thread::sleep(Duration::from_millis(30));
        }
    }

    fn until(&self, plan: &str, what: &str, done: impl Fn(&PlanDetail) -> bool) -> PlanDetail {
        self.drive(plan, what, done, |_, _| {})
    }
}

/// The user's part: merge every step that waits for it.
fn merge_ready(env: &Env, d: &PlanDetail) {
    for s in d
        .steps
        .iter()
        .filter(|s| s.status == StepStatus::AwaitingMerge)
    {
        env.plans.merge_step(&s.id).expect("merge");
    }
}

fn statuses(d: &PlanDetail, keys: &[&str], want: StepStatus) -> bool {
    keys.iter()
        .all(|k| d.steps.iter().any(|s| &s.key == k && s.status == want))
}

// ---------------------------------------------------------------------------------------------
// Sampling

#[derive(Debug, Clone)]
struct Session {
    key: String,
    id: String,
    status: String,
    role: String,
}

impl Session {
    fn live(&self) -> bool {
        !matches!(self.status.as_str(), "completed" | "failed" | "interrupted")
    }
}

#[derive(Debug, Clone)]
struct Snap {
    at: Duration,
    plan_status: String,
    max_parallel: i64,
    /// key → status
    steps: BTreeMap<String, String>,
    /// key → the keys it depends on
    deps: BTreeMap<String, Vec<String>>,
    /// Sessions linked to a step's task (the reviewer, if any, included).
    sessions: Vec<Session>,
}

impl Snap {
    fn live_keys(&self) -> BTreeSet<&str> {
        self.sessions
            .iter()
            .filter(|s| s.live())
            .map(|s| s.key.as_str())
            .collect()
    }

    fn session_ids(&self) -> BTreeSet<&str> {
        self.sessions.iter().map(|s| s.id.as_str()).collect()
    }

    fn describe(&self) -> String {
        format!(
            "at {:?}: plan {} (max {}), steps {:?}, sessions {:?}",
            self.at,
            self.plan_status,
            self.max_parallel,
            self.steps,
            self.sessions
                .iter()
                .map(|s| format!("{}:{}:{}", s.key, s.role, s.status))
                .collect::<Vec<_>>()
        )
    }
}

fn snapshot(db: &Db, plan: &str, started: Instant) -> Snap {
    db.with(|c| {
        let (plan_status, max_parallel) = c.query_row(
            "SELECT status, max_parallel FROM plans WHERE id = ?1",
            [plan],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
        )?;
        let mut stmt = c.prepare("SELECT key, status FROM plan_steps WHERE plan_id = ?1")?;
        let steps = stmt
            .query_map([plan], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            })?
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        let mut stmt = c.prepare(
            "SELECT s.key, d.key FROM plan_step_deps x
               JOIN plan_steps s ON s.id = x.step_id
               JOIN plan_steps d ON d.id = x.depends_on_step_id
              WHERE s.plan_id = ?1",
        )?;
        let mut deps: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for row in stmt.query_map([plan], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })? {
            let (k, d) = row?;
            deps.entry(k).or_default().push(d);
        }
        let mut stmt = c.prepare(
            "SELECT p.key, a.id, a.status, ts.role FROM plan_steps p
               JOIN task_sessions ts ON ts.task_id = p.task_id
               JOIN agent_sessions a ON a.id = ts.session_id
              WHERE p.plan_id = ?1",
        )?;
        let sessions = stmt
            .query_map([plan], |r| {
                Ok(Session {
                    key: r.get(0)?,
                    id: r.get(1)?,
                    status: r.get(2)?,
                    role: r.get(3)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Snap {
            at: started.elapsed(),
            plan_status,
            max_parallel,
            steps,
            deps,
            sessions,
        })
    })
    .expect("snapshot")
}

struct Sampler {
    stop: Arc<AtomicBool>,
    handle: JoinHandle<Vec<Snap>>,
}

fn sample(env: &Env, plan: &str) -> Sampler {
    let stop = Arc::new(AtomicBool::new(false));
    let db = env.db.clone();
    let plan = plan.to_owned();
    let flag = Arc::clone(&stop);
    let handle = std::thread::spawn(move || {
        let started = Instant::now();
        let mut snaps = Vec::new();
        while !flag.load(Ordering::SeqCst) {
            snaps.push(snapshot(&db, &plan, started));
            std::thread::sleep(SAMPLE_EVERY);
        }
        snaps.push(snapshot(&db, &plan, started));
        snaps
    });
    Sampler { stop, handle }
}

impl Sampler {
    fn finish(self) -> Vec<Snap> {
        self.stop.store(true, Ordering::SeqCst);
        let snaps = self.handle.join().expect("sampler");
        assert!(snaps.len() > 20, "too few samples: {}", snaps.len());
        snaps
    }
}

/// Invariant 1: a step with a session has every dependency merged (or skipped), and is no
/// longer pending.
fn assert_dependencies_first(snaps: &[Snap]) {
    for snap in snaps {
        for key in snap.sessions.iter().map(|s| &s.key) {
            let own = snap.steps.get(key).map(String::as_str);
            assert_ne!(
                own,
                Some("pending"),
                "{key} has a session while pending; {}",
                snap.describe()
            );
            for dep in snap.deps.get(key).into_iter().flatten() {
                let status = snap.steps.get(dep).map(String::as_str);
                assert!(
                    matches!(status, Some("merged" | "skipped")),
                    "{key} has a session while its dependency {dep} is {status:?}; {}",
                    snap.describe()
                );
            }
        }
    }
}

/// Invariant 2: never two live sessions for one step, and never more than `most` sessions for
/// one step over the whole run.
fn assert_no_duplicates(snaps: &[Snap], most: usize) {
    let mut ever: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for snap in snaps {
        let mut live: BTreeMap<&str, usize> = BTreeMap::new();
        for s in snap.sessions.iter().filter(|s| s.live()) {
            *live.entry(s.key.as_str()).or_default() += 1;
        }
        for (key, n) in live {
            assert!(n <= 1, "{key} has {n} live sessions; {}", snap.describe());
        }
        for s in &snap.sessions {
            ever.entry(s.key.clone()).or_default().insert(s.id.clone());
        }
    }
    for (key, ids) in ever {
        assert!(
            ids.len() <= most,
            "{key} got {} sessions: {ids:?}",
            ids.len()
        );
    }
}

/// Invariant 3: at most `max_parallel` steps are live or occupy a slot; a session that appears
/// in a sample is only allowed while that holds (this also covers a lowered setting, when the
/// running steps may briefly exceed the new limit but nothing new starts).
fn assert_parallel(snaps: &[Snap], strict: bool) -> usize {
    assert_parallel_after(snaps, strict, &BTreeSet::new())
}

/// Like `assert_parallel`; the sessions in `known` started earlier and are not new.
fn assert_parallel_after(snaps: &[Snap], strict: bool, known: &BTreeSet<String>) -> usize {
    let mut peak = 0;
    let mut seen: BTreeSet<String> = known.clone();
    for snap in snaps {
        let live = snap.live_keys().len();
        let slots = snap
            .steps
            .values()
            .filter(|s| matches!(s.as_str(), "running" | "reviewing"))
            .count();
        peak = peak.max(live);
        let new: Vec<&str> = snap
            .session_ids()
            .into_iter()
            .filter(|id| !seen.contains(*id))
            .collect();
        if !new.is_empty() {
            assert!(
                live as i64 <= snap.max_parallel,
                "a session started while {live} steps were live (max {}); {}",
                snap.max_parallel,
                snap.describe()
            );
        }
        if strict {
            assert!(
                live as i64 <= snap.max_parallel && slots as i64 <= snap.max_parallel,
                "{live} live / {slots} running steps over max {}; {}",
                snap.max_parallel,
                snap.describe()
            );
        }
        seen.extend(new.into_iter().map(str::to_owned));
    }
    peak
}

fn assert_all(snaps: &[Snap]) {
    assert_dependencies_first(snaps);
    assert_no_duplicates(snaps, 1);
    assert_parallel(snaps, true);
}

/// Calls `reconcile` (and `reconcile_all`) from `n` threads until stopped.
struct Hammer {
    stop: Arc<AtomicBool>,
    handles: Vec<JoinHandle<usize>>,
}

fn hammer(env: &Env, plan: &str, n: usize) -> Hammer {
    let stop = Arc::new(AtomicBool::new(false));
    let handles = (0..n)
        .map(|i| {
            let plans = Arc::clone(&env.plans);
            let plan = plan.to_owned();
            let stop = Arc::clone(&stop);
            std::thread::spawn(move || {
                let mut calls = 0;
                while !stop.load(Ordering::SeqCst) {
                    let result = if i % 3 == 0 {
                        plans.reconcile_all()
                    } else {
                        plans.reconcile(&plan)
                    };
                    result.expect("concurrent reconcile");
                    calls += 1;
                    std::thread::sleep(Duration::from_millis(1));
                }
                calls
            })
        })
        .collect();
    Hammer { stop, handles }
}

impl Hammer {
    fn finish(self) -> usize {
        self.stop.store(true, Ordering::SeqCst);
        self.handles
            .into_iter()
            .map(|h| h.join().expect("reconcile thread"))
            .sum()
    }
}

// ---------------------------------------------------------------------------------------------
// Invariant 1: dependencies first

#[test]
fn dependencies_across_milestones_are_merged_before_a_step_starts() {
    let env = setup();
    let id = env.plan(&settings(3, true, false));
    let o = outline(vec![
        (
            "M1",
            vec![
                step("a", "scenario=ok write=a.txt hold=400", &[]),
                step("b", "scenario=ok write=b.txt hold=100", &["a"]),
                step("x", "scenario=ok write=x.txt hold=600", &[]),
            ],
        ),
        (
            "M2",
            vec![
                step("c", "scenario=ok write=c.txt hold=300", &["a"]),
                step("d", "scenario=ok write=d.txt", &["b", "c"]),
                step("e", "scenario=ok write=e.txt", &["x"]),
            ],
        ),
        (
            "M3",
            vec![step("f", "scenario=ok write=f.txt", &["d", "e"])],
        ),
    ]);
    let saved = env.plans.save_outline(&id, &o).expect("save");
    assert!(saved.problems.is_empty(), "{:?}", saved.problems);
    let sampler = sample(&env, &id);
    env.plans.approve(&id).expect("approve");
    let d = env.until(&id, "plan done", |d| d.plan.status == PlanStatus::Done);
    let snaps = sampler.finish();
    assert!(statuses(
        &d,
        &["a", "b", "x", "c", "d", "e", "f"],
        StepStatus::Merged
    ));
    assert_all(&snaps);
    // M2 starts only after M1 is approved: no M2 session while any M1 step was unmerged.
    for snap in &snaps {
        let m1_open = ["a", "b", "x"]
            .iter()
            .any(|k| snap.steps.get(*k).map(String::as_str) != Some("merged"));
        if m1_open {
            assert!(
                !snap
                    .sessions
                    .iter()
                    .any(|s| ["c", "d", "e", "f"].contains(&s.key.as_str())),
                "a later milestone started early; {}",
                snap.describe()
            );
        }
    }
}

#[test]
fn with_the_user_merging_a_dependent_waits_for_the_merge_not_for_the_checks() {
    let env = setup();
    let id = env.plan(&settings(2, false, true));
    let o = outline(vec![(
        "M1",
        vec![
            step("a", "scenario=ok write=a.txt", &[]),
            step("b", "scenario=ok write=b.txt", &["a"]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    let sampler = sample(&env, &id);
    env.plans.approve(&id).expect("approve");
    env.until(&id, "a checked", |d| {
        statuses(d, &["a"], StepStatus::AwaitingMerge)
    });
    // a passed its checks but is not merged: b does not start however often AAOP looks.
    for _ in 0..40 {
        env.plans.reconcile(&id).expect("reconcile");
    }
    assert!(statuses(&env.detail(&id), &["b"], StepStatus::Pending));
    env.plans
        .merge_step(&env.step_id(&id, "a"))
        .expect("merge a");
    env.drive(
        &id,
        "milestone review",
        |d| d.plan.status == PlanStatus::MilestoneReview,
        merge_ready,
    );
    let snaps = sampler.finish();
    assert_all(&snaps);
}

#[test]
fn a_dependent_of_a_step_that_needs_you_never_starts_until_it_is_skipped() {
    let env = setup();
    let id = env.plan(&settings(2, true, true));
    let o = outline(vec![(
        "M1",
        vec![
            step("a", "scenario=error_result", &[]),
            step("b", "scenario=ok write=b.txt", &["a"]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    let sampler = sample(&env, &id);
    env.plans.approve(&id).expect("approve");
    env.until(&id, "a needs you", |d| {
        statuses(d, &["a"], StepStatus::NeedsYou)
    });
    let h = hammer(&env, &id, 4);
    let deadline = Instant::now() + Duration::from_millis(800);
    while Instant::now() < deadline {
        env.plans.reconcile(&id).expect("reconcile");
        assert!(statuses(&env.detail(&id), &["b"], StepStatus::Pending));
        std::thread::sleep(Duration::from_millis(10));
    }
    h.finish();
    // Skipping counts as settled for its dependents (StepStatus::satisfies_dependency).
    env.plans.skip_step(&env.step_id(&id, "a")).expect("skip a");
    env.until(&id, "milestone review", |d| {
        d.plan.status == PlanStatus::MilestoneReview
    });
    let snaps = sampler.finish();
    assert_all(&snaps);
    assert!(
        snaps
            .iter()
            .any(|s| s.sessions.iter().any(|x| x.key == "b"))
    );
}

#[test]
fn an_outline_with_a_dependency_on_a_later_milestone_cannot_start() {
    let env = setup();
    let id = env.plan(&settings(2, true, true));
    let o = outline(vec![
        ("M1", vec![step("a", "scenario=ok", &["b"])]),
        ("M2", vec![step("b", "scenario=ok", &[])]),
    ]);
    let d = env.plans.save_outline(&id, &o).expect("saved anyway");
    assert!(!d.problems.is_empty());
    assert!(env.plans.approve(&id).is_err());
    let d = env.detail(&id);
    assert_eq!(d.plan.status, PlanStatus::Draft);
    assert!(d.steps.iter().all(|s| s.task_id.is_none()));
}

/// Reproduces the defect: `plans::replace_outline` skips a dependency whose key it does not
/// find, so the stored outline has no `UnknownDependency` problem (the UI expects one) and the
/// step starts at once, in parallel with what it was meant to wait for. The same happens when a
/// step others depend on is removed or renamed in the draft.
#[test]
#[ignore = "defect: an unknown/removed dependency key is silently dropped on save, so the step starts without waiting"]
fn an_outline_with_an_unknown_dependency_cannot_start() {
    let env = setup();
    let id = env.plan(&settings(2, true, true));
    let o = outline(vec![(
        "M1",
        vec![
            step("a", "scenario=ok hold=300", &[]),
            step("b", "scenario=ok", &["a", "typo"]),
        ],
    )]);
    let d = env.plans.save_outline(&id, &o).expect("saved anyway");
    let b = d.steps.iter().find(|s| s.key == "b").expect("b");
    assert_eq!(
        b.depends_on,
        ["a", "typo"],
        "the dependency is kept so the draft can show it"
    );
    assert!(!d.problems.is_empty(), "the draft reports the unknown key");
    assert!(env.plans.approve(&id).is_err());
}

#[test]
fn after_reopening_new_steps_wait_for_old_and_new_dependencies() {
    let env = setup();
    let id = env.plan(&settings(2, true, false));
    let o = outline(vec![
        ("M1 Base", vec![step("a", "scenario=ok write=a.txt", &[])]),
        (
            "M2 More",
            vec![step("b", "scenario=ok write=b.txt", &["a"])],
        ),
    ]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    let done = env.until(&id, "plan done", |d| d.plan.status == PlanStatus::Done);
    let worktree = PathBuf::from(done.plan.worktree_path.clone().expect("worktree"));
    let proposal = outline(vec![
        (
            "M3 Fix",
            vec![
                step("c", "scenario=ok write=c.txt hold=300", &["a"]),
                step("d", "scenario=ok write=d.txt", &["c", "b"]),
                step("g", "scenario=ok write=g.txt hold=200", &[]),
            ],
        ),
        (
            "M4 Export",
            vec![step("e", "scenario=ok write=e.txt", &["d", "g"])],
        ),
    ]);
    std::fs::write(
        worktree.join("aaop-plan.json"),
        serde_json::to_string(&proposal).expect("json"),
    )
    .expect("plan file");
    env.plans
        .reopen(&id, "scenario=plan Add an export.")
        .expect("reopen");
    let d = env.until(&id, "the new draft", |d| d.plan.status == PlanStatus::Draft);
    assert!(d.problems.is_empty(), "{:?}", d.problems);
    std::fs::remove_file(worktree.join("aaop-plan.json")).expect("remove fixture");

    let sampler = sample(&env, &id);
    env.plans.approve(&id).expect("approve round 1");
    let d = env.until(&id, "plan done again", |d| {
        d.plan.status == PlanStatus::Done
    });
    let snaps = sampler.finish();
    assert!(statuses(&d, &["c", "d", "g", "e"], StepStatus::Merged));
    assert_all(&snaps);
    // The finished steps were not started again.
    for snap in &snaps {
        assert!(
            !snap
                .sessions
                .iter()
                .any(|s| (s.key == "a" || s.key == "b") && s.live()),
            "a finished step runs again; {}",
            snap.describe()
        );
    }
}

#[test]
fn the_fix_step_of_requested_changes_runs_after_the_milestone_and_before_the_next() {
    let env = setup();
    let id = env.plan(&settings(2, false, true));
    let o = outline(vec![
        (
            "M1",
            vec![
                step("a", "scenario=ok write=a.txt", &[]),
                step("b", "scenario=ok write=b.txt", &[]),
            ],
        ),
        ("M2", vec![step("c", "scenario=ok write=c.txt", &["a"])]),
    ]);
    env.plans.save_outline(&id, &o).expect("save");
    let sampler = sample(&env, &id);
    env.plans.approve(&id).expect("approve");
    env.drive(
        &id,
        "M1 review",
        |d| d.plan.status == PlanStatus::MilestoneReview,
        merge_ready,
    );
    let d = env
        .plans
        .request_changes(&id, "Wrong date scenario=ok write=fix.txt hold=300")
        .expect("request");
    let fix = d
        .steps
        .iter()
        .find(|s| s.key == "m1-fix-1")
        .expect("fix step");
    let mut deps = fix.depends_on.clone();
    deps.sort();
    assert_eq!(deps, ["a", "b"]);
    env.drive(
        &id,
        "M1 review again",
        |d| {
            d.plan.status == PlanStatus::MilestoneReview
                && statuses(d, &["m1-fix-1"], StepStatus::Merged)
        },
        merge_ready,
    );
    // A second round: the new fix step depends on the first one as well.
    let d = env
        .plans
        .request_changes(&id, "Still wrong scenario=ok write=fix2.txt")
        .expect("request again");
    let fix2 = d
        .steps
        .iter()
        .find(|s| s.key == "m1-fix-2")
        .expect("second fix");
    assert!(fix2.depends_on.contains(&"m1-fix-1".to_owned()));
    env.drive(
        &id,
        "M1 review a third time",
        |d| {
            d.plan.status == PlanStatus::MilestoneReview
                && statuses(d, &["m1-fix-2"], StepStatus::Merged)
        },
        merge_ready,
    );
    env.plans.approve_milestone(&id).expect("approve M1");
    env.drive(
        &id,
        "final review",
        |d| d.plan.status == PlanStatus::MilestoneReview && statuses(d, &["c"], StepStatus::Merged),
        merge_ready,
    );
    let snaps = sampler.finish();
    assert_all(&snaps);
    for snap in &snaps {
        let fixes_open = ["m1-fix-1", "m1-fix-2"]
            .iter()
            .any(|k| snap.steps.get(*k).is_some_and(|s| s != "merged"));
        assert!(
            !(fixes_open && snap.sessions.iter().any(|s| s.key == "c")),
            "M2 started before the fix steps were merged; {}",
            snap.describe()
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Invariants 2 and 3: no duplicate launch, max_parallel

#[test]
fn concurrent_reconciles_launch_each_step_once_and_respect_max_parallel() {
    let env = setup();
    let id = env.plan(&settings(3, true, false));
    let wide: Vec<StepOutline> = (0..8)
        .map(|i| step(&format!("w{i}"), "scenario=ok hold=700", &[]))
        .collect();
    let keys: Vec<String> = (0..8).map(|i| format!("w{i}")).collect();
    let key_refs: Vec<&str> = keys.iter().map(String::as_str).collect();
    let o = outline(vec![
        ("M1", wide),
        (
            "M2",
            vec![
                step("y", "scenario=ok hold=200", &key_refs),
                step("z", "scenario=ok hold=200", &["w0"]),
            ],
        ),
    ]);
    env.plans.save_outline(&id, &o).expect("save");
    let sampler = sample(&env, &id);
    let h = hammer(&env, &id, 8);
    env.plans.approve(&id).expect("approve");
    let d = env.until(&id, "plan done", |d| d.plan.status == PlanStatus::Done);
    let calls = h.finish();
    let snaps = sampler.finish();
    assert!(calls > 50, "the threads reconciled only {calls} times");
    assert!(statuses(&d, &key_refs, StepStatus::Merged));
    assert_dependencies_first(&snaps);
    assert_no_duplicates(&snaps, 1);
    let peak = assert_parallel(&snaps, true);
    assert_eq!(peak, 3, "the test should fill every slot");
    let last = snaps.last().expect("snap");
    assert_eq!(
        last.sessions.len(),
        10,
        "one session per step: {:?}",
        last.sessions
    );
}

#[test]
fn approving_twice_at_once_starts_each_step_once() {
    let env = setup();
    let id = env.plan(&settings(4, false, true));
    let o = outline(vec![(
        "M1",
        (0..4)
            .map(|i| step(&format!("s{i}"), "scenario=ok hold=300", &[]))
            .collect(),
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    let sampler = sample(&env, &id);
    let results: Vec<bool> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| scope.spawn(|| env.plans.approve(&id).is_ok()))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("approve"))
            .collect()
    });
    assert_eq!(
        results.iter().filter(|ok| **ok).count(),
        1,
        "exactly one approval wins: {results:?}"
    );
    env.until(&id, "all checked", |d| {
        statuses(d, &["s0", "s1", "s2", "s3"], StepStatus::AwaitingMerge)
    });
    let snaps = sampler.finish();
    assert_all(&snaps);
    assert_eq!(snaps.last().expect("snap").sessions.len(), 4);
}

#[test]
fn approving_a_milestone_twice_at_once_starts_the_next_one_once() {
    let env = setup();
    let id = env.plan(&settings(2, false, true));
    let o = outline(vec![
        ("M1", vec![step("a", "scenario=ok write=a.txt", &[])]),
        (
            "M2",
            vec![
                step("b", "scenario=ok hold=300", &["a"]),
                step("c", "scenario=ok hold=300", &["a"]),
            ],
        ),
    ]);
    env.plans.save_outline(&id, &o).expect("save");
    let sampler = sample(&env, &id);
    env.plans.approve(&id).expect("approve");
    env.drive(
        &id,
        "M1 review",
        |d| d.plan.status == PlanStatus::MilestoneReview,
        merge_ready,
    );
    let h = hammer(&env, &id, 3);
    let results: Vec<bool> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..3)
            .map(|_| scope.spawn(|| env.plans.approve_milestone(&id).is_ok()))
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("approve"))
            .collect()
    });
    assert_eq!(
        results.iter().filter(|ok| **ok).count(),
        1,
        "one approval opens M2, the others find no milestone waiting: {results:?}"
    );
    env.until(&id, "M2 checked", |d| {
        statuses(d, &["b", "c"], StepStatus::AwaitingMerge)
    });
    h.finish();
    let snaps = sampler.finish();
    assert_all(&snaps);
    assert_eq!(
        env.detail(&id)
            .milestones
            .iter()
            .filter(|m| m.approved_at.is_some())
            .count(),
        1,
        "M2 is not approved by a racing second call"
    );
}

#[test]
fn lowering_max_parallel_starts_nothing_until_the_running_steps_drop_below_it() {
    let env = setup();
    let id = env.plan(&settings(3, false, true));
    let o = outline(vec![(
        "M1",
        (0..6)
            .map(|i| step(&format!("s{i}"), "scenario=ok hold=600", &[]))
            .collect(),
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    let sampler = sample(&env, &id);
    let d = env.plans.approve(&id).expect("approve");
    assert_eq!(
        d.steps
            .iter()
            .filter(|s| s.status == StepStatus::Running)
            .count(),
        3
    );
    // The sampler may not have seen the three launches yet: they happened before the change.
    let before: BTreeSet<String> = snapshot(&env.db, &id, Instant::now())
        .sessions
        .into_iter()
        .map(|s| s.id)
        .collect();
    assert_eq!(before.len(), 3);
    env.plans
        .update_settings(&id, &settings(1, false, true))
        .expect("lower");
    let keys: Vec<String> = (0..6).map(|i| format!("s{i}")).collect();
    let key_refs: Vec<&str> = keys.iter().map(String::as_str).collect();
    env.drive(
        &id,
        "all merged",
        |d| statuses(d, &key_refs, StepStatus::Merged),
        merge_ready,
    );
    let snaps = sampler.finish();
    assert_dependencies_first(&snaps);
    assert_no_duplicates(&snaps, 1);
    // Not strict: the three already running may exceed the new limit of one.
    assert_parallel_after(&snaps, false, &before);
    // Once the limit of one holds, it keeps holding.
    let first_ok = snaps
        .iter()
        .position(|s| {
            s.max_parallel == 1
                && s.live_keys().len() <= 1
                && s.steps
                    .values()
                    .filter(|v| matches!(v.as_str(), "running" | "reviewing"))
                    .count()
                    <= 1
        })
        .expect("the limit is reached");
    assert_parallel(&snaps[first_ok..], true);
}

// ---------------------------------------------------------------------------------------------
// Invariant 4: cancel

#[test]
fn cancelling_while_steps_run_stops_them_and_nothing_starts_afterwards() {
    let env = setup();
    let id = env.plan(&settings(2, true, true));
    let o = outline(vec![(
        "M1",
        vec![
            step("a", "scenario=hang", &[]),
            step("b", "scenario=hang", &[]),
            step("c", "scenario=ok", &[]),
            step("d", "scenario=ok", &["a"]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    let sampler = sample(&env, &id);
    env.plans.approve(&id).expect("approve");
    // Both agents are really running (a process to stop), with reconciles racing the cancel.
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let snap = snapshot(&env.db, &id, Instant::now());
        if snap
            .sessions
            .iter()
            .filter(|s| s.status == "running")
            .count()
            == 2
        {
            break;
        }
        assert!(Instant::now() < deadline, "{}", snap.describe());
        std::thread::sleep(Duration::from_millis(20));
    }
    let h = hammer(&env, &id, 4);
    let d = env.plans.cancel(&id).expect("cancel");
    let at_cancel: BTreeSet<String> = snapshot(&env.db, &id, Instant::now())
        .sessions
        .iter()
        .map(|s| s.id.clone())
        .collect();
    assert_eq!(d.plan.status, PlanStatus::Cancelled);
    assert!(d.steps.iter().all(|s| s.status == StepStatus::Cancelled));
    assert_eq!(at_cancel.len(), 2);
    // Keep reconciling for a while: nothing restarts.
    for _ in 0..100 {
        env.plans.reconcile(&id).expect("reconcile");
        env.plans.reconcile_all().expect("reconcile all");
    }
    // The agents are stopped.
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let snap = snapshot(&env.db, &id, Instant::now());
        if snap.sessions.iter().all(|s| !s.live()) {
            break;
        }
        assert!(Instant::now() < deadline, "{}", snap.describe());
        std::thread::sleep(Duration::from_millis(30));
    }
    for _ in 0..50 {
        env.plans.reconcile(&id).expect("reconcile");
    }
    h.finish();
    let snaps = sampler.finish();
    assert_all(&snaps);
    let cancelled_at = snaps
        .iter()
        .position(|s| s.plan_status == "cancelled")
        .expect("cancelled sample");
    for snap in &snaps[cancelled_at..] {
        let ids: BTreeSet<String> = snap.sessions.iter().map(|s| s.id.clone()).collect();
        assert!(
            ids.is_subset(&at_cancel),
            "a session started after the cancel; {}",
            snap.describe()
        );
        assert!(
            snap.steps.values().all(|s| s == "cancelled"),
            "a step left cancelled; {}",
            snap.describe()
        );
    }
    for key in ["a", "b", "c", "d"] {
        assert_eq!(env.task(&id, key).status, TaskStatus::Cancelled, "{key}");
    }
}

// ---------------------------------------------------------------------------------------------
// Invariant 5: pause

#[test]
fn a_paused_plan_starts_nothing_even_when_a_dependency_is_merged_then_resumes() {
    let env = setup();
    let id = env.plan(&settings(2, false, true));
    let o = outline(vec![(
        "M1",
        vec![
            step("a", "scenario=ok write=a.txt", &[]),
            step("b", "scenario=ok write=b.txt", &["a"]),
            step("c", "scenario=ok write=c.txt", &["a"]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    let sampler = sample(&env, &id);
    env.plans.approve(&id).expect("approve");
    env.until(&id, "a checked", |d| {
        statuses(d, &["a"], StepStatus::AwaitingMerge)
    });
    let paused = env.plans.pause(&id, true).expect("pause");
    assert_eq!(paused.plan.status, PlanStatus::Paused);
    let h = hammer(&env, &id, 3);
    env.plans
        .merge_step(&env.step_id(&id, "a"))
        .expect("merge a");
    let deadline = Instant::now() + Duration::from_millis(800);
    while Instant::now() < deadline {
        env.plans.reconcile(&id).expect("reconcile");
        assert!(statuses(&env.detail(&id), &["b", "c"], StepStatus::Pending));
        std::thread::sleep(Duration::from_millis(10));
    }
    h.finish();
    let resumed = env.plans.pause(&id, false).expect("resume");
    assert!(
        statuses(&resumed, &["b", "c"], StepStatus::Running),
        "resuming starts what may start: {:?}",
        resumed.steps.iter().map(|s| s.status).collect::<Vec<_>>()
    );
    env.drive(
        &id,
        "milestone review",
        |d| d.plan.status == PlanStatus::MilestoneReview,
        merge_ready,
    );
    let snaps = sampler.finish();
    assert_all(&snaps);
    for snap in snaps.iter().filter(|s| s.plan_status == "paused") {
        assert!(
            !snap.sessions.iter().any(|s| s.key == "b" || s.key == "c"),
            "a step started while paused; {}",
            snap.describe()
        );
    }
}

#[test]
fn pausing_while_a_step_runs_holds_the_rest_until_resumed() {
    let env = setup();
    let id = env.plan(&settings(1, false, true));
    let o = outline(vec![(
        "M1",
        vec![
            step("a", "scenario=ok hold=500", &[]),
            step("b", "scenario=ok", &[]),
            step("c", "scenario=ok", &[]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    let sampler = sample(&env, &id);
    env.plans.approve(&id).expect("approve");
    env.plans.pause(&id, true).expect("pause");
    let h = hammer(&env, &id, 3);
    env.until(&id, "a waits for the user", |d| {
        statuses(d, &["a"], StepStatus::WithYou)
            && env.task(&id, "a").status == TaskStatus::WaitingForInput
    });
    h.finish();
    assert!(statuses(&env.detail(&id), &["b", "c"], StepStatus::Pending));
    // Resuming: AAOP finishes the turn it started, then the rest follow.
    env.plans.pause(&id, false).expect("resume");
    env.drive(
        &id,
        "milestone review",
        |d| d.plan.status == PlanStatus::MilestoneReview,
        merge_ready,
    );
    let snaps = sampler.finish();
    assert_dependencies_first(&snaps);
    assert_no_duplicates(&snaps, 1);
    // Not strict: see `resuming_keeps_max_parallel_when_aaop_finishes_a_waiting_turn`.
    assert_parallel(&snaps, false);
    for snap in snaps.iter().filter(|s| s.plan_status == "paused") {
        assert!(
            !snap.sessions.iter().any(|s| s.key == "b" || s.key == "c"),
            "a step started while paused; {}",
            snap.describe()
        );
    }
}

/// Reproduces the defect: with `max_parallel` 1, step a's turn ends while the plan is paused
/// (a goes to "with you", which holds no slot). On resume, `reconcile` finishes a's turn for the
/// plan (`sync_step` returns early after `finish_with_note`, leaving a "with you" in that pass),
/// then step 3 counts no busy slot and launches b in the same pass. a then runs its checks as
/// "running" next to b: two running steps with a limit of one. With a reviewer or retries, a
/// second agent would run next to b.
#[test]
#[ignore = "defect: resuming a paused plan can exceed max_parallel (finished with-you turn + new launch in one reconcile)"]
fn resuming_keeps_max_parallel_when_aaop_finishes_a_waiting_turn() {
    let env = setup();
    let id = env.plan(&settings(1, false, true));
    let o = outline(vec![(
        "M1",
        vec![
            step("a", "scenario=ok hold=300", &[]),
            step("b", "scenario=ok hold=300", &[]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    let sampler = sample(&env, &id);
    env.plans.approve(&id).expect("approve");
    env.plans.pause(&id, true).expect("pause");
    env.until(&id, "a waits for the user", |d| {
        statuses(d, &["a"], StepStatus::WithYou)
            && env.task(&id, "a").status == TaskStatus::WaitingForInput
    });
    let resumed = env.plans.pause(&id, false).expect("resume");
    env.drive(
        &id,
        "milestone review",
        |d| d.plan.status == PlanStatus::MilestoneReview,
        merge_ready,
    );
    let snaps = sampler.finish();
    assert!(
        resumed
            .steps
            .iter()
            .filter(|s| s.status.occupies_slot())
            .count()
            <= 1,
        "after resuming: {:?}",
        resumed
            .steps
            .iter()
            .map(|s| (s.key.clone(), s.status))
            .collect::<Vec<_>>()
    );
    assert_parallel(&snaps, true);
}
