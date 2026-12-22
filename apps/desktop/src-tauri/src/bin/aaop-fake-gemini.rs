//! Fake Gemini CLI for tests (TDS §17.2). Answers `--version` / `--help` like Gemini CLI 0.74.1
//! and writes `--output-format stream-json` lines in the published schema. Scenario from the
//! prompt (`scenario=ok`): ok, error, crash, hang, not_logged_in. `write=<file>` writes a file in
//! the working directory; `argv=<name>` saves the arguments to `<tmp>/<name>`.

use std::io::Write;
use std::thread::sleep;
use std::time::Duration;

const HELP: &str = include_str!("../providers/gemini_cli/fixtures/help-0.74.1.txt");

fn out(line: &str) {
    let mut stdout = std::io::stdout();
    let _ = writeln!(stdout, "{line}");
    let _ = stdout.flush();
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("0.74.1");
        return;
    }
    if args.iter().any(|a| a == "--help") {
        print!("{HELP}");
        return;
    }
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let prompt = value("--prompt").unwrap_or_default();
    let setting = |key: &str| {
        prompt
            .split_whitespace()
            .find_map(|t| t.strip_prefix(&format!("{key}=")).map(str::to_owned))
    };
    if let Some(name) = setting("argv") {
        let _ = std::fs::write(std::env::temp_dir().join(name), args.join("\n"));
    }
    let scenario = setting("scenario").unwrap_or_else(|| "ok".into());
    if scenario == "not_logged_in" {
        eprintln!(
            "Please set an Auth method in your settings.json or specify one of the following environment variables before running: GEMINI_API_KEY, GOOGLE_GENAI_USE_VERTEXAI, GOOGLE_GENAI_USE_GCA"
        );
        std::process::exit(41);
    }
    let session = value("--session-id").unwrap_or_else(|| "gemini-session".into());
    let ts = "2026-12-22T04:30:00.000Z";
    out(&format!(
        r#"{{"type":"init","timestamp":"{ts}","session_id":"{session}","model":"fake-gemini"}}"#
    ));
    out(&format!(
        r#"{{"type":"message","timestamp":"{ts}","role":"user","content":"task"}}"#
    ));
    match scenario.as_str() {
        "ok" => {
            if let Some(name) = setting("write") {
                out(&format!(
                    r#"{{"type":"tool_use","timestamp":"{ts}","tool_name":"write_file","tool_id":"t1","parameters":{{"file_path":"{name}"}}}}"#
                ));
                let _ = std::fs::write(&name, "hi\n");
                out(&format!(
                    r#"{{"type":"tool_result","timestamp":"{ts}","tool_id":"t1","status":"success","output":"wrote {name}"}}"#
                ));
            }
            out(&format!(
                r#"{{"type":"message","timestamp":"{ts}","role":"assistant","content":"Done.","delta":true}}"#
            ));
            out(&format!(
                r#"{{"type":"result","timestamp":"{ts}","status":"success","stats":{{"total_tokens":15,"input_tokens":10,"output_tokens":5,"cached":0,"input":10,"duration_ms":5,"tool_calls":1,"models":{{}}}}}}"#
            ));
        }
        "error" => {
            out(&format!(
                r#"{{"type":"error","timestamp":"{ts}","severity":"error","message":"quota exceeded"}}"#
            ));
            out(&format!(
                r#"{{"type":"result","timestamp":"{ts}","status":"error","error":{{"type":"api","message":"quota exceeded"}}}}"#
            ));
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
