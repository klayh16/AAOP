# ADR-024: Plan automation (accept without checks, merge automatically)

- Status: accepted
- Date: 2026-12-23
- Related: ADR-022 (plans), TDS §6.1 (task states), §12.1 (evidence)

## Context

- **Projects without checks:** steps end "completed · unverified", and the user had to accept every step by hand, even after the reviewer approved it. A 14-step plan meant 14 extra clicks.
- **Merging:** every merge and every milestone needed the user, so a plan stopped whenever the user looked away.

## Decision

Two settings per plan, editable at any time until the plan ends (`plan_update_settings`).

**1. Accept steps without checks automatically** (default on)
- When a step's task is `completed_unverified` **and the reviewer approved it**, AAOP accepts the task for the plan (`accepted_manual`).
- The note on the task says why: "accepted by AAOP for the plan: the project has no checks and the reviewer approved".
- Without a reviewer, nothing independent has looked at the work, so the step still waits for the user.
- **Departure from "a provider's final message is not proof":** the evidence here is the reviewer's independent read of the diff, not the working agent's own report. It is weaker than checks, so it shows as accepted, never as succeeded.

**2. Merge automatically** (default off)
- Steps that reach the merge gate are merged by AAOP. Their note says "Merged by AAOP".
- When every step of a milestone is settled and the plan-branch checks did not fail (they passed, or there are none), AAOP approves the milestone and opens the next one.
- AAOP still stops for the user:
  - at a merge conflict, once automatic retries are used up;
  - when the plan-branch checks fail;
  - while the plan is paused.

## Consequences

- A plan with checks, a reviewer and Merge automatically on runs from approval to the end without the user, unless something fails.
- Accepted-by-reviewer steps carry less evidence than checked ones. The task's note and status (`accepted_manual`, never `succeeded`) keep that visible.
- The plan branch is still the user's to merge into their main branch.
