# ADR-030: A merged step's branch holds its work; removing a worktree can delete an empty branch

- Status: accepted
- Date: 2026-12-29
- Related: ADR-013 (worktrees, branches kept), ADR-022 (merge from a snapshot without touching the worktree), ADR-023 (caches)

## Context

- Merging a step records its worktree as a snapshot commit (parent: the step branch's HEAD) under a hidden ref, and merges that into the plan branch. The step's branch and the worktree's index were left alone.
- So after a merge the worktree still looked uncommitted ("21 uncommitted"), although every change was in the plan branch, and the step's branch usually held nothing: agents rarely commit. The worktree list therefore warned that removing it would lose changes, and "the branch is kept" kept an empty branch; a project collected dozens of them.

## Decision

- **After a successful merge, the step's branch moves to the snapshot** (`git update-ref` with the old value, so a branch that moved meanwhile is left alone) and the worktree's index follows (`git reset`). Files on disk are not touched. The worktree then reads clean, and the branch holds exactly what was merged.
- **Steps merged before this** are fixed once at start-up, only where the branch is still at the snapshot's parent and the worktree's content equals the snapshot's tree. Anything edited after the merge is left as it is.
- **Uncommitted changes are counted without caches** (ADR-023 patterns), in the worktree list and when removing.
- **Removing a worktree can delete its branch** when asked (`delete_branch`, default off for callers) and only when the branch has no commit that its base and, for a plan step, the plan branch do not already contain. A branch with commits of its own is always kept. The worktree list offers this with the box ticked; the task page offers it too.
- The plan branch's own worktree is never listed or removed here.

## Consequences

- Clean-up preselects merged steps, and removing them frees the folder and the empty branch.
- The merge no longer leaves the step worktree exactly as the agent left it: its branch and index change, its files do not. This departs from ADR-022's "without touching the worktree" for the branch and index only.
- Known, not changed here: launching a task again after its worktree was removed creates the worktree with `-b <branch>`, which fails when the old branch was kept.
