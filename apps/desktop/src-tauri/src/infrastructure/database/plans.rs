//! Plan repository (ADR-022): plans, their milestones, steps and step dependencies.

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{json_column, optional_json_column, to_json};
use crate::domain::plan::{
    MilestoneOutline, NewPlan, Plan, PlanMessage, PlanMilestone, PlanOutline, PlanStatus, PlanStep,
    StepOutline, StepStatus,
};
use crate::domain::{new_id, now_utc};
use crate::error::{AppError, AppResult};

const PLAN_COLUMNS: &str =
    "id, project_id, title, source_path, notes, documents_json, provider, status,
    status_reason, max_parallel, max_auto_retries, review_enabled, auto_accept_unchecked, auto_merge,
    final_review, round, clarify_json, integration_task_id, planner_session_id, base_commit, branch_name, worktree_path, created_at, updated_at";

fn plan_row(row: &Row<'_>) -> rusqlite::Result<Plan> {
    Ok(Plan {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        title: row.get("title")?,
        source_path: row.get("source_path")?,
        brief: row.get("notes")?,
        documents: json_column(row, "documents_json")?,
        provider: row.get("provider")?,
        status: row.get("status")?,
        status_reason: row.get("status_reason")?,
        max_parallel: row.get("max_parallel")?,
        max_auto_retries: row.get("max_auto_retries")?,
        review_enabled: row.get::<_, i64>("review_enabled")? != 0,
        auto_accept_unchecked: row.get::<_, i64>("auto_accept_unchecked")? != 0,
        auto_merge: row.get::<_, i64>("auto_merge")? != 0,
        final_review: row.get::<_, i64>("final_review")? != 0,
        round: row.get("round")?,
        clarify: row
            .get::<_, Option<String>>("clarify_json")?
            .and_then(|t| serde_json::from_str(&t).ok()),
        integration_task_id: row.get("integration_task_id")?,
        planner_session_id: row.get("planner_session_id")?,
        base_commit: row.get("base_commit")?,
        branch_name: row.get("branch_name")?,
        worktree_path: row.get("worktree_path")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

const STEP_COLUMNS: &str = "id, plan_id, milestone_id, position, key, title, objective,
    sections_json, constraints_json, acceptance_json, task_id, status, status_reason,
    auto_retries_used, orchestrated_session_id, snapshot_commit, merge_commit, review_json,
    review_session_id, updated_at";

fn step_row(row: &Row<'_>) -> rusqlite::Result<PlanStep> {
    Ok(PlanStep {
        id: row.get("id")?,
        plan_id: row.get("plan_id")?,
        milestone_id: row.get("milestone_id")?,
        position: row.get("position")?,
        key: row.get("key")?,
        title: row.get("title")?,
        objective: row.get("objective")?,
        sections: json_column(row, "sections_json")?,
        constraints: json_column(row, "constraints_json")?,
        acceptance_criteria: json_column(row, "acceptance_json")?,
        depends_on: Vec::new(),
        task_id: row.get("task_id")?,
        status: row.get("status")?,
        status_reason: row.get("status_reason")?,
        auto_retries_used: row.get("auto_retries_used")?,
        orchestrated_session_id: row.get("orchestrated_session_id")?,
        snapshot_commit: row.get("snapshot_commit")?,
        merge_commit: row.get("merge_commit")?,
        review: optional_json_column(row, "review_json")?,
        review_session_id: row.get("review_session_id")?,
        updated_at: row.get("updated_at")?,
    })
}

/// Records a plan whose documents are already committed on its plan branch.
pub struct PlanRecord<'a> {
    pub input: &'a NewPlan,
    pub documents: &'a [String],
    pub base_commit: &'a str,
    pub branch: &'a str,
    pub worktree: &'a str,
}

pub fn insert(conn: &Connection, record: &PlanRecord<'_>) -> AppResult<Plan> {
    let input = record.input;
    validate(input)?;
    let id = new_id();
    let now = now_utc();
    let source = record.documents.first().cloned().unwrap_or_default();
    conn.execute(
        "INSERT INTO plans (id, project_id, title, source_path, notes, documents_json, provider,
            status, max_parallel, max_auto_retries, base_commit, branch_name, worktree_path,
            created_at, updated_at, review_enabled, auto_accept_unchecked, auto_merge, final_review)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'draft', ?8, ?9, ?10, ?11, ?12, ?13, ?13, ?14, ?15, ?16,
            ?17)",
        params![
            id,
            input.project_id,
            input.title.trim(),
            source,
            input.brief.trim(),
            to_json(&record.documents)?,
            input.provider,
            input.max_parallel,
            input.max_auto_retries,
            record.base_commit,
            record.branch,
            record.worktree,
            now,
            input.review_enabled,
            input.auto_accept_unchecked,
            input.auto_merge,
            input.final_review
        ],
    )?;
    get(conn, &id)
}

/// Checks the parts of a new plan that need no disk access.
pub fn validate(input: &NewPlan) -> AppResult<()> {
    if input.title.trim().is_empty() {
        return Err(AppError::InvalidInput("the plan needs a title".into()));
    }
    if input.documents.is_empty() && input.brief.trim().is_empty() {
        return Err(AppError::InvalidInput(
            "import a document or describe what to build".into(),
        ));
    }
    if !(1..=8).contains(&input.max_parallel) {
        return Err(AppError::InvalidInput("run 1 to 8 steps at a time".into()));
    }
    if !(0..=10).contains(&input.max_auto_retries) {
        return Err(AppError::InvalidInput(
            "allow 0 to 10 automatic retries".into(),
        ));
    }
    Ok(())
}

pub fn get(conn: &Connection, id: &str) -> AppResult<Plan> {
    conn.query_row(
        &format!("SELECT {PLAN_COLUMNS} FROM plans WHERE id = ?1"),
        [id],
        plan_row,
    )
    .optional()?
    .ok_or_else(|| AppError::NotFound {
        entity: "plan",
        id: id.to_owned(),
    })
}

pub fn list(conn: &Connection) -> AppResult<Vec<Plan>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {PLAN_COLUMNS} FROM plans ORDER BY created_at DESC"
    ))?;
    let rows = stmt.query_map([], plan_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Plans the orchestrator looks after.
pub fn running(conn: &Connection) -> AppResult<Vec<Plan>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {PLAN_COLUMNS} FROM plans WHERE status IN ('drafting', 'active', 'milestone_review')
         ORDER BY created_at"
    ))?;
    let rows = stmt.query_map([], plan_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_status(
    conn: &Connection,
    id: &str,
    to: PlanStatus,
    reason: Option<&str>,
) -> AppResult<Plan> {
    let plan = get(conn, id)?;
    if plan.status == to {
        return Ok(plan);
    }
    if !plan.status.can_become(to) {
        return Err(AppError::InvalidInput(format!(
            "a {} plan cannot become {}",
            plan.status, to
        )));
    }
    conn.execute(
        "UPDATE plans SET status = ?2, status_reason = ?3, updated_at = ?4 WHERE id = ?1",
        params![id, to, reason, now_utc()],
    )?;
    get(conn, id)
}

/// Starts a new round on a done plan: the plan becomes a draft of its next milestones.
pub fn begin_round(conn: &Connection, id: &str) -> AppResult<Plan> {
    conn.execute(
        "UPDATE plans SET round = round + 1, updated_at = ?2 WHERE id = ?1",
        params![id, now_utc()],
    )?;
    get(conn, id)
}

/// Drops the open milestones of a reopened plan, which goes back to done.
pub fn end_round(conn: &Connection, id: &str) -> AppResult<()> {
    conn.execute(
        "DELETE FROM plan_milestones WHERE plan_id = ?1 AND approved_at IS NULL",
        [id],
    )?;
    conn.execute(
        "UPDATE plans SET round = round - 1, updated_at = ?2 WHERE id = ?1 AND round > 0",
        params![id, now_utc()],
    )?;
    Ok(())
}

/// Adds one step at the end of a milestone of a running plan (a fix step, ADR-031). Its
/// dependencies are step keys of the plan; unknown ones are dropped.
pub fn add_step(
    conn: &Connection,
    plan_id: &str,
    milestone_id: &str,
    step: &StepOutline,
) -> AppResult<String> {
    let position: i64 = conn.query_row(
        "SELECT COALESCE(MAX(position) + 1, 0) FROM plan_steps WHERE milestone_id = ?1",
        [milestone_id],
        |r| r.get(0),
    )?;
    let id = new_id();
    conn.execute(
        "INSERT INTO plan_steps (id, plan_id, milestone_id, position, key, title, objective,
            sections_json, constraints_json, acceptance_json, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            id,
            plan_id,
            milestone_id,
            position,
            step.key.trim(),
            step.title.trim(),
            step.objective.trim(),
            to_json(&step.sections)?,
            to_json(&step.constraints)?,
            to_json(&step.acceptance_criteria)?,
            now_utc()
        ],
    )?;
    for dep in &step.depends_on {
        conn.execute(
            "INSERT OR IGNORE INTO plan_step_deps (step_id, depends_on_step_id)
             SELECT ?1, id FROM plan_steps WHERE plan_id = ?2 AND key = ?3 AND id <> ?1",
            params![id, plan_id, dep.trim()],
        )?;
    }
    Ok(id)
}

/// Stores which review items the user ticked for a milestone.
pub fn set_checklist_done(
    conn: &Connection,
    milestone_id: &str,
    items: &[String],
) -> AppResult<()> {
    let n = conn.execute(
        "UPDATE plan_milestones SET checklist_done_json = ?2 WHERE id = ?1",
        params![milestone_id, to_json(&items)?],
    )?;
    if n == 0 {
        return Err(AppError::not_found("milestone", milestone_id));
    }
    Ok(())
}

/// Stores the interview (ADR-029).
pub fn set_clarify(
    conn: &Connection,
    id: &str,
    clarify: &crate::domain::plan::Clarify,
) -> AppResult<()> {
    conn.execute(
        "UPDATE plans SET clarify_json = ?2, updated_at = ?3 WHERE id = ?1",
        params![id, to_json(clarify)?, now_utc()],
    )?;
    Ok(())
}

/// Replaces the plan's document list (paths on the plan branch).
pub fn set_documents(conn: &Connection, id: &str, documents: &[String]) -> AppResult<()> {
    conn.execute(
        "UPDATE plans SET documents_json = ?2, updated_at = ?3 WHERE id = ?1",
        params![id, to_json(&documents)?, now_utc()],
    )?;
    Ok(())
}

/// Replaces the status note without changing the status.
pub fn set_status_reason(conn: &Connection, id: &str, reason: Option<&str>) -> AppResult<()> {
    conn.execute(
        "UPDATE plans SET status_reason = ?2, updated_at = ?3 WHERE id = ?1",
        params![id, reason, now_utc()],
    )?;
    Ok(())
}

pub fn set_planner_session(conn: &Connection, id: &str, session_id: &str) -> AppResult<()> {
    conn.execute(
        "UPDATE plans SET planner_session_id = ?2, updated_at = ?3 WHERE id = ?1",
        params![id, session_id, now_utc()],
    )?;
    Ok(())
}

pub fn milestones(conn: &Connection, plan_id: &str) -> AppResult<Vec<PlanMilestone>> {
    let mut stmt = conn.prepare(
        "SELECT id, plan_id, position, name, approved_at, check_status, check_note, round,
            checklist_json, checklist_done_json
         FROM plan_milestones WHERE plan_id = ?1 ORDER BY position",
    )?;
    let rows = stmt.query_map([plan_id], |row| {
        Ok(PlanMilestone {
            id: row.get(0)?,
            plan_id: row.get(1)?,
            position: row.get(2)?,
            name: row.get(3)?,
            approved_at: row.get(4)?,
            check_status: row.get(5)?,
            check_note: row.get(6)?,
            round: row.get(7)?,
            checklist: serde_json::from_str(&row.get::<_, String>(8)?).unwrap_or_default(),
            checklist_done: serde_json::from_str(&row.get::<_, String>(9)?).unwrap_or_default(),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn approve_milestone(conn: &Connection, milestone_id: &str) -> AppResult<()> {
    conn.execute(
        "UPDATE plan_milestones SET approved_at = ?2 WHERE id = ?1 AND approved_at IS NULL",
        params![milestone_id, now_utc()],
    )?;
    Ok(())
}

/// Steps in milestone and position order, with their dependency keys.
pub fn steps(conn: &Connection, plan_id: &str) -> AppResult<Vec<PlanStep>> {
    let columns = STEP_COLUMNS
        .split(',')
        .map(|c| format!("s.{}", c.trim()))
        .collect::<Vec<_>>()
        .join(", ");
    let mut stmt = conn.prepare(&format!(
        "SELECT {columns} FROM plan_steps s JOIN plan_milestones m ON m.id = s.milestone_id
         WHERE s.plan_id = ?1 ORDER BY m.position, s.position"
    ))?;
    let mut steps: Vec<PlanStep> = stmt
        .query_map([plan_id], step_row)?
        .collect::<Result<_, _>>()?;
    let mut deps = conn.prepare(
        "SELECT d.depends_on_step_id, p.key FROM plan_step_deps d
         JOIN plan_steps p ON p.id = d.depends_on_step_id WHERE d.step_id = ?1 ORDER BY p.position",
    )?;
    for step in &mut steps {
        step.depends_on = deps
            .query_map([&step.id], |row| row.get::<_, String>(1))?
            .collect::<Result<_, _>>()?;
    }
    Ok(steps)
}

pub fn step(conn: &Connection, step_id: &str) -> AppResult<PlanStep> {
    let mut step = conn
        .query_row(
            &format!("SELECT {STEP_COLUMNS} FROM plan_steps WHERE id = ?1"),
            [step_id],
            step_row,
        )
        .optional()?
        .ok_or_else(|| AppError::NotFound {
            entity: "plan step",
            id: step_id.to_owned(),
        })?;
    let mut deps = conn.prepare(
        "SELECT p.key FROM plan_step_deps d JOIN plan_steps p ON p.id = d.depends_on_step_id
         WHERE d.step_id = ?1 ORDER BY p.position",
    )?;
    step.depends_on = deps
        .query_map([step_id], |row| row.get::<_, String>(0))?
        .collect::<Result<_, _>>()?;
    Ok(step)
}

pub fn step_for_task(conn: &Connection, task_id: &str) -> AppResult<Option<PlanStep>> {
    let id: Option<String> = conn
        .query_row(
            "SELECT id FROM plan_steps WHERE task_id = ?1",
            [task_id],
            |row| row.get(0),
        )
        .optional()?;
    id.map(|id| step(conn, &id)).transpose()
}

/// The outline as stored (what the user edits while the plan is a draft).
pub fn outline(conn: &Connection, plan_id: &str) -> AppResult<PlanOutline> {
    let steps = steps(conn, plan_id)?;
    Ok(PlanOutline {
        milestones: milestones(conn, plan_id)?
            .into_iter()
            .map(|m| MilestoneOutline {
                steps: steps
                    .iter()
                    .filter(|s| s.milestone_id == m.id)
                    .map(|s| StepOutline {
                        key: s.key.clone(),
                        title: s.title.clone(),
                        objective: s.objective.clone(),
                        sections: s.sections.clone(),
                        constraints: s.constraints.clone(),
                        acceptance_criteria: s.acceptance_criteria.clone(),
                        depends_on: s.depends_on.clone(),
                    })
                    .collect(),
                name: m.name,
                checklist: m.checklist,
            })
            .collect(),
    })
}

/// The outline with the plan's approved milestones (done in an earlier round) in place of
/// whatever `outline` says about them: they cannot change (ADR-028). Milestones of `outline`
/// that repeat an approved one, by name or by holding only its step keys, are dropped, so a
/// planner may answer with the whole plan or only the new part.
pub fn with_locked(
    conn: &Connection,
    plan_id: &str,
    outline: &PlanOutline,
) -> AppResult<PlanOutline> {
    let current = self::outline(conn, plan_id)?;
    let approved: std::collections::HashSet<String> = milestones(conn, plan_id)?
        .into_iter()
        .filter(|m| m.approved_at.is_some())
        .map(|m| m.name)
        .collect();
    let locked: Vec<MilestoneOutline> = current
        .milestones
        .into_iter()
        .filter(|m| approved.contains(&m.name))
        .collect();
    let locked_keys: std::collections::HashSet<String> = locked
        .iter()
        .flat_map(|m| m.steps.iter().map(|s| s.key.trim().to_owned()))
        .collect();
    let fresh = outline.milestones.iter().filter(|m| {
        let repeats_name = locked.iter().any(|l| l.name.trim() == m.name.trim());
        let only_locked =
            !m.steps.is_empty() && m.steps.iter().all(|s| locked_keys.contains(s.key.trim()));
        !(repeats_name || only_locked)
    });
    let mut milestones = locked.clone();
    for m in fresh {
        let mut m = m.clone();
        // A new step cannot take the key of a finished one.
        m.steps.retain(|s| !locked_keys.contains(s.key.trim()));
        milestones.push(m);
    }
    Ok(PlanOutline { milestones })
}

/// Replaces the outline of a plan that has not started, or the open part of a reopened one:
/// approved milestones and their steps stay as they are. Dependencies on unknown keys are
/// dropped here; `PlanOutline::problems` reports them before approval.
pub fn replace_outline(
    conn: &mut Connection,
    plan_id: &str,
    outline: &PlanOutline,
) -> AppResult<()> {
    let outline = with_locked(conn, plan_id, outline)?;
    let round: i64 = conn.query_row("SELECT round FROM plans WHERE id = ?1", [plan_id], |r| {
        r.get(0)
    })?;
    let tx = conn.transaction()?;
    tx.execute(
        "DELETE FROM plan_milestones WHERE plan_id = ?1 AND approved_at IS NULL",
        [plan_id],
    )?;
    let now = now_utc();
    let mut ids = std::collections::HashMap::new();
    let mut locked_names = std::collections::HashSet::new();
    {
        let mut stmt = tx.prepare(
            "SELECT s.key, s.id, m.name FROM plan_steps s JOIN plan_milestones m ON m.id = s.milestone_id
             WHERE s.plan_id = ?1",
        )?;
        let rows = stmt.query_map([plan_id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
            ))
        })?;
        for row in rows {
            let (key, id, name) = row?;
            ids.insert(key, id);
            locked_names.insert(name);
        }
    }
    let locked_steps: std::collections::HashSet<String> = ids.keys().cloned().collect();
    for (m, milestone) in outline.milestones.iter().enumerate() {
        if locked_names.contains(&milestone.name) {
            continue;
        }
        let milestone_id = new_id();
        tx.execute(
            "INSERT INTO plan_milestones (id, plan_id, position, name, round, checklist_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                milestone_id,
                plan_id,
                m as i64,
                milestone.name.trim(),
                round,
                to_json(&milestone.checklist)?
            ],
        )?;
        for (s, step) in milestone.steps.iter().enumerate() {
            let key = step.key.trim();
            if key.is_empty() || ids.contains_key(key) {
                continue;
            }
            let id = new_id();
            tx.execute(
                "INSERT INTO plan_steps (id, plan_id, milestone_id, position, key, title, objective,
                    sections_json, constraints_json, acceptance_json, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    id,
                    plan_id,
                    milestone_id,
                    s as i64,
                    key,
                    step.title.trim(),
                    step.objective.trim(),
                    to_json(&step.sections)?,
                    to_json(&step.constraints)?,
                    to_json(&step.acceptance_criteria)?,
                    now
                ],
            )?;
            ids.insert(key.to_owned(), id);
        }
    }
    for milestone in &outline.milestones {
        for step in &milestone.steps {
            if locked_steps.contains(step.key.trim()) {
                continue;
            }
            let Some(id) = ids.get(step.key.trim()) else {
                continue;
            };
            for dep in &step.depends_on {
                if let Some(dep_id) = ids.get(dep.trim())
                    && dep_id != id
                {
                    tx.execute(
                        "INSERT OR IGNORE INTO plan_step_deps (step_id, depends_on_step_id)
                         VALUES (?1, ?2)",
                        params![id, dep_id],
                    )?;
                }
            }
        }
    }
    tx.execute(
        "UPDATE plans SET updated_at = ?2 WHERE id = ?1",
        params![plan_id, now],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn set_step_task(conn: &Connection, step_id: &str, task_id: &str) -> AppResult<()> {
    conn.execute(
        "UPDATE plan_steps SET task_id = ?2, updated_at = ?3 WHERE id = ?1",
        params![step_id, task_id, now_utc()],
    )?;
    Ok(())
}

pub fn set_step_status(
    conn: &Connection,
    step_id: &str,
    status: StepStatus,
    reason: Option<&str>,
) -> AppResult<bool> {
    let changed = conn.execute(
        "UPDATE plan_steps SET status = ?2, status_reason = ?3, updated_at = ?4
         WHERE id = ?1 AND (status != ?2 OR COALESCE(status_reason, '') != COALESCE(?3, ''))",
        params![step_id, status, reason, now_utc()],
    )?;
    Ok(changed > 0)
}

pub fn set_step_orchestrated(conn: &Connection, step_id: &str, session_id: &str) -> AppResult<()> {
    conn.execute(
        "UPDATE plan_steps SET orchestrated_session_id = ?2, updated_at = ?3 WHERE id = ?1",
        params![step_id, session_id, now_utc()],
    )?;
    Ok(())
}

pub fn add_step_retry(conn: &Connection, step_id: &str) -> AppResult<()> {
    conn.execute(
        "UPDATE plan_steps SET auto_retries_used = auto_retries_used + 1, updated_at = ?2
         WHERE id = ?1",
        params![step_id, now_utc()],
    )?;
    Ok(())
}

pub fn set_step_merged(
    conn: &Connection,
    step_id: &str,
    snapshot: &str,
    merge: &str,
) -> AppResult<()> {
    conn.execute(
        "UPDATE plan_steps SET status = 'merged', status_reason = NULL, snapshot_commit = ?2,
            merge_commit = ?3, updated_at = ?4 WHERE id = ?1",
        params![step_id, snapshot, merge, now_utc()],
    )?;
    Ok(())
}

/// A note on a step without changing its status (e.g. who merged it).
pub fn set_step_reason(conn: &Connection, step_id: &str, reason: Option<&str>) -> AppResult<()> {
    conn.execute(
        "UPDATE plan_steps SET status_reason = ?2, updated_at = ?3 WHERE id = ?1",
        params![step_id, reason, now_utc()],
    )?;
    Ok(())
}

pub fn set_step_review(
    conn: &Connection,
    step_id: &str,
    review: Option<&serde_json::Value>,
) -> AppResult<()> {
    let text = review.map(to_json).transpose()?;
    conn.execute(
        "UPDATE plan_steps SET review_json = ?2, updated_at = ?3 WHERE id = ?1",
        params![step_id, text, now_utc()],
    )?;
    Ok(())
}

pub fn add_message(
    conn: &Connection,
    plan_id: &str,
    role: &str,
    text: &str,
    note: Option<&str>,
    session_id: Option<&str>,
) -> AppResult<PlanMessage> {
    let id = new_id();
    conn.execute(
        "INSERT INTO plan_messages (id, plan_id, role, text, note, session_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![id, plan_id, role, text, note, session_id, now_utc()],
    )?;
    messages(conn, plan_id)?
        .into_iter()
        .find(|m| m.id == id)
        .ok_or_else(|| AppError::Internal("message not stored".into()))
}

pub fn messages(conn: &Connection, plan_id: &str) -> AppResult<Vec<PlanMessage>> {
    let mut stmt = conn.prepare(
        "SELECT id, plan_id, role, text, note, session_id, created_at FROM plan_messages
         WHERE plan_id = ?1 ORDER BY created_at, rowid",
    )?;
    let rows = stmt.query_map([plan_id], |row| {
        Ok(PlanMessage {
            id: row.get(0)?,
            plan_id: row.get(1)?,
            role: row.get(2)?,
            text: row.get(3)?,
            note: row.get(4)?,
            session_id: row.get(5)?,
            created_at: row.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_integration_task(conn: &Connection, plan_id: &str, task_id: &str) -> AppResult<()> {
    conn.execute(
        "UPDATE plans SET integration_task_id = ?2, updated_at = ?3 WHERE id = ?1",
        params![plan_id, task_id, now_utc()],
    )?;
    Ok(())
}

pub fn set_milestone_check(
    conn: &Connection,
    milestone_id: &str,
    status: Option<&str>,
    note: Option<&str>,
) -> AppResult<()> {
    conn.execute(
        "UPDATE plan_milestones SET check_status = ?2, check_note = ?3 WHERE id = ?1",
        params![milestone_id, status, note],
    )?;
    Ok(())
}

pub fn set_step_review_session(
    conn: &Connection,
    step_id: &str,
    session_id: Option<&str>,
) -> AppResult<()> {
    conn.execute(
        "UPDATE plan_steps SET review_session_id = ?2, updated_at = ?3 WHERE id = ?1",
        params![step_id, session_id, now_utc()],
    )?;
    Ok(())
}

pub fn update_settings(
    conn: &Connection,
    plan_id: &str,
    settings: &crate::domain::plan::PlanSettings,
) -> AppResult<Plan> {
    if let Some(problem) = settings.problem() {
        return Err(AppError::InvalidInput(problem.into()));
    }
    conn.execute(
        "UPDATE plans SET max_parallel = ?2, max_auto_retries = ?3, review_enabled = ?4,
            auto_accept_unchecked = ?5, auto_merge = ?6, final_review = ?8, updated_at = ?7
         WHERE id = ?1",
        params![
            plan_id,
            settings.max_parallel,
            settings.max_auto_retries,
            settings.review_enabled,
            settings.auto_accept_unchecked,
            settings.auto_merge,
            now_utc(),
            settings.final_review
        ],
    )?;
    get(conn, plan_id)
}
