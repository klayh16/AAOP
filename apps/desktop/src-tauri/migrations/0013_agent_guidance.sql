-- Agents launched with the permission bridge get a short note steering them toward commands
-- AAOP can read (ADR-025 follow-up). Per project; on by default.
ALTER TABLE projects ADD COLUMN agent_guidance INTEGER NOT NULL DEFAULT 1 CHECK (agent_guidance IN (0, 1));
