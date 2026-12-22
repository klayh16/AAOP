//! Fake Codex CLI for tests (TDS §17.2). Answers `--version` / `exec --help` like Codex 0.179.0
//! and writes `exec --json` lines in the published schema. Scenario from the prompt
//! (`scenario=ok`): ok, error, crash, hang, unknown, not_logged_in. `write=<file>` writes a file
//! in the working directory; `argv=<name>` saves the arguments to `<tmp>/<name>`.

use std::io::Write;
use std::thread::sleep;
use std::time::Duration;

const HELP: &str = include_str!("../providers/codex/fixtures/exec-help-0.179.0.txt");
const NOT_LOGGED_IN: &str = include_str!("../providers/codex/fixtures/not-logged-in-0.179.0.jsonl");

fn out(line: &str) {
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "{line}");
    let _ = stdout.flush();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("codex-cli 0.179.0");
        return;
    }
    if args.iter().any(|a| a == "--help") {
        print!("{HELP}");
        return;
    }
    let prompt = args.last().cloned().unwrap_or_default();
    let setting = |key: &str| {
        prompt
            .split_whitespace()
            .find_map(|t| t.strip_prefix(&format!("{key}=")).map(str::to_owned))
    };
    if let Some(name) = setting("argv") {
        let _ = std::fs::write(std::env::temp_dir().join(name), args.join("\n"));
    }
    let thread = match args.iter().position(|a| a == "resume") {
        Some(i) => args.get(i + 1).cloned().unwrap_or_default(),
        None => format!("0199a213-0000-7000-8000-{:012x}", std::process::id()),
    };
    let scenario = setting("scenario").unwrap_or_else(|| "ok".into());
    if scenario == "not_logged_in" {
        for line in NOT_LOGGED_IN.lines() {
            out(line);
        }
        eprintln!("ERROR codex_login::auth::manager: Failed to refresh token");
        std::process::exit(1);
    }
    out(&format!(
        r#"{{"type":"thread.started","thread_id":"{thread}"}}"#
    ));
    out(r#"{"type":"turn.started"}"#);
    match scenario.as_str() {
        "ok" | "unknown" => {
            out(
                r#"{"type":"item.started","item":{"id":"item_1","type":"command_execution","command":"bash -lc ls","aggregated_output":"","exit_code":null,"status":"in_progress"}}"#,
            );
            out(
                r#"{"type":"item.completed","item":{"id":"item_1","type":"command_execution","command":"bash -lc ls","aggregated_output":"README\n","exit_code":0,"status":"completed"}}"#,
            );
            if let Some(name) = setting("write") {
                let _ = std::fs::write(&name, "hi\n");
                out(&format!(
                    r#"{{"type":"item.completed","item":{{"id":"item_2","type":"file_change","changes":[{{"path":"{name}","kind":"add"}}],"status":"completed"}}}}"#
                ));
            }
            if scenario == "unknown" {
                out(r#"{"type":"future.event","note":"from a newer Codex"}"#);
            }
            out(
                r#"{"type":"item.completed","item":{"id":"item_3","type":"agent_message","text":"Done.\n```aaop_checkpoint\n{\"confirmed\": [\"codex did it\"], \"rejected_hypotheses\": [], \"next_steps\": [], \"open_questions\": []}\n```"}}"#,
            );
            out(
                r#"{"type":"turn.completed","usage":{"input_tokens":10,"cached_input_tokens":0,"output_tokens":5,"reasoning_output_tokens":0}}"#,
            );
        }
        "error" => {
            out(r#"{"type":"error","message":"model refused"}"#);
            out(r#"{"type":"turn.failed","error":{"message":"model refused"}}"#);
            std::process::exit(1);
        }
        "crash" => std::process::exit(3),
        "hang" => loop {
            sleep(Duration::from_secs(1));
        },
        other => {
            eprintln!("unknown scenario {other}");
            std::process::exit(64);
        }
    }
}
