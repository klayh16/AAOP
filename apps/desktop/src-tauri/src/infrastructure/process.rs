//! Process launch and control (TDS §8.1, §12.2, ADR-011, ADR-015).
//!
//! Every process is an executable plus an argument vector. No shell is ever involved.

use std::ffi::{OsStr, OsString};
use std::fs::OpenOptions;
use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{DateTime, SecondsFormat, Utc};
use nix::errno::Errno;
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System};

use crate::error::{AppError, AppResult};

/// A detached provider launch (TDS §8.1).
#[derive(Debug, Clone)]
pub struct ProcessLaunchSpec {
    pub executable: PathBuf,
    pub args: Vec<OsString>,
    pub cwd: PathBuf,
    /// Added to the inherited environment. Values are never logged.
    pub env_overrides: Vec<(OsString, OsString)>,
    pub stdout_file: PathBuf,
    pub stderr_file: PathBuf,
}

/// Identity of a launched process. PID alone is not trusted: PIDs are reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProcessIdentity {
    pub pid: u32,
    /// Seconds since the Unix epoch, as the OS reports it; `None` if it could not be read.
    pub start_time: Option<u64>,
}

impl ProcessIdentity {
    pub fn started_at_rfc3339(&self) -> Option<String> {
        let secs = i64::try_from(self.start_time?).ok()?;
        DateTime::<Utc>::from_timestamp(secs, 0)
            .map(|t| t.to_rfc3339_opts(SecondsFormat::Millis, true))
    }

    pub fn from_record(pid: i64, started_at: Option<&str>) -> Option<Self> {
        let pid = u32::try_from(pid).ok()?;
        let start_time = started_at
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .and_then(|t| u64::try_from(t.timestamp()).ok());
        Some(Self { pid, start_time })
    }
}

/// Exit status shared between the reaper thread and the session watcher.
/// `None` while running; `Some(code)` once reaped (`code` is `None` when killed by a signal).
pub type ExitSlot = Arc<Mutex<Option<Option<i32>>>>;

pub struct SpawnedProcess {
    pub identity: ProcessIdentity,
    /// Equal to the PID: the child leads a new process group.
    pub process_group_id: u32,
    pub exit: ExitSlot,
}

/// Spawns the process detached from AAOP: stdin is null, stdout/stderr go straight to files,
/// and it leads its own process group, so it keeps running if AAOP quits or crashes.
pub fn spawn_detached(spec: &ProcessLaunchSpec) -> AppResult<SpawnedProcess> {
    let open = |path: &Path| {
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .map_err(|e| AppError::Process(format!("cannot open {}: {e}", path.display())))
    };
    let stdout = open(&spec.stdout_file)?;
    let stderr = open(&spec.stderr_file)?;
    let mut command = Command::new(&spec.executable);
    command
        .args(&spec.args)
        .current_dir(&spec.cwd)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr)
        .process_group(0);
    for (key, value) in &spec.env_overrides {
        command.env(key, value);
    }
    let child = command.spawn().map_err(|e| {
        AppError::Process(format!(
            "could not start {}: {e}",
            spec.executable.display()
        ))
    })?;
    let pid = child.id();
    let identity = ProcessIdentity {
        pid,
        start_time: read_start_time(pid),
    };
    let exit: ExitSlot = Arc::new(Mutex::new(None));
    spawn_reaper(child, Arc::clone(&exit));
    Ok(SpawnedProcess {
        identity,
        process_group_id: pid,
        exit,
    })
}

/// Waits for the child on its own thread so it never lingers as a zombie, and records its exit
/// code. If AAOP quits first, the child is re-parented and the code is unknown.
fn spawn_reaper(mut child: Child, slot: ExitSlot) {
    std::thread::spawn(move || {
        let code = child.wait().ok().and_then(|status| status.code());
        if let Ok(mut guard) = slot.lock() {
            *guard = Some(code);
        }
    });
}

fn read_start_time(pid: u32) -> Option<u64> {
    let mut system = System::new().ok()?;
    let pids = [sysinfo::Pid::from_u32(pid)];
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing(),
    );
    system.process(pids[0]).map(|p| p.start_time())
}

/// True when a live (non-zombie) process with this PID and start time exists.
pub fn is_alive(identity: ProcessIdentity) -> bool {
    let Ok(mut system) = System::new() else {
        return false;
    };
    let pids = [sysinfo::Pid::from_u32(identity.pid)];
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&pids),
        true,
        ProcessRefreshKind::nothing(),
    );
    match system.process(pids[0]) {
        None => false,
        Some(p) if matches!(p.status(), ProcessStatus::Zombie | ProcessStatus::Dead) => false,
        Some(p) => identity.start_time.is_none_or(|t| t == p.start_time()),
    }
}

/// True while any process in the group exists.
pub fn group_exists(process_group_id: u32) -> bool {
    let Ok(raw) = i32::try_from(process_group_id) else {
        return false;
    };
    !matches!(killpg(Pid::from_raw(raw), None), Err(Errno::ESRCH))
}

pub fn signal_group(process_group_id: u32, signal: Signal) -> AppResult<()> {
    let raw = i32::try_from(process_group_id)
        .map_err(|_| AppError::Process("invalid process group id".into()))?;
    match killpg(Pid::from_raw(raw), signal) {
        Ok(()) | Err(Errno::ESRCH) => Ok(()),
        Err(e) => Err(AppError::Process(format!(
            "could not signal process group {process_group_id}: {e}"
        ))),
    }
}

/// How a stop request ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopOutcome {
    Graceful,
    Forced,
    AlreadyGone,
    StillRunning,
}

impl StopOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Graceful => "graceful",
            Self::Forced => "forced",
            Self::AlreadyGone => "already_gone",
            Self::StillRunning => "still_running",
        }
    }
}

/// SIGTERM to the group, wait `grace`, then SIGKILL and wait again (TDS §12.2). The caller has
/// already checked the leader's identity.
pub fn stop_group(process_group_id: u32, grace: Duration) -> AppResult<StopOutcome> {
    if !group_exists(process_group_id) {
        return Ok(StopOutcome::AlreadyGone);
    }
    signal_group(process_group_id, Signal::SIGTERM)?;
    if wait_until_gone(process_group_id, grace) {
        return Ok(StopOutcome::Graceful);
    }
    signal_group(process_group_id, Signal::SIGKILL)?;
    if wait_until_gone(process_group_id, Duration::from_secs(3)) {
        Ok(StopOutcome::Forced)
    } else {
        Ok(StopOutcome::StillRunning)
    }
}

fn wait_until_gone(process_group_id: u32, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !group_exists(process_group_id) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    !group_exists(process_group_id)
}

/// Output of a short probe command.
#[derive(Debug, Clone)]
pub struct ProbeOutput {
    pub success: bool,
    pub exit_code: Option<i32>,
    pub stdout: String,
}

/// Runs a short command (e.g. `--version`) with a timeout. stdout is captured; stderr is
/// discarded so nothing the tool prints about its environment is kept.
pub fn run_with_timeout<S: AsRef<OsStr>>(
    executable: &Path,
    args: &[S],
    timeout: Duration,
) -> AppResult<ProbeOutput> {
    let mut child = Command::new(executable)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| AppError::Process(format!("could not run {}: {e}", executable.display())))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| AppError::Process("no stdout pipe".into()))?;
    // Read on a thread so a large output cannot fill the pipe and block the child.
    let reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout.by_ref().take(1024 * 1024).read_to_end(&mut buf);
        buf
    });
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(AppError::Process(format!(
                    "{} did not finish within {}s",
                    executable.display(),
                    timeout.as_secs()
                )));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(e) => return Err(AppError::Process(format!("wait failed: {e}"))),
        }
    };
    let bytes = reader.join().unwrap_or_default();
    Ok(ProbeOutput {
        success: status.success(),
        exit_code: status.code(),
        stdout: String::from_utf8_lossy(&bytes).into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(dir: &Path, args: &[&str]) -> ProcessLaunchSpec {
        ProcessLaunchSpec {
            executable: PathBuf::from("/bin/sleep"),
            args: args.iter().map(OsString::from).collect(),
            cwd: dir.to_path_buf(),
            env_overrides: vec![],
            stdout_file: dir.join("out.log"),
            stderr_file: dir.join("err.log"),
        }
    }

    fn wait_exit(slot: &ExitSlot) -> Option<i32> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(code) = *slot.lock().expect("lock") {
                return code;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("process did not exit");
    }

    #[test]
    fn detached_process_has_its_own_group_and_identity() {
        let dir = tempfile::tempdir().expect("tempdir");
        let spawned = spawn_detached(&spec(dir.path(), &["0.2"])).expect("spawn");
        assert_eq!(spawned.process_group_id, spawned.identity.pid);
        assert!(spawned.identity.start_time.is_some());
        assert!(is_alive(spawned.identity));
        assert_eq!(wait_exit(&spawned.exit), Some(0));
        assert!(!is_alive(spawned.identity));
        assert!(!group_exists(spawned.process_group_id));
    }

    #[test]
    fn wrong_start_time_is_not_the_same_process() {
        let dir = tempfile::tempdir().expect("tempdir");
        let spawned = spawn_detached(&spec(dir.path(), &["5"])).expect("spawn");
        let impostor = ProcessIdentity {
            pid: spawned.identity.pid,
            start_time: spawned.identity.start_time.map(|t| t - 100),
        };
        assert!(!is_alive(impostor));
        assert_eq!(
            stop_group(spawned.process_group_id, Duration::from_secs(2)).expect("stop"),
            StopOutcome::Graceful
        );
        wait_exit(&spawned.exit);
    }

    #[test]
    fn missing_executable_is_a_process_error() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut s = spec(dir.path(), &[]);
        s.executable = PathBuf::from("/definitely/not/here");
        assert_eq!(
            spawn_detached(&s).err().expect("error").code(),
            "process_error"
        );
    }

    #[test]
    fn probe_command_captures_stdout_and_times_out() {
        let out = run_with_timeout(
            Path::new("/bin/echo"),
            &["2.1.353 (Claude Code)"],
            Duration::from_secs(5),
        )
        .expect("echo");
        assert!(out.success);
        assert_eq!(out.stdout.trim(), "2.1.353 (Claude Code)");
        let slow = run_with_timeout(Path::new("/bin/sleep"), &["5"], Duration::from_millis(200));
        assert!(slow.is_err());
    }

    #[test]
    fn identity_round_trips_through_the_record() {
        let id = ProcessIdentity {
            pid: 42,
            start_time: Some(1_797_840_000),
        };
        let stored = id.started_at_rfc3339();
        assert_eq!(
            ProcessIdentity::from_record(42, stored.as_deref()),
            Some(id)
        );
    }
}
