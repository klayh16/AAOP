-- What the user ticked in a milestone's "Try it yourself" list, by item text (ADR-031).
ALTER TABLE plan_milestones ADD COLUMN checklist_done_json TEXT NOT NULL DEFAULT '[]';
