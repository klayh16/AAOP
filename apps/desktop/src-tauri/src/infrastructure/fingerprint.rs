//! Artifact fingerprints (TDS §11.4): what exact version of the code a verification ran on.
//!
//! Git: hash of `HEAD`, of `git diff --binary HEAD` (staged + unstaged changes to tracked files)
//! and of every untracked, non-ignored file. Without Git: a bounded walk of the folder.

use std::ffi::OsString;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::{AppError, AppResult};
use crate::infrastructure::git;
use crate::infrastructure::process::{CommandSpec, run_command};

/// Files above this size are fingerprinted by size and modification time, and flagged.
pub const LARGE_FILE_BYTES: u64 = 5 * 1024 * 1024;
/// A folder walk (non-Git projects) stops after this many files and is marked partial.
pub const MAX_WALK_FILES: usize = 20_000;
const SKIP_DIRS: &[&str] = &[".git", "node_modules", "target", ".venv", "dist", "build"];
const GIT_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Fingerprint {
    /// What runs are bound to and compared by.
    pub value: String,
    /// Kept for diagnostics.
    pub head: Option<String>,
    pub diff_hash: Option<String>,
    pub untracked: Vec<FileEntry>,
    /// Some content was not fully hashed (large files, a cut-off walk or diff).
    pub partial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileEntry {
    pub path: String,
    pub hash: String,
    /// Hashed by size + mtime instead of content.
    pub large: bool,
}

impl Fingerprint {
    /// First 12 hex digits, for display.
    pub fn short(&self) -> &str {
        &self.value[..12.min(self.value.len())]
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn sha(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

fn hash_file(path: &Path) -> std::io::Result<(String, bool)> {
    let meta = std::fs::metadata(path)?;
    if meta.len() > LARGE_FILE_BYTES {
        let mtime = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        return Ok((
            sha(format!("large:{}:{mtime}", meta.len()).as_bytes()),
            true,
        ));
    }
    use std::io::Read;
    let mut hasher = Sha256::new();
    let mut file = std::fs::File::open(path)?;
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok((hex(&hasher.finalize()), false))
}

fn combine(head: Option<&str>, diff_hash: Option<&str>, files: &[FileEntry]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(b"aaop-fingerprint-v1\n");
    hasher.update(format!("head:{}\n", head.unwrap_or("")).as_bytes());
    hasher.update(format!("diff:{}\n", diff_hash.unwrap_or("")).as_bytes());
    for f in files {
        hasher.update(format!("file:{}:{}\n", f.path, f.hash).as_bytes());
    }
    hex(&hasher.finalize())
}

fn git_bytes(dir: &Path, args: &[&str]) -> AppResult<Vec<u8>> {
    let mut argv: Vec<OsString> = vec!["-c".into(), "core.quotepath=off".into()];
    argv.extend(args.iter().map(OsString::from));
    let out = run_command(&CommandSpec {
        executable: &git::executable(),
        args: &argv,
        cwd: Some(dir),
        env_overrides: &[("GIT_OPTIONAL_LOCKS".into(), "0".into())],
        timeout: GIT_TIMEOUT,
        capture_stderr: true,
    })?;
    if out.timed_out || !out.success {
        return Err(AppError::Git(format!(
            "git {} failed: {}",
            args.join(" "),
            out.stderr.trim()
        )));
    }
    Ok(out.stdout_bytes)
}

/// Fingerprint of a Git working tree.
pub fn of_git_worktree(dir: &Path) -> AppResult<Fingerprint> {
    let head = String::from_utf8_lossy(&git_bytes(dir, &["rev-parse", "HEAD"])?)
        .trim()
        .to_owned();
    let diff = git_bytes(
        dir,
        &["diff", "--binary", "--no-ext-diff", "--no-color", "HEAD"],
    )?;
    let mut partial = diff.len() as u64 >= 64 * 1024 * 1024;
    let diff_hash = sha(&diff);
    // Caches and other generated files are not part of the artifact (ADR-023).
    let excludes = crate::infrastructure::generated::exclude_args();
    let mut ls = vec!["ls-files", "--others", "--exclude-standard", "-z"];
    ls.extend(excludes.iter().map(String::as_str));
    let listing = git_bytes(dir, &ls)?;
    let mut names: Vec<String> = listing
        .split(|b| *b == 0)
        .filter(|n| !n.is_empty())
        .map(|n| String::from_utf8_lossy(n).into_owned())
        .collect();
    names.sort();
    let mut untracked = Vec::with_capacity(names.len());
    for name in names {
        // A file deleted between listing and reading is not part of the artifact.
        if let Ok((hash, large)) = hash_file(&dir.join(&name)) {
            partial |= large;
            untracked.push(FileEntry {
                path: name,
                hash,
                large,
            });
        }
    }
    Ok(Fingerprint {
        value: combine(Some(&head), Some(&diff_hash), &untracked),
        head: Some(head),
        diff_hash: Some(diff_hash),
        untracked,
        partial,
    })
}

/// Fingerprint of a plain folder: a bounded, deterministic walk (skips VCS and dependency
/// folders, does not follow symlinks).
pub fn of_folder(root: &Path) -> AppResult<Fingerprint> {
    let mut files = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    let mut partial = false;
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if kind.is_dir() {
                if !SKIP_DIRS.contains(&name.as_str())
                    && !crate::infrastructure::generated::GENERATED_DIRS.contains(&name.as_str())
                {
                    stack.push(entry.path());
                }
            } else if kind.is_file() && !crate::infrastructure::generated::is_generated_file(&name)
            {
                if files.len() >= MAX_WALK_FILES {
                    partial = true;
                    break;
                }
                let path = entry.path();
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .into_owned();
                if let Ok((hash, large)) = hash_file(&path) {
                    partial |= large;
                    files.push(FileEntry {
                        path: rel,
                        hash,
                        large,
                    });
                }
            }
        }
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Fingerprint {
        value: combine(None, None, &files),
        head: None,
        diff_hash: None,
        untracked: files,
        partial,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::git::test_repo;

    #[test]
    fn generated_files_do_not_change_the_fingerprint() {
        let dir = tempfile::tempdir().expect("tmp");
        let p = dir.path();
        for args in [
            vec!["init", "-q"],
            vec!["config", "user.email", "f@example.invalid"],
            vec!["config", "user.name", "f"],
            vec!["config", "core.excludesFile", "/dev/null"],
        ] {
            std::process::Command::new("git")
                .args(&args)
                .current_dir(p)
                .output()
                .expect("git");
        }
        std::fs::write(p.join("a.py"), "x = 1\n").expect("a");
        std::process::Command::new("git")
            .args(["add", "."])
            .current_dir(p)
            .output()
            .expect("add");
        std::process::Command::new("git")
            .args(["commit", "-qm", "i"])
            .current_dir(p)
            .output()
            .expect("commit");
        let before = of_git_worktree(p).expect("fp").value;
        std::fs::create_dir_all(p.join("__pycache__")).expect("dir");
        std::fs::write(p.join("__pycache__/a.cpython-314.pyc"), "bytecode").expect("pyc");
        std::fs::create_dir_all(p.join("node_modules/x")).expect("nm");
        std::fs::write(p.join("node_modules/x/i.js"), "1").expect("js");
        std::fs::write(p.join(".DS_Store"), "x").expect("ds");
        assert_eq!(
            of_git_worktree(p).expect("fp").value,
            before,
            "caches are not the artifact"
        );
        std::fs::write(p.join("b.py"), "y = 2\n").expect("b");
        assert_ne!(
            of_git_worktree(p).expect("fp").value,
            before,
            "real files still count"
        );

        let folder = tempfile::tempdir().expect("tmp");
        std::fs::write(folder.path().join("a.py"), "x").expect("a");
        let f_before = of_folder(folder.path()).expect("walk").value;
        std::fs::create_dir_all(folder.path().join("__pycache__")).expect("dir");
        std::fs::write(folder.path().join("__pycache__/a.pyc"), "b").expect("pyc");
        std::fs::write(folder.path().join(".DS_Store"), "x").expect("ds");
        assert_eq!(of_folder(folder.path()).expect("walk").value, f_before);
    }

    #[test]
    fn untracked_and_tracked_changes_change_the_fingerprint_but_ignored_files_do_not() {
        let dir = tempfile::tempdir().expect("tempdir");
        test_repo::init(dir.path());
        let base = of_git_worktree(dir.path()).expect("fp");
        assert_eq!(
            of_git_worktree(dir.path()).expect("again"),
            base,
            "deterministic"
        );

        std::fs::write(dir.path().join(".env"), "SECRET=1\n").expect("ignored");
        assert_eq!(
            of_git_worktree(dir.path()).expect("fp").value,
            base.value,
            "ignored files do not count"
        );

        std::fs::write(dir.path().join("new.txt"), "a\n").expect("untracked");
        let with_new = of_git_worktree(dir.path()).expect("fp");
        assert_ne!(with_new.value, base.value, "an untracked file changes it");
        assert_eq!(with_new.untracked[0].path, "new.txt");

        std::fs::write(dir.path().join("new.txt"), "b\n").expect("edit untracked");
        assert_ne!(
            of_git_worktree(dir.path()).expect("fp").value,
            with_new.value
        );

        std::fs::remove_file(dir.path().join("new.txt")).expect("rm");
        std::fs::write(dir.path().join("README.md"), "changed\n").expect("tracked");
        assert_ne!(
            of_git_worktree(dir.path()).expect("fp").value,
            base.value,
            "a tracked edit changes it"
        );
    }

    #[test]
    fn large_files_are_flagged() {
        let dir = tempfile::tempdir().expect("tempdir");
        test_repo::init(dir.path());
        let big = std::fs::File::create(dir.path().join("big.bin")).expect("create");
        big.set_len(LARGE_FILE_BYTES + 1).expect("size");
        let fp = of_git_worktree(dir.path()).expect("fp");
        assert!(fp.partial);
        assert!(fp.untracked.iter().any(|f| f.path == "big.bin" && f.large));
    }

    #[test]
    fn folder_walk_is_deterministic_and_skips_dependency_folders() {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("src")).expect("src");
        std::fs::create_dir_all(dir.path().join("node_modules/x")).expect("nm");
        std::fs::write(dir.path().join("src/a.txt"), "a").expect("a");
        let first = of_folder(dir.path()).expect("fp");
        std::fs::write(dir.path().join("node_modules/x/y.js"), "y").expect("dep");
        assert_eq!(of_folder(dir.path()).expect("fp").value, first.value);
        std::fs::write(dir.path().join("src/a.txt"), "b").expect("edit");
        assert_ne!(of_folder(dir.path()).expect("fp").value, first.value);
    }
}
