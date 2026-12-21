//! Task commands (TDS §14.3).

use tauri::State;

use crate::application;
use crate::domain::task::{NewTask, Task};
use crate::error::ApiError;
use crate::infrastructure::database::Db;
use crate::infrastructure::database::tasks::{self, TaskFilter};

#[tauri::command]
pub async fn task_create(db: State<'_, Db>, input: NewTask) -> Result<Task, ApiError> {
    Ok(db
        .call(move |conn| application::tasks::create(conn, input))
        .await?)
}

#[tauri::command]
pub async fn task_list(
    db: State<'_, Db>,
    filters: Option<TaskFilter>,
) -> Result<Vec<Task>, ApiError> {
    let filters = filters.unwrap_or_default();
    Ok(db.call(move |conn| tasks::list(conn, &filters)).await?)
}

#[tauri::command]
pub async fn task_get(db: State<'_, Db>, task_id: String) -> Result<Task, ApiError> {
    Ok(db.call(move |conn| tasks::get(conn, &task_id)).await?)
}
