# Claude Code provider notes

Checked on 2026-12-21 against the locally installed CLI by reading `claude --version` and `claude --help` only. Nothing has been launched yet. **Everything below must be re-confirmed in the Milestone 0 spike.**

## Version

`2.1.353 (Claude Code)`

## Flags listed in `--help`

| Flag | Notes |
|---|---|
| `-p, --print` | Non-interactive mode |
| `--output-format text\|json\|stream-json` | Only with `--print` |
| `--input-format` | Only with `--print` |
| `--verbose` | Help text mentions it together with `--output-format=stream-json` |
| `--session-id <uuid>` | Lets AAOP pre-assign the session ID before spawn |
| `-r, --resume [value]` | Resume by session ID |
| `--permission-mode` | Choices: `acceptEdits`, `auto`, `bypassPermissions`, `manual`, `dontAsk`, `plan` |
| `--permission-prompts host\|none` | With `--print`: `host` = "the SDK host or `--permission-prompt-tool`" answers prompts; `none` = anything that would prompt is denied. Default `host` |
| `--allowedTools, --allowed-tools` | Static allow list |
| `--mcp-config <configs...>` | Load MCP servers from JSON files or strings |

## Not listed in `--help`

- `--permission-prompt-tool`: referenced in the `--permission-prompts` description but has no entry of its own. ADR-014 depends on it. Confirm in the official docs and with a minimal MCP server in M0; if it is not usable, revise ADR-014 before Milestone 4.

## To confirm in M0

- `-p --output-format stream-json` requires `--verbose`.
- Detached launch (stdout/stderr to files, stdin null, new process group) keeps running after the parent exits.
- Exact request/response JSON shape of the permission prompt tool.
- `--resume <id>` on a finished `-p` session.
- Which hook events fire inside `-p` sessions (relevant to managed/observed dedupe in M6).
