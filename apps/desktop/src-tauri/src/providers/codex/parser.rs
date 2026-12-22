//! `codex exec --json` lines -> normalized events. Schema: `ThreadEvent` and `ThreadItem` in
//! `codex-rs/exec/src/exec_events.rs` (see `fixtures/README.md` for what is verified).

use serde_json::{Value, json};

use crate::providers::common::{
    TEXT_CHARS, bounded_json, event, single, str_at, truncate, unknown, unparseable,
};
use crate::providers::{FinalResult, ParsedEvent, ParsedLine};

pub fn parse_stdout_line(line: &str) -> ParsedLine {
    let line = line.trim();
    if line.is_empty() {
        return ParsedLine::default();
    }
    let value: Value = match serde_json::from_str(line) {
        Ok(v @ Value::Object(_)) => v,
        _ => return unparseable(line),
    };
    let kind = str_at(&value, "type").unwrap_or("");
    match kind {
        "thread.started" => {
            let id = str_at(&value, "thread_id").map(str::to_owned);
            ParsedLine {
                events: vec![event(
                    kind,
                    "session.started",
                    "Session started",
                    json!({ "thread_id": id }),
                )],
                provider_session_id: id,
                ..ParsedLine::default()
            }
        }
        "turn.started" => single(event(kind, "turn.started", "Turn started", json!({}))),
        "turn.completed" => {
            let usage = value.get("usage").cloned().unwrap_or(Value::Null);
            ParsedLine {
                events: vec![event(
                    kind,
                    "session.completed",
                    "Run finished",
                    json!({ "usage": usage }),
                )],
                usage: Some(json!({ "tokens": usage, "estimated_cost_usd": null })),
                final_result: Some(FinalResult {
                    is_error: false,
                    subtype: Some("completed".into()),
                }),
                ..ParsedLine::default()
            }
        }
        "turn.failed" => {
            let message = value
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("turn failed");
            ParsedLine {
                events: vec![event(
                    kind,
                    "session.failed",
                    &format!("Run failed: {message}"),
                    json!({ "error": truncate(message, TEXT_CHARS) }),
                )],
                final_result: Some(FinalResult {
                    is_error: true,
                    subtype: Some("failed".into()),
                }),
                ..ParsedLine::default()
            }
        }
        "error" => {
            let message = str_at(&value, "message").unwrap_or("error");
            single(event(
                kind,
                "provider.error",
                message,
                json!({ "message": truncate(message, TEXT_CHARS) }),
            ))
        }
        "item.started" | "item.updated" | "item.completed" => match value.get("item") {
            Some(item) => item_event(kind, item).map_or_else(ParsedLine::default, single),
            None => unknown(kind, &value),
        },
        _ => unknown(kind, &value),
    }
}

fn status_of(item: &Value) -> &str {
    str_at(item, "status").unwrap_or("")
}

/// One item lifecycle step; `None` for steps that add nothing (e.g. a message being written).
fn item_event(kind: &str, item: &Value) -> Option<ParsedEvent> {
    let item_type = str_at(item, "type").unwrap_or("");
    let provider_type = format!("{kind}/{item_type}");
    let started = kind == "item.started";
    let completed = kind == "item.completed";
    let id = item.get("id").cloned().unwrap_or(Value::Null);
    let mut e = match item_type {
        "agent_message" if completed => {
            let text = str_at(item, "text").unwrap_or("");
            event(
                &provider_type,
                "assistant.message",
                text,
                json!({
                    "text": truncate(text, TEXT_CHARS),
                    // The final message may carry the agent's checkpoint report (TDS §5.12).
                    "aaop_checkpoint": crate::providers::checkpoint_block::extract(text),
                    "aaop_blocks": crate::providers::checkpoint_block::other_blocks(text),
                }),
            )
        }
        "reasoning" if completed => {
            let text = str_at(item, "text").unwrap_or("");
            event(
                &provider_type,
                "assistant.reasoning",
                text,
                json!({ "text": truncate(text, TEXT_CHARS) }),
            )
        }
        "command_execution" if started || completed => {
            let command = str_at(item, "command").unwrap_or("");
            let event_type = if started {
                "tool.started"
            } else if status_of(item) == "completed"
                && item.get("exit_code").and_then(Value::as_i64) == Some(0)
            {
                "tool.completed"
            } else {
                "tool.failed"
            };
            event(
                &provider_type,
                event_type,
                &format!("Shell: {command}"),
                json!({
                    "tool_use_id": id,
                    "tool_name": "Shell",
                    "input": { "command": command },
                    "status": item.get("status"),
                    "exit_code": item.get("exit_code"),
                    "output": truncate(str_at(item, "aggregated_output").unwrap_or(""), TEXT_CHARS),
                }),
            )
        }
        "file_change" if completed => {
            let paths: Vec<&str> = item
                .get("changes")
                .and_then(Value::as_array)
                .map(|c| c.iter().filter_map(|x| str_at(x, "path")).collect())
                .unwrap_or_default();
            let event_type = if status_of(item) == "completed" {
                "tool.completed"
            } else {
                "tool.failed"
            };
            event(
                &provider_type,
                event_type,
                &format!("Edit: {}", paths.join(", ")),
                json!({ "tool_use_id": id, "tool_name": "Edit", "changes": bounded_json(item.get("changes").unwrap_or(&Value::Null)), "status": item.get("status") }),
            )
        }
        "mcp_tool_call" if started || completed => {
            let name = format!(
                "{}.{}",
                str_at(item, "server").unwrap_or("?"),
                str_at(item, "tool").unwrap_or("?")
            );
            let event_type = if started {
                "tool.started"
            } else if status_of(item) == "completed" {
                "tool.completed"
            } else {
                "tool.failed"
            };
            event(
                &provider_type,
                event_type,
                &name,
                json!({ "tool_use_id": id, "tool_name": name, "input": bounded_json(item.get("arguments").unwrap_or(&Value::Null)), "error": item.get("error") }),
            )
        }
        "web_search" if completed => event(
            &provider_type,
            "tool.completed",
            &format!("Web search: {}", str_at(item, "query").unwrap_or("")),
            json!({ "tool_use_id": id, "tool_name": "WebSearch", "input": { "query": item.get("query") } }),
        ),
        "todo_list" => event(
            &provider_type,
            "plan.updated",
            "Plan updated",
            json!({ "items": bounded_json(item.get("items").unwrap_or(&Value::Null)) }),
        ),
        "error" => event(
            &provider_type,
            "provider.warning",
            str_at(item, "message").unwrap_or("warning"),
            json!({ "message": item.get("message"), "severity": item.get("severity") }),
        ),
        // Known types at a step that adds nothing (messages and reasoning being written).
        "agent_message" | "reasoning" | "command_execution" | "file_change" | "mcp_tool_call"
        | "web_search" => return None,
        _ => {
            let line = unknown(&provider_type, item);
            return line.events.into_iter().next();
        }
    };
    if let Some(id) = item.get("id").and_then(Value::as_str) {
        e.provider_event_id = Some(format!("{kind}:{id}"));
    }
    Some(e)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn types(fixture: &str) -> Vec<String> {
        fixture
            .lines()
            .flat_map(|l| parse_stdout_line(l).events)
            .map(|e| e.event_type)
            .collect()
    }

    #[test]
    fn a_run_built_from_the_published_schema_normalizes() {
        let fixture = include_str!("fixtures/run-from-schema.jsonl");
        assert_eq!(
            types(fixture),
            [
                "session.started",
                "turn.started",
                "plan.updated",
                "assistant.reasoning",
                "tool.started",
                "tool.completed",
                "tool.failed",
                "tool.completed",
                "tool.started",
                "tool.completed",
                "provider.warning",
                "unknown.provider_event",
                "assistant.message",
                "session.completed",
            ]
        );
        let first = parse_stdout_line(fixture.lines().next().expect("line"));
        assert_eq!(
            first.provider_session_id.as_deref(),
            Some("0199a213-81c0-7800-8aa1-bbab2a035a53")
        );
        let last = parse_stdout_line(fixture.lines().last().expect("line"));
        assert_eq!(last.final_result.as_ref().map(|f| f.is_error), Some(false));
        let message = fixture
            .lines()
            .flat_map(|l| parse_stdout_line(l).events)
            .find(|e| e.event_type == "assistant.message")
            .expect("msg");
        assert_eq!(
            message.payload["aaop_checkpoint"]["confirmed"][0],
            "hello.txt exists"
        );
        let unknown = fixture
            .lines()
            .flat_map(|l| parse_stdout_line(l).events)
            .find(|e| e.event_type == "unknown.provider_event")
            .expect("unknown");
        assert_eq!(
            unknown.payload["raw"]["note"], "from a newer Codex",
            "unknown items are kept"
        );
    }

    #[test]
    fn a_real_run_without_a_valid_login_fails_with_the_reason() {
        let fixture = include_str!("fixtures/not-logged-in-0.179.0.jsonl");
        assert_eq!(
            types(fixture),
            [
                "session.started",
                "turn.started",
                "provider.error",
                "session.failed"
            ]
        );
        let failed = parse_stdout_line(fixture.lines().last().expect("line"));
        assert_eq!(failed.final_result.as_ref().map(|f| f.is_error), Some(true));
        assert!(failed.events[0].summary.contains("could not be refreshed"));
    }

    #[test]
    fn garbage_is_kept_as_a_warning() {
        assert_eq!(
            parse_stdout_line("not json").events[0].event_type,
            "provider.warning"
        );
        assert!(parse_stdout_line("").events.is_empty());
    }
}
