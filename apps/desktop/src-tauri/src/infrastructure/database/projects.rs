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
    created_at, updated_at, archived_at, pinned_at,
    (SELECT MAX(at) FROM (
        SELECT MAX(updated_at) AS at FROM tasks WHERE tasks.project_id = projects.id
        UNION ALL
        SELECT MAX(COALESCE(last_activity_at, started_at, created_at)) FROM agent_sessions
         WHERE agent_sessions.project_id = projects.id
    )) AS last_activity_at";

/// How many projects may be pinned at once.
pub const MAX_PINNED: i64 = 3;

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
        pinned_at: row.get("pinned_at")?,
        last_activity_at: row.get("last_activity_at")?,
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

/// Active projects: pinned first (latest pin on top), then by latest activity, then by name.
/// Archived ones only when asked.
pub fn list(conn: &Connection, include_archived: bool) -> AppResult<Vec<Project>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM projects
         WHERE ?1 OR archived_at IS NULL
         ORDER BY pinned_at IS NULL, pinned_at DESC,
                  last_activity_at IS NULL, last_activity_at DESC,
                  name COLLATE NOCASE, created_at"
    ))?;
    let rows = stmt.query_map([include_archived], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Pin or unpin a project. Pinning a fourth one is refused; pinning again moves it to the top.
pub fn set_pinned(conn: &Connection, project_id: &str, pinned: bool) -> AppResult<Project> {
    if pinned {
        let others: i64 = conn.query_row(
            "SELECT COUNT(*) FROM projects
             WHERE pinned_at IS NOT NULL AND archived_at IS NULL AND id <> ?1",
            [project_id],
            |r| r.get(0),
        )?;
        if others >= MAX_PINNED {
            return Err(AppError::InvalidInput(format!(
                "You can pin up to {MAX_PINNED} projects. Unpin one first."
            )));
        }
    }
    let n = conn.execute(
        "UPDATE projects SET pinned_at = ?2 WHERE id = ?1",
        params![project_id, pinned.then(now_utc)],
    )?;
    if n == 0 {
        return Err(AppError::not_found("project", project_id));
    }
    get(conn, project_id)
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

/// A project's shell sandbox for Claude Code (ADR-027).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SandboxSettings {
    pub enabled: bool,
    /// Hosts commands may reach through the sandbox proxy.
    pub domains: Vec<String>,
    /// Folders outside the worktree commands may write (package caches).
    pub write_paths: Vec<String>,
}

pub fn sandbox(conn: &Connection, project_id: &str) -> AppResult<SandboxSettings> {
    let (enabled, domains, paths): (i64, String, String) = conn.query_row(
        "SELECT sandbox_shell, sandbox_domains, sandbox_write_paths FROM projects WHERE id = ?1",
        [project_id],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )?;
    Ok(SandboxSettings {
        enabled: enabled != 0,
        domains: serde_json::from_str(&domains).unwrap_or_default(),
        write_paths: serde_json::from_str(&paths).unwrap_or_default(),
    })
}

/// Hosts are bare names or `*.example.com`, optionally with a port; paths are absolute or start
/// with `~/`. Blank lines are dropped and duplicates removed.
pub fn set_sandbox(
    conn: &Connection,
    project_id: &str,
    settings: &SandboxSettings,
) -> AppResult<()> {
    let clean = |items: &[String]| {
        let mut out: Vec<String> = Vec::new();
        for item in items.iter().map(|i| i.trim()).filter(|i| !i.is_empty()) {
            if !out.iter().any(|o| o == item) {
                out.push(item.to_owned());
            }
        }
        out
    };
    let domains = clean(&settings.domains);
    let paths = clean(&settings.write_paths);
    if let Some(bad) = domains.iter().find(|d| {
        d.contains("://")
            || d.contains('/')
            || d.contains(' ')
            || *d == "*"
            || d.starts_with("*.") && d.len() < 4
    }) {
        return Err(crate::error::AppError::InvalidInput(format!(
            "{bad} is not a host name; write example.com or *.example.com"
        )));
    }
    if let Some(bad) = paths
        .iter()
        .find(|p| !(p.starts_with('/') || p.starts_with("~/")) || p.split('/').any(|x| x == ".."))
    {
        return Err(crate::error::AppError::InvalidInput(format!(
            "{bad}: write an absolute path or one starting with ~/"
        )));
    }
    if paths
        .iter()
        .any(|p| matches!(p.trim_end_matches('/'), "" | "~" | "/Users" | "/"))
    {
        return Err(crate::error::AppError::InvalidInput(
            "allowing writes to the whole home folder or disk would undo the sandbox".into(),
        ));
    }
    let n = conn.execute(
        "UPDATE projects SET sandbox_shell = ?2, sandbox_domains = ?3, sandbox_write_paths = ?4,
                updated_at = ?5 WHERE id = ?1",
        rusqlite::params![
            project_id,
            i64::from(settings.enabled),
            serde_json::to_string(&domains).unwrap_or_else(|_| "[]".into()),
            serde_json::to_string(&paths).unwrap_or_else(|_| "[]".into()),
            crate::domain::now_utc()
        ],
    )?;
    if n == 0 {
        return Err(crate::error::AppError::NotFound {
            entity: "project",
            id: project_id.to_owned(),
        });
    }
    Ok(())
}

/// The `--settings` document that turns the sandbox on for one session.
pub fn sandbox_settings_document(settings: &SandboxSettings) -> serde_json::Value {
    serde_json::json!({
        "sandbox": {
            "enabled": true,
            // AAOP keeps every decision and its history (ADR-027).
            "autoAllowBashIfSandboxed": false,
            // Never run unsandboxed while the session claims a sandbox.
            "failIfUnavailable": true,
            "network": { "allowedDomains": settings.domains },
            "filesystem": { "allowWrite": settings.write_paths },
        }
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn pins_come_first_then_latest_activity() {
        let conn = crate::infrastructure::database::test_support::db();
        let mut ids = Vec::new();
        for name in ["alpha", "bravo", "charlie", "delta", "echo"] {
            let dir = tempfile::tempdir().expect("tmp").keep();
            let p = crate::application::projects::add(&conn, &dir.to_string_lossy()).expect("add");
            conn.execute("UPDATE projects SET name = ?2 WHERE id = ?1", [&p.id, name])
                .expect("name");
            ids.push(p.id);
        }
        let names = |conn: &Connection| -> Vec<String> {
            super::list(conn, false)
                .expect("list")
                .into_iter()
                .map(|p| p.name)
                .collect()
        };
        // No activity: by name.
        assert_eq!(names(&conn), ["alpha", "bravo", "charlie", "delta", "echo"]);
        // Activity: a task in delta, a newer session in bravo.
        conn.execute(
            "INSERT INTO tasks (id, project_id, title, objective, status, created_at, updated_at)
             VALUES ('t1', ?1, 't', 'o', 'running', '2026-12-01T00:00:00Z', '2026-12-20T00:00:00Z')",
            [&ids[3]],
        )
        .expect("task");
        conn.execute(
            "INSERT INTO agent_sessions (id, provider, project_id, origin, control_mode, status,
                 permission_bridge, capabilities_snapshot_json, created_at, updated_at, last_activity_at)
             VALUES ('s1', 'claude_code', ?1, 'managed', 'owned_process', 'running', 'none', '{}',
                 '2026-12-01T00:00:00Z', '2026-12-01T00:00:00Z', '2026-12-25T00:00:00Z')",
            [&ids[1]],
        )
        .expect("session");
        assert_eq!(names(&conn), ["bravo", "delta", "alpha", "charlie", "echo"]);
        let delta = super::get(&conn, &ids[3]).expect("get");
        assert_eq!(
            delta.last_activity_at.as_deref(),
            Some("2026-12-20T00:00:00Z")
        );
        // Pins: latest pin on top, at most three.
        for id in [&ids[4], &ids[0], &ids[2]] {
            super::set_pinned(&conn, id, true).expect("pin");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert_eq!(names(&conn), ["charlie", "alpha", "echo", "bravo", "delta"]);
        let err = super::set_pinned(&conn, &ids[1], true).expect_err("fourth");
        assert!(err.to_string().contains("up to 3"), "{err}");
        // Pinning a pinned one again is allowed and moves it up.
        super::set_pinned(&conn, &ids[4], true).expect("repin");
        assert_eq!(names(&conn)[0], "echo");
        super::set_pinned(&conn, &ids[0], false).expect("unpin");
        super::set_pinned(&conn, &ids[1], true).expect("now fits");
        assert_eq!(names(&conn), ["bravo", "echo", "charlie", "delta", "alpha"]);
    }

    #[test]
    fn sandbox_settings_default_off_and_are_checked() {
        let conn = crate::infrastructure::database::test_support::db();
        let dir = tempfile::tempdir().expect("tmp");
        let project = crate::application::projects::add(&conn, &dir.path().to_string_lossy())
            .expect("project");
        let s = super::sandbox(&conn, &project.id).expect("read");
        assert!(!s.enabled);
        assert_eq!(s.domains, ["registry.npmjs.org"]);
        assert_eq!(s.write_paths, ["~/.npm"]);
        let on = super::SandboxSettings {
            enabled: true,
            domains: vec![
                " registry.npmjs.org ".into(),
                "".into(),
                "*.expo.dev".into(),
                "registry.npmjs.org".into(),
            ],
            write_paths: vec!["~/.npm".into(), "~/Library/Caches/expo".into()],
        };
        super::set_sandbox(&conn, &project.id, &on).expect("set");
        let s = super::sandbox(&conn, &project.id).expect("read");
        assert!(s.enabled);
        assert_eq!(s.domains, ["registry.npmjs.org", "*.expo.dev"]);
        for bad_domain in ["https://e.com", "*", "e.com/x"] {
            let mut bad = on.clone();
            bad.domains = vec![bad_domain.into()];
            assert!(
                super::set_sandbox(&conn, &project.id, &bad).is_err(),
                "{bad_domain}"
            );
        }
        for bad_path in ["relative/dir", "~", "/", "~/x/../.."] {
            let mut bad = on.clone();
            bad.write_paths = vec![bad_path.into()];
            assert!(
                super::set_sandbox(&conn, &project.id, &bad).is_err(),
                "{bad_path}"
            );
        }
        let doc = super::sandbox_settings_document(&s);
        assert_eq!(doc["sandbox"]["enabled"], true);
        assert_eq!(doc["sandbox"]["autoAllowBashIfSandboxed"], false);
        assert_eq!(doc["sandbox"]["failIfUnavailable"], true);
        assert_eq!(doc["sandbox"]["network"]["allowedDomains"][1], "*.expo.dev");
    }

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
