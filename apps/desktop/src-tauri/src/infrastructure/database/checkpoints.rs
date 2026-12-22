//! Checkpoint repository (TDS §5.12). Versions are append-only; a write names the version it
//! was based on and fails with `Conflict` if another write came first.

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{json_column, to_json};
use crate::domain::entities::{Checkpoint, CheckpointEntry};
use crate::domain::task::TaskPhase;
use crate::domain::{new_id, now_utc};
use crate::error::{AppError, AppResult};

/// The content of a new version.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CheckpointContent {
    pub confirmed: Vec<CheckpointEntry>,
    pub rejected_hypotheses: Vec<CheckpointEntry>,
    pub next_steps: Vec<CheckpointEntry>,
    pub unverified: Vec<CheckpointEntry>,
    pub artifact_refs: Vec<String>,
}

const COLUMNS: &str = "id, task_id, version, phase, confirmed_json, rejected_hypotheses_json,
    next_steps_json, unverified_json, artifact_refs_json, contract_version, created_at";

fn from_row(row: &Row<'_>) -> rusqlite::Result<Checkpoint> {
    Ok(Checkpoint {
        id: row.get("id")?,
        task_id: row.get("task_id")?,
        version: row.get("version")?,
        phase: row.get("phase")?,
        confirmed: json_column(row, "confirmed_json")?,
        rejected_hypotheses: json_column(row, "rejected_hypotheses_json")?,
        next_steps: json_column(row, "next_steps_json")?,
        unverified: json_column(row, "unverified_json")?,
        artifact_refs: json_column(row, "artifact_refs_json")?,
        contract_version: row.get("contract_version")?,
        created_at: row.get("created_at")?,
    })
}

pub fn latest(conn: &Connection, task_id: &str) -> AppResult<Option<Checkpoint>> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM checkpoints WHERE task_id = ?1 ORDER BY version DESC LIMIT 1"
            ),
            [task_id],
            from_row,
        )
        .optional()?)
}

/// Newest first.
pub fn list(conn: &Connection, task_id: &str) -> AppResult<Vec<Checkpoint>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM checkpoints WHERE task_id = ?1 ORDER BY version DESC"
    ))?;
    let rows = stmt.query_map([task_id], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Writes version `expected_version + 1`. `expected_version` is 0 for the first checkpoint.
pub fn insert(
    conn: &mut Connection,
    task_id: &str,
    expected_version: i64,
    phase: TaskPhase,
    contract_version: i64,
    content: &CheckpointContent,
) -> AppResult<Checkpoint> {
    let tx = conn.transaction()?;
    let current: i64 = tx.query_row(
        "SELECT COALESCE(MAX(version), 0) FROM checkpoints WHERE task_id = ?1",
        [task_id],
        |r| r.get(0),
    )?;
    if current != expected_version {
        return Err(AppError::Conflict(format!(
            "The checkpoint changed (now version {current}); reload it and try again."
        )));
    }
    let id = new_id();
    tx.execute(
        "INSERT INTO checkpoints (id, task_id, version, phase, confirmed_json,
            rejected_hypotheses_json, next_steps_json, unverified_json, artifact_refs_json,
            contract_version, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![
            id,
            task_id,
            current + 1,
            phase,
            to_json(&content.confirmed)?,
            to_json(&content.rejected_hypotheses)?,
            to_json(&content.next_steps)?,
            to_json(&content.unverified)?,
            to_json(&content.artifact_refs)?,
            contract_version,
            now_utc(),
        ],
    )?;
    let saved = tx.query_row(
        &format!("SELECT {COLUMNS} FROM checkpoints WHERE id = ?1"),
        [&id],
        from_row,
    )?;
    tx.commit()?;
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::entities::CheckpointSource;
    use crate::infrastructure::database::test_support::{db, new_task};

    fn entry(text: &str) -> CheckpointEntry {
        CheckpointEntry {
            text: text.into(),
            source: CheckpointSource::App,
        }
    }

    #[test]
    fn versions_append_and_a_stale_write_conflicts() {
        let mut conn = db();
        let task = crate::infrastructure::database::tasks::insert(&mut conn, &new_task("t", "o"))
            .expect("task");
        assert!(latest(&conn, &task.id).expect("latest").is_none());
        let content = CheckpointContent {
            confirmed: vec![entry("a")],
            ..Default::default()
        };
        let v1 = insert(&mut conn, &task.id, 0, TaskPhase::Unknown, 1, &content).expect("v1");
        assert_eq!(v1.version, 1);
        let v2 = insert(&mut conn, &task.id, 1, TaskPhase::Unknown, 1, &content).expect("v2");
        assert_eq!(v2.version, 2);
        // A writer still based on version 1 loses.
        let stale = insert(&mut conn, &task.id, 1, TaskPhase::Unknown, 1, &content);
        assert!(matches!(stale, Err(AppError::Conflict(_))));
        assert_eq!(list(&conn, &task.id).expect("list").len(), 2);
        assert_eq!(
            latest(&conn, &task.id)
                .expect("latest")
                .expect("some")
                .confirmed[0]
                .text,
            "a"
        );
    }
}
