//! Event ingestion: events + log offsets + session projection in one transaction
//! (TDS §6.3, §8.3, ADR-015). If any part fails, nothing is written, so a tailer that
//! re-reads from the stored offsets after a crash produces neither gaps nor duplicates.

use rusqlite::{Connection, params};

use super::{sessions, to_json};
use crate::domain::entities::NewAgentEvent;
use crate::domain::session::{AgentSession, SessionStatus, check_transition};
use crate::domain::{new_id, now_utc};
use crate::error::{AppError, AppResult};

/// Byte offsets reached in the session's log files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogOffsets {
    pub stdout: i64,
    pub stderr: i64,
}

/// Changes to the session's current state. `None` leaves a field as it is.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SessionProjection {
    pub status: Option<SessionStatus>,
    pub status_reason: Option<String>,
    pub provider_session_id: Option<String>,
    pub model_name: Option<String>,
    pub process_id: Option<i64>,
    pub process_group_id: Option<i64>,
    pub process_started_at: Option<String>,
    pub exit_code: Option<i64>,
    pub usage: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct IngestBatch {
    pub events: Vec<NewAgentEvent>,
    /// New offsets; `None` for changes that do not come from the log files.
    pub offsets: Option<LogOffsets>,
    pub projection: SessionProjection,
}

#[derive(Debug, Clone, PartialEq)]
pub struct IngestOutcome {
    pub inserted: usize,
    /// Events skipped because their `dedupe_key` was already stored.
    pub duplicates: usize,
    pub session: AgentSession,
}

pub fn ingest_batch(
    conn: &mut Connection,
    session_id: &str,
    batch: &IngestBatch,
) -> AppResult<IngestOutcome> {
    let tx = conn.transaction()?;
    let session = sessions::get(&tx, session_id)?;
    let now = now_utc();

    let mut next_seq: i64 = tx.query_row(
        "SELECT COALESCE(MAX(sequence_no), 0) + 1 FROM agent_events WHERE session_id = ?1",
        [session_id],
        |row| row.get(0),
    )?;
    let mut inserted = 0;
    for event in &batch.events {
        let changed = tx.execute(
            "INSERT INTO agent_events (id, session_id, task_id, provider, provider_event_id,
                event_type, source, occurred_at, received_at, sequence_no, summary, payload_json,
                raw_payload_ref, dedupe_key)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)
             ON CONFLICT(dedupe_key) DO NOTHING",
            params![
                new_id(),
                session_id,
                event.task_id,
                event.provider,
                event.provider_event_id,
                event.event_type,
                event.source,
                event.occurred_at,
                now,
                next_seq,
                event.summary,
                to_json(&event.payload)?,
                event.raw_payload_ref,
                event.dedupe_key,
            ],
        )?;
        if changed == 1 {
            inserted += 1;
            next_seq += 1;
        }
    }

    let (stdout_offset, stderr_offset) = match batch.offsets {
        Some(offsets) => {
            if offsets.stdout < session.stdout_offset || offsets.stderr < session.stderr_offset {
                return Err(AppError::OffsetRegression {
                    session_id: session_id.to_owned(),
                });
            }
            (offsets.stdout, offsets.stderr)
        }
        None => (session.stdout_offset, session.stderr_offset),
    };

    let p = &batch.projection;
    let status = match p.status {
        Some(to) if to != session.status => {
            check_transition(session.origin, session.status, to)?;
            to
        }
        _ => session.status,
    };
    let started_at = match (&session.started_at, status) {
        (None, SessionStatus::Running) => Some(now.clone()),
        (existing, _) => existing.clone(),
    };
    let ended_at = match (&session.ended_at, status.is_terminal()) {
        (None, true) => Some(now.clone()),
        (existing, _) => existing.clone(),
    };
    let last_activity_at = if inserted > 0 {
        Some(now.clone())
    } else {
        session.last_activity_at.clone()
    };
    let usage_json = p.usage.as_ref().map(to_json).transpose()?;

    tx.execute(
        "UPDATE agent_sessions SET
            status = ?2,
            status_reason = COALESCE(?3, status_reason),
            provider_session_id = COALESCE(?4, provider_session_id),
            model_name = COALESCE(?5, model_name),
            process_id = COALESCE(?6, process_id),
            process_group_id = COALESCE(?7, process_group_id),
            process_started_at = COALESCE(?8, process_started_at),
            exit_code = COALESCE(?9, exit_code),
            usage_json = COALESCE(?10, usage_json),
            stdout_offset = ?11,
            stderr_offset = ?12,
            started_at = ?13,
            ended_at = ?14,
            last_activity_at = ?15,
            updated_at = ?16
         WHERE id = ?1",
        params![
            session_id,
            status,
            p.status_reason,
            p.provider_session_id,
            p.model_name,
            p.process_id,
            p.process_group_id,
            p.process_started_at,
            p.exit_code,
            usage_json,
            stdout_offset,
            stderr_offset,
            started_at,
            ended_at,
            last_activity_at,
            now,
        ],
    )?;
    let session = sessions::get(&tx, session_id)?;
    tx.commit()?;
    Ok(IngestOutcome {
        inserted,
        duplicates: batch.events.len() - inserted,
        session,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::entities::EventSource;
    use crate::domain::session::Provider;
    use crate::infrastructure::database::events::list_for_session;
    use crate::infrastructure::database::sessions::fixtures;
    use crate::infrastructure::database::test_support::db;

    fn event(key: &str) -> NewAgentEvent {
        NewAgentEvent {
            task_id: None,
            provider: Provider::ClaudeCode,
            provider_event_id: None,
            event_type: "assistant.message".into(),
            source: EventSource::Stdout,
            occurred_at: None,
            summary: format!("event {key}"),
            payload: serde_json::json!({ "key": key }),
            raw_payload_ref: None,
            dedupe_key: Some(format!("stdout:{key}")),
        }
    }

    fn batch(keys: &[&str], stdout: i64, status: Option<SessionStatus>) -> IngestBatch {
        IngestBatch {
            events: keys.iter().map(|k| event(k)).collect(),
            offsets: Some(LogOffsets { stdout, stderr: 0 }),
            projection: SessionProjection {
                status,
                ..Default::default()
            },
        }
    }

    fn event_count(conn: &Connection) -> i64 {
        conn.query_row("SELECT COUNT(*) FROM agent_events", [], |r| r.get(0))
            .expect("count")
    }

    #[test]
    fn events_offsets_and_projection_commit_together() {
        let mut conn = db();
        let session = sessions::insert(&conn, &fixtures::managed()).expect("session");
        let out = ingest_batch(
            &mut conn,
            &session.id,
            &batch(&["a", "b"], 120, Some(SessionStatus::Running)),
        )
        .expect("ingest");
        assert_eq!(out.inserted, 2);
        assert_eq!(out.session.status, SessionStatus::Running);
        assert_eq!(out.session.stdout_offset, 120);
        assert!(out.session.started_at.is_some());
        assert!(out.session.last_activity_at.is_some());

        let events = list_for_session(&conn, &session.id, 0, 100).expect("events");
        let seqs: Vec<_> = events.iter().map(|e| e.sequence_no).collect();
        assert_eq!(seqs, [Some(1), Some(2)]);
    }

    #[test]
    fn re_reading_the_same_range_adds_nothing() {
        let mut conn = db();
        let session = sessions::insert(&conn, &fixtures::managed()).expect("session");
        ingest_batch(&mut conn, &session.id, &batch(&["a", "b"], 120, None)).expect("first");
        let out =
            ingest_batch(&mut conn, &session.id, &batch(&["b", "c"], 180, None)).expect("second");
        assert_eq!((out.inserted, out.duplicates), (1, 1));
        let events = list_for_session(&conn, &session.id, 0, 100).expect("events");
        assert_eq!(events.len(), 3);
        assert_eq!(events[2].sequence_no, Some(3), "no gap after a duplicate");
    }

    #[test]
    fn invalid_transition_rolls_back_events_and_offsets() {
        let mut conn = db();
        let session = sessions::insert(&conn, &fixtures::managed()).expect("session");
        // starting -> interrupted is not an edge.
        let err = ingest_batch(
            &mut conn,
            &session.id,
            &batch(&["a"], 50, Some(SessionStatus::Interrupted)),
        )
        .expect_err("invalid transition");
        assert_eq!(err.code(), "invalid_transition");
        assert_eq!(event_count(&conn), 0);
        assert_eq!(sessions::get(&conn, &session.id).expect("get"), session);
    }

    #[test]
    fn offset_regression_rolls_back() {
        let mut conn = db();
        let session = sessions::insert(&conn, &fixtures::managed()).expect("session");
        ingest_batch(&mut conn, &session.id, &batch(&["a"], 100, None)).expect("first");
        let err =
            ingest_batch(&mut conn, &session.id, &batch(&["b"], 40, None)).expect_err("regress");
        assert_eq!(err.code(), "offset_regression");
        assert_eq!(event_count(&conn), 1);
        assert_eq!(
            sessions::get(&conn, &session.id)
                .expect("get")
                .stdout_offset,
            100
        );
    }

    #[test]
    fn agent_events_are_append_only() {
        let mut conn = db();
        let session = sessions::insert(&conn, &fixtures::managed()).expect("session");
        ingest_batch(&mut conn, &session.id, &batch(&["a"], 10, None)).expect("ingest");
        let update = conn.execute("UPDATE agent_events SET summary = 'changed'", []);
        assert!(
            update
                .expect_err("update")
                .to_string()
                .contains("append-only")
        );
        let delete = conn.execute("DELETE FROM agent_events", []);
        assert!(
            delete
                .expect_err("delete")
                .to_string()
                .contains("append-only")
        );
        // Deleting the session would null out event rows, so it is refused too.
        let drop_session = conn.execute("DELETE FROM agent_sessions WHERE id = ?1", [&session.id]);
        assert!(drop_session.is_err());
        assert_eq!(event_count(&conn), 1);
    }

    #[test]
    fn terminal_status_sets_ended_at() {
        let mut conn = db();
        let session = sessions::insert(&conn, &fixtures::managed()).expect("session");
        ingest_batch(
            &mut conn,
            &session.id,
            &batch(&["a"], 10, Some(SessionStatus::Running)),
        )
        .expect("running");
        let mut done = batch(&["b"], 20, Some(SessionStatus::Completed));
        done.projection.exit_code = Some(0);
        let out = ingest_batch(&mut conn, &session.id, &done).expect("completed");
        assert_eq!(out.session.exit_code, Some(0));
        assert!(out.session.ended_at.is_some());
    }
}
