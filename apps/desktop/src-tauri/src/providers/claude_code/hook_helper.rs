//! The observer hook helper (TDS §7.5 "external observation", ADR-019). Claude Code runs the app
//! binary with `--aaop-hook --socket <path>` for each hook event and passes the event JSON on
//! stdin. The helper trims large fields and forwards the event to AAOP over the local socket.
//!
//! Observation only: it always exits 0 and prints nothing, so it can never block a tool call or
//! answer for the user, and an AAOP that is not running costs Claude Code nothing.

use std::io::Read;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use crate::infrastructure::ipc::{self, Observation, PROTOCOL_VERSION};

/// The flag that turns the app binary into this helper.
pub const HELPER_FLAG: &str = "--aaop-hook";
/// Longest string kept in a trimmed field.
pub const MAX_FIELD_BYTES: usize = 8 * 1024;
/// Stdin beyond this is not read (a hook payload with a whole file can be large).
const MAX_STDIN_BYTES: u64 = 4 * 1024 * 1024;
const SEND_TIMEOUT: Duration = Duration::from_secs(1);
/// Fields that can carry whole files, prompts or command output.
const LARGE_FIELDS: [&str; 5] = [
    "tool_input",
    "tool_response",
    "prompt",
    "last_assistant_message",
    "error",
];

/// Arguments after the binary path, as written into the settings file.
pub fn args_for(socket: &std::path::Path) -> Vec<String> {
    vec![
        HELPER_FLAG.into(),
        "--socket".into(),
        socket.to_string_lossy().into_owned(),
    ]
}

fn socket_from_args(args: &[String]) -> Option<PathBuf> {
    args.iter()
        .position(|a| a == "--socket")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
}

fn cut(text: &str, max: usize) -> String {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}… [{} bytes trimmed by AAOP]",
        &text[..end],
        text.len() - end
    )
}

/// Trims every string inside `value` longer than `max`. Returns whether anything was cut.
fn trim_value(value: &mut Value, max: usize) -> bool {
    match value {
        Value::String(s) if s.len() > max => {
            *s = cut(s, max);
            true
        }
        Value::Array(items) => {
            items
                .iter_mut()
                .map(|v| trim_value(v, max))
                .filter(|t| *t)
                .count()
                > 0
        }
        Value::Object(map) => {
            map.values_mut()
                .map(|v| trim_value(v, max))
                .filter(|t| *t)
                .count()
                > 0
        }
        _ => false,
    }
}

/// Bounds the payload so it fits one observation message: long strings in the large fields
/// are cut, and if the result is still too big those fields are replaced by a note.
pub fn trim_payload(mut payload: Value) -> Value {
    let Some(map) = payload.as_object_mut() else {
        return payload;
    };
    let mut trimmed = Vec::new();
    for field in LARGE_FIELDS {
        if let Some(v) = map.get_mut(field)
            && trim_value(v, MAX_FIELD_BYTES)
        {
            trimmed.push(field);
        }
    }
    let size = serde_json::to_string(map)
        .map(|s| s.len())
        .unwrap_or(usize::MAX);
    if size > ipc::MAX_OBSERVATION_BYTES - 1024 {
        for field in LARGE_FIELDS {
            if map.contains_key(field) {
                map.insert(
                    field.into(),
                    Value::String("[omitted by AAOP: too large]".into()),
                );
                if !trimmed.contains(&field) {
                    trimmed.push(field);
                }
            }
        }
    }
    if !trimmed.is_empty() {
        map.insert("aaop_trimmed".into(), Value::from(trimmed));
    }
    payload
}

/// Reads, trims and forwards one hook payload. Every failure is swallowed.
pub fn forward(args: &[String], stdin: impl Read) {
    let Some(socket) = socket_from_args(args) else {
        return;
    };
    let mut raw = Vec::new();
    if stdin.take(MAX_STDIN_BYTES).read_to_end(&mut raw).is_err() {
        return;
    }
    let Ok(mut payload) = serde_json::from_slice::<Value>(&raw) else {
        return;
    };
    // When Claude Code ran the hook. Async hooks are delivered concurrently, so arrival order
    // at AAOP is not event order; this timestamp is.
    if let Some(map) = payload.as_object_mut() {
        map.insert(
            "aaop_observed_at".into(),
            Value::String(chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, true)),
        );
    }
    let observation = Observation {
        version: PROTOCOL_VERSION,
        payload: trim_payload(payload),
    };
    let _ = ipc::send_observation(&socket, &observation, SEND_TIMEOUT);
}

/// Entry point when the app binary runs as the hook helper. Always 0: a hook failure must not
/// change what Claude Code does.
pub fn main_from_args(args: &[String]) -> i32 {
    forward(args, std::io::stdin().lock());
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn long_fields_are_cut_on_a_char_boundary_and_marked() {
        let big = "é".repeat(MAX_FIELD_BYTES);
        let out = trim_payload(json!({
            "hook_event_name": "PostToolUse",
            "session_id": "s1",
            "tool_response": { "content": big },
            "tool_input": { "file_path": "/a" },
        }));
        let content = out["tool_response"]["content"].as_str().expect("string");
        assert!(content.len() < MAX_FIELD_BYTES + 64);
        assert!(content.contains("trimmed by AAOP"));
        assert_eq!(out["tool_input"]["file_path"], "/a");
        assert_eq!(out["aaop_trimmed"], json!(["tool_response"]));
        assert_eq!(out["session_id"], "s1");
    }

    #[test]
    fn many_long_strings_are_omitted_to_fit_one_message() {
        let parts: Vec<String> = (0..40).map(|_| "x".repeat(MAX_FIELD_BYTES)).collect();
        let out = trim_payload(json!({ "session_id": "s1", "tool_input": { "edits": parts } }));
        assert!(serde_json::to_string(&out).expect("json").len() < ipc::MAX_OBSERVATION_BYTES);
        assert_eq!(out["tool_input"], "[omitted by AAOP: too large]");
    }

    #[test]
    fn missing_socket_or_bad_input_is_silent() {
        forward(&[HELPER_FLAG.into()], "{}".as_bytes());
        forward(
            &args_for(std::path::Path::new("/nonexistent/aaop.sock")),
            "not json".as_bytes(),
        );
        forward(
            &args_for(std::path::Path::new("/nonexistent/aaop.sock")),
            "{}".as_bytes(),
        );
    }
}
