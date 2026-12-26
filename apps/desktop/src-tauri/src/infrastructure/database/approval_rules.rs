//! Approval rules and each project's automatic approval (ADR-025).

use rusqlite::{Connection, Row, params};
use serde::{Deserialize, Serialize};

use crate::domain::approval_rules::{
    ApprovalRule, AutoMode, RuleKind, RuleVerdict, evaluate, evaluate_in, pattern_problem,
};
use crate::domain::{new_id, now_utc};
use crate::error::{AppError, AppResult};

const COLUMNS: &str = "id, project_id, kind, pattern, note, created_at";

fn from_row(row: &Row<'_>) -> rusqlite::Result<ApprovalRule> {
    Ok(ApprovalRule {
        id: row.get("id")?,
        project_id: row.get("project_id")?,
        kind: row.get("kind")?,
        pattern: row.get("pattern")?,
        note: row.get("note")?,
        created_at: row.get("created_at")?,
    })
}

/// Rules for every project, then the project's own (both apply).
pub fn for_project(conn: &Connection, project_id: Option<&str>) -> AppResult<Vec<ApprovalRule>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM approval_rules
         WHERE project_id IS NULL OR project_id = ?1
         ORDER BY project_id IS NOT NULL, created_at"
    ))?;
    let rows = stmt.query_map([project_id], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Only the rules set on one scope: every project (`None`) or one project.
pub fn list(conn: &Connection, project_id: Option<&str>) -> AppResult<Vec<ApprovalRule>> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {COLUMNS} FROM approval_rules WHERE project_id IS ?1 ORDER BY created_at"
    ))?;
    let rows = stmt.query_map([project_id], from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn add(
    conn: &Connection,
    project_id: Option<&str>,
    kind: RuleKind,
    pattern: &str,
    note: Option<&str>,
) -> AppResult<ApprovalRule> {
    if let Some(problem) = pattern_problem(pattern) {
        return Err(AppError::InvalidInput(problem.into()));
    }
    let id = new_id();
    conn.execute(
        "INSERT INTO approval_rules (id, project_id, kind, pattern, note, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            id,
            project_id,
            kind,
            pattern.trim(),
            note.map(str::trim).filter(|n| !n.is_empty()),
            now_utc()
        ],
    )?;
    Ok(conn.query_row(
        &format!("SELECT {COLUMNS} FROM approval_rules WHERE id = ?1"),
        [&id],
        from_row,
    )?)
}

pub fn delete(conn: &Connection, id: &str) -> AppResult<()> {
    let n = conn.execute("DELETE FROM approval_rules WHERE id = ?1", [id])?;
    if n == 0 {
        return Err(AppError::NotFound {
            entity: "approval rule",
            id: id.to_owned(),
        });
    }
    Ok(())
}

/// The project and folder of a session, when it has them.
fn session_scope(conn: &Connection, session_id: Option<&str>) -> (Option<String>, Option<String>) {
    match session_id {
        Some(id) => conn
            .query_row(
                "SELECT project_id, working_directory FROM agent_sessions WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or((None, None)),
        None => (None, None),
    }
}

/// Whether a session launched with the shell sandbox (ADR-027).
fn session_sandboxed(conn: &Connection, session_id: Option<&str>) -> bool {
    session_id.is_some_and(|id| {
        conn.query_row(
            "SELECT sandboxed FROM agent_sessions WHERE id = ?1",
            [id],
            |r| r.get::<_, i64>(0),
        )
        .map(|v| v != 0)
        .unwrap_or(false)
    })
}

/// A request read against the rules of its session's project and that project's mode. A session
/// outside any project gets the rules for every project and no automatic approval.
pub fn verdict(
    conn: &Connection,
    session_id: Option<&str>,
    tool_name: &str,
    input: &serde_json::Value,
) -> AppResult<RuleVerdict> {
    let (project_id, folder) = session_scope(conn, session_id);
    let rules = for_project(conn, project_id.as_deref())?;
    let mode = match &project_id {
        Some(id) => auto_mode(conn, id).unwrap_or(AutoMode::Off),
        None => AutoMode::Off,
    };
    Ok(evaluate_in(
        tool_name,
        input,
        folder.as_deref(),
        &rules,
        mode,
        session_sandboxed(conn, session_id),
    ))
}

/// A rule the user is thinking of adding from an approval; nothing is stored.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleCandidate {
    pub kind: RuleKind,
    pub pattern: String,
    /// `true`: every project; otherwise the approval's project.
    #[serde(default)]
    pub all_projects: bool,
}

/// What a pending request would get with some more rules (TDS §14.5a).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RulePreview {
    pub project_id: Option<String>,
    pub project_name: Option<String>,
    pub mode: AutoMode,
    pub verdict: RuleVerdict,
    /// The stored always-ask rules this request matches; allow rules never win over them.
    pub blocking_ask: Vec<ApprovalRule>,
}

pub fn preview(
    conn: &Connection,
    approval_id: &str,
    candidates: &[RuleCandidate],
) -> AppResult<RulePreview> {
    let approval = super::approvals::get(conn, approval_id)?;
    let (mut project_id, folder) = session_scope(conn, approval.session_id.as_deref());
    if project_id.is_none()
        && let Some(task) = &approval.task_id
    {
        project_id = conn
            .query_row("SELECT project_id FROM tasks WHERE id = ?1", [task], |r| {
                r.get(0)
            })
            .ok();
    }
    let project_name: Option<String> = match &project_id {
        Some(id) => conn
            .query_row("SELECT name FROM projects WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .ok(),
        None => None,
    };
    let stored = for_project(conn, project_id.as_deref())?;
    let mut rules = stored.clone();
    for (i, c) in candidates.iter().enumerate() {
        if let Some(problem) = pattern_problem(&c.pattern) {
            return Err(AppError::InvalidInput(format!(
                "{}: {problem}",
                c.pattern.trim()
            )));
        }
        if !c.all_projects && project_id.is_none() {
            return Err(AppError::InvalidInput(
                "this request belongs to no project; add the rule for every project".into(),
            ));
        }
        rules.push(ApprovalRule {
            id: format!("candidate-{i}"),
            project_id: if c.all_projects {
                None
            } else {
                project_id.clone()
            },
            kind: c.kind,
            pattern: c.pattern.trim().to_owned(),
            note: None,
            created_at: String::new(),
        });
    }
    let mode = match &project_id {
        Some(id) => auto_mode(conn, id).unwrap_or(AutoMode::Off),
        None => AutoMode::Off,
    };
    let input = approval
        .operation_payload
        .get("input")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let verdict = evaluate_in(
        approval.tool_name.as_deref().unwrap_or(""),
        &input,
        folder.as_deref(),
        &rules,
        mode,
        session_sandboxed(conn, approval.session_id.as_deref()),
    );
    let blocking_ask = stored
        .into_iter()
        .filter(|r| r.kind == RuleKind::Ask && verdict.matched.iter().any(|m| m.id == r.id))
        .collect();
    Ok(RulePreview {
        project_id,
        project_name,
        mode,
        verdict,
        blocking_ask,
    })
}

pub fn auto_mode(conn: &Connection, project_id: &str) -> AppResult<AutoMode> {
    Ok(conn.query_row(
        "SELECT approval_auto FROM projects WHERE id = ?1",
        [project_id],
        |r| r.get(0),
    )?)
}

pub fn set_auto_mode(conn: &Connection, project_id: &str, mode: AutoMode) -> AppResult<()> {
    let n = conn.execute(
        "UPDATE projects SET approval_auto = ?2, updated_at = ?3 WHERE id = ?1",
        params![project_id, mode, now_utc()],
    )?;
    if n == 0 {
        return Err(AppError::NotFound {
            entity: "project",
            id: project_id.to_owned(),
        });
    }
    Ok(())
}

/// A pattern the user approved by hand several times that no rule covers yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleSuggestion {
    pub pattern: String,
    pub count: usize,
    pub last_at: String,
}

/// How often an allow rule covered part of a request in the window.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleUsage {
    pub rule_id: String,
    pub count: usize,
}

/// An allow rule that cannot let anything through, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UselessRule {
    pub rule_id: String,
    /// A short label for the rule list.
    pub reason: String,
    /// The whole explanation.
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleInsights {
    pub days: i64,
    pub suggestions: Vec<RuleSuggestion>,
    pub usage: Vec<RuleUsage>,
    pub never_applies: Vec<UselessRule>,
}

/// Days of history the insights read.
pub const INSIGHT_DAYS: i64 = 14;
/// Hand approvals of the same pattern before it is suggested.
pub const SUGGEST_AFTER: usize = 3;
const INSIGHT_LIMIT: i64 = 1_000;

/// A pattern worth offering as a rule: not tied to one URL, and not a one-letter shell
/// function the agent defined for itself (`t npm …`).
fn worth_suggesting(pattern: &str) -> bool {
    let first = pattern.split_whitespace().next().unwrap_or("");
    !pattern.contains("://") && first.chars().count() > 1
}

/// What the project's recent requests say about its rules: patterns approved by hand that a
/// rule could cover, how much each allow rule is used, and allow rules that never apply.
pub fn insights(conn: &Connection, project_id: &str) -> AppResult<RuleInsights> {
    use crate::domain::approval_rules::PartOutcome;
    use crate::domain::entities::RiskLevel;
    let since = (chrono::Utc::now() - chrono::Duration::days(INSIGHT_DAYS))
        .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
    let rules = for_project(conn, Some(project_id))?;
    let mode = auto_mode(conn, project_id).unwrap_or(AutoMode::Off);
    let mut stmt = conn.prepare(
        "SELECT a.tool_name, a.operation_payload_json, a.decision_source, a.requested_at,
                s.working_directory
         FROM approvals a JOIN agent_sessions s ON s.id = a.session_id
         WHERE s.project_id = ?1 AND a.requested_at >= ?2
         ORDER BY a.requested_at DESC LIMIT ?3",
    )?;
    let rows = stmt
        .query_map(rusqlite::params![project_id, since, INSIGHT_LIMIT], |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;

    let mut used: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    let mut suggested: std::collections::HashMap<String, (usize, String)> =
        std::collections::HashMap::new();
    for (tool, payload, source, at, cwd) in rows {
        let payload: serde_json::Value = serde_json::from_str(&payload).unwrap_or_default();
        let input = payload.get("input").cloned().unwrap_or_default();
        let verdict = evaluate(
            tool.as_deref().unwrap_or(""),
            &input,
            cwd.as_deref(),
            &rules,
            if mode == AutoMode::Off {
                AutoMode::Low
            } else {
                mode
            },
        );
        let by_hand = matches!(source.as_deref(), Some("user" | "policy"));
        let mut seen = std::collections::HashSet::new();
        for part in &verdict.parts {
            if part.outcome == PartOutcome::AllowedByRule
                && let Some(rule) = &part.rule
            {
                *used.entry(rule.clone()).or_default() += 1;
            }
            let uncovered = matches!(part.outcome, PartOutcome::NotCovered | PartOutcome::Risky)
                || (mode == AutoMode::Rules && part.outcome == PartOutcome::BuiltinSafe);
            let high = matches!(part.risk_level, Some(RiskLevel::High | RiskLevel::Critical));
            if by_hand
                && uncovered
                && !high
                && !part.opaque
                && let Some(pattern) = &part.suggestion
                && seen.insert(pattern.clone())
            {
                let entry = suggested.entry(pattern.clone()).or_insert((0, at.clone()));
                entry.0 += 1;
                if at > entry.1 {
                    entry.1 = at.clone();
                }
            }
        }
    }

    let mut suggestions: Vec<RuleSuggestion> = suggested
        .into_iter()
        .filter(|(pattern, (count, _))| *count >= SUGGEST_AFTER && worth_suggesting(pattern))
        .map(|(pattern, (count, last_at))| RuleSuggestion {
            pattern,
            count,
            last_at,
        })
        .collect();
    suggestions.sort_by(|a, b| b.count.cmp(&a.count).then(a.pattern.cmp(&b.pattern)));
    suggestions.truncate(8);

    let asks: Vec<ApprovalRule> = rules
        .iter()
        .filter(|r| r.kind == RuleKind::Ask)
        .cloned()
        .collect();
    let mut usage = Vec::new();
    let mut never_applies = Vec::new();
    for rule in rules.iter().filter(|r| r.kind == RuleKind::Allow) {
        let count = used.get(rule.pattern.trim()).copied().unwrap_or(0);
        usage.push(RuleUsage {
            rule_id: rule.id.clone(),
            count,
        });
        // The pattern read as a command: what would it let through?
        let as_command = serde_json::json!({ "command": rule.pattern.trim() });
        let alone = crate::domain::command_analysis::analyze("Bash", &as_command, None);
        let against_asks = evaluate("Bash", &as_command, None, &asks, AutoMode::Low);
        // The same with arguments, as real commands have (`git commit` → `git commit -m x`).
        let with_args = serde_json::json!({
            "command": format!("{} x", rule.pattern.trim().trim_end_matches('*').trim_end())
        });
        let shadowing = against_asks
            .matched
            .iter()
            .chain(
                evaluate("Bash", &with_args, None, &asks, AutoMode::Low)
                    .matched
                    .iter(),
            )
            .find(|m| m.kind == RuleKind::Ask)
            .cloned();
        let found: Option<(&str, String)> = if matches!(
            alone.level,
            RiskLevel::High | RiskLevel::Critical
        ) {
            Some((
                "Never applies: high risk",
                format!(
                    "{} is high risk, and high risk is never allowed automatically.",
                    alone
                        .risks
                        .first()
                        .map(|r| r.text.clone())
                        .unwrap_or_else(|| "It".into())
                ),
            ))
        } else if let Some(ask) = shadowing {
            Some((
                "Never applies: always ask wins",
                format!(
                    "The always-ask rule {} matches the same commands, and always ask wins.",
                    crate::domain::approval_rules::short_pattern(&ask.pattern, false)
                ),
            ))
        } else if mode == AutoMode::Low
            && evaluate("Bash", &as_command, None, &[], AutoMode::Low)
                .auto_allow
                .is_some()
        {
            Some((
                "Not needed in Low risk",
                "Low risk already allows this command without a rule.".into(),
            ))
        } else if count == 0 && against_asks.parts.iter().any(|p| p.opaque) {
            Some((
                "Unused one-off command",
                format!(
                    "An exact rule for one command AAOP cannot read; it has not matched again in {INSIGHT_DAYS} days."
                ),
            ))
        } else {
            None
        };
        if let Some((reason, detail)) = found {
            never_applies.push(UselessRule {
                rule_id: rule.id.clone(),
                reason: reason.into(),
                detail,
            });
        }
    }
    Ok(RuleInsights {
        days: INSIGHT_DAYS,
        suggestions,
        usage,
        never_applies,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::application::projects as project_service;
    use crate::infrastructure::database::test_support::db;

    #[test]
    fn rules_for_every_project_and_one_project_both_apply() {
        let conn = &db();
        let dir = tempfile::tempdir().expect("tmp");
        let project = project_service::add(conn, &dir.path().to_string_lossy()).expect("project");
        add(conn, None, RuleKind::Ask, "git push*", None).expect("global");
        add(
            conn,
            Some(&project.id),
            RuleKind::Allow,
            "npm run *",
            Some("checks"),
        )
        .expect("own");
        assert_eq!(
            for_project(conn, Some(&project.id)).expect("rules").len(),
            2
        );
        assert_eq!(list(conn, None).expect("global").len(), 1);
        assert_eq!(list(conn, Some(&project.id)).expect("own").len(), 1);
        assert!(add(conn, None, RuleKind::Allow, "*", None).is_err());

        assert_eq!(auto_mode(conn, &project.id).expect("mode"), AutoMode::Off);
        set_auto_mode(conn, &project.id, AutoMode::Low).expect("set");
        assert_eq!(auto_mode(conn, &project.id).expect("mode"), AutoMode::Low);
        let id = list(conn, None).expect("global")[0].id.clone();
        delete(conn, &id).expect("delete");
        assert!(delete(conn, &id).is_err());
    }

    #[test]
    fn preview_shows_what_more_rules_would_do_and_the_ask_rule_in_the_way() {
        use crate::infrastructure::database::approvals::{ToolPermissionRequest, upsert_request};
        use crate::infrastructure::database::sessions::{self, fixtures};
        let conn = &db();
        let dir = tempfile::tempdir().expect("tmp");
        let project = project_service::add(conn, &dir.path().to_string_lossy()).expect("project");
        set_auto_mode(conn, &project.id, AutoMode::Rules).expect("mode");
        let ask = add(conn, Some(&project.id), RuleKind::Ask, "git commit *", None).expect("ask");
        let mut new = fixtures::managed();
        new.project_id = Some(project.id.clone());
        new.working_directory = Some(project.root_path.clone());
        let session = sessions::insert(conn, &new).expect("session");
        let (approval, _) = upsert_request(
            conn,
            &ToolPermissionRequest {
                session_id: session.id,
                task_id: None,
                request_id: "toolu_p".into(),
                tool_name: "Bash".into(),
                input: serde_json::json!({
                    "command": "git add -A && git commit -q -m \"x\" && git merge feature"
                }),
                timeout_at: "2026-12-21T10:10:00.000Z".into(),
            },
        )
        .expect("approval");

        let now = preview(conn, &approval.id, &[]).expect("now");
        assert_eq!(now.project_id.as_deref(), Some(project.id.as_str()));
        assert_eq!(now.mode, AutoMode::Rules);
        assert_eq!(now.blocking_ask.len(), 1);
        assert_eq!(now.blocking_ask[0].id, ask.id);
        let suggestions: Vec<Option<&str>> = now
            .verdict
            .parts
            .iter()
            .map(|p| p.suggestion.as_deref())
            .collect();
        assert_eq!(
            suggestions,
            vec![Some("git add"), Some("git commit"), Some("git merge")]
        );

        let candidates: Vec<RuleCandidate> = ["git add", "git commit", "git merge"]
            .into_iter()
            .map(|p| RuleCandidate {
                kind: RuleKind::Allow,
                pattern: p.into(),
                all_projects: false,
            })
            .collect();
        let blocked = preview(conn, &approval.id, &candidates).expect("blocked");
        assert!(blocked.verdict.auto_allow.is_none());
        assert!(
            blocked
                .verdict
                .why_not
                .as_deref()
                .unwrap_or("")
                .contains("always-ask"),
            "{:?}",
            blocked.verdict.why_not
        );
        // Nothing was stored.
        assert_eq!(list(conn, Some(&project.id)).expect("rules").len(), 1);

        delete(conn, &ask.id).expect("remove ask");
        let after = preview(conn, &approval.id, &candidates).expect("after");
        assert!(after.blocking_ask.is_empty());
        assert!(
            after.verdict.auto_allow.is_some(),
            "{:?}",
            after.verdict.why_not
        );

        let bad = [RuleCandidate {
            kind: RuleKind::Allow,
            pattern: "*".into(),
            all_projects: true,
        }];
        assert!(preview(conn, &approval.id, &bad).is_err());
    }

    #[test]
    fn insights_suggest_hand_approved_patterns_and_flag_dead_rules() {
        use crate::infrastructure::database::approvals::{ToolPermissionRequest, upsert_request};
        use crate::infrastructure::database::sessions::{self, fixtures};
        let conn = &db();
        let dir = tempfile::tempdir().expect("tmp");
        let project = project_service::add(conn, &dir.path().to_string_lossy()).expect("project");
        set_auto_mode(conn, &project.id, AutoMode::Low).expect("mode");
        let mut new = fixtures::managed();
        new.project_id = Some(project.id.clone());
        new.working_directory = Some(project.root_path.clone());
        let session = sessions::insert(conn, &new).expect("session");
        let ask = |n: usize, command: &str, source: &str| {
            let (a, _) = upsert_request(
                conn,
                &ToolPermissionRequest {
                    session_id: session.id.clone(),
                    task_id: None,
                    request_id: format!("toolu_{n}"),
                    tool_name: "Bash".into(),
                    input: serde_json::json!({ "command": command }),
                    timeout_at: "2999-01-01T00:00:00.000Z".into(),
                },
            )
            .expect("request");
            conn.execute(
                "UPDATE approvals SET status = 'approved', decision_source = ?2 WHERE id = ?1",
                rusqlite::params![a.id, source],
            )
            .expect("decide");
        };
        for n in 0..3 {
            ask(n, "npx expo export --platform ios", "user");
        }
        ask(3, "npx eas build", "user");
        ask(4, "npm ci", "auto");
        ask(5, "git push origin main", "user");
        ask(6, "git push origin main", "user");
        ask(7, "git push origin main", "user");
        let used = add(conn, Some(&project.id), RuleKind::Allow, "npm ci", None).expect("rule");
        let high = add(
            conn,
            Some(&project.id),
            RuleKind::Allow,
            "rm -rf /tmp/*",
            None,
        )
        .expect("rule");
        add(conn, Some(&project.id), RuleKind::Ask, "git commit *", None).expect("ask");
        let shadowed =
            add(conn, Some(&project.id), RuleKind::Allow, "git commit", None).expect("rule");
        let exact = add(
            conn,
            Some(&project.id),
            RuleKind::Allow,
            "python3 - <<'E' print(1)",
            None,
        )
        .expect("rule");

        let out = insights(conn, &project.id).expect("insights");
        let patterns: Vec<(&str, usize)> = out
            .suggestions
            .iter()
            .map(|s| (s.pattern.as_str(), s.count))
            .collect();
        // Approved three times by hand; once is not enough; high risk is never suggested.
        assert_eq!(patterns, vec![("npx expo", 3)], "{:?}", out.suggestions);
        let usage = |id: &str| out.usage.iter().find(|u| u.rule_id == id).map(|u| u.count);
        assert_eq!(usage(&used.id), Some(1));
        let reason = |id: &str| {
            out.never_applies
                .iter()
                .find(|u| u.rule_id == id)
                .map(|u| u.reason.clone())
        };
        assert!(reason(&high.id).unwrap_or_default().contains("high risk"));
        assert!(
            reason(&shadowed.id)
                .unwrap_or_default()
                .contains("always ask wins")
        );
        assert!(reason(&exact.id).unwrap_or_default().contains("one-off"));
        assert_eq!(reason(&used.id), None);
        let redundant =
            add(conn, Some(&project.id), RuleKind::Allow, "git status", None).expect("rule");
        let out = insights(conn, &project.id).expect("insights");
        assert!(
            out.never_applies
                .iter()
                .any(|u| u.rule_id == redundant.id && u.reason.contains("Not needed in Low risk")),
            "{:?}",
            out.never_applies
        );
        assert!(!worth_suggesting("curl -sL https://e.com/a.md"));
        assert!(!worth_suggesting("t npm"));
        assert!(worth_suggesting("npx expo"));
    }
}
