//! Verification commands (TDS §14.5).

use std::sync::Arc;

use tauri::State;

use crate::application::verification::{VerificationService, VerificationView, validate_input};
use crate::domain::entities::{VerificationCommand, VerificationCommandInput};
use crate::domain::task::{Actor, TaskStatus};
use crate::error::{ApiError, AppError};
use crate::infrastructure::database::queries::{self, TaskListItem};
use crate::infrastructure::database::tasks::{self, TransitionRequest};
use crate::infrastructure::database::{Db, projects, verification};

#[tauri::command]
pub async fn project_list_verification_commands(
    db: State<'_, Db>,
    project_id: String,
) -> Result<Vec<VerificationCommand>, ApiError> {
    Ok(db
        .call(move |conn| verification::list_commands(conn, &project_id))
        .await?)
}

#[tauri::command]
pub async fn project_save_verification_command(
    db: State<'_, Db>,
    project_id: String,
    input: VerificationCommandInput,
) -> Result<VerificationCommand, ApiError> {
    Ok(db
        .call(move |conn| {
            validate_input(&input)?;
            projects::get(conn, &project_id)?;
            verification::save_command(conn, &project_id, &input)
        })
        .await?)
}

#[tauri::command]
pub async fn project_delete_verification_command(
    db: State<'_, Db>,
    command_id: String,
) -> Result<(), ApiError> {
    Ok(db
        .call(move |conn| verification::delete_command(conn, &command_id))
        .await?)
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> crate::error::AppResult<T> + Send + 'static,
) -> Result<T, ApiError> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| ApiError::from(AppError::Internal(e.to_string())))?
        .map_err(ApiError::from)
}

/// Runs every preset of the task's project on its current files.
#[tauri::command]
pub async fn task_run_verification(
    service: State<'_, Arc<VerificationService>>,
    db: State<'_, Db>,
    task_id: String,
) -> Result<TaskListItem, ApiError> {
    let service = Arc::clone(&service);
    let db = db.inner().clone();
    blocking(move || {
        let task = service.start(&task_id)?;
        db.with(|conn| queries::task_item(conn, task))
    })
    .await
}

#[tauri::command]
pub async fn task_cancel_verification(
    service: State<'_, Arc<VerificationService>>,
    task_id: String,
) -> Result<(), ApiError> {
    Ok(service.cancel(&task_id)?)
}

#[tauri::command]
pub async fn task_get_verification(
    service: State<'_, Arc<VerificationService>>,
    task_id: String,
) -> Result<VerificationView, ApiError> {
    let service = Arc::clone(&service);
    blocking(move || service.view(&task_id)).await
}

/// Accept a completed-but-unverified task without automatic evidence. The note is required
/// and the decision is audited (TDS §6.1).
#[tauri::command]
pub async fn task_accept_manual(
    db: State<'_, Db>,
    task_id: String,
    note: String,
) -> Result<TaskListItem, ApiError> {
    Ok(db
        .call(move |conn| {
            let task = tasks::transition(
                conn,
                &task_id,
                &TransitionRequest {
                    to: TaskStatus::AcceptedManual,
                    actor: Actor::User,
                    note: Some(note),
                    processes_stopped: true,
                },
            )?;
            queries::task_item(conn, task)
        })
        .await?)
}

/// The last 256 KB of a run's stdout or stderr.
#[tauri::command]
pub async fn verification_get_log(
    db: State<'_, Db>,
    run_id: String,
    stream: String,
) -> Result<String, ApiError> {
    Ok(db
        .call(move |conn| {
            let run = verification::get_run(conn, &run_id)?;
            let path = match stream.as_str() {
                "stdout" => run.stdout_log_path,
                "stderr" => run.stderr_log_path,
                _ => {
                    return Err(AppError::InvalidInput(
                        "stream must be stdout or stderr".into(),
                    ));
                }
            };
            let bytes = path
                .map(|p| std::fs::read(p).unwrap_or_default())
                .unwrap_or_default();
            let start = bytes.len().saturating_sub(256 * 1024);
            Ok(String::from_utf8_lossy(&bytes[start..]).into_owned())
        })
        .await?)
}
