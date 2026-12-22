//! Provider commands (TDS §14.1).

use tauri::State;

use crate::application;
use crate::domain::entities::ProviderInstallation;
use crate::domain::session::Provider;
use crate::error::ApiError;
use crate::infrastructure::database::{Db, providers};

#[tauri::command]
pub async fn provider_detect_installations(
    db: State<'_, Db>,
    path: Option<String>,
    provider: Option<Provider>,
) -> Result<Vec<ProviderInstallation>, ApiError> {
    // Probing spawns each CLI's `--version/--help`; run it off the async runtime.
    let db = db.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        application::providers::detect_all(&db, provider, path.as_deref())
    })
    .await
    .map_err(|e| ApiError::from(crate::error::AppError::Internal(e.to_string())))?
    .map_err(ApiError::from)
}

#[tauri::command]
pub async fn provider_list_installations(
    db: State<'_, Db>,
) -> Result<Vec<ProviderInstallation>, ApiError> {
    Ok(db.call(|conn| providers::list(conn)).await?)
}
