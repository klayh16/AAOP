//! Approval commands (TDS §14.5a).

use std::sync::Arc;

use tauri::State;

use crate::application::approvals::{ApprovalService, UserChoice};
use crate::domain::entities::ApprovalScope;
use crate::error::{ApiError, AppError};
use crate::infrastructure::database::Db;
use crate::infrastructure::database::approvals::ApprovalFilter;
use crate::infrastructure::database::queries::{self, ApprovalListItem};

#[tauri::command]
pub async fn approval_list(
    db: State<'_, Db>,
    filters: Option<ApprovalFilter>,
    limit: Option<u32>,
) -> Result<Vec<ApprovalListItem>, ApiError> {
    let filters = filters.unwrap_or_default();
    Ok(db
        .call(move |conn| queries::approval_items(conn, &filters, limit.unwrap_or(200).min(1_000)))
        .await?)
}

/// One page of approvals for the Approvals screen; `total` counts every match.
#[tauri::command]
pub async fn approval_page(
    db: State<'_, Db>,
    filters: Option<ApprovalFilter>,
    offset: Option<u32>,
    limit: Option<u32>,
) -> Result<queries::ApprovalPage, ApiError> {
    let filters = filters.unwrap_or_default();
    Ok(db
        .call(move |conn| {
            queries::approval_page(
                conn,
                &filters,
                offset.unwrap_or(0),
                limit.unwrap_or(20).clamp(1, 200),
            )
        })
        .await?)
}

/// Allow or deny a pending tool call. The decision is stored before the agent hears it.
#[tauri::command]
pub async fn approval_decide(
    service: State<'_, Arc<ApprovalService>>,
    approval_id: String,
    choice: UserChoice,
    scope: Option<ApprovalScope>,
    message: Option<String>,
) -> Result<ApprovalListItem, ApiError> {
    let service = Arc::clone(&service);
    tauri::async_runtime::spawn_blocking(move || {
        let approval = service.decide(
            &approval_id,
            choice,
            scope.unwrap_or(ApprovalScope::Once),
            message.as_deref(),
        )?;
        service
            .db()
            .with(|conn| queries::approval_item(conn, approval))
    })
    .await
    .map_err(|e| ApiError::from(AppError::Internal(e.to_string())))?
    .map_err(ApiError::from)
}
