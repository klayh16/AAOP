//! Agent session repository and task links.

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{json_column, optional_json_column, to_json};
use crate::domain::now_utc;
use crate::domain::session::{AgentSession, NewSession, SessionRole};
use crate::error::{AppError, AppResult};

pub(crate) const COLUMNS: &str = "id, provider_installation_id, provider, provider_session_id,
    project_id, origin, control_mode, title, status, status_reason, executable_path_snapshot,
    working_directory, process_id, process_group_id, process_started_at, stdout_offset,
    stderr_offset, permission_bridge, started_at, last_activity_at, ended_at, exit_code,
    model_name, usage_json, capabilities_snapshot_json, stdout_log_path, stderr_log_path,
    transcript_path, created_at, updated_at, resumed_from_session_id";

pub(crate) fn from_row(row: &Row<'_>) -> rusqlite::Result<AgentSession> {
    Ok(AgentSession {
        id: row.get("id")?,
        provider_installation_id: row.get("provider_installation_id")?,
        provider: row.get("provider")?,
        provider_session_id: row.get("provider_session_id")?,
        project_id: row.get("project_id")?,
        origin: row.get("origin")?,
        control_mode: row.get("control_mode")?,
        title: row.get("title")?,
        status: row.get("status")?,
        status_reason: row.get("status_reason")?,
        executable_path_snapshot: row.get("executable_path_snapshot")?,
        working_directory: row.get("working_directory")?,
        process_id: row.get("process_id")?,
        process_group_id: row.get("process_group_id")?,
        process_started_at: row.get("process_started_at")?,
        stdout_offset: row.get("stdout_offset")?,
        stderr_offset: row.get("stderr_offset")?,
        permission_bridge: row.get("permission_bridge")?,
        started_at: row.get("started_at")?,
        last_activity_at: row.get("last_activity_at")?,
        ended_at: row.get("ended_at")?,
        exit_code: row.get("exit_code")?,
        model_name: row.get("model_name")?,
        usage: optional_json_column(row, "usage_json")?,
        capabilities_snapshot: json_column(row, "capabilities_snapshot_json")?,
        stdout_log_path: row.get("stdout_log_path")?,
        stderr_log_path: row.get("stderr_log_path")?,
        transcript_path: row.get("transcript_path")?,
        resumed_from_session_id: row.get("resumed_from_session_id")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

/// Persists the session row before any process is spawned (ADR-015).
pub fn insert(conn: &Connection, session: &NewSession) -> AppResult<AgentSession> {
    let now = now_utc();
    conn.execute(
        "INSERT INTO agent_sessions (id, provider_installation_id, provider, provider_session_id,
            project_id, origin, control_mode, status, executable_path_snapshot, working_directory,
            permission_bridge, capabilities_snapshot_json, stdout_log_path, stderr_log_path,
            created_at, updated_at, title)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?15, ?16)",
        params![
            session.id,
            session.provider_installation_id,
            session.provider,
            session.provider_session_id,
            session.project_id,
            session.origin,
            session.control_mode,
            session.origin.initial_status(),
            session.executable_path_snapshot,
            session.working_directory,
            session.permission_bridge,
            to_json(&session.capabilities_snapshot)?,
            session.stdout_log_path,
            session.stderr_log_path,
            now,
            session.title,
        ],
    )?;
    get(conn, &session.id)
}

pub fn get(conn: &Connection, id: &str) -> AppResult<AgentSession> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM agent_sessions WHERE id = ?1"),
        [id],
        from_row,
    )
    .optional()?
    .ok_or_else(|| AppError::not_found("session", id))
}

/// Newest first.
pub fn list(
    conn: &Connection,
    project_id: Option<&str>,
    limit: u32,
) -> AppResult<Vec<AgentSession>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM agent_sessions
         WHERE (?1 IS NULL OR project_id = ?1)
         ORDER BY created_at DESC, id DESC LIMIT ?2"
    ))?;
    let rows = stmt.query_map(params![project_id, limit], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Managed sessions that may still have a live process (TDS §12.1).
pub fn list_active_managed(conn: &Connection) -> AppResult<Vec<AgentSession>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM agent_sessions
         WHERE origin = 'managed'
           AND status IN ('starting', 'running', 'waiting_for_input', 'waiting_for_approval', 'interrupting')
         ORDER BY created_at"
    ))?;
    let rows = stmt.query_map([], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Managed sessions AAOP could not decide (`unknown`); they leave it only through evidence.
pub fn list_unknown_managed(conn: &Connection) -> AppResult<Vec<AgentSession>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM agent_sessions
         WHERE origin = 'managed' AND status = 'unknown'
         ORDER BY created_at"
    ))?;
    let rows = stmt.query_map([], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The task this session is the primary session of, if any (TDS §5.6).
pub fn primary_task_id(conn: &Connection, session_id: &str) -> AppResult<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT task_id FROM task_sessions WHERE session_id = ?1 AND role = 'primary'",
            [session_id],
            |row| row.get(0),
        )
        .optional()?)
}

/// Links a session to a task. A new primary demotes the previous one to `other` (TDS §5.6).
pub fn link_to_task(
    conn: &mut Connection,
    task_id: &str,
    session_id: &str,
    role: SessionRole,
) -> AppResult<()> {
    let tx = conn.transaction()?;
    if role == SessionRole::Primary {
        tx.execute(
            "UPDATE task_sessions SET role = 'other' WHERE task_id = ?1 AND role = 'primary'",
            [task_id],
        )?;
    }
    tx.execute(
        "INSERT INTO task_sessions (task_id, session_id, role, linked_at, linked_by)
         VALUES (?1, ?2, ?3, ?4, 'user')
         ON CONFLICT(task_id, session_id) DO UPDATE SET role = excluded.role",
        params![task_id, session_id, role, now_utc()],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn primary_session_id(conn: &Connection, task_id: &str) -> AppResult<Option<String>> {
    Ok(conn
        .query_row(
            "SELECT session_id FROM task_sessions WHERE task_id = ?1 AND role = 'primary'",
            [task_id],
            |row| row.get(0),
        )
        .optional()?)
}

#[cfg(test)]
pub(crate) mod fixtures {
    use super::*;
    use crate::domain::new_id;
    use crate::domain::session::{ControlMode, Provider, SessionOrigin};
    use crate::domain::task::PermissionBridge;

    pub fn managed() -> NewSession {
        NewSession {
            id: new_id(),
            provider_installation_id: None,
            provider: Provider::ClaudeCode,
            provider_session_id: None,
            project_id: None,
            origin: SessionOrigin::Managed,
            control_mode: ControlMode::OwnedProcess,
            title: Some("fixture session".into()),
            executable_path_snapshot: Some("/usr/local/bin/claude".into()),
            working_directory: Some("/work/alpha".into()),
            permission_bridge: PermissionBridge::Static,
            capabilities_snapshot: serde_json::json!({ "launch": true }),
            stdout_log_path: None,
            stderr_log_path: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::session::SessionStatus;
    use crate::infrastructure::database::tasks;
    use crate::infrastructure::database::test_support::{db, new_task};

    #[test]
    fn managed_session_starts_in_starting() {
        let conn = db();
        let session = insert(&conn, &fixtures::managed()).expect("insert");
        assert_eq!(session.status, SessionStatus::Starting);
        assert_eq!(session.stdout_offset, 0);
        assert_eq!(get(&conn, &session.id).expect("get"), session);
    }

    #[test]
    fn one_primary_session_per_task() {
        let mut conn = db();
        let task = tasks::insert(&mut conn, &new_task("t", "o")).expect("task");
        let first = insert(&conn, &fixtures::managed()).expect("first");
        let second = insert(&conn, &fixtures::managed()).expect("second");
        link_to_task(&mut conn, &task.id, &first.id, SessionRole::Primary).expect("link 1");
        link_to_task(&mut conn, &task.id, &second.id, SessionRole::Primary).expect("link 2");
        assert_eq!(
            primary_session_id(&conn, &task.id).expect("primary"),
            Some(second.id.clone())
        );
        let role: String = conn
            .query_row(
                "SELECT role FROM task_sessions WHERE session_id = ?1",
                [&first.id],
                |r| r.get(0),
            )
            .expect("role");
        assert_eq!(role, "other");
    }
}
