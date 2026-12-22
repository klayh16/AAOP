//! Git through its CLI with explicit argument vectors (TDS §3.1, ADR-011, ADR-013).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Serialize;

use crate::error::{AppError, AppResult};
use crate::infrastructure::process::{CommandOutput, CommandSpec, run_command};

const QUICK: Duration = Duration::from_secs(60);
/// `worktree add` checks out the whole tree; large repositories take a while.
const CHECKOUT: Duration = Duration::from_secs(600);
/// Untracked files shown in full in the diff; the rest are listed only.
const MAX_UNTRACKED_IN_PATCH: usize = 200;
pub const MAX_PATCH_BYTES: usize = 2 * 1024 * 1024;

/// First `git` found in the usual locations (a GUI app has a minimal PATH).
pub fn executable() -> PathBuf {
    [
        "/opt/homebrew/bin/git",
        "/usr/local/bin/git",
        "/usr/bin/git",
    ]
    .iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
    .unwrap_or_else(|| PathBuf::from("/usr/bin/git"))
}

fn run(cwd: &Path, args: &[&str], timeout: Duration) -> AppResult<CommandOutput> {
    let mut argv: Vec<OsString> = vec!["-c".into(), "core.quotepath=off".into()];
    argv.extend(args.iter().map(OsString::from));
    run_command(&CommandSpec {
        executable: &executable(),
        args: &argv,
        cwd: Some(cwd),
        // Never prompt for credentials; never take optional locks that could block the user.
        env_overrides: &[
            ("GIT_TERMINAL_PROMPT".into(), "0".into()),
            ("GIT_OPTIONAL_LOCKS".into(), "0".into()),
        ],
        timeout,
        capture_stderr: true,
    })
}

fn run_ok(cwd: &Path, args: &[&str], timeout: Duration) -> AppResult<String> {
    let out = run(cwd, args, timeout)?;
    if out.timed_out {
        return Err(AppError::Git(format!("git {} timed out", args.join(" "))));
    }
    if !out.success {
        return Err(AppError::Git(format!(
            "git {} failed: {}",
            args.first().copied().unwrap_or(""),
            out.stderr.trim()
        )));
    }
    Ok(out.stdout)
}

/// Whether `relative` is ignored by Git in `repo` (`.gitignore`, `info/exclude` or the global
/// excludes file).
pub fn is_ignored(repo: &Path, relative: &str) -> AppResult<bool> {
    let out = run(
        repo,
        &["check-ignore", "-q", "--", relative],
        Duration::from_secs(10),
    )?;
    Ok(out.success)
}

/// The repository's `info/exclude` path (works in linked worktrees too).
pub fn exclude_file(repo: &Path) -> AppResult<std::path::PathBuf> {
    let path = run_ok(
        repo,
        &["rev-parse", "--git-path", "info/exclude"],
        Duration::from_secs(10),
    )?;
    let path = std::path::PathBuf::from(path.trim());
    Ok(if path.is_absolute() {
        path
    } else {
        repo.join(path)
    })
}

pub fn head(repo: &Path) -> AppResult<String> {
    Ok(run_ok(repo, &["rev-parse", "HEAD"], QUICK)?
        .trim()
        .to_owned())
}

pub fn worktree_add(repo: &Path, path: &Path, branch: &str, base: &str) -> AppResult<()> {
    let path = path
        .to_str()
        .ok_or_else(|| AppError::Git("worktree path is not valid UTF-8".into()))?;
    run_ok(
        repo,
        &["worktree", "add", "-b", branch, path, base],
        CHECKOUT,
    )?;
    Ok(())
}

pub fn worktree_remove(repo: &Path, path: &Path, force: bool) -> AppResult<()> {
    let path = path
        .to_str()
        .ok_or_else(|| AppError::Git("worktree path is not valid UTF-8".into()))?;
    let mut args = vec!["worktree", "remove"];
    if force {
        args.push("--force");
    }
    args.push(path);
    run_ok(repo, &args, QUICK)?;
    Ok(())
}

/// `git status --porcelain` lines (modified, staged and untracked, not ignored).
pub fn status(dir: &Path) -> AppResult<Vec<String>> {
    Ok(run_ok(dir, &["status", "--porcelain"], QUICK)?
        .lines()
        .map(str::to_owned)
        .collect())
}

pub fn branch_exists(repo: &Path, branch: &str) -> AppResult<bool> {
    let refname = format!("refs/heads/{branch}");
    Ok(run(repo, &["rev-parse", "--verify", "--quiet", &refname], QUICK)?.success)
}

pub fn commit_count(repo: &Path, rev: &str) -> AppResult<u64> {
    run_ok(repo, &["rev-list", "--count", rev], QUICK)?
        .trim()
        .parse()
        .map_err(|_| AppError::Git("unexpected rev-list output".into()))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiffFile {
    pub path: String,
    /// `added`, `modified`, `deleted`, `renamed`, `copied`, `type_changed` or `untracked`.
    pub status: String,
    /// `None` for binary files.
    pub additions: Option<u64>,
    pub deletions: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diff {
    pub base_ref: String,
    pub files: Vec<DiffFile>,
    pub patch: String,
    /// The patch was cut at `MAX_PATCH_BYTES`, or untracked files were listed without content.
    pub truncated: bool,
}

/// Working tree against `base`: tracked changes (committed, staged or not) plus untracked,
/// non-ignored files. Read-only: nothing is staged or committed.
pub fn diff(dir: &Path, base: &str) -> AppResult<Diff> {
    let mut files: Vec<DiffFile> = Vec::new();
    let statuses = run_ok(dir, &["diff", "--name-status", "--no-renames", base], QUICK)?;
    let numstat = run_ok(dir, &["diff", "--numstat", "--no-renames", base], QUICK)?;
    for (status_line, num_line) in statuses.lines().zip(numstat.lines()) {
        let mut status_parts = status_line.splitn(2, '\t');
        let code = status_parts.next().unwrap_or("");
        let path = status_parts.next().unwrap_or("").to_owned();
        let mut nums = num_line.splitn(3, '\t');
        let additions = nums.next().and_then(|n| n.parse().ok());
        let deletions = nums.next().and_then(|n| n.parse().ok());
        files.push(DiffFile {
            path,
            status: status_name(code).into(),
            additions,
            deletions,
        });
    }
    let mut patch = run_ok(
        dir,
        &["diff", "--no-color", "--no-ext-diff", "--no-renames", base],
        QUICK,
    )?;
    let mut truncated = false;

    let untracked = run_ok(
        dir,
        &["ls-files", "--others", "--exclude-standard", "-z"],
        QUICK,
    )?;
    for (index, path) in untracked.split('\0').filter(|p| !p.is_empty()).enumerate() {
        let bytes = std::fs::read(dir.join(path)).unwrap_or_default();
        let binary = bytes.contains(&0);
        let lines = if binary {
            None
        } else {
            Some(
                bytes.iter().filter(|b| **b == b'\n').count() as u64
                    + u64::from(!bytes.is_empty() && !bytes.ends_with(b"\n")),
            )
        };
        files.push(DiffFile {
            path: path.to_owned(),
            status: "untracked".into(),
            additions: lines,
            deletions: lines.map(|_| 0),
        });
        if index >= MAX_UNTRACKED_IN_PATCH || patch.len() >= MAX_PATCH_BYTES {
            truncated = true;
            continue;
        }
        // `--no-index` exits 1 when the files differ, which is always the case here.
        let out = run(
            dir,
            &[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-index",
                "--",
                "/dev/null",
                path,
            ],
            QUICK,
        )?;
        if out.timed_out || out.exit_code.is_some_and(|c| c > 1) {
            return Err(AppError::Git(format!(
                "git diff failed for {path}: {}",
                out.stderr.trim()
            )));
        }
        patch.push_str(&out.stdout);
    }
    if patch.len() > MAX_PATCH_BYTES {
        let mut cut = MAX_PATCH_BYTES;
        while !patch.is_char_boundary(cut) {
            cut -= 1;
        }
        patch.truncate(cut);
        truncated = true;
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Diff {
        base_ref: base.to_owned(),
        files,
        patch,
        truncated,
    })
}

fn status_name(code: &str) -> &'static str {
    match code.chars().next() {
        Some('A') => "added",
        Some('M') => "modified",
        Some('D') => "deleted",
        Some('R') => "renamed",
        Some('C') => "copied",
        Some('T') => "type_changed",
        _ => "modified",
    }
}

#[cfg(test)]
pub(crate) mod test_repo {
    use super::*;

    /// A repository with one commit, using a local identity (never the user's).
    pub fn init(dir: &Path) {
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec!["config", "user.email", "fixture@example.invalid"],
            vec!["config", "user.name", "fixture"],
            vec!["config", "commit.gpgsign", "false"],
        ] {
            run_ok(dir, &args, QUICK).expect("git setup");
        }
        std::fs::write(dir.join("README.md"), "hello\n").expect("write");
        std::fs::write(dir.join(".gitignore"), ".env\n").expect("write");
        run_ok(dir, &["add", "."], QUICK).expect("add");
        run_ok(dir, &["commit", "-q", "-m", "init"], QUICK).expect("commit");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn worktree_diff_includes_untracked_and_creates_no_commit() {
        let dir = tempfile::tempdir().expect("tempdir");
        let repo = dir.path().join("repo");
        std::fs::create_dir(&repo).expect("mkdir");
        test_repo::init(&repo);
        let base = head(&repo).expect("head");
        let wt = dir.path().join("wt");
        worktree_add(&repo, &wt, "aaop/test-123456", &base).expect("add");
        assert!(branch_exists(&repo, "aaop/test-123456").expect("branch"));

        std::fs::write(wt.join("README.md"), "hello\nworld\n").expect("modify");
        std::fs::write(wt.join("new.txt"), "a\nb\nc\n").expect("untracked");
        std::fs::write(wt.join(".env"), "SECRET=1\n").expect("ignored");

        let d = diff(&wt, &base).expect("diff");
        let summary: Vec<(&str, &str, Option<u64>)> = d
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.status.as_str(), f.additions))
            .collect();
        assert_eq!(
            summary,
            [
                ("README.md", "modified", Some(1)),
                ("new.txt", "untracked", Some(3))
            ]
        );
        assert!(d.patch.contains("+world"));
        assert!(d.patch.contains("+++ b/new.txt"));
        assert!(
            !d.patch.contains("SECRET"),
            "ignored files are not part of the diff"
        );
        assert_eq!(
            commit_count(&repo, "--all").expect("count"),
            1,
            "no commit created"
        );

        assert_eq!(status(&wt).expect("status").len(), 2);
        assert!(
            worktree_remove(&repo, &wt, false).is_err(),
            "dirty worktree is refused"
        );
        worktree_remove(&repo, &wt, true).expect("force remove");
        assert!(!wt.exists());
        assert!(branch_exists(&repo, "aaop/test-123456").expect("branch kept"));
    }

    #[test]
    fn errors_are_git_errors() {
        let dir = tempfile::tempdir().expect("tempdir");
        assert_eq!(
            head(dir.path()).expect_err("not a repo").code(),
            "git_error"
        );
    }
}
