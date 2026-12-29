//! Task commands (TDS §14.3, §14.5a).

use std::sync::Arc;

use tauri::State;

use crate::application;
use crate::application::sessions::Supervisor;
use crate::domain::entities::TaskEvent;
use crate::domain::task::NewTask;
use crate::error::ApiError;
use crate::infrastructure::database::queries::{self, TaskListItem};
use crate::infrastructure::database::tasks::{self, TaskFilter};
use crate::infrastructure::database::{Db, projects};
use crate::infrastructure::git::Diff;

#[tauri::command]
pub async fn task_create(db: State<'_, Db>, input: NewTask) -> Result<TaskListItem, ApiError> {
    Ok(db
        .call(move |conn| {
            let task = application::tasks::create(conn, input)?;
            queries::task_item(conn, task)
        })
        .await?)
}

/// The exact prompt a first launch of this contract sends (TDS §10.3).
#[tauri::command]
pub async fn task_preview_prompt(
    contract: crate::domain::task::TaskContract,
) -> Result<String, ApiError> {
    Ok(crate::application::sessions::compose_prompt(
        &contract, None,
    ))
}

#[tauri::command]
pub async fn task_list(
    db: State<'_, Db>,
    filters: Option<TaskFilter>,
) -> Result<Vec<TaskListItem>, ApiError> {
    let filters = filters.unwrap_or_default();
    Ok(db
        .call(move |conn| queries::task_items(conn, &filters))
        .await?)
}

#[tauri::command]
pub async fn task_get(db: State<'_, Db>, task_id: String) -> Result<TaskListItem, ApiError> {
    Ok(db
        .call(move |conn| {
            let task = tasks::get(conn, &task_id)?;
            queries::task_item(conn, task)
        })
        .await?)
}

#[tauri::command]
pub async fn task_get_events(
    db: State<'_, Db>,
    task_id: String,
) -> Result<Vec<TaskEvent>, ApiError> {
    Ok(db
        .call(move |conn| tasks::list_events(conn, &task_id))
        .await?)
}

/// Working-tree diff against the task's base ref, untracked files included (TDS §5.9).
#[tauri::command]
pub async fn task_get_diff(db: State<'_, Db>, task_id: String) -> Result<Diff, ApiError> {
    Ok(db
        .call(move |conn| {
            let task = tasks::get(conn, &task_id)?;
            application::worktrees::diff(&task)
        })
        .await?)
}

/// Removes the task's worktree after the user confirmed; refused when it has changes unless
/// `force` (TDS ADR-013). The branch is kept.
#[tauri::command]
pub async fn task_remove_worktree(
    supervisor: State<'_, Arc<Supervisor>>,
    task_id: String,
    force: bool,
    delete_branch: Option<bool>,
) -> Result<TaskListItem, ApiError> {
    let db = supervisor.db().clone();
    let item = tauri::async_runtime::spawn_blocking(move || {
        let (task, project) = db.with(|conn| {
            let task = tasks::get(conn, &task_id)?;
            let project_id = task.project_id.clone().unwrap_or_default();
            Ok((task, projects::get(conn, &project_id)?))
        })?;
        let (task, _) = application::worktrees::remove_with(
            &db,
            &project,
            &task,
            force,
            delete_branch.unwrap_or(false),
        )?;
        db.with(|conn| queries::task_item(conn, task))
    })
    .await
    .map_err(|e| ApiError::from(crate::error::AppError::Internal(e.to_string())))??;
    Ok(item)
}

/// The worktree setup log of a task (names and sizes of copied files, command output).
#[tauri::command]
pub async fn task_get_setup_log(
    db: State<'_, Db>,
    task_id: String,
) -> Result<Option<String>, ApiError> {
    Ok(db
        .call(move |conn| {
            let task = tasks::get(conn, &task_id)?;
            let Some(path) = task.worktree_setup_log_path else {
                return Ok(None);
            };
            let bytes = std::fs::read(&path).unwrap_or_default();
            let start = bytes.len().saturating_sub(256 * 1024);
            Ok(Some(String::from_utf8_lossy(&bytes[start..]).into_owned()))
        })
        .await?)
}
