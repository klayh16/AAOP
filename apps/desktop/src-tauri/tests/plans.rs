//! Plans (ADR-022): steps run in dependency order, in parallel up to `max_parallel`, each in its
//! own worktree started from the plan branch; the user merges each checked step and approves
//! each milestone. The repository's own branch is never touched.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aaop_desktop_lib::application::plans::{PlanDetail, PlanService};
use aaop_desktop_lib::application::projects as project_service;
use aaop_desktop_lib::application::sessions::{EventSink, Supervisor};
use aaop_desktop_lib::application::verification::VerificationService;
use aaop_desktop_lib::domain::entities::{AgentEvent, VerificationCommandInput};
use aaop_desktop_lib::domain::plan::{
    MilestoneOutline, NewPlan, PlanOutline, PlanStatus, StepOutline, StepStatus,
};
use aaop_desktop_lib::domain::session::{AgentSession, Provider};
use aaop_desktop_lib::domain::task::{Task, TaskStatus};
use aaop_desktop_lib::infrastructure::database::{self, Db, providers, tasks, verification};
use aaop_desktop_lib::providers::adapter_for;

const FAKE: &str = env!("CARGO_BIN_EXE_aaop-fake-provider");
const TIMEOUT: Duration = Duration::from_secs(40);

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

fn services(db: &Db, data: &Path) -> (Arc<Supervisor>, Arc<VerificationService>, Arc<PlanService>) {
    let sup = Supervisor::new(db.clone(), Arc::new(Quiet), data);
    let verifier = VerificationService::new(db.clone(), Arc::new(Quiet), data);
    sup.set_verifier(verifier.clone());
    let plans = PlanService::new(db.clone(), Arc::clone(&sup), Arc::new(Quiet), data);
    plans.set_verifier(verifier.clone());
    (sup, verifier, plans)
}

/// `check`: the preset every step must pass (executable and arguments).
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
    let (sup, verifier, plans) = services(&db, &dir.path().join("data"));
    Env {
        dir,
        db,
        sup,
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

impl Env {
    /// A plan importing the repository's DESIGN.md; `brief` is what the user typed. M9.1
    /// behaviour: no reviewer, no automatic retries (see `plan_with`).
    fn plan(&self, brief: &str, max_parallel: i64) -> String {
        self.plan_with(brief, max_parallel, 0, false)
    }

    fn plan_with(&self, brief: &str, max_parallel: i64, retries: i64, review: bool) -> String {
        self.plans
            .create(NewPlan {
                project_id: self.project_id.clone(),
                title: "Build it".into(),
                documents: vec![self.repo.join("DESIGN.md").to_string_lossy().into_owned()],
                brief: brief.into(),
                provider: Provider::ClaudeCode,
                max_parallel,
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

    fn step_status(&self, id: &str, key: &str) -> StepStatus {
        self.detail(id)
            .steps
            .iter()
            .find(|s| s.key == key)
            .expect("step")
            .status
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

    fn statuses(d: &PlanDetail, keys: &[&str], want: StepStatus) -> bool {
        keys.iter()
            .all(|k| d.steps.iter().any(|s| &s.key == k && s.status == want))
    }
}

#[test]
fn independent_steps_run_together_and_a_dependent_step_sees_both_after_the_merges() {
    let env = setup(&["true"]);
    let main_before = git(&env.repo, &["rev-parse", "main"]);
    let id = env.plan("", 2);
    let o = outline(vec![
        (
            "M1",
            vec![
                step("a", "scenario=ok write=a.txt hold=300", &[]),
                step("b", "scenario=ok write=b.txt hold=300", &[]),
            ],
        ),
        (
            "M2",
            vec![step("c", "scenario=ok write=c.txt", &["a", "b"])],
        ),
    ]);
    let saved = env.plans.save_outline(&id, &o).expect("save");
    assert!(saved.problems.is_empty(), "{:?}", saved.problems);
    let started = env.plans.approve(&id).expect("approve");
    assert_eq!(started.plan.status, PlanStatus::Active);
    assert!(
        Env::statuses(&started, &["a", "b"], StepStatus::Running),
        "both independent steps start at once"
    );
    assert_eq!(env.step_status(&id, "c"), StepStatus::Pending);
    let c = env.task(&id, "c");
    assert_eq!(c.status, TaskStatus::Ready);
    assert!(
        env.sup
            .launch(aaop_desktop_lib::application::sessions::LaunchInput {
                project_id: env.project_id.clone(),
                task_id: Some(c.id.clone()),
                prompt: String::new(),
                installation_id: None,
                resume: false,
            })
            .is_err(),
        "a pending step cannot be launched by hand"
    );

    let d = env.until(&id, "a and b checked", |d| {
        Env::statuses(d, &["a", "b"], StepStatus::AwaitingMerge)
    });
    assert_eq!(
        env.step_status(&id, "c"),
        StepStatus::Pending,
        "not before the merges"
    );
    let a_tree = PathBuf::from(env.task(&id, "a").worktree_path.expect("a worktree"));
    assert!(a_tree.join("a.txt").is_file() && !a_tree.join("b.txt").exists());
    let plan_tree = PathBuf::from(d.plan.worktree_path.clone().expect("plan worktree"));
    let branch = d.plan.branch_name.clone().expect("branch");
    assert!(branch.starts_with("aaop/plan-"));

    env.plans
        .merge_step(&env.step_id(&id, "a"))
        .expect("merge a");
    let d = env
        .plans
        .merge_step(&env.step_id(&id, "b"))
        .expect("merge b");
    assert!(Env::statuses(&d, &["a", "b"], StepStatus::Merged));
    assert!(plan_tree.join("a.txt").is_file() && plan_tree.join("b.txt").is_file());
    assert!(
        a_tree.join("a.txt").is_file(),
        "the step's files on disk are untouched"
    );
    // ADR-030: the step's branch now holds what was merged, so its worktree reads clean.
    assert_eq!(
        git(&a_tree, &["status", "--porcelain"]),
        "",
        "the merged files are committed on the step's branch"
    );

    // The milestone waits for the user; the next one does not start by itself.
    let d = env.until(&id, "milestone review", |d| {
        d.plan.status == PlanStatus::MilestoneReview
    });
    assert_eq!(
        d.steps.iter().find(|s| s.key == "c").expect("c").status,
        StepStatus::Pending
    );
    assert!(
        env.plans.merge_step(&env.step_id(&id, "c")).is_err(),
        "nothing to merge yet"
    );

    env.plans.approve_milestone(&id).expect("approve M1");
    env.until(&id, "c checked", |d| {
        Env::statuses(d, &["c"], StepStatus::AwaitingMerge)
    });
    let c_tree = PathBuf::from(env.task(&id, "c").worktree_path.expect("c worktree"));
    assert!(
        c_tree.join("a.txt").is_file() && c_tree.join("b.txt").is_file(),
        "c starts from the plan branch with both merges"
    );
    env.plans
        .merge_step(&env.step_id(&id, "c"))
        .expect("merge c");
    env.until(&id, "final review", |d| {
        d.plan.status == PlanStatus::MilestoneReview
    });
    let done = env.plans.approve_milestone(&id).expect("approve M2");
    assert_eq!(done.plan.status, PlanStatus::Done);
    assert!(plan_tree.join("c.txt").is_file());
    assert_eq!(
        git(&env.repo, &["rev-parse", "main"]),
        main_before,
        "main is never touched"
    );
    assert_eq!(
        git(&env.repo, &["log", "--format=%s", &branch, "-2"]),
        "Handoff: c\nMerge plan step c: Step c",
        "each merge is followed by the step's handoff note"
    );
}

#[test]
fn max_parallel_limits_how_many_steps_run() {
    let env = setup(&["true"]);
    let id = env.plan("", 1);
    let o = outline(vec![(
        "M1",
        vec![
            step("a", "scenario=ok hold=300", &[]),
            step("b", "scenario=ok hold=300", &[]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    let d = env.plans.approve(&id).expect("approve");
    let running = d
        .steps
        .iter()
        .filter(|s| s.status == StepStatus::Running)
        .count();
    assert_eq!(running, 1);
    env.until(&id, "both checked", |d| {
        Env::statuses(d, &["a", "b"], StepStatus::AwaitingMerge)
    });
}

#[test]
fn a_draft_with_problems_cannot_be_approved() {
    let env = setup(&[]);
    let id = env.plan("", 2);
    let o = outline(vec![(
        "M1",
        vec![step("a", "x", &["b"]), step("b", "y", &["a"])],
    )]);
    let d = env.plans.save_outline(&id, &o).expect("saved anyway");
    assert_eq!(d.problems.len(), 1, "{:?}", d.problems);
    assert!(env.plans.approve(&id).is_err());
    assert_eq!(env.detail(&id).plan.status, PlanStatus::Draft);
}

#[test]
fn the_planning_agent_proposes_the_outline_read_only() {
    let env = setup(&[]);
    let plan = outline(vec![
        ("M1 Base", vec![step("m1-a", "first", &[])]),
        ("M2 More", vec![step("m2-a", "second", &["m1-a"])]),
    ]);
    // The planning agent runs in the plan worktree, which starts from HEAD.
    std::fs::write(
        env.repo.join("aaop-plan.json"),
        serde_json::to_string(&plan).expect("json"),
    )
    .expect("plan file");
    git(&env.repo, &["add", "aaop-plan.json"]);
    git(&env.repo, &["commit", "-q", "-m", "plan fixture"]);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let argv_name = format!("aaop-plan-argv-{}-{nanos}.txt", std::process::id());
    let id = env.plan(&format!("scenario=plan argv={argv_name}"), 2);
    let drafting = env.plans.start_drafting(&id).expect("draft");
    assert_eq!(drafting.status, PlanStatus::Drafting);
    let d = env.until(&id, "the proposal", |d| d.plan.status == PlanStatus::Draft);
    assert_eq!(d.milestones.len(), 2);
    assert_eq!(d.milestones[0].name, "M1 Base");
    assert_eq!(d.steps.len(), 2);
    assert_eq!(d.steps[1].depends_on, vec!["m1-a".to_owned()]);
    assert!(d.problems.is_empty());
    assert!(
        d.plan
            .status_reason
            .as_deref()
            .unwrap_or("")
            .contains("Review the steps")
    );

    let path = std::env::temp_dir().join(&argv_name);
    let argv = std::fs::read_to_string(&path).expect("argv");
    let _ = std::fs::remove_file(&path);
    assert!(
        argv.contains("docs/plan/DESIGN.md"),
        "the prompt names the document"
    );
    let planner = env
        .db
        .with(|c| {
            aaop_desktop_lib::infrastructure::database::sessions::get(
                c,
                d.plan.planner_session_id.as_deref().expect("planner"),
            )
        })
        .expect("session");
    assert_eq!(
        planner.working_directory.clone(),
        d.plan.worktree_path.clone(),
        "it reads the plan worktree, where docs/plan/ is, and leaves the project folder free"
    );
    let disallowed = argv
        .lines()
        .skip_while(|l| !l.to_lowercase().contains("disallowed"))
        .take(6)
        .collect::<Vec<_>>()
        .join(" ");
    assert!(
        disallowed.contains("Write") && disallowed.contains("Bash"),
        "{argv}"
    );
}

#[test]
fn conflicting_steps_stop_at_the_merge_and_the_agent_is_asked_to_resolve() {
    let env = setup(&["true"]);
    let id = env.plan("", 2);
    let o = outline(vec![(
        "M1",
        vec![
            step("a", "scenario=ok write=same.txt", &[]),
            step("b", "scenario=ok write=same.txt", &[]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    env.until(&id, "both checked", |d| {
        Env::statuses(d, &["a", "b"], StepStatus::AwaitingMerge)
    });
    env.plans
        .merge_step(&env.step_id(&id, "a"))
        .expect("merge a");
    let d = env
        .plans
        .merge_step(&env.step_id(&id, "b"))
        .expect("merge b runs");
    let b = d.steps.iter().find(|s| s.key == "b").expect("b");
    assert_eq!(b.status, StepStatus::Conflict);
    assert!(
        b.status_reason
            .as_deref()
            .unwrap_or("")
            .contains("same.txt")
    );
    let plan_tree = PathBuf::from(d.plan.worktree_path.clone().expect("tree"));
    assert!(
        git(&plan_tree, &["status", "--porcelain"]).is_empty(),
        "the aborted merge leaves the plan branch clean"
    );

    let sessions_before = env.task(&id, "b").attempts_used;
    env.plans
        .resolve_conflict(&env.step_id(&id, "b"))
        .expect("resolve");
    assert_eq!(env.step_status(&id, "b"), StepStatus::Running);
    assert!(env.task(&id, "b").attempts_used > sessions_before);
    env.until(&id, "b back for merging", |d| {
        Env::statuses(d, &["b"], StepStatus::AwaitingMerge)
    });
}

#[test]
fn failed_checks_and_unchecked_steps_need_the_user() {
    let env = setup(&["test", "-f", "ok.txt"]);
    let id = env.plan("", 2);
    let o = outline(vec![(
        "M1",
        vec![
            step("good", "scenario=ok write=ok.txt", &[]),
            step("bad", "scenario=ok write=other.txt", &[]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    let d = env.until(&id, "results", |d| {
        Env::statuses(d, &["good"], StepStatus::AwaitingMerge)
            && Env::statuses(d, &["bad"], StepStatus::NeedsYou)
    });
    let bad = d.steps.iter().find(|s| s.key == "bad").expect("bad");
    assert!(
        bad.status_reason
            .as_deref()
            .unwrap_or("")
            .contains("failed"),
        "{:?}",
        bad.status_reason
    );
    assert_eq!(env.task(&id, "bad").status, TaskStatus::Failed);

    // Skipping the failed step lets the milestone finish.
    env.plans
        .merge_step(&env.step_id(&id, "good"))
        .expect("merge");
    env.plans.skip_step(&env.step_id(&id, "bad")).expect("skip");
    env.until(&id, "milestone review", |d| {
        d.plan.status == PlanStatus::MilestoneReview
    });
}

#[test]
fn while_paused_a_finished_turn_waits_for_the_user_and_nothing_new_starts() {
    let env = setup(&["true"]);
    let id = env.plan("", 1);
    let o = outline(vec![(
        "M1",
        vec![
            step("a", "scenario=ok hold=400", &[]),
            step("b", "scenario=ok", &[]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    env.plans.pause(&id, true).expect("pause");
    let d = env.until(&id, "a waits", |d| {
        Env::statuses(d, &["a"], StepStatus::WithYou)
    });
    assert_eq!(
        d.steps.iter().find(|s| s.key == "b").expect("b").status,
        StepStatus::Pending
    );
    let a = env.task(&id, "a");
    assert_eq!(a.status, TaskStatus::WaitingForInput);

    // The user talks to the agent; the orchestrator keeps out even after resuming the plan.
    env.sup
        .follow_up(&a.id, "One more thing.")
        .expect("follow up");
    env.plans.pause(&id, false).expect("resume");
    env.until(&id, "a waits again", |d| {
        Env::statuses(d, &["a"], StepStatus::WithYou)
            && env.task(&id, "a").status == TaskStatus::WaitingForInput
    });
    env.sup.finish(&a.id).expect("the user finishes");
    env.until(&id, "a checked", |d| {
        Env::statuses(d, &["a"], StepStatus::AwaitingMerge)
    });
}

#[test]
fn the_plan_carries_on_after_a_restart() {
    let env = setup(&["true"]);
    let id = env.plan("", 2);
    let o = outline(vec![(
        "M1",
        vec![
            step("a", "scenario=ok hold=1500", &[]),
            step("b", "scenario=ok hold=1500", &[]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");

    // AAOP restarts while both agents work: new services over the same database.
    let (sup, verifier, plans) = services(&env.db, &env.dir.path().join("data"));
    sup.recover().expect("recover");
    let deadline = Instant::now() + TIMEOUT;
    loop {
        plans.reconcile(&id).expect("reconcile");
        let d = plans.detail(&id).expect("detail");
        let busy = d
            .steps
            .iter()
            .filter_map(|s| s.task_id.as_deref())
            .any(|t| verifier.is_running(t));
        if Env::statuses(&d, &["a", "b"], StepStatus::AwaitingMerge) && !busy {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "{:?}",
            d.steps.iter().map(|s| s.status).collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(60));
    }
}

#[test]
fn cancelling_stops_the_agents_and_cancels_what_is_left() {
    let env = setup(&["true"]);
    let id = env.plan("", 1);
    let o = outline(vec![(
        "M1",
        vec![
            step("a", "scenario=hang", &[]),
            step("b", "scenario=ok", &[]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    let d = env.plans.cancel(&id).expect("cancel");
    assert_eq!(d.plan.status, PlanStatus::Cancelled);
    assert!(d.steps.iter().all(|s| s.status == StepStatus::Cancelled));
    assert_eq!(env.task(&id, "a").status, TaskStatus::Cancelled);
    // The running agent was stopped, not left behind.
    let a = env.task(&id, "a");
    let session_id = env
        .db
        .with(|c| {
            aaop_desktop_lib::infrastructure::database::sessions::primary_session_id(c, &a.id)
        })
        .expect("q")
        .expect("session");
    let deadline = Instant::now() + TIMEOUT;
    loop {
        let s = env
            .db
            .with(|c| aaop_desktop_lib::infrastructure::database::sessions::get(c, &session_id))
            .expect("session");
        if s.status.is_terminal() {
            break;
        }
        assert!(Instant::now() < deadline, "{:?}", s.status);
        std::thread::sleep(Duration::from_millis(60));
    }
    assert_eq!(env.task(&id, "b").status, TaskStatus::Cancelled);
}

#[test]
fn imported_documents_and_the_brief_are_committed_on_the_plan_branch_only() {
    let env = setup(&["true"]);
    let main_before = git(&env.repo, &["rev-parse", "main"]);
    let outside = tempfile::tempdir().expect("tmp");
    let a = outside.path().join("spec.md");
    let b_dir = outside.path().join("more");
    std::fs::create_dir(&b_dir).expect("dir");
    let b = b_dir.join("spec.md");
    std::fs::write(&a, "# Spec A\n").expect("a");
    std::fs::write(&b, "# Spec B\n").expect("b");
    let plan = env
        .plans
        .create(NewPlan {
            project_id: env.project_id.clone(),
            title: "Two specs".into(),
            documents: vec![
                a.to_string_lossy().into_owned(),
                b.to_string_lossy().into_owned(),
            ],
            brief: "Keep it small.".into(),
            provider: Provider::ClaudeCode,
            max_parallel: 2,
            max_auto_retries: 2,
            review_enabled: false,
            auto_accept_unchecked: true,
            auto_merge: false,
            final_review: true,
        })
        .expect("plan");
    assert_eq!(
        plan.documents,
        [
            "docs/plan/spec.md",
            "docs/plan/spec-2.md",
            "docs/plan/BRIEF.md"
        ]
    );
    let branch = plan.branch_name.clone().expect("branch");
    let tree = PathBuf::from(plan.worktree_path.clone().expect("tree"));
    assert_eq!(
        std::fs::read_to_string(tree.join("docs/plan/spec-2.md")).expect("b"),
        "# Spec B\n"
    );
    assert!(
        std::fs::read_to_string(tree.join("docs/plan/BRIEF.md"))
            .expect("brief")
            .contains("Keep it small.")
    );
    assert_eq!(git(&tree, &["status", "--porcelain"]), "", "committed");
    assert_eq!(
        git(&env.repo, &["log", "--format=%s", "-1", &branch]),
        "Plan documents: Two specs"
    );
    assert_eq!(
        git(&env.repo, &["rev-parse", "main"]),
        main_before,
        "main is never touched"
    );

    // The first step starts from the plan branch, so its agent can read the documents.
    let o = outline(vec![("M1", vec![step("a", "scenario=ok", &[])])]);
    env.plans.save_outline(&plan.id, &o).expect("save");
    env.plans.approve(&plan.id).expect("approve");
    env.until(&plan.id, "a checked", |d| {
        Env::statuses(d, &["a"], StepStatus::AwaitingMerge)
    });
    let a_tree = PathBuf::from(env.task(&plan.id, "a").worktree_path.expect("worktree"));
    assert!(a_tree.join("docs/plan/spec.md").is_file());
}

#[test]
fn a_plan_needs_documents_or_a_description() {
    let env = setup(&[]);
    let base = NewPlan {
        project_id: env.project_id.clone(),
        title: "Nothing".into(),
        documents: vec![],
        brief: "   ".into(),
        provider: Provider::ClaudeCode,
        max_parallel: 2,
        max_auto_retries: 2,
        review_enabled: false,
        auto_accept_unchecked: true,
        auto_merge: false,
        final_review: true,
    };
    assert!(env.plans.create(base.clone()).is_err());
    let missing = NewPlan {
        documents: vec!["/nowhere/at/all.md".into()],
        ..base.clone()
    };
    assert!(env.plans.create(missing).is_err());
    let brief_only = env
        .plans
        .create(NewPlan {
            brief: "A to-do list app.".into(),
            ..base
        })
        .expect("a description is enough");
    assert_eq!(brief_only.documents, ["docs/plan/BRIEF.md"]);
    let prompt = aaop_desktop_lib::application::plans::planner_prompt(&brief_only);
    assert!(prompt.contains("A to-do list app."));
    assert!(prompt.contains("Design the solution from this description"));
}

#[test]
fn a_plan_can_start_a_brand_new_project() {
    let env = setup(&["true"]);
    let parent = tempfile::tempdir().expect("tmp");
    let path = aaop_desktop_lib::application::projects::create_folder(
        &parent.path().to_string_lossy(),
        "word-app",
    )
    .expect("new folder");
    let project = env
        .db
        .with(|c| project_service::add(c, &path))
        .expect("project");
    assert!(project.is_git);
    env.db
        .with(|conn| {
            verification::save_command(
                conn,
                &project.id,
                &VerificationCommandInput {
                    id: None,
                    name: "check".into(),
                    executable: "true".into(),
                    args: vec![],
                    relative_cwd: ".".into(),
                    timeout_seconds: 30,
                    required: true,
                    run_at: Default::default(),
                },
            )
        })
        .expect("preset");
    let plan = env
        .plans
        .create(NewPlan {
            project_id: project.id.clone(),
            title: "Word app".into(),
            documents: vec![],
            brief: "Write a.txt.".into(),
            provider: Provider::ClaudeCode,
            max_parallel: 1,
            max_auto_retries: 2,
            review_enabled: false,
            auto_accept_unchecked: true,
            auto_merge: false,
            final_review: true,
        })
        .expect("plan");
    let o = outline(vec![(
        "M1",
        vec![step("a", "scenario=ok write=a.txt", &[])],
    )]);
    env.plans.save_outline(&plan.id, &o).expect("save");
    env.plans.approve(&plan.id).expect("approve");
    env.until(&plan.id, "a checked", |d| {
        Env::statuses(d, &["a"], StepStatus::AwaitingMerge)
    });
    let d = env
        .plans
        .merge_step(&env.step_id(&plan.id, "a"))
        .expect("merge");
    let tree = PathBuf::from(d.plan.worktree_path.clone().expect("tree"));
    assert!(tree.join("a.txt").is_file() && tree.join("docs/plan/BRIEF.md").is_file());
}

#[test]
fn discussing_the_draft_continues_the_planning_conversation() {
    let env = setup(&[]);
    let first = outline(vec![(
        "M1",
        vec![step("a", "first", &[]), step("b", "second", &[])],
    )]);
    std::fs::write(
        env.repo.join("aaop-plan.json"),
        serde_json::to_string(&first).expect("json"),
    )
    .expect("plan file");
    git(&env.repo, &["add", "aaop-plan.json"]);
    git(&env.repo, &["commit", "-q", "-m", "plan fixture"]);
    let id = env.plan("scenario=plan", 2);
    env.plans.start_drafting(&id).expect("draft");
    let d = env.until(&id, "the proposal", |d| d.plan.status == PlanStatus::Draft);
    assert_eq!(
        d.messages.len(),
        1,
        "the first proposal is in the discussion"
    );
    assert_eq!(
        d.messages[0].note.as_deref(),
        Some("Proposed 1 milestone(s), 2 step(s)")
    );
    let first_session = d.plan.planner_session_id.clone().expect("planner");

    // The agent merges the two steps (its next plan block, from the plan worktree).
    let tree = PathBuf::from(d.plan.worktree_path.clone().expect("tree"));
    let merged = outline(vec![(
        "M1",
        vec![step("ab", "both", &[]), step("c", "docs", &["ab"])],
    )]);
    std::fs::write(
        tree.join("aaop-plan.json"),
        serde_json::to_string(&merged).expect("json"),
    )
    .expect("revision");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let argv_name = format!("aaop-discuss-argv-{}-{nanos}.txt", std::process::id());
    let sent = env
        .plans
        .discuss(
            &id,
            &format!("Merge a and b. scenario=plan argv={argv_name}"),
        )
        .expect("discuss");
    assert_eq!(sent.plan.status, PlanStatus::Drafting);
    assert!(
        env.plans.discuss(&id, "again").is_err(),
        "one message at a time"
    );
    let d = env.until(&id, "the revision", |d| d.plan.status == PlanStatus::Draft);
    let keys: Vec<&str> = d.steps.iter().map(|s| s.key.as_str()).collect();
    assert_eq!(keys, ["ab", "c"]);
    assert_eq!(d.messages.len(), 3);
    assert_eq!(d.messages[1].role, "user");
    assert_eq!(
        d.messages[1].text,
        format!("Merge a and b. scenario=plan argv={argv_name}")
    );
    assert_eq!(
        d.messages[2].note.as_deref(),
        Some("Updated the plan: +2 steps, −2 removed")
    );
    assert_eq!(
        d.messages[2].text, "Here is the plan.",
        "the plan block is not repeated"
    );
    let path = std::env::temp_dir().join(&argv_name);
    let argv = std::fs::read_to_string(&path).expect("argv");
    let _ = std::fs::remove_file(&path);
    let lines: Vec<&str> = argv.lines().collect();
    let at = lines
        .iter()
        .position(|l| *l == "--resume")
        .expect("--resume");
    let previous = env
        .db
        .with(|c| aaop_desktop_lib::infrastructure::database::sessions::get(c, &first_session))
        .expect("session");
    assert_eq!(Some(lines[at + 1]), previous.provider_session_id.as_deref());
    assert!(
        argv.contains("\"key\": \"a\""),
        "the current outline goes with the message"
    );

    // A question: an answer, and the outline stays.
    env.plans
        .discuss(&id, "Why is c last? scenario=ok")
        .expect("ask");
    let d = env.until(&id, "the answer", |d| d.plan.status == PlanStatus::Draft);
    assert_eq!(d.messages.len(), 5);
    assert_eq!(d.messages[4].note, None);
    assert_eq!(d.steps.len(), 2);

    // Once approved, the plan is no longer discussed.
    env.plans.approve(&id).expect("approve");
    assert!(env.plans.discuss(&id, "more").is_err());
}

#[test]
fn without_a_conversation_to_continue_the_agent_starts_over_with_the_outline() {
    let env = setup(&[]);
    let first = outline(vec![("M1", vec![step("a", "first", &[])])]);
    std::fs::write(
        env.repo.join("aaop-plan.json"),
        serde_json::to_string(&first).expect("json"),
    )
    .expect("plan file");
    git(&env.repo, &["add", "aaop-plan.json"]);
    git(&env.repo, &["commit", "-q", "-m", "plan fixture"]);
    let id = env.plan("scenario=plan", 2);
    env.plans.start_drafting(&id).expect("draft");
    let d = env.until(&id, "the proposal", |d| d.plan.status == PlanStatus::Draft);
    // The earlier conversation cannot be continued (no provider session recorded).
    let planner = d.plan.planner_session_id.clone().expect("planner");
    env.db
        .with(|c| {
            c.execute(
                "UPDATE agent_sessions SET provider_session_id = NULL WHERE id = ?1",
                [&planner],
            )?;
            Ok(())
        })
        .expect("forget");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let argv_name = format!("aaop-fresh-argv-{}-{nanos}.txt", std::process::id());
    env.plans
        .discuss(&id, &format!("Add a step. scenario=plan argv={argv_name}"))
        .expect("discuss");
    env.until(&id, "the revision", |d| d.plan.status == PlanStatus::Draft);
    let path = std::env::temp_dir().join(&argv_name);
    let argv = std::fs::read_to_string(&path).expect("argv");
    let _ = std::fs::remove_file(&path);
    assert!(!argv.lines().any(|l| l == "--resume"));
    assert!(
        argv.contains("You are planning the implementation"),
        "the documents again"
    );
    assert!(argv.contains("Add a step."), "with the request");
    assert!(argv.contains("\"key\": \"a\""), "and the current outline");
}

#[test]
fn a_step_gets_full_handoffs_from_direct_dependencies_and_summaries_from_earlier_ones() {
    let env = setup(&["true"]);
    let main_before = git(&env.repo, &["rev-parse", "main"]);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let argv_name = format!("aaop-handoff-argv-{}-{nanos}.txt", std::process::id());
    let id = env.plan("", 1);
    let o = outline(vec![(
        "M1",
        vec![
            step("a", "scenario=checkpoint write=a.txt", &[]),
            step("b", "scenario=checkpoint write=b.txt", &["a"]),
            step("c", &format!("scenario=ok argv={argv_name}"), &["b"]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    for key in ["a", "b"] {
        env.until(&id, "checked", |d| {
            Env::statuses(d, &[key], StepStatus::AwaitingMerge)
        });
        env.plans.merge_step(&env.step_id(&id, key)).expect("merge");
    }
    let d = env.until(&id, "c checked", |d| {
        Env::statuses(d, &["c"], StepStatus::AwaitingMerge)
    });
    let branch = d.plan.branch_name.clone().expect("branch");
    let c_tree = PathBuf::from(env.task(&id, "c").worktree_path.expect("c worktree"));
    let b_note = std::fs::read_to_string(c_tree.join("docs/plan/handoffs/b.md")).expect("b note");
    assert!(c_tree.join("docs/plan/handoffs/a.md").is_file());
    assert!(b_note.contains("# Handoff: Step b (b)"));
    assert!(b_note.contains("## Files changed\nb.txt"));
    assert!(b_note.contains("parser handles empty input (reported by the agent, unverified)"));
    assert!(b_note.contains("## Ruled out\n- the cache is stale"));
    assert!(b_note.contains("## Open questions\n- is the limit 10 or 20?"));
    assert!(b_note.contains("## Checks\n"));
    assert!(!b_note.contains("Last session"));
    let log = git(&env.repo, &["log", "--format=%s", &branch]);
    assert!(
        log.contains("Handoff: a") && log.contains("Handoff: b"),
        "{log}"
    );
    assert_eq!(git(&env.repo, &["rev-parse", "main"]), main_before);

    // C's prompt: B's full note, A's summary.
    let path = std::env::temp_dir().join(&argv_name);
    let argv = std::fs::read_to_string(&path).expect("argv");
    let _ = std::fs::remove_file(&path);
    assert!(argv.contains("What the steps before this one left for it:"));
    assert!(
        argv.contains("# Handoff: Step b (b)"),
        "the direct dependency in full"
    );
    assert!(
        !argv.contains("# Handoff: Step a (a)"),
        "the earlier step only as a summary"
    );
    assert!(argv.contains("Earlier steps this builds on indirectly:"));
    assert!(
        argv.contains("- Step a (`docs/plan/handoffs/a.md`): known: parser handles empty input")
    );
    assert!(argv.contains("Handoff notes of every merged step are in `docs/plan/handoffs/`."));
}

fn review_of(env: &Env, plan: &str, key: &str) -> serde_json::Value {
    env.detail(plan)
        .steps
        .into_iter()
        .find(|s| s.key == key)
        .and_then(|s| s.review)
        .unwrap_or_default()
}

fn retries_of(env: &Env, plan: &str, key: &str) -> i64 {
    env.detail(plan)
        .steps
        .into_iter()
        .find(|s| s.key == key)
        .map(|s| s.auto_retries_used)
        .unwrap_or_default()
}

#[test]
fn a_reviewer_approves_before_the_merge_gate_and_the_plan_branch_is_checked() {
    let env = setup(&["true"]);
    let id = env.plan_with("", 1, 2, true);
    let o = outline(vec![(
        "M1",
        vec![step("a", "scenario=ok write=a.txt review=approve", &[])],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    let d = env.until(&id, "a reviewed", |d| {
        Env::statuses(d, &["a"], StepStatus::AwaitingMerge)
    });
    let a = d.steps.iter().find(|s| s.key == "a").expect("a");
    assert_eq!(review_of(&env, &id, "a")["verdict"], "approve");
    assert!(
        a.status_reason
            .as_deref()
            .unwrap_or("")
            .contains("the reviewer approved")
    );
    let reviewer = env
        .db
        .with(|c| {
            aaop_desktop_lib::infrastructure::database::sessions::get(
                c,
                a.review_session_id.as_deref().expect("reviewer"),
            )
        })
        .expect("session");
    assert_eq!(
        reviewer.working_directory.clone(),
        env.task(&id, "a").worktree_path,
        "the reviewer reads the step's worktree"
    );

    // The hidden checks task is not a task in the list.
    let checks_id = d.plan.integration_task_id.clone().expect("checks task");
    let listed = env
        .db
        .with(|c| tasks::list(c, &tasks::TaskFilter::default()))
        .expect("list");
    assert!(listed.iter().all(|t| t.id != checks_id));
    assert_eq!(
        env.db
            .with(|c| tasks::get(c, &checks_id))
            .expect("checks")
            .kind
            .as_str(),
        "integration"
    );

    env.plans.merge_step(&a.id).expect("merge");
    let d = env.until(&id, "milestone review", |d| {
        d.plan.status == PlanStatus::MilestoneReview
    });
    assert_eq!(d.milestones[0].check_status.as_deref(), Some("passed"));
    assert!(
        d.plan
            .status_reason
            .as_deref()
            .unwrap_or("")
            .contains("passes its checks")
    );
}

#[test]
fn requested_changes_are_retried_automatically_then_approved() {
    let env = setup(&["true"]);
    let id = env.plan_with("", 1, 2, true);
    let o = outline(vec![(
        "M1",
        vec![step(
            "a",
            "scenario=ok write=a.txt review=changes-once",
            &[],
        )],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    env.until(&id, "a approved after a retry", |d| {
        Env::statuses(d, &["a"], StepStatus::AwaitingMerge)
    });
    assert_eq!(retries_of(&env, &id, "a"), 1);
    assert_eq!(review_of(&env, &id, "a")["verdict"], "approve");
}

#[test]
fn when_retries_run_out_the_user_fixes_or_merges_anyway() {
    let env = setup(&["true"]);
    let id = env.plan_with("", 1, 1, true);
    let o = outline(vec![(
        "M1",
        vec![step("a", "scenario=ok write=a.txt review=changes", &[])],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    let d = env.until(&id, "a needs the user", |d| {
        Env::statuses(d, &["a"], StepStatus::NeedsYou)
    });
    let a = d.steps.iter().find(|s| s.key == "a").expect("a");
    assert_eq!(a.auto_retries_used, 1);
    assert!(
        a.status_reason
            .as_deref()
            .unwrap_or("")
            .contains("asked for changes")
    );
    assert_eq!(
        review_of(&env, &id, "a")["findings"][0]["summary"],
        "fake finding"
    );
    // Merge anyway: the checks passed.
    env.plans.merge_step(&a.id).expect("merge anyway");
    assert_eq!(env.step_status(&id, "a"), StepStatus::Merged);
}

#[test]
fn asking_the_agent_to_fix_findings_spends_no_retry() {
    let env = setup(&["true"]);
    let id = env.plan_with("", 1, 0, true);
    let o = outline(vec![(
        "M1",
        vec![step("a", "scenario=ok review=changes", &[])],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    let d = env.until(&id, "a needs the user", |d| {
        Env::statuses(d, &["a"], StepStatus::NeedsYou)
    });
    let a = d.steps.iter().find(|s| s.key == "a").expect("a");
    let fixed = env.plans.fix_step(&a.id).expect("fix");
    let a = fixed.steps.iter().find(|s| s.key == "a").expect("a");
    assert_eq!(a.status, StepStatus::Running);
    assert_eq!(a.auto_retries_used, 0);
    assert_eq!(a.review, None, "the new work gets a new review");
    env.until(&id, "reviewed again", |d| {
        Env::statuses(d, &["a"], StepStatus::NeedsYou)
    });
}

#[test]
fn failed_checks_are_retried_with_the_failure_and_pass() {
    let env = setup(&["test", "-f", "ok.txt"]);
    let id = env.plan_with("", 1, 2, false);
    let o = outline(vec![(
        "M1",
        vec![step("a", "scenario=ok write_on_retry=ok.txt", &[])],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    env.until(&id, "a passes after a retry", |d| {
        Env::statuses(d, &["a"], StepStatus::AwaitingMerge)
    });
    assert_eq!(retries_of(&env, &id, "a"), 1);
}

#[test]
fn without_retries_a_failed_step_waits_for_the_user() {
    let env = setup(&["test", "-f", "ok.txt"]);
    let id = env.plan_with("", 1, 0, false);
    let o = outline(vec![(
        "M1",
        vec![step("a", "scenario=ok write_on_retry=ok.txt", &[])],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    env.until(&id, "a needs the user", |d| {
        Env::statuses(d, &["a"], StepStatus::NeedsYou)
    });
    assert_eq!(retries_of(&env, &id, "a"), 0);
    assert_eq!(env.task(&id, "a").status, TaskStatus::Failed);
}

#[test]
fn a_conflict_goes_back_to_the_agent_while_retries_are_left() {
    let env = setup(&["true"]);
    let id = env.plan_with("", 2, 2, false);
    let o = outline(vec![(
        "M1",
        vec![
            step("a", "scenario=ok write=same.txt", &[]),
            step("b", "scenario=ok write=same.txt", &[]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    env.until(&id, "both checked", |d| {
        Env::statuses(d, &["a", "b"], StepStatus::AwaitingMerge)
    });
    env.plans
        .merge_step(&env.step_id(&id, "a"))
        .expect("merge a");
    let d = env
        .plans
        .merge_step(&env.step_id(&id, "b"))
        .expect("merge b");
    let b = d.steps.iter().find(|s| s.key == "b").expect("b");
    assert_eq!(b.status, StepStatus::Running, "resolving at once");
    assert_eq!(b.auto_retries_used, 1);
    assert!(
        b.status_reason
            .as_deref()
            .unwrap_or("")
            .contains("conflicts with the plan branch")
    );
}

#[test]
fn a_milestone_whose_merged_steps_break_the_checks_waits_for_the_user() {
    // Each step alone passes; together they fail.
    let env = setup(&["test", "!", "-f", "x.txt", "-o", "!", "-f", "y.txt"]);
    let id = env.plan_with("", 2, 0, false);
    let o = outline(vec![(
        "M1",
        vec![
            step("x", "scenario=ok write=x.txt", &[]),
            step("y", "scenario=ok write=y.txt", &[]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    env.until(&id, "both checked", |d| {
        Env::statuses(d, &["x", "y"], StepStatus::AwaitingMerge)
    });
    env.plans
        .merge_step(&env.step_id(&id, "x"))
        .expect("merge x");
    env.plans
        .merge_step(&env.step_id(&id, "y"))
        .expect("merge y");
    let d = env.until(&id, "milestone review", |d| {
        d.plan.status == PlanStatus::MilestoneReview
    });
    assert_eq!(d.milestones[0].check_status.as_deref(), Some("failed"));
    assert!(
        d.plan
            .status_reason
            .as_deref()
            .unwrap_or("")
            .contains("fails its checks")
    );

    // Re-run: still failing. Approving anyway is the user's call.
    env.plans.recheck_milestone(&id).expect("recheck");
    let d = env.until(&id, "milestone review again", |d| {
        d.plan.status == PlanStatus::MilestoneReview
    });
    assert_eq!(d.milestones[0].check_status.as_deref(), Some("failed"));
    let done = env.plans.approve_milestone(&id).expect("approve anyway");
    assert_eq!(done.plan.status, PlanStatus::Done);
}

#[test]
fn a_check_that_writes_a_cache_is_still_evidence_and_caches_stay_off_the_plan_branch() {
    // The check leaves litter behind, as `python -m unittest` leaves __pycache__ (ADR-023).
    let env = setup(&["touch", ".DS_Store"]);
    let id = env.plan("", 1);
    let o = outline(vec![(
        "M1",
        vec![step("a", "scenario=ok write=a.txt", &[])],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    env.until(&id, "a checked", |d| {
        Env::statuses(d, &["a"], StepStatus::AwaitingMerge)
    });
    assert_eq!(
        env.task(&id, "a").status,
        TaskStatus::Succeeded,
        "not a mutated artifact"
    );
    let a_tree = PathBuf::from(env.task(&id, "a").worktree_path.expect("worktree"));
    assert!(a_tree.join(".DS_Store").is_file(), "the check did write it");
    let d = env.plans.merge_step(&env.step_id(&id, "a")).expect("merge");
    let branch = d.plan.branch_name.clone().expect("branch");
    let files = git(&env.repo, &["ls-tree", "-r", "--name-only", &branch]);
    assert!(files.contains("a.txt"));
    assert!(!files.contains(".DS_Store"), "{files}");
}

#[test]
fn without_checks_the_reviewer_still_looks_and_the_user_accepts() {
    let env = setup(&[]);
    let id = env.plan_with("", 1, 2, true);
    let mut off = settings(1, 2, true);
    off.auto_accept_unchecked = false;
    env.plans
        .update_settings(&id, &off)
        .expect("auto accept off");
    let o = outline(vec![(
        "M1",
        vec![step("a", "scenario=ok write=a.txt review=approve", &[])],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    let d = env.until(&id, "a reviewed", |d| {
        Env::statuses(d, &["a"], StepStatus::NeedsYou)
            && d.steps.iter().any(|s| s.key == "a" && s.review.is_some())
    });
    let a = d.steps.iter().find(|s| s.key == "a").expect("a");
    assert_eq!(review_of(&env, &id, "a")["verdict"], "approve");
    assert!(
        a.status_reason
            .as_deref()
            .unwrap_or("")
            .contains("No checks are set up; the reviewer approved")
    );
    let reviewer = a.review_session_id.clone().expect("reviewer");
    let task = env.task(&id, "a");
    assert_eq!(task.status, TaskStatus::CompletedUnverified);
    assert!(env.plans.merge_step(&a.id).is_err(), "no evidence yet");

    // Who pressed Finish is recorded.
    let notes: Vec<String> = env
        .db
        .with(|c| {
            let mut stmt = c.prepare("SELECT payload_json FROM task_events WHERE task_id = ?1")?;
            let rows = stmt.query_map([&task.id], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .expect("events");
    assert!(
        notes
            .iter()
            .any(|n| n.contains("finished by AAOP for the plan")),
        "{notes:?}"
    );
    assert!(!notes.iter().any(|n| n.contains("finished by you")));

    // The user accepts: the step goes to the merge gate without a second review.
    env.verifier
        .accept_manual(&task.id, "Looked at it; fine.".into())
        .expect("accept");
    let d = env.until(&id, "a mergeable", |d| {
        Env::statuses(d, &["a"], StepStatus::AwaitingMerge)
    });
    let a = d.steps.iter().find(|s| s.key == "a").expect("a");
    assert_eq!(a.review_session_id.as_deref(), Some(reviewer.as_str()));
    env.plans.merge_step(&a.id).expect("merge");
}

#[test]
fn without_checks_requested_changes_are_still_retried() {
    let env = setup(&[]);
    let id = env.plan_with("", 1, 2, true);
    let o = outline(vec![(
        "M1",
        vec![step(
            "a",
            "scenario=ok write=a.txt review=changes-once",
            &[],
        )],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    env.until(&id, "a approved after a retry", |d| {
        d.steps.iter().any(|s| {
            s.key == "a"
                && s.status == StepStatus::NeedsYou
                && s.review.as_ref().is_some_and(|r| r["verdict"] == "approve")
        })
    });
    assert_eq!(retries_of(&env, &id, "a"), 1);
}

#[test]
fn plan_sessions_get_short_titles() {
    let env = setup(&["true"]);
    let first = outline(vec![(
        "M1",
        vec![step("a", "scenario=ok review=approve", &[])],
    )]);
    std::fs::write(
        env.repo.join("aaop-plan.json"),
        serde_json::to_string(&first).expect("json"),
    )
    .expect("plan file");
    git(&env.repo, &["add", "aaop-plan.json"]);
    git(&env.repo, &["commit", "-q", "-m", "plan fixture"]);
    let id = env.plan_with("scenario=plan", 1, 0, true);
    env.plans.start_drafting(&id).expect("draft");
    env.until(&id, "the proposal", |d| d.plan.status == PlanStatus::Draft);
    env.plans
        .discuss(&id, "Looks good? scenario=ok")
        .expect("discuss");
    let d = env.until(&id, "the answer", |d| d.plan.status == PlanStatus::Draft);
    env.plans.approve(&id).expect("approve");
    let d2 = env.until(&id, "a reviewed", |d| {
        Env::statuses(d, &["a"], StepStatus::AwaitingMerge)
    });
    let title = |sid: &str| {
        env.db
            .with(|c| aaop_desktop_lib::infrastructure::database::sessions::get(c, sid))
            .expect("session")
            .title
            .unwrap_or_default()
    };
    let planner = d
        .messages
        .iter()
        .find(|m| m.role == "agent")
        .and_then(|m| m.session_id.clone())
        .expect("planner");
    assert_eq!(title(&planner), "Planning: Build it");
    assert_eq!(
        title(d.plan.planner_session_id.as_deref().expect("discussion")),
        "Plan discussion: Build it"
    );
    let reviewer = d2.steps[0].review_session_id.clone().expect("reviewer");
    assert_eq!(title(&reviewer), "Review: Step a");
}

fn settings(
    parallel: i64,
    retries: i64,
    review: bool,
) -> aaop_desktop_lib::domain::plan::PlanSettings {
    aaop_desktop_lib::domain::plan::PlanSettings {
        max_parallel: parallel,
        max_auto_retries: retries,
        review_enabled: review,
        auto_accept_unchecked: true,
        auto_merge: false,
        final_review: true,
    }
}

#[test]
fn settings_change_after_the_plan_is_created() {
    let env = setup(&["true"]);
    let id = env.plan_with("", 1, 0, false);
    let o = outline(vec![(
        "M1",
        vec![
            step("a", "scenario=ok hold=1500", &[]),
            step("b", "scenario=ok hold=1500", &[]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    let d = env.plans.approve(&id).expect("approve");
    assert_eq!(
        d.steps
            .iter()
            .filter(|s| s.status == StepStatus::Running)
            .count(),
        1
    );

    // More at a time: the waiting step starts at once.
    let d = env
        .plans
        .update_settings(&id, &settings(2, 1, false))
        .expect("update");
    assert_eq!(d.plan.max_parallel, 2);
    assert_eq!(d.plan.max_auto_retries, 1);
    assert!(
        Env::statuses(&d, &["a", "b"], StepStatus::Running),
        "{:?}",
        d.steps.iter().map(|s| s.status).collect::<Vec<_>>()
    );

    assert!(
        env.plans
            .update_settings(&id, &settings(0, 1, false))
            .is_err()
    );
    assert!(
        env.plans
            .update_settings(&id, &settings(2, 11, false))
            .is_err()
    );
    env.plans.cancel(&id).expect("cancel");
    assert!(
        env.plans
            .update_settings(&id, &settings(2, 1, false))
            .is_err(),
        "an ended plan"
    );
}

#[test]
fn turning_the_reviewer_off_sends_checked_steps_straight_to_the_merge_gate() {
    let env = setup(&["true"]);
    let id = env.plan_with("", 1, 2, true);
    env.plans
        .update_settings(&id, &settings(1, 2, false))
        .expect("reviewer off");
    let o = outline(vec![(
        "M1",
        vec![step("a", "scenario=ok review=changes", &[])],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    let d = env.until(&id, "a checked", |d| {
        Env::statuses(d, &["a"], StepStatus::AwaitingMerge)
    });
    assert!(d.steps[0].review.is_none() && d.steps[0].review_session_id.is_none());
}

#[test]
fn without_retries_set_a_new_plan_gets_three() {
    let plan: aaop_desktop_lib::domain::plan::NewPlan = serde_json::from_value(serde_json::json!({
        "projectId": "p", "title": "t", "brief": "b"
    }))
    .expect("input");
    assert_eq!(plan.max_auto_retries, 3);
    assert!(plan.review_enabled);
}

fn task_notes(env: &Env, task_id: &str) -> Vec<String> {
    env.db
        .with(|c| {
            let mut stmt = c.prepare("SELECT payload_json FROM task_events WHERE task_id = ?1")?;
            let rows = stmt.query_map([task_id], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })
        .expect("events")
}

fn automated(
    env: &Env,
    id: &str,
    accept: bool,
    merge: bool,
    parallel: i64,
    retries: i64,
    review: bool,
) {
    let mut s = settings(parallel, retries, review);
    s.auto_accept_unchecked = accept;
    s.auto_merge = merge;
    // The M9.3 behaviour: AAOP may approve the last milestone too.
    s.final_review = false;
    env.plans.update_settings(id, &s).expect("settings");
}

#[test]
fn without_checks_a_step_the_reviewer_approved_is_accepted_by_aaop() {
    let env = setup(&[]);
    let id = env.plan_with("", 1, 2, true);
    let o = outline(vec![(
        "M1",
        vec![step("a", "scenario=ok write=a.txt review=approve", &[])],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    env.until(&id, "a mergeable", |d| {
        Env::statuses(d, &["a"], StepStatus::AwaitingMerge)
    });
    let task = env.task(&id, "a");
    assert_eq!(task.status, TaskStatus::AcceptedManual);
    assert!(
        task_notes(&env, &task.id)
            .iter()
            .any(|n| n.contains("accepted by AAOP for the plan")),
    );
}

#[test]
fn without_checks_and_without_a_reviewer_the_step_waits_for_the_user() {
    let env = setup(&[]);
    let id = env.plan_with("", 1, 2, false);
    let o = outline(vec![(
        "M1",
        vec![step("a", "scenario=ok write=a.txt", &[])],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    env.until(&id, "a waits", |d| {
        Env::statuses(d, &["a"], StepStatus::NeedsYou)
    });
    std::thread::sleep(std::time::Duration::from_millis(300));
    env.plans.reconcile(&id).expect("reconcile");
    assert_eq!(env.task(&id, "a").status, TaskStatus::CompletedUnverified);
}

#[test]
fn merge_automatically_runs_the_plan_to_the_end() {
    let env = setup(&["true"]);
    let id = env.plan_with("", 1, 0, false);
    automated(&env, &id, true, true, 1, 0, false);
    let o = outline(vec![
        ("M1", vec![step("a", "scenario=ok write=a.txt", &[])]),
        ("M2", vec![step("b", "scenario=ok write=b.txt", &["a"])]),
    ]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    let d = env.until(&id, "plan done", |d| d.plan.status == PlanStatus::Done);
    assert!(Env::statuses(&d, &["a", "b"], StepStatus::Merged));
    assert!(d.milestones.iter().all(|m| m.approved_at.is_some()));
    let a = d.steps.iter().find(|s| s.key == "a").expect("a");
    assert!(
        a.status_reason
            .as_deref()
            .unwrap_or("")
            .contains("Merged by AAOP")
    );
}

#[test]
fn merge_automatically_stops_when_the_plan_branch_fails_its_checks() {
    let env = setup(&["test", "!", "-f", "x.txt", "-o", "!", "-f", "y.txt"]);
    let id = env.plan_with("", 2, 0, false);
    automated(&env, &id, true, true, 2, 0, false);
    let o = outline(vec![(
        "M1",
        vec![
            step("x", "scenario=ok write=x.txt", &[]),
            step("y", "scenario=ok write=y.txt", &[]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    let d = env.until(&id, "milestone review", |d| {
        d.plan.status == PlanStatus::MilestoneReview
            && d.milestones[0].check_status.as_deref() == Some("failed")
    });
    assert!(Env::statuses(&d, &["x", "y"], StepStatus::Merged));
    env.plans.reconcile(&id).expect("reconcile");
    assert_eq!(env.detail(&id).plan.status, PlanStatus::MilestoneReview);
}

#[test]
fn merge_automatically_stops_at_a_conflict() {
    let env = setup(&["true"]);
    let id = env.plan_with("", 2, 0, false);
    automated(&env, &id, true, true, 2, 0, false);
    let o = outline(vec![(
        "M1",
        vec![
            step("a", "scenario=ok write=same.txt", &[]),
            step("b", "scenario=ok write=same.txt", &[]),
        ],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    let d = env.until(&id, "one merged, one conflict", |d| {
        let st: Vec<_> = d.steps.iter().map(|s| s.status).collect();
        st.contains(&StepStatus::Merged) && st.contains(&StepStatus::Conflict)
    });
    assert_eq!(d.plan.status, PlanStatus::Active);
}

#[test]
fn a_paused_plan_does_not_merge_automatically() {
    let env = setup(&["true"]);
    let id = env.plan_with("", 1, 0, false);
    let o = outline(vec![(
        "M1",
        vec![step("a", "scenario=ok write=a.txt", &[])],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    env.until(&id, "a checked", |d| {
        Env::statuses(d, &["a"], StepStatus::AwaitingMerge)
    });
    env.plans.pause(&id, true).expect("pause");
    automated(&env, &id, true, true, 1, 0, false);
    assert_eq!(env.step_status(&id, "a"), StepStatus::AwaitingMerge);
    env.plans.pause(&id, false).expect("resume");
    env.until(&id, "merged after resume", |d| {
        d.plan.status == PlanStatus::Done
    });
}

#[test]
fn with_final_review_the_last_milestone_waits_for_the_user() {
    let env = setup(&["true"]);
    let id = env.plan_with("", 1, 0, false);
    let mut s = settings(1, 0, false);
    s.auto_merge = true;
    env.plans.update_settings(&id, &s).expect("settings");
    let o = outline(vec![
        ("M1", vec![step("a", "scenario=ok write=a.txt", &[])]),
        ("M2", vec![step("b", "scenario=ok write=b.txt", &["a"])]),
    ]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    let d = env.until(&id, "the last milestone waits", |d| {
        d.plan.status == PlanStatus::MilestoneReview
            && Env::statuses(d, &["a", "b"], StepStatus::Merged)
    });
    assert!(
        d.milestones[0].approved_at.is_some(),
        "M1 was approved by AAOP"
    );
    assert!(d.milestones[1].approved_at.is_none());
    std::thread::sleep(Duration::from_millis(200));
    env.plans.reconcile(&id).expect("reconcile");
    assert_eq!(
        env.detail(&id).plan.status,
        PlanStatus::MilestoneReview,
        "still waiting"
    );
    let reason = env.detail(&id).plan.status_reason.unwrap_or_default();
    assert!(reason.contains("Final review by you"), "{reason}");
    let done = env.plans.approve_milestone(&id).expect("approve M2");
    assert_eq!(done.plan.status, PlanStatus::Done);
}

/// Runs a two-milestone plan to the end with AAOP merging and approving everything.
fn done_plan(env: &Env) -> String {
    let id = env.plan_with("", 1, 0, false);
    automated(env, &id, true, true, 1, 0, false);
    let o = outline(vec![
        ("M1 Base", vec![step("a", "scenario=ok write=a.txt", &[])]),
        (
            "M2 More",
            vec![step("b", "scenario=ok write=b.txt", &["a"])],
        ),
    ]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    env.until(&id, "plan done", |d| d.plan.status == PlanStatus::Done);
    id
}

#[test]
fn a_done_plan_reopens_with_new_milestones_on_the_same_branch() {
    let env = setup(&["true"]);
    let id = done_plan(&env);
    let before = env.detail(&id);
    let worktree = PathBuf::from(before.plan.worktree_path.clone().expect("worktree"));
    let task_a = env.task(&id, "a").id;
    // The planner answers with a copy of a finished milestone, a reused key and two new ones.
    let proposal = outline(vec![
        ("M1 Base", vec![step("a", "changed", &[])]),
        (
            "M3 Fix what the user found",
            vec![
                step("c", "scenario=ok write=c.txt", &["a"]),
                step("b", "reused key", &[]),
            ],
        ),
        (
            "M4 Export",
            vec![step("d", "scenario=ok write=d.txt", &["c"])],
        ),
    ]);
    std::fs::write(
        worktree.join("aaop-plan.json"),
        serde_json::to_string(&proposal).expect("json"),
    )
    .expect("plan file");

    assert!(env.plans.reopen(&id, "  ").is_err(), "feedback is required");
    let reopened = env
        .plans
        .reopen(&id, "scenario=plan The OCR misses dates; also add export.")
        .expect("reopen");
    assert_eq!(reopened.plan.status, PlanStatus::Drafting);
    assert_eq!(reopened.plan.round, 1);
    let d = env.until(&id, "the new milestones", |d| {
        d.plan.status == PlanStatus::Draft
    });
    let names: Vec<_> = d
        .milestones
        .iter()
        .map(|m| (m.name.as_str(), m.round))
        .collect();
    assert_eq!(
        names,
        [
            ("M1 Base", 0),
            ("M2 More", 0),
            ("M3 Fix what the user found", 1),
            ("M4 Export", 1)
        ]
    );
    let a = d.steps.iter().find(|s| s.key == "a").expect("a");
    assert_eq!(
        a.objective, "scenario=ok write=a.txt",
        "finished steps do not change"
    );
    assert_eq!(a.status, StepStatus::Merged);
    assert_eq!(
        d.steps.iter().filter(|s| s.key == "b").count(),
        1,
        "a finished key is not reused"
    );
    assert!(d.problems.is_empty(), "{:?}", d.problems);
    assert!(
        d.messages
            .iter()
            .any(|m| m.role == "user" && m.text.contains("OCR misses dates"))
    );
    assert!(d.messages.iter().any(|m| {
        m.note
            .as_deref()
            .unwrap_or("")
            .contains("Proposed 2 new milestone(s), 2 step(s)")
    }));

    // Editing the draft cannot touch the finished part.
    let edited = outline(vec![
        (
            "M3 Fix what the user found",
            vec![step("c", "scenario=ok write=c.txt", &["a"])],
        ),
        (
            "M4 Export",
            vec![step("d", "scenario=ok write=d.txt", &["c"])],
        ),
    ]);
    let d = env.plans.save_outline(&id, &edited).expect("save");
    assert_eq!(d.milestones.len(), 4);

    std::fs::remove_file(worktree.join("aaop-plan.json")).expect("remove fixture");
    let d = env.plans.approve(&id).expect("approve");
    assert_eq!(d.plan.status, PlanStatus::Active);
    assert_eq!(
        env.task(&id, "a").id,
        task_a,
        "finished steps keep their tasks"
    );
    let d = env.until(&id, "the plan is done again", |d| {
        d.plan.status == PlanStatus::Done
    });
    assert!(Env::statuses(&d, &["a", "b", "c", "d"], StepStatus::Merged));
    assert!(
        worktree.join("c.txt").exists()
            && worktree.join("d.txt").exists()
            && worktree.join("a.txt").exists()
    );
}

#[test]
fn a_reopening_can_be_dropped_and_needs_the_worktree() {
    let env = setup(&["true"]);
    let id = done_plan(&env);
    let worktree = PathBuf::from(
        env.detail(&id)
            .plan
            .worktree_path
            .clone()
            .expect("worktree"),
    );
    let proposal = outline(vec![(
        "M3 Extra",
        vec![step("c", "scenario=ok write=c.txt", &["a"])],
    )]);
    std::fs::write(
        worktree.join("aaop-plan.json"),
        serde_json::to_string(&proposal).expect("json"),
    )
    .expect("plan file");
    env.plans
        .reopen(&id, "scenario=plan add an extra")
        .expect("reopen");
    assert!(
        env.plans.discard_reopen(&id).is_err(),
        "not while the planner answers"
    );
    env.until(&id, "the draft", |d| d.plan.status == PlanStatus::Draft);
    let d = env.plans.discard_reopen(&id).expect("discard");
    assert_eq!(d.plan.status, PlanStatus::Done);
    assert_eq!(d.plan.round, 0);
    assert_eq!(d.milestones.len(), 2);
    assert!(d.milestones.iter().all(|m| m.approved_at.is_some()));
    assert!(env.plans.discard_reopen(&id).is_err());

    std::fs::remove_dir_all(&worktree).expect("remove worktree");
    let err = env
        .plans
        .reopen(&id, "scenario=plan again")
        .expect_err("no worktree");
    assert!(err.to_string().contains("worktree is gone"), "{err}");
}

#[test]
fn a_milestone_gate_preset_runs_on_the_plan_branch_but_not_on_steps() {
    // Steps pass the quick check; the end-to-end check (gate only) fails until both files exist.
    let env = setup(&["true"]);
    env.db
        .with(|conn| {
            verification::save_command(
                conn,
                &env.project_id,
                &VerificationCommandInput {
                    id: None,
                    name: "e2e".into(),
                    executable: "false".into(),
                    args: vec![],
                    relative_cwd: ".".into(),
                    timeout_seconds: 30,
                    required: true,
                    run_at: aaop_desktop_lib::domain::entities::RunAt::MilestoneGate,
                },
            )
        })
        .expect("gate preset");
    let id = env.plan_with("", 1, 0, false);
    let o = outline(vec![(
        "M1",
        vec![step("x", "scenario=ok write=x.txt", &[])],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    env.until(&id, "x checked", |d| {
        Env::statuses(d, &["x"], StepStatus::AwaitingMerge)
    });
    let task = env.task(&id, "x").id;
    let runs = env
        .db
        .with(|c| {
            let mut stmt =
                c.prepare("SELECT command_name FROM verification_runs WHERE task_id = ?1")?;
            let names = stmt
                .query_map([task], |r| r.get::<_, String>(0))?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(names)
        })
        .expect("runs");
    assert_eq!(
        runs,
        ["check"],
        "the step does not run the end-to-end preset"
    );
    env.plans.merge_step(&env.step_id(&id, "x")).expect("merge");
    let d = env.until(&id, "milestone review", |d| {
        d.plan.status == PlanStatus::MilestoneReview
    });
    assert_eq!(
        d.milestones[0].check_status.as_deref(),
        Some("failed"),
        "the gate runs it"
    );
}

#[test]
fn milestone_checklists_are_kept_with_the_outline() {
    let env = setup(&[]);
    let id = env.plan("", 1);
    let mut o = outline(vec![("M1", vec![step("a", "first", &[])])]);
    o.milestones[0].checklist = vec!["Open the app on a phone".into()];
    let d = env.plans.save_outline(&id, &o).expect("save");
    assert_eq!(d.milestones[0].checklist, ["Open the app on a phone"]);
}

fn write_rounds(env: &Env, id: &str, rounds: &[serde_json::Value]) -> PathBuf {
    let worktree = PathBuf::from(env.detail(id).plan.worktree_path.clone().expect("worktree"));
    for (i, r) in rounds.iter().enumerate() {
        std::fs::write(
            worktree.join(format!("aaop-questions-{}.json", i + 1)),
            r.to_string(),
        )
        .expect("fixture");
    }
    worktree
}

#[test]
fn the_interviewer_asks_then_writes_requirements_on_the_plan_branch() {
    let env = setup(&[]);
    let id = env.plan("scenario=questions An app to track spending.", 1);
    let worktree = write_rounds(
        &env,
        &id,
        &[
            serde_json::json!({"done": false,
            "coverage": [{"area": "Users", "state": "missing"}, {"area": "Data", "state": "CLEAR"}],
            "questions": [
                {"id": "q1", "topic": "Users", "question": "Who uses it?", "why": "Sharing",
                 "options": [{"label": "Just me"}, {"label": "A family"}], "recommended": 0},
                {"id": "q1", "question": "Which currency?", "options": [{"label": "VND"}], "recommended": 7},
                {"question": "  "}
            ]}),
            serde_json::json!({"done": true, "coverage": [{"area": "Users", "state": "clear"}],
                "requirements": "# Requirements\n\n## Goal\nTrack spending.\n\n## Assumptions\n- VND only"}),
        ],
    );

    let d = env.plans.start_clarify(&id).expect("start");
    assert_eq!(d.plan.status, PlanStatus::Drafting);
    let d = env.until(&id, "questions", |d| d.plan.status == PlanStatus::Draft);
    let c = d.plan.clarify.clone().expect("clarify");
    assert_eq!(c.state, "asking");
    let q = &c.rounds[0].questions;
    assert_eq!(q.len(), 2, "a blank question is dropped");
    assert_eq!(q[1].id, "q2", "a duplicate id is renumbered");
    assert_eq!(
        q[1].recommended, None,
        "a recommendation outside the options is dropped"
    );
    assert_eq!(c.coverage[1].state, "clear");

    let answers = std::collections::HashMap::from([(
        "q1".to_owned(),
        aaop_desktop_lib::domain::plan::Answer {
            choice: vec![1],
            other: "two adults".into(),
            use_other: true,
            delegate: false,
        },
    )]);
    env.plans
        .answer_questions(&id, &answers, false)
        .expect("answer");
    let d = env.until(&id, "requirements", |d| d.plan.status == PlanStatus::Draft);
    let c = d.plan.clarify.clone().expect("clarify");
    assert_eq!(c.state, "done");
    assert_eq!(c.rounds[0].answers["q1"].choice, [1]);
    let file = worktree.join("docs/plan/REQUIREMENTS.md");
    assert!(
        std::fs::read_to_string(&file)
            .expect("file")
            .contains("VND only")
    );
    assert!(
        d.plan
            .documents
            .contains(&"docs/plan/REQUIREMENTS.md".to_owned())
    );
    assert!(git(&worktree, &["log", "-1", "--format=%s"]).contains("Plan requirements"));
    assert!(
        git(&worktree, &["status", "--porcelain", "docs"])
            .trim()
            .is_empty(),
        "committed"
    );

    // The interviewer's second prompt carried the answers.
    let prompt =
        aaop_desktop_lib::application::plans::interview_prompt(&d.plan, &Default::default(), false);
    assert!(prompt.contains("round 1 of at most 3"));

    // The user's edit is committed too, and the planner is told to follow it.
    let d = env
        .plans
        .save_requirements(&id, "# Requirements\n\n## Goal\nTrack family spending.")
        .expect("save");
    assert!(
        std::fs::read_to_string(&file)
            .expect("file")
            .contains("family")
    );
    assert!(
        aaop_desktop_lib::application::plans::planner_prompt(&d.plan)
            .contains("REQUIREMENTS.md` holds the requirements")
    );
}

#[test]
fn the_interview_can_be_skipped_finished_early_and_survives_a_bad_answer() {
    let env = setup(&[]);
    // Skip.
    let a = env.plan("A todo app.", 1);
    let d = env.plans.skip_clarify(&a).expect("skip");
    assert_eq!(d.plan.clarify.expect("clarify").state, "skipped");

    // A broken block: no crash, the plan is a draft again with a note.
    let b = env.plan("scenario=questions Broken.", 1);
    write_rounds(&env, &b, &[serde_json::json!({"questions": "nope"})]);
    env.plans.start_clarify(&b).expect("start");
    let d = env.until(&b, "a failed interview", |d| {
        d.plan.status == PlanStatus::Draft
    });
    let c = d.plan.clarify.expect("clarify");
    assert_eq!(c.state, "failed");
    assert!(c.note.unwrap_or_default().contains("no questions"));

    // Finish early: the next prompt demands the requirements.
    let c_id = env.plan("scenario=questions Early.", 1);
    write_rounds(
        &env,
        &c_id,
        &[
            serde_json::json!({"questions": [{"id": "q1", "question": "Platform?", "options": [{"label": "Web"}]}]}),
            serde_json::json!({"done": true, "requirements": "# Requirements\n\n## Goal\nA web app."}),
        ],
    );
    env.plans.start_clarify(&c_id).expect("start");
    let d = env.until(&c_id, "questions", |d| d.plan.status == PlanStatus::Draft);
    let prompt = aaop_desktop_lib::application::plans::interview_prompt(
        &d.plan,
        d.plan.clarify.as_ref().expect("clarify"),
        true,
    );
    assert!(prompt.contains("Do not ask more questions"));
    assert!(prompt.contains("Platform? → Left to you"), "{prompt}");
    env.plans
        .answer_questions(&c_id, &Default::default(), true)
        .expect("finish");
    let d = env.until(&c_id, "requirements", |d| {
        d.plan.status == PlanStatus::Draft
    });
    assert_eq!(d.plan.clarify.expect("clarify").state, "done");

    // Not once the plan has steps.
    let o = outline(vec![("M1", vec![step("a", "first", &[])])]);
    env.plans.save_outline(&a, &o).expect("save");
    let err = env.plans.start_clarify(&a).expect_err("has steps");
    assert!(err.to_string().contains("already has steps"), "{err}");
}

#[test]
fn a_merged_step_leaves_a_clean_worktree_whose_branch_holds_the_work() {
    let env = setup(&["true"]);
    let id = env.plan_with("", 1, 0, false);
    automated(&env, &id, true, true, 1, 0, false);
    let o = outline(vec![
        ("M1", vec![step("a", "scenario=ok write=a.txt", &[])]),
        ("M2", vec![step("b", "scenario=ok write=b.txt", &["a"])]),
    ]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    let d = env.until(&id, "plan done", |d| d.plan.status == PlanStatus::Done);
    let a = d.steps.iter().find(|s| s.key == "a").expect("a").clone();
    let task = env.task(&id, "a");
    let wt = PathBuf::from(task.worktree_path.clone().expect("worktree"));
    let branch = task.branch_name.clone().expect("branch");
    let snapshot = a.snapshot_commit.clone().expect("snapshot");
    assert!(
        git(&wt, &["status", "--porcelain"]).trim().is_empty(),
        "clean after the merge"
    );
    assert_eq!(
        git(&wt, &["rev-parse", &format!("refs/heads/{branch}")]).trim(),
        snapshot
    );
    assert!(wt.join("a.txt").exists(), "files on disk untouched");

    // The worktree list sees it as safe, and its branch as removable with it.
    let report =
        aaop_desktop_lib::application::worktrees::report(&env.db, &env.project_id).expect("report");
    let w = report
        .iter()
        .find(|w| w.task_id == task.id)
        .expect("listed");
    assert_eq!(w.changes, 0);
    assert!(w.safe && w.branch_deletable, "{w:?}");

    // A step merged the old way (branch behind, index not following) is fixed once.
    let b = env.task(&id, "b");
    let wt_b = PathBuf::from(b.worktree_path.clone().expect("worktree"));
    let branch_b = b.branch_name.clone().expect("branch");
    let snap_b = d
        .steps
        .iter()
        .find(|s| s.key == "b")
        .and_then(|s| s.snapshot_commit.clone())
        .expect("snap");
    git(
        &wt_b,
        &[
            "update-ref",
            &format!("refs/heads/{branch_b}"),
            &format!("{snap_b}^"),
        ],
    );
    git(&wt_b, &["reset", "-q"]);
    assert!(
        !git(&wt_b, &["status", "--porcelain"]).trim().is_empty(),
        "looks uncommitted"
    );
    assert_eq!(env.plans.adopt_merged_snapshots().expect("adopt"), 1);
    assert!(git(&wt_b, &["status", "--porcelain"]).trim().is_empty());
    assert_eq!(git(&wt_b, &["rev-parse", "HEAD"]).trim(), snap_b);
    assert_eq!(
        env.plans.adopt_merged_snapshots().expect("again"),
        0,
        "nothing left to fix"
    );

    // Edited after the merge: left alone.
    git(
        &wt_b,
        &[
            "update-ref",
            &format!("refs/heads/{branch_b}"),
            &format!("{snap_b}^"),
        ],
    );
    git(&wt_b, &["reset", "-q"]);
    std::fs::write(wt_b.join("extra.txt"), "later").expect("extra");
    assert_eq!(env.plans.adopt_merged_snapshots().expect("adopt"), 0);

    // Removing a's worktree with its branch: the branch goes, the work stays on the plan branch.
    let project = env
        .db
        .with(|c| aaop_desktop_lib::infrastructure::database::projects::get(c, &env.project_id))
        .expect("project");
    let (_, deleted) = aaop_desktop_lib::application::worktrees::remove_with(
        &env.db, &project, &task, false, true,
    )
    .expect("remove");
    assert!(deleted);
    let item = env
        .db
        .with(|c| {
            let t = tasks::get(c, &task.id)?;
            aaop_desktop_lib::infrastructure::database::queries::task_item(c, t)
        })
        .expect("item");
    assert!(item.branch_deleted, "the task says its branch went");
    assert!(
        git(&env.repo, &["branch", "--list", &branch])
            .trim()
            .is_empty(),
        "branch deleted"
    );
    let plan_tree = PathBuf::from(d.plan.worktree_path.clone().expect("plan worktree"));
    assert!(
        plan_tree.join("a.txt").exists(),
        "the work is on the plan branch"
    );
}

#[test]
fn ticks_in_the_review_list_are_kept() {
    let env = setup(&[]);
    let id = env.plan("", 1);
    let mut o = outline(vec![("M1", vec![step("a", "first", &[])])]);
    o.milestones[0].checklist = vec!["Open the app".into(), "Add an asset".into()];
    let d = env.plans.save_outline(&id, &o).expect("save");
    let m = d.milestones[0].id.clone();
    env.db
        .with(|c| {
            aaop_desktop_lib::infrastructure::database::plans::set_checklist_done(
                c,
                &m,
                &["Open the app".to_owned()],
            )
        })
        .expect("tick");
    assert_eq!(
        env.detail(&id).milestones[0].checklist_done,
        ["Open the app"]
    );
}

#[test]
fn requested_changes_at_a_milestone_add_a_fix_step_then_the_milestone_comes_back() {
    let env = setup(&["true"]);
    let id = env.plan_with("", 1, 0, false);
    let o = outline(vec![(
        "M1",
        vec![step("a", "scenario=ok write=a.txt", &[])],
    )]);
    env.plans.save_outline(&id, &o).expect("save");
    env.plans.approve(&id).expect("approve");
    env.until(&id, "a mergeable", |d| {
        Env::statuses(d, &["a"], StepStatus::AwaitingMerge)
    });
    env.plans
        .merge_step(&env.step_id(&id, "a"))
        .expect("merge a");
    env.until(&id, "milestone review", |d| {
        d.plan.status == PlanStatus::MilestoneReview
    });

    assert!(
        env.plans.request_changes(&id, "  ").is_err(),
        "feedback is required"
    );
    let d = env
        .plans
        .request_changes(&id, "The date is wrong on iPhone scenario=ok write=fix.txt")
        .expect("request");
    assert_eq!(d.plan.status, PlanStatus::Active);
    let fix = d
        .steps
        .iter()
        .find(|s| s.key == "m1-fix-1")
        .expect("fix step")
        .clone();
    assert!(fix.title.starts_with("Fix: The date is wrong on iPhone"));
    assert_eq!(fix.depends_on, vec!["a".to_owned()]);
    assert!(fix.task_id.is_some(), "its task exists at once");
    assert!(
        d.messages
            .iter()
            .any(|m| m.note.as_deref() == Some("Requested changes"))
    );

    env.until(&id, "fix mergeable", |d| {
        Env::statuses(d, &["m1-fix-1"], StepStatus::AwaitingMerge)
    });
    env.plans
        .merge_step(&env.step_id(&id, "m1-fix-1"))
        .expect("merge fix");
    let d = env.until(&id, "milestone review again", |d| {
        d.plan.status == PlanStatus::MilestoneReview && d.milestones[0].check_status.is_some()
    });
    assert!(Env::statuses(&d, &["a", "m1-fix-1"], StepStatus::Merged));
    let plan_tree = PathBuf::from(d.plan.worktree_path.clone().expect("plan worktree"));
    assert!(plan_tree.join("a.txt").exists() && plan_tree.join("fix.txt").exists());
    assert!(
        env.plans.request_changes(&id, "again").is_ok(),
        "can ask more than once"
    );
}

#[test]
fn reopening_can_ask_questions_first_and_updates_the_requirements() {
    let env = setup(&["true"]);
    let id = done_plan(&env);
    let worktree = PathBuf::from(
        env.detail(&id)
            .plan
            .worktree_path
            .clone()
            .expect("worktree"),
    );
    std::fs::write(
        worktree.join("aaop-questions-1.json"),
        serde_json::json!({"questions": [{"id": "q1", "question": "Export to which format?",
            "options": [{"label": "PDF"}, {"label": "CSV"}], "recommended": 0}]})
        .to_string(),
    )
    .expect("round 1");
    std::fs::write(
        worktree.join("aaop-questions-2.json"),
        serde_json::json!({"done": true, "requirements":
            "# Requirements\n\n## Goal\nTrack spending.\n\n## Changes in round 1\n- Export to PDF"})
        .to_string(),
    )
    .expect("round 2");
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let argv = format!("aaop-reopen-argv-{}-{nanos}.txt", std::process::id());
    let d = env
        .plans
        .reopen_with(
            &id,
            &format!("scenario=questions argv={argv} Add export."),
            true,
        )
        .expect("reopen");
    assert_eq!(d.plan.status, PlanStatus::Drafting);
    assert_eq!(d.plan.round, 1);
    let d = env.until(&id, "questions", |d| d.plan.status == PlanStatus::Draft);
    let c = d.plan.clarify.clone().expect("clarify");
    assert_eq!(c.state, "asking");
    assert!(c.feedback.unwrap_or_default().contains("Add export."));
    let prompt = std::fs::read_to_string(std::env::temp_dir().join(&argv)).expect("argv");
    assert!(
        prompt.contains("This plan was carried out and merged"),
        "the interviewer knows"
    );
    env.plans
        .answer_questions(&id, &Default::default(), false)
        .expect("answer");
    let d = env.until(&id, "requirements", |d| d.plan.status == PlanStatus::Draft);
    assert_eq!(d.plan.clarify.clone().expect("clarify").state, "done");
    assert!(
        std::fs::read_to_string(worktree.join("docs/plan/REQUIREMENTS.md"))
            .expect("file")
            .contains("Changes in round 1")
    );
    // Planning from the updated requirements uses the reopening prompt.
    env.plans.start_drafting(&id).expect("plan");
    env.until(&id, "planner answered", |d| {
        d.plan.status == PlanStatus::Draft
    });
    let prompt = std::fs::read_to_string(std::env::temp_dir().join(&argv)).expect("argv");
    let _ = std::fs::remove_file(std::env::temp_dir().join(&argv));
    assert!(
        prompt.contains("You are extending the plan"),
        "reopen planner"
    );
    assert!(prompt.contains("were updated for this round"));
    assert_eq!(
        env.detail(&id)
            .milestones
            .iter()
            .filter(|m| m.approved_at.is_some())
            .count(),
        2
    );
}
