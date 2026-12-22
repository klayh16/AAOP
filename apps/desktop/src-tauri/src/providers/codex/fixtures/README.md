# Codex fixtures

- `exec-help-0.179.0.txt`: real `codex exec --help` output, CLI 0.179.0.
- `not-logged-in-0.179.0.jsonl`: real `codex exec --json` stdout, CLI 0.179.0, with an expired login (exit 1).
- `run-from-schema.jsonl`: **constructed** from `codex-rs/exec/src/exec_events.rs` (main, read 2026-12-22) and the event examples in the non-interactive docs. It is not from a real run. Replace it with a captured run once an authenticated CLI is available.
