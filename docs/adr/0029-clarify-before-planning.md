# ADR-029: Clarify the requirements before planning

- Status: accepted
- Date: 2026-12-28
- Related: ADR-022 (plans), ADR-028 (reopening, criteria by check), TDS §6.4, §14.5b

## Context

- A plan starts from the user's description and documents. When they leave things open (users, scope, platforms, data, edge cases, what "done" means), the planning agent guesses, and wrong guesses surface only after the work is built, as rework or reopenings.

## Decision

- **A Clarify stage between Describe and Plan** (Describe › Clarify › Plan › Run), offered on a new draft with no steps: **Ask me questions first** (recommended) or **Skip, plan now**.
- **The interviewer** is a read-only Claude Code agent (the planner's policy) in the plan's worktree. It reads the brief, the documents and the repository and answers with an `aaop_questions` block: `done`, `coverage` (per area: clear, assumed, missing), up to 8 `questions` (topic, question, why it matters, options, the recommended option, single or multiple choice) or, when done, `requirements` in Markdown (Goal, Users, In scope, Out of scope, Decisions, Acceptance, Assumptions).
  - It asks only what changes what gets built; sensible defaults are decided and listed under Assumptions.
  - At most 3 rounds. Each round starts afresh with the earlier questions and answers in the prompt (not a resumed session), so every round is reproducible from the stored record. The third round, or **Enough, write the requirements**, must end with requirements.
  - The block is read leniently: blank questions dropped, missing or repeated ids renumbered, an out-of-range recommendation dropped. A turn with nothing usable leaves the plan a draft with a note (Try again or Skip).
- **Answers** are a choice (or several), the user's own words, or **Let the agent decide** (also what an unanswered question means). They are stored per round in `plans.clarify_json`.
- **Requirements** are written by AAOP (the agent stays read-only) to `docs/plan/REQUIREMENTS.md` on the plan branch, committed, and added to the plan's documents. The user reviews and edits them (each save is committed), then **Plan from these requirements**. The planning prompt says this file wins over the other documents, and builds acceptance criteria and milestone checklists from its Acceptance section.
- `plan_answer_questions(plan_id, answers, finish)` covers both "send answers" and "write the requirements now"; there is no separate finish command.

## Consequences

- One to three extra read-only agent turns per plan, small next to a round of rework.
- The requirements stay with the plan (Requirements link on the plan page) for later review and reopening.
- Not yet: the reviewer does not read the requirements (it judges a step against its criteria), and Reopen with changes does not interview first.
