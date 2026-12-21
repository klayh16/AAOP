//! Provider commands (TDS §14.1).

use tauri::State;

use crate::application;
use crate::domain::entities::ProviderInstallation;
use crate::error::ApiError;
use crate::infrastructure::database::{Db, providers};
use crate::providers::claude_code::ClaudeCodeAdapter;

#[tauri::command]
pub async fn provider_detect_installations(
    db: State<'_, Db>,
    path: Option<String>,
) -> Result<Vec<ProviderInstallation>, ApiError> {
    // Probing spawns `claude --version/--help`; it runs on a blocking thread via `call`.
    Ok(db
        .call(move |conn| application::providers::detect(conn, &ClaudeCodeAdapter, path.as_deref()))
        .await?)
}

#[tauri::command]
pub async fn provider_list_installations(
    db: State<'_, Db>,
) -> Result<Vec<ProviderInstallation>, ApiError> {
    Ok(db.call(|conn| providers::list(conn)).await?)
}
