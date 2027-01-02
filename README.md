# AAOP — Autonomous Agent Operations Platform

A local-first desktop command center for developers who run several AI coding agents. AAOP launches and supervises agent sessions (Claude Code first), isolates each task in its own Git worktree, routes tool-permission requests to one approval UI, keeps sessions running across app restarts, and ties "done" to verification evidence on an exact artifact version instead of the agent's final message.

## Status

**Milestone 7 done (MVP complete):**
- **Checkpoints:** after each run, AAOP writes a versioned checkpoint. It holds what AAOP observed (outcome, changed files, verification verdict), what the agent reported (marked unverified) and your own notes. You can edit or confirm entries.
- **Launch again** has two modes:
  - start fresh: a new conversation that gets the checkpoint, never the old transcript;
  - continue the previous conversation: Claude Code `--resume` under a new session id.
- **Recovery:**
  - sessions survive AAOP crashing and are re-attached only when the PID, start time and process group all match;
  - a run whose outcome cannot be confirmed is shown as unknown, never as done, and you can close it as failed after checking.
- **Stalls:** AAOP suggests a stall (silence, or the same tool call three times in a row). It never applies one by itself.
- Milestones 1–6 provide tasks and sessions, detached Claude Code sessions, per-task worktrees, the operational UI, tool approvals, verification bound to artifact fingerprints and observation of sessions started outside AAOP.

**Plans (Milestone 9.1, ADR-022):**
- **Plans** turn documents (imported from anywhere, several at once), a description, or both, into milestones and steps. Each step runs as a task in its own worktree.
- The documents and the description are committed to `docs/plan/` on the plan branch, so every step can read them. A plan can also start a brand-new project: AAOP creates the folder and an empty Git repository.
- A read-only planning agent proposes the steps, or you write them. Review them as cards, edit any step, and discuss changes with the planning agent beside the draft (it continues the same conversation and sees your edits) until you approve.
- Steps start when the steps they depend on are merged, up to N at a time, from the plan branch `aaop/plan-…`.
- AAOP finishes each turn so the checks run. You merge each checked step into the plan branch and approve each milestone.
- A conflict stops at the merge; you can ask the step's agent to resolve it.
- **Reviewer, retries and milestone checks (M9.2):**
  - A reviewer agent reviews each step whose checks pass.
  - Failed checks, requested changes and conflicts go back to the step's agent automatically, a few times at most.
  - The merged plan branch is checked at every milestone gate.
- Each merged step leaves a handoff note in `docs/plan/handoffs/` (what it did, files, facts, ruled-out ideas, open questions). Later steps get the notes of the steps they depend on in their prompt, plus short summaries of earlier ones.
- AAOP never touches your own branches: merging the plan branch into main is up to you.

**Tasks are conversations (ADR-021):**
- When the agent finishes a turn, the task shows **Your turn**. Send what it should do next (Claude Code continues the same conversation), or press **Finish task**.
- Checks (verification presets) run only when you finish. Follow-ups do not count as new attempts.
- Each turn is still a separate detached process, so it survives AAOP quitting.

**Milestone 8 (phase 2), experimental:**
- Tasks can run on **Codex CLI** (`codex exec --json`, sandboxed in the task's worktree) or **Gemini CLI** (headless `stream-json`), as well as Claude Code. Choose the agent when you create a task; Settings detects all three.
- Both new providers use the same sessions, timeline, verification, recovery and checkpoints.
- Approvals, observer hooks and resume remain Claude Code only.
- **Not verified with a live run:** no Codex or Gemini account was available. The adapters follow the official docs and source schemas, plus real probe and "not logged in" output. See `docs/provider-notes/codex.md` and `gemini-cli.md` for what remains to check.

**Since the MVP (Milestone 9 and later, all implemented):** plans with a reviewer, bounded retries and milestone checks (M9.1/M9.2, ADR-022); automation settings (ADR-024); approval rules, automatic approval and a sandboxed shell (ADR-025–027); reopening a done plan, final review by you, acceptance criteria by check and milestone-gate checks (ADR-028); clarifying requirements before planning (ADR-029); merged step branches and worktree clean-up (ADR-030); request changes at a milestone and reopening with questions (ADR-031); a graph view of a plan (ADR-032). The user guide notes are in `docs/guideline-notes.md`.

Next: see `docs/roadmap/next-phase.md` (baseline corrections and the order of work). Codex and Gemini still need signed-in live runs.

For tests and demos, a debug build reads `AAOP_DATA_DIR` to use a separate data folder; release builds ignore it.

## Requirements

- Node 24 (`.nvmrc`) and pnpm 9 (`corepack enable pnpm`)
- Rust 1.100.1 (pinned in `rust-toolchain.toml`, installed via rustup)
- Xcode command line tools (macOS)

## Commands

Run from the repository root:

| Command | What it does |
|---|---|
| `pnpm install` | Install frontend dependencies (workspace) |
| `pnpm dev` | Run the desktop app (Vite + Tauri) |
| `pnpm build` | Build the app bundle |
| `pnpm lint` / `pnpm typecheck` / `pnpm test` | ESLint, TypeScript, Vitest |
| `pnpm format` / `pnpm format:check` | Prettier |
| `pnpm rust:fmt` / `pnpm rust:lint` / `pnpm rust:test` | rustfmt check, clippy with `-D warnings`, cargo test (all features, including the fake-provider integration tests) |
| `pnpm check` | All of the above checks |

The database lives at `~/Library/Application Support/dev.aaop.desktop/aaop.db` (macOS). For demo data in a debug build, start with `AAOP_DEV_SEED=1 pnpm dev`. It seeds only an empty database, and every demo task title starts with `[demo]`.

## Layout

```text
apps/desktop/            React + Vite frontend (src/features: screens, src/components/aaop: design system components)
apps/desktop/src-tauri/  Rust runtime (Tauri 2)
  migrations/            SQLite schema migrations (PRAGMA user_version)
  src/domain/            Entities, enums, state machines (no I/O)
  src/infrastructure/    SQLite repositories and event ingestion
  src/application/       Validation and services (session supervisor, worktrees)
  src/providers/         Provider adapters (Claude Code)
  src/bin/               Fake provider CLI for tests (feature `fake-provider`)
  tests/                 Integration tests with real processes
  src/commands/          Tauri commands
docs/adr/                Architecture decisions added after the TDS
docs/diagrams/           Rendered design diagrams
docs/provider-notes/     Verified provider CLI behavior
```

## Documents

- [Technical Design Solution (v1.2)](TECHNICAL_DESIGN_SOLUTION.md): the source of truth for the implementation.
- [Diagrams](docs/diagrams/): rendered PNGs of every mermaid diagram in the design.
- [Guideline notes](docs/guideline-notes.md): how AAOP behaves and why, after the MVP. Source material for the user guide.
- [Provider notes: Claude Code](docs/provider-notes/claude-code.md): Milestone 0 spike results on CLI 2.1.353.
