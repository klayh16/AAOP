//! Plans (ADR-022): a design document split into milestones and steps. Each step is a task.
//! Steps run in dependency order and are merged into the plan branch only when the user says so.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use super::str_enum;
use crate::domain::session::Provider;

str_enum! {
    /// Plan lifecycle (TDS §6.5).
    pub enum PlanStatus {
        Drafting => "drafting",
        Draft => "draft",
        Active => "active",
        Paused => "paused",
        MilestoneReview => "milestone_review",
        Done => "done",
        Cancelled => "cancelled",
    }
}

str_enum! {
    /// Where a step stands; the step's task keeps its own status. `with_you`: the user is talking
    /// to the step's agent, so the orchestrator keeps out. `reviewing`: a reviewer agent looks at
    /// the result (M9.2). `awaiting_merge`: checks passed, the user merges. `conflict`: merging
    /// into the plan branch conflicted and was aborted. `needs_you`: failed, blocked or
    /// unverified; the user decides.
    pub enum StepStatus {
        Pending => "pending",
        Running => "running",
        WithYou => "with_you",
        Reviewing => "reviewing",
        AwaitingMerge => "awaiting_merge",
        Merged => "merged",
        Conflict => "conflict",
        NeedsYou => "needs_you",
        Skipped => "skipped",
        Cancelled => "cancelled",
    }
}

impl PlanStatus {
    /// Allowed plan transitions. The orchestrator and commands both go through this.
    pub fn can_become(self, to: PlanStatus) -> bool {
        use PlanStatus as P;
        matches!(
            (self, to),
            (P::Drafting, P::Draft)
                | (P::Draft, P::Drafting)
                | (P::Draft, P::Active)
                | (P::Active, P::Paused)
                | (P::Paused, P::Active)
                | (P::Active, P::MilestoneReview)
                | (P::MilestoneReview, P::Active)
                | (P::MilestoneReview, P::Done)
                | (P::Active, P::Done)
                // Reopened with changes, and a reopening dropped (ADR-028).
                | (P::Done, P::Drafting)
                | (P::Draft, P::Done)
                | (
                    P::Drafting | P::Draft | P::Active | P::Paused | P::MilestoneReview,
                    P::Cancelled
                )
        )
    }

    pub fn is_finished(self) -> bool {
        matches!(self, PlanStatus::Done | PlanStatus::Cancelled)
    }
}

impl StepStatus {
    /// The step no longer blocks anything that depends on it.
    pub fn satisfies_dependency(self) -> bool {
        matches!(self, StepStatus::Merged | StepStatus::Skipped)
    }

    /// The step is finished as far as the milestone is concerned.
    pub fn is_settled(self) -> bool {
        matches!(
            self,
            StepStatus::Merged | StepStatus::Skipped | StepStatus::Cancelled
        )
    }

    /// The step's agent may be working (counts against `max_parallel`).
    pub fn occupies_slot(self) -> bool {
        matches!(self, StepStatus::Running | StepStatus::Reviewing)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub id: String,
    pub project_id: String,
    pub title: String,
    /// The first document (kept for older plans); `documents` lists them all.
    pub source_path: String,
    /// What the user described directly (also in `docs/plan/BRIEF.md`).
    pub brief: String,
    /// The plan's documents on the plan branch, relative to the repository (`docs/plan/...`).
    pub documents: Vec<String>,
    pub provider: Provider,
    pub status: PlanStatus,
    pub status_reason: Option<String>,
    pub max_parallel: i64,
    pub max_auto_retries: i64,
    /// A reviewer agent looks at each step whose checks passed (M9.2).
    pub review_enabled: bool,
    /// Without checks, a step the reviewer approved counts as accepted (ADR-024).
    pub auto_accept_unchecked: bool,
    /// Ready steps merge, and milestones whose plan-branch checks did not fail are approved,
    /// without the user (ADR-024).
    pub auto_merge: bool,
    /// The last milestone of a round always waits for the user, even with `auto_merge` (ADR-028).
    pub final_review: bool,
    /// How many times the plan was reopened after it was done (0: never).
    pub round: i64,
    /// The interview before planning (ADR-029); `None` until it starts or is skipped.
    pub clarify: Option<Clarify>,
    /// The hidden task that checks the plan branch at milestone gates.
    pub integration_task_id: Option<String>,
    pub planner_session_id: Option<String>,
    pub base_commit: Option<String>,
    pub branch_name: Option<String>,
    pub worktree_path: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanMilestone {
    pub id: String,
    pub plan_id: String,
    pub position: i64,
    pub name: String,
    /// The reopening this milestone was added in (0: the original plan).
    pub round: i64,
    /// What the user should try when reviewing the milestone.
    pub checklist: Vec<String>,
    /// Items of the review list the user ticked, by text.
    pub checklist_done: Vec<String>,
    pub approved_at: Option<String>,
    /// Checks of the plan branch at this milestone's gate: running, passed, failed or skipped.
    pub check_status: Option<String>,
    pub check_note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanStep {
    pub id: String,
    pub plan_id: String,
    pub milestone_id: String,
    pub position: i64,
    pub key: String,
    pub title: String,
    pub objective: String,
    pub sections: Vec<String>,
    pub constraints: Vec<String>,
    pub acceptance_criteria: Vec<Criterion>,
    /// Keys of the steps this one waits for.
    pub depends_on: Vec<String>,
    pub task_id: Option<String>,
    pub status: StepStatus,
    pub status_reason: Option<String>,
    pub auto_retries_used: i64,
    pub orchestrated_session_id: Option<String>,
    pub snapshot_commit: Option<String>,
    pub merge_commit: Option<String>,
    pub review: Option<serde_json::Value>,
    pub review_session_id: Option<String>,
    pub updated_at: String,
}

/// The interview that clarifies the requirements before planning (ADR-029).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clarify {
    /// asking (questions wait for the user), working (the interviewer runs), done, skipped.
    pub state: String,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub rounds: Vec<ClarifyRound>,
    #[serde(default)]
    pub coverage: Vec<Coverage>,
    /// The requirements the interviewer wrote (also `docs/plan/REQUIREMENTS.md`).
    #[serde(default)]
    pub requirements: Option<String>,
    /// Why the last interview turn gave nothing usable, if it did not.
    #[serde(default)]
    pub note: Option<String>,
    /// When the interview follows a reopening: what the user wrote (ADR-031).
    #[serde(default)]
    pub feedback: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClarifyRound {
    pub questions: Vec<Question>,
    /// By question id; missing means "let the agent decide".
    #[serde(default)]
    pub answers: HashMap<String, Answer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Coverage {
    pub area: String,
    /// clear, assumed or missing.
    pub state: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QuestionOption {
    pub label: String,
    #[serde(default)]
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Question {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub topic: String,
    pub question: String,
    #[serde(default)]
    pub why: String,
    #[serde(default)]
    pub options: Vec<QuestionOption>,
    /// Index of the option the interviewer recommends.
    #[serde(default)]
    pub recommended: Option<usize>,
    #[serde(default)]
    pub multi: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Answer {
    #[serde(default)]
    pub choice: Vec<usize>,
    #[serde(default)]
    pub other: String,
    /// Whether `other` is part of the answer; the text is kept when the user unticks it.
    #[serde(default = "default_true")]
    pub use_other: bool,
    /// The user leaves it to the agent.
    #[serde(default)]
    pub delegate: bool,
}

impl Answer {
    /// The user's own words, when ticked and not blank.
    pub fn note(&self) -> Option<&str> {
        let note = self.other.trim();
        (self.use_other && !note.is_empty()).then_some(note)
    }

    pub fn is_empty(&self) -> bool {
        self.choice.is_empty() && self.note().is_none()
    }
}

/// What the interviewer reports in its `aaop_questions` block, read leniently.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct InterviewReport {
    #[serde(default)]
    pub done: bool,
    #[serde(default)]
    pub coverage: Vec<Coverage>,
    #[serde(default)]
    pub questions: Vec<Question>,
    #[serde(default)]
    pub requirements: Option<String>,
}

impl InterviewReport {
    /// As `cleaned`, with ids that earlier rounds already used renamed `r<round>-q<n>`, so
    /// every question of the interview has its own id.
    pub fn cleaned_for_round(self, round: usize, earlier: &[ClarifyRound]) -> Self {
        let mut report = self.cleaned();
        let used: HashSet<String> = earlier
            .iter()
            .flat_map(|r| r.questions.iter().map(|q| q.id.clone()))
            .collect();
        for (i, q) in report.questions.iter_mut().enumerate() {
            if used.contains(&q.id) {
                q.id = format!("r{round}-q{}", i + 1);
            }
        }
        report
    }

    /// Drops questions without text, gives missing ids, keeps at most eight, and bounds a
    /// recommendation to the options.
    pub fn cleaned(mut self) -> Self {
        self.questions.retain(|q| !q.question.trim().is_empty());
        self.questions.truncate(8);
        let mut seen = HashSet::new();
        for (i, q) in self.questions.iter_mut().enumerate() {
            if q.id.trim().is_empty() || !seen.insert(q.id.clone()) {
                q.id = format!("q{}", i + 1);
                seen.insert(q.id.clone());
            }
            q.options.retain(|o| !o.label.trim().is_empty());
            q.options.truncate(6);
            if q.recommended.is_some_and(|r| r >= q.options.len()) {
                q.recommended = None;
            }
        }
        for c in &mut self.coverage {
            c.state = match c.state.trim().to_lowercase().as_str() {
                "clear" => "clear",
                "missing" => "missing",
                _ => "assumed",
            }
            .into();
        }
        self.requirements = self.requirements.filter(|r| !r.trim().is_empty());
        if self.requirements.is_some() && self.questions.is_empty() {
            self.done = true;
        }
        self
    }
}

/// One message of the discussion with the planning agent while the plan is a draft.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanMessage {
    pub id: String,
    pub plan_id: String,
    /// `user` or `agent`.
    pub role: String,
    pub text: String,
    /// For an agent reply: what it changed in the outline, if anything.
    pub note: Option<String>,
    pub session_id: Option<String>,
    pub created_at: String,
}

/// What changed between two outlines, by step key.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OutlineChanges {
    pub added: usize,
    pub removed: usize,
    pub changed: usize,
    pub milestones_changed: bool,
}

impl OutlineChanges {
    pub fn between(old: &PlanOutline, new: &PlanOutline) -> Self {
        let index = |o: &PlanOutline| {
            o.milestones
                .iter()
                .flat_map(|m| {
                    m.steps
                        .iter()
                        .map(move |s| (s.key.trim().to_owned(), (m.name.clone(), s.clone())))
                })
                .collect::<HashMap<_, _>>()
        };
        let (a, b) = (index(old), index(new));
        let added = b.keys().filter(|k| !a.contains_key(*k)).count();
        let removed = a.keys().filter(|k| !b.contains_key(*k)).count();
        let changed = a
            .iter()
            .filter(|(k, v)| b.get(*k).is_some_and(|w| w != *v))
            .count();
        let names = |o: &PlanOutline| {
            o.milestones
                .iter()
                .map(|m| m.name.clone())
                .collect::<Vec<_>>()
        };
        Self {
            added,
            removed,
            changed,
            milestones_changed: names(old) != names(new),
        }
    }

    /// "+2 steps, −1, 3 changed", or None when nothing changed.
    pub fn summary(&self) -> Option<String> {
        let mut parts = Vec::new();
        if self.added > 0 {
            parts.push(format!(
                "+{} step{}",
                self.added,
                if self.added == 1 { "" } else { "s" }
            ));
        }
        if self.removed > 0 {
            parts.push(format!("−{} removed", self.removed));
        }
        if self.changed > 0 {
            parts.push(format!("{} changed", self.changed));
        }
        if self.milestones_changed {
            parts.push("milestones changed".into());
        }
        (!parts.is_empty()).then(|| parts.join(", "))
    }
}

/// What can change on a plan after it is created (`plan_update_settings`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanSettings {
    pub max_parallel: i64,
    pub max_auto_retries: i64,
    pub review_enabled: bool,
    #[serde(default = "default_true")]
    pub auto_accept_unchecked: bool,
    #[serde(default)]
    pub auto_merge: bool,
    #[serde(default = "default_true")]
    pub final_review: bool,
}

impl PlanSettings {
    pub fn problem(&self) -> Option<&'static str> {
        if !(1..=8).contains(&self.max_parallel) {
            Some("run 1 to 8 steps at a time")
        } else if !(0..=10).contains(&self.max_auto_retries) {
            Some("allow 0 to 10 automatic retries")
        } else {
            None
        }
    }
}

/// Input for creating a plan (`plan_create`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewPlan {
    pub project_id: String,
    pub title: String,
    /// Files to import, anywhere on disk. They are copied to `docs/plan/` on the plan branch.
    #[serde(default)]
    pub documents: Vec<String>,
    /// What to build, described directly. A plan needs documents, a brief or both.
    #[serde(default, alias = "notes")]
    pub brief: String,
    #[serde(default)]
    pub provider: Provider,
    #[serde(default = "default_parallel")]
    pub max_parallel: i64,
    #[serde(default = "default_retries")]
    pub max_auto_retries: i64,
    #[serde(default = "default_true")]
    pub review_enabled: bool,
    #[serde(default = "default_true")]
    pub auto_accept_unchecked: bool,
    #[serde(default)]
    pub auto_merge: bool,
    #[serde(default = "default_true")]
    pub final_review: bool,
}

fn default_true() -> bool {
    true
}

fn default_parallel() -> i64 {
    2
}
fn default_retries() -> i64 {
    3
}

/// The editable outline of a plan: what the planning agent proposes and the user saves.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanOutline {
    pub milestones: Vec<MilestoneOutline>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MilestoneOutline {
    pub name: String,
    /// What the user should try when reviewing the milestone.
    #[serde(default)]
    pub checklist: Vec<String>,
    #[serde(default)]
    pub steps: Vec<StepOutline>,
}

/// How an acceptance criterion is checked: by a test or check command, by the reviewer reading
/// the change, or by the user trying the result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum CriterionCheck {
    Test,
    #[default]
    Review,
    You,
}

impl CriterionCheck {
    fn read(text: &str) -> Self {
        match text.trim().to_lowercase().as_str() {
            "test" | "tests" | "command" | "check" | "automated" => Self::Test,
            "you" | "user" | "manual" | "human" => Self::You,
            _ => Self::Review,
        }
    }
}

/// One acceptance criterion of a step. Older plans stored plain text, read as `review`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(from = "CriterionInput")]
pub struct Criterion {
    pub text: String,
    pub check: CriterionCheck,
}

impl Criterion {
    pub fn new(text: impl Into<String>, check: CriterionCheck) -> Self {
        Self {
            text: text.into(),
            check,
        }
    }
}

impl From<&str> for Criterion {
    fn from(text: &str) -> Self {
        Self::new(text, CriterionCheck::Review)
    }
}

impl std::fmt::Display for Criterion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.text)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum CriterionInput {
    Text(String),
    Full {
        #[serde(alias = "description")]
        text: String,
        #[serde(default, alias = "verification")]
        check: Option<String>,
    },
}

impl From<CriterionInput> for Criterion {
    fn from(input: CriterionInput) -> Self {
        match input {
            CriterionInput::Text(text) => Self::new(text, CriterionCheck::Review),
            CriterionInput::Full { text, check } => Self::new(
                text,
                check
                    .as_deref()
                    .map(CriterionCheck::read)
                    .unwrap_or_default(),
            ),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepOutline {
    pub key: String,
    pub title: String,
    pub objective: String,
    #[serde(default)]
    pub sections: Vec<String>,
    #[serde(default)]
    pub constraints: Vec<String>,
    #[serde(default, alias = "acceptance_criteria")]
    pub acceptance_criteria: Vec<Criterion>,
    #[serde(default, alias = "depends_on")]
    pub depends_on: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum OutlineProblem {
    #[error("the plan has no steps")]
    Empty,
    #[error("milestone {0} has no name")]
    UnnamedMilestone(usize),
    #[error("a step in \"{0}\" has no key")]
    MissingKey(String),
    #[error("step key \"{0}\" is used twice")]
    DuplicateKey(String),
    #[error("step \"{0}\" needs a title and an objective")]
    IncompleteStep(String),
    #[error("step \"{0}\" depends on \"{1}\", which does not exist")]
    UnknownDependency(String, String),
    #[error("step \"{0}\" depends on \"{1}\", which is in a later milestone")]
    LaterDependency(String, String),
    #[error("steps depend on each other in a cycle: {0}")]
    Cycle(String),
}

impl PlanOutline {
    /// Problems that keep the outline from being approved. Empty means it can run.
    pub fn problems(&self) -> Vec<OutlineProblem> {
        let mut problems = Vec::new();
        let mut milestone_of: HashMap<&str, usize> = HashMap::new();
        let mut steps = 0;
        for (m, milestone) in self.milestones.iter().enumerate() {
            if milestone.name.trim().is_empty() {
                problems.push(OutlineProblem::UnnamedMilestone(m + 1));
            }
            for step in &milestone.steps {
                steps += 1;
                let key = step.key.trim();
                if key.is_empty() {
                    problems.push(OutlineProblem::MissingKey(milestone.name.clone()));
                    continue;
                }
                if milestone_of.insert(key, m).is_some() {
                    problems.push(OutlineProblem::DuplicateKey(key.to_owned()));
                }
                if step.title.trim().is_empty() || step.objective.trim().is_empty() {
                    problems.push(OutlineProblem::IncompleteStep(key.to_owned()));
                }
            }
        }
        if steps == 0 {
            problems.push(OutlineProblem::Empty);
        }
        for (m, milestone) in self.milestones.iter().enumerate() {
            for step in &milestone.steps {
                for dep in &step.depends_on {
                    match milestone_of.get(dep.trim()) {
                        None => problems.push(OutlineProblem::UnknownDependency(
                            step.key.clone(),
                            dep.clone(),
                        )),
                        Some(&dm) if dm > m => problems.push(OutlineProblem::LaterDependency(
                            step.key.clone(),
                            dep.clone(),
                        )),
                        Some(_) => {}
                    }
                }
            }
        }
        if let Some(cycle) = self.cycle() {
            problems.push(OutlineProblem::Cycle(cycle.join(" → ")));
        }
        problems
    }

    fn cycle(&self) -> Option<Vec<String>> {
        let deps: HashMap<&str, Vec<&str>> = self
            .milestones
            .iter()
            .flat_map(|m| &m.steps)
            .map(|s| {
                (
                    s.key.trim(),
                    s.depends_on.iter().map(|d| d.trim()).collect(),
                )
            })
            .collect();
        // 0 = unvisited, 1 = on the stack, 2 = done.
        let mut state: HashMap<&str, u8> = HashMap::new();
        fn visit<'a>(
            key: &'a str,
            deps: &HashMap<&'a str, Vec<&'a str>>,
            state: &mut HashMap<&'a str, u8>,
            path: &mut Vec<&'a str>,
        ) -> Option<Vec<String>> {
            match state.get(key) {
                Some(2) => return None,
                Some(1) => {
                    let from = path.iter().position(|k| *k == key).unwrap_or(0);
                    let mut cycle: Vec<String> =
                        path[from..].iter().map(|k| (*k).to_owned()).collect();
                    cycle.push(key.to_owned());
                    return Some(cycle);
                }
                _ => {}
            }
            state.insert(key, 1);
            path.push(key);
            for dep in deps.get(key).into_iter().flatten() {
                if deps.contains_key(dep)
                    && let Some(c) = visit(dep, deps, state, path)
                {
                    return Some(c);
                }
            }
            path.pop();
            state.insert(key, 2);
            None
        }
        let mut keys: Vec<&str> = deps.keys().copied().collect();
        keys.sort_unstable();
        for key in keys {
            let mut path = Vec::new();
            if let Some(c) = visit(key, &deps, &mut state, &mut path) {
                return Some(c);
            }
        }
        None
    }

    /// Step keys in order, for display and checks.
    pub fn keys(&self) -> HashSet<String> {
        self.milestones
            .iter()
            .flat_map(|m| &m.steps)
            .map(|s| s.key.trim().to_owned())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step(key: &str, deps: &[&str]) -> StepOutline {
        StepOutline {
            key: key.into(),
            title: format!("Step {key}"),
            objective: "do it".into(),
            depends_on: deps.iter().map(|d| (*d).to_owned()).collect(),
            ..StepOutline::default()
        }
    }

    fn outline(milestones: Vec<Vec<StepOutline>>) -> PlanOutline {
        PlanOutline {
            milestones: milestones
                .into_iter()
                .enumerate()
                .map(|(i, steps)| MilestoneOutline {
                    name: format!("M{}", i + 1),
                    checklist: Vec::new(),
                    steps,
                })
                .collect(),
        }
    }

    #[test]
    fn a_dag_across_milestones_is_fine() {
        let o = outline(vec![
            vec![step("a", &[]), step("b", &[])],
            vec![step("c", &["a", "b"])],
        ]);
        assert!(o.problems().is_empty(), "{:?}", o.problems());
    }

    #[test]
    fn finds_cycles_unknown_later_and_duplicate_steps() {
        let o = outline(vec![vec![step("a", &["b"]), step("b", &["a"])]]);
        assert!(matches!(o.problems()[..], [OutlineProblem::Cycle(_)]));

        let o = outline(vec![vec![step("a", &["zz"])]]);
        assert_eq!(
            o.problems(),
            vec![OutlineProblem::UnknownDependency("a".into(), "zz".into())]
        );

        let o = outline(vec![vec![step("a", &["c"])], vec![step("c", &[])]]);
        assert_eq!(
            o.problems(),
            vec![OutlineProblem::LaterDependency("a".into(), "c".into())]
        );

        let o = outline(vec![vec![step("a", &[]), step("a", &[])]]);
        assert!(
            o.problems()
                .contains(&OutlineProblem::DuplicateKey("a".into()))
        );

        let mut s = step("x", &[]);
        s.objective = " ".into();
        assert_eq!(
            outline(vec![vec![s]]).problems(),
            vec![OutlineProblem::IncompleteStep("x".into())]
        );
        assert_eq!(outline(vec![]).problems(), vec![OutlineProblem::Empty]);
    }

    #[test]
    fn outline_changes_count_steps_by_key() {
        let old = outline(vec![
            vec![step("a", &[]), step("b", &[])],
            vec![step("c", &["a"])],
        ]);
        let mut new = outline(vec![
            vec![step("a", &[]), step("d", &[])],
            vec![step("c", &["a", "d"])],
        ]);
        let changes = OutlineChanges::between(&old, &new);
        assert_eq!((changes.added, changes.removed, changes.changed), (1, 1, 1));
        assert_eq!(
            changes.summary().as_deref(),
            Some("+1 step, −1 removed, 1 changed")
        );
        assert_eq!(OutlineChanges::between(&old, &old).summary(), None);
        new.milestones[0].name = "Renamed".into();
        assert!(OutlineChanges::between(&old, &new).milestones_changed);
    }

    #[test]
    fn plan_transitions() {
        use PlanStatus as P;
        assert!(P::Drafting.can_become(P::Draft));
        assert!(P::Draft.can_become(P::Active));
        assert!(P::Active.can_become(P::MilestoneReview));
        assert!(P::MilestoneReview.can_become(P::Active));
        assert!(!P::Done.can_become(P::Active));
        assert!(!P::Cancelled.can_become(P::Active));
        assert!(
            !P::Drafting.can_become(P::Active),
            "a draft must be reviewed first"
        );
        assert!(P::Paused.can_become(P::Cancelled));
    }

    #[test]
    fn a_later_round_renames_ids_used_before_and_unticked_notes_are_dropped() {
        let q = |id: &str| Question {
            id: id.into(),
            question: format!("{id}?"),
            ..Default::default()
        };
        let earlier = vec![ClarifyRound {
            questions: vec![q("q1"), q("q2")],
            answers: HashMap::new(),
        }];
        let report = InterviewReport {
            questions: vec![q("q1"), q("q9")],
            ..Default::default()
        }
        .cleaned_for_round(2, &earlier);
        let ids: Vec<_> = report.questions.iter().map(|q| q.id.as_str()).collect();
        assert_eq!(ids, ["r2-q1", "q9"]);
        let old: Answer = serde_json::from_str(r#"{"choice": [], "other": "mine"}"#).expect("old");
        assert_eq!(
            old.note(),
            Some("mine"),
            "answers saved before the tick box keep their note"
        );
        let unticked = Answer {
            other: "mine".into(),
            use_other: false,
            ..old.clone()
        };
        assert!(unticked.is_empty());
    }

    #[test]
    fn criteria_read_old_text_and_new_objects() {
        let step: StepOutline = serde_json::from_value(serde_json::json!({
            "key": "a", "title": "A", "objective": "o",
            "acceptance_criteria": [
                "plain old text",
                {"text": "a test proves it", "check": "test"},
                {"text": "try it", "check": "manual"},
                {"description": "from a task", "verification": "command"},
                {"text": "unknown check", "check": "vibes"}
            ]
        }))
        .expect("step");
        let checks: Vec<_> = step.acceptance_criteria.iter().map(|c| c.check).collect();
        assert_eq!(
            checks,
            [
                CriterionCheck::Review,
                CriterionCheck::Test,
                CriterionCheck::You,
                CriterionCheck::Test,
                CriterionCheck::Review
            ]
        );
        assert_eq!(step.acceptance_criteria[0].text, "plain old text");
        let back = serde_json::to_value(&step.acceptance_criteria[1]).expect("json");
        assert_eq!(
            back,
            serde_json::json!({"text": "a test proves it", "check": "test"})
        );
        let m: MilestoneOutline = serde_json::from_value(
            serde_json::json!({"name": "M1", "checklist": ["Open the app"]}),
        )
        .expect("milestone");
        assert_eq!(m.checklist, ["Open the app"]);
    }

    #[test]
    fn step_groups() {
        assert!(StepStatus::Merged.satisfies_dependency());
        assert!(StepStatus::Skipped.satisfies_dependency());
        assert!(!StepStatus::AwaitingMerge.satisfies_dependency());
        assert!(StepStatus::Running.occupies_slot());
        assert!(!StepStatus::WithYou.occupies_slot());
        assert!(StepStatus::Cancelled.is_settled());
    }
}
