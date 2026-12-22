//! Stall suggestions and the user's way out of an uncertain run (TDS §6.1, §12.1).
//!
//! A stall is only ever suggested: AAOP records `task.stall_suggested` and shows it, and the user
//! decides whether the task is `stalled`. Two signals:
//! - silence: the primary session is `running` with no provider event for the task's
//!   `stall_after_seconds`;
//! - repetition: the same tool with identical input called `REPEAT_LIMIT` times in a row.

use rusqlite::{Connection, params};
use serde_json::json;

use crate::application::sessions::EventSink;
use crate::domain::now_utc;
use crate::domain::session::SessionStatus;
use crate::domain::task::{Actor, Task, TaskStatus};
use crate::error::{AppError, AppResult};
use crate::infrastructure::database::tasks::{self, TransitionRequest};
use crate::infrastructure::database::{Db, sessions};

pub const REPEAT_LIMIT: usize = 3;
pub const REASON_SILENCE: &str = "silence";
pub const REASON_REPEAT: &str = "repeat";

fn suggest(conn: &mut Connection, task_id: &str, reason: &str, detail: &str) -> AppResult<Task> {
    let now = now_utc();
    conn.execute(
        "UPDATE tasks SET stall_suggested_at = ?2, stall_reason = ?3, updated_at = ?2 WHERE id = ?1",
        params![task_id, now, reason],
    )?;
    tasks::append_event(
        conn,
        task_id,
        "task.stall_suggested",
        &json!({ "reason": reason, "detail": detail }),
        &now,
    )?;
    tasks::get(conn, task_id)
}

fn clear(conn: &mut Connection, task_id: &str, event: Option<&str>) -> AppResult<Task> {
    let now = now_utc();
    conn.execute(
        "UPDATE tasks SET stall_suggested_at = NULL, stall_reason = NULL, updated_at = ?2 WHERE id = ?1",
        params![task_id, now],
    )?;
    if let Some(event) = event {
        tasks::append_event(conn, task_id, event, &json!({}), &now)?;
    }
    tasks::get(conn, task_id)
}

/// True when the session's last `REPEAT_LIMIT` tool calls are the same tool with the same input.
pub fn repeats(conn: &Connection, session_id: &str) -> AppResult<bool> {
    let mut stmt = conn.prepare(
        "SELECT payload_json FROM agent_events WHERE session_id = ?1 AND event_type = 'tool.started'
           AND source = 'stdout' ORDER BY sequence_no DESC LIMIT ?2",
    )?;
    let calls: Vec<serde_json::Value> = stmt
        .query_map(params![session_id, REPEAT_LIMIT as i64], |r| {
            r.get::<_, String>(0)
        })?
        .filter_map(Result::ok)
        .filter_map(|p| serde_json::from_str(&p).ok())
        .map(|v: serde_json::Value| json!([v.get("tool_name"), v.get("input")]))
        .collect();
    Ok(calls.len() == REPEAT_LIMIT && calls.iter().all(|c| c == &calls[0]))
}

/// Called after new events of a managed session were stored.
pub fn check_repetition(conn: &mut Connection, session_id: &str) -> AppResult<Option<Task>> {
    let Some(task_id) = sessions::primary_task_id(conn, session_id)? else {
        return Ok(None);
    };
    let task = tasks::get(conn, &task_id)?;
    if task.status != TaskStatus::Running
        || task.stall_suggested_at.is_some()
        || !repeats(conn, session_id)?
    {
        return Ok(None);
    }
    // Not again for the same calls the user already dismissed.
    let latest_call: Option<String> = conn
        .query_row(
            "SELECT received_at FROM agent_events WHERE session_id = ?1 AND event_type = 'tool.started'
             ORDER BY sequence_no DESC LIMIT 1",
            [session_id],
            |r| r.get(0),
        )
        .ok();
    if let (Some(dismissed), Some(call)) = (&task.stall_dismissed_at, &latest_call)
        && call <= dismissed
    {
        return Ok(None);
    }
    Ok(Some(suggest(
        conn,
        &task_id,
        REASON_REPEAT,
        &format!("the same tool call {REPEAT_LIMIT} times in a row"),
    )?))
}

/// Task id, task status, suggested at, reason, dismissed at, stall after (s), session last
/// activity, session status.
type StallRow = (
    String,
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    i64,
    Option<String>,
    String,
);

/// One sweep: suggest silent stalls, withdraw suggestions that no longer hold.
pub fn sweep(db: &Db, sink: &dyn EventSink) -> AppResult<usize> {
    let changed = db.with(|conn| {
        let rows: Vec<StallRow> = {
            let mut stmt = conn.prepare(
                "SELECT t.id, t.status, t.stall_suggested_at, t.stall_reason, t.stall_dismissed_at,
                        t.stall_after_seconds, s.last_activity_at, s.status
                 FROM tasks t
                 JOIN task_sessions ts ON ts.task_id = t.id AND ts.role = 'primary'
                 JOIN agent_sessions s ON s.id = ts.session_id
                 WHERE t.status = 'running' OR t.stall_suggested_at IS NOT NULL",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                ))
            })?;
            rows.collect::<Result<_, _>>()?
        };
        let now = chrono::Utc::now();
        let mut out = Vec::new();
        for (id, status, suggested, reason, dismissed, after, last_activity, session_status) in rows
        {
            let running = status == "running" && session_status == SessionStatus::Running.as_str();
            let since = |t: &Option<String>| {
                t.as_deref()
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                    .map(|t| (now - t.with_timezone(&chrono::Utc)).num_seconds())
            };
            match suggested {
                Some(at) => {
                    let activity_after = last_activity.as_deref().is_some_and(|a| a > at.as_str());
                    if !running || (reason.as_deref() == Some(REASON_SILENCE) && activity_after) {
                        out.push(clear(conn, &id, None)?);
                    }
                }
                None if running => {
                    let quiet = since(&last_activity).unwrap_or(0);
                    let since_dismissed = since(&dismissed).unwrap_or(i64::MAX);
                    if quiet >= after && since_dismissed >= after {
                        out.push(suggest(
                            conn,
                            &id,
                            REASON_SILENCE,
                            &format!(
                                "no provider event for {} minutes while the process is alive",
                                quiet / 60
                            ),
                        )?);
                    }
                }
                None => {}
            }
        }
        Ok(out)
    })?;
    for task in &changed {
        sink.task_updated(task);
    }
    Ok(changed.len())
}

pub const MIN_STALL_AFTER: i64 = 60;
pub const MAX_STALL_AFTER: i64 = 86_400;

/// Changes how long a task may be silent before a stall is suggested.
pub fn set_stall_after(conn: &mut Connection, task_id: &str, seconds: i64) -> AppResult<Task> {
    if !(MIN_STALL_AFTER..=MAX_STALL_AFTER).contains(&seconds) {
        return Err(AppError::InvalidInput(
            "the stall threshold must be between 1 minute and 24 hours".into(),
        ));
    }
    let before = tasks::get(conn, task_id)?;
    let now = now_utc();
    conn.execute(
        "UPDATE tasks SET stall_after_seconds = ?2, updated_at = ?3 WHERE id = ?1",
        params![task_id, seconds, now],
    )?;
    tasks::append_event(
        conn,
        task_id,
        "task.stall_policy_changed",
        &json!({ "from": before.stall_after_seconds, "to": seconds }),
        &now,
    )?;
    tasks::get(conn, task_id)
}

pub fn dismiss(conn: &mut Connection, task_id: &str) -> AppResult<Task> {
    let now = now_utc();
    conn.execute(
        "UPDATE tasks SET stall_dismissed_at = ?2 WHERE id = ?1",
        params![task_id, now],
    )?;
    clear(conn, task_id, Some("task.stall_dismissed"))
}

/// The user confirms the suggestion: `running → stalled`.
pub fn mark_stalled(conn: &mut Connection, task_id: &str) -> AppResult<Task> {
    let task = tasks::transition(
        conn,
        task_id,
        &TransitionRequest {
            to: TaskStatus::Stalled,
            actor: Actor::User,
            note: Some("confirmed stall suggestion".into()),
            processes_stopped: false,
        },
    )?;
    clear(conn, &task.id, None)
}

/// Closes a task whose run ended without an outcome AAOP could confirm: only when its primary
/// session is `unknown` or over, and with a note on how the user checked (TDS §12.1).
pub fn mark_failed_after_check(
    conn: &mut Connection,
    task_id: &str,
    note: &str,
) -> AppResult<Task> {
    if note.trim().is_empty() {
        return Err(AppError::InvalidInput(
            "say how you checked that the run did not finish".into(),
        ));
    }
    let task = tasks::get(conn, task_id)?;
    if task.status != TaskStatus::Running {
        return Err(AppError::InvalidInput(
            "only a running task can be closed this way".into(),
        ));
    }
    let session = match sessions::primary_session_id(conn, task_id)? {
        Some(id) => Some(sessions::get(conn, &id)?),
        None => None,
    };
    let settled = session
        .as_ref()
        .is_none_or(|s| s.status == SessionStatus::Unknown || s.status.is_terminal());
    if !settled {
        return Err(AppError::InvalidInput(
            "the session may still be running; stop it first or wait for its outcome".into(),
        ));
    }
    tasks::transition(
        conn,
        task_id,
        &TransitionRequest {
            to: TaskStatus::Failed,
            actor: Actor::User,
            note: Some(format!("closed after checking: {}", note.trim())),
            processes_stopped: true,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::database::test_support::{db, new_task};

    #[test]
    fn the_stall_threshold_is_bounded_and_saved() {
        let mut conn = db();
        let task = tasks::insert(&mut conn, &new_task("t", "o")).expect("task");
        assert_eq!(task.stall_after_seconds, 600);
        assert!(set_stall_after(&mut conn, &task.id, 59).is_err());
        assert!(set_stall_after(&mut conn, &task.id, 86_401).is_err());
        let saved = set_stall_after(&mut conn, &task.id, 60).expect("set");
        assert_eq!(saved.stall_after_seconds, 60);
        let events = tasks::list_events(&conn, &task.id).expect("events");
        assert!(
            events
                .iter()
                .any(|e| e.event_type == "task.stall_policy_changed")
        );
    }
}
