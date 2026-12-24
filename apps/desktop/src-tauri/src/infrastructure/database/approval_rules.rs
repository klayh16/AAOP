//! Approval rules and each project's automatic approval (ADR-025).

use rusqlite::{Connection, Row, params};
use serde::{Deserialize, Serialize};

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

/// The project and folder of a session, when it has them.
fn session_scope(conn: &Connection, session_id: Option<&str>) -> (Option<String>, Option<String>) {
    match session_id {
        Some(id) => conn
            .query_row(
                "SELECT project_id, working_directory FROM agent_sessions WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or((None, None)),
        None => (None, None),
    }
}

/// A request read against the rules of its session's project and that project's mode. A session
/// outside any project gets the rules for every project and no automatic approval.
pub fn verdict(
    conn: &Connection,
    session_id: Option<&str>,
    tool_name: &str,
    input: &serde_json::Value,
) -> AppResult<RuleVerdict> {
    let (project_id, folder) = session_scope(conn, session_id);
    let rules = for_project(conn, project_id.as_deref())?;
    let mode = match &project_id {
        Some(id) => auto_mode(conn, id).unwrap_or(AutoMode::Off),
        None => AutoMode::Off,
    };
    Ok(evaluate(tool_name, input, folder.as_deref(), &rules, mode))
}

/// A rule the user is thinking of adding from an approval; nothing is stored.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleCandidate {
    pub kind: RuleKind,
    pub pattern: String,
    /// `true`: every project; otherwise the approval's project.
    #[serde(default)]
    pub all_projects: bool,
}

/// What a pending request would get with some more rules (TDS §14.5a).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RulePreview {
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub mode: AutoMode,
    pub verdict: RuleVerdict,
    /// The stored always-ask rules this request matches; allow rules never win over them.
    pub blocking_ask: Vec<ApprovalRule>,
}

pub fn preview(
    conn: &Connection,
    approval_id: &str,
    candidates: &[RuleCandidate],
) -> AppResult<RulePreview> {
    let approval = super::approvals::get(conn, approval_id)?;
    let (mut project_id, folder) = session_scope(conn, approval.session_id.as_deref());
    if project_id.is_none()
        && let Some(task) = &approval.task_id
    {
        project_id = conn
            .query_row("SELECT project_id FROM tasks WHERE id = ?1", [task], |r| {
                r.get(0)
            })
            .ok();
    }
    let project_name: Option<String> = match &project_id {
        Some(id) => conn
            .query_row("SELECT name FROM projects WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .ok(),
        None => None,
    };
    let stored = for_project(conn, project_id.as_deref())?;
    let mut rules = stored.clone();
    for (i, c) in candidates.iter().enumerate() {
        if let Some(problem) = pattern_problem(&c.pattern) {
            return Err(AppError::InvalidInput(format!(
                "{}: {problem}",
                c.pattern.trim()
            )));
        }
        if !c.all_projects && project_id.is_none() {
            return Err(AppError::InvalidInput(
                "this request belongs to no project; add the rule for every project".into(),
            ));
        }
        rules.push(ApprovalRule {
            id: format!("candidate-{i}"),
            project_id: if c.all_projects {
                None
            } else {
                project_id.clone()
            },
            kind: c.kind,
            pattern: c.pattern.trim().to_owned(),
            note: None,
            created_at: String::new(),
        });
    }
    let mode = match &project_id {
        Some(id) => auto_mode(conn, id).unwrap_or(AutoMode::Off),
        None => AutoMode::Off,
    };
    let input = approval
        .operation_payload
        .get("input")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let verdict = evaluate(
        approval.tool_name.as_deref().unwrap_or(""),
        &input,
        folder.as_deref(),
        &rules,
        mode,
    );
    let blocking_ask = stored
        .into_iter()
        .filter(|r| r.kind == RuleKind::Ask && verdict.matched.iter().any(|m| m.id == r.id))
        .collect();
    Ok(RulePreview {
        project_id,
        project_name,
        mode,
        verdict,
        blocking_ask,
    })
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

    #[test]
    fn preview_shows_what_more_rules_would_do_and_the_ask_rule_in_the_way() {
        use crate::infrastructure::database::approvals::{ToolPermissionRequest, upsert_request};
        use crate::infrastructure::database::sessions::{self, fixtures};
        let conn = &db();
        let dir = tempfile::tempdir().expect("tmp");
        let project = project_service::add(conn, &dir.path().to_string_lossy()).expect("project");
        set_auto_mode(conn, &project.id, AutoMode::Rules).expect("mode");
        let ask = add(conn, Some(&project.id), RuleKind::Ask, "git commit *", None).expect("ask");
        let mut new = fixtures::managed();
        new.project_id = Some(project.id.clone());
        new.working_directory = Some(project.root_path.clone());
        let session = sessions::insert(conn, &new).expect("session");
        let (approval, _) = upsert_request(
            conn,
            &ToolPermissionRequest {
                session_id: session.id,
                task_id: None,
                request_id: "toolu_p".into(),
                tool_name: "Bash".into(),
                input: serde_json::json!({
                    "command": "git add -A && git commit -q -m \"x\" && git merge feature"
                }),
                timeout_at: "2026-12-21T10:10:00.000Z".into(),
            },
        )
        .expect("approval");

        let now = preview(conn, &approval.id, &[]).expect("now");
        assert_eq!(now.project_id.as_deref(), Some(project.id.as_str()));
        assert_eq!(now.mode, AutoMode::Rules);
        assert_eq!(now.blocking_ask.len(), 1);
        assert_eq!(now.blocking_ask[0].id, ask.id);
        let suggestions: Vec<Option<&str>> = now
            .verdict
            .parts
            .iter()
            .map(|p| p.suggestion.as_deref())
            .collect();
        assert_eq!(
            suggestions,
            vec![Some("git add"), Some("git commit"), Some("git merge")]
        );

        let candidates: Vec<RuleCandidate> = ["git add", "git commit", "git merge"]
            .into_iter()
            .map(|p| RuleCandidate {
                kind: RuleKind::Allow,
                pattern: p.into(),
                all_projects: false,
            })
            .collect();
        let blocked = preview(conn, &approval.id, &candidates).expect("blocked");
        assert!(blocked.verdict.auto_allow.is_none());
        assert!(
            blocked
                .verdict
                .why_not
                .as_deref()
                .unwrap_or("")
                .contains("always-ask"),
            "{:?}",
            blocked.verdict.why_not
        );
        // Nothing was stored.
        assert_eq!(list(conn, Some(&project.id)).expect("rules").len(), 1);

        delete(conn, &ask.id).expect("remove ask");
        let after = preview(conn, &approval.id, &candidates).expect("after");
        assert!(after.blocking_ask.is_empty());
        assert!(
            after.verdict.auto_allow.is_some(),
            "{:?}",
            after.verdict.why_not
        );

        let bad = [RuleCandidate {
            kind: RuleKind::Allow,
            pattern: "*".into(),
            all_projects: true,
        }];
        assert!(preview(conn, &approval.id, &bad).is_err());
    }
}
