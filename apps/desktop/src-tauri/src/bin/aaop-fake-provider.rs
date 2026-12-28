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
//! `ask=<tool>` (any scenario) first asks for permission the way Claude Code does: it starts the
//! MCP server from `--mcp-config`, runs the handshake and calls `approve` `asks=<n>` times
//! (default 1). An allowed call touches `asked<n>.txt`; the tool_use/tool_result lines are
//! written to stdout like the real CLI.
//!
//! `write=<file>` (any scenario) first writes `<file>` in the working directory, so tests can
//! check which worktree a session ran in. `hold=<ms>` waits before the final result.
//!
//! Milestone 9.2:
//! - `review=approve|changes|changes-once` (any scenario): when the prompt is a reviewer's (it
//!   asks for an `aaop_review` block), report that verdict; `changes-once` asks for changes the
//!   first time per working directory, then approves
//! - `write_on_retry=<file>`: the first run in a working directory writes nothing, later runs
//!   write `<file>` (a step that passes its checks only after a retry)
//!
//! ADR-029:
//! - `questions`: an interviewer: reports `aaop-questions-<round>.json` (or `aaop-questions.json`)
//!   from the working directory as an `aaop_questions` block
//!
//! Milestone 9:
//! - `plan`: a planning agent: reports the outline in `aaop-plan.json` (working directory) as an
//!   `aaop_plan` block
//!
//! Milestone 7:
//! - `checkpoint`: like `ok`, with an `aaop_checkpoint` block at the end of the result text
//! - `repeat`: the same tool call three times, then hangs (a stall)
//! - `argv=<file>` (any scenario) writes the argument list and prompt, one per line, to `<file>`
//!   in the session folder's parent (outside the worktree, so it does not change the artifact)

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
  --fork-session                    When resuming, create a new session ID
  --permission-mode <mode>          Permission mode
  --permission-prompts <mode>       host | none
  --allowedTools, --allowed-tools <tools...>
  --disallowedTools, --disallowed-tools <tools...>
  --mcp-config <configs...>
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|a| a == "--version") {
        println!("2.1.354 (Claude Code)");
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
    if let Some(name) = setting("argv") {
        let _ = std::fs::write(std::env::temp_dir().join(name), args.join("\n"));
    }
    let marker = |tag: &str| {
        let cwd = std::env::current_dir()
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut hash: u64 = 1469598103934665603;
        for b in cwd.bytes().chain(tag.bytes()) {
            hash = (hash ^ u64::from(b)).wrapping_mul(1099511628211);
        }
        std::env::temp_dir().join(format!("aaop-fake-{tag}-{hash:x}"))
    };
    if prompt.contains("```aaop_review")
        && let Some(mode) = setting("review")
    {
        let verdict = match mode.as_str() {
            "approve" => "approve",
            "changes-once" if marker("review").exists() => "approve",
            "changes-once" => {
                let _ = std::fs::write(marker("review"), "");
                "changes_requested"
            }
            _ => "changes_requested",
        };
        let mut out = Out {
            initialized: false,
            hold: None,
            session_id: session_id.clone(),
            next_id: 0,
        };
        out.init();
        let text = format!(
            "Reviewed.\n```aaop_review\n{{\"verdict\": \"{verdict}\", \"summary\": \"fake review: {verdict}\", \"findings\": [{{\"file\": \"a.txt\", \"line\": 1, \"severity\": \"major\", \"summary\": \"fake finding\"}}]}}\n```"
        );
        let quoted = serde_json::to_string(&text).unwrap_or_default();
        out.result_text(false, &quoted[1..quoted.len() - 1]);
        return;
    }
    // A retry's prompt is only the follow-up, so the file name is kept in the marker.
    if let Ok(name) = std::fs::read_to_string(marker("retry")) {
        if !name.is_empty() {
            let _ = std::fs::write(&name, format!("written by session {session_id}\n"));
        }
    } else if let Some(name) = setting("write_on_retry") {
        let _ = std::fs::write(marker("retry"), name);
    }
    if let Some(name) = setting("write") {
        let _ = std::fs::write(&name, format!("written by session {session_id}\n"));
    }
    let asks: usize = setting("asks").and_then(|v| v.parse().ok()).unwrap_or(1);
    let ask_tool = setting("ask");
    let mcp_config = args
        .iter()
        .position(|a| a == "--mcp-config")
        .and_then(|i| args.get(i + 1))
        .cloned();
    let hold = setting("hold")
        .and_then(|v| v.parse().ok())
        .map(Duration::from_millis);
    let mut out = Out {
        initialized: false,
        hold,
        session_id,
        next_id: 0,
    };

    if let Some(tool) = ask_tool {
        out.init();
        ask(&mut out, &tool, asks, mcp_config.as_deref());
    }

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
        "checkpoint" => {
            out.init();
            out.text("Done.");
            out.result_text(
                false,
                r#"Done.\n```aaop_checkpoint\n{\"confirmed\": [\"parser handles empty input\"], \"rejected_hypotheses\": [\"the cache is stale\"], \"next_steps\": [\"add a test for unicode\"], \"open_questions\": [\"is the limit 10 or 20?\"]}\n```"#,
            );
        }
        "questions" => {
            // The interview round is 1 plus the rounds already answered in the prompt.
            out.init();
            let round = 1 + prompt.matches("Answers to round").count();
            let body = std::fs::read_to_string(format!("aaop-questions-{round}.json"))
                .or_else(|_| std::fs::read_to_string("aaop-questions.json"))
                .unwrap_or_else(|_| "{}".into());
            let text = format!("Some questions.\n```aaop_questions\n{}\n```", body.trim());
            let quoted = serde_json::to_string(&text).unwrap_or_default();
            out.result_text(false, &quoted[1..quoted.len() - 1]);
        }
        "plan" => {
            out.init();
            let plan = std::fs::read_to_string("aaop-plan.json").unwrap_or_else(|_| "{}".into());
            let text = format!("Here is the plan.\n```aaop_plan\n{}\n```", plan.trim());
            let quoted = serde_json::to_string(&text).unwrap_or_default();
            out.result_text(false, &quoted[1..quoted.len() - 1]);
        }
        "repeat" => {
            out.init();
            for _ in 0..3 {
                out.tool_use("Bash", "ls");
                out.tool_result(false, "same");
            }
            loop {
                sleep(Duration::from_secs(1));
            }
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
    initialized: bool,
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
        if self.initialized {
            return;
        }
        self.initialized = true;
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
        self.result_text(is_error, "fake result");
    }

    /// `text` is inserted into the JSON as is: it must already be escaped.
    fn result_text(&mut self, is_error: bool, text: &str) {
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
            r#"{{"type":"result","subtype":"{subtype}","is_error":{is_error},"result":"{text}","num_turns":1,"duration_ms":5,"total_cost_usd":0.0,"usage":{{"input_tokens":1,"output_tokens":1}},"permission_denials":[],"session_id":"{}","uuid":"{uuid}"}}"#,
            self.session_id
        );
        self.line(&line);
    }
}

/// Asks the permission tool like Claude Code 2.1.353 (see the contract fixture).
fn ask(out: &mut Out, tool: &str, asks: usize, mcp_config: Option<&str>) {
    use std::io::{BufRead, BufReader};
    use std::process::{Command, Stdio};

    let Some(path) = mcp_config else {
        eprintln!("ask= needs --mcp-config");
        std::process::exit(65);
    };
    let config: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).expect("mcp config")).expect("json");
    let server = &config["mcpServers"]["aaop"];
    let command = server["command"].as_str().expect("command");
    let server_args: Vec<String> = server["args"]
        .as_array()
        .expect("args")
        .iter()
        .filter_map(|a| a.as_str().map(str::to_owned))
        .collect();
    let mut child = Command::new(command)
        .args(&server_args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start MCP server");
    let mut stdin = child.stdin.take().expect("stdin");
    let mut reader = BufReader::new(child.stdout.take().expect("stdout"));
    let mut call = |message: serde_json::Value, expect_reply: bool| -> serde_json::Value {
        writeln!(stdin, "{message}").expect("write");
        stdin.flush().expect("flush");
        if !expect_reply {
            return serde_json::Value::Null;
        }
        let mut line = String::new();
        reader.read_line(&mut line).expect("read");
        serde_json::from_str(&line).expect("reply json")
    };
    call(
        serde_json::json!({"jsonrpc":"2.0","id":0,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"fake","version":"0"}}}),
        true,
    );
    call(
        serde_json::json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
        false,
    );
    call(
        serde_json::json!({"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}),
        true,
    );
    for n in 1..=asks {
        let tool_use_id = format!("toolu_fake_{}_{n}", std::process::id());
        let command_text = format!("touch asked{n}.txt");
        let uuid = out.uuid();
        let tool_line = format!(
            r#"{{"type":"assistant","message":{{"role":"assistant","content":[{{"type":"tool_use","id":"{tool_use_id}","name":"{tool}","input":{{"command":"{command_text}"}}}}]}},"session_id":"{}","uuid":"{uuid}"}}"#,
            out.session_id
        );
        out.line(&tool_line);
        let reply = call(
            serde_json::json!({"jsonrpc":"2.0","id":1 + n,"method":"tools/call","params":{"name":"approve","arguments":{"tool_name":tool,"input":{"command":command_text},"tool_use_id":tool_use_id}}}),
            true,
        );
        let text = reply["result"]["content"][0]["text"]
            .as_str()
            .unwrap_or("{}");
        let decision: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
        let allowed = decision["behavior"] == "allow";
        let output = if allowed {
            let _ = std::fs::write(format!("asked{n}.txt"), "ok\n");
            "done".to_owned()
        } else {
            decision["message"].as_str().unwrap_or("denied").to_owned()
        };
        let uuid = out.uuid();
        let result_line = serde_json::json!({
            "type": "user",
            "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": tool_use_id, "content": output, "is_error": !allowed}]},
            "session_id": out.session_id,
            "uuid": uuid,
        });
        out.line(&result_line.to_string());
    }
    drop(stdin);
    let _ = child.wait();
}

fn write_flush(text: &str) {
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(text.as_bytes());
    let _ = stdout.flush();
}
