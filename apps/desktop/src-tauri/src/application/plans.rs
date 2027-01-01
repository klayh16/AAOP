//! Plans (ADR-022): a design document becomes milestones and steps; each step is a task.
//!
//! The user approves the outline, every merge into the plan branch and every milestone. In
//! between, the orchestrator (`reconcile`) launches steps whose dependencies are merged, up to
//! `max_parallel` at a time, finishes their turns so the checks run, and reports what needs the
//! user. `reconcile` reads everything from the database, so it carries on after a restart.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rusqlite::Connection;
use serde::Serialize;
use serde_json::Value;

use crate::application::sessions::{
    EventSink, LaunchInput, LaunchOptions, Supervisor, system_request, user_request,
};
use crate::application::worktrees::{short_id, slug};
use crate::domain::plan::{
    Answer, Clarify, ClarifyRound, CriterionCheck, InterviewReport, NewPlan, OutlineChanges, Plan,
    PlanMilestone, PlanOutline, PlanStatus, PlanStep, Question, StepStatus,
};
use crate::domain::session::Provider;
use crate::domain::task::{
    AcceptanceCriterion, CriterionVerification, NewTask, PermissionBridge, PermissionPolicy,
    TaskContract, TaskPriority, TaskStatus,
};
use crate::error::{AppError, AppResult};
use crate::infrastructure::database::{Db, plans, projects, sessions, tasks};
use crate::infrastructure::git::{self, MergeOutcome};
use crate::providers::checkpoint_block::{PLAN_FENCE, QUESTIONS_FENCE, REVIEW_FENCE};

/// A plan with everything the plan screen shows.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanDetail {
    #[serde(flatten)]
    pub plan: Plan,
    pub milestones: Vec<PlanMilestone>,
    pub steps: Vec<PlanStep>,
    /// Problems that keep a draft from being approved.
    pub problems: Vec<String>,
    /// The milestone whose steps may run now (the first one not approved).
    pub current_milestone_id: Option<String>,
    /// The discussion with the planning agent (ADR-022).
    pub messages: Vec<crate::domain::plan::PlanMessage>,
}

pub struct PlanService {
    db: Db,
    sup: Arc<Supervisor>,
    sink: Arc<dyn EventSink>,
    data_dir: PathBuf,
    /// Runs the checks of the plan branch at milestone gates (M9.2).
    verifier: std::sync::OnceLock<Arc<crate::application::verification::VerificationService>>,
    /// One reconcile or plan action at a time, so a step is never launched twice.
    lock: Mutex<()>,
}

/// The planning agent may read the repository but not change it.
fn planner_policy() -> PermissionPolicy {
    PermissionPolicy {
        mode: None,
        allowed_tools: ["Read", "Grep", "Glob", "LS"].map(String::from).to_vec(),
        disallowed_tools: ["Write", "Edit", "MultiEdit", "NotebookEdit", "Bash"]
            .map(String::from)
            .to_vec(),
        bridge: PermissionBridge::Static,
        ..PermissionPolicy::default()
    }
}

/// Step agents may edit files without asking; anything else goes to Approvals.
fn step_policy() -> PermissionPolicy {
    PermissionPolicy {
        mode: Some("acceptEdits".into()),
        ..PermissionPolicy::default()
    }
}

/// Where a plan's documents live on its branch.
pub const DOCS_DIR: &str = "docs/plan";
const BRIEF_FILE: &str = "BRIEF.md";
const MAX_DOCUMENT_BYTES: u64 = 10 * 1024 * 1024;
const MAX_DOCUMENTS_BYTES: u64 = 30 * 1024 * 1024;

/// The files to import: each must be a readable regular file; sizes are bounded.
fn check_documents(paths: &[String]) -> AppResult<Vec<PathBuf>> {
    let mut total = 0;
    let mut out = Vec::new();
    for path in paths {
        let path = PathBuf::from(path.trim());
        let meta = std::fs::metadata(&path).map_err(|e| {
            AppError::InvalidInput(format!("{} cannot be read: {e}", path.display()))
        })?;
        if !meta.is_file() {
            return Err(AppError::InvalidInput(format!(
                "{} is not a file",
                path.display()
            )));
        }
        if meta.len() > MAX_DOCUMENT_BYTES {
            return Err(AppError::InvalidInput(format!(
                "{} is larger than 10 MB",
                path.display()
            )));
        }
        total += meta.len();
        out.push(path);
    }
    if total > MAX_DOCUMENTS_BYTES {
        return Err(AppError::InvalidInput(
            "the documents are larger than 30 MB together".into(),
        ));
    }
    Ok(out)
}

/// A file name in `docs/plan/` for each source; repeated names get `-2`, `-3`… and BRIEF.md is
/// kept for the brief.
fn document_names(sources: &[PathBuf]) -> Vec<(PathBuf, String)> {
    let mut used = std::collections::HashSet::from([BRIEF_FILE.to_lowercase()]);
    sources
        .iter()
        .map(|source| {
            let name = source
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty() && !n.starts_with('.'))
                .unwrap_or_else(|| "document".into());
            let (stem, ext) = match name.rsplit_once('.') {
                Some((s, e)) if !s.is_empty() => (s.to_owned(), format!(".{e}")),
                _ => (name.clone(), String::new()),
            };
            let mut candidate = name.clone();
            let mut n = 2;
            while !used.insert(candidate.to_lowercase()) {
                candidate = format!("{stem}-{n}{ext}");
                n += 1;
            }
            (source.clone(), candidate)
        })
        .collect()
}

/// The plan's documents for a prompt: "`docs/plan/A.md`, `docs/plan/B.md`".
fn document_list(plan: &Plan) -> String {
    let docs: Vec<String> = if plan.documents.is_empty() {
        // Plans created before documents were imported name one file in the project.
        vec![plan.source_path.clone()]
    } else {
        plan.documents.clone()
    };
    docs.iter()
        .filter(|d| !d.is_empty())
        .map(|d| format!("`{d}`"))
        .collect::<Vec<_>>()
        .join(", ")
}

/// A turn of the discussion: the user's message and the outline as it is now (with any edits).
pub fn discussion_prompt(message: &str, outline: &PlanOutline) -> AppResult<String> {
    let json = serde_json::to_string_pretty(outline)
        .map_err(|e| AppError::Internal(format!("serialize the outline: {e}")))?;
    Ok(format!(
        "The user's message about the plan:\n{message}\n\nThe plan as it is now (the user may have \
edited it since your last answer):\n```json\n{json}\n```\n\nDo not change any file. If the user \
asks for changes, make them and end your final message with the complete updated plan in a \
fenced code block tagged {PLAN_FENCE}, in the same JSON shape. If the user only asks a question, \
answer it briefly and do not include a plan block.\n"
    ))
}

/// How acceptance criteria and milestone checklists are written; shared by planning prompts.
const CRITERIA_RULES: &str = "- Each acceptance criterion is something observable, with concrete \
data where it helps (\"`todo.py add milk` then `todo.py` prints `1. [ ] milk`\"), never a general \
quality such as \"works well\". Give each one a `check`: `test` when a test or check command can \
prove it (the step then adds or updates that test), `review` when a reviewer can tell from \
reading the change, `you` when only a person trying the product can tell (device features, look \
and feel, real data).\n- Give each milestone a short `checklist` (one to four items) of what the \
user should try in the running product when reviewing it.\n";

/// Added to planning prompts when the project has no check that runs at milestone gates.
const E2E_HINT: &str = "- The project has no end-to-end tests that run at milestone gates. If \
the product has a user interface or user flows worth testing end to end, you may add an early \
step titled \"Set up end-to-end tests (suggested)\" that sets up a tool suited to the stack \
(for example Playwright for the web, Maestro for mobile apps) with a first test and a script \
to run it. The user decides whether to keep it.\n";

/// Whether the project lacks a milestone-gate check, so the planner may suggest one.
fn needs_e2e_hint(conn: &Connection, project_id: &str) -> bool {
    crate::infrastructure::database::verification::list_commands(conn, project_id)
        .map(|presets| {
            !presets
                .iter()
                .any(|p| p.run_at == crate::domain::entities::RunAt::MilestoneGate)
        })
        .unwrap_or(false)
}

/// The JSON shape of a plan block, as planning prompts show it.
const PLAN_SHAPE: &str = "{\"milestones\": [{\"name\": \"M1 Foundation\", \"checklist\": \
[\"...\"], \"steps\": [{\"key\": \"m1-db\", \"title\": \"Database schema\", \"objective\": \
\"...\", \"sections\": [\"§9\"], \"constraints\": [], \"acceptance_criteria\": [{\"text\": \
\"...\", \"check\": \"test\"}], \"depends_on\": []}]}]}";

pub fn planner_prompt(plan: &Plan) -> String {
    let only_brief = plan.documents.len() == 1
        && plan.documents[0].ends_with(BRIEF_FILE)
        && !plan.brief.trim().is_empty();
    let source = if only_brief {
        format!(
            "The user described what to build (also saved as `{DOCS_DIR}/{BRIEF_FILE}`):\n\n{}\n\n\
Design the solution from this description and the repository as it is, then split the work",
            plan.brief.trim()
        )
    } else {
        format!(
            "Read the plan's documents in this repository: {}. Read whatever else in the \
repository you need, then split the work",
            document_list(plan)
        )
    };
    let mut prompt = format!(
        "You are planning the implementation of a software project. {source} into milestones and \
steps. Each step will be given to one coding agent as one task.\n\n\
Rules:\n\
- Do not change any file. Only read.\n\
- Keep the documents' own milestones and their order when they have them.\n\
- A step is a coherent piece of work one agent can finish and check in one task, with a clear \
objective and acceptance criteria that can be verified.\n\
- `depends_on` lists the keys of the steps whose code a step needs. Steps that do not depend on \
each other run at the same time in separate copies of the repository, so let them touch \
different files where possible. A step may only depend on steps of its own or earlier \
milestones.\n\
- `sections` names the documents, headings or section numbers that the step's agent must read.\n"
    );
    if plan
        .documents
        .iter()
        .any(|d| d.ends_with(REQUIREMENTS_FILE))
    {
        prompt.push_str(&format!(
            "- `{DOCS_DIR}/{REQUIREMENTS_FILE}` holds the requirements the user confirmed in an \
interview. It wins over the other documents where they differ. Build the acceptance criteria \
and milestone checklists from its Acceptance section, and respect its Out of scope.\n"
        ));
    }
    prompt.push_str(CRITERIA_RULES);
    if !only_brief && !plan.brief.trim().is_empty() {
        prompt.push_str(&format!(
            "\nThe user also wrote (`{DOCS_DIR}/{BRIEF_FILE}`):\n{}\n",
            plan.brief.trim()
        ));
    }
    prompt.push_str(&format!(
        "\nEnd your final message with a fenced code block tagged {PLAN_FENCE} containing JSON \
in this shape:\n```{PLAN_FENCE}\n{PLAN_SHAPE}\n```\n"
    ));
    prompt
}

/// The file the interview's requirements are written to, on the plan branch (ADR-029).
pub const REQUIREMENTS_FILE: &str = "REQUIREMENTS.md";
/// At most this many rounds of questions; the last one must end with the requirements.
pub const MAX_CLARIFY_ROUNDS: usize = 3;

/// How the user answered a question, as the interviewer reads it.
fn answer_text(q: &Question, a: Option<&Answer>) -> String {
    let Some(a) = a.filter(|a| !a.is_empty() && !a.delegate) else {
        return "Left to you: decide, and record it under Assumptions.".into();
    };
    let mut parts: Vec<String> = a
        .choice
        .iter()
        .filter_map(|i| q.options.get(*i))
        .map(|o| o.label.clone())
        .collect();
    if let Some(note) = a.note() {
        parts.push(format!("In their words: {note}"));
    }
    parts.join("; ")
}

/// The interviewer's prompt (ADR-029): read the plan's sources, then ask what is unclear, or
/// write the requirements. Each round starts afresh with the earlier rounds and answers.
pub fn interview_prompt(plan: &Plan, clarify: &Clarify, finish: bool) -> String {
    let source = if plan.brief.trim().is_empty() {
        format!(
            "The plan's documents are in this repository: {}.",
            document_list(plan)
        )
    } else {
        format!(
            "The user described what to build:\n\n{}\n\nTheir documents are in this repository: {}.",
            plan.brief.trim(),
            document_list(plan)
        )
    };
    let round = clarify.rounds.len() + 1;
    let source = match &clarify.feedback {
        Some(feedback) => format!(
            "This plan was carried out and merged; this repository holds the result. The user tried \
it and wrote:\n\n{}\n\nThe requirements confirmed so far are in `{DOCS_DIR}/{REQUIREMENTS_FILE}`. \
Ask only about what this feedback leaves unclear. When you finish, write the whole updated \
requirements and add a section \"Changes in round {}\" that says what changed and why.",
            feedback.trim(),
            plan.round
        ),
        None => source,
    };
    let mut out = format!(
        "You are interviewing the user before the software project \"{title}\" is planned and \
built by coding agents. Your goal is requirements clear enough that the result will not need \
rework.\n\n{source}\n\nRead those documents and whatever in the repository helps. Do not \
change any file.\n\nRules:\n\
- Ask only questions whose answers change what gets built or how: who the users are, what is \
in and out of scope, platforms, data, important edge cases, and how the user will judge that \
it is done. Do not ask what the documents already answer.\n\
- When a sensible default exists, do not ask: decide, and list it under Assumptions.\n\
- Ask 3 to 8 questions per round, grouped by `topic`. Prefer 2 to 4 options per question, \
mark the one you recommend with `recommended` (its index), and say in `why` what the answer \
changes. Use `multi: true` when several options can apply.\n\
- Rate how clear each area is in `coverage`: clear, assumed or missing.\n",
        title = plan.title,
    );
    for (i, r) in clarify.rounds.iter().enumerate() {
        out.push_str(&format!("\nAnswers to round {}:\n", i + 1));
        for q in &r.questions {
            out.push_str(&format!(
                "- {} → {}\n",
                q.question.trim(),
                answer_text(q, r.answers.get(&q.id))
            ));
        }
    }
    let must_finish = finish || round > MAX_CLARIFY_ROUNDS;
    if must_finish {
        out.push_str(
            "\nDo not ask more questions. Write the requirements now; anything still unclear \
becomes an assumption.\n",
        );
    } else {
        out.push_str(&format!(
            "\nThis is round {round} of at most {MAX_CLARIFY_ROUNDS}. If nothing important is \
unclear, finish now instead of asking.\n"
        ));
    }
    out.push_str(&format!(
        "\nWhen you finish, set `done` to true and put the requirements in `requirements` as \
Markdown with these sections: Goal, Users, In scope, Out of scope, Decisions (each with the \
user's answer), Acceptance (observable, with concrete data), Assumptions (what you decided \
without asking; the user will check these).\n\nEnd your final message with a fenced code block \
tagged {QUESTIONS_FENCE} containing JSON:\n```{QUESTIONS_FENCE}\n{{\"done\": false, \
\"coverage\": [{{\"area\": \"Users\", \"state\": \"clear\"}}], \"questions\": [{{\"id\": \"q1\", \
\"topic\": \"Scope\", \"question\": \"...\", \"why\": \"...\", \"options\": [{{\"label\": \"...\", \
\"description\": \"...\"}}], \"recommended\": 0, \"multi\": false}}], \"requirements\": null}}\n```\n"
    ));
    out
}

/// Asks the planner for the next milestones of a done plan, from the user's feedback (ADR-028).
/// It runs in the plan's worktree, which holds everything merged so far.
pub fn reopen_prompt(plan: &Plan, outline: &PlanOutline, feedback: &str) -> AppResult<String> {
    let json = serde_json::to_string_pretty(outline)
        .map_err(|e| AppError::Internal(format!("serialize the outline: {e}")))?;
    Ok(format!(
        "You are extending the plan \"{title}\" for a software project. Its milestones below were \
carried out and merged; this repository (the plan branch) holds the result. They are finished \
and cannot change.\n\n```json\n{json}\n```\n\nThe user tried the result and wrote:\n{feedback}\n\n\
Read the repository as it is now, and the plan's documents ({docs}) when they help. Then plan \
the next work as one or more NEW milestones that come after the finished ones: fixes for what \
the user found, and any features or changes they ask for. Use as many milestones as the work \
needs, each named for what it delivers. Each step will be given to one coding agent as one \
task.\n\nRules:\n\
- Do not change any file. Only read.\n\
- A step is a coherent piece of work one agent can finish and check in one task, with a clear \
objective and acceptance criteria that can be verified.\n\
- Step keys must be new: do not reuse the keys above.\n\
- `depends_on` lists the keys of the steps whose code a step needs. Finished steps count as \
done, so a new step may depend on them. Steps that do not depend on each other run at the same \
time in separate copies of the repository, so let them touch different files where possible.\n\
- `sections` names the documents, headings or files that the step's agent must read.\n\
{CRITERIA_RULES}\n\
End your final message with a fenced code block tagged {PLAN_FENCE} containing only the new \
milestones, in this JSON shape:\n```{PLAN_FENCE}\n{PLAN_SHAPE}\n```\n",
        title = plan.title,
        docs = document_list(plan),
        feedback = feedback.trim(),
    ))
}

/// Steps of milestones not yet approved: all of them before a plan runs, the new ones after a
/// reopening.
fn open_steps(conn: &Connection, plan_id: &str) -> AppResult<usize> {
    let open: std::collections::HashSet<String> = plans::milestones(conn, plan_id)?
        .into_iter()
        .filter(|m| m.approved_at.is_none())
        .map(|m| m.id)
        .collect();
    Ok(plans::steps(conn, plan_id)?
        .iter()
        .filter(|s| open.contains(&s.milestone_id))
        .count())
}

/// The task a plan step runs as; it stays ready until the orchestrator launches it (ADR-022).
fn create_step_task(conn: &mut Connection, plan: &Plan, step: &PlanStep) -> AppResult<()> {
    let task = crate::application::tasks::create(
        conn,
        NewTask {
            project_id: Some(plan.project_id.clone()),
            contract: TaskContract {
                title: step.title.clone(),
                description: String::new(),
                objective: step.objective.clone(),
                constraints: step.constraints.clone(),
                acceptance_criteria: step
                    .acceptance_criteria
                    .iter()
                    .enumerate()
                    .map(|(i, c)| AcceptanceCriterion {
                        id: format!("AC{}", i + 1),
                        description: c.text.clone(),
                        verification: match c.check {
                            CriterionCheck::Test => CriterionVerification::Command,
                            CriterionCheck::Review => CriterionVerification::ManualOrCommand,
                            CriterionCheck::You => CriterionVerification::Manual,
                        },
                    })
                    .collect(),
                delivery_requirements: Vec::new(),
            },
            priority: TaskPriority::Normal,
            budget_max_attempts: None,
            budget_max_duration_seconds: None,
            budget_max_cost_usd: None,
            permission_policy: step_policy(),
            provider: plan.provider,
        },
    )?;
    plans::set_step_task(conn, &step.id, &task.id)
}

/// The plan section of a step's prompt (TDS §10.3: references, not the whole document).
pub fn prompt_context(conn: &Connection, task_id: &str) -> AppResult<Option<String>> {
    let Some(step) = plans::step_for_task(conn, task_id)? else {
        return Ok(None);
    };
    let plan = plans::get(conn, &step.plan_id)?;
    let milestones = plans::milestones(conn, &plan.id)?;
    let steps = plans::steps(conn, &plan.id)?;
    let (m_index, milestone) = milestones
        .iter()
        .enumerate()
        .find(|(_, m)| m.id == step.milestone_id)
        .ok_or_else(|| AppError::Internal("step without milestone".into()))?;
    let in_milestone: Vec<&PlanStep> = steps
        .iter()
        .filter(|s| s.milestone_id == step.milestone_id)
        .collect();
    let s_index = in_milestone
        .iter()
        .position(|s| s.id == step.id)
        .unwrap_or(0);
    let mut out = format!(
        "\nThis task is one step of the plan \"{}\": milestone {}/{} \"{}\", step {}/{}.\n",
        plan.title,
        m_index + 1,
        milestones.len(),
        milestone.name,
        s_index + 1,
        in_milestone.len()
    );
    out.push_str(&format!(
        "The plan's documents are in the repository: {}. ",
        document_list(&plan)
    ));
    if step.sections.is_empty() {
        out.push_str("Read the parts that concern this step before you start.\n");
    } else {
        out.push_str(&format!(
            "Read these sections before you start: {}.\n",
            step.sections.join(", ")
        ));
    }
    let merged: Vec<&str> = steps
        .iter()
        .filter(|s| s.status == StepStatus::Merged)
        .map(|s| s.title.as_str())
        .collect();
    if let Some(branch) = &plan.branch_name {
        out.push_str(&format!("Your copy starts from the plan branch `{branch}`"));
        if merged.is_empty() {
            out.push_str(".\n");
        } else {
            out.push_str(&format!(
                ", which already contains: {}.\n",
                merged.join("; ")
            ));
        }
    }
    // Full handoff notes of direct dependencies, summaries of indirect ones (ADR-022).
    out.push_str(&crate::application::handoffs::dependency_context(
        conn, &step, &steps,
    )?);
    out.push_str(
        "Other steps may run at the same time in their own copies: change only what this step \
needs. Do not merge, rebase or push branches; AAOP merges your work into the plan branch after \
the checks and the user's approval.\n",
    );
    Ok(Some(out))
}

/// The plan outline a planning session reported, if any.
fn reviewing_reason(verified: bool) -> &'static str {
    if verified {
        "Checks passed. A reviewer agent is looking at the changes."
    } else {
        "No checks are set up. A reviewer agent is looking at the changes."
    }
}

/// How a review ended, for the step's status and reason.
enum ReviewEnd {
    Approved,
    ChangesRequested,
    NoVerdict,
    NoReviewer,
}

/// Where a reviewed step goes. Without checks (`verified` false) it always waits for the user
/// to accept the task: a reviewer's verdict is advice, not evidence (ADR-022).
fn after_review(verified: bool, end: ReviewEnd) -> (StepStatus, String) {
    let accept = "Accept the task to make it mergeable.";
    match (verified, end) {
        (true, ReviewEnd::Approved) => (
            StepStatus::AwaitingMerge,
            "Checks passed and the reviewer approved. Review the changes, then merge them into the plan branch.".into(),
        ),
        (false, ReviewEnd::Approved) => (
            StepStatus::NeedsYou,
            format!("No checks are set up; the reviewer approved. {accept}"),
        ),
        (true, ReviewEnd::ChangesRequested) => (
            StepStatus::NeedsYou,
            "The reviewer asked for changes. Ask the agent to fix them, or merge anyway (the checks passed).".into(),
        ),
        (false, ReviewEnd::ChangesRequested) => (
            StepStatus::NeedsYou,
            "No checks are set up and the reviewer asked for changes. Ask the agent to fix them, or accept the task and merge anyway.".into(),
        ),
        (true, ReviewEnd::NoVerdict) => (
            StepStatus::AwaitingMerge,
            "Checks passed; the reviewer gave no verdict. Review the changes, then merge.".into(),
        ),
        (false, ReviewEnd::NoVerdict) => (
            StepStatus::NeedsYou,
            format!(
                "Finished without checks and the reviewer gave no verdict. Look at the changes. {accept}"
            ),
        ),
        (true, ReviewEnd::NoReviewer) => (
            StepStatus::AwaitingMerge,
            "Checks passed; no reviewer could run. Review the changes, then merge.".into(),
        ),
        (false, ReviewEnd::NoReviewer) => (
            StepStatus::NeedsYou,
            format!(
                "Finished without checks and no reviewer could run. Look at the changes. {accept}"
            ),
        ),
    }
}

/// The review stored on a step: approve, changes_requested, or none (no verdict).
pub fn stored_review(step: &PlanStep) -> Option<crate::application::review::Review> {
    step.review
        .as_ref()
        .and_then(|v| serde_json::from_value(v.clone()).ok())
}

fn conflict_message(branch: &str, reason: &str) -> String {
    format!(
        "Your work could not be merged into the plan branch `{branch}`: {reason}\n\
Commit your current work on your own branch, then run `git merge {branch}` in this worktree. \
Resolve the conflicts so that both your change and the plan branch's changes are kept, check \
that everything still works, and commit the merge. Do not push."
    )
}

/// A structured block (`aaop_plan`, `aaop_review`) a session reported.
fn reported_block(conn: &Connection, session_id: &str, fence: &str) -> AppResult<Option<Value>> {
    let mut stmt = conn.prepare(
        "SELECT payload_json FROM agent_events WHERE session_id = ?1
           AND event_type IN ('session.completed', 'session.failed', 'assistant.message')
         ORDER BY sequence_no DESC LIMIT 20",
    )?;
    let payloads: Vec<String> = stmt
        .query_map([session_id], |r| r.get(0))?
        .filter_map(Result::ok)
        .collect();
    Ok(payloads
        .iter()
        .filter_map(|p| serde_json::from_str::<Value>(p).ok())
        .find_map(|v| v.pointer(&format!("/aaop_blocks/{fence}")).cloned()))
}

/// The planning agent's reply without its plan block (what the discussion shows).
fn reported_reply(conn: &Connection, session_id: &str) -> AppResult<String> {
    let mut stmt = conn.prepare(
        "SELECT event_type, payload_json FROM agent_events WHERE session_id = ?1
           AND event_type IN ('session.completed', 'session.failed', 'assistant.message')
         ORDER BY sequence_no DESC LIMIT 20",
    )?;
    let rows: Vec<(String, String)> = stmt
        .query_map([session_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .filter_map(Result::ok)
        .collect();
    let text = rows
        .iter()
        .filter_map(|(kind, p)| {
            let v = serde_json::from_str::<Value>(p).ok()?;
            let key = if kind == "assistant.message" {
                "text"
            } else {
                "result"
            };
            v.get(key).and_then(Value::as_str).map(str::to_owned)
        })
        .find(|t| !t.trim().is_empty())
        .unwrap_or_default();
    Ok(without_plan_block(&text))
}

/// `text` without its fenced `aaop_plan` block (a cut-off block is dropped too).
pub fn without_plan_block(text: &str) -> String {
    crate::application::handoffs::without_block(text, PLAN_FENCE)
}

fn reported_outline(conn: &Connection, session_id: &str) -> AppResult<Option<PlanOutline>> {
    let mut stmt = conn.prepare(
        "SELECT payload_json FROM agent_events WHERE session_id = ?1
           AND event_type IN ('session.completed', 'session.failed', 'assistant.message')
         ORDER BY sequence_no DESC LIMIT 20",
    )?;
    let payloads: Vec<String> = stmt
        .query_map([session_id], |r| r.get(0))?
        .filter_map(Result::ok)
        .collect();
    Ok(payloads
        .iter()
        .filter_map(|p| serde_json::from_str::<Value>(p).ok())
        .find_map(|v| v.pointer(&format!("/aaop_blocks/{PLAN_FENCE}")).cloned())
        .and_then(|v| serde_json::from_value::<PlanOutline>(v).ok()))
}

/// The interviewer's `aaop_questions` block from the end of its session.
fn reported_questions(conn: &Connection, session_id: &str) -> AppResult<Option<InterviewReport>> {
    let mut stmt = conn.prepare(
        "SELECT payload_json FROM agent_events WHERE session_id = ?1
           AND event_type IN ('session.completed', 'session.failed', 'assistant.message')
         ORDER BY sequence_no DESC LIMIT 20",
    )?;
    let payloads: Vec<String> = stmt
        .query_map([session_id], |r| r.get(0))?
        .filter_map(Result::ok)
        .collect();
    Ok(payloads
        .iter()
        .filter_map(|p| serde_json::from_str::<Value>(p).ok())
        .find_map(|v| {
            v.pointer(&format!("/aaop_blocks/{QUESTIONS_FENCE}"))
                .cloned()
        })
        .and_then(|v| serde_json::from_value::<InterviewReport>(v).ok()))
}

impl PlanService {
    pub fn new(
        db: Db,
        sup: Arc<Supervisor>,
        sink: Arc<dyn EventSink>,
        data_dir: &Path,
    ) -> Arc<Self> {
        Arc::new(Self {
            db,
            sup,
            sink,
            data_dir: data_dir.to_path_buf(),
            verifier: std::sync::OnceLock::new(),
            lock: Mutex::new(()),
        })
    }

    pub fn set_verifier(
        &self,
        verifier: Arc<crate::application::verification::VerificationService>,
    ) {
        let _ = self.verifier.set(verifier);
    }

    fn guard(&self) -> AppResult<std::sync::MutexGuard<'_, ()>> {
        self.lock
            .lock()
            .map_err(|_| AppError::Internal("plan lock poisoned".into()))
    }

    pub fn detail(&self, plan_id: &str) -> AppResult<PlanDetail> {
        self.db.with(|conn| detail(conn, plan_id))
    }

    pub fn list(&self) -> AppResult<Vec<PlanDetail>> {
        self.db.with(|conn| {
            plans::list(conn)?
                .into_iter()
                .map(|p| detail(conn, &p.id))
                .collect()
        })
    }

    /// Creates the plan branch and worktree from HEAD and commits the plan's documents there:
    /// the imported files and the brief, in `docs/plan/` (ADR-022). The repository's own
    /// branches are not touched.
    pub fn create(&self, input: NewPlan) -> AppResult<Plan> {
        plans::validate(&input)?;
        let sources = check_documents(&input.documents)?;
        let project = self
            .db
            .with(|conn| projects::get(conn, &input.project_id))?;
        if !project.is_git {
            return Err(AppError::InvalidInput(
                "plans need a Git repository: each step runs in its own worktree".into(),
            ));
        }
        let root = PathBuf::from(&project.root_path);
        let base = git::head(&root)?;
        let tag = short_id(&crate::domain::new_id());
        let name = format!("plan-{}-{tag}", slug(&input.title));
        let branch = format!("aaop/{name}");
        let path = self
            .data_dir
            .join("worktrees")
            .join(short_id(&project.id))
            .join(&name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| AppError::Internal(format!("cannot create worktree folder: {e}")))?;
        }
        git::worktree_add(&root, &path, &branch, &base)?;

        let dir = path.join(DOCS_DIR);
        std::fs::create_dir_all(&dir)
            .map_err(|e| AppError::Internal(format!("cannot create {DOCS_DIR}: {e}")))?;
        let mut documents = Vec::new();
        for (source, file_name) in document_names(&sources) {
            std::fs::copy(&source, dir.join(&file_name)).map_err(|e| {
                AppError::InvalidInput(format!("could not copy {}: {e}", source.display()))
            })?;
            documents.push(format!("{DOCS_DIR}/{file_name}"));
        }
        if !input.brief.trim().is_empty() {
            std::fs::write(
                dir.join(BRIEF_FILE),
                format!("# {}\n\n{}\n", input.title.trim(), input.brief.trim()),
            )
            .map_err(|e| AppError::Internal(format!("could not write the brief: {e}")))?;
            documents.push(format!("{DOCS_DIR}/{BRIEF_FILE}"));
        }
        git::commit_paths(
            &path,
            &[DOCS_DIR],
            &format!("Plan documents: {}", input.title.trim()),
        )?;

        let plan = self.db.with(|conn| {
            plans::insert(
                conn,
                &plans::PlanRecord {
                    input: &input,
                    documents: &documents,
                    base_commit: &base,
                    branch: &branch,
                    worktree: &path.to_string_lossy(),
                },
            )
        })?;
        self.sink.plan_updated(&plan.id);
        Ok(plan)
    }

    /// Asks a read-only planning agent for an outline (Claude Code only).
    pub fn start_drafting(&self, plan_id: &str) -> AppResult<Plan> {
        let _guard = self.guard()?;
        let plan = self.db.with(|conn| plans::get(conn, plan_id))?;
        if plan.status != PlanStatus::Draft {
            return Err(AppError::InvalidInput(
                "only a draft plan can be drafted again".into(),
            ));
        }
        if plan.provider != Provider::ClaudeCode {
            return Err(AppError::InvalidInput(
                "the planning agent runs on Claude Code; with other agents, add the steps yourself"
                    .into(),
            ));
        }
        let hint = self
            .db
            .with(|conn| Ok(needs_e2e_hint(conn, &plan.project_id)))?;
        // A reopened plan plans its next milestones from the feedback and the updated
        // requirements (ADR-031).
        let mut prompt = match plan.clarify.as_ref().and_then(|c| c.feedback.clone()) {
            Some(feedback) if plan.round > 0 => {
                let outline = self.db.with(|conn| plans::outline(conn, plan_id))?;
                let mut p = reopen_prompt(&plan, &outline, &feedback)?;
                p.push_str(&format!(
                    "\nThe requirements in `{DOCS_DIR}/{REQUIREMENTS_FILE}` were updated for this \
round (see its Changes section); plan from them.\n"
                ));
                p
            }
            _ => planner_prompt(&plan),
        };
        if hint {
            prompt.push_str(E2E_HINT);
        }
        let session = self.sup.launch_with(
            LaunchInput {
                project_id: plan.project_id.clone(),
                task_id: None,
                prompt,
                installation_id: None,
                resume: false,
            },
            LaunchOptions {
                policy: Some(planner_policy()),
                working_dir: plan.worktree_path.as_ref().map(PathBuf::from),
                resume_session_id: None,
                title: Some(format!("Planning: {}", plan.title)),
            },
        )?;
        let plan = self.db.with(|conn| {
            plans::set_planner_session(conn, plan_id, &session.id)?;
            plans::set_status(
                conn,
                plan_id,
                PlanStatus::Drafting,
                Some("The planning agent is reading the document."),
            )
        })?;
        self.sink.plan_updated(plan_id);
        Ok(plan)
    }

    /// Reopens a done plan with the user's feedback (ADR-028): the planning agent proposes the
    /// next milestones, which run on the same plan branch once approved.
    pub fn reopen(&self, plan_id: &str, feedback: &str) -> AppResult<PlanDetail> {
        self.reopen_with(plan_id, feedback, false)
    }

    /// As `reopen`; with `clarify_first` the interviewer asks about the feedback and updates
    /// `REQUIREMENTS.md` before the planning agent proposes the next milestones (ADR-031).
    pub fn reopen_with(
        &self,
        plan_id: &str,
        feedback: &str,
        clarify_first: bool,
    ) -> AppResult<PlanDetail> {
        let feedback = feedback.trim();
        if feedback.is_empty() {
            return Err(AppError::InvalidInput(
                "write what is missing or what to add".into(),
            ));
        }
        {
            let _guard = self.guard()?;
            let (plan, outline) = self
                .db
                .with(|conn| Ok((plans::get(conn, plan_id)?, plans::outline(conn, plan_id)?)))?;
            if plan.status != PlanStatus::Done {
                return Err(AppError::InvalidInput(
                    "only a done plan can be reopened".into(),
                ));
            }
            if plan.provider != Provider::ClaudeCode {
                return Err(AppError::InvalidInput(
                    "the planning agent runs on Claude Code; start a new plan for other agents"
                        .into(),
                ));
            }
            let Some(worktree) = plan
                .worktree_path
                .as_deref()
                .filter(|p| Path::new(p).is_dir())
                .map(PathBuf::from)
            else {
                return Err(AppError::InvalidInput(
                    "the plan's worktree is gone; start a new plan from its branch".into(),
                ));
            };
            if clarify_first {
                let plan = self.db.with(|conn| {
                    plans::begin_round(conn, plan_id)?;
                    plans::add_message(
                        conn,
                        plan_id,
                        "user",
                        feedback,
                        Some("Reopened with changes"),
                        None,
                    )?;
                    plans::get(conn, plan_id)
                })?;
                let clarify = Clarify {
                    feedback: Some(feedback.to_owned()),
                    requirements: plan.clarify.as_ref().and_then(|c| c.requirements.clone()),
                    ..Clarify::default()
                };
                self.launch_interview(&plan, clarify, false)?;
                drop(worktree);
                self.sink.plan_updated(plan_id);
                return self.detail(plan_id);
            }
            let session = self.sup.launch_with(
                LaunchInput {
                    project_id: plan.project_id.clone(),
                    task_id: None,
                    prompt: {
                        let mut p = reopen_prompt(&plan, &outline, feedback)?;
                        if self
                            .db
                            .with(|conn| Ok(needs_e2e_hint(conn, &plan.project_id)))?
                        {
                            p.push_str(E2E_HINT);
                        }
                        p
                    },
                    installation_id: None,
                    resume: false,
                },
                LaunchOptions {
                    policy: Some(planner_policy()),
                    working_dir: Some(worktree),
                    resume_session_id: None,
                    title: Some(format!("Reopening: {}", plan.title)),
                },
            )?;
            self.db.with(|conn| {
                plans::begin_round(conn, plan_id)?;
                plans::add_message(
                    conn,
                    plan_id,
                    "user",
                    feedback,
                    Some("Reopened with changes"),
                    None,
                )?;
                plans::set_planner_session(conn, plan_id, &session.id)?;
                plans::set_status(
                    conn,
                    plan_id,
                    PlanStatus::Drafting,
                    Some("The planning agent is planning the next milestones."),
                )?;
                Ok(())
            })?;
        }
        self.sink.plan_updated(plan_id);
        self.detail(plan_id)
    }

    /// Drops the milestones proposed after reopening; the plan is done again.
    pub fn discard_reopen(&self, plan_id: &str) -> AppResult<PlanDetail> {
        {
            let _guard = self.guard()?;
            self.db.with(|conn| {
                let plan = plans::get(conn, plan_id)?;
                if plan.round == 0 || plan.status != PlanStatus::Draft {
                    return Err(AppError::InvalidInput(
                        if plan.status == PlanStatus::Drafting {
                            "the planning agent is still answering".into()
                        } else {
                            "only the draft of a reopened plan can be dropped".into()
                        },
                    ));
                }
                plans::end_round(conn, plan_id)?;
                plans::add_message(
                    conn,
                    plan_id,
                    "user",
                    "Dropped the new milestones.",
                    None,
                    None,
                )?;
                plans::set_status(
                    conn,
                    plan_id,
                    PlanStatus::Done,
                    Some("Every milestone is merged into the plan branch."),
                )?;
                Ok(())
            })?;
        }
        self.sink.plan_updated(plan_id);
        self.detail(plan_id)
    }

    /// A draft that has no steps yet may be clarified (ADR-029).
    fn clarifiable(plan: &Plan, steps: usize) -> AppResult<()> {
        if plan.status != PlanStatus::Draft {
            return Err(AppError::InvalidInput(
                if plan.status == PlanStatus::Drafting {
                    "an agent is still working on the plan".into()
                } else {
                    "requirements are clarified before the plan is approved".into()
                },
            ));
        }
        if steps > 0 {
            return Err(AppError::InvalidInput(
                "the plan already has steps; discuss changes with the planning agent instead"
                    .into(),
            ));
        }
        if plan.provider != Provider::ClaudeCode {
            return Err(AppError::InvalidInput(
                "the interviewer runs on Claude Code; with other agents, add the steps yourself"
                    .into(),
            ));
        }
        Ok(())
    }

    /// Starts an interview turn: read-only, in the plan's worktree (the caller holds the guard).
    fn launch_interview(&self, plan: &Plan, mut clarify: Clarify, finish: bool) -> AppResult<()> {
        let session = self.sup.launch_with(
            LaunchInput {
                project_id: plan.project_id.clone(),
                task_id: None,
                prompt: interview_prompt(plan, &clarify, finish),
                installation_id: None,
                resume: false,
            },
            LaunchOptions {
                policy: Some(planner_policy()),
                working_dir: plan.worktree_path.as_ref().map(PathBuf::from),
                resume_session_id: None,
                title: Some(format!("Clarifying: {}", plan.title)),
            },
        )?;
        clarify.state = "working".into();
        clarify.session_id = Some(session.id.clone());
        clarify.note = None;
        self.db.with(|conn| {
            plans::set_clarify(conn, &plan.id, &clarify)?;
            plans::set_status(
                conn,
                &plan.id,
                PlanStatus::Drafting,
                Some(if finish {
                    "The interviewer is writing the requirements."
                } else {
                    "The interviewer is reading the documents."
                }),
            )?;
            Ok(())
        })
    }

    /// Asks the interviewer for questions about what is unclear before planning (ADR-029).
    pub fn start_clarify(&self, plan_id: &str) -> AppResult<PlanDetail> {
        {
            let _guard = self.guard()?;
            let (plan, steps) = self
                .db
                .with(|conn| Ok((plans::get(conn, plan_id)?, open_steps(conn, plan_id)?)))?;
            Self::clarifiable(&plan, steps)?;
            self.launch_interview(&plan, Clarify::default(), false)?;
        }
        self.sink.plan_updated(plan_id);
        self.detail(plan_id)
    }

    /// Records the answers to the open round, then asks for the next round, or the requirements
    /// when `finish` (or after the last round).
    pub fn answer_questions(
        &self,
        plan_id: &str,
        answers: &std::collections::HashMap<String, Answer>,
        finish: bool,
    ) -> AppResult<PlanDetail> {
        {
            let _guard = self.guard()?;
            let (plan, steps) = self
                .db
                .with(|conn| Ok((plans::get(conn, plan_id)?, open_steps(conn, plan_id)?)))?;
            Self::clarifiable(&plan, steps)?;
            let mut clarify = plan
                .clarify
                .clone()
                .filter(|c| c.state == "asking")
                .ok_or_else(|| AppError::InvalidInput("no questions are waiting".into()))?;
            if let Some(round) = clarify.rounds.last_mut() {
                round.answers = answers
                    .iter()
                    .filter(|(id, _)| round.questions.iter().any(|q| &q.id == *id))
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
            }
            let finish = finish || clarify.rounds.len() >= MAX_CLARIFY_ROUNDS;
            self.launch_interview(&plan, clarify, finish)?;
        }
        self.sink.plan_updated(plan_id);
        self.detail(plan_id)
    }

    /// Goes straight to planning without an interview.
    pub fn skip_clarify(&self, plan_id: &str) -> AppResult<PlanDetail> {
        {
            let _guard = self.guard()?;
            self.db.with(|conn| {
                let plan = plans::get(conn, plan_id)?;
                Self::clarifiable(&plan, open_steps(conn, plan_id)?)?;
                let mut clarify = plan.clarify.unwrap_or_default();
                clarify.state = "skipped".into();
                plans::set_clarify(conn, plan_id, &clarify)
            })?;
        }
        self.sink.plan_updated(plan_id);
        self.detail(plan_id)
    }

    /// Writes the requirements to `docs/plan/REQUIREMENTS.md` on the plan branch, commits them
    /// and lists the file among the plan's documents. The caller holds the guard.
    fn write_requirements(&self, plan: &Plan, text: &str) -> AppResult<()> {
        let worktree = plan
            .worktree_path
            .as_deref()
            .map(PathBuf::from)
            .filter(|p| p.is_dir())
            .ok_or_else(|| AppError::InvalidInput("the plan's worktree is missing".into()))?;
        let dir = worktree.join(DOCS_DIR);
        std::fs::create_dir_all(&dir)
            .map_err(|e| AppError::Internal(format!("cannot create {DOCS_DIR}: {e}")))?;
        let body = format!("{}\n", text.trim_end());
        let file = dir.join(REQUIREMENTS_FILE);
        if std::fs::read_to_string(&file).ok().as_deref() != Some(body.as_str()) {
            std::fs::write(&file, &body).map_err(|e| {
                AppError::Internal(format!("could not write the requirements: {e}"))
            })?;
            git::commit_paths(
                &worktree,
                &[&format!("{DOCS_DIR}/{REQUIREMENTS_FILE}")],
                &format!("Plan requirements: {}", plan.title.trim()),
            )?;
        }
        let path = format!("{DOCS_DIR}/{REQUIREMENTS_FILE}");
        if !plan.documents.contains(&path) {
            let mut documents = plan.documents.clone();
            documents.push(path);
            self.db
                .with(|conn| plans::set_documents(conn, &plan.id, &documents))?;
        }
        Ok(())
    }

    /// The user's edit of the requirements, committed on the plan branch.
    pub fn save_requirements(&self, plan_id: &str, text: &str) -> AppResult<PlanDetail> {
        if text.trim().is_empty() {
            return Err(AppError::InvalidInput(
                "the requirements cannot be empty".into(),
            ));
        }
        {
            let _guard = self.guard()?;
            let plan = self.db.with(|conn| plans::get(conn, plan_id))?;
            if !matches!(plan.status, PlanStatus::Draft) {
                return Err(AppError::InvalidInput(
                    "the requirements can be edited while the plan is a draft".into(),
                ));
            }
            self.write_requirements(&plan, text)?;
            let mut clarify = plan.clarify.clone().unwrap_or_default();
            clarify.state = "done".into();
            clarify.requirements = Some(text.trim().to_owned());
            self.db
                .with(|conn| plans::set_clarify(conn, plan_id, &clarify))?;
        }
        self.sink.plan_updated(plan_id);
        self.detail(plan_id)
    }

    /// The user tried a milestone waiting for review and found something wrong (ADR-031): a fix
    /// step joins the milestone, after all its steps, and the milestone is checked again once it
    /// is merged. Larger changes wait for Reopen with changes.
    pub fn request_changes(&self, plan_id: &str, feedback: &str) -> AppResult<PlanDetail> {
        let feedback = feedback.trim();
        if feedback.is_empty() {
            return Err(AppError::InvalidInput("write what is wrong".into()));
        }
        {
            let _guard = self.guard()?;
            self.db.with(|conn| {
                let plan = plans::get(conn, plan_id)?;
                if plan.status != PlanStatus::MilestoneReview {
                    return Err(AppError::InvalidInput(
                        "changes are requested while a milestone waits for review".into(),
                    ));
                }
                let milestone = plans::milestones(conn, plan_id)?
                    .into_iter()
                    .find(|m| m.approved_at.is_none())
                    .ok_or_else(|| AppError::Internal("no open milestone".into()))?;
                let steps = plans::steps(conn, plan_id)?;
                let in_milestone: Vec<&PlanStep> = steps
                    .iter()
                    .filter(|s| s.milestone_id == milestone.id)
                    .collect();
                let prefix = format!("m{}-fix", milestone.position + 1);
                let n = (1..)
                    .find(|n| !steps.iter().any(|s| s.key == format!("{prefix}-{n}")))
                    .unwrap_or(1);
                let first_line = feedback.lines().next().unwrap_or(feedback).trim();
                let title: String = first_line.chars().take(70).collect();
                let mut objective = format!(
                    "The user tried milestone \"{}\" and asked for changes:\n\n{feedback}\n\nFix \
this on top of the milestone's merged work without undoing it.",
                    milestone.name
                );
                if !milestone.checklist.is_empty() {
                    objective.push_str("\n\nWhat the user tries at this milestone:\n");
                    for item in &milestone.checklist {
                        objective.push_str(&format!("- {item}\n"));
                    }
                }
                if plan
                    .documents
                    .iter()
                    .any(|d| d.ends_with(REQUIREMENTS_FILE))
                {
                    objective.push_str(&format!(
                        "\nThe confirmed requirements are in `{DOCS_DIR}/{REQUIREMENTS_FILE}`."
                    ));
                }
                let step = crate::domain::plan::StepOutline {
                    key: format!("{prefix}-{n}"),
                    title: format!("Fix: {title}"),
                    objective,
                    sections: Vec::new(),
                    constraints: Vec::new(),
                    acceptance_criteria: vec![crate::domain::plan::Criterion::new(
                        format!("What the user reported is fixed: {title}"),
                        CriterionCheck::You,
                    )],
                    depends_on: in_milestone.iter().map(|s| s.key.clone()).collect(),
                };
                let step_id = plans::add_step(conn, plan_id, &milestone.id, &step)?;
                let added = plans::step(conn, &step_id)?;
                create_step_task(conn, &plan, &added)?;
                plans::set_milestone_check(conn, &milestone.id, None, None)?;
                plans::add_message(
                    conn,
                    plan_id,
                    "user",
                    feedback,
                    Some("Requested changes"),
                    None,
                )?;
                plans::set_status(
                    conn,
                    plan_id,
                    PlanStatus::Active,
                    Some("Fixing what you found; the milestone comes back for review after."),
                )?;
                Ok(())
            })?;
        }
        self.sink.plan_updated(plan_id);
        self.reconcile(plan_id)?;
        self.detail(plan_id)
    }

    /// Sends the user's message to the planning agent (ADR-022). The agent continues its
    /// conversation when the provider can resume, otherwise starts over from the documents with
    /// the current outline. A reply with a plan block replaces the draft; an answer alone keeps
    /// it.
    pub fn discuss(&self, plan_id: &str, message: &str) -> AppResult<PlanDetail> {
        let message = message.trim();
        if message.is_empty() {
            return Err(AppError::InvalidInput(
                "write a message for the planning agent".into(),
            ));
        }
        {
            let _guard = self.guard()?;
            let (plan, outline) = self
                .db
                .with(|conn| Ok((plans::get(conn, plan_id)?, plans::outline(conn, plan_id)?)))?;
            if plan.status != PlanStatus::Draft {
                return Err(AppError::InvalidInput(
                    if plan.status == PlanStatus::Drafting {
                        "the planning agent is still answering".into()
                    } else {
                        "the plan can be discussed while it is a draft".into()
                    },
                ));
            }
            if plan.provider != Provider::ClaudeCode {
                return Err(AppError::InvalidInput(
                    "the planning agent runs on Claude Code; with other agents, edit the steps yourself"
                        .into(),
                ));
            }
            let request = discussion_prompt(message, &outline)?;
            let base = LaunchOptions {
                policy: Some(planner_policy()),
                working_dir: plan.worktree_path.as_ref().map(PathBuf::from),
                resume_session_id: None,
                title: Some(format!("Plan discussion: {}", plan.title)),
            };
            let input = |prompt: String| LaunchInput {
                project_id: plan.project_id.clone(),
                task_id: None,
                prompt,
                installation_id: None,
                resume: false,
            };
            let resumed = plan.planner_session_id.as_ref().and_then(|previous| {
                self.sup
                    .launch_with(
                        input(request.clone()),
                        LaunchOptions {
                            resume_session_id: Some(previous.clone()),
                            ..base.clone()
                        },
                    )
                    .ok()
            });
            let session = match resumed {
                Some(session) => session,
                // No conversation to continue: the documents, the outline and the request.
                None => self
                    .sup
                    .launch_with(input(format!("{}\n{request}", planner_prompt(&plan))), base)?,
            };
            self.db.with(|conn| {
                plans::add_message(conn, plan_id, "user", message, None, None)?;
                plans::set_planner_session(conn, plan_id, &session.id)?;
                plans::set_status(
                    conn,
                    plan_id,
                    PlanStatus::Drafting,
                    Some("The planning agent is answering."),
                )?;
                Ok(())
            })?;
        }
        self.sink.plan_updated(plan_id);
        self.detail(plan_id)
    }

    /// Saves the user's edits to a draft. Problems are reported, not refused, so work in
    /// progress can be kept.
    pub fn save_outline(&self, plan_id: &str, outline: &PlanOutline) -> AppResult<PlanDetail> {
        let _guard = self.guard()?;
        let detail = self.db.with(|conn| {
            let plan = plans::get(conn, plan_id)?;
            if plan.status != PlanStatus::Draft {
                return Err(AppError::InvalidInput(
                    "the steps can be edited while the plan is a draft".into(),
                ));
            }
            plans::replace_outline(conn, plan_id, outline)?;
            detail(conn, plan_id)
        })?;
        self.sink.plan_updated(plan_id);
        Ok(detail)
    }

    /// Creates the plan branch and worktree and one task per step, then starts the plan.
    pub fn approve(&self, plan_id: &str) -> AppResult<PlanDetail> {
        {
            let _guard = self.guard()?;
            let (plan, outline, steps) = self.db.with(|conn| {
                let plan = plans::get(conn, plan_id)?;
                let outline = plans::outline(conn, plan_id)?;
                let steps = plans::steps(conn, plan_id)?;
                Ok((plan, outline, steps))
            })?;
            if plan.status != PlanStatus::Draft {
                return Err(AppError::InvalidInput(
                    "only a draft plan can be approved".into(),
                ));
            }
            let problems = outline.problems();
            if !problems.is_empty() {
                return Err(AppError::InvalidInput(
                    problems
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join("; "),
                ));
            }
            // The plan branch and worktree were created with the plan (`create`).
            if plan
                .worktree_path
                .as_deref()
                .is_none_or(|p| !Path::new(p).is_dir())
            {
                return Err(AppError::InvalidInput(
                    "the plan's worktree is missing; create the plan again".into(),
                ));
            }
            self.db.with(|conn| {
                // A reopened plan keeps the tasks of its finished steps (ADR-028).
                for step in steps.iter().filter(|s| s.task_id.is_none()) {
                    create_step_task(conn, &plan, step)?;
                }
                if plan.integration_task_id.is_some() {
                    return plans::set_status(conn, plan_id, PlanStatus::Active, None);
                }
                // The hidden task that checks the plan branch at milestone gates (M9.2).
                let checks = crate::application::tasks::create(
                    conn,
                    NewTask {
                        project_id: Some(plan.project_id.clone()),
                        contract: TaskContract {
                            title: format!("Plan branch checks: {}", plan.title),
                            description: String::new(),
                            objective: "Run the project's checks on the plan branch at each milestone gate."
                                .into(),
                            constraints: Vec::new(),
                            acceptance_criteria: Vec::new(),
                            delivery_requirements: Vec::new(),
                        },
                        priority: TaskPriority::Normal,
                        budget_max_attempts: None,
                        budget_max_duration_seconds: None,
                        budget_max_cost_usd: None,
                        permission_policy: PermissionPolicy::default(),
                        provider: plan.provider,
                    },
                )?;
                conn.execute(
                    "UPDATE tasks SET kind = 'integration', worktree_path = ?2, branch_name = ?3,
                        base_ref = ?4 WHERE id = ?1",
                    rusqlite::params![checks.id, plan.worktree_path, plan.branch_name, plan.base_commit],
                )?;
                plans::set_integration_task(conn, plan_id, &checks.id)?;
                plans::set_status(conn, plan_id, PlanStatus::Active, None)
            })?;
        }
        self.sink.plan_updated(plan_id);
        self.reconcile(plan_id)?;
        self.detail(plan_id)
    }

    /// Merges a checked step into the plan branch (the user's decision, ADR-022). The step's
    /// worktree is recorded as a snapshot commit without touching it.
    pub fn merge_step(&self, step_id: &str) -> AppResult<PlanDetail> {
        let plan_id = {
            let _guard = self.guard()?;
            self.merge_step_locked(step_id, None)?
        };
        self.sink.plan_updated(&plan_id);
        self.reconcile(&plan_id)?;
        self.detail(&plan_id)
    }

    /// The merge itself; the caller holds the guard. `by_aaop` is the note kept on a step that
    /// AAOP merged on its own (Merge automatically, ADR-024).
    fn merge_step_locked(&self, step_id: &str, by_aaop: Option<&str>) -> AppResult<String> {
        {
            let (plan, step, task) = self.db.with(|conn| {
                let step = plans::step(conn, step_id)?;
                let plan = plans::get(conn, &step.plan_id)?;
                let task = step
                    .task_id
                    .as_deref()
                    .map(|id| tasks::get(conn, id))
                    .transpose()?;
                Ok((plan, step, task))
            })?;
            // A step the reviewer did not approve can still be merged: its checks passed.
            let reviewed_but_not_approved = step.status == StepStatus::NeedsYou
                && stored_review(&step).is_some_and(|r| r.verdict == "changes_requested")
                && task.as_ref().is_some_and(|t| {
                    matches!(t.status, TaskStatus::Succeeded | TaskStatus::AcceptedManual)
                });
            if step.status != StepStatus::AwaitingMerge && !reviewed_but_not_approved {
                let unverified = task
                    .as_ref()
                    .is_some_and(|t| t.status == TaskStatus::CompletedUnverified);
                return Err(AppError::InvalidInput(if unverified {
                    "the step has no checks: accept its task first, then merge".into()
                } else {
                    "only a step whose checks passed can be merged".into()
                }));
            }
            if plan.status.is_finished() {
                return Err(AppError::InvalidInput("the plan has ended".into()));
            }
            let task = task.ok_or_else(|| AppError::Internal("step without task".into()))?;
            let (Some(worktree), None) = (&task.worktree_path, &task.worktree_removed_at) else {
                return Err(AppError::InvalidInput(
                    "the step's worktree is gone; nothing to merge".into(),
                ));
            };
            let plan_tree = plan
                .worktree_path
                .clone()
                .ok_or_else(|| AppError::Internal("plan without worktree".into()))?;
            let before = git::head(Path::new(worktree))?;
            let snapshot = git::snapshot_commit(
                Path::new(worktree),
                &format!(
                    "{}\n\nAAOP plan step {} ({})",
                    step.title, step.key, plan.title
                ),
                &format!("refs/aaop/plans/{}/{}", short_id(&plan.id), slug(&step.key)),
            )?;
            let outcome = git::merge_no_ff(
                Path::new(&plan_tree),
                &snapshot,
                &format!("Merge plan step {}: {}", step.key, step.title),
            )?;
            self.db.with(|conn| {
                match &outcome {
                    MergeOutcome::Merged(merge) => {
                        plans::set_step_merged(conn, step_id, &snapshot, merge)?;
                        // The step's branch now holds what was merged, and its worktree reads
                        // clean (ADR-030).
                        if let Some(branch) = task.branch_name.as_deref()
                            && let Err(e) =
                                git::adopt_snapshot(Path::new(worktree), branch, &snapshot, &before)
                        {
                            eprintln!("AAOP could not move {branch} to the merged step: {e}");
                        }
                        if let Some(note) = by_aaop {
                            plans::set_step_reason(conn, step_id, Some(note))?;
                        }
                    }
                    MergeOutcome::Conflict(files) => {
                        plans::set_step_status(
                            conn,
                            step_id,
                            StepStatus::Conflict,
                            Some(&format!(
                                "Conflicts with the plan branch in {}. Ask the agent to bring in \
the plan branch and resolve them, or skip the step.",
                                files.join(", ")
                            )),
                        )?;
                    }
                }
                Ok(())
            })?;
            // A conflict goes back to the step's agent while retries are left (M9.2).
            if matches!(outcome, MergeOutcome::Conflict(_))
                && plan.status == PlanStatus::Active
                && step.auto_retries_used < plan.max_auto_retries
            {
                let step = self.db.with(|conn| plans::step(conn, step_id))?;
                let message = conflict_message(
                    plan.branch_name.as_deref().unwrap_or(""),
                    step.status_reason.as_deref().unwrap_or(""),
                );
                let reason = format!(
                    "Automatic retry {}/{}: conflicts with the plan branch",
                    step.auto_retries_used + 1,
                    plan.max_auto_retries
                );
                self.restart_step(&step, &message, &reason, true)?;
            }
            if matches!(outcome, MergeOutcome::Merged(_))
                && let Err(e) = self.commit_handoff(&plan_tree, step_id)
            {
                // The merge stands; the note is still in every later step's prompt.
                eprintln!(
                    "AAOP could not commit the handoff note of {}: {e}",
                    step.key
                );
            }
            Ok(plan.id)
        }
    }

    /// Writes the merged step's handoff note to `docs/plan/handoffs/<key>.md` and commits it on
    /// the plan branch, so the steps after it can read it in full (ADR-022).
    fn commit_handoff(&self, plan_tree: &str, step_id: &str) -> AppResult<()> {
        let (key, note) = self.db.with(|conn| {
            let step = plans::step(conn, step_id)?;
            let note = crate::application::handoffs::note(conn, &step)?;
            Ok((step.key, note))
        })?;
        let relative = crate::application::handoffs::handoff_path(&key);
        let path = Path::new(plan_tree).join(&relative);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                AppError::Internal(format!("cannot create the handoff folder: {e}"))
            })?;
        }
        std::fs::write(&path, note)
            .map_err(|e| AppError::Internal(format!("cannot write the handoff note: {e}")))?;
        git::commit_paths(
            Path::new(plan_tree),
            &[relative.as_str()],
            &format!("Handoff: {key}"),
        )?;
        Ok(())
    }

    /// The step's agent merges the plan branch into its own branch and resolves the conflict;
    /// then the checks run again and the step comes back for merging.
    pub fn resolve_conflict(&self, step_id: &str) -> AppResult<PlanDetail> {
        let plan_id = {
            let _guard = self.guard()?;
            let (plan, step) = self.db.with(|conn| {
                let step = plans::step(conn, step_id)?;
                Ok((plans::get(conn, &step.plan_id)?, step))
            })?;
            if step.status != StepStatus::Conflict {
                return Err(AppError::InvalidInput("the step has no conflict".into()));
            }
            let message = conflict_message(
                plan.branch_name.as_deref().unwrap_or(""),
                step.status_reason.as_deref().unwrap_or(""),
            );
            self.restart_step(
                &step,
                &message,
                "Resolving the conflict with the plan branch",
                false,
            )?;
            plan.id
        };
        self.sink.plan_updated(&plan_id);
        self.detail(&plan_id)
    }

    /// Starts the next turn of a step's agent with `message` (a retry, a fix or a conflict).
    /// The caller holds the plan lock. `counts` spends one of the step's automatic retries.
    fn restart_step(
        &self,
        step: &PlanStep,
        message: &str,
        reason: &str,
        counts: bool,
    ) -> AppResult<()> {
        let task_id = step
            .task_id
            .clone()
            .ok_or_else(|| AppError::Internal("step without task".into()))?;
        self.db.with(|conn| {
            let task = tasks::get(conn, &task_id)?;
            if matches!(
                task.status,
                TaskStatus::Succeeded | TaskStatus::AcceptedManual
            ) {
                tasks::transition(
                    conn,
                    &task_id,
                    &user_request(TaskStatus::Ready, Some(reason)),
                )?;
            }
            Ok(())
        })?;
        let session = self.sup.continue_with(&task_id, message)?;
        self.db.with(|conn| {
            plans::set_step_orchestrated(conn, &step.id, &session.id)?;
            plans::set_step_status(conn, &step.id, StepStatus::Running, Some(reason))?;
            if counts {
                plans::add_step_retry(conn, &step.id)?;
            }
            // The new work gets a new review.
            plans::set_step_review(conn, &step.id, None)?;
            plans::set_step_review_session(conn, &step.id, None)?;
            Ok(())
        })
    }

    /// The user asks the step's agent to fix what the reviewer found (no retry is spent).
    pub fn fix_step(&self, step_id: &str) -> AppResult<PlanDetail> {
        let plan_id = {
            let _guard = self.guard()?;
            let step = self.db.with(|conn| plans::step(conn, step_id))?;
            let review = stored_review(&step)
                .filter(|r| r.verdict == "changes_requested")
                .ok_or_else(|| {
                    AppError::InvalidInput("the reviewer asked for no changes".into())
                })?;
            self.restart_step(
                &step,
                &crate::application::review::fix_message(&review),
                "Fixing what the reviewer found",
                false,
            )?;
            step.plan_id
        };
        self.sink.plan_updated(&plan_id);
        self.detail(&plan_id)
    }

    /// Runs the plan branch's checks again at the current milestone gate.
    pub fn recheck_milestone(&self, plan_id: &str) -> AppResult<PlanDetail> {
        {
            let _guard = self.guard()?;
            self.db.with(|conn| {
                let plan = plans::get(conn, plan_id)?;
                if plan.status != PlanStatus::MilestoneReview {
                    return Err(AppError::InvalidInput(
                        "no milestone is waiting for approval".into(),
                    ));
                }
                let milestones = plans::milestones(conn, plan_id)?;
                let current = milestones
                    .iter()
                    .find(|m| m.approved_at.is_none())
                    .ok_or_else(|| AppError::Internal("no open milestone".into()))?;
                plans::set_milestone_check(conn, &current.id, None, None)?;
                plans::set_status(conn, plan_id, PlanStatus::Active, None)?;
                Ok(())
            })?;
        }
        self.sink.plan_updated(plan_id);
        self.reconcile(plan_id)?;
        self.detail(plan_id)
    }

    /// Launches a read-only reviewer in the step's worktree (M9.2).
    fn start_review(
        &self,
        plan: &Plan,
        step: &PlanStep,
        task: &crate::domain::task::Task,
    ) -> AppResult<bool> {
        let worktree = task.worktree_path.clone().unwrap_or_default();
        let verified = matches!(
            task.status,
            TaskStatus::Succeeded | TaskStatus::AcceptedManual
        );
        let prepared = (|| -> AppResult<String> {
            let handoff = self
                .db
                .with(|conn| crate::application::handoffs::note(conn, step))?;
            let base = task.base_ref.clone().unwrap_or_default();
            let diff = git::diff(Path::new(&worktree), &base)?;
            let files: Vec<String> = diff.files.iter().map(|f| f.path.clone()).collect();
            let requirements = format!("{DOCS_DIR}/{REQUIREMENTS_FILE}");
            let has_requirements = Path::new(&worktree).join(&requirements).is_file();
            Ok(crate::application::review::prompt_with(
                step,
                &handoff,
                &files,
                &diff.patch,
                has_requirements.then_some(requirements.as_str()),
            ))
        })();
        let launched = prepared.and_then(|prompt| {
            self.sup.launch_with(
                LaunchInput {
                    project_id: plan.project_id.clone(),
                    task_id: None,
                    prompt,
                    installation_id: None,
                    resume: false,
                },
                LaunchOptions {
                    policy: Some(planner_policy()),
                    working_dir: Some(PathBuf::from(&worktree)),
                    resume_session_id: None,
                    title: Some(format!("Review: {}", step.title)),
                },
            )
        });
        self.db.with(|conn| {
            match launched {
                Ok(session) => {
                    plans::set_step_review_session(conn, &step.id, Some(&session.id))?;
                    plans::set_step_status(
                        conn,
                        &step.id,
                        StepStatus::Reviewing,
                        Some(reviewing_reason(verified)),
                    )?;
                }
                Err(e) => {
                    let review = serde_json::json!({
                        "verdict": "none",
                        "summary": format!("No reviewer could run: {e}"),
                        "findings": []
                    });
                    plans::set_step_review(conn, &step.id, Some(&review))?;
                    let (status, reason) = after_review(verified, ReviewEnd::NoReviewer);
                    plans::set_step_status(conn, &step.id, status, Some(&reason))?;
                }
            }
            Ok(true)
        })
    }

    /// Reads the reviewer's verdict once its session has ended.
    fn finish_review(&self, plan: &Plan, step: &PlanStep, session_id: &str) -> AppResult<bool> {
        let (ended, block, verified) = self.db.with(|conn| {
            let session = sessions::get(conn, session_id)?;
            let verified = match &step.task_id {
                Some(id) => matches!(
                    tasks::get(conn, id)?.status,
                    TaskStatus::Succeeded | TaskStatus::AcceptedManual
                ),
                None => false,
            };
            Ok((
                session.status.is_terminal(),
                reported_block(conn, session_id, REVIEW_FENCE)?,
                verified,
            ))
        })?;
        if !ended {
            return self.db.with(|conn| {
                plans::set_step_status(
                    conn,
                    &step.id,
                    StepStatus::Reviewing,
                    Some(reviewing_reason(verified)),
                )
            });
        }
        let parsed = block.as_ref().and_then(crate::application::review::parse);
        let Some(mut review) = parsed else {
            let review = serde_json::json!({
                "verdict": "none",
                "summary": "The reviewer gave no verdict.",
                "findings": [],
                "sessionId": session_id
            });
            return self.db.with(|conn| {
                plans::set_step_review(conn, &step.id, Some(&review))?;
                let (status, reason) = after_review(verified, ReviewEnd::NoVerdict);
                plans::set_step_status(conn, &step.id, status, Some(&reason))
            });
        };
        review.session_id = Some(session_id.to_owned());
        let stored = serde_json::to_value(&review)
            .map_err(|e| AppError::Internal(format!("serialize the review: {e}")))?;
        self.db
            .with(|conn| plans::set_step_review(conn, &step.id, Some(&stored)))?;
        if review.approves() {
            let (status, reason) = after_review(verified, ReviewEnd::Approved);
            return self
                .db
                .with(|conn| plans::set_step_status(conn, &step.id, status, Some(&reason)));
        }
        if plan.status == PlanStatus::Active && step.auto_retries_used < plan.max_auto_retries {
            let reason = format!(
                "Automatic retry {}/{}: the reviewer asked for changes",
                step.auto_retries_used + 1,
                plan.max_auto_retries
            );
            self.restart_step(
                step,
                &crate::application::review::fix_message(&review),
                &reason,
                true,
            )?;
            return Ok(true);
        }
        let (status, reason) = after_review(verified, ReviewEnd::ChangesRequested);
        self.db
            .with(|conn| plans::set_step_status(conn, &step.id, status, Some(&reason)))
    }

    /// Leaves a step out. A running step must be stopped first.
    pub fn skip_step(&self, step_id: &str) -> AppResult<PlanDetail> {
        let plan_id = {
            let _guard = self.guard()?;
            self.db.with(|conn| {
                let step = plans::step(conn, step_id)?;
                if step.status.is_settled() {
                    return Err(AppError::InvalidInput("the step is already settled".into()));
                }
                if let Some(task_id) = &step.task_id {
                    let task = tasks::get(conn, task_id)?;
                    if matches!(
                        task.status,
                        TaskStatus::Queued
                            | TaskStatus::Running
                            | TaskStatus::WaitingForApproval
                            | TaskStatus::Verifying
                    ) {
                        return Err(AppError::InvalidInput("stop the step's agent first".into()));
                    }
                    if !task.status.is_terminal() {
                        tasks::transition(
                            conn,
                            task_id,
                            &user_request(TaskStatus::Cancelled, Some("plan step skipped")),
                        )?;
                    }
                }
                plans::set_step_status(conn, step_id, StepStatus::Skipped, Some("skipped by you"))?;
                Ok(step.plan_id)
            })?
        };
        self.sink.plan_updated(&plan_id);
        self.reconcile(&plan_id)?;
        self.detail(&plan_id)
    }

    /// Changes how many steps run at once, the automatic retries and the reviewer. Takes effect
    /// at the next reconcile: running steps are not stopped, and steps that already used up
    /// their retries are not restarted.
    pub fn update_settings(
        &self,
        plan_id: &str,
        settings: &crate::domain::plan::PlanSettings,
    ) -> AppResult<PlanDetail> {
        {
            let _guard = self.guard()?;
            self.db.with(|conn| {
                let plan = plans::get(conn, plan_id)?;
                if plan.status.is_finished() {
                    return Err(AppError::InvalidInput(
                        "the plan has ended; its settings no longer change anything".into(),
                    ));
                }
                plans::update_settings(conn, plan_id, settings)?;
                Ok(())
            })?;
        }
        self.sink.plan_updated(plan_id);
        self.reconcile(plan_id)?;
        self.detail(plan_id)
    }

    /// Opens the next milestone, or ends the plan after the last one.
    pub fn approve_milestone(&self, plan_id: &str) -> AppResult<PlanDetail> {
        {
            let _guard = self.guard()?;
            self.approve_milestone_locked(plan_id, None)?;
        }
        self.sink.plan_updated(plan_id);
        self.reconcile(plan_id)?;
        self.detail(plan_id)
    }

    /// Opens the next milestone or ends the plan; the caller holds the guard. `by_aaop` is the
    /// reason kept on the plan when AAOP approved the milestone on its own (ADR-024).
    fn approve_milestone_locked(&self, plan_id: &str, by_aaop: Option<&str>) -> AppResult<()> {
        self.db.with(|conn| {
            let plan = plans::get(conn, plan_id)?;
            if plan.status != PlanStatus::MilestoneReview {
                return Err(AppError::InvalidInput(
                    "no milestone is waiting for approval".into(),
                ));
            }
            let milestones = plans::milestones(conn, plan_id)?;
            let Some(current) = milestones.iter().find(|m| m.approved_at.is_none()) else {
                return Err(AppError::Internal("no open milestone".into()));
            };
            plans::approve_milestone(conn, &current.id)?;
            let last = milestones
                .iter()
                .filter(|m| m.approved_at.is_none())
                .count()
                == 1;
            if last {
                plans::set_status(
                    conn,
                    plan_id,
                    PlanStatus::Done,
                    Some("Every milestone is merged into the plan branch."),
                )?;
            } else {
                plans::set_status(conn, plan_id, PlanStatus::Active, by_aaop)?;
            }
            Ok(())
        })
    }

    pub fn pause(&self, plan_id: &str, paused: bool) -> AppResult<PlanDetail> {
        {
            let _guard = self.guard()?;
            self.db.with(|conn| {
                let to = if paused {
                    PlanStatus::Paused
                } else {
                    PlanStatus::Active
                };
                let reason = paused.then_some(
                    "Paused by you: no new steps start and finished turns wait for you.",
                );
                plans::set_status(conn, plan_id, to, reason)?;
                Ok(())
            })?;
        }
        self.sink.plan_updated(plan_id);
        self.reconcile(plan_id)?;
        self.detail(plan_id)
    }

    /// Ends the plan: running step agents are stopped, unfinished steps are cancelled. The plan
    /// branch and worktrees are kept.
    pub fn cancel(&self, plan_id: &str) -> AppResult<PlanDetail> {
        {
            let _guard = self.guard()?;
            let steps = self.db.with(|conn| plans::steps(conn, plan_id))?;
            for step in &steps {
                let Some(task_id) = &step.task_id else {
                    continue;
                };
                let live = self.db.with(|conn| {
                    let Some(session_id) = sessions::primary_session_id(conn, task_id)? else {
                        return Ok(None);
                    };
                    let session = sessions::get(conn, &session_id)?;
                    Ok((!session.status.is_terminal()).then_some(session.id))
                })?;
                if let Some(session_id) = live {
                    self.stop_session(&session_id);
                }
            }
            self.db.with(|conn| {
                for step in plans::steps(conn, plan_id)? {
                    if step.status.is_settled() {
                        continue;
                    }
                    if let Some(task_id) = &step.task_id
                        && !tasks::get(conn, task_id)?.status.is_terminal()
                    {
                        let _ = tasks::transition(
                            conn,
                            task_id,
                            &user_request(TaskStatus::Cancelled, Some("plan cancelled")),
                        );
                    }
                    plans::set_step_status(conn, &step.id, StepStatus::Cancelled, None)?;
                }
                plans::set_status(
                    conn,
                    plan_id,
                    PlanStatus::Cancelled,
                    Some("Cancelled by you."),
                )?;
                Ok(())
            })?;
        }
        self.sink.plan_updated(plan_id);
        self.detail(plan_id)
    }

    /// Stops a step's agent. A session that is still starting has no process recorded yet, so
    /// this waits for it (bounded) before stopping it.
    fn stop_session(&self, session_id: &str) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        loop {
            let status = match self.db.with(|conn| sessions::get(conn, session_id)) {
                Ok(s) => s.status,
                Err(_) => return,
            };
            use crate::domain::session::SessionStatus as S;
            match status {
                S::Running | S::WaitingForApproval => {
                    if let Err(e) = self.sup.interrupt(session_id) {
                        eprintln!("AAOP could not stop plan session {session_id}: {e}");
                    }
                    return;
                }
                s if s.is_terminal() || s == S::Interrupting => return,
                _ if std::time::Instant::now() > deadline => {
                    eprintln!("AAOP plan session {session_id} did not start in time to be stopped");
                    return;
                }
                _ => std::thread::sleep(std::time::Duration::from_millis(100)),
            }
        }
    }

    /// Runs `reconcile` for every plan that may need it; called periodically.
    /// Steps merged before ADR-030 left their branch behind the snapshot and their worktree
    /// looking uncommitted. Where the worktree still holds exactly the snapshot, its branch is
    /// moved to it; anything else is left as it is. Returns how many were fixed.
    pub fn adopt_merged_snapshots(&self) -> AppResult<usize> {
        let candidates = self.db.with(|conn| {
            let mut stmt = conn.prepare(
                "SELECT s.snapshot_commit, t.worktree_path, t.branch_name FROM plan_steps s
                   JOIN tasks t ON t.id = s.task_id
                  WHERE s.status = 'merged' AND s.snapshot_commit IS NOT NULL
                    AND t.worktree_path IS NOT NULL AND t.worktree_removed_at IS NULL
                    AND t.branch_name IS NOT NULL",
            )?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(rows)
        })?;
        let mut fixed = 0;
        for (snapshot, worktree, branch) in candidates {
            let path = Path::new(&worktree);
            if !path.is_dir() {
                continue;
            }
            let adopted = (|| -> AppResult<bool> {
                let head = git::head(path)?;
                let Ok(parent) = git::rev_parse(path, &format!("{snapshot}^")) else {
                    return Ok(false);
                };
                if head != parent {
                    return Ok(false);
                }
                let tree = git::worktree_tree(path)?;
                if tree != git::rev_parse(path, &format!("{snapshot}^{{tree}}"))? {
                    return Ok(false);
                }
                git::adopt_snapshot(path, &branch, &snapshot, &head)
            })();
            match adopted {
                Ok(true) => fixed += 1,
                Ok(false) => {}
                Err(e) => eprintln!("AAOP could not check the merged step in {worktree}: {e}"),
            }
        }
        Ok(fixed)
    }

    pub fn reconcile_all(&self) -> AppResult<()> {
        let ids: Vec<String> = self.db.with(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id FROM plans WHERE status IN ('drafting', 'active', 'paused', 'milestone_review')",
            )?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<Result<Vec<_>, _>>()?)
        })?;
        for id in ids {
            if let Err(e) = self.reconcile(&id) {
                eprintln!("AAOP plan {id}: {e}");
            }
        }
        Ok(())
    }

    /// Brings the plan up to date with its tasks and starts what may start (idempotent).
    pub fn reconcile(&self, plan_id: &str) -> AppResult<()> {
        let _guard = self.guard()?;
        let changed = self.reconcile_locked(plan_id)?;
        if changed {
            self.sink.plan_updated(plan_id);
        }
        Ok(())
    }

    fn reconcile_locked(&self, plan_id: &str) -> AppResult<bool> {
        let plan = self.db.with(|conn| plans::get(conn, plan_id))?;
        match plan.status {
            PlanStatus::Drafting if plan.clarify.as_ref().is_some_and(|c| c.state == "working") => {
                return self.ingest_clarify(&plan);
            }
            PlanStatus::Drafting => return self.ingest_draft(&plan),
            PlanStatus::Active | PlanStatus::Paused | PlanStatus::MilestoneReview => {}
            _ => return Ok(false),
        }
        let mut changed = false;

        // 0. Merge automatically (ADR-024): a milestone whose plan-branch checks did not fail
        //    is approved without the user.
        if plan.status == PlanStatus::MilestoneReview && plan.auto_merge {
            let milestones = self.db.with(|conn| plans::milestones(conn, plan_id))?;
            let open = milestones
                .iter()
                .filter(|m| m.approved_at.is_none())
                .count();
            let current = milestones.iter().find(|m| m.approved_at.is_none());
            if plan.final_review && open == 1 {
                // The last milestone of the round waits for the user (ADR-028).
                const NOTE: &str = "The last milestone waits for you (Final review by you is on).";
                if plan.status_reason.as_deref() != Some(NOTE) {
                    self.db
                        .with(|conn| plans::set_status_reason(conn, plan_id, Some(NOTE)))?;
                    changed = true;
                }
            } else if let Some(current) = current
                && !matches!(current.check_status.as_deref(), Some("failed" | "running"))
            {
                let note = format!(
                    "Milestone \"{}\" approved by AAOP (Merge automatically is on).",
                    current.name
                );
                self.approve_milestone_locked(plan_id, Some(&note))?;
                self.reconcile_locked(plan_id)?;
                return Ok(true);
            }
        }

        // 1. Each step follows its task.
        let steps = self.db.with(|conn| plans::steps(conn, plan_id))?;
        for step in &steps {
            changed |= self.sync_step(&plan, step)?;
        }

        // 1b. Merge automatically (ADR-024): ready steps go into the plan branch.
        if plan.auto_merge && plan.status == PlanStatus::Active {
            let ready: Vec<String> = self.db.with(|conn| {
                Ok(plans::steps(conn, plan_id)?
                    .into_iter()
                    .filter(|s| s.status == StepStatus::AwaitingMerge)
                    .map(|s| s.id)
                    .collect())
            })?;
            for step_id in ready {
                self.merge_step_locked(
                    &step_id,
                    Some("Merged by AAOP (Merge automatically is on)."),
                )?;
                changed = true;
            }
        }

        // 2. The current milestone: when all its steps are settled, the user approves it.
        let (milestones, steps) = self.db.with(|conn| {
            Ok((
                plans::milestones(conn, plan_id)?,
                plans::steps(conn, plan_id)?,
            ))
        })?;
        let Some(current) = milestones.iter().find(|m| m.approved_at.is_none()) else {
            return Ok(changed);
        };
        let settled = steps
            .iter()
            .filter(|s| s.milestone_id == current.id)
            .all(|s| s.status.is_settled());
        if settled && plan.status == PlanStatus::Active {
            return self.milestone_gate(&plan, current);
        }
        if plan.status != PlanStatus::Active {
            return Ok(changed);
        }

        // 3. Start steps whose dependencies are merged, up to `max_parallel`.
        let mut busy = steps.iter().filter(|s| s.status.occupies_slot()).count() as i64;
        for step in steps
            .iter()
            .filter(|s| s.milestone_id == current.id && s.status == StepStatus::Pending)
        {
            if busy >= plan.max_parallel {
                break;
            }
            let ready = step.depends_on.iter().all(|key| {
                steps
                    .iter()
                    .find(|s| &s.key == key)
                    .is_some_and(|s| s.status.satisfies_dependency())
            });
            if !ready {
                continue;
            }
            self.launch_step(&plan, step)?;
            busy += 1;
            changed = true;
        }
        Ok(changed)
    }

    /// Every step of the milestone is settled: check the plan branch, then wait for the user.
    fn milestone_gate(&self, plan: &Plan, milestone: &PlanMilestone) -> AppResult<bool> {
        let checks_task = plan.integration_task_id.clone();
        match milestone.check_status.as_deref() {
            None => {
                let has_presets = self.db.with(|conn| {
                    Ok(
                        !crate::infrastructure::database::verification::list_commands(
                            conn,
                            &plan.project_id,
                        )?
                        .is_empty(),
                    )
                })?;
                match (has_presets, &checks_task, self.verifier.get()) {
                    (true, Some(task_id), Some(verifier)) => {
                        let started = verifier.start(task_id);
                        self.db.with(|conn| match &started {
                            Ok(_) => plans::set_milestone_check(
                                conn,
                                &milestone.id,
                                Some("running"),
                                Some("Checking the plan branch…"),
                            ),
                            Err(e) => plans::set_milestone_check(
                                conn,
                                &milestone.id,
                                Some("failed"),
                                Some(&format!("The checks could not start: {e}")),
                            ),
                        })?;
                        if started.is_ok() {
                            return Ok(true);
                        }
                    }
                    _ => {
                        self.db.with(|conn| {
                            plans::set_milestone_check(
                                conn,
                                &milestone.id,
                                Some("skipped"),
                                Some("No checks are set up for this project, so the plan branch was not checked."),
                            )
                        })?;
                    }
                }
            }
            Some("running") => {
                let Some(task_id) = &checks_task else {
                    return Ok(false);
                };
                let task = self.db.with(|conn| tasks::get(conn, task_id))?;
                let outcome = match task.status {
                    TaskStatus::Verifying => return Ok(false),
                    TaskStatus::Succeeded => {
                        ("passed", "The plan branch passes its checks.".to_owned())
                    }
                    other => (
                        "failed",
                        format!(
                            "The plan branch fails its checks ({}{}).",
                            other.as_str().replace('_', " "),
                            task.status_reason
                                .as_deref()
                                .map(|r| format!(": {r}"))
                                .unwrap_or_default()
                        ),
                    ),
                };
                self.db.with(|conn| {
                    plans::set_milestone_check(
                        conn,
                        &milestone.id,
                        Some(outcome.0),
                        Some(&outcome.1),
                    )
                })?;
            }
            _ => {}
        }
        let milestone = self.db.with(|conn| {
            plans::milestones(conn, &plan.id)?
                .into_iter()
                .find(|m| m.id == milestone.id)
                .ok_or_else(|| AppError::Internal("milestone gone".into()))
        })?;
        let reason = match milestone.check_status.as_deref() {
            Some("passed") => format!(
                "Every step of \"{}\" is merged and the plan branch passes its checks. Approve the milestone to go on.",
                milestone.name
            ),
            Some("failed") => format!(
                "Every step of \"{}\" is merged, but {} Re-run the checks, or approve anyway.",
                milestone.name,
                milestone
                    .check_note
                    .as_deref()
                    .unwrap_or("the plan branch fails its checks.")
                    .trim_start_matches("The ")
                    .to_owned()
            ),
            _ => format!(
                "Every step of \"{}\" is merged. Approve the milestone to go on.",
                milestone.name
            ),
        };
        self.db.with(|conn| {
            plans::set_status(conn, &plan.id, PlanStatus::MilestoneReview, Some(&reason))
        })?;
        Ok(true)
    }

    /// Takes the interviewer's answer once its session ended (ADR-029).
    fn ingest_clarify(&self, plan: &Plan) -> AppResult<bool> {
        let Some(mut clarify) = plan.clarify.clone() else {
            return Ok(false);
        };
        let Some(session_id) = clarify.session_id.clone() else {
            return Ok(false);
        };
        let (status, report) = self.db.with(|conn| {
            let session = sessions::get(conn, &session_id)?;
            if !session.status.is_terminal() {
                return Ok((None, None));
            }
            Ok((Some(session.status), reported_questions(conn, &session_id)?))
        })?;
        let Some(status) = status else {
            return Ok(false);
        };
        let round = clarify.rounds.len() + 1;
        let reason = match report.map(|r| r.cleaned_for_round(round, &clarify.rounds)) {
            Some(report) if report.done && report.requirements.is_some() => {
                let text = report.requirements.clone().unwrap_or_default();
                self.write_requirements(plan, &text)?;
                clarify.state = "done".into();
                clarify.requirements = Some(text.trim().to_owned());
                if !report.coverage.is_empty() {
                    clarify.coverage = report.coverage;
                }
                "Check the requirements, then plan from them."
            }
            Some(report) if !report.questions.is_empty() => {
                clarify.state = "asking".into();
                clarify.rounds.push(ClarifyRound {
                    questions: report.questions,
                    answers: Default::default(),
                });
                if !report.coverage.is_empty() {
                    clarify.coverage = report.coverage;
                }
                "Answer the questions, or let the agent decide."
            }
            _ => {
                clarify.state = if clarify.rounds.is_empty() {
                    "failed"
                } else {
                    "asking"
                }
                .into();
                clarify.note = Some(format!(
                    "The interviewer gave no questions or requirements ({status}). Try again, or skip to planning."
                ));
                "The interview did not finish."
            }
        };
        self.db.with(|conn| {
            plans::set_clarify(conn, &plan.id, &clarify)?;
            plans::set_status(conn, &plan.id, PlanStatus::Draft, Some(reason))?;
            Ok(())
        })?;
        Ok(true)
    }

    fn ingest_draft(&self, plan: &Plan) -> AppResult<bool> {
        let Some(session_id) = &plan.planner_session_id else {
            return Ok(false);
        };
        self.db.with(|conn| {
            let session = sessions::get(conn, session_id)?;
            if !session.status.is_terminal() {
                return Ok(false);
            }
            let reply = reported_reply(conn, session_id)?;
            let before = plans::outline(conn, &plan.id)?;
            let first = before.milestones.iter().all(|m| m.steps.is_empty());
            match reported_outline(conn, session_id)? {
                Some(outline) => {
                    // Finished milestones of a reopened plan stay as they are (ADR-028).
                    let outline = plans::with_locked(conn, &plan.id, &outline)?;
                    let done = plans::milestones(conn, &plan.id)?
                        .iter()
                        .filter(|m| m.approved_at.is_some())
                        .count();
                    // The first proposal of the plan, or of this round.
                    let first = first || (plan.round > 0 && before.milestones.len() == done);
                    let note = if first {
                        let new = &outline.milestones[done.min(outline.milestones.len())..];
                        let steps: usize = new.iter().map(|m| m.steps.len()).sum();
                        format!(
                            "Proposed {} {}milestone(s), {steps} step(s)",
                            new.len(),
                            if plan.round > 0 { "new " } else { "" }
                        )
                    } else {
                        OutlineChanges::between(&before, &outline)
                            .summary()
                            .map_or_else(|| "No change to the plan".into(), |s| format!("Updated the plan: {s}"))
                    };
                    plans::replace_outline(conn, &plan.id, &outline)?;
                    plans::add_message(
                        conn,
                        &plan.id,
                        "agent",
                        &reply,
                        Some(&note),
                        Some(session_id),
                    )?;
                    plans::set_status(
                        conn,
                        &plan.id,
                        PlanStatus::Draft,
                        Some("Review the steps, discuss changes with the planning agent, then approve."),
                    )?;
                }
                None if session.status == crate::domain::session::SessionStatus::Completed && !first => {
                    // An answer to a question: the outline stays as it is.
                    plans::add_message(conn, &plan.id, "agent", &reply, None, Some(session_id))?;
                    plans::set_status(
                        conn,
                        &plan.id,
                        PlanStatus::Draft,
                        Some("Review the steps, discuss changes with the planning agent, then approve."),
                    )?;
                }
                None => {
                    let note = format!(
                        "The planning agent returned no plan ({}).",
                        session.status
                    );
                    plans::add_message(conn, &plan.id, "agent", &reply, Some(&note), Some(session_id))?;
                    plans::set_status(
                        conn,
                        &plan.id,
                        PlanStatus::Draft,
                        Some(&format!(
                            "{note} Try again, or add the steps yourself."
                        )),
                    )?;
                }
            }
            Ok(true)
        })
    }

    fn launch_step(&self, plan: &Plan, step: &PlanStep) -> AppResult<()> {
        let task_id = step
            .task_id
            .clone()
            .ok_or_else(|| AppError::Internal("step without task".into()))?;
        let prepared = self.db.with(|conn| {
            let task = tasks::get(conn, &task_id)?;
            // A new worktree starts from the plan branch as it is now.
            if task.worktree_path.is_none() {
                let head = git::head(Path::new(plan.worktree_path.as_deref().unwrap_or("")))?;
                conn.execute(
                    "UPDATE tasks SET start_from_ref = ?2 WHERE id = ?1",
                    rusqlite::params![task_id, head],
                )?;
            }
            if task.status == TaskStatus::Draft {
                tasks::transition(
                    conn,
                    &task_id,
                    &system_request(TaskStatus::Ready, Some("plan step opened")),
                )?;
            }
            Ok(())
        });
        // Marked running first: `Supervisor::launch` refuses a step that is still pending.
        self.db.with(|conn| {
            plans::set_step_status(conn, &step.id, StepStatus::Running, None)?;
            Ok(())
        })?;
        let launched = prepared.and_then(|()| {
            self.sup.launch(LaunchInput {
                project_id: plan.project_id.clone(),
                task_id: Some(task_id.clone()),
                prompt: String::new(),
                installation_id: None,
                resume: false,
            })
        });
        self.db.with(|conn| {
            match &launched {
                Ok(session) => {
                    plans::set_step_orchestrated(conn, &step.id, &session.id)?;
                    plans::set_step_status(conn, &step.id, StepStatus::Running, None)?;
                }
                Err(e) => {
                    plans::set_step_status(
                        conn,
                        &step.id,
                        StepStatus::NeedsYou,
                        Some(&format!("Could not start: {e}")),
                    )?;
                }
            }
            Ok(())
        })
    }

    /// Moves the step to where its task stands. Finishes turns the orchestrator started.
    fn sync_step(&self, plan: &Plan, step: &PlanStep) -> AppResult<bool> {
        let Some(task_id) = &step.task_id else {
            return Ok(false);
        };
        if step.status.is_settled() || step.status == StepStatus::Pending {
            return Ok(false);
        }
        let (task, primary) = self.db.with(|conn| {
            Ok((
                tasks::get(conn, task_id)?,
                sessions::primary_session_id(conn, task_id)?,
            ))
        })?;
        let ours = primary.is_some() && primary == step.orchestrated_session_id;
        use TaskStatus as T;
        let (status, reason): (StepStatus, Option<String>) = match task.status {
            T::Queued | T::Running | T::WaitingForApproval | T::Verifying => {
                if ours {
                    // Keep why it runs again ("Automatic retry 1/2: …") while it runs.
                    let reason = (step.status == StepStatus::Running)
                        .then(|| step.status_reason.clone())
                        .flatten();
                    (StepStatus::Running, reason)
                } else {
                    (
                        StepStatus::WithYou,
                        Some("You are working with the agent in this step's task.".into()),
                    )
                }
            }
            T::WaitingForInput => {
                if ours && plan.status == PlanStatus::Active {
                    // The orchestrator presses Finish for turns it started; checks run next.
                    if self
                        .sup
                        .finish_with_note(
                            task_id,
                            "finished by AAOP for the plan (the agent's turn ended)",
                        )
                        .is_ok()
                    {
                        return Ok(true);
                    }
                }
                (
                    StepStatus::WithYou,
                    Some("The agent finished a turn: send a follow-up or finish the task.".into()),
                )
            }
            T::Succeeded | T::AcceptedManual => {
                if step.status == StepStatus::Conflict {
                    return Ok(false);
                }
                // Reviewer (M9.2): none yet, under way, or decided.
                match (stored_review(step), &step.review_session_id) {
                    (Some(review), _) if review.verdict == "changes_requested" => return Ok(false),
                    (Some(_), _) => {
                        if step.status == StepStatus::AwaitingMerge {
                            return Ok(false);
                        }
                        (
                            StepStatus::AwaitingMerge,
                            Some("Checks passed. Review the changes, then merge them into the plan branch.".into()),
                        )
                    }
                    (None, Some(session_id)) => {
                        let session_id = session_id.clone();
                        return self.finish_review(plan, step, &session_id);
                    }
                    (None, None) if plan.review_enabled => {
                        // A paused plan starts no agent, a reviewer included.
                        if plan.status == PlanStatus::Paused {
                            return Ok(false);
                        }
                        return self.start_review(plan, step, &task);
                    }
                    (None, None) => (
                        StepStatus::AwaitingMerge,
                        Some("Checks passed. Review the changes, then merge them into the plan branch.".into()),
                    ),
                }
            }
            // No checks to run: the reviewer is then the only automatic look at the work.
            T::CompletedUnverified => match (stored_review(step), &step.review_session_id) {
                // Accept steps without checks automatically (ADR-024): the reviewer's approval
                // is the evidence, and the note says so on the task.
                (Some(review), _)
                    if review.verdict == "approve"
                        && plan.auto_accept_unchecked
                        && plan.status == PlanStatus::Active =>
                {
                    let Some(verifier) = self.verifier.get() else {
                        return Ok(false);
                    };
                    verifier.accept_manual(
                        task_id,
                        "accepted by AAOP for the plan: the project has no checks and the reviewer approved"
                            .into(),
                    )?;
                    return Ok(true);
                }
                (Some(_), _) => return Ok(false),
                (None, Some(session_id)) => {
                    let session_id = session_id.clone();
                    return self.finish_review(plan, step, &session_id);
                }
                (None, None) if plan.review_enabled => {
                    if plan.status == PlanStatus::Paused {
                        return Ok(false);
                    }
                    return self.start_review(plan, step, &task);
                }
                (None, None) => (
                    StepStatus::NeedsYou,
                    Some(
                        "Finished without checks. Look at the changes and accept the task to make it mergeable."
                            .into(),
                    ),
                ),
            },
            // A failed attempt goes back to the agent while retries are left (M9.2).
            T::Failed
                if ours
                    && plan.status == PlanStatus::Active
                    && step.auto_retries_used < plan.max_auto_retries =>
            {
                let runs = self.db.with(|conn| {
                    crate::infrastructure::database::verification::latest_runs(conn, task_id)
                })?;
                let checks_failed = runs.iter().any(|r| r.status.as_str() != "passed");
                let message = if checks_failed {
                    crate::application::review::check_failure_message(&runs)
                } else {
                    format!(
                        "Your previous attempt failed: {}. Look at what went wrong and try again.",
                        task.status_reason.as_deref().unwrap_or("no reason recorded")
                    )
                };
                let reason = format!(
                    "Automatic retry {}/{}: {}",
                    step.auto_retries_used + 1,
                    plan.max_auto_retries,
                    if checks_failed { "checks failed" } else { "the attempt failed" }
                );
                self.restart_step(step, &message, &reason, true)?;
                return Ok(true);
            }
            T::Failed | T::Blocked | T::Stalled | T::BudgetExhausted => (
                StepStatus::NeedsYou,
                Some(format!(
                    "The task is {}{}",
                    task.status.as_str().replace('_', " "),
                    task.status_reason
                        .as_deref()
                        .map(|r| format!(": {r}"))
                        .unwrap_or_default()
                )),
            ),
            T::Cancelled => (StepStatus::Cancelled, Some("The task was cancelled.".into())),
            T::Draft | T::Ready => return Ok(false),
        };
        self.db
            .with(|conn| plans::set_step_status(conn, &step.id, status, reason.as_deref()))
    }
}

fn detail(conn: &Connection, plan_id: &str) -> AppResult<PlanDetail> {
    let plan = plans::get(conn, plan_id)?;
    let milestones = plans::milestones(conn, plan_id)?;
    let steps = plans::steps(conn, plan_id)?;
    let problems = if plan.status == PlanStatus::Draft {
        plans::outline(conn, plan_id)?
            .problems()
            .iter()
            .map(ToString::to_string)
            .collect()
    } else {
        Vec::new()
    };
    let current_milestone_id = milestones
        .iter()
        .find(|m| m.approved_at.is_none())
        .map(|m| m.id.clone());
    let messages = plans::messages(conn, plan_id)?;
    Ok(PlanDetail {
        plan,
        milestones,
        steps,
        problems,
        current_milestone_id,
        messages,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_names_stay_unique_and_leave_the_brief_alone() {
        let names: Vec<String> = document_names(&[
            PathBuf::from("/a/DESIGN.md"),
            PathBuf::from("/b/DESIGN.md"),
            PathBuf::from("/c/design.md"),
            PathBuf::from("/d/BRIEF.md"),
            PathBuf::from("/e/notes"),
        ])
        .into_iter()
        .map(|(_, n)| n)
        .collect();
        assert_eq!(
            names,
            [
                "DESIGN.md",
                "DESIGN-2.md",
                "design-3.md",
                "BRIEF-2.md",
                "notes"
            ]
        );
    }

    #[test]
    fn a_reply_is_shown_without_its_plan_block() {
        assert_eq!(
            without_plan_block("Merged them.\n```aaop_plan\n{\"milestones\": []}\n```\nDone."),
            "Merged them.\n\nDone."
        );
        assert_eq!(without_plan_block("Only an answer."), "Only an answer.");
        assert_eq!(without_plan_block("Cut ```aaop_plan {\"mile"), "Cut");
        let prompt = discussion_prompt("Merge a and b", &PlanOutline::default()).expect("prompt");
        assert!(prompt.contains("Merge a and b"));
        assert!(prompt.contains("\"milestones\": []"));
        assert!(prompt.contains("tagged aaop_plan"));
    }

    #[test]
    fn documents_must_be_readable_files() {
        let dir = tempfile::tempdir().expect("tmp");
        let file = dir.path().join("a.md");
        std::fs::write(&file, "hi").expect("write");
        assert!(check_documents(&[file.to_string_lossy().into_owned()]).is_ok());
        assert!(check_documents(&[dir.path().to_string_lossy().into_owned()]).is_err());
        assert!(check_documents(&["/nope/missing.md".into()]).is_err());
    }

    #[test]
    fn an_answer_joins_the_choice_and_the_users_words() {
        let q = Question {
            id: "q1".into(),
            question: "Prediction?".into(),
            options: vec![
                crate::domain::plan::QuestionOption {
                    label: "Formula".into(),
                    description: String::new(),
                },
                crate::domain::plan::QuestionOption {
                    label: "AI".into(),
                    description: String::new(),
                },
            ],
            ..Default::default()
        };
        let both = Answer {
            choice: vec![0],
            other: "plus AI later".into(),
            use_other: true,
            delegate: false,
        };
        assert_eq!(
            answer_text(&q, Some(&both)),
            "Formula; In their words: plus AI later"
        );
        let unticked = Answer {
            use_other: false,
            ..both.clone()
        };
        assert_eq!(answer_text(&q, Some(&unticked)), "Formula");
        let none = Answer {
            choice: vec![],
            use_other: false,
            ..both
        };
        assert!(answer_text(&q, Some(&none)).starts_with("Left to you"));
    }

    #[test]
    fn the_planner_reads_only_and_reports_a_plan_block() {
        let policy = planner_policy();
        assert!(policy.disallowed_tools.contains(&"Write".to_owned()));
        assert!(policy.disallowed_tools.contains(&"Bash".to_owned()));
        assert_eq!(policy.bridge, PermissionBridge::Static);
        let plan = Plan {
            id: "p".into(),
            project_id: "x".into(),
            title: "App".into(),
            source_path: "docs/plan/TDS.md".into(),
            brief: "Keep milestones small.".into(),
            documents: vec!["docs/plan/TDS.md".into(), "docs/plan/BRIEF.md".into()],
            provider: Provider::ClaudeCode,
            status: PlanStatus::Draft,
            status_reason: None,
            max_parallel: 2,
            max_auto_retries: 2,
            review_enabled: true,
            auto_accept_unchecked: true,
            auto_merge: false,
            final_review: true,
            round: 0,
            clarify: None,
            integration_task_id: None,
            planner_session_id: None,
            base_commit: None,
            branch_name: None,
            worktree_path: None,
            created_at: String::new(),
            updated_at: String::new(),
        };
        let prompt = planner_prompt(&plan);
        assert!(prompt.contains("`docs/plan/TDS.md`, `docs/plan/BRIEF.md`"));
        assert!(prompt.contains("Do not change any file"));
        assert!(prompt.contains("Keep milestones small."));
        assert!(
            prompt.contains("\"check\": \"test\""),
            "criteria say how they are checked"
        );
        assert!(
            prompt.contains("`checklist`"),
            "milestones list what the user tries"
        );
        assert!(prompt.contains("```aaop_plan"));
    }
}
