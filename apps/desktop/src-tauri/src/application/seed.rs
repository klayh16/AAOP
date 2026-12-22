//! Development-only demo data (TDS §19 M1 task 6). Runs only in debug builds with
//! `AAOP_DEV_SEED=1`, and only into an empty database, so demo rows never mix with real ones.

use rusqlite::Connection;

use crate::domain::task::{
    AcceptanceCriterion, CriterionVerification, NewTask, PermissionPolicy, TaskContract,
    TaskPriority,
};
use crate::error::AppResult;
use crate::infrastructure::database::tasks;

pub const DEMO_PREFIX: &str = "[demo] ";

pub fn enabled() -> bool {
    cfg!(debug_assertions) && std::env::var("AAOP_DEV_SEED").is_ok_and(|v| v == "1")
}

/// Returns the number of tasks created (0 when the database already has tasks).
pub fn seed_if_empty(conn: &mut Connection) -> AppResult<usize> {
    let existing: i64 = conn.query_row("SELECT COUNT(*) FROM tasks", [], |r| r.get(0))?;
    if existing > 0 {
        return Ok(0);
    }
    let demos = [
        (
            "Fix flaky login test",
            "Make the login integration test pass reliably.",
            TaskPriority::High,
        ),
        ("Sketch onboarding copy", "", TaskPriority::Low),
    ];
    for (title, objective, priority) in demos {
        tasks::insert(
            conn,
            &NewTask {
                project_id: None,
                contract: TaskContract {
                    title: format!("{DEMO_PREFIX}{title}"),
                    description: "Demo data from AAOP_DEV_SEED.".into(),
                    objective: objective.into(),
                    constraints: vec!["Do not modify unrelated files.".into()],
                    acceptance_criteria: vec![AcceptanceCriterion {
                        id: "AC-1".into(),
                        description: "Relevant tests pass.".into(),
                        verification: CriterionVerification::Command,
                    }],
                    delivery_requirements: vec!["Summarize changed files.".into()],
                },
                priority,
                budget_max_attempts: Some(3),
                budget_max_duration_seconds: None,
                budget_max_cost_usd: None,
                permission_policy: PermissionPolicy::default(),
                provider: crate::domain::session::Provider::ClaudeCode,
            },
        )?;
    }
    Ok(demos.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::database::test_support::db;

    #[test]
    fn seeds_once_and_labels_rows() {
        let mut conn = db();
        assert_eq!(seed_if_empty(&mut conn).expect("seed"), 2);
        assert_eq!(seed_if_empty(&mut conn).expect("again"), 0);
        let all = tasks::list(&conn, &Default::default()).expect("list");
        assert!(
            all.iter()
                .all(|t| t.contract.title.starts_with(DEMO_PREFIX))
        );
    }
}
