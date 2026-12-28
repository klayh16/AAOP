//! The agent-reported part of a checkpoint (TDS §5.12): the task prompt asks the agent to end
//! with a fenced ```aaop_checkpoint JSON block. It is parsed from the final result text before
//! that text is shortened for storage. A missing or malformed block is not an error.

use serde_json::{Map, Value};

pub const FENCE: &str = "aaop_checkpoint";
pub const LISTS: [&str; 4] = [
    "confirmed",
    "rejected_hypotheses",
    "next_steps",
    "open_questions",
];
pub const MAX_ITEMS: usize = 20;
pub const MAX_ITEM_CHARS: usize = 500;

/// The closing instruction added to every task prompt.
pub fn instruction() -> String {
    format!(
        "\nAt the very end of your final message, add a fenced code block tagged {FENCE} containing \
JSON with four lists of short strings: \"confirmed\" (facts you verified), \"rejected_hypotheses\" \
(ideas you ruled out), \"next_steps\" and \"open_questions\". Example:\n```{FENCE}\n\
{{\"confirmed\": [], \"rejected_hypotheses\": [], \"next_steps\": [], \"open_questions\": []}}\n```\n"
    )
}

fn clip(s: &str) -> String {
    let s = s.trim();
    if s.chars().count() > MAX_ITEM_CHARS {
        format!("{}…", s.chars().take(MAX_ITEM_CHARS).collect::<String>())
    } else {
        s.to_owned()
    }
}

/// The last well-formed block in `text`, normalised to the four lists (bounded). `None` when
/// there is no block or it is not a JSON object.
pub fn extract(text: &str) -> Option<Value> {
    let open = format!("```{FENCE}");
    let start = text.rfind(&open)? + open.len();
    let rest = &text[start..];
    let end = rest.find("```")?;
    let parsed: Value = serde_json::from_str(rest[..end].trim()).ok()?;
    let object = parsed.as_object()?;
    let mut out = Map::new();
    for key in LISTS {
        let items: Vec<Value> = object
            .get(key)
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .map(clip)
                    .filter(|s| !s.is_empty())
                    .take(MAX_ITEMS)
                    .map(Value::String)
                    .collect()
            })
            .unwrap_or_default();
        out.insert(key.into(), Value::Array(items));
    }
    Some(Value::Object(out))
}

/// Other structured reports AAOP asks for: a plan outline (planning agent) and a review
/// (reviewer agent), ADR-022.
pub const PLAN_FENCE: &str = "aaop_plan";
pub const REVIEW_FENCE: &str = "aaop_review";
pub const QUESTIONS_FENCE: &str = "aaop_questions";
/// A larger block is ignored rather than stored.
const MAX_BLOCK_BYTES: usize = 256 * 1024;

/// The JSON object in the last fenced block tagged `fence`, unchanged.
pub fn fenced_json(text: &str, fence: &str) -> Option<Value> {
    let open = format!("```{fence}");
    let start = text.rfind(&open)? + open.len();
    let rest = &text[start..];
    let end = rest.find("```")?;
    let body = rest[..end].trim();
    if body.len() > MAX_BLOCK_BYTES {
        return None;
    }
    serde_json::from_str::<Value>(body)
        .ok()
        .filter(Value::is_object)
}

/// The plan and review blocks found in `text`, parsed before the text is shortened for storage.
pub fn other_blocks(text: &str) -> Value {
    let mut out = Map::new();
    for fence in [PLAN_FENCE, REVIEW_FENCE, QUESTIONS_FENCE] {
        if let Some(v) = fenced_json(text, fence) {
            out.insert(fence.into(), v);
        }
    }
    if out.is_empty() {
        Value::Null
    } else {
        Value::Object(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn finds_plan_and_review_blocks() {
        let text = "Plan:\n```aaop_plan\n{\"milestones\": []}\n```\n```aaop_review\nnot json\n```";
        assert_eq!(other_blocks(text), json!({"aaop_plan": {"milestones": []}}));
        assert_eq!(other_blocks("nothing"), Value::Null);
        assert_eq!(
            fenced_json("```aaop_plan\n[1]\n```", PLAN_FENCE),
            None,
            "objects only"
        );
    }

    #[test]
    fn reads_the_last_block_and_bounds_it() {
        let long = "y".repeat(800);
        let text = format!(
            "Done.\n```aaop_checkpoint\n{{\"confirmed\": [\"old\"]}}\n```\nMore.\n```aaop_checkpoint\n\
{{\"confirmed\": [\"tests pass\", \"\", 3], \"next_steps\": [\"{long}\"], \"extra\": 1}}\n```"
        );
        let v = extract(&text).expect("block");
        assert_eq!(v["confirmed"], json!(["tests pass"]));
        assert_eq!(v["rejected_hypotheses"], json!([]));
        assert_eq!(
            v["next_steps"][0].as_str().expect("s").chars().count(),
            MAX_ITEM_CHARS + 1
        );
        assert!(v.get("extra").is_none());
    }

    #[test]
    fn missing_or_malformed_blocks_are_ignored() {
        assert_eq!(extract("no block here"), None);
        assert_eq!(extract("```aaop_checkpoint\n{not json\n```"), None);
        assert_eq!(extract("```aaop_checkpoint\n[1]\n```"), None);
        assert_eq!(
            extract("```aaop_checkpoint\n{\"confirmed\": []}"),
            None,
            "unclosed"
        );
        let many: Vec<String> = (0..50).map(|i| format!("\"f{i}\"")).collect();
        let v = extract(&format!(
            "```aaop_checkpoint\n{{\"confirmed\": [{}]}}\n```",
            many.join(",")
        ))
        .expect("v");
        assert_eq!(v["confirmed"].as_array().expect("a").len(), MAX_ITEMS);
    }
}
