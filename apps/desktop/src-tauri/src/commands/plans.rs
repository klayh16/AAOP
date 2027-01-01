//! Plan commands (ADR-022, TDS §14).

use std::sync::Arc;

use tauri::State;

use crate::application::plans::{PlanDetail, PlanService};
use crate::domain::plan::{NewPlan, PlanOutline};
use crate::error::{ApiError, AppError, AppResult};

/// Plan actions run git and launch agents: off the async runtime.
async fn blocking<T: Send + 'static>(
    plans: &State<'_, Arc<PlanService>>,
    work: impl FnOnce(&PlanService) -> AppResult<T> + Send + 'static,
) -> Result<T, ApiError> {
    let plans = Arc::clone(plans);
    tauri::async_runtime::spawn_blocking(move || work(&plans))
        .await
        .map_err(|e| ApiError::from(AppError::Internal(e.to_string())))?
        .map_err(ApiError::from)
}

#[tauri::command]
pub async fn plan_list(plans: State<'_, Arc<PlanService>>) -> Result<Vec<PlanDetail>, ApiError> {
    blocking(&plans, PlanService::list).await
}

#[tauri::command]
pub async fn plan_get(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.detail(&plan_id)).await
}

#[tauri::command]
pub async fn plan_create(
    plans: State<'_, Arc<PlanService>>,
    input: NewPlan,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| {
        let plan = p.create(input)?;
        p.detail(&plan.id)
    })
    .await
}

/// Asks the planning agent to propose the steps.
#[tauri::command]
pub async fn plan_start_drafting(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| {
        p.start_drafting(&plan_id)?;
        p.detail(&plan_id)
    })
    .await
}

/// A message to the planning agent about the draft (ADR-022).
#[tauri::command]
pub async fn plan_discuss(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
    message: String,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.discuss(&plan_id, &message)).await
}

#[tauri::command]
pub async fn plan_save_steps(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
    outline: PlanOutline,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.save_outline(&plan_id, &outline)).await
}

#[tauri::command]
pub async fn plan_approve(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.approve(&plan_id)).await
}

#[tauri::command]
pub async fn plan_merge_step(
    plans: State<'_, Arc<PlanService>>,
    step_id: String,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.merge_step(&step_id)).await
}

#[tauri::command]
pub async fn plan_resolve_conflict(
    plans: State<'_, Arc<PlanService>>,
    step_id: String,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.resolve_conflict(&step_id)).await
}

/// The step's agent fixes what the reviewer found (M9.2).
#[tauri::command]
pub async fn plan_fix_step(
    plans: State<'_, Arc<PlanService>>,
    step_id: String,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.fix_step(&step_id)).await
}

/// Runs the plan branch's checks again at the milestone gate (M9.2).
#[tauri::command]
pub async fn plan_recheck_milestone(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.recheck_milestone(&plan_id)).await
}

#[tauri::command]
pub async fn plan_skip_step(
    plans: State<'_, Arc<PlanService>>,
    step_id: String,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.skip_step(&step_id)).await
}

#[tauri::command]
pub async fn plan_approve_milestone(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.approve_milestone(&plan_id)).await
}

#[tauri::command]
pub async fn plan_set_paused(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
    paused: bool,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.pause(&plan_id, paused)).await
}

/// Steps at a time, automatic retries and the reviewer, after the plan is created.
#[tauri::command]
pub async fn plan_update_settings(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
    settings: crate::domain::plan::PlanSettings,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.update_settings(&plan_id, &settings)).await
}

#[tauri::command]
pub async fn plan_reopen(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
    feedback: String,
    clarify_first: Option<bool>,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| {
        p.reopen_with(&plan_id, &feedback, clarify_first.unwrap_or(false))
    })
    .await
}

#[tauri::command]
pub async fn plan_discard_reopen(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.discard_reopen(&plan_id)).await
}

#[tauri::command]
pub async fn plan_start_clarify(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.start_clarify(&plan_id)).await
}

#[tauri::command]
pub async fn plan_answer_questions(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
    answers: std::collections::HashMap<String, crate::domain::plan::Answer>,
    finish: Option<bool>,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| {
        p.answer_questions(&plan_id, &answers, finish.unwrap_or(false))
    })
    .await
}

#[tauri::command]
pub async fn plan_skip_clarify(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.skip_clarify(&plan_id)).await
}

#[tauri::command]
pub async fn plan_save_requirements(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
    text: String,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.save_requirements(&plan_id, &text)).await
}

/// Saves what the user ticked in a milestone's "Try it yourself" list.
#[tauri::command]
pub async fn plan_set_checklist_done(
    db: State<'_, crate::infrastructure::database::Db>,
    milestone_id: String,
    items: Vec<String>,
) -> Result<(), ApiError> {
    Ok(db
        .call(move |conn| {
            crate::infrastructure::database::plans::set_checklist_done(conn, &milestone_id, &items)
        })
        .await?)
}

#[tauri::command]
pub async fn plan_request_changes(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
    feedback: String,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.request_changes(&plan_id, &feedback)).await
}

#[tauri::command]
pub async fn plan_cancel(
    plans: State<'_, Arc<PlanService>>,
    plan_id: String,
) -> Result<PlanDetail, ApiError> {
    blocking(&plans, move |p| p.cancel(&plan_id)).await
}
