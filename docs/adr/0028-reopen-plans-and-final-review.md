# ADR-028: Reopening a done plan, final review by the user, acceptance criteria by check, milestone-gate checks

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

- **Acceptance criteria say how they are checked.** A step's criterion is `{text, check}` with `check` one of `test` (a test or check command proves it), `review` (the reviewer can tell from the change) or `you` (only a person trying the product can tell). Plain text from older plans reads as `review`. They map to the task contract as `command`, `manual_or_command` and `manual`.
  - Planning prompts ask for observable criteria with concrete data, never "works well".
  - Each milestone has a `checklist` (`plan_milestones.checklist_json`) of what the user should try at its review. The milestone review shows it, plus the steps' `you` criteria, as tick boxes for the user's own use (not required to approve).
  - The reviewer is given the `test` and `review` criteria as AC1, AC2…, is told not to judge the `you` ones, and answers `criteria: [{id, met, note}]`. Any unmet criterion makes the verdict `changes_requested`, whatever the reviewer wrote, and the fix message lists them.
- **Checks that run only at milestone gates.** A verification preset has `run_at`: `every_step` (default) or `milestone_gate`. Plan steps run only `every_step` presets; the plan branch at a milestone gate, and tasks outside plans, run all of them. This is the place for slow end-to-end tests (Playwright, Maestro, Detox).
  - When the project has no milestone-gate preset, the planning prompt may suggest an early "Set up end-to-end tests (suggested)" step; the user keeps or removes it in the draft.
  - AAOP never adds a check by itself: once such a step is merged, the plan page reminds the user to add its command as a milestone-gate check.

## Consequences

- New transitions: `done → drafting` (reopen) and `draft → done` (discard a reopening).
- `plan_milestones.round` records which round added a milestone; the plan page shows finished milestones folded and locked above the new ones.
- Done now means "the user approved the last milestone" unless Final review is turned off.
- A step whose project has only milestone-gate presets finishes unverified, as with no presets; keep at least one quick check that runs at every step.
- A reopened plan keeps one branch and one history, so merging it into `main` is still one step for the user.
