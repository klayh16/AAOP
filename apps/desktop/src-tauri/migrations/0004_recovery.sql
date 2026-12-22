-- Milestone 7: resume, checkpoints in prompts and stall suggestions (TDS §5.12, §6.1, §12.3).

-- A session started with `--resume <previous> --fork-session` continues that session's
-- conversation under its own provider session id.
ALTER TABLE agent_sessions ADD COLUMN resumed_from_session_id TEXT REFERENCES agent_sessions(id) ON DELETE SET NULL;

-- Stall policy: a stall is suggested, never applied (TDS §6.1).
ALTER TABLE tasks ADD COLUMN stall_after_seconds INTEGER NOT NULL DEFAULT 600 CHECK (stall_after_seconds BETWEEN 60 AND 86400);
ALTER TABLE tasks ADD COLUMN stall_suggested_at TEXT;
ALTER TABLE tasks ADD COLUMN stall_reason TEXT;
ALTER TABLE tasks ADD COLUMN stall_dismissed_at TEXT;
