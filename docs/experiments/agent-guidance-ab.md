# Experiment: does agent guidance cut approvals without costing quality?

Status: prepared, not run. Each run spends real tokens; run it only with the user's go-ahead.

## Question

With `--append-system-prompt` guidance on, do Claude Code sessions:
- raise fewer approval requests that reach the user;
- keep the same verification outcome (checks pass);
- spend about the same number of turns, tokens and time?

## Setup

- A throwaway copy of a real project (for example a branch of homeassetmanager) with
  verification presets (typecheck, lint, tests), in its own AAOP data folder
  (`AAOP_DATA_DIR`), debug build, automatic approval on Low risk, same rules for both arms.
- Three small tasks that match real work, each with a clear contract:
  1. Add one screen with a test (new files plus a route).
  2. Rename a field across several files and update tests.
  3. Fix a failing test by changing source.
- Two arms: guidance **on** and **off** (Project settings toggle). Same model, same task
  text. Two runs per task per arm (model output varies): 12 runs.

## What to record per run (all already stored by AAOP)

| Measure | Where |
|---|---|
| Requests that reached the user / allowed automatically | `approvals` by `decision_source` and session |
| Requests by reason (opaque, network, high risk) | re-run `evaluate` on each request |
| Turns, tokens, cost | the session's `result` event (`num_turns`, `usage`, `total_cost_usd`) |
| Wall time | session `started_at` / `ended_at` |
| Outcome | task status after Finish (verified, failed, unverified) |

Answer requests promptly in both arms, the same way (allow what Low risk would allow).

## Reading the result

Guidance is worth keeping on if user-facing requests drop clearly (expect most of the drop
in opaque commands: heredocs, inline scripts, `$(…)`), outcomes do not get worse, and turns
or cost rise by no more than about 10–15%. Otherwise turn it off by default and keep it as an
opt-in.
