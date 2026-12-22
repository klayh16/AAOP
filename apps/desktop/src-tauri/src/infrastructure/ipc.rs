//! Local helper IPC (ADR-016, TDS §15.5): a Unix domain socket in app-data, mode 0600 inside a
//! 0700 directory, peers must run as the same user. One JSON line per message; one request per
//! connection. No TCP listener.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{AppError, AppResult};

pub const PROTOCOL_VERSION: u32 = 1;
/// Larger messages are refused (a tool input is a few KB; whole-file writes are bounded too).
pub const MAX_MESSAGE_BYTES: u64 = 256 * 1024;
/// Observation messages are smaller: the hook helper trims large fields before sending.
pub const MAX_OBSERVATION_BYTES: usize = 64 * 1024;
/// macOS limits socket paths to 104 bytes.
pub const MAX_SOCKET_PATH: usize = 100;

/// Sent by the helpers: `aaop-permission-mcp` asks, the hook helper only reports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HelperMessage {
    PermissionRequest(PermissionRequest),
    Observation(Observation),
}

/// One Claude Code hook payload, forwarded as received (large fields trimmed). Fire and forget:
/// AAOP sends no reply.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Observation {
    pub version: u32,
    pub payload: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PermissionRequest {
    pub version: u32,
    /// AAOP session id (from the per-session MCP config).
    pub session_id: String,
    /// The provider's `tool_use_id`.
    pub request_id: String,
    pub tool_name: String,
    pub input: serde_json::Value,
    /// RFC 3339; the helper owns this deadline and denies when it passes.
    pub timeout_at: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Behavior {
    Allow,
    Deny,
}

/// Sent back by AAOP.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum AppMessage {
    Decision(Decision),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Decision {
    pub request_id: String,
    pub behavior: Behavior,
    pub message: Option<String>,
}

impl Decision {
    pub fn deny(request_id: &str, message: impl Into<String>) -> Self {
        Self {
            request_id: request_id.to_owned(),
            behavior: Behavior::Deny,
            message: Some(message.into()),
        }
    }
}

/// Answers one permission request. May block until the user decides or the deadline passes.
pub trait PermissionHandler: Send + Sync + 'static {
    fn handle(&self, request: PermissionRequest) -> Decision;
}

/// Receives hook observations. Must not block for long: the helper does not wait.
pub trait ObservationHandler: Send + Sync + 'static {
    fn observe(&self, observation: Observation);
    /// A message was refused before parsing (too large or malformed).
    fn rejected(&self, _reason: &'static str) {}
}

pub struct IpcServer {
    path: PathBuf,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    /// Open connections, closed on stop like a process exit would.
    connections: Registry,
}

/// Open connections by id; each connection removes itself when done.
type Registry = Arc<std::sync::Mutex<std::collections::HashMap<u64, UnixStream>>>;

impl IpcServer {
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        if let Ok(mut open) = self.connections.lock() {
            for (_, stream) in open.drain() {
                let _ = stream.shutdown(std::net::Shutdown::Both);
            }
        }
        let _ = fs::remove_file(&self.path);
    }
}

impl Drop for IpcServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Binds the socket (replacing a stale one) with owner-only permissions and serves requests on
/// background threads.
pub fn serve(path: &Path, handler: Arc<dyn PermissionHandler>) -> AppResult<IpcServer> {
    serve_with(path, handler, None)
}

/// Like [`serve`], also accepting hook observations when an observer is given.
pub fn serve_with(
    path: &Path,
    handler: Arc<dyn PermissionHandler>,
    observer: Option<Arc<dyn ObservationHandler>>,
) -> AppResult<IpcServer> {
    if path.as_os_str().len() > MAX_SOCKET_PATH {
        return Err(AppError::Internal(format!(
            "socket path is too long for macOS: {}",
            path.display()
        )));
    }
    let dir = path
        .parent()
        .ok_or_else(|| AppError::Internal("socket path has no folder".into()))?;
    fs::create_dir_all(dir).map_err(|e| AppError::Internal(format!("ipc folder: {e}")))?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
        .map_err(|e| AppError::Internal(format!("ipc folder permissions: {e}")))?;
    // A socket left by a crashed run would make bind fail.
    let _ = fs::remove_file(path);
    let listener =
        UnixListener::bind(path).map_err(|e| AppError::Internal(format!("ipc bind: {e}")))?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .map_err(|e| AppError::Internal(format!("ipc socket permissions: {e}")))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| AppError::Internal(format!("ipc listener: {e}")))?;

    let stop = Arc::new(AtomicBool::new(false));
    let stop_flag = Arc::clone(&stop);
    let connections: Registry = Arc::default();
    let registry = Arc::clone(&connections);
    let thread = std::thread::spawn(move || {
        let mut next_id: u64 = 0;
        while !stop_flag.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _)) => {
                    next_id += 1;
                    let id = next_id;
                    if let (Ok(mut open), Ok(clone)) = (registry.lock(), stream.try_clone()) {
                        open.insert(id, clone);
                    }
                    let handler = Arc::clone(&handler);
                    let observer = observer.clone();
                    let registry = Arc::clone(&registry);
                    std::thread::spawn(move || {
                        serve_connection(&stream, handler.as_ref(), observer.as_deref());
                        if let Ok(mut open) = registry.lock() {
                            open.remove(&id);
                        }
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(50));
                }
                Err(_) => std::thread::sleep(Duration::from_millis(200)),
            }
        }
    });
    Ok(IpcServer {
        path: path.to_path_buf(),
        stop,
        thread: Some(thread),
        connections,
    })
}

fn same_user(stream: &UnixStream) -> bool {
    match nix::unistd::getpeereid(stream) {
        Ok((uid, _)) => uid == nix::unistd::getuid(),
        Err(_) => false,
    }
}

fn serve_connection(
    stream: &UnixStream,
    handler: &dyn PermissionHandler,
    observer: Option<&dyn ObservationHandler>,
) {
    let _ = stream.set_nonblocking(false);
    if !same_user(stream) {
        return;
    }
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let Ok(read_half) = stream.try_clone() else {
        return;
    };
    let mut line = String::new();
    let read = BufReader::new(read_half.take(MAX_MESSAGE_BYTES + 1)).read_line(&mut line);
    if read.is_err() || line.len() as u64 > MAX_MESSAGE_BYTES || !line.ends_with('\n') {
        if let Some(observer) = observer {
            observer.rejected("message too large or incomplete");
        }
        return;
    }
    let reply = match serde_json::from_str::<HelperMessage>(&line) {
        Ok(HelperMessage::Observation(observation)) => {
            if let Some(observer) = observer {
                if line.len() > MAX_OBSERVATION_BYTES {
                    observer.rejected("observation too large");
                } else if observation.version != PROTOCOL_VERSION {
                    observer.rejected("helper version does not match");
                } else {
                    observer.observe(observation);
                }
            }
            return;
        }
        Ok(HelperMessage::PermissionRequest(request)) if request.version == PROTOCOL_VERSION => {
            handler.handle(request)
        }
        Ok(HelperMessage::PermissionRequest(request)) => Decision::deny(
            &request.request_id,
            "AAOP and its helper versions do not match.",
        ),
        Err(_) => return,
    };
    let mut stream = stream;
    if let Ok(text) = serde_json::to_string(&AppMessage::Decision(reply)) {
        let _ = stream.write_all(format!("{text}\n").as_bytes());
        let _ = stream.flush();
    }
}

/// Client side of the hook helper: send one observation and close. Short timeouts so a hook
/// never holds Claude Code up.
pub fn send_observation(
    path: &Path,
    observation: &Observation,
    timeout: Duration,
) -> std::io::Result<()> {
    let mut stream = UnixStream::connect(path)?;
    stream.set_write_timeout(Some(timeout))?;
    let text = serde_json::to_string(&HelperMessage::Observation(observation.clone()))
        .map_err(std::io::Error::other)?;
    stream.write_all(format!("{text}\n").as_bytes())?;
    stream.flush()
}

/// Client side, used by the helper: one request, one reply. `None` when the connection broke
/// before a reply (the caller reconnects); an error when AAOP could not be reached at all.
pub fn request(
    path: &Path,
    message: &PermissionRequest,
    wait: Duration,
) -> std::io::Result<Option<Decision>> {
    let mut stream = UnixStream::connect(path)?;
    stream.set_write_timeout(Some(Duration::from_secs(10)))?;
    let text = serde_json::to_string(&HelperMessage::PermissionRequest(message.clone()))
        .map_err(std::io::Error::other)?;
    // Connected but the write failed: AAOP dropped the connection; the caller may retry.
    if stream.write_all(format!("{text}\n").as_bytes()).is_err() || stream.flush().is_err() {
        return Ok(None);
    }
    stream.set_read_timeout(Some(wait.max(Duration::from_millis(1))))?;
    let mut line = String::new();
    match BufReader::new(stream.take(MAX_MESSAGE_BYTES)).read_line(&mut line) {
        Ok(0) => Ok(None),
        Ok(_) => match serde_json::from_str::<AppMessage>(&line) {
            Ok(AppMessage::Decision(d)) => Ok(Some(d)),
            Err(_) => Ok(None),
        },
        Err(e)
            if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            ) =>
        {
            Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "no decision in time",
            ))
        }
        Err(_) => Ok(None),
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::PathBuf;

    /// Socket paths must be short (104 bytes on macOS), so tests use /tmp, not the temp dir.
    pub fn short_dir() -> tempfile::TempDir {
        tempfile::Builder::new()
            .prefix("aaop-")
            .tempdir_in("/tmp")
            .expect("tempdir")
    }

    pub fn socket(dir: &tempfile::TempDir) -> PathBuf {
        dir.path().join("ipc").join("aaop.sock")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    struct AllowAll;
    impl PermissionHandler for AllowAll {
        fn handle(&self, request: PermissionRequest) -> Decision {
            Decision {
                request_id: request.request_id,
                behavior: Behavior::Allow,
                message: None,
            }
        }
    }

    fn sample(id: &str) -> PermissionRequest {
        PermissionRequest {
            version: PROTOCOL_VERSION,
            session_id: "s1".into(),
            request_id: id.into(),
            tool_name: "Bash".into(),
            input: serde_json::json!({ "command": "ls" }),
            timeout_at: "2026-12-21T10:10:00.000Z".into(),
        }
    }

    #[test]
    fn socket_is_private_and_answers() {
        let dir = test_support::short_dir();
        let path = test_support::socket(&dir);
        let server = serve(&path, Arc::new(AllowAll)).expect("serve");
        assert_eq!(fs::metadata(&path).expect("socket").mode() & 0o777, 0o600);
        assert_eq!(
            fs::metadata(path.parent().expect("dir"))
                .expect("dir")
                .mode()
                & 0o777,
            0o700
        );
        let reply = request(&path, &sample("toolu_1"), Duration::from_secs(5))
            .expect("connect")
            .expect("reply");
        assert_eq!(reply.behavior, Behavior::Allow);
        assert_eq!(reply.request_id, "toolu_1");
        server.stop();
        assert!(!path.exists(), "socket removed on stop");
        assert!(
            request(&path, &sample("toolu_2"), Duration::from_secs(1)).is_err(),
            "nobody listening"
        );
    }

    #[test]
    fn oversized_and_malformed_messages_get_no_answer() {
        let dir = test_support::short_dir();
        let path = test_support::socket(&dir);
        let _server = serve(&path, Arc::new(AllowAll)).expect("serve");
        let mut big = sample("toolu_big");
        big.input = serde_json::json!({ "content": "x".repeat(300 * 1024) });
        assert_eq!(
            request(&path, &big, Duration::from_secs(5)).expect("connect"),
            None
        );

        let mut stream = UnixStream::connect(&path).expect("connect");
        stream.write_all(b"{not json}\n").expect("write");
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .expect("timeout");
        let mut buf = String::new();
        assert_eq!(BufReader::new(stream).read_line(&mut buf).expect("read"), 0);
    }

    #[test]
    fn stale_socket_is_replaced_and_version_mismatch_is_denied() {
        let dir = test_support::short_dir();
        let path = test_support::socket(&dir);
        fs::create_dir_all(path.parent().expect("dir")).expect("dir");
        fs::write(&path, b"stale").expect("stale file");
        let _server = serve(&path, Arc::new(AllowAll)).expect("serve over stale");
        let mut old = sample("toolu_v0");
        old.version = 0;
        let reply = request(&path, &old, Duration::from_secs(5))
            .expect("connect")
            .expect("reply");
        assert_eq!(reply.behavior, Behavior::Deny);
    }
}
