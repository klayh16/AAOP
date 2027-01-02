# ADR-032: A graph view of a plan, with milestones as columns

- **Status:** accepted (2027-01-02); editing added the same day
- **Extends:** ADR-022 (plans). Narrows the §1.4 non-goal "complex workflow graph editor".

## Context

A plan with 20+ steps and dependencies across milestones is hard to follow as a list ("after
m1-data, m1-auth"): which step holds the others back, what can start now, how far the end is.
A first graph (dagre, one layout per milestone, milestones stacked) drew every dependency and
routed lines across the canvas; on a real six-milestone plan it was unreadable. A layered layout
of the whole plan (ELK) was measured on the same plan: 18 layers, about 5,400 px wide and 450 px
tall, because plans have long dependency chains.

## Decision

1. Plans have a **List / Graph** toggle, remembered per plan. The graph is read-only for now.
2. **Milestones are columns** left to right; a column stacks its steps so a step comes below the
   steps it depends on in that column (ties keep lines from earlier columns short). No layout
   library: the layout is a small pure function (`graphLayout.ts`), tested without a browser.
3. **Only direct dependencies are drawn.** An edge implied by a longer chain is hidden until
   one of its ends is pointed at or selected. Lines run behind the cards.
4. The graph answers *what holds this back* (pointing at a step lights its unfinished
   dependencies and says why), *what can start now* ("Ready"), and *how far the end is*
   (critical path: the longest chain of unfinished steps, each counting one until durations
   exist).
5. Clicking a step opens its details beside the graph, with the same actions as the list
   (merge, resolve, fix, skip, open the task).
6. Drawn with React Flow (`@xyflow/react`, MIT), loaded lazily so the main bundle does not grow.

## Editing a draft on the graph

7. While a plan is a **draft** and no agent works on it, the graph edits its outline: drag from a
   card's right edge to another card (the second waits for the first), click a line and press
   Delete (or the button) to remove a dependency, drag a card to another column to move it, "+ Add
   step" at the foot of a column, and the same edits from the step's details (milestone, wait for,
   stop waiting, remove). Milestones done in earlier rounds stay locked.
8. Every edit goes through the same save as the list (`savePlanSteps`), so list and graph never
   differ, and the planning agent sees the edits. **⌘Z** (or Undo on the notice) restores the
   outline before the last graph edit.
9. **Structural mistakes are refused before saving**, with the reason: a loop, a dependency on a
   later milestone, a move that leaves a dependency behind or ahead of its step. The backend's
   `PlanOutline::problems` still guards approval.
10. **Mistakes of meaning cannot be detected, so AAOP warns and lets the user decide**: removing a
    dependency when the waiting step mentions the other one or shares words with it, when a step
    in a later milestone is left waiting for nothing, or when removing a step others waited for.
    If such a step runs too early anyway, the usual checks, reviewer, retries, merge conflicts and
    milestone gate catch the result; the plan does not stall, it costs agent turns.

## Consequences

- The §1.4 non-goal stands for a general workflow editor; only a draft plan's outline is edited.
- The critical path ignores durations; once AAOP records step durations and costs (roadmap
  step 6) it can weigh them.
