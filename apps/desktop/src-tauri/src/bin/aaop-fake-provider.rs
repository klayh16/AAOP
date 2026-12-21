//! Fake Claude Code CLI for tests (TDS §17.2). It answers the same probes as `claude` and
//! writes `stream-json` lines to stdout, so the real adapter, tailer and supervisor can be
//! tested without a provider account. AAOP never launches it outside tests.
//!
//! The scenario comes from the prompt (`scenario=slow count=5 delay=50`), so tests need no
//! environment changes; `AAOP_FAKE_SCENARIO` is a fallback. Default `ok`:
//! - `ok`: init, tool use, unknown event, text, success result, exit 0
//! - `error_result`: init, error result, exit 1
//! - `crash`: init, one message, exit 3 with no result
//! - `malformed`: an invalid line among valid ones
//! - `stderr`: like `ok`, plus stderr lines
//! - `slow`: `count` messages (default 20), `delay` ms apart (default 100)
//! - `hang`: init, then sleeps until killed
//! - `partial`: a line split across two writes with a pause between them
//! - `duplicate`: the same provider event twice
//!
//! `write=<file>` (any scenario) first writes `<file>` in the working directory, so tests can
//! check which worktree a session ran in. `hold=<ms>` waits before the final result.

use std::io::Write;
use std::thread::sleep;
use std::time::Duration;

const HELP: &str = "Usage: claude [options] [command] [prompt]

Options:
  -p, --print                       Print response and exit
  --output-format <format>          Output format
  --verbose                         Override verbose mode
  --session-id <uuid>               Use a specific session ID
  -r, --resume [value]              Resume a conversation
  --permission-mode <mode>          Permission mode
  --permission-prompts <mode>       host | none
  --allowedTools, --allowed-tools <tools...>
  --disallowedTools, --disallowed-tools <tools...>
  --mcp-config <configs...>
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("2.1.353 (Claude Code)");
        return;
    }
    if args.iter().any(|a| a == "--help") {
        print!("{HELP}");
        return;
    }
    let session_id = args
        .iter()
        .position(|a| a == "--session-id")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| "fake-session".into());
    let prompt = args
        .iter()
        .position(|a| a == "-p")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_default();
    let setting = |key: &str| {
        prompt
            .split_whitespace()
            .find_map(|t| t.strip_prefix(&format!("{key}=")).map(str::to_owned))
    };
    let scenario = setting("scenario")
        .or_else(|| std::env::var("AAOP_FAKE_SCENARIO").ok())
        .unwrap_or_else(|| "ok".into());
    let count: usize = setting("count").and_then(|v| v.parse().ok()).unwrap_or(20);
    let delay = Duration::from_millis(setting("delay").and_then(|v| v.parse().ok()).unwrap_or(100));
    if let Some(name) = setting("write") {
        let _ = std::fs::write(&name, format!("written by session {session_id}\n"));
    }
    let hold = setting("hold")
        .and_then(|v| v.parse().ok())
        .map(Duration::from_millis);
    let mut out = Out {
        hold,
        session_id,
        next_id: 0,
    };

    match scenario.as_str() {
        "ok" => {
            out.init();
            out.tool_use("Bash", "echo hi");
            out.tool_result(false, "hi");
            out.raw(r#"{"type":"mystery_event","uuid":"UUID","note":"future event"}"#);
            out.text("Done.");
            out.result(false);
        }
        "error_result" => {
            out.init();
            out.result(true);
            std::process::exit(1);
        }
        "crash" => {
            out.init();
            out.text("about to crash");
            std::process::exit(3);
        }
        "malformed" => {
            out.init();
            out.line("this is not json {");
            out.text("still here");
            out.result(false);
        }
        "stderr" => {
            eprintln!("warning: fake provider stderr line 1");
            out.init();
            eprintln!("warning: fake provider stderr line 2");
            out.text("ok");
            out.result(false);
        }
        "slow" => {
            out.init();
            for i in 0..count {
                sleep(delay);
                out.text(&format!("message {i}"));
            }
            out.result(false);
        }
        "hang" => {
            out.init();
            loop {
                sleep(Duration::from_secs(1));
            }
        }
        "partial" => {
            out.init();
            let line = out.text_line("split line");
            let (head, tail) = line.split_at(line.len() / 2);
            write_flush(head);
            sleep(Duration::from_millis(600));
            write_flush(&format!("{tail}\n"));
            out.result(false);
        }
        "duplicate" => {
            out.init();
            let line = out.text_line("said twice");
            out.line(&line);
            out.line(&line);
            out.result(false);
        }
        other => {
            eprintln!("unknown scenario {other}");
            std::process::exit(64);
        }
    }
}

struct Out {
    hold: Option<Duration>,
    session_id: String,
    next_id: u32,
}

impl Out {
    fn uuid(&mut self) -> String {
        self.next_id += 1;
        format!(
            "{:08x}-0000-4000-8000-{:012x}",
            std::process::id(),
            self.next_id
        )
    }

    fn line(&mut self, text: &str) {
        write_flush(&format!("{text}\n"));
    }

    fn raw(&mut self, template: &str) {
        let uuid = self.uuid();
        self.line(&template.replace("UUID", &uuid));
    }

    fn init(&mut self) {
        let uuid = self.uuid();
        let line = format!(
            r#"{{"type":"system","subtype":"init","session_id":"{}","model":"fake-model","cwd":"/fake","tools":["Bash"],"permissionMode":"dontAsk","claude_code_version":"2.1.353","uuid":"{uuid}"}}"#,
            self.session_id
        );
        self.line(&line);
    }

    fn text_line(&mut self, text: &str) -> String {
        let uuid = self.uuid();
        format!(
            r#"{{"type":"assistant","message":{{"model":"fake-model","role":"assistant","content":[{{"type":"text","text":"{text}"}}]}},"session_id":"{}","uuid":"{uuid}"}}"#,
            self.session_id
        )
    }

    fn text(&mut self, text: &str) {
        let line = self.text_line(text);
        self.line(&line);
    }

    fn tool_use(&mut self, name: &str, command: &str) {
        let uuid = self.uuid();
        let line = format!(
            r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"toolu_fake","name":"{name}","input":{{"command":"{command}"}}}}]}},"session_id":"{}","uuid":"{uuid}"}}"#,
            self.session_id
        );
        self.line(&line);
    }

    fn tool_result(&mut self, is_error: bool, output: &str) {
        let uuid = self.uuid();
        let line = format!(
            r#"{{"type":"user","message":{{"role":"user","content":[{{"type":"tool_result","tool_use_id":"toolu_fake","content":"{output}","is_error":{is_error}}}]}},"session_id":"{}","uuid":"{uuid}"}}"#,
            self.session_id
        );
        self.line(&line);
    }

    fn result(&mut self, is_error: bool) {
        if let Some(hold) = self.hold {
            sleep(hold);
        }
        let uuid = self.uuid();
        let subtype = if is_error {
            "error_during_execution"
        } else {
            "success"
        };
        let line = format!(
            r#"{{"type":"result","subtype":"{subtype}","is_error":{is_error},"result":"fake result","num_turns":1,"duration_ms":5,"total_cost_usd":0.0,"usage":{{"input_tokens":1,"output_tokens":1}},"permission_denials":[],"session_id":"{}","uuid":"{uuid}"}}"#,
            self.session_id
        );
        self.line(&line);
    }
}

fn write_flush(text: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(text.as_bytes());
    let _ = stdout.flush();
}
