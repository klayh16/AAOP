# Claude Code provider notes

Tested version: **`2.1.353 (Claude Code)`**, macOS (arm64), 2026-12-21.
Results come from the Milestone 0 spike, which ran real `claude -p` sessions in a throwaway fixture Git repository. Re-run the spike when the pinned version changes.

## Summary

| Spike | Result |
|---|---|
| 1. Detached launch | **Pass.** Keeps running after the parent exits; output is complete in the log file |
| 2. Permission prompt tool | **Pass.** Allow and deny both work; ADR-014 is viable |
| 2b. Slow approval (75 s) | **Pass.** Claude waits for the decision; the run then continues normally |
| 3. `--resume` | **Pass.** Same `session_id`, context kept |
| 4. `git worktree` | **Pass.** Worktrees are isolated; remove refuses dirty worktrees |

## Flags

Listed in `--help`: `-p/--print`, `--output-format text|json|stream-json`, `--input-format`, `--verbose`, `--session-id <uuid>`, `-r/--resume`, `--permission-mode` (`acceptEdits`, `auto`, `bypassPermissions`, `manual`, `dontAsk`, `plan`), `--permission-prompts host|none` (v2.1.259+, default `host`), `--allowedTools`, `--mcp-config`.

`--append-system-prompt <prompt>` is listed in `--help` on 2.1.358 ("Add text to the end of the default system prompt"). AAOP passes its command guidance with it (`providers/claude_code/guidance.rs`) when the session uses the permission bridge and the project keeps guidance on; an older CLI without the flag runs without it.

`--permission-prompt-tool` is **not in `--help` but is documented** in the CLI reference (https://code.claude.com/docs/en/cli-reference): "Specify an MCP tool to handle permission prompts in non-interactive mode. Pass the full name, such as `mcp__<server>__<tool>` … Claude Code waits for that tool's MCP server to connect before running the first turn, up to the `MCP_TIMEOUT` startup timeout, 30 seconds by default."

## 1. Detached launch

Command, run with stdin `/dev/null`, stdout/stderr redirected to files, `start_new_session=True`:

```text
claude -p <prompt> --output-format stream-json --verbose --session-id <uuid>
       --permission-mode dontAsk --allowedTools "Bash(sleep:*)" --permission-prompts none
```

- The parent exited immediately. The child was re-parented to PID 1 with its own process group (`PGID == PID`), and it ran to completion (about 8 s).
- The pre-assigned `--session-id` is used as `session_id` in every event.
- stderr was empty and stdout contained only JSON lines.
- Event types seen: `system/init`, `assistant`, `user` (tool results), `rate_limit_event`, `system/task_started`, `system/task_notification`, `result/success`.
- `result` contains `session_id`, `is_error`, `result`, `total_cost_usd` and `permission_denials`. This was about $0.15 for a tiny prompt, mostly cache creation. Cost appears **only** in `result`, as the TDS assumes.
- `system/init` lists `mcp_servers`, including the **user's own plugins and MCP servers** (one of them failed to connect). Managed sessions inherit the user's Claude Code configuration. This is acceptable, but AAOP must not treat an unrelated MCP failure as a session failure.
- Note: `--allowedTools "Bash(sleep:*)"` also allowed the compound command `sleep 8 && echo …`. Do not rely on Bash prefix rules as a security boundary.

## 2. Permission prompt tool

A minimal MCP stdio server (newline-delimited JSON-RPC, no SDK) exposing one tool `approve`, wired with:

```text
--permission-mode manual --permission-prompts host
--mcp-config <file> --permission-prompt-tool mcp__aaop__approve
```

- Handshake seen: `server/discover` (probe; answering "method not found" is fine), then `initialize` (client protocol `2025-11-25`), then `notifications/initialized` and `tools/list`.
- **Input** (`tools/call` arguments):
  ```json
  {"tool_name": "Bash", "input": {"command": "touch DENYME.txt", "description": "..."}, "tool_use_id": "toolu_..."}
  ```
- **Output:** a single text content block whose text is JSON. This matches https://code.claude.com/docs/en/errors#permission-prompt-tool-returned-an-invalid-result.
  - Allow: `{"behavior": "allow"}` (optionally with `updatedInput`).
  - Deny: `{"behavior": "deny", "message": "<reason>"}`.
  - Return no `structuredContent`.
- Allow ran the command. Deny produced a tool result with `is_error: true` and our message, plus an entry in `result.permission_denials` (`tool_name`, `tool_use_id`, `tool_input`).
- Read-only commands such as `echo` were auto-approved and **never reached the tool**. Only commands that need permission (here, writes) do.
- **Design impact:** `tool_use_id` is a stable per-call ID from Claude Code. Use it as the approval `request_id` instead of a helper-generated one.
- If the tool's server is not connected, the run exits with code 1 on the first tool call (docs, errors page).

## 2b. Slow approval

The tool slept 75 s before answering `allow`. The command then ran and the run finished normally (87 s total).
**Still to confirm:** behavior near the planned 10-minute approval timeout. AAOP should set `MCP_TOOL_TIMEOUT` (environment variable, value in ms) above the approval timeout when launching, and the spike should be repeated with a delay longer than 10 minutes before Milestone 4 ships.

## 3. Resume

`claude -p "<follow-up>" --resume <session-id> --output-format stream-json --verbose` in the same cwd returned the same `session_id` and answered from the previous turn's context.

## 4. Git worktree (git 2.50.1)

- `git worktree add -b aaop/<task> <path> <base>` works; two worktrees from the same base are fully isolated from each other and from the main checkout.
- Untracked and ignored files of the main checkout are **not** present in a new worktree. This confirms the need for the worktree setup preset.
- `git ls-files --others --exclude-standard` lists untracked files for the fingerprint.
- `git worktree remove` refuses a worktree with modified or untracked files unless `--force` is given.
- Removing a worktree **does not delete its branch**. Branch cleanup is a separate step (`git branch -d`, or `-D` with confirmation).

## Event mapping (Milestone 2)

Implemented in `apps/desktop/src-tauri/src/providers/claude_code/parser.rs`. The sanitized fixture is `fixtures/stream-2.1.353.jsonl`.

| `stream-json` line | Normalized event |
|---|---|
| `system/init` | `session.started` (model, cwd, permission mode, CLI version, tool count) |
| `assistant` + `text` block | `assistant.message` |
| `assistant` + `tool_use` block | `tool.started` (tool name, `tool_use_id`, input capped at 4 000 chars) |
| `assistant` + `thinking` block | none (arrives redacted in `-p` mode; raw line stays in the log) |
| `user` + `tool_result` block | `tool.completed`, or `tool.failed` when `is_error` |
| `rate_limit_event` | `usage.updated` when `allowed`, otherwise `provider.warning` |
| `system/task_started`, `system/task_notification` | `notification.received` |
| `result` | `session.completed` (`subtype=success` and not `is_error`), with the summary "Run finished · N turns" because the final text repeats the last assistant message; otherwise `session.failed`. Usage, estimated cost, `num_turns`, and `permission_denials` (tool name and id only) |
| any other type or content block | `unknown.provider_event` |
| invalid JSON | `provider.warning` (`reason=invalid_json`, 200-char excerpt) |
| stderr line | `provider.warning`, source `stderr` |

Every payload keeps `provider_event_type`. The database stores only what the UI needs. `system/init` also lists the user's plugins, MCP servers and memory paths, and `result` carries `credential_expires_at`. These stay in the session's log file only.

`total_cost_usd` is the CLI's own estimate. On a Claude subscription (no `ANTHROPIC_API_KEY`), runs count against the plan's usage limits and are not billed per run. AAOP labels it `estimated_cost_usd`.

## Milestone 2 live run (2026-12-21, CLI 2.1.353)

- Launch with `-p <prompt> --output-format stream-json --verbose --session-id <uuid> --permission-mode dontAsk --permission-prompts none [--allowedTools …]`, detached. The run completed and produced one normalized event per log line.
- **Quit AAOP mid-run** (during a 25 s `sleep` tool call): `claude` was re-parented to PID 1 and kept its own process group. The release build, reopened, re-attached from the stored offsets. Events written while AAOP was closed were ingested, with no gaps or duplicates (9 stdout lines, 9 events). The exit code is null after a restart, as designed.
- **Interrupt**: SIGTERM to the process group made `claude` exit with code 143 within the 5 s grace period. The group was gone, and the session went `interrupted` and its task `cancelled`.

## Milestone 4 permission bridge (2026-12-21, CLI 2.1.353)

- **Long wait:** with `MCP_TOOL_TIMEOUT=780000`, the prompt tool held a request for **660 s** before answering `allow`. Claude Code kept waiting, ran the command, and the run ended `success` (665 s). Timeouts of up to at least 11 minutes work.
- **Live runs through AAOP:**
  - allow once ran the command;
  - deny with a message: the agent received the message as the tool result and reported it;
  - with a 60 s timeout, the helper denied, AAOP recorded the request as expired, and the agent continued;
  - with AAOP quit: the helper could not connect and denied at once with "the AAOP app is not running". The agent continued and did not hang. After reopening, AAOP recorded the denial as `app_unavailable` from the session log.
- A socket file left by a killed app is harmless: connecting fails and the helper denies. The next start replaces it.

## Milestone 6 observer hooks (2026-12-22, CLI 2.1.354)

Source: the official Hooks reference (code.claude.com/docs/en/hooks) and settings page, checked with the installed CLI.
- `.claude/settings.local.json` is the "project local" level. Hook entries from all levels are merged, not replaced. Claude Code reloads settings when the file changes.
- Exec form works: `{"type":"command","command":"<absolute path>","args":[...]}` runs the executable with no shell. `async: true` runs the hook in the background.
- **Hooks fire in `claude -p`**, with no trust prompt for project-local hooks. One run delivered `SessionStart`, `UserPromptSubmit`, `PreToolUse`, `PostToolUse`, `Stop` and `SessionEnd`.
- Payload fields seen:
  - all events: `session_id`, `cwd`, `transcript_path`, `hook_event_name`;
  - most events: `prompt_id`, `permission_mode`;
  - tool events: `tool_name`, `tool_input`, `tool_use_id`, `model`; `PostToolUse` adds `tool_response` and `duration_ms`;
  - `Stop`: `last_assistant_message`, `stop_hook_active`;
  - `SessionEnd`: `reason`;
  - `SessionStart`: `source`.
- **Non-blocking**, same prompt each time, 8.2 s baseline:
  - a hook command that sleeps 20 s: run took 8.4 s, `success`;
  - a hook command path that does not exist: 7.9 s, `success`.
- Async hook processes outlive the session (the `sleep 20` kept running after `claude` exited). The AAOP helper exits within about 1 s.
- Async hooks run concurrently, so delivery order is not event order. The helper timestamps events (`aaop_observed_at`), and AAOP uses `prompt_id` to keep a late tool event from reopening a finished turn.
- A hand-made `settings.local.json` is not ignored by Git unless the global excludes already list it. Claude Code adds `**/.claude/settings.local.json` to the global excludes only when it creates the file itself. AAOP adds the path to `.git/info/exclude` when needed.

## Milestone 7 resume (2026-12-22, CLI 2.1.354)

- `claude -p "<follow-up>" --resume <id>`: the conversation continues (the agent recalled a code word from the previous run), but under the **same** `session_id`.
- `--resume <id> --fork-session --session-id <new>`: the init event and the result carry `<new>`, and the conversation is kept. AAOP uses this, so every AAOP session has its own provider session id (needed for hook dedupe and recovery).
- Resuming from a different working folder also worked. AAOP still requires the task's worktree to exist, because the conversation refers to its files.

## Sandbox spike (2026-12-26, CLI 2.1.358)

Setup: a throwaway Git repo with a worktree under the home folder (not under `/tmp`, which the sandbox may treat as writable), `--settings` with `{"sandbox": {"enabled": true, "autoAllowBashIfSandboxed": false, "network": {"allowedDomains": ["registry.npmjs.org"]}}}`, `--permission-mode manual --permission-prompts host`, and a stub `approve` tool that allowed everything except calls marked `dangerouslyDisableSandbox`. Model `claude-haiku-5-5`, 8 turns, $0.01.

- **Every Bash call still reached the approval tool**, sandboxed or not, because auto-allow was off. A sandboxed call's input carries no sandbox field: `{"command": "…", "description": "…"}`.
- **A retry outside the sandbox is marked:** the input gains `"dangerouslyDisableSandbox": true`. AAOP can tell the two apart from the input alone.
- **Writing outside the working directory failed** inside the sandbox: `operation not permitted: /Users/…/outside.txt`. The agent then asked to retry unsandboxed. The stub denied it, and nothing was written.
- **Network to a host off the list failed** without reaching the approval tool. curl got `CONNECT tunnel failed, response 403` and a `<sandbox_violations> deny network-outbound example.com:443 (user denied)` note. In `-p` with a prompt host, a network prompt is not routed to the permission tool; it is denied.
- **`npm view` failed** with `EPERM` on `~/.npm/_cacache` (the npm cache lives outside the worktree), and npm printed a misleading "root-owned files" message. Package tools need their cache folders in `sandbox.filesystem.allowWrite`, for example `~/.npm`.
- **`git add` and `git commit` in a worktree worked**, although the worktree's Git data lives in the main repo's `.git/worktrees/…`.
- stderr: "Sandboxed commands can't read your SSH credentials by default." The `system/init` event carries `sandbox_enabled`.
- See `docs/adr/0027-sandboxed-shell.md` (proposed).

## Still open

- Behavior of `--permission-prompt-tool` when the helper process itself dies mid-request.
