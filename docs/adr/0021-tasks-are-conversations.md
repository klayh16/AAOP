# ADR-021: Tasks are conversations; the user finishes them

- Status: accepted
- Date: 2026-12-22
- Related: ADR-015, TDS §6.1, §11, §12.3

## Context

Each managed session is one provider turn (`claude -p`), detached from the app (ADR-015). Until now, the end of the primary session's turn also ended the task: it went to `verifying` or `completed_unverified` at once. Real work rarely fits in one turn. The user wants to steer the agent over several turns and decide when the work is done.

## Decision

- A turn that finishes or that the user stops moves the task to `waiting_for_input` ("your turn"). A failed or crashed turn still moves it to `failed`.
- From `waiting_for_input` the user either:
  - sends a **follow-up**: `waiting_for_input → queued`. The next turn resumes the conversation with `--resume <previous> --fork-session` when the provider supports it (Claude Code). Otherwise it starts a new conversation from the task contract, the checkpoint and the request. A follow-up does not count against `budget_max_attempts`; it continues the same attempt.
  - or **finishes** the task: `waiting_for_input → verifying` when the project has verification presets, otherwise `→ completed_unverified`. Verification therefore runs once, on the final artifact.
- Every turn is still a separate detached process, so turns survive an app restart and recovery is unchanged.

## Consequences

- No task reaches a verdict without the user saying it is finished; a quiet `waiting_for_input` task is the user's turn, not a stall.
- Stopping a turn no longer cancels the task. Cancelling stays a separate action.
- The TDS §6.1 diagram gains the user edges `waiting_for_input → queued | verifying | completed_unverified`. The primary session ending no longer leads to `verifying` directly.
