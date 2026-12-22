# Gemini CLI fixtures

- `help-0.74.1.txt`: real `gemini --help` output, CLI 0.74.1.
- Real headless run without an auth method (CLI 0.74.1): nothing on stdout; stderr says to set an auth method; exit code 41 (`FatalAuthenticationError` in `packages/core/src/utils/errors.ts`). The tests reproduce it with the fake provider.
- `run-from-schema.jsonl`: **constructed** from `packages/core/src/output/types.ts` (main, read 2026-12-22) and the headless docs. It is not from a real run. Replace it with a captured run once an authenticated CLI is available.
