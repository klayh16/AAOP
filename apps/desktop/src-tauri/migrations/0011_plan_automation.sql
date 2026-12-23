-- ADR-024: per-plan automation. Without checks, a step the reviewer approved can count as
-- accepted; ready steps can merge and milestones can be approved without the user.
ALTER TABLE plans ADD COLUMN auto_accept_unchecked INTEGER NOT NULL DEFAULT 1;
ALTER TABLE plans ADD COLUMN auto_merge INTEGER NOT NULL DEFAULT 0;
