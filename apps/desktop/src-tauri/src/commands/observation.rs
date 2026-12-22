//! Claude Code external observation commands (TDS §7.5, §14.5a).

use std::sync::Arc;

use tauri::State;

use crate::application::observation::{
    IntegrationAction, IntegrationPreview, IntegrationStatus, ObservationDiagnostics,
    ObservationService,
};
use crate::error::{ApiError, AppError, AppResult};

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> AppResult<T> + Send + 'static,
) -> Result<T, ApiError> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| ApiError::from(AppError::Internal(e.to_string())))?
        .map_err(ApiError::from)
}

#[tauri::command]
pub async fn observation_status(
    service: State<'_, Arc<ObservationService>>,
    project_id: String,
) -> Result<IntegrationStatus, ApiError> {
    let service = Arc::clone(&service);
    blocking(move || service.status(&project_id)).await
}

/// The exact settings change an action would make; nothing is written.
#[tauri::command]
pub async fn observation_preview(
    service: State<'_, Arc<ObservationService>>,
    project_id: String,
    action: IntegrationAction,
) -> Result<IntegrationPreview, ApiError> {
    let service = Arc::clone(&service);
    blocking(move || service.preview(&project_id, action)).await
}

/// Applies a previewed change. Refused when the file changed since the preview.
#[tauri::command]
pub async fn observation_apply(
    service: State<'_, Arc<ObservationService>>,
    project_id: String,
    action: IntegrationAction,
    before_hash: String,
) -> Result<IntegrationStatus, ApiError> {
    let service = Arc::clone(&service);
    blocking(move || service.apply(&project_id, action, &before_hash)).await
}

#[tauri::command]
pub async fn observation_diagnostics(
    service: State<'_, Arc<ObservationService>>,
) -> Result<ObservationDiagnostics, ApiError> {
    Ok(service.diagnostics())
}
