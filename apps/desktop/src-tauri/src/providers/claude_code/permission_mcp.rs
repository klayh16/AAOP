//! `aaop-permission-mcp`: the MCP stdio server Claude Code starts for `--permission-prompt-tool`
//! (ADR-014, TDS §7.5.1). It exposes one tool, `approve`, forwards each call to AAOP over the
//! local socket and answers with AAOP's decision.
//!
//! Fail-closed: if AAOP cannot be reached, or no decision arrives before the deadline, the answer
//! is deny. Nothing here ever allows by default.

use std::io::{BufRead, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{SecondsFormat, Utc};
use serde_json::{Value, json};

use crate::infrastructure::ipc::{self, Behavior, Decision, PROTOCOL_VERSION, PermissionRequest};

/// The flag that turns the app binary into this helper (ADR-018).
pub const HELPER_FLAG: &str = "--aaop-permission-mcp";
pub const TOOL_NAME: &str = "approve";
/// Full name for `--permission-prompt-tool`: `mcp__<server>__<tool>`.
pub const PROMPT_TOOL: &str = "mcp__aaop__approve";

/// Shown to the agent when AAOP is not running. The tailer recognises it after a restart.
pub const UNAVAILABLE_MESSAGE: &str =
    "Denied by AAOP: the AAOP app is not running, so nobody could approve this tool call.";
pub const TIMEOUT_MESSAGE: &str =
    "Denied by AAOP: no decision was made before the approval timed out.";
const TOO_LARGE_MESSAGE: &str = "Denied by AAOP: the tool input is too large to show for approval.";
const RECONNECT_EVERY: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelperConfig {
    pub socket: PathBuf,
    pub session_id: String,
    pub timeout: Duration,
}

impl HelperConfig {
    /// Arguments after the binary path, as written into the per-session MCP config.
    pub fn to_args(&self) -> Vec<String> {
        vec![
            HELPER_FLAG.into(),
            "--socket".into(),
            self.socket.to_string_lossy().into_owned(),
            "--session".into(),
            self.session_id.clone(),
            "--timeout-seconds".into(),
            self.timeout.as_secs().to_string(),
        ]
    }

    pub fn from_args(args: &[String]) -> Option<Self> {
        let value = |flag: &str| {
            args.iter()
                .position(|a| a == flag)
                .and_then(|i| args.get(i + 1))
                .cloned()
        };
        Some(Self {
            socket: PathBuf::from(value("--socket")?),
            session_id: value("--session")?,
            timeout: Duration::from_secs(value("--timeout-seconds")?.parse().ok()?),
        })
    }
}

/// The per-session `--mcp-config` document.
pub fn mcp_config(executable: &str, config: &HelperConfig) -> Value {
    json!({
        "mcpServers": {
            "aaop": { "command": executable, "args": config.to_args() }
        }
    })
}

/// Serves MCP over the given streams until stdin closes. Each tool call is answered on its own
/// thread, because Claude Code may ask about several tool calls at once.
pub fn serve<R: BufRead, W: Write + Send + 'static>(config: HelperConfig, input: R, output: W) {
    let output = Arc::new(Mutex::new(output));
    let mut calls = Vec::new();
    for line in input.lines() {
        let Ok(line) = line else { break };
        let Ok(message) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let Some(id) = message.get("id").cloned() else {
            continue; // a notification
        };
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        match method {
            "tools/call" => {
                let config = config.clone();
                let output = Arc::clone(&output);
                calls.push(std::thread::spawn(move || {
                    let result = call_tool(&config, message.get("params").unwrap_or(&Value::Null));
                    write(
                        &output,
                        &json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                    );
                }));
            }
            _ => write(&output, &respond(&message, id)),
        }
    }
    for call in calls {
        let _ = call.join();
    }
}

fn write<W: Write>(output: &Mutex<W>, value: &Value) {
    if let Ok(mut out) = output.lock() {
        let _ = writeln!(out, "{value}");
        let _ = out.flush();
    }
}

/// Answers everything except `tools/call`.
fn respond(message: &Value, id: Value) -> Value {
    let method = message.get("method").and_then(Value::as_str).unwrap_or("");
    match method {
        "initialize" => {
            let version = message
                .pointer("/params/protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2025-06-18");
            json!({
                "jsonrpc": "2.0",
                "id": id,
                "result": {
                    "protocolVersion": version,
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "aaop", "version": env!("CARGO_PKG_VERSION") }
                }
            })
        }
        "tools/list" => json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": { "tools": [{
                "name": TOOL_NAME,
                "description": "Ask the AAOP user to allow or deny a tool call.",
                "inputSchema": { "type": "object", "additionalProperties": true }
            }]}
        }),
        "ping" => json!({ "jsonrpc": "2.0", "id": id, "result": {} }),
        _ => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": -32601, "message": "method not found" }
        }),
    }
}

/// The tool result: one text block whose text is the decision JSON (verified on 2.1.353).
fn call_tool(config: &HelperConfig, params: &Value) -> Value {
    let args = params.get("arguments").cloned().unwrap_or(Value::Null);
    let decision = decide(config, &args);
    let body = match decision.behavior {
        Behavior::Allow => json!({ "behavior": "allow" }),
        Behavior::Deny => json!({
            "behavior": "deny",
            "message": decision.message.unwrap_or_else(|| "Denied by AAOP.".into()),
        }),
    };
    json!({ "content": [{ "type": "text", "text": body.to_string() }] })
}

fn decide(config: &HelperConfig, args: &Value) -> Decision {
    let tool_name = args
        .get("tool_name")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_owned();
    let input = args.get("input").cloned().unwrap_or(Value::Null);
    let request_id = args
        .get("tool_use_id")
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| format!("aaop-{}", uuid::Uuid::new_v4()));
    if input.to_string().len() as u64 > ipc::MAX_MESSAGE_BYTES - 4096 {
        return Decision::deny(&request_id, TOO_LARGE_MESSAGE);
    }
    let started = Instant::now();
    let deadline = started + config.timeout;
    let timeout_at = (Utc::now()
        + chrono::Duration::from_std(config.timeout).unwrap_or(chrono::Duration::zero()))
    .to_rfc3339_opts(SecondsFormat::Millis, true);
    let request = PermissionRequest {
        version: PROTOCOL_VERSION,
        session_id: config.session_id.clone(),
        request_id: request_id.clone(),
        tool_name,
        input,
        timeout_at,
    };

    let mut ever_connected = false;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Decision::deny(&request_id, TIMEOUT_MESSAGE);
        }
        match ipc::request(&config.socket, &request, left) {
            Ok(Some(decision)) => return decision,
            // AAOP went away mid-wait (e.g. it restarted): reconnect and ask again with the same
            // request id; AAOP will not create a second approval.
            Ok(None) => ever_connected = true,
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                return Decision::deny(&request_id, TIMEOUT_MESSAGE);
            }
            Err(_) if !ever_connected => return Decision::deny(&request_id, UNAVAILABLE_MESSAGE),
            Err(_) => {}
        }
        std::thread::sleep(RECONNECT_EVERY.min(deadline.saturating_duration_since(Instant::now())));
    }
}

/// Entry point when the app binary runs as the helper. Returns the process exit code.
pub fn main_from_args(args: &[String]) -> i32 {
    let Some(config) = HelperConfig::from_args(args) else {
        eprintln!("aaop-permission-mcp: missing --socket, --session or --timeout-seconds");
        return 2;
    };
    let stdin = std::io::stdin();
    serve(config, stdin.lock(), std::io::stdout());
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::infrastructure::ipc::{PermissionHandler, serve as serve_ipc, test_support};
    use std::io::Cursor;
    use std::sync::Arc;

    /// Real client messages captured from Claude Code 2.1.353 in the Milestone 0 spike.
    const TRANSCRIPT: &str = include_str!("fixtures/permission-mcp-2.1.353.jsonl");

    #[derive(Clone, Default)]
    struct Sink(Arc<Mutex<Vec<u8>>>);
    impl Write for Sink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("lock").extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl Sink {
        fn lines(&self) -> Vec<Value> {
            String::from_utf8(self.0.lock().expect("lock").clone())
                .expect("utf8")
                .lines()
                .map(|l| serde_json::from_str(l).expect("json line"))
                .collect()
        }
    }

    /// Allows `touch allowed_ok.txt`, denies the rest with a message (like the spike).
    struct Rule;
    impl PermissionHandler for Rule {
        fn handle(&self, r: PermissionRequest) -> Decision {
            if r.input.to_string().contains("DENYME") {
                Decision::deny(&r.request_id, "Denied by the test")
            } else {
                Decision {
                    request_id: r.request_id,
                    behavior: Behavior::Allow,
                    message: None,
                }
            }
        }
    }

    fn config(socket: PathBuf, timeout: Duration) -> HelperConfig {
        HelperConfig {
            socket,
            session_id: "s1".into(),
            timeout,
        }
    }

    fn by_id(lines: &[Value], id: i64) -> Value {
        lines
            .iter()
            .find(|l| l["id"] == json!(id))
            .cloned()
            .unwrap_or_else(|| panic!("no response for id {id}"))
    }

    #[test]
    fn contract_with_claude_code_2_1_353() {
        let dir = test_support::short_dir();
        let socket = test_support::socket(&dir);
        let _server = serve_ipc(&socket, Arc::new(Rule)).expect("ipc");
        let out = Sink::default();
        serve(
            config(socket, Duration::from_secs(5)),
            Cursor::new(TRANSCRIPT),
            out.clone(),
        );
        let lines = out.lines();

        // server/discover is a probe; "method not found" is an accepted answer.
        let discover = lines
            .iter()
            .find(|l| l["id"] == json!("server-discover-probe-1"))
            .expect("discover");
        assert_eq!(discover["error"]["code"], -32601);
        // initialize echoes the client's protocol version and offers tools.
        let init = by_id(&lines, 0);
        assert_eq!(init["result"]["protocolVersion"], "2025-11-25");
        assert!(init["result"]["capabilities"]["tools"].is_object());
        // tools/list exposes exactly `approve`.
        let tools = by_id(&lines, 1);
        assert_eq!(tools["result"]["tools"][0]["name"], "approve");
        // Each call: one text block whose text is the decision JSON; no structuredContent.
        for (id, expected) in [
            (2, json!({ "behavior": "allow" })),
            (
                3,
                json!({ "behavior": "deny", "message": "Denied by the test" }),
            ),
        ] {
            let result = &by_id(&lines, id)["result"];
            assert!(result.get("structuredContent").is_none());
            let content = result["content"].as_array().expect("content");
            assert_eq!(content.len(), 1);
            assert_eq!(content[0]["type"], "text");
            let decision: Value =
                serde_json::from_str(content[0]["text"].as_str().expect("text")).expect("json");
            assert_eq!(decision, expected);
        }
        // Notifications get no response.
        assert_eq!(lines.len(), 5);
    }

    #[test]
    fn unreachable_app_denies_immediately() {
        let dir = test_support::short_dir();
        let socket = test_support::socket(&dir);
        let started = Instant::now();
        let decision = decide(
            &config(socket, Duration::from_secs(30)),
            &json!({ "tool_name": "Bash", "input": { "command": "ls" }, "tool_use_id": "toolu_x" }),
        );
        assert_eq!(decision.behavior, Behavior::Deny);
        assert_eq!(decision.message.as_deref(), Some(UNAVAILABLE_MESSAGE));
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "fail-closed without waiting"
        );
    }

    #[test]
    fn no_decision_before_the_deadline_is_a_deny() {
        struct Never;
        impl PermissionHandler for Never {
            fn handle(&self, r: PermissionRequest) -> Decision {
                std::thread::sleep(Duration::from_secs(5));
                Decision {
                    request_id: r.request_id,
                    behavior: Behavior::Allow,
                    message: None,
                }
            }
        }
        let dir = test_support::short_dir();
        let socket = test_support::socket(&dir);
        let _server = serve_ipc(&socket, Arc::new(Never)).expect("ipc");
        let decision = decide(
            &config(socket, Duration::from_secs(1)),
            &json!({ "tool_name": "Bash", "input": {}, "tool_use_id": "toolu_slow" }),
        );
        assert_eq!(decision.message.as_deref(), Some(TIMEOUT_MESSAGE));
    }

    #[test]
    fn args_round_trip_and_mcp_config_shape() {
        let c = config(PathBuf::from("/tmp/x/aaop.sock"), Duration::from_secs(600));
        let mut args = vec!["aaop-desktop".to_string()];
        args.extend(c.to_args());
        assert_eq!(HelperConfig::from_args(&args), Some(c.clone()));
        let doc = mcp_config("/Applications/AAOP.app/Contents/MacOS/aaop-desktop", &c);
        assert_eq!(doc["mcpServers"]["aaop"]["args"][0], HELPER_FLAG);
        assert!(HelperConfig::from_args(&["x".into()]).is_none());
    }
}
