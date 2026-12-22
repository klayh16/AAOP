# ADR-020: Codex runs through `codex exec --json`, not the app-server

- Status: accepted
- Date: 2026-12-22
- Related: ADR-015, ADR-012, TDS §7.6, Milestone 8

## Context

TDS §7.6 prefers the Codex app-server (stdio JSON-RPC) for an embedded integration, because it exposes thread history and approval requests. ADR-015, however, requires managed sessions to be detached from the app: output goes to files, and a session survives AAOP quitting or crashing.

A stdio JSON-RPC server is a child process whose pipes belong to AAOP. When AAOP exits, the session either dies or loses its channel.

## Decision

Codex sessions run as `codex exec --json --sandbox <mode> [--skip-git-repo-check] <prompt>`. They are detached like Claude Code sessions: stdout and stderr go to files, AAOP tails them and re-attaches after a restart.

- The sandbox comes from the task's permission mode:
  - `workspace-write` by default, inside the task's own worktree;
  - `read-only` for `plan`.
- `danger-full-access` and the bypass flags are refused.
- `codex exec` does not ask for approvals, so AAOP's approval inbox does not apply to Codex. Capability `approval_events = unsupported`, and the UI says so.
- Resume (`codex exec resume <id>`) is documented, but its JSON output has not been verified, so `resume_session = unsupported` (ADR-012). The launch arguments are ready, behind the capability.

## Consequences

- Codex sessions survive app restarts, the same as Claude Code sessions.
- Interactive approvals for Codex need the app-server, and would make the session depend on the app process. That is left to a later decision.
- The adapter was written from the published schema (`codex-rs/exec/src/exec_events.rs`) without an authenticated run. It is labelled experimental until one is captured (see `docs/provider-notes/codex.md`).
