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

// ---------------------------------------------------------------------------------------------
// Approval rules and automatic approval (ADR-025)

use crate::domain::approval_rules::{ApprovalRule, AutoMode, RuleKind, RuleVerdict};
use crate::infrastructure::database::approval_rules;

/// The rules set on one scope: every project (`project_id` omitted) or one project.
#[tauri::command]
pub async fn approval_rules_list(
    db: State<'_, Db>,
    project_id: Option<String>,
) -> Result<Vec<ApprovalRule>, ApiError> {
    Ok(db
        .call(move |conn| approval_rules::list(conn, project_id.as_deref()))
        .await?)
}

#[tauri::command]
pub async fn approval_rule_add(
    db: State<'_, Db>,
    project_id: Option<String>,
    kind: RuleKind,
    pattern: String,
    note: Option<String>,
) -> Result<ApprovalRule, ApiError> {
    Ok(db
        .call(move |conn| {
            approval_rules::add(conn, project_id.as_deref(), kind, &pattern, note.as_deref())
        })
        .await?)
}

#[tauri::command]
pub async fn approval_rule_delete(db: State<'_, Db>, id: String) -> Result<(), ApiError> {
    Ok(db
        .call(move |conn| approval_rules::delete(conn, &id))
        .await?)
}

#[tauri::command]
pub async fn project_approval_auto(
    db: State<'_, Db>,
    project_id: String,
) -> Result<AutoMode, ApiError> {
    Ok(db
        .call(move |conn| approval_rules::auto_mode(conn, &project_id))
        .await?)
}

#[tauri::command]
pub async fn project_set_approval_auto(
    db: State<'_, Db>,
    project_id: String,
    mode: AutoMode,
) -> Result<AutoMode, ApiError> {
    Ok(db
        .call(move |conn| {
            approval_rules::set_auto_mode(conn, &project_id, mode)?;
            approval_rules::auto_mode(conn, &project_id)
        })
        .await?)
}

/// What AAOP would do with a Bash command in a project (or with only the rules for every
/// project), without running anything.
#[tauri::command]
pub async fn approval_rule_test(
    db: State<'_, Db>,
    project_id: Option<String>,
    command: String,
) -> Result<RuleVerdict, ApiError> {
    Ok(db
        .call(move |conn| {
            let (rules, mode, root) = match &project_id {
                Some(id) => (
                    approval_rules::for_project(conn, Some(id))?,
                    approval_rules::auto_mode(conn, id)?,
                    Some(crate::infrastructure::database::projects::get(conn, id)?.root_path),
                ),
                None => (
                    approval_rules::for_project(conn, None)?,
                    AutoMode::Off,
                    None,
                ),
            };
            Ok(crate::domain::approval_rules::evaluate(
                "Bash",
                &serde_json::json!({ "command": command }),
                root.as_deref(),
                &rules,
                mode,
            ))
        })
        .await?)
}

/// What a pending request would get with some more rules, before any is added.
#[tauri::command]
pub async fn approval_rule_preview(
    db: State<'_, Db>,
    approval_id: String,
    candidates: Option<Vec<approval_rules::RuleCandidate>>,
) -> Result<approval_rules::RulePreview, ApiError> {
    Ok(db
        .call(move |conn| {
            approval_rules::preview(conn, &approval_id, &candidates.unwrap_or_default())
        })
        .await?)
}

/// Whether agents in this project get AAOP's command guidance.
#[tauri::command]
pub async fn project_agent_guidance(
    db: State<'_, Db>,
    project_id: String,
) -> Result<bool, ApiError> {
    Ok(db
        .call(move |conn| {
            crate::infrastructure::database::projects::agent_guidance(conn, &project_id)
        })
        .await?)
}

#[tauri::command]
pub async fn project_set_agent_guidance(
    db: State<'_, Db>,
    project_id: String,
    on: bool,
) -> Result<bool, ApiError> {
    Ok(db
        .call(move |conn| {
            crate::infrastructure::database::projects::set_agent_guidance(conn, &project_id, on)?;
            crate::infrastructure::database::projects::agent_guidance(conn, &project_id)
        })
        .await?)
}

/// What the project's recent requests say about its rules (suggestions, usage, dead rules).
#[tauri::command]
pub async fn approval_rule_insights(
    db: State<'_, Db>,
    project_id: String,
) -> Result<approval_rules::RuleInsights, ApiError> {
    Ok(db
        .call(move |conn| approval_rules::insights(conn, &project_id))
        .await?)
}

/// A project's shell sandbox for Claude Code (ADR-027).
#[tauri::command]
pub async fn project_sandbox(
    db: State<'_, Db>,
    project_id: String,
) -> Result<crate::infrastructure::database::projects::SandboxSettings, ApiError> {
    Ok(db
        .call(move |conn| crate::infrastructure::database::projects::sandbox(conn, &project_id))
        .await?)
}

#[tauri::command]
pub async fn project_set_sandbox(
    db: State<'_, Db>,
    project_id: String,
    settings: crate::infrastructure::database::projects::SandboxSettings,
) -> Result<crate::infrastructure::database::projects::SandboxSettings, ApiError> {
    Ok(db
        .call(move |conn| {
            crate::infrastructure::database::projects::set_sandbox(conn, &project_id, &settings)?;
            crate::infrastructure::database::projects::sandbox(conn, &project_id)
        })
        .await?)
}
