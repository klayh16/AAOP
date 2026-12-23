-- ADR-025: approval rules the user sets, and allowing requests automatically per project.

CREATE TABLE approval_rules (
  id TEXT PRIMARY KEY,
  -- NULL: every project.
  project_id TEXT REFERENCES projects(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK (kind IN ('ask', 'allow')),
  pattern TEXT NOT NULL CHECK (length(trim(pattern)) > 0),
  note TEXT,
  created_at TEXT NOT NULL
);
CREATE INDEX idx_approval_rules_project ON approval_rules(project_id);

ALTER TABLE projects ADD COLUMN approval_auto TEXT NOT NULL DEFAULT 'off'
  CHECK (approval_auto IN ('off', 'rules', 'low'));

-- `decision_source` gains 'auto'. SQLite cannot change a CHECK in place: rebuild the table.
-- Nothing references `approvals`, so the rebuild is local to it.
CREATE TABLE approvals_new (
  id TEXT PRIMARY KEY,
  task_id TEXT REFERENCES tasks(id) ON DELETE CASCADE,
  session_id TEXT REFERENCES agent_sessions(id) ON DELETE SET NULL,
  request_id TEXT UNIQUE,
  operation_type TEXT NOT NULL CHECK (operation_type IN (
    'provider_tool_permission', 'run_command', 'modify_settings', 'install_hook',
    'create_worktree', 'remove_worktree', 'commit', 'push', 'merge', 'release', 'other')),
  operation_payload_json TEXT NOT NULL,
  artifact_fingerprint TEXT,
  evidence_refs_json TEXT NOT NULL DEFAULT '[]',
  risk_level TEXT NOT NULL CHECK (risk_level IN ('low', 'medium', 'high', 'critical')),
  status TEXT NOT NULL CHECK (status IN ('pending', 'approved', 'rejected', 'expired', 'cancelled')),
  requested_at TEXT NOT NULL,
  timeout_at TEXT,
  decided_at TEXT,
  decision_source TEXT CHECK (decision_source IN ('user', 'timeout', 'app_unavailable', 'policy', 'auto')),
  decision_note TEXT,
  scope TEXT NOT NULL DEFAULT 'once' CHECK (scope IN ('once', 'session')),
  tool_name TEXT,
  CHECK (task_id IS NOT NULL OR session_id IS NOT NULL),
  CHECK (operation_type <> 'provider_tool_permission' OR session_id IS NOT NULL)
);
INSERT INTO approvals_new (id, task_id, session_id, request_id, operation_type,
    operation_payload_json, artifact_fingerprint, evidence_refs_json, risk_level, status,
    requested_at, timeout_at, decided_at, decision_source, decision_note, scope, tool_name)
  SELECT id, task_id, session_id, request_id, operation_type, operation_payload_json,
    artifact_fingerprint, evidence_refs_json, risk_level, status, requested_at, timeout_at,
    decided_at, decision_source, decision_note, scope, tool_name
  FROM approvals;
DROP TABLE approvals;
ALTER TABLE approvals_new RENAME TO approvals;
CREATE INDEX idx_approvals_pending ON approvals(status, session_id);
CREATE INDEX idx_approvals_session_tool ON approvals(session_id, tool_name, status);
CREATE INDEX idx_approvals_requested ON approvals(requested_at);
