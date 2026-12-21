# AAOP — Autonomous Agent Operations Platform

A local-first desktop command center for developers who run several AI coding agents. AAOP launches and supervises agent sessions (Claude Code first), isolates each task in its own Git worktree, routes tool-permission requests to one approval UI, keeps sessions running across app restarts, and ties "done" to verification evidence on an exact artifact version instead of the agent's final message.

## Status

**Milestone 3 done:**
- The designed operational UI: Overview, Tasks, Agent sessions, Activity, Projects and Settings, with ⌘K and dark/light themes.
- Each task runs in its own Git worktree, prepared by a per-project setup preset.
- Each task's changes are shown as a diff against its base, untracked files included. AAOP never commits.

Next: Milestone 4 (permission bridge and approvals). See §19 of the design.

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
