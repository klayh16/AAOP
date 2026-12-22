-- Milestone 9 (ADR-022): plans split a design document into milestones and steps. Each step is
-- a task; steps run in dependency order, in parallel where independent, and are merged into the
-- plan's integration branch only when the user says so.

-- A task's worktree is created from this commit instead of the repository HEAD (plan steps start
-- from the plan branch).
ALTER TABLE tasks ADD COLUMN start_from_ref TEXT;

CREATE TABLE plans (
  id TEXT PRIMARY KEY,
  project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  title TEXT NOT NULL,
  source_path TEXT NOT NULL,
  notes TEXT NOT NULL DEFAULT '',
  provider TEXT NOT NULL DEFAULT 'claude_code'
    CHECK (provider IN ('claude_code', 'codex', 'gemini_cli')),
  status TEXT NOT NULL CHECK (status IN (
    'drafting', 'draft', 'active', 'paused', 'milestone_review', 'done', 'cancelled')),
  status_reason TEXT,
  max_parallel INTEGER NOT NULL DEFAULT 2 CHECK (max_parallel BETWEEN 1 AND 8),
  max_auto_retries INTEGER NOT NULL DEFAULT 2 CHECK (max_auto_retries BETWEEN 0 AND 10),
  planner_session_id TEXT REFERENCES agent_sessions(id) ON DELETE SET NULL,
  base_commit TEXT,
  branch_name TEXT,
  worktree_path TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE plan_milestones (
  id TEXT PRIMARY KEY,
  plan_id TEXT NOT NULL REFERENCES plans(id) ON DELETE CASCADE,
  position INTEGER NOT NULL,
  name TEXT NOT NULL,
  approved_at TEXT,
  UNIQUE (plan_id, position)
);

CREATE TABLE plan_steps (
  id TEXT PRIMARY KEY,
  plan_id TEXT NOT NULL REFERENCES plans(id) ON DELETE CASCADE,
  milestone_id TEXT NOT NULL REFERENCES plan_milestones(id) ON DELETE CASCADE,
  position INTEGER NOT NULL,
  key TEXT NOT NULL,
  title TEXT NOT NULL,
  objective TEXT NOT NULL,
  sections_json TEXT NOT NULL DEFAULT '[]',
  constraints_json TEXT NOT NULL DEFAULT '[]',
  acceptance_json TEXT NOT NULL DEFAULT '[]',
  task_id TEXT REFERENCES tasks(id) ON DELETE SET NULL,
  status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN (
    'pending', 'running', 'with_you', 'reviewing', 'awaiting_merge', 'merged', 'conflict', 'needs_you',
    'skipped', 'cancelled')),
  status_reason TEXT,
  auto_retries_used INTEGER NOT NULL DEFAULT 0,
  -- The session the orchestrator launched last; a turn it did not launch is the user's.
  orchestrated_session_id TEXT,
  snapshot_commit TEXT,
  merge_commit TEXT,
  review_json TEXT,
  updated_at TEXT NOT NULL,
  UNIQUE (plan_id, key)
);

CREATE TABLE plan_step_deps (
  step_id TEXT NOT NULL REFERENCES plan_steps(id) ON DELETE CASCADE,
  depends_on_step_id TEXT NOT NULL REFERENCES plan_steps(id) ON DELETE CASCADE,
  PRIMARY KEY (step_id, depends_on_step_id)
);

CREATE INDEX idx_plan_steps_plan ON plan_steps(plan_id, position);
CREATE INDEX idx_plan_steps_task ON plan_steps(task_id);
