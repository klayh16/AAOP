-- ADR-027: an opt-in OS sandbox for Claude Code's shell, per project. `sandboxed` records
-- whether a session really launched with it, which is what approvals rely on.
ALTER TABLE projects ADD COLUMN sandbox_shell INTEGER NOT NULL DEFAULT 0 CHECK (sandbox_shell IN (0, 1));
ALTER TABLE projects ADD COLUMN sandbox_domains TEXT NOT NULL DEFAULT '["registry.npmjs.org"]';
ALTER TABLE projects ADD COLUMN sandbox_write_paths TEXT NOT NULL DEFAULT '["~/.npm"]';
ALTER TABLE agent_sessions ADD COLUMN sandboxed INTEGER NOT NULL DEFAULT 0 CHECK (sandboxed IN (0, 1));
