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

/// Which events a timeline page shows (the session screen's filter).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventFilter {
    /// Everything except hook events, which repeat a managed session's own stream.
    All,
    /// Everything, hooks included (observed sessions only have hooks).
    AllWithHooks,
    Tools,
    Messages,
    App,
    Hooks,
}

impl EventFilter {
    fn sql(self) -> &'static str {
        match self {
            EventFilter::All => "source != 'hook'",
            EventFilter::AllWithHooks => "1 = 1",
            EventFilter::Tools => "event_type LIKE 'tool.%'",
            EventFilter::Messages => "event_type LIKE 'assistant.%'",
            EventFilter::App => "source IN ('app', 'recovery')",
            EventFilter::Hooks => "source = 'hook'",
        }
    }
}

/// One page of a session's events, newest first, and how many match the filter.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventPage {
    pub events: Vec<AgentEvent>,
    pub total: i64,
}

pub fn page_for_session(
    conn: &Connection,
    session_id: &str,
    filter: EventFilter,
    offset: u32,
    limit: u32,
) -> AppResult<EventPage> {
    let condition = filter.sql();
    let total: i64 = conn.query_row(
        &format!("SELECT COUNT(*) FROM agent_events WHERE session_id = ?1 AND {condition}"),
        [session_id],
        |r| r.get(0),
    )?;
    let mut stmt = conn.prepare(&format!(
        "SELECT id, session_id, task_id, provider, provider_event_id, event_type, source,
            occurred_at, received_at, sequence_no, summary, payload_json, raw_payload_ref
         FROM agent_events
         WHERE session_id = ?1 AND {condition}
         ORDER BY occurred_at DESC, sequence_no DESC
         LIMIT ?2 OFFSET ?3"
    ))?;
    let rows = stmt.query_map(params![session_id, limit, offset], from_row)?;
    Ok(EventPage {
        events: rows.collect::<Result<_, _>>()?,
        total,
    })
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

#[cfg(test)]
mod page_tests {
    use super::*;
    use crate::infrastructure::database::{open_in_memory, sessions};

    #[test]
    fn pages_are_newest_first_filtered_and_counted() {
        let conn = open_in_memory().expect("db");
        let session = sessions::insert(&conn, &sessions::fixtures::managed()).expect("session");
        let kinds = [
            ("session.started", "app"),
            ("tool.started", "stdout"),
            ("tool.completed", "stdout"),
            ("assistant.message", "stdout"),
            ("tool.started", "hook"),
        ];
        for i in 0..10 {
            let (event_type, source) = kinds[i % kinds.len()];
            conn.execute(
                "INSERT INTO agent_events (id, session_id, provider, event_type, source,
                    occurred_at, received_at, sequence_no, summary, payload_json)
                 VALUES (?1, ?2, 'claude_code', ?3, ?4, ?5, ?5, ?6, ?7, '{}')",
                params![
                    format!("e{i}"),
                    session.id,
                    event_type,
                    source,
                    format!("2026-12-23T10:00:{i:02}.000Z"),
                    i as i64 + 1,
                    format!("event {i}")
                ],
            )
            .expect("event");
        }
        let all = page_for_session(&conn, &session.id, EventFilter::All, 0, 3).expect("page");
        assert_eq!(all.total, 8, "hook events are left out of All");
        let summaries: Vec<&str> = all.events.iter().map(|e| e.summary.as_str()).collect();
        assert_eq!(summaries, ["event 8", "event 7", "event 6"], "newest first");
        let next = page_for_session(&conn, &session.id, EventFilter::All, 3, 3).expect("page");
        assert_eq!(next.events[0].summary, "event 5");
        assert_eq!(
            page_for_session(&conn, &session.id, EventFilter::AllWithHooks, 0, 50)
                .expect("p")
                .total,
            10
        );
        assert_eq!(
            page_for_session(&conn, &session.id, EventFilter::Tools, 0, 50)
                .expect("p")
                .total,
            6
        );
        assert_eq!(
            page_for_session(&conn, &session.id, EventFilter::Messages, 0, 50)
                .expect("p")
                .total,
            2
        );
        assert_eq!(
            page_for_session(&conn, &session.id, EventFilter::App, 0, 50)
                .expect("p")
                .total,
            2
        );
        assert_eq!(
            page_for_session(&conn, &session.id, EventFilter::Hooks, 0, 50)
                .expect("p")
                .total,
            2
        );
    }
}
