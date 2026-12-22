# ADR-019: The observer hook helper is the app binary in hook mode

- Status: accepted
- Date: 2026-12-22
- Related: ADR-016, ADR-018, TDS §7.5 (external observation), Milestone 6

## Context

The TDS describes a separate `agentops-hook` executable that Claude Code runs for each observer hook event. ADR-018 already made the permission helper the app binary in helper mode, for the same reasons: nothing extra to bundle or sign, and the helper always speaks the same socket protocol version as the app.

## Decision

The hook helper is the AAOP app binary run with `--aaop-hook --socket <path>`. The settings entry uses Claude Code's exec form (`command` = absolute path of the app binary, `args` = the flags), so no shell is involved. Each entry is `async: true` with `timeout: 5`.

The helper:
- reads the hook JSON from stdin (up to 4 MB);
- trims long strings in `tool_input`, `tool_response`, `prompt`, `last_assistant_message` and `error` to 8 KB, marking them;
- adds `aaop_observed_at`;
- sends one `observation` message over the socket (1 s timeout) and does not wait for a reply.

It **always exits 0 and prints nothing**, so it can never block a tool call or make a permission decision.

AAOP recognises its own entries by `args[0] == "--aaop-hook"`. Repair and uninstall therefore find entries that point at an older app path.

## Consequences

- No extra binary. The helper version always matches the app.
- If the app is moved, the hook entries point at a missing file. Claude Code treats that as a non-blocking hook error (verified on 2.1.354: no slowdown). AAOP shows the integration as *needs repair*.
- Each hook event starts one short-lived process of the app binary. With `async` it runs beside Claude Code and does not delay it.
- Async hooks run concurrently, so events can reach AAOP out of order. The helper timestamps each event, and AAOP orders by that timestamp. A tool event that arrives after its turn's `Stop` (same `prompt_id`) is recorded but does not reopen the turn.
