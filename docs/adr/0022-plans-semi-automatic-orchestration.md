# ADR-022: Plans, semi-automatic orchestration with human merge gates

- Status: accepted (M9.1 and M9.2 implemented)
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

### Documents and new projects (added after M9.1)

- **What a plan needs:** documents, a description (`brief`), or both. Documents are imported from anywhere on disk (several files, up to 10 MB each, 30 MB in all).
- **Creating the plan:** AAOP creates the plan branch and worktree from HEAD. It copies the documents to `docs/plan/`, writes the description to `docs/plan/BRIEF.md` and commits them on the plan branch. Every step and every provider can then read them in its worktree, and they travel with the code when the user merges the plan branch. Main is not touched.
- **Planning agent:** it runs read-only in the plan worktree, so the project folder stays free.
- **New project:** a plan can start one. `project_create(parent_dir, name)` creates the folder, runs `git init -b main`, makes an empty first commit and adds the project. It never reuses a folder that already exists.

### Discussing the draft (added after M9.1)

- While a plan is a draft, the user discusses it with the planning agent (`plan_discuss`).
- **Each message continues the planning conversation** (`--resume … --fork-session`), so the documents are not read again. It carries the current outline as JSON, so the agent sees the user's own edits. If the conversation cannot be continued, a new planning session starts from the documents, the outline and the message.
- **The reply:**
  - with an `aaop_plan` block, it replaces the draft, and the discussion notes what changed (steps added, removed, changed);
  - without one, it is an answer and the outline stays.
- **One message at a time:** while the agent works the plan is `drafting` and its steps are locked.
- **Storage:** messages are kept in `plan_messages` (migration 0008).

### Handoffs between steps (added after M9.1)

- **The handoff note:** when a step is merged, AAOP writes its handoff note to `docs/plan/handoffs/<key>.md` and commits it on the plan branch. The note comes from the step task's latest checkpoint and the agent's last reply:
  - what was done;
  - files changed;
  - known facts, ruled-out ideas, open questions and what was left for later. Entries the agent reported are marked unverified;
  - the check verdict.
- **A step's prompt carries:**
  - the full notes of its direct dependencies;
  - one-line summaries of its indirect ancestors (nearest first, each once).
- **Budget:** about 6,000 characters. What does not fit is named, with a pointer to `docs/plan/handoffs/`.
- **Before:** a step got at most five "confirmed" lines from its direct dependencies only.

### M9.2: reviewer, automatic retries, plan-branch checks

- **Reviewer:** when a step's checks pass, a read-only reviewer (Claude Code, the planner's policy, in the step's worktree) reads:
  - the objective, the criteria and the constraints;
  - the handoff note;
  - the diff, cut to about 30 KB.

  It answers with an `aaop_review` block: `approve` or `changes_requested`, a summary, and findings with a severity.
  - `approve` sends the step to the merge gate.
  - `changes_requested` goes back to the step's agent while retries are left; after that, the user asks the agent to fix it (no retry spent) or merges anyway, since the checks passed.
  - No verdict, or no reviewer able to run, still reaches the merge gate, with a note.
  - Plans choose `review_enabled` (default on).
- **Automatic retries,** up to `max_auto_retries` per step:
  - failed checks: the follow-up carries the failing command, its exit code and the end of its output;
  - requested changes: the follow-up carries the findings;
  - merge conflicts: the resolve flow starts by itself.
  - Blocked steps and steps the user is talking to are not retried.
- **Plan-branch checks:** each plan has a hidden `integration` task (`tasks.kind`) on the plan worktree, so the milestone gate runs the project's presets on the merged plan branch through the normal verification service.
  - A failing gate offers **Re-run checks** and **Approve anyway**, with a confirmation.
  - New task edges `ready | succeeded | accepted_manual → verifying` (user, "check the current artifact") make this possible for any task.
- **When the project has no checks,** a step finishes unverified and the reviewer still runs: it is then the only automatic look at the work. An approval leaves the step waiting for the user to accept the task, since a verdict is not evidence; requested changes are retried as usual.
- **Turns the orchestrator finishes** are recorded as "finished by AAOP for the plan", not "finished by you".
- The reviewer's verdict is advice; the evidence of success remains verification bound to the fingerprint.

## Consequences

- A design document becomes a series of checked, reviewable merges on one branch, with the user deciding at each merge and each milestone.
- Steps and their outcomes are ordinary tasks, so the tasks, sessions, approvals and verification screens keep working for them.
- Parallel steps can conflict; conflicts surface at the merge gate rather than silently.
- New tables `plans`, `plan_milestones`, `plan_steps`, `plan_step_deps` and the column `tasks.start_from_ref` (migration 0006).
