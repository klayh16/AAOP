//! Read models for the UI (TDS §13): joined list rows, the dashboard and the activity feed.

use std::collections::BTreeMap;

use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};

use super::{approvals, events, providers, sessions, tasks, to_json};
use crate::domain::entities::{AgentEvent, Approval, ApprovalStatus, ProviderInstallation};
use crate::domain::session::{AgentSession, SessionStatus};
use crate::domain::task::{Task, TaskStatus};
use crate::error::AppResult;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionBrief {
    pub id: String,
    pub status: SessionStatus,
    pub model_name: Option<String>,
    pub last_activity_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskListItem {
    #[serde(flatten)]
    pub task: Task,
    pub project_name: Option<String>,
    /// The session that drives the task's status (TDS §5.6).
    pub primary_session: Option<SessionBrief>,
    pub session_count: i64,
    /// When the worktree was removed: whether its branch went too (ADR-030).
    pub branch_deleted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionListItem {
    #[serde(flatten)]
    pub session: AgentSession,
    pub project_name: Option<String>,
    pub task_id: Option<String>,
    pub task_title: Option<String>,
}

pub fn task_items(conn: &Connection, filter: &tasks::TaskFilter) -> AppResult<Vec<TaskListItem>> {
    tasks::list(conn, filter)?
        .into_iter()
        .map(|task| task_item(conn, task))
        .collect()
}

pub fn task_item(conn: &Connection, task: Task) -> AppResult<TaskListItem> {
    let project_name = match &task.project_id {
        Some(id) => conn
            .query_row("SELECT name FROM projects WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .ok(),
        None => None,
    };
    let primary_session = match sessions::primary_session_id(conn, &task.id)? {
        Some(id) => {
            let s = sessions::get(conn, &id)?;
            Some(SessionBrief {
                id: s.id,
                status: s.status,
                model_name: s.model_name,
                last_activity_at: s.last_activity_at,
            })
        }
        None => None,
    };
    let session_count = conn.query_row(
        "SELECT COUNT(*) FROM task_sessions WHERE task_id = ?1",
        [&task.id],
        |r| r.get(0),
    )?;
    let branch_deleted = task.worktree_removed_at.is_some()
        && conn
            .query_row(
                "SELECT payload_json FROM task_events WHERE task_id = ?1
                   AND event_type = 'task.worktree_removed' ORDER BY occurred_at DESC LIMIT 1",
                [&task.id],
                |r| r.get::<_, String>(0),
            )
            .ok()
            .and_then(|p| serde_json::from_str::<serde_json::Value>(&p).ok())
            .and_then(|v| v.get("branch_deleted").and_then(serde_json::Value::as_bool))
            .unwrap_or(false);
    Ok(TaskListItem {
        task,
        project_name,
        primary_session,
        session_count,
        branch_deleted,
    })
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SessionFilter {
    pub project_id: Option<String>,
    pub task_id: Option<String>,
    pub statuses: Vec<SessionStatus>,
}

pub fn session_items(
    conn: &Connection,
    filter: &SessionFilter,
    limit: u32,
) -> AppResult<Vec<SessionListItem>> {
    let statuses: Vec<&str> = filter.statuses.iter().map(|s| s.as_str()).collect();
    let mut stmt = conn.prepare(
        "SELECT s.id FROM agent_sessions s
         LEFT JOIN task_sessions ts ON ts.session_id = s.id
         WHERE (?1 IS NULL OR s.project_id = ?1)
           AND (?2 IS NULL OR ts.task_id = ?2)
           AND (?3 = '[]' OR s.status IN (SELECT value FROM json_each(?3)))
         GROUP BY s.id
         ORDER BY s.created_at DESC, s.id DESC
         LIMIT ?4",
    )?;
    let ids: Vec<String> = stmt
        .query_map(
            params![
                filter.project_id,
                filter.task_id,
                to_json(&statuses)?,
                limit
            ],
            |r| r.get(0),
        )?
        .collect::<Result<_, _>>()?;
    ids.iter().map(|id| session_item(conn, id)).collect()
}

pub fn session_item(conn: &Connection, id: &str) -> AppResult<SessionListItem> {
    let session = sessions::get(conn, id)?;
    let project_name = match &session.project_id {
        Some(pid) => conn
            .query_row("SELECT name FROM projects WHERE id = ?1", [pid], |r| {
                r.get(0)
            })
            .ok(),
        None => None,
    };
    let task: Option<(String, String)> = conn
        .query_row(
            "SELECT t.id, t.title FROM task_sessions ts JOIN tasks t ON t.id = ts.task_id
             WHERE ts.session_id = ?1 ORDER BY ts.role = 'primary' DESC LIMIT 1",
            [id],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .ok();
    let (task_id, task_title) = match task {
        Some((tid, title)) => (Some(tid), Some(title)),
        None => (None, None),
    };
    Ok(SessionListItem {
        session,
        project_name,
        task_id,
        task_title,
    })
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DashboardSummary {
    pub sessions_by_status: BTreeMap<String, i64>,
    pub tasks_by_status: BTreeMap<String, i64>,
    /// Starting, running, waiting or interrupting.
    pub active_sessions: Vec<SessionListItem>,
    /// Failed or unknown, newest first.
    pub attention_sessions: Vec<SessionListItem>,
    /// Tasks that are neither finished nor drafts.
    pub active_tasks: Vec<TaskListItem>,
    pub recent_events: Vec<AgentEvent>,
    pub providers: Vec<ProviderInstallation>,
    pub project_count: i64,
    /// Tool-permission requests waiting for the user, oldest first.
    pub pending_approvals: Vec<ApprovalListItem>,
}

/// An approval with the context the UI shows next to it (TDS §7.5.1).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalListItem {
    #[serde(flatten)]
    pub approval: Approval,
    pub task_title: Option<String>,
    pub session_title: Option<String>,
    pub working_directory: Option<String>,
    /// What the call does and where the risk is, read when listed (TDS §7.5.1), with the
    /// user's rules folded in (ADR-025).
    pub analysis: crate::domain::command_analysis::ApprovalAnalysis,
    /// The user's rules this request matches.
    pub matched_rules: Vec<crate::domain::approval_rules::MatchedRule>,
}

pub fn approval_item(conn: &Connection, approval: Approval) -> AppResult<ApprovalListItem> {
    let task_title = match &approval.task_id {
        Some(id) => conn
            .query_row("SELECT title FROM tasks WHERE id = ?1", [id], |r| r.get(0))
            .ok(),
        None => None,
    };
    let (session_title, working_directory) = match &approval.session_id {
        Some(id) => conn
            .query_row(
                "SELECT title, working_directory FROM agent_sessions WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or((None, None)),
        None => (None, None),
    };
    let input = approval
        .operation_payload
        .get("input")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let verdict = super::approval_rules::verdict(
        conn,
        approval.session_id.as_deref(),
        approval.tool_name.as_deref().unwrap_or(""),
        &input,
    )?;
    Ok(ApprovalListItem {
        approval,
        task_title,
        session_title,
        working_directory,
        analysis: verdict.analysis,
        matched_rules: verdict.matched,
    })
}

pub fn approval_items(
    conn: &Connection,
    filter: &approvals::ApprovalFilter,
    limit: u32,
) -> AppResult<Vec<ApprovalListItem>> {
    approvals::list(conn, filter, limit)?
        .into_iter()
        .map(|a| approval_item(conn, a))
        .collect()
}

/// A page of approvals with the analysis, and how many match in all.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ApprovalPage {
    pub items: Vec<ApprovalListItem>,
    pub total: i64,
}

pub fn approval_page(
    conn: &Connection,
    filter: &approvals::ApprovalFilter,
    offset: u32,
    limit: u32,
) -> AppResult<ApprovalPage> {
    let (rows, total) = approvals::page(conn, filter, offset, limit)?;
    let items = rows
        .into_iter()
        .map(|a| approval_item(conn, a))
        .collect::<AppResult<_>>()?;
    Ok(ApprovalPage { items, total })
}

fn counts(conn: &Connection, sql: &str) -> AppResult<BTreeMap<String, i64>> {
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn dashboard(conn: &Connection) -> AppResult<DashboardSummary> {
    use SessionStatus as S;
    let active_sessions = session_items(
        conn,
        &SessionFilter {
            statuses: vec![
                S::Starting,
                S::Running,
                S::WaitingForInput,
                S::WaitingForApproval,
                S::Interrupting,
            ],
            ..SessionFilter::default()
        },
        50,
    )?;
    let attention_sessions = session_items(
        conn,
        &SessionFilter {
            statuses: vec![S::Failed, S::Unknown],
            ..SessionFilter::default()
        },
        10,
    )?;
    use TaskStatus as T;
    let active_tasks = task_items(
        conn,
        &tasks::TaskFilter {
            project_id: None,
            statuses: vec![
                T::Ready,
                T::Queued,
                T::Running,
                T::WaitingForInput,
                T::WaitingForApproval,
                T::Blocked,
                T::Verifying,
                T::Failed,
                T::Stalled,
                T::BudgetExhausted,
                T::CompletedUnverified,
            ],
        },
    )?;
    Ok(DashboardSummary {
        sessions_by_status: counts(
            conn,
            "SELECT status, COUNT(*) FROM agent_sessions GROUP BY status",
        )?,
        tasks_by_status: counts(conn, "SELECT status, COUNT(*) FROM tasks GROUP BY status")?,
        active_sessions,
        attention_sessions,
        active_tasks,
        recent_events: list_events(conn, &EventFilter::default(), None, 20)?,
        providers: providers::list(conn)?,
        pending_approvals: approval_items(
            conn,
            &approvals::ApprovalFilter {
                statuses: vec![ApprovalStatus::Pending],
                ..approvals::ApprovalFilter::default()
            },
            50,
        )?,
        project_count: conn.query_row(
            "SELECT COUNT(*) FROM projects WHERE archived_at IS NULL",
            [],
            |r| r.get(0),
        )?,
    })
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EventFilter {
    pub project_id: Option<String>,
    pub task_id: Option<String>,
    pub session_id: Option<String>,
    pub provider: Option<String>,
    pub event_types: Vec<String>,
    pub sources: Vec<String>,
}

/// Keyset cursor: events strictly older than this one.
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventCursor {
    pub received_at: String,
    pub id: String,
}

/// Newest first, across sessions (TDS §13.6).
pub fn list_events(
    conn: &Connection,
    filter: &EventFilter,
    before: Option<&EventCursor>,
    limit: u32,
) -> AppResult<Vec<AgentEvent>> {
    let ids: Vec<String> = {
        let mut stmt = conn.prepare(
            "SELECT e.id FROM agent_events e
             LEFT JOIN agent_sessions s ON s.id = e.session_id
             LEFT JOIN tasks t ON t.id = e.task_id
             WHERE (?1 IS NULL OR s.project_id = ?1 OR t.project_id = ?1)
               AND (?2 IS NULL OR e.task_id = ?2)
               AND (?3 IS NULL OR e.session_id = ?3)
               AND (?4 IS NULL OR e.provider = ?4)
               AND (?5 = '[]' OR e.event_type IN (SELECT value FROM json_each(?5)))
               AND (?6 = '[]' OR e.source IN (SELECT value FROM json_each(?6)))
               AND (?7 IS NULL OR e.received_at < ?7 OR (e.received_at = ?7 AND e.id < ?8))
             ORDER BY e.received_at DESC, e.id DESC
             LIMIT ?9",
        )?;
        stmt.query_map(
            params![
                filter.project_id,
                filter.task_id,
                filter.session_id,
                filter.provider,
                to_json(&filter.event_types)?,
                to_json(&filter.sources)?,
                before.map(|c| c.received_at.clone()),
                before.map(|c| c.id.clone()),
                limit
            ],
            |r| r.get(0),
        )?
        .collect::<Result<_, _>>()?
    };
    ids.iter().map(|id| events::get(conn, id)).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogChunk {
    pub text: String,
    pub offset: u64,
    pub next_offset: u64,
    pub size: u64,
}

/// A slice of a session's stdout or stderr file (TDS §13.5 log viewer).
pub fn session_log(
    conn: &Connection,
    session_id: &str,
    stream: &str,
    offset: u64,
    limit: u64,
) -> AppResult<LogChunk> {
    use std::io::{Read, Seek, SeekFrom};
    let session = sessions::get(conn, session_id)?;
    let path = match stream {
        "stdout" => session.stdout_log_path,
        "stderr" => session.stderr_log_path,
        other => {
            return Err(crate::error::AppError::InvalidInput(format!(
                "unknown stream {other:?}"
            )));
        }
    };
    let Some(path) = path else {
        return Ok(LogChunk {
            text: String::new(),
            offset,
            next_offset: offset,
            size: 0,
        });
    };
    let mut file = match std::fs::File::open(&path) {
        Ok(f) => f,
        Err(_) => {
            return Ok(LogChunk {
                text: String::new(),
                offset,
                next_offset: offset,
                size: 0,
            });
        }
    };
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    let offset = offset.min(size);
    file.seek(SeekFrom::Start(offset))
        .map_err(|e| crate::error::AppError::Internal(format!("seek: {e}")))?;
    let mut buf = Vec::new();
    file.take(limit.min(512 * 1024))
        .read_to_end(&mut buf)
        .map_err(|e| crate::error::AppError::Internal(format!("read: {e}")))?;
    Ok(LogChunk {
        next_offset: offset + buf.len() as u64,
        text: String::from_utf8_lossy(&buf).into_owned(),
        offset,
        size,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::session::SessionRole;
    use crate::infrastructure::database::sessions::fixtures;
    use crate::infrastructure::database::test_support::{db, new_task};

    #[test]
    fn joined_rows_and_dashboard() {
        let mut conn = db();
        let task = tasks::insert(&mut conn, &new_task("Fix login", "do it")).expect("task");
        let linked = sessions::insert(&conn, &fixtures::managed()).expect("s1");
        let unassigned = sessions::insert(&conn, &fixtures::managed()).expect("s2");
        sessions::link_to_task(&mut conn, &task.id, &linked.id, SessionRole::Primary)
            .expect("link");

        let items = task_items(&conn, &tasks::TaskFilter::default()).expect("tasks");
        assert_eq!(
            items[0].primary_session.as_ref().map(|s| s.id.as_str()),
            Some(linked.id.as_str())
        );
        assert_eq!(items[0].session_count, 1);

        let all = session_items(&conn, &SessionFilter::default(), 10).expect("sessions");
        assert_eq!(all.len(), 2);
        let by_task = session_items(
            &conn,
            &SessionFilter {
                task_id: Some(task.id.clone()),
                ..SessionFilter::default()
            },
            10,
        )
        .expect("by task");
        assert_eq!(by_task.len(), 1);
        assert_eq!(by_task[0].task_title.as_deref(), Some("Fix login"));
        let none = session_item(&conn, &unassigned.id).expect("unassigned");
        assert!(none.task_id.is_none());

        let summary = dashboard(&conn).expect("dashboard");
        assert_eq!(summary.sessions_by_status.get("starting"), Some(&2));
        assert_eq!(summary.active_sessions.len(), 2);
        assert_eq!(summary.active_tasks.len(), 1);
    }
}
