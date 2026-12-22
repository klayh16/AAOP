-- Plans read their documents from `docs/plan/` on the plan branch (ADR-022): the files the user
-- imported and, when they described the work directly, BRIEF.md. Paths are relative to the repo.
ALTER TABLE plans ADD COLUMN documents_json TEXT NOT NULL DEFAULT '[]';
