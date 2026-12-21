//! Project commands (TDS §14.2).

use tauri::State;

use crate::application;
use crate::domain::entities::Project;
use crate::error::ApiError;
use crate::infrastructure::database::{Db, projects};

#[tauri::command]
pub async fn project_add(db: State<'_, Db>, path: String) -> Result<Project, ApiError> {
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
pub async fn project_get(db: State<'_, Db>, project_id: String) -> Result<Project, ApiError> {
    Ok(db
        .call(move |conn| projects::get(conn, &project_id))
        .await?)
}
