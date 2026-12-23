//! Task checkpoints (TDS §5.12): what is known so far, assembled from what AAOP observed (`app`),
//! what the agent reported (`agent`, unverified) and what the user confirmed or wrote (`user`).
//! A new session started from a checkpoint reads this instead of the previous transcript (§10.3).

use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::domain::entities::{Checkpoint, CheckpointEntry, CheckpointSource};
use crate::domain::session::AgentSession;
use crate::domain::task::Task;
use crate::error::{AppError, AppResult};
use crate::infrastructure::database::checkpoints::{self, CheckpointContent};
use crate::infrastructure::git;
use crate::providers::claude_code::checkpoint_block::{MAX_ITEM_CHARS, MAX_ITEMS};

pub(crate) const SESSION_PREFIX: &str = "Last session: ";
pub(crate) const FILES_PREFIX: &str = "Changed files: ";
pub(crate) const VERIFY_PREFIX: &str = "Verification: ";

fn app(text: String) -> CheckpointEntry {
    CheckpointEntry {
        text,
        source: CheckpointSource::App,
    }
}

fn agent_entries(block: &Value, key: &str) -> Vec<CheckpointEntry> {
    block
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|t| CheckpointEntry {
                    text: t.to_owned(),
                    source: CheckpointSource::Agent,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn keep(
    entries: &[CheckpointEntry],
    pred: impl Fn(&CheckpointEntry) -> bool,
) -> Vec<CheckpointEntry> {
    entries.iter().filter(|e| pred(e)).cloned().collect()
}

fn content_of(c: Option<&Checkpoint>) -> CheckpointContent {
    match c {
        Some(c) => CheckpointContent {
            confirmed: c.confirmed.clone(),
            rejected_hypotheses: c.rejected_hypotheses.clone(),
            next_steps: c.next_steps.clone(),
            unverified: c.unverified.clone(),
            artifact_refs: c.artifact_refs.clone(),
        },
        None => CheckpointContent::default(),
    }
}

fn save(
    conn: &mut Connection,
    task: &Task,
    base: Option<&Checkpoint>,
    content: &CheckpointContent,
) -> AppResult<Checkpoint> {
    checkpoints::insert(
        conn,
        &task.id,
        base.map_or(0, |c| c.version),
        task.phase,
        task.requirements_version,
        content,
    )
}

/// The agent's final report for a session, if it included an `aaop_checkpoint` block: in the
/// final result (Claude Code) or in the last assistant message (Codex).
fn reported_block(conn: &Connection, session_id: &str) -> AppResult<Option<Value>> {
    let mut stmt = conn.prepare(
        "SELECT payload_json FROM agent_events WHERE session_id = ?1
           AND event_type IN ('session.completed', 'session.failed', 'assistant.message')
         ORDER BY sequence_no DESC LIMIT 20",
    )?;
    let payloads: Vec<String> = stmt
        .query_map([session_id], |r| r.get(0))?
        .filter_map(Result::ok)
        .collect();
    Ok(payloads
        .iter()
        .filter_map(|p| serde_json::from_str::<Value>(p).ok())
        .find_map(|v| v.get("aaop_checkpoint").cloned().filter(Value::is_object)))
}

/// A new version after the task's primary session ended: fresh `app` facts, this run's agent
/// report (or the previous one if it sent none) and every user entry kept as it was.
pub fn record_after_session(
    conn: &mut Connection,
    task: &Task,
    session: &AgentSession,
) -> AppResult<Checkpoint> {
    let previous = checkpoints::latest(conn, &task.id)?;
    let mut content = content_of(previous.as_ref());
    let not_app_session = |e: &CheckpointEntry| {
        !(e.source == CheckpointSource::App
            && (e.text.starts_with(SESSION_PREFIX) || e.text.starts_with(FILES_PREFIX)))
    };
    content.confirmed = keep(&content.confirmed, not_app_session);

    if let Some(block) = reported_block(conn, &session.id)? {
        let not_agent = |e: &CheckpointEntry| e.source != CheckpointSource::Agent;
        content.confirmed = keep(&content.confirmed, not_agent);
        content.rejected_hypotheses = keep(&content.rejected_hypotheses, not_agent);
        content.next_steps = keep(&content.next_steps, not_agent);
        content.unverified = keep(&content.unverified, not_agent);
        content.confirmed.extend(agent_entries(&block, "confirmed"));
        content
            .rejected_hypotheses
            .extend(agent_entries(&block, "rejected_hypotheses"));
        content
            .next_steps
            .extend(agent_entries(&block, "next_steps"));
        content
            .unverified
            .extend(agent_entries(&block, "open_questions"));
    }

    let outcome = format!(
        "{SESSION_PREFIX}{} ({})",
        session.status,
        session
            .status_reason
            .as_deref()
            .unwrap_or("no reason recorded")
    );
    let mut facts = vec![app(outcome)];
    if let (Some(dir), Some(base)) = (&task.worktree_path, &task.base_ref)
        && let Ok(diff) = git::diff(std::path::Path::new(dir), base)
    {
        let files: Vec<&str> = diff.files.iter().map(|f| f.path.as_str()).collect();
        facts.push(app(if files.is_empty() {
            format!("{FILES_PREFIX}none")
        } else {
            let shown: Vec<&str> = files.iter().take(30).copied().collect();
            let more = files.len().saturating_sub(shown.len());
            format!(
                "{FILES_PREFIX}{}{}",
                shown.join(", "),
                if more > 0 {
                    format!(" and {more} more")
                } else {
                    String::new()
                }
            )
        }));
    }
    facts.append(&mut content.confirmed);
    content.confirmed = facts;
    content.artifact_refs.retain(|r| !r.starts_with("session:"));
    content
        .artifact_refs
        .push(format!("session:{}", session.id));
    save(conn, task, previous.as_ref(), &content)
}

/// A new version with the verification verdict (replacing an older verdict).
pub fn record_verification(
    conn: &mut Connection,
    task: &Task,
    verdict: &str,
    run_ids: &[String],
) -> AppResult<Checkpoint> {
    let previous = checkpoints::latest(conn, &task.id)?;
    let mut content = content_of(previous.as_ref());
    content
        .confirmed
        .retain(|e| !(e.source == CheckpointSource::App && e.text.starts_with(VERIFY_PREFIX)));
    content
        .confirmed
        .push(app(format!("{VERIFY_PREFIX}{verdict}")));
    content
        .artifact_refs
        .retain(|r| !r.starts_with("verification:"));
    content
        .artifact_refs
        .extend(run_ids.iter().map(|id| format!("verification:{id}")));
    save(conn, task, previous.as_ref(), &content)
}

/// The lists as the user edited them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckpointEdit {
    pub confirmed: Vec<CheckpointEntry>,
    pub rejected_hypotheses: Vec<CheckpointEntry>,
    pub next_steps: Vec<CheckpointEntry>,
    pub unverified: Vec<CheckpointEntry>,
}

/// Saves the user's edit as a new version. An entry can keep the `app` or `agent` source only
/// if it is unchanged; anything new or edited is the user's. Optimistic: `expected_version`
/// must be the version the user edited.
pub fn save_user(
    conn: &mut Connection,
    task: &Task,
    expected_version: i64,
    edit: &CheckpointEdit,
) -> AppResult<Checkpoint> {
    let previous = checkpoints::latest(conn, &task.id)?;
    let before = content_of(previous.as_ref());
    let all_before: Vec<&CheckpointEntry> = before
        .confirmed
        .iter()
        .chain(&before.rejected_hypotheses)
        .chain(&before.next_steps)
        .chain(&before.unverified)
        .collect();
    let clean = |list: &[CheckpointEntry]| -> AppResult<Vec<CheckpointEntry>> {
        if list.len() > MAX_ITEMS * 3 {
            return Err(AppError::InvalidInput(
                "a checkpoint list is too long".into(),
            ));
        }
        list.iter()
            .map(|e| e.text.trim())
            .zip(list)
            .filter(|(t, _)| !t.is_empty())
            .map(|(text, e)| {
                if text.chars().count() > MAX_ITEM_CHARS * 2 {
                    return Err(AppError::InvalidInput(
                        "a checkpoint entry is too long".into(),
                    ));
                }
                let unchanged = all_before
                    .iter()
                    .any(|b| b.text == text && b.source == e.source);
                let source = if e.source == CheckpointSource::User || !unchanged {
                    CheckpointSource::User
                } else {
                    e.source
                };
                Ok(CheckpointEntry {
                    text: text.to_owned(),
                    source,
                })
            })
            .collect()
    };
    let content = CheckpointContent {
        confirmed: clean(&edit.confirmed)?,
        rejected_hypotheses: clean(&edit.rejected_hypotheses)?,
        next_steps: clean(&edit.next_steps)?,
        unverified: clean(&edit.unverified)?,
        artifact_refs: before.artifact_refs,
    };
    checkpoints::insert(
        conn,
        &task.id,
        expected_version,
        task.phase,
        task.requirements_version,
        &content,
    )
}

/// The prompt section for a new session (TDS §10.3 item 6). No transcript is included.
pub fn prompt_section(checkpoint: &Checkpoint) -> String {
    let mut out = String::from(
        "\nWhere the previous attempt left off (a summary, not the previous conversation):\n",
    );
    let label = |e: &CheckpointEntry| match e.source {
        CheckpointSource::Agent => " (unverified, reported by the previous agent)",
        _ => "",
    };
    for (title, list) in [
        ("Known", &checkpoint.confirmed),
        ("Ruled out", &checkpoint.rejected_hypotheses),
        ("Suggested next steps", &checkpoint.next_steps),
        ("Open questions", &checkpoint.unverified),
    ] {
        if list.is_empty() {
            continue;
        }
        out.push_str(&format!("{title}:\n"));
        for e in list {
            out.push_str(&format!("- {}{}\n", e.text, label(e)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cp(entries: Vec<CheckpointEntry>) -> Checkpoint {
        Checkpoint {
            id: "c".into(),
            task_id: "t".into(),
            version: 3,
            phase: crate::domain::task::TaskPhase::Unknown,
            confirmed: entries,
            rejected_hypotheses: vec![CheckpointEntry {
                text: "cache bug".into(),
                source: CheckpointSource::Agent,
            }],
            next_steps: vec![],
            unverified: vec![],
            artifact_refs: vec![],
            contract_version: 1,
            created_at: String::new(),
        }
    }

    #[test]
    fn the_prompt_marks_agent_claims_and_carries_no_transcript() {
        let s = prompt_section(&cp(vec![
            app("Changed files: a.rs".into()),
            CheckpointEntry {
                text: "tests pass".into(),
                source: CheckpointSource::Agent,
            },
        ]));
        assert!(s.contains("- Changed files: a.rs\n"));
        assert!(s.contains("- tests pass (unverified, reported by the previous agent)"));
        assert!(s.contains("Ruled out:\n- cache bug (unverified"));
        assert!(
            !s.contains("Suggested next steps"),
            "empty groups are left out"
        );
    }
}
