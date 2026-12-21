-- AAOP schema v1 (TDS §9.2). Applied once; never edit after release, add a new migration instead.

CREATE TABLE projects (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  root_path TEXT NOT NULL UNIQUE,
  display_path TEXT NOT NULL,
  is_git INTEGER NOT NULL DEFAULT 0 CHECK (is_git IN (0, 1)),
  git_remote_url TEXT,
  default_branch TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  archived_at TEXT
);

CREATE TABLE provider_installations (
  id TEXT PRIMARY KEY,
  provider TEXT NOT NULL,
  executable_path TEXT NOT NULL,
  version TEXT,
  availability TEXT NOT NULL
    CHECK (availability IN ('available', 'missing', 'invalid', 'needs_auth', 'unknown')),
  capabilities_json TEXT NOT NULL,
  last_probed_at TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE(provider, executable_path)
);

CREATE TABLE tasks (
  id TEXT PRIMARY KEY,
  project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
  title TEXT NOT NULL,
  description TEXT NOT NULL DEFAULT '',
  objective TEXT NOT NULL,
  constraints_json TEXT NOT NULL DEFAULT '[]',
  acceptance_criteria_json TEXT NOT NULL DEFAULT '[]',
  delivery_requirements_json TEXT NOT NULL DEFAULT '[]',
  requirements_version INTEGER NOT NULL DEFAULT 1,
  status TEXT NOT NULL CHECK (status IN (
    'draft', 'ready', 'queued', 'running', 'waiting_for_input', 'waiting_for_approval',
    'blocked', 'verifying', 'succeeded', 'failed', 'stalled', 'budget_exhausted',
    'completed_unverified', 'accepted_manual', 'cancelled')),
  status_reason TEXT,
  phase TEXT NOT NULL DEFAULT 'unknown'
    CHECK (phase IN ('plan', 'investigate', 'implement', 'verify', 'deliver', 'unknown')),
  priority TEXT NOT NULL DEFAULT 'normal' CHECK (priority IN ('low', 'normal', 'high')),
  budget_max_attempts INTEGER,
  budget_max_duration_seconds INTEGER,
  budget_max_cost_usd REAL,
  attempts_used INTEGER NOT NULL DEFAULT 0,
  base_ref TEXT,
  branch_name TEXT,
  worktree_path TEXT,
  permission_policy_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  started_at TEXT,
  completed_at TEXT
);

CREATE INDEX idx_tasks_project_status ON tasks(project_id, status);
CREATE INDEX idx_tasks_status ON tasks(status);

CREATE TABLE agent_sessions (
  id TEXT PRIMARY KEY,
  provider_installation_id TEXT REFERENCES provider_installations(id) ON DELETE SET NULL,
  provider TEXT NOT NULL,
  provider_session_id TEXT,
  project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
  origin TEXT NOT NULL CHECK (origin IN ('managed', 'observed', 'imported')),
  control_mode TEXT NOT NULL CHECK (control_mode IN ('owned_process', 'provider_api', 'observe_only')),
  status TEXT NOT NULL CHECK (status IN (
    'discovering', 'starting', 'running', 'waiting_for_input', 'waiting_for_approval', 'idle',
    'interrupting', 'interrupted', 'completed', 'failed', 'unknown')),
  status_reason TEXT,
  executable_path_snapshot TEXT,
  working_directory TEXT,
  process_id INTEGER,
  process_group_id INTEGER,
  process_started_at TEXT,
  stdout_offset INTEGER NOT NULL DEFAULT 0 CHECK (stdout_offset >= 0),
  stderr_offset INTEGER NOT NULL DEFAULT 0 CHECK (stderr_offset >= 0),
  permission_bridge TEXT NOT NULL DEFAULT 'none' CHECK (permission_bridge IN ('aaop_mcp', 'static', 'none')),
  started_at TEXT,
  last_activity_at TEXT,
  ended_at TEXT,
  exit_code INTEGER,
  model_name TEXT,
  usage_json TEXT,
  capabilities_snapshot_json TEXT NOT NULL,
  stdout_log_path TEXT,
  stderr_log_path TEXT,
  transcript_path TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE INDEX idx_sessions_status ON agent_sessions(status);
CREATE INDEX idx_sessions_project ON agent_sessions(project_id);
CREATE INDEX idx_sessions_provider_session ON agent_sessions(provider, provider_session_id);

CREATE TABLE task_sessions (
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  session_id TEXT NOT NULL REFERENCES agent_sessions(id) ON DELETE CASCADE,
  role TEXT NOT NULL DEFAULT 'primary'
    CHECK (role IN ('primary', 'investigation', 'implementation', 'review', 'verification', 'other')),
  linked_at TEXT NOT NULL,
  linked_by TEXT NOT NULL DEFAULT 'user' CHECK (linked_by IN ('user', 'orchestrator')),
  PRIMARY KEY(task_id, session_id)
);

-- At most one primary session per task (TDS §5.6).
CREATE UNIQUE INDEX idx_task_sessions_one_primary ON task_sessions(task_id) WHERE role = 'primary';
CREATE INDEX idx_task_sessions_session ON task_sessions(session_id);

CREATE TABLE agent_events (
  id TEXT PRIMARY KEY,
  session_id TEXT REFERENCES agent_sessions(id) ON DELETE SET NULL,
  task_id TEXT REFERENCES tasks(id) ON DELETE SET NULL,
  provider TEXT NOT NULL,
  provider_event_id TEXT,
  event_type TEXT NOT NULL,
  source TEXT NOT NULL
    CHECK (source IN ('stdout', 'stderr', 'hook', 'app', 'provider_api', 'recovery', 'verification')),
  occurred_at TEXT,
  received_at TEXT NOT NULL,
  sequence_no INTEGER,
  summary TEXT NOT NULL,
  payload_json TEXT NOT NULL,
  raw_payload_ref TEXT,
  dedupe_key TEXT UNIQUE
);

CREATE INDEX idx_agent_events_session_time ON agent_events(session_id, received_at);
CREATE INDEX idx_agent_events_session_seq ON agent_events(session_id, sequence_no);
CREATE INDEX idx_agent_events_task_time ON agent_events(task_id, received_at);
CREATE INDEX idx_agent_events_type ON agent_events(event_type);

CREATE TABLE task_events (
  id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  event_type TEXT NOT NULL,
  occurred_at TEXT NOT NULL,
  payload_json TEXT NOT NULL
);

CREATE INDEX idx_task_events_task_time ON task_events(task_id, occurred_at);

-- Event history is append-only (TDS §5.7, ADR-009). Sessions and tasks are archived, not
-- deleted, so these triggers also stop a delete that would cascade into event rows.
CREATE TRIGGER agent_events_no_update BEFORE UPDATE ON agent_events
BEGIN SELECT RAISE(ABORT, 'agent_events is append-only'); END;
CREATE TRIGGER agent_events_no_delete BEFORE DELETE ON agent_events
BEGIN SELECT RAISE(ABORT, 'agent_events is append-only'); END;
CREATE TRIGGER task_events_no_update BEFORE UPDATE ON task_events
BEGIN SELECT RAISE(ABORT, 'task_events is append-only'); END;
CREATE TRIGGER task_events_no_delete BEFORE DELETE ON task_events
BEGIN SELECT RAISE(ABORT, 'task_events is append-only'); END;

CREATE TABLE artifacts (
  id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  session_id TEXT REFERENCES agent_sessions(id) ON DELETE SET NULL,
  kind TEXT NOT NULL CHECK (kind IN (
    'file', 'diff', 'commit', 'branch', 'pull_request', 'test_report', 'log', 'screenshot', 'other')),
  name TEXT NOT NULL,
  uri_or_path TEXT NOT NULL,
  version_fingerprint TEXT,
  metadata_json TEXT NOT NULL DEFAULT '{}',
  created_at TEXT NOT NULL
);

CREATE INDEX idx_artifacts_task ON artifacts(task_id);

CREATE TABLE project_worktree_setup (
  project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
  copy_files_json TEXT NOT NULL DEFAULT '[]',
  setup_commands_json TEXT NOT NULL DEFAULT '[]',
  timeout_seconds INTEGER NOT NULL DEFAULT 900,
  updated_at TEXT NOT NULL
);

CREATE TABLE project_verification_commands (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  executable TEXT NOT NULL,
  argv_json TEXT NOT NULL DEFAULT '[]',
  relative_cwd TEXT NOT NULL DEFAULT '.',
  timeout_seconds INTEGER NOT NULL DEFAULT 600,
  required INTEGER NOT NULL DEFAULT 1 CHECK (required IN (0, 1)),
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  UNIQUE(project_id, name)
);

CREATE TABLE verification_runs (
  id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  project_id TEXT REFERENCES projects(id) ON DELETE SET NULL,
  command_id TEXT REFERENCES project_verification_commands(id) ON DELETE SET NULL,
  command_name TEXT NOT NULL,
  argv_json TEXT NOT NULL,
  working_directory TEXT NOT NULL,
  artifact_fingerprint TEXT,
  artifact_fingerprint_after TEXT,
  status TEXT NOT NULL CHECK (status IN (
    'queued', 'running', 'passed', 'failed', 'environment_failure', 'timed_out', 'cancelled',
    'mutated_artifact')),
  exit_code INTEGER,
  stdout_log_path TEXT,
  stderr_log_path TEXT,
  started_at TEXT,
  ended_at TEXT,
  summary TEXT
);

CREATE INDEX idx_verification_runs_task ON verification_runs(task_id);

CREATE TABLE approvals (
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
  decision_source TEXT CHECK (decision_source IN ('user', 'timeout', 'app_unavailable', 'policy')),
  decision_note TEXT,
  CHECK (task_id IS NOT NULL OR session_id IS NOT NULL),
  CHECK (operation_type <> 'provider_tool_permission' OR session_id IS NOT NULL)
);

CREATE INDEX idx_approvals_pending ON approvals(status, session_id);

CREATE TABLE checkpoints (
  id TEXT PRIMARY KEY,
  task_id TEXT NOT NULL REFERENCES tasks(id) ON DELETE CASCADE,
  version INTEGER NOT NULL,
  phase TEXT NOT NULL,
  confirmed_json TEXT NOT NULL DEFAULT '[]',
  rejected_hypotheses_json TEXT NOT NULL DEFAULT '[]',
  next_steps_json TEXT NOT NULL DEFAULT '[]',
  unverified_json TEXT NOT NULL DEFAULT '[]',
  artifact_refs_json TEXT NOT NULL DEFAULT '[]',
  contract_version INTEGER NOT NULL,
  created_at TEXT NOT NULL,
  UNIQUE(task_id, version)
);

CREATE TABLE user_settings (
  key TEXT PRIMARY KEY,
  value_json TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
