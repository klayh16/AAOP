-- Milestone 4: permission bridge bookkeeping (TDS §5.11, §7.5.1).

-- `once` applies to one tool call; `session` allows the same tool for the rest of the session.
ALTER TABLE approvals ADD COLUMN scope TEXT NOT NULL DEFAULT 'once' CHECK (scope IN ('once', 'session'));
-- Copied from the request so session-scoped allows can be matched without parsing payloads.
ALTER TABLE approvals ADD COLUMN tool_name TEXT;

CREATE INDEX idx_approvals_session_tool ON approvals(session_id, tool_name, status);
CREATE INDEX idx_approvals_requested ON approvals(requested_at);
