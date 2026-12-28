-- What the user should try at a milestone's review (ADR-028, acceptance criteria by check).
ALTER TABLE plan_milestones ADD COLUMN checklist_json TEXT NOT NULL DEFAULT '[]';
