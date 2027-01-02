# Wave A findings (2027-01-02)

Invariant, recovery, output and security tests written in wave A (roadmap step 4, Phase 1, and
Phase 6 security). Every defect below has a test marked `#[ignore = "defect: …"]` (or
"suspected defect") that fails when run with `--ignored`. Fix them in wave B (Phase 2), remove
the `ignore`, and keep the test.

Run one: `cargo test --features fake-provider --test <file> -- --ignored <name>` from
`apps/desktop/src-tauri`.

## Critical / high

| # | Finding | Test | Where |
|---|---|---|---|
| S1 | `git -c core.fsmonitor='<cmd>' status` (and `diff.external`, `core.sshCommand`, `core.pager`, `alias.x='!…'`, `core.hooksPath`) is auto-approved as low risk; git runs the command. | `security::git_config_overrides_that_run_commands_are_never_automatic` | `domain/approval_rules.rs` `builtin_safe`, `domain/command_analysis.rs` |
| O1 | A stale approval is merged: change a step's worktree after checks and review passed, then merge — the new files land on the plan branch. Reviews are not bound to an artifact fingerprint; `merge_step_locked` re-snapshots the worktree without comparing. | `invariants_output::a_change_after_the_review_is_not_merged_on_the_stale_approval` | `application/plans.rs` `merge_step_locked`, `application/review.rs` |
| R1 | Restart while checks run, reviewer on: the task becomes completed_unverified, the reviewer approves and AAOP accepts it "because the project has no checks" — a false success that Merge automatically would merge. | `invariants_recovery::restart_while_checks_run_is_not_accepted_as_unchecked_after_a_review` | `application/plans.rs` `sync_step` (CompletedUnverified branch) |

## Major / medium

| # | Finding | Test | Where |
|---|---|---|---|
| S2 | `..` and relative paths count as "inside the project"; `Edit(src/*)` covers `src/../../../Users/me/.zshrc`. | `security::dotdot_paths_out_of_the_worktree_are_never_automatic` | `command_analysis.rs` `write_risk`, `approval_rules.rs` `units`/glob |
| S3 | Read-only programs write through options: `sort -o`, `tee`, `sed …w file`, `git diff --output=`, `pytest --basetemp=`, `cargo test --target-dir`, `npm --prefix`. | `security::option_writes_outside_the_worktree_are_never_automatic` | `READ_ONLY`, `SAFE_SUBCOMMANDS` |
| S4 | Reads outside the project are automatic on low risk (`Read ~/.ssh/id_rsa`, `cat <other project>/.env`). ADR-025 says reads inside the project. | `security::reads_outside_the_project_are_never_automatic` | `approval_rules.rs` `units` |
| S5 | Setup copy writes through a symlink committed in the worktree (`.env` → outside file gets overwritten). | `security::setup_copy_never_writes_through_a_symlink_in_the_worktree` | `application/worktrees.rs` `apply_setup` |
| S6 | Plan documents, REQUIREMENTS.md and handoff notes are written through symlinks committed on the plan branch. | `security::plan_files_are_never_written_through_symlinks` | `application/plans.rs` `create`, `write_requirements`, `commit_handoff` |
| S7 | A rule such as `npm run *` covers an argument holding `"$(…)"` inside double quotes. | `security::command_substitution_inside_double_quotes_is_not_covered_by_a_rule` | rule matching in `approval_rules.rs` |
| P1 | Unknown or self dependencies and duplicate step keys are dropped silently on save, so `problems` never reports them and the dependent starts at once (also seen by A1). | `invariants_output::an_unknown_or_self_dependency_…`, `…a_duplicate_step_key_…`, `invariants_ordering::an_outline_with_an_unknown_dependency_cannot_start` | `infrastructure/database/plans.rs` `replace_outline` |
| O2 | A provider result line over 1 MiB is split by the tailer; the final result is lost and the plan stays Drafting with no way forward (also interviewer, reviewer). | `invariants_output::a_planner_reply_larger_than_a_log_chunk_…` | `infrastructure/tailer.rs` `MAX_CHUNK`, `ingest_draft`/`ingest_clarify` |
| O3 | A reviewer approval that skips the acceptance criteria (or names unknown ids) counts as evidence when the project has no checks. | `invariants_output::an_approval_that_skips_the_criteria_is_not_evidence` | `application/review.rs` `parse` |
| R2 | Restart while checks run, no reviewer: checks are lost and the step asks the user to accept "without checks" although the project has checks. | `invariants_recovery::restart_while_checks_run_runs_the_checks_again` | `verification::recover`, `sync_step` |
| A2 | Resuming a paused plan can exceed `max_parallel` (a finished with-you turn and a new launch in one reconcile). | `invariants_ordering::resuming_keeps_max_parallel_…` | `plans.rs` `reconcile_locked`/`sync_step` |
| X1 | Suspected: an approval request never arrives when another approval test ran earlier (same process, or `tests/approvals.rs` in the same cargo run); both recovery approval tests pass alone. Possible cause: the fake provider's `toolu_fake_<pid>_<n>` ids repeat when PIDs are reused, or shared state in the permission-bridge path. Investigate first: if the app itself is affected, approvals could silently stop after an agent dies. | `invariants_recovery::restart_with_a_pending_approval_…`, `…a_pending_approval_whose_agent_died_…` | permission bridge / fake provider |

## Low / minor

| # | Finding | Test | Where |
|---|---|---|---|
| R3 | Restart between the git merge and recording it merges the step a second time. | `invariants_recovery::restart_between_the_git_merge_and_recording_it_does_not_merge_twice` | `merge_step_locked` |
| R4 | Restart after the merge but before the handoff note is committed: the note never reaches the plan branch. | `invariants_recovery::restart_before_the_handoff_note_…` | `commit_handoff` |
| O4 | The three-round interview cap is only in the prompt; a fourth round is accepted. | `invariants_output::the_interview_never_grows_past_three_rounds` | `ingest_clarify` |
| S8 | The sandbox write list accepts aliases of the disk and home (`/.`, `~/.`, `/Users/<name>`). | `security::sandbox_write_paths_reject_aliases_of_the_disk_and_home` | `database/projects.rs` `set_sandbox` |

## Noted, no test

- `review::parse` keeps "approve" even with blocker findings.
- A step whose agent died while AAOP was closed stays "running" with an unknown session and no reason text.
- A Cancelled step outside a plan cancel would block its dependents forever (no public path found).

## Fake-provider gaps (to add when fixing)

Arbitrary reviewer blocks, a slow or hanging reviewer, pausing a check mid-run, stopping between
merge and record, a process that ignores interrupts or starts late, direct long-line and flood modes.
