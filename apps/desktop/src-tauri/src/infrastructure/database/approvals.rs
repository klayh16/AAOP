//! Approval repository (TDS §5.11). Provider tool-permission requests are keyed by the provider's
//! `tool_use_id`, so a request re-sent after a reconnect never creates a second row.

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::Deserialize;

use super::{json_column, to_json};
use crate::domain::entities::{
    Approval, ApprovalScope, ApprovalStatus, DecisionSource, OperationType, RiskLevel,
};
use crate::domain::{new_id, now_utc};
use crate::error::{AppError, AppResult};

const COLUMNS: &str = "id, task_id, session_id, request_id, tool_name, scope, operation_type,
    operation_payload_json, artifact_fingerprint, evidence_refs_json, risk_level, status,
    requested_at, timeout_at, decided_at, decision_source, decision_note";

fn from_row(row: &Row<'_>) -> rusqlite::Result<Approval> {
    Ok(Approval {
        id: row.get("id")?,
        task_id: row.get("task_id")?,
        session_id: row.get("session_id")?,
        tool_name: row.get("tool_name")?,
        scope: row.get("scope")?,
        request_id: row.get("request_id")?,
        operation_type: row.get("operation_type")?,
        operation_payload: json_column(row, "operation_payload_json")?,
        artifact_fingerprint: row.get("artifact_fingerprint")?,
        evidence_refs: json_column(row, "evidence_refs_json")?,
        risk_level: row.get("risk_level")?,
        status: row.get("status")?,
        requested_at: row.get("requested_at")?,
        timeout_at: row.get("timeout_at")?,
        decided_at: row.get("decided_at")?,
        decision_source: row.get("decision_source")?,
        decision_note: row.get("decision_note")?,
    })
}

/// A tool-permission request as the bridge received it.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolPermissionRequest {
    pub session_id: String,
    pub task_id: Option<String>,
    pub request_id: String,
    pub tool_name: String,
    pub input: serde_json::Value,
    pub timeout_at: String,
}

/// Coarse risk for ordering and emphasis only; every request still needs a decision. Read from
/// the commands themselves and the user's always-ask rules (`domain::approval_rules`).
fn risk_of(conn: &Connection, req: &ToolPermissionRequest) -> AppResult<RiskLevel> {
    Ok(
        super::approval_rules::verdict(conn, Some(&req.session_id), &req.tool_name, &req.input)?
            .analysis
            .level,
    )
}

/// Inserts the request unless its `request_id` is known. Returns the row and whether it is new.
pub fn upsert_request(
    conn: &Connection,
    req: &ToolPermissionRequest,
) -> AppResult<(Approval, bool)> {
    let payload = serde_json::json!({ "tool_name": req.tool_name, "input": req.input });
    let inserted = conn.execute(
        "INSERT INTO approvals (id, task_id, session_id, request_id, tool_name, scope,
            operation_type, operation_payload_json, risk_level, status, requested_at, timeout_at)
         VALUES (?1, ?2, ?3, ?4, ?5, 'once', ?6, ?7, ?8, 'pending', ?9, ?10)
         ON CONFLICT(request_id) DO NOTHING",
        params![
            new_id(),
            req.task_id,
            req.session_id,
            req.request_id,
            req.tool_name,
            OperationType::ProviderToolPermission,
            to_json(&payload)?,
            risk_of(conn, req)?,
            now_utc(),
            req.timeout_at,
        ],
    )?;
    let approval = get_by_request_id(conn, &req.request_id)?
        .ok_or_else(|| AppError::Internal("approval vanished after insert".into()))?;
    Ok((approval, inserted == 1))
}

/// Records a decision AAOP made without asking (session-scoped allow, or a denial that happened
/// while AAOP was closed). Idempotent by `request_id`.
pub fn insert_decided(
    conn: &Connection,
    req: &ToolPermissionRequest,
    status: ApprovalStatus,
    source: DecisionSource,
    note: &str,
) -> AppResult<Approval> {
    let now = now_utc();
    let payload = serde_json::json!({ "tool_name": req.tool_name, "input": req.input });
    conn.execute(
        "INSERT INTO approvals (id, task_id, session_id, request_id, tool_name, scope,
            operation_type, operation_payload_json, risk_level, status, requested_at, timeout_at,
            decided_at, decision_source, decision_note)
         VALUES (?1, ?2, ?3, ?4, ?5, 'once', ?6, ?7, ?8, ?9, ?10, ?11, ?10, ?12, ?13)
         ON CONFLICT(request_id) DO NOTHING",
        params![
            new_id(),
            req.task_id,
            req.session_id,
            req.request_id,
            req.tool_name,
            OperationType::ProviderToolPermission,
            to_json(&payload)?,
            risk_of(conn, req)?,
            status,
            now,
            req.timeout_at,
            source,
            note,
        ],
    )?;
    get_by_request_id(conn, &req.request_id)?
        .ok_or_else(|| AppError::Internal("approval vanished after insert".into()))
}

pub fn get(conn: &Connection, id: &str) -> AppResult<Approval> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM approvals WHERE id = ?1"),
        [id],
        from_row,
    )
    .optional()?
    .ok_or_else(|| AppError::not_found("approval", id))
}

pub fn get_by_request_id(conn: &Connection, request_id: &str) -> AppResult<Option<Approval>> {
    Ok(conn
        .query_row(
            &format!("SELECT {COLUMNS} FROM approvals WHERE request_id = ?1"),
            [request_id],
            from_row,
        )
        .optional()?)
}

/// Applies a decision to a pending approval. Fails when it was already decided, so a late click
/// never overwrites a timeout or another decision.
pub fn decide(
    conn: &Connection,
    id: &str,
    status: ApprovalStatus,
    source: DecisionSource,
    note: Option<&str>,
    scope: ApprovalScope,
) -> AppResult<Approval> {
    let changed = conn.execute(
        "UPDATE approvals SET status = ?2, decision_source = ?3, decision_note = ?4, scope = ?5,
            decided_at = ?6
         WHERE id = ?1 AND status = 'pending'",
        params![id, status, source, note, scope, now_utc()],
    )?;
    if changed == 0 {
        let current = get(conn, id)?;
        return Err(AppError::InvalidInput(format!(
            "this request is already {}",
            current.status
        )));
    }
    get(conn, id)
}

/// True when the user allowed this tool for the rest of the session.
pub fn session_allows(conn: &Connection, session_id: &str, tool_name: &str) -> AppResult<bool> {
    Ok(conn
        .query_row(
            "SELECT 1 FROM approvals WHERE session_id = ?1 AND tool_name = ?2
               AND status = 'approved' AND scope = 'session' LIMIT 1",
            params![session_id, tool_name],
            |_| Ok(()),
        )
        .optional()?
        .is_some())
}

pub fn pending_count(conn: &Connection, session_id: &str) -> AppResult<i64> {
    Ok(conn.query_row(
        "SELECT COUNT(*) FROM approvals WHERE session_id = ?1 AND status = 'pending'",
        [session_id],
        |r| r.get(0),
    )?)
}

/// Pending approvals whose deadline falls between `now` and `until`.
pub fn due_soon(conn: &Connection, now: &str, until: &str) -> AppResult<Vec<Approval>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM approvals
         WHERE status = 'pending' AND timeout_at IS NOT NULL
           AND timeout_at > ?1 AND timeout_at <= ?2"
    ))?;
    let rows = stmt.query_map([now, until], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Pending approvals whose deadline has passed.
pub fn due(conn: &Connection, now: &str) -> AppResult<Vec<Approval>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM approvals
         WHERE status = 'pending' AND timeout_at IS NOT NULL AND timeout_at <= ?1"
    ))?;
    let rows = stmt.query_map([now], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn pending_for_session(conn: &Connection, session_id: &str) -> AppResult<Vec<Approval>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM approvals WHERE session_id = ?1 AND status = 'pending'"
    ))?;
    let rows = stmt.query_map([session_id], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ApprovalFilter {
    pub statuses: Vec<ApprovalStatus>,
    pub session_id: Option<String>,
    pub task_id: Option<String>,
    /// Only approvals requested at or after this time.
    pub since: Option<String>,
    /// Only these decision sources (`auto` for the Approvals screen's Auto tab); empty: any.
    #[serde(default)]
    pub decision_sources: Vec<DecisionSource>,
}

/// Pending first (oldest first, so the one closest to its deadline leads), then the rest newest
/// first.
pub fn list(conn: &Connection, filter: &ApprovalFilter, limit: u32) -> AppResult<Vec<Approval>> {
    let statuses: Vec<&str> = filter.statuses.iter().map(|s| s.as_str()).collect();
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM approvals
         WHERE (?1 = '[]' OR status IN (SELECT value FROM json_each(?1)))
           AND (?2 IS NULL OR session_id = ?2)
           AND (?3 IS NULL OR task_id = ?3)
           AND (?4 IS NULL OR requested_at >= ?4)
         ORDER BY status = 'pending' DESC,
                  CASE WHEN status = 'pending' THEN requested_at END ASC,
                  requested_at DESC
         LIMIT ?5"
    ))?;
    let rows = stmt.query_map(
        params![
            to_json(&statuses)?,
            filter.session_id,
            filter.task_id,
            filter.since,
            limit
        ],
        from_row,
    )?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// One page of `list` and how many match the filter in all.
pub fn page(
    conn: &Connection,
    filter: &ApprovalFilter,
    offset: u32,
    limit: u32,
) -> AppResult<(Vec<Approval>, i64)> {
    let statuses = to_json(
        &filter
            .statuses
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>(),
    )?;
    const WHERE: &str = "WHERE (?1 = '[]' OR status IN (SELECT value FROM json_each(?1)))
           AND (?2 IS NULL OR session_id = ?2)
           AND (?3 IS NULL OR task_id = ?3)
           AND (?4 IS NULL OR requested_at >= ?4)
           AND (?7 = '[]' OR decision_source IN (SELECT value FROM json_each(?7)))";
    let sources = to_json(
        &filter
            .decision_sources
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>(),
    )?;
    let total: i64 = conn.query_row(
        &format!("SELECT COUNT(*) FROM approvals {WHERE}"),
        params![
            statuses,
            filter.session_id,
            filter.task_id,
            filter.since,
            0,
            0,
            sources
        ],
        |r| r.get(0),
    )?;
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM approvals {WHERE}
         ORDER BY status = 'pending' DESC,
                  CASE WHEN status = 'pending' THEN requested_at END ASC,
                  requested_at DESC
         LIMIT ?5 OFFSET ?6"
    ))?;
    let rows = stmt.query_map(
        params![
            statuses,
            filter.session_id,
            filter.task_id,
            filter.since,
            limit,
            offset,
            sources
        ],
        from_row,
    )?;
    Ok((rows.collect::<Result<_, _>>()?, total))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::database::sessions::{self, fixtures};
    use crate::infrastructure::database::test_support::db;

    fn request(conn: &Connection, request_id: &str) -> ToolPermissionRequest {
        let session = sessions::insert(conn, &fixtures::managed()).expect("session");
        ToolPermissionRequest {
            session_id: session.id,
            task_id: None,
            request_id: request_id.into(),
            tool_name: "Bash".into(),
            input: serde_json::json!({ "command": "git push origin main" }),
            timeout_at: "2026-12-21T10:10:00.000Z".into(),
        }
    }

    #[test]
    fn upsert_is_idempotent_by_request_id() {
        let conn = db();
        let req = request(&conn, "toolu_1");
        let (first, created) = upsert_request(&conn, &req).expect("first");
        assert!(created);
        assert_eq!(first.status, ApprovalStatus::Pending);
        assert_eq!(first.risk_level, RiskLevel::High);
        assert_eq!(
            first.operation_payload["input"]["command"],
            "git push origin main"
        );
        let (again, created) = upsert_request(&conn, &req).expect("again");
        assert!(!created);
        assert_eq!(again.id, first.id);
        assert_eq!(
            list(&conn, &ApprovalFilter::default(), 10)
                .expect("list")
                .len(),
            1
        );
    }

    #[test]
    fn a_decision_is_final() {
        let conn = db();
        let req = request(&conn, "toolu_2");
        let (a, _) = upsert_request(&conn, &req).expect("insert");
        let decided = decide(
            &conn,
            &a.id,
            ApprovalStatus::Approved,
            DecisionSource::User,
            None,
            ApprovalScope::Session,
        )
        .expect("decide");
        assert_eq!(decided.scope, ApprovalScope::Session);
        assert!(decided.decided_at.is_some());
        assert!(session_allows(&conn, &req.session_id, "Bash").expect("allows"));
        assert!(!session_allows(&conn, &req.session_id, "Write").expect("other tool"));
        let late = decide(
            &conn,
            &a.id,
            ApprovalStatus::Rejected,
            DecisionSource::User,
            None,
            ApprovalScope::Once,
        );
        assert_eq!(late.expect_err("already decided").code(), "invalid_input");
    }

    #[test]
    fn due_finds_only_expired_pending_requests() {
        let conn = db();
        let req = request(&conn, "toolu_3");
        upsert_request(&conn, &req).expect("insert");
        assert!(
            due(&conn, "2026-12-21T10:09:59.999Z")
                .expect("due")
                .is_empty()
        );
        assert_eq!(
            due(&conn, "2026-12-21T10:10:00.000Z").expect("due").len(),
            1
        );
        assert_eq!(pending_count(&conn, &req.session_id).expect("count"), 1);
    }

    #[test]
    fn pages_count_everything_that_matches() {
        let conn = &db();
        {
            for n in 0..5 {
                upsert_request(conn, &request(conn, &format!("req-{n}"))).expect("insert");
            }
            let filter = ApprovalFilter::default();
            let (first, total) = page(conn, &filter, 0, 2).expect("page");
            assert_eq!((first.len(), total), (2, 5));
            let (last, _) = page(conn, &filter, 4, 2).expect("page");
            assert_eq!(last.len(), 1);
            let none = ApprovalFilter {
                statuses: vec![ApprovalStatus::Approved],
                ..ApprovalFilter::default()
            };
            assert_eq!(page(conn, &none, 0, 2).expect("page").1, 0);
        }
    }
}
