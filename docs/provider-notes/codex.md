# Codex CLI notes

Installed for Milestone 8: `@openai/codex` **0.179.0** (npm global under Node 24, `~/.nvm/versions/node/v24.24.0/bin/codex`). It is a Node launcher (`#!/usr/bin/env node`), so AAOP puts the executable's folder first on PATH when probing and launching.

**Status: experimental. Not verified with an authenticated run** (no account available).

## Verified on this machine (no login needed)
- `codex --version` prints `codex-cli 0.179.0`. `codex exec --help` lists `--json`, `-C/--cd`, `-s/--sandbox {read-only, workspace-write, danger-full-access}`, `--skip-git-repo-check`, `--ephemeral`, and the `resume` / `fork` subcommands. Fixture: `src-tauri/src/providers/codex/fixtures/exec-help-0.179.0.txt`.
- `codex exec --json -s workspace-write "Say hi"` with an expired login printed JSONL (`thread.started` with `thread_id`, `turn.started`, `error`, `turn.failed`) and exited 1. stderr carried login errors. Fixture: `not-logged-in-0.179.0.jsonl`.
- With stdin not closed, exec prints "Reading additional input from stdin". AAOP launches with stdin = null.
- Launched by AAOP (real run, expired login), stderr warned: "This thread is configured to ask a human for approval. `codex exec` runs non-interactively…". It suggested `--config 'approval_policy="never"'` to disable prompts. AAOP now passes `--config approval_policy="never"`, so the sandbox is the boundary. Codex's stderr is verbose tracing; it is kept as `provider.stderr` events.
- Probing and launching work from the GUI app: AAOP puts the nvm `bin` folder (where `node` is) first on PATH.

## From the published sources (not verified live)
- Events, from `codex-rs/exec/src/exec_events.rs` on main (read 2026-12-22):
  - `thread.started{thread_id}`, `turn.started`, `turn.completed{usage}`, `turn.failed{error.message}`, `item.started|updated|completed{item}`, `error{message}`;
  - item types: `agent_message{text}`, `reasoning{text}`, `command_execution{command, aggregated_output, exit_code, status: in_progress|completed|failed|declined}`, `file_change{changes[{path, kind: add|delete|update}], status}`, `mcp_tool_call{server, tool, arguments, result, error, status}`, `web_search{query}`, `todo_list{items}`, `error{message, severity}`, and others;
  - usage: `input_tokens`, `cached_input_tokens`, `output_tokens`, `reasoning_output_tokens`.
- Docs (learn.chatgpt.com non-interactive mode): exec defaults to a read-only sandbox. `codex exec resume <SESSION_ID>` continues a session; options such as `-C` and `--sandbox` go before `resume`.
- **Not confirmed:** `--json` together with `resume`; whether a resumed run keeps the `thread_id`; exec's approval behaviour beyond "does not prompt".

## To verify once an account exists
1. Run `codex exec --json` on a small task in a temp repo. Capture the JSONL, replace `run-from-schema.jsonl`, and check the contract test.
2. Try `codex exec --json resume <thread_id> "<follow-up>"`. If it works, set `resume_session` to supported.
3. Remove the experimental label (`verified_live`).
