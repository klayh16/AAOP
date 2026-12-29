//! Project commands (TDS §14.2).

use tauri::State;

use crate::application;
use crate::domain::entities::{Project, WorktreeSetup};
use crate::error::ApiError;
use crate::infrastructure::database::{Db, projects};

#[tauri::command]
pub async fn project_add(db: State<'_, Db>, path: String) -> Result<Project, ApiError> {
    Ok(db
        .call(move |conn| application::projects::add(conn, &path))
        .await?)
}

/// Creates a new folder with an empty Git repository and adds it (ADR-022).
#[tauri::command]
pub async fn project_create(
    db: State<'_, Db>,
    parent_dir: String,
    name: String,
) -> Result<Project, ApiError> {
    let path = tauri::async_runtime::spawn_blocking(move || {
        application::projects::create_folder(&parent_dir, &name)
    })
    .await
    .map_err(|e| ApiError::from(crate::error::AppError::Internal(e.to_string())))??;
    Ok(db
        .call(move |conn| application::projects::add(conn, &path))
        .await?)
}

#[tauri::command]
pub async fn project_list(
    db: State<'_, Db>,
    include_archived: Option<bool>,
) -> Result<Vec<Project>, ApiError> {
    Ok(db
        .call(move |conn| projects::list(conn, include_archived.unwrap_or(false)))
        .await?)
}

#[tauri::command]
pub async fn project_set_pinned(
    db: State<'_, Db>,
    project_id: String,
    pinned: bool,
) -> Result<Project, ApiError> {
    Ok(db
        .call(move |conn| projects::set_pinned(conn, &project_id, pinned))
        .await?)
}

#[tauri::command]
pub async fn project_get(db: State<'_, Db>, project_id: String) -> Result<Project, ApiError> {
    Ok(db
        .call(move |conn| projects::get(conn, &project_id))
        .await?)
}

#[tauri::command]
pub async fn project_get_worktree_setup(
    db: State<'_, Db>,
    project_id: String,
) -> Result<WorktreeSetup, ApiError> {
    Ok(db
        .call(move |conn| projects::get_worktree_setup(conn, &project_id))
        .await?)
}

#[tauri::command]
pub async fn project_set_worktree_setup(
    db: State<'_, Db>,
    project_id: String,
    setup: WorktreeSetup,
) -> Result<WorktreeSetup, ApiError> {
    Ok(db
        .call(move |conn| {
            application::worktrees::validate_setup(&setup)?;
            projects::set_worktree_setup(conn, &project_id, &setup)
        })
        .await?)
}

/// The project's task worktrees with size and whether removing them loses nothing.
#[tauri::command]
pub async fn project_worktree_report(
    db: State<'_, Db>,
    project_id: String,
) -> Result<Vec<application::worktrees::WorktreeInfo>, ApiError> {
    let db = db.inner().clone();
    tauri::async_runtime::spawn_blocking(move || application::worktrees::report(&db, &project_id))
        .await
        .map_err(|e| ApiError::from(crate::error::AppError::Internal(e.to_string())))?
        .map_err(ApiError::from)
}

/// Removes several task worktrees without forcing; branches are kept.
#[tauri::command]
pub async fn project_remove_worktrees(
    db: State<'_, Db>,
    project_id: String,
    task_ids: Vec<String>,
    delete_branches: Option<bool>,
) -> Result<application::worktrees::RemoveReport, ApiError> {
    let db = db.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let project = db.with(|conn| projects::get(conn, &project_id))?;
        application::worktrees::remove_many(
            &db,
            &project,
            &task_ids,
            delete_branches.unwrap_or(false),
        )
    })
    .await
    .map_err(|e| ApiError::from(crate::error::AppError::Internal(e.to_string())))?
    .map_err(ApiError::from)
}
