//! Project repository.

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{is_unique_violation, json_column, to_json};
use crate::domain::entities::{Project, WorktreeSetup};
use crate::domain::{new_id, now_utc};
use crate::error::{AppError, AppResult};

/// A project ready to store: the path is already canonical and checked.
#[derive(Debug, Clone)]
pub struct NewProject {
    pub name: String,
    pub root_path: String,
    pub display_path: String,
    pub is_git: bool,
}

const COLUMNS: &str = "id, name, root_path, display_path, is_git, git_remote_url, default_branch,
    created_at, updated_at, archived_at";

fn from_row(row: &Row<'_>) -> rusqlite::Result<Project> {
    Ok(Project {
        id: row.get("id")?,
        name: row.get("name")?,
        root_path: row.get("root_path")?,
        display_path: row.get("display_path")?,
        is_git: row.get("is_git")?,
        git_remote_url: row.get("git_remote_url")?,
        default_branch: row.get("default_branch")?,
        created_at: row.get("created_at")?,
        updated_at: row.get("updated_at")?,
        archived_at: row.get("archived_at")?,
    })
}

pub fn insert(conn: &Connection, project: &NewProject) -> AppResult<Project> {
    let id = new_id();
    let now = now_utc();
    conn.execute(
        "INSERT INTO projects (id, name, root_path, display_path, is_git, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
        params![
            id,
            project.name,
            project.root_path,
            project.display_path,
            project.is_git,
            now
        ],
    )
    .map_err(|e| {
        if is_unique_violation(&e) {
            AppError::AlreadyExists(format!(
                "a project for {} already exists",
                project.root_path
            ))
        } else {
            e.into()
        }
    })?;
    get(conn, &id)
}

pub fn get(conn: &Connection, id: &str) -> AppResult<Project> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM projects WHERE id = ?1"),
        [id],
        from_row,
    )
    .optional()?
    .ok_or_else(|| AppError::not_found("project", id))
}

pub fn exists(conn: &Connection, id: &str) -> AppResult<bool> {
    Ok(conn
        .query_row("SELECT 1 FROM projects WHERE id = ?1", [id], |_| Ok(()))
        .optional()?
        .is_some())
}

/// Active projects by name; archived ones only when asked.
pub fn list(conn: &Connection, include_archived: bool) -> AppResult<Vec<Project>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM projects
         WHERE ?1 OR archived_at IS NULL
         ORDER BY name COLLATE NOCASE, created_at"
    ))?;
    let rows = stmt.query_map([include_archived], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// The project's worktree setup preset; the default (nothing to do) when none was saved.
pub fn get_worktree_setup(conn: &Connection, project_id: &str) -> AppResult<WorktreeSetup> {
    let row = conn
        .query_row(
            "SELECT copy_files_json, setup_commands_json, timeout_seconds
             FROM project_worktree_setup WHERE project_id = ?1",
            [project_id],
            |row| {
                Ok(WorktreeSetup {
                    copy_files: json_column(row, "copy_files_json")?,
                    setup_commands: json_column(row, "setup_commands_json")?,
                    timeout_seconds: row.get("timeout_seconds")?,
                })
            },
        )
        .optional()?;
    Ok(row.unwrap_or_default())
}

pub fn set_worktree_setup(
    conn: &Connection,
    project_id: &str,
    setup: &WorktreeSetup,
) -> AppResult<WorktreeSetup> {
    if !exists(conn, project_id)? {
        return Err(AppError::not_found("project", project_id));
    }
    conn.execute(
        "INSERT INTO project_worktree_setup (project_id, copy_files_json, setup_commands_json,
            timeout_seconds, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(project_id) DO UPDATE SET
            copy_files_json = excluded.copy_files_json,
            setup_commands_json = excluded.setup_commands_json,
            timeout_seconds = excluded.timeout_seconds,
            updated_at = excluded.updated_at",
        params![
            project_id,
            to_json(&setup.copy_files)?,
            to_json(&setup.setup_commands)?,
            setup.timeout_seconds,
            now_utc()
        ],
    )?;
    get_worktree_setup(conn, project_id)
}

/// Whether agents launched for this project get AAOP's command guidance (default on).
pub fn agent_guidance(conn: &Connection, project_id: &str) -> AppResult<bool> {
    Ok(conn.query_row(
        "SELECT agent_guidance FROM projects WHERE id = ?1",
        [project_id],
        |r| r.get::<_, i64>(0),
    )? != 0)
}

pub fn set_agent_guidance(conn: &Connection, project_id: &str, on: bool) -> AppResult<()> {
    let n = conn.execute(
        "UPDATE projects SET agent_guidance = ?2, updated_at = ?3 WHERE id = ?1",
        rusqlite::params![project_id, i64::from(on), crate::domain::now_utc()],
    )?;
    if n == 0 {
        return Err(crate::error::AppError::NotFound {
            entity: "project",
            id: project_id.to_owned(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn agent_guidance_is_on_by_default_and_can_be_turned_off() {
        let conn = crate::infrastructure::database::test_support::db();
        let dir = tempfile::tempdir().expect("tmp");
        let project = crate::application::projects::add(&conn, &dir.path().to_string_lossy())
            .expect("project");
        assert!(super::agent_guidance(&conn, &project.id).expect("read"));
        super::set_agent_guidance(&conn, &project.id, false).expect("set");
        assert!(!super::agent_guidance(&conn, &project.id).expect("read"));
        assert!(super::set_agent_guidance(&conn, "missing", true).is_err());
    }

    use super::*;
    use crate::infrastructure::database::test_support::db;

    fn sample(path: &str) -> NewProject {
        NewProject {
            name: path.rsplit('/').next().unwrap_or(path).to_owned(),
            root_path: path.into(),
            display_path: path.into(),
            is_git: true,
        }
    }

    #[test]
    fn create_get_list() {
        let conn = db();
        let b = insert(&conn, &sample("/work/beta")).expect("insert beta");
        let a = insert(&conn, &sample("/work/alpha")).expect("insert alpha");
        assert_eq!(get(&conn, &a.id).expect("get"), a);
        let names: Vec<_> = list(&conn, false)
            .expect("list")
            .into_iter()
            .map(|p| p.name)
            .collect();
        assert_eq!(names, ["alpha", "beta"]);
        assert!(exists(&conn, &b.id).expect("exists"));
    }

    #[test]
    fn duplicate_root_path_is_rejected() {
        let conn = db();
        insert(&conn, &sample("/work/alpha")).expect("first");
        let err = insert(&conn, &sample("/work/alpha")).expect_err("duplicate");
        assert_eq!(err.code(), "already_exists");
    }

    #[test]
    fn missing_project_is_not_found() {
        let conn = db();
        assert_eq!(get(&conn, "nope").expect_err("missing").code(), "not_found");
    }
}
