//! Handoffs between plan steps (ADR-022): what a merged step leaves for the steps after it.
//!
//! A step's handoff note is built from its task's latest checkpoint and the agent's last reply.
//! It is committed as `docs/plan/handoffs/<key>.md` on the plan branch when the step is merged,
//! and the prompt of a later step carries the full notes of its direct dependencies and short
//! summaries of its indirect ones, within a size budget (TDS §10.3: concise, with references).

use std::collections::{HashSet, VecDeque};

use rusqlite::Connection;
use serde_json::Value;

use crate::application::checkpoints::{FILES_PREFIX, SESSION_PREFIX, VERIFY_PREFIX};
use crate::application::worktrees::slug;
use crate::domain::entities::{Checkpoint, CheckpointEntry, CheckpointSource};
use crate::domain::plan::{PlanStep, StepStatus};
use crate::error::AppResult;
use crate::infrastructure::database::{checkpoints, sessions};

/// The plan section a step's prompt gives to what came before it.
pub const CONTEXT_BUDGET: usize = 6_000;
const REPLY_CHARS: usize = 1_500;
const SUMMARY_CHARS: usize = 600;
pub const HANDOFF_DIR: &str = "docs/plan/handoffs";

pub fn handoff_path(key: &str) -> String {
    format!("{HANDOFF_DIR}/{}.md", slug(key))
}

fn clip(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_owned();
    }
    format!("{}…", text.chars().take(max).collect::<String>().trim_end())
}

/// `text` without its fenced block tagged `fence` (a cut-off block is dropped too).
pub fn without_block(text: &str, fence: &str) -> String {
    let open = format!("```{fence}");
    let Some(start) = text.find(&open) else {
        return text.trim().to_owned();
    };
    let rest = &text[start + open.len()..];
    let tail = rest.find("```").map_or("", |end| &rest[end + 3..]);
    format!("{}{}", &text[..start], tail).trim().to_owned()
}

/// The last thing the step's agent said (its final result or last message), without the
/// checkpoint block.
fn last_reply(conn: &Connection, task_id: &str) -> AppResult<String> {
    let Some(session_id) = sessions::primary_session_id(conn, task_id)? else {
        return Ok(String::new());
    };
    let mut stmt = conn.prepare(
        "SELECT event_type, payload_json FROM agent_events WHERE session_id = ?1
           AND event_type IN ('session.completed', 'assistant.message')
         ORDER BY sequence_no DESC LIMIT 20",
    )?;
    let rows: Vec<(String, String)> = stmt
        .query_map([&session_id], |r| Ok((r.get(0)?, r.get(1)?)))?
        .filter_map(Result::ok)
        .collect();
    let text = rows
        .iter()
        .filter_map(|(kind, payload)| {
            let v = serde_json::from_str::<Value>(payload).ok()?;
            let key = if kind == "assistant.message" {
                "text"
            } else {
                "result"
            };
            v.get(key).and_then(Value::as_str).map(str::to_owned)
        })
        .find(|t| !t.trim().is_empty())
        .unwrap_or_default();
    Ok(without_block(&text, "aaop_checkpoint"))
}

fn line(e: &CheckpointEntry) -> String {
    match e.source {
        CheckpointSource::Agent => format!("- {} (reported by the agent, unverified)", e.text),
        _ => format!("- {}", e.text),
    }
}

/// The handoff note of a step, as markdown.
pub fn note_from(step: &PlanStep, reply: &str, checkpoint: Option<&Checkpoint>) -> String {
    let mut out = format!("# Handoff: {} ({})\n\n", step.title, step.key);
    if step.status == StepStatus::Skipped {
        out.push_str("This step was skipped; it left nothing in the plan branch.\n");
        return out;
    }
    out.push_str("## What was done\n");
    if reply.trim().is_empty() {
        out.push_str("The agent left no summary.\n");
    } else {
        out.push_str(&clip(reply, REPLY_CHARS));
        out.push('\n');
    }
    let Some(cp) = checkpoint else {
        return out;
    };
    let app_line = |prefix: &str| {
        cp.confirmed
            .iter()
            .find(|e| e.source == CheckpointSource::App && e.text.starts_with(prefix))
            .map(|e| e.text[prefix.len()..].to_owned())
    };
    out.push_str(&format!(
        "\n## Files changed\n{}\n",
        app_line(FILES_PREFIX).unwrap_or_else(|| "not recorded".into())
    ));
    let known: Vec<&CheckpointEntry> = cp
        .confirmed
        .iter()
        .filter(|e| {
            !(e.source == CheckpointSource::App
                && [SESSION_PREFIX, FILES_PREFIX, VERIFY_PREFIX]
                    .iter()
                    .any(|p| e.text.starts_with(p)))
        })
        .collect();
    for (title, list) in [
        ("Known", known),
        ("Ruled out", cp.rejected_hypotheses.iter().collect()),
        ("Open questions", cp.unverified.iter().collect()),
        ("Left for later", cp.next_steps.iter().collect()),
    ] {
        if list.is_empty() {
            continue;
        }
        out.push_str(&format!("\n## {title}\n"));
        for e in list {
            out.push_str(&line(e));
            out.push('\n');
        }
    }
    out.push_str(&format!(
        "\n## Checks\n{}\n",
        app_line(VERIFY_PREFIX).unwrap_or_else(|| "No checks ran.".into())
    ));
    out
}

/// One or two lines for an indirect ancestor: what it established and ruled out.
pub fn summary_from(step: &PlanStep, checkpoint: Option<&Checkpoint>) -> String {
    let mine = |list: &[CheckpointEntry]| {
        list.iter()
            .filter(|e| e.source != CheckpointSource::App)
            .map(|e| e.text.clone())
            .collect::<Vec<_>>()
    };
    let mut text = format!("- {} (`{}`)", step.title, handoff_path(&step.key));
    if let Some(cp) = checkpoint {
        let known = mine(&cp.confirmed);
        let ruled_out = mine(&cp.rejected_hypotheses);
        if !known.is_empty() {
            text.push_str(&format!(": known: {}", known.join("; ")));
        }
        if !ruled_out.is_empty() {
            text.push_str(&format!(". Ruled out: {}", ruled_out.join("; ")));
        }
    }
    clip(&text, SUMMARY_CHARS)
}

/// The step's ancestors that are not direct dependencies, nearest first, each once.
pub fn indirect_ancestors<'a>(step: &PlanStep, steps: &'a [PlanStep]) -> Vec<&'a PlanStep> {
    let by_key = |k: &str| steps.iter().find(|s| s.key == k);
    let direct: HashSet<&str> = step.depends_on.iter().map(String::as_str).collect();
    let mut seen: HashSet<String> = direct.iter().map(|k| (*k).to_owned()).collect();
    seen.insert(step.key.clone());
    let mut queue: VecDeque<&str> = VecDeque::new();
    for key in &step.depends_on {
        if let Some(s) = by_key(key) {
            queue.extend(s.depends_on.iter().map(String::as_str));
        }
    }
    let mut out = Vec::new();
    while let Some(key) = queue.pop_front() {
        if !seen.insert(key.to_owned()) {
            continue;
        }
        if let Some(s) = by_key(key) {
            out.push(s);
            queue.extend(s.depends_on.iter().map(String::as_str));
        }
    }
    out
}

/// Puts full notes (direct dependencies) and summaries (indirect ones) in order until the
/// budget is used; what does not fit is named with a pointer to its file.
pub fn fit(direct: &[(String, String)], indirect: &[(String, String)], budget: usize) -> String {
    let mut out = String::new();
    let mut left_out: Vec<String> = Vec::new();
    for (key, note) in direct {
        let room = budget.saturating_sub(out.len());
        if note.len() <= room {
            out.push_str(note);
            out.push('\n');
        } else if out.is_empty() && room > 200 {
            let cut = clip(note, room.saturating_sub(120) / 4 * 3);
            out.push_str(&cut);
            out.push_str(&format!("\n(Full note: `{}`.)\n\n", handoff_path(key)));
        } else {
            left_out.push(key.clone());
        }
    }
    if !indirect.is_empty() {
        let header = "Earlier steps this builds on indirectly:\n";
        let mut part = String::new();
        for (key, summary) in indirect {
            if out.len() + header.len() + part.len() + summary.len() < budget {
                part.push_str(summary);
                part.push('\n');
            } else {
                left_out.push(key.clone());
            }
        }
        if !part.is_empty() {
            out.push_str(header);
            out.push_str(&part);
        }
    }
    if !left_out.is_empty() {
        out.push_str(&format!(
            "More in `{HANDOFF_DIR}/` ({}); read them if you need the details.\n",
            left_out.join(", ")
        ));
    }
    out
}

pub fn note(conn: &Connection, step: &PlanStep) -> AppResult<String> {
    let (reply, checkpoint) = match &step.task_id {
        Some(task_id) => (
            last_reply(conn, task_id)?,
            checkpoints::latest(conn, task_id)?,
        ),
        None => (String::new(), None),
    };
    Ok(note_from(step, &reply, checkpoint.as_ref()))
}

/// The "what came before" part of a step's prompt.
pub fn dependency_context(
    conn: &Connection,
    step: &PlanStep,
    steps: &[PlanStep],
) -> AppResult<String> {
    let mut direct = Vec::new();
    for key in &step.depends_on {
        if let Some(dep) = steps.iter().find(|s| &s.key == key) {
            direct.push((dep.key.clone(), note(conn, dep)?));
        }
    }
    let mut indirect = Vec::new();
    for dep in indirect_ancestors(step, steps) {
        let checkpoint = match &dep.task_id {
            Some(id) => checkpoints::latest(conn, id)?,
            None => None,
        };
        indirect.push((dep.key.clone(), summary_from(dep, checkpoint.as_ref())));
    }
    if direct.is_empty() && indirect.is_empty() {
        return Ok(String::new());
    }
    let mut out = String::from("\nWhat the steps before this one left for it:\n\n");
    out.push_str(&fit(&direct, &indirect, CONTEXT_BUDGET));
    out.push_str(&format!(
        "Handoff notes of every merged step are in `{HANDOFF_DIR}/`.\n"
    ));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::task::TaskPhase;

    fn step(key: &str, deps: &[&str]) -> PlanStep {
        PlanStep {
            id: key.into(),
            plan_id: "p".into(),
            milestone_id: "m".into(),
            position: 0,
            key: key.into(),
            title: format!("Step {key}"),
            objective: String::new(),
            sections: vec![],
            constraints: vec![],
            acceptance_criteria: vec![],
            depends_on: deps.iter().map(|d| (*d).to_owned()).collect(),
            task_id: None,
            status: StepStatus::Merged,
            status_reason: None,
            auto_retries_used: 0,
            orchestrated_session_id: None,
            snapshot_commit: None,
            merge_commit: None,
            review: None,
            review_session_id: None,
            updated_at: String::new(),
        }
    }

    fn entry(text: &str, source: CheckpointSource) -> CheckpointEntry {
        CheckpointEntry {
            text: text.into(),
            source,
        }
    }

    fn checkpoint() -> Checkpoint {
        Checkpoint {
            id: "c".into(),
            task_id: "t".into(),
            version: 3,
            phase: TaskPhase::Unknown,
            confirmed: vec![
                entry(
                    "Last session: completed (provider reported success)",
                    CheckpointSource::App,
                ),
                entry("Changed files: data.json, store.py", CheckpointSource::App),
                entry("Verification: passed", CheckpointSource::App),
                entry("Items are stored in data.json", CheckpointSource::Agent),
                entry("Use UTC timestamps", CheckpointSource::User),
            ],
            rejected_hypotheses: vec![entry("SQLite is overkill here", CheckpointSource::Agent)],
            next_steps: vec![entry("Add a lock file", CheckpointSource::Agent)],
            unverified: vec![entry("Max items?", CheckpointSource::Agent)],
            artifact_refs: vec![],
            contract_version: 1,
            created_at: String::new(),
        }
    }

    #[test]
    fn a_note_has_every_section_without_the_app_bookkeeping() {
        let note = note_from(&step("a", &[]), "Built the store.\n", Some(&checkpoint()));
        assert!(note.contains("# Handoff: Step a (a)"));
        assert!(note.contains("## What was done\nBuilt the store."));
        assert!(note.contains("## Files changed\ndata.json, store.py"));
        assert!(
            note.contains("- Items are stored in data.json (reported by the agent, unverified)")
        );
        assert!(
            note.contains("- Use UTC timestamps\n"),
            "the user's entries are not flagged"
        );
        assert!(note.contains("## Ruled out\n- SQLite is overkill here"));
        assert!(note.contains("## Open questions\n- Max items?"));
        assert!(note.contains("## Left for later\n- Add a lock file"));
        assert!(note.contains("## Checks\npassed"));
        assert!(!note.contains("Last session"));
        let summary = summary_from(&step("a", &[]), Some(&checkpoint()));
        assert!(summary.contains("known: Items are stored in data.json; Use UTC timestamps"));
        assert!(summary.contains("Ruled out: SQLite is overkill here"));
        assert!(summary.contains("`docs/plan/handoffs/a.md`"));
        assert!(!summary.contains("Changed files"));
    }

    #[test]
    fn indirect_ancestors_are_nearest_first_and_once() {
        // a <- b <- c, and a diamond: a <- x, a <- y, d depends on x and y.
        let steps = vec![
            step("a", &[]),
            step("b", &["a"]),
            step("c", &["b"]),
            step("x", &["a"]),
            step("y", &["a"]),
            step("d", &["x", "y"]),
            step("e", &["d", "x"]),
        ];
        let keys = |s: &PlanStep| {
            indirect_ancestors(s, &steps)
                .iter()
                .map(|x| x.key.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(keys(&steps[2]), ["a"]);
        assert_eq!(keys(&steps[5]), ["a"], "the diamond's top once");
        assert_eq!(keys(&steps[6]), ["y", "a"], "x is direct, so not repeated");
        assert!(keys(&steps[0]).is_empty());
    }

    #[test]
    fn the_budget_keeps_direct_notes_first_and_points_to_the_rest() {
        let direct = vec![
            ("b".to_owned(), "B".repeat(300)),
            ("c".to_owned(), "C".repeat(300)),
        ];
        let indirect = vec![("a".to_owned(), "- a summary".to_owned())];
        let all = fit(&direct, &indirect, 2_000);
        assert!(all.contains(&"B".repeat(300)) && all.contains(&"C".repeat(300)));
        assert!(all.contains("- a summary") && !all.contains("More in"));

        let tight = fit(&direct, &indirect, 400);
        assert!(tight.contains(&"B".repeat(300)));
        assert!(!tight.contains(&"C".repeat(300)));
        assert!(tight.contains("- a summary"), "a short summary still fits");
        assert!(tight.contains("More in `docs/plan/handoffs/` (c)"));
        let tighter = fit(&direct, &indirect, 320);
        assert!(tighter.contains("More in `docs/plan/handoffs/` (c, a)"));

        let huge = vec![("b".to_owned(), "B".repeat(5_000))];
        let cut = fit(&huge, &[], 1_000);
        assert!(cut.len() < 1_000);
        assert!(cut.contains("(Full note: `docs/plan/handoffs/b.md`.)"));
    }

    #[test]
    fn blocks_are_removed_from_replies() {
        assert_eq!(
            without_block("Done.\n```aaop_checkpoint\n{}\n```", "aaop_checkpoint"),
            "Done."
        );
        assert_eq!(handoff_path("M1 DB"), "docs/plan/handoffs/m1-db.md");
    }
}
