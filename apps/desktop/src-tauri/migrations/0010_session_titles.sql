-- Sessions without a task were titled by their prompt's first line ("You are reviewing one step
-- of a plan…"). They get the short titles AAOP now gives them: Review / Planning / Plan
-- discussion. They are found by the folder they ran in: a reviewer runs in its step's task
-- worktree, a planning agent in its plan's worktree. Sessions whose origin cannot be found keep
-- their title.
UPDATE agent_sessions SET title = 'Review: ' || (
    SELECT t.title FROM tasks t WHERE t.worktree_path = agent_sessions.working_directory LIMIT 1)
  WHERE title LIKE 'You are reviewing one step of a plan%'
    AND EXISTS (SELECT 1 FROM tasks t WHERE t.worktree_path = agent_sessions.working_directory);

UPDATE agent_sessions SET title = 'Plan discussion: ' || (
    SELECT p.title FROM plans p WHERE p.worktree_path = agent_sessions.working_directory LIMIT 1)
  WHERE title LIKE 'The user''s message about the plan%'
    AND EXISTS (SELECT 1 FROM plans p WHERE p.worktree_path = agent_sessions.working_directory);

UPDATE agent_sessions SET title = 'Planning: ' || (
    SELECT p.title FROM plans p WHERE p.worktree_path = agent_sessions.working_directory LIMIT 1)
  WHERE title LIKE 'You are planning the implementation%'
    AND EXISTS (SELECT 1 FROM plans p WHERE p.worktree_path = agent_sessions.working_directory);
