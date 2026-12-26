# Experiment: does agent guidance cut approvals without costing quality?

Status: run on 2026-12-26 (12 sessions). Result below: keep guidance on by default.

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

## Result (2026-12-26)

**Setup as run:**
- **Project:** two clones of homeassetmanager (`aaop/plan-mvp-version-43e55b`, Expo / React Native, 739 Jest tests), each its own AAOP project, in one debug AAOP with its own data folder.
- **Model:** Claude Sonnet 5.6 (`ANTHROPIC_MODEL`).
- **Arms:** both on Low risk with no rules, worktree setup `npm ci`, presets typecheck, lint, `jest --ci --no-watchman`, sandbox off. Only the guidance toggle differs.
- **Driving:** a script stood in for the person. It allowed every waiting request at once (same for both arms) and pressed Finish when the turn ended.
- **Tasks:**
  1. an About section in Settings with i18n and a test;
  2. rename `storeName` to `sellerName`;
  3. fix a deliberately broken `<=` in `getWarrantyStatus` without touching the test.
- **Runs:** two per task per arm; the two arms ran side by side.

| Task | Arm | Reached the user | Auto | Turns | Cost | Output tokens | Time |
|---|---|---|---|---|---|---|---|
| About section | guidance | 3 | 18 | 35 | $0.56 | 10,408 | 381 s |
| About section | none | 8 | 7 | 22 | $0.52 | 10,936 | 410 s |
| Rename | guidance | 2 | 9 | 17 | $0.25 | 2,676 | 210 s |
| Rename | none | 4 | 0 | 8 | $0.21 | 2,491 | 200 s |
| Fix test | guidance | 0 | 10 | 18 | $0.24 | 2,702 | 132 s |
| Fix test | none | 2 | 1 | 7 | $0.20 | 1,885 | 106 s |
| **All 6 runs** | **guidance** | **5** | 37 | 70 | **$1.05** | 15,786 | 723 s |
| **All 6 runs** | **none** | **14** | 8 | 37 | **$0.92** | 15,312 | 716 s |

**Findings:**
- **Requests that reached the user fell from 14 to 5 (−64%).**
  - **Without guidance**, the agent edited files through the shell: `python3 - <<'E'` scripts, `sed -i`, `perl -pi`, `cat > file <<EOF`. It made no Edit or Write calls. Each of those is opaque or writes files, so it waits for a person.
  - **With guidance**, edits went through Edit/Write (8 calls, all allowed automatically), and checks ran as plain `npm run typecheck`, `npm run lint`, `npm test` (allowed automatically).
- **What still reached the user with guidance:** bulk edits of JSON or many files in one command (`node -e …`, `python3 - <<'E'` to add i18n keys, `perl -pi` / `sed -i` for the rename). The note says to prefer the edit tools, but a many-file rename is still done in one shell command.
- **Outcome: no difference.** All 12 worktrees pass typecheck, lint and all tests when checked one at a time.
  - AAOP's own verification marked 4 runs failed: 3 with guidance, 1 without. All four were Jest's 5-second test timeout while several Jest runs shared the machine. Re-run alone, all four pass.
  - The project also has one flaky test (1 failure in 4 clean runs). Neither is caused by guidance.
- **Cost +14%, time +1%, turns +89%.** The extra turns are mostly the agent running typecheck, lint and tests itself before finishing, which the note asks for. Each such turn is cheap: output tokens differ by 3%.

**Decision:** keep guidance on by default.
- The drop in waiting requests is large and comes from the cause the note targets (shell-made edits).
- Quality did not change.
- Cost rose within the 10–15% bound. Turns rose more than that, but cheaply, and mostly in checks the agent should run anyway.

**Limits:**
- Small sample: one project, one model, 6 runs per arm. A difference of a few requests per task is within run-to-run variation; the overall direction held in every task.
- Both arms ran side by side, so wall time includes contention.
- The guidance gets close to its maximum effect only when the project's checks are allowed automatically (Low risk). Under Off, its checks would wait like anything else.
