//! Adding projects (TDS §5.2).

use std::path::Path;

use rusqlite::Connection;

use crate::domain::entities::Project;
use crate::error::{AppError, AppResult};
use crate::infrastructure::database::projects::{self, NewProject};

/// Adds a local directory as a project. The path is canonicalized and must be a readable
/// directory. Git detection only looks for `.git`; it runs no command.
/// A safe folder name for a new project: letters, digits, `-`, `_`, `.` and spaces; not hidden.
pub fn check_project_name(name: &str) -> AppResult<&str> {
    let name = name.trim();
    let ok = !name.is_empty()
        && name.len() <= 100
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' '));
    if ok {
        Ok(name)
    } else {
        Err(AppError::ProjectPathInvalid(
            "use letters, digits, spaces, '-', '_' or '.' for the project name".into(),
        ))
    }
}

/// Creates `parent/name` as a new Git repository (branch `main`, an empty first commit) and
/// adds it as a project, so a plan can start from nothing (ADR-022). Never reuses a folder that
/// exists. Runs Git, so call it off the database lock and then `add`.
pub fn create_folder(parent: &str, name: &str) -> AppResult<String> {
    let name = check_project_name(name)?;
    let parent = Path::new(parent.trim());
    if !parent.is_absolute() || !parent.is_dir() {
        return Err(AppError::ProjectPathInvalid(format!(
            "{} is not a folder",
            parent.display()
        )));
    }
    let dir = parent.join(name);
    if dir.exists() {
        return Err(AppError::ProjectPathInvalid(format!(
            "{} already exists; add it as a project instead",
            dir.display()
        )));
    }
    std::fs::create_dir(&dir).map_err(|e| {
        AppError::ProjectPathInvalid(format!("cannot create {}: {e}", dir.display()))
    })?;
    crate::infrastructure::git::init_repo(&dir)?;
    dir.to_str()
        .map(str::to_owned)
        .ok_or_else(|| AppError::ProjectPathInvalid("the path is not valid UTF-8".into()))
}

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

#[cfg(test)]
mod create_tests {
    use super::*;

    #[test]
    fn project_names_are_plain_folder_names() {
        assert_eq!(check_project_name(" word-app ").ok(), Some("word-app"));
        assert!(check_project_name("My App 2.0").is_ok());
        for bad in ["", ".hidden", "a/b", "../x", "a\\b", "x:y"] {
            assert!(check_project_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn creates_a_repository_with_a_first_commit_and_never_reuses_a_folder() {
        let parent = tempfile::tempdir().expect("tmp");
        let root = parent.path().to_string_lossy().into_owned();
        let path = create_folder(&root, "word-app").expect("create");
        let dir = Path::new(&path);
        assert!(dir.join(".git").exists());
        assert!(
            crate::infrastructure::git::head(dir).is_ok(),
            "has a first commit"
        );
        assert!(create_folder(&root, "word-app").is_err(), "exists already");
        assert!(create_folder("relative", "x").is_err());
    }
}
