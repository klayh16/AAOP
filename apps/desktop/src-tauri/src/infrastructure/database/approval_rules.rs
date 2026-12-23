//! Approval rules and each project's automatic approval (ADR-025).

use rusqlite::{Connection, Row, params};

use crate::domain::approval_rules::{
    ApprovalRule, AutoMode, RuleKind, RuleVerdict, evaluate, pattern_problem,
};
use crate::domain::{new_id, now_utc};
use crate::error::{AppError, AppResult};

const COLUMNS: &str = "id, project_id, kind, pattern, note, created_at";

fn from_row(row: &Row<'_>) -> rusqlite::Result<ApprovalRule> {
    Ok(ApprovalRule {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        kind: row.get("kind")?,
        pattern: row.get("pattern")?,
        note: row.get("note")?,
        created_at: row.get("created_at")?,
    })
}

/// Rules for every project, then the project's own (both apply).
pub fn for_project(conn: &Connection, project_id: Option<&str>) -> AppResult<Vec<ApprovalRule>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM approval_rules
         WHERE project_id IS NULL OR project_id = ?1
         ORDER BY project_id IS NOT NULL, created_at"
    ))?;
    let rows = stmt.query_map([project_id], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Only the rules set on one scope: every project (`None`) or one project.
pub fn list(conn: &Connection, project_id: Option<&str>) -> AppResult<Vec<ApprovalRule>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM approval_rules WHERE project_id IS ?1 ORDER BY created_at"
    ))?;
    let rows = stmt.query_map([project_id], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn add(
    conn: &Connection,
    project_id: Option<&str>,
    kind: RuleKind,
    pattern: &str,
    note: Option<&str>,
) -> AppResult<ApprovalRule> {
    if let Some(problem) = pattern_problem(pattern) {
        return Err(AppError::InvalidInput(problem.into()));
    }
    let id = new_id();
    conn.execute(
        "INSERT INTO approval_rules (id, project_id, kind, pattern, note, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            id,
            project_id,
            kind,
            pattern.trim(),
            note.map(str::trim).filter(|n| !n.is_empty()),
            now_utc()
        ],
    )?;
    Ok(conn.query_row(
        &format!("SELECT {COLUMNS} FROM approval_rules WHERE id = ?1"),
        [&id],
        from_row,
    )?)
}

pub fn delete(conn: &Connection, id: &str) -> AppResult<()> {
    let n = conn.execute("DELETE FROM approval_rules WHERE id = ?1", [id])?;
    if n == 0 {
        return Err(AppError::NotFound {
            entity: "approval rule",
            id: id.to_owned(),
        });
    }
    Ok(())
}

/// A request read against the rules of its session's project and that project's mode. A session
/// outside any project gets the rules for every project and no automatic approval.
pub fn verdict(
    conn: &Connection,
    session_id: Option<&str>,
    tool_name: &str,
    input: &serde_json::Value,
) -> AppResult<RuleVerdict> {
    let (project_id, folder): (Option<String>, Option<String>) = match session_id {
        Some(id) => conn
            .query_row(
                "SELECT project_id, working_directory FROM agent_sessions WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or((None, None)),
        None => (None, None),
    };
    let rules = for_project(conn, project_id.as_deref())?;
    let mode = match &project_id {
        Some(id) => auto_mode(conn, id).unwrap_or(AutoMode::Off),
        None => AutoMode::Off,
    };
    Ok(evaluate(tool_name, input, folder.as_deref(), &rules, mode))
}

pub fn auto_mode(conn: &Connection, project_id: &str) -> AppResult<AutoMode> {
    Ok(conn.query_row(
        "SELECT approval_auto FROM projects WHERE id = ?1",
        [project_id],
        |r| r.get(0),
    )?)
}

pub fn set_auto_mode(conn: &Connection, project_id: &str, mode: AutoMode) -> AppResult<()> {
    let n = conn.execute(
        "UPDATE projects SET approval_auto = ?2, updated_at = ?3 WHERE id = ?1",
        params![project_id, mode, now_utc()],
    )?;
    if n == 0 {
        return Err(AppError::NotFound {
            entity: "project",
            id: project_id.to_owned(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::projects as project_service;
    use crate::infrastructure::database::test_support::db;

    #[test]
    fn rules_for_every_project_and_one_project_both_apply() {
        let conn = &db();
        let dir = tempfile::tempdir().expect("tmp");
        let project = project_service::add(conn, &dir.path().to_string_lossy()).expect("project");
        add(conn, None, RuleKind::Ask, "git push*", None).expect("global");
        add(
            conn,
            Some(&project.id),
            RuleKind::Allow,
            "npm run *",
            Some("checks"),
        )
        .expect("own");
        assert_eq!(
            for_project(conn, Some(&project.id)).expect("rules").len(),
            2
        );
        assert_eq!(list(conn, None).expect("global").len(), 1);
        assert_eq!(list(conn, Some(&project.id)).expect("own").len(), 1);
        assert!(add(conn, None, RuleKind::Allow, "*", None).is_err());

        assert_eq!(auto_mode(conn, &project.id).expect("mode"), AutoMode::Off);
        set_auto_mode(conn, &project.id, AutoMode::Low).expect("set");
        assert_eq!(auto_mode(conn, &project.id).expect("mode"), AutoMode::Low);
        let id = list(conn, None).expect("global")[0].id.clone();
        delete(conn, &id).expect("delete");
        assert!(delete(conn, &id).is_err());
    }
}
