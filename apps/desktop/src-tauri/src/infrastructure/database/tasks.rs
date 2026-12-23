//! Task repository. Every state change appends a task event in the same transaction (§6.3).

use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde_json::json;

use super::{json_column, to_json};
use crate::domain::entities::TaskEvent;
use crate::domain::task::{
    Actor, NewTask, Task, TaskContract, TaskPhase, TaskStatus, TransitionContext, check_transition,
    is_launch,
};
use crate::domain::{new_id, now_utc};
use crate::error::{AppError, AppResult};

const COLUMNS: &str = "id, project_id, title, description, objective, constraints_json,
    acceptance_criteria_json, delivery_requirements_json, requirements_version, status,
    status_reason, phase, priority, budget_max_attempts, budget_max_duration_seconds,
    budget_max_cost_usd, attempts_used, base_ref, branch_name, worktree_path,
    worktree_setup_log_path, worktree_removed_at, permission_policy_json, created_at, updated_at, started_at, completed_at,
    stall_after_seconds, stall_suggested_at, stall_reason, stall_dismissed_at, provider, start_from_ref, kind";

fn from_row(row: &Row<'_>) -> rusqlite::Result<Task> {
    Ok(Task {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        contract: TaskContract {
            title: row.get("title")?,
            description: row.get("description")?,
            objective: row.get("objective")?,
            constraints: json_column(row, "constraints_json")?,
            acceptance_criteria: json_column(row, "acceptance_criteria_json")?,
            delivery_requirements: json_column(row, "delivery_requirements_json")?,
        },
        requirements_version: row.get("requirements_version")?,
        status: row.get("status")?,
        status_reason: row.get("status_reason")?,
        phase: row.get("phase")?,
        priority: row.get("priority")?,
        budget_max_attempts: row.get("budget_max_attempts")?,
        budget_max_duration_seconds: row.get("budget_max_duration_seconds")?,
        budget_max_cost_usd: row.get("budget_max_cost_usd")?,
        attempts_used: row.get("attempts_used")?,
        base_ref: row.get("base_ref")?,
        branch_name: row.get("branch_name")?,
        worktree_path: row.get("worktree_path")?,
        worktree_setup_log_path: row.get("worktree_setup_log_path")?,
        worktree_removed_at: row.get("worktree_removed_at")?,
        permission_policy: json_column(row, "permission_policy_json")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        started_at: row.get("started_at")?,
        completed_at: row.get("completed_at")?,
        stall_after_seconds: row.get("stall_after_seconds")?,
        stall_suggested_at: row.get("stall_suggested_at")?,
        stall_reason: row.get("stall_reason")?,
        stall_dismissed_at: row.get("stall_dismissed_at")?,
        provider: row.get("provider")?,
        start_from_ref: row.get("start_from_ref")?,
        kind: row.get("kind")?,
    })
}

/// Creates a task. It starts in `ready` when the contract is launchable, otherwise `draft`.
pub fn insert(conn: &mut Connection, input: &NewTask) -> AppResult<Task> {
    let tx = conn.transaction()?;
    let id = new_id();
    let now = now_utc();
    let status = if input.contract.is_launchable() {
        TaskStatus::Ready
    } else {
        TaskStatus::Draft
    };
    let c = &input.contract;
    tx.execute(
        "INSERT INTO tasks (id, project_id, title, description, objective, constraints_json,
            acceptance_criteria_json, delivery_requirements_json, status, phase, priority,
            budget_max_attempts, budget_max_duration_seconds, budget_max_cost_usd,
            permission_policy_json, created_at, updated_at, provider)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?16, ?17)",
        params![
            id,
            input.project_id,
            c.title,
            c.description,
            c.objective,
            to_json(&c.constraints)?,
            to_json(&c.acceptance_criteria)?,
            to_json(&c.delivery_requirements)?,
            status,
            TaskPhase::Unknown,
            input.priority,
            input.budget_max_attempts,
            input.budget_max_duration_seconds,
            input.budget_max_cost_usd,
            to_json(&input.permission_policy)?,
            now,
            input.provider,
        ],
    )?;
    append_event(
        &tx,
        &id,
        "task.created",
        &json!({ "status": status, "requirementsVersion": 1 }),
        &now,
    )?;
    let task = get_in(&tx, &id)?;
    tx.commit()?;
    Ok(task)
}

pub fn get(conn: &Connection, id: &str) -> AppResult<Task> {
    get_in(conn, id)
}

fn get_in(conn: &Connection, id: &str) -> AppResult<Task> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM tasks WHERE id = ?1"),
        [id],
        from_row,
    )
    .optional()?
    .ok_or_else(|| AppError::not_found("task", id))
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TaskFilter {
    pub project_id: Option<String>,
    pub statuses: Vec<TaskStatus>,
}

/// Newest first.
pub fn list(conn: &Connection, filter: &TaskFilter) -> AppResult<Vec<Task>> {
    let statuses: Vec<&str> = filter.statuses.iter().map(|s| s.as_str()).collect();
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM tasks
         WHERE kind = 'work' AND (?1 IS NULL OR project_id = ?1)
           AND (?2 = '[]' OR status IN (SELECT value FROM json_each(?2)))
         ORDER BY created_at DESC, id DESC"
    ))?;
    let rows = stmt.query_map(params![filter.project_id, to_json(&statuses)?], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// A requested task transition.
#[derive(Debug, Clone)]
pub struct TransitionRequest {
    pub to: TaskStatus,
    pub actor: Actor,
    pub note: Option<String>,
    /// Set by the caller that stopped the processes; see `TransitionContext`.
    pub processes_stopped: bool,
}

/// Validates and applies one transition, appending its task event atomically.
pub fn transition(conn: &mut Connection, id: &str, request: &TransitionRequest) -> AppResult<Task> {
    let tx = conn.transaction()?;
    let task = transition_in(&tx, id, request)?;
    tx.commit()?;
    Ok(task)
}

pub fn transition_in(
    tx: &Transaction<'_>,
    id: &str,
    request: &TransitionRequest,
) -> AppResult<Task> {
    let task = get_in(tx, id)?;
    let from = task.status;
    let to = request.to;
    let note = request
        .note
        .as_deref()
        .map(str::trim)
        .filter(|n| !n.is_empty());
    check_transition(
        from,
        to,
        TransitionContext {
            actor: request.actor,
            note,
            contract_launchable: task.contract.is_launchable(),
            processes_stopped: request.processes_stopped,
        },
    )?;

    let mut attempts = task.attempts_used;
    if is_launch(task.status, to) {
        if let Some(max) = task.budget_max_attempts
            && attempts >= max
        {
            return Err(AppError::AttemptBudgetExhausted { max });
        }
        attempts += 1;
    }

    let now = now_utc();
    let started_at = match (to, &task.started_at) {
        (TaskStatus::Running, None) => Some(now.clone()),
        _ => task.started_at.clone(),
    };
    let completed_at = if to.is_terminal() {
        Some(now.clone())
    } else if matches!(
        to,
        TaskStatus::Ready | TaskStatus::Draft | TaskStatus::Queued
    ) {
        None
    } else {
        task.completed_at.clone()
    };
    tx.execute(
        "UPDATE tasks SET status = ?2, status_reason = ?3, attempts_used = ?4, started_at = ?5,
            completed_at = ?6, updated_at = ?7
         WHERE id = ?1",
        params![id, to, note, attempts, started_at, completed_at, now],
    )?;
    append_event(
        tx,
        id,
        event_type(from, to),
        &json!({ "from": from, "to": to, "actor": request.actor, "note": note, "attempt": attempts }),
        &now,
    )?;
    get_in(tx, id)
}

/// Task event names from TDS §5.8; other changes are `task.status_changed`.
fn event_type(from: TaskStatus, to: TaskStatus) -> &'static str {
    match to {
        TaskStatus::Queued => "task.queued",
        TaskStatus::Running if from == TaskStatus::Queued => "task.started",
        TaskStatus::Blocked => "task.blocked",
        TaskStatus::Stalled => "task.stalled",
        TaskStatus::BudgetExhausted => "task.budget_exhausted",
        TaskStatus::Succeeded => "task.verification_passed",
        TaskStatus::Failed if from == TaskStatus::Verifying => "task.verification_failed",
        TaskStatus::AcceptedManual => "task.accepted_manual",
        TaskStatus::Cancelled => "task.cancelled",
        _ => "task.status_changed",
    }
}

pub fn append_event(
    conn: &Connection,
    task_id: &str,
    event_type: &str,
    payload: &serde_json::Value,
    occurred_at: &str,
) -> AppResult<()> {
    conn.execute(
        "INSERT INTO task_events (id, task_id, event_type, occurred_at, payload_json)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            new_id(),
            task_id,
            event_type,
            occurred_at,
            to_json(payload)?
        ],
    )?;
    Ok(())
}

/// Oldest first. Ties within a millisecond keep insertion order (UUIDv7 ids sort by time).
pub fn list_events(conn: &Connection, task_id: &str) -> AppResult<Vec<TaskEvent>> {
    let mut stmt = conn.prepare(
        "SELECT id, task_id, event_type, occurred_at, payload_json FROM task_events
         WHERE task_id = ?1 ORDER BY occurred_at, id",
    )?;
    let rows = stmt.query_map([task_id], |row| {
        Ok(TaskEvent {
            id: row.get("id")?,
            task_id: row.get("task_id")?,
            event_type: row.get("event_type")?,
            occurred_at: row.get("occurred_at")?,
            payload: json_column(row, "payload_json")?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::database::test_support::{db, new_task};

    fn request(to: TaskStatus, actor: Actor) -> TransitionRequest {
        TransitionRequest {
            to,
            actor,
            note: None,
            processes_stopped: true,
        }
    }

    #[test]
    fn create_list_get_with_status_from_contract() {
        let mut conn = db();
        let ready = insert(&mut conn, &new_task("Fix login", "Make login work")).expect("ready");
        let draft = insert(&mut conn, &new_task("Idea", "")).expect("draft");
        assert_eq!(ready.status, TaskStatus::Ready);
        assert_eq!(draft.status, TaskStatus::Draft);
        assert_eq!(get(&conn, &ready.id).expect("get"), ready);

        let all = list(&conn, &TaskFilter::default()).expect("list");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].id, draft.id, "newest first");

        let only_ready = list(
            &conn,
            &TaskFilter {
                statuses: vec![TaskStatus::Ready],
                ..Default::default()
            },
        )
        .expect("filtered");
        assert_eq!(only_ready, vec![ready.clone()]);

        let events = list_events(&conn, &ready.id).expect("events");
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].event_type, "task.created");
    }

    #[test]
    fn task_with_unknown_project_is_rejected() {
        let mut conn = db();
        let mut input = new_task("t", "o");
        input.project_id = Some("missing".into());
        assert!(insert(&mut conn, &input).is_err());
    }

    #[test]
    fn transition_updates_projection_and_appends_event() {
        let mut conn = db();
        let task = insert(&mut conn, &new_task("t", "o")).expect("task");
        let queued = transition(
            &mut conn,
            &task.id,
            &request(TaskStatus::Queued, Actor::User),
        )
        .expect("launch");
        assert_eq!(queued.status, TaskStatus::Queued);
        assert_eq!(queued.attempts_used, 1);
        let running = transition(
            &mut conn,
            &task.id,
            &request(TaskStatus::Running, Actor::System),
        )
        .expect("start");
        assert!(running.started_at.is_some());

        let types: Vec<_> = list_events(&conn, &task.id)
            .expect("events")
            .into_iter()
            .map(|e| e.event_type)
            .collect();
        assert_eq!(types, ["task.created", "task.queued", "task.started"]);
    }

    #[test]
    fn rejected_transition_changes_nothing() {
        let mut conn = db();
        let task = insert(&mut conn, &new_task("t", "o")).expect("task");
        let err = transition(
            &mut conn,
            &task.id,
            &request(TaskStatus::Succeeded, Actor::System),
        )
        .expect_err("ready -> succeeded");
        assert_eq!(err.code(), "invalid_transition");
        assert_eq!(get(&conn, &task.id).expect("get"), task);
        assert_eq!(list_events(&conn, &task.id).expect("events").len(), 1);
    }

    #[test]
    fn attempt_budget_limits_launches() {
        let mut conn = db();
        let mut input = new_task("t", "o");
        input.budget_max_attempts = Some(1);
        let task = insert(&mut conn, &input).expect("task");
        for (to, actor) in [
            (TaskStatus::Queued, Actor::User),
            (TaskStatus::Running, Actor::System),
            (TaskStatus::Failed, Actor::System),
        ] {
            transition(&mut conn, &task.id, &request(to, actor)).expect("step");
        }
        let err = transition(
            &mut conn,
            &task.id,
            &request(TaskStatus::Queued, Actor::User),
        )
        .expect_err("second launch");
        assert_eq!(err.code(), "attempt_budget_exhausted");
        assert_eq!(
            get(&conn, &task.id).expect("get").status,
            TaskStatus::Failed
        );
    }

    #[test]
    fn accepted_manual_keeps_the_note() {
        let mut conn = db();
        let task = insert(&mut conn, &new_task("t", "o")).expect("task");
        for (to, actor) in [
            (TaskStatus::Queued, Actor::User),
            (TaskStatus::Running, Actor::System),
            (TaskStatus::CompletedUnverified, Actor::System),
        ] {
            transition(&mut conn, &task.id, &request(to, actor)).expect("step");
        }
        let mut accept = request(TaskStatus::AcceptedManual, Actor::User);
        assert!(transition(&mut conn, &task.id, &accept).is_err());
        accept.note = Some("Checked by hand".into());
        let accepted = transition(&mut conn, &task.id, &accept).expect("accept");
        assert_eq!(accepted.status_reason.as_deref(), Some("Checked by hand"));
        assert!(accepted.completed_at.is_some());
    }

    #[test]
    fn task_events_are_append_only() {
        let mut conn = db();
        let task = insert(&mut conn, &new_task("t", "o")).expect("task");
        let update = conn.execute("UPDATE task_events SET event_type = 'x'", []);
        assert!(
            update
                .expect_err("update")
                .to_string()
                .contains("append-only")
        );
        let delete = conn.execute("DELETE FROM task_events WHERE task_id = ?1", [&task.id]);
        assert!(
            delete
                .expect_err("delete")
                .to_string()
                .contains("append-only")
        );
    }
}
