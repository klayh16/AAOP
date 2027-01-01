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
    run_env(cwd, args, timeout, &[])
}

fn run_env(
    cwd: &Path,
    args: &[&str],
    timeout: Duration,
    extra_env: &[(OsString, OsString)],
) -> AppResult<CommandOutput> {
    let mut argv: Vec<OsString> = vec!["-c".into(), "core.quotepath=off".into()];
    argv.extend(args.iter().map(OsString::from));
    // Never prompt for credentials; never take optional locks that could block the user.
    let mut env: Vec<(OsString, OsString)> = vec![
        ("GIT_TERMINAL_PROMPT".into(), "0".into()),
        ("GIT_OPTIONAL_LOCKS".into(), "0".into()),
    ];
    env.extend(extra_env.iter().cloned());
    run_command(&CommandSpec {
        executable: &executable(),
        args: &argv,
        cwd: Some(cwd),
        env_overrides: &env,
        timeout,
        capture_stderr: true,
    })
}

fn run_ok(cwd: &Path, args: &[&str], timeout: Duration) -> AppResult<String> {
    run_ok_env(cwd, args, timeout, &[])
}

fn run_ok_env(
    cwd: &Path,
    args: &[&str],
    timeout: Duration,
    extra_env: &[(OsString, OsString)],
) -> AppResult<String> {
    let out = run_env(cwd, args, timeout, extra_env)?;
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

/// The object `rev` names, as a full hash.
pub fn rev_parse(repo: &Path, rev: &str) -> AppResult<String> {
    Ok(
        run_ok(repo, &["rev-parse", "--verify", "--quiet", rev], QUICK)?
            .trim()
            .to_owned(),
    )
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

/// Adds a worktree on a branch that already exists (a task launched again after its worktree
/// was removed).
pub fn worktree_add_existing(repo: &Path, path: &Path, branch: &str) -> AppResult<()> {
    let path = path
        .to_str()
        .ok_or_else(|| AppError::Git("worktree path is not valid UTF-8".into()))?;
    run_ok(repo, &["worktree", "add", path, branch], CHECKOUT)?;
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

/// Author and committer for commits AAOP makes (plan snapshots and merges): the repository's own
/// identity when one is configured, otherwise "AAOP".
fn commit_identity(dir: &Path) -> AppResult<Vec<(OsString, OsString)>> {
    let email = run(dir, &["config", "user.email"], QUICK)?;
    if email.success && !email.stdout.trim().is_empty() {
        return Ok(Vec::new());
    }
    Ok(vec![
        ("GIT_AUTHOR_NAME".into(), "AAOP".into()),
        ("GIT_AUTHOR_EMAIL".into(), "aaop@localhost".into()),
        ("GIT_COMMITTER_NAME".into(), "AAOP".into()),
        ("GIT_COMMITTER_EMAIL".into(), "aaop@localhost".into()),
    ])
}

/// The tree the worktree's files would make as a commit: tracked changes plus new files that
/// are not caches (ADR-023), staged in a temporary index so the worktree's own is untouched.
pub fn worktree_tree(worktree: &Path) -> AppResult<String> {
    let index = std::env::temp_dir().join(format!("aaop-index-{}", uuid::Uuid::new_v4()));
    let env = [("GIT_INDEX_FILE".into(), index.clone().into_os_string())];
    let result = (|| -> AppResult<String> {
        run_ok_env(worktree, &["read-tree", "HEAD"], QUICK, &env)?;
        run_ok_env(worktree, &["add", "-u", "--", "."], CHECKOUT, &env)?;
        let new_files = new_files(worktree)?;
        if !new_files.trim_matches('\0').is_empty() {
            let list = index.with_extension("paths");
            std::fs::write(&list, new_files.as_bytes())
                .map_err(|e| AppError::Git(format!("cannot write the file list: {e}")))?;
            let list_arg = format!("--pathspec-from-file={}", list.to_string_lossy());
            let added = run_ok_env(
                worktree,
                &["add", &list_arg, "--pathspec-file-nul"],
                CHECKOUT,
                &env,
            );
            let _ = std::fs::remove_file(&list);
            added?;
        }
        Ok(run_ok_env(worktree, &["write-tree"], QUICK, &env)?
            .trim()
            .to_owned())
    })();
    let _ = std::fs::remove_file(&index);
    result
}

/// New files that are neither ignored nor caches, NUL-separated.
fn new_files(worktree: &Path) -> AppResult<String> {
    let excludes = crate::infrastructure::generated::exclude_args();
    let mut ls = vec!["ls-files", "--others", "--exclude-standard", "-z"];
    ls.extend(excludes.iter().map(String::as_str));
    run_ok(worktree, &ls, CHECKOUT)
}

/// Records the worktree's state as a commit on top of HEAD (HEAD itself when nothing changed)
/// and points `ref_name` at it. The worktree, its index and its branch are not touched.
pub fn snapshot_commit(worktree: &Path, message: &str, ref_name: &str) -> AppResult<String> {
    let head = head(worktree)?;
    let tree = worktree_tree(worktree)?;
    let head_tree = run_ok(worktree, &["rev-parse", "HEAD^{tree}"], QUICK)?
        .trim()
        .to_owned();
    let commit = if tree == head_tree {
        head
    } else {
        let identity = commit_identity(worktree)?;
        run_ok_env(
            worktree,
            &["commit-tree", &tree, "-p", &head, "-m", message],
            QUICK,
            &identity,
        )?
        .trim()
        .to_owned()
    };
    run_ok(worktree, &["update-ref", ref_name, &commit], QUICK)?;
    Ok(commit)
}

/// Makes a merged snapshot the commit of the worktree's own branch (ADR-030): the branch moves
/// from `expected_head` to `snapshot` and the index follows; files on disk are not touched.
/// Returns false, changing nothing, when the branch is not checked out there or has moved.
pub fn adopt_snapshot(
    worktree: &Path,
    branch: &str,
    snapshot: &str,
    expected_head: &str,
) -> AppResult<bool> {
    if snapshot == expected_head {
        return Ok(false);
    }
    let refname = format!("refs/heads/{branch}");
    let current = run(worktree, &["symbolic-ref", "-q", "HEAD"], QUICK)?;
    if !current.success || current.stdout.trim() != refname {
        return Ok(false);
    }
    let moved = run(
        worktree,
        &[
            "update-ref",
            "-m",
            "AAOP: merged step",
            &refname,
            snapshot,
            expected_head,
        ],
        QUICK,
    )?;
    if !moved.success {
        return Ok(false);
    }
    run_ok(worktree, &["reset", "-q"], CHECKOUT)?;
    Ok(true)
}

/// Commits on `branch` that none of `elsewhere` (refs or commits) contains.
pub fn unique_commits(repo: &Path, branch: &str, elsewhere: &[&str]) -> AppResult<usize> {
    let refname = format!("refs/heads/{branch}");
    let mut args = vec!["rev-list".to_owned(), "--count".to_owned(), refname];
    args.extend(
        elsewhere
            .iter()
            .filter(|e| !e.is_empty())
            .map(|e| format!("^{e}")),
    );
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    Ok(run_ok(repo, &args, QUICK)?
        .trim()
        .parse()
        .unwrap_or(usize::MAX))
}

/// Deletes a branch that is no longer checked out anywhere.
pub fn delete_branch(repo: &Path, branch: &str) -> AppResult<()> {
    run_ok(repo, &["branch", "-D", "--", branch], QUICK)?;
    Ok(())
}

/// Uncommitted changes, without caches (ADR-023): changed tracked files plus new files.
pub fn changes_without_caches(worktree: &Path) -> AppResult<usize> {
    let tracked = run_ok(
        worktree,
        &["status", "--porcelain", "--untracked-files=no"],
        QUICK,
    )?
    .lines()
    .filter(|l| !l.trim().is_empty())
    .count();
    let new = new_files(worktree)?
        .split('\0')
        .filter(|f| !f.is_empty())
        .count();
    Ok(tracked + new)
}

/// Creates a repository in `dir` on branch `main` whose first commit holds a starter
/// `.gitignore` (caches and secrets), so worktrees can branch from it (a new project, ADR-022,
/// ADR-023).
pub fn init_repo(dir: &Path) -> AppResult<String> {
    run_ok(dir, &["init", "-q", "-b", "main"], QUICK)?;
    std::fs::write(
        dir.join(".gitignore"),
        crate::infrastructure::generated::starter_gitignore(),
    )
    .map_err(|e| AppError::Git(format!("cannot write .gitignore: {e}")))?;
    run_ok(dir, &["add", "--", ".gitignore"], QUICK)?;
    let identity = commit_identity(dir)?;
    run_ok_env(
        dir,
        &["commit", "-q", "-m", "Initial commit"],
        QUICK,
        &identity,
    )?;
    head(dir)
}

/// Stages `paths` (relative to `worktree`) and commits them on the checked-out branch.
pub fn commit_paths(worktree: &Path, paths: &[&str], message: &str) -> AppResult<String> {
    let mut add = vec!["add", "--"];
    add.extend_from_slice(paths);
    run_ok(worktree, &add, QUICK)?;
    let identity = commit_identity(worktree)?;
    run_ok_env(worktree, &["commit", "-q", "-m", message], QUICK, &identity)?;
    head(worktree)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MergeOutcome {
    Merged(String),
    /// The merge was aborted; these files conflicted.
    Conflict(Vec<String>),
}

/// Merges `commit` into the checked-out branch of `worktree` with a merge commit. On a conflict
/// the merge is aborted, so the branch is unchanged.
pub fn merge_no_ff(worktree: &Path, commit: &str, message: &str) -> AppResult<MergeOutcome> {
    let identity = commit_identity(worktree)?;
    let out = run_env(
        worktree,
        &["merge", "--no-ff", "--no-edit", "-m", message, commit],
        CHECKOUT,
        &identity,
    )?;
    if out.timed_out {
        let _ = run(worktree, &["merge", "--abort"], QUICK);
        return Err(AppError::Git("git merge timed out".into()));
    }
    if out.success {
        return Ok(MergeOutcome::Merged(head(worktree)?));
    }
    let conflicted: Vec<String> =
        run(worktree, &["diff", "--name-only", "--diff-filter=U"], QUICK)?
            .stdout
            .lines()
            .map(str::to_owned)
            .collect();
    let aborted = run(worktree, &["merge", "--abort"], QUICK)?;
    if conflicted.is_empty() {
        return Err(AppError::Git(format!(
            "git merge failed: {}",
            out.stderr.trim()
        )));
    }
    if !aborted.success {
        return Err(AppError::Git(format!(
            "could not abort the conflicted merge: {}",
            aborted.stderr.trim()
        )));
    }
    Ok(MergeOutcome::Conflict(conflicted))
}

#[cfg(test)]
mod plan_git_tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .output()
            .expect("git");
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    }

    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("tmp");
        let p = dir.path();
        git(p, &["init", "-q", "-b", "main"]);
        git(p, &["config", "user.email", "fixture@example.invalid"]);
        git(p, &["config", "user.name", "fixture"]);
        git(p, &["config", "core.excludesFile", "/dev/null"]);
        std::fs::write(p.join("README.md"), "hi\n").expect("readme");
        std::fs::write(p.join(".gitignore"), "ignored.txt\n").expect("ignore");
        git(p, &["add", "."]);
        git(p, &["commit", "-q", "-m", "init"]);
        dir
    }

    #[test]
    fn a_snapshot_records_the_files_without_touching_the_worktree() {
        let dir = repo();
        let p = dir.path();
        std::fs::write(p.join("README.md"), "changed\n").expect("edit");
        std::fs::write(p.join("new.txt"), "new\n").expect("new");
        std::fs::write(p.join("ignored.txt"), "secret\n").expect("ignored");
        let head_before = head(p).expect("head");
        let status_before = status(p).expect("status");
        let fingerprint_before =
            crate::infrastructure::fingerprint::of_git_worktree(p).expect("fp");

        let snap = snapshot_commit(p, "snapshot", "refs/aaop/test/snap").expect("snapshot");
        assert_ne!(snap, head_before);
        assert_eq!(head(p).expect("head"), head_before, "HEAD unchanged");
        assert_eq!(
            status(p).expect("status"),
            status_before,
            "index and files unchanged"
        );
        assert_eq!(
            crate::infrastructure::fingerprint::of_git_worktree(p)
                .expect("fp")
                .value,
            fingerprint_before.value,
            "verification evidence stays valid"
        );
        assert_eq!(git(p, &["show", &format!("{snap}:new.txt")]), "new");
        assert_eq!(git(p, &["show", &format!("{snap}:README.md")]), "changed");
        assert!(
            Command::new("git")
                .args(["cat-file", "-e", &format!("{snap}:ignored.txt")])
                .current_dir(p)
                .status()
                .map(|s| !s.success())
                .unwrap_or(false),
            "ignored files stay out"
        );
        assert_eq!(git(p, &["rev-parse", "refs/aaop/test/snap"]), snap);

        // Nothing changed: the snapshot is HEAD itself.
        let clean = repo();
        let h = head(clean.path()).expect("head");
        assert_eq!(
            snapshot_commit(clean.path(), "s", "refs/aaop/test/clean").expect("snap"),
            h
        );
    }

    #[test]
    fn a_snapshot_leaves_caches_out_and_keeps_real_changes() {
        let dir = repo();
        let p = dir.path();
        std::fs::write(p.join("README.md"), "edited\n").expect("edit");
        std::fs::create_dir_all(p.join("src")).expect("src");
        std::fs::write(p.join("src/app.py"), "x = 1\n").expect("new");
        std::fs::create_dir_all(p.join("src/__pycache__")).expect("cache");
        std::fs::write(p.join("src/__pycache__/app.cpython-314.pyc"), "bytecode").expect("pyc");
        std::fs::create_dir_all(p.join("node_modules/x")).expect("nm");
        std::fs::write(p.join("node_modules/x/i.js"), "1").expect("js");
        std::fs::write(p.join(".DS_Store"), "x").expect("ds");
        let snap = snapshot_commit(p, "s", "refs/aaop/test/caches").expect("snapshot");
        let files = git(p, &["ls-tree", "-r", "--name-only", &snap]);
        assert!(files.contains("src/app.py") && files.contains("README.md"));
        assert_eq!(git(p, &["show", &format!("{snap}:README.md")]), "edited");
        assert!(!files.contains("__pycache__"), "{files}");
        assert!(!files.contains("node_modules") && !files.contains(".DS_Store"));

        // Only caches changed: the snapshot is HEAD itself.
        let clean = repo();
        std::fs::write(clean.path().join(".DS_Store"), "x").expect("ds");
        let h = head(clean.path()).expect("head");
        assert_eq!(
            snapshot_commit(clean.path(), "s", "refs/aaop/test/only-caches").expect("snap"),
            h
        );
    }

    #[test]
    fn a_new_repository_starts_with_a_gitignore() {
        let dir = tempfile::tempdir().expect("tmp");
        init_repo(dir.path()).expect("init");
        let files = git(dir.path(), &["ls-tree", "-r", "--name-only", "HEAD"]);
        assert_eq!(files, ".gitignore");
        assert!(git(dir.path(), &["show", "HEAD:.gitignore"]).contains("__pycache__/"));
    }

    #[test]
    fn merges_cleanly_or_aborts_a_conflict() {
        let dir = repo();
        let p = dir.path();
        let base = head(p).expect("head");
        git(p, &["branch", "plan"]);
        // Worktrees live outside the repository (in AAOP's data folder).
        let outside = tempfile::tempdir().expect("tmp");
        let wt = outside.path().join("wt");
        git(
            p,
            &["worktree", "add", "-q", wt.to_str().expect("utf8"), "plan"],
        );
        std::fs::write(p.join("a.txt"), "a\n").expect("a");
        let a = snapshot_commit(p, "a", "refs/aaop/test/a").expect("a");
        let outcome = merge_no_ff(&wt, &a, "merge a").expect("merge");
        assert!(matches!(outcome, MergeOutcome::Merged(_)));
        assert_eq!(std::fs::read_to_string(wt.join("a.txt")).expect("a"), "a\n");

        // Two snapshots changing README differently from the same base conflict.
        std::fs::remove_file(p.join("a.txt")).expect("rm");
        std::fs::write(p.join("README.md"), "one\n").expect("one");
        let one = snapshot_commit(p, "one", "refs/aaop/test/one").expect("one");
        std::fs::write(p.join("README.md"), "two\n").expect("two");
        let two = snapshot_commit(p, "two", "refs/aaop/test/two").expect("two");
        assert!(matches!(
            merge_no_ff(&wt, &one, "merge one").expect("m"),
            MergeOutcome::Merged(_)
        ));
        let before = head(&wt).expect("head");
        assert_eq!(
            merge_no_ff(&wt, &two, "merge two").expect("m"),
            MergeOutcome::Conflict(vec!["README.md".into()])
        );
        assert_eq!(head(&wt).expect("head"), before, "the branch is unchanged");
        assert!(
            status(&wt).expect("status").is_empty(),
            "nothing left half-merged"
        );
        assert_eq!(
            git(p, &["rev-parse", "main"]),
            base,
            "main is never touched"
        );
    }
}
