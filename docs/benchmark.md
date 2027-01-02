# Benchmark

A small, repeatable benchmark of AAOP on real coding tasks (next-phase, baseline correction 4 and
§1.3). Run it once with a real provider as the baseline, and again after each large change, on
the same tasks. The files are in `benchmark/` (see `benchmark/README.md` for the tasks).

## What runs

`benchmark/run.sh` calls the runner, `apps/desktop/src-tauri/tests/benchmark.rs`. It is an
`#[ignore]`d integration test that does nothing unless `AAOP_BENCH_PROVIDER` is set. It uses the
same application services the app wires in `lib.rs`, with no UI and no production-code change:

- Supervisor with the permission bridge (the app binary as helper, approvals over the IPC
  socket), ApprovalService, VerificationService and PlanService.
- For each task: `setup.sh` creates a fixture repository; it is added as a project; the task's
  hidden `check.py` is copied outside the repository and saved as the project's required
  verification preset (`python3 <copy>`); a plan with one milestone and one step is created from
  the task contract (acceptance criteria marked as checked by tests), then started.
- The runner loops as the app's background thread does (reconcile, expire approvals, sweep
  stalls) and stands in for the user: it answers every approval with the policy given
  (`allow` by default, once), and stops when the step needs a person: `awaiting_merge` (checks
  passed), `needs_you`, `with_you` or `conflict`, or when the per-task timeout passes (the plan is
  then cancelled). It merges nothing.
- Tasks run one after another in one database. Plan settings: 1 step at a time, automatic
  retries 2 (AAOP's default), reviewer off, no auto-merge.

Each run uses a new folder `/tmp/aaop-bench-<UTC timestamp>` as its data dir (database,
sessions, worktrees, fixture repositories). The app's own data folder is never used. The runner
refuses a folder outside `/tmp/aaop-bench-*` or one that is not empty.

## What is measured, and why

`benchmark/metrics.py` reads the run's database read-only (`mode=ro`) after the run. Per task:

| Metric | Source | Why |
|---|---|---|
| Passed checks | task `succeeded` and its last verification run `passed` | Verified completion: evidence, not the provider's final message. |
| Step ended | `plan_steps.status` | Where the run stopped (`awaiting_merge` = checked). |
| Attempts | `tasks.attempts_used` | Launches of the step's agent. |
| Auto retries | `plan_steps.auto_retries_used` | How often the orchestrator retried after failed checks; with Passed, the retry recovery rate. |
| Approvals | `approvals` for the task, with outcome and decision source | How often the agent needed a person's permission. |
| Human decisions | approvals decided by `user` (the runner here) | Human intervention (§1.3). |
| Ended needing you | step ended `needs_you`, `with_you` or `conflict` | The agent could not finish without a person. |
| Wall time | first session start to last session or check end | Time to verified completion. |
| Cost | sum of `estimated_cost_usd` in `session.completed`/`session.failed` event payloads (one per provider turn) | Cost as the provider reports it. |
| Tokens | sum of `agent_sessions.usage_json.tokens` | Usage as the provider reports it. |
| Models | `agent_sessions.model_name` (from Claude Code's `system/init`) | Which model actually ran. |

Notes:

- Cost is Claude Code's own estimate (`total_cost_usd`), labelled an estimate. On a Claude
  subscription runs are not billed per run (see `docs/provider-notes/claude-code.md`). When no
  turn reports a cost the table says "not recorded".
- `usage_json` keeps only the last provider result of a session row. Every attempt of a plan
  step is a new session row with one turn, so the token sum is complete for benchmark runs. It
  would undercount a session with several turns (a user conversation).
- Plan validity and dependency correctness (§1.3) are not covered: the tasks are one-step plans
  given to AAOP, not planned by the planner agent. Those are covered by the fake-provider plan
  tests; a planner benchmark is a later addition.

Output in `benchmark/results/<timestamp>/` (not committed): `metrics.md` (the table),
`metrics.json`, a consistent copy of the database (`aaop.db`), `manifest.json` (what the runner
saw, including timeouts) and `runner.log`.

## Dry run (fake provider, no cost)

```sh
source ~/.cargo/env
benchmark/run.sh fake
```

The fake provider (`aaop-fake-provider`, built only with the `fake-provider` feature) does not
write code, so the four real tasks fail their checks, use their two automatic retries and end
`needs_you`. This is the expected result: it shows the runner, the checks and the metrics work,
and that a provider's "success" does not count as a pass. The `00-control` task (fake only)
asks for one approval and writes its marker file only on its retry, so the dry run also shows a
pass, one automatic retry and one approval. It takes about 15 seconds after the build.

## Real baseline (Claude Code, spends usage)

Only with the user's approval.

```sh
source ~/.cargo/env
AAOP_BENCH_CONFIRM_SPEND=yes benchmark/run.sh claude
```

- Both `run.sh` and the runner refuse without `AAOP_BENCH_CONFIRM_SPEND=yes`.
- The executable is `claude` on `PATH`, or `AAOP_BENCH_CLAUDE=/path/to/claude`. The runner probes
  it the way the app does (`--version`, `--help`).
- The control task is skipped. Four tasks run; each may take up to 3 attempts.
- **Expected cost:** about $5–10 with Sonnet for the four tasks, the estimate in next-phase.md.
  The live runs in `docs/provider-notes/claude-code.md` saw about $0.15 for a tiny prompt (mostly
  cache creation), so a task solved in one attempt should cost well under $1; failed attempts and
  retries add to it. On a subscription, runs count against the plan's limits instead.
- **Model:** AAOP passes no model flag to Claude Code (see
  `apps/desktop/src-tauri/src/providers/claude_code/launch.rs`). Claude Code runs its own default
  model for the account and the user's Claude Code settings; the model that ran is recorded per
  session and shown in the report. To pin Sonnet for the baseline, set the model in Claude Code's
  own configuration before the run. The launched process inherits the runner's environment, so
  an environment setting also reaches it. Check the installed CLI's documentation for the exact
  setting first and record it in `docs/provider-notes/claude-code.md` (AAOP rule: do not assume
  provider flags). Use the same model for every run you compare.
- The user's own Claude Code settings, skills and plugins load as they do in the app (next-phase
  notes limiting setting sources as a later change). Note anything unusual with the run.
- Approvals: the runner allows every request once (`AAOP_BENCH_APPROVALS=deny` denies them
  instead). The fixture repositories and worktrees are throwaway folders under `/tmp`, but an
  allowed shell command runs with the user's rights. Watch the first real run.
- Timeout: 1200 s per task (`AAOP_BENCH_TASK_TIMEOUT`). `AAOP_BENCH_ONLY=01-pagination-bug`
  runs a subset, for example to try one task before the full run.
- Other settings: `AAOP_BENCH_RETRIES` (default 2), `AAOP_BENCH_REVIEW=1` (reviewer agent on;
  roughly doubles the cost), `AAOP_BENCH_CLEAN=1` (remove the `/tmp` run folder afterwards; the
  results folder keeps the database).

## Comparing runs

```sh
python3 benchmark/metrics.py --compare benchmark/results/<baseline> benchmark/results/<new>
```

prints per task: passed, automatic retries, approvals, wall time and cost, old → new, and the
verified completion rate and total cost. Compare only runs with the same provider, model, task
set and settings (they are in each `metrics.json`). With 4 tasks one run is noisy: treat a single
changed pass as a signal to look at the run, not as a result. Do not change a task that has a
baseline; add a new task instead. Results are not committed; keep the baseline's results folder
(it has the database) somewhere safe.
