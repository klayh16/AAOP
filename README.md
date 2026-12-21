# AAOP — Autonomous Agent Operations Platform

A local-first desktop command center for developers who run several AI coding agents. AAOP launches and supervises agent sessions (Claude Code first), isolates each task in its own Git worktree, routes tool-permission requests to one approval UI, keeps sessions running across app restarts, and ties "done" to verification evidence on an exact artifact version instead of the agent's final message.

## Status

Design only. No application code yet. The next step is **Milestone 0** (repository scaffold and CLI spike), see §19 of the design.

## Documents

- [Technical Design Solution (v1.1)](TECHNICAL_DESIGN_SOLUTION.md): the source of truth for the implementation.
- [Diagrams](docs/diagrams/): rendered PNGs of every mermaid diagram in the design.
- [Provider notes: Claude Code](docs/provider-notes/claude-code.md): what has been checked on the installed CLI and what still has to be confirmed.

## Planned stack

Tauri 2, React + TypeScript + Vite, Rust (Tokio, rusqlite, chrono), SQLite. macOS first.
