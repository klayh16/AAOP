//! Verification presets and runs (TDS §5.10, §11).

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{is_unique_violation, json_column, to_json};
use crate::domain::entities::{
    VerificationCommand, VerificationCommandInput, VerificationRun, VerificationStatus,
};
use crate::domain::{new_id, now_utc};
use crate::error::{AppError, AppResult};

const COMMAND_COLUMNS: &str = "id, project_id, name, executable, argv_json, relative_cwd,
    timeout_seconds, required, run_at, created_at, updated_at";

fn command_from_row(row: &Row<'_>) -> rusqlite::Result<VerificationCommand> {
    Ok(VerificationCommand {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        name: row.get("name")?,
        executable: row.get("executable")?,
        args: json_column(row, "argv_json")?,
        relative_cwd: row.get("relative_cwd")?,
        timeout_seconds: row.get("timeout_seconds")?,
        required: row.get("required")?,
        run_at: row.get("run_at")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
    })
}

/// In name order.
pub fn list_commands(conn: &Connection, project_id: &str) -> AppResult<Vec<VerificationCommand>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COMMAND_COLUMNS} FROM project_verification_commands
         WHERE project_id = ?1 ORDER BY name COLLATE NOCASE"
    ))?;
    let rows = stmt.query_map([project_id], command_from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn get_command(conn: &Connection, id: &str) -> AppResult<VerificationCommand> {
    conn.query_row(
        &format!("SELECT {COMMAND_COLUMNS} FROM project_verification_commands WHERE id = ?1"),
        [id],
        command_from_row,
    )
    .optional()?
    .ok_or_else(|| AppError::not_found("verification preset", id))
}

/// Inserts or updates a preset (the input must already be validated).
pub fn save_command(
    conn: &Connection,
    project_id: &str,
    input: &VerificationCommandInput,
) -> AppResult<VerificationCommand> {
    let now = now_utc();
    let duplicate = |e: rusqlite::Error| {
        if is_unique_violation(&e) {
            AppError::AlreadyExists(format!("a preset named {:?} already exists", input.name))
        } else {
            e.into()
        }
    };
    let id = match &input.id {
        Some(id) => {
            let changed = conn
                .execute(
                    "UPDATE project_verification_commands SET name = ?3, executable = ?4,
                        argv_json = ?5, relative_cwd = ?6, timeout_seconds = ?7, required = ?8,
                        updated_at = ?9, run_at = ?10
                     WHERE id = ?1 AND project_id = ?2",
                    params![
                        id,
                        project_id,
                        input.name.trim(),
                        input.executable.trim(),
                        to_json(&input.args)?,
                        input.relative_cwd,
                        input.timeout_seconds,
                        input.required,
                        now,
                        input.run_at
                    ],
                )
                .map_err(duplicate)?;
            if changed == 0 {
                return Err(AppError::not_found("verification preset", id.clone()));
            }
            id.clone()
        }
        None => {
            let id = new_id();
            conn.execute(
                "INSERT INTO project_verification_commands (id, project_id, name, executable,
                    argv_json, relative_cwd, timeout_seconds, required, created_at, updated_at,
                    run_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10)",
                params![
                    id,
                    project_id,
                    input.name.trim(),
                    input.executable.trim(),
                    to_json(&input.args)?,
                    input.relative_cwd,
                    input.timeout_seconds,
                    input.required,
                    now,
                    input.run_at
                ],
            )
            .map_err(duplicate)?;
            id
        }
    };
    get_command(conn, &id)
}

/// Runs keep their own copy of the command, so history survives (`command_id` becomes NULL).
pub fn delete_command(conn: &Connection, id: &str) -> AppResult<()> {
    let changed = conn.execute(
        "DELETE FROM project_verification_commands WHERE id = ?1",
        [id],
    )?;
    if changed == 0 {
        return Err(AppError::not_found("verification preset", id));
    }
    Ok(())
}

const RUN_COLUMNS: &str = "id, task_id, project_id, command_id, command_name, argv_json,
    working_directory, artifact_fingerprint, artifact_fingerprint_after, status, exit_code,
    stdout_log_path, stderr_log_path, started_at, ended_at, summary";

fn run_from_row(row: &Row<'_>) -> rusqlite::Result<VerificationRun> {
    Ok(VerificationRun {
        id: row.get("id")?,
        task_id: row.get("task_id")?,
        project_id: row.get("project_id")?,
        command_id: row.get("command_id")?,
        command_name: row.get("command_name")?,
        argv: json_column(row, "argv_json")?,
        working_directory: row.get("working_directory")?,
        artifact_fingerprint: row.get("artifact_fingerprint")?,
        artifact_fingerprint_after: row.get("artifact_fingerprint_after")?,
        status: row.get("status")?,
        exit_code: row.get("exit_code")?,
        stdout_log_path: row.get("stdout_log_path")?,
        stderr_log_path: row.get("stderr_log_path")?,
        started_at: row.get("started_at")?,
        ended_at: row.get("ended_at")?,
        summary: row.get("summary")?,
    })
}

/// A queued run with a snapshot of the preset (`argv` = executable followed by its args).
pub fn insert_run(
    conn: &Connection,
    task_id: &str,
    project_id: Option<&str>,
    command: &VerificationCommand,
    working_directory: &str,
) -> AppResult<VerificationRun> {
    let id = new_id();
    let mut argv = vec![command.executable.clone()];
    argv.extend(command.args.iter().cloned());
    conn.execute(
        "INSERT INTO verification_runs (id, task_id, project_id, command_id, command_name,
            argv_json, working_directory, status)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'queued')",
        params![
            id,
            task_id,
            project_id,
            command.id,
            command.name,
            to_json(&argv)?,
            working_directory
        ],
    )?;
    get_run(conn, &id)
}

pub fn get_run(conn: &Connection, id: &str) -> AppResult<VerificationRun> {
    conn.query_row(
        &format!("SELECT {RUN_COLUMNS} FROM verification_runs WHERE id = ?1"),
        [id],
        run_from_row,
    )
    .optional()?
    .ok_or_else(|| AppError::not_found("verification run", id))
}

pub fn mark_running(
    conn: &Connection,
    id: &str,
    fingerprint: &str,
    stdout: &str,
    stderr: &str,
) -> AppResult<()> {
    conn.execute(
        "UPDATE verification_runs SET status = 'running', artifact_fingerprint = ?2,
            stdout_log_path = ?3, stderr_log_path = ?4, started_at = ?5
         WHERE id = ?1",
        params![id, fingerprint, stdout, stderr, now_utc()],
    )?;
    Ok(())
}

pub fn finish_run(
    conn: &Connection,
    id: &str,
    status: VerificationStatus,
    exit_code: Option<i64>,
    fingerprint_after: Option<&str>,
    summary: &str,
) -> AppResult<VerificationRun> {
    conn.execute(
        "UPDATE verification_runs SET status = ?2, exit_code = ?3, artifact_fingerprint_after = ?4,
            summary = ?5, ended_at = ?6,
            started_at = COALESCE(started_at, ?6)
         WHERE id = ?1",
        params![id, status, exit_code, fingerprint_after, summary, now_utc()],
    )?;
    get_run(conn, id)
}

/// Newest first.
pub fn list_runs(conn: &Connection, task_id: &str) -> AppResult<Vec<VerificationRun>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {RUN_COLUMNS} FROM verification_runs WHERE task_id = ?1
         ORDER BY COALESCE(started_at, '9999') DESC, id DESC"
    ))?;
    let rows = stmt.query_map([task_id], run_from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The latest run of each preset name for a task (what the task's verdict is based on).
pub fn latest_runs(conn: &Connection, task_id: &str) -> AppResult<Vec<VerificationRun>> {
    let mut seen = std::collections::HashSet::new();
    Ok(list_runs(conn, task_id)?
        .into_iter()
        .filter(|r| seen.insert(r.command_name.clone()))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::database::projects::{self, NewProject};
    use crate::infrastructure::database::tasks;
    use crate::infrastructure::database::test_support::{db, new_task};

    fn input(name: &str) -> VerificationCommandInput {
        VerificationCommandInput {
            id: None,
            name: name.into(),
            executable: "pnpm".into(),
            args: vec!["test".into(), "--run".into()],
            relative_cwd: ".".into(),
            timeout_seconds: 600,
            required: true,
            run_at: Default::default(),
        }
    }

    #[test]
    fn presets_crud_and_runs_keep_a_snapshot() {
        let mut conn = db();
        let project = projects::insert(
            &conn,
            &NewProject {
                name: "p".into(),
                root_path: "/p".into(),
                display_path: "/p".into(),
                is_git: true,
            },
        )
        .expect("project");
        let tests = save_command(&conn, &project.id, &input("tests")).expect("create");
        assert_eq!(tests.args, ["test", "--run"]);
        assert_eq!(
            save_command(&conn, &project.id, &input("tests"))
                .expect_err("dup")
                .code(),
            "already_exists"
        );
        let mut edit = input("tests");
        edit.id = Some(tests.id.clone());
        edit.required = false;
        assert!(
            !save_command(&conn, &project.id, &edit)
                .expect("edit")
                .required
        );

        let task = tasks::insert(&mut conn, &new_task("t", "o")).expect("task");
        let run = insert_run(&conn, &task.id, Some(&project.id), &tests, "/wt").expect("run");
        assert_eq!(run.argv, ["pnpm", "test", "--run"]);
        assert_eq!(run.status, VerificationStatus::Queued);
        delete_command(&conn, &tests.id).expect("delete");
        let kept = get_run(&conn, &run.id).expect("run kept");
        assert_eq!(kept.command_id, None);
        assert_eq!(kept.command_name, "tests");
    }
}
