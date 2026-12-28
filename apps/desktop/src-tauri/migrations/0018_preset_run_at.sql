-- When a verification preset runs (ADR-028): at every step, or only at plan milestone gates
-- (slow end-to-end tests). Tasks outside plans run every preset.
ALTER TABLE project_verification_commands ADD COLUMN run_at TEXT NOT NULL DEFAULT 'every_step'
    CHECK (run_at IN ('every_step', 'milestone_gate'));
