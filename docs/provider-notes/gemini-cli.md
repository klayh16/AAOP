# Gemini CLI notes

Installed for Milestone 8: `@google/gemini-cli` **0.74.1** (npm global under Node 24). It is a Node launcher, so AAOP puts the executable's folder first on PATH.

**Status: experimental. Not verified with an authenticated run** (no account available). The Gemini CLI docs say Gemini CLI was succeeded by Antigravity CLI on 2026-06-18; the npm package is still published (0.74.1). This affects the provider's future.

## Verified on this machine (no login needed)
- `gemini --version` prints `0.74.1`. `gemini --help` lists `-p/--prompt`, `-o/--output-format {text, json, stream-json}`, `--approval-mode {default, auto_edit, yolo, plan}`, `--session-id` ("Start a new session with a manually provided UUID"), `--skip-trust`, `-r/--resume`, `--list-sessions`. Fixture: `src-tauri/src/providers/gemini_cli/fixtures/help-0.74.1.txt`.
- `gemini -p "Say hi" --output-format stream-json --skip-trust --approval-mode default` without an auth method printed nothing on stdout. stderr asked for an auth method (`GEMINI_API_KEY`, Vertex or GCA), and it exited **41**.

## From the published sources (not verified live)
- Events, from `packages/core/src/output/types.ts` on main (read 2026-12-22):
  - `init{session_id, model}`;
  - `message{role: user|assistant, content, delta?}`;
  - `tool_use{tool_name, tool_id, parameters}`;
  - `tool_result{tool_id, status: success|error, output?, error?{type, message}}`;
  - `error{severity: warning|error, message}`;
  - `result{status, error?, stats{total_tokens, input_tokens, output_tokens, cached, input, duration_ms, tool_calls, models}}`.
  Every event has `timestamp`.
- Exit codes (`packages/core/src/utils/errors.ts`): 41 authentication, 42 input, 44 sandbox, 52 config, 53 turn limit, 54 tool execution, 55 untrusted workspace, 130 cancelled.
- **Not confirmed:** resume by session id. The CLI reference says "latest" or an index, while a cheatsheet shows an id. So `resume_session = unsupported`. Also not confirmed: what headless `--approval-mode default` does with tools that need approval.
- Assistant text may arrive as `delta` pieces. AAOP stores them as `assistant.delta` events, so the agent's `aaop_checkpoint` block cannot be read from Gemini runs yet.

## To verify once an account exists
1. Capture a real `stream-json` run, replace `run-from-schema.jsonl`, and check the contract test.
2. Check whether `--session-id` is honoured (the `init` event carries the same id), and whether `--resume <uuid>` works.
3. Remove the experimental label.
