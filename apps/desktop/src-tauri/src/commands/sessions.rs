//! Session commands (TDS §14.4).

use std::sync::Arc;

use tauri::State;

use crate::application::sessions::{LaunchInput, Supervisor};
use crate::domain::entities::AgentEvent;
use crate::domain::session::AgentSession;
use crate::error::{ApiError, AppError, AppResult};
use crate::infrastructure::database::{Db, events, sessions};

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
    project_id: Option<String>,
    limit: Option<u32>,
) -> Result<Vec<AgentSession>, ApiError> {
    Ok(db
        .call(move |conn| {
            sessions::list(conn, project_id.as_deref(), limit.unwrap_or(100).min(500))
        })
        .await?)
}

#[tauri::command]
pub async fn session_get(db: State<'_, Db>, session_id: String) -> Result<AgentSession, ApiError> {
    Ok(db
        .call(move |conn| sessions::get(conn, &session_id))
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
