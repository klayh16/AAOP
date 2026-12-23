-- Milestone 9.2 (ADR-022): a reviewer agent per step, automatic retries and checks of the plan
-- branch at each milestone gate. The plan branch is checked through a hidden `integration` task,
-- so verification works exactly as for any task.
ALTER TABLE tasks ADD COLUMN kind TEXT NOT NULL DEFAULT 'work' CHECK (kind IN ('work', 'integration'));
ALTER TABLE plans ADD COLUMN review_enabled INTEGER NOT NULL DEFAULT 1;
ALTER TABLE plans ADD COLUMN integration_task_id TEXT REFERENCES tasks(id) ON DELETE SET NULL;
ALTER TABLE plan_milestones ADD COLUMN check_status TEXT
  CHECK (check_status IN ('running', 'passed', 'failed', 'skipped'));
ALTER TABLE plan_milestones ADD COLUMN check_note TEXT;
ALTER TABLE plan_steps ADD COLUMN review_session_id TEXT REFERENCES agent_sessions(id) ON DELETE SET NULL;
