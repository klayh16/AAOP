-- ADR-028: a done plan can be reopened with more milestones; each reopening is a round.
-- `final_review`: the last milestone of a round always waits for the user.
ALTER TABLE plans ADD COLUMN round INTEGER NOT NULL DEFAULT 0;
ALTER TABLE plans ADD COLUMN final_review INTEGER NOT NULL DEFAULT 1 CHECK (final_review IN (0, 1));
ALTER TABLE plan_milestones ADD COLUMN round INTEGER NOT NULL DEFAULT 0;
