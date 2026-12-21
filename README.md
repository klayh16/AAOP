# AAOP — Autonomous Agent Operations Platform

A local-first desktop command center for developers who run several AI coding agents. AAOP launches and supervises agent sessions (Claude Code first), isolates each task in its own Git worktree, routes tool-permission requests to one approval UI, keeps sessions running across app restarts, and ties "done" to verification evidence on an exact artifact version instead of the agent's final message.

## Status

**Milestone 4 done:**
- Tool permissions are asked in AAOP: an Approvals inbox, plus "Waiting for you" on Overview and a banner on the session.
- You can allow once, allow for the rest of the session, or deny with a message to the agent.
- It is fail-closed: if AAOP is closed or the timer ends, the request is denied.
- Milestones 1–3 provide the task and session model, detached Claude Code sessions, per-task worktrees and the operational UI.

Next: Milestone 5. See §19 of the design.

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
- [Provider notes: Claude Code](docs/provider-notes/claude-code.md): Milestone 0 spike results on CLI 2.1.353.
