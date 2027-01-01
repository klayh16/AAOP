# ADR-031: Request changes at a milestone; Reopen can ask questions first

- **Status:** accepted (2027-01-01)
- **Extends:** ADR-022 (plans), ADR-028 (reopen, final review), ADR-029 (clarify)

## Context

At a milestone gate the user tries the result (the "Try it yourself" list). Until now the only
answers were *Approve* or, once the plan was done, *Reopen with changes*. A small defect found at
the gate therefore meant approving work the user knew was wrong. Reopening also went straight to
the planning agent, although the interviewer of ADR-029 is better at turning a vague note ("the
export is confusing") into decisions, and the plan's `REQUIREMENTS.md` should record them.

## Decision

1. **Request changes…** at a milestone waiting for review adds **one fix step** to that
   milestone. Its key is `m<N>-fix-<n>`, its title "Fix: <first line>", its objective the user's
   note plus the milestone's checklist and a reference to `REQUIREMENTS.md`; it depends on every
   step of the milestone and its task is created at once. The plan goes back to `active`; the step
   is checked, reviewed and merged like any other, and the milestone comes back to the gate with
   its checks run again. Merged steps are not touched. Larger changes are still a reopening.
2. **Reopen with changes** has an option *Ask me questions first* (on by default when the plan has
   requirements). The round starts as before, then the interviewer runs with the user's note and
   the current requirements, asks only about what the note leaves unclear (up to three rounds), and
   rewrites `REQUIREMENTS.md` with a *Changes in round N* section. Planning then uses the reopening
   prompt, told that the requirements were updated. Clarify is allowed while the plan's open
   (unapproved) milestones have no steps, so it works in a reopened round.
3. The reviewer is pointed at `docs/plan/REQUIREMENTS.md` when the step's worktree has it.
4. Ticks in the "Try it yourself" list are stored per milestone (`checklist_done_json`).

## Consequences

- A gate can loop (request, fix, review) as often as the user needs; each loop is visible as a
  step and a "Requested changes" message.
- No new plan status or subsystem: targeted replanning in the roadmap extends these two paths.
- The fix step's single criterion is checked by the user ("you"), since only the user knows what
  they saw.
