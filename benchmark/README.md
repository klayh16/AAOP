# AAOP benchmark

A small, fixed set of coding tasks that AAOP runs headlessly, to measure how well the orchestration
works before and after a large change (next-phase §1.3). See `docs/benchmark.md` for what is
measured, how to run it and how to compare runs.

```sh
benchmark/run.sh fake                                # dry run, fake provider, no cost
AAOP_BENCH_CONFIRM_SPEND=yes benchmark/run.sh claude # real baseline (spends usage)
python3 benchmark/metrics.py --compare benchmark/results/<a> benchmark/results/<b>
```

## Layout

- `tasks/<id>/task.json`: the task contract (title, description, objective, constraints,
  acceptance criteria), the check to run, and `fake_hint` (the fake provider's scenario, added to
  the prompt only in fake runs).
- `tasks/<id>/setup.sh <dir>`: creates the fixture repository from scratch (files written by the
  script, one commit on `main`, no downloads).
- `tasks/<id>/check.py`: the hidden, deterministic check. The runner copies it outside the
  repository and registers `python3 <copy>` as the project's required verification preset, so the
  agent cannot edit it. It also runs the repository's own tests and fails if there are none.
- `tasks/_lib.sh`: helpers shared by the setup scripts.
- `run.sh`: makes a new `/tmp/aaop-bench-<timestamp>` folder, runs the runner
  (`apps/desktop/src-tauri/tests/benchmark.rs`, an ignored integration test) and then
  `metrics.py`.
- `metrics.py`: reads the run's SQLite database read-only and writes `results/<timestamp>/`
  (`metrics.md`, `metrics.json`, a copy of the database, `manifest.json`, `runner.log`).
  `results/` is not committed.

## Tasks

| Id | Kind | What the agent must do |
|---|---|---|
| `00-control` | harness control, fake only | Create a marker file. The fake provider asks for one approval and only writes the file on its retry, so a dry run shows a pass, a retry and an approval. Not part of the real baseline. |
| `01-pagination-bug` | bug fix, one file | Fix two off-by-one errors in paging. |
| `02-slugify` | implement from a spec | Implement `slugify` from its docstring, edge cases included (accents, empty, length cut). |
| `03-duration-parser` | new module + caller, validation | Parse `1h30m` style durations and wire them into a CLI with proper errors. |
| `04-shared-pricing` | multi-file refactor + money bug | Move a duplicated discount rule into one `Decimal`-based module used by two callers. |

Each task was checked by hand: its check fails on the fixture as created and passes with a
reference solution.

To add a task: a new folder with the three files, a check that fails before and passes after,
and a new id (do not change an existing task once it has a baseline; add a new one instead).
