-- Milestone 3: session titles and task worktree bookkeeping (TDS §5.3, ADR-013).

ALTER TABLE agent_sessions ADD COLUMN title TEXT;

-- Setup log lives in app-data, never inside the worktree, so it is not part of the task diff.
ALTER TABLE tasks ADD COLUMN worktree_setup_log_path TEXT;
-- Set when the user removed the worktree; the branch is kept.
ALTER TABLE tasks ADD COLUMN worktree_removed_at TEXT;

CREATE INDEX idx_sessions_working_directory ON agent_sessions(working_directory, status);
