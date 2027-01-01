//! The reviewer agent of a plan step and the messages of automatic retries (M9.2, ADR-022).
//!
//! A reviewer reads a step whose checks passed and answers with an `aaop_review` block. Its
//! verdict is advice: the evidence of success stays the verification bound to the artifact.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::domain::entities::VerificationRun;
use crate::domain::plan::{CriterionCheck, PlanStep};
use crate::providers::checkpoint_block::REVIEW_FENCE;

const MAX_DIFF_CHARS: usize = 30_000;
const LOG_TAIL_CHARS: usize = 2_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    #[serde(default)]
    pub file: String,
    #[serde(default)]
    pub line: Option<i64>,
    /// blocker, major or minor.
    #[serde(default = "default_severity")]
    pub severity: String,
    pub summary: String,
}

fn default_severity() -> String {
    "major".into()
}

/// The reviewer's answer for one acceptance criterion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CriterionResult {
    /// AC1, AC2… as the prompt numbers them.
    pub id: String,
    pub met: bool,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    /// approve or changes_requested.
    pub verdict: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub findings: Vec<Finding>,
    /// One answer per acceptance criterion the reviewer judges (not the user's own).
    #[serde(default)]
    pub criteria: Vec<CriterionResult>,
    /// The reviewer's session, for the record.
    #[serde(default)]
    pub session_id: Option<String>,
}

impl Review {
    pub fn approves(&self) -> bool {
        self.verdict == "approve"
    }
}

/// The reviewer's block, normalised. Anything that is not a clear verdict is `None`.
pub fn parse(block: &Value) -> Option<Review> {
    let mut review: Review = serde_json::from_value(block.clone()).ok()?;
    review.verdict = review
        .verdict
        .trim()
        .to_lowercase()
        .replace([' ', '-'], "_");
    if review.verdict == "changes" || review.verdict == "request_changes" {
        review.verdict = "changes_requested".into();
    }
    if !matches!(review.verdict.as_str(), "approve" | "changes_requested") {
        return None;
    }
    for f in &mut review.findings {
        f.severity = f.severity.trim().to_lowercase();
        if !matches!(f.severity.as_str(), "blocker" | "major" | "minor") {
            f.severity = "major".into();
        }
    }
    review.findings.truncate(30);
    review.criteria.truncate(40);
    // An unmet criterion cannot be approved.
    if review.criteria.iter().any(|c| !c.met) {
        review.verdict = "changes_requested".into();
    }
    Some(review)
}

fn clip_chars(text: &str, max: usize) -> (String, bool) {
    if text.chars().count() <= max {
        (text.to_owned(), false)
    } else {
        (text.chars().take(max).collect(), true)
    }
}

/// The reviewer's prompt: the step, its handoff note and the diff (cut to a size).
pub fn prompt(step: &PlanStep, handoff: &str, files: &[String], patch: &str) -> String {
    prompt_with(step, handoff, files, patch, None)
}

/// As `prompt`, pointing the reviewer at the plan's confirmed requirements when they exist
/// (ADR-029): a change that contradicts them is a finding.
pub fn prompt_with(
    step: &PlanStep,
    handoff: &str,
    files: &[String],
    patch: &str,
    requirements: Option<&str>,
) -> String {
    let mut out = format!(
        "You are reviewing one step of a plan before the user merges it. Do not change any file; \
only read. The checks of this step have already passed.\n\nStep: {} ({})\nObjective:\n{}\n",
        step.title, step.key, step.objective
    );
    let judged: Vec<(usize, &crate::domain::plan::Criterion)> = step
        .acceptance_criteria
        .iter()
        .enumerate()
        .filter(|(_, c)| c.check != CriterionCheck::You)
        .collect();
    if !judged.is_empty() {
        out.push_str("\nAcceptance criteria (judge each one):\n");
        for (i, c) in &judged {
            let how = match c.check {
                CriterionCheck::Test => "a test or check should prove it",
                _ => "tell from the change",
            };
            out.push_str(&format!("- AC{}: {} ({how})\n", i + 1, c.text));
        }
    }
    let theirs: Vec<&crate::domain::plan::Criterion> = step
        .acceptance_criteria
        .iter()
        .filter(|c| c.check == CriterionCheck::You)
        .collect();
    if !theirs.is_empty() {
        out.push_str("\nThe user will check these themselves; do not judge them:\n");
        for c in theirs {
            out.push_str(&format!("- {}\n", c.text));
        }
    }
    if !step.constraints.is_empty() {
        out.push_str("\nConstraints:\n");
        for c in &step.constraints {
            out.push_str(&format!("- {c}\n"));
        }
    }
    if let Some(path) = requirements {
        out.push_str(&format!(
            "\nThe plan's requirements, confirmed by the user, are in `{path}`. Read its Out of \
scope and Decisions, and request changes when this step contradicts them.\n"
        ));
    }
    if !handoff.trim().is_empty() {
        out.push_str(&format!(
            "\nWhat the step's agent reported:\n{}\n",
            handoff.trim()
        ));
    }
    out.push_str(&format!(
        "\nChanged files ({}): {}\n",
        files.len(),
        if files.is_empty() {
            "none".to_owned()
        } else {
            files.join(", ")
        }
    ));
    let (diff, cut) = clip_chars(patch, MAX_DIFF_CHARS);
    out.push_str(&format!("\nThe changes:\n```diff\n{diff}\n```\n"));
    if cut {
        out.push_str("The diff was cut; read the changed files in this folder for the rest.\n");
    }
    out.push_str(&format!(
        "\nCheck that the changes meet the objective and the acceptance criteria, respect the \
constraints, and contain no obvious bug, missing piece or unrelated change. Request changes only \
for real problems, not for style preferences.\n\nEnd your final message with a fenced code block \
tagged {REVIEW_FENCE} containing JSON:\n```{REVIEW_FENCE}\n{{\"verdict\": \"approve\", \
\"summary\": \"one or two sentences\", \"criteria\": [{{\"id\": \"AC1\", \"met\": true, \"note\": \
\"how you know\"}}], \"findings\": [{{\"file\": \"path\", \"line\": 12, \"severity\": \
\"blocker|major|minor\", \"summary\": \"what is wrong and why\"}}]}}\n```\nGive one `criteria` \
entry for each AC listed above. Use \"changes_requested\" as the verdict when a criterion is not \
met or a blocker or major finding must be fixed before merging.\n"
    ));
    out
}

/// The follow-up for the step's agent when the reviewer asked for changes.
pub fn fix_message(review: &Review) -> String {
    let mut out =
        String::from("A reviewer looked at your work and asked for changes before it is merged.\n");
    if !review.summary.trim().is_empty() {
        out.push_str(&format!("Summary: {}\n", review.summary.trim()));
    }
    let unmet: Vec<&CriterionResult> = review.criteria.iter().filter(|c| !c.met).collect();
    if !unmet.is_empty() {
        out.push_str("Acceptance criteria not met:\n");
        for c in unmet {
            out.push_str(&format!("- {}: {}\n", c.id, c.note.trim()));
        }
    }
    if !review.findings.is_empty() {
        out.push_str("Findings:\n");
        for f in &review.findings {
            let place = match (f.file.is_empty(), f.line) {
                (true, _) => String::new(),
                (false, Some(line)) => format!(" ({}:{line})", f.file),
                (false, None) => format!(" ({})", f.file),
            };
            out.push_str(&format!("- [{}] {}{place}\n", f.severity, f.summary));
        }
    }
    out.push_str(
        "Fix the blocker and major findings (and minor ones where it is cheap), keep the checks \
passing, and say briefly what you changed.",
    );
    out
}

fn tail(path: Option<&str>) -> String {
    let Some(path) = path else {
        return String::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return String::new();
    };
    let count = text.chars().count();
    if count <= LOG_TAIL_CHARS {
        text.trim().to_owned()
    } else {
        format!(
            "…{}",
            text.chars()
                .skip(count - LOG_TAIL_CHARS)
                .collect::<String>()
                .trim()
        )
    }
}

/// The follow-up for the step's agent when its checks failed: which check, how, and the end of
/// its output.
pub fn check_failure_message(runs: &[VerificationRun]) -> String {
    let failed: Vec<&VerificationRun> = runs
        .iter()
        .filter(|r| r.status.as_str() != "passed")
        .collect();
    let mut out = String::from(
        "The project's checks failed on your work. Fix the cause and keep the rest working.\n",
    );
    if failed.is_empty() {
        out.push_str("(No failing check was recorded; run the checks again.)\n");
        return out;
    }
    for run in failed {
        out.push_str(&format!(
            "\nCheck \"{}\" (`{}`): {}{}\n",
            run.command_name,
            run.argv.join(" "),
            run.status.as_str().replace('_', " "),
            run.exit_code
                .map(|c| format!(", exit code {c}"))
                .unwrap_or_default()
        ));
        if let Some(summary) = &run.summary {
            out.push_str(&format!("{summary}\n"));
        }
        for (label, path) in [
            ("stderr", &run.stderr_log_path),
            ("stdout", &run.stdout_log_path),
        ] {
            let text = tail(path.as_deref());
            if !text.is_empty() {
                out.push_str(&format!("{label}:\n```\n{text}\n```\n"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::plan::StepStatus;
    use serde_json::json;

    fn step() -> PlanStep {
        PlanStep {
            id: "s".into(),
            plan_id: "p".into(),
            milestone_id: "m".into(),
            position: 0,
            key: "m1-db".into(),
            title: "Database".into(),
            objective: "Create the schema.".into(),
            sections: vec![],
            constraints: vec!["No ORM".into()],
            acceptance_criteria: vec!["Tables exist".into()],
            depends_on: vec![],
            task_id: None,
            status: StepStatus::Reviewing,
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

    #[test]
    fn verdicts_are_normalised_and_unclear_ones_ignored() {
        let r = parse(&json!({"verdict": "Changes requested", "summary": "x",
            "findings": [{"file": "a.rs", "line": 3, "severity": "BLOCKER", "summary": "bug"},
                         {"summary": "vague", "severity": "huge"}]}))
        .expect("review");
        assert_eq!(r.verdict, "changes_requested");
        assert!(!r.approves());
        assert_eq!(r.findings[0].severity, "blocker");
        assert_eq!(r.findings[1].severity, "major");
        assert!(
            parse(&json!({"verdict": "approve"}))
                .expect("ok")
                .approves()
        );
        assert_eq!(parse(&json!({"verdict": "maybe"})), None);
        assert_eq!(parse(&json!({"summary": "no verdict"})), None);
    }

    #[test]
    fn criteria_are_judged_one_by_one_and_an_unmet_one_asks_for_changes() {
        use crate::domain::plan::{Criterion, CriterionCheck};
        let mut s = step();
        s.acceptance_criteria = vec![
            Criterion::new("`npm test` covers the parser", CriterionCheck::Test),
            Criterion::new("Errors name the bad line", CriterionCheck::Review),
            Criterion::new("Looks right on an iPhone SE", CriterionCheck::You),
        ];
        let p = prompt(&s, "", &[], "+x");
        assert!(
            p.contains("- AC1: `npm test` covers the parser (a test or check should prove it)")
        );
        assert!(p.contains("- AC2: Errors name the bad line (tell from the change)"));
        assert!(!p.contains("AC3"));
        assert!(p.contains("do not judge them:\n- Looks right on an iPhone SE"));
        let r = parse(&json!({"verdict": "approve", "summary": "fine",
            "criteria": [{"id": "AC1", "met": true}, {"id": "AC2", "met": false, "note": "no line number"}]}))
        .expect("review");
        assert_eq!(
            r.verdict, "changes_requested",
            "an unmet criterion is not an approval"
        );
        let fix = fix_message(&r);
        assert!(
            fix.contains("Acceptance criteria not met:\n- AC2: no line number"),
            "{fix}"
        );
    }

    #[test]
    fn the_reviewer_is_pointed_at_the_requirements_when_the_plan_has_them() {
        let with = prompt_with(&step(), "", &[], "+x", Some("docs/plan/REQUIREMENTS.md"));
        assert!(
            with.contains(
                "requirements, confirmed by the user, are in `docs/plan/REQUIREMENTS.md`"
            )
        );
        assert!(!prompt(&step(), "", &[], "+x").contains("REQUIREMENTS"));
    }

    #[test]
    fn the_prompt_has_the_step_and_cuts_a_long_diff() {
        let p = prompt(
            &step(),
            "I made the tables.",
            &["db.sql".into()],
            &"+x\n".repeat(20_000),
        );
        assert!(p.contains("Step: Database (m1-db)"));
        assert!(p.contains("- AC1: Tables exist (tell from the change)") && p.contains("- No ORM"));
        assert!(p.contains("I made the tables."));
        assert!(p.contains("Changed files (1): db.sql"));
        assert!(p.contains("The diff was cut"));
        assert!(p.contains("```aaop_review"));
        assert!(p.len() < 33_000);
    }

    #[test]
    fn fix_and_failure_messages_name_what_to_fix() {
        let review = parse(&json!({"verdict": "changes_requested", "summary": "Missing index",
            "findings": [{"file": "db.sql", "line": 9, "severity": "major", "summary": "add an index"}]}))
        .expect("review");
        let m = fix_message(&review);
        assert!(m.contains("Summary: Missing index"));
        assert!(m.contains("- [major] add an index (db.sql:9)"));

        let dir = tempfile::tempdir().expect("tmp");
        let err = dir.path().join("err.log");
        std::fs::write(
            &err,
            format!("{}\nassert failed: x", "noise\n".repeat(1_000)),
        )
        .expect("log");
        let run = VerificationRun {
            id: "r".into(),
            task_id: "t".into(),
            project_id: None,
            command_id: None,
            command_name: "tests".into(),
            argv: vec!["npm".into(), "test".into()],
            working_directory: ".".into(),
            artifact_fingerprint: None,
            artifact_fingerprint_after: None,
            status: "failed".parse().expect("status"),
            exit_code: Some(1),
            stdout_log_path: None,
            stderr_log_path: Some(err.to_string_lossy().into_owned()),
            started_at: None,
            ended_at: None,
            summary: None,
        };
        let m = check_failure_message(&[run]);
        assert!(m.contains("Check \"tests\" (`npm test`): failed, exit code 1"));
        assert!(m.contains("assert failed: x"));
        assert!(m.len() < 2_600, "only the end of the log");
    }
}
