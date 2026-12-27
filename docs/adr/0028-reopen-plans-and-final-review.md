# ADR-028: Reopening a done plan, and a final review by the user

- Status: accepted
- Date: 2026-12-27
- Related: ADR-022 (plans), ADR-024 (plan automation), TDS §6.4, §14.5b

## Context

- **Done was the end.** A plan became done when its last milestone was approved. When the user tried the result and found it incomplete, or wanted more, the only way on was a new task or a new plan. Neither ran on the plan branch, and neither kept the plan's history.
- **Done could happen without the user.** With "Merge automatically" (ADR-024), AAOP approved the last milestone too, so a plan could end without anyone trying the result.

## Decision

- **Reopen with changes.** A done plan (Claude Code) can be reopened with the user's feedback: what is not right, and what to add or change.
  - The plan becomes `drafting` and starts a new **round** (`plans.round` + 1). The planning agent runs read-only in the plan's worktree, which holds everything merged, with the finished outline and the feedback.
  - It proposes **one or more new milestones** after the finished ones: fixes, new features or changes, as many as the work needs. It is not limited to a single "fixes" milestone.
  - **Finished milestones cannot change.** `replace_outline` keeps approved milestones and their steps. A proposal or an edit that repeats a finished milestone (by name, or by holding only its step keys), or reuses a finished step key, is reduced to the new part. New steps may depend on finished ones.
  - The draft is discussed and edited as usual. **Approve** creates tasks only for steps without one and reuses the plan's checks task. The plan is `active` again on the same branch.
  - **Discard changes** drops the round's milestones; the plan is `done` again (`draft → done`, only when `round > 0`).
  - The plan's worktree must still exist; otherwise reopening is refused.
- **Final review by you** (`plans.final_review`, default on, also for existing plans). Merge automatically still approves milestones on its own, except the **last open milestone** (of the plan, or of a round), which waits for the user with the note "The last milestone waits for you (Final review by you is on)". Turning it off restores ADR-024's behaviour.

## Consequences

- New transitions: `done → drafting` (reopen) and `draft → done` (discard a reopening).
- `plan_milestones.round` records which round added a milestone; the plan page shows finished milestones folded and locked above the new ones.
- Done now means "the user approved the last milestone" unless Final review is turned off.
- A reopened plan keeps one branch and one history, so merging it into `main` is still one step for the user.
