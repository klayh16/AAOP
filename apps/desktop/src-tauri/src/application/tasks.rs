//! Creating tasks (TDS §5.3, §10).

use rusqlite::Connection;

use crate::domain::task::{NewTask, Task};
use crate::error::{AppError, AppResult};
use crate::infrastructure::database::{projects, tasks};

pub fn create(conn: &mut Connection, input: NewTask) -> AppResult<Task> {
    if let Some(project_id) = &input.project_id
        && !projects::exists(conn, project_id)?
    {
        return Err(AppError::not_found("project", project_id.clone()));
    }
    for (name, value) in [
        ("budgetMaxAttempts", input.budget_max_attempts),
        (
            "budgetMaxDurationSeconds",
            input.budget_max_duration_seconds,
        ),
    ] {
        if value.is_some_and(|v| v < 1) {
            return Err(AppError::InvalidInput(format!("{name} must be at least 1")));
        }
    }
    if !(30..=3600).contains(&input.permission_policy.approval_timeout_seconds) {
        return Err(AppError::InvalidInput(
            "approvalTimeoutSeconds must be between 30 and 3600".into(),
        ));
    }
    if input
        .budget_max_cost_usd
        .is_some_and(|v| !v.is_finite() || v <= 0.0)
    {
        return Err(AppError::InvalidInput(
            "budgetMaxCostUsd must be a positive number".into(),
        ));
    }
    let mut input = input;
    input.contract.title = input.contract.title.trim().to_owned();
    input.contract.objective = input.contract.objective.trim().to_owned();
    tasks::insert(conn, &input)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::database::test_support::{db, new_task};

    #[test]
    fn unknown_project_and_bad_budgets_are_rejected() {
        let mut conn = db();
        let mut input = new_task("t", "o");
        input.project_id = Some("missing".into());
        assert_eq!(
            create(&mut conn, input).expect_err("project").code(),
            "not_found"
        );

        let mut input = new_task("t", "o");
        input.budget_max_attempts = Some(0);
        assert_eq!(
            create(&mut conn, input).expect_err("attempts").code(),
            "invalid_input"
        );

        let mut input = new_task("t", "o");
        input.budget_max_cost_usd = Some(f64::NAN);
        assert_eq!(
            create(&mut conn, input).expect_err("cost").code(),
            "invalid_input"
        );
    }

    #[test]
    fn whitespace_objective_stays_draft() {
        let mut conn = db();
        let task = create(&mut conn, new_task("  Title  ", "   ")).expect("create");
        assert_eq!(task.contract.title, "Title");
        assert_eq!(task.status, crate::domain::task::TaskStatus::Draft);
    }
}
