-- The discussion with a plan's planning agent while the plan is a draft (ADR-022). `note` says
-- what an agent reply changed in the outline ("+2 steps, -1, 3 changed").
CREATE TABLE plan_messages (
  id TEXT PRIMARY KEY,
  plan_id TEXT NOT NULL REFERENCES plans(id) ON DELETE CASCADE,
  role TEXT NOT NULL CHECK (role IN ('user', 'agent')),
  text TEXT NOT NULL,
  note TEXT,
  session_id TEXT REFERENCES agent_sessions(id) ON DELETE SET NULL,
  created_at TEXT NOT NULL
);

CREATE INDEX idx_plan_messages_plan ON plan_messages(plan_id, created_at);
