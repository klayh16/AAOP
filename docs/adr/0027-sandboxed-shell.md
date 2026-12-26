# ADR-027: A sandboxed shell for Claude Code sessions (proposed)

- Status: **proposed**. Not implemented; awaiting the user's decision.
- Date: 2026-12-26
- Related: ADR-014 (permission bridge), ADR-025 (approval rules), ADR-026 (exact allow), TDS §7.5.1
- Evidence: `docs/provider-notes/claude-code.md`, "Sandbox spike (2026-12-26, CLI 2.1.358)"

## Context

- **Approval rules guess from the command text** what a command will do. Commands AAOP cannot read (`$(…)`, inline scripts, heredocs) can only be allowed one exact command at a time, and those rules rarely match again.
- **The history shows the cost:** from 2026-12-24, in a project on Low risk, 83 requests still needed a person, and 74% of them were never answered (timeouts, AAOP closed).
- **Claude Code 2.1.358 has an OS-level sandbox for Bash:**
  - writes are limited to the working directory and `$TMPDIR`;
  - network goes through a proxy with a host allowlist;
  - common credential folders are hidden.
- **The spike confirmed:**
  - with `autoAllowBashIfSandboxed: false`, every Bash call still reaches AAOP's approval tool;
  - a call that asks to run outside the sandbox carries `dangerouslyDisableSandbox: true`;
  - writes outside the worktree and network to unlisted hosts fail inside the sandbox;
  - `git commit` in a worktree works.

## Proposal

- **Per project, an opt-in "Sandboxed shell"** (Project settings, off by default). When on, Claude Code sessions launch with `--settings`:
  - `sandbox.enabled: true` and `autoAllowBashIfSandboxed: false`, so AAOP keeps every decision and its history;
  - `sandbox.failIfUnavailable: true`, so a session never silently runs unsandboxed;
  - `network.allowedDomains`: an editable list, by default the package registries the project uses (for example `registry.npmjs.org`);
  - `filesystem.allowWrite`: the package caches the project needs (for example `~/.npm`), editable.
- **How AAOP decides on a Bash request in such a session:**
  - **inside the sandbox** (no `dangerouslyDisableSandbox`): allowed automatically, recorded as "runs in the sandbox", whatever the command text. Exceptions:
    - an Always ask rule matches: ask;
    - high risk: ask. Inside the worktree it can still delete work; Git usually recovers it, but a person decides.
  - **outside the sandbox** (`dangerouslyDisableSandbox: true`): judged as today. Allow rules (including exact rules), Low risk analysis, otherwise the user. The card says "asks to run outside the sandbox".
- Write, Edit and WebFetch are not sandboxed by Claude Code and keep today's handling.
- Codex already runs in its own workspace sandbox with no approvals. Gemini CLI has a sandbox that AAOP does not use yet; out of scope here.

## Consequences

- **Most requests that wait today pass with an OS boundary behind them:** inline scripts, `$(…)`, background jobs that are waited for, builds.
- **Allow rules shrink to what truly leaves the sandbox;** Always ask keeps its meaning.
- **New failure modes:**
  - tools that write outside the worktree (caches, simulators, `watchman`) fail until allowed. The fix is per project: `allowWrite`, or the request asks to run unsandboxed;
  - network prompts are not routed to AAOP in headless mode; they are denied, so the domain list must be right.
- **Still open, to check before implementing:**
  - how `failIfUnavailable` reports at launch;
  - Jest with `--no-watchman`;
  - Expo, Xcode and simulator commands;
  - the sandbox with `--resume`.
- The docs say Bash sandboxing "isn't a security boundary". AAOP presents it as a strong guard rail, not a guarantee.
