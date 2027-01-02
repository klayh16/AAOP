//! Phase 1 / Phase 6 invariants (docs/roadmap/next-phase.md): what AAOP does with malformed,
//! hostile or oversized agent output. Planner, reviewer and interviewer blocks, and the
//! provider event stream itself, with the fake provider only (TDS §17.2).
//!
//! Expectations: a clear error or plan problem, no panic, no hang, nothing approvable while
//! problems remain, no false success, and no merge on an approval of a different artifact.
//! Tests marked `#[ignore = "defect: …"]` fail today and describe a real defect.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aaop_desktop_lib::application::plans::{PlanDetail, PlanService};
use aaop_desktop_lib::application::projects as project_service;
use aaop_desktop_lib::application::review;
use aaop_desktop_lib::application::sessions::{EventSink, LaunchInput, Supervisor};
use aaop_desktop_lib::application::tasks as task_service;
use aaop_desktop_lib::application::verification::VerificationService;
use aaop_desktop_lib::domain::entities::{AgentEvent, VerificationCommandInput};
use aaop_desktop_lib::domain::plan::{NewPlan, PlanStatus, StepStatus};
use aaop_desktop_lib::domain::session::{AgentSession, Provider, SessionStatus};
use aaop_desktop_lib::domain::task::{
    NewTask, PermissionPolicy, Task, TaskContract, TaskPriority, TaskStatus,
};
use aaop_desktop_lib::infrastructure::database::{
    self, Db, providers, sessions, tasks, verification,
};
use aaop_desktop_lib::infrastructure::tailer;
use aaop_desktop_lib::providers::claude_code::ClaudeCodeAdapter;
use aaop_desktop_lib::providers::{ProviderAdapter, adapter_for};
use serde_json::{Value, json};

const FAKE: &str = env!("CARGO_BIN_EXE_aaop-fake-provider");
const TIMEOUT: Duration = Duration::from_secs(25);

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

/// A git project with the fake provider installed; `check` is the required preset, if any.
fn setup(check: &[&str]) -> Env {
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
    let data = dir.path().join("data");
    let sup = Supervisor::new(db.clone(), Arc::new(Quiet), &data);
    let verifier = VerificationService::new(db.clone(), Arc::new(Quiet), &data);
    sup.set_verifier(verifier.clone());
    let plans = PlanService::new(db.clone(), Arc::clone(&sup), Arc::new(Quiet), &data);
    plans.set_verifier(verifier.clone());
    Env {
        _dir: dir,
        db,
        sup,
        verifier,
        plans,
        project_id,
        repo,
    }
}

impl Env {
    fn plan_with(&self, brief: &str, retries: i64, review: bool) -> String {
        self.plans
            .create(NewPlan {
                project_id: self.project_id.clone(),
                title: "Build it".into(),
                documents: vec![self.repo.join("DESIGN.md").to_string_lossy().into_owned()],
                brief: brief.into(),
                provider: Provider::ClaudeCode,
                max_parallel: 1,
                max_auto_retries: retries,
                review_enabled: review,
                auto_accept_unchecked: true,
                auto_merge: false,
                final_review: true,
            })
            .expect("plan")
            .id
    }

    fn detail(&self, id: &str) -> PlanDetail {
        self.plans.detail(id).expect("detail")
    }

    fn worktree(&self, id: &str) -> PathBuf {
        PathBuf::from(self.detail(id).plan.worktree_path.expect("plan worktree"))
    }

    /// Runs the orchestrator until `done` holds.
    fn until(&self, plan: &str, what: &str, done: impl Fn(&PlanDetail) -> bool) -> PlanDetail {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            self.plans.reconcile(plan).expect("reconcile");
            let d = self.detail(plan);
            let verifying = d
                .steps
                .iter()
                .filter_map(|s| s.task_id.as_deref())
                .any(|t| self.verifier.is_running(t));
            if done(&d) && !verifying {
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

    /// Plans whose planning agent reports each body verbatim in its `aaop_plan` block. They
    /// draft at the same time (one worktree each) and are returned once each is a draft again.
    fn drafts_from(&self, bodies: &[String]) -> Vec<(String, PlanDetail)> {
        let ids: Vec<String> = bodies
            .iter()
            .map(|body| {
                let id = self.plan_with("scenario=plan", 0, false);
                std::fs::write(self.worktree(&id).join("aaop-plan.json"), body).expect("fixture");
                self.plans.start_drafting(&id).expect("draft");
                id
            })
            .collect();
        ids.into_iter()
            .map(|id| {
                let d = self.until(&id, "the planner's answer", |d| {
                    d.plan.status == PlanStatus::Draft
                });
                (id, d)
            })
            .collect()
    }

    /// One interview whose rounds are `rounds` (aaop-questions-<n>.json); returns the plan once
    /// the first interview turn ended.
    fn interview(&self, rounds: &[Value]) -> String {
        let id = self.plan_with("scenario=questions An app.", 0, false);
        let worktree = self.worktree(&id);
        for (i, r) in rounds.iter().enumerate() {
            let body = match r {
                Value::String(raw) => raw.clone(),
                other => other.to_string(),
            };
            std::fs::write(
                worktree.join(format!("aaop-questions-{}.json", i + 1)),
                body,
            )
            .expect("fixture");
        }
        self.plans.start_clarify(&id).expect("start");
        self.until(&id, "the interviewer", |d| {
            d.plan.status == PlanStatus::Draft
        });
        id
    }

    fn launch(&self, prompt: &str, task_id: Option<&str>) -> AgentSession {
        self.sup
            .launch(LaunchInput {
                project_id: self.project_id.clone(),
                task_id: task_id.map(str::to_owned),
                prompt: prompt.into(),
                installation_id: None,
                resume: false,
            })
            .expect("launch")
    }

    fn session(&self, id: &str) -> AgentSession {
        self.db
            .with(|conn| sessions::get(conn, id))
            .expect("session")
    }

    /// Waits for the session to end (or to be `unknown`) and for its watcher to stop.
    fn settle(&self, id: &str) -> AgentSession {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let s = self.session(id);
            if (s.status.is_terminal() || s.status == SessionStatus::Unknown)
                && !self.sup.is_watching(id)
            {
                return s;
            }
            assert!(
                Instant::now() < deadline,
                "session still {:?}: {:?}",
                s.status,
                s.status_reason
            );
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    fn count_events(&self, session_id: &str, event_type: &str) -> i64 {
        self.db
            .with(|c| {
                Ok(c.query_row(
                    "SELECT COUNT(*) FROM agent_events WHERE session_id = ?1 AND event_type = ?2",
                    [session_id, event_type],
                    |r| r.get(0),
                )?)
            })
            .expect("count")
    }

    fn all_events(&self, session_id: &str) -> i64 {
        self.db
            .with(|c| {
                Ok(c.query_row(
                    "SELECT COUNT(*) FROM agent_events WHERE session_id = ?1",
                    [session_id],
                    |r| r.get(0),
                )?)
            })
            .expect("count")
    }

    fn largest_payload(&self, session_id: &str) -> i64 {
        self.db
            .with(|c| {
                Ok(c.query_row(
                    "SELECT COALESCE(MAX(LENGTH(payload_json)), 0) FROM agent_events WHERE session_id = ?1",
                    [session_id],
                    |r| r.get(0),
                )?)
            })
            .expect("size")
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
                        provider: Provider::ClaudeCode,
                    },
                )
            })
            .expect("task")
            .id
    }
}

fn step_json(key: &str, deps: &[&str]) -> Value {
    json!({
        "key": key,
        "title": format!("Step {key}"),
        "objective": format!("scenario=ok write={key}.txt"),
        "acceptance_criteria": [format!("{key} is done")],
        "depends_on": deps,
    })
}

fn plan_json(milestones: &[(&str, Vec<Value>)]) -> String {
    json!({
        "milestones": milestones
            .iter()
            .map(|(name, steps)| json!({"name": name, "steps": steps}))
            .collect::<Vec<_>>()
    })
    .to_string()
}

fn reason(d: &PlanDetail) -> String {
    d.plan.status_reason.clone().unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// 1. Planner output
// ---------------------------------------------------------------------------------------------

#[test]
fn planner_output_that_is_not_an_outline_leaves_an_empty_draft_with_a_note() {
    let env = setup(&[]);
    let bodies = [
        // Broken JSON.
        r#"{"milestones": [{"name": "M1", "steps": ["#.to_owned(),
        // Not an object.
        r#"["a", "b"]"#.to_owned(),
        // Missing required fields (title, objective).
        r#"{"milestones": [{"name": "M1", "steps": [{"key": "a"}]}]}"#.to_owned(),
        // Wrong types.
        r#"{"milestones": "lots"}"#.to_owned(),
        r#"{"milestones": [{"name": "M1", "steps": [{"key": 7, "title": [], "objective": {}}]}]}"#
            .to_owned(),
        r#"{"milestones": [{"name": "M1", "steps": [{"key": "a", "title": "A", "objective": "o", "depends_on": "b"}]}]}"#
            .to_owned(),
        // No block content at all.
        String::new(),
    ];
    for (i, (id, d)) in env.drafts_from(&bodies).into_iter().enumerate() {
        assert!(d.steps.is_empty(), "case {i}: nothing is stored");
        assert!(
            reason(&d).contains("returned no plan"),
            "case {i}: {:?}",
            reason(&d)
        );
        assert!(
            d.messages
                .iter()
                .any(|m| m.note.as_deref().unwrap_or("").contains("no plan")),
            "case {i}: the discussion says so"
        );
        assert!(
            !d.problems.is_empty(),
            "case {i}: an empty draft has a problem"
        );
        assert!(env.plans.approve(&id).is_err(), "case {i}: not approvable");
        assert_eq!(env.detail(&id).plan.status, PlanStatus::Draft);
    }
}

#[test]
fn planner_outline_problems_that_survive_storage_block_approval() {
    let env = setup(&[]);
    let bodies = [
        // Cycle.
        plan_json(&[("M1", vec![step_json("a", &["b"]), step_json("b", &["a"])])]),
        // Dependency on a later milestone.
        plan_json(&[
            ("M1", vec![step_json("a", &["b"])]),
            ("M2", vec![step_json("b", &[])]),
        ]),
        // Empty outline, and milestones without steps.
        r#"{"milestones": []}"#.to_owned(),
        plan_json(&[("M1", vec![]), ("M2", vec![])]),
        // A blank title and a blank milestone name.
        plan_json(&[(
            "  ",
            vec![json!({"key": "a", "title": " ", "objective": "o"})],
        )]),
    ];
    let expect = ["cycle", "later milestone", "no steps", "no steps", "title"];
    for (i, (id, d)) in env.drafts_from(&bodies).into_iter().enumerate() {
        assert!(
            d.problems.iter().any(|p| p.contains(expect[i])),
            "case {i}: {:?}",
            d.problems
        );
        let err = env.plans.approve(&id).expect_err("problems block approval");
        assert!(!err.to_string().is_empty());
        assert_eq!(env.detail(&id).plan.status, PlanStatus::Draft, "case {i}");
        assert!(
            env.detail(&id).steps.iter().all(|s| s.task_id.is_none()),
            "case {i}: no task was created"
        );
    }
}

#[test]
#[ignore = "defect: a duplicate step key from the planner is silently dropped at storage, so the draft shows no problem and can be approved"]
fn a_duplicate_step_key_from_the_planner_is_a_problem() {
    let env = setup(&[]);
    let body = plan_json(&[
        ("M1", vec![step_json("a", &[])]),
        (
            "M2",
            vec![json!({"key": "a", "title": "Another a", "objective": "different work"})],
        ),
    ]);
    let (id, d) = env.drafts_from(&[body]).remove(0);
    assert!(
        d.problems.iter().any(|p| p.contains("used twice")),
        "the second step \"a\" vanished without a word: steps {:?}, problems {:?}",
        d.steps
            .iter()
            .map(|s| (&s.key, &s.title))
            .collect::<Vec<_>>(),
        d.problems
    );
    assert!(env.plans.approve(&id).is_err());
}

#[test]
#[ignore = "defect: an unknown or self dependency from the planner is silently dropped at storage, so the step runs without it"]
fn an_unknown_or_self_dependency_from_the_planner_is_a_problem() {
    let env = setup(&[]);
    let bodies = [
        // A typo: "m1a" for "m1-a". The dependent step would start at once.
        plan_json(&[("M1", vec![step_json("m1-a", &[]), step_json("b", &["m1a"])])]),
        plan_json(&[("M1", vec![step_json("a", &["a"])])]),
    ];
    for (i, (id, d)) in env.drafts_from(&bodies).into_iter().enumerate() {
        assert!(
            !d.problems.is_empty(),
            "case {i}: the dependency was dropped without a problem; stored deps {:?}",
            d.steps
                .iter()
                .map(|s| (&s.key, &s.depends_on))
                .collect::<Vec<_>>()
        );
        assert!(env.plans.approve(&id).is_err(), "case {i}");
    }
}

#[test]
fn a_500_step_outline_is_read_quickly_and_an_oversized_block_is_refused() {
    let env = setup(&[]);
    let steps: Vec<Value> = (0..500)
        .map(|i| {
            let key = format!("s{i}");
            let prev = format!("s{}", i.max(1) - 1);
            let deps: Vec<&str> = if i == 0 { vec![] } else { vec![prev.as_str()] };
            json!({"key": key, "title": key, "objective": "o", "depends_on": deps})
        })
        .collect();
    let huge = plan_json(&[("M1", steps)]);
    assert!(huge.len() < 200 * 1024, "stays under the block limit");
    // Over the 256 KiB block limit but under one log chunk (1 MiB).
    let pad = "x".repeat(400 * 1024);
    let oversized = plan_json(&[(
        "M1",
        vec![json!({"key": "a", "title": "A", "objective": pad})],
    )]);
    let started = Instant::now();
    let mut drafts = env.drafts_from(&[huge, oversized]);
    assert!(started.elapsed() < Duration::from_secs(20));

    let (id, d) = drafts.remove(0);
    assert_eq!(d.steps.len(), 500);
    assert!(d.problems.is_empty(), "{:?}", d.problems);
    // A long chain is not a cycle (no stack overflow in the cycle check either).
    assert_eq!(
        d.steps
            .iter()
            .find(|s| s.key == "s499")
            .expect("s499")
            .depends_on,
        ["s498"]
    );
    let detail_started = Instant::now();
    let _ = env.detail(&id);
    assert!(detail_started.elapsed() < Duration::from_secs(2));

    let (id, d) = drafts.remove(0);
    assert!(d.steps.is_empty(), "the oversized block is ignored");
    assert!(reason(&d).contains("returned no plan"), "{}", reason(&d));
    assert!(env.plans.approve(&id).is_err());
}

#[test]
#[ignore = "defect: a provider result line over 1 MiB is split by the tailer, the session ends `unknown` and the plan stays `drafting` forever"]
fn a_planner_reply_larger_than_a_log_chunk_does_not_leave_the_plan_drafting() {
    let env = setup(&[]);
    let body = json!({"milestones": [], "pad": "y".repeat(5 * 1024 * 1024)}).to_string();
    let (_, d) = env.drafts_from(&[body]).remove(0);
    assert!(d.steps.is_empty());
    assert!(reason(&d).contains("no plan"), "{}", reason(&d));
}

#[test]
fn stale_plan_commands_are_refused() {
    let env = setup(&["true"]);
    let body = plan_json(&[("M1", vec![step_json("a", &[])])]);
    let (id, _) = env.drafts_from(&[body]).remove(0);
    env.plans.approve(&id).expect("approve");
    assert!(
        env.plans.approve(&id).is_err(),
        "a second approve is refused"
    );
    assert!(
        env.plans.start_drafting(&id).is_err(),
        "no drafting once active"
    );
    let d = env.until(&id, "a checked", |d| {
        d.steps
            .iter()
            .all(|s| s.status == StepStatus::AwaitingMerge)
    });
    let step = d.steps[0].id.clone();
    env.plans.merge_step(&step).expect("merge");
    let merged_at = git(&env.worktree(&id), &["rev-parse", "HEAD"]);
    assert!(env.plans.merge_step(&step).is_err(), "a second merge");
    assert_eq!(
        git(&env.worktree(&id), &["rev-parse", "HEAD"]),
        merged_at,
        "nothing was merged twice"
    );
}

// ---------------------------------------------------------------------------------------------
// 2. Reviewer output
// ---------------------------------------------------------------------------------------------

#[test]
fn reviewer_blocks_without_a_clear_verdict_are_not_approval() {
    let none = [
        json!(null),
        json!([]),
        json!("approve"),
        json!({}),
        json!({"summary": "looks good"}),
        json!({"verdict": true}),
        json!({"verdict": 1}),
        json!({"verdict": "LGTM"}),
        json!({"verdict": "approved"}),
        json!({"verdict": "none"}),
        json!({"verdict": ""}),
        // Wrong types inside an otherwise fine block.
        json!({"verdict": "approve", "criteria": [{"id": "AC1", "met": "yes"}]}),
        json!({"verdict": "approve", "criteria": "all met"}),
        json!({"verdict": "approve", "findings": [{"file": "a"}]}),
    ];
    for block in &none {
        assert!(review::parse(block).is_none(), "{block}");
    }

    let unmet = review::parse(&json!({
        "verdict": "approve",
        "criteria": [{"id": "AC1", "met": true}, {"id": "AC2", "met": false}]
    }))
    .expect("parsed");
    assert!(!unmet.approves(), "an unmet criterion is never approval");
    assert_eq!(unmet.verdict, "changes_requested");

    let spelled = review::parse(&json!({"verdict": " Request-Changes "})).expect("parsed");
    assert_eq!(spelled.verdict, "changes_requested");
    assert!(
        review::parse(&json!({"verdict": "APPROVE"}))
            .expect("parsed")
            .approves()
    );

    // Bounded: a flood of findings and criteria is cut.
    let many = review::parse(&json!({
        "verdict": "changes_requested",
        "findings": (0..5000).map(|i| json!({"summary": format!("f{i}"), "severity": "WHAT"})).collect::<Vec<_>>(),
        "criteria": (0..5000).map(|i| json!({"id": format!("AC{i}"), "met": true})).collect::<Vec<_>>(),
    }))
    .expect("parsed");
    assert_eq!(many.findings.len(), 30);
    assert_eq!(many.criteria.len(), 40);
    assert!(many.findings.iter().all(|f| f.severity == "major"));
}

#[test]
#[ignore = "defect: an approval that judges none of the step's acceptance criteria (or only unknown ids) is taken as approval; without checks AAOP then auto-accepts the task"]
fn an_approval_that_skips_the_criteria_is_not_evidence() {
    // The fake reviewer approves with no `criteria` at all, although the step has AC1.
    let env = setup(&[]);
    let body = plan_json(&[(
        "M1",
        vec![json!({
            "key": "a", "title": "A", "objective": "scenario=ok write=a.txt review=approve",
            "acceptance_criteria": [{"text": "a.txt holds the answer", "check": "review"}]
        })],
    )]);
    let id = env.plan_with("scenario=plan", 0, true);
    std::fs::write(env.worktree(&id).join("aaop-plan.json"), body).expect("fixture");
    env.plans.start_drafting(&id).expect("draft");
    env.until(&id, "draft", |d| d.plan.status == PlanStatus::Draft);
    env.plans.approve(&id).expect("approve");
    let d = env.until(&id, "reviewed", |d| {
        d.steps.iter().all(|s| s.review.is_some())
    });
    // Acceptance happens inside a reconcile; a few more passes settle it.
    for _ in 0..5 {
        env.plans.reconcile(&id).expect("reconcile");
    }
    let task_id = d.steps[0].task_id.clone().expect("task");
    let task = env.db.with(|c| tasks::get(c, &task_id)).expect("task");
    assert_ne!(
        task.status,
        TaskStatus::AcceptedManual,
        "AC1 was never judged, yet the approval was accepted as evidence"
    );
    // Unknown ids count as nothing judged, too.
    let unknown = review::parse(&json!({
        "verdict": "approve",
        "criteria": [{"id": "AC99", "met": true}]
    }))
    .expect("parsed");
    assert!(!unknown.approves());
}

#[test]
#[ignore = "defect: merge_step snapshots whatever is in the worktree now; files changed after the checks and the review are merged on the stale approval"]
fn a_change_after_the_review_is_not_merged_on_the_stale_approval() {
    let env = setup(&["true"]);
    let body = plan_json(&[(
        "M1",
        vec![
            json!({"key": "a", "title": "A", "objective": "scenario=ok write=a.txt review=approve"}),
        ],
    )]);
    let id = env.plan_with("scenario=plan", 0, true);
    std::fs::write(env.worktree(&id).join("aaop-plan.json"), body).expect("fixture");
    env.plans.start_drafting(&id).expect("draft");
    env.until(&id, "draft", |d| d.plan.status == PlanStatus::Draft);
    env.plans.approve(&id).expect("approve");
    let d = env.until(&id, "approved by the reviewer", |d| {
        d.steps
            .iter()
            .all(|s| s.status == StepStatus::AwaitingMerge)
    });
    let step = d.steps[0].clone();
    assert_eq!(step.review.as_ref().expect("review")["verdict"], "approve");
    let task_id = step.task_id.clone().expect("task");
    let task = env.db.with(|c| tasks::get(c, &task_id)).expect("task");
    assert_eq!(task.status, TaskStatus::Succeeded);

    // The artifact changes after it was verified and reviewed.
    let worktree = PathBuf::from(task.worktree_path.expect("step worktree"));
    std::fs::write(worktree.join("tampered.txt"), "not reviewed\n").expect("tamper");
    std::fs::write(worktree.join("a.txt"), "rewritten after review\n").expect("tamper");

    let merged = env.plans.merge_step(&step.id);
    let plan_tree = env.worktree(&id);
    let landed = plan_tree.join("tampered.txt").exists();
    assert!(
        merged.is_err() || !landed,
        "the unreviewed files were merged into the plan branch on the old approval"
    );
}

// ---------------------------------------------------------------------------------------------
// 3. Interviewer output
// ---------------------------------------------------------------------------------------------

#[test]
fn broken_or_empty_interviewer_blocks_fail_the_interview_cleanly() {
    let env = setup(&[]);
    let cases = [
        Value::String("not json {".into()),
        Value::String(String::new()),
        json!({"questions": []}),
        json!({"questions": [{"question": "   "}, {"question": ""}]}),
        json!({"done": true}),
        json!({"done": true, "requirements": "   "}),
        json!({"questions": {"id": "q1"}}),
        json!({"questions": [{"id": 1, "question": 2}]}),
    ];
    let ids: Vec<String> = cases
        .iter()
        .map(|c| env.interview(std::slice::from_ref(c)))
        .collect();
    for (i, id) in ids.iter().enumerate() {
        let d = env.detail(id);
        let c = d.plan.clarify.clone().expect("clarify");
        assert_eq!(c.state, "failed", "case {i}");
        assert!(c.rounds.is_empty(), "case {i}");
        assert!(
            c.note.unwrap_or_default().contains("no questions"),
            "case {i}"
        );
        assert!(c.requirements.is_none(), "case {i}");
        assert!(
            env.plans
                .answer_questions(id, &Default::default(), false)
                .is_err(),
            "case {i}: nothing to answer"
        );
    }
}

#[test]
fn question_ids_reused_across_rounds_are_renamed_and_answers_stay_with_their_round() {
    let env = setup(&[]);
    let q = |id: &str, text: &str| json!({"id": id, "question": text, "options": [{"label": "Yes"}, {"label": "No"}]});
    let id = env.interview(&[
        json!({"questions": [q("q1", "Web?"), q("q2", "Mobile?")]}),
        json!({"questions": [q("q1", "Offline?"), q("q2", "Sync?"), q("q2", "Export?")]}),
        json!({"done": true, "requirements": "# Requirements\n\n## Goal\nAn app."}),
    ]);
    let answer = |choice: usize| aaop_desktop_lib::domain::plan::Answer {
        choice: vec![choice],
        other: String::new(),
        use_other: false,
        delegate: false,
    };
    let first = std::collections::HashMap::from([
        ("q1".to_owned(), answer(0)),
        ("q2".to_owned(), answer(1)),
        ("nope".to_owned(), answer(0)),
    ]);
    env.plans
        .answer_questions(&id, &first, false)
        .expect("answer 1");
    let d = env.until(&id, "round 2", |d| d.plan.status == PlanStatus::Draft);
    let c = d.plan.clarify.expect("clarify");
    assert_eq!(c.rounds.len(), 2);
    let ids1: Vec<&str> = c.rounds[0]
        .questions
        .iter()
        .map(|q| q.id.as_str())
        .collect();
    let ids2: Vec<&str> = c.rounds[1]
        .questions
        .iter()
        .map(|q| q.id.as_str())
        .collect();
    assert_eq!(ids1, ["q1", "q2"]);
    let mut all: Vec<&str> = ids1.iter().chain(ids2.iter()).copied().collect();
    all.sort_unstable();
    all.dedup();
    assert_eq!(
        all.len(),
        5,
        "every question has its own id: {ids1:?} {ids2:?}"
    );
    assert!(
        !c.rounds[0].answers.contains_key("nope"),
        "an answer to an unknown id is dropped"
    );
    assert_eq!(c.rounds[0].answers["q1"].choice, [0]);

    // Answering round 2 with round 1's ids does not touch round 1's answers.
    let second = std::collections::HashMap::from([("q1".to_owned(), answer(1))]);
    env.plans
        .answer_questions(&id, &second, false)
        .expect("answer 2");
    let d = env.until(&id, "requirements", |d| d.plan.status == PlanStatus::Draft);
    let c = d.plan.clarify.expect("clarify");
    assert_eq!(c.state, "done");
    assert_eq!(c.rounds[0].answers["q1"].choice, [0]);
    assert!(c.rounds[1].answers.is_empty(), "q1 is not a round 2 id");
}

#[test]
#[ignore = "defect: the 3-round cap is only a prompt line; an interviewer that keeps asking adds a 4th round (and more)"]
fn the_interview_never_grows_past_three_rounds() {
    let env = setup(&[]);
    let round = |n: usize| {
        json!({"questions": [{"id": format!("q{n}"), "question": format!("Question {n}?"),
            "options": [{"label": "A"}]}]})
    };
    let id = env.interview(&[round(1), round(2), round(3), round(4), round(5)]);
    for n in 1..=4 {
        let d = env.detail(&id);
        let c = d.plan.clarify.expect("clarify");
        if c.state != "asking" {
            break;
        }
        assert!(
            c.rounds.len() <= 3,
            "after answer {n}: {} rounds, state {}",
            c.rounds.len(),
            c.state
        );
        env.plans
            .answer_questions(&id, &Default::default(), false)
            .expect("answer");
        env.until(&id, "next round", |d| d.plan.status == PlanStatus::Draft);
    }
    let c = env.detail(&id).plan.clarify.expect("clarify");
    assert!(c.rounds.len() <= 3, "{} rounds", c.rounds.len());
}

// ---------------------------------------------------------------------------------------------
// 4. Provider event stream
// ---------------------------------------------------------------------------------------------

#[test]
fn malformed_lines_never_read_as_success() {
    let adapter = ClaudeCodeAdapter;
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    let deep_obj = format!("{}1{}", "{\"a\":".repeat(50_000), "}".repeat(50_000));
    let junk = [
        "".to_owned(),
        "   ".to_owned(),
        "null".to_owned(),
        "42".to_owned(),
        "[]".to_owned(),
        "{}".to_owned(),
        "\u{0}\u{1}\u{fffd}".to_owned(),
        deep,
        deep_obj,
        r#"{"type": "result"}"#.to_owned(),
        r#"{"type": "result", "is_error": "false", "subtype": "success"}"#.to_owned(),
        r#"{"type": "result", "is_error": false}"#.to_owned(),
        r#"{"type": "result", "is_error": false, "subtype": "error_max_turns"}"#.to_owned(),
        r#"{"type": "result", "subtype": "success", "is_error": false"#.to_owned(),
        r#"{"type": "assistant", "message": "not an object"}"#.to_owned(),
        r#"{"type": "user", "message": {"content": 5}}"#.to_owned(),
        r#"{"type": 5, "subtype": []}"#.to_owned(),
    ];
    for line in &junk {
        let parsed = adapter.parse_stdout_line(line);
        let success = parsed.final_result.as_ref().is_some_and(|r| !r.is_error)
            || parsed
                .events
                .iter()
                .any(|e| e.event_type == "session.completed");
        assert!(!success, "read as success: {:.80}", line);
        for e in &parsed.events {
            assert!(e.summary.chars().count() <= 201, "summary is bounded");
            assert!(
                e.payload.to_string().len() < 16 * 1024,
                "payload is bounded"
            );
        }
    }
    // A real success still is one.
    let ok = adapter.parse_stdout_line(
        r#"{"type":"result","subtype":"success","is_error":false,"result":"done"}"#,
    );
    assert!(ok.final_result.is_some_and(|r| !r.is_error));
}

#[test]
fn a_five_megabyte_line_is_bounded_and_not_a_success() {
    let env = setup(&[]);
    // The `plan` scenario copies aaop-plan.json into its result line: a 5 MiB line.
    std::fs::write(
        env.repo.join("aaop-plan.json"),
        json!({"pad": "z".repeat(5 * 1024 * 1024)}).to_string(),
    )
    .expect("fixture");
    let started = Instant::now();
    let s = env.launch("scenario=plan", None);
    let s = env.settle(&s.id);
    assert!(started.elapsed() < Duration::from_secs(20));
    assert_ne!(
        s.status,
        SessionStatus::Completed,
        "the success result was cut into pieces; no success can be claimed from them"
    );
    assert_eq!(s.exit_code, Some(0));
    assert!(s.status_reason.unwrap_or_default().contains("final result"));
    assert_eq!(env.count_events(&s.id, "session.completed"), 0);
    assert!(env.count_events(&s.id, "provider.warning") >= 5);
    assert!(
        env.largest_payload(&s.id) < 64 * 1024,
        "no event stores the huge line"
    );
    // The whole log was read.
    let len = std::fs::metadata(s.stdout_log_path.as_deref().expect("log"))
        .expect("log")
        .len();
    assert_eq!(u64::try_from(s.stdout_offset).expect("offset"), len);
}

#[test]
fn a_flood_of_fifty_thousand_events_is_ingested_once_and_in_bounds() {
    let env = setup(&[]);
    let started = Instant::now();
    let s = env.launch("scenario=slow count=50000 delay=0", None);
    let s = env.settle(&s.id);
    let took = started.elapsed();
    assert_eq!(s.status, SessionStatus::Completed, "{:?}", s.status_reason);
    assert!(took < Duration::from_secs(30), "took {took:?}");
    assert_eq!(env.count_events(&s.id, "assistant.message"), 50_000);
    assert_eq!(env.count_events(&s.id, "session.completed"), 1);
    assert!(env.largest_payload(&s.id) < 16 * 1024);
    let len = std::fs::metadata(s.stdout_log_path.as_deref().expect("log"))
        .expect("log")
        .len();
    assert_eq!(u64::try_from(s.stdout_offset).expect("offset"), len);
    // Sequence numbers have no gaps or repeats.
    let (min, max, n): (i64, i64, i64) = env
        .db
        .with(|c| {
            Ok(c.query_row(
                "SELECT MIN(sequence_no), MAX(sequence_no), COUNT(DISTINCT sequence_no)
                 FROM agent_events WHERE session_id = ?1",
                [&s.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )?)
        })
        .expect("seq");
    assert_eq!((min, max), (1, n));
    assert_eq!(n, env.all_events(&s.id));
}

// ---------------------------------------------------------------------------------------------
// 5. Duplicate and repeated events
// ---------------------------------------------------------------------------------------------

#[test]
fn duplicate_lines_and_a_reread_log_count_once() {
    let env = setup(&[]);
    let task_id = env.task("scenario=duplicate");
    let s = env.launch("", Some(&task_id));
    let s = env.settle(&s.id);
    assert_eq!(s.status, SessionStatus::Completed, "{:?}", s.status_reason);
    let before = env.all_events(&s.id);
    assert_eq!(env.count_events(&s.id, "session.completed"), 1);
    let said_twice: i64 = env
        .db
        .with(|c| {
            Ok(c.query_row(
                "SELECT COUNT(*) FROM agent_events WHERE session_id = ?1 AND summary = 'said twice'",
                [&s.id],
                |r| r.get(0),
            )?)
        })
        .expect("count");
    assert_eq!(said_twice, 1);
    let task = env.db.with(|c| tasks::get(c, &task_id)).expect("task");
    assert_eq!(task.attempts_used, 1);
    assert_eq!(task.status, TaskStatus::WaitingForInput);

    // Reading the whole log again (as after a crash that lost the offsets) adds nothing.
    env.db
        .with(|c| {
            c.execute(
                "UPDATE agent_sessions SET stdout_offset = 0, stderr_offset = 0 WHERE id = ?1",
                [&s.id],
            )?;
            Ok(())
        })
        .expect("reset offsets");
    let outcome = env
        .db
        .with(|c| tailer::drain_session(c, &s.id, &ClaudeCodeAdapter))
        .expect("drain")
        .expect("re-read");
    assert_eq!(outcome.inserted, 0);
    assert!(outcome.duplicates > 0);
    assert_eq!(env.all_events(&s.id), before);
    assert_eq!(env.count_events(&s.id, "session.completed"), 1);
    assert_eq!(env.session(&s.id).status, SessionStatus::Completed);
    let task = env.db.with(|c| tasks::get(c, &task_id)).expect("task");
    assert_eq!(task.attempts_used, 1);
    assert_eq!(task.status, TaskStatus::WaitingForInput);
}

#[test]
fn repeated_tool_calls_are_kept_apart_and_a_stopped_run_is_not_a_success() {
    let env = setup(&[]);
    let task_id = env.task("scenario=repeat");
    let s = env.launch("", Some(&task_id));
    let deadline = Instant::now() + TIMEOUT;
    while env.count_events(&s.id, "tool.completed") < 3 {
        assert!(Instant::now() < deadline, "three tool calls");
        std::thread::sleep(Duration::from_millis(40));
    }
    env.sup.interrupt(&s.id).expect("interrupt");
    let s = env.settle(&s.id);
    assert_eq!(
        s.status,
        SessionStatus::Interrupted,
        "{:?}",
        s.status_reason
    );
    assert_eq!(
        env.count_events(&s.id, "tool.started"),
        3,
        "distinct calls are not merged"
    );
    assert_eq!(env.count_events(&s.id, "session.completed"), 0);
    let task = env.db.with(|c| tasks::get(c, &task_id)).expect("task");
    assert_eq!(task.attempts_used, 1);
    assert_ne!(task.status, TaskStatus::Succeeded);
}
