//! Adding projects (TDS §5.2).

use std::path::Path;

use rusqlite::Connection;

use crate::domain::entities::Project;
use crate::error::{AppError, AppResult};
use crate::infrastructure::database::projects::{self, NewProject};

/// Adds a local directory as a project. The path is canonicalized and must be a readable
/// directory. Git detection only looks for `.git`; it runs no command.
pub fn add(conn: &Connection, path: &str) -> AppResult<Project> {
    let entered = path.trim();
    if entered.is_empty() {
        return Err(AppError::ProjectPathInvalid("choose a folder".into()));
    }
    let entered_path = Path::new(entered);
    if !entered_path.is_absolute() {
        return Err(AppError::ProjectPathInvalid(format!(
            "{entered} is not an absolute path"
        )));
    }
    let canonical = entered_path
        .canonicalize()
        .map_err(|e| AppError::ProjectPathInvalid(format!("{entered} cannot be opened: {e}")))?;
    if !canonical.is_dir() {
        return Err(AppError::ProjectPathInvalid(format!(
            "{entered} is not a folder"
        )));
    }
    std::fs::read_dir(&canonical)
        .map_err(|e| AppError::ProjectPathInvalid(format!("{entered} cannot be read: {e}")))?;
    let root_path = canonical
        .to_str()
        .ok_or_else(|| AppError::ProjectPathInvalid("the path is not valid UTF-8".into()))?
        .to_owned();
    let name = canonical
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&root_path)
        .to_owned();
    projects::insert(
        conn,
        &NewProject {
            name,
            is_git: canonical.join(".git").exists(),
            root_path,
            display_path: entered.to_owned(),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::database::test_support::db;

    #[test]
    fn adds_canonical_path_and_detects_git() {
        let conn = db();
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir(dir.path().join(".git")).expect("fake .git");
        let entered = format!("{}/./", dir.path().display());
        let project = add(&conn, &entered).expect("add");
        let canonical = dir.path().canonicalize().expect("canonical");
        assert_eq!(project.root_path, canonical.to_str().expect("utf8"));
        assert_eq!(project.display_path, entered);
        assert!(project.is_git);

        let again = add(&conn, canonical.to_str().expect("utf8")).expect_err("same folder");
        assert_eq!(again.code(), "already_exists");
    }

    #[test]
    fn rejects_relative_missing_and_file_paths() {
        let conn = db();
        let dir = tempfile::tempdir().expect("tempdir");
        let file = dir.path().join("file.txt");
        std::fs::write(&file, "x").expect("write");
        for path in [
            "",
            "relative/dir",
            "/definitely/not/here",
            file.to_str().expect("utf8"),
        ] {
            assert_eq!(
                add(&conn, path).expect_err(path).code(),
                "project_path_invalid",
                "{path}"
            );
        }
        let plain = add(&conn, dir.path().to_str().expect("utf8")).expect("plain dir");
        assert!(!plain.is_git);
    }
}
