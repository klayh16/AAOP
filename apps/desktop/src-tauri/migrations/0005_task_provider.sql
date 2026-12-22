-- Milestone 8: a task runs on one provider (TDS §7). Existing tasks keep Claude Code.
ALTER TABLE tasks ADD COLUMN provider TEXT NOT NULL DEFAULT 'claude_code'
  CHECK (provider IN ('claude_code', 'codex', 'gemini_cli'));
