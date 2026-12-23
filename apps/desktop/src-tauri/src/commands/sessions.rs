//! Session commands (TDS §14.4).

use std::sync::Arc;

use tauri::State;

use crate::application::sessions::{LaunchInput, Supervisor};
use crate::domain::entities::AgentEvent;
use crate::domain::session::AgentSession;
use crate::error::{ApiError, AppError, AppResult};
use crate::infrastructure::database::queries::{
    self, DashboardSummary, EventCursor, EventFilter, LogChunk, SessionFilter, SessionListItem,
};
use crate::infrastructure::database::{Db, events};

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> Result<T, ApiError> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| ApiError::from(AppError::Internal(format!("task failed: {e}"))))?
        .map_err(ApiError::from)
}

#[tauri::command]
pub async fn session_launch(
    supervisor: State<'_, Arc<Supervisor>>,
    input: LaunchInput,
) -> Result<AgentSession, ApiError> {
    let supervisor = Arc::clone(&supervisor);
    blocking(move || supervisor.launch(input)).await
}

#[tauri::command]
pub async fn session_interrupt(
    supervisor: State<'_, Arc<Supervisor>>,
    session_id: String,
) -> Result<AgentSession, ApiError> {
    let supervisor = Arc::clone(&supervisor);
    blocking(move || supervisor.interrupt(&session_id)).await
}

#[tauri::command]
pub async fn session_list(
    db: State<'_, Db>,
    filters: Option<SessionFilter>,
    limit: Option<u32>,
) -> Result<Vec<SessionListItem>, ApiError> {
    let filters = filters.unwrap_or_default();
    Ok(db
        .call(move |conn| queries::session_items(conn, &filters, limit.unwrap_or(200).min(1_000)))
        .await?)
}

#[tauri::command]
pub async fn session_get(
    db: State<'_, Db>,
    session_id: String,
) -> Result<SessionListItem, ApiError> {
    Ok(db
        .call(move |conn| queries::session_item(conn, &session_id))
        .await?)
}

/// A byte range of the session's stdout or stderr file.
#[tauri::command]
pub async fn session_get_logs(
    db: State<'_, Db>,
    session_id: String,
    stream: String,
    offset: Option<u64>,
    limit: Option<u64>,
) -> Result<LogChunk, ApiError> {
    Ok(db
        .call(move |conn| {
            queries::session_log(
                conn,
                &session_id,
                &stream,
                offset.unwrap_or(0),
                limit.unwrap_or(256 * 1024),
            )
        })
        .await?)
}

#[tauri::command]
pub async fn dashboard_get_summary(db: State<'_, Db>) -> Result<DashboardSummary, ApiError> {
    Ok(db.call(|conn| queries::dashboard(conn)).await?)
}

/// Global activity feed, newest first (TDS §13.6).
#[tauri::command]
pub async fn events_list(
    db: State<'_, Db>,
    filters: Option<EventFilter>,
    before: Option<EventCursor>,
    limit: Option<u32>,
) -> Result<Vec<AgentEvent>, ApiError> {
    let filters = filters.unwrap_or_default();
    Ok(db
        .call(move |conn| {
            queries::list_events(
                conn,
                &filters,
                before.as_ref(),
                limit.unwrap_or(200).min(1_000),
            )
        })
        .await?)
}

/// One page of a session's timeline, newest first (`limit` at most 200).
#[tauri::command]
pub async fn session_events_page(
    db: State<'_, Db>,
    session_id: String,
    filter: events::EventFilter,
    offset: u32,
    limit: u32,
) -> Result<events::EventPage, ApiError> {
    Ok(db
        .call(move |conn| {
            events::page_for_session(conn, &session_id, filter, offset, limit.clamp(1, 200))
        })
        .await?)
}

#[tauri::command]
pub async fn session_get_events(
    db: State<'_, Db>,
    session_id: String,
    after_sequence_no: Option<i64>,
    limit: Option<u32>,
) -> Result<Vec<AgentEvent>, ApiError> {
    Ok(db
        .call(move |conn| {
            events::list_for_session(
                conn,
                &session_id,
                after_sequence_no.unwrap_or(0),
                limit.unwrap_or(500).min(2_000),
            )
        })
        .await?)
}
