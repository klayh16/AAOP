//! Claude Code `stream-json` lines -> normalized events (TDS §5.7, §7.4).
//!
//! Payloads keep only what the UI needs. The full line stays in the session's stdout log, so
//! nothing is lost, and data the CLI adds to `system/init` (the user's plugins, MCP servers,
//! memory paths) and to `result` (credential expiry) never reaches the database.

use serde_json::{Map, Value, json};

use crate::providers::{FinalResult, ParsedEvent, ParsedLine};

const SUMMARY_CHARS: usize = 200;
const TEXT_CHARS: usize = 4_000;

pub fn parse_stdout_line(line: &str) -> ParsedLine {
    let line = line.trim();
    if line.is_empty() {
        return ParsedLine::default();
    }
    let value: Value = match serde_json::from_str(line) {
        Ok(Value::Object(map)) => Value::Object(map),
        Ok(_) | Err(_) => {
            return ParsedLine {
                events: vec![ParsedEvent {
                    event_type: "provider.warning".into(),
                    summary: "Unparseable output line".into(),
                    payload: json!({
                        "provider_event_type": null,
                        "reason": "invalid_json",
                        "excerpt": truncate(line, SUMMARY_CHARS),
                    }),
                    occurred_at: None,
                    provider_event_id: None,
                }],
                ..ParsedLine::default()
            };
        }
    };
    let kind = str_at(&value, "type").unwrap_or("");
    let subtype = str_at(&value, "subtype");
    let provider_type = match subtype {
        Some(s) => format!("{kind}/{s}"),
        None => kind.to_owned(),
    };
    let ctx = Ctx {
        provider_type: &provider_type,
        occurred_at: occurred_at(&value),
        provider_event_id: str_at(&value, "uuid").map(str::to_owned),
    };

    match (kind, subtype) {
        ("system", Some("init")) => init(&value, &ctx),
        ("system", Some("task_started" | "task_notification")) => {
            let summary = str_at(&value, "description")
                .or_else(|| str_at(&value, "summary"))
                .unwrap_or("Background task update");
            single(ctx.event(
                "notification.received",
                summary,
                json!({
                    "task_id": value.get("task_id"),
                    "tool_use_id": value.get("tool_use_id"),
                    "status": value.get("status"),
                }),
            ))
        }
        ("assistant", _) => assistant(&value, &ctx),
        ("user", _) => user(&value, &ctx),
        ("rate_limit_event", _) => {
            let info = value.get("rate_limit_info").cloned().unwrap_or(Value::Null);
            let status = str_at(&info, "status").unwrap_or("unknown");
            let window = str_at(&info, "rateLimitType").unwrap_or("unknown window");
            let event_type = if status == "allowed" {
                "usage.updated"
            } else {
                "provider.warning"
            };
            single(ctx.event(
                event_type,
                &format!("Rate limit {status} ({window})"),
                json!({
                    "status": status,
                    "rate_limit_type": info.get("rateLimitType"),
                    "resets_at": info.get("resetsAt"),
                }),
            ))
        }
        ("result", _) => result(&value, &ctx),
        _ => single(ctx.event(
            "unknown.provider_event",
            &format!("Unrecognized provider event: {provider_type}"),
            json!({
                "keys": value.as_object().map(|m| m.keys().cloned().collect::<Vec<_>>()),
            }),
        )),
    }
}

pub fn parse_stderr_line(line: &str) -> Option<ParsedEvent> {
    let line = line.trim_end();
    if line.trim().is_empty() {
        return None;
    }
    Some(ParsedEvent {
        event_type: "provider.warning".into(),
        summary: truncate(line, SUMMARY_CHARS),
        payload: json!({ "provider_event_type": "stderr", "text": truncate(line, TEXT_CHARS) }),
        occurred_at: None,
        provider_event_id: None,
    })
}

struct Ctx<'a> {
    provider_type: &'a str,
    occurred_at: Option<String>,
    provider_event_id: Option<String>,
}

impl Ctx<'_> {
    fn event(&self, event_type: &str, summary: &str, payload: Value) -> ParsedEvent {
        let mut payload = match payload {
            Value::Object(map) => map,
            other => {
                let mut map = Map::new();
                map.insert("value".into(), other);
                map
            }
        };
        payload.insert("provider_event_type".into(), self.provider_type.into());
        ParsedEvent {
            event_type: event_type.into(),
            summary: truncate(summary, SUMMARY_CHARS),
            payload: Value::Object(payload),
            occurred_at: self.occurred_at.clone(),
            provider_event_id: self.provider_event_id.clone(),
        }
    }
}

fn single(event: ParsedEvent) -> ParsedLine {
    ParsedLine {
        events: vec![event],
        ..ParsedLine::default()
    }
}

fn init(value: &Value, ctx: &Ctx<'_>) -> ParsedLine {
    let model = str_at(value, "model").map(str::to_owned);
    let summary = match &model {
        Some(m) => format!("Session started ({m})"),
        None => "Session started".to_owned(),
    };
    ParsedLine {
        events: vec![ctx.event(
            "session.started",
            &summary,
            json!({
                "model": model,
                "cwd": value.get("cwd"),
                "permission_mode": value.get("permissionMode"),
                "claude_code_version": value.get("claude_code_version"),
                "tool_count": value.get("tools").and_then(Value::as_array).map(Vec::len),
            }),
        )],
        provider_session_id: str_at(value, "session_id").map(str::to_owned),
        model_name: model,
        ..ParsedLine::default()
    }
}

fn content_blocks(value: &Value) -> &[Value] {
    value
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn assistant(value: &Value, ctx: &Ctx<'_>) -> ParsedLine {
    let mut events = Vec::new();
    for block in content_blocks(value) {
        match str_at(block, "type") {
            Some("text") => {
                let text = str_at(block, "text").unwrap_or("");
                events.push(ctx.event(
                    "assistant.message",
                    text,
                    json!({ "text": truncate(text, TEXT_CHARS) }),
                ));
            }
            Some("tool_use") => {
                let name = str_at(block, "name").unwrap_or("tool");
                let input = block.get("input").cloned().unwrap_or(Value::Null);
                let detail = str_at(&input, "command")
                    .or_else(|| str_at(&input, "file_path"))
                    .or_else(|| str_at(&input, "description"))
                    .unwrap_or("");
                let summary = if detail.is_empty() {
                    name.to_owned()
                } else {
                    format!("{name}: {detail}")
                };
                events.push(ctx.event(
                    "tool.started",
                    &summary,
                    json!({
                        "tool_use_id": block.get("id"),
                        "tool_name": name,
                        "input": bounded_json(&input),
                    }),
                ));
            }
            // Thinking blocks arrive redacted in print mode; the raw line stays in the log.
            Some("thinking" | "redacted_thinking") => {}
            other => events.push(ctx.event(
                "unknown.provider_event",
                &format!(
                    "Unrecognized assistant content: {}",
                    other.unwrap_or("none")
                ),
                json!({ "content_type": other }),
            )),
        }
    }
    ParsedLine {
        events,
        model_name: value
            .get("message")
            .and_then(|m| str_at(m, "model"))
            .map(str::to_owned),
        ..ParsedLine::default()
    }
}

fn user(value: &Value, ctx: &Ctx<'_>) -> ParsedLine {
    let mut events = Vec::new();
    for block in content_blocks(value) {
        match str_at(block, "type") {
            Some("tool_result") => {
                let is_error = block
                    .get("is_error")
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let text = tool_result_text(block.get("content"));
                let (event_type, fallback) = if is_error {
                    ("tool.failed", "Tool failed")
                } else {
                    ("tool.completed", "Tool completed")
                };
                events.push(ctx.event(
                    event_type,
                    if text.is_empty() { fallback } else { &text },
                    json!({
                        "tool_use_id": block.get("tool_use_id"),
                        "is_error": is_error,
                        "output": truncate(&text, TEXT_CHARS),
                    }),
                ));
            }
            // The prompt itself is echoed back as user text; it is already known.
            Some("text") => {}
            other => events.push(ctx.event(
                "unknown.provider_event",
                &format!("Unrecognized user content: {}", other.unwrap_or("none")),
                json!({ "content_type": other }),
            )),
        }
    }
    ParsedLine {
        events,
        ..ParsedLine::default()
    }
}

fn result(value: &Value, ctx: &Ctx<'_>) -> ParsedLine {
    let subtype = str_at(value, "subtype").map(str::to_owned);
    let is_error = value
        .get("is_error")
        .and_then(Value::as_bool)
        .unwrap_or(true)
        || subtype.as_deref() != Some("success");
    let text = str_at(value, "result").unwrap_or("");
    let denials: Vec<Value> = value
        .get("permission_denials")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .map(|d| json!({ "tool_name": d.get("tool_name"), "tool_use_id": d.get("tool_use_id") }))
                .collect()
        })
        .unwrap_or_default();
    let (event_type, summary) = if is_error {
        (
            "session.failed",
            format!(
                "Provider reported an error ({})",
                subtype.as_deref().unwrap_or("unknown")
            ),
        )
    } else {
        // The final text repeats the last assistant message, which is already an event.
        let turns = value.get("num_turns").and_then(Value::as_u64);
        (
            "session.completed",
            match turns {
                Some(n) => format!(
                    "Run finished · {n} {}",
                    if n == 1 { "turn" } else { "turns" }
                ),
                None => "Run finished".to_owned(),
            },
        )
    };
    let cost = value.get("total_cost_usd").and_then(Value::as_f64);
    let usage = value.get("usage").map(|u| {
        json!({
            "tokens": u,
            // Reported by the CLI; an estimate, not a bill (subscriptions are not charged per run).
            "estimated_cost_usd": cost,
            "num_turns": value.get("num_turns"),
            "duration_ms": value.get("duration_ms"),
        })
    });
    ParsedLine {
        events: vec![ctx.event(
            event_type,
            &summary,
            json!({
                "subtype": subtype,
                "is_error": is_error,
                "stop_reason": value.get("stop_reason"),
                "num_turns": value.get("num_turns"),
                "duration_ms": value.get("duration_ms"),
                "estimated_cost_usd": cost,
                "permission_denials": denials,
                "result": truncate(text, TEXT_CHARS),
                // Parsed before the text is shortened: the block comes last (TDS §5.12).
                "aaop_checkpoint": super::checkpoint_block::extract(text),
                "aaop_blocks": super::checkpoint_block::other_blocks(text),
            }),
        )],
        provider_session_id: str_at(value, "session_id").map(str::to_owned),
        usage,
        final_result: Some(FinalResult { is_error, subtype }),
        ..ParsedLine::default()
    }
}

fn tool_result_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| str_at(p, "text"))
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn str_at<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// Provider time when it is a valid RFC 3339 timestamp, else none (TDS §8.4).
fn occurred_at(value: &Value) -> Option<String> {
    ["timestamp", "written_at"]
        .iter()
        .filter_map(|k| str_at(value, k))
        .find(|t| chrono::DateTime::parse_from_rfc3339(t).is_ok())
        .map(str::to_owned)
}

/// Large tool inputs (whole files for Write) are cut to keep event rows small (§9.3).
fn bounded_json(value: &Value) -> Value {
    let text = value.to_string();
    if text.len() <= TEXT_CHARS {
        value.clone()
    } else {
        json!({ "truncated": true, "excerpt": truncate(&text, TEXT_CHARS) })
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let cut: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{cut}…")
    } else {
        cut
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("fixtures/stream-2.1.353.jsonl");

    fn parse_fixture() -> Vec<ParsedLine> {
        FIXTURE.lines().map(parse_stdout_line).collect()
    }

    #[test]
    fn real_stream_maps_to_normalized_events() {
        let lines = parse_fixture();
        let types: Vec<&str> = lines
            .iter()
            .flat_map(|l| l.events.iter().map(|e| e.event_type.as_str()))
            .collect();
        assert_eq!(
            types,
            [
                "session.started",
                "tool.started",
                "usage.updated",
                "tool.completed",
                "tool.started",
                "tool.failed",
                "notification.received",
                "notification.received",
                "assistant.message",
                "session.completed",
            ]
        );
        assert_eq!(
            lines[0].provider_session_id.as_deref(),
            Some("8f7c2a51-0d3e-4b8a-9c1f-2e6d4a7b9c30")
        );
        assert_eq!(lines[0].model_name.as_deref(), Some("claude-opus-5-5"));
        assert_eq!(lines[2].events[0].summary, "Bash: touch allowed_ok.txt");
        assert_eq!(
            lines[2].events[0].provider_event_id.as_deref(),
            Some("00000000-0000-4000-8000-000000000003")
        );
        assert_eq!(
            lines[2].events[0].occurred_at.as_deref(),
            Some("2026-12-21T08:03:39.000Z")
        );
        for line in &lines {
            for event in &line.events {
                assert!(event.payload.get("provider_event_type").is_some());
            }
        }
    }

    #[test]
    fn result_carries_outcome_usage_and_denials() {
        let last = parse_fixture().pop().expect("result line");
        assert_eq!(
            last.final_result,
            Some(FinalResult {
                is_error: false,
                subtype: Some("success".into())
            })
        );
        let usage = last.usage.expect("usage");
        assert_eq!(usage["estimated_cost_usd"], json!(0.142541));
        let payload = &last.events[0].payload;
        assert_eq!(payload["permission_denials"][0]["tool_name"], "Bash");
        assert!(payload["permission_denials"][0].get("tool_input").is_none());
    }

    #[test]
    fn init_payload_drops_user_configuration() {
        let line = r#"{"type":"system","subtype":"init","session_id":"s","model":"m","plugins":[{"name":"private-plugin"}],"mcp_servers":[{"name":"private-server"}],"memory_paths":["/Users/me/.claude/x"],"uuid":"u"}"#;
        let parsed = parse_stdout_line(line);
        let text = parsed.events[0].payload.to_string();
        assert!(!text.contains("private"), "{text}");
        assert!(!text.contains("/Users/me"), "{text}");
    }

    #[test]
    fn error_results_and_unknown_events_are_kept() {
        let failed = parse_stdout_line(
            r#"{"type":"result","subtype":"error_during_execution","is_error":true,"uuid":"r"}"#,
        );
        assert_eq!(failed.events[0].event_type, "session.failed");
        assert!(failed.final_result.expect("final").is_error);

        let unknown = parse_stdout_line(r#"{"type":"mystery","uuid":"m","a":1}"#);
        assert_eq!(unknown.events[0].event_type, "unknown.provider_event");
        assert_eq!(unknown.events[0].payload["provider_event_type"], "mystery");

        let new_block = parse_stdout_line(
            r#"{"type":"assistant","message":{"content":[{"type":"hologram"}]},"uuid":"h"}"#,
        );
        assert_eq!(new_block.events[0].event_type, "unknown.provider_event");
    }

    #[test]
    fn malformed_lines_become_warnings() {
        for line in ["not json {", "[1,2]", "\"just a string\""] {
            let parsed = parse_stdout_line(line);
            assert_eq!(parsed.events.len(), 1, "{line}");
            assert_eq!(parsed.events[0].event_type, "provider.warning");
        }
        assert!(parse_stdout_line("   ").events.is_empty());
    }

    #[test]
    fn long_text_is_truncated_on_char_boundaries() {
        let long = "é".repeat(TEXT_CHARS + 10);
        let cut = truncate(&long, TEXT_CHARS);
        assert_eq!(cut.chars().count(), TEXT_CHARS + 1);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn stderr_lines_become_warnings() {
        assert!(parse_stderr_line("   ").is_none());
        let event = parse_stderr_line("warning: something odd").expect("event");
        assert_eq!(event.event_type, "provider.warning");
        assert_eq!(event.payload["provider_event_type"], "stderr");
    }
}
