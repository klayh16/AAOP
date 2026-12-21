//! Project repository.

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::is_unique_violation;
use crate::domain::entities::Project;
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

#[cfg(test)]
mod tests {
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
