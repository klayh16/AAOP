# ADR-022: Plans, semi-automatic orchestration with human merge gates

- Status: accepted (M9.1 implemented; reviewer agent and automatic retries are M9.2)
- Date: 2026-12-22
- Related: TDS §1.4, §19 Milestone 9, ADR-013 (worktrees), ADR-021 (conversation tasks)

## Context

A task fits one clear piece of work on one branch. Building a whole application from a design document such as the TDS does not fit: the work has milestones and steps, some steps depend on others, independent steps could run at the same time, and later steps need the code of earlier ones. A task's worktree always starts from the repository HEAD, so a second task cannot see the first one's work unless the user merges it by hand.

Real use showed this need, which is the condition §19 sets for starting Milestone 9. §1.4 deferred fully autonomous decomposition, a workflow graph editor and automatic merging for the first slice.

## Decision

Add **plans**, at a semi-automatic level:

- **Outline.** A plan belongs to a project and points to a design document inside it. A read-only planning agent proposes the outline: Claude Code with Read/Grep/Glob allowed and Write/Edit/Bash denied under the static bridge. The agent returns it as an `aaop_plan` JSON block of milestones, steps, sections and `depends_on`. The user edits it in a list, not a graph editor, and approves it. AAOP refuses an outline that has cycles, unknown dependencies or dependencies on a later milestone. The user can also write the outline by hand, so plans work with any provider.
- **Approval.** On approval AAOP creates the plan branch `aaop/plan-<slug>` from HEAD, in its own worktree, and one task per step (`acceptEdits`, approvals for everything else).
- **Orchestrator.** `PlanService::reconcile` is idempotent and reads only the database. It runs after every plan action and every 5 s, so it carries on after a restart. It does three things:
  - It starts the steps of the current milestone whose dependencies are merged or skipped, up to `max_parallel`. Each step's worktree starts from the plan branch as it is then (`tasks.start_from_ref`).
  - It finishes the turns it started (ADR-021), so the checks run. A turn the user started is left to the user, and so is every turn while the plan is paused.
  - It maps the step task's outcome:
    - success or manual acceptance: `awaiting_merge`;
    - failure, blocked or unverified: `needs_you`;
    - the user talking to the agent: `with_you`.
- **Merge gate (the user).** AAOP records the step worktree as a snapshot commit, using a temporary index and `commit-tree` kept by `refs/aaop/plans/...`. This leaves the worktree's HEAD, index and files untouched, so its verification evidence stays valid. AAOP then merges the snapshot with `--no-ff` in the plan worktree.
  - A conflict aborts the merge and the step becomes `conflict`.
  - The user can then ask the step's agent to merge the plan branch into its own branch and resolve it. The step's checks run again before it returns to the merge gate.
- **Milestone gate (the user).** When every step of the milestone is merged or skipped, the plan waits for the user to approve the milestone. Approving the last milestone ends the plan.
- AAOP never touches the repository's own branches; merging the plan branch into main is the user's job. A step's task cannot be launched by hand while its step is pending.

Still deferred:
- autonomous decomposition without approval;
- a graph editor;
- automatic merging;
- agent-to-agent messaging.

M9.2 adds:
- a read-only reviewer agent (an `aaop_review` block) before the merge gate;
- automatic retries within `max_auto_retries` (failed checks, requested changes, conflicts);
- verification of the plan branch at each milestone gate.

A reviewer's verdict is advice; verification evidence remains the proof (§11).

## Consequences

- A design document becomes a series of checked, reviewable merges on one branch, with the user deciding at each merge and each milestone.
- Steps and their outcomes are ordinary tasks, so the tasks, sessions, approvals and verification screens keep working for them.
- Parallel steps can conflict; conflicts surface at the merge gate rather than silently.
- New tables `plans`, `plan_milestones`, `plan_steps`, `plan_step_deps` and the column `tasks.start_from_ref` (migration 0006).
