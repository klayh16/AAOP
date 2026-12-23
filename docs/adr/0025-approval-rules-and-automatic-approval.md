# ADR-025: Approval rules and automatic approval

- Status: accepted
- Date: 2026-12-23
- Related: TDS §7.5.1 (permission bridge), ADR-014

## Context

- **Every permission request needed a click,** including reading files and running tests.
- **Users want two things:**
  - mark some commands as high risk;
  - let low-risk ones through on their own.
- **How other tools handle this:**
  - **Claude Code:** deny → ask → allow rules, and compound commands are split before matching.
  - **Codex:** an OS sandbox is the real boundary.
  - **Cursor:** its auto-run relied on a denylist and an allowlist that were bypassed with subshells, `$(…)`, backticks and variables (CVE-2025-54131). Its own docs say the allowlist is not a security guarantee.

## Decision

**Rules** (table `approval_rules`): for every project, or for one project.
- **Always ask** (`ask`): a matching request is high risk and always waits for the user.
- **Allow** (`allow`): a matching part may be allowed automatically.
- **How a pattern matches:**
  - It matches each simple command of a Bash call on its own, never the raw text: `npm run *`, `*production*`, `git push`.
  - It can also match a tool: `Write`, `Edit(src/**)`.
- **Ask beats allow.**

**Automatic approval** (per project, `projects.approval_auto`, default `off`):
- `rules`: allowed only when **every** part matches an allow rule.
- `low`: as `rules`, and a part that matches no rule may instead be one of AAOP's own safe commands, if that part carries no risk of its own.
  - Every risk of the whole command must come from a part the user allowed. A risk that belongs to no part (running in the background) keeps the request for the user.
  - The safe commands are:
  - read-only programs;
  - `git status/diff/log/add/commit`;
  - `npm|pnpm|yarn run|test`, `npx tsc|jest|eslint|prettier|vitest`;
  - `cargo build|test|check|clippy|fmt`, `pytest`, `go test|build|vet`;
  - `mkdir`/`touch`/`cp`/`mv` inside the project;
  - Read/Write/Edit inside the project.

**What is never allowed automatically:**
- high or critical risk, whether AAOP found it or an Always ask rule set it;
- a command AAOP cannot fully read:
  - `$(…)`, backticks, process substitution;
  - `eval`, `exec`, `source`, `sudo`, `xargs`, a shell;
  - a program taken from a variable;
  - an inline interpreter script;
  - `find -exec`.
- requests from sessions AAOP did not launch (they never reach the bridge as managed).

**Every automatic decision is recorded** with `decision_source = 'auto'` and the reason or rule ("Allowed automatically: your rule npm run *"). The Approvals screen lists them under **Auto**.

## Consequences

- Reading, building and testing can run without the user, and the user decides which commands always need them.
- This is a convenience layer, not a security boundary:
  - a command AAOP reads as safe can still do harm through a project script (`npm run x` runs whatever `x` is);
  - it is off by default and set per project.
- A real boundary needs an OS sandbox (writes limited to the worktree, no network). That is planned as its own milestone.
