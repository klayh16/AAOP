# ADR-018: The permission helper is the app binary in helper mode

- Status: accepted
- Date: 2026-12-21
- Related: ADR-014, ADR-016, TDS §7.5.1

## Context

ADR-014 describes `aaop-permission-mcp` as a small AAOP-owned executable that Claude Code starts from the per-session `--mcp-config`. A separate binary would have to be bundled as a Tauri sidecar, signed, and kept at the same version as the app, because the socket protocol is shared.

## Decision

The helper is the AAOP app binary itself. Started with `--aaop-permission-mcp --socket <path> --session <id> --timeout-seconds <n>`, `main` runs the MCP stdio server and exits when stdin closes. It never initialises Tauri or opens a window. The per-session MCP config points at `std::env::current_exe()`.

## Consequences

- The helper is always the same version as the app. There is nothing extra to bundle.
- Each pending permission request costs one extra process of the app binary (about 7 MB on disk, small resident memory). The helper does not need a WebView.
- The helper logic lives in the library (`providers/claude_code/permission_mcp.rs`), where it is tested directly, including a contract test against the Claude Code 2.1.353 transcript.
- If the app is moved or updated while a session runs, an already-written MCP config still points at the old path. Claude Code started the helper at session start, so running sessions are not affected.
