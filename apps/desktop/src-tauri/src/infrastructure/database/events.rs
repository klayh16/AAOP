//! Agent event queries. Events are written only through `ingest`; there is no update or delete.

use rusqlite::{Connection, Row, params};

use super::json_column;
use crate::domain::entities::AgentEvent;
use crate::error::AppResult;

/// Version of the `AgentEvent` DTO (TDS §14.8).
pub const EVENT_SCHEMA_VERSION: u32 = 1;

fn from_row(row: &Row<'_>) -> rusqlite::Result<AgentEvent> {
    Ok(AgentEvent {
        schema_version: EVENT_SCHEMA_VERSION,
        id: row.get("id")?,
        session_id: row.get("session_id")?,
        task_id: row.get("task_id")?,
        provider: row.get("provider")?,
        provider_event_id: row.get("provider_event_id")?,
        event_type: row.get("event_type")?,
        source: row.get("source")?,
        occurred_at: row.get("occurred_at")?,
        received_at: row.get("received_at")?,
        sequence_no: row.get("sequence_no")?,
        summary: row.get("summary")?,
        payload: json_column(row, "payload_json")?,
        raw_payload_ref: row.get("raw_payload_ref")?,
    })
}

pub fn get(conn: &Connection, id: &str) -> AppResult<AgentEvent> {
    use rusqlite::OptionalExtension;
    conn.query_row(
        "SELECT id, session_id, task_id, provider, provider_event_id, event_type, source,
            occurred_at, received_at, sequence_no, summary, payload_json, raw_payload_ref
         FROM agent_events WHERE id = ?1",
        [id],
        from_row,
    )
    .optional()?
    .ok_or_else(|| crate::error::AppError::not_found("event", id))
}

/// Events of one session after `after_sequence_no`, in order (cursor pagination).
pub fn list_for_session(
    conn: &Connection,
    session_id: &str,
    after_sequence_no: i64,
    limit: u32,
) -> AppResult<Vec<AgentEvent>> {
    let mut stmt = conn.prepare(
        "SELECT id, session_id, task_id, provider, provider_event_id, event_type, source,
            occurred_at, received_at, sequence_no, summary, payload_json, raw_payload_ref
         FROM agent_events
         WHERE session_id = ?1 AND sequence_no > ?2
         ORDER BY sequence_no
         LIMIT ?3",
    )?;
    let rows = stmt.query_map(params![session_id, after_sequence_no, limit], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The provider's final report for a session, if it has been ingested: `Some(true)` for
/// `session.completed`, `Some(false)` for `session.failed`.
pub fn final_result(conn: &Connection, session_id: &str) -> AppResult<Option<bool>> {
    use rusqlite::OptionalExtension;
    let kind: Option<String> = conn
        .query_row(
            "SELECT event_type FROM agent_events
             WHERE session_id = ?1 AND event_type IN ('session.completed', 'session.failed')
             ORDER BY sequence_no DESC LIMIT 1",
            [session_id],
            |row| row.get(0),
        )
        .optional()?;
    Ok(kind.map(|k| k == "session.completed"))
}

pub fn max_sequence_no(conn: &Connection, session_id: &str) -> AppResult<i64> {
    Ok(conn.query_row(
        "SELECT COALESCE(MAX(sequence_no), 0) FROM agent_events WHERE session_id = ?1",
        [session_id],
        |row| row.get(0),
    )?)
}
