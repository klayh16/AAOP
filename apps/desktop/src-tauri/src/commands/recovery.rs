//! Checkpoint, stall and recovery commands (TDS §5.12, §6.1, §12).

use std::sync::Arc;

use tauri::State;

use crate::application::checkpoints::{self, CheckpointEdit};
use crate::application::sessions::Supervisor;
use crate::application::stalls;
use crate::domain::entities::Checkpoint;
use crate::error::ApiError;
use crate::infrastructure::database::queries::{self, TaskListItem};
use crate::infrastructure::database::{Db, checkpoints as repo, tasks};

/// All versions, newest first.
#[tauri::command]
pub async fn checkpoint_list(
    db: State<'_, Db>,
    task_id: String,
) -> Result<Vec<Checkpoint>, ApiError> {
    Ok(db.call(move |conn| repo::list(conn, &task_id)).await?)
}

/// Saves the user's edit as a new version; refused when `expected_version` is not the latest.
#[tauri::command]
pub async fn checkpoint_save(
    db: State<'_, Db>,
    task_id: String,
    expected_version: i64,
    edit: CheckpointEdit,
) -> Result<Checkpoint, ApiError> {
    Ok(db
        .call(move |conn| {
            let task = tasks::get(conn, &task_id)?;
            checkpoints::save_user(conn, &task, expected_version, &edit)
        })
        .await?)
}

async fn decide(
    supervisor: &Arc<Supervisor>,
    db: &Db,
    work: impl FnOnce(&mut rusqlite::Connection) -> crate::error::AppResult<crate::domain::task::Task>
    + Send
    + 'static,
) -> Result<TaskListItem, ApiError> {
    let supervisor = Arc::clone(supervisor);
    let db = db.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let task = supervisor.decide(work)?;
        db.with(|conn| queries::task_item(conn, task))
    })
    .await
    .map_err(|e| ApiError::from(crate::error::AppError::Internal(e.to_string())))?
    .map_err(ApiError::from)
}

#[tauri::command]
pub async fn task_dismiss_stall(
    supervisor: State<'_, Arc<Supervisor>>,
    db: State<'_, Db>,
    task_id: String,
) -> Result<TaskListItem, ApiError> {
    decide(&supervisor, &db, move |conn| {
        stalls::dismiss(conn, &task_id)
    })
    .await
}

#[tauri::command]
pub async fn task_mark_stalled(
    supervisor: State<'_, Arc<Supervisor>>,
    db: State<'_, Db>,
    task_id: String,
) -> Result<TaskListItem, ApiError> {
    decide(&supervisor, &db, move |conn| {
        stalls::mark_stalled(conn, &task_id)
    })
    .await
}

/// The next turn of the task's conversation (ADR-021).
#[tauri::command]
pub async fn task_follow_up(
    supervisor: State<'_, Arc<Supervisor>>,
    db: State<'_, Db>,
    task_id: String,
    message: String,
) -> Result<TaskListItem, ApiError> {
    let supervisor = Arc::clone(&supervisor);
    let db = db.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        supervisor.follow_up(&task_id, &message)?;
        db.with(|conn| {
            let task = tasks::get(conn, &task_id)?;
            queries::task_item(conn, task)
        })
    })
    .await
    .map_err(|e| ApiError::from(crate::error::AppError::Internal(e.to_string())))?
    .map_err(ApiError::from)
}

/// The user ends the conversation; checks run if the project has presets.
#[tauri::command]
pub async fn task_finish(
    supervisor: State<'_, Arc<Supervisor>>,
    db: State<'_, Db>,
    task_id: String,
) -> Result<TaskListItem, ApiError> {
    let supervisor = Arc::clone(&supervisor);
    let db = db.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let task = supervisor.finish(&task_id)?;
        db.with(|conn| queries::task_item(conn, task))
    })
    .await
    .map_err(|e| ApiError::from(crate::error::AppError::Internal(e.to_string())))?
    .map_err(ApiError::from)
}

/// How long the task may be silent before a stall is suggested (TDS §6.1).
#[tauri::command]
pub async fn task_set_stall_after(
    supervisor: State<'_, Arc<Supervisor>>,
    db: State<'_, Db>,
    task_id: String,
    seconds: i64,
) -> Result<TaskListItem, ApiError> {
    decide(&supervisor, &db, move |conn| {
        stalls::set_stall_after(conn, &task_id, seconds)
    })
    .await
}

/// Closes a running task whose session ended without a confirmed outcome (TDS §12.1).
#[tauri::command]
pub async fn task_mark_failed_after_check(
    supervisor: State<'_, Arc<Supervisor>>,
    db: State<'_, Db>,
    task_id: String,
    note: String,
) -> Result<TaskListItem, ApiError> {
    decide(&supervisor, &db, move |conn| {
        stalls::mark_failed_after_check(conn, &task_id, &note)
    })
    .await
}
