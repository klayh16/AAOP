//! Tool-permission approvals (TDS §7.5.1, §5.11). Receives requests from the permission helper,
//! records them, waits for the user and delivers the decision. Every decision is committed to the
//! database before it is sent to the helper.

use std::collections::HashMap;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::Connection;
use serde_json::{Value, json};

use crate::application::sessions::EventSink;
use crate::domain::entities::{
    AgentEvent, Approval, ApprovalScope, ApprovalStatus, DecisionSource, EventSource, NewAgentEvent,
};
use crate::domain::now_utc;
use crate::domain::session::{SessionOrigin, SessionStatus};
use crate::domain::task::{Actor, Task, TaskStatus};
use crate::error::{AppError, AppResult};
use crate::infrastructure::database::approvals::{self, ToolPermissionRequest};
use crate::infrastructure::database::ingest::{IngestBatch, SessionProjection, ingest_batch};
use crate::infrastructure::database::tasks::{self, TransitionRequest};
use crate::infrastructure::database::{Db, sessions};
use crate::infrastructure::ipc::{Behavior, Decision, PermissionHandler, PermissionRequest};
use crate::providers::claude_code::permission_mcp::{TIMEOUT_MESSAGE, UNAVAILABLE_MESSAGE};

pub struct ApprovalService {
    db: Db,
    sink: Arc<dyn EventSink>,
    /// Helper connections waiting for a decision, by request id.
    waiters: Mutex<HashMap<String, Vec<Sender<Decision>>>>,
    /// Requests already reminded about, so each gets one reminder.
    reminded: Mutex<std::collections::HashSet<String>>,
}

/// How long before the deadline a waiting request is brought up again.
pub const REMIND_BEFORE: std::time::Duration = std::time::Duration::from_secs(120);

/// What the user chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UserChoice {
    Allow,
    Deny,
}

impl ApprovalService {
    pub fn new(db: Db, sink: Arc<dyn EventSink>) -> Arc<Self> {
        Arc::new(Self {
            db,
            sink,
            waiters: Mutex::new(HashMap::new()),
            reminded: Mutex::new(std::collections::HashSet::new()),
        })
    }

    /// Reminds once about each request that will be denied within `REMIND_BEFORE`. Returns
    /// how many reminders went out. Requests with a deadline shorter than that get none: their
    /// first notification is recent enough.
    pub fn remind_due(&self) -> AppResult<usize> {
        let now = chrono::Utc::now();
        let until = now + chrono::Duration::from_std(REMIND_BEFORE).unwrap_or_default();
        let fmt = |t: chrono::DateTime<chrono::Utc>| {
            t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
        };
        let soon = self
            .db
            .with(|conn| approvals::due_soon(conn, &fmt(now), &fmt(until)))?;
        let mut reminded = self
            .reminded
            .lock()
            .map_err(|e| crate::error::AppError::Internal(e.to_string()))?;
        let mut sent = 0;
        for approval in soon {
            let long_enough = chrono::DateTime::parse_from_rfc3339(&approval.requested_at)
                .ok()
                .zip(
                    approval
                        .timeout_at
                        .as_deref()
                        .and_then(|t| chrono::DateTime::parse_from_rfc3339(t).ok()),
                )
                .is_some_and(|(asked, deadline)| {
                    (deadline - asked).to_std().unwrap_or_default() > REMIND_BEFORE * 2
                });
            if long_enough && reminded.insert(approval.id.clone()) {
                self.sink.approval_reminder(&approval);
                sent += 1;
            }
        }
        Ok(sent)
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

    /// Records the user's decision, resumes the session, then tells the waiting helper.
    pub fn decide(
        &self,
        approval_id: &str,
        choice: UserChoice,
        scope: ApprovalScope,
        message: Option<&str>,
    ) -> AppResult<Approval> {
        let message = message.map(str::trim).filter(|m| !m.is_empty());
        let (status, scope) = match choice {
            UserChoice::Allow => (ApprovalStatus::Approved, scope),
            // A denial never applies beyond this call.
            UserChoice::Deny => (ApprovalStatus::Rejected, ApprovalScope::Once),
        };
        let (approval, task) = self.db.with(|conn| {
            let approval = approvals::decide(
                conn,
                approval_id,
                status,
                DecisionSource::User,
                message,
                scope,
            )?;
            let task = resume(conn, &approval, "approval.decided")?;
            Ok((approval, task))
        })?;
        self.after_change(&approval, task, false);
        self.deliver(&approval);
        Ok(approval)
    }

    /// Marks pending approvals past their deadline as expired (the helper has already denied
    /// them) and resumes their sessions. Returns how many expired.
    pub fn expire_due(&self) -> AppResult<usize> {
        let expired = self.db.with(|conn| {
            let mut out = Vec::new();
            for due in approvals::due(conn, &now_utc())? {
                let Ok(approval) = approvals::decide(
                    conn,
                    &due.id,
                    ApprovalStatus::Expired,
                    DecisionSource::Timeout,
                    Some("No decision before the timeout; the agent was told and continued."),
                    ApprovalScope::Once,
                ) else {
                    continue; // decided meanwhile
                };
                let task = resume(conn, &approval, "approval.expired")?;
                out.push((approval, task));
            }
            Ok(out)
        })?;
        let count = expired.len();
        for (approval, task) in expired {
            self.after_change(&approval, task, false);
            self.deliver(&approval);
        }
        Ok(count)
    }

    fn after_change(&self, approval: &Approval, task: Option<Task>, new_request: bool) {
        self.sink.approval_updated(approval, new_request);
        if let Some(session_id) = &approval.session_id
            && let Ok(session) = self.db.with(|conn| sessions::get(conn, session_id))
        {
            self.sink.session_updated(&session);
        }
        if let Some(task) = task {
            self.sink.task_updated(&task);
        }
    }

    fn deliver(&self, approval: &Approval) {
        let Some(request_id) = &approval.request_id else {
            return;
        };
        let waiters = self
            .waiters
            .lock()
            .map(|mut w| w.remove(request_id).unwrap_or_default())
            .unwrap_or_default();
        let decision = decision_of(approval, request_id);
        for waiter in waiters {
            let _ = waiter.send(decision.clone());
        }
    }

    fn handle_request(&self, request: PermissionRequest) -> AppResult<Decision> {
        let deadline = chrono::DateTime::parse_from_rfc3339(&request.timeout_at)
            .map_err(|_| AppError::InvalidInput("bad timeout".into()))?
            .with_timezone(&chrono::Utc);
        let left = (deadline - chrono::Utc::now())
            .to_std()
            .unwrap_or(Duration::ZERO);
        if left.is_zero() {
            return Ok(Decision::deny(&request.request_id, TIMEOUT_MESSAGE));
        }

        // Only sessions AAOP launched and that are still live may ask.
        let session = self
            .db
            .with(|conn| sessions::get(conn, &request.session_id));
        let Ok(session) = session else {
            return Ok(Decision::deny(
                &request.request_id,
                "Denied by AAOP: unknown session.",
            ));
        };
        if session.origin != SessionOrigin::Managed
            || !matches!(
                session.status,
                SessionStatus::Running | SessionStatus::WaitingForApproval
            )
        {
            return Ok(Decision::deny(
                &request.request_id,
                format!("Denied by AAOP: the session is {}.", session.status),
            ));
        }

        let record = ToolPermissionRequest {
            session_id: request.session_id.clone(),
            task_id: None,
            request_id: request.request_id.clone(),
            tool_name: request.tool_name.clone(),
            input: request.input.clone(),
            timeout_at: request.timeout_at.clone(),
        };
        let (rx, approval, task, created) = {
            // Register before looking, so a decision made in between is not missed.
            let (tx, rx) = mpsc::channel();
            if let Ok(mut w) = self.waiters.lock() {
                w.entry(request.request_id.clone()).or_default().push(tx);
            }
            let outcome = self.db.with(|conn| {
                let task_id = sessions::primary_task_id(conn, &request.session_id)?;
                let record = ToolPermissionRequest { task_id, ..record };
                if approvals::session_allows(conn, &record.session_id, &record.tool_name)? {
                    let approval = approvals::insert_decided(
                        conn,
                        &record,
                        ApprovalStatus::Approved,
                        DecisionSource::Policy,
                        "Allowed for this session earlier.",
                    )?;
                    return Ok((approval, None, false));
                }
                // The project's automatic approval (ADR-025): allow-listed and fully understood
                // requests only; high risk always reaches the user.
                let verdict = crate::infrastructure::database::approval_rules::verdict(
                    conn,
                    Some(&record.session_id),
                    &record.tool_name,
                    &record.input,
                )?;
                if let Some(reason) = verdict.auto_allow {
                    let approval = approvals::insert_decided(
                        conn,
                        &record,
                        ApprovalStatus::Approved,
                        DecisionSource::Auto,
                        &format!("Allowed automatically: {reason}."),
                    )?;
                    return Ok((approval, None, false));
                }
                let (approval, created) = approvals::upsert_request(conn, &record)?;
                let task = if created && approval.status == ApprovalStatus::Pending {
                    pause(conn, &approval)?
                } else {
                    None
                };
                Ok((approval, task, created))
            });
            let (approval, task, created) = match outcome {
                Ok(v) => v,
                Err(e) => {
                    self.forget(&request.request_id);
                    return Err(e);
                }
            };
            (rx, approval, task, created)
        };
        if approval.status != ApprovalStatus::Pending {
            // Decided already: a session-scoped allow, or a reconnect after the user answered.
            self.forget(&request.request_id);
            if created
                || matches!(
                    approval.decision_source,
                    Some(DecisionSource::Policy | DecisionSource::Auto)
                )
            {
                self.after_change(&approval, None, false);
            }
            return Ok(decision_of(&approval, &request.request_id));
        }
        if created {
            self.after_change(&approval, task, true);
        }
        match rx.recv_timeout(left) {
            Ok(decision) => Ok(decision),
            Err(_) => {
                self.forget(&request.request_id);
                // The helper denies at the same moment; record it now rather than at the next
                // sweep so the session does not look paused.
                let _ = self.expire_due();
                Ok(Decision::deny(&request.request_id, TIMEOUT_MESSAGE))
            }
        }
    }

    fn forget(&self, request_id: &str) {
        if let Ok(mut w) = self.waiters.lock() {
            w.remove(request_id);
        }
    }
}

impl PermissionHandler for ApprovalService {
    fn handle(&self, request: PermissionRequest) -> Decision {
        let request_id = request.request_id.clone();
        self.handle_request(request)
            .unwrap_or_else(|e| Decision::deny(&request_id, format!("Denied by AAOP: {e}")))
    }
}

fn decision_of(approval: &Approval, request_id: &str) -> Decision {
    match approval.status {
        ApprovalStatus::Approved => Decision {
            request_id: request_id.to_owned(),
            behavior: Behavior::Allow,
            message: None,
        },
        ApprovalStatus::Expired => Decision::deny(request_id, TIMEOUT_MESSAGE),
        _ => Decision::deny(
            request_id,
            approval
                .decision_note
                .clone()
                .unwrap_or_else(|| "Denied by the AAOP user.".into()),
        ),
    }
}

fn app_event(
    provider: crate::domain::session::Provider,
    task_id: Option<String>,
    event_type: &str,
    summary: String,
    payload: Value,
) -> NewAgentEvent {
    NewAgentEvent {
        task_id,
        provider,
        provider_event_id: None,
        event_type: event_type.into(),
        source: EventSource::App,
        occurred_at: None,
        summary,
        payload,
        raw_payload_ref: None,
        dedupe_key: None,
    }
}

fn describe(approval: &Approval) -> String {
    let tool = approval.tool_name.as_deref().unwrap_or("tool");
    let input = &approval.operation_payload["input"];
    let detail = input
        .get("command")
        .or_else(|| input.get("file_path"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if detail.is_empty() {
        tool.to_owned()
    } else {
        format!("{tool}: {detail}")
    }
}

/// Session (and its primary task) wait for the user (§6.1, §6.2).
fn pause(conn: &mut Connection, approval: &Approval) -> AppResult<Option<Task>> {
    let Some(session_id) = &approval.session_id else {
        return Ok(None);
    };
    let session = sessions::get(conn, session_id)?;
    let status =
        (session.status == SessionStatus::Running).then_some(SessionStatus::WaitingForApproval);
    ingest_batch(
        conn,
        session_id,
        &IngestBatch {
            events: vec![app_event(
                session.provider,
                approval.task_id.clone(),
                "session.waiting_for_approval",
                format!("Permission requested: {}", describe(approval)),
                json!({ "approval_id": approval.id, "request_id": approval.request_id, "tool_name": approval.tool_name }),
            )],
            offsets: None,
            projection: SessionProjection {
                status,
                ..SessionProjection::default()
            },
        },
    )?;
    move_task(
        conn,
        approval,
        TaskStatus::Running,
        TaskStatus::WaitingForApproval,
    )
}

/// After a decision: back to running once nothing else is pending.
fn resume(conn: &mut Connection, approval: &Approval, event_type: &str) -> AppResult<Option<Task>> {
    let Some(session_id) = &approval.session_id else {
        return Ok(None);
    };
    let session = sessions::get(conn, session_id)?;
    let others = approvals::pending_count(conn, session_id)?;
    let status = (others == 0 && session.status == SessionStatus::WaitingForApproval)
        .then_some(SessionStatus::Running);
    ingest_batch(
        conn,
        session_id,
        &IngestBatch {
            events: vec![app_event(
                session.provider,
                approval.task_id.clone(),
                event_type,
                format!("{} {}", approval.status, describe(approval)),
                json!({
                    "approval_id": approval.id,
                    "status": approval.status,
                    "decision_source": approval.decision_source,
                    "scope": approval.scope,
                }),
            )],
            offsets: None,
            projection: SessionProjection {
                status,
                ..SessionProjection::default()
            },
        },
    )?;
    if others == 0 {
        move_task(
            conn,
            approval,
            TaskStatus::WaitingForApproval,
            TaskStatus::Running,
        )
    } else {
        Ok(None)
    }
}

fn move_task(
    conn: &mut Connection,
    approval: &Approval,
    from: TaskStatus,
    to: TaskStatus,
) -> AppResult<Option<Task>> {
    let Some(task_id) = &approval.task_id else {
        return Ok(None);
    };
    let task = tasks::get(conn, task_id)?;
    if task.status != from {
        return Ok(None);
    }
    Ok(Some(tasks::transition(
        conn,
        task_id,
        &TransitionRequest {
            to,
            actor: Actor::System,
            note: None,
            processes_stopped: true,
        },
    )?))
}

/// The session ended while approvals were pending: they can no longer be answered. A session still
/// marked as waiting returns to running first, so it can then end normally (§6.2).
pub fn cancel_for_ended_session(
    conn: &mut Connection,
    session_id: &str,
) -> AppResult<Vec<Approval>> {
    let session = sessions::get(conn, session_id)?;
    if session.status == SessionStatus::WaitingForApproval {
        ingest_batch(
            conn,
            session_id,
            &IngestBatch {
                projection: SessionProjection {
                    status: Some(SessionStatus::Running),
                    ..SessionProjection::default()
                },
                ..IngestBatch::default()
            },
        )?;
    }
    let mut out = Vec::new();
    for pending in approvals::pending_for_session(conn, session_id)? {
        if let Ok(a) = approvals::decide(
            conn,
            &pending.id,
            ApprovalStatus::Cancelled,
            DecisionSource::Policy,
            Some("The session ended before a decision."),
            ApprovalScope::Once,
        ) {
            out.push(a);
        }
    }
    Ok(out)
}

/// Requests the helper denied because AAOP was not running leave no approval row; the denial is
/// in the provider's output. After a restart, record them from the ingested events
/// (`decision_source = app_unavailable`), matched to the tool call by `tool_use_id`.
pub fn record_unavailable_denials(
    conn: &Connection,
    session_id: &str,
    new_events: &[AgentEvent],
) -> AppResult<Vec<Approval>> {
    let mut out = Vec::new();
    for event in new_events.iter().filter(|e| e.event_type == "tool.failed") {
        let output = event
            .payload
            .get("output")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !output.contains(UNAVAILABLE_MESSAGE) {
            continue;
        }
        let Some(tool_use_id) = event.payload.get("tool_use_id").and_then(Value::as_str) else {
            continue;
        };
        let started: Option<(String, Value)> = conn
            .query_row(
                "SELECT payload_json FROM agent_events
                 WHERE session_id = ?1 AND event_type = 'tool.started'
                   AND json_extract(payload_json, '$.tool_use_id') = ?2 LIMIT 1",
                rusqlite::params![session_id, tool_use_id],
                |r| r.get::<_, String>(0),
            )
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .map(|p| {
                (
                    p.get("tool_name")
                        .and_then(Value::as_str)
                        .unwrap_or("tool")
                        .to_owned(),
                    p.get("input").cloned().unwrap_or(Value::Null),
                )
            });
        let (tool_name, input) = started.unwrap_or(("tool".into(), Value::Null));
        let record = ToolPermissionRequest {
            session_id: session_id.to_owned(),
            task_id: sessions::primary_task_id(conn, session_id)?,
            request_id: tool_use_id.to_owned(),
            tool_name,
            input,
            timeout_at: event.received_at.clone(),
        };
        out.push(approvals::insert_decided(
            conn,
            &record,
            ApprovalStatus::Rejected,
            DecisionSource::AppUnavailable,
            "Denied while AAOP was closed. Seen in the session log after restart.",
        )?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::domain::entities::AgentEvent;
    use crate::domain::session::AgentSession;
    use crate::domain::task::Task;
    use crate::infrastructure::database::approvals::{ToolPermissionRequest, upsert_request};
    use crate::infrastructure::database::sessions::{self, fixtures};
    use crate::infrastructure::database::test_support::db;

    #[derive(Default)]
    struct Reminders(Mutex<Vec<String>>);
    impl EventSink for Reminders {
        fn session_updated(&self, _: &AgentSession) {}
        fn agent_event(&self, _: &AgentEvent) {}
        fn task_updated(&self, _: &Task) {}
        fn approval_reminder(&self, approval: &Approval) {
            self.0.lock().expect("lock").push(approval.id.clone());
        }
    }

    fn at(offset_secs: i64) -> String {
        (chrono::Utc::now() + chrono::Duration::seconds(offset_secs))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
    }

    #[test]
    fn a_waiting_request_is_reminded_once_before_its_deadline() {
        let conn = db();
        let session = sessions::insert(&conn, &fixtures::managed()).expect("session");
        let ask = |id: &str, asked: i64, deadline: i64| {
            let (a, _) = upsert_request(
                &conn,
                &ToolPermissionRequest {
                    session_id: session.id.clone(),
                    task_id: None,
                    request_id: id.into(),
                    tool_name: "Bash".into(),
                    input: serde_json::json!({ "command": "npm ci" }),
                    timeout_at: at(deadline),
                },
            )
            .expect("request");
            conn.execute(
                "UPDATE approvals SET requested_at = ?2 WHERE id = ?1",
                rusqlite::params![a.id, at(asked)],
            )
            .expect("asked");
            a.id
        };
        // Asked 9 minutes ago, denied in 1: remind. Asked just now with a 90 s deadline: no.
        let late = ask("toolu_late", -540, 60);
        ask("toolu_short", 0, 90);
        // Denied in 9 minutes: not yet.
        ask("toolu_early", -60, 540);
        let sink = Arc::new(Reminders::default());
        let service = ApprovalService::new(Db::new(conn), sink.clone());
        assert_eq!(service.remind_due().expect("remind"), 1);
        assert_eq!(service.remind_due().expect("again"), 0, "only once");
        assert_eq!(*sink.0.lock().expect("lock"), vec![late]);
    }
}
