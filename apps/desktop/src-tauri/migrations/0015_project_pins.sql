-- Pinned projects come first in lists, most recently pinned on top; at most three.
ALTER TABLE projects ADD COLUMN pinned_at TEXT;
