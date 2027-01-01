//! SQLite system of record (TDS §9, ADR-004).

pub mod approval_rules;
pub mod approvals;
pub mod checkpoints;
pub mod events;
pub mod ingest;
pub mod plans;
pub mod projects;
pub mod providers;
pub mod queries;
pub mod sessions;
pub mod tasks;
pub mod verification;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::Connection;
use serde::de::DeserializeOwned;

use crate::error::{AppError, AppResult};

/// Migrations in order. The database's `user_version` is the number already applied.
/// Never edit a migration that has shipped; append a new one.
const MIGRATIONS: &[&str] = &[
    include_str!("../../../migrations/0001_init.sql"),
    include_str!("../../../migrations/0002_worktrees.sql"),
    include_str!("../../../migrations/0003_approvals.sql"),
    include_str!("../../../migrations/0004_recovery.sql"),
    include_str!("../../../migrations/0005_task_provider.sql"),
    include_str!("../../../migrations/0006_plans.sql"),
    include_str!("../../../migrations/0007_plan_documents.sql"),
    include_str!("../../../migrations/0008_plan_messages.sql"),
    include_str!("../../../migrations/0009_plan_review.sql"),
    include_str!("../../../migrations/0010_session_titles.sql"),
    include_str!("../../../migrations/0011_plan_automation.sql"),
    include_str!("../../../migrations/0012_approval_rules.sql"),
    include_str!("../../../migrations/0013_agent_guidance.sql"),
    include_str!("../../../migrations/0014_sandboxed_shell.sql"),
    include_str!("../../../migrations/0015_project_pins.sql"),
    include_str!("../../../migrations/0016_plan_reopen.sql"),
    include_str!("../../../migrations/0017_plan_checklists.sql"),
    include_str!("../../../migrations/0018_preset_run_at.sql"),
    include_str!("../../../migrations/0019_plan_clarify.sql"),
    include_str!("../../../migrations/0020_checklist_ticks.sql"),
];

pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Opens (creating if needed) the database file, applies connection settings and migrations.
pub fn open(path: &Path) -> AppResult<Connection> {
    let mut conn = Connection::open(path)?;
    // WAL needs a file; it lets the UI read while the tailer writes.
    let mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
    if !mode.eq_ignore_ascii_case("wal") {
        return Err(AppError::Migration(format!(
            "could not enable WAL (journal_mode is {mode})"
        )));
    }
    configure(&conn)?;
    migrate(&mut conn)?;
    Ok(conn)
}

/// In-memory database with the full schema, for tests.
#[cfg(test)]
pub fn open_in_memory() -> AppResult<Connection> {
    let mut conn = Connection::open_in_memory()?;
    configure(&conn)?;
    migrate(&mut conn)?;
    Ok(conn)
}

fn configure(conn: &Connection) -> AppResult<()> {
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA synchronous = NORMAL;")?;
    let enabled: i64 = conn.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?;
    if enabled != 1 {
        return Err(AppError::Migration(
            "SQLite foreign keys could not be enabled".into(),
        ));
    }
    Ok(())
}

pub fn schema_version(conn: &Connection) -> AppResult<i64> {
    Ok(conn.query_row("PRAGMA user_version", [], |row| row.get(0))?)
}

/// Applies pending migrations, each in its own transaction together with its version bump.
pub fn migrate(conn: &mut Connection) -> AppResult<()> {
    let current = schema_version(conn)?;
    if current > SCHEMA_VERSION {
        return Err(AppError::Migration(format!(
            "database schema {current} is newer than this app supports ({SCHEMA_VERSION})"
        )));
    }
    for (index, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
        let version = index as i64 + 1;
        let tx = conn.transaction()?;
        tx.execute_batch(sql)
            .map_err(|e| AppError::Migration(format!("migration {version}: {e}")))?;
        tx.pragma_update(None, "user_version", version)?;
        tx.commit()?;
    }
    Ok(())
}

/// Shared handle to the single write connection. Work runs on a blocking thread so the
/// async runtime is never stalled by SQLite.
#[derive(Clone)]
pub struct Db(Arc<Mutex<Connection>>);

impl Db {
    pub fn new(conn: Connection) -> Self {
        Self(Arc::new(Mutex::new(conn)))
    }

    /// Runs `work` on the current thread. For blocking contexts (watcher threads, services
    /// called from `spawn_blocking`); async code uses `call`.
    pub fn with<T>(&self, work: impl FnOnce(&mut Connection) -> AppResult<T>) -> AppResult<T> {
        let mut conn = self
            .0
            .lock()
            .map_err(|_| AppError::Internal("database lock poisoned".into()))?;
        work(&mut conn)
    }

    pub async fn call<T, F>(&self, work: F) -> AppResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> AppResult<T> + Send + 'static,
    {
        let inner = Arc::clone(&self.0);
        tauri::async_runtime::spawn_blocking(move || {
            let mut conn = inner
                .lock()
                .map_err(|_| AppError::Internal("database lock poisoned".into()))?;
            work(&mut conn)
        })
        .await
        .map_err(|e| AppError::Internal(format!("database task failed: {e}")))?
    }
}

/// Reads a JSON text column into a typed value; a malformed value is a conversion error.
pub(crate) fn json_column<T: DeserializeOwned>(
    row: &rusqlite::Row<'_>,
    index: &str,
) -> rusqlite::Result<T> {
    let text: String = row.get(index)?;
    serde_json::from_str(&text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
    })
}

pub(crate) fn optional_json_column<T: DeserializeOwned>(
    row: &rusqlite::Row<'_>,
    index: &str,
) -> rusqlite::Result<Option<T>> {
    let text: Option<String> = row.get(index)?;
    text.map(|t| {
        serde_json::from_str(&t).map_err(|e| {
            rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
        })
    })
    .transpose()
}

pub(crate) fn to_json<T: serde::Serialize>(value: &T) -> AppResult<String> {
    serde_json::to_string(value).map_err(|e| AppError::Internal(format!("serialize: {e}")))
}

/// True when the error is a UNIQUE / PRIMARY KEY violation.
pub(crate) fn is_unique_violation(error: &rusqlite::Error) -> bool {
    matches!(
        error,
        rusqlite::Error::SqliteFailure(e, _)
            if e.extended_code.get() == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE
                || e.extended_code.get() == rusqlite::ffi::SQLITE_CONSTRAINT_PRIMARYKEY
    )
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;
    use crate::domain::task::{NewTask, PermissionPolicy, TaskContract, TaskPriority};

    pub fn db() -> Connection {
        open_in_memory().expect("in-memory database")
    }

    pub fn new_task(title: &str, objective: &str) -> NewTask {
        NewTask {
            project_id: None,
            contract: TaskContract {
                title: title.into(),
                description: String::new(),
                objective: objective.into(),
                constraints: vec![],
                acceptance_criteria: vec![],
                delivery_requirements: vec![],
            },
            priority: TaskPriority::Normal,
            budget_max_attempts: None,
            budget_max_duration_seconds: None,
            budget_max_cost_usd: None,
            permission_policy: PermissionPolicy::default(),
            provider: crate::domain::session::Provider::ClaudeCode,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_database_uses_wal_foreign_keys_and_full_schema() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("aaop.db");
        let conn = open(&path).expect("open");
        let mode: String = conn
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .expect("journal_mode");
        assert_eq!(mode.to_lowercase(), "wal");
        let fk: i64 = conn
            .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
            .expect("foreign_keys");
        assert_eq!(fk, 1);
        assert_eq!(schema_version(&conn).expect("version"), SCHEMA_VERSION);

        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
            .expect("prepare")
            .query_map([], |r| r.get(0))
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows");
        for table in [
            "agent_events",
            "agent_sessions",
            "approvals",
            "artifacts",
            "checkpoints",
            "project_verification_commands",
            "project_worktree_setup",
            "projects",
            "provider_installations",
            "task_events",
            "task_sessions",
            "tasks",
            "user_settings",
            "verification_runs",
        ] {
            assert!(tables.iter().any(|t| t == table), "missing table {table}");
        }
    }

    #[test]
    fn reopening_does_not_reapply_migrations() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("aaop.db");
        drop(open(&path).expect("first open"));
        let conn = open(&path).expect("second open");
        assert_eq!(schema_version(&conn).expect("version"), SCHEMA_VERSION);
    }

    #[test]
    fn newer_schema_is_refused() {
        let mut conn = test_support::db();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .expect("bump");
        assert!(matches!(migrate(&mut conn), Err(AppError::Migration(_))));
    }

    #[test]
    fn foreign_keys_are_enforced() {
        let conn = test_support::db();
        let err = conn
            .execute(
                "INSERT INTO task_events (id, task_id, event_type, occurred_at, payload_json)
                 VALUES ('e1', 'missing-task', 'task.created', '2026-01-01T00:00:00.000Z', '{}')",
                [],
            )
            .expect_err("dangling task_id must fail");
        assert!(err.to_string().contains("FOREIGN KEY"), "{err}");
    }

    #[test]
    fn approvals_need_a_task_or_a_session() {
        let mut conn = test_support::db();
        let task = tasks::insert(&mut conn, &test_support::new_task("t", "o")).expect("task");
        let insert = |task: Option<&str>, session: Option<&str>, op: &str| {
            conn.execute(
                "INSERT INTO approvals (id, task_id, session_id, operation_type,
                    operation_payload_json, risk_level, status, requested_at)
                 VALUES (?1, ?2, ?3, ?4, '{}', 'low', 'pending', '2026-01-01T00:00:00.000Z')",
                rusqlite::params![crate::domain::new_id(), task, session, op],
            )
        };
        let err = insert(None, None, "other").expect_err("neither task nor session");
        assert!(err.to_string().contains("CHECK"), "{err}");
        insert(Some(&task.id), None, "run_command").expect("task-only approval is valid");
        let err = insert(Some(&task.id), None, "provider_tool_permission")
            .expect_err("tool permission needs a session");
        assert!(err.to_string().contains("CHECK"), "{err}");
    }
}

#[cfg(test)]
mod title_migration_tests {
    use super::*;

    #[test]
    fn old_plan_session_titles_become_short_ones() {
        let conn = open_in_memory().expect("db");
        let session = |id: &str, title: &str, cwd: &str| {
            let mut s = sessions::fixtures::managed();
            s.id = id.into();
            s.title = Some(title.into());
            s.working_directory = Some(cwd.into());
            sessions::insert(&conn, &s).expect("session");
        };
        session(
            "r1",
            "You are reviewing one step of a plan before the user merges it.",
            "/wt/step",
        );
        session(
            "p1",
            "You are planning the implementation of a software project.",
            "/wt/plan",
        );
        session("d1", "The user's message about the plan:", "/wt/plan");
        session(
            "x1",
            "You are planning the implementation of something",
            "/elsewhere",
        );
        conn.execute_batch(
            "INSERT INTO projects (id, name, root_path, display_path, is_git, created_at, updated_at)
               VALUES ('pr', 'p', '/tmp/p', '/tmp/p', 1, 't', 't');
             INSERT INTO plans (id, project_id, title, source_path, status, created_at, updated_at, worktree_path)
               VALUES ('pl', 'pr', 'MVP', 'docs/plan/BRIEF.md', 'draft', 't', 't', '/wt/plan');
             INSERT INTO tasks (id, project_id, title, objective, status, created_at, updated_at, worktree_path)
               VALUES ('t', 'pr', 'Database', 'o', 'ready', 't', 't', '/wt/step');",
        )
        .expect("plan");
        conn.execute_batch(include_str!("../../../migrations/0010_session_titles.sql"))
            .expect("migration");
        let title = |id: &str| {
            sessions::get(&conn, id)
                .expect("s")
                .title
                .unwrap_or_default()
        };
        assert_eq!(title("r1"), "Review: Database");
        assert_eq!(title("p1"), "Planning: MVP");
        assert_eq!(title("d1"), "Plan discussion: MVP");
        assert_eq!(
            title("x1"),
            "You are planning the implementation of something",
            "no source, unchanged"
        );
    }
}
